//! Bounded binary encoding of one raw, untrusted macro execution.
//!
//! A record holds exactly what the guest returned on the wire (tokens with
//! their untrusted spans, scope marks and `pre-resolved` claims, plus notes
//! and warnings), the guest's captured stdout/stderr and its metering, all
//! bound to the execution key it was produced under. It never holds host
//! scopes, expansion ids, splice handles, resolutions or audits: those are
//! recreated by every session that uses the record.
//!
//! ```text
//! magic "VFRX" | schema u32 | key [32] | fuel u64 | peak-memory u64
//! | tokens u32 | diagnostics u32 | scopes u32 | text u32 | stdout u32 | stderr u32
//! | token*      kind u8, delim u8, span 3*u32, text-len u32, scopes-len u32,
//!               has-claim u8, claim 2*u32                         (31 bytes)
//! | diagnostic* severity u8, has-span u8, span 3*u32, text-len u32 (18 bytes)
//! | scope*      u32
//! | text        token texts then diagnostic messages, in order
//! | stdout | stderr
//! ```
//!
//! All integers are little-endian. Decoding checks the header counts against
//! the request's limits and the exact total length *before* allocating any
//! per-token value, so a hostile or corrupt record cannot amplify
//! allocation; text is inline (never aliased), so total text is at most the
//! record size. A decoded record must re-encode to the same bytes, which
//! makes the encoding canonical.

use vesper_loom_sandbox::transport::{
    Delimiter, Diagnostic, Outcome, Severity, Span, Token, TokenKind, TransportLimits,
};

use crate::wire::{
    ABSENT, BRACE_TAG, BRACKET_TAG, CLAIM_BYTES, CLOSE_TAG, ERROR_SEVERITY_TAG, IDENT_TAG,
    INT_LITERAL_TAG, KEY_BYTES, MAGIC_BYTES, NO_DELIMITER, NOTE_SEVERITY_TAG, OPEN_TAG, PAREN_TAG,
    PRESENT, PUNCT_TAG, SPAN_BYTES, STRING_LITERAL_TAG, TAG_BYTES, U32_BYTES, U64_BYTES,
    WARNING_SEVERITY_TAG,
};

/// Version of the raw record encoding (bound into every execution key).
pub const RECORD_SCHEMA_VERSION: u32 = 1;

/// Header counts: tokens, diagnostics, scopes, text, stdout, stderr.
const HEADER_COUNTS: usize = 6;
/// Magic, schema, key, fuel, peak memory and the header counts.
pub(crate) const HEADER: usize =
    MAGIC_BYTES + U32_BYTES + KEY_BYTES + U64_BYTES + U64_BYTES + HEADER_COUNTS * U32_BYTES;
/// Kind, delimiter, span, text length, scope count, claim flag and claim.
pub(crate) const TOKEN: usize =
    TAG_BYTES + TAG_BYTES + SPAN_BYTES + U32_BYTES + U32_BYTES + TAG_BYTES + CLAIM_BYTES;
/// Severity, span flag, span and message length.
pub(crate) const DIAGNOSTIC: usize = TAG_BYTES + TAG_BYTES + SPAN_BYTES + U32_BYTES;
/// One scope mark.
pub(crate) const SCOPE: usize = U32_BYTES;
/// Token text and diagnostic text are bounded separately by the transport,
/// so their sum is at most this many times the text limit.
pub(crate) const TEXT_SECTIONS: usize = 2;
/// stdout and stderr are each bounded by the stdio limit.
pub(crate) const STDIO_STREAMS: usize = 2;

const VFRX_HEADER_OUT_LEN: usize = 8;
const VFRX_DETAIL_OUT_LEN: usize = 2;
const VFRX_OK: u8 = 0;
const VFRX_ERR_TOO_LARGE: u8 = 1;
const VFRX_ERR_TRUNCATED: u8 = 2;
const VFRX_ERR_BAD_MAGIC: u8 = 3;
const VFRX_ERR_SCHEMA: u8 = 4;
const VFRX_ERR_OVER_TOKENS: u8 = 5;
const VFRX_ERR_OVER_DIAGS: u8 = 6;
const VFRX_ERR_OVER_SCOPES: u8 = 7;
const VFRX_ERR_OVER_TEXT: u8 = 8;
const VFRX_ERR_OVER_STDOUT: u8 = 9;
const VFRX_ERR_OVER_STDERR: u8 = 10;

