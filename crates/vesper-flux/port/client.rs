//! Exercise the cluster client against the recorded broker, including
//! incremental discovery and transport failure between Kafka requests.
use client::*;

mod index;

const TRACE: &[u8] = include_bytes!("kafka-4.3.2.wire");
const TOPIC: &[u8] = b"flux-records";
const GROUP: i64 = 0;
const TXN: i64 = 1;
const PREFIX: usize = size_of::<i32>();
const CORRELATION: usize = size_of::<i32>();
const METADATA_REPLY: usize = 5;
const PRODUCE_REPLY: usize = 7;
const FETCH_REPLIES: &[usize] = &[9, 13, 17, 21];
const SEQUENCE: std::ops::Range<usize> = 53..57;

fn response(index: usize) -> &'static [u8] {
    let mut remaining = TRACE;
    for i in 0..=index {
        let len = i32::from_be_bytes(remaining[..PREFIX].try_into().unwrap());
        let (frame, tail) = remaining.split_at(PREFIX + usize::try_from(len).unwrap());
        if i == index {
            return &frame[PREFIX + CORRELATION..];
        }
        remaining = tail;
    }
    unreachable!()
}

fn coordinator(node: i32, host: &str, port: i32) -> Vec<u8> {
    // FindCoordinator v2: throttle, code, nullable message, id, host, port.
    let mut reply = vec![0, 0, 0, 0, 0, 0, 255, 255];
    reply.extend_from_slice(&node.to_be_bytes());
    reply.extend_from_slice(&(host.len() as i16).to_be_bytes());
    reply.extend_from_slice(host.as_bytes());
    reply.extend_from_slice(&port.to_be_bytes());
    reply
}

#[test]
fn metadata_discovery_and_connection_replacement() {
    let mut state = client_new();
    let first = client_bootstrap(&mut state, b"bootstrap-a", 9092);
    let second = client_bootstrap(&mut state, b"bootstrap-b", 9093);
    assert_eq!(client_candidates(&state), [first, second]);
    client_refresh(&mut state, TOPIC, response(METADATA_REPLY)).unwrap();
    assert_eq!(client_partitions(&state, TOPIC), 1);
    assert_eq!(client_leader(&state, TOPIC, 0), Some(1));
    assert_eq!(client_leader(&state, TOPIC, 1), None);
    assert_eq!(client_leader(&state, b"other", 0), None);
    let mut host = Vec::new();
    assert_eq!(client_endpoint(&state, 1, &mut host).unwrap(), 29142);
    assert_eq!(host, b"127.0.0.1");
    for id in [9, 2, 6] {
        let body = coordinator(id, "new-broker", 9092);
        assert_eq!(
            client_found(&mut state, GROUP, b"g", &body),
            Ok(i64::from(id))
        );
    }
    assert_eq!(client_candidates(&state), [1, 2, 6, 9, first, second]);
    client_connection(&mut state, 6, true).unwrap();
    client_connection(&mut state, 1, true).unwrap();
    assert_eq!(client_candidates(&state), [1]);
    client_refresh(&mut state, TOPIC, response(METADATA_REPLY)).unwrap();
    assert!(client_connected(&state, 1));
    let moved = coordinator(1, "2001:db8::1", 9094);
    client_found(&mut state, TXN, b"g", &moved).unwrap();
    assert_eq!(client_coordinator(&state, TXN, b"g"), Some(1));
    assert_eq!(client_coordinator(&state, GROUP, b"g"), Some(6));
    assert_eq!(client_candidates(&state), [6]);
    assert_eq!(client_endpoint(&state, 1, &mut host).unwrap(), 9094);
    assert_eq!(host, b"2001:db8::1");
    assert_eq!(client_endpoint(&state, first, &mut host).unwrap(), 9092);
    assert_eq!(host, b"bootstrap-a");
}

#[test]
fn truncated_metadata_and_coordinator_never_publish_endpoints() {
    let mut state = client_new();
    let body = response(METADATA_REPLY);
    // Like kafka_reference::metadata, the parser stops after topic
    // authorization. The trailing cluster authorization word is unused.
    const CLUSTER_AUTHORIZED_OPERATIONS: usize = size_of::<i32>();
    let required = body.len() - CLUSTER_AUTHORIZED_OPERATIONS;
    for end in 0..required {
        assert!(client_refresh(&mut state, TOPIC, &body[..end]).is_err());
        assert!(client_candidates(&state).is_empty());
    }
    for end in required..=body.len() {
        client_refresh(&mut state, TOPIC, &body[..end]).unwrap();
        assert_eq!(client_leader(&state, TOPIC, 0), Some(1));
    }
    let body = coordinator(1, "test", 1234);
    for end in 0..body.len() {
        assert!(client_found(&mut state, TXN, b"t", &body[..end]).is_err());
        assert_eq!(client_coordinator(&state, TXN, b"t"), None);
    }
}

