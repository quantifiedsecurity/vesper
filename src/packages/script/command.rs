//! Lower command literals in the single-file scripting frontend.
use std::{collections::BTreeMap, fmt::Write, ops::Range};
use vesper_syntax::{
    ast::{Diagnostic, Expr, ExprKind, Function, Item, Module},
    lexer::{self, TokenKind},
    parser::{self, ParseLimits, TAGGED_LITERAL},
    sugar_expand::SugarSourceSpan,
};

const TAG: &str = "cmd";
const STRING_TAG: &str = "cmd\"";
const INVALID_COMMAND: &str = "E0116";
const MAX_INTERPOLATIONS: usize = 256;
const MAX_TEMPLATE_WORK_BYTES: usize = 32 * 1024 * 1024;
const FRESH_PREFIX: &str = "__vesper_cmd_";
const PIPE: &str = "|";

type LiteralSpan = (usize, usize);

pub(super) fn has_tag(source: &str) -> bool {
    if !source.contains(STRING_TAG) {
        return false;
    }
    let (tokens, _) = lexer::lex(source);
    tokens.windows(2).any(|pair| {
        let [tag, literal] = pair else { return false };
        tag.kind == TokenKind::Lower
            && &source[tag.span.clone()] == TAG
            && literal.kind == TokenKind::String
            && tag.span.end == literal.span.start
    })
}

enum Part<'a> {
    Text(String),
    Expression(&'a str),
}

