//! The standalone backend and the native SH7 CLI must support the same
//! required sources on the same five hosted object targets.
use super::{
    EMIT_OBJECT, LINK_MATH, LINKER, OUTPUT_FLAG, TRIPLE, checked, cross_runner, fixtures,
    foreign_object, run,
};
use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

#[path = "../../../vesper-stage2-gate/tests/support/native_corpus_cases.rs"]
mod cases;

const REALTIME_CASES: &[&str] = &["hosted_effect_fmod", "hosted_closure_fmod"];
const FLOAT_RESULT: &str = " -> f64";
const REALTIME_RESULT: &str = " -> f64 eff [Realtime]";
const FINDING: &str = "error[realtime/rt-unknown-callee]";
const BACKEND_REFUSAL: &str = "stage=native_backend";
const REMAINDER: &str = "fmod";
const REJECTED: i32 = 1;
const WRAP_ENTRY: &str = "-Wl,--wrap=main";
const ENTRY_DRIVER: &str = "../../tests/fixtures/stage2_executable/entry.c";
// Historical Rust objects can call the handler runtime. This archive must
// match the reference compiler and target and must never supply candidate symbols.
const REFERENCE_FIBER_ABI: &str = "VESPER_REFERENCE_FIBER_ABI";
const ARM_REFERENCE_FIBER_ABI: &str = "VESPER_AARCH64_REFERENCE_FIBER_ABI";

fn emit_command(compiler: &Path, target: &str, source: &Path, output: &Path) -> Command {
    let mut command = Command::new(compiler);
    command
        .args(["emit", "--emit", EMIT_OBJECT, "--target", target])
        .arg(source)
        .arg("-o")
        .arg(output);
    command
}

fn emit(compiler: &Path, target: &str, source: &Path, output: &Path) -> Result<(), String> {
    checked(&mut emit_command(compiler, target, source, output))?;
    let bytes = std::fs::read(output).map_err(|e| format!("{target}: no readable object: {e}"))?;
    foreign_object::require_function(target, &bytes, "main")
}

// Check the publication boundary on the hosted entry path. Its conservative
// refusal currently lacks the module emitter's precise verifier diagnostic.
// The oracle must identify the actual forbidden call. A front-end failure,
// crash or object left on disk is never a successful rejection.
fn check_realtime(
    compiler: &Path,
    reference: &Path,
    scratch: &Path,
    arm: Option<&cross_runner::Tools>,
) -> usize {
    let forbidden = format!("`{REMAINDER}`");
    let mut pairs = 0;
    for name in REALTIME_CASES {
        let control = fixtures().join(format!("{name}.ves"));
        let source = std::fs::read_to_string(&control).unwrap();
        let realtime = scratch.join(format!("{name}-realtime.ves"));
        std::fs::write(&realtime, source.replace(FLOAT_RESULT, REALTIME_RESULT)).unwrap();
        for target in foreign_object::HOSTED_TARGETS {
            let output = scratch.join(format!("{name}-{target}.o"));
            let oracle = scratch.join(format!("{name}-{target}-rust.o"));
            for (tool, object) in [(reference, &oracle), (compiler, &output)] {
                emit(tool, target, &control, object).unwrap();
                let bytes = std::fs::read(object).unwrap();
                let interface = foreign_object::inspect(&bytes, target).unwrap();
                assert!(
                    interface
                        .imports
                        .iter()
                        .any(|symbol| symbol.strip_prefix('_').unwrap_or(symbol) == REMAINDER),
                    "no {REMAINDER} relocation in {}: {interface:?}",
                    object.display()
                );
                let rejected = object.with_extension("rejected.o");
                let result = run(&mut emit_command(tool, target, &realtime, &rejected)).unwrap();
                let diagnostic = String::from_utf8_lossy(&result.stderr);
                let finding = diagnostic.contains(FINDING) && diagnostic.contains(&forbidden);
                let refused = tool == compiler && diagnostic.contains(BACKEND_REFUSAL);
                assert!(
                    result.status.code() == Some(REJECTED)
                        && result.stdout.is_empty()
                        && !rejected.try_exists().unwrap()
                        && (finding || refused),
                    "{} {name} {target}: {result:?}",
                    tool.display()
                );
            }
            if target == TRIPLE {
                compare_programs(&control, &output, &oracle, None).unwrap();
            } else if target == foreign_object::ARM_LINUX && arm.is_some() {
                compare_programs(&control, &output, &oracle, arm).unwrap();
            }
            pairs += 1;
        }
    }
    eprintln!("SH7 hosted Realtime: {pairs} controls and {pairs} rejections");
    pairs + pairs
}

