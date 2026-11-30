//! Generates the data tables of `@vesper-std/unicode`
//! (`packages/vesper-std/unicode/src/data_norm.ves` and `data_case.ves`) from
//! the Unicode Character Database.
//!
//! ```text
//! cargo run -p vesper-oracles --bin unicode_tables -- <ucd-dir> <out-dir>
//! ```
//!
//! `<ucd-dir>` holds the files of `https://www.unicode.org/Public/18.0.0/ucd/`
//! that it reads: `UnicodeData.txt`, `DerivedNormalizationProps.txt`,
//! `SpecialCasing.txt` and `DerivedCoreProperties.txt`; `<out-dir>` is `packages/vesper-std/unicode/src`.
//! The version is pinned: every input must carry `-18.0.0` in its first line,
//! the version of Rust 1.100's `std` and of `unicode-normalization 0.1.26`,
//! which the differential test (`tests/unicode_differential.rs`) compares the
//! tables against. A new Rust toolchain moves both the pin and the tables.
//!
//! Packed words (all `u64`, sorted by their high bits so the Vesper side can
//! binary search them):
//! - `CCC_RANGES`: `start << 29 | end << 8 | ccc`.
//! - `DECOMP_KEYS`: `cp << 32 | pool_offset << 8 | length`, into
//!   `DECOMP_POOL`; the full canonical decomposition, Hangul excluded.
//! - `COMPOSE_PAIRS`: `first << 42 | second << 21 | composite`.
//! - `NFC_QC_RANGES` / `NFD_QC_RANGES`: `start << 24 | end << 2 | value`
//!   (`QC_NO` or `QC_MAYBE`); a code point in no range is `Yes`.
//! - `LOWER_KEYS` / `UPPER_KEYS`: `first << 24 | (last - first) << 1 | (step - 1)`
//!   with the parallel `*_DELTAS`: every `step`-th code point of the run maps
//!   to `c + delta` (wrapping).
//! - `SPECIAL_*_KEYS` / `SPECIAL_*_VALUES`: the multi-char mappings of
//!   SpecialCasing, `c0 | c1 << 21 | c2 << 42` (`c2 == 0`: two chars).
//! - `CASE_CLASS_RANGES`: `start << 24 | end << 2 | class`.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;

/// The pinned Unicode version, as it appears in each input's first line.
const UCD_VERSION: &str = "18.0.0";

const SCALAR_MAX: u32 = 0x10_FFFF;
/// The width of an emitted array line, as `vesper fmt` wraps it.
const LINE_WIDTH: usize = 100;
const INDENT: &str = "    ";

const CCC_SHIFT_START: u32 = 29;
const CCC_SHIFT_END: u32 = 8;
const DECOMP_SHIFT_CP: u32 = 32;
const DECOMP_SHIFT_OFFSET: u32 = 8;
const COMPOSE_SHIFT_FIRST: u32 = 42;
const COMPOSE_SHIFT_SECOND: u32 = 21;
const RANGE_SHIFT_START: u32 = 24;
const RANGE_SHIFT_END: u32 = 2;
const RUN_SHIFT_FIRST: u32 = 24;
const RUN_SHIFT_SPAN: u32 = 1;
const SCALAR_BITS: u32 = 21;
const SCALAR_MASK: u64 = (1 << SCALAR_BITS) - 1;
const CCC_MASK: u64 = 0xFF;
const DECOMP_OFFSET_MASK: u64 = (1 << (DECOMP_SHIFT_CP - DECOMP_SHIFT_OFFSET)) - 1;
const DECOMP_LEN_MASK: u64 = 0xFF;
const RANGE_VALUE_MASK: u64 = (1 << RANGE_SHIFT_END) - 1;
const RUN_SPAN_MASK: u64 = (1 << (RUN_SHIFT_FIRST - RUN_SHIFT_SPAN)) - 1;
const RUN_STEP_MASK: u64 = 1;
const QC_NO: u64 = 0;
const QC_MAYBE: u64 = 1;
const CLASS_IGNORABLE: u64 = 1;
const CLASS_CASED: u64 = 2;
/// The longest run step: the alternating upper/lower pairs of Latin Extended.
const MAX_STEP: u32 = 2;
/// The most chars of one special mapping, which three 21-bit fields hold.
const MAX_SPECIAL_CHARS: usize = 3;

