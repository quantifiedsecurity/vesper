#[path = "support/ffi.rs"]
mod ffi;
mod support;

use std::process::Output;

const BUILD_UI: &str = "VESPER_BUILD_UI";
const RGB: &str = "\x1b[38;2;";
const SYNC_START: &str = "\x1b[?2026h";
const SYNC_END: &str = "\x1b[?2026l";
const TAB_PROGRESS: &str = "\x1b]9;4;1;";
const TAB_CLEAR: &str = "\x1b]9;4;0\x07";
const ALTERNATE_SCREEN: &str = "\x1b[?1049h";
const DUSK_KEYWORD: &str = "\x1b[38;2;255;143;156m";
const CURLY_UNDERLINE: &str = "\x1b[4:3m";
const WIDE_REDRAW: &str = "\x1b[?2026h\x1b[3A\r";
const COMPACT_REDRAW: &str = "\x1b[?2026h\x1b[1A\r";
const MAX_FRAME_BYTES: usize = 16 * 1024;
#[cfg(unix)]
const CURSOR_SHOW: &str = "\x1b[?25h";

fn build(args: &[&str], env: &[(&str, &str)]) -> Output {
    let dir = ffi::Temp::new("build-viz");
    dir.write("main.ves", "pub fn main() -> u64 { 0 }\n");
    let output = support::vesper()
        .env_remove(BUILD_UI)
        .env_remove("NO_COLOR")
        .env_remove("COLORFGBG")
        .env("TERM", "xterm-256color")
        .env("COLORTERM", "truecolor")
        .env("CI", "true")
        .env("GITHUB_ACTIONS", "true")
        .envs(env.iter().copied())
        .current_dir(&dir.0)
        .args(["build", "main.ves", "-o", "result.exe"])
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

#[test]
fn redirected_ci_is_truecolor_and_append_only() {
    for args in [&[][..], &["--ui=ansi"][..]] {
        let output = build(args, &[]);
        assert_eq!(output.stdout, b"built result.exe\n");
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(stderr.contains(RGB));
        assert!(stderr.contains("27 source bytes"));
        assert!(stderr.contains("checked functions"));
        assert!(stderr.contains("codegen·isa"));
        assert!(stderr.contains("1 emitted functions"));
        assert!(stderr.contains("object bytes"));
        assert!(stderr.contains("link·seal"));
        assert!(stderr.contains("artifact bytes"));
        assert!(stderr.contains("Build complete"));
        assert!(!stderr.contains(SYNC_START));
        assert!(!stderr.contains(TAB_PROGRESS));
        assert!(!stderr.contains(TAB_CLEAR));
        assert!(!stderr.contains('\r'));
    }
}

#[test]
fn disabling_optimization_marks_the_skipped_phase() {
    let output = build(&["--no-opt", "--ui=ansi"], &[]);
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("fusion·opt"));
    assert!(stderr.contains("[NO-OPT]"));
    assert!(!stderr.contains("accepted rewrites"));
}

#[test]
fn simple_and_json_suppress_visualizer_bytes() {
    for (args, env) in [
        (&["--simple"][..], &[][..]),
        (&["--simple", "--ui=live"][..], &[][..]),
        (&["--ui=simple", "--ui=live"][..], &[][..]),
        (&["--ui", "simple"][..], &[][..]),
        (&["--ui=live"][..], &[(BUILD_UI, "simple")][..]),
        (&["--json", "--ui=live"][..], &[][..]),
    ] {
        assert!(build(args, env).stderr.is_empty(), "{args:?} {env:?}");
    }
}

#[test]
fn dawn_uses_the_chroma_palette_in_ci() {
    let stderr =
        String::from_utf8(build(&[], &[("VESPER_THEME", "dawn"), ("TERM", "linux")]).stderr)
            .unwrap();
    assert!(stderr.contains("\x1b[38;2;139;60;0m"));
    assert!(stderr.contains("\x1b[38;2;1;97;55m"));
}

