//! Compare Win64 exception metadata at the relocatable-object boundary.
use super::{
    Backend, FIXTURES, OBJECT_DECLINES, checked, fixtures, foreign_object, qualification_inputs,
    stage2,
};
use object::{
    Object, ObjectSection, ObjectSymbol, RelocationFlags, RelocationTarget, SectionKind,
    SymbolKind, pe,
};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::Command;

const WINDOWS: &str = "x86_64-pc-windows-msvc";
const TEXT: &str = ".text";
const PDATA: &str = ".pdata";
const XDATA: &str = ".xdata";
const RDATA: &str = ".rdata";
const REFPTR: &str = ".Lrefptr.";
const RVA: usize = size_of::<u32>();
const RUNTIME_FUNCTION: usize = 3 * RVA;
const HEADER: usize = 4;
const SLOT: usize = size_of::<u16>();
const WORD: usize = size_of::<u64>();
const VECTOR: usize = size_of::<u128>();
const VERSION_ONE_NO_HANDLER: u8 = 1;
const PUSH_NONVOL: u8 = 0;
const ALLOC_LARGE: u8 = 1;
const ALLOC_SMALL: u8 = 2;
const SET_FPREG: u8 = 3;
const SAVE_NONVOL: u8 = 4;
const SAVE_XMM128: u8 = 8;
const INFO_SHIFT: u8 = 4;
const OP_MASK: u8 = 0xf;
const RBP: u8 = 5;
const NONVOLATILE: &[u8] = &[3, RBP, 6, 7, 12, 13, 14, 15];
const FIRST_SAVED_XMM: u8 = 6;
const FRAME_POINTER: &[u8] = &[0x55, 0x48, 0x89, 0xe5];
const SUB_SHORT: &[u8] = &[0x48, 0x83, 0xec];
const SUB_LONG: &[u8] = &[0x48, 0x81, 0xec];
const PROBE: &[u8] = &[0x48, 0x89, 0x84, 0x24];
const PAGE: usize = 4096;
const CALL_REL32: u8 = 0xe8;
const CALL_RIP: &[u8] = &[0xff, 0x15];

type Check<T> = Result<T, Box<dyn std::error::Error>>;

// Both writers use a single .text section. The three fields are implicit
// addends, so interpreting raw .pdata as already linked would alias every
// function at zero. Resolve each image-relative relocation independently.
type Frames<'a> = BTreeMap<usize, (usize, &'a [u8])>;

fn rows<'a>(file: &object::File<'a>) -> Check<Frames<'a>> {
    let mut result = BTreeMap::new();
    let (pdata, xdata) = match (file.section_by_name(PDATA), file.section_by_name(XDATA)) {
        (None, None) => return Ok(result),
        (Some(p), Some(x)) => (p, x),
        _ => return Err("incomplete .pdata/.xdata pair".into()),
    };
    let table = pdata.data()?;
    let programs = xdata.data()?;
    if table.is_empty()
        || !table.len().is_multiple_of(RUNTIME_FUNCTION)
        || pdata.align() < RVA as u64
        || xdata.align() < RVA as u64
        || xdata.relocations().next().is_some()
    {
        return Err("invalid or empty Win64 unwind sections".into());
    }
    let mut cells = BTreeMap::new();
    for (at, reloc) in pdata.relocations() {
        let RelocationTarget::Symbol(id) = reloc.target() else {
            return Err("non-symbol unwind relocation".into());
        };
        if !matches!(
            reloc.flags(),
            RelocationFlags::Coff {
                typ: pe::IMAGE_REL_AMD64_ADDR32NB
            }
        ) || cells
            .insert(at as usize, file.symbol_by_index(id)?)
            .is_some()
        {
            return Err(format!("invalid or duplicate unwind relocation at {at}").into());
        }
    }
    let mut next_info = 0;
    let mut previous_end = 0;
    for start in (0..table.len()).step_by(RUNTIME_FUNCTION) {
        let mut resolve = |at, section: &str| -> Check<usize> {
            let symbol = cells.remove(&at).ok_or("missing unwind relocation")?;
            if symbol.section_index()
                != Some(
                    file.section_by_name(section)
                        .ok_or("missing target")?
                        .index(),
                )
            {
                return Err(format!("wrong unwind target at {at}, expected {section}").into());
            }
            let addend = u32::from_le_bytes(table[at..at + RVA].try_into()?);
            Ok(usize::try_from(symbol.address() + u64::from(addend))?)
        };
        let begin = resolve(start, TEXT)?;
        let end = resolve(start + RVA, TEXT)?;
        let info = resolve(start + RUNTIME_FUNCTION - RVA, XDATA)?;
        if begin < previous_end || begin >= end || info != next_info {
            return Err(format!("invalid unwind row {begin}..{end} at {info}").into());
        }
        let [_, _, count, _] = *programs[info..]
            .first_chunk::<HEADER>()
            .ok_or("truncated UNWIND_INFO")?;
        next_info += (HEADER + usize::from(count) * SLOT).next_multiple_of(RVA);
        let record = programs
            .get(info..next_info)
            .ok_or("truncated unwind codes")?;
        result.insert(begin, (end, record));
        previous_end = end;
    }
    if !cells.is_empty() || next_info != programs.len() {
        return Err("orphan unwind relocations or .xdata records".into());
    }
    Ok(result)
}

