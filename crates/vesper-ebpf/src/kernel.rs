//! The one gated `unsafe` module: `BPF_MAP_CREATE` and `BPF_PROG_LOAD`
//! through the raw `bpf(2)` syscall, used as kernel load evidence.
//!
//! Every program is loaded with the kernel verifier log enabled so a
//! rejection carries the kernel's reason. Nothing here attaches a program
//! to an interface; loaded programs and maps are closed on drop.
//!
//! When the host denies `bpf()` (no `CAP_BPF`, seccomp, or no syscall),
//! [`load`] returns [`LoadError::Unavailable`] and callers report the
//! evidence as unavailable instead of failing.

#![allow(unsafe_code)]

use crate::insn::RawInsn;
#[cfg(any(not(vesper_port), test))]
use crate::insn::{LD_IMM64, pseudo};
use crate::program::{MapDef, Program};
use std::fmt;

const BPF_MAP_CREATE: libc::c_long = 0;
const BPF_MAP_LOOKUP_ELEM: libc::c_long = 1;
const BPF_MAP_UPDATE_ELEM: libc::c_long = 2;
const BPF_PROG_LOAD: libc::c_long = 5;
const BPF_PROG_TEST_RUN: libc::c_long = 10;
const BPF_OBJ_GET_INFO_BY_FD: libc::c_long = 15;
const BPF_BTF_LOAD: libc::c_long = 18;
const ATTR_SIZE: usize = 144;
const LOG_SIZE: usize = 1 << 22;
#[cfg(any(not(vesper_port), test))]
const PROG_NAME_MAX: usize = 15;
const BPF_MAP_TYPE_PERCPU_HASH: u32 = 5;
const BPF_MAP_TYPE_PERCPU_ARRAY: u32 = 6;
const BPF_MAP_TYPE_LRU_PERCPU_HASH: u32 = 10;
const BPF_MAP_TYPE_PERCPU_CGROUP_STORAGE: u32 = 21;
#[cfg(any(not(vesper_port), test))]
const PERCPU_VALUE_ALIGN: usize = 8;

/// An owned kernel file descriptor (map or program).
#[derive(Debug)]
pub struct Fd(i32);

impl Fd {
    pub fn raw(&self) -> i32 {
        self.0
    }
}

impl Drop for Fd {
    fn drop(&mut self) {
        // SAFETY: `self.0` is a descriptor this module obtained from bpf()
        // and nothing else closes it.
        unsafe {
            libc::close(self.0);
        }
    }
}

/// A program the kernel verifier accepted, with the maps it references.
#[derive(Debug)]
pub struct Loaded {
    pub prog: Fd,
    pub maps: Vec<Fd>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoadError {
    /// The host does not permit `bpf()`; `errno` says why.
    Unavailable { errno: i32 },
    /// The kernel refused to create a map.
    MapCreate { map: String, errno: i32 },
    /// The kernel verifier rejected the program.
    Rejected { errno: i32, log: String },
    /// The program is malformed for loading (bad map index, name).
    Invalid(String),
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LoadError::Unavailable { errno } => write!(f, "bpf() unavailable (errno {errno})"),
            LoadError::MapCreate { map, errno } => write!(f, "map {map}: errno {errno}"),
            LoadError::Rejected { errno, log } => {
                write!(f, "kernel verifier rejected (errno {errno}):\n{log}")
            }
            LoadError::Invalid(m) => write!(f, "invalid program: {m}"),
        }
    }
}

impl std::error::Error for LoadError {}

fn put_u32(a: &mut [u8; ATTR_SIZE], at: usize, v: u32) {
    a[at..at + 4].copy_from_slice(&v.to_ne_bytes());
}

fn put_u64(a: &mut [u8; ATTR_SIZE], at: usize, v: u64) {
    a[at..at + 8].copy_from_slice(&v.to_ne_bytes());
}

const RELOC_OK: u64 = 0;
const RELOC_ERR_MISSING_MAP: u64 = 1;
const RELOC_ERR_MISSING_SLOT: u64 = 2;

#[cfg(vesper_port)]
fn name_valid(name: &str) -> bool {
    crate::port::ffi::program_kernel_name_valid(name)
}

#[cfg(any(not(vesper_port), test))]
fn name_valid_reference(name: &str) -> bool {
    let b = name.as_bytes();
    // BPF_OBJ_NAME_LEN is 16 including the terminating NUL, and the kernel
    // accepts only [A-Za-z0-9_.].
    b.len() <= 15
        && b.iter()
            .all(|c| c.is_ascii_alphanumeric() || *c == b'_' || *c == b'.')
}

