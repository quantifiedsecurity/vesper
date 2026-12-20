//! The Vesper catalog (`@vesper/quarry-catalog`) against `Meta`, `encode_fsm`
//! and `decode_fsm` of this module.
//!
//! A script of catalog and free-space map operations (the language of
//! `packages/vesper-quarry-catalog-probe`) is run on the Rust types while it is
//! built, then the Vesper probe runs the finished script. The transcript (the
//! fingerprint of every encoded page, every decoded catalog or free set, every
//! error) must be equal. The scripts include catalogs too big for the page,
//! pages with flipped bytes, names that are not identifiers, duplicate column
//! names, and free sets that include the fixed pages.
//!
//! The compiler is `VESPER_COMPILER`, else `vesper` on `PATH`. Without one the
//! test says so and passes, unless it runs under Bazel (`TEST_SRCDIR` is set).
use super::{
    decode_fsm, encode_fsm, format, IndexMeta, Meta, TableMeta, FSM_PAGE, KIND_FSM, KIND_META,
    META_PAGE,
};
use crate::page::PAGE_SIZE;
use crate::{ColumnDef, ScalarType};
use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

const COMPILER_ENV: &str = "VESPER_COMPILER";
const PROBE: &str = "packages/vesper-quarry-catalog-probe";
const SCRIPTS: u64 = 150;
const STEPS: u64 = 40;
const SEED_STRIDE: u64 = 7919;
const FNV_OFFSET: u64 = 14_695_981_039_346_656_037;
const FNV_PRIME: u64 = 1_099_511_628_211;
const SCALARS: [ScalarType; 6] = [
    ScalarType::U64,
    ScalarType::I64,
    ScalarType::F64,
    ScalarType::Bool,
    ScalarType::Text,
    ScalarType::Bytes,
];
const MAX_FREE_PAGE: u64 = 130_000;
const FSM_BODY_START: u64 = 32;
const LONG_NAME: u64 = 120;
const WIDE_COLUMNS: u64 = 60;

const SPLITMIX_GAMMA: u64 = 0x9E37_79B9_7F4A_7C15;
const SPLITMIX_SHIFT_1: u32 = 30;
const SPLITMIX_MUL_1: u64 = 0xBF58_476D_1CE4_E5B9;
const SPLITMIX_SHIFT_2: u32 = 27;
const SPLITMIX_MUL_2: u64 = 0x94D0_49BB_1331_11EB;
const SPLITMIX_SHIFT_3: u32 = 31;

/// SplitMix64.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(SPLITMIX_GAMMA);
        let mut z = self.0;
        z = (z ^ (z >> SPLITMIX_SHIFT_1)).wrapping_mul(SPLITMIX_MUL_1);
        z = (z ^ (z >> SPLITMIX_SHIFT_2)).wrapping_mul(SPLITMIX_MUL_2);
        z ^ (z >> SPLITMIX_SHIFT_3)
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

fn fingerprint(bytes: &[u8]) -> u64 {
    bytes.iter().fold(FNV_OFFSET, |hash, &b| {
        (hash ^ u64::from(b)).wrapping_mul(FNV_PRIME)
    })
}

fn scalar_code(ty: ScalarType) -> usize {
    SCALARS.iter().position(|&s| s == ty).unwrap()
}

fn push_meta(text: &mut String, meta: &Meta) {
    writeln!(
        text,
        "  meta {} {} {} {} {} {}",
        meta.last_ts,
        meta.page_count,
        meta.catalog_revision,
        meta.next_table_id,
        meta.tables.len(),
        meta.indexes.len()
    )
    .unwrap();
    for (name, t) in &meta.tables {
        write!(text, "  table {name} {} {} {}", t.id, t.root, t.next_rowid).unwrap();
        for c in &t.columns {
            write!(
                text,
                " {}:{}:{}",
                c.name,
                scalar_code(c.ty),
                u8::from(c.nullable)
            )
            .unwrap();
        }
        text.push('\n');
    }
    for (name, ix) in &meta.indexes {
        writeln!(
            text,
            "  index {name} {} {} {} {}",
            ix.id, ix.table, ix.column, ix.root
        )
        .unwrap();
    }
}

/// The Rust catalog, free set and pages, and the transcript so far.
struct Run {
    meta: Meta,
    meta_page: Vec<u8>,
    free: BTreeSet<u64>,
    fsm_page: Vec<u8>,
    script: String,
    transcript: String,
    steps: u64,
}

impl Run {
    fn new() -> Self {
        Self {
            meta: Meta::new(),
            meta_page: vec![0; PAGE_SIZE],
            free: BTreeSet::new(),
            fsm_page: vec![0; PAGE_SIZE],
            script: String::new(),
            transcript: String::new(),
            steps: 0,
        }
    }

