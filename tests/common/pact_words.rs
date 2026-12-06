//! The word stream of the trait declaration pass (self-hosting SH2 lane 13,
//! #1185): `pact_frontend`'s declaration pass from `@vesper/check-pact`.
//!
//! [`declaration_input`] encodes the module the pass collects from (after
//! the function-object, `dyn` and builtin-trait lowerings) and the world of
//! its module without trait declarations, in the format of
//! `@vesper/check-data`'s `read_ctx` followed by the declaration section
//! (`read_decls` in `packages/vesper-check-pact/src/decl.ves`).
//! [`decode_declaration_text`] reads the answer (one `CODE START END
//! MESSAGE` line per diagnostic) back into Rust diagnostics.
//!
//! The hybrid build (crates/vesper-hybrid/src/hybrid.rs) includes this file
//! beside `check_words.rs`, and so does tests/self_host_check_pact.rs, which
//! checks the pass against Rust over the corpus, the checker's trait tests
//! and their mutants.
#![allow(dead_code)]

use super::check_words::{Enc, Words, decode_type_table, encodable_with, mode_word, pass_word};
use vesper::ast::{ConformanceKind, Diagnostic, Function, Generic, Item, Module, TraitRef, Type};
use vesper::check::World;

pub fn span(t: &mut Vec<u64>, s: &std::ops::Range<usize>) {
    t.extend([s.start as u64, s.end as u64]);
}

pub fn generics(e: &mut Enc, t: &mut Vec<u64>, gs: &[Generic]) {
    t.push(gs.len() as u64);
    for g in gs {
        t.push(e.name(&g.name));
        t.push(mode_word(g.bound));
        t.push(g.row as u64);
    }
}

pub fn trait_ref(e: &mut Enc, t: &mut Vec<u64>, r: &TraitRef) {
    t.push(e.opt_name(&r.package));
    t.push(e.name(&r.name));
    t.push(r.args.len() as u64);
    for a in &r.args {
        t.push(e.ty(a));
    }
    span(t, &r.span);
}

/// A signature; effect operations and trait methods have no body, and a
/// conformance method's body is not read by the pass.
pub fn signature(e: &mut Enc, t: &mut Vec<u64>, f: &Function) {
    t.push(e.name(&f.name));
    span(t, &f.span);
    generics(e, t, &f.generics);
    t.push(f.params.len() as u64);
    for p in &f.params {
        t.push(e.name(&p.name));
        t.push(pass_word(p.pass));
        t.push(p.projections.len() as u64);
        for list in &p.projections {
            t.push(list.len() as u64);
            for n in list {
                t.push(e.name(n));
            }
        }
        t.push(e.ty(&p.ty));
        span(t, &p.span);
    }
    t.push(e.ty(&f.result));
    t.push(e.ty(&Type::Row(f.effects.clone())));
}

/// The declaration section (`read_decls` in decl.ves).
pub fn encode_traits(e: &mut Enc, t: &mut Vec<u64>, m: &Module) {
    let traits: Vec<_> = m
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Trait(t) => Some(t),
            _ => None,
        })
        .collect();
    t.push(traits.len() as u64);
    for tr in traits {
        t.push(e.name(&tr.name));
        span(t, &tr.span);
        generics(e, t, &tr.generics);
        t.push(tr.assoc.len() as u64);
        for a in &tr.assoc {
            t.push(e.name(&a.name));
            t.push(mode_word(a.bound));
            span(t, &a.span);
        }
        t.push(tr.methods.len() as u64);
        for f in &tr.methods {
            signature(e, t, f);
        }
    }
}

fn encode_declarations(e: &mut Enc, t: &mut Vec<u64>, m: &Module, base: &World, identity: &str) {
    t.push(e.name(identity));
    t.push(base.functions.len() as u64);
    for (name, f) in &base.functions {
        t.push(e.name(name));
        generics(e, t, &f.generics);
    }
    encode_traits(e, t, m);
    let confs: Vec<_> = m
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Conformance(c) => Some(c),
            _ => None,
        })
        .collect();
    t.push(confs.len() as u64);
    for c in confs {
        match &c.kind {
            ConformanceKind::Canonical => t.extend([0, e.name("")]),
            ConformanceKind::Model { name, .. } => t.extend([1, e.name(name)]),
        }
        generics(e, t, &c.generics);
        trait_ref(e, t, &c.trait_ref);
        t.push(e.ty(&c.self_ty));
        t.push(c.where_clauses.len() as u64);
        for w in &c.where_clauses {
            t.push(e.ty(&w.ty));
            trait_ref(e, t, &w.trait_ref);
        }
        t.push(c.assoc.len() as u64);
        for a in &c.assoc {
            t.push(e.name(&a.name));
            t.push(e.ty(&a.ty));
            span(t, &a.span);
        }
        t.push(c.methods.len() as u64);
        for f in &c.methods {
            signature(e, t, f);
        }
        span(t, &c.span);
    }
    t.push(m.model_uses.len() as u64);
    for u in &m.model_uses {
        t.push(e.name(&u.model));
        span(t, &u.span);
    }
    t.push(m.trait_bounds.len() as u64);
    for b in &m.trait_bounds {
        t.push(e.name(&b.param));
        trait_ref(e, t, &b.trait_ref);
        span(t, &b.span);
        t.push(e.name(&b.owner));
    }
    let items: Vec<_> = m
        .items
        .iter()
        .filter(|i| matches!(i, Item::Adt(_) | Item::Effect(_)))
        .collect();
    t.push(items.len() as u64);
    for i in items {
        match i {
            Item::Adt(a) => {
                t.push(1);
                t.push(e.name(&a.name));
                span(t, &a.span);
                let fields: Vec<_> = a.variants.iter().flat_map(|v| &v.fields).collect();
                t.push(fields.len() as u64);
                for f in fields {
                    t.push(e.ty(&f.ty));
                }
            }
            Item::Effect(d) => {
                t.push(0);
                t.push(e.name(&d.name));
                span(t, &d.span);
                t.push(d.ops.len() as u64);
                for f in &d.ops {
                    assert!(f.body.is_none(), "effect operation with a body");
                    signature(e, t, f);
                }
            }
            _ => unreachable!(),
        }
    }
}

