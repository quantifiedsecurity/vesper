//! Stage 2 native Pulse/Source session executable tests.
//!
//! Loads `packages/vesper-native-lib` in-process via JIT (the canonical pattern
//! from `self_host_native_lib.rs`), invokes `executable_object` directly with
//! `Calls` wire bytes, verifies object symbols across all 4 supported targets,
//! verifies unsupported target and text-output diagnostics, and links & runs
//! `pipe.ves` and `ticket_tally.ves` against `libvesper_pulse_rt.a`.
#![cfg(any(
    all(
        target_os = "linux",
        any(target_arch = "x86_64", target_arch = "aarch64")
    ),
    all(target_os = "windows", target_arch = "x86_64", target_env = "msvc"),
    all(target_os = "macos", target_arch = "aarch64")
))]

#[path = "../../../tests/common/check_words.rs"]
mod check_words;
#[path = "../../../tests/common/codegen_calls_words.rs"]
mod codegen_calls_words;
#[path = "../../../tests/common/ir_words.rs"]
mod ir_words;

use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        OnceLock,
        atomic::{AtomicU64, Ordering},
    },
};

use vesper::codegen_swap::{self, CodegenHooks};
use vesper::native::WordFunction;
use vesper_codegen_swap_test::foreign_package;

const PACKAGE: &str = "packages/vesper-native-lib";
const RUNTIME_ENV: &str = "VESPER_PULSE_RT";
const RUNTIME_RUNFILES_DIR: &str = "VESPER_TEST_PULSE_RT_DIR";
const PIPE_SOURCE: &str = include_str!("../../../tests/fixtures/session_exe/pipe.ves");
const TICKET_TALLY_SOURCE: &str = include_str!("../../../examples/native-pulse/ticket_tally.ves");
const ENTRY: &str = "main";
const SESSION_ENTRY: &str = "vesper_session_main";
const PARK_SYMBOL: &str = "vesper_fiber_park";
const SESSION_RUN_SYMBOL: &str = "vesper_pulse_run_v2";
const TYPED_RUN_SYMBOL: &str = "vesper_pulse_run_typed_v2";
const MODULE_NAME: &str = "vesper";
const FLAGS_BASE: &str = "enable_llvm_abi_extensions=true;is_pic=true;opt_level=speed";
const WINDOWS_STACK_PROBES: &str = ";enable_probestack=true;probestack_strategy=inline";
const TARGETS: [&str; 4] = [
    "x86_64-unknown-linux-gnu",
    "aarch64-unknown-linux-gnu",
    "aarch64-apple-darwin",
    "x86_64-pc-windows-msvc",
];

const WORD_BYTES: usize = 8;
const OPTIMIZE_TASK: u64 = 1;
const KEEP_CLIF_OFF: u64 = 0;
const SOURCE_LOCATIONS_ON: u64 = 1;
const ONE_EXPORT: u64 = 1;
const STATUS_OK: u64 = 0;

// Minimal object-file symbol table parser constants (ELF64, Mach-O 64, COFF).
const ELF_MAGIC: [u8; 4] = [0x7f, b'E', b'L', b'F'];
const ELF_SHT_SYMTAB: u32 = 2;
const ELF_SHN_UNDEF: u16 = 0;
const ELF64_SYM_SIZE: usize = 24;
const MACHO64_MAGIC_LE: u32 = 0xfeed_facf;
const MACHO_LC_SYMTAB: u32 = 2;
const MACHO_N_TYPE_MASK: u8 = 0x0e;
const MACHO_N_UNDF: u8 = 0;
const MACHO64_HEADER_SIZE: usize = 32;
const MACHO64_NLIST_SIZE: usize = 16;
const COFF_MACHINE_AMD64: u16 = 0x8664;
const COFF_SYM_SIZE: usize = 18;
const COFF_SHORT_NAME_LEN: usize = 8;
const COFF_SYM_UNDEFINED: i16 = 0;

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

fn host_target() -> &'static str {
    if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        "x86_64-unknown-linux-gnu"
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        "aarch64-unknown-linux-gnu"
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        "aarch64-apple-darwin"
    } else {
        "x86_64-pc-windows-msvc"
    }
}

fn repo() -> PathBuf {
    for base in [
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."),
        PathBuf::from("."),
    ] {
        if base.join(PACKAGE).join("Loom.toml").exists() {
            return base;
        }
    }
    panic!("cannot find {PACKAGE}");
}

