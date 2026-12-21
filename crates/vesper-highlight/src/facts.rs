//! Tier 1: decorating Tier 0 spans with facts the checker reported.
//!
//! [`SemanticFacts`] is a small transport DTO. The `vesper` CLI fills it from
//! the checker's existing outputs (`src/highlight_commands.rs`); this crate
//! never depends on the root package and never runs the checker itself.
#[cfg(any(not(vesper_port), test))]
use crate::flags;
use crate::{ChromaError, HighlightSpan, VesperTokenClass as C, highlight_tier0};
use smol_str::SmolStr;
use std::ops::Range;

/// A `Mode::Linear` binding: minted at `mint`, used at `occurrences`, and
/// consumed (discharged) at `discharge`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinearBindingFact {
    pub name: SmolStr,
    /// The binding identifier at its minting site (a `let` pattern or a
    /// `sink` parameter).
    pub mint: Range<usize>,
    /// Identifier ranges of later uses, in source order.
    pub occurrences: Vec<Range<usize>>,
    /// The consuming use, if the checker saw one in this snippet.
    pub discharge: Option<Range<usize>>,
    /// Index into [`SemanticFacts::hovers`].
    pub hover: Option<u32>,
}

/// A FieldTree leaf identifier: `mutated` when written through an `inout`
/// projection, otherwise a read-only (shared `in`) leaf.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldLeafFact {
    pub span: Range<usize>,
    pub mutated: bool,
}

/// An effect the checked World declares: `linear` for `linear effect`
/// capabilities, otherwise abortable (`Fail`, `Cancel`, plain `effect`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EffectFact {
    pub name: SmolStr,
    pub linear: bool,
}

/// One hover-table row: an inferred type and mode for the tokens in `span`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HoverEntry {
    pub span: Range<usize>,
    pub text: SmolStr,
}

/// Checker facts for one snippet.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SemanticFacts {
    pub linear_bindings: Vec<LinearBindingFact>,
    pub field_leaves: Vec<FieldLeafFact>,
    pub effects: Vec<EffectFact>,
    pub hovers: Vec<HoverEntry>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tier {
    /// Lossless CST classification only.
    Lossless0,
    /// CST classification decorated with checker facts.
    Semantic1,
}

/// Why Tier 1 was not available, so the output is Tier 0.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FallbackReason {
    /// The snippet has syntax errors (first diagnostic).
    Syntax {
        code: SmolStr,
        message: SmolStr,
        span: Range<usize>,
    },
    /// The snippet parses but does not check (first diagnostic).
    Check {
        code: SmolStr,
        message: SmolStr,
        span: Range<usize>,
    },
    /// The checker's analysis budget (AST size, nesting, type growth) was
    /// exceeded, so the snippet was not checked.
    Budget { message: SmolStr },
    /// Tier 1 was not requested.
    NotRequested,
}

impl FallbackReason {
    pub fn code(&self) -> &str {
        match self {
            Self::Syntax { code, .. } | Self::Check { code, .. } => code,
            Self::Budget { .. } | Self::NotRequested => "",
        }
    }
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Syntax { .. } => "syntax",
            Self::Check { .. } => "check",
            Self::Budget { .. } => "budget",
            Self::NotRequested => "not-requested",
        }
    }
}

/// Highlighted source: lossless spans, the hover table they index, the tier
/// that produced them and, for Tier 0 output, why Tier 1 was not used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Highlight {
    pub spans: Vec<HighlightSpan>,
    pub hovers: Vec<HoverEntry>,
    pub tier: Tier,
    pub fallback: Option<FallbackReason>,
}

/// Tier 0 output carrying the typed reason Tier 1 was unavailable.
pub fn tier0_fallback(src: &str, reason: FallbackReason) -> Result<Highlight, ChromaError> {
    Ok(Highlight {
        spans: highlight_tier0(src)?,
        hovers: vec![],
        tier: Tier::Lossless0,
        fallback: Some(reason),
    })
}

fn check_range(src: &str, r: &Range<usize>) -> Result<(), ChromaError> {
    #[cfg(vesper_port)]
    let ok = crate::port::facts_check_range(
        r.start as u64,
        r.end as u64,
        src.len() as u64,
        r.start <= src.len() && src.is_char_boundary(r.start),
        r.end <= src.len() && src.is_char_boundary(r.end),
    );
    #[cfg(not(vesper_port))]
    let ok = !(r.start > r.end
        || r.end > src.len()
        || !src.is_char_boundary(r.start)
        || !src.is_char_boundary(r.end));
    if !ok {
        return Err(ChromaError::InvalidFact {
            start: r.start,
            end: r.end,
        });
    }
    Ok(())
}

