use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::Command;
use vesper_tempest::{MAX_PREFIX_BYTES, Report, run};

const EXE: &str = env!("CARGO_BIN_EXE_vesper-tempest");
const CLUSTERS: [u32; 3] = [3, 5, 7];
const LEADER_READS_PER_EPOCH: usize = 3;
// TempestOpWireRecord, Chapter 25.2.
const RECORD_BYTES: usize = 40;
const EVENTS_PER_OP: usize = 2;
const TIME: usize = 8;
const PROCESS: usize = 16;
const KIND: usize = 20;
const READ: u8 = 2;
const APPEND: u8 = 1;
const PHASE: usize = 21;
const ERROR: usize = 22;
const PAYLOAD: usize = 32;
const INVOKE: u8 = 0;
const SUCCEEDED: u8 = 1;
const INDETERMINATE: u8 = 3;
const CRASH_UNCERTAIN: u16 = 13;

fn check_history(report: &Report) {
    let mut retired = BTreeSet::new();
    let mut time = 0;
    let (records, remainder) = report.wire_history.as_chunks::<RECORD_BYTES>();
    assert!(remainder.is_empty());
    let leader_reads = LEADER_READS_PER_EPOCH * report.epochs.len();
    let operations = report.committed.len() + leader_reads + report.final_reads.len();
    assert_eq!(records.len(), operations * EVENTS_PER_OP);
    let mut open = BTreeMap::new();
    let mut invoked = 0;
    let mut overlapping_read = None;
    let mut concurrent_reads = 0;
    let mut appends = Vec::new();
    let mut processes = BTreeSet::new();
    for row in records {
        let op = u64::from_le_bytes(row[..TIME].try_into().unwrap()) as usize;
        let now = u64::from_le_bytes(row[TIME..PROCESS].try_into().unwrap());
        let process = u32::from_le_bytes(row[PROCESS..][..size_of::<u32>()].try_into().unwrap());
        assert!(!retired.contains(&process), "indeterminate client reused");
        assert!(now >= time);
        time = now;
        if row[PHASE] == INVOKE {
            assert_eq!(op, invoked);
            invoked += 1;
            assert!(processes.insert(process), "concurrent use of one client");
            open.insert(op, (process, row[KIND]));
            if row[KIND] == APPEND {
                appends.push(u64::from_le_bytes(row[PAYLOAD..].try_into().unwrap()));
            }
            continue;
        }
        assert_eq!(open.remove(&op), Some((process, row[KIND])));
        assert!(processes.remove(&process));
        let payload = u64::from_le_bytes(row[PAYLOAD..].try_into().unwrap());
        if row[PHASE] == INDETERMINATE {
            let epoch = &report.epochs[retired.len()];
            let cut = &epoch.recoveries[0];
            assert_eq!(now, cut.cut_ns);
            assert_eq!(
                process,
                retired.len() as u32 * report.nodes + epoch.previous_leader
            );
            assert!(retired.insert(process));
            assert_eq!(row[KIND], APPEND);
            assert_eq!(
                &row[ERROR..][..size_of::<u16>()],
                &CRASH_UNCERTAIN.to_le_bytes()
            );
            assert_eq!(report.committed[cut.recovered_prefix.len()], payload);
        } else {
            assert_eq!(row[PHASE], SUCCEEDED);
            if row[KIND] == APPEND && !open.is_empty() {
                let (&index, &(reader, kind)) = open.first_key_value().unwrap();
                assert_ne!(reader, process);
                assert_eq!(kind, READ);
                assert!(overlapping_read.replace(index).is_none());
            }
            if Some(op) == overlapping_read {
                let cut = &report.epochs[concurrent_reads].recoveries[0];
                assert_eq!(payload as usize + 1, cut.recovered_prefix.len());
                overlapping_read = None;
                concurrent_reads += 1;
            }
        }
    }
    assert!(open.is_empty() && processes.is_empty() && overlapping_read.is_none());
    assert_eq!(concurrent_reads, report.epochs.len());
    assert_eq!(retired.len(), report.epochs.len());
    assert_eq!(
        appends, report.committed,
        "a client append was lost or replayed"
    );
}

