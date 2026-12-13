//! The input of `@vesper/check-core-typing`'s expression typing (SH2 lane
//! 7, #1179): the Rust encoder of `exprs_input` over a checked world and
//! the readers of both sides' expression types. Shared by
//! tests/self_host_check_core_typing_exprs.rs and
//! tests/self_host_check_world.rs (#2024 slice 3), which builds the same
//! stream in Vesper.
#![allow(dead_code)]

use crate::check_harness::*;
use std::collections::{BTreeMap, BTreeSet};
use vesper::ast::{
    Expr, ExprKind, Function, Item, Literal, Module, Pass, Pattern, PatternKind, Statement,
};
use vesper::check::World;

// Expression kinds (`E_*` in exprs.ves).
pub const E_OTHER: u64 = 0;
pub const E_INT: u64 = 1;
pub const E_FLOAT: u64 = 2;
pub const E_BOOL: u64 = 3;
pub const E_STRING: u64 = 4;
pub const E_NAME: u64 = 5;
pub const E_TUPLE: u64 = 6;
pub const E_STRUCT: u64 = 7;
pub const E_BLOCK: u64 = 8;
pub const E_CALL: u64 = 9;
pub const E_FIELD: u64 = 10;
pub const E_UNARY: u64 = 11;
pub const E_BINARY: u64 = 12;
pub const E_IF: u64 = 13;
pub const E_MATCH: u64 = 14;
pub const E_RETURN: u64 = 15;
pub const E_ASSIGN: u64 = 16;
pub const E_FOR: u64 = 17;
pub const E_RANGE: u64 = 18;
pub const E_LOOP: u64 = 19;
pub const E_BREAK: u64 = 20;
pub const E_CONTINUE: u64 = 21;
pub const E_HANDLE: u64 = 22;
pub const E_TRY: u64 = 23;
pub const E_CLOSURE: u64 = 24;
pub const E_ARRAY_WRITE: u64 = 25;
pub const E_WIDE_INT: u64 = 26;
pub const E_BYTE_STRING: u64 = 27;
pub const E_INDEX: u64 = 40;

// Literal pattern kinds (`LIT_*` in exprs.ves).
pub const LIT_INT: u64 = 0;
pub const LIT_FLOAT: u64 = 1;
pub const LIT_BOOL: u64 = 2;
pub const LIT_WIDE_INT: u64 = 3;
pub const LIT_TYPED_INT: u64 = 4;
pub const LIT_STRING: u64 = 5;
pub const LIT_TYPED_FLOAT: u64 = 6;
pub const LIT_BYTE_STRING: u64 = 7;

const U_CONVERT: u64 = 4;

fn unary_code(op: &str) -> u64 {
    match op {
        "!" => 1,
        "-" => 2,
        "~" => 3,
        _ if vesper::numeric::conversion(op).is_some()
            || vesper::numeric::float::float_conversion(op).is_some() =>
        {
            U_CONVERT
        }
        _ => 0,
    }
}

fn binary_code(op: &str) -> u64 {
    match op {
        "+" => 1,
        "-" => 2,
        "*" => 3,
        "/" => 4,
        "%" => 5,
        "==" => 6,
        "!=" => 7,
        "<" => 8,
        "<=" => 9,
        ">" => 10,
        ">=" => 11,
        "&&" => 12,
        "||" => 13,
        "&" => 14,
        "|" => 15,
        "^" => 16,
        "<<" => 17,
        ">>" => 18,
        "+%" => 19,
        "-%" => 20,
        "*%" => 21,
        "<<%" => 22,
        ">>%" => 23,
        "+|" => 24,
        "-|" => 25,
        "*|" => 26,
        _ => 0,
    }
}

/// An assignment operator's word: 0 for `=`, else the code of the
/// operator it combines with (`+=` is `+`'s).
fn assign_code(op: &str) -> u64 {
    op.strip_suffix('=')
        .filter(|o| !o.is_empty())
        .map_or(0, binary_code)
}

fn pass_code(p: Pass) -> u64 {
    pass_word(p)
}

/// A name and its constructor reading: (full name, qualifier + 1 or 0, or
/// u64::MAX when `World::constructor` refuses the path; short name).
fn name_words(e: &mut Enc, n: &str, out: &mut Vec<u64>) {
    out.push(e.name(n));
    let qual = if n.matches("::").count() > 1 {
        u64::MAX
    } else if let Some((q, _)) = n.rsplit_once("::") {
        e.name(q) + 1
    } else {
        0
    };
    out.push(qual);
    out.push(e.name(n.rsplit("::").next().unwrap_or(n)));
}