/// The `;`-separated columns of a UnicodeData.txt record.
const DATA_CODE_POINT: usize = 0;
const DATA_CCC: usize = 3;
const DATA_DECOMPOSITION: usize = 5;
const DATA_SIMPLE_UPPER: usize = 12;
const DATA_SIMPLE_LOWER: usize = 13;
const DATA_COLUMNS: usize = 14;
/// The columns of the property files (`range ; property ; value`).
const PROP_RANGE: usize = 0;
const PROP_NAME: usize = 1;
const PROP_VALUE: usize = 2;
/// The columns of a SpecialCasing.txt record
/// (`code ; lower ; title ; upper ; condition`).
const SPECIAL_CODE_POINT: usize = 0;
const SPECIAL_LOWER: usize = 1;
const SPECIAL_UPPER: usize = 3;
const SPECIAL_CONDITION: usize = 4;

type Mapping = Vec<u32>;

struct Ucd {
    ccc: BTreeMap<u32, u8>,
    /// Canonical decomposition mappings of UnicodeData, one level.
    canonical: BTreeMap<u32, Mapping>,
    simple_upper: BTreeMap<u32, u32>,
    simple_lower: BTreeMap<u32, u32>,
    special_lower: BTreeMap<u32, Mapping>,
    special_upper: BTreeMap<u32, Mapping>,
    composition_excluded: BTreeSet<u32>,
    nfc_qc: BTreeMap<u32, u64>,
    nfd_qc_no: BTreeSet<u32>,
    cased: BTreeSet<u32>,
    case_ignorable: BTreeSet<u32>,
}

