//! Recovering recursive descent parser, with Pratt precedence and a lossless CST.
use crate::{
    ast::*,
    lexer::{self, Token, TokenKind as K},
};
use rowan::{Checkpoint, GreenNode, GreenNodeBuilder, Language, SyntaxKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum VesperLanguage {}
impl Language for VesperLanguage {
    type Kind = SyntaxKind;
    fn kind_from_raw(raw: SyntaxKind) -> SyntaxKind {
        raw
    }
    fn kind_to_raw(kind: SyntaxKind) -> SyntaxKind {
        kind
    }
}
pub type SyntaxNode = rowan::SyntaxNode<VesperLanguage>;
pub const MODULE: SyntaxKind = SyntaxKind(200);
pub const ITEM: SyntaxKind = SyntaxKind(201);
pub const EXPR: SyntaxKind = SyntaxKind(202);
pub const PATTERN: SyntaxKind = SyntaxKind(203);
pub const TYPE: SyntaxKind = SyntaxKind(204);
/// Editor-only CST kinds. Legacy batch parsing never inserts these wrappers.
pub const BLOCK: SyntaxKind = SyntaxKind(205);
pub const ERROR_NODE: SyntaxKind = SyntaxKind(206);
pub const INCOMPLETE: SyntaxKind = SyntaxKind(207);
pub const STRONG_UPDATE: SyntaxKind = SyntaxKind(232);
pub const CLOCK_INDEXED_TYPE: SyntaxKind = SyntaxKind(233);
pub const GHOST_EXPRESSION: SyntaxKind = SyntaxKind(234);
pub const GHOST_LET_MODIFIER: SyntaxKind = SyntaxKind(235);
pub const GHOST_TYPE_MODIFIER: SyntaxKind = SyntaxKind(236);
pub const GHOST_ARG_MODIFIER: SyntaxKind = SyntaxKind(237);
pub const TYPE_MODE_SPEC: SyntaxKind = SyntaxKind(238);
pub const CLOCK_BINDER: SyntaxKind = SyntaxKind(239);
pub const EFFECT_GRADE: SyntaxKind = SyntaxKind(240);
pub const SUBSET_REFINEMENT: SyntaxKind = SyntaxKind(241);
pub const PATTERN_REFINEMENT: SyntaxKind = SyntaxKind(242);
pub const ENSURES_CLAUSE: SyntaxKind = SyntaxKind(243);
pub const WHERE_PREDICATE_NODE: SyntaxKind = SyntaxKind(244);
pub const QUOTIENT_DECL: SyntaxKind = SyntaxKind(245);
pub const GHOST_DECL_MODIFIER: SyntaxKind = SyntaxKind(246);
pub const DECL_MODE_SPEC: SyntaxKind = SyntaxKind(247);
pub const GENERIC_MODE_AXIS: SyntaxKind = SyntaxKind(248);
pub const PARAM_INDEX: SyntaxKind = SyntaxKind(249);
pub const GHOST_MEASURE: SyntaxKind = SyntaxKind(250);
pub const GHOST_INDEX_BINDER: SyntaxKind = SyntaxKind(251);
pub const GHOST_INDEX_ARGUMENT: SyntaxKind = SyntaxKind(252);
pub const QUOTIENT_METHOD_ATTRIBUTE: SyntaxKind = SyntaxKind(253);
const PROOF_ATTRIBUTE: &str = "proof";
/// The attribute of a trusted axiom (manuscript §4.5).
const TRUSTED_ATTRIBUTE: &str = "trusted";
const LATER_TYPE_SPELLING: &str = "Later";
const MODE_USAGE_MASK: i128 = MODE_COPY | MODE_AFFINE | MODE_LINEAR;
mod effect_aliases;
mod generators;
mod macro_driver;
mod surface_macro;
pub use surface_macro::{SURFACE_MACRO_ARG, SURFACE_MACRO_CALL, SURFACE_MACRO_DECL};
mod constant_values;
pub use constant_values::{ConstantDefinition, constant_values, local_constant_values};
mod recovery_driver;
mod scope;
mod sugar_decl;
mod sugar_ops;
mod sugar_phrase;
mod usage_modes;
pub use usage_modes::migrate_usage_modes;

/// Import-free surface nodes. Executable parsing does not produce these kinds.
pub const SUGAR_ITEM: SyntaxKind = SyntaxKind(208);
pub const SUGAR_STMT: SyntaxKind = SyntaxKind(209);
pub const SUGAR_EXPR: SyntaxKind = SyntaxKind(210);
pub const SUGAR_GROUP: SyntaxKind = SyntaxKind(211);
pub const SUGAR_DECL: SyntaxKind = SyntaxKind(212);
pub const SUGAR_RULE: SyntaxKind = SyntaxKind(213);
pub const SUGAR_PATTERN: SyntaxKind = SyntaxKind(214);
pub const SUGAR_TEMPLATE: SyntaxKind = SyntaxKind(215);
pub const SUGAR_CONTINUATION: SyntaxKind = SyntaxKind(216);
pub const SUGAR_HOLE: SyntaxKind = SyntaxKind(217);
/// A pattern-position sugar use, distinct from a declaration's rule pattern.
pub const SUGAR_PAT: SyntaxKind = SyntaxKind(218);

/// Script metadata retained in the surface CST for tools. The standalone
/// script loader derives and checks the entry before executable parsing.
pub const SCRIPT_CLI_ATTRIBUTE: SyntaxKind = SyntaxKind(227);
pub const SCRIPT_CLI_RANGE: SyntaxKind = SyntaxKind(228);
/// Contextual `gen`, `yield` or `from` in a parsed generator form.
pub const GENERATOR_KEYWORD: SyntaxKind = SyntaxKind(229);
pub const SCRIPT_CLI_NAME: &str = "cli";
pub const SCRIPT_CLI_ANNOTATION: &str = "@cli";
pub const SCRIPT_CLI_RANGE_WORD: &str = "is";

pub fn is_sugar_node(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SUGAR_ITEM
            | SUGAR_STMT
            | SUGAR_EXPR
            | SUGAR_GROUP
            | SUGAR_DECL
            | SUGAR_RULE
            | SUGAR_PATTERN
            | SUGAR_TEMPLATE
            | SUGAR_CONTINUATION
            | SUGAR_HOLE
            | SUGAR_PAT
            | SUGAR_OPERATOR
            | PIPE_EXPR
            | DOTTED_EXPR
            | TAGGED_LITERAL
    )
}

/// Lossless tooling parse; a surface phrase has no executable meaning here.
#[derive(Debug, Clone)]
pub struct SurfaceParse {
    pub green: GreenNode,
    pub diagnostics: Vec<Diagnostic>,
}
impl SurfaceParse {
    pub fn syntax(&self) -> SyntaxNode {
        SyntaxNode::new_root(self.green.clone())
    }
}

/// Parse core syntax and Stage 1 sugar without resolving imports or expanding rules.
pub fn parse_surface_with_limits(
    source: &str,
    limits: ParseLimits,
) -> Result<SurfaceParse, lexer::LexLimit> {
    parse_surface_with_test_mode(source, limits, true)
}

/// Return surface syntax under the compiler's test-block visibility mode.
/// Disabled test blocks retain their byte ranges as opaque item contents.
pub fn parse_surface_with_test_mode(
    source: &str,
    limits: ParseLimits,
    include_tests: bool,
) -> Result<SurfaceParse, lexer::LexLimit> {
    let parsed = parse_expansion_scopes(source, limits, include_tests)?;
    Ok(SurfaceParse {
        green: parsed.green,
        diagnostics: parsed.diagnostics,
    })
}

fn surface_macro_limits(limits: ParseLimits) -> crate::macro_source::Limits {
    let defaults = crate::macro_source::Limits::default();
    crate::macro_source::Limits {
        max_source_bytes: limits
            .max_source_bytes
            .min(crate::macro_source::Limits::HARD.max_source_bytes),
        max_tokens: limits
            .max_tokens
            .min(crate::macro_source::Limits::HARD.max_tokens),
        max_depth: limits.max_depth.min(defaults.max_depth),
        ..defaults
    }
}

/// Internal syntax scopes for hygiene, including macro argument expressions.
/// Only a subsequent strict parse provides an executable module.
pub(crate) fn parse_expansion_scopes(
    source: &str,
    limits: ParseLimits,
    include_tests: bool,
) -> Result<Parse, lexer::LexLimit> {
    parse_module_with_limits(
        source,
        limits,
        include_tests,
        Some(surface_macro_limits(limits)),
    )
}

/// The CST and diagnostics of [`parse_expansion_scopes`] without its
/// expression macro validation (`macro_source::validate_surface`): what
/// the self-hosted surface profile (`@vesper/front`'s
/// `parse_surface_tables`) reproduces. Used to compare the frontends and
/// inspect standalone script declarations before full module expansion.
#[doc(hidden)]
pub fn parse_surface_cst(
    source: &str,
    limits: ParseLimits,
    include_tests: bool,
) -> Result<Parse, lexer::LexLimit> {
    parse_module_profile(
        source,
        limits,
        include_tests,
        true,
        None,
        false,
        SyntaxMode::Lossless,
    )
}

/// Parse a surface module with a separate resource budget for validating
/// fixed-profile expression macros. Pure sugar and core modules do not consume it.
pub fn parse_surface_with_macro_limits(
    source: &str,
    limits: ParseLimits,
    macros: crate::macro_source::Limits,
) -> Result<SurfaceParse, lexer::LexLimit> {
    let parsed = parse_module_with_limits(source, limits, true, Some(macros))?;
    Ok(SurfaceParse {
        green: parsed.green,
        diagnostics: parsed.diagnostics,
    })
}
pub(crate) use macro_driver::{parse_source_header, parse_source_item};
#[allow(
    unused_imports,
    reason = "consumed by separately integrated incremental module"
)]
pub(crate) use recovery_driver::{BodyContext, capture_body_context, parse_body_fragment};
pub use recovery_driver::{parse_complete_items, parse_recovery};
pub use sugar_ops::{DOTTED_EXPR, PIPE_EXPR, SUGAR_OPERATOR, TAGGED_LITERAL, sugar_operator};

#[derive(Clone)]
struct HeaderNote {
    start: usize,
    body_start: usize,
    clean: bool,
    nongeneric: bool,
    row_names: std::collections::BTreeSet<String>,
    bound_values: std::collections::BTreeSet<String>,
}
struct TraceSite {
    span: Span,
    kind: crate::recovery::SiteKind,
    receiver: Option<crate::recovery::Receiver>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Parse {
    pub module: Module,
    pub constants: Vec<ConstantDecl>,
    pub green: GreenNode,
    pub diagnostics: Vec<Diagnostic>,
}

/// A source constant's name and visibility. The item index refers to its
/// type and initializer in the current module's checked representation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConstantDecl {
    pub name: String,
    pub public: bool,
    pub item: usize,
}

impl ConstantDecl {
    pub fn declaration<'a>(&self, module: &'a Module) -> Option<&'a crate::ast::ConstantDecl> {
        let Item::Constant(constant) = module.items.get(self.item)? else {
            return None;
        };
        Some(constant)
    }

    pub fn adapter<'a>(&self, module: &'a Module) -> Option<&'a Function> {
        let Item::Function(function) = module.items.get(self.item)? else {
            return None;
        };
        Some(function)
    }

    /// Rebuild declaration metadata from direct `Item::Constant` items, with
    /// fallback for the older `CONST_PREFIX` function adapter wire format.
    pub fn from_adapters(module: &Module) -> Vec<Self> {
        let mut public_names = None;
        module
            .items
            .iter()
            .enumerate()
            .filter_map(|(item, node)| match node {
                Item::Constant(constant) => Some(Self {
                    name: constant.name.clone(),
                    public: constant.public,
                    item,
                }),
                Item::Function(function) => {
                    let name = function.name.strip_prefix(CONST_PREFIX)?.to_owned();
                    let public = public_names.get_or_insert_with(|| {
                        module
                            .public_items
                            .iter()
                            .collect::<std::collections::BTreeSet<_>>()
                    });
                    Some(Self {
                        name,
                        public: public.contains(&function.name),
                        item,
                    })
                }
                _ => None,
            })
            .collect()
    }
}
impl Parse {
    pub fn syntax(&self) -> SyntaxNode {
        SyntaxNode::new_root(self.green.clone())
    }
}
/// Combined guarded descent/AST wrapping depth; additional helper frames are
/// bounded by this count. This is not a checker/runtime termination guarantee.
pub const HARD_PARSE_DEPTH: usize = 128;
/// Upper bound on the total nodes in expanded choice rows of one match.
pub const OR_PATTERN_EXPANSION: usize = 1 << 18;

/// Built-in effect of a lexical Strata region (design §15.2). A source
/// `region r { body }` block parses to a handler of this effect labelled `r`
/// whose return clause binds [`REGION_MARKER`]; no source text can spell
/// that binder, so only region blocks produce it.
pub const REGION_EFFECT: &str = "Region";
/// Return-clause binder of a region block. A block with an explicit capacity
/// (`region r(4096) { ... }`) binds `$region:4096`.
pub const REGION_MARKER: &str = "$region";
/// Type name of a tensor shape literal `[d, ...]` (§28.2). No identifier can
/// spell it, so it never names a declared type.
pub const SHAPE_TYPE: &str = "[]";
/// Type name of a dimension product `a * b` inside a shape literal.
pub const DIM_PRODUCT: &str = "*";
/// Largest explicit region capacity in bytes accepted by the parser (1 GiB).
pub const MAX_REGION_CAPACITY: u64 = 1 << 30;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParseLimits {
    pub max_source_bytes: usize,
    pub max_tokens: usize,
    pub max_diagnostics: usize,
    pub max_depth: usize,
}
impl Default for ParseLimits {
    fn default() -> Self {
        let lex = lexer::LexLimits::default();
        Self {
            max_source_bytes: lex.max_source_bytes,
            max_tokens: lex.max_tokens,
            max_diagnostics: lex.max_diagnostics,
            max_depth: HARD_PARSE_DEPTH,
        }
    }
}
/// Compatibility API. Oversized input yields E0003, an empty AST and a lossless
/// bounded UTF-8 prefix CST. Within the byte budget all failure CSTs retain the
/// complete source. Explicit callers should use parse_with_limits for preflight.
/// Keyword tokens that are names wherever a name is expected (manuscript
/// "Contextual names"): `state`, `linear`, `with`, `eff`, `effect`,
/// and `handle`. `handle` is a name only where it does not
/// start a handle expression (`Parser::handle_starts`).
/// The magnitude of `i128::MIN`: the one literal above `i128::MAX` that may
/// be negated.
const WIDE_NEG_MIN: u128 = 1 << 127;

const NEGATED_I128_OVERFLOW_MESSAGE: &str = "integer literal exceeds i128 range when negated";
const MISPLACED_INNER_DOC_MESSAGE: &str =
    "inner doc comments (`//!`) are only allowed in the file header";

fn suffixed_int_fits(kind: vesper_core::numeric::IntegerKind, literal: &Literal) -> bool {
    match *literal {
        Literal::Int(n) => kind.fits(n),
        Literal::WideInt(_) => kind == vesper_core::numeric::IntegerKind::U128,
        _ => false,
    }
}

/// Contextual prefix accepted before a legacy usage bound.
pub const LEGACY_USAGE_MARKER: &str = "mod";

/// Lower-case primitive names in type arguments, including endian wire types.
pub(crate) fn argument_type_name(text: &str) -> bool {
    (vesper_core::numeric::is_scalar_name(text) && !matches!(text, "Unit" | "Never"))
        || matches!(
            text,
            "u16le" | "u32le" | "u64le" | "u16be" | "u32be" | "u64be"
        )
}

/// The keywords that are never names (manuscript "Contextual names": "The
/// other keywords cannot be names").
fn reserved_kind(k: K) -> bool {
    matches!(
        k,
        K::In
            | K::Inout
            | K::Out
            | K::Sink
            | K::Return
            | K::Match
            | K::If
            | K::Else
            | K::Let
            | K::Fn
            | K::Struct
            | K::Enum
            | K::Impl
    )
}

fn contextual_kind(k: K) -> bool {
    matches!(
        k,
        K::State
            | K::Linear
            | K::Copy
            | K::Affine
            | K::With
            | K::Eff
            | K::Effect
            | K::Handle
            | K::Reap
            | K::Escrow
    )
}

pub fn parse(source: &str) -> Parse {
    (parse_table().parse)(source)
}

/// The swap-in point of `parse`: [`install_parse`] replaces the table for
/// the process. Nothing in the repository installs one, so [`parse`] is
/// [`RUST_PARSE`]. An installed `parse` must return exactly what
/// [`rust_parse`] returns.
#[derive(Clone, Copy)]
pub struct ParseTable {
    /// [`parse`].
    pub parse: fn(&str) -> Parse,
}

/// The Rust parser, the default [`ParseTable`].
pub const RUST_PARSE: ParseTable = ParseTable { parse: rust_parse };

static PARSE_TABLE: std::sync::OnceLock<ParseTable> = std::sync::OnceLock::new();

/// Replace [`RUST_PARSE`] for the rest of the process. Only the first call
/// takes effect; a later one returns its table back.
pub fn install_parse(table: ParseTable) -> Result<(), ParseTable> {
    PARSE_TABLE.set(table)
}

fn parse_table() -> &'static ParseTable {
    PARSE_TABLE.get().unwrap_or(&RUST_PARSE)
}

/// [`parse`] by the Rust parser, whatever table is installed.
pub fn rust_parse(source: &str) -> Parse {
    parse_module(source, false, SyntaxMode::Lossless)
}

/// Parse a module with its test-only declarations enabled.
pub fn parse_for_tests(source: &str) -> Parse {
    parse_module(source, true, SyntaxMode::Lossless)
}

/// Parse for a consumer that only reads the module and diagnostics. The Rust
/// parser supplies an empty CST. Installed parsers keep their usual entry point.
pub fn parse_for_compilation(source: &str, include_tests: bool) -> Parse {
    if !include_tests && let Some(table) = PARSE_TABLE.get() {
        return (table.parse)(source);
    }
    parse_module(source, include_tests, SyntaxMode::Compilation)
}

/// Parse a module for package resolution, which binds constant names in scope.
pub fn parse_for_package(source: &str, include_tests: bool) -> Parse {
    if !include_tests && let Some(table) = PARSE_TABLE.get() {
        // The installed reader still supplies the legacy checked AST.
        return (table.parse)(source);
    }
    parse_module(source, include_tests, SyntaxMode::Package)
}

/// Keep names and patterns for the package resolver to interpret using
/// the definition scopes of expanded sugar.
pub fn parse_expanded_package(source: &str, include_tests: bool) -> Parse {
    parse_module(source, include_tests, SyntaxMode::ExpandedPackage)
}

fn parse_module(source: &str, include_tests: bool, syntax: SyntaxMode) -> Parse {
    let limits = ParseLimits::default();
    match parse_module_profile(source, limits, include_tests, false, None, false, syntax) {
        Ok(parsed) => parsed,
        Err(mut limit) => {
            let retained = lexer::prefix_boundary(source, ParseLimits::default().max_source_bytes);
            limit.retained_bytes = retained;
            let mut builder = SyntaxBuilder::new(syntax);
            builder.start_node(MODULE);
            if retained != 0 {
                builder.token(SyntaxKind(K::Error as u16), &source[..retained]);
            }
            builder.finish_node();
            Parse {
                module: Module::default(),
                constants: vec![],
                green: builder.finish(),
                diagnostics: vec![limit.diagnostic(retained)],
            }
        }
    }
}
/// Configuration/source byte rejection happens before lexer/CST allocation.
/// Token/diagnostic/depth exhaustion returns an empty AST and E0003 with the
/// complete byte-bounded source preserved losslessly in balanced CST nodes.
pub fn parse_with_limits(source: &str, limits: ParseLimits) -> Result<Parse, lexer::LexLimit> {
    parse_module_with_limits(source, limits, false, None)
}

/// Core syntax tables before generator lowering, matching `@vesper/front`.
/// Use the full parser for the lowered AST and its diagnostics.
#[doc(hidden)]
pub fn parse_core_cst(source: &str) -> Parse {
    parse_module(source, false, SyntaxMode::CoreCst)
}

/// The core CST profile with explicit resource limits.
#[doc(hidden)]
pub fn parse_core_cst_with_limits(
    source: &str,
    limits: ParseLimits,
) -> Result<Parse, lexer::LexLimit> {
    parse_module_profile(
        source,
        limits,
        false,
        false,
        None,
        false,
        SyntaxMode::CoreCst,
    )
}

fn parse_module_with_limits(
    source: &str,
    limits: ParseLimits,
    include_tests: bool,
    macros: Option<crate::macro_source::Limits>,
) -> Result<Parse, lexer::LexLimit> {
    parse_module_profile(
        source,
        limits,
        include_tests,
        macros.is_some(),
        macros,
        false,
        SyntaxMode::Lossless,
    )
}

/// A typed sugar hole is detached from its macro declarations. Check its
/// grammar here; the whole-module surface pass owns macro identity and arity.
pub(crate) fn parse_sugar_fragment(source: &str) -> Result<Parse, lexer::LexLimit> {
    parse_module_profile(
        source,
        ParseLimits::default(),
        false,
        true,
        None,
        false,
        SyntaxMode::Lossless,
    )
}

/// Preserve nested phrase operands and block bodies for template binding analysis.
/// This private representation never reaches type checking or execution.
pub(crate) fn parse_template_scopes(source: &str) -> Result<Parse, lexer::LexLimit> {
    parse_module_profile(
        source,
        ParseLimits::default(),
        true,
        true,
        None,
        true,
        SyntaxMode::Lossless,
    )
}

/// [`parse_template_scopes`], the parse of sugar template scopes, for
/// tests/self_host_front_v2.rs (`@vesper/front`'s
/// `parse_template_tables`); nothing else calls it.
#[doc(hidden)]
pub fn parse_template_cst(source: &str) -> Result<Parse, lexer::LexLimit> {
    parse_template_scopes(source)
}

