//! Derive a native entry point from a script's annotated argument struct.
use super::command::Lowered;
use crate::numeric::IntegerKind;
use std::{collections::BTreeMap, fmt::Write};
use vesper_syntax::{
    ast::{Diagnostic, Effect, Function, Item, Pass, Span, Type},
    lexer::{self, Token, TokenKind as K},
    parser::{self, SCRIPT_CLI_ANNOTATION, SCRIPT_CLI_RANGE_WORD},
};

const INVALID_CLI: &str = "E0117";
const HELP_NAME: &str = "help";
const HELP_SHORT: char = 'h';
const DOC_PREFIX: &str = "///";
const ENTRY: &str = "main";
const ALIASES: &[&str] = &[
    "Arguments",
    "FieldSpec",
    "field_spec",
    "collect",
    "field_bytes",
    "supplied",
    "show_help",
    "usage_error",
    "parse_i64",
    "parse_u64",
];
const ENV_EFFECT: &str = "StdEnv";
const FS_EFFECT: &str = "StdFs";
const FFI_EFFECT: &str = "Ffi";

fn diagnostic(span: Span, message: impl Into<String>) -> Diagnostic {
    Diagnostic::new(INVALID_CLI, message, span)
}

fn significant(source: &str) -> Vec<Token> {
    lexer::lex(source)
        .0
        .into_iter()
        .filter(|token| !token.kind.trivia())
        .collect()
}

fn annotations<'a>(source: &'a str, tokens: &'a [Token]) -> impl Iterator<Item = usize> + 'a {
    let mut depth = 0usize;
    tokens
        .windows(3)
        .enumerate()
        .filter_map(move |(index, window)| {
            let [at, name, next] = window else {
                return None;
            };
            match at.kind {
                K::LBrace | K::LParen | K::LBracket => depth += 1,
                K::RBrace | K::RParen | K::RBracket => depth = depth.saturating_sub(1),
                _ => {}
            }
            (depth == 0
                && at.kind == K::At
                && name.kind == K::Lower
                && next.kind != K::Slash
                && &source[at.span.start..name.span.end] == SCRIPT_CLI_ANNOTATION)
                .then_some(index)
        })
}

pub(super) fn has_annotation(source: &str) -> bool {
    source.contains(SCRIPT_CLI_ANNOTATION)
        && annotations(source, &significant(source)).next().is_some()
}

#[derive(Clone, Copy)]
enum ValueKind {
    Switch,
    Text,
    OsString,
    Integer(IntegerKind),
}

struct Field<'a> {
    name: &'a str,
    long: String,
    short: String,
    kind: ValueKind,
    optional: bool,
    range: Option<(i128, i128)>,
    doc: String,
}

#[derive(Default)]
struct FieldSource {
    span: Span,
    doc: String,
    range: Option<(i128, i128)>,
}

fn preceding_docs(source: &str, offset: usize) -> String {
    let Some((previous, current)) = source[..offset].rsplit_once('\n') else {
        return String::new();
    };
    if !current.trim().is_empty() {
        return String::new();
    }
    let mut docs: Vec<_> = previous
        .lines()
        .rev()
        .map(str::trim)
        .map_while(|line| line.strip_prefix(DOC_PREFIX))
        .map(str::trim)
        .collect();
    docs.reverse();
    docs.join(" ")
}

fn integer(source: &str, tokens: &[Token], at: &mut usize) -> Option<i128> {
    let negative = tokens.get(*at)?.kind == K::Minus;
    *at += usize::from(negative);
    let token = tokens.get(*at)?;
    if token.kind != K::Int {
        return None;
    }
    *at += 1;
    let text = source[token.span.clone()].replace('_', "");
    let value = match text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        Some(hex) => i128::from_str_radix(hex, 16).ok()?,
        None => text.parse().ok()?,
    };
    Some(if negative { -value } else { value })
}

fn bounds(source: &str, tokens: &[Token], at: &mut usize) -> Option<(i128, i128)> {
    let lower = integer(source, tokens, at)?;
    if tokens.get(*at)?.kind != K::DotDotEq {
        return None;
    }
    *at += 1;
    let upper = integer(source, tokens, at)?;
    Some((lower, upper))
}

