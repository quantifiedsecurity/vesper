//! Module-level native library export attributes and their source ranges.

use crate::{
    ast::Span,
    lexer::{self, TokenKind as K},
};

/// One parenthesized `@export` directive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportAttr {
    pub span: Span,
    pub arguments: Span,
}

/// Read module-level attributes from the significant tokens. String literals
/// and declarations nested in another item cannot introduce export options.
pub fn extract(source: &str) -> Vec<ExportAttr> {
    if !source.contains("export") {
        return vec![];
    }
    let (tokens, _) = lexer::lex(source);
    let mut tokens = tokens.into_iter().filter(|t| !t.kind.trivia()).peekable();
    let mut depth = 0usize;
    let mut attrs = vec![];
    while let Some(token) = tokens.next() {
        match token.kind {
            K::LBrace | K::LParen | K::LBracket => depth += 1,
            K::RBrace | K::RParen | K::RBracket => depth = depth.saturating_sub(1),
            K::At
                if depth == 0
                    && tokens
                        .next_if(|word| {
                            word.kind == K::Lower && &source[word.span.clone()] == "export"
                        })
                        .is_some() =>
            {
                let Some(open) = tokens.next_if(|t| t.kind == K::LParen) else {
                    continue;
                };
                let mut parens = 1;
                let mut close = None;
                for t in tokens.by_ref() {
                    match t.kind {
                        K::LParen => parens += 1,
                        K::RParen => {
                            parens -= 1;
                            if parens == 0 {
                                close = Some(t);
                                break;
                            }
                        }
                        _ => {}
                    }
                }
                if let Some(close) = close {
                    let end = tokens
                        .next_if(|t| t.kind == K::Semi)
                        .map_or(close.span.end, |semi| semi.span.end);
                    attrs.push(ExportAttr {
                        span: token.span.start..end,
                        arguments: open.span.end..close.span.start,
                    });
                }
            }
            _ => {}
        }
    }
    attrs
}