/// The pass's input for `m` (the prepared module), `base` (the world of
/// `m` without trait declarations) and the package identity as `DefPath`
/// prints it, or `None` when a literal does not fit the decoder (a sign and
/// a 64-bit magnitude).
pub fn declaration_input(m: &Module, base: &World, identity: &str) -> Option<Vec<u8>> {
    let mut e = Enc::default();
    let w = e.world(base);
    let mut t = vec![];
    encode_declarations(&mut e, &mut t, m, base, identity);
    if !e.type_list.iter().all(|ty| encodable_with(ty, true)) {
        return None;
    }
    Some(e.finish(&w, &t))
}

/// The diagnostics of the pass's text answer: one `CODE START END MESSAGE`
/// line each (the pass attaches no help or labels).
pub fn decode_declaration_text(text: &str) -> Vec<Diagnostic> {
    text.lines()
        .map(|l| {
            let mut parts = l.splitn(4, ' ');
            let code = parts.next().unwrap_or("");
            let start = parts.next().and_then(|x| x.parse().ok()).unwrap_or(0);
            let end = parts.next().and_then(|x| x.parse().ok()).unwrap_or(0);
            let message = parts.next().unwrap_or("");
            Diagnostic::new(code, message, start..end)
        })
        .collect()
}

/// [`decode_declaration_text`] of the packed text `pass_words` returns
/// (a byte length, then the bytes eight per word).
pub fn decode_declarations(words: &[u64]) -> Vec<Diagnostic> {
    decode_declaration_text(&Words::new(words).text())
}

/// Trailing metadata after `encode_declarations` for `session_open` (SH2 lane 13 part 2b).
#[allow(clippy::too_many_arguments)]
pub fn encode_session_meta(
    e: &mut Enc,
    t: &mut Vec<u64>,
    m: &Module,
    base: &World,
    prelude: &World,
    pkg_name: &str,
    pkg_ver: &str,
    max_depth: u64,
    max_steps: u64,
    max_fix: u64,
    fingerprint: &str,
) {
    t.push(e.name(pkg_name));
    t.push(e.name(pkg_ver));
    t.push(max_depth);
    t.push(max_steps);
    t.push(max_fix);
    t.push(e.name(fingerprint));
    t.push(prelude.adts.len() as u64);
    for name in prelude.adts.keys() {
        t.push(e.name(name));
    }
    let mut effs: Vec<(bool, &str, &[Generic])> = vec![];
    for (name, decl) in &prelude.effects {
        effs.push((false, name.as_str(), &decl.generics));
    }
    for item in &m.items {
        if let Item::Effect(d) = item
            && base.effects.contains_key(&d.name)
        {
            effs.push((true, d.name.as_str(), &d.generics));
        }
    }
    t.push(effs.len() as u64);
    for (is_local, name, gs) in effs {
        t.push(is_local as u64);
        t.push(e.name(name));
        generics(e, t, gs);
    }
}

/// Full byte input for `session_open` / `check_pact_session`.
#[allow(clippy::too_many_arguments)]
pub fn session_input(
    m: &Module,
    base: &World,
    prelude: &World,
    pkg_name: &str,
    pkg_ver: &str,
    max_depth: u64,
    max_steps: u64,
    max_fix: u64,
    fingerprint: &str,
) -> Option<Vec<u8>> {
    let mut e = Enc::default();
    let w = e.world(base);
    let mut t = vec![];
    let id = format!("{pkg_name}@{pkg_ver}");
    encode_declarations(&mut e, &mut t, m, base, &id);
    encode_session_meta(
        &mut e,
        &mut t,
        m,
        base,
        prelude,
        pkg_name,
        pkg_ver,
        max_depth,
        max_steps,
        max_fix,
        fingerprint,
    );
    if !e.type_list.iter().all(|ty| encodable_with(ty, true)) {
        return None;
    }
    Some(e.finish(&w, &t))
}

/// A `(self_ty, trait_name, args, brand)` goal or assumption tuple in [`SessionQuery`].
pub type SessionGoal = (Type, String, Vec<(bool, Type)>, Option<String>);

/// Binary query payload consumed by `session_solve` (`QuerySpec`).
pub struct SessionQuery<'a> {
    pub env_params: &'a [Generic],
    pub assumptions: &'a [SessionGoal],
    pub scopes: &'a [Vec<String>],
    pub infer: &'a [(String, u8)],
    pub goal: SessionGoal,
}