fn fields<'a>(
    source: &'a str,
    tokens: &[Token],
    blank: &mut Vec<Span>,
) -> Result<BTreeMap<&'a str, FieldSource>, Diagnostic> {
    let mut result = BTreeMap::new();
    let mut current = None;
    let mut at = 0;
    let mut brackets = 0usize;
    while let Some(token) = tokens.get(at) {
        match token.kind {
            K::RBrace if brackets == 0 => break,
            K::LBracket => brackets += 1,
            K::RBracket => brackets = brackets.saturating_sub(1),
            K::Lower if brackets == 0 => {
                let word = &source[token.span.clone()];
                if tokens.get(at + 1).is_some_and(|next| next.kind == K::Colon) {
                    current = Some(word);
                    let start = if at > 0 && &source[tokens[at - 1].span.clone()] == "pub" {
                        tokens[at - 1].span.start
                    } else {
                        token.span.start
                    };
                    let metadata = FieldSource {
                        span: token.span.clone(),
                        doc: preceding_docs(source, start),
                        range: None,
                    };
                    if result.insert(word, metadata).is_some() {
                        return Err(diagnostic(token.span.clone(), "repeated @cli field"));
                    }
                } else if word == SCRIPT_CLI_RANGE_WORD
                    && let Some(field) = current
                {
                    let range_start = token.span.start;
                    let mut end = at + 1;
                    let size = bounds(source, tokens, &mut end).ok_or_else(|| {
                        diagnostic(
                            token.span.clone(),
                            "expected numeric refinement `is MIN..=MAX`",
                        )
                    })?;
                    let metadata = result.get_mut(field).expect("current field has metadata");
                    if metadata.range.replace(size).is_some() {
                        return Err(diagnostic(token.span.clone(), "repeated @cli refinement"));
                    }
                    blank.push(range_start..tokens[end - 1].span.end);
                    at = end;
                    continue;
                }
            }
            _ => {}
        }
        at += 1;
    }
    Ok(result)
}

fn field_kind(ty: &Type) -> Option<(ValueKind, bool)> {
    let Type::Named(name, args) = ty else {
        return None;
    };
    match (name.as_str(), args.as_slice()) {
        ("bool", []) => Some((ValueKind::Switch, false)),
        ("String", []) => Some((ValueKind::Text, false)),
        ("OsStr", []) => Some((ValueKind::OsString, false)),
        ("Option", [inner]) => {
            let (kind, optional) = field_kind(inner)?;
            (!optional && !matches!(kind, ValueKind::Switch)).then_some((kind, true))
        }
        (_, []) => {
            let kind = IntegerKind::from_name(name)?;
            (!kind.wide()).then_some((ValueKind::Integer(kind), false))
        }
        _ => None,
    }
}

fn field_spec<'a>(
    field: &'a vesper_syntax::ast::Field,
    metadata: &FieldSource,
    initials: &BTreeMap<char, usize>,
) -> Result<Field<'a>, Diagnostic> {
    let invalid = |message| diagnostic(metadata.span.clone(), message);
    let (kind, optional) = field_kind(&field.ty).ok_or_else(|| {
        invalid(
            "@cli fields require bool, String, OsStr, a machine integer, or Option of a value type",
        )
    })?;
    let name = &field.name;
    let first = name.chars().next().expect("field name is nonempty");
    if name == HELP_NAME
        || !first.is_ascii_lowercase()
        || name.ends_with('_')
        || name.contains("__")
        || name.bytes().any(|byte| byte.is_ascii_uppercase())
    {
        return Err(invalid(
            "@cli field must have an unreserved snake_case name",
        ));
    }
    let long = format!("--{}", name.replace('_', "-"));
    let short = if first != HELP_SHORT && initials.get(&first) == Some(&1) {
        format!("-{first}")
    } else {
        String::new()
    };
    if let Some((lower, upper)) = metadata.range {
        let ValueKind::Integer(integer) = kind else {
            return Err(invalid("@cli range refinements require an integer field"));
        };
        if lower > upper || lower < integer.min() || upper > integer.max() {
            return Err(invalid(
                "@cli range lies outside the field type or is reversed",
            ));
        }
    }
    Ok(Field {
        name,
        long,
        short,
        kind,
        optional,
        range: metadata.range,
        doc: metadata.doc.clone(),
    })
}

fn quoted(text: &str) -> String {
    crate::parser::quote_string_literal(text)
}

