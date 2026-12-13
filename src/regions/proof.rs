//! Check the model against the types the source checker actually assigned.
//! Intern labels, including generated ones, without assuming their spelling.
use super::{
    Cut, INSERT_OPERATION, REGION_EFFECT, SET_OPERATION, is_handle_name, pattern_binds,
    payload_parts, row_label, ty_of, visit_expr,
};
use crate::ast::{
    Effect, Effects, Expr, ExprKind, Module, Pass, Pattern, PatternKind, Span, Statement, Type,
};
use crate::check::{World, free_names};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt::Write as _;
use std::io::Write as _;
use std::process::{Command, Stdio};

type Entry<'a> = (Option<&'a Pattern>, &'a Expr);

thread_local! {
    // Capture the environment after moving the mark. A rejected rewind
    // need not leave a typed body in the final world.
    static OWNER_SCANS: RefCell<Option<OwnerLog>> = const { RefCell::new(None) };
    // Snapshots in consumption order for the single block under audit.
    static CUT_SCANS: RefCell<Option<VecDeque<Cut>>> = const { RefCell::new(None) };
}

pub(super) fn record_cut(cut: &Cut) {
    CUT_SCANS.with_borrow_mut(|scans| {
        if let Some(log) = scans {
            log.push_back(cut.clone());
        }
    });
}

// A module has one namespace for the owner scan, checkpoint resolution
// and expression types. Two modules can share a span and a lexical label.
#[derive(Default)]
struct OwnerLog {
    shapes: Shapes,
    tables: Vec<OwnerTable>,
}

struct OwnerTable {
    span: Span,
    cap: usize,
    rows: String,
    rejected: bool,
}

pub(crate) fn record_owners<'a>(
    span: &Span,
    cap: &str,
    bindings: impl Iterator<Item = (&'a str, &'a Type, &'a [Vec<String>])>,
    linear: impl Fn(&Type) -> bool,
    rejected: bool,
) {
    OWNER_SCANS.with_borrow_mut(|scans| {
        let Some(OwnerLog { shapes, tables }) = scans else {
            return;
        };
        let id = shapes.label(cap);
        let mut rows = Vec::new();
        for (name, ty, moved) in bindings {
            let name = shapes.label(name);
            let ty = shapes.owner(ty, &linear);
            let paths: Vec<Vec<_>> = moved
                .iter()
                .map(|path| path.iter().map(|field| shapes.label(field)).collect())
                .collect();
            rows.push(format!("⟨{name}, {ty}, {paths:?}⟩"));
        }
        tables.push(OwnerTable {
            span: span.clone(),
            cap: id,
            rows: format!("[{}]", rows.join(", ")),
            rejected,
        });
    });
}

struct Scan {
    code: String,
    indexed_code: String,
    snapshot: String,
    result: Option<bool>,
    owner_rows: String,
    live: bool,
}

struct BlockScan {
    code: String,
    accepted: bool,
}

#[derive(Default)]
struct Shapes {
    labels: BTreeMap<String, usize>,
}

impl Shapes {
    fn label(&mut self, name: &str) -> usize {
        let next = self.labels.len();
        *self.labels.entry(name.to_owned()).or_insert(next)
    }

    fn product(items: impl Iterator<Item = String>) -> String {
        items.fold(".empty".to_string(), |rest, t| {
            format!("(.pair {t} {rest})")
        })
    }

    fn effects(&mut self, row: &Effects) -> String {
        Self::product(row.instances.iter().map(|e| {
            let label = match &e.label {
                Some(name) => format!("(some {})", self.label(name)),
                None => "none".to_string(),
            };
            let args = Self::product(e.args.iter().map(|t| self.ty(t)));
            format!("(.effect {label} {args})")
        }))
    }

