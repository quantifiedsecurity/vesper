//! Relocatable object emission for the ABI v2 targets (ELF, Mach-O and COFF).
use object::{Architecture, Object, ObjectSection, ObjectSymbol, RelocationTarget};
use vesper_fiber_codegen::clif::PARK_SYMBOL;
use vesper_fiber_codegen::prototype::{
    CANCEL_REPARK_SYMBOL, NESTED_SYMBOL, OptLevel, PULSE_READ_SYMBOL, STALE_BASE_SYMBOL,
    emit_object,
};

fn check(triple: &str, arch: Architecture, call_reloc: u32) {
    for opt in [OptLevel::None, OptLevel::Speed] {
        let (bytes, clif) = emit_object(triple, opt).unwrap();
        assert!(clif.contains("call fn0"));
        let file = object::File::parse(&*bytes).unwrap();
        assert_eq!(file.architecture(), arch);
        assert_eq!(file.format(), object::BinaryFormat::Elf);
        for name in [
            PULSE_READ_SYMBOL,
            NESTED_SYMBOL,
            STALE_BASE_SYMBOL,
            CANCEL_REPARK_SYMBOL,
        ] {
            let sym = file
                .symbols()
                .find(|s| s.name() == Ok(name))
                .unwrap_or_else(|| panic!("{triple}: missing {name}"));
            assert!(sym.is_definition() && sym.is_global(), "{triple}: {name}");
            assert!(sym.size() > 0);
        }
        let park = file
            .symbols()
            .find(|s| s.name() == Ok(PARK_SYMBOL))
            .expect("park import");
        assert!(park.is_undefined());
        // PIC objects call the import through the GOT: one GOT relocation
        // per park site.
        let text = file.section_by_name(".text").unwrap();
        let calls = text
            .relocations()
            .filter(|(_, r)| {
                r.target() == RelocationTarget::Symbol(park.index())
                    && matches!(r.flags(), object::RelocationFlags::Elf { r_type } if r_type == call_reloc)
            })
            .count();
        // pulse_read: 2 parks, nested: 2, stale_base: 1, cancel_repark: 2.
        assert_eq!(calls, 7, "{triple} {opt:?}");
    }
}

#[test]
fn aarch64_object_imports_park_through_the_got() {
    check(
        "aarch64-unknown-linux-gnu",
        Architecture::Aarch64,
        object::elf::R_AARCH64_ADR_GOT_PAGE,
    );
}

#[test]
fn x86_64_object_imports_park_through_the_got() {
    check(
        "x86_64-unknown-linux-gnu",
        Architecture::X86_64,
        object::elf::R_X86_64_GOTPCREL,
    );
}

#[test]
fn unsupported_targets_are_rejected() {
    assert!(emit_object("riscv64gc-unknown-linux-gnu", OptLevel::None).is_err());
    assert!(emit_object("not a triple", OptLevel::None).is_err());
}

/// Darwin AArch64: Mach-O, underscore-prefixed C symbols, the Apple arm64
/// calling convention, and GOT-indirect calls to the park import.
#[test]
fn aarch64_darwin_object_is_macho_and_imports_park_through_the_got() {
    for opt in [OptLevel::None, OptLevel::Speed] {
        let (bytes, clif) = emit_object("aarch64-apple-darwin", opt).unwrap();
        assert!(clif.contains("apple_aarch64"), "{clif}");
        assert!(!clif.contains("system_v"));
        let file = object::File::parse(&*bytes).unwrap();
        assert_eq!(file.architecture(), Architecture::Aarch64);
        assert_eq!(file.format(), object::BinaryFormat::MachO);
        for name in [
            PULSE_READ_SYMBOL,
            NESTED_SYMBOL,
            STALE_BASE_SYMBOL,
            CANCEL_REPARK_SYMBOL,
        ] {
            let mangled = format!("_{name}");
            let sym = file
                .symbols()
                .find(|s| s.name() == Ok(mangled.as_str()))
                .unwrap_or_else(|| panic!("missing {mangled}"));
            assert!(sym.is_definition() && sym.is_global(), "{mangled}");
        }
        let park_name = format!("_{PARK_SYMBOL}");
        let park = file
            .symbols()
            .find(|s| s.name() == Ok(park_name.as_str()))
            .expect("park import");
        assert!(park.is_undefined());
        let text = file.section_by_name("__text").unwrap();
        let got_pages = text
            .relocations()
            .filter(|(_, r)| {
                r.target() == RelocationTarget::Symbol(park.index())
                    && matches!(
                        r.flags(),
                        object::RelocationFlags::MachO { r_type, .. }
                            if r_type == object::macho::ARM64_RELOC_GOT_LOAD_PAGE21
                    )
            })
            .count();
        assert_eq!(got_pages, 7, "{opt:?}");
    }
}

// Compare the entire function even for Mach-O and COFF, whose symbol tables
// have no size field. The following entry gives the end of the allocation.
fn nested_bytes(name: &str) -> Vec<u8> {
    let declaration = format!("def {name} : List UInt8 := [");
    let [_, body] = include_str!("../../../../crates/vesper-fiber-abi/tests/NestedAllocation.lean")
        .split(&declaration)
        .collect::<Vec<_>>()
        .try_into()
        .expect("exactly one declaration");
    body.split_once(']')
        .unwrap()
        .0
        .split(',')
        .map(|byte| u8::from_str_radix(byte.trim().strip_prefix("0x").unwrap(), 16).unwrap())
        .collect()
}

