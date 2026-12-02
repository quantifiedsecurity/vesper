//! Check the frame-phase trace of a cyclic generator's checked PlaceIR.
//!
//! The Rust projection below admits only the operations used by this pure
//! scalar fixture. Lean checks the projected graph, including all branch and
//! back edges, independently of any one execution's path.
use std::{
    collections::VecDeque,
    fmt::Write as _,
    io::Write as _,
    process::{Command, Stdio},
};
use vesper::{
    ast::{GENERATOR_STATE_FIELD, Literal, Pass, Type},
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

fn exit(function: &FunctionIr, block: &Block) -> Exit {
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
        Terminator::Match { arms, .. } => {
            Exit::Branch(arms.iter().map(|(_, target)| *target).collect())
        }
        Terminator::Unreachable => panic!("unexpected reachable unreachable terminator"),
    }
}

fn action(receiver: &str, resume_place: &str, block: &Block, inst: &Instruction) -> &'static str {
    assert!(!inst.fallible, "unsupported fallible instruction: {inst:?}");
    match &inst.op {
        Op::Read { root, path, .. } if root == receiver => match path.as_slice() {
            [field] if field == GENERATOR_STATE_FIELD => ".readResume",
            [_] => ".work",
            _ => panic!("unsupported frame read: {inst:?}"),
        },
        Op::Write { place, op, value } if place == resume_place => {
            assert_eq!(op, "=");
            match defines(block, *value) {
                Op::Constant(Literal::Int(FUSED_PC)) => ".fuse",
                Op::Constant(Literal::Int(pc)) if *pc >= 0 => ".publish",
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
    }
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
        let exit = match exit(function, block) {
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
    format!("[\n{}\n]", rows.join(",\n"))
}

#[test]
fn lean_validates_cyclic_generator_frame_phase_from_place_ir() {
    let parsed = parser::parse(SOURCE);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let checked = check::check(&parsed.module);
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
    let program = ir::lower(&checked);
    let mut next = program.functions["_generator_frame_ticks::next"].clone();
    let graph = project(&next);

    // Removing the actual fuse store must invalidate the projected graph.
    let receiver = &next.params[0].name;
    let resume_place = format!("{receiver}.{GENERATOR_STATE_FIELD}");
    let entry = &mut next.blocks[0].instructions;
    let before = entry.len();
    entry.retain(|inst| !matches!(&inst.op, Op::Write { place, .. } if place == &resume_place));
    assert_eq!(before - entry.len(), 1);
    let without_fuse = project(&next);

    let mut source = include_str!("../lean/GeneratorStateSafety.lean").to_owned();
    writeln!(
        source,
        r#"
open Vesper.Generator.PollCfg
private def emitted : Cfg := {graph}
private def withoutFuse : Cfg := {without_fuse}
example : accepts emitted = true := by decide
example : accepts withoutFuse = false := by decide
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
