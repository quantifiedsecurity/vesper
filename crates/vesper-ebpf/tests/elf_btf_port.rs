//! The Vesper `.maps` BTF writer against the Rust writer it replaced, byte
//! for byte: random map sets with repeated values (shared pointer types),
//! ring buffers, flags, repeated and empty names. L5 lane (#3915).

mod common;

use common::Rng;
use vesper_ebpf::elf::{
    maps_btf_reference, maps_btf_vesper as maps_btf, parse_maps_btf_reference,
    parse_maps_btf_vesper as parse_maps_btf,
};
use vesper_ebpf::program::{MapDef, MapKind};

const CASES: u64 = 4_000;
const MAX_MAPS: u64 = 6;
const KINDS: [MapKind; 7] = [
    MapKind::Hash,
    MapKind::Array,
    MapKind::PerCpuHash,
    MapKind::PerCpuArray,
    MapKind::LruHash,
    MapKind::RingBuf,
    MapKind::ProgArray,
];
/// Small pools so values and names repeat across maps.
const SIZES: [u32; 5] = [0, 4, 8, 16, 65_536];
const NAMES: [&str; 5] = ["", "events", "counts", "int", "type"];

fn random_map(rng: &mut Rng) -> MapDef {
    MapDef {
        name: rng.pick(&NAMES).to_owned(),
        kind: rng.pick(&KINDS),
        key_size: rng.pick(&SIZES),
        value_size: rng.pick(&SIZES),
        max_entries: rng.pick(&SIZES),
        flags: if rng.chance(30) { rng.pick(&SIZES) } else { 0 },
    }
}

#[test]
fn maps_btf_matches_the_rust_writer() {
    let mut rng = Rng(0x51ce_b7f0);
    for case in 0..CASES {
        let maps: Vec<MapDef> = (0..rng.below(MAX_MAPS + 1))
            .map(|_| random_map(&mut rng))
            .collect();
        assert_eq!(
            maps_btf(&maps),
            maps_btf_reference(&maps),
            "case {case}: {maps:?}"
        );
    }
}

/// Interleaved (ABBA) timing of the two writers on a three-map set; run
/// with `--release -- --ignored --nocapture`.
#[test]
#[ignore]
fn maps_btf_abba() {
    const EPOCHS: usize = 30;
    const ITERS: usize = 20_000;
    let maps = vec![
        MapDef {
            name: "syn_counts".into(),
            kind: MapKind::PerCpuHash,
            key_size: 4,
            value_size: 8,
            max_entries: 65_536,
            flags: 0,
        },
        MapDef {
            name: "syn_alerts".into(),
            kind: MapKind::RingBuf,
            key_size: 0,
            value_size: 0,
            max_entries: 4096,
            flags: 0,
        },
        MapDef {
            name: "cfg".into(),
            kind: MapKind::Array,
            key_size: 4,
            value_size: 16,
            max_entries: 8,
            flags: 1,
        },
    ];
    let time = |f: &dyn Fn()| {
        let t = std::time::Instant::now();
        for _ in 0..ITERS {
            f();
        }
        t.elapsed().as_secs_f64()
    };
    let port = || {
        std::hint::black_box(maps_btf(std::hint::black_box(&maps)));
    };
    let rust = || {
        std::hint::black_box(maps_btf_reference(std::hint::black_box(&maps)));
    };
    let mut ratios = Vec::new();
    for _ in 0..EPOCHS {
        let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
        ratios.push((a1 + a2) / (b1 + b2));
    }
    ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
    println!(
        "maps_btf port/rust median {:.2}x [{:.2}, {:.2}]",
        ratios[EPOCHS / 2],
        ratios[0],
        ratios[EPOCHS - 1]
    );
}

#[test]
fn parse_maps_btf_matches_the_rust_parser() {
    let mut rng = Rng(0x51ce_b7f1);
    for case in 0..500 {
        let maps: Vec<MapDef> = (0..rng.below(MAX_MAPS + 1))
            .map(|_| random_map(&mut rng))
            .collect();
        let (btf, _, _) = maps_btf(&maps);
        assert_eq!(
            parse_maps_btf(&btf),
            parse_maps_btf_reference(&btf),
            "case {case}"
        );
        if case < 20 {
            for cut in 0..btf.len() {
                assert_eq!(
                    parse_maps_btf(&btf[..cut]).is_ok(),
                    parse_maps_btf_reference(&btf[..cut]).is_ok(),
                    "case {case} cut={cut}"
                );
            }
            if !btf.is_empty() {
                let mut bad = btf.clone();
                bad[0] ^= 1;
                assert_eq!(
                    parse_maps_btf(&bad).is_ok(),
                    parse_maps_btf_reference(&bad).is_ok()
                );
            }
        }
    }
}

#[test]
#[ignore = "ABBA benchmark"]
fn parse_maps_btf_abba() {
    const ITERS: usize = 500;
    const EPOCHS: usize = 15;
    let maps = vec![
        MapDef {
            name: "events".into(),
            kind: MapKind::RingBuf,
            key_size: 0,
            value_size: 0,
            max_entries: 4096,
            flags: 0,
        },
        MapDef {
            name: "counts".into(),
            kind: MapKind::Hash,
            key_size: 8,
            value_size: 16,
            max_entries: 1024,
            flags: 0,
        },
        MapDef {
            name: "arr".into(),
            kind: MapKind::Array,
            key_size: 4,
            value_size: 16,
            max_entries: 8,
            flags: 1,
        },
    ];
    let (btf, _, _) = maps_btf(&maps);
    let time = |f: &dyn Fn()| {
        let t = std::time::Instant::now();
        for _ in 0..ITERS {
            f();
        }
        t.elapsed().as_secs_f64()
    };
    let port = || {
        std::hint::black_box(parse_maps_btf(std::hint::black_box(&btf)).unwrap());
    };
    let rust = || {
        std::hint::black_box(parse_maps_btf_reference(std::hint::black_box(&btf)).unwrap());
    };
    let mut ratios = Vec::new();
    for _ in 0..EPOCHS {
        let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
        ratios.push((a1 + a2) / (b1 + b2));
    }
    ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
    println!(
        "parse_maps_btf port/rust median {:.2}x [{:.2}, {:.2}]",
        ratios[EPOCHS / 2],
        ratios[0],
        ratios[EPOCHS - 1]
    );
}

