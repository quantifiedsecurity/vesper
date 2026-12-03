//! Abstract interpretation of all checked grammar call paths. A grammar call
//! may return an older cursor (lookahead and recovery both do this). Its
//! cursor certificate survives any sequence of nested ownership writes.
use super::parser_sparse::check_body;
use super::parser_token_frame::{Operands, package_constants};
use std::collections::{BTreeMap, BTreeSet};
use vesper::{
    ast::{Expr, ExprKind, Pass, PatternKind, Statement, pattern_names},
    check::World,
    ir::{FunctionIr, Op, Terminator, ValueId, lower_world},
    lean::visit_exprs,
};

fn check_cursor_construction(
    f: &FunctionIr,
    fields: &[(String, ValueId)],
    defs: &BTreeMap<ValueId, &Op>,
) {
    let mut origin = None;
    for name in ["cur", "index", "token_pos"] {
        let id = fields.iter().find(|(k, _)| k == name).unwrap().1;
        let Op::Read {
            root,
            path,
            projections,
            ..
        } = defs[&id]
        else {
            panic!("fabricated {name} in {}", f.name)
        };
        assert!(projections.is_empty() && path.as_slice() == [name]);
        assert!(origin.replace(root).is_none_or(|previous| previous == root));
        assert!(
            !defs
                .values()
                .any(|op| matches!(op, Op::Write {place,..} if place == root)),
            "cursor changed between field reads in {}",
            f.name
        );
    }
}

// Follow immutable locals and every incoming block argument (e.g. a type
// projection expects either '>' or ']'). An unknown producer fails closed.
fn excludes_eof(
    f: &FunctionIr,
    v: ValueId,
    defs: &BTreeMap<ValueId, &Op>,
    constants: &BTreeMap<String, i128>,
    seen: &mut BTreeSet<ValueId>,
) -> bool {
    if !seen.insert(v) {
        return false;
    }
    let mut alternatives = vec![];
    match defs.get(&v).copied() {
        Some(Op::Call {
            callee,
            args,
            capability: None,
            ..
        }) => {
            return args.is_empty()
                && constants
                    .get(callee)
                    .is_some_and(|n| *n != constants["eof_kind"]);
        }
        Some(Op::Read {
            root,
            path,
            projections,
            ..
        }) if path.is_empty() && projections.is_empty() => {
            if f.params.iter().any(|p| p.name == *root) {
                return false;
            }
            for op in defs.values() {
                match op {
                    Op::Bind { pattern, value } if matches!(&pattern.kind, PatternKind::Bind(n) if n == root) => {
                        alternatives.push(*value)
                    }
                    Op::Write { place, .. } if place == root => return false,
                    _ => {}
                }
            }
        }
        None => {
            let Some((target, pos)) = f
                .blocks
                .iter()
                .enumerate()
                .find_map(|(n, b)| b.params.iter().position(|p| *p == v).map(|i| (n, i)))
            else {
                return false;
            };
            for b in &f.blocks {
                if let Terminator::Jump { block, args } = &b.terminator
                    && *block == target
                {
                    alternatives.push(args[pos]);
                }
            }
        }
        _ => return false,
    }
    !alternatives.is_empty()
        && alternatives
            .into_iter()
            .all(|a| excludes_eof(f, a, defs, constants, &mut seen.clone()))
}

// Handlers retain an expression in the IR. Its capture map uses source
// names, while let/match/handler bindings inside that expression introduce
// new locals. Reject a local call even when a pure global has its spelling.
fn check_handler(world: &World, expr: &Expr, aliases: &BTreeMap<String, String>) {
    let mut locals: BTreeSet<_> = aliases.keys().cloned().collect();
    visit_exprs(expr, &mut |e| match &e.kind {
        ExprKind::Block { statements, .. } => {
            for stmt in statements {
                if let Statement::Let { pat, .. } = stmt {
                    locals.extend(pattern_names(pat));
                }
            }
        }
        ExprKind::Match { arms, .. } => {
            for (pat, _) in arms {
                locals.extend(pattern_names(pat));
            }
        }
        ExprKind::Handle {
            effect,
            state,
            ret,
            ops,
            ..
        } => {
            assert_eq!(effect.name, "Fail");
            if let Some((pat, _)) = state {
                locals.extend(pattern_names(pat));
            }
            for clause in std::iter::once(&**ret).chain(ops) {
                for pat in &clause.pats {
                    locals.extend(pattern_names(pat));
                }
            }
        }
        ExprKind::Closure { .. } | ExprKind::For { .. } => panic!("unsupported handled binder"),
        _ => {}
    });
    visit_exprs(expr, &mut |e| match &e.kind {
        ExprKind::Call { callee, .. } => {
            let ExprKind::Name(callee) = &callee.kind else {
                panic!("indirect handled call")
            };
            assert!(!locals.contains(callee), "shadowed handled callee {callee}");
            let f = &world.functions[callee];
            assert!(
                f.effects.tail.is_none() && f.effects.instances.iter().all(|e| e.name == "Fail")
            );
            assert!(
                f.params
                    .iter()
                    .all(|p| p.pass != Pass::Inout && !p.projection_passes.contains(&Pass::Inout))
            );
        }
        ExprKind::Struct { name, .. } => assert_ne!(name, "ParseCursor"),
        ExprKind::Assign(..) | ExprKind::Return(_) | ExprKind::Closure { .. } => {
            panic!("unsupported handled control or mutation")
        }
        _ => {}
    });
}

