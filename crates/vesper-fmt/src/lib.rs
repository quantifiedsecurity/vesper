//! Canonical formatting of the currently supported lossless Vesper source grammar.
//! Every successful result is reparsed, token/comment conserved and idempotent.
//! Supported source expression macros are syntax-validated without execution.
//! Unsupported macro/quotation syntax and invalid/incomplete buffers are errors:
//! callers keep their original source, including all opaque payload trivia.
// The seed build (the compiler's copy) stays safe. The port-backed build
// links the Vesper port through the generated binding, which calls the C ABI.
#![cfg_attr(not(vesper_port), forbid(unsafe_code))]
#![cfg_attr(vesper_port, deny(unsafe_code))]
mod doc;
mod macro_source;
mod proof_lean;
pub mod proof_model;
mod proof_source;
pub mod recovery;
mod sugar_layout;
mod surface;
// Generated and committed, but kept outside src/ so formatters, which check
// every file under src/, never reflow it (see the porting recipe).
#[cfg(vesper_port)]
#[allow(unsafe_code)]
#[rustfmt::skip]
#[path = "../port/binding.rs"]
mod port_binding;
#[cfg(vesper_port)]
mod port;

/// Which build this is: `"vesper"` for `vesper-fmt` with the `vesper-port`
/// feature, `"rust"` otherwise (and for the seed copy `vesper-fmt-seed` that
/// the compiler links).
pub const IMPLEMENTATION: &str = if cfg!(vesper_port) { "vesper" } else { "rust" };

/// Live allocations of the port's runtime, for leak tests.
#[cfg(vesper_port)]
#[doc(hidden)]
pub fn port_live_allocations() -> i64 {
    port::live_allocations()
}

/// [`format_source`] through the port alone, for the differential tests.
/// Since the macro profile moved to the port, it is `None` only for an
/// error code the port does not define.
#[cfg(vesper_port)]
#[doc(hidden)]
pub fn port_format_source(source: &str, limits: Limits) -> Option<Result<FormatResult, Error>> {
    port::format_source(source, limits)
}
/// [`recovery::format_recovery_source`] through the port alone, for the
/// differential tests: `None` only for an error code the port does not
/// define.
#[cfg(vesper_port)]
#[doc(hidden)]
pub fn port_format_recovery_source(
    source: &str,
    limits: Limits,
) -> Option<Result<recovery::RecoveryFormatResult, Error>> {
    port::format_recovery_source(source, limits)
}
pub use doc::{DEFAULT_LINE_WIDTH, Doc, DocId, Document};
pub use proof_model::{DocumentModel, ProofError, ProofLimits};
pub use proof_source::{FormatVerification, format_for_verification};
pub use recovery::{RecoveryEdit, RecoveryFormatResult, format_recovery_source};
use vesper_syntax::{
    lexer::{self, Token, TokenKind as K},
    parser,
};

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub max_input_bytes: usize,
    pub max_output_bytes: usize,
    pub max_tokens: usize,
    pub max_doc_nodes: usize,
    pub max_depth: usize,
    pub max_work: usize,
}
/// Default token ceiling: twice the 64k-token target file, so a whole port
/// fits in one source file. Every token, trivia included, counts.
pub const DEFAULT_MAX_TOKENS: usize = 128 * 1024;
/// Work units charged per lexed token for each ordinary parser call. Parsing
/// is linear in the token count, so the charge is too (it used to be N²).
const PARSE_UNITS_PER_TOKEN: usize = 64;
/// Expression height (summed over the delimiter levels of the path) the
/// preflight accepts before refusing input that the parser's own height
/// limit (128) would reject anyway. The estimate also counts the enclosing
/// levels' structural steps (a parameter list, `->`, a body `{`), so it
/// keeps some slack over the parser's limit: every chain the parser admits
/// formats, and the parser refuses the few the slack lets through.
const MAX_CHAIN: usize = 160;
impl Default for Limits {
    fn default() -> Self {
        Self {
            max_input_bytes: 1024 * 1024,
            max_output_bytes: 4 * 1024 * 1024,
            max_tokens: DEFAULT_MAX_TOKENS,
            max_doc_nodes: 1_000_000,
            max_depth: 24,
            max_work: 512 * 1024 * 1024,
        }
    }
}
pub type FormatLimits = Limits;
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    InputLimit,
    OutputLimit,
    TokenLimit,
    NodeLimit,
    DepthLimit,
    WorkLimit,
    Overflow,
    Allocation,
    InvalidDoc,
    Syntax { offset: usize },
    OpaqueMacro,
    Conservation,
    NotIdempotent,
}
pub type FormatError = Error;
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for Error {}
#[derive(Debug)]
pub struct FormatResult {
    pub output: String,
    pub changed: bool,
}
pub(crate) struct Work {
    used: usize,
    max: usize,
}
impl Work {
    fn new(max: usize) -> Self {
        Self { used: 0, max }
    }
    fn charge(&mut self, n: usize) -> Result<(), Error> {
        self.used = self.used.checked_add(n).ok_or(Error::Overflow)?;
        if self.used > self.max {
            Err(Error::WorkLimit)
        } else {
            Ok(())
        }
    }
}
#[derive(Clone, Copy)]
struct Piece<'a> {
    kind: K,
    text: &'a str,
    /// The source whitespace before this token held a blank line.
    blank: bool,
    /// No whitespace separates this token from the previous one.
    glued: bool,
    same_line: bool,
    /// Grammar-sensitive boundary from the unexpanded surface CST.
    sugar_gap: Option<Gap>,
    /// The token's CST parent is an expression or pattern node, where a `{`
    /// right after a type name opens a struct literal or pattern.
    expr: bool,
    pattern: bool,
    in_type: bool,
    in_item: bool,
    /// The `{` of a tagged sugar call (`sum{ .. }`, `zip{ .. }`), from the
    /// surface CST.
    tagged: bool,
}
fn pieces<'a>(source: &'a str, tokens: &[Token]) -> Vec<Piece<'a>> {
    tokens
        .iter()
        .filter(|t| !matches!(t.kind, K::Whitespace | K::Eof))
        .map(|t| Piece {
            kind: t.kind,
            text: &source[t.span.clone()],
            blank: false,
            glued: false,
            same_line: false,
            sugar_gap: None,
            expr: false,
            pattern: false,
            in_type: false,
            in_item: false,
            tagged: false,
        })
        .collect()
}
fn opaque_word(text: &str) -> bool {
    matches!(text, "quote" | "quasiquote" | "syntax_quote")
}