fn push_q_goal(e: &mut Enc, t: &mut Vec<u64>, g: &SessionGoal) {
    t.push(e.ty(&g.0));
    t.push(e.name(&g.1));
    t.push(g.2.len() as u64);
    for (is_row, ty) in &g.2 {
        t.push(*is_row as u64);
        t.push(e.ty(ty));
    }
    t.push(e.opt_name(&g.3));
}

pub fn encode_session_query(q: &SessionQuery<'_>) -> Vec<u8> {
    let mut e = Enc::default();
    let mut t = vec![];
    t.push(q.env_params.len() as u64);
    for g in q.env_params {
        t.push(e.name(&g.name));
        t.push(mode_word(g.bound));
        t.push(g.row as u64);
    }
    t.push(q.assumptions.len() as u64);
    for a in q.assumptions {
        push_q_goal(&mut e, &mut t, a);
    }
    t.push(q.scopes.len() as u64);
    for s in q.scopes {
        t.push(s.len() as u64);
        for m in s {
            t.push(e.name(m));
        }
    }
    t.push(q.infer.len() as u64);
    for (n, k) in q.infer {
        t.push(e.name(n));
        t.push(*k as u64);
    }
    push_q_goal(&mut e, &mut t, &q.goal);
    e.finish(&[], &t)
}

/// Decodes a single `session_solve` word vector (`Ok((conf_idx, selection))` or `Err((tag, msg))`).
pub fn decode_solve_words(words: &[u64]) -> Result<(usize, String), (u8, String)> {
    let (res, _) = decode_solve_at(words, 0);
    res
}

fn decode_packed_text_at(words: &[u64], at: usize) -> (String, usize) {
    let len = words.get(at).copied().unwrap_or(0) as usize;
    let text = Words::new(&words[at..]).text();
    let next = at + 1 + len.div_ceil(8);
    (text, next)
}

type SolveOutcome = Result<(usize, String), (u8, String)>;

fn decode_solve_at(words: &[u64], at: usize) -> (SolveOutcome, usize) {
    let status = words[at];
    let val = words[at + 1];
    let (msg, next) = decode_packed_text_at(words, at + 2);
    let res = if status == 0 {
        Ok((val as usize, msg))
    } else {
        Err((val as u8, msg))
    };
    (res, next)
}

pub struct DecodedSessionRun {
    pub diagnostics: Vec<Diagnostic>,
    pub ok: bool,
    pub revision: String,
    pub answers: Vec<Result<(usize, String), (u8, String)>>,
}

/// Decodes session diagnostics (multiline messages use `\x01` inside each record line).
pub fn decode_session_text(text: &str) -> Vec<Diagnostic> {
    decode_declaration_text(text)
        .into_iter()
        .map(|mut d| {
            if d.message.contains('\x01') {
                d.message = d.message.replace('\x01', "\n");
            }
            d
        })
        .collect()
}

pub fn decode_session_words(words: &[u64]) -> Vec<Diagnostic> {
    decode_session_text(&Words::new(words).text())
}

/// Decodes the output word slice of `check_pact_queries`.
pub fn decode_session_queries(words: &[u64]) -> DecodedSessionRun {
    let (diag_text, mut at) = decode_packed_text_at(words, 0);
    let diagnostics = decode_session_text(&diag_text);
    let ok = words.get(at).copied().unwrap_or(0) != 0;
    at += 1;
    if !ok {
        return DecodedSessionRun {
            diagnostics,
            ok: false,
            revision: String::new(),
            answers: vec![],
        };
    }
    let (revision, next) = decode_packed_text_at(words, at);
    at = next;
    let nq = words.get(at).copied().unwrap_or(0) as usize;
    at += 1;
    let mut answers = Vec::with_capacity(nq);
    for _ in 0..nq {
        let (ans, next_at) = decode_solve_at(words, at);
        answers.push(ans);
        at = next_at;
    }
    DecodedSessionRun {
        diagnostics,
        ok: true,
        revision,
        answers,
    }
}

/// Binary query payload for `check_pact_resolve`.
pub struct ResolveCallPayload<'a> {
    pub span: &'a vesper::ast::Span,
    pub function: &'a str,
    pub generics: &'a [vesper::ast::Generic],
    pub gen_bounds: &'a [Vec<(String, Vec<Type>)>],
    pub conf_bounds: &'a [(Type, String, Vec<Type>)],
    pub scopes: &'a [Vec<String>],
    pub callee: &'a str,
    pub path: bool,
    pub receiver: &'a Type,
}

/// Binary query payload for `check_pact_normalize`.
pub struct NormalizePayload<'a> {
    pub span: &'a vesper::ast::Span,
    pub function: &'a str,
    pub generics: &'a [vesper::ast::Generic],
    pub gen_bounds: &'a [Vec<(String, Vec<Type>)>],
    pub conf_bounds: &'a [(Type, String, Vec<Type>)],
    pub scopes: &'a [Vec<String>],
    pub ty: &'a Type,
}