#[test]
fn subprog_starts_matches_the_rust_reference() {
    use vesper_ebpf::btf::{subprog_starts, subprog_starts_reference};
    use vesper_ebpf::insn::RawInsn;
    use vesper_ebpf::program::{Program, ProgramType};

    let insns = vec![
        RawInsn::new(0x85, 0, 1, 0, 3),  // call +3 -> pc 4
        RawInsn::new(0x18, 1, 4, 0, 4),  // ld_imm64 func +4 -> pc 6
        RawInsn::new(0x00, 0, 0, 0, 0),  // ld_imm64 hi
        RawInsn::new(0x95, 0, 0, 0, 0),  // exit
        RawInsn::new(0x85, 0, 1, 0, 1),  // call +1 -> pc 6 (dup)
        RawInsn::new(0x95, 0, 0, 0, 0),  // exit
        RawInsn::new(0x85, 0, 1, 0, -3), // call -3 -> pc 4 (backward)
        RawInsn::new(0x85, 0, 1, 0, 99), // out of bounds (ignored)
        RawInsn::new(0x95, 0, 0, 0, 0),  // exit
    ];
    let prog = Program {
        name: "test".into(),
        prog_type: ProgramType::Xdp,
        insns,
        maps: vec![],
        map_relocs: vec![],
        functions: vec![],
        kfuncs: vec![],
        core_relos: vec![],
        lines: vec![],
        license: "GPL".into(),
        attach: String::new(),
    };
    assert_eq!(subprog_starts(&prog), subprog_starts_reference(&prog));
}

#[test]
#[ignore = "ABBA benchmark"]
fn subprog_starts_abba() {
    use vesper_ebpf::btf::{subprog_starts, subprog_starts_reference};
    use vesper_ebpf::insn::RawInsn;
    use vesper_ebpf::program::{Program, ProgramType};

    const ITERS: usize = 500;
    const EPOCHS: usize = 15;
    let insns = vec![
        RawInsn::new(0x85, 0, 1, 0, 3),
        RawInsn::new(0x18, 1, 4, 0, 4),
        RawInsn::new(0x00, 0, 0, 0, 0),
        RawInsn::new(0x95, 0, 0, 0, 0),
        RawInsn::new(0x85, 0, 1, 0, 1),
        RawInsn::new(0x95, 0, 0, 0, 0),
        RawInsn::new(0x85, 0, 1, 0, -3),
        RawInsn::new(0x95, 0, 0, 0, 0),
    ];
    let prog = Program {
        name: "test".into(),
        prog_type: ProgramType::Xdp,
        insns,
        maps: vec![],
        map_relocs: vec![],
        functions: vec![],
        kfuncs: vec![],
        core_relos: vec![],
        lines: vec![],
        license: "GPL".into(),
        attach: String::new(),
    };
    let time = |f: &dyn Fn()| {
        let t = std::time::Instant::now();
        for _ in 0..ITERS {
            f();
        }
        t.elapsed().as_secs_f64()
    };
    let port = || {
        std::hint::black_box(subprog_starts(std::hint::black_box(&prog)));
    };
    let rust = || {
        std::hint::black_box(subprog_starts_reference(std::hint::black_box(&prog)));
    };
    let mut ratios = Vec::new();
    for _ in 0..EPOCHS {
        let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
        ratios.push((a1 + a2) / (b1 + b2));
    }
    ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
    println!(
        "subprog_starts port/rust median {:.2}x [{:.2}, {:.2}]",
        ratios[EPOCHS / 2],
        ratios[0],
        ratios[EPOCHS - 1]
    );
}

#[test]
fn btf_ext_build_matches_the_rust_encoder() {
    use vesper_ebpf::btf_ext::{build_ext, build_ext_reference};

    let mut rng = Rng(0xbee7_e470);
    for case in 0..200 {
        let sec = rng.next() as u32;
        let nf = rng.below(6);
        let nl = rng.below(12);
        let nc = rng.below(8);
        let mut gen_recs = |n: usize| -> Vec<[u32; 4]> {
            (0..n)
                .map(|_| {
                    [
                        rng.next() as u32,
                        rng.next() as u32,
                        rng.next() as u32,
                        rng.next() as u32,
                    ]
                })
                .collect()
        };
        let fi = gen_recs(nf as usize);
        let lines = gen_recs(nl as usize);
        let core = gen_recs(nc as usize);
        assert_eq!(
            build_ext(sec, &fi, &lines, &core),
            build_ext_reference(sec, &fi, &lines, &core),
            "case {case}"
        );
    }
    assert_eq!(
        build_ext(1, &[], &[], &[]),
        build_ext_reference(1, &[], &[], &[])
    );
}

#[test]
#[ignore = "ABBA benchmark"]
fn btf_ext_build_abba() {
    use vesper_ebpf::btf_ext::{build_ext, build_ext_reference};

    const ITERS: usize = 500;
    const EPOCHS: usize = 15;
    let sec = 7u32;
    let fi = vec![[0, 3, 0, 0], [32, 5, 0, 0]];
    let lines = vec![[0, 10, 12, 1025], [8, 10, 14, 2049], [32, 10, 20, 3077]];
    let core = vec![[16, 4, 18, 0], [40, 6, 22, 1]];
    let time = |f: &dyn Fn()| {
        let t = std::time::Instant::now();
        for _ in 0..ITERS {
            f();
        }
        t.elapsed().as_secs_f64()
    };
    let port = || {
        std::hint::black_box(build_ext(
            std::hint::black_box(sec),
            std::hint::black_box(&fi),
            std::hint::black_box(&lines),
            std::hint::black_box(&core),
        ));
    };
    let rust = || {
        std::hint::black_box(build_ext_reference(
            std::hint::black_box(sec),
            std::hint::black_box(&fi),
            std::hint::black_box(&lines),
            std::hint::black_box(&core),
        ));
    };
    let mut ratios = Vec::new();
    for _ in 0..EPOCHS {
        let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
        ratios.push((a1 + a2) / (b1 + b2));
    }
    ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
    println!(
        "btf_ext::build_ext port/rust median {:.2}x [{:.2}, {:.2}]",
        ratios[EPOCHS / 2],
        ratios[0],
        ratios[EPOCHS - 1]
    );
}

