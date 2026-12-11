//! Bounded editor snapshots from the actual parser and checker. No I/O, host
//! execution, proof execution, caller-supplied World or trusted boolean occurs.
use crate::{ast::*, check, lexer, parser};
mod tuple_growth;
use std::{collections::BTreeSet, fmt::Write as _, io, sync::Arc};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AnalysisLimits {
    pub max_source_bytes: usize,
    pub max_ast_nodes: usize,
    pub max_type_nodes: usize,
    pub max_depth: usize,
    pub max_identifier_bytes: usize,
    pub max_printed_type_bytes: usize,
    pub max_diagnostics: usize,
    /// Aggregate logical occupied Diagnostic/DiagnosticLabel record metadata
    /// plus all primary, secondary and help UTF-8 payload bytes (not RSS).
    pub max_diagnostic_bytes: usize,
    /// Serialized AST/type metadata bytes; a logical bound, not RSS.
    pub max_metadata_bytes: usize,
}
impl Default for AnalysisLimits {
    fn default() -> Self {
        Self {
            max_source_bytes: 131_072,
            max_ast_nodes: 2048,
            max_type_nodes: 2048,
            max_depth: 48,
            max_identifier_bytes: 256,
            max_printed_type_bytes: 2048,
            max_diagnostics: 64,
            max_diagnostic_bytes: 65_536,
            max_metadata_bytes: 524_288,
        }
    }
}
impl AnalysisLimits {
    pub fn validate(self) -> Result<(), AnalysisFailure> {
        for (value, hard) in [
            (self.max_source_bytes, 262_144),
            (self.max_ast_nodes, 8192),
            (self.max_type_nodes, 32768),
            (self.max_depth, 64),
            (self.max_identifier_bytes, 1024),
            (self.max_printed_type_bytes, 8192),
            (self.max_diagnostics, 256),
            (self.max_diagnostic_bytes, 262_144),
            (self.max_metadata_bytes, 2_097_152),
        ] {
            if value == 0 || value > hard {
                return Err(resource("invalid analysis limits"));
            }
        }
        Ok(())
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AnalysisFailure {
    Parse { diagnostics: Vec<Diagnostic> },
    Semantic { diagnostics: Vec<Diagnostic> },
    Resource { reason: String },
    Unsupported { reason: String },
}
impl AnalysisFailure {
    pub fn diagnostics(&self) -> &[Diagnostic] {
        match self {
            Self::Parse { diagnostics } | Self::Semantic { diagnostics } => diagnostics,
            _ => &[],
        }
    }
}
impl std::fmt::Display for AnalysisFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Resource { reason } | Self::Unsupported { reason } => f.write_str(reason),
            Self::Parse { diagnostics } => {
                write!(f, "parse failed ({} diagnostics)", diagnostics.len())
            }
            Self::Semantic { diagnostics } => write!(
                f,
                "semantic check failed ({} diagnostics)",
                diagnostics.len()
            ),
        }
    }
}
impl std::error::Error for AnalysisFailure {}
fn resource(reason: &str) -> AnalysisFailure {
    AnalysisFailure::Resource {
        reason: reason.into(),
    }
}
fn guard_failure(reason: String) -> AnalysisFailure {
    if reason.contains("budget") || reason.contains("depth") || reason.contains("limit") {
        AnalysisFailure::Resource { reason }
    } else {
        AnalysisFailure::Unsupported { reason }
    }
}
/// Private construction ensures every published World belongs to these exact
/// bytes and passed the editor guards before checker traversal/cloning.
#[derive(Debug)]
pub struct CheckedSource {
    source: Arc<str>,
    source_hash: [u8; 32],
    parsed: parser::Parse,
    checked: check::Checked,
}
impl CheckedSource {
    pub fn source(&self) -> &str {
        &self.source
    }
    pub fn source_hash(&self) -> [u8; 32] {
        self.source_hash
    }
    pub fn parsed(&self) -> &parser::Parse {
        &self.parsed
    }
    pub fn checked(&self) -> &check::Checked {
        &self.checked
    }
    pub fn world(&self) -> &check::World {
        &self.checked.world
    }
}
/// Finite per-diagnostic secondary-label ceiling for the editor profile. The
/// aggregate ceiling is `max_diagnostics * 8`; this adds no Limits field and
/// does not alter the independent legacy doc/lint profiles.
pub const MAX_RELATED_LABELS_PER_DIAGNOSTIC: usize = 8;

fn charge_diagnostic_bytes(
    bytes: &mut usize,
    amount: usize,
    limit: usize,
) -> Result<(), AnalysisFailure> {
    *bytes = bytes
        .checked_add(amount)
        .ok_or_else(|| resource("analysis diagnostic size overflow"))?;
    if *bytes > limit {
        return Err(resource("analysis diagnostic metadata exceeded"));
    }
    Ok(())
}
fn diagnostic_span_bounded(span: &Span, source: &str) -> Result<(), AnalysisFailure> {
    if span.start > span.end
        || span.end > source.len()
        || !source.is_char_boundary(span.start)
        || !source.is_char_boundary(span.end)
    {
        return Err(resource("analysis diagnostic span metadata exceeded"));
    }
    Ok(())
}
pub(super) fn diagnostics_bounded(
    diagnostics: &[Diagnostic],
    source: &str,
    limits: AnalysisLimits,
) -> Result<(), AnalysisFailure> {
    diagnostic_parts_bounded(&[diagnostics], source, limits)
}
// Shared aggregate gate for original syntax plus scoped diagnostic components.
// Borrowed parts avoid cloning any labels/help before validation.
pub(super) fn diagnostic_parts_bounded(
    parts: &[&[Diagnostic]],
    source: &str,
    limits: AnalysisLimits,
) -> Result<(), AnalysisFailure> {
    diagnostic_parts_with_origins(parts, source, limits, &[])
}