/// A pattern in pre-order: kind (0 wild, 1 bind + name, 2 true, 3 false,
/// 4 other literal, 5 tuple, 6 constructor), start, end, then the payload.
fn encode_pattern(e: &mut Enc, p: &Pattern, out: &mut Vec<u64>) {
    let (s, t) = (p.span.start as u64, p.span.end as u64);
    match &p.kind {
        PatternKind::Wild => out.extend([0, s, t]),
        PatternKind::Bind(n) => {
            out.extend([1, s, t]);
            out.push(e.name(n));
        }
        PatternKind::Literal(Literal::Bool(true)) => out.extend([2, s, t]),
        PatternKind::Literal(Literal::Bool(false)) => out.extend([3, s, t]),
        PatternKind::Literal(l) => {
            out.extend([4, s, t]);
            if let Some(kind) = p.integer_kind {
                out.extend([LIT_TYPED_INT, e.name(kind.name())]);
                let (negative, magnitude) = match l {
                    Literal::Int(n) => (*n < 0, n.unsigned_abs()),
                    Literal::WideInt(n) => (false, *n),
                    _ => unreachable!("typed integer pattern"),
                };
                out.extend(wide_words(negative, magnitude));
                return;
            }
            if let Some(kind) = p.float_kind {
                out.extend([LIT_TYPED_FLOAT, e.name(kind.name())]);
                return;
            }
            // The literal's type (`literal_type`), for `bind_mode`. An
            // integer past `u64::MAX` in magnitude is `LIT_WIDE_INT` with
            // its sign and magnitude words (as `E_WIDE_INT` in `encode_expr`).
            out.push(match l {
                Literal::Int(n) if fits_literal(*n) => LIT_INT,
                Literal::Float(_) => LIT_FLOAT,
                Literal::Bool(_) => LIT_BOOL,
                Literal::Int(_) | Literal::WideInt(_) => LIT_WIDE_INT,
                Literal::String(_) => LIT_STRING,
                Literal::ByteString(_) => LIT_BYTE_STRING,
            });
            if let Literal::Int(n) = l
                && fits_literal(*n)
            {
                out.extend([(*n < 0) as u64, n.unsigned_abs() as u64]);
            }
            if let Some((neg, magnitude)) = wide_magnitude(l) {
                out.extend(wide_words(neg, magnitude));
            }
        }
        PatternKind::Range { first, last } => {
            const RANGE: u64 = 7;
            out.extend([RANGE, s, t]);
            encode_pattern(e, first, out);
            encode_pattern(e, last, out);
        }
        PatternKind::Tuple(ps) => {
            out.extend([5, s, t, ps.len() as u64]);
            for p in ps {
                encode_pattern(e, p, out);
            }
        }
        PatternKind::Constructor { name, fields, .. } => {
            out.extend([6, s, t]);
            name_words(e, name, out);
            out.push(fields.len() as u64);
            for (f, p) in fields {
                out.push(e.name(f));
                encode_pattern(e, p, out);
            }
        }
    }
}

/// Whether `call` routes a call of `name` somewhere other than a
/// constructor or a world function before it looks those up.
fn special_call(w: &World, name: &str) -> bool {
    vesper::numeric::wrapping_intrinsic(name).is_some()
        || (vesper::fip::active(w)
            && matches!(name, vesper::fip::BOX_NEW | vesper::fip::BOX_NEW_IN_CALLER))
}

fn fits_literal(n: i128) -> bool {
    n.unsigned_abs() <= u64::MAX as u128
}

/// The sign and magnitude of an integer literal past `u64::MAX` in
/// magnitude (`Literal::WideInt` is above `i128::MAX`).
fn wide_magnitude(l: &Literal) -> Option<(bool, u128)> {
    match l {
        Literal::Int(n) if !fits_literal(*n) => Some((*n < 0, n.unsigned_abs())),
        Literal::WideInt(n) => Some((false, *n)),
        _ => None,
    }
}

/// A wide magnitude's words: the sign, then the low and high words.
fn wide_words(neg: bool, magnitude: u128) -> [u64; 3] {
    [
        neg as u64,
        magnitude as u64,
        (magnitude >> u64::BITS) as u64,
    ]
}

/// Whether an integer literal at `span` is an array's `len()` that
/// `arrays::lower_world` wrote after checking: the checker typed the call,
/// whose array receiver it recorded inside the span. Such a literal is
/// encoded as the call it replaced (`Src::lens`), or as `E_OTHER` (so its
/// function is skipped) when the parsed module has none there.
fn lowered_len(w: &World, span: &vesper::ast::Span) -> bool {
    w.types
        .range((span.start, span.start)..(span.start, span.end))
        .any(|(_, ty)| vesper::arrays::element(ty).is_some())
}

/// The world whose bodies are encoded, with the parsed module's `len()`
/// method calls by span: the calls `arrays::lower_world` may have
/// rewritten to their array's length after checking.
struct Src<'a> {
    world: &'a World,
    lens: BTreeMap<(usize, usize), &'a Expr>,
    /// The iterable of each parsed `for` over a place (not a range), by the
    /// loop's span: `for_sequences::desugar` lowers it to an index loop
    /// bounded by `place.len()`, which `arrays::lower_world` folds.
    for_places: BTreeMap<(usize, usize), &'a Expr>,
    /// The constant uses `arrays::lower_world` folded to their literals,
    /// by span: the checker typed each as a call of its constant.
    folded: BTreeMap<(usize, usize), Vec<&'a Expr>>,
    /// The checked initializer of each folded constant, whose body
    /// `arrays::lower_world` replaced by its literal.
    const_bodies: BTreeMap<&'a str, &'a Expr>,
    /// Whether closures are encoded (see [`encode_expr`]).
    closures: bool,
}

