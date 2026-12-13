//! The native handler ABI (`vesper::native_handlers`, #586) against the
//! evaluator: resuming handlers, nested handlers and forwarding, aborts
//! through handlers, stateful handlers, and closures passed and returned at
//! run time. Each fixture under `tests/fixtures/native_handlers/` must give
//! the evaluator's value.
#![cfg(any(
    all(
        target_os = "linux",
        any(target_arch = "x86_64", target_arch = "aarch64")
    ),
    all(target_os = "macos", target_arch = "aarch64"),
    all(windows, target_arch = "x86_64")
))]
use std::path::{Path, PathBuf};
use vesper::native_handlers::{self, HandlerAbiError};
use vesper::{check, parser, runtime::Runtime};

const EVALUATOR_FUEL: u64 = 200_000_000;
const TEST_STACK_BYTES: usize = 64 << 20;
const FIXTURE_COUNT: usize = 22;

fn fixtures() -> Vec<PathBuf> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/native_handlers");
    let mut out: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "ves"))
        .collect();
    out.sort();
    out
}

fn world(source: &str) -> check::World {
    let p = parser::parse(source);
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    let c = check::check(&p.module);
    assert!(c.diagnostics.is_empty(), "{:?}", c.diagnostics);
    c.world
}

fn evaluate(world: &check::World) -> String {
    let mut runtime = Runtime::new(world);
    runtime.fuel = EVALUATOR_FUEL;
    runtime.run("main", vec![]).unwrap().to_string()
}

/// Run on a thread with a roomy stack: the evaluator and Cranelift recurse.
fn big_stack<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new()
        .stack_size(TEST_STACK_BYTES)
        .spawn(f)
        .unwrap()
        .join()
        .unwrap()
}

#[test]
fn fixtures_agree_with_the_evaluator() {
    big_stack(|| {
        let paths = fixtures();
        assert!(paths.len() >= FIXTURE_COUNT, "fixtures missing");
        for path in paths {
            eprintln!("fixture {}", path.display());
            let source = std::fs::read_to_string(&path).unwrap();
            let w = world(&source);
            let expected = evaluate(&w);
            let run = native_handlers::jit(&w, "main")
                .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            assert_eq!(
                run.value.to_string(),
                expected,
                "{}: the handler ABI differs from the evaluator",
                path.display()
            );
            assert_eq!(
                vesper::native::jit(&w, "main").unwrap().to_string(),
                expected
            );
            assert!(
                run.fibers > 0,
                "{}: no handler ran on a fiber",
                path.display()
            );
        }
    });
}

#[test]
fn linked_program_reuses_only_the_code() {
    let w = world(include_str!(
        "fixtures/native_handlers/stateful_counter.ves"
    ));
    let code = native_handlers::compile(&w, "main", true).unwrap();
    let expected = evaluate(&w);
    for _ in 0..3 {
        let run = code.run().unwrap();
        assert_eq!(run.value.to_string(), expected);
        assert!(run.fibers > 0);
    }
}

#[test]
#[ignore = "manual timing for docs/parallel-results/native-handler-abi.md"]
fn measure_linked_handler_programs() {
    use std::time::Instant;
    const SAMPLES: usize = 9;
    const SMALL_BATCH: u32 = 100;
    const DEEP_BATCH: u32 = 10;
    big_stack(|| {
        for (name, source, batch) in [
            (
                "shared_function",
                include_str!("fixtures/native_handlers/shared_function.ves"),
                SMALL_BATCH,
            ),
            (
                "generic_record",
                include_str!("fixtures/native_handlers/generic_record.ves"),
                SMALL_BATCH,
            ),
            (
                "deep_recursion",
                include_str!("fixtures/native_handlers/deep_recursion.ves"),
                DEEP_BATCH,
            ),
        ] {
            let w = world(source);
            let start = Instant::now();
            let program = native_handlers::compile(&w, "main", true).unwrap();
            let cold = start.elapsed();
            assert_eq!(program.run().unwrap().value.to_string(), evaluate(&w));
            let mut samples = Vec::new();
            for _ in 0..SAMPLES {
                let start = Instant::now();
                for _ in 0..batch {
                    std::hint::black_box(program.run().unwrap());
                }
                samples.push(start.elapsed() / batch);
            }
            samples.sort();
            let median = samples[SAMPLES / 2];
            eprintln!("{name} compile={cold:?} median_run={median:?}");
        }
    });
}