fn temp_dir(tag: &str) -> PathBuf {
    let n = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "vesper-stage2-session-{}-{tag}-{n}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// The JIT's sequence runtime, for `HostCall` to free returned sequences.
const JIT_RUNTIME: vesper_port_abi::SeqRuntime = {
    extern "C" fn new(cap: i64, stride: i64) -> i64 {
        vesper::seq::native_runtime::vesper_seq_new(cap as u64, stride as u64) as i64
    }
    extern "C" fn free(handle: i64) -> i64 {
        vesper::seq::native_runtime::vesper_seq_free(handle as u64) as i64
    }
    vesper_port_abi::SeqRuntime { new, free }
};

const JIT_STACK_SIZE: usize = 32 * 1024 * 1024;

fn executable_object_fn() -> &'static WordFunction {
    static ENTRY_FN: OnceLock<WordFunction> = OnceLock::new();
    ENTRY_FN.get_or_init(|| {
        std::thread::Builder::new()
            .name("stage2-native-lib-jit".into())
            .stack_size(JIT_STACK_SIZE)
            .spawn(|| {
                codegen_swap::with_hooks(CodegenHooks::default(), || {
                    let checked = foreign_package(&repo(), PACKAGE);
                    let symbols = vesper_cranelift_sys::symbols();
                    checked
                        .word_function("executable_object", &symbols, false)
                        .unwrap_or_else(|e| panic!("executable_object: {e}"))
                })
            })
            .expect("spawn jit builder thread")
            .join()
            .expect("jit builder thread panicked")
    })
}

fn call_executable_object(request: &[u8]) -> Vec<u8> {
    let f = executable_object_fn();
    let req = request.to_vec();
    std::thread::Builder::new()
        .name("stage2-native-lib-call".into())
        .stack_size(JIT_STACK_SIZE)
        .spawn(move || {
            let call = vesper_port_abi::HostCall::new().bytes(&req);
            // SAFETY: `executable_object` takes one `in Slice[u8]` and returns a live
            // sequence of the JIT runtime holding bytes, which `HostCall` copies and frees.
            unsafe { call.seq(JIT_RUNTIME, |w| f.call(w).unwrap()) }
        })
        .expect("spawn jit call thread")
        .join()
        .expect("jit call thread panicked")
}

fn put_word(out: &mut Vec<u8>, v: u64) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn put_bytes(out: &mut Vec<u8>, bytes: &[u8]) {
    put_word(out, bytes.len() as u64);
    out.extend_from_slice(bytes);
}

fn read_u64(bytes: &[u8], pos: &mut usize) -> u64 {
    let end = *pos + WORD_BYTES;
    let slice: [u8; WORD_BYTES] = bytes[*pos..end].try_into().unwrap();
    *pos = end;
    u64::from_le_bytes(slice)
}

fn read_bytes<'a>(bytes: &'a [u8], pos: &mut usize) -> &'a [u8] {
    let len = read_u64(bytes, pos) as usize;
    let end = *pos + len;
    let out = &bytes[*pos..end];
    *pos = end;
    out
}

fn emit_stage2_session_object(source: &str, target: &str) -> Result<Vec<u8>, String> {
    let parsed = vesper::parser::parse(source);
    assert!(
        parsed.diagnostics.is_empty(),
        "parse failed: {:?}",
        parsed.diagnostics
    );
    let checked = vesper::check::check(&parsed.module);
    assert!(
        checked.diagnostics.is_empty(),
        "check failed: {:?}",
        checked.diagnostics
    );
    let world = checked.world;
    let program = vesper::ir_swap::lower(&world);
    let tasks = vec![(ENTRY.to_string(), OPTIMIZE_TASK)];
    let calls_wire = codegen_calls_words::calls_input_flags_wide(&world, &program, &tasks)
        .expect("calls_input_flags_wide returned None");

    let mut flags = String::from(FLAGS_BASE);
    if target.contains("windows") {
        flags.push_str(WINDOWS_STACK_PROBES);
    }

    let mut req = Vec::new();
    put_bytes(&mut req, target.as_bytes());
    put_bytes(&mut req, flags.as_bytes());
    put_bytes(&mut req, MODULE_NAME.as_bytes());
    put_word(&mut req, KEEP_CLIF_OFF);
    put_word(&mut req, SOURCE_LOCATIONS_ON);
    put_word(&mut req, ONE_EXPORT);
    put_bytes(&mut req, ENTRY.as_bytes());
    put_bytes(&mut req, ENTRY.as_bytes());
    put_bytes(&mut req, &calls_wire);

    let reply = call_executable_object(&req);
    let mut pos = 0;
    let status = read_u64(&reply, &mut pos);
    if status == STATUS_OK {
        let obj = read_bytes(&reply, &mut pos).to_vec();
        Ok(obj)
    } else {
        let msg = read_bytes(&reply, &mut pos);
        Err(String::from_utf8_lossy(msg).into_owned())
    }
}

