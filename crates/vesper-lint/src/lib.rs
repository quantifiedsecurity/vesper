//! Conservative lint engine over trusted compiler-produced typed facts.
//!
//! The facade must parse/check/lower actual source before constructing these
//! DTOs. They are inspection data, not certificates accepted from plugins or
//! untrusted JSON. This leaf has no dependency on the compiler facade.
// The seed build (the compiler's copy) stays safe. The port-backed build
// links the Vesper port through the generated binding, which calls the C ABI.
#![cfg_attr(not(vesper_port), forbid(unsafe_code))]
#![cfg_attr(vesper_port, deny(unsafe_code))]
pub mod policy;
// Generated and committed, but kept outside src/ so formatters, which check
// every file under src/, never reflow it (see the porting recipe).
#[cfg(vesper_port)]
#[allow(unsafe_code)]
#[rustfmt::skip]
#[path = "../port/binding.rs"]
mod port_binding;
#[cfg(vesper_port)]
mod port;

/// Which build this is: `"vesper"` for `vesper-lint` with the `vesper-port`
/// feature, `"rust"` otherwise (and for the seed copy `vesper-lint-seed`
/// that the compiler links).
pub const IMPLEMENTATION: &str = if cfg!(vesper_port) { "vesper" } else { "rust" };

/// Live allocations of the port's runtime, for leak tests.
#[cfg(vesper_port)]
#[doc(hidden)]
pub fn port_live_allocations() -> i64 {
    port::live_allocations()
}

/// The number of words the port's encoding of `program` takes (for the
/// benchmark's boundary cost).
#[cfg(vesper_port)]
#[doc(hidden)]
pub fn port_encoded_words(program: &CheckedProgram) -> usize {
    let e = port::encode(program);
    e.words.len() + e.blob.len()
}

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use vesper_core::ast::{Effect, Effects, Function, Param, Pass, Span, Type, substitute};

