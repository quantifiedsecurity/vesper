//! Sources the frozen Rust front end does not read as Vesper's does.
//!
//! The self-host differentials compare the Vesper passes with the Rust ones
//! over every repository source. The Rust front end is frozen while it is
//! retired (#7037), and Vesper's moved past it on two families, which Matt
//! exempted on 2026-12-11: the generator forms (`linear gen fn`, an `inout`
//! generator parameter, `yield from inout`, and the lowering of a `gen fn`
//! body) and the members of a value enum (`enum E { A = 1 }`, which Vesper
//! names `const$E::A`). A differential skips a source for which
//! [`frozen_rust_gap`] holds; every other source is still compared.

/// Whether `text` holds a generator item or a value enum.
#[allow(dead_code)]
pub fn frozen_rust_gap(text: &str) -> bool {
    let code = code_only(text);
    has_generator_item(&code) || has_value_enum(&code)
}

/// The `"""` that opens and closes a multiline string.
const MULTILINE_QUOTE: [char; 3] = ['"', '"', '"'];
/// A backslash and the character it escapes.
const ESCAPE_WIDTH: usize = 2;
/// The `//`, `/*` and `*/` marks of a comment.
const COMMENT_MARK_WIDTH: usize = 2;

/// `text` with every comment and literal blanked out, so a word in one never
/// reads as a declaration. The literal forms are `packages/vesper-front/src/
/// lex.ves`'s: strings, `"""` multiline strings, `r#"..."#` raw strings,
/// characters, and the `b` byte forms (whose quotes are handled as the plain
/// ones). A block comment nests as Vesper's does.
fn code_only(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while at < chars.len() {
        let c = chars[at];
        let next = chars.get(at + 1).copied();
        let after_word = at > 0 && is_word_char(chars[at - 1]);
        at = match (c, next) {
            ('/', Some('/')) => {
                while at < chars.len() && chars[at] != '\n' {
                    at += 1;
                }
                out.push(' ');
                at
            }
            ('/', Some('*')) => {
                out.push(' ');
                block_comment_end(&chars, at + COMMENT_MARK_WIDTH)
            }
            ('"', _) => {
                out.push(' ');
                string_end(&chars, at)
            }
            ('\'', _) => {
                out.push(' ');
                character_end(&chars, at)
            }
            ('r', Some('"' | '#')) if !after_word => match raw_string_end(&chars, at) {
                Some(end) => {
                    out.push(' ');
                    end
                }
                None => {
                    out.push(c);
                    at + 1
                }
            },
            _ => {
                out.push(c);
                at + 1
            }
        };
    }
    out
}

/// The index after the block comment whose body starts at `at`.
fn block_comment_end(chars: &[char], mut at: usize) -> usize {
    let mut depth = 1usize;
    while depth > 0 && at < chars.len() {
        match (chars[at], chars.get(at + 1).copied()) {
            ('/', Some('*')) => {
                depth += 1;
                at += COMMENT_MARK_WIDTH;
            }
            ('*', Some('/')) => {
                depth -= 1;
                at += COMMENT_MARK_WIDTH;
            }
            _ => at += 1,
        }
    }
    at
}

/// The index after the string (or `"""` multiline string) opened at `at`.
fn string_end(chars: &[char], at: usize) -> usize {
    let multiline = chars[at..].starts_with(&MULTILINE_QUOTE);
    let mut i = at + if multiline { MULTILINE_QUOTE.len() } else { 1 };
    while i < chars.len() {
        match chars[i] {
            '\\' => i += ESCAPE_WIDTH,
            '"' if !multiline => return i + 1,
            '"' if chars[i..].starts_with(&MULTILINE_QUOTE) => {
                return i + MULTILINE_QUOTE.len();
            }
            _ => i += 1,
        }
    }
    chars.len()
}

/// The index after the character literal opened at `at`: its escapes are
/// skipped, and an unclosed one ends at the line break.
fn character_end(chars: &[char], at: usize) -> usize {
    let mut i = at + 1;
    while i < chars.len() {
        match chars[i] {
            '\\' => i += ESCAPE_WIDTH,
            '\'' => return i + 1,
            '\n' => return i,
            _ => i += 1,
        }
    }
    chars.len()
}

