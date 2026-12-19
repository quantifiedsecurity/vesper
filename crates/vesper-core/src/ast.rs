//! Surface HIR. Every node retains its source range for diagnostics and tooling.
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, ops::Range};

mod source_table;
mod spans;
pub use source_table::{PackageFileId, SourceFileRange, SourceLayout, SourceTable, SourceView};
pub use spans::VisitSpans;

/// Ordinary infix operators fit inline. Longer user-defined spellings share their text.
pub type InfixOperator = smol_str::SmolStr;

pub type Span = Range<usize>;
pub type TypeMap = SourceTable<Type>;
/// A supplied secondary source label. Its range and causal meaning are
/// validated by producers and source-aware adapters, not by this metadata DTO.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiagnosticLabel {
    pub span: Span,
    pub message: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diagnostic {
    pub code: String,
    pub message: String,
    pub span: Span,
    /// Ordered secondary evidence; labels do not authorize edits or prove facts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub related: Vec<DiagnosticLabel>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub help: Option<String>,
}
impl Diagnostic {
    pub fn new(code: &str, message: impl Into<String>, span: Span) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            span,
            related: Vec::new(),
            help: None,
        }
    }
    pub fn with_related(mut self, span: Span, message: impl Into<String>) -> Self {
        self.related.push(DiagnosticLabel {
            span,
            message: message.into(),
        });
        self
    }
    pub fn with_help(mut self, message: impl Into<String>) -> Self {
        self.help = Some(message.into());
        self
    }
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Mode {
    Copy,
    #[default]
    Affine,
    Linear,
}
impl Mode {
    pub fn join(self, other: Self) -> Self {
        self.max(other)
    }
    pub fn meet(self, other: Self) -> Self {
        self.min(other)
    }
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Pass {
    #[default]
    In,
    Inout,
    Sink,
    Out,
    Escrow,
}
/// Private function associated with a linear struct by its terminal clause.
pub const REAP_PREFIX: &str = "$reap$";
pub const RESUME_PROJECTION: &str = "resume";
pub const REAP_PROJECTION: &str = "reap";
impl Pass {
    pub const OUT_WIRE_TAG: u64 = 3;
    pub const ESCROW_WIRE_TAG: u64 = 4;

