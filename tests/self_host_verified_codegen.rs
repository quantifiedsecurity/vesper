//! `@vesper/verified-codegen` (packages/vesper-verified-codegen) against
//! `src/verified_codegen` (#1886, part 1: the slot IR and instruction
//! selection of `machine.rs`).
//!
//! - The Vesper `table_listing` must equal Rust's byte for byte (and
//!   tests/verified_codegen_lean.rs checks Rust's against the Lean table).
//! - `select` must give the same instructions, in `M`'s display text, on
//!   every table row, on every slot-IR row the Rust backend lowers from the
//!   corpus `main`s, and on random rows over the whole field range.
//!
//! - Part 2: the executable `compile` builds from the slot IR (the
//!   assembler, the x86-64 encoder and the ELF container) must be the same
//!   bytes, for every corpus `main` the Rust backend builds, under both
//!   result protocols.
//!
//! - Part 3: `certificate::check` (widen, generate, validate) must give the
//!   same certificate or rejection on the corpus and on random programs,
//!   and `validate` the same verdict on mutated certificates.
//!
//! - Part 4a: the plan and the lowering must give the same slot IR or
//!   error text on the corpus (programs without handler sites).
//! - Part 4b: monomorphization must give the same program (canonical dump)
//!   or error text on the corpus.
//!
//! - Part 4d-1: `compile` end to end (the front half, the certificate and
//!   the back half in one Vesper call) must give the same artifact bytes,
//!   code size, machine instruction count, result word count and
//!   certificate, or the same error text, on the corpus for every target
//!   and both result protocols.
//!
//! - `VERIFIED_CODEGEN_STRIDE=n` keeps every n-th corpus world.
//! - `CHECK_HARNESS_SPEED=1` runs the ABBA timing (release build).
#[path = "common/check_harness.rs"]
mod check_harness;
#[path = "common/check_words.rs"]
mod check_words;
#[path = "common/ir_words.rs"]
mod ir_words;
#[path = "common/verified_certificate_words.rs"]
mod verified_certificate_words;
#[path = "common/verified_words.rs"]
mod verified_words;

use check_harness::*;
use std::sync::OnceLock;
use verified_certificate_words::*;
use verified_words::*;
use vesper::verified_codegen::{self as verified, Lir};

fn package() -> &'static Package {
    static P: OnceLock<Package> = OnceLock::new();
    P.get_or_init(|| Package::load("packages/vesper-verified-codegen"))
}

fn entry(name: &str) -> Entry {
    package().entry(name, true)
}

fn input(rows: &[Lir]) -> Vec<u8> {
    let mut words = vec![rows.len() as u64];
    for r in rows {
        encode_row(r, &mut words);
    }
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}

/// Rust's selection of every row, one `<m>; <m>; ...` line each.
fn rust_text(rows: &[Lir]) -> String {
    let mut out = String::new();
    for r in rows {
        let ms: Vec<String> = verified::select(r)
            .iter()
            .map(ToString::to_string)
            .collect();
        out.push_str(&ms.join("; "));
        out.push('\n');
    }
    out
}

fn vesper_text(select: &Entry, rows: &[Lir]) -> String {
    select.text(&input(rows))
}

#[test]
fn table_listing_matches_rust() {
    let vesper = entry("table_listing_text").text(b"");
    let rust = verified::table_listing();
    assert!(rust.lines().count() > 90, "{rust}");
    if let Some(d) = first_difference(&rust, &vesper) {
        panic!("table listing differs: {d}");
    }
    assert_eq!(rust, vesper);
}

fn stride() -> usize {
    std::env::var("VERIFIED_CODEGEN_STRIDE")
        .ok()
        .and_then(|s| s.parse().ok())
        .filter(|&n| n > 0)
        .unwrap_or(1)
}

/// Every slot-IR row the Rust backend lowers from the corpus `main`s it
/// supports (host target, default options).
fn corpus_rows() -> (usize, Vec<Lir>) {
    let Some(target) = verified::Target::host() else {
        return (0, vec![]);
    };
    let options = verified::Options::new(target);
    let mut programs = 0;
    let mut rows = vec![];
    for case in corpus().iter().step_by(stride()) {
        if let Ok(artifact) = verified::compile(&case.world, "main", &options) {
            programs += 1;
            for (_, f) in artifact.lir {
                rows.extend(f);
            }
        }
    }
    (programs, rows)
}

/// Deterministic random rows over the whole range of every field.
fn random_rows(n: usize) -> Vec<Lir> {
    use verified::{ArithOp, BitOp, Cond, FloatOp, Kind, TrapKind, WrapOp};
    let mut s: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut next = move || {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        s
    };
    let mut rows = Vec::with_capacity(n);
    for _ in 0..n {
        let r = next();
        let x = next() as u32;
        let y = (next() >> 7) as u32;
        let z = (next() >> 40) as u32;
        let kinds = Kind::INTEGERS;
        let k = kinds[(r >> 8) as usize % kinds.len()];
        let cmp_kinds = [Kind::U8, Kind::U32, Kind::U64, Kind::I64, Kind::Bool];
        let ck = cmp_kinds[(r >> 8) as usize % cmp_kinds.len()];
        let cond = Cond::ALL[(r >> 16) as usize % Cond::ALL.len()];
        let row = match r % 26 {
            0 => Lir::Const {
                dst: x,
                word: next(),
            },
            1 => Lir::Move { dst: x, src: y },
            2 => Lir::Arith {
                op: ArithOp::ALL[(r >> 16) as usize % ArithOp::ALL.len()],
                kind: k,
                dst: x,
                a: y,
                b: z,
            },
            3 => Lir::Wrapping {
                op: WrapOp::ALL[(r >> 16) as usize % WrapOp::ALL.len()],
                kind: k,
                dst: x,
                a: y,
                b: z,
            },
            4 => Lir::Neg {
                kind: k,
                dst: x,
                a: y,
            },
            5 => Lir::Not { dst: x, a: y },
            6 => Lir::Compare {
                cond,
                kind: ck,
                dst: x,
                a: y,
                b: z,
            },
            7 => Lir::FArith {
                op: FloatOp::ALL[(r >> 16) as usize % FloatOp::ALL.len()],
                dst: x,
                a: y,
                b: z,
            },
            8 => Lir::FNeg { dst: x, a: y },
            9 => Lir::FCompare {
                cond,
                dst: x,
                a: y,
                b: z,
            },
            10 => Lir::StoreOut { index: x, src: y },
            11 => Lir::LoadOut { dst: x, index: y },
            12 => Lir::LoadIn { dst: x, index: y },
            13 => Lir::StoreIn { index: x, src: y },
            14 => Lir::LoadPtr {
                dst: x,
                ptr: y,
                offset: z,
                mode: verified::WordRead::ALL[(r >> 16) as usize % 3],
            },
            15 => Lir::StorePtr {
                ptr: x,
                offset: y,
                src: z,
            },
            16 => Lir::Call { callee: x },
            17 => Lir::Label(x),
            18 => Lir::Jump(x),
            19 => Lir::BranchZero { cond: x, target: y },
            20 => Lir::Enter { words: x },
            21 => Lir::Return,
            22 => Lir::Trap(TrapKind::ALL[(r >> 16) as usize % TrapKind::ALL.len()]),
            23 => Lir::Bitwise {
                op: BitOp::ALL[(r >> 16) as usize % BitOp::ALL.len()],
                kind: k,
                dst: x,
                a: y,
                b: z,
            },
            24 => Lir::Scope { ovf: x, div0: y },
            _ => Lir::ReadOut {
                dst: x,
                index: y,
                mode: verified::WordRead::ALL[(r >> 16) as usize % 3],
            },
        };
        rows.push(row);
    }
    rows
}

fn compare(what: &str, rows: &[Lir]) -> usize {
    let select = entry("select_text");
    let rust = rust_text(rows);
    let vesper = vesper_text(&select, rows);
    let bad = rust
        .lines()
        .zip(vesper.lines())
        .filter(|(a, b)| a != b)
        .count()
        + rust.lines().count().abs_diff(vesper.lines().count());
    if let Some(d) = first_difference(&rust, &vesper) {
        eprintln!("verified select ({what}): first difference {d}");
    }
    bad
}

#[test]
fn select_matches_rust_on_the_table_and_random_rows() {
    let table: Vec<Lir> = verified::table_rows().into_iter().map(|(_, r)| r).collect();
    assert_eq!(compare("table", &table), 0);
    let random = random_rows(20_000);
    let bad = compare("random", &random);
    eprintln!(
        "verified select: {bad} of {} random rows differ",
        random.len()
    );
    assert_eq!(bad, 0);
}

#[test]
fn select_matches_rust_on_the_corpus() {
    let (programs, rows) = corpus_rows();
    if verified::Target::host().is_none() {
        eprintln!("verified select: no verified target for this host");
        return;
    }
    assert!(programs > 20, "only {programs} corpus programs lower");
    let bad = compare("corpus", &rows);
    eprintln!(
        "verified select corpus: {bad} of {} rows differ over {programs} programs",
        rows.len()
    );
    println!(
        "flip-gate differential differences={bad} cases={}",
        rows.len()
    );
    assert_eq!(bad, 0);
}

