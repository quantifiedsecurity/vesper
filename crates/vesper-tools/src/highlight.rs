//! The Tier 1 facts of Chroma semantic highlighting (design §43) for the Rust
//! `vesper-shot`. `vesper highlight` itself is the Vesper package
//! packages/vesper-tool-highlight; this file keeps only what shot.rs calls.
//!
//! The library crate `vesper-highlight` never depends on the compiler, so
//! the shipped `vesper` gathers the Tier 1 facts, read-only, from the
//! parser's AST and the checker's outputs (`vesper tool-facts chroma`, #2670)
//! and they are handed over as a [`SemanticFacts`] DTO. A snippet that does
//! not parse or check is highlighted at Tier 0 with a typed
//! [`FallbackReason`].
use crate::compiler;
use serde::Deserialize;
use std::ops::Range;
use vesper_highlight::{
    EffectFact, FallbackReason, FieldLeafFact, Highlight, HoverEntry, LinearBindingFact,
    SemanticFacts, highlight_tier1, tier0_fallback,
};

/// Largest input file (the highlighter's default byte budget).
const MAX_BYTES: usize = vesper_highlight::DEFAULT_MAX_SOURCE_BYTES;
/// The `vesper tool-facts` kind with Chroma's Tier 1 facts.
const CHROMA_FACTS: &str = "chroma";

/// Tier 1 when requested and the snippet checks, else Tier 0 with a reason.
pub fn highlight_source(
    source: &str,
    tier: u8,
) -> Result<Highlight, vesper_highlight::ChromaError> {
    if tier == 0 {
        return tier0_fallback(source, FallbackReason::NotRequested);
    }
    tier1(source, facts(source))
}

/// Tier 1 from `facts`, else Tier 0 with the reason.
pub fn tier1(
    source: &str,
    facts: Result<SemanticFacts, FallbackReason>,
) -> Result<Highlight, vesper_highlight::ChromaError> {
    match facts {
        Ok(facts) => highlight_tier1(source, &facts),
        Err(reason) => tier0_fallback(source, reason),
    }
}

/// The reason a source past the highlighter's budget gets no Tier 1 facts.
pub fn over_budget(source: &str) -> Option<FallbackReason> {
    (source.len() > MAX_BYTES).then(|| FallbackReason::Syntax {
        code: "E0003".into(),
        message: "source exceeds the highlighter budget".into(),
        span: 0..0,
    })
}

/// Asks the shipped compiler for the Tier 1 facts.
pub fn facts(source: &str) -> Result<SemanticFacts, FallbackReason> {
    if let Some(reason) = over_budget(source) {
        return Err(reason);
    }
    let answer = compiler::facts_about(CHROMA_FACTS, source, &[]).map_err(budget)?;
    facts_from_answer(&answer)
}

/// The Tier 0 reason for a compiler answer that could not be used.
fn budget(message: String) -> FallbackReason {
    FallbackReason::Budget {
        message: message.into(),
    }
}

/// The Tier 1 facts in a `chroma` answer (`facts`), or why there are none
/// (`fallback`).
pub fn facts_from_answer(answer: &serde_json::Value) -> Result<SemanticFacts, FallbackReason> {
    if let Some(reason) = answer.get("fallback") {
        let reason: WireFallback = serde_json::from_value(reason.clone())
            .map_err(|e| budget(format!("chroma facts: {e}")))?;
        return Err(reason.into());
    }
    let facts: WireFacts = answer
        .get("facts")
        .cloned()
        .ok_or_else(|| "chroma facts: no facts".to_string())
        .and_then(|facts| serde_json::from_value(facts).map_err(|e| format!("chroma facts: {e}")))
        .map_err(budget)?;
    Ok(facts.into())
}

/// The fallback `kind` the compiler sends for a snippet that does not parse
/// (`FALLBACK_SYNTAX` in `src/tool_facts.rs`).
const FALLBACK_SYNTAX: &str = "syntax";
/// The fallback `kind` for a snippet that does not check.
const FALLBACK_CHECK: &str = "check";

/// Why Tier 1 is unavailable, as the compiler sends it.
#[derive(Deserialize)]
struct WireFallback {
    kind: String,
    code: String,
    message: String,
    span: Option<Range<usize>>,
}

impl From<WireFallback> for FallbackReason {
    fn from(w: WireFallback) -> Self {
        let span = w.span.unwrap_or(0..0);
        match w.kind.as_str() {
            FALLBACK_SYNTAX => FallbackReason::Syntax {
                code: w.code.into(),
                message: w.message.into(),
                span,
            },
            FALLBACK_CHECK => FallbackReason::Check {
                code: w.code.into(),
                message: w.message.into(),
                span,
            },
            _ => FallbackReason::Budget {
                message: w.message.into(),
            },
        }
    }
}

/// [`SemanticFacts`] as the compiler sends them (`src/tool_facts/chroma.rs`).
#[derive(Deserialize)]
struct WireFacts {
    linear_bindings: Vec<WireLinearBinding>,
    field_leaves: Vec<WireFieldLeaf>,
    effects: Vec<WireEffect>,
    hovers: Vec<WireHover>,
}

#[derive(Deserialize)]
struct WireLinearBinding {
    name: String,
    mint: Range<usize>,
    occurrences: Vec<Range<usize>>,
    discharge: Option<Range<usize>>,
    hover: Option<u32>,
}

#[derive(Deserialize)]
struct WireFieldLeaf {
    span: Range<usize>,
    mutated: bool,
}

#[derive(Deserialize)]
struct WireEffect {
    name: String,
    linear: bool,
}

#[derive(Deserialize)]
struct WireHover {
    span: Range<usize>,
    text: String,
}

impl From<WireFacts> for SemanticFacts {
    fn from(w: WireFacts) -> Self {
        SemanticFacts {
            linear_bindings: w
                .linear_bindings
                .into_iter()
                .map(|b| LinearBindingFact {
                    name: b.name.into(),
                    mint: b.mint,
                    occurrences: b.occurrences,
                    discharge: b.discharge,
                    hover: b.hover,
                })
                .collect(),
            field_leaves: w
                .field_leaves
                .into_iter()
                .map(|l| FieldLeafFact {
                    span: l.span,
                    mutated: l.mutated,
                })
                .collect(),
            effects: w
                .effects
                .into_iter()
                .map(|e| EffectFact {
                    name: e.name.into(),
                    linear: e.linear,
                })
                .collect(),
            hovers: w
                .hovers
                .into_iter()
                .map(|h| HoverEntry {
                    span: h.span,
                    text: h.text.into(),
                })
                .collect(),
        }
    }
}
