//! `@vesper-std/cpu`: CPU instructions Cranelift has no instruction for,
//! emitted by the native backend as leaf functions of machine code.
//!
//! * An executable for the host holds each instruction's code, and runs the
//!   reads that every common system enables in user space: the time-stamp
//!   counter and (where CPUID reports it) RDRAND on x86_64, and the generic
//!   timer on AArch64. The performance counter reads (RDPMC, PMCCNTR_EL0,
//!   PMXEVCNTR_EL0) trap unless the operating system grants them, so they
//!   are only compiled.
//! * A function of the other architecture is a compile error.
//! * The evaluator refuses CPU instructions by name.
//!
//! Objects for the other architecture and for Windows are not checked here:
//! `vesper emit --emit object` refuses packages with `.vsys` imports, and
//! linking for a target needs that target's linker.
mod support;

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicU64, Ordering},
};

static NEXT: AtomicU64 = AtomicU64::new(0);

const X86_TARGET: &str = "x86_64-unknown-linux-gnu";
const AARCH64_TARGET: &str = "aarch64-unknown-linux-gnu";
const AARCH64_DARWIN_TARGET: &str = "aarch64-apple-darwin";

/// CPUID leaf 0 as the driver's `vendor` returns it: the highest basic leaf in
/// the low word, and 1 in the word above when the vendor string is nonzero.
const VENDOR_SHIFT: u32 = 32;
const LOW_WORD: u64 = 0xffff_ffff;
/// RDRAND tries and the bonus for two different words (see `rand` below).
const RDRAND_TRIES: u64 = 16;
const RDRAND_DIFFER: u64 = 100;

/// The machine code of each x86_64 function (src/ffi_lowering/cpu.rs).
const CPUID: [u8; 31] = [
    0x49, 0x89, 0xd0, 0x49, 0x89, 0xd9, 0x89, 0xf8, 0x89, 0xf1, 0x0f, 0xa2, 0x41, 0x89, 0x00, 0x41,
    0x89, 0x58, 0x04, 0x41, 0x89, 0x48, 0x08, 0x41, 0x89, 0x50, 0x0c, 0x4c, 0x89, 0xcb, 0xc3,
];
const RDTSC: [u8; 13] = [
    0x0f, 0xae, 0xe8, 0x0f, 0x31, 0x48, 0xc1, 0xe2, 0x20, 0x48, 0x09, 0xd0, 0xc3,
];
const RDPMC: [u8; 18] = [
    0x89, 0xf9, 0x0f, 0xae, 0xe8, 0x0f, 0x33, 0x0f, 0xae, 0xe8, 0x48, 0xc1, 0xe2, 0x20, 0x48, 0x09,
    0xd0, 0xc3,
];
const RDRAND64: [u8; 14] = [
    0x48, 0x0f, 0xc7, 0xf0, 0x0f, 0x92, 0xc1, 0x48, 0x89, 0x07, 0x0f, 0xb6, 0xc1, 0xc3,
];

/// The AArch64 instruction words of each function (little-endian, with `ret`).
const ISB: u32 = 0xd503_3fdf;
const RET: u32 = 0xd65f_03c0;
const MRS_CNTVCT: u32 = 0xd53b_e040;
const MRS_PMCCNTR: u32 = 0xd53b_9d00;
const CMP_W0_31: u32 = 0x7100_7c1f;
const B_HS_OOB: u32 = 0x5400_0082;
const ADR_X1_TABLE: u32 = 0x1000_00a1;
const ADD_X1_X1_W0_UXTW_4: u32 = 0x8b20_5021;
const BR_X1: u32 = 0xd61f_0020;
const MOVZ_X0_0: u32 = 0xd280_0000;
const PMEVCNTR_COUNT: u32 = 31;
const MRS_PMEVCNTR_BASE: u32 = 0xd53b_e800;
const PMEVCNTR_CRM_GROUP_SHIFT: u32 = 3;
const PMEVCNTR_CRM_FIELD_SHIFT: u32 = 8;
const PMEVCNTR_OP2_MASK: u32 = 7;
const PMEVCNTR_OP2_SHIFT: u32 = 5;
const PMEVCNTR_PROLOGUE_LEN: usize = 7;
const PMEVCNTR_ENTRY_INSNS: usize = 4;
const PMEVCNTR_TABLE_BYTES: usize =
    (PMEVCNTR_PROLOGUE_LEN + (PMEVCNTR_COUNT as usize) * PMEVCNTR_ENTRY_INSNS) * 4;
