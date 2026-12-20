//! `vesper highlight --html`: semantic, accessible HTML styled only through
//! the `vesper-chroma.css` custom properties.
//!
//! Source text appears in document order, HTML-escaped and otherwise
//! unchanged, with carriage returns represented by character references
//! (`&#13;`) inside `.vc-cr` spans so HTML input newline normalization does
//! not turn them into line feeds while CSS collapses their glyph advance and
//! supplies a segment break (`\A`) for lone CRs. Line numbers are `vc-gutter`
//! elements marked `user-select: none` and `aria-hidden`. Clipboard newline
//! conventions depend on the browser and OS. Hover rows become `title`
//! attributes (not copied with a selection).
use crate::Highlight;
use crate::css::class_name;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HtmlOptions {
    /// `data-vesper-theme` on the block; `None` follows the page.
    pub theme: Option<&'static str>,
    pub line_numbers: bool,
}

impl Default for HtmlOptions {
    fn default() -> Self {
        Self {
            theme: None,
            line_numbers: true,
        }
    }
}

#[cfg(vesper_port)]
const HTML_ESCAPE_MAX_FACTOR: usize = 6;

/// Appends `text` HTML-escaped (`&`, `<`, `>`, `"`, and carriage return).
pub fn escape_into(text: &str, out: &mut String) {
    #[cfg(vesper_port)]
    {
        let src = text.as_bytes();
        let mut dst = vec![0u8; src.len() * HTML_ESCAPE_MAX_FACTOR];
        let n = crate::port::html_escape(src, &mut dst) as usize;
        dst.truncate(n);
        out.push_str(std::str::from_utf8(&dst).expect("valid utf-8 after HTML escaping"));
    }
    #[cfg(not(vesper_port))]
    escape_into_reference(text, out);
}

#[cfg(any(not(vesper_port), test))]
fn escape_into_reference(text: &str, out: &mut String) {
    let mut last = 0;
    for (i, b) in text.bytes().enumerate() {
        let rep = match b {
            b'&' => "&amp;",
            b'<' => "&lt;",
            b'>' => "&gt;",
            b'"' => "&quot;",
            b'\r' => "&#13;",
            _ => continue,
        };
        out.push_str(&text[last..i]);
        out.push_str(rep);
        last = i + 1;
    }
    out.push_str(&text[last..]);
}

#[cfg(any(not(vesper_port), test))]
fn write_segment(segment: &str, terminator: Option<u8>, is_crlf: bool, out: &mut String) {
    if terminator == Some(b'\r') {
        escape_into(&segment[..segment.len() - 1], out);
        if is_crlf {
            out.push_str("<span class=\"vc-cr\">&#13;</span>");
        } else {
            out.push_str("<span class=\"vc-cr vc-cr-br\">&#13;</span>");
        }
    } else {
        escape_into(segment, out);
    }
}

