//! Source elaboration for the four independent axes (§3). The usage and
//! place checker runs on the unwrapped types, including ghost witnesses.
use super::{Checked, Checker, ghost};
use crate::ast::*;
use std::collections::{BTreeMap, BTreeSet};
use vesper_core::capsule;
use vesper_core::mode_vec::{Contention, ModeVec, Order, Portability, Usage};

mod flow;
pub(super) mod indices;
pub(super) const CAPSULE: &str = "Capsule";
pub(super) const SEAL: &str = "Capsule::seal";
pub(super) const OPEN: &str = "Capsule::open";
const OPTION_TYPE: &str = "Option";
const RESULT_TYPE: &str = "Result";
const CODE: &str = "E1596";
const ORDER_CODE: &str = "E0306";
const FIELD_CODE: &str = "E0105";
const MISMATCH: &str = "incompatible portability, contention or order mode";
const ORDER_ERROR: &str = "release owned lifo values in reverse acquisition order";
const FIELD_ERROR: &str = "aggregate fields must be unordered and cannot weaken their mode";
const ISOLATION: &str = "Capsule requires a uniquely owned, isolated transferable graph";

impl Checker<'_> {
    pub(super) fn check_modes_4axis(&mut self, ty: &Type, span: &Span) -> bool {
        if ty.name() != MODE_SPEC_TYPE {
            return false;
        }
        self.reject_four_axis_modes(span.clone());
        true
    }

    pub(super) fn reject_four_axis_modes(&mut self, span: Span) {
        self.error(CODE, MISMATCH, span);
    }
}

fn annotation(t: &Type) -> i128 {
    if let Type::Named(name, args) = t {
        match (name.as_str(), args.as_slice()) {
            (MODE_SPEC_TYPE, [_, Type::IntLiteral(bits)]) => return *bits,
            (GHOST_TYPE | GHOST_MEASURE_TYPE, [inner]) => return annotation(inner),
            _ => {}
        }
    }
    0
}

fn base(t: &Type) -> &Type {
    if let Type::Named(n, args) = t
        && matches!(n.as_str(), GHOST_TYPE | GHOST_MEASURE_TYPE | MODE_SPEC_TYPE)
        && let Some(t) = args.first()
    {
        return base(t);
    }
    t
}

fn axes(bits: i128) -> ModeVec {
    ModeVec::new(
        if bits & MODE_LINEAR != 0 {
            Usage::Linear
        } else if bits & MODE_AFFINE != 0 {
            Usage::Affine
        } else {
            Usage::Copy
        },
        if bits & MODE_PINNED != 0 {
            Portability::Pinned
        } else {
            Portability::Portable
        },
        if bits & MODE_CONTENDED != 0 {
            Contention::Contended
        } else {
            Contention::Uncontended
        },
        if bits & MODE_LIFO != 0 {
            Order::Lifo
        } else {
            Order::Unordered
        },
    )
}

fn conflict(actual: ModeVec, required: i128) -> bool {
    let m = actual.join(axes(required));
    (required & (MODE_COPY | MODE_AFFINE | MODE_LINEAR)).count_ones() > 1
        || required & MODE_PORTABLE != 0 && !m.is_portable()
        || required & MODE_UNCONTENDED != 0 && m.is_contended()
        || required & MODE_UNORDERED != 0 && m.is_lifo()
        || required & MODE_COPY != 0 && m.usage() != Usage::Copy
        || required & MODE_AFFINE != 0 && m.usage() == Usage::Linear
}

fn functions(item: &Item) -> &[Function] {
    match item {
        Item::Function(f) => std::slice::from_ref(f),
        Item::Impl { methods, .. } => methods,
        Item::Trait(t) => &t.methods,
        Item::Conformance(c) => &c.methods,
        Item::Effect(e) => &e.ops,
        Item::Adt(_) => &[],
    }
}

#[derive(Default)]
pub(super) struct Schema<'a> {
    adts: BTreeMap<&'a str, &'a Adt>,
    functions: BTreeMap<&'a str, &'a Function>,
    bounds: BTreeMap<(&'a str, &'a str), i128>,
    pub(super) indices: BTreeMap<(&'a str, &'a str), &'a Type>,
    methods: BTreeMap<(&'a str, &'a str), &'a Function>,
    pub(super) ghost: BTreeSet<&'a str>,
    pub(super) fields: BTreeSet<(String, String)>,
    pub(super) capsule: bool,
    pub(super) indexed: bool,
    active: bool,
}