fn read(dir: &Path, name: &str) -> String {
    let text = std::fs::read_to_string(dir.join(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
    let first = text.lines().next().unwrap_or("");
    assert!(
        first.contains(&format!("-{UCD_VERSION}")),
        "{name} is not Unicode {UCD_VERSION}: {first:?}"
    );
    text
}

fn hex(s: &str) -> u32 {
    u32::from_str_radix(s.trim(), 16).unwrap_or_else(|e| panic!("bad code point {s:?}: {e}"))
}

fn hex_list(s: &str) -> Mapping {
    s.split_whitespace().map(hex).collect()
}

/// `XXXX` or `XXXX..YYYY`.
fn code_range(s: &str) -> std::ops::RangeInclusive<u32> {
    match s.trim().split_once("..") {
        Some((a, b)) => hex(a)..=hex(b),
        None => hex(s)..=hex(s),
    }
}

/// The fields of a property-file line, comment stripped; `None` for blanks.
fn fields(line: &str) -> Option<Vec<&str>> {
    let body = line.split('#').next().unwrap_or("").trim();
    (!body.is_empty()).then(|| body.split(';').map(str::trim).collect())
}

fn parse(dir: &Path) -> Ucd {
    let mut u = Ucd {
        ccc: BTreeMap::new(),
        canonical: BTreeMap::new(),
        simple_upper: BTreeMap::new(),
        simple_lower: BTreeMap::new(),
        special_lower: BTreeMap::new(),
        special_upper: BTreeMap::new(),
        composition_excluded: BTreeSet::new(),
        nfc_qc: BTreeMap::new(),
        nfd_qc_no: BTreeSet::new(),
        cased: BTreeSet::new(),
        case_ignorable: BTreeSet::new(),
    };
    // UnicodeData.txt carries no version line; its sibling files pin it.
    let data = std::fs::read_to_string(dir.join("UnicodeData.txt")).expect("UnicodeData.txt");
    for line in data.lines() {
        let f: Vec<&str> = line.split(';').collect();
        if f.len() < DATA_COLUMNS {
            continue;
        }
        let cp = hex(f[DATA_CODE_POINT]);
        let ccc: u8 = f[DATA_CCC].parse().expect("ccc");
        if ccc != 0 {
            u.ccc.insert(cp, ccc);
        }
        // A `<tag>` prefix marks a compatibility mapping.
        if !f[DATA_DECOMPOSITION].is_empty() && !f[DATA_DECOMPOSITION].starts_with('<') {
            u.canonical.insert(cp, hex_list(f[DATA_DECOMPOSITION]));
        }
        if !f[DATA_SIMPLE_UPPER].is_empty() {
            u.simple_upper.insert(cp, hex(f[DATA_SIMPLE_UPPER]));
        }
        if !f[DATA_SIMPLE_LOWER].is_empty() {
            u.simple_lower.insert(cp, hex(f[DATA_SIMPLE_LOWER]));
        }
    }
    for line in read(dir, "DerivedNormalizationProps.txt").lines() {
        let Some(f) = fields(line) else { continue };
        let range = code_range(f[PROP_RANGE]);
        match (f[PROP_NAME], f.get(PROP_VALUE).copied()) {
            ("Full_Composition_Exclusion", None) => u.composition_excluded.extend(range),
            ("NFC_QC", Some("N")) => range.for_each(|c| {
                u.nfc_qc.insert(c, QC_NO);
            }),
            ("NFC_QC", Some("M")) => range.for_each(|c| {
                u.nfc_qc.insert(c, QC_MAYBE);
            }),
            ("NFD_QC", Some("N")) => u.nfd_qc_no.extend(range),
            _ => {}
        }
    }
    for line in read(dir, "SpecialCasing.txt").lines() {
        let Some(f) = fields(line) else { continue };
        // Conditional entries (language or context) have a fifth field.
        if f.len() > SPECIAL_CONDITION && !f[SPECIAL_CONDITION].is_empty() {
            continue;
        }
        let cp = hex(f[SPECIAL_CODE_POINT]);
        u.special_lower.insert(cp, hex_list(f[SPECIAL_LOWER]));
        u.special_upper.insert(cp, hex_list(f[SPECIAL_UPPER]));
    }
    for line in read(dir, "DerivedCoreProperties.txt").lines() {
        let Some(f) = fields(line) else { continue };
        match f[PROP_NAME] {
            "Cased" => u.cased.extend(code_range(f[PROP_RANGE])),
            "Case_Ignorable" => u.case_ignorable.extend(code_range(f[PROP_RANGE])),
            _ => {}
        }
    }
    u
}

/// The full canonical decomposition of `cp`, or `None` when it has none.
fn full_decomposition(u: &Ucd, cp: u32) -> Option<Mapping> {
    let one = u.canonical.get(&cp)?;
    let mut out = Vec::new();
    for &c in one {
        match full_decomposition(u, c) {
            Some(d) => out.extend(d),
            None => out.push(c),
        }
    }
    Some(out)
}

fn emit_consts(out: &mut String, consts: &[(&str, u64)]) {
    for (name, value) in consts {
        let _ = writeln!(out, "pub const {name}: u64 = {value};");
    }
    let _ = writeln!(out);
}

/// Emits the table `name`, its accessor `<name>_at` and, for a table sorted by
/// `word >> floor_shift`, the search `<name>_floor`.
fn emit_array(out: &mut String, name: &str, doc: &str, words: &[u64], floor_shift: Option<u32>) {
    for line in doc.lines() {
        let _ = writeln!(out, "// {line}");
    }
    let joined: Vec<String> = words.iter().map(u64::to_string).collect();
    let one_line = format!(
        "const {name}: [u64; {}] = [{}];",
        words.len(),
        joined.join(", ")
    );
    if one_line.len() <= LINE_WIDTH {
        let _ = writeln!(out, "{one_line}\n");
        return emit_accessors(out, name, words.len(), floor_shift);
    }
    let _ = writeln!(out, "const {name}: [u64; {}] = [", words.len());
    let mut line = String::from(INDENT);
    for (i, w) in words.iter().enumerate() {
        let item = format!("{w}{}", if i + 1 == words.len() { "" } else { "," });
        let needed = if line.len() == INDENT.len() { 0 } else { 1 } + item.len();
        if line.len() + needed > LINE_WIDTH {
            let _ = writeln!(out, "{}", line.trim_end());
            line = String::from(INDENT);
        }
        if line.len() > INDENT.len() {
            line.push(' ');
        }
        line.push_str(&item);
    }
    let _ = writeln!(out, "{}", line.trim_end());
    let _ = writeln!(out, "];\n");
    emit_accessors(out, name, words.len(), floor_shift);
}

fn emit_accessors(out: &mut String, name: &str, n: usize, floor_shift: Option<u32>) {
    let lower = name.to_lowercase();
    let _ = writeln!(
        out,
        "// Entry `i` of `{name}`, or 0 past the end.\n\
         pub fn {lower}_at(i: u64) -> u64 {{\n\
         {INDENT}if i < {n} {{ {name}[i] }} else {{ 0 }}\n\
         }}\n"
    );
    if let Some(shift) = floor_shift {
        let _ = writeln!(
            out,
            "// The index of the last entry of `{name}` whose key (`word >> {shift}`) is at\n\
             // most `key`, or {n} when there is none.\n\
             pub fn {lower}_floor(key: u64) -> u64 {{\n\
             {INDENT}let mut lo: u64 = 0;\n\
             {INDENT}let mut hi: u64 = {n};\n\
             {INDENT}while lo < hi {{\n\
             {INDENT}{INDENT}let mid = wrapping_add(lo, wrapping_sub(hi, lo) >> 1);\n\
             {INDENT}{INDENT}let word = {lower}_at(mid);\n\
             {INDENT}{INDENT}if (word >> {shift}) <= key {{\n\
             {INDENT}{INDENT}{INDENT}lo = wrapping_add(mid, 1);\n\
             {INDENT}{INDENT}}} else {{\n\
             {INDENT}{INDENT}{INDENT}hi = mid;\n\
             {INDENT}{INDENT}}}\n\
             {INDENT}}}\n\
             {INDENT}if lo == 0 {{ {n} }} else {{ wrapping_sub(lo, 1) }}\n\
             }}\n"
        );
    }
}

/// Maximal ranges of equal-valued consecutive code points.
fn value_ranges(values: impl Iterator<Item = (u32, u64)>) -> Vec<(u32, u32, u64)> {
    let mut out: Vec<(u32, u32, u64)> = Vec::new();
    for (cp, v) in values {
        match out.last_mut() {
            Some((_, end, last)) if *last == v && *end + 1 == cp => *end = cp,
            _ => out.push((cp, cp, v)),
        }
    }
    out
}

/// `(first, last, delta, step)` runs of the code points that map to one
/// char; the delta is `target - c` wrapped to 64 bits.
fn runs(map: &BTreeMap<u32, u32>) -> Vec<(u32, u32, u64, u32)> {
    let mut out: Vec<(u32, u32, u64, u32)> = Vec::new();
    for (&cp, &to) in map {
        let d = u64::from(to).wrapping_sub(u64::from(cp));
        if let Some(last) = out.last_mut() {
            let (first, end, ld, step) = *last;
            if ld == d {
                let single = first == end;
                let gap = cp - end;
                if (single && gap <= MAX_STEP) || (!single && gap == step) {
                    *last = (first, cp, d, if single { gap } else { step });
                    continue;
                }
            }
        }
        out.push((cp, cp, d, 1));
    }
    out
}

fn pack_runs(out: &mut String, prefix: &str, what: &str, map: &BTreeMap<u32, u32>) {
    let rs = runs(map);
    let keys: Vec<u64> = rs
        .iter()
        .map(|&(f, l, _, s)| {
            u64::from(f) << RUN_SHIFT_FIRST | u64::from(l - f) << RUN_SHIFT_SPAN | u64::from(s - 1)
        })
        .collect();
    let deltas: Vec<u64> = rs.iter().map(|r| r.2).collect();
    emit_array(
        out,
        &format!("{prefix}_KEYS"),
        &format!("{what}: `first << 24 | (last - first) << 1 | (step - 1)` per run."),
        &keys,
        Some(RUN_SHIFT_FIRST),
    );
    emit_array(
        out,
        &format!("{prefix}_DELTAS"),
        &format!("{what}: the wrapped delta of each run of `{prefix}_KEYS`."),
        &deltas,
        None,
    );
}

fn pack_special(out: &mut String, prefix: &str, what: &str, map: &BTreeMap<u32, Mapping>) {
    let multi: Vec<(&u32, &Mapping)> = map.iter().filter(|(_, m)| m.len() > 1).collect();
    let keys: Vec<u64> = multi.iter().map(|(k, _)| u64::from(**k)).collect();
    let values: Vec<u64> = multi
        .iter()
        .map(|(_, m)| {
            assert!(m.len() <= MAX_SPECIAL_CHARS);
            m.iter().enumerate().fold(0u64, |acc, (i, &c)| {
                acc | u64::from(c) << (SCALAR_BITS * i as u32)
            })
        })
        .collect();
    emit_array(
        out,
        &format!("{prefix}_KEYS"),
        &format!("{what}: the code points."),
        &keys,
        Some(0),
    );
    emit_array(
        out,
        &format!("{prefix}_VALUES"),
        &format!("{what}: `c0 | c1 << 21 | c2 << 42` per code point of `{prefix}_KEYS`."),
        &values,
        None,
    );
}

fn norm_file(u: &Ucd) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "// @generated by crates/vesper-oracles/src/bin/unicode_tables.rs; do not edit.\n\
         // Unicode normalization data, Unicode version {UCD_VERSION}.\n"
    );
    emit_consts(
        &mut out,
        &[
            ("SCALAR_MASK", SCALAR_MASK),
            ("CCC_END_SHIFT", CCC_SHIFT_END.into()),
            ("CCC_START_SHIFT", CCC_SHIFT_START.into()),
            ("CCC_MASK", CCC_MASK),
            ("DECOMP_CP_SHIFT", DECOMP_SHIFT_CP.into()),
            ("DECOMP_OFFSET_SHIFT", DECOMP_SHIFT_OFFSET.into()),
            ("DECOMP_OFFSET_MASK", DECOMP_OFFSET_MASK),
            ("DECOMP_LEN_MASK", DECOMP_LEN_MASK),
            ("COMPOSE_FIRST_SHIFT", COMPOSE_SHIFT_FIRST.into()),
            ("COMPOSE_SECOND_SHIFT", COMPOSE_SHIFT_SECOND.into()),
            ("RANGE_START_SHIFT", RANGE_SHIFT_START.into()),
            ("RANGE_END_SHIFT", RANGE_SHIFT_END.into()),
            ("RANGE_VALUE_MASK", RANGE_VALUE_MASK),
            ("QC_NO", QC_NO),
            ("QC_MAYBE", QC_MAYBE),
        ],
    );

    let ccc = value_ranges(u.ccc.iter().map(|(&c, &v)| (c, u64::from(v))));
    let ccc: Vec<u64> = ccc
        .iter()
        .map(|&(s, e, v)| u64::from(s) << CCC_SHIFT_START | u64::from(e) << CCC_SHIFT_END | v)
        .collect();
    emit_array(
        &mut out,
        "CCC_RANGES",
        "Canonical combining classes: `start << 29 | end << 8 | ccc` per range with ccc != 0.",
        &ccc,
        Some(CCC_SHIFT_START),
    );

    let mut keys = Vec::new();
    let mut pool: Vec<u64> = Vec::new();
    for &cp in u.canonical.keys() {
        let d = full_decomposition(u, cp).expect("mapped");
        keys.push(
            u64::from(cp) << DECOMP_SHIFT_CP
                | (pool.len() as u64) << DECOMP_SHIFT_OFFSET
                | d.len() as u64,
        );
        pool.extend(d.iter().map(|&c| u64::from(c)));
    }
    emit_array(
        &mut out,
        "DECOMP_KEYS",
        "Full canonical decompositions: `cp << 32 | offset << 8 | length` into `DECOMP_POOL`.",
        &keys,
        Some(DECOMP_SHIFT_CP),
    );
    emit_array(
        &mut out,
        "DECOMP_POOL",
        "The chars of every `DECOMP_KEYS` entry.",
        &pool,
        None,
    );

    let mut pairs = Vec::new();
    for (&cp, d) in &u.canonical {
        if d.len() == 2 && !u.composition_excluded.contains(&cp) {
            pairs.push(
                u64::from(d[0]) << COMPOSE_SHIFT_FIRST
                    | u64::from(d[1]) << COMPOSE_SHIFT_SECOND
                    | u64::from(cp),
            );
        }
    }
    pairs.sort_unstable();
    emit_array(
        &mut out,
        "COMPOSE_PAIRS",
        "Primary composites: `first << 42 | second << 21 | composite`, sorted.",
        &pairs,
        Some(COMPOSE_SHIFT_SECOND),
    );

    let qc = |ranges: Vec<(u32, u32, u64)>| -> Vec<u64> {
        ranges
            .iter()
            .map(|&(s, e, v)| {
                u64::from(s) << RANGE_SHIFT_START | u64::from(e) << RANGE_SHIFT_END | v
            })
            .collect()
    };
    emit_array(
        &mut out,
        "NFC_QC_RANGES",
        "NFC_Quick_Check: `start << 24 | end << 2 | value` (0 No, 1 Maybe); others are Yes.",
        &qc(value_ranges(u.nfc_qc.iter().map(|(&c, &v)| (c, v)))),
        Some(RANGE_SHIFT_START),
    );
    emit_array(
        &mut out,
        "NFD_QC_RANGES",
        "NFD_Quick_Check No: `start << 24 | end << 2`; others are Yes.",
        &qc(value_ranges(u.nfd_qc_no.iter().map(|&c| (c, QC_NO)))),
        Some(RANGE_SHIFT_START),
    );
    out.truncate(out.trim_end().len() + 1);
    out
}

