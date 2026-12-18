//! Sealed, bounded Expr quotations. Expr is a grammar category, not a type proof.
use crate::{
    Delim, Expansion, ExpansionId, ForgeError, GeneratedToken, HostToken, HygieneHost,
    InvocationSite, Origin, PackageId, Quotation, QuoteItem, ReportedSpan, ResolvedFragment,
    SessionId, TokenKind,
};
use std::{fmt, ops::Range, sync::Arc};

#[cfg(not(vesper_port))]
compile_error!(
    "typed Expr quotations lex with the Vesper port: build vesper-forge with its default \
     `vesper-port` feature"
);

/// The class of one token of a typed Expr source, from the Vesper lexer
/// (vesper/src/typed_lex.ves).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LexClass {
    /// Whitespace, comments, a byte-order mark or a shebang.
    Trivia,
    /// The end of input.
    Eof,
    /// A lowercase identifier.
    Lower,
    /// The `self` keyword.
    SelfKw,
    /// Another identifier-like word: `Upper`, `let`, `true`, `false`.
    Word,
    Int,
    String,
    LParen,
    RParen,
    LBrace,
    RBrace,
    /// `::`, `,`, `;` or `=`.
    Punct,
    /// Any token a typed Expr does not support.
    Other,
}
use LexClass as K;

/// One token of a typed Expr source: its class and byte span.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Token {
    pub(crate) kind: LexClass,
    pub(crate) span: Range<usize>,
}

/// Identifies one function of a source whose header and body the caller
/// parsed (see [`FunctionSyntax`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FunctionId(pub usize);

/// The most parameters a function header may have for body resolution.
pub const MAX_FUNCTION_PARAMETERS: usize = 32;

/// One parameter of a parsed function header.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParameterSyntax {
    /// The parameter name as written.
    pub name: String,
    /// The whole parameter, from its pass keyword to its type.
    pub span: Range<usize>,
    /// The span of the name inside the parameter.
    pub name_span: Range<usize>,
    /// Whether the parameter is projected (`inout a.b`); unsupported here.
    pub projected: bool,
}

/// What `resolve_expr_function_body` needs of a parsed function: the source
/// it was parsed from, its header and body spans, and its parameters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FunctionSyntax {
    /// The exact source text the spans index.
    pub source: String,
    /// The function this describes.
    pub function: FunctionId,
    /// The span of the header, up to the body's opening brace.
    pub header_span: Range<usize>,
    /// The span of the body, braces included.
    pub body_span: Range<usize>,
    /// Whether the header declares generics (unsupported here).
    pub generic: bool,
    pub parameters: Vec<ParameterSyntax>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TypedLimits {
    pub max_slots: usize,
    pub max_input_tokens: usize,
    pub max_input_bytes: usize,
    pub max_output_tokens: usize,
    pub max_output_bytes: usize,
    pub max_scope_entries: usize,
    pub max_slot_occurrences: usize,
    pub max_depth: usize,
    pub max_metadata_bytes: usize,
    pub max_work: usize,
}
impl Default for TypedLimits {
    fn default() -> Self {
        Self {
            max_slots: 64,
            max_input_tokens: 16384,
            max_input_bytes: 128 * 1024,
            max_output_tokens: 32768,
            max_output_bytes: 256 * 1024,
            max_scope_entries: 262144,
            max_slot_occurrences: 4096,
            max_depth: 48,
            max_metadata_bytes: 1024 * 1024,
            max_work: 16 * 1024 * 1024,
        }
    }
}
impl TypedLimits {
    pub const HARD: Self = Self {
        max_slots: 64,
        max_input_tokens: 65536,
        max_input_bytes: 1024 * 1024,
        max_output_tokens: 65536,
        max_output_bytes: 1024 * 1024,
        max_scope_entries: 262144,
        max_slot_occurrences: 4096,
        max_depth: 128,
        max_metadata_bytes: 16 * 1024 * 1024,
        max_work: 128 * 1024 * 1024,
    };
    #[cfg(vesper_port)]
    pub fn validate(self) -> Result<(), TypedError> {
        if crate::port::typed_limits_valid(self) {
            Ok(())
        } else {
            Err(TypedError::InvalidLimits)
        }
    }

    #[cfg(not(vesper_port))]
    pub fn validate(self) -> Result<(), TypedError> {
        self.validate_rust()
    }

    #[cfg(any(test, not(vesper_port)))]
    fn validate_rust(self) -> Result<(), TypedError> {
        let h = Self::HARD;
        for (n, max) in [
            (self.max_slots, h.max_slots),
            (self.max_input_tokens, h.max_input_tokens),
            (self.max_input_bytes, h.max_input_bytes),
            (self.max_output_tokens, h.max_output_tokens),
            (self.max_output_bytes, h.max_output_bytes),
            (self.max_scope_entries, h.max_scope_entries),
            (self.max_slot_occurrences, h.max_slot_occurrences),
            (self.max_depth, h.max_depth),
            (self.max_metadata_bytes, h.max_metadata_bytes),
            (self.max_work, h.max_work),
        ] {
            if n == 0 || n > max {
                return Err(TypedError::InvalidLimits);
            }
        }
        Ok(())
    }
}
#[derive(Debug)]
pub enum TypedError {
    InvalidLimits,
    Budget(&'static str),
    InvalidSpan,
    Lexical,
    Unsupported,
    Category,
    Foreign,
    SourceMismatch,
    Slot,
    Structural,
    Forge(ForgeError),
}
impl fmt::Display for TypedError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "typed Expr quotation: {self:?}")
    }
}
impl std::error::Error for TypedError {}
impl From<ForgeError> for TypedError {
    fn from(e: ForgeError) -> Self {
        Self::Forge(e)
    }
}
#[derive(Debug)]
pub struct TypedBudget {
    limits: TypedLimits,
    remaining: usize,
    metadata_used: usize,
    scopes_used: usize,
}
impl TypedBudget {
    pub fn new(limits: TypedLimits) -> Result<Self, TypedError> {
        limits.validate()?;
        Ok(Self {
            limits,
            remaining: limits.max_work,
            metadata_used: 0,
            scopes_used: 0,
        })
    }
    pub fn limits(&self) -> TypedLimits {
        self.limits
    }
    #[cfg(vesper_port)]
    pub fn used(&self) -> usize {
        crate::port::typed_budget_used(self.limits.max_work, self.remaining)
    }

    #[cfg(not(vesper_port))]
    pub fn used(&self) -> usize {
        self.used_rust()
    }

    #[cfg(any(test, not(vesper_port)))]
    fn used_rust(&self) -> usize {
        self.limits.max_work - self.remaining
    }
    pub fn remaining(&self) -> usize {
        self.remaining
    }
    pub fn remaining_work(&self) -> usize {
        self.remaining
    }
    #[cfg(vesper_port)]
    pub fn charge_work(&mut self, n: usize) -> Result<(), TypedError> {
        match crate::port::typed_budget_charge_work(self.remaining, n) {
            Some(next) => {
                self.remaining = next;
                Ok(())
            }
            None => {
                self.remaining = 0;
                Err(TypedError::Budget("work"))
            }
        }
    }

    #[cfg(not(vesper_port))]
    pub fn charge_work(&mut self, n: usize) -> Result<(), TypedError> {
        self.charge_work_rust(n)
    }

    #[cfg(any(test, not(vesper_port)))]
    fn charge_work_rust(&mut self, n: usize) -> Result<(), TypedError> {
        if n > self.remaining {
            self.remaining = 0;
            return Err(TypedError::Budget("work"));
        }
        self.remaining -= n;
        Ok(())
    }
    #[cfg(feature = "sandbox-transport")]
    pub(crate) fn charge_metadata(&mut self, n: usize) -> Result<(), TypedError> {
        self.metadata(n)
    }
    #[cfg(vesper_port)]
    fn parse(&mut self, n: usize) -> Result<(), TypedError> {
        match crate::port::typed_budget_parse(self.remaining, n) {
            Ok(next) => {
                self.remaining = next;
                Ok(())
            }
            Err(zero_remaining) => {
                if zero_remaining {
                    self.remaining = 0;
                }
                Err(TypedError::Budget("work"))
            }
        }
    }

    #[cfg(not(vesper_port))]
    fn parse(&mut self, n: usize) -> Result<(), TypedError> {
        self.parse_rust(n)
    }

