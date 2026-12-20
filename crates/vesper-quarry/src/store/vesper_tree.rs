//! The Vesper B+Tree (`@vesper/quarry-tree`) against `btree.rs`.
//!
//! A generated script of tree operations (the language of
//! `packages/vesper-quarry-tree-probe`) runs on the Rust tree over an
//! in-memory pager while the transcript is written, then the Vesper probe
//! runs the same script. The transcripts (the result of each operation, the
//! versions a visit reaches, and a digest of every page at the end) must be
//! equal, so the two trees agree on every split, merge and rebalance down to
//! the bytes of each page.
//!
//! The compiler is `VESPER_COMPILER`, else `vesper` on `PATH`. Without one
//! the test says so and passes, unless it runs under Bazel (`TEST_SRCDIR` is
//! set).
use super::btree::{self, Pager, TreeCfg};
use super::error::{StoreError, StoreErrorKind, StoreResult};
use super::index;
use super::pages::{new_page, Entry, Key, Page};
use crate::{ScalarType, Value};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

const COMPILER_ENV: &str = "VESPER_COMPILER";
const PROBE: &str = "packages/vesper-quarry-tree-probe";
const SCRIPTS: u64 = 120;
const OPS: u64 = 160;
const SEED_STRIDE: u64 = 7919;
const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;
const MAX_ROWID: u64 = 90;
const MAX_TS: u64 = 3;
const FANOUTS: [usize; 6] = [2, 3, 4, 7, 40, 817];
const LEAF_MAXES: [usize; 7] = [1, 2, 3, 5, 8, 40, 1000];
const FIRST_IDS: [u64; 3] = [0, 1, 2];
const TYPE_TAGS: u64 = 6;
/// The type tags of the probe script language.
const TAG_U64: u64 = 1;
const TAG_I64: u64 = 2;
const TAG_F64: u64 = 3;
const TAG_BOOL: u64 = 4;
const TAG_TEXT: u64 = 5;
const WORD_BITS: u64 = u64::BITS as u64;
const F64_EXPONENT_SHIFT: u64 = 52;
const F64_EXPONENT_MASK: u64 = 0x7ff;
const F64_MAX_FINITE_EXPONENT: u64 = 0x7fe;
const PRINTABLE_LO: u64 = 32;
const PRINTABLE_HI: u64 = 126;
const INDEX_SMALL_VALUE: u64 = 6;
const INDEX_MAX_SHIFT: u64 = WORD_BITS - 4;
const INDEX_FLOAT_SIGNS: u64 = 4;
const INDEX_FLOAT_FRACTION: u64 = 3;
const INDEX_FLOAT_SIGN_SHIFT: u64 = WORD_BITS - 2;
const MAX_COLUMNS: u64 = 4;
const SMALL_BYTES: u64 = 12;
const LARGE_BYTES: u64 = 1500;
const HUGE_BYTES: u64 = 11000;
const VISIT_LIMITS: u64 = 12;
const ALLOC_CHOICES: u64 = 100;
const INSERT_CUTOFF: u64 = 55;
const REMOVE_CUTOFF: u64 = 80;
const VISIT_CUTOFF: u64 = 88;
const CHECK_CUTOFF: u64 = 96;
const ROW_PREFIX_CUTOFF: u64 = 98;
const INDEX_SCRIPTS: u64 = 60;
const INDEX_OPS: u64 = 120;
const INDEX_ROWS: u64 = 12;
const INDEX_ITEMS: u64 = 3;
const INDEX_ALPHABET: u64 = 2;
const INDEX_TEXT_BYTES: u64 = 12;
const FAULT_ONE_IN: u64 = 25;

/// SplitMix64.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    /// Uniform in `lo..=hi`.
    fn range(&mut self, lo: u64, hi: u64) -> u64 {
        lo + self.next() % (hi - lo + 1)
    }
}

fn compiler() -> Result<PathBuf, String> {
    if let Some(path) = std::env::var_os(COMPILER_ENV).filter(|path| !path.is_empty()) {
        return Ok(PathBuf::from(path));
    }
    let name = format!("vesper{}", std::env::consts::EXE_SUFFIX);
    std::env::var_os("PATH")
        .and_then(|path| {
            std::env::split_paths(&path)
                .map(|dir| dir.join(&name))
                .find(|candidate| candidate.is_file())
        })
        .ok_or_else(|| format!("no `vesper` on PATH and {COMPILER_ENV} is unset"))
}