#[test]
fn btf_c_identifier_and_func_info_bytes_match_rust() {
    use vesper_ebpf::btf::{FuncInfo, c_identifier, c_identifier_reference};

    let cases = [
        "",
        "0abc",
        "9",
        "_valid_123",
        "prog-name.v1/test",
        "café_0",
        "αβγ",
        "123-α-test",
    ];
    for s in cases {
        assert_eq!(c_identifier(s), c_identifier_reference(s), "input={s:?}");
    }

    let mut rng = Rng(0xc1de_f00c);
    for case in 0..100 {
        let n = rng.below(12) as usize;
        let infos: Vec<FuncInfo> = (0..n)
            .map(|_| FuncInfo {
                insn_off: rng.next() as u32,
                type_id: rng.next() as u32,
            })
            .collect();
        assert_eq!(
            FuncInfo::bytes(&infos),
            FuncInfo::bytes_reference(&infos),
            "case {case}"
        );
    }
}

#[test]
#[ignore = "ABBA benchmark"]
fn btf_func_helpers_abba() {
    use vesper_ebpf::btf::{FuncInfo, c_identifier, c_identifier_reference};

    const ITERS: usize = 1000;
    const EPOCHS: usize = 15;
    let names = ["0_xdp-syn-flood.v1", "prog_main", "sub_helper_2"];
    let infos = vec![
        FuncInfo {
            insn_off: 0,
            type_id: 3,
        },
        FuncInfo {
            insn_off: 32,
            type_id: 5,
        },
        FuncInfo {
            insn_off: 64,
            type_id: 7,
        },
    ];
    let time = |f: &dyn Fn()| {
        let t = std::time::Instant::now();
        for _ in 0..ITERS {
            f();
        }
        t.elapsed().as_secs_f64()
    };
    let port = || {
        for n in &names {
            std::hint::black_box(c_identifier(std::hint::black_box(n)));
        }
        std::hint::black_box(FuncInfo::bytes(std::hint::black_box(&infos)));
    };
    let rust = || {
        for n in &names {
            std::hint::black_box(c_identifier_reference(std::hint::black_box(n)));
        }
        std::hint::black_box(FuncInfo::bytes_reference(std::hint::black_box(&infos)));
    };
    let mut ratios = Vec::new();
    for _ in 0..EPOCHS {
        let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
        ratios.push((a1 + a2) / (b1 + b2));
    }
    ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
    println!(
        "btf::func_helpers port/rust median {:.2}x [{:.2}, {:.2}]",
        ratios[EPOCHS / 2],
        ratios[0],
        ratios[EPOCHS - 1]
    );
}

#[test]
fn elf_parse_section_matches_rust() {
    use vesper_ebpf::elf::{parse_section, parse_section_reference};

    let cases = [
        "",
        "xdp",
        "xdp/",
        "xdp/extra",
        "tc",
        "tc/ingress",
        "classifier",
        "classifier/egress",
        "tracepoint",
        "tracepoint/syscalls/sys_enter_openat",
        "tp/sched/sched_switch",
        "kprobe",
        "kprobe/do_unlinkat",
        "unknown/foo",
        "xdp2",
        "/",
    ];
    for s in cases {
        assert_eq!(parse_section(s), parse_section_reference(s), "input={s:?}");
    }
}

#[test]
#[ignore = "ABBA benchmark"]
fn elf_parse_section_abba() {
    use vesper_ebpf::elf::{parse_section, parse_section_reference};

    const ITERS: usize = 1000;
    const EPOCHS: usize = 15;
    let cases = [
        "xdp",
        "classifier/egress",
        "tracepoint/syscalls/sys_enter_openat",
        "kprobe/do_unlinkat",
        "unknown/foo",
    ];
    let time = |f: &dyn Fn()| {
        let t = std::time::Instant::now();
        for _ in 0..ITERS {
            f();
        }
        t.elapsed().as_secs_f64()
    };
    let port = || {
        for s in &cases {
            std::hint::black_box(parse_section(std::hint::black_box(s)));
        }
    };
    let rust = || {
        for s in &cases {
            std::hint::black_box(parse_section_reference(std::hint::black_box(s)));
        }
    };
    let mut ratios = Vec::new();
    for _ in 0..EPOCHS {
        let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
        ratios.push((a1 + a2) / (b1 + b2));
    }
    ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
    println!(
        "elf::parse_section port/rust median {:.2}x [{:.2}, {:.2}]",
        ratios[EPOCHS / 2],
        ratios[0],
        ratios[EPOCHS - 1]
    );
}