// Reconstruct the SH7 prologue from the unwind codes. The offsets must
// identify actual instruction ends, even for guard probes and high registers.
fn allocation(bytes: usize) -> Vec<u8> {
    let mut out = Vec::new();
    for page in (PAGE..bytes).step_by(PAGE) {
        out.extend(PROBE);
        out.extend((-(page as i32)).to_le_bytes());
    }
    if bytes <= i8::MAX as usize {
        out.extend(SUB_SHORT);
        out.push(bytes as u8);
    } else {
        out.extend(SUB_LONG);
        out.extend((bytes as u32).to_le_bytes());
    }
    out
}

fn store(register: u8, xmm: bool, offset: usize) -> Vec<u8> {
    const EXTENDED: u8 = 8;
    const REX_R: u8 = 0x44;
    const REX_W: u8 = 0x48;
    const REX_WR: u8 = 0x4c;
    const MOV: u8 = 0x89;
    const MOVUPS: &[u8] = &[0x0f, 0x11];
    const MODRM_SIB: u8 = 4;
    const SIB_RSP: u8 = 0x24;
    const REG_SHIFT: u8 = 3;
    const DISP8: u8 = 0x40;
    const DISP32: u8 = 0x80;
    let mut out = Vec::new();
    if xmm {
        if register >= EXTENDED {
            out.push(REX_R);
        }
        out.extend(MOVUPS);
    } else {
        out.extend([if register >= EXTENDED { REX_WR } else { REX_W }, MOV]);
    }
    let (mode, width) = if offset == 0 {
        (0, 0)
    } else if offset <= i8::MAX as usize {
        (DISP8, size_of::<u8>())
    } else {
        (DISP32, size_of::<u32>())
    };
    out.extend([
        mode | ((register % EXTENDED) << REG_SHIFT) | MODRM_SIB,
        SIB_RSP,
    ]);
    out.extend(&(offset as u32).to_le_bytes()[..width]);
    out
}

fn validate(code: &[u8], record: &[u8], sh7: bool) -> Check<()> {
    let [version, length, count, frame] =
        *record.first_chunk::<HEADER>().ok_or("missing header")?;
    let mut end = usize::from(length);
    if version != VERSION_ONE_NO_HANDLER
        || end >= code.len()
        || count == 0
        || frame != if sh7 { 0 } else { RBP }
    {
        return Err("invalid version, flags, prologue size or frame register".into());
    }
    let mut slots = record[HEADER..].as_chunks::<SLOT>().0[..usize::from(count)]
        .iter()
        .peekable();
    let mut first_save = usize::MAX;
    let mut saved_end = 0;
    let mut saved = BTreeSet::new();
    let mut allocated = false;
    while let Some(&[at, operation]) = slots.next() {
        if at == 0 || usize::from(at) != end {
            return Err("unwind codes do not describe the prologue in reverse order".into());
        }
        let op = operation & OP_MASK;
        let info = operation >> INFO_SHIFT;
        let mut scale = |unit| -> Check<usize> {
            Ok(usize::from(u16::from_le_bytes(
                *slots.next().ok_or("missing unwind operand")?,
            )) * unit)
        };
        let instruction = match op {
            ALLOC_SMALL | ALLOC_LARGE if sh7 => {
                let bytes = if op == ALLOC_SMALL {
                    (usize::from(info) + 1) * WORD
                } else if info == 0 {
                    scale(WORD)?
                } else {
                    return Err("invalid large allocation".into());
                };
                if slots.peek().is_some() || bytes == 0 || saved_end > bytes {
                    return Err("invalid unwind frame allocation".into());
                }
                allocated = true;
                allocation(bytes)
            }
            SAVE_NONVOL | SAVE_XMM128 => {
                let xmm = op == SAVE_XMM128;
                let width = if xmm { VECTOR } else { WORD };
                let offset = scale(width)?;
                if (if xmm {
                    info < FIRST_SAVED_XMM
                } else {
                    !NONVOLATILE.contains(&info)
                }) || !saved.insert((op, info))
                {
                    return Err("invalid or repeated nonvolatile register".into());
                }
                if sh7 {
                    if offset + width > first_save {
                        return Err("overlapping register saves".into());
                    }
                    first_save = offset;
                    saved_end = saved_end.max(offset + width);
                }
                store(info, xmm, offset)
            }
            SET_FPREG if !sh7 && info == 0 && end == FRAME_POINTER.len() => {
                FRAME_POINTER[1..].to_vec()
            }
            PUSH_NONVOL if !sh7 && info == RBP && end == 1 => FRAME_POINTER[..1].to_vec(),
            _ => return Err(format!("unexpected unwind operation {operation:#x}").into()),
        };
        let start = slots.peek().map_or(0, |slot| usize::from(slot[0]));
        if start >= end
            || (sh7 || matches!(op, SET_FPREG | PUSH_NONVOL)) && code[start..end] != instruction
        {
            return Err(format!(
                "unwind operation {operation:#x} disagrees with prologue at {end}"
            )
            .into());
        }
        end = start;
    }
    if sh7 && !allocated || !sh7 && !code.starts_with(FRAME_POINTER) {
        return Err("missing unwind frame setup".into());
    }
    Ok(())
}

