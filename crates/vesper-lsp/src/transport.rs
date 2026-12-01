use serde::{Serialize, Serializer, ser::SerializeMap};
use serde_json::Value;
use std::io::{self, BufRead, Write};
use vesper_serde::{IndexedJson, Kind, Node};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProtocolErrorKind {
    InvalidLimits,
    Io,
    HeaderLimit,
    InvalidHeader,
    MissingLength,
    DuplicateLength,
    InvalidLength,
    BodyLimit,
    Truncated,
    UnsupportedEncoding,
    Utf8,
    Json,
    DuplicateJsonKey,
    JsonLimit,
    InvalidEnvelope,
    InvalidId,
    OutputLimit,
    WorkLimit,
    Allocation,
}
#[derive(Debug)]
pub struct ProtocolError {
    pub kind: ProtocolErrorKind,
    source: Option<io::Error>,
}
impl ProtocolError {
    fn new(kind: ProtocolErrorKind) -> Self {
        Self { kind, source: None }
    }
}
impl std::fmt::Display for ProtocolError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "LSP {:?}", self.kind)?;
        if let Some(source) = &self.source {
            write!(f, ": {source}")?;
        }
        Ok(())
    }
}
impl std::error::Error for ProtocolError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.source.as_ref().map(|e| e as _)
    }
}
impl From<io::Error> for ProtocolError {
    fn from(source: io::Error) -> Self {
        Self {
            kind: ProtocolErrorKind::Io,
            source: Some(source),
        }
    }
}
type Result<T> = core::result::Result<T, ProtocolError>;
fn error(kind: ProtocolErrorKind) -> ProtocolError {
    ProtocolError::new(kind)
}
fn bound(n: usize, max: usize, kind: ProtocolErrorKind) -> Result<()> {
    if n > max { Err(error(kind)) } else { Ok(()) }
}
fn add(a: usize, b: usize) -> Result<usize> {
    a.checked_add(b).ok_or(error(ProtocolErrorKind::JsonLimit))
}

/// The JSON-RPC version every envelope carries in its `jsonrpc` member.
const JSONRPC_VERSION: &str = "2.0";
// Envelope member names.
const FIELD_JSONRPC: &str = "jsonrpc";
const FIELD_ID: &str = "id";
const FIELD_METHOD: &str = "method";
const FIELD_PARAMS: &str = "params";
const FIELD_RESULT: &str = "result";
const FIELD_ERROR: &str = "error";
/// Every member an envelope may carry; any other member is refused.
const ENVELOPE_FIELDS: [&str; 6] = [
    FIELD_JSONRPC,
    FIELD_ID,
    FIELD_METHOD,
    FIELD_PARAMS,
    FIELD_RESULT,
    FIELD_ERROR,
];
// Members of a response's error object.
const FIELD_CODE: &str = "code";
const FIELD_MESSAGE: &str = "message";
const FIELD_DATA: &str = "data";
/// Every member an error object may carry; any other member is refused.
const ERROR_FIELDS: [&str; 3] = [FIELD_CODE, FIELD_MESSAGE, FIELD_DATA];

// Frame headers. Names are matched without regard to ASCII case.
const HEADER_CONTENT_LENGTH: &str = "Content-Length";
const HEADER_CONTENT_TYPE: &str = "Content-Type";
const HEADER_CONTENT_ENCODING: &str = "Content-Encoding";
/// What `encode_frame` writes between a header's name and its value.
const HEADER_NAME_SEPARATOR: &str = ": ";
/// Ends every header line; a line holding only this ends the header block.
const CRLF: &str = "\r\n";
/// Ends the last header line and the header block.
const HEADER_TERMINATOR: &str = "\r\n\r\n";
/// The headers `encode_frame` writes: `Content-Length` only.
const ENCODED_HEADERS: usize = 1;
/// The printable ASCII bytes a header line may hold, besides tab.
const FIRST_PRINTABLE_ASCII: u8 = b' ';
const LAST_PRINTABLE_ASCII: u8 = b'~';
/// `Content-Length` is a decimal byte count.
const DECIMAL_RADIX: usize = 10;
/// The media types `Content-Type` may name.
const ACCEPTED_MIME_TYPES: [&str; 2] = ["application/vscode-jsonrpc", "application/json"];
/// The one `Content-Type` parameter accepted.
const CHARSET_PARAMETER: &str = "charset";
/// The spellings of UTF-8 a `charset` parameter may use.
const UTF8_CHARSETS: [&str; 2] = ["utf-8", "utf8"];
/// The only `Content-Encoding` accepted: no encoding at all.
const IDENTITY_ENCODING: &str = "identity";