#[test]
fn elf_program_section_and_needs_ext_match_rust() {
    use vesper_ebpf::elf::{
        needs_ext, needs_ext_reference, program_section, program_section_reference,
    };
    use vesper_ebpf::insn::RawInsn;
    use vesper_ebpf::program::{KfuncRef, LineInfo, Program, ProgramType};

    for pt in ProgramType::ALL {
        for attach in ["", "do_unlinkat", "syscalls/sys_enter_openat"] {
            let mut prog = Program {
                name: "test".into(),
                prog_type: pt,
                insns: vec![RawInsn::new(0x95, 0, 0, 0, 0)],
                maps: vec![],
                map_relocs: vec![],
                functions: vec![],
                kfuncs: vec![],
                core_relos: vec![],
                lines: vec![],
                license: "GPL".into(),
                attach: attach.into(),
            };
            assert_eq!(
                program_section(&prog),
                program_section_reference(&prog),
                "pt={pt:?} attach={attach:?}"
            );
            assert_eq!(needs_ext(&prog), needs_ext_reference(&prog));

            prog.kfuncs.push(KfuncRef {
                slot: 0,
                name: "bpf_rcu_read_lock".into(),
            });
            assert_eq!(needs_ext(&prog), needs_ext_reference(&prog));
            prog.kfuncs.clear();

            prog.lines.push(LineInfo {
                slot: 0,
                file: "a.c".into(),
                line: 1,
                col: 1,
                text: String::new(),
            });
            assert_eq!(needs_ext(&prog), needs_ext_reference(&prog));
        }
    }
}

#[test]
#[ignore = "ABBA benchmark"]
fn elf_section_meta_abba() {
    use vesper_ebpf::elf::{
        needs_ext, needs_ext_reference, program_section, program_section_reference,
    };
    use vesper_ebpf::insn::RawInsn;
    use vesper_ebpf::program::{Program, ProgramType};

    const ITERS: usize = 1000;
    const EPOCHS: usize = 15;
    let prog = Program {
        name: "test".into(),
        prog_type: ProgramType::Tracepoint,
        insns: vec![RawInsn::new(0x95, 0, 0, 0, 0)],
        maps: vec![],
        map_relocs: vec![],
        functions: vec![],
        kfuncs: vec![],
        core_relos: vec![],
        lines: vec![],
        license: "GPL".into(),
        attach: "syscalls/sys_enter_openat".into(),
    };
    let time = |f: &dyn Fn()| {
        let t = std::time::Instant::now();
        for _ in 0..ITERS {
            f();
        }
        t.elapsed().as_secs_f64()
    };
    let port = || {
        std::hint::black_box(program_section(std::hint::black_box(&prog)));
        std::hint::black_box(needs_ext(std::hint::black_box(&prog)));
    };
    let rust = || {
        std::hint::black_box(program_section_reference(std::hint::black_box(&prog)));
        std::hint::black_box(needs_ext_reference(std::hint::black_box(&prog)));
    };
    let mut ratios = Vec::new();
    for _ in 0..EPOCHS {
        let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
        ratios.push((a1 + a2) / (b1 + b2));
    }
    ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
    println!(
        "elf::section_meta port/rust median {:.2}x [{:.2}, {:.2}]",
        ratios[EPOCHS / 2],
        ratios[0],
        ratios[EPOCHS - 1]
    );
}

#[test]
fn btf_finish_matches_reference() {
    use vesper_ebpf::btf::BtfBuilder;
    let build = || {
        let mut b = BtfBuilder::new();
        let i = b.int("int", 4, true);
        let p = b.ptr(i);
        let proto = b.func_proto(i, &[("x", p)]);
        let _ = b.func("f", proto, 1);
        b
    };
    assert_eq!(build().finish(), build().finish_reference());
    assert_eq!(
        BtfBuilder::new().finish(),
        BtfBuilder::new().finish_reference()
    );
}

#[test]
#[ignore = "ABBA benchmark"]
fn btf_finish_abba() {
    use vesper_ebpf::btf::BtfBuilder;
    const ITERS: usize = 2000;
    const EPOCHS: usize = 15;
    let time = |f: &dyn Fn()| {
        let t = std::time::Instant::now();
        for _ in 0..ITERS {
            f();
        }
        t.elapsed().as_secs_f64()
    };
    let port = || {
        let mut b = BtfBuilder::new();
        let i = b.int("int", 4, true);
        let _ = b.ptr(i);
        std::hint::black_box(b.finish());
    };
    let rust = || {
        let mut b = BtfBuilder::new();
        let i = b.int("int", 4, true);
        let _ = b.ptr(i);
        std::hint::black_box(b.finish_reference());
    };
    let mut ratios = Vec::new();
    for _ in 0..EPOCHS {
        let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
        ratios.push((a1 + a2) / (b1 + b2));
    }
    ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
    println!(
        "btf::finish port/rust median {:.3}x [{:.3}, {:.3}]",
        ratios[EPOCHS / 2],
        ratios[0],
        ratios[EPOCHS - 1]
    );
}

#[test]
fn btf_header_matches_reference() {
    use vesper_ebpf::btf::BtfBuilder;
    let mut a = BtfBuilder::new();
    let mut b = BtfBuilder::new();
    for (i, (kind, vlen, kflag, st)) in [
        (1u32, 0u32, false, 4u32),
        (4, 3, true, 24),
        (13, 2, false, 1),
        (15, 5, false, 64),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(
            a.header(i as u32 * 4, kind, vlen, kflag, st),
            b.header_reference(i as u32 * 4, kind, vlen, kflag, st)
        );
    }
    assert_eq!(a.finish(), b.finish());
}

#[test]
#[ignore = "ABBA benchmark"]
fn btf_header_abba() {
    use vesper_ebpf::btf::BtfBuilder;
    const ITERS: usize = 2000;
    const EPOCHS: usize = 15;
    let time = |f: &dyn Fn()| {
        let t = std::time::Instant::now();
        for _ in 0..ITERS {
            f();
        }
        t.elapsed().as_secs_f64()
    };
    let port = || {
        let mut b = BtfBuilder::new();
        std::hint::black_box(b.header(4, 4, 2, true, 16));
    };
    let rust = || {
        let mut b = BtfBuilder::new();
        std::hint::black_box(b.header_reference(4, 4, 2, true, 16));
    };
    let mut ratios = Vec::new();
    for _ in 0..EPOCHS {
        let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
        ratios.push((a1 + a2) / (b1 + b2));
    }
    ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
    println!(
        "btf::header port/rust median {:.3}x [{:.3}, {:.3}]",
        ratios[EPOCHS / 2],
        ratios[0],
        ratios[EPOCHS - 1]
    );
}

