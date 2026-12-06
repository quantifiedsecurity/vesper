//! Versioned token and input/output transport for sandboxed steps.
//!
//! These DTOs mirror `wit/sandbox.wit` and are what the compiler side
//! (Forge macro expansion, `build.vsp` orchestration) will exchange with this
//! crate. They are deliberately independent of Wasmtime types so the
//! expander can be developed against them without linking a runtime.
//!
//! This is an experimental transport contract, not the compiler's canonical
//! `.vhir` or CST representation. Hygiene is carried (scope marks and
//! pre-resolved definitions travel unchanged), but deciding binding or
//! enforcing `[T-MacroConfinement]` is the Forge expander's job.

use serde::{Deserialize, Serialize};

/// Payload protocol version understood by this host.
pub const PROTOCOL_VERSION: u32 = 1;
/// WIT package the component must be built against.
pub const WIT_PACKAGE: &str = "vesper:sandbox@0.1.0";
/// Fully qualified exported interface name.
pub const STEP_INTERFACE: &str = "vesper:sandbox/step@0.1.0";
/// The WIT source of the protocol, for guest authors and integration tests.
pub const WIT_SOURCE: &str = include_str!("../wit/sandbox.wit");

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Span {
    pub file: u32,
    pub start: u32,
    pub end: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DefId {
    pub package: u32,
    pub item: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Delimiter {
    Paren,
    Bracket,
    Brace,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TokenKind {
    Ident,
    Punct,
    IntLiteral,
    StringLiteral,
    Open(Delimiter),
    Close(Delimiter),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Token {
    pub kind: TokenKind,
    pub text: String,
    pub span: Span,
    /// Opaque Forge scope marks.
    pub scopes: Vec<u32>,
    pub pre_resolved: Option<DefId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum StepKind {
    BuildScript,
    ProcMacro,
    DeriveMacro,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Invocation {
    pub protocol_version: u32,
    pub step: StepKind,
    pub entry: String,
    pub args: Vec<String>,
    pub tokens: Vec<Token>,
}

impl Invocation {
    /// An invocation at the current [`PROTOCOL_VERSION`].
    pub fn new(step: StepKind, entry: impl Into<String>) -> Self {
        Self {
            protocol_version: PROTOCOL_VERSION,
            step,
            entry: entry.into(),
            args: Vec::new(),
            tokens: Vec::new(),
        }
    }

    pub fn with_args<I, S>(mut self, args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.args = args.into_iter().map(Into::into).collect();
        self
    }

    pub fn with_tokens(mut self, tokens: Vec<Token>) -> Self {
        self.tokens = tokens;
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Severity {
    Error,
    Warning,
    Note,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Diagnostic {
    pub severity: Severity,
    pub message: String,
    pub span: Option<Span>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Outcome {
    pub tokens: Vec<Token>,
    pub diagnostics: Vec<Diagnostic>,
}

/// Bounds on what may cross the boundary in either direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransportLimits {
    pub max_tokens: usize,
    pub max_text_bytes: usize,
    pub max_scopes_per_token: usize,
    /// Sum of scope marks over all tokens.
    pub max_total_scopes: usize,
    pub max_diagnostics: usize,
}

impl Default for TransportLimits {
    fn default() -> Self {
        Self {
            max_tokens: 1 << 20,
            max_text_bytes: 64 << 20,
            max_scopes_per_token: 256,
            max_total_scopes: 1 << 22,
            max_diagnostics: 4096,
        }
    }
}

/// Direction of a transport-limit violation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Direction {
    Input,
    Output,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TransportViolation {
    TooManyTokens {
        count: usize,
        limit: usize,
    },
    TooMuchText {
        bytes: usize,
        limit: usize,
    },
    TooManyScopes {
        token: usize,
        count: usize,
        limit: usize,
    },
    TooManyDiagnostics {
        count: usize,
        limit: usize,
    },
    TooManyScopesTotal {
        count: usize,
        limit: usize,
    },
    UnbalancedDelimiters {
        token: usize,
    },
    /// A packed slice points outside its table.
    SliceOutOfBounds {
        table: PackedTable,
        index: usize,
    },
    /// A packed text slice is not UTF-8.
    InvalidUtf8 {
        table: PackedTable,
        index: usize,
    },
    /// An error result carried tokens.
    TokensInFailure {
        count: usize,
    },
}

/// Which packed table a slice violation refers to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PackedTable {
    TokenText,
    TokenScopes,
    DiagnosticText,
}

#[cfg(vesper_port)]
const TOK_OTHER: u64 = 0;
#[cfg(vesper_port)]
const TOK_OPEN_PAREN: u64 = 1;
#[cfg(vesper_port)]
const TOK_OPEN_BRACKET: u64 = 2;
#[cfg(vesper_port)]
const TOK_OPEN_BRACE: u64 = 3;
#[cfg(vesper_port)]
const TOK_CLOSE_PAREN: u64 = 4;
#[cfg(vesper_port)]
const TOK_CLOSE_BRACKET: u64 = 5;
#[cfg(vesper_port)]
const TOK_CLOSE_BRACE: u64 = 6;

#[cfg(vesper_port)]
const TV_OK: u8 = 0;
#[cfg(vesper_port)]
const TV_TOO_MANY_TOKENS: u8 = 1;
#[cfg(vesper_port)]
const TV_TOO_MANY_SCOPES: u8 = 2;
#[cfg(vesper_port)]
const TV_UNBALANCED_DELIMITERS: u8 = 3;
#[cfg(vesper_port)]
const TV_TOO_MANY_SCOPES_TOTAL: u8 = 4;
#[cfg(vesper_port)]
const TV_TOO_MUCH_TEXT: u8 = 5;

#[cfg(vesper_port)]
fn token_kind_code(kind: TokenKind) -> u64 {
    match kind {
        TokenKind::Open(Delimiter::Paren) => TOK_OPEN_PAREN,
        TokenKind::Open(Delimiter::Bracket) => TOK_OPEN_BRACKET,
        TokenKind::Open(Delimiter::Brace) => TOK_OPEN_BRACE,
        TokenKind::Close(Delimiter::Paren) => TOK_CLOSE_PAREN,
        TokenKind::Close(Delimiter::Bracket) => TOK_CLOSE_BRACKET,
        TokenKind::Close(Delimiter::Brace) => TOK_CLOSE_BRACE,
        TokenKind::Ident | TokenKind::Punct | TokenKind::IntLiteral | TokenKind::StringLiteral => {
            TOK_OTHER
        }
    }
}

impl TransportLimits {
    /// Checks a token stream: sizes and balanced, correctly nested delimiters.
    #[cfg(vesper_port)]
    pub fn check_tokens(&self, tokens: &[Token]) -> Result<(), TransportViolation> {
        let mut words = Vec::with_capacity(tokens.len() * 3);
        for t in tokens {
            words.push(token_kind_code(t.kind));
            words.push(t.text.len() as u64);
            words.push(t.scopes.len() as u64);
        }
        let (code, a, b) = crate::binding::transport_check_tokens(
            &words,
            self.max_tokens as u64,
            self.max_scopes_per_token as u64,
            self.max_total_scopes as u64,
            self.max_text_bytes as u64,
        );
        match code {
            TV_OK => Ok(()),
            TV_TOO_MANY_TOKENS => Err(TransportViolation::TooManyTokens {
                count: a as usize,
                limit: self.max_tokens,
            }),
            TV_TOO_MANY_SCOPES => Err(TransportViolation::TooManyScopes {
                token: a as usize,
                count: b as usize,
                limit: self.max_scopes_per_token,
            }),
            TV_UNBALANCED_DELIMITERS => {
                Err(TransportViolation::UnbalancedDelimiters { token: a as usize })
            }
            TV_TOO_MANY_SCOPES_TOTAL => Err(TransportViolation::TooManyScopesTotal {
                count: a as usize,
                limit: self.max_total_scopes,
            }),
            TV_TOO_MUCH_TEXT => Err(TransportViolation::TooMuchText {
                bytes: a as usize,
                limit: self.max_text_bytes,
            }),
            other => panic!("unexpected transport violation code {other}"),
        }
    }

    #[cfg(any(not(vesper_port), test))]
    pub fn check_tokens_ref(&self, tokens: &[Token]) -> Result<(), TransportViolation> {
        if tokens.len() > self.max_tokens {
            return Err(TransportViolation::TooManyTokens {
                count: tokens.len(),
                limit: self.max_tokens,
            });
        }
        let mut text = 0usize;
        let mut scopes = 0usize;
        let mut stack = Vec::new();
        for (i, t) in tokens.iter().enumerate() {
            text = text.saturating_add(t.text.len());
            scopes = scopes.saturating_add(t.scopes.len());
            if t.scopes.len() > self.max_scopes_per_token {
                return Err(TransportViolation::TooManyScopes {
                    token: i,
                    count: t.scopes.len(),
                    limit: self.max_scopes_per_token,
                });
            }
            match t.kind {
                TokenKind::Open(d) => stack.push(d),
                TokenKind::Close(d) if stack.pop() != Some(d) => {
                    return Err(TransportViolation::UnbalancedDelimiters { token: i });
                }
                _ => {}
            }
        }
        if scopes > self.max_total_scopes {
            return Err(TransportViolation::TooManyScopesTotal {
                count: scopes,
                limit: self.max_total_scopes,
            });
        }
        if !stack.is_empty() {
            return Err(TransportViolation::UnbalancedDelimiters {
                token: tokens.len(),
            });
        }
        if text > self.max_text_bytes {
            return Err(TransportViolation::TooMuchText {
                bytes: text,
                limit: self.max_text_bytes,
            });
        }
        Ok(())
    }

    /// Checks a token stream: sizes and balanced, correctly nested delimiters.
    #[cfg(not(vesper_port))]
    pub fn check_tokens(&self, tokens: &[Token]) -> Result<(), TransportViolation> {
        self.check_tokens_ref(tokens)
    }

    pub fn check_invocation(&self, inv: &Invocation) -> Result<(), TransportViolation> {
        self.check_tokens(&inv.tokens)?;
        #[cfg(vesper_port)]
        {
            let arg_lens: Vec<u64> = inv.args.iter().map(|a| a.len() as u64).collect();
            let (ok, bytes) = crate::binding::transport_check_invocation_args(
                inv.entry.len() as u64,
                &arg_lens,
                self.max_text_bytes as u64,
            );
            if !ok {
                return Err(TransportViolation::TooMuchText {
                    bytes: bytes as usize,
                    limit: self.max_text_bytes,
                });
            }
            Ok(())
        }
        #[cfg(not(vesper_port))]
        {
            self.check_invocation_args_ref(inv)
        }
    }

    #[cfg(any(not(vesper_port), test))]
    fn check_invocation_args_ref(&self, inv: &Invocation) -> Result<(), TransportViolation> {
        let args: usize = inv.args.iter().map(String::len).sum::<usize>() + inv.entry.len();
        if args > self.max_text_bytes {
            return Err(TransportViolation::TooMuchText {
                bytes: args,
                limit: self.max_text_bytes,
            });
        }
        Ok(())
    }

    pub fn check_diagnostics(&self, diags: &[Diagnostic]) -> Result<(), TransportViolation> {
        #[cfg(vesper_port)]
        {
            let lens: Vec<u64> = diags.iter().map(|d| d.message.len() as u64).collect();
            let (code, val) = crate::binding::transport_check_diagnostics(
                &lens,
                self.max_diagnostics as u64,
                self.max_text_bytes as u64,
            );
            match code {
                TV_OK => Ok(()),
                TV_TOO_MANY_SCOPES => Err(TransportViolation::TooManyDiagnostics {
                    count: val as usize,
                    limit: self.max_diagnostics,
                }),
                TV_TOO_MUCH_TEXT => Err(TransportViolation::TooMuchText {
                    bytes: val as usize,
                    limit: self.max_text_bytes,
                }),
                other => panic!("unexpected diagnostic violation code {other}"),
            }
        }
        #[cfg(not(vesper_port))]
        {
            self.check_diagnostics_ref(diags)
        }
    }

    #[cfg(any(not(vesper_port), test))]
    fn check_diagnostics_ref(&self, diags: &[Diagnostic]) -> Result<(), TransportViolation> {
        if diags.len() > self.max_diagnostics {
            return Err(TransportViolation::TooManyDiagnostics {
                count: diags.len(),
                limit: self.max_diagnostics,
            });
        }
        let bytes: usize = diags.iter().map(|d| d.message.len()).sum();
        if bytes > self.max_text_bytes {
            return Err(TransportViolation::TooMuchText {
                bytes,
                limit: self.max_text_bytes,
            });
        }
        Ok(())
    }

    pub fn check_outcome(&self, out: &Outcome) -> Result<(), TransportViolation> {
        self.check_tokens(&out.tokens)?;
        self.check_diagnostics(&out.diagnostics)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tok(kind: TokenKind) -> Token {
        Token {
            kind,
            text: String::new(),
            span: Span {
                file: 0,
                start: 0,
                end: 0,
            },
            scopes: vec![],
            pre_resolved: None,
        }
    }

    #[test]
    fn balanced_delimiters_accepted() {
        let l = TransportLimits::default();
        let ts = [
            tok(TokenKind::Open(Delimiter::Brace)),
            tok(TokenKind::Open(Delimiter::Paren)),
            tok(TokenKind::Ident),
            tok(TokenKind::Close(Delimiter::Paren)),
            tok(TokenKind::Close(Delimiter::Brace)),
        ];
        assert_eq!(l.check_tokens(&ts), Ok(()));
    }

    #[test]
    fn crossed_and_unclosed_delimiters_rejected() {
        let l = TransportLimits::default();
        let crossed = [
            tok(TokenKind::Open(Delimiter::Brace)),
            tok(TokenKind::Open(Delimiter::Paren)),
            tok(TokenKind::Close(Delimiter::Brace)),
        ];
        assert_eq!(
            l.check_tokens(&crossed),
            Err(TransportViolation::UnbalancedDelimiters { token: 2 })
        );
        let unclosed = [tok(TokenKind::Open(Delimiter::Bracket))];
        assert_eq!(
            l.check_tokens(&unclosed),
            Err(TransportViolation::UnbalancedDelimiters { token: 1 })
        );
        let stray = [tok(TokenKind::Close(Delimiter::Bracket))];
        assert_eq!(
            l.check_tokens(&stray),
            Err(TransportViolation::UnbalancedDelimiters { token: 0 })
        );
    }

    #[test]
    fn size_limits_enforced() {
        let l = TransportLimits {
            max_tokens: 2,
            max_text_bytes: 4,
            max_scopes_per_token: 1,
            max_total_scopes: 1,
            max_diagnostics: 1,
        };
        let three = vec![tok(TokenKind::Ident); 3];
        assert!(matches!(
            l.check_tokens(&three),
            Err(TransportViolation::TooManyTokens { count: 3, limit: 2 })
        ));
        let mut long = tok(TokenKind::Ident);
        long.text = "hello".into();
        assert!(matches!(
            l.check_tokens(&[long]),
            Err(TransportViolation::TooMuchText { bytes: 5, .. })
        ));
        let mut marked = tok(TokenKind::Ident);
        marked.scopes = vec![1, 2];
        assert!(matches!(
            l.check_tokens(&[marked]),
            Err(TransportViolation::TooManyScopes { token: 0, .. })
        ));
        let d = Diagnostic {
            severity: Severity::Note,
            message: String::new(),
            span: None,
        };
        assert!(l.check_diagnostics(&[d.clone(), d]).is_err());
    }

    #[test]
    fn dto_round_trips_through_json() {
        let mut t = tok(TokenKind::Open(Delimiter::Paren));
        t.scopes = vec![7, 9];
        t.pre_resolved = Some(DefId {
            package: 3,
            item: 4,
        });
        let inv = Invocation::new(StepKind::DeriveMacro, "derive_wire_hash")
            .with_args(["x"])
            .with_tokens(vec![t, tok(TokenKind::Close(Delimiter::Paren))]);
        let json = serde_json::to_string(&inv).unwrap();
        let back: Invocation = serde_json::from_str(&json).unwrap();
        assert_eq!(back, inv);
        assert_eq!(back.protocol_version, PROTOCOL_VERSION);
    }

    #[test]
    fn wit_source_declares_versioned_package() {
        assert!(WIT_SOURCE.contains(&format!("package {WIT_PACKAGE};")));
        assert!(STEP_INTERFACE.starts_with("vesper:sandbox/step@"));
    }

    #[cfg(vesper_port)]
    #[test]
    fn check_tokens_matches_rust_reference() {
        const DIFF_CASES: usize = 2_000;
        let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
        let mut next = || -> u64 {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            seed
        };
        let kinds = [
            TokenKind::Ident,
            TokenKind::Punct,
            TokenKind::IntLiteral,
            TokenKind::StringLiteral,
            TokenKind::Open(Delimiter::Paren),
            TokenKind::Open(Delimiter::Bracket),
            TokenKind::Open(Delimiter::Brace),
            TokenKind::Close(Delimiter::Paren),
            TokenKind::Close(Delimiter::Bracket),
            TokenKind::Close(Delimiter::Brace),
        ];
        for i in 0..DIFF_CASES {
            let len = (next() % 24) as usize;
            let mut tokens = Vec::with_capacity(len);
            for _ in 0..len {
                let kind = kinds[(next() % kinds.len() as u64) as usize];
                let tlen = (next() % 12) as usize;
                let slen = (next() % 5) as usize;
                tokens.push(Token {
                    kind,
                    text: "x".repeat(tlen),
                    span: Span {
                        file: 0,
                        start: 0,
                        end: tlen as u32,
                    },
                    scopes: vec![1; slen],
                    pre_resolved: None,
                });
            }
            let limits = TransportLimits {
                max_tokens: 16 + (i % 12),
                max_scopes_per_token: 3 + (i % 3),
                max_total_scopes: 16 + (i % 32),
                max_text_bytes: 64 + (i % 128),
                max_diagnostics: 8,
            };
            assert_eq!(
                limits.check_tokens(&tokens),
                limits.check_tokens_ref(&tokens),
                "case {i}"
            );
            let inv = Invocation {
                protocol_version: PROTOCOL_VERSION,
                step: StepKind::ProcMacro,
                entry: "x".repeat((i % 16) + 1),
                args: vec!["y".repeat(i % 20); i % 5],
                tokens: Vec::new(),
            };
            assert_eq!(
                limits.check_invocation(&inv),
                limits.check_invocation_args_ref(&inv),
                "inv {i}"
            );
            let diags = vec![
                Diagnostic {
                    severity: Severity::Warning,
                    message: "d".repeat(i % 20),
                    span: None,
                };
                i % 12
            ];
            assert_eq!(
                limits.check_diagnostics(&diags),
                limits.check_diagnostics_ref(&diags),
                "diags {i}"
            );
        }
    }

    #[cfg(vesper_port)]
    #[test]
    #[ignore]
    fn abba_transport_check_tokens() {
        use std::hint::black_box;
        use std::time::Instant;
        const ROUNDS: usize = 40;
        const ITERS: usize = 500;
        let mut tokens = Vec::new();
        for _ in 0..20 {
            tokens.push(tok(TokenKind::Open(Delimiter::Paren)));
            tokens.push(tok(TokenKind::Open(Delimiter::Bracket)));
            tokens.push(tok(TokenKind::Ident));
            tokens.push(tok(TokenKind::Close(Delimiter::Bracket)));
            tokens.push(tok(TokenKind::Close(Delimiter::Paren)));
        }
        let limits = TransportLimits::default();
        let mut ratios = Vec::with_capacity(ROUNDS * 2);
        for _ in 0..ROUNDS {
            let t0 = Instant::now();
            for _ in 0..ITERS {
                limits.check_tokens(black_box(&tokens)).unwrap();
            }
            let a1 = t0.elapsed().as_nanos().max(1) as f64;
            let t1 = Instant::now();
            for _ in 0..ITERS {
                limits.check_tokens_ref(black_box(&tokens)).unwrap();
            }
            let b1 = t1.elapsed().as_nanos().max(1) as f64;
            ratios.push(a1 / b1);

            let t2 = Instant::now();
            for _ in 0..ITERS {
                limits.check_tokens_ref(black_box(&tokens)).unwrap();
            }
            let b2 = t2.elapsed().as_nanos().max(1) as f64;
            let t3 = Instant::now();
            for _ in 0..ITERS {
                limits.check_tokens(black_box(&tokens)).unwrap();
            }
            let a2 = t3.elapsed().as_nanos().max(1) as f64;
            ratios.push(a2 / b2);
        }
        ratios.sort_by(f64::total_cmp);
        let n = ratios.len();
        eprintln!(
            "transport_check_tokens port/rust median {:.3}x [{:.3}, {:.3}]",
            ratios[n / 2],
            ratios[(n * 25) / 1000],
            ratios[(n * 975) / 1000]
        );
    }
}
