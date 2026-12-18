//! Checks that every directory under `packages/` is listed in the gate's
//! tables, and drives the Rust-free CLI package on small inputs. The compiler
//! package builds, the lowering smokes and the `.vsys` refusal moved to
//! `tests/wasm-probes/compiler-packages` (#8345).
mod support;

use support::packages::*;
use support::*;

#[test]
fn stage2_fixed_point_lists_every_package() {
    let mut listed: Vec<String> = COMPILER_PACKAGES
        .iter()
        .map(|(_, _, rel, _, _)| *rel)
        .chain(STAGE2_PACKAGE_GAPS.iter().map(|(_, _, rel, _, _)| *rel))
        .chain(STAGE2_CRANELIFT_PACKAGES.iter().map(|(_, _, rel, _)| *rel))
        .chain(STAGE2_HOST_PACKAGES.iter().map(|(_, _, rel, _, _)| *rel))
        .map(|rel| rel.trim_start_matches("packages/").to_string())
        .chain(
            STAGE2_PACKAGES_COVERED_ELSEWHERE
                .iter()
                .map(|(d, _)| d.to_string()),
        )
        .collect();
    let n = listed.len();
    listed.sort();
    listed.dedup();
    assert_eq!(n, listed.len(), "a package is listed twice");
    let mut on_disk: Vec<String> = std::fs::read_dir(repo().join("packages"))
        .expect("read packages/")
        .filter_map(|e| {
            let e = e.ok()?;
            (e.file_type().ok()?.is_dir() && e.path().join("Loom.toml").is_file()
                || e.file_name() == "vesper-std")
                .then(|| e.file_name().to_string_lossy().into_owned())
        })
        .collect();
    on_disk.sort();
    assert_eq!(
        listed, on_disk,
        "every directory under packages/ must be in COMPILER_PACKAGES, STAGE2_CRANELIFT_PACKAGES, STAGE2_HOST_PACKAGES, STAGE2_PACKAGE_GAPS or STAGE2_PACKAGES_COVERED_ELSEWHERE (crates/vesper-stage2-gate/tests/support/packages.rs)"
    );
}

/// @vesper/cli's replacement for @vesper/driver-engines' engines module
/// (#2919), which its Stage 2 build reads instead of that module (#2990).
const CLI_ENGINES_OVERRIDE: &str =
    "packages/vesper-cli/stage2-override/@vesper/driver-engines/engines.ves";
/// The module it replaces.
const DRIVER_ENGINES_MODULE: &str = "packages/vesper-driver-engines/src/engines.ves";
/// Where a public function's signature starts.
const PUB_FN: &str = "pub fn ";
/// Where a flattened signature's effect row starts.
const EFFECT_ROW: &str = "eff[";
/// The only kind of effect the override may add to a row: the foreign
/// libraries its own Stage 2 body calls.
const FFI_EFFECT: &str = "Ffi[";

/// The public function signatures of a Vesper module, each from `pub fn`
/// to its body's `{`, with whitespace removed and the `_` that marks an
/// unused parameter dropped, so a refusing body and a working one compare
/// equal.
fn pub_signatures(text: &str) -> Vec<String> {
    let mut out: Vec<String> = text
        .match_indices(PUB_FN)
        .filter_map(|(at, _)| {
            let sig = &text[at..at + text[at..].find('{')?];
            let flat: String = sig.split_whitespace().collect::<Vec<_>>().join(" ");
            Some(flat.replace("(_", "(").replace(" _", " ").replace(' ', ""))
        })
        .collect();
    out.sort();
    out
}

/// A flattened signature split into everything before its effect row and
/// the row's effects (none when it has no row).
fn split_row(sig: &str) -> (String, Vec<String>) {
    let Some(at) = sig.find(EFFECT_ROW) else {
        return (sig.to_string(), Vec::new());
    };
    let row = &sig[at + EFFECT_ROW.len()..sig.rfind(']').unwrap_or(sig.len())];
    let mut effects = Vec::new();
    let (mut depth, mut start) = (0usize, 0usize);
    for (i, ch) in row.char_indices() {
        match ch {
            '[' => depth += 1,
            ']' => depth -= 1,
            ',' if depth == 0 => {
                effects.push(row[start..i].to_string());
                start = i + 1;
            }
            _ => {}
        }
    }
    if start < row.len() {
        effects.push(row[start..].to_string());
    }
    (sig[..at].to_string(), effects)
}

