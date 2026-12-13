//! Check the actual link boundary independently of instruction selection,
//! layout and local symbol names for port objects and recording-linker builds.
use object::{
    Architecture, BinaryFormat, Object, ObjectKind, ObjectSection, ObjectSymbol, RelocationTarget,
    SectionKind,
};
use std::collections::BTreeSet;

const X86_LINUX: &str = "x86_64-unknown-linux-gnu";
pub(super) const ARM_LINUX: &str = "aarch64-unknown-linux-gnu";
pub(super) const RISCV_LINUX: &str = "riscv64gc-unknown-linux-gnu";
pub(super) const RISCV_BARE: &str = "riscv64imac-unknown-none-elf";
pub(super) const ARM_BARE: &str = "aarch64-unknown-none";
pub(super) const ARM_ELF: &str = "aarch64-unknown-none-elf";
const ARM_MAC: &str = "aarch64-apple-darwin";
const X86_MAC: &str = "x86_64-apple-darwin";
const X86_WINDOWS: &str = "x86_64-pc-windows-msvc";

/// Hosted targets qualified by both the Stage 2 native corpus and the
/// exported library ABI. Keep the output checks in `inspect` common to both.
pub(super) const HOSTED_TARGETS: [&str; 5] = [X86_LINUX, ARM_LINUX, X86_MAC, ARM_MAC, X86_WINDOWS];

pub(super) fn require_function(target: &str, bytes: &[u8], name: &str) -> Result<(), String> {
    let interface = inspect(bytes, target).map_err(|e| format!("{target}: {e}"))?;
    let symbol = match target {
        X86_MAC | ARM_MAC => format!("_{name}"),
        _ => name.to_owned(),
    };
    if !interface.functions.contains(symbol.as_str()) {
        return Err(format!(
            "{target}: missing exported function {symbol}, found {:?}",
            interface.functions
        ));
    }
    Ok(())
}

#[derive(Debug, Default, PartialEq)]
pub(super) struct Interface<'a> {
    riscv_abi: u32,
    pub(super) functions: BTreeSet<&'a str>,
    data: BTreeSet<&'a str>,
    pub(super) imports: BTreeSet<&'a str>,
}

pub(super) fn inspect<'a>(
    bytes: &'a [u8],
    target: &str,
) -> Result<Interface<'a>, Box<dyn std::error::Error>> {
    let expected = match target {
        X86_LINUX => (BinaryFormat::Elf, Architecture::X86_64),
        ARM_LINUX | ARM_BARE | ARM_ELF => (BinaryFormat::Elf, Architecture::Aarch64),
        RISCV_LINUX | RISCV_BARE => (BinaryFormat::Elf, Architecture::Riscv64),
        ARM_MAC => (BinaryFormat::MachO, Architecture::Aarch64),
        X86_MAC => (BinaryFormat::MachO, Architecture::X86_64),
        X86_WINDOWS => (BinaryFormat::Coff, Architecture::X86_64),
        _ => return Err(format!("missing object expectations for {target}").into()),
    };
    let file = object::File::parse(bytes)?;
    let actual = (file.format(), file.architecture());
    if actual != expected || file.kind() != ObjectKind::Relocatable || !file.is_little_endian() {
        return Err(format!(
            "expected a relocatable {target} object, got {actual:?} {:?}",
            file.kind()
        )
        .into());
    }
    let mut interface = Interface::default();
    if actual.1 == Architecture::Riscv64
        && let object::FileFlags::Elf { e_flags, .. } = file.flags()
    {
        interface.riscv_abi =
            e_flags & (object::elf::EF_RISCV_FLOAT_ABI | object::elf::EF_RISCV_RVE);
    }
    for symbol in file
        .symbols()
        .filter(|s| s.is_global() && s.is_definition())
    {
        let name = symbol.name()?;
        let section =
            file.section_by_index(symbol.section_index().ok_or("global without a section")?)?;
        let definitions = if section.kind() == SectionKind::Text {
            let offset = symbol
                .address()
                .checked_sub(section.address())
                .ok_or("function before section")?;
            let bytes = section.data()?.len() as u64;
            if offset >= bytes || symbol.size() > bytes - offset {
                return Err(format!("function {name} outside its text section").into());
            }
            &mut interface.functions
        } else {
            &mut interface.data
        };
        if name.is_empty() || !definitions.insert(name) {
            return Err(format!("empty or repeated global {name:?}").into());
        }
    }
    if interface.functions.is_empty() {
        return Err("object defines no external functions".into());
    }
    // Compare symbols reached by actual relocations. A declaration in the
    // symbol table alone is insufficient evidence of a foreign call.
    for section in file.sections() {
        for (offset, relocation) in section.relocations() {
            let width = u64::from(relocation.size().div_ceil(u8::BITS as u8)).max(1);
            if offset >= section.size() || width > section.size() - offset {
                return Err(format!("relocation outside {}", section.name()?).into());
            }
            match relocation.target() {
                RelocationTarget::Symbol(index) => {
                    let symbol = file.symbol_by_index(index)?;
                    if symbol.is_undefined() {
                        interface.imports.insert(symbol.name()?);
                    }
                }
                RelocationTarget::Section(index) => {
                    file.section_by_index(index)?;
                }
                RelocationTarget::Absolute => {}
                other => return Err(format!("unrecognized relocation target {other:?}").into()),
            }
        }
    }
    Ok(interface)
}