#[test]
fn forced_live_syncs_and_no_color_keeps_the_structure() {
    let live = String::from_utf8(build(&["--ui", "live"], &[("COLUMNS", "120")]).stderr).unwrap();
    assert!(live.contains(RGB));
    assert!(live.contains(SYNC_START));
    assert_eq!(
        live.matches(SYNC_START).count(),
        live.matches(SYNC_END).count()
    );
    for frame in live.split(SYNC_START).skip(1) {
        let (body, _) = frame.split_once(SYNC_END).unwrap();
        assert!(body.len() <= MAX_FRAME_BYTES);
    }
    assert!(live.contains("\n  │ "));
    assert!(live.contains("phase 7/7"));
    assert!(live.matches(WIDE_REDRAW).count() >= 3, "{live}");
    assert!(live.contains('○'));
    assert!(live.contains(TAB_PROGRESS));
    assert!(live.contains(TAB_CLEAR));
    assert!(!live.contains(ALTERNATE_SCREEN));

    let stencil = String::from_utf8(build(&["--ui=live"], &[("NO_COLOR", "1")]).stderr).unwrap();
    assert!(stencil.contains("▸ codegen·isa"));
    assert!(stencil.contains("● Build complete"));
    assert!(!stencil.contains('\x1b'));
}

#[test]
fn compact_live_keeps_tab_progress_with_single_line_phases() {
    let live = String::from_utf8(build(&["--ui=live"], &[("COLUMNS", "40")]).stderr).unwrap();
    assert!(live.contains(TAB_PROGRESS));
    assert!(live.contains(TAB_CLEAR));
    assert!(!live.contains("\n  │ "));
    assert!(live.matches(COMPACT_REDRAW).count() >= 3, "{live}");
    assert!(live.contains('━'));
    assert!(!live.contains("artifact bytes"));
}

#[test]
fn library_export_reports_the_symbol_count_on_stderr() {
    let dir = ffi::Temp::new("build-viz-export");
    dir.write(
        "Loom.toml",
        "[package]\nname = \"@test/viz-export\"\nversion = \"0.1.0\"\nedition = \"2026\"\n",
    );
    std::fs::create_dir(dir.0.join("src")).unwrap();
    dir.write(
        "src/lib.ves",
        "pub fn add(a: u64, b: u64) -> u64 { wrapping_add(a, b) }\n",
    );
    for (input, object) in [(".", "package.o"), ("src/lib.ves", "single.o")] {
        let output = support::vesper()
            .env_remove(BUILD_UI)
            .env_remove("NO_COLOR")
            .env("TERM", "xterm-256color")
            .current_dir(&dir.0)
            .args([
                "build",
                input,
                "--lib",
                "--lib-name",
                "probe",
                "--ui=ansi",
                "-o",
                object,
            ])
            .output()
            .unwrap();
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(output.status.success(), "{stderr}");
        assert_eq!(
            String::from_utf8(output.stdout).unwrap(),
            format!("built {object} (1 exported function(s), vesper.native.export-abi/1)\n")
        );
        assert!(stderr.contains("export·abi"));
        assert!(stderr.contains("1 exported functions"));
        assert!(dir.0.join(object).is_file());
    }
}

#[test]
fn failed_builds_color_source_excerpts_and_clear_tab_progress() {
    let dir = ffi::Temp::new("build-viz-failure");
    for source in [
        "pub fn main() -> u64 { nonexistent() }",
        "pub fn main() -> u64 { ) }",
    ] {
        dir.write("broken.ves", &format!("{source}\n"));
        let output = support::vesper()
            .env_remove(BUILD_UI)
            .env_remove("NO_COLOR")
            .env("TERM", "xterm-256color")
            .env("COLORTERM", "truecolor")
            .env_remove("COLORFGBG")
            .env("VESPER_THEME", "dusk")
            .current_dir(&dir.0)
            .args(["build", "broken.ves", "--ui=live", "-o", "result.exe"])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1));
        assert!(output.stdout.is_empty());
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(
            stderr.lines().any(|line| {
                line.split_once('│').is_some_and(|(gutter, excerpt)| {
                    gutter.trim() == "1" && excerpt.contains(&format!("{DUSK_KEYWORD}fn"))
                })
            }),
            "{stderr}"
        );
        assert!(stderr.contains("Build failed"));
        assert!(stderr.contains(TAB_CLEAR));
    }
}

