//! Linux Bridge gates. Only the compiler's switch may change domain rights.
//! Inspect all executable sections of the pinned input, including unused
//! archive members. This catches accidental inclusion of permission-changing
//! instructions. It cannot constrain syscalls, signals or hostile native code.
use super::{FfiError, FfiErrorKind, ForeignChecked, Handler, effect_name, isolation_symbol};
use object::{Architecture, Object, ObjectSection, SectionFlags, read::archive::ArchiveFile};
use std::collections::BTreeSet;
use std::fmt::Write;
use vesper_ffi::sys::{AbiType, Access, Float, FunctionDescriptor, ParameterType, PointerAccess};

/// Gate support shared with the self-hosted CLI and the hardware probes.
pub const RUNTIME: &str = include_str!("../../packages/vesper-cli/data/bridge_linux.c");
/// Link the object as *vesper.o and the verified input as *.bridge.<index>.a.
/// Supply this script to the compiler driver with `-T`.
pub const LAYOUT: &str = include_str!("../../packages/vesper-cli/data/bridge_linux.ld");
/// Interpose only unresolved references from the executable's link inputs.
pub const WRAP: &str = "-Wl,--wrap=malloc,--wrap=calloc,--wrap=realloc,--wrap=free,--wrap=aligned_alloc,--wrap=posix_memalign,--wrap=pthread_create";
const WRPKRU: [u8; 3] = [0x0f, 0x01, 0xef];
const XRSTOR: [u8; 2] = [0x0f, 0xae];
const XRSTORS: [u8; 2] = [0x0f, 0xc7];
const MOD_MEMORY: u8 = 0xc0;
const REG_MASK: u8 = 0x38;
const RESTORE_REG: u8 = 0x28;
const RESTORE_SUPERVISOR_REG: u8 = 0x18;
const ARM_REGISTER: u32 = 0x1f;
const ELF_ARCHIVE: &[u8] = b"!<arch>\n";
const LTO_PREFIX: &str = ".gnu.lto_";

fn error(message: impl Into<String>) -> FfiError {
    FfiError::new(FfiErrorKind::IsolationUnavailable, message.into(), None)
}

fn forbidden(arch: Architecture, code: &[u8]) -> Option<&'static str> {
    match arch {
        Architecture::Aarch64 => {
            code.as_chunks::<{ size_of::<u32>() }>()
                .0
                .iter()
                .find_map(|bytes| {
                    let instruction = u32::from_le_bytes(*bytes);
                    (instruction & !ARM_REGISTER == super::cpu::MSR_POR).then_some("MSR POR_EL0")
                })
        }
        Architecture::X86_64 => code.windows(WRPKRU.len()).find_map(|bytes| {
            let [one, two, modrm] = *bytes else {
                return None;
            };
            if bytes == WRPKRU {
                Some("WRPKRU")
            } else if modrm & MOD_MEMORY == MOD_MEMORY {
                None
            } else if [one, two] == XRSTOR && modrm & REG_MASK == RESTORE_REG {
                Some("XRSTOR")
            } else if [one, two] == XRSTORS && modrm & REG_MASK == RESTORE_SUPERVISOR_REG {
                Some("XRSTORS")
            } else {
                None
            }
        }),
        _ => None,
    }
}

fn malformed(e: object::Error) -> FfiError {
    error(format!("cannot inspect isolated ELF input: {e}"))
}

fn inspect_elf(arch: Architecture, bytes: &[u8]) -> Result<bool, FfiError> {
    let file =
        object::read::elf::ElfFile64::<object::LittleEndian>::parse(bytes).map_err(malformed)?;
    if !file.is_little_endian()
        || file.architecture() != arch
        || file.kind() != object::ObjectKind::Relocatable
    {
        return Err(error(
            "isolated input must be a target ELF relocatable object",
        ));
    }
    let mut text = false;
    for section in file.sections() {
        let name = section.name().map_err(malformed)?;
        if name.starts_with(LTO_PREFIX) {
            return Err(error(
                "cannot inspect isolated LTO input before code generation",
            ));
        }
        let SectionFlags::Elf { sh_flags } = section.flags() else {
            return Err(error("expected ELF section flags"));
        };
        if sh_flags & u64::from(object::elf::SHF_EXECINSTR) == 0 {
            continue;
        }
        let code = section.data().map_err(malformed)?;
        if arch == Architecture::Aarch64 && !code.len().is_multiple_of(size_of::<u32>()) {
            return Err(error("incomplete AArch64 instruction in isolated input"));
        }
        if sh_flags & u64::from(object::elf::SHF_COMPRESSED) != 0
            || code.len() as u64 != section.size()
        {
            return Err(error(
                "cannot inspect compressed or missing executable bytes",
            ));
        }
        text |= !code.is_empty();
        if let Some(instruction) = forbidden(arch, code) {
            return Err(error(format!(
                "isolated input contains forbidden {instruction} in {name}"
            )));
        }
    }
    Ok(text)
}

