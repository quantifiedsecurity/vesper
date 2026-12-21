//! `vesper-chroma.css` (§43.3): both themes as CSS custom properties.
//!
//! Dusk is the default (`:root`) and `[data-vesper-theme=dusk]`; Dawn is
//! `[data-vesper-theme=dawn]` and, without JavaScript, the default under
//! `prefers-color-scheme: light` when no theme attribute is set. Colours are
//! the palettes' sRGB fallbacks, generated from [`ChromaPalette`].
use crate::{ChromaPalette, SwatchRole, VesperTokenClass};

/// The design's size target for the sheet, in bytes (1.2 KiB).
pub const TARGET_BYTES: usize = 1229;

#[cfg(vesper_port)]
const CLASS_NAMES: [&str; VesperTokenClass::ALL.len() - 1] = [
    "vc-k", "vc-m", "vc-i", "vc-io", "vc-s", "vc-l", "vc-fm", "vc-fr", "vc-el", "vc-ea", "vc-t",
    "vc-w", "vc-f", "vc-n", "vc-p", "vc-o", "vc-c",
];

/// The CSS class of a token class, or `None` for whitespace.
pub fn class_name(class: VesperTokenClass) -> Option<&'static str> {
    #[cfg(vesper_port)]
    {
        let id = crate::port::css_class_name_id(class as u16);
        if id == 0 {
            None
        } else {
            CLASS_NAMES.get(usize::from(id - 1)).copied()
        }
    }
    #[cfg(not(vesper_port))]
    {
        class_name_reference(class)
    }
}

#[cfg(any(not(vesper_port), test))]
fn class_name_reference(class: VesperTokenClass) -> Option<&'static str> {
    use VesperTokenClass as C;
    Some(match class {
        C::KeywordControl => "vc-k",
        C::ModalSpecifier => "vc-m",
        C::PassModeIn => "vc-i",
        C::PassModeInOut => "vc-io",
        C::PassModeSink => "vc-s",
        C::LinearBinding => "vc-l",
        C::FieldLeafMut => "vc-fm",
        C::FieldLeafRead => "vc-fr",
        C::EffectLinear => "vc-el",
        C::EffectAbortable => "vc-ea",
        C::TypeNominal => "vc-t",
        C::WireEndianScalar => "vc-w",
        C::FunctionIdent => "vc-f",
        C::LiteralScalar => "vc-n",
        C::DocProofAnchor => "vc-p",
        C::PunctLigature => "vc-o",
        C::CommentTrivia => "vc-c",
        C::Whitespace => return None,
    })
}

const ROLES: [SwatchRole; 8] = [
    SwatchRole::BgCard,
    SwatchRole::FgDefault,
    SwatchRole::LinearAmber,
    SwatchRole::InoutCyan,
    SwatchRole::EffectIris,
    SwatchRole::WireEmerald,
    SwatchRole::KeywordRose,
    SwatchRole::CommentSlate,
];

#[cfg(any(not(vesper_port), test))]
fn vars(p: &ChromaPalette, out: &mut String) {
    #[cfg(vesper_port)]
    {
        const CSS_VARS_BUF_LEN: usize = 256;
        let hexes = ROLES.map(|role| p.swatch(role).srgb_hex);
        let mut buf = [0u8; CSS_VARS_BUF_LEN];
        let n = crate::port::css_vars(&hexes, &mut buf) as usize;
        out.push_str(std::str::from_utf8(&buf[..n]).expect("ascii css vars"));
    }
    #[cfg(not(vesper_port))]
    {
        vars_reference(p, out);
    }
}

#[cfg(any(not(vesper_port), test))]
fn vars_reference(p: &ChromaPalette, out: &mut String) {
    for (i, role) in ROLES.iter().enumerate() {
        if i > 0 {
            out.push(';');
        }
        out.push_str(role.css_var());
        out.push_str(":#");
        out.push_str(&hex6(p.swatch(*role).srgb_hex));
    }
}

#[cfg(any(not(vesper_port), test))]
pub(crate) fn hex6(hex: u32) -> String {
    #[cfg(vesper_port)]
    {
        let mut buf = [0u8; 6];
        let ok = crate::port::css_hex6(hex, &mut buf);
        debug_assert!(ok);
        String::from_utf8(buf.to_vec()).expect("ascii hex")
    }
    #[cfg(not(vesper_port))]
    {
        const DIGITS: &[u8; 16] = b"0123456789abcdef";
        (0..6)
            .rev()
            .map(|i| DIGITS[((hex >> (i * 4)) & 0xF) as usize] as char)
            .collect()
    }
}

