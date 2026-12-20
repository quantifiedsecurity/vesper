//! The Vesper slotted page and buffer pool (`@vesper/quarry-pool`) against
//! `SlottedPage` and `BufferPool`.
//!
//! A script of page and pool operations (the language of
//! `packages/vesper-quarry-pool-probe`) is run on the Rust types while it is
//! built, then the Vesper probe runs the finished script. The transcripts
//! (every result and error, page headers and records, frame information and
//! counters) must be equal. The script creates two pools of different sizes,
//! installs and evicts pages, takes shared and exclusive pins, edits pages
//! through exclusive pins, releases them clean, dirty and aborted (with
//! unchanged pages and stale LSNs), releases a pin on the wrong pool, and
//! decodes damaged pages.
//!
//! The compiler is `VESPER_COMPILER`, else `vesper` on `PATH`. Without one
//! the test says so and passes, unless it runs under Bazel (`TEST_SRCDIR` is
//! set).
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use vesper_quarry::page::{SlottedPage, PAGE_SIZE};
use vesper_quarry::pool::{BufferPool, ExclusivePin, PageImage, PoolLimits, SharedPin};

const COMPILER_ENV: &str = "VESPER_COMPILER";
const PROBE: &str = "packages/vesper-quarry-pool-probe";
const CMD_COUNT: &str = "count";
const CMD_EVICT: &str = "evict";
const CMD_FIXS: &str = "fixs";
const CMD_FIXX: &str = "fixx";
const CMD_INFO: &str = "info";
const CMD_INSTALL: &str = "install";
const CMD_PAGE: &str = "page";
const CMD_PDECODE: &str = "pdecode";
const CMD_PININSERT: &str = "pininsert";
const CMD_PINSERT: &str = "pinsert";
const CMD_PINUPDATE: &str = "pinupdate";
const CMD_POOL: &str = "pool";
const CMD_PREAD: &str = "pread";
const CMD_PUPDATE: &str = "pupdate";
const CMD_UNPINA: &str = "unpina";
const CMD_UNPIND: &str = "unpind";
const CMD_UNPINS: &str = "unpins";
const CMD_VIEWS: &str = "views";
const CMD_VIEWX: &str = "viewx";
const SCRIPTS: u64 = 150;
const STEPS: u64 = 70;
const SEED_STRIDE: u64 = 7919;
const PATTERN_STRIDE: u64 = 31;
const PAGE_SLOTS: usize = 4;
const POOLS: usize = 2;
const FIRST_PAGE_ID: u64 = 10;
const CHANGED_BYTE_MASK: u8 = 0x55;
const MAX_RECORD: u64 = 60;
const BIG_RECORD: u64 = 5_000;
const MAX_LSN: u64 = 40;
const FRAME_CHOICES: [u64; 6] = [0, 1, 2, 3, 4, 257];
const PIN_CHOICES: [u64; 6] = [0, 1, 2, 4, 8, 5_000];
const CHOICES: u64 = 40;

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

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// `count` bytes: byte i is `seed + 31 * i`.
fn pattern(count: u64, seed: u64) -> Vec<u8> {
    (0..count)
        .map(|i| (seed.wrapping_add(PATTERN_STRIDE.wrapping_mul(i)) & 0xff) as u8)
        .collect()
}

/// The header, the sizes and every record of a page.
fn page_text(page: &SlottedPage) -> String {
    let h = page.header();
    let mut s = format!(
        " lsn={} id={} crc={} slots={} free_at={} kind={} level={} flags={} sibling={} used={} free={} count={}\n",
        h.page_lsn,
        h.page_id,
        h.checksum_crc32c,
        h.slot_count,
        h.free_space_offset,
        h.page_kind_tag,
        h.level,
        h.flags,
        h.right_sibling_page,
        page.used_bytes(),
        page.free_bytes(),
        page.slot_count()
    );
    for i in 0..page.slot_count() {
        let record = page.read(i as u16).map_or("?".to_string(), hex);
        writeln!(s, "rec {i} {record}").unwrap();
    }
    s
}

/// The Rust pages, pools and pins and the transcript of the script so far.
struct Run {
    pages: Vec<SlottedPage>,
    images: Vec<Option<PageImage>>,
    pools: [Option<BufferPool>; POOLS],
    shared: Vec<SharedPin>,
    exclusive: Vec<ExclusivePin>,
    script: String,
    transcript: String,
    steps: u64,
}