    #[cfg(any(test, not(vesper_port)))]
    fn parse_rust(&mut self, n: usize) -> Result<(), TypedError> {
        self.charge_work_rust(
            n.checked_add(1)
                .and_then(|x| x.checked_mul(x))
                .ok_or(TypedError::Budget("work"))?,
        )
    }
    fn metadata(&mut self, n: usize) -> Result<(), TypedError> {
        #[cfg(vesper_port)]
        let ok = crate::port::typed_budget_metadata_ok(
            self.metadata_used,
            n,
            self.limits.max_metadata_bytes,
        );
        #[cfg(not(vesper_port))]
        let ok = self
            .metadata_used
            .checked_add(n)
            .is_some_and(|total| total <= self.limits.max_metadata_bytes);
        if !ok {
            return Err(TypedError::Budget("metadata"));
        }
        self.metadata_used += n;
        self.charge_work(n)
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TokenProvenance {
    Source {
        span: Range<usize>,
    },
    Generated {
        expansion: ExpansionId,
        reported_span: Option<ReportedSpan>,
    },
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExprShape {
    Ref {
        tokens: Vec<usize>,
    },
    Literal {
        token: usize,
    },
    Tuple {
        open: usize,
        close: usize,
        values: Vec<ExprShape>,
    },
    Call {
        callee: Box<ExprShape>,
        open: usize,
        close: usize,
        args: Vec<ExprShape>,
    },
    Block {
        open: usize,
        close: usize,
        statements: Vec<ExprStatement>,
        tail: Option<Box<ExprShape>>,
    },
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExprStatement {
    Let { binder: usize, value: ExprShape },
    Expr(ExprShape),
}
#[derive(Debug)]
pub struct ExprSource {
    owner: Arc<()>,
    session: SessionId,
    package: PackageId,
    source: Arc<str>,
    tokens: Vec<Token>,
}
impl ExprSource {
    /// Check the source identity and the package whose ceiling applies
    /// before dispatching a component, including calls without inputs.
    pub fn validate_invocation(
        &self,
        host: &HygieneHost,
        site: InvocationSite,
        inputs: &[ExprInput],
    ) -> Result<(), TypedError> {
        owner(&self.owner, host)?;
        let caller = match site {
            InvocationSite::Source(package) => package,
            InvocationSite::Expansion(parent) => host.expansion(parent)?.root_caller,
        };
        if self.package != caller || inputs.iter().any(|i| !Arc::ptr_eq(&self.source, &i.source)) {
            return Err(TypedError::SourceMismatch);
        }
        Ok(())
    }

    pub fn original_source(&self) -> &str {
        &self.source
    }
}
#[derive(Debug)]
pub struct ExprInput {
    owner: Arc<()>,
    session: SessionId,
    source: Arc<str>,
    tokens: Vec<HostToken>,
    provenance: Vec<TokenProvenance>,
    shape: ExprShape,
}
impl ExprInput {
    pub fn tokens(&self) -> &[HostToken] {
        &self.tokens
    }
    pub fn provenance(&self) -> &[TokenProvenance] {
        &self.provenance
    }
    pub fn original_source(&self) -> &str {
        &self.source
    }
}
#[derive(Debug)]
pub struct ExprSlot {
    expansion: ExpansionId,
    index: u32,
}
impl ExprSlot {
    pub fn expansion(&self) -> ExpansionId {
        self.expansion
    }
    pub fn index(&self) -> u32 {
        self.index
    }
}
#[derive(Debug)]
pub struct ExprExpansion {
    alive: Arc<std::sync::atomic::AtomicBool>,
    slots: Vec<ExprSlot>,
    owner: Arc<()>,
    expansion: Expansion,
    inputs: Vec<ExprInput>,
    source: Option<Arc<str>>,
}
impl Drop for ExprExpansion {
    fn drop(&mut self) {
        self.alive
            .store(false, std::sync::atomic::Ordering::Relaxed);
    }
}
impl ExprExpansion {
    /// Validates this sealed expansion against its current, live host arena.
    pub fn validate_host(&self, host: &HygieneHost) -> Result<(), TypedError> {
        owner(&self.owner, host)?;
        if !self.alive.load(std::sync::atomic::Ordering::Relaxed) {
            return Err(ForgeError::ExpansionClosed(self.id()).into());
        }
        host.expansion(self.id())?;
        Ok(())
    }
    pub fn slots(&self) -> &[ExprSlot] {
        &self.slots
    }
    pub fn id(&self) -> ExpansionId {
        self.expansion.id
    }
    pub fn inputs(&self) -> &[ExprInput] {
        &self.inputs
    }
}
#[derive(Clone, Debug)]
pub enum ExprQuoteItem {
    Generated(GeneratedToken),
    InputSlot(u32),
}
#[derive(Debug)]
pub struct ExprQuotation {
    items: Vec<ExprQuoteItem>,
}
impl ExprQuotation {
    pub fn items(&self) -> &[ExprQuoteItem] {
        &self.items
    }
}
#[derive(Debug)]
pub struct ExpandedExpr {
    owner: Arc<()>,
    session: SessionId,
    source: Option<Arc<str>>,
    tokens: Vec<HostToken>,
    provenance: Vec<TokenProvenance>,
    shape: ExprShape,
}
impl ExpandedExpr {
    pub fn tokens(&self) -> &[HostToken] {
        &self.tokens
    }
    pub fn provenance(&self) -> &[TokenProvenance] {
        &self.provenance
    }
    pub fn shape(&self) -> &ExprShape {
        &self.shape
    }
}
#[derive(Debug)]
pub struct ResolvedBody {
    owner: Arc<()>,
    session: SessionId,
    source: Arc<str>,
    fragment: ResolvedFragment,
    shape: ExprShape,
    provenance: Vec<TokenProvenance>,
    function: Option<FunctionId>,
    parameters: Vec<ResolvedParameter>,
}
/// Actual header binding retained by sealed whole-function resolution.
/// No caller or guest can construct a parameter binding record.
#[derive(Debug)]
pub struct ResolvedParameter {
    ordinal: usize,
    name_span: Range<usize>,
    token: usize,
    binder: crate::BinderId,
}
impl ResolvedParameter {
    pub fn ordinal(&self) -> usize {
        self.ordinal
    }
    pub fn name_span(&self) -> &Range<usize> {
        &self.name_span
    }
    pub fn token(&self) -> usize {
        self.token
    }
    pub fn binder(&self) -> crate::BinderId {
        self.binder
    }
}
impl ResolvedBody {
    pub fn function_id(&self) -> Option<FunctionId> {
        self.function
    }
    pub fn parameters(&self) -> &[ResolvedParameter] {
        &self.parameters
    }
    pub fn into_fragment(self) -> ResolvedFragment {
        self.fragment
    }
    pub fn validate_host(&self, host: &HygieneHost) -> Result<(), TypedError> {
        owner(&self.owner, host)
    }
    pub fn session(&self) -> SessionId {
        self.session
    }
    pub fn original_source(&self) -> &str {
        &self.source
    }
    pub fn fragment(&self) -> &ResolvedFragment {
        &self.fragment
    }
    pub fn shape(&self) -> &ExprShape {
        &self.shape
    }
    pub fn provenance(&self) -> &[TokenProvenance] {
        &self.provenance
    }
}

#[cfg(vesper_port)]
fn add(a: usize, b: usize) -> Result<usize, TypedError> {
    crate::port::quote_checked_add(a, b).ok_or(TypedError::Budget("overflow"))
}
#[cfg(not(vesper_port))]
fn add(a: usize, b: usize) -> Result<usize, TypedError> {
    add_rust(a, b)
}
#[cfg(any(test, not(vesper_port)))]
fn add_rust(a: usize, b: usize) -> Result<usize, TypedError> {
    a.checked_add(b).ok_or(TypedError::Budget("overflow"))
}
#[cfg(vesper_port)]
fn cap(n: usize, max: usize, name: &'static str) -> Result<(), TypedError> {
    if crate::port::quote_bound(n, max) {
        Ok(())
    } else {
        Err(TypedError::Budget(name))
    }
}
#[cfg(not(vesper_port))]
fn cap(n: usize, max: usize, name: &'static str) -> Result<(), TypedError> {
    cap_rust(n, max, name)
}
#[cfg(any(test, not(vesper_port)))]
fn cap_rust(n: usize, max: usize, name: &'static str) -> Result<(), TypedError> {
    if n > max {
        Err(TypedError::Budget(name))
    } else {
        Ok(())
    }
}
#[cfg(vesper_port)]
fn mapped(k: K) -> Result<TokenKind, TypedError> {
    let code = match k {
        K::Lower | K::SelfKw | K::Word => crate::port::LEX_KIND_IDENT,
        K::Int => crate::port::LEX_KIND_INT,
        K::String => crate::port::LEX_KIND_STRING,
        K::LParen => crate::port::LEX_KIND_LPAREN,
        K::RParen => crate::port::LEX_KIND_RPAREN,
        K::LBrace => crate::port::LEX_KIND_LBRACE,
        K::RBrace => crate::port::LEX_KIND_RBRACE,
        K::Punct => crate::port::LEX_KIND_PUNCT,
        _ => crate::port::LEX_KIND_UNSUPPORTED,
    };
    crate::port::typed_mapped_kind(code).ok_or(TypedError::Unsupported)
}
#[cfg(not(vesper_port))]
fn mapped(k: K) -> Result<TokenKind, TypedError> {
    mapped_rust(k)
}
#[cfg(any(test, not(vesper_port)))]
fn mapped_rust(k: K) -> Result<TokenKind, TypedError> {
    Ok(match k {
        K::Lower | K::SelfKw | K::Word => TokenKind::Ident,
        K::Int => TokenKind::Int,
        K::String => TokenKind::Str,
        K::LParen => TokenKind::Open(Delim::Paren),
        K::RParen => TokenKind::Close(Delim::Paren),
        K::LBrace => TokenKind::Open(Delim::Brace),
        K::RBrace => TokenKind::Close(Delim::Brace),
        K::Punct => TokenKind::Punct,
        _ => return Err(TypedError::Unsupported),
    })
}
fn lexical(kind: TokenKind, text: &str) -> Result<(), TypedError> {
    let l = match crate::port::typed_lex(text, TypedLimits::HARD.max_input_bytes, 4, 2) {
        crate::port::TypedLex::Clean(tokens) => tokens,
        _ => return Err(TypedError::Lexical),
    };
    if l.len() != 2 || l[0].span != (0..text.len()) || mapped(l[0].kind).ok() != Some(kind) {
        return Err(TypedError::Lexical);
    }
    if kind == TokenKind::Int {
        let n = text.replace('_', "");
        let parsed = if n.starts_with("0x") || n.starts_with("0X") {
            u64::from_str_radix(&n[2..], 16)
        } else {
            n.parse::<u64>()
        };
        parsed.map_err(|_| TypedError::Lexical)?;
    }
    if kind == TokenKind::Str && !crate::port::typed_string_ok(text) {
        return Err(TypedError::Lexical);
    }
    Ok(())
}
#[derive(Clone, Debug, PartialEq, Eq)]
enum Node {
    Ref(Vec<usize>),
    Lit(usize),
    Slot(u32),
    Tuple {
        open: usize,
        close: usize,
        values: Vec<Node>,
    },
    Call {
        callee: Box<Node>,
        open: usize,
        close: usize,
        args: Vec<Node>,
    },
    Block {
        open: usize,
        close: usize,
        statements: Vec<Stmt>,
        tail: Option<Box<Node>>,
    },
}
#[derive(Clone, Debug, PartialEq, Eq)]
enum Stmt {
    Let { binder: usize, value: Node },
    Expr(Node),
}
struct View<'a> {
    kind: Option<TokenKind>,
    text: &'a str,
    slot: Option<u32>,
}
/// Bytes the parser reserves from the metadata budget per tuple element: the
/// parser's node, the shape, the lexical term and the four structural fences.
/// The Vesper parser charges these sizes (the Rust ones, so the budget is the
/// one the Rust parser enforced).
const TUPLE_ELEMENT_BYTES: usize = std::mem::size_of::<Node>()
    + std::mem::size_of::<ExprShape>()
    + std::mem::size_of::<crate::syntax::Term>()
    + 4 * std::mem::size_of::<Sem>();
/// Bytes of work charged per value moved when a tuple's vector grows.
const TUPLE_NODE_BYTES: usize = std::mem::size_of::<Node>();

fn parse_kind(t: &View<'_>) -> u64 {
    use crate::port::*;
    match t.kind {
        None => PARSE_KIND_SLOT,
        Some(TokenKind::Ident) => PARSE_KIND_IDENT,
        Some(TokenKind::Int) => PARSE_KIND_INT,
        Some(TokenKind::Str) => PARSE_KIND_STR,
        Some(TokenKind::Open(Delim::Paren)) => PARSE_KIND_OPEN_PAREN,
        Some(TokenKind::Close(Delim::Paren)) => PARSE_KIND_CLOSE_PAREN,
        Some(TokenKind::Open(Delim::Brace)) => PARSE_KIND_OPEN_BRACE,
        Some(TokenKind::Close(Delim::Brace)) => PARSE_KIND_CLOSE_BRACE,
        Some(TokenKind::Punct) => PARSE_KIND_PUNCT,
        // No lexer class maps to a bracket; the parser sees it as a token it
        // cannot start or continue an expression with.
        Some(TokenKind::Open(Delim::Bracket) | TokenKind::Close(Delim::Bracket)) => {
            PARSE_KIND_OTHER
        }
    }
}

/// Rebuilds the tree from the parser's post-order rows.
fn decode(rows: &[u64]) -> Result<Node, TypedError> {
    use crate::port::*;
    let mut nodes: Vec<Node> = Vec::new();
    let mut statements: Vec<Stmt> = Vec::new();
    let mut at = 0;
    let word = |i: usize| {
        rows.get(i)
            .map(|w| *w as usize)
            .ok_or(TypedError::Structural)
    };
    let pop = |nodes: &mut Vec<Node>| nodes.pop().ok_or(TypedError::Structural);
    while at < rows.len() {
        let tag = rows[at];
        at += 1;
        match tag {
            PARSE_ROW_REF => {
                let count = word(at + PARSE_REF_COUNT)?;
                let tokens = (0..count)
                    .map(|i| word(at + PARSE_REF_TOKENS + i))
                    .collect::<Result<_, _>>()?;
                at += PARSE_REF_TOKENS + count;
                nodes.push(Node::Ref(tokens));
            }
            PARSE_ROW_LIT => {
                nodes.push(Node::Lit(word(at + PARSE_ATOM_TOKEN)?));
                at += PARSE_ATOM_WORDS;
            }
            PARSE_ROW_SLOT => {
                nodes.push(Node::Slot(word(at + PARSE_ATOM_TOKEN)? as u32));
                at += PARSE_ATOM_WORDS;
            }
            PARSE_ROW_TUPLE => {
                let open = word(at + PARSE_LIST_OPEN)?;
                let close = word(at + PARSE_LIST_CLOSE)?;
                let count = word(at + PARSE_LIST_COUNT)?;
                at += PARSE_LIST_WORDS;
                let values = nodes.split_off(
                    nodes
                        .len()
                        .checked_sub(count)
                        .ok_or(TypedError::Structural)?,
                );
                nodes.push(Node::Tuple {
                    open,
                    close,
                    values,
                });
            }
            PARSE_ROW_CALL => {
                let open = word(at + PARSE_LIST_OPEN)?;
                let close = word(at + PARSE_LIST_CLOSE)?;
                let count = word(at + PARSE_LIST_COUNT)?;
                at += PARSE_LIST_WORDS;
                let args = nodes.split_off(
                    nodes
                        .len()
                        .checked_sub(count)
                        .ok_or(TypedError::Structural)?,
                );
                let callee = Box::new(pop(&mut nodes)?);
                nodes.push(Node::Call {
                    callee,
                    open,
                    close,
                    args,
                });
            }
            PARSE_ROW_LET => {
                let binder = word(at + PARSE_ATOM_TOKEN)?;
                at += PARSE_ATOM_WORDS;
                statements.push(Stmt::Let {
                    binder,
                    value: pop(&mut nodes)?,
                });
            }
            PARSE_ROW_EXPR => statements.push(Stmt::Expr(pop(&mut nodes)?)),
            PARSE_ROW_BLOCK => {
                let open = word(at + PARSE_BLOCK_OPEN)?;
                let close = word(at + PARSE_BLOCK_CLOSE)?;
                let count = word(at + PARSE_BLOCK_COUNT)?;
                let has_tail = word(at + PARSE_BLOCK_TAIL)?;
                at += PARSE_BLOCK_WORDS;
                let tail = if has_tail == 0 {
                    None
                } else {
                    Some(Box::new(pop(&mut nodes)?))
                };
                let statements = statements.split_off(
                    statements
                        .len()
                        .checked_sub(count)
                        .ok_or(TypedError::Structural)?,
                );
                nodes.push(Node::Block {
                    open,
                    close,
                    statements,
                    tail,
                });
            }
            _ => return Err(TypedError::Structural),
        }
    }
    match (nodes.pop(), nodes.is_empty() && statements.is_empty()) {
        (Some(node), true) => Ok(node),
        _ => Err(TypedError::Structural),
    }
}

fn parse(tokens: &[View<'_>], budget: &mut TypedBudget) -> Result<Node, TypedError> {
    use crate::port::*;
    budget.parse(tokens.len())?;
    let mut words = Vec::with_capacity(tokens.len() * PARSE_TOKEN_WORDS);
    let mut text = Vec::new();
    for t in tokens {
        words.extend([
            parse_kind(t),
            u64::from(t.slot.unwrap_or(0)),
            text.len() as u64,
            t.text.len() as u64,
        ]);
        text.extend_from_slice(t.text.as_bytes());
    }
    let parsed = typed_parse(
        &words,
        &text,
        budget.limits.max_depth,
        budget.remaining,
        budget.metadata_used,
        budget.limits.max_metadata_bytes,
        TUPLE_ELEMENT_BYTES,
        TUPLE_NODE_BYTES,
    );
    budget.remaining = parsed.remaining;
    budget.metadata_used = parsed.metadata_used;
    match parsed.status {
        PARSE_OK => decode(&parsed.rows),
        PARSE_CATEGORY => Err(TypedError::Category),
        PARSE_DEPTH => Err(TypedError::Budget("depth")),
        PARSE_METADATA => Err(TypedError::Budget("metadata")),
        PARSE_WORK => Err(TypedError::Budget("work")),
        _ => Err(TypedError::Structural),
    }
}
fn shape(node: Node) -> Result<ExprShape, TypedError> {
    Ok(match node {
        Node::Ref(tokens) => ExprShape::Ref { tokens },
        Node::Lit(token) => ExprShape::Literal { token },
        Node::Slot(_) => return Err(TypedError::Slot),
        Node::Tuple {
            open,
            close,
            values,
        } => ExprShape::Tuple {
            open,
            close,
            values: values.into_iter().map(shape).collect::<Result<_, _>>()?,
        },
        Node::Call {
            callee,
            open,
            close,
            args,
        } => ExprShape::Call {
            callee: Box::new(shape(*callee)?),
            open,
            close,
            args: args.into_iter().map(shape).collect::<Result<_, _>>()?,
        },
        Node::Block {
            open,
            close,
            statements,
            tail,
        } => ExprShape::Block {
            open,
            close,
            statements: statements
                .into_iter()
                .map(|s| {
                    Ok(match s {
                        Stmt::Let { binder, value } => ExprStatement::Let {
                            binder,
                            value: shape(value)?,
                        },
                        Stmt::Expr(n) => ExprStatement::Expr(shape(n)?),
                    })
                })
                .collect::<Result<_, TypedError>>()?,
            tail: tail.map(|n| shape(*n).map(Box::new)).transpose()?,
        },
    })
}
fn views<'a>(host: &'a HygieneHost, tokens: &[HostToken]) -> Vec<View<'a>> {
    tokens
        .iter()
        .map(|t| View {
            kind: Some(t.kind()),
            text: host.text(t.text()),
            slot: None,
        })
        .collect()
}
fn owner(id: &Arc<()>, host: &HygieneHost) -> Result<(), TypedError> {
    if Arc::ptr_eq(id, &host.typed_owner) {
        Ok(())
    } else {
        Err(TypedError::Foreign)
    }
}
/// Diagnostics the lexer may report for an imported source before it stops.
const IMPORT_MAX_DIAGNOSTICS: usize = 128;
fn source_range(source: &ExprSource, span: Range<usize>) -> Result<Vec<&Token>, TypedError> {
    if span.start > span.end || source.source.get(span.clone()).is_none() {
        return Err(TypedError::InvalidSpan);
    }
    let start = source.tokens.partition_point(|t| t.span.start < span.start);
    let end = source
        .tokens
        .partition_point(|t| t.kind != K::Eof && t.span.end <= span.end);
    if start >= end
        || source.tokens[start].span.start != span.start
        || source.tokens[end - 1].span.end != span.end
    {
        return Err(TypedError::InvalidSpan);
    }
    Ok(source.tokens[start..end]
        .iter()
        .filter(|t| t.kind != K::Trivia)
        .collect())
}
fn cost(host: &HygieneHost, tokens: &[HostToken]) -> Result<(usize, usize), TypedError> {
    let mut bytes = 0;
    let mut scopes = 0;
    for t in tokens {
        bytes = add(bytes, host.text(t.text()).len())?;
        scopes = add(scopes, t.scopes().len())?;
    }
    Ok((bytes, scopes))
}
fn check_cost(
    n: usize,
    bytes: usize,
    scopes: usize,
    budget: &mut TypedBudget,
) -> Result<(), TypedError> {
    let l = budget.limits;
    cap(n, l.max_output_tokens, "output tokens")?;
    cap(bytes, l.max_output_bytes, "output bytes")?;
    let scope_total = add(budget.scopes_used, scopes)?;
    cap(scope_total, l.max_scope_entries, "scope entries")?;
    budget.scopes_used = scope_total;
    let nodes = n.checked_mul(256).ok_or(TypedError::Budget("metadata"))?;
    let scope_bytes = scopes
        .checked_mul(32)
        .ok_or(TypedError::Budget("metadata"))?;
    budget.metadata(add(nodes, add(bytes, scope_bytes)?)?)
}
impl HygieneHost {
    /// Imports original UTF-8 bytes with the actual Vesper lexer; no fixture lexer or source wrapper.
    pub fn import_expr_source(
        &mut self,
        package: PackageId,
        source: &str,
        budget: &mut TypedBudget,
    ) -> Result<ExprSource, TypedError> {
        cap(source.len(), budget.limits.max_input_bytes, "input bytes")?;
        budget.charge_work(source.len())?;
        let lexer_bound = source
            .len()
            .checked_add(1)
            .ok_or(TypedError::Budget("metadata"))?
            .min(budget.limits.max_input_tokens + 1);
        budget.metadata(add(
            source.len(),
            lexer_bound
                .checked_mul(32)
                .ok_or(TypedError::Budget("metadata"))?,
        )?)?;
        let tokens = match crate::port::typed_lex(
            source,
            budget.limits.max_input_bytes,
            budget.limits.max_input_tokens,
            IMPORT_MAX_DIAGNOSTICS,
        ) {
            crate::port::TypedLex::Clean(tokens) => tokens,
            crate::port::TypedLex::Limited => return Err(TypedError::Budget("input tokens")),
            crate::port::TypedLex::Refused | crate::port::TypedLex::Diagnostics => {
                return Err(TypedError::Lexical);
            }
        };
        self.module_scope(package)?;
        Ok(ExprSource {
            owner: Arc::clone(&self.typed_owner),
            session: self.session(),
            package,
            source: Arc::from(source),
            tokens,
        })
    }
    fn source_tokens(
        &mut self,
        source: &ExprSource,
        span: Range<usize>,
        budget: &mut TypedBudget,
    ) -> Result<(Vec<HostToken>, Vec<TokenProvenance>), TypedError> {
        owner(&source.owner, self)?;
        if source.session != self.session() {
            return Err(TypedError::Foreign);
        }
        budget.metadata(
            source
                .tokens
                .len()
                .checked_mul(32)
                .ok_or(TypedError::Budget("metadata"))?,
        )?;
        let selected = source_range(source, span)?;
        cap(
            selected.len(),
            budget.limits.max_input_tokens,
            "input tokens",
        )?;
        let mut bytes = 0;
        for t in &selected {
            let text = &source.source[t.span.clone()];
            mapped(t.kind)?;
            bytes = add(bytes, text.len())?;
        }
        check_cost(selected.len(), bytes, selected.len(), budget)?;
        let scope = self.module_scope(source.package)?;
        let mut tokens = Vec::with_capacity(selected.len());
        let mut provenance = Vec::with_capacity(selected.len());
        for t in selected {
            let text = &source.source[t.span.clone()];
            let kind = mapped(t.kind)?;
            lexical(kind, text)?;
            tokens.push(HostToken {
                kind,
                text: self.intern(text)?,
                scopes: crate::ScopeSet::single(scope),
                origin: Origin::Source {
                    package: source.package,
                },
                claimed_def: None,
                reported_span: None,
            });
            provenance.push(TokenProvenance::Source {
                span: t.span.clone(),
            });
        }
        Ok((tokens, provenance))
    }
    pub fn expr_input(
        &mut self,
        source: &ExprSource,
        span: Range<usize>,
        budget: &mut TypedBudget,
    ) -> Result<ExprInput, TypedError> {
        let (tokens, provenance) = self.source_tokens(source, span, budget)?;
        let node = parse(&views(self, &tokens), budget)?;
        let shape = shape(node)?;
        Ok(ExprInput {
            owner: Arc::clone(&self.typed_owner),
            session: self.session(),
            source: Arc::clone(&source.source),
            tokens,
            provenance,
            shape,
        })
    }
    /// Compile real quotation tokens. Parameter names refer to actual source ranges, not guest identities.
    pub fn expr_quotation(
        &mut self,
        source: &ExprSource,
        macro_def: crate::DefId,
        span: Range<usize>,
        parameters: &[Range<usize>],
        budget: &mut TypedBudget,
    ) -> Result<ExprQuotation, TypedError> {
        owner(&source.owner, self)?;
        budget.metadata(
            source
                .tokens
                .len()
                .checked_mul(32)
                .ok_or(TypedError::Budget("metadata"))?,
        )?;
        cap(parameters.len(), budget.limits.max_slots, "slots")?;
        budget.metadata(
            source
                .tokens
                .len()
                .checked_mul(32)
                .ok_or(TypedError::Budget("metadata"))?,
        )?;
        let selected = source_range(source, span)?;
        budget.metadata(
            selected
                .len()
                .checked_mul(256)
                .ok_or(TypedError::Budget("metadata"))?,
        )?;
        let mut names = Vec::new();
        for p in parameters {
            let n = source
                .source
                .get(p.clone())
                .ok_or(TypedError::InvalidSpan)?;
            lexical(TokenKind::Ident, n)?;
            if names.contains(&n) {
                return Err(TypedError::Slot);
            }
            names.push(n);
        }
        let mut items = Vec::new();
        let mut i = 0;
        while i < selected.len() {
            let t = selected[i];
            let text = &source.source[t.span.clone()];
            if text == "$" {
                i += 1;
                let t = selected.get(i).ok_or(TypedError::Slot)?;
                let name = &source.source[t.span.clone()];
                let slot = names
                    .iter()
                    .position(|n| *n == name)
                    .ok_or(TypedError::Slot)?;
                items.push(ExprQuoteItem::InputSlot(
                    u32::try_from(slot).map_err(|_| TypedError::Slot)?,
                ));
            } else {
                let kind = mapped(t.kind)?;
                lexical(kind, text)?;
                items.push(ExprQuoteItem::Generated(GeneratedToken::new(kind, text)));
            }
            i += 1;
        }
        let tree = template(&items, parameters.len(), budget)?;
        pre_resolve(self, macro_def, &tree, &mut items, budget)?;
        Ok(ExprQuotation { items })
    }
    pub fn begin_expr_expansion(
        &mut self,
        macro_def: crate::DefId,
        site: InvocationSite,
        inputs: Vec<ExprInput>,
        budget: &mut TypedBudget,
    ) -> Result<ExprExpansion, TypedError> {
        cap(inputs.len(), budget.limits.max_slots, "slots")?;
        let mut count = 0;
        let mut bytes = 0;
        let mut scopes = 0;
        let mut source: Option<Arc<str>> = None;
        for input in &inputs {
            owner(&input.owner, self)?;
            if input.session != self.session() {
                return Err(TypedError::Foreign);
            }
            if let Some(s) = &source {
                if !Arc::ptr_eq(s, &input.source) {
                    return Err(TypedError::SourceMismatch);
                }
            } else {
                source = Some(Arc::clone(&input.source));
            }
            count = add(count, input.tokens.len())?;
            let (b, s) = cost(self, &input.tokens)?;
            bytes = add(bytes, b)?;
            scopes = add(scopes, s)?;
        }
        cap(count, budget.limits.max_input_tokens, "input tokens")?;
        cap(bytes, budget.limits.max_input_bytes, "input bytes")?;
        check_cost(count, bytes, scopes, budget)?;
        budget.charge_work(self.typed_retire_count())?;
        self.retire_typed_expansions();
        let args = inputs.iter().map(|i| i.tokens.clone()).collect();
        let expansion = self.begin_expansion(macro_def, site, args)?;
        let alive = Arc::new(std::sync::atomic::AtomicBool::new(true));
        self.typed_bind_expansion(expansion.id, Arc::clone(&alive))?;
        let slots = (0..inputs.len())
            .map(|i| ExprSlot {
                expansion: expansion.id,
                index: i as u32,
            })
            .collect();
        Ok(ExprExpansion {
            alive,
            slots,
            owner: Arc::clone(&self.typed_owner),
            expansion,
            inputs,
            source,
        })
    }
    pub fn abandon_expr(&mut self, expansion: ExprExpansion) -> Result<(), TypedError> {
        owner(&expansion.owner, self)?;
        self.abandon(expansion.id())?;
        Ok(())
    }
    pub fn finish_expr(
        &mut self,
        expansion: ExprExpansion,
        items: &[ExprQuoteItem],
        budget: &mut TypedBudget,
    ) -> Result<ExpandedExpr, TypedError> {
        owner(&expansion.owner, self)?;
        let id = expansion.id();
        let result = self.finish_expr_inner(&expansion, items, budget);
        if result.is_err() {
            self.reject_expr(id)?;
        }
        result
    }
    fn finish_expr_inner(
        &mut self,
        expansion: &ExprExpansion,
        items: &[ExprQuoteItem],
        budget: &mut TypedBudget,
    ) -> Result<ExpandedExpr, TypedError> {
        let node = template(items, expansion.inputs.len(), budget)?;
        let mut n = 0;
        let mut bytes = 0;
        let mut scopes = 0;
        let mut occurrences = 0;
        for item in items {
            match item {
                ExprQuoteItem::Generated(g) => {
                    n = add(n, 1)?;
                    bytes = add(bytes, g.text.len())?;
                    scopes = add(scopes, 2)?;
                }
                ExprQuoteItem::InputSlot(i) => {
                    occurrences = add(occurrences, 1)?;
                    cap(
                        occurrences,
                        budget.limits.max_slot_occurrences,
                        "slot occurrences",
                    )?;
                    let input = expansion.inputs.get(*i as usize).ok_or(TypedError::Slot)?;
                    let (b, s) = cost(self, &input.tokens)?;
                    n = add(n, add(input.tokens.len(), 2)?)?;
                    bytes = add(bytes, add(b, 2)?)?;
                    scopes = add(scopes, add(s, 4)?)?;
                }
            }
        }
        check_cost(n, bytes, scopes, budget)?;
        let expected = canonical_template(&node, items, &expansion.inputs, self)?;
        let mut q = Quotation {
            items: Vec::with_capacity(n),
        };
        let mut provenance = Vec::with_capacity(n);
        for item in items {
            match item {
                ExprQuoteItem::Generated(g) => {
                    q.items.push(QuoteItem::Token(g.clone()));
                    provenance.push(TokenProvenance::Generated {
                        expansion: expansion.id(),
                        reported_span: g.reported_span,
                    });
                }
                ExprQuoteItem::InputSlot(i) => {
                    let i = *i as usize;
                    q.items.push(QuoteItem::Token(GeneratedToken::new(
                        TokenKind::Open(Delim::Paren),
                        "(",
                    )));
                    provenance.push(TokenProvenance::Generated {
                        expansion: expansion.id(),
                        reported_span: None,
                    });
                    q.items
                        .push(QuoteItem::Splice(expansion.expansion.splices[i]));
                    provenance.extend(expansion.inputs[i].provenance.iter().cloned());
                    q.items.push(QuoteItem::Token(GeneratedToken::new(
                        TokenKind::Close(Delim::Paren),
                        ")",
                    )));
                    provenance.push(TokenProvenance::Generated {
                        expansion: expansion.id(),
                        reported_span: None,
                    });
                }
            }
        }
        let tokens = self.finish_quotation(expansion.id(), &q)?;
        let actual = parse(&views(self, &tokens), budget)?;
        let shape = shape(actual)?;
        if canonical_shape(&shape, self, &tokens) != expected {
            return Err(TypedError::Structural);
        }
        Ok(ExpandedExpr {
            owner: Arc::clone(&self.typed_owner),
            session: self.session(),
            source: expansion.source.clone(),
            tokens,
            provenance,
            shape,
        })
    }
}
fn template(
    items: &[ExprQuoteItem],
    slots: usize,
    budget: &mut TypedBudget,
) -> Result<Node, TypedError> {
    cap(
        items.len(),
        budget.limits.max_output_tokens,
        "quotation items",
    )?;
    budget.metadata(
        items
            .len()
            .checked_mul(256)
            .ok_or(TypedError::Budget("metadata"))?,
    )?;
    let mut bytes = 0;
    let mut tokens = Vec::with_capacity(items.len());
    for item in items {
        match item {
            ExprQuoteItem::Generated(g) => {
                bytes = add(bytes, g.text.len())?;
                cap(bytes, budget.limits.max_output_bytes, "output bytes")?;
                budget.charge_work(
                    g.text
                        .len()
                        .checked_mul(4)
                        .ok_or(TypedError::Budget("work"))?,
                )?;
                lexical(g.kind, &g.text)?;
                tokens.push(View {
                    kind: Some(g.kind),
                    text: &g.text,
                    slot: None,
                });
            }
            ExprQuoteItem::InputSlot(i) => {
                if *i as usize >= slots {
                    return Err(TypedError::Slot);
                }
                tokens.push(View {
                    kind: None,
                    text: "",
                    slot: Some(*i),
                });
            }
        }
    }
    parse(&tokens, budget)
}
#[derive(Debug, PartialEq, Eq)]
enum Sem {
    Tag(u8),
    Text(String),
}
fn emit_shape(n: &ExprShape, host: &HygieneHost, tokens: &[HostToken], out: &mut Vec<Sem>) {
    match n {
        ExprShape::Ref { tokens: path } => {
            out.push(Sem::Tag(1));
            for i in path {
                out.push(Sem::Text(host.text(tokens[*i].text()).to_owned()));
            }
            out.push(Sem::Tag(2));
        }
        ExprShape::Literal { token } => {
            out.push(Sem::Tag(3));
            out.push(Sem::Text(host.text(tokens[*token].text()).to_owned()));
        }
        ExprShape::Tuple { values, .. } => {
            out.push(Sem::Tag(13));
            for value in values {
                out.push(Sem::Tag(14));
                emit_shape(value, host, tokens, out);
            }
            out.push(Sem::Tag(15));
        }
        ExprShape::Call { callee, args, .. } => {
            out.push(Sem::Tag(4));
            emit_shape(callee, host, tokens, out);
            for a in args {
                out.push(Sem::Tag(5));
                emit_shape(a, host, tokens, out)
            }
            out.push(Sem::Tag(6));
        }
        ExprShape::Block {
            statements, tail, ..
        } => {
            out.push(Sem::Tag(7));
            for s in statements {
                match s {
                    ExprStatement::Let { binder, value } => {
                        out.push(Sem::Tag(8));
                        out.push(Sem::Text(host.text(tokens[*binder].text()).to_owned()));
                        emit_shape(value, host, tokens, out)
                    }
                    ExprStatement::Expr(e) => {
                        out.push(Sem::Tag(9));
                        emit_shape(e, host, tokens, out)
                    }
                }
            }
            if let Some(t) = tail {
                out.push(Sem::Tag(10));
                emit_shape(t, host, tokens, out)
            } else {
                out.push(Sem::Tag(11))
            }
            out.push(Sem::Tag(12));
        }
    }
}
fn canonical_shape(n: &ExprShape, host: &HygieneHost, tokens: &[HostToken]) -> Vec<Sem> {
    let mut out = Vec::new();
    emit_shape(n, host, tokens, &mut out);
    out
}
fn canonical_template(
    n: &Node,
    items: &[ExprQuoteItem],
    inputs: &[ExprInput],
    host: &HygieneHost,
) -> Result<Vec<Sem>, TypedError> {
    fn text(items: &[ExprQuoteItem], i: usize) -> Result<String, TypedError> {
        match &items[i] {
            ExprQuoteItem::Generated(g) => Ok(g.text.clone()),
            _ => Err(TypedError::Slot),
        }
    }
    fn emit(
        n: &Node,
        items: &[ExprQuoteItem],
        inputs: &[ExprInput],
        host: &HygieneHost,
        out: &mut Vec<Sem>,
    ) -> Result<(), TypedError> {
        match n {
            Node::Ref(path) => {
                out.push(Sem::Tag(1));
                for i in path {
                    out.push(Sem::Text(text(items, *i)?))
                }
                out.push(Sem::Tag(2));
            }
            Node::Lit(i) => {
                out.push(Sem::Tag(3));
                out.push(Sem::Text(text(items, *i)?));
            }
            Node::Slot(i) => {
                let input = inputs.get(*i as usize).ok_or(TypedError::Slot)?;
                emit_shape(&input.shape, host, &input.tokens, out);
            }
            Node::Tuple { values, .. } => {
                out.push(Sem::Tag(13));
                for value in values {
                    out.push(Sem::Tag(14));
                    emit(value, items, inputs, host, out)?;
                }
                out.push(Sem::Tag(15));
            }
            Node::Call { callee, args, .. } => {
                out.push(Sem::Tag(4));
                emit(callee, items, inputs, host, out)?;
                for a in args {
                    out.push(Sem::Tag(5));
                    emit(a, items, inputs, host, out)?
                }
                out.push(Sem::Tag(6));
            }
            Node::Block {
                statements, tail, ..
            } => {
                out.push(Sem::Tag(7));
                for s in statements {
                    match s {
                        Stmt::Let { binder, value } => {
                            out.push(Sem::Tag(8));
                            out.push(Sem::Text(text(items, *binder)?));
                            emit(value, items, inputs, host, out)?
                        }
                        Stmt::Expr(e) => {
                            out.push(Sem::Tag(9));
                            emit(e, items, inputs, host, out)?
                        }
                    }
                }
                if let Some(t) = tail {
                    out.push(Sem::Tag(10));
                    emit(t, items, inputs, host, out)?
                } else {
                    out.push(Sem::Tag(11));
                }
                out.push(Sem::Tag(12));
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    emit(n, items, inputs, host, &mut out)?;
    Ok(out)
}
fn to_term(
    n: &ExprShape,
    host: &mut HygieneHost,
    all_tokens: &[HostToken],
) -> Result<crate::syntax::Term, TypedError> {
    use crate::syntax::{Path, Term};
    Ok(match n {
        ExprShape::Ref { tokens } => {
            let name = tokens
                .iter()
                .map(|i| host.text(all_tokens[*i].text()))
                .collect::<Vec<_>>()
                .join("::");
            Term::Ref(Path {
                tokens: tokens.clone(),
                symbol: host.intern(&name)?,
            })
        }
        ExprShape::Literal { token } => Term::Lit(*token),
        ExprShape::Tuple { values, .. } => Term::Block(
            values
                .iter()
                .map(|value| to_term(value, host, all_tokens))
                .collect::<Result<_, _>>()?,
        ),
        ExprShape::Call {
            callee,
            open,
            close,
            args,
        } => Term::Call {
            callee: Box::new(to_term(callee, host, all_tokens)?),
            open: *open,
            close: *close,
            args: args
                .iter()
                .map(|a| to_term(a, host, all_tokens))
                .collect::<Result<_, _>>()?,
        },
        ExprShape::Block {
            statements, tail, ..
        } => {
            let mut body = if let Some(t) = tail {
                to_term(t, host, all_tokens)?
            } else {
                Term::Block(vec![])
            };
            for statement in statements.iter().rev() {
                body = match statement {
                    ExprStatement::Let { binder, value } => Term::Let {
                        binder: *binder,
                        value: Box::new(to_term(value, host, all_tokens)?),
                        body: Box::new(body),
                    },
                    ExprStatement::Expr(e) => {
                        Term::Block(vec![to_term(e, host, all_tokens)?, body])
                    }
                };
            }
            Term::Block(vec![body])
        }
    })
}
impl HygieneHost {
    /// Assemble only actual body ranges and sealed expression outputs, then resolve the whole body.
    pub fn resolve_expr_body(
        &mut self,
        source: &ExprSource,
        body: Range<usize>,
        replacements: Vec<(Range<usize>, ExpandedExpr)>,
        budget: &mut TypedBudget,
    ) -> Result<ResolvedBody, TypedError> {
        self.resolve_expr_body_inner(source, body, replacements, None, budget)
    }

    /// Resolve parameters from an actual sealed source header under this host.
    pub fn resolve_expr_function_body(
        &mut self,
        source: &ExprSource,
        syntax: &FunctionSyntax,
        replacements: Vec<(Range<usize>, ExpandedExpr)>,
        budget: &mut TypedBudget,
    ) -> Result<ResolvedBody, TypedError> {
        owner(&source.owner, self)?;
        if source.session != self.session() {
            return Err(TypedError::Foreign);
        }
        cap(
            source.source.len(),
            budget.limits.max_input_bytes,
            "input bytes",
        )?;
        budget.charge_work(source.source.len())?;
        if syntax.source != source.source.as_ref() {
            return Err(TypedError::SourceMismatch);
        }
        let spans: Vec<Range<usize>> = syntax
            .parameters
            .iter()
            .map(|p| p.name_span.clone())
            .collect();
        if syntax.generic || spans.len() > MAX_FUNCTION_PARAMETERS {
            return Err(TypedError::Unsupported);
        }
        cap(spans.len(), budget.limits.max_slots, "parameters")?;
        // Bound name comparisons, duplicate scans and source-token lookups
        // before observing header payloads or retaining parameter metadata.
        budget.charge_work(
            source
                .source
                .len()
                .checked_mul(add(spans.len(), 1)?)
                .ok_or(TypedError::Budget("work"))?,
        )?;
        if syntax.parameters.iter().any(|p| p.projected) {
            return Err(TypedError::Unsupported);
        }
        for (ordinal, (span, parameter)) in spans.iter().zip(&syntax.parameters).enumerate() {
            let index = source
                .tokens
                .partition_point(|token| token.span.start < span.start);
            if span.start < parameter.span.start
                || span.end > parameter.span.end
                || span.start < syntax.header_span.start
                || span.end > syntax.header_span.end
                || source.source.get(span.clone()) != Some(parameter.name.as_str())
                || source.tokens.get(index).is_none_or(|token| {
                    !matches!(token.kind, K::Lower | K::SelfKw) || token.span != *span
                })
                || syntax.parameters[..ordinal]
                    .iter()
                    .any(|p| p.name == parameter.name)
            {
                return Err(TypedError::Structural);
            }
        }
        self.resolve_expr_body_inner(
            source,
            syntax.body_span.clone(),
            replacements,
            Some((syntax.function, &spans)),
            budget,
        )
    }

    fn resolve_expr_body_inner(
        &mut self,
        source: &ExprSource,
        body: Range<usize>,
        mut replacements: Vec<(Range<usize>, ExpandedExpr)>,
        parameters: Option<(FunctionId, &[Range<usize>])>,
        budget: &mut TypedBudget,
    ) -> Result<ResolvedBody, TypedError> {
        owner(&source.owner, self)?;
        let parameter_spans = parameters.map_or(&[][..], |(_, spans)| spans);
        let parameter_count = parameter_spans.len();
        budget.metadata(
            parameter_count
                .checked_mul(
                    std::mem::size_of::<ResolvedParameter>() + std::mem::size_of::<usize>(),
                )
                .ok_or(TypedError::Budget("metadata"))?,
        )?;
        budget.metadata(
            source
                .tokens
                .len()
                .checked_mul(256)
                .ok_or(TypedError::Budget("metadata"))?,
        )?;
        cap(
            replacements.len(),
            budget.limits.max_slot_occurrences,
            "replacements",
        )?;
        let mut last = body.start;
        let mut n = 0;
        let mut bytes = 0;
        let mut scopes = 0;
        for (span, e) in &replacements {
            owner(&e.owner, self)?;
            if e.session != self.session()
                || span.start < last
                || span.end < span.start
                || span.end > body.end
            {
                return Err(TypedError::InvalidSpan);
            }
            if let Some(s) = &e.source
                && !Arc::ptr_eq(s, &source.source)
            {
                return Err(TypedError::SourceMismatch);
            }
            source_range(source, span.clone())?;
            let (b, s) = cost(self, &e.tokens)?;
            n = add(n, e.tokens.len())?;
            bytes = add(bytes, b)?;
            scopes = add(scopes, s)?;
            last = span.end;
        }
        // Preflight all untouched source tokens before constructing any output vectors.
        source_range(source, body.clone())?;
        let mut untouched = Vec::new();
        let mut cursor = body.start;
        for (span, _) in &replacements {
            if cursor < span.start {
                untouched.extend(source_range(source, cursor..span.start)?);
            }
            cursor = span.end;
        }
        if cursor < body.end {
            untouched.extend(source_range(source, cursor..body.end)?);
        }
        for t in &untouched {
            mapped(t.kind)?;
            n = add(n, 1)?;
            bytes = add(bytes, t.span.len())?;
            scopes = add(scopes, 1)?;
        }
        for span in parameter_spans {
            n = add(n, 1)?;
            bytes = add(bytes, span.len())?;
            scopes = add(scopes, 1)?;
        }
        check_cost(n, bytes, scopes, budget)?;
        let mut tokens = Vec::with_capacity(n);
        let mut provenance = Vec::with_capacity(n);
        let scope = self.module_scope(source.package)?;
        cursor = body.start;
        for (span, expanded) in replacements.drain(..) {
            append_source(
                self,
                source,
                cursor..span.start,
                scope,
                &mut tokens,
                &mut provenance,
            )?;
            tokens.extend(expanded.tokens);
            provenance.extend(expanded.provenance);
            cursor = span.end;
        }
        append_source(
            self,
            source,
            cursor..body.end,
            scope,
            &mut tokens,
            &mut provenance,
        )?;
        let shape = shape(parse(&views(self, &tokens), budget)?)?;
        if !matches!(shape, ExprShape::Block { .. }) {
            return Err(TypedError::Category);
        }
        budget.parse(tokens.len())?;
        cap(
            shape_facts(&shape, &token_symbols(&tokens))?.height,
            budget.limits.max_depth,
            "depth",
        )?;
        let mut parameter_tokens = Vec::with_capacity(parameter_count);
        for span in parameter_spans {
            parameter_tokens.push(tokens.len());
            append_source(
                self,
                source,
                span.clone(),
                scope,
                &mut tokens,
                &mut provenance,
            )?;
        }
        // Additional initial scope copies and parameter binding sets are
        // charged before the resolver allocates any such sets or contexts.
        let parameter_scope_entries = parameter_count
            .checked_mul(add(tokens.len(), parameter_count)?)
            .ok_or(TypedError::Budget("scope entries"))?;
        budget.metadata(
            parameter_scope_entries
                .checked_mul(32)
                .ok_or(TypedError::Budget("metadata"))?,
        )?;
        resolution_work(self, &shape, &tokens, parameter_count, budget)?;
        let term = to_term(&shape, self, &tokens)?;
        let scope_bound = tokens
            .len()
            .checked_mul(add(add(budget.limits.max_depth, parameter_count)?, 2)?)
            .ok_or(TypedError::Budget("scope entries"))?;
        cap(
            add(budget.scopes_used, scope_bound)?,
            budget.limits.max_scope_entries,
            "scope entries",
        )?;
        budget.scopes_used = add(budget.scopes_used, scope_bound)?;
        let fragment = self.resolve_preparsed_with_parameters(tokens, term, &parameter_tokens)?;
        if fragment
            .operations
            .iter()
            .any(|o| matches!(o.kind, crate::OperationKind::IndirectCall))
        {
            return Err(TypedError::Unsupported);
        }
        let mut resolved_parameters = Vec::with_capacity(parameter_count);
        for (ordinal, (&token, span)) in parameter_tokens.iter().zip(parameter_spans).enumerate() {
            // Seeded parameters are the first actual resolver binder records.
            let binder = fragment
                .binders
                .get(ordinal)
                .filter(|binder| binder.token == token)
                .ok_or(TypedError::Structural)?;
            resolved_parameters.push(ResolvedParameter {
                ordinal,
                name_span: span.clone(),
                token,
                binder: binder.id,
            });
        }
        Ok(ResolvedBody {
            owner: Arc::clone(&self.typed_owner),
            session: self.session(),
            source: Arc::clone(&source.source),
            fragment,
            shape,
            provenance,
            function: parameters.map(|(id, _)| id),
            parameters: resolved_parameters,
        })
    }
}
fn append_source(
    host: &mut HygieneHost,
    source: &ExprSource,
    span: Range<usize>,
    scope: crate::ScopeId,
    tokens: &mut Vec<HostToken>,
    provenance: &mut Vec<TokenProvenance>,
) -> Result<(), TypedError> {
    if span.is_empty() {
        return Ok(());
    }
    for t in source_range(source, span)? {
        let text = &source.source[t.span.clone()];
        let kind = mapped(t.kind)?;
        lexical(kind, text)?;
        tokens.push(HostToken {
            kind,
            text: host.intern(text)?,
            scopes: crate::ScopeSet::single(scope),
            origin: Origin::Source {
                package: source.package,
            },
            claimed_def: None,
            reported_span: None,
        });
        provenance.push(TokenProvenance::Source {
            span: t.span.clone(),
        });
    }
    Ok(())
}
fn pre_resolve(
    host: &mut HygieneHost,
    macro_def: crate::DefId,
    tree: &Node,
    items: &mut [ExprQuoteItem],
    budget: &mut TypedBudget,
) -> Result<(), TypedError> {
    let definition = host
        .registry()
        .definition(macro_def)
        .ok_or(ForgeError::UnknownDefinition(macro_def))?;
    if definition.kind != crate::DefKind::Macro {
        return Err(ForgeError::NotAMacro(macro_def).into());
    }
    let package = macro_def.package;
    let module = host.module_scope(package)?;
    fn text(items: &[ExprQuoteItem], i: usize) -> Result<&str, TypedError> {
        match &items[i] {
            ExprQuoteItem::Generated(g) => Ok(&g.text),
            _ => Err(TypedError::Slot),
        }
    }
    fn walk(
        host: &HygieneHost,
        module: crate::ScopeId,
        package: PackageId,
        n: &Node,
        items: &mut [ExprQuoteItem],
        locals: &mut Vec<String>,
        budget: &mut TypedBudget,
    ) -> Result<(), TypedError> {
        budget.charge_work(1)?;
        match n {
            Node::Ref(path) => {
                let name = path
                    .iter()
                    .map(|i| text(items, *i))
                    .collect::<Result<Vec<_>, _>>()?
                    .join("::");
                if path.len() == 1 && locals.contains(&name) {
                    return Ok(());
                }
                budget.charge_work(host.globals.len())?;
                let mut found = None;
                for g in &host.globals {
                    if g.scopes.iter().any(|s| s == module) && host.text(g.symbol) == name {
                        if found.is_some_and(|d| d != g.def) {
                            return Err(TypedError::Category);
                        }
                        host.registry().validate_claim(package, &name, g.def)?;
                        found = Some(g.def);
                    }
                }
                let def = found.ok_or(TypedError::Category)?;
                if let ExprQuoteItem::Generated(g) = &mut items[path[0]] {
                    g.claimed_def = Some(def);
                }
            }
            Node::Call { callee, args, .. } => {
                walk(host, module, package, callee, items, locals, budget)?;
                for a in args {
                    walk(host, module, package, a, items, locals, budget)?
                }
            }
            Node::Tuple { values, .. } => {
                for value in values {
                    walk(host, module, package, value, items, locals, budget)?;
                }
            }
            Node::Block {
                statements, tail, ..
            } => {
                let old = locals.len();
                for s in statements {
                    match s {
                        Stmt::Let { binder, value } => {
                            walk(host, module, package, value, items, locals, budget)?;
                            locals.push(text(items, *binder)?.to_owned());
                        }
                        Stmt::Expr(n) => walk(host, module, package, n, items, locals, budget)?,
                    }
                }
                if let Some(t) = tail {
                    walk(host, module, package, t, items, locals, budget)?
                }
                locals.truncate(old);
            }
            Node::Lit(_) | Node::Slot(_) => {}
        }
        Ok(())
    }
    walk(host, module, package, tree, items, &mut Vec::new(), budget)
}
/// The post-order rows of a shape, in the layout `typed_parse` answers with
/// (a shape has no slots).
fn encode_shape(n: &ExprShape, rows: &mut Vec<u64>) {
    use crate::port::*;
    match n {
        ExprShape::Ref { tokens } => {
            rows.push(PARSE_ROW_REF);
            rows.push(tokens.len() as u64);
            rows.extend(tokens.iter().map(|i| *i as u64));
        }
        ExprShape::Literal { token } => rows.extend([PARSE_ROW_LIT, *token as u64]),
        ExprShape::Tuple {
            open,
            close,
            values,
        } => {
            for value in values {
                encode_shape(value, rows);
            }
            rows.extend([
                PARSE_ROW_TUPLE,
                *open as u64,
                *close as u64,
                values.len() as u64,
            ]);
        }
        ExprShape::Call {
            callee,
            open,
            close,
            args,
        } => {
            encode_shape(callee, rows);
            for a in args {
                encode_shape(a, rows);
            }
            rows.extend([
                PARSE_ROW_CALL,
                *open as u64,
                *close as u64,
                args.len() as u64,
            ]);
        }
        ExprShape::Block {
            open,
            close,
            statements,
            tail,
        } => {
            for s in statements {
                match s {
                    ExprStatement::Let { binder, value } => {
                        encode_shape(value, rows);
                        rows.extend([PARSE_ROW_LET, *binder as u64]);
                    }
                    ExprStatement::Expr(e) => {
                        encode_shape(e, rows);
                        rows.push(PARSE_ROW_EXPR);
                    }
                }
            }
            if let Some(t) = tail {
                encode_shape(t, rows);
            }
            rows.extend([
                PARSE_ROW_BLOCK,
                *open as u64,
                *close as u64,
                statements.len() as u64,
                u64::from(tail.is_some()),
            ]);
        }
    }
}
/// The height of the term a shape lowers to, and the most `let` binders of
/// the shape that spell one name; `symbols` is the interned text of each
/// token the shape refers to.
fn shape_facts(shape: &ExprShape, symbols: &[u64]) -> Result<crate::port::TreeFacts, TypedError> {
    let mut rows = Vec::new();
    encode_shape(shape, &mut rows);
    crate::port::typed_tree_facts(&rows, symbols).ok_or(TypedError::Structural)
}
fn token_symbols(tokens: &[HostToken]) -> Vec<u64> {
    tokens.iter().map(|t| u64::from(t.text().0)).collect()
}
fn resolution_work(
    host: &HygieneHost,
    shape: &ExprShape,
    tokens: &[HostToken],
    parameters: usize,
    budget: &mut TypedBudget,
) -> Result<(), TypedError> {
    let globals = host.globals.len();
    charge_resolution_head_work(budget, globals, tokens.len())?;
    let global_duplicates = host
        .globals
        .iter()
        .map(|g| host.globals.iter().filter(|h| h.symbol == g.symbol).count())
        .max()
        .unwrap_or(0);
    let local_duplicates = shape_facts(shape, &token_symbols(tokens))?.local_duplicates;
    // Parameter names are distinct, so at most one more same-name binding is
    // a candidate. All parameter scans and added initial scope depth are paid.
    charge_resolution_tail_work(
        budget,
        tokens.len(),
        parameters,
        global_duplicates,
        local_duplicates,
    )
}

#[cfg(vesper_port)]
fn charge_resolution_head_work(
    budget: &mut TypedBudget,
    globals: usize,
    tokens_len: usize,
) -> Result<(), TypedError> {
    let status = crate::port::typed_resolution_head_status(
        budget.remaining,
        globals,
        budget.limits.max_input_tokens,
        tokens_len,
        std::mem::size_of::<usize>(),
        budget.metadata_used,
        budget.limits.max_metadata_bytes,
    );
    match status {
        crate::port::HEAD_OK => {
            let meta = tokens_len * std::mem::size_of::<usize>();
            budget.remaining -= globals * globals + meta;
            budget.metadata_used += meta;
            Ok(())
        }
        crate::port::HEAD_ERR_GLOBALS_CAP => Err(TypedError::Budget("global bindings")),
        crate::port::HEAD_ERR_WORK_OVERFLOW => Err(TypedError::Budget("work")),
        crate::port::HEAD_ERR_WORK_EXHAUSTED => {
            budget.remaining = 0;
            Err(TypedError::Budget("work"))
        }
        crate::port::HEAD_ERR_METADATA => {
            budget.remaining -= globals * globals;
            Err(TypedError::Budget("metadata"))
        }
        _ => {
            budget.metadata_used += tokens_len * std::mem::size_of::<usize>();
            budget.remaining = 0;
            Err(TypedError::Budget("work"))
        }
    }
}

#[cfg(not(vesper_port))]
fn charge_resolution_head_work(
    budget: &mut TypedBudget,
    globals: usize,
    tokens_len: usize,
) -> Result<(), TypedError> {
    charge_resolution_head_work_rust(budget, globals, tokens_len)
}

#[cfg(any(test, not(vesper_port)))]
fn charge_resolution_head_work_rust(
    budget: &mut TypedBudget,
    globals: usize,
    tokens_len: usize,
) -> Result<(), TypedError> {
    cap_rust(globals, budget.limits.max_input_tokens, "global bindings")?;
    budget.charge_work_rust(
        globals
            .checked_mul(globals)
            .ok_or(TypedError::Budget("work"))?,
    )?;
    let meta = tokens_len
        .checked_mul(std::mem::size_of::<usize>())
        .ok_or(TypedError::Budget("metadata"))?;
    if !budget
        .metadata_used
        .checked_add(meta)
        .is_some_and(|total| total <= budget.limits.max_metadata_bytes)
    {
        return Err(TypedError::Budget("metadata"));
    }
    budget.metadata_used += meta;
    budget.charge_work_rust(meta)
}

#[cfg(vesper_port)]
fn charge_resolution_tail_work(
    budget: &mut TypedBudget,
    tokens_len: usize,
    parameters: usize,
    global_duplicates: usize,
    local_duplicates: usize,
) -> Result<(), TypedError> {
    match crate::port::typed_resolution_tail_work(
        budget.remaining,
        tokens_len,
        parameters,
        global_duplicates,
        local_duplicates,
        budget.limits.max_depth,
    ) {
        Ok(next) => {
            budget.remaining = next;
            Ok(())
        }
        Err(zero_remaining) => {
            if zero_remaining {
                budget.remaining = 0;
            }
            Err(TypedError::Budget("work"))
        }
    }
}

#[cfg(not(vesper_port))]
fn charge_resolution_tail_work(
    budget: &mut TypedBudget,
    tokens_len: usize,
    parameters: usize,
    global_duplicates: usize,
    local_duplicates: usize,
) -> Result<(), TypedError> {
    charge_resolution_tail_work_rust(
        budget,
        tokens_len,
        parameters,
        global_duplicates,
        local_duplicates,
    )
}

#[cfg(any(test, not(vesper_port)))]
fn charge_resolution_tail_work_rust(
    budget: &mut TypedBudget,
    tokens_len: usize,
    parameters: usize,
    global_duplicates: usize,
    local_duplicates: usize,
) -> Result<(), TypedError> {
    budget.charge_work_rust(
        tokens_len
            .checked_mul(parameters)
            .ok_or(TypedError::Budget("work"))?,
    )?;
    let candidates = add(
        add(global_duplicates, local_duplicates)?,
        usize::from(parameters != 0),
    )?
    .max(1);
    let cost = tokens_len
        .checked_mul(candidates)
        .and_then(|n| n.checked_mul(candidates))
        .and_then(|n| {
            n.checked_mul(
                budget
                    .limits
                    .max_depth
                    .checked_add(parameters)?
                    .checked_add(2)?,
            )
        })
        .ok_or(TypedError::Budget("work"))?;
    budget.charge_work_rust(cost)
}

#[cfg(all(test, vesper_port))]
mod port_tests {
    use super::*;
    use std::hint::black_box;
    use std::time::Instant;

    /// FNV-1a offset basis and prime, for the digest of a token stream.
    const DIGEST_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
    const DIGEST_PRIME: u64 = 0x0100_0000_01b3;

    fn class_code(kind: LexClass) -> u64 {
        match kind {
            K::Trivia => 0,
            K::Eof => 1,
            K::Lower => 2,
            K::SelfKw => 3,
            K::Word => 4,
            K::Int => 5,
            K::String => 6,
            K::LParen => 7,
            K::RParen => 8,
            K::LBrace => 9,
            K::RBrace => 10,
            K::Punct => 11,
            K::Other => 12,
        }
    }

    /// The Vesper lexer answers exactly what `vesper_syntax::lexer` answered
    /// when port/typed_lex.json was recorded (tag
    /// `rust-compiler-final`): the outcome, and for a clean stream the class
    /// and span of every token. The same code agreed on 24,540 repository
    /// sources, truncations and limit variants when the Rust lexer left.
    #[test]
    fn typed_lex_matches_the_recorded_rust_lexer() {
        let cases: Vec<serde_json::Value> =
            serde_json::from_str(include_str!("../port/typed_lex.json")).unwrap();
        assert!(cases.len() > 100);
        for case in &cases {
            let text = case["text"].as_str().unwrap();
            let limit = |i: usize| case["limits"][i].as_u64().unwrap() as usize;
            let (status, tokens, digest) =
                match crate::port::typed_lex(text, limit(0), limit(1), limit(2)) {
                    crate::port::TypedLex::Refused => (1, 0, DIGEST_BASIS),
                    crate::port::TypedLex::Limited => (2, 0, DIGEST_BASIS),
                    crate::port::TypedLex::Diagnostics => (3, 0, DIGEST_BASIS),
                    crate::port::TypedLex::Clean(tokens) => {
                        let mut digest = DIGEST_BASIS;
                        for t in &tokens {
                            for word in [class_code(t.kind), t.span.start as u64, t.span.end as u64]
                            {
                                digest ^= word;
                                digest = digest.wrapping_mul(DIGEST_PRIME);
                            }
                        }
                        (0, tokens.len(), digest)
                    }
                };
            assert_eq!(status, case["status"].as_u64().unwrap(), "{case}");
            assert_eq!(tokens as u64, case["tokens"].as_u64().unwrap(), "{case}");
            let recorded = u64::from_str_radix(case["digest"].as_str().unwrap(), 16).unwrap();
            let expected = if status == 0 { recorded } else { DIGEST_BASIS };
            assert_eq!(digest, expected, "{case}");
        }
    }

    fn parse_kind_of(t: &str) -> (Option<TokenKind>, Option<u32>) {
        if let Some(n) = t.strip_prefix('@') {
            return (None, Some(n.parse().unwrap()));
        }
        let k = match t {
            "(" => TokenKind::Open(Delim::Paren),
            ")" => TokenKind::Close(Delim::Paren),
            "{" => TokenKind::Open(Delim::Brace),
            "}" => TokenKind::Close(Delim::Brace),
            "," | ";" | "=" | "::" => TokenKind::Punct,
            _ if t.starts_with('"') => TokenKind::Str,
            _ if t.as_bytes()[0].is_ascii_digit() => TokenKind::Int,
            _ => TokenKind::Ident,
        };
        (Some(k), None)
    }

    fn parse_render(n: &Node, out: &mut String) {
        match n {
            Node::Ref(p) => out.push_str(&format!("r{:?}", p)),
            Node::Lit(i) => out.push_str(&format!("l{i}")),
            Node::Slot(s) => out.push_str(&format!("s{s}")),
            Node::Tuple {
                open,
                close,
                values,
            } => {
                out.push_str(&format!("t{open}:{close}["));
                for v in values {
                    parse_render(v, out);
                    out.push(' ');
                }
                out.push(']');
            }
            Node::Call {
                callee,
                open,
                close,
                args,
            } => {
                out.push_str(&format!("c{open}:{close}<"));
                parse_render(callee, out);
                out.push_str(">[");
                for v in args {
                    parse_render(v, out);
                    out.push(' ');
                }
                out.push(']');
            }
            Node::Block {
                open,
                close,
                statements,
                tail,
            } => {
                out.push_str(&format!("b{open}:{close}["));
                for s in statements {
                    match s {
                        Stmt::Let { binder, value } => {
                            out.push_str(&format!("L{binder}="));
                            parse_render(value, out);
                        }
                        Stmt::Expr(e) => {
                            out.push('E');
                            parse_render(e, out);
                        }
                    }
                    out.push(' ');
                }
                out.push(']');
                if let Some(t) = tail {
                    out.push('{');
                    parse_render(t, out);
                    out.push('}');
                }
            }
        }
    }

    /// The spelling of a recorded token list: `@N` is input slot N.
    fn parse_view(t: &str) -> View<'_> {
        let (kind, slot) = parse_kind_of(t);
        View {
            kind,
            text: if slot.is_some() { "" } else { t },
            slot,
        }
    }

    /// The Vesper parser answers exactly what the Rust parser of
    /// `typed_quote.rs` answered when port/typed_parse.json was recorded
    /// (main 13e45151): the outcome, the tree, and the work and metadata
    /// left over, for 2,551 token lists (grammar-generated, mutated, and
    /// deep, wide and tuple-growth inputs at several limits).
    #[test]
    fn typed_parse_matches_the_recorded_rust_parser() {
        let cases: Vec<serde_json::Value> =
            serde_json::from_str(include_str!("../port/typed_parse.json")).unwrap();
        assert!(cases.len() > 2000);
        for case in &cases {
            let tokens: Vec<&str> = case["tokens"]
                .as_str()
                .unwrap()
                .split(' ')
                .filter(|t| !t.is_empty())
                .collect();
            let views: Vec<View> = tokens.iter().map(|t| parse_view(t)).collect();
            let number = |k: &str| case[k].as_u64().unwrap() as usize;
            let limits = TypedLimits {
                max_depth: number("max_depth"),
                max_work: number("work"),
                max_metadata_bytes: number("metadata"),
                ..TypedLimits::HARD
            };
            let mut budget = TypedBudget {
                limits,
                remaining: number("work"),
                metadata_used: number("used"),
                scopes_used: 0,
            };
            let (status, tree) = match parse(&views, &mut budget) {
                Ok(node) => {
                    let mut tree = String::new();
                    parse_render(&node, &mut tree);
                    ("ok".to_string(), tree)
                }
                Err(e) => (format!("{e:?}"), String::new()),
            };
            assert_eq!(status, case["status"].as_str().unwrap(), "{case}");
            assert_eq!(tree, case["tree"].as_str().unwrap(), "{case}");
            assert_eq!(budget.remaining, number("remaining"), "{case}");
            assert_eq!(budget.metadata_used, number("metadata_used"), "{case}");
        }
    }

    /// The Vesper tree facts answer what the Rust `term_height` and binder
    /// scan of `resolution_work` answered when port/typed_tree.json was
    /// recorded (main 9a863e79): the height of the lowered term and the most
    /// `let` binders spelling one name, for every shape of port/typed_parse.json
    /// and ten hand-made binder cases.
    #[test]
    fn typed_tree_facts_match_the_recorded_rust_functions() {
        let cases: Vec<serde_json::Value> =
            serde_json::from_str(include_str!("../port/typed_tree.json")).unwrap();
        assert!(cases.len() > 500);
        for case in &cases {
            let tokens: Vec<&str> = case["tokens"].as_str().unwrap().split(' ').collect();
            let views: Vec<View> = tokens.iter().map(|t| parse_view(t)).collect();
            let mut budget = TypedBudget::new(TypedLimits::HARD).unwrap();
            let shape = shape(parse(&views, &mut budget).unwrap()).unwrap();
            // Two tokens share a symbol exactly when they spell the same.
            let mut names: Vec<&str> = Vec::new();
            let symbols: Vec<u64> = tokens
                .iter()
                .map(|t| match names.iter().position(|n| n == t) {
                    Some(i) => i as u64,
                    None => {
                        names.push(t);
                        names.len() as u64 - 1
                    }
                })
                .collect();
            let facts = shape_facts(&shape, &symbols).unwrap();
            assert_eq!(
                facts.height as u64,
                case["height"].as_u64().unwrap(),
                "{case}"
            );
            assert_eq!(
                facts.local_duplicates as u64,
                case["duplicates"].as_u64().unwrap(),
                "{case}"
            );
        }
    }

    #[test]
    fn typed_limits_and_budget_match_rust() {
        assert_eq!(
            TypedLimits::default().validate().is_ok(),
            TypedLimits::default().validate_rust().is_ok()
        );
        assert_eq!(
            TypedLimits::HARD.validate().is_ok(),
            TypedLimits::HARD.validate_rust().is_ok()
        );
        let bad_zero = TypedLimits {
            max_slots: 0,
            ..TypedLimits::default()
        };
        assert_eq!(
            bad_zero.validate().is_err(),
            bad_zero.validate_rust().is_err()
        );
        let bad_over = TypedLimits {
            max_work: TypedLimits::HARD.max_work + 1,
            ..TypedLimits::default()
        };
        assert_eq!(
            bad_over.validate().is_err(),
            bad_over.validate_rust().is_err()
        );

        let lim = TypedLimits {
            max_work: 100,
            max_metadata_bytes: 50,
            ..TypedLimits::default()
        };
        let mut b_port = TypedBudget::new(lim).unwrap();
        let mut b_rust = TypedBudget::new(lim).unwrap();
        for charge in [10, 40, 60] {
            assert_eq!(
                b_port.charge_work(charge).is_ok(),
                b_rust.charge_work_rust(charge).is_ok()
            );
            assert_eq!(b_port.remaining(), b_rust.remaining());
        }
        let mut bm = TypedBudget::new(lim).unwrap();
        assert!(bm.metadata(50).is_ok());
        assert!(bm.metadata(1).is_err());

        for n in [0, 1, 5, 9, 10, usize::MAX] {
            let mut bp = TypedBudget::new(lim).unwrap();
            let mut br = TypedBudget::new(lim).unwrap();
            assert_eq!(bp.parse(n).is_ok(), br.parse_rust(n).is_ok());
            assert_eq!(bp.remaining(), br.remaining());
        }
    }

    #[test]
    #[ignore = "ABBA speed benchmark"]
    fn typed_budget_parse_speed() {
        let lim = TypedLimits::default();
        const ITERS: usize = 50_000;
        let run_rust = || {
            let mut ok = 0u64;
            let mut b = TypedBudget::new(lim).unwrap();
            for i in 0..ITERS {
                ok += u64::from(b.parse_rust(i % 10).is_ok());
            }
            ok
        };
        let run_vesper = || {
            let mut ok = 0u64;
            let mut b = TypedBudget::new(lim).unwrap();
            for i in 0..ITERS {
                ok += u64::from(b.parse(i % 10).is_ok());
            }
            ok
        };
        assert_eq!(run_rust(), run_vesper());
        let t0 = Instant::now();
        black_box(run_rust());
        let r0 = t0.elapsed();
        let t1 = Instant::now();
        black_box(run_vesper());
        let v0 = t1.elapsed();
        let t2 = Instant::now();
        black_box(run_vesper());
        let v1 = t2.elapsed();
        let t3 = Instant::now();
        black_box(run_rust());
        let r1 = t3.elapsed();
        let rust_s = (r0 + r1).as_secs_f64();
        let vesper_s = (v0 + v1).as_secs_f64();
        println!(
            "ABBA typed_budget_parse: rust={rust_s:.6}s vesper={vesper_s:.6}s ratio={:.3}x",
            vesper_s / rust_s
        );
    }

    #[test]
    fn resolution_tail_work_and_used_match_rust() {
        let lim = TypedLimits {
            max_work: 1000,
            max_depth: 8,
            ..TypedLimits::default()
        };
        let cases = [
            (0, 0, 0, 0),
            (5, 0, 0, 0),
            (5, 2, 1, 1),
            (10, 3, 2, 2),
            (100, 1, 0, 0),
            (usize::MAX, 2, 0, 0),
        ];
        for (toks, params, gdups, ldups) in cases {
            let mut bp = TypedBudget::new(lim).unwrap();
            let mut br = TypedBudget::new(lim).unwrap();
            assert_eq!(
                charge_resolution_tail_work(&mut bp, toks, params, gdups, ldups).is_ok(),
                charge_resolution_tail_work_rust(&mut br, toks, params, gdups, ldups).is_ok()
            );
            assert_eq!(bp.remaining(), br.remaining());
            assert_eq!(bp.used(), br.used_rust());
        }
    }

    #[test]
    #[ignore = "ABBA speed benchmark"]
    fn resolution_tail_work_speed() {
        let lim = TypedLimits::default();
        const ITERS: usize = 50_000;
        let run_rust = || {
            let mut ok = 0u64;
            let mut b = TypedBudget::new(lim).unwrap();
            for _ in 0..ITERS {
                ok += u64::from(charge_resolution_tail_work_rust(&mut b, 4, 1, 0, 0).is_ok());
            }
            ok + b.used_rust() as u64
        };
        let run_vesper = || {
            let mut ok = 0u64;
            let mut b = TypedBudget::new(lim).unwrap();
            for _ in 0..ITERS {
                ok += u64::from(charge_resolution_tail_work(&mut b, 4, 1, 0, 0).is_ok());
            }
            ok + b.used() as u64
        };
        assert_eq!(run_rust(), run_vesper());
        let t0 = Instant::now();
        black_box(run_rust());
        let r0 = t0.elapsed();
        let t1 = Instant::now();
        black_box(run_vesper());
        let v0 = t1.elapsed();
        let t2 = Instant::now();
        black_box(run_vesper());
        let v1 = t2.elapsed();
        let t3 = Instant::now();
        black_box(run_rust());
        let r1 = t3.elapsed();
        let rust_s = (r0 + r1).as_secs_f64();
        let vesper_s = (v0 + v1).as_secs_f64();
        println!(
            "ABBA resolution_tail_work: rust={rust_s:.6}s vesper={vesper_s:.6}s ratio={:.3}x",
            vesper_s / rust_s
        );
    }

    #[test]
    fn cap_add_and_resolution_head_work_match_rust() {
        for (a, b) in [(0, 0), (3, 4), (usize::MAX, 1)] {
            assert_eq!(add(a, b).ok(), add_rust(a, b).ok());
        }
        for (n, max) in [(0, 0), (5, 5), (6, 5)] {
            assert_eq!(cap(n, max, "x").is_ok(), cap_rust(n, max, "x").is_ok());
        }
        let lim = TypedLimits {
            max_input_tokens: 10,
            max_metadata_bytes: 32,
            max_work: 50,
            ..TypedLimits::default()
        };
        for (globals, toks) in [(0, 0), (2, 2), (11, 0), (8, 0), (2, 10), (2, 4)] {
            let mut bp = TypedBudget::new(lim).unwrap();
            let mut br = TypedBudget::new(lim).unwrap();
            assert_eq!(
                charge_resolution_head_work(&mut bp, globals, toks).is_ok(),
                charge_resolution_head_work_rust(&mut br, globals, toks).is_ok()
            );
            assert_eq!(bp.remaining(), br.remaining());
            assert_eq!(bp.metadata_used, br.metadata_used);
        }
    }

    #[test]
    #[ignore = "ABBA speed benchmark"]
    fn resolution_head_work_speed() {
        let lim = TypedLimits::default();
        const ITERS: usize = 50_000;
        let run_rust = || {
            let mut ok = 0u64;
            for _ in 0..ITERS {
                let mut b = TypedBudget::new(lim).unwrap();
                ok += u64::from(charge_resolution_head_work_rust(&mut b, 4, 8).is_ok());
            }
            ok
        };
        let run_vesper = || {
            let mut ok = 0u64;
            for _ in 0..ITERS {
                let mut b = TypedBudget::new(lim).unwrap();
                ok += u64::from(charge_resolution_head_work(&mut b, 4, 8).is_ok());
            }
            ok
        };
        assert_eq!(run_rust(), run_vesper());
        let t0 = Instant::now();
        black_box(run_rust());
        let r0 = t0.elapsed();
        let t1 = Instant::now();
        black_box(run_vesper());
        let v0 = t1.elapsed();
        let t2 = Instant::now();
        black_box(run_vesper());
        let v1 = t2.elapsed();
        let t3 = Instant::now();
        black_box(run_rust());
        let r1 = t3.elapsed();
        let rust_s = (r0 + r1).as_secs_f64();
        let vesper_s = (v0 + v1).as_secs_f64();
        println!(
            "ABBA resolution_head_work: rust={rust_s:.6}s vesper={vesper_s:.6}s ratio={:.3}x",
            vesper_s / rust_s
        );
    }

    #[test]
    fn mapped_matches_rust() {
        let kinds = [
            K::Lower,
            K::SelfKw,
            K::Word,
            K::Int,
            K::String,
            K::LParen,
            K::RParen,
            K::LBrace,
            K::RBrace,
            K::Punct,
            K::Other,
            K::Trivia,
            K::Eof,
        ];
        for k in kinds {
            assert_eq!(mapped(k).ok(), mapped_rust(k).ok());
        }
    }

    #[test]
    #[ignore = "ABBA speed benchmark"]
    fn typed_mapped_kind_speed() {
        const ITERS: usize = 50_000;
        let kinds = [
            K::Lower,
            K::Int,
            K::String,
            K::LParen,
            K::RParen,
            K::LBrace,
            K::RBrace,
            K::Punct,
            K::Other,
        ];
        let run_rust = || {
            let mut ok = 0u64;
            for i in 0..ITERS {
                ok += u64::from(mapped_rust(kinds[i % kinds.len()]).is_ok());
            }
            ok
        };
        let run_vesper = || {
            let mut ok = 0u64;
            for i in 0..ITERS {
                ok += u64::from(mapped(kinds[i % kinds.len()]).is_ok());
            }
            ok
        };
        assert_eq!(run_rust(), run_vesper());
        let t0 = Instant::now();
        black_box(run_rust());
        let r0 = t0.elapsed();
        let t1 = Instant::now();
        black_box(run_vesper());
        let v0 = t1.elapsed();
        let t2 = Instant::now();
        black_box(run_vesper());
        let v1 = t2.elapsed();
        let t3 = Instant::now();
        black_box(run_rust());
        let r1 = t3.elapsed();
        let rust_s = (r0 + r1).as_secs_f64();
        let vesper_s = (v0 + v1).as_secs_f64();
        println!(
            "ABBA typed_mapped_kind: rust={rust_s:.6}s vesper={vesper_s:.6}s ratio={:.3}x",
            vesper_s / rust_s
        );
    }

    #[test]
    #[ignore = "ABBA speed benchmark"]
    fn typed_limits_and_budget_speed() {
        let lim = TypedLimits::default();
        const ITERS: usize = 50_000;
        let run_rust = || {
            let mut ok = 0u64;
            let mut b = TypedBudget::new(lim).unwrap();
            for _ in 0..ITERS {
                ok += u64::from(lim.validate_rust().is_ok());
                ok += u64::from(b.charge_work_rust(1).is_ok());
            }
            ok
        };
        let run_vesper = || {
            let mut ok = 0u64;
            let mut b = TypedBudget::new(lim).unwrap();
            for _ in 0..ITERS {
                ok += u64::from(lim.validate().is_ok());
                ok += u64::from(b.charge_work(1).is_ok());
            }
            ok
        };
        assert_eq!(run_rust(), run_vesper());
        let t0 = Instant::now();
        black_box(run_rust());
        let r0 = t0.elapsed();
        let t1 = Instant::now();
        black_box(run_vesper());
        let v0 = t1.elapsed();
        let t2 = Instant::now();
        black_box(run_vesper());
        let v1 = t2.elapsed();
        let t3 = Instant::now();
        black_box(run_rust());
        let r1 = t3.elapsed();
        let rust_s = (r0 + r1).as_secs_f64();
        let vesper_s = (v0 + v1).as_secs_f64();
        println!(
            "ABBA typed_limits_and_budget: rust={rust_s:.6}s vesper={vesper_s:.6}s ratio={:.3}x",
            vesper_s / rust_s
        );
    }
}
