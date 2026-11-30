//! Fixed-size arrays `[T; N]` and module constants `const NAME: T = e;`
//! (manuscript §5 and §2.2, P3b gaps lane 6, #1091).
//!
//! * **Arrays.** `[T; N]` is the homogeneous tuple of `N` elements of `T`
//!   (the parser spells it [`Type::Tuple`]), so an array is `copy` when `T`
//!   is, is laid out inline as `N` consecutive elements, nests in structs and
//!   tuples, and is read with the tuple's dynamic index `a[i]`: checked, with
//!   `Fail[RuntimeError]` (`IndexOutOfBounds`) unless the index is a constant
//!   below `N` or a dominating guard bounds it. The literals `[a, b, c]` and
//!   `[x; N]` are tuple literals. This module adds what a tuple lacks:
//!   `a.len()` (the constant `N`, a `u64`), and in-place element writes
//!   `a[i] = v`, `a[i] op= v` and `a.set(i, v)` on a mutable place. After
//!   checking, [`lower_world`] rewrites `len` to its constant and every
//!   write to `Assign("[]op", a, (i, v))`, which Place IR carries as
//!   `Op::Write { op: "[]op" }` on the array's place: the evaluator updates
//!   the element (`crate::runtime`) and native code stores it in place
//!   (`src/native_arrays.rs`).
//! * **Constants.** The parser turns `const NAME: T = e;` into the
//!   parameterless function [`CONST_PREFIX`]`NAME`, and [`lower_consts`]
//!   turns every use of `NAME` into a call of it before checking. The
//!   initializer must be a constant expression ([`check_world`]): literals,
//!   arithmetic on them, tuple, array and struct literals, and other
//!   constants. A use of a constant aggregate whose value is a tree of
//!   literals becomes a call of [`TABLE_PREFIX`]`NAME` ([`lower_world`]),
//!   which no pass inlines: natively it is a pointer to read-only data
//!   ([`constant_bytes`]), copied to the stack first unless every use only
//!   reads an element or a field (`TABLE[i]`). The checked tables also
//!   supply copy values to the evaluator without executing an initializer.
use crate::ast::*;
use crate::check::World;
use crate::layout::{Layout, LayoutKind};
use std::collections::{BTreeMap, BTreeSet};

pub use crate::parser::{ARRAY_SPLAT_BINDING, CONST_PREFIX, MAX_ARRAY_LENGTH};

#[derive(Debug, Clone, PartialEq)]
pub struct StaticConstant {
    pub(crate) ty: Type,
    pub(crate) bytes: std::sync::Arc<[u8]>,
    /// Copy values need no runtime constructor or resource registration.
    pub(crate) copy: bool,
}

/// Prefix of the assignment operator of a lowered element write
/// (`"[]="`, `"[]+="`, ...).
pub const WRITE_PREFIX: &str = "[]";
/// Diagnostic: an array operation on a value that is not a mutable array
/// place, or with the wrong operands.
pub const ARRAY_OPERATION: &str = "E1540";
/// Diagnostic: a constant initializer that is not a constant expression.
pub const NOT_CONSTANT: &str = "E1541";
/// Diagnostic: a constant whose name is also a type, constructor, effect or
/// another constant.
pub const CONST_NAME: &str = "E1542";

/// The element type and length of an array type: a non-empty tuple whose
/// elements are all one type.
pub fn element(ty: &Type) -> Option<(&Type, usize)> {
    match ty {
        Type::Tuple(ts) if !ts.is_empty() && ts.iter().all(|t| t == &ts[0]) => {
            Some((&ts[0], ts.len()))
        }
        _ => None,
    }
}

/// Whether `name` is the function of a module constant.
pub fn is_const_function(name: &str) -> bool {
    // A package renames a constant of a module other than its root to
    // `{scope}__{package}__{module}__const$NAME` (`crate::packages`).
    name.starts_with(CONST_PREFIX) || name.contains(&format!("__{CONST_PREFIX}"))
}

