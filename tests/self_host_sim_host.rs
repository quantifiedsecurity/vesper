//! `vesper sim-host` of the Rust-free vesper (#6622): `@vesper/sim-host`
//! (packages/vesper-sim-host) against `src/sim_host.rs`, the host the Rust
//! compiler serves, over request streams.
//!
//! Both sides serve a whole stream: Rust's `serve` is included from
//! `src/sim_host.rs` itself and Vesper's `sim_host_run` is JIT-compiled.
//! They must end the same way (end of input, or the error that stopped the
//! host), with the same reply lines and the same error text. A stream the
//! Vesper host declines (`SERVE_DECLINED`: a request that needs the
//! evaluator's suspension at external operations, #2053, or a world the
//! Vesper checker does not collect) is skipped and counted.
//!
//! - `programs_load_as_the_rust_host_loads_them`: `load` of every
//!   single-file source of the corpus, with and without a syntax error
//!   appended: the `rejected` diagnostics or the `loaded` world facts.
//! - `protocol_answers_as_the_rust_host_answers`: the requests of the
//!   protocol, hand written: framing (blank lines, CRLF, no final newline),
//!   malformed JSON and UTF-8, unknown and malformed requests, malformed
//!   values of every tag, and the requests that need no machine.
#[path = "common/check_harness.rs"]
mod check_harness;
#[allow(dead_code)]
#[path = "../src/sim_host.rs"]
mod sim_host;

use check_harness::*;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The statuses of `sim_host_serve`.
const SERVE_OK: u64 = 0;
const SERVE_FAILED: u64 = 1;
const SERVE_DECLINED: u64 = 2;
/// The directories whose single-file sources are loaded.
const CORPUS_ROOTS: &[&str] = &["examples", "tests/fixtures"];
/// Sources larger than this are not loaded (the corpus tests' bound).
const MAX_SOURCE_BYTES: u64 = 256 * 1024;
/// Appended to a source to give it a syntax error.
const SYNTAX_ERROR: &str = "\nfn broken( {\n";
/// The fewest `load` requests the Vesper host must answer (not decline)
/// over the whole corpus: the corpus programs it collects and the sources
/// it rejects. A run that keeps every n-th source ([`STRIDE_ENV`]) must
/// answer the n-th part of it.
const MIN_ANSWERED_LOADS: usize = 1000;
/// The fewest protocol cases the Vesper host must answer.
const MIN_ANSWERED_PROTOCOL: usize = 40;
/// The fewest suspension flows the Vesper host must answer.
const MIN_ANSWERED_SUSPENSION: usize = 20;
/// Keeps every n-th source when set (callgrind, Bazel's memory budget): the
/// harness's variable.
const STRIDE_ENV: &str = "CHECK_HARNESS_STRIDE";
/// Cases shown when they differ.
const MAX_SHOWN: usize = 40;
/// The stack of the test threads: the Rust checker recurses deeply.
const STACK_BYTES: usize = 512 * 1024 * 1024;

fn sim_host() -> &'static Entry {
    static ENTRY: OnceLock<Entry> = OnceLock::new();
    ENTRY.get_or_init(|| Package::load("packages/vesper-sim-host").entry("sim_host_run", !no_opt()))
}

fn no_opt() -> bool {
    std::env::var_os("SIM_HOST_NO_OPT").is_some()
}

/// What a host did with a stream: the status, the reply lines and the error.
#[derive(Debug, PartialEq, Eq)]
struct Served {
    status: u64,
    out: String,
    error: String,
}

fn rust_serves(stream: &[u8]) -> Served {
    let mut out = Vec::new();
    let result = sim_host::serve(stream, &mut out);
    let (status, error) = match result {
        Ok(()) => (SERVE_OK, String::new()),
        Err(e) => (SERVE_FAILED, e),
    };
    Served {
        status,
        out: String::from_utf8_lossy(&out).into_owned(),
        error,
    }
}