fn usage(struct_doc: &str, fields: &[Field<'_>]) -> String {
    let mut help = String::from("Usage: [options] [--] [arguments]\n");
    if !struct_doc.is_empty() {
        writeln!(help, "\n{struct_doc}").unwrap();
    }
    writeln!(
        help,
        "\nOptions:\n  -{HELP_SHORT}, --{HELP_NAME}\tShow this help."
    )
    .unwrap();
    for field in fields {
        help.push_str("  ");
        if !field.short.is_empty() {
            write!(help, "{}, ", field.short).unwrap();
        }
        help.push_str(&field.long);
        if !matches!(field.kind, ValueKind::Switch) {
            write!(help, " <{}>", field.name).unwrap();
            if !field.optional {
                help.push_str(" (required)");
            }
        }
        if let Some((lower, upper)) = field.range {
            write!(help, " [{lower}..={upper}]").unwrap();
        }
        if !field.doc.is_empty() {
            write!(help, "\t{}", field.doc).unwrap();
        }
        help.push('\n');
    }
    help
}

fn write_field(out: &mut String, prefix: &str, field: &Field<'_>, index: usize, status: &str) {
    if matches!(field.kind, ValueKind::Switch) {
        writeln!(
            out,
            "let {prefix}field_{index} = {prefix}supplied(in values.as_slice(), {index});"
        )
        .unwrap();
        return;
    }
    let invalid = quoted(&format!("invalid value for {}", field.long));
    let missing = quoted(&format!("missing {}", field.long));
    let value = match field.kind {
        ValueKind::Switch => unreachable!(),
        ValueKind::Text => format!(
            "match String::from_utf8(in raw.as_slice()) {{
            Option::Some(text) => text,
            Option::None => return {status}({prefix}usage_error(in {invalid})),
        }}"
        ),
        ValueKind::OsString => format!("{prefix}os_bytes(in raw.as_slice())"),
        ValueKind::Integer(kind) => {
            let parse = if kind.signed() {
                "parse_i64"
            } else {
                "parse_u64"
            };
            let (lower, upper) = field.range.unwrap_or((kind.min(), kind.max()));
            let base = if kind.signed() {
                IntegerKind::I64
            } else {
                IntegerKind::U64
            };
            let mut compare = Vec::new();
            if lower != base.min() {
                compare.push(format!("number < ({lower})"));
            }
            if upper != base.max() {
                compare.push(format!("number > ({upper})"));
            }
            let check = if compare.is_empty() {
                String::new()
            } else {
                format!(
                    "if {} {{ return {status}({prefix}usage_error(in {invalid})); }}",
                    compare.join(" || ")
                )
            };
            format!(
                "{{
                let number = match {prefix}{parse}(in raw.as_slice()) {{
                    Result::Ok(number) => number,
                    Result::Err(_) => return {status}({prefix}usage_error(in {invalid})),
                }};
                {check}
                wrapping_{}(number)
            }}",
                kind.name()
            )
        }
    };
    let (value, absent) = if field.optional {
        (format!("Option::Some({value})"), "Option::None".to_owned())
    } else {
        (
            value,
            format!("return {status}({prefix}usage_error(in {missing}))"),
        )
    };
    writeln!(
        out,
        "let {prefix}field_{index} = match {prefix}field_bytes(in values.as_slice(), {index}) {{
        Option::Some(raw) => {value},
        Option::None => {absent},
    }};"
    )
    .unwrap();
}

