//! Check the frame phase and resume dispatch of a cyclic generator's checked PlaceIR.
//!
//! The trusted Rust projection checks the captured selector and the
//! operations used by this pure scalar fixture. Lean checks all branch and
//! back edges of the resulting graph independently of any one execution's path.
use std::{
    collections::VecDeque,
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

#[test]
fn lean_validates_cyclic_generator_frame_phase_from_place_ir() {
    let parsed = parser::parse(SOURCE);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let checked = check::check(&parsed.module);
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
    let program = ir::lower(&checked);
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