impl Run {
    fn new() -> Self {
        Self {
            pages: (0..PAGE_SLOTS)
                .map(|i| SlottedPage::new(FIRST_PAGE_ID + i as u64, 0))
                .collect(),
            images: (0..PAGE_SLOTS).map(|_| None).collect(),
            pools: [None, None],
            shared: Vec::new(),
            exclusive: Vec::new(),
            script: String::new(),
            transcript: String::new(),
            steps: 0,
        }
    }

    fn put_page(&mut self, idx: usize, page: SlottedPage) {
        self.pages[idx] = page;
        self.images[idx] = None;
    }

    /// Runs one operation of the script language and records it.
    fn step(&mut self, line: String) {
        self.steps += 1;
        self.script.push_str(&line);
        self.script.push('\n');
        write!(self.transcript, "{} ", self.steps).unwrap();
        let w: Vec<&str> = line.split(' ').collect();
        let num = |i: usize| w.get(i).map_or(0, |v| v.parse::<u64>().unwrap());
        let name = w[0];
        write!(self.transcript, "{name}").unwrap();
        match name {
            CMD_POOL => {
                let limits = PoolLimits {
                    frames: num(2) as usize,
                    pins: num(3) as usize,
                };
                match BufferPool::new(limits) {
                    Ok(pool) => {
                        self.pools[num(1) as usize] = Some(pool);
                        self.transcript.push_str(" ok\n");
                    }
                    Err(e) => writeln!(self.transcript, " err {e}").unwrap(),
                }
            }
            CMD_PAGE => {
                self.put_page(num(1) as usize, SlottedPage::new(num(2), num(3) as u32));
                self.transcript.push_str(" ok\n");
            }
            CMD_PINSERT | CMD_PUPDATE | CMD_PREAD | CMD_PDECODE => self.page_step(name, &w),
            CMD_COUNT => match &self.pools[num(1) as usize] {
                Some(p) => writeln!(
                    self.transcript,
                    " ok capacity={} resident={} pins={}",
                    p.capacity(),
                    p.resident_count(),
                    p.pin_count()
                )
                .unwrap(),
                None => self.transcript.push_str(" err no pool\n"),
            },
            _ => self.pool_step(name, &w),
        }
    }

    fn page_step(&mut self, name: &str, w: &[&str]) {
        let num = |i: usize| w.get(i).map_or(0, |v| v.parse::<u64>().unwrap());
        let idx = num(1) as usize;
        let mut page = self.pages[idx].clone();
        match name {
            CMD_PINSERT => match page.insert(&pattern(num(3), num(2))) {
                Ok(slot) => {
                    write!(self.transcript, " ok {slot} {}", page_text(&page)).unwrap();
                    self.put_page(idx, page);
                }
                Err(e) => writeln!(self.transcript, " err {e}").unwrap(),
            },
            CMD_PUPDATE => match page.update(num(2) as u16, &pattern(num(4), num(3))) {
                Ok(()) => {
                    write!(self.transcript, " ok {}", page_text(&page)).unwrap();
                    self.put_page(idx, page);
                }
                Err(e) => writeln!(self.transcript, " err {e}").unwrap(),
            },
            CMD_PREAD => match page.read(num(2) as u16) {
                Ok(r) => writeln!(self.transcript, " ok {}", hex(r)).unwrap(),
                Err(e) => writeln!(self.transcript, " err {e}").unwrap(),
            },
            _ => {
                let mut bytes = page.as_bytes().to_vec();
                if (num(2) as usize) < PAGE_SIZE {
                    bytes[num(2) as usize] ^= CHANGED_BYTE_MASK;
                }
                match SlottedPage::decode(&bytes) {
                    Ok(decoded) => {
                        write!(self.transcript, " ok {}", page_text(&decoded)).unwrap();
                        self.put_page(idx, decoded);
                    }
                    Err(e) => writeln!(self.transcript, " err {e}").unwrap(),
                }
            }
        }
    }