fn wrapper(
    prefix: &str,
    type_prefix: &str,
    entry: &Function,
    config: &str,
    help: &str,
    fields: &[Field<'_>],
) -> String {
    let unit = entry.result == Type::unit() || entry.result.name() == "Unit";
    let result = if unit { "i64" } else { entry.result.name() };
    let convert = format!("wrapping_{result}");
    let mut effects = entry.effects.instances.clone();
    for capability in [ENV_EFFECT, FS_EFFECT] {
        let effect = Effect {
            label: None,
            name: FFI_EFFECT.to_owned(),
            args: vec![Type::named(capability)],
        };
        if !effects.contains(&effect) {
            effects.push(effect);
        }
    }
    let effects = effects
        .iter()
        .map(|effect| {
            let mut text = effect.name.clone();
            if !effect.args.is_empty() {
                let args: Vec<_> = effect.args.iter().map(ToString::to_string).collect();
                write!(text, "[{}]", args.join(", ")).unwrap();
            }
            if let Some(label) = &effect.label {
                text = format!("{label}: {text}");
            }
            text
        })
        .collect::<Vec<_>>()
        .join(", ");
    let mut out = format!(
        "\nfn {ENTRY}() -> {result} eff [{effects}] {{
        let mut specs = ChunkSeq::new[{type_prefix}FieldSpec]();\n"
    );
    for field in fields {
        writeln!(
            out,
            "specs.push({prefix}field_spec({}, {}, {}));",
            quoted(&field.long),
            quoted(&field.short),
            matches!(field.kind, ValueKind::Switch)
        )
        .unwrap();
    }
    writeln!(
        out,
        "let values = match {prefix}collect(in specs.as_slice(), in \"--{HELP_NAME}\", in \"-{HELP_SHORT}\") {{
        {type_prefix}Arguments::CliHelp => return {convert}({prefix}show_help(in {})),
        {type_prefix}Arguments::CliInvalid(message) => return {convert}({prefix}usage_error(in message)),
        {type_prefix}Arguments::CliValues(values) => values,
    }};",
        quoted(help)
    )
    .unwrap();
    for (index, field) in fields.iter().enumerate() {
        write_field(&mut out, prefix, field, index, &convert);
    }
    write!(out, "let config = {config} {{").unwrap();
    for (index, field) in fields.iter().enumerate() {
        write!(out, "{}: {prefix}field_{index}, ", field.name).unwrap();
    }
    let pass = match entry.params[0].pass {
        Pass::In => "in ",
        Pass::Sink => "",
        Pass::Inout => unreachable!(),
        Pass::Escrow => unreachable!("escrow script entries are rejected by checking"),
        Pass::Out => unreachable!("out script entries are rejected by checking"),
    };
    write!(out, "}};\n{prefix}{ENTRY}({pass}config)").unwrap();
    if unit {
        out.push_str(";\n0");
    }
    out.push_str("\n}\n");
    out
}

