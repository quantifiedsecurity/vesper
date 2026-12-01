//! Lossless edits for the legacy spellings of usage qualifiers.

use super::{
    LEGACY_USAGE_MARKER, ParseLimits, SCRIPT_CLI_RANGE, SUGAR_CONTINUATION, SUGAR_DECL,
    SUGAR_GROUP, SUGAR_PATTERN, SUGAR_TEMPLATE, SURFACE_MACRO_DECL, TYPE, VesperLanguage,
    parse_surface_cst,
};
use crate::{ast::Span, lexer::TokenKind as K};
use rowan::{Direction, SyntaxElement, SyntaxKind};

type Element = SyntaxElement<VesperLanguage>;
type Edit = (Span, String);

fn kind(token: K) -> SyntaxKind {
    SyntaxKind(token as u16)
}

fn neighbor(mut element: Element, direction: Direction) -> Option<Element> {
    loop {
        element = match direction {
            Direction::Next => element.next_sibling_or_token()?,
            Direction::Prev => element.prev_sibling_or_token()?,
        };
        if ![
            K::Whitespace,
            K::Comment,
            K::BlockComment,
            K::Bom,
            K::Shebang,
        ]
        .into_iter()
        .any(|trivia| element.kind() == kind(trivia))
        {
            return Some(element);
        }
    }
}

fn usage(element: &Element) -> Option<&'static str> {
    [
        (K::Copy, "copy "),
        (K::Affine, "affine "),
        (K::Linear, "linear "),
    ]
    .into_iter()
    .find_map(|(mode, text)| (element.kind() == kind(mode)).then_some(text))
}

fn erase(source: &str, element: &Element, edits: &mut Vec<Edit>) {
    let start = usize::from(element.text_range().start());
    let mut end = usize::from(element.text_range().end());
    while matches!(source.as_bytes().get(end), Some(b' ' | b'\t')) {
        end += 1;
    }
    edits.push((start..end, String::new()));
}

fn move_usage(source: &str, marker: &Element, target: &Element, edits: &mut Vec<Edit>) {
    if let Some(mode) = neighbor(marker.clone(), Direction::Next)
        && let Some(text) = usage(&mode)
    {
        let at = usize::from(target.text_range().start());
        edits.push((at..at, text.to_owned()));
        let marker_end = usize::from(marker.text_range().end());
        let mode_start = usize::from(mode.text_range().start());
        if source[marker_end..mode_start]
            .bytes()
            .all(|byte| matches!(byte, b' ' | b'\t'))
        {
            let start = usize::from(marker.text_range().start());
            let start = source[..start].trim_end_matches([' ', '\t']).len();
            edits.push((start..usize::from(mode.text_range().end()), String::new()));
            return;
        }
        erase(source, &mode, edits);
    }
    erase(source, marker, edits);
}

fn check_syntax(source: &str) -> Result<super::Parse, String> {
    let parsed = parse_surface_cst(source, ParseLimits::default(), true)
        .map_err(|error| error.to_string())?;
    if let Some(error) = parsed.diagnostics.first() {
        return Err(format!("{}: {}", error.code, error.message));
    }
    Ok(parsed)
}