fn push_cx_header(
    e: &mut Enc,
    t: &mut Vec<u64>,
    generics: &[vesper::ast::Generic],
    gen_bounds: &[Vec<(String, Vec<Type>)>],
    conf_bounds: &[(Type, String, Vec<Type>)],
    scopes: &[Vec<String>],
) {
    t.push(generics.len() as u64);
    for (gi, g) in generics.iter().enumerate() {
        t.push(e.name(&g.name));
        t.push(mode_word(g.bound));
        t.push(u64::from(g.row));
        let bounds = gen_bounds.get(gi).map(Vec::as_slice).unwrap_or(&[]);
        t.push(bounds.len() as u64);
        for (bt, bargs) in bounds {
            t.push(e.name(bt));
            t.push(bargs.len() as u64);
            for a in bargs {
                t.push(e.ty(a));
            }
        }
    }
    t.push(conf_bounds.len() as u64);
    for (gty, bt, bargs) in conf_bounds {
        t.push(e.ty(gty));
        t.push(e.name(bt));
        t.push(bargs.len() as u64);
        for a in bargs {
            t.push(e.ty(a));
        }
    }
    t.push(scopes.len() as u64);
    for sc in scopes {
        t.push(sc.len() as u64);
        for m in sc {
            t.push(e.name(m));
        }
    }
}

pub fn encode_resolve_call(q: &ResolveCallPayload<'_>) -> Option<Vec<u8>> {
    let mut e = Enc::default();
    let mut t = vec![];
    t.push(q.span.start as u64);
    t.push(q.span.end as u64);
    t.push(e.name(q.function));
    push_cx_header(
        &mut e,
        &mut t,
        q.generics,
        q.gen_bounds,
        q.conf_bounds,
        q.scopes,
    );
    t.push(e.name(q.callee));
    t.push(u64::from(q.path));
    t.push(e.ty(q.receiver));
    Some(e.finish(&[], &t))
}

pub fn encode_normalize(q: &NormalizePayload<'_>) -> Option<Vec<u8>> {
    let mut e = Enc::default();
    let mut t = vec![];
    t.push(q.span.start as u64);
    t.push(q.span.end as u64);
    t.push(e.name(q.function));
    push_cx_header(
        &mut e,
        &mut t,
        q.generics,
        q.gen_bounds,
        q.conf_bounds,
        q.scopes,
    );
    t.push(e.ty(q.ty));
    Some(e.finish(&[], &t))
}

#[derive(Debug, PartialEq, Eq)]
pub enum DecodedResolveOutcome {
    None,
    Ok(String),
    Err(Vec<Diagnostic>),
}

pub fn decode_resolve_outcomes(
    words: &[u64],
) -> (Vec<Diagnostic>, bool, Vec<DecodedResolveOutcome>) {
    let (diag_text, mut at) = decode_packed_text_at(words, 0);
    let diagnostics = decode_session_text(&diag_text);
    let ok = words.get(at).copied().unwrap_or(0) != 0;
    at += 1;
    if !ok {
        return (diagnostics, false, vec![]);
    }
    let nq = words.get(at).copied().unwrap_or(0) as usize;
    at += 1;
    let mut outcomes = Vec::with_capacity(nq);
    for _ in 0..nq {
        let status = words.get(at).copied().unwrap_or(0);
        at += 1;
        let (text, next_at) = decode_packed_text_at(words, at);
        at = next_at;
        let item = match status {
            0 => DecodedResolveOutcome::None,
            1 => DecodedResolveOutcome::Ok(text),
            _ => DecodedResolveOutcome::Err(decode_session_text(&text)),
        };
        outcomes.push(item);
    }
    (diagnostics, true, outcomes)
}

/// Encodes a module's structs, canonical impls, and struct-owned bounds for
/// `check_pact_builtin_derive`.
pub fn encode_builtin_derive(m: &Module, base: &World) -> Option<Vec<u8>> {
    let mut e = Enc::default();
    let mut t = vec![];

    let mut structs = vec![];
    let mut confs = vec![];
    for item in &m.items {
        match item {
            Item::Adt(a) => structs.push(a),
            Item::Conformance(c) => confs.push(c),
            _ => {}
        }
    }

    t.push(structs.len() as u64);
    for a in &structs {
        t.push(e.name(&a.name));
        t.push(mode_word(a.mode));
        t.push(u64::from(a.is_enum));
        t.push(a.generics.len() as u64);
        for g in &a.generics {
            t.push(e.name(&g.name));
            t.push(mode_word(g.bound));
            t.push(u64::from(g.row));
        }
        let fields: Vec<&vesper::ast::Field> = if a.is_enum || a.variants.is_empty() {
            vec![]
        } else {
            a.variants[0].fields.iter().collect()
        };
        t.push(fields.len() as u64);
        for f in fields {
            t.push(e.name(&f.name));
            t.push(e.ty(&f.ty));
        }
    }

    t.push(confs.len() as u64);
    for c in &confs {
        t.push(u64::from(c.kind == vesper::ast::ConformanceKind::Canonical));
        t.push(u64::from(c.trait_ref.package.is_none()));
        t.push(e.name(&c.trait_ref.name));
        t.push(c.trait_ref.args.len() as u64);
        t.push(e.ty(&c.self_ty));
        t.push(c.generics.len() as u64);
        for g in &c.generics {
            t.push(e.name(&g.name));
            t.push(mode_word(g.bound));
            t.push(u64::from(g.row));
        }
        t.push(u64::from(!c.where_clauses.is_empty()));
        t.push(u64::from(c.methods.is_empty() && c.assoc.is_empty()));
        t.push(c.span.start as u64);
        t.push(c.span.end as u64);
    }

    t.push(m.trait_bounds.len() as u64);
    for b in &m.trait_bounds {
        t.push(e.name(&b.owner));
        t.push(e.name(&b.param));
        t.push(e.name(&b.trait_ref.name));
        t.push(b.trait_ref.args.len() as u64);
        for a in &b.trait_ref.args {
            t.push(e.ty(a));
        }
    }

    let w = e.world(base);
    Some(e.finish(&w, &t))
}