/// The diagnostic budgets of `check_source` over a given list, for the
/// differential of `@vesper/lsp-session` (#6625): the refusal's reason, or
/// `None` when the diagnostics are within `limits`.
#[doc(hidden)]
pub fn diagnostics_budget_reason(
    diagnostics: &[Diagnostic],
    source: &str,
    limits: AnalysisLimits,
) -> Option<String> {
    match diagnostics_bounded(diagnostics, source, limits) {
        Ok(()) => None,
        Err(AnalysisFailure::Resource { reason }) => Some(reason),
        Err(other) => Some(other.to_string()),
    }
}

fn diagnostic_parts_with_origins(
    parts: &[&[Diagnostic]],
    source: &str,
    limits: AnalysisLimits,
    origins: &[SugarEffectRegion],
) -> Result<(), AnalysisFailure> {
    let count = parts
        .iter()
        .try_fold(0usize, |n, part| n.checked_add(part.len()))
        .ok_or_else(|| resource("analysis diagnostic count overflow"))?;
    if count > limits.max_diagnostics {
        return Err(resource("analysis diagnostic count exceeded"));
    }
    let max_related = limits
        .max_diagnostics
        .checked_mul(MAX_RELATED_LABELS_PER_DIAGNOSTIC)
        .ok_or_else(|| resource("analysis diagnostic count overflow"))?;
    let mut related_count = 0usize;
    let mut bytes = 0usize;
    for d in parts.iter().flat_map(|part| part.iter()) {
        if d.related.len() > MAX_RELATED_LABELS_PER_DIAGNOSTIC {
            return Err(resource("analysis related diagnostic count exceeded"));
        }
        related_count = related_count
            .checked_add(d.related.len())
            .ok_or_else(|| resource("analysis diagnostic count overflow"))?;
        if related_count > max_related {
            return Err(resource("analysis related diagnostic count exceeded"));
        }
        // Logical occupied records include every span and String/Vec/Option
        // control, plus UTF-8 payload lengths below. Caller-owned spare capacity
        // and allocator overhead are excluded; this is not an RSS guarantee.
        charge_diagnostic_bytes(
            &mut bytes,
            core::mem::size_of::<Diagnostic>(),
            limits.max_diagnostic_bytes,
        )?;
        charge_diagnostic_bytes(&mut bytes, d.code.len(), limits.max_diagnostic_bytes)?;
        charge_diagnostic_bytes(&mut bytes, d.message.len(), limits.max_diagnostic_bytes)?;
        // Sugar authority errors point into the original use and definition
        // documents. Their spans must be the ones recorded by the expander.
        let sugar = matches!(d.code.as_str(), "E0143" | "E0144")
            .then(|| {
                origins.iter().find(|region| {
                    region.call == d.span && d.related.iter().all(|label| label.span == region.rule)
                })
            })
            .flatten();
        if sugar.is_none() {
            diagnostic_span_bounded(&d.span, source)?;
        }
        let label_bytes = d
            .related
            .len()
            .checked_mul(core::mem::size_of::<DiagnosticLabel>())
            .ok_or_else(|| resource("analysis diagnostic size overflow"))?;
        charge_diagnostic_bytes(&mut bytes, label_bytes, limits.max_diagnostic_bytes)?;
        for label in &d.related {
            charge_diagnostic_bytes(&mut bytes, label.message.len(), limits.max_diagnostic_bytes)?;
            if sugar.is_none() {
                diagnostic_span_bounded(&label.span, source)?;
            }
        }
        if let Some(help) = &d.help {
            charge_diagnostic_bytes(&mut bytes, help.len(), limits.max_diagnostic_bytes)?;
        }
    }
    Ok(())
}

struct Bytes {
    remaining: usize,
}
impl io::Write for Bytes {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.remaining = self
            .remaining
            .checked_sub(bytes.len())
            .ok_or_else(|| io::Error::other("metadata budget"))?;
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
pub(super) fn metadata<T: serde::Serialize>(
    value: &T,
    remaining: &mut usize,
) -> Result<(), AnalysisFailure> {
    let mut writer = Bytes {
        remaining: *remaining,
    };
    serde_json::to_writer(&mut writer, value)
        .map_err(|_| resource("analysis metadata byte budget exceeded"))?;
    *remaining = writer.remaining;
    Ok(())
}
struct Printed {
    remaining: usize,
}
impl std::fmt::Write for Printed {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        self.remaining = self.remaining.checked_sub(s.len()).ok_or(std::fmt::Error)?;
        Ok(())
    }
}
fn printed_type(ty: &Type, limits: AnalysisLimits) -> Result<(), AnalysisFailure> {
    write!(
        &mut Printed {
            remaining: limits.max_printed_type_bytes
        },
        "{ty}"
    )
    .map_err(|_| resource("analysis printed type budget exceeded"))
}
fn type_budget<'a>(
    types: impl IntoIterator<Item = &'a Type>,
    limits: AnalysisLimits,
    remaining: &mut usize,
) -> Result<(), AnalysisFailure> {
    let mut roots = Vec::new();
    for ty in types {
        if roots.len() >= *remaining {
            return Err(resource("analysis type node budget exceeded"));
        }
        roots.push(ty);
    }
    let mut stack: Vec<_> = roots.iter().map(|ty| (*ty, 0usize)).collect();
    while let Some((ty, depth)) = stack.pop() {
        *remaining = remaining
            .checked_sub(1)
            .ok_or_else(|| resource("analysis type node budget exceeded"))?;
        if depth > limits.max_depth {
            return Err(resource("analysis type depth exceeded"));
        }
        match ty {
            Type::Named(_, ts) | Type::Tuple(ts) => stack.extend(ts.iter().map(|t| (t, depth + 1))),
            Type::Function {
                params,
                result,
                effects,
                ..
            } => {
                stack.extend(params.iter().map(|(_, t)| (t, depth + 1)));
                stack.push((result, depth + 1));
                stack.extend(
                    effects
                        .instances
                        .iter()
                        .flat_map(|e| &e.args)
                        .map(|t| (t, depth + 1)),
                );
            }
            Type::Row(e) => stack.extend(
                e.instances
                    .iter()
                    .flat_map(|e| &e.args)
                    .map(|t| (t, depth + 1)),
            ),
            _ => (),
        }
        if stack.len() > *remaining {
            return Err(resource("analysis type pending node budget exceeded"));
        }
    }
    // Formatting happens only after the full structures are depth/node checked.
    for ty in roots {
        printed_type(ty, limits)?;
    }
    Ok(())
}
/// New editor profile. Legacy doc/lint entry points retain their original
/// independent profiles; this API never silently changes those CLI contracts.
pub fn check_source(
    source: &str,
    limits: AnalysisLimits,
) -> Result<CheckedSource, AnalysisFailure> {
    check_source_with_sugar(source, limits, Vec::new())
}

