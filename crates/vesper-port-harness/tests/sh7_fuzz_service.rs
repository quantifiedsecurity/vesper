//! Check the long-lived native SH7 service, including the process and
//! linker boundary. Run with VESPER_SH7_NATIVE and VESPER_PORT_COMPILER
//! pointing at the candidate and independent Rust CLI respectively.
use std::env;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use vesper_port_harness::COMPILER_ENV;

const CANDIDATE_ENV: &str = "VESPER_SH7_NATIVE";
const SOURCE: &str = "../../tests/fixtures/integration_b/fuzz.ves";
const DRAW_FUEL: &str = "1000";
const EXHAUSTED_FUEL: &str = "1";

// Interleave instrumented and plain images of the same function, revisit
// old ids after errors and traps, and reuse an image with a new public id.
const CAMPAIGN: &str = r#"{"op":"native","name":"ignore","tail":"","args":[{"carrier":"u64","value":5}]}
{"op":"native","name":"clamp","tail":"-> i64","args":[{"carrier":"i64","value":18446744073709551615},{"carrier":"i64","value":5}]}
{"op":"coverage","name":"clamp"}
{"op":"coverage_run","id":0,"args":[5,2]}
{"op":"coverage_run","id":0,"args":[5,2],"shadow":true}
{"op":"coverage","name":"midpoint"}
{"op":"coverage_run","id":1,"args":[255,1]}
{"op":"coverage_run","id":1,"args":[50,6]}
{"op":"coverage_run","id":1,"args":[0,256]}
{"op":"coverage_run","id":1,"args":[]}
{"op":"coverage_run","id":42,"args":[]}
{"op":"coverage_run","args":[]}
{"op":"native","name":"clamp","args":[]}
{"op":"native","name":"clamp","tail":"-> i64","args":[1,2]}
{"op":"native","name":"clamp","tail":"-> i64","args":[{"carrier":"str","value":2}]}
{"op":"coverage","name":"unknown"}
{"op":"native","name":"midpoint","tail":"-> u8 eff [Fail[ArithOverflow]]","args":[{"carrier":"u8","value":1},{"carrier":"u8","value":2}]}
{"op":"coverage","name":"takes_tuple"}
{"op":"coverage_run","id":42,"args":[{"carrier":"u8","value":2}]}
{"op":"native","name":"missing","tail":"-> i64","args":[]}
{"op":"native","name":"clamp","tail":"-> i64","args":[]}
{"op":"native","name":"clamp","tail":"-> i64","args":[{"carrier":"u8","value":2},{"carrier":"u8","value":8}]}
{"op":"native","name":"clamp","tail":"-> u64","args":[{"carrier":"i64","value":2},{"carrier":"i64","value":8}]}
{"op":"native","name":"not_magic","tail":"-> bool","args":[{"carrier":"u64","value":4660},{"carrier":"bool","value":1}]}
{"op":"native","name":"not_magic","tail":"-> bool","args":[{"carrier":"u64","value":4660},{"carrier":"bool","value":0}]}
{"op":"coverage","name":"clamp"}
{"op":"coverage_run","id":2,"args":[1,2]}
{"op":"coverage_run","id":0,"args":[5,2]}
{"op":"eval","name":"clamp","args":[{"carrier":"i64","value":5},{"carrier":"i64","value":2}]}
"#;
const EXHAUSTION: &str = r#"{"op":"coverage","name":"midpoint"}
{"op":"coverage_run","id":0,"args":[5,2]}
{"op":"coverage_run","id":0,"args":[5,2],"shadow":true}
"#;

const BATCH_SOURCE: &str = r#"fn one(x: i64) -> i32 { wrapping_i32(x) }
fn small(x: u64) -> u16 { wrapping_u16(x) }
fn f() -> f64 { 3.5 }
fn tuple(x: u64) -> (u64, u64) { (x, x) }
fn rec(x: u64) -> u64 { if x == 0 { x } else { rec(0) } }
fn forever() -> u64 { loop {} }
fn half() -> f32 { 0.5 }
fn signed(x: i64) -> i8 { wrapping_i8(x) }
fn first(x: u64) -> u64 { second(x) }
fn second(x: u64) -> u64 { if x == 0 { x } else { first(0) } }
fn nothing() {}
"#;
const BATCH: &str = r#"{"op":"native","name":"one","tail":"-> i32","args":[{"carrier":"i64","value":458705}]}
{"op":"native","name":"small","tail":"-> u16","args":[{"carrier":"u64","value":458705}]}
{"op":"native","name":"f","tail":"-> f64","args":[]}
{"op":"native","name":"tuple","tail":"-> (u64, u64)","args":[{"carrier":"u64","value":458705}]}
{"op":"native","name":"rec","tail":"-> u64","args":[{"carrier":"u64","value":458705}]}
{"op":"native","name":"forever","tail":"-> u64","args":[]}
{"op":"native","name":"signed","tail":"-> i8","args":[{"carrier":"i64","value":255}]}
{"op":"native","name":"half","tail":"-> f32","args":[]}
{"op":"native","name":"first","tail":"-> u64","args":[{"carrier":"u64","value":1}]}
{"op":"native","name":"nothing","tail":"","args":[]}
"#;

fn run(compiler: &Path, source: &Path, fuel: &str, requests: &str) -> String {
    let mut child = Command::new(compiler)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args(["tool-facts", "fuzz-serve", "--source"])
        .arg(source)
        .args(["--fuel", fuel])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(requests.as_bytes())
        .unwrap();
    let result = child.wait_with_output().unwrap();
    assert!(
        result.status.success() && result.stderr.is_empty(),
        "{compiler:?}: {:?} {}",
        result.status,
        String::from_utf8_lossy(&result.stderr)
    );
    let reply = String::from_utf8(result.stdout).unwrap();
    assert_eq!(
        reply.lines().count(),
        requests.lines().count() + 1,
        "{reply}"
    );
    reply
}

#[test]
#[ignore = "requires the SH7 native executable and the independent Rust compiler"]
fn sh7_native_campaigns_match_rust() {
    let reference = env::var_os(COMPILER_ENV).expect(COMPILER_ENV);
    let native = env::var_os(CANDIDATE_ENV).expect(CANDIDATE_ENV);
    let reference = Path::new(&reference).canonicalize().unwrap();
    let native = Path::new(&native).canonicalize().unwrap();
    assert_ne!(reference, native);
    let scratch = tempfile::tempdir().unwrap();
    let batch = scratch.path().join("batch.ves");
    std::fs::write(&batch, BATCH_SOURCE).unwrap();
    for (source, fuel, requests) in [
        (Path::new(SOURCE), DRAW_FUEL, CAMPAIGN),
        (Path::new(SOURCE), EXHAUSTED_FUEL, EXHAUSTION),
        (batch.as_path(), DRAW_FUEL, BATCH),
    ] {
        let expected = run(&reference, source, fuel, requests);
        let actual = run(&native, source, fuel, requests);
        for (index, (left, right)) in expected.lines().zip(actual.lines()).enumerate() {
            assert_eq!(left, right, "fuel {fuel}, reply {index}");
        }
        assert_eq!(expected, actual);
    }
}