const VFRX_ENT_BAD_TOKEN_KIND: u8 = 1;
const VFRX_ENT_OVER_SCOPES_PER_TOKEN: u8 = 2;
const VFRX_ENT_BAD_CLAIM_TAG: u8 = 3;
const VFRX_ENT_BAD_SEVERITY_TAG: u8 = 4;
const VFRX_ENT_ERROR_DIAGNOSTIC: u8 = 5;
const VFRX_ENT_BAD_DIAG_SPAN_TAG: u8 = 6;
const VFRX_ENT_TOTAL_SCOPES: u8 = 7;
const VFRX_ENT_TOTAL_TEXT: u8 = 8;
const VFRX_ENT_OVER_TOKEN_TEXT: u8 = 9;
const VFRX_ENT_OVER_DIAG_TEXT: u8 = 10;

/// One raw execution as stored in the CAS.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawRecord {
    /// The execution key this record was produced under.
    pub key: [u8; KEY_BYTES],
    pub fuel_consumed: u64,
    pub peak_memory_bytes: u64,
    /// Untrusted wire output (no error diagnostics: failed guests are not
    /// recorded).
    pub outcome: Outcome,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

/// Bounds every record must satisfy, derived from the request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecordLimits {
    pub transport: TransportLimits,
    pub max_stdio_bytes: usize,
    pub max_record_bytes: usize,
}

/// Why bytes are not a valid record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RecordError {
    TooLarge {
        bytes: usize,
        limit: usize,
    },
    Truncated,
    BadMagic,
    Schema {
        found: u32,
    },
    /// A header count exceeds the request's limits.
    OverLimit {
        field: &'static str,
        count: usize,
        limit: usize,
    },
    /// Declared lengths do not add up to the record size.
    Length {
        expected: Option<usize>,
        actual: usize,
    },
    /// Per-entry lengths disagree with the header totals.
    Totals {
        field: &'static str,
    },
    BadTag {
        field: &'static str,
        index: usize,
    },
    InvalidUtf8 {
        index: usize,
    },
    /// The decoded outcome violates the transport limits or nests badly.
    Transport(String),
    /// An error diagnostic in a stored success.
    ErrorDiagnostic,
    /// The bytes decode but are not the canonical encoding.
    NonCanonical,
}

impl std::fmt::Display for RecordError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

fn kind_tag(k: TokenKind) -> (u8, u8) {
    let d = |d: Delimiter| match d {
        Delimiter::Paren => PAREN_TAG,
        Delimiter::Bracket => BRACKET_TAG,
        Delimiter::Brace => BRACE_TAG,
    };
    match k {
        TokenKind::Ident => (IDENT_TAG, NO_DELIMITER),
        TokenKind::Punct => (PUNCT_TAG, NO_DELIMITER),
        TokenKind::IntLiteral => (INT_LITERAL_TAG, NO_DELIMITER),
        TokenKind::StringLiteral => (STRING_LITERAL_TAG, NO_DELIMITER),
        TokenKind::Open(x) => (OPEN_TAG, d(x)),
        TokenKind::Close(x) => (CLOSE_TAG, d(x)),
    }
}

fn tag_kind(kind: u8, delim: u8) -> Option<TokenKind> {
    match crate::ported::binding::forge_tag_kind_id(kind, delim) {
        0 => Some(TokenKind::Ident),
        1 => Some(TokenKind::Punct),
        2 => Some(TokenKind::IntLiteral),
        3 => Some(TokenKind::StringLiteral),
        4 => Some(TokenKind::Open(Delimiter::Paren)),
        5 => Some(TokenKind::Open(Delimiter::Bracket)),
        6 => Some(TokenKind::Open(Delimiter::Brace)),
        7 => Some(TokenKind::Close(Delimiter::Paren)),
        8 => Some(TokenKind::Close(Delimiter::Bracket)),
        9 => Some(TokenKind::Close(Delimiter::Brace)),
        _ => None,
    }
}