pub fn decode_builtin_derive(words: &[u64]) -> (Vec<Diagnostic>, bool, String) {
    let (diag_text, mut at) = decode_packed_text_at(words, 0);
    let diagnostics = decode_session_text(&diag_text);
    let ok = words.get(at).copied().unwrap_or(0) != 0;
    at += 1;
    if !ok {
        return (diagnostics, false, String::new());
    }
    let (impls, _) = decode_packed_text_at(words, at);
    (diagnostics, true, impls)
}

pub fn encode_mono_check_input(
    outcome: &vesper::pact_frontend::MonoCheckOutcome,
    pkg_name: &str,
    pkg_ver: &str,
) -> Option<Vec<u8>> {
    encode_mono_input_with_tail(outcome, pkg_name, pkg_ver, &[])
}

pub fn encode_mono_plan_input(
    outcome: &vesper::pact_frontend::MonoCheckOutcome,
    pkg_name: &str,
    pkg_ver: &str,
) -> Option<Vec<u8>> {
    let tail: Vec<u64> = outcome.funcs.iter().map(|f| u64::from(f.has_dyn)).collect();
    encode_mono_input_with_tail(outcome, pkg_name, pkg_ver, &tail)
}

fn encode_mono_input_with_tail(
    outcome: &vesper::pact_frontend::MonoCheckOutcome,
    pkg_name: &str,
    pkg_ver: &str,
    tail: &[u64],
) -> Option<Vec<u8>> {
    let prelude = vesper::pact_frontend::prelude_world();
    let fp = vesper::pact_frontend::declaration_fingerprint(&outcome.module);
    let mut out = session_input(
        &outcome.module,
        &outcome.base_world,
        &prelude,
        pkg_name,
        pkg_ver,
        64,
        4096,
        64,
        &fp,
    )?;
    out.extend_from_slice(&encode_mono_body(outcome, tail));
    Some(out)
}

pub fn encode_mono_body(
    outcome: &vesper::pact_frontend::MonoCheckOutcome,
    tail: &[u64],
) -> Vec<u8> {
    let mut e = Enc::default();
    let mut t = vec![];
    t.push(outcome.adts.len() as u64);
    for a in &outcome.adts {
        t.push(e.name(&a.name));
        t.push(a.generics.len() as u64);
        for g in &a.generics {
            t.push(e.name(g));
        }
    }
    t.push(outcome.type_bounds.len() as u64);
    for tb in &outcome.type_bounds {
        t.push(e.name(&tb.adt_name));
        t.push(tb.entries.len() as u64);
        for (pidx, tr, args) in &tb.entries {
            t.push(*pidx as u64);
            t.push(e.name(tr));
            t.push(args.len() as u64);
            for a in args {
                t.push(e.ty(a));
            }
        }
    }
    t.push(outcome.funcs.len() as u64);
    for f in &outcome.funcs {
        t.push(e.name(&f.name));
        t.push(f.span.start as u64);
        t.push(f.span.end as u64);
        let mut gen_bounds = vec![vec![]; f.generics.len()];
        let mut conf_bounds = vec![];
        if !f.is_conf_generated {
            for b in &f.all_bounds {
                if let Type::Named(n, args) = &b.ty
                    && args.is_empty()
                    && let Some(gi) = f.generics.iter().position(|g| g.name == *n)
                {
                    gen_bounds[gi].push((b.trait_name.clone(), b.args.clone()));
                } else {
                    conf_bounds.push((b.ty.clone(), b.trait_name.clone(), b.args.clone()));
                }
            }
        }
        push_cx_header(
            &mut e,
            &mut t,
            &f.generics,
            &gen_bounds,
            &conf_bounds,
            &f.scopes,
        );
        t.push(f.bounds.len() as u64);
        for b in &f.bounds {
            t.push(e.name(&b.trait_name));
            t.push(e.ty(&b.ty));
            t.push(b.args.len() as u64);
            for a in &b.args {
                t.push(e.ty(a));
            }
        }
        t.push(f.calls.len() as u64);
        for c in &f.calls {
            t.push(c.span.start as u64);
            t.push(c.span.end as u64);
            t.push(c.callee_idx as u64);
            t.push(c.vars.len() as u64);
            for (k, v) in &c.vars {
                t.push(e.name(k));
                t.push(e.ty(v));
            }
            t.push(c.scopes.len() as u64);
            for sc in &c.scopes {
                t.push(sc.len() as u64);
                for m in sc {
                    t.push(e.name(m));
                }
            }
        }
        t.push(f.fn_val_uses.len() as u64);
        for (sp, target) in &f.fn_val_uses {
            t.push(sp.start as u64);
            t.push(sp.end as u64);
            t.push(*target as u64);
        }
        t.push(f.walked_types.len() as u64);
        for ty in &f.walked_types {
            t.push(e.ty(ty));
        }
    }
    t.extend_from_slice(tail);
    e.finish(&[], &t)
}