#[cfg(not(vesper_port))]
fn name_valid(name: &str) -> bool {
    name_valid_reference(name)
}

#[cfg(vesper_port)]
fn parse_possible_cpus(s: &str) -> Option<usize> {
    let mut count = 0u64;
    if crate::port::ffi::program_kernel_parse_possible_cpus(s, &mut count) {
        usize::try_from(count).ok()
    } else {
        None
    }
}

#[cfg(any(not(vesper_port), test))]
fn parse_possible_cpus_reference(s: &str) -> Option<usize> {
    let mut n = 0usize;
    for part in s.trim().split(',') {
        let (lo, hi) = match part.split_once('-') {
            Some((a, b)) => (a.parse::<usize>(), b.parse::<usize>()),
            None => (part.parse::<usize>(), part.parse::<usize>()),
        };
        match (lo, hi) {
            (Ok(lo), Ok(hi)) if hi >= lo => n = n.max(hi.checked_add(1)?),
            _ => return None,
        }
    }
    Some(n)
}

#[cfg(not(vesper_port))]
fn parse_possible_cpus(s: &str) -> Option<usize> {
    parse_possible_cpus_reference(s)
}

fn is_percpu_map_type(ty: u32) -> bool {
    matches!(
        ty,
        BPF_MAP_TYPE_PERCPU_HASH
            | BPF_MAP_TYPE_PERCPU_ARRAY
            | BPF_MAP_TYPE_LRU_PERCPU_HASH
            | BPF_MAP_TYPE_PERCPU_CGROUP_STORAGE
    )
}

#[cfg(vesper_port)]
fn map_value_len(ty: u32, value_size: u32, cpus: usize) -> usize {
    crate::port::ffi::program_kernel_map_value_len(ty, value_size, cpus as u64) as usize
}

#[cfg(any(not(vesper_port), test))]
fn map_value_len_reference(ty: u32, value_size: u32, cpus: usize) -> usize {
    if is_percpu_map_type(ty) {
        (value_size as usize).div_ceil(PERCPU_VALUE_ALIGN) * PERCPU_VALUE_ALIGN * cpus
    } else {
        value_size as usize
    }
}

#[cfg(not(vesper_port))]
fn map_value_len(ty: u32, value_size: u32, cpus: usize) -> usize {
    map_value_len_reference(ty, value_size, cpus)
}

#[cfg(vesper_port)]
fn sanitize_prog_name(name: &str) -> String {
    let bytes = crate::port::ffi::program_kernel_sanitize_prog_name(name);
    String::from_utf8(bytes).expect("sanitized program name is ASCII")
}

#[cfg(any(not(vesper_port), test))]
fn sanitize_prog_name_reference(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
        .take(PROG_NAME_MAX)
        .collect()
}

#[cfg(not(vesper_port))]
fn sanitize_prog_name(name: &str) -> String {
    sanitize_prog_name_reference(name)
}

#[cfg(vesper_port)]
fn has_callbacks(insns: &[RawInsn]) -> bool {
    crate::port::ffi::program_kernel_has_callbacks(insns)
}

#[cfg(any(not(vesper_port), test))]
fn has_callbacks_reference(insns: &[RawInsn]) -> bool {
    insns
        .iter()
        .any(|i| i.code == LD_IMM64 && i.src == pseudo::FUNC)
}

#[cfg(not(vesper_port))]
fn has_callbacks(insns: &[RawInsn]) -> bool {
    has_callbacks_reference(insns)
}

fn put_name(a: &mut [u8; ATTR_SIZE], at: usize, name: &str) -> Result<(), LoadError> {
    if !name_valid(name) {
        return Err(LoadError::Invalid(format!("object name {name:?}")));
    }
    let b = name.as_bytes();
    a[at..at + b.len()].copy_from_slice(b);
    Ok(())
}

fn bpf(cmd: libc::c_long, attr: &mut [u8; ATTR_SIZE]) -> Result<i32, i32> {
    // SAFETY: `attr` is a valid, writable buffer of ATTR_SIZE bytes laid
    // out as the prefix of `union bpf_attr` for `cmd`; any pointers stored
    // in it point to live buffers owned by the caller for the whole call.
    let r = unsafe {
        libc::syscall(
            libc::SYS_bpf,
            cmd,
            attr.as_mut_ptr() as *mut libc::c_void,
            ATTR_SIZE as libc::c_uint,
        )
    };
    if r < 0 {
        Err(std::io::Error::last_os_error().raw_os_error().unwrap_or(0))
    } else {
        i32::try_from(r).map_err(|_| 0)
    }
}

fn unavailable(errno: i32) -> bool {
    errno == libc::EPERM || errno == libc::ENOSYS || errno == libc::EACCES
}