fn severity_tag(s: Severity) -> u8 {
    match s {
        Severity::Error => ERROR_SEVERITY_TAG,
        Severity::Warning => WARNING_SEVERITY_TAG,
        Severity::Note => NOTE_SEVERITY_TAG,
    }
}

fn tag_severity(t: u8) -> Option<Severity> {
    match crate::ported::binding::forge_tag_severity_id(t) {
        0 => Some(Severity::Error),
        1 => Some(Severity::Warning),
        2 => Some(Severity::Note),
        _ => None,
    }
}

struct Cursor<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Cursor<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], RecordError> {
        let end = self.at.checked_add(n).ok_or(RecordError::Truncated)?;
        let s = self.bytes.get(self.at..end).ok_or(RecordError::Truncated)?;
        self.at = end;
        Ok(s)
    }
    fn u8(&mut self) -> Result<u8, RecordError> {
        Ok(self.take(TAG_BYTES)?[0])
    }
    fn u32(&mut self) -> Result<u32, RecordError> {
        Ok(u32::from_le_bytes(
            self.take(U32_BYTES)?.try_into().unwrap(),
        ))
    }
    fn span(&mut self) -> Result<Span, RecordError> {
        Ok(Span {
            file: self.u32()?,
            start: self.u32()?,
            end: self.u32()?,
        })
    }
}

fn len32(n: usize) -> u32 {
    u32::try_from(n).expect("record fields are bounded below u32::MAX by limits")
}

fn put_span(out: &mut Vec<u8>, s: Span) {
    out.extend_from_slice(&s.file.to_le_bytes());
    out.extend_from_slice(&s.start.to_le_bytes());
    out.extend_from_slice(&s.end.to_le_bytes());
}

impl RawRecord {
    /// The exact encoded size, computed without encoding.
    pub fn encoded_len(&self) -> usize {
        let o = &self.outcome;
        let text: usize = o.tokens.iter().map(|t| t.text.len()).sum::<usize>()
            + o.diagnostics.iter().map(|d| d.message.len()).sum::<usize>();
        let scopes: usize = o.tokens.iter().map(|t| t.scopes.len()).sum();
        crate::ported::binding::forge_record_encoded_len(
            HEADER as u64,
            TOKEN as u64,
            DIAGNOSTIC as u64,
            SCOPE as u64,
            o.tokens.len() as u64,
            o.diagnostics.len() as u64,
            scopes as u64,
            text as u64,
            self.stdout.len() as u64,
            self.stderr.len() as u64,
        ) as usize
    }

    /// Canonical encoding. Callers check [`Self::encoded_len`] against
    /// their bound first; every count is already bounded by the sandbox's
    /// transport and stdio limits.
    pub fn encode(&self) -> Vec<u8> {
        let o = &self.outcome;
        let text: usize = o.tokens.iter().map(|t| t.text.len()).sum::<usize>()
            + o.diagnostics.iter().map(|d| d.message.len()).sum::<usize>();
        let scopes: usize = o.tokens.iter().map(|t| t.scopes.len()).sum();
        let mut out = Vec::with_capacity(self.encoded_len());
        out.resize(HEADER, 0);
        let wrote = crate::ported::binding::forge_vfrx_write_header(
            &self.key,
            self.fuel_consumed,
            self.peak_memory_bytes,
            u64::from(len32(o.tokens.len())),
            u64::from(len32(o.diagnostics.len())),
            u64::from(len32(scopes)),
            u64::from(len32(text)),
            u64::from(len32(self.stdout.len())),
            u64::from(len32(self.stderr.len())),
            &mut out,
        );
        debug_assert!(wrote);
        for t in &o.tokens {
            let (k, d) = kind_tag(t.kind);
            out.push(k);
            out.push(d);
            put_span(&mut out, t.span);
            out.extend_from_slice(&len32(t.text.len()).to_le_bytes());
            out.extend_from_slice(&len32(t.scopes.len()).to_le_bytes());
            match t.pre_resolved {
                Some(def) => {
                    out.push(PRESENT);
                    out.extend_from_slice(&def.package.to_le_bytes());
                    out.extend_from_slice(&def.item.to_le_bytes());
                }
                None => {
                    out.push(ABSENT);
                    out.extend_from_slice(&[0; CLAIM_BYTES]);
                }
            }
        }
        for d in &o.diagnostics {
            out.push(severity_tag(d.severity));
            match d.span {
                Some(s) => {
                    out.push(PRESENT);
                    put_span(&mut out, s);
                }
                None => {
                    out.push(ABSENT);
                    out.extend_from_slice(&[0; SPAN_BYTES]);
                }
            }
            out.extend_from_slice(&len32(d.message.len()).to_le_bytes());
        }
        for t in &o.tokens {
            for s in &t.scopes {
                out.extend_from_slice(&s.to_le_bytes());
            }
        }
        for t in &o.tokens {
            out.extend_from_slice(t.text.as_bytes());
        }
        for d in &o.diagnostics {
            out.extend_from_slice(d.message.as_bytes());
        }
        out.extend_from_slice(&self.stdout);
        out.extend_from_slice(&self.stderr);
        debug_assert_eq!(out.len(), self.encoded_len());
        out
    }