fn parse_module_profile(
    source: &str,
    limits: ParseLimits,
    include_tests: bool,
    surface: bool,
    macros: Option<crate::macro_source::Limits>,
    template_scopes: bool,
    syntax: SyntaxMode,
) -> Result<Parse, lexer::LexLimit> {
    let lex_limits = lexer::LexLimits {
        max_source_bytes: limits.max_source_bytes,
        max_tokens: limits.max_tokens,
        max_diagnostics: limits.max_diagnostics,
    };
    lex_limits.validate()?;
    if limits.max_depth == 0 || limits.max_depth > HARD_PARSE_DEPTH {
        return Err(lexer::LexLimit {
            kind: lexer::LexLimitKind::Configuration,
            limit: HARD_PARSE_DEPTH,
            observed: limits.max_depth,
            retained_bytes: 0,
        });
    }
    let lexer::Lexed {
        tokens,
        diagnostics,
        limit,
    } = if surface {
        lexer::sugar_lex_with_limits(source, lex_limits)?
    } else {
        lexer::lex_with_limits(source, lex_limits)?
    };
    if limit.is_some() {
        let mut builder = SyntaxBuilder::new(syntax);
        builder.start_node(MODULE);
        for token in &tokens {
            if token.kind != K::Eof {
                builder.token(SyntaxKind(token.kind as u16), &source[token.span.clone()]);
            }
        }
        builder.finish_node();
        return Ok(Parse {
            module: Module::default(),
            constants: vec![],
            green: builder.finish(),
            diagnostics,
        });
    }
    let item_names = contextual_item_names(&tokens, source, include_tests);
    let group_ends = if surface {
        sugar_phrase::group_ends(&tokens)
    } else {
        Vec::new()
    };
    let defer_constants = matches!(syntax, SyntaxMode::Package | SyntaxMode::ExpandedPackage);
    let core_cst = syntax == SyntaxMode::CoreCst;
    let capture_types = !surface && !core_cst && generators::has_inline_generators(source, &tokens);
    let mut p = Parser {
        surface,
        core_cst,
        defer_constants,
        template_scopes,
        group_ends,
        before_handler_in: false,
        source,
        tokens,
        pos: 0,
        builder: SyntaxBuilder::new(syntax),
        diagnostics,
        no_struct: false,
        row_names: Default::default(),
        bound_values: item_names.into(),
        capture_types,
        model_uses: vec![],
        trait_bounds: vec![],
        uses: vec![],
        public_items: vec![],
        type_aliases: vec![],
        symbolic_array_lengths: false,
        effect_aliases: vec![],
        conditional_bindings: None,
        extra_items: vec![],
        function_results: Default::default(),
        record_fields: Default::default(),
        generator_suspensions: None,
        generator_nodes: 0,
        inline_generics: vec![],
        new_constants: vec![],
        pending_bounds: vec![],
        limits,
        depth: 0,
        halted: false,
        halt_kind: None,
        expr_heights: Default::default(),
        allow_or_pattern: false,
        editor: false,
        site_limit: 0,
        site_exhausted: false,
        sites: vec![],
        headers: vec![],
        deferred_suffixed_int: None,
    };
    p.builder.start_node(MODULE);
    let mut module = Module::default();
    let mut constants = vec![];
    while !p.at(K::Eof) {
        if include_tests && p.at_test_block() {
            p.builder.start_node(ITEM);
            p.bump_token();
            p.bump_token();
            while !p.at(K::RBrace) && !p.at(K::Eof) {
                if p.at_test_block() {
                    p.error("test blocks must be at module scope");
                }
                p.push_item(&mut module.items, &mut constants);
            }
            p.expect(K::RBrace);
            p.builder.finish_node();
        } else {
            p.push_item(&mut module.items, &mut constants);
        }
    }
    p.trivia();
    p.builder.finish_node();
    p.check_misplaced_inner_docs();
    module.model_uses = std::mem::take(&mut p.model_uses);
    module.trait_bounds = std::mem::take(&mut p.trait_bounds);
    module.uses = std::mem::take(&mut p.uses);
    module.public_items = std::mem::take(&mut p.public_items);
    module.type_aliases = std::mem::take(&mut p.type_aliases);
    module.symbolic_array_lengths = p.symbolic_array_lengths;
    if p.halted {
        module = Module::default();
        constants.clear();
    }
    if !surface {
        if !defer_constants {
            lower_const_uses(&mut module);
        }
        if !p.halted
            && !p.effect_aliases.is_empty()
            && let Err(diagnostic) =
                effect_aliases::expand(&mut module, std::mem::take(&mut p.effect_aliases), p.limits)
        {
            p.diagnostic(diagnostic);
        }
    }
    let green = p.builder.finish();
    if let Some(macros) = macros
        && p.diagnostics.is_empty()
        && (source.contains('!') || source.contains("macro"))
    {
        let syntax = SyntaxNode::new_root(green.clone());
        if let Err(error) =
            crate::macro_source::validate_surface(source, p.tokens, &syntax, &module.uses, macros)
        {
            p.diagnostics.push(Diagnostic::new(
                "E0002",
                error.to_string(),
                error.span.unwrap_or(0..0),
            ));
        }
    }
    Ok(Parse {
        module,
        constants,
        green,
        diagnostics: p.diagnostics,
    })
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum BracketType {
    Shape,
    Array,
    Projection,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SyntaxMode {
    Lossless,
    CoreCst,
    Compilation,
    Package,
    ExpandedPackage,
}

struct SyntaxBuilder(Option<GreenNodeBuilder<'static>>);

impl SyntaxBuilder {
    fn new(mode: SyntaxMode) -> Self {
        Self(
            matches!(
                mode,
                SyntaxMode::Lossless | SyntaxMode::CoreCst | SyntaxMode::ExpandedPackage
            )
            .then(GreenNodeBuilder::new),
        )
    }

    fn start_node(&mut self, kind: SyntaxKind) {
        if let Some(builder) = &mut self.0 {
            builder.start_node(kind);
        }
    }

    fn finish_node(&mut self) {
        if let Some(builder) = &mut self.0 {
            builder.finish_node();
        }
    }

    fn token(&mut self, kind: SyntaxKind, text: &str) {
        if let Some(builder) = &mut self.0 {
            builder.token(kind, text);
        }
    }

    fn checkpoint(&self) -> Option<Checkpoint> {
        self.0.as_ref().map(GreenNodeBuilder::checkpoint)
    }

    fn start_node_at(&mut self, checkpoint: Option<Checkpoint>, kind: SyntaxKind) {
        if let (Some(builder), Some(checkpoint)) = (&mut self.0, checkpoint) {
            builder.start_node_at(checkpoint, kind);
        }
    }

    fn finish(self) -> GreenNode {
        static EMPTY: std::sync::LazyLock<GreenNode> =
            std::sync::LazyLock::new(|| GreenNode::new(MODULE, std::iter::empty()));
        self.0
            .map_or_else(|| EMPTY.clone(), GreenNodeBuilder::finish)
    }
}

struct RecordSignature {
    mode: Mode,
    parameters: Vec<String>,
    fields: std::collections::BTreeMap<String, Type>,
}
type RecordFields = std::collections::BTreeMap<String, RecordSignature>;

struct Parser<'a> {
    surface: bool,
    core_cst: bool,
    defer_constants: bool,
    template_scopes: bool,
    group_ends: Vec<usize>,
    before_handler_in: bool,
    source: &'a str,
    tokens: Vec<Token>,
    pos: usize,
    builder: SyntaxBuilder,
    diagnostics: Vec<Diagnostic>,
    no_struct: bool,
    row_names: std::collections::BTreeSet<String>,
    bound_values: scope::ScopedNames,
    capture_types: bool,
    model_uses: Vec<ModelUse>,
    trait_bounds: Vec<TraitBoundSyntax>,
    /// Item-level `use` imports (resolved by the package loader).
    uses: Vec<UseDecl>,
    /// Deferred suffixed-integer range check across unary `-` so signed
    /// minimums (e.g. `-128i8`) are validated after negation while postfix
    /// forms (e.g. `-128i8.abs()`) still validate the positive literal.
    deferred_suffixed_int: Option<(Span, Option<(vesper_core::numeric::IntegerKind, Literal)>)>,
    /// Names of `pub` functions, types and effects, in source order.
    public_items: Vec<String>,
    type_aliases: Vec<TypeAlias>,
    symbolic_array_lengths: bool,
    effect_aliases: Vec<effect_aliases::Alias>,
    conditional_bindings: Option<Vec<ConditionalBinding>>,
    /// Further items of the latest declaration: the member constants of a
    /// value enum after its first (see [`Parser::value_enum`]).
    extra_items: Vec<Item>,
    function_results: generators::FunctionResults,
    record_fields: RecordFields,
    /// The number of suspensions in the current generator, if any.
    generator_suspensions: Option<usize>,
    generator_nodes: usize,
    // The lifted constructor must bind the same type and row variables as its use.
    inline_generics: Vec<Generic>,
    new_constants: Vec<(String, bool)>,
    /// Trait bounds read by the latest `generics` call (`[T: Trait]`).
    pending_bounds: Vec<TraitBoundSyntax>,
    limits: ParseLimits,
    depth: usize,
    halted: bool,
    halt_kind: Option<lexer::LexLimitKind>,
    expr_heights: std::collections::HashMap<(usize, usize), usize>,
    /// Whether pipes in a nested pattern belong to a match arm.
    allow_or_pattern: bool,
    editor: bool,
    site_limit: usize,
    site_exhausted: bool,
    sites: Vec<TraceSite>,
    headers: Vec<HeaderNote>,
}
impl<'a> Parser<'a> {
    fn index(&self, n: usize) -> usize {
        self.tokens
            .iter()
            .enumerate()
            .skip(self.pos)
            .filter(|(_, t)| !t.kind.trivia())
            .nth(n)
            .map(|(i, _)| i)
            .unwrap_or(self.tokens.len() - 1)
    }
    fn kind(&self) -> K {
        self.tokens[self.index(0)].kind
    }
    fn nth(&self, n: usize) -> K {
        self.tokens[self.index(n)].kind
    }
    fn at(&self, k: K) -> bool {
        self.kind() == k
    }
    /// Source text of the `n`th upcoming non-trivia token.
    fn text(&self, n: usize) -> &str {
        &self.source[self.tokens[self.index(n)].span.clone()]
    }
    /// A contextual keyword: a lower-case identifier with this spelling.
    fn at_word(&self, n: usize, word: &str) -> bool {
        self.nth(n) == K::Lower && self.text(n) == word
    }
    fn span(&self) -> Span {
        self.tokens[self.index(0)].span.clone()
    }
    fn start(&self) -> usize {
        self.span().start
    }
    fn end(&self) -> usize {
        if self.pos == 0 {
            0
        } else {
            self.tokens[self.pos - 1].span.end
        }
    }
    fn trivia(&mut self) {
        while self.pos < self.tokens.len() && self.tokens[self.pos].kind.trivia() {
            let t = &self.tokens[self.pos];
            self.builder
                .token(SyntaxKind(t.kind as u16), &self.source[t.span.clone()]);
            self.pos += 1;
        }
    }
    fn bump(&mut self) -> String {
        self.bump_name().to_owned()
    }
    fn bump_name(&mut self) -> &'a str {
        let kind = self.kind();
        let text = self.bump_token();
        if kind == K::Lower {
            lexer::lower_name(text)
        } else {
            text
        }
    }
    fn bump_token(&mut self) -> &'a str {
        self.trivia();
        let t = &self.tokens[self.pos];
        let text = &self.source[t.span.clone()];
        if t.kind != K::Eof {
            self.builder.token(SyntaxKind(t.kind as u16), text);
            self.pos += 1;
        }
        text
    }
    fn eat(&mut self, k: K) -> bool {
        if self.at(k) {
            self.bump_token();
            true
        } else {
            false
        }
    }
    fn expect(&mut self, k: K) {
        if !self.eat(k) {
            if self.editor {
                let delimiter = matches!(k, K::RParen | K::RBracket | K::RBrace);
                let span = if delimiter {
                    self.start()..self.start()
                } else {
                    self.span()
                };
                self.site(
                    span,
                    if delimiter {
                        crate::recovery::SiteKind::MissingDelimiter
                    } else {
                        crate::recovery::SiteKind::Unexpected
                    },
                    None,
                );
            }
            self.error(format!("expected {k:?}, found {:?}", self.kind()));
        }
    }
    fn site(
        &mut self,
        span: Span,
        kind: crate::recovery::SiteKind,
        receiver: Option<crate::recovery::Receiver>,
    ) {
        if self.sites.len() >= self.site_limit {
            self.site_exhausted = true;
            return;
        }
        self.sites.push(TraceSite {
            span,
            kind,
            receiver,
        });
    }
    fn error(&mut self, msg: impl Into<String>) {
        if self.halted {
            return;
        }
        if self.diagnostics.len() >= self.limits.max_diagnostics {
            self.exhaust(
                lexer::LexLimitKind::Diagnostics,
                self.limits.max_diagnostics,
            );
        } else {
            self.diagnostics
                .push(Diagnostic::new("E0002", msg, self.span()));
        }
    }
    fn diagnostic(&mut self, diagnostic: Diagnostic) {
        if self.halted {
            return;
        }
        if self.diagnostics.len() >= self.limits.max_diagnostics {
            self.exhaust(
                lexer::LexLimitKind::Diagnostics,
                self.limits.max_diagnostics,
            );
        } else {
            self.diagnostics.push(diagnostic);
        }
    }
    fn check_misplaced_inner_docs(&mut self) {
        let header_end = lexer::script_header_end(self.source);
        if !self.source[header_end..].contains(lexer::INNER_DOC_PREFIX) {
            return;
        }
        let spans: Vec<Span> = self
            .tokens
            .iter()
            .filter(|token| {
                token.kind == K::Comment
                    && token.span.start >= header_end
                    && self.source[token.span.clone()].starts_with(lexer::INNER_DOC_PREFIX)
            })
            .map(|token| token.span.clone())
            .collect();
        for span in spans {
            self.diagnostic(Diagnostic::new("E0002", MISPLACED_INNER_DOC_MESSAGE, span));
        }
    }
    fn exhaust(&mut self, kind: lexer::LexLimitKind, limit: usize) {
        if self.halted {
            return;
        }
        let at = self.start();
        self.halted = true;
        self.halt_kind = Some(kind);
        let exceeded = lexer::LexLimit {
            kind,
            limit,
            observed: limit + 1,
            retained_bytes: self.source.len(),
        };
        lexer::push_limit(
            &mut self.diagnostics,
            exceeded.diagnostic(at),
            self.limits.max_diagnostics,
        );
        while self.pos < self.tokens.len() && self.tokens[self.pos].kind != K::Eof {
            let token = &self.tokens[self.pos];
            self.builder.token(
                SyntaxKind(token.kind as u16),
                &self.source[token.span.clone()],
            );
            self.pos += 1;
        }
    }
    fn enter(&mut self) -> bool {
        if self.halted {
            return false;
        }
        if self.depth >= self.limits.max_depth {
            self.exhaust(lexer::LexLimitKind::Depth, self.limits.max_depth);
            return false;
        }
        self.depth += 1;
        true
    }
    fn expr_height(&self, expr: &Expr) -> usize {
        self.expr_heights
            .get(&(expr.span.start, expr.span.end))
            .copied()
            .unwrap_or(1)
    }
    // Cache direct-child heights so parenthesized iterative chains cannot hide
    // deep ASTs that would overflow later recursive visitors or Drop.
    fn record_expr(&mut self, expr: Expr) -> Expr {
        if self.halted {
            return self.placeholder_expr();
        }
        let height = |e: &Expr| self.expr_height(e);
        let children = match &expr.kind {
            ExprKind::Literal(_) | ExprKind::Name(_) => 0,
            ExprKind::Tuple(values) => values.iter().map(height).max().unwrap_or(0),
            ExprKind::Struct { fields, .. } => {
                fields.iter().map(|(_, e)| height(e)).max().unwrap_or(0)
            }
            ExprKind::Block { statements, tail } => statements
                .iter()
                .map(|s| match s {
                    Statement::Let { value, .. } | Statement::Expr(value) => height(value),
                })
                .chain(tail.iter().map(|e| height(e)))
                .max()
                .unwrap_or(0),
            ExprKind::Call { callee, args, .. } => args
                .iter()
                .map(|a| height(&a.expr))
                .chain(std::iter::once(height(callee)))
                .max()
                .unwrap_or(0),
            ExprKind::Field(e, _) | ExprKind::Try(e) | ExprKind::Unary(_, e) => height(e),
            ExprKind::Index(a, b) | ExprKind::Binary(_, a, b) | ExprKind::Assign(_, a, b) => {
                height(a).max(height(b))
            }
            ExprKind::If {
                condition,
                then,
                otherwise,
            } => height(condition)
                .max(height(then))
                .max(otherwise.as_ref().map_or(0, |e| height(e))),
            ExprKind::Match { value, arms } => arms
                .iter()
                .map(|(_, e)| height(e))
                .chain(std::iter::once(height(value)))
                .max()
                .unwrap_or(0),
            ExprKind::Closure { body, .. } | ExprKind::Loop(body) => height(body),
            ExprKind::For { iter, body, .. } => height(iter).max(height(body)),
            ExprKind::Range { start, end, .. } => height(start).max(height(end)),
            ExprKind::Break(value) | ExprKind::Return(value) => {
                value.as_ref().map_or(0, |e| height(e))
            }
            ExprKind::Continue => 0,
            ExprKind::Handle {
                state,
                body,
                ret,
                ops,
                ..
            } => ops
                .iter()
                .map(|c| height(&c.body))
                .chain(std::iter::once(height(body)))
                .chain(std::iter::once(height(&ret.body)))
                .chain(state.iter().map(|(_, e)| height(e)))
                .max()
                .unwrap_or(0),
        };
        let height = children + 1;
        if height > self.limits.max_depth {
            self.exhaust(lexer::LexLimitKind::Depth, self.limits.max_depth);
            return self.placeholder_expr();
        }
        self.expr_heights
            .insert((expr.span.start, expr.span.end), height);
        expr
    }
    fn placeholder_expr(&self) -> Expr {
        Expr {
            kind: ExprKind::Tuple(vec![]),
            span: self.start()..self.start(),
        }
    }
    fn placeholder_pattern(&self) -> Pattern {
        Pattern {
            integer_kind: None,
            float_kind: None,
            kind: PatternKind::Wild,
            span: self.start()..self.start(),
        }
    }

    fn ident(&mut self) -> String {
        if matches!(self.kind(), K::Lower | K::Upper | K::SelfKw) {
            self.bump()
        } else {
            self.error("expected identifier");
            if !self.at(K::Eof) {
                self.bump()
            } else {
                "<error>".into()
            }
        }
    }
    fn lower(&mut self) -> String {
        if self.at_contextual_name() {
            return self.bump();
        }
        if !matches!(self.kind(), K::Lower | K::SelfKw) {
            if reserved_kind(self.kind()) {
                let word = self.text(0).to_owned();
                self.error(format!(
                    "expected a lower-case identifier, found the keyword `{word}`, which cannot be a name"
                ));
                // One diagnostic: the keyword stands in for the name.
                return self.bump();
            } else {
                self.error("expected a lower-case identifier");
            }
        }
        self.ident()
    }
    /// `state`, `linear` and `with` are keywords only where their forms
    /// start (`handle E state p = ..`, `linear struct`, `.. with { .. }`);
    /// everywhere a name is expected they are ordinary lower-case names.
    /// `state`, `linear`, `with` and `eff` are keywords only where their
    /// forms start; wherever a name is expected they are names (manuscript
    /// "Contextual keywords"). `eff` opens an effect row only after a
    /// signature (`Self::effects`) and as the `e: eff` row bound.
    ///
    /// `effect` and `handle` are contextual as well. `effect` starts an item
    /// and `handle` starts a handler before its effect or label.
    fn at_contextual_name(&self) -> bool {
        contextual_kind(self.kind()) && !(self.at(K::Handle) && self.handle_starts())
    }
    /// Whether `handle` at the cursor starts a handle expression: the next
    /// token starts its effect (`handle E`, `handle self::m::E`,
    /// `handle @p/q::E`) or its label (`handle l: E`). A value named
    /// `handle` is never followed by one of these.
    fn handle_starts(&self) -> bool {
        match self.nth(1) {
            K::Upper | K::SelfKw | K::At => true,
            k => {
                (k == K::Lower || contextual_kind(k))
                    && matches!(self.nth(2), K::Colon | K::ColonColon)
            }
        }
    }
    fn at_float_constructor(&self, at: usize) -> bool {
        self.nth(at) == K::Lower
            && self.nth(at + 1) == K::ColonColon
            && self.at_word(at + 2, "from_bits")
            && vesper_core::numeric::float::is_float_name(self.text(at))
    }

    fn at_dyn_type(&self, at: usize) -> bool {
        self.at_word(at, DYN_TYPE)
            && match self.nth(at + 1) {
                K::Upper | K::At => true,
                K::Lower | K::SelfKw => self.nth(at + 2) == K::ColonColon,
                _ => false,
            }
    }

    /// At the root of a qualified path: `self::`, `super::` or
    /// `@scope/name::` (manuscript ch 11.3, "Qualified paths").
    fn at_path_root(&self) -> bool {
        match self.kind() {
            K::SelfKw => self.nth(1) == K::ColonColon,
            K::Lower => self.nth(1) == K::ColonColon,
            K::At => {
                // The adjacent tokens of a package name, then `::`.
                let mut end = self.tokens[self.index(0)].span.end;
                let mut n = 1;
                while matches!(self.nth(n), K::Lower | K::Minus | K::Slash | K::Int)
                    && self.tokens[self.index(n)].span.start == end
                {
                    end = self.tokens[self.index(n)].span.end;
                    n += 1;
                }
                n > 1 && self.nth(n) == K::ColonColon
            }
            _ => false,
        }
    }
    /// A qualified path at [`Self::at_path_root`], joined by `::`:
    /// `self::m::f`, `super::m::T`, `@scope/name::m::E::V`.
    fn qualified_path(&mut self) -> String {
        let mut path = if self.at(K::At) {
            self.package_name()
        } else {
            self.bump()
        };
        while self.at(K::ColonColon)
            && (matches!(self.nth(1), K::Lower | K::Upper) || contextual_kind(self.nth(1)))
        {
            self.bump_token();
            path.push_str("::");
            path.push_str(self.bump_name());
        }
        path
    }
    fn upper(&mut self) -> String {
        if !self.at(K::Upper) {
            self.error("expected an upper-case identifier");
        }
        self.ident()
    }
    fn mode(&mut self) -> Option<Mode> {
        match self.kind() {
            K::Copy => {
                self.bump_token();
                Some(Mode::Copy)
            }
            K::Affine => {
                self.bump_token();
                Some(Mode::Affine)
            }
            K::Linear => {
                self.bump_token();
                Some(Mode::Linear)
            }
            _ => None,
        }
    }
    fn at_mode(&self, offset: usize) -> bool {
        matches!(self.nth(offset), K::Copy | K::Affine | K::Linear)
    }
    /// Read a pass marker, defaulting to shared access.
    fn pass(&mut self) -> (Pass, bool) {
        let pass = match self.kind() {
            K::In => Pass::In,
            K::Inout => Pass::Inout,
            K::Sink => Pass::Sink,
            K::Out => Pass::Out,
            K::Escrow => Pass::Escrow,
            _ => return (Pass::In, false),
        };
        self.bump_token();
        (pass, true)
    }
    fn generics(&mut self) -> Vec<Generic> {
        self.generic_params(None)
    }
    /// A generic parameter list. In a function header, `regions` collects
    /// its region parameters `r: Region` (design §15.2): they are not type
    /// or row generics but lexical region capabilities the caller supplies,
    /// so [`region_parameters_into_row`] puts them in the function's row.
    fn generic_params(&mut self, mut regions: Option<&mut Vec<String>>) -> Vec<Generic> {
        let mut out = vec![];
        if !self.eat(K::LBracket) {
            return out;
        }
        while !self.at(K::RBracket) && !self.at(K::Eof) {
            let before = self.pos;
            if self.at(K::At) && self.nth(1) == K::Lower && self.nth(2) == K::Colon {
                self.trivia();
                self.builder.start_node(GHOST_INDEX_BINDER);
                let start = self.start();
                self.bump_token();
                let name = self.lower();
                self.expect(K::Colon);
                if !self.primitive() {
                    self.error("expected a primitive refinement index type");
                }
                let ty = self.ty();
                let span = start..self.end();
                self.builder.finish_node();
                self.pending_bounds.push(TraitBoundSyntax {
                    param: name.clone(),
                    trait_ref: TraitRef {
                        package: None,
                        name: GHOST_INDEX_BOUND.into(),
                        args: vec![ty],
                        span: span.clone(),
                    },
                    span,
                    owner: String::new(),
                });
                out.push(Generic {
                    name,
                    bound: Mode::Copy,
                    row: false,
                    default_effects: None,
                    default_type: None,
                });
                if !self.eat(K::Comma) {
                    break;
                }
                continue;
            }
            let clock = self.at(K::Lower) && self.nth(1) == K::Colon && self.at_word(2, "clock");
            let row = self.at(K::Lower) && !clock;
            if clock {
                self.trivia();
                self.builder.start_node(CLOCK_BINDER);
            }
            let name = self.ident();
            let mut bound = Mode::Linear;
            let mut default_effects = None;
            let mut default_type = None;
            if self.eat(K::Colon) {
                if let Some(regions) = regions.as_deref_mut()
                    && row
                    && self.at(K::Upper)
                    && self.text(0) == REGION_EFFECT
                {
                    self.bump_token();
                    regions.push(name);
                    if !self.eat(K::Comma) || self.pos == before {
                        break;
                    }
                    continue;
                }
                if clock {
                    let start = self.start();
                    self.bump_token();
                    self.pending_bounds.push(TraitBoundSyntax {
                        param: name.clone(),
                        trait_ref: TraitRef {
                            package: None,
                            name: CLOCK_BOUND_TYPE.into(),
                            args: vec![],
                            span: start..self.end(),
                        },
                        span: start..self.end(),
                        owner: String::new(),
                    });
                    self.builder.finish_node();
                } else if row {
                    self.expect(K::Eff);
                    if self.eat(K::Eq) {
                        if self.eat(K::Eff) || self.at(K::LBracket) {
                            default_effects = Some(self.effect_row());
                        } else {
                            self.error("expected an effect row '[...]' after '='");
                        }
                    }
                } else if self.at_word(0, "dim") {
                    // `N: dim` (§28.2): a tensor dimension parameter. Its kind
                    // is recovered from use by `vesper::tensor_types`.
                    self.bump_token();
                } else {
                    // Trait bounds and an optional usage bound share one list.
                    let mut saw_mode = false;
                    loop {
                        if self.at(K::Upper) || self.at_path_root() {
                            let start = self.start();
                            let trait_ref = self.trait_ref();
                            self.pending_bounds.push(TraitBoundSyntax {
                                param: name.clone(),
                                trait_ref,
                                span: start..self.end(),
                                owner: String::new(),
                            });
                        } else {
                            if self.at_word(0, LEGACY_USAGE_MARKER) {
                                self.bump_token();
                            }
                            if let Some(axis) = self.mode_axis_bit(0).filter(|_| !self.at_mode(0)) {
                                self.trivia();
                                let span = self.span();
                                self.builder.start_node(GENERIC_MODE_AXIS);
                                self.bump_token();
                                self.builder.finish_node();
                                self.pending_bounds.push(TraitBoundSyntax {
                                    param: name.clone(),
                                    trait_ref: TraitRef {
                                        package: None,
                                        name: MODE_SPEC_TYPE.into(),
                                        args: vec![Type::IntLiteral(axis)],
                                        span: span.clone(),
                                    },
                                    span,
                                    owner: String::new(),
                                });
                            } else {
                                if saw_mode {
                                    self.error("duplicate modal bound");
                                }
                                saw_mode = true;
                                bound = self.mode().unwrap_or_else(|| {
                                    self.error("expected modal bound");
                                    Mode::Linear
                                });
                            }
                        }
                        if !self.eat(K::Plus) {
                            break;
                        }
                    }
                }
            } else if row {
                self.error("effect row parameters require ': eff'");
            }
            if !row && !clock && self.eat(K::Eq) {
                default_type = Some(self.ty());
            }
            out.push(Generic {
                name,
                bound,
                row,
                default_effects,
                default_type,
            });
            if !self.eat(K::Comma) || self.pos == before {
                break;
            }
        }
        self.expect(K::RBracket);
        out
    }
    fn fields(&mut self, cli: bool, owner: Option<(&str, &[Generic])>) -> Vec<Field> {
        let mut out = vec![];
        self.expect(K::LBrace);
        while !self.at(K::RBrace) && !self.at(K::Eof) {
            if let Some((name, generics)) = owner
                && self.at(K::Reap)
                && self.nth(1) == K::LParen
            {
                self.reap_decl(name, generics);
                break;
            }
            // `pub` is contextual: `pub: T` remains a field named `pub`.
            if self.at_word(0, "pub")
                && ((self.nth(1) == K::Lower && self.nth(2) == K::Colon)
                    || self.ghost_field_ahead(1)
                    || ((self.at_word(1, "hot") || self.at_word(1, "cold"))
                        && (self.nth(2) == K::Lower && self.nth(3) == K::Colon || self.at_mode(2)))
                    || self.at_mode(1))
            {
                self.bump_token();
            }
            let ghost = self.ghost_field_ahead(0) && self.eat_ghost_type_modifier();
            let temperature =
                if self.at_word(0, "hot") && (self.nth(1) == K::Lower || self.at_mode(1)) {
                    self.bump_token();
                    Some(FieldTemperature::Hot)
                } else if self.at_word(0, "cold") && (self.nth(1) == K::Lower || self.at_mode(1)) {
                    self.bump_token();
                    Some(FieldTemperature::Cold)
                } else {
                    None
                };
            let leading = if self.nth(1) != K::Colon {
                self.mode()
            } else {
                None
            };
            let name = self.lower();
            self.expect(K::Colon);
            let mut ty = self.ty_with_pattern(!cli);
            if cli && self.at_word(0, SCRIPT_CLI_RANGE_WORD) {
                self.trivia();
                self.builder.start_node(SCRIPT_CLI_RANGE);
                self.bump_token();
                self.eat(K::Minus);
                self.expect(K::Int);
                self.expect(K::DotDotEq);
                self.eat(K::Minus);
                self.expect(K::Int);
                self.builder.finish_node();
            }
            let extended = self.at(K::AtAt)
                && self.mode_axis_bit(1).is_some()
                && (!self.at_mode(1) || self.nth(2) == K::Plus);
            let modality = if extended {
                let modes = self.read_mode_mask();
                let suffix_usage = Self::usage_mode_from_mask(modes);
                if leading.is_some() && (modes & MODE_USAGE_MASK) != 0 {
                    self.error("duplicate field modality");
                }
                ty = Type::Named(MODE_SPEC_TYPE.into(), vec![ty, Type::IntLiteral(modes)]);
                suffix_usage.or(leading)
            } else if self.eat(K::AtAt) {
                if leading.is_some() {
                    self.error("duplicate field modality");
                }
                Some(self.mode().unwrap_or_else(|| {
                    self.error("expected field modality");
                    Mode::Linear
                }))
            } else {
                leading
            };
            out.push(Field {
                name,
                ty: Self::ghost_type(ty, ghost),
                modality,
                temperature,
            });
            if !self.eat(K::Comma) {
                break;
            }
        }
        self.expect(K::RBrace);
        out
    }
    // Keep compensation bodies in the ordinary function pipeline, including
    // source mapping, generic substitution, type checking and code generation.
    fn reap_decl(&mut self, owner: &str, generics: &[Generic]) {
        let start = self.start();
        self.expect(K::Reap);
        self.expect(K::LParen);
        let mark = self.bound_values.mark();
        if !self.at(K::Sink) || self.nth(1) != K::SelfKw {
            self.error("a reap declaration must begin with 'sink self'");
        }
        let mut params = self.params(K::RParen);
        self.expect(K::RParen);
        if let Some(receiver) = params.first_mut() {
            if receiver.ty != Type::Infer || !receiver.projections.is_empty() {
                self.error("expected unannotated 'sink self' in reap");
            }
            receiver.ty = Type::Named(
                owner.into(),
                generics.iter().map(|g| Type::named(&g.name)).collect(),
            );
        }
        self.bind_generator_parameters(&params);
        let effects = self.effects();
        let body = self.block();
        self.bound_values.restore(mark);
        self.extra_items.push(Item::Function(Box::new(Function {
            name: format!("{REAP_PREFIX}{owner}"),
            generics: generics.to_vec(),
            fip: false,
            params,
            result: Type::unit(),
            effects,
            body: Some(body),
            span: start..self.end(),
        })));
    }
    fn ghost_field_ahead(&self, at: usize) -> bool {
        self.at_zero(at)
            || (self.at_word(at, "ghost") && (self.nth(at + 1) == K::Lower || self.at_mode(at + 1)))
    }
    fn fip_attr(&mut self) -> bool {
        if self.at(K::At) && self.at_word(1, "fip") {
            self.bump_token();
            self.bump_token();
            true
        } else {
            false
        }
    }
    /// Consumes a trusted axiom's `@trusted` attribute.
    fn trusted_attr(&mut self) -> bool {
        if self.at(K::At) && self.at_word(1, TRUSTED_ATTRIBUTE) {
            self.bump_token();
            self.bump_token();
            true
        } else {
            false
        }
    }
    /// Consumes a balanced parenthesized attribute argument list.
    fn attr_paren_args(&mut self) {
        self.expect(K::LParen);
        let mut depth: usize = 1;
        while depth > 0 && !self.at(K::Eof) && !self.halted {
            match self.kind() {
                K::LParen => {
                    depth += 1;
                    self.bump_token();
                }
                K::RParen => {
                    depth -= 1;
                    self.bump_token();
                }
                _ => {
                    self.bump_token();
                }
            }
        }
        if depth > 0 && !self.halted {
            self.error("unterminated attribute argument list");
        }
    }
    fn test_attr(&mut self) -> bool {
        if self.at(K::At) && self.at_word(1, "test") {
            self.bump_token();
            self.bump_token();
            if self.at(K::LParen) {
                self.attr_paren_args();
            }
            true
        } else if self.at(K::At) && self.at_word(1, "test_case") {
            self.bump_token();
            self.bump_token();
            if self.at(K::LParen) {
                self.attr_paren_args();
            } else {
                self.error("@test_case requires an argument list in parentheses");
            }
            true
        } else if self.at(K::At) && self.at_word(1, "case") {
            self.bump_token();
            self.bump_token();
            if self.at(K::LParen) {
                self.attr_paren_args();
            } else {
                self.error("@case requires a named invocation in parentheses");
            }
            true
        } else {
            false
        }
    }
    fn derive_attr(&mut self, requests: &mut Vec<TraitRef>) {
        self.bump_token();
        self.bump_token();
        self.expect(K::LParen);
        if self.at(K::RParen) {
            self.error("@derive requires at least one trait");
        }
        while !self.at(K::RParen) && !self.at(K::Eof) {
            let span = self.span();
            if self.at(K::Upper) && matches!(self.text(0), "Eq" | "Ord" | "Hash") {
                if requests.iter().any(|request| request.name == self.text(0)) {
                    self.error("duplicate trait in @derive");
                    self.bump_token();
                } else {
                    let name = self.bump();
                    requests.push(TraitRef {
                        package: None,
                        name,
                        args: vec![],
                        span,
                    });
                }
            } else {
                self.error("expected Eq, Ord or Hash in @derive");
                self.bump_token();
            }
            if !self.eat(K::Comma) {
                break;
            }
        }
        self.expect(K::RParen);
    }
    fn at_test_block(&self) -> bool {
        self.at_word(0, "test") && self.nth(1) == K::LBrace
    }

    fn skip_test_block(&mut self) {
        self.bump_token();
        self.bump_token();
        let mut depth = 1;
        while depth != 0 && !self.at(K::Eof) {
            match self.kind() {
                K::LBrace => depth += 1,
                K::RBrace => depth -= 1,
                _ => {}
            }
            self.bump_token();
        }
        if depth != 0 {
            self.expect(K::RBrace);
        }
    }

    fn push_item(&mut self, items: &mut Vec<Item>, constants: &mut Vec<ConstantDecl>) {
        let before = self.pos;
        let first = items.len();
        self.builder.start_node(ITEM);
        if let Some(item) = self.item() {
            match &item {
                Item::Adt(adt)
                    if !self.surface
                        && adt.is_enum
                        && adt.mode == Mode::Copy
                        && adt.generics.is_empty()
                        && adt.variants.iter().all(|variant| variant.fields.is_empty()) =>
                {
                    self.record_fields.insert(
                        adt.name.clone(),
                        RecordSignature {
                            mode: adt.mode,
                            parameters: Vec::new(),
                            fields: Default::default(),
                        },
                    );
                }
                Item::Adt(adt)
                    if !self.surface
                        && !adt.is_enum
                        && adt.generics.iter().all(|parameter| !parameter.row)
                        && let Some(variant) = adt.variants.first() =>
                {
                    self.record_fields.insert(
                        adt.name.clone(),
                        RecordSignature {
                            mode: adt.mode,
                            parameters: adt.generics.iter().map(|p| p.name.clone()).collect(),
                            fields: variant
                                .fields
                                .iter()
                                .map(|field| (field.name.clone(), field.ty.clone()))
                                .collect(),
                        },
                    );
                }
                Item::Function(function) if function.generics.is_empty() => {
                    self.function_results
                        .known
                        .insert(function.name.clone(), function.result.clone());
                }
                Item::Impl {
                    ty,
                    generics,
                    methods,
                } if generics.is_empty() => {
                    for method in methods.iter().filter(|method| method.generics.is_empty()) {
                        self.function_results.known.insert(
                            format!("{}::{}", ty.name(), method.name),
                            method.result.clone(),
                        );
                    }
                }
                _ => {}
            }
            items.push(item);
        }
        items.append(&mut self.extra_items);
        constants.extend(self.new_constants.drain(..).enumerate().map(
            |(offset, (name, public))| ConstantDecl {
                name,
                public,
                item: first + offset,
            },
        ));
        self.builder.finish_node();
        if self.pos == before {
            self.error("expected a declaration");
            self.bump_token();
        }
    }

    fn item(&mut self) -> Option<Item> {
        if self.surface && self.at_word(0, "macro") && self.nth(2) == K::LParen {
            self.surface_macro_decl();
            return None;
        }
        if self.surface
            && (self.at_word(0, "sugar")
                || (self.at_word(0, "pub") && self.at_word(1, "sugar"))
                || (self.at(K::At) && self.at_word(1, "lean_notation")))
        {
            self.sugar_decl();
            return None;
        }
        if self.at_test_block() {
            self.skip_test_block();
            return None;
        }
        if self.at(K::At) && self.at_word(1, "export") && self.nth(2) == K::LParen {
            self.bump_token();
            self.bump_token();
            self.attr_paren_args();
            self.eat(K::Semi);
            return None;
        }
        if self.surface
            && self.at_sugar_phrase()
            && !self.at_generator_item(0)
            && !self.at_quotient(0)
            && !self.at_ghost_decl(0)
            && !self.at_ghost_measure()
            && !self.at_ghost_fn(0)
            && !self.at_decl_mode_spec(0)
            && !matches!(
                self.text(0),
                "pub" | "use" | "const" | "type" | "tiled" | "wire" | "macro" | "trait" | "model"
            )
        {
            self.sugar_phrase(SUGAR_ITEM);
            return None;
        }
        let (item, public) = self.declaration()?;
        if public {
            for (index, item) in std::iter::once(&item).chain(&self.extra_items).enumerate() {
                match item {
                    Item::Adt(a) if !generators::is_generated_adt(a) => {
                        self.public_items.push(a.name.clone());
                    }
                    Item::Function(f)
                        if index == 0 || !f.name.starts_with(generators::INLINE_PREFIX) =>
                    {
                        self.public_items.push(f.name.clone());
                    }
                    Item::Constant(c) => self.public_items.push(c.name.clone()),
                    Item::Effect(e) => self.public_items.push(e.name.clone()),
                    Item::Function(_)
                    | Item::Adt(_)
                    | Item::Impl { .. }
                    | Item::Trait(_)
                    | Item::Conformance(_) => {}
                }
            }
        }
        Some(item)
    }
    fn declaration(&mut self) -> Option<(Item, bool)> {
        let start = self.start();
        if self.at_word(0, "use") && self.at_word(1, "model") {
            self.use_model(0..self.source.len());
            return None;
        }
        if self.at_word(0, "use")
            && (matches!(self.nth(1), K::At | K::SelfKw) || self.at_word(1, "super"))
        {
            self.use_item(false);
            return None;
        }
        if self.at_word(0, "pub")
            && self.at_word(1, "use")
            && (matches!(self.nth(2), K::At | K::SelfKw) || self.at_word(2, "super"))
        {
            self.bump_token();
            self.use_item(true);
            return None;
        }
        if self.at_word(0, "use") && self.nth(1) == K::Lower && self.nth(2) == K::ColonColon {
            self.error("an import path starts with `@scope/package`, `self` or `super`");
            self.bump_token();
            self.bump_token();
            while self.eat(K::ColonColon) {
                if !self.eat(K::Lower) && !self.eat(K::Upper) {
                    break;
                }
            }
            self.eat(K::Semi);
            return None;
        }
        let cli = self.surface
            && self.at(K::At)
            && self.at_word(1, SCRIPT_CLI_NAME)
            && self.tokens[self.index(1)].span.start == self.span().end;
        if cli {
            self.trivia();
            self.builder.start_node(SCRIPT_CLI_ATTRIBUTE);
            self.bump_token();
            self.bump_token();
            self.builder.finish_node();
        }
        let mut fip = false;
        let mut trusted = false;
        let mut has_test_attr = false;
        let mut exported = false;
        let mut derive_requests = vec![];
        let mut public = false;
        loop {
            if self.fip_attr() {
                fip = true;
                continue;
            }
            if self.trusted_attr() {
                trusted = true;
                continue;
            }
            if self.test_attr() {
                has_test_attr = true;
                continue;
            }
            if self.at(K::At) && self.at_word(1, "export") && self.nth(2) != K::LParen {
                if exported {
                    self.error("duplicate @export attribute");
                }
                self.bump_token();
                self.bump_token();
                exported = true;
                continue;
            }
            if self.at(K::At) && self.at_word(1, "derive") {
                self.derive_attr(&mut derive_requests);
                continue;
            }
            if !public
                && self.at_word(0, "pub")
                && (self.at_word(1, "trait")
                    || self.at_generator_item(1)
                    || (self.at_word(1, "const") && self.nth(2) == K::Upper)
                    || (self.at_word(1, "type") && self.nth(2) == K::Upper)
                    || self.at_word(1, "model")
                    || matches!(self.nth(1), K::Fn | K::Struct | K::Enum | K::Effect)
                    || self.at_quotient(1)
                    || self.at_ghost_decl(1)
                    || self.at_ghost_fn(1)
                    || self.at_decl_mode_spec(1)
                    || (matches!(self.nth(1), K::Copy | K::Affine | K::Linear)
                        && matches!(self.nth(2), K::Struct | K::Enum | K::Effect))
                    || (self.nth(1) == K::At
                        && (self.at_word(2, "fip")
                            || self.at_word(2, "test")
                            || self.at_word(2, "test_case")
                            || self.at_word(2, "case")
                            || self.at_word(2, "derive")
                            || (self.at_word(2, "export") && self.nth(3) != K::LParen))))
            {
                self.bump_token();
                public = true;
                continue;
            }
            break;
        }
        if fip && !self.at(K::Fn) {
            self.error("@fip may only annotate a fn declaration");
        }
        if trusted && !self.at(K::Fn) {
            self.error("@trusted may only annotate a fn declaration");
        }
        if has_test_attr && !self.at(K::Fn) {
            self.error("@test, @test_case and @case may only annotate a fn declaration");
        }
        if exported && !(self.at_word(0, "const") && self.nth(1) == K::Upper) {
            self.error("@export without arguments may only annotate a const declaration");
        }
        if !derive_requests.is_empty()
            && !(self.at(K::Struct)
                || (matches!(self.kind(), K::Copy | K::Affine | K::Linear)
                    && self.nth(1) == K::Struct)
                || (self.at_word(0, "wire") && self.nth(1) == K::Struct)
                || self.at_word(0, "tiled"))
        {
            self.error("@derive may only annotate a struct declaration");
        }
        if cli
            && !(self.at(K::Struct)
                || matches!(self.kind(), K::Copy | K::Affine | K::Linear)
                    && self.nth(1) == K::Struct)
        {
            self.error("@cli must precede a non-generic struct");
        }
        if self.at_word(0, "const") && self.nth(1) == K::Upper {
            return Some((
                Item::Constant(Box::new(self.const_item(start, public, exported))),
                public,
            ));
        }
        if self.at_ghost_measure() || self.at_ghost_fn(0) {
            let mut function = self.function(false, false);
            if public {
                function.span.start = start;
            }
            return Some((Item::Function(Box::new(function)), public));
        }
        if self.at_word(0, "type") {
            let alias = self.type_alias(start);
            if public {
                self.public_items.push(alias.name.clone());
            }
            self.type_aliases.push(alias);
            return None;
        }
        if self.at(K::Effect) && self.at_word(1, "alias") {
            if public {
                self.error("effect-row aliases are local to their module");
            }
            self.bump_token();
            self.bump_token();
            let name = self.upper();
            self.expect(K::Eq);
            let row = self.effect_row();
            self.expect(K::Semi);
            self.effect_aliases.push(effect_aliases::Alias {
                name,
                row,
                span: start..self.end(),
            });
            return None;
        }
        if self.at_word(0, "trait") {
            return Some((Item::Trait(self.trait_decl(start, public)), public));
        }
        if self.at_word(0, "model") {
            return Some((Item::Conformance(self.model_decl(start, public)), public));
        }
        if self.at_generator_item(0) {
            return Some((
                Item::Function(Box::new(self.generator_function(start, None))),
                public,
            ));
        }
        let ghost = if self.at_ghost_decl(0) {
            self.trivia();
            let start = self.start();
            self.builder.start_node(GHOST_DECL_MODIFIER);
            self.bump_ghost();
            self.builder.finish_node();
            Some(start..self.end())
        } else {
            None
        };
        let tile_width = if self.at_word(0, "tiled") && self.nth(1) == K::LParen {
            self.bump_token();
            self.expect(K::LParen);
            let width = if self.at(K::Int) {
                let digits = self.bump_token();
                digits.parse::<u32>().unwrap_or_else(|_| {
                    self.error("tile width overflows u32");
                    0
                })
            } else {
                self.error("expected integer tile width (8, 16, 32, or 64)");
                0
            };
            self.expect(K::RParen);
            Some(width)
        } else {
            None
        };
        // `wire struct` (§13.2, §28.2): a padding-free byte layout. It is a
        // copy struct in the AST marked `wire`; `vesper::tensor_types` checks
        // its layout.
        if self.at_quotient(0) {
            return Some((self.quotient_decl(public), public));
        }
        let declaration_modes = if self.at_decl_mode_spec(0) {
            self.trivia();
            let start = self.start();
            self.builder.start_node(DECL_MODE_SPEC);
            let modes = self.mode_mask();
            self.builder.finish_node();
            Some((modes, start..self.end()))
        } else {
            None
        };
        let wire = self.at_word(0, "wire") && self.nth(1) == K::Struct;
        let mode = if wire {
            self.bump_token();
            Mode::Copy
        } else {
            declaration_modes.as_ref().map_or_else(
                || self.mode().unwrap_or_default(),
                |(bits, _)| match bits & (MODE_COPY | MODE_AFFINE | MODE_LINEAR) {
                    MODE_COPY => Mode::Copy,
                    MODE_LINEAR => Mode::Linear,
                    _ => Mode::Affine,
                },
            )
        };
        if tile_width.is_some() && !self.at(K::Struct) {
            self.error("tiled(N) may only annotate a struct declaration");
        }
        match self.kind() {
            K::Struct => {
                self.bump_token();
                let name = self.upper();
                self.record_ghost_decl(&name, ghost);
                self.record_decl_modes(&name, declaration_modes);
                let generics = self.generics();
                if cli && !generics.is_empty() {
                    self.error("@cli must precede a non-generic struct");
                }
                self.own_type_bounds(&name);
                let fields = self.fields(cli, Some((&name, &generics)));
                if !derive_requests.is_empty() {
                    let self_ty = Type::Named(
                        name.clone(),
                        generics
                            .iter()
                            .map(|g| Type::Named(g.name.clone(), vec![]))
                            .collect(),
                    );
                    self.extra_items
                        .extend(derive_requests.into_iter().map(|trait_ref| {
                            Item::Conformance(Conformance {
                                kind: ConformanceKind::Canonical,
                                generics: generics.clone(),
                                self_ty: self_ty.clone(),
                                span: trait_ref.span.clone(),
                                trait_ref,
                                where_clauses: vec![],
                                assoc: vec![],
                                methods: vec![],
                            })
                        }));
                }
                Some(Item::Adt(Adt {
                    name: name.clone(),
                    mode,
                    generics,
                    variants: vec![Variant {
                        name,
                        fields,
                        named: true,
                    }],
                    is_enum: false,
                    tile_width,
                    wire,
                    span: start..self.end(),
                }))
            }
            K::Enum => {
                self.bump_token();
                let name = self.upper();
                self.record_ghost_decl(&name, ghost);
                self.record_decl_modes(&name, declaration_modes);
                let bracket = self.at(K::LBracket);
                let generics = self.generics();
                self.own_type_bounds(&name);
                if self.eat(K::Colon) {
                    if bracket {
                        self.error("a value enum takes no type parameters");
                    }
                    let mut members = self.value_enum(&name, public);
                    if members.is_empty() {
                        return None;
                    }
                    let first = members.remove(0);
                    self.extra_items = members;
                    return Some((first, public));
                }
                self.expect(K::LBrace);
                let mut variants = vec![];
                while !self.at(K::RBrace) && !self.at(K::Eof) {
                    let name = self.upper();
                    let named = self.at(K::LBrace);
                    let fields = if named {
                        self.fields(false, None)
                    } else if self.eat(K::LParen) {
                        let mut fields = vec![];
                        while !self.at(K::RParen) && !self.at(K::Eof) {
                            fields.push(Field {
                                name: fields.len().to_string(),
                                ty: self.ty(),
                                modality: None,
                                temperature: None,
                            });
                            if !self.eat(K::Comma) {
                                break;
                            }
                        }
                        self.expect(K::RParen);
                        fields
                    } else {
                        vec![]
                    };
                    variants.push(Variant {
                        name,
                        fields,
                        named,
                    });
                    if !self.eat(K::Comma) {
                        break;
                    }
                }
                self.expect(K::RBrace);
                Some(Item::Adt(Adt {
                    name,
                    mode,
                    generics,
                    variants,
                    is_enum: true,
                    tile_width: None,
                    wire: false,
                    span: start..self.end(),
                }))
            }
            K::Effect => {
                self.bump_token();
                let name = self.upper();
                self.record_decl_modes(&name, declaration_modes);
                let generics = self.generics();
                self.expect(K::LBrace);
                let mut ops = vec![];
                while self.at(K::Fn) {
                    let mark = self.trait_bounds.len();
                    ops.push(self.function(true, false));
                    self.unsupported_owned(mark);
                }
                self.expect(K::RBrace);
                Some(Item::Effect(EffectDecl {
                    name,
                    linear: mode == Mode::Linear,
                    generics,
                    ops,
                    span: start..self.end(),
                }))
            }
            K::Fn => {
                let mut function = self.function(false, fip);
                if public || fip || has_test_attr {
                    function.span.start = start;
                }
                Some(Item::Function(Box::new(function)))
            }
            K::Impl => {
                self.bump_token();
                let generics = self.generics();
                let bounds = std::mem::take(&mut self.pending_bounds);
                let old_rows = self.row_names.clone();
                self.row_names
                    .extend(generics.iter().filter(|g| g.row).map(|g| g.name.clone()));
                if self.at(K::At) {
                    let trait_ref = self.trait_ref();
                    if self.at_word(0, "for") {
                        self.bump_token();
                    } else {
                        self.error("expected 'for' after the impl's trait");
                    }
                    let c = self.conformance_rest(
                        start,
                        ConformanceKind::Canonical,
                        generics,
                        bounds,
                        trait_ref,
                    );
                    self.row_names = old_rows;
                    return Some((Item::Conformance(c), public));
                }
                let trait_start = self.start();
                let ty = self.ty();
                if self.at_word(0, "for") {
                    self.bump_token();
                    let trait_ref = match ty {
                        Type::Named(name, args) => TraitRef {
                            package: None,
                            name,
                            args,
                            span: trait_start..self.end(),
                        },
                        _ => {
                            self.error("expected a trait name before 'for'");
                            TraitRef {
                                package: None,
                                name: "<error>".into(),
                                args: vec![],
                                span: trait_start..self.end(),
                            }
                        }
                    };
                    let c = self.conformance_rest(
                        start,
                        ConformanceKind::Canonical,
                        generics,
                        bounds,
                        trait_ref,
                    );
                    self.row_names = old_rows;
                    return Some((Item::Conformance(c), public));
                }
                self.expect(K::LBrace);
                let mut methods = vec![];
                let mark = self.trait_bounds.len();
                while self.at_method() || self.at_inherent_generator() {
                    methods.push(if self.at_inherent_generator() {
                        let start = self.start();
                        if self.at_word(0, "pub") {
                            self.bump_token();
                        }
                        self.generator_function(start, Some((&ty, &generics)))
                    } else {
                        self.method(&generics)
                    });
                }
                self.expect(K::RBrace);
                // Method bounds are owned by `Type::method`; the impl's own
                // bounds constrain every method (whose generics are the
                // impl's generics followed by the method's).
                let owner = ty.name().to_owned();
                for b in &mut self.trait_bounds[mark..] {
                    // Generator frame methods already have a qualified owner.
                    if !b.owner.contains("::") {
                        b.owner = format!("{owner}::{}", b.owner);
                    }
                }
                for b in bounds {
                    for m in &methods {
                        let mut b = b.clone();
                        b.owner = format!("{owner}::{}", m.name);
                        self.trait_bounds.push(b);
                    }
                }
                self.row_names = old_rows;
                Some(Item::Impl {
                    ty,
                    generics,
                    methods,
                })
            }
            _ => None,
        }
        .map(|item| (item, public))
    }
    fn mode_prefix_end(&self, mut offset: usize) -> usize {
        while self.mode_axis_bit(offset).is_some() {
            offset += 1;
            if self.nth(offset) != K::Plus {
                break;
            }
            offset += 1;
        }
        offset
    }

    fn at_quotient(&self, offset: usize) -> bool {
        let next = self.mode_prefix_end(offset);
        self.at_word(next, "quotient") && self.nth(next + 1) == K::Upper
    }

    fn at_decl_mode_spec(&self, offset: usize) -> bool {
        let end = self.mode_prefix_end(offset);
        end > offset
            && (!self.at_mode(offset) || end > offset + 1)
            && matches!(self.nth(end), K::Struct | K::Enum | K::Effect)
    }

    fn at_ghost_decl(&self, offset: usize) -> bool {
        let zero = self.at_zero(offset);
        let offset = offset + usize::from(zero);
        (zero || self.at_word(offset, "ghost"))
            && (matches!(self.nth(offset + 1), K::Struct | K::Enum)
                || ((self.at_mode(offset + 1) || self.at_word(offset + 1, "wire"))
                    && matches!(self.nth(offset + 2), K::Struct | K::Enum))
                || (self.at_decl_mode_spec(offset + 1)
                    && matches!(
                        self.nth(self.mode_prefix_end(offset + 1)),
                        K::Struct | K::Enum
                    )))
    }

    fn at_ghost_fn(&self, offset: usize) -> bool {
        (self.nth(offset) == K::At
            && self.at_word(offset + 1, PROOF_ATTRIBUTE)
            && self.nth(offset + 2) == K::Fn)
            || (self.at_zero(offset) && self.nth(offset + 2) == K::Fn)
            || (self.at_word(offset, "ghost") && self.nth(offset + 1) == K::Fn)
    }

    fn at_ghost_measure(&self) -> bool {
        self.at_word(0, "ghost") && self.at_word(1, "measure") && self.nth(2) == K::Lower
    }

    fn record_decl_modes(&mut self, name: &str, modes: Option<(i128, Span)>) {
        if let Some((bits, span)) = modes {
            self.trait_bounds.push(TraitBoundSyntax {
                param: name.to_owned(),
                trait_ref: TraitRef {
                    package: None,
                    name: MODE_SPEC_TYPE.into(),
                    args: vec![Type::IntLiteral(bits)],
                    span: span.clone(),
                },
                span,
                owner: name.to_owned(),
            });
        }
    }

    fn record_ghost_decl(&mut self, name: &str, span: Option<Span>) {
        if let Some(span) = span {
            self.trait_bounds.push(TraitBoundSyntax {
                param: name.to_owned(),
                trait_ref: TraitRef {
                    package: None,
                    name: GHOST_DECL.into(),
                    args: vec![],
                    span: span.clone(),
                },
                span,
                owner: name.to_owned(),
            });
        }
    }

    fn quotient_decl(&mut self, public: bool) -> Item {
        self.trivia();
        self.builder.start_node(QUOTIENT_DECL);
        let mut modes = 0;
        while let Some(axis) = self.mode_axis_bit(0) {
            modes |= axis;
            self.bump_token();
            if !self.eat(K::Plus) {
                break;
            }
        }
        self.bump_token();
        let name = self.upper();
        if public {
            self.public_items.push(name.clone());
        }
        let generics = self.generics();
        self.own_type_bounds(&name);
        self.expect(K::Eq);
        if self.at_word(0, "repr") {
            self.bump_token();
        } else {
            self.error("expected 'repr' in a quotient declaration");
        }
        let repr = self.ty();
        if self.at_word(0, "modulo") {
            self.bump_token();
        } else {
            self.error("expected 'modulo' in a quotient declaration");
        }
        let relation = if self.at_path_root() || matches!(self.kind(), K::Lower | K::Upper) {
            self.qualified_path()
        } else {
            self.ident()
        };
        self.expect(K::LBrace);
        let mut methods = vec![];
        let mut method_attributes = vec![];
        let mut has_attributes = false;
        while self.at_method() || (self.at(K::At) && self.nth(1) == K::Lower) {
            let start = self.start();
            let mut attributes = vec![];
            let mut fip = false;
            while self.at(K::At) && self.nth(1) == K::Lower {
                self.trivia();
                self.builder.start_node(QUOTIENT_METHOD_ATTRIBUTE);
                let begin = self.start();
                fip |= self.at_word(1, "fip");
                self.bump_token();
                self.lower();
                if self.at(K::LParen) {
                    self.attr_paren_args();
                }
                attributes.push(Type::named(&self.source[begin..self.end()]));
                self.builder.finish_node();
            }
            if !self.at_method() {
                self.error("expected a quotient method after its attributes");
                break;
            }
            let mut method = self.method(&generics);
            if !attributes.is_empty() {
                has_attributes = true;
                method.span.start = start;
                method.fip |= fip;
            }
            method_attributes.push(Type::Tuple(attributes));
            methods.push(method);
        }
        self.expect(K::RBrace);
        self.builder.finish_node();
        let mut data = vec![
            Type::named(&name),
            repr,
            Type::named(&relation),
            Type::IntLiteral(modes),
        ];
        if has_attributes {
            data.push(Type::Tuple(method_attributes));
        }
        Item::Impl {
            ty: Type::Named(QUOTIENT_TYPE.into(), data),
            generics,
            methods,
        }
    }
    fn function_header(&mut self) -> crate::macro_source::FunctionHeader {
        self.function_header_with_default(Type::unit())
    }

    fn function_header_with_default(
        &mut self,
        default_result: Type,
    ) -> crate::macro_source::FunctionHeader {
        let start = self.start();
        let measure = self.at_ghost_measure();
        let proof = self.at_ghost_fn(0);
        if proof {
            self.trivia();
            self.builder.start_node(GHOST_DECL_MODIFIER);
            self.bump_ghost();
            self.builder.finish_node();
        }
        if measure {
            self.trivia();
            self.builder.start_node(GHOST_MEASURE);
            self.bump_token();
            self.bump_token();
            self.builder.finish_node();
        } else {
            self.expect(K::Fn);
        }
        let name_span = self.span();
        let name = self.lower();
        let mut regions = vec![];
        let generics = self.generic_params(Some(&mut regions));
        for mut b in std::mem::take(&mut self.pending_bounds) {
            b.owner = name.clone();
            self.trait_bounds.push(b);
        }
        self.row_names
            .extend(generics.iter().filter(|g| g.row).map(|g| g.name.clone()));
        self.expect(K::LParen);
        if measure && !self.at(K::In) {
            self.error("expected an 'in' parameter in a ghost measure");
        }
        let params = self.params(K::RParen);
        self.bind_generator_parameters(&params);
        self.expect(K::RParen);
        let result = if measure {
            if params.len() != 1 {
                self.error("a ghost measure requires exactly one parameter");
            }
            self.expect(K::Arrow);
            Type::Named(GHOST_MEASURE_TYPE.into(), vec![self.ty()])
        } else if self.eat(K::Arrow) {
            self.result_type()
        } else {
            default_result
        };
        // A ghost or legacy proof helper is erased before Stage 5, even with
        // an implicit unit result. Keep its body for ownership, purity and Lean.
        let result = if proof && result.name() != GHOST_TYPE {
            Self::ghost_type(result, true)
        } else {
            result
        };
        let mut effects = self.effects();
        region_parameters_into_row(&mut effects, regions);
        if self.at_word(0, "where") {
            for w in self.where_clauses(true) {
                let param = w.ty.name().to_owned();
                self.trait_bounds.push(TraitBoundSyntax {
                    param,
                    trait_ref: w.trait_ref,
                    span: w.span,
                    owner: name.clone(),
                });
            }
        }
        let result = if self.at_word(0, "ensures") {
            self.trivia();
            self.builder.start_node(ENSURES_CLAUSE);
            self.bump_token();
            let predicate = Type::part_i_expr(self.restricted());
            self.builder.finish_node();
            Type::Named(ENSURES_TYPE.into(), vec![result, predicate])
        } else {
            result
        };
        crate::macro_source::FunctionHeader {
            name,
            name_span,
            generics,
            params,
            result,
            effects,
            span: start..self.start(),
        }
    }

    fn type_alias(&mut self, start: usize) -> TypeAlias {
        self.bump_token();
        let name = self.upper();
        let mut params = vec![];
        if self.eat(K::LBracket) {
            while !self.at(K::RBracket) && !self.at(K::Eof) {
                params.push(self.upper());
                if !self.eat(K::Comma) {
                    break;
                }
            }
            self.expect(K::RBracket);
        }
        self.expect(K::Eq);
        let ty = self.ty();
        self.expect(K::Semi);
        TypeAlias {
            name,
            params,
            ty,
            span: start..self.end(),
        }
    }
    fn at_method(&self) -> bool {
        self.at(K::Fn)
            || (self.at_word(0, "pub")
                && (self.nth(1) == K::Fn || (self.nth(1) == K::At && self.at_word(2, "fip"))))
            || (self.at(K::At) && self.at_word(1, "fip"))
    }
    fn method(&mut self, impl_generics: &[Generic]) -> Function {
        let start = self.start();
        let mut fip = self.fip_attr();
        let public = self.at_word(0, "pub")
            && (self.nth(1) == K::Fn || (!fip && self.nth(1) == K::At && self.at_word(2, "fip")));
        if public {
            self.bump_token();
        }
        if !fip {
            fip = self.fip_attr();
        }
        if fip && !self.at(K::Fn) {
            self.error("@fip may only annotate a fn declaration");
        }
        let outer = self.inline_generics.len();
        self.inline_generics.extend_from_slice(impl_generics);
        let mut function = self.function(false, fip);
        self.inline_generics.truncate(outer);
        if public || fip {
            function.span.start = start;
        }
        function
    }
    fn function(&mut self, op: bool, fip: bool) -> Function {
        let diagnostics_before = self.diagnostics.len();
        let old_rows = self.row_names.clone();
        let old_values = self.bound_values.mark();
        let header = self.function_header();
        let crate::macro_source::FunctionHeader {
            name,
            generics,
            params,
            result,
            effects,
            span,
            ..
        } = header;
        let start = span.start;
        if self.editor && !op {
            self.headers.push(HeaderNote {
                start,
                body_start: self.start(),
                clean: self.diagnostics.len() == diagnostics_before,
                nongeneric: generics.is_empty(),
                row_names: self.row_names.clone(),
                bound_values: self.bound_values.to_set(),
            });
        }
        let body = if op {
            self.expect(K::Semi);
            None
        } else {
            let outer = self.inline_generics.len();
            self.inline_generics.extend_from_slice(&generics);
            let body = self.block();
            self.inline_generics.truncate(outer);
            Some(body)
        };
        self.row_names = old_rows;
        self.bound_values.restore(old_values);
        Function {
            name,
            fip,
            generics,
            params,
            result,
            effects,
            body,
            span: start..self.end(),
        }
    }
    /// The rest of a value enum `enum Name: T { A = e, B, .. }` (or `Name: _`) after its
    /// `:` (§2.2 `EnumDecl`): one module constant (`ast::ConstantDecl`) per member,
    /// named `Name::A` and read as `Name::A`. A member without a
    /// value is the previous member's plus one (the first is 0), folded to a
    /// literal when the previous value is one.
    fn value_enum(&mut self, name: &str, public: bool) -> Vec<Item> {
        // `enum Name: _ { .. }`: untyped members, integer literals that
        // take their type from each use.
        let repr = if self.at_word(0, "_") {
            self.bump_token();
            Type::Infer
        } else {
            self.ty()
        };
        self.expect(K::LBrace);
        let mut members: Vec<Item> = vec![];
        let mut previous: Option<(String, Option<i128>)> = None;
        let mut known: std::collections::BTreeMap<String, i128> = Default::default();
        while !self.at(K::RBrace) && !self.at(K::Eof) {
            let start = self.start();
            let member = self.upper();
            let value = if self.eat(K::Eq) {
                self.expr()
            } else {
                let span = start..self.end();
                let literal = |n: i128| Expr {
                    kind: ExprKind::Literal(Literal::Int(n)),
                    span: span.clone(),
                };
                match &previous {
                    None => literal(0),
                    // Within the literal range -(2^64 - 1)..=2^64 - 1.
                    Some((_, Some(n))) if *n < i128::from(u64::MAX) => literal(n + 1),
                    Some((prev, _)) => Expr {
                        kind: ExprKind::Binary(
                            "+".into(),
                            Box::new(Expr {
                                kind: ExprKind::Name(format!("{name}::{prev}")),
                                span: span.clone(),
                            }),
                            Box::new(literal(1)),
                        ),
                        span: span.clone(),
                    },
                }
            };
            // A value built from literals and earlier members by operators
            // is folded to its literal, so every use is free and a pattern.
            let earlier_member = |n: &str, _: &Span| {
                if self.defer_constants {
                    return None;
                }
                let member = n.strip_prefix(name)?.strip_prefix("::")?;
                u64::try_from(*known.get(member)?).ok()
            };
            let value = match fold_untyped_integer(&value, &earlier_member) {
                Some(n) => Expr {
                    kind: ExprKind::Literal(Literal::Int(i128::from(n))),
                    span: value.span.clone(),
                },
                None => value,
            };
            let n = int_value(&value);
            if let Some(n) = n {
                known.insert(member.clone(), n);
            }
            previous = Some((member.clone(), n));
            let span = start..self.end();
            let source_name = format!("{name}::{member}");
            self.new_constants.push((source_name.clone(), public));
            members.push(Item::Constant(Box::new(crate::ast::ConstantDecl {
                name: source_name,
                ty: repr.clone(),
                value,
                public,
                exported: false,
                span,
            })));
            if !self.eat(K::Comma) {
                break;
            }
        }
        self.expect(K::RBrace);
        members
    }
    /// `const NAME: T = expr;` (§2.2 `ConstDecl`) as a first-class
    /// [`crate::ast::ConstantDecl`].
    fn const_item(
        &mut self,
        start: usize,
        public: bool,
        exported: bool,
    ) -> crate::ast::ConstantDecl {
        self.bump_token();
        let name = self.upper();
        self.expect(K::Colon);
        let ty = self.ty();
        self.expect(K::Eq);
        let value = self.expr();
        self.expect(K::Semi);
        let span = start..self.end();
        self.new_constants.push((name.clone(), public));
        crate::ast::ConstantDecl {
            name,
            ty,
            value,
            public,
            exported,
            span,
        }
    }
    fn params(&mut self, end: K) -> Vec<Param> {
        let mut out = vec![];
        while !self.at(end) && !self.at(K::Eof) {
            let start = self.start();
            let ghost = (self.at_zero(0)
                || matches!(
                    self.nth(1),
                    K::Lower | K::SelfKw | K::In | K::Inout | K::Out | K::Sink | K::Escrow
                ))
                && self.eat_ghost_type_modifier();
            let (outer_pass, outer_explicit) = self.pass();
            let receiver = self.at(K::SelfKw);
            let name = self.lower();
            let selector = (!receiver && self.at(K::LBracket)).then(|| self.param_index());
            let leaves = if selector.is_none() && self.eat(K::Dot) {
                self.place_tree(None)
            } else {
                vec![]
            };
            let per_branch = leaves.iter().any(|(_, pass)| pass.is_some());
            if per_branch && outer_explicit {
                self.error("put pass modes on the parameter or its projection branches");
            }
            let (projections, projection_passes): (_, Vec<_>) = if per_branch {
                leaves
                    .into_iter()
                    .map(|(path, pass)| (path, pass.unwrap_or_default()))
                    .unzip()
            } else {
                (leaves.into_iter().map(|(path, _)| path).collect(), vec![])
            };
            let pass = if projection_passes.contains(&Pass::Out) {
                Pass::Out
            } else if projection_passes.contains(&Pass::Inout) {
                Pass::Inout
            } else {
                outer_pass
            };
            let ty = if self.eat(K::Colon) {
                self.parameter_type()
            } else {
                Type::Infer
            };
            let ty = if let Some(selector) = selector {
                Type::Named(PARAM_INDEX_SELECTOR.into(), vec![ty, selector])
            } else {
                ty
            };
            out.push(Param {
                name,
                pass,
                projections,
                projection_passes,
                ty: Self::ghost_type(ty, ghost),
                span: start..self.end(),
            });
            if !self.eat(K::Comma) {
                break;
            }
        }
        out
    }

    fn param_index(&mut self) -> Type {
        self.trivia();
        self.builder.start_node(PARAM_INDEX);
        self.bump_token();
        let start = (!self.at(K::DotDot)).then(|| Type::part_i_expr(self.delimited_expr()));
        let selector = if self.eat(K::DotDot) {
            let end = (!self.at(K::RBracket)).then(|| Type::part_i_expr(self.delimited_expr()));
            Type::Named(
                PARAM_INDEX_RANGE.into(),
                vec![start.unwrap_or(Type::Infer), end.unwrap_or(Type::Infer)],
            )
        } else {
            let mut indices: Vec<_> = start.into_iter().collect();
            while self.eat(K::Comma) {
                indices.push(Type::part_i_expr(self.delimited_expr()));
            }
            Type::Tuple(indices)
        };
        self.expect(K::RBracket);
        self.builder.finish_node();
        selector
    }
    fn place_tree(&mut self, inherited: Option<Pass>) -> Vec<(Vec<String>, Option<Pass>)> {
        let previous = self.depth;
        if !self.enter() {
            return vec![];
        }
        let (pass, explicit) = self.pass();
        if explicit && pass == Pass::Sink {
            self.error("a projection branch must use in or inout");
        }
        let mode = if explicit { Some(pass) } else { inherited };
        let result = self.place_tree_inner(mode);
        self.depth = previous;
        result
    }
    fn place_tree_inner(&mut self, mode: Option<Pass>) -> Vec<(Vec<String>, Option<Pass>)> {
        if self.eat(K::LBrace) {
            let mut out = vec![];
            while !self.at(K::RBrace) && !self.at(K::Eof) {
                out.extend(self.place_tree(mode));
                if !self.eat(K::Comma) {
                    break;
                }
            }
            self.expect(K::RBrace);
            out
        } else {
            let name = self.lower();
            if self.eat(K::Dot) {
                self.place_tree(mode)
                    .into_iter()
                    .map(|(mut path, pass)| {
                        path.insert(0, name.clone());
                        (path, pass)
                    })
                    .collect()
            } else {
                vec![(vec![name], mode)]
            }
        }
    }
    fn ty(&mut self) -> Type {
        self.ty_with_pattern(true)
    }

    fn ty_with_pattern(&mut self, allow_pattern: bool) -> Type {
        let previous = self.depth;
        if !self.enter() {
            return Type::Infer;
        }
        let result = self.ty_inner();
        let result = if allow_pattern && self.at_word(0, "is") {
            self.trivia();
            self.builder.start_node(PATTERN_REFINEMENT);
            self.bump_token();
            let pattern = Type::part_i_pattern(self.pattern());
            self.builder.finish_node();
            Type::Named(PATTERN_REFINEMENT_TYPE.into(), vec![result, pattern])
        } else {
            result
        };
        let result = self.type_mode_spec(result);
        self.depth = previous;
        result
    }

    fn mode_axis_bit(&self, offset: usize) -> Option<i128> {
        Some(match self.text(offset) {
            "copy" => MODE_COPY,
            "affine" => MODE_AFFINE,
            "linear" => MODE_LINEAR,
            "portable" => MODE_PORTABLE,
            "pinned" => MODE_PINNED,
            "uncontended" => MODE_UNCONTENDED,
            "contended" => MODE_CONTENDED,
            "unordered" => MODE_UNORDERED,
            "lifo" => MODE_LIFO,
            _ => return None,
        })
    }

    fn type_mode_spec(&mut self, base: Type) -> Type {
        if !self.at(K::At) || self.mode_axis_bit(1).is_none() {
            return base;
        }
        self.read_type_mode_spec(base)
    }

    fn read_type_mode_spec(&mut self, base: Type) -> Type {
        let modes = self.read_mode_mask();
        Type::Named(MODE_SPEC_TYPE.into(), vec![base, Type::IntLiteral(modes)])
    }

    fn extended_mode_spec(&self, marker: K) -> bool {
        self.at(marker)
            && self.mode_axis_bit(1).is_some()
            && (!self.at_mode(1) || self.nth(2) == K::Plus)
    }

    fn read_mode_mask(&mut self) -> i128 {
        self.trivia();
        self.builder.start_node(TYPE_MODE_SPEC);
        self.bump_token();
        let modes = self.mode_mask();
        self.builder.finish_node();
        modes
    }

    fn mode_mask(&mut self) -> i128 {
        let mut modes = 0;
        loop {
            let Some(axis) = self.mode_axis_bit(0) else {
                self.error("expected mode qualifier");
                break;
            };
            if modes & axis != 0 {
                self.error("duplicate mode qualifier");
            }
            self.bump_token();
            modes |= axis;
            if !self.eat(K::Plus) {
                break;
            }
        }
        modes
    }
    /// `(pass T, ..) -> R eff [E]` after `fn` (and its mode) or a
    /// function-object trait name.
    fn function_signature(&mut self, mode: Mode) -> Type {
        self.expect(K::LParen);
        let mut params = vec![];
        while !self.at(K::RParen) && !self.at(K::Eof) {
            let ghost = self.ghost_signature_type();
            let (p, _) = self.pass();
            params.push((p, Self::ghost_type(self.parameter_type(), ghost)));
            if !self.eat(K::Comma) {
                break;
            }
        }
        self.expect(K::RParen);
        let result = if self.eat(K::Arrow) {
            self.result_type()
        } else {
            Type::unit()
        };
        let effects = self.effects();
        Type::Function {
            params,
            result: Box::new(result),
            effects,
            mode,
        }
    }
    fn at_zero(&self, offset: usize) -> bool {
        self.nth(offset) == K::At && self.text(offset + 1) == "0"
    }

    fn bump_ghost(&mut self) {
        self.eat(K::At);
        self.bump_token();
    }

    fn eat_ghost_type_modifier(&mut self) -> bool {
        if !self.at_zero(0) && !self.at_word(0, "ghost") {
            return false;
        }
        self.trivia();
        self.builder.start_node(GHOST_TYPE_MODIFIER);
        self.bump_ghost();
        self.builder.finish_node();
        true
    }

    fn ghost_signature_type(&mut self) -> bool {
        (self.at_zero(0)
            || matches!(
                self.nth(1),
                K::Upper
                    | K::Lower
                    | K::LParen
                    | K::LBracket
                    | K::Lt
                    | K::Fn
                    | K::Copy
                    | K::Affine
                    | K::Linear
                    | K::At
                    | K::SelfKw
                    | K::In
                    | K::Inout
                    | K::Out
                    | K::Sink
            ))
            && self.eat_ghost_type_modifier()
    }

    fn usage_mode_from_mask(modes: i128) -> Option<Mode> {
        match modes & MODE_USAGE_MASK {
            MODE_COPY => Some(Mode::Copy),
            MODE_AFFINE => Some(Mode::Affine),
            MODE_LINEAR => Some(Mode::Linear),
            _ => None,
        }
    }

    fn ghost_type(ty: Type, ghost: bool) -> Type {
        if ghost {
            Type::Named(GHOST_TYPE.into(), vec![ty])
        } else {
            ty
        }
    }

    fn result_type(&mut self) -> Type {
        let ghost = self.ghost_signature_type();
        Self::ghost_type(self.ty(), ghost)
    }

    fn parameter_type(&mut self) -> Type {
        let before = self.ty();
        if !self.at(K::StrongUpdate) {
            return before;
        }
        self.trivia();
        self.builder.start_node(STRONG_UPDATE);
        self.bump_token();
        let after = self.ty();
        self.builder.finish_node();
        Type::Named(STRONG_UPDATE_TYPE.into(), vec![before, after])
    }

    /// Distinguish `[T; N]`, `[T as Trait]::Assoc` and a tensor shape.
    fn bracket_type_ahead(&self) -> BracketType {
        if !self.at(K::LBracket) {
            return BracketType::Shape;
        }
        let mut depth = 0usize;
        let mut subject = false;
        let mut after_as = false;
        for token in self.tokens[self.pos..].iter().filter(|t| !t.kind.trivia()) {
            let k = token.kind;
            if after_as && matches!(k, K::Upper | K::Lower | K::At | K::SelfKw) {
                return BracketType::Projection;
            }
            after_as =
                depth == 1 && subject && k == K::Lower && &self.source[token.span.clone()] == "as";
            subject |= depth == 1;
            match k {
                K::LBracket | K::LParen | K::LBrace | K::Lt => depth += 1,
                K::RBracket | K::RParen | K::RBrace | K::Gt => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        break;
                    }
                }
                K::Semi if depth == 1 => return BracketType::Array,
                K::Eof => break,
                _ => {}
            }
        }
        BracketType::Shape
    }
    /// The integer literal length `N` of `[T; N]` or `[x; N]`.
    fn array_length(&mut self) -> usize {
        if !self.at(K::Int) {
            self.error("expected an integer literal array length");
            return 0;
        }
        let n = lexer::integer_magnitude(self.bump_token())
            .ok()
            .and_then(|n| usize::try_from(n).ok());
        match n.filter(|n| *n <= MAX_ARRAY_LENGTH) {
            Some(n) => n,
            None => {
                self.error(format!(
                    "array length exceeds the limit of {MAX_ARRAY_LENGTH} elements"
                ));
                0
            }
        }
    }
    fn ty_inner(&mut self) -> Type {
        self.builder.start_node(TYPE);
        let brackets = self.bracket_type_ahead();
        let leading = if self.at_mode(0) && self.nth(1) == K::Fn {
            self.mode()
        } else {
            None
        };
        let result = if self.at(K::LBrace) && self.nth(1) == K::Lower && self.nth(2) == K::Colon {
            self.trivia();
            self.builder.start_node(SUBSET_REFINEMENT);
            self.bump_token();
            let binder = self.lower();
            self.expect(K::Colon);
            let base = self.ty();
            self.expect(K::Pipe);
            let predicate = Type::part_i_expr(self.delimited_expr());
            self.expect(K::RBrace);
            self.builder.finish_node();
            Type::Named(
                SUBSET_REFINEMENT_TYPE.into(),
                vec![base, Type::named(&binder), predicate],
            )
        } else if self.eat(K::Fn) {
            let modes = self
                .extended_mode_spec(K::At)
                .then(|| self.read_mode_mask());
            let mode = if let Some(bits) = modes {
                let suffix_usage = Self::usage_mode_from_mask(bits);
                if leading.is_some() && (bits & MODE_USAGE_MASK) != 0 {
                    self.error("duplicate function type modality");
                }
                suffix_usage.or(leading).unwrap_or(Mode::Affine)
            } else if self.eat(K::At) {
                if leading.is_some() {
                    self.error("duplicate function type modality");
                }
                self.mode().unwrap_or(Mode::Affine)
            } else {
                leading.unwrap_or(Mode::Affine)
            };
            let signature = self.function_signature(mode);
            if let Some(modes) = modes {
                Type::Named(
                    MODE_SPEC_TYPE.into(),
                    vec![signature, Type::IntLiteral(modes)],
                )
            } else {
                signature
            }
        } else if self.eat(K::LParen) {
            let mut args = vec![];
            while !self.at(K::RParen) && !self.at(K::Eof) {
                args.push(self.ty());
                if !self.eat(K::Comma) {
                    break;
                }
            }
            self.expect(K::RParen);
            Type::Tuple(args)
        } else if brackets == BracketType::Array {
            // A fixed-size array `[T; N]` (§5): the homogeneous `N`-tuple.
            self.bump_token();
            let element = self.ty();
            self.expect(K::Semi);
            if self.at_path_root() || matches!(self.kind(), K::Lower | K::Upper) {
                let length = self.qualified_path();
                self.expect(K::RBracket);
                self.symbolic_array_lengths = true;
                self.builder.finish_node();
                return Type::Named(
                    ARRAY_LENGTH_MARKER.into(),
                    vec![element, Type::named(&length)],
                );
            }
            let mut n = self.array_length();
            self.expect(K::RBracket);
            if has_symbolic_array(&element) && n != 0 {
                self.builder.finish_node();
                return Type::Named(
                    ARRAY_LENGTH_MARKER.into(),
                    vec![element, Type::IntLiteral(n as i128)],
                );
            }
            if type_leaves(&element).saturating_mul(n) > MAX_ARRAY_LENGTH {
                self.error(format!(
                    "a nested array type holds more than {MAX_ARRAY_LENGTH} elements in all"
                ));
                n = 0;
            }
            Type::Tuple(vec![element; n])
        } else if self.at(K::Lt) || brackets == BracketType::Projection {
            let end = if self.at(K::Lt) { K::Gt } else { K::RBracket };
            self.bump_token();
            // `[T as Trait[args]]::Assoc`, with legacy angle brackets.
            let self_ty = self.ty();
            if self.at_word(0, "as") {
                self.bump_token();
            } else {
                self.error("expected 'as' in a qualified projection");
            }
            let trait_name = self.scoped_item_name();
            let trait_args = self.type_args();
            self.expect(end);
            self.expect(K::ColonColon);
            let assoc = self.upper();
            projection_type(self_ty, Some((trait_name, trait_args)), assoc)
        } else if self.eat(K::LBracket) {
            // A tensor shape `[M, N * K, 128]` (§28.2), encoded as the
            // unspellable `[]` type over its dimensions (see SHAPE_TYPE).
            let mut dims = vec![];
            while !self.at(K::RBracket) && !self.at(K::Eof) {
                let before = self.pos;
                dims.push(self.dimension());
                if !self.eat(K::Comma) || self.pos == before {
                    break;
                }
            }
            self.expect(K::RBracket);
            Type::Named(SHAPE_TYPE.into(), dims)
        } else if self.at(K::Upper)
            && self.text(0) == LATER_TYPE_SPELLING
            && self.nth(1) == K::LBracket
            && self.nth(2) == K::Lower
        {
            self.trivia();
            self.builder.start_node(CLOCK_INDEXED_TYPE);
            self.bump_token();
            self.expect(K::LBracket);
            let clock = self.lower();
            self.expect(K::Comma);
            let payload = self.ty();
            self.expect(K::RBracket);
            self.builder.finish_node();
            Type::Named(LATER_TYPE.into(), vec![Type::named(&clock), payload])
        } else if self.at_dyn_type(0) {
            // `dyn Trait[args]` (manuscript §5 `DynType`, §7.1).
            self.bump_token();
            let name = self.scoped_item_name();
            if matches!(name.as_str(), "Fn" | "FnMut" | "FnOnce") && self.at(K::LParen) {
                // A function object `dyn FnMut(A) -> R eff [E]` (§7.3).
                let signature = self.function_signature(Mode::Affine);
                Type::Named(DYN_TYPE.into(), vec![Type::Named(name, vec![signature])])
            } else {
                let args = self.type_args();
                Type::Named(DYN_TYPE.into(), vec![Type::Named(name, args)])
            }
        } else if self.at_path_root() {
            // `self::m::T[args]`, `super::m::T`, `@scope/name::m::T`.
            let name = self.qualified_path();
            let args = self.type_args();
            Type::Named(name, args)
        } else {
            let name = self.ident();
            if self.at(K::ColonColon) && self.nth(1) == K::Upper {
                // Shorthand projection `T::Assoc` (trait inferred).
                self.bump_token();
                let assoc = self.upper();
                projection_type(Type::Named(name, vec![]), None, assoc)
            } else {
                let args = self.type_args();
                Type::Named(name, args)
            }
        };
        self.builder.finish_node();
        result
    }
    /// One dimension of a shape: a product of decimal literals and dimension
    /// names, left associative (`QHeads * HeadDim`).
    fn dimension(&mut self) -> Type {
        let mut dim = self.dimension_factor();
        while self.eat(K::Star) {
            let right = self.dimension_factor();
            dim = Type::Named(DIM_PRODUCT.into(), vec![dim, right]);
        }
        dim
    }
    fn dimension_factor(&mut self) -> Type {
        if self.at(K::Int) {
            self.builder.start_node(TYPE);
            let digits = self.bump();
            self.builder.finish_node();
            Type::Named(digits, vec![])
        } else {
            self.ty()
        }
    }
    /// Adjacent tokens of `@scope::name` or the package ID `@scope/name`.
    fn package_name(&mut self) -> String {
        let mut package = self.bump();
        let mut separated = false;
        while self.start() == self.end() {
            match self.kind() {
                K::Lower | K::Minus | K::Slash | K::Int => {
                    separated |= self.at(K::Slash);
                    package.push_str(self.bump_token());
                }
                K::ColonColon
                    if !separated
                        && package.len() > 1
                        && self.nth(1) == K::Lower
                        && self.span().end == self.tokens[self.index(1)].span.start =>
                {
                    separated = true;
                    self.bump_token();
                    package.push('/');
                }
                _ => break,
            }
        }
        package
    }
    /// `pub? use (@scope/name | self | super (:: super)*) (:: segment)* ::
    /// (item (as alias)? | { list });` at `use` (manuscript ch 2.2
    /// `UseDecl`); a `pub` before it has been consumed.
    fn use_item(&mut self, public: bool) {
        let start = self.start();
        self.bump_token();
        let mut supers = 0;
        let package = if self.at(K::At) {
            Some(self.package_name())
        } else if self.at_word(0, "super") {
            self.bump_token();
            supers = 1;
            while self.at(K::ColonColon) && self.at_word(1, "super") {
                self.bump_token();
                self.bump_token();
                supers += 1;
            }
            None
        } else {
            self.bump_token();
            None
        };
        let mut path = vec![];
        let mut names = vec![];
        loop {
            if !self.eat(K::ColonColon) {
                self.error("expected `::` and an imported item");
                break;
            }
            if self.at(K::LBrace) {
                self.bump_token();
                while !self.at(K::RBrace) && !self.at(K::Eof) {
                    let before = self.pos;
                    names.push(self.use_name());
                    if !self.eat(K::Comma) || self.pos == before {
                        break;
                    }
                }
                self.expect(K::RBrace);
                if names.is_empty() {
                    self.error("an import list names at least one item");
                }
                break;
            }
            if (self.at(K::Lower) || self.at_contextual_name()) && self.nth(1) == K::ColonColon {
                path.push(self.bump());
                continue;
            }
            names.push(self.use_name());
            break;
        }
        self.expect(K::Semi);
        self.uses.push(UseDecl {
            package,
            supers,
            path,
            names,
            public,
            span: start..self.end(),
        });
    }
    fn use_name(&mut self) -> UseName {
        let start = self.start();
        let name = if matches!(self.kind(), K::Lower | K::Upper) || self.at_contextual_name() {
            self.bump()
        } else {
            self.error("expected an imported item name");
            "<error>".into()
        };
        let alias = if self.at_word(0, "as") {
            self.bump_token();
            if matches!(self.kind(), K::Lower | K::Upper) || self.at_contextual_name() {
                Some(self.bump())
            } else {
                self.error("expected a name after `as`");
                None
            }
        } else {
            None
        };
        UseName {
            name,
            alias,
            span: start..self.end(),
        }
    }
    fn scoped_item_name(&mut self) -> String {
        if self.at_path_root() {
            self.qualified_path()
        } else {
            self.upper()
        }
    }

    fn trait_ref(&mut self) -> TraitRef {
        let start = self.start();
        let (package, name) = if self.at_path_root() {
            let path = self.qualified_path();
            if path.starts_with('@') {
                match path.split_once("::") {
                    Some((package, name)) => (Some(package.to_owned()), name.to_owned()),
                    None => (None, path),
                }
            } else {
                (None, path)
            }
        } else {
            (None, self.upper())
        };
        let args = self.type_args();
        TraitRef {
            package,
            name,
            args,
            span: start..self.end(),
        }
    }
    /// `where T: Trait[args], U: Other` (the leading `where` is current).
    fn where_clauses(&mut self, predicates: bool) -> Vec<WhereClause> {
        let mut out = vec![];
        self.bump_token();
        loop {
            let start = self.start();
            let (ty, trait_ref) = if predicates
                && !self.at(K::LBracket)
                && !matches!(self.nth(1), K::Colon | K::ColonColon)
                && !(self.at(K::Upper) && self.nth(1) == K::LBracket)
            {
                self.trivia();
                self.builder.start_node(WHERE_PREDICATE_NODE);
                let predicate = Type::part_i_expr(self.restricted());
                let end = self.end().max(start);
                self.builder.finish_node();
                (
                    Type::named(WHERE_PREDICATE),
                    TraitRef {
                        package: None,
                        name: WHERE_PREDICATE.into(),
                        args: vec![predicate],
                        span: start..end,
                    },
                )
            } else {
                let ty = self.ty();
                self.expect(K::Colon);
                (ty, self.trait_ref())
            };
            out.push(WhereClause {
                ty,
                trait_ref,
                span: start..self.end(),
            });
            if !self.eat(K::Comma)
                || self.at(K::LBrace)
                || self.at(K::Semi)
                || (predicates && self.at_word(0, "ensures"))
            {
                break;
            }
        }
        out
    }
    /// `use model Name;` with the given scope.
    fn use_model(&mut self, scope: Span) {
        let start = self.start();
        self.bump_token();
        self.bump_token();
        let model = self.scoped_item_name();
        self.expect(K::Semi);
        self.model_uses.push(ModelUse {
            model,
            span: start..self.end(),
            scope,
        });
    }
    /// `trait Name[params] { type A: mod m; fn sig; }` (at `trait`).
    fn trait_decl(&mut self, start: usize, public: bool) -> TraitDecl {
        self.bump_token();
        let name = self.upper();
        let generics = self.generics();
        for mut b in std::mem::take(&mut self.pending_bounds) {
            if matches!(
                b.trait_ref.name.as_str(),
                MODE_SPEC_TYPE | CLOCK_BOUND_TYPE | GHOST_INDEX_BOUND
            ) {
                b.owner = name.clone();
                self.trait_bounds.push(b);
            } else {
                self.diagnostic(Diagnostic::new(
                    "E0002",
                    "trait parameters take modal or row bounds, not trait bounds",
                    b.span,
                ));
            }
        }
        let old_rows = self.row_names.clone();
        self.row_names
            .extend(generics.iter().filter(|g| g.row).map(|g| g.name.clone()));
        self.expect(K::LBrace);
        let mut assoc = vec![];
        let mut methods = vec![];
        while !self.at(K::RBrace) && !self.at(K::Eof) {
            let before = self.pos;
            if self.at_word(0, "type") {
                let start = self.start();
                self.bump_token();
                let name = self.upper();
                let bound = if self.eat(K::Colon) {
                    if self.at_word(0, LEGACY_USAGE_MARKER) {
                        self.bump_token();
                    }
                    self.mode().unwrap_or_else(|| {
                        self.error("expected modal bound");
                        Mode::Linear
                    })
                } else {
                    Mode::Linear
                };
                self.expect(K::Semi);
                assoc.push(AssocTypeDecl {
                    name,
                    bound,
                    span: start..self.end(),
                });
            } else if self.at(K::Fn) {
                let mark = self.trait_bounds.len();
                methods.push(self.function(true, false));
                self.unsupported_owned(mark);
            } else {
                self.error("expected 'type' or 'fn' in a trait");
            }
            if self.pos == before {
                self.bump_token();
            }
        }
        self.expect(K::RBrace);
        self.row_names = old_rows;
        TraitDecl {
            name,
            public,
            generics,
            assoc,
            methods,
            span: start..self.end(),
        }
    }
    /// `model Name[params]: Trait[args] for Type where ... { ... }` (at `model`).
    fn model_decl(&mut self, start: usize, public: bool) -> Conformance {
        self.bump_token();
        let name = self.upper();
        let generics = self.generics();
        let bounds = std::mem::take(&mut self.pending_bounds);
        let old_rows = self.row_names.clone();
        self.row_names
            .extend(generics.iter().filter(|g| g.row).map(|g| g.name.clone()));
        self.expect(K::Colon);
        let trait_ref = self.trait_ref();
        if self.at_word(0, "for") {
            self.bump_token();
        } else {
            self.error("expected 'for' after the model's trait");
        }
        let c = self.conformance_rest(
            start,
            ConformanceKind::Model { name, public },
            generics,
            bounds,
            trait_ref,
        );
        self.row_names = old_rows;
        c
    }
    /// The self type, `where` clauses and body of an impl or model.
    /// Moves the trait bounds of a type's generic parameters to the module
    /// with the type as their owner.
    fn own_type_bounds(&mut self, name: &str) {
        for mut b in std::mem::take(&mut self.pending_bounds) {
            b.owner = name.to_owned();
            self.trait_bounds.push(b);
        }
    }
    /// Marks the bounds recorded since `mark` as belonging to a trait,
    /// conformance or effect operation (which the frontend rejects).
    fn unsupported_owned(&mut self, mark: usize) {
        for b in &mut self.trait_bounds[mark..] {
            b.owner = format!("$unsupported::{}", b.owner);
        }
    }
    fn conformance_rest(
        &mut self,
        start: usize,
        kind: ConformanceKind,
        generics: Vec<Generic>,
        bounds: Vec<TraitBoundSyntax>,
        trait_ref: TraitRef,
    ) -> Conformance {
        let self_ty = self.ty();
        let mut where_clauses: Vec<WhereClause> = bounds
            .into_iter()
            .map(|b| WhereClause {
                ty: Type::Named(b.param, vec![]),
                trait_ref: b.trait_ref,
                span: b.span,
            })
            .collect();
        if self.at_word(0, "where") {
            where_clauses.extend(self.where_clauses(false));
        }
        self.expect(K::LBrace);
        let mut assoc = vec![];
        let mut methods = vec![];
        while !self.at(K::RBrace) && !self.at(K::Eof) {
            let before = self.pos;
            if self.at_word(0, "type") {
                let start = self.start();
                self.bump_token();
                let name = self.upper();
                self.expect(K::Eq);
                let ty = self.ty();
                self.expect(K::Semi);
                assoc.push(AssocTypeBinding {
                    name,
                    ty,
                    span: start..self.end(),
                });
            } else if self.at_method() {
                let mark = self.trait_bounds.len();
                methods.push(self.method(&generics));
                self.unsupported_owned(mark);
            } else {
                self.error("expected 'type' or 'fn' in an impl or model");
            }
            if self.pos == before {
                self.bump_token();
            }
        }
        self.expect(K::RBrace);
        Conformance {
            kind,
            generics,
            trait_ref,
            self_ty,
            where_clauses,
            assoc,
            methods,
            span: start..self.end(),
        }
    }
    fn type_args(&mut self) -> Vec<Type> {
        let previous = self.depth;
        if !self.enter() {
            return vec![];
        }
        let result = self.type_args_inner();
        self.depth = previous;
        result
    }
    fn type_args_inner(&mut self) -> Vec<Type> {
        let mut args = vec![];
        if self.eat(K::LBracket) {
            while !self.at(K::RBracket) && !self.at(K::Eof) {
                if self.at(K::Eff) && matches!(self.nth(1), K::Lower | K::LBracket) {
                    self.bump_token();
                    let row = if self.at(K::LBracket) {
                        self.effect_row()
                    } else {
                        let first = self.lower();
                        let mut instances = vec![];
                        let tail = self.push_row_tail(&mut instances, first);
                        Effects { instances, tail }
                    };
                    args.push(Type::Row(row));
                } else if self.at(K::Upper) && self.nth(1) == K::Eq {
                    let assoc_name = self.upper();
                    self.bump_token();
                    let bound_ty = self.ty();
                    args.push(Type::Named(
                        ASSOC_EQ_TYPE.into(),
                        vec![Type::named(&assoc_name), bound_ty],
                    ));
                } else if self.at(K::Lower)
                    && !argument_type_name(self.text(0))
                    && !self.at_path_root()
                    && !self.at_dyn_type(0)
                {
                    let label = self.bump();
                    if self.eat(K::Colon) {
                        let name = self.upper();
                        let types = self.type_args();
                        let mut instances = vec![Effect {
                            label: Some(label),
                            name,
                            args: types,
                        }];
                        let tail = if self.eat(K::Pipe) {
                            let first = self.lower();
                            self.push_row_tail(&mut instances, first)
                        } else {
                            None
                        };
                        args.push(Type::Row(Effects { instances, tail }));
                    } else {
                        let mut instances = vec![];
                        let tail = self.push_row_tail(&mut instances, label);
                        args.push(Type::Row(Effects { instances, tail }));
                    }
                } else if self.at(K::At) && self.nth(1) == K::LParen {
                    self.trivia();
                    self.builder.start_node(GHOST_INDEX_ARGUMENT);
                    self.bump_token();
                    self.bump_token();
                    let expr = Type::part_i_expr(self.delimited_expr());
                    self.expect(K::RParen);
                    self.builder.finish_node();
                    args.push(Type::Named(GHOST_INDEX_EXPR.into(), vec![expr]));
                } else if self.at(K::Int) || self.explicit_value_arg() {
                    // A decimal lane count, as in `Vec[u8, 16]` (§14.3). No
                    // identifier can spell an all-digit type name.
                    self.builder.start_node(TYPE);
                    self.eat(K::At);
                    let digits = self.bump();
                    self.builder.finish_node();
                    args.push(Type::Named(digits, vec![]));
                } else {
                    let t = self.ty();
                    if self.eat(K::Pipe) {
                        let first = self.lower();
                        if let Type::Named(name, types) = t {
                            let mut instances = vec![Effect {
                                label: None,
                                name,
                                args: types,
                            }];
                            let tail = self.push_row_tail(&mut instances, first);
                            args.push(Type::Row(Effects { instances, tail }));
                        } else {
                            let mut discarded = vec![];
                            let _ = self.push_row_tail(&mut discarded, first);
                            self.error("an effect row requires an effect name");
                            args.push(t);
                        }
                    } else {
                        args.push(t);
                    }
                }
                if !self.eat(K::Comma) {
                    break;
                }
            }
            self.expect(K::RBracket);
        }
        args
    }
    fn primitive(&self) -> bool {
        vesper_core::numeric::is_scalar_name(&self.source[self.span()])
            && !matches!(&self.source[self.span()], "Unit" | "Never")
    }
    /// A sigilled value atom, distinct from a qualified package type.
    fn explicit_value_arg(&self) -> bool {
        self.at(K::At)
            && matches!(self.nth(1), K::Int | K::Lower | K::Upper)
            && matches!(self.nth(2), K::Comma | K::RBracket)
    }
    fn effects(&mut self) -> Effects {
        if !self.eat(K::Eff) {
            return Effects::default();
        }
        self.effect_row()
    }
    fn push_row_tail(&mut self, instances: &mut Vec<Effect>, first: String) -> Option<String> {
        let mut current = first;
        while self.eat(K::Pipe) {
            let next = self.lower();
            if current != next
                && !instances.iter().any(|e| {
                    e.name == ROW_VAR_EFFECT && e.label.as_deref() == Some(current.as_str())
                })
            {
                instances.push(Effect {
                    label: Some(current),
                    name: ROW_VAR_EFFECT.into(),
                    args: vec![],
                });
            }
            current = next;
        }
        instances.retain(|e| {
            !(e.name == ROW_VAR_EFFECT && e.label.as_deref() == Some(current.as_str()))
        });
        Some(current)
    }
    fn effect_row(&mut self) -> Effects {
        self.expect(K::LBracket);
        let mut out = Effects::default();
        while !self.at(K::RBracket) && !self.at(K::Eof) {
            if self.eat(K::Pipe) {
                let first = self.lower();
                out.tail = self.push_row_tail(&mut out.instances, first);
                break;
            }
            if self.at(K::Lower) && self.nth(1) != K::Colon && !self.at_path_root() {
                let first = self.lower();
                out.tail = self.push_row_tail(&mut out.instances, first);
                break;
            }
            let label = if self.at(K::Lower) && !self.at_path_root() {
                let l = self.lower();
                self.expect(K::Colon);
                Some(l)
            } else {
                None
            };
            // `eff [self::m::E]`: a qualified effect name (ch 11.3).
            let name = if self.at_path_root() {
                self.qualified_path()
            } else {
                self.upper()
            };
            let mut args = self.type_args();
            if self.at(K::At) {
                self.trivia();
                self.builder.start_node(EFFECT_GRADE);
                self.bump_token();
                if self.at_word(0, "exact") {
                    self.bump_token();
                    args.push(Type::named(EXACT_EFFECT_GRADE));
                } else if matches!(self.kind(), K::Le | K::EqEq) {
                    let name = if self.eat(K::Le) {
                        BOUNDED_EFFECT_GRADE
                    } else {
                        self.bump_token();
                        EQUALITY_EFFECT_GRADE
                    };
                    // An unparenthesized `|` ends the grade and starts the row tail.
                    let operand = Type::part_i_expr(self.binary(14));
                    args.push(Type::Named(name.into(), vec![operand]));
                } else {
                    self.error("expected an effect grade after '@'");
                }
                self.builder.finish_node();
            }
            out.instances.push(Effect { label, name, args });
            if !self.eat(K::Comma) && !self.at(K::Pipe) {
                break;
            }
        }
        self.expect(K::RBracket);
        out
    }
    fn statement_anchor(&self) -> bool {
        matches!(self.kind(), K::Let | K::Match | K::Return | K::If)
            || (self.at(K::Handle) && self.handle_starts())
            || (self.at_word(0, "while") && self.core_while())
    }
    fn recover_statement(&mut self) {
        if self.at(K::Semi) {
            self.bump_token();
            return;
        }
        if self.statement_anchor() || matches!(self.kind(), K::RBrace | K::Eof) {
            return;
        }
        let start = self.start();
        self.builder.start_node(ERROR_NODE);
        let mut closing = Vec::new();
        while !self.at(K::Eof) {
            let kind = self.kind();
            if closing.is_empty()
                && (self.statement_anchor() || matches!(kind, K::Semi | K::RBrace))
            {
                break;
            }
            let expected = match kind {
                K::LParen => Some(K::RParen),
                K::LBracket => Some(K::RBracket),
                K::LBrace => Some(K::RBrace),
                _ => None,
            };
            if let Some(expected) = expected {
                if closing.len() >= self.limits.max_depth {
                    self.exhaust(lexer::LexLimitKind::Depth, self.limits.max_depth);
                    break;
                }
                closing.push(expected);
            } else if matches!(kind, K::RParen | K::RBracket | K::RBrace) {
                if closing.last() == Some(&kind) {
                    closing.pop();
                } else if kind == K::RBrace {
                    // A mismatched function closer is a boundary, never a guessed inner anchor.
                    break;
                }
            }
            self.bump_token();
        }
        let end = self.end();
        self.builder.finish_node();
        if start < end {
            self.site(start..end, crate::recovery::SiteKind::Unexpected, None);
        }
        if self.at(K::Semi) {
            self.bump_token();
        }
    }
    fn block(&mut self) -> Expr {
        let previous = self.depth;
        if !self.enter() {
            return self.placeholder_expr();
        }
        let result = self.block_inner();
        self.depth = previous;
        self.record_expr(result)
    }
    fn block_inner(&mut self) -> Expr {
        if self.editor {
            self.trivia();
            self.builder.start_node(BLOCK);
        }
        let outer_values = self.bound_values.mark();
        let start = self.start();
        self.expect(K::LBrace);
        let mut statements = vec![];
        let mut tail = None;
        while !self.at(K::RBrace) && !self.at(K::Eof) {
            let before = self.pos;
            if self.at_word(0, "use") && self.at_word(1, "model") {
                // The scope is completed when the block closes.
                self.use_model(start..start);
                continue;
            }
            if self.surface && self.at_sugar_phrase() {
                let phrase = self.sugar_phrase(SUGAR_STMT);
                if self.template_scopes {
                    statements.push(Statement::Expr(phrase));
                }
                continue;
            }
            let let_keyword = self.span();
            if self.eat(K::Let) {
                let ghost = self.at_zero(0)
                    || self.at_word(0, "ghost")
                        && matches!(
                            self.nth(1),
                            K::Lower
                                | K::Upper
                                | K::LParen
                                | K::LBracket
                                | K::Int
                                | K::SuffixedInt
                                | K::Character
                                | K::Byte
                                | K::True
                                | K::False
                                | K::Minus
                        );
                if ghost {
                    self.trivia();
                    self.builder.start_node(GHOST_LET_MODIFIER);
                    self.bump_ghost();
                    self.builder.finish_node();
                }
                // `let mut` (manuscript `LetStmt`); `mut` is a contextual word.
                let mutable = self.at_word(0, "mut") && self.nth(1) != K::Colon;
                if mutable {
                    self.bump_token();
                }
                let pat = self.pattern();
                let ty = if self.eat(K::Colon) {
                    self.ty()
                } else {
                    Type::Infer
                };
                let value = if mutable
                    && !ghost
                    && self.at(K::Semi)
                    && ty != Type::Infer
                    && matches!(pat.kind, PatternKind::Bind(_))
                {
                    // No source value exists. Keep a distinct span for the storage
                    // operation and its unit operand for Place IR typing.
                    self.record_expr(Expr {
                        kind: ExprKind::Unary(
                            OUT_STORAGE.into(),
                            Box::new(Expr {
                                kind: ExprKind::Tuple(Vec::new()),
                                span: let_keyword.clone(),
                            }),
                        ),
                        span: self.span(),
                    })
                } else {
                    self.expect(K::Eq);
                    self.expr()
                };
                let value = if ghost {
                    self.record_expr(Expr {
                        span: value.span.clone(),
                        kind: ExprKind::Unary(GHOST_LET_OPERATOR.into(), Box::new(value)),
                    })
                } else {
                    value
                };
                let else_keyword = self.span();
                let failure = self.eat(K::Else).then(|| self.block());
                let missing_semi = self.editor && !self.at(K::Semi);
                self.expect(K::Semi);
                if missing_semi {
                    self.recover_statement();
                }
                self.bind_generator_local(&pat, &ty, &value, mutable);
                let (pat, ty, value) = if let Some(failure) = failure {
                    self.let_else(pat, ty, value, failure, let_keyword, else_keyword)
                } else {
                    (pat, ty, value)
                };
                statements.push(Statement::Let {
                    pat,
                    ty,
                    value,
                    mutable,
                });
            } else {
                let diagnostics_before = self.diagnostics.len();
                let scoped_model = self.scoped_model_starts();
                let e = self.expr();
                if self.eat(K::Semi) {
                    statements.push(Statement::Expr(e));
                } else if (scoped_model
                    || matches!(
                        e.kind,
                        ExprKind::Loop(_)
                            | ExprKind::For { .. }
                            | ExprKind::If { .. }
                            | ExprKind::Match { .. }
                            | ExprKind::Handle { .. }
                    ))
                    && self.source[..e.span.end.min(self.source.len())].ends_with('}')
                    && !matches!(self.kind(), K::RBrace | K::Eof)
                {
                    // A block-like statement ending in `}` needs no `;` before
                    // the next statement (manuscript `Stmt`).
                    statements.push(Statement::Expr(e));
                } else if self.editor
                    && !matches!(self.kind(), K::RBrace | K::Eof)
                    && (self.diagnostics.len() > diagnostics_before || self.statement_anchor())
                {
                    if self.diagnostics.len() == diagnostics_before {
                        self.error("expected ';' before following statement");
                    }
                    self.recover_statement();
                    statements.push(Statement::Expr(e));
                } else {
                    tail = Some(Box::new(e));
                    break;
                }
            }
            if before == self.pos {
                self.bump_token();
            }
        }
        self.expect(K::RBrace);
        self.bound_values.restore(outer_values);
        let span = start..self.end();
        for u in &mut self.model_uses {
            if u.scope == (start..start) {
                u.scope = span.clone();
            }
        }
        if self.editor {
            self.builder.finish_node();
        }
        Expr {
            kind: ExprKind::Block { statements, tail },
            span,
        }
    }
    /// Extract the successful bindings as a tuple. The enclosing let still
    /// owns their lifetimes and handles shadowing exactly like any other let.
    fn let_else(
        &mut self,
        pat: Pattern,
        ty: Type,
        value: Expr,
        failure: Expr,
        let_keyword: Span,
        else_keyword: Span,
    ) -> (Pattern, Type, Expr) {
        let mut binders = vec![];
        let_else_binders(&pat, &mut binders);
        let success_values = binders
            .iter()
            .map(|p| {
                let PatternKind::Bind(name) = &p.kind else {
                    unreachable!()
                };
                Expr {
                    kind: ExprKind::Name(name.clone()),
                    span: p.span.clone(),
                }
            })
            .collect();
        let success = self.record_expr(Expr {
            kind: ExprKind::Tuple(success_values),
            span: let_keyword.clone(),
        });
        let outer_pat = Pattern {
            integer_kind: None,
            float_kind: None,
            span: pat.span.clone(),
            kind: PatternKind::Tuple(binders),
        };

        let value = if ty == Type::Infer {
            value
        } else {
            let span = let_keyword.end..value.span.end;
            let point = let_keyword.end..let_keyword.end;
            let name = "$let_else_value".to_string();
            self.record_expr(Expr {
                kind: ExprKind::Block {
                    statements: vec![Statement::Let {
                        pat: Pattern {
                            integer_kind: None,
                            float_kind: None,
                            span: point.clone(),
                            kind: PatternKind::Bind(name.clone()),
                        },
                        ty,
                        value,
                        mutable: false,
                    }],
                    tail: Some(Box::new(Expr {
                        kind: ExprKind::Name(name),
                        span: point,
                    })),
                },
                span,
            })
        };

        let wildcard = Pattern {
            integer_kind: None,
            float_kind: None,
            kind: PatternKind::Wild,
            span: else_keyword.clone(),
        };
        let end = failure.span.end;
        let point = end..end;
        let name = "$let_else_never".to_string();
        // Binding the failure to Never requires it to leave this branch.
        let fallback = self.record_expr(Expr {
            kind: ExprKind::Block {
                statements: vec![Statement::Let {
                    pat: Pattern {
                        integer_kind: None,
                        float_kind: None,
                        span: point.clone(),
                        kind: PatternKind::Bind(name.clone()),
                    },
                    ty: Type::named("Never"),
                    value: failure,
                    mutable: false,
                }],
                tail: Some(Box::new(Expr {
                    kind: ExprKind::Name(name),
                    span: point,
                })),
            },
            span: else_keyword.start..end,
        });
        let desugared = self.record_expr(Expr {
            kind: ExprKind::Match {
                value: Box::new(value),
                arms: vec![(pat, success), (wildcard, fallback)],
            },
            span: let_keyword.start..end,
        });
        (outer_pat, Type::Infer, desugared)
    }

    fn expr(&mut self) -> Expr {
        let previous = self.depth;
        if !self.enter() {
            return self.placeholder_expr();
        }
        let result = self.expr_inner();
        self.depth = previous;
        self.record_expr(result)
    }
    fn expr_inner(&mut self) -> Expr {
        self.builder.start_node(EXPR);
        let e = match self.kind() {
            K::Handle if self.handle_starts() => {
                let outer = self.generator_suspensions.take();
                let body = self.handle();
                self.generator_suspensions = outer;
                body
            }
            K::With if self.scoped_model_starts() => self.scoped_model(),
            K::Lower
                if self.at_word(0, "region")
                    && self.nth(1) == K::Lower
                    && matches!(self.nth(2), K::LBrace | K::LParen) =>
            {
                self.region()
            }
            K::Match => self.match_expr(),
            K::If => self.if_expr(),
            K::Lower if self.at_word(0, "loop") && self.nth(1) == K::LBrace => self.loop_expr(),
            K::Lower if self.at_word(0, "while") && self.core_while() => self.while_expr(),
            K::Lower if self.at_word(0, "for") && self.for_header() => self.for_expr(),
            K::Lower if self.at_word(0, "break") && !self.bound_values.contains("break") => {
                self.jump_expr(false)
            }
            K::Lower if self.at_continue() => self.continue_expr(),
            K::Lower if self.at_yield() => self.yield_expr(),
            K::Return => self.jump_expr(true),
            K::Pipe | K::Or => self.closure(),
            _ if self.surface && self.at_sugar_phrase() => self.sugar_phrase(SUGAR_EXPR),
            _ => self.binary(0),
        };
        self.builder.finish_node();
        e
    }
    fn scoped_model_starts(&self) -> bool {
        self.at(K::With) && self.at_word(1, "model")
    }

    fn scoped_model(&mut self) -> Expr {
        let start = self.start();
        self.bump_token();
        self.bump_token();
        let model = self.scoped_item_name();
        let body_start = self.start();
        self.model_uses.push(ModelUse {
            model,
            span: start..self.end(),
            scope: body_start..body_start,
        });
        let mut body = self.block();
        body.span.start = start;
        body
    }

    /// `loop { body }` (manuscript `LoopExpr`).
    fn loop_expr(&mut self) -> Expr {
        let start = self.start();
        self.bump_token();
        let body = Box::new(self.block());
        Expr {
            kind: ExprKind::Loop(body),
            span: start..self.end(),
        }
    }

    /// Whether `while` starts a core `while` loop: its header runs to a `{`
    /// with no head word after a complete operand. A word there continues a
    /// clause sugar such as std/verify's
    /// `while c invariant phi decreases d { ... }`, which parses as a phrase.
    fn core_while(&self) -> bool {
        let mut depth = 0usize;
        let mut after_operand = false;
        let header = self.tokens[self.pos..]
            .iter()
            .filter(|t| !t.kind.trivia())
            .skip(1);
        for token in header {
            match token.kind {
                K::Eof => return true,
                K::LBrace if depth == 0 => return true,
                K::LParen | K::LBracket | K::LBrace => depth += 1,
                K::RParen | K::RBracket | K::RBrace => depth = depth.saturating_sub(1),
                K::Lower if depth == 0 && after_operand => return false,
                _ => {}
            }
            after_operand = matches!(
                token.kind,
                K::Lower
                    | K::Upper
                    | K::Int
                    | K::Float
                    | K::SuffixedInt
                    | K::SuffixedFloat
                    | K::String
                    | K::ByteString
                    | K::Character
                    | K::Byte
                    | K::True
                    | K::False
                    | K::SelfKw
                    | K::RParen
                    | K::RBracket
            );
        }
        true
    }

    fn while_expr(&mut self) -> Expr {
        let start = self.start();
        self.bump_token();
        let keyword = start..self.end();
        let (pattern, mutable) = self.condition_pattern();
        let condition = Box::new(self.restricted());
        let then = self.condition_block(pattern.as_ref(), mutable);
        let end = self.end();
        let span = condition.span.start..end;
        let exit = Box::new(Expr {
            kind: ExprKind::Break(None),
            span: keyword.clone(),
        });
        let guard = Self::conditional(pattern, condition, then, Some(exit), keyword, span);
        Expr {
            kind: ExprKind::Loop(Box::new(guard)),
            span: start..end,
        }
    }
    /// Whether `for` starts a `ForExpr` (`for Pat in`), not a value named `for`.
    fn for_header(&self) -> bool {
        !self.bound_values.contains("for")
            && (matches!(
                self.nth(1),
                K::Lower | K::Upper | K::LParen | K::Int | K::True | K::False
            ) || contextual_kind(self.nth(1)))
    }
    /// `for pat in start..end { body }` (manuscript `ForExpr`). The iterable
    /// is any restricted expression; `a..b` and `a..=b` build a range.
    fn for_expr(&mut self) -> Expr {
        let start = self.start();
        self.bump_token();
        let pat = self.pattern();
        self.expect(K::In);
        if self.at(K::Inout) {
            let mode = self.span();
            self.bump_token();
            return self.for_stream_inout(start, pat, mode);
        }
        let old = self.no_struct;
        self.no_struct = true;
        let first = self.binary(3);
        let iter = if matches!(self.kind(), K::DotDot | K::DotDotEq) {
            let inclusive = self.at(K::DotDotEq);
            self.bump_token();
            let end = self.binary(3);
            let span = first.span.start..end.span.end;
            self.record_expr(Expr {
                kind: ExprKind::Range {
                    start: Box::new(first),
                    end: Box::new(end),
                    inclusive,
                },
                span,
            })
        } else {
            first
        };
        self.no_struct = old;
        let outer_values = self.bound_values.mark();
        pattern_bindings(&pat, &mut self.bound_values);
        let body = Box::new(self.block());
        self.bound_values.restore(outer_values);
        Expr {
            kind: ExprKind::For {
                pat,
                iter: Box::new(iter),
                body,
            },
            span: start..self.end(),
        }
    }

    /// Lower a borrowed stream loop to an ordinary loop and a match on the
    /// result of `(inout place).next()`. The match must cover every payload.
    fn for_stream_inout(&mut self, start: usize, pat: Pattern, mode: Span) -> Expr {
        const NEXT_METHOD: &str = "next";

        let old = std::mem::replace(&mut self.no_struct, true);
        let place = self.postfix(false);
        self.no_struct = old;
        let mut root = &place;
        while let ExprKind::Field(base, _) = &root.kind {
            root = base;
        }
        if !matches!(root.kind, ExprKind::Name(_)) {
            self.diagnostic(Diagnostic::new(
                "E0002",
                "expected a name or field path after 'for … in inout'",
                place.span.clone(),
            ));
        }

        let body = *self.condition_block(Some(&pat), vec![]);
        let span = start..body.span.end;
        let at = mode.start..mode.start;
        let (some, none) = option_pattern_pair(pat, &at);
        let receiver_span = mode.start..place.span.end;
        let receiver = self.record_expr(Expr {
            kind: ExprKind::Unary(Pass::Inout.receiver_marker().into(), Box::new(place)),
            span: receiver_span.clone(),
        });
        let callee = self.record_expr(Expr {
            kind: ExprKind::Field(Box::new(receiver), NEXT_METHOD.into()),
            span: receiver_span.end..receiver_span.end,
        });
        let next = self.record_expr(Expr {
            kind: ExprKind::Call {
                callee: Box::new(callee),
                types: vec![],
                args: vec![],
            },
            span: receiver_span.clone(),
        });
        let exhausted = Expr {
            kind: ExprKind::Break(None),
            span: at,
        };
        let dispatch = self.record_expr(Expr {
            kind: ExprKind::Match {
                value: Box::new(next),
                arms: vec![(some, body), (none, exhausted)],
            },
            span: receiver_span.start..span.end,
        });
        Expr {
            kind: ExprKind::Loop(Box::new(dispatch)),
            span,
        }
    }
    /// `return value?` or `break value?` (manuscript `ReturnExpr`, `BreakExpr`).
    fn jump_expr(&mut self, ret: bool) -> Expr {
        let start = self.start();
        self.bump_token();
        let value = if matches!(
            self.kind(),
            K::Semi | K::RBrace | K::RParen | K::RBracket | K::Comma | K::Eof
        ) {
            None
        } else {
            Some(Box::new(self.expr()))
        };
        let value = if ret && self.generator_suspensions.is_some() {
            if let Some(value) = value {
                self.diagnostic(Diagnostic::new(
                    "E0220",
                    "a generator can only return without a value. Use `yield` to produce an item.",
                    value.span,
                ));
            }
            Some(Box::new(generators::none(start..start)))
        } else {
            value
        };
        Expr {
            kind: if ret {
                ExprKind::Return(value)
            } else {
                ExprKind::Break(value)
            },
            span: start..self.end(),
        }
    }
    /// Whether the parser is at `continue` (manuscript `ContinueExpr`): a
    /// contextual word, like `break`, that stays an ordinary name where a
    /// binding or item of that name is in scope or a value follows it.
    fn at_continue(&self) -> bool {
        self.at_word(0, "continue")
            && !self.bound_values.contains("continue")
            && matches!(
                self.nth(1),
                K::Semi | K::RBrace | K::RParen | K::RBracket | K::Comma | K::Eof
            )
    }
    /// `continue` (manuscript `ContinueExpr`).
    fn continue_expr(&mut self) -> Expr {
        let start = self.start();
        self.bump_token();
        Expr {
            kind: ExprKind::Continue,
            span: start..self.end(),
        }
    }
    fn restricted(&mut self) -> Expr {
        let old = self.no_struct;
        self.no_struct = true;
        let e = self.expr();
        self.no_struct = old;
        e
    }
    fn if_expr(&mut self) -> Expr {
        let previous = self.depth;
        if !self.enter() {
            return self.placeholder_expr();
        }
        let result = self.if_expr_inner();
        self.depth = previous;
        self.record_expr(result)
    }
    fn if_expr_inner(&mut self) -> Expr {
        let start = self.start();
        self.expect(K::If);
        let keyword = start..self.end();
        let (pattern, mutable) = self.condition_pattern();
        let condition = Box::new(self.restricted());
        let then = self.condition_block(pattern.as_ref(), mutable);
        let otherwise = if self.eat(K::Else) {
            Some(Box::new(if self.at(K::If) {
                self.if_expr()
            } else {
                self.block()
            }))
        } else {
            None
        };
        Self::conditional(
            pattern,
            condition,
            then,
            otherwise,
            keyword,
            start..self.end(),
        )
    }

    fn condition_pattern(&mut self) -> (Option<Pattern>, Vec<ConditionalBinding>) {
        if self.eat(K::Let) {
            let previous = self.conditional_bindings.replace(vec![]);
            let pattern = self.pattern();
            let bindings =
                std::mem::replace(&mut self.conditional_bindings, previous).unwrap_or_default();
            self.expect(K::Eq);
            (Some(pattern), bindings)
        } else {
            (None, vec![])
        }
    }

    fn condition_block(
        &mut self,
        pattern: Option<&Pattern>,
        mutable: Vec<ConditionalBinding>,
    ) -> Box<Expr> {
        let outer = self.bound_values.mark();
        if let Some(pattern) = pattern {
            pattern_bindings(pattern, &mut self.bound_values);
        }
        for binding in &mutable {
            self.bound_values.insert(binding.name.clone());
        }
        let mut block = self.block();
        self.bound_values.restore(outer);
        if let ExprKind::Block { statements, .. } = &mut block.kind
            && !mutable.is_empty()
        {
            statements.splice(
                0..0,
                mutable.into_iter().map(|binding| Statement::Let {
                    pat: Pattern {
                        kind: PatternKind::Bind(binding.name),
                        integer_kind: None,
                        float_kind: None,
                        span: binding.span.clone(),
                    },
                    ty: Type::Infer,
                    value: Expr {
                        kind: ExprKind::Name(binding.temporary),
                        span: binding.span,
                    },
                    mutable: true,
                }),
            );
            block = self.record_expr(block);
        }
        Box::new(block)
    }

    fn conditional(
        pattern: Option<Pattern>,
        condition: Box<Expr>,
        then: Box<Expr>,
        otherwise: Option<Box<Expr>>,
        keyword: Span,
        span: Span,
    ) -> Expr {
        let kind = if let Some(pattern) = pattern {
            let fallback = otherwise.map(|e| *e).unwrap_or_else(|| Expr {
                kind: ExprKind::Tuple(vec![]),
                span: keyword.end..keyword.end,
            });
            let wild = Pattern {
                integer_kind: None,
                float_kind: None,
                kind: PatternKind::Wild,
                span: keyword,
            };
            ExprKind::Match {
                value: condition,
                arms: vec![(pattern, *then), (wild, fallback)],
            }
        } else {
            ExprKind::If {
                condition,
                then,
                otherwise,
            }
        };
        Expr { kind, span }
    }
    fn match_expr(&mut self) -> Expr {
        let start = self.start();
        self.expect(K::Match);
        let value = Box::new(self.restricted());
        self.expect(K::LBrace);
        let mut arms = vec![];
        while !self.at(K::RBrace) && !self.at(K::Eof) {
            let before = self.pos;
            let previous = std::mem::replace(&mut self.allow_or_pattern, true);
            let pat = self.pattern();
            self.allow_or_pattern = previous;
            let outer_values = self.bound_values.mark();
            pattern_bindings(&pat, &mut self.bound_values);
            let guard = self.eat(K::If).then(|| self.restricted());
            self.expect(K::FatArrow);
            let body = self.expr();
            let block_body = matches!(body.kind, ExprKind::Block { .. });
            let body = match guard {
                Some(condition) => {
                    let span = condition.span.start..body.span.end;
                    let fallback = Expr {
                        kind: ExprKind::Tuple(vec![]),
                        span: span.start..span.start,
                    };
                    Expr {
                        kind: ExprKind::If {
                            condition: Box::new(condition),
                            then: Box::new(body),
                            otherwise: Some(Box::new(fallback)),
                        },
                        span,
                    }
                }
                None => body,
            };
            self.bound_values.restore(outer_values);
            arms.push((pat, body));
            if !self.eat(K::Comma) && !self.at(K::RBrace) && !(block_body && self.pos > before) {
                self.error("expected ',' between match arms");
                break;
            }
        }
        self.expect(K::RBrace);
        Expr {
            kind: ExprKind::Match { value, arms },
            span: start..self.end(),
        }
    }
    fn closure(&mut self) -> Expr {
        let start = self.start();
        let params = if self.eat(K::Or) {
            vec![]
        } else {
            self.expect(K::Pipe);
            let p = self.params(K::Pipe);
            self.expect(K::Pipe);
            p
        };
        let modes = self
            .extended_mode_spec(K::At)
            .then(|| self.read_mode_mask());
        let mode = if let Some(bits) = modes {
            Self::usage_mode_from_mask(bits)
        } else if self.eat(K::At) {
            self.mode()
        } else {
            None
        };
        let has_return_type = self.eat(K::Arrow);
        let result = if has_return_type {
            self.ty()
        } else {
            Type::Infer
        };
        // After a closure head `eff [` opens an effect row; a body that
        // starts with any other use of the name `eff` is an expression.
        let infer_effects = !(self.at(K::Eff) && self.nth(1) == K::LBracket);
        let effects = if infer_effects {
            Effects::default()
        } else {
            self.effects()
        };
        let outer_values = self.bound_values.mark();
        self.bind_generator_parameters(&params);
        let outer_generator = self.generator_suspensions.take();
        let body = Box::new(if has_return_type {
            self.block()
        } else {
            self.expr()
        });
        self.generator_suspensions = outer_generator;
        self.bound_values.restore(outer_values);
        let closure = Expr {
            kind: ExprKind::Closure {
                params,
                mode,
                result,
                effects,
                infer_effects,
                body,
            },
            span: start..self.end(),
        };
        if let Some(modes) = modes {
            let span = closure.span.clone();
            let closure = self.record_expr(closure);
            Expr {
                kind: ExprKind::Binary(
                    MODE_SPEC_TYPE.into(),
                    Box::new(closure),
                    Box::new(Expr {
                        kind: ExprKind::Literal(Literal::Int(modes)),
                        span: start..start,
                    }),
                ),
                span,
            }
        } else {
            closure
        }
    }
    fn handler_head(&mut self) -> (usize, Effect, Option<(Pattern, Box<Expr>)>) {
        let start = self.start();
        let label = if (self.at(K::Lower) || self.at_contextual_name()) && self.nth(1) == K::Colon {
            let name = self.lower();
            self.expect(K::Colon);
            Some(name)
        } else {
            None
        };
        let name = if self.at_path_root() {
            self.qualified_path()
        } else {
            self.upper()
        };
        let args = self.type_args();
        let state = if self.eat(K::State) {
            let p = self.pattern();
            self.expect(K::Eq);
            let outer = self.before_handler_in;
            self.before_handler_in = self.surface;
            let value = self.expr();
            self.before_handler_in = outer;
            Some((p, Box::new(value)))
        } else {
            None
        };
        (start, Effect { label, name, args }, state)
    }

    fn handle(&mut self) -> Expr {
        let start = self.start();
        self.expect(K::Handle);
        let depth = self.depth;
        let mut heads = vec![self.handler_head()];
        while self.eat(K::Comma) {
            if !self.enter() {
                self.depth = depth;
                return self.placeholder_expr();
            }
            heads.push(self.handler_head());
        }
        self.expect(K::In);
        let mut body = Box::new(self.block());
        self.expect(K::With);
        self.expect(K::LBrace);
        let ret = if self.eat(K::Return) {
            let pat = self.pattern();
            self.expect(K::FatArrow);
            let outer_values = self.bound_values.mark();
            pattern_bindings(&pat, &mut self.bound_values);
            let ret = Clause {
                name: "return".into(),
                pats: vec![pat],
                body: self.expr(),
            };
            self.bound_values.restore(outer_values);
            self.eat(K::Comma);
            ret
        } else {
            Clause::identity_handler_return(
                "$handler_return".into(),
                body.span.end,
                heads.last().is_some_and(|(_, _, state)| state.is_some()),
            )
        };
        let mut ops = vec![];
        while !self.at(K::RBrace) && !self.at(K::Eof) {
            let name = if self.at_path_root() {
                self.qualified_path()
            } else if (self.at(K::Upper) || self.at_contextual_name())
                && self.nth(1) == K::ColonColon
            {
                let owner = self.bump();
                self.expect(K::ColonColon);
                format!("{owner}::{}", self.lower())
            } else {
                self.lower()
            };
            let name = if let Some((selector, op)) = name.rsplit_once("::") {
                let mut matching = heads.iter().enumerate().filter(|(_, (_, head, _))| {
                    head.label.as_deref() == Some(selector) || head.name == selector
                });
                let first = matching.next();
                if first.is_none() || matching.next().is_some() {
                    self.error("handler clause qualifier must name exactly one head");
                }
                let index = first.map_or(0, |(index, _)| index);
                format!("{HANDLER_SELECTION}{index}::{op}")
            } else {
                name
            };
            self.expect(K::LParen);
            let pats = self.pattern_list(K::RParen);
            self.expect(K::RParen);
            self.expect(K::FatArrow);
            let outer_values = self.bound_values.mark();
            for p in &pats {
                pattern_bindings(p, &mut self.bound_values);
            }
            let body = self.expr();
            self.bound_values.restore(outer_values);
            ops.push(Clause { name, pats, body });
            self.eat(K::Comma);
        }
        self.expect(K::RBrace);
        let end = self.end();
        self.depth = depth;
        for (head_start, effect, state) in heads.drain(1..).rev() {
            let mut identity = Clause::identity_handler_return(
                "$handler_return".into(),
                head_start.saturating_add(1),
                state.is_some(),
            );
            identity.name = HANDLER_HEAD.into();
            body = Box::new(self.record_expr(Expr {
                kind: ExprKind::Handle {
                    effect,
                    state,
                    body,
                    ret: Box::new(identity),
                    ops: vec![],
                },
                span: head_start..end,
            }));
        }
        let (_, effect, state) = heads.pop().expect("one handler head");
        Expr {
            kind: ExprKind::Handle {
                effect,
                state,
                body,
                ret: Box::new(ret),
                ops,
            },
            span: start..end,
        }
    }

    /// `region r { body }` or `region r(cap = capacity) { body }` (design §15.2):
    /// a lexical region capability `r`, encoded as a handler of the built-in
    /// [`REGION_EFFECT`] with a reserved return binder and no clauses.
    fn region(&mut self) -> Expr {
        let start = self.start();
        self.bump_token();
        let label = self.lower();
        let mut marker = REGION_MARKER.to_owned();
        if self.eat(K::LParen) {
            if self.at_word(0, "cap") {
                self.bump_token();
                self.expect(K::Eq);
            }
            let capacity = if self.at(K::Int) {
                match self.literal() {
                    Some(Literal::Int(n)) if n > 0 && n <= MAX_REGION_CAPACITY as i128 => n,
                    _ => {
                        self.error("region capacity must be between 1 byte and 1 GiB");
                        1
                    }
                }
            } else {
                self.error("expected an integer region capacity in bytes");
                1
            };
            self.expect(K::RParen);
            marker = format!("{REGION_MARKER}:{capacity}");
        }
        let body = Box::new(self.block());
        let span = start..self.end();
        let ret = Box::new(Clause::identity_handler_return(
            marker,
            body.span.end,
            false,
        ));
        Expr {
            kind: ExprKind::Handle {
                effect: Effect {
                    label: Some(label),
                    name: REGION_EFFECT.into(),
                    args: vec![],
                },
                state: None,
                body,
                ret,
                ops: vec![],
            },
            span,
        }
    }
    fn binary(&mut self, min: u8) -> Expr {
        self.binary_operand(min, false)
    }
    fn binary_operand(&mut self, min: u8, pipeline_rhs: bool) -> Expr {
        let previous = self.depth;
        if !self.enter() {
            return self.placeholder_expr();
        }
        let result = self.binary_inner(min, pipeline_rhs);
        self.depth = previous;
        self.record_expr(result)
    }
    fn binary_inner(&mut self, min: u8, pipeline_rhs: bool) -> Expr {
        const CAST_PRECEDENCE: u8 = 23;
        let checkpoint = self.builder.checkpoint();
        let mut lhs = if matches!(self.kind(), K::Minus | K::Bang | K::Tilde | K::Star) {
            let start = self.start();
            let op = self.bump_token();
            let suffixed_integer = (op == "-" && self.at(K::SuffixedInt)).then(|| {
                let span = self.span();
                let kind = lexer::integer_suffix(self.text(0)).map(|(_, kind)| kind);
                (span, kind)
            });
            let unsuffixed_integer = (op == "-" && self.at(K::Int)).then(|| self.span());
            let prev_deferred = if let Some((ref span, _)) = suffixed_integer {
                self.deferred_suffixed_int.replace((span.clone(), None))
            } else {
                None
            };
            let v = self.binary(24);
            let deferred_entry = if suffixed_integer.is_some() {
                let current = self.deferred_suffixed_int.take();
                self.deferred_suffixed_int = prev_deferred;
                current.and_then(|(_, slot)| slot)
            } else {
                None
            };
            let kind = if op == "-" {
                match v.kind {
                    ExprKind::Unary(conversion, mut literal)
                        if suffixed_integer
                            .as_ref()
                            .is_some_and(|(span, _)| span == &v.span) =>
                    {
                        let mut reported_wide_overflow = false;
                        literal.kind = ExprKind::Literal(match literal.kind {
                            ExprKind::Literal(Literal::Int(n)) => Literal::Int(-n),
                            ExprKind::Literal(Literal::WideInt(n)) if n == WIDE_NEG_MIN => {
                                Literal::Int(i128::MIN)
                            }
                            ExprKind::Literal(Literal::WideInt(_)) => {
                                self.error(NEGATED_I128_OVERFLOW_MESSAGE);
                                reported_wide_overflow = true;
                                Literal::Int(0)
                            }
                            _ => unreachable!("a suffixed integer contains an integer literal"),
                        });
                        if !reported_wide_overflow
                            && let Some((_, Some(kind))) = suffixed_integer
                            && let ExprKind::Literal(ref negated) = literal.kind
                            && !suffixed_int_fits(kind, negated)
                        {
                            self.error(format!(
                                "integer literal outside the range of {}",
                                kind.name()
                            ));
                        }
                        ExprKind::Unary(conversion, literal)
                    }
                    // `i128::MIN` has no negation: `- -170..728` stays a
                    // unary minus (and overflows when checked).
                    ExprKind::Literal(Literal::Int(n)) if n != i128::MIN => {
                        ExprKind::Literal(Literal::Int(-n))
                    }
                    // `-170141183460469231731687303715884105728` is `i128::MIN`.
                    ExprKind::Literal(Literal::WideInt(n)) if n == WIDE_NEG_MIN => {
                        ExprKind::Literal(Literal::Int(i128::MIN))
                    }
                    ExprKind::Literal(Literal::WideInt(_))
                        if unsuffixed_integer.as_ref() == Some(&v.span) =>
                    {
                        self.error(NEGATED_I128_OVERFLOW_MESSAGE);
                        ExprKind::Literal(Literal::Int(0))
                    }
                    kind => {
                        if let Some((kind, lit)) = deferred_entry
                            && !suffixed_int_fits(kind, &lit)
                        {
                            self.error(format!(
                                "integer literal outside the range of {}",
                                kind.name()
                            ));
                        }
                        ExprKind::Unary(op.into(), Box::new(Expr { kind, span: v.span }))
                    }
                }
            } else {
                ExprKind::Unary(op.into(), Box::new(v))
            };
            Expr {
                kind,
                span: start..self.end(),
            }
        } else {
            self.postfix(pipeline_rhs)
        };
        loop {
            let cast = match self.kind() {
                K::CastWiden => Some(vesper_core::numeric::Conversion::Widen),
                K::CastWrap => Some(vesper_core::numeric::Conversion::Wrapping),
                K::CastCheck => Some(vesper_core::numeric::Conversion::Narrow),
                K::CastSaturating => Some(vesper_core::numeric::Conversion::Saturating),
                _ => None,
            };
            let custom = self.surface_operator();
            let operator = custom
                .map(|(level, _)| (level, false))
                .or_else(|| cast.map(|_| (CAST_PRECEDENCE, false)))
                .or_else(|| sugar_ops::core_operator(self.kind()));
            let Some((prec, right)) = operator.filter(|(level, _)| *level >= min) else {
                break;
            };
            if self.expr_height(&lhs) >= self.limits.max_depth {
                self.exhaust(lexer::LexLimitKind::Depth, self.limits.max_depth);
                break;
            }
            if !self.enter() {
                break;
            }
            if let Some(conversion) = cast {
                self.bump_token();
                let target = self.text(0);
                let valid = vesper_core::numeric::IntegerKind::from_name(target).is_some()
                    || conversion == vesper_core::numeric::Conversion::Widen
                        && vesper_core::numeric::FloatKind::from_name(target).is_some();
                let op = if valid {
                    format!("{}{}", conversion.prefix(), self.bump_token())
                } else {
                    self.error("expected a numeric cast target type");
                    if matches!(self.kind(), K::Lower | K::Upper) {
                        self.bump_token();
                    }
                    conversion.name(vesper_core::numeric::IntegerKind::I64)
                };
                let span = lhs.span.start..self.end();
                lhs = self.record_expr(Expr {
                    kind: ExprKind::Unary(op, Box::new(lhs)),
                    span,
                });
                continue;
            }
            let option_operator = matches!(self.kind(), K::Coalesce | K::RequireSome);
            let operator_span = self.span();
            let wrapping_update = custom.is_none() && wrapping_update_operator(self.kind());
            let simple_place = wrapping_update && self.wrapping_place(lhs.span.start);
            if wrapping_update && !simple_place {
                self.error(WRAPPING_UPDATE_PLACE);
            }
            let op = if let Some((_, end)) = custom {
                self.consume_sugar_operator(end)
            } else {
                self.bump_token()
            };
            let rhs = if right {
                self.expr()
            } else if option_operator {
                self.binary_operand(prec, false)
            } else {
                self.binary_operand(prec + 1, custom.is_some() && prec == 3)
            };
            let span = lhs.span.start..rhs.span.end;
            let kind = if simple_place {
                self.wrapping_update(op, lhs, rhs)
            } else if right {
                self.assignment(op.into(), lhs, rhs, operator_span)
            } else if option_operator {
                option_fallback(lhs, rhs, operator_span, op == "!?")
            } else {
                ExprKind::Binary(op.into(), Box::new(lhs), Box::new(rhs))
            };
            if let Some((level, _)) = custom {
                self.builder
                    .start_node_at(checkpoint, if level == 3 { PIPE_EXPR } else { DOTTED_EXPR });
                self.builder.finish_node();
            }
            lhs = self.record_expr(Expr { kind, span });
        }
        lhs
    }
    /// Whether the tokens of `lhs`, from `start` to the operator, spell a
    /// place that `p op= e` may read and write: `self` or a lower-case name,
    /// then `.name` members. Parentheses, calls and indexing are
    /// refused, so `p` is evaluated exactly as written on both sides.
    fn wrapping_place(&self, start: usize) -> bool {
        let mut member = true;
        let mut last = K::Eof;
        for token in self.tokens[..self.index(0)].iter().rev() {
            if token.kind.trivia() {
                continue;
            }
            if token.span.start < start {
                break;
            }
            if member {
                if !matches!(token.kind, K::Lower | K::SelfKw) && !contextual_kind(token.kind) {
                    return false;
                }
                last = token.kind;
            } else if token.kind != K::Dot || last == K::SelfKw {
                return false;
            }
            member = !member;
        }
        !member && (matches!(last, K::Lower | K::SelfKw) || contextual_kind(last))
    }
    /// `p +%= e` is `p = p +% e`; likewise `-%=` and `*%=`.
    fn wrapping_update(&mut self, op: &str, lhs: Expr, rhs: Expr) -> ExprKind {
        let operator = op.strip_suffix('=').unwrap_or(op);
        let value = self.record_expr(Expr {
            span: lhs.span.start..rhs.span.end,
            kind: ExprKind::Binary(operator.into(), Box::new(lhs.clone()), Box::new(rhs)),
        });
        ExprKind::Assign("=".into(), Box::new(lhs), Box::new(value))
    }
    fn assignment(
        &mut self,
        op: InfixOperator,
        mut lhs: Expr,
        rhs: Expr,
        operator: Span,
    ) -> ExprKind {
        let ExprKind::Call { callee, .. } = &mut lhs.kind else {
            return ExprKind::Assign(op, Box::new(lhs), Box::new(rhs));
        };
        let ExprKind::Field(_, method) = &mut callee.kind else {
            return ExprKind::Assign(op, Box::new(lhs), Box::new(rhs));
        };
        if method != CHECKED_INDEX || op != "=" {
            return ExprKind::Assign(op, Box::new(lhs), Box::new(rhs));
        }
        *method = CHECKED_INDEX_MUT.into();
        let name = format!("$element{}", operator.start);
        let at = operator.start..operator.start;
        let (some, none) = option_patterns(&name, &at);
        let target = Expr {
            span: at.clone(),
            kind: ExprKind::Name(name),
        };
        let assign = self.record_expr(Expr {
            span: operator.start..rhs.span.end,
            kind: ExprKind::Assign(op, Box::new(target), Box::new(rhs)),
        });
        let success = Expr {
            span: operator.end..operator.end,
            kind: ExprKind::Literal(Literal::Bool(true)),
        };
        let yes = self.record_expr(Expr {
            span: operator.clone(),
            kind: ExprKind::Block {
                statements: vec![Statement::Expr(assign)],
                tail: Some(Box::new(success)),
            },
        });
        let no = Expr {
            span: at,
            kind: ExprKind::Literal(Literal::Bool(false)),
        };
        ExprKind::Match {
            value: Box::new(lhs),
            arms: vec![(some, yes), (none, no)],
        }
    }

    fn postfix(&mut self, pipeline_rhs: bool) -> Expr {
        let previous = self.depth;
        if !self.enter() {
            return self.placeholder_expr();
        }
        let result = self.postfix_inner(pipeline_rhs);
        self.depth = previous;
        self.record_expr(result)
    }
    // An upper-case path may supply type arguments before its method name.
    fn bracket_member_ahead(&self) -> bool {
        let mut tokens = self.tokens[self.pos..].iter().filter(|t| !t.kind.trivia());
        let mut depth = 0usize;
        while let Some(token) = tokens.next() {
            match token.kind {
                K::LBracket => depth += 1,
                K::RBracket => {
                    depth -= 1;
                    if depth == 0 {
                        return tokens.next().is_some_and(|t| t.kind == K::ColonColon);
                    }
                }
                K::Eof => break,
                _ => {}
            }
        }
        false
    }

    fn postfix_inner(&mut self, pipeline_rhs: bool) -> Expr {
        let checkpoint = self.builder.checkpoint();
        let mut e = self.primary();
        loop {
            if !matches!(self.kind(), K::LParen | K::LBracket | K::Dot | K::Question)
                || self.at(K::Dot)
                    && (self.nth(1) == K::LBrace || self.surface_operator().is_some())
            {
                break;
            }
            if self.expr_height(&e) >= self.limits.max_depth {
                self.exhaust(lexer::LexLimitKind::Depth, self.limits.max_depth);
                break;
            }
            if !self.enter() {
                break;
            }
            let start = e.span.start;
            let kind = match self.kind() {
                K::LParen => {
                    self.bump_token();
                    let args = self.args(pipeline_rhs);
                    self.expect(K::RParen);
                    ExprKind::Call {
                        callee: Box::new(e),
                        types: vec![],
                        args,
                    }
                }
                K::LBracket => {
                    let typed_member = matches!(e.kind, ExprKind::Name(_))
                        && self.pos != 0
                        && self.tokens[self.pos - 1].kind == K::Upper
                        && self.bracket_member_ahead();
                    let named_row = self.nth(1) == K::Lower && self.nth(2) == K::Colon;
                    // `Tensor::reshape[[M, N]](x)`: no index expression starts with `[`.
                    let generic = typed_member
                        || (self.nth(1) == K::Eff
                            && matches!(self.nth(2), K::Lower | K::LBracket))
                        || named_row
                        || self.nth(1) == K::Upper
                        || self.nth(1) == K::LBracket
                        || (self.at_mode(1) && self.nth(2) == K::Fn)
                        // `f[self::m::T](x)`, `f[@scope/name::T](x)`: a
                        // qualified type argument (ch 11.3).
                        || self.nth(1) == K::At
                        || (matches!(self.nth(1), K::SelfKw) && self.nth(2) == K::ColonColon)
                        || {
                            let i = self.index(1);
                            let text = &self.source[self.tokens[i].span.clone()];
                            text == "fn"
                                || (text == "super" && self.nth(2) == K::ColonColon)
                                // `Box::new[dyn Trait](x)` (§7.3)
                                || self.at_dyn_type(1)
                                || (argument_type_name(text) && !self.at_float_constructor(1))
                        };
                    if generic {
                        let mut types = self.type_args();
                        if typed_member {
                            self.expect(K::ColonColon);
                            let member = self.lower();
                            if let ExprKind::Name(path) = &mut e.kind {
                                path.push_str("::");
                                path.push_str(&member);
                            }
                            e.span.end = self.end();
                            types.extend(self.type_args());
                        }
                        self.expect(K::LParen);
                        let args = self.args(pipeline_rhs);
                        self.expect(K::RParen);
                        ExprKind::Call {
                            callee: Box::new(e),
                            types,
                            args,
                        }
                    } else if self.nth(1) == K::Question {
                        self.bump_token();
                        let marker = self.span();
                        self.bump_token();
                        let index = self.delimited_expr();
                        self.expect(K::RBracket);
                        ExprKind::Call {
                            callee: Box::new(self.record_expr(Expr {
                                span: marker,
                                kind: ExprKind::Field(Box::new(e), CHECKED_INDEX.into()),
                            })),
                            types: vec![],
                            args: vec![Arg {
                                expr: index,
                                pass: Pass::In,
                                explicit: false,
                                projections: Vec::new(),
                            }],
                        }
                    } else {
                        self.bump_token();
                        let index = if self.at(K::DotDot) {
                            // `p[..]` and `p[..b]`: open slice intervals.
                            self.open_interval(&e, None)
                        } else {
                            let index = self.delimited_expr();
                            // A slice interval `p[a..b]` (§2.2) is an index whose
                            // expression is the binary `..` of its bounds.
                            if self.kind() == K::DotDot {
                                if self.nth(1) == K::RBracket {
                                    self.open_interval(&e, Some(index))
                                } else {
                                    let op = self.bump_token();
                                    let hi = self.delimited_expr();
                                    let span = index.span.start..hi.span.end;
                                    self.record_expr(Expr {
                                        kind: ExprKind::Binary(
                                            op.into(),
                                            Box::new(index),
                                            Box::new(hi),
                                        ),
                                        span,
                                    })
                                }
                            } else {
                                index
                            }
                        };
                        self.expect(K::RBracket);
                        ExprKind::Index(Box::new(e), Box::new(index))
                    }
                }
                K::Dot => {
                    self.bump_token();
                    if self.editor
                        && !matches!(self.kind(), K::Lower | K::SelfKw)
                        && !self.at_contextual_name()
                    {
                        let span = self.end()..self.end();
                        let receiver = recovery_driver::receiver(&e, &self.tokens);
                        self.site(span, crate::recovery::SiteKind::MissingMember, receiver);
                        self.error("expected a lower-case member name after '.'");
                        self.builder.start_node_at(checkpoint, INCOMPLETE);
                        self.builder.finish_node();
                        ExprKind::Field(Box::new(e), "<incomplete>".into())
                    } else {
                        ExprKind::Field(Box::new(e), self.lower())
                    }
                }
                K::Question => {
                    self.bump_token();
                    ExprKind::Try(Box::new(e))
                }
                _ => break,
            };
            e = self.record_expr(Expr {
                kind,
                span: start..self.end(),
            });
        }
        e
    }
    fn args(&mut self, pipeline_rhs: bool) -> Vec<Arg> {
        let mut args = vec![];
        while !self.at(K::RParen) && !self.at(K::Eof) {
            let start = self.start();
            let ghost = self.ghost_expression_starts()
                || (self.at_word(0, "ghost")
                    && matches!(self.nth(1), K::In | K::Inout | K::Out | K::Sink | K::Escrow));
            if ghost {
                self.trivia();
                self.builder.start_node(GHOST_ARG_MODIFIER);
                self.bump_ghost();
                self.builder.finish_node();
            }
            let (pass, explicit) = self.pass();
            let expr = if pipeline_rhs
                && !ghost
                && !explicit
                && self.at_word(0, "_")
                && matches!(self.nth(1), K::Comma | K::RParen)
            {
                self.pipeline_placeholder()
            } else {
                self.delimited_expr()
            };
            let expr = if ghost {
                self.record_expr(Expr {
                    span: start..expr.span.end,
                    kind: ExprKind::Unary(GHOST_ARG_OPERATOR.into(), Box::new(expr)),
                })
            } else {
                expr
            };
            let (pass, explicit, projections) = if self.at(K::Dot) && self.nth(1) == K::LBrace {
                self.bump_token();
                let leaves = self.place_tree(None);
                if leaves.is_empty() {
                    self.error("a projected argument needs at least one field");
                }
                if explicit && leaves.iter().any(|(_, mode)| mode.is_some()) {
                    self.error("put pass modes on the argument or its projection branches");
                }
                if pass == Pass::Sink {
                    self.error("a projected argument must use in or inout");
                }
                let projections = leaves
                    .into_iter()
                    .map(|(path, mode)| (path, mode.unwrap_or(pass)))
                    .collect::<Vec<_>>();
                let mode = if projections.iter().any(|(_, pass)| *pass == Pass::Out) {
                    Pass::Out
                } else if projections.iter().any(|(_, pass)| *pass == Pass::Inout) {
                    Pass::Inout
                } else {
                    Pass::In
                };
                (mode, true, projections)
            } else {
                (pass, explicit, vec![])
            };
            args.push(Arg {
                pass,
                explicit,
                expr,
                projections,
            });
            if !self.eat(K::Comma) {
                break;
            }
        }
        args
    }
    fn literal(&mut self) -> Option<Literal> {
        match self.kind() {
            kind @ (K::Character | K::Byte) => {
                let text = self.bump_token();
                let scalar = character_scalar(text, kind).unwrap_or(0);
                Some(Literal::Int(i128::from(scalar)))
            }
            token_kind @ (K::Int | K::SuffixedInt) => {
                let token = self.bump_token();
                let digits = if token_kind == K::SuffixedInt {
                    lexer::integer_suffix(token).map_or(token, |(digits, _)| digits)
                } else {
                    token
                };
                let n = lexer::integer_magnitude(digits);
                Some(match n {
                    Ok(n) => Literal::int(n),
                    Err(_) => {
                        self.error("integer literal exceeds u128 range");
                        Literal::Int(0)
                    }
                })
            }
            K::Float | K::SuffixedFloat => {
                let token = self.bump_token();
                let (digits, kind) =
                    lexer::float_suffix(token).map_or((token, None), |(d, k)| (d, Some(k)));
                let digits = lexer::without_digit_separators(digits);
                let value = if kind == Some(vesper_core::numeric::FloatKind::F32) {
                    f64::from(digits.parse::<f32>().unwrap_or(0.0))
                } else {
                    digits.parse::<f64>().unwrap_or(0.0)
                };
                Some(Literal::Float(value))
            }
            K::True => {
                self.bump_token();
                Some(Literal::Bool(true))
            }
            K::False => {
                self.bump_token();
                Some(Literal::Bool(false))
            }
            K::String => {
                let token = self.bump_token();
                Some(Literal::String(string_literal_value(token).unwrap_or_else(
                    || {
                        if token.starts_with("\"\"\"") {
                            self.error("invalid multiline string indentation or escape");
                        } else {
                            self.error("invalid string escape");
                        }
                        String::new()
                    },
                )))
            }
            K::ByteString => {
                let token = self.bump_token();
                Some(Literal::ByteString(
                    byte_string_value(token).unwrap_or_default(),
                ))
            }
            _ => None,
        }
    }
    fn primary(&mut self) -> Expr {
        let previous = self.depth;
        if !self.enter() {
            return self.placeholder_expr();
        }
        let result = self.primary_inner();
        self.depth = previous;
        self.record_expr(result)
    }
    fn ghost_expression_starts(&self) -> bool {
        self.at_zero(0)
            || self.at_word(0, "ghost")
                && self.tokens[self.index(0)].span.end < self.tokens[self.index(1)].span.start
                && !(self.no_struct && self.nth(1) == K::LBrace)
                && matches!(
                    self.nth(1),
                    K::Lower
                        | K::Upper
                        | K::SelfKw
                        | K::LParen
                        | K::LBrace
                        | K::LBracket
                        | K::Int
                        | K::Float
                        | K::String
                        | K::ByteString
                        | K::Character
                        | K::Byte
                        | K::SuffixedInt
                        | K::SuffixedFloat
                        | K::True
                        | K::False
                        | K::If
                        | K::Match
                )
    }

    fn primary_inner(&mut self) -> Expr {
        let start = self.start();
        if self.at_generator_expression() {
            return self.inline_generator();
        }
        if self.ghost_expression_starts() {
            self.trivia();
            self.builder.start_node(GHOST_EXPRESSION);
            self.bump_ghost();
            let operand = self.primary();
            self.builder.finish_node();
            return Expr {
                kind: ExprKind::Unary(GHOST_EXPR_OPERATOR.into(), Box::new(operand)),
                span: start..self.end(),
            };
        }
        let token_span = self.span();
        let suffixed_int_kind = if self.at(K::SuffixedInt) {
            lexer::integer_suffix(self.text(0)).map(|(_, kind)| kind)
        } else {
            None
        };
        let conversion = character_kind(self.kind())
            .or(suffixed_int_kind)
            .map(|kind| vesper_core::numeric::Conversion::Widen.name(kind))
            .or_else(|| {
                if self.at(K::SuffixedFloat) {
                    lexer::float_suffix(self.text(0)).map(|(_, kind)| {
                        vesper_core::numeric::float::FloatConversion::Nearest.name(kind)
                    })
                } else {
                    None
                }
            });
        let kind = if let Some(l) = self.literal() {
            if let Some(kind) = suffixed_int_kind {
                if let Some((deferred_span, slot)) = self.deferred_suffixed_int.as_mut()
                    && *deferred_span == token_span
                {
                    *slot = Some((kind, l.clone()));
                } else if !suffixed_int_fits(kind, &l) {
                    self.error(format!(
                        "integer literal outside the range of {}",
                        kind.name()
                    ));
                }
            }
            if let Some(op) = conversion {
                ExprKind::Unary(
                    op,
                    Box::new(Expr {
                        kind: ExprKind::Literal(l),
                        span: start..start,
                    }),
                )
            } else {
                ExprKind::Literal(l)
            }
        } else {
            match self.kind() {
                _ if self.surface && self.at_word(0, "_") => {
                    self.error(
                        "pipeline placeholder must be a bare argument of the right-hand call",
                    );
                    ExprKind::Name(self.bump())
                }
                K::Lower if self.surface && self.nth(1) == K::Bang => self.surface_macro_call(),
                _ if self.at_tagged_literal() => self.tagged_literal(),
                K::Lower if self.at_float_constructor(0) => ExprKind::Name(self.qualified_path()),
                _ if self.at_path_root() => {
                    // `self::m::f`, `super::m::T { .. }`, `@scope/name::m::E::V`.
                    let name = self.qualified_path();
                    let last_upper = name
                        .rsplit("::")
                        .next()
                        .is_some_and(|s| s.starts_with(|c: char| c.is_ascii_uppercase()));
                    if last_upper && self.at(K::LBrace) && !self.no_struct {
                        self.struct_literal(name)
                    } else {
                        ExprKind::Name(name)
                    }
                }
                K::Lower | K::SelfKw => ExprKind::Name(self.bump()),
                _ if self.at_contextual_name() => ExprKind::Name(self.bump()),
                K::Upper => {
                    let mut name = self.bump();
                    while self.eat(K::ColonColon) {
                        name.push_str("::");
                        // `E::eff()`: contextual names are path segments too.
                        let segment = if self.at_contextual_name() {
                            self.bump()
                        } else {
                            self.ident()
                        };
                        name.push_str(&segment);
                    }
                    if self.at(K::LBrace) && !self.no_struct {
                        self.struct_literal(name)
                    } else {
                        ExprKind::Name(name)
                    }
                }
                K::LParen => {
                    self.bump_token();
                    let (pass, explicit) = self.pass();
                    if explicit {
                        let operand = self.delimited_expr();
                        self.expect(K::RParen);
                        if !self.at(K::Dot) {
                            self.error("a parenthesized pass mode needs a method call");
                        }
                        return Expr {
                            kind: ExprKind::Unary(pass.receiver_marker().into(), Box::new(operand)),
                            span: start..self.end(),
                        };
                    }
                    let mut values = vec![];
                    let mut comma = false;
                    while !self.at(K::RParen) && !self.at(K::Eof) {
                        values.push(self.delimited_expr());
                        comma = self.eat(K::Comma);
                        if !comma {
                            break;
                        }
                    }
                    self.expect(K::RParen);
                    if values.len() == 1 && !comma {
                        return values.remove(0);
                    }
                    ExprKind::Tuple(values)
                }
                K::LBracket => self.array_literal(start),
                K::LBrace => return self.block(),
                // `a && if b { x } else { y }`, `a || match v { .. }`: an
                // `if` or `match` is an operand (manuscript `PrimaryExpr`).
                // At a statement start `expr_inner` takes them first.
                K::If => return self.if_expr(),
                K::Match => return self.match_expr(),
                _ => {
                    self.error("expected expression");
                    if self.editor
                        && matches!(
                            self.kind(),
                            K::Semi
                                | K::RBrace
                                | K::RParen
                                | K::RBracket
                                | K::Comma
                                | K::Eof
                                | K::Let
                        )
                    {
                        self.site(start..start, crate::recovery::SiteKind::Unexpected, None);
                        return Expr {
                            kind: ExprKind::Tuple(vec![]),
                            span: start..start,
                        };
                    }
                    if !self.at(K::Eof) {
                        if self.editor {
                            self.builder.start_node(ERROR_NODE);
                        }
                        self.bump_token();
                        if self.editor {
                            self.builder.finish_node();
                        }
                    }
                    ExprKind::Tuple(vec![])
                }
            }
        };
        Expr {
            kind,
            span: start..self.end(),
        }
    }
    /// `[a, b, c]` or `[x; N]` (§5 fixed-size arrays), both the tuple of
    /// their elements. A repeated operand that is not a literal or a name
    /// is evaluated once into a hidden binding.
    fn array_literal(&mut self, start: usize) -> ExprKind {
        self.expect(K::LBracket);
        let mut values = vec![];
        while !self.at(K::RBracket) && !self.at(K::Eof) {
            let value = self.delimited_expr();
            if values.is_empty() && self.eat(K::Semi) {
                let mut n = self.array_length();
                self.expect(K::RBracket);
                if expr_leaves(&value).saturating_mul(n) > MAX_ARRAY_LENGTH {
                    self.error(format!(
                        "a nested array literal holds more than {MAX_ARRAY_LENGTH} elements in all"
                    ));
                    n = 0;
                }
                return splat(value, n, start..self.end());
            }
            values.push(value);
            if !self.eat(K::Comma) {
                break;
            }
        }
        self.expect(K::RBracket);
        ExprKind::Tuple(values)
    }
    /// An interval with an open end at `..` inside `p[`: `p[..]`, `p[..b]`
    /// and `p[a..]` mean `p[0..p.len()]`, `p[0..b]` and `p[a..p.len()]`
    /// (§2.2). An open upper bound reads `p.len()`, so `p` must be a place
    /// path (a name and fields). The copy of the path and the `len()` call
    /// get synthetic spans that start inside the `..` token, where no source
    /// node starts, so no span-keyed table sees two nodes at one span.
    fn open_interval(&mut self, base: &Expr, lo: Option<Expr>) -> Expr {
        let dots = self.span();
        let op = self.bump_token();
        let mut fresh = dots.start + 1;
        let mut next_span = || {
            let s = dots.start + 1..fresh;
            fresh += 1;
            s
        };
        let lo = lo.unwrap_or(Expr {
            kind: ExprKind::Literal(Literal::Int(0)),
            span: dots.start..dots.start,
        });
        let hi = if self.at(K::RBracket) {
            fn copy(e: &Expr, next: &mut dyn FnMut() -> Span) -> Option<Expr> {
                let kind = match &e.kind {
                    ExprKind::Name(n) => ExprKind::Name(n.clone()),
                    ExprKind::Field(inner, f) => {
                        ExprKind::Field(Box::new(copy(inner, next)?), f.clone())
                    }
                    _ => return None,
                };
                Some(Expr { kind, span: next() })
            }
            match copy(base, &mut next_span) {
                Some(place) => {
                    let len = Expr {
                        kind: ExprKind::Field(Box::new(place), "len".into()),
                        span: next_span(),
                    };
                    Expr {
                        kind: ExprKind::Call {
                            callee: Box::new(len),
                            types: vec![],
                            args: vec![],
                        },
                        span: next_span(),
                    }
                }
                None => {
                    self.error(
                        "an interval without an upper bound needs a named sequence (`s[a..]`); bind the value to a name first",
                    );
                    self.placeholder_expr()
                }
            }
        } else {
            self.delimited_expr()
        };
        let span = lo.span.start.min(dots.start)..hi.span.end.max(dots.end);
        self.record_expr(Expr {
            kind: ExprKind::Binary(op.into(), Box::new(lo), Box::new(hi)),
            span,
        })
    }
    /// `Name { field: value, field, ..base }` at `{`.
    fn struct_literal(&mut self, name: String) -> ExprKind {
        self.bump_token();
        let mut fields = vec![];
        while !self.at(K::RBrace) && !self.at(K::Eof) {
            if self.eat(K::DotDot) {
                fields.push((STRUCT_BASE.into(), self.expr()));
                self.eat(K::Comma);
                break;
            }
            let start = self.start();
            let field = self.lower();
            let value = if self.eat(K::Colon) {
                self.expr()
            } else {
                Expr {
                    kind: ExprKind::Name(field.clone()),
                    span: start..self.end(),
                }
            };
            fields.push((field, value));
            if !self.eat(K::Comma) {
                break;
            }
        }
        self.expect(K::RBrace);
        ExprKind::Struct { name, fields }
    }
    fn pattern_list(&mut self, end: K) -> Vec<Pattern> {
        let mut pats = vec![];
        while !self.at(end) && !self.at(K::Eof) {
            pats.push(self.pattern());
            if !self.eat(K::Comma) {
                break;
            }
        }
        pats
    }
    fn pattern(&mut self) -> Pattern {
        let previous = self.depth;
        if !self.enter() {
            return self.placeholder_pattern();
        }
        let result = self.pattern_inner();
        self.depth = previous;
        result
    }
    fn pattern_inner(&mut self) -> Pattern {
        self.builder.start_node(PATTERN);
        let first = self.pattern_range();
        let pattern = if self.allow_or_pattern && self.eat(K::Pipe) {
            let start = first.span.start;
            let mut fields = vec![(String::new(), first)];
            loop {
                fields.push((String::new(), self.pattern_range()));
                if !self.eat(K::Pipe) {
                    break;
                }
            }
            Pattern {
                integer_kind: None,
                float_kind: None,
                kind: PatternKind::Constructor {
                    name: OR_PATTERN.into(),
                    fields,
                    named: false,
                },
                span: start..self.end(),
            }
        } else {
            first
        };
        self.builder.finish_node();
        pattern
    }
    fn pattern_range(&mut self) -> Pattern {
        let first = self.pattern_atom();
        let inclusive = if self.eat(K::DotDotEq) {
            true
        } else if self.eat(K::DotDot) {
            false
        } else {
            return first;
        };
        let last = self.pattern_atom();
        let span = first.span.start..last.span.end;
        Pattern {
            integer_kind: None,
            float_kind: None,
            kind: PatternKind::Range {
                first: Box::new(first),
                last: Box::new(last),
                inclusive,
            },
            span,
        }
    }
    fn pattern_atom(&mut self) -> Pattern {
        let start = self.start();
        let negative = self.eat(K::Minus);
        let suffixed_int_kind = if self.at(K::SuffixedInt) {
            lexer::integer_suffix(self.text(0)).map(|(_, kind)| kind)
        } else {
            None
        };
        let integer_kind = character_kind(self.kind()).or(suffixed_int_kind);
        let float_kind = if self.at(K::SuffixedFloat) {
            lexer::float_suffix(self.text(0)).map(|(_, kind)| kind)
        } else {
            None
        };
        let kind = if !negative
            && self.conditional_bindings.is_some()
            && self.at_word(0, "mut")
            && (self.nth(1) == K::Lower || contextual_kind(self.nth(1)))
        {
            self.bump_token();
            let span = self.span();
            if self.at_word(0, "_") {
                self.error("expected pattern");
            }
            let name = self.lower();
            let temporary = format!("$mut_pat_{}", span.start);
            self.conditional_bindings
                .as_mut()
                .expect("conditional pattern bindings are active")
                .push(ConditionalBinding {
                    name,
                    temporary: temporary.clone(),
                    span,
                });
            PatternKind::Bind(temporary)
        } else if !negative && self.surface && self.at_pattern_phrase() {
            self.pattern_phrase();
            PatternKind::Wild
        } else if let Some(l) = self.literal() {
            let mut reported_wide_overflow = false;
            let lit = if negative {
                match l {
                    Literal::Int(n) => Literal::Int(-n),
                    Literal::WideInt(n) if n == WIDE_NEG_MIN => Literal::Int(i128::MIN),
                    Literal::WideInt(n) => {
                        self.error(NEGATED_I128_OVERFLOW_MESSAGE);
                        reported_wide_overflow = true;
                        Literal::WideInt(n)
                    }
                    Literal::Float(n) => Literal::Float(-n),
                    l => {
                        self.error("only numeric patterns can be negative");
                        l
                    }
                }
            } else {
                l
            };
            if !reported_wide_overflow
                && let Some(kind) = suffixed_int_kind
                && !suffixed_int_fits(kind, &lit)
            {
                self.error(format!(
                    "integer literal outside the range of {}",
                    kind.name()
                ));
            }
            PatternKind::Literal(lit)
        } else {
            if negative {
                self.error("only numeric patterns can be negative");
            }
            match self.kind() {
                _ if self.at_path_root() => {
                    let name = self.qualified_path();
                    self.constructor_pattern(name)
                }
                k if k == K::Lower || contextual_kind(k) => {
                    let name = self.bump();
                    if name == "_" {
                        PatternKind::Wild
                    } else {
                        PatternKind::Bind(name)
                    }
                }
                K::Upper => {
                    let mut name = self.upper();
                    while self.eat(K::ColonColon) {
                        name.push_str("::");
                        name.push_str(&self.upper());
                    }
                    self.constructor_pattern(name)
                }
                K::LParen => {
                    self.bump_token();
                    let p = self.pattern_list(K::RParen);
                    self.expect(K::RParen);
                    PatternKind::Tuple(p)
                }
                k if reserved_kind(k) => {
                    // `let in = ..`: one diagnostic that names the keyword;
                    // the keyword is taken as the pattern, so no cascade.
                    let word = self.text(0).to_owned();
                    self.error(format!(
                        "expected pattern, found the keyword `{word}`, which cannot be a name"
                    ));
                    self.bump_token();
                    PatternKind::Wild
                }
                _ => {
                    self.error("expected pattern");
                    if !self.at(K::Eof) {
                        self.bump_token();
                    }
                    PatternKind::Wild
                }
            }
        };
        Pattern {
            integer_kind,
            float_kind,
            kind,
            span: start..self.end(),
        }
    }
    /// The fields of a constructor pattern after its name: `(p, ..)`,
    /// `{ f: p, f, .. }` or none.
    fn constructor_pattern(&mut self, name: String) -> PatternKind {
        let named = self.at(K::LBrace);
        let mut fields = vec![];
        if self.eat(K::LParen) {
            for (i, p) in self.pattern_list(K::RParen).into_iter().enumerate() {
                fields.push((i.to_string(), p));
            }
            self.expect(K::RParen);
        } else if self.eat(K::LBrace) {
            while !self.at(K::RBrace) && !self.at(K::Eof) {
                let start = self.start();
                if self.eat(K::DotDot) {
                    fields.push((
                        PATTERN_REST.into(),
                        Pattern {
                            integer_kind: None,
                            float_kind: None,
                            kind: PatternKind::Wild,
                            span: start..self.end(),
                        },
                    ));
                    self.eat(K::Comma);
                    break;
                }
                let field = self.lower();
                let p = if self.eat(K::Colon) {
                    self.pattern()
                } else {
                    Pattern {
                        integer_kind: None,
                        float_kind: None,
                        kind: PatternKind::Bind(field.clone()),
                        span: start..self.end(),
                    }
                };
                fields.push((field, p));
                if !self.eat(K::Comma) {
                    break;
                }
            }
            self.expect(K::RBrace);
        }
        PatternKind::Constructor {
            name,
            fields,
            named,
        }
    }
}