/// The index after the raw string `r#*"..."#*` opened at `at`, or `None` when
/// the `r` does not open one.
fn raw_string_end(chars: &[char], at: usize) -> Option<usize> {
    let mut i = at + 1;
    while chars.get(i) == Some(&'#') {
        i += 1;
    }
    if chars.get(i) != Some(&'"') {
        return None;
    }
    let hashes = i - at - 1;
    i += 1;
    while i < chars.len() {
        if chars[i] == '"' && (1..=hashes).all(|k| chars.get(i + k) == Some(&'#')) {
            return Some(i + hashes + 1);
        }
        i += 1;
    }
    Some(chars.len())
}

fn is_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// The byte offsets where `word` stands as a whole word of `text`.
fn word_starts<'a>(text: &'a str, word: &'a str) -> impl Iterator<Item = usize> + 'a {
    let bytes = text.as_bytes();
    text.match_indices(word)
        .map(|(at, _)| at)
        .filter(move |&at| {
            let before = at == 0 || !is_word_byte(bytes[at - 1]);
            let end = at + word.len();
            let after = end >= bytes.len() || !is_word_byte(bytes[end]);
            before && after
        })
}

/// `gen fn`: the word `gen` and then the word `fn`.
fn has_generator_item(text: &str) -> bool {
    word_starts(text, "gen").any(|at| {
        let rest = text[at + "gen".len()..].trim_start();
        rest.starts_with("fn") && !rest[2..].starts_with(is_word_char)
    })
}

fn is_word_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// An `enum` whose braces hold a member given a value with a single `=`.
fn has_value_enum(text: &str) -> bool {
    word_starts(text, "enum").any(|at| {
        let rest = &text[at..];
        let Some(open) = rest.find('{') else {
            return false;
        };
        let mut depth = 0usize;
        let mut body_end = rest.len();
        for (i, c) in rest[open..].char_indices() {
            match c {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        body_end = open + i;
                        break;
                    }
                }
                _ => {}
            }
        }
        let body = &rest.as_bytes()[open + 1..body_end];
        body.iter().enumerate().any(|(i, &b)| {
            b == b'='
                && body.get(i + 1) != Some(&b'=')
                && body.get(i + 1) != Some(&b'>')
                && (i == 0 || !matches!(body[i - 1], b'=' | b'!' | b'<' | b'>'))
        })
    })
}

#[cfg(test)]
mod tests {
    use super::frozen_rust_gap;

    #[test]
    fn generator_items_and_value_enums_are_gaps() {
        assert!(frozen_rust_gap("gen fn f() -> i64 { yield 1; }"));
        assert!(frozen_rust_gap("linear  gen\nfn f() {}"));
        assert!(frozen_rust_gap("enum E { A = 1, B = 2 }"));
        assert!(!frozen_rust_gap("fn gen_two() {}"));
        // A comment or a string is not a declaration.
        assert!(!frozen_rust_gap("// enum\nfn k() { let e = 1; }"));
        assert!(!frozen_rust_gap("/* gen fn */ fn k() {}"));
        assert!(!frozen_rust_gap("fn k() -> Str { \"enum E { A = 1 }\" }"));
        assert!(frozen_rust_gap("// enum\nenum E { A = 1 }"));
        // A quote inside a character, a raw string or a multiline string does
        // not swallow the declarations after it.
        assert!(frozen_rust_gap("const Q: u32 = '\"';\ngen fn f() {}"));
        assert!(frozen_rust_gap("const Q: u32 = '\\'';\ngen fn f() {}"));
        assert!(frozen_rust_gap("const S: Str = r#\"a\\\"#;\ngen fn f() {}"));
        assert!(frozen_rust_gap(
            "const S: Str = \"\"\"a \" b\"\"\";\ngen fn f() {}"
        ));
        assert!(!frozen_rust_gap("const S: Str = r#\"gen fn f() {}\"#;"));
        assert!(!frozen_rust_gap("fn f(gen: u64) -> u64 { gen }"));
        assert!(!frozen_rust_gap(
            "enum E { A(u64), B }\nfn f(a: u64) -> bool { a == 1 }"
        ));
    }
}