/// The entry's label: the `Label` row right before the entry's `Enter`.
fn entry_label(rows: &[Lir]) -> u32 {
    let enter = rows
        .iter()
        .position(|r| matches!(r, Lir::Enter { .. }))
        .expect("the entry has a prologue");
    match rows[..enter].last() {
        Some(Lir::Label(l)) => *l,
        other => panic!("the entry's prologue follows {other:?}"),
    }
}

/// `build_words`'s input for an artifact the Rust backend built.
fn build_input(options: &verified::Options, artifact: &verified::Artifact) -> Vec<u8> {
    let arch = match options.target.arch {
        verified::Arch::X86_64 => 0,
        verified::Arch::Aarch64 => 1,
        verified::Arch::Riscv64 => 2,
    };
    let os = match options.target.os {
        verified::Os::Linux => 0,
        verified::Os::MacOs => 1,
        verified::Os::Windows => 2,
    };
    let protocol = match options.protocol {
        verified::ResultProtocol::ExitStatus => 0,
        verified::ResultProtocol::Words => 1,
    };
    let mut words = vec![
        arch,
        os,
        protocol,
        artifact.result_words.len() as u64,
        u64::from(entry_label(&artifact.lir[0].1)),
        options.max_code_bytes as u64,
        artifact.lir.len() as u64,
    ];
    for (_, rows) in &artifact.lir {
        words.push(rows.len() as u64);
        for r in rows {
            encode_row(r, &mut words);
        }
    }
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}

/// The status and bytes `build_words` returns.
fn vesper_build(build: &Entry, input: &[u8]) -> (u64, Vec<u8>) {
    let words = build.words(input);
    let status = words[0];
    let len = words[1] as usize;
    let mut bytes: Vec<u8> = words[2..].iter().flat_map(|w| w.to_le_bytes()).collect();
    bytes.truncate(len);
    (status, bytes)
}

/// Every corpus `main` the Rust backend builds for `triple`, under both
/// result protocols.
fn corpus_builds(triple: &str) -> Vec<(String, verified::Options, verified::Artifact)> {
    let target = verified::Target::from_triple(triple).unwrap();
    let mut out = vec![];
    for case in corpus().iter().step_by(stride()) {
        for protocol in [
            verified::ResultProtocol::ExitStatus,
            verified::ResultProtocol::Words,
        ] {
            let options = verified::Options {
                protocol,
                ..verified::Options::new(target)
            };
            if let Ok(artifact) = verified::compile(&case.world, "main", &options) {
                out.push((case.name.clone(), options, artifact));
            }
        }
    }
    out
}

/// Every corpus build for `triple`: the Vesper back half against the Rust
/// backend's bytes. Returns how many differ.
fn executables_match_rust(triple: &str, what: &str) -> usize {
    let build = entry("build_words");
    let builds = corpus_builds(triple);
    assert!(builds.len() > 40, "only {} {what} builds", builds.len());
    let mut bad = 0;
    for (name, options, artifact) in &builds {
        let (status, bytes) = vesper_build(&build, &build_input(options, artifact));
        if status != 0 || bytes != artifact.bytes {
            bad += 1;
            if bad <= 6 {
                let at = bytes
                    .iter()
                    .zip(&artifact.bytes)
                    .position(|(a, b)| a != b)
                    .unwrap_or(bytes.len().min(artifact.bytes.len()));
                eprintln!(
                    "verified {what} {name} ({:?}): status {status}, {} vs {} bytes, first difference at {at}",
                    options.protocol,
                    bytes.len(),
                    artifact.bytes.len()
                );
            }
        }
    }
    eprintln!(
        "verified {what}: {bad} of {} executables differ",
        builds.len()
    );
    println!(
        "flip-gate differential differences={bad} cases={}",
        builds.len()
    );
    bad
}

#[test]
fn x86_64_linux_executables_match_rust() {
    assert_eq!(
        executables_match_rust("x86_64-unknown-linux-gnu", "x86-64 Linux"),
        0
    );
}

fn emitted_bytes_match_rust(
    source: &str,
    targets: &[verified::Target],
    check: impl Fn(&verified::Artifact),
) {
    let parsed = vesper::parser::parse(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let checked = vesper::check::check(&parsed.module);
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
    let build = entry("build_words");
    for &target in targets {
        let options = verified::Options {
            protocol: verified::ResultProtocol::Words,
            ..verified::Options::new(target)
        };
        let artifact = verified::compile(&checked.world, "main", &options).unwrap();
        check(&artifact);
        let (status, bytes) = vesper_build(&build, &build_input(&options, &artifact));
        assert_eq!(status, 0, "{target:?}");
        assert_eq!(bytes, artifact.bytes, "{target:?}");
    }
}

#[test]
fn x86_64_immediate_boundaries_match_rust() {
    emitted_bytes_match_rust(
        "fn main() -> (u64, u64, u64, u64, u64, u64) {
            (0, 4294967295, 4294967296, 18446744071562067967,
                18446744071562067968, 18446744073709551615)
        }",
        &[
            verified::Target::X86_64_LINUX,
            verified::Target::X86_64_WINDOWS,
        ],
        |_| {},
    );
}

#[test]
fn aarch64_and_rv64_immediate_boundaries_match_rust() {
    emitted_bytes_match_rust(
        "fn main() -> (u64, u64, u64, u64, u64, u64, u64) {
            (0, 2047, 2048, 65535, 0x1234000000000001, 0xfffffffffffff800, 0xfffffffffffff7ff)
        }",
        &[
            verified::Target::AARCH64_LINUX,
            verified::Target::AARCH64_MACOS,
            verified::Target::RISCV64_LINUX,
        ],
        |_| {},
    );
}

#[test]
fn adjacent_frame_slot_reloads_are_elided_on_every_target() {
    emitted_bytes_match_rust(
        "fn twice(x: u64) -> u64 { wrapping_add(x, x) }
         fn main() -> u64 { twice(21) }",
        &[
            verified::Target::X86_64_LINUX,
            verified::Target::X86_64_WINDOWS,
            verified::Target::AARCH64_LINUX,
            verified::Target::AARCH64_MACOS,
            verified::Target::RISCV64_LINUX,
        ],
        |artifact| {
            let selected: usize = artifact
                .lir
                .iter()
                .flat_map(|(_, rows)| rows)
                .map(|row| verified::select(row).len())
                .sum();
            assert!(artifact.machine_instructions < selected);
        },
    );
}

#[test]
fn aarch64_linux_executables_match_rust() {
    assert_eq!(
        executables_match_rust("aarch64-unknown-linux-gnu", "AArch64 Linux"),
        0
    );
}

#[test]
fn aarch64_macos_objects_match_rust() {
    assert_eq!(
        executables_match_rust("aarch64-apple-darwin", "AArch64 macOS"),
        0
    );
}

#[test]
fn x86_64_windows_objects_match_rust() {
    assert_eq!(
        executables_match_rust("x86_64-pc-windows-msvc", "x86-64 Windows"),
        0
    );
}

#[test]
fn riscv64_linux_executables_match_rust() {
    assert_eq!(
        executables_match_rust("riscv64gc-unknown-linux-gnu", "RV64 Linux"),
        0
    );
}

/// ABBA: Rust's `select` with `M`'s display against the Vesper entry with
/// its input encoding and text unpacking, over the corpus rows and the
/// table, many rounds.
#[test]
fn flip_gate() {
    if !speed() {
        return;
    }
    let (_, mut rows) = corpus_rows();
    rows.extend(verified::table_rows().into_iter().map(|(_, r)| r));
    let select = entry("select_text");
    let rust = || {
        time(|| {
            for _ in 0..20 {
                std::hint::black_box(rust_text(&rows));
            }
        })
        .as_nanos()
    };
    let vesper = || {
        time(|| {
            for _ in 0..20 {
                std::hint::black_box(vesper_text(&select, &rows));
            }
        })
        .as_nanos()
    };
    for _ in 0..12 {
        let (a, b, c, d) = (rust(), vesper(), vesper(), rust());
        println!("flip-gate pairs rust={} vesper={}", a + d, b + c);
    }
}

// ------------------------------------------------------------ certificate
//
// Part 3: `certificate::check` (widen, generate, validate) must give the
// same certificate word for word, or the same rejection text, on every
// corpus program and on random structured programs; `validate` must give
// the same verdict on certificates mutated from the generated ones.

use verified::certificate::{self, Certificate};

/// `Artifact::lir`: each function's name and slot-IR rows.
type Program = Vec<(String, Vec<Lir>)>;

/// `put_cert` of the Vesper package.
fn cert_text(cert: &Certificate) -> String {
    use std::fmt::Write as _;
    let facts = |a: &[(verified::Loc, verified::Kind)], out: &mut String| {
        for (l, k) in a {
            let key = loc_key(*l);
            write!(out, " {}.{}.{}", key >> 32, key & 0xffff_ffff, *k as u64).unwrap();
        }
    };
    let mut out = String::from("ok\n");
    for (f, c) in cert.functions.iter().enumerate() {
        writeln!(out, "fn {f}").unwrap();
        for (pc, a) in c.annotations.iter().enumerate() {
            write!(out, "{pc}:").unwrap();
            facts(a, &mut out);
            out.push('\n');
        }
        out.push_str("post:");
        facts(&c.post, &mut out);
        out.push('\n');
        out.push_str("signed:");
        for pc in &c.signed_constants {
            write!(out, " {pc}").unwrap();
        }
        out.push('\n');
    }
    if !cert.variants.is_empty() {
        let mut words = Vec::new();
        variant_words(&cert.variants, &mut words);
        out.push_str("guarded:");
        for word in words {
            write!(out, " {word}").unwrap();
        }
        out.push('\n');
    }
    out
}