pub(super) fn compare(target: &str, ours: &[u8], reference: &[u8]) -> Result<(), String> {
    let ours = inspect(ours, target).map_err(|e| format!("candidate {target}: {e}"))?;
    let reference = inspect(reference, target).map_err(|e| format!("reference {target}: {e}"))?;
    if ours != reference {
        return Err(format!(
            "link interfaces differ for {target}: candidate {ours:?}, reference {reference:?}"
        ));
    }
    Ok(())
}

pub(super) fn fixture(export: &str, length: usize, import: Option<&str>) -> Vec<u8> {
    use object::write::{Object, Relocation, StandardSection, Symbol, SymbolSection};
    use object::{
        Architecture, BinaryFormat, Endianness, RelocationEncoding, RelocationFlags,
        RelocationKind, SymbolFlags, SymbolKind, SymbolScope,
    };
    let mut file = Object::new(BinaryFormat::Elf, Architecture::X86_64, Endianness::Little);
    let section = file.section_id(StandardSection::Text);
    file.append_section_data(section, &vec![0; length], 1);
    let symbol = |name: &str, section| Symbol {
        name: name.as_bytes().to_vec(),
        value: 0,
        size: 0,
        kind: SymbolKind::Text,
        scope: SymbolScope::Linkage,
        weak: false,
        section,
        flags: SymbolFlags::None,
    };
    file.add_symbol(symbol(export, SymbolSection::Section(section)));
    if let Some(name) = import {
        let external = file.add_symbol(symbol(name, SymbolSection::Undefined));
        let relocation = Relocation {
            offset: 0,
            symbol: external,
            addend: 0,
            flags: RelocationFlags::Generic {
                kind: RelocationKind::Absolute,
                encoding: RelocationEncoding::Generic,
                size: u64::BITS as u8,
            },
        };
        file.add_relocation(section, relocation).unwrap();
    }
    file.write().unwrap()
}

#[test]
fn sh7_compares_relocations_and_external_symbols_across_code_layouts() {
    let reference = fixture("main", 8, Some("external"));
    compare(
        X86_LINUX,
        &fixture("main", 12, Some("external")),
        &reference,
    )
    .unwrap();
    for candidate in [
        fixture("other", 8, Some("external")),
        fixture("main", 8, None),
        fixture("main", 1, Some("external")),
        Vec::new(),
    ] {
        assert!(compare(X86_LINUX, &candidate, &reference).is_err());
    }
    assert!(compare(ARM_LINUX, &reference, &reference).is_err());
}

#[test]
fn sh7_requires_a_target_specific_main_definition() {
    let object = fixture("main", 8, None);
    for target in HOSTED_TARGETS {
        assert_eq!(
            require_function(target, &object, "main").is_ok(),
            target == X86_LINUX,
            "{target}"
        );
    }
    let import = fixture("other", 8, Some("main"));
    assert!(require_function(X86_LINUX, &import, "main").is_err());
}