/// Renders a `<pre class="vc">` block. `src` must be the text `h` was
/// computed from.
pub fn render(src: &str, h: &Highlight, opts: &HtmlOptions) -> String {
    #[cfg(vesper_port)]
    {
        const HTML_HEADER_BASE_BYTES: usize = 64;
        const HTML_ATTR_OVERHEAD_BYTES: usize = 32;
        const HTML_GUTTER_OVERHEAD_BYTES: usize = 64;
        const HTML_SPAN_TAG_BASE_BYTES: usize = 64;
        const HTML_CR_SPAN_MAX_BYTES: usize = 40;
        const HTML_ESCAPE_AMP_EXTRA: usize = 4;
        const HTML_ESCAPE_LT_GT_EXTRA: usize = 3;
        const HTML_ESCAPE_QUOTE_EXTRA: usize = 5;
        const HTML_NO_HOVER: u32 = u32::MAX;

        let lines = crate::port::html_count_lines(src.as_bytes()) as usize;
        let width = decimal_width(lines);
        let (has_theme, theme_bytes) = match opts.theme {
            Some(t) => (true, t.as_bytes()),
            None => (false, &[][..]),
        };

        let mut hover_texts = Vec::new();
        let mut hover_starts = Vec::with_capacity(h.hovers.len());
        let mut hover_ends = Vec::with_capacity(h.hovers.len());
        for row in &h.hovers {
            let start = hover_texts.len() as u32;
            hover_texts.extend_from_slice(row.text.as_bytes());
            let end = hover_texts.len() as u32;
            hover_starts.push(start);
            hover_ends.push(end);
        }

        let span_starts: Vec<u32> = h.spans.iter().map(|s| s.start as u32).collect();
        let span_ends: Vec<u32> = h.spans.iter().map(|s| s.end as u32).collect();
        let span_classes: Vec<u32> = h.spans.iter().map(|s| s.class as u32).collect();
        let span_live_linear: Vec<u8> =
            h.spans.iter().map(|s| u8::from(s.is_live_linear)).collect();
        let span_hovers: Vec<u32> = h
            .spans
            .iter()
            .map(|s| s.hover_sym_id.unwrap_or(HTML_NO_HOVER))
            .collect();

        let gutter_cap = if opts.line_numbers {
            lines.saturating_mul(HTML_GUTTER_OVERHEAD_BYTES + width)
        } else {
            0
        };
        let mut cap = HTML_HEADER_BASE_BYTES
            + HTML_ATTR_OVERHEAD_BYTES
            + theme_bytes.len() * HTML_ESCAPE_MAX_FACTOR
            + gutter_cap;
        for sp in &h.spans {
            let text = &src.as_bytes()[sp.start..sp.end];
            let mut cr_count = 0usize;
            let mut lf_count = 0usize;
            let mut escape_extra = 0usize;
            for &b in text {
                match b {
                    b'\r' => cr_count += 1,
                    b'\n' => lf_count += 1,
                    b'&' => escape_extra += HTML_ESCAPE_AMP_EXTRA,
                    b'<' | b'>' => escape_extra += HTML_ESCAPE_LT_GT_EXTRA,
                    b'"' => escape_extra += HTML_ESCAPE_QUOTE_EXTRA,
                    _ => {}
                }
            }
            let span_cap = if class_name(sp.class).is_some() {
                let hover_len = sp
                    .hover_sym_id
                    .and_then(|id| h.hovers.get(id as usize))
                    .map_or(0, |r| r.text.len());
                let open_cap = HTML_SPAN_TAG_BASE_BYTES + hover_len * HTML_ESCAPE_MAX_FACTOR;
                cr_count
                    .saturating_add(lf_count)
                    .saturating_add(1)
                    .saturating_mul(open_cap)
            } else {
                0
            };
            cap = cap
                .saturating_add(text.len())
                .saturating_add(escape_extra)
                .saturating_add(cr_count.saturating_mul(HTML_CR_SPAN_MAX_BYTES))
                .saturating_add(span_cap);
        }
        let mut dst = vec![0u8; cap];
        let n = crate::port::html_render(
            src.as_bytes(),
            has_theme,
            theme_bytes,
            match h.tier {
                crate::Tier::Lossless0 => 0,
                crate::Tier::Semantic1 => 1,
            },
            opts.line_numbers,
            &span_starts,
            &span_ends,
            &span_classes,
            &span_live_linear,
            &span_hovers,
            &hover_texts,
            &hover_starts,
            &hover_ends,
            &mut dst,
        ) as usize;
        dst.truncate(n);
        dst.shrink_to_fit();
        String::from_utf8(dst).expect("valid utf-8 after HTML rendering")
    }
    #[cfg(not(vesper_port))]
    {
        render_reference(src, h, opts)
    }
}