fn vesper_serves(stream: &[u8]) -> Served {
    let words = sim_host().words(stream);
    let status = words[0];
    // Two `pack_text` packings follow: the replies, then the error.
    let text = |from: usize| -> (String, usize) {
        let len = words[from] as usize;
        let count = len.div_ceil(8);
        let bytes: Vec<u8> = words[from + 1..from + 1 + count]
            .iter()
            .flat_map(|w| w.to_le_bytes())
            .take(len)
            .collect();
        (
            String::from_utf8_lossy(&bytes).into_owned(),
            from + 1 + count,
        )
    };
    let (out, next) = text(1);
    let (error, _) = text(next);
    Served { status, out, error }
}

/// Compares the hosts on each stream; returns (answered, declined).
fn compare(label: &str, streams: &[(String, Vec<u8>)]) -> (usize, usize) {
    let (mut answered, mut declined) = (0, 0);
    let mut shown = Vec::new();
    for (name, stream) in streams {
        let ours = vesper_serves(stream);
        if ours.status == SERVE_DECLINED {
            declined += 1;
            eprintln!("{label}: declined {name}");
            continue;
        }
        answered += 1;
        let theirs = rust_serves(stream);
        if ours != theirs && shown.len() < MAX_SHOWN {
            shown.push(format!(
                "{name}\n=== stream\n{}\n=== vesper\n{ours:?}\n=== rust\n{theirs:?}",
                String::from_utf8_lossy(stream)
            ));
        }
        if ours != theirs && shown.len() >= MAX_SHOWN {
            break;
        }
    }
    eprintln!("{label}: {answered} answered, {declined} declined");
    assert!(shown.is_empty(), "{label}:\n{}", shown.join("\n"));
    (answered, declined)
}

fn with_large_stack(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new()
        .stack_size(STACK_BYTES)
        .spawn(f)
        .unwrap()
        .join()
        .unwrap_or_else(|e| std::panic::resume_unwind(e));
}

fn load_request(source: &str) -> Vec<u8> {
    let mut line = serde_json::json!({ "load": { "source": source } }).to_string();
    line.push('\n');
    line.into_bytes()
}

/// Every n-th corpus source is kept: [`STRIDE_ENV`], or 1.
fn stride() -> usize {
    std::env::var(STRIDE_ENV)
        .ok()
        .and_then(|s| s.parse::<usize>().ok())
        .filter(|n| *n > 0)
        .unwrap_or(1)
}

/// Every single-file source under the corpus roots, in path order.
fn corpus_sources(repo: &Path) -> Vec<(String, String)> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        let entries = std::fs::read_dir(dir)
            .unwrap_or_else(|e| panic!("read {}: {e}", dir.display()))
            .map(|e| e.unwrap_or_else(|e| panic!("entry of {}: {e}", dir.display())));
        for entry in entries {
            let path = entry.path();
            if path.is_dir() {
                // A Loom package is not a single-file program.
                if path.join("Loom.toml").is_file() {
                    continue;
                }
                walk(&path, out);
            } else if path.extension().is_some_and(|x| x == "ves") {
                out.push(path);
            }
        }
    }
    let mut files = Vec::new();
    for root in CORPUS_ROOTS {
        walk(&repo.join(root), &mut files);
    }
    files.sort();
    let stride = stride();
    files
        .into_iter()
        .enumerate()
        .filter(|(i, _)| i % stride == 0)
        .map(|(_, p)| p)
        .filter(|p| p.metadata().is_ok_and(|m| m.len() <= MAX_SOURCE_BYTES))
        .filter_map(|p| {
            let text = std::fs::read_to_string(&p).ok()?;
            let name = p
                .strip_prefix(repo)
                .ok()?
                .to_string_lossy()
                .replace('\\', "/");
            Some((name, text))
        })
        .collect()
}