pub(super) fn lower(source: &str, include_tests: bool) -> Result<Option<Lowered>, Diagnostic> {
    if !source.contains(SCRIPT_CLI_ANNOTATION) {
        return Ok(None);
    }
    let tokens = significant(source);
    let mut attrs = annotations(source, &tokens);
    let Some(attr) = attrs.next() else {
        return Ok(None);
    };
    let attr_span = tokens[attr].span.start..tokens[attr + 1].span.end;
    if let Some(other) = attrs.next() {
        return Err(diagnostic(
            tokens[other].span.clone(),
            "a script can declare only one @cli struct",
        ));
    }
    let declaration = tokens[attr + 2..]
        .iter()
        .position(|token| {
            !matches!(token.kind, K::Affine | K::Copy | K::Linear)
                && &source[token.span.clone()] != "pub"
        })
        .map(|offset| attr + 2 + offset)
        .expect("lexer includes EOF");
    let Some([keyword, name, open]) = tokens.get(declaration..declaration + 3) else {
        return Err(diagnostic(
            attr_span,
            "@cli must precede a non-generic struct",
        ));
    };
    if keyword.kind != K::Struct || name.kind != K::Upper || open.kind != K::LBrace {
        return Err(diagnostic(
            attr_span,
            "@cli must precede a non-generic struct",
        ));
    }
    let config = &source[name.span.clone()];
    let mut blank = vec![attr_span.clone()];
    let field_sources = fields(source, &tokens[declaration + 3..], &mut blank)?;
    let mut stripped = source.as_bytes().to_owned();
    for span in &blank {
        for byte in &mut stripped[span.clone()] {
            if *byte != b'\n' {
                *byte = b' ';
            }
        }
    }
    let stripped = String::from_utf8(stripped).expect("blanking entire tokens preserves UTF-8");
    // Inspect declarations with their original spans even when a body uses
    // command literals or Forge syntax. All executable text is parsed after
    // expansion through the ordinary package loader.
    let parsed =
        parser::parse_surface_cst(&stripped, parser::ParseLimits::default(), include_tests)
            .map_err(|error| diagnostic(attr_span.clone(), error.to_string()))?;
    if let Some(error) = parsed.diagnostics.into_iter().next() {
        return Err(error);
    }
    let adt = parsed
        .module
        .items
        .iter()
        .find_map(|item| match item {
            Item::Adt(adt)
                if adt.name == config
                    && adt.span.start <= keyword.span.start
                    && adt.span.end > open.span.start =>
            {
                Some(adt)
            }
            _ => None,
        })
        .ok_or_else(|| diagnostic(attr_span.clone(), "@cli struct could not be parsed"))?;
    let entry = parsed
        .module
        .items
        .iter()
        .find_map(|item| match item {
            Item::Function(entry) if entry.name == ENTRY => Some(entry),
            _ => None,
        })
        .ok_or_else(|| diagnostic(attr_span.clone(), "@cli requires a main function"))?;
    if entry.params.len() != 1
        || entry.params[0].ty != Type::named(config)
        || !entry.params[0].projections.is_empty()
        || matches!(entry.params[0].pass, Pass::Inout | Pass::Escrow)
        || !entry.generics.is_empty()
        || entry.effects.tail.is_some()
        || !(IntegerKind::from_name(entry.result.name()).is_some()
            || entry.result.name() == "Unit"
            || entry.result == Type::unit())
    {
        return Err(diagnostic(
            entry.span.clone(),
            "@cli main must take one in or sink configuration parameter and return an integer or Unit",
        ));
    }
    let mut initials = BTreeMap::new();
    for name in field_sources.keys() {
        let first = name.chars().next().expect("field name is nonempty");
        *initials.entry(first).or_default() += 1;
    }
    let fields = adt.variants[0]
        .fields
        .iter()
        .map(|field| {
            let metadata = field_sources
                .get(field.name.as_str())
                .ok_or_else(|| diagnostic(attr_span.clone(), "could not locate @cli field"))?;
            field_spec(field, metadata, &initials)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let digest = blake3::hash(source.as_bytes()).to_hex();
    let stem = (0..)
        .map(|index| format!("vesper_cli_{digest}_{index}_"))
        .find(|prefix| !source.contains(prefix))
        .expect("finite source cannot occupy every prefix");
    let prefix = format!("__{stem}");
    // Type aliases start with an uppercase character in Vesper source.
    let type_prefix = format!("V{stem}");
    let mut imports = String::from("use @vesper-std/cli::{");
    for alias in ALIASES {
        let binding = if alias.as_bytes()[0].is_ascii_uppercase() {
            format!("{type_prefix}{alias}")
        } else {
            format!("{prefix}{alias}")
        };
        write!(imports, "{alias} as {binding}, ").unwrap();
    }
    imports.push_str("}; ");
    if fields
        .iter()
        .any(|field| matches!(field.kind, ValueKind::OsString))
    {
        write!(
            imports,
            "use @vesper-std/script::os_bytes as {prefix}os_bytes; "
        )
        .unwrap();
    }
    let header = lexer::script_header_end(source);
    let mut edits = vec![(header..header, imports)];
    edits.extend(
        blank
            .into_iter()
            .map(|span| (span.clone(), stripped[span].to_owned())),
    );
    let name = tokens
        .windows(2)
        .find(|pair| {
            pair[0].kind == K::Fn
                && pair[0].span.start >= entry.span.start
                && pair[1].span.end < entry.span.end
                && &source[pair[1].span.clone()] == ENTRY
        })
        .expect("parsed function has a name token")[1]
        .span
        .clone();
    edits.push((name, format!("{prefix}{ENTRY}")));
    edits.sort_by_key(|(span, _)| (span.start, span.end));
    let mut lowered = Lowered::default();
    let mut at = 0;
    for (span, replacement) in edits {
        lowered.push(&source[at..span.start], at..span.start, true);
        lowered.push(&replacement, span.clone(), false);
        at = span.end;
    }
    lowered.push(&source[at..], at..source.len(), true);
    let help = usage(&preceding_docs(source, attr_span.start), &fields);
    let wrapper = wrapper(&prefix, &type_prefix, entry, config, &help, &fields);
    lowered.push(&wrapper, attr_span.clone(), false);
    if lowered.text.len() > lexer::HARD_SOURCE_BYTES {
        return Err(diagnostic(
            attr_span,
            "expanded @cli source exceeds the compiler source limit",
        ));
    }
    Ok(Some(lowered))
}
