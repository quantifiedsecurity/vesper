//! The cumulative allocation counters of `vesper build --lib --alloc-stats`
//! (#7866), which `vesper bench --expect-zero-alloc` reads around each
//! measured window.
//!
//! The library exports `vesper_alloc_stats`, four words in this order:
//! allocations, reallocations, frees and the bytes the first two requested.
//! The sequence runtime and the box runtime add to them with atomic adds.
//! Without the flag the library has no such symbol.
mod support;
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicU64, Ordering},
};

static NEXT: AtomicU64 = AtomicU64::new(0);

/// What the sequence runtime requests for ChunkSeq[u64]: one block of the
/// 24-byte `{len, cap, data}` header and the first four elements inline
/// (`NEW_INLINE_BYTES`, 32).
const SEQ_INLINE_BLOCK_BYTES: u64 = 24 + 4 * 8;
/// A separate element buffer carries an 8-byte prefix, and the first growth
/// out of the inline room gives eight elements, doubling after that.
const SEQ_BUFFER_BYTES_AT_8: u64 = 8 + 8 * 8;
const GROWTH_BYTES_AT_16_TO_1024: u64 = (8 + 16 * 8)
    + (8 + 32 * 8)
    + (8 + 64 * 8)
    + (8 + 128 * 8)
    + (8 + 256 * 8)
    + (8 + 512 * 8)
    + (8 + 1024 * 8);

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "vesper-alloc-stats-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn links() -> bool {
    cfg!(unix)
        && Command::new("cc")
            .arg("--version")
            .output()
            .is_ok_and(|o| o.status.success())
}

