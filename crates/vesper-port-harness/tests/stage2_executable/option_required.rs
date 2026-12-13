//! `!?` constructs a Result from the Option payload. Inlining can hide a
//! mistaken load through that scalar payload, so link and run every mode.
use super::{
    Backend, EMIT_OBJECT, OPTIMIZER_FLAGS, OUTPUT_FLAG, TRIPLE, checked, compare_emitted_main,
    compilers, fixtures, run,
};
use std::{path::Path, process::Command};

const PACKAGE: &str = "option_required_surface";

pub(super) fn compare_objects(candidate: &Path, reference: &Path) -> usize {
    let scratch = tempfile::tempdir().unwrap();
    let package = fixtures().join(PACKAGE);
    let mut compared = 0;
    for (index, flags) in OPTIMIZER_FLAGS.iter().enumerate() {
        let emit = |compiler: &Path, name: &str| {
            let object = scratch.path().join(format!("{name}-{index}.o"));
            checked(
                Command::new(compiler)
                    .args(["emit", "--emit", EMIT_OBJECT, "--target", TRIPLE])
                    .args(*flags)
                    .arg(&package)
                    .arg(OUTPUT_FLAG)
                    .arg(&object),
            )
            .unwrap();
            object
        };
        let rust = emit(reference, "rust");
        let sh7 = emit(candidate, "sh7");
        compare_emitted_main(&sh7, &rust)
            .unwrap_or_else(|error| panic!("{PACKAGE} {flags:?}: {error}"));
        compared += 1;
    }
    assert!(compared > 0);
    build_unoptimized(candidate, reference);
    compared + 1
}

#[test]
fn sh7_unoptimized_option_payload() {
    if Backend::from_environment().unwrap() != Backend::Sh7 {
        return;
    }
    let (candidate, reference) = compilers::qualified_compilers();
    build_unoptimized(candidate, reference);
}

fn build_unoptimized(candidate: &Path, reference: &Path) {
    let scratch = tempfile::tempdir().unwrap();
    let package = fixtures().join(PACKAGE);
    // The Some branch contributes 20 without evaluating the fallback. The
    // None branch contributes 22 and must increment the counter exactly once.
    const EXPECTED: i32 = 42;
    for (compiler, name) in [(reference, "rust"), (candidate, "sh7")] {
        let exe = scratch.path().join(name);
        checked(
            Command::new(compiler)
                .args(["build", "--no-opt", "--target", TRIPLE])
                .arg(&package)
                .arg(OUTPUT_FLAG)
                .arg(&exe),
        )
        .unwrap();
        let answer = run(&mut Command::new(exe)).unwrap();
        assert_eq!(answer.status.code(), Some(EXPECTED), "{name}: {answer:?}");
        assert!(answer.stdout.is_empty() && answer.stderr.is_empty());
    }
}
