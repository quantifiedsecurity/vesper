//! `vesper highlight --json`: the wire records as JSON (schema
//! `vesper.chroma.spans/1`), plus the hover table and the records' bytes in
//! hexadecimal, so a reader can check the 16-byte encoding directly.
use crate::{ChromaError, Highlight, Tier, wire};
#[cfg(any(not(vesper_port), test))]
use std::fmt::Write as _;

pub const SCHEMA: &str = "vesper.chroma.spans/1";

#[cfg(vesper_port)]
const JSON_ESCAPE_MAX_FACTOR: usize = 6;
#[cfg(vesper_port)]
const JSON_ESCAPE_QUOTES: usize = 2;

/// Appends `s` as a JSON string literal.
pub fn string_into(s: &str, out: &mut String) {
    #[cfg(vesper_port)]
    {
        let src = s.as_bytes();
        let mut dst = vec![0u8; src.len() * JSON_ESCAPE_MAX_FACTOR + JSON_ESCAPE_QUOTES];
        let n = crate::port::json_string_escape(src, &mut dst) as usize;
        dst.truncate(n);
        out.push_str(std::str::from_utf8(&dst).expect("valid utf-8 after JSON string escaping"));
    }
    #[cfg(not(vesper_port))]
    string_into_reference(s, out);
}