fn check_recoveries(report: &Report) {
    let [first, overlap, last] = report.epochs.as_slice() else {
        panic!("expected three recovery epochs");
    };
    assert_eq!(first.new_leader, overlap.previous_leader);
    assert_eq!(overlap.new_leader, last.previous_leader);
    assert!(!first.quorum_lost && !last.quorum_lost);
    assert_eq!(first.recoveries.len(), 1);
    assert_eq!(last.recoveries.len(), 1);
    let [a, b] = overlap.recoveries.as_slice() else {
        panic!("expected overlapping outages");
    };
    assert_eq!(b.node, first.previous_leader);
    assert!(a.cut_ns < b.cut_ns && b.cut_ns < a.reopened_ns && a.reopened_ns < b.reopened_ns);
    assert_eq!(a.recovered_prefix, b.recovered_prefix);
    assert_eq!(overlap.quorum_lost, report.nodes == 3);
    assert_eq!(overlap.elected_ns >= a.reopened_ns, overlap.quorum_lost);
    assert!(overlap.elected_ns < b.reopened_ns);
    let mut previous_len = 0;
    let mut previous_deadline = 0;
    for epoch in &report.epochs {
        assert_eq!(epoch.recoveries[0].node, epoch.previous_leader);
        for r in &epoch.recoveries {
            assert_ne!(r.node, epoch.new_leader);
            assert!(previous_deadline < r.cut_ns && r.cut_ns <= epoch.elected_ns);
            assert!(r.cut_ns < r.reopened_ns && r.reopened_ns < epoch.quiesced_ns);
            assert!(report.committed.starts_with(&r.recovered_prefix));
            assert!(r.recovered_prefix.len() > previous_len);
            assert!(epoch.committed_len > r.recovered_prefix.len() + 1);
        }
        previous_len = epoch.committed_len;
        previous_deadline = epoch.quiesced_ns;
    }
    assert!(report.blocked_rpcs > 0 && report.checks > 0);
    assert_eq!(report.committed.len(), last.committed_len);
    assert_eq!(
        report.final_reads,
        vec![report.committed.clone(); report.nodes as usize]
    );
}

#[test]
fn sweep_wal_prefixes_through_headers_and_payloads() {
    for nodes in CLUSTERS {
        let mut reused = false;
        for seed in 0..MAX_PREFIX_BYTES {
            let report = run(Path::new(EXE), nodes, seed)
                .unwrap_or_else(|e| panic!("nodes {nodes}, seed {seed}: {e:#}"));
            assert_eq!(
                u64::from(report.epochs[0].recoveries[0].torn_bytes),
                seed + 1
            );
            reused |= report.epochs[1].recoveries[1].reused_wal;
            check_recoveries(&report);
            check_history(&report);
        }
        assert!(reused, "expected a short overwrite on a recovered node");
    }
}

#[test]
fn cli_seed_replays_the_report_and_binary_history() {
    for (nodes, seed) in [(3, 42), (5, 1), (7, u64::MAX)] {
        replay(nodes, seed);
    }
}

fn replay(nodes: u32, seed: u64) {
    let dir = tempfile::tempdir().unwrap();
    let history = dir.path().join("events.bin");
    let expected = run(Path::new(EXE), nodes, seed).unwrap();
    check_recoveries(&expected);
    check_history(&expected);
    let output = Command::new(EXE)
        .args([nodes.to_string(), seed.to_string()])
        .arg(&history)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8(output.stdout).unwrap().trim(),
        serde_json::to_string(&expected).unwrap()
    );
    assert_eq!(std::fs::read(history).unwrap(), expected.wire_history);
}

#[test]
fn unsupported_cluster_sizes_fail_before_launch() {
    for nodes in [0, 1, 2, 4, 8, u32::MAX] {
        assert!(run(Path::new(EXE), nodes, 1).is_err());
    }
}