fn guarded_lex(
    source: &str,
    limits: Limits,
    work: &mut Work,
    allow_macros: bool,
) -> Result<Vec<Token>, Error> {
    work.charge(source.len())?;
    if source.len() > lexer::HARD_SOURCE_BYTES {
        return Err(Error::InputLimit);
    }
    let lexed = lexer::sugar_lex_with_limits(
        source,
        lexer::LexLimits {
            max_source_bytes: lexer::HARD_SOURCE_BYTES,
            max_tokens: lexer::HARD_TOKENS,
            max_diagnostics: 1,
        },
    )
    .map_err(|_| Error::TokenLimit)?;
    if lexed.limit.is_some() {
        return Err(Error::TokenLimit);
    }
    if let Some(error) = lexed.diagnostics.first() {
        return Err(Error::Syntax {
            offset: error.span.start,
        });
    }
    let tokens = lexed.tokens;
    if tokens.len() > limits.max_tokens.min(lexer::HARD_TOKENS) {
        return Err(Error::TokenLimit);
    }
    let mut stack = Vec::new();
    // Per delimiter level: an estimate of the expression height there, the
    // binary operators of the current chain plus the postfix steps of its
    // current operand (`ChainStep`). A long homogeneous chain such as
    // `f(x) || f(x) || ..` counts one per operator, as the parser's own
    // height limit does, not one per token.
    let mut path_counts = vec![0usize];
    // Per level: the postfix steps of the current operand, included above.
    let mut operand_steps = vec![0usize];
    // Per delimiter level: the chain count where the latest `if` that does
    // not continue an `else` started.
    let mut if_bases: Vec<Option<usize>> = vec![None];
    let mut previous = None;
    // A block closed at the current level; the next token there decides
    // whether the chain continues (`{..} + x`, `}.f()`, `} else`) or a new
    // item or statement starts (`} fn g()`, `} let x`).
    let mut after_block = false;
    let mut significant = tokens.iter().filter(|t| !t.kind.trivia()).peekable();
    while let Some(token) = significant.next() {
        if token.kind == K::Eof {
            break;
        }
        if !allow_macros && token.kind == K::Bang && matches!(previous, Some(K::Lower | K::Upper)) {
            return Err(Error::OpaqueMacro);
        }
        let text = &source[token.span.clone()];
        if !allow_macros
            && text == "macro"
            && significant.peek().is_some_and(|t| t.kind == K::Lower)
        {
            return Err(Error::OpaqueMacro);
        }
        // Count chains at every delimiter level, collapsing a nested group
        // into one parent component. Child commas/semicolons cannot reset an
        // ancestor's expression chain (e.g. f(1,2)+f(1,2)+...).
        let counter = path_counts.last_mut().ok_or(Error::Conservation)?;
        let steps = operand_steps.last_mut().ok_or(Error::Conservation)?;
        let closed_block = std::mem::take(&mut after_block);
        if closed_block && token.kind == K::Else {
            // `} else` goes back to where its `if` started: every arm of an
            // `else if` chain is one component of the same expression, so a
            // chain of any length counts like a single `if`.
            if let Some(base) = if_bases.last().copied().flatten() {
                *counter = base;
                *steps = 0;
            }
        } else if closed_block && !continues_chain(token.kind, text) {
            *counter = 0;
            *steps = 0;
        }
        if token.kind == K::If
            && previous != Some(K::Else)
            && let Some(base) = if_bases.last_mut()
        {
            *base = Some(*counter);
        }
        match chain_step(token.kind, text) {
            ChainStep::End => {
                *counter = 0;
                *steps = 0;
            }
            // A new operand of the chain: the previous operand's postfix
            // steps no longer add to the height.
            ChainStep::Operator => {
                *counter = counter
                    .checked_sub(*steps)
                    .and_then(|c| c.checked_add(1))
                    .ok_or(Error::Overflow)?;
                *steps = 0;
            }
            ChainStep::Postfix => {
                *counter = counter.checked_add(1).ok_or(Error::Overflow)?;
                *steps = steps.checked_add(1).ok_or(Error::Overflow)?;
            }
            ChainStep::Operand => {}
        }
        if path_counts
            .iter()
            .try_fold(0usize, |n, count| n.checked_add(*count))
            .ok_or(Error::Overflow)?
            > MAX_CHAIN
        {
            return Err(Error::DepthLimit);
        }
        match token.kind {
            K::LParen | K::LBracket | K::LBrace => {
                stack.push(token.kind);
                path_counts.push(0);
                operand_steps.push(0);
                if_bases.push(None);
                if stack.len() > limits.max_depth.min(24) {
                    return Err(Error::DepthLimit);
                }
            }
            K::RParen | K::RBracket | K::RBrace => {
                let expected = match token.kind {
                    K::RParen => K::LParen,
                    K::RBracket => K::LBracket,
                    _ => K::LBrace,
                };
                if stack.pop() != Some(expected) {
                    return Err(Error::Syntax {
                        offset: token.span.start,
                    });
                }
                path_counts.pop();
                operand_steps.pop();
                if_bases.pop();
                if stack.is_empty() {
                    path_counts[0] = 0;
                    operand_steps[0] = 0;
                }
                after_block = token.kind == K::RBrace;
            }
            _ => {}
        }
        previous = Some(token.kind);
    }
    if !stack.is_empty() {
        return Err(Error::Syntax {
            offset: source.len(),
        });
    }
    // Deterministic preflight work units for the parser call that follows:
    // linear per token. The parser's scope sets are an undo trail, so one
    // function with thousands of locals is linear too.
    work.charge(
        tokens
            .len()
            .checked_mul(PARSE_UNITS_PER_TOKEN)
            .ok_or(Error::Overflow)?,
    )?;
    Ok(tokens)
}
/// How a token changes the preflight's height estimate at its level.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ChainStep {
    /// `;` or `,`: the expression at this level ends.
    End,
    /// An infix or prefix operator, `else`, a range or an arm arrow: the
    /// chain gains a level and a new operand starts.
    Operator,
    /// A postfix step of the current operand: `.f`, a call or index group,
    /// `?`, `as`, `with`.
    Postfix,
    /// A name, literal, keyword or closing delimiter: no height.
    Operand,
}
fn chain_step(kind: K, text: &str) -> ChainStep {
    if matches!(kind, K::Semi | K::Comma) {
        ChainStep::End
    } else if is_binary_operator(kind)
        || matches!(
            kind,
            K::Bang
                | K::Tilde
                | K::Else
                | K::DotDot
                | K::DotDotEq
                | K::Eq
                | K::PlusEq
                | K::MinusEq
                | K::StarEq
                | K::SlashEq
                | K::PercentEq
                | K::PipeEq
                | K::AmpEq
                | K::CaretEq
                | K::ShlEq
                | K::ShrEq
                | K::WrapAddEq
                | K::WrapSubEq
                | K::WrapMulEq
                | K::Arrow
                | K::FatArrow
        )
    {
        ChainStep::Operator
    } else if matches!(
        kind,
        K::Dot | K::LParen | K::LBracket | K::LBrace | K::Question | K::With
    ) || text == "as"
    {
        ChainStep::Postfix
    } else {
        ChainStep::Operand
    }
}
/// Whether a token right after a closing `}` extends the same expression, so
/// the preflight keeps counting its chain. Anything else starts a new item or
/// statement. Unknown cases count as continuations, which only refuses more.
fn continues_chain(kind: K, text: &str) -> bool {
    infix_precedence(kind).is_some()
        || matches!(
            kind,
            K::Dot
                | K::Question
                | K::Else
                | K::With
                | K::LParen
                | K::LBracket
                | K::DotDot
                | K::DotDotEq
                | K::Eq
                | K::PlusEq
                | K::MinusEq
                | K::StarEq
                | K::SlashEq
                | K::PercentEq
                | K::WrapAddEq
                | K::WrapSubEq
                | K::WrapMulEq
                | K::Arrow
                | K::FatArrow
                | K::Colon
                | K::ColonColon
        )
        || text == "as"
}
pub(crate) struct ModelCapture<'a> {
    pub(crate) limits: ProofLimits,
    pub(crate) model: &'a mut Option<DocumentModel>,
    pub(crate) error: &'a mut Option<ProofError>,
}
fn once(
    source: &str,
    limits: Limits,
    work: &mut Work,
    capture: Option<ModelCapture<'_>>,
) -> Result<(String, surface::Profile), Error> {
    let (tokens, macros) = match guarded_lex(source, limits, work, false) {
        Ok(tokens) => (tokens, false),
        Err(Error::OpaqueMacro) => (guarded_lex(source, limits, work, true)?, true),
        Err(error) => return Err(error),
    };
    let (syntax, profile) = surface::syntax(source, &tokens, limits, work, macros)?;
    // The CST is the lowering source. Exact source slices are anchored by each
    // lossless token's byte range; compare against lexer evidence before use.
    let mut atoms = Vec::new();
    let mut blank = false;
    let mut glued = false;
    let mut same_line = false;
    let mut expected = tokens.iter().filter(|t| t.kind != K::Eof);
    for element in syntax.descendants_with_tokens() {
        if let Some(token) = element.into_token() {
            let start = usize::from(token.text_range().start());
            let end = usize::from(token.text_range().end());
            let evidence = expected.next().ok_or(Error::Conservation)?;
            if evidence.span != (start..end) {
                return Err(Error::Conservation);
            }
            let kind = evidence.kind;
            if token.text() != &source[start..end] || token.kind().0 != kind as u16 {
                return Err(Error::Conservation);
            }
            if kind == K::Whitespace {
                blank |= source[start..end].matches('\n').nth(1).is_some();
                glued = false;
                same_line &= !source[start..end].contains(['\r', '\n']);
            } else {
                let parent = token.parent().map(|n| n.kind());
                atoms.push(Piece {
                    kind,
                    text: &source[start..end],
                    blank: std::mem::take(&mut blank),
                    glued: std::mem::replace(&mut glued, true),
                    same_line,
                    sugar_gap: None,
                    expr: matches!(parent, Some(parser::EXPR | parser::PATTERN)),
                    pattern: parent == Some(parser::PATTERN),
                    in_type: parent == Some(parser::TYPE),
                    in_item: parent == Some(parser::ITEM),
                    tagged: false,
                });
                same_line = !source[start..end].contains(['\r', '\n']);
            }
        }
    }
    if expected.next().is_some() {
        return Err(Error::Conservation);
    }
    let original = pieces(source, &tokens);
    if atoms.len() != original.len()
        || atoms
            .iter()
            .zip(&original)
            .any(|(a, b)| a.kind != b.kind || a.text != b.text)
    {
        return Err(Error::Conservation);
    }
    if !profile.nodes.is_empty() {
        sugar_layout::annotate(source, &tokens, &mut atoms, &profile.nodes);
    }
    let mut doc_limits = limits;
    doc_limits.max_work = work.max - work.used;
    let mut document = Document::new(doc_limits)?;
    let mut pos = 0;
    let root = sequence(
        &atoms,
        &mut pos,
        None,
        false,
        Fill::None,
        false,
        true,
        0,
        0,
        &mut document,
    )?;
    let end = document.push(Doc::HardLine)?;
    let root = document.push(Doc::Concat(vec![root, end]))?;
    let output = document.render(root)?;
    work.charge(document.work_used())?;
    work.charge(output.len())?;
    if let Some(capture) = capture {
        match document.proof_model(root, capture.limits) {
            Ok(model) => *capture.model = Some(model),
            Err(error) => {
                *capture.error = Some(error);
                // The verification adapter returns the precise projection
                // error. Ordinary formatting never enters this capture path.
                return Err(Error::Conservation);
            }
        }
    }
    Ok((output, profile))
}
/// The info string of a script's embedded manifest fence (`//! ```loom`).
const MANIFEST_FENCE: &str = "```loom";

/// End of a script's header, kept byte for byte: the BOM, shebang and
/// inner doc lines of a file with a shebang or an embedded manifest, or 0.
/// The inner docs of any other module are formatted like its items, so the
/// blank line after them stays (`lexer::script_header_end` alone would take
/// every leading `//!` block as a header and drop it).
fn script_header_end(source: &str) -> usize {
    let (_, shebang) = lexer::script_prefix(source);
    let end = lexer::script_header_end(source);
    let manifest = source[..end].lines().any(|line| {
        line.trim_start_matches(lexer::UTF8_BOM)
            .strip_prefix(lexer::INNER_DOC_PREFIX)
            .is_some_and(|doc| doc.trim() == MANIFEST_FENCE)
    });
    if shebang != 0 || manifest { end } else { 0 }
}