pub fn decode_mono_check(words: &[u64]) -> (Vec<Diagnostic>, bool, Vec<bool>, Vec<Diagnostic>) {
    let (diag_text, mut at) = decode_packed_text_at(words, 0);
    let session_diags = decode_session_text(&diag_text);
    let ok = words.get(at).copied().unwrap_or(0) != 0;
    at += 1;
    if !ok {
        return (session_diags, false, vec![], vec![]);
    }
    let nb = words.get(at).copied().unwrap_or(0) as usize;
    at += 1;
    let mut bounded = Vec::with_capacity(nb);
    for _ in 0..nb {
        bounded.push(words.get(at).copied().unwrap_or(0) != 0);
        at += 1;
    }
    let ne = words.get(at).copied().unwrap_or(0) as usize;
    at += 1;
    let mut errors = Vec::with_capacity(ne);
    for _ in 0..ne {
        let code_tag = words.get(at).copied().unwrap_or(0);
        at += 1;
        let start = words.get(at).copied().unwrap_or(0) as usize;
        at += 1;
        let end = words.get(at).copied().unwrap_or(0) as usize;
        at += 1;
        let (msg, next_at) = decode_packed_text_at(words, at);
        at = next_at;
        let code = match code_tag {
            1 => "E0608",
            2 => "E0609",
            3 => "E0611",
            _ => "E0607",
        };
        errors.push(Diagnostic::new(code, msg, start..end));
    }
    (session_diags, true, bounded, errors)
}

#[allow(clippy::type_complexity)]
pub fn decode_mono_plan(
    words: &[u64],
) -> (
    Vec<Diagnostic>,
    bool,
    Vec<Diagnostic>,
    Vec<(String, String)>,
    Vec<(String, usize, usize, String)>,
) {
    let (diag_text, mut at) = decode_packed_text_at(words, 0);
    let session_diags = decode_session_text(&diag_text);
    let ok = words.get(at).copied().unwrap_or(0) != 0;
    at += 1;
    if !ok {
        return (session_diags, false, vec![], vec![], vec![]);
    }
    let ne = words.get(at).copied().unwrap_or(0) as usize;
    at += 1;
    let mut errors = Vec::with_capacity(ne);
    for _ in 0..ne {
        let code_tag = words.get(at).copied().unwrap_or(0);
        at += 1;
        let start = words.get(at).copied().unwrap_or(0) as usize;
        at += 1;
        let end = words.get(at).copied().unwrap_or(0) as usize;
        at += 1;
        let (msg, next_at) = decode_packed_text_at(words, at);
        at = next_at;
        let code = match code_tag {
            1 => "E0608",
            2 => "E0609",
            3 => "E0611",
            4 => "E0615",
            5 => "E0633",
            _ => "E0607",
        };
        errors.push(Diagnostic::new(code, msg, start..end));
    }
    if !errors.is_empty() {
        return (session_diags, true, errors, vec![], vec![]);
    }
    let nc = words.get(at).copied().unwrap_or(0) as usize;
    at += 1;
    let mut clones = Vec::with_capacity(nc);
    for _ in 0..nc {
        let (origin, next_at) = decode_packed_text_at(words, at);
        let (cname, next_at2) = decode_packed_text_at(words, next_at);
        at = next_at2;
        clones.push((origin, cname));
    }
    let nr = words.get(at).copied().unwrap_or(0) as usize;
    at += 1;
    let mut rewrites = Vec::with_capacity(nr);
    for _ in 0..nr {
        let (caller, next_at) = decode_packed_text_at(words, at);
        at = next_at;
        let start = words.get(at).copied().unwrap_or(0) as usize;
        at += 1;
        let end = words.get(at).copied().unwrap_or(0) as usize;
        at += 1;
        let (target, next_at2) = decode_packed_text_at(words, at);
        at = next_at2;
        rewrites.push((caller, start, end, target));
    }
    (session_diags, true, errors, clones, rewrites)
}

/// The first body word of a planned answer of `pact_session_mono_instances`
/// (crates/vesper-hybrid/modules/pact).
const MONO_PLAN_OK: u64 = 1;

/// Reads `pact_session_mono_instances`' answer (the word count of its type
/// table, the table, then the plan) into the plan Rust instantiates from,
/// or `None` when the session declined or the stream is malformed.
pub fn decode_mono_instances(words: &[u64]) -> Option<vesper::pact_frontend::MonoInstancePlan> {
    use vesper::pact_frontend::{MonoInstance, MonoInstancePlan, MonoRewrite};
    let table_len = usize::try_from(*words.first()?).ok()?;
    let body = words.get(1 + table_len..)?;
    let types = decode_type_table(&words[1..1 + table_len])?;
    let mut r = Words::new(body);
    if r.next() != MONO_PLAN_OK {
        return None;
    }
    let n = r.count();
    let bounded = (0..n).map(|_| r.text()).collect();
    let n = r.count();
    let mut instances = Vec::with_capacity(n);
    for _ in 0..n {
        let origin = r.text();
        let name = r.text();
        let k = r.count();
        let mut vars = Vec::with_capacity(k);
        for _ in 0..k {
            let generic = r.text();
            let ty = types.get(usize::try_from(r.next()).ok()?)?.clone();
            vars.push((generic, ty));
        }
        instances.push(MonoInstance { origin, name, vars });
    }
    let n = r.count();
    let mut rewrites = Vec::with_capacity(n);
    for _ in 0..n {
        let caller = r.text();
        let start = usize::try_from(r.next()).ok()?;
        let end = usize::try_from(r.next()).ok()?;
        let target = r.text();
        rewrites.push(MonoRewrite {
            caller,
            span: start..end,
            target,
        });
    }
    r.done().then_some(MonoInstancePlan {
        bounded,
        instances,
        rewrites,
    })
}

