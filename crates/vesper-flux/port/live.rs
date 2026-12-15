//! Manual, loopback-only interop of Vesper's encrypted channel, SASL
//! and Kafka codecs against Apache Kafka.
//! The Java classpath comes from the Apache binary release used by
//! tests/kafka.rs. The broker, credentials and certificate live for one test.
extern crate vesper_crypto_sys;
extern crate vesper_flux; // links the existing Flux port and its hash objects

#[rustfmt::skip]
#[path = "binding.rs"]
mod wire;

use channel::{vesper__flux_2auth__Mechanism as Mechanism, vesper__flux_2client__Client as Routes};
use rcgen::{CertificateParams, KeyPair};
use std::net::{TcpListener, TcpStream};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const USER: &str = "alice";
const PASSWORD: &str = "alice-secret";
const HOST: &str = "localhost";
const LOOPBACK: &str = "127.0.0.1";
const CLIENT_ID: &[u8] = b"flux-native";
const PLAIN: &str = "PLAIN";
const SHA256: &str = "SCRAM-SHA-256";
const SHA512: &str = "SCRAM-SHA-512";
const EARLIEST: i64 = -2;
const LATEST: i64 = -1;
const METADATA_VERSION: i64 = 8;
const TRANSACTION_TIMEOUT_MS: i64 = 30_000;

const GROUP_SESSION_MS: i64 = 30_000;
const GROUP_REBALANCE_MS: i64 = 30_000;
const DISCOVERY_ID: i64 = 1;
const METADATA_KEY: i64 = 3;
const UNSUPPORTED_VERSION: i16 = i16::MAX;
const VERSION_AT: usize = size_of::<i32>() + size_of::<i16>();
const ROUNDS_LIMIT: u64 = 65536;
const TIMEOUT_MS: i32 = 15000;
const START_TIMEOUT: Duration = Duration::from_secs(90);
const PROBE_DELAY: Duration = Duration::from_millis(250);
const MAX_FRAME: usize = 1 << 20;
const PRODUCE_VERSION: i64 = 8;
const FETCH_VERSION: i64 = 11;
const PARTITION: i64 = 0;
const CONTROLLER_NODE: i64 = 1;
const SECOND_NODE: i64 = 2;
const GZIP: i64 = 1;
const SNAPPY: i64 = 2;
const LZ4: i64 = 3;
const ZSTD: i64 = 4;
const BATCH_HEADER_BYTES: usize = 61;
const FETCH_DATA: usize = 4;
const FETCH_LEN: usize = 5;
const BATCH_CRC: usize = 4;
const COMPUTED_CRC: usize = 11;
const CURSOR_WORDS: usize = 3;
const RECORD_WORDS: usize = 7;
const VALUE_AT: usize = 4;
const VALUE_LENGTH: usize = 5;
const RECORD_OVERHEAD: usize = 64;

struct Broker {
    child: Child,
    controller: u16,
    port: u16,
    cert: Vec<u8>,
    anchor: Vec<u8>,
    public_key: Vec<u8>,
    launch: Command,
    _dir: tempfile::TempDir,
}

impl Drop for Broker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Broker {
    fn wait_ready(&mut self) {
        let deadline = Instant::now() + START_TIMEOUT;
        while TcpStream::connect((LOOPBACK, self.port)).is_err() {
            assert!(
                self.child.try_wait().unwrap().is_none(),
                "Kafka exited early"
            );
            assert!(Instant::now() < deadline, "waiting for Kafka");
            std::thread::sleep(PROBE_DELAY);
        }
    }

    fn crash(&mut self) {
        self.child.kill().unwrap();
        self.child.wait().unwrap();
    }

    fn restart(&mut self) {
        self.child = self.launch.spawn().unwrap();
        self.wait_ready();
    }
}

