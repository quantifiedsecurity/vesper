//! Ordered ownership environments. Most functions have only a handful of live
//! names. Larger scopes share tree nodes across branches as well as binding values.
use super::Binding;
use std::{collections::BTreeMap, rc::Rc};

const SMALL_SCOPE_BINDINGS: usize = 32;

#[derive(Clone, Debug)]
pub(super) enum Bindings {
    Small(Rc<BTreeMap<String, Rc<Binding>>>),
    Large(im_rc::OrdMap<String, Rc<Binding>>),
}

impl Default for Bindings {
    fn default() -> Self {
        Self::Small(Default::default())
    }
}

impl Bindings {
    pub(super) fn get(&self, name: &str) -> Option<&Rc<Binding>> {
        match self {
            Self::Small(map) => map.get(name),
            Self::Large(map) => map.get(name),
        }
    }

    pub(super) fn contains_key(&self, name: &str) -> bool {
        self.get(name).is_some()
    }

    pub(super) fn get_mut(&mut self, name: &str) -> Option<&mut Rc<Binding>> {
        match self {
            Self::Small(map) => Rc::make_mut(map).get_mut(name),
            Self::Large(map) => map.get_mut(name),
        }
    }

    pub(super) fn insert(&mut self, name: String, binding: Rc<Binding>) -> Option<Rc<Binding>> {
        match self {
            Self::Small(map) if map.len() >= SMALL_SCOPE_BINDINGS => {
                let mut large: im_rc::OrdMap<_, _> = Rc::unwrap_or_clone(std::mem::take(map))
                    .into_iter()
                    .collect();
                let old = large.insert(name, binding);
                *self = Self::Large(large);
                old
            }
            Self::Small(map) => Rc::make_mut(map).insert(name, binding),
            Self::Large(map) => map.insert(name, binding),
        }
    }

    pub(super) fn remove(&mut self, name: &str) -> Option<Rc<Binding>> {
        match self {
            Self::Small(map) => Rc::make_mut(map).remove(name),
            Self::Large(map) => map.remove(name),
        }
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = (&String, &Rc<Binding>)> {
        let (small, large) = match self {
            Self::Small(map) => (Some(map.iter()), None),
            Self::Large(map) => (None, Some(map.iter())),
        };
        small
            .into_iter()
            .flatten()
            .chain(large.into_iter().flatten())
    }

    pub(super) fn keys(&self) -> impl Iterator<Item = &String> {
        self.iter().map(|(name, _)| name)
    }
}
