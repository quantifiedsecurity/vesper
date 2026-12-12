//! `@vesper/verified-input` (packages/vesper-verified-input) against the Rust
//! encoding of `vesper build --codegen verified`'s input
//! (`compile_input` of tests/common/verified_words.rs), slice D of #6558.
//!
//! The Vesper input is built from the source alone (check, lower, optimize),
//! so its names, types and spans are numbered as that chain numbers them, not
//! as the Rust encoder does; the two inputs are compared by what
//! `@vesper/verified-codegen` builds from each: the executable's bytes and
//! the code size, for every program the Rust backend builds.
//!
//! - `VERIFIED_INPUT_STRIDE=n` keeps every n-th corpus `main`.
//! - Each decline is counted by reason, and the differential prints the
//!   flip-gate `differences` line over the programs both sides build.
#[path = "common/check_harness.rs"]
mod check_harness;
#[path = "common/check_words.rs"]
mod check_words;
#[path = "common/ir_words.rs"]
mod ir_words;
#[path = "common/verified_words.rs"]
mod verified_words;

use check_harness::*;
use std::collections::BTreeMap;
use std::sync::OnceLock;
use verified_words::decode_build;
use vesper::verified_codegen as verified;

/// `INPUT_*` of @vesper/verified-input.
const INPUT_BUILT: u64 = 0;

fn package() -> &'static Package {
    static P: OnceLock<Package> = OnceLock::new();
    P.get_or_init(|| Package::load("packages/vesper-verified-input"))
}

fn stride() -> usize {
    std::env::var("VERIFIED_INPUT_STRIDE")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(1)
}

fn word_bytes(words: &[u64]) -> Vec<u8> {
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}

/// What the Rust backend builds for `world` on `options`' target, or `None`.
fn rust_build(
    world: &vesper::check::World,
    options: &verified::Options,
) -> Option<verified::Built> {
    verified::rust_build(world, "main", options).ok()
}

/// `PROTOCOL_*` of @vesper/verified-input.
fn protocol_word(protocol: verified::ResultProtocol) -> u64 {
    match protocol {
        verified::ResultProtocol::ExitStatus => 0,
        verified::ResultProtocol::Words => 1,
    }
}

fn case_input(options: &verified::Options, ast_optimize: bool, source: &str) -> Vec<u8> {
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
    let mut bytes = word_bytes(&[
        arch,
        os,
        u64::from(options.optimize),
        u64::from(ast_optimize),
        protocol_word(options.protocol),
        "main".len() as u64,
    ]);
    bytes.extend(b"main");
    bytes.extend(source.as_bytes());
    bytes
}

#[derive(Default)]
struct Tally {
    same: usize,
    differ: usize,
    /// Declines by `INPUT_*` status.
    declined: BTreeMap<u64, usize>,
    shown: usize,
    names: BTreeMap<u64, Vec<String>>,
}

/// The world the driver lowers after its AST optimizer (`main.rs`): the
/// checked world again when the optimizer rewrote the module.
fn optimized_world(source: &str) -> Option<vesper::check::World> {
    let parsed = vesper::parser::parse(source);
    let mut module = parsed.module;
    let checked = vesper::check::check(&module);
    if !checked.diagnostics.is_empty() {
        return None;
    }
    if vesper::optimize::optimize(&mut module, &checked.expression_types) {
        let again = vesper::check::check(&module);
        return again.diagnostics.is_empty().then_some(again.world);
    }
    Some(checked.world)
}

fn compare(
    entry: &Entry,
    name: &str,
    source: &str,
    world: &vesper::check::World,
    tally: &mut Tally,
) {
    let exit_status = verified::ResultProtocol::ExitStatus;
    compare_with(entry, name, source, world, (false, exit_status), tally);
    if let Some(optimized) = optimized_world(source) {
        compare_with(entry, name, source, &optimized, (true, exit_status), tally);
    }
    // The Stage 1 runner builds the Words protocol (the executable writes its
    // result's eight bytes), as the unoptimized corpus programs.
    compare_with(
        entry,
        name,
        source,
        world,
        (false, verified::ResultProtocol::Words),
        tally,
    );
}

