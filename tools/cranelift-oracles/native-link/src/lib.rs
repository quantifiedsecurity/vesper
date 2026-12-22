//! In-process linking for the oracles' native functions, runtime imports and
//! data.

use serde::Deserialize;
use std::{
    collections::{HashMap, HashSet},
    ops::Range,
};

pub const FUNCTION_NAMESPACE: usize = 0;
pub const DATA_NAMESPACE: usize = 1;

/// The imports a kernel may name: the float remainders the backend calls
/// out to (`jit_runtime_symbols` in the compiler).
extern "C" fn float_remainder(a: f64, b: f64) -> f64 {
    a % b
}
extern "C" fn float_remainder_f32(a: f32, b: f32) -> f32 {
    a % b
}
const FMOD: &str = "fmod";
const FMODF: &str = "fmodf";

/// Resolve a symbol already loaded in the compiler process.
pub fn process_symbol(name: &str) -> Option<usize> {
    let name = std::ffi::CString::new(name).ok()?;
    #[cfg(unix)]
    {
        // SAFETY: the nul-terminated name is live for the lookup.
        let address = unsafe { libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr()) };
        (!address.is_null()).then_some(address as usize)
    }
    #[cfg(windows)]
    {
        use std::ffi::{c_char, c_void};
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetModuleHandleA(name: *const c_char) -> *mut c_void;
            fn GetProcAddress(module: *mut c_void, name: *const c_char) -> *mut c_void;
        }
        for library in [std::ptr::null(), c"ucrtbase.dll".as_ptr()] {
            // SAFETY: null selects the executable. The named CRT is already loaded.
            let module = unsafe { GetModuleHandleA(library) };
            if !module.is_null() {
                let address = unsafe { GetProcAddress(module, name.as_ptr()) };
                if !address.is_null() {
                    return Some(address as usize);
                }
            }
        }
        None
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = name;
        None
    }
}

fn malformed(what: &str) -> String {
    format!("the compiler's native batch is malformed ({what}); use a matching vesper")
}

#[derive(Deserialize)]
pub enum Linkage {
    Import,
    Local,
    Preemptible,
    Hidden,
    Export,
}

#[derive(Deserialize)]
pub struct Declaration {
    pub symbol: String,
    pub linkage: Linkage,
}

#[derive(Deserialize)]
pub struct Function {
    pub func_id: usize,
    pub alignment: usize,
    #[serde(deserialize_with = "decode_hex")]
    pub code: Vec<u8>,
    pub relocs: Vec<Relocation>,
}

#[derive(Deserialize)]
pub enum Kind {
    Abs4,
    Abs8,
    X86PCRel4,
    X86CallPCRel4,
    X86CallPLTRel4,
    X86GOTPCRel4,
    Arm64Call,
    Aarch64AdrPrelPgHi21,
    Aarch64AddAbsLo12Nc,
    Aarch64AdrGotPage21,
    Aarch64Ld64GotLo12Nc,
    RiscvCallPlt,
    S390xPCRel32Dbl,
    S390xPLTRel32Dbl,
}

impl Kind {
    fn uses_got(&self) -> bool {
        matches!(
            self,
            Self::X86GOTPCRel4 | Self::Aarch64AdrGotPage21 | Self::Aarch64Ld64GotLo12Nc
        )
    }
}

#[derive(Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    User([usize; 2]),
    FunctionOffset([usize; 2]),
    Libcall(String),
}

#[derive(Deserialize)]
pub struct Relocation {
    pub offset: usize,
    pub addend: i64,
    pub kind: Kind,
    pub target: Target,
}

