//! The scanner populates the token records before parse_items starts.
//! Prove on the checked package that all subsequent possible writes preserve
//! the token count and every kind/start/end field in the budgeted table.
use super::parser_sparse::check_body;
use std::collections::{BTreeMap, BTreeSet};
use vesper::{
    ast::{Expr, ExprKind, Literal, Pass, PatternKind, Statement, pattern_names},
    check::World,
    ir::{FunctionIr, Op, Program, ValueId, lower_world},
    lean::visit_exprs,
};

#[path = "parser_eof.rs"]
mod eof;

const TOKEN_COLUMNS: i128 = 4;
const ALL_RESIDUES: u8 = (1 << TOKEN_COLUMNS) - 1;

#[derive(Clone, Copy)]
pub(super) struct Range {
    pub(super) low: i128,
    pub(super) high: i128,
    residues: u8,
}

impl Range {
    fn unknown() -> Self {
        Self {
            low: i64::MIN.into(),
            high: i64::MAX.into(),
            residues: ALL_RESIDUES,
        }
    }

    fn constant(n: i128) -> Self {
        Self {
            low: n,
            high: n,
            residues: 1 << n.rem_euclid(TOKEN_COLUMNS),
        }
    }

    fn combine(self, op: fn(i128, i128) -> i128, rhs: Self) -> Self {
        // Each checked operation on two i64s fits i128. Extremes of +,-,*
        // are attained at endpoints; overflowing i64 results cannot return.
        let bounds = [
            op(self.low, rhs.low),
            op(self.low, rhs.high),
            op(self.high, rhs.low),
            op(self.high, rhs.high),
        ];
        let mut residues = 0;
        for a in 0..TOKEN_COLUMNS {
            for b in 0..TOKEN_COLUMNS {
                if self.residues & (1 << a) != 0 && rhs.residues & (1 << b) != 0 {
                    residues |= 1 << op(a, b).rem_euclid(TOKEN_COLUMNS);
                }
            }
        }
        Self {
            low: (*bounds.iter().min().unwrap()).max(i64::MIN.into()),
            high: (*bounds.iter().max().unwrap()).min(i64::MAX.into()),
            residues,
        }
    }
}

// Resolve only unique immutable local definitions. Block parameters,
// destructuring, reassignment and opaque calls may produce any i64.
pub(super) struct Operands<'a> {
    defs: BTreeMap<ValueId, &'a Op>,
    locals: BTreeMap<String, Option<ValueId>>,
    constants: &'a BTreeMap<String, i128>,
    reset: &'a BTreeSet<i128>,
}

impl<'a> Operands<'a> {
    pub(super) fn new(
        f: &'a FunctionIr,
        constants: &'a BTreeMap<String, i128>,
        reset: &'a BTreeSet<i128>,
    ) -> Self {
        let mut locals: BTreeMap<_, _> = f.params.iter().map(|p| (p.name.clone(), None)).collect();
        let mut defs = BTreeMap::new();
        for instruction in f.blocks.iter().flat_map(|b| &b.instructions) {
            defs.insert(instruction.dest, &instruction.op);
            match &instruction.op {
                Op::Bind { pattern, value } => {
                    for name in pattern_names(pattern) {
                        let definition =
                            matches!(&pattern.kind, PatternKind::Bind(_)).then_some(*value);
                        locals
                            .entry(name)
                            .and_modify(|d| *d = None)
                            .or_insert(definition);
                    }
                }
                Op::Write { place, .. } => {
                    locals.insert(place.clone(), None);
                }
                Op::Call { args, .. } => assert!(args.iter().all(|a| a.pass != Pass::Inout)),
                Op::Indirect { .. } | Op::Closure { .. } | Op::Handle { .. } => {
                    panic!("unsupported write context in {}", f.name)
                }
                _ => {}
            }
        }
        Self {
            defs,
            locals,
            constants,
            reset,
        }
    }