    fn pool_step(&mut self, name: &str, w: &[&str]) {
        let num = |i: usize| w.get(i).map_or(0, |v| v.parse::<u64>().unwrap());
        let which = num(1) as usize;
        let Some(pool) = self.pools[which].as_mut() else {
            self.transcript.push_str(" err no pool\n");
            return;
        };
        match name {
            CMD_INSTALL => {
                let idx = num(2) as usize;
                let image = self.images[idx]
                    .clone()
                    .unwrap_or_else(|| PageImage::clean(self.pages[idx].clone()));
                match pool.install(&image) {
                    Ok(()) => self.transcript.push_str(" ok\n"),
                    Err(e) => writeln!(self.transcript, " err {e}").unwrap(),
                }
            }
            CMD_EVICT => match pool.evict(num(2)) {
                Ok(image) => {
                    let idx = num(3) as usize;
                    writeln!(
                        self.transcript,
                        " ok dirty={}",
                        image.dirty_lsn().unwrap_or(0)
                    )
                    .unwrap();
                    self.pages[idx] = image.page().clone();
                    self.images[idx] = Some(image);
                }
                Err(e) => writeln!(self.transcript, " err {e}").unwrap(),
            },
            CMD_INFO => match pool.info(num(2)) {
                Ok(f) => writeln!(
                    self.transcript,
                    " ok id={} generation={} shared={} exclusive={} lsn={} has_dirty={} dirty={}",
                    f.page_id,
                    f.generation,
                    f.shared_pins,
                    u64::from(f.exclusive),
                    f.page_lsn,
                    u64::from(f.dirty_lsn.is_some()),
                    f.dirty_lsn.unwrap_or(0)
                )
                .unwrap(),
                Err(e) => writeln!(self.transcript, " err {e}").unwrap(),
            },
            CMD_FIXS => match pool.fix_shared(num(2)) {
                Ok(pin) => {
                    self.shared.push(pin);
                    self.transcript.push_str(" ok\n");
                }
                Err(e) => writeln!(self.transcript, " err {e}").unwrap(),
            },
            CMD_FIXX => match pool.fix_exclusive(num(2)) {
                Ok(pin) => {
                    self.exclusive.push(pin);
                    self.transcript.push_str(" ok\n");
                }
                Err(e) => writeln!(self.transcript, " err {e}").unwrap(),
            },
            CMD_UNPINS => match self.shared.pop() {
                Some(pin) => match pool.unpin_clean(pin) {
                    Ok(()) => self.transcript.push_str(" ok\n"),
                    Err(failed) => {
                        writeln!(self.transcript, " err {}", failed.error).unwrap();
                        self.shared.push(failed.pin);
                    }
                },
                None => self.transcript.push_str(" err no pin\n"),
            },
            CMD_VIEWS => match self.shared.pop() {
                Some(pin) => {
                    match pool.view_shared(&pin) {
                        Ok(page) => write!(self.transcript, " ok {}", page_text(page)).unwrap(),
                        Err(e) => writeln!(self.transcript, " err {e}").unwrap(),
                    }
                    self.shared.push(pin);
                }
                None => self.transcript.push_str(" err no pin\n"),
            },
            _ => self.exclusive_step(which, name, w),
        }
    }

    fn exclusive_step(&mut self, which: usize, name: &str, w: &[&str]) {
        let num = |i: usize| w.get(i).map_or(0, |v| v.parse::<u64>().unwrap());
        let pool = self.pools[which].as_mut().unwrap();
        let Some(mut pin) = self.exclusive.pop() else {
            self.transcript.push_str(" err no pin\n");
            return;
        };
        match name {
            CMD_UNPINA => match pool.unpin_aborted(pin) {
                Ok(()) => self.transcript.push_str(" ok\n"),
                Err(failed) => {
                    writeln!(self.transcript, " err {}", failed.error).unwrap();
                    self.exclusive.push(failed.pin);
                }
            },
            CMD_UNPIND => match pool.unpin_dirty(pin, num(2)) {
                Ok(()) => self.transcript.push_str(" ok\n"),
                Err(failed) => {
                    writeln!(self.transcript, " err {}", failed.error).unwrap();
                    self.exclusive.push(failed.pin);
                }
            },
            CMD_VIEWX => {
                match pool.view_exclusive(&pin) {
                    Ok(page) => write!(self.transcript, " ok {}", page_text(page)).unwrap(),
                    Err(e) => writeln!(self.transcript, " err {e}").unwrap(),
                }
                self.exclusive.push(pin);
            }
            CMD_PININSERT => {
                match pool.insert(&mut pin, &pattern(num(3), num(2))) {
                    Ok(slot) => writeln!(self.transcript, " ok {slot}").unwrap(),
                    Err(e) => writeln!(self.transcript, " err {e}").unwrap(),
                }
                self.exclusive.push(pin);
            }
            CMD_PINUPDATE => {
                match pool.update(&mut pin, num(2) as u16, &pattern(num(4), num(3))) {
                    Ok(()) => self.transcript.push_str(" ok\n"),
                    Err(e) => writeln!(self.transcript, " err {e}").unwrap(),
                }
                self.exclusive.push(pin);
            }
            other => panic!("unknown operation {other}"),
        }
    }