/// Width is a 100 Unicode-scalar ribbon with four-space nesting. Indivisible
/// token/comment bytes are never wrapped, so those leaves may exceed the ribbon.
pub fn format_source(source: &str, limits: Limits) -> Result<FormatResult, Error> {
    // The native port handles executable grammar, sugar, test blocks and
    // the expression macro profile (over @vesper/front's CSTs).
    if source.len() > limits.max_input_bytes {
        return Err(Error::InputLimit);
    }
    let header_end = script_header_end(source);
    if header_end != 0 {
        let body = &source[header_end..];
        if lexer::script_prefix(body) != (0, 0) {
            return Err(Error::Syntax { offset: header_end });
        }
        let mut limit = limits;
        limit.max_output_bytes = limit
            .max_output_bytes
            .checked_sub(header_end)
            .ok_or(Error::OutputLimit)?;
        let formatted = format_body(body, limit).map_err(|error| match error {
            Error::Syntax { offset } => Error::Syntax {
                offset: offset + header_end,
            },
            error => error,
        })?;
        let mut output = source[..header_end].to_owned();
        output.push_str(&formatted.output);
        return Ok(FormatResult {
            output,
            changed: formatted.changed,
        });
    }
    format_body(source, limits)
}

fn format_body(source: &str, limits: Limits) -> Result<FormatResult, Error> {
    #[cfg(vesper_port)]
    if !source.contains(parser::SCRIPT_CLI_ANNOTATION)
        && let Some(result) = port::format_source(source, limits)
    {
        return result;
    }
    let mut work = Work::new(limits.max_work);
    format_with_work(source, limits, &mut work)
}
pub(crate) fn format_with_work(
    source: &str,
    limits: Limits,
    work: &mut Work,
) -> Result<FormatResult, Error> {
    format_with_capture(source, limits, work, None)
}
pub(crate) fn format_with_capture(
    source: &str,
    limits: Limits,
    work: &mut Work,
    capture: Option<ModelCapture<'_>>,
) -> Result<FormatResult, Error> {
    if source.len() > limits.max_input_bytes {
        return Err(Error::InputLimit);
    }
    let (output, profile) = once(source, limits, work, capture)?;
    let original = guarded_lex(source, limits, work, profile.allow_macro_tokens)?;
    let rewritten = guarded_lex(&output, limits, work, profile.allow_macro_tokens)?;
    let a = pieces(source, &original);
    let b = pieces(&output, &rewritten);
    if a.len() != b.len()
        || a.iter()
            .zip(&b)
            .any(|(a, b)| a.kind != b.kind || a.text != b.text)
    {
        return Err(Error::Conservation);
    }
    let (second, second_profile) = once(&output, limits, work, None)?;
    if second != output || profile != second_profile {
        return Err(Error::NotIdempotent);
    }
    Ok(FormatResult {
        changed: source != output,
        output,
    })
}
/// A statement or list item. Breaks at the same precedence share a group,
/// while tighter operands can still fit on a single continuation line.
#[derive(Default)]
struct Line {
    docs: Vec<DocId>,
    breaks: Vec<(usize, u8)>,
    /// The line holds a parenthesized operand, which breaks inside its
    /// parentheses.
    grouped: bool,
}
impl Line {
    fn push(&mut self, doc: DocId) {
        self.docs.push(doc);
    }
    fn push_break(&mut self, lead: DocId, precedence: u8) {
        self.breaks.push((self.docs.len(), precedence));
        self.docs.push(lead);
    }
    fn flush(&mut self, document: &mut Document<'_>, out: &mut Vec<DocId>) -> Result<(), Error> {
        self.grouped = false;
        if !self.docs.is_empty() {
            let group = if self.breaks.is_empty() {
                let concat = document.push(Doc::Concat(std::mem::take(&mut self.docs)))?;
                document.push(Doc::Group(concat))?
            } else {
                let node = self.layout(document, 0, self.docs.len(), &self.breaks, None)?;
                self.docs.clear();
                self.breaks.clear();
                node
            };
            out.push(group);
        }
        Ok(())
    }
    /// Flush a control-flow head that can break at its operators or dots, or
    /// inside a parenthesized operand, with the space before its block's `{`:
    /// when the head takes more than one line, or fits on one line only
    /// without ` {`, the `{` goes on a line of its own at the head's indent,
    /// like rustfmt.
    fn flush_head(
        &mut self,
        document: &mut Document<'_>,
        out: &mut Vec<DocId>,
    ) -> Result<(), Error> {
        self.grouped = false;
        let separator = document.push(Doc::SoftLineOrSpace)?;
        let head = if self.breaks.is_empty() {
            self.docs.push(separator);
            let concat = document.push(Doc::Concat(std::mem::take(&mut self.docs)))?;
            document.push(Doc::Group(concat))?
        } else {
            self.layout(document, 0, self.docs.len(), &self.breaks, Some(separator))?
        };
        self.docs.clear();
        self.breaks.clear();
        out.push(head);
        Ok(())
    }
    // Recursion is bounded by the number of precedence levels, independent
    // of the number of operators in a sequence. `trail` ends the outermost
    // group, so it breaks exactly when that group's weakest breaks do.
    fn layout(
        &self,
        document: &mut Document<'_>,
        start: usize,
        end: usize,
        breaks: &[(usize, u8)],
        trail: Option<DocId>,
    ) -> Result<DocId, Error> {
        let Some(weakest) = breaks.iter().map(|&(_, level)| level).min() else {
            return document.push(Doc::Concat(self.docs[start..end].to_vec()));
        };
        // A head's `{` breaks with its arm's body, so that body stays in the
        // arm's group.
        let arm = trail.is_none();
        let mut segments = Vec::new();
        let mut operand = start;
        let mut child_breaks = 0;
        let mut lead = None;
        for (index, &(offset, level)) in breaks.iter().enumerate() {
            if level != weakest {
                continue;
            }
            if operand < offset {
                let rhs = self.layout(
                    document,
                    operand,
                    offset,
                    &breaks[child_breaks..index],
                    None,
                )?;
                segments.push(layout_continuation(document, lead, rhs, weakest, arm)?);
            }
            lead = Some(self.docs[offset]);
            operand = offset + 1;
            child_breaks = index + 1;
        }
        let rhs = self.layout(document, operand, end, &breaks[child_breaks..], None)?;
        segments.push(layout_continuation(document, lead, rhs, weakest, arm)?);
        segments.extend(trail);
        let concat = document.push(Doc::Concat(segments))?;
        document.push(Doc::Group(concat))
    }
}

/// The member chain of the operand at the end of a `Line`: its flat width so
/// far and each `.` break with the width before it, so a chain breaks at its
/// dots like rustfmt. A short receiver keeps its first step (`self.f`), and a
/// chain whose one method call ends it keeps its dots on one line when that
/// call could not fit on a line of its own anyway: its arguments break instead
/// (`out.rows.push(Row {`).
struct Chain {
    width: Option<usize>,
    dots: Vec<(usize, Option<usize>)>,
    calls: usize,
    ends_with_call: bool,
}
impl Default for Chain {
    fn default() -> Self {
        Chain {
            width: Some(0),
            dots: Vec::new(),
            calls: 0,
            ends_with_call: false,
        }
    }
}
impl Chain {
    fn dot(&mut self, at: usize) {
        self.dots.push((at, self.width));
    }
    fn push(&mut self, width: Option<usize>, call: bool, kind: K) -> Result<(), Error> {
        self.width = match (self.width, width) {
            (Some(a), Some(b)) => Some(a.checked_add(b).ok_or(Error::Overflow)?),
            _ => None,
        };
        if call && !self.dots.is_empty() {
            self.calls += 1;
            self.ends_with_call = true;
        } else if !matches!(kind, K::Question | K::Semi | K::Comma) {
            self.ends_with_call = false;
        }
        Ok(())
    }
    fn finish(
        &mut self,
        line: &mut Line,
        indent: usize,
        document: &mut Document<'_>,
    ) -> Result<(), Error> {
        let chain = std::mem::take(self);
        let Some(&(first, _)) = chain.dots.first() else {
            return Ok(());
        };
        let before_last = chain.dots[chain.dots.len() - 1].1;
        // The last step's flat width on a line of its own, or `None` when it
        // holds a line break.
        let alone = match (chain.width, before_last) {
            (Some(w), Some(b)) => Some(
                // The step's `.` follows the indent.
                indent
                    .checked_add(INDENT_WIDTH + 1)
                    .and_then(|i| i.checked_add(w - b))
                    .ok_or(Error::Overflow)?,
            ),
            _ => None,
        };
        let mut kept = 0;
        if chain.calls == 1 && chain.ends_with_call && alone.is_none_or(|w| w > DEFAULT_LINE_WIDTH)
        {
            kept = chain.dots.len();
        } else {
            while let Some(&(_, Some(root))) = chain.dots.get(kept) {
                if root > 4 {
                    break;
                }
                kept += 1;
            }
        }
        for &(at, _) in &chain.dots[..kept] {
            let (offset, _) = line.breaks[at];
            line.docs[offset] = document.push(Doc::Nil)?;
        }
        // No other break follows the chain's dots: an operator ends it.
        line.breaks.drain(first..first + kept);
        Ok(())
    }
}

