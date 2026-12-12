//! Enforce the capabilities of an instantiated sugar rule on resolved core
//! operations. Caller expressions keep their original lexical permissions.
use super::*;

const PULSE_TIMEOUT: &str = "vesper_2std__core__pulse__Pulse::timeout";
const PULSE_TIMER: &str = "vesper_2std__core__pulse__Pulse::timed";
const PULSE_CANCEL: &str = "vesper_2std__core__pulse__Cancel";
pub(super) const RESUMPTION: &str = "<resumption>";

// Both ends of the loan must install a handler. In particular a callback
// accepting Cancel is insufficient if the callee just passes it through.
fn checkpoint_handler(expr: &Expr) -> Option<&Expr> {
    let ExprKind::Block {
        tail: Some(tail), ..
    } = &expr.kind
    else {
        return None;
    };
    match &tail.kind {
        ExprKind::Handle { effect, body, .. } if effect.name == PULSE_CANCEL => Some(body),
        _ => None,
    }
}

struct Entry<'a> {
    region: &'a SugarEffectRegion,
    max_end: usize,
}

#[derive(Default)]
pub(super) struct Ceilings<'a>(Vec<Entry<'a>>, SourceLayout);

fn contains(outer: &Span, inner: &Span) -> bool {
    outer.start <= inner.start && inner.end <= outer.end
}