/// Builds `source` as the library `name`, with or without the counters, and
/// runs the C `body` (with `delta(k)`, the change of counter `k` since
/// `since()`, and `check(cond)`) in a driver. Returns the driver's standard
/// output, or `None` without a C compiler.
fn library(
    name: &str,
    source: &str,
    stats: bool,
    declarations: &str,
    body: &str,
) -> Option<String> {
    if !links() {
        return None;
    }
    let temp = Temp::new();
    let file = temp.0.join(format!("{name}.ves"));
    fs::write(&file, source).unwrap();
    let object = temp.0.join(format!("{name}.o"));
    let mut build = support::vesper();
    build.arg("build").arg("--lib").arg(&file);
    if stats {
        build.arg("--alloc-stats");
    }
    let built = build.arg("-o").arg(&object).output().unwrap();
    assert!(
        built.status.success(),
        "{name}: build failed\n{}{}",
        String::from_utf8_lossy(&built.stdout),
        String::from_utf8_lossy(&built.stderr)
    );
    let driver = format!(
        "#include <stdio.h>\n#include <stdint.h>\n\
         extern volatile uint64_t vesper_alloc_stats[4] __attribute__((weak));\n\
         uint64_t vesper_alloc_stats_allocations(void);\n\
         uint64_t vesper_alloc_stats_reallocations(void);\n\
         uint64_t vesper_alloc_stats_frees(void);\n\
         uint64_t vesper_alloc_stats_bytes(void);\n\
         static uint64_t before[4];\n\
         static void since(void) {{ for (int k = 0; k < 4; k++) before[k] = vesper_alloc_stats[k]; }}\n\
         static uint64_t delta(int k) {{ return vesper_alloc_stats[k] - before[k]; }}\n\
         #define ALLOCATIONS 0\n#define REALLOCATIONS 1\n#define FREES 2\n#define BYTES 3\n\
         #define check(c) do {{ if (!(c)) {{ printf(\"failed: %s\\n\", #c); return 1; }} }} while (0)\n\
         {declarations}\nint main(void) {{\n{body}\n  printf(\"ok\\n\");\n  return 0;\n}}\n"
    );
    let c = temp.0.join("driver.c");
    fs::write(&c, driver).unwrap();
    let exe = temp.0.join("driver");
    let cc = Command::new("cc")
        .arg(&c)
        .arg(&object)
        .arg("-o")
        .arg(&exe)
        .output()
        .unwrap();
    assert!(
        cc.status.success(),
        "{name}: cc failed: {}",
        String::from_utf8_lossy(&cc.stderr)
    );
    let out = Command::new(&exe).output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(
        out.status.success() && text.contains("ok"),
        "{name}: driver failed: {text}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    Some(text)
}

/// A function that never allocates, and one that fills a sequence.
const KERNELS: &str = r#"
pub fn fill(n: u64) -> u64 {
    let mut v: ChunkSeq[u64] = ChunkSeq::new[u64]();
    for i in 0..n {
        v.push(i);
    }
    let mut t: u64 = 0;
    for k in 0..v.len() {
        t = wrapping_add(t, v.try_get(k).unwrap_or(0));
    }
    t
}

pub fn plain(x: u64) -> u64 {
    wrapping_add(x, 1)
}
"#;

const KERNEL_DECLARATIONS: &str = "uint64_t vesper_counters_fill(uint64_t n);\n\
    uint64_t vesper_counters_plain(uint64_t x);";

/// A window that does nothing counts nothing; one that allocates and frees
/// is seen by the allocation, reallocation, free and byte words, which the
/// net live counter cannot do.
#[test]
fn counters_see_an_allocation_that_is_freed_inside_the_window() {
    let inline = SEQ_INLINE_BLOCK_BYTES;
    let first_buffer = SEQ_BUFFER_BYTES_AT_8;
    let growth = GROWTH_BYTES_AT_16_TO_1024;
    let body = format!(
        r#"
  check(&vesper_alloc_stats[0] != 0);
  since();
  check(vesper_counters_plain(41) == 42);
  check(delta(ALLOCATIONS) == 0 && delta(REALLOCATIONS) == 0 && delta(FREES) == 0 && delta(BYTES) == 0);
  /* Two elements fit the inline room of one block, freed on return. */
  since();
  check(vesper_counters_fill(2) == 1);
  check(delta(ALLOCATIONS) == 1 && delta(REALLOCATIONS) == 0 && delta(FREES) == 1);
  check(delta(BYTES) == {inline});
  /* 1000 elements: the inline block, a separate buffer of 8 elements, and
     seven doublings up to 1024 elements; two frees. */
  since();
  check(vesper_counters_fill(1000) == 499500);
  check(delta(ALLOCATIONS) == 2 && delta(REALLOCATIONS) == 7 && delta(FREES) == 2);
  check(delta(BYTES) == {inline} + {first_buffer} + {growth});
  /* The word entries a host that only calls functions uses read the same words. */
  check(vesper_alloc_stats_allocations() == vesper_alloc_stats[ALLOCATIONS]);
  check(vesper_alloc_stats_reallocations() == vesper_alloc_stats[REALLOCATIONS]);
  check(vesper_alloc_stats_frees() == vesper_alloc_stats[FREES]);
  check(vesper_alloc_stats_bytes() == vesper_alloc_stats[BYTES]);
"#
    );
    library("counters", KERNELS, true, KERNEL_DECLARATIONS, &body);
}

/// A library built without the flag has no counter symbol, so the bytes of
/// an ordinary build do not carry the adds.
#[test]
fn a_library_without_the_flag_has_no_counters() {
    let body = r#"
  check(&vesper_alloc_stats[0] == 0);
  check(vesper_counters_fill(10) == 45);
"#;
    library("counters", KERNELS, false, KERNEL_DECLARATIONS, body);
}

/// A kernel that cannot allocate still exports the words, all zero: the
/// symbol is what tells a host that the evidence exists.
#[test]
fn a_scalar_kernel_exports_zero_counters() {
    let body = r#"
  check(&vesper_alloc_stats[0] != 0);
  since();
  check(vesper_counters_plain(1) == 2);
  check(delta(ALLOCATIONS) == 0 && delta(REALLOCATIONS) == 0 && delta(FREES) == 0 && delta(BYTES) == 0);
"#;
    library(
        "counters",
        "pub fn plain(x: u64) -> u64 { wrapping_add(x, 1) }\n",
        true,
        "uint64_t vesper_counters_plain(uint64_t x);",
        body,
    );
}

/// An export ABI v3 library counts through the glue as well, and its free
/// words match the net live counter it already exports.
#[test]
fn an_export_abi_library_counts_frees_and_matches_its_live_counter() {
    let source = r#"// @export abi 3
pub fn make(n: u64) -> ChunkSeq[u64] {
    let mut v: ChunkSeq[u64] = ChunkSeq::new[u64]();
    for i in 0..n {
        v.push(i);
    }
    v
}

pub fn total(in v: ChunkSeq[u64]) -> u64 {
    let mut t: u64 = 0;
    for k in 0..v.len() {
        t = wrapping_add(t, v.try_get(k).unwrap_or(0));
    }
    t
}
"#;
    let declarations = "uint64_t vesper_counters_make(uint64_t n);\n\
        uint64_t vesper_counters_total(uint64_t s);\n\
        uint64_t vesper_counters_seq_free(uint64_t s);\n\
        int64_t vesper_counters_live_allocations(void);";
    let body = r#"
  int64_t start = vesper_counters_live_allocations();
  since();
  uint64_t s = vesper_counters_make(300);
  check(vesper_counters_total(s) == 44850);
  check(delta(ALLOCATIONS) == 2 && delta(FREES) == 0);
  check(vesper_counters_live_allocations() == start + 2);
  vesper_counters_seq_free(s);
  check(delta(FREES) == 2);
  check(vesper_counters_live_allocations() == start);
  check((int64_t)(delta(ALLOCATIONS) - delta(FREES)) == vesper_counters_live_allocations() - start);
"#;
    library("counters", source, true, declarations, body);
}

/// Win64 must address the exported counters directly inside the COFF object.
/// This path works on a non-Windows host without a Windows linker.
#[test]
fn windows_sequence_runtime_can_update_exported_counters() {
    const TARGET: &str = "x86_64-pc-windows-msvc";
    const COUNTERS: &[u8] = b"vesper_alloc_stats\0";
    let temp = Temp::new();
    let file = temp.0.join("counters.ves");
    let object = temp.0.join("counters.obj");
    fs::write(&file, KERNELS).unwrap();
    let out = support::vesper()
        .args(["build", "--lib", "--alloc-stats", "--target", TARGET])
        .arg(&file)
        .arg("-o")
        .arg(&object)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let bytes = fs::read(object).unwrap();
    assert!(bytes.windows(COUNTERS.len()).any(|name| name == COUNTERS));
}

/// The flag belongs to `build --lib`.
#[test]
fn the_flag_requires_a_library_build() {
    let temp = Temp::new();
    let file = temp.0.join("probe.ves");
    fs::write(&file, "pub fn main() -> u64 { 0 }\n").unwrap();
    let out = support::vesper()
        .arg("build")
        .arg("--alloc-stats")
        .arg(&file)
        .arg("-o")
        .arg(temp.0.join("probe"))
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("--alloc-stats requires build --lib"),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}