#[test]
fn create_topic_waits_for_metadata_and_election_before_produce() {
    const TOPIC_ERROR_AT: usize = 61;
    const UNKNOWN_TOPIC: i16 = 3;
    let mut state = client_new();
    let body = response(METADATA_REPLY);
    let mut unknown = body.to_vec();
    unknown[TOPIC_ERROR_AT..TOPIC_ERROR_AT + size_of::<i16>()]
        .copy_from_slice(&UNKNOWN_TOPIC.to_be_bytes());
    assert_eq!(
        client_wait_leaders(&mut state, TOPIC, &unknown, 1, false, 0),
        Ok(20)
    );
    assert_eq!(
        client_wait_leaders(&mut state, TOPIC, body, 2, false, 20),
        Ok(40)
    );
    assert!(client_wait_leaders(&mut state, TOPIC, &unknown, 1, true, 40).is_err());
    assert_eq!(
        client_wait_leaders(&mut state, TOPIC, body, 1, false, 40),
        Ok(0)
    );
}

#[test]
fn retry_codes_and_independent_cache_invalidation() {
    // Fail::retriable and Client::retry in the production driver.
    const LEADER: &[i64] = &[3, 5, 6, 74, 75];
    const COORDINATOR: &[i64] = &[14, 15, 16];
    const TRANSIENT: &[i64] = &[7, 13, 19, 20, 51, 88, 89];
    let mut state = client_new();
    for code in i16::MIN..=i16::MAX {
        let code = i64::from(code);
        let retriable = [LEADER, COORDINATOR, TRANSIENT]
            .iter()
            .any(|set| set.contains(&code));
        assert_eq!(
            client_retry(&mut state, false, code, false, 0) > 0,
            retriable
        );
        if !retriable {
            continue;
        }
        client_refresh(&mut state, TOPIC, response(METADATA_REPLY)).unwrap();
        client_found(&mut state, GROUP, b"g", &coordinator(2, "test", 1234)).unwrap();
        client_connection(&mut state, 1, true).unwrap();
        assert_eq!(client_retry(&mut state, false, code, true, 0), 0);
        assert_eq!(client_leader(&state, TOPIC, 0), Some(1));
        assert_eq!(client_coordinator(&state, GROUP, b"g"), Some(2));
        let mut delay = 0;
        for expected in [20, 40, 80, 160, 320, 500, 500] {
            delay = client_retry(&mut state, false, code, false, delay);
            assert_eq!(delay, expected);
        }
        assert_eq!(
            client_leader(&state, TOPIC, 0).is_none(),
            LEADER.contains(&code)
        );
        assert_eq!(
            client_coordinator(&state, GROUP, b"g").is_none(),
            COORDINATOR.contains(&code)
        );
        assert!(client_connected(&state, 1));
        assert_eq!(client_retry(&mut state, true, 0, false, 0), 20);
        assert!(!client_connected(&state, 1));
        assert_eq!(client_partitions(&state, TOPIC), 0);
        assert_eq!(client_coordinator(&state, GROUP, b"g"), None);
    }
}

fn producer(transactional: bool) -> Producer {
    let mut reply = vec![0; 6];
    reply.extend_from_slice(&123_i64.to_be_bytes());
    reply.extend_from_slice(&4_i16.to_be_bytes());
    producer_init(transactional, b"txn", &reply).unwrap()
}