/// Create one map.
pub fn create_map(def: &MapDef) -> Result<Fd, LoadError> {
    let mut a = [0u8; ATTR_SIZE];
    put_u32(&mut a, 0, def.kind.kernel_type());
    put_u32(&mut a, 4, def.key_size);
    put_u32(&mut a, 8, def.value_size);
    put_u32(&mut a, 12, def.max_entries);
    put_u32(&mut a, 16, def.flags);
    put_name(&mut a, 28, &def.name)?;
    match bpf(BPF_MAP_CREATE, &mut a) {
        Ok(fd) => Ok(Fd(fd)),
        Err(e) if unavailable(e) => Err(LoadError::Unavailable { errno: e }),
        Err(e) => Err(LoadError::MapCreate {
            map: def.name.clone(),
            errno: e,
        }),
    }
}

/// Rewrite map indices in `LD_IMM64 BPF_PSEUDO_MAP_FD` to `fds`.
#[cfg(vesper_port)]
pub fn relocate(prog: &Program, fds: &[i32]) -> Result<Vec<RawInsn>, LoadError> {
    let mut insns = prog.insns.clone();
    let reloc_slots: Vec<u64> = prog.map_relocs.iter().map(|&(at, _)| at as u64).collect();
    let reloc_maps: Vec<u64> = prog.map_relocs.iter().map(|&(_, map)| map as u64).collect();
    let mut err_val = 0u64;
    let status = crate::port::ffi::program_kernel_relocate_maps(
        &mut insns,
        &reloc_slots,
        &reloc_maps,
        fds,
        &mut err_val,
    );
    match status {
        RELOC_OK => Ok(insns),
        RELOC_ERR_MISSING_MAP => Err(LoadError::Invalid(format!(
            "relocation to missing map {err_val}"
        ))),
        RELOC_ERR_MISSING_SLOT => Err(LoadError::Invalid(format!(
            "relocation at missing slot {err_val}"
        ))),
        _ => Err(LoadError::Invalid(format!(
            "slot {err_val} is not a map load"
        ))),
    }
}

#[cfg(any(not(vesper_port), test))]
fn relocate_reference(prog: &Program, fds: &[i32]) -> Result<Vec<RawInsn>, LoadError> {
    let mut insns = prog.insns.clone();
    for &(at, map) in &prog.map_relocs {
        let fd = *fds
            .get(map)
            .ok_or_else(|| LoadError::Invalid(format!("relocation to missing map {map}")))?;
        let slot = insns
            .get_mut(at)
            .ok_or_else(|| LoadError::Invalid(format!("relocation at missing slot {at}")))?;
        if slot.src != pseudo::MAP_FD {
            return Err(LoadError::Invalid(format!("slot {at} is not a map load")));
        }
        slot.imm = fd;
    }
    Ok(insns)
}

#[cfg(not(vesper_port))]
pub fn relocate(prog: &Program, fds: &[i32]) -> Result<Vec<RawInsn>, LoadError> {
    relocate_reference(prog, fds)
}

/// Create the program's maps, apply CO-RE relocations and kfunc ids
/// ([`prepare`]) and load the program.
pub fn load(prog: &Program) -> Result<Loaded, LoadError> {
    probe()?;
    load_unprobed(prog)
}

/// The host kernel's parsed BTF, read once.
fn vmlinux() -> Result<&'static crate::btf::Btf, LoadError> {
    static BTF: std::sync::OnceLock<Result<crate::btf::Btf, String>> = std::sync::OnceLock::new();
    BTF.get_or_init(|| crate::btf::host_vmlinux().map_err(|e| e.to_string()))
        .as_ref()
        .map_err(|e| LoadError::Invalid(e.clone()))
}

/// The host's module BTF, read once (empty when unreadable: modules are
/// searched only for types vmlinux lacks).
fn host_modules(vmlinux: &crate::btf::Btf) -> &'static [(String, crate::btf::Btf)] {
    static MODS: std::sync::OnceLock<Vec<(String, crate::btf::Btf)>> = std::sync::OnceLock::new();
    MODS.get_or_init(|| crate::btf::host_modules(vmlinux).unwrap_or_default())
}

/// What a loader does before `BPF_PROG_LOAD`: CO-RE relocations and kfunc
/// BTF ids against the running kernel's BTF (vmlinux, then module BTF
/// for root types vmlinux lacks, as libbpf searches).
pub fn prepare(prog: &Program) -> Result<Program, LoadError> {
    if prog.core_relos.is_empty() && prog.kfuncs.is_empty() {
        return Ok(prog.clone());
    }
    let btf = vmlinux()?;
    let modules: Vec<&crate::btf::Btf> = host_modules(btf).iter().map(|(_, m)| m).collect();
    let p = crate::core::apply_with_modules(prog, btf, &modules)
        .map_err(|e| LoadError::Invalid(e.to_string()))?;
    crate::btf::resolve_kfuncs(&p, btf).map_err(|e| LoadError::Invalid(e.to_string()))
}