#[test]
fn elf_map_fields_matches_reference() {
    use vesper_ebpf::elf::{map_fields, map_fields_reference};
    use vesper_ebpf::program::{MapDef, MapKind};
    for kind in [MapKind::Hash, MapKind::Array, MapKind::RingBuf] {
        for flags in [0u32, 1, 0x10] {
            let m = MapDef {
                name: "m".into(),
                kind,
                key_size: 4,
                value_size: 8,
                max_entries: 1024,
                flags,
            };
            assert_eq!(map_fields(&m), map_fields_reference(&m));
        }
    }
}

#[test]
#[ignore = "ABBA benchmark"]
fn elf_map_fields_abba() {
    use vesper_ebpf::elf::{map_fields, map_fields_reference};
    use vesper_ebpf::program::{MapDef, MapKind};
    const ITERS: usize = 2000;
    const EPOCHS: usize = 15;
    let m = MapDef {
        name: "m".into(),
        kind: MapKind::Hash,
        key_size: 4,
        value_size: 8,
        max_entries: 1024,
        flags: 1,
    };
    let time = |f: &dyn Fn()| {
        let t = std::time::Instant::now();
        for _ in 0..ITERS {
            f();
        }
        t.elapsed().as_secs_f64()
    };
    let port = || {
        std::hint::black_box(map_fields(std::hint::black_box(&m)));
    };
    let rust = || {
        std::hint::black_box(map_fields_reference(std::hint::black_box(&m)));
    };
    let mut ratios = Vec::new();
    for _ in 0..EPOCHS {
        let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
        ratios.push((a1 + a2) / (b1 + b2));
    }
    ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
    println!(
        "elf::map_fields port/rust median {:.3}x [{:.3}, {:.3}]",
        ratios[EPOCHS / 2],
        ratios[0],
        ratios[EPOCHS - 1]
    );
}

#[test]
fn helpers_name_matches_reference() {
    use vesper_ebpf::helpers::{SUPPORTED, name, name_reference};
    for &(id, _) in SUPPORTED {
        assert_eq!(name(id), name_reference(id), "id={id}");
    }
    for id in [-1, 0, 4, 6, 9, 45, 99, 180, 182, 999] {
        assert_eq!(name(id), name_reference(id), "id={id}");
    }
}

#[test]
#[ignore = "ABBA benchmark"]
fn helpers_name_abba() {
    use vesper_ebpf::helpers::{LOOP, name, name_reference};
    const ITERS: usize = 5000;
    const EPOCHS: usize = 15;
    let time = |f: &dyn Fn()| {
        let t = std::time::Instant::now();
        for _ in 0..ITERS {
            f();
        }
        t.elapsed().as_secs_f64()
    };
    let port = || {
        std::hint::black_box(name(std::hint::black_box(LOOP)));
    };
    let rust = || {
        std::hint::black_box(name_reference(std::hint::black_box(LOOP)));
    };
    let mut ratios = Vec::new();
    for _ in 0..EPOCHS {
        let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
        ratios.push((a1 + a2) / (b1 + b2));
    }
    ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
    println!(
        "helpers::name port/rust median {:.3}x [{:.3}, {:.3}]",
        ratios[EPOCHS / 2],
        ratios[0],
        ratios[EPOCHS - 1]
    );
}

#[test]
fn elf_section_name_matches_reference() {
    use vesper_ebpf::elf::{section_name, section_name_reference};
    use vesper_ebpf::program::ProgramType;
    for t in [
        ProgramType::Xdp,
        ProgramType::SchedCls,
        ProgramType::Tracepoint,
        ProgramType::Kprobe,
    ] {
        assert_eq!(section_name(t), section_name_reference(t));
    }
}

#[test]
#[ignore = "ABBA benchmark"]
fn elf_section_name_abba() {
    use vesper_ebpf::elf::{section_name, section_name_reference};
    use vesper_ebpf::program::ProgramType;
    const ITERS: usize = 5000;
    const EPOCHS: usize = 15;
    let time = |f: &dyn Fn()| {
        let t = std::time::Instant::now();
        for _ in 0..ITERS {
            f();
        }
        t.elapsed().as_secs_f64()
    };
    let port = || {
        std::hint::black_box(section_name(std::hint::black_box(ProgramType::Tracepoint)));
    };
    let rust = || {
        std::hint::black_box(section_name_reference(std::hint::black_box(
            ProgramType::Tracepoint,
        )));
    };
    let mut ratios = Vec::new();
    for _ in 0..EPOCHS {
        let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
        ratios.push((a1 + a2) / (b1 + b2));
    }
    ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
    println!(
        "elf::section_name port/rust median {:.3}x [{:.3}, {:.3}]",
        ratios[EPOCHS / 2],
        ratios[0],
        ratios[EPOCHS - 1]
    );
}

#[test]
fn btf_enumeration_matches_reference() {
    use vesper_ebpf::btf::BtfBuilder;
    type EnumCase<'a> = (&'a str, u32, &'a [(&'a str, i64)]);
    let cases: &[EnumCase<'_>] = &[
        ("empty", 4, &[]),
        (
            "unsigned32",
            4,
            &[("A", 0), ("B", 1), ("MAX", u32::MAX as i64)],
        ),
        (
            "signed32",
            4,
            &[("NEG", -1), ("MIN", i32::MIN as i64), ("POS", 42)],
        ),
        (
            "wide_pos",
            8,
            &[
                ("ZERO", 0),
                ("BIG", (u32::MAX as i64) + 1),
                ("MAX", i64::MAX),
            ],
        ),
        (
            "wide_neg",
            8,
            &[
                ("SMALL", (i32::MIN as i64) - 1),
                ("MIN", i64::MIN),
                ("ONE", 1),
            ],
        ),
    ];
    let mut a = BtfBuilder::new();
    let mut b = BtfBuilder::new();
    for &(name, size, vals) in cases {
        assert_eq!(
            a.enumeration(name, size, vals),
            b.enumeration_reference(name, size, vals)
        );
    }
    assert_eq!(a.finish(), b.finish());
}