enum Word<'a> {
    One(Vec<Part<'a>>),
    Splice(&'a str),
}

fn key(span: &Range<usize>) -> LiteralSpan {
    (span.start, span.end)
}

// A surface `|` between command literals forms a pipeline. Inspect the AST
// for operator precedence, rather than grouping adjacent tokens in text.
fn pipes(
    module: &mut Module,
    literals: &BTreeMap<LiteralSpan, String>,
) -> BTreeMap<LiteralSpan, Vec<LiteralSpan>> {
    let mut pipelines = BTreeMap::<_, Vec<_>>::new();
    let mut visit = |expr: &mut Expr| {
        let ExprKind::Binary(op, left, right) = &expr.kind else {
            return;
        };
        if op != PIPE {
            return;
        }
        let left = key(&left.span);
        let right = key(&right.span);
        if [left, right]
            .iter()
            .any(|span| !literals.contains_key(span) && !pipelines.contains_key(span))
        {
            return;
        }
        let mut stages = pipelines.remove(&left).unwrap_or_else(|| vec![left]);
        stages.extend(pipelines.remove(&right).unwrap_or_else(|| vec![right]));
        pipelines.insert(key(&expr.span), stages);
    };
    let mut visit_function = |function: &mut Function| {
        if let Some(body) = &mut function.body {
            parser::walk_exprs(body, &mut visit);
        }
    };
    for item in &mut module.items {
        match item {
            Item::Function(function) => visit_function(function),
            Item::Impl { methods, .. } => methods.iter_mut().for_each(&mut visit_function),
            Item::Conformance(conformance) => {
                conformance.methods.iter_mut().for_each(&mut visit_function);
            }
            _ => {}
        }
    }
    pipelines
}

/// Source that hasn't entered the ordinary package expansion pass yet.
pub(super) fn lower(source: &str, include_tests: bool) -> Result<Option<Lowered>, Diagnostic> {
    if !source.contains(STRING_TAG) {
        return Ok(None);
    }
    let Ok(mut surface) = parser::parse_surface_cst(source, ParseLimits::default(), include_tests)
    else {
        return Ok(None);
    };
    if !surface.diagnostics.is_empty() {
        return Ok(None);
    }
    let syntax = surface.syntax();
    let mut literals = BTreeMap::new();
    for node in syntax
        .descendants()
        .filter(|node| node.kind() == TAGGED_LITERAL)
    {
        let Some(tag) = node.first_token() else {
            continue;
        };
        let Some(payload) = tag.next_token() else {
            continue;
        };
        if tag.text() != TAG || payload.kind().0 != TokenKind::String as u16 {
            continue;
        }
        let span = usize::from(tag.text_range().start())..usize::from(payload.text_range().end());
        let diagnostic = |error| Diagnostic::new(INVALID_COMMAND, error, span.clone());
        let decoded: String = serde_json::from_str(payload.text())
            .map_err(|_| diagnostic("invalid string escape in command literal"))?;
        literals.insert(key(&span), decoded);
    }
    if literals.is_empty() {
        return Ok(None);
    }
    let digest = blake3::hash(source.as_bytes()).to_hex();
    let prefix = (0..)
        .map(|index| format!("{FRESH_PREFIX}{digest}_{index}_"))
        .find(|prefix| {
            !source.contains(prefix) && !literals.values().any(|text| text.contains(prefix))
        })
        .expect("finite text cannot contain every generated prefix");
    let pipelines = pipes(&mut surface.module, &literals);
    let mut preps = BTreeMap::new();
    let mut expansion_bytes = 0usize;
    let mut work = MAX_TEMPLATE_WORK_BYTES;
    for ((start, end), decoded) in literals {
        let diagnostic = |error| Diagnostic::new(INVALID_COMMAND, error, start..end);
        let words = split_words(&decoded, &mut work).map_err(diagnostic)?;
        let replacement = prepare_command(&prefix, words);
        expansion_bytes = expansion_bytes.saturating_add(replacement.len());
        if expansion_bytes > lexer::HARD_SOURCE_BYTES {
            return Err(diagnostic(
                "expanded command source exceeds the compiler source limit",
            ));
        }
        preps.insert((start, end), replacement);
    }
    let has_pipelines = !pipelines.is_empty();
    let mut edits = Vec::new();
    for ((start, end), stages) in pipelines {
        let mut out = String::from("({ ");
        // Evaluate all argument expressions before any of the linear
        // commands exist, so an interpolation can raise safely.
        for (index, span) in stages.iter().enumerate() {
            let stage = preps.remove(span).expect("stage is a command literal");
            writeln!(
                out,
                "let ({prefix}program_{index}, {prefix}args_{index}) = {stage};"
            )
            .unwrap();
        }
        for index in 0..stages.len() {
            let stage = make_command(
                &prefix,
                &format!("{prefix}program_{index}"),
                &format!("{prefix}args_{index}"),
            );
            if index == 0 {
                writeln!(
                    out,
                    "let mut {prefix}pipeline = {prefix}pipe_start({stage});"
                )
                .unwrap();
            } else {
                writeln!(out, "{prefix}pipe_append(inout {prefix}pipeline, {stage});").unwrap();
            }
        }
        write!(out, "{prefix}pipeline }})").unwrap();
        edits.push((start..end, out));
    }
    for ((start, end), prep) in preps {
        let program = format!("{prefix}prepared_program");
        let args = format!("{prefix}prepared_args");
        let command = make_command(&prefix, &program, &args);
        edits.push((
            start..end,
            format!("({{ let ({program}, {args}) = {prep}; {command} }})"),
        ));
    }
    edits.sort_by_key(|(span, _)| span.start);
    let header_end = lexer::script_header_end(source);
    let mut lowered = Lowered::default();
    lowered.push(&source[..header_end], 0..header_end, true);
    // Give lowering its own hygienic bindings. The process package still
    // goes through the script manifest's ordinary dependency checks.
    let mut imports = format!(
        "use @vesper-std/process::{{command_path as {prefix}make, arg_bytes as {prefix}append}}; \
         use @vesper-std/script::{{append_arg as {prefix}write, append_splice as {prefix}splice}}; "
    );
    if has_pipelines {
        write!(imports, "use @vesper-std/process::{{pipeline as {prefix}pipe_start, pipe_append as {prefix}pipe_append}}; ").unwrap();
    }
    lowered.push(&imports, header_end..header_end, false);
    let mut at = header_end;
    for (span, replacement) in edits {
        lowered.push(&source[at..span.start], at..span.start, true);
        lowered.push(&replacement, span.clone(), false);
        let lines = source[span.clone()]
            .bytes()
            .filter(|&byte| byte == b'\n')
            .count();
        let inserted_lines = replacement.bytes().filter(|&byte| byte == b'\n').count();
        lowered.push(
            &"\n".repeat(lines.saturating_sub(inserted_lines)),
            span.end..span.end,
            false,
        );
        at = span.end;
    }
    lowered.push(&source[at..], at..source.len(), true);
    if lowered.text.len() > lexer::HARD_SOURCE_BYTES {
        return Err(Diagnostic::new(
            INVALID_COMMAND,
            "expanded command source exceeds the compiler source limit",
            header_end..header_end,
        ));
    }
    Ok(Some(lowered))
}

#[derive(Default)]
pub(super) struct Lowered {
    pub text: String,
    pub mappings: Vec<SugarSourceSpan>,
}

impl Lowered {
    pub(super) fn push(&mut self, text: &str, original: Range<usize>, copied: bool) {
        if text.is_empty() {
            return;
        }
        let start = self.text.len();
        self.text.push_str(text);
        self.mappings.push(SugarSourceSpan {
            expanded: start..self.text.len(),
            original,
            copied,
        });
    }

    pub(super) fn followed_by(self, next: Self) -> Self {
        let mut combined = Self::default();
        for span in next.mappings {
            if !span.copied {
                let original =
                    vesper_syntax::sugar_expand::original_span(&self.mappings, span.original);
                combined.push(&next.text[span.expanded], original, false);
                continue;
            }
            let begin = self
                .mappings
                .partition_point(|map| map.expanded.end <= span.original.start);
            for previous in self.mappings[begin..]
                .iter()
                .take_while(|map| map.expanded.start < span.original.end)
            {
                let start = previous.expanded.start.max(span.original.start);
                let end = previous.expanded.end.min(span.original.end);
                let original = if previous.copied {
                    let offset = previous.original.start + start - previous.expanded.start;
                    offset..offset + end - start
                } else {
                    previous.original.clone()
                };
                combined.push(&self.text[start..end], original, previous.copied);
            }
        }
        debug_assert_eq!(combined.text, next.text);
        combined
    }
}

fn split_words<'a>(text: &'a str, work: &mut usize) -> Result<Vec<Word<'a>>, &'static str> {
    let mut words = Vec::new();
    let mut word = Vec::new();
    let mut literal = String::new();
    let mut quote = None;
    let mut started = false;
    let mut interpolations = 0;
    let mut at = 0;
    while at < text.len() {
        let rest = &text[at..];
        let ch = rest.chars().next().expect("nonempty command suffix");
        if ch.is_ascii_whitespace() && quote.is_none() {
            if started {
                push_text(&mut word, &mut literal);
                words.push(Word::One(std::mem::take(&mut word)));
                started = false;
            }
            at += ch.len_utf8();
            continue;
        }
        if ch == '\0' {
            return Err("NUL is not allowed in a command literal");
        }
        if let Some((brace, bytes)) = escaped_brace(rest) {
            literal.push(brace);
            at += bytes;
            started = true;
            continue;
        }
        let splice = rest.starts_with("*{");
        if splice || ch == '{' {
            interpolations += 1;
            if interpolations > MAX_INTERPOLATIONS {
                return Err("too many command interpolations");
            }
            let opening = at + usize::from(splice);
            *work = work
                .checked_sub(text.len() - opening)
                .ok_or("command interpolation scan exhausted its source budget")?;
            let span = interpolation(text, opening)?;
            let expression = text[span.clone()].trim();
            at = span.end + 1;
            if splice {
                if started
                    || quote.is_some()
                    || text[at..]
                        .chars()
                        .next()
                        .is_some_and(|ch| !ch.is_ascii_whitespace())
                {
                    return Err("a command splice must occupy a complete unquoted argument");
                }
                words.push(Word::Splice(expression));
            } else {
                push_text(&mut word, &mut literal);
                word.push(Part::Expression(expression));
                started = true;
            }
            continue;
        }
        if ch == '}' {
            return Err("unmatched closing brace in command literal");
        }
        if quote == Some(ch) {
            quote = None;
        } else if quote.is_none() && matches!(ch, '\'' | '"') {
            quote = Some(ch);
        } else {
            literal.push(ch);
        }
        at += ch.len_utf8();
        started = true;
    }
    if quote.is_some() {
        return Err("unterminated static quote in command literal");
    }
    if started {
        push_text(&mut word, &mut literal);
        words.push(Word::One(word));
    }
    match words.first() {
        Some(Word::One(parts)) if !parts.is_empty() => Ok(words),
        Some(Word::Splice(_)) => Err("the executable cannot be an argument splice"),
        _ => Err("a command literal needs an executable"),
    }
}