/// The override declares every public function of the module it replaces,
/// with the same parameters, result and row, so @vesper/driver-engines'
/// lib.ves (`pub use self::engines::{..}`) and its callers build against
/// either one. Its row may also name the foreign libraries its own body
/// calls (`Ffi[RunHost]` for `test_run`), which @vesper/driver-engines does
/// not import and so cannot declare.
#[test]
fn cli_engines_override_matches_the_engines_module() {
    let read = |rel: &str| {
        std::fs::read_to_string(repo().join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
    };
    let rows = |rel: &str| {
        let mut sigs: Vec<_> = pub_signatures(&read(rel))
            .iter()
            .map(|s| split_row(s))
            .collect();
        sigs.sort();
        sigs
    };
    let ours = rows(CLI_ENGINES_OVERRIDE);
    let theirs = rows(DRIVER_ENGINES_MODULE);
    assert!(
        !theirs.is_empty(),
        "{DRIVER_ENGINES_MODULE} has no public functions"
    );
    let heads =
        |sigs: &[(String, Vec<String>)]| sigs.iter().map(|s| s.0.clone()).collect::<Vec<_>>();
    assert_eq!(
        heads(&ours),
        heads(&theirs),
        "{CLI_ENGINES_OVERRIDE} must declare {DRIVER_ENGINES_MODULE}'s public functions"
    );
    for ((head, our_row), (_, their_row)) in ours.iter().zip(&theirs) {
        for effect in their_row {
            assert!(
                our_row.contains(effect),
                "{CLI_ENGINES_OVERRIDE}: {head} drops {effect} from its row"
            );
        }
        for effect in our_row {
            assert!(
                their_row.contains(effect) || effect.starts_with(FFI_EFFECT),
                "{CLI_ENGINES_OVERRIDE}: {head} adds {effect}, which is not a foreign library"
            );
        }
    }
}

#[test]
fn doc_formats_multi_digit_parser_diagnostic_code() {
    with_large_stack(|| {
        let dir = fresh("doc-parser-code");
        let b = stage_a(&dir).next(&dir, "stage2_b.wasm", "stage B (built by A)");
        let out = dir.join("vesper-cli.wasm");
        let bytes = b
            .build_wide(&dir, &["packages/vesper-cli", "/out/vesper-cli.wasm"], &out)
            .unwrap_or_else(|e| panic!("building packages/vesper-cli:\n{e}"));
        let cli = Compiler::new("vesper-cli", bytes, Some(sidecar_path(&out, ".syms")));
        let probe = dir.join("bad_yield.ves");
        std::fs::write(&probe, "fn main() -> i64 { yield 1; 0 }\n").unwrap();
        let args = vec![
            String::from("vesper"),
            String::from("doc"),
            String::from("--json"),
            String::from("bad_yield.ves"),
        ];
        let ans = cli.prepared.answer(&args, &dir).unwrap();
        assert_ne!(ans.code, 0, "expected doc on invalid syntax to fail");
        let stderr = String::from_utf8_lossy(&ans.stderr);
        assert!(
            stderr.contains("E0222"),
            "expected multi-digit parser code E0222 without declining, got:\n{stderr}"
        );
        std::fs::remove_dir_all(dir).unwrap();
    });
}

#[test]
fn doc_admits_empty_and_comment_only_modules() {
    with_large_stack(|| {
        let dir = fresh("doc-admit-empty");
        let b = stage_a(&dir).next(&dir, "stage2_b.wasm", "stage B (built by A)");
        let out = dir.join("vesper-cli.wasm");
        let bytes = b
            .build_wide(&dir, &["packages/vesper-cli", "/out/vesper-cli.wasm"], &out)
            .unwrap_or_else(|e| panic!("building packages/vesper-cli:\n{e}"));
        let cli = Compiler::new("vesper-cli", bytes, Some(sidecar_path(&out, ".syms")));
        for (file, source) in [
            ("empty.ves", ""),
            ("docs_only.ves", "/// Module documentation.\n"),
        ] {
            std::fs::write(dir.join(file), source).unwrap();
            let args = vec![
                String::from("vesper"),
                String::from("doc"),
                String::from("--json"),
                String::from(file),
            ];
            let ans = cli.prepared.answer(&args, &dir).unwrap();
            let stdout = String::from_utf8_lossy(&ans.stdout);
            let stderr = String::from_utf8_lossy(&ans.stderr);
            assert_eq!(
                ans.code, 0,
                "expected doc --json on {file} to succeed, stderr:\n{stderr}\nstdout:\n{stdout}"
            );
            assert!(
                stdout.contains("\"status\": \"valid\"") && stdout.contains("\"document\": {"),
                "expected valid doc --json output for {file}, got:\n{stdout}"
            );
        }
        std::fs::remove_dir_all(dir).unwrap();
    });
}

#[test]
fn cli_script_cli_lowering_matches_rust() {
    with_large_stack(|| {
        let dir = fresh("cli-script-cli");
        let b = stage_a(&dir).next(&dir, "stage2_b.wasm", "stage B (built by A)");
        let out = dir.join("vesper-cli.wasm");
        let bytes = b
            .build_wide(&dir, &["packages/vesper-cli", "/out/vesper-cli.wasm"], &out)
            .unwrap_or_else(|e| panic!("building packages/vesper-cli:\n{e}"));
        let cli = Compiler::new("vesper-cli", bytes, Some(sidecar_path(&out, ".syms")));

        let cases: &[(&str, &str)] = &[
            (
                "duplicate_attr",
                "@cli\nstruct A { x: i64 }\n@cli\nstruct B { y: i64 }\nfn main(in a: A) -> i64 { 0 }\n",
            ),
            ("not_before_struct", "@cli\nfn main() -> i64 { 0 }\n"),
            (
                "repeated_field",
                "@cli\nstruct Args { port: u16, port: u16 }\nfn main(in a: Args) -> i64 { 0 }\n",
            ),
            (
                "bad_range",
                "@cli\nstruct Args { port: u16 is 10..=2 }\nfn main(in a: Args) -> i64 { 0 }\n",
            ),
            (
                "bad_field_name",
                "@cli\nstruct Args { help: bool }\nfn main(in a: Args) -> i64 { 0 }\n",
            ),
            (
                "bad_main_sig",
                "@cli\nstruct Args { verbose: bool }\nfn main() -> i64 { 0 }\n",
            ),
        ];

        let mut wrong = Vec::new();
        for (name, source) in cases {
            let rel = format!("{name}.ves");
            let path = dir.join(&rel);
            std::fs::write(&path, source).unwrap();
            let argv = vec!["vesper".to_string(), rel];
            let answer = cli
                .prepared
                .answer(&argv, &dir)
                .unwrap_or_else(|e| panic!("vesper {argv:?} trapped: {e}"));
            let stderr = String::from_utf8_lossy(&answer.stderr);
            if answer.code == 0
                || !stderr.contains("E0117")
                || stderr.contains("not yet in the Rust-free vesper")
            {
                wrong.push(format!(
                    "{name} unexpected answer: code={} stderr={stderr}",
                    answer.code
                ));
            }
        }

        // Valid @cli scripts lower before command-literal lowering (`E0116`),
        // proving `lower_cli` succeeds on valid `@cli` structs (range, doc,
        // switch, Option, OsStr, Unit return) and hands off to `lower_commands`.
        let valid_cases: &[(&str, &str)] = &[
            (
                "valid_cli_cmd",
                "@cli\nstruct Args {\n    /// Port\n    port: u16 is 1..=65535,\n    verbose: bool,\n}\nfn main(in args: Args) -> i64 {\n    let _ = cmd\"tool *{args.port}suffix\";\n    0\n}\n",
            ),
            (
                "valid_cli_os_opt",
                "@cli\nstruct Config {\n    label: Option[String],\n    target: OsStr,\n}\nfn main(config: Config) {\n    let _ = cmd\"tool *{config.target}suffix\";\n}\n",
            ),
        ];
        for (name, source) in valid_cases {
            let valid_rel = format!("{name}.ves");
            let valid_path = dir.join(&valid_rel);
            std::fs::write(&valid_path, source).unwrap();
            let argv_cmd = vec!["vesper".to_string(), valid_rel];
            let answer_cmd = cli
                .prepared
                .answer(&argv_cmd, &dir)
                .unwrap_or_else(|e| panic!("vesper {argv_cmd:?} trapped: {e}"));
            let stderr_cmd = String::from_utf8_lossy(&answer_cmd.stderr);
            if answer_cmd.code == 0
                || !stderr_cmd.contains("E0116")
                || stderr_cmd.contains("not yet in the Rust-free vesper")
            {
                wrong.push(format!(
                    "{name} unexpected: code={} stderr={stderr_cmd}",
                    answer_cmd.code
                ));
            }
        }

        let _ = std::fs::remove_dir_all(&dir);
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    });
}

#[test]
fn cli_build_tee_package_checks_vsys_before_park() {
    with_large_stack(|| {
        let dir = fresh("cli-build-tee-vsys");
        let b = stage_a(&dir).next(&dir, "stage2_b.wasm", "stage B (built by A)");
        let out = dir.join("vesper-cli.wasm");
        let bytes = b
            .build_wide(&dir, &["packages/vesper-cli", "/out/vesper-cli.wasm"], &out)
            .unwrap_or_else(|e| panic!("building packages/vesper-cli:\n{e}"));
        let cli = Compiler::new("vesper-cli", bytes, Some(sidecar_path(&out, ".syms")));

        // 1. Failing package WITHOUT .vsys imports + --tee reports its check error,
        //    not `NOT_YET_TEE_PACKAGE`.
        let plain_dir = dir.join("plain_pkg");
        std::fs::create_dir_all(plain_dir.join("src")).unwrap();
        std::fs::write(
            plain_dir.join("Loom.toml"),
            "[package]\nname = \"@test/plain_tee\"\nversion = \"0.1.0\"\nedition = \"2026\"\n",
        )
        .unwrap();
        std::fs::write(
            plain_dir.join("src/main.ves"),
            "fn main() -> i64 { missing_symbol }\n",
        )
        .unwrap();
        let argv_plain = vec![
            "vesper".to_string(),
            "build".to_string(),
            "plain_pkg".to_string(),
            "--tee".to_string(),
            "--target".to_string(),
            "x86_64-unknown-linux-gnu".to_string(),
            "-o".to_string(),
            "plain.out".to_string(),
        ];
        let ans_plain = cli
            .prepared
            .answer(&argv_plain, &dir)
            .unwrap_or_else(|e| panic!("vesper {argv_plain:?} trapped: {e}"));
        let err_plain = String::from_utf8_lossy(&ans_plain.stderr);
        assert_ne!(ans_plain.code, 0);
        assert!(
            !err_plain.contains("not yet in the Rust-free vesper"),
            "plain_pkg should not decline: {err_plain}"
        );
        assert!(
            err_plain.contains("missing_symbol"),
            "plain_pkg should report check error: {err_plain}"
        );

        // 2. Package WITH .vsys imports + --tee reports VSYS_EXCLUSIVE,
        //    not `NOT_YET_TEE_PACKAGE`.
        let repo = repo();
        let argv_vsys = vec![
            "vesper".to_string(),
            "build".to_string(),
            "crates/vesper-port-harness/tests/stage2_executable/vsys_stdout".to_string(),
            "--tee".to_string(),
            "--target".to_string(),
            "x86_64-unknown-linux-gnu".to_string(),
            "-o".to_string(),
            "crates/vesper-port-harness/tests/stage2_executable/vsys_stdout/vsys.out".to_string(),
        ];
        let ans_vsys = cli
            .prepared
            .answer(&argv_vsys, &repo)
            .unwrap_or_else(|e| panic!("vesper {argv_vsys:?} trapped: {e}"));
        let err_vsys = String::from_utf8_lossy(&ans_vsys.stderr);
        assert_ne!(ans_vsys.code, 0);
        assert!(
            err_vsys.contains("do not apply to packages with .vsys imports yet"),
            "vsys_stdout should report VSYS_EXCLUSIVE: {err_vsys}"
        );

        let _ = std::fs::remove_dir_all(&dir);
    });
}

#[test]
fn cli_migrate_call_modes_package_lookup() {
    with_large_stack(|| {
        let dir = fresh("cli-migrate-call-modes");
        let b = stage_a(&dir).next(&dir, "stage2_b.wasm", "stage B (built by A)");
        let out = dir.join("vesper-cli.wasm");
        let bytes = b
            .build_wide(&dir, &["packages/vesper-cli", "/out/vesper-cli.wasm"], &out)
            .unwrap_or_else(|e| panic!("building packages/vesper-cli:\n{e}"));
        let cli = Compiler::new("vesper-cli", bytes, Some(sidecar_path(&out, ".syms")));

        let pkg_dir = dir.join("pkg");
        std::fs::create_dir_all(pkg_dir.join("src")).unwrap();
        std::fs::write(
            pkg_dir.join("Loom.toml"),
            "[package]\nname = \"@test/migrate_pkg\"\nversion = \"0.1.0\"\nedition = \"2026\"\n",
        )
        .unwrap();
        std::fs::write(
            pkg_dir.join("src/helper.ves"),
            "pub fn bump(inout n: u64) { n = n +% 1; }\n",
        )
        .unwrap();
        std::fs::write(
            pkg_dir.join("src/main.ves"),
            "use self::helper::bump;\nfn main() -> u64 { let mut n = 0u64; bump(n); n }\n",
        )
        .unwrap();

        let argv = vec![
            "vesper".to_string(),
            "migrate".to_string(),
            "--call-modes".to_string(),
            "pkg/src/main.ves".to_string(),
        ];
        let ans = cli
            .prepared
            .answer(&argv, &dir)
            .unwrap_or_else(|e| panic!("vesper {argv:?} trapped: {e}"));
        let stdout = String::from_utf8_lossy(&ans.stdout);
        let stderr = String::from_utf8_lossy(&ans.stderr);
        assert_eq!(ans.code, 0, "stderr={stderr}");
        assert!(
            stdout.contains("bump(inout n)"),
            "expected rewritten call mode in stdout: {stdout}"
        );

        let _ = std::fs::remove_dir_all(&dir);
    });
}

#[test]
fn cli_script_cmd_syntax_error_reports_diagnostics() {
    with_large_stack(|| {
        let dir = fresh("cli-script-cmd-syntax");
        let b = stage_a(&dir).next(&dir, "stage2_b.wasm", "stage B (built by A)");
        let out = dir.join("vesper-cli.wasm");
        let bytes = b
            .build_wide(&dir, &["packages/vesper-cli", "/out/vesper-cli.wasm"], &out)
            .unwrap_or_else(|e| panic!("building packages/vesper-cli:\n{e}"));
        let cli = Compiler::new("vesper-cli", bytes, Some(sidecar_path(&out, ".syms")));

        let path = dir.join("broken_cmd.ves");
        std::fs::write(&path, "fn main() -> i64 { let _ = cmd\"echo hi\"; 1 + }\n").unwrap();

        let argv = vec!["vesper".to_string(), "broken_cmd.ves".to_string()];
        let ans = cli
            .prepared
            .answer(&argv, &dir)
            .unwrap_or_else(|e| panic!("vesper {argv:?} trapped: {e}"));
        let stderr = String::from_utf8_lossy(&ans.stderr);
        assert_ne!(ans.code, 0);
        assert!(
            !stderr.contains("not yet in the Rust-free vesper"),
            "should not decline: {stderr}"
        );
        assert!(
            stderr.contains("E0002") && stderr.contains("script package failed to load"),
            "expected E0002 syntax diagnostic in stderr: {stderr}"
        );

        let _ = std::fs::remove_dir_all(&dir);
    });
}