/// The source name of a constant's function.
pub fn const_name(function: &str) -> &str {
    function
        .rsplit_once(CONST_PREFIX)
        .map_or(function, |(_, name)| name)
}

/// A checked scalar constant can be read as its value during lowering.
/// Aggregates retain the existing static-data read or initializer.
pub(crate) fn scalar_constant(function: &Function) -> Option<&Literal> {
    if !is_const_function(&function.name) {
        return None;
    }
    let mut body = function.body.as_ref()?;
    while let ExprKind::Block {
        statements,
        tail: Some(tail),
    } = &body.kind
    {
        if !statements.is_empty() {
            return None;
        }
        body = tail;
    }
    match &body.kind {
        ExprKind::Literal(value) => Some(value),
        _ => None,
    }
}

/// The module with every use of a constant turned into a call of its
/// function, or `None` when the module declares no constant. The parser
/// already does this ([`crate::parser::lower_const_uses`]); this covers
/// modules built or expanded after parsing.
pub fn lower_consts(module: &Module) -> Option<Module> {
    let mut module = module.clone();
    crate::parser::lower_const_uses(&mut module).then_some(module)
}

pub use crate::parser::walk_exprs as walk;

/// The module without its untyped value enum members (`enum E: _`), whose
/// uses the parser and the package loader already replaced by their
/// literals, with a diagnostic for each member that is not an integer
/// literal; `None` when the module has no such member.
pub fn untyped_members(module: &Module) -> Option<(Module, Vec<Diagnostic>)> {
    let untyped = |i: &Item| matches!(i, Item::Function(f) if is_const_function(&f.name) && f.result == Type::Infer);
    if !module.items.iter().any(untyped) {
        return None;
    }
    let mut out = module.clone();
    let mut diagnostics = vec![];
    // The literal of each member. A member that names a member of another
    // untyped enum (`Y = A::X`) is still a call here: it takes that
    // member's literal, to a fixed point.
    let mut literals: BTreeMap<String, Literal> = BTreeMap::new();
    loop {
        let before = literals.len();
        for i in &out.items {
            if let Item::Function(f) = i
                && untyped(i)
                && !literals.contains_key(&f.name)
            {
                let value = match crate::parser::const_literal(f) {
                    Some(l) => Some(l),
                    None => f
                        .body
                        .as_ref()
                        .and_then(|b| const_call(b))
                        .and_then(|callee| literals.get(callee).cloned()),
                };
                if let Some(Literal::Int(v)) = value {
                    literals.insert(f.name.clone(), Literal::Int(v));
                }
            }
        }
        if literals.len() == before {
            break;
        }
    }
    // Uses still spelled as calls (aliases, imports lowered before their
    // literal was known) become the literal.
    let mut rewrite = |e: &mut Expr| {
        if let Some(callee) = const_call(e)
            && let Some(l) = literals.get(callee)
        {
            e.kind = ExprKind::Literal(l.clone());
        }
    };
    for item in &mut out.items {
        match item {
            Item::Function(f) => {
                if let Some(body) = &mut f.body {
                    crate::parser::walk_exprs(body, &mut rewrite);
                }
            }
            Item::Impl { methods, .. } => {
                for f in methods {
                    if let Some(body) = &mut f.body {
                        crate::parser::walk_exprs(body, &mut rewrite);
                    }
                }
            }
            Item::Conformance(c) => {
                for f in &mut c.methods {
                    if let Some(body) = &mut f.body {
                        crate::parser::walk_exprs(body, &mut rewrite);
                    }
                }
            }
            Item::Trait(t) => {
                for f in &mut t.methods {
                    if let Some(body) = &mut f.body {
                        crate::parser::walk_exprs(body, &mut rewrite);
                    }
                }
            }
            Item::Adt(_) | Item::Effect(_) => {}
        }
    }
    // The declaration checks the checker would make on a typed member:
    // one function per name, and no enum named like a type or effect.
    let mut seen = BTreeSet::new();
    let mut kinds = BTreeSet::new();
    for i in &out.items {
        match i {
            Item::Function(f) if !untyped(i) => {
                seen.insert(f.name.clone());
            }
            Item::Adt(a) => {
                kinds.insert(a.name.clone());
            }
            Item::Effect(e) => {
                kinds.insert(e.name.clone());
            }
            _ => {}
        }
    }
    for i in &out.items {
        if let Item::Function(f) = i
            && untyped(i)
        {
            if !seen.insert(f.name.clone()) {
                diagnostics.push(Diagnostic::new(
                    "E0100",
                    format!("duplicate function '{}'", f.name),
                    f.span.clone(),
                ));
            }
            if let Some((module, member)) = f.name.rsplit_once(CONST_PREFIX)
                && let Some((group, _)) = member.split_once("::")
                && kinds.contains(&format!("{module}{group}"))
            {
                diagnostics.push(Diagnostic::new(
                    CONST_NAME,
                    format!("value enum `{group}` has the name of a type or effect"),
                    f.span.clone(),
                ));
            }
            if !literals.contains_key(&f.name) {
                diagnostics.push(
                    Diagnostic::new(
                        NOT_CONSTANT,
                        format!(
                            "member `{}` of an untyped value enum is not an integer built from literals and earlier members",
                            const_name(&f.name)
                        ),
                        f.span.clone(),
                    )
                    .with_help("give the enum a type (`enum E: u64 { .. }`) to use other constant expressions"),
                );
            }
        }
    }
    out.items.retain(|i| !untyped(i));
    Some((out, diagnostics))
}