fn decode_hex<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Vec<u8>, D::Error> {
    let encoded = String::deserialize(deserializer)?;
    let (pairs, tail) = encoded.as_bytes().as_chunks::<2>();
    if !tail.is_empty() {
        return Err(serde::de::Error::custom("odd-length machine code"));
    }
    let mut code = Vec::with_capacity(pairs.len());
    for &[high, low] in pairs {
        match (hex_digit(high), hex_digit(low)) {
            (Some(high), Some(low)) => code.push(high << NIBBLE_BITS | low),
            _ => {
                return Err(serde::de::Error::custom(
                    "invalid hex digit in machine code",
                ));
            }
        }
    }
    Ok(code)
}

/// Bits in one hex digit.
const NIBBLE_BITS: u32 = 4;
/// The distinct values of a byte: the size of the digit table.
const BYTE_VALUES: usize = u8::MAX as usize + 1;
const LOWER_HEX_DIGITS: &[u8] = b"0123456789abcdef";
const UPPER_HEX_DIGITS: &[u8] = b"0123456789ABCDEF";
/// What the digit table holds for a byte that is no hex digit.
const NOT_A_DIGIT: u8 = u8::MAX;

/// The value of an ASCII hex digit, from a table the compiler builds once.
fn hex_digit(digit: u8) -> Option<u8> {
    const TABLE: [u8; BYTE_VALUES] = {
        let mut table = [NOT_A_DIGIT; BYTE_VALUES];
        let mut value = 0;
        while value < LOWER_HEX_DIGITS.len() {
            table[LOWER_HEX_DIGITS[value] as usize] = value as u8;
            table[UPPER_HEX_DIGITS[value] as usize] = value as u8;
            value += 1;
        }
        table
    };
    Some(TABLE[digit as usize]).filter(|&value| value != NOT_A_DIGIT)
}

enum Symbol {
    External { address: usize, size: usize },
    Defined(Range<usize>),
    Undefined,
}

impl Symbol {
    fn address(&self, base: usize) -> Result<usize, String> {
        match self {
            Self::External { address, .. } => Ok(*address),
            Self::Defined(range) => Ok(base + range.start),
            Self::Undefined => Err(malformed("undefined relocation target")),
        }
    }
}

#[cfg_attr(unix, link(name = "m"))]
unsafe extern "C" {
    fn ceil(x: f64) -> f64;
    fn ceilf(x: f32) -> f32;
    fn floor(x: f64) -> f64;
    fn floorf(x: f32) -> f32;
    fn trunc(x: f64) -> f64;
    fn truncf(x: f32) -> f32;
    fn nearbyint(x: f64) -> f64;
    fn nearbyintf(x: f32) -> f32;
    fn fma(x: f64, y: f64, z: f64) -> f64;
    fn fmaf(x: f32, y: f32, z: f32) -> f32;
}

fn libcall(name: &str, resolve_import: &impl Fn(&str) -> Option<usize>) -> Result<usize, String> {
    let (symbol, address) = match name {
        "CeilF32" => ("ceilf", Some(ceilf as *const () as usize)),
        "CeilF64" => ("ceil", Some(ceil as *const () as usize)),
        "FloorF32" => ("floorf", Some(floorf as *const () as usize)),
        "FloorF64" => ("floor", Some(floor as *const () as usize)),
        "TruncF32" => ("truncf", Some(truncf as *const () as usize)),
        "TruncF64" => ("trunc", Some(trunc as *const () as usize)),
        "NearestF32" => ("nearbyintf", Some(nearbyintf as *const () as usize)),
        "NearestF64" => ("nearbyint", Some(nearbyint as *const () as usize)),
        "FmaF32" => ("fmaf", Some(fmaf as *const () as usize)),
        "FmaF64" => ("fma", Some(fma as *const () as usize)),
        "Memcpy" => ("memcpy", Some(libc::memcpy as *const () as usize)),
        "Memmove" => ("memmove", Some(libc::memmove as *const () as usize)),
        "Memset" => ("memset", Some(libc::memset as *const () as usize)),
        "Memcmp" => ("memcmp", Some(libc::memcmp as *const () as usize)),
        "Probestack" => ("__cranelift_probestack", None),
        "ElfTlsGetAddr" => ("__tls_get_addr", None),
        "ElfTlsGetOffset" => ("__tls_get_offset", None),
        "X86Pshufb" => ("__cranelift_x86_pshufb", None),
        _ => return Err(format!("unsupported native batch libcall {name}")),
    };
    resolve_import(symbol)
        .or(address)
        .ok_or_else(|| format!("unresolved native libcall {symbol}"))
}