// The normal-return summary of a recursive grammar call is stack-neutral,
// with no close below its entry stack. Checking every callee body under
// this assumption implements induction on finite call trees. A loop edge
// or control-flow join must also preserve the exact relative depth.
fn check_grammar(world: &World) {
    check_primitives(world);
    let program = lower_world(world);
    let constants = package_constants(&program);
    // syntax_run starts with zeroed sparse storage, and the checked syntax_put
    // discards every negative value by raising Fail. All completed writes
    // therefore preserve this range, even long after a counter is reset.
    let nonnegative = [
        "syntax_node_count_cell",
        "syntax_name_count_cell",
        "syntax_diag_count_cell",
        "syntax_bound_count_cell",
    ]
    .map(|name| constants[name])
    .into_iter()
    .collect();
    let tokens = constants["syntax_token_base"];
    let token_end = tokens + constants["syntax_token_budget"] * constants["syntax_token_cells"];
    let nodes = constants["syntax_node_base"];
    let node_end = nodes + constants["syntax_max_nodes"] * constants["syntax_node_cells"];
    let diagnostic_cell = constants["syntax_diag_count_cell"];
    assert!(token_end <= nodes && nodes < node_end);
    let metadata = [
        "syntax_token_count_cell",
        "syntax_node_count_cell",
        "syntax_diag_count_cell",
        "syntax_name_count_cell",
        "syntax_open_node_cell",
        "syntax_legacy_code_cell",
        "syntax_bound_count_cell",
    ];
    assert_eq!(
        metadata
            .map(|n| constants[n])
            .into_iter()
            .collect::<BTreeSet<_>>()
            .len(),
        metadata.len()
    );
    for key in [
        "syntax_node_count_cell",
        "syntax_open_node_cell",
        "syntax_diag_count_cell",
    ] {
        assert!((0..tokens).contains(&constants[key]));
    }
    let node_fields = [
        0,
        constants["syntax_start_field"],
        constants["syntax_end_field"],
        constants["syntax_parent_field"],
    ];
    assert!(
        node_fields
            .iter()
            .all(|k| (0..constants["syntax_node_cells"]).contains(k))
    );
    assert_eq!(
        node_fields.into_iter().collect::<BTreeSet<_>>().len(),
        node_fields.len()
    );
    let mut todo = vec![
        "parse_item".to_owned(),
        "syntax_issue".to_owned(),
        "syntax_expected".to_owned(),
    ];
    let mut seen = BTreeSet::new();
    while let Some(name) = todo.pop() {
        if !seen.insert(name.clone()) {
            continue;
        }
        let f = &program.functions[&name];
        assert!(
            f.params
                .iter()
                .all(|p| p.pass != Pass::Inout && !p.projection_passes.contains(&Pass::Inout))
        );
        visit_exprs(world.functions[&name].body.as_ref().unwrap(), &mut |e| {
            if let ExprKind::Call { args, .. } = &e.kind {
                assert!(args.iter().all(|arg| arg.pass != Pass::Inout
                    && arg.projections.iter().all(|(_, pass)| *pass != Pass::Inout)));
            }
        });
        let defs: BTreeMap<_, _> = f
            .blocks
            .iter()
            .flat_map(|b| &b.instructions)
            .map(|i| (i.dest, &i.op))
            .collect();
        let has_writes = defs
            .values()
            .any(|op| matches!(op, Op::Call { callee, .. } if callee == "syntax_put"));
        let operands = has_writes.then(|| Operands::new(f, &constants, &nonnegative));
        let mut heights = BTreeMap::new();
        let mut paths = vec![(0, 0usize, false)];
        'path: while let Some((block, mut height, mut diagnosed)) = paths.pop() {
            if let Some(previous) = heights.insert((block, diagnosed), height) {
                assert_eq!(height, previous, "unbalanced join in {name}");
                continue;
            }
            for op in &f.blocks[block].instructions {
                match &op.op {
                    Op::Call {
                        callee,
                        args,
                        capability: None,
                        ..
                    } => {
                        assert!(args.iter().all(|a| a.pass != Pass::Inout));
                        match callee.as_str() {
                            "parse_open" => height += 1,
                            "parse_close" => {
                                height = height.checked_sub(1).expect("closed caller's node")
                            }
                            "parse_bump" | "syntax_cell" => {}
                            "fail_i" | "parse_fail_p" => continue 'path,
                            "syntax_put" => {
                                let operands = operands.as_ref().unwrap();
                                let addr = operands.range(args[0].value);
                                if addr.low == diagnostic_cell && addr.high == diagnostic_cell {
                                    assert!(operands.range(args[1].value).low > 0);
                                    diagnosed = true;
                                } else {
                                    for (lo, hi) in [
                                        (tokens, token_end),
                                        (nodes, node_end),
                                        (diagnostic_cell, diagnostic_cell + 1),
                                        (
                                            constants["syntax_node_count_cell"],
                                            constants["syntax_node_count_cell"] + 1,
                                        ),
                                        (
                                            constants["syntax_open_node_cell"],
                                            constants["syntax_open_node_cell"] + 1,
                                        ),
                                    ] {
                                        assert!(
                                            addr.high < lo || addr.low >= hi,
                                            "write in {name} may alias protected range {lo}..{hi}"
                                        );
                                    }
                                }
                            }
                            "parse_expect" => {
                                assert!(
                                    excludes_eof(
                                        f,
                                        args[1].value,
                                        &defs,
                                        &constants,
                                        &mut BTreeSet::new()
                                    ),
                                    "unknown expectation in {name}"
                                );
                            }
                            "parse_advance"
                            | "syntax_open"
                            | "syntax_close"
                            | "syntax_attach"
                            | "SyntaxMemory::write"
                            | "SyntaxMemory::read" => panic!("unguarded {callee} in {name}"),
                            _ if program.functions.contains_key(callee) => {
                                diagnosed |= callee == "syntax_diag";
                                todo.push(callee.clone());
                            }
                            _ => panic!("unclassified grammar call {callee} in {name}"),
                        }
                    }
                    Op::Data(tag, fields) if tag == "ParseCursor" => {
                        check_cursor_construction(f, fields, &defs)
                    }
                    Op::Exit { owner, .. } => {
                        assert_eq!(owner, &name);
                        assert_eq!(height, 0, "unbalanced early return in {name}");
                        if matches!(name.as_str(), "syntax_issue" | "syntax_diag") {
                            assert!(diagnosed);
                        }
                    }
                    Op::Handle { expr, aliases, .. } => {
                        assert!(matches!(f.values[&op.dest].name(), "bool" | "i64"));
                        check_handler(world, expr, aliases);
                    }
                    Op::Write { place, .. } => assert!(f.locals.contains_key(place)),
                    Op::Constant(_)
                    | Op::Unit
                    | Op::Read { .. }
                    | Op::Bind { .. }
                    | Op::Unary(..)
                    | Op::Binary(..)
                    | Op::Tuple(_)
                    | Op::Data(..)
                    | Op::Project(..)
                    | Op::Try(_)
                    | Op::Loop => {}
                    op => panic!("unsupported grammar operation in {name}: {op:?}"),
                }
            }
            match &f.blocks[block].terminator {
                Terminator::Jump { block, .. } => paths.push((*block, height, diagnosed)),
                Terminator::Branch { yes, no, .. } => {
                    paths.extend([(*yes, height, diagnosed), (*no, height, diagnosed)])
                }
                Terminator::Match { arms, .. } => {
                    paths.extend(arms.iter().map(|(_, b)| (*b, height, diagnosed)))
                }
                Terminator::Return(_) => {
                    assert_eq!(height, 0, "unbalanced return in {name}");
                    if matches!(name.as_str(), "syntax_issue" | "syntax_diag") {
                        assert!(diagnosed);
                    }
                }
                Terminator::Unreachable => {}
            }
        }
    }
}