// The corpus is made of parameterless functions. Its entries are callable
// objects, including aggregate results returned through a hidden pointer.
// Fail closed on a new signature until it has a matching caller.
fn caller(source: &Path) -> Result<String, String> {
    let text = std::fs::read_to_string(source).map_err(|e| e.to_string())?;
    let mut signature = text
        .split_once("fn main()")
        .and_then(|(_, rest)| rest.split_once('{'))
        .ok_or("expected a parameterless main")?
        .0
        .split_whitespace()
        .collect::<String>();
    // The formatter leaves a trailing comma in a multiline result tuple.
    // Preserve singleton tuples and keep the caller whitelist exhaustive.
    if let Some(prefix) = signature.strip_suffix(",)")
        && prefix.contains(',')
    {
        signature = format!("{prefix})");
    }
    let kind = match signature.as_str() {
        "" => "UNIT",
        "->i64" | "->u64" => "WORD",
        "->bool" => "BOOL",
        "->f64" => "FLOAT",
        "->String" => "STRING",
        "->Empty" => "RESULT_WORDS=1",
        "->(i64,i64)" => "RESULT_WORDS=2",
        "->(u32,u64,i64)" => "RESULT_WORDS=3",
        "->(i64,i64,i64,u64)" | "->(i64,i64,i64,bool)" => "RESULT_WORDS=4",
        "->(u8,u8,u64,u64,i64,i64,i64)" => "RESULT_WORDS=7",
        "->(Option[Option[i64]],Option[Option[u8]],i64,i64,i64)"
        | "->(bool,bool,bool,bool,bool,bool,(bool,bool,bool))"
        | "->(i64,bool,u8,Pair[u32],i64,bool,(i64,i64))" => "RESULT_WORDS=9",
        "->(f64,f64,f64,f64,f64,f64,(bool,bool,bool,bool,bool,bool),(bool,bool,bool,bool,bool,bool),bool,f64)"
        | "->((u8,u8),(u16,u16),(u32,u32),(u64,u64),(usize,usize),(i8,i8),(i16,i16),(i32,i32),(i64,i64),(isize,isize))" => {
            "RESULT_WORDS=20"
        }
        _ => return Err(format!("missing native caller for main{signature}")),
    };
    Ok(format!("-D{kind}"))
}

#[test]
fn tuple_caller_accepts_formatting_but_rejects_unknown_layouts() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("entry.ves");
    for result in ["(i64, i64)", "(\n    i64,\n    i64,\n)"] {
        std::fs::write(&path, format!("fn main() -> {result} {{ (0, 0) }}")).unwrap();
        assert_eq!(caller(&path).unwrap(), "-DRESULT_WORDS=2");
    }
    for result in ["(i64,)", "(i64, f64,)"] {
        std::fs::write(&path, format!("fn main() -> {result} {{}}")).unwrap();
        assert!(caller(&path).is_err());
    }
}

