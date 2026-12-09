//! Calls emitted by the opt-in x86-64 machine backend inside the Rust
//! compiler's native pipeline.
//!
//! This case builds whole programs with the Rust parser, checker and native
//! backend (`vesper::native`), so it is a Rust differential: it goes with the
//! Rust compiler. The encoder-against-Cranelift tests moved to
//! crates/vesper-native-encoder-tests (#6812).

#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

#[rustfmt::skip]
#[allow(clippy::all)]
#[path = "../port/native_backend.rs"]
mod binding;

use object::{Object, ObjectSection, RelocationFlags, elf};
use std::{
    fs,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering::Relaxed},
};
use vesper::{check, native, parser};

const PROGRAM: &str = "
fn mix(a: u64, b: u64, c: u64, d: u64, e: u64, f: u64) -> u64 {
    let low = wrapping_add(a, wrapping_mul(b, 2));
    let mid = wrapping_add(wrapping_mul(c, 3), wrapping_mul(d, 4));
    let high = wrapping_add(wrapping_mul(e, 5), wrapping_mul(f, 6));
    wrapping_add(wrapping_add(low, mid), high)
}
fn call_twice(a: u64, b: u64, c: u64, d: u64, e: u64, f: u64) -> u64 {
    let first = mix(f, e, d, c, b, a);
    let second = mix(b, a, c, d, f, e);
    wrapping_add(wrapping_sub(second, first), a)
}
fn main() -> u64 { wrapping_add(call_twice(3, 5, 7, 11, 13, 17), 1) }
";
const STACK_ARGUMENT: &str = "
fn wide(a: u64, b: u64, c: u64, d: u64, e: u64, f: u64, g: u64, h: u64, i: u64) -> u64 {
    wrapping_add(wrapping_add(d, wrapping_mul(g, 3)), wrapping_add(h, wrapping_mul(i, 5)))
}
fn count_wide(a: u64, b: u64, c: u64, d: u64, e: u64, f: u64, g: u64, h: u64) -> u64 {
    wrapping_add(wide(a, b, c, d, e, f, g, h, a), widen_u64(leading_zeros_u64(g)))
}
fn forward(a: u64, b: u64, c: u64, d: u64, e: u64, f: u64, g: u64, h: u64, i: u64) -> u64 {
    let first = wide(g, h, i, b, d, e, i, g, a);
    let second = count_wide(a, b, c, d, e, f, first, h);
    wrapping_add(second, i)
}
fn main() -> u64 { forward(1, 2, 3, 4, 5, 6, 7, 8, 9) }
";
const STACK_FLOAT: &str = "
fn ninth(a: f64, b: f64, c: f64, d: f64, e: f64, f: f64, g: f64, h: f64, i: f64) -> f64 { i }
fn main() -> u64 { if ninth(1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0) == 9.0 { 1 } else { 0 } }
";
const DETFLOAT: &str = "
fn eval32(x: f32, y: f32) -> f32 eff [DetFloat] { sqrt(x + y) }
fn eval64(x: f64, y: f64) -> f64 eff [DetFloat] { (x - y) / (x * y) }
fn main() -> u64 {
    let signed_signaling = from_bits_f32(0xff800123);
    let signed_quiet = from_bits_f64(0xfff8000000000123);
    let result32 = to_bits_f32(eval32(signed_signaling, 1.0));
    let invalid32 = to_bits_f32(eval32(-2.0, 1.0));
    let result64 = to_bits_f64(eval64(signed_quiet, 1.0));
    let valid64 = eval64(8.0, 2.0);
    if result32 == 0x7fc00000 && invalid32 == 0x7fc00000
        && result64 == 0x7ff8000000000000 && valid64 == 0.375 {
        0
    } else { 1 }
}
";
const INOUT_MEMORY: &str = "
fn bump(inout n: u64) -> u64 {
    let old = n;
    n = wrapping_add(n, 4);
    old
}
fn main() -> u64 {
    let mut n: u64 = 19;
    let old = bump(inout n);
    wrapping_add(old, n)
}
";

