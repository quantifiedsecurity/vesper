//! Decode the strict source-macro records from the Vesper parser. Source
//! identity, token storage and ordinary AST construction remain host-owned.
use std::sync::OnceLock;

use super::*;

pub type MacroSourceRows = fn(&[u8], &[u64]) -> Vec<u64>;

static PARSER: OnceLock<MacroSourceRows> = OnceLock::new();

/// Install the parser used by the hybrid compiler.
///
/// # Safety
/// The callback must faithfully parse the provided source and limits. The
/// host uses the returned spans and invocation relations when granting macro
/// authority. In particular, a successful result must describe the actual
/// tokens, never inferred or fabricated source declarations.
pub unsafe fn install_macro_source_rows(parser: MacroSourceRows) -> Result<(), MacroSourceRows> {
    PARSER.set(parser)
}

pub(super) fn parse(source: &str, limits: Limits) -> Option<Result<MacroSource, Error>> {
    let parser = PARSER.get()?;
    Some(parse_with(source, limits, *parser))
}

fn parse_with(source: &str, limits: Limits, parser: MacroSourceRows) -> Result<MacroSource, Error> {
    let limits_words = [
        limits.max_source_bytes,
        limits.max_tokens,
        limits.max_macros,
        limits.max_functions,
        limits.max_invocations,
        limits.max_parameters,
        limits.max_depth,
        limits.max_metadata_bytes,
        limits.max_work,
    ]
    .map(|n| n as u64);
    let words = parser(source.as_bytes(), &limits_words);
    if let [code, start, end] = words.as_slice() {
        let kind = match code {
            1 => ErrorKind::InvalidLimits,
            2 => ErrorKind::Lexical,
            3 => ErrorKind::Syntax,
            4 => ErrorKind::Unsupported,
            5 => ErrorKind::UnknownMacro,
            6 => ErrorKind::Arity,
            7 => ErrorKind::DuplicateName,
            8 => ErrorKind::ForeignId,
            9 => ErrorKind::Allocation,
            10..=18 => ErrorKind::Budget(
                [
                    Resource::Source,
                    Resource::Tokens,
                    Resource::Macros,
                    Resource::Functions,
                    Resource::Invocations,
                    Resource::Parameters,
                    Resource::Depth,
                    Resource::Metadata,
                    Resource::Work,
                ][(*code - 10) as usize],
            ),
            _ => return Err(invalid_rows()),
        };
        let span = if (*start, *end) == (u64::MAX, u64::MAX) {
            None
        } else {
            Some(span(source, *start, *end)?)
        };
        return Err(Error::new(kind, span));
    }
    decode(source, limits, &words)
}

fn invalid_rows() -> Error {
    Error::new(ErrorKind::Syntax, None)
}

fn as_usize(n: u64) -> Result<usize, Error> {
    usize::try_from(n).map_err(|_| invalid_rows())
}

fn span(source: &str, start: u64, end: u64) -> Result<Span, Error> {
    let span = as_usize(start)?..as_usize(end)?;
    source.get(span.clone()).ok_or_else(invalid_rows)?;
    Ok(span)
}

fn take<'a, const WIDTH: usize>(
    input: &mut &'a [u64],
    count: u64,
) -> Result<&'a [[u64; WIDTH]], Error> {
    let count = as_usize(count)?
        .checked_mul(WIDTH)
        .ok_or_else(invalid_rows)?;
    let (rows, rest) = input.split_at_checked(count).ok_or_else(invalid_rows)?;
    *input = rest;
    Ok(rows.as_chunks::<WIDTH>().0)
}

fn select<const WIDTH: usize>(
    rows: &[[u64; WIDTH]],
    first: u64,
    count: u64,
) -> Result<&[[u64; WIDTH]], Error> {
    let start = as_usize(first)?;
    let end = start
        .checked_add(as_usize(count)?)
        .ok_or_else(invalid_rows)?;
    rows.get(start..end).ok_or_else(invalid_rows)
}

fn token_at(tokens: &[Token], offset: usize) -> Result<usize, Error> {
    tokens
        .binary_search_by_key(&offset, |t| t.span.start)
        .map_err(|_| invalid_rows())
}

fn tokens(source: &str, words: &[u64]) -> Result<Vec<Token>, Error> {
    let (&last, _) = words.split_last().ok_or_else(invalid_rows)?;
    let eof = source.len();
    if last != ((eof as u64) << 8) | K::Eof as u64
        || words.first().is_none_or(|word| word >> 8 != 0)
    {
        return Err(invalid_rows());
    }
    let mut tokens = Vec::with_capacity(words.len());
    for pair in words.windows(2) {
        let start = as_usize(pair[0] >> 8)?;
        let end = as_usize(pair[1] >> 8)?;
        let kind = K::from_wire(pair[0] as u8).ok_or_else(invalid_rows)?;
        // The first start is zero, and later starts are the previous end.
        if start >= end || !source.is_char_boundary(end) || matches!(kind, K::Error | K::Eof) {
            return Err(invalid_rows());
        }
        tokens.push(Token {
            kind,
            span: start..end,
        });
    }
    tokens.push(Token {
        kind: K::Eof,
        span: eof..eof,
    });
    Ok(tokens)
}

