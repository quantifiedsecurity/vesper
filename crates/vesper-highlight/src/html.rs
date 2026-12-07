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
use crate::{Highlight, css::class_name};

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
}