#[test]
fn effectful_functions_are_compiled_once() {
    big_stack(|| {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/native_handlers/shared_function.ves");
        let w = world(&std::fs::read_to_string(path).unwrap());
        let size = native_handlers::code_size(&w, "main").unwrap();
        let names: Vec<&String> = size.functions.keys().collect();
        assert_eq!(
            names.iter().filter(|n| n.as_str() == "twice").count(),
            1,
            "{names:?}"
        );
        // `under` installs the handler; `twice` is reached through it twice
        // at run time but compiled once.
        assert!(size.functions.contains_key("under"));
        assert!(size.total() > 0);
    });
}

#[test]
fn generic_effects_share_code_and_preserve_aggregate_results() {
    let w = world(include_str!("fixtures/native_handlers/generic_record.ves"));
    let size = native_handlers::code_size(&w, "main").unwrap();
    assert_eq!(
        size.functions
            .keys()
            .filter(|name| name.starts_with("exchange"))
            .count(),
        1
    );
    assert_eq!(
        native_handlers::jit(&w, "main").unwrap().value.to_string(),
        "(42, true)"
    );
}

fn nested_product() -> check::World {
    let source = include_str!("fixtures/native_handlers/generic_record.ves")
        .replace("main()", "product()")
        .replace("(i64, bool)", "(i64, Pair[bool])")
        .replace("q.left)", "q)");
    world(&source)
}

