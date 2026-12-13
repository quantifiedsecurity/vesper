//! Checker rows of struct updates (`C { a: 1, ..base }`, #7033) and of moves of
//! projected places (#7057), recorded once from the Rust compiler's
//! `vesper check FILE --json` and compared with the compiler under test (#7542).
//!
//! They replace `tests/self_host_struct_updates.rs` and
//! `tests/self_host_projected_moves.rs`, which compared the Vesper checker with
//! the Rust checker live and so need the Rust compiler to run. Each case's
//! `rows` are what the Rust compiler printed for its `source`: the code,
//! message, span, related spans and help of every diagnostic, in order.
//!
//! A case marked [`Gate::Known`] is one the Vesper checker chain declined
//! when the live differential was written (its `must_answer` flag was false).
//! The test reports a difference for it and does not fail: flip the case to
//! [`Gate::Exact`] once the Rust-free `vesper check` answers it.
mod support;
use serde_json::Value;
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

static NEXT: AtomicU64 = AtomicU64::new(0);

/// What a difference from the recorded rows means.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Gate {
    /// The test fails.
    Exact,
    /// The test prints the difference.
    Known,
}

struct Case {
    name: &'static str,
    source: &'static str,
    /// The Rust compiler's `--json` output: an array of diagnostics.
    rows: &'static str,
    gate: Gate,
}

/// A scratch file holding `source`, removed on drop.
struct Source {
    dir: PathBuf,
    path: PathBuf,
}

impl Source {
    fn new(source: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "vesper-checker-rows-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("main.ves");
        fs::write(&path, source).unwrap();
        Self { dir, path }
    }

    /// `vesper check --json`: the diagnostics, empty when the file is clean.
    fn rows(&self) -> Vec<Value> {
        let out = support::vesper()
            .arg("check")
            .arg(&self.path)
            .arg("--json")
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout);
        if stdout.trim().is_empty() {
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
            return vec![];
        }
        serde_json::from_str(stdout.trim()).unwrap_or_else(|e| {
            panic!(
                "{e}\nstdout: {stdout}\nstderr: {}",
                String::from_utf8_lossy(&out.stderr)
            )
        })
    }
}

