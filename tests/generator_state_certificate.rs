//! Check frame phase, resume dispatch, and cyclic poll traces from checked PlaceIR.
//!
//! The trusted Rust projection checks the captured selector and the
//! operations used by this pure scalar fixture. Lean checks all branch and
//! back edges of the resulting graph independently of any one execution's path.
use std::{
    collections::{BTreeMap, VecDeque},
    fmt::Write as _,
    io::Write as _,
    process::{Command, Stdio},
};
use vesper::{
    ast::{GENERATOR_STATE_FIELD, Literal, Pass, Pattern, PatternKind, Type},
    check,
    ir::{self, Block, FunctionIr, Instruction, Op, Terminator, ValueId},
    parser,
};

const SOURCE: &str = r#"
gen fn ticks(start: i64) -> i64 {
    let mut current: i64 = start;
    while current < 23 {
        yield current;
        current = wrapping_add(current, 1);
    }
}
"#;
const FUSED_PC: i128 = -1;
const OPTION_SOME: &str = "Option::Some";
const OPTION_NONE: &str = "Option::None";
const ALTERNATE: &str = r#"
gen fn alternate(enabled: bool, low: i64, high: i64) -> i64 {
    while enabled {
        yield low;
        yield high;
    }
}
"#;
const ALTERNATE_FRAME: &str = "_generator_frame_alternate";
const FLAG_CAPTURE: &str = "enabled";
const LOW_CAPTURE: &str = "low";
const HIGH_CAPTURE: &str = "high";

#[derive(PartialEq, Eq)]
enum Exit {
    Branch(Vec<usize>),
    Dispatch {
        arms: Vec<(u64, usize)>,
        idle: usize,
    },
    Yielded,
    Finished,
}

fn defines(block: &Block, value: ValueId) -> &Op {
    &block
        .instructions
        .iter()
        .find(|inst| inst.dest == value)
        .unwrap_or_else(|| panic!("expected a block-local definition for {value}"))
        .op
}

fn observed_return(block: &Block, value: ValueId) -> Exit {
    match defines(block, value) {
        Op::Data(name, fields) if name == OPTION_SOME && fields.len() == 1 => Exit::Yielded,
        Op::Data(name, fields) if name == OPTION_NONE && fields.is_empty() => Exit::Finished,
        op => panic!("unsupported return constructor: {op:?}"),
    }
}

fn dispatch_exit(arms: &[(Pattern, usize)]) -> Exit {
    let Some(((idle_pattern, idle), explicit)) = arms.split_last() else {
        panic!("resume dispatch requires a fallback arm");
    };
    assert_eq!(idle_pattern.kind, PatternKind::Wild);
    let arms = explicit
        .iter()
        .map(|(pattern, target)| match pattern.kind {
            PatternKind::Literal(Literal::Int(label)) => (u64::try_from(label).unwrap(), *target),
            _ => panic!("resume dispatch requires nonnegative labels: {pattern:?}"),
        })
        .collect();
    Exit::Dispatch { arms, idle: *idle }
}

fn exit(function: &FunctionIr, index: usize, dispatcher: usize) -> Exit {
    let block = &function.blocks[index];
    match &block.terminator {
        Terminator::Return(value) => observed_return(block, *value),
        Terminator::Jump {
            block: target,
            args,
        } => {
            let successor = &function.blocks[*target];
            // The lowering routes all results through an empty block that
            // forwards its sole parameter as the return value. Collapse only
            // that edge, preserving the actual argument supplied by this arm.
            if let Terminator::Return(parameter) = successor.terminator
                && successor.instructions.is_empty()
                && successor.params == [parameter]
                && let [value] = args.as_slice()
            {
                return observed_return(block, *value);
            }
            Exit::Branch(vec![*target])
        }
        Terminator::Branch { yes, no, .. } => Exit::Branch(vec![*yes, *no]),
        Terminator::Match { arms, .. } if index == dispatcher => dispatch_exit(arms),
        Terminator::Match { arms, .. } => {
            Exit::Branch(arms.iter().map(|(_, target)| *target).collect())
        }
        Terminator::Unreachable => panic!("unexpected reachable unreachable terminator"),
    }
}

