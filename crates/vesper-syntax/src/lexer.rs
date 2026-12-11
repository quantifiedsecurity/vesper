use crate::ast::{Diagnostic, Span};
use logos::Logos;

/// Semantic name of a lower-case identifier. The token span retains its spelling.
pub(crate) fn lower_name(text: &str) -> &str {
    text.strip_prefix("r#").unwrap_or(text)
}

// Keep the decoder's table in declaration order, which is also the
// discriminant layout used by the Vesper front end.
macro_rules! token_kinds {
    ($($(#[$attr:meta])* $kind:ident,)*) => {
        #[derive(Logos, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        #[repr(u16)]
        pub enum TokenKind {
            $($(#[$attr])* $kind,)*
        }

        const WIRE_KINDS: &[TokenKind] = &[$(TokenKind::$kind),*];
    };
}

token_kinds! {
    #[regex(r"[ \t\r\n\x0C]+")]
    Whitespace,
    #[regex(r"//[^\n]*")]
    Comment,
    #[token("/*", block_comment)]
    BlockComment,
    #[regex(r"[A-Z][A-Za-z0-9_]*")]
    Upper,
    #[regex(r"(r#)?[a-z_][A-Za-z0-9_]*")]
    Lower,
    #[regex(
        r"[0-9][0-9_]*\.[0-9][0-9_]*([eE][+-]?[0-9][0-9_]*)?|[0-9][0-9_]*[eE][+-]?[0-9][0-9_]*"
    )]
    Float,
    #[regex(r"0[xX][0-9a-fA-F_]+|0[bB][01][01_]*|0[oO][0-7][0-7_]*|[0-9][0-9_]*")]
    Int,
    #[regex(r#""([^"\\]|\\.)*""#)]
    #[regex(r##"r#*""##, raw_string)]
    #[token("\"\"\"", multiline_string)]
    String,
    #[token("struct")]
    Struct,
    #[token("enum")]
    Enum,
    #[token("effect")]
    Effect,
    #[token("impl")]
    Impl,
    #[token("fn")]
    Fn,
    #[token("let")]
    Let,
    #[token("copy")]
    Copy,
    #[token("affine")]
    Affine,
    #[token("linear")]
    Linear,
    // Preserve the old wire discriminant. Source lexes `mod` as Lower.
    Mod,
    #[token("eff")]
    Eff,
    #[token("in")]
    In,
    #[token("inout")]
    Inout,
    #[token("sink")]
    Sink,
    #[token("self")]
    SelfKw,
    #[token("handle")]
    Handle,
    #[token("state")]
    State,
    #[token("with")]
    With,
    #[token("return")]
    Return,
    #[token("match")]
    Match,
    #[token("if")]
    If,
    #[token("else")]
    Else,
    #[token("true")]
    True,
    #[token("false")]
    False,
    #[token("(")]
    LParen,
    #[token(")")]
    RParen,
    #[token("{")]
    LBrace,
    #[token("}")]
    RBrace,
    #[token("[")]
    LBracket,
    #[token("]")]
    RBracket,
    #[token(",")]
    Comma,
    #[token(";")]
    Semi,
    #[token(":")]
    Colon,
    #[token("::")]
    ColonColon,
    #[token(".")]
    Dot,
    #[token("?")]
    Question,
    #[token("@")]
    At,
    #[token("@@")]
    AtAt,
    #[token("->")]
    Arrow,
    #[token("=>")]
    FatArrow,
    #[token("=")]
    Eq,
    #[token("+=")]
    PlusEq,
    #[token("*=")]
    StarEq,
    #[token("/=")]
    SlashEq,
    #[token("%=")]
    PercentEq,
    #[token("-=")]
    MinusEq,
    #[token("+")]
    Plus,
    #[token("-")]
    Minus,
    #[token("*")]
    Star,
    #[token("/")]
    Slash,
    #[token("%")]
    Percent,
    #[token("==")]
    EqEq,
    #[token("!=")]
    Ne,
    #[token("<")]
    Lt,
    #[token("<=")]
    Le,
    #[token(">")]
    Gt,
    #[token(">=")]
    Ge,
    #[token("&&")]
    And,
    #[token("||")]
    Or,
    #[token("!")]
    Bang,
    #[token("|")]
    Pipe,
    Error,
    Eof,
    // Append only: existing token discriminants are stable. Batch parsing still
    // rejects macro source and does not gain macro execution.
    #[token("$")]
    Dollar,
    #[token("~")]
    Tilde,
    #[token("|=")]
    PipeEq,
    #[token("&=")]
    AmpEq,
    #[token("..")]
    DotDot,
    #[token("..=")]
    DotDotEq,
    #[token("&")]
    Amp,
    #[token("^")]
    Caret,
    #[token("<<")]
    Shl,
    #[token(">>")]
    Shr,
    /// Quoted operator delimiter, recognized only by the sugar surface lexer.
    Backtick,
    #[token("^=")]
    CaretEq,
    #[token("<<=")]
    ShlEq,
    #[token(">>=")]
    ShrEq,
    /// Leading UTF-8 byte order mark and interpreter line, respectively.
    Bom,
    Shebang,
    #[token("+%")]
    WrapAdd,
    #[token("-%")]
    WrapSub,
    #[token("*%")]
    WrapMul,
    #[token("<<%")]
    WrapShl,
    #[token(">>%")]
    WrapShr,
    #[token(":>")]
    CastWiden,
    #[token("as%")]
    CastWrap,
    #[token("as?")]
    CastCheck,
    #[token("+|")]
    SatAdd,
    #[token("-|")]
    SatSub,
    #[token("*|")]
    SatMul,
    #[token("as|")]
    CastSaturating,
    #[regex(r"'([^\\'\r\n]|\\[^\r\n])*'")]
    Character,
    #[regex(r"b'([^\\'\r\n]|\\[^\r\n])*'")]
    Byte,
    #[regex(r"(0[xX][0-9a-fA-F_]+|0[bB][01][01_]*|0[oO][0-7][0-7_]*|[0-9][0-9_]*)([iu](8|16|32|64|128|size))")]
    SuffixedInt,
    #[regex(r"[0-9][0-9_]*(\.[0-9][0-9_]*)?([eE][+-]?[0-9][0-9_]*)?f(32|64)")]
    SuffixedFloat,
    #[regex(r#"b"([^"\\\r\n]|\\[^\r\n])*""#)]
    ByteString,
    #[token("??")]
    Coalesce,
    #[token("!?")]
    RequireSome,
    #[token("out")]
    Out,
    /// Reserved for the Vesper specification lexer.
    SpecHash,
    #[token("~>")]
    StrongUpdate,
}

fn raw_string(lex: &mut logos::Lexer<TokenKind>) -> bool {
    let hashes = lex.slice().len() - 2;
    let rest = lex.remainder().as_bytes();
    for (i, byte) in rest.iter().enumerate() {
        if *byte == b'"'
            && rest
                .get(i + 1..i + 1 + hashes)
                .is_some_and(|tail| tail.iter().all(|byte| *byte == b'#'))
        {
            lex.bump(i + 1 + hashes);
            return true;
        }
    }
    lex.bump(rest.len());
    false
}

fn multiline_string(lex: &mut logos::Lexer<TokenKind>) -> bool {
    let rest = lex.remainder().as_bytes();
    let mut i = 0;
    while i < rest.len() {
        if rest.get(i..i + 3) == Some(b"\"\"\"") {
            lex.bump(i + 3);
            return true;
        }
        i += if rest[i] == b'\\' { 2 } else { 1 };
    }
    lex.bump(rest.len());
    false
}

fn block_comment(lex: &mut logos::Lexer<TokenKind>) -> bool {
    let rest = lex.remainder();
    let mut depth = 1;
    let mut i = 0;
    while i + 1 < rest.len() {
        match &rest.as_bytes()[i..i + 2] {
            b"/*" => {
                depth += 1;
                i += 2;
            }
            b"*/" => {
                depth -= 1;
                i += 2;
                if depth == 0 {
                    lex.bump(i);
                    return true;
                }
            }
            _ => i += 1,
        }
    }
    lex.bump(rest.len());
    false
}
impl TokenKind {
    pub(crate) fn from_wire(code: u8) -> Option<Self> {
        WIRE_KINDS.get(usize::from(code)).copied()
    }

    pub fn trivia(self) -> bool {
        matches!(
            self,
            Self::Whitespace | Self::Comment | Self::BlockComment | Self::Bom | Self::Shebang
        )
    }
}

/// The digits and explicit kind of a suffixed integer token.
pub(crate) fn integer_suffix(text: &str) -> Option<(&str, vesper_core::numeric::IntegerKind)> {
    vesper_core::numeric::INTEGER_KINDS
        .into_iter()
        .chain(vesper_core::numeric::WIDE_INTEGER_KINDS)
        .find_map(|kind| Some((text.strip_suffix(kind.name())?, kind)))
}

pub(crate) fn float_suffix(text: &str) -> Option<(&str, vesper_core::numeric::FloatKind)> {
    use vesper_core::numeric::FloatKind;
    [FloatKind::F32, FloatKind::F64]
        .into_iter()
        .find_map(|kind| Some((text.strip_suffix(kind.name())?, kind)))
}

pub(crate) fn without_digit_separators(text: &str) -> std::borrow::Cow<'_, str> {
    if text.contains('_') {
        std::borrow::Cow::Owned(text.replace('_', ""))
    } else {
        std::borrow::Cow::Borrowed(text)
    }
}

/// Decode an integer token with its radix prefix and separators.
pub(crate) fn integer_magnitude(text: &str) -> Result<u128, std::num::ParseIntError> {
    let text = without_digit_separators(text);
    let (radix, digits) = match text.as_bytes() {
        [b'0', b'x' | b'X', ..] => (16, &text[2..]),
        [b'0', b'o' | b'O', ..] => (8, &text[2..]),
        [b'0', b'b' | b'B', ..] => (2, &text[2..]),
        _ => (10, text.as_ref()),
    };
    u128::from_str_radix(digits, radix)
}

#[derive(Debug, Clone)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
}
/// Logical resource ceilings, excluding allocator bookkeeping/RSS. All tokens,
/// including trivia/error tokens, count; the EOF sentinel is one extra slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LexLimits {
    pub max_source_bytes: usize,
    pub max_tokens: usize,
    pub max_diagnostics: usize,
}
pub const HARD_SOURCE_BYTES: usize = 8 * 1024 * 1024;
pub const HARD_TOKENS: usize = 262_144;
pub const HARD_DIAGNOSTICS: usize = 1024;
impl Default for LexLimits {
    fn default() -> Self {
        Self {
            max_source_bytes: 1024 * 1024,
            max_tokens: HARD_TOKENS,
            max_diagnostics: 128,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LexLimitKind {
    SourceBytes,
    Tokens,
    Diagnostics,
    Depth,
    Configuration,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LexLimit {
    pub kind: LexLimitKind,
    pub limit: usize,
    pub observed: usize,
    pub retained_bytes: usize,
}
impl core::fmt::Display for LexLimit {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(
            f,
            "{:?} limit {}; observed {}; retained {} bytes",
            self.kind, self.limit, self.observed, self.retained_bytes
        )
    }
}
impl std::error::Error for LexLimit {}
impl LexLimit {
    pub(crate) fn diagnostic(self, at: usize) -> Diagnostic {
        Diagnostic::new("E0003", self.to_string(), at..at)
    }
}
impl LexLimits {
    pub(crate) fn validate(self) -> Result<(), LexLimit> {
        for (value, hard, min) in [
            (self.max_source_bytes, HARD_SOURCE_BYTES, 0),
            (self.max_tokens, HARD_TOKENS, 1),
            (self.max_diagnostics, HARD_DIAGNOSTICS, 1),
        ] {
            if value > hard || value < min {
                return Err(LexLimit {
                    kind: LexLimitKind::Configuration,
                    limit: hard,
                    observed: value,
                    retained_bytes: 0,
                });
            }
        }
        Ok(())
    }
}
#[derive(Debug)]
pub struct Lexed {
    pub tokens: Vec<Token>,
    pub diagnostics: Vec<Diagnostic>,
    /// Some means the lexical stream is lossless but must not be accepted as AST.
    pub limit: Option<LexLimit>,
}
/// Source/configuration preflight fails before lexing/allocating. Token or
/// diagnostic exhaustion returns a capped stream with one opaque Error tail;
/// concatenating all non-EOF token spans still yields the complete input.
pub fn lex_with_limits(source: &str, limits: LexLimits) -> Result<Lexed, LexLimit> {
    lex_profile(source, limits, false)
}

/// Lex the unexpanded sugar surface, retaining backticks in infix declarations.
pub fn sugar_lex_with_limits(source: &str, limits: LexLimits) -> Result<Lexed, LexLimit> {
    lex_profile(source, limits, true)
}

pub const UTF8_BOM: &str = "\u{feff}";
pub const SHEBANG_PREFIX: &str = "#!";
pub const INNER_DOC_PREFIX: &str = "//!";

/// Byte lengths of the initial BOM and shebang. The shebang excludes its line ending.
pub fn script_prefix(source: &str) -> (usize, usize) {
    let bom = if source.starts_with(UTF8_BOM) {
        UTF8_BOM.len()
    } else {
        0
    };
    let rest = &source[bom..];
    let shebang = if rest.starts_with(SHEBANG_PREFIX) {
        rest.find(['\r', '\n']).unwrap_or(rest.len())
    } else {
        0
    };
    (bom, shebang)
}

/// End of the contiguous file header, including the original line endings.
pub fn script_header_end(source: &str) -> usize {
    let (bom, shebang) = script_prefix(source);
    let mut end = bom + shebang;
    if shebang != 0 {
        end += script_line_ending(&source[end..]);
    }
    for line in source[end..].split_inclusive('\n') {
        if !line.starts_with(INNER_DOC_PREFIX) {
            break;
        }
        end += line.len();
    }
    end
}

pub fn script_line_ending(source: &str) -> usize {
    if source.starts_with("\r\n") {
        "\r\n".len()
    } else if source.starts_with('\n') {
        '\n'.len_utf8()
    } else {
        0
    }
}

fn lex_profile(source: &str, limits: LexLimits, sugar: bool) -> Result<Lexed, LexLimit> {
    limits.validate()?;
    if source.len() > limits.max_source_bytes {
        return Err(LexLimit {
            kind: LexLimitKind::SourceBytes,
            limit: limits.max_source_bytes,
            observed: source.len(),
            retained_bytes: 0,
        });
    }
    let mut tokens: Vec<Token> = Vec::with_capacity(source.len().min(limits.max_tokens) + 1);
    let mut diagnostics = Vec::with_capacity(limits.max_diagnostics);
    let mut limit = None;
    let (bom, shebang) = script_prefix(source);
    let start = bom + shebang;
    let leading = [(TokenKind::Bom, 0..bom), (TokenKind::Shebang, bom..start)];
    let stream = leading
        .into_iter()
        .filter(|(_, span)| !span.is_empty())
        .map(|(kind, span)| (Ok(kind), span))
        .chain(
            TokenKind::lexer(&source[start..])
                .spanned()
                .map(|(kind, span)| (kind, span.start + start..span.end + start)),
        );
    for (kind, span) in stream {
        let kind = match kind {
            Ok(kind @ (TokenKind::Character | TokenKind::Byte))
                if crate::parser::character_scalar(&source[span.clone()], kind).is_none() =>
            {
                TokenKind::Error
            }
            Ok(TokenKind::ByteString)
                if crate::parser::byte_string_value(&source[span.clone()]).is_none() =>
            {
                TokenKind::Error
            }
            Ok(kind) => kind,
            Err(()) if sugar && &source[span.clone()] == "`" => TokenKind::Backtick,
            Err(()) => TokenKind::Error,
        };
        if tokens.len() >= limits.max_tokens {
            let last = tokens.pop().expect("positive token limit");
            let exhausted = LexLimit {
                kind: LexLimitKind::Tokens,
                limit: limits.max_tokens,
                observed: limits.max_tokens + 1,
                retained_bytes: source.len(),
            };
            tokens.push(Token {
                kind: TokenKind::Error,
                span: last.span.start..source.len(),
            });
            push_limit(
                &mut diagnostics,
                exhausted.diagnostic(span.start),
                limits.max_diagnostics,
            );
            limit = Some(exhausted);
            break;
        }
        if kind == TokenKind::Error {
            if diagnostics.len() >= limits.max_diagnostics {
                let exhausted = LexLimit {
                    kind: LexLimitKind::Diagnostics,
                    limit: limits.max_diagnostics,
                    observed: limits.max_diagnostics + 1,
                    retained_bytes: source.len(),
                };
                push_limit(
                    &mut diagnostics,
                    exhausted.diagnostic(span.start),
                    limits.max_diagnostics,
                );
                tokens.push(Token {
                    kind: TokenKind::Error,
                    span: span.start..source.len(),
                });
                limit = Some(exhausted);
                break;
            }
            diagnostics.push(Diagnostic::new(
                "E0001",
                "invalid token or unterminated comment",
                span.clone(),
            ));
        }
        tokens.push(Token { kind, span });
    }
    tokens.push(Token {
        kind: TokenKind::Eof,
        span: source.len()..source.len(),
    });
    Ok(Lexed {
        tokens,
        diagnostics,
        limit,
    })
}
pub(crate) fn push_limit(diagnostics: &mut Vec<Diagnostic>, diagnostic: Diagnostic, max: usize) {
    if diagnostics.len() >= max {
        diagnostics.pop();
    }
    diagnostics.push(diagnostic);
}
pub(crate) fn prefix_boundary(source: &str, max: usize) -> usize {
    let mut retained = source.len().min(max);
    while !source.is_char_boundary(retained) {
        retained -= 1;
    }
    retained
}
/// Compatibility API with conservative defaults. Oversized source returns only
/// a bounded UTF-8 prefix token and E0003; it never silently accepts truncation.
/// Use lex_with_limits to receive an explicit allocation-free preflight error.
pub fn lex(source: &str) -> (Vec<Token>, Vec<Diagnostic>) {
    let limits = LexLimits::default();
    match lex_with_limits(source, limits) {
        Ok(lexed) => (lexed.tokens, lexed.diagnostics),
        Err(mut limit) => {
            let retained = prefix_boundary(source, limits.max_source_bytes);
            limit.retained_bytes = retained;
            let mut tokens = Vec::new();
            if retained != 0 {
                tokens.push(Token {
                    kind: TokenKind::Error,
                    span: 0..retained,
                });
            }
            tokens.push(Token {
                kind: TokenKind::Eof,
                span: retained..retained,
            });
            (tokens, vec![limit.diagnostic(retained)])
        }
    }
}