#[test]
fn idempotent_producer_wraps_sequences_per_topic_and_partition() {
    let mut p = producer(false);
    assert!(producer_begin(&mut p).is_err());
    assert!(producer_prepare(&mut p, TOPIC, 0, &[], 0, 0, 0, 0).is_err());
    let mut prepare = |topic: &[u8], part, count| {
        let batch = producer_prepare(&mut p, topic, part, b"raw", 0, count, 0, 0).unwrap();
        i32::from_be_bytes(batch[SEQUENCE].try_into().unwrap())
    };
    assert_eq!(prepare(TOPIC, 0, i32::MAX.into()), 0);
    assert_eq!(prepare(TOPIC, 1, 1), 0);
    assert_eq!(prepare(b"other", 0, 2), 0);
    assert_eq!(prepare(TOPIC, 0, 2), i32::MAX);
    assert_eq!(prepare(TOPIC, 0, 3), 1);
    assert_eq!(prepare(TOPIC, 1, 1), 1);
    assert_eq!(prepare(b"other", 0, 1), 2);
}

#[test]
fn replay_fetch_batches_checks_crc_limits_and_absolute_offsets() {
    const VALUE_AT: usize = 4;
    const VALUE_LENGTH: usize = 5;
    let expected = b"account=422\0Kafka record\x13epoch\x03revision\0".repeat(5);
    for (offset, &index) in FETCH_REPLIES.iter().enumerate() {
        let reply = response(index);
        let fetch = client_fetch(reply, 0, 1024, true).unwrap();
        let view = fetch.as_ref();
        let data = view.payload().to_vec();
        let row = view.records().to_vec();
        let start = row[VALUE_AT] as usize;
        assert_eq!(row[0], offset as i64);
        assert_eq!(view.end(), offset as i64 + 1);
        assert_eq!(view.high_watermark(), view.end());
        assert_eq!(&data[start..start + row[VALUE_LENGTH] as usize], expected);
        assert!(client_fetch(reply, 0, data.len() as u64 - 1, true).is_err());
        let mut corrupt = reply.to_vec();
        *corrupt.last_mut().unwrap() ^= 1;
        assert!(client_fetch(&corrupt, 0, 1024, true).is_err());
        for end in 0..reply.len() {
            assert!(client_fetch(&reply[..end], 0, 1024, false).is_err());
        }
    }
}

#[test]
fn transactional_prepare_registration_and_fencing() {
    const DUPLICATE: i16 = 46;
    let mut p = producer(true);
    assert!(producer_prepare(&mut p, TOPIC, 0, b"x", 0, 1, 0, 0).is_err());
    producer_begin(&mut p).unwrap();
    assert!(producer_begin(&mut p).is_err());
    assert!(producer_end(&mut p, 1, b"c", false).unwrap().is_empty());
    assert!(!p.as_ref().active());
    producer_begin(&mut p).unwrap();
    assert!(
        !producer_add_partition(&p, 2, b"c", TOPIC, 0)
            .unwrap()
            .is_empty()
    );
    assert!(producer_registered(&mut p, TOPIC, 0, &[0]).is_err());
    assert!(producer_prepare(&mut p, TOPIC, 0, b"x", 0, 1, 0, 0).is_err());
    producer_registered(&mut p, TOPIC, 0, &[0; 8]).unwrap();
    assert!(
        producer_add_partition(&p, 3, b"c", TOPIC, 0)
            .unwrap()
            .is_empty()
    );
    let batch = producer_prepare(&mut p, TOPIC, 0, b"x", 0, 1, 0, 0).unwrap();
    for corr in [4, 5] {
        let frame = producer_deliver(&p, corr, b"c", TOPIC, 0, &batch).unwrap();
        assert!(frame.ends_with(&batch));
    }
    let mut reply = response(PRODUCE_REPLY).to_vec();
    assert_eq!(producer_ack(&mut p, &reply, 0), Ok(0));
    reply[PRODUCE_ERROR].copy_from_slice(&DUPLICATE.to_be_bytes());
    assert_eq!(producer_ack(&mut p, &reply, 0), Ok(-1));
    assert!(!producer_end(&mut p, 6, b"c", true).unwrap().is_empty());
    producer_complete(&mut p, &[0; 6], false).unwrap();
    producer_begin(&mut p).unwrap();
    assert!(
        !producer_add_partition(&p, 7, b"c", TOPIC, 0)
            .unwrap()
            .is_empty()
    );
    reply[PRODUCE_ERROR].copy_from_slice(&PRODUCER_FENCED.to_be_bytes());
    assert!(producer_ack(&mut p, &reply, 0).is_err());
    assert!(p.as_ref().fenced());
    assert!(producer_end(&mut p, 8, b"c", false).is_err());
}

const PRODUCE_ERROR: std::ops::Range<usize> = 26..28;
const PRODUCER_FENCED: i16 = 90;

