//! The AMD64 COFF writer inside the Rust compiler's native pipeline.
//!
//! These cases build whole programs with the Rust parser, checker and native
//! backend (`vesper::native`), so they are Rust differentials: they go with
//! the Rust compiler. The encoder-against-Cranelift tests moved to
//! crates/vesper-native-encoder-tests (#6812).

#[rustfmt::skip]
#[allow(clippy::all)]
#[path = "../port/native_backend.rs"]
mod binding;

use object::{
    Architecture, LittleEndian as LE, Object, ObjectSection, ObjectSymbol, RelocationTarget, pe,
    read::coff::ImageSymbol,
};
use std::collections::HashMap;

const RELOC_COUNT: usize = 2;
const MACHINE_WORD_BYTES: usize = size_of::<u64>();
const RAW_SYMBOL_BYTES: usize = pe::IMAGE_SIZEOF_SYMBOL;
pub(crate) const TARGET: &str = "x86_64-pc-windows-msvc";

// Copy only section payloads, names, auxiliary data, and semantic fields
// from the reference. The Vesper writer builds all the surrounding tables.
pub(crate) fn request(reference: &[u8]) -> Option<(Vec<u64>, Vec<u8>)> {
    let object::File::Coff(file) = object::File::parse(reference).ok()? else {
        return None;
    };
    if file.architecture() != Architecture::X86_64 {
        return None;
    }
    let symtab = file.coff_symbol_table();
    let header = file.coff_header();
    let mut words = vec![
        file.sections().count() as u64,
        symtab.iter().count() as u64,
        0,
        u64::from(header.characteristics.get(LE)),
    ];
    let mut bytes = Vec::new();
    let append = |out: &mut Vec<u8>, slice: &[u8]| {
        let at = out.len() as u64;
        out.extend_from_slice(slice);
        at
    };
    for section in file.sections() {
        let raw = section.coff_section();
        if raw.number_of_linenumbers.get(LE) != 0
            || raw.virtual_address.get(LE) != 0
            || raw.virtual_size.get(LE) != 0
        {
            return None;
        }
        let name = section.name_bytes().ok()?;
        words.extend([
            append(&mut bytes, name),
            name.len() as u64,
            append(&mut bytes, section.data().ok()?),
            u64::from(raw.size_of_raw_data.get(LE)),
            u64::from(raw.characteristics.get(LE)),
        ]);
    }
    let mut indices = HashMap::new();
    for (index, (raw_index, symbol)) in symtab.iter().enumerate() {
        let name = symbol.name(symtab.strings()).ok()?;
        let count = symbol.number_of_aux_symbols;
        let aux = if count == 0 {
            &[]
        } else {
            let start = (header.pointer_to_symbol_table.get(LE) as usize)
                .checked_add(raw_index.0.checked_add(1)?.checked_mul(RAW_SYMBOL_BYTES)?)?;
            let end = start.checked_add(usize::from(count) * RAW_SYMBOL_BYTES)?;
            reference.get(start..end)?
        };
        words.extend([
            append(&mut bytes, name),
            name.len() as u64,
            u64::from(symbol.value.get(LE)),
            u64::from(symbol.section_number.get(LE)),
            u64::from(symbol.typ.get(LE)),
            u64::from(symbol.storage_class),
            append(&mut bytes, aux),
            u64::from(count),
        ]);
        indices.insert(raw_index.0, index as u64);
    }
    for (index, section) in file.sections().enumerate() {
        if section.coff_section().number_of_relocations.get(LE) == 0 {
            continue;
        }
        for relocation in section.coff_relocations().ok()? {
            words[RELOC_COUNT] += 1;
            words.extend([
                index as u64,
                u64::from(relocation.virtual_address.get(LE)),
                *indices.get(&(relocation.symbol_table_index.get(LE) as usize))?,
                u64::from(relocation.typ.get(LE)),
            ]);
        }
    }
    Some((words, bytes))
}

pub(crate) fn candidate(words: &[u64], bytes: &[u8]) -> Vec<u8> {
    binding::x86_64_coff_object(words, bytes)
}