/// Index of the span that exactly covers `r`, if one does.
#[cfg(any(not(vesper_port), test))]
fn exact(spans: &[HighlightSpan], r: &Range<usize>) -> Option<usize> {
    #[cfg(vesper_port)]
    {
        if let (Ok(rs), Ok(re)) = (u32::try_from(r.start), u32::try_from(r.end)) {
            let starts: Vec<u32> = spans.iter().map(|s| s.start as u32).collect();
            let ends: Vec<u32> = spans.iter().map(|s| s.end as u32).collect();
            let idx = crate::port::facts_exact_span(&starts, &ends, rs, re);
            return if idx == u64::MAX {
                None
            } else {
                Some(idx as usize)
            };
        }
    }
    let i = spans.partition_point(|s| s.start < r.start);
    spans
        .get(i)
        .filter(|s| s.start == r.start && s.end == r.end)
        .map(|_| i)
}

/// Indices of the spans lying inside `r`.
#[cfg(any(not(vesper_port), test))]
fn inside(spans: &[HighlightSpan], r: &Range<usize>) -> Range<usize> {
    #[cfg(vesper_port)]
    {
        if let (Ok(rs), Ok(re)) = (u32::try_from(r.start), u32::try_from(r.end)) {
            let starts: Vec<u32> = spans.iter().map(|s| s.start as u32).collect();
            let ends: Vec<u32> = spans.iter().map(|s| s.end as u32).collect();
            let mut bounds = [0u64; 2];
            let ok = crate::port::facts_inside_range(&starts, &ends, rs, re, &mut bounds);
            debug_assert!(ok);
            return (bounds[0] as usize)..(bounds[1] as usize);
        }
    }
    let a = spans.partition_point(|s| s.start < r.start);
    let b = spans.partition_point(|s| s.end <= r.end);
    a..b.max(a)
}

/// Tier 1: Tier 0 spans decorated with `facts`. Facts whose ranges do not
/// match a token are ignored (the CST is the source of truth for token
/// boundaries); facts outside the source are a typed error.
pub fn highlight_tier1(src: &str, facts: &SemanticFacts) -> Result<Highlight, ChromaError> {
    let mut spans = highlight_tier0(src)?;
    for b in &facts.linear_bindings {
        check_range(src, &b.mint)?;
        for o in &b.occurrences {
            check_range(src, o)?;
        }
        if let Some(d) = &b.discharge {
            check_range(src, d)?;
        }
    }
    for leaf in &facts.field_leaves {
        check_range(src, &leaf.span)?;
    }
    for h in &facts.hovers {
        check_range(src, &h.span)?;
    }
    if !hover_table_len_ok(facts.hovers.len()) {
        return Err(ChromaError::HoverTableOverflow {
            len: facts.hovers.len(),
        });
    }
    decorate_tier1(src, &mut spans, facts);
    crate::verify_lossless_spans(src.len(), &spans)?;
    Ok(Highlight {
        spans,
        hovers: facts.hovers.clone(),
        tier: Tier::Semantic1,
        fallback: None,
    })
}