#[cfg(any(not(vesper_port), test))]
fn render_reference(src: &str, h: &Highlight, opts: &HtmlOptions) -> String {
    #[cfg(vesper_port)]
    let lines = crate::port::html_count_lines(src.as_bytes()) as usize;
    #[cfg(not(vesper_port))]
    let lines = {
        let mut lines = 1usize;
        let mut previous_cr = false;
        for byte in src.bytes() {
            if byte == b'\r' || (byte == b'\n' && !previous_cr) {
                lines += 1;
            }
            previous_cr = byte == b'\r';
        }
        lines
    };
    let width = decimal_width(lines);
    let mut out = String::with_capacity(src.len() * 4 + 64);
    out.push_str("<pre class=\"vc\"");
    if let Some(theme) = opts.theme {
        out.push_str(" data-vesper-theme=\"");
        escape_into(theme, &mut out);
        out.push('"');
    }
    out.push_str(match h.tier {
        crate::Tier::Lossless0 => " data-vc-tier=\"0\"",
        crate::Tier::Semantic1 => " data-vc-tier=\"1\"",
    });
    out.push_str("><code>");
    let mut line = 1usize;
    let gutter = |line: usize, out: &mut String| {
        if opts.line_numbers {
            out.push_str("<span class=\"vc-gutter\" aria-hidden=\"true\">");
            let n = line.to_string();
            for _ in n.len()..width {
                out.push(' ');
            }
            out.push_str(&n);
            out.push_str(" </span>");
        }
    };
    if !src.is_empty() {
        gutter(line, &mut out);
    }
    for sp in &h.spans {
        let text = &src[sp.start..sp.end];
        let open = class_name(sp.class).map(|class| {
            let mut tag = String::from("<span class=\"");
            tag.push_str(class);
            if sp.is_live_linear {
                tag.push_str(" vc-lin-live");
            }
            tag.push('"');
            if let Some(row) = sp.hover_sym_id.and_then(|id| h.hovers.get(id as usize)) {
                tag.push_str(" title=\"");
                escape_into(&row.text, &mut tag);
                tag.push('"');
            }
            tag.push('>');
            tag
        });
        let mut rest = text;
        let mut offset = sp.start;
        while !rest.is_empty() {
            let (segment, terminator) = match find_line_break(rest) {
                Some(i) => (&rest[..=i], Some(rest.as_bytes()[i])),
                None => (rest, None),
            };
            rest = &rest[segment.len()..];
            offset += segment.len();
            // A CRLF is one terminator even when the two bytes belong to
            // different highlight spans. Defer its gutter until after LF, and
            // only emit a visual line break for a lone CR.
            let is_crlf = is_crlf_terminator(terminator, src.as_bytes().get(offset).copied());
            if let Some(open) = &open {
                out.push_str(open);
                write_segment(segment, terminator, is_crlf, &mut out);
                out.push_str("</span>");
            } else {
                write_segment(segment, terminator, is_crlf, &mut out);
            }
            let line_end = is_line_end(terminator, is_crlf);
            if line_end {
                line += 1;
                if offset < src.len() {
                    gutter(line, &mut out);
                }
            }
        }
    }
    out.push_str("</code></pre>\n");
    out
}

fn decimal_width(n: usize) -> usize {
    #[cfg(vesper_port)]
    {
        crate::port::html_decimal_width(n as u64) as usize
    }
    #[cfg(not(vesper_port))]
    {
        decimal_width_reference(n)
    }
}

#[cfg(any(not(vesper_port), test))]
fn decimal_width_reference(n: usize) -> usize {
    n.to_string().len()
}

#[cfg(any(not(vesper_port), test))]
fn find_line_break(text: &str) -> Option<usize> {
    #[cfg(vesper_port)]
    {
        let idx = crate::port::html_find_line_break(text.as_bytes());
        if idx == u64::MAX {
            None
        } else {
            Some(idx as usize)
        }
    }
    #[cfg(not(vesper_port))]
    {
        find_line_break_reference(text)
    }
}

#[cfg(any(not(vesper_port), test))]
fn find_line_break_reference(text: &str) -> Option<usize> {
    text.find(['\r', '\n'])
}

#[cfg(any(not(vesper_port), test))]
fn is_line_end(terminator: Option<u8>, is_crlf: bool) -> bool {
    #[cfg(vesper_port)]
    {
        crate::port::html_is_line_end(terminator.is_some(), terminator.unwrap_or(0), is_crlf)
    }
    #[cfg(not(vesper_port))]
    {
        is_line_end_reference(terminator, is_crlf)
    }
}

#[cfg(any(not(vesper_port), test))]
fn is_line_end_reference(terminator: Option<u8>, is_crlf: bool) -> bool {
    match terminator {
        Some(b'\n') => true,
        Some(b'\r') => !is_crlf,
        _ => false,
    }
}

#[cfg(any(not(vesper_port), test))]
fn is_crlf_terminator(terminator: Option<u8>, next_byte: Option<u8>) -> bool {
    #[cfg(vesper_port)]
    {
        crate::port::html_is_crlf(
            terminator.is_some(),
            terminator.unwrap_or(0),
            next_byte.is_some(),
            next_byte.unwrap_or(0),
        )
    }
    #[cfg(not(vesper_port))]
    {
        is_crlf_terminator_reference(terminator, next_byte)
    }
}

