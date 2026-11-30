//! `@vesper/codegen-numeric` against the Rust native lowering's answers
//! (self-hosting SH4 lane 11, #1285), without the Rust compiler.
//!
//! This replaces crates/vesper-codegen-numeric-test, which compiled each
//! program with the root package and compared the objects in process. The
//! Rust answers are pinned in tests/numeric/ (recorded from that test at
//! the commit that deleted it); the Vesper side is built by the committed
//! Stage 2 seed and run against the Cranelift component
//! (tests/support/stage2.rs).
//!
//! - `runtime_symbols_match_the_rust_lowering`: the runtime symbols
//!   (functions and fault messages) that `@vesper/codegen-numeric`'s
//!   `runtime_object` puts in an object must have the bytes and the
//!   relocations (offset, target symbol, kind and addend) that
//!   `native::object_for_target` of a program using regions, `TiledSeq` and
//!   `Box` has, per target and with optimize on and off.
//! - `lane_shape_decisions_match_the_rust_lowering`: `shapes.ves`'s
//!   `vector_decisions` text equals the Rust tables of src/vector.rs and
//!   src/native_vector.rs.
mod support;

use object::{Object, ObjectSection, ObjectSymbol, RelocationTarget};
use std::collections::BTreeMap;
use support::*;

/// Package files in assembly order after `@vesper/cranelift`.
const FILES: [&str; 5] = ["rt.ves", "regions.ves", "tiled.ves", "boxes.ves", "lib.ves"];

/// The pinned Rust answers, one symbol per line: `program|target|optimize|
/// symbol|bytes|fnv1a|relocations`.
const SYMBOL_PINS: &str = include_str!("numeric/symbol_pins.txt");
/// The Rust lane shape decisions (`vector_decisions`'s format).
const DECISIONS: &str = include_str!("numeric/decisions.txt");
/// The pin file's field separator.
const PIN_SEPARATOR: char = '|';
/// The fields of a pin line.
const PIN_FIELDS: usize = 7;

/// FNV-1a, 64 bits: the pins' and `shapes_hash`'s byte hash.
const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0100_0000_01b3;

fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(FNV_OFFSET, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(FNV_PRIME)
    })
}

/// `source` without its `use` items and without the `numeric` hook's root
/// entry: the test assembles the runtime files into one unit with
/// `@vesper/cranelift`'s source, so the imports the package needs as a Loom
/// package name items that are already in scope, and the hook's own files
/// (vector, tiled_ops, floats) would take the unit past the parser's token
/// cap. Each `use` item starts a line and ends at `;`; the hook entry ends
/// at the next line that is `}`.
fn without_uses(source: &str) -> String {
    let mut out = String::new();
    let mut in_use = false;
    let mut in_hook = false;
    for line in source.lines() {
        if line.starts_with("use ") {
            in_use = true;
        }
        if line.starts_with("pub fn numeric_hook(") {
            in_hook = true;
        }
        if in_hook {
            in_hook = line != "}";
            continue;
        }
        if !in_use {
            out.push_str(line);
            out.push('\n');
        }
        if in_use && line.trim_end().ends_with(';') {
            in_use = false;
        }
    }
    out
}

/// The ELF targets compared (the reader is built with ELF support only).
const TARGETS: [&str; 2] = ["x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu"];

/// `lib.ves`'s `RT_*` family bits.
const RT_REGIONS: u32 = 1;
const RT_TILED: u32 = 2;
const RT_BOX_ALLOC: u32 = 4;
const RT_BOX_FREE: u32 = 8;

/// A program of the pins and the runtimes its object holds.
struct Program {
    name: &'static str,
    families: u32,
}

const PROGRAMS: [Program; 3] = [
    Program {
        name: "regions",
        families: RT_REGIONS,
    },
    Program {
        name: "tiled",
        families: RT_REGIONS | RT_TILED,
    },
    Program {
        name: "boxes",
        families: RT_BOX_ALLOC | RT_BOX_FREE,
    },
];

/// The region runtime's message count and helper names.
const REGION_MESSAGES: usize = 6;
const REGION_HELPERS: [&str; 14] = [
    "fault",
    "reclaim",
    "resolve",
    "find_mark",
    "open",
    "close",
    "alloc",
    "load",
    "store",
    "release",
    "checkpoint",
    "rewind",
    "commit",
    "used",
];
/// The TiledSeq runtime's message count and helper names.
const TILED_MESSAGES: usize = 3;
const TILED_HELPERS: [&str; 12] = [
    "fault",
    "charge_region",
    "ensure_tiles",
    "new",
    "len",
    "tile_count",
    "push_begin",
    "hot_load",
    "hot_store",
    "cold_load",
    "cold_store",
    "tile_col_ptr",
];