    pub fn receiver_marker(self) -> &'static str {
        match self {
            Self::In => "$receiver_in",
            Self::Inout => "$receiver_inout",
            Self::Sink => "$receiver_sink",
            Self::Out => "$receiver_out",
            Self::Escrow => "$receiver_escrow",
        }
    }
    pub fn from_receiver_marker(marker: &str) -> Option<Self> {
        [Self::In, Self::Inout, Self::Sink, Self::Out, Self::Escrow]
            .into_iter()
            .find(|pass| pass.receiver_marker() == marker)
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Type {
    /// A numeric literal awaiting its contextual integer type.
    IntLiteral(i128),
    Named(String, Vec<Type>),
    Tuple(Vec<Type>),
    Function {
        params: Vec<(Pass, Type)>,
        result: Box<Type>,
        effects: Effects,
        mode: Mode,
    },
    Row(Effects),
    Infer,
    /// A term carried by a Part I annotation until its checker gate is implemented.
    PartITerm(Box<PartITerm>),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PartITerm {
    Expr(Expr),
    Pattern(Pattern),
}

impl Type {
    pub fn named(name: &str) -> Self {
        Self::Named(name.into(), vec![])
    }
    pub fn unit() -> Self {
        Self::Tuple(vec![])
    }
    pub fn part_i_expr(expr: Expr) -> Self {
        Self::PartITerm(Box::new(PartITerm::Expr(expr)))
    }
    pub fn part_i_pattern(pattern: Pattern) -> Self {
        Self::PartITerm(Box::new(PartITerm::Pattern(pattern)))
    }
    pub fn name(&self) -> &str {
        match self {
            Self::Named(n, _) => n,
            _ => "",
        }
    }
}
impl std::fmt::Display for Type {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::IntLiteral(n) => write!(f, "integer literal {n}"),
            Self::Named(n, a) if n == DYN_TYPE && a.len() == 1 => write!(f, "dyn {}", a[0]),
            Self::Named(n, a) => {
                write!(f, "{n}")?;
                if !a.is_empty() {
                    write!(
                        f,
                        "[{}]",
                        a.iter()
                            .map(ToString::to_string)
                            .collect::<Vec<_>>()
                            .join(", ")
                    )?;
                }
                Ok(())
            }
            Self::Tuple(a) => write!(
                f,
                "({})",
                a.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Self::Function { params, result, .. } => write!(
                f,
                "fn({}) -> {result}",
                params
                    .iter()
                    .map(|(_, t)| t.to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Self::Row(e) => write!(f, "eff {:?}", e),
            Self::Infer => write!(f, "_"),
            Self::PartITerm(term) => write!(f, "{term:?}"),
        }
    }
}
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Effects {
    pub instances: Vec<Effect>,
    pub tail: Option<String>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Effect {
    pub label: Option<String>,
    pub name: String,
    pub args: Vec<Type>,
}
impl Effects {
    pub fn names(&self) -> BTreeSet<String> {
        self.instances.iter().map(|e| e.name.clone()).collect()
    }
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Generic {
    pub name: String,
    pub bound: Mode,
    pub row: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_effects: Option<Effects>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_type: Option<Type>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FieldTemperature {
    Hot,
    Cold,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Field {
    pub name: String,
    pub ty: Type,
    /// Explicit field mode floor; omission inherits the instantiated component kind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modality: Option<Mode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temperature: Option<FieldTemperature>,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Variant {
    pub name: String,
    pub fields: Vec<Field>,
    pub named: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Adt {
    pub name: String,
    pub mode: Mode,
    pub generics: Vec<Generic>,
    pub variants: Vec<Variant>,
    pub is_enum: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tile_width: Option<u32>,
    /// Declared `wire struct` (§13.2, §28.2): a padding-free byte layout
    /// that gets the wire layout check whatever its field types are.
    #[serde(default, skip_serializing_if = "is_false")]
    pub wire: bool,
    pub span: Span,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Param {
    pub name: String,
    pub pass: Pass,
    pub projections: Vec<Vec<String>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub projection_passes: Vec<Pass>,
    pub ty: Type,
    pub span: Span,
}
impl Param {
    pub fn projection_pass(&self, index: usize) -> Pass {
        self.projection_passes
            .get(index)
            .copied()
            .unwrap_or(self.pass)
    }
}
fn is_false(v: &bool) -> bool {
    !*v
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Function {
    pub name: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub fip: bool,
    pub generics: Vec<Generic>,
    pub params: Vec<Param>,
    pub result: Type,
    pub effects: Effects,
    pub body: Option<Expr>,
    pub span: Span,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct EffectDecl {
    pub name: String,
    pub linear: bool,
    pub generics: Vec<Generic>,
    pub ops: Vec<Function>,
    pub span: Span,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ConstantDecl {
    pub name: String,
    pub ty: Type,
    pub value: Expr,
    #[serde(default, skip_serializing_if = "is_false")]
    pub public: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub exported: bool,
    pub span: Span,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum Item {
    Adt(Adt),
    Function(Box<Function>),
    Constant(Box<ConstantDecl>),
    Effect(EffectDecl),
    Impl {
        ty: Type,
        generics: Vec<Generic>,
        methods: Vec<Function>,
    },
    /// Frontend-only `trait` declaration (§16.2). Elaborated away before a
    /// checked `World` reaches any backend.
    Trait(TraitDecl),
    /// Frontend-only canonical `impl Trait for Type` or named `model`
    /// declaration (§16.3). Its methods become private generated functions.
    Conformance(Conformance),
}
/// Permissions written on the caller's place in an unexpanded sugar form.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SugarPass {
    In,
    Inout,
    Out,
    Sink,
}

impl SugarPass {
    /// The pass-visibility relation for a use introduced by a sugar rule.
    pub fn permits(self, requested: Self) -> bool {
        self == requested
            || matches!(
                (self, requested),
                (Self::Inout, Self::In) | (Self::Sink, Self::In | Self::Inout)
            )
    }
}

impl std::str::FromStr for SugarPass {
    type Err = ();
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "in" => Ok(Self::In),
            "inout" => Ok(Self::Inout),
            "out" => Ok(Self::Out),
            "sink" => Ok(Self::Sink),
            _ => Err(()),
        }
    }
}

/// The checker compares operations introduced by a rule with its declared
/// effect row. Substituted expressions retain their caller's effect allowance.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SugarEffectRegion {
    /// Operation and capture ranges are offsets into the expanded program.
    pub expanded: Span,
    pub holes: Vec<Span>,
    pub places: Vec<(Span, SugarPass)>,
    pub emits: Effects,
    /// Diagnostic locations in the original call and definition sources.
    pub call: Span,
    pub rule: Span,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Module {
    pub items: Vec<Item>,
    /// Local source identities for package modules. The flat syntax/wire form
    /// carries spans only, so an assembly installs this layout after decoding.
    #[serde(skip)]
    pub source_layout: SourceLayout,
    /// Transparent type definitions, resolved before collecting checked types.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub type_aliases: Vec<TypeAlias>,
    /// Pending constant array lengths in source type annotations.
    #[serde(default, skip_serializing_if = "is_false")]
    pub symbolic_array_lengths: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sugar_origins: Vec<SugarEffectRegion>,
    /// Frontend-only lexical `use model M;` declarations.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub model_uses: Vec<ModelUse>,
    /// Frontend-only trait bounds written on function generics or
    /// `where` clauses outside conformances (generic dictionary dispatch,
    /// which the static elaboration rejects).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub trait_bounds: Vec<TraitBoundSyntax>,
    /// Frontend-only `use` import items (manuscript ch 2.2 `UseDecl`). The
    /// package loader (`vesper::packages`) resolves and removes them; a
    /// checked single-file module must have none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub uses: Vec<UseDecl>,
    /// Names of the `pub` functions, types and effects declared by this
    /// module, in source order. Other modules may import only these.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub public_items: Vec<String>,
}

/// `type Name[T] = T;` at module scope.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TypeAlias {
    pub name: String,
    pub params: Vec<String>,
    pub ty: Type,
    pub span: Span,
}

/// `use @scope/pkg::module::item;`, `use self::module::{a, b as c};`,
/// `use super::module::item;`, `pub use self::module::item;`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct UseDecl {
    /// `Some("@scope/pkg")` for a dependency; `None` for `self` (the
    /// current package's root module).
    pub package: Option<String>,
    /// `use super::..`: the number of leading `super` segments. The path
    /// is then relative to that ancestor of the importing module, not to
    /// the package root; `package` is `None`.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub supers: usize,
    /// Module path below the package root (empty for the root module).
    pub path: Vec<String>,
    /// Imported items: one for `::item`, several for `::{a, b}`.
    pub names: Vec<UseName>,
    /// `pub use`: the imported names are also items of the importing
    /// module that other modules may import (a re-export).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub public: bool,
    pub span: Span,
}
fn is_zero(n: &usize) -> bool {
    *n == 0
}
/// One imported item, optionally renamed with `as`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct UseName {
    pub name: String,
    pub alias: Option<String>,
    pub span: Span,
}
impl UseName {
    /// The name this import binds in the importing module.
    pub fn local(&self) -> &str {
        self.alias.as_deref().unwrap_or(&self.name)
    }
}

// ---------------------------------------------------------------------------
// Frontend trait/model declaration metadata (design §16.2-16.3).
//
// These shapes are produced by the parser and consumed only by the source
// frontend (`vesper::pact_frontend`). They never appear in the core
// `ExprKind`/`Type` schema of an accepted `World`: trait method calls are
// elaborated into ordinary calls of generated functions, and associated
// type projections are normalized to ordinary types, or the module is
// rejected.

/// `trait Name[params] { type A: mod m; fn method(in self, ...) -> T eff [r]; }`
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TraitDecl {
    pub name: String,
    pub public: bool,
    /// Parameters after `Self`: type parameters (with modal bounds) and
    /// effect-row parameters.
    pub generics: Vec<Generic>,
    pub assoc: Vec<AssocTypeDecl>,
    /// Method signatures (bodies are `None`).
    pub methods: Vec<Function>,
    pub span: Span,
}
/// `type Name: mod m;` inside a trait.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AssocTypeDecl {
    pub name: String,
    pub bound: Mode,
    pub span: Span,
}
/// `Trait[args]`, optionally package-qualified (`@scope/name::Trait`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TraitRef {
    pub package: Option<String>,
    pub name: String,
    pub args: Vec<Type>,
    pub span: Span,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum ConformanceKind {
    /// Anonymous canonical `impl` (global model uniqueness).
    Canonical,
    /// Type-branded named `model Name: Trait for Type`.
    Model { name: String, public: bool },
}
/// `type Name = T;` inside an impl or model.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AssocTypeBinding {
    pub name: String,
    pub ty: Type,
    pub span: Span,
}
/// `where T: Trait[args]` on an impl or model (or `[T: Trait]`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct WhereClause {
    pub ty: Type,
    pub trait_ref: TraitRef,
    pub span: Span,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Conformance {
    pub kind: ConformanceKind,
    pub generics: Vec<Generic>,
    pub trait_ref: TraitRef,
    pub self_ty: Type,
    pub where_clauses: Vec<WhereClause>,
    pub assoc: Vec<AssocTypeBinding>,
    pub methods: Vec<Function>,
    pub span: Span,
}
/// `use model M;`. It applies to code after `span` inside `scope` (the
/// enclosing block, or the whole module for an item-level use).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ModelUse {
    pub model: String,
    pub span: Span,
    pub scope: Span,
}
/// A trait bound outside a conformance head, e.g. `fn f[T: Show]`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TraitBoundSyntax {
    pub param: String,
    pub trait_ref: TraitRef,
    pub span: Span,
    /// The item whose generic parameter the bound constrains: a function
    /// name (`f`), an inherent method (`Type::m`, one entry per method of a
    /// bounded `impl[K: Ord] Type[K]` block) or a type (`CacheBTree`).
    /// Methods of traits and conformances and effect operations carry an
    /// `$unsupported::` prefix.
    #[serde(default)]
    pub owner: String,
}

/// Reserved frontend-only encoding of an associated-type projection
/// `<T as Trait[args]>::Assoc` (or the shorthand `T::Assoc`). No source
/// identifier can spell it, and the frontend normalizes every occurrence to
/// an ordinary type or rejects the module; it never reaches a checked World.
pub const PROJECTION_TYPE: &str = "$projection";
pub const PROJECTION_ARITY: usize = 3;
pub const PROJECTION_SUBJECT: usize = 0;
pub const PROJECTION_TRAIT: usize = 1;
pub const PROJECTION_MEMBER: usize = 2;
/// The second-class trait object type `dyn Trait[args]` (manuscript §7.1):
/// `Named(DYN_TYPE, [Named(Trait, args)])`. `dyn` is not a type name, so the
/// encoding cannot collide with a user type. The frontend
/// (`vesper::dyn_trait`) admits it only as an `in`, `inout` or `sink`
/// parameter type.
pub const DYN_TYPE: &str = "dyn";

/// The pre- and post-types of a strong-update parameter.
pub const STRONG_UPDATE_TYPE: &str = "$strong_update";
/// Internal allocation expression for a typed, uninitialized local.
pub const OUT_STORAGE: &str = "$out_storage";
pub const SUBSET_REFINEMENT_TYPE: &str = "$subset_refinement";
pub const PATTERN_REFINEMENT_TYPE: &str = "$pattern_refinement";
pub const ENSURES_TYPE: &str = "$ensures";
pub const WHERE_PREDICATE: &str = "$where_predicate";
pub const PARAM_INDEX_SELECTOR: &str = "$param_index_selector";
pub const PARAM_INDEX_RANGE: &str = "$param_index_range";

/// A guarded type with a clock name followed by its delayed type.
pub const LATER_TYPE: &str = "$later";
pub const CLOCK_BOUND_TYPE: &str = "$clock";
pub const QUOTIENT_TYPE: &str = "$quotient";
pub const EXACT_EFFECT_GRADE: &str = "$effect_grade_exact";
pub const BOUNDED_EFFECT_GRADE: &str = "$effect_grade_bounded";
pub const EQUALITY_EFFECT_GRADE: &str = "$effect_grade_equality";

/// Reserved effect-instance marker carrying an additional lexical effect-row
/// variable in its `label` inside a multi-row union (`eff [r1 | r2]`, §7.2).
pub const ROW_VAR_EFFECT: &str = "$row";
/// Reserved type-argument marker carrying an associated-type equality
/// constraint (`Source[r1, Item = T]`, §7.2) as `Named(ASSOC_EQ_TYPE, [Named(Assoc, []), Ty])`.
pub const ASSOC_EQ_TYPE: &str = "$assoc_eq";
/// Built-in zero-sized `copy` phantom model brand constructor `Canonical[Trait, SelfTy]` (§7.3).
pub const CANONICAL_TYPE: &str = "Canonical";

pub fn is_effect_grade(name: &str) -> bool {
    matches!(
        name,
        EXACT_EFFECT_GRADE | BOUNDED_EFFECT_GRADE | EQUALITY_EFFECT_GRADE
    )
}

/// AST unary operator for an expression in an erased context.
pub const GHOST_EXPR_OPERATOR: &str = "$ghost";
/// AST unary operator marking the initializer of a ghost declaration.
pub const GHOST_LET_OPERATOR: &str = "$ghost_let";
/// AST unary operator marking an erased call argument.
pub const GHOST_ARG_OPERATOR: &str = "$ghost_arg";
/// A parameter or result type marked as erased.
pub const GHOST_TYPE: &str = "$ghost_type";
pub const GHOST_DECL: &str = "$ghost_decl";
pub const GHOST_MEASURE_TYPE: &str = "$ghost_measure";
pub const GHOST_INDEX_BOUND: &str = "$ghost_index_bound";
pub const GHOST_INDEX_EXPR: &str = "$ghost_index_expr";
/// A base type followed by the bit set of its explicit mode qualifiers.
pub const MODE_SPEC_TYPE: &str = "$mode_spec";

pub const MODE_COPY: i128 = 1 << 0;
pub const MODE_AFFINE: i128 = 1 << 1;
pub const MODE_LINEAR: i128 = 1 << 2;
pub const MODE_PORTABLE: i128 = 1 << 3;
pub const MODE_PINNED: i128 = 1 << 4;
pub const MODE_UNCONTENDED: i128 = 1 << 5;
pub const MODE_CONTENDED: i128 = 1 << 6;
pub const MODE_UNORDERED: i128 = 1 << 7;
pub const MODE_LIFO: i128 = 1 << 8;

/// A shared OS-byte parameter that accepts a text view by coercion.
pub const OS_STR_VIEW_TYPE: &str = "OsStrView";
/// The builtin owned, growable sequence type `ChunkSeq[T]`.
pub const CHUNK_SEQ_TYPE: &str = "ChunkSeq";
/// Placeholder trait of a shorthand projection whose trait is inferred.
pub const PROJECTION_ANY_TRAIT: &str = "$any";

/// A projection decoded from its reserved [`PROJECTION_TYPE`] encoding.
#[derive(Debug, Clone, PartialEq)]
pub struct ProjectionSyntax<'a> {
    pub self_ty: &'a Type,
    /// `None` for shorthand `T::Assoc`.
    pub trait_name: Option<&'a str>,
    pub trait_args: &'a [Type],
    pub assoc: &'a str,
}
pub fn projection_type(
    self_ty: Type,
    trait_ref: Option<(String, Vec<Type>)>,
    assoc: impl Into<String>,
) -> Type {
    let (name, args) = trait_ref.unwrap_or_else(|| (PROJECTION_ANY_TRAIT.into(), vec![]));
    Type::Named(
        PROJECTION_TYPE.into(),
        vec![
            self_ty,
            Type::Named(name, args),
            Type::Named(assoc.into(), vec![]),
        ],
    )
}
pub fn as_projection(t: &Type) -> Option<ProjectionSyntax<'_>> {
    let Type::Named(name, args) = t else {
        return None;
    };
    if name != PROJECTION_TYPE || args.len() != PROJECTION_ARITY {
        return None;
    }
    let Type::Named(trait_name, trait_args) = &args[PROJECTION_TRAIT] else {
        return None;
    };
    let Type::Named(assoc, member_args) = &args[PROJECTION_MEMBER] else {
        return None;
    };
    member_args.is_empty().then_some(ProjectionSyntax {
        self_ty: &args[PROJECTION_SUBJECT],
        trait_name: (trait_name != PROJECTION_ANY_TRAIT).then_some(trait_name.as_str()),
        trait_args,
        assoc,
    })
}

/// Elaboration metadata a checked World carries about source trait
/// declarations. Generated implementation functions are private: interface
/// export omits them and reports the trait/model contracts as unsupported.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Elaboration {
    /// Package identity the declarations were lowered under.
    pub package: Option<String>,
    /// Pact declaration revision the elaborated calls were resolved under.
    pub revision: Option<String>,
    /// Declared trait names.
    pub traits: Vec<String>,
    /// Declared conformances, by their package-qualified declaration path.
    pub conformances: Vec<ConformanceInfo>,
    /// Generated function name to its origin.
    pub generated: std::collections::BTreeMap<String, GeneratedFunction>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConformanceInfo {
    pub path: String,
    pub trait_name: String,
    pub self_ty: String,
    pub model: Option<String>,
    pub public: bool,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GeneratedFunction {
    /// Package-qualified declaration path of the impl or model.
    pub conformance: String,
    pub trait_name: String,
    pub method: String,
    /// Always false: generated bodies are never public source exports.
    pub public: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Expr {
    pub kind: ExprKind,
    pub span: Span,
}
impl Expr {
    /// The condition and body of a guarded match arm. The zero-width unit
    /// branch is the parser's marker for continuing to the next arm.
    pub fn match_guard(&self) -> Option<(&Expr, &Expr)> {
        let ExprKind::If {
            condition,
            then,
            otherwise: Some(fallback),
        } = &self.kind
        else {
            return None;
        };
        (fallback.span.is_empty()
            && matches!(&fallback.kind, ExprKind::Tuple(fields) if fields.is_empty()))
        .then_some((condition, then))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Literal {
    Int(i128),
    Float(#[serde(with = "float_literal_serde")] f64),
    Bool(bool),
    String(String),
    /// An integer literal above `i128::MAX` (at most `u128::MAX`): only
    /// `u128` holds it. Every other integer literal is an [`Literal::Int`]
    /// (`Literal::int` picks the variant).
    WideInt(u128),
    /// A read-only slice of exact bytes held in static storage.
    ByteString(Vec<u8>),
}

impl PartialEq for Literal {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Int(left), Self::Int(right)) => left == right,
            (Self::Float(left), Self::Float(right)) => {
                left == right || left.to_bits() == right.to_bits()
            }
            (Self::Bool(left), Self::Bool(right)) => left == right,
            (Self::String(left), Self::String(right)) => left == right,
            (Self::WideInt(left), Self::WideInt(right)) => left == right,
            (Self::ByteString(left), Self::ByteString(right)) => left == right,
            _ => false,
        }
    }
}

impl Eq for Literal {}

/// Serializes the payload of `Literal::Float` without the variant wrapper.
/// JSON sidecars use this to supply the payload to other IR emitters.
#[derive(Serialize)]
#[serde(transparent)]
pub struct FloatLiteralPayload(#[serde(serialize_with = "float_literal_serde::serialize")] pub f64);

mod float_literal_serde {
    use serde::{Deserialize, Deserializer, Serializer, de::Error};

    const HEX_PREFIX: &str = "0x";
    const HEX_RADIX: u32 = 16;
    const HEX_DIGITS: usize = (u64::BITS / HEX_RADIX.ilog2()) as usize;

    pub(super) fn serialize<S: Serializer>(value: &f64, serializer: S) -> Result<S::Ok, S::Error> {
        if serializer.is_human_readable() && !value.is_finite() {
            serializer.serialize_str(&format!("{HEX_PREFIX}{:0HEX_DIGITS$x}", value.to_bits()))
        } else {
            serializer.serialize_f64(*value)
        }
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<f64, D::Error> {
        if !deserializer.is_human_readable() {
            return f64::deserialize(deserializer);
        }
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Float {
            Number(f64),
            Bits(String),
        }
        match Float::deserialize(deserializer)? {
            Float::Number(number) => Ok(number),
            Float::Bits(encoded) => {
                let bits = encoded
                    .strip_prefix(HEX_PREFIX)
                    .filter(|hex| hex.len() == HEX_DIGITS)
                    .and_then(|hex| u64::from_str_radix(hex, HEX_RADIX).ok())
                    .ok_or_else(|| D::Error::custom("invalid floating-point bit pattern"))?;
                Ok(f64::from_bits(bits))
            }
        }
    }
}
impl Literal {
    /// The literal for magnitude `n`: an [`Literal::Int`] up to `i128::MAX`,
    /// a [`Literal::WideInt`] above.
    pub fn int(n: u128) -> Literal {
        match i128::try_from(n) {
            Ok(n) => Literal::Int(n),
            Err(_) => Literal::WideInt(n),
        }
    }
}

/// Encode exact bytes for formats that intern UTF-8 symbols. Each byte is
/// the scalar of the same value, so the representation is reversible.
pub fn byte_string_symbol(bytes: &[u8]) -> String {
    bytes.iter().copied().map(char::from).collect()
}

pub fn bytes_from_symbol(symbol: &str) -> Option<Vec<u8>> {
    symbol
        .chars()
        .map(|byte| u8::try_from(u32::from(byte)).ok())
        .collect()
}

/// The argument flags and projection rows in the AST word crossing.
pub const ARG_EXPLICIT_BIT: u64 = 1;
pub const ARG_PROJECTION_SHIFT: u32 = 1;
pub const PROJECTION_BRANCH_WORDS: usize = 2;
pub const PROJECTION_BRANCH_MODE: usize = 0;
pub const PROJECTION_BRANCH_PATH: usize = 1;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Arg {
    pub pass: Pass,
    pub explicit: bool,
    pub expr: Expr,
    /// An explicit call-site borrow footprint, relative to `expr`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub projections: Vec<(Vec<String>, Pass)>,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum Statement {
    Let {
        pat: Pattern,
        ty: Type,
        value: Expr,
        /// `let mut`: the binding is declared assignable (manuscript ch. 2.2
        /// `LetStmt`). Omitted from serialized trees when false.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        mutable: bool,
    },
    Expr(Expr),
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Clause {
    pub name: String,
    pub pats: Vec<Pattern>,
    pub body: Expr,
}
impl Clause {
    pub fn identity_handler_return(binder: String, body_end: usize, stateful: bool) -> Self {
        // Give the synthetic binding and its use the closing brace's span.
        let at = body_end.saturating_sub(1)..body_end;
        let value = Pattern {
            integer_kind: None,
            float_kind: None,
            kind: PatternKind::Bind(binder.clone()),
            span: at.clone(),
        };
        let pat = if stateful {
            let state = Pattern {
                integer_kind: None,
                float_kind: None,
                kind: PatternKind::Wild,
                span: at.clone(),
            };
            Pattern {
                integer_kind: None,
                float_kind: None,
                kind: PatternKind::Tuple(vec![value, state]),
                span: at.clone(),
            }
        } else {
            value
        };
        Clause {
            name: RETURN_CLAUSE.into(),
            pats: vec![pat],
            body: Expr {
                kind: ExprKind::Name(binder),
                span: at,
            },
        }
    }
}
/// Name of a handler's return clause.
pub const RETURN_CLAUSE: &str = "return";
/// Marks an inner handler head until operation clauses are assigned to it.
pub const HANDLER_HEAD: &str = "$handler_head";
/// Prefix of an operation name selected by a qualified clause.
pub const HANDLER_SELECTION: &str = "$handler_selection";

/// Unspellable method name used to elaborate checked sequence indexing.
pub const CHECKED_INDEX: &str = "$checked_index";
/// Unspellable constructor encoding alternatives in a source match pattern.
pub const OR_PATTERN: &str = "$or_pattern";
/// Unspellable marker for the trailing rest of a named-field pattern.
pub const PATTERN_REST: &str = "$pattern_rest";
/// Unspellable final field of a functional struct update.
pub const STRUCT_BASE: &str = "$struct_base";

/// Mutable element loan used for the in-bounds branch of a checked write.
pub const CHECKED_INDEX_MUT: &str = "$checked_index_mut";

/// Private consuming method used when an owned linear generator is exhausted.
pub const GENERATOR_EXHAUST_METHOD: &str = "$generator_exhaust";
pub const GENERATOR_DRAIN_METHOD: &str = "drain";
pub const GENERATOR_STATE_FIELD: &str = "$generator_state";
pub const GENERATOR_STREAM_TRAIT_PREFIX: &str = "$generator_trait_";
pub const GENERATOR_STREAM_PACKAGE: &str = "$generator_stream";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum ExprKind {
    Literal(Literal),
    Name(String),
    Tuple(Vec<Expr>),
    Struct {
        name: String,
        fields: Vec<(String, Expr)>,
    },
    Block {
        statements: Vec<Statement>,
        tail: Option<Box<Expr>>,
    },
    Call {
        callee: Box<Expr>,
        types: Vec<Type>,
        args: Vec<Arg>,
    },
    Field(Box<Expr>, String),
    Index(Box<Expr>, Box<Expr>),
    Try(Box<Expr>),
    Unary(String, Box<Expr>),
    Binary(InfixOperator, Box<Expr>, Box<Expr>),
    Assign(InfixOperator, Box<Expr>, Box<Expr>),
    If {
        condition: Box<Expr>,
        then: Box<Expr>,
        otherwise: Option<Box<Expr>>,
    },
    Match {
        value: Box<Expr>,
        arms: Vec<(Pattern, Expr)>,
    },
    Closure {
        params: Vec<Param>,
        mode: Option<Mode>,
        result: Type,
        effects: Effects,
        infer_effects: bool,
        body: Box<Expr>,
    },
    Handle {
        effect: Effect,
        state: Option<(Pattern, Box<Expr>)>,
        body: Box<Expr>,
        ret: Box<Clause>,
        ops: Vec<Clause>,
    },
    /// `loop { body }`: repeats until a `break` (manuscript `LoopExpr`).
    Loop(Box<Expr>),
    /// `for pat in iter { body }` (manuscript `ForExpr`). The iterable is
    /// an integer [`ExprKind::Range`] for now.
    For {
        pat: Pattern,
        iter: Box<Expr>,
        body: Box<Expr>,
    },
    /// `start..end` (half-open) or `start..=end` (closed) integer interval.
    Range {
        start: Box<Expr>,
        end: Box<Expr>,
        inclusive: bool,
    },
    /// `break` or `break value`: leaves the innermost `loop` or `for`.
    Break(Option<Box<Expr>>),
    /// `return` or `return value`: leaves the enclosing function or closure.
    Return(Option<Box<Expr>>),
    /// `continue`: starts the next iteration of the innermost `loop` or
    /// `for` (manuscript `ContinueExpr`).
    Continue,
}
impl ExprKind {
    /// The direct subexpressions of a loop-family node (`Loop`, `For`,
    /// `Range`, `Break`, `Return`) in evaluation order, or `None` for every
    /// other kind. A `For` pattern binds in its body only.
    pub fn control_children(&self) -> Option<Vec<&Expr>> {
        Some(match self {
            ExprKind::Loop(body) => vec![&**body],
            ExprKind::For { iter, body, .. } => vec![&**iter, &**body],
            ExprKind::Range { start, end, .. } => vec![&**start, &**end],
            ExprKind::Break(value) | ExprKind::Return(value) => {
                value.iter().map(|e| &**e).collect()
            }
            ExprKind::Continue => vec![],
            _ => return None,
        })
    }
    /// Mutable form of [`ExprKind::control_children`].
    pub fn control_children_mut(&mut self) -> Option<Vec<&mut Expr>> {
        Some(match self {
            ExprKind::Loop(body) => vec![&mut **body],
            ExprKind::For { iter, body, .. } => vec![&mut **iter, &mut **body],
            ExprKind::Range { start, end, .. } => vec![&mut **start, &mut **end],
            ExprKind::Break(value) | ExprKind::Return(value) => {
                value.iter_mut().map(|e| &mut **e).collect()
            }
            ExprKind::Continue => vec![],
            _ => return None,
        })
    }
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Pattern {
    pub kind: PatternKind,
    pub span: Span,
    /// Declared integer kind of a constant lowered to a literal pattern.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub integer_kind: Option<crate::numeric::IntegerKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub float_kind: Option<crate::numeric::FloatKind>,
}
impl Pattern {
    pub fn alternatives(&self) -> Option<&[(String, Pattern)]> {
        match &self.kind {
            PatternKind::Constructor { name, fields, .. } if name == OR_PATTERN => Some(fields),
            _ => None,
        }
    }

    pub fn has_alternatives(&self) -> bool {
        match &self.kind {
            PatternKind::Tuple(children) => children.iter().any(Self::has_alternatives),
            PatternKind::Constructor { name, fields, .. } => {
                name == OR_PATTERN || fields.iter().any(|(_, child)| child.has_alternatives())
            }
            _ => false,
        }
    }

    /// The exact integer value of a literal pattern.
    pub fn integer_value(&self) -> Option<crate::numeric::wide::Exact> {
        use crate::numeric::{IntegerKind, wide::Exact};
        match &self.kind {
            PatternKind::Literal(Literal::Int(n)) => Some(Exact::from_i128(*n)),
            PatternKind::Literal(Literal::WideInt(n)) => Some(Exact::of(IntegerKind::U128, *n)),
            _ => None,
        }
    }

    pub fn literal_kind_name(&self) -> Option<&'static str> {
        self.integer_kind
            .map(crate::numeric::IntegerKind::name)
            .or_else(|| self.float_kind.map(crate::numeric::FloatKind::name))
    }
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum PatternKind {
    Wild,
    Bind(String),
    Literal(Literal),
    Tuple(Vec<Pattern>),
    Constructor {
        name: String,
        fields: Vec<(String, Pattern)>,
        named: bool,
    },
    Range {
        first: Box<Pattern>,
        last: Box<Pattern>,
        #[serde(default = "default_range_pattern_inclusive")]
        inclusive: bool,
    },
}

fn default_range_pattern_inclusive() -> bool {
    true
}

pub fn pattern_names(p: &Pattern) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    collect_pattern_names(p, &mut names);
    names
}

fn collect_pattern_names(p: &Pattern, out: &mut BTreeSet<String>) {
    match &p.kind {
        PatternKind::Bind(n) => {
            out.insert(n.clone());
        }
        PatternKind::Tuple(ps) => {
            for p in ps {
                collect_pattern_names(p, out);
            }
        }
        PatternKind::Constructor { fields, .. } => {
            for (_, p) in fields {
                collect_pattern_names(p, out);
            }
        }
        _ => {}
    }
}

/// Values referenced by an expression and bound outside it.
pub fn free_names(e: &Expr) -> BTreeSet<String> {
    fn walk(e: &Expr, out: &mut BTreeSet<String>) {
        match &e.kind {
            ExprKind::Name(n) => {
                out.insert(n.clone());
            }
            ExprKind::Tuple(es) => {
                for e in es {
                    walk(e, out)
                }
            }
            ExprKind::Struct { fields, .. } => {
                for (_, e) in fields {
                    walk(e, out)
                }
            }
            ExprKind::Block { statements, tail } => {
                let mut local = BTreeSet::new();
                for s in statements {
                    match s {
                        Statement::Let { pat: p, value, .. } => {
                            let mut used = BTreeSet::new();
                            walk(value, &mut used);
                            out.extend(used.difference(&local).cloned());
                            collect_pattern_names(p, &mut local);
                        }
                        Statement::Expr(e) => {
                            let mut used = BTreeSet::new();
                            walk(e, &mut used);
                            out.extend(used.difference(&local).cloned());
                        }
                    }
                }
                if let Some(e) = tail {
                    let mut used = BTreeSet::new();
                    walk(e, &mut used);
                    out.extend(used.difference(&local).cloned());
                }
            }
            ExprKind::Call { callee, args, .. } => {
                walk(callee, out);
                for a in args {
                    walk(&a.expr, out)
                }
            }
            ExprKind::Field(e, _) | ExprKind::Try(e) | ExprKind::Unary(_, e) => walk(e, out),
            ExprKind::Index(a, b) | ExprKind::Binary(_, a, b) | ExprKind::Assign(_, a, b) => {
                walk(a, out);
                walk(b, out)
            }
            ExprKind::If {
                condition,
                then,
                otherwise,
            } => {
                walk(condition, out);
                walk(then, out);
                if let Some(e) = otherwise {
                    walk(e, out)
                }
            }
            ExprKind::Match { value, arms } => {
                walk(value, out);
                for (p, e) in arms {
                    let mut used = BTreeSet::new();
                    walk(e, &mut used);
                    let mut bound = BTreeSet::new();
                    collect_pattern_names(p, &mut bound);
                    out.extend(used.difference(&bound).cloned());
                }
            }
            ExprKind::Closure { params, body, .. } => {
                let mut used = BTreeSet::new();
                walk(body, &mut used);
                for p in params {
                    used.remove(&p.name);
                }
                out.extend(used);
            }
            ExprKind::Handle {
                state,
                body,
                ret,
                ops,
                ..
            } => {
                if let Some((_, s)) = state {
                    walk(s, out);
                }
                walk(body, out);
                for c in std::iter::once(ret.as_ref()).chain(ops) {
                    let mut used = BTreeSet::new();
                    walk(&c.body, &mut used);
                    let mut bound = BTreeSet::new();
                    for p in &c.pats {
                        collect_pattern_names(p, &mut bound);
                    }
                    out.extend(used.difference(&bound).cloned());
                }
            }
            ExprKind::For { pat: p, iter, body } => {
                walk(iter, out);
                let mut used = BTreeSet::new();
                walk(body, &mut used);
                let mut bound = BTreeSet::new();
                collect_pattern_names(p, &mut bound);
                out.extend(used.difference(&bound).cloned());
            }
            k @ (ExprKind::Loop(_)
            | ExprKind::Range { .. }
            | ExprKind::Break(_)
            | ExprKind::Continue
            | ExprKind::Return(_)) => {
                for c in k.control_children().into_iter().flatten() {
                    walk(c, out)
                }
            }
            _ => {}
        }
    }
    let mut out = BTreeSet::new();
    walk(e, &mut out);
    out
}

pub fn substitute(ty: &Type, vars: &std::collections::BTreeMap<String, Type>) -> Type {
    match ty {
        Type::Named(n, a) if a.is_empty() && vars.contains_key(n) => vars[n].clone(),
        Type::Named(n, a) => {
            Type::Named(n.clone(), a.iter().map(|t| substitute(t, vars)).collect())
        }
        Type::Tuple(a) => Type::Tuple(a.iter().map(|t| substitute(t, vars)).collect()),
        Type::Function {
            params,
            result,
            effects,
            mode,
        } => Type::Function {
            params: params
                .iter()
                .map(|(p, t)| (*p, substitute(t, vars)))
                .collect(),
            result: Box::new(substitute(result, vars)),
            effects: substitute_effects(effects, vars),
            mode: *mode,
        },
        Type::Row(effects) => Type::Row(substitute_effects(effects, vars)),
        _ => ty.clone(),
    }
}

pub fn substitute_effects(e: &Effects, vars: &std::collections::BTreeMap<String, Type>) -> Effects {
    let mut out = Effects {
        instances: e
            .instances
            .iter()
            .map(|e| Effect {
                label: e.label.clone(),
                name: e.name.clone(),
                args: e.args.iter().map(|t| substitute(t, vars)).collect(),
            })
            .collect(),
        tail: e.tail.clone(),
    };
    if let Some(tail) = &e.tail
        && let Some(Type::Row(row)) = vars.get(tail)
    {
        out.instances.extend(row.instances.clone());
        out.tail = row.tail.clone();
    }
    let mut seen = std::collections::BTreeSet::new();
    out.instances.retain(|e| {
        seen.insert((
            e.label.clone(),
            e.name.clone(),
            e.args.iter().map(ToString::to_string).collect::<Vec<_>>(),
        ))
    });
    out
}

#[cfg(test)]
mod tests {
    use super::ExprKind;
    use serde_json::json;

    #[test]
    fn infix_operator_spellings_round_trip_as_strings() {
        let operand = json!({"kind": {"Name": "x"}, "span": {"start": 0, "end": 1}});
        for (variant, spelling) in [
            ("Assign", "+="),
            ("Binary", ".+-------------------------------"),
        ] {
            let wire = json!({(variant): [spelling, operand, operand]});
            let kind: ExprKind = serde_json::from_value(wire.clone()).unwrap();
            assert_eq!(serde_json::to_value(kind).unwrap(), wire);
        }
    }
}
