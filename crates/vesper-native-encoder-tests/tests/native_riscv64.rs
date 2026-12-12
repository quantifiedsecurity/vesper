//! Cross-check the freestanding RV64 ELF writer without a RISC-V host.

use object::write::{Object as WriteObject, Relocation, Symbol, SymbolSection};
use object::{
    Architecture, BinaryFormat, Endianness, Object, ObjectKind, ObjectSection, ObjectSymbol,
    RelocationFlags, RelocationTarget, SectionKind, SymbolFlags, SymbolKind, SymbolScope, elf,
};
use vesper_native_encoder_tests::binding;

const CALLER: &[u8] = b"caller";
const CALLEE: &[u8] = b"callee";
const TEXT: u64 = 0;
const RODATA: u64 = 1;
const EXPORTED: u64 = 1;
const UNDEFINED: u64 = 2;
const NO_SECTION: u64 = u64::MAX;
const INSTRUCTION: u64 = size_of::<u32>() as u64;
const POINTER: u64 = size_of::<u64>() as u64;
const CALL_BYTES: u64 = 2 * INSTRUCTION;
const AUIPC_RA: u32 = 0x0000_0097;
const JALR_RA_RA: u32 = 0x0000_80e7;
const JALR_RA_T0: u32 = 0x0002_80e7;
const CALLER_ID: u64 = 0;
const CALLEE_ID: u64 = 1;

// Keep an address literal after the call as the freestanding backend does.
// A second absolute relocation lives in .rodata and has a signed addend.
fn payload() -> (Vec<u8>, Vec<u8>) {
    let mut code = AUIPC_RA.to_le_bytes().to_vec();
    code.extend(JALR_RA_RA.to_le_bytes());
    code.extend(0u64.to_le_bytes());
    (code, vec![0; POINTER as usize])
}

fn request() -> (Vec<u64>, Vec<u8>) {
    let (mut bytes, rodata) = payload();
    let text_size = bytes.len() as u64;
    bytes.extend(rodata);
    let mut words = vec![2, text_size, POINTER, POINTER, POINTER, 0, 0, 0, 0, 0, 0];
    for (name, size, kind, section) in [
        (CALLER, text_size, EXPORTED, TEXT),
        (CALLEE, 0, UNDEFINED, NO_SECTION),
    ] {
        words.extend([
            bytes.len() as u64,
            name.len() as u64,
            0,
            size,
            kind,
            section,
        ]);
        bytes.extend(name);
    }
    (words, bytes)
}

fn reference(call: u32) -> Vec<u8> {
    let (code, data) = payload();
    let mut obj = WriteObject::new(BinaryFormat::Elf, Architecture::Riscv64, Endianness::Little);
    let text = obj.add_section(vec![], b".text".to_vec(), SectionKind::Text);
    let rodata = obj.add_section(vec![], b".rodata".to_vec(), SectionKind::ReadOnlyData);
    obj.append_section_data(text, &code, POINTER);
    obj.append_section_data(rodata, &data, POINTER);
    let caller = obj.add_symbol(Symbol {
        name: CALLER.to_vec(),
        value: 0,
        size: code.len() as u64,
        kind: SymbolKind::Text,
        scope: SymbolScope::Dynamic,
        weak: false,
        section: SymbolSection::Section(text),
        flags: SymbolFlags::None,
    });
    let callee = obj.add_symbol(Symbol {
        name: CALLEE.to_vec(),
        value: 0,
        size: 0,
        kind: SymbolKind::Unknown,
        scope: SymbolScope::Unknown,
        weak: false,
        section: SymbolSection::Undefined,
        flags: SymbolFlags::None,
    });
    for (section, offset, symbol, r_type, addend) in [
        (text, 0, callee, call, 0),
        (
            text,
            CALL_BYTES,
            caller,
            elf::R_RISCV_64,
            INSTRUCTION as i64,
        ),
        (rodata, 0, callee, elf::R_RISCV_64, -(POINTER as i64)),
    ] {
        obj.add_relocation(
            section,
            Relocation {
                offset,
                symbol,
                addend,
                flags: RelocationFlags::Elf { r_type },
            },
        )
        .unwrap();
    }
    obj.write().unwrap()
}