impl<'a> Schema<'a> {
    fn see_type(&mut self, t: &Type) {
        match t {
            Type::Named(name, args) if name == CAPSULE => {
                self.capsule = true;
                for arg in args {
                    self.see_type(arg);
                }
            }
            Type::Named(name, args)
                if (name == crate::seq::SLICE_TYPE && args.len() == 2)
                    || name == GHOST_INDEX_EXPR =>
            {
                self.active = true;
                self.indexed = true;
            }
            Type::Named(name, _)
                if matches!(
                    name.as_str(),
                    GHOST_TYPE | GHOST_MEASURE_TYPE | MODE_SPEC_TYPE
                ) =>
            {
                self.active = true;
                self.see_type(base(t));
            }
            Type::Named(_, args) | Type::Tuple(args) => {
                for arg in args {
                    self.see_type(arg);
                }
            }
            Type::Function { params, result, .. } => {
                for (_, p) in params {
                    self.see_type(p);
                }
                self.see_type(result);
            }
            _ => {}
        }
    }

    fn collect(m: &'a Module) -> Self {
        let mut s = Self::default();
        for b in &m.trait_bounds {
            match b.trait_ref.name.as_str() {
                MODE_SPEC_TYPE => {
                    if let [Type::IntLiteral(bits)] = b.trait_ref.args.as_slice() {
                        *s.bounds.entry((&b.owner, &b.param)).or_default() |= bits;
                        s.active = true;
                    }
                }
                GHOST_DECL => {
                    s.ghost.insert(&b.owner);
                    s.active = true;
                }
                GHOST_INDEX_BOUND => {
                    s.indexed = true;
                    if let [ty] = b.trait_ref.args.as_slice() {
                        s.indices.insert((&b.owner, &b.param), ty);
                    }
                    s.active = true;
                }
                _ => {}
            }
        }
        for item in &m.items {
            if let Item::Adt(a) = item {
                s.adts.insert(&a.name, a);
                for v in &a.variants {
                    for field in &v.fields {
                        s.see_type(&field.ty);
                        if ghost::erased(&field.ty) {
                            s.fields.insert((v.name.clone(), field.name.clone()));
                        }
                    }
                }
            }
            for f in functions(item) {
                if let Item::Impl { ty, .. } = item {
                    s.methods.insert((ty.name(), &f.name), f);
                }
                s.functions.insert(&f.name, f);
                s.see_type(&f.result);
                for p in &f.params {
                    s.see_type(&p.ty);
                }
                if let Some(body) = &f.body {
                    crate::regions::visit_expr(body, &mut |e| match &e.kind {
                        ExprKind::Name(name) if matches!(name.as_str(), SEAL | OPEN) => {
                            s.capsule = true
                        }
                        ExprKind::Unary(op, _)
                            if matches!(
                                op.as_str(),
                                GHOST_LET_OPERATOR | GHOST_EXPR_OPERATOR | GHOST_ARG_OPERATOR
                            ) =>
                        {
                            s.active = true
                        }
                        ExprKind::Binary(op, _, _) if op == MODE_SPEC_TYPE => s.active = true,
                        ExprKind::Block { statements, .. } => {
                            for st in statements {
                                if let Statement::Let { ty, .. } = st {
                                    s.see_type(ty);
                                }
                            }
                        }
                        ExprKind::Call { types, .. } => {
                            for ty in types {
                                s.see_type(ty);
                            }
                        }
                        ExprKind::Closure { params, result, .. } => {
                            for p in params {
                                s.see_type(&p.ty);
                            }
                            s.see_type(result);
                        }
                        _ => {}
                    });
                }
            }
        }
        s
    }

    fn bound(&self, owner: &str, param: &str) -> i128 {
        self.bounds
            .get(&(owner, param))
            .copied()
            .unwrap_or_default()
    }

    fn mode(&self, t: &Type) -> ModeVec {
        let mut heap = Heap::default();
        self.reachable(t, &mut heap);
        heap.nodes
            .iter()
            .fold(ModeVec::BOTTOM, |mode, node| mode.join(node.mode))
    }

    fn parameter_mode(&self, owner: &Function, t: &Type) -> ModeVec {
        let mut mode = self.mode(t);
        for p in &owner.generics {
            if type_mentions(t, &p.name) {
                let bits = self.bound(&owner.name, &p.name);
                // No guarantee on an abstract type is evidence for neither
                // portability nor exclusive access.
                mode = mode.join(axes(
                    bits | if bits & MODE_PORTABLE == 0 {
                        MODE_PINNED
                    } else {
                        0
                    } | if bits & MODE_UNCONTENDED == 0 {
                        MODE_CONTENDED
                    } else {
                        0
                    },
                ));
            }
        }
        mode
    }