/// The complete stylesheet.
pub fn stylesheet() -> String {
    #[cfg(vesper_port)]
    {
        const STYLESHEET_BUF_LEN: usize = 2048;
        let (dusk, dawn) = (ChromaPalette::vesper_dusk(), ChromaPalette::vesper_dawn());
        let dusk_hexes = ROLES.map(|role| dusk.swatch(role).srgb_hex);
        let dawn_hexes = ROLES.map(|role| dawn.swatch(role).srgb_hex);
        let mut buf = [0u8; STYLESHEET_BUF_LEN];
        let n = crate::port::css_stylesheet(&dusk_hexes, &dawn_hexes, &mut buf) as usize;
        String::from_utf8(buf[..n].to_vec()).expect("ascii css stylesheet")
    }
    #[cfg(not(vesper_port))]
    {
        stylesheet_reference()
    }
}

#[cfg(any(not(vesper_port), test))]
fn stylesheet_reference() -> String {
    let (dusk, dawn) = (ChromaPalette::vesper_dusk(), ChromaPalette::vesper_dawn());
    let mut s = String::with_capacity(TARGET_BYTES);
    s.push_str(":root,[data-vesper-theme=dusk]{");
    vars(&dusk, &mut s);
    s.push_str("}[data-vesper-theme=dawn]{");
    vars(&dawn, &mut s);
    s.push_str("}@media(prefers-color-scheme:light){:root:not([data-vesper-theme]){");
    vars(&dawn, &mut s);
    s.push_str("}}");
    s.push_str(concat!(
        ".vc{white-space:pre;background:var(--vc-bg-card);color:var(--vc-fg-primary)}",
        ".vc-k{color:var(--vc-keyword)}",
        ".vc-m,.vc-s,.vc-l{color:var(--vc-linear)}",
        ".vc-io,.vc-fm{color:var(--vc-inout)}",
        ".vc-el,.vc-ea{color:var(--vc-effect)}",
        ".vc-ea{font-style:italic}",
        ".vc-w,.vc-p{color:var(--vc-wire-proof)}",
        ".vc-c,.vc-gutter{color:var(--vc-comment)}",
        ".vc-lin-live{text-decoration:underline wavy var(--vc-linear) 1.5px;text-underline-offset:4px}",
        ".vc-gutter,.vc-twoslash-pin{user-select:none}",
        ".vc-cr{font-size:0;line-height:0}",
        ".vc-cr-br::after{content:\"\\A\"}",
    ));
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vars_matches_reference() {
        for p in [ChromaPalette::vesper_dusk(), ChromaPalette::vesper_dawn()] {
            let mut got = String::new();
            let mut expected = String::new();
            vars(&p, &mut got);
            vars_reference(&p, &mut expected);
            assert_eq!(got, expected);
        }
    }

    #[test]
    fn stylesheet_matches_reference() {
        assert_eq!(stylesheet(), stylesheet_reference());
    }

    #[test]
    fn class_name_matches_reference() {
        for class in VesperTokenClass::ALL {
            assert_eq!(class_name(class), class_name_reference(class));
            #[cfg(vesper_port)]
            {
                const CLASS_BUF_LEN: usize = 16;
                let mut buf = [0u8; CLASS_BUF_LEN];
                let n = crate::port::css_class_name(class as u16, &mut buf) as usize;
                let got = if n == 0 {
                    None
                } else {
                    Some(std::str::from_utf8(&buf[..n]).expect("ascii class name"))
                };
                assert_eq!(got, class_name_reference(class));
            }
        }
        #[cfg(vesper_port)]
        {
            const CLASS_BUF_LEN: usize = 16;
            let invalid = VesperTokenClass::ALL.len() as u16;
            assert_eq!(crate::port::css_class_name_id(invalid), 0);
            let mut buf = [0u8; CLASS_BUF_LEN];
            assert_eq!(crate::port::css_class_name(invalid, &mut buf), 0);
            let mut tiny = [0u8; 1];
            assert_eq!(
                crate::port::css_class_name(VesperTokenClass::KeywordControl as u16, &mut tiny),
                0
            );
        }
    }
}