impl std::ops::Deref for Src<'_> {
    type Target = World;
    fn deref(&self) -> &World {
        self.world
    }
}

impl<'a> Src<'a> {
    fn new(world: &'a World, module: &'a Module, closures: bool) -> Self {
        let mut lens = BTreeMap::new();
        let mut for_places = BTreeMap::new();
        let mut folded = BTreeMap::new();
        let mut visit = |body: &'a Expr| {
            vesper::lean::visit_exprs(body, &mut |x: &'a Expr| {
                if let ExprKind::Call { callee, args, .. } = &x.kind
                    && args.is_empty()
                    && matches!(&callee.kind, ExprKind::Field(_, m) if m == ARRAY_LEN)
                {
                    lens.insert((x.span.start, x.span.end), x);
                }
                if let ExprKind::For { iter, .. } = &x.kind
                    && !matches!(iter.kind, ExprKind::Range { .. })
                {
                    for_places.insert((x.span.start, x.span.end), &**iter);
                }
                if let ExprKind::Call {
                    callee,
                    args,
                    types,
                } = &x.kind
                    && args.is_empty()
                    && types.is_empty()
                    && let ExprKind::Name(n) = &callee.kind
                    && folded_constant(world, n)
                {
                    folded
                        .entry((x.span.start, x.span.end))
                        .or_insert_with(Vec::new)
                        .push(x);
                }
            });
        };
        let mut const_bodies = BTreeMap::new();
        for item in &module.items {
            if let Item::Function(f) = item
                && let Some(body) = &f.body
                && folded_constant(world, &f.name)
            {
                const_bodies.insert(f.name.as_str(), body);
            }
        }
        for item in &module.items {
            match item {
                Item::Function(f) => f.body.iter().for_each(&mut visit),
                Item::Impl { methods, .. } => {
                    methods.iter().flat_map(|f| &f.body).for_each(&mut visit)
                }
                _ => {}
            }
        }
        Src {
            world,
            lens,
            for_places,
            folded,
            const_bodies,
            closures,
        }
    }

    /// The range of the index loop a `for` over an array place lowered to
    /// (`for_sequences::desugar`), with its bound restored as the
    /// `place.len()` call `arrays::lower_world` folded to the array's length.
    /// The checker typed that call's receiver at the place's own span, which
    /// the folded literal (at the call's fresh span) does not cover, so
    /// [`Src::lowered`] cannot find it.
    fn array_loop_range(&self, for_loop: &Expr, iter: &Expr) -> Option<Expr> {
        let ExprKind::Range {
            start,
            end,
            inclusive: false,
        } = &iter.kind
        else {
            return None;
        };
        if !matches!(end.kind, ExprKind::Literal(Literal::Int(_))) {
            return None;
        }
        let place = *self
            .for_places
            .get(&(for_loop.span.start, for_loop.span.end))?;
        // An iterable that is not a place (an array literal, a call result)
        // is bound once to a hidden `let` the bound's `len()` reads, so its
        // own expression keeps the only rows.
        vesper::check::Place::from_expr(place)?;
        self.world
            .types
            .get(&(place.span.start, place.span.end))
            .and_then(vesper::arrays::element)?;
        let len = Expr {
            kind: ExprKind::Call {
                callee: Box::new(Expr {
                    kind: ExprKind::Field(Box::new(place.clone()), ARRAY_LEN.into()),
                    span: end.span.clone(),
                }),
                types: vec![],
                args: vec![],
            },
            span: end.span.clone(),
        };
        Some(Expr {
            kind: ExprKind::Range {
                start: start.clone(),
                end: Box::new(len),
                inclusive: false,
            },
            span: iter.span.clone(),
        })
    }

    /// The call a lowered `len()` literal at `span` replaced.
    fn lowered(&self, span: &vesper::ast::Span) -> Option<&'a Expr> {
        if !lowered_len(self.world, span) {
            return None;
        }
        self.lens.get(&(span.start, span.end)).copied()
    }

    /// The constant call a folded literal `x` replaced: a call at its span
    /// of a constant whose literal it is (synthetic calls can share an
    /// empty span).
    fn folded(&self, x: &Expr) -> Option<&'a Expr> {
        let ExprKind::Literal(literal) = &x.kind else {
            return None;
        };
        let calls = self.folded.get(&(x.span.start, x.span.end))?;
        calls.iter().copied().find(|call| {
            let ExprKind::Call { callee, .. } = &call.kind else {
                return false;
            };
            let ExprKind::Name(name) = &callee.kind else {
                return false;
            };
            self.world
                .functions
                .get(name)
                .and_then(|f| f.body.as_ref())
                .is_some_and(|body| matches!(&body.kind, ExprKind::Literal(l) if l == literal))
        })
    }
}

/// Whether `name` is a scalar constant `arrays::lower_world` folded: its
/// uses became its literal, and its body is that literal.
fn folded_constant(world: &World, name: &str) -> bool {
    vesper::arrays::is_const_function(name)
        && world
            .functions
            .get(name)
            .and_then(|f| f.body.as_ref())
            .is_some_and(|body| matches!(body.kind, ExprKind::Literal(_)))
}

/// The array method `arrays::lower_world` rewrites to a constant.
const ARRAY_LEN: &str = "len";