/// The JSON string tokens of `value` as `serde_json` writes them (keys and
/// values, with their quotes and escapes), each distinct token once, joined
/// by commas. A token's quotes are its only unescaped ones and commas sit
/// between tokens, so a needle of the form `"text` or `"text"` (text without
/// quotes or backslashes) occurs in this text exactly when it occurs in
/// `serde_json::to_string(value)`, at a fraction of its size.
fn json_string_tokens(value: &impl serde::Serialize) -> Vec<u8> {
    let mut tokens = Tokens {
        out: Vec::new(),
        table: vec![0; 1 << 10],
        entries: Vec::new(),
        recent: vec![(0, 0, 0); 1 << 12],
        token: Vec::new(),
        mode: Mode::Empty,
    };
    let mut ser = serde_json::Serializer::with_formatter(std::io::sink(), &mut tokens);
    if value.serialize(&mut ser).is_err() {
        return Vec::new();
    }
    tokens.out
}

/// What the string being written is so far.
enum Mode {
    /// No fragment yet.
    Empty,
    /// One fragment, the content of this entry.
    Known(u32),
    /// One fragment, a new token (in `token`) cached at this `recent` slot.
    New(usize, usize, usize),
    /// Several fragments or escapes, in `token`.
    Built,
}

struct Tokens {
    out: Vec<u8>,
    /// Open addressing over `entries`: entry index + 1, or 0.
    table: Vec<u32>,
    /// Each distinct token: its hash and its content's place in `out`.
    entries: Vec<(u64, u32, u32)>,
    /// The entry last seen for a fragment's address and length (direct
    /// mapped; a hit is confirmed by content, so a reused buffer is safe).
    recent: Vec<(usize, usize, u32)>,
    token: Vec<u8>,
    mode: Mode,
}

/// The fragment hash reads the bytes a word at a time (FxHash-style mixing).
const HASH_WORD: usize = 8;
const HASH_ROTATE: u32 = 5;
const HASH_MULTIPLIER: u64 = 0x517c_c1b7_2722_0a95;

impl Tokens {
    fn hash(bytes: &[u8]) -> u64 {
        let mut h = bytes.len() as u64;
        let (words, rest) = bytes.as_chunks::<HASH_WORD>();
        for c in words {
            h = (h.rotate_left(HASH_ROTATE) ^ u64::from_le_bytes(*c)).wrapping_mul(HASH_MULTIPLIER);
        }
        let mut last = [0u8; HASH_WORD];
        last[..rest.len()].copy_from_slice(rest);
        (h.rotate_left(HASH_ROTATE) ^ u64::from_le_bytes(last)).wrapping_mul(HASH_MULTIPLIER)
    }
    fn content(&self, e: u32) -> &[u8] {
        let (_, at, len) = self.entries[e as usize];
        &self.out[at as usize..(at + len) as usize]
    }
    fn find(&self, bytes: &[u8], h: u64) -> Result<u32, usize> {
        let mask = self.table.len() - 1;
        let mut i = (h >> 32) as usize & mask;
        loop {
            match self.table[i] {
                0 => return Err(i),
                e => {
                    let e = e - 1;
                    if self.entries[e as usize].0 == h && self.content(e) == bytes {
                        return Ok(e);
                    }
                }
            }
            i = (i + 1) & mask;
        }
    }
    /// The entry of `bytes`, written to `out` if new.
    fn intern(&mut self, bytes: &[u8]) -> u32 {
        let h = Self::hash(bytes);
        match self.find(bytes, h) {
            Ok(e) => e,
            Err(slot) => self.insert(bytes, h, slot),
        }
    }
    fn insert(&mut self, bytes: &[u8], h: u64, slot: usize) -> u32 {
        if !self.out.is_empty() {
            self.out.push(b',');
        }
        self.out.push(b'"');
        let at = self.out.len() as u32;
        self.out.extend_from_slice(bytes);
        self.out.push(b'"');
        let e = self.entries.len() as u32;
        self.entries.push((h, at, bytes.len() as u32));
        self.table[slot] = e + 1;
        if self.entries.len() * 2 > self.table.len() {
            let mut table = vec![0; self.table.len() * 2];
            let mask = table.len() - 1;
            for (k, &(h, _, _)) in self.entries.iter().enumerate() {
                let mut i = (h >> 32) as usize & mask;
                while table[i] != 0 {
                    i = (i + 1) & mask;
                }
                table[i] = k as u32 + 1;
            }
            self.table = table;
        }
        e
    }
    /// Move a one-fragment string into `token` before more is written.
    fn build(&mut self) {
        match std::mem::replace(&mut self.mode, Mode::Built) {
            Mode::Known(e) => {
                self.token.clear();
                let (_, at, len) = self.entries[e as usize];
                self.token
                    .extend_from_slice(&self.out[at as usize..(at + len) as usize]);
            }
            Mode::Empty | Mode::New(..) | Mode::Built => {}
        }
    }
}