#[cfg(vesper_port)]
fn decorate_tier1(src: &str, spans: &mut [HighlightSpan], facts: &SemanticFacts) {
    const NO_HOVER: u32 = u32::MAX;

    let mut span_starts = Vec::with_capacity(spans.len());
    let mut span_ends = Vec::with_capacity(spans.len());
    let mut span_classes = Vec::with_capacity(spans.len());
    let mut span_flags = Vec::with_capacity(spans.len());
    let mut span_hover_ids = Vec::with_capacity(spans.len());
    let mut span_live_linear = Vec::with_capacity(spans.len());
    for s in spans.iter() {
        span_starts.push(s.start as u32);
        span_ends.push(s.end as u32);
        span_classes.push(s.class as u32);
        span_flags.push(u32::from(s.flags));
        span_hover_ids.push(s.hover_sym_id.unwrap_or(NO_HOVER));
        span_live_linear.push(u8::from(s.is_live_linear));
    }

    // Hovers first, so the more specific facts below override their ids.
    let mut hover_starts = Vec::with_capacity(facts.hovers.len());
    let mut hover_ends = Vec::with_capacity(facts.hovers.len());
    for h in &facts.hovers {
        hover_starts.push(h.span.start as u32);
        hover_ends.push(h.span.end as u32);
    }
    let ok_hovers = crate::port::facts_apply_hovers(
        &span_starts,
        &span_ends,
        &span_classes,
        &mut span_hover_ids,
        &hover_starts,
        &hover_ends,
    );
    debug_assert!(ok_hovers);

    let mut effect_name_bytes = Vec::new();
    let mut effect_name_starts = Vec::with_capacity(facts.effects.len());
    let mut effect_name_ends = Vec::with_capacity(facts.effects.len());
    let mut effect_linear = Vec::with_capacity(facts.effects.len());
    for e in &facts.effects {
        let start = effect_name_bytes.len() as u32;
        effect_name_bytes.extend_from_slice(e.name.as_bytes());
        let end = effect_name_bytes.len() as u32;
        effect_name_starts.push(start);
        effect_name_ends.push(end);
        effect_linear.push(u8::from(e.linear));
    }
    let ok_effects = crate::port::facts_apply_effects(
        src.as_bytes(),
        &span_starts,
        &span_ends,
        &mut span_classes,
        &effect_name_bytes,
        &effect_name_starts,
        &effect_name_ends,
        &effect_linear,
    );
    debug_assert!(ok_effects);

    let mut leaf_starts = Vec::with_capacity(facts.field_leaves.len());
    let mut leaf_ends = Vec::with_capacity(facts.field_leaves.len());
    let mut leaf_mutated = Vec::with_capacity(facts.field_leaves.len());
    for leaf in &facts.field_leaves {
        leaf_starts.push(leaf.span.start as u32);
        leaf_ends.push(leaf.span.end as u32);
        leaf_mutated.push(u8::from(leaf.mutated));
    }
    let ok_leaves = crate::port::facts_apply_field_leaves(
        &span_starts,
        &span_ends,
        &mut span_classes,
        &mut span_flags,
        &leaf_starts,
        &leaf_ends,
        &leaf_mutated,
    );
    debug_assert!(ok_leaves);

    let mut range_starts = Vec::new();
    let mut range_ends = Vec::new();
    let mut binding_offsets = Vec::with_capacity(facts.linear_bindings.len());
    let mut binding_counts = Vec::with_capacity(facts.linear_bindings.len());
    let mut binding_has_discharge = Vec::with_capacity(facts.linear_bindings.len());
    let mut binding_discharge_ends = Vec::with_capacity(facts.linear_bindings.len());
    let mut binding_hovers = Vec::with_capacity(facts.linear_bindings.len());
    for b in &facts.linear_bindings {
        binding_offsets.push(range_starts.len() as u32);
        range_starts.push(b.mint.start as u32);
        range_ends.push(b.mint.end as u32);
        for o in &b.occurrences {
            range_starts.push(o.start as u32);
            range_ends.push(o.end as u32);
        }
        binding_counts.push((1 + b.occurrences.len()) as u32);
        match &b.discharge {
            Some(d) => {
                binding_has_discharge.push(1);
                binding_discharge_ends.push(d.end as u32);
            }
            None => {
                binding_has_discharge.push(0);
                binding_discharge_ends.push(0);
            }
        }
        binding_hovers.push(b.hover.unwrap_or(NO_HOVER));
    }
    let ok_bindings = crate::port::facts_apply_linear_bindings(
        &span_starts,
        &span_ends,
        &mut span_classes,
        &mut span_hover_ids,
        &mut span_live_linear,
        &range_starts,
        &range_ends,
        &binding_offsets,
        &binding_counts,
        &binding_has_discharge,
        &binding_discharge_ends,
        &binding_hovers,
        facts.hovers.len() as u32,
    );
    debug_assert!(ok_bindings);

    for (i, s) in spans.iter_mut().enumerate() {
        s.class = C::ALL[span_classes[i] as usize];
        s.flags = span_flags[i] as u16;
        s.hover_sym_id = if span_hover_ids[i] == NO_HOVER {
            None
        } else {
            Some(span_hover_ids[i])
        };
        s.is_live_linear = span_live_linear[i] != 0;
    }
}