fn option_patterns(bind: &str, placeholder: &Span) -> (Pattern, Pattern) {
    option_pattern_pair(
        Pattern {
            kind: PatternKind::Bind(bind.into()),
            span: placeholder.clone(),
            integer_kind: None,
            float_kind: None,
        },
        placeholder,
    )
}

fn option_pattern_pair(payload: Pattern, placeholder: &Span) -> (Pattern, Pattern) {
    let pattern = |kind| Pattern {
        kind,
        span: placeholder.clone(),
        integer_kind: None,
        float_kind: None,
    };
    let some = pattern(PatternKind::Constructor {
        name: "Option::Some".into(),
        fields: vec![("0".into(), payload)],
        named: false,
    });
    let none = pattern(PatternKind::Constructor {
        name: "Option::None".into(),
        fields: vec![],
        named: false,
    });
    (some, none)
}

/// Refusal for `p +%= e` whose `p` is not a name or field path.
const WRAPPING_UPDATE_PLACE: &str =
    "a wrapping update needs a name or field path on the left, such as `x` or `self.count`";

/// `+%=`, `-%=` and `*%=`, which rewrite to a plain assignment.
fn wrapping_update_operator(kind: K) -> bool {
    matches!(kind, K::WrapAddEq | K::WrapSubEq | K::WrapMulEq)
}

