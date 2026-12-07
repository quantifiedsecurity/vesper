//! A small lexer for the fragment's surface text, used by host-side source
//! fixtures and by quotation builders. It is not the Vesper lexer.
//!
//! Identifiers start with a letter, `_` or `@` and continue with letters,
//! digits, `_`, `-` or `/` (so `@vesper-wire/hash` is one segment). `::` is
//! one punctuation token; every other non-space character is a single-char
//! punctuation or delimiter token. Strings are `"..."` without escapes.

use crate::token::{Delim, GeneratedToken, TokenKind};

/// Lexes `src` into generated tokens (no scopes or origin).
pub fn lex_fragment(src: &str) -> Vec<GeneratedToken> {
    lex_generated(src)
}

#[cfg(vesper_port)]
pub(crate) fn lex_generated(src: &str) -> Vec<GeneratedToken> {
    if src.is_ascii() {
        crate::port::lex_ascii(src)
    } else {
        lex_generated_unicode(src)
    }
}

#[cfg(not(vesper_port))]
pub(crate) fn lex_generated(src: &str) -> Vec<GeneratedToken> {
    lex_generated_unicode(src)
}

fn lex_generated_unicode(src: &str) -> Vec<GeneratedToken> {
    let chars: Vec<char> = src.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        let start = i;
        let kind = if c.is_alphabetic() || c == '_' || c == '@' {
            i += 1;
            while i < chars.len()
                && (chars[i].is_alphanumeric() || matches!(chars[i], '_' | '-' | '/'))
            {
                i += 1;
            }
            TokenKind::Ident
        } else if c.is_ascii_digit() {
            while i < chars.len() && chars[i].is_ascii_digit() {
                i += 1;
            }
            TokenKind::Int
        } else if c == '"' {
            i += 1;
            while i < chars.len() && chars[i] != '"' {
                i += 1;
            }
            i = (i + 1).min(chars.len());
            TokenKind::Str
        } else if c == ':' && chars.get(i + 1) == Some(&':') {
            i += 2;
            TokenKind::Punct
        } else {
            i += 1;
            match c {
                '(' => TokenKind::Open(Delim::Paren),
                ')' => TokenKind::Close(Delim::Paren),
                '[' => TokenKind::Open(Delim::Bracket),
                ']' => TokenKind::Close(Delim::Bracket),
                '{' => TokenKind::Open(Delim::Brace),
                '}' => TokenKind::Close(Delim::Brace),
                _ => TokenKind::Punct,
            }
        };
        let text: String = chars[start..i].iter().collect();
        out.push(GeneratedToken::new(kind, text));
    }
    out
}

#[cfg(all(test, vesper_port))]
mod tests {
    use super::*;

    #[test]
    fn vesper_lex_ascii_matches_reference() {
        let mut seed = 0xf049_e1e8_5432_u64;
        let mut next = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            seed
        };
        let corpus = [
            "",
            "   \t\n\r\x0b\x0c  ",
            "let x = 42; pkg::call(a-b/c, @sym, \"hello world\")",
            "handle Net with tcp { phone_home(t0, $); [1, 2, 3] }",
            "\"unterminated",
            "::: :: : _a09-/ \"\"",
        ];
        for &s in &corpus {
            assert_eq!(lex_generated(s), lex_generated_unicode(s), "fixed: {s:?}");
        }
        for case in 0..300 {
            let len = (next() % 128) as usize;
            let mut s = String::with_capacity(len);
            for _ in 0..len {
                let b = match next() % 12 {
                    0 => b' ',
                    1 => b'\n',
                    2 => b'\x0b',
                    3 => b'"',
                    4 => b':',
                    5 => b'(',
                    6 => b')',
                    7 => b'{',
                    8 => b'}',
                    9 => b'0' + (next() % 10) as u8,
                    10 => b'a' + (next() % 26) as u8,
                    _ => match next() % 6 {
                        0 => b'_',
                        1 => b'@',
                        2 => b'-',
                        3 => b'/',
                        4 => b'[',
                        _ => b']',
                    },
                };
                s.push(b as char);
            }
            assert_eq!(
                lex_generated(&s),
                lex_generated_unicode(&s),
                "case {case}: {s:?}"
            );
        }
    }

    #[test]
    #[ignore = "ABBA benchmark"]
    fn abba_lex_ascii() {
        const ITERS: usize = 2000;
        const EPOCHS: usize = 15;
        let src =
            "let x = 42; { handle Net with tcp { pkg::call(a-b/c, @sym, \"hello world\", x); } }";
        let time = |f: &dyn Fn()| {
            let t = std::time::Instant::now();
            for _ in 0..ITERS {
                f();
            }
            t.elapsed().as_secs_f64()
        };
        let port = || {
            std::hint::black_box(lex_generated(std::hint::black_box(src)));
        };
        let rust = || {
            std::hint::black_box(lex_generated_unicode(std::hint::black_box(src)));
        };
        let mut ratios = Vec::new();
        for _ in 0..EPOCHS {
            let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
            ratios.push((a1 + a2) / (b1 + b2));
        }
        ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!(
            "forge::lex_ascii port/rust median {:.3}x [{:.3}, {:.3}]",
            ratios[EPOCHS / 2],
            ratios[0],
            ratios[EPOCHS - 1]
        );
    }
}