#[test]
fn nested_allocations_match_lean() {
    use object::{BinaryFormat, RelocationFlags, elf, macho, pe};
    const ARM_BODY: &str = "armCode";
    const SYSV_BODY: &str = "sysvCode";
    const WINDOWS_BODY: &str = "windowsCode";
    const WINDOWS_POINTER: &str = ".refptr.";
    const ARM_PAGES: [u64; 2] = [0x44, 0xc4];
    const ARM_INSTRUCTION_BYTES: u64 = 4;
    const WINDOWS_REFS: [u64; 2] = [0x50, 0xd4];
    const SYSV_REFS: [u64; 2] = [0x57, 0xda];
    const RIP_ADDEND: i64 = -(size_of::<i32>() as i64);
    for (target, body, format) in [
        ("aarch64-unknown-linux-gnu", ARM_BODY, BinaryFormat::Elf),
        ("aarch64-apple-darwin", ARM_BODY, BinaryFormat::MachO),
        ("x86_64-unknown-linux-gnu", SYSV_BODY, BinaryFormat::Elf),
        ("x86_64-pc-windows-msvc", WINDOWS_BODY, BinaryFormat::Coff),
    ] {
        let expected = nested_bytes(body);
        for opt in [OptLevel::Speed, OptLevel::None] {
            let (bytes, _) = emit_object(target, opt).unwrap();
            let file = object::File::parse(&*bytes).unwrap();
            assert_eq!(file.format(), format);
            let symbol = |name: &str| {
                let name = if format == BinaryFormat::MachO {
                    format!("_{name}")
                } else {
                    name.to_owned()
                };
                file.symbol_by_name(&name).expect("missing symbol")
            };
            let nested = symbol(NESTED_SYMBOL);
            let next = symbol(STALE_BASE_SYMBOL);
            assert!(nested.is_definition() && nested.is_global());
            assert_eq!(nested.section_index(), next.section_index());
            let text = file
                .section_by_index(nested.section_index().unwrap())
                .unwrap();
            let size = next.address().checked_sub(nested.address()).unwrap();
            if format == BinaryFormat::Elf {
                assert_eq!(size, nested.size());
            }
            assert_eq!(
                text.data_range(nested.address(), size).unwrap().unwrap(),
                expected,
                "{target} {opt:?}"
            );

            // A placeholder address in a relocatable instruction is not
            // sufficient. Both calls must actually resolve to the park import.
            let park = symbol(PARK_SYMBOL);
            assert!(park.is_undefined());
            let imported = if format == BinaryFormat::Coff {
                let ptr = symbol(&format!("{WINDOWS_POINTER}{PARK_SYMBOL}"));
                let data = file.section_by_index(ptr.section_index().unwrap()).unwrap();
                let mut relocs = data.relocations();
                let (pos, r) = relocs.next().unwrap();
                assert_eq!(pos + data.address(), ptr.address());
                assert_eq!(r.target(), RelocationTarget::Symbol(park.index()));
                assert_eq!(r.addend(), 0);
                assert_eq!(
                    data.data_range(ptr.address(), size_of::<u64>() as u64)
                        .unwrap()
                        .unwrap(),
                    0u64.to_le_bytes()
                );
                assert!(matches!(
                    r.flags(),
                    RelocationFlags::Coff {
                        typ: pe::IMAGE_REL_AMD64_ADDR64
                    }
                ));
                assert!(relocs.next().is_none());
                ptr.index()
            } else {
                park.index()
            };
            let mut seen = vec![];
            for (offset, relocation) in text.relocations() {
                let address = text.address() + offset;
                if !(nested.address()..next.address()).contains(&address) {
                    continue;
                }
                assert_eq!(relocation.target(), RelocationTarget::Symbol(imported));
                let at = address - nested.address();
                let expected_addend = if body == ARM_BODY { 0 } else { RIP_ADDEND };
                assert_eq!(relocation.addend(), expected_addend);
                let page = ARM_PAGES.contains(&at);
                match relocation.flags() {
                    RelocationFlags::Elf { r_type } if body == SYSV_BODY => {
                        assert_eq!(r_type, elf::R_X86_64_GOTPCREL)
                    }
                    RelocationFlags::Elf { r_type } => assert_eq!(
                        r_type,
                        if page {
                            elf::R_AARCH64_ADR_GOT_PAGE
                        } else {
                            elf::R_AARCH64_LD64_GOT_LO12_NC
                        }
                    ),
                    RelocationFlags::MachO { r_type, .. } => assert_eq!(
                        r_type,
                        if page {
                            macho::ARM64_RELOC_GOT_LOAD_PAGE21
                        } else {
                            macho::ARM64_RELOC_GOT_LOAD_PAGEOFF12
                        }
                    ),
                    RelocationFlags::Coff { typ } => assert_eq!(typ, pe::IMAGE_REL_AMD64_REL32),
                    flags => panic!("unexpected relocation: {flags:?}"),
                }
                seen.push(at);
            }
            seen.sort_unstable();
            match body {
                ARM_BODY => assert_eq!(
                    seen,
                    ARM_PAGES
                        .map(|p| [p, p + ARM_INSTRUCTION_BYTES])
                        .as_flattened()
                ),
                SYSV_BODY => assert_eq!(seen, SYSV_REFS),
                WINDOWS_BODY => assert_eq!(seen, WINDOWS_REFS),
                _ => unreachable!(),
            }
        }
    }
}
