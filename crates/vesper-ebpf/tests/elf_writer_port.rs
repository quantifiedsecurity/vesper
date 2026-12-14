//! The Vesper ELF writer against the Rust writer it replaced (the `object`
//! crate's), byte for byte: every corpus program, then thousands of
//! mutated copies with named subprograms at random slots (repeated,
//! unsorted, past the end), kfunc calls with repeated names, line info and
//! CO-RE relocations, maps renamed so names repeat and share suffixes, odd
//! licenses, and relocations at missing slots or to missing maps. L5 lane
//! (#3915).

mod common;

use common::Rng;
use vesper_ebpf::core::{CoreKind, CoreRelo, CoreSpec, LocalType};
use vesper_ebpf::elf::{write_object_reference, write_object_vesper};
use vesper_ebpf::program::KfuncRef;
use vesper_ebpf::{LineInfo, Program};

const CASES: u64 = 3_000;
/// Names that repeat and end one another, so both string tables share
/// suffixes; "" is a symbol without a name.
const NAMES: [&str; 9] = [
    "",
    "xdp",
    "_license",
    "license",
    "cense",
    "counts",
    "s",
    "corpus",
    "bpf_iter_num_new",
];
const LICENSES: [&str; 4] = ["GPL", "", "Dual BSD/GPL", "license"];
const KFUNCS: [&str; 4] = ["bpf_rcu_read_lock", "bpf_rcu_read_unlock", "lock", "xdp"];

fn assert_same(prog: &Program, what: &str) {
    assert_eq!(
        write_object_vesper(prog),
        write_object_reference(prog),
        "{what}: {prog:?}"
    );
}

/// `prog` with any of its object inputs changed.
fn mutate(rng: &mut Rng, mut prog: Program) -> Program {
    let n = prog.insns.len() as u64;
    if rng.chance(30) {
        prog.name = rng.pick(&NAMES).to_owned();
    }
    if rng.chance(20) {
        prog.license = rng.pick(&LICENSES).to_owned();
    }
    for m in &mut prog.maps {
        if rng.chance(30) {
            m.name = rng.pick(&NAMES).to_owned();
        }
    }
    if rng.chance(50) {
        for _ in 0..rng.below(5) {
            let slot = match rng.below(6) {
                0 => 0,
                1 => n + rng.below(3),
                _ => rng.below(n.max(1)),
            };
            prog.functions
                .push((rng.pick(&NAMES).to_owned(), slot as usize));
        }
    }
    if rng.chance(30) {
        for _ in 0..rng.below(4) {
            prog.kfuncs.push(KfuncRef {
                slot: rng.below(n.max(1)) as usize,
                name: rng.pick(&KFUNCS).to_owned(),
            });
        }
    }
    if rng.chance(20) {
        prog.lines.push(LineInfo {
            slot: rng.below(n.max(1)) as usize,
            file: rng.pick(&["a.ves", ""]).to_owned(),
            text: rng.pick(&["let x = 1;", ""]).to_owned(),
            line: rng.below(5000) as u32,
            col: rng.below(1023) as u32,
        });
        prog.lines.sort_by_key(|l| l.slot);
    }
    if rng.chance(15) {
        let root = LocalType::int("int", 4, true);
        if let Ok(spec) = CoreSpec::of_type(CoreKind::TypeSize, root) {
            prog.core_relos.push(CoreRelo {
                slot: rng.below(n.max(1)) as usize,
                spec,
            });
        }
    }
    if rng.chance(5) && !prog.map_relocs.is_empty() {
        let i = rng.below(prog.map_relocs.len() as u64) as usize;
        prog.map_relocs[i].0 = (n + rng.below(4)) as usize;
    }
    if rng.chance(5) && !prog.map_relocs.is_empty() {
        let i = rng.below(prog.map_relocs.len() as u64) as usize;
        prog.map_relocs[i].1 = prog.maps.len() + rng.below(3) as usize;
    }
    if rng.chance(5) && !prog.maps.is_empty() {
        prog.maps
            .truncate(rng.below(prog.maps.len() as u64) as usize);
    }
    prog
}

#[test]
fn write_object_matches_the_rust_writer_on_the_corpus() {
    for case in common::corpus::corpus() {
        assert_same(&case.prog, case.name);
    }
}

#[test]
fn write_object_matches_the_rust_writer_on_mutated_programs() {
    let corpus = common::corpus::corpus();
    let mut rng = Rng(0x0e1f_a11c);
    let mut objects = 0;
    let mut errors = 0;
    for i in 0..CASES {
        let base = &corpus[rng.below(corpus.len() as u64) as usize];
        let prog = mutate(&mut rng, base.prog.clone());
        match write_object_reference(&prog) {
            Ok(_) => objects += 1,
            Err(_) => errors += 1,
        }
        assert_same(&prog, &format!("case {i} from {}", base.name));
    }
    // Both outcomes are exercised.
    assert!(objects > CASES / 2, "{objects} objects");
    assert!(errors > 0, "{errors} errors");
}

/// Interleaved (ABBA) timing of the two writers on the mitigator; run with
/// `--release -- --ignored --nocapture`.
#[test]
#[ignore]
fn write_object_abba() {
    const EPOCHS: usize = 30;
    const CALLS: usize = 200;
    let prog = vesper_ebpf::mitigator::build(&Default::default()).expect("mitigator");
    let time = |f: &dyn Fn(&Program) -> Result<Vec<u8>, vesper_ebpf::elf::ElfError>| {
        let t = std::time::Instant::now();
        for _ in 0..CALLS {
            std::hint::black_box(f(std::hint::black_box(&prog)).expect("object"));
        }
        t.elapsed().as_secs_f64()
    };
    let mut ratios = Vec::with_capacity(EPOCHS);
    for _ in 0..EPOCHS {
        let a1 = time(&write_object_vesper);
        let b1 = time(&write_object_reference);
        let b2 = time(&write_object_reference);
        let a2 = time(&write_object_vesper);
        ratios.push((a1 + a2) / (b1 + b2));
    }
    ratios.sort_by(f64::total_cmp);
    println!(
        "write_object ABBA: median {:.3}x Rust (min {:.3}x, max {:.3}x, {EPOCHS} epochs)",
        ratios[EPOCHS / 2],
        ratios[0],
        ratios[EPOCHS - 1]
    );
}