fn checked(source: &str) -> check::Checked {
    let parsed = parser::parse(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let checked = check::check(&parsed.module);
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
    checked
}

#[test]
fn direct_calls_preserve_the_abi_across_object_writers() {
    const REGISTER_ARGUMENTS: u64 = 6;
    const HEADER_WORDS: usize = 2;
    const RECORD_WORDS: usize = 4;
    const LOAD: u64 = 23;
    const STORE_QWORD: u64 = 27;
    const FLOAT_DIV: u64 = 84;
    const FLOAT_SQRT: u64 = 85;
    static CALLABLE_BLOCKS: AtomicUsize = AtomicUsize::new(0);
    static STACK_LEAF_BLOCKS: AtomicUsize = AtomicUsize::new(0);
    static MEMORY_LEAF_BLOCKS: AtomicUsize = AtomicUsize::new(0);
    static DATA_REFERENCES: AtomicUsize = AtomicUsize::new(0);
    const SYMBOL_GOT: u64 = 44;
    static DETFLOAT_LEAF_BLOCKS: AtomicUsize = AtomicUsize::new(0);
    static ENCODED_BLOCKS: AtomicUsize = AtomicUsize::new(0);
    let program = checked(PROGRAM);
    let stack_arguments = checked(STACK_ARGUMENT);
    let memory = checked(INOUT_MEMORY);
    let stack_float = checked(STACK_FLOAT);
    let detfloat = checked(DETFLOAT);
    assert!(native::needs_nan_canonicalization(&detfloat.world));
    let compile = |checked: &check::Checked| {
        native::object_with_options(&checked.world, "main", None, false)
            .unwrap()
            .0
    };
    let baseline = compile(&program);
    let baseline_stack = compile(&stack_arguments);
    let baseline_memory = compile(&memory);
    let baseline_float = compile(&stack_float);
    let baseline_detfloat = compile(&detfloat);
    assert!(
        native::machine::install_integer_encoder(|words| {
            let code = binding::x86_64_integer_block(words);
            if code.is_empty() {
                return None;
            }
            ENCODED_BLOCKS.fetch_add(1, Relaxed);
            if words
                .first()
                .is_some_and(|count| *count > REGISTER_ARGUMENTS)
            {
                STACK_LEAF_BLOCKS.fetch_add(1, Relaxed);
            }
            let records = words[HEADER_WORDS..].as_chunks::<RECORD_WORDS>().0;
            if records.iter().any(|record| record[0] == LOAD)
                && records.iter().any(|record| record[0] == STORE_QWORD)
            {
                MEMORY_LEAF_BLOCKS.fetch_add(1, Relaxed);
            }
            if records
                .iter()
                .any(|record| matches!(record[0], FLOAT_DIV | FLOAT_SQRT))
            {
                DETFLOAT_LEAF_BLOCKS.fetch_add(1, Relaxed);
            }
            Some(code)
        })
        .is_ok()
    );
    assert!(
        native::machine::install_relocation_encoder(|words| {
            let packet = binding::x86_64_relocatable_block(words);
            if packet.is_empty() {
                return None;
            }
            CALLABLE_BLOCKS.fetch_add(1, Relaxed);
            if words[HEADER_WORDS..]
                .as_chunks::<RECORD_WORDS>()
                .0
                .iter()
                .any(|r| r[0] == SYMBOL_GOT)
            {
                DATA_REFERENCES.fetch_add(1, Relaxed);
            }
            Some(packet)
        })
        .is_ok()
    );
    let candidate = compile(&program);
    assert_eq!(CALLABLE_BLOCKS.load(Relaxed), 2);
    let file = object::File::parse(candidate.as_slice()).unwrap();
    let relocations: Vec<_> = file
        .section_by_name(".text")
        .unwrap()
        .relocations()
        .collect();
    assert_eq!(relocations.len(), 3);
    for (_, relocation) in relocations {
        assert_eq!(
            relocation.flags(),
            RelocationFlags::Elf {
                r_type: elf::R_X86_64_PLT32
            }
        );
        assert_eq!(relocation.addend(), -4);
    }
    let candidate_stack = compile(&stack_arguments);
    assert_eq!(CALLABLE_BLOCKS.load(Relaxed), 5);
    assert_eq!(STACK_LEAF_BLOCKS.load(Relaxed), 1);
    // The leading-zero count and both callers now use the Vesper stack ABI.
    assert_ne!(candidate_stack, baseline_stack);
    let candidate_memory = compile(&memory);
    assert_eq!(CALLABLE_BLOCKS.load(Relaxed), 6);
    assert_eq!(MEMORY_LEAF_BLOCKS.load(Relaxed), 1);
    assert!(
        native::elf::install_object_encoder(|words, bytes| {
            let object = binding::x86_64_elf_object(words, bytes);
            (!object.is_empty()).then_some(object)
        })
        .is_ok()
    );
    let combined = compile(&program);
    let combined_stack = compile(&stack_arguments);
    let combined_memory = compile(&memory);
    assert_eq!(CALLABLE_BLOCKS.load(Relaxed), 12);
    assert_eq!(STACK_LEAF_BLOCKS.load(Relaxed), 2);
    assert_eq!(MEMORY_LEAF_BLOCKS.load(Relaxed), 2);
    let combined_detfloat = compile(&detfloat);
    assert_ne!(combined_detfloat, baseline_detfloat);
    assert_eq!(DETFLOAT_LEAF_BLOCKS.load(Relaxed), 2);
    assert_ne!(
        combined, candidate,
        "the ELF writer should also be selected"
    );
    let encoded_before = ENCODED_BLOCKS.load(Relaxed);
    let relocatable_before = CALLABLE_BLOCKS.load(Relaxed);
    let jit = native::WordFunction::compile(&program.world, "main", false).unwrap();
    // The entry takes no arguments and returns one scalar word.
    assert_eq!(unsafe { jit.call(&[]) }.unwrap(), 96);
    assert!(ENCODED_BLOCKS.load(Relaxed) > encoded_before);
    assert!(CALLABLE_BLOCKS.load(Relaxed) > relocatable_before);
    let memory_before = MEMORY_LEAF_BLOCKS.load(Relaxed);
    let bump = native::WordFunction::compile(&memory.world, "main", false).unwrap();
    assert_eq!(unsafe { bump.call(&[]) }.unwrap(), 42);
    assert!(MEMORY_LEAF_BLOCKS.load(Relaxed) > memory_before);
    let data = checked(
        r#"fn read(in s: Str) -> u64 {
        match s.try_byte_at(1) { Option::Some(byte) => widen_u64(byte), Option::None => 0 }
    }
    fn main() -> u64 { read("abc") }"#,
    );
    let data_before = DATA_REFERENCES.load(Relaxed);
    let reader = native::WordFunction::compile(&data.world, "main", false).unwrap();
    assert_eq!(unsafe { reader.call(&[]) }.unwrap(), u64::from(b'b'));
    assert!(DATA_REFERENCES.load(Relaxed) > data_before);
    let leaf_before = STACK_LEAF_BLOCKS.load(Relaxed);
    let relocatable_before = CALLABLE_BLOCKS.load(Relaxed);
    let candidate_float = compile(&stack_float);
    assert!(STACK_LEAF_BLOCKS.load(Relaxed) > leaf_before);
    assert!(CALLABLE_BLOCKS.load(Relaxed) > relocatable_before);
    let relocatable_before = CALLABLE_BLOCKS.load(Relaxed);
    let (darwin, _) =
        native::object_with_options(&program.world, "main", Some("x86_64-apple-darwin"), false)
            .unwrap();
    let macho = object::File::parse(darwin.as_slice()).unwrap();
    let calls: Vec<_> = macho
        .section_by_name("__text")
        .unwrap()
        .relocations()
        .collect();
    assert_eq!(calls.len(), 3);
    assert!(calls.iter().all(|(_, reloc)| matches!(
        reloc.flags(),
        RelocationFlags::MachO {
            r_type: object::macho::X86_64_RELOC_BRANCH,
            r_pcrel: true,
            ..
        }
    )));
    assert!(CALLABLE_BLOCKS.load(Relaxed) > relocatable_before);
    if Command::new("cc").arg("--version").output().is_err() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("vesper-sh7-call-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    for (name, object, expected) in [
        ("baseline", baseline, 96),
        ("candidate", candidate, 96),
        ("combined", combined, 96),
        ("baseline_stack", baseline_stack, 207),
        ("candidate_stack", candidate_stack, 207),
        ("combined_stack", combined_stack, 207),
        ("baseline_float", baseline_float, 1),
        ("candidate_float", candidate_float, 1),
        ("baseline_memory", baseline_memory, 42),
        ("candidate_memory", candidate_memory, 42),
        ("combined_memory", combined_memory, 42),
        ("baseline_detfloat", baseline_detfloat, 0),
        ("combined_detfloat", combined_detfloat, 0),
    ] {
        let obj = dir.join(format!("{name}.o"));
        let exe = dir.join(name);
        fs::write(&obj, object).unwrap();
        let link = Command::new("cc")
            .arg(&obj)
            .arg("-o")
            .arg(&exe)
            .output()
            .unwrap();
        assert!(
            link.status.success(),
            "{name}: {}",
            String::from_utf8_lossy(&link.stderr)
        );
        assert_eq!(
            Command::new(&exe).status().unwrap().code(),
            Some(expected),
            "{name}"
        );
    }
    fs::remove_dir_all(dir).unwrap();
}