/// The checked facts lint reads. Serializable so a test can take them from
/// the shipped compiler (`vesper tool-facts lint`, #2838).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CheckedProgram {
    pub functions: BTreeMap<String, FunctionFacts>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FunctionFacts {
    pub declaration: Function,
    pub actions: Vec<Action>,
    pub parameters: Vec<ParameterFacts>,
    pub source_owned: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ParameterFacts {
    pub parameter: Param,
    pub struct_fields: Vec<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Action {
    /// Parent effect of a resolved operation, with checker-inferred type args.
    Perform(Effect),
    /// Resolved direct call and the actual generic substitution at its span.
    Call {
        callee: String,
        substitutions: BTreeMap<String, Type>,
    },
    /// Effective checked selector, including the callee's projection selectors.
    Access {
        root: String,
        path: Vec<String>,
        pass: Pass,
        moves_noncopy: bool,
    },
    /// Unknown indirect/closure/handler/open-row evidence prevents inference.
    Opaque(String),
}
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub functions: usize,
    pub actions: usize,
    pub work: usize,
    pub call_depth: usize,
}
/// The ceilings of [`Limits`].
pub const MAX_FUNCTIONS: usize = 256;
pub const MAX_ACTIONS: usize = 16384;
pub const MAX_WORK: usize = 1_000_000;
pub const MAX_CALL_DEPTH: usize = 64;
/// The per-function and per-type sizes [`analyze`] checks.
const MAX_EFFECTS: usize = 64;
const MAX_PARAMS: usize = 128;
const MAX_GENERICS: usize = 64;
const MAX_STRUCT_FIELDS: usize = 128;
const MAX_SUBSTITUTIONS: usize = 64;
const MAX_PROJECTION_DEPTH: usize = 32;
const MAX_TYPE_DEPTH: usize = 32;
const MAX_TYPE_NODES: usize = 512;
const MAX_TYPE_ARGS: usize = 512;
const MAX_EFFECT_ARGS: usize = 64;
/// The limits of [`apply_edits`].
const MAX_EDITS: usize = 8192;
const MAX_EDIT_BYTES: usize = 262144;

impl Default for Limits {
    fn default() -> Self {
        Self {
            functions: 256,
            actions: 16384,
            work: 1_000_000,
            call_depth: 64,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LintError(pub &'static str);
impl std::fmt::Display for LintError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}
impl std::error::Error for LintError {}
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FindingKind {
    FieldShorthand {
        field: String,
    },
    UnusedEffectCapability {
        effect: Effect,
        effect_index: usize,
    },
    OverbroadInoutProjection {
        parameter: String,
        mutable_paths: Vec<Vec<String>>,
        read_paths: Vec<Vec<String>>,
    },
    /// `L0103`: an `inout` parameter that is never written. Produced only by
    /// the Vesper port's [`analyze_modes`] (#1888); diagnostic only.
    OverlyRestrictiveMode {
        parameter: String,
    },
}
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct Finding {
    pub code: String,
    pub function: String,
    pub span: Span,
    pub message: String,
    pub detail: FindingKind,
}
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct Skipped {
    pub function: String,
    pub reason: String,
}
#[derive(Clone, Debug, Serialize)]
pub struct LintReport {
    pub findings: Vec<Finding>,
    pub skipped: Vec<Skipped>,
    pub work: usize,
}
struct Budget {
    remaining: usize,
    used: usize,
    depth: usize,
}
impl Budget {
    fn tick(&mut self) -> Result<(), LintError> {
        self.remaining = self
            .remaining
            .checked_sub(1)
            .ok_or(LintError("lint work limit"))?;
        self.used += 1;
        Ok(())
    }
}

/// Analyze only actual resolved facts; all comparisons preserve full labels and
/// structural type arguments. No stringified type/name-set authority is used.
pub fn analyze(program: &CheckedProgram, limits: Limits) -> Result<LintReport, LintError> {
    #[cfg(vesper_port)]
    return port::analyze(program, limits);
    #[cfg(not(vesper_port))]
    analyze_rust(program, limits)
}
#[cfg_attr(vesper_port, allow(dead_code))]
/// The Vesper-only rules (`L0103`, #1888) over the same facts and limits as
/// [`analyze`]. Only the port build (`vesper-port`) has them; the work count
/// is the port's own.
#[cfg(vesper_port)]
pub fn analyze_modes(program: &CheckedProgram, limits: Limits) -> Result<LintReport, LintError> {
    port::analyze_modes(program, limits)
}

fn analyze_rust(program: &CheckedProgram, limits: Limits) -> Result<LintReport, LintError> {
    if limits.functions == 0
        || limits.functions > MAX_FUNCTIONS
        || limits.actions == 0
        || limits.actions > MAX_ACTIONS
        || limits.work == 0
        || limits.work > MAX_WORK
        || limits.call_depth == 0
        || limits.call_depth > MAX_CALL_DEPTH
    {
        return Err(LintError("invalid lint limits"));
    }
    if program.functions.len() > limits.functions {
        return Err(LintError("function limit"));
    }
    let mut count = 0usize;
    for f in program.functions.values() {
        count = count
            .checked_add(f.actions.len())
            .ok_or(LintError("action count overflow"))?;
        if count > limits.actions
            || f.declaration.effects.instances.len() > MAX_EFFECTS
            || f.parameters.len() > MAX_PARAMS
        {
            return Err(LintError("fact limit"));
        }
        if f.declaration.params.len() > MAX_PARAMS || f.declaration.generics.len() > MAX_GENERICS {
            return Err(LintError("signature size limit"));
        }
        validate_type(&f.declaration.result)?;
        for parameter in &f.declaration.params {
            validate_type(&parameter.ty)?;
        }
        for parameter in &f.parameters {
            validate_type(&parameter.parameter.ty)?;
            if parameter.struct_fields.len() > MAX_STRUCT_FIELDS {
                return Err(LintError("struct field limit"));
            }
        }
        for effect in &f.declaration.effects.instances {
            validate_effect(effect)?;
        }
        for action in &f.actions {
            match action {
                Action::Perform(effect) => validate_effect(effect)?,
                Action::Call { substitutions, .. } => {
                    if substitutions.len() > MAX_SUBSTITUTIONS {
                        return Err(LintError("substitution limit"));
                    }
                    for ty in substitutions.values() {
                        validate_type(ty)?;
                    }
                }
                Action::Access { path, .. } => {
                    if path.len() > MAX_PROJECTION_DEPTH {
                        return Err(LintError("projection depth limit"));
                    }
                }
                Action::Opaque(_) => (),
            }
        }
    }
    let mut budget = Budget {
        remaining: limits.work,
        used: 0,
        depth: limits.call_depth,
    };
    let mut report = LintReport {
        findings: vec![],
        skipped: vec![],
        work: 0,
    };
    for (name, facts) in &program.functions {
        if !facts.source_owned || facts.declaration.body.is_none() {
            continue;
        }
        let mut seen = BTreeSet::new();
        match required(program, name, &mut seen, &mut budget)? {
            Ok(used) => {
                for (index, effect) in facts.declaration.effects.instances.iter().enumerate() {
                    if !used.contains(effect) {
                        report.findings.push(Finding {
                            code: "L0102".into(),
                            function: name.clone(),
                            span: facts.declaration.span.clone(),
                            message: format!("unused effect capability {}", display_effect(effect)),
                            detail: FindingKind::UnusedEffectCapability {
                                effect: effect.clone(),
                                effect_index: index,
                            },
                        });
                    }
                }
            }
            Err(reason) => report.skipped.push(Skipped {
                function: name.clone(),
                reason,
            }),
        }
        projection_findings(name, facts, &mut report.findings, &mut budget)?;
    }
    report.work = budget.used;
    Ok(report)
}
fn validate_type(ty: &Type) -> Result<(), LintError> {
    let mut stack = vec![(ty, 0usize)];
    let mut nodes = 0usize;
    while let Some((ty, depth)) = stack.pop() {
        nodes += 1;
        if depth > MAX_TYPE_DEPTH || nodes > MAX_TYPE_NODES {
            return Err(LintError("type complexity limit"));
        }
        match ty {
            Type::Named(_, args) | Type::Tuple(args) => {
                if args.len() > MAX_TYPE_ARGS {
                    return Err(LintError("type arity limit"));
                }
                for ty in args {
                    stack.push((ty, depth + 1));
                }
            }
            Type::Function {
                params,
                result,
                effects,
                ..
            } => {
                if params.len() > MAX_PARAMS || effects.instances.len() > MAX_EFFECTS {
                    return Err(LintError("arrow shape limit"));
                }
                for (_, t) in params {
                    stack.push((t, depth + 1));
                }
                stack.push((result, depth + 1));
                for e in &effects.instances {
                    if e.args.len() > MAX_EFFECT_ARGS {
                        return Err(LintError("nested effect arity limit"));
                    }
                    for t in &e.args {
                        stack.push((t, depth + 1));
                    }
                }
            }
            Type::Row(effects) => {
                if effects.instances.len() > MAX_EFFECTS {
                    return Err(LintError("row shape limit"));
                }
                for e in &effects.instances {
                    if e.args.len() > MAX_EFFECT_ARGS {
                        return Err(LintError("nested effect arity limit"));
                    }
                    for t in &e.args {
                        stack.push((t, depth + 1));
                    }
                }
            }
            _ => (),
        }
    }
    Ok(())
}
fn validate_effect(effect: &Effect) -> Result<(), LintError> {
    if effect.args.len() > MAX_EFFECT_ARGS {
        return Err(LintError("effect arity limit"));
    }
    for ty in &effect.args {
        validate_type(ty)?;
    }
    Ok(())
}
fn opaque_type(ty: &Type) -> bool {
    match ty {
        Type::Infer
        | Type::IntLiteral(_)
        | Type::Function { .. }
        | Type::Row(_)
        | Type::PartITerm(_) => true,
        Type::Named(_, args) | Type::Tuple(args) => args.iter().any(opaque_type),
    }
}
fn resolve(row: &Effects, request: &Effect) -> Option<Effect> {
    row.instances
        .iter()
        .rev()
        .find(|e| {
            e.name == request.name
                && e.args == request.args
                && request
                    .label
                    .as_ref()
                    .is_none_or(|label| e.label.as_ref() == Some(label))
        })
        .cloned()
}
fn required(
    program: &CheckedProgram,
    name: &str,
    seen: &mut BTreeSet<String>,
    budget: &mut Budget,
) -> Result<Result<Vec<Effect>, String>, LintError> {
    budget.tick()?;
    let Some(f) = program.functions.get(name) else {
        return Ok(Err("unresolved direct callee".into()));
    };
    if f.declaration.effects.tail.is_some() || f.declaration.generics.iter().any(|g| g.row) {
        return Ok(Err("open or polymorphic effect row".into()));
    }
    if f.declaration.params.iter().any(|p| opaque_type(&p.ty)) || opaque_type(&f.declaration.result)
    {
        return Ok(Err("higher-order or unresolved signature".into()));
    }
    if f.declaration
        .effects
        .instances
        .iter()
        .flat_map(|e| &e.args)
        .any(opaque_type)
    {
        return Ok(Err("unresolved effect instance".into()));
    }
    if !f.source_owned || f.declaration.body.is_none() {
        return Ok(Ok(f.declaration.effects.instances.clone()));
    }
    if seen.len() >= budget.depth || !seen.insert(name.into()) {
        return Ok(Err("recursive or deep call graph".into()));
    }
    let mut out = Vec::new();
    let result = (|| {
        for action in &f.actions {
            budget.tick()?;
            let requested = match action {
                Action::Perform(effect) => vec![effect.clone()],
                Action::Call {
                    callee,
                    substitutions,
                } => {
                    let Some(target) = program.functions.get(callee) else {
                        return Ok(Err("unresolved direct call".into()));
                    };
                    if target
                        .declaration
                        .generics
                        .iter()
                        .any(|g| !substitutions.contains_key(&g.name))
                        || substitutions.values().any(opaque_type)
                    {
                        return Ok(Err("unresolved generic call substitution".into()));
                    }
                    match required(program, callee, seen, budget)? {
                        Ok(effects) => effects
                            .into_iter()
                            .map(|mut e| {
                                e.args = e
                                    .args
                                    .iter()
                                    .map(|t| substitute(t, substitutions))
                                    .collect();
                                e
                            })
                            .collect(),
                        Err(reason) => return Ok(Err(reason)),
                    }
                }
                Action::Opaque(reason) => return Ok(Err(reason.clone())),
                Action::Access { .. } => continue,
            };
            for request in requested {
                let Some(effect) = resolve(&f.declaration.effects, &request) else {
                    return Ok(Err(
                        "effect instance could not be mapped to caller capability".into(),
                    ));
                };
                if !out.contains(&effect) {
                    out.push(effect);
                }
            }
        }
        Ok(Ok(out))
    })();
    seen.remove(name);
    result
}
fn projection_findings(
    name: &str,
    f: &FunctionFacts,
    out: &mut Vec<Finding>,
    budget: &mut Budget,
) -> Result<(), LintError> {
    if f.actions.iter().any(|a| matches!(a, Action::Opaque(_))) {
        return Ok(());
    }
    for parameter in &f.parameters {
        let p = &parameter.parameter;
        if p.pass != Pass::Inout || !p.projections.is_empty() || parameter.struct_fields.is_empty()
        {
            continue;
        }
        let mut writes = Vec::new();
        let mut reads = Vec::new();
        let mut blocked = false;
        for action in &f.actions {
            budget.tick()?;
            if let Action::Access {
                root,
                path,
                pass,
                moves_noncopy,
            } = action
            {
                if root != &p.name {
                    continue;
                }
                if path.is_empty() || *moves_noncopy || !parameter.struct_fields.contains(&path[0])
                {
                    blocked = true;
                    break;
                }
                let target = if *pass == Pass::Inout {
                    &mut writes
                } else {
                    &mut reads
                };
                if !target.contains(path) {
                    target.push(path.clone());
                }
            }
        }
        if blocked || writes.is_empty() {
            continue;
        }
        minimize(&mut writes);
        minimize(&mut reads);
        reads.retain(|read| !writes.iter().any(|write| read.starts_with(write)));
        if parameter
            .struct_fields
            .iter()
            .all(|field| writes.iter().any(|path| path == &vec![field.clone()]))
        {
            continue;
        }
        out.push(Finding {
            code: "L0101".into(), function: name.into(), span: p.span.clone(),
            message: format!("inout {} mutates {{{}}} and reads {{{}}}; narrower signature needs caller review (diagnostic only)", p.name, display_paths(&writes), display_paths(&reads)),
            detail: FindingKind::OverbroadInoutProjection { parameter: p.name.clone(), mutable_paths: writes, read_paths: reads },
        });
    }
    Ok(())
}
fn display_effect(effect: &Effect) -> String {
    let label = effect
        .label
        .as_ref()
        .map_or(String::new(), |label| format!("{label}: "));
    let args = if effect.args.is_empty() {
        String::new()
    } else {
        format!(
            "[{}]",
            effect
                .args
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ")
        )
    };
    format!("{label}{}{args}", effect.name)
}
fn display_paths(paths: &[Vec<String>]) -> String {
    paths
        .iter()
        .map(|p| p.join("."))
        .collect::<Vec<_>>()
        .join(", ")
}

fn minimize(paths: &mut Vec<Vec<String>>) {
    paths.sort();
    let mut out: Vec<Vec<String>> = vec![];
    for path in paths.drain(..) {
        if !out.iter().any(|p| path.starts_with(p)) {
            out.push(path);
        }
    }
    *paths = out;
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct SourceEdit {
    pub span: Span,
    pub expected: String,
    pub replacement: String,
}
/// Validate nonoverlap, exact original bytes, UTF-8 boundaries and output size.
/// Compiler rechecking and publication are mandatory facade responsibilities.
pub fn apply_edits(
    source: &str,
    edits: &[SourceEdit],
    max_bytes: usize,
) -> Result<String, LintError> {
    #[cfg(vesper_port)]
    return port::apply_edits(source, edits, max_bytes);
    #[cfg(not(vesper_port))]
    apply_edits_rust(source, edits, max_bytes)
}
#[cfg_attr(vesper_port, allow(dead_code))]
fn apply_edits_rust(
    source: &str,
    edits: &[SourceEdit],
    max_bytes: usize,
) -> Result<String, LintError> {
    if edits.len() > MAX_EDITS || source.len() > max_bytes || max_bytes > MAX_EDIT_BYTES {
        return Err(LintError("source/edit byte limit"));
    }
    let mut ordered: Vec<_> = edits.iter().collect();
    ordered.sort_by_key(|e| (e.span.start, e.span.end));
    let mut end = 0;
    let mut bytes = source.len();
    for e in &ordered {
        if e.span.start < end
            || e.span.start >= e.span.end
            || source.get(e.span.clone()) != Some(e.expected.as_str())
        {
            return Err(LintError("overlapping or stale source edit"));
        }
        end = e.span.end;
        bytes = bytes
            .checked_sub(e.span.len())
            .and_then(|n| n.checked_add(e.replacement.len()))
            .ok_or(LintError("edit size overflow"))?;
        if bytes > max_bytes {
            return Err(LintError("candidate byte limit"));
        }
    }
    let mut output = String::with_capacity(bytes);
    let mut cursor = 0;
    for e in ordered {
        output.push_str(&source[cursor..e.span.start]);
        output.push_str(&e.replacement);
        cursor = e.span.end;
    }
    output.push_str(&source[cursor..]);
    Ok(output)
}
