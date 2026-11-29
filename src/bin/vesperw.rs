//! Windows GUI-subsystem launcher for unattended Vesper scripts.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
#[path = "../script_windows.rs"]
mod script_windows;

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    use std::{env, os::windows::process::CommandExt, process};

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let result = script_windows::guard_process_tree()
        .and_then(|()| env::current_exe())
        .and_then(|launcher| {
            process::Command::new(launcher.with_file_name("vesper.exe"))
                .creation_flags(CREATE_NO_WINDOW)
                .args(env::args_os().skip(1))
                .status()
        });
    match result {
        Ok(status) => process::exit(status.code().unwrap_or(1)),
        Err(error) => {
            eprintln!("vesperw: {error}");
            process::ExitCode::FAILURE
        }
    }
}

#[cfg(not(windows))]
fn main() -> std::process::ExitCode {
    eprintln!("vesperw is a Windows launcher");
    std::process::ExitCode::FAILURE
}