#[test]
fn delayed_batch_rejection_prevents_redelivery_and_commit() {
    use vesper__flux_2wire__KwErr::BrokerCode;
    const INVALID_PRODUCER_EPOCH: i16 = 47;
    let mut p = producer(true);
    producer_begin(&mut p).unwrap();
    producer_registered(&mut p, TOPIC, 0, &[0; 8]).unwrap();
    let held = producer_prepare(&mut p, TOPIC, 0, b"held", 0, 1, 0, 0).unwrap();
    assert!(
        producer_deliver(&p, 1, b"c", TOPIC, 0, &held)
            .unwrap()
            .ends_with(&held)
    );
    let mut reply = response(PRODUCE_REPLY).to_vec();
    reply[PRODUCE_ERROR].copy_from_slice(&INVALID_PRODUCER_EPOCH.to_be_bytes());
    assert!(
        matches!(producer_ack(&mut p, &reply, 0), Err(BrokerCode { code, .. }) if code == i64::from(INVALID_PRODUCER_EPOCH))
    );
    assert!(p.as_ref().fenced());
    for err in [
        producer_deliver(&p, 2, b"c", TOPIC, 0, &held).unwrap_err(),
        producer_end(&mut p, 3, b"c", true).unwrap_err(),
    ] {
        assert!(matches!(err, BrokerCode { code, .. } if code == i64::from(PRODUCER_FENCED)));
    }
}

fn string(dst: &mut Vec<u8>, bytes: &[u8]) {
    dst.extend_from_slice(&(bytes.len() as i16).to_be_bytes());
    dst.extend_from_slice(bytes);
}

fn blob(dst: &mut Vec<u8>, bytes: &[u8]) {
    dst.extend_from_slice(&(bytes.len() as i32).to_be_bytes());
    dst.extend_from_slice(bytes);
}

fn join_reply(code: i16, me: &[u8], members: &[(&[u8], &[u8])]) -> Vec<u8> {
    let mut reply = vec![0; 4];
    reply.extend_from_slice(&code.to_be_bytes());
    reply.extend_from_slice(&42_i32.to_be_bytes());
    string(&mut reply, b"vesper-flux-roundrobin");
    string(&mut reply, b"leader");
    string(&mut reply, me);
    reply.extend_from_slice(&(members.len() as i32).to_be_bytes());
    for &(id, metadata) in members {
        string(&mut reply, id);
        reply.extend_from_slice(&(-1_i16).to_be_bytes());
        blob(&mut reply, metadata);
    }
    reply
}

fn assignment(topic: &[u8], partitions: &[i32]) -> Vec<u8> {
    let mut bytes = vec![0, 0, 0, 0, 0, 1];
    string(&mut bytes, topic);
    bytes.extend_from_slice(&(partitions.len() as i32).to_be_bytes());
    for part in partitions {
        bytes.extend_from_slice(&part.to_be_bytes());
    }
    blob(&mut bytes, &[]);
    bytes
}