    // Traverse the owned representation, including generic instantiations.
    // A recursive edge closes the cycle. Views, free capability rows and
    // opaque leaves require different evidence and fail closed at sealing.
    fn reachable(&self, t: &Type, heap: &mut Heap) -> usize {
        let id = heap.nodes.len();
        let mut node = capsule::Node {
            mode: axes(annotation(t)),
            edges: vec![],
            outer_capability: false,
            thread_affine: false,
        };
        heap.nodes.push(node.clone());
        match base(t) {
            Type::Named(n, _) if n == CAPSULE => {
                node.mode = node.mode.join(ModeVec::NOMINAL_DEFAULT)
            }
            Type::Named(n, args) => {
                if let Some(adt) = self.adts.get(n.as_str()) {
                    let bits = self.bound(n, n);
                    let usage = match adt.mode {
                        Mode::Copy => MODE_COPY,
                        Mode::Affine => MODE_AFFINE,
                        Mode::Linear => MODE_LINEAR,
                    };
                    node.mode = node.mode.join(axes(bits | usage));
                    node.thread_affine =
                        bits & MODE_PINNED != 0 && adt.variants.iter().all(|v| v.fields.is_empty());
                    if let Some(&ancestor) = heap.active.get(n) {
                        node.edges.push(ancestor);
                        for arg in args {
                            node.edges.push(self.reachable(arg, heap));
                        }
                    } else {
                        heap.active.insert(n.clone(), id);
                        let vars = adt
                            .generics
                            .iter()
                            .map(|p| p.name.clone())
                            .zip(args.iter().cloned())
                            .collect();
                        for field in adt.variants.iter().flat_map(|v| &v.fields) {
                            let child = substitute(&field.ty, &vars);
                            node.edges.push(self.reachable(&child, heap));
                        }
                        heap.active.remove(n);
                    }
                } else {
                    match n.as_str() {
                        crate::strings::STRING_TYPE | CHUNK_SEQ_TYPE | crate::fip::BOX_TYPE => {
                            node.mode = node.mode.join(ModeVec::NOMINAL_DEFAULT)
                        }
                        OPTION_TYPE | RESULT_TYPE => {}
                        crate::seq::SLICE_TYPE | crate::strings::STR_TYPE => heap.aliases.push(id),
                        _ if crate::numeric::is_scalar_name(n) => {}
                        _ if crate::regions::is_handle_name(n) => {
                            node.outer_capability = true;
                            node.mode = node.mode.join(axes(MODE_PINNED));
                        }
                        _ => node.thread_affine = true,
                    }
                    for arg in args {
                        node.edges.push(self.reachable(arg, heap));
                    }
                }
            }
            Type::Tuple(args) => {
                for arg in args {
                    node.edges.push(self.reachable(arg, heap));
                }
            }
            Type::IntLiteral(_) => {}
            _ => node.outer_capability = true,
        }
        heap.nodes[id] = node;
        id
    }

    fn requirements(&self, owner: &Function, ty: &Type) -> i128 {
        let mut required = annotation(ty);
        let mode = self.parameter_mode(owner, ty);
        let mut generic = false;
        for p in &owner.generics {
            if type_mentions(ty, &p.name) {
                required |= self.bound(&owner.name, &p.name);
                generic = true;
            }
        }
        if !generic && !matches!(base(ty), Type::Infer) {
            required |= defaults(mode);
        }
        required
    }

