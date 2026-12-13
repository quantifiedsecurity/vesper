//! Resolved missing passing markers from the ordinary checker.
use super::{Checked, Checker, Env, Place};
use crate::ast::{Diagnostic, Expr, Mode, Pass, Span, Type};
use std::cell::RefCell;
use std::collections::BTreeMap;

/// The argument and enclosing call spans identify the mark in source text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissingMarker {
    pub argument: Span,
    pub call: Span,
    pub pass: Pass,
}

type Markers = BTreeMap<(usize, usize, usize, usize), Option<Pass>>;

thread_local! {
    static MARKERS: RefCell<Option<Markers>> = const { RefCell::new(None) };
}

/// Collect markers separately from type errors so sugar and trait
/// elaboration can finish using the ordinary checking pipeline.
pub fn collect<R>(check: impl FnOnce() -> R) -> (R, Vec<MissingMarker>) {
    struct Restore(Option<Markers>);
    impl Drop for Restore {
        fn drop(&mut self) {
            MARKERS.with(|slot| slot.replace(self.0.take()));
        }
    }
    let _restore = Restore(MARKERS.with(|slot| slot.replace(Some(BTreeMap::new()))));
    let result = check();
    let markers = MARKERS.with(|slot| slot.take().unwrap_or_default());
    let markers = markers
        .into_iter()
        .filter_map(|((start, end, call_start, call_end), pass)| {
            Some(MissingMarker {
                argument: start..end,
                call: call_start..call_end,
                pass: pass?,
            })
        })
        .collect();
    (result, markers)
}

const MISSING_ARGUMENT_MODE: &str = "E0314";

pub(crate) fn require(check: impl FnOnce() -> Checked) -> Checked {
    // The migration command checks the legacy spelling while collecting its
    // candidate edits, then checks the edited source with the same rules.
    if MARKERS.with(|slot| slot.borrow().is_some()) {
        return check();
    }
    let (mut checked, markers) = collect(check);
    if checked.diagnostics.is_empty() {
        checked
            .diagnostics
            .extend(markers.into_iter().map(|marker| {
                let (message, help) = match marker.pass {
                    Pass::Inout => (
                        "mutating argument needs `inout`",
                        "write `inout` before the place",
                    ),
                    Pass::Sink => (
                        "moving a non-copy argument needs `sink`",
                        "write `sink` before the place",
                    ),
                    Pass::In => unreachable!("shared arguments do not need a marker"),
                    Pass::Out => (
                        "initializing argument needs `out`",
                        "write `out` before the place",
                    ),
                    Pass::Escrow => (
                        "escrow argument needs `escrow`",
                        "write `escrow` before the place",
                    ),
                };
                Diagnostic::new(MISSING_ARGUMENT_MODE, message, marker.argument).with_help(help)
            }));
    }
    checked
}

/// Retain the source coordinates of an elaborated call or discard a compiler builtin.
pub(crate) fn relocate(resolve: impl Fn(&Span) -> Option<Span>) {
    MARKERS.with(|slot| {
        let mut slot = slot.borrow_mut();
        let Some(markers) = slot.as_mut() else {
            return;
        };
        for ((start, end, call_start, call_end), pass) in std::mem::take(markers) {
            let (Some(argument), Some(call)) =
                (resolve(&(start..end)), resolve(&(call_start..call_end)))
            else {
                continue;
            };
            markers
                .entry((argument.start, argument.end, call.start, call.end))
                .and_modify(|previous| {
                    if *previous != pass {
                        *previous = None;
                    }
                })
                .or_insert(pass);
        }
    });
}

// Pact lowers a dot receiver into the first argument of a direct call.
pub(crate) fn exclude_receiver(call: (usize, usize), receiver: &Span) {
    MARKERS.with(|slot| {
        if let Some(markers) = slot.borrow_mut().as_mut() {
            markers.insert((receiver.start, receiver.end, call.0, call.1), None);
        }
    });
}

impl Checker<'_> {
    pub(super) fn record_place_marker(
        &self,
        expr: &Expr,
        call: &Span,
        pass: Pass,
        ty: &Type,
        env: &Env,
    ) {
        let place =
            Place::from_expr(expr).is_some_and(|place| env.bindings.contains_key(&place.root));
        self.record_call_marker(expr, call, pass, ty, place);
    }

    pub(super) fn record_call_marker(
        &self,
        expr: &Expr,
        call: &Span,
        pass: Pass,
        ty: &Type,
        place: bool,
    ) {
        if !place || pass == Pass::In || expr.span.is_empty() {
            return;
        }
        if pass == Pass::Sink
            && matches!(&expr.kind, crate::ast::ExprKind::Name(name)
                if name.starts_with(crate::dyn_fn::HOISTED_VALUE_PREFIX))
        {
            return;
        }
        MARKERS.with(|slot| {
            let mut active = slot.borrow_mut();
            let Some(markers) = active.as_mut() else {
                return;
            };
            if pass == Pass::Sink && (*ty == Type::Infer || self.mode(ty) == Mode::Copy) {
                return;
            }
            markers
                .entry((expr.span.start, expr.span.end, call.start, call.end))
                .and_modify(|previous| {
                    if *previous != Some(pass) {
                        *previous = None;
                    }
                })
                .or_insert(Some(pass));
        });
    }
}
