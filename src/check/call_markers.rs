//! Resolved missing passing markers from the ordinary checker.
use super::{Checker, Place};
use crate::ast::{Expr, Mode, Pass, Span, Type};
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

// Pact lowers a dot receiver into the first argument of a direct call.
pub(crate) fn exclude_receiver(call: (usize, usize), receiver: &Span) {
    MARKERS.with(|slot| {
        if let Some(markers) = slot.borrow_mut().as_mut() {
            markers.insert((receiver.start, receiver.end, call.0, call.1), None);
        }
    });
}

impl Checker<'_> {
    pub(super) fn record_place_marker(&self, expr: &Expr, call: &Span, pass: Pass, ty: &Type) {
        self.record_call_marker(expr, call, pass, ty, Place::from_expr(expr).is_some());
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