fn package() -> PathBuf {
    for base in [
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."),
        PathBuf::from("."),
    ] {
        let dir = base.join(PROBE);
        if dir.is_dir() {
            return std::fs::canonicalize(dir).unwrap();
        }
    }
    panic!("no {PROBE} beside the test")
}

/// The probe executable, built once.
fn probe() -> Option<&'static Path> {
    static EXE: OnceLock<Option<PathBuf>> = OnceLock::new();
    EXE.get_or_init(|| {
        let compiler = match compiler() {
            Ok(c) => c,
            Err(why) => {
                assert!(
                    std::env::var_os("TEST_SRCDIR").is_none(),
                    "the Vesper tree test needs a compiler: {why}"
                );
                eprintln!("skipped: {why}");
                return None;
            }
        };
        let dir = std::env::temp_dir().join(format!("quarry-tree-probe-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join(format!("probe{}", std::env::consts::EXE_SUFFIX));
        let out = Command::new(compiler)
            .arg("build")
            .arg(package())
            .arg("-o")
            .arg(&exe)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "building the probe failed:\n{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        Some(exe)
    })
    .as_deref()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Vec<u8> {
    (0..text.len() / 2)
        .map(|i| u8::from_str_radix(&text[2 * i..2 * i + 2], 16).unwrap())
        .collect()
}

fn scalar(tag: u64) -> ScalarType {
    [
        ScalarType::U64,
        ScalarType::I64,
        ScalarType::F64,
        ScalarType::Bool,
        ScalarType::Text,
        ScalarType::Bytes,
    ][(tag - TAG_U64) as usize]
}

/// Pages in memory, ids from `first`.
struct MemPager {
    pages: Vec<Option<Box<Page>>>,
}

impl MemPager {
    fn new(first: u64) -> Self {
        Self {
            pages: (0..first).map(|_| None).collect(),
        }
    }
}

fn missing() -> StoreError {
    StoreError::new(StoreErrorKind::Corrupt, "B+Tree: missing page")
}

impl Pager for MemPager {
    fn page(&mut self, id: u64) -> StoreResult<&Page> {
        match self.pages.get(id as usize) {
            Some(Some(p)) => Ok(p),
            _ => Err(missing()),
        }
    }
    fn page_mut(&mut self, id: u64) -> StoreResult<&mut Page> {
        match self.pages.get_mut(id as usize) {
            Some(Some(p)) => Ok(p),
            _ => Err(missing()),
        }
    }
    fn alloc(&mut self) -> StoreResult<u64> {
        self.pages.push(Some(new_page()));
        Ok(self.pages.len() as u64 - 1)
    }
    fn free(&mut self, id: u64) -> StoreResult<()> {
        if let Some(slot) = self.pages.get_mut(id as usize) {
            *slot = None;
        }
        Ok(())
    }
}

fn digest(page: &Page) -> u64 {
    page.iter().fold(FNV_OFFSET, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(FNV_PRIME)
    })
}

fn value_word(v: &Value) -> String {
    match v {
        Value::Null => "-".to_string(),
        Value::U64(x) => format!("w{x}"),
        Value::I64(x) => format!("w{}", *x as u64),
        Value::F64(x) => format!("w{}", x.to_bits()),
        Value::Bool(x) => format!("w{}", u64::from(*x)),
        Value::Text(s) => format!("s{}", hex(s.as_bytes())),
        Value::Bytes(b) => format!("s{}", hex(b)),
    }
}

fn entry_line(e: &Entry) -> String {
    let mut line = format!("  e {} {} {}", e.key.rowid, e.key.inv_ts, u64::from(e.tomb));
    if !e.tomb {
        for v in &e.values {
            line.push(' ');
            line.push_str(&value_word(v));
        }
    }
    line.push('\n');
    line
}

fn failure(e: &StoreError) -> String {
    format!(" err {:?}: {}\n", e.kind, e.message)
}

/// The value a token (`-`, `w<bits>` or `s<hex>`) holds in a column of type `ty`.
fn value_of(ty: ScalarType, token: &str) -> Value {
    if token == "-" {
        return Value::Null;
    }
    if let Some(bits) = token.strip_prefix('w') {
        let bits: u64 = bits.parse().unwrap();
        return match ty {
            ScalarType::U64 => Value::U64(bits),
            ScalarType::I64 => Value::I64(bits as i64),
            ScalarType::F64 => Value::F64(f64::from_bits(bits)),
            ScalarType::Bool => Value::Bool(bits != 0),
            _ => unreachable!("fixed value for a variable column"),
        };
    }
    let bytes = unhex(&token[1..]);
    match ty {
        ScalarType::Text => Value::Text(String::from_utf8(bytes).unwrap()),
        _ => Value::Bytes(bytes),
    }
}

fn entry_of(types: &[ScalarType], words: &[&str]) -> Entry {
    let rowid: u64 = words[1].parse().unwrap();
    let inv_ts: u64 = words[2].parse().unwrap();
    let tomb = words[3] != "0";
    let values = if tomb {
        Vec::new()
    } else {
        types
            .iter()
            .enumerate()
            .map(|(c, &ty)| value_of(ty, words[4 + c]))
            .collect()
    };
    Entry {
        key: Key { rowid, inv_ts },
        tomb,
        values,
    }
}

/// The prefix set of the `PX:VALUE` words of an `apply` line.
fn prefix_set(ty: ScalarType, words: &[&str]) -> BTreeMap<u64, Value> {
    words
        .iter()
        .map(|w| {
            let (px, token) = w.split_once(':').unwrap();
            (px.parse().unwrap(), value_of(ty, token))
        })
        .collect()
}

/// The transcript of `script` on the Rust tree.
fn reference(script: &str) -> String {
    let mut text = String::new();
    let mut pager = MemPager::new(0);
    let mut cfg = TreeCfg {
        fanout: 0,
        leaf_max: 0,
    };
    let mut types: Vec<ScalarType> = Vec::new();
    let mut root = 0u64;
    for (i, line) in script.lines().enumerate() {
        let words: Vec<&str> = line.split(' ').collect();
        if words[0] == "init" {
            pager = MemPager::new(words[1].parse().unwrap());
            cfg = TreeCfg {
                fanout: words[2].parse().unwrap(),
                leaf_max: words[3].parse().unwrap(),
            };
            types = words[4..]
                .iter()
                .map(|w| scalar(w.parse().unwrap()))
                .collect();
            continue;
        }
        write!(text, "{} ", i + 1).unwrap();
        match words[0] {
            "new" => {
                text.push_str("new");
                match btree::new_leaf(&mut pager, &types, cfg) {
                    Ok(id) => {
                        root = id;
                        writeln!(text, " ok {id}").unwrap();
                    }
                    Err(e) => text.push_str(&failure(&e)),
                }
            }
            "ins" => {
                text.push_str("ins");
                match btree::insert(&mut pager, cfg, &types, root, entry_of(&types, &words)) {
                    Ok(r) => {
                        root = r;
                        writeln!(text, " ok {r}").unwrap();
                    }
                    Err(e) => text.push_str(&failure(&e)),
                }
            }
            "rem" => {
                text.push_str("rem");
                let key = Key {
                    rowid: words[1].parse().unwrap(),
                    inv_ts: words[2].parse().unwrap(),
                };
                match btree::remove(&mut pager, cfg, &types, root, key) {
                    Ok((r, existed)) => {
                        root = r;
                        writeln!(text, " ok {r} {existed}").unwrap();
                    }
                    Err(e) => text.push_str(&failure(&e)),
                }
            }
            "vis" => {
                text.push_str("vis");
                let lo = Key {
                    rowid: words[1].parse().unwrap(),
                    inv_ts: words[2].parse().unwrap(),
                };
                let hi = Key {
                    rowid: words[3].parse().unwrap(),
                    inv_ts: words[4].parse().unwrap(),
                };
                let limit: u64 = words[5].parse().unwrap();
                let mut seen = 0u64;
                let mut lines = String::new();
                let result = btree::visit(&mut pager, root, lo, hi, &mut |e| {
                    lines.push_str(&entry_line(&e));
                    seen += 1;
                    Ok(seen < limit)
                });
                match result {
                    Ok(()) => {
                        writeln!(text, " ok {seen}").unwrap();
                        text.push_str(&lines);
                    }
                    Err(e) => text.push_str(&failure(&e)),
                }
            }
            "rowpx" => {
                text.push_str("rowpx");
                let rowid: u64 = words[1].parse().unwrap();
                let column: usize = words[2].parse().unwrap();
                match index::row_prefixes(&mut pager, root, rowid, column) {
                    Ok(found) => {
                        writeln!(text, " ok {}", found.len()).unwrap();
                        for (px, v) in &found {
                            writeln!(text, "  e {px} 0 0 {}", value_word(v)).unwrap();
                        }
                    }
                    Err(e) => text.push_str(&failure(&e)),
                }
            }
            "apply" => {
                text.push_str("apply");
                let rowid: u64 = words[1].parse().unwrap();
                let sep = words.iter().position(|w| *w == "/").unwrap();
                let before = prefix_set(types[0], &words[2..sep]);
                let after = prefix_set(types[0], &words[sep + 1..]);
                match index::apply(&mut pager, cfg, types[0], root, rowid, &before, &after) {
                    Ok(r) => {
                        root = r;
                        writeln!(text, " ok {r}").unwrap();
                    }
                    Err(e) => text.push_str(&failure(&e)),
                }
            }
            "pages" => {
                text.push_str("pages");
                let mut ids = Vec::new();
                match btree::pages(&mut pager, root, &mut ids) {
                    Ok(()) => {
                        let list: Vec<String> = ids.iter().map(u64::to_string).collect();
                        writeln!(text, " ok {} {}", ids.len(), list.join(",")).unwrap();
                    }
                    Err(e) => text.push_str(&failure(&e)),
                }
            }
            "check" => {
                text.push_str("check");
                match btree::check(&mut pager, root, &types) {
                    Ok(s) => writeln!(
                        text,
                        " ok height={} leaves={} internal={} versions={}",
                        s.height, s.leaves, s.internal, s.versions
                    )
                    .unwrap(),
                    Err(e) => text.push_str(&failure(&e)),
                }
            }
            other => panic!("unknown operation {other}"),
        }
    }
    writeln!(text, "root {root}").unwrap();
    for (id, page) in pager.pages.iter().enumerate() {
        match page {
            Some(p) => writeln!(text, "page {id} {:016x}", digest(p)).unwrap(),
            None => writeln!(text, "page {id} free").unwrap(),
        }
    }
    text
}

/// A random value token for a column of type tag `tag`.
fn token(rng: &mut Rng, tag: u64, sizes: &[u64]) -> String {
    const NULL_CHOICES: u64 = 8;
    if rng.range(0, NULL_CHOICES) == 0 {
        return "-".to_string();
    }
    match tag {
        TAG_U64 | TAG_I64 => format!("w{}", rng.next() >> rng.range(0, WORD_BITS - 1)),
        TAG_F64 => {
            // A finite float: a random exponent below the infinity code.
            let bits = (rng.next() & !(F64_EXPONENT_MASK << F64_EXPONENT_SHIFT))
                | (rng.range(0, F64_MAX_FINITE_EXPONENT) << F64_EXPONENT_SHIFT);
            format!("w{bits}")
        }
        TAG_BOOL => format!("w{}", rng.range(0, 1)),
        _ => {
            let len = sizes[rng.range(0, sizes.len() as u64 - 1) as usize];
            let len = rng.range(0, len);
            let bytes: Vec<u8> = (0..len)
                .map(|_| {
                    if tag == TAG_TEXT {
                        rng.range(PRINTABLE_LO, PRINTABLE_HI) as u8
                    } else {
                        rng.range(0, 255) as u8
                    }
                })
                .collect();
            format!("s{}", hex(&bytes))
        }
    }
}

/// A script of `OPS` operations on a random table and tree shape.
fn generate(seed: u64) -> String {
    let mut rng = Rng(seed.wrapping_mul(SEED_STRIDE).wrapping_add(1));
    let ncols = rng.range(1, MAX_COLUMNS);
    let tags: Vec<u64> = (0..ncols).map(|_| rng.range(1, TYPE_TAGS)).collect();
    let fanout = FANOUTS[rng.range(0, FANOUTS.len() as u64 - 1) as usize];
    let leaf_max = LEAF_MAXES[rng.range(0, LEAF_MAXES.len() as u64 - 1) as usize];
    let first = FIRST_IDS[rng.range(0, FIRST_IDS.len() as u64 - 1) as usize];
    let big = rng.range(0, 3) == 0;
    let sizes: Vec<u64> = if big {
        vec![SMALL_BYTES, LARGE_BYTES, LARGE_BYTES, HUGE_BYTES]
    } else {
        vec![SMALL_BYTES, SMALL_BYTES, LARGE_BYTES / 10]
    };
    let mut script = format!(
        "init {first} {fanout} {leaf_max} {}\nnew\n",
        tags.iter()
            .map(u64::to_string)
            .collect::<Vec<_>>()
            .join(" ")
    );
    let mut live: Vec<(u64, u64)> = Vec::new();
    for _ in 0..OPS {
        let pick = rng.range(0, ALLOC_CHOICES - 1);
        if pick < INSERT_CUTOFF {
            // Often a fresh key; sometimes a duplicate of one inserted.
            let (rowid, ts) = if !live.is_empty() && rng.range(0, 19) == 0 {
                live[rng.range(0, live.len() as u64 - 1) as usize]
            } else {
                (rng.range(0, MAX_ROWID), rng.range(0, MAX_TS))
            };
            let tomb = rng.range(0, 9) == 0;
            let mut line = format!("ins {rowid} {ts} {}", u64::from(tomb));
            if !tomb {
                for &tag in &tags {
                    line.push(' ');
                    line.push_str(&token(&mut rng, tag, &sizes));
                }
            }
            script.push_str(&line);
            script.push('\n');
            if !live.contains(&(rowid, ts)) {
                live.push((rowid, ts));
            }
        } else if pick < REMOVE_CUTOFF {
            let (rowid, ts) = if !live.is_empty() && rng.range(0, 9) != 0 {
                let at = rng.range(0, live.len() as u64 - 1) as usize;
                live.swap_remove(at)
            } else {
                (rng.range(0, MAX_ROWID), rng.range(0, MAX_TS))
            };
            writeln!(script, "rem {rowid} {ts}").unwrap();
            live.retain(|k| *k != (rowid, ts));
        } else if pick < VISIT_CUTOFF {
            let a = rng.range(0, MAX_ROWID);
            let b = rng.range(a, MAX_ROWID);
            writeln!(
                script,
                "vis {a} {} {b} {} {}",
                rng.range(0, MAX_TS),
                rng.range(0, MAX_TS),
                rng.range(1, VISIT_LIMITS)
            )
            .unwrap();
        } else if pick < CHECK_CUTOFF {
            script.push_str("check\n");
        } else if pick < ROW_PREFIX_CUTOFF {
            writeln!(
                script,
                "rowpx {} {}",
                rng.range(0, MAX_ROWID),
                // One past the last column is a corrupt index definition.
                rng.range(0, ncols)
            )
            .unwrap();
        } else {
            script.push_str("pages\n");
        }
    }
    script.push_str("check\npages\nvis 0 0 90 3 1000\n");
    for rowid in 0..=MAX_ROWID {
        writeln!(script, "rowpx {rowid} {}", rowid % ncols).unwrap();
    }
    script
}

fn run_probe(exe: &Path, script: &str, name: &str) -> String {
    let path = exe.with_file_name(format!("{name}.script"));
    std::fs::write(&path, script).unwrap();
    let out = Command::new(exe).arg(&path).output().unwrap();
    assert!(
        out.status.success(),
        "the probe failed on {name}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn first_difference(a: &str, b: &str) -> String {
    for (n, (x, y)) in a.lines().zip(b.lines()).enumerate() {
        if x != y {
            return format!("line {}: rust `{x}` vs vesper `{y}`", n + 1);
        }
    }
    format!(
        "lengths differ: {} vs {} lines",
        a.lines().count(),
        b.lines().count()
    )
}

#[test]
fn the_vesper_tree_matches_the_rust_tree() {
    let Some(exe) = probe() else { return };
    let mut operations = 0;
    for seed in 0..SCRIPTS {
        let script = generate(seed);
        let want = reference(&script);
        let got = run_probe(exe, &script, &format!("script{seed}"));
        assert!(
            want == got,
            "script {seed} differs: {}\n{script}",
            first_difference(&want, &got)
        );
        operations += script.lines().count();
    }
    eprintln!("{SCRIPTS} scripts, {operations} operations, 0 differences");
}

/// A token for the one indexed column: few distinct values, so several
/// texts share a prefix.
fn index_token(rng: &mut Rng, tag: u64) -> String {
    match tag {
        TAG_U64 | TAG_I64 => format!(
            "w{}",
            rng.range(0, INDEX_SMALL_VALUE) << rng.range(0, INDEX_MAX_SHIFT)
        ),
        TAG_F64 => format!(
            "w{}",
            (rng.range(0, INDEX_FLOAT_SIGNS) << INDEX_FLOAT_SIGN_SHIFT)
                | rng.range(0, INDEX_FLOAT_FRACTION)
        ),
        TAG_BOOL => format!("w{}", rng.range(0, 1)),
        _ => {
            let len = rng.range(0, INDEX_TEXT_BYTES);
            let bytes: Vec<u8> = (0..len)
                .map(|_| b'a' + rng.range(0, INDEX_ALPHABET - 1) as u8)
                .collect();
            format!("s{}", hex(&bytes))
        }
    }
}

/// A script of `INDEX_OPS` index updates on rows that change their values.
fn generate_index(seed: u64) -> String {
    let mut rng = Rng(seed.wrapping_mul(SEED_STRIDE).wrapping_add(3));
    let tag = rng.range(1, TYPE_TAGS);
    let ty = scalar(tag);
    let fanout = FANOUTS[rng.range(0, FANOUTS.len() as u64 - 1) as usize];
    let leaf_max = LEAF_MAXES[rng.range(0, LEAF_MAXES.len() as u64 - 1) as usize];
    let first = FIRST_IDS[rng.range(0, FIRST_IDS.len() as u64 - 1) as usize];
    let mut script = format!("init {first} {fanout} {leaf_max} {tag}\nnew\n");
    let mut current: BTreeMap<u64, BTreeMap<u64, String>> = BTreeMap::new();
    let items = |set: &BTreeMap<u64, String>| -> String {
        set.iter()
            .map(|(px, token)| format!(" {px}:{token}"))
            .collect()
    };
    for _ in 0..INDEX_OPS {
        let pick = rng.range(0, ALLOC_CHOICES - 1);
        if pick >= CHECK_CUTOFF {
            script.push_str(if pick.is_multiple_of(2) {
                "check\n"
            } else {
                "pages\n"
            });
            continue;
        }
        let rowid = rng.range(0, INDEX_ROWS - 1);
        let mut after = BTreeMap::new();
        for _ in 0..rng.range(0, INDEX_ITEMS) {
            let token = index_token(&mut rng, tag);
            if let Some(px) = index::prefix(&value_of(ty, &token)) {
                after.entry(px).or_insert(token);
            }
        }
        let mut before = current.get(&rowid).cloned().unwrap_or_default();
        if rng.range(0, FAULT_ONE_IN - 1) == 0 {
            // An entry the index never held.
            let token = index_token(&mut rng, tag);
            if let Some(px) = index::prefix(&value_of(ty, &token)) {
                before.entry(px).or_insert(token);
            }
        }
        writeln!(script, "apply {rowid}{} /{}", items(&before), items(&after)).unwrap();
        current.insert(rowid, after);
    }
    script.push_str("check\npages\n");
    script
}

#[test]
fn the_vesper_index_matches_the_rust_index() {
    let Some(exe) = probe() else { return };
    let mut operations = 0;
    for seed in 0..INDEX_SCRIPTS {
        let script = generate_index(seed);
        let want = reference(&script);
        let got = run_probe(exe, &script, &format!("index{seed}"));
        assert!(
            want == got,
            "index script {seed} differs: {}\n{script}",
            first_difference(&want, &got)
        );
        operations += script.lines().count();
    }
    eprintln!("{INDEX_SCRIPTS} index scripts, {operations} operations, 0 differences");
}