    fn ty(&mut self, ty: &Type) -> String {
        if let Some((name, payload)) = payload_parts(ty) {
            return format!("(.storage {} {})", self.label(name), self.ty(payload));
        }
        if let Type::Named(name, args) = ty
            && is_handle_name(name)
            && let [r] = args.as_slice()
            && let Some(label) = row_label(r)
        {
            return format!("(.key {})", self.label(label));
        }
        match ty {
            Type::Named(_, args) | Type::Tuple(args) => {
                Self::product(args.iter().map(|t| self.ty(t)))
            }
            Type::Function {
                params,
                result,
                effects,
                ..
            } => {
                let params = Self::product(params.iter().map(|(_, t)| self.ty(t)));
                format!(
                    "(.function {params} {} {})",
                    self.ty(result),
                    self.effects(effects)
                )
            }
            Type::Row(row) => self.effects(row),
            Type::Infer | Type::IntLiteral(_) | Type::PartITerm(_) => ".empty".to_string(),
        }
    }

    fn expression(&mut self, world: &World, e: &Expr) -> String {
        self.ty(ty_of(world, e).unwrap_or(&Type::Infer))
    }

    fn owner(&mut self, ty: &Type, linear: &impl Fn(&Type) -> bool) -> String {
        if let Some((label, payload)) = payload_parts(ty) {
            return format!(
                "(.storage {} {} {})",
                self.label(label),
                linear(payload),
                self.owner(payload, linear)
            );
        }
        match ty {
            Type::Named(_, args) | Type::Tuple(args) => {
                Self::product(args.iter().map(|t| self.owner(t, linear)))
            }
            _ => ".empty".to_owned(),
        }
    }