    pub(super) fn range(&self, id: ValueId) -> Range {
        match self.defs.get(&id).copied() {
            Some(Op::Constant(Literal::Int(n))) => Range::constant(*n),
            Some(Op::Read {
                root,
                path,
                projections,
                ..
            }) if path.is_empty() && projections.is_empty() => self
                .locals
                .get(root)
                .copied()
                .flatten()
                .map_or_else(Range::unknown, |v| self.range(v)),
            Some(Op::Call {
                callee,
                args,
                capability: None,
                ..
            }) if args.is_empty() => self
                .constants
                .get(callee)
                .map_or_else(Range::unknown, |n| Range::constant(*n)),
            Some(Op::Call {
                callee,
                args,
                capability: None,
                ..
            }) if callee == "syntax_cell" => {
                let address = self.range(args[0].value);
                if address.low == address.high && self.reset.contains(&address.low) {
                    Range {
                        low: 0,
                        ..Range::unknown()
                    }
                } else {
                    Range::unknown()
                }
            }
            Some(Op::Binary(op, a, b)) => {
                let op: fn(i128, i128) -> i128 = match op.as_str() {
                    "+" => |a, b| a + b,
                    "-" => |a, b| a - b,
                    "*" => |a, b| a * b,
                    _ => return Range::unknown(),
                };
                self.range(*a).combine(op, self.range(*b))
            }
            _ => Range::unknown(),
        }
    }
}

fn named_references(expr: &Expr) -> Vec<String> {
    let mut names = Vec::new();
    visit_exprs(expr, &mut |e| match &e.kind {
        ExprKind::Name(n) => names.push(n.to_owned()),
        ExprKind::Handle { effect, .. } => assert_ne!(effect.name, "SyntaxMemory"),
        _ => {}
    });
    names
}