fn align(image: &mut Vec<u8>, alignment: usize) -> Result<(), String> {
    if !alignment.is_power_of_two() {
        return Err(malformed("function alignment"));
    }
    let start = image
        .len()
        .checked_next_multiple_of(alignment)
        .ok_or_else(|| malformed("image length"))?;
    image
        .try_reserve(start - image.len())
        .map_err(|_| malformed("image length"))?;
    image.resize(start, 0);
    Ok(())
}

impl Target {
    fn resolve(
        &self,
        symbols: &[Symbol],
        functions: usize,
        resolve_import: &impl Fn(&str) -> Option<usize>,
    ) -> Result<Symbol, String> {
        let (id, offset) = match self {
            Self::User([FUNCTION_NAMESPACE, id]) if *id < functions => (*id, 0),
            Self::User([DATA_NAMESPACE, id]) => (
                functions
                    .checked_add(*id)
                    .ok_or_else(|| malformed("data id"))?,
                0,
            ),
            Self::User(_) => return Err(malformed("function namespace")),
            Self::FunctionOffset([id, offset]) if *id < functions => (*id, *offset),
            Self::FunctionOffset(_) => return Err(malformed("function id")),
            Self::Libcall(name) => {
                return libcall(name, resolve_import)
                    .map(|address| Symbol::External { address, size: 0 });
            }
        };
        match symbols.get(id) {
            Some(Symbol::Defined(range)) if offset <= range.len() => {
                Ok(Symbol::Defined(range.start + offset..range.end))
            }
            Some(Symbol::External { address, size }) if offset <= *size => Ok(Symbol::External {
                address: address
                    .checked_add(offset)
                    .ok_or_else(|| malformed("relocation target"))?,
                size: size - offset,
            }),
            _ => Err(malformed("relocation target")),
        }
    }
}

// Branches to the host runtime can exceed the ISA's relative branch range.
// Lay their absolute jump stubs out alongside the calling functions.
fn branch_stub(image: &mut Vec<u8>, kind: &Kind, target: usize) -> Result<usize, String> {
    const X86_JMP_RIP_INDIRECT: &[u8] = &[0xff, 0x25, 0, 0, 0, 0];
    const ARM_LDR_X16_LITERAL: u32 = 0x5800_0050;
    const ARM_BR_X16: u32 = 0xd61f_0200;
    align(image, size_of::<u64>())?;
    let offset = image.len();
    match kind {
        Kind::Arm64Call => {
            image.extend(ARM_LDR_X16_LITERAL.to_le_bytes());
            image.extend(ARM_BR_X16.to_le_bytes());
        }
        Kind::X86CallPCRel4 | Kind::X86CallPLTRel4 => image.extend(X86_JMP_RIP_INDIRECT),
        _ => return Err(malformed("branch kind")),
    }
    image.extend((target as u64).to_le_bytes());
    Ok(offset)
}