fn compare_with(
    entry: &Entry,
    name: &str,
    source: &str,
    world: &vesper::check::World,
    (ast_optimize, protocol): (bool, verified::ResultProtocol),
    tally: &mut Tally,
) {
    let target = verified::Target::from_triple("x86_64-unknown-linux-gnu").unwrap();
    let options = verified::Options {
        protocol,
        ..verified::Options::new(target)
    };
    let Some(rust) = rust_build(world, &options) else {
        return;
    };
    let words = entry.words(&case_input(&options, ast_optimize, source));
    if words[0] != INPUT_BUILT {
        *tally.declined.entry(words[0]).or_default() += 1;
        tally
            .names
            .entry(words[0])
            .or_default()
            .push(name.to_owned());
        return;
    }
    match decode_build(&words[1..], target) {
        Ok(built) if built.bytes == rust.bytes && built.code_len == rust.code_len => {
            tally.same += 1;
        }
        other => {
            tally.differ += 1;
            if tally.shown < 6 {
                tally.shown += 1;
                match other {
                    Ok(b) => eprintln!(
                        "verified input {name}: {} vs {} bytes, code {} vs {}",
                        b.bytes.len(),
                        rust.bytes.len(),
                        b.code_len,
                        rust.code_len
                    ),
                    Err(e) => eprintln!("verified input {name}: Vesper {e}"),
                }
            }
        }
    }
}

fn assert_source_build_requires_a_certificate(entry: &Entry) {
    let target = verified::Target::from_triple("x86_64-unknown-linux-gnu").unwrap();
    let options = verified::Options::new(target);
    let source = "fn spin() -> i64 { spin() }
                  fn main() -> i64 eff [Fail[ArithOverflow]] { spin() + 1 }";
    let words = entry.words(&case_input(&options, false, source));
    assert_eq!(words.first(), Some(&INPUT_BUILT));
    let Err(error) = decode_build(&words[1..], target) else {
        panic!("uncertified source produced an executable");
    };
    assert!(
        error.to_string().contains("range certificate rejected"),
        "{error}"
    );
    assert_eq!(words.last(), Some(&0), "a rejected build emitted bytes");
}

#[test]
fn fixtures_build_the_same_executables() {
    let entry = package().entry("verified_compile_case", true);
    assert_source_build_requires_a_certificate(&entry);
    let mut tally = Tally::default();
    let dir = repo().join("tests/fixtures/verified_codegen");
    let mut names: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "ves"))
        .collect();
    names.sort();
    for path in names {
        let source = std::fs::read_to_string(&path).unwrap();
        let parsed = vesper::parser::parse(&source);
        if !parsed.diagnostics.is_empty() {
            continue;
        }
        let checked = vesper::check::check(&parsed.module);
        if !checked.diagnostics.is_empty() {
            continue;
        }
        compare(
            &entry,
            &path.file_name().unwrap().to_string_lossy(),
            &source,
            &checked.world,
            &mut tally,
        );
    }
    eprintln!(
        "verified input fixtures: {} same, {} differ, declined {:?}",
        tally.same, tally.differ, tally.declined
    );
    for (status, names) in &tally.names {
        eprintln!("declined {status}: {names:?}");
    }
    println!(
        "flip-gate differential differences={} cases={}",
        tally.differ,
        tally.same + tally.differ
    );
    assert_eq!(tally.differ, 0);
}

#[test]
fn corpus_mains_build_the_same_executables() {
    let entry = package().entry("verified_compile_case", true);
    let mut tally = Tally::default();
    let mut seen = 0usize;
    let step = stride();
    for_each_main_case(|case| {
        seen += 1;
        if !seen.is_multiple_of(step) || case.name.ends_with('/') {
            return;
        }
        let Ok(source) = std::fs::read_to_string(repo().join(&case.name)) else {
            return;
        };
        compare(&entry, &case.name, &source, &case.world, &mut tally);
    });
    eprintln!(
        "verified input corpus: {} same, {} differ, declined {:?}",
        tally.same, tally.differ, tally.declined
    );
    for (status, names) in &tally.names {
        eprintln!("declined {status}: {names:?}");
    }
    println!(
        "flip-gate differential differences={} cases={}",
        tally.differ,
        tally.same + tally.differ
    );
    assert_eq!(tally.differ, 0);
}