/// An expression in pre-order: kind, start, end, then the payload. Kinds
/// the Vesper checker does not cover yet are `E_OTHER` with no payload.
fn encode_expr(w: &Src, e: &mut Enc, x: &Expr, out: &mut Vec<u64>) {
    let (s, t) = (x.span.start as u64, x.span.end as u64);
    match &x.kind {
        ExprKind::Literal(_) if let Some(call) = w.folded(x) => {
            encode_expr(w, e, call, out);
        }
        ExprKind::Literal(Literal::Int(_)) if let Some(call) = w.lowered(&x.span) => {
            encode_expr(w, e, call, out);
        }
        ExprKind::Literal(Literal::Int(n)) if fits_literal(*n) && !lowered_len(w, &x.span) => {
            out.extend([E_INT, s, t, (*n < 0) as u64, n.unsigned_abs() as u64]);
        }
        ExprKind::Literal(l) if let Some((neg, magnitude)) = wide_magnitude(l) => {
            out.extend([E_WIDE_INT, s, t]);
            out.extend(wide_words(neg, magnitude));
        }
        ExprKind::Literal(Literal::Float(_)) => out.extend([E_FLOAT, s, t]),
        ExprKind::Literal(Literal::Bool(b)) => out.extend([E_BOOL, s, t, *b as u64]),
        ExprKind::Literal(Literal::String(_)) => out.extend([E_STRING, s, t]),
        ExprKind::Literal(Literal::ByteString(_)) => out.extend([E_BYTE_STRING, s, t]),
        ExprKind::Name(n) => {
            out.extend([E_NAME, s, t]);
            name_words(e, n, out);
        }
        ExprKind::Tuple(es) => {
            out.extend([E_TUPLE, s, t, es.len() as u64]);
            for x in es {
                encode_expr(w, e, x, out);
            }
        }
        ExprKind::Struct { name, fields } => {
            out.extend([E_STRUCT, s, t]);
            name_words(e, name, out);
            out.push(fields.len() as u64);
            for (f, x) in fields {
                out.push(e.name(f));
                encode_expr(w, e, x, out);
            }
        }
        ExprKind::Block { statements, tail } => {
            out.extend([E_BLOCK, s, t, statements.len() as u64]);
            for st in statements {
                match st {
                    Statement::Let {
                        pat,
                        ty,
                        value,
                        mutable,
                    } => {
                        out.push(0);
                        encode_pattern(e, pat, out);
                        out.push(e.ty(ty));
                        out.push(*mutable as u64);
                        encode_expr(w, e, value, out);
                    }
                    Statement::Expr(x) => {
                        out.push(1);
                        encode_expr(w, e, x, out);
                    }
                }
            }
            out.push(tail.is_some() as u64);
            if let Some(x) = tail {
                encode_expr(w, e, x, out);
            }
        }
        ExprKind::Call {
            callee,
            types,
            args,
        } => {
            out.extend([E_CALL, s, t]);
            let special = matches!(&callee.kind, ExprKind::Name(n) if special_call(w, n));
            out.push(special as u64);
            encode_expr(w, e, callee, out);
            out.push(types.len() as u64);
            for ty in types {
                out.push(e.ty(ty));
            }
            out.push(args.len() as u64);
            for a in args {
                out.push(pass_code(a.pass));
                out.push(a.explicit as u64);
                encode_expr(w, e, &a.expr, out);
            }
        }
        ExprKind::Field(base, f) => {
            out.extend([E_FIELD, s, t]);
            out.push(e.name(f));
            encode_expr(w, e, base, out);
        }
        ExprKind::Unary(op, v) if unary_code(op) != 0 => {
            let code = unary_code(op);
            out.extend([E_UNARY, s, t, code]);
            if code == U_CONVERT {
                out.push(e.name(op));
            }
            encode_expr(w, e, v, out);
        }
        ExprKind::Binary(op, l, r) if binary_code(op) != 0 => {
            out.extend([E_BINARY, s, t, binary_code(op)]);
            encode_expr(w, e, l, out);
            encode_expr(w, e, r, out);
        }
        ExprKind::If {
            condition,
            then,
            otherwise,
        } => {
            out.extend([E_IF, s, t]);
            encode_expr(w, e, condition, out);
            encode_expr(w, e, then, out);
            out.push(otherwise.is_some() as u64);
            if let Some(x) = otherwise {
                encode_expr(w, e, x, out);
            }
        }
        ExprKind::Assign(op, place, value) if !op.starts_with(vesper::arrays::WRITE_PREFIX) => {
            out.extend([E_ASSIGN, s, t, assign_code(op)]);
            encode_expr(w, e, place, out);
            encode_expr(w, e, value, out);
        }
        // An element write `a[i] op= v` or `a.set(i, v)`, lowered to
        // `Assign("[]op", a, (i, v))`: the operator's `assign_code`, the array,
        // the operand pair.
        ExprKind::Assign(op, array, operands) => {
            let op = op.strip_prefix(vesper::arrays::WRITE_PREFIX).unwrap_or(op);
            out.extend([E_ARRAY_WRITE, s, t, assign_code(op)]);
            encode_expr(w, e, array, out);
            encode_expr(w, e, operands, out);
        }
        ExprKind::For { pat, iter, body } => {
            out.extend([E_FOR, s, t]);
            encode_pattern(e, pat, out);
            match w.array_loop_range(x, iter) {
                Some(range) => encode_expr(w, e, &range, out),
                None => encode_expr(w, e, iter, out),
            }
            encode_expr(w, e, body, out);
        }
        ExprKind::Range {
            start,
            end,
            inclusive,
        } => {
            out.extend([E_RANGE, s, t, *inclusive as u64]);
            encode_expr(w, e, start, out);
            encode_expr(w, e, end, out);
        }
        ExprKind::Loop(body) => {
            out.extend([E_LOOP, s, t]);
            encode_expr(w, e, body, out);
        }
        ExprKind::Break(value) => {
            out.extend([E_BREAK, s, t, value.is_some() as u64]);
            if let Some(x) = value {
                encode_expr(w, e, x, out);
            }
        }
        ExprKind::Continue => out.extend([E_CONTINUE, s, t]),
        ExprKind::Handle {
            effect,
            state,
            body,
            ret,
            ops,
        } => {
            out.extend([E_HANDLE, s, t]);
            out.push(e.name(&effect.name));
            out.push(effect.args.len() as u64);
            for a in &effect.args {
                out.push(e.ty(a));
            }
            // The handler's inferred effects (its continuation's row), as
            // the row of an empty function type + 1; 0 before inference.
            out.push(
                w.handler_effects
                    .get(&(x.span.start, x.span.end))
                    .map_or(0, |effects| {
                        e.ty(&vesper::ast::Type::Function {
                            params: vec![],
                            result: Box::new(vesper::ast::Type::unit()),
                            effects: effects.clone(),
                            mode: vesper::ast::Mode::Copy,
                        }) + 1
                    }),
            );
            out.push(e.opt_name(&effect.label));
            out.push(state.is_some() as u64);
            if let Some((p, value)) = state {
                encode_pattern(e, p, out);
                encode_expr(w, e, value, out);
            }
            encode_expr(w, e, body, out);
            out.push(1 + ops.len() as u64);
            for c in std::iter::once(ret.as_ref()).chain(ops) {
                out.push(e.name(&c.name));
                out.push(c.pats.len() as u64);
                for p in &c.pats {
                    encode_pattern(e, p, out);
                }
                encode_expr(w, e, &c.body, out);
            }
        }
        // A closure infers its effect row from its body, which needs the
        // checked world's partial and overflow operations: before
        // inference (no inferred results yet) it is not encoded, unless the
        // world is `World::collect`'s (`collected_exprs_input`: core typing
        // finds the operations itself, as over @vesper/check-world's input).
        ExprKind::Closure {
            params,
            mode,
            result,
            effects,
            infer_effects,
            body,
        } if w.closures || !w.function_results.is_empty() => {
            out.extend([E_CLOSURE, s, t, params.len() as u64]);
            for p in params {
                out.push(pass_code(p.pass));
                out.push(e.name(&p.name));
                out.push(e.ty(&p.ty));
                out.push(p.projections.len() as u64);
                out.extend([p.span.start as u64, p.span.end as u64]);
            }
            out.push(mode.map_or(0, |m| mode_word(m) + 1));
            out.push(e.ty(result));
            out.push(effects.instances.len() as u64);
            for inst in &effects.instances {
                out.push(e.name(&inst.name));
                out.push(e.opt_name(&inst.label));
                out.push(inst.args.len() as u64);
                for a in &inst.args {
                    out.push(e.ty(a));
                }
            }
            out.push(e.opt_name(&effects.tail));
            out.push(*infer_effects as u64);
            // The names the body may capture (`free_names`, less the
            // parameters).
            let mut free = vesper::check::free_names(body);
            for p in params {
                free.remove(&p.name);
            }
            out.push(free.len() as u64);
            for n in &free {
                out.push(e.name(n));
            }
            encode_expr(w, e, body, out);
        }
        ExprKind::Try(value) => {
            out.extend([E_TRY, s, t]);
            encode_expr(w, e, value, out);
        }
        ExprKind::Return(value) => {
            out.extend([E_RETURN, s, t, value.is_some() as u64]);
            if let Some(x) = value {
                encode_expr(w, e, x, out);
            }
        }
        ExprKind::Match { value, arms } => {
            out.extend([E_MATCH, s, t]);
            encode_expr(w, e, value, out);
            out.push(arms.len() as u64);
            for (p, x) in arms {
                encode_pattern(e, p, out);
                encode_expr(w, e, x, out);
            }
        }
        ExprKind::Index(base, index) => {
            out.extend([E_INDEX, s, t]);
            encode_expr(w, e, base, out);
            match &index.kind {
                ExprKind::Binary(op, lo, hi) if op == ".." => {
                    out.push(1);
                    encode_expr(w, e, lo, out);
                    encode_expr(w, e, hi, out);
                }
                _ => {
                    out.push(0);
                    encode_expr(w, e, index, out);
                }
            }
        }
        _ => out.extend([E_OTHER, s, t]),
    }
}