fn option_fallback(value: Expr, fallback: Expr, operator: Span, require: bool) -> ExprKind {
    let bind = format!("$option{}", operator.start);
    let placeholder = operator.start..operator.start;
    let (some, none) = option_patterns(&bind, &placeholder);
    let payload = Expr {
        kind: ExprKind::Name(bind),
        span: placeholder.clone(),
    };
    if !require {
        return ExprKind::Match {
            value: Box::new(value),
            arms: vec![(some, payload), (none, fallback)],
        };
    }

    // Construct the failure result only in the None arm. The ordinary
    // propagation rules choose the enclosing effect or early return.
    let result = |name: &str, expr, span| Expr {
        kind: ExprKind::Call {
            callee: Box::new(Expr {
                kind: ExprKind::Name(name.into()),
                span: placeholder.clone(),
            }),
            types: vec![],
            args: vec![Arg {
                expr,
                pass: Pass::In,
                explicit: false,
                projections: Vec::new(),
            }],
        },
        span,
    };
    let missing = operator.start..fallback.span.end;
    let present = operator.end..operator.end;
    let match_span = value.span.start..operator.end;
    ExprKind::Try(Box::new(Expr {
        span: match_span,
        kind: ExprKind::Match {
            value: Box::new(value),
            arms: vec![
                (some, result("Result::Ok", payload, present)),
                (none, result("Result::Err", fallback, missing)),
            ],
        },
    }))
}