fn case_file(u: &Ucd) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "// @generated by crates/vesper-oracles/src/bin/unicode_tables.rs; do not edit.\n\
         // Case mapping data, Unicode version {UCD_VERSION}.\n"
    );
    emit_consts(
        &mut out,
        &[
            ("SCALAR_BITS", SCALAR_BITS.into()),
            ("SCALAR_MASK", SCALAR_MASK),
            ("RUN_FIRST_SHIFT", RUN_SHIFT_FIRST.into()),
            ("RUN_SPAN_SHIFT", RUN_SHIFT_SPAN.into()),
            ("RUN_SPAN_MASK", RUN_SPAN_MASK),
            ("RUN_STEP_MASK", RUN_STEP_MASK),
            ("RANGE_START_SHIFT", RANGE_SHIFT_START.into()),
            ("RANGE_END_SHIFT", RANGE_SHIFT_END.into()),
            ("RANGE_VALUE_MASK", RANGE_VALUE_MASK),
            ("CLASS_IGNORABLE", CLASS_IGNORABLE),
            ("CLASS_CASED", CLASS_CASED),
        ],
    );
    // The unconditional SpecialCasing mapping replaces the simple one.
    let effective = |simple: &BTreeMap<u32, u32>, special: &BTreeMap<u32, Mapping>| {
        let mut single: BTreeMap<u32, u32> = simple.clone();
        for (&cp, m) in special {
            if m.len() == 1 {
                single.insert(cp, m[0]);
            } else {
                single.remove(&cp);
            }
        }
        single.retain(|&c, &mut t| c != t);
        single
    };
    pack_runs(
        &mut out,
        "LOWER",
        "Lowercase mapping",
        &effective(&u.simple_lower, &u.special_lower),
    );
    pack_runs(
        &mut out,
        "UPPER",
        "Uppercase mapping",
        &effective(&u.simple_upper, &u.special_upper),
    );
    pack_special(
        &mut out,
        "SPECIAL_LOWER",
        "Multi-char lowercase mappings",
        &u.special_lower,
    );
    pack_special(
        &mut out,
        "SPECIAL_UPPER",
        "Multi-char uppercase mappings",
        &u.special_upper,
    );

    // Case_Ignorable wins over Cased, as the final-sigma rule skips it.
    let class = |c: u32| {
        if u.case_ignorable.contains(&c) {
            Some(CLASS_IGNORABLE)
        } else if u.cased.contains(&c) {
            Some(CLASS_CASED)
        } else {
            None
        }
    };
    let classes = value_ranges((0..=SCALAR_MAX).filter_map(|c| class(c).map(|v| (c, v))));
    let words: Vec<u64> = classes
        .iter()
        .map(|&(s, e, v)| u64::from(s) << RANGE_SHIFT_START | u64::from(e) << RANGE_SHIFT_END | v)
        .collect();
    emit_array(
        &mut out,
        "CASE_CLASS_RANGES",
        "Final-sigma classes: `start << 24 | end << 2 | class` (1 Case_Ignorable, 2 Cased).",
        &words,
        Some(RANGE_SHIFT_START),
    );
    out.truncate(out.trim_end().len() + 1);
    out
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [ucd, out] = args.as_slice() else {
        eprintln!("usage: unicode_tables <ucd-dir> <out-dir>");
        std::process::exit(2);
    };
    let u = parse(Path::new(ucd));
    let out = Path::new(out);
    std::fs::write(out.join("data_norm.ves"), norm_file(&u)).expect("data_norm.ves");
    std::fs::write(out.join("data_case.ves"), case_file(&u)).expect("data_case.ves");
}
