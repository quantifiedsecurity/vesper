//! Compare package JIT results and errors across optimizers and entry types.
use super::{Backend, OPTIMIZER_FLAGS, fixtures, run};
use std::{path::Path, process::Command};

/// These package entries are supported by the in-process JIT. A refusal,
/// including one shared by both executables, must fail the switch gate.
pub(super) fn check(exe: &Path, compiler: &Path) {
    const PACKAGES: &str = "../../tests/fixtures/packages";
    let packages = std::fs::canonicalize(fixtures().join("../..").join(PACKAGES)).unwrap();
    let scalars = packages.join("jit_scalars");
    let workspace = packages.join("workspace/app");
    let models = packages.join("accept/models_across_modules");
    let traits = packages.join("accept/traits_across_modules");
    let boxed = packages.join("accept/trait_model_namespaces");
    let unhandled = packages.join("accept/telemetrable_across_modules");
    let recursive = fixtures().join("fib");
    let handled = fixtures().join("option_required_effect");
    let wide = fixtures().join("mul_wide");
    let tuples = fixtures().join("check_table");
    let aggregate = fixtures().join("entry_table");
    let wide_constants = fixtures().join("wide_surface");
    let float_views = fixtures().join("float_views");
    let aggregate_views = fixtures().join("replace_aggregate");
    let narrow = fixtures().join("aggregate_text");
    let unit = fixtures().join("unit");
    let mut cases = vec![
        (&scalars, "main", "-38\n"),
        (&scalars, "maximum", "18446744073709551615\n"),
        (&scalars, "signed_size", "-9\n"),
        (&scalars, "unsigned_size", "17\n"),
        (&scalars, "decision", "true\n"),
        (&scalars, "opposite", "false\n"),
        (&workspace, "main", "780\n"),
        (&recursive, "main", "55\n"),
        (&models, "main", "53\n"),
        (&traits, "main", "16591\n"),
        (&handled, "main", "42\n"),
        (&wide, "main", "11853207512433551517\n"),
        (&tuples, "main", "6\n"),
        (&aggregate, "main", "42\n"),
        (&wide_constants, "main", "42\n"),
    ];
    // The Cranelift-backed Stage 2 native JIT refuses these definitions.
    // The SH7 JIT must preserve mutable element aliases, dispatch boxed
    // trait methods and display narrow and Unit results as the reference does.
    if Backend::from_environment().unwrap() == Backend::Sh7 {
        cases.extend([
            (&float_views, "main", "42\n"),
            (&aggregate_views, "main", "42\n"),
            (&boxed, "main", "42\n"),
            (&narrow, "main", "42\n"),
            (&unit, "main", "()\n"),
        ]);
    }
    for flags in OPTIMIZER_FLAGS {
        for &(package, entry, expected) in &cases {
            for binary in [compiler, exe] {
                let answer = run(Command::new(binary)
                    .arg("jit")
                    .arg(package)
                    .args(["--entry", entry])
                    .args(*flags))
                .unwrap();
                assert_eq!(
                    (
                        answer.status.code(),
                        answer.stdout.as_slice(),
                        answer.stderr.as_slice()
                    ),
                    (Some(0), expected.as_bytes(), &[][..]),
                    "{binary:?} jit {package:?} --entry {entry} {flags:?}"
                );
            }
        }
    }
    // --fuel limits `run`. Package `jit` must still finish an entry that
    // takes more than one evaluator step.
    for binary in [compiler, exe] {
        let answer = run(Command::new(binary)
            .arg("jit")
            .arg(&recursive)
            .args(["--fuel", "1"]))
        .unwrap();
        assert!(answer.status.success(), "{binary:?}: {answer:?}");
        assert_eq!(answer.stdout, b"55\n", "{binary:?}");
        assert!(answer.stderr.is_empty(), "{binary:?}: {answer:?}");
    }
    for (package, entry) in [
        (&scalars, "mix"),
        (&scalars, "absent"),
        (&unhandled, "main"),
    ] {
        let invoke = |binary: &Path| {
            run(Command::new(binary)
                .arg("jit")
                .arg(package)
                .args(["--entry", entry]))
            .unwrap()
        };
        let reference = invoke(compiler);
        let candidate = invoke(exe);
        assert_eq!(reference.status.code(), Some(1), "{entry}: {reference:?}");
        assert_eq!(
            (candidate.status.code(), candidate.stdout, candidate.stderr),
            (reference.status.code(), reference.stdout, reference.stderr),
            "package JIT diagnostic for {package:?} --entry {entry}"
        );
    }
}