/// Load `prog` with its program BTF, func info, line info and CO-RE
/// relocation records (`BPF_PROG_LOAD` `core_relos`): the kernel applies
/// the CO-RE relocations itself, against its own BTF. kfunc ids are still
/// resolved here, as a loader does.
pub fn load_with_ext(prog: &Program) -> Result<Loaded, LoadError> {
    probe()?;
    load_inner(prog, true, None)
}

fn load_unprobed(prog: &Program) -> Result<Loaded, LoadError> {
    load_inner(prog, false, None)
}

/// Load `prog` referencing existing maps: `maps[i]` is the descriptor for
/// `prog.maps[i]` (as a loader shares maps between a tail-call owner and
/// its targets). The returned [`Loaded::maps`] is empty.
pub fn load_using(prog: &Program, maps: &[&Fd]) -> Result<Loaded, LoadError> {
    probe()?;
    if maps.len() != prog.maps.len() {
        return Err(LoadError::Invalid(format!(
            "{} map descriptors for {} maps",
            maps.len(),
            prog.maps.len()
        )));
    }
    let fds: Vec<i32> = maps.iter().map(|f| f.raw()).collect();
    load_inner(prog, false, Some(&fds))
}

/// `BPF_MAP_UPDATE_ELEM` with `BPF_ANY` (for a program array, `value` is
/// the target program's descriptor as a native-endian `u32`).
pub fn update(map: &Fd, key: &[u8], value: &[u8]) -> Result<(), LoadError> {
    let mut a = [0u8; ATTR_SIZE];
    put_u32(&mut a, 0, map.raw() as u32);
    put_u64(&mut a, 8, key.as_ptr() as u64);
    put_u64(&mut a, 16, value.as_ptr() as u64);
    match bpf(BPF_MAP_UPDATE_ELEM, &mut a) {
        Ok(_) => Ok(()),
        Err(e) => Err(LoadError::Invalid(format!("map update failed: errno {e}"))),
    }
}