#[cfg(any(not(vesper_port), test))]
fn string_into_reference(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

pub fn render(h: &Highlight, theme: &str) -> Result<String, ChromaError> {
    #[cfg(vesper_port)]
    {
        const JSON_HEADER_SLACK: usize = 256;
        const JSON_SPAN_MAX_BYTES: usize = 192;
        const JSON_HOVER_OVERHEAD: usize = 64;
        let mut span_starts = Vec::with_capacity(h.spans.len());
        let mut span_lens = Vec::with_capacity(h.spans.len());
        let mut span_meta = Vec::with_capacity(h.spans.len());
        let mut span_hovers = Vec::with_capacity(h.spans.len());
        for sp in &h.spans {
            let w = wire::ChromaTokenSpanWire::from_span(sp)?;
            span_starts.push(w.byte_start);
            span_lens.push(w.byte_len);
            span_meta.push(u32::from(w.token_class) | (u32::from(w.semantic_flags) << 16));
            span_hovers.push(w.hover_sym_id);
        }
        let mut hover_starts = Vec::with_capacity(h.hovers.len());
        let mut hover_ends = Vec::with_capacity(h.hovers.len());
        let mut hover_texts = Vec::new();
        let mut hover_text_starts = Vec::with_capacity(h.hovers.len());
        let mut hover_text_ends = Vec::with_capacity(h.hovers.len());
        for row in &h.hovers {
            hover_starts.push(row.span.start as u64);
            hover_ends.push(row.span.end as u64);
            let t_start = hover_texts.len() as u32;
            hover_texts.extend_from_slice(row.text.as_bytes());
            let t_end = hover_texts.len() as u32;
            hover_text_starts.push(t_start);
            hover_text_ends.push(t_end);
        }
        let (has_fallback, fb_kind, fb_code, fb_has_msg, fb_msg, fb_has_span, fb_start, fb_end) =
            match &h.fallback {
                None => (false, &b""[..], &b""[..], false, &b""[..], false, 0, 0),
                Some(reason) => match reason {
                    crate::FallbackReason::Syntax { message, span, .. }
                    | crate::FallbackReason::Check { message, span, .. } => (
                        true,
                        reason.kind().as_bytes(),
                        reason.code().as_bytes(),
                        true,
                        message.as_bytes(),
                        true,
                        span.start as u64,
                        span.end as u64,
                    ),
                    crate::FallbackReason::Budget { message } => (
                        true,
                        reason.kind().as_bytes(),
                        reason.code().as_bytes(),
                        true,
                        message.as_bytes(),
                        false,
                        0,
                        0,
                    ),
                    crate::FallbackReason::NotRequested => (
                        true,
                        reason.kind().as_bytes(),
                        reason.code().as_bytes(),
                        false,
                        &b""[..],
                        false,
                        0,
                        0,
                    ),
                },
            };
        let tier = match h.tier {
            Tier::Lossless0 => 0u8,
            Tier::Semantic1 => 1u8,
        };
        let cap = JSON_HEADER_SLACK
            + (theme.len() + fb_kind.len() + fb_code.len() + fb_msg.len() + hover_texts.len())
                * JSON_ESCAPE_MAX_FACTOR
            + h.spans.len() * JSON_SPAN_MAX_BYTES
            + h.hovers.len() * JSON_HOVER_OVERHEAD;
        let mut dst = vec![0u8; cap];
        let n = crate::port::json_render(
            theme.as_bytes(),
            tier,
            has_fallback,
            fb_kind,
            fb_code,
            fb_has_msg,
            fb_msg,
            fb_has_span,
            fb_start,
            fb_end,
            &span_starts,
            &span_lens,
            &span_meta,
            &span_hovers,
            &hover_starts,
            &hover_ends,
            &hover_texts,
            &hover_text_starts,
            &hover_text_ends,
            &mut dst,
        ) as usize;
        dst.truncate(n);
        Ok(String::from_utf8(dst).expect("valid utf-8 after JSON rendering"))
    }
    #[cfg(not(vesper_port))]
    render_reference(h, theme)
}

#[cfg(any(not(vesper_port), test))]
fn render_reference(h: &Highlight, theme: &str) -> Result<String, ChromaError> {
    let bytes = wire::encode(&h.spans)?;
    let mut out = String::with_capacity(h.spans.len() * 110 + bytes.len() * 2 + 128);
    out.push_str("{\"schema\":");
    string_into(SCHEMA, &mut out);
    out.push_str(",\"theme\":");
    string_into(theme, &mut out);
    let _ = write!(
        out,
        ",\"tier\":{}",
        match h.tier {
            Tier::Lossless0 => 0,
            Tier::Semantic1 => 1,
        }
    );
    out.push_str(",\"fallback\":");
    match &h.fallback {
        None => out.push_str("null"),
        Some(reason) => {
            out.push_str("{\"kind\":");
            string_into(reason.kind(), &mut out);
            out.push_str(",\"code\":");
            string_into(reason.code(), &mut out);
            if let crate::FallbackReason::Syntax { message, span, .. }
            | crate::FallbackReason::Check { message, span, .. } = reason
            {
                out.push_str(",\"message\":");
                string_into(message, &mut out);
                let _ = write!(out, ",\"start\":{},\"end\":{}", span.start, span.end);
            }
            if let crate::FallbackReason::Budget { message } = reason {
                out.push_str(",\"message\":");
                string_into(message, &mut out);
            }
            out.push('}');
        }
    }
    out.push_str(",\"spans\":[");
    let (records, _) = bytes.as_chunks::<{ wire::RECORD_BYTES }>();
    for (i, rec) in records.iter().enumerate() {
        let w = wire::ChromaTokenSpanWire::from_bytes(rec);
        if i > 0 {
            out.push(',');
        }
        let _ = write!(
            out,
            "{{\"byte_start\":{},\"byte_len\":{},\"token_class\":{},\"class\":\"{}\",\"semantic_flags\":{},\"hover_sym_id\":",
            w.byte_start,
            w.byte_len,
            w.token_class,
            h.spans[i].class.name(),
            w.semantic_flags
        );
        if w.hover_sym_id == wire::NO_HOVER {
            out.push_str("null}");
        } else {
            let _ = write!(out, "{}}}", w.hover_sym_id);
        }
    }
    out.push_str("],\"hovers\":[");
    for (i, row) in h.hovers.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let _ = write!(
            out,
            "{{\"start\":{},\"end\":{},\"text\":",
            row.span.start, row.span.end
        );
        string_into(&row.text, &mut out);
        out.push('}');
    }
    out.push_str("],\"wire_hex\":\"");
    hex_bytes_into(&bytes, &mut out);
    out.push_str("\"}\n");
    Ok(out)
}