fn start(existing_controller: Option<u16>) -> Broker {
    let home = std::env::var("VESPER_KAFKA_HOME")
        .expect("set VESPER_KAFKA_HOME to the Apache Kafka distribution");
    let dir = tempfile::tempdir().unwrap();
    let key = KeyPair::generate().unwrap();
    let mut ca = CertificateParams::default();
    ca.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
    ca.distinguished_name
        .push(rcgen::DnType::CommonName, "Kafka test CA");
    let ca_key = KeyPair::generate().unwrap();
    let anchor = ca.self_signed(&ca_key).unwrap().der().to_vec();
    let issuer = rcgen::Issuer::new(ca, ca_key);
    let cert = CertificateParams::new(vec![HOST.into()])
        .unwrap()
        .signed_by(&key, &issuer)
        .unwrap();
    let pem = dir.path().join("server.pem");
    std::fs::write(&pem, format!("{}{}", key.serialize_pem(), cert.pem())).unwrap();
    let listeners = [(); 3].map(|_| TcpListener::bind((LOOPBACK, 0)).unwrap());
    let [plain, reserved, port] = listeners.each_ref().map(|s| s.local_addr().unwrap().port());
    let controller = existing_controller.unwrap_or(reserved);
    let (node, roles, controller_listener) = if existing_controller.is_some() {
        (SECOND_NODE, "broker", String::new())
    } else {
        (
            CONTROLLER_NODE,
            "broker,controller",
            format!(",CONTROLLER://{LOOPBACK}:{controller}"),
        )
    };
    let props = dir.path().join("server.properties");
    let logs = dir.path().join("logs");
    std::fs::write(&props, format!("process.roles={roles}
node.id={node}
controller.quorum.voters={CONTROLLER_NODE}@{LOOPBACK}:{controller}
listeners=PLAINTEXT://{LOOPBACK}:{plain},SASL_SSL://{LOOPBACK}:{port}{controller_listener}
advertised.listeners=PLAINTEXT://{LOOPBACK}:{plain},SASL_SSL://{LOOPBACK}:{port}
controller.listener.names=CONTROLLER
inter.broker.listener.name=PLAINTEXT
listener.security.protocol.map=CONTROLLER:PLAINTEXT,PLAINTEXT:PLAINTEXT,SASL_SSL:SASL_SSL
ssl.keystore.type=PEM
ssl.keystore.location={}
sasl.enabled.mechanisms={PLAIN},{SHA256},{SHA512}
listener.name.sasl_ssl.plain.sasl.jaas.config=org.apache.kafka.common.security.plain.PlainLoginModule required user_{USER}=\"{PASSWORD}\";
listener.name.sasl_ssl.scram-sha-256.sasl.jaas.config=org.apache.kafka.common.security.scram.ScramLoginModule required;
listener.name.sasl_ssl.scram-sha-512.sasl.jaas.config=org.apache.kafka.common.security.scram.ScramLoginModule required;
log.dirs={}
num.partitions=1
transaction.state.log.replication.factor=1
transaction.state.log.min.isr=1
transaction.state.log.num.partitions=3
offsets.topic.replication.factor=1
offsets.topic.num.partitions=3
group.initial.rebalance.delay.ms=0
auto.create.topics.enable=false
", pem.display(), logs.display())).unwrap();
    let java = || {
        let mut cmd = Command::new("java");
        cmd.current_dir(dir.path())
            .args(["-Xmx512m", "-cp", &format!("{home}/libs/*")]);
        cmd
    };
    let status = java()
        .args([
            "kafka.tools.StorageTool",
            "format",
            "-t",
            "q1Sh-9_ISia_zwGINzRvyQ",
            "-c",
        ])
        .arg(&props)
        .args([
            "--add-scram",
            &format!("{SHA256}=[name={USER},password={PASSWORD}]"),
            "--add-scram",
            &format!("{SHA512}=[name={USER},password={PASSWORD}]"),
        ])
        .stdout(Stdio::null())
        .status()
        .unwrap();
    assert!(status.success());
    drop(listeners);
    let mut launch = java();
    launch.arg("kafka.Kafka").arg(props).stdout(Stdio::null());
    let child = launch.spawn().unwrap();
    let mut broker = Broker {
        child,
        controller,
        launch,
        port,
        anchor,
        cert: cert.der().to_vec(),
        public_key: key.public_key_raw().to_vec(),
        _dir: dir,
    };
    broker.wait_ready();
    broker
}

struct Connection {
    channel: channel::Channel,
}

impl Drop for Connection {
    fn drop(&mut self) {
        channel::channel_close(&mut self.channel);
    }
}

impl Connection {
    fn open(broker: &Broker, routes: &mut Routes, node: i64, mode: Mechanism) -> Self {
        let mut host = Vec::new();
        let port = channel::routes_endpoint(routes, node, &mut host).unwrap();
        assert_eq!(host, LOOPBACK.as_bytes());
        assert_eq!(port, i64::from(broker.port));
        let ip = std::str::from_utf8(&host)
            .unwrap()
            .parse::<std::net::Ipv4Addr>()
            .unwrap();
        let channel = channel::channel_dial(
            &ip.octets(),
            u16::try_from(port).unwrap(),
            0,
            TIMEOUT_MS,
            HOST.as_bytes(),
            &broker.cert,
            &broker.public_key,
        )
        .unwrap();
        let mut conn = Self { channel };
        let count = channel::channel_negotiate(
            &mut conn.channel,
            DISCOVERY_ID,
            CLIENT_ID,
            MAX_FRAME as u64,
        )
        .unwrap();
        assert!(count > 0);
        // Local rejection must leave the connection usable for SASL.
        let mut invalid =
            wire::kw_req_metadata(METADATA_VERSION, conn.channel.next_id(), CLIENT_ID, b"test")
                .unwrap();
        invalid[VERSION_AT..VERSION_AT + size_of::<i16>()]
            .copy_from_slice(&UNSUPPORTED_VERSION.to_be_bytes());
        assert_eq!(
            channel::channel_call(&mut conn.channel, &invalid, MAX_FRAME as u64),
            Err(channel::ChannelError::UnsupportedApiVersion {
                key: METADATA_KEY,
                version: i64::from(UNSUPPORTED_VERSION)
            })
        );
        let stale =
            wire::kw_req_metadata(METADATA_VERSION, DISCOVERY_ID, CLIENT_ID, b"test").unwrap();
        assert!(matches!(
            conn.channel.request(&stale, MAX_FRAME as u64),
            Err(channel::ChannelError::ChannelWire {
                error: channel::vesper__flux_2wire__KwErr::WireProtocol(_)
            })
        ));
        assert_eq!(conn.channel.next_id(), DISCOVERY_ID + 1);
        conn.authenticate(mode);
        channel::routes_connection(routes, node, true).unwrap();
        conn
    }

    fn establish(broker: &Broker, routes: &mut Routes, node: i64, mode: Mechanism) -> Self {
        let mut host = Vec::new();
        let port = channel::routes_endpoint(routes, node, &mut host).unwrap();
        assert_eq!(host, LOOPBACK.as_bytes());
        assert_eq!(port, i64::from(broker.port));
        let ip = std::str::from_utf8(&host)
            .unwrap()
            .parse::<std::net::Ipv4Addr>()
            .unwrap();
        let mut endpoints = channel::endpoints_new();
        // A refused address must not consume the whole connect budget.
        endpoints
            .add(&std::net::Ipv6Addr::LOCALHOST.octets(), 0, 0)
            .unwrap();
        endpoints.add(&ip.octets(), broker.port, 0).unwrap();
        let mut trust = channel::trust_store_new(false);
        assert!(channel::trust_store_anchor(&mut trust, &broker.anchor));
        let channel = channel::channel_connect_trusted(
            &endpoints,
            TIMEOUT_MS,
            HOST.as_bytes(),
            &mut trust,
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_secs(),
            CLIENT_ID,
            Some(mode),
            USER.as_bytes(),
            PASSWORD.as_bytes(),
            ROUNDS_LIMIT,
            MAX_FRAME as u64,
        )
        .unwrap();
        assert!(channel.as_ref().negotiated());
        assert!(!channel.as_ref().versions().is_empty());
        channel::routes_connection(routes, node, true).unwrap();
        Self { channel }
    }

    fn call<E: std::fmt::Debug>(
        &mut self,
        request: impl FnOnce(i64) -> Result<Vec<u8>, E>,
    ) -> Vec<u8> {
        let bytes = request(self.channel.next_id()).unwrap();
        self.channel.request(&bytes, MAX_FRAME as u64).unwrap()
    }

    fn authenticate(&mut self, mechanism: Mechanism) {
        let initial = self.channel.next_id();
        let last = channel::channel_authenticate(
            &mut self.channel,
            mechanism,
            initial,
            CLIENT_ID,
            USER.as_bytes(),
            PASSWORD.as_bytes(),
            ROUNDS_LIMIT,
            MAX_FRAME as u64,
        )
        .unwrap();
        let additional_requests = match mechanism {
            Mechanism::Plain => 1,
            Mechanism::Scram256 | Mechanism::Scram512 => 2,
        };
        assert_eq!(last, initial + additional_requests);
        assert_eq!(self.channel.next_id(), last + 1);
    }

    fn wait_leaders(&mut self, routes: &mut Routes, topic: &[u8]) {
        channel::channel_wait_leaders(
            &mut self.channel,
            routes,
            CLIENT_ID,
            topic,
            1,
            MAX_FRAME as u64,
            START_TIMEOUT.as_millis() as u64,
        )
        .unwrap();
    }

    fn join(
        &mut self,
        routes: &mut Routes,
        topic: &[u8],
        node: i64,
    ) -> channel::vesper__flux_2client__Member {
        let mut member = channel::membership_new(
            topic,
            false,
            &[],
            GROUP_SESSION_MS,
            GROUP_REBALANCE_MS,
            topic,
            &[topic.len() as u64],
            &[PARTITION],
        )
        .unwrap();
        self.channel
            .join_group(
                routes,
                &mut member,
                node,
                CLIENT_ID,
                MAX_FRAME as u64,
                START_TIMEOUT.as_millis() as u64,
            )
            .unwrap();
        assert_eq!(member.as_ref().owned().to_vec(), [0]);
        self.channel
            .heartbeat(&mut member, CLIENT_ID, MAX_FRAME as u64)
            .unwrap();
        assert_eq!(
            channel::membership_poll(&member, 0, None),
            Ok(channel::vesper__flux_2client__GroupAction::PollRecords)
        );
        member
    }

    fn prepare(
        producer: &mut channel::vesper__flux_2client__Producer,
        topic: &[u8],
        value: &[u8],
    ) -> Vec<u8> {
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64;
        let mut raw = vec![0; value.len() + RECORD_OVERHEAD];
        let n = wire::kw_encode_records(
            value,
            &[ts, -1, value.len() as i64, 0],
            &[],
            1,
            ts,
            &mut raw,
        );
        raw.truncate(n as usize);
        let packed = wire::kw_gzip_encode(&raw);
        channel::transaction_prepare(producer, topic, PARTITION, &packed, GZIP, 1, ts, ts).unwrap()
    }

    fn transactions(&mut self, routes: &mut Routes, topic: &[u8], node: i64) -> i64 {
        let member = self.join(routes, topic, node);
        let init = |conn: &mut Self, routes: &mut Routes| {
            conn.channel
                .init_transaction(
                    routes,
                    topic,
                    TRANSACTION_TIMEOUT_MS,
                    node,
                    CLIENT_ID,
                    MAX_FRAME as u64,
                    START_TIMEOUT.as_millis() as u64,
                )
                .unwrap()
        };
        // Delay the original producer's registration until a new incarnation
        // has acquired the transactional ID. Only the first attempt goes on wire.
        let mut stale = init(self, routes);
        channel::transaction_begin(&mut stale).unwrap();
        let mut producer = init(self, routes);
        assert_eq!(stale.as_ref().id(), producer.as_ref().id());
        assert!(producer.as_ref().epoch() > stale.as_ref().epoch());
        const PRODUCER_FENCED: i64 = 90;
        for local in [false, true] {
            let before = self.channel.next_id();
            let error = self
                .channel
                .add_partition(
                    routes,
                    &mut stale,
                    topic,
                    PARTITION,
                    CLIENT_ID,
                    MAX_FRAME as u64,
                    START_TIMEOUT.as_millis() as u64,
                )
                .unwrap_err();
            assert!(
                matches!(
                    error,
                    channel::ChannelError::ChannelWire {
                        error: channel::vesper__flux_2wire__KwErr::BrokerCode {
                            code: PRODUCER_FENCED,
                            ..
                        },
                    }
                ),
                "{error:?}"
            );
            assert!(stale.as_ref().fenced());
            assert_eq!(self.channel.next_id(), before + i64::from(!local));
        }

        // Hold a fully prepared second batch while the broker aborts the
        // open transaction and hands its transactional ID to a successor.
        channel::transaction_begin(&mut producer).unwrap();
        self.channel
            .add_partition(
                routes,
                &mut producer,
                topic,
                PARTITION,
                CLIENT_ID,
                MAX_FRAME as u64,
                START_TIMEOUT.as_millis() as u64,
            )
            .unwrap();

        let first = Self::prepare(&mut producer, topic, b"superseded");
        let start = self
            .channel
            .deliver(
                &mut producer,
                topic,
                PARTITION,
                &first,
                CLIENT_ID,
                MAX_FRAME as u64,
            )
            .unwrap();
        let delayed = Self::prepare(&mut producer, topic, b"delayed");
        assert_eq!(self.offset(topic, LATEST, true), start);
        let mut zombie = producer;
        let mut producer = init(self, routes);
        assert!(
            producer.as_ref().id() != zombie.as_ref().id()
                || producer.as_ref().epoch() > zombie.as_ref().epoch()
        );
        const INVALID_PRODUCER_EPOCH: i64 = 47;
        for local in [false, true] {
            let before = self.channel.next_id();
            let error = self
                .channel
                .deliver(
                    &mut zombie,
                    topic,
                    PARTITION,
                    &delayed,
                    CLIENT_ID,
                    MAX_FRAME as u64,
                )
                .unwrap_err();
            let expected = if local {
                PRODUCER_FENCED
            } else {
                INVALID_PRODUCER_EPOCH
            };
            assert!(
                matches!(
                    error,
                    channel::ChannelError::ChannelWire {
                        error: channel::vesper__flux_2wire__KwErr::BrokerCode { code, .. },
                    } if code == expected
                ),
                "{error:?}"
            );
            assert!(zombie.as_ref().fenced());
            assert_eq!(self.channel.next_id(), before + i64::from(!local));
        }
        let before = self.channel.next_id();
        let error = self
            .channel
            .end_transaction(&mut zombie, true, CLIENT_ID, MAX_FRAME as u64)
            .unwrap_err();
        assert!(
            matches!(
                error,
                channel::ChannelError::ChannelWire {
                    error: channel::vesper__flux_2wire__KwErr::BrokerCode {
                        code: PRODUCER_FENCED,
                        ..
                    },
                }
            ),
            "{error:?}"
        );
        assert_eq!(self.channel.next_id(), before);

        for commit in [false, true] {
            channel::transaction_begin(&mut producer).unwrap();
            self.channel
                .add_partition(
                    routes,
                    &mut producer,
                    topic,
                    PARTITION,
                    CLIENT_ID,
                    MAX_FRAME as u64,
                    START_TIMEOUT.as_millis() as u64,
                )
                .unwrap();
            let value: &[u8] = if commit { b"committed" } else { b"aborted" };
            let batch = Self::prepare(&mut producer, topic, value);
            let mut deliver = || {
                self.channel
                    .deliver(
                        &mut producer,
                        topic,
                        PARTITION,
                        &batch,
                        CLIENT_ID,
                        MAX_FRAME as u64,
                    )
                    .unwrap()
            };
            let first = deliver();
            assert!(first >= 0);

            let duplicate = deliver();
            assert!(duplicate == first || duplicate == -1);
            self.channel
                .finish_offsets(
                    routes,
                    &mut producer,
                    &member,
                    topic,
                    &[topic.len() as u64, 0],
                    &[PARTITION, first + 1],
                    commit,
                    CLIENT_ID,
                    MAX_FRAME as u64,
                    START_TIMEOUT.as_millis() as u64,
                )
                .unwrap();
            assert!(!producer.as_ref().active());
            let mut reply = Vec::new();
            let offsets = self
                .channel
                .offset_fetch(
                    routes,
                    CLIENT_ID,
                    topic,
                    topic,
                    &[PARTITION],
                    MAX_FRAME as u64,
                    START_TIMEOUT.as_millis() as u64,
                    &mut reply,
                )
                .unwrap();
            assert_eq!(offsets, wire::kw_resp_offset_fetch(&reply).unwrap());
            if commit {
                assert_eq!(&offsets[..2], &[PARTITION, first + 1]);
            } else {
                assert!(offsets.is_empty());
            }
        }
        self.channel
            .leave(&member, CLIENT_ID, MAX_FRAME as u64)
            .unwrap();
        self.verify_transactions(topic, start);
        start
    }

    fn verify_transactions(&mut self, topic: &[u8], start: i64) {
        // Cross both abort markers before reading the successor's commit.
        // A rejected delayed batch must be absent even without isolation.
        let deadline = Instant::now() + START_TIMEOUT;
        for committed in [true, false] {
            let result = loop {
                let result = self
                    .channel
                    .fetch(
                        CLIENT_ID,
                        topic,
                        PARTITION,
                        start,
                        committed,
                        MAX_FRAME as u64,
                        MAX_FRAME as u64,
                        &[],
                    )
                    .unwrap();
                let view = result.as_ref();
                if view.has_end()
                    && view.last_stable() == view.high_watermark()
                    && view.end() == view.high_watermark()
                {
                    break result;
                }
                assert!(Instant::now() < deadline, "waiting for transaction markers");
                std::thread::sleep(PROBE_DELAY);
            };
            let rows = result.as_ref().records().to_vec();
            let data = result.as_ref().payload().to_vec();
            let (records, remainder) = rows.as_chunks::<RECORD_WORDS>();
            assert!(remainder.is_empty());
            let values: Vec<_> = records
                .iter()
                .map(|row| {
                    let at = row[VALUE_AT] as usize;
                    &data[at..at + row[VALUE_LENGTH] as usize]
                })
                .collect();
            if committed {
                assert_eq!(values, [b"committed"]);
            } else {
                assert_eq!(values, [b"superseded".as_slice(), b"aborted", b"committed"]);
            }
        }
    }

    fn offset(&mut self, topic: &[u8], timestamp: i64, committed: bool) -> i64 {
        self.channel
            .list_offset(
                CLIENT_ID,
                topic,
                PARTITION,
                timestamp,
                committed,
                MAX_FRAME as u64,
            )
            .unwrap()
    }

    fn release_prefix(&mut self, topic: &[u8], start: i64) {
        assert!(start > 0);
        let end = self.offset(topic, LATEST, true);
        assert!(end > start);
        assert_eq!(self.offset(topic, EARLIEST, false), 0);
        let before = self.channel.next_id();
        assert!(
            self.channel
                .delete_records(CLIENT_ID, topic, PARTITION, -1, MAX_FRAME as u64)
                .is_err()
        );
        assert_eq!(self.channel.next_id(), before);
        // The second frame is durable but has no checkpoint yet.
        use client::repr::Position;
        const FINGERPRINT: [u8; 32] = [7; 32];
        const BINDINGS: u64 = 1;
        const MAX_EPOCHS: u64 = 2;
        let header =
            client::source_index_header(&FINGERPRINT, &[Position { offset: 0, lsn: 0 }]).unwrap();
        let mut index =
            client::source_index_open(&header, &FINGERPRINT, BINDINGS, MAX_EPOCHS).unwrap();
        let mut file = tempfile::NamedTempFile::new().unwrap();
        use std::io::Write;
        file.write_all(&header).unwrap();
        for offset in [start, end] {
            let frame = client::source_index_frame(
                &index,
                &[Position {
                    offset,
                    lsn: offset as u64,
                }],
            )
            .unwrap();
            file.write_all(&frame).unwrap();
            file.as_file().sync_all().unwrap();
            client::source_index_accept(&mut index, &frame).unwrap();
        }
        let bytes = std::fs::read(file.path()).unwrap();
        let release = |channel: &mut channel::Channel, bytes: &[u8], binding, epoch| {
            channel.release_source(
                CLIENT_ID,
                topic,
                PARTITION,
                bytes,
                &FINGERPRINT,
                BINDINGS,
                MAX_EPOCHS,
                binding,
                epoch,
                MAX_FRAME as u64,
            )
        };
        for (data, binding, epoch) in [
            (&bytes[..bytes.len() - 1], 0, 1),
            (&bytes[..], BINDINGS, 0),
            (&bytes[..], 0, MAX_EPOCHS),
        ] {
            assert!(matches!(
                release(&mut self.channel, data, binding, epoch),
                Err(channel::ChannelError::SourceIndexError { .. })
            ));
            assert_eq!(self.channel.next_id(), before);
        }
        assert_eq!(release(&mut self.channel, &bytes, 0, 0).unwrap(), start);
        for committed in [false, true] {
            assert_eq!(self.offset(topic, EARLIEST, committed), start);
            assert_eq!(self.offset(topic, LATEST, committed), end);
        }
        self.verify_transactions(topic, start);
    }

    fn round_trip(&mut self, topic: &[u8], partition: i64, codec: i64, offset: i64) {
        let value = topic.repeat(10000);
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64;
        let meta = [ts, -1, value.len() as i64, 0];
        let mut raw = vec![0; value.len() + RECORD_OVERHEAD];
        let n = wire::kw_encode_records(&value, &meta, &[], 1, ts, &mut raw);
        raw.truncate(n as usize);
        let packed = match codec {
            GZIP => wire::kw_gzip_encode(&raw),
            SNAPPY => wire::kw_snappy_encode(&raw),
            LZ4 => wire::kw_lz4_encode(&raw),
            ZSTD => wire::kw_zstd_encode(&raw).unwrap(),
            _ => unreachable!(),
        };
        let batch = wire::kw_batch_frame(&packed, codec, 1, ts, ts, -1, -1, -1).unwrap();
        let body = self.call(|corr| {
            wire::kw_req_produce(
                PRODUCE_VERSION,
                corr,
                CLIENT_ID,
                false,
                &[],
                topic,
                partition,
                &batch,
            )
        });
        let result = wire::kw_resp_produce(&body, partition).unwrap();
        // Present, no error, expected base offset.
        assert_eq!(&result[..3], &[1, 0, offset]);
        let body = self.call(|corr| {
            wire::kw_req_fetch(
                FETCH_VERSION,
                corr,
                CLIENT_ID,
                topic,
                partition,
                offset,
                MAX_FRAME as i64,
                false,
            )
        });
        let fetch = wire::kw_resp_fetch(&body, partition);
        let start = fetch[FETCH_DATA] as usize;
        let batch = &body[start..start + fetch[FETCH_LEN] as usize];
        let header = wire::kw_batch_head(batch, 0);
        assert_eq!(header[BATCH_CRC], header[COMPUTED_CRC]);
        let payload = &batch[BATCH_HEADER_BYTES..];
        let decoded = match codec {
            GZIP => wire::kw_gzip_decode(payload, n),
            SNAPPY => wire::kw_snappy_decode(payload, n),
            LZ4 => wire::kw_lz4_decode(payload, n),
            ZSTD => wire::kw_zstd_decode(payload, n),
            _ => unreachable!(),
        }
        .unwrap();
        assert_eq!(decoded, raw);
        let received = client::client_fetch(&body, partition, n, false).unwrap();
        assert_eq!(received.as_ref().payload().to_vec(), raw);
        assert_eq!(received.as_ref().end(), offset + 1);
        let mut record = [0; RECORD_WORDS];
        let status = wire::kw_decode_records(
            &decoded,
            1,
            offset,
            ts,
            0,
            &mut [0; CURSOR_WORDS],
            &mut record,
            &mut [],
            &mut [-1],
        );
        assert_eq!(status, 0);
        let start = record[VALUE_AT] as usize;
        assert_eq!(
            &decoded[start..start + record[VALUE_LENGTH] as usize],
            value
        );
    }
}

#[test]
fn partition_endpoints_across_two_brokers() {
    const TOPIC: &[u8] = b"two-brokers";
    const PARTITIONS: i64 = 2;
    let first = start(None);
    let mut second = start(Some(first.controller));
    let mut routes = channel::routes_new();
    let bootstrap = channel::routes_bootstrap(&mut routes, LOOPBACK.as_bytes(), first.port.into());
    let mut discovery = Connection::open(&first, &mut routes, bootstrap, Mechanism::Scram256);
    discovery
        .channel
        .create_topic(CLIENT_ID, TOPIC, PARTITIONS, MAX_FRAME as u64)
        .unwrap();
    let mut leaders = Vec::new();
    let before = discovery.channel.next_id();
    for invalid in [-1, i64::from(i32::MAX) + 1] {
        let mut host = b"stale".to_vec();
        let mut port = i64::from(first.port);
        assert!(matches!(
            discovery.channel.partition_endpoint(
                &mut routes,
                CLIENT_ID,
                TOPIC,
                invalid,
                MAX_FRAME as u64,
                START_TIMEOUT.as_millis() as u64,
                &mut host,
                &mut port
            ),
            Err(channel::ChannelError::InvalidEndpoint)
        ));
        assert!(host.is_empty());
        assert_eq!(port, 0);
        assert_eq!(discovery.channel.next_id(), before);
    }
    for partition in 0..PARTITIONS {
        let mut host = Vec::new();
        let mut port = 0;
        let before = discovery.channel.next_id();
        let node = discovery
            .channel
            .partition_endpoint(
                &mut routes,
                CLIENT_ID,
                TOPIC,
                partition,
                MAX_FRAME as u64,
                START_TIMEOUT.as_millis() as u64,
                &mut host,
                &mut port,
            )
            .unwrap();
        if partition != PARTITION {
            assert_eq!(before, discovery.channel.next_id());
        }
        leaders.push(node);
        let peer = match node {
            CONTROLLER_NODE => &first,
            SECOND_NODE => &second,
            _ => panic!("unexpected partition leader {node}"),
        };
        assert_eq!(host, LOOPBACK.as_bytes());
        assert_eq!(port, i64::from(peer.port));
        let mut conn = Connection::establish(peer, &mut routes, node, Mechanism::Scram256);
        conn.round_trip(TOPIC, partition, ZSTD, 0);
        assert_eq!(
            conn.channel
                .list_offset(CLIENT_ID, TOPIC, partition, LATEST, false, MAX_FRAME as u64)
                .unwrap(),
            1
        );
        drop(conn);
        channel::routes_connection(&mut routes, node, false).unwrap();
    }
    // A request sent to the bootstrap broker for the other leader's
    // partition must invalidate stale routes before the next lookup.
    const NOT_LEADER_OR_FOLLOWER: i64 = 6;
    let remote = leaders
        .iter()
        .position(|&node| node == SECOND_NODE)
        .unwrap() as i64;
    let response =
        discovery
            .channel
            .list_offset(CLIENT_ID, TOPIC, remote, LATEST, false, MAX_FRAME as u64);
    let Err(channel::ChannelError::ChannelWire {
        error: channel::vesper__flux_2wire__KwErr::BrokerCode { code, .. },
    }) = response
    else {
        panic!("expected a Kafka routing error, got {response:?}");
    };
    assert_eq!(code, NOT_LEADER_OR_FOLLOWER);
    let delay = channel::routes_retry(&mut routes, false, code, false, 0);
    assert!(delay > 0);
    assert_eq!(channel::routes_partitions(&routes, TOPIC), 0);
    std::thread::sleep(Duration::from_millis(delay));
    let mut host = Vec::new();
    let mut port = 0;
    assert_eq!(
        discovery
            .channel
            .partition_endpoint(
                &mut routes,
                CLIENT_ID,
                TOPIC,
                remote,
                MAX_FRAME as u64,
                START_TIMEOUT.as_millis() as u64,
                &mut host,
                &mut port
            )
            .unwrap(),
        SECOND_NODE
    );
    assert_eq!(port, i64::from(second.port));
    assert_eq!(host, LOOPBACK.as_bytes());
    leaders.sort_unstable();
    assert_eq!(leaders, [CONTROLLER_NODE, SECOND_NODE]);

    const REPLICATED: &[u8] = b"replicated";
    const REPLICAS: i64 = 2;
    let before = discovery.channel.next_id();
    for replicas in [0, -1, i64::from(i16::MAX) + 1] {
        assert!(matches!(
            discovery.channel.replicated_topic(
                CLIENT_ID,
                REPLICATED,
                PARTITIONS,
                replicas,
                MAX_FRAME as u64
            ),
            Err(channel::ChannelError::ChannelWire {
                error: channel::vesper__flux_2wire__KwErr::InvalidFrame
            })
        ));
        assert_eq!(before, discovery.channel.next_id());
    }
    discovery
        .channel
        .replicated_topic(
            CLIENT_ID,
            REPLICATED,
            PARTITIONS,
            REPLICAS,
            MAX_FRAME as u64,
        )
        .unwrap();
    discovery
        .channel
        .wait_leaders(
            &mut routes,
            CLIENT_ID,
            REPLICATED,
            PARTITIONS as u64,
            MAX_FRAME as u64,
            START_TIMEOUT.as_millis() as u64,
        )
        .unwrap();
    let moved = (0..PARTITIONS)
        .find(|&p| channel::routes_leader(&routes, REPLICATED, p) == Some(SECOND_NODE))
        .expect("a replicated partition led by the second broker");
    let mut writer = Connection::establish(&second, &mut routes, SECOND_NODE, Mechanism::Scram256);
    writer.round_trip(REPLICATED, moved, ZSTD, 0);
    let fetch = |conn: &mut Connection| {
        let batch = conn
            .channel
            .fetch(
                CLIENT_ID,
                REPLICATED,
                moved,
                0,
                true,
                MAX_FRAME as u64,
                MAX_FRAME as u64,
                &[],
            )
            .unwrap();
        let view = batch.as_ref();
        assert_eq!(view.high_watermark(), 1);
        assert_eq!(view.end(), 1);
        view.payload().to_vec()
    };
    let acknowledged = fetch(&mut writer);
    assert!(!acknowledged.is_empty());
    second.crash();
    drop(writer);
    channel::routes_connection(&mut routes, SECOND_NODE, false).unwrap();
    assert_eq!(
        discovery
            .channel
            .wait_successor(
                &mut routes,
                CLIENT_ID,
                REPLICATED,
                moved,
                SECOND_NODE,
                MAX_FRAME as u64,
                START_TIMEOUT.as_millis() as u64,
            )
            .unwrap(),
        CONTROLLER_NODE
    );
    assert_eq!(
        channel::routes_leader(&routes, REPLICATED, moved),
        Some(CONTROLLER_NODE)
    );
    assert_eq!(fetch(&mut discovery), acknowledged);
    discovery.round_trip(REPLICATED, moved, ZSTD, 1);
}

#[test]
fn native_sasl_ssl_against_apache_kafka() {
    let mut broker = start(None);
    for (mechanism, mode) in [
        (PLAIN, Mechanism::Plain),
        (SHA256, Mechanism::Scram256),
        (SHA512, Mechanism::Scram512),
    ] {
        let mut routes = channel::routes_new();
        let bootstrap =
            channel::routes_bootstrap(&mut routes, LOOPBACK.as_bytes(), broker.port.into());
        assert_eq!(channel::routes_candidates(&routes), [bootstrap]);
        let mut conn = Connection::open(&broker, &mut routes, bootstrap, mode);
        // Start at the signed boundary and exercise a negative ID on the wire.
        let count = channel::channel_negotiate(
            &mut conn.channel,
            i64::from(i32::MAX),
            CLIENT_ID,
            MAX_FRAME as u64,
        )
        .unwrap();
        assert!(count > 0);
        assert_eq!(conn.channel.next_id(), i64::from(i32::MIN));
        let topic = mechanism.as_bytes();
        conn.channel
            .create_topic(CLIENT_ID, topic, 1, MAX_FRAME as u64)
            .unwrap();
        conn.wait_leaders(&mut routes, topic);
        assert_eq!(channel::routes_partitions(&routes, topic), 1);
        let leader = channel::routes_leader(&routes, topic, PARTITION).unwrap();
        // Lose the bootstrap stream after discovery. I/O recovery clears
        // routes but retains learned broker addresses for reconnection.
        drop(conn);
        let delay = channel::routes_retry(&mut routes, true, 0, false, 0);
        assert!(delay > 0);
        std::thread::sleep(Duration::from_millis(delay));
        assert_eq!(channel::routes_candidates(&routes), [leader, bootstrap]);
        let mut conn = Connection::open(&broker, &mut routes, leader, mode);
        let next_id = conn.channel.next_id();
        conn.wait_leaders(&mut routes, topic);
        assert_eq!(
            channel::routes_leader(&routes, topic, PARTITION),
            Some(leader)
        );
        drop(conn);
        channel::routes_connection(&mut routes, leader, false).unwrap();
        let mut conn = Connection::establish(&broker, &mut routes, leader, mode);
        assert_eq!(conn.channel.next_id(), next_id);
        conn.wait_leaders(&mut routes, topic);
        for (offset, codec) in [GZIP, SNAPPY, LZ4, ZSTD].into_iter().enumerate() {
            conn.round_trip(mechanism.as_bytes(), PARTITION, codec, offset as i64);
        }
        let start = conn.transactions(&mut routes, topic, leader);
        if mechanism == SHA512 {
            broker.crash();
            let failed = conn.channel.fetch(
                CLIENT_ID,
                topic,
                PARTITION,
                start,
                true,
                MAX_FRAME as u64,
                MAX_FRAME as u64,
                &[],
            );
            assert!(matches!(
                failed,
                Err(channel::ChannelError::ChannelTransport { .. }
                    | channel::ChannelError::ChannelTls { .. })
            ));
            assert!(channel::routes_retry(&mut routes, true, 0, false, 0) > 0);
            assert_eq!(channel::routes_leader(&routes, topic, PARTITION), None);
            drop(conn);
            broker.restart();
            let mut recovered = Connection::establish(&broker, &mut routes, leader, mode);
            recovered.wait_leaders(&mut routes, topic);
            assert_eq!(
                channel::routes_leader(&routes, topic, PARTITION),
                Some(leader)
            );
            recovered.verify_transactions(topic, start);
            recovered.release_prefix(topic, start);
            eprintln!(
                "Kafka restarted on preserved storage and Vesper recovered both isolation levels"
            );
        } else {
            conn.release_prefix(topic, start);
        }
        eprintln!(
            "Apache Kafka accepted native {mechanism}, discovery, reconnect, four compressed Produce/Fetch pairs, delayed batch fencing, duplicate delivery, abort and commit"
        );
    }
}