#[test]
#[ignore = "ABBA benchmark"]
fn btf_enumeration_abba() {
    use vesper_ebpf::btf::BtfBuilder;
    const ITERS: usize = 2000;
    const EPOCHS: usize = 15;
    let vals: &[(&str, i64)] = &[
        ("A", -10),
        ("B", 0),
        ("C", 42),
        ("D", (u32::MAX as i64) + 1),
        ("E", i64::MIN),
    ];
    let time = |f: &dyn Fn()| {
        let t = std::time::Instant::now();
        for _ in 0..ITERS {
            f();
        }
        t.elapsed().as_secs_f64()
    };
    let port = || {
        let mut b = BtfBuilder::new();
        std::hint::black_box(b.enumeration("test_enum", 8, vals));
    };
    let rust = || {
        let mut b = BtfBuilder::new();
        std::hint::black_box(b.enumeration_reference("test_enum", 8, vals));
    };
    let mut ratios = Vec::new();
    for _ in 0..EPOCHS {
        let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
        ratios.push((a1 + a2) / (b1 + b2));
    }
    ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
    println!(
        "btf::enumeration port/rust median {:.3}x [{:.3}, {:.3}]",
        ratios[EPOCHS / 2],
        ratios[0],
        ratios[EPOCHS - 1]
    );
}

#[test]
fn btf_aggregate_matches_reference() {
    use vesper_ebpf::btf::BtfBuilder;
    type StructCase<'a> = (&'a str, bool, u32, &'a [(&'a str, u32, u32)]);
    type BitsCase<'a> = (&'a str, bool, u32, &'a [(&'a str, u32, u32, u32)]);
    let struct_cases: &[StructCase<'_>] = &[
        ("empty_s", false, 0, &[]),
        ("s1", false, 16, &[("a", 1, 0), ("b", 2, 64)]),
        ("u1", true, 8, &[("x", 1, 0), ("y", 3, 0)]),
    ];
    let bits_cases: &[BitsCase<'_>] = &[
        ("empty_b", false, 0, &[]),
        (
            "sb",
            false,
            8,
            &[("f0", 1, 0, 3), ("f1", 1, 3, 5), ("plain", 2, 32, 0)],
        ),
        ("ub", true, 4, &[("lo", 1, 0, 4), ("hi", 1, 4, 4)]),
    ];
    let mut a = BtfBuilder::new();
    let mut b = BtfBuilder::new();
    for &(name, is_union, size, members) in struct_cases {
        assert_eq!(
            a.structure(name, is_union, size, members),
            b.structure_reference(name, is_union, size, members)
        );
    }
    for &(name, is_union, size, members) in bits_cases {
        assert_eq!(
            a.aggregate_bits(name, is_union, size, members),
            b.aggregate_bits_reference(name, is_union, size, members)
        );
    }
    assert_eq!(a.finish(), b.finish());
}

#[test]
#[ignore = "ABBA benchmark"]
fn btf_aggregate_abba() {
    use vesper_ebpf::btf::BtfBuilder;
    const ITERS: usize = 2000;
    const EPOCHS: usize = 15;
    let members: &[(&str, u32, u32, u32)] = &[
        ("a", 1, 0, 3),
        ("b", 1, 3, 5),
        ("c", 2, 32, 0),
        ("d", 3, 64, 16),
    ];
    let time = |f: &dyn Fn()| {
        let t = std::time::Instant::now();
        for _ in 0..ITERS {
            f();
        }
        t.elapsed().as_secs_f64()
    };
    let port = || {
        let mut b = BtfBuilder::new();
        std::hint::black_box(b.aggregate_bits("test_agg", false, 16, members));
    };
    let rust = || {
        let mut b = BtfBuilder::new();
        std::hint::black_box(b.aggregate_bits_reference("test_agg", false, 16, members));
    };
    let mut ratios = Vec::new();
    for _ in 0..EPOCHS {
        let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
        ratios.push((a1 + a2) / (b1 + b2));
    }
    ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
    println!(
        "btf::aggregate_bits port/rust median {:.3}x [{:.3}, {:.3}]",
        ratios[EPOCHS / 2],
        ratios[0],
        ratios[EPOCHS - 1]
    );
}