    fn names<'a>(&mut self, pats: impl IntoIterator<Item = &'a Pattern>) -> Vec<usize> {
        pats.into_iter()
            .flat_map(pattern_binds)
            .map(|n| self.label(&n))
            .collect()
    }

    // Keep every use, including locally bound occurrences that share a
    // spelling with a captured name. The kernel computes the free set.
    fn tree(&mut self, world: &World, e: &Expr) -> String {
        fn sequence(parts: impl Iterator<Item = String>) -> String {
            parts
                .reduce(|a, b| format!("(.both {a} {b})"))
                .unwrap_or_else(|| ".empty".into())
        }

        let children = match &e.kind {
            ExprKind::Literal(_) | ExprKind::Continue => ".empty".into(),
            ExprKind::Name(n) => format!("(.name {} {})", self.label(n), self.expression(world, e)),
            ExprKind::Tuple(es) => sequence(es.iter().map(|v| self.tree(world, v))),
            ExprKind::Struct { fields, .. } => {
                sequence(fields.iter().map(|(_, v)| self.tree(world, v)))
            }
            ExprKind::Block { statements, tail } => {
                let tail = sequence(tail.iter().map(|v| self.tree(world, v)));
                statements.iter().rev().fold(tail, |rest, s| match s {
                    Statement::Let { pat, value, .. } => format!(
                        "(.both {} (.scope {:?} {rest}))",
                        self.tree(world, value),
                        self.names([pat])
                    ),
                    Statement::Expr(v) => format!("(.both {} {rest})", self.tree(world, v)),
                })
            }
            ExprKind::Call { callee, args, .. } => sequence(
                std::iter::once(callee.as_ref())
                    .chain(args.iter().map(|arg| &arg.expr))
                    .map(|v| self.tree(world, v)),
            ),
            ExprKind::Field(v, _) | ExprKind::Try(v) | ExprKind::Unary(_, v) => self.tree(world, v),
            ExprKind::Index(a, b)
            | ExprKind::Binary(_, a, b)
            | ExprKind::Assign(_, a, b)
            | ExprKind::Range {
                start: a, end: b, ..
            } => {
                format!("(.both {} {})", self.tree(world, a), self.tree(world, b))
            }
            ExprKind::If {
                condition,
                then,
                otherwise,
            } => format!(
                "(.both {} (.choice {} {}))",
                self.tree(world, condition),
                self.tree(world, then),
                sequence(otherwise.iter().map(|v| self.tree(world, v))),
            ),
            ExprKind::Match { value, arms } => {
                let cases = arms
                    .iter()
                    .rev()
                    .fold(".empty".to_owned(), |rest, (pat, v)| {
                        format!(
                            "(.choice (.scope {:?} {}) {rest})",
                            self.names([pat]),
                            self.tree(world, v)
                        )
                    });
                format!("(.both {} {cases})", self.tree(world, value))
            }
            ExprKind::Loop(body) => format!("(.loop {})", self.tree(world, body)),
            ExprKind::For { pat, iter, body } => format!(
                "(.both {} (.loop (.scope {:?} {})))",
                self.tree(world, iter),
                self.names([pat]),
                self.tree(world, body)
            ),
            ExprKind::Break(v) | ExprKind::Return(v) => {
                sequence(v.iter().map(|v| self.tree(world, v)))
            }
            ExprKind::Closure { params, body, .. } => {
                let ns: Vec<_> = params.iter().map(|p| self.label(&p.name)).collect();
                format!("(.scope {ns:?} {})", self.tree(world, body))
            }
            ExprKind::Handle {
                state,
                body,
                ret,
                ops,
                ..
            } => {
                let init = sequence(state.iter().map(|(_, v)| self.tree(world, v)));
                let clauses = sequence(std::iter::once(ret.as_ref()).chain(ops).map(|c| {
                    format!(
                        "(.scope {:?} {})",
                        self.names(&c.pats),
                        self.tree(world, &c.body)
                    )
                }));
                format!(
                    "(.both {init} (.both {} {clauses}))",
                    self.tree(world, body)
                )
            }
        };
        // Export the callee and all actuals, including the mode of
        // each argument. Lean reconstructs the implicit writes.
        let op = match &e.kind {
            ExprKind::Assign(_, _, rhs) => format!(".assign {}", self.expression(world, rhs)),
            ExprKind::Closure { .. } => format!(".closure {}", self.expression(world, e)),
            ExprKind::Handle {
                state: Some((_, init)),
                ..
            } => {
                format!(".handler {}", self.expression(world, init))
            }
            ExprKind::Call { callee, args, .. } => {
                let target = match &callee.kind {
                    ExprKind::Name(n) if world.functions.contains_key(n) => ".globalFn".to_owned(),
                    ExprKind::Name(_) => format!("(.localFn {})", self.expression(world, callee)),
                    ExprKind::Field(obj, op) => format!(
                        "(.method {} {})",
                        self.expression(world, obj),
                        matches!(op.as_str(), SET_OPERATION | INSERT_OPERATION)
                    ),
                    _ => format!("(.indirect {})", self.expression(world, callee)),
                };
                let actuals = args
                    .iter()
                    .map(|arg| {
                        format!(
                            "({}, {})",
                            self.expression(world, &arg.expr),
                            arg.pass == Pass::Inout
                        )
                    })
                    .collect::<Vec<_>>();
                format!(".call {target} [{}]", actuals.join(", "))
            }
            _ => return children,
        };
        format!(
            "(.node ({}, {}) ({op}) {children})",
            e.span.start, e.span.end
        )
    }

    fn uses(&mut self, world: &World, e: &Expr) -> String {
        format!("(ScopedExpr.reads {})", self.tree(world, e))
    }

    // Export syntax and types, leaving brand tests and the decision about
    // whether a call can publish an edge to the kernel. All argument sites
    // of a call contribute to a single diagnostic at the call's span.
    fn sites(&mut self, world: &World, e: &Expr) -> Vec<String> {
        let mut sites = Vec::new();
        match &e.kind {
            ExprKind::Assign(_, _, rhs) => {
                sites.push(format!(".assign {}", self.expression(world, rhs)));
            }
            ExprKind::Handle {
                state: Some((_, init)),
                ..
            } => {
                sites.push(format!(".handler {}", self.expression(world, init)));
            }
            ExprKind::Closure { .. } => {
                sites.push(format!(
                    "closureSite {} {}",
                    self.expression(world, e),
                    self.uses(world, e)
                ));
            }
            ExprKind::Call { callee, args, .. } => {
                let receiver = match &callee.kind {
                    ExprKind::Field(object, _) => {
                        format!("(.method {})", self.expression(world, object))
                    }
                    ExprKind::Name(_) => ".named".into(),
                    _ => ".indirect".into(),
                };
                match &callee.kind {
                    ExprKind::Name(name) if world.functions.contains_key(name) => {}
                    ExprKind::Field(..) => {}
                    _ => sites.push(format!(".invoke {}", self.expression(world, callee))),
                }
                for (i, arg) in args.iter().enumerate() {
                    let stored = i + 1 == args.len()
                        && matches!(&callee.kind,
                        ExprKind::Field(_, op) if matches!(op.as_str(), SET_OPERATION | INSERT_OPERATION));
                    sites.push(format!(
                        ".argument {receiver} {} {} {stored}",
                        self.expression(world, &arg.expr),
                        arg.pass == Pass::Inout
                    ));
                }
            }
            _ => {}
        }
        sites
    }

    // Export each side independently. The kernel decides when to
    // split the tuple and when to use the initializer's whole origin.
    fn binder(&mut self, pat: &Pattern) -> String {
        if let PatternKind::Tuple(ps) = &pat.kind {
            return ps.iter().rev().fold("(.group [])".to_owned(), |tail, p| {
                format!("(.tuple {} {tail})", self.binder(p))
            });
        }
        let names = self.names([pat]);
        format!("(.group {names:?})")
    }

    fn initializer(&mut self, world: &World, e: &Expr) -> String {
        match &e.kind {
            ExprKind::Name(n) => format!("(.atom (.name {}))", self.label(n)),
            ExprKind::Tuple(vs) => {
                let whole = self.expression(world, e);
                vs.iter()
                    .rev()
                    .fold("(.atom (.value .empty))".to_owned(), |tail, v| {
                        format!("(.tuple {whole} {} {tail})", self.initializer(world, v))
                    })
            }
            _ => format!("(.atom (.value {}))", self.expression(world, e)),
        }
    }

    // Keep the method, nominal type and row structure separate. The kernel
    // resolves the brand and selects opens and closes for both scans.
    fn symbols(&mut self) -> String {
        format!(
            "⟨{}, {}, {}, {}, {}⟩",
            self.label(REGION_EFFECT),
            self.label(super::WATERMARK_TYPE),
            self.label(super::CHECKPOINT_OPERATION),
            self.label(super::COMMIT_OPERATION),
            self.label(super::REWIND_OPERATION),
        )
    }

    fn head_type(&mut self, ty: Option<&Type>) -> String {
        let Some(Type::Named(name, args)) = ty else {
            return ".other".into();
        };
        let arguments = args
            .iter()
            .map(|arg| {
                let Type::Row(row) = arg else {
                    return ".other".to_owned();
                };
                let effects = row
                    .instances
                    .iter()
                    .map(|effect| {
                        let label = effect.label.as_ref().map_or_else(
                            || "none".to_owned(),
                            |n| format!("some {}", self.label(n)),
                        );
                        format!(
                            "⟨{}, {label}, {}⟩",
                            self.label(&effect.name),
                            effect.args.len()
                        )
                    })
                    .collect::<Vec<_>>();
                format!(".row {} [{}]", row.tail.is_some(), effects.join(", "))
            })
            .collect::<Vec<_>>();
        format!("(.named {} [{}])", self.label(name), arguments.join(", "))
    }

    fn statement_call(&mut self, world: &World, e: &Expr) -> String {
        let ExprKind::Call { callee, args, .. } = &e.kind else {
            return ".other".into();
        };
        let ExprKind::Field(_, method) = &callee.kind else {
            return ".other".into();
        };
        let arguments = args
            .iter()
            .map(|arg| {
                let name = match &arg.expr.kind {
                    ExprKind::Name(n) => format!("some {}", self.label(n)),
                    _ => "none".to_owned(),
                };
                format!("({name}, {})", self.head_type(ty_of(world, &arg.expr)))
            })
            .collect::<Vec<_>>();
        format!(
            ".field {} {} [{}]",
            self.label(method),
            self.head_type(ty_of(world, e)),
            arguments.join(", ")
        )
    }

    fn step(&mut self, world: &World, (pat, e): Entry<'_>) -> String {
        let pattern = match pat {
            Some(Pattern {
                kind: PatternKind::Bind(name),
                ..
            }) => format!(".direct {}", self.label(name)),
            Some(pat) => format!(".other {}", self.binder(pat)),
            None => ".other (.group [])".to_owned(),
        };
        let rhs = self.initializer(world, e);
        let tree = self.tree(world, e);
        let call = self.statement_call(world, e);
        format!("⟨{pattern}, {rhs}, {tree}, {call}⟩")
    }

    fn audit_block(
        &mut self,
        world: &World,
        block: &Expr,
        tables: &[OwnerTable],
        scans: &mut Vec<Scan>,
        blocks: &mut Vec<BlockScan>,
    ) {
        let ExprKind::Block { statements, tail } = &block.kind else {
            return;
        };
        let entries: Vec<Entry<'_>> = statements
            .iter()
            .map(|s| match s {
                Statement::Let { pat, value, .. } => (Some(pat), value),
                Statement::Expr(e) => (None, e),
            })
            .chain(tail.as_deref().map(|e| (None, e)))
            .collect();
        let mut proven = BTreeSet::new();
        let mut rows = vec![];
        CUT_SCANS.set(Some(VecDeque::new()));
        super::rewind_flow(world, statements, tail.as_deref(), &mut proven, &mut rows);
        let mut cuts = CUT_SCANS.take().unwrap();
        let mut accepted = rows.is_empty();
        let mut block_owners = BTreeMap::new();
        let mut has_rewind = false;
        for (i, &(pat, e)) in entries.iter().enumerate() {
            let Some((super::REWIND_OPERATION, arg)) = super::mark_operation(world, e) else {
                continue;
            };
            has_rewind = true;
            let ExprKind::Name(mark) = &arg.kind else {
                accepted = false;
                continue;
            };
            // Only the compiler's verdict comes from rewind_flow. Pass the
            // entire prefix, including commits, to the kernel for selection.
            let result = proven.remove(&e.span.start).then(|| {
                !rows
                    .iter()
                    .any(|d| d.related.iter().any(|r| r.span == e.span))
            });
            let prior = entries[..i]
                .iter()
                .map(|&s| self.step(world, s))
                .collect::<Vec<_>>();
            let mut later = Vec::new();
            if pat.is_some() {
                later.push(format!("(.empty, {:?})", self.names(pat)));
            }
            for &(pat, expr) in &entries[i + 1..] {
                let uses = self.uses(world, expr);
                let names = self.names(pat);
                later.push(format!("({uses}, {names:?})"));
            }
            let name = self.label(mark);
            let symbols = self.symbols();
            let inputs = |steps: &str| {
                format!(
                    "{name} ({steps} {symbols} [{}]) [{}]",
                    prior.join(", "),
                    later.join(", ")
                )
            };
            let code = inputs("directSteps");
            let indexed_code = inputs("indexedSteps");
            // Inspect the cut before Rust invalidates the names. Check
            // both membership and absence over the entire interned scope,
            // including aliases that have since been shadowed.
            let expected = if result.is_some() {
                let cut = cuts.pop_front().expect("missing snapshot for a direct cut");
                let brand = self.label(cut.cap.label.as_deref().unwrap());
                let mut young: Vec<_> = cut.young.iter().map(|n| self.label(n)).collect();
                young.sort_unstable();
                let writes: Vec<_> = cut.writes.iter().map(|s| (s.start, s.end)).collect();
                format!("some ({brand}, {young:?}, {writes:?})")
            } else {
                "none".to_owned()
            };
            let snapshot = format!(
                "(rustMarks {symbols} [{}] {name}).map (fun c => (c.cap, (List.range {}).filter c.young, c.writes)) = {expected}",
                prior.join(", "),
                self.labels.len()
            );
            let cap = self.label(ty_of(world, arg).and_then(super::watermark_label).unwrap());
            let owner = tables
                .iter()
                .rev()
                .find(|t| t.span == e.span && t.cap == cap)
                .expect("typed rewind missing its owner table for this region");
            block_owners.insert(i, owner.rows.as_str());
            accepted &= result.is_some() && !owner.rejected;
            scans.push(Scan {
                code,
                indexed_code,
                snapshot,
                result,
                owner_rows: owner.rows.clone(),
                live: owner.rejected,
            });
        }
        assert!(proven.is_empty());
        assert!(cuts.is_empty());
        if has_rewind {
            let statements = entries
                .into_iter()
                .enumerate()
                .map(|(i, entry)| {
                    let step = self.step(world, entry);
                    let owners = block_owners.get(&i).copied().unwrap_or("[]");
                    format!("⟨{step}, {owners}⟩")
                })
                .collect::<Vec<_>>();
            blocks.push(BlockScan {
                code: format!(
                    "(let k : RegionSymbols := {}; let block : List FlowStatement := [{}]; (rustScan k (fun _ => none) noDead block, flowScan k [] noDead block))",
                    self.symbols(),
                    statements.join(", ")
                ),
                accepted,
            });
        }
    }
}

