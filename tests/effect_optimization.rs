use vesper::{check, ir, ir_check, ir_opt, ir_opt_policy, native, parser, runtime::Runtime};
fn checked(source: &str) -> check::World {
    let p = parser::parse(source);
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    let c = check::check(&p.module);
    assert!(c.diagnostics.is_empty(), "{:?}", c.diagnostics);
    c.world
}
fn agrees(source: &str, expected: &str) {
    let w = checked(source);
    let mut plain = Runtime::new(&w);
    plain.optimize = false;
    assert_eq!(plain.run("main", vec![]).unwrap().to_string(), expected);
    assert_eq!(
        Runtime::new(&w).run("main", vec![]).unwrap().to_string(),
        expected
    );
    assert_eq!(native::jit(&w, "main").unwrap().to_string(), expected);
    assert_eq!(
        native::jit_with_options(&w, "main", false)
            .unwrap()
            .to_string(),
        expected
    );
}
#[test]
fn forwards_scalar_binding_and_disjoint_write() {
    let source = "copy struct Pair { x: i64, y: i64 } fn main() -> i64 { let mut p = Pair { x: 42, y: 0 }; let before = p.x; p.y = 10; wrapping_sub(wrapping_add(p.x, before), 42) }";
    let w = checked(source);
    let mut program = ir::lower_world(&w);
    assert!(ir_opt::optimize(&w, &mut program).unwrap() >= 2);
    agrees(source, "42");
}
#[test]
fn mutable_call_is_a_state_barrier() {
    agrees(
        "fn inc(inout x: i64) { x = wrapping_add(x, 1); } fn main() -> i64 { let mut x = 1; let before = x; inc(inout x); wrapping_add(before, x) }",
        "3",
    );
}
#[test]
fn overlapping_record_write_invalidates_read() {
    agrees(
        "copy struct Pair { x: i64, y: i64 } fn main() -> i64 { let mut p = Pair { x: 40, y: 0 }; let before = p.x; p = Pair { x: 2, y: 0 }; wrapping_add(p.x, before) }",
        "42",
    );
}
#[test]
fn branch_join_uses_path_specific_state() {
    agrees(
        "fn choose(b: bool) -> i64 { let mut x = 0; if b { x = 1; } else { x = 2; }; x } fn main() -> i64 { wrapping_add(choose(true), choose(false)) }",
        "3",
    );
}
#[test]
fn evidence_checker_rejects_stale_tokens_and_wrong_phi() {
    let w = checked("fn main() -> i64 { let mut x = 0; if true { x = 1; } else { x = 2; }; x }");
    let mut program = ir::lower_world(&w);
    assert!(ir_check::evidence(&program).is_empty());
    let f = program.functions.get_mut("main").unwrap();
    let i = f
        .blocks
        .iter_mut()
        .flat_map(|b| &mut b.instructions)
        .find(|i| i.token.is_some())
        .unwrap();
    i.token.as_mut().unwrap().0 = u32::MAX;
    assert!(
        ir_check::evidence(&program)
            .iter()
            .any(|d| d.code == "E0411")
    );
    ir::thread_tokens(&mut program);
    let f = program.functions.get_mut("main").unwrap();
    f.blocks
        .iter_mut()
        .find(|b| !b.incoming_tokens.is_empty())
        .unwrap()
        .incoming_tokens
        .clear();
    assert!(
        ir_check::evidence(&program)
            .iter()
            .any(|d| d.code == "E0411")
    );
}

#[test]
fn optimizer_rejects_state_changing_reads_after_threading() {
    let world = checked("fn identity(x: u64) -> u64 { x }");
    let mut program = ir::lower_world(&world);
    let read = program
        .functions
        .get_mut("identity")
        .unwrap()
        .blocks
        .iter_mut()
        .flat_map(|block| &mut block.instructions)
        .find(|inst| matches!(inst.op, ir::Op::Read { .. }))
        .unwrap();
    read.fallible = true;

    let error = ir_opt_policy::optimize_with_stats(&world, &mut program).unwrap_err();
    assert!(
        error.contains("instruction uses stale or invalid state-token evidence"),
        "{error}"
    );
}

#[test]
fn evidence_checker_accepts_reordered_edges_and_counts_duplicates() {
    let w = checked("fn main() -> i64 { let mut x = 0; if true { x = 1; } else { x = 2; }; x }");
    let mut program = ir::lower_world(&w);
    let function = program.functions.get_mut("main").unwrap();
    let join = function
        .blocks
        .iter_mut()
        .find(|block| block.incoming_tokens.len() > 1)
        .unwrap();
    join.incoming_tokens.reverse();
    let predecessor = join.incoming_tokens[0].0;
    assert!(ir_check::evidence(&program).is_empty());

    let function = program.functions.get_mut("main").unwrap();
    function.blocks[predecessor].outgoing_token ^= 1;
    let errors = ir_check::evidence(&program);
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].message, "block returns stale state evidence");

    let function = program.functions.get_mut("main").unwrap();
    let (source, target) = function
        .blocks
        .iter_mut()
        .enumerate()
        .find_map(|(source, block)| match &mut block.terminator {
            ir::Terminator::Branch { yes, no, .. } => {
                *no = *yes;
                Some((source, *yes))
            }
            _ => None,
        })
        .unwrap();
    ir::thread_tokens(&mut program);
    assert!(ir_check::evidence(&program).is_empty());

    let function = program.functions.get_mut("main").unwrap();
    let incoming = &mut function.blocks[target].incoming_tokens;
    let edge = incoming
        .iter()
        .position(|&(from, _)| from == source)
        .unwrap();
    incoming.remove(edge);
    let errors = ir_check::evidence(&program);
    assert_eq!(errors.len(), 1);
    assert_eq!(
        errors[0].message,
        "state-token phi does not match predecessor evidence"
    );

    let function = program.functions.get_mut("main").unwrap();
    let ir::Terminator::Branch { yes, no, .. } = &mut function.blocks[source].terminator else {
        unreachable!("source is a branch");
    };
    *yes = source;
    *no = source;
    ir::thread_tokens(&mut program);
    assert!(ir_check::evidence(&program).is_empty());
}