/// The runtime symbols of each family.
fn family_symbols(families: u32) -> Vec<String> {
    let mut out = vec![];
    if families & (RT_REGIONS | RT_TILED) != 0 {
        out.extend((0..REGION_MESSAGES).map(|i| format!("vesper_region_message{i}")));
        out.extend(REGION_HELPERS.map(|name| format!("vesper_region_{name}")));
    }
    if families & RT_TILED != 0 {
        out.extend((0..TILED_MESSAGES).map(|i| format!("vesper_tiled_msg_{i}")));
        out.extend(TILED_HELPERS.map(|name| format!("vesper_tiled_{name}")));
    }
    // `vesper_box_live` is not compared: the Rust object no longer defines
    // it (the old differential panicked on it at main c35ca5e), so no
    // answer is pinned.
    if families & RT_BOX_ALLOC != 0 {
        out.push("vesper_box_alloc".into());
    }
    if families & RT_BOX_FREE != 0 {
        out.push("vesper_box_free".into());
    }
    out
}

/// Cranelift flags of the compiler's object ISA (`isa_with_flags`).
fn flags(optimize: bool) -> &'static str {
    if optimize {
        "enable_llvm_abi_extensions=true;is_pic=true;opt_level=speed"
    } else {
        "enable_llvm_abi_extensions=true;is_pic=true"
    }
}

/// One generated entry per (program, target, optimize).
fn configurations() -> Vec<(usize, &'static str, bool)> {
    let mut out = vec![];
    for p in 0..PROGRAMS.len() {
        for t in TARGETS {
            for o in [false, true] {
                out.push((p, t, o));
            }
        }
    }
    out
}

fn entry_name(i: usize) -> String {
    format!("numeric_runtime_{i}")
}

/// The runtime package's files after `@vesper/cranelift`, one entry per
/// configuration, and a `main` that runs them all: it answers
/// `last_id * ANSWER_BASE + published`, where `last_id` is the id of the last
/// object published and `published` how many entries returned one.
const ANSWER_BASE: u64 = 16;

fn fixture_source() -> String {
    let src = repo().join("packages/vesper-codegen-numeric/src");
    let mut source = String::new();
    for f in FILES {
        source.push('\n');
        source.push_str(&without_uses(
            &std::fs::read_to_string(src.join(f)).unwrap(),
        ));
    }
    let configs = configurations();
    for (i, (p, t, o)) in configs.iter().enumerate() {
        source.push_str(&format!(
            "\npub fn {}() -> u64 eff [Ffi[Cranelift]] {{\n    runtime_object(in \"{t}\".as_bytes(), in \"{}\".as_bytes(), {})\n}}\n",
            entry_name(i),
            flags(*o),
            PROGRAMS[*p].families
        ));
    }
    source.push_str("\npub fn main() -> u64 eff [Ffi[Cranelift]] {\n    let mut published: u64 = 0;\n    let mut last: u64 = 0;\n");
    for i in 0..configs.len() {
        source.push_str(&format!(
            "    let id{i}: u64 = {}();\n    if id{i} != 0 {{\n        published = published + 1;\n        last = id{i};\n    }}\n",
            entry_name(i)
        ));
    }
    source.push_str(&format!("    last * {ANSWER_BASE} + published\n}}\n"));
    source
}

/// A symbol's bytes and relocations (offset in the symbol, target symbol
/// name, flags and addend), as the pins print them.
#[derive(Debug, PartialEq)]
struct Symbol {
    len: usize,
    hash: u64,
    relocations: String,
}

fn symbols(bytes: &[u8]) -> BTreeMap<String, Symbol> {
    let file = object::File::parse(bytes).expect("an ELF object");
    let mut out = BTreeMap::new();
    for s in file.symbols() {
        let Ok(name) = s.name() else { continue };
        let Some(index) = s.section_index() else {
            continue;
        };
        let section = file.section_by_index(index).unwrap();
        let data = section.data().unwrap();
        let (start, size) = (s.address(), s.size());
        let bytes = if data.is_empty() {
            vec![0; size as usize] // .bss
        } else {
            data[start as usize..(start + size) as usize].to_vec()
        };
        let mut relocations: Vec<(u64, String, String, i64)> = vec![];
        for (offset, r) in section.relocations() {
            if offset < start || offset >= start + size {
                continue;
            }
            let target = match r.target() {
                RelocationTarget::Symbol(i) => file
                    .symbol_by_index(i)
                    .and_then(|t| t.name().map(str::to_string))
                    .unwrap_or_default(),
                other => format!("{other:?}"),
            };
            relocations.push((
                offset - start,
                target,
                format!("{:?}", r.flags()),
                r.addend(),
            ));
        }
        out.insert(
            name.to_string(),
            Symbol {
                len: bytes.len(),
                hash: fnv1a(&bytes),
                relocations: format!("{relocations:?}"),
            },
        );
    }
    out
}

/// The pinned Rust symbols of one configuration.
fn pinned(program: &str, target: &str, optimize: bool) -> BTreeMap<String, Symbol> {
    let mut out = BTreeMap::new();
    for line in SYMBOL_PINS.lines() {
        let f: Vec<&str> = line.splitn(PIN_FIELDS, PIN_SEPARATOR).collect();
        assert_eq!(f.len(), PIN_FIELDS, "bad pin line {line:?}");
        if f[0] != program || f[1] != target || f[2] != optimize.to_string() {
            continue;
        }
        out.insert(
            f[3].to_string(),
            Symbol {
                len: f[4].parse().unwrap(),
                hash: u64::from_str_radix(f[5], 16).unwrap(),
                relocations: f[6].to_string(),
            },
        );
    }
    out
}