#[test]
fn btf_proto_and_datasec_match_reference() {
    use vesper_ebpf::btf::BtfBuilder;
    type ProtoCase<'a> = (u32, &'a [(&'a str, u32)]);
    type DatasecCase<'a> = (&'a str, u32, &'a [(u32, u32, u32)]);
    let proto_cases: &[ProtoCase<'_>] = &[
        (0, &[]),
        (1, &[("ctx", 2)]),
        (3, &[("", 1), ("len", 4), ("flags", 5)]),
    ];
    let datasec_cases: &[DatasecCase<'_>] = &[
        (".bss", 0, &[]),
        (".data", 16, &[(10, 0, 8), (11, 8, 8)]),
        ("license", 4, &[(12, 0, 4)]),
    ];
    let mut a = BtfBuilder::new();
    let mut b = BtfBuilder::new();
    for &(ret, params) in proto_cases {
        assert_eq!(
            a.func_proto(ret, params),
            b.func_proto_reference(ret, params)
        );
    }
    for &(name, size, vars) in datasec_cases {
        assert_eq!(
            a.datasec(name, size, vars),
            b.datasec_reference(name, size, vars)
        );
    }
    assert_eq!(a.finish(), b.finish());
}

#[test]
#[ignore = "ABBA benchmark"]
fn btf_proto_and_datasec_abba() {
    use vesper_ebpf::btf::BtfBuilder;
    const ITERS: usize = 2000;
    const EPOCHS: usize = 15;
    let params: &[(&str, u32)] = &[("ctx", 1), ("len", 2), ("flags", 3)];
    let vars: &[(u32, u32, u32)] = &[(10, 0, 8), (11, 8, 8), (12, 16, 4)];
    let time = |f: &dyn Fn()| {
        let t = std::time::Instant::now();
        for _ in 0..ITERS {
            f();
        }
        t.elapsed().as_secs_f64()
    };
    let port = || {
        let mut b = BtfBuilder::new();
        std::hint::black_box(b.func_proto(1, params));
        std::hint::black_box(b.datasec(".data", 20, vars));
    };
    let rust = || {
        let mut b = BtfBuilder::new();
        std::hint::black_box(b.func_proto_reference(1, params));
        std::hint::black_box(b.datasec_reference(".data", 20, vars));
    };
    let mut ratios = Vec::new();
    for _ in 0..EPOCHS {
        let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
        ratios.push((a1 + a2) / (b1 + b2));
    }
    ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
    println!(
        "btf::func_proto+datasec port/rust median {:.3}x [{:.3}, {:.3}]",
        ratios[EPOCHS / 2],
        ratios[0],
        ratios[EPOCHS - 1]
    );
}

#[test]
fn btf_int_array_var_match_reference() {
    use vesper_ebpf::btf::BtfBuilder;
    let mut a = BtfBuilder::new();
    let mut b = BtfBuilder::new();
    for &(name, size, signed) in &[("u32", 4, false), ("i64", 8, true), ("u8", 1, false)] {
        assert_eq!(
            a.int(name, size, signed),
            b.int_reference(name, size, signed)
        );
    }
    for &(elem, index, len) in &[(1, 1, 0), (2, 1, 16), (3, 1, 1024)] {
        assert_eq!(
            a.array(elem, index, len),
            b.array_reference(elem, index, len)
        );
    }
    for &(name, ty, linkage) in &[("g_a", 1, 0), ("g_b", 2, 1), ("g_c", 4, 2)] {
        assert_eq!(a.var(name, ty, linkage), b.var_reference(name, ty, linkage));
    }
    assert_eq!(a.finish(), b.finish());
}

#[test]
#[ignore = "ABBA benchmark"]
fn btf_int_array_var_abba() {
    use vesper_ebpf::btf::BtfBuilder;
    const ITERS: usize = 2000;
    const EPOCHS: usize = 15;
    let time = |f: &dyn Fn()| {
        let t = std::time::Instant::now();
        for _ in 0..ITERS {
            f();
        }
        t.elapsed().as_secs_f64()
    };
    let port = || {
        let mut b = BtfBuilder::new();
        let u = b.int("u32", 4, false);
        let arr = b.array(u, u, 16);
        std::hint::black_box(b.var("g", arr, 1));
    };
    let rust = || {
        let mut b = BtfBuilder::new();
        let u = b.int_reference("u32", 4, false);
        let arr = b.array_reference(u, u, 16);
        std::hint::black_box(b.var_reference("g", arr, 1));
    };
    let mut ratios = Vec::new();
    for _ in 0..EPOCHS {
        let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
        ratios.push((a1 + a2) / (b1 + b2));
    }
    ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
    println!(
        "btf::int+array+var port/rust median {:.3}x [{:.3}, {:.3}]",
        ratios[EPOCHS / 2],
        ratios[0],
        ratios[EPOCHS - 1]
    );
}

#[test]
fn core_access_string_matches_reference() {
    use vesper_ebpf::core::{CoreKind, CoreSpec, LocalType};
    let root = LocalType::int("u32", 4, false);
    for path in [
        &[][..],
        &["a"],
        &["a", "b", "c"],
        &["a", "b", "c", "d", "e"],
    ] {
        let mut s = root.clone();
        for &name in path.iter().rev() {
            s = LocalType::structure("S", 32, vec![(name, s, 0)]);
        }
        let spec = if path.is_empty() {
            CoreSpec::of_type(CoreKind::TypeExists, s).unwrap()
        } else {
            CoreSpec::field(CoreKind::FieldByteOffset, s, path).unwrap()
        };
        assert_eq!(spec.access_string(), spec.access_string_reference());
    }
    let members: Vec<(&str, LocalType, u32)> = [
        "f0", "f1", "f2", "f3", "f4", "f5", "f6", "f7", "f8", "f9", "f10", "f11", "f12",
    ]
    .into_iter()
    .enumerate()
    .map(|(i, n)| (n, root.clone(), i as u32 * 32))
    .collect();
    let big = LocalType::structure("Big", 512, members);
    let spec = CoreSpec::field(CoreKind::FieldByteOffset, big, &["f12"]).unwrap();
    assert_eq!(spec.access_string(), "0:12");
    assert_eq!(spec.access_string(), spec.access_string_reference());
}

#[test]
#[ignore = "ABBA benchmark"]
fn core_access_string_abba() {
    use vesper_ebpf::core::{CoreKind, CoreSpec, LocalType};
    const ITERS: usize = 5000;
    const EPOCHS: usize = 15;
    let t0 = LocalType::int("u32", 4, false);
    let t1 = LocalType::structure("A", 8, vec![("x", t0.clone(), 0), ("y", t0, 32)]);
    let t2 = LocalType::structure("B", 16, vec![("a", t1.clone(), 0), ("b", t1, 64)]);
    let spec = CoreSpec::field(CoreKind::FieldByteOffset, t2, &["b", "y"]).unwrap();
    let time = |f: &dyn Fn()| {
        let t = std::time::Instant::now();
        for _ in 0..ITERS {
            f();
        }
        t.elapsed().as_secs_f64()
    };
    let port = || {
        std::hint::black_box(std::hint::black_box(&spec).access_string());
    };
    let rust = || {
        std::hint::black_box(std::hint::black_box(&spec).access_string_reference());
    };
    let mut ratios = Vec::new();
    for _ in 0..EPOCHS {
        let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
        ratios.push((a1 + a2) / (b1 + b2));
    }
    ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
    println!(
        "core::access_string port/rust median {:.3}x [{:.3}, {:.3}]",
        ratios[EPOCHS / 2],
        ratios[0],
        ratios[EPOCHS - 1]
    );
}

#[test]
fn core_kind_flags_matches_reference() {
    use vesper_ebpf::core::CoreKind;
    for code in 0..=12u32 {
        let kind = CoreKind::from_code(code).unwrap();
        assert_eq!(kind.kind_flags(), kind.kind_flags_reference());
    }
}

#[test]
#[ignore = "ABBA benchmark"]
fn core_kind_flags_abba() {
    use vesper_ebpf::core::CoreKind;
    const ITERS: usize = 5000;
    const EPOCHS: usize = 15;
    let time = |f: &dyn Fn()| {
        let t = std::time::Instant::now();
        for _ in 0..ITERS {
            f();
        }
        t.elapsed().as_secs_f64()
    };
    let port = || {
        std::hint::black_box(std::hint::black_box(CoreKind::TypeIdTarget).kind_flags());
    };
    let rust = || {
        std::hint::black_box(std::hint::black_box(CoreKind::TypeIdTarget).kind_flags_reference());
    };
    let mut ratios = Vec::new();
    for _ in 0..EPOCHS {
        let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
        ratios.push((a1 + a2) / (b1 + b2));
    }
    ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
    println!(
        "core::kind_flags port/rust median {:.3}x [{:.3}, {:.3}]",
        ratios[EPOCHS / 2],
        ratios[0],
        ratios[EPOCHS - 1]
    );
}

#[test]
fn core_local_type_size_matches_reference() {
    use vesper_ebpf::core::LocalType;
    let u32_t = LocalType::int("u32", 4, false);
    let ptr_t = LocalType::Ptr(Box::new(LocalType::Void));
    let arr1 = LocalType::Array {
        elem: Box::new(u32_t.clone()),
        len: 16,
    };
    let arr2 = LocalType::Array {
        elem: Box::new(arr1.clone()),
        len: 4,
    };
    let s_t = LocalType::structure("S", 24, vec![]);
    let e_t = LocalType::enumeration("E", 8, &[("A", 1)]);
    for ty in [&LocalType::Void, &u32_t, &ptr_t, &arr1, &arr2, &s_t, &e_t] {
        assert_eq!(ty.size(), ty.size_reference());
    }
}

#[test]
#[ignore = "ABBA benchmark"]
fn core_local_type_size_abba() {
    use vesper_ebpf::core::LocalType;
    const ITERS: usize = 5000;
    const EPOCHS: usize = 15;
    let ty = LocalType::Array {
        elem: Box::new(LocalType::Array {
            elem: Box::new(LocalType::int("u32", 4, false)),
            len: 16,
        }),
        len: 4,
    };
    let time = |f: &dyn Fn()| {
        let t = std::time::Instant::now();
        for _ in 0..ITERS {
            f();
        }
        t.elapsed().as_secs_f64()
    };
    let port = || {
        std::hint::black_box(std::hint::black_box(&ty).size());
    };
    let rust = || {
        std::hint::black_box(std::hint::black_box(&ty).size_reference());
    };
    let mut ratios = Vec::new();
    for _ in 0..EPOCHS {
        let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
        ratios.push((a1 + a2) / (b1 + b2));
    }
    ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
    println!(
        "core::local_type_size port/rust median {:.3}x [{:.3}, {:.3}]",
        ratios[EPOCHS / 2],
        ratios[0],
        ratios[EPOCHS - 1]
    );
}

#[test]
fn core_enumval_and_array_index_match_reference() {
    use vesper_ebpf::core::{CoreKind, CoreSpec, LocalType, parse_array_index_reference};
    for code in 0..=12u32 {
        let kind = CoreKind::from_code(code).unwrap();
        assert_eq!(kind.kind_flags(), kind.kind_flags_reference());
    }
    let arr = LocalType::Array {
        elem: Box::new(LocalType::int("u32", 4, false)),
        len: 10,
    };
    for s in ["0", "9", "+3", "10", "", "+", "-1", "abc", "4294967296"] {
        let port_res = CoreSpec::field(CoreKind::FieldByteOffset, arr.clone(), &[s])
            .map(|spec| spec.access[1]);
        let ref_res = parse_array_index_reference(s, 10);
        assert_eq!(port_res.is_ok(), ref_res.is_ok());
        if let (Ok(a), Ok(b)) = (port_res, ref_res) {
            assert_eq!(a, b);
        }
    }
}

#[test]
#[ignore = "ABBA benchmark"]
fn core_parse_array_index_abba() {
    use vesper_ebpf::core::{CoreKind, CoreSpec, LocalType, parse_array_index_reference};
    const ITERS: usize = 5000;
    const EPOCHS: usize = 15;
    let arr = LocalType::Array {
        elem: Box::new(LocalType::int("u32", 4, false)),
        len: 1000,
    };
    let time = |f: &dyn Fn()| {
        let t = std::time::Instant::now();
        for _ in 0..ITERS {
            f();
        }
        t.elapsed().as_secs_f64()
    };
    let port = || {
        let _ = std::hint::black_box(CoreSpec::field(
            CoreKind::FieldByteOffset,
            arr.clone(),
            &["123"],
        ));
    };
    let rust = || {
        let _ = std::hint::black_box(parse_array_index_reference("123", 1000));
    };
    let mut ratios = Vec::new();
    for _ in 0..EPOCHS {
        let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
        ratios.push((a1 + a2) / (b1 + b2));
    }
    ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
    println!(
        "core::parse_array_index port/rust median {:.3}x [{:.3}, {:.3}]",
        ratios[EPOCHS / 2],
        ratios[0],
        ratios[EPOCHS - 1]
    );
}
