//! JSON-RPC 2.0 and Language Server Protocol error codes the server answers
//! with. Codes private to this server, such as the analysis-unavailable code,
//! stay next to the code that raises them.

/// JSON-RPC 2.0: the frame body was not valid UTF-8 or JSON.
pub(crate) const PARSE_ERROR: i32 = -32700;
/// JSON-RPC 2.0: the message is not a valid request object.
pub(crate) const INVALID_REQUEST: i32 = -32600;
/// JSON-RPC 2.0: the method does not exist or is not handled.
pub(crate) const METHOD_NOT_FOUND: i32 = -32601;
/// JSON-RPC 2.0: the method parameters are invalid.
pub(crate) const INVALID_PARAMS: i32 = -32602;
/// JSON-RPC 2.0: an internal error in the server.
pub(crate) const INTERNAL_ERROR: i32 = -32603;
/// LSP: a request other than `initialize` arrived before `initialize`.
pub(crate) const SERVER_NOT_INITIALIZED: i32 = -32002;
/// LSP: the client cancelled the request.
pub(crate) const REQUEST_CANCELLED: i32 = -32800;
/// LSP: the document changed while the request was outstanding.
pub(crate) const CONTENT_MODIFIED: i32 = -32801;