#[test]
fn product_objects_import_the_handler_runtime() {
    use object::{Object, ObjectSymbol};
    let w = nested_product();
    for target in ["x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu"] {
        let (bytes, _) = vesper::native::object_for_target(&w, "product", Some(target)).unwrap();
        let file = object::File::parse(&*bytes).unwrap();
        assert!(file.symbols().any(|symbol| symbol.is_undefined()
            && symbol.name().ok() == Some(native_handlers::runtime::RUN)));
    }
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "requires cargo build -p vesper-fiber-abi in the test profile and a C linker"]
fn linked_handler_executables_match_the_evaluator() {
    use object::{Object, ObjectSymbol};
    use std::{fs, process::Command};
    let archive = native_handlers::runtime_archive().unwrap_or_else(|| {
        Path::new(env!("CARGO_BIN_EXE_vesper")).with_file_name(native_handlers::RUNTIME_ARCHIVE)
    });
    assert!(archive.is_file(), "missing runtime {}", archive.display());
    let dir = std::env::temp_dir().join(format!("vesper-handler-product-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let w = nested_product();
    let object = dir.join("product.o");
    let exe = dir.join("caller");
    fs::write(
        &object,
        vesper::native::object_for_target(&w, "product", None)
            .unwrap()
            .0,
    )
    .unwrap();
    let link = Command::new("cc")
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/native_handlers/caller.c"))
        .arg(&object)
        .arg(&archive)
        .args(["-ldl", "-lpthread", "-lm", "-o"])
        .arg(&exe)
        .output()
        .unwrap();
    assert!(
        link.status.success(),
        "{}",
        String::from_utf8_lossy(&link.stderr)
    );
    assert!(Command::new(&exe).status().unwrap().success());
    big_stack({
        let exe = dir.join("scalar");
        move || {
            for path in fixtures() {
                // The aggregate entry uses the C output pointer checked above.
                if path.ends_with("generic_record.ves") {
                    continue;
                }
                let w = world(&fs::read_to_string(&path).unwrap());
                let expected = evaluate(&w).parse::<i64>().unwrap();
                let build = Command::new(env!("CARGO_BIN_EXE_vesper"))
                    .env("VESPER_HANDLER_RUNTIME", &archive)
                    .arg("build")
                    .arg(&path)
                    .arg("-o")
                    .arg(&exe)
                    .output()
                    .unwrap();
                assert!(
                    build.status.success(),
                    "{}: {}",
                    path.display(),
                    String::from_utf8_lossy(&build.stderr)
                );
                let bytes = fs::read(&exe).unwrap();
                let binary = object::File::parse(&*bytes).unwrap();
                assert!(binary.symbols().any(|s| s.is_definition() && s.name() == Ok(native_handlers::runtime::RUN)),
                    "{} bypassed the handler ABI", path.display());
                let status = Command::new(&exe).status().unwrap();
                // Linux exposes only the low byte of main's result.
                assert_eq!(
                    status.code(),
                    Some(i32::from(expected as u8)),
                    "{}",
                    path.display()
                );
            }
        }
    });
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn enum_payloads_and_return_values_survive_resumption() {
    let source = include_str!("fixtures/native_handlers/option_resume.ves")
        .replace("fn main()", "fn compute()");
    let w = world(&format!(
        "{source}\nfn main() -> Option[(i64, bool)] {{ Some((compute(), true)) }}"
    ));
    let run = native_handlers::jit(&w, "main").unwrap();
    assert_eq!(run.value.to_string(), evaluate(&w));
    assert!(run.fibers > 0);
    let (bytes, _) = native_handlers::object(
        &w,
        "main",
        Some("x86_64-unknown-linux-gnu"),
        true,
        Default::default(),
    )
    .unwrap();
    object::File::parse(&*bytes).unwrap();
}

#[test]
fn repository_examples_match_the_evaluator() {
    for source in [
        include_str!("../examples/fail.ves"),
        include_str!("../examples/checked_math.ves"),
        include_str!("../examples/closures.ves"),
        include_str!("../examples/counter.ves"),
        include_str!("../examples/fibonacci.ves"),
        include_str!("../examples/projections.ves"),
        include_str!("../examples/resumptions.ves"),
        include_str!("../examples/transaction.ves"),
    ] {
        let w = world(source);
        let run = native_handlers::jit(&w, "main").unwrap();
        assert_eq!(run.value.to_string(), evaluate(&w));
    }
}

#[test]
fn inactive_continuation_tokens_fail_closed() {
    use native_handlers::runtime::{Rt, vesper_handlers_resume, vesper_handlers_tail_resume};
    for resume in [vesper_handlers_resume, vesper_handlers_tail_resume] {
        let rt = Rt::new(std::rc::Rc::new(())).unwrap();
        let inactive_token = 1;
        // SAFETY: the runtime is live and checks the opaque token before use.
        assert_eq!(unsafe { resume(&*rt, inactive_token, 0, 0) }, 0);
        assert_eq!(rt.error().as_deref(), Some("expired continuation"));
    }
}

#[test]
fn continuation_values_and_lexical_evidence_use_runtime_calls() {
    for source in [
        "linear effect Ask { fn ask() -> i64; }
         fn resume[T](sink k: fn@linear(sink i64) -> T, sink n: i64) -> T { k(n) }
         fn main() -> i64 {
             handle Ask in { wrapping_add(Ask::ask(), 1) } with {
                 return x => x, ask(k) => wrapping_mul(resume(sink k, 20), 2),
             }
         }",
        "linear effect Ask { fn ask() -> i64; }
         fn get() -> i64 eff [outer: Ask] { outer.ask() }
         fn main() -> i64 {
             handle outer: Ask in {
                 handle inner: Ask in { wrapping_add(get(), inner.ask()) } with {
                     return x => x, ask(k) => k(2),
                 }
             } with { return x => x, ask(k) => k(40), }
         }",
    ] {
        let w = world(source);
        assert_eq!(evaluate(&w), "42");
        assert_eq!(
            native_handlers::jit(&w, "main").unwrap().value.to_string(),
            "42"
        );
    }
}

#[test]
fn widened_function_locals_receive_only_their_own_capabilities() {
    let source = include_str!("fixtures/native_handlers/widened_function_value.ves");
    for call in [
        "let f: fn(i64) -> i64 eff [Ask] = id; f(42)",
        "let mut f: fn(i64) -> i64 eff [Ask] = id; f = id; f(42)",
    ] {
        let w = world(&source.replace("apply(id, 42)", call));
        assert_eq!(evaluate(&w), "42");
        assert_eq!(
            native_handlers::jit(&w, "main").unwrap().value.to_string(),
            "42"
        );
    }
}

#[test]
fn projected_operation_writes_after_resume_reach_the_current_root() {
    let source = include_str!("fixtures/native_handlers/write_after_resume.ves")
        .replace("fn main()", "copy struct Counter { value: i64 } fn main()")
        .replace(
            "let mut x = 1;",
            "let mut p = Counter { value: 1 }; let saved = p;",
        )
        .replace("inout x)", "inout p.value)")
        .replace("wrapping_add(x, y)", "wrapping_add(p.value, y)")
        .replace(
            "wrapping_add(result, x)",
            "if saved.value == 1 { wrapping_add(result, p.value) } else { 0 }",
        );
    let w = world(&source);
    assert_eq!(evaluate(&w), "42");
    assert_eq!(
        native_handlers::jit(&w, "main").unwrap().value.to_string(),
        "42"
    );
}

#[test]
fn projected_writes_survive_resumption() {
    let projected = include_str!("fixtures/native_handlers/inout_record.ves")
        .replace(
            "inout state.{current.value}: State",
            "inout counter.{value}: Counter",
        )
        .replace(
            "state.current.value = wrapping_add(state.current.value,",
            "counter.value = wrapping_add(counter.value,",
        )
        .replace("change(inout state)", "change(inout state.current)");
    let w = world(&projected);
    assert_eq!(evaluate(&w), "42");
    assert_eq!(
        native_handlers::jit(&w, "main").unwrap().value.to_string(),
        "42"
    );
}

#[test]
fn unsupported_programs_are_rejected_with_typed_errors() {
    big_stack(|| {
        let cases = [
            ("fn main() -> (i64, f64) { (1, 1.5) }", "f64"),
            ("fn main() -> f64 { 1.5 }", "f64"),
        ];
        for (source, needle) in cases {
            let w = world(source);
            match native_handlers::jit(&w, "main") {
                Err(HandlerAbiError::Unsupported(m)) => {
                    assert!(m.contains(needle), "{source}: {m}")
                }
                other => panic!("{source}: expected Unsupported, got {other:?}"),
            }
        }
    });
}

/// Bytes of code in the specializing backend's object for `main`.
fn specializing_text(w: &check::World) -> Result<u64, String> {
    use object::{Object, ObjectSection, SectionKind};
    let (bytes, _) =
        vesper::native::object_with_observer(w, "main", None, true, Some(&mut |_| {}))?;
    let file = object::File::parse(&*bytes).map_err(|e| e.to_string())?;
    Ok(file
        .sections()
        .filter(|s| s.kind() == SectionKind::Text)
        .map(|s| s.size())
        .sum())
}

/// Code size on the corpus (`examples/*.ves` and the fixtures), handler ABI
/// against the specializing path. Prints the table the report quotes;
/// asserts only that every fixture compiles under the handler ABI and that
/// both sizes are positive where both paths compile.
#[test]
fn code_size_against_the_specializing_path() {
    big_stack(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut corpus: Vec<PathBuf> = std::fs::read_dir(root.join("examples"))
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.extension().is_some_and(|e| e == "ves"))
            .collect();
        corpus.sort();
        let fixtures = fixtures();
        corpus.extend(fixtures.iter().cloned());
        eprintln!("| program | handler ABI bytes | specializing bytes |");
        eprintln!("|---|---:|---:|");
        for path in corpus {
            let source = std::fs::read_to_string(&path).unwrap();
            let p = parser::parse(&source);
            let c = check::check(&p.module);
            if !p.diagnostics.is_empty() || !c.diagnostics.is_empty() {
                continue;
            }
            let w = c.world;
            if !w.functions.contains_key("main") {
                continue;
            }
            let handlers = native_handlers::code_size(&w, "main");
            let specializing = specializing_text(&w);
            let show = |r: Result<u64, String>| match r {
                Ok(n) => n.to_string(),
                Err(e) => format!("unsupported ({})", e.lines().next().unwrap_or("")),
            };
            let name = path.strip_prefix(root).unwrap().display().to_string();
            if fixtures.contains(&path) {
                assert!(handlers.is_ok(), "{name}: {:?}", handlers.as_ref().err());
            }
            let h = handlers
                .map(|s| s.total() as u64)
                .map_err(|e| e.to_string());
            if let (Ok(a), Ok(b)) = (&h, &specializing) {
                assert!(*a > 0 && *b > 0, "{name}");
            }
            eprintln!("| {name} | {} | {} |", show(h), show(specializing));
        }
    });
}