#[test]
fn programs_load_as_the_rust_host_loads_them() {
    with_large_stack(|| {
        let repo = repo();
        let mut streams = Vec::new();
        for (name, text) in corpus_sources(&repo) {
            streams.push((name.clone(), load_request(&text)));
            streams.push((
                format!("{name} + syntax error"),
                load_request(&format!("{text}{SYNTAX_ERROR}")),
            ));
        }
        let (answered, _) = compare("load", &streams);
        let floor = MIN_ANSWERED_LOADS / stride();
        assert!(
            answered >= floor,
            "{answered} loads answered, fewer than {floor}"
        );
    });
}

/// The program of the Rust host's own test: a linear effect with an `inout`
/// operation.
const NET_PROGRAM: &str = "linear effect Net { fn fill(inout slot: u64) -> bool; }
fn main() -> u64 eff [Net] { let mut slot: u64 = 1; let ok = Net::fill(inout slot); if ok { slot } else { 0 } }";

/// A program with data, generics and a linear effect with a payload.
const WIDE_PROGRAM: &str = "copy struct Point { x: i64, y: i64 }
enum Shape { Dot(Point), Line(Point, Point), Named { label: Str } }
linear effect Store[T] { fn put(sink value: T) -> u64; fn get(in key: u64) -> Option[T]; }
fn first[T](in items: Slice[T]) -> Option[T] { Option::None }
fn area(in s: Shape) -> i64 { 0 }
fn run(in n: u64) -> u64 eff [Store[Point]] { n }";