fn character_kind(kind: K) -> Option<vesper_core::numeric::IntegerKind> {
    use vesper_core::numeric::IntegerKind as Int;
    match kind {
        K::Character => Some(Int::U32),
        K::Byte => Some(Int::U8),
        _ => None,
    }
}

pub(crate) fn character_scalar(token: &str, kind: K) -> Option<u32> {
    const MAX_ESCAPE_BYTES: usize = 10; // backslash, u, braces and up to six digits
    let prefix = if kind == K::Byte { "b'" } else { "'" };
    let contents = token.strip_prefix(prefix)?.strip_suffix('\'')?;
    if contents.len() > MAX_ESCAPE_BYTES {
        return None;
    }
    if kind == K::Byte && (!contents.is_ascii() || contents.starts_with("\\u")) {
        return None;
    }
    let mode = if kind == K::Byte {
        Cooked::Bytes
    } else {
        Cooked::Text
    };
    let decoded = cooked_string_value(contents, mode)?;
    let mut scalars = decoded.chars();
    let scalar = u32::from(scalars.next()?);
    scalars.next().is_none().then_some(scalar)
}

/// Decode a complete string token from the Vesper lexer.
pub fn string_literal_value(token: &str) -> Option<String> {
    if token.starts_with('r') {
        let quote = token.find('"')?;
        let hashes = token.get(1..quote)?;
        if !hashes.bytes().all(|byte| byte == b'#') {
            return None;
        }
        return token
            .get(quote + 1..)?
            .strip_suffix(hashes)?
            .strip_suffix('"')
            .map(str::to_owned);
    }
    if token.starts_with("\"\"\"") {
        return multiline_string_value(token);
    }
    cooked_string_value(token.strip_prefix('"')?.strip_suffix('"')?, Cooked::Text)
}

