//! The experimental AArch64 encoder inside the Rust compiler's native pipeline.
//!
//! This case builds whole programs with the Rust parser, checker and native
//! backend (`vesper::native`), so it is a Rust differential: it goes with the
//! Rust compiler. The encoder-against-Cranelift tests moved to
//! crates/vesper-native-encoder-tests (#6812).

#[rustfmt::skip]
#[allow(clippy::all)]
#[path = "../port/native_backend.rs"]
mod binding;

use object::{Architecture, BinaryFormat, Object, ObjectSection, SectionKind};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use vesper::{check, native, parser};

const RET: u32 = 0xd65f_03c0;
const FLOAT_COMPARE32: u64 = 88;
const FLOAT_DEMOTE: u64 = 136;

#[test]
fn aarch64_scalar_functions_reach_elf_and_macho_object_emission() {
    const LEAF: &str = "
        fn main(a: u64, b: u64, c: u64, d: u64, e: u64, f: u64, g: u64, h: u64) -> u64 {
            wrapping_add(wrapping_mul(a, h), b ^ c ^ d ^ e ^ f ^ g)
        }
    ";
    const FLOAT: &str = "
        fn detfloat(x: f64) -> f64 eff [DetFloat] { x }
        fn main(x: f64) -> f64 {
            let n = saturating_i16(floor(widen_f64(nearest_f32(x))));
            fma(widen_f64(n), max(x, 0.0), min(x, 1.0))
        }
    ";
    const TEXT: &str = r#"fn main() -> String { "vesper-aarch64-got" }"#;
    const CALLER: &str = "
        fn mix(a: u64, b: u64, c: u64, d: u64, e: u64, f: u64, g: u64, h: u64) -> u64 {
            wrapping_add(wrapping_mul(a, h), b ^ c ^ d ^ e ^ f ^ g)
        }
        fn main(a: u64, b: u64, c: u64, d: u64, e: u64, f: u64, g: u64, h: u64) -> u64 {
            let first = mix(h, g, f, e, d, c, b, a);
            wrapping_add(mix(a, c, b, d, h, f, g, e), first ^ a)
        }
    ";
    const TRIPLES: [(&str, BinaryFormat); 2] = [
        ("aarch64-unknown-linux-gnu", BinaryFormat::Elf),
        ("aarch64-apple-darwin", BinaryFormat::MachO),
    ];
    const TAPE_HEADER_WORDS: usize = 2;
    const TAPE_RECORD_WORDS: usize = 4;
    static SELECTED: AtomicUsize = AtomicUsize::new(0);
    static RELOCATED: AtomicUsize = AtomicUsize::new(0);
    static ELF_OBJECTS: AtomicUsize = AtomicUsize::new(0);
    let checked = |source| {
        let parsed = parser::parse(source);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        checked
    };
    let leaf = checked(LEAF);
    let float = checked(FLOAT);
    let caller = checked(CALLER);
    let text = checked(TEXT);
    let compile = |checked: &check::Checked, triple| {
        native::object_with_options(&checked.world, "main", Some(triple), false)
            .unwrap()
            .0
    };
    let baselines = TRIPLES.map(|(triple, _)| {
        (
            compile(&leaf, triple),
            compile(&float, triple),
            compile(&caller, triple),
            compile(&text, triple),
        )
    });
    native::elf::install_aarch64_object_encoder(|words, data| {
        let bytes = binding::aarch64_elf_object(words, data);
        if bytes.is_empty() {
            return None;
        }
        ELF_OBJECTS.fetch_add(1, Relaxed);
        Some(bytes)
    })
    .unwrap();
    assert!(
        native::machine::install_aarch64_encoder(|words| {
            let records = words[TAPE_HEADER_WORDS..]
                .as_chunks::<TAPE_RECORD_WORDS>()
                .0;
            if records.iter().any(|record| record[0] == FLOAT_DEMOTE) {
                assert!(records.iter().any(|record| record[0] == FLOAT_COMPARE32));
            }
            let bytes = binding::aarch64_relocatable_block(words);
            if bytes.is_empty() {
                None
            } else {
                SELECTED.fetch_add(1, Relaxed);
                let (length, body) = bytes.split_first_chunk::<{ size_of::<u64>() }>().unwrap();
                if body.len() > u64::from_le_bytes(*length) as usize {
                    RELOCATED.fetch_add(1, Relaxed);
                }
                Some(bytes)
            }
        })
        .is_ok()
    );
    for ((triple, format), (baseline, float_baseline, call_baseline, text_baseline)) in
        TRIPLES.into_iter().zip(baselines)
    {
        let bytes = compile(&leaf, triple);
        assert!(
            bytes != baseline,
            "{triple} did not select the machine emitter"
        );
        assert!(
            compile(&float, triple) != float_baseline,
            "{triple} did not select the float machine emitter"
        );

        let file = object::File::parse(bytes.as_slice()).unwrap();
        assert_eq!(file.architecture(), Architecture::Aarch64);
        assert_eq!(file.format(), format);
        let code_section = file
            .sections()
            .find(|section| section.kind() == SectionKind::Text)
            .unwrap();
        assert!(code_section.data().unwrap().ends_with(&RET.to_le_bytes()));

        let caller_bytes = compile(&caller, triple);
        let text_relocations = |bytes: &[u8]| {
            let file = object::File::parse(bytes).unwrap();
            file.sections()
                .filter(|section| section.kind() == SectionKind::Text)
                .flat_map(|section| section.relocations())
                .map(|(_, reloc)| (reloc.flags(), reloc.addend()))
                .collect::<Vec<_>>()
        };
        let expected = text_relocations(&call_baseline);
        assert_eq!(expected.len(), 2, "{triple}");
        assert_eq!(text_relocations(&caller_bytes), expected, "{triple}");

        let expected = text_relocations(&text_baseline);
        assert_eq!(expected.len(), 2, "{triple}");
        assert_eq!(
            text_relocations(&compile(&text, triple)),
            expected,
            "{triple}"
        );
    }
    assert_eq!(RELOCATED.load(Relaxed), 2 * TRIPLES.len());
    assert_eq!(SELECTED.load(Relaxed), 5 * TRIPLES.len());
    assert_eq!(ELF_OBJECTS.load(Relaxed), 4);
}