fn load_inner(
    prog: &Program,
    kernel_ext: bool,
    existing: Option<&[i32]>,
) -> Result<Loaded, LoadError> {
    let prepared = if kernel_ext {
        if prog.kfuncs.is_empty() {
            prog.clone()
        } else {
            crate::btf::resolve_kfuncs(prog, vmlinux()?)
                .map_err(|e| LoadError::Invalid(e.to_string()))?
        }
    } else {
        prepare(prog)?
    };
    let prog = &prepared;
    let mut maps = Vec::new();
    let fds: Vec<i32> = match existing {
        Some(f) => f.to_vec(),
        None => {
            for def in &prog.maps {
                maps.push(create_map(def)?);
            }
            maps.iter().map(Fd::raw).collect()
        }
    };
    let insns = relocate(prog, &fds)?;
    let bytes = crate::insn::slots_to_bytes(&insns);
    let mut license = prog.license.clone().into_bytes();
    license.push(0);
    let insn_cnt = u32::try_from(insns.len()).map_err(|_| LoadError::Invalid("too long".into()))?;
    // Programs that pass callbacks need program BTF with func_info.
    let has_callbacks = has_callbacks(&insns);
    let (mut func_info, mut line_info, mut core_relos) = (Vec::new(), Vec::new(), Vec::new());
    let btf_fd = if has_callbacks || kernel_ext {
        let mut p = prog.clone();
        // kfunc ids are already in the instructions: no extern types
        p.kfuncs.clear();
        let ob =
            crate::btf_ext::build(&p, "prog").map_err(|e| LoadError::Invalid(e.to_string()))?;
        func_info = crate::btf::FuncInfo::bytes(&ob.func_info);
        for r in &ob.line_records {
            for w in [r[0] / 8, r[1], r[2], r[3]] {
                line_info.extend_from_slice(&w.to_le_bytes());
            }
        }
        for r in &ob.core_records {
            for w in r {
                core_relos.extend_from_slice(&w.to_le_bytes());
            }
        }
        Some(load_btf(&ob.btf)?)
    } else {
        None
    };
    let name = sanitize_prog_name(&prog.name);
    // First attempt without a log (a verbose log can overflow and fail an
    // otherwise accepted load with ENOSPC); on rejection, load again with
    // log_level 1 to collect the kernel's reason.
    let attempt = |log: Option<&mut Vec<u8>>| -> Result<Result<i32, i32>, LoadError> {
        let mut a = [0u8; ATTR_SIZE];
        put_u32(&mut a, 0, prog.prog_type.kernel_type());
        put_u32(&mut a, 4, insn_cnt);
        put_u64(&mut a, 8, bytes.as_ptr() as u64);
        put_u64(&mut a, 16, license.as_ptr() as u64);
        if let Some(log) = log {
            put_u32(&mut a, 24, 1);
            put_u32(&mut a, 28, log.len() as u32);
            put_u64(&mut a, 32, log.as_mut_ptr() as u64);
        }
        put_name(&mut a, 48, &name)?;
        if let Some(fd) = &btf_fd {
            put_u32(&mut a, 72, fd.raw() as u32);
            put_u32(&mut a, 76, crate::btf::FuncInfo::REC_SIZE);
            put_u64(&mut a, 80, func_info.as_ptr() as u64);
            put_u32(&mut a, 88, (func_info.len() / 8) as u32);
            if !line_info.is_empty() {
                put_u32(&mut a, 92, 16);
                put_u64(&mut a, 96, line_info.as_ptr() as u64);
                put_u32(&mut a, 104, (line_info.len() / 16) as u32);
            }
            if !core_relos.is_empty() {
                put_u32(&mut a, 116, (core_relos.len() / 16) as u32);
                put_u64(&mut a, 128, core_relos.as_ptr() as u64);
                put_u32(&mut a, 136, 16);
            }
        }
        Ok(bpf(BPF_PROG_LOAD, &mut a))
    };
    match attempt(None)? {
        Ok(fd) => Ok(Loaded { prog: Fd(fd), maps }),
        // EPERM: the host lets us create maps but not load XDP programs
        // (verifier rejections are EACCES, EINVAL, E2BIG, ...)
        Err(e) if e == libc::ENOSYS || e == libc::EPERM => Err(LoadError::Unavailable { errno: e }),
        Err(e) => {
            let mut log = vec![0u8; LOG_SIZE];
            let again = attempt(Some(&mut log))?;
            let end = log.iter().position(|&b| b == 0).unwrap_or(log.len());
            let text = String::from_utf8_lossy(&log[..end]).into_owned();
            match again {
                // accepted with a log after failing without one: report the
                // first failure anyway, it is not deterministic evidence
                Ok(fd) => {
                    drop(Fd(fd));
                    Err(LoadError::Rejected {
                        errno: e,
                        log: text,
                    })
                }
                Err(_) => Err(LoadError::Rejected {
                    errno: e,
                    log: text,
                }),
            }
        }
    }
}

/// Whether the host lets this process use `bpf()` for XDP programs:
/// creates a map and loads a trivial XDP program.
pub fn probe() -> Result<(), LoadError> {
    let def = MapDef::new("vesper_probe", crate::program::MapKind::Array, 4, 4, 1);
    create_map(&def)?;
    let mut asm = crate::program::Asm::new();
    asm.mov64(crate::insn::Reg::R0, 2);
    asm.exit();
    let prog = asm
        .finish("vesper_probe", crate::program::ProgramType::Xdp)
        .map_err(|e| LoadError::Invalid(e.to_string()))?;
    load_unprobed(&prog).map(|_| ())
}

/// Result of `BPF_PROG_TEST_RUN` on one packet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TestRun {
    pub retval: u32,
    pub packet: Vec<u8>,
    /// `ctx_out` (the `struct __sk_buff` the kernel copies back for tc
    /// programs); empty when no context was passed.
    pub ctx: Vec<u8>,
}

/// Run a loaded XDP program once over `packet` in the kernel
/// (`BPF_PROG_TEST_RUN`), on the calling CPU.
pub fn test_run(prog: &Fd, packet: &[u8]) -> Result<TestRun, LoadError> {
    test_run_ctx(prog, packet, None)
}