pub fn byte_string_value(token: &str) -> Option<Vec<u8>> {
    let contents = token.strip_prefix("b\"")?.strip_suffix('"')?;
    cooked_string_value(contents, Cooked::Bytes)?
        .chars()
        .map(|scalar| u8::try_from(u32::from(scalar)).ok())
        .collect()
}

/// Size of one scalar when written inside a cooked source string.
pub fn string_scalar_source_len(ch: char) -> usize {
    match ch {
        '"' | '\\' | '\0' | '\n' | '\r' | '\t' => 2,
        ch if ch < '\u{20}' => {
            // A braced escape with one or two hex digits.
            5 + usize::from(ch >= '\u{10}')
        }
        ch => ch.len_utf8(),
    }
}

/// Write a cooked Vesper source literal for a string value.
pub fn quote_string_literal(text: &str) -> String {
    use std::fmt::Write as _;

    let mut literal = String::with_capacity(text.len() + 2);
    literal.push('"');
    for ch in text.chars() {
        match ch {
            '"' => literal.push_str("\\\""),
            '\\' => literal.push_str("\\\\"),
            '\0' => literal.push_str("\\0"),
            '\n' => literal.push_str("\\n"),
            '\r' => literal.push_str("\\r"),
            '\t' => literal.push_str("\\t"),
            ch if ch < '\u{20}' => write!(literal, "\\u{{{:x}}}", ch as u32).unwrap(),
            ch => literal.push(ch),
        }
    }
    literal.push('"');
    literal
}