/// The functions the differential checks: those with a body whose span no
/// other function shares (generated preludes reuse spans).
pub fn checked_functions(w: &World) -> Vec<&Function> {
    let mut spans: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    for f in w.functions.values() {
        *spans.entry((f.span.start, f.span.end)).or_default() += 1;
    }
    w.functions
        .values()
        .filter(|f| {
            f.body.is_some() && f.span.start < f.span.end && spans[&(f.span.start, f.span.end)] == 1
        })
        .collect()
}

/// The spans several functions share, which [`checked_functions`] leaves
/// out. An inline generator's lifted constructor and frame methods all take
/// the span of the `gen` expression, inside the function that holds it.
fn shared_spans(w: &World) -> Vec<(usize, usize)> {
    let mut spans: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    for f in w.functions.values() {
        *spans.entry((f.span.start, f.span.end)).or_default() += 1;
    }
    spans
        .into_iter()
        .filter(|&((s, t), n)| n > 1 && s < t)
        .map(|(span, _)| span)
        .collect()
}

/// Whether the expression at `s..t` lies strictly inside a span that
/// functions the differential leaves out share: those functions recorded
/// it, not the checked function around them. The `gen` expression's own
/// span is the enclosing function's call of the constructor.
fn inside_shared(shared: &[(usize, usize)], s: usize, t: usize) -> bool {
    shared
        .iter()
        .any(|&(a, b)| a <= s && t <= b && (s, t) != (a, b))
}

