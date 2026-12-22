//! HTTP/3 message validation (RFC 9114 §4.1.2, §4.2, §4.3).
//!
//! A request or response whose fields break these rules is malformed: a
//! stream error of type H3_MESSAGE_ERROR. Everything is checked; nothing is
//! normalised into a different message.

use crate::qpack::Field;

/// Words per field in the port's field list: name length, value length,
/// sensitive.
const META_WORDS: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageError {
    /// A name with uppercase or non-token characters, or empty.
    InvalidFieldName,
    /// A value with NUL, CR or LF, or leading/trailing whitespace.
    InvalidFieldValue,
    /// A connection-specific field (§4.2), or TE other than "trailers".
    ConnectionSpecificField,
    /// A pseudo-header after a regular field.
    PseudoAfterRegular,
    /// An unknown pseudo-header, a request one in a response or vice versa,
    /// or one in trailers.
    UnknownPseudoHeader,
    DuplicatePseudoHeader,
    MissingPseudoHeader,
    /// An empty `:path`, or `:path`/`:scheme` on CONNECT.
    InvalidPseudoHeader,
    /// `:authority` and `host` disagree.
    AuthorityMismatch,
    /// Invalid or repeated content-length with different values.
    InvalidContentLength,
    /// DATA bytes and content-length disagree (§4.1.2).
    ContentLengthMismatch,
    /// `:status` not three digits, or an informational status as final.
    InvalidStatus,
    /// Plain CONNECT (without `:protocol`) is not supported.
    UnsupportedConnect,
}

/// A validated request head.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RequestHead {
    pub method: String,
    pub scheme: String,
    /// `:authority`, or else the `host` field.
    pub authority: Option<String>,
    pub path: String,
    /// `:protocol` of an extended CONNECT (RFC 9220); `None` otherwise.
    /// The connection refuses it unless it sent
    /// SETTINGS_ENABLE_CONNECT_PROTOCOL.
    pub protocol: Option<String>,
    /// Regular fields, in order.
    pub fields: Vec<Field>,
    pub content_length: Option<u64>,
}

/// A validated response head.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResponseHead {
    pub status: u16,
    pub fields: Vec<Field>,
    pub content_length: Option<u64>,
}

// ---------------------------------------------------------------------
// The Vesper build: packages/vesper-prism-h3/src/message.ves validates the flattened field
// list and returns byte ranges.
// ---------------------------------------------------------------------

use crate::qpack::port::{abi::Span, binding as port};

/// The field list as the port takes it: the bytes, and three words per
/// field (name length, value length, where the field begins in the bytes).
/// The buffers are per thread and reused, so a message allocates none.
fn flatten<R>(fields: &[Field], with: impl FnOnce(&[u8], &[u64]) -> R) -> R {
    thread_local! {
        static SCRATCH: std::cell::RefCell<(Vec<u8>, Vec<u64>)> = const {
            std::cell::RefCell::new((Vec::new(), Vec::new()))
        };
    }
    SCRATCH.with(|scratch| {
        let mut scratch = scratch.borrow_mut();
        let (bytes, meta) = &mut *scratch;
        bytes.clear();
        meta.clear();
        meta.reserve(fields.len() * META_WORDS);
        for f in fields {
            let start = bytes.len() as u64;
            bytes.extend_from_slice(&f.name);
            bytes.extend_from_slice(&f.value);
            meta.extend_from_slice(&[f.name.len() as u64, f.value.len() as u64, start]);
        }
        with(bytes, meta)
    })
}

/// A range the port checked as UTF-8.
fn text(bytes: &[u8], s: Span) -> String {
    String::from_utf8(bytes[s.lo as usize..s.hi as usize].to_vec()).expect("the port checked UTF-8")
}

pub fn parse_request(mut fields: Vec<Field>) -> Result<RequestHead, MessageError> {
    let (parts, method, scheme, authority, path, protocol) = flatten(&fields, |bytes, meta| {
        let parts = port::h3_parse_request(bytes, meta)?;
        Ok::<_, MessageError>((
            parts,
            text(bytes, parts.method),
            text(bytes, parts.scheme),
            parts.authority.map(|s| text(bytes, s)),
            text(bytes, parts.path),
            parts.protocol.map(|s| text(bytes, s)),
        ))
    })?;
    fields.drain(..parts.pseudo as usize);
    Ok(RequestHead {
        method,
        scheme,
        authority,
        path,
        protocol,
        fields,
        content_length: parts.content_length,
    })
}

pub fn parse_response(mut fields: Vec<Field>) -> Result<ResponseHead, MessageError> {
    let parts = flatten(&fields, port::h3_parse_response)?;
    fields.drain(..parts.pseudo as usize);
    Ok(ResponseHead {
        status: parts.status,
        fields,
        content_length: parts.content_length,
    })
}

/// Trailers carry no pseudo-headers (§4.3).
pub fn check_trailers(fields: &[Field]) -> Result<(), MessageError> {
    match flatten(fields, port::h3_check_trailers) {
        Some(e) => Err(e),
        None => Ok(()),
    }
}