fn layout_continuation(
    document: &mut Document<'_>,
    lead: Option<DocId>,
    content: DocId,
    level: u8,
    arm: bool,
) -> Result<DocId, Error> {
    if let Some(lead) = lead {
        let continuation = document.push(Doc::Concat(vec![lead, content]))?;
        if level == OR_PATTERN_PRECEDENCE {
            // A pattern that breaks puts each alternative on its own line.
            Ok(continuation)
        } else if level == OR_LITERAL_PRECEDENCE {
            document.push(Doc::Group(continuation))
        } else if level == ARM_BODY_PRECEDENCE && arm {
            // An arm's body follows its `=>` whenever it fits there, also
            // after a pattern that took more than one line (`| C => true,`).
            let nest = document.push(Doc::Nest(INDENT_WIDTH, continuation))?;
            document.push(Doc::Group(nest))
        } else {
            document.push(Doc::Nest(INDENT_WIDTH, continuation))
        }
    } else {
        Ok(content)
    }
}
#[derive(Clone, Copy)]
enum Gap {
    None,
    /// A space that must stay on this line, even beside a comment.
    Space,
    Soft,
    Empty,
    /// Break point before an infix operator; nested one level when broken.
    Operator(u8),
    /// Break point before `->`, in its own group so it breaks only when the
    /// return type cannot follow an already laid-out parameter list.
    Return,
    Hard,
}
// These levels follow the expression parser. Assignment is spaced separately
// and a pipe may introduce a closure, so only unambiguous infix gaps break.
fn is_binary_operator(kind: K) -> bool {
    infix_precedence(kind).is_some()
}
/// The break level of a bitwise `|`, between `<` and `^` as the parser
/// ranks it. It is not in `infix_precedence`, since a `|` may also open a
/// closure.
const PIPE_PRECEDENCE: u8 = 6;
const ARM_BODY_PRECEDENCE: u8 = 1;
/// The columns a block, a delimited list or a continuation line indents by.
const INDENT_WIDTH: usize = 4;
const OR_PATTERN_PRECEDENCE: u8 = 13;
/// The break level of a `|` between two literal alternatives (`103 | 104`),
/// which fill their lines like a table instead of taking a line each.
const OR_LITERAL_PRECEDENCE: u8 = 14;
fn infix_precedence(kind: K) -> Option<u8> {
    Some(match kind {
        K::Or | K::Coalesce | K::RequireSome => 2,
        K::And => 3,
        K::EqEq | K::Ne => 4,
        K::Lt | K::Le | K::Gt | K::Ge => 5,
        K::Caret => 7,
        K::Amp => 8,
        K::Shl | K::Shr | K::WrapShl | K::WrapShr => 9,
        K::Plus | K::Minus | K::WrapAdd | K::WrapSub | K::SatAdd | K::SatSub => 10,
        K::Star | K::Slash | K::Percent | K::WrapMul | K::SatMul => 11,
        K::CastWiden | K::CastWrap | K::CastCheck | K::CastSaturating => 12,
        _ => return None,
    })
}
/// Whether a token can start the upper bound of a range.
fn starts_range_bound(kind: K) -> bool {
    matches!(
        kind,
        K::Int | K::Float | K::Lower | K::Upper | K::LParen | K::Minus | K::SelfKw
    )
}
/// Whether a token can end an operand, so a following `-`/`*` is infix.
fn ends_operand(kind: K) -> bool {
    matches!(
        kind,
        K::Lower
            | K::Reap
            | K::Upper
            | K::Int
            | K::Float
            | K::String
            | K::Character
            | K::Byte
            | K::ByteString
            | K::SuffixedInt
            | K::SuffixedFloat
            | K::True
            | K::False
            | K::SelfKw
            | K::RParen
            | K::RBracket
            | K::RBrace
            | K::Question
    )
}
fn gap(previous: Piece<'_>, current: Piece<'_>, block: bool, after_block: bool) -> Gap {
    if previous.kind == K::Dollar
        || current.kind == K::Bang && matches!(previous.kind, K::Lower | K::Upper)
    {
        return Gap::None;
    }
    if previous.kind == K::Comment || previous.kind == K::Semi {
        return Gap::Hard;
    }
    if previous.kind == K::Comma {
        return if block { Gap::Hard } else { Gap::Soft };
    }
    if after_block
        && !matches!(
            current.kind,
            K::Comma
                | K::Semi
                | K::RParen
                | K::RBracket
                | K::Dot
                | K::Question
                | K::Else
                | K::With
                | K::Eq
                | K::FatArrow
        )
    {
        return Gap::Hard;
    }
    if matches!(current.kind, K::Comment | K::BlockComment) || previous.kind == K::BlockComment {
        return Gap::Soft;
    }
    if current.kind == K::Dot && matches!(previous.kind, K::Int | K::Float) {
        return Gap::Soft;
    }
    if current.kind == K::Dot {
        return Gap::Empty;
    }
    if current.kind == K::ColonColon {
        return Gap::None;
    }
    // Ranges (`for i in 0..n`) are written tight on both sides.
    if matches!(current.kind, K::DotDot | K::DotDotEq) && ends_operand(previous.kind)
        || matches!(previous.kind, K::DotDot | K::DotDotEq) && starts_range_bound(current.kind)
    {
        return Gap::None;
    }
    if current.kind == K::Arrow {
        return Gap::Return;
    }
    if let Some(precedence) = infix_precedence(current.kind).filter(|_| ends_operand(previous.kind))
    {
        return Gap::Operator(precedence);
    }
    // A bitwise `|` after an operand; `sequence` keeps a closure's closing
    // `|` (`|x: T| e`) from breaking.
    if current.kind == K::Pipe && ends_operand(previous.kind) {
        return Gap::Operator(PIPE_PRECEDENCE);
    }
    if matches!(
        current.kind,
        K::Comma
            | K::Semi
            | K::Colon
            | K::Dot
            | K::ColonColon
            | K::Question
            | K::RParen
            | K::RBracket
    ) {
        return Gap::None;
    }
    if matches!(previous.kind, K::Dot | K::ColonColon | K::At | K::AtAt) {
        return if previous.kind == K::At && current.kind == K::At {
            Gap::Soft
        } else {
            Gap::None
        };
    }
    // Calls, tuple-struct patterns, macro invocations and generic arguments
    // attach to what they apply to; after a keyword or operator they are a
    // separate parenthesized/bracketed operand.
    if previous.kind == K::Lower
        && previous.text == "yield"
        && !current.glued
        && matches!(current.kind, K::LParen | K::LBracket)
    {
        // Adjacency distinguishes a call or index from a suspension.
        return Gap::Space;
    }
    if matches!(current.kind, K::LParen | K::LBracket)
        && (ends_operand(previous.kind) || matches!(previous.kind, K::Bang | K::Fn))
    {
        return Gap::None;
    }
    // These contextual words are names before a call's parentheses.
    if current.kind == K::LParen && matches!(previous.kind, K::Eff | K::Effect | K::Handle) {
        return Gap::None;
    }
    Gap::Soft
}
/// Whether `effect`, `handle`, `copy` or `affine` is a name for spacing
/// after `.`, `fn` or `let`, or before an infix operator or `?`.
/// `copy (` and `affine (` are
/// calls of a value of that name except after `@` (`fn @copy (u64)`), and
/// `copy [` indexes one (#1327).
fn word_used_as_name(previous: Option<K>, current: K, next: Option<K>) -> bool {
    let modal = matches!(current, K::Copy | K::Affine);
    (matches!(current, K::Effect | K::Handle) || modal)
        && (matches!(previous, Some(K::Dot | K::Fn | K::Let))
            || next.is_some_and(|n| is_binary_operator(n) || n == K::Question)
            || (modal
                && next.is_some_and(|n| matches!(n, K::LParen | K::LBracket))
                && !matches!(previous, Some(K::At | K::AtAt))))
}
/// The widest short `if` expression that stays on one line, as rustfmt's
/// `single_line_if_else_max_width`.
const SHORT_IF_ELSE_WIDTH: usize = 50;
/// Where a short `if c { a } else { b }` starting at `start` ends: the index
/// of its last `}`, when each branch holds one expression and no comment, its
/// one-line width is at most `SHORT_IF_ELSE_WIDTH`, and it ends the
/// expression it is in. rustfmt keeps such an `if` on one line.
fn short_if_else(atoms: &[Piece<'_>], start: usize, end: Option<K>) -> Option<usize> {
    // 0: condition, 1: first branch, 2: `else`, 3: its `{`, 4: second branch.
    let mut state = 0;
    let mut depth = 0usize;
    let mut tokens = 0usize;
    let mut width = 0usize;
    let mut previous: Option<K> = None;
    let mut unary = false;
    let mut i = start;
    let close = loop {
        let atom = atoms.get(i)?;
        let kind = atom.kind;
        // A comment, a statement, a separator or a sugar boundary (`else` on
        // its own line in a template) can break the line, so the `if` cannot
        // be one group.
        if matches!(kind, K::Comment | K::BlockComment | K::Semi)
            || i > start && atom.sugar_gap.is_some()
            || depth == 0 && matches!(kind, K::Comma | K::Arrow)
        {
            return None;
        }
        if let Some(p) = previous {
            width = width.checked_add(usize::from(spaced(p, *atom, unary)))?;
        }
        width = width.checked_add(atom.text.chars().count())?;
        if width > SHORT_IF_ELSE_WIDTH {
            return None;
        }
        unary =
            matches!(kind, K::Minus | K::Bang | K::Tilde) && !previous.is_some_and(ends_operand);
        previous = Some(kind);
        match kind {
            K::LBrace if depth == 0 && (state == 0 && tokens > 1 || state == 3) => {
                state += 1;
                tokens = 0;
                depth += 1;
            }
            K::LBrace => return None,
            K::RBrace if depth == 1 && matches!(state, 1 | 4) => {
                if tokens == 0 {
                    return None;
                }
                if state == 4 {
                    break i;
                }
                state = 2;
                depth = 0;
            }
            K::Else if depth == 0 && state == 2 => state = 3,
            _ if depth == 0 && state != 0 => return None,
            K::LParen | K::LBracket => {
                depth += 1;
                tokens += 1;
            }
            K::RParen | K::RBracket | K::RBrace => {
                depth = depth.checked_sub(1)?;
                tokens += 1;
            }
            _ => tokens += 1,
        }
        i += 1;
    };
    let ends = atoms.get(close + 1).is_none_or(|a| {
        Some(a.kind) == end
            || matches!(
                a.kind,
                K::Semi | K::Comma | K::RParen | K::RBracket | K::RBrace
            )
    });
    ends.then_some(close)
}
/// A call's argument that, like rustfmt, stays on the call's line and breaks
/// inside instead, with nothing after its last delimiter: a one argument
/// that is a struct literal, a call or a `match` (`push(Row {`,
/// `wrap(inner(`, `n32(match x {`), or a last argument that is a block or a
/// closure with a block body, after arguments that stay on that line too
/// (`fold(xs, 0, |a, x| {`). `open` is the call's `(`. Returns the width of
/// the arguments up to and including the delimiter that breaks.
/// Whether the `(` at `open` groups one operand, which hugs its parentheses
/// like rustfmt (`(b || c)`): no comma, comment, block or sugar boundary
/// inside, so its contents can break without leaving their line's `(`.
fn grouping_paren(atoms: &[Piece<'_>], open: usize) -> bool {
    let mut depth = 0usize;
    for atom in &atoms[open + 1..] {
        if matches!(
            atom.kind,
            K::Comment | K::BlockComment | K::Semi | K::LBrace | K::RBrace
        ) || depth == 0 && atom.kind == K::Comma
            || atom.sugar_gap.is_some()
        {
            return false;
        }
        match atom.kind {
            K::LParen | K::LBracket => depth += 1,
            K::RParen | K::RBracket if depth == 0 => return true,
            K::RParen | K::RBracket => depth -= 1,
            _ => {}
        }
    }
    false
}
fn is_literal(kind: K) -> bool {
    matches!(
        kind,
        K::Int
            | K::Float
            | K::String
            | K::Character
            | K::Byte
            | K::ByteString
            | K::SuffixedInt
            | K::SuffixedFloat
            | K::True
            | K::False
    )
}
/// Whether the pattern `|` at `pipe` joins two alternatives that are each one
/// literal, perhaps negated (`-1 | 0x7538`).
fn literal_alternatives(atoms: &[Piece<'_>], pipe: usize) -> bool {
    let kind = |at: usize| atoms.get(at).map(|a| (a.kind, a.pattern));
    let bounds = |found: Option<(K, bool)>, open: K, close: K| {
        found.is_none_or(|(k, pattern)| {
            !pattern || matches!(k, K::Pipe | K::Comma) || k == open || k == close
        })
    };
    // The alternative after the `|`.
    let mut next = pipe + 1;
    if kind(next).is_some_and(|(k, _)| k == K::Minus) {
        next += 1;
    }
    if !kind(next).is_some_and(|(k, _)| is_literal(k))
        || !bounds(kind(next + 1), K::RParen, K::RBracket)
    {
        return false;
    }
    // The alternative before it.
    let Some(mut before) = pipe.checked_sub(2) else {
        return false;
    };
    if !kind(before + 1).is_some_and(|(k, _)| is_literal(k)) {
        return false;
    }
    if kind(before).is_some_and(|(k, _)| k == K::Minus) {
        match before.checked_sub(1) {
            Some(b) => before = b,
            None => return true,
        }
    }
    bounds(kind(before), K::LParen, K::LBracket)
}
/// Where a match arm's body that can stay on the `=>` line ends: the index of
/// its closing delimiter and the number of `?` after it, when the body is one struct literal, call, method
/// call, tuple or array (`Row { .. }`, `Some(f(x))`, `out.push(r)`, `(a, b)`,
/// `[a, b]`) that ends the arm.
/// rustfmt keeps such a body's first line after the `=>` when the body does
/// not fit on a line of its own.
fn arm_body(atoms: &[Piece<'_>], start: usize, end: Option<K>) -> Option<(usize, usize)> {
    // The path before a call's `(` or a struct literal's `{`: names joined
    // by `::`, or a method's receiver and name joined by `.`.
    let mut open = start;
    let mut last = None;
    let mut method = false;
    while let Some(atom) = atoms.get(open) {
        let fits = if last.is_none_or(|k| matches!(k, K::ColonColon | K::Dot)) {
            matches!(atom.kind, K::Lower | K::Upper | K::SelfKw)
        } else {
            matches!(atom.kind, K::ColonColon | K::Dot)
        };
        if !fits {
            break;
        }
        method |= atom.kind == K::Dot;
        last = Some(atom.kind);
        open += 1;
    }
    let opener = atoms.get(open)?;
    let opens_body = match (opener.kind, last) {
        (K::LParen, None | Some(K::Lower | K::Upper | K::SelfKw)) => true,
        (K::LBracket, None) => true,
        (K::LBrace, Some(K::Upper)) => opener.expr && !method,
        _ => false,
    };
    if !opens_body || opener.sugar_gap.is_some() || opener.tagged {
        return None;
    }
    let mut depth = 0usize;
    for (at, atom) in atoms.iter().enumerate().skip(open) {
        match atom.kind {
            K::LParen | K::LBracket | K::LBrace => depth += 1,
            K::RParen | K::RBracket | K::RBrace => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    // `?` may follow the body (`Some(f(x)?)?`).
                    let tries = atoms[at + 1..]
                        .iter()
                        .take_while(|a| a.kind == K::Question)
                        .count();
                    let after = atoms.get(at + 1 + tries).map(|a| a.kind);
                    return (after == Some(K::Comma) || after.is_none() || after == end)
                        .then_some((at, tries));
                }
            }
            _ => {}
        }
    }
    None
}
/// Keep a match arm's body on the `=>` line (`None => Row {`), as rustfmt
/// does, unless the body fits on a line of its own or its first line does not
/// fit after the `=>`. `at` is the arm's break, the last in `line.breaks`, and
/// the body's delimited group is the last doc on `line` but its `tries` `?`.
fn hug_arm_body(
    line: &mut Line,
    at: usize,
    tries: usize,
    line_start: usize,
    indent: usize,
    next: Option<&Piece<'_>>,
    document: &mut Document<'_>,
) -> Result<(), Error> {
    let Some(&(offset, level)) = line.breaks.get(at) else {
        return Ok(());
    };
    // A body whose chain still breaks at its dots moves to its own line.
    if level != ARM_BODY_PRECEDENCE || at + 1 != line.breaks.len() || offset + 1 >= line.docs.len()
    {
        return Ok(());
    }
    let mut widths = Vec::with_capacity(line.docs.len());
    for &doc in &line.docs {
        widths.push(document.width(doc)?);
    }
    let sum = |from: usize, to: usize, base: usize| {
        widths[from..to]
            .iter()
            .try_fold(base, |total, &w| total.checked_add(w?))
    };
    // The body and its arm's comma on a line of their own.
    let comma = usize::from(next.is_some_and(|a| a.kind == K::Comma));
    let alone = indent
        .checked_add(INDENT_WIDTH)
        .and_then(|column| sum(offset + 1, line.docs.len(), column.checked_add(comma)?));
    if alone.is_some_and(|w| w <= DEFAULT_LINE_WIDTH) {
        return Ok(());
    }
    // The first line: the arm up to `=>`, a space, the body's path and its
    // opening delimiter.
    let Some(last) = line
        .docs
        .len()
        .checked_sub(1 + tries)
        .filter(|&l| l > offset)
    else {
        return Ok(());
    };
    let head = sum(0, offset, line_start)
        .and_then(|w| sum(offset + 1, last, w.checked_add(1)?))
        .and_then(|w| w.checked_add(1));
    if head.is_none_or(|w| w > DEFAULT_LINE_WIDTH) {
        return Ok(());
    }
    // The pattern before `=>` keeps its own breaks (`A\n| B => Row {`), in a
    // group that breaks only when the pattern can't fit on one line.
    let space = document.push(Doc::Text(" "))?;
    if at == 0 {
        line.docs[offset] = space;
    } else {
        let pattern = line.layout(document, 0, offset, &line.breaks[..at], None)?;
        line.docs.splice(..=offset, [pattern, space]);
    }
    line.breaks.clear();
    Ok(())
}
fn overflow_argument(atoms: &[Piece<'_>], open: usize) -> Option<usize> {
    let first = atoms.get(open + 1)?;
    let mut i = open + 1;
    let mut width = 0usize;
    let delimiter = if let Some((brace, before)) = block_argument(atoms, open) {
        width = before;
        brace
    } else if first.kind == K::Match {
        // `match` and its scrutinee, up to the `{` of its arms.
        let mut depth = 0usize;
        let mut previous: Option<K> = None;
        let mut unary = false;
        loop {
            let atom = atoms.get(i)?;
            let kind = atom.kind;
            if matches!(kind, K::Comment | K::BlockComment | K::Semi)
                || depth == 0 && kind == K::Comma
                || atom.sugar_gap.is_some()
            {
                return None;
            }
            if kind == K::LBrace && depth == 0 {
                if i < open + 3 {
                    return None;
                }
                width = width.checked_add(2)?;
                break i;
            }
            if let Some(p) = previous {
                width = width.checked_add(usize::from(spaced(p, *atom, unary)))?;
            }
            width = width.checked_add(atom.text.chars().count())?;
            unary = matches!(kind, K::Minus | K::Bang | K::Tilde)
                && !previous.is_some_and(ends_operand);
            previous = Some(kind);
            match kind {
                K::LParen | K::LBracket => depth += 1,
                K::RParen | K::RBracket => depth = depth.checked_sub(1)?,
                K::LBrace | K::RBrace => return None,
                _ => {}
            }
            i += 1;
        }
    } else {
        // A path: `Row`, `ast::Node`, `wrap`, `Option::Some`.
        if first.kind == K::Sink && atoms.get(i + 1).is_some_and(|a| a.kind == K::Upper) {
            width = first.text.len() + 1;
            i += 1;
        }
        let mut name = true;
        loop {
            let atom = atoms.get(i)?;
            match atom.kind {
                K::Lower | K::Upper if name => name = false,
                K::ColonColon if !name => name = true,
                K::LParen if !name && i > open + 1 => {
                    width = width.checked_add(1)?;
                    break i;
                }
                K::LBrace
                    if !name
                        && atoms[i - 1].kind == K::Upper
                        && atom.expr
                        && tagged_layout(atoms, i) == Tagged::No =>
                {
                    width = width.checked_add(2)?;
                    break i;
                }
                _ => return None,
            }
            if atom.sugar_gap.is_some() {
                return None;
            }
            width = width.checked_add(atom.text.chars().count())?;
            i += 1;
        }
    };
    // The delimiter holds something and closes right before the call's `)`.
    let mut depth = 0usize;
    let mut j = delimiter;
    loop {
        let atom = atoms.get(j)?;
        if atom.sugar_gap.is_some() {
            return None;
        }
        match atom.kind {
            K::LParen | K::LBracket | K::LBrace => depth += 1,
            K::RParen | K::RBracket | K::RBrace => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    break;
                }
            }
            _ => {}
        }
        j += 1;
    }
    (j > delimiter + 1 && atoms.get(j + 1)?.kind == K::RParen).then_some(width)
}
/// Where `block_argument` is relative to a closure's parameters.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Params {
    Outside,
    Inside,
    After,
}
/// A call's last argument that is a block or a closure with a block body,
/// after arguments with no braces, comments or other closures in them: the
/// block's `{` and the width of the arguments up to and including it.
fn block_argument(atoms: &[Piece<'_>], open: usize) -> Option<(usize, usize)> {
    let mut i = open + 1;
    let mut width = 0usize;
    let mut depth = 0usize;
    let mut previous: Option<K> = None;
    let mut unary = false;
    let mut params = Params::Outside;
    loop {
        let atom = atoms.get(i)?;
        let kind = atom.kind;
        if matches!(kind, K::Comment | K::BlockComment | K::Semi | K::RBrace)
            || atom.sugar_gap.is_some()
        {
            return None;
        }
        // The first token of an argument.
        let starts = depth == 0 && previous.is_none_or(|p| p == K::Comma);
        if kind == K::LBrace {
            if depth != 0
                || atom.tagged
                || !(params == Params::After || starts && params == Params::Outside)
            {
                return None;
            }
            return width
                .checked_add(1 + usize::from(previous.is_some()))
                .map(|w| (i, w));
        }
        if params == Params::After && depth == 0 && kind == K::Comma {
            return None;
        }
        // Spaced as `sequence` spaces a closure's parameters: they hug their
        // pipes.
        let space = match previous {
            None => false,
            Some(K::Pipe) if params == Params::Inside => kind == K::Pipe,
            Some(K::Comma) if params == Params::Inside => true,
            Some(_) if params == Params::Inside && kind == K::Pipe => false,
            Some(p) => spaced(p, *atom, unary),
        };
        if kind == K::Pipe {
            params = match params {
                Params::Outside if starts => Params::Inside,
                Params::Inside => Params::After,
                _ => return None,
            };
        }
        width = width.checked_add(usize::from(space))?;
        width = width.checked_add(atom.text.chars().count())?;
        unary =
            matches!(kind, K::Minus | K::Bang | K::Tilde) && !previous.is_some_and(ends_operand);
        previous = Some(kind);
        match kind {
            K::LParen | K::LBracket => depth += 1,
            K::RParen | K::RBracket => depth = depth.checked_sub(1)?,
            _ => {}
        }
        i += 1;
    }
}
/// Whether a space separates two tokens on one line, for the width
/// estimates of `short_if_else` and `overflow_argument`.
fn spaced(previous: K, atom: Piece<'_>, unary: bool) -> bool {
    if matches!(previous, K::LParen | K::LBracket)
        || matches!(atom.kind, K::RParen | K::RBracket)
        || unary
    {
        false
    } else if previous == K::LBrace || atom.kind == K::RBrace {
        true
    } else {
        let previous_piece = Piece {
            kind: previous,
            ..atom
        };
        !matches!(
            gap(previous_piece, atom, false, previous == K::RBrace),
            Gap::None | Gap::Empty
        )
    }
}
/// How a tagged sugar call lays out its braces.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Tagged {
    /// Not a tagged call, or one whose contents hold a top-level `;` or a
    /// comment: an ordinary block.
    No,
    /// Contents that open with a block (`sum{ { .. } | x in xs }`): the
    /// call hugs the block, which stays on one line when it fits, and the
    /// clause after it follows its `}`.
    Hug,
    /// Other contents (`zip{ a, b }`): spaced like a struct literal, on one
    /// line when they fit.
    List,
}
fn tagged_layout(atoms: &[Piece<'_>], open: usize) -> Tagged {
    if !atoms[open].tagged {
        return Tagged::No;
    }
    let mut depth = 0usize;
    for atom in &atoms[open + 1..] {
        match atom.kind {
            K::LParen | K::LBracket | K::LBrace => depth += 1,
            K::RParen | K::RBracket | K::RBrace if depth == 0 => break,
            K::RParen | K::RBracket | K::RBrace => depth -= 1,
            K::Comment | K::BlockComment => return Tagged::No,
            K::Semi if depth == 0 => return Tagged::No,
            _ => {}
        }
    }
    if atoms.get(open + 1).is_some_and(|a| a.kind == K::LBrace) {
        Tagged::Hug
    } else {
        Tagged::List
    }
}
fn has_outer_comma(atoms: &[Piece<'_>]) -> bool {
    let mut depth = 0;
    for atom in atoms {
        match atom.kind {
            K::Comma if depth == 0 => return true,
            K::LParen | K::LBracket | K::LBrace => depth += 1,
            K::RParen | K::RBracket | K::RBrace => depth -= 1,
            _ => {}
        }
    }
    false
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Fill {
    None,
    Imports,
    Scalars,
}

fn scalar_list(atoms: &[Piece<'_>], end: K) -> bool {
    const MAX_PACKED_SCALAR_BYTES: usize = 20;
    let mut atoms = atoms.iter().peekable();
    loop {
        let Some(mut atom) = atoms.next() else {
            return false;
        };
        let negative = atom.kind == K::Minus;
        if negative {
            let Some(number) = atoms.next() else {
                return false;
            };
            atom = number;
        }
        let scalar = matches!(atom.kind, K::Int | K::Float)
            || !negative
                && matches!(
                    atom.kind,
                    K::Lower | K::Upper | K::True | K::False | K::String
                );
        if !scalar || atom.text.len() + usize::from(negative) > MAX_PACKED_SCALAR_BYTES {
            return false;
        }
        match atoms.next().map(|a| a.kind) {
            Some(K::Comma) if atoms.peek().is_some_and(|a| a.kind == end) => return true,
            Some(K::Comma) => {}
            kind => return kind == Some(end),
        }
    }
}

// One flag per enclosing layout, mirrored by the Vesper port's `sequence`.
#[allow(clippy::too_many_arguments)]
fn sequence<'a>(
    atoms: &[Piece<'a>],
    pos: &mut usize,
    end: Option<K>,
    block: bool,
    fill: Fill,
    hug: bool,
    // The sequence holds items (the module, or an `impl`, `trait` or `test`
    // body), where a multi-line item is followed by one blank line.
    items: bool,
    // The least column a line inside this sequence can start at: every
    // delimiter or block it is nested in adds 4 once it breaks, and a line
    // break inside one means it broke.
    indent: usize,
    // The column the sequence's first line starts at, when the lines before
    // it are as estimated: `indent`, unless the sequence is a call's one
    // argument kept on the call's line.
    column: usize,
    document: &mut Document<'a>,
) -> Result<DocId, Error> {
    // A delimited, non-block list breaks at its comma separators: those soft
    // lines belong to the enclosing delimiter group, and every item is its own
    // group. Ordinary spaces never break, so an overlong line breaks its
    // delimiters (and member-chain dots) before anything else.
    let list = end.is_some() && !block;
    let mut output = Vec::new();
    let mut line = Line::default();
    let mut previous: Option<Piece<'a>> = None;
    let mut previous_block = false;
    let mut attribute_args = false;
    let mut after_attribute = false;
    let mut previous_unary = false;
    let mut previous_ends_operand = false;
    // Inside a package name `@scope/name` (`use` and trait paths), whose
    // tokens must stay adjacent for the parser.
    let mut package = false;
    // Inside the head of an `if`, `match`, `for` or `while` at this level,
    // up to its `{`: the parser admits no struct literal there, so a type
    // name before `{` ends the head (`for i in 0..N {`).
    let mut head = false;
    // Imports and scalar literals can pack multiple items on a line. Keep
    // each separator's place in output so it can break with its next item.
    let mut separators = Vec::new();
    let mut commented = false;
    // The previous atom was a non-empty parameter list before `->`.
    let mut previous_params = false;
    let mut previous_hugged = false;
    // The member chain being built on `line` (`out.rows.push(..)`).
    let mut chain = Chain::default();
    // A short `if c { a } else { b }` laid out on `line` as one group: the
    // index of its last `}`, and where its docs and breaks start on `line`.
    let mut short_if: Option<(usize, usize, usize)> = None;
    // Inside a closure's parameters (`|x: T|`), after its opening `|`.
    let mut closure_params = false;
    // Right after a closure's opening `|`.
    let mut closure_open = false;
    // The column `line` starts at.
    let mut line_start = column;
    // A call's arguments kept on its line (`fold(xs, 0, |a, x| {`), which
    // start past `indent`: their commas never break.
    let inline = list && column != indent;
    // The previous atom was a block holding at least one token, which always
    // takes more than one line.
    let mut previous_lines = false;
    // The item being laid out has an `fn`, so its block holds statements.
    let mut item_fn = false;
    // A match arm's body that may stay on the `=>` line: the index of its
    // break in `line.breaks` and of its last atom, and the number of `?`
    // after its closing delimiter.
    let mut arm: Option<(usize, usize, usize)> = None;
    while *pos < atoms.len() && Some(atoms[*pos].kind) != end {
        let current = atoms[*pos];
        let trailing_comment = current.kind == K::Comment
            && current.same_line
            && previous.is_some_and(|p| matches!(p.kind, K::Semi | K::Comma));
        // An `if` used as a value (`let x = if ..`, an argument, a match arm,
        // a block's last expression), as rustfmt decides.
        let starts_short_if = short_if.is_none()
            && current.kind == K::If
            && !previous.is_some_and(|p| p.kind == K::Else);
        // An `if` that starts a statement is a value only as its block's last
        // expression.
        let starts_statement = block
            && previous.is_none_or(|p| {
                previous_block || matches!(p.kind, K::Semi | K::Comment | K::BlockComment)
            });
        let short_if_close = if starts_short_if {
            short_if_else(atoms, *pos, end).filter(|&close| {
                !starts_statement || atoms.get(close + 1).is_none_or(|a| Some(a.kind) == end)
            })
        } else {
            None
        };
        // `{` after `.` or `::` opens a list, not a block: a tagged literal or
        // a `use` group (`use a::{b, c};`), which stays on one line when it fits.
        let is_block = current.kind == K::LBrace
            && previous.is_none_or(|p| !matches!(p.kind, K::Dot | K::ColonColon));
        // A struct literal or pattern (`Point { x: 1, y: 2 }`) is a list
        // too, spaced inside its braces.
        let is_record =
            is_block && current.expr && !head && previous.is_some_and(|p| p.kind == K::Upper);
        let tagged = if is_block && !is_record {
            tagged_layout(atoms, *pos)
        } else {
            Tagged::No
        };
        let is_block = is_block && !is_record && tagged == Tagged::No;
        // The block a hugging tagged call opens with.
        let hugged = hug && is_block && previous.is_none();
        // A branch of a short `if` breaks only with the whole `if`.
        let soft_block = is_block && short_if.is_some();
        // The block after an `if`, `match`, `for` or `while` head.
        let after_head = is_block && head;
        if matches!(current.kind, K::If | K::Match)
            || current.kind == K::Lower && matches!(current.text, "for" | "while")
        {
            head = true;
        } else if matches!(current.kind, K::LBrace | K::Semi) {
            head = false;
        }
        package = current.glued
            && previous.is_some_and(|p| {
                (p.kind == K::At && current.kind == K::Lower)
                    || (package && matches!(current.kind, K::Lower | K::Minus | K::Slash | K::Int))
            });
        let spacing = if previous.is_none() {
            Gap::None
        } else if trailing_comment {
            Gap::Space
        } else if after_attribute {
            Gap::Hard
        } else if let Some(gap) = current.sugar_gap {
            gap
        } else if previous.is_some_and(|p| {
            p.kind == K::Tilde && current.kind == K::Gt && current.glued
                || current.in_type
                    && current.kind == K::LParen
                    && matches!(p.kind, K::Copy | K::Affine | K::Linear)
        }) {
            Gap::None
        } else if hug && previous_hugged {
            // The clause after a hugged block follows its `}`, and a `:` or
            // `,` stays glued to it.
            match previous.map(|p| gap(p, current, block, false)) {
                Some(Gap::None) => Gap::None,
                _ => Gap::Space,
            }
        } else if previous_unary || package {
            Gap::None
        } else if list && previous.is_some_and(|p| p.kind == K::Semi) {
            // `[T; N]` and `[x; N]` (§5): a `;` inside brackets is a
            // separator within one line, not the end of a statement.
            Gap::Soft
        } else {
            previous.map_or(Gap::None, |p| gap(p, current, block, previous_block))
        };
        // A return type follows its parameter list on the same line, as in
        // rustfmt: the list breaks first (`) -> T {`).
        let spacing = match spacing {
            Gap::Return if previous_params || current.in_type => Gap::Soft,
            Gap::Soft
                if current.expr
                    && !is_block
                    && current.sugar_gap.is_none()
                    && !matches!(current.kind, K::Comment | K::BlockComment)
                    && previous.is_some_and(|p| p.kind == K::FatArrow && p.expr) =>
            {
                Gap::Operator(ARM_BODY_PRECEDENCE)
            }
            spacing => spacing,
        };
        // A `|` that follows no operand opens a closure's parameters, and the
        // next `|` closes them: only a bitwise `|` breaks like an operator.
        // The parameters hug their pipes, as in `|x: T| e`.
        let spacing = if current.kind == K::Pipe && current.sugar_gap.is_none() {
            let or_pattern = atoms[*pos + 1..]
                .iter()
                .find(|a| !a.kind.trivia())
                .is_some_and(|a| a.pattern);
            let operator = matches!(spacing, Gap::Operator(_));
            if or_pattern {
                if matches!(spacing, Gap::Hard) {
                    spacing
                } else if literal_alternatives(atoms, *pos) {
                    Gap::Operator(OR_LITERAL_PRECEDENCE)
                } else {
                    Gap::Operator(OR_PATTERN_PRECEDENCE)
                }
            } else if closure_params {
                closure_params = false;
                closure_open = false;
                // A line comment keeps its line break, and the two pipes of
                // an empty `| |` keep their space so they don't become `||`.
                if previous.is_some_and(|p| p.kind == K::Pipe) {
                    Gap::Space
                } else if matches!(spacing, Gap::Hard) {
                    spacing
                } else {
                    Gap::None
                }
            } else {
                // A `|` after an operand that isn't spaced as an operator
                // (a comprehension's `{ .. } | x in xs`) opens nothing.
                closure_params = !operator && !previous.is_some_and(|p| ends_operand(p.kind));
                closure_open = closure_params;
                spacing
            }
        } else if closure_open {
            closure_open = false;
            if matches!(spacing, Gap::Hard) {
                spacing
            } else {
                Gap::None
            }
        } else if closure_params && previous.is_some_and(|p| p.kind == K::Comma) {
            Gap::Space
        } else {
            spacing
        };
        // Anything but an attached token ends the operand and its chain.
        if is_block || !matches!(spacing, Gap::None | Gap::Empty) {
            chain.finish(&mut line, indent, document)?;
        }
        let after_comma = previous.is_some_and(|p| p.kind == K::Comma);
        let near_comment = matches!(current.kind, K::Comment | K::BlockComment)
            || previous.is_some_and(|p| p.kind == K::BlockComment);
        commented |= matches!(current.kind, K::Comment | K::BlockComment);
        match spacing {
            Gap::Hard => {
                line.flush(document, &mut output)?;
                line_start = indent;
                // A multi-line item is followed by one blank line, before the
                // comments that lead the next item.
                // A comment after the item's `}` on its line moves to a
                // line of its own too, so it is no exception.
                let after_item = items && previous_lines && current.in_item;
                item_fn = false;
                // Keep at most one blank line where the source had one or more
                // between two items; the bare newline leaves no indentation.
                if current.blank || after_item {
                    output.push(document.push(Doc::Text("\n"))?);
                }
                output.push(document.push(Doc::HardLine)?);
            }
            Gap::Soft if list && after_comma && !inline => {
                line.flush(document, &mut output)?;
                line_start = indent;
                separators.push(output.len());
                output.push(document.push(Doc::SoftLineOrSpace)?);
            }
            Gap::Soft if !is_block && near_comment => {
                line.push(document.push(Doc::SoftLineOrSpace)?)
            }
            Gap::Space | Gap::Soft if !is_block || soft_block => {
                line.push(document.push(Doc::Text(" "))?)
            }
            Gap::Return => {
                line.flush(document, &mut output)?;
                line_start = indent;
                let lead = document.push(Doc::SoftLineOrSpace)?;
                line.push_break(lead, 1);
            }
            Gap::Empty => {
                line.push_break(document.push(Doc::SoftLineOrEmpty)?, 12);
                chain.dot(line.breaks.len() - 1);
            }
            Gap::Operator(precedence) => {
                if precedence == ARM_BODY_PRECEDENCE && !head {
                    arm = arm_body(atoms, *pos, end)
                        .map(|(close, tries)| (line.breaks.len(), close + tries, tries));
                }
                line.push_break(document.push(Doc::SoftLineOrSpace)?, precedence);
            }
            _ => {}
        }
        if is_block && !soft_block {
            // A block after a list's comma starts its own line when the list
            // breaks, with no space before its `{`.
            let separated = matches!(spacing, Gap::Soft) && list && after_comma && !inline;
            let spaced = matches!(spacing, Gap::Soft | Gap::Space) && !separated;
            if spaced && after_head && (!line.breaks.is_empty() || line.grouped) {
                line.flush_head(document, &mut output)?;
            } else {
                line.flush(document, &mut output)?;
                if spaced {
                    output.push(document.push(Doc::Text(" "))?);
                }
            }
            line_start = indent;
        }
        if let Some(close) = short_if_close {
            short_if = Some((close, line.docs.len(), line.breaks.len()));
        }
        let attribute = current.in_item
            && previous.is_some_and(|p| p.kind == K::At)
            && matches!(
                current.text,
                "test" | "test_case" | "case" | "fip" | "derive" | "export"
            );
        let empty_block = is_block && atoms.get(*pos + 1).is_some_and(|a| a.kind == K::RBrace);
        let block_items = items && is_block && !item_fn;
        item_fn |= current.kind == K::Fn;
        *pos += 1;
        let inner_start = *pos;
        let mut params = false;
        let mut grouped = false;
        let node = if matches!(current.kind, K::LParen | K::LBracket | K::LBrace) {
            let tuple = current.kind == K::LParen
                && previous.is_none_or(|p| {
                    (current.in_type || current.expr)
                        && !ends_operand(p.kind)
                        && !matches!(p.kind, K::Bang | K::Fn)
                        && !(current.in_type && matches!(p.kind, K::Copy | K::Affine | K::Linear))
                });
            let close = match current.kind {
                K::LParen => K::RParen,
                K::LBracket => K::RBracket,
                _ => K::RBrace,
            };
            let empty = atoms.get(*pos).is_some_and(|a| a.kind == close);
            let start = document.push(Doc::Text(current.text))?;
            let fill =
                if current.kind == K::LBrace && previous.is_some_and(|p| p.kind == K::ColonColon) {
                    Fill::Imports
                } else if current.expr
                    && (tuple
                        || current.kind == K::LBracket
                            && previous.is_none_or(|p| !ends_operand(p.kind)))
                    && scalar_list(&atoms[*pos..], close)
                {
                    Fill::Scalars
                } else {
                    Fill::None
                };
            // A call's one argument, or a closure after its others, stays on
            // the call's line when its first line fits there, as in rustfmt
            // (`push(Row {`, `fold(xs, 0, |a, x| {`), and breaks inside
            // instead: the column the arguments would start at.
            let call = current.kind == K::LParen
                && current.expr
                && previous.is_some_and(|p| matches!(p.kind, K::Lower | K::Upper | K::RBracket));
            // A parenthesized operand (`a && (b || c)`) hugs its parentheses
            // like rustfmt: its operators break inside them, nested one level.
            let grouping = current.kind == K::LParen
                && current.expr
                && !empty
                && previous.is_none_or(|p| {
                    !matches!(
                        p.kind,
                        K::Lower | K::Upper | K::RParen | K::RBracket | K::Gt
                    ) && (p.kind != K::Bang || previous_unary)
                })
                && grouping_paren(atoms, *pos - 1);
            grouped = grouping;
            // The column after the `(`.
            let after_open = if call || grouping {
                let mut width = Some(line_start);
                for &doc in &line.docs {
                    width = match (width, document.width(doc)?) {
                        (Some(a), Some(b)) => a.checked_add(b),
                        _ => None,
                    };
                }
                width.and_then(|w| w.checked_add(1))
            } else {
                None
            };
            let overflow = if call {
                after_open
                    .zip(overflow_argument(atoms, *pos - 1))
                    .filter(|&(at, head)| at.saturating_add(head) <= DEFAULT_LINE_WIDTH)
                    .map(|(at, _)| at)
            } else {
                None
            };
            // A hugging call does not indent its contents, nor does a call
            // whose argument stays on its line, nor a parenthesized operand.
            let inner_indent = if tagged == Tagged::Hug || overflow.is_some() || grouping {
                indent
            } else {
                indent.checked_add(INDENT_WIDTH).ok_or(Error::Overflow)?
            };
            let inner = sequence(
                atoms,
                pos,
                Some(close),
                is_block,
                fill,
                tagged == Tagged::Hug,
                block_items,
                inner_indent,
                overflow
                    .or(after_open.filter(|_| grouping))
                    .unwrap_or(inner_indent),
                document,
            )?;
            let last_is_line_comment = *pos > 0 && atoms[*pos - 1].kind == K::Comment;
            // Keep the required comma in a singleton tuple without making
            // the tuple vertical.
            let trailing_comma = !is_block
                && atoms[inner_start..*pos]
                    .iter()
                    .rposition(|a| !matches!(a.kind, K::Comment | K::BlockComment))
                    .is_some_and(|i| {
                        atoms[inner_start + i].kind == K::Comma
                            && (!tuple || has_outer_comma(&atoms[inner_start..inner_start + i]))
                    });
            let closing = atoms
                .get(*pos)
                .filter(|a| a.kind == close)
                .ok_or(Error::Conservation)?;
            *pos += 1;
            let finish = document.push(Doc::Text(closing.text))?;
            params = current.kind == K::LParen
                && !empty
                && !current.in_type
                && !current.expr
                && !attribute_args
                && atoms.get(*pos).is_some_and(|a| {
                    matches!(a.kind, K::Arrow | K::Eff) || a.kind == K::Lower && a.text == "where"
                });
            if empty {
                document.push(Doc::Concat(vec![start, finish]))?
            } else if overflow.is_some() || grouping {
                let all = document.push(Doc::Concat(vec![start, inner, finish]))?;
                document.push(Doc::Group(all))?
            } else {
                let lead = document.push(if hugged || soft_block {
                    Doc::SoftLineOrSpace
                } else if tagged == Tagged::Hug {
                    Doc::Text(" ")
                } else if is_block || trailing_comma {
                    Doc::HardLine
                } else if is_record || tagged == Tagged::List {
                    Doc::SoftLineOrSpace
                } else {
                    Doc::SoftLineOrEmpty
                })?;
                let content = document.push(Doc::Concat(vec![lead, inner]))?;
                // A hugging call does not indent: its block nests its own lines.
                let nest = if tagged == Tagged::Hug {
                    content
                } else {
                    document.push(Doc::Nest(INDENT_WIDTH, content))?
                };
                let trail = document.push(if soft_block || hugged && !last_is_line_comment {
                    Doc::SoftLineOrSpace
                } else if tagged == Tagged::Hug {
                    Doc::Text(" ")
                } else if is_block || last_is_line_comment || trailing_comma {
                    Doc::HardLine
                } else if is_record || tagged == Tagged::List {
                    Doc::SoftLineOrSpace
                } else {
                    Doc::SoftLineOrEmpty
                })?;
                let all = document.push(Doc::Concat(vec![start, nest, trail, finish]))?;
                // A parameter list before `->` shares its line's group, so it
                // breaks whenever the signature with its return type cannot
                // fit on one line; a short `if`'s branch shares the `if`'s. A
                // hugged block shares the group of its call, so it breaks
                // before the clause after it does.
                if params || soft_block || hugged {
                    all
                } else {
                    document.push(Doc::Group(all))?
                }
            }
        } else {
            document.push(if matches!(current.kind, K::Comment | K::BlockComment) {
                Doc::Comment(current.text)
            } else {
                Doc::Text(current.text)
            })?
        };
        if is_block && !soft_block {
            output.push(node);
        } else {
            line.push(node);
            line.grouped |= grouped;
            chain.push(
                document.width(node)?,
                current.kind == K::LParen,
                current.kind,
            )?;
        }
        // The arm's body ends: it stays on the `=>` line when it can't fit
        // on a line of its own but its first line fits after the `=>`.
        if let Some((at, _, tries)) = arm.filter(|&(_, last, _)| *pos > last) {
            arm = None;
            // A method call's chain ends with the body, so its dots that
            // stay together are glued before the body is measured.
            chain.finish(&mut line, indent, document)?;
            hug_arm_body(
                &mut line,
                at,
                tries,
                line_start,
                indent,
                atoms.get(*pos),
                document,
            )?;
        }
        // The short `if` ends: it becomes one group that breaks like any
        // other `if`, with the breaks in its condition kept on one line.
        if let Some((close, docs, breaks)) = short_if.filter(|&(close, _, _)| *pos > close) {
            let _ = close;
            short_if = None;
            // Unless the line broke inside the `if`, which `short_if_else`
            // rules out, leaving nothing to group.
            if docs <= line.docs.len() && breaks <= line.breaks.len() {
                for &(offset, level) in &line.breaks[breaks..] {
                    line.docs[offset] = document.push(if level == 12 {
                        Doc::Nil
                    } else {
                        Doc::Text(" ")
                    })?;
                }
                line.breaks.truncate(breaks);
                let inner = document.push(Doc::Concat(line.docs.split_off(docs)))?;
                line.push(document.push(Doc::Group(inner))?);
            }
        }
        previous_block = is_block;
        previous_lines = is_block && !soft_block && !empty_block;
        after_attribute = attribute_args && current.kind == K::LParen
            || attribute
                && (current.text == "fip" || atoms.get(*pos).is_none_or(|a| a.kind != K::LParen));
        attribute_args = attribute && !after_attribute;
        previous_params = params;
        previous_hugged = hugged;
        // A prefix `-`/`!` binds to its operand with no space.
        previous_unary =
            matches!(current.kind, K::Minus | K::Bang | K::Tilde) && !previous_ends_operand;
        let used_as_name = word_used_as_name(
            previous.map(|p| p.kind),
            current.kind,
            atoms.get(*pos).map(|a| a.kind),
        );
        let kind = match current.kind {
            K::LParen => K::RParen,
            K::LBracket => K::RBracket,
            K::LBrace => K::RBrace,
            // A contextual keyword used as a name spaces like one.
            _ if used_as_name => K::Lower,
            _ => current.kind,
        };
        if !matches!(kind, K::Comment | K::BlockComment) {
            previous_ends_operand = ends_operand(kind);
        }
        previous = Some(Piece {
            kind,
            blank: false,
            sugar_gap: None,
            tagged: false,
            ..current
        });
    }
    chain.finish(&mut line, indent, document)?;
    line.flush(document, &mut output)?;
    if fill == Fill::Scalars
        || fill == Fill::Imports && !commented && previous.is_some_and(|p| p.kind != K::Comma)
    {
        let mut filled = Vec::new();
        let mut from = 0;
        for (i, &at) in separators.iter().enumerate() {
            if i == 0 {
                filled.extend_from_slice(&output[..at]);
            } else {
                let item = document.push(Doc::Concat(output[from..at].to_vec()))?;
                filled.push(document.push(Doc::Group(item))?);
            }
            from = at;
        }
        if !separators.is_empty() {
            let item = document.push(Doc::Concat(output[from..].to_vec()))?;
            filled.push(document.push(Doc::Group(item))?);
            output = filled;
        }
    }
    document.push(Doc::Concat(output))
}