// Nesting depths the output budget charges: the envelope object, its
// members, and the members of a response's error object.
const ENVELOPE_DEPTH: usize = 1;
const MEMBER_DEPTH: usize = 2;
const ERROR_MEMBER_DEPTH: usize = 3;
/// Budget nodes per object member: its key and its value.
const NODES_PER_MEMBER: usize = 2;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProtocolLimits {
    pub max_body_bytes: usize,
    pub max_reply_bytes: usize,
    pub max_header_bytes: usize,
    pub max_header_line_bytes: usize,
    pub max_headers: usize,
    pub max_json_depth: usize,
    pub max_json_nodes: usize,
    pub max_json_string_bytes: usize,
    pub max_json_total_string_bytes: usize,
    /// Charged input IndexedJson capacity only. Output traversal is node bounded.
    pub max_json_index_bytes: usize,
    pub max_json_work: usize,
    pub max_id_bytes: usize,
    pub max_method_bytes: usize,
}
impl Default for ProtocolLimits {
    fn default() -> Self {
        Self {
            max_body_bytes: 2 * 1024 * 1024,
            max_reply_bytes: 2 * 1024 * 1024,
            max_header_bytes: 8192,
            max_header_line_bytes: 1024,
            max_headers: 32,
            max_json_depth: 64,
            max_json_nodes: 65_536,
            max_json_string_bytes: 2 * 1024 * 1024,
            max_json_total_string_bytes: 2 * 1024 * 1024,
            max_json_index_bytes: 4 * 1024 * 1024,
            max_json_work: 32 * 1024 * 1024,
            max_id_bytes: 256,
            max_method_bytes: 256,
        }
    }
}
impl ProtocolLimits {
    pub const HARD: Self = Self {
        max_body_bytes: 8 * 1024 * 1024,
        max_reply_bytes: 8 * 1024 * 1024,
        max_header_bytes: 16384,
        max_header_line_bytes: 4096,
        max_headers: 128,
        max_json_depth: 64,
        max_json_nodes: 262_144,
        max_json_string_bytes: 8 * 1024 * 1024,
        max_json_total_string_bytes: 8 * 1024 * 1024,
        max_json_index_bytes: 16 * 1024 * 1024,
        max_json_work: 128 * 1024 * 1024,
        max_id_bytes: 1024,
        max_method_bytes: 1024,
    };
    pub fn validate(self) -> Result<()> {
        let a = [
            self.max_body_bytes,
            self.max_reply_bytes,
            self.max_header_bytes,
            self.max_header_line_bytes,
            self.max_headers,
            self.max_json_depth,
            self.max_json_nodes,
            self.max_json_string_bytes,
            self.max_json_total_string_bytes,
            self.max_json_index_bytes,
            self.max_json_work,
            self.max_id_bytes,
            self.max_method_bytes,
        ];
        let h = Self::HARD;
        let b = [
            h.max_body_bytes,
            h.max_reply_bytes,
            h.max_header_bytes,
            h.max_header_line_bytes,
            h.max_headers,
            h.max_json_depth,
            h.max_json_nodes,
            h.max_json_string_bytes,
            h.max_json_total_string_bytes,
            h.max_json_index_bytes,
            h.max_json_work,
            h.max_id_bytes,
            h.max_method_bytes,
        ];
        if a.iter().zip(b).any(|(a, b)| *a > b) {
            return Err(error(ProtocolErrorKind::InvalidLimits));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Id {
    Integer(i32),
    String(String),
}
impl Serialize for Id {
    fn serialize<S: Serializer>(&self, s: S) -> core::result::Result<S::Ok, S::Error> {
        match self {
            Self::Integer(n) => s.serialize_i32(*n),
            Self::String(v) => s.serialize_str(v),
        }
    }
}
#[derive(Debug, PartialEq)]
pub enum ResponsePayload {
    Result(Value),
    Error {
        code: i32,
        message: String,
        data: Option<Value>,
    },
}
#[derive(Debug, PartialEq)]
pub enum Envelope {
    Request {
        id: Id,
        method: String,
        params: Option<Value>,
    },
    Notification {
        method: String,
        params: Option<Value>,
    },
    Response {
        id: Option<Id>,
        payload: ResponsePayload,
    },
}
impl Serialize for Envelope {
    fn serialize<S: Serializer>(&self, serializer: S) -> core::result::Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct RpcError<'a> {
            code: i32,
            message: &'a str,
            #[serde(skip_serializing_if = "Option::is_none")]
            data: Option<&'a Value>,
        }
        let mut map = serializer.serialize_map(None)?;
        map.serialize_entry(FIELD_JSONRPC, JSONRPC_VERSION)?;
        match self {
            Self::Request { id, method, params } => {
                map.serialize_entry(FIELD_ID, id)?;
                map.serialize_entry(FIELD_METHOD, method)?;
                if let Some(params) = params {
                    map.serialize_entry(FIELD_PARAMS, params)?;
                }
            }
            Self::Notification { method, params } => {
                map.serialize_entry(FIELD_METHOD, method)?;
                if let Some(params) = params {
                    map.serialize_entry(FIELD_PARAMS, params)?;
                }
            }
            Self::Response { id, payload } => {
                map.serialize_entry(FIELD_ID, id)?;
                match payload {
                    ResponsePayload::Result(value) => map.serialize_entry(FIELD_RESULT, value)?,
                    ResponsePayload::Error {
                        code,
                        message,
                        data,
                    } => map.serialize_entry(
                        FIELD_ERROR,
                        &RpcError {
                            code: *code,
                            message,
                            data: data.as_ref(),
                        },
                    )?,
                }
            }
        }
        map.end()
    }
}

/// Reads a single bounded CRLF header line using fill_buf/consume. There is no
/// unbounded read_line/read_until. EOF is clean only at a fresh frame boundary.
fn header_line<R: BufRead>(
    reader: &mut R,
    total: &mut usize,
    limits: ProtocolLimits,
) -> Result<Option<Vec<u8>>> {
    let mut line = Vec::new();
    loop {
        let buffer = reader.fill_buf()?;
        if buffer.is_empty() {
            return if line.is_empty() && *total == 0 {
                Ok(None)
            } else {
                Err(error(ProtocolErrorKind::Truncated))
            };
        }
        let remaining = limits
            .max_header_line_bytes
            .saturating_sub(line.len())
            .min(limits.max_header_bytes.saturating_sub(*total));
        let scan = &buffer[..buffer.len().min(remaining.saturating_add(1))];
        let count = scan
            .iter()
            .position(|b| *b == b'\n')
            .map_or(scan.len(), |i| i + 1);
        let next = add(line.len(), count)?;
        let all = add(*total, count)?;
        bound(
            next,
            limits.max_header_line_bytes,
            ProtocolErrorKind::HeaderLimit,
        )?;
        bound(all, limits.max_header_bytes, ProtocolErrorKind::HeaderLimit)?;
        line.try_reserve(count)
            .map_err(|_| error(ProtocolErrorKind::Allocation))?;
        line.extend_from_slice(&buffer[..count]);
        reader.consume(count);
        *total = all;
        if line.last() == Some(&b'\n') {
            if !line.ends_with(CRLF.as_bytes()) {
                return Err(error(ProtocolErrorKind::InvalidHeader));
            }
            return Ok(Some(line));
        }
    }
}
fn content_type(value: &str) -> Result<()> {
    let mut parts = value.split(';');
    let mime = parts.next().unwrap_or("").trim();
    if !ACCEPTED_MIME_TYPES
        .iter()
        .any(|accepted| mime.eq_ignore_ascii_case(accepted))
    {
        return Err(error(ProtocolErrorKind::UnsupportedEncoding));
    }
    let mut charset = false;
    for part in parts {
        let (k, v) = part
            .trim()
            .split_once('=')
            .ok_or(error(ProtocolErrorKind::InvalidHeader))?;
        if !k.trim().eq_ignore_ascii_case(CHARSET_PARAMETER) || charset {
            return Err(error(ProtocolErrorKind::InvalidHeader));
        }
        charset = true;
        let raw = v.trim();
        let value = if raw.starts_with('"') {
            raw.strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .ok_or(error(ProtocolErrorKind::InvalidHeader))?
        } else {
            raw
        };
        if !UTF8_CHARSETS
            .iter()
            .any(|utf8| value.eq_ignore_ascii_case(utf8))
        {
            return Err(error(ProtocolErrorKind::UnsupportedEncoding));
        }
    }
    Ok(())
}
/// A framing error does not promise resynchronization. The caller should stop
/// that stream. Successfully returned bodies can be rejected independently by
/// parse_envelope while the next frame boundary remains known.
pub fn read_frame<R: BufRead>(reader: &mut R, limits: ProtocolLimits) -> Result<Option<Vec<u8>>> {
    limits.validate()?;
    let (mut total, mut count, mut length, mut typed) = (0, 0, None, false);
    loop {
        let Some(line) = header_line(reader, &mut total, limits)? else {
            return Ok(None);
        };
        if line == CRLF.as_bytes() {
            break;
        }
        count += 1;
        bound(count, limits.max_headers, ProtocolErrorKind::HeaderLimit)?;
        let line = &line[..line.len() - CRLF.len()];
        if !line
            .iter()
            .all(|b| matches!(b, FIRST_PRINTABLE_ASCII..=LAST_PRINTABLE_ASCII | b'\t'))
        {
            return Err(error(ProtocolErrorKind::InvalidHeader));
        }
        let line =
            std::str::from_utf8(line).map_err(|_| error(ProtocolErrorKind::InvalidHeader))?;
        let (name, value) = line
            .split_once(':')
            .ok_or(error(ProtocolErrorKind::InvalidHeader))?;
        if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
            return Err(error(ProtocolErrorKind::InvalidHeader));
        }
        let value = value.trim_matches([' ', '\t']);
        if name.eq_ignore_ascii_case(HEADER_CONTENT_LENGTH) {
            if length.is_some() {
                return Err(error(ProtocolErrorKind::DuplicateLength));
            }
            if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
                return Err(error(ProtocolErrorKind::InvalidLength));
            }
            let mut n = 0usize;
            for byte in value.bytes() {
                n = n
                    .checked_mul(DECIMAL_RADIX)
                    .and_then(|n| n.checked_add(usize::from(byte - b'0')))
                    .ok_or(error(ProtocolErrorKind::InvalidLength))?;
                bound(n, limits.max_body_bytes, ProtocolErrorKind::BodyLimit)?;
            }
            length = Some(n);
        } else if name.eq_ignore_ascii_case(HEADER_CONTENT_TYPE) {
            if typed {
                return Err(error(ProtocolErrorKind::InvalidHeader));
            }
            content_type(value)?;
            typed = true;
        } else if name.eq_ignore_ascii_case(HEADER_CONTENT_ENCODING)
            && !value.eq_ignore_ascii_case(IDENTITY_ENCODING)
        {
            return Err(error(ProtocolErrorKind::UnsupportedEncoding));
        }
    }
    let length = length.ok_or(error(ProtocolErrorKind::MissingLength))?;
    let mut body = Vec::new();
    body.try_reserve_exact(length)
        .map_err(|_| error(ProtocolErrorKind::Allocation))?;
    body.resize(length, 0);
    reader.read_exact(&mut body).map_err(|e| {
        if e.kind() == io::ErrorKind::UnexpectedEof {
            error(ProtocolErrorKind::Truncated)
        } else {
            e.into()
        }
    })?;
    Ok(Some(body))
}
fn indexed_error(e: vesper_serde::Error) -> ProtocolError {
    error(match e.kind {
        vesper_serde::ErrorKind::DuplicateKey => ProtocolErrorKind::DuplicateJsonKey,
        vesper_serde::ErrorKind::Utf8 => ProtocolErrorKind::Utf8,
        vesper_serde::ErrorKind::InputLimit
        | vesper_serde::ErrorKind::DepthLimit
        | vesper_serde::ErrorKind::TokenLimit
        | vesper_serde::ErrorKind::StringLimit
        | vesper_serde::ErrorKind::WorkLimit
        | vesper_serde::ErrorKind::AllocationLimit => ProtocolErrorKind::JsonLimit,
        vesper_serde::ErrorKind::AllocationFailed => ProtocolErrorKind::Allocation,
        _ => ProtocolErrorKind::Json,
    })
}
fn get<'d, 'a>(
    root: Node<'d, 'a>,
    name: &str,
    limits: ProtocolLimits,
) -> Result<Option<Node<'d, 'a>>> {
    root.field(name, limits.max_json_work)
        .map_err(indexed_error)
}
fn node_id(node: Node<'_, '_>, nullable: bool, limits: ProtocolLimits) -> Result<()> {
    match node.kind() {
        Kind::Null if nullable => Ok(()),
        Kind::Number => {
            node.raw()
                .parse::<i32>()
                .map_err(|_| error(ProtocolErrorKind::InvalidId))?;
            Ok(())
        }
        Kind::String => bound(
            node.string().map_err(indexed_error)?.decoded_len(),
            limits.max_id_bytes,
            ProtocolErrorKind::InvalidId,
        ),
        _ => Err(error(ProtocolErrorKind::InvalidId)),
    }
}
fn preflight_envelope(index: &IndexedJson<'_>, limits: ProtocolLimits) -> Result<()> {
    let root = index.root();
    if root.kind() != Kind::Object {
        return Err(error(ProtocolErrorKind::InvalidEnvelope));
    }
    let version =
        get(root, FIELD_JSONRPC, limits)?.ok_or(error(ProtocolErrorKind::InvalidEnvelope))?;
    if version.kind() != Kind::String
        || !version
            .string()
            .map_err(indexed_error)?
            .equals(JSONRPC_VERSION)
    {
        return Err(error(ProtocolErrorKind::InvalidEnvelope));
    }
    for (name, _) in root.fields().map_err(indexed_error)? {
        if !ENVELOPE_FIELDS.iter().any(|s| name.equals(s)) {
            return Err(error(ProtocolErrorKind::InvalidEnvelope));
        }
    }
    let id = get(root, FIELD_ID, limits)?;
    let method = get(root, FIELD_METHOD, limits)?;
    let params = get(root, FIELD_PARAMS, limits)?;
    let result = get(root, FIELD_RESULT, limits)?;
    let rpc_error = get(root, FIELD_ERROR, limits)?;
    if let Some(method) = method {
        if method.kind() != Kind::String {
            return Err(error(ProtocolErrorKind::InvalidEnvelope));
        }
        let len = method.string().map_err(indexed_error)?.decoded_len();
        if len == 0 || len > limits.max_method_bytes {
            return Err(error(ProtocolErrorKind::InvalidEnvelope));
        }
        if result.is_some() || rpc_error.is_some() {
            return Err(error(ProtocolErrorKind::InvalidEnvelope));
        }
        if let Some(id) = id {
            node_id(id, false, limits)?;
        }
        if params.is_some_and(|p| !matches!(p.kind(), Kind::Object | Kind::Array)) {
            return Err(error(ProtocolErrorKind::InvalidEnvelope));
        }
    } else {
        if params.is_some() || result.is_some() == rpc_error.is_some() {
            return Err(error(ProtocolErrorKind::InvalidEnvelope));
        }
        node_id(id.ok_or(error(ProtocolErrorKind::InvalidId))?, true, limits)?;
        if let Some(rpc_error) = rpc_error {
            if rpc_error.kind() != Kind::Object {
                return Err(error(ProtocolErrorKind::InvalidEnvelope));
            }
            for (name, _) in rpc_error.fields().map_err(indexed_error)? {
                if !ERROR_FIELDS.iter().any(|s| name.equals(s)) {
                    return Err(error(ProtocolErrorKind::InvalidEnvelope));
                }
            }
            let code = get(rpc_error, FIELD_CODE, limits)?
                .ok_or(error(ProtocolErrorKind::InvalidEnvelope))?;
            if code.kind() != Kind::Number || code.raw().parse::<i32>().is_err() {
                return Err(error(ProtocolErrorKind::InvalidEnvelope));
            }
            if get(rpc_error, FIELD_MESSAGE, limits)?.is_none_or(|n| n.kind() != Kind::String) {
                return Err(error(ProtocolErrorKind::InvalidEnvelope));
            }
        }
    }
    Ok(())
}
fn take_id(value: Value) -> Result<Id> {
    match value {
        Value::String(s) => Ok(Id::String(s)),
        Value::Number(n) => n
            .as_i64()
            .and_then(|n| i32::try_from(n).ok())
            .map(Id::Integer)
            .ok_or(error(ProtocolErrorKind::InvalidId)),
        _ => Err(error(ProtocolErrorKind::InvalidId)),
    }
}
/// Validates decoded-equivalent duplicate keys everywhere BEFORE serde_json can
/// materialize/overwrite an object. The accepted envelope is an explicit strict
/// JSON-RPC2/LSP integer-ID profile; batches, extensions and null request IDs fail.
pub fn parse_envelope(bytes: &[u8], limits: ProtocolLimits) -> Result<Envelope> {
    limits.validate()?;
    bound(
        bytes.len(),
        limits.max_body_bytes,
        ProtocolErrorKind::BodyLimit,
    )?;
    let index = IndexedJson::parse(
        bytes,
        vesper_serde::Limits {
            max_input_bytes: limits.max_body_bytes,
            max_depth: limits.max_json_depth,
            max_tokens: limits.max_json_nodes,
            max_string_bytes: limits.max_json_string_bytes,
            max_total_string_bytes: limits.max_json_total_string_bytes,
            max_work: limits.max_json_work,
            max_index_bytes: limits.max_json_index_bytes,
        },
    )
    .map_err(indexed_error)?;
    preflight_envelope(&index, limits)?;
    drop(index);
    let value: Value = serde_json::from_slice(bytes).map_err(|_| error(ProtocolErrorKind::Json))?;
    let Value::Object(mut map) = value else {
        return Err(error(ProtocolErrorKind::InvalidEnvelope));
    };
    if let Some(Value::String(method)) = map.remove(FIELD_METHOD) {
        let params = map.remove(FIELD_PARAMS);
        return Ok(if let Some(id) = map.remove(FIELD_ID) {
            Envelope::Request {
                id: take_id(id)?,
                method,
                params,
            }
        } else {
            Envelope::Notification { method, params }
        });
    }
    let id = match map.remove(FIELD_ID) {
        Some(Value::Null) => None,
        Some(value) => Some(take_id(value)?),
        None => return Err(error(ProtocolErrorKind::InvalidId)),
    };
    let payload = if let Some(result) = map.remove(FIELD_RESULT) {
        ResponsePayload::Result(result)
    } else {
        let Some(Value::Object(mut err)) = map.remove(FIELD_ERROR) else {
            return Err(error(ProtocolErrorKind::InvalidEnvelope));
        };
        let code = err
            .remove(FIELD_CODE)
            .and_then(|v| v.as_i64())
            .and_then(|n| i32::try_from(n).ok())
            .ok_or(error(ProtocolErrorKind::InvalidEnvelope))?;
        let Some(Value::String(message)) = err.remove(FIELD_MESSAGE) else {
            return Err(error(ProtocolErrorKind::InvalidEnvelope));
        };
        ResponsePayload::Error {
            code,
            message,
            data: err.remove(FIELD_DATA),
        }
    };
    Ok(Envelope::Response { id, payload })
}
pub fn read_message<R: BufRead>(
    reader: &mut R,
    limits: ProtocolLimits,
) -> Result<Option<Envelope>> {
    read_frame(reader, limits)?
        .map(|body| parse_envelope(&body, limits))
        .transpose()
}

