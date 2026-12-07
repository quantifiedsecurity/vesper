//! Lean checks the literal Vesper source against the compiler's serialized PlaceIR.
//! Set VESPER_GENERATOR_CERT_SOURCE to validate another scalar generator
//! with the finite or periodic source grammar in GeneratorSource.lean.
use std::{
    fmt::Write as _,
    io::Write as _,
    process::{Command, Stdio},
};
use vesper::{
    ast::{GENERATOR_STATE_FIELD, Literal, PatternKind},
    check,
    ir::{self, Op, Terminator},
    parser,
};

#[path = "common/corpus_shard.rs"]
mod corpus_shard;

/// Bazel runs each of the five Lean checks below in a shard of its own
/// (`test/generator_state_certificate` has five shards): the checks are
/// numbered in file order and a shard keeps the ones whose number is its index
/// modulo the shard count. Each process still runs one Lean at a time
/// (`check_lean`), but the checks no longer queue behind each other, which took
/// the target past 2600 s. Without the Bazel variables one run does them all.
fn owned(number: usize) -> bool {
    let shard = corpus_shard::Shard::from_environment();
    number % shard.total == shard.index
}
const SOURCE: &str = r#"
gen fn ticks(start: i64) -> i64 {
    let mut current: i64 = start;
    while current < 23 {
        yield current;
        current = wrapping_add(current, 1);
    }
}
"#;
const ALTERNATE: &str = r#"
gen fn alternate(enabled: bool, low: i64, high: i64) -> i64 {
    while enabled {
        yield low;
        yield high;
    }
}
"#;
const TALLY: &str = r#"
gen fn tally(start: i64) -> i64 {
    let mut current = start;
    loop {
        yield current;
        current = wrapping_add(current, 1);
    }
}
"#;
const COUNTDOWN: &str = r#"
gen fn countdown(start: i64) -> i64 {
    let mut current = start;
    while 0 < current {
        yield current;
        current = wrapping_add(current, -1);
    }
}
"#;
fn lower(source: &str) -> ir::Program {
    let parsed = parser::parse(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let checked = check::check(&parsed.module);
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
    ir::lower(&checked)
}

fn harness() -> String {
    let mut lean = String::from("import Lean\n");
    for module in [
        include_str!("../lean/GeneratorStateSafety.lean"),
        include_str!("../lean/GeneratorPollTrace.lean"),
        include_str!("../lean/GeneratorSource.lean"),
        include_str!("../lean/GeneratorIntake.lean"),
    ] {
        for line in module.lines().filter(|line| !line.starts_with("import ")) {
            writeln!(lean, "{line}").unwrap();
        }
    }
    lean.push_str("\nnoncomputable section\nopen Vesper.Generator Vesper.Generator.Intake Vesper.Generator.PollTrace\nset_option maxRecDepth 100000\nset_option maxHeartbeats 0\nset_option cbv.maxSteps 20000000\n");
    lean
}

// Rust supplies only literal source and serde serialization. Lean identifies
// the constructor, captures, resume labels, block edges and operators itself.
fn artifact(lean: &mut String, name: &str, source: &str, program: &ir::Program, verify: bool) {
    let raw = serde_json::to_string(&serde_json::to_string(program).unwrap()).unwrap();
    let source = serde_json::to_string(source).unwrap();
    writeln!(lean, "private noncomputable def {name} : Source.Parsed × Int × Graph := generatorInput% {source} {raw}").unwrap();
    // `cbv` lexes a source of a hundred characters for close to an hour, while
    // the kernel checks the token list in seconds (#6358). The proofs check the
    // tokens with `decide` and evaluate only the parser and decoder with `cbv`.
    if verify {
        writeln!(lean, "private def {name}Source := {source}\nprivate noncomputable def {name}Raw : J := placeIRJSON% {raw}\nprivate theorem {name}_lexed : (Source.tokenize {name}Source).toOption = some (sourceTokens% {source}) := by decide\nprivate theorem {name}_parsed : Source.parse {name}Source = .ok {name}.1 := by\n  rw [Source.parse_of_tokens {name}_lexed]; cbv\nprivate theorem {name}_checked : decodeProgram {name}Source {name}Raw = .ok {name} := by\n  rw [decodeProgram, {name}_parsed]; cbv").unwrap();
    }
}

fn changed(
    program: &ir::Program,
    name: &str,
    edit: impl FnOnce(&mut ir::FunctionIr),
) -> ir::Program {
    let mut copy = program.clone();
    edit(
        copy.functions
            .get_mut(&format!("_generator_frame_{name}::next"))
            .unwrap(),
    );
    copy
}

#[test]
fn lean_validates_cyclic_generator_frame_phase_from_place_ir() {
    if !owned(0) {
        return;
    }
    let p = lower(SOURCE);
    let mut lean = harness();
    for line in include_str!("../lean/GeneratorSourceExamples.lean")
        .lines()
        .filter(|line| !line.starts_with("import "))
    {
        writeln!(lean, "{line}").unwrap();
    }
    artifact(&mut lean, "original", SOURCE, &p, true);
    let unfused = changed(&p, "ticks", |f| {
        let before = f.blocks[0].instructions.len();
        f.blocks[0].instructions.retain(
            |i| !matches!(&i.op, Op::Write { place, .. } if place.ends_with(GENERATOR_STATE_FIELD)),
        );
        assert_eq!(before - f.blocks[0].instructions.len(), 1);
    });
    artifact(&mut lean, "unfused", SOURCE, &unfused, false);
    let unlabeled = changed(&p, "ticks", |f| {
        let mut count = 0;
        for block in &mut f.blocks {
            if let Some(label) = block.instructions.iter().find_map(|i| match &i.op {
                Op::Write { place, value, .. } if place.ends_with(GENERATOR_STATE_FIELD) => {
                    Some(*value)
                }
                _ => None,
            }) {
                let i = block
                    .instructions
                    .iter_mut()
                    .find(|i| i.dest == label)
                    .unwrap();
                if matches!(i.op, Op::Constant(Literal::Int(n)) if n >= 0) {
                    i.op = Op::Constant(Literal::Int(i64::MAX as i128));
                    count += 1;
                }
            }
        }
        assert!(count > 0);
    });
    artifact(&mut lean, "unlabeled", SOURCE, &unlabeled, false);
    let bad_idle = changed(&p, "ticks", |f| {
        let Terminator::Jump { block, .. } = f.blocks[0].terminator else {
            panic!("no dispatch")
        };
        let Terminator::Match { arms, .. } = &mut f.blocks[block].terminator else {
            panic!("no arms")
        };
        let target = arms[0].1;
        let (fallback, idle) = arms.last_mut().unwrap();
        assert!(matches!(fallback.kind, PatternKind::Wild));
        *idle = target;
    });
    artifact(&mut lean, "badIdle", SOURCE, &bad_idle, false);
    let unsupported = changed(&p, "ticks", |f| {
        f.blocks[0].instructions[0].op = Op::Call {
            callee: "effectful_helper".into(),
            args: Vec::new(),
            types: Vec::new(),
            capability: None,
        };
    });
    let raw = serde_json::to_string(&serde_json::to_string(&unsupported).unwrap()).unwrap();
    writeln!(lean, "private def unsupportedRaw : J := placeIRJSON% {raw}\nexample : (decodeProgram originalSource unsupportedRaw).isOk = false := by\n  rw [decodeProgram, original_parsed]; cbv").unwrap();
    let overwritten = changed(&p, "ticks", |f| {
        let receiver = f.params[0].name.clone();
        let write = f.blocks[0]
            .instructions
            .iter_mut()
            .find_map(|i| match &mut i.op {
                Op::Write { place, .. } => Some(place),
                _ => None,
            })
            .expect("missing receiver field write");
        *write = receiver;
    });
    let owned_local = changed(&p, "ticks", |f| {
        f.locals
            .insert("ticket".into(), vesper::ast::Type::named("Ticket"));
    });
    for invalid in [overwritten, owned_local] {
        let raw = serde_json::to_string(&serde_json::to_string(&invalid).unwrap()).unwrap();
        writeln!(lean, "#guard (decode originalSource {raw}).isOk == false").unwrap();
    }
    lean.push_str(
        r#"
private def phaseOK (g : Graph) := (phaseCfg g).any PollCfg.accepts
example : phaseOK original.2.2 = true := by decide
example : phaseOK unfused.2.2 = false := by decide
example : phaseOK unlabeled.2.2 = false := by decide
example : phaseOK badIdle.2.2 = false := by decide
"#,
    );
    check_lean(&lean);
}

#[test]
fn lean_proves_compiled_cyclic_poll_traces_for_arbitrary_captures() {
    if !owned(1) {
        return;
    }
    let p = lower(ALTERNATE);
    let mut lean = harness();
    artifact(&mut lean, "original", ALTERNATE, &p, true);
    let restart = changed(&p, "alternate", |f| {
        let mut count = 0;
        for b in &mut f.blocks {
            if let Some(label) = b.instructions.iter().find_map(|i| match &i.op {
                Op::Write { place, value, .. } if place.ends_with(GENERATOR_STATE_FIELD) => {
                    Some(*value)
                }
                _ => None,
            }) {
                let i = b.instructions.iter_mut().find(|i| i.dest == label).unwrap();
                if matches!(i.op, Op::Constant(Literal::Int(n)) if n >= 0) {
                    // Use the actual entry installed by the constructor.
                    let constructor = &p.functions["alternate"].blocks[0];
                    let got = constructor
                        .instructions
                        .iter()
                        .find_map(|i| match &i.op {
                            Op::Data(_, fields) => fields
                                .iter()
                                .find(|(k, _)| k == GENERATOR_STATE_FIELD)
                                .map(|pair| pair.1),
                            _ => None,
                        })
                        .unwrap();
                    i.op = constructor
                        .instructions
                        .iter()
                        .find(|i| i.dest == got)
                        .unwrap()
                        .op
                        .clone();
                    count += 1;
                }
            }
        }
        assert_eq!(count, 2);
    });
    artifact(&mut lean, "restarted", ALTERNATE, &restart, false);
    let swapped = changed(&p, "alternate", |f| {
        for i in f.blocks.iter_mut().flat_map(|b| &mut b.instructions) {
            if let Op::Read { root, path, .. } = &mut i.op
                && root == &f.params[0].name
                && let [field] = path.as_mut_slice()
            {
                match field.as_str() {
                    "low" => *field = "high".into(),
                    "high" => *field = "low".into(),
                    _ => {}
                }
            }
        }
    });
    artifact(&mut lean, "swapped", ALTERNATE, &swapped, false);
    lean.push_str(
        r#"
private def emitted := original.2.2
private def wrongResume := restarted.2.2
private def swappedPayloads := swapped.2.2
private def initialLabel := original.2.1
private def fusedLabel : Int := -1
example : (phaseCfg wrongResume).any PollCfg.accepts = true := by decide
example : validForm original.1.kind emitted initialLabel fusedLabel = true := by decide
"#,
    );
    lean.push_str(RAW_TRACE_THEOREM);
    lean.push_str(include_str!(
        "fixtures/lean_extract/cyclic_generator_trace.lean"
    ));
    check_lean(&lean);
}

#[test]
fn lean_proves_compiled_cyclic_trace_with_a_mutable_scalar() {
    if !owned(2) {
        return;
    }
    let p = lower(TALLY);
    let mut lean = harness();
    artifact(&mut lean, "original", TALLY, &p, true);
    let wrong = changed(&p, "tally", |f| {
        let mut count = 0;
        for b in &mut f.blocks {
            if let Some(rhs) = b.instructions.iter().find_map(|i| match &i.op {
                Op::Binary(op, _, rhs) if op == "wrapping_add" => Some(*rhs),
                _ => None,
            }) {
                let i = b.instructions.iter_mut().find(|i| i.dest == rhs).unwrap();
                assert!(matches!(i.op, Op::Constant(Literal::Int(1))));
                i.op = Op::Constant(Literal::Int(2));
                count += 1;
            }
        }
        assert_eq!(count, 1);
    });
    artifact(&mut lean, "mutated", TALLY, &wrong, false);
    lean.push_str(
        r#"
private def emittedTally := original.2.2
private def wrongStride := mutated.2.2
private def tallyEntry := original.2.1
example : (match original.1.kind with | .tally 1 => true | _ => false) = true := rfl
"#,
    );
    lean.push_str(include_str!(
        "fixtures/lean_extract/cyclic_generator_scalar_trace.lean"
    ));
    check_lean(&lean);
}

#[test]
fn lean_proves_compiled_countdown_terminates_and_fuses() {
    if !owned(3) {
        return;
    }
    let p = lower(COUNTDOWN);
    let mut lean = harness();
    artifact(&mut lean, "original", COUNTDOWN, &p, true);
    let changed = changed(&p, "countdown", |f| {
        let mut count = 0;
        for i in f.blocks.iter_mut().flat_map(|b| &mut b.instructions) {
            if let Op::Binary(op, left, right) = &mut i.op
                && op == "<"
            {
                std::mem::swap(left, right);
                count += 1;
            }
        }
        assert_eq!(count, 1);
    });
    artifact(&mut lean, "reversed", COUNTDOWN, &changed, false);
    lean.push_str(r#"
private def emittedCountdown := original.2.2
private def reversedGuard := reversed.2.2
private def countdownEntry := original.2.1
private def fusedLabel : Int := -1
private def countdownResume : Int :=
  ((pollFrame emittedCountdown false 1 0 ⟨countdownEntry, none⟩).map (fun p => p.2.resume)).getD fusedLabel
private def sourceThreshold : Int64 := match original.1.kind with | .counted bound _ => Int64.ofInt bound | _ => 1
private def sourceStride : Int64 := match original.1.kind with | .counted _ stride => Int64.ofInt stride | _ => 0
example : (match original.1.kind with | .counted _ _ => true | _ => false) = true := rfl
"#);
    lean.push_str(include_str!(
        "fixtures/lean_extract/finite_generator_trace.lean"
    ));
    check_lean(&lean);
}

const RAW_TRACE_THEOREM: &str = r#"
example (enabled : Bool) (low high : Int64) (n : Nat) :
    observeProgram originalSource originalRaw enabled low high n =
      observeSource originalSource enabled low high n :=
  checkedInputTrace _ _ _ _ (-1) _ original_parsed original_checked (by decide) enabled low high n
"#;

fn source_certificate(source: &str, changed: Option<&str>) {
    let program = lower(source);
    let mut lean = harness();
    artifact(&mut lean, "original", source, &program, true);
    lean.push_str(RAW_TRACE_THEOREM);
    if let Some(wrong) = changed {
        artifact(&mut lean, "wrongSource", wrong, &program, false);
        lean.push_str("example : validForm wrongSource.1.kind original.2.2 original.2.1 (-1) = false := by decide\n");
    }
    check_lean(&lean);
}

#[test]
fn lean_validates_surface_yields_against_lowered_control_flow() {
    if !owned(4) {
        return;
    }
    const BRANCHED: &str = r#"
        gen fn sequence(enabled: bool, low: i64, high: i64) -> i64 {
            yield low;
            if enabled {
                yield wrapping_add(low, high);
                yield 17;
            } else {
                yield high;
            }
            yield wrapping_add(high, 1);
        }
    "#;
    let changed = BRANCHED.replacen("yield low;", "yield high;", 1);
    source_certificate(BRANCHED, Some(&changed));
    if let Some(path) = std::env::var_os("VESPER_GENERATOR_CERT_SOURCE") {
        source_certificate(
            &std::fs::read_to_string(path).expect("cannot read generator source"),
            None,
        );
    }
}
fn check_lean(source: &str) {
    static LEAN: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _serial = LEAN.lock().unwrap_or_else(|e| e.into_inner());
    let lean = std::env::var("VESPER_LEAN").unwrap_or_else(|_| "lean".into());
    let mut compiler = match Command::new(&lean)
        .arg("--stdin")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(compiler) => compiler,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            assert!(
                std::env::var_os("VESPER_LEAN").is_none()
                    && std::env::var_os("VESPER_GENERATOR_CERT_SOURCE").is_none(),
                "configured Lean is missing"
            );
            eprintln!("Lean validation skipped: install the pinned toolchain or set VESPER_LEAN");
            return;
        }
        Err(error) => panic!("cannot start Lean: {error}"),
    };
    compiler
        .stdin
        .take()
        .unwrap()
        .write_all(source.as_bytes())
        .unwrap();
    let result = compiler.wait_with_output().unwrap();
    assert!(
        result.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
}
