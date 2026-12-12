//! Link the native shipping guest's x64 COFF output with the MSVC tools.

use super::{ARCHIVE_SEARCH_PATH, C_SOURCE, ExeLinkInput, PREBUILT_OBJECT};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

const MSVC_TARGET: &str = "x86_64-pc-windows-msvc";
const WINDOWS_OBJECT: &str = "obj";
const MASM_SOURCE: &str = "asm";
const HOST_LINKER: &str = "link.exe";
const STATIC_CRT: &[&str] = &[
    "libcmt.lib",
    "libucrt.lib",
    "libvcruntime.lib",
    "kernel32.lib",
];
const CRT_LINK_NAMES: &[&str] = &["c", "m"];

pub(super) fn check_target(target: &str) -> Result<(), String> {
    if target == MSVC_TARGET {
        Ok(())
    } else {
        Err(format!(
            "the Windows shipping linker supports {MSVC_TARGET}, requested {target}"
        ))
    }
}

fn path_arg(prefix: &str, path: &Path) -> OsString {
    let mut arg = OsString::from(prefix);
    arg.push(path);
    arg
}

fn tool(name: &str, args: &[&str]) -> Command {
    let mut command =
        cc::windows_registry::find(MSVC_TARGET, name).unwrap_or_else(|| Command::new(name));
    command.args(args);
    command
}

fn run(command: &mut Command) -> Result<(), String> {
    let program = PathBuf::from(command.get_program());
    crate::run(command, &program)
}

pub(super) fn assemble(source: &Path, object: &Path) -> Result<(), String> {
    let (mut command, out) = match source.extension().and_then(|ext| ext.to_str()) {
        Some(C_SOURCE) => (tool("cl.exe", &["/nologo", "/c", "/O2", "/MT"]), "/Fo"),
        Some(MASM_SOURCE) => (tool("ml64.exe", &["/nologo", "/c"]), "/Fo"),
        _ => (
            tool("clang.exe", &[&format!("--target={MSVC_TARGET}"), "-c"]),
            "-o",
        ),
    };
    let object = std::path::absolute(object).map_err(|e| format!("{}: {e}", object.display()))?;
    // cl misreads extended-length input paths from the staged WASI package.
    // The source's directory also holds the package's local includes.
    let source = std::path::absolute(source).map_err(|e| format!("{}: {e}", source.display()))?;
    let name = source
        .file_name()
        .ok_or("package source needs a file name")?;
    run(command
        .current_dir(source.with_file_name(""))
        .arg(path_arg(out, &object))
        .arg(name))
}

/// Link the x64 COFF guest object with its package objects and static or import libraries.
pub fn link_executable(
    object: &Path,
    plan: &[ExeLinkInput],
    dir: &Path,
    exe: &Path,
) -> Result<(), String> {
    super::backend::Backend::from_environment()?.verify_link_plan(plan)?;
    let mut command = tool(
        HOST_LINKER,
        &[
            "/NOLOGO",
            "/SUBSYSTEM:CONSOLE",
            "/MACHINE:X64",
            "/DEBUG:NONE",
            "/OPT:REF,ICF",
        ],
    );
    command.arg(path_arg("/OUT:", exe)).arg(object);
    if let Some(paths) = std::env::var_os(ARCHIVE_SEARCH_PATH) {
        for path in std::env::split_paths(&paths) {
            command.arg(path_arg("/LIBPATH:", &path));
        }
    }
    for (index, input) in plan.iter().enumerate() {
        match input {
            ExeLinkInput::Object(path)
                if matches!(
                    path.extension().and_then(|ext| ext.to_str()),
                    Some(PREBUILT_OBJECT | WINDOWS_OBJECT)
                ) =>
            {
                command.arg(path);
            }
            ExeLinkInput::Object(path) => {
                let compiled = dir.join(format!("package-object-{index}.obj"));
                assemble(path, &compiled)?;
                command.arg(compiled);
            }
            ExeLinkInput::Library { name, .. } if !CRT_LINK_NAMES.contains(&name.as_str()) => {
                command.arg(format!("{name}.lib"));
            }
            ExeLinkInput::Library { .. } => {}
        }
    }
    run(command.args(STATIC_CRT))
}