struct JsonBudget {
    limits: ProtocolLimits,
    nodes: usize,
    strings: usize,
    remaining: usize,
}
impl JsonBudget {
    fn work(&mut self, n: usize) -> Result<()> {
        self.remaining = self
            .remaining
            .checked_sub(n)
            .ok_or(error(ProtocolErrorKind::WorkLimit))?;
        Ok(())
    }
    fn node(&mut self, _depth: usize) -> Result<()> {
        self.nodes = add(self.nodes, 1)?;
        bound(
            self.nodes,
            self.limits.max_json_nodes,
            ProtocolErrorKind::JsonLimit,
        )?;
        self.work(1)
    }
    fn text(&mut self, s: &str) -> Result<()> {
        bound(
            s.len(),
            self.limits.max_json_string_bytes,
            ProtocolErrorKind::JsonLimit,
        )?;
        self.strings = add(self.strings, s.len())?;
        bound(
            self.strings,
            self.limits.max_json_total_string_bytes,
            ProtocolErrorKind::JsonLimit,
        )?;
        self.work(s.len())
    }
    fn key(&mut self, s: &str, depth: usize) -> Result<()> {
        self.node(depth)?;
        self.text(s)
    }
    fn value(&mut self, value: &Value, depth: usize) -> Result<()> {
        bound(
            add(self.nodes, 1)?,
            self.limits.max_json_nodes,
            ProtocolErrorKind::JsonLimit,
        )?;
        bound(1, self.remaining, ProtocolErrorKind::WorkLimit)?;
        let mut stack = Vec::new();
        stack
            .try_reserve(1)
            .map_err(|_| error(ProtocolErrorKind::Allocation))?;
        stack.push((value, depth));
        while let Some((value, depth)) = stack.pop() {
            self.node(depth)?;
            if matches!(value, Value::Array(_) | Value::Object(_)) {
                bound(
                    depth,
                    self.limits.max_json_depth,
                    ProtocolErrorKind::JsonLimit,
                )?;
            }
            match value {
                Value::String(s) => self.text(s)?,
                Value::Array(values) => {
                    bound(
                        add(self.nodes, add(stack.len(), values.len())?)?,
                        self.limits.max_json_nodes,
                        ProtocolErrorKind::JsonLimit,
                    )?;
                    self.work(values.len())?;
                    stack
                        .try_reserve(values.len())
                        .map_err(|_| error(ProtocolErrorKind::Allocation))?;
                    stack.extend(values.iter().map(|v| (v, depth + 1)));
                }
                Value::Object(values) => {
                    bound(
                        add(
                            self.nodes,
                            add(
                                stack.len(),
                                values
                                    .len()
                                    .checked_mul(NODES_PER_MEMBER)
                                    .ok_or(error(ProtocolErrorKind::JsonLimit))?,
                            )?,
                        )?,
                        self.limits.max_json_nodes,
                        ProtocolErrorKind::JsonLimit,
                    )?;
                    self.work(values.len())?;
                    stack
                        .try_reserve(values.len())
                        .map_err(|_| error(ProtocolErrorKind::Allocation))?;
                    for (k, v) in values {
                        self.key(k, depth + 1)?;
                        stack.push((v, depth + 1));
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }
    fn id(&mut self, id: &Option<&Id>) -> Result<()> {
        self.node(MEMBER_DEPTH)?;
        if let Some(Id::String(s)) = id {
            bound(
                s.len(),
                self.limits.max_id_bytes,
                ProtocolErrorKind::InvalidId,
            )?;
            self.text(s)?;
        }
        Ok(())
    }
}
fn validate_output(envelope: &Envelope, limits: ProtocolLimits) -> Result<JsonBudget> {
    limits.validate()?;
    bound(
        ENVELOPE_DEPTH,
        limits.max_json_depth,
        ProtocolErrorKind::JsonLimit,
    )?;
    let mut b = JsonBudget {
        limits,
        nodes: 0,
        strings: 0,
        remaining: limits.max_json_work,
    };
    b.node(ENVELOPE_DEPTH)?;
    b.key(FIELD_JSONRPC, MEMBER_DEPTH)?;
    b.node(MEMBER_DEPTH)?;
    b.text(JSONRPC_VERSION)?;
    match envelope {
        Envelope::Request { id, method, params } => {
            b.key(FIELD_ID, MEMBER_DEPTH)?;
            b.id(&Some(id))?;
            check_method(method, limits)?;
            b.key(FIELD_METHOD, MEMBER_DEPTH)?;
            b.node(MEMBER_DEPTH)?;
            b.text(method)?;
            if let Some(params) = params {
                if !matches!(params, Value::Object(_) | Value::Array(_)) {
                    return Err(error(ProtocolErrorKind::InvalidEnvelope));
                }
                b.key(FIELD_PARAMS, MEMBER_DEPTH)?;
                b.value(params, MEMBER_DEPTH)?;
            }
        }
        Envelope::Notification { method, params } => {
            check_method(method, limits)?;
            b.key(FIELD_METHOD, MEMBER_DEPTH)?;
            b.node(MEMBER_DEPTH)?;
            b.text(method)?;
            if let Some(params) = params {
                if !matches!(params, Value::Object(_) | Value::Array(_)) {
                    return Err(error(ProtocolErrorKind::InvalidEnvelope));
                }
                b.key(FIELD_PARAMS, MEMBER_DEPTH)?;
                b.value(params, MEMBER_DEPTH)?;
            }
        }
        Envelope::Response { id, payload } => {
            b.key(FIELD_ID, MEMBER_DEPTH)?;
            b.id(&id.as_ref())?;
            match payload {
                ResponsePayload::Result(result) => {
                    b.key(FIELD_RESULT, MEMBER_DEPTH)?;
                    b.value(result, MEMBER_DEPTH)?;
                }
                ResponsePayload::Error { message, data, .. } => {
                    b.key(FIELD_ERROR, MEMBER_DEPTH)?;
                    bound(
                        MEMBER_DEPTH,
                        limits.max_json_depth,
                        ProtocolErrorKind::JsonLimit,
                    )?;
                    b.node(MEMBER_DEPTH)?;
                    b.key(FIELD_CODE, ERROR_MEMBER_DEPTH)?;
                    b.node(ERROR_MEMBER_DEPTH)?;
                    b.key(FIELD_MESSAGE, ERROR_MEMBER_DEPTH)?;
                    b.node(ERROR_MEMBER_DEPTH)?;
                    b.text(message)?;
                    if let Some(data) = data {
                        b.key(FIELD_DATA, ERROR_MEMBER_DEPTH)?;
                        b.value(data, ERROR_MEMBER_DEPTH)?;
                    }
                }
            }
        }
    }
    Ok(b)
}
fn check_method(method: &str, limits: ProtocolLimits) -> Result<()> {
    if method.is_empty() || method.len() > limits.max_method_bytes {
        Err(error(ProtocolErrorKind::InvalidEnvelope))
    } else {
        Ok(())
    }
}
struct Output {
    bytes: Vec<u8>,
    budget: JsonBudget,
    failure: Option<ProtocolErrorKind>,
}
impl Write for Output {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let next = self.bytes.len().checked_add(bytes.len());
        let failure = if next.is_none_or(|n| n > self.budget.limits.max_reply_bytes) {
            Some(ProtocolErrorKind::OutputLimit)
        } else if self.budget.work(bytes.len()).is_err() {
            Some(ProtocolErrorKind::WorkLimit)
        } else if self.bytes.try_reserve(bytes.len()).is_err() {
            Some(ProtocolErrorKind::Allocation)
        } else {
            None
        };
        if let Some(kind) = failure {
            self.failure = Some(kind);
            return Err(io::Error::other("bounded LSP output"));
        }
        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
/// Full validation/serialization completes before external output. I/O errors in
/// write_message may still leave partial stream bytes, so terminate that stream.
pub fn encode_frame(envelope: &Envelope, limits: ProtocolLimits) -> Result<Vec<u8>> {
    let budget = validate_output(envelope, limits)?;
    let mut output = Output {
        bytes: Vec::new(),
        budget,
        failure: None,
    };
    if serde_json::to_writer(&mut output, envelope).is_err() {
        return Err(error(output.failure.unwrap_or(ProtocolErrorKind::Json)));
    }
    let digits = output
        .bytes
        .len()
        .checked_ilog10()
        .map_or(1, |n| n as usize + 1);
    let header_bytes = HEADER_CONTENT_LENGTH.len()
        + HEADER_NAME_SEPARATOR.len()
        + digits
        + HEADER_TERMINATOR.len();
    bound(
        header_bytes,
        limits.max_header_bytes,
        ProtocolErrorKind::HeaderLimit,
    )?;
    // The header line holds its own CRLF but not the blank line that follows it.
    bound(
        header_bytes - CRLF.len(),
        limits.max_header_line_bytes,
        ProtocolErrorKind::HeaderLimit,
    )?;
    bound(
        ENCODED_HEADERS,
        limits.max_headers,
        ProtocolErrorKind::HeaderLimit,
    )?;
    let header = format!(
        "{HEADER_CONTENT_LENGTH}{HEADER_NAME_SEPARATOR}{}{HEADER_TERMINATOR}",
        output.bytes.len()
    );
    let total = add(header_bytes, output.bytes.len())?;
    let mut frame = Vec::new();
    frame
        .try_reserve_exact(total)
        .map_err(|_| error(ProtocolErrorKind::Allocation))?;
    frame.extend_from_slice(header.as_bytes());
    frame.extend_from_slice(&output.bytes);
    Ok(frame)
}
pub fn write_message<W: Write>(
    writer: &mut W,
    envelope: &Envelope,
    limits: ProtocolLimits,
) -> Result<()> {
    let frame = encode_frame(envelope, limits)?;
    writer.write_all(&frame)?;
    writer.flush()?;
    Ok(())
}