pub(crate) fn check_source_with_sugar(
    source: &str,
    limits: AnalysisLimits,
    sugar_origins: Vec<SugarEffectRegion>,
) -> Result<CheckedSource, AnalysisFailure> {
    limits.validate()?;
    if source.len() > limits.max_source_bytes {
        return Err(resource("analysis source byte budget exceeded"));
    }
    let lexed = lexer::lex_with_limits(
        source,
        lexer::LexLimits {
            max_source_bytes: limits.max_source_bytes,
            max_tokens: 16_384,
            max_diagnostics: limits.max_diagnostics,
        },
    )
    .map_err(|_| resource("analysis lexical limits exceeded"))?;
    if lexed.limit.is_some() {
        return Err(resource("analysis lexical limits exceeded"));
    }
    diagnostics_bounded(&lexed.diagnostics, source, limits)?;
    if !lexed.diagnostics.is_empty() {
        return Err(AnalysisFailure::Parse {
            diagnostics: lexed.diagnostics,
        });
    }
    for t in &lexed.tokens {
        if matches!(t.kind, lexer::TokenKind::Lower | lexer::TokenKind::Upper)
            && t.span.len() > limits.max_identifier_bytes
        {
            return Err(resource("analysis identifier byte budget exceeded"));
        }
    }
    let doc_limits = vesper_doc::Limits {
        max_source_bytes: limits.max_source_bytes,
        max_type_nodes: limits.max_type_nodes,
        ..vesper_doc::Limits::default()
    };
    vesper_doc::source_preflight_with(source, doc_limits, preflight_limits(limits))
        .map_err(guard_failure)?;
    let mut parsed = parser::parse_with_limits(
        source,
        parser::ParseLimits {
            max_source_bytes: limits.max_source_bytes,
            max_tokens: 16_384,
            max_diagnostics: limits.max_diagnostics,
            max_depth: limits.max_depth,
        },
    )
    .map_err(|_| resource("analysis parser limits exceeded"))?;
    if parsed.diagnostics.iter().any(|d| d.code == "E0003") {
        return Err(resource("analysis parser limits exceeded"));
    }
    diagnostics_bounded(&parsed.diagnostics, source, limits)?;
    if !parsed.diagnostics.is_empty() {
        return Err(AnalysisFailure::Parse {
            diagnostics: parsed.diagnostics,
        });
    }
    parsed.module.sugar_origins = sugar_origins;
    editor_ast_guard(&parsed.module, limits).map_err(guard_failure)?;
    super::doc::surface_expansion(&parsed.module, limits.max_type_nodes).map_err(guard_failure)?;
    let mut bytes = limits.max_metadata_bytes;
    metadata(&parsed.module, &mut bytes)?;
    let checked = check::check(&parsed.module);
    diagnostic_parts_with_origins(
        &[&checked.diagnostics],
        source,
        limits,
        &parsed.module.sugar_origins,
    )?;
    if !checked.diagnostics.is_empty() {
        return Err(AnalysisFailure::Semantic {
            diagnostics: checked.diagnostics,
        });
    }
    let mut remaining = limits.max_type_nodes;
    for ts in [&checked.expression_types, &checked.world.types] {
        type_budget(ts.values(), limits, &mut remaining)?;
        for (key, ty) in ts {
            metadata(&key, &mut bytes)?;
            metadata(ty, &mut bytes)?;
        }
    }
    type_budget(
        checked.world.function_results.values(),
        limits,
        &mut remaining,
    )?;
    metadata(&checked.world.function_results, &mut bytes)?;
    for vars in checked.world.calls.values() {
        type_budget(vars.values(), limits, &mut remaining)?;
        metadata(vars, &mut bytes)?;
    }
    for row in checked.world.handler_effects.values() {
        type_budget(
            row.instances.iter().flat_map(|e| &e.args),
            limits,
            &mut remaining,
        )?;
        metadata(row, &mut bytes)?;
    }
    metadata(&checked.world.elaboration, &mut bytes)?;
    for places in checked.world.moves.values() {
        metadata(places, &mut bytes)?;
    }
    Ok(CheckedSource {
        source: Arc::from(source),
        source_hash: *blake3::hash(source.as_bytes()).as_bytes(),
        parsed,
        checked,
    })
}

