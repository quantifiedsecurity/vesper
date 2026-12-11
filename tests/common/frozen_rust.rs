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
    has_generator_item(text) || has_value_enum(text)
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
        assert!(!frozen_rust_gap("fn f(gen: u64) -> u64 { gen }"));
        assert!(!frozen_rust_gap(
            "enum E { A(u64), B }\nfn f(a: u64) -> bool { a == 1 }"
        ));
    }
}