#[cfg(not(vesper_port))]
fn decorate_tier1(src: &str, spans: &mut [HighlightSpan], facts: &SemanticFacts) {
    decorate_tier1_reference(src, spans, facts);
}

#[cfg(any(not(vesper_port), test))]
fn decorate_tier1_reference(src: &str, spans: &mut [HighlightSpan], facts: &SemanticFacts) {
    let hover_len = facts.hovers.len() as u32;
    let valid_hover = |h: Option<u32>| valid_hover(h, hover_len);

    // Hovers first, so the more specific facts below override their ids.
    for (id, h) in facts.hovers.iter().enumerate() {
        for i in inside(spans, &h.span) {
            if hover_applicable(spans[i].class) {
                spans[i].hover_sym_id = Some(id as u32);
            }
        }
    }
    let effects: std::collections::BTreeMap<&str, bool> = facts
        .effects
        .iter()
        .map(|e| (e.name.as_str(), e.linear))
        .collect();
    for s in spans.iter_mut() {
        if matches!(
            s.class,
            C::TypeNominal | C::EffectLinear | C::EffectAbortable
        ) && let Some(&linear) = effects.get(&src[s.start..s.end])
        {
            s.class = if linear {
                C::EffectLinear
            } else {
                C::EffectAbortable
            };
        }
    }
    for leaf in &facts.field_leaves {
        if let Some(i) = exact(spans, &leaf.span) {
            let s = &mut spans[i];
            if leaf.mutated {
                s.class = C::FieldLeafMut;
                s.flags |= flags::MUTATED_LEAF;
            } else {
                s.class = C::FieldLeafRead;
            }
        }
    }
    for b in &facts.linear_bindings {
        // Live from minting to the consuming use (or to the last use seen).
        let live_end = linear_live_end(
            b.discharge.as_ref().map(|d| d.end),
            b.occurrences.iter().map(|o| o.end).max(),
            b.mint.end,
        );
        for r in std::iter::once(&b.mint).chain(&b.occurrences) {
            if let Some(i) = exact(spans, r) {
                let s = &mut spans[i];
                s.class = C::LinearBinding;
                s.is_live_linear = is_live_linear(r.end, live_end);
                if let Some(h) = valid_hover(b.hover) {
                    s.hover_sym_id = Some(h);
                }
            }
        }
    }
}

#[cfg(any(not(vesper_port), test))]
fn valid_hover(h: Option<u32>, hover_len: u32) -> Option<u32> {
    #[cfg(vesper_port)]
    {
        let v = crate::port::facts_valid_hover(h.is_some(), h.unwrap_or(0), hover_len);
        if v == u64::MAX { None } else { Some(v as u32) }
    }
    #[cfg(not(vesper_port))]
    {
        valid_hover_reference(h, hover_len)
    }
}

#[cfg(any(not(vesper_port), test))]
fn valid_hover_reference(h: Option<u32>, hover_len: u32) -> Option<u32> {
    h.filter(|h| *h < hover_len)
}

fn hover_table_len_ok(len: usize) -> bool {
    #[cfg(vesper_port)]
    {
        crate::port::facts_hover_table_len_ok(len as u64)
    }
    #[cfg(not(vesper_port))]
    {
        hover_table_len_ok_reference(len)
    }
}

#[cfg(any(not(vesper_port), test))]
fn hover_table_len_ok_reference(len: usize) -> bool {
    u32::try_from(len).ok().is_some_and(|n| n < u32::MAX)
}

#[cfg(any(not(vesper_port), test))]
fn hover_applicable(class: C) -> bool {
    #[cfg(vesper_port)]
    {
        crate::port::facts_hover_applicable(class as u16)
    }
    #[cfg(not(vesper_port))]
    {
        hover_applicable_reference(class)
    }
}

#[cfg(any(not(vesper_port), test))]
fn hover_applicable_reference(class: C) -> bool {
    class != C::Whitespace && class != C::CommentTrivia
}

#[cfg(any(not(vesper_port), test))]
fn linear_live_end(
    discharge_end: Option<usize>,
    max_occ_end: Option<usize>,
    mint_end: usize,
) -> usize {
    #[cfg(vesper_port)]
    {
        crate::port::facts_live_end(
            discharge_end.is_some(),
            discharge_end.unwrap_or(0) as u64,
            max_occ_end.is_some(),
            max_occ_end.unwrap_or(0) as u64,
            mint_end as u64,
        ) as usize
    }
    #[cfg(not(vesper_port))]
    {
        linear_live_end_reference(discharge_end, max_occ_end, mint_end)
    }
}

