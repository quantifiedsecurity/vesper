//! Tier 0: lossless classification of arbitrary or incomplete snippets.
//!
//! The classes come from the Vesper classifier (`vesper/src/lib.ves`) over
//! the token stream and the parse of `@vesper/front`; the Rust reference
//! lives in `tier0_reference.rs` and is built only without
//! `cfg(vesper_port)`, by the Rust build in seed/ and the wasm32 guest.
#[cfg(vesper_port)]
use crate::{ChromaError, HighlightSpan, verify_lossless_spans};

/// Default byte budget: the parser's default (1 MiB).
pub const DEFAULT_MAX_SOURCE_BYTES: usize = 1024 * 1024;

/// The lexer's hard byte ceiling, the most any byte budget can be.
#[cfg(vesper_port)]
const HARD_SOURCE_BYTES: usize = 8 * 1024 * 1024;

#[cfg(not(vesper_port))]
pub use crate::tier0_reference::{
    highlight_tier0, highlight_tier0_tokens, highlight_tier0_tokens_with_limit,
    highlight_tier0_with_limit,
};

/// The port's classes for `src` under `max_source_bytes`: `Err` when the
/// source is past the byte budget or the port refuses it (a source over the
/// hard byte ceiling), which the Rust reference reports the same way.
#[cfg(vesper_port)]
fn classify(
    src: &str,
    max_source_bytes: usize,
    port: fn(&str) -> Option<Vec<HighlightSpan>>,
) -> Result<Vec<HighlightSpan>, ChromaError> {
    let limit = max_source_bytes.min(HARD_SOURCE_BYTES);
    let too_large = ChromaError::SourceTooLarge {
        len: src.len(),
        limit,
    };
    if src.len() > limit {
        return Err(too_large);
    }
    let spans = port(src).ok_or(too_large)?;
    verify_lossless_spans(src.len(), &spans)?;
    Ok(spans)
}

/// Tier 0 with the default byte budget.
#[cfg(vesper_port)]
pub fn highlight_tier0(src: &str) -> Result<Vec<HighlightSpan>, ChromaError> {
    highlight_tier0_with_limit(src, DEFAULT_MAX_SOURCE_BYTES)
}

/// Tier 0 with an explicit byte budget (at most the parser's hard limit).
#[cfg(vesper_port)]
pub fn highlight_tier0_with_limit(
    src: &str,
    max_source_bytes: usize,
) -> Result<Vec<HighlightSpan>, ChromaError> {
    classify(src, max_source_bytes, crate::port::cst)
}

/// Tier 0 token mode: classifies the lossless lexer token stream (the CST's
/// leaves) without running the parser. The classes are the same as
/// [`highlight_tier0`]'s except that identifiers inside type syntax are
/// recognised only for primitive scalars after `:`, `->`, `[` or `,`, and the
/// recovery flag marks lexer errors only. This is the path the wasm module
/// uses.
#[cfg(vesper_port)]
pub fn highlight_tier0_tokens(src: &str) -> Result<Vec<HighlightSpan>, ChromaError> {
    highlight_tier0_tokens_with_limit(src, DEFAULT_MAX_SOURCE_BYTES)
}

/// [`highlight_tier0_tokens`] with an explicit byte budget.
#[cfg(vesper_port)]
pub fn highlight_tier0_tokens_with_limit(
    src: &str,
    max_source_bytes: usize,
) -> Result<Vec<HighlightSpan>, ChromaError> {
    classify(src, max_source_bytes, crate::port::tokens)
}