pub(crate) fn fixture(source: &str, optimize: bool) -> Vec<u8> {
    let parsed = vesper::parser::parse(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let checked = vesper::check::check(&parsed.module);
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
    vesper::native::object_with_options(&checked.world, "main", Some(TARGET), optimize)
        .unwrap()
        .0
}

fn windows_packet(packet: &[u8]) -> (&[u8], &[u8], &[u8]) {
    let (length, body) = packet.split_first_chunk::<MACHINE_WORD_BYTES>().unwrap();
    let (code, rest) = body.split_at(u64::from_le_bytes(*length) as usize);
    let (length, body) = rest.split_first_chunk::<MACHINE_WORD_BYTES>().unwrap();
    let (unwind, relocations) = body.split_at(u64::from_le_bytes(*length) as usize);
    (code, unwind, relocations)
}

fn swapped_fixture(source: &str, optimize: bool) -> (Vec<u8>, Vec<Vec<u8>>) {
    use std::{cell::RefCell, sync::Once};

    thread_local! {
        static CAPTURE: RefCell<Option<Vec<Vec<u8>>>> = const { RefCell::new(None) };
    }
    static INSTALL: Once = Once::new();
    INSTALL.call_once(|| {
        vesper::native::machine::install_windows_encoder(|words| {
            CAPTURE.with_borrow_mut(|capture| {
                let packets = capture.as_mut()?;
                let packet = binding::x86_64_windows_function(words);
                if packet.is_empty() {
                    return None;
                }
                packets.push(packet.clone());
                Some(packet)
            })
        })
        .unwrap();
    });
    CAPTURE.set(Some(Vec::new()));
    let object = fixture(source, optimize);
    let packets = CAPTURE.with(|capture| capture.take()).unwrap();
    (object, packets)
}

#[test]
fn coff_swap_uses_win64_leaves_and_preserves_unwind_rows() {
    const LEAF_SUFFIX: &str = "_weighted";
    const CALLER: &str = "main";
    const UNWIND_TABLE: &str = ".pdata";
    const UNWIND_DATA: &str = ".xdata";
    const UNWIND_RVA_FIELD: usize = 2 * size_of::<u32>();
    const PROGRAM: &str = "
fn weighted(a: u64, b: u64, c: u64, d: u64, e: u64, f: u64) -> u64 {
    wrapping_add(wrapping_add(wrapping_add(a, b), wrapping_sub(c, d)), wrapping_mul(e, f))
}
fn sum(n: u64) -> u64 {
    if n == 0 { weighted(3, 5, 7, 11, 13, 17) }
    else { wrapping_add(sum(wrapping_sub(n, 1)), n) }
}
fn main() -> u64 { wrapping_add(sum(7), 1) }
";

    for optimize in [true, false] {
        let baseline = fixture(PROGRAM, optimize);
        let (swapped, packets) = swapped_fixture(PROGRAM, optimize);
        assert!(
            packets
                .iter()
                .any(|packet| !windows_packet(packet).2.is_empty())
        );
        let emitted = packets
            .iter()
            .rev()
            .find(|packet| windows_packet(packet).2.is_empty())
            .unwrap();
        for (bytes, packet) in [(baseline, None), (swapped, Some(emitted))] {
            let file = object::File::parse(bytes.as_slice()).unwrap();
            let leaf = file
                .symbols()
                .find(|symbol| symbol.name().is_ok_and(|name| name.ends_with(LEAF_SUFFIX)))
                .unwrap();
            let pdata = file.section_by_name(UNWIND_TABLE).unwrap();
            let starts: HashMap<_, _> = pdata
                .relocations()
                .filter(|(offset, _)| {
                    offset.is_multiple_of(vesper::native::windows::RUNTIME_FUNCTION_SIZE as u64)
                })
                .filter_map(|(offset, relocation)| match relocation.target() {
                    RelocationTarget::Symbol(symbol) => {
                        Some((offset, file.symbol_by_index(symbol).ok()?))
                    }
                    _ => None,
                })
                .filter_map(|(offset, symbol)| Some((symbol.name().ok()?, offset as usize)))
                .collect();
            assert!(starts.contains_key(CALLER), "{starts:?}");
            let Some(packet) = packet else { continue };
            let (code, unwind, _) = windows_packet(packet);
            let section = file
                .section_by_index(leaf.section_index().unwrap())
                .unwrap();
            let start = (leaf.address() - section.address()) as usize;
            assert_eq!(&section.data().unwrap()[start..start + code.len()], code);
            assert!(section.relocations().any(|(_, relocation)| {
                relocation.flags()
                    == object::RelocationFlags::Coff {
                        typ: pe::IMAGE_REL_AMD64_REL32,
                    }
            }));
            let row = starts.get(leaf.name().unwrap()).copied();
            if optimize {
                assert!(row.is_none());
                assert!(unwind.is_empty());
            } else {
                let field = row.unwrap() + UNWIND_RVA_FIELD;
                let offset =
                    u32::from_le_bytes(*pdata.data().unwrap()[field..].first_chunk().unwrap())
                        as usize;
                let xdata = file.section_by_name(UNWIND_DATA).unwrap();
                assert!(!unwind.is_empty());
                assert_eq!(
                    &xdata.data().unwrap()[offset..offset + unwind.len()],
                    unwind
                );
            }
        }
    }
}

#[test]
fn coff_imported_calls_retain_reference_pointer_relocations() {
    const PROGRAM: &str = include_str!("../../../tests/fixtures/regions/accounting.ves");
    const IMPORT: &str = "free";
    const REFERENCE_POINTER: &str = ".refptr.free";
    const REFERENCE_CALL: [u8; 2] = [0xff, 0x15];
    const FUNCTION_REFERENCE_RELOCATION: u64 = 10;
    let baseline = fixture(PROGRAM, true);
    let (swapped, packets) = swapped_fixture(PROGRAM, true);
    assert!(packets.iter().any(|packet| {
        let (code, _, relocations) = windows_packet(packet);
        let (records, _) = relocations.as_chunks::<{ 3 * MACHINE_WORD_BYTES }>();
        records.iter().any(|record| {
            let ([offset, kind, _], _) = record.as_chunks::<MACHINE_WORD_BYTES>() else {
                unreachable!()
            };
            let offset = u64::from_le_bytes(*offset) as usize;
            u64::from_le_bytes(*kind) == FUNCTION_REFERENCE_RELOCATION
                && code.get(offset.saturating_sub(REFERENCE_CALL.len())..offset)
                    == Some(REFERENCE_CALL.as_slice())
        })
    }));
    for bytes in [&baseline, &swapped] {
        let file = object::File::parse(bytes.as_slice()).unwrap();
        let imported = file
            .symbols()
            .find(|symbol| symbol.name() == Ok(IMPORT))
            .unwrap();
        assert!(imported.is_undefined());
        let reference = file
            .symbols()
            .find(|symbol| symbol.name() == Ok(REFERENCE_POINTER))
            .unwrap();
        let section = file
            .section_by_index(reference.section_index().unwrap())
            .unwrap();
        let absolute = object::RelocationFlags::Coff {
            typ: pe::IMAGE_REL_AMD64_ADDR64,
        };
        assert!(section.relocations().any(|(offset, relocation)| {
            offset == reference.address() - section.address()
                && relocation.flags() == absolute
                && relocation.target() == RelocationTarget::Symbol(imported.index())
        }));
        let relative = object::RelocationFlags::Coff {
            typ: pe::IMAGE_REL_AMD64_REL32,
        };
        assert!(
            file.section_by_name(".text")
                .unwrap()
                .relocations()
                .any(|(_, relocation)| {
                    relocation.flags() == relative
                        && relocation.target() == RelocationTarget::Symbol(reference.index())
                })
        );
    }
}

#[test]
fn coff_matches_cranelift_sections_relocations_and_windows_unwind() {
    let baseline = fixture(include_str!("../../../examples/fibonacci.ves"), true);
    let (mut words, bytes) = request(&baseline).unwrap();
    let generated = candidate(&words, &bytes);
    assert_eq!(request(&generated), Some((words.clone(), bytes.clone())));
    let file = object::File::parse(generated.as_slice()).unwrap();
    for name in [".text", ".pdata", ".xdata"] {
        assert!(file.section_by_name(name).is_some(), "{name}");
    }
    let pdata = file.section_by_name(".pdata").unwrap();
    assert!(pdata.relocations().any(|(_, relocation)| {
        relocation.flags()
            == object::RelocationFlags::Coff {
                typ: pe::IMAGE_REL_AMD64_ADDR32NB,
            }
    }));
    words[RELOC_COUNT] += 1;
    assert!(candidate(&words, &bytes).is_empty());
}