impl Relocation {
    /// Patch one field using the final address of the code and the resolved symbol.
    pub fn apply(&self, code: &mut [u8], address: usize, target: usize) -> Result<(), String> {
        const ARM_IMMEDIATE_BITS: u32 = 26;
        const ARM_IMMEDIATE_MASK: u32 = (1 << ARM_IMMEDIATE_BITS) - 1;
        const ARM_IMMEDIATE_LIMIT: i64 = 1 << (ARM_IMMEDIATE_BITS - 1);
        let target = target
            .checked_add_signed(isize::try_from(self.addend).map_err(|_| malformed("addend"))?)
            .ok_or_else(|| malformed("relocation address"))?;
        let field = code
            .get_mut(self.offset..)
            .ok_or_else(|| malformed("relocation offset"))?;
        if matches!(self.kind, Kind::Abs8) {
            let (word, _) = field
                .split_first_chunk_mut::<8>()
                .ok_or_else(|| malformed("relocation width"))?;
            *word = (target as u64).to_ne_bytes();
            return Ok(());
        }
        let pc = address
            .checked_add(self.offset)
            .ok_or_else(|| malformed("relocation address"))?;
        let delta = target as i128 - pc as i128;
        if matches!(self.kind, Kind::RiscvCallPlt) {
            const LOW_BITS: u32 = 12;
            const LOW_MASK: u32 = (1 << LOW_BITS) - 1;
            const ROUND_HIGH: i64 = 1 << (LOW_BITS - 1);
            const JALR_IMMEDIATE_SHIFT: u32 = 20;
            let (pair, _) = field
                .split_first_chunk_mut::<8>()
                .ok_or_else(|| malformed("RISC-V instruction pair"))?;
            let delta = i32::try_from(delta).map_err(|_| malformed("RISC-V call distance"))?;
            let rounded = i64::from(delta) + ROUND_HIGH;
            let high = i32::try_from(rounded & !i64::from(LOW_MASK))
                .map_err(|_| malformed("RISC-V call distance"))? as u32;
            let (first, second) = pair.split_at_mut(size_of::<u32>());
            let auipc = u32::from_le_bytes(first.as_ref().try_into().unwrap());
            let jalr = u32::from_le_bytes(second.as_ref().try_into().unwrap());
            first.copy_from_slice(&((auipc & LOW_MASK) | high).to_le_bytes());
            second.copy_from_slice(
                &((jalr & !(LOW_MASK << JALR_IMMEDIATE_SHIFT))
                    | ((delta as u32 & LOW_MASK) << JALR_IMMEDIATE_SHIFT))
                    .to_le_bytes(),
            );
            return Ok(());
        }
        let (word, _) = field
            .split_first_chunk_mut::<4>()
            .ok_or_else(|| malformed("relocation width"))?;
        *word = match self.kind {
            Kind::Abs4 => u32::try_from(target)
                .map_err(|_| malformed("absolute address"))?
                .to_ne_bytes(),
            Kind::Arm64Call => {
                let stride = size_of::<u32>() as i64;
                let delta = i64::try_from(delta).map_err(|_| malformed("branch distance"))?;
                let immediate = delta / stride;
                if delta % stride != 0
                    || !(-ARM_IMMEDIATE_LIMIT..ARM_IMMEDIATE_LIMIT).contains(&immediate)
                {
                    return Err(malformed("arm64 branch distance"));
                }
                ((u32::from_le_bytes(*word) & !ARM_IMMEDIATE_MASK)
                    | (immediate as u32 & ARM_IMMEDIATE_MASK))
                    .to_le_bytes()
            }
            Kind::X86PCRel4 | Kind::X86CallPCRel4 | Kind::X86CallPLTRel4 | Kind::X86GOTPCRel4 => {
                i32::try_from(delta)
                    .map_err(|_| malformed("relative address"))?
                    .to_le_bytes()
            }
            Kind::Aarch64AdrPrelPgHi21 | Kind::Aarch64AdrGotPage21 => {
                const PAGE_SHIFT: u32 = 12;
                const PAGE_LIMIT: i128 = 1 << 20;
                const IMMLO_SHIFT: u32 = 29;
                const IMMHI_SHIFT: u32 = 5;
                const IMMLO_MASK: u32 = 3;
                const IMMHI_MASK: u32 = (1 << 19) - 1;
                let pages = (target >> PAGE_SHIFT) as i128 - (pc >> PAGE_SHIFT) as i128;
                if !(-PAGE_LIMIT..PAGE_LIMIT).contains(&pages) {
                    return Err(malformed("AArch64 page distance"));
                }
                let instruction = u32::from_le_bytes(*word)
                    & !((IMMLO_MASK << IMMLO_SHIFT) | (IMMHI_MASK << IMMHI_SHIFT));
                (instruction
                    | ((pages as u32 & IMMLO_MASK) << IMMLO_SHIFT)
                    | (((pages as u32 >> 2) & IMMHI_MASK) << IMMHI_SHIFT))
                    .to_le_bytes()
            }
            Kind::Aarch64AddAbsLo12Nc | Kind::Aarch64Ld64GotLo12Nc => {
                const PAGE_MASK: u32 = (1 << 12) - 1;
                const IMMEDIATE_SHIFT: u32 = 10;
                let mut displacement = target as u32 & PAGE_MASK;
                if matches!(self.kind, Kind::Aarch64Ld64GotLo12Nc) {
                    let stride = size_of::<u64>() as u32;
                    if !displacement.is_multiple_of(stride) {
                        return Err(malformed("unaligned AArch64 GOT slot"));
                    }
                    displacement /= stride;
                }
                ((u32::from_le_bytes(*word) & !(PAGE_MASK << IMMEDIATE_SHIFT))
                    | (displacement << IMMEDIATE_SHIFT))
                    .to_le_bytes()
            }
            Kind::S390xPCRel32Dbl | Kind::S390xPLTRel32Dbl => {
                const HALFWORD: i128 = 2;
                if delta % HALFWORD != 0 {
                    return Err(malformed("unaligned s390x relocation"));
                }
                i32::try_from(delta / HALFWORD)
                    .map_err(|_| malformed("s390x branch distance"))?
                    .to_be_bytes()
            }
            Kind::Abs8 | Kind::RiscvCallPlt => unreachable!(),
        };
        Ok(())
    }
}