#[cfg(any(not(vesper_port), test))]
fn linear_live_end_reference(
    discharge_end: Option<usize>,
    max_occ_end: Option<usize>,
    mint_end: usize,
) -> usize {
    discharge_end.or(max_occ_end).unwrap_or(mint_end)
}

#[cfg(any(not(vesper_port), test))]
fn is_live_linear(span_end: usize, live_end: usize) -> bool {
    #[cfg(vesper_port)]
    {
        crate::port::facts_is_live_linear(span_end as u64, live_end as u64)
    }
    #[cfg(not(vesper_port))]
    {
        is_live_linear_reference(span_end, live_end)
    }
}

#[cfg(any(not(vesper_port), test))]
fn is_live_linear_reference(span_end: usize, live_end: usize) -> bool {
    span_end <= live_end
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_hover_matches_reference() {
        for hover_len in [0, 1, 5] {
            for h in [None, Some(0), Some(1), Some(4), Some(5), Some(u32::MAX)] {
                assert_eq!(
                    valid_hover(h, hover_len),
                    valid_hover_reference(h, hover_len)
                );
            }
        }
    }

    #[test]
    fn hover_table_len_ok_matches_reference() {
        for len in [0, 1, 100, (u32::MAX as usize) - 1, u32::MAX as usize] {
            assert_eq!(hover_table_len_ok(len), hover_table_len_ok_reference(len));
        }
    }

    #[test]
    fn hover_applicable_matches_reference() {
        for class in C::ALL {
            assert_eq!(hover_applicable(class), hover_applicable_reference(class));
        }
    }

    #[test]
    fn linear_live_end_matches_reference() {
        for discharge in [None, Some(20)] {
            for max_occ in [None, Some(15)] {
                for mint in [5, 10] {
                    assert_eq!(
                        linear_live_end(discharge, max_occ, mint),
                        linear_live_end_reference(discharge, max_occ, mint)
                    );
                }
            }
        }
    }

    #[test]
    fn is_live_linear_matches_reference() {
        for span_end in [0, 5, 10, 15] {
            for live_end in [5, 10] {
                assert_eq!(
                    is_live_linear(span_end, live_end),
                    is_live_linear_reference(span_end, live_end)
                );
            }
        }
    }

    fn assert_decorate_matches_reference(
        src: &str,
        base_spans: &[HighlightSpan],
        facts: &SemanticFacts,
    ) {
        let mut got = base_spans.to_vec();
        let mut expected = base_spans.to_vec();
        decorate_tier1(src, &mut got, facts);
        decorate_tier1_reference(src, &mut expected, facts);
        assert_eq!(got, expected);
    }

    #[test]
    fn decorate_tier1_empty_facts_matches_reference() {
        let src = "fn f(in x: u32) -> u32 { x }\n";
        let spans = highlight_tier0(src).expect("tier0");
        assert_decorate_matches_reference(src, &spans, &SemanticFacts::default());
    }

    #[test]
    fn decorate_tier1_all_passes_match_reference() {
        // Synthetic contiguous spans covering every pass and edge case:
        //  0: "IO" (TypeNominal -> EffectLinear -> overridden by duplicate EffectAbortable)
        //  1: " "  (Whitespace -> skipped by hover)
        //  2: "Net" (EffectAbortable -> EffectLinear)
        //  3: "//c" (CommentTrivia -> skipped by hover)
        //  4: "leaf" (FunctionIdent -> FieldLeafMut + MUTATED_LEAF flag)
        //  5: "ro" (FunctionIdent -> FieldLeafRead, flags preserved)
        //  6: "tok" (FunctionIdent -> LinearBinding mint, live)
        //  7: "tok" (FunctionIdent -> LinearBinding occ, discharged before last occ)
        //  8: "tok" (FunctionIdent -> LinearBinding occ after discharge, not live)
        let src = "IO Net//cleafrotoktoktok";
        let mut leaf_span = HighlightSpan::new(9, 13, C::FunctionIdent);
        leaf_span.flags = flags::RECOVERED;
        let spans = vec![
            HighlightSpan::new(0, 2, C::TypeNominal),
            HighlightSpan::new(2, 3, C::Whitespace),
            HighlightSpan::new(3, 6, C::EffectAbortable),
            HighlightSpan::new(6, 9, C::CommentTrivia),
            leaf_span,
            HighlightSpan::new(13, 15, C::FunctionIdent),
            HighlightSpan::new(15, 18, C::FunctionIdent),
            HighlightSpan::new(18, 21, C::FunctionIdent),
            HighlightSpan::new(21, 24, C::FunctionIdent),
        ];
        let facts = SemanticFacts {
            hovers: vec![
                HoverEntry {
                    span: 0..24,
                    text: "broad".into(),
                },
                HoverEntry {
                    span: 3..15,
                    text: "narrow".into(),
                },
                HoverEntry {
                    span: 1..4, // partial overlap: only no exact span inside
                    text: "partial".into(),
                },
            ],
            effects: vec![
                EffectFact {
                    name: "IO".into(),
                    linear: true,
                },
                EffectFact {
                    name: "IO".into(),
                    linear: false, // duplicate: last entry wins
                },
                EffectFact {
                    name: "Net".into(),
                    linear: true,
                },
            ],
            field_leaves: vec![
                FieldLeafFact {
                    span: 9..13,
                    mutated: true,
                },
                FieldLeafFact {
                    span: 13..15,
                    mutated: false,
                },
                FieldLeafFact {
                    span: 0..1, // unmatched range: ignored
                    mutated: true,
                },
            ],
            linear_bindings: vec![LinearBindingFact {
                name: "tok".into(),
                mint: 15..18,
                occurrences: vec![21..24, 18..21], // out of order
                discharge: Some(18..21),
                hover: Some(1),
            }],
        };
        assert_decorate_matches_reference(src, &spans, &facts);

        // Also test mint-only, no-discharge (max_occ wins), and out-of-range hover.
        let facts2 = SemanticFacts {
            hovers: vec![HoverEntry {
                span: 15..18,
                text: "h0".into(),
            }],
            effects: vec![],
            field_leaves: vec![],
            linear_bindings: vec![
                LinearBindingFact {
                    name: "tok".into(),
                    mint: 15..18,
                    occurrences: vec![],
                    discharge: None,
                    hover: Some(99), // out of range: ignored
                },
                LinearBindingFact {
                    name: "tok".into(),
                    mint: 18..21,
                    occurrences: vec![Range { start: 21, end: 24 }],
                    discharge: None,
                    hover: None,
                },
            ],
        };
        assert_decorate_matches_reference(src, &spans, &facts2);
    }

    #[test]
    fn highlight_tier1_matches_reference_on_vesper_snippet() {
        let src =
            "fn demo(sink tok: Handle, inout leaf: u32) eff [IO] {\n    leaf = 1;\n    tok\n}\n";
        let tok_mint = src.find("tok").expect("mint");
        let tok_use = src.rfind("tok").expect("use");
        let leaf_def = src.find("leaf").expect("leaf def");
        let leaf_mut = src.rfind("leaf").expect("leaf mut");
        let io_pos = src.find("IO").expect("IO");
        let facts = SemanticFacts {
            linear_bindings: vec![LinearBindingFact {
                name: "tok".into(),
                mint: tok_mint..(tok_mint + 3),
                occurrences: vec![Range {
                    start: tok_use,
                    end: tok_use + 3,
                }],
                discharge: Some(tok_use..(tok_use + 3)),
                hover: Some(0),
            }],
            field_leaves: vec![
                FieldLeafFact {
                    span: leaf_def..(leaf_def + 4),
                    mutated: false,
                },
                FieldLeafFact {
                    span: leaf_mut..(leaf_mut + 4),
                    mutated: true,
                },
            ],
            effects: vec![EffectFact {
                name: "IO".into(),
                linear: true,
            }],
            hovers: vec![HoverEntry {
                span: io_pos..(io_pos + 2),
                text: "linear effect IO".into(),
            }],
        };
        let got = highlight_tier1(src, &facts).expect("tier1");
        let mut expected_spans = highlight_tier0(src).expect("tier0");
        decorate_tier1_reference(src, &mut expected_spans, &facts);
        assert_eq!(got.spans, expected_spans);
        assert_eq!(got.tier, Tier::Semantic1);
        assert!(got.fallback.is_none());
    }
}