    fn step(&mut self, line: String) {
        self.steps += 1;
        self.script.push_str(&line);
        self.script.push('\n');
        write!(self.transcript, "{} ", self.steps).unwrap();
        let w: Vec<&str> = line.split(' ').collect();
        let num = |i: usize| w[i].parse::<u64>().unwrap();
        match w[0] {
            "meta" => {
                self.meta = Meta::new();
                self.meta.last_ts = num(1);
                self.meta.page_count = num(2);
                self.meta.catalog_revision = num(3);
                self.meta.next_table_id = num(4) as u32;
                self.transcript.push_str("meta ok\n");
            }
            "table" => {
                let columns = (0..num(5) as usize)
                    .map(|k| ColumnDef {
                        name: w[6 + k * 3].to_string(),
                        ty: SCALARS[num(7 + k * 3) as usize],
                        nullable: num(8 + k * 3) != 0,
                    })
                    .collect();
                self.meta.tables.insert(
                    w[1].to_string(),
                    TableMeta {
                        id: num(2) as u32,
                        root: num(3),
                        next_rowid: num(4),
                        columns,
                    },
                );
                self.transcript.push_str("table ok\n");
            }
            "index" => {
                self.meta.indexes.insert(
                    w[1].to_string(),
                    IndexMeta {
                        id: num(2) as u32,
                        table: w[3].to_string(),
                        column: num(4) as usize,
                        root: num(5),
                    },
                );
                self.transcript.push_str("index ok\n");
            }
            "encode" => {
                self.meta_page = vec![0; PAGE_SIZE];
                format(&mut self.meta_page, META_PAGE, KIND_META, 0);
                match self.meta.encode(&mut self.meta_page) {
                    Ok(()) => {
                        writeln!(
                            self.transcript,
                            "encode ok {}",
                            fingerprint(&self.meta_page)
                        )
                    }
                    Err(e) => writeln!(self.transcript, "encode err {e}"),
                }
                .unwrap();
            }
            "decode" => match Meta::decode(&self.meta_page) {
                Ok(meta) => {
                    self.transcript.push_str("decode ok\n");
                    push_meta(&mut self.transcript, &meta);
                }
                Err(e) => writeln!(self.transcript, "decode err {e}").unwrap(),
            },
            "corrupt" => {
                self.meta_page[num(1) as usize] ^= num(2) as u8;
                self.transcript.push_str("corrupt ok\n");
            }
            "fsmset" => {
                self.free = (1..w.len()).map(num).collect();
                self.transcript.push_str("fsmset ok\n");
            }
            "fsmadd" => {
                let added = self.free.insert(num(1));
                self.transcript.push_str(if added {
                    "fsmadd ok\n"
                } else {
                    "fsmadd present\n"
                });
            }
            "fsmdel" => {
                let removed = self.free.remove(&num(1));
                self.transcript.push_str(if removed {
                    "fsmdel ok\n"
                } else {
                    "fsmdel absent\n"
                });
            }
            "fsmencode" => {
                self.fsm_page = vec![0; PAGE_SIZE];
                format(&mut self.fsm_page, FSM_PAGE, KIND_FSM, 0);
                encode_fsm(&mut self.fsm_page, &self.free);
                writeln!(
                    self.transcript,
                    "fsmencode ok {}",
                    fingerprint(&self.fsm_page)
                )
                .unwrap();
            }
            "fsmdecode" => match decode_fsm(&self.fsm_page) {
                Ok(pages) => {
                    write!(self.transcript, "fsmdecode ok {}", pages.len()).unwrap();
                    for p in pages {
                        write!(self.transcript, " {p}").unwrap();
                    }
                    self.transcript.push('\n');
                }
                Err(e) => writeln!(self.transcript, "fsmdecode err {e}").unwrap(),
            },
            "fsmcorrupt" => {
                self.fsm_page[num(1) as usize] ^= num(2) as u8;
                self.transcript.push_str("fsmcorrupt ok\n");
            }
            other => panic!("unknown operation {other}"),
        }
    }
}

fn ident(rng: &mut Rng) -> String {
    let length = match rng.range(0, 19) {
        0 => LONG_NAME,
        _ => rng.range(1, 12),
    };
    let alphabet = b"abcdefghijklmnopqrstuvwxyz_0123456789";
    let mut name = String::new();
    for i in 0..length {
        // The first letter is a letter or underscore; now and then a byte the
        // decoder rejects.
        let pool = if i == 0 { 27 } else { alphabet.len() as u64 };
        let c = alphabet[rng.range(0, pool - 1) as usize] as char;
        name.push(if rng.range(0, 199) == 0 {
            c.to_ascii_uppercase()
        } else {
            c
        });
    }
    name
}

