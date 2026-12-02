//! Discharge the lexer hypothesis of same_significant_at_start in the Lean
//! declaration-traversal proof. The input byte provider, scanner lengths and
//! branch decisions may be arbitrary. Only normal returns produce a token.
use std::collections::BTreeMap;
use vesper::{
    ast::{Expr, ExprKind, Pass, Statement, pattern_names},
    check::World,
    ir::lower_world,
    lean::visit_exprs,
};

// For a proved callee, Some(n) means the token's start is argument n.
// None denotes an aborting callee with no normal token result.
fn preserves_start(expr: &Expr, origin: &str, callees: &BTreeMap<&str, Option<usize>>) -> bool {
    let unshadowed = |pattern| {
        pattern_names(pattern)
            .iter()
            .all(|name| name != origin && !callees.contains_key(name.as_str()))
    };
    let is_origin = |expr: &Expr| matches!(&expr.kind, ExprKind::Name(name) if name == origin);
    match &expr.kind {
        ExprKind::Block { statements, tail } => {
            statements.iter().all(|s| match s {
                Statement::Let { pat, .. } => unshadowed(pat),
                Statement::Expr(_) => true,
            }) && tail
                .as_ref()
                .is_some_and(|e| preserves_start(e, origin, callees))
        }
        ExprKind::If {
            then,
            otherwise: Some(other),
            ..
        } => preserves_start(then, origin, callees) && preserves_start(other, origin, callees),
        ExprKind::Match { arms, .. } => arms
            .iter()
            .all(|(pat, e)| unshadowed(pat) && preserves_start(e, origin, callees)),
        ExprKind::Struct { name, fields } if name == "Tok" => fields
            .iter()
            .any(|(field, value)| field == "start" && is_origin(value)),
        ExprKind::Call { callee, args, .. } => {
            let ExprKind::Name(name) = &callee.kind else {
                return false;
            };
            match callees.get(name.as_str()) {
                Some(Some(n)) => args.get(*n).is_some_and(|arg| is_origin(&arg.expr)),
                Some(None) => true,
                None => false,
            }
        }
        _ => false,
    }
}

fn check_token_builders(world: &World) -> Result<(), &'static str> {
    let ir = lower_world(world);
    if !super::normal_returns(&ir.functions["fail_tok"], &BTreeMap::new()).is_empty() {
        return Err("fail_tok");
    }
    let mut callees = BTreeMap::from([("fail_tok", None)]);
    for (name, origin) in [
        ("tok", "start"),
        ("integer_token", "start"),
        ("number", "i"),
        ("character_token", "start"),
        ("punct", "i"),
        ("lex_at", "i"),
    ] {
        let f = &world.functions[name];
        let n = f.params.iter().position(|p| p.name == origin).unwrap();
        assert_eq!(f.params[n].pass, Pass::In, "{name}: mutable origin");
        assert!(
            f.params
                .iter()
                .all(|p| !callees.contains_key(p.name.as_str()))
        );
        let body = f.body.as_ref().unwrap();
        // In particular, inspect conditions, initializers, call arguments
        // and handler bodies for function exits bypassing a checked tail.
        let mut early_return = false;
        visit_exprs(body, &mut |e| {
            early_return |= matches!(e.kind, ExprKind::Return(_))
        });
        if early_return || !preserves_start(body, origin, &callees) {
            return Err(name);
        }
        callees.insert(name, Some(n));
    }
    Ok(())
}

#[test]
fn every_normal_lexer_return_starts_at_its_input_cursor() {
    super::super::on_stack(|| {
        let compiler = super::super::checker();
        check_token_builders(&super::super::world(&compiler, "")).unwrap();
    });
}

#[test]
fn lexer_origin_proof_rejects_changed_returns() {
    super::super::on_stack(|| {
        let compiler = super::super::checker();
        let supply = super::super::source_module(&[]);
        for (original, changed, callee) in [
            (
                "Tok { kind: kind, start: start, end: end }",
                "Tok { kind: kind, start: end, end: end }",
                "tok",
            ),
            (
                "tok(int_kind(), start, digits_end)",
                "tok(int_kind(), digits_end, digits_end)",
                "integer_token",
            ),
            (
                "let end = integer_suffix_end(digits_end);",
                "if digits_end == start { return tok(int_kind(), 0, digits_end); }\n    let end = integer_suffix_end(digits_end);",
                "integer_token",
            ),
            (
                "let r: Result[Tok, Diag] = Err(d);\n    r?",
                "Tok { kind: 0, start: 0, end: 0 }",
                "fail_tok",
            ),
        ] {
            assert_eq!(compiler.source.matches(original).count(), 1, "{original}");
            let mutant = compiler.source.replacen(original, changed, 1) + &supply;
            let world = super::super::checked(&mutant);
            assert_eq!(check_token_builders(&world), Err(callee), "{changed}");
        }
    });
}