fn read_u16_le(b: &[u8], off: usize) -> u16 {
    u16::from_le_bytes(b[off..off + 2].try_into().unwrap())
}

fn read_i16_le(b: &[u8], off: usize) -> i16 {
    i16::from_le_bytes(b[off..off + 2].try_into().unwrap())
}

fn read_u32_le(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes(b[off..off + 4].try_into().unwrap())
}

fn read_u64_le(b: &[u8], off: usize) -> u64 {
    u64::from_le_bytes(b[off..off + 8].try_into().unwrap())
}

fn cstr_at(buf: &[u8], off: usize) -> String {
    let tail = &buf[off..];
    let end = tail.iter().position(|&c| c == 0).unwrap_or(tail.len());
    String::from_utf8_lossy(&tail[..end]).into_owned()
}

/// Parses `(symbol_name, is_undefined)` from ELF64, Mach-O 64, or COFF x86_64 objects.
fn parse_object_symbols(bytes: &[u8]) -> Vec<(String, bool)> {
    if bytes.starts_with(&ELF_MAGIC) {
        let e_shoff = read_u64_le(bytes, 40) as usize;
        let e_shentsize = read_u16_le(bytes, 58) as usize;
        let e_shnum = read_u16_le(bytes, 60) as usize;
        let mut syms = Vec::new();
        for i in 0..e_shnum {
            let sh = e_shoff + i * e_shentsize;
            let sh_type = read_u32_le(bytes, sh + 4);
            if sh_type != ELF_SHT_SYMTAB {
                continue;
            }
            let sym_off = read_u64_le(bytes, sh + 24) as usize;
            let sym_size = read_u64_le(bytes, sh + 32) as usize;
            let sh_link = read_u32_le(bytes, sh + 40) as usize;
            let str_sh = e_shoff + sh_link * e_shentsize;
            let str_off = read_u64_le(bytes, str_sh + 24) as usize;
            let str_size = read_u64_le(bytes, str_sh + 32) as usize;
            let strtab = &bytes[str_off..str_off + str_size];
            let count = sym_size / ELF64_SYM_SIZE;
            for j in 0..count {
                let s = sym_off + j * ELF64_SYM_SIZE;
                let st_name = read_u32_le(bytes, s) as usize;
                let st_shndx = read_u16_le(bytes, s + 6);
                let name = cstr_at(strtab, st_name);
                if !name.is_empty() {
                    syms.push((name, st_shndx == ELF_SHN_UNDEF));
                }
            }
        }
        return syms;
    }

    if bytes.len() >= MACHO64_HEADER_SIZE && read_u32_le(bytes, 0) == MACHO64_MAGIC_LE {
        let ncmds = read_u32_le(bytes, 16) as usize;
        let mut off = MACHO64_HEADER_SIZE;
        let mut syms = Vec::new();
        for _ in 0..ncmds {
            let cmd = read_u32_le(bytes, off);
            let cmdsize = read_u32_le(bytes, off + 4) as usize;
            if cmd == MACHO_LC_SYMTAB {
                let symoff = read_u32_le(bytes, off + 8) as usize;
                let nsyms = read_u32_le(bytes, off + 12) as usize;
                let stroff = read_u32_le(bytes, off + 16) as usize;
                let strsize = read_u32_le(bytes, off + 20) as usize;
                let strtab = &bytes[stroff..stroff + strsize];
                for j in 0..nsyms {
                    let s = symoff + j * MACHO64_NLIST_SIZE;
                    let n_strx = read_u32_le(bytes, s) as usize;
                    let n_type = bytes[s + 4];
                    let name = cstr_at(strtab, n_strx);
                    if !name.is_empty() {
                        let undef = (n_type & MACHO_N_TYPE_MASK) == MACHO_N_UNDF;
                        syms.push((name, undef));
                    }
                }
            }
            off += cmdsize;
        }
        return syms;
    }

    if bytes.len() >= 20 && read_u16_le(bytes, 0) == COFF_MACHINE_AMD64 {
        let sym_off = read_u32_le(bytes, 8) as usize;
        let nsyms = read_u32_le(bytes, 12) as usize;
        let str_off = sym_off + nsyms * COFF_SYM_SIZE;
        let strtab = &bytes[str_off..];
        let mut syms = Vec::new();
        let mut i = 0;
        while i < nsyms {
            let s = sym_off + i * COFF_SYM_SIZE;
            let name = if read_u32_le(bytes, s) == 0 {
                let off = read_u32_le(bytes, s + 4) as usize;
                cstr_at(strtab, off)
            } else {
                let raw = &bytes[s..s + COFF_SHORT_NAME_LEN];
                let end = raw.iter().position(|&c| c == 0).unwrap_or(raw.len());
                String::from_utf8_lossy(&raw[..end]).into_owned()
            };
            let section = read_i16_le(bytes, s + 12);
            let aux = bytes[s + 17] as usize;
            if !name.is_empty() {
                syms.push((name, section == COFF_SYM_UNDEFINED));
            }
            i += 1 + aux;
        }
        return syms;
    }

    panic!("unrecognized object file format (len={})", bytes.len());
}