fn action(receiver: &str, resume_place: &str, block: &Block, inst: &Instruction) -> String {
    assert!(!inst.fallible, "unsupported fallible instruction: {inst:?}");
    let name = match &inst.op {
        Op::Read { root, path, .. } if root == receiver => match path.as_slice() {
            [field] if field == GENERATOR_STATE_FIELD => ".readResume",
            [_] => ".work",
            _ => panic!("unsupported frame read: {inst:?}"),
        },
        Op::Write { place, op, value } if place == resume_place => {
            assert_eq!(op, "=");
            match defines(block, *value) {
                Op::Constant(Literal::Int(FUSED_PC)) => ".fuse",
                Op::Constant(Literal::Int(pc)) if *pc >= 0 => return format!(".publish {pc}"),
                op => panic!("unsupported resume-state value: {op:?}"),
            }
        }
        Op::Write { place, .. } if place.starts_with(resume_place) || place == receiver => {
            panic!("unrecognized write to the receiver's resume state: {inst:?}")
        }
        Op::Unary(..) | Op::Binary(..) | Op::Write { .. } => ".work",
        Op::Constant(_)
        | Op::Unit
        | Op::Loop
        | Op::Read { .. }
        | Op::Bind { .. }
        | Op::Data(..)
        | Op::Tuple(_) => ".administrative",
        op => panic!("unsupported instruction in projection: {op:?}"),
    };
    name.into()
}

fn dispatcher(function: &FunctionIr, receiver: &str, resume_place: &str) -> usize {
    let entry = &function.blocks[0];
    let [capture, bind, rest @ ..] = entry.instructions.as_slice() else {
        panic!("entry must capture and bind the incoming continuation");
    };
    assert!(
        matches!(&capture.op, Op::Read { root, path, projections, .. }
        if root == receiver && path == &[GENERATOR_STATE_FIELD] && projections.is_empty())
    );
    let Op::Bind { pattern, value } = &bind.op else {
        panic!("entry must bind the captured continuation");
    };
    let PatternKind::Bind(selector) = &pattern.kind else {
        panic!("entry must bind the continuation to one local");
    };
    assert_eq!(*value, capture.dest);
    assert!(rest.iter().all(|inst| match &inst.op {
        Op::Constant(_) => true,
        Op::Write { place, .. } => place == resume_place,
        _ => false,
    }));
    let Terminator::Jump { block, args } = &entry.terminator else {
        panic!("entry must jump directly to the dispatcher");
    };
    assert!(args.is_empty());
    let dispatch = &function.blocks[*block];
    let [header, read] = dispatch.instructions.as_slice() else {
        panic!("dispatcher must read the selector at the loop header");
    };
    assert!(dispatch.params.is_empty());
    assert!(matches!(header.op, Op::Loop));
    assert!(matches!(&read.op, Op::Read { root, path, projections, .. }
        if root == selector && path.is_empty() && projections.is_empty()));
    assert!(matches!(dispatch.terminator, Terminator::Match { value, .. } if value == read.dest));
    *block
}

fn project(function: &FunctionIr) -> String {
    let [receiver] = function.params.as_slice() else {
        panic!("next has a single receiver");
    };
    assert_eq!(receiver.pass, Pass::Inout);
    assert!(receiver.projections.is_empty());
    assert_eq!(
        function.result,
        Type::Named("Option".into(), vec![Type::named("i64")])
    );
    assert!(function.effects.instances.is_empty() && function.effects.tail.is_none());
    let resume_place = format!("{}.{GENERATOR_STATE_FIELD}", receiver.name);
    let dispatcher = dispatcher(function, &receiver.name, &resume_place);
    let mut pending = VecDeque::from([0]);
    let mut rows = vec![None; function.blocks.len()];
    let (mut cycle, mut yields, mut finishes) = (false, false, false);
    while let Some(index) = pending.pop_front() {
        if rows[index].is_some() {
            continue;
        }
        let block = &function.blocks[index];
        let actions: Vec<_> = block
            .instructions
            .iter()
            .map(|inst| action(&receiver.name, &resume_place, block, inst))
            .collect();
        let exit = match exit(function, index, dispatcher) {
            Exit::Branch(targets) => {
                cycle |= targets.iter().any(|&target| {
                    target < index
                        && function.blocks[target]
                            .instructions
                            .first()
                            .is_some_and(|inst| matches!(&inst.op, Op::Loop))
                });
                pending.extend(&targets);
                format!(".branch {targets:?}")
            }
            Exit::Dispatch { arms, idle } => {
                pending.extend(arms.iter().map(|(_, target)| *target));
                pending.push_back(idle);
                format!(".dispatch {arms:?} {idle}")
            }
            Exit::Yielded => {
                yields = true;
                ".yielded".into()
            }
            Exit::Finished => {
                finishes = true;
                ".finished".into()
            }
        };
        let phase = if index == 0 { ".entry" } else { ".fused" };
        rows[index] = Some(format!("some ⟨{phase}, [{}], {exit}⟩", actions.join(", ")));
    }
    assert!(
        cycle && yields && finishes,
        "fixture must cover both exits and a back edge"
    );
    let rows: Vec<_> = rows
        .iter()
        .map(|row| row.as_deref().unwrap_or("none"))
        .collect();
    format!("⟨[\n{}\n], {dispatcher}⟩", rows.join(",\n"))
}