    // Re-check a generic representation after substitution. Checking the
    // declaration alone would allow an unordered hole to store a guard.
    fn application(&self, ty: &Type, span: &Span) -> Result<(), Diagnostic> {
        match base(ty) {
            Type::Named(name, args) => {
                let adt = self.adts.get(name.as_str());
                let stores = adt.is_some()
                    || matches!(
                        name.as_str(),
                        CHUNK_SEQ_TYPE | crate::fip::BOX_TYPE | OPTION_TYPE | RESULT_TYPE
                    );
                for (i, t) in args.iter().enumerate() {
                    if self.index_at(name, i).is_some() {
                        continue;
                    }
                    self.application(t, span)?;
                    let m = self.mode(t);
                    if let Some(adt) = adt
                        && let Some(p) = adt.generics.get(i)
                    {
                        if conflict(m, self.bound(name, &p.name)) {
                            return Err(Diagnostic::new(CODE, MISMATCH, span.clone()));
                        }
                        if adt
                            .variants
                            .iter()
                            .flat_map(|v| &v.fields)
                            .any(|f| conflict(m, field_requirements(&f.ty, &p.name)))
                        {
                            return Err(Diagnostic::new(FIELD_CODE, FIELD_ERROR, span.clone()));
                        }
                    }
                    if stores && (m.is_lifo() || conflict(m, self.bound(name, name))) {
                        return Err(Diagnostic::new(FIELD_CODE, FIELD_ERROR, span.clone()));
                    }
                }
            }
            Type::Function { params, result, .. } => {
                for (_, t) in params {
                    self.application(t, span)?;
                }
                self.application(result, span)?;
            }
            Type::Tuple(ts) => {
                for t in ts {
                    self.application(t, span)?;
                    if self.mode(t).is_lifo() {
                        return Err(Diagnostic::new(FIELD_CODE, FIELD_ERROR, span.clone()));
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn declarations(&self) -> Result<(), Diagnostic> {
        indices::validate(self)?;
        for (&(owner, param), &bits) in &self.bounds {
            if owner != param && conflict(ModeVec::BOTTOM, bits) {
                if let Some(f) = self.functions.get(owner) {
                    return Err(Diagnostic::new(CODE, MISMATCH, f.span.clone()));
                }
                if let Some(a) = self.adts.get(owner) {
                    return Err(Diagnostic::new(CODE, MISMATCH, a.span.clone()));
                }
            }
        }
        for adt in self.adts.values() {
            let mut actual = ModeVec::BOTTOM;
            for field in adt.variants.iter().flat_map(|v| &v.fields) {
                self.application(&field.ty, &adt.span)?;
                let m = self.mode(&field.ty);
                if m.is_lifo() || conflict(m, annotation(&field.ty)) {
                    return Err(Diagnostic::new(FIELD_CODE, FIELD_ERROR, adt.span.clone()));
                }
                actual = actual.join(m);
            }
            let declared = self.bound(&adt.name, &adt.name);
            if conflict(actual, declared) {
                return Err(Diagnostic::new(FIELD_CODE, FIELD_ERROR, adt.span.clone()));
            }
        }
        for f in self.functions.values() {
            self.application(&f.result, &f.span)?;
            for p in &f.params {
                self.application(&p.ty, &p.span)?;
                if conflict(self.parameter_mode(f, &p.ty), annotation(&p.ty)) {
                    return Err(Diagnostic::new(CODE, MISMATCH, p.span.clone()));
                }
            }
            if conflict(self.parameter_mode(f, &f.result), annotation(&f.result)) {
                return Err(Diagnostic::new(CODE, MISMATCH, f.span.clone()));
            }
        }
        Ok(())
    }
}

fn defaults(mode: ModeVec) -> i128 {
    let mut bits = 0;
    if mode.is_portable() {
        bits |= MODE_PORTABLE;
    }
    if !mode.is_contended() {
        bits |= MODE_UNCONTENDED;
    }
    if !mode.is_lifo() {
        bits |= MODE_UNORDERED;
    }
    bits
}

fn type_mentions(t: &Type, name: &str) -> bool {
    match base(t) {
        Type::Named(n, _) if n == name => true,
        Type::Named(n, _) if n == CAPSULE => false,
        Type::Named(_, args) | Type::Tuple(args) => args.iter().any(|t| type_mentions(t, name)),
        _ => false,
    }
}

// A type parameter can be constrained at each occurrence, including inside
// an annotated field of a nested container.
fn field_requirements(t: &Type, param: &str) -> i128 {
    if !type_mentions(t, param) {
        return 0;
    }
    let mut required = annotation(t);
    if let Type::Named(_, args) | Type::Tuple(args) = base(t) {
        for arg in args {
            required |= field_requirements(arg, param);
        }
    }
    required
}

#[derive(Default)]
struct Heap {
    nodes: Vec<capsule::Node>,
    active: BTreeMap<String, usize>,
    aliases: Vec<usize>,
}

pub(crate) struct Projection {
    pub runtime: Module,
    pub proof: Option<Box<super::World>>,
}

pub(crate) fn elaborate(
    module: &Module,
    check: impl FnOnce(&Module) -> Checked,
) -> Result<Option<Projection>, Vec<Diagnostic>> {
    let schema = Schema::collect(module);
    if !schema.active && !schema.capsule {
        return Ok(None);
    }
    schema.declarations().map_err(|d| vec![d])?;
    let proof = ghost::project(module, &schema, false);
    let checked = check(&proof);
    for item in &module.items {
        for f in functions(item) {
            flow::validate(&schema, &checked, f).map_err(|d| vec![d])?;
        }
    }
    if !checked.diagnostics.is_empty() {
        return Err(checked.diagnostics);
    }
    let runtime = ghost::project(module, &schema, true);
    let proof = (runtime != proof).then(|| Box::new(checked.world));
    Ok(Some(Projection { runtime, proof }))
}
