//! Compares two ELF relocatable objects that differ only in how the code is
//! sectioned: the Rust compiler's `vesper build` puts each function of an
//! executable in its own `.text.*` section (`function_sections`), while
//! Stage 2's executable object keeps them in one `.text`. The code, the
//! relocations against it and every other section must still agree.

use std::collections::BTreeMap;

const ELF_MAGIC: &[u8] = b"\x7fELF";
const ELF_HEADER_LEN: usize = 0x40;
const SECTION_ENTRY_OFFSET: usize = 0x3a;
const SECTION_TABLE_OFFSET: usize = 0x28;
const SECTION_COUNT_OFFSET: usize = 0x3c;
const SECTION_NAMES_OFFSET: usize = 0x3e;
const SECTION_HEADER_LEN: usize = 64;
const SYMBOL_LEN: usize = 24;
const RELOCATION_LEN: usize = 24;
const SHT_SYMTAB: u32 = 2;
const SHT_STRTAB: u32 = 3;
const SHT_RELA: u32 = 4;
const TEXT: &str = ".text";
const RELA_TEXT: &str = ".rela.text";
/// A section with neither code nor relocations compared as it is, and the
/// two string tables and the symbol table, which name sections.
const SKIPPED: [&str; 3] = [".symtab", ".strtab", ".shstrtab"];

struct Section<'a> {
    name: &'a str,
    kind: u32,
    align: u64,
    link: u32,
    data: &'a [u8],
}

fn word(bytes: &[u8], at: usize, len: usize) -> Result<u64, String> {
    let field = bytes.get(at..at + len).ok_or("truncated ELF")?;
    Ok(field.iter().rev().fold(0, |n, b| (n << 8) | u64::from(*b)))
}

fn c_string(table: &[u8], at: usize) -> Result<&str, String> {
    let rest = table.get(at..).ok_or("name outside its table")?;
    let end = rest
        .iter()
        .position(|b| *b == 0)
        .ok_or("unterminated name")?;
    std::str::from_utf8(&rest[..end]).map_err(|e| e.to_string())
}

fn sections(object: &[u8]) -> Result<Vec<Section<'_>>, String> {
    if !object.starts_with(ELF_MAGIC) || object.len() < ELF_HEADER_LEN {
        return Err("not an ELF object".into());
    }
    let table = word(object, SECTION_TABLE_OFFSET, 8)? as usize;
    let entry = word(object, SECTION_ENTRY_OFFSET, 2)? as usize;
    let count = word(object, SECTION_COUNT_OFFSET, 2)? as usize;
    let names = word(object, SECTION_NAMES_OFFSET, 2)? as usize;
    let header = |index: usize| table + index * entry;
    let slice = |index: usize| -> Result<&[u8], String> {
        let at = header(index);
        let offset = word(object, at + 24, 8)? as usize;
        let size = word(object, at + 32, 8)? as usize;
        object
            .get(offset..offset + size)
            .ok_or("section outside the file".into())
    };
    let name_table = slice(names)?;
    let mut all = Vec::new();
    for index in 0..count {
        let at = header(index);
        if entry < SECTION_HEADER_LEN {
            return Err("short section header".into());
        }
        all.push(Section {
            name: c_string(name_table, word(object, at, 4)? as usize)?,
            kind: word(object, at + 4, 4)? as u32,
            align: word(object, at + 48, 8)?,
            link: word(object, at + 40, 4)? as u32,
            data: slice(index)?,
        });
    }
    Ok(all)
}

/// The relocations of the `.rela.text*` sections, in order, as
/// `(type, symbol name, addend)` (their offsets depend on the sectioning).
fn relocations(all: &[Section<'_>]) -> Result<Vec<(u64, String, u64)>, String> {
    let mut found = Vec::new();
    for section in all
        .iter()
        .filter(|s| s.kind == SHT_RELA && s.name.starts_with(RELA_TEXT))
    {
        let symbols = all.get(section.link as usize).ok_or("no symbol table")?;
        if symbols.kind != SHT_SYMTAB {
            return Err("relocations without a symbol table".into());
        }
        let strings = all.get(symbols.link as usize).ok_or("no string table")?;
        if strings.kind != SHT_STRTAB {
            return Err("symbols without a string table".into());
        }
        let (entries, _) = section.data.as_chunks::<RELOCATION_LEN>();
        for entry in entries {
            let info = word(entry, 8, 8)?;
            let symbol = (info >> 32) as usize;
            let at = symbol * SYMBOL_LEN;
            let name = word(symbols.data, at, 4)? as usize;
            found.push((
                info & u64::from(u32::MAX),
                c_string(strings.data, name)?.to_owned(),
                word(entry, 16, 8)?,
            ));
        }
    }
    Ok(found)
}

/// The code of the `.text*` sections, in order, each padded to its alignment.
fn code(all: &[Section<'_>]) -> Vec<u8> {
    let mut text = Vec::new();
    for section in all
        .iter()
        .filter(|s| s.kind == 1 && s.name.starts_with(TEXT))
    {
        let align = section.align.max(1) as usize;
        text.resize(text.len().div_ceil(align) * align, 0);
        text.extend_from_slice(section.data);
    }
    text
}

/// `Ok` when the objects have the same code, relocations and other sections
/// (compared by name), whatever their sectioning.
pub fn same_code(ours: &[u8], theirs: &[u8]) -> Result<(), String> {
    let (ours, theirs) = (sections(ours)?, sections(theirs)?);
    if code(&ours) != code(&theirs) {
        return Err(format!(
            "code differs ({} and {} bytes)",
            code(&ours).len(),
            code(&theirs).len()
        ));
    }
    if relocations(&ours)? != relocations(&theirs)? {
        return Err(format!(
            "relocations differ: {:?} and {:?}",
            relocations(&ours)?,
            relocations(&theirs)?
        ));
    }
    let others = |all: &[Section<'_>]| -> BTreeMap<String, Vec<u8>> {
        all.iter()
            .filter(|s| !s.name.starts_with(TEXT) && !s.name.starts_with(RELA_TEXT))
            .filter(|s| !SKIPPED.contains(&s.name) && !s.name.is_empty())
            .map(|s| (s.name.to_owned(), s.data.to_vec()))
            .collect()
    };
    if others(&ours) != others(&theirs) {
        return Err(format!(
            "data sections differ: {:?} and {:?}",
            others(&ours).keys().collect::<Vec<_>>(),
            others(&theirs).keys().collect::<Vec<_>>()
        ));
    }
    Ok(())
}
