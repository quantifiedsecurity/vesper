//! Integration B (#136): `vesper replay` over Chrono `.vchrono` bundles.
mod support;

use std::{
    fs,
    path::PathBuf,
    process::Output,
    sync::atomic::{AtomicU64, Ordering},
};
use vesper_chrono::{Bundle, BundleKey, FlightRecorder, HopKind, RecorderConfig, RedactionPolicy};

const KEY: [u8; 32] = [7; 32];

fn key_hex() -> String {
    KEY.iter().map(|b| format!("{b:02x}")).collect()
}

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "vesper-replay-cli-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
    fn write(&self, name: &str, bytes: &[u8]) -> String {
        let path = self.0.join(name);
        fs::write(&path, bytes).unwrap();
        path.to_string_lossy().into_owned()
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn vesper(args: &[&str]) -> Output {
    support::vesper().args(args).output().unwrap()
}

fn text(o: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

/// Seven records: an effect, two writes to place 0xAB (seq 2 and 5), an
/// obligation minted at 3 and discharged at 6 (or leaked), a snapshot, a
/// digest record.
fn bundle(leak: bool) -> Vec<u8> {
    let mut rec = FlightRecorder::new(RecorderConfig::small()).unwrap();
    rec.record_effect(1, 1, 3, 4, b"hello").unwrap();
    rec.record_inout_write(1, 2, 0xAB, 9).unwrap();
    let id = rec.mint_obligation(1, 3, 1, None).unwrap();
    rec.capture_snapshot(4, b"img").unwrap();
    rec.record_inout_write(2, 5, 0xAB, 10).unwrap();
    let kind = if leak {
        HopKind::Leak
    } else {
        HopKind::UnpackDischarge
    };
    rec.record_obligation_hop(1, 6, id, kind, 2).unwrap();
    rec.record_effect_digest(1, 7, 3, 4, b"digest me").unwrap();
    Bundle::capture(&rec, &RedactionPolicy::new(), b"meta")
        .seal(&BundleKey::new(KEY))
        .unwrap()
}

#[test]
fn lens_dap_reverse_watchpoints() {
    use serde_json::{Value, json};
    use std::io::{BufRead, BufReader, Read, Write};
    use std::process::Stdio;

    let temp = Temp::new();
    let mut rec = FlightRecorder::new(RecorderConfig::small()).unwrap();
    rec.record_effect(1, 1, 3, 4, b"start").unwrap();
    rec.record_inout_write(1, 2, 0xab, 9).unwrap();
    rec.record_inout_write(3, 3, u64::MAX, 8).unwrap();
    rec.capture_snapshot(4, b"img").unwrap();
    rec.record_inout_write(2, 5, 0xab, 10).unwrap();
    rec.record_inout_write(u64::MAX, 6, u64::MAX, 11).unwrap();
    let bytes = Bundle::capture(&rec, &RedactionPolicy::new(), b"meta")
        .seal(&BundleKey::new(KEY))
        .unwrap();
    let file = temp.write("run.vchrono", &bytes);
    let key = temp.write("key", &KEY);
    let mut child = support::vesper()
        .args(["replay", &file, "--key-file", &key, "--dap"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut client = child.stdin.take().unwrap();
    let mut reader = BufReader::new(child.stdout.take().unwrap());
    let mut seq = 0;
    let mut send = |command: &str, arguments: Value| {
        seq += 1;
        let body = json!({"seq":seq, "type":"request", "command":command, "arguments":arguments})
            .to_string();
        write!(client, "Content-Length: {}\r\n\r\n{}", body.len(), body).unwrap();
        client.flush().unwrap();
    };
    let mut received = 0;
    let mut read = || {
        const LENGTH: &str = "Content-Length: ";
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        let len = line
            .trim_end()
            .strip_prefix(LENGTH)
            .unwrap_or_else(|| panic!("bad header {line:?}"))
            .parse()
            .unwrap();
        line.clear();
        reader.read_line(&mut line).unwrap();
        assert_eq!(line, "\r\n");
        let mut buf = vec![0; len];
        reader.read_exact(&mut buf).unwrap();
        let m: Value = serde_json::from_slice(&buf).unwrap();
        received += 1;
        assert_eq!(m["seq"], received);
        m
    };
    // Force the first frame to span multiple reads.
    send(
        "initialize",
        json!({"adapterID":"lens", "clientName":"x".repeat(10_000)}),
    );
    let init = read();
    assert_eq!(init["request_seq"], 1);
    assert_eq!(init["body"]["supportsDataBreakpoints"], true);
    assert_eq!(init["body"]["supportsStepBack"], true);
    send("launch", json!({}));
    assert_eq!(read()["success"], true);
    assert_eq!(read()["event"], "initialized");
    send("dataBreakpointInfo", json!({"name":"0xab"}));
    let id = read()["body"]["dataId"].clone();
    assert_eq!(id, "171");
    send("dataBreakpointInfo", json!({"name":"18446744073709551616"}));
    assert_eq!(read()["body"]["dataId"], Value::Null);
    send(
        "setDataBreakpoints",
        json!({"breakpoints":[
            {"dataId":id, "accessType":"read"}, {"dataId":id, "accessType":"write"},
            {"dataId":"0xffffffffffffffff"}, {"dataId":u64::MAX.to_string()}
        ]}),
    );
    let bp = read();
    assert_eq!(bp["body"]["breakpoints"][0]["verified"], false);
    assert_eq!(bp["body"]["breakpoints"][1]["verified"], true);
    send("configurationDone", json!({}));
    assert_eq!(read()["success"], true);
    assert_eq!(read()["body"]["reason"], "entry");
    send("reverseContinue", json!({"threadId":2}));
    assert_eq!(read()["success"], false);
    send("reverseContinue", json!({"threadId":1}));
    assert_eq!(read()["success"], true);
    let latest = read();
    assert_eq!(latest["body"]["lamportSeq"], "6");
    assert_eq!(latest["body"]["placeHash"], u64::MAX.to_string());
    assert_eq!(latest["body"]["fiberId"], u64::MAX.to_string());
    assert_eq!(latest["body"]["hitBreakpointIds"], json!([3, 4]));
    // Replacement removes both watches for the write at sequence 3.
    send(
        "setDataBreakpoints",
        json!({"breakpoints":[
            {"dataId":id, "condition":"false"}, {"dataId":id}
        ]}),
    );
    assert_eq!(read()["body"]["breakpoints"][0]["verified"], false);
    for (seq, fiber, span, epoch) in [("5", "2", 10, 1), ("2", "1", 9, 0)] {
        send("reverseContinue", json!({"threadId":1}));
        assert_eq!(read()["success"], true);
        let hit = read();
        assert_eq!(hit["event"], "stopped");
        assert_eq!(hit["body"]["reason"], "data breakpoint");
        assert_eq!(hit["body"]["hitBreakpointIds"], json!([2]));
        assert_eq!(hit["body"]["lamportSeq"], seq);
        assert_eq!(hit["body"]["fiberId"], fiber);
        assert_eq!(hit["body"]["sourceSpanId"], span);
        assert_eq!(hit["body"]["epochId"], epoch);
    }
    send("reverseContinue", json!({"threadId":1}));
    assert_eq!(read()["success"], false);
    send("stepBack", json!({"threadId":1}));
    assert_eq!(read()["success"], true);
    assert_eq!(read()["body"]["lamportSeq"], "1");
    send("disconnect", json!({}));
    assert_eq!(read()["success"], true);
    assert!(child.wait().unwrap().success());
}

#[test]
fn lens_dap_rejects_bad_authentication_and_invalid_frames_without_stdout() {
    use std::io::Write;
    use std::process::Stdio;
    let temp = Temp::new();
    let file = temp.write("run.vchrono", &bundle(false));
    let wrong = "00".repeat(KEY.len());
    let rejected = vesper(&["replay", &file, "--key", &wrong, "--dap"]);
    assert!(!rejected.status.success());
    assert!(rejected.stdout.is_empty());
    assert!(text(&rejected).contains("Bundle(Authentication)"));
    for frame in [
        "Content-Length: 40\r\n\r\n{}",
        "Content-Length: 2\r\nContent-Length: 2\r\n\r\n{}",
        "Content-Length: 2\r\n\r\n{}",
    ] {
        let mut child = support::vesper()
            .args(["replay", &file, "--key", &key_hex(), "--dap"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(frame.as_bytes())
            .unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
        assert!(
            text(&output).contains("Lens DAP request"),
            "{}",
            text(&output)
        );
    }
}

#[test]
fn replay_verifies_replays_and_answers_queries() {
    let temp = Temp::new();
    let file = temp.write("run.vchrono", &bundle(false));
    let key = key_hex();
    let o = vesper(&[
        "replay",
        &file,
        "--key",
        &key,
        "--timeline",
        "--watch",
        "0xab",
        "--lineage",
        "1",
    ]);
    let t = text(&o);
    assert!(o.status.success(), "{t}");
    assert!(
        t.contains("bundle verified: records 1..8 (7 retained, 0 evicted), 1 snapshot(s)"),
        "{t}"
    );
    assert!(
        t.contains("replayed 7 record(s) from the initial state; transcript "),
        "{t}"
    );
    assert!(t.contains("inout-write"), "{t}");
    assert!(t.contains(" digest "), "{t}");
    assert!(
        t.contains("watch 0xab: last write before seq 8 at seq 5"),
        "{t}"
    );
    assert!(t.contains("fiber 2"), "{t}");
    assert!(
        t.contains("obligations: 0 open, 0 leaked, lineage complete"),
        "{t}"
    );
    assert!(t.contains("lineage 1: obligation 1"), "{t}");
    assert!(t.contains("UnpackDischarge"), "{t}");
    // Reverse watch from an earlier cursor finds the earlier write.
    let o = vesper(&[
        "replay", &file, "--key", &key, "--watch", "0xab", "--before", "5",
    ]);
    assert!(
        text(&o).contains("last write before seq 5 at seq 2"),
        "{}",
        text(&o)
    );
    // Replay is deterministic.
    let a = vesper(&["replay", &file, "--key", &key]);
    let b = vesper(&["replay", &file, "--key", &key]);
    assert_eq!(a.stdout, b.stdout);
    // The key may come from a file, raw or hex.
    let raw = temp.write("key.bin", &KEY);
    assert!(
        vesper(&["replay", &file, "--key-file", &raw])
            .status
            .success()
    );
    let hex = temp.write("key.txt", format!("{key}\n").as_bytes());
    assert!(
        vesper(&["replay", &file, "--key-file", &hex])
            .status
            .success()
    );
}

#[test]
fn replay_rejects_wrong_keys_tampering_and_leaks() {
    let temp = Temp::new();
    let mut bytes = bundle(false);
    let file = temp.write("run.vchrono", &bytes);
    let wrong: String = "00".repeat(32);
    let o = vesper(&["replay", &file, "--key", &wrong]);
    assert!(!o.status.success());
    assert!(text(&o).contains("Bundle(Authentication)"), "{}", text(&o));
    let middle = bytes.len() / 2;
    bytes[middle] ^= 1;
    let tampered = temp.write("tampered.vchrono", &bytes);
    let o = vesper(&["replay", &tampered, "--key", &key_hex()]);
    assert!(!o.status.success());
    assert!(text(&o).contains("Bundle(Authentication)"), "{}", text(&o));
    let leaked = temp.write("leak.vchrono", &bundle(true));
    let o = vesper(&["replay", &leaked, "--key", &key_hex()]);
    let t = text(&o);
    assert!(!o.status.success(), "{t}");
    assert!(t.contains("obligations: 0 open, 1 leaked"), "{t}");
    assert!(t.contains("replay: 1 obligation(s) leaked: [1]"), "{t}");
}

#[test]
fn replay_reports_typed_usage_errors() {
    let temp = Temp::new();
    let file = temp.write("run.vchrono", &bundle(false));
    for (args, message) in [
        (vec!["replay"], "missing bundle"),
        (vec!["replay", file.as_str()], "replay requires --key"),
        (
            vec!["replay", &file, "--key", &key_hex(), "--dap", "--timeline"],
            "--dap cannot be combined",
        ),
        (
            vec!["replay", file.as_str(), "--key", "abc"],
            "64 hex digits",
        ),
        (
            vec![
                "replay",
                file.as_str(),
                "--key",
                &key_hex(),
                "--before",
                "3",
            ],
            "--before requires --watch",
        ),
        (
            vec![
                "replay",
                file.as_str(),
                "--key",
                &key_hex(),
                "--watch",
                "0x99",
            ],
            "watch 0x99",
        ),
        (
            vec![
                "replay",
                file.as_str(),
                "--key",
                &key_hex(),
                "--lineage",
                "42",
            ],
            "lineage 42",
        ),
        (
            vec!["replay", file.as_str(), "--nope"],
            "unknown replay option",
        ),
    ] {
        let o = vesper(&args);
        assert!(!o.status.success(), "{args:?}: {}", text(&o));
        assert!(text(&o).contains(message), "{args:?}: {}", text(&o));
    }
}
