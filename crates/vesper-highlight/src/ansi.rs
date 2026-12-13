//! `vesper highlight --ansi`: 24-bit SGR colours for terminals.
//!
//! Every span is wrapped in `ESC[38;2;R;G;Bm ... ESC[0m` (plus `ESC[4m` for a
//! live linear obligation, `ESC[3m` for an abortable effect); whitespace is
//! emitted bare. Removing the escape sequences gives the source unchanged.
use crate::{ChromaPalette, Highlight};
#[cfg(any(not(vesper_port), test))]
use crate::{VesperTokenClass, color::hex_channels};

pub fn render(src: &str, h: &Highlight, palette: &ChromaPalette) -> String {
    #[cfg(vesper_port)]
    {
        const ANSI_MAX_PER_SPAN_BYTES: usize = 36;
        let starts: Vec<u32> = h.spans.iter().map(|s| s.start as u32).collect();
        let ends: Vec<u32> = h.spans.iter().map(|s| s.end as u32).collect();
        let classes: Vec<u32> = h.spans.iter().map(|s| s.class as u32).collect();
        let live_linear: Vec<u8> = h.spans.iter().map(|s| u8::from(s.is_live_linear)).collect();
        let rgb_hexes: Vec<u32> = h
            .spans
            .iter()
            .map(|s| palette.swatch_for(s.class).srgb_hex)
            .collect();
        let mut dst = vec![0u8; src.len() + h.spans.len() * ANSI_MAX_PER_SPAN_BYTES];
        let n = crate::port::ansi_render(
            src.as_bytes(),
            &starts,
            &ends,
            &classes,
            &live_linear,
            &rgb_hexes,
            &mut dst,
        ) as usize;
        dst.truncate(n);
        String::from_utf8(dst).expect("valid utf-8 after ANSI rendering")
    }
    #[cfg(not(vesper_port))]
    {
        render_reference(src, h, palette)
    }
}

#[cfg(any(not(vesper_port), test))]
fn render_reference(src: &str, h: &Highlight, palette: &ChromaPalette) -> String {
    let mut out = String::with_capacity(src.len() * 3);
    for sp in &h.spans {
        let text = &src[sp.start..sp.end];
        if sp.class == VesperTokenClass::Whitespace {
            out.push_str(text);
            continue;
        }
        let [r, g, b] = hex_channels(palette.swatch_for(sp.class).srgb_hex);
        out.push_str(&format!("\x1b[38;2;{r};{g};{b}m"));
        if sp.is_live_linear {
            out.push_str("\x1b[4m");
        }
        if sp.class == VesperTokenClass::EffectAbortable {
            out.push_str("\x1b[3m");
        }
        out.push_str(text);
        out.push_str("\x1b[0m");
    }
    out
}

/// Removes the SGR sequences [`render`] writes (`ESC [ ... m`).
pub fn strip(ansi: &str) -> String {
    #[cfg(vesper_port)]
    {
        let src = ansi.as_bytes();
        let mut dst = vec![0u8; src.len()];
        let n = crate::port::ansi_strip(src, &mut dst) as usize;
        dst.truncate(n);
        String::from_utf8(dst).expect("valid utf-8 after stripping ASCII SGR")
    }
    #[cfg(not(vesper_port))]
    {
        let mut out = String::with_capacity(ansi.len());
        let mut chars = ansi.chars();
        while let Some(c) = chars.next() {
            if c == '\x1b' {
                for d in chars.by_ref() {
                    if d == 'm' {
                        break;
                    }
                }
            } else {
                out.push(c);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{HighlightSpan, SemanticFacts, highlight_tier1};

    #[test]
    fn ansi_render_matches_reference() {
        let src = "fn main(sink x: u64) -> u64 eff [Fail] { let y = x; y }\n";
        let mut facts = SemanticFacts::default();
        facts.effects.push(crate::EffectFact {
            name: "Fail".into(),
            linear: false,
        });
        let mut h = highlight_tier1(src, &facts).unwrap();
        if let Some(sp) = h
            .spans
            .iter_mut()
            .find(|s| s.class == VesperTokenClass::PassModeSink)
        {
            sp.is_live_linear = true;
        }
        let h_empty = Highlight {
            spans: vec![HighlightSpan::new(0, 0, VesperTokenClass::Whitespace)],
            hovers: vec![],
            tier: crate::Tier::Lossless0,
            fallback: None,
        };
        for palette in [ChromaPalette::vesper_dusk(), ChromaPalette::vesper_dawn()] {
            assert_eq!(
                render(src, &h, &palette),
                render_reference(src, &h, &palette)
            );
            assert_eq!(
                render("", &h_empty, &palette),
                render_reference("", &h_empty, &palette)
            );
        }
    }
}