fn check_lexer(world: &World) {
    check_body(
        world,
        "syntax_lex_steps",
        &["k", "s"],
        "if k == 0 || s.done { s } else if k == 1 { syntax_lex_step(s) }
         else { syntax_lex_steps(k - k / 2, syntax_lex_steps(k / 2, s)) }",
    );
    check_body(world, "syntax_lex", &[],
        "if source_len() > syntax_max_source_len() { fail_i(Diag::Limit(0)) }
         else {
             let s = syntax_lex_steps(syntax_token_budget(), Lexer { pos: 0, h: offset_basis(), count: 0, done: false });
             syntax_put(syntax_token_count_cell(), s.count);
             digest(mix(s.h, s.count))
         }");
    check_body(world, "syntax_lex_step", &["s"],
        "if s.done { s } else {
            let start = s.pos;
            let t = handle Fail[Diag] in { lex_at(start) } with {
                return value => value,
                raise(error, resume) => tok(error_kind(), start, syntax_lex_error_end(start)),
            };
            if t.kind == error_kind() {
                syntax_diag(invalid_token_message(), t.start, t.end, 0, 0, lex_result_code());
            } else { () };
            if t.kind != eof_kind() && s.count >= max_tokens() { fail_lexer(Diag::Limit(s.pos)) }
            else {
                let base = syntax_token_base() + s.count * syntax_token_cells();
                syntax_put(base, t.kind);
                syntax_put(base + syntax_start_field(), t.start);
                syntax_put(base + syntax_end_field(), t.end);
                syntax_put(base + syntax_parent_field(), 0);
                Lexer { pos: t.end, h: mix_token(s.h, t), count: s.count + 1, done: t.kind == eof_kind() }
            }
        }");
    check_body(
        world,
        "fail_lexer",
        &["d"],
        "let r: Result[Lexer, Diag] = Err(d); r?",
    );
    // These calls run between or after record writes; none can touch the buffer.
    for name in [
        "digest",
        "mix",
        "mix_token",
        "lex_at",
        "syntax_lex_error_end",
        "tok",
        "source_len",
        "source_byte",
        "offset_basis",
        "syntax_max_source_len",
        "syntax_token_budget",
        "syntax_token_count_cell",
        "syntax_token_base",
        "syntax_token_cells",
        "syntax_start_field",
        "syntax_end_field",
        "syntax_parent_field",
        "error_kind",
        "eof_kind",
        "max_tokens",
        "invalid_token_message",
        "lex_result_code",
    ] {
        let row = &world.functions[name].effects;
        assert!(row.tail.is_none() && row.instances.iter().all(|e| e.name == "Fail"));
    }
}

fn check_frame(world: &World) {
    check_lexer(world);
    check_body(
        world,
        "fail_i",
        &["d"],
        "let r: Result[i64, Diag] = Err(d); r?",
    );
    let ir = lower_world(world);
    let constants = package_constants(&ir);
    let base = constants["syntax_token_base"];
    let count = constants["syntax_token_count_cell"];
    let budget = constants["syntax_token_budget"];
    let owner = constants["syntax_parent_field"];
    assert_eq!(constants["syntax_token_cells"], TOKEN_COLUMNS);
    assert!((0..TOKEN_COLUMNS).contains(&owner));
    assert_eq!(constants["syntax_start_field"], 1);
    assert_eq!(constants["syntax_end_field"], 2);
    assert_eq!(owner, TOKEN_COLUMNS - 1);
    assert!((0..base).contains(&count) && budget > 0);

    let ExprKind::Block {
        statements,
        tail: Some(tail),
    } = &world.functions["parse_build"].body.as_ref().unwrap().kind
    else {
        panic!("parse_build body")
    };
    let split = statements.iter().position(|s| matches!(s, Statement::Let { value, .. }
        if matches!(&value.kind, ExprKind::Call { callee, args, .. } if matches!(&callee.kind, ExprKind::Name(n) if n == "syntax_lex") && args.is_empty())))
        .expect("parser must first run the stream lexer");
    // A producer may reuse the same region. Only cells explicitly reset
    // by parse_build are known nonnegative before the first ordinary write.
    let mut reset = BTreeSet::new();
    for s in &statements[..split] {
        let Statement::Expr(expr) = s else {
            panic!("unexpected parser initializer")
        };
        let ExprKind::Call { callee, args, .. } = &expr.kind else {
            panic!("expected reset")
        };
        assert!(matches!(&callee.kind, ExprKind::Name(n) if n == "syntax_put"));
        let [index, value] = args.as_slice() else {
            panic!("expected reset arguments")
        };
        assert!(matches!(
            value.expr.kind,
            ExprKind::Literal(Literal::Int(0))
        ));
        let ExprKind::Call { callee, args, .. } = &index.expr.kind else {
            panic!("metadata address")
        };
        let ExprKind::Name(n) = &callee.kind else {
            panic!("metadata constant")
        };
        assert!(args.is_empty());
        reset.insert(constants[n]);
    }
    let mut work = named_references(tail);
    for stmt in &statements[split + 1..] {
        let expr = match stmt {
            Statement::Let { value, .. } => value,
            Statement::Expr(expr) => expr,
        };
        work.extend(named_references(expr));
    }
    assert!(work.iter().all(|n| !matches!(
        n.as_str(),
        "syntax_put" | "SyntaxMemory::write" | "SyntaxMemory::read"
    )));
    // Recovery can record a diagnostic between successive lexer steps.
    // Its writes have the same preservation obligations as parser writes.
    work.push("syntax_diag".into());
    let mut seen = BTreeSet::new();
    while let Some(name) = work.pop() {
        let Some(f) = world.functions.get(&name) else {
            continue;
        };
        if !seen.insert(name.clone()) {
            continue;
        }
        let refs = named_references(f.body.as_ref().unwrap());
        for raw in &refs {
            if raw == "SyntaxMemory::write" {
                assert_eq!(name, "syntax_put");
            }
            if raw == "SyntaxMemory::read" {
                assert_eq!(name, "syntax_cell");
            }
        }
        if refs.iter().any(|r| r == "syntax_put") {
            let f = &ir.functions[&name];
            let env = Operands::new(f, &constants, &reset);
            let mut writes = 0;
            for ins in f.blocks.iter().flat_map(|b| &b.instructions) {
                if let Op::Call {
                    callee,
                    args,
                    capability: None,
                    ..
                } = &ins.op
                    && callee == "syntax_put"
                {
                    writes += 1;
                    let address = env.range(args[0].value);
                    let misses_count = address.high < count
                        || count < address.low
                        || address.residues & Range::constant(count).residues == 0;
                    let misses_fields = address.high < base
                        || address.low >= base + budget * TOKEN_COLUMNS
                        || address.residues & !Range::constant(base + owner).residues == 0;
                    assert!(
                        misses_count && misses_fields,
                        "unproved write in {name} at {:?}",
                        ins.span
                    );
                }
            }
            assert_eq!(
                writes,
                refs.iter().filter(|r| r.as_str() == "syntax_put").count()
            );
        }
        work.extend(refs);
    }
}

pub(super) fn package_constants(ir: &Program) -> BTreeMap<String, i128> {
    // The checked package is linked to a sample byte provider. Its length
    // and bytes are universally quantified inputs to the parser proofs.
    ir.functions.iter().filter_map(|(name,f)| {
        if matches!(name.as_str(), "source_len" | "source_byte") { return None }
        let [block] = f.blocks.as_slice() else { return None };
        let [instruction] = block.instructions.as_slice() else { return None };
        if let Op::Constant(Literal::Int(value)) = instruction.op
            && f.params.is_empty()
            && matches!(block.terminator, vesper::ir::Terminator::Return(v) if v == instruction.dest)
        { Some((name.clone(), value)) } else { None }
    }).collect()
}

#[test]
fn parser_preserves_the_lexed_token_columns() {
    super::on_big_stack(|| check_frame(&super::program(&super::read_front_end(), &[]).world));
}