fn table(rng: &mut Rng, names: &[String]) -> String {
    let name = if !names.is_empty() && rng.range(0, 3) == 0 {
        names[rng.range(0, names.len() as u64 - 1) as usize].clone()
    } else {
        ident(rng)
    };
    // Now and then a wide table with long column names: two of them do not
    // fit the page.
    let wide = rng.range(0, 24) == 0;
    let columns = if wide { WIDE_COLUMNS } else { rng.range(0, 8) };
    let mut line = format!(
        "table {name} {} {} {} {columns}",
        rng.range(1, 50),
        rng.range(2, 500),
        rng.range(0, 1 << 40)
    );
    for k in 0..columns {
        let column = if wide {
            format!("c{k}{}", "x".repeat(LONG_NAME as usize - 4))
        } else if rng.range(0, 30) == 0 && k > 0 {
            "c0".to_string()
        } else {
            format!("c{k}{}", ident(rng))
        };
        write!(line, " {column} {} {}", rng.range(0, 5), rng.range(0, 1)).unwrap();
    }
    line
}

fn choose(rng: &mut Rng, names: &mut Vec<String>) -> String {
    match rng.range(0, 29) {
        0 => format!(
            "meta {} {} {} {}",
            rng.range(0, 1 << 50),
            rng.range(2, 1000),
            rng.range(0, 99),
            rng.range(1, 1 << 30)
        ),
        1..=7 => {
            let line = table(rng, names);
            names.push(line.split(' ').nth(1).unwrap().to_string());
            line
        }
        8..=10 => {
            let table = if names.is_empty() || rng.range(0, 4) == 0 {
                ident(rng)
            } else {
                names[rng.range(0, names.len() as u64 - 1) as usize].clone()
            };
            format!(
                "index {} {} {table} {} {}",
                ident(rng),
                rng.range(1, 50),
                rng.range(0, 8),
                rng.range(2, 500)
            )
        }
        11..=14 => "encode".to_string(),
        15..=17 => "decode".to_string(),
        18 => format!(
            "corrupt {} {}",
            rng.range(0, PAGE_SIZE as u64 - 1),
            rng.range(1, 255)
        ),
        // The meta body: the early bytes decide magic, format and counts.
        19 => format!("corrupt {} {}", rng.range(0, 120), rng.range(1, 255)),
        20..=21 => {
            let count = rng.range(0, 12);
            let pages: Vec<String> = (0..count)
                .map(|_| {
                    let top = if rng.range(0, 5) == 0 {
                        MAX_FREE_PAGE
                    } else {
                        300
                    };
                    // Pages 0 and 1 are the fixed pages.
                    let low = if rng.range(0, 40) == 0 { 0 } else { 2 };
                    rng.range(low, top).to_string()
                })
                .collect();
            format!("fsmset {}", pages.join(" ")).trim_end().to_string()
        }
        22 => format!("fsmadd {}", rng.range(2, 300)),
        23 => format!("fsmdel {}", rng.range(2, 300)),
        24..=26 => "fsmencode".to_string(),
        27 => "fsmdecode".to_string(),
        _ => format!(
            "fsmcorrupt {} {}",
            rng.range(0, FSM_BODY_START + 40),
            rng.range(1, 255)
        ),
    }
}

fn generate(seed: u64) -> (String, String) {
    let mut rng = Rng(seed);
    let mut run = Run::new();
    let mut names = Vec::new();
    for _ in 0..STEPS {
        let line = choose(&mut rng, &mut names);
        run.step(line);
    }
    (run.script, run.transcript)
}

#[test]
fn vesper_catalog_matches_the_rust_catalog_on_scripts() {
    // The probe's system bindings are the Linux ones.
    if !cfg!(target_os = "linux") {
        eprintln!("skipped: the probe binds Linux system calls");
        return;
    }
    let compiler = match compiler() {
        Ok(path) => path,
        Err(why) => {
            assert!(
                std::env::var_os("TEST_SRCDIR").is_none(),
                "no shipped compiler under Bazel: {why}"
            );
            eprintln!("skipped: {why}");
            return;
        }
    };
    let base = std::env::var_os("TEST_TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("quarry-vesper-catalog-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let probe = base.join(format!(
        "vesper-quarry-catalog-probe{}",
        std::env::consts::EXE_SUFFIX
    ));
    let built = Command::new(compiler)
        .arg("build")
        .arg(package())
        .arg("-o")
        .arg(&probe)
        .output()
        .unwrap();
    assert!(
        built.status.success(),
        "vesper build {PROBE}: {}",
        String::from_utf8_lossy(&built.stderr)
    );
    for n in 0..SCRIPTS {
        let seed = n * SEED_STRIDE + 1;
        let (script, expected) = generate(seed);
        let path = base.join("script.txt");
        std::fs::write(&path, &script).unwrap();
        let output = Command::new(&probe).arg(&path).output().unwrap();
        assert!(
            output.status.success(),
            "probe failed on seed {seed}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let actual = String::from_utf8(output.stdout).unwrap();
        if actual != expected {
            let (line, (want, got)) = expected
                .lines()
                .zip(actual.lines())
                .enumerate()
                .find(|(_, (want, got))| want != got)
                .unwrap_or((0, ("", "")));
            panic!(
                "seed {seed} differs at transcript line {}:\nrust:   {want}\nvesper: {got}\nscript:\n{script}",
                line + 1
            );
        }
    }
    let _ = std::fs::remove_dir_all(&base);
}