/// [`test_run`] with a context: for tc programs `ctx_in` is a `struct
/// __sk_buff` (the kernel accepts only `mark`, `priority`,
/// `ingress_ifindex`, `ifindex`, `cb[]` and a few timestamp and GSO
/// fields non-zero) and the context the program leaves is returned.
pub fn test_run_ctx(prog: &Fd, packet: &[u8], ctx_in: Option<&[u8]>) -> Result<TestRun, LoadError> {
    let mut out = vec![0u8; packet.len() + 512];
    let mut ctx_out = vec![0u8; ctx_in.map_or(0, <[u8]>::len)];
    let mut a = [0u8; ATTR_SIZE];
    put_u32(&mut a, 0, prog.raw() as u32);
    put_u32(&mut a, 8, packet.len() as u32);
    put_u32(&mut a, 12, out.len() as u32);
    put_u64(&mut a, 16, packet.as_ptr() as u64);
    put_u64(&mut a, 24, out.as_mut_ptr() as u64);
    put_u32(&mut a, 32, 1);
    if let Some(c) = ctx_in {
        put_u32(&mut a, 40, c.len() as u32);
        put_u32(&mut a, 44, ctx_out.len() as u32);
        put_u64(&mut a, 48, c.as_ptr() as u64);
        put_u64(&mut a, 56, ctx_out.as_mut_ptr() as u64);
    }
    match bpf(BPF_PROG_TEST_RUN, &mut a) {
        Ok(_) => {
            let retval = u32::from_ne_bytes(a[4..8].try_into().expect("4 bytes"));
            let n = u32::from_ne_bytes(a[12..16].try_into().expect("4 bytes")) as usize;
            out.truncate(n.min(out.len()));
            let cn = u32::from_ne_bytes(a[44..48].try_into().expect("4 bytes")) as usize;
            ctx_out.truncate(cn.min(ctx_out.len()));
            Ok(TestRun {
                retval,
                packet: out,
                ctx: ctx_out,
            })
        }
        Err(e) if unavailable(e) => Err(LoadError::Unavailable { errno: e }),
        Err(e) => Err(LoadError::Invalid(format!("test run failed: errno {e}"))),
    }
}

/// Number of possible CPUs (the stride of per-CPU map values).
pub fn possible_cpus() -> Result<usize, LoadError> {
    let s = std::fs::read_to_string("/sys/devices/system/cpu/possible")
        .map_err(|e| LoadError::Invalid(format!("reading possible CPUs: {e}")))?;
    parse_possible_cpus(&s).ok_or_else(|| LoadError::Invalid(format!("bad CPU list {s:?}")))
}

/// Key size, value size and type of a map, from `BPF_OBJ_GET_INFO_BY_FD`.
fn map_info(map: &Fd) -> Result<(u32, u32, u32), LoadError> {
    // struct bpf_map_info: type, id, key_size, value_size, ... (80 bytes
    // in current kernels; the kernel fills at most `info_len` bytes)
    let mut info = [0u8; 80];
    let mut a = [0u8; ATTR_SIZE];
    put_u32(&mut a, 0, map.raw() as u32);
    put_u32(&mut a, 4, info.len() as u32);
    put_u64(&mut a, 8, info.as_mut_ptr() as u64);
    bpf(BPF_OBJ_GET_INFO_BY_FD, &mut a)
        .map_err(|e| LoadError::Invalid(format!("map info failed: errno {e}")))?;
    let u = |at: usize| u32::from_ne_bytes(info[at..at + 4].try_into().expect("4 bytes"));
    Ok((u(0), u(8), u(12)))
}

/// `BPF_MAP_LOOKUP_ELEM`. The key and value buffer sizes come from the
/// kernel's own description of the map, so the syscall never reads or
/// writes past them: `key` must be exactly the map's key size, and the
/// returned value is `value_size` bytes, or for per-CPU maps the value
/// rounded up to 8 bytes times the number of possible CPUs. `None` when
/// the key is absent.
pub fn lookup(map: &Fd, key: &[u8]) -> Result<Option<Vec<u8>>, LoadError> {
    let (ty, key_size, value_size) = map_info(map)?;
    if key.len() != key_size as usize {
        return Err(LoadError::Invalid(format!(
            "key of {} bytes for a map with {key_size}-byte keys",
            key.len()
        )));
    }
    let cpus = if is_percpu_map_type(ty) {
        possible_cpus()?
    } else {
        0
    };
    let value_len = map_value_len(ty, value_size, cpus);
    let mut value = vec![0u8; value_len];
    let mut a = [0u8; ATTR_SIZE];
    put_u32(&mut a, 0, map.raw() as u32);
    put_u64(&mut a, 8, key.as_ptr() as u64);
    put_u64(&mut a, 16, value.as_mut_ptr() as u64);
    match bpf(BPF_MAP_LOOKUP_ELEM, &mut a) {
        Ok(_) => Ok(Some(value)),
        Err(e) if e == libc::ENOENT => Ok(None),
        Err(e) => Err(LoadError::Invalid(format!("map lookup failed: errno {e}"))),
    }
}

