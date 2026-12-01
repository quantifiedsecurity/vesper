//! A set of bound names with cheap scope entry and exit.
//!
//! The parser used to clone a `BTreeSet<String>` of bound names at every
//! function, block, `for`, match arm, closure and handler clause and restore
//! the clone when the scope ended. One function with thousands of locals then
//! cost time quadratic in its locals. Scopes only ever add names before they
//! are restored, so an undo trail gives the same answers: entering a scope
//! records the trail length, and leaving it removes exactly the names added
//! since. Membership stays a hash lookup.

use crate::ast::{Pass, Span, Type};
use std::collections::{BTreeSet, HashMap};

#[derive(Debug, Default)]
pub(crate) struct ScopedNames {
    bindings: HashMap<String, Binding>,
    /// Each insertion records the binding it shadowed, if any.
    trail: Vec<(String, Option<Binding>)>,
}

#[derive(Debug)]
enum Binding {
    Global,
    Local(Option<Box<Capture>>),
}

#[derive(Clone, Debug)]
pub(crate) struct Capture {
    pub(crate) ty: Type,
    pub(crate) pass: Pass,
    pub(crate) span: Span,
    pub(crate) mutable: bool,
}

/// A scope entry point returned by [`ScopedNames::mark`].
#[derive(Clone, Copy, Debug)]
#[must_use]
pub(crate) struct Mark(usize);

impl ScopedNames {
    pub(crate) fn contains(&self, name: &str) -> bool {
        self.bindings.contains_key(name)
    }
    pub(crate) fn insert(&mut self, name: String) {
        self.bind(name, Binding::Local(None));
    }
    pub(crate) fn insert_typed(&mut self, name: String, capture: Capture) {
        self.bind(name, Binding::Local(Some(Box::new(capture))));
    }
    pub(crate) fn capture(&self, name: &str) -> Option<Option<&Capture>> {
        match self.bindings.get(name)? {
            Binding::Global => None,
            Binding::Local(capture) => Some(capture.as_deref()),
        }
    }
    fn bind(&mut self, name: String, binding: Binding) {
        let shadowed = self.bindings.insert(name.clone(), binding);
        self.trail.push((name, shadowed));
    }
    /// Enters a scope.
    pub(crate) fn mark(&self) -> Mark {
        Mark(self.trail.len())
    }
    /// Leaves every scope entered at or after `mark`, removing the names they
    /// added. Equivalent to restoring a clone taken when `mark` was made.
    pub(crate) fn restore(&mut self, mark: Mark) {
        while self.trail.len() > mark.0 {
            let Some((name, shadowed)) = self.trail.pop() else {
                break;
            };
            if let Some(shadowed) = shadowed {
                self.bindings.insert(name, shadowed);
            } else {
                self.bindings.remove(&name);
            }
        }
    }
    /// The bound names in order, for contexts stored past this parse.
    pub(crate) fn to_set(&self) -> BTreeSet<String> {
        self.bindings.keys().cloned().collect()
    }
}

impl From<BTreeSet<String>> for ScopedNames {
    fn from(names: BTreeSet<String>) -> Self {
        let mut scoped = Self::default();
        for name in names {
            scoped.bind(name, Binding::Global);
        }
        scoped
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restore_matches_a_restored_clone() {
        let mut names = ScopedNames::from(BTreeSet::from(["f".to_owned()]));
        let outer = names.mark();
        names.insert("x".into());
        let inner = names.mark();
        names.insert("x".into());
        names.insert("y".into());
        assert!(names.contains("x") && names.contains("y"));
        names.restore(inner);
        assert!(names.contains("x") && !names.contains("y"));
        names.insert("z".into());
        names.restore(outer);
        assert_eq!(names.to_set(), BTreeSet::from(["f".to_owned()]));
    }
}
