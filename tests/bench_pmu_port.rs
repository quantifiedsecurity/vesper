//! Differential verification of `@vesper/bench-pmu` (`crates/vesper-bench-pmu/vesper/`):
//! event encodings, sysfs format bit-scattering, `sign_extend_pmc`,
//! `checked_delta`, Linux `perf_event` group-read decoding, and
//! `perf_event_mmap_page` seqlock reads.
mod std_io_support;

use std_io_support::{MODES, Temp, agree};
use vesper::{ffi_lowering, packages};

fn pmu_imports() -> ffi_lowering::Imports {
    let (triple, abi) = packages::vsys_target(None).expect("host target");
    let os = if cfg!(target_os = "linux") {
        "linux"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else {
        "windows"
    };
    let path = format!("crates/vesper-bench-pmu/vesper/perf-{os}.vsys");
    let text = std::fs::read_to_string(&path).expect("read perf .vsys");
    let text = text.replace("@TARGET@", triple).replace("@ABI@", abi);
    let mut imports = ffi_lowering::Imports::new();
    imports
        .add(&text, ffi_lowering::Handler::Direct)
        .expect("import perf .vsys");
    imports
}

fn check_pmu_driver(source: &str) -> ffi_lowering::ForeignChecked {
    let dir = Temp::new("bench-pmu-port");
    let pmu_pkg = std::fs::canonicalize("crates/vesper-bench-pmu/vesper").unwrap();
    let alloc_pkg = pmu_pkg.join("alloc");
    std::fs::create_dir_all(dir.path().join("src")).unwrap();
    std::fs::write(
        dir.path().join("Loom.toml"),
        format!(
            "[package]\nname = \"@test/bench-pmu-driver\"\nversion = \"0.1.0\"\nedition = \"2026\"\n\n[dependencies]\n\"@vesper/bench-pmu\" = {{ version = \"^0.1\", path = {:?} }}\n\"@vesper/bench-alloc\" = {{ version = \"^0.1\", path = {:?} }}\n",
            pmu_pkg, alloc_pkg
        ),
    )
    .unwrap();
    std::fs::write(dir.path().join("src/lib.ves"), source).unwrap();
    let assembled = packages::load(dir.path()).expect("load @test/bench-pmu-driver");
    assert!(
        assembled.ok(),
        "{:?} {:?}",
        assembled.diagnostics,
        assembled.manifest_errors
    );
    ffi_lowering::check_module(&assembled.module, &pmu_imports())
        .unwrap_or_else(|e| panic!("{e}: {:?}", e.diagnostics))
}

#[test]
fn generic_encodings_and_sysfs_format_scattering_match() {
    let src = r#"
use @vesper/bench-pmu::{generic_encoding, parse_format_spec, place_bits};

pub fn check_generic() -> u64 {
    let (ok0, t0, c0) = generic_encoding(0);
    let (ok1, t1, c1) = generic_encoding(1);
    let (ok2, t2, c2) = generic_encoding(2);
    let (ok3, t3, c3) = generic_encoding(3);
    let (ok4, _, _) = generic_encoding(99);
    if !ok0 || !ok1 || !ok2 || !ok3 || ok4 {
        return 0;
    }
    if t0 != 0 || c0 != 9 || t1 != 3 || c1 != 65536 || t2 != 3 || c2 != 65538 || t3 != 0 || c3 != 5 {
        return 0;
    }
    1
}

pub fn check_scatter() -> u64 {
    let spec = match parse_format_spec(in "config:0-3,8-11\n".as_bytes()) {
        Option::Some(s) => s,
        Option::None => return 0,
    };
    if spec.word != 0 {
        return 0;
    }
    let placed = match place_bits(in spec, 165) {
        Option::Some(v) => v,
        Option::None => return 0,
    };
    // 0xA5 = 0b1010_0101 -> low nibble 5 at bits 0..=3, high nibble 10 at bits 8..=11 -> 0xA05 = 2565
    if placed != 2565 {
        return 0;
    }
    // Overflow past 8 bits must fail
    match place_bits(in spec, 256) {
        Option::Some(_) => 0,
        Option::None => 1,
    }
}
"#;
    let checked = check_pmu_driver(src);
    assert_eq!(agree(&checked, "check_generic", &MODES), 1);
    assert_eq!(agree(&checked, "check_scatter", &MODES), 1);
}

#[test]
fn sign_extend_checked_delta_and_group_read_match() {
    let src = r#"
use @vesper/bench-pmu::{sign_extend_pmc, checked_delta, decode_group_read2, group_window, GroupRead};

fn sample(c: u64, i: u64, e: u64, r: u64) -> GroupRead {
    GroupRead { ok: true, count0: c, count1: i, time_enabled: e, time_running: r }
}

pub fn check_window() -> u64 {
    let first = sample(50, 70, 100, 90);
    let delta = group_window(first, sample(90, 95, 120, 110));
    if !delta.ok || delta.count0 != 40 || delta.count1 != 25
        || delta.time_enabled != 20 || delta.time_running != 20 {
        return 0;
    }
    if group_window(first, sample(90, 95, 120, 109)).ok
        || group_window(first, sample(50, 95, 120, 110)).ok
        || group_window(first, sample(90, 70, 120, 110)).ok
        || group_window(first, sample(49, 95, 120, 110)).ok
        || group_window(first, sample(90, 69, 120, 110)).ok
        || group_window(first, sample(90, 95, 100, 90)).ok {
        return 0;
    }
    1
}

fn push_u64_le(inout r#out: ChunkSeq[u8], v: u64) {
    for i in 0..8 {
        r#out.push(wrapping_u8(wrapping_shr_u64(v, wrapping_u32(wrapping_mul(i, 8)))));
    }
}

pub fn check_sign_and_delta() -> u64 {
    let neg = sign_extend_pmc(140737488355327, 47);
    if neg != -1 {
        return 0;
    }
    let pos = sign_extend_pmc(1234, 48);
    if pos != 1234 {
        return 0;
    }
    let ok = checked_delta(100, 350, 10, 60, 10, 60);
    if !ok.ok || ok.delta != 250 {
        return 0;
    }
    let mux = checked_delta(100, 350, 10, 60, 10, 59);
    let reg = checked_delta(400, 350, 10, 60, 10, 60);
    if mux.ok || reg.ok {
        return 0;
    }
    1
}

pub fn check_group_decode() -> u64 {
    let mut buf: ChunkSeq[u8] = ChunkSeq::new[u8]();
    push_u64_le(inout buf, 2);
    push_u64_le(inout buf, 500);
    push_u64_le(inout buf, 500);
    // Kernel returns id1 first, then id0
    push_u64_le(inout buf, 999);
    push_u64_le(inout buf, 22);
    push_u64_le(inout buf, 777);
    push_u64_le(inout buf, 11);
    let r = decode_group_read2(in buf.as_slice(), 11, 22);
    if !r.ok || r.count0 != 777 || r.count1 != 999 || r.time_enabled != 500 || r.time_running != 500 {
        return 0;
    }
    if accepts_pair(11, 11, 500, 500) || accepts_pair(0, 11, 500, 500)
        || accepts_pair(11, 0, 500, 500) || accepts_pair(11, 22, 499, 500)
        || !accepts_pair(11, 22, 0, 0) {
        return 0;
    }
    1
}

fn accepts_pair(a: u64, b: u64, enabled: u64, running: u64) -> bool {
    let mut bytes = ChunkSeq::new[u8]();
    push_u64_le(inout bytes, 2);
    push_u64_le(inout bytes, enabled);
    push_u64_le(inout bytes, running);
    push_u64_le(inout bytes, 0);
    push_u64_le(inout bytes, a);
    push_u64_le(inout bytes, 0);
    push_u64_le(inout bytes, b);
    decode_group_read2(in bytes.as_slice(), a, b).ok
}
"#;
    let checked = check_pmu_driver(src);
    assert_eq!(agree(&checked, "check_sign_and_delta", &MODES), 1);
    assert_eq!(agree(&checked, "check_group_decode", &MODES), 1);
    assert_eq!(agree(&checked, "check_window", &MODES), 1);
}

#[test]
fn perf_mmap_page_seqlock_reads_match() {
    let src = r#"
use @vesper/bench-pmu::{read_perf_page_once};

fn set_u32_le(inout b: ChunkSeq[u8], off: u64, v: u32) {
    for i in 0..4 {
        let byte = wrapping_u8(wrapping_shr_u64(widen_u64(v), wrapping_u32(wrapping_mul(i, 8))));
        let _ = b.try_set(wrapping_add(off, i), byte);
    }
}

fn set_u64_le(inout b: ChunkSeq[u8], off: u64, v: u64) {
    for i in 0..8 {
        let byte = wrapping_u8(wrapping_shr_u64(v, wrapping_u32(wrapping_mul(i, 8))));
        let _ = b.try_set(wrapping_add(off, i), byte);
    }
}

pub fn check_seqlock() -> u64 {
    let mut page: ChunkSeq[u8] = ChunkSeq::new[u8]();
    page.resize(64, 0);
    set_u32_le(inout page, 8, 2); // lock = 2
    set_u32_le(inout page, 12, 1); // index = 1
    set_u64_le(inout page, 16, 1000); // offset = 1000
    set_u64_le(inout page, 24, 500); // time_enabled
    set_u64_le(inout page, 32, 500); // time_running
    set_u64_le(inout page, 40, 4); // CAP_USER_RDPMC
    set_u32_le(inout page, 48, 48); // pmc_width = 48 (bytes 48..50)
    let r = read_perf_page_once(in page.as_slice(), 250, false);
    if r.status != 0 || r.count != 1250 || r.time_enabled != 500 || r.time_running != 500 {
        return 0;
    }
    set_u64_le(inout page, 40, 0); // clear CAP_USER_RDPMC
    let denied = read_perf_page_once(in page.as_slice(), 250, false);
    if denied.status != 1 {
        return 0;
    }
    1
}
"#;
    let checked = check_pmu_driver(src);
    assert_eq!(agree(&checked, "check_seqlock", &MODES), 1);
}

#[test]
fn sysfs_event_encoder_matches() {
    let src = r#"
use @vesper/bench-pmu::{format_table_new, format_table_add, encode_sysfs_event};

pub fn check_encode() -> u64 {
    let mut t = format_table_new();
    if !format_table_add(inout t, in "event".as_bytes(), in "config:0-7".as_bytes()) {
        return 0;
    }
    if !format_table_add(inout t, in "umask".as_bytes(), in "config:8-15".as_bytes()) {
        return 0;
    }
    if !format_table_add(inout t, in "edge".as_bytes(), in "config:18".as_bytes()) {
        return 0;
    }
    if !format_table_add(inout t, in "ldlat".as_bytes(), in "config1:0-15".as_bytes()) {
        return 0;
    }

    let (c0, c1) = match encode_sysfs_event(
        in "event=0x3c,umask=0x01,edge,ldlat=12".as_bytes(),
        in t
    ) {
        Option::Some(v) => v,
        Option::None => return 0,
    };
    // 0x3c | (0x01 << 8) | (1 << 18) = 60 + 256 + 262144 = 262460
    if c0 != 262460 || c1 != 12 {
        return 0;
    }
    // Unknown term must fail
    match encode_sysfs_event(in "bogus=1".as_bytes(), in t) {
        Option::Some(_) => 0,
        Option::None => 1,
    }
}
"#;
    let checked = check_pmu_driver(src);
    assert_eq!(agree(&checked, "check_encode", &MODES), 1);
}

#[cfg(target_os = "linux")]
#[test]
fn linux_perf_group_probe_or_unavailable() {
    if !std_io_support::jit_host() {
        return;
    }
    use std::ffi::c_void;
    unsafe extern "C" {
        fn syscall(nr: i64, ...) -> i64;
        fn ioctl(fd: i32, req: u64, ...) -> i32;
        fn read(fd: i32, buf: *mut c_void, count: usize) -> isize;
        fn close(fd: i32) -> i32;
        fn getpid() -> i32;
        fn mmap(
            addr: *mut c_void,
            len: usize,
            prot: i32,
            flags: i32,
            fd: i32,
            off: i64,
        ) -> *mut c_void;
        fn munmap(addr: *mut c_void, len: usize) -> i32;
    }
    let syms: Vec<(&'static str, *const u8)> = vec![
        ("syscall", syscall as *const u8),
        ("ioctl", ioctl as *const u8),
        ("read", read as *const u8),
        ("close", close as *const u8),
        ("getpid", getpid as *const u8),
        ("mmap", mmap as *const u8),
        ("munmap", munmap as *const u8),
    ];
    let sys_nr: i64 = if cfg!(target_arch = "x86_64") {
        298
    } else {
        241
    };
    let src = format!(
        r#"
use @vesper/bench-pmu::{{perf_group_open, perf_begin_window, perf_end_window, perf_group_close}};

pub fn probe_group() -> u64 eff [Ffi[PerfSys]] {{
    match perf_group_open({sys_nr}) {{
        Option::None => 1,
        Option::Some(g) => {{
            let before = perf_begin_window(in g);
            if !before.ok {{
                perf_group_close(g);
                return 1;
            }}
            let mut sum: u64 = 0;
            for i in 0..1000 {{
                sum = wrapping_add(sum, i);
            }}
            let r = perf_end_window(in g, before);
            perf_group_close(g);
            if r.ok && sum > 0 {{ 2 }} else {{ 1 }}
        }}
    }}
}}
"#
    );
    let checked = check_pmu_driver(&src);
    let got = std_io_support::word(&checked.jit("probe_group", &syms).unwrap());
    const UNAVAILABLE: u64 = 1;
    const MEASURED: u64 = 2;
    match got {
        UNAVAILABLE => eprintln!("Linux hardware counters unavailable"),
        MEASURED => eprintln!("Linux hardware counters measured a fully scheduled window"),
        _ => panic!("unexpected probe result {got}"),
    }
}

/// Differential over monotone samples, including nonzero starting values.
/// Timing and the OS allocator vary, so compare the counts directly.
#[test]
fn measuring_thread_deltas_match_checked_rust_arithmetic() {
    use std::fmt::Write;
    let mut driver = String::from(
        r#"
use @vesper/bench-alloc::{AllocationCounts, allocation_delta, zero_allocation};

fn counts(a: u64, r: u64, d: u64, b: u64) -> AllocationCounts {
    AllocationCounts { allocations: a, reallocations: r, deallocations: d, bytes: b }
}

fn verify(start: AllocationCounts, end: AllocationCounts, expected: AllocationCounts, zero: bool) -> bool {
    match allocation_delta(start, end) {
        Result::Err(_) => false,
        Result::Ok(c) => c.allocations == expected.allocations && c.reallocations == expected.reallocations
            && c.deallocations == expected.deallocations && c.bytes == expected.bytes
            && zero_allocation(c) == zero,
    }
}

pub fn compare_counts() -> u64 {
"#,
    );
    for base in [0u64, 1, 1 << 40, u64::MAX - 512] {
        for [a, r, d, b] in [
            [0, 0, 0, 0],
            [0, 0, 1, 0],
            [0, 1, 0, 128],
            [1, 0, 1, 64],
            [16, 8, 16, 512],
        ] {
            let [alloc, realloc, dealloc, bytes] =
                [a, r, d, b].map(|n| base.checked_add(n).unwrap());
            let zero = alloc == base && realloc == base;
            writeln!(driver, "    if !verify(counts({base},{base},{base},{base}), counts({alloc},{realloc},{dealloc},{bytes}), counts({a},{r},{d},{b}), {zero}) {{ return 0; }}").unwrap();
        }
    }
    driver.push_str("    1\n}\n");
    let checked = check_pmu_driver(&driver);
    assert_eq!(agree(&checked, "compare_counts", &MODES), 1);
}