#[cfg(any(not(vesper_port), test))]
fn hex_bytes_into(bytes: &[u8], out: &mut String) {
    #[cfg(vesper_port)]
    {
        const HEX_BYTES_PER_BYTE: usize = 2;
        let mut dst = vec![0u8; bytes.len() * HEX_BYTES_PER_BYTE];
        let n = crate::port::json_hex_bytes(bytes, &mut dst) as usize;
        dst.truncate(n);
        out.push_str(std::str::from_utf8(&dst).expect("ascii hex"));
    }
    #[cfg(not(vesper_port))]
    hex_bytes_into_reference(bytes, out);
}

#[cfg(any(not(vesper_port), test))]
fn hex_bytes_into_reference(bytes: &[u8], out: &mut String) {
    for b in bytes {
        let _ = write!(out, "{b:02x}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_string_escape_matches_reference() {
        let cases = [
            "",
            "plain ascii 123",
            "\"quotes\" and \\backslashes\\",
            "line1\nline2\r\n\ttab",
            "\x00\x01\x08\x0b\x0c\x1f",
            "unicode: café € 😀 \u{7f}",
        ];
        for s in cases {
            let mut got = String::new();
            string_into(s, &mut got);
            let mut want = String::new();
            string_into_reference(s, &mut want);
            assert_eq!(got, want, "mismatch for {s:?}");
        }
    }

    #[test]
    fn json_hex_bytes_matches_reference() {
        let cases: [&[u8]; 4] = [
            b"",
            b"\x00",
            b"\x01\x23\x45\x67\x89\xab\xcd\xef\xff",
            b"abc",
        ];
        for bytes in cases {
            let mut got = String::new();
            hex_bytes_into(bytes, &mut got);
            let mut want = String::new();
            hex_bytes_into_reference(bytes, &mut want);
            assert_eq!(got, want);
        }
    }

    #[test]
    fn json_render_matches_reference() {
        use crate::{FallbackReason, HighlightSpan, HoverEntry, VesperTokenClass, flags};
        let spans = vec![
            HighlightSpan {
                start: 0,
                end: 2,
                class: VesperTokenClass::KeywordControl,
                is_live_linear: false,
                flags: 0,
                hover_sym_id: None,
            },
            HighlightSpan {
                start: 2,
                end: 3,
                class: VesperTokenClass::Whitespace,
                is_live_linear: false,
                flags: 0,
                hover_sym_id: None,
            },
            HighlightSpan {
                start: 3,
                end: 7,
                class: VesperTokenClass::LinearBinding,
                is_live_linear: true,
                flags: flags::LINEAR_UNDERLINE,
                hover_sym_id: Some(0),
            },
            HighlightSpan {
                start: 7,
                end: 11,
                class: VesperTokenClass::EffectAbortable,
                is_live_linear: false,
                flags: flags::LIGATURE,
                hover_sym_id: Some(1),
            },
        ];
        let hovers = vec![
            HoverEntry {
                span: 3..7,
                text: "linear \"x\": u64\n".into(),
            },
            HoverEntry {
                span: 7..11,
                text: "effect \x08\tFail".into(),
            },
        ];
        let cases = [
            Highlight {
                spans: spans.clone(),
                hovers: hovers.clone(),
                tier: Tier::Semantic1,
                fallback: None,
            },
            Highlight {
                spans: spans.clone(),
                hovers: vec![],
                tier: Tier::Lossless0,
                fallback: Some(FallbackReason::Syntax {
                    code: "E0101".into(),
                    message: "bad \"token\"\n".into(),
                    span: 1..4,
                }),
            },
            Highlight {
                spans: vec![],
                hovers: vec![],
                tier: Tier::Lossless0,
                fallback: Some(FallbackReason::Budget {
                    message: "budget exceeded".into(),
                }),
            },
            Highlight {
                spans,
                hovers,
                tier: Tier::Lossless0,
                fallback: Some(FallbackReason::NotRequested),
            },
        ];
        for h in &cases {
            let got = render(h, "vesper-\"dusk\"").unwrap();
            let want = render_reference(h, "vesper-\"dusk\"").unwrap();
            assert_eq!(got, want);
        }
    }
}