/// The constant function `e` calls, when `e` is a call of one with no
/// arguments (or a block whose only content is such a call).
fn const_call(e: &Expr) -> Option<&str> {
    match &e.kind {
        ExprKind::Call { callee, args, .. } if args.is_empty() => match &callee.kind {
            ExprKind::Name(n) if is_const_function(n) => Some(n),
            _ => None,
        },
        ExprKind::Block {
            statements,
            tail: Some(t),
        } if statements.is_empty() => const_call(t),
        _ => None,
    }
}

/// Rewrites the checked array operations of every function into the forms
/// Place IR carries (see the module docs). Runs before IR lowering.
pub fn lower_world(world: &mut World) {
    let mut evaluator = ConstantEvaluator::new(world);
    let scalars = world
        .functions
        .keys()
        .filter(|name| is_const_function(name))
        .filter_map(|name| Some((name.clone(), evaluator.named_literal(name, 0)?)))
        .collect::<BTreeMap<_, _>>();
    // Constant aggregates natively read from read-only data.
    let tables = world
        .functions
        .iter()
        .filter_map(|(name, f)| {
            if !is_const_function(name) || scalars.contains_key(name) {
                return None;
            }
            let layout = Layout::of(world, &f.result).ok()?;
            if !layout.aggregate() {
                return None;
            }
            let bytes = evaluator.bytes(f, &layout).ok()??;
            Some((
                name.clone(),
                StaticConstant {
                    ty: f.result.clone(),
                    bytes: bytes.into(),
                    copy: world.mode(&f.result, &BTreeMap::new()) == Mode::Copy,
                },
            ))
        })
        .collect();
    world.constant_tables = tables;
    let mut functions = std::mem::take(&mut world.functions);
    for f in functions.values_mut() {
        if let Some(body) = &mut f.body {
            let types = &mut world.types;
            if let Some(literal) = scalars.get(&f.name) {
                body.kind = ExprKind::Literal(literal.clone());
                types.insert((body.span.start, body.span.end), f.result.clone());
            }
            walk(body, &mut |e| {
                lower_expr(e, types);
                if let ExprKind::Call {
                    callee,
                    args,
                    types,
                } = &mut e.kind
                    && args.is_empty()
                    && types.is_empty()
                    && let ExprKind::Name(n) = &mut callee.kind
                {
                    if let Some(literal) = scalars.get(n.as_str()) {
                        e.kind = ExprKind::Literal(literal.clone());
                    } else if world.constant_tables.contains_key(n.as_str()) {
                        *n = format!("{TABLE_PREFIX}{n}");
                    }
                }
            });
        }
    }
    world.functions = functions;
}