fn runtime() -> &'static Path {
    static RUNTIME: OnceLock<PathBuf> = OnceLock::new();
    RUNTIME.get_or_init(build_runtime)
}

fn build_runtime() -> PathBuf {
    if let Some(p) = std::env::var_os(RUNTIME_ENV) {
        return PathBuf::from(p);
    }
    let archive = if cfg!(windows) {
        "vesper_pulse_rt.lib"
    } else {
        "libvesper_pulse_rt.a"
    };
    if let Some(dir) = std::env::var_os(RUNTIME_RUNFILES_DIR) {
        return PathBuf::from(dir).join(archive);
    }
    let mut build = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    build
        .current_dir(repo())
        .args(["build", "--locked", "-p", "vesper-pulse-rt"]);
    assert!(build.status().unwrap().success());
    repo().join("target/debug").join(archive)
}

fn link_session_exe(obj: &Path, runtime_lib: &Path, exe: &Path) {
    let out = if cfg!(windows) {
        Command::new("link.exe")
            .arg(obj)
            .arg(runtime_lib)
            .arg(format!("/OUT:{}", exe.display()))
            .arg("ws2_32.lib")
            .arg("userenv.lib")
            .arg("bcrypt.lib")
            .arg("ntdll.lib")
            .output()
            .unwrap()
    } else if cfg!(target_os = "macos") {
        Command::new("cc")
            .arg(obj)
            .arg(runtime_lib)
            .arg("-o")
            .arg(exe)
            .arg("-lm")
            .arg("-lpthread")
            .output()
            .unwrap()
    } else {
        Command::new("cc")
            .arg(obj)
            .arg(runtime_lib)
            .arg("-o")
            .arg(exe)
            .arg("-lm")
            .arg("-lpthread")
            .arg("-ldl")
            .output()
            .unwrap()
    };
    assert!(
        out.status.success(),
        "linking {} failed:\nstdout: {}\nstderr: {}",
        exe.display(),
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn stage2_session_emit_object_symbols_on_all_four_targets() {
    for target in TARGETS {
        let pipe_bytes = emit_stage2_session_object(PIPE_SOURCE, target)
            .unwrap_or_else(|e| panic!("{target} pipe Stage 2 emit failed: {e}"));
        let pipe_syms = parse_object_symbols(&pipe_bytes);
        for (name, undefined) in [
            (ENTRY, false),
            (SESSION_ENTRY, false),
            (PARK_SYMBOL, true),
            (SESSION_RUN_SYMBOL, true),
        ] {
            assert!(
                pipe_syms
                    .iter()
                    .any(|(s, u)| s.trim_start_matches('_') == name && *u == undefined),
                "{target}: missing symbol {name} (undefined={undefined}) in {pipe_syms:?}"
            );
        }

        let tally_bytes = emit_stage2_session_object(TICKET_TALLY_SOURCE, target)
            .unwrap_or_else(|e| panic!("{target} ticket_tally Stage 2 emit failed: {e}"));
        let tally_syms = parse_object_symbols(&tally_bytes);
        assert!(
            tally_syms
                .iter()
                .any(|(s, u)| *u && s.trim_start_matches('_') == TYPED_RUN_SYMBOL),
            "{target}: missing typed run symbol {TYPED_RUN_SYMBOL} in {tally_syms:?}"
        );
    }
}

#[test]
fn stage2_session_rejects_unsupported_targets() {
    for bad_target in ["wasm32-wasip2", "riscv64gc-unknown-linux-gnu"] {
        let err = emit_stage2_session_object(PIPE_SOURCE, bad_target)
            .expect_err(&format!("{bad_target} should have been rejected"));
        assert!(
            err.contains("unsupported")
                || err.contains("not been implemented")
                || err.contains(bad_target),
            "{bad_target}: unexpected diagnostic: {err}"
        );
    }
}

#[test]
fn stage2_session_rejects_text_outputs_at_every_depth() {
    const DECLARATIONS: &str = r#"
        copy enum Tick { Ticked, TickFailed(u32), TickCancelled }
        linear effect Pulse { fn pause() -> Tick; }
        struct Details { message: String }
        enum Response { Empty, WithDetails(Details) }
    "#;
    let target = host_target();
    for entry in [
        "fn main() -> String eff [Pulse] { Pulse::pause(); String::with_capacity(4) }",
        "fn main() -> Response eff [Pulse] { Pulse::pause(); Empty }",
        "fn main() -> u64 eff [Pulse, Fail[Details]] { Pulse::pause(); 0 }",
    ] {
        let source = format!("{DECLARATIONS}\n{entry}\n");
        let err = emit_stage2_session_object(&source, target)
            .expect_err(&format!("{entry} should have been rejected"));
        assert!(
            err.contains("text output String"),
            "{entry}: expected 'text output String', got: {err}"
        );
    }
}

#[test]
fn stage2_session_build_and_run_pipe_and_ticket_tally() {
    let dir = temp_dir("e2e");
    let rt = runtime();
    let target = host_target();

    // 1. Emit with Stage 2 `vesper-native-lib::executable_object`, link with
    //    `libvesper_pulse_rt.a`, and run `pipe.ves`.
    let pipe_bytes = emit_stage2_session_object(PIPE_SOURCE, target)
        .unwrap_or_else(|e| panic!("pipe Stage 2 emit failed: {e}"));
    let pipe_obj = dir.join("pipe.o");
    let pipe_exe = dir.join(if cfg!(windows) { "pipe.exe" } else { "pipe" });
    fs::write(&pipe_obj, &pipe_bytes).unwrap();
    link_session_exe(&pipe_obj, rt, &pipe_exe);

    let mut child = Command::new(&pipe_exe)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    {
        let mut stdin = child.stdin.take().unwrap();
        stdin.write_all(&10u64.to_le_bytes()).unwrap();
        stdin.write_all(&20u64.to_le_bytes()).unwrap();
    }
    let out = child.wait_with_output().unwrap();
    // first = 10 + 8 = 18, second = 20 + 8 = 28, sum = 46 (returned as exit code).
    assert_eq!(
        out.status.code(),
        Some(46),
        "pipe stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    // 2. Emit `ticket_tally.ves`, link with `libvesper_pulse_rt.a`, and run it.
    let tally_bytes = emit_stage2_session_object(TICKET_TALLY_SOURCE, target)
        .unwrap_or_else(|e| panic!("ticket_tally Stage 2 emit failed: {e}"));
    let tally_obj = dir.join("ticket_tally.o");
    let tally_exe = dir.join(if cfg!(windows) {
        "ticket_tally.exe"
    } else {
        "ticket_tally"
    });
    fs::write(&tally_obj, &tally_bytes).unwrap();
    link_session_exe(&tally_obj, rt, &tally_exe);

    let mut child = Command::new(&tally_exe)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    {
        let mut stdin = child.stdin.take().unwrap();
        stdin.write_all(&10u64.to_le_bytes()).unwrap();
        stdin.write_all(&20u64.to_le_bytes()).unwrap();
        stdin.write_all(&30u64.to_le_bytes()).unwrap();
        stdin.write_all(&40u64.to_le_bytes()).unwrap();
    }
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "ticket_tally run failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    let compact: String = stdout.chars().filter(|c| !c.is_whitespace()).collect();
    assert_eq!(
        compact,
        r#"{"last":{"hi":40,"lo":30},"paused":1,"tally":{"bytes":32,"cancelled":0,"failed":0,"reads":2,"sum":100},"ticket":207}"#,
        "unexpected ticket_tally JSON: {stdout}"
    );

    let _ = fs::remove_dir_all(&dir);
}