    /// Strict, bounded decoding. See the module documentation for the
    /// order of checks.
    pub fn decode(bytes: &[u8], limits: &RecordLimits) -> Result<Self, RecordError> {
        let t = &limits.transport;
        let mut counts = [0u64; VFRX_HEADER_OUT_LEN];
        match crate::ported::binding::forge_vfrx_check_header(
            bytes,
            limits.max_record_bytes as u64,
            t.max_tokens as u64,
            t.max_diagnostics as u64,
            t.max_total_scopes as u64,
            t.max_text_bytes as u64,
            limits.max_stdio_bytes as u64,
            &mut counts,
        ) {
            VFRX_OK => {}
            VFRX_ERR_TOO_LARGE => {
                return Err(RecordError::TooLarge {
                    bytes: bytes.len(),
                    limit: limits.max_record_bytes,
                });
            }
            VFRX_ERR_TRUNCATED => return Err(RecordError::Truncated),
            VFRX_ERR_BAD_MAGIC => return Err(RecordError::BadMagic),
            VFRX_ERR_SCHEMA => {
                return Err(RecordError::Schema {
                    found: counts[0] as u32,
                });
            }
            VFRX_ERR_OVER_TOKENS => {
                return Err(RecordError::OverLimit {
                    field: "tokens",
                    count: counts[0] as usize,
                    limit: t.max_tokens,
                });
            }
            VFRX_ERR_OVER_DIAGS => {
                return Err(RecordError::OverLimit {
                    field: "diagnostics",
                    count: counts[0] as usize,
                    limit: t.max_diagnostics,
                });
            }
            VFRX_ERR_OVER_SCOPES => {
                return Err(RecordError::OverLimit {
                    field: "scopes",
                    count: counts[0] as usize,
                    limit: t.max_total_scopes,
                });
            }
            VFRX_ERR_OVER_TEXT => {
                return Err(RecordError::OverLimit {
                    field: "text",
                    count: counts[0] as usize,
                    limit: counts[1] as usize,
                });
            }
            VFRX_ERR_OVER_STDOUT => {
                return Err(RecordError::OverLimit {
                    field: "stdout",
                    count: counts[0] as usize,
                    limit: limits.max_stdio_bytes,
                });
            }
            VFRX_ERR_OVER_STDERR => {
                return Err(RecordError::OverLimit {
                    field: "stderr",
                    count: counts[0] as usize,
                    limit: limits.max_stdio_bytes,
                });
            }
            _ => {
                let expected = (counts[0] != 0)
                    .then(|| usize::try_from(counts[1]).ok())
                    .flatten();
                return Err(RecordError::Length {
                    expected,
                    actual: bytes.len(),
                });
            }
        }
        let fuel_consumed = counts[0];
        let peak_memory_bytes = counts[1];
        let n_tokens = counts[2] as usize;
        let n_diags = counts[3] as usize;
        let n_scopes = counts[4] as usize;
        let n_text = counts[5] as usize;
        let n_stdout = counts[6] as usize;
        let n_stderr = counts[7] as usize;
        let key: [u8; KEY_BYTES] = bytes
            [MAGIC_BYTES + U32_BYTES..MAGIC_BYTES + U32_BYTES + KEY_BYTES]
            .try_into()
            .unwrap();

        // Pass 1: fixed-size entries validated in @vesper/forge-runner.
        let mut detail = [0u64; VFRX_DETAIL_OUT_LEN];
        match crate::ported::binding::forge_vfrx_validate_entries(
            bytes,
            n_tokens as u64,
            n_diags as u64,
            n_scopes as u64,
            n_text as u64,
            t.max_scopes_per_token as u64,
            t.max_text_bytes as u64,
            &mut detail,
        ) {
            VFRX_OK => {}
            VFRX_ENT_BAD_TOKEN_KIND => {
                return Err(RecordError::BadTag {
                    field: "token kind",
                    index: detail[0] as usize,
                });
            }
            VFRX_ENT_OVER_SCOPES_PER_TOKEN => {
                return Err(RecordError::OverLimit {
                    field: "scopes per token",
                    count: detail[0] as usize,
                    limit: t.max_scopes_per_token,
                });
            }
            VFRX_ENT_BAD_CLAIM_TAG => {
                return Err(RecordError::BadTag {
                    field: "claim",
                    index: detail[0] as usize,
                });
            }
            VFRX_ENT_BAD_SEVERITY_TAG => {
                return Err(RecordError::BadTag {
                    field: "severity",
                    index: detail[0] as usize,
                });
            }
            VFRX_ENT_ERROR_DIAGNOSTIC => return Err(RecordError::ErrorDiagnostic),
            VFRX_ENT_BAD_DIAG_SPAN_TAG => {
                return Err(RecordError::BadTag {
                    field: "diagnostic span",
                    index: detail[0] as usize,
                });
            }
            VFRX_ENT_TOTAL_SCOPES => return Err(RecordError::Totals { field: "scopes" }),
            VFRX_ENT_TOTAL_TEXT => return Err(RecordError::Totals { field: "text" }),
            VFRX_ENT_OVER_TOKEN_TEXT => {
                return Err(RecordError::OverLimit {
                    field: "token text",
                    count: detail[0] as usize,
                    limit: t.max_text_bytes,
                });
            }
            VFRX_ENT_OVER_DIAG_TEXT => {
                return Err(RecordError::OverLimit {
                    field: "diagnostic text",
                    count: detail[0] as usize,
                    limit: t.max_text_bytes,
                });
            }
            _ => return Err(RecordError::Truncated),
        }

        // Pass 2: every size is now known to be within the limits.
        let fixed_start = HEADER;
        let scopes_at = fixed_start + n_tokens * TOKEN + n_diags * DIAGNOSTIC;
        let text_at = scopes_at + n_scopes * SCOPE;
        let mut scope_cursor = Cursor {
            bytes,
            at: scopes_at,
        };
        let mut text_cursor = Cursor { bytes, at: text_at };
        let mut c = Cursor {
            bytes,
            at: fixed_start,
        };
        let mut tokens = Vec::with_capacity(n_tokens);
        for index in 0..n_tokens {
            let kind = tag_kind(c.u8()?, c.u8()?).expect("checked");
            let span = c.span()?;
            let text_len = c.u32()? as usize;
            let scope_len = c.u32()? as usize;
            let has = c.u8()?;
            let (package, item) = (c.u32()?, c.u32()?);
            let mut scopes = Vec::with_capacity(scope_len);
            for _ in 0..scope_len {
                scopes.push(scope_cursor.u32()?);
            }
            let text = std::str::from_utf8(text_cursor.take(text_len)?)
                .map_err(|_| RecordError::InvalidUtf8 { index })?
                .to_owned();
            tokens.push(Token {
                kind,
                text,
                span,
                scopes,
                pre_resolved: (has == PRESENT)
                    .then_some(vesper_loom_sandbox::transport::DefId { package, item }),
            });
        }
        let mut diagnostics = Vec::with_capacity(n_diags);
        for index in 0..n_diags {
            let severity = tag_severity(c.u8()?).expect("checked");
            let has = c.u8()?;
            let span = c.span()?;
            let len = c.u32()? as usize;
            let message = std::str::from_utf8(text_cursor.take(len)?)
                .map_err(|_| RecordError::InvalidUtf8 {
                    index: n_tokens + index,
                })?
                .to_owned();
            diagnostics.push(Diagnostic {
                severity,
                message,
                span: (has == PRESENT).then_some(span),
            });
        }
        let stdout = text_cursor.take(n_stdout)?.to_vec();
        let stderr = text_cursor.take(n_stderr)?.to_vec();
        let outcome = Outcome {
            tokens,
            diagnostics,
        };
        limits
            .transport
            .check_outcome(&outcome)
            .map_err(|v| RecordError::Transport(format!("{v:?}")))?;
        let record = RawRecord {
            key,
            fuel_consumed,
            peak_memory_bytes,
            outcome,
            stdout,
            stderr,
        };
        if record.encode() != bytes {
            return Err(RecordError::NonCanonical);
        }
        Ok(record)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vesper_loom_sandbox::transport::DefId;

    fn limits() -> RecordLimits {
        RecordLimits {
            transport: TransportLimits {
                max_tokens: 8,
                max_text_bytes: 64,
                max_scopes_per_token: 2,
                max_total_scopes: 4,
                max_diagnostics: 2,
            },
            max_stdio_bytes: 16,
            max_record_bytes: 4096,
        }
    }

    fn tok(kind: TokenKind, text: &str) -> Token {
        Token {
            kind,
            text: text.into(),
            span: Span {
                file: 1,
                start: 2,
                end: 3,
            },
            scopes: vec![],
            pre_resolved: None,
        }
    }

    fn sample() -> RawRecord {
        let mut a = tok(TokenKind::Ident, "connect");
        a.scopes = vec![9, 10];
        a.pre_resolved = Some(DefId {
            package: 3,
            item: 0,
        });
        RawRecord {
            key: [7; 32],
            fuel_consumed: 42,
            peak_memory_bytes: 65536,
            outcome: Outcome {
                tokens: vec![
                    a,
                    tok(TokenKind::Open(Delimiter::Paren), "("),
                    tok(TokenKind::Close(Delimiter::Paren), ")"),
                ],
                diagnostics: vec![Diagnostic {
                    severity: Severity::Note,
                    message: "ok".into(),
                    span: None,
                }],
            },
            stdout: b"out".to_vec(),
            stderr: vec![],
        }
    }

    #[test]
    fn round_trips_canonically() {
        let r = sample();
        let bytes = r.encode();
        assert_eq!(bytes.len(), r.encoded_len());
        assert_eq!(RawRecord::decode(&bytes, &limits()).unwrap(), r);
    }

    #[test]
    fn every_single_byte_flip_is_rejected_or_changes_the_value() {
        let r = sample();
        let bytes = r.encode();
        for i in 0..bytes.len() {
            let mut b = bytes.clone();
            b[i] ^= 0x80;
            if let Ok(d) = RawRecord::decode(&b, &limits()) {
                assert_ne!(d, r, "flip at {i} decoded to the same record");
            }
        }
    }

    #[test]
    fn truncation_and_extension_are_rejected() {
        let bytes = sample().encode();
        for n in 0..bytes.len() {
            assert!(RawRecord::decode(&bytes[..n], &limits()).is_err());
        }
        let mut long = bytes.clone();
        long.push(0);
        assert!(matches!(
            RawRecord::decode(&long, &limits()),
            Err(RecordError::Length { .. })
        ));
    }

    #[test]
    fn counts_are_checked_before_allocation() {
        let mut bytes = sample().encode();
        // Claim u32::MAX tokens: must fail on the count, not by allocating.
        let at = 4 + 4 + 32 + 8 + 8;
        bytes[at..at + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(matches!(
            RawRecord::decode(&bytes, &limits()),
            Err(RecordError::OverLimit {
                field: "tokens",
                ..
            })
        ));
        let mut small = limits();
        small.max_record_bytes = 10;
        assert!(matches!(
            RawRecord::decode(&sample().encode(), &small),
            Err(RecordError::TooLarge { .. })
        ));
    }

    #[test]
    fn stored_error_diagnostics_and_bad_nesting_are_rejected() {
        let mut r = sample();
        r.outcome.diagnostics[0].severity = Severity::Error;
        assert_eq!(
            RawRecord::decode(&r.encode(), &limits()),
            Err(RecordError::ErrorDiagnostic)
        );
        let mut r = sample();
        r.outcome.tokens.pop();
        assert!(matches!(
            RawRecord::decode(&r.encode(), &limits()),
            Err(RecordError::Transport(_))
        ));
    }
}