/// Migrate core usage qualifiers and preserve comments and opaque syntax.
pub fn migrate_usage_modes(source: &str) -> Result<String, String> {
    let parsed = check_syntax(source)?;
    let mut edits = Vec::new();
    for marker in parsed.syntax().descendants_with_tokens() {
        let Some(token) = marker.as_token() else {
            continue;
        };
        let tag = token.kind();
        let legacy_bound = tag == kind(K::Lower) && token.text() == LEGACY_USAGE_MARKER;
        if !legacy_bound && tag != kind(K::At) && tag != kind(K::AtAt) {
            continue;
        }
        if token.parent_ancestors().any(|node| {
            matches!(
                node.kind(),
                SUGAR_DECL
                    | SUGAR_GROUP
                    | SUGAR_PATTERN
                    | SUGAR_TEMPLATE
                    | SUGAR_CONTINUATION
                    | SURFACE_MACRO_DECL
            )
        }) {
            continue;
        }
        if legacy_bound {
            if neighbor(marker.clone(), Direction::Next).is_some_and(|next| usage(&next).is_some())
            {
                erase(source, &marker, &mut edits);
            }
            continue;
        }
        let Some(previous) = neighbor(marker.clone(), Direction::Prev) else {
            continue;
        };
        if tag == kind(K::At)
            && previous.kind() == kind(K::Fn)
            && token.parent().is_some_and(|node| node.kind() == TYPE)
        {
            move_usage(source, &marker, &previous, &mut edits);
        } else if tag == kind(K::AtAt) {
            let annotation = if previous.kind() == SCRIPT_CLI_RANGE {
                neighbor(previous, Direction::Prev)
            } else {
                Some(previous)
            };
            if let Some(annotation) = annotation.filter(|node| node.kind() == TYPE)
                && let Some(colon) = neighbor(annotation, Direction::Prev)
                    .filter(|element| element.kind() == kind(K::Colon))
                && let Some(field) = neighbor(colon, Direction::Prev)
            {
                move_usage(source, &marker, &field, &mut edits);
            }
        }
    }
    edits.sort_by_key(|(span, _)| span.start);
    let mut migrated = source.to_owned();
    for (span, replacement) in edits.into_iter().rev() {
        migrated.replace_range(span, &replacement);
    }
    if migrated != source {
        check_syntax(&migrated)?;
    }
    Ok(migrated)
}

#[cfg(test)]
mod tests {
    use super::migrate_usage_modes;

    #[test]
    fn migrates_bounds_function_types_and_fields() {
        let source = "copy struct S { callback: fn @copy(u64) -> u64 @@copy, }\n\
                      fn id[T: mod copy + Ord](value: T) -> T { value }\n\
                      trait Ops { type Out: mod affine; }\n";
        let expected = "copy struct S { copy callback: copy fn(u64) -> u64, }\n\
                        fn id[T: copy + Ord](value: T) -> T { value }\n\
                        trait Ops { type Out: affine; }\n";
        assert_eq!(migrate_usage_modes(source).unwrap(), expected);
        assert_eq!(migrate_usage_modes(expected).unwrap(), expected);
    }

    #[test]
    fn preserves_comments_and_literal_contents() {
        let source = "affine struct S { callback: fn /* type */ @ /* usage */ affine () \
                      @@ /* field */ affine, }\n\
                      fn label() -> Str { r#\"fn @copy @@copy mod copy\"# }\n";
        let migrated = migrate_usage_modes(source).unwrap();
        for text in [
            "/* type */",
            "/* usage */",
            "/* field */",
            "fn @copy @@copy mod copy",
        ] {
            assert!(migrated.contains(text), "{migrated}");
        }
        assert!(
            migrated.contains("affine callback: affine fn"),
            "{migrated}"
        );
    }

    #[test]
    fn leaves_opaque_sugar_templates_intact() {
        let template = "sugar keep: stmt { rule (keep) => { let callback: fn @copy() = || (); } }";
        let source = format!("{template}\nfn id[T: mod copy](value: T) -> T {{ value }}\n");
        let expected = format!("{template}\nfn id[T: copy](value: T) -> T {{ value }}\n");
        assert_eq!(migrate_usage_modes(&source).unwrap(), expected);
    }

    #[test]
    fn preserves_mod_in_names_and_paths() {
        let source = "use self::mod::{value};\n\
                      fn mod[T: mod copy](mod: T) -> T { mod }\n";
        let expected = "use self::mod::{value};\n\
                        fn mod[T: copy](mod: T) -> T { mod }\n";
        assert_eq!(migrate_usage_modes(source).unwrap(), expected);
    }
}