#[test]
fn runtime_symbols_match_the_rust_lowering() {
    let Some(stage2) = stage2::stage2() else {
        return;
    };
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let component = stage2
        .build(&fixture_source())
        .unwrap_or_else(|e| panic!("Stage 2 refused the runtime package:\n{e}"));
    let answer = stage2
        .run(&component)
        .unwrap_or_else(|e| panic!("running the runtime entries: {e}"));
    let configs = configurations();
    assert_eq!(
        answer % ANSWER_BASE,
        configs.len() as u64,
        "an entry failed to emit its runtime"
    );
    let last = answer / ANSWER_BASE;
    let first = last + 1 - configs.len() as u64;
    let (mut compared, mut bad) = (0, 0);
    for (i, (p, t, o)) in configs.into_iter().enumerate() {
        let program = &PROGRAMS[p];
        let object = stage2.published(first + i as u64).expect("published");
        let vesper = symbols(&object);
        let rust = pinned(program.name, t, o);
        for name in family_symbols(program.families) {
            let r = rust
                .get(&name)
                .unwrap_or_else(|| panic!("{}: no pin for {name}", program.name));
            compared += 1;
            match vesper.get(&name) {
                Some(v) if v == r => {}
                Some(v) => {
                    bad += 1;
                    eprintln!(
                        "{} {t} optimize={o}: {name} differs: {v:?} vs pinned {r:?}",
                        program.name
                    );
                }
                None => {
                    bad += 1;
                    eprintln!(
                        "{} {t} optimize={o}: the Vesper object lacks {name}",
                        program.name
                    );
                }
            }
        }
    }
    eprintln!("runtime symbols: {bad} of {compared} differ");
    assert_eq!(bad, 0);
}

// ------------------------------------------------------------ lane shapes

/// Every intrinsic path of `Intrinsic::lookup` and some that are not.
const PATHS: &str = "Vec::splat Vec::from Vec::add Vec::sub Vec::mul Vec::div Vec::min Vec::max \
Vec::and Vec::or Vec::xor Vec::saturating_add Vec::saturating_sub Vec::not Vec::sqrt Vec::abs \
Vec::neg Vec::mul_add Vec::to_bits Vec::from_bits Vec::widen_f64 Vec::nearest_f32 Vec::load \
Vec::store Vec::store_masked Vec::shl Vec::shr Vec::eq Vec::ne Vec::lt Vec::le Vec::gt Vec::ge \
Vec::select Vec::reduce_add Vec::reduce_xor Vec::reduce_or Vec::reduce_and Vec::reduce_min \
Vec::reduce_max Vec::extract Vec::replace Vec::shuffle Vec::load_masked Mask::and Mask::or \
Mask::xor Mask::not Mask::count Mask::bitmask Mask::any Mask::all Mask::in_bounds Mask::active \
Isa::supported Vec::bogus Vec::add::x Vec:: Mask::splat Mask::load Isa::other Isa:: Foo::add \
Seq::add vec::add Vec add ::add Vec:add";

/// `shapes.ves` alone plus a `main` that hashes `vector_decisions`'s text
/// (FNV-1a over the packed bytes: word 0 is the byte count, the text follows
/// in little-endian words).
fn decisions_source() -> String {
    let path = repo().join("packages/vesper-codegen-numeric/src/shapes.ves");
    let shapes = std::fs::read_to_string(path).unwrap();
    let input = PATHS.replace(' ', "\\n");
    format!(
        "{shapes}\n\
pub fn main() -> u64 {{\n\
    let text = vector_decisions(in \"{input}\");\n\
    let words = text.as_slice();\n\
    let total = match words.try_get(0) {{\n\
        Some(v) => v,\n\
        None => 0,\n\
    }};\n\
    let mut h: u64 = {FNV_OFFSET};\n\
    for k in 0..total {{\n\
        let w = match words.try_get(wrapping_add(1, k / 8)) {{\n\
            Some(v) => v,\n\
            None => 0,\n\
        }};\n\
        let b = (w >> ((k % 8) * 8)) & 255;\n\
        h = wrapping_mul(h ^ b, {FNV_PRIME});\n\
    }}\n\
    h\n\
}}\n"
    )
}

#[test]
fn lane_shape_decisions_match_the_rust_lowering() {
    let Some(stage2) = stage2::stage2() else {
        return;
    };
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let component = stage2
        .build(&decisions_source())
        .unwrap_or_else(|e| panic!("Stage 2 refused shapes.ves:\n{e}"));
    let got = stage2
        .run(&component)
        .unwrap_or_else(|e| panic!("running vector_decisions: {e}"));
    assert_eq!(
        got,
        fnv1a(DECISIONS.as_bytes()),
        "the decisions text differs from the pinned Rust tables ({} lines)",
        DECISIONS.lines().count()
    );
}