fn relocations(file: &object::File<'_>, section: &str) -> Vec<(u64, String, RelocationFlags, i64)> {
    file.section_by_name(section)
        .unwrap()
        .relocations()
        .map(|(at, relocation)| {
            let RelocationTarget::Symbol(id) = relocation.target() else {
                panic!("expected a symbol relocation");
            };
            let symbol = file.symbol_by_index(id).unwrap();
            (
                at,
                symbol.name().unwrap().to_owned(),
                relocation.flags(),
                relocation.addend(),
            )
        })
        .collect()
}

#[test]
fn calls_and_absolute_addresses_match_the_object_writer() {
    for call in [elf::R_RISCV_CALL, elf::R_RISCV_CALL_PLT] {
        let (mut words, bytes) = request();
        words.extend([TEXT, 0, CALLEE_ID, u64::from(call), 0]);
        words.extend([
            TEXT,
            CALL_BYTES,
            CALLER_ID,
            u64::from(elf::R_RISCV_64),
            INSTRUCTION,
        ]);
        words.extend([
            RODATA,
            0,
            CALLEE_ID,
            u64::from(elf::R_RISCV_64),
            POINTER.wrapping_neg(),
        ]);
        let output = binding::riscv64_elf_object(&words, &bytes);
        let baseline = reference(call);
        let candidate = object::File::parse(output.as_slice()).unwrap();
        let expected = object::File::parse(baseline.as_slice()).unwrap();
        assert_eq!(candidate.kind(), ObjectKind::Relocatable);
        assert_eq!(candidate.architecture(), Architecture::Riscv64);
        assert_eq!(candidate.endianness(), Endianness::Little);
        assert_eq!(candidate.flags(), expected.flags());
        for name in [".text", ".rodata"] {
            let actual = candidate.section_by_name(name).unwrap();
            let oracle = expected.section_by_name(name).unwrap();
            assert_eq!(actual.data(), oracle.data());
            assert_eq!(actual.align(), oracle.align());
            assert_eq!(actual.flags(), oracle.flags());
            assert_eq!(relocations(&candidate, name), relocations(&expected, name));
        }
        for name in [CALLER, CALLEE] {
            let actual = candidate.symbol_by_name_bytes(name).unwrap();
            let oracle = expected.symbol_by_name_bytes(name).unwrap();
            assert_eq!(actual.is_undefined(), oracle.is_undefined());
            assert_eq!(actual.kind(), oracle.kind());
            assert_eq!(actual.address(), oracle.address());
            assert_eq!(actual.size(), oracle.size());
        }
    }
}

#[test]
fn malformed_or_unsupported_relocations_decline() {
    let call = u64::from(elf::R_RISCV_CALL_PLT);
    let (words, mut bytes) = request();
    for (section, at, kind) in [
        (TEXT, INSTRUCTION, call),              // not an AUIPC
        (TEXT, CALL_BYTES + INSTRUCTION, call), // truncated pair
        (TEXT, 1, call),
        (RODATA, 0, call),
        (RODATA, 1, u64::from(elf::R_RISCV_64)),
        (TEXT, 0, u64::from(elf::R_RISCV_PCREL_HI20)),
    ] {
        let mut invalid = words.clone();
        invalid.extend([section, at, CALLEE_ID, kind, 0]);
        assert!(binding::riscv64_elf_object(&invalid, &bytes).is_empty());
    }
    let mut mismatched = words;
    mismatched.extend([TEXT, 0, CALLEE_ID, call, 0]);
    bytes[INSTRUCTION as usize..CALL_BYTES as usize].copy_from_slice(&JALR_RA_T0.to_le_bytes());
    assert!(binding::riscv64_elf_object(&mismatched, &bytes).is_empty());
}