fn rust_check_text(program: &[(String, Vec<Lir>)]) -> String {
    match certificate::check(program) {
        Ok(cert) => cert_text(&cert),
        Err(r) => format!("{r}\n"),
    }
}

fn check_input(program: &[(String, Vec<Lir>)]) -> Vec<u8> {
    let mut words = vec![];
    program_words(program, &mut words);
    bytes_of(&words)
}

/// Preserve the original stride over all checked worlds before filtering
/// by entry or encodability. At unit stride library-only worlds can be
/// skipped up front since neither operation can lower them at `main`.
fn for_each_codegen_case(mut visit: impl FnMut(Case)) {
    let stride = stride();
    if stride == 1 {
        for_each_main_case(visit);
    } else {
        for_each_corpus_case_where(|i| i.is_multiple_of(stride), |_, case| visit(case));
    }
}

/// Every corpus program the Rust backend lowers before certificate enforcement.
fn corpus_programs() -> Vec<(String, Program)> {
    let Some(target) = verified::Target::host() else {
        return vec![];
    };
    let options = verified::Options::new(target);
    let mut programs = Vec::new();
    for_each_codegen_case(|case| {
        if let Ok((_, _, Ok(lir))) = verified::lowering_for_test(&case.world, "main", &options) {
            programs.push((case.name, lir));
        }
    });
    programs
}

fn check_differs(check: &Entry, what: &str, program: &[(String, Vec<Lir>)]) -> bool {
    let rust = rust_check_text(program);
    let vesper = check.text(&check_input(program));
    if rust == vesper {
        return false;
    }
    if let Some(d) = first_difference(&rust, &vesper) {
        eprintln!("verified certificate ({what}): first difference {d}");
    }
    true
}