#[test]
fn quiet_and_monochrome_failures_keep_plain_diagnostic_excerpts() {
    let dir = ffi::Temp::new("build-viz-plain-diagnostics");
    let source = "pub fn main() -> u64 { nonexistent() }";
    dir.write("broken.ves", &format!("{source}\n"));
    for (mode, monochrome) in [("--simple", false), ("--ui=ansi", true), ("--json", false)] {
        let mut command = support::vesper();
        command
            .env_remove(BUILD_UI)
            .env_remove("NO_COLOR")
            .env("TERM", "xterm-256color")
            .env("COLORTERM", "truecolor")
            .current_dir(&dir.0)
            .args(["build", "broken.ves", mode]);
        if monochrome {
            command.env("NO_COLOR", "1");
        }
        let output = command.output().unwrap();
        assert_eq!(output.status.code(), Some(1));
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(!stderr.contains('\x1b'), "{stderr}");
        if mode == "--json" {
            let diagnostics: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
            assert_eq!(diagnostics[0]["code"], "E0201");
        } else {
            assert!(stderr.contains(source), "{stderr}");
            assert!(output.stdout.is_empty());
        }
    }
}

#[test]
fn ownership_diagnostic_underlines_the_pattern_binding_and_use() {
    let output = support::vesper()
        .env_remove(BUILD_UI)
        .env_remove("NO_COLOR")
        .env("TERM", "xterm-256color")
        .env("COLORTERM", "truecolor")
        .args([
            "build",
            "tests/fixtures/tensor_types/reject/lease_unreleased.ves",
            "--ui=ansi",
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("[E0302]"), "{stderr}");
    let excerpt = stderr
        .lines()
        .find_map(|line| {
            line.split_once('│')
                .filter(|(number, _)| number.trim() == "6")
                .map(|(_, source)| source)
        })
        .unwrap_or_else(|| panic!("missing source excerpt: {stderr}"));
    assert_eq!(
        excerpt.matches(&format!("{CURLY_UNDERLINE}seq")).count(),
        2,
        "{excerpt}"
    );
}

#[test]
fn forge_ownership_diagnostic_underlines_the_original_binding() {
    let dir = ffi::Temp::new("build-viz-forge-ownership");
    dir.write(
        "main.ves",
        concat!(
            "linear struct Tx {}\n",
            "fn make() -> Tx {\n    Tx {}\n}\n",
            "sugar keep: call {\n    rule (keep!($x:expr_syntax)) => {\n        $x\n    }\n}\n",
            "fn main() -> u64 {\n    let tx = make();\n    keep!(0)\n}\n",
        ),
    );
    let output = support::vesper()
        .env_remove(BUILD_UI)
        .env_remove("NO_COLOR")
        .env("TERM", "xterm-256color")
        .env("COLORTERM", "truecolor")
        .current_dir(&dir.0)
        .args(["build", "main.ves", "--ui=ansi"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("[E0302]"), "{stderr}");
    assert!(stderr.contains("main.ves:12:"), "{stderr}");
    let binding = stderr
        .lines()
        .find(|line| line.trim_start().starts_with("11 │ "))
        .unwrap_or_else(|| panic!("missing original binding: {stderr}"));
    assert!(
        binding.contains(&format!("{CURLY_UNDERLINE}tx")),
        "{binding}"
    );
}

#[cfg(unix)]
#[test]
fn missing_linker_does_not_show_a_source_excerpt() {
    let dir = ffi::Temp::new("build-viz-missing-linker");
    dir.write("main.ves", "pub fn main() -> u64 { 0 }\n");
    let output = support::vesper()
        .env_remove(BUILD_UI)
        .env_remove("NO_COLOR")
        .env("TERM", "xterm-256color")
        .env("COLORTERM", "truecolor")
        .current_dir(&dir.0)
        .args([
            "build",
            "main.ves",
            "--ui=ansi",
            "--linker",
            "./build-viz-missing-linker",
            "-o",
            "result",
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("Build failed"), "{stderr}");
    assert!(stderr.contains("build-viz-missing-linker"), "{stderr}");
    assert!(!stderr.contains("pub fn main()"), "{stderr}");
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn native_refusal_highlights_the_definition_that_failed() {
    let dir = ffi::Temp::new("build-viz-native-refusal");
    dir.write(
        "denorm.ves",
        "fn main() -> u64 { rejected() }\n\nfn rejected() -> u64 eff [ConstDenorm] { 1 }\n",
    );
    let output = support::vesper()
        .env_remove(BUILD_UI)
        .env_remove("NO_COLOR")
        .env_remove("COLORFGBG")
        .env_remove("VESPER_THEME")
        .env("TERM", "xterm-256color")
        .env("COLORTERM", "truecolor")
        .current_dir(&dir.0)
        .args([
            "build",
            "denorm.ves",
            "--ui=ansi",
            "--target",
            "x86_64-unknown-linux-gnu",
            "-o",
            "result",
        ])
        .output()
        .unwrap();
    // The reference backend accepts this definition. The self-hosted serial
    // Cranelift backend rejects its header after semantic checking succeeds.
    if output.status.success() {
        return;
    }
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("[E-NATIVE]"), "{stderr}");
    assert!(stderr.contains("no body plan for a definition"), "{stderr}");
    assert!(stderr.contains("denorm.ves:3:1"), "{stderr}");
    assert!(
        stderr.contains(&format!("3 │ {DUSK_KEYWORD}fn")),
        "{stderr}"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn live_build_uses_the_resized_terminal_after_linking() {
    use std::{
        fs::File,
        io::{self, Read, Write},
        os::fd::{AsRawFd, FromRawFd},
        process::{Command, Stdio},
        time::{Duration, Instant},
    };

    const WIDE_COLUMNS: u16 = 121;
    const NARROW_COLUMNS: u16 = 40;
    const TERMINAL_ROWS: u16 = 24;
    const LINKER_READY: &[u8] = b"build-viz linker waiting";
    const TIMEOUT: Duration = Duration::from_secs(30);

    fn size(columns: u16) -> libc::winsize {
        libc::winsize {
            ws_row: TERMINAL_ROWS,
            ws_col: columns,
            ws_xpixel: 0,
            ws_ypixel: 0,
        }
    }

    fn receive(terminal: &mut File, bytes: &mut Vec<u8>, deadline: Instant) -> bool {
        let timeout = deadline.saturating_duration_since(Instant::now());
        assert!(
            !timeout.is_zero(),
            "terminal timed out: {:?}",
            String::from_utf8_lossy(bytes)
        );
        let mut poll = libc::pollfd {
            fd: terminal.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        let ready = unsafe { libc::poll(&mut poll, 1, timeout.as_millis().try_into().unwrap()) };
        if ready == -1 && io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
            return true;
        }
        assert!(
            ready > 0,
            "terminal poll failed or timed out: {:?}",
            String::from_utf8_lossy(bytes)
        );
        let mut chunk = [0; 4096];
        match terminal.read(&mut chunk) {
            Ok(0) => false,
            Ok(len) => {
                bytes.extend_from_slice(&chunk[..len]);
                true
            }
            Err(error) if error.raw_os_error() == Some(libc::EIO) => false,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => true,
            Err(error) => panic!("read from terminal: {error}"),
        }
    }

    let dir = ffi::Temp::new("build-viz-resize");
    dir.write("main.ves", "pub fn main() -> u64 { 0 }\n");
    dir.write(
        "resize-linker.c",
        "#include <stdio.h>\n#include <unistd.h>\n\
         int main(int argc, char **argv) {\n\
             (void)argc;\n\
             fputs(\"build-viz linker waiting\\n\", stderr);\n\
             fflush(stderr);\n\
             if (getchar() == EOF) return 2;\n\
             argv[0] = \"cc\";\n\
             execvp(argv[0], argv);\n\
             return 3;\n\
         }\n",
    );
    let linker = dir.0.join("resize-linker");
    let cc = Command::new("cc")
        .current_dir(&dir.0)
        .args(["resize-linker.c", "-o"])
        .arg(&linker)
        .output()
        .unwrap();
    assert!(
        cc.status.success(),
        "{}",
        String::from_utf8_lossy(&cc.stderr)
    );

    let mut master = -1;
    let mut slave = -1;
    let wide = size(WIDE_COLUMNS);
    assert_eq!(
        unsafe {
            libc::openpty(
                &mut master,
                &mut slave,
                std::ptr::null_mut(),
                std::ptr::null(),
                &wide,
            )
        },
        0,
        "openpty: {}",
        io::Error::last_os_error()
    );
    let mut terminal = unsafe { File::from_raw_fd(master) };
    let stderr = unsafe { File::from_raw_fd(slave) };
    assert_eq!(
        unsafe { libc::fcntl(master, libc::F_SETFD, libc::FD_CLOEXEC) },
        0
    );
    let mut command = support::vesper();
    command
        .env_remove(BUILD_UI)
        .env_remove("NO_COLOR")
        .env("TERM", "xterm-256color")
        .env("COLORTERM", "truecolor")
        .current_dir(&dir.0)
        .args(["build", "main.ves", "--linker"])
        .arg(linker)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(stderr);
    let mut child = command.spawn().unwrap();
    drop(command);

    let deadline = Instant::now() + TIMEOUT;
    let mut transcript = Vec::new();
    let marker = loop {
        if let Some(at) = transcript
            .windows(LINKER_READY.len())
            .position(|w| w == LINKER_READY)
        {
            break at + LINKER_READY.len();
        }
        assert!(receive(&mut terminal, &mut transcript, deadline));
    };
    let narrow = size(NARROW_COLUMNS);
    assert_eq!(
        unsafe { libc::ioctl(terminal.as_raw_fd(), libc::TIOCSWINSZ, &narrow) },
        0
    );
    child.stdin.take().unwrap().write_all(b"\n").unwrap();
    while receive(&mut terminal, &mut transcript, deadline) {}
    let output = child.wait_with_output().unwrap();
    let before = String::from_utf8_lossy(&transcript[..marker]);
    let after = String::from_utf8_lossy(&transcript[marker..]);
    assert!(output.status.success(), "{before}{after}");
    assert!(before.contains("phase 7/7"), "{before}");
    assert!(after.contains("link·seal"), "{after}");
    assert!(!after.contains("phase 7/7"), "{after}");
    assert!(!after.contains("artifact bytes"), "{after}");
    assert!(after.contains(TAB_CLEAR), "{after}");
}

#[cfg(target_os = "linux")]
#[test]
fn an_interrupted_link_clears_tab_progress_and_exits_by_signal() {
    use std::os::unix::process::ExitStatusExt;
    use std::process::Command;

    let dir = ffi::Temp::new("build-viz-interrupt");
    dir.write("main.ves", "pub fn main() -> u64 { 0 }\n");
    dir.write(
        "interrupt-linker.c",
        "#define _POSIX_C_SOURCE 200809L\n#include <signal.h>\n#include <time.h>\n#include <unistd.h>\n\
         int main(void) {\n\
             if (kill(getppid(), SIGTERM) != 0) return 2;\n\
             const struct timespec signal_delay = { .tv_nsec = 100000000L };\n\
             nanosleep(&signal_delay, 0);\n\
             return 1;\n\
         }\n",
    );
    let linker = dir.0.join("interrupt-linker");
    let cc = Command::new("cc")
        .current_dir(&dir.0)
        .args(["interrupt-linker.c", "-o"])
        .arg(&linker)
        .output()
        .unwrap();
    assert!(
        cc.status.success(),
        "{}",
        String::from_utf8_lossy(&cc.stderr)
    );

    let output = support::vesper()
        .env_remove(BUILD_UI)
        .env_remove("NO_COLOR")
        .env("TERM", "xterm-256color")
        .current_dir(&dir.0)
        .args(["build", "main.ves", "--ui=live", "--linker"])
        .arg(linker)
        .output()
        .unwrap();
    assert_eq!(output.status.signal(), Some(libc::SIGTERM));
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains(TAB_PROGRESS));
    assert!(stderr.contains(TAB_CLEAR));
    assert!(stderr.contains(CURSOR_SHOW));
    assert!(!stderr.contains("Build failed"));
}