fn hex_scalar(bytes: &[u8]) -> Option<u32> {
    bytes.iter().try_fold(0, |value, byte| {
        Some(value * 16 + char::from(*byte).to_digit(16)?)
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Cooked {
    Text,
    Multiline,
    Bytes,
}

fn cooked_string_value(text: &str, mode: Cooked) -> Option<String> {
    if mode == Cooked::Bytes && !text.is_ascii() {
        return None;
    }
    let bytes = text.as_bytes();
    let mut value = String::with_capacity(bytes.len());
    let mut start = 0;
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        if c < 32 && !(mode == Cooked::Multiline && c == b'\t') {
            return None;
        }
        if c != b'\\' {
            i += 1;
            continue;
        }
        value.push_str(&text[start..i]);
        let escape = *bytes.get(i + 1)?;
        i += 2;
        let decoded = match escape {
            b'"' | b'\'' | b'\\' => char::from(escape),
            b'n' => '\n',
            b'r' => '\r',
            b't' => '\t',
            b'0' => '\0',
            b'x' => {
                let scalar = hex_scalar(bytes.get(i..i + 2)?)?;
                i += 2;
                char::from_u32(scalar)?
            }
            b'u' if mode != Cooked::Bytes && bytes.get(i) == Some(&b'{') => {
                let digits = i + 1;
                let width = bytes
                    .get(digits..)?
                    .iter()
                    .take(7)
                    .position(|byte| *byte == b'}')?;
                if width == 0 {
                    return None;
                }
                let scalar = hex_scalar(bytes.get(digits..digits + width)?)?;
                i = digits + width + 1;
                char::from_u32(scalar)?
            }
            _ => return None,
        };
        value.push(decoded);
        start = i;
    }
    value.push_str(&text[start..]);
    Some(value)
}

fn multiline_string_value(token: &str) -> Option<String> {
    let text = token.strip_prefix("\"\"\"")?.strip_suffix("\"\"\"")?;
    let text = text
        .strip_prefix("\r\n")
        .or_else(|| text.strip_prefix('\n'))?;
    let (body, indent) = text.rsplit_once('\n').unwrap_or(("", text));
    let blank = |line: &str| line.bytes().all(|byte| matches!(byte, b' ' | b'\t'));
    if !blank(indent) {
        return None;
    }
    let mut result = String::with_capacity(body.len());
    for (i, line) in body.split('\n').enumerate() {
        if i != 0 {
            result.push('\n');
        }
        let line = line.strip_suffix('\r').unwrap_or(line);
        if blank(line) {
            continue;
        }
        let line = line.strip_prefix(indent)?;
        result.push_str(&cooked_string_value(line, Cooked::Multiline)?);
    }
    Some(result)
}

struct ConditionalBinding {
    name: String,
    temporary: String,
    span: Span,
}

fn let_else_binders(pattern: &Pattern, binders: &mut Vec<Pattern>) {
    match &pattern.kind {
        PatternKind::Bind(_) => binders.push(pattern.clone()),
        PatternKind::Tuple(children) => {
            for child in children {
                let_else_binders(child, binders);
            }
        }
        PatternKind::Constructor { fields, .. } => {
            for (_, child) in fields {
                let_else_binders(child, binders);
            }
        }
        _ => {}
    }
}

fn pattern_bindings(p: &Pattern, names: &mut scope::ScopedNames) {
    match &p.kind {
        PatternKind::Bind(n) => {
            names.insert(n.clone());
        }
        PatternKind::Tuple(ps) => {
            for p in ps {
                pattern_bindings(p, names);
            }
        }
        PatternKind::Constructor { fields, .. } => {
            for (_, p) in fields {
                pattern_bindings(p, names);
            }
        }
        _ => {}
    }
}

/// Top-level functions named after a contextual loop word (`fn break()`)
/// keep that word an ordinary name in calls, like a local binding does.
pub(crate) fn contextual_item_names(
    tokens: &[Token],
    source: &str,
    include_tests: bool,
) -> std::collections::BTreeSet<String> {
    let mut names = std::collections::BTreeSet::new();
    let mut significant = tokens.iter().filter(|t| !t.kind.trivia()).peekable();
    let mut previous = None;
    let mut depth = 0usize;
    let mut skipping_test = false;
    while let Some(t) = significant.next() {
        if !include_tests
            && depth == 0
            && t.kind == K::Lower
            && &source[t.span.clone()] == "test"
            && significant
                .peek()
                .is_some_and(|next| next.kind == K::LBrace)
        {
            skipping_test = true;
        }
        if !skipping_test && previous == Some(K::Fn) && t.kind == K::Lower {
            let name = &source[t.span.clone()];
            if matches!(name, "break" | "continue" | "for" | "loop") {
                names.insert(name.to_owned());
            }
        }
        match t.kind {
            K::LBrace => depth += 1,
            K::RBrace => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    skipping_test = false;
                }
            }
            _ => {}
        }
        previous = Some(t.kind);
    }
    names
}

