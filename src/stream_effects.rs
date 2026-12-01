//! The pull-stream traits and the linear push effect. Source declarations
//! with these names take precedence over the corresponding prelude items.

use crate::ast::{Item, Module};
use std::borrow::Cow;
use std::collections::BTreeSet;
use std::sync::LazyLock;

pub(crate) const PACKAGE: &str = "@vesper-std/stream";
pub(crate) const EMIT: &str = "Emit";
const NAMES: &[&str] = &[
    "Stream",
    "EffStream",
    "TryStream",
    "IntoStream",
    "Sink",
    EMIT,
];
const PRELUDE: &str = include_str!("../packages/vesper-preludes/preludes/streaming.ves");

pub(crate) fn is_name(name: &str) -> bool {
    NAMES.contains(&name)
}

fn name_of(item: &Item) -> Option<&str> {
    match item {
        Item::Trait(decl) => Some(&decl.name),
        Item::Effect(decl) => Some(&decl.name),
        Item::Adt(decl) => Some(&decl.name),
        _ => None,
    }
}

pub(crate) fn with_prelude(module: &Module) -> Cow<'_, Module> {
    let shadowed: BTreeSet<_> = module
        .items
        .iter()
        .filter_map(name_of)
        .chain(module.type_aliases.iter().map(|alias| alias.name.as_str()))
        .filter(|name| is_name(name))
        .collect();
    if shadowed.len() == NAMES.len() {
        return Cow::Borrowed(module);
    }
    let mut wanted = BTreeSet::new();
    crate::trace_effects::visit_names(module, &mut |name| {
        let head = name.split_once("::").map_or(name, |(head, _)| head);
        if let Some(&name) = NAMES.iter().find(|&&name| name == head)
            && !shadowed.contains(name)
        {
            wanted.insert(name);
        }
    });
    if wanted.is_empty() {
        return Cow::Borrowed(module);
    }
    static PARSED: LazyLock<Module> = LazyLock::new(|| {
        let parsed = crate::parser::parse(PRELUDE);
        assert!(
            parsed.diagnostics.is_empty(),
            "stream prelude: {:?}",
            parsed.diagnostics
        );
        parsed.module
    });
    let mut prelude = Module {
        items: PARSED
            .items
            .iter()
            .filter(|item| name_of(item).is_some_and(|name| wanted.contains(name)))
            .cloned()
            .collect(),
        ..Module::default()
    };
    let after = crate::integer_widths::module_end(module) + 1;
    crate::integer_widths::shift_spans(&mut prelude, after);
    let mut module = module.clone();
    module.items.append(&mut prelude.items);
    Cow::Owned(module)
}