/// The callee of a use of a constant aggregate after [`lower_world`]:
/// `$table$` followed by the constant function's name. It is not a function
/// of the World. Native code reads the checked data and the evaluator
/// reconstructs copy values from it.
pub const TABLE_PREFIX: &str = "$table$";

/// The constant function a table read (`$table$` + its name) stands for.
pub fn table_function(callee: &str) -> Option<String> {
    callee.strip_prefix(TABLE_PREFIX).map(str::to_owned)
}

fn type_at<'a>(types: &'a TypeMap, e: &Expr) -> Option<&'a Type> {
    types.get(&(e.span.start, e.span.end))
}

/// Whether evaluating `e` has no effect beyond reading places.
fn place_like(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Name(_) | ExprKind::Literal(_) => true,
        ExprKind::Field(b, _) => place_like(b),
        _ => false,
    }
}

fn lower_expr(e: &mut Expr, types: &mut TypeMap) {
    let span = e.span.clone();
    let pair = |types: &mut TypeMap, at: &Span, index: &Expr, element: &Type| {
        let index_ty = type_at(types, index)
            .map(crate::numeric::default_type)
            .unwrap_or_else(|| Type::named("u64"));
        types.insert(
            (at.start, at.end),
            Type::Tuple(vec![index_ty, element.clone()]),
        );
    };
    match &mut e.kind {
        ExprKind::Call { callee, args, .. } => {
            let ExprKind::Field(base, method) = &mut callee.kind else {
                return;
            };
            let Some((element_ty, n)) = type_at(types, base)
                .and_then(element)
                .map(|(t, n)| (t.clone(), n))
            else {
                return;
            };
            match (method.as_str(), args.len()) {
                ("len", 0) => {
                    let literal = Expr {
                        kind: ExprKind::Literal(Literal::Int(n as i128)),
                        span: span.clone(),
                    };
                    e.kind = if place_like(base) {
                        literal.kind
                    } else {
                        ExprKind::Block {
                            statements: vec![Statement::Expr((**base).clone())],
                            tail: Some(Box::new(literal)),
                        }
                    };
                }
                ("set", 2) => {
                    let base = (**base).clone();
                    let at = callee.span.clone();
                    pair(types, &at, &args[0].expr, &element_ty);
                    let operands = Expr {
                        kind: ExprKind::Tuple(vec![args[0].expr.clone(), args[1].expr.clone()]),
                        span: at,
                    };
                    e.kind = ExprKind::Assign(
                        format!("{WRITE_PREFIX}=").into(),
                        Box::new(base),
                        Box::new(operands),
                    );
                }
                _ => {}
            }
        }
        ExprKind::Assign(op, l, r) if !op.starts_with(WRITE_PREFIX) => {
            let ExprKind::Index(base, index) = &l.kind else {
                return;
            };
            if matches!(index.kind, ExprKind::Range { .. }) {
                return;
            }
            let Some(element_ty) = type_at(types, base)
                .and_then(element)
                .map(|(t, _)| t.clone())
            else {
                return;
            };
            let at = l.span.clone();
            let value_ty = if op.strip_suffix('=').is_some_and(crate::numeric::is_shift) {
                type_at(types, r)
                    .map(crate::numeric::default_type)
                    .unwrap_or(Type::Infer)
            } else {
                element_ty
            };
            pair(types, &at, index, &value_ty);
            let operands = Expr {
                kind: ExprKind::Tuple(vec![(**index).clone(), (**r).clone()]),
                span: at,
            };
            let base = (**base).clone();
            e.kind = ExprKind::Assign(
                format!("{WRITE_PREFIX}{op}").into(),
                Box::new(base),
                Box::new(operands),
            );
        }
        _ => {}
    }
}