/// The function table (every world function, in name order: name,
/// generics, parameters, result, effects, the inferred result) and the
/// method names the module's traits declare, and the checked functions'
/// bodies.
pub fn exprs_input(w: &World, module: &Module) -> Vec<u8> {
    exprs_input_with(w, module, false)
}

/// [`exprs_input`] of `World::collect`'s world, closures encoded.
#[allow(dead_code)]
pub fn collected_exprs_input(w: &World, module: &Module) -> Vec<u8> {
    exprs_input_with(w, module, true)
}

fn exprs_input_with(w: &World, module: &Module, closures: bool) -> Vec<u8> {
    let src = Src::new(w, module, closures);
    encode(w, |e, tail| {
        tail.push(w.functions.len() as u64);
        for f in w.functions.values() {
            tail.push(e.name(&f.name));
            tail.push(f.generics.len() as u64);
            for g in &f.generics {
                tail.push(e.name(&g.name));
                tail.push(mode_word(g.bound));
                tail.push(g.row as u64);
            }
            tail.push(f.params.len() as u64);
            for p in &f.params {
                tail.push(pass_code(p.pass));
                tail.push(e.name(&p.name));
                tail.push(e.ty(&p.ty));
                tail.push(p.projections.len() as u64);
                tail.extend([p.span.start as u64, p.span.end as u64]);
            }
            tail.push(e.ty(&f.result));
            let effectful = !f.effects.instances.is_empty() || f.effects.tail.is_some();
            tail.push(effectful as u64);
            tail.push(f.effects.instances.len() as u64);
            for inst in &f.effects.instances {
                tail.push(e.name(&inst.name));
                tail.push(e.opt_name(&inst.label));
                tail.push(inst.args.len() as u64);
                for a in &inst.args {
                    tail.push(e.ty(a));
                }
            }
            tail.push(e.opt_name(&f.effects.tail));
            let result = w.function_results.get(&f.name).unwrap_or(&f.result);
            tail.push(e.ty(result));
        }
        // Effect declarations: generics, then each operation's signature
        // under its `Eff::op` name.
        tail.push(w.effects.len() as u64);
        for (name, decl) in &w.effects {
            tail.push(e.name(name));
            tail.push(decl.generics.len() as u64);
            for g in &decl.generics {
                tail.push(e.name(&g.name));
                tail.push(mode_word(g.bound));
                tail.push(g.row as u64);
            }
            tail.push(decl.ops.len() as u64);
            for op in &decl.ops {
                tail.push(e.name(&format!("{name}::{}", op.name)));
                tail.push(op.generics.len() as u64);
                for g in &op.generics {
                    tail.push(e.name(&g.name));
                    tail.push(mode_word(g.bound));
                    tail.push(g.row as u64);
                }
                tail.push(op.params.len() as u64);
                for p in &op.params {
                    tail.push(pass_code(p.pass));
                    tail.push(e.name(&p.name));
                    tail.push(e.ty(&p.ty));
                    tail.push(p.projections.len() as u64);
                    tail.extend([p.span.start as u64, p.span.end as u64]);
                }
                tail.push(e.ty(&op.result));
            }
        }
        let methods: BTreeSet<&str> = module
            .items
            .iter()
            .filter_map(|item| match item {
                Item::Trait(t) => Some(t.methods.iter().map(|m| m.name.as_str())),
                _ => None,
            })
            .flatten()
            .collect();
        tail.push(methods.len() as u64);
        for m in methods {
            tail.push(e.name(m));
        }
        let fs = checked_functions(w);
        tail.push(fs.len() as u64);
        for f in fs {
            tail.push(e.name(&f.name));
            tail.extend([f.span.start as u64, f.span.end as u64]);
            let body = src.const_bodies.get(f.name.as_str()).copied();
            encode_expr(
                &src,
                e,
                body.unwrap_or_else(|| f.body.as_ref().unwrap()),
                tail,
            );
        }
    })
}