const MRS_RNDR_X1: u32 = 0xd53b_2401;
const STR_X1_X0: u32 = 0xf900_0001;
const CSET_W0_NE: u32 = 0x1a9f_07e0;

fn words(ws: &[u32]) -> Vec<u8> {
    ws.iter().flat_map(|w| w.to_le_bytes()).collect()
}

fn pmevcntr_words() -> Vec<u32> {
    let mut insns = vec![
        CMP_W0_31,
        B_HS_OOB,
        ADR_X1_TABLE,
        ADD_X1_X1_W0_UXTW_4,
        BR_X1,
        MOVZ_X0_0,
        RET,
    ];
    for n in 0..PMEVCNTR_COUNT {
        let crm_group = (n >> PMEVCNTR_CRM_GROUP_SHIFT) << PMEVCNTR_CRM_FIELD_SHIFT;
        let op2 = (n & PMEVCNTR_OP2_MASK) << PMEVCNTR_OP2_SHIFT;
        insns.push(ISB);
        insns.push(MRS_PMEVCNTR_BASE | crm_group | op2);
        insns.push(ISB);
        insns.push(RET);
    }
    insns
}

fn pmevcntr_table() -> Vec<u8> {
    words(&pmevcntr_words())
}

struct Temp(PathBuf);

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A driver package over `@vesper-std/cpu` whose `src/main.ves` is `source`.
fn driver(source: &str) -> Temp {
    let dir = std::env::temp_dir().join(format!(
        "vesper-std-cpu-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("src")).unwrap();
    let cpu = support::repo_root()
        .join("packages/vesper-std/cpu")
        .display()
        .to_string()
        .replace('\\', "/");
    fs::write(
        dir.join("Loom.toml"),
        format!(
            "[package]\nname = \"@local/std-cpu-driver\"\nversion = \"0.1.0\"\nedition = \"2026\"\n\
             capability_ceiling = [\"Fail\", \"Alloc\", \"Ffi[StdCpu]\"]\n\n\
             [dependencies]\n\"@vesper-std/cpu\" = {{ version = \"^0.1\", path = \"{cpu}\" }}\n"
        ),
    )
    .unwrap();
    fs::write(dir.join("src/main.ves"), source).unwrap();
    Temp(dir)
}

fn links_executables() -> bool {
    cfg!(unix)
        && Command::new("cc")
            .arg("--version")
            .output()
            .is_ok_and(|o| o.status.success())
}

/// Builds the driver for `target` (the host when `None`) into `dir/driver`.
fn build(dir: &Path, target: Option<&str>) -> std::process::Output {
    let mut command = support::vesper();
    command
        .arg("build")
        .arg(dir)
        .arg("-o")
        .arg(dir.join("driver"));
    if let Some(target) = target {
        command.args(["--target", target]);
    }
    command.output().unwrap()
}

fn shown(out: &std::process::Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

/// Whether `code` occurs in `bytes`.
fn holds(bytes: &[u8], code: &[u8]) -> bool {
    bytes.windows(code.len()).any(|w| w == code)
}

const X86: &str = r#"use @vesper-std/cpu::{x86_cpuid, x86_has_rdrand, x86_rdtsc, x86_rdpmc, x86_rdrand64};

// CPUID leaf 0: the highest basic leaf in the low word, and 1 << 32 when
// the vendor string's words are nonzero.
pub fn vendor() -> u64 eff [Ffi[StdCpu]] {
    let (max, b, c, d) = x86_cpuid(0, 0);
    let named: u64 = if b != 0 && c != 0 && d != 0 { 4294967296 } else { 0 };
    wrapping_add(widen_u64(max), named)
}

// 1 when CPUID reports RDRAND.
pub fn has_rdrand() -> u64 eff [Ffi[StdCpu]] {
    if x86_has_rdrand() { 1 } else { 0 }
}

// 1 when two time-stamp reads are nonzero and do not go backwards.
pub fn tsc() -> u64 eff [Ffi[StdCpu]] {
    let a = x86_rdtsc();
    let b = x86_rdtsc();
    if a != 0 && b >= a { 1 } else { 0 }
}

// How many of 16 RDRAND tries gave a word, plus 100 when two words differ.
pub fn rand() -> u64 eff [Ffi[StdCpu]] {
    let mut got: u64 = 0;
    let mut first: u64 = 0;
    let mut differ: u64 = 0;
    for i in 0..16 {
        match x86_rdrand64() {
            Option::Some(v) => {
                if got == 0 {
                    first = v;
                } else if v != first {
                    differ = 100;
                }
                got = wrapping_add(got, 1);
            },
            Option::None => {},
        }
    }
    wrapping_add(got, differ)
}

// Compiled, never run: RDPMC traps without CR4.PCE.
pub fn counter(index: u32) -> u64 eff [Ffi[StdCpu]] {
    x86_rdpmc(index)
}

pub fn main() -> u64 eff [Ffi[StdCpu]] {
    wrapping_add(wrapping_add(tsc(), vendor()), wrapping_add(rand(), counter(0)))
}
"#;

const AARCH64: &str = r#"use @vesper-std/cpu::{aarch64_cntvct, aarch64_pmccntr, aarch64_pmevcntr, aarch64_rndr};

// 1 when two generic-timer reads do not go backwards.
pub fn timer() -> u64 eff [Ffi[StdCpu]] {
    let a = aarch64_cntvct();
    let b = aarch64_cntvct();
    if b >= a { 1 } else { 0 }
}

// Compiled, never run: these trap without PMUSERENR_EL0 or FEAT_RNG.
pub fn counters() -> u64 eff [Ffi[StdCpu]] {
    let r = match aarch64_rndr() {
        Option::Some(v) => v,
        Option::None => 0,
    };
    wrapping_add(wrapping_add(aarch64_pmccntr(), aarch64_pmevcntr(3)), r)
}

pub fn main() -> u64 eff [Ffi[StdCpu]] {
    wrapping_add(timer(), counters())
}
"#;

/// The x86_64 driver without its `main` (which reads a counter that traps).
fn x86_functions() -> &'static str {
    &X86[..X86.find("pub fn main()").unwrap()]
}

/// The AArch64 driver without its `main`.
fn aarch64_functions() -> &'static str {
    &AARCH64[..AARCH64.find("pub fn main()").unwrap()]
}

#[test]
fn an_executable_holds_each_instruction() {
    if !links_executables() {
        return;
    }
    if cfg!(target_arch = "x86_64") {
        let dir = driver(X86);
        let built = build(&dir.0, None);
        assert!(built.status.success(), "{}", shown(&built));
        let bytes = fs::read(dir.0.join("driver")).unwrap();
        for (symbol, code) in [
            ("vstd_cpu_cpuid", CPUID.to_vec()),
            ("vstd_cpu_rdtsc", RDTSC.to_vec()),
            ("vstd_cpu_rdpmc", RDPMC.to_vec()),
            ("vstd_cpu_rdrand64", RDRAND64.to_vec()),
        ] {
            assert!(holds(&bytes, &code), "{symbol} is not in the executable");
        }
    } else if cfg!(target_arch = "aarch64") {
        let dir = driver(AARCH64);
        let built = build(&dir.0, None);
        assert!(built.status.success(), "{}", shown(&built));
        let bytes = fs::read(dir.0.join("driver")).unwrap();
        for (symbol, code) in [
            ("vstd_cpu_cntvct", words(&[ISB, MRS_CNTVCT, RET])),
            ("vstd_cpu_pmccntr", words(&[ISB, MRS_PMCCNTR, ISB, RET])),
            ("vstd_cpu_pmevcntr", pmevcntr_table()),
            (
                "vstd_cpu_rndr",
                words(&[MRS_RNDR_X1, STR_X1_X0, CSET_W0_NE, RET]),
            ),
        ] {
            assert!(holds(&bytes, &code), "{symbol} is not in the executable");
        }
    }
}

#[test]
fn the_other_architecture_does_not_compile() {
    let dir = driver(X86);
    for target in [AARCH64_TARGET, AARCH64_DARWIN_TARGET] {
        let out = build(&dir.0, Some(target));
        assert!(!out.status.success(), "{target}: {}", shown(&out));
        assert!(
            shown(&out).contains("x86_64 instruction"),
            "{target}: {}",
            shown(&out)
        );
    }
    let dir = driver(AARCH64);
    let out = build(&dir.0, Some(X86_TARGET));
    assert!(!out.status.success(), "{}", shown(&out));
    assert!(
        shown(&out).contains("aarch64 instruction"),
        "{}",
        shown(&out)
    );
}

#[test]
fn an_executable_runs_the_unprivileged_reads() {
    if !links_executables() {
        return;
    }
    if cfg!(target_arch = "x86_64") {
        // 1 when `tsc` read 1, 2 when CPUID leaf 0 does not name a vendor,
        // 3 when `has_rdrand` disagrees with the host, 4 when RDRAND (run only
        // where CPUID reports it, since it is an invalid opcode otherwise)
        // gave fewer than half its tries or never two different words.
        #[cfg(target_arch = "x86_64")]
        let rdrand = std::arch::is_x86_feature_detected!("rdrand");
        // The macro exists only on x86 targets; this branch runs only on one.
        #[cfg(not(target_arch = "x86_64"))]
        let rdrand = false;
        let main = format!(
            "pub fn main() -> u64 eff [Ffi[StdCpu]] {{\n    \
             if tsc() != 1 {{\n        return 1;\n    }}\n    \
             let v = vendor();\n    \
             if v >> {VENDOR_SHIFT} != 1 || v & {LOW_WORD} < 1 {{\n        return 2;\n    }}\n    \
             if has_rdrand() != {} {{\n        return 3;\n    }}\n    \
             if {rdrand} && rand() < {} {{\n        return 4;\n    }}\n    0\n}}\n",
            u64::from(rdrand),
            RDRAND_DIFFER + RDRAND_TRIES / 2
        );
        let dir = driver(&(x86_functions().to_string() + &main));
        let built = build(&dir.0, None);
        assert!(built.status.success(), "{}", shown(&built));
        let ran = Command::new(dir.0.join("driver")).output().unwrap();
        assert_eq!(
            ran.status.code(),
            Some(0),
            "the first failing read is the exit status"
        );
    } else if cfg!(target_arch = "aarch64") {
        let main =
            "pub fn main() -> u64 eff [Ffi[StdCpu]] {\n    if timer() == 1 { 0 } else { 1 }\n}\n";
        let dir = driver(&(aarch64_functions().to_string() + main));
        let built = build(&dir.0, None);
        assert!(built.status.success(), "{}", shown(&built));
        let ran = Command::new(dir.0.join("driver")).output().unwrap();
        assert_eq!(ran.status.code(), Some(0), "cntvct went backwards");
    }
}

#[test]
// Declined until the engine lands (#2922); remove this mark then.
#[should_panic(expected = "not yet in the Rust-free vesper (#2922)")]
fn the_evaluator_refuses_cpu_instructions() {
    let source = if cfg!(target_arch = "aarch64") {
        AARCH64
    } else {
        X86
    };
    let dir = driver(source);
    let out = support::vesper().arg("run").arg(&dir.0).output().unwrap();
    assert!(!out.status.success(), "{}", shown(&out));
    assert!(shown(&out).contains("CPU instruction"), "{}", shown(&out));
}

#[test]
fn pmevcntr_jump_table_emits_all_entries() {
    let table = pmevcntr_table();
    assert_eq!(table.len(), PMEVCNTR_TABLE_BYTES);
    let insns = pmevcntr_words();
    assert_eq!(insns.len(), 131);
    assert_eq!(insns[0], 0x7100_7c1f); // cmp w0, #31
    assert_eq!(insns[1], 0x5400_0082); // b.hs .oob (+16 bytes / +4 insns)
    assert_eq!(insns[2], 0x1000_00a1); // adr x1, .table (+20 bytes)
    assert_eq!(insns[3], 0x8b20_5021); // add x1, x1, w0, uxtw #4
    assert_eq!(insns[4], 0xd61f_0020); // br x1
    assert_eq!(insns[5], 0xd280_0000); // .oob: movz x0, #0
    assert_eq!(insns[6], 0xd65f_03c0); // ret
    let spot_checks: &[(usize, u32)] = &[
        (0, 0xd53b_e800),
        (7, 0xd53b_e8e0),
        (8, 0xd53b_e900),
        (15, 0xd53b_e9e0),
        (16, 0xd53b_ea00),
        (23, 0xd53b_eae0),
        (24, 0xd53b_eb00),
        (30, 0xd53b_ebc0),
    ];
    for &(n, expected_mrs) in spot_checks {
        let base = PMEVCNTR_PROLOGUE_LEN + n * PMEVCNTR_ENTRY_INSNS;
        assert_eq!(insns[base], ISB, "entry {n} leading isb");
        assert_eq!(insns[base + 1], expected_mrs, "entry {n} mrs");
        assert_eq!(insns[base + 2], ISB, "entry {n} trailing isb");
        assert_eq!(insns[base + 3], RET, "entry {n} ret");
    }

    if !links_executables() {
        return;
    }

    // Build and run a tiny driver directly over `@vesper/ffi-lowering` so this
    // verifies the modified `cpu.ves` emitter on any host architecture (e.g. x86_64).
    let dir = std::env::temp_dir().join(format!(
        "vesper-pmevcntr-check-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("src")).unwrap();
    let lowering = support::repo_root()
        .join("packages/vesper-ffi-lowering")
        .display()
        .to_string()
        .replace('\\', "/");
    fs::write(
        dir.join("Loom.toml"),
        format!(
            "[package]\nname = \"@local/pmevcntr-check\"\nversion = \"0.1.0\"\nedition = \"2026\"\n\
             capability_ceiling = [\"Fail\", \"Alloc\"]\n\n\
             [dependencies]\n\"@vesper/ffi-lowering\" = {{ version = \"^0.1\", path = \"{lowering}\" }}\n"
        ),
    )
    .unwrap();
    let expected_list = table
        .iter()
        .map(u8::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    let source = format!(
        "use @vesper/ffi-lowering::{{ffi_cpu_code}};\n\n\
         pub fn main() -> u64 {{\n    \
             let expected: [u64; {PMEVCNTR_TABLE_BYTES}] = [{expected_list}];\n    \
             let words = ffi_cpu_code(\"\\u{{1}}\\u{{7}}aarch64vstd_cpu_pmevcntr\");\n    \
             if words.try_get(0).unwrap_or(99) != 1 {{ return 1; }}\n    \
             if words.try_get(1).unwrap_or(0) != {PMEVCNTR_TABLE_BYTES} {{ return 2; }}\n    \
             if words.len() != {} {{ return 3; }}\n    \
             for i in 0..{PMEVCNTR_TABLE_BYTES} {{\n        \
                 let got = words.try_get(i +% 2).unwrap_or(999);\n        \
                 if got != expected[i] {{ return 100 +% i; }}\n    \
             }}\n    \
             if words.try_get({} ).unwrap_or(99) != 0 {{ return 4; }}\n    \
             0\n\
         }}\n",
        PMEVCNTR_TABLE_BYTES + 3,
        PMEVCNTR_TABLE_BYTES + 2,
    );
    fs::write(dir.join("src/main.ves"), source).unwrap();
    let temp = Temp(dir);
    let built = build(&temp.0, None);
    assert!(built.status.success(), "{}", shown(&built));
    let ran = Command::new(temp.0.join("driver")).output().unwrap();
    assert_eq!(
        ran.status.code(),
        Some(0),
        "pmevcntr emitter mismatch: exit {:?}, stderr={}",
        ran.status.code(),
        String::from_utf8_lossy(&ran.stderr)
    );
}