#[test]
fn certificates_match_rust_on_the_corpus() {
    let programs = corpus_programs();
    if verified::Target::host().is_none() {
        eprintln!("verified certificate: no verified target for this host");
        return;
    }
    assert!(
        programs.len() > 20,
        "only {} corpus programs lower",
        programs.len()
    );
    let check = entry("certificate_text");
    let mut bad = 0;
    let mut accepted = 0;
    for (name, program) in &programs {
        if certificate::check(program).is_ok() {
            accepted += 1;
        }
        if check_differs(&check, name, program) {
            bad += 1;
        }
    }
    eprintln!(
        "verified certificate corpus: {bad} of {} programs differ ({accepted} accepted)",
        programs.len()
    );
    println!(
        "flip-gate differential differences={bad} cases={}",
        programs.len()
    );
    assert_eq!(bad, 0);
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

/// A random program shaped like the lowering's: each function is its entry
/// label, `Enter`, then rows over few slots, `In`/`Out` words and labels
/// (some unknown, some duplicated), and usually a `Return`.
fn random_program(rng: &mut Rng) -> Vec<(String, Vec<Lir>)> {
    use verified::{ArithOp, Cond, FloatOp, Kind, TrapKind, WrapOp};
    let nfun = 1 + rng.below(4) as u32;
    let entry = |f: u32| 4 + f;
    // Each function's own labels; now and then another function's or an
    // unknown one.
    let label = |rng: &mut Rng, f: u32| match rng.below(16) {
        0 => 4 + rng.below(u64::from(nfun) + 40) as u32,
        _ => 16 + 4 * f + rng.below(4) as u32,
    };
    let mut program = vec![];
    for f in 0..nfun {
        let mut rows = vec![Lir::Label(entry(f)), Lir::Enter { words: 4 }];
        // Most bodies start with every slot known, so later rows are
        // usually established and the validator gets past them.
        if rng.below(4) != 0 {
            for dst in 0..6 {
                let word = if rng.below(2) == 0 {
                    rng.below(2)
                } else {
                    rng.below(1000)
                };
                rows.push(Lir::Const { dst, word });
            }
        }
        let n = rng.below(30);
        for _ in 0..n {
            let s = |rng: &mut Rng| rng.below(6) as u32;
            let r = rng.next();
            let kinds = [
                Kind::U8,
                Kind::U32,
                Kind::U64,
                Kind::I64,
                Kind::Bool,
                Kind::F64,
            ];
            let k = kinds[(r >> 8) as usize % if r & 1 == 0 { 4 } else { 6 }];
            let word = match rng.below(6) {
                0 => rng.below(2),
                1 => rng.below(300),
                2 => rng.below(1 << 33),
                3 => u64::MAX - rng.below(5),
                4 => (1 << 63) + rng.below(5),
                _ => rng.next(),
            };
            let row = match rng.below(27) {
                0..=2 => Lir::Const { dst: s(rng), word },
                3 => Lir::Move {
                    dst: s(rng),
                    src: s(rng),
                },
                4 | 5 => Lir::Arith {
                    op: ArithOp::ALL[rng.below(5) as usize],
                    kind: k,
                    dst: s(rng),
                    a: s(rng),
                    b: s(rng),
                },
                6 => Lir::Wrapping {
                    op: WrapOp::ALL[rng.below(3) as usize],
                    kind: k,
                    dst: s(rng),
                    a: s(rng),
                    b: s(rng),
                },
                7 => Lir::Neg {
                    kind: k,
                    dst: s(rng),
                    a: s(rng),
                },
                8 => Lir::Not {
                    dst: s(rng),
                    a: s(rng),
                },
                9 | 10 => Lir::Compare {
                    cond: Cond::ALL[rng.below(6) as usize],
                    kind: k,
                    dst: s(rng),
                    a: s(rng),
                    b: s(rng),
                },
                11 => Lir::FArith {
                    op: FloatOp::ALL[rng.below(4) as usize],
                    dst: s(rng),
                    a: s(rng),
                    b: s(rng),
                },
                12 => Lir::StoreOut {
                    index: rng.below(3) as u32,
                    src: s(rng),
                },
                13 => Lir::LoadOut {
                    dst: s(rng),
                    index: rng.below(3) as u32,
                },
                14 => Lir::LoadIn {
                    dst: s(rng),
                    index: rng.below(3) as u32,
                },
                15 => Lir::StoreIn {
                    index: rng.below(3) as u32,
                    src: s(rng),
                },
                16 => Lir::LoadPtr {
                    dst: s(rng),
                    ptr: s(rng),
                    offset: 8,
                    mode: verified::WordRead::ALL[rng.below(3) as usize],
                },
                17 => Lir::Call {
                    callee: if rng.below(8) == 0 {
                        label(rng, f)
                    } else {
                        entry(rng.below(u64::from(nfun)) as u32)
                    },
                },
                18 | 19 => {
                    if rng.below(8) == 0 {
                        Lir::Label(label(rng, f))
                    } else {
                        Lir::Move {
                            dst: s(rng),
                            src: s(rng),
                        }
                    }
                }
                20 => Lir::Jump(label(rng, f)),
                21 => Lir::BranchZero {
                    cond: s(rng),
                    target: label(rng, f),
                },
                22 => Lir::Return,
                23 => Lir::Trap(TrapKind::ALL[rng.below(4) as usize]),
                24 => Lir::Scope {
                    ovf: if rng.below(2) == 0 { 0 } else { label(rng, f) },
                    div0: if rng.below(2) == 0 { 1 } else { label(rng, f) },
                },
                25 => Lir::FCompare {
                    cond: Cond::ALL[rng.below(6) as usize],
                    dst: s(rng),
                    a: s(rng),
                    b: s(rng),
                },
                _ => Lir::ReadOut {
                    dst: s(rng),
                    index: rng.below(3) as u32,
                    mode: verified::WordRead::ALL[rng.below(3) as usize],
                },
            };
            rows.push(row);
        }
        // Each of the function's own labels, once, somewhere in the body.
        for l in 0..4 {
            let at = 2 + rng.below(rows.len() as u64 - 1) as usize;
            rows.insert(at, Lir::Label(16 + 4 * f + l));
        }
        if rng.below(6) != 0 {
            rows.push(Lir::Return);
        }
        // Now and then a malformed shape.
        match rng.below(40) {
            0 => {
                rows.remove(0);
            }
            1 => rows.swap(0, 1),
            2 => rows.push(Lir::Enter { words: 1 }),
            _ => {}
        }
        program.push((format!("f{f}"), rows));
    }
    program
}

#[test]
fn certificates_match_rust_on_random_programs() {
    let check = entry("certificate_text");
    let mut rng = Rng(0x2545_f491_4f6c_dd1d);
    let mut bad = 0;
    let mut accepted = 0;
    let mut reasons = std::collections::BTreeMap::new();
    let n = 4000;
    for i in 0..n {
        let program = random_program(&mut rng);
        match certificate::check(&program) {
            Ok(_) => accepted += 1,
            Err(r) => {
                let why: String = r.reason.split(['{', '(', '\'']).next().unwrap_or("").into();
                *reasons.entry(why).or_insert(0usize) += 1;
            }
        }
        if check_differs(&check, &format!("random {i}"), &program) {
            bad += 1;
        }
    }
    eprintln!("verified certificate random: {bad} of {n} programs differ ({accepted} accepted)");
    eprintln!("verified certificate random rejections: {reasons:?}");
    // Random rows rarely establish their operands' kinds, so most random
    // programs exercise a rejection; the corpus covers accepted ones.
    assert!(
        accepted > n / 40,
        "only {accepted} random programs accepted"
    );
    assert_eq!(bad, 0);
}

/// One mutation of a generated certificate (or of its program).
fn mutate(rng: &mut Rng, program: &mut [(String, Vec<Lir>)], cert: &mut Certificate) {
    use verified::{Kind, Loc};
    let kinds = [
        Kind::U8,
        Kind::U32,
        Kind::U64,
        Kind::I64,
        Kind::Bool,
        Kind::F64,
    ];
    let f = rng.below(cert.functions.len() as u64) as usize;
    let c = &mut cert.functions[f];
    let rows = c.annotations.len() as u64;
    if rows == 0 {
        return;
    }
    match rng.below(9) {
        0 => {
            // Drop a fact.
            let pc = rng.below(rows) as usize;
            if !c.annotations[pc].is_empty() {
                let i = rng.below(c.annotations[pc].len() as u64) as usize;
                c.annotations[pc].remove(i);
            }
        }
        1 | 2 => {
            // Change a fact's kind, or add a fact (maybe a duplicate).
            let pc = rng.below(rows) as usize;
            let k = kinds[rng.below(6) as usize];
            let a = &mut c.annotations[pc];
            if !a.is_empty() && rng.below(2) == 0 {
                let i = rng.below(a.len() as u64) as usize;
                a[i].1 = k;
            } else {
                let l = match rng.below(3) {
                    0 => Loc::Slot(rng.below(6) as u32),
                    1 => Loc::Out(rng.below(3) as u32),
                    _ => Loc::In(rng.below(3) as u32),
                };
                let at = rng.below(a.len() as u64 + 1) as usize;
                a.insert(at, (l, k));
            }
        }
        3 => {
            // A signed constant on any row.
            c.signed_constants.insert(rng.below(rows + 1) as usize);
        }
        4 => {
            // A post fact.
            let l = if rng.below(4) == 0 {
                Loc::Slot(rng.below(6) as u32)
            } else {
                Loc::In(rng.below(3) as u32)
            };
            c.post.push((l, kinds[rng.below(6) as usize]));
        }
        5 => {
            // An annotation too few or too many.
            if rng.below(2) == 0 {
                c.annotations.pop();
            } else {
                c.annotations.push(vec![]);
            }
        }
        6 => {
            // A function certificate too few.
            cert.functions.pop();
        }
        7 => {
            // An entry precondition.
            c.annotations[0].push((Loc::In(rng.below(3) as u32), kinds[rng.below(5) as usize]));
        }
        _ => {
            // Retarget a jump or call in the program.
            let rows = &mut program[f].1;
            let pc = rng.below(rows.len() as u64) as usize;
            let l = rng.below(12) as u32;
            match &mut rows[pc] {
                Lir::Jump(t) | Lir::BranchZero { target: t, .. } | Lir::Call { callee: t } => {
                    *t = l
                }
                Lir::Scope { ovf, .. } => *ovf = l,
                _ => {}
            }
        }
    }
}

#[test]
fn validate_matches_rust_on_mutated_certificates() {
    let validate = entry("validate_text");
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    let mut cases: Vec<Vec<(String, Vec<Lir>)>> =
        corpus_programs().into_iter().map(|(_, p)| p).collect();
    for _ in 0..1500 {
        cases.push(random_program(&mut rng));
    }
    let mut bad = 0;
    let mut total = 0;
    let mut rejected = 0;
    for program in &cases {
        let widened: Vec<(String, Vec<Lir>)> = program
            .iter()
            .map(|(n, rows)| (n.clone(), rows.iter().map(certificate::widen).collect()))
            .collect();
        let generated = certificate::generate(&widened);
        for round in 0..6 {
            let mut p = widened.clone();
            let mut cert = generated.clone();
            if !cert.functions.is_empty() {
                for _ in 0..round.min(2) + usize::from(round > 0) {
                    if cert.functions.is_empty() {
                        break;
                    }
                    mutate(&mut rng, &mut p, &mut cert);
                }
            }
            let rust = match certificate::validate(&p, &cert) {
                Ok(()) => "ok\n".to_string(),
                Err(r) => {
                    rejected += 1;
                    format!("{r}\n")
                }
            };
            let mut words = vec![];
            program_words(&p, &mut words);
            cert_words(&cert, &mut words);
            let vesper = validate.text(&bytes_of(&words));
            total += 1;
            if rust != vesper {
                bad += 1;
                if bad <= 6 {
                    eprintln!("verified validate: rust {rust:?} vesper {vesper:?}");
                }
            }
        }
    }
    eprintln!("verified validate: {bad} of {total} certificates differ ({rejected} rejected)");
    println!("flip-gate differential differences={bad} cases={total}");
    assert!(rejected > total / 10, "only {rejected} rejections");
    assert_eq!(bad, 0);
}

#[test]
fn nonreturning_call_matches_rust_before_and_after_return_insertion() {
    use verified::certificate;
    use verified::{Kind, Loc};

    let validate = entry("validate_text");
    let mut program = vec![
        (
            "main".to_string(),
            vec![
                Lir::Label(10),
                Lir::Enter { words: 1 },
                Lir::Call { callee: 20 },
                Lir::Return,
            ],
        ),
        (
            "forever".to_string(),
            vec![
                Lir::Label(20),
                Lir::Enter { words: 0 },
                Lir::Label(21),
                Lir::Jump(21),
            ],
        ),
    ];
    let mut cert = certificate::generate(&program);
    cert.functions[0].annotations[3] = vec![(Loc::Out(0), Kind::Bool)];
    let check = |program: &[(String, Vec<Lir>)], expected: &str| {
        let mut words = vec![];
        program_words(program, &mut words);
        cert_words(&cert, &mut words);
        assert_eq!(validate.text(&bytes_of(&words)), expected);
    };

    certificate::validate(&program, &cert).unwrap();
    check(&program, "ok\n");
    program[1].1[3] = Lir::Return;
    let rejected = certificate::validate(&program, &cert).unwrap_err();
    check(&program, &format!("{rejected}\n"));
}

#[test]
fn guarded_certificate_matches_rust_before_and_after_mutation() {
    use verified::certificate::{
        self, FunctionCertificate, GuardedFunctionCertificate, GuardedRange, TagTest, VariantState,
    };
    use verified::{Cond, Kind, Loc::Slot};

    let validate = entry("validate_text");
    let rows = vec![
        Lir::Label(10),
        Lir::Enter { words: 4 },
        Lir::Const { dst: 0, word: 1 },
        Lir::BranchZero {
            cond: 0,
            target: 40,
        },
        Lir::Const { dst: 1, word: 1 },
        Lir::Const { dst: 2, word: 200 },
        Lir::Jump(60),
        Lir::Label(40),
        Lir::Const { dst: 1, word: 0 },
        Lir::Const { dst: 2, word: 1 },
        Lir::Label(60),
        Lir::BranchZero {
            cond: 1,
            target: 80,
        },
        Lir::Return,
        Lir::Label(80),
        Lir::Not { dst: 3, a: 2 },
        Lir::Return,
    ];
    let mut annotations = vec![vec![]; rows.len()];
    annotations[3].push((Slot(0), Kind::Bool));
    for pc in [5, 6, 9, 10, 11] {
        annotations[pc].push((Slot(1), Kind::Bool));
    }
    for pc in [13, 14] {
        annotations[pc].push((Slot(2), Kind::Bool));
    }
    let mut program = vec![("main".into(), rows)];
    let mut cert = Certificate {
        functions: vec![FunctionCertificate {
            annotations,
            ..Default::default()
        }],
        ..Default::default()
    };
    let mut states = vec![vec![VariantState::default(); 12]];
    for pc in [5, 6] {
        states[0][pc].values.push((Slot(1), 1));
    }
    for pc in [10, 11] {
        states[0][pc].guards.push(GuardedRange {
            tag: Slot(1),
            discriminant: 0,
            payload: Slot(2),
            kind: Kind::Bool,
        });
    }
    let check_guarded = |program: &[(String, Vec<Lir>)],
                         cert: &Certificate,
                         states: &[GuardedFunctionCertificate],
                         accepted: bool| {
        let mut cert = cert.clone();
        cert.variants = states.to_vec();
        let rust = certificate::validate(program, &cert);
        assert_eq!(rust.is_ok(), accepted);
        let expected = rust.map_or_else(|rejection| format!("{rejection}\n"), |_| "ok\n".into());
        let mut words = vec![];
        program_words(program, &mut words);
        cert_words(&cert, &mut words);
        assert_eq!(validate.text(&bytes_of(&words)), expected);
    };
    let check = |program: &[(String, Vec<Lir>)],
                 cert: &Certificate,
                 states: &[Vec<VariantState>],
                 accepted: bool| {
        let guarded: Vec<_> = states
            .iter()
            .map(|states| GuardedFunctionCertificate {
                states: states.clone(),
                ..Default::default()
            })
            .collect();
        check_guarded(program, cert, &guarded, accepted);
    };
    check(&program, &cert, &states, true);
    states[0][11].guards.push(GuardedRange {
        tag: Slot(1),
        discriminant: 2,
        payload: Slot(3),
        kind: Kind::Bool,
    });
    check(&program, &cert, &states, true);
    states[0][11].guards[1].discriminant = 1;
    check(&program, &cert, &states, false);
    states[0][11].guards.pop();
    let inferred = certificate::check_guarded(&program).expect("generated join guard");
    check_guarded(&program, &inferred, &inferred.variants, true);
    let mut fallthrough = program.clone();
    fallthrough[0].1.push(Lir::Scope {
        ovf: verified::TrapKind::Overflow.label(),
        div0: verified::TrapKind::DivisionByZero.label(),
    });
    let mut unsealed = inferred.clone();
    unsealed.functions[0].annotations.push(vec![]);
    unsealed.variants[0].states.push(VariantState::default());
    check_guarded(&fallthrough, &unsealed, &unsealed.variants, false);
    let generate = entry("guarded_certificate_text");
    assert_eq!(generate.text(&check_input(&program)), cert_text(&inferred));
    let fallback = entry("certificate_text");
    for (name, source) in [
        (
            "mixed enum",
            "copy enum E { Byte(u8), Flag(bool) }
         fn f(e: E) -> bool { match e { E::Flag(b) => !b, E::Byte(_) => false } }
         fn main() -> (bool, bool) { (f(E::Byte(7)), f(E::Flag(true))) }",
        ),
        (
            "implicit Fail",
            include_str!("fixtures/verified_codegen/fail_implicit.ves"),
        ),
        (
            "nested explicit Fail",
            include_str!("fixtures/verified_codegen/fail_try.ves"),
        ),
        (
            "region unit",
            include_str!("fixtures/verified_codegen/region_unit.ves"),
        ),
        (
            "regions",
            include_str!("fixtures/verified_codegen/regions.ves"),
        ),
        (
            "Fail across a region",
            include_str!("fixtures/verified_codegen/region_fail.ves"),
        ),
        (
            "exhausted region",
            include_str!("fixtures/verified_codegen/region_exhausted.ves"),
        ),
        (
            "syntax pages",
            include_str!("fixtures/verified_codegen/syntax_pages.ves"),
        ),
    ] {
        let parsed = vesper::parser::parse(source);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let target = verified::Target::from_triple("x86_64-unknown-linux-gnu").unwrap();
        let lowered = verified::compile(
            &checked.world,
            "main",
            &verified::Options {
                require_certificate: true,
                ..verified::Options::new(target)
            },
        )
        .unwrap();
        assert!(!check_differs(&fallback, name, &lowered.lir));
    }
    states[0][10].guards[0].discriminant = 1;
    check(&program, &cert, &states, false);
    states[0][10].guards[0].discriminant = 0;
    states[0][0].values.push((Slot(0), 1));
    check(&program, &cert, &states, false);
    states[0][0].values.clear();

    // Refine on the nonzero result of comparing the tag with a literal.
    let rows = &mut program[0].1;
    rows[1] = Lir::Enter { words: 7 };
    rows.splice(
        11..13,
        [
            Lir::Const { dst: 4, word: 0 },
            Lir::Compare {
                cond: Cond::Eq,
                kind: Kind::U64,
                dst: 5,
                a: 1,
                b: 4,
            },
            Lir::Not { dst: 6, a: 5 },
            Lir::BranchZero {
                cond: 5,
                target: 70,
            },
        ],
    );
    rows.extend([Lir::Label(70), Lir::Return]);
    let annotations = &mut cert.functions[0].annotations;
    annotations.splice(
        12..13,
        [
            vec![(Slot(1), Kind::Bool), (Slot(4), Kind::Bool)],
            vec![(Slot(5), Kind::Bool)],
            vec![(Slot(5), Kind::Bool)],
        ],
    );
    annotations.extend([vec![], vec![]]);
    let guards = states[0][11].guards.clone();
    states[0].extend([
        VariantState {
            guards: guards.clone(),
            values: vec![(Slot(4), 0)],
            ..Default::default()
        },
        VariantState {
            guards,
            tests: vec![TagTest {
                condition: 5,
                tag: Slot(1),
                discriminant: 0,
            }],
            ..Default::default()
        },
    ]);
    let before_branch = states[0][13].clone();
    states[0].push(before_branch);
    check(&program, &cert, &states, true);
    states[0][13].tests[0].discriminant = 1;
    check(&program, &cert, &states, false);
    states[0][13].tests[0].discriminant = 0;
    program[0].1[13] = Lir::Not { dst: 5, a: 5 };
    check(&program, &cert, &states, false);

    // The caller sends a non-Boolean payload with a different tag.
    // The callee may read the payload as Boolean only on the guarded edge.
    use verified::Loc::{In, Out};
    let caller = vec![
        Lir::Label(10),
        Lir::Enter { words: 2 },
        Lir::Const { dst: 0, word: 1 },
        Lir::Const { dst: 1, word: 200 },
        Lir::StoreOut { index: 0, src: 0 },
        Lir::StoreOut { index: 1, src: 1 },
        Lir::Call { callee: 20 },
        Lir::Return,
    ];
    let callee = vec![
        Lir::Label(20),
        Lir::Enter { words: 3 },
        Lir::LoadIn { dst: 0, index: 0 },
        Lir::LoadIn { dst: 1, index: 1 },
        Lir::BranchZero {
            cond: 0,
            target: 22,
        },
        Lir::Return,
        Lir::Label(22),
        Lir::Not { dst: 2, a: 1 },
        Lir::Return,
    ];
    let ranges = |len, locations: &[(usize, verified::Loc)]| {
        let mut annotations = vec![vec![]; len];
        for &(pc, loc) in locations {
            annotations[pc].push((loc, Kind::Bool));
        }
        FunctionCertificate {
            annotations,
            ..Default::default()
        }
    };
    let cert = Certificate {
        functions: vec![
            ranges(
                caller.len(),
                &[(3, Slot(0)), (4, Slot(0)), (5, Out(0)), (6, Out(0))],
            ),
            ranges(
                callee.len(),
                &[
                    (0, In(0)),
                    (1, In(0)),
                    (2, In(0)),
                    (3, Slot(0)),
                    (4, Slot(0)),
                    (6, Slot(1)),
                    (7, Slot(1)),
                ],
            ),
        ],
        ..Default::default()
    };
    let program = vec![("caller".into(), caller), ("callee".into(), callee)];
    let guard = |tag, payload| GuardedRange {
        tag,
        discriminant: 0,
        payload,
        kind: Kind::Bool,
    };
    let mut states = vec![
        vec![VariantState::default(); 7],
        vec![VariantState::default(); 5],
    ];
    states[0][3].values.push((Slot(0), 1));
    for (pc, tag, payload) in [
        (4, Slot(0), Slot(1)),
        (5, Out(0), Slot(1)),
        (6, Out(0), Out(1)),
    ] {
        states[0][pc].guards.push(guard(tag, payload));
    }
    for (pc, tag, payload) in [
        (0, In(0), In(1)),
        (1, In(0), In(1)),
        (2, In(0), In(1)),
        (3, Slot(0), In(1)),
        (4, Slot(0), Slot(1)),
    ] {
        states[1][pc].guards.push(guard(tag, payload));
    }
    check(&program, &cert, &states, true);
    states[1][0].guards[0].discriminant = 1;
    check(&program, &cert, &states, false);
    states[1][0].guards[0].discriminant = 0;
    let mut guarded: Vec<_> = states
        .into_iter()
        .map(|states| GuardedFunctionCertificate {
            states,
            ..Default::default()
        })
        .collect();
    let returned = guard(In(0), In(1));
    guarded[0].states.push(VariantState {
        guards: vec![guard(Out(0), Out(1))],
        ..Default::default()
    });
    check_guarded(&program, &cert, &guarded, false);
    for state in &mut guarded[1].states[3..] {
        state.guards.push(returned);
    }
    guarded[1]
        .states
        .resize_with(program[1].1.len(), || VariantState {
            guards: vec![returned],
            ..Default::default()
        });
    guarded[1].post.push(returned);
    check_guarded(&program, &cert, &guarded, true);
    guarded[0].states[7].guards.clear();
    guarded[1].post[0].discriminant = 1;
    check_guarded(&program, &cert, &guarded, false);
    guarded[1].post[0] = GuardedRange {
        kind: Kind::F64,
        ..returned
    };
    check_guarded(&program, &cert, &guarded, false);
    guarded[1].post[0] = guard(Slot(0), In(1));
    check_guarded(&program, &cert, &guarded, false);

    let mut program = vec![(
        "signed_word".into(),
        vec![
            Lir::Label(10),
            Lir::Enter { words: 1 },
            Lir::Const { dst: 0, word: 0 },
            Lir::Return,
        ],
    )];
    let mut cert = certificate::generate(&program);
    for facts in &mut cert.functions[0].annotations {
        facts.clear();
    }
    cert.functions[0].signed_constants.insert(2);
    let mut states = vec![vec![VariantState::default(); 4]];
    states[0][3].values.push((Slot(0), -WORD_MODULUS));
    check(&program, &cert, &states, true);
    cert.functions[0].signed_constants.clear();
    check(&program, &cert, &states, false);
    const LARGE_POSITIVE: u64 = 1 << 32;
    program[0].1[2] = Lir::Const {
        dst: 0,
        word: LARGE_POSITIVE,
    };
    cert.functions[0].annotations[3].push((Slot(0), Kind::I64));
    states[0][3].values[0].1 = i128::from(LARGE_POSITIVE);
    check(&program, &cert, &states, true);
}

/// ABBA: Rust's `certificate::check` against the Vesper entry with its
/// input encoding and text unpacking, over the corpus programs.
#[test]
fn certificate_flip_gate() {
    if !speed() {
        return;
    }
    let programs: Vec<_> = corpus_programs().into_iter().map(|(_, p)| p).collect();
    let inputs: Vec<Vec<u8>> = programs.iter().map(|p| check_input(p)).collect();
    let check = entry("certificate_text");
    let (r, v) = abba(
        "verified certificate check",
        &mut || {
            time(|| {
                for _ in 0..5 {
                    for p in &programs {
                        std::hint::black_box(rust_check_text(p));
                    }
                }
            })
        },
        &mut || {
            time(|| {
                for _ in 0..5 {
                    for i in &inputs {
                        std::hint::black_box(check.text(i));
                    }
                }
            })
        },
    );
    println!(
        "flip-gate pairs rust={} vesper={}",
        r.as_nanos(),
        v.as_nanos()
    );
}

// ----- part 4a: the lowering ---------------------------------------------------
//
// `lower.ves` against `lower::plan` and `lower::function`, through
// `verified_codegen::lowering_for_test`: the program `compile` lowers (after
// ir_opt, monomorphization and evidence passing), as ir_words encodes it,
// then the entry, the limits, whether the region prelude is active and the
// names of the world's functions, after the expression rows of the payload
// pool (`expr_rows`). The package prints every planned function's rows in
// the Rust `Debug` form, or the error's text. `handle Fail` handlers
// (part 4c-1) and regions (part 4c-2) are lowered.

/// `lower_input`'s text for the Rust lowering's result.
fn rust_lowering_text(lowered: &Result<Program, verified::VerifiedError>) -> String {
    use std::fmt::Write as _;
    match lowered {
        Ok(functions) => {
            let mut out = String::new();
            for (name, rows) in functions {
                writeln!(out, "fn {name}").unwrap();
                for row in rows {
                    writeln!(out, "{row:?}").unwrap();
                }
            }
            out
        }
        Err(e) => format!("error: {e}\n"),
    }
}

/// Every corpus world's lowering input and the Rust result: (name, input,
/// Rust text), for the programs without handler sites.
fn lowering_cases(options: &verified::Options) -> Vec<(String, Vec<u8>, String)> {
    lowering_programs(options)
        .into_iter()
        .map(|(name, _, input, rust)| (name, input, rust))
        .collect()
}

/// [`lowering_cases`] with each case's world index and program.
#[allow(clippy::type_complexity)]
fn lowering_programs(
    options: &verified::Options,
) -> Vec<(String, (usize, vesper::ir::Program), Vec<u8>, String)> {
    let mut out = vec![];
    for (k, case) in corpus().iter().enumerate().step_by(stride()) {
        let Ok((program, sites, lowered)) =
            verified::lowering_for_test(&case.world, "main", options)
        else {
            continue;
        };
        if sites {
            continue;
        }
        let Some(input) = lowering_input(&case.world, &program, "main", options) else {
            continue;
        };
        let rust = rust_lowering_text(&lowered);
        out.push((case.name.clone(), (k, program), input, rust));
    }
    out
}

#[test]
fn lowering_matches_rust_on_the_corpus() {
    let Some(target) = verified::Target::host() else {
        eprintln!("verified lowering: no verified target for this host");
        return;
    };
    let lower = entry("lowering_text");
    let mut bad = 0;
    let mut compared = 0;
    let mut lowered = 0;
    let mut not_ported = 0;
    for optimize in [true, false] {
        let mut options = verified::Options::new(target);
        options.optimize = optimize;
        for (name, input, rust) in lowering_cases(&options) {
            let vesper = lower.text(&input);
            if vesper.starts_with("error: not ported") {
                not_ported += 1;
                continue;
            }
            compared += 1;
            if !rust.starts_with("error: ") {
                lowered += 1;
            }
            if vesper != rust {
                bad += 1;
                if bad <= 5 {
                    let d = first_difference(&rust, &vesper);
                    eprintln!(
                        "verified lowering ({name}, optimize {optimize}): first difference {d:?}"
                    );
                }
            }
        }
    }
    eprintln!(
        "verified lowering corpus: {bad} of {compared} programs differ ({lowered} lowered, {not_ported} not ported)"
    );
    println!("flip-gate differential differences={bad} cases={compared}");
    assert!(lowered > 20, "only {lowered} corpus programs lower");
    assert_eq!(bad, 0);
}

#[test]
fn short_lived_frame_slots_match_rust() {
    let mut source = String::from(
        "fn work(x: u64, choose: bool) -> u64 { let part = if choose { let mut value = x;",
    );
    for _ in 0..32 {
        source.push_str("value = wrapping_add(value, 1);");
    }
    source.push_str(
        "value } else { x }; wrapping_add(part, x) }
         fn main() -> (u64, u64) { (work(5, true), work(5, false)) }",
    );

    let parsed = vesper::parser::parse(&source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let checked = vesper::check::check(&parsed.module);
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
    let mut options = verified::Options::new(verified::Target::X86_64_LINUX);
    options.optimize = false;
    let (program, sites, lowered) =
        verified::lowering_for_test(&checked.world, "main", &options).unwrap();
    assert!(!sites);
    assert!(lowered.is_ok(), "{lowered:?}");
    let rust = rust_lowering_text(&lowered);
    let (_, rows) = lowered
        .as_ref()
        .unwrap()
        .iter()
        .find(|(name, _)| name == "work")
        .unwrap();
    assert!(
        rows.iter()
            .any(|row| matches!(row, Lir::Enter { words } if *words <= 12))
    );
    let input = lowering_input(&checked.world, &program, "main", &options).unwrap();
    let port = package().entry("lowering_text", false).text(&input);
    assert_eq!(first_difference(&rust, &port), None);
}

#[test]
fn lexical_region_capabilities_match_rust() {
    check_fixture_lowering(&[
        "tests/fixtures/regions/aggregates.ves",
        "tests/fixtures/verified_codegen/region_fail.ves",
        "tests/fixtures/verified_codegen/syntax_pages.ves",
    ]);
}

#[test]
fn caught_arithmetic_frames_match_rust() {
    check_fixture_lowering(&["tests/fixtures/verified_codegen/fail_implicit.ves"]);
}

fn check_fixture_lowering(paths: &[&str]) {
    let lower = package().entry("lowering_text", false);
    for path in paths {
        let source = std::fs::read_to_string(repo().join(path)).unwrap();
        let parsed = vesper::parser::parse(&source);
        assert!(
            parsed.diagnostics.is_empty(),
            "{path}: {:?}",
            parsed.diagnostics
        );
        let checked = vesper::check::check(&parsed.module);
        assert!(
            checked.diagnostics.is_empty(),
            "{path}: {:?}",
            checked.diagnostics
        );
        for optimize in [true, false] {
            let mut options = verified::Options::new(verified::Target::X86_64_LINUX);
            options.optimize = optimize;
            let (program, sites, lowered) =
                verified::lowering_for_test(&checked.world, "main", &options).unwrap();
            assert!(!sites, "{path}");
            assert!(lowered.is_ok(), "{path}: {lowered:?}");
            let input = lowering_input(&checked.world, &program, "main", &options).unwrap();
            let rust = rust_lowering_text(&lowered);
            let vesper = lower.text(&input);
            assert_eq!(
                first_difference(&rust, &vesper),
                None,
                "{path}, optimize={optimize}"
            );
        }
    }
}

/// ABBA timing of the lowering (`CHECK_HARNESS_SPEED=1`): the Rust plan,
/// lowering and text against the package's decode, plan, lowering and
/// text, over the corpus programs the package lowers.
#[test]
fn lowering_flip_gate() {
    if !speed() {
        return;
    }
    let Some(target) = verified::Target::host() else {
        return;
    };
    let options = verified::Options::new(target);
    let lower = entry("lowering_text");
    let cases: Vec<_> = lowering_programs(&options)
        .into_iter()
        .filter(|(_, _, input, _)| !lower.text(input).starts_with("error: not ported"))
        .collect();
    let (r, v) = abba(
        "verified lowering",
        &mut || {
            time(|| {
                for _ in 0..5 {
                    for (_, (k, program), _, _) in &cases {
                        let world = &corpus()[*k].world;
                        let lowered = verified::lower_for_test(world, program, "main", &options);
                        std::hint::black_box(rust_lowering_text(&lowered));
                    }
                }
            })
        },
        &mut || {
            time(|| {
                for _ in 0..5 {
                    for (_, _, input, _) in &cases {
                        std::hint::black_box(lower.text(input));
                    }
                }
            })
        },
    );
    println!(
        "flip-gate pairs rust={} vesper={}",
        r.as_nanos(),
        v.as_nanos()
    );
}

// ----- part 4b: monomorphization (mono.ves) ---------------------------------
//
// `mono_words` reads the world and the Place IR after ir_opt, then an extra
// section: the entry, the instance limit, every world function's generics
// (name, then (name, row) per generic) and `World::calls` ((start, end), then
// (name, type) per argument). Names and types are indices into the input's
// tables. It answers 0 and the monomorphized program's
// words, or 1 and the error's packed text.

/// The text both sides compare: the program's canonical dump, or the
/// error's text.
fn rust_mono_text(mono: &Result<vesper::ir::Program, verified::VerifiedError>) -> String {
    match mono {
        Ok(p) => ir_words::dump(p),
        Err(e) => format!("error: {e}\n"),
    }
}

fn vesper_mono_text(words: &[u64], pool: &ir_words::Pool) -> String {
    match words.first() {
        Some(0) => ir_words::dump(&ir_words::decode_program(&words[1..], pool)),
        Some(_) => unpack_text(&words[1..]),
        None => "error: empty output\n".to_owned(),
    }
}

/// One corpus program's monomorphization case.
struct MonoCase {
    name: String,
    input: Vec<u8>,
    pool: ir_words::Pool,
    rust: String,
}

fn mono_cases(options: &verified::Options) -> Vec<MonoCase> {
    let mut out = vec![];
    for case in corpus().iter().step_by(stride()) {
        let Ok((program, max, mono)) = verified::mono_for_test(&case.world, "main", options) else {
            continue;
        };
        let Some((input, pool)) = mono_input(&case.world, &program, "main", max, None) else {
            continue;
        };
        out.push(MonoCase {
            name: case.name.clone(),
            input,
            pool,
            rust: rust_mono_text(&mono),
        });
    }
    out
}

#[test]
fn mono_matches_rust_on_the_corpus() {
    let Some(target) = verified::Target::host() else {
        eprintln!("verified mono: no verified target for this host");
        return;
    };
    let mono = entry("mono_words");
    let mut bad = 0;
    let mut compared = 0;
    let mut generic = 0;
    let mut not_ported = 0;
    for optimize in [true, false] {
        let mut options = verified::Options::new(target);
        options.optimize = optimize;
        for case in mono_cases(&options) {
            let vesper = vesper_mono_text(&mono.words(&case.input), &case.pool);
            if vesper.starts_with("error: not ported") {
                not_ported += 1;
                continue;
            }
            compared += 1;
            if case.rust.contains('<') || case.rust.contains("unsupported Generic") {
                generic += 1;
            }
            if vesper != case.rust {
                bad += 1;
                if bad <= 5 {
                    let d = first_difference(&case.rust, &vesper);
                    eprintln!(
                        "verified mono ({}, optimize {optimize}): first difference {d:?}",
                        case.name
                    );
                }
            }
        }
    }
    eprintln!(
        "verified mono corpus: {bad} of {compared} programs differ ({generic} with instances or generic errors, {not_ported} not ported)"
    );
    println!("flip-gate differential differences={bad} cases={compared}");
    assert!(compared > 100, "only {compared} corpus programs compared");
    assert_eq!(bad, 0);
}

// The front half: monomorphization, evidence passing and the lowering in
// one Vesper pass (`front_text`), against Rust's, on every corpus program.

/// One corpus program's front-half case.
struct FrontCase {
    name: String,
    world: usize,
    program: vesper::ir::Program,
    input: Vec<u8>,
    rust: String,
}

fn front_cases(options: &verified::Options) -> Vec<FrontCase> {
    let mut out = vec![];
    for (k, case) in corpus().iter().enumerate().step_by(stride()) {
        let Ok((program, max, outcome)) = verified::front_for_test(&case.world, "main", options)
        else {
            continue;
        };
        let rust = match outcome {
            Ok(o) => rust_lowering_text(&o.lowered),
            Err(e) => format!("error: {e}\n"),
        };
        let Some((input, _)) = mono_input(&case.world, &program, "main", max, Some(options)) else {
            continue;
        };
        out.push(FrontCase {
            name: case.name.clone(),
            world: k,
            program,
            input,
            rust,
        });
    }
    out
}

#[test]
fn front_matches_rust_on_the_corpus() {
    let Some(target) = verified::Target::host() else {
        eprintln!("verified front: no verified target for this host");
        return;
    };
    let front = entry("front_text");
    let mut bad = 0;
    let mut compared = 0;
    let mut lowered = 0;
    let mut not_ported = 0;
    for optimize in [true, false] {
        let mut options = verified::Options::new(target);
        options.optimize = optimize;
        for case in front_cases(&options) {
            let vesper = front.text(&case.input);
            if vesper.starts_with("error: not ported") {
                not_ported += 1;
                continue;
            }
            compared += 1;
            if !case.rust.starts_with("error: ") {
                lowered += 1;
            }
            if vesper != case.rust {
                bad += 1;
                if bad <= 5 {
                    let d = first_difference(&case.rust, &vesper);
                    eprintln!(
                        "verified front ({}, optimize {optimize}): first difference {d:?}",
                        case.name
                    );
                }
            }
        }
    }
    eprintln!(
        "verified front corpus: {bad} of {compared} programs differ ({lowered} lowered, {not_ported} not ported)"
    );
    println!("flip-gate differential differences={bad} cases={compared}");
    assert!(lowered > 20, "only {lowered} corpus programs lower");
    assert_eq!(bad, 0);
}

/// ABBA timing of the front half (`CHECK_HARNESS_SPEED=1`): Rust's
/// monomorphization, evidence passing, plan, lowering and text against the
/// package's decode, monomorphization, evidence passing, plan, lowering and
/// text, over the corpus programs the package lowers.
#[test]
fn front_flip_gate() {
    if !speed() {
        return;
    }
    let Some(target) = verified::Target::host() else {
        return;
    };
    let options = verified::Options::new(target);
    let front = entry("front_text");
    let cases: Vec<_> = front_cases(&options)
        .into_iter()
        .filter(|c| !front.text(&c.input).starts_with("error: not ported"))
        .collect();
    let (r, v) = abba(
        "verified front",
        &mut || {
            time(|| {
                for _ in 0..5 {
                    for c in &cases {
                        let world = &corpus()[c.world].world;
                        let lowered =
                            verified::front_timing_for_test(world, &c.program, "main", &options);
                        std::hint::black_box(rust_lowering_text(&lowered));
                    }
                }
            })
        },
        &mut || {
            time(|| {
                for _ in 0..5 {
                    for c in &cases {
                        std::hint::black_box(front.text(&c.input));
                    }
                }
            })
        },
    );
    println!(
        "flip-gate pairs rust={} vesper={}",
        r.as_nanos(),
        v.as_nanos()
    );
}

// Part 4d-1: `compile` end to end (`compile_words`) against Rust's.

/// `compile_words`'s text and bytes for a Rust `compile` result.
fn rust_compile(r: &Result<verified::Artifact, verified::VerifiedError>) -> (String, Vec<u8>) {
    match r {
        Ok(a) => {
            let cert = match &a.certificate {
                Ok(c) => cert_text(c),
                Err(r) => format!("{r}\n"),
            };
            (
                format!(
                    "code {}\ninstructions {}\nresult {}\n{cert}",
                    a.code_len,
                    a.machine_instructions,
                    a.result_words.len()
                ),
                a.bytes.clone(),
            )
        }
        Err(e) => (format!("error: {e}\n"), vec![]),
    }
}

/// The two packings `compile_words` returns.
fn vesper_compile(compile: &Entry, input: &[u8]) -> (String, Vec<u8>) {
    let words = compile.words(input);
    let unpack = |at: usize| -> (Vec<u8>, usize) {
        let len = words[at] as usize;
        let n = len.div_ceil(8);
        let mut b: Vec<u8> = words[at + 1..at + 1 + n]
            .iter()
            .flat_map(|w| w.to_le_bytes())
            .collect();
        b.truncate(len);
        (b, at + 1 + n)
    };
    let (text, at) = unpack(0);
    let (bytes, _) = unpack(at);
    (String::from_utf8(text).unwrap(), bytes)
}

const TRIPLES: [&str; 5] = [
    "x86_64-unknown-linux-gnu",
    "aarch64-unknown-linux-gnu",
    "aarch64-apple-darwin",
    "x86_64-pc-windows-msvc",
    "riscv64gc-unknown-linux-gnu",
];

#[test]
fn compile_matches_rust_on_the_corpus() {
    const MODES: [bool; 2] = [true, false];
    const PROTOCOLS: [verified::ResultProtocol; 2] = [
        verified::ResultProtocol::ExitStatus,
        verified::ResultProtocol::Words,
    ];
    const REPORT_LIMIT: usize = 5;
    let compile = entry("compile_words");
    let mut worlds = 0usize;
    let mut front_skips = 0;
    let mut unencodable = 0;
    let mut byte_differences = 0;
    let mut bad = 0;
    let mut compared = 0;
    let mut built = 0;
    for_each_codegen_case(|case| {
        worlds += 1;
        drop(case.module);
        let world = &case.world;
        for optimize in MODES {
            let mut base =
                verified::Options::new(verified::Target::from_triple(TRIPLES[0]).unwrap());
            base.optimize = optimize;
            // Same input and eligibility as front_cases. Only the outer
            // optimized-program error skips a case. Both compilers still
            // have to agree on every subsequent refusal.
            let Ok((program, max)) = verified::optimized_program(world, "main", &base) else {
                front_skips += 1;
                continue;
            };
            let Some((front, _)) = mono_input(world, &program, "main", max, Some(&base)) else {
                unencodable += 1;
                continue;
            };
            drop(program);
            for triple in TRIPLES {
                for protocol in PROTOCOLS {
                    let options = verified::Options {
                        protocol,
                        optimize,
                        ..verified::Options::new(verified::Target::from_triple(triple).unwrap())
                    };
                    let rust = rust_compile(&verified::compile(world, "main", &options));
                    let mut input: Vec<u8> = target_words(&options)
                        .iter()
                        .flat_map(|w| w.to_le_bytes())
                        .collect();
                    input.extend_from_slice(&front);
                    let vesper = vesper_compile(&compile, &input);
                    compared += 1;
                    if !rust.0.starts_with("error: ") {
                        built += 1;
                    }
                    if vesper != rust {
                        bad += 1;
                        byte_differences += usize::from(vesper.1 != rust.1);
                        if bad <= REPORT_LIMIT {
                            let d = first_difference(&rust.0, &vesper.0);
                            let at = rust
                                .1
                                .iter()
                                .zip(&vesper.1)
                                .position(|(r, v)| r != v)
                                .or_else(|| {
                                    (rust.1.len() != vesper.1.len())
                                        .then_some(rust.1.len().min(vesper.1.len()))
                                });
                            eprintln!(
                                "verified compile ({}, {triple}, {protocol:?}, optimize {optimize}): text difference {d:?}, first byte difference {at:?}, {} vs {} bytes",
                                case.name,
                                rust.1.len(),
                                vesper.1.len()
                            );
                        }
                    }
                }
            }
        }
    });
    eprintln!(
        "verified compile corpus: {bad} of {compared} builds differ ({built} built, {byte_differences} byte mismatches), {worlds} worlds, {front_skips} front skips, {unencodable} unencodable inputs"
    );
    println!("flip-gate differential differences={bad} cases={compared}");
    let inputs = worlds * MODES.len() - front_skips - unencodable;
    assert_eq!(compared, inputs * TRIPLES.len() * PROTOCOLS.len());
    assert!(built > 200, "only {built} corpus builds");
    assert_eq!(bad, 0);
}

/// ABBA timing of `compile` end to end (`CHECK_HARNESS_SPEED=1`, host
/// target): Rust's monomorphization, evidence passing, lowering,
/// certificate and back half against `compile_words`, over the corpus
/// programs the package builds.
#[test]
fn compile_flip_gate() {
    if !speed() {
        return;
    }
    let Some(target) = verified::Target::host() else {
        return;
    };
    let options = verified::Options::new(target);
    let compile = entry("compile_words");
    // The swap's whole path from the checked world, as the hybrid runs it
    // (crates/vesper-hybrid/src/swap/verified_codegen.rs): the optimized
    // program and `compile_input`'s encoding, `compile_words` and the
    // decoding, against Rust's `build` from the same world. Worlds the
    // port refuses (Rust's build then runs) are left out.
    let worlds: Vec<_> = corpus()
        .iter()
        .step_by(stride())
        .map(|c| &c.world)
        .filter(|world| {
            compile_input(world, "main", &options)
                .ok()
                .flatten()
                .is_some_and(|input| !vesper_compile(&compile, &input).0.starts_with("error: "))
        })
        .collect();
    let rust = || {
        time(|| {
            for _ in 0..5 {
                for world in &worlds {
                    std::hint::black_box(verified::rust_build(world, "main", &options)).ok();
                }
            }
        })
        .as_nanos()
    };
    let vesper = || {
        time(|| {
            for _ in 0..5 {
                for world in &worlds {
                    let input = compile_input(world, "main", &options).unwrap().unwrap();
                    std::hint::black_box(vesper_compile(&compile, &input));
                }
            }
        })
        .as_nanos()
    };
    // `aspect ci flip-gate verified-codegen`: one pair per epoch, each the
    // sum of two Rust and two Vesper runs in ABBA order, after a warm-up.
    let epochs: usize = std::env::var("VERIFIED_GATE_EPOCHS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(12);
    rust();
    vesper();
    let mut pairs = String::new();
    for _ in 0..epochs {
        let (r1, v1, v2, r2) = (rust(), vesper(), vesper(), rust());
        pairs += &format!(" {}:{}", r1 + r2, v1 + v2);
    }
    eprintln!("compile workload: {} worlds", worlds.len());
    println!("flip-gate pairs compile{pairs}");
}

// Part 4d-4: `coverage` (every refusal of every function) against Rust's.

/// The coverage differential covers every function of a world, which
/// `ir_opt` and the encoding make slow (about 2 s a world), so it keeps
/// every 16th corpus world by default (`VERIFIED_COVERAGE_STRIDE=n`), on
/// top of `VERIFIED_CODEGEN_STRIDE`.
/// The fewest corpus programs, estimated from the sampled ones, that must
/// still exercise a coverage refusal. The 1-in-16 sample moves as the corpus
/// grows, so this is a floor on the estimate, not an exact count.
const MIN_REFUSING_CORPUS_PROGRAMS: usize = 150;

fn coverage_stride() -> usize {
    stride()
        * std::env::var("VERIFIED_COVERAGE_STRIDE")
            .ok()
            .and_then(|s| s.parse().ok())
            .filter(|&n| n > 0)
            .unwrap_or(16)
}

/// `coverage`'s listing, or the error, as `coverage_text` prints it.
fn rust_coverage(
    world: &vesper::check::World,
    roots: Option<&std::collections::BTreeSet<String>>,
    optimize: bool,
) -> String {
    match verified::coverage(world, roots, optimize) {
        Ok(c) => c.listing(),
        Err(e) => format!("error: {e}\n"),
    }
}

#[test]
fn coverage_matches_rust_on_the_corpus() {
    if verified::Target::host().is_none() {
        eprintln!("verified coverage: no verified target for this host");
        return;
    }
    let cover = entry("coverage_text");
    let mut bad = 0;
    let mut compared = 0;
    let mut refused = 0;
    let mut rust_time = std::time::Duration::ZERO;
    let mut vesper_time = std::time::Duration::ZERO;
    let mut encode_time = std::time::Duration::ZERO;
    for optimize in [true, false] {
        for case in corpus().iter().step_by(coverage_stride()) {
            let te = std::time::Instant::now();
            let Some(input) = coverage_input(&case.world, None, optimize) else {
                continue;
            };
            encode_time += te.elapsed();
            let t0 = std::time::Instant::now();
            let rust = rust_coverage(&case.world, None, optimize);
            let t1 = std::time::Instant::now();
            let vesper = cover.text(&input);
            rust_time += t1 - t0;
            vesper_time += t1.elapsed();
            compared += 1;
            if !rust.contains("\nrefusals: 0\n") {
                refused += 1;
            }
            if vesper != rust {
                bad += 1;
                if bad <= 5 {
                    let d = first_difference(&rust, &vesper);
                    eprintln!(
                        "verified coverage ({}, optimize {optimize}): first difference {d:?}",
                        case.name
                    );
                }
            }
        }
    }
    eprintln!(
        "verified coverage corpus: {bad} of {compared} programs differ ({refused} with refusals); \
         Rust {:.2} s, Vesper {:.2} s (encoding {:.2} s)",
        rust_time.as_secs_f64(),
        vesper_time.as_secs_f64(),
        encode_time.as_secs_f64()
    );
    println!("flip-gate differential differences={bad} cases={compared}");
    assert!(
        refused * coverage_stride() > MIN_REFUSING_CORPUS_PROGRAMS,
        "only {refused} corpus programs have a refusal"
    );
    assert_eq!(bad, 0);
}

/// A generic instance and a copy specialized for a handler own the
/// `return`s that leave them (#838, `parse_generic_bounds`): the Vesper
/// coverage compiles both, as Rust's does.
#[test]
fn renamed_copies_own_their_returns() {
    if verified::Target::host().is_none() {
        eprintln!("verified coverage: no verified target for this host");
        return;
    }
    let source =
        "linear effect Mem { fn read(index: i64) -> i64; fn write(index: i64, value: i64); }
        fn first_at_least(n: i64) -> i64 eff [Mem] {
            let mut i = 0;
            loop { if Mem::read(i) >= n { return i; } i = wrapping_add(i, 1); }
        }
        fn pick[T: mod copy](x: T, y: T, first: bool) -> T { if first { return x; } y }
        fn main() -> i64 {
            let a = handle Mem in { first_at_least(7) } with {
                return v => v,
                read(i, resume) => resume(wrapping_mul(i, 3)),
                write(_, _, resume) => resume(()),
            };
            wrapping_add(a, pick(1, 2, false))
        }";
    let parsed = vesper::parser::parse(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let checked = vesper::check::check(&parsed.module);
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
    let cover = entry("coverage_text");
    for optimize in [true, false] {
        let rust = rust_coverage(&checked.world, None, optimize);
        assert!(rust.contains("\nrefusals: 0\n"), "{rust}");
        let input = coverage_input(&checked.world, None, optimize).expect("the program encodes");
        assert_eq!(first_difference(&rust, &cover.text(&input)), None);
    }
}