impl serde_json::ser::Formatter for &mut Tokens {
    fn begin_string<W: ?Sized + std::io::Write>(&mut self, _: &mut W) -> std::io::Result<()> {
        self.token.clear();
        self.mode = Mode::Empty;
        Ok(())
    }
    fn end_string<W: ?Sized + std::io::Write>(&mut self, _: &mut W) -> std::io::Result<()> {
        match std::mem::replace(&mut self.mode, Mode::Empty) {
            Mode::Known(_) => {}
            Mode::New(k, at, len) => {
                let token = std::mem::take(&mut self.token);
                let e = self.intern(&token);
                self.token = token;
                self.recent[k] = (at, len, e + 1);
            }
            Mode::Empty | Mode::Built => {
                let token = std::mem::take(&mut self.token);
                self.intern(&token);
                self.token = token;
            }
        }
        Ok(())
    }
    fn write_string_fragment<W: ?Sized + std::io::Write>(
        &mut self,
        _: &mut W,
        fragment: &str,
    ) -> std::io::Result<()> {
        let bytes = fragment.as_bytes();
        if !matches!(self.mode, Mode::Empty) {
            self.build();
            self.token.extend_from_slice(bytes);
            return Ok(());
        }
        let (at, len) = (bytes.as_ptr() as usize, bytes.len());
        let k = ((at ^ len.rotate_left(32)).wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 52) & 0xfff;
        let (a, l, e) = self.recent[k];
        if (a, l) == (at, len) && e != 0 && self.content(e - 1) == bytes {
            self.mode = Mode::Known(e - 1);
            return Ok(());
        }
        let h = Tokens::hash(bytes);
        match self.find(bytes, h) {
            Ok(e) => {
                self.recent[k] = (at, len, e + 1);
                self.mode = Mode::Known(e);
            }
            Err(_) => {
                self.token.extend_from_slice(bytes);
                self.mode = Mode::New(k, at, len);
            }
        }
        Ok(())
    }
    fn write_char_escape<W: ?Sized + std::io::Write>(
        &mut self,
        _: &mut W,
        escape: serde_json::ser::CharEscape,
    ) -> std::io::Result<()> {
        self.build();
        serde_json::ser::CompactFormatter.write_char_escape(&mut self.token, escape)
    }
}

pub fn encode_builtin_wanted(m: &Module) -> Vec<u8> {
    let mut e = Enc::default();
    let mut decls = vec![];
    for i in &m.items {
        match i {
            Item::Adt(a) => decls.push(e.name(&a.name)),
            Item::Trait(t) => decls.push(e.name(&t.name)),
            Item::Effect(ef) => decls.push(e.name(&ef.name)),
            Item::Conformance(c) => {
                if let ConformanceKind::Model { name, .. } = &c.kind {
                    decls.push(e.name(name));
                }
            }
            _ => {}
        }
    }
    let mut refs = vec![];
    for b in &m.trait_bounds {
        refs.push((
            u64::from(b.trait_ref.package.is_none()),
            e.name(&b.trait_ref.name),
        ));
    }
    for i in &m.items {
        if let Item::Conformance(c) = i {
            refs.push((
                u64::from(c.trait_ref.package.is_none()),
                e.name(&c.trait_ref.name),
            ));
            for w in &c.where_clauses {
                refs.push((
                    u64::from(w.trait_ref.package.is_none()),
                    e.name(&w.trait_ref.name),
                ));
            }
        }
    }
    let json = json_string_tokens(&m.items);
    let mut t = vec![];
    t.push(decls.len() as u64);
    t.extend(decls);
    t.push(refs.len() as u64);
    for (p, n) in refs {
        t.push(p);
        t.push(n);
    }
    t.push(json.len() as u64);
    let mut out = e.finish(&[], &t);
    out.extend_from_slice(&json);
    out
}

fn push_padded_bytes(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
    out.extend_from_slice(bytes);
    let pad = (8 - (bytes.len() % 8)) % 8;
    out.resize(out.len() + pad, 0);
}

pub fn encode_deps_input(
    m: &Module,
    base: &World,
    identity: &str,
    deps: &[(&str, &str, &Module, &World)],
) -> Option<Vec<u8>> {
    let mut out = vec![];
    let local_bytes = declaration_input(m, base, identity)?;
    push_padded_bytes(&mut out, &local_bytes);
    out.extend_from_slice(&(deps.len() as u64).to_le_bytes());
    for (pkg_name, dep_id, dm, db) in deps {
        push_padded_bytes(&mut out, pkg_name.as_bytes());
        push_padded_bytes(&mut out, dep_id.as_bytes());
        let dep_bytes = declaration_input(dm, db, dep_id)?;
        push_padded_bytes(&mut out, &dep_bytes);
        let mut te = Enc::default();
        let mut tt = vec![];
        encode_traits(&mut te, &mut tt, dm);
        let tr_bytes = te.finish(&[], &tt);
        push_padded_bytes(&mut out, &tr_bytes);
    }
    Some(out)
}