fn lower(source: &str) -> ir::Program {
    let parsed = parser::parse(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let checked = check::check(&parsed.module);
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
    ir::lower(&checked)
}

#[test]
fn lean_validates_cyclic_generator_frame_phase_from_place_ir() {
    let program = lower(SOURCE);
    let next = &program.functions["_generator_frame_ticks::next"];
    let graph = project(next);

    // Removing the actual fuse store must invalidate the projected graph.
    let receiver = &next.params[0].name;
    let resume_place = format!("{receiver}.{GENERATOR_STATE_FIELD}");
    let dispatch = dispatcher(next, receiver, &resume_place);
    let mut without_fuse = next.clone();
    let entry = &mut without_fuse.blocks[0].instructions;
    let before = entry.len();
    entry.retain(|inst| !matches!(&inst.op, Op::Write { place, .. } if place == &resume_place));
    assert_eq!(before - entry.len(), 1);
    let without_fuse = project(&without_fuse);

    // The original phase check would accept publishing any nonnegative
    // label. Redirect a real publication to one that has no explicit arm.
    let Exit::Dispatch { arms, .. } = exit(next, dispatch, dispatch) else {
        unreachable!();
    };
    let unknown_label = arms.iter().map(|&(label, _)| label).max().unwrap() + 1;
    let (yielded, published) = next
        .blocks
        .iter()
        .enumerate()
        .find_map(|(index, block)| {
            block.instructions.iter().find_map(|inst| match &inst.op {
                Op::Write { place, value, .. }
                    if place == &resume_place
                        && matches!(defines(block, *value), Op::Constant(Literal::Int(label)) if *label >= 0) =>
                {
                    Some((index, *value))
                }
                _ => None,
            })
        })
        .unwrap();
    assert!(exit(next, yielded, dispatch) == Exit::Yielded);
    let mut unknown_resume = next.clone();
    let instructions = &mut unknown_resume.blocks[yielded].instructions;
    let definition = instructions
        .iter_mut()
        .find(|inst| inst.dest == published)
        .unwrap();
    definition.op = Op::Constant(Literal::Int(unknown_label.into()));
    let unknown_resume = project(&unknown_resume);

    // A completed frame must not enter one of the step arms on another poll.
    let mut idle_reenters = next.clone();
    let Terminator::Match {
        arms: match_arms, ..
    } = &mut idle_reenters.blocks[dispatch].terminator
    else {
        unreachable!();
    };
    let idle = &mut match_arms.last_mut().unwrap().1;
    let active = arms.last().unwrap().1;
    assert_ne!(*idle, active);
    *idle = active;
    let idle_reenters = project(&idle_reenters);

    let mut source = include_str!("../lean/GeneratorStateSafety.lean").to_owned();
    writeln!(
        source,
        r#"
open Vesper.Generator.PollCfg
private def emitted : Cfg := {graph}
private def withoutFuse : Cfg := {without_fuse}
private def unknownResume : Cfg := {unknown_resume}
private def idleReenters : Cfg := {idle_reenters}
example : accepts emitted = true := by decide
example : accepts withoutFuse = false := by decide
example : accepts unknownResume = false := by decide
example : accepts idleReenters = false := by decide
"#
    )
    .unwrap();
    check_lean(&source);
}

fn initial_resume(constructor: &FunctionIr) -> i128 {
    let [body] = constructor.blocks.as_slice() else {
        panic!("alternate constructor must construct a frame directly");
    };
    let Terminator::Return(frame) = body.terminator else {
        panic!("alternate constructor must return the frame");
    };
    let Op::Data(name, fields) = defines(body, frame) else {
        panic!("alternate constructor must return a record");
    };
    assert_eq!(name, ALTERNATE_FRAME);
    let [enabled, low, high] = constructor.params.as_slice() else {
        panic!("alternate constructor must have the three immutable captures");
    };
    let captures = [
        (enabled, FLAG_CAPTURE),
        (low, LOW_CAPTURE),
        (high, HIGH_CAPTURE),
    ];
    assert_eq!(fields.len(), captures.len() + 1);
    for (param, field) in captures {
        assert_eq!(param.name, field);
        let &(_, value) = fields.iter().find(|(name, _)| name == field).unwrap();
        assert!(
            matches!(defines(body, value), Op::Read { root, path, projections, .. }
            if root == field && path.is_empty() && projections.is_empty())
        );
    }
    let &(_, value) = fields
        .iter()
        .find(|(name, _)| name == GENERATOR_STATE_FIELD)
        .unwrap();
    let Op::Constant(Literal::Int(label)) = defines(body, value) else {
        panic!("alternate constructor must install a constant resume label");
    };
    *label
}

fn project_poll_op(
    instruction: &Instruction,
    receiver: &str,
    state_place: &str,
    local: &impl Fn(&str) -> usize,
) -> String {
    assert!(
        !instruction.fallible,
        "unexpected fallible operation: {instruction:?}"
    );
    match &instruction.op {
        Op::Read {
            root,
            path,
            projections,
            ..
        } if root == receiver => {
            assert!(projections.is_empty());
            match path.as_slice() {
                [field] if field == GENERATOR_STATE_FIELD => ".readResume".into(),
                [field] if field == FLAG_CAPTURE => ".readFlag".into(),
                [field] if field == LOW_CAPTURE => ".readPayload .low".into(),
                [field] if field == HIGH_CAPTURE => ".readPayload .high".into(),
                _ => panic!("unexpected frame capture: {instruction:?}"),
            }
        }
        Op::Read {
            root,
            path,
            projections,
            ..
        } => {
            assert!(path.is_empty() && projections.is_empty());
            format!(".readLocal {}", local(root))
        }
        Op::Bind { pattern, value } => match &pattern.kind {
            PatternKind::Bind(name) => format!(".writeLocal {} {value}", local(name)),
            PatternKind::Literal(Literal::Int(label)) => format!(".requireLabel {value} ({label})"),
            PatternKind::Wild => ".literal .unit".into(),
            _ => panic!("unexpected binding: {instruction:?}"),
        },
        Op::Write { place, op, value } => {
            assert_eq!(op, "=");
            if place == state_place {
                format!(".writeResume {value}")
            } else {
                format!(".writeLocal {} {value}", local(place))
            }
        }
        Op::Constant(Literal::Int(label)) => format!(".literal (.label ({label}))"),
        Op::Data(name, fields) if name == OPTION_SOME => {
            let [(_, item)] = fields.as_slice() else {
                panic!("Some must have a single payload");
            };
            format!(".someItem {item}")
        }
        Op::Data(name, fields) if name == OPTION_NONE && fields.is_empty() => {
            ".literal (.item none)".into()
        }
        Op::Unit | Op::Loop => ".literal .unit".into(),
        _ => panic!("unsupported alternating-poll operation: {instruction:?}"),
    }
}

fn project_poll_exit(terminator: &Terminator) -> String {
    match terminator {
        Terminator::Return(operand) => format!(".ret {operand}"),
        Terminator::Jump { block, args } => format!(".jump {block} {args:?}"),
        Terminator::Branch { condition, yes, no } => format!(".branch {condition} {yes} {no}"),
        Terminator::Match { value, arms } => {
            let arms: Vec<_> = arms
                .iter()
                .map(|(pattern, block)| match pattern.kind {
                    PatternKind::Wild => format!("(none, {block})"),
                    PatternKind::Literal(Literal::Int(label)) => {
                        format!("(some ({label}), {block})")
                    }
                    _ => panic!("unexpected resume pattern: {pattern:?}"),
                })
                .collect();
            format!(".dispatch {value} [{}]", arms.join(", "))
        }
        Terminator::Unreachable => ".unreachable".into(),
    }
}

fn project_poll_trace(function: &FunctionIr) -> String {
    let [receiver] = function.params.as_slice() else {
        panic!("next must have a single receiver");
    };
    assert_eq!(receiver.pass, Pass::Inout);
    assert!(receiver.projections.is_empty());
    assert_eq!(receiver.ty, Type::named(ALTERNATE_FRAME));
    assert_eq!(
        function.result,
        Type::Named("Option".into(), vec![Type::named("i64")])
    );
    assert!(function.effects.instances.is_empty() && function.effects.tail.is_none());
    let state_place = format!("{}.{GENERATOR_STATE_FIELD}", receiver.name);
    let locals: BTreeMap<_, _> = function
        .locals
        .keys()
        .map(String::as_str)
        .zip(0..)
        .collect();
    let local = |name: &str| locals[name];
    let blocks: Vec<_> = function
        .blocks
        .iter()
        .map(|block| {
            let code: Vec<_> = block
                .instructions
                .iter()
                .map(|inst| {
                    let op = project_poll_op(inst, &receiver.name, &state_place, &local);
                    format!("({}, {op})", inst.dest)
                })
                .collect();
            let exit = project_poll_exit(&block.terminator);
            format!("⟨{:?}, [{}], {exit}⟩", block.params, code.join(", "))
        })
        .collect();
    format!("[\n{}\n]", blocks.join(",\n"))
}

#[test]
fn lean_proves_compiled_cyclic_poll_traces_for_arbitrary_captures() {
    let program = lower(ALTERNATE);
    let initial = initial_resume(&program.functions["alternate"]);
    let next = &program.functions[&format!("{ALTERNATE_FRAME}::next")];
    let emitted = project_poll_trace(next);

    // Send each suspension to the valid initial label. This preserves the
    // phase invariants but restarts the loop before yielding its second item.
    let state_place = format!("{}.{GENERATOR_STATE_FIELD}", next.params[0].name);
    let mut wrong_resume = next.clone();
    let mut changed = 0;
    for block in &mut wrong_resume.blocks {
        let written = block.instructions.iter().find_map(|inst| match &inst.op {
            Op::Write { place, value, .. } if place == &state_place => Some(*value),
            _ => None,
        });
        if let Some(written) = written {
            let inst = block
                .instructions
                .iter_mut()
                .find(|inst| inst.dest == written)
                .unwrap();
            if matches!(inst.op, Op::Constant(Literal::Int(label)) if label >= 0) {
                inst.op = Op::Constant(Literal::Int(initial));
                changed += 1;
            }
        }
    }
    assert_eq!(changed, 2);
    let wrong_phase = project(&wrong_resume);
    let wrong_resume = project_poll_trace(&wrong_resume);

    // Swap the captured payload reads while keeping the published states.
    let receiver = &next.params[0].name;
    let mut swapped_payloads = next.clone();
    let (mut saw_low, mut saw_high) = (false, false);
    for inst in swapped_payloads
        .blocks
        .iter_mut()
        .flat_map(|block| &mut block.instructions)
    {
        if let Op::Read { root, path, .. } = &mut inst.op
            && root == receiver
            && let [field] = path.as_mut_slice()
        {
            match field.as_str() {
                LOW_CAPTURE => {
                    *field = HIGH_CAPTURE.into();
                    saw_low = true;
                }
                HIGH_CAPTURE => {
                    *field = LOW_CAPTURE.into();
                    saw_high = true;
                }
                _ => {}
            }
        }
    }
    assert!(saw_low && saw_high);
    let swapped_payloads = project_poll_trace(&swapped_payloads);
    let mut source = concat!(
        include_str!("../lean/GeneratorStateSafety.lean"),
        "\n",
        include_str!("../lean/GeneratorPollTrace.lean")
    )
    .to_owned();
    writeln!(
        source,
        r#"
open Vesper.Generator.PollTrace
private def emitted : Graph := {emitted}
private def wrongResume : Graph := {wrong_resume}
private def swappedPayloads : Graph := {swapped_payloads}
private def initialLabel : Int := {initial}
private def fusedLabel : Int := {FUSED_PC}
private def wrongPhase : Vesper.Generator.PollCfg.Cfg := {wrong_phase}
example : Vesper.Generator.PollCfg.accepts wrongPhase = true := by decide
{}"#,
        include_str!("fixtures/lean_extract/cyclic_generator_trace.lean")
    )
    .unwrap();
    check_lean(&source);
}

fn check_lean(source: &str) {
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
                std::env::var_os("VESPER_LEAN").is_none(),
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