#[test]
fn checked_type_trees_agree_with_lean() {
    let Some(lean) = std::env::var_os("VESPER_LEAN") else {
        eprintln!("set VESPER_LEAN to audit the region type classifier");
        return;
    };
    let mut cases = BTreeSet::new();
    let mut heads = BTreeSet::new();
    let mut mark_shapes = Shapes::default();
    let symbols = mark_shapes.symbols();
    let mut scopes = BTreeSet::new();
    let mut decisions = BTreeSet::new();
    let mut locations = BTreeSet::new();
    let mut scans = Vec::new();
    let mut blocks = Vec::new();
    let mut count = 0;
    let mut owners = Vec::new();
    for entry in std::fs::read_dir("tests/regions").unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|ext| ext != "ves") {
            continue;
        }
        let parsed = crate::parser::parse(&std::fs::read_to_string(&path).unwrap());
        assert!(parsed.diagnostics.is_empty(), "{path:?}");
        let world = audit_intervals(&parsed.module, &mut scans, &mut owners, &mut blocks);
        for ty in world.types.values() {
            let label = super::watermark_label(ty).map(|n| mark_shapes.label(n));
            heads.insert((mark_shapes.head_type(Some(ty)), label));
        }
        let mut shapes = Shapes::default();
        let types: Vec<_> = world.types.values().map(|ty| (ty, shapes.ty(ty))).collect();
        let labels = shapes.labels.clone();
        for body in world.functions.values().filter_map(|f| f.body.as_ref()) {
            let tree = shapes.uses(&world, body);
            let names: Vec<_> = free_names(body)
                .iter()
                .map(|name| shapes.label(name))
                .collect();
            scopes.insert((tree, names));
        }
        for (label, id) in labels {
            let cap = Effect {
                label: Some(label),
                name: REGION_EFFECT.to_owned(),
                args: vec![],
            };
            for (ty, tree) in &types {
                let branded = crate::check::contains_capability(ty, &cap);
                let mutable = super::contains_storage_of(ty, &cap);
                cases.insert((tree.clone(), id, branded, mutable));
                count += 1;
            }
            for body in world.functions.values().filter_map(|f| f.body.as_ref()) {
                let mut cut = Cut {
                    cap: cap.clone(),
                    young: BTreeSet::new(),
                    writes: vec![],
                };
                cut.observe(&world, body);
                let spans: Vec<_> = cut.writes.iter().map(|s| (s.start, s.end)).collect();
                locations.insert((shapes.tree(&world, body), id, spans));
                visit_expr(body, &mut |e| {
                    let sites = shapes.sites(&world, e);
                    if !sites.is_empty() {
                        decisions.insert((sites.join(", "), id, cut.writes.contains(&e.span)));
                    }
                });
            }
        }
    }
    assert!(cases.iter().any(|(_, _, _, mutable)| *mutable));
    assert!(cases.iter().any(|(_, _, branded, _)| !branded));
    eprintln!(
        "auditing {count} type and label pairs, {} distinct reductions",
        cases.len()
    );
    let mut audit = std::fs::read_to_string("lean/StrataRegions.lean").unwrap();
    audit.push_str("\nopen Vesper.StrataRegions\n");
    let marks = heads.iter().filter(|(_, label)| label.is_some()).count();
    assert!(marks > 0 && marks < heads.len());
    eprintln!("auditing {} type heads ({marks} watermarks)", heads.len());
    for (head, label) in heads {
        let expected = label.map_or_else(|| "none".to_owned(), |id| format!("some {id}"));
        writeln!(audit, "example : (let k : RegionSymbols := {symbols}; let ty : HeadType := {head}; (ty.markLabel k, decodeLabel (ty.markCode k))) = ({expected}, {expected}) := rfl").unwrap();
    }
    for (tree, id, branded, mutable) in cases {
        writeln!(audit, "example : (let t : CapShape := {tree}; (t.branded {id}, t.mutableAt {id})) = ({branded}, {mutable}) := rfl").unwrap();
    }
    eprintln!("auditing {} distinct scoped bodies", scopes.len());
    for (tree, free) in scopes {
        // Rust uses a set. Stage 2 sorts and deduplicates after walking.
        // Compare both inclusions so neither order nor duplicates matter.
        writeln!(audit, "example : (let t : TypedUses := {tree}; let ns : List Nat := {free:?}; let raw := t.walk []; raw.all ns.contains && ns.all raw.contains) = true := rfl").unwrap();
    }
    assert!(decisions.iter().any(|(_, _, observed)| *observed));
    assert!(locations.iter().any(|(_, _, locs)| !locs.is_empty()));
    eprintln!("auditing {} ordered write-location lists", locations.len());
    for (tree, id, spans) in locations {
        writeln!(
            audit,
            "example : ScopedExpr.locations {id} {tree} = {spans:?} := rfl"
        )
        .unwrap();
    }
    assert!(decisions.iter().any(|(_, _, observed)| !observed));
    eprintln!("auditing {} distinct write decisions", decisions.len());
    for (sites, id, observed) in decisions {
        writeln!(audit, "example : ([{sites}] : List WriteSite).any (WriteSite.observe {id}) = {observed} := rfl").unwrap();
    }
    let cases = std::fs::read_to_string("tests/regions/rewind_cases.txt").unwrap();
    for body in cases.lines().chain([
        "let x = r.ref(1); r.rewind(sink m); let x = keep; r.get(x)",
        "let pair = (keep, r.box(2)); let (_, y) = pair; r.rewind(sink m); r.get(y)",
        "let pair = (keep, r.box(2)); let (x, _) = pair; r.rewind(sink m); let x = keep; r.get(x)",
        "let pair = (keep, r.box(2)); let (x, x) = pair; r.rewind(sink m); r.get(x)",
        "let x = r.ref(1); r.rewind(sink m); let x = r.get(x); x",
        "let n = r.checkpoint(); let x = r.box(2); r.rewind(sink n); r.rewind(sink m); r.get(keep)",
        "let (x, y) = (keep, r.ref(1)); r.rewind(sink m); r.get(x)",
        "r.commit(sink m); r.rewind(sink m); r.get(keep)",
        "r.rewind(sink m); r.rewind(sink m); r.get(keep)",
        "let n = r.checkpoint(); let m = n; r.rewind(sink m); r.get(keep)",
        "r.commit(sink m); let m = r.checkpoint(); r.rewind(sink m); r.get(keep)",
        "let x = r.box(2); let n = r.checkpoint(); let y = x; r.rewind(sink n); let v = r.get(y); r.rewind(sink m); v",
        "let x = r.box(2); let n = r.checkpoint(); let y = x; r.rewind(sink n); r.rewind(sink m); r.get(y)",
        "let n = r.checkpoint(); let x = r.box(2); r.commit(sink n); let n = r.checkpoint(); let y = x; r.rewind(sink n); r.rewind(sink m); r.get(y)",
    ]) {
        let parsed = crate::parser::parse(&format!(
            "fn main() -> i64 {{ region r {{ let keep = r.box(1); let outer = r.box(keep); let m = r.checkpoint(); {body} }} }}"
        ));
        assert!(parsed.diagnostics.is_empty(), "{body}");
        audit_intervals(&parsed.module, &mut scans, &mut owners, &mut blocks);
    }
    // Keep both brands live at once. A reference allocated under the
    // outer mark is old for the inner one, even through a tuple binding.
    for (result, accepted) in [("s.get(y)", true), ("r.get(x)", false)] {
        let parsed = crate::parser::parse(&format!(
            "fn main() -> i64 {{ region r {{ region s {{
                let keep = s.ref(42); let a = r.checkpoint(); let b = s.checkpoint();
                let (x, y) = (r.ref(1), keep);
                s.rewind(sink b); r.rewind(sink a); {result}
            }} }} }}"
        ));
        assert!(parsed.diagnostics.is_empty(), "{result}");
        let start = scans.len();
        audit_intervals(&parsed.module, &mut scans, &mut owners, &mut blocks);
        let pair = &scans[start..];
        assert_eq!(pair.len(), 2);
        assert_eq!(pair[0].result, Some(true));
        assert_eq!(pair[1].result, Some(accepted));
    }
    // Both marks discard x. One read yields a single diagnostic related
    // to the later rewind. No per-site verdict can be inferred for the
    // first rewind from the absence of a diagnostic pointing to it.
    for (tail, accepted) in [
        ("r.get(x)", false),
        ("let x = keep; r.get(x)", true),
        ("let x = r.get(x); x", false),
    ] {
        let parsed = crate::parser::parse(&format!(
            "fn main() -> i64 {{ region r {{
                let keep = r.ref(42); let m = r.checkpoint(); let n = r.checkpoint();
                let x = r.ref(1); r.rewind(sink n); r.rewind(sink m); {tail}
            }} }}"
        ));
        assert!(parsed.diagnostics.is_empty(), "{tail}");
        let mut sites = Vec::new();
        let start = blocks.len();
        audit_intervals(&parsed.module, &mut sites, &mut owners, &mut blocks);
        assert_eq!(sites.len(), 2);
        assert_eq!(sites[0].result, Some(true));
        assert_eq!(sites[1].result, Some(accepted));
        assert_eq!(blocks.len(), start + 1);
        assert_eq!(blocks[start].accepted, accepted);
    }
    let passed = blocks.iter().filter(|b| b.accepted).count();
    assert!(passed > 0 && passed < blocks.len());
    eprintln!("auditing {} full blocks ({passed} accepted)", blocks.len());
    for BlockScan { code, accepted } in blocks {
        writeln!(audit, "example : {code} = ({accepted}, {accepted}) := rfl").unwrap();
    }
    let rejected = owners.iter().filter(|table| table.rejected).count();
    assert!(rejected > 0 && rejected < owners.len());
    eprintln!(
        "auditing {} owner tables ({rejected} with E0795)",
        owners.len()
    );
    for OwnerTable {
        cap,
        rows,
        rejected,
        ..
    } in owners
    {
        writeln!(
            audit,
            "example : stageLive {cap} [] {rows} = {rejected} := rfl"
        )
        .unwrap();
    }
    let accepted = scans.iter().filter(|s| s.result == Some(true)).count();
    let missing = scans.iter().filter(|s| s.result.is_none()).count();
    assert!(accepted > 0 && missing > 0 && accepted + missing < scans.len());
    eprintln!(
        "auditing {} rewind sites ({accepted} accepted, {missing} without a direct mark)",
        scans.len()
    );
    let joined = scans.len();
    let mut linear_only = 0;
    for Scan {
        code,
        indexed_code,
        snapshot,
        result,
        owner_rows,
        live,
    } in scans
    {
        writeln!(audit, "example : {snapshot} := rfl").unwrap();
        let expected = result.map_or_else(|| "none".to_owned(), |ok| format!("some ({ok}, {ok})"));
        writeln!(audit, "example : sourceVerdicts {code} = {expected} := rfl").unwrap();
        if live && result == Some(true) {
            linear_only += 1;
        }
        let verdict =
            result.map_or_else(|| "none".to_owned(), |ok| format!("some {}", ok && !live));
        writeln!(
            audit,
            "example : decideRewind {code} {owner_rows} = {verdict} := rfl"
        )
        .unwrap();
        writeln!(
            audit,
            "example : tableDecision {indexed_code} {owner_rows} = {verdict} := rfl"
        )
        .unwrap();
    }
    eprintln!("auditing {joined} combined decisions ({linear_only} rejected by ownership alone)");
    assert!(linear_only > 0);
    let mut child = Command::new(lean)
        .arg("--stdin")
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(audit.as_bytes())
        .unwrap();
    assert!(child.wait().unwrap().success());
}

fn audit_intervals(
    module: &Module,
    scans: &mut Vec<Scan>,
    owners: &mut Vec<OwnerTable>,
    blocks: &mut Vec<BlockScan>,
) -> World {
    OWNER_SCANS.set(Some(OwnerLog::default()));
    let world = crate::check::check(module).world;
    let OwnerLog { mut shapes, tables } = OWNER_SCANS.take().unwrap();
    for body in world.functions.values().filter_map(|f| f.body.as_ref()) {
        visit_expr(body, &mut |node| {
            shapes.audit_block(&world, node, &tables, scans, blocks)
        });
    }
    owners.extend(tables);
    world
}