/// Initialized data and pointer relocations for a host module.
pub struct Data {
    pub id: usize,
    pub alignment: usize,
    pub writable: bool,
    pub bytes: Vec<u8>,
    pub relocs: Vec<Relocation>,
}

/// Owns the executable mapping and its function locations.
pub struct Executable {
    memory: region::Allocation,
    image_offset: usize,
    symbols: Vec<Symbol>,
    functions: usize,
}

impl Executable {
    pub fn link(declarations: &[Declaration], functions: &[Function]) -> Result<Self, String> {
        if functions.iter().any(|f| f.alignment > region::page::size()) {
            return Err(malformed("function alignment"));
        }
        for declaration in declarations {
            if matches!(declaration.linkage, Linkage::Import)
                && !matches!(declaration.symbol.as_str(), FMOD | FMODF)
            {
                return Err(format!(
                    "native batch import {} is unavailable",
                    declaration.symbol
                ));
            }
        }
        Self::link_module(declarations, functions, &[], &[], |name| match name {
            FMOD => Some(float_remainder as *const () as usize),
            FMODF => Some(float_remainder_f32 as *const () as usize),
            _ => None,
        })
    }

    /// Link code and data in a contiguous allocation. Imported symbols are
    /// supplied by the runtime that owns the module.
    pub fn link_module(
        declarations: &[Declaration],
        functions: &[Function],
        data_declarations: &[Declaration],
        data: &[Data],
        resolve_import: impl Fn(&str) -> Option<usize>,
    ) -> Result<Self, String> {
        Self::link_with_sizes(declarations, functions, data_declarations, data, |name| {
            resolve_import(name).map(|address| (address, 0))
        })
    }