/// Pin the calling thread to one CPU so per-CPU map state and test runs
/// stay on it.
pub fn pin_to_cpu(cpu: usize) -> Result<(), LoadError> {
    // SAFETY: `set` is a plain bitmask initialised by CPU_ZERO before use,
    // and sched_setaffinity only reads it.
    let r = unsafe {
        let mut set: libc::cpu_set_t = std::mem::zeroed();
        libc::CPU_ZERO(&mut set);
        libc::CPU_SET(cpu, &mut set);
        libc::sched_setaffinity(0, std::mem::size_of::<libc::cpu_set_t>(), &set)
    };
    if r == 0 {
        Ok(())
    } else {
        Err(LoadError::Invalid(format!(
            "sched_setaffinity: {}",
            std::io::Error::last_os_error()
        )))
    }
}

/// A kernel `BPF_MAP_TYPE_RINGBUF` mapped into this process: the consumer
/// page (read-write) and the producer page plus the data area, which the
/// kernel maps twice back to back (read-only).
#[derive(Debug)]
pub struct MappedRing {
    consumer: *mut u64,
    consumer_len: usize,
    producer: *const u8,
    producer_len: usize,
    page: usize,
    size: usize,
}

impl MappedRing {
    /// Map ring buffer `map` of `size` data bytes.
    pub fn new(map: &Fd, size: usize) -> Result<MappedRing, LoadError> {
        // SAFETY: sysconf has no preconditions.
        let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
        let page = usize::try_from(page).map_err(|_| LoadError::Invalid("page size".into()))?;
        let producer_len = page
            .checked_add(
                size.checked_mul(2)
                    .ok_or_else(|| LoadError::Invalid("size".into()))?,
            )
            .ok_or_else(|| LoadError::Invalid("size".into()))?;
        // SAFETY: mapping a ringbuf fd with the offsets and protections
        // `kernel/bpf/ringbuf.c` documents; results are checked below.
        let (c, p) = unsafe {
            let c = libc::mmap(
                std::ptr::null_mut(),
                page,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                map.raw(),
                0,
            );
            let p = libc::mmap(
                std::ptr::null_mut(),
                producer_len,
                libc::PROT_READ,
                libc::MAP_SHARED,
                map.raw(),
                page as libc::off_t,
            );
            (c, p)
        };
        if c == libc::MAP_FAILED || p == libc::MAP_FAILED {
            let e = std::io::Error::last_os_error();
            // SAFETY: unmapping only the regions that were mapped.
            unsafe {
                if c != libc::MAP_FAILED {
                    libc::munmap(c, page);
                }
                if p != libc::MAP_FAILED {
                    libc::munmap(p, producer_len);
                }
            }
            return Err(LoadError::Invalid(format!("ringbuf mmap: {e}")));
        }
        Ok(MappedRing {
            consumer: c as *mut u64,
            consumer_len: page,
            producer: p as *const u8,
            producer_len,
            page,
            size,
        })
    }

    /// Copy out the data area and the positions as
    /// `(data, consumer, producer)`.
    pub fn snapshot(&self) -> (Vec<u8>, u64, u64) {
        // SAFETY: both pointers come from successful mmaps of at least the
        // lengths read; positions are read with volatile loads because the
        // kernel updates them concurrently.
        unsafe {
            let cons = std::ptr::read_volatile(self.consumer);
            let prod = std::ptr::read_volatile(self.producer as *const u64);
            let data = std::slice::from_raw_parts(self.producer.add(self.page), self.size).to_vec();
            (data, cons, prod)
        }
    }

    /// Publish a new consumer position (after reading records).
    pub fn set_consumer(&mut self, pos: u64) {
        // SAFETY: the consumer page is mapped read-write.
        unsafe { std::ptr::write_volatile(self.consumer, pos) }
    }
}

impl Drop for MappedRing {
    fn drop(&mut self) {
        // SAFETY: unmapping exactly the two regions mapped in `new`.
        unsafe {
            libc::munmap(self.consumer as *mut libc::c_void, self.consumer_len);
            libc::munmap(self.producer as *mut libc::c_void, self.producer_len);
        }
    }
}