#[test]
fn group_leader_round_robin_membership_and_lost_epoch_guard() {
    const REQUIRED: i16 = 79;
    const MEMBER_LOST: u8 = 25;
    const REBALANCE: u8 = 27;
    let mut member = group_new(
        b"g",
        false,
        &[],
        30000,
        30000,
        b"baba",
        &[1; 4],
        &[1, 2, 0, 3],
    )
    .unwrap();
    let meta = member.as_ref().subscription().to_vec();
    group_join(&mut member, 1, b"c").unwrap();
    let challenge = join_reply(REQUIRED, b"leader", &[]);
    group_joined(&mut member, &challenge, 2, b"c").unwrap();
    // The broker's id belongs to the join until the member adopts it.
    assert_eq!(member.as_ref().pending().to_vec(), b"leader");
    assert!(member.as_ref().member().is_empty());
    assert!(member.as_ref().joining());
    let mismatch = join_reply(
        0,
        b"leader",
        &[(b"leader", &meta), (b"other", b"different")],
    );
    assert!(group_joined(&mut member, &mismatch, 3, b"c").is_err());
    let valid = join_reply(0, b"leader", &[(b"other", &meta), (b"leader", &meta)]);
    let sync = group_joined(&mut member, &valid, 3, b"c").unwrap();
    let mut expected = 2_i32.to_be_bytes().to_vec();
    string(&mut expected, b"leader");
    blob(&mut expected, &assignment(b"b", &[1, 0]));
    string(&mut expected, b"other");
    blob(&mut expected, &assignment(b"a", &[2, 3]));
    assert!(sync.ends_with(&expected));
    let mut outside = vec![0; 6];
    blob(&mut outside, &assignment(b"b", &[500]));
    assert!(group_synced(&mut member, &outside).is_err());
    assert_eq!(member.as_ref().joins(), 0);
    // A refused SyncGroup leaves nothing to adopt, and the rejoin keeps the
    // id the broker issued.
    assert!(group_adopt(&mut member).is_err());
    group_join(&mut member, 4, b"c").unwrap();
    assert_eq!(member.as_ref().pending().to_vec(), b"leader");
    group_joined(&mut member, &valid, 5, b"c").unwrap();
    let mut mine = vec![0; 6];
    blob(&mut mine, &assignment(b"b", &[1, 0]));
    group_synced(&mut member, &mine).unwrap();
    assert_eq!(member.as_ref().owned().to_vec(), [0, 2]);
    assert_eq!(group_poll(&member, 4, None), Ok(GroupAction::PollRecords));
    group_heartbeat_ack(&mut member, &[0, 0, 0, 0, 0, REBALANCE]).unwrap();
    assert_eq!(
        group_poll(&member, 4, Some(2)),
        Ok(GroupAction::WaitForPublish)
    );
    assert_eq!(group_poll(&member, 4, Some(3)), Ok(GroupAction::Rejoin));
    group_heartbeat_ack(&mut member, &[0, 0, 0, 0, 0, MEMBER_LOST]).unwrap();
    assert!(group_poll(&member, 4, Some(2)).is_err());
    assert_eq!(group_poll(&member, 0, None), Ok(GroupAction::Rejoin));
    assert!(group_new(b"g", false, &[], 30000, 30000, b"aa", &[1; 2], &[0, 0]).is_err());
}

#[test]
fn dictionary_frames_match_zstd_with_raw_and_trained_history() {
    const DICTIONARY_BYTES: usize = 4096;
    const ID_AT: usize = 4;
    const SAMPLES: usize = 2048;
    let cases: Vec<_> = (0..SAMPLES)
        .map(|i| {
            format!(
                "account-{i:06} key: {:016x} operation: {} quota: {} checksum: {:016x}\n",
                (i as u64).wrapping_mul(0xdead_beef_17aa),
                ["produce", "commit", "abort"][i % 3],
                i % 67,
                i as u64 * 982451653
            )
            .into_bytes()
        })
        .collect();
    let trained = zstd::dict::from_samples(&cases, DICTIONARY_BYTES).unwrap();
    let raw = cases[..40].concat();
    for dict in [&raw, &trained] {
        let mut decoder = zstd::bulk::Decompressor::with_dictionary(dict).unwrap();
        for level in [-3, 1, 3, 10] {
            let mut encoder = zstd::bulk::Compressor::with_dictionary(level, dict).unwrap();
            for sample in cases.iter().step_by(19).chain([&cases.concat()]) {
                let reference = encoder.compress(sample).unwrap();
                let limit = sample.len() as u64;
                let decoded = decode_zstd(&reference, dict, limit).unwrap_or_else(|e| {
                    panic!(
                        "level {level}, dict {}, sample {}, frame {}: {e:?}",
                        dict.len(),
                        sample.len(),
                        reference.len()
                    )
                });
                assert_eq!(&decoded, sample);
                assert!(decode_zstd(&reference, dict, limit - 1).is_err());
                if level == 3 {
                    let generated = encode_zstd(sample, dict).unwrap();
                    assert_eq!(
                        &decoder.decompress(&generated, sample.len()).unwrap(),
                        sample
                    );
                    assert_eq!(&decode_zstd(&generated, dict, limit).unwrap(), sample);
                }
            }
        }
    }
    let sample = &cases[0];
    let encoded = encode_zstd(sample, &raw).unwrap();
    assert!(encoded.len() < encode_zstd(sample, &[]).unwrap().len());
    assert!(decode_zstd(&encoded, &[], sample.len() as u64).is_err());
    let encoded = encode_zstd(sample, &trained).unwrap();
    let mut other = trained.clone();
    other[ID_AT] ^= 1;
    for wrong in [&[][..], &raw, &other, &trained[..32]] {
        assert!(decode_zstd(&encoded, wrong, sample.len() as u64).is_err());
    }
}