/// Constant diagnostics: initializers that are not constant expressions
/// and names that collide with another item.
pub fn check_world(world: &World) -> Vec<Diagnostic> {
    let mut out = vec![];
    let mut graph = BTreeMap::new();
    for (name, f) in &world.functions {
        if !is_const_function(name) {
            continue;
        }
        let source = const_name(name);
        if name.starts_with(CONST_PREFIX)
            && (world.adts.contains_key(source)
                || world.effects.contains_key(source)
                || world.constructor(source).is_some())
        {
            out.push(Diagnostic::new(
                CONST_NAME,
                format!("constant `{source}` has the name of a type, constructor or effect"),
                f.span.clone(),
            ));
        }
        // A value enum `E` (members `const$E::M`) may not share its name
        // with a type or effect of its module either: `E::M` would be
        // ambiguous.
        if let Some((module, member)) = name.rsplit_once(CONST_PREFIX)
            && let Some((group, _)) = member.split_once("::")
        {
            let shared = format!("{module}{group}");
            if world.adts.contains_key(&shared) || world.effects.contains_key(&shared) {
                out.push(Diagnostic::new(
                    CONST_NAME,
                    format!("value enum `{group}` has the name of a type or effect"),
                    f.span.clone(),
                ));
            }
        }
        let Some(body) = &f.body else {
            continue;
        };
        let mut dependencies = Vec::new();
        if let Some(at) = non_constant(world, body, &mut BTreeSet::new(), &mut dependencies) {
            out.push(
                Diagnostic::new(
                    NOT_CONSTANT,
                    format!("the initializer of constant `{source}` is not a constant expression"),
                    at,
                )
                .with_help(
                    "a constant is built from literals, operators, tuple, array and struct \
                     literals, and other constants",
                ),
            );
        } else {
            graph.insert(name.as_str(), dependencies);
        }
    }
    if let Some(diagnostic) = constant_cycle(world, &graph) {
        out.push(diagnostic);
    }
    out
}

fn constant_cycle(world: &World, graph: &BTreeMap<&str, Vec<(&str, Span)>>) -> Option<Diagnostic> {
    let mut visited = BTreeSet::new();
    let mut active = BTreeSet::new();
    for (&root, dependencies) in graph {
        if !visited.insert(root) {
            continue;
        }
        active.insert(root);
        let mut path = vec![(root, dependencies.iter())];
        while let Some((name, dependencies)) = path.last_mut() {
            let name = *name;
            let Some(&(dependency, ref span)) = dependencies.next() else {
                active.remove(name);
                path.pop();
                continue;
            };
            if active.contains(dependency) {
                return Some(
                    Diagnostic::new(
                        NOT_CONSTANT,
                        format!("constant `{}` has a cyclic initializer", const_name(name)),
                        span.clone(),
                    )
                    .with_related(
                        world.functions[dependency].span.clone(),
                        format!("this reference leads back to `{}`", const_name(dependency)),
                    ),
                );
            }
            if let Some(dependencies) = graph.get(dependency)
                && visited.insert(dependency)
            {
                active.insert(dependency);
                path.push((dependency, dependencies.iter()));
            }
        }
    }
    None
}