/// `BPF_BTF_LOAD`: have the kernel validate a BTF blob.
pub fn load_btf(btf: &[u8]) -> Result<Fd, LoadError> {
    let mut log = vec![0u8; 1 << 16];
    let mut a = [0u8; ATTR_SIZE];
    put_u64(&mut a, 0, btf.as_ptr() as u64);
    put_u64(&mut a, 8, log.as_mut_ptr() as u64);
    put_u32(&mut a, 16, btf.len() as u32);
    put_u32(&mut a, 20, log.len() as u32);
    put_u32(&mut a, 24, 1);
    match bpf(BPF_BTF_LOAD, &mut a) {
        Ok(fd) => Ok(Fd(fd)),
        Err(e) if unavailable(e) => Err(LoadError::Unavailable { errno: e }),
        Err(e) => {
            let end = log.iter().position(|&b| b == 0).unwrap_or(log.len());
            Err(LoadError::Rejected {
                errno: e,
                log: String::from_utf8_lossy(&log[..end]).into_owned(),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::program::ProgramType;

    #[test]
    fn vesper_kernel_helpers_match_reference() {
        let names = [
            "",
            "a",
            "map_0.test",
            "0123456789abcde",
            "0123456789abcdef",
            "bad-name",
            "bad name",
            "bad/name",
            "AZaz09_.",
            "non_ascii_\u{00e9}",
            "nul\0byte",
        ];
        for name in names {
            assert_eq!(name_valid(name), name_valid_reference(name), "{name:?}");
        }

        let map_load = RawInsn {
            code: 0x18,
            dst: 1,
            src: pseudo::MAP_FD,
            off: 0,
            imm: 0,
        };
        let other = RawInsn {
            code: 0x18,
            dst: 1,
            src: 0,
            off: 0,
            imm: 9,
        };
        let mk_prog = |insns: Vec<RawInsn>, map_relocs: Vec<(usize, usize)>| Program {
            name: "test".to_owned(),
            prog_type: ProgramType::Xdp,
            license: "Dual MIT/GPL".to_owned(),
            maps: Vec::new(),
            insns,
            map_relocs,
            core_relos: Vec::new(),
            kfuncs: Vec::new(),
            lines: Vec::new(),
            functions: Vec::new(),
            attach: String::new(),
        };

        let cases = [
            (
                mk_prog(vec![map_load, map_load], vec![(0, 0), (1, 1)]),
                vec![7, 13],
            ),
            (mk_prog(vec![map_load], vec![(0, 1)]), vec![7]),
            (mk_prog(vec![map_load], vec![(2, 0)]), vec![7]),
            (mk_prog(vec![other], vec![(0, 0)]), vec![7]),
            (mk_prog(vec![], vec![]), vec![]),
        ];
        for (prog, fds) in cases {
            assert_eq!(relocate(&prog, &fds), relocate_reference(&prog, &fds));
        }

        let cpu_lists = [
            "0",
            "0-7",
            "0-3,8-11",
            "0,2,4-6,15\n",
            "  1-1,3  \t\r\n",
            "10-12,0-2",
            "+0-+3",
            "",
            "   \n",
            "0-",
            "-3",
            "3-1",
            "0-3,",
            ",0-3",
            "0-1-2",
            "0 - 3",
            "abc",
            "0,abc",
            "18446744073709551615",
            "18446744073709551616",
        ];
        for s in cpu_lists {
            assert_eq!(
                parse_possible_cpus(s),
                parse_possible_cpus_reference(s),
                "parse_possible_cpus({s:?})"
            );
        }

        let map_types = [0u32, 1, 2, 5, 6, 9, 10, 20, 21, 22, 27];
        let value_sizes = [0u32, 1, 4, 7, 8, 9, 15, 16, 17, 64, 512];
        let cpu_counts = [0usize, 1, 2, 8, 64];
        for ty in map_types {
            for value_size in value_sizes {
                for cpus in cpu_counts {
                    assert_eq!(
                        map_value_len(ty, value_size, cpus),
                        map_value_len_reference(ty, value_size, cpus),
                        "map_value_len({ty}, {value_size}, {cpus})"
                    );
                }
            }
        }

        let prog_names = [
            "",
            "xdp_pass",
            "0123456789abcde",
            "0123456789abcdef",
            "a-b.c/d e_f!g@h#i$j%k",
            "---...///",
            "non_ascii_\u{00e9}_end",
            "___12345678901234567890",
            "nul\0byte_name",
        ];
        for name in prog_names {
            assert_eq!(
                sanitize_prog_name(name),
                sanitize_prog_name_reference(name),
                "sanitize_prog_name({name:?})"
            );
        }

        let callback = RawInsn {
            code: LD_IMM64,
            dst: 1,
            src: pseudo::FUNC,
            off: 0,
            imm: 0,
        };
        let wrong_code = RawInsn {
            code: 0x07,
            dst: 1,
            src: pseudo::FUNC,
            off: 0,
            imm: 0,
        };
        let insn_cases: &[&[RawInsn]] = &[
            &[],
            &[map_load],
            &[other],
            &[wrong_code],
            &[callback],
            &[map_load, other, callback],
            &[other, wrong_code, map_load],
        ];
        for insns in insn_cases {
            assert_eq!(
                has_callbacks(insns),
                has_callbacks_reference(insns),
                "has_callbacks({insns:?})"
            );
        }
    }
}