fn protocol_cases() -> Vec<(String, String)> {
    let mut cases: Vec<(String, String)> = Vec::new();
    let mut add = |name: &str, stream: String| cases.push((name.to_owned(), stream));
    let load = |source: &str| serde_json::json!({ "load": { "source": source } }).to_string();
    let lines = |parts: &[&str]| parts.iter().map(|p| format!("{p}\n")).collect::<String>();
    // Framing.
    add("empty", String::new());
    add("blank lines", "\n  \n\t\n\r\n".into());
    add("unicode blank", "\u{a0}\u{2003}\u{3000}\n".into());
    add("no final newline", load("fn main() -> u64 { 1 }"));
    add(
        "crlf",
        format!(
            "{}\r\n{}\r\n",
            load("fn main() -> u64 { 1 }"),
            r#"{"drop":{"machine":1}}"#
        ),
    );
    add(
        "final cr kept",
        format!("{}\r", load("fn main() -> u64 { 1 }")),
    );
    // Malformed JSON: serde's messages and positions.
    for (name, line) in [
        ("junk", "nope"),
        ("truncated", r#"{"load":"#),
        ("trailing", r#"{"drop":{}} x"#),
        ("trailing comma", r#"{"drop":{},}"#),
        ("bad escape", r#"{"load":{"source":"\q"}}"#),
        ("control", "{\"load\":{\"source\":\"a\tb\"}}"),
        ("lone surrogate", r#"{"load":{"source":"\ud800"}}"#),
        ("number", r#"{"drop":{"machine":01}}"#),
        ("float", r#"{"drop":{"machine":1.}}"#),
        ("deep", &"[".repeat(200)),
    ] {
        add(name, lines(&[line]));
    }
    add(
        "good then junk",
        lines(&[r#"{"drop":{"machine":1}}"#, "nope"]),
    );
    // Requests that are not one object.
    for (name, line) in [
        ("array", "[]"),
        ("number request", "7"),
        ("null request", "null"),
        ("string request", "\"load\""),
        ("empty object", "{}"),
        ("unknown", r#"{"launch":{}}"#),
        ("unknown escaped", r#"{"la\"unch":{}}"#),
        ("two members", r#"{"zeta":{},"alpha":{}}"#),
        ("two members known", r#"{"resume":{},"begin":{}}"#),
        ("repeated member", r#"{"drop":{},"drop":{"machine":1}}"#),
        ("drop", r#"{"drop":{"machine":3}}"#),
        ("drop no body", r#"{"drop":null}"#),
    ] {
        add(name, lines(&[line]));
    }
    // `load`.
    add("load no source", lines(&[r#"{"load":{}}"#]));
    add("load source number", lines(&[r#"{"load":{"source":1}}"#]));
    add("load null", lines(&[r#"{"load":null}"#]));
    add(
        "load rejected",
        lines(&[&load("fn main() -> u64 { nope }")]),
    );
    add("load syntax", lines(&[&load("fn main( {")]));
    add(
        "load twice",
        lines(&[&load(NET_PROGRAM), &load(NET_PROGRAM)]),
    );
    add(
        "load after rejected",
        lines(&[
            &load("fn main() -> u64 { nope }"),
            &load("fn main() -> u64 { 1 }"),
        ]),
    );
    add("load net", lines(&[&load(NET_PROGRAM)]));
    add("load wide", lines(&[&load(WIDE_PROGRAM)]));
    // `begin`, `write`, `resume` before and after a load, with no machine.
    for (name, line) in [
        (
            "begin before load",
            r#"{"begin":{"machine":1,"entry":"main","arguments":[]}}"#,
        ),
        ("begin empty", r#"{"begin":{}}"#),
        (
            "write none",
            r#"{"write":{"machine":1,"index":0,"value":{"u":[1,64]}}}"#,
        ),
        ("write empty", r#"{"write":{}}"#),
        ("resume empty", r#"{"resume":{}}"#),
        (
            "resume none",
            r#"{"resume":{"machine":1,"value":{"b":true}}}"#,
        ),
        ("resume no value", r#"{"resume":{"machine":1}}"#),
    ] {
        add(name, lines(&[line]));
    }
    let net = load(NET_PROGRAM);
    for (name, line) in [
        (
            "begin no machine",
            r#"{"begin":{"entry":"main","arguments":[]}}"#,
        ),
        (
            "begin no entry",
            r#"{"begin":{"machine":1,"arguments":[]}}"#,
        ),
        (
            "begin no arguments",
            r#"{"begin":{"machine":1,"entry":"main"}}"#,
        ),
        (
            "begin entry number",
            r#"{"begin":{"machine":1,"entry":2,"arguments":[]}}"#,
        ),
        (
            "begin machine negative",
            r#"{"begin":{"machine":-1,"entry":"main","arguments":[]}}"#,
        ),
        (
            "begin arguments object",
            r#"{"begin":{"machine":1,"entry":"main","arguments":{}}}"#,
        ),
        (
            "begin bad argument",
            r#"{"begin":{"machine":1,"entry":"main","arguments":[{"u":[1,64]},7]}}"#,
        ),
        (
            "begin first bad argument",
            r#"{"begin":{"machine":1,"entry":"main","arguments":[{"zz":1},7]}}"#,
        ),
        (
            "write after load",
            r#"{"write":{"machine":1,"index":0,"value":{"u":[1,64]}}}"#,
        ),
        (
            "resume after load",
            r#"{"resume":{"machine":1,"value":{"b":true}}}"#,
        ),
    ] {
        add(name, lines(&[&net, line]));
    }
    // Malformed values of every tag, as `begin` arguments and `resume`
    // values.
    let values = [
        "7",
        "null",
        "\"s\"",
        "[]",
        "{}",
        r#"{"i":1,"u":[1,64]}"#,
        r#"{"i":"x"}"#,
        r#"{"i":true}"#,
        r#"{"i":9223372036854775808}"#,
        r#"{"i":9223372036854775807}"#,
        r#"{"u":1}"#,
        r#"{"u":[1]}"#,
        r#"{"u":[1,2,3]}"#,
        r#"{"u":["a",64]}"#,
        r#"{"u":[1,4294967296]}"#,
        r#"{"u":[1,4294967295]}"#,
        r#"{"u":[18446744073709551615,64]}"#,
        r#"{"s":[1,"x"]}"#,
        r#"{"s":[9223372036854775808,64]}"#,
        r#"{"s":[9223372036854775807,64]}"#,
        r#"{"f":"x"}"#,
        r#"{"f":4607182418800017408}"#,
        r#"{"b":1}"#,
        r#"{"b":false}"#,
        r#"{"str":1}"#,
        r#"{"str":"é\n\u0001"}"#,
        r#"{"t":1}"#,
        r#"{"t":[]}"#,
        r#"{"t":[{"b":true},{"i":"x"}]}"#,
        r#"{"t":[{"t":[{"zz":[1,2]}]}]}"#,
        r#"{"d":1}"#,
        r#"{"d":[1,2,3]}"#,
        r#"{"d":["T","C",{},false]}"#,
        r#"{"d":["T","C",{},true]}"#,
        r#"{"d":["T","C",{},1]}"#,
        r#"{"d":["T","C",{}]}"#,
        r#"{"d":["T","C",1,false]}"#,
        r#"{"d":["T","C",{"b":{"b":1},"a":{"zz":2}},false]}"#,
        r#"{"d":["T","C",{"x":{"b":true}},false]}"#,
        r#"{"d":[1,"C",{},false]}"#,
        r#"{"d":["T",1,{},false]}"#,
        r#"{"o":"opaque"}"#,
        r#"{"zz":{"b":[1,{"a":null,"B":"x"}]}}"#,
    ];
    for (i, value) in values.iter().enumerate() {
        add(
            &format!("begin argument {i}"),
            lines(&[
                &net,
                &format!(r#"{{"begin":{{"machine":1,"entry":"main","arguments":[{value}]}}}}"#),
            ]),
        );
        add(
            &format!("resume value {i}"),
            lines(&[&format!(r#"{{"resume":{{"machine":1,"value":{value}}}}}"#)]),
        );
    }
    cases
}

/// The first suspension a source task reaches and the replies after it:
/// programs with linear effects, driven as a session drives them.
const PULSE_PROGRAM: &str = "copy struct Block { lo: u64, hi: u64 } copy enum Io { Got(u64), IoFailed(u64), IoCancelled } copy enum Tick { Ticked, TickFailed(u32), TickCancelled } linear effect Pulse { fn pause() -> Tick; fn read(inout buf: Block) -> Io; } linear effect Ask { fn ask() -> u64; } fn tick() -> u64 eff [Pulse] { match Pulse::pause() { Ticked => 1, TickFailed(c) => 2, TickCancelled => 3, } } fn two() -> u64 eff [Pulse] { wrapping_add(tick(), wrapping_mul(tick(), 10)) } fn reads() -> u64 eff [Pulse] { let mut buf = Block { lo: 1, hi: 2 }; let r = Pulse::read(inout buf); match r { Got(n) => wrapping_add(n, buf.hi), IoFailed(c) => c, IoCancelled => 0, } } fn handled() -> u64 eff [Pulse] { handle Ask in { wrapping_add(Ask::ask(), wrapping_mul(Ask::ask(), 100)) } with { return v => v, ask(k) => { let x = tick(); k(wrapping_add(x, 10)) }, } } fn with_args(a: u64, b: u8, flag: bool, pair: (u32, bool)) -> u64 eff [Pulse] { let t = tick(); if flag { wrapping_add(a, t) } else { wrapping_add(widen_u64(b), t) } } fn plain() -> u64 { 7 } fn forever() -> u64 eff [Pulse] { loop { let t = tick(); } }";
const PLAIN_EFFECT_PROGRAM: &str =
    "effect Plain { fn go() -> u64; } fn main() -> u64 eff [Plain] { Plain::go() }";

fn suspension_cases() -> Vec<(String, String)> {
    let mut cases: Vec<(String, String)> = Vec::new();
    let mut add = |name: &str, stream: String| cases.push((name.to_owned(), stream));
    let load = |source: &str| serde_json::json!({ "load": { "source": source } }).to_string();
    let lines = |parts: &[String]| parts.iter().map(|p| format!("{p}\n")).collect::<String>();
    let begin = |machine: u64, entry: &str, arguments: &str, extra: &str| {
        format!(
            r#"{{"begin":{{"machine":{machine},"entry":"{entry}","arguments":[{arguments}]{extra}}}}}"#
        )
    };
    let resume = |machine: u64, value: &str| {
        format!(r#"{{"resume":{{"machine":{machine},"value":{value}}}}}"#)
    };
    let write = |machine: u64, index: u64, value: &str| {
        format!(r#"{{"write":{{"machine":{machine},"index":{index},"value":{value}}}}}"#)
    };
    let drop = |machine: u64| format!(r#"{{"drop":{{"machine":{machine}}}}}"#);
    let fuel = r#","fuel":100000,"optimize":true"#;
    let ticked = r#"{"d":["Tick","Ticked",{},false]}"#;
    let failed = r#"{"d":["Tick","TickFailed",{"0":{"u":[7,32]}},false]}"#;
    let cancelled = r#"{"d":["Tick","TickCancelled",{},false]}"#;
    let got = r#"{"d":["Io","Got",{"0":{"u":[5,64]}},false]}"#;
    let block = r#"{"d":["Block","Block",{"hi":{"u":[9,64]},"lo":{"u":[3,64]}},false]}"#;
    // The in-source example of src/sim_host.rs.
    let net = load(NET_PROGRAM);
    add(
        "net begin",
        lines(&[net.clone(), begin(1, "main", "", fuel)]),
    );
    add(
        "net write resume",
        lines(&[
            net.clone(),
            begin(3, "main", "", fuel),
            write(3, 0, r#"{"u":[41,64]}"#),
            resume(3, r#"{"b":true}"#),
            drop(3),
            resume(3, r#"{"b":true}"#),
        ]),
    );
    add(
        "net resume false",
        lines(&[
            net.clone(),
            begin(3, "main", "", fuel),
            resume(3, r#"{"b":false}"#),
            resume(3, r#"{"b":false}"#),
        ]),
    );
    add(
        "net write not inout",
        lines(&[
            net.clone(),
            begin(1, "main", "", fuel),
            write(1, 1, r#"{"u":[1,64]}"#),
        ]),
    );
    add(
        "net write bad value",
        lines(&[
            net.clone(),
            begin(1, "main", "", fuel),
            write(1, 0, r#"{"u":1}"#),
        ]),
    );
    add(
        "net write no index",
        lines(&[
            net.clone(),
            begin(1, "main", "", fuel),
            r#"{"write":{"machine":1,"value":{"u":[1,64]}}}"#.into(),
        ]),
    );
    add(
        "net begin default fuel",
        lines(&[net.clone(), begin(1, "main", "", "")]),
    );
    add(
        "net begin unoptimized",
        lines(&[net.clone(), begin(1, "main", "", r#","optimize":false"#)]),
    );
    add(
        "net replaced machine",
        lines(&[
            net.clone(),
            begin(1, "main", "", fuel),
            begin(1, "main", "", fuel),
            resume(1, r#"{"b":true}"#),
            resume(1, r#"{"b":true}"#),
        ]),
    );
    add(
        "net two machines",
        lines(&[
            net.clone(),
            begin(1, "main", "", fuel),
            begin(2, "main", "", fuel),
            write(2, 0, r#"{"u":[8,64]}"#),
            resume(1, r#"{"b":false}"#),
            resume(2, r#"{"b":true}"#),
        ]),
    );
    add(
        "net missing entry",
        lines(&[net.clone(), begin(1, "nope", "", fuel)]),
    );
    add(
        "net too many arguments",
        lines(&[net.clone(), begin(1, "main", r#"{"u":[1,64]}"#, fuel)]),
    );
    add(
        "net fuel exhausted",
        lines(&[net.clone(), begin(1, "main", "", r#","fuel":2"#)]),
    );
    add(
        "net resume out of fuel",
        lines(&[
            net.clone(),
            begin(1, "main", "", r#","fuel":8"#),
            resume(1, r#"{"b":true}"#),
        ]),
    );
    // The effect of a task that is not linear, and a function without
    // an effect.
    add(
        "plain effect",
        lines(&[load(PLAIN_EFFECT_PROGRAM), begin(1, "main", "", fuel)]),
    );
    // Results and errors of a source task.
    let pulse = load(PULSE_PROGRAM);
    add(
        "pulse plain entry",
        lines(&[pulse.clone(), begin(1, "plain", "", fuel)]),
    );
    add(
        "pulse tick",
        lines(&[pulse.clone(), begin(1, "tick", "", fuel), resume(1, ticked)]),
    );
    for (name, value) in [("failed", failed), ("cancelled", cancelled)] {
        add(
            &format!("pulse tick {name}"),
            lines(&[pulse.clone(), begin(1, "tick", "", fuel), resume(1, value)]),
        );
    }
    add(
        "pulse two",
        lines(&[
            pulse.clone(),
            begin(1, "two", "", fuel),
            resume(1, ticked),
            resume(1, failed),
        ]),
    );
    add(
        "pulse reads",
        lines(&[
            pulse.clone(),
            begin(1, "reads", "", fuel),
            write(1, 0, block),
            resume(1, got),
        ]),
    );
    add(
        "pulse reads unwritten",
        lines(&[pulse.clone(), begin(1, "reads", "", fuel), resume(1, got)]),
    );
    add(
        "pulse handled",
        lines(&[
            pulse.clone(),
            begin(1, "handled", "", fuel),
            resume(1, ticked),
            resume(1, failed),
        ]),
    );
    add(
        "pulse arguments",
        lines(&[
            pulse.clone(),
            begin(
                1,
                "with_args",
                r#"{"u":[4,64]},{"u":[5,8]},{"b":true},{"t":[{"u":[1,32]},{"b":false}]}"#,
                fuel,
            ),
            resume(1, ticked),
        ]),
    );
    add(
        "pulse arguments false",
        lines(&[
            pulse.clone(),
            begin(
                1,
                "with_args",
                r#"{"u":[4,64]},{"u":[5,8]},{"b":false},{"t":[{"u":[1,32]},{"b":false}]}"#,
                fuel,
            ),
            resume(1, cancelled),
        ]),
    );
    add(
        "pulse missing arguments",
        lines(&[pulse.clone(), begin(1, "with_args", "", fuel)]),
    );
    add(
        "pulse bad resume",
        lines(&[
            pulse.clone(),
            begin(1, "tick", "", fuel),
            resume(1, r#"{"d":["Tick","Nope",{},false]}"#),
        ]),
    );
    add(
        "pulse forever",
        lines(&[
            pulse.clone(),
            begin(1, "forever", "", r#","fuel":5000"#),
            resume(1, ticked),
            resume(1, ticked),
        ]),
    );
    cases
}

#[test]
fn suspension_answers_as_the_rust_host_answers() {
    with_large_stack(|| {
        let streams: Vec<(String, Vec<u8>)> = suspension_cases()
            .into_iter()
            .map(|(name, stream)| (name, stream.into_bytes()))
            .collect();
        let (answered, _) = compare("suspension", &streams);
        assert!(
            answered >= MIN_ANSWERED_SUSPENSION,
            "{answered} suspension cases answered, fewer than {MIN_ANSWERED_SUSPENSION}"
        );
    });
}

#[test]
fn protocol_answers_as_the_rust_host_answers() {
    with_large_stack(|| {
        let mut streams: Vec<(String, Vec<u8>)> = protocol_cases()
            .into_iter()
            .map(|(name, stream)| (name, stream.into_bytes()))
            .collect();
        // Not UTF-8: after a good line, and alone.
        streams.push(("invalid utf-8".into(), b"\xff\xfe\n".to_vec()));
        streams.push((
            "invalid utf-8 after reply".into(),
            [&b"{\"drop\":{}}\n{\"zz\":1}\n"[..], b"\xc3\x28\n"].concat(),
        ));
        streams.push((
            "invalid utf-8 last".into(),
            b"{\"zz\":1}\n\xe2\x82".to_vec(),
        ));
        let (answered, _) = compare("protocol", &streams);
        assert!(
            answered >= MIN_ANSWERED_PROTOCOL,
            "{answered} protocol cases answered, fewer than {MIN_ANSWERED_PROTOCOL}"
        );
    });
}