fn escaped_brace(text: &str) -> Option<(char, usize)> {
    if text.starts_with("{{") {
        Some(('{', "{{".len()))
    } else if text.starts_with("}}") {
        Some(('}', "}}".len()))
    } else {
        None
    }
}

fn push_text(parts: &mut Vec<Part<'_>>, literal: &mut String) {
    if !literal.is_empty() {
        parts.push(Part::Text(std::mem::take(literal)));
    }
}

fn interpolation(text: &str, opening: usize) -> Result<Range<usize>, &'static str> {
    let start = opening + '{'.len_utf8();
    let (tokens, _) = lexer::lex(&text[start..]);
    let mut depth = 1usize;
    for token in tokens {
        match token.kind {
            TokenKind::LBrace => depth += 1,
            TokenKind::RBrace => {
                depth -= 1;
                if depth == 0 {
                    let end = start + token.span.start;
                    return if text[start..end].trim().is_empty() {
                        Err("empty command interpolation")
                    } else {
                        Ok(start..end)
                    };
                }
            }
            _ => {}
        }
    }
    Err("unterminated command interpolation")
}

fn prepare_command(prefix: &str, words: Vec<Word<'_>>) -> String {
    let mut out = String::from("({ ");
    let program = format!("{prefix}program");
    let args = format!("{prefix}args");
    let value = format!("{prefix}value");
    let mut words = words.into_iter();
    let Some(Word::One(first)) = words.next() else {
        unreachable!("validated executable argument");
    };
    write!(
        out,
        "let {program} = {}; ",
        word_source(first, prefix, &value)
    )
    .unwrap();
    write!(out, "let mut {args} = ChunkSeq::new[ChunkSeq[u8]](); ").unwrap();
    // Build every argument before creating the linear process command. An
    // effectful interpolation can fail without leaving a command to release.
    for word in words {
        match word {
            Word::One(parts) => {
                write!(out, "{args}.push({}); ", word_source(parts, prefix, &value)).unwrap();
            }
            Word::Splice(expression) => {
                write!(out, "{prefix}splice(inout {args}, in ({expression})); ").unwrap();
            }
        }
    }
    write!(out, "({program}, {args}) }})").unwrap();
    out
}

fn make_command(prefix: &str, program: &str, args: &str) -> String {
    format!(
        "{{ let mut {prefix}command = {prefix}make(in {program}.as_slice()); \
        for {prefix}arg in {args} {{ {prefix}append(inout {prefix}command, in {prefix}arg.as_slice()); }} \
        {prefix}command }}"
    )
}

fn word_source(parts: Vec<Part<'_>>, prefix: &str, value: &str) -> String {
    let mut out = format!("{{ let mut {value} = ChunkSeq::new[u8](); ");
    for part in parts {
        match part {
            Part::Text(text) => {
                let encoded = serde_json::to_string(&text).expect("serialize a string");
                write!(out, "{value}.extend(in {encoded}.as_bytes()); ").unwrap();
            }
            Part::Expression(expression) => {
                write!(out, "{prefix}write(inout {value}, in ({expression})); ").unwrap();
            }
        }
    }
    write!(out, "{value} }}").unwrap();
    out
}
