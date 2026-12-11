//! The pull-stream traits and the linear push effect. Source declarations
//! with these names take precedence over the corresponding prelude items.

use crate::ast::{Item, Module, TraitRef};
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

fn hidden_trait(name: &str) -> String {
    format!("_generator_trait_{name}")
}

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
    let mut wanted = BTreeSet::new();
    crate::trace_effects::visit_names(module, &mut |name| {
        let head = name.split_once("::").map_or(name, |(head, _)| head);
        if let Some(&name) = NAMES.iter().find(|&&name| name == head)
            && !shadowed.contains(name)
        {
            wanted.insert(name);
        }
    });
    let generated: BTreeSet<_> = module
        .items
        .iter()
        .filter_map(|item| {
            let Item::Conformance(c) = item else {
                return None;
            };
            generator_stream_trait(&c.trait_ref)
        })
        .collect();
    if wanted.is_empty() && generated.is_empty() {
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
            .filter_map(|item| {
                let name = name_of(item)?;
                if !wanted.contains(name) && !generated.contains(name) {
                    return None;
                }
                let mut item = item.clone();
                if let Item::Trait(decl) = &mut item
                    && shadowed.contains(name)
                {
                    decl.name = hidden_trait(name);
                }
                Some(item)
            })
            .collect(),
        ..Module::default()
    };
    let after = crate::integer_widths::module_end(module) + 1;
    crate::integer_widths::shift_spans(&mut prelude, after);
    let mut module = module.clone();
    for item in &mut module.items {
        if let Item::Conformance(c) = item
            && let Some(name) = generator_stream_trait(&c.trait_ref)
        {
            c.trait_ref.name = if shadowed.contains(name) {
                hidden_trait(name)
            } else {
                name.to_owned()
            };
            c.trait_ref.package = None;
        }
    }
    module.items.append(&mut prelude.items);
    Cow::Owned(module)
}

pub(crate) fn generator_stream_trait(trait_ref: &TraitRef) -> Option<&str> {
    use crate::ast::{GENERATOR_STREAM_PACKAGE, GENERATOR_STREAM_TRAIT_PREFIX};

    match trait_ref.package.as_deref() {
        Some(GENERATOR_STREAM_PACKAGE) => Some(&trait_ref.name),
        None => trait_ref.name.strip_prefix(GENERATOR_STREAM_TRAIT_PREFIX),
        _ => None,
    }
}