impl Drop for Source {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

/// Runs every case; returns the names of the exact cases that differ.
fn differences(cases: &[Case]) -> Vec<String> {
    let mut differ = vec![];
    for case in cases {
        let want: Vec<Value> = serde_json::from_str(case.rows).unwrap();
        let got = Source::new(case.source).rows();
        if got == want {
            println!("match    {} ({} rows)", case.name, want.len());
            continue;
        }
        let report = format!(
            "{}: Rust gave {} rows, the compiler under test {}\n  want {}\n  got  {}",
            case.name,
            want.len(),
            got.len(),
            Value::Array(want),
            Value::Array(got),
        );
        match case.gate {
            Gate::Exact => differ.push(report),
            Gate::Known => println!("known    {report}"),
        }
    }
    differ
}

#[test]
fn struct_update_rows_match_the_recorded_rust_rows() {
    let differ = differences(STRUCT_UPDATE_CASES);
    assert!(differ.is_empty(), "differ:\n{}", differ.join("\n"));
}

#[test]
fn projected_move_rows_match_the_recorded_rust_rows() {
    let differ = differences(PROJECTED_MOVE_CASES);
    assert!(differ.is_empty(), "differ:\n{}", differ.join("\n"));
}

const STRUCT_UPDATE_CASES: &[Case] = &[
    Case {
        name: "affine",
        source: r#"struct Named { label: String, size: u64 }
fn main() -> u64 {
    let base = Named { label: String::new(), size: 1 };
    let bigger = Named { size: 9, ..base };
    bigger.size
}"#,
        rows: r#"[]"#,
        gate: Gate::Exact,
    },
    Case {
        name: "affine_replaced_label",
        source: r#"struct Named { label: String, size: u64 }
fn main() -> u64 {
    let base = Named { label: String::new(), size: 1 };
    let other = Named { label: String::new(), ..base };
    base.label.len() +% other.size
}"#,
        rows: r#"[{"code":"E0303","message":"use of moved place 'base.label'","span":{"start":177,"end":187},"related":[{"span":{"start":69,"end":73},"message":"binding introduced here"},{"span":{"start":165,"end":169},"message":"earlier ownership-taking use of this place"}],"help":"A moved non-copy place cannot be used again, including through an overlapping projection."}]"#,
        gate: Gate::Exact,
    },
    Case {
        name: "affine_reuse",
        source: r#"struct Named { label: String, size: u64 }
fn main() -> u64 {
    let base = Named { label: String::new(), size: 1 };
    let bigger = Named { size: 9, ..base };
    base.size +% bigger.size
}"#,
        rows: r#"[{"code":"E0303","message":"use of moved place 'base.size'","span":{"start":165,"end":174},"related":[{"span":{"start":69,"end":73},"message":"binding introduced here"},{"span":{"start":153,"end":157},"message":"earlier ownership-taking use of this place"}],"help":"A moved non-copy place cannot be used again, including through an overlapping projection."}]"#,
        gate: Gate::Exact,
    },
    Case {
        name: "arbitrary_bases",
        source: r#"
copy struct Cell[T: copy] { first: T, second: T }
copy struct Holder { cell: Cell[u8] }
fn main() -> u64 {
    let base = Holder { cell: Cell { first: 0u8, second: 2 } };
    let from_field = Cell { first: 20, ..base.cell };
    let from_block = Cell {
        first: 40,
        ..{ let saved: Cell[u8] = from_field; saved },
    };
    if from_block.first == 40 && from_block.second == 2 { 42 } else { 0 }
}
"#,
        rows: r#"[]"#,
        gate: Gate::Exact,
    },
    Case {
        name: "base_field_of_call",
        source: r#"copy struct Config { width: u64, height: u64 }
copy struct Holder { config: Config }
fn make() -> Holder { Holder { config: Config { width: 1, height: 2 } } }
fn main() -> u64 {
    let c = Config { width: 5, ..make().config };
    c.width +% c.height
}"#,
        rows: r#"[]"#,
        gate: Gate::Exact,
    },
    Case {
        name: "base_mismatch",
        source: r#"copy struct Cell[T: copy] { value: T }
fn main() -> u64 {
    let base = Cell { value: 1u8 };
    let next: Cell[u64] = Cell { ..base };
    next.value
}"#,
        rows: r#"[{"code":"E0200","message":"expected Cell[u64], found Cell[u8]","span":{"start":129,"end":133}},{"code":"E0200","message":"expected Cell[u64], found Cell[u8]","span":{"start":120,"end":135}}]"#,
        gate: Gate::Exact,
    },
    Case {
        name: "block_base",
        source: r#"copy struct Cell[T: copy] { first: T, second: T }
fn main() -> u64 {
    let c = Cell { first: 7, ..{ let inner = Cell { first: 1u8, second: 2u8 }; inner } };
    widen_u64(c.first) +% widen_u64(c.second)
}"#,
        rows: r#"[]"#,
        gate: Gate::Exact,
    },
    Case {
        name: "duplicate_field",
        source: r#"copy struct Cell { value: u64, other: u64 }
fn main() -> Cell { Cell { value: 1, value: 2, ..Cell { value: 0, other: 0 } } }"#,
        rows: r#"[{"code":"E0204","message":"duplicate constructor field","span":{"start":88,"end":89}}]"#,
        gate: Gate::Exact,
    },
    Case {
        name: "enum_update",
        source: r#"enum Shape { Dot { x: u64 }, Line { x: u64, y: u64 } }
fn main() -> Shape { Shape::Line { x: 1, ..Shape::Line { x: 0, y: 0 } } }"#,
        rows: r#"[{"code":"E0204","message":"struct update requires a named struct","span":{"start":98,"end":124}}]"#,
        gate: Gate::Exact,
    },
    Case {
        name: "generic",
        source: r#"copy struct Pair[A: copy, B: copy] { left: A, right: B }
fn main() -> u64 {
    let base = Pair { left: 1u64, right: 2u8 };
    let next = Pair { left: 7, ..base };
    next.left
}"#,
        rows: r#"[]"#,
        gate: Gate::Exact,
    },
    Case {
        name: "generic_call_base",
        source: r#"copy struct Cell[T: copy] { first: T, second: T }
fn make[T: copy](x: T) -> Cell[T] { Cell { first: x, second: x } }
fn main() -> u64 {
    let c = Cell { first: 5u64, ..make(1u64) };
    c.first +% c.second
}"#,
        rows: r#"[]"#,
        gate: Gate::Exact,
    },
    Case {
        name: "in_methods",
        source: r#"copy struct Config { width: u64, height: u64, depth: u64 }
impl Config {
    fn wider(in self, width: u64) -> Config { Config { width, ..self } }
}
fn main() -> u64 {
    let config = Config { width: 1, height: 2, depth: 3 };
    let wide = config.wider(10);
    let again = |c: Config| Config { depth: 0, ..c };
    again(wide).width +% wide.height
}"#,
        rows: r#"[]"#,
        gate: Gate::Exact,
    },
    Case {
        name: "inferred_base",
        source: r#"copy struct Cell[T: copy] { first: T, second: T }
fn make() -> Cell[u8] { Cell { first: 1, second: 2 } }
fn main() -> u64 {
    let next = Cell { first: 5, ..make() };
    widen_u64(next.first) +% widen_u64(next.second)
}"#,
        rows: r#"[]"#,
        gate: Gate::Exact,
    },
    Case {
        name: "linear",
        source: r#"
linear struct Ticket { value: u64 }
linear struct Bundle { ticket: Ticket, extra: u64 }
fn consume(sink ticket: Ticket) -> u64 {
    let Ticket { value } = ticket;
    value
}
fn main() -> u64 {
    let base = Bundle { ticket: Ticket { value: 20 }, extra: 0 };
    let updated = Bundle { extra: 22, ..base };
    let Bundle { ticket, extra } = updated;
    consume(sink ticket) +% extra
}
"#,
        rows: r#"[]"#,
        gate: Gate::Exact,
    },
    Case {
        name: "linear_base_reused",
        source: r#"linear struct Ticket { value: u64 }
linear struct Bundle { ticket: Ticket, extra: u64 }
fn consume(sink bundle: Bundle) -> u64 {
    let Bundle { ticket, extra } = bundle;
    let Ticket { value } = ticket;
    value +% extra
}
fn main() -> u64 {
    let base = Bundle { ticket: Ticket { value: 20 }, extra: 0 };
    let first = Bundle { extra: 22, ..base };
    let second = Bundle { extra: 1, ..base };
    consume(sink first) +% consume(sink second)
}"#,
        rows: r#"[{"code":"E0303","message":"use of moved place 'base'","span":{"start":397,"end":401},"related":[{"span":{"start":255,"end":259},"message":"binding introduced here"},{"span":{"start":351,"end":355},"message":"earlier ownership-taking use of this place"}],"help":"A moved non-copy place cannot be used again, including through an overlapping projection."}]"#,
        gate: Gate::Exact,
    },
    Case {
        name: "linear_replaced",
        source: r#"linear struct Ticket { value: u64 }
linear struct Bundle { ticket: Ticket, extra: u64 }
fn consume(sink ticket: Ticket) -> u64 {
    let Ticket { value } = ticket;
    value
}
fn main() -> u64 {
    let base = Bundle { ticket: Ticket { value: 20 }, extra: 0 };
    let updated = Bundle { ticket: Ticket { value: 22 }, ..base };
    let Bundle { ticket, extra } = updated;
    consume(sink ticket) +% extra
}"#,
        rows: r#"[{"code":"E0302","message":"struct update cannot discard a linear field","span":{"start":296,"end":316}}]"#,
        gate: Gate::Exact,
    },
    Case {
        name: "linear_result_dropped",
        source: r#"linear struct Ticket { value: u64 }
linear struct Bundle { ticket: Ticket, extra: u64 }
fn main() -> u64 {
    let base = Bundle { ticket: Ticket { value: 20 }, extra: 0 };
    let updated = Bundle { extra: 22, ..base };
    0
}"#,
        rows: r#"[{"code":"E0302","message":"linear value 'updated' must be consumed exactly once; destructure it or pass it to a sink parameter","span":{"start":105,"end":228},"related":[{"span":{"start":181,"end":188},"message":"linear binding introduced here"}],"help":"Every owned linear binding must be consumed exactly once on every returning path."}]"#,
        gate: Gate::Exact,
    },
    Case {
        name: "nested",
        source: r#"copy struct Cell { value: u64, other: u64 }
fn main() -> u64 {
    let base = Cell { value: 1, other: 2 };
    let twice = Cell { value: 3, ..Cell { other: 4, ..base } };
    twice.value +% twice.other
}"#,
        rows: r#"[]"#,
        gate: Gate::Exact,
    },
    Case {
        name: "nested_probes",
        source: r#"copy struct Cell[T: copy] { first: T, second: T }
fn make[T: copy](x: T) -> Cell[T] { Cell { first: x, second: x } }
fn main() -> u64 {
    let c = Cell { first: 4u64, ..Cell { second: 9, ..make(3u64) } };
    c.first +% c.second
}"#,
        rows: r#"[]"#,
        gate: Gate::Exact,
    },
    Case {
        name: "not_a_struct_base",
        source: r#"copy struct Cell { value: u64 }
fn main() -> Cell { Cell { ..42u64 } }"#,
        rows: r#"[{"code":"E0200","message":"expected Cell, found u64","span":{"start":61,"end":66}}]"#,
        gate: Gate::Exact,
    },
    Case {
        name: "ordered",
        source: r#"
copy struct Cell[T: copy] { first: T, second: T }
fn take_next(inout tick: u8) -> u8 {
    tick = tick +% 1;
    tick
}
fn make(inout tick: u8) -> Cell[u8] {
    let second = take_next(inout tick);
    Cell { first: 0, second }
}
fn main() -> u64 {
    let mut tick = 39u8;
    let result = Cell { first: take_next(inout tick), ..make(inout tick) };
    if result.first == 40 && result.second == 41 && tick == 41 { 42 } else { 0 }
}
"#,
        rows: r#"[]"#,
        gate: Gate::Exact,
    },
    Case {
        name: "pact_affine_reuse",
        source: r#"trait Size { fn size(in self) -> u64; }
struct Named { label: String, size: u64 }
impl Size for Named { fn size(in self) -> u64 { self.size } }
fn main() -> u64 {
    let base = Named { label: String::new(), size: 1 };
    let bigger = Named { size: 9, ..base };
    base.size() +% bigger.size()
}"#,
        rows: r#"[{"code":"E0303","message":"use of moved place 'base'","span":{"start":267,"end":271},"related":[{"span":{"start":171,"end":175},"message":"binding introduced here"},{"span":{"start":255,"end":259},"message":"earlier ownership-taking use of this place"}],"help":"A moved non-copy place cannot be used again, including through an overlapping projection."}]"#,
        gate: Gate::Known,
    },
    Case {
        name: "pact_bounded",
        source: r#"trait Get { fn get(in self) -> u64; }
copy struct Cell { first: u64, second: u64 }
impl Get for Cell { fn get(in self) -> u64 { self.first } }
fn total[T: Get](x: T, other: Cell) -> u64 {
    let moved = Cell { second: 5, ..other };
    x.get() +% moved.second
}
fn main() -> u64 {
    let base = Cell { first: 1, second: 2 };
    let c = Cell { second: 7, ..base };
    total(c, base)
}"#,
        rows: r#"[]"#,
        gate: Gate::Exact,
    },
    Case {
        name: "pact_conformance",
        source: r#"trait Get { fn get(in self) -> u64; }
copy struct Cell { first: u64, second: u64 }
impl Get for Cell { fn get(in self) -> u64 { self.first } }
fn main() -> u64 {
    let base = Cell { first: 1, second: 2 };
    let c = Cell { second: 7, ..base };
    c.get() +% c.second
}"#,
        rows: r#"[]"#,
        gate: Gate::Exact,
    },
    Case {
        name: "pact_wrong_field_type",
        source: r#"trait Get { fn get(in self) -> u64; }
copy struct Cell { first: u64, second: u64 }
impl Get for Cell { fn get(in self) -> u64 { self.first } }
fn main() -> u64 {
    let base = Cell { first: 1, second: 2 };
    let c = Cell { second: true, ..base };
    c.get()
}"#,
        rows: r#"[{"code":"E0200","message":"expected u64, found bool","span":{"start":234,"end":238}}]"#,
        gate: Gate::Exact,
    },
    Case {
        name: "partial_base_field_use",
        source: r#"copy struct Cell { value: u64, other: u64 }
fn main() -> u64 {
    let base = Cell { value: 1, other: 2 };
    let c = Cell { value: 3, ..base };
    c.value +% base.value +% base.missing
}"#,
        rows: r#"[{"code":"E0202","message":"unknown field in 'base.missing'","span":{"start":175,"end":187}}]"#,
        gate: Gate::Exact,
    },
    Case {
        name: "plain_affine_reuse",
        source: r#"struct Named { label: String, size: u64 }
fn main() -> u64 {
    let base = Named { label: String::new(), size: 1 };
    let t = 9;
    let Named { label: kept, size: _ } = base;
    let bigger = Named { label: kept, size: t };
    base.size +% bigger.size
}"#,
        rows: r#"[{"code":"E0303","message":"use of moved place 'base.size'","span":{"start":232,"end":241},"related":[{"span":{"start":69,"end":73},"message":"binding introduced here"},{"span":{"start":173,"end":177},"message":"earlier ownership-taking use of this place"}],"help":"A moved non-copy place cannot be used again, including through an overlapping projection."}]"#,
        gate: Gate::Exact,
    },
    Case {
        name: "plain_linear",
        source: r#"linear struct Ticket { value: u64 }
linear struct Bundle { ticket: Ticket, extra: u64 }
fn consume(sink ticket: Ticket) -> u64 {
    let Ticket { value } = ticket;
    value
}
fn main() -> u64 {
    let base = Bundle { ticket: Ticket { value: 20 }, extra: 0 };
    let t = 22;
    let Bundle { ticket: kept, extra: _ } = base;
    let updated = Bundle { ticket: kept, extra: t };
    let Bundle { ticket, extra } = updated;
    consume(sink ticket) +% extra
}"#,
        rows: r#"[]"#,
        gate: Gate::Known,
    },
    Case {
        name: "probe_literal_rerun",
        source: r#"copy struct Cell[T: copy] { first: T, second: T }
fn make[T: copy](x: T) -> Cell[T] { Cell { first: x, second: x } }
fn main() -> u64 {
    let x = 1;
    let c = Cell { first: 2, ..make(x) };
    let y: u8 = x;
    widen_u64(c.first) +% widen_u64(y)
}
"#,
        rows: r#"[]"#,
        gate: Gate::Exact,
    },
    Case {
        name: "probe_nested",
        source: r#"copy struct Cell[T: copy] { first: T, second: T }
fn make[T: copy](x: T) -> Cell[T] { Cell { first: x, second: x } }
fn main() -> u64 {
    let c = Cell { first: 1 +% 2, ..Cell { first: 1 +% 2, ..Cell { first: 1 +% 2, ..Cell { first: 1 +% 2, ..Cell { first: 1 +% 2, ..Cell { first: 1 +% 2, ..Cell { first: 1 +% 2, ..Cell { first: 1 +% 2, ..Cell { first: 1 +% 2, ..make(1u8) } } } } } } } } };
    widen_u64(c.first)
}
"#,
        rows: r#"[]"#,
        gate: Gate::Exact,
    },
    Case {
        name: "probe_rejected",
        source: r#"copy struct Cell[T: copy] { first: T, second: T }
fn make[T: copy](x: T) -> Cell[T] { Cell { first: x, second: x } }
fn main() -> u64 {
    let c = Cell { first: 5u16, ..make(1u64) };
    widen_u64(c.first)
}"#,
        rows: r#"[{"code":"E0200","message":"expected u16, found u64","span":{"start":175,"end":179}}]"#,
        gate: Gate::Exact,
    },
    Case {
        name: "probe_siblings",
        source: r#"copy struct Cell[T: copy] { first: T, second: T }
fn make[T: copy](x: T) -> Cell[T] { Cell { first: x, second: x } }
fn main() -> u64 {
    let c = Cell { first: 1 +% 2, ..{
        let s0 = Cell { first: 1u8, ..make(2u8) };
        let s1 = Cell { first: 1u8, ..make(2u8) };
        let s2 = Cell { first: 1u8, ..make(2u8) };
        let s3 = Cell { first: 1u8, ..make(2u8) };
        let s4 = Cell { first: 1u8, ..make(2u8) };
        let s5 = Cell { first: 1u8, ..make(2u8) };
        let s6 = Cell { first: 1u8, ..make(2u8) };
        let s7 = Cell { first: 1u8, ..make(2u8) };
        let s8 = Cell { first: 1u8, ..make(2u8) };
        let s9 = Cell { first: 1u8, ..make(2u8) };
        let s10 = Cell { first: 1u8, ..make(2u8) };
        let s11 = Cell { first: 1u8, ..make(2u8) };
        let s12 = Cell { first: 1u8, ..make(2u8) };
        let s13 = Cell { first: 1u8, ..make(2u8) };
        let s14 = Cell { first: 1u8, ..make(2u8) };
        let s15 = Cell { first: 1u8, ..make(2u8) };
        let s16 = Cell { first: 1u8, ..make(2u8) };
        let s17 = Cell { first: 1u8, ..make(2u8) };
        let s18 = Cell { first: 1u8, ..make(2u8) };
        let s19 = Cell { first: 1u8, ..make(2u8) };
        let s20 = Cell { first: 1u8, ..make(2u8) };
        let s21 = Cell { first: 1u8, ..make(2u8) };
        let s22 = Cell { first: 1u8, ..make(2u8) };
        let s23 = Cell { first: 1u8, ..make(2u8) };
        let s24 = Cell { first: 1u8, ..make(2u8) };
        let s25 = Cell { first: 1u8, ..make(2u8) };
        let s26 = Cell { first: 1u8, ..make(2u8) };
        let s27 = Cell { first: 1u8, ..make(2u8) };
        let s28 = Cell { first: 1u8, ..make(2u8) };
        let s29 = Cell { first: 1u8, ..make(2u8) };
        let s30 = Cell { first: 1u8, ..make(2u8) };
        let s31 = Cell { first: 1u8, ..make(2u8) };
        let s32 = Cell { first: 1u8, ..make(2u8) };
        let s33 = Cell { first: 1u8, ..make(2u8) };
        let s34 = Cell { first: 1u8, ..make(2u8) };
        let s35 = Cell { first: 1u8, ..make(2u8) };
        let s36 = Cell { first: 1u8, ..make(2u8) };
        let s37 = Cell { first: 1u8, ..make(2u8) };
        let s38 = Cell { first: 1u8, ..make(2u8) };
        let s39 = Cell { first: 1u8, ..make(2u8) };
        let s40 = Cell { first: 1u8, ..make(2u8) };
        let s41 = Cell { first: 1u8, ..make(2u8) };
        let s42 = Cell { first: 1u8, ..make(2u8) };
        let s43 = Cell { first: 1u8, ..make(2u8) };
        let s44 = Cell { first: 1u8, ..make(2u8) };
        let s45 = Cell { first: 1u8, ..make(2u8) };
        let s46 = Cell { first: 1u8, ..make(2u8) };
        let s47 = Cell { first: 1u8, ..make(2u8) };
        let s48 = Cell { first: 1u8, ..make(2u8) };
        let s49 = Cell { first: 1u8, ..make(2u8) };
        let s50 = Cell { first: 1u8, ..make(2u8) };
        let s51 = Cell { first: 1u8, ..make(2u8) };
        let s52 = Cell { first: 1u8, ..make(2u8) };
        let s53 = Cell { first: 1u8, ..make(2u8) };
        let s54 = Cell { first: 1u8, ..make(2u8) };
        let s55 = Cell { first: 1u8, ..make(2u8) };
        let s56 = Cell { first: 1u8, ..make(2u8) };
        let s57 = Cell { first: 1u8, ..make(2u8) };
        let s58 = Cell { first: 1u8, ..make(2u8) };
        let s59 = Cell { first: 1u8, ..make(2u8) };
        let s60 = Cell { first: 1u8, ..make(2u8) };
        let s61 = Cell { first: 1u8, ..make(2u8) };
        let s62 = Cell { first: 1u8, ..make(2u8) };
        let s63 = Cell { first: 1u8, ..make(2u8) };
        let s64 = Cell { first: 1u8, ..make(2u8) };
        let s65 = Cell { first: 1u8, ..make(2u8) };
        let s66 = Cell { first: 1u8, ..make(2u8) };
        let s67 = Cell { first: 1u8, ..make(2u8) };
        let s68 = Cell { first: 1u8, ..make(2u8) };
        let s69 = Cell { first: 1u8, ..make(2u8) };
        make(1u8)
    } };
    widen_u64(c.first)
}
"#,
        rows: r#"[{"code":"E0200","message":"expected i64, found u8","span":{"start":3817,"end":3820}},{"code":"E0200","message":"'widen_u64' cannot represent every i64 value; use narrow_u64 (checked) or wrapping_u64 (modular)","span":{"start":3845,"end":3852}}]"#,
        gate: Gate::Known,
    },
    Case {
        name: "simple",
        source: r#"copy struct Point { x: u64, y: u64, z: u64 }
fn main() -> u64 {
    let origin = Point { x: 0, y: 0, z: 0 };
    let moved = Point { y: 5, ..origin };
    moved.y +% origin.x +% moved.z
}"#,
        rows: r#"[]"#,
        gate: Gate::Exact,
    },
    Case {
        name: "unknown_constructor",
        source: r#"fn main() -> u64 { Missing { x: 1, ..Missing { x: 0 } }.x }"#,
        rows: r#"[{"code":"E0201","message":"unknown constructor 'Missing'","span":{"start":19,"end":55}},{"code":"E0202","message":"unknown field","span":{"start":19,"end":57}}]"#,
        gate: Gate::Exact,
    },
    Case {
        name: "unknown_field",
        source: r#"copy struct Cell { value: u64 }
fn main() -> Cell { Cell { other: 42, ..Cell { value: 0 } } }"#,
        rows: r#"[{"code":"E0202","message":"unknown field 'other'","span":{"start":66,"end":68}}]"#,
        gate: Gate::Exact,
    },
    Case {
        name: "used_after_update",
        source: r#"struct Named { label: String, size: u64 }
fn main() -> u64 {
    let base = Named { label: String::new(), size: 1 };
    let bigger = Named { size: 9, ..base };
    let again = Named { size: 3, ..base };
    bigger.size +% again.size
}"#,
        rows: r#"[{"code":"E0303","message":"use of moved place 'base'","span":{"start":196,"end":200},"related":[{"span":{"start":69,"end":73},"message":"binding introduced here"},{"span":{"start":153,"end":157},"message":"earlier ownership-taking use of this place"}],"help":"A moved non-copy place cannot be used again, including through an overlapping projection."}]"#,
        gate: Gate::Exact,
    },
    Case {
        name: "wrong_base_type",
        source: r#"copy struct Cell { value: u64 }
copy struct Other { value: u64 }
fn main() -> u64 {
    let other = Other { value: 1 };
    let c = Cell { ..other };
    c.value
}"#,
        rows: r#"[{"code":"E0200","message":"expected Cell, found Other","span":{"start":141,"end":146}}]"#,
        gate: Gate::Exact,
    },
    Case {
        name: "wrong_field_type",
        source: r#"copy struct Cell { value: u64 }
fn main() -> Cell { Cell { value: true, ..Cell { value: 0 } } }"#,
        rows: r#"[{"code":"E0200","message":"expected u64, found bool","span":{"start":66,"end":70}}]"#,
        gate: Gate::Exact,
    },
];

const PROJECTED_MOVE_CASES: &[Case] = &[
    Case {
        name: "borrowed_param_field_moved",
        source: r#"struct N { label: String, size: u64 }
fn take(p: N) -> u64 {
    let a = p.label;
    0
}
fn main() -> u64 { 0 }
"#,
        rows: r#"[{"code":"E0305","message":"cannot move 'p.label' through a borrowed parameter","span":{"start":73,"end":80},"related":[{"span":{"start":46,"end":50},"message":"borrowed parameter declared here"}],"help":"Borrowed parameters do not transfer ownership of non-copy values; exchange the value in place with swap(inout a, inout b) or replace(inout a, v)."}]"#,
        gate: Gate::Known,
    },
    Case {
        name: "destructure_all_then_label",
        source: r#"struct N { label: String, size: u64 }
fn consume(sink s: String) -> u64 { 0 }
struct Pair { left: N, right: N }
fn main() -> u64 {
    let base = N { label: String::new(), size: 1 };
    let N { label, size } = base;
    base.label.len() +% size
}
"#,
        rows: r#"[{"code":"E0303","message":"use of moved place 'base.label'","span":{"start":221,"end":231},"related":[{"span":{"start":139,"end":143},"message":"binding introduced here"},{"span":{"start":211,"end":215},"message":"earlier ownership-taking use of this place"}],"help":"A moved non-copy place cannot be used again, including through an overlapping projection."}]"#,
        gate: Gate::Exact,
    },
    Case {
        name: "destructure_rest_then_size",
        source: r#"struct N { label: String, size: u64 }
fn consume(sink s: String) -> u64 { 0 }
struct Pair { left: N, right: N }
fn main() -> u64 {
    let base = N { label: String::new(), size: 1 };
    let N { label: kept, .. } = base;
    base.size
}
"#,
        rows: r#"[{"code":"E0303","message":"use of moved place 'base.size'","span":{"start":225,"end":234},"related":[{"span":{"start":139,"end":143},"message":"binding introduced here"},{"span":{"start":215,"end":219},"message":"earlier ownership-taking use of this place"}],"help":"A moved non-copy place cannot be used again, including through an overlapping projection."}]"#,
        gate: Gate::Known,
    },
    Case {
        name: "destructure_then_size",
        source: r#"struct N { label: String, size: u64 }
fn consume(sink s: String) -> u64 { 0 }
struct Pair { left: N, right: N }
fn main() -> u64 {
    let base = N { label: String::new(), size: 1 };
    let N { label: kept, size: _ } = base;
    base.size
}
"#,
        rows: r#"[{"code":"E0303","message":"use of moved place 'base.size'","span":{"start":230,"end":239},"related":[{"span":{"start":139,"end":143},"message":"binding introduced here"},{"span":{"start":220,"end":224},"message":"earlier ownership-taking use of this place"}],"help":"A moved non-copy place cannot be used again, including through an overlapping projection."}]"#,
        gate: Gate::Exact,
    },
    Case {
        name: "destructure_then_whole",
        source: r#"struct N { label: String, size: u64 }
fn consume(sink s: String) -> u64 { 0 }
struct Pair { left: N, right: N }
fn main() -> u64 {
    let base = N { label: String::new(), size: 1 };
    let N { label: kept, size: _ } = base;
    let z = base;
    0
}
"#,
        rows: r#"[{"code":"E0303","message":"use of moved place 'base'","span":{"start":238,"end":242},"related":[{"span":{"start":139,"end":143},"message":"binding introduced here"},{"span":{"start":220,"end":224},"message":"earlier ownership-taking use of this place"}],"help":"A moved non-copy place cannot be used again, including through an overlapping projection."}]"#,
        gate: Gate::Exact,
    },
    Case {
        name: "field_moved_in_loop",
        source: r#"struct N { label: String, size: u64 }
fn consume(sink s: String) -> u64 { 0 }
struct Pair { left: N, right: N }
fn main() -> u64 {
    let base = N { label: String::new(), size: 1 };
    let mut i = 0;
    loop {
        let x = base.label;
        i = i +% 1;
        if i > 2 { break; }
    }
    0
}
"#,
        rows: r#"[{"code":"E0312","message":"'base.label' is moved in a previous iteration of the loop","span":{"start":206,"end":294},"related":[{"span":{"start":139,"end":143},"message":"binding introduced here, outside the loop"},{"span":{"start":229,"end":239},"message":"moved here on a path that repeats"}],"help":"Move the value only on a path that leaves the loop with 'break' or 'return', or clone a copy value."}]"#,
        gate: Gate::Known,
    },
    Case {
        name: "field_moved_into_call_then_used",
        source: r#"struct N { label: String, size: u64 }
fn consume(sink s: String) -> u64 { 0 }
struct Pair { left: N, right: N }
fn main() -> u64 {
    let base = N { label: String::new(), size: 1 };
    let n = consume(base.label);
    let m = base.label.len();
    0
}
"#,
        rows: r#"[{"code":"E0303","message":"use of moved place 'base.label'","span":{"start":228,"end":238},"related":[{"span":{"start":139,"end":143},"message":"binding introduced here"},{"span":{"start":203,"end":213},"message":"earlier ownership-taking use of this place"}],"help":"A moved non-copy place cannot be used again, including through an overlapping projection."}]"#,
        gate: Gate::Exact,
    },
    Case {
        name: "field_moved_other_field_ok",
        source: r#"struct N { label: String, size: u64 }
fn consume(sink s: String) -> u64 { 0 }
struct Pair { left: N, right: N }
fn main() -> u64 {
    let base = N { label: String::new(), size: 1 };
    let x = base.label;
    base.size
}
"#,
        rows: r#"[]"#,
        gate: Gate::Exact,
    },
    Case {
        name: "field_moved_then_method",
        source: r#"struct N { label: String, size: u64 }
fn consume(sink s: String) -> u64 { 0 }
struct Pair { left: N, right: N }
fn main() -> u64 {
    let base = N { label: String::new(), size: 1 };
    let x = base.label;
    let m = base.label.len();
    base.size
}
"#,
        rows: r#"[{"code":"E0303","message":"use of moved place 'base.label'","span":{"start":219,"end":229},"related":[{"span":{"start":139,"end":143},"message":"binding introduced here"},{"span":{"start":195,"end":205},"message":"earlier ownership-taking use of this place"}],"help":"A moved non-copy place cannot be used again, including through an overlapping projection."}]"#,
        gate: Gate::Exact,
    },
    Case {
        name: "field_moved_then_whole",
        source: r#"struct N { label: String, size: u64 }
fn consume(sink s: String) -> u64 { 0 }
struct Pair { left: N, right: N }
fn main() -> u64 {
    let base = N { label: String::new(), size: 1 };
    let x = base.label;
    let y = base;
    0
}
"#,
        rows: r#"[{"code":"E0303","message":"use of moved place 'base'","span":{"start":219,"end":223},"related":[{"span":{"start":139,"end":143},"message":"binding introduced here"},{"span":{"start":195,"end":205},"message":"earlier ownership-taking use of this place"}],"help":"A moved non-copy place cannot be used again, including through an overlapping projection."}]"#,
        gate: Gate::Exact,
    },
    Case {
        name: "field_moved_twice",
        source: r#"struct N { label: String, size: u64 }
fn consume(sink s: String) -> u64 { 0 }
struct Pair { left: N, right: N }
fn main() -> u64 {
    let base = N { label: String::new(), size: 1 };
    let x = base.label;
    let y = base.label;
    0
}
"#,
        rows: r#"[{"code":"E0303","message":"use of moved place 'base.label'","span":{"start":219,"end":229},"related":[{"span":{"start":139,"end":143},"message":"binding introduced here"},{"span":{"start":195,"end":205},"message":"earlier ownership-taking use of this place"}],"help":"A moved non-copy place cannot be used again, including through an overlapping projection."}]"#,
        gate: Gate::Exact,
    },
    Case {
        name: "nested_paths",
        source: r#"struct N { label: String, size: u64 }
struct Pair { left: N, right: N }
fn main() -> u64 {
    let p = Pair { left: N { label: String::new(), size: 1 }, right: N { label: String::new(), size: 2 } };
    let a = p.left.label;
    let b = p.left.label;
    let c = p.right.label;
    let d = p;
    0
}"#,
        rows: r#"[{"code":"E0303","message":"use of moved place 'p.left.label'","span":{"start":237,"end":249},"related":[{"span":{"start":99,"end":100},"message":"binding introduced here"},{"span":{"start":211,"end":223},"message":"earlier ownership-taking use of this place"}],"help":"A moved non-copy place cannot be used again, including through an overlapping projection."},{"code":"E0303","message":"use of moved place 'p'","span":{"start":290,"end":291},"related":[{"span":{"start":99,"end":100},"message":"binding introduced here"},{"span":{"start":211,"end":223},"message":"earlier ownership-taking use of this place"},{"span":{"start":263,"end":276},"message":"earlier ownership-taking use of this place"}],"help":"A moved non-copy place cannot be used again, including through an overlapping projection."}]"#,
        gate: Gate::Exact,
    },
    Case {
        name: "sink_param_field_moved_twice",
        source: r#"struct N { label: String, size: u64 }
fn take(sink p: N) -> u64 {
    let a = p.label;
    let b = p.label;
    0
}
fn main() -> u64 { 0 }
"#,
        rows: r#"[{"code":"E0303","message":"use of moved place 'p.label'","span":{"start":99,"end":106},"related":[{"span":{"start":46,"end":55},"message":"binding introduced here"},{"span":{"start":78,"end":85},"message":"earlier ownership-taking use of this place"}],"help":"A moved non-copy place cannot be used again, including through an overlapping projection."}]"#,
        gate: Gate::Exact,
    },
    Case {
        name: "two_fields_moved_then_whole",
        source: r#"struct N { label: String, size: u64 }
fn consume(sink s: String) -> u64 { 0 }
struct Pair { left: N, right: N }
fn main() -> u64 {
    let base = N { label: String::new(), size: 1 };
    let x = base.label;
    let y = base.size;
    let z = base;
    0
}
"#,
        rows: r#"[{"code":"E0303","message":"use of moved place 'base'","span":{"start":242,"end":246},"related":[{"span":{"start":139,"end":143},"message":"binding introduced here"},{"span":{"start":195,"end":205},"message":"earlier ownership-taking use of this place"}],"help":"A moved non-copy place cannot be used again, including through an overlapping projection."}]"#,
        gate: Gate::Exact,
    },
    Case {
        name: "whole_moved_in_branch",
        source: r#"struct N { label: String, size: u64 }
fn consume(sink s: String) -> u64 { 0 }
struct Pair { left: N, right: N }
fn main() -> u64 {
    let base = N { label: String::new(), size: 1 };
    let c = true;
    let x = if c { base } else { N { label: String::new(), size: 2 } };
    base.size
}
"#,
        rows: r#"[{"code":"E0303","message":"use of moved place 'base.size'","span":{"start":277,"end":286},"related":[{"span":{"start":139,"end":143},"message":"binding introduced here"},{"span":{"start":220,"end":224},"message":"earlier ownership-taking use of this place"}],"help":"A moved non-copy place cannot be used again, including through an overlapping projection."}]"#,
        gate: Gate::Known,
    },
    Case {
        name: "whole_moved_then_label",
        source: r#"struct N { label: String, size: u64 }
fn consume(sink s: String) -> u64 { 0 }
struct Pair { left: N, right: N }
fn main() -> u64 {
    let base = N { label: String::new(), size: 1 };
    let x = base;
    let y = base.label;
    0
}
"#,
        rows: r#"[{"code":"E0303","message":"use of moved place 'base.label'","span":{"start":213,"end":223},"related":[{"span":{"start":139,"end":143},"message":"binding introduced here"},{"span":{"start":195,"end":199},"message":"earlier ownership-taking use of this place"}],"help":"A moved non-copy place cannot be used again, including through an overlapping projection."}]"#,
        gate: Gate::Exact,
    },
    Case {
        name: "whole_moved_then_size",
        source: r#"struct N { label: String, size: u64 }
fn consume(sink s: String) -> u64 { 0 }
struct Pair { left: N, right: N }
fn main() -> u64 {
    let base = N { label: String::new(), size: 1 };
    let x = base;
    base.size
}
"#,
        rows: r#"[{"code":"E0303","message":"use of moved place 'base.size'","span":{"start":205,"end":214},"related":[{"span":{"start":139,"end":143},"message":"binding introduced here"},{"span":{"start":195,"end":199},"message":"earlier ownership-taking use of this place"}],"help":"A moved non-copy place cannot be used again, including through an overlapping projection."}]"#,
        gate: Gate::Exact,
    },
    Case {
        name: "whole_moved_then_two_uses",
        source: r#"struct N { label: String, size: u64 }
fn consume(sink s: String) -> u64 { 0 }
struct Pair { left: N, right: N }
fn main() -> u64 {
    let base = N { label: String::new(), size: 1 };
    let x = base;
    let a = base.size;
    let b = base.label.len();
    a +% widen_u64(b)
}
"#,
        rows: r#"[{"code":"E0303","message":"use of moved place 'base.size'","span":{"start":213,"end":222},"related":[{"span":{"start":139,"end":143},"message":"binding introduced here"},{"span":{"start":195,"end":199},"message":"earlier ownership-taking use of this place"}],"help":"A moved non-copy place cannot be used again, including through an overlapping projection."},{"code":"E0303","message":"use of moved place 'base.label'","span":{"start":236,"end":246},"related":[{"span":{"start":139,"end":143},"message":"binding introduced here"},{"span":{"start":195,"end":199},"message":"earlier ownership-taking use of this place"}],"help":"A moved non-copy place cannot be used again, including through an overlapping projection."}]"#,
        gate: Gate::Exact,
    },
];