/// The span of the first part of `e` that is not constant, if any.
fn non_constant<'a>(
    world: &World,
    e: &'a Expr,
    bound: &mut BTreeSet<String>,
    dependencies: &mut Vec<(&'a str, Span)>,
) -> Option<Span> {
    match &e.kind {
        ExprKind::Literal(_) => None,
        ExprKind::Name(n) if bound.contains(n) || world.constructor(n).is_some() => None,
        ExprKind::Tuple(es) => es
            .iter()
            .find_map(|e| non_constant(world, e, bound, dependencies)),
        ExprKind::Struct { fields, .. } => fields
            .iter()
            .find_map(|(_, e)| non_constant(world, e, bound, dependencies)),
        ExprKind::Unary(_, v) | ExprKind::Field(v, _) => {
            non_constant(world, v, bound, dependencies)
        }
        ExprKind::Binary(_, a, b) | ExprKind::Index(a, b) => {
            non_constant(world, a, bound, dependencies)
                .or_else(|| non_constant(world, b, bound, dependencies))
        }
        ExprKind::Block { statements, tail } => {
            for s in statements {
                match s {
                    Statement::Let { pat, value, .. } => {
                        if let Some(at) = non_constant(world, value, bound, dependencies) {
                            return Some(at);
                        }
                        match &pat.kind {
                            PatternKind::Bind(n) => {
                                bound.insert(n.clone());
                            }
                            _ => return Some(pat.span.clone()),
                        }
                    }
                    Statement::Expr(e) => return Some(e.span.clone()),
                }
            }
            tail.as_ref()
                .and_then(|t| non_constant(world, t, bound, dependencies))
        }
        ExprKind::Call { callee, args, .. } => match &callee.kind {
            // Another constant, or a constructor applied to constants.
            ExprKind::Name(n) if is_const_function(n) && args.is_empty() => {
                dependencies.push((n, e.span.clone()));
                None
            }
            ExprKind::Name(n) if world.constructor(n).is_some() => args
                .iter()
                .find_map(|a| non_constant(world, &a.expr, bound, dependencies)),
            _ => Some(e.span.clone()),
        },
        _ => Some(e.span.clone()),
    }
}

/// The bytes of a constant's inline scalar or aggregate value in its
/// native layout, when its checked initializer can be encoded.
pub fn constant_bytes(world: &World, f: &Function) -> Result<Option<Vec<u8>>, String> {
    let layout = Layout::of(world, &f.result)?;
    ConstantEvaluator::new(world).bytes(f, &layout)
}

const MAX_CONST_DEPTH: usize = 64;

#[derive(Clone, Copy)]
struct ConstantValue<'a> {
    expr: &'a Expr,
    binding: Option<usize>,
}

impl<'a> ConstantValue<'a> {
    fn new(expr: &'a Expr) -> Self {
        Self {
            expr,
            binding: None,
        }
    }

    fn child(&self, expr: &'a Expr) -> Self {
        Self {
            expr,
            binding: self.binding,
        }
    }
}

struct ConstantBinding<'a> {
    name: &'a str,
    value: ConstantValue<'a>,
}

struct ConstantEvaluator<'a> {
    world: &'a World,
    bindings: Vec<ConstantBinding<'a>>,
    literals: BTreeMap<&'a str, Literal>,
}

impl<'a> ConstantEvaluator<'a> {
    fn new(world: &'a World) -> Self {
        Self {
            world,
            bindings: Vec::new(),
            literals: BTreeMap::new(),
        }
    }

    fn bytes(
        &mut self,
        function: &'a Function,
        layout: &Layout,
    ) -> Result<Option<Vec<u8>>, String> {
        let Some(body) = &function.body else {
            return Ok(None);
        };
        let mut out = vec![0; layout.size as usize];
        let ok = self.encode(ConstantValue::new(body), layout, &mut out, 0, 0)?;
        Ok(ok.then_some(out))
    }

    fn named_literal(&mut self, name: &'a str, depth: usize) -> Option<Literal> {
        if let Some(value) = self.literals.get(name) {
            return Some(value.clone());
        }
        let body = self.world.functions.get(name)?.body.as_ref()?;
        let literal = self.literal(ConstantValue::new(body), depth)?;
        self.literals.insert(name, literal.clone());
        Some(literal)
    }