/// A nonnegative integer expression whose operands and intermediate results
/// fit the specified bound, with shifts within the specified width.
fn fold_untyped_integer(e: &Expr, name_value: &impl Fn(&str, &Span) -> Option<u64>) -> Option<u64> {
    let fold = |e: &Expr| fold_untyped_integer(e, name_value);
    match &e.kind {
        ExprKind::Literal(Literal::Int(n)) => u64::try_from(*n).ok(),
        ExprKind::Name(n) => name_value(n, &e.span),
        ExprKind::Call {
            callee,
            types,
            args,
        } if types.is_empty()
            && args.is_empty()
            && callee.span.is_empty()
            && let ExprKind::Name(name) = &callee.kind
            && name.starts_with(CONST_PREFIX) =>
        {
            name_value(name, &e.span)
        }
        ExprKind::Block {
            statements,
            tail: Some(t),
        } if statements.is_empty() => fold(t),
        ExprKind::Binary(op, a, b) => {
            let (a, b) = (fold(a)?, fold(b)?);
            match op.as_str() {
                "+" => a.checked_add(b),
                "-" => a.checked_sub(b),
                "*" => a.checked_mul(b),
                "/" => a.checked_div(b),
                "%" => a.checked_rem(b),
                "&" => Some(a & b),
                "|" => Some(a | b),
                "^" => Some(a ^ b),
                "<<" if b < u64::from(u64::BITS) && (a << b) >> b == a => Some(a << b),
                ">>" if b < u64::from(u64::BITS) => Some(a >> b),
                _ => None,
            }
        }
        _ => None,
    }
}

#[derive(Clone)]
struct TypedConstantLiteral {
    literal: Literal,
    integer_kind: Option<vesper_core::numeric::IntegerKind>,
    untyped: bool,
}

impl TypedConstantLiteral {
    fn new(literal: Literal, ty: &Type) -> Self {
        Self {
            literal,
            integer_kind: vesper_core::numeric::IntegerKind::from_type(ty),
            untyped: *ty == Type::Infer,
        }
    }
}

type ConstantLookup<'a> = dyn Fn(&str, &Span) -> Option<TypedConstantLiteral> + 'a;

fn fold_typed_integer(
    expr: &Expr,
    kind: vesper_core::numeric::IntegerKind,
    lookup: &ConstantLookup<'_>,
) -> Option<i128> {
    use vesper_core::numeric::{Conversion, conversion, is_shift, wrapping_shift};

    let reference = |name: &str| {
        let entry = lookup(name, &expr.span)?;
        match entry.literal {
            Literal::Int(value)
                if (entry.untyped || entry.integer_kind == Some(kind)) && kind.fits(value) =>
            {
                Some(value)
            }
            _ => None,
        }
    };
    let fold = |operand: &Expr| fold_typed_integer(operand, kind, lookup);
    match &expr.kind {
        ExprKind::Literal(Literal::Int(value)) => kind.fits(*value).then_some(*value),
        ExprKind::Name(name) => reference(name),
        ExprKind::Call {
            callee,
            types,
            args,
        } if types.is_empty()
            && args.is_empty()
            && callee.span.is_empty()
            && let ExprKind::Name(name) = &callee.kind
            && name.starts_with(CONST_PREFIX) =>
        {
            reference(name)
        }
        ExprKind::Block { .. } => {
            match const_literal_with(&Type::named(kind.name()), expr, lookup)? {
                Literal::Int(value) => Some(value),
                _ => None,
            }
        }
        ExprKind::Unary(op, operand) => match op.as_str() {
            "-" => kind.checked_neg(fold(operand)?),
            "~" => Some(kind.not(fold(operand)?)),
            _ if conversion(op) == Some((Conversion::Widen, kind)) => {
                if operand.span.is_empty() {
                    fold(operand)
                } else {
                    int_value(expr)
                }
            }
            _ => None,
        },
        ExprKind::Binary(op, left, right) => {
            let left = fold(left)?;
            if is_shift(op) || wrapping_shift(op).is_some() {
                let right = fold_integer_shift_amount(right, kind, lookup)?;
                return kind.shift(op, left, right).ok();
            }
            let right = fold(right)?;
            match op.as_str() {
                "+" | "-" | "*" | "/" | "%" => kind.checked(op, left, right).ok(),
                "+%" | "-%" | "*%" => Some(kind.wrapping(&op[..1], left, right)),
                "+|" | "-|" | "*|" => kind.saturating(&op[..1], left, right),
                "&" | "|" | "^" => kind.bit(op, left, right),
                _ => None,
            }
        }
        _ => None,
    }
}

// Shift counts receive no contextual kind from their left operand. Unsuffixed
// literal counts use u32, while an arithmetic expression computes at its own
// inferred width. References supply their declared kind.
fn fold_integer_shift_amount(
    expr: &Expr,
    enclosing: vesper_core::numeric::IntegerKind,
    lookup: &ConstantLookup<'_>,
) -> Option<i128> {
    use vesper_core::numeric::IntegerKind;

    if let Some(n) = plain_integer_literal(expr) {
        return IntegerKind::U32.fits(n).then_some(n);
    }
    let kind = inferred_constant_integer_kind(expr, enclosing, lookup)?;
    fold_typed_integer(expr, kind, lookup)
}

fn plain_integer_literal(expr: &Expr) -> Option<i128> {
    match &expr.kind {
        ExprKind::Literal(Literal::Int(n)) => Some(*n),
        ExprKind::Block { statements, tail } if statements.is_empty() => {
            plain_integer_literal(tail.as_deref()?)
        }
        _ => None,
    }
}

fn inferred_constant_integer_kind(
    expr: &Expr,
    enclosing: vesper_core::numeric::IntegerKind,
    lookup: &ConstantLookup<'_>,
) -> Option<vesper_core::numeric::IntegerKind> {
    use vesper_core::numeric::{Conversion, IntegerKind, conversion, is_shift, wrapping_shift};

    match &expr.kind {
        ExprKind::Literal(Literal::Int(n)) => Some(IntegerKind::default_for(*n)),
        ExprKind::Name(name) => {
            let entry = lookup(name, &expr.span)?;
            entry.integer_kind.or(entry.untyped.then_some(enclosing))
        }
        ExprKind::Call {
            callee,
            types,
            args,
        } if types.is_empty()
            && args.is_empty()
            && callee.span.is_empty()
            && let ExprKind::Name(name) = &callee.kind
            && name.starts_with(CONST_PREFIX) =>
        {
            let entry = lookup(name, &expr.span)?;
            entry.integer_kind.or(entry.untyped.then_some(enclosing))
        }
        ExprKind::Block { statements, tail } if statements.is_empty() => {
            inferred_constant_integer_kind(tail.as_deref()?, enclosing, lookup)
        }
        ExprKind::Unary(op, operand) if matches!(op.as_str(), "-" | "~") => {
            inferred_constant_integer_kind(operand, enclosing, lookup)
        }
        ExprKind::Unary(op, _) => match conversion(op)? {
            (Conversion::Widen, kind) => Some(kind),
            _ => None,
        },
        ExprKind::Binary(op, left, right) => {
            if !is_shift(op)
                && wrapping_shift(op).is_none()
                && plain_integer_literal(left).is_some()
                && plain_integer_literal(right).is_none()
            {
                inferred_constant_integer_kind(right, enclosing, lookup)
            } else {
                inferred_constant_integer_kind(left, enclosing, lookup)
            }
        }
        _ => None,
    }
}

/// The integer a constant initializer spells: a literal or a negated one.
fn int_value(e: &Expr) -> Option<i128> {
    match &e.kind {
        ExprKind::Literal(Literal::Int(n)) => Some(*n),
        ExprKind::Unary(op, v) if op == "-" => int_value(v)?.checked_neg(),
        ExprKind::Unary(op, v)
            if let Some((vesper_core::numeric::Conversion::Widen, kind)) =
                vesper_core::numeric::conversion(op)
                && matches!(
                    kind,
                    vesper_core::numeric::IntegerKind::U8 | vesper_core::numeric::IntegerKind::U32
                ) =>
        {
            let scalar = int_value(v)?;
            kind.fits(scalar).then_some(scalar)
        }
        ExprKind::Block {
            statements,
            tail: Some(t),
        } if statements.is_empty() => int_value(t),
        _ => None,
    }
}

/// The literal value of a module constant's function, for use in patterns.
/// Includes checked nonnegative integer expressions on one-word kinds.
pub fn const_literal(f: &Function) -> Option<Literal> {
    const_literal_with(&f.result, f.body.as_ref()?, &|_, _| None)
}

fn const_literal_with(
    declared_type: &Type,
    body: &Expr,
    lookup: &ConstantLookup<'_>,
) -> Option<Literal> {
    if let ExprKind::Block { statements, tail } = &body.kind {
        let tail = tail.as_deref()?;
        if statements.is_empty() {
            return const_literal_with(declared_type, tail, lookup);
        }
        let mut bindings = std::collections::BTreeMap::<&str, TypedConstantLiteral>::new();
        for statement in statements {
            let Statement::Let {
                pat:
                    Pattern {
                        kind: PatternKind::Bind(name),
                        ..
                    },
                ty,
                value,
                mutable: false,
            } = statement
            else {
                return None;
            };
            // Keep the pre-checker's type context for each binding explicit.
            if ty != declared_type {
                return None;
            }
            let scoped = |name: &str, span: &Span| {
                bindings.get(name).cloned().or_else(|| lookup(name, span))
            };
            let literal = const_literal_with(ty, value, &scoped)?;
            bindings.insert(name.as_str(), TypedConstantLiteral::new(literal, ty));
        }
        let scoped =
            |name: &str, span: &Span| bindings.get(name).cloned().or_else(|| lookup(name, span));
        return const_literal_with(declared_type, tail, &scoped);
    }
    if let Some(kind) = vesper_core::numeric::IntegerKind::from_type(declared_type)
        && (kind.signed() || !kind.wide())
    {
        return fold_typed_integer(body, kind, lookup).map(Literal::Int);
    }
    if let Some(n) = int_value(body) {
        return Some(Literal::Int(n));
    }
    if *declared_type == Type::Infer {
        let lookup_int = |name: &str, span: &Span| {
            let entry = lookup(name, span)?;
            match entry.literal {
                Literal::Int(n) if entry.untyped => u64::try_from(n).ok(),
                _ => None,
            }
        };
        return fold_untyped_integer(body, &lookup_int).map(|n| Literal::Int(i128::from(n)));
    }
    if declared_type.name() == "bool" {
        return constant_boolean(body, lookup).map(Literal::Bool);
    }
    match &body.kind {
        ExprKind::Literal(l @ (Literal::Bool(_) | Literal::WideInt(_))) => Some(l.clone()),
        _ => None,
    }
}

fn constant_boolean(expr: &Expr, lookup: &ConstantLookup<'_>) -> Option<bool> {
    match &expr.kind {
        ExprKind::Literal(Literal::Bool(value)) => Some(*value),
        ExprKind::Name(name) => match lookup(name, &expr.span)?.literal {
            Literal::Bool(value) => Some(value),
            _ => None,
        },
        ExprKind::Call {
            callee,
            types,
            args,
        } if types.is_empty()
            && args.is_empty()
            && callee.span.is_empty()
            && let ExprKind::Name(name) = &callee.kind =>
        {
            match lookup(name, &expr.span)?.literal {
                Literal::Bool(value) => Some(value),
                _ => None,
            }
        }
        ExprKind::Block { .. } => match const_literal_with(&Type::named("bool"), expr, lookup)? {
            Literal::Bool(value) => Some(value),
            _ => None,
        },
        ExprKind::Unary(op, value) if op == "!" => Some(!constant_boolean(value, lookup)?),
        ExprKind::Binary(op, left, right) => {
            // Fold only valid constant operands, even if the result is known
            // from the left operand.
            let left = constant_boolean(left, lookup)?;
            let right = constant_boolean(right, lookup)?;
            match op.as_str() {
                "&&" => Some(left && right),
                "||" => Some(left || right),
                "==" => Some(left == right),
                "!=" => Some(left != right),
                _ => None,
            }
        }
        _ => None,
    }
}

/// The function name prefix of a module constant `const NAME: T = e;`.
pub const CONST_PREFIX: &str = "const$";
/// A symbolic array length, resolved before a type reaches the checker.
pub const ARRAY_LENGTH_MARKER: &str = "$array_length";
/// The largest `N` of an array type `[T; N]` or literal `[x; N]`.
pub const MAX_ARRAY_LENGTH: usize = 1 << 16;
/// Maximum number of type nodes materialized by symbolic arrays in a module.
pub const ARRAY_EXPANSION_LIMIT: usize = 1 << 20;
/// The binding a repeated array operand `[f(); N]` is evaluated into.
pub const ARRAY_SPLAT_BINDING: &str = "$splat";

/// The scalar elements of a value of type `t`, through nested tuples.
fn has_symbolic_array(ty: &Type) -> bool {
    match ty {
        Type::Named(name, args) => {
            name == ARRAY_LENGTH_MARKER || args.iter().any(has_symbolic_array)
        }
        Type::Tuple(items) => items.iter().any(has_symbolic_array),
        Type::Function {
            params,
            result,
            effects,
            ..
        } => {
            params.iter().any(|(_, ty)| has_symbolic_array(ty))
                || has_symbolic_array(result)
                || effects
                    .instances
                    .iter()
                    .flat_map(|e| &e.args)
                    .any(has_symbolic_array)
        }
        Type::Row(effects) => effects
            .instances
            .iter()
            .flat_map(|e| &e.args)
            .any(has_symbolic_array),
        Type::Infer | Type::IntLiteral(_) | Type::PartITerm(_) => false,
    }
}

pub fn type_expansion_nodes(t: &Type) -> usize {
    fn count<'a>(types: impl IntoIterator<Item = &'a Type>) -> usize {
        types.into_iter().fold(0, |total, ty| {
            total.saturating_add(type_expansion_nodes(ty))
        })
    }
    let children = match t {
        Type::Named(_, args) | Type::Tuple(args) => count(args),
        Type::Function {
            params,
            result,
            effects,
            ..
        } => count(params.iter().map(|(_, ty)| ty))
            .saturating_add(type_expansion_nodes(result))
            .saturating_add(count(
                effects.instances.iter().flat_map(|effect| &effect.args),
            )),
        Type::Row(effects) => count(effects.instances.iter().flat_map(|effect| &effect.args)),
        Type::IntLiteral(_) | Type::Infer | Type::PartITerm(_) => 0,
    };
    1usize.saturating_add(children)
}

pub fn type_leaves(t: &Type) -> usize {
    match t {
        Type::Tuple(ts) => ts
            .iter()
            .fold(0usize, |n, t| n.saturating_add(type_leaves(t)))
            .max(1),
        _ => 1,
    }
}

/// The scalar elements of an array literal operand, through nested tuples
/// and the tails of blocks.
fn expr_leaves(e: &Expr) -> usize {
    match &e.kind {
        ExprKind::Tuple(es) => es
            .iter()
            .fold(0usize, |n, e| n.saturating_add(expr_leaves(e)))
            .max(1),
        ExprKind::Block { tail: Some(t), .. } => expr_leaves(t),
        _ => 1,
    }
}

/// Whether `e` is built from literals and names by operators only, so a
/// copy of it evaluates to the same value and keeps its contextual type
/// (`[-1.0; 2]` as `[f32; 2]`).
fn pure_operand(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Literal(_) | ExprKind::Name(_) => true,
        ExprKind::Unary(op, v) => op != "*" && pure_operand(v),
        ExprKind::Binary(_, a, b) => pure_operand(a) && pure_operand(b),
        _ => false,
    }
}

/// `[value; n]` as the `n`-tuple of `value`.
fn splat(value: Expr, n: usize, span: Span) -> ExprKind {
    if pure_operand(&value) {
        return ExprKind::Tuple(vec![value; n]);
    }
    let name = Expr {
        kind: ExprKind::Name(ARRAY_SPLAT_BINDING.into()),
        span: value.span.clone(),
    };
    ExprKind::Block {
        statements: vec![Statement::Let {
            pat: Pattern {
                integer_kind: None,
                float_kind: None,
                kind: PatternKind::Bind(ARRAY_SPLAT_BINDING.into()),
                span: value.span.clone(),
            },
            ty: Type::Infer,
            value,
            mutable: false,
        }],
        tail: Some(Box::new(Expr {
            kind: ExprKind::Tuple(vec![name; n]),
            span,
        })),
    }
}

/// Folds scalar constant initializers, rewrites untyped value-enum member reads
/// to literals, and rewrites match patterns naming literal constants into those
/// literals. Typed constant reads remain direct `ExprKind::Name` references.
/// Returns whether the module declares a constant.
pub fn lower_const_uses(module: &mut Module) -> bool {
    let known = local_constant_values(&module.items);
    let consts = module
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Constant(c) => Some((
                c.name.clone(),
                ConstUse {
                    function: String::new(),
                    literal: known.get(&c.name).cloned(),
                    untyped: c.ty == Type::Infer,
                },
            )),
            Item::Function(f) if f.name.starts_with(CONST_PREFIX) => Some((
                f.name[CONST_PREFIX.len()..].to_owned(),
                ConstUse {
                    function: f.name.clone(),
                    literal: known.get(&f.name).cloned(),
                    untyped: f.result == Type::Infer,
                },
            )),
            _ => None,
        })
        .collect::<std::collections::BTreeMap<_, _>>();
    if consts.is_empty() {
        return false;
    }
    for item in &mut module.items {
        match item {
            Item::Constant(c) => {
                if let Some(literal) = known.get(&c.name) {
                    fold_constant_value(c, literal);
                }
            }
            Item::Function(f) => {
                if let Some(literal) = known.get(&f.name) {
                    fold_constant_body(f, literal);
                }
            }
            _ => {}
        }
    }
    lower_const_names(module, &consts);
    true
}

/// Use the checked scalar result as the constant's initializer expression.
pub fn fold_constant_value(c: &mut crate::ast::ConstantDecl, literal: &Literal) {
    let signed =
        vesper_core::numeric::IntegerKind::from_type(&c.ty).is_some_and(|kind| kind.signed());
    if computed_constant(&c.value, signed) && !has_constant_bindings(&c.value) {
        c.value.kind = ExprKind::Literal(literal.clone());
    }
}

/// Use the checked scalar result as the initializer's tail expression (legacy adapter format).
pub fn fold_constant_body(f: &mut Function, literal: &Literal) {
    let Some(body) = &mut f.body else { return };
    let ExprKind::Block {
        statements,
        tail: Some(tail),
    } = &mut body.kind
    else {
        return;
    };
    let signed =
        vesper_core::numeric::IntegerKind::from_type(&f.result).is_some_and(|kind| kind.signed());
    if statements.is_empty() && computed_constant(tail, signed) && !has_constant_bindings(tail) {
        tail.kind = ExprKind::Literal(literal.clone());
    }
}

// Keep nested lexical bindings available to the ordinary type checker.
fn has_constant_bindings(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::Block { statements, tail } => {
            !statements.is_empty() || tail.as_deref().is_some_and(has_constant_bindings)
        }
        ExprKind::Unary(_, operand) => has_constant_bindings(operand),
        ExprKind::Binary(_, left, right) => {
            has_constant_bindings(left) || has_constant_bindings(right)
        }
        _ => false,
    }
}

// A literal or its fixed-kind wrapper must still be checked as written.
fn computed_constant(expr: &Expr, signed: bool) -> bool {
    match &expr.kind {
        ExprKind::Name(_) | ExprKind::Call { .. } | ExprKind::Binary(..) => true,
        // Only the signed evaluator has validated the intermediate values
        // of unary arithmetic. Keep the unsigned initializer for checking.
        ExprKind::Unary(operator, _) => {
            operator == "!" || (signed && matches!(operator.as_str(), "-" | "~"))
        }
        ExprKind::Block {
            statements,
            tail: Some(tail),
        } if statements.is_empty() => computed_constant(tail, signed),
        _ => false,
    }
}

/// One constant as [`lower_const_names`] rewrites its uses: its optional
/// legacy adapter function name (empty for direct `Item::Constant`),
/// its literal value (if any) and whether it is an untyped value enum
/// member (result type `_`), whose uses are the literal itself.
#[derive(Debug, Clone)]
pub struct ConstUse {
    pub function: String,
    pub literal: Option<Literal>,
    pub untyped: bool,
}

/// Rewrites the uses of the constants `consts` across every item of `module`:
/// an untyped value enum member becomes its literal, a legacy adapter constant
/// (non-empty `function`) becomes a call, and a field-less constructor pattern
/// of a literal constant becomes that literal. Direct `Item::Constant` reads
/// stay `ExprKind::Name`.
pub fn lower_const_names(
    module: &mut Module,
    consts: &std::collections::BTreeMap<String, ConstUse>,
) {
    let mut rewrite = |e: &mut Expr| {
        if let ExprKind::Name(n) = &e.kind
            && let Some(ConstUse {
                untyped: true,
                literal: Some(l),
                ..
            }) = consts.get(n)
        {
            // An untyped value enum member is its literal, typed by context.
            e.kind = ExprKind::Literal(l.clone());
        } else if let ExprKind::Name(n) = &e.kind
            && let Some(ConstUse { function, .. }) = consts.get(n)
            && !function.is_empty()
        {
            // Legacy adapter path: rewrite to a parameterless call.
            e.kind = ExprKind::Call {
                callee: Box::new(Expr {
                    kind: ExprKind::Name(function.clone()),
                    span: e.span.start..e.span.start,
                }),
                types: vec![],
                args: vec![],
            };
        } else {
            for p in patterns_of(e) {
                const_patterns(p, consts);
            }
        }
    };
    for item in &mut module.items {
        match item {
            Item::Function(f) => function_exprs(f, &mut rewrite),
            Item::Constant(c) => walk_exprs(&mut c.value, &mut rewrite),
            Item::Impl { methods, .. } => {
                for f in methods {
                    function_exprs(f, &mut rewrite);
                }
            }
            Item::Conformance(c) => {
                for f in &mut c.methods {
                    function_exprs(f, &mut rewrite);
                }
            }
            Item::Trait(t) => {
                for f in &mut t.methods {
                    function_exprs(f, &mut rewrite);
                }
            }
            Item::Adt(_) | Item::Effect(_) => {}
        }
    }
}

/// The patterns an expression binds or matches directly: `let` patterns
/// of a block, match arms, a `for` pattern and handler patterns.
fn patterns_of(e: &mut Expr) -> Vec<&mut Pattern> {
    match &mut e.kind {
        ExprKind::Block { statements, .. } => statements
            .iter_mut()
            .filter_map(|s| match s {
                Statement::Let { pat, .. } => Some(pat),
                Statement::Expr(_) => None,
            })
            .collect(),
        ExprKind::Match { arms, .. } => arms.iter_mut().map(|(p, _)| p).collect(),
        ExprKind::For { pat, .. } => vec![pat],
        ExprKind::Handle {
            state, ret, ops, ..
        } => state
            .iter_mut()
            .map(|(p, _)| p)
            .chain(ret.pats.iter_mut())
            .chain(ops.iter_mut().flat_map(|c| c.pats.iter_mut()))
            .collect(),
        _ => vec![],
    }
}

/// A pattern with every field-less constructor that names a literal
/// constant replaced by the literal.
fn const_patterns(p: &mut Pattern, consts: &std::collections::BTreeMap<String, ConstUse>) {
    match &mut p.kind {
        PatternKind::Constructor {
            name,
            fields,
            named: false,
        } if fields.is_empty() => {
            if let Some(ConstUse {
                literal: Some(l), ..
            }) = consts.get(name.as_str())
            {
                p.kind = PatternKind::Literal(l.clone());
            }
        }
        PatternKind::Constructor { fields, .. } => {
            for (_, p) in fields {
                const_patterns(p, consts);
            }
        }
        PatternKind::Tuple(ps) => {
            for p in ps {
                const_patterns(p, consts);
            }
        }
        PatternKind::Range { first, last, .. } => {
            const_patterns(first, consts);
            const_patterns(last, consts);
        }
        PatternKind::Wild | PatternKind::Bind(_) | PatternKind::Literal(_) => {}
    }
}

fn function_exprs(f: &mut Function, g: &mut dyn FnMut(&mut Expr)) {
    if let Some(body) = &mut f.body {
        walk_exprs(body, g);
    }
}

/// Applies `g` to every expression of `e`, children first.
/// Puts a function's region parameters (`fn f[r: Region](..)`) in its effect
/// row as `r: Region` capabilities, ahead of the row's own members and in
/// declaration order; a parameter the row already names stays where the row
/// puts it. Call-site region arguments bind these capabilities in row order.
fn region_parameters_into_row(effects: &mut Effects, regions: Vec<String>) {
    let mut missing: Vec<Effect> = Vec::new();
    for label in regions {
        let named = |e: &Effect| e.name == REGION_EFFECT && e.label.as_deref() == Some(&label);
        if !effects.instances.iter().any(named) && !missing.iter().any(named) {
            missing.push(Effect {
                label: Some(label),
                name: REGION_EFFECT.into(),
                args: vec![],
            });
        }
    }
    if !missing.is_empty() {
        missing.append(&mut effects.instances);
        effects.instances = missing;
    }
}

pub fn walk_exprs(e: &mut Expr, g: &mut dyn FnMut(&mut Expr)) {
    match &mut e.kind {
        ExprKind::Literal(_) | ExprKind::Name(_) | ExprKind::Continue => {}
        ExprKind::Tuple(es) => es.iter_mut().for_each(|e| walk_exprs(e, g)),
        ExprKind::Struct { fields, .. } => fields.iter_mut().for_each(|(_, e)| walk_exprs(e, g)),
        ExprKind::Block { statements, tail } => {
            for s in statements {
                match s {
                    Statement::Let { value, .. } | Statement::Expr(value) => walk_exprs(value, g),
                }
            }
            if let Some(t) = tail {
                walk_exprs(t, g);
            }
        }
        ExprKind::Call { callee, args, .. } => {
            walk_exprs(callee, g);
            for a in args {
                walk_exprs(&mut a.expr, g);
            }
        }
        ExprKind::Field(b, _) | ExprKind::Try(b) | ExprKind::Unary(_, b) => walk_exprs(b, g),
        ExprKind::Index(a, b) | ExprKind::Binary(_, a, b) | ExprKind::Assign(_, a, b) => {
            walk_exprs(a, g);
            walk_exprs(b, g);
        }
        ExprKind::If {
            condition,
            then,
            otherwise,
        } => {
            walk_exprs(condition, g);
            walk_exprs(then, g);
            if let Some(o) = otherwise {
                walk_exprs(o, g);
            }
        }
        ExprKind::Match { value, arms } => {
            walk_exprs(value, g);
            for (_, a) in arms {
                walk_exprs(a, g);
            }
        }
        ExprKind::Closure { body, .. } => walk_exprs(body, g),
        ExprKind::Handle {
            state,
            body,
            ret,
            ops,
            ..
        } => {
            if let Some((_, s)) = state {
                walk_exprs(s, g);
            }
            walk_exprs(body, g);
            walk_exprs(&mut ret.body, g);
            for op in ops {
                walk_exprs(&mut op.body, g);
            }
        }
        k @ (ExprKind::Loop(_)
        | ExprKind::For { .. }
        | ExprKind::Range { .. }
        | ExprKind::Break(_)
        | ExprKind::Return(_)) => {
            for c in k.control_children_mut().into_iter().flatten() {
                walk_exprs(c, g);
            }
        }
    }
    g(e);
}