#[cfg(any(not(vesper_port), test))]
fn is_crlf_terminator_reference(terminator: Option<u8>, next_byte: Option<u8>) -> bool {
    terminator == Some(b'\r') && next_byte == Some(b'\n')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_escape_matches_reference() {
        let cases = [
            "",
            "plain text",
            "<span class=\"x\">&amp;\r\n</span>",
            "&<>\"\r",
            "café € 😀",
        ];
        for s in cases {
            let mut got = String::new();
            escape_into(s, &mut got);
            let mut want = String::new();
            escape_into_reference(s, &mut want);
            assert_eq!(got, want, "mismatch for {s:?}");
        }
    }

    #[test]
    fn decimal_width_matches_reference() {
        for n in [0, 1, 9, 10, 99, 100, 999, 1000, 123_456] {
            assert_eq!(decimal_width(n), decimal_width_reference(n));
        }
    }

    #[test]
    fn find_line_break_matches_reference() {
        for s in ["", "abc", "a\nb", "a\r\nb", "a\rb", "\n", "\r", "café\n€"] {
            assert_eq!(find_line_break(s), find_line_break_reference(s));
        }
    }

    #[test]
    fn is_line_end_matches_reference() {
        for term in [None, Some(b'\n'), Some(b'\r'), Some(b'a')] {
            for is_crlf in [false, true] {
                assert_eq!(
                    is_line_end(term, is_crlf),
                    is_line_end_reference(term, is_crlf)
                );
            }
        }
    }

    #[test]
    fn is_crlf_terminator_matches_reference() {
        for term in [None, Some(b'\r'), Some(b'\n')] {
            for next in [None, Some(b'\n'), Some(b'\r'), Some(b'x')] {
                assert_eq!(
                    is_crlf_terminator(term, next),
                    is_crlf_terminator_reference(term, next)
                );
            }
        }
    }

    #[test]
    fn html_render_matches_reference() {
        let src = "fn main(sink x: u64) -> u64 eff [Fail] {\nlet s = \"<a&b>\";\r\n// lone cr\rlet y = x;\n}\n";
        let mut facts = crate::SemanticFacts::default();
        facts.effects.push(crate::EffectFact {
            name: "Fail".into(),
            linear: false,
        });
        let mut h = crate::highlight_tier1(src, &facts).unwrap();
        h.hovers.push(crate::HoverEntry {
            span: 0..2,
            text: "fn <T> \"a&b\"".into(),
        });
        if let Some(sp) = h
            .spans
            .iter_mut()
            .find(|s| s.class == crate::VesperTokenClass::KeywordControl)
        {
            sp.hover_sym_id = Some(0);
        }
        if let Some(sp) = h
            .spans
            .iter_mut()
            .find(|s| s.class == crate::VesperTokenClass::PassModeSink)
        {
            sp.is_live_linear = true;
        }
        let h_empty = Highlight {
            spans: vec![crate::HighlightSpan::new(
                0,
                0,
                crate::VesperTokenClass::Whitespace,
            )],
            hovers: vec![],
            tier: crate::Tier::Lossless0,
            fallback: None,
        };
        let split_src = "\r\n";
        let h_split = Highlight {
            spans: vec![
                crate::HighlightSpan::new(0, 1, crate::VesperTokenClass::CommentTrivia),
                crate::HighlightSpan::new(1, 2, crate::VesperTokenClass::Whitespace),
            ],
            hovers: vec![],
            tier: crate::Tier::Semantic1,
            fallback: None,
        };
        let multi = "a\n".repeat(12);
        let h_multi =
            crate::facts::tier0_fallback(&multi, crate::FallbackReason::NotRequested).unwrap();
        for theme in [None, Some("dusk"), Some("a\"b&<c>")] {
            for line_numbers in [false, true] {
                let opts = HtmlOptions {
                    theme,
                    line_numbers,
                };
                assert_eq!(render(src, &h, &opts), render_reference(src, &h, &opts));
                assert_eq!(
                    render("", &h_empty, &opts),
                    render_reference("", &h_empty, &opts)
                );
                assert_eq!(
                    render(split_src, &h_split, &opts),
                    render_reference(split_src, &h_split, &opts)
                );
                assert_eq!(
                    render(&multi, &h_multi, &opts),
                    render_reference(&multi, &h_multi, &opts)
                );
            }
        }
    }

    #[test]
    fn html_render_newline_heavy_unstyled_does_not_overallocate() {
        let src = "\n".repeat(10_000);
        let h = Highlight {
            spans: vec![crate::HighlightSpan::new(
                0,
                src.len(),
                crate::VesperTokenClass::Whitespace,
            )],
            hovers: vec![],
            tier: crate::Tier::Lossless0,
            fallback: None,
        };
        let opts = HtmlOptions {
            theme: None,
            line_numbers: false,
        };
        let out = render(&src, &h, &opts);
        assert_eq!(out, render_reference(&src, &h, &opts));
        assert!(
            out.capacity() <= out.len() * 4 + 256,
            "unexpected excess capacity: len={}, cap={}",
            out.len(),
            out.capacity()
        );
    }
}