impl<'a> Ceilings<'a> {
    pub(super) fn new(regions: &'a [SugarEffectRegion], layout: &SourceLayout) -> Self {
        let mut entries: Vec<_> = regions
            .iter()
            .map(|region| Entry { region, max_end: 0 })
            .collect();
        entries.sort_unstable_by_key(|e| e.region.expanded.start);
        let mut end = 0;
        for entry in &mut entries {
            end = end.max(entry.region.expanded.end);
            entry.max_end = end;
        }
        Self(entries, layout.clone())
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    fn enclosing(&self, site: &Span) -> impl Iterator<Item = &SugarEffectRegion> {
        let last = self
            .0
            .partition_point(|entry| entry.region.expanded.start <= site.start);
        self.0[..last]
            .iter()
            .rev()
            .take_while(|entry| site.end <= entry.max_end)
            .map(|entry| entry.region)
            .filter(move |r| contains(&r.expanded, site))
    }

    fn check_effect(
        &self,
        site: &Span,
        name: &str,
        permitted: impl Fn(&SugarEffectRegion) -> bool,
    ) -> Option<Diagnostic> {
        let region = self.enclosing(site).find(|region| {
            !region.holes.iter().any(|hole| contains(hole, site)) && !permitted(region)
        })?;
        Some(
            Diagnostic::new(
                "E0144",
                format!("sugar rule introduces effect '{name}' outside its declared emits row"),
                region.call.clone(),
            )
            .with_related(region.rule.clone(), "effect introduced by this rule"),
        )
    }

    fn supplied(&self, call: &Span, body: &Span) -> bool {
        contains(call, body)
            && self
                .enclosing(call)
                .all(|r| r.holes.iter().any(|h| contains(h, body)))
    }

    // The continuation's residual row was already charged to the
    // operations in the handled body. Only its own rule may resume it
    // without introducing the same effects a second time.
    pub(super) fn continuation(&self, call: &Span, binding: &Span) -> bool {
        self.enclosing(call).all(|r| {
            r.holes.iter().any(|h| contains(h, call))
                || (contains(&r.expanded, binding) && !r.holes.iter().any(|h| contains(h, binding)))
        })
    }

    // A timer provides a private checkpoint to the lexical handler
    // around the caller's block. Its other effects still reach the caller.
    pub(super) fn timer(&self, f: &Function, task: &Expr, call: &Span) -> bool {
        if f.name != PULSE_TIMER
            || self.is_empty()
            || f.params.len() != 1
            || f.body.as_ref().and_then(checkpoint_handler).is_none()
            || f.effects.instances.iter().any(|e| e.name == PULSE_CANCEL)
        {
            return false;
        }
        let ExprKind::Closure {
            params,
            body,
            infer_effects: true,
            ..
        } = &task.kind
        else {
            return false;
        };
        let Some(handled) = checkpoint_handler(body) else {
            return false;
        };
        params.is_empty()
            && self.enclosing(call).any(|r| {
                self.1.same_module(&r.rule, &f.span)
                    && !r.holes.iter().any(|h| contains(h, call))
                    && r.holes.iter().any(|h| contains(&handled.span, h))
            })
    }

    /// Only the inferred row of a caller-supplied child is forwarded.
    /// The timeout's fixed Clock requirement and any operations authored
    /// around the child are checked independently at their own sites.
    pub(super) fn child_row(&self, f: &Function, args: &[Arg], call: &Span) -> bool {
        if self.is_empty() || args.len() != f.params.len() {
            return false;
        }
        if let [task] = args
            && self.timer(f, &task.expr, call)
        {
            return true;
        }
        let children = if crate::atomics::pulse_pair(f) {
            args
        } else if f.name == PULSE_TIMEOUT
            && let [duration, task] = f.params.as_slice()
            && duration.ty == Type::named("u64")
            && matches!(&task.ty, Type::Function { params, effects, .. }
                if params.is_empty() && effects.tail == f.effects.tail)
        {
            &args[1..]
        } else {
            return false;
        };
        children.iter().all(|a| {
            matches!(&a.expr.kind, ExprKind::Closure { body, infer_effects: true, .. }
                if self.supplied(call, &body.span))
        })
    }

    pub(super) fn effect(
        &self,
        site: &Span,
        effect: &Effect,
        timer: Option<&Span>,
    ) -> Option<Diagnostic> {
        self.check_effect(site, &effect.name, |region| {
            // Subtract only the checkpoint bound by this very expansion.
            // Nested templates still have to prove their own effect rows.
            if effect.name == PULSE_CANCEL
                && effect.args.is_empty()
                && timer.is_some_and(|call| contains(&region.expanded, call))
            {
                return true;
            }
            let row = &region.emits;
            row.instances.iter().any(|allowed| {
                allowed.name == effect.name
                    && (allowed.args.is_empty() || allowed.args == effect.args)
                    && (allowed.label.is_none() || allowed.label == effect.label)
            })
        })
    }

    pub(super) fn open_row(&self, site: &Span, name: &str) -> Option<Diagnostic> {
        // A sugar declaration has no effect-row parameters to bind an open row.
        self.check_effect(site, name, |_| false)
    }

    /// A primitive can access a place directly, without a resolved function
    /// signature. Operations nested inside a larger captured expression belong
    /// to the caller. Appending a field to the captured place still borrows it.
    pub(super) fn captured_access(&self, site: &Span, requested: SugarPass) -> Option<Diagnostic> {
        for region in self.enclosing(site) {
            if let Some((_, pass)) = region
                .places
                .iter()
                .find(|(p, _)| p.start == site.start && p.end <= site.end)
                && !Self::permits(*pass, requested)
            {
                return Some(Self::access_error(region, *pass, requested));
            }
        }
        None
    }

    fn permits(floor: SugarPass, requested: SugarPass) -> bool {
        // On an initialized capture, the same core assignment replaces its value.
        floor.permits(if requested == SugarPass::Out && floor != SugarPass::Out {
            SugarPass::Inout
        } else {
            requested
        })
    }

    fn access_error(
        region: &SugarEffectRegion,
        floor: SugarPass,
        requested: SugarPass,
    ) -> Diagnostic {
        Diagnostic::new(
            "E0143",
            format!(
                "sugar rule requests {requested:?} access to a caller place passed as {floor:?}"
            ),
            region.call.clone(),
        )
        .with_related(region.rule.clone(), "access introduced by this rule")
    }

    pub(super) fn access(
        &self,
        operation: &Span,
        arg: &Expr,
        requested: SugarPass,
    ) -> Option<Diagnostic> {
        if self.0.is_empty()
            || !matches!(
                arg.kind,
                ExprKind::Name(_) | ExprKind::Field(..) | ExprKind::Index(..)
            )
        {
            return None;
        }
        for region in self.enclosing(operation) {
            // An operation inside a caller-supplied expression is the caller's.
            if region.holes.iter().any(|h| contains(h, operation)) {
                continue;
            }
            let mut base = arg;
            loop {
                if let Some((_, floor)) = region
                    .places
                    .iter()
                    .find(|(hole, _)| contains(hole, &base.span))
                    && !Self::permits(*floor, requested)
                {
                    return Some(Self::access_error(region, *floor, requested));
                }
                match &base.kind {
                    ExprKind::Field(parent, _) | ExprKind::Index(parent, _) => base = parent,
                    _ => break,
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::forge_frontend::parse_compiler_source;

    fn diagnostics(source: &str) -> Vec<Diagnostic> {
        let (_, parsed) = parse_compiler_source(source, false).unwrap();
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        check(&parsed.module).diagnostics
    }

    #[test]
    fn effect_ceiling_distinguishes_introduced_calls_from_caller_arguments() {
        let base = "effect Log { fn event(); } fn helper() eff [Log] { Log::event(); }";
        let source = format!(
            "{base} sugar emit:expr {{ rule (emit $b:block) => {{ helper() }} }} fn main() eff [Log] {{ emit {{}} }}"
        );
        let errors = diagnostics(&source);
        let error = errors.iter().find(|d| d.code == "E0144").unwrap();
        assert_eq!(&source[error.span.clone()], "emit {}");
        assert!(source[error.related[0].span.clone()].starts_with("rule"));
        let allowed = source.replace("emit:expr", "emit:expr emits eff [Log]");
        assert!(diagnostics(&allowed).is_empty());
        let captured = source
            .replace("=> { helper() }", "=> { $b }")
            .replace("emit {} }", "emit { helper() } }");
        assert!(diagnostics(&captured).is_empty());
    }

    #[test]
    fn resolved_parameter_modes_cannot_upgrade_a_place_capture() {
        let source = "fn change(inout n:i64){n=1;} sugar alter:expr {rule(alter $p:place $b:block)=>{change($p)}} fn main(){let mut n=0;alter n {} }";
        let denied = diagnostics(source);
        assert!(denied.iter().any(|d| d.code == "E0143"), "{denied:?}");
        let allowed = source
            .replace("alter $p:place", "alter inout $p:place")
            .replace("change($p)", "change(inout $p)")
            .replace("alter n {}", "alter inout n {}");
        let errors = diagnostics(&allowed);
        assert!(errors.is_empty(), "{errors:?}");
    }

    #[test]
    fn builtin_sequence_methods_respect_capture_modes() {
        let source = "sugar clear_seq:expr {rule(clear_seq $p:place $b:block)=>{$p.clear()}} fn main(){let mut xs = ChunkSeq::new[i64](); clear_seq xs {}}";
        let denied = diagnostics(source);
        assert!(denied.iter().any(|d| d.code == "E0143"), "{denied:?}");
        let allowed = source
            .replace("clear_seq $p:place", "clear_seq inout $p:place")
            .replace("clear_seq xs {}", "clear_seq inout xs {}");
        let errors = diagnostics(&allowed);
        assert!(errors.is_empty(), "{errors:?}");
    }
}