fn compare_programs(
    source: &Path,
    candidate: &Path,
    reference: &Path,
    cross: Option<&cross_runner::Tools>,
) -> Result<(), String> {
    let result = caller(source)?;
    let execute = |object: &Path| {
        let program = object.with_extension("exe");
        let mut linker = cross.map_or_else(|| Command::new(LINKER), cross_runner::Tools::linker);
        linker
            .arg(&result)
            .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join(ENTRY_DRIVER))
            .arg(WRAP_ENTRY)
            .arg(object);
        let archive_env = if cross.is_some() {
            ARM_REFERENCE_FIBER_ABI
        } else {
            REFERENCE_FIBER_ABI
        };
        if object == reference
            && let Some(archive) = super::env_path(archive_env)
        {
            if !archive.is_file() {
                return Err(format!(
                    "{archive_env} is not a file: {}",
                    archive.display()
                ));
            }
            linker.arg(archive);
        }
        checked(linker.args([LINK_MATH, OUTPUT_FLAG]).arg(&program))?;
        match cross {
            Some(tools) => tools.run_program(&program),
            None => run(&mut Command::new(program)),
        }
    };
    let expected = execute(reference)?;
    let actual = execute(candidate)?;
    // The region fault tests intentionally exit with diagnostics. A
    // broken emulator must not make two identical launch errors pass.
    const REGION_FAULT: i32 = 70;
    let answered = expected.status.success()
        || (expected.status.code() == Some(REGION_FAULT)
            && expected.stderr.starts_with(b"vesper: native region fault:"));
    if !answered || expected != actual {
        return Err(format!("Rust {expected:?}, SH7 {actual:?}"));
    }
    Ok(())
}

pub(super) fn check(compiler: &Path, reference: &Path) -> usize {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let scratch = tempfile::tempdir().expect("SH7 corpus output directory");
    let mut seen = BTreeSet::new();
    for fixture in cases::REQUIRED.iter().chain(cases::PENDING) {
        assert!(
            seen.insert(fixture),
            "duplicate native corpus fixture {fixture}"
        );
    }
    let total = cases::REQUIRED.len();
    assert!(total > 0, "empty required native corpus");
    let targets = foreign_object::HOSTED_TARGETS;
    let runners = cross_runner::configured().expect("valid corpus cross runners");
    let arm = runners.get(foreign_object::ARM_LINUX);
    let mut passed = [0; foreign_object::HOSTED_TARGETS.len()];
    let mut failures = Vec::new();
    let mut complete = 0;
    let mut linked = 0;
    let mut cross_linked = 0;
    for (index, fixture) in cases::REQUIRED.iter().enumerate() {
        let source = root.join(fixture);
        assert!(source.is_file(), "missing native corpus source {fixture}");
        let before = failures.len();
        for (target, count) in targets.into_iter().zip(&mut passed) {
            // Every invocation gets a new path, even for fixtures with
            // identical basenames. A success without a write must fail.
            let output = scratch.path().join(format!("{index}-{target}.o"));
            let oracle = scratch.path().join(format!("{index}-{target}-rust.o"));
            let compare = || -> Result<(), String> {
                emit(reference, target, &source, &oracle)?;
                emit(compiler, target, &source, &output)?;
                if target == TRIPLE {
                    compare_programs(&source, &output, &oracle, None)?;
                } else if target == foreign_object::ARM_LINUX && arm.is_some() {
                    compare_programs(&source, &output, &oracle, arm)?;
                }
                Ok(())
            };
            match compare() {
                Ok(()) => {
                    *count += 1;
                    linked += usize::from(target == TRIPLE);
                    cross_linked +=
                        usize::from(target == foreign_object::ARM_LINUX && arm.is_some());
                }
                Err(error) => failures.push(format!("{fixture} on {target}: {error}")),
            }
        }
        if failures.len() == before {
            complete += 1;
        }
    }
    let checked: usize = passed.iter().sum();
    let expected = total * targets.len();
    eprintln!("SH7 native CLI: {complete}/{total} on all targets, {checked}/{expected} objects");
    eprintln!("  linked and matched {linked}/{total} on {TRIPLE}");
    for (target, count) in targets.into_iter().zip(passed) {
        eprintln!("  {target}: {count}/{total}");
    }
    assert_eq!(checked, expected, "{}", failures.join("\n"));
    assert_eq!(linked, total);
    if arm.is_some() {
        eprintln!(
            "  linked and matched {cross_linked}/{total} on {}",
            foreign_object::ARM_LINUX
        );
        assert_eq!(cross_linked, total);
    }
    checked + check_realtime(compiler, reference, scratch.path(), arm)
}