    /// Link a module with size information for previously published symbols.
    /// Relocations into a published function use its size to check offsets.
    pub fn link_with_sizes(
        declarations: &[Declaration],
        functions: &[Function],
        data_declarations: &[Declaration],
        data: &[Data],
        resolve_symbol: impl Fn(&str) -> Option<(usize, usize)>,
    ) -> Result<Self, String> {
        let resolve_import = |name: &str| resolve_symbol(name).map(|(address, _)| address);
        let mut names = HashSet::new();
        let mut symbols = Vec::with_capacity(declarations.len() + data_declarations.len());
        for declaration in declarations.iter().chain(data_declarations) {
            if !names.insert(&declaration.symbol) {
                return Err(malformed("duplicate symbol"));
            }
            symbols.push(match declaration.linkage {
                Linkage::Import => resolve_symbol(&declaration.symbol)
                    .map(|(address, size)| Symbol::External { address, size })
                    .unwrap_or(Symbol::Undefined),
                _ => Symbol::Undefined,
            });
        }
        // The code and data alone; alignment padding and stubs grow it past this.
        let mut image = Vec::with_capacity(
            functions.iter().map(|f| f.code.len()).sum::<usize>()
                + data.iter().map(|d| d.bytes.len()).sum::<usize>(),
        );
        let page = region::page::size();
        let mut read_only = 0;
        let records = functions
            .iter()
            .map(|f| (f.func_id, &f.relocs))
            .chain(data.iter().map(|d| (declarations.len() + d.id, &d.relocs)));
        let mut got = HashMap::new();
        for writable in [true, false] {
            if !writable {
                for (_, relocs) in records.clone() {
                    for reloc in relocs.iter().filter(|r| r.kind.uses_got()) {
                        got.entry(&reloc.target).or_insert_with(|| {
                            let start = image.len();
                            image.extend(0usize.to_ne_bytes());
                            start
                        });
                    }
                }
            }
            for item in data.iter().filter(|d| d.writable == writable) {
                let slot = symbols[declarations.len()..]
                    .get_mut(item.id)
                    .ok_or_else(|| malformed("data id"))?;
                if !matches!(slot, Symbol::Undefined)
                    || matches!(data_declarations[item.id].linkage, Linkage::Import)
                {
                    return Err(malformed("data definition"));
                }
                align(&mut image, item.alignment)?;
                let start = image.len();
                image.extend_from_slice(&item.bytes);
                *slot = Symbol::Defined(start..image.len());
                if item.bytes.is_empty() {
                    image.push(0);
                }
            }
            align(&mut image, page)?;
            if writable {
                read_only = image.len();
            }
        }
        let text = image.len();
        for function in functions {
            let slot = symbols[..declarations.len()]
                .get_mut(function.func_id)
                .ok_or_else(|| malformed("func_id"))?;
            if !matches!(slot, Symbol::Undefined)
                || function.code.is_empty()
                || matches!(declarations[function.func_id].linkage, Linkage::Import)
            {
                return Err(malformed("function definition"));
            }
            align(&mut image, function.alignment)?;
            let start = image.len();
            image.extend_from_slice(&function.code);
            *slot = Symbol::Defined(start..image.len());
        }
        let mut patches = Vec::new();
        for (id, records) in records {
            let Symbol::Defined(range) = &symbols[id] else {
                unreachable!()
            };
            for reloc in records {
                if reloc.kind.uses_got() {
                    let slot = got[&reloc.target];
                    patches.push((
                        range.clone(),
                        reloc,
                        Symbol::Defined(slot..slot + size_of::<usize>()),
                    ));
                    continue;
                }
                let target =
                    match reloc
                        .target
                        .resolve(&symbols, declarations.len(), &resolve_import)?
                    {
                        Symbol::External { address: ptr, .. }
                            if matches!(
                                reloc.kind,
                                Kind::Arm64Call | Kind::X86CallPCRel4 | Kind::X86CallPLTRel4
                            ) =>
                        {
                            let offset = branch_stub(&mut image, &reloc.kind, ptr)?;
                            Symbol::Defined(offset..image.len())
                        }
                        target => target,
                    };
                patches.push((range.clone(), reloc, target));
            }
        }
        let memory_err = |e: region::Error| e.to_string();
        let alignment = functions
            .iter()
            .map(|f| f.alignment)
            .chain(data.iter().map(|d| d.alignment))
            .fold(page, usize::max);
        // The allocator guarantees a page-aligned base. Reserve enough extra
        // pages to align the image for the most demanding function or datum.
        let size = image
            .len()
            .checked_add(alignment - page)
            .ok_or_else(|| malformed("image length"))?;
        let mut memory = region::alloc(size, region::Protection::READ_WRITE).map_err(memory_err)?;
        let image_offset = memory.as_ptr::<u8>().align_offset(alignment);
        let start = memory.as_mut_ptr::<u8>().wrapping_add(image_offset);
        let base = start as usize;
        for (target, offset) in got {
            let symbol = target.resolve(&symbols, declarations.len(), &resolve_import)?;
            image[offset..offset + size_of::<usize>()]
                .copy_from_slice(&symbol.address(base)?.to_ne_bytes());
        }
        for (range, reloc, target) in patches {
            let target = target.address(base)?;
            let address = base + range.start;
            reloc.apply(&mut image[range], address, target)?;
        }
        // SAFETY: the allocation owns the entire image. Each protection
        // boundary is page-aligned, and only text receives execute permission.
        unsafe {
            std::ptr::copy_nonoverlapping(image.as_ptr(), start, image.len());
            if read_only < text {
                region::protect(
                    start.add(read_only),
                    text - read_only,
                    region::Protection::READ,
                )
                .map_err(memory_err)?;
            }
            let code = start.add(text);
            let code_len = image.len() - text;
            if code_len != 0 {
                region::protect(code, code_len, region::Protection::READ_EXECUTE)
                    .map_err(memory_err)?;
                icache::clear_cache(code.cast(), code_len).map_err(|e| e.to_string())?;
            }
        }
        icache::pipeline_flush_mt().map_err(|e| e.to_string())?;
        Ok(Self {
            memory,
            image_offset,
            symbols,
            functions: declarations.len(),
        })
    }
    pub fn function(&self, id: usize) -> Result<*const u8, String> {
        let Some(Symbol::Defined(range)) = self.symbols[..self.functions].get(id) else {
            return Err(malformed("entry function"));
        };
        Ok(self
            .memory
            .as_ptr::<u8>()
            .wrapping_add(self.image_offset + range.start))
    }
    /// Address of a data definition, valid while the image is loaded.
    pub fn data(&self, id: usize) -> Result<*const u8, String> {
        let Some(Symbol::Defined(range)) = self.symbols[self.functions..].get(id) else {
            return Err(malformed("defined data"));
        };
        Ok(self
            .memory
            .as_ptr::<u8>()
            .wrapping_add(self.image_offset + range.start))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decoded(text: &str) -> Result<Vec<u8>, serde::de::value::Error> {
        decode_hex(serde::de::value::StrDeserializer::new(text))
    }

    #[test]
    fn machine_code_hex_decodes_both_cases_and_refuses_the_rest() {
        assert_eq!(
            decoded("00ff7fA5b6").unwrap(),
            [0x00, 0xff, 0x7f, 0xa5, 0xb6]
        );
        assert_eq!(decoded("").unwrap(), Vec::<u8>::new());
        assert!(decoded("abc").is_err());
        assert!(decoded("0g").is_err());
        assert!(decoded("+1").is_err());
        assert!(decoded("é0").is_err());
    }

    fn patch(kind: Kind, code: &mut [u8], pc: usize, target: usize) -> Result<(), String> {
        Relocation {
            kind,
            target: Target::User([0, 0]),
            addend: 0,
            offset: 0,
        }
        .apply(code, pc, target)
    }

    #[cfg(target_arch = "x86_64")]
    #[test]
    fn code_and_relocated_data_have_separate_page_permissions() {
        let declare = |name: &str| Declaration {
            symbol: name.into(),
            linkage: Linkage::Local,
        };
        let pointer = |id| Relocation {
            offset: 0,
            addend: 0,
            kind: Kind::Abs8,
            target: Target::User([DATA_NAMESPACE, id]),
        };
        let alignment = region::page::size() * 4;
        let cell = Data {
            id: 0,
            alignment,
            writable: true,
            bytes: 41u64.to_le_bytes().to_vec(),
            relocs: vec![],
        };
        let table = Data {
            id: 1,
            alignment: 8,
            writable: false,
            bytes: vec![0; 8],
            relocs: vec![pointer(0)],
        };
        // mov rax, [rip+table@GOTPCREL]; ret
        let function = Function {
            func_id: 0,
            alignment,
            code: vec![0x48, 0x8b, 0x05, 0, 0, 0, 0, 0xc3],
            relocs: vec![Relocation {
                offset: 3,
                addend: -4,
                kind: Kind::X86GOTPCRel4,
                target: Target::User([DATA_NAMESPACE, 1]),
            }],
        };
        let image = Executable::link_module(
            &[declare("table_address")],
            &[function],
            &[declare("cell"), declare("table")],
            &[cell, table],
            |_| None,
        )
        .unwrap();
        let entry = image.function(0).unwrap();
        assert!((entry as usize).is_multiple_of(alignment));
        // SAFETY: the entry returns the address of the relocated pointer table.
        // The image owns both the table and the aligned writable word it references.
        unsafe {
            let call: extern "C" fn() -> *const *mut u64 = std::mem::transmute(entry);
            let table = call();
            let cell = *table;
            assert!((cell as usize).is_multiple_of(alignment));
            assert_eq!(
                region::query(entry).unwrap().protection(),
                region::Protection::READ_EXECUTE
            );
            assert_eq!(
                region::query(table).unwrap().protection(),
                region::Protection::READ
            );
            assert_eq!(
                region::query(cell).unwrap().protection(),
                region::Protection::READ_WRITE
            );
            assert_eq!(*cell, 41);
            *cell += 1;
            assert_eq!(**call(), 42);
        }
    }

    #[test]
    fn aarch64_page_pair_relocates_across_a_page_boundary() {
        let mut adrp = 0x90000010u32.to_le_bytes();
        let mut add = 0x91000210u32.to_le_bytes();
        patch(Kind::Aarch64AdrPrelPgHi21, &mut adrp, 0x2010, 0x1ff8).unwrap();
        patch(Kind::Aarch64AddAbsLo12Nc, &mut add, 0x2014, 0x1ff8).unwrap();
        assert_eq!(u32::from_le_bytes(adrp), 0xf0fffff0);
        assert_eq!(u32::from_le_bytes(add), 0x913fe210);
        let mut load = 0xf9400210u32.to_le_bytes();
        patch(Kind::Aarch64Ld64GotLo12Nc, &mut load, 0x2014, 0x1ff8).unwrap();
        assert_eq!(u32::from_le_bytes(load), 0xf947fe10);
        assert!(patch(Kind::Aarch64Ld64GotLo12Nc, &mut load, 0x2014, 0x1ff9).is_err());
    }

    #[test]
    fn riscv_call_rounds_the_upper_immediate_and_preserves_registers() {
        let mut pair = [0x97, 0, 0, 0, 0xe7, 0x80, 0, 0];
        patch(Kind::RiscvCallPlt, &mut pair, 0x2000, 0x2ffe).unwrap();
        assert_eq!(pair, [0x97, 0x10, 0, 0, 0xe7, 0x80, 0xe0, 0xff]);
        assert!(patch(Kind::RiscvCallPlt, &mut pair[..4], 0, 0).is_err());
    }

    #[test]
    fn s390x_offsets_are_signed_big_endian_halfwords() {
        let mut field = [0; 4];
        patch(Kind::S390xPCRel32Dbl, &mut field, 0x1010, 0x1000).unwrap();
        assert_eq!(field, (-8i32).to_be_bytes());
        assert!(patch(Kind::S390xPLTRel32Dbl, &mut field, 0, 3).is_err());
    }
}