    fn finish(self) -> (String, String) {
        (self.script, self.transcript)
    }
}

fn record_len(rng: &mut Rng) -> u64 {
    match rng.range(0, 19) {
        0 => 0,
        1 => BIG_RECORD,
        _ => rng.range(1, MAX_RECORD),
    }
}

fn choose(rng: &mut Rng) -> String {
    let which = rng.range(0, POOLS as u64 - 1);
    let page_id = FIRST_PAGE_ID + rng.range(0, PAGE_SLOTS as u64);
    let idx = rng.range(0, PAGE_SLOTS as u64 - 1);
    match rng.range(0, CHOICES - 1) {
        0 => format!(
            "{CMD_POOL} {which} {} {}",
            FRAME_CHOICES[rng.range(0, FRAME_CHOICES.len() as u64 - 1) as usize],
            PIN_CHOICES[rng.range(0, PIN_CHOICES.len() as u64 - 1) as usize]
        ),
        1..=3 => format!("{CMD_INSTALL} {which} {idx}"),
        4 | 5 => format!("{CMD_EVICT} {which} {page_id} {idx}"),
        6 => format!("{CMD_INFO} {which} {page_id}"),
        7 => format!("{CMD_COUNT} {which}"),
        8..=10 => format!("{CMD_FIXS} {which} {page_id}"),
        11..=14 => format!("{CMD_FIXX} {which} {page_id}"),
        15 | 16 => format!("{CMD_UNPINS} {which}"),
        17 => format!("{CMD_UNPINA} {which}"),
        18..=21 => format!("{CMD_UNPIND} {which} {}", rng.range(0, MAX_LSN)),
        22 => format!("{CMD_VIEWS} {which}"),
        23 => format!("{CMD_VIEWX} {which}"),
        24..=27 => format!(
            "{CMD_PININSERT} {which} {} {}",
            rng.range(0, 255),
            record_len(rng)
        ),
        28 | 29 => format!(
            "{CMD_PINUPDATE} {which} {} {} {}",
            rng.range(0, 5),
            rng.range(0, 255),
            record_len(rng)
        ),
        30 | 31 => format!(
            "{CMD_PINSERT} {idx} {} {}",
            rng.range(0, 255),
            record_len(rng)
        ),
        32 => format!(
            "{CMD_PUPDATE} {idx} {} {} {}",
            rng.range(0, 5),
            rng.range(0, 255),
            record_len(rng)
        ),
        33 => format!("{CMD_PREAD} {idx} {}", rng.range(0, 5)),
        34 => format!("{CMD_PDECODE} {idx} {}", rng.range(0, 60)),
        35 => format!("{CMD_PDECODE} {idx} {PAGE_SIZE}"),
        36 => format!("{CMD_PAGE} {idx} {page_id} {}", rng.range(0, 3)),
        _ => format!(
            "{CMD_PINSERT} {idx} {} {}",
            rng.range(0, 255),
            rng.range(1, MAX_RECORD)
        ),
    }
}

fn generate(seed: u64) -> (String, String) {
    let mut rng = Rng(seed);
    let mut run = Run::new();
    for which in 0..POOLS {
        run.step(format!(
            "{CMD_POOL} {which} {} {}",
            rng.range(1, 4),
            rng.range(2, 8)
        ));
    }
    for _ in 0..STEPS {
        let line = choose(&mut rng);
        run.step(line);
    }
    run.finish()
}

#[test]
fn vesper_pool_matches_the_rust_pool_on_scripts() {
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
        .join(format!("quarry-vesper-pool-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let probe = base.join(format!(
        "vesper-quarry-pool-probe{}",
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
            "seed {seed}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let got = String::from_utf8(output.stdout).unwrap();
        if got != expected {
            let line = got
                .lines()
                .zip(expected.lines())
                .position(|(a, b)| a != b)
                .unwrap_or(0);
            panic!(
                "seed {seed}: transcripts differ at line {line}\nvesper: {:?}\nrust:   {:?}\nscript:\n{script}",
                got.lines().nth(line),
                expected.lines().nth(line)
            );
        }
    }
    let _ = std::fs::remove_dir_all(&base);
}