// A PC-relative indirect call needs a local pointer cell, otherwise the
// processor interprets a function's opening bytes as an address. Check
// both relocation edges and the implicit addend before linking.
fn check_references(file: &object::File<'_>) -> Check<usize> {
    let mut cells = BTreeMap::new();
    let mut targets = BTreeSet::new();
    for symbol in file.symbols() {
        let Some(target) = symbol.name()?.strip_prefix(REFPTR) else {
            continue;
        };
        let target = target.parse::<usize>()?;
        let data = file.section_by_name(RDATA).ok_or("missing .rdata")?;
        let at = usize::try_from(symbol.address())?;
        if !symbol.is_local()
            || symbol.section_index() != Some(data.index())
            || data.align() < WORD as u64
            || !at.is_multiple_of(WORD)
            || data.data()?.get(at..at + WORD) != Some(&[0; WORD])
            || !targets.insert(target)
        {
            return Err("invalid or duplicate COFF reference cell".into());
        }
        let mut entries = data
            .relocations()
            .filter(|(offset, _)| *offset == symbol.address());
        let (_, relocation) = entries.next().ok_or("missing COFF reference relocation")?;
        let RelocationTarget::Symbol(id) = relocation.target() else {
            return Err("non-symbol COFF reference".into());
        };
        if id.0 != target
            || file.symbol_by_index(id)?.name()?.starts_with(REFPTR)
            || entries.next().is_some()
            || !matches!(
                relocation.flags(),
                RelocationFlags::Coff {
                    typ: pe::IMAGE_REL_AMD64_ADDR64
                }
            )
        {
            return Err("invalid COFF reference relocation".into());
        }
        cells.insert(symbol.index().0, false);
    }
    let text = file.section_by_name(TEXT).ok_or("missing .text")?;
    let code = text.data()?;
    for (offset, relocation) in text.relocations() {
        let RelocationTarget::Symbol(id) = relocation.target() else {
            return Err("non-symbol code relocation".into());
        };
        let at = usize::try_from(offset)?;
        if let Some(used) = cells.get_mut(&id.0) {
            if !matches!(
                relocation.flags(),
                RelocationFlags::Coff {
                    typ: pe::IMAGE_REL_AMD64_REL32
                }
            ) {
                return Err("invalid reference cell access".into());
            }
            *used = true;
        } else if code[..at].ends_with(CALL_RIP) {
            return Err("indirect call bypassed reference cell".into());
        }
    }
    if cells.values().any(|used| !used) {
        return Err("unreferenced COFF reference cell".into());
    }
    Ok(cells.len())
}