/// Inspect the exact bytes to be linked for the caller's target.
pub fn inspect(caller: &[u8], bytes: &[u8]) -> Result<(), FfiError> {
    let arch = object::read::elf::ElfFile64::<object::LittleEndian>::parse(caller)
        .map_err(malformed)?
        .architecture();
    if !matches!(arch, Architecture::X86_64 | Architecture::Aarch64) {
        return Err(error("unsupported isolated ELF target"));
    }
    let mut text = false;
    if bytes.starts_with(ELF_ARCHIVE) {
        let archive = ArchiveFile::parse(bytes).map_err(malformed)?;
        for member in archive.members() {
            let data = member.map_err(malformed)?.data(bytes).map_err(malformed)?;
            text |= inspect_elf(arch, data)?;
        }
    } else {
        text = inspect_elf(arch, bytes)?;
    }
    if !text {
        return Err(error("isolated input contains no executable code"));
    }
    Ok(())
}

pub(super) fn gate_name(library: &str, function: &str) -> String {
    format!("vesper_gate_{}_{library}_{function}", library.len())
}

fn carrier(ty: AbiType) -> &'static str {
    use vesper_ffi::sys::Scalar::*;
    match ty {
        AbiType::Integer(I8) => "int8_t",
        AbiType::Integer(I16) => "int16_t",
        AbiType::Integer(I32) => "int32_t",
        AbiType::Integer(I64) => "int64_t",
        AbiType::Integer(U8) => "uint8_t",
        AbiType::Integer(U16) => "uint16_t",
        AbiType::Integer(U32) => "uint32_t",
        AbiType::Integer(U64 | Usize) => "uint64_t",
        AbiType::Float(Float::F32) => "float",
        AbiType::Float(Float::F64) => "double",
        AbiType::Pointer => "void*",
    }
}

fn gate(source: &mut String, lib: &str, f: &FunctionDescriptor) -> Result<(), FfiError> {
    let unsupported = || {
        error(format!(
            "unsupported isolated ABI for {lib}::{}",
            f.symbol()
        ))
    };
    let abi = f.abi();
    if f.is_indirect()
        || abi.variadic.is_some()
        || f.mapping_length().is_some()
        || super::cpu::function(f.link_symbol()).is_some()
    {
        return Err(unsupported());
    }
    source.push_str("#define ARGS(F,N)");
    let mut index = 0;
    for param in f.parameters() {
        let loan = match param.ty() {
            ParameterType::Pointer {
                pointee, access, ..
            } => Some((
                pointee.size(),
                false,
                match access {
                    PointerAccess::In => "READ_ONLY",
                    PointerAccess::Out => "OUTPUT",
                    PointerAccess::Inout => "READ_WRITE",
                },
            )),
            ParameterType::Slice {
                element, access, ..
            } => Some((
                element.size(),
                true,
                if *access == Access::In {
                    "READ_ONLY"
                } else {
                    "READ_WRITE"
                },
            )),
            ParameterType::Handle { handle, .. } if handle.mapping().is_none() => None,
            ParameterType::Value(_) => None,
            _ => return Err(unsupported()),
        };
        let first = if index == 0 { "F" } else { "N" };
        let ty = carrier(abi.parameters[index]);
        write!(source, " {first}({ty},a{index},").unwrap();
        if let Some((width, slice, access)) = loan {
            let count = if slice {
                format!("a{}", index + 1)
            } else {
                "1".into()
            };
            write!(source, "LOAN(a{index},{count},{width},{access}))").unwrap();
            if slice {
                index += 1;
                write!(source, " N(uint64_t,a{index},VALUE(a{index}))").unwrap();
            }
        } else {
            write!(source, "VALUE(a{index}))").unwrap();
        }
        index += 1;
    }
    let id = gate_name(lib, f.symbol());
    let target = f.link_symbol();
    let mask = isolation_symbol(lib);
    let result = abi.result.map_or_else(
        || "void,int,SAVE_VOID,RETURN_VOID".to_owned(),
        |t| {
            let ty = carrier(t);
            format!("{ty},{ty},SAVE_VALUE,RETURN_VALUE")
        },
    );
    writeln!(source, "\nGATE({id},{target},{mask},{result})\n#undef ARGS").unwrap();
    Ok(())
}

impl ForeignChecked {
    /// Runtime and ABI-specific gates for an executable or library host.
    pub fn isolation_source(&self, libraries: &BTreeSet<String>) -> Result<String, FfiError> {
        let mut source = String::new();
        let mut seen = BTreeSet::new();
        let mut masks = BTreeSet::new();
        for call in self.calls() {
            if call.handler != Handler::IsolatedMpk
                || !libraries.contains(&call.library)
                || !seen.insert((&call.library, &call.symbol))
            {
                continue;
            }
            if source.is_empty() {
                source.push_str(RUNTIME);
            }
            let descriptor = &self.plan.libraries[&effect_name(&call.library)].descriptor;
            if descriptor.link().mode() != vesper_ffi::sys::LinkMode::Static {
                return Err(error(format!(
                    "isolated(mpk) requires a pinned static archive for {}",
                    descriptor.name()
                )));
            }
            let function = descriptor
                .function(&call.symbol)
                .ok_or_else(|| error("unknown isolated function"))?;
            if masks.insert(&call.library) {
                writeln!(source, "uint32_t {};", isolation_symbol(&call.library)).unwrap();
            }
            gate(&mut source, &call.library, function)?;
        }
        Ok(source)
    }
}