/// Rust's side for the functions Vesper checked: every recorded expression
/// type inside the function's span, sorted by span, but for those inside a
/// span the left-out functions share (`inside_shared`).
pub fn rust_types(w: &World, checked: &[(usize, usize)]) -> String {
    let mut out = String::new();
    let shared = shared_spans(w);
    for &(a, b) in checked {
        out.push_str(&format!("F {a} {b}\n"));
        for ((s, t), ty) in w.types.range((a, 0)..) {
            if s > b {
                break;
            }
            if t <= b && !inside_shared(&shared, s, t) {
                out.push_str(&format!("T {s} {t} {ty:?}\n"));
            }
        }
    }
    out
}

/// Each checked function's span and the `R type` result Vesper wrote for
/// it (`Checker::results`).
pub fn vesper_results(text: &str) -> Vec<((usize, usize), String)> {
    let mut out = vec![];
    let mut current = None;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("F ") {
            let mut parts = rest.split(' ').map(|p| p.parse::<usize>().unwrap());
            current = Some((parts.next().unwrap(), parts.next().unwrap()));
        } else if let Some(ty) = line.strip_prefix("R ") {
            out.push((current.take().unwrap(), ty.to_string()));
        }
    }
    out
}

/// The Rust checker's result for each function span in `spans`
/// (`World::function_results`, keyed by the function's span), as `vesper_results` writes it.
pub fn rust_results(w: &World, spans: &[(usize, usize)]) -> Vec<((usize, usize), String)> {
    let by_span: BTreeMap<(usize, usize), &String> = w
        .functions
        .iter()
        .map(|(name, f)| ((f.span.start, f.span.end), name))
        .collect();
    spans
        .iter()
        .map(|span| {
            let ty = by_span
                .get(span)
                .and_then(|name| w.function_results.get(*name))
                .map_or_else(|| "none".to_string(), |t| format!("{t:?}"));
            (*span, ty)
        })
        .collect()
}

/// Vesper's `H start end type` rows: each handler's inferred effects, as
/// the empty function type that carries them.
pub fn vesper_handler_effects(text: &str) -> Vec<((usize, usize), String)> {
    text.lines()
        .filter_map(|line| line.strip_prefix("H "))
        .map(|rest| {
            let parts: Vec<&str> = rest.splitn(3, ' ').collect();
            let num = |i: usize| parts[i].parse::<usize>().unwrap();
            ((num(0), num(1)), parts[2].to_string())
        })
        .collect()
}

/// The Rust checker's effects for each handler span in `spans`
/// (`World::handler_effects`), as `vesper_handler_effects` writes them.
pub fn rust_handler_effects(w: &World, spans: &[(usize, usize)]) -> Vec<((usize, usize), String)> {
    spans
        .iter()
        .map(|span| {
            let ty = w.handler_effects.get(span).map_or_else(
                || "none".to_string(),
                |effects| {
                    format!(
                        "{:?}",
                        vesper::ast::Type::Function {
                            params: vec![],
                            result: Box::new(vesper::ast::Type::unit()),
                            effects: effects.clone(),
                            mode: vesper::ast::Mode::Copy,
                        }
                    )
                },
            );
            (*span, ty)
        })
        .collect()
}

/// The row prefixes of a checked function's operations that may raise
/// `Fail[RuntimeError]` (`world.partial_ops`) and `Fail[ArithOverflow]`
/// (`world.overflow_ops`).
pub const PARTIAL_ROW: &str = "P";
pub const OVERFLOW_ROW: &str = "O";