fn decode(source: &str, limits: Limits, words: &[u64]) -> Result<MacroSource, Error> {
    let [
        0,
        def_count,
        param_count,
        fn_count,
        name_count,
        inv_count,
        arg_count,
        token_count,
        body @ ..,
    ] = words
    else {
        return Err(invalid_rows());
    };
    let mut body = body;
    let defs = take::<8>(&mut body, *def_count)?;
    let params = take::<4>(&mut body, *param_count)?;
    let fns = take::<8>(&mut body, *fn_count)?;
    let names = take::<2>(&mut body, *name_count)?;
    let invs = take::<8>(&mut body, *inv_count)?;
    let args = take::<2>(&mut body, *arg_count)?;
    let (token_words, body) = body
        .split_at_checked(as_usize(*token_count)?)
        .ok_or_else(invalid_rows)?;
    let (supports, rest) = body.as_chunks::<2>();
    if !rest.is_empty() {
        return Err(invalid_rows());
    }
    let tokens = tokens(source, token_words)?;
    let source_hash = *blake3::hash(source.as_bytes()).as_bytes();

    let mut definitions = Vec::with_capacity(defs.len());
    for (index, &[ns, ne, qs, qe, ds, de, first, count]) in defs.iter().enumerate() {
        let parameters = select(params, first, count)?
            .iter()
            .map(|&[ns, ne, ps, pe]| {
                Ok(MacroParameter {
                    name_span: span(source, ns, ne)?,
                    span: span(source, ps, pe)?,
                    category: Category::Expr,
                })
            })
            .collect::<Result<_, Error>>()?;
        definitions.push(MacroDefinition {
            id: MacroId { source_hash, index },
            name_span: span(source, ns, ne)?,
            parameters,
            quote_span: span(source, qs, qe)?,
            span: span(source, ds, de)?,
        });
    }

    let mut support_items = Module::default();
    for &[start, end] in supports {
        let range = as_usize(start)?..as_usize(end)?;
        if range.is_empty() || range.end >= tokens.len() {
            return Err(invalid_rows());
        }
        let module = crate::parser::parse_source_item(source, &tokens, range, limits)?;
        support_items.items.extend(module.items);
        support_items.model_uses.extend(module.model_uses);
        support_items.trait_bounds.extend(module.trait_bounds);
    }

    let mut ordinary = support_items
        .items
        .iter()
        .filter_map(|item| {
            if let crate::ast::Item::Function(f) = item {
                Some(f)
            } else {
                None
            }
        })
        .peekable();
    let mut functions = Vec::with_capacity(fns.len());
    let mut parameter_names = Vec::with_capacity(fns.len());
    for (index, &[fs, fe, bs, be, first_inv, inv_len, first_name, name_len]) in
        fns.iter().enumerate()
    {
        let source_span = span(source, fs, fe)?;
        let body_span = span(source, bs, be)?;
        let header_first = token_at(&tokens, source_span.start)?;
        let brace = token_at(&tokens, body_span.start)?;
        // An ordinary function was already parsed with its whole body as a
        // support item. Recover its header from that AST and the name token.
        while ordinary
            .peek()
            .is_some_and(|f| f.span.start < source_span.start)
        {
            ordinary.next();
        }
        let header = if let Some(f) = ordinary.next_if(|f| f.span == source_span) {
            let name_span = tokens
                .get(header_first + 1..brace)
                .and_then(|tokens| tokens.iter().find(|t| !t.kind.trivia()))
                .ok_or_else(invalid_rows)?
                .span
                .clone();
            FunctionHeader {
                name: f.name.clone(),
                name_span,
                generics: f.generics.clone(),
                params: f.params.clone(),
                result: f.result.clone(),
                effects: f.effects.clone(),
                span: source_span.start..body_span.start,
            }
        } else {
            crate::parser::parse_source_header(source, &tokens, header_first..brace + 1, limits)?
        };
        select(invs, first_inv, inv_len)?;
        let first_inv = as_usize(first_inv)?;
        let invocations = (first_inv..first_inv + as_usize(inv_len)?)
            .map(|index| InvocationId { source_hash, index })
            .collect();
        parameter_names.push(
            select(names, first_name, name_len)?
                .iter()
                .map(|&[start, end]| span(source, start, end))
                .collect::<Result<_, Error>>()?,
        );
        functions.push(SourceFunction {
            id: FunctionId { source_hash, index },
            header,
            body_span,
            span: source_span,
            invocations,
        });
    }

    let mut invocations = Vec::with_capacity(invs.len());
    for (index, &[def, fun, ns, ne, start, end, first, count]) in invs.iter().enumerate() {
        let definition = definitions.get(as_usize(def)?).ok_or_else(invalid_rows)?;
        let function = functions.get(as_usize(fun)?).ok_or_else(invalid_rows)?;
        let arguments = select(args, first, count)?
            .iter()
            .map(|&[start, end]| span(source, start, end))
            .collect::<Result<_, Error>>()?;
        invocations.push(Invocation {
            id: InvocationId { source_hash, index },
            definition: definition.id,
            function: function.id,
            name_span: span(source, ns, ne)?,
            span: span(source, start, end)?,
            arguments,
        });
    }

    Ok(MacroSource {
        source: Arc::from(source),
        source_hash,
        tokens,
        definitions,
        functions,
        parameter_names,
        invocations,
        support_items,
    })
}