/// Lexical preflight scaled by the AST profile that bounds the parse right
/// after it. The default editor profile keeps the fixed documentation
/// bounds exactly; a larger profile (Lens) admits proportionally longer
/// expression runs, more conditionals and more functions.
fn preflight_limits(limits: AnalysisLimits) -> vesper_doc::PreflightLimits {
    let fixed = vesper_doc::PreflightLimits::default();
    vesper_doc::PreflightLimits {
        max_weighted_segment: (limits.max_ast_nodes / 8).clamp(fixed.max_weighted_segment, 16_384),
        max_nesting: limits.max_depth.clamp(fixed.max_nesting, 64),
        max_conditionals: (limits.max_ast_nodes / 32).clamp(fixed.max_conditionals, 4096),
        max_functions: (limits.max_ast_nodes / 16).clamp(fixed.max_functions, 4096),
        max_tokens: fixed.max_tokens,
    }
}
fn editor_ast_guard(module: &crate::ast::Module, limits: AnalysisLimits) -> Result<(), String> {
    if module.items.len() > limits.max_ast_nodes {
        return Err("parsed AST node/depth budget exceeded".into());
    }
    let items = module.items.iter().collect::<Vec<_>>();
    ast_items_guard(
        &items,
        &module.trait_bounds,
        module.model_uses.len(),
        limits,
    )
}
/// Same immutable AST/inference gate for source-matched recovery components,
/// before any owned component Module is cloned for the normal checker.
pub(super) fn recovery_items_guard(
    items: &[&Item],
    limits: AnalysisLimits,
) -> Result<(), AnalysisFailure> {
    limits.validate()?;
    ast_items_guard(items, &[], 0, limits).map_err(guard_failure)?;
    let mut bytes = limits.max_metadata_bytes;
    metadata(&items, &mut bytes)
}
fn ast_items_guard(
    items: &[&Item],
    trait_bounds: &[TraitBoundSyntax],
    model_uses: usize,
    limits: AnalysisLimits,
) -> Result<(), String> {
    use crate::ast::{
        Clause, Expr, ExprKind as E, Function, Item, Pattern, PatternKind as P, Statement,
    };
    enum Node<'a> {
        Item(&'a Item),
        Function(&'a Function),
        Type(&'a Type),
        Effects(&'a Effects),
        Expr(&'a Expr),
        Pattern(&'a Pattern),
        Clause(&'a Clause),
    }
    let mut generic_values = BTreeSet::new();
    let mut generic_constructors: BTreeSet<String> = [
        "Some",
        "None",
        "Ok",
        "Err",
        "Option::Some",
        "Option::None",
        "Result::Ok",
        "Result::Err",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    for item in items.iter().copied() {
        match item {
            Item::Function(f) if !f.generics.is_empty() => {
                generic_values.insert(f.name.clone());
            }
            Item::Impl {
                ty,
                generics,
                methods,
            } => {
                for f in methods {
                    if !generics.is_empty() || !f.generics.is_empty() {
                        generic_values.insert(f.name.clone());
                        generic_values.insert(format!("{}::{}", ty.name(), f.name));
                    }
                }
            }
            Item::Adt(a) if !a.generics.is_empty() => {
                generic_constructors.insert(a.name.clone());
                for v in &a.variants {
                    generic_constructors.insert(v.name.clone());
                    generic_constructors.insert(format!("{}::{}", a.name, v.name));
                }
            }
            Item::Trait(t) => {
                for f in &t.methods {
                    if !t.generics.is_empty() || !f.generics.is_empty() {
                        generic_values.insert(f.name.clone());
                        generic_values.insert(format!("{}::{}", t.name, f.name));
                    }
                }
            }
            Item::Conformance(c) => {
                if !c.generics.is_empty() {
                    return Err(
                        "generic conformance inference is unsupported before checking".into(),
                    );
                }
                for f in &c.methods {
                    if !f.generics.is_empty() {
                        generic_values.insert(f.name.clone());
                        generic_values.insert(format!("{}::{}", c.self_ty.name(), f.name));
                        generic_values.insert(format!("{}::{}", c.trait_ref.name, f.name));
                    }
                }
            }
            _ => (),
        }
    }
    let mut has_tuple_growth = false;
    let mut has_generic_growth = false;
    let mut allowed_closures = BTreeSet::new();
    let mut stack: Vec<_> = items
        .iter()
        .copied()
        .map(|item| (Node::Item(item), 0usize))
        .collect();
    for bound in trait_bounds {
        for arg in &bound.trait_ref.args {
            stack.push((Node::Type(arg), 0));
        }
    }
    let mut count = model_uses
        .checked_add(trait_bounds.len())
        .ok_or("analysis AST metadata overflow")?;
    if count > limits.max_ast_nodes {
        return Err("analysis AST metadata budget exceeded".into());
    }
    while let Some((node, depth)) = stack.pop() {
        count += 1;
        if count > limits.max_ast_nodes || depth > limits.max_depth {
            return Err("parsed AST node/depth budget exceeded".into());
        }
        let next = depth + 1;
        if let Node::Type(ty) = &node {
            printed_type(ty, limits).map_err(|e| e.to_string())?;
        }
        if stack.len() > limits.max_ast_nodes {
            return Err("analysis pending AST node budget exceeded".into());
        }
        match node {
            Node::Item(item) => match item {
                Item::Adt(a) => {
                    count = count
                        .checked_add(a.variants.len() + a.generics.len())
                        .ok_or("analysis AST metadata overflow")?;
                    if count > limits.max_ast_nodes {
                        return Err("analysis AST metadata budget exceeded".into());
                    }
                    for f in a.variants.iter().flat_map(|v| &v.fields) {
                        stack.push((Node::Type(&f.ty), next));
                    }
                }
                Item::Function(f) => stack.push((Node::Function(f), next)),
                Item::Effect(e) => {
                    if e.generics.len() > 64 {
                        return Err("analysis effect generic count limit exceeded".into());
                    }
                    count = count
                        .checked_add(e.generics.len())
                        .ok_or("analysis AST metadata overflow")?;
                    for f in &e.ops {
                        stack.push((Node::Function(f), next));
                    }
                }
                Item::Impl { ty, methods, .. } => {
                    stack.push((Node::Type(ty), next));
                    for f in methods {
                        stack.push((Node::Function(f), next));
                    }
                }
                Item::Trait(t) => {
                    for f in &t.methods {
                        stack.push((Node::Function(f), next));
                    }
                }
                Item::Conformance(c) => {
                    stack.push((Node::Type(&c.self_ty), next));
                    for t in &c.trait_ref.args {
                        stack.push((Node::Type(t), next));
                    }
                    for b in &c.assoc {
                        stack.push((Node::Type(&b.ty), next));
                    }
                    for w in &c.where_clauses {
                        stack.push((Node::Type(&w.ty), next));
                        for t in &w.trait_ref.args {
                            stack.push((Node::Type(t), next));
                        }
                    }
                    for f in &c.methods {
                        stack.push((Node::Function(f), next));
                    }
                }
            },
            Node::Function(f) => {
                if f.params.len() > 64 || f.generics.len() > 64 {
                    return Err("analysis function parameter/generic count limit exceeded".into());
                }
                count = count
                    .checked_add(f.params.len() + f.generics.len())
                    .ok_or("analysis AST metadata overflow")?;
                if count > limits.max_ast_nodes {
                    return Err("analysis AST metadata budget exceeded".into());
                }
                if matches!(f.result, Type::Function { .. })
                    && let Some(Expr {
                        kind:
                            E::Block {
                                tail: Some(tail), ..
                            },
                        ..
                    }) = &f.body
                    && matches!(tail.kind, E::Closure { .. })
                {
                    allowed_closures.insert((tail.span.start, tail.span.end));
                }
                for p in &f.params {
                    for path in &p.projections {
                        count = count
                            .checked_add(path.len() + 1)
                            .ok_or("analysis AST metadata overflow")?;
                        if count > limits.max_ast_nodes {
                            return Err("analysis selector metadata budget exceeded".into());
                        }
                    }
                    stack.push((Node::Type(&p.ty), next));
                }
                stack.push((Node::Type(&f.result), next));
                stack.push((Node::Effects(&f.effects), next));
                if let Some(e) = &f.body {
                    stack.push((Node::Expr(e), next));
                }
            }
            Node::Type(t) => match t {
                Type::Named(_, ts) | Type::Tuple(ts) => {
                    for t in ts {
                        stack.push((Node::Type(t), next));
                    }
                }
                Type::Function {
                    params,
                    result,
                    effects,
                    ..
                } => {
                    for (_, t) in params {
                        stack.push((Node::Type(t), next));
                    }
                    stack.push((Node::Type(result), next));
                    stack.push((Node::Effects(effects), next));
                }
                Type::Row(e) => stack.push((Node::Effects(e), next)),
                Type::Infer | Type::IntLiteral(_) | Type::PartITerm(_) => (),
            },
            Node::Effects(e) => {
                if e.instances.len() > 64 {
                    return Err("analysis effect instance count limit exceeded".into());
                }
                count = count
                    .checked_add(e.instances.len())
                    .ok_or("analysis AST metadata overflow")?;
                if count > limits.max_ast_nodes {
                    return Err("analysis AST metadata budget exceeded".into());
                }
                for effect in &e.instances {
                    for t in &effect.args {
                        stack.push((Node::Type(t), next));
                    }
                }
            }
            Node::Pattern(p) => match &p.kind {
                P::Tuple(ps) => {
                    for p in ps {
                        stack.push((Node::Pattern(p), next));
                    }
                }
                P::Constructor { fields, .. } => {
                    for (_, p) in fields {
                        stack.push((Node::Pattern(p), next));
                    }
                }
                _ => (),
            },
            Node::Clause(c) => {
                for p in &c.pats {
                    stack.push((Node::Pattern(p), next));
                }
                stack.push((Node::Expr(&c.body), next));
            }
            Node::Expr(e) => match &e.kind {
                E::Literal(_) => (),
                E::Name(name) => {
                    if generic_values.contains(name) {
                        return Err(
                            "generic value/constructor inference is unsupported before checking"
                                .into(),
                        );
                    }
                    // Generic constructors infer their arguments locally; the
                    // growth envelope bounds them before the checker runs.
                    has_generic_growth |= generic_constructors.contains(name);
                }
                E::Tuple(es) => {
                    has_tuple_growth |= !es.is_empty();
                    for e in es {
                        stack.push((Node::Expr(e), next));
                    }
                }
                E::Struct { name, fields, .. } => {
                    has_generic_growth |= generic_constructors.contains(name);
                    for (_, e) in fields {
                        stack.push((Node::Expr(e), next));
                    }
                }
                E::Block { statements, tail } => {
                    for s in statements {
                        match s {
                            Statement::Let { pat, ty, value, .. } => {
                                if matches!(ty, Type::Function { .. })
                                    && matches!(value.kind, E::Closure { .. })
                                {
                                    allowed_closures.insert((value.span.start, value.span.end));
                                }
                                stack.push((Node::Pattern(pat), next));
                                stack.push((Node::Type(ty), next));
                                stack.push((Node::Expr(value), next));
                            }
                            Statement::Expr(e) => stack.push((Node::Expr(e), next)),
                        }
                    }
                    if let Some(e) = tail {
                        stack.push((Node::Expr(e), next));
                    }
                }
                E::Call {
                    callee,
                    types,
                    args,
                } => {
                    stack.push((Node::Expr(callee), next));
                    for t in types {
                        stack.push((Node::Type(t), next));
                    }
                    for a in args {
                        stack.push((Node::Expr(&a.expr), next));
                    }
                }
                E::Field(_, name) if generic_values.contains(name) => {
                    return Err("generic method inference is unsupported before checking".into());
                }
                E::Field(e, _) | E::Try(e) | E::Unary(_, e) => stack.push((Node::Expr(e), next)),
                E::Index(a, b) | E::Binary(_, a, b) | E::Assign(_, a, b) => {
                    stack.push((Node::Expr(a), next));
                    stack.push((Node::Expr(b), next));
                }
                E::If {
                    condition,
                    then,
                    otherwise,
                } => {
                    stack.push((Node::Expr(condition), next));
                    stack.push((Node::Expr(then), next));
                    if let Some(e) = otherwise {
                        stack.push((Node::Expr(e), next));
                    }
                }
                E::Match { value, arms } => {
                    stack.push((Node::Expr(value), next));
                    for (p, e) in arms {
                        stack.push((Node::Pattern(p), next));
                        stack.push((Node::Expr(e), next));
                    }
                }
                E::Loop(e) => stack.push((Node::Expr(e), next)),
                E::Break(v) | E::Return(v) => {
                    if let Some(e) = v {
                        stack.push((Node::Expr(e), next));
                    }
                }
                E::Continue => {}
                E::Range { start, end, .. } => {
                    stack.push((Node::Expr(start), next));
                    stack.push((Node::Expr(end), next));
                }
                E::For { pat, iter, body } => {
                    stack.push((Node::Pattern(pat), next));
                    stack.push((Node::Expr(iter), next));
                    stack.push((Node::Expr(body), next));
                }
                E::Closure {
                    params,
                    result,
                    effects,
                    body,
                    ..
                } => {
                    if !allowed_closures.contains(&(e.span.start, e.span.end)) {
                        return Err("inferred closure growth is unsupported without a direct complete arrow annotation".into());
                    }
                    for p in params {
                        stack.push((Node::Type(&p.ty), next));
                    }
                    stack.push((Node::Type(result), next));
                    stack.push((Node::Effects(effects), next));
                    stack.push((Node::Expr(body), next));
                }
                E::Handle {
                    effect,
                    state,
                    body,
                    ret,
                    ops,
                } => {
                    for t in &effect.args {
                        stack.push((Node::Type(t), next));
                    }
                    if let Some((p, e)) = state {
                        stack.push((Node::Pattern(p), next));
                        stack.push((Node::Expr(e), next));
                    }
                    stack.push((Node::Expr(body), next));
                    stack.push((Node::Clause(ret), next));
                    for c in ops {
                        stack.push((Node::Clause(c), next));
                    }
                }
            },
        }
    }
    if has_tuple_growth || has_generic_growth {
        tuple_growth::guard(items, limits)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn private_snapshot_retains_actual_source_hash_ast_world_and_doc_facts() {
        let text = "/// scalar docs\nfn value()->i64{42}";
        let snapshot = check_source(text, AnalysisLimits::default()).unwrap();
        assert_eq!(snapshot.source(), text);
        assert_eq!(
            snapshot.source_hash(),
            *blake3::hash(text.as_bytes()).as_bytes()
        );
        assert!(snapshot.parsed().diagnostics.is_empty());
        assert!(snapshot.checked().diagnostics.is_empty());
        assert!(std::ptr::eq(snapshot.world(), &snapshot.checked().world));
        let doc =
            super::super::doc::document_checked(&snapshot, vesper_doc::Limits::default()).unwrap();
        let old = super::super::doc::document_source(text, vesper_doc::Limits::default()).unwrap();
        assert_eq!(
            serde_json::to_value(doc).unwrap(),
            serde_json::to_value(old).unwrap()
        );
        let changed =
            check_source(&format!("{text}\n// comment"), AnalysisLimits::default()).unwrap();
        assert_ne!(snapshot.source_hash(), changed.source_hash());
    }
    #[test]
    fn parse_semantic_and_resources_never_publish_snapshots() {
        assert!(matches!(
            check_source("fn broken(", AnalysisLimits::default()),
            Err(AnalysisFailure::Parse { .. })
        ));
        let failure = check_source("fn f()->i64{true}", AnalysisLimits::default()).unwrap_err();
        assert!(matches!(failure, AnalysisFailure::Semantic { .. }));
        assert!(!failure.diagnostics().is_empty());
        for limits in [
            AnalysisLimits {
                max_source_bytes: 1,
                ..AnalysisLimits::default()
            },
            AnalysisLimits {
                max_ast_nodes: 1,
                ..AnalysisLimits::default()
            },
            AnalysisLimits {
                max_type_nodes: 1,
                ..AnalysisLimits::default()
            },
            AnalysisLimits {
                max_metadata_bytes: 1,
                ..AnalysisLimits::default()
            },
            AnalysisLimits {
                max_depth: 0,
                ..AnalysisLimits::default()
            },
        ] {
            assert!(
                matches!(
                    check_source("fn f()->i64{1}", limits),
                    Err(AnalysisFailure::Resource { .. })
                ),
                "{limits:?}"
            );
        }
        assert!(matches!(
            check_source(
                "fn f()->i64{true}",
                AnalysisLimits {
                    max_diagnostic_bytes: 1,
                    ..AnalysisLimits::default()
                }
            ),
            Err(AnalysisFailure::Resource { .. })
        ));
        let long = format!("fn {}(){{}}", "x".repeat(257));
        assert!(matches!(
            check_source(&long, AnalysisLimits::default()),
            Err(AnalysisFailure::Resource { .. })
        ));
    }
    #[test]
    fn inferred_aggregate_and_nominal_growth_fail_before_checker() {
        let mut tuple = "fn main(){let x=0;".to_owned();
        for _ in 0..25 {
            tuple.push_str("let x=(x,x);");
        }
        tuple.push('}');
        let parsed_tuple = parser::parse(&tuple);
        assert!(parsed_tuple.diagnostics.is_empty());
        assert!(
            editor_ast_guard(&parsed_tuple.module, AnalysisLimits::default())
                .unwrap_err()
                .contains("before checking")
        );
        assert!(matches!(
            check_source(&tuple, AnalysisLimits::default()),
            Err(AnalysisFailure::Resource { .. })
        ));
        let mut dag = "copy struct D0{x:i64}".to_owned();
        for i in 1..15 {
            dag.push_str(&format!("copy struct D{i}{{a:D{},b:D{}}}", i - 1, i - 1));
        }
        dag.push_str("fn main(){}");
        assert!(matches!(
            check_source(&dag, AnalysisLimits::default()),
            Err(AnalysisFailure::Resource { .. })
        ));
        // Zero-argument metadata still consumes the editor AST/count profile;
        // exercise guards directly without invoking a checker on hostile input.
        let row = format!(
            "effect E{{fn e();}} fn f() eff[{}]{{}}",
            vec!["E"; 65].join(",")
        );
        let parsed = parser::parse(&row);
        assert!(parsed.diagnostics.is_empty());
        assert!(editor_ast_guard(&parsed.module, AnalysisLimits::default()).is_err());
        let generic_method =
            "trait Dup{fn dup[T:mod copy](in self,in x:T)->(T,T);} fn f(){Dup::dup(0);}";
        let parsed = parser::parse(generic_method);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        assert!(editor_ast_guard(&parsed.module, AnalysisLimits::default()).is_err());
        let uses = "use model M;".repeat(2049);
        let parsed = parser::parse(&uses);
        assert!(parsed.diagnostics.is_empty());
        assert!(editor_ast_guard(&parsed.module, AnalysisLimits::default()).is_err());
        let recursive = "copy struct Node{x:Node} fn main(){}";
        assert!(matches!(
            check_source(recursive, AnalysisLimits::default()),
            Err(AnalysisFailure::Unsupported { .. })
        ));
    }
    #[test]
    fn tuple_header_and_annotation_holes_refuse_in_direct_preflight() {
        for source in [
            "fn grow()->_{(0,0)} fn main(){let x=grow;(x,x);}",
            "fn f(in p:(_,i64)){(p,p);}",
            "fn f(){let x:(_,i64)=(true,42);(x,x);}",
        ] {
            let parsed = parser::parse(source);
            assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
            assert!(
                editor_ast_guard(&parsed.module, AnalysisLimits::default())
                    .unwrap_err()
                    .contains("unsupported before checking")
            );
        }
        let parsed = parser::parse("fn f()->(i64,i64){let x=42;(x,x)}");
        assert!(parsed.diagnostics.is_empty());
        editor_ast_guard(&parsed.module, AnalysisLimits::default()).unwrap();
    }
    #[test]
    fn scalar_inference_and_complete_latent_arrow_are_supported() {
        assert!(matches!(
            check_source("fn value()->_{42}", AnalysisLimits::default()),
            Err(AnalysisFailure::Semantic { .. })
        ));
        let snapshot=check_source("linear effect Ask{fn ask()->i64;} fn make()->fn()->i64 eff[Ask]{|| eff[Ask] Ask::ask()}",AnalysisLimits::default()).unwrap();
        let actual = &snapshot.world().function_results["make"];
        assert!(matches!(actual, Type::Function { .. }));
        let prefix = "linear effect Ask{fn ask()->i64;} fn make()->fn()->i64 eff[Ask]";
        let effectful = check_source(
            &format!("{prefix}{{|| Ask::ask()}}"),
            AnalysisLimits::default(),
        )
        .unwrap();
        let pure = check_source(&format!("{prefix}{{|| 0}}"), AnalysisLimits::default()).unwrap();
        assert_eq!(
            effectful.world().functions["make"].result,
            pure.world().functions["make"].result
        );
        assert_ne!(
            effectful.world().function_results["make"],
            pure.world().function_results["make"]
        );
    }
    #[test]
    fn printed_types_and_diagnostics_have_explicit_metadata_limits() {
        let text = "copy struct SomeLongType{x:i64} fn f(in x:SomeLongType)->SomeLongType{x}";
        assert!(matches!(
            check_source(
                text,
                AnalysisLimits {
                    max_printed_type_bytes: 4,
                    ..AnalysisLimits::default()
                }
            ),
            Err(AnalysisFailure::Resource { .. })
        ));
        let source = (0..8)
            .map(|i| format!("fn f{i}()->i64{{true}} "))
            .collect::<String>();
        assert!(matches!(
            check_source(
                &source,
                AnalysisLimits {
                    max_diagnostics: 2,
                    ..AnalysisLimits::default()
                }
            ),
            Err(AnalysisFailure::Resource { .. })
        ));
    }
}

#[cfg(test)]
mod diagnostic_bound_tests {
    use super::*;
    const SOURCE: &str = "a🙂z\n";
    fn fixture() -> Diagnostic {
        Diagnostic::new("E1234", "primary 🙂", 1..5)
            .with_related(0..1, "first")
            .with_related(5..6, "last 🙂")
            .with_help("preserve the actual source")
    }
    fn occupied_bytes(diagnostics: &[Diagnostic]) -> usize {
        diagnostics
            .iter()
            .map(|d| {
                core::mem::size_of::<Diagnostic>()
                    + d.code.len()
                    + d.message.len()
                    + d.related.len() * core::mem::size_of::<DiagnosticLabel>()
                    + d.related
                        .iter()
                        .map(|label| label.message.len())
                        .sum::<usize>()
                    + d.help.as_ref().map_or(0, String::len)
            })
            .sum()
    }
    fn resource_failure(result: Result<(), AnalysisFailure>) {
        assert!(matches!(result, Err(AnalysisFailure::Resource { .. })));
    }
    #[test]
    fn exact_aggregate_logical_metadata_boundary_preserves_all_ordered_labels_and_help() {
        let diagnostics = [fixture(), fixture()];
        let original = diagnostics.clone();
        let bytes = occupied_bytes(&diagnostics);
        let limits = AnalysisLimits {
            max_diagnostics: 2,
            max_diagnostic_bytes: bytes,
            ..AnalysisLimits::default()
        };
        diagnostics_bounded(&diagnostics, SOURCE, limits).unwrap();
        resource_failure(diagnostics_bounded(
            &diagnostics,
            SOURCE,
            AnalysisLimits {
                max_diagnostic_bytes: bytes - 1,
                ..limits
            },
        ));
        assert_eq!(diagnostics, original);
        assert_eq!(
            diagnostics[0]
                .related
                .iter()
                .map(|l| l.span.clone())
                .collect::<Vec<_>>(),
            [0..1, 5..6]
        );
        assert_eq!(
            diagnostics[0].help.as_deref(),
            Some("preserve the actual source")
        );
        // Byte length, not Unicode scalar count, is the accounted text quantity.
        let all_text_chars = diagnostics
            .iter()
            .map(|d| {
                d.code.chars().count()
                    + d.message.chars().count()
                    + d.related
                        .iter()
                        .map(|l| l.message.chars().count())
                        .sum::<usize>()
                    + d.help.as_ref().unwrap().chars().count()
            })
            .sum::<usize>();
        let fixed =
            2 * core::mem::size_of::<Diagnostic>() + 4 * core::mem::size_of::<DiagnosticLabel>();
        resource_failure(diagnostics_bounded(
            &diagnostics,
            SOURCE,
            AnalysisLimits {
                max_diagnostic_bytes: fixed + all_text_chars,
                ..limits
            },
        ));
    }
    #[test]
    fn every_primary_and_secondary_span_is_strict_and_utf8_safe() {
        let bad_spans = [
            Span { start: 5, end: 1 },
            0..SOURCE.len() + 1,
            0..usize::MAX,
            2..5,
            1..4,
        ];
        for span in bad_spans {
            let mut primary = fixture();
            primary.span = span.clone();
            resource_failure(diagnostics_bounded(
                &[primary],
                SOURCE,
                AnalysisLimits::default(),
            ));
            let mut secondary = fixture();
            secondary.related[1].span = span;
            resource_failure(diagnostics_bounded(
                &[secondary],
                SOURCE,
                AnalysisLimits::default(),
            ));
        }
        let eof = Diagnostic::new("E", "EOF", SOURCE.len()..SOURCE.len())
            .with_related(0..0, "origin")
            .with_related(SOURCE.len()..SOURCE.len(), "end");
        diagnostics_bounded(&[eof], SOURCE, AnalysisLimits::default()).unwrap();
    }
    #[test]
    fn oversized_secondary_help_and_fixed_metadata_fail_without_partial_success() {
        let limits = AnalysisLimits::default();
        let mut label = fixture();
        label.related[0].message = "x".repeat(limits.max_diagnostic_bytes + 1);
        resource_failure(diagnostics_bounded(&[fixture(), label], SOURCE, limits));
        let help = fixture().with_help("x".repeat(limits.max_diagnostic_bytes + 1));
        resource_failure(diagnostics_bounded(&[fixture(), help], SOURCE, limits));
        let mut many = Diagnostic::new("E", "", 0..0);
        for _ in 0..MAX_RELATED_LABELS_PER_DIAGNOSTIC + 1 {
            many = many.with_related(0..0, "");
        }
        resource_failure(diagnostics_bounded(&[many], SOURCE, limits));
        let mut exact = Diagnostic::new("E", "", 0..0);
        for _ in 0..MAX_RELATED_LABELS_PER_DIAGNOSTIC {
            exact = exact.with_related(0..0, "");
        }
        diagnostics_bounded(std::slice::from_ref(&exact), SOURCE, limits).unwrap();
        resource_failure(diagnostics_bounded(
            &[exact],
            SOURCE,
            AnalysisLimits {
                max_diagnostic_bytes: 1,
                ..limits
            },
        ));
        resource_failure(diagnostics_bounded(
            &[fixture(), fixture()],
            SOURCE,
            AnalysisLimits {
                max_diagnostics: 1,
                ..limits
            },
        ));
    }
    #[test]
    fn aggregate_text_is_not_a_per_label_or_per_diagnostic_allowance() {
        let mut d = Diagnostic::new("E", "", 0..0);
        d = d
            .with_related(0..0, "x".repeat(100))
            .with_related(0..0, "x".repeat(100))
            .with_help("x".repeat(100));
        let fixed =
            core::mem::size_of::<Diagnostic>() + 2 * core::mem::size_of::<DiagnosticLabel>() + 1;
        resource_failure(diagnostics_bounded(
            &[d],
            SOURCE,
            AnalysisLimits {
                max_diagnostic_bytes: fixed + 299,
                ..AnalysisLimits::default()
            },
        ));
        let diagnostics = [fixture(), fixture()];
        let one = occupied_bytes(&diagnostics[..1]);
        resource_failure(diagnostics_bounded(
            &diagnostics,
            SOURCE,
            AnalysisLimits {
                max_diagnostic_bytes: one,
                ..AnalysisLimits::default()
            },
        ));
    }
    #[test]
    fn accounting_overflow_returns_resource_without_allocating_hostile_payloads() {
        let mut bytes = usize::MAX;
        resource_failure(charge_diagnostic_bytes(&mut bytes, 1, usize::MAX));
        resource_failure(diagnostics_bounded(
            &[],
            "",
            AnalysisLimits {
                max_diagnostics: usize::MAX,
                ..AnalysisLimits::default()
            },
        ));
        let source = "fn f()->i64{true}";
        assert!(matches!(
            check_source(
                source,
                AnalysisLimits {
                    max_diagnostic_bytes: 1,
                    ..AnalysisLimits::default()
                }
            ),
            Err(AnalysisFailure::Resource { .. })
        ));
        let snapshot = check_source("fn f()->i64{1}", AnalysisLimits::default()).unwrap();
        assert!(snapshot.checked().diagnostics.is_empty());
    }
}