/// One failing operation: its row prefix and span.
pub type FailureOp = (&'static str, (usize, usize));

/// Each checked function's span and the `P start end` and `O start end`
/// rows Vesper wrote for it.
pub fn vesper_failure_ops(text: &str) -> Vec<((usize, usize), BTreeSet<FailureOp>)> {
    let mut out: Vec<((usize, usize), BTreeSet<FailureOp>)> = vec![];
    for line in text.lines() {
        let parts: Vec<&str> = line.split(' ').collect();
        let num = |i: usize| parts[i].parse::<usize>().unwrap();
        match parts[0] {
            "F" => out.push(((num(1), num(2)), BTreeSet::new())),
            PARTIAL_ROW | OVERFLOW_ROW => {
                let tag = if parts[0] == PARTIAL_ROW {
                    PARTIAL_ROW
                } else {
                    OVERFLOW_ROW
                };
                out.last_mut()
                    .expect("a failing operation follows its function")
                    .1
                    .insert((tag, (num(1), num(2))));
            }
            _ => {}
        }
    }
    out
}

/// The Rust checker's failing operations inside the function span `(a, b)`
/// (`World::partial_ops` and `World::overflow_ops`), as
/// `vesper_failure_ops` reads them.
pub fn rust_failure_ops(w: &World, (a, b): (usize, usize)) -> BTreeSet<FailureOp> {
    let inside = |&&(s, t): &&(usize, usize)| (a..=b).contains(&s) && t <= b;
    let partial = w.partial_ops.iter().filter(inside);
    let overflow = w.overflow_ops.iter().filter(inside);
    partial
        .map(|span| (PARTIAL_ROW, *span))
        .chain(overflow.map(|span| (OVERFLOW_ROW, *span)))
        .collect()
}

/// A diagnostic's related label (`L start end label`) and help (`N help`)
/// rows of core typing's text (report.ves).
pub const RELATED_ROW: &str = "L";
pub const HELP_ROW: &str = "N";

/// A checked function's call instantiation (`K start end` then a tab
/// before each variable's name and its type, calls.rs of core typing).
pub const CALL_ROW: &str = "K";

/// One call's instantiation: the span and the (name, type) pairs sorted by
/// name, as `World::calls` keeps them.
pub type CallRow = ((usize, usize), Vec<(String, String)>);

/// The `K` rows of Vesper's text, sorted by span (a later row for a span
/// replaces an earlier one, as `calls.insert` does).
pub fn vesper_calls(text: &str) -> Vec<CallRow> {
    let mut rows: BTreeMap<(usize, usize), Vec<(String, String)>> = BTreeMap::new();
    for line in text.lines() {
        let Some(rest) = line.strip_prefix("K ") else {
            continue;
        };
        let mut fields = rest.split('\t');
        let span: Vec<usize> = fields
            .next()
            .unwrap()
            .split(' ')
            .map(|n| n.parse().unwrap())
            .collect();
        let rest: Vec<&str> = fields.collect();
        let mut vars: Vec<(String, String)> = rest
            .chunks(2)
            .map(|p| (p[0].to_string(), p[1].to_string()))
            .collect();
        vars.sort();
        rows.insert((span[0], span[1]), vars);
    }
    rows.into_iter().collect()
}

/// Rust's `World::calls` rows inside the checked functions' spans (but for
/// those inside a span the left-out functions share), as
/// `vesper_calls` reads them.
pub fn rust_calls(w: &World, checked: &[(usize, usize)]) -> Vec<CallRow> {
    let mut out: BTreeMap<(usize, usize), Vec<(String, String)>> = BTreeMap::new();
    let shared = shared_spans(w);
    for &(a, b) in checked {
        for ((s, t), vars) in w.calls.range((a, 0)..) {
            if s > b {
                break;
            }
            if t <= b && !inside_shared(&shared, s, t) {
                out.insert(
                    (s, t),
                    vars.iter()
                        .map(|(n, ty)| (n.clone(), format!("{ty:?}")))
                        .collect(),
                );
            }
        }
    }
    out.into_iter().collect()
}

/// An effect requirement core typing does not follow to its diagnostics
/// (`U effect`, unhandled.ves).
pub const UNHANDLED_ROW: &str = "U";

/// Where a `let` with a written annotation is typed (`A start end`, the
/// value's span, report.ves): the place its annotation's rows go.
pub const ANNOTATION_ROW: &str = "A";

/// Vesper's text: `F start end` then `T start end type` rows in insertion
/// order (a later row for a span replaces an earlier one, as
/// `types.insert` does), `S start end` for a skipped function and `D code
/// start end message` per diagnostic. Returns the sorted text and the checked
/// functions' spans.
pub fn vesper_types(text: &str) -> (String, Vec<(usize, usize)>, usize) {
    let mut out = String::new();
    let mut checked = vec![];
    let mut skipped = 0;
    let mut rows: BTreeMap<(usize, usize), String> = BTreeMap::new();
    let mut current: Option<(usize, usize)> = None;
    let flush = |out: &mut String, cur: Option<(usize, usize)>, rows: &mut BTreeMap<_, _>| {
        if let Some((a, b)) = cur {
            out.push_str(&format!("F {a} {b}\n"));
            // Only rows inside the function's span, as `rust_types` reads
            // them: sugar-lowered code keeps its prelude spans.
            for ((s, t), ty) in std::mem::take(rows) {
                if (a..=b).contains(&s) && t <= b {
                    out.push_str(&format!("T {s} {t} {ty}\n"));
                }
            }
        }
    };
    for line in text.lines() {
        let parts: Vec<&str> = line.splitn(4, ' ').collect();
        let num = |i: usize| parts[i].parse::<usize>().unwrap();
        match parts[0] {
            "F" => {
                flush(&mut out, current.take(), &mut rows);
                current = Some((num(1), num(2)));
                checked.push((num(1), num(2)));
            }
            "T" => {
                rows.insert((num(1), num(2)), parts[3].to_string());
            }
            "S" => skipped += 1,
            "D" => out.push_str(&format!("{line}\n")),
            // A checked function's result (`vesper_results`), a handler's
            // effects (`vesper_handler_effects`), its failing operations
            // (`vesper_failure_ops`), a diagnostic's related labels and
            // help (report.ves), and an effect requirement left to Rust
            // (unhandled.ves), and where an annotated `let` is typed.
            "R" | "H" | CALL_ROW | PARTIAL_ROW | OVERFLOW_ROW | RELATED_ROW | HELP_ROW
            | UNHANDLED_ROW | ANNOTATION_ROW => {}
            _ => panic!("unexpected line {line}"),
        }
    }
    flush(&mut out, current.take(), &mut rows);
    (out, checked, skipped)
}