fn check_primitives(world: &World) {
    // These are the transitions of the machine in ParserOwnership.lean.
    // Every other ParseCursor construction is checked by field provenance.
    for (name, args, body) in [
        ("syntax_sig", &["i"][..], "if is_trivia(syntax_tok(i).kind) { syntax_sig(i+1) } else { i }"),
        ("parse_kind", &["p"], "p.cur.kind"),
        ("parse_at", &["p", "k"], "parse_kind(p) == k"),
        ("parse_fail_p", &["d"], "let r: Result[ParseCursor, Diag] = Err(d); r?"),
        ("fail_i", &["d"], "let r: Result[i64, Diag] = Err(d); r?"),
        ("parse_bump", &["p"], "if p.cur.kind == eof_kind() {parse_fail_p(Diag::Expected(eof_kind(),p.cur.start))} else {parse_advance(p)}"),
        ("parse_expect", &["p","k"], "if p.cur.kind == k {parse_advance(p)} else {syntax_expected(p,k)}"),
        ("syntax_attach", &["first","end"], "if first < end {
          syntax_put(syntax_token_base()+first*syntax_token_cells()+syntax_parent_field(), syntax_cell(syntax_open_node_cell()));
          syntax_attach(first+1,end) } else { () }"),
        ("syntax_open", &["kind","start"], "let id = syntax_cell(syntax_node_count_cell());
          if id >= syntax_max_nodes() {let ignored = fail_i(Diag::Limit(start)); ()} else {
            let base = syntax_node_base()+id*syntax_node_cells();
            syntax_put(base,kind); syntax_put(base+syntax_start_field(),start);
            syntax_put(base+syntax_parent_field(),syntax_cell(syntax_open_node_cell()));
            syntax_put(syntax_node_count_cell(),id+1); syntax_put(syntax_open_node_cell(),id+1) }"),
        ("syntax_close",&["end"],"let base = syntax_node_base()+(syntax_cell(syntax_open_node_cell())-1)*syntax_node_cells();
          syntax_put(base+syntax_end_field(),end); syntax_put(syntax_open_node_cell(),syntax_cell(base+syntax_parent_field()))"),
        ("is_trivia",&["kind"],"kind == whitespace_kind() || kind == comment_kind() || kind == block_comment_kind()"),
        ("syntax_tok",&["i"],"let base = syntax_token_base()+i*syntax_token_cells();
            Tok {kind:syntax_cell(base), start:syntax_cell(base+syntax_start_field()),end:syntax_cell(base+syntax_end_field())}"),
        ("parse_items",&["p"],"if parse_at(p, eof_kind()) { p } else {
            let q = parse_close(parse_item(parse_open(p, item_node())));
            if q.pos == p.pos { parse_items(parse_bump(syntax_issue(q, expected_declaration_message()))) }
            else { parse_items(q) } }"),
    ] { check_body(world,name,args,body); }
    for (name, args, prefix, pos, cur, hash, index, first) in [
        (
            "parse_open",
            &["p", "node"][..],
            "syntax_open(node,p.pos);",
            "p.pos",
            "p.cur",
            "mix(mix(p.h,node+cst_open_tag()),p.pos)",
            "p.index",
            "p.token_pos",
        ),
        (
            "parse_close",
            &["p"][..],
            "syntax_close(p.pos);",
            "p.pos",
            "p.cur",
            "mix(mix(p.h,cst_close_tag()),p.pos)",
            "p.index",
            "p.token_pos",
        ),
        (
            "parse_advance",
            &["p"][..],
            "syntax_attach(p.token_pos,p.index+1);",
            "p.cur.end",
            "syntax_tok(syntax_sig(p.index+1))",
            "p.h",
            "syntax_sig(p.index+1)",
            "p.index+1",
        ),
    ] {
        check_body(
            world,
            name,
            args,
            &format!(
                "{prefix} ParseCursor {{pos:{pos},cur:{cur},h:{hash},
           nostruct:p.nostruct,rows:p.rows,bounds:p.bounds,depth:p.depth,index:{index},
           token_pos:{first},row_head:p.row_head,value_head:p.value_head}}"
            ),
        );
    }
    check_body(world,"parse_build",&[],"syntax_put(syntax_token_count_cell(),0);
        syntax_put(syntax_node_count_cell(),0);syntax_put(syntax_diag_count_cell(),0);
        syntax_put(syntax_name_count_cell(),0);syntax_put(syntax_open_node_cell(),0);
        syntax_put(syntax_legacy_code_cell(),0);syntax_put(syntax_bound_count_cell(),0);
        let lexed = syntax_lex(); let p = parse_items(parse_open(ParseCursor {
        pos:0,cur:syntax_tok(syntax_sig(0)),h:offset_basis(),nostruct:false,rows:false,bounds:false,
        depth:0,index:syntax_sig(0),token_pos:0,row_head:0,value_head:0},module_node()));
        syntax_attach(p.token_pos,syntax_cell(syntax_token_count_cell())-1);syntax_close(source_len());
        if syntax_cell(syntax_diag_count_cell())>0 {
          encode(syntax_cell(syntax_legacy_code_cell()),syntax_cell(syntax_diag_base()+syntax_diag_start_field()))
        } else { digest(mix(mix(p.h,cst_close_tag()),source_len())) }");
    let constants = package_constants(&lower_world(world));
    let eof = constants["eof_kind"];
    for k in ["whitespace_kind", "comment_kind", "block_comment_kind"] {
        assert_ne!(eof, constants[k]);
    }
    for n in [
        "mix",
        "module_node",
        "item_node",
        "source_len",
        "offset_basis",
        "cst_open_tag",
        "cst_close_tag",
        "digest",
        "encode",
        "expected_declaration_message",
    ] {
        let effects = &world.functions[n].effects;
        assert!(effects.tail.is_none() && effects.instances.iter().all(|e| e.name == "Fail"));
    }
}

#[test]
fn grammar_preserves_cursor_ownership_and_balances_nodes() {
    super::on_big_stack(|| {
        let program = super::program(&super::read_front_end(), &[]);
        check_grammar(&program.world);
    });
}

#[test]
fn grammar_gate_rejects_changed_owners_and_unbalanced_nodes() {
    super::on_big_stack(|| {
        let source = super::read_front_end();
        for (old, change) in [
            (
                "parse_close(parse_bump(parse_open(p, type_node())))",
                "parse_bump(parse_open(p, type_node()))",
            ),
            (
                "let start = parse_nth(p, 0).start;",
                "syntax_put(syntax_token_base() + syntax_parent_field(), 1); let start = parse_nth(p, 0).start;",
            ),
            (
                "let start = parse_nth(p, 0).start;",
                "syntax_put(syntax_open_node_cell(), 1); let start = parse_nth(p, 0).start;",
            ),
            (
                "let start = parse_nth(p, 0).start;",
                "syntax_put(source_len() + syntax_bound_count_cell(), 1); let start = parse_nth(p, 0).start;",
            ),
        ] {
            assert!(source.contains(old));
            let altered = super::program(&source.replacen(old, change, 1), &[]);
            assert!(
                std::panic::catch_unwind(|| check_grammar(&altered.world)).is_err(),
                "accepted mutation {change}"
            );
        }
        let quote = "let invalid_string = if t.kind == string_kind()";
        assert_eq!(source.matches(quote).count(), 1);
        let mut shadowed =
            source.replace(quote, &format!("let triple_quote = shadow_quote; {quote}"));
        shadowed.push_str(
            "fn shadow_quote(at:i64) -> bool eff [SyntaxMemory, Fail[Diag], Fail[ArithOverflow]] {
            syntax_put(syntax_token_base() + syntax_parent_field(), 1); true }",
        );
        let altered = super::program(&shadowed, &[]);
        let failure = std::panic::catch_unwind(|| check_grammar(&altered.world)).unwrap_err();
        assert!(
            failure
                .downcast_ref::<String>()
                .is_some_and(|s| s == "shadowed handled callee triple_quote")
        );
    });
}

#[test]
fn recovery_bump_keeps_the_modules_token_owner() {
    super::on_big_stack(|| {
        let program = super::program(&super::read_front_end(), b";");
        let (result, cells) = super::transport(&program);
        assert!(matches!(
            super::decode(&result),
            super::Outcome::Error { .. }
        ));
        let constants = package_constants(&lower_world(&program.world));
        let metadata = |name: &str| usize::try_from(constants[name]).unwrap();
        assert!(cells[metadata("syntax_diag_count_cell")] > 0);
        // The seed closes an empty Item before consuming the unexpected ';'.
        assert_eq!(
            cells[metadata("syntax_token_base") + metadata("syntax_parent_field")],
            1
        );
    });
}