// Win64 permits no RUNTIME_FUNCTION for a frameless leaf. SH7 always puts
// probes and SUB RSP at the very start of a framed function. A direct call
// also requires an allocated frame (including the caller's shadow space).
fn coverage(bytes: &[u8], sh7: bool) -> Check<(BTreeSet<&str>, usize)> {
    let exports = foreign_object::inspect(bytes, WINDOWS)?.functions;
    let file = object::File::parse(bytes)?;
    let text = file.section_by_name(TEXT).ok_or("missing .text")?;
    if text.kind() != SectionKind::Text {
        return Err("non-executable .text".into());
    }
    let code = text.data()?;
    let mut frames = rows(&file)?;
    let count = frames.len();
    let mut entries = BTreeMap::new();
    for symbol in file
        .symbols()
        .filter(|s| s.kind() == SymbolKind::Text && s.is_definition())
    {
        let at = usize::try_from(symbol.address())?;
        if at >= code.len()
            || symbol.section_index() != Some(text.index())
            || entries
                .insert(at, (symbol.name()?, symbol.is_global()))
                .is_some()
        {
            return Err(format!("invalid or duplicate function at {at}").into());
        }
    }
    let calls = text
        .relocations()
        .filter_map(|(at, _)| {
            let prefix = &code[..at as usize];
            (prefix.ends_with(&[CALL_REL32]) || prefix.ends_with(CALL_RIP)).then_some(at as usize)
        })
        .collect::<BTreeSet<_>>();
    let mut covered = BTreeSet::new();
    let mut functions = entries.into_iter().peekable();
    while let Some((start, (name, global))) = functions.next() {
        let limit = functions.peek().map_or(code.len(), |entry| entry.0);
        let body = &code[start..limit];
        if let Some((end, record)) = frames.remove(&start) {
            if end > limit || code[end..limit].iter().any(|&byte| byte != 0) {
                return Err(format!("{name}: unwind range does not cover the function").into());
            }
            validate(&code[start..end], record, sh7).map_err(|e| format!("{name}: {e}"))?;
        } else if !sh7
            || body.starts_with(SUB_SHORT)
            || body.starts_with(SUB_LONG)
            || body.starts_with(PROBE)
            || body.starts_with(FRAME_POINTER)
            || calls.range(start..limit).next().is_some()
        {
            return Err(format!("{name}: missing unwind record for a framed function").into());
        }
        if global {
            covered.insert(name);
        }
    }
    if !frames.is_empty() || covered != exports {
        return Err("unmatched .pdata rows or uncovered exports".into());
    }
    Ok((covered, count))
}

fn compare(
    builder: &Path,
    wasmtime: &Path,
    compiler: &Path,
    name: &str,
    scratch: &Path,
) -> Check<(usize, usize)> {
    let package = fixtures().join(name);
    let dir = scratch.join(name);
    std::fs::create_dir_all(&dir)?;
    let object = dir.join("stage2.obj");
    let reference = dir.join("rust.obj");
    checked(
        Command::new(compiler)
            .args(["emit", "--emit", "object", "--target", WINDOWS])
            .arg(&package)
            .arg("-o")
            .arg(&reference),
    )?;
    let theirs = std::fs::read(&reference)?;
    let (reference, _) = coverage(&theirs, false).map_err(|e| format!("Rust: {e}"))?;
    let built = stage2::build_executable(&stage2::ExeRequest {
        builder,
        wasmtime,
        package: &package,
        target: WINDOWS,
        object: &object,
        scratch: &dir.join("scratch"),
    })?;
    if built.object != 0 {
        let why = OBJECT_DECLINES
            .get(built.object as usize)
            .copied()
            .unwrap_or("unknown reason");
        return Err(format!("declined ({why}): {}", built.error.trim_end()).into());
    }
    let ours = std::fs::read(&object)?;
    let (candidate, frames) = coverage(&ours, true).map_err(|e| format!("SH7: {e}"))?;
    if candidate != reference {
        return Err(format!("unwindable exports differ: {candidate:?} vs {reference:?}").into());
    }
    Ok((frames, check_references(&object::File::parse(&*ours)?)?))
}

#[test]
fn sh7_windows_unwind_matches_rust() {
    if Backend::from_environment().unwrap() != Backend::Sh7 {
        return;
    }
    let (builder, compiler) = qualification_inputs().expect("SH7 Windows inputs");
    let wasmtime = stage2::builder_host().unwrap();
    let scratch = tempfile::tempdir().unwrap();
    let mut failures = Vec::new();
    let mut compared = 0;
    let mut frames = 0;
    let mut references = 0;
    for &(name, _) in FIXTURES {
        match compare(&builder, &wasmtime, &compiler, name, scratch.path()) {
            Ok((rows, cells)) => {
                eprintln!("{name}: matched ({rows} SH7 unwind records, {cells} reference cells)");
                compared += 1;
                frames += rows;
                references += cells;
            }
            Err(e) => failures.push(format!("{name}: {e}")),
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    assert!(compared > 0, "no Win64 objects compared");
    assert!(frames > 0, "no SH7 Win64 unwind records checked");
    assert!(references > 0, "no Win64 indirect references checked");
    println!("flip-gate differential differences=0 cases={compared}");
}