    fn resolve(
        &mut self,
        mut value: ConstantValue<'a>,
        mut depth: usize,
        resolve_named_constants: bool,
    ) -> Option<ConstantValue<'a>> {
        loop {
            if depth > MAX_CONST_DEPTH {
                return None;
            }
            depth += 1;
            value = match &value.expr.kind {
                ExprKind::Name(name) => {
                    let mut scope = value.binding;
                    let mut resolved = None;
                    while let Some(binding) = scope.and_then(|i| self.bindings.get(i)) {
                        if binding.name == name {
                            resolved = Some(binding.value);
                            break;
                        }
                        scope = binding.value.binding;
                    }
                    match resolved {
                        Some(bound) => bound,
                        None => return self.world.constructor(name).map(|_| value),
                    }
                }
                ExprKind::Block { statements, tail } => {
                    for stmt in statements {
                        let Statement::Let {
                            pat:
                                Pattern {
                                    kind: PatternKind::Bind(name),
                                    ..
                                },
                            value: initializer,
                            ..
                        } = stmt
                        else {
                            return None;
                        };
                        let index = self.bindings.len();
                        self.bindings.push(ConstantBinding {
                            name,
                            value: value.child(initializer),
                        });
                        value.binding = Some(index);
                    }
                    value.child(tail.as_deref()?)
                }
                ExprKind::Call { callee, args, .. } if args.is_empty() => {
                    let ExprKind::Name(name) = &callee.kind else {
                        return None;
                    };
                    let name = name.strip_prefix(TABLE_PREFIX).unwrap_or(name);
                    if !is_const_function(name) {
                        return self.world.constructor(name).map(|_| value);
                    }
                    if !resolve_named_constants {
                        return Some(value);
                    }
                    ConstantValue::new(self.world.functions.get(name)?.body.as_ref()?)
                }
                ExprKind::Field(base, field) => {
                    let base = self.resolve(value.child(base), depth, true)?;
                    let ExprKind::Struct { fields, .. } = &base.expr.kind else {
                        return None;
                    };
                    base.child(&fields.iter().find(|(name, _)| name == field)?.1)
                }
                ExprKind::Index(base, index) => {
                    let Literal::Int(index) = self.literal(value.child(index), depth)? else {
                        return None;
                    };
                    let base = self.resolve(value.child(base), depth, true)?;
                    let ExprKind::Tuple(entries) = &base.expr.kind else {
                        return None;
                    };
                    base.child(entries.get(usize::try_from(index).ok()?)?)
                }
                _ => return Some(value),
            };
        }
    }

    fn literal(&mut self, value: ConstantValue<'a>, depth: usize) -> Option<Literal> {
        let value = self.resolve(value, depth, false)?;
        if let Some(name) = const_call(value.expr) {
            return self.named_literal(name, depth + 1);
        }
        let next = depth + 1;
        match &value.expr.kind {
            ExprKind::Literal(literal) => Some(literal.clone()),
            ExprKind::Unary(op, operand) => {
                let ty = type_at(&self.world.types, operand)?;
                let literal = self.literal(value.child(operand), next)?;
                crate::runtime::constant_operation(op, (literal, ty), None)
            }
            ExprKind::Binary(op, left, right) => {
                let left_ty = type_at(&self.world.types, left)?;
                let lhs = self.literal(value.child(left), next)?;
                if (op == "&&" && lhs == Literal::Bool(false))
                    || (op == "||" && lhs == Literal::Bool(true))
                {
                    return Some(lhs);
                }
                let right_ty = type_at(&self.world.types, right)?;
                let rhs = self.literal(value.child(right), next)?;
                crate::runtime::constant_operation(op, (lhs, left_ty), Some((rhs, right_ty)))
            }
            _ => None,
        }
    }

    fn encode(
        &mut self,
        value: ConstantValue<'a>,
        layout: &Layout,
        out: &mut [u8],
        at: usize,
        depth: usize,
    ) -> Result<bool, String> {
        // Table bytes contain inline values only. These types carry native
        // pointers that cannot be reconstructed from an initializer's bits.
        if crate::strings::is_text(&layout.ty)
            || crate::fip::box_inner(self.world, &layout.ty).is_some()
        {
            return Ok(false);
        }
        if matches!(layout.kind, LayoutKind::Scalar) {
            let Some(bits) = self
                .literal(value, depth)
                .and_then(|literal| scalar_bits(&literal, &layout.ty))
            else {
                return Ok(false);
            };
            put_word(out, at, bits as u64);
            if layout.size as usize == size_of::<u128>() {
                put_word(out, at + size_of::<u64>(), (bits >> u64::BITS) as u64);
            }
            return Ok(true);
        }
        let Some(value) = self.resolve(value, depth, true) else {
            return Ok(false);
        };
        match &value.expr.kind {
            ExprKind::Tuple(es) => {
                let LayoutKind::Product(fields) = &layout.kind else {
                    return Ok(false);
                };
                if fields.len() != es.len() || !matches!(layout.ty, Type::Tuple(_)) {
                    return Ok(false);
                }
                for (f, e) in fields.iter().zip(es) {
                    if !self.encode(
                        value.child(e),
                        &f.layout,
                        out,
                        at + f.offset as usize,
                        depth + 1,
                    )? {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
            ExprKind::Struct {
                name,
                fields: values,
            } => {
                let Some((tag, fields)) = layout.variant(name) else {
                    return Ok(false);
                };
                if fields.len() != values.len() {
                    return Ok(false);
                }
                write_tag(layout, out, at, tag);
                for f in fields {
                    let Some((_, e)) = values.iter().find(|(n, _)| *n == f.name) else {
                        return Ok(false);
                    };
                    if !self.encode(
                        value.child(e),
                        &f.layout,
                        out,
                        at + f.offset as usize,
                        depth + 1,
                    )? {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
            ExprKind::Call { callee, args, .. } => {
                let ExprKind::Name(name) = &callee.kind else {
                    return Ok(false);
                };
                if self.world.constructor(name).is_none() {
                    return Ok(false);
                }
                let Some((tag, fields)) = layout.variant(name) else {
                    return Ok(false);
                };
                if fields.len() != args.len() {
                    return Ok(false);
                }
                write_tag(layout, out, at, tag);
                for (field, arg) in fields.iter().zip(args) {
                    if !self.encode(
                        value.child(&arg.expr),
                        &field.layout,
                        out,
                        at + field.offset as usize,
                        depth + 1,
                    )? {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
            ExprKind::Name(name) => {
                let Some((tag, [])) = layout.variant(name) else {
                    return Ok(false);
                };
                if self.world.constructor(name).is_none() {
                    return Ok(false);
                }
                write_tag(layout, out, at, tag);
                Ok(true)
            }
            _ => Ok(false),
        }
    }
}

fn put_word(out: &mut [u8], at: usize, word: u64) {
    out[at..at + size_of::<u64>()].copy_from_slice(&word.to_ne_bytes());
}

fn write_tag(layout: &Layout, out: &mut [u8], at: usize, tag: usize) {
    if matches!(layout.kind, LayoutKind::Enum(_)) {
        put_word(out, at, tag as u64);
    }
}

/// Integers are sign- or zero-extended, floats retain their declared width.
fn scalar_bits(literal: &Literal, ty: &Type) -> Option<u128> {
    match (literal, ty.name()) {
        (Literal::Bool(b), "bool") => Some(u128::from(*b)),
        (Literal::Float(x), "f64") => Some(u128::from(x.to_bits())),
        (Literal::Float(x), "f32") => Some(u128::from((*x as f32).to_bits())),
        (Literal::WideInt(n), "u128") => Some(*n),
        (Literal::Int(n), name) => {
            let kind = crate::numeric::IntegerKind::from_name(name)?;
            kind.fits(*n).then_some(*n as u128)
        }
        _ => None,
    }
}
