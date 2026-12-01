//! The Vesper build of the hygiene core: thin adapters from the host's
//! types to the Vesper library `forge` (`vesper/`, self-hosting wave SH1
//! lane 14, #1157) through the generated binding (`port/binding.rs`).
//!
//! The host stays in Rust. Each adapter flattens what its kernel reads into
//! word tables, runs the kernel, and replays the identities the kernel
//! minted (joined path symbols, scopes, binders) on the host in the order
//! the Rust code mints them, so both builds leave the host in the same
//! state on success and on every error.

use std::collections::BTreeSet;

use crate::error::{ForgeError, IdentityKind};
use crate::host::HygieneHost;
use crate::identity::{BinderId, ScopeId, ScopeSet, Symbol};
use crate::registry::{DefId, DefKind, PackageId, Visibility};
use crate::resolve::{BinderInfo, EmittedOperation, OperationKind, Resolution, ResolvedRef};
use crate::syntax::{Path, Term};
use crate::token::{Delim, HostToken, Origin, TokenKind};

// Generated and committed, but kept outside src/ so formatters, which
// check every file under src/, never reflow it (see the porting recipe).
#[allow(unsafe_code, missing_docs, clippy::all)]
#[rustfmt::skip]
#[path = "../port/binding.rs"]
mod binding;

/// The implementation the crate was built with.
pub const IMPLEMENTATION: &str = "vesper";

pub(crate) fn live_allocations() -> i64 {
    binding::live_allocations()
}

// The kernels' word encodings mirror the enums and constants of
// vesper/src/util.ves, lib.ves and resolve.ves: `Enum::Variant` there is
// `ENUM_VARIANT` here.

// Token kinds (`Tk`). A closing delimiter's kind is its opening one's plus
// `TK_CLOSE`.
const TK_IDENT: u64 = 1;
const TK_PUNCT: u64 = 2;
const TK_INT: u64 = 3;
const TK_STR: u64 = 4;
const TK_OPEN_PAREN: u64 = 5;
const TK_OPEN_BRACKET: u64 = 6;
const TK_OPEN_BRACE: u64 = 7;
const TK_CLOSE: u64 = 3;

// Definition kinds (`DefKind`) and visibilities (`Vis`) of a definition row.
const DEF_KIND_FUNCTION: u64 = 0;
const DEF_KIND_EFFECT: u64 = 1;
const DEF_KIND_EFFECT_OP: u64 = 2;
const DEF_KIND_HANDLER: u64 = 3;
const DEF_KIND_MACRO: u64 = 4;
const VIS_PUBLIC: u64 = 0;
const VIS_PACKAGE: u64 = 1;

// The error codes of `fg_delimiters`, `fg_parse` and `fg_resolve` (`Code`;
// 0 is success). `Code::Parse` and `Code::Parameter` take the last arm of
// their matches.
const CODE_OK: u64 = 0;
const CODE_DEPTH: u64 = 1;
const CODE_UNBALANCED: u64 = 2;
const CODE_EXHAUSTED: u64 = 4;
const CODE_PRERESOLVED_BINDER: u64 = 5;
const CODE_MIXED_PATH: u64 = 6;
const CODE_UNBOUND: u64 = 7;
const CODE_AMBIGUOUS: u64 = 8;
const CODE_WRONG_KIND: u64 = 9;
const CODE_EXPECTED_GLOBAL: u64 = 10;
const CODE_UNKNOWN_DEFINITION: u64 = 11;
const CODE_UNKNOWN_PACKAGE: u64 = 12;
const CODE_NOT_A_DEPENDENCY: u64 = 13;
const CODE_PRIVATE: u64 = 14;
const CODE_PRINTED_MISMATCH: u64 = 15;

// Term node tags (`Node`): post-order out of `fg_parse`, pre-order in `w`.
const NODE_REF: u64 = 1;
const NODE_LIT: u64 = 2;
const NODE_LET: u64 = 3;
const NODE_CALL: u64 = 4;
const NODE_HANDLE: u64 = 5;
const NODE_BLOCK: u64 = 6;

/// A token's kind code (`Tk`).
fn kind(k: TokenKind) -> u64 {
    match k {
        TokenKind::Ident => TK_IDENT,
        TokenKind::Punct => TK_PUNCT,
        TokenKind::Int => TK_INT,
        TokenKind::Str => TK_STR,
        TokenKind::Open(Delim::Paren) => TK_OPEN_PAREN,
        TokenKind::Open(Delim::Bracket) => TK_OPEN_BRACKET,
        TokenKind::Open(Delim::Brace) => TK_OPEN_BRACE,
        TokenKind::Close(Delim::Paren) => TK_OPEN_PAREN + TK_CLOSE,
        TokenKind::Close(Delim::Bracket) => TK_OPEN_BRACKET + TK_CLOSE,
        TokenKind::Close(Delim::Brace) => TK_OPEN_BRACE + TK_CLOSE,
    }
}

fn w(x: usize) -> u64 {
    x as u64
}

fn u(x: u64) -> usize {
    x as usize
}

fn def(package: u64, item: u64) -> DefId {
    DefId {
        package: PackageId(package as u32),
        item: item as u32,
    }
}

fn def_kind(k: u64) -> DefKind {
    match k {
        DEF_KIND_FUNCTION => DefKind::Function,
        DEF_KIND_EFFECT => DefKind::Effect,
        DEF_KIND_EFFECT_OP => DefKind::EffectOp,
        DEF_KIND_HANDLER => DefKind::Handler,
        _ => DefKind::Macro,
    }
}

fn def_kind_code(k: DefKind) -> u64 {
    match k {
        DefKind::Function => DEF_KIND_FUNCTION,
        DefKind::Effect => DEF_KIND_EFFECT,
        DefKind::EffectOp => DEF_KIND_EFFECT_OP,
        DefKind::Handler => DEF_KIND_HANDLER,
        DefKind::Macro => DEF_KIND_MACRO,
    }
}

fn depth_error(max_depth: usize) -> ForgeError {
    ForgeError::QuoteLimit {
        what: "nesting depth",
        limit: max_depth,
    }
}

/// `check_delimiters`.
pub(crate) fn check_delimiters(tokens: &[HostToken], max_depth: usize) -> Result<(), ForgeError> {
    let kinds: Vec<u64> = tokens.iter().map(|t| kind(t.kind)).collect();
    match binding::fg_delimiters(&kinds, w(max_depth)) {
        CODE_OK => Ok(()),
        CODE_DEPTH => Err(depth_error(max_depth)),
        e => Err(ForgeError::UnbalancedDelimiters {
            token: u(e - CODE_UNBALANCED),
        }),
    }
}

/// The first `Want` code; `fg_parse` reports what it expected as `Want`
/// codes counted from it.
const WANT_END: u64 = 1;

/// The `expected` texts of `ForgeError::Parse`, by `Want` code from
/// `WANT_END`.
const EXPECTED: [&str; 8] = [
    "end of input",
    "=",
    ";",
    "with",
    ")",
    "}",
    "{",
    "identifier",
];

// `fg_parse`'s result header: error, e1, e2, paths, path words.
const PARSE_ERROR: usize = 0;
const PARSE_E1: usize = 1;
const PARSE_E2: usize = 2;
const PARSE_PATHS: usize = 3;
const PARSE_HEADER: usize = 5;

/// Words of a token row of `fg_parse` (`Row`): kind, text start, text len.
const ROW_WORDS: usize = 3;

// Words of a post-order node out of `fg_parse`: a tag and one operand, or a
// call's or a handle's tag and three operands (`Call` in resolve.ves).
const NODE_WORDS: usize = 2;
const CALL_OPEN: usize = 1;
const CALL_CLOSE: usize = 2;
const CALL_NARGS: usize = 3;
const CALL_WORDS: usize = 4;
const HANDLE_KEYWORD: usize = 1;
const HANDLE_EFFECT: usize = 2;
const HANDLE_HANDLER: usize = 3;
const HANDLE_WORDS: usize = 4;

/// `check_delimiters` followed by `syntax::parse`.
pub(crate) fn check_and_parse(
    host: &mut HygieneHost,
    tokens: &[HostToken],
) -> Result<Term, ForgeError> {
    let max_depth = host.quote_limits.max_depth;
    let mut rows = Vec::with_capacity(tokens.len() * ROW_WORDS);
    let mut text = Vec::new();
    for t in tokens {
        let s = host.text(t.text).as_bytes();
        rows.extend([kind(t.kind), w(text.len()), w(s.len())]);
        text.extend_from_slice(s);
    }
    let out = binding::fg_parse(&rows, &text, w(max_depth));
    let (err, e1, e2) = (out[PARSE_ERROR], out[PARSE_E1], out[PARSE_E2]);
    // Intern every finished path in creation order, as the parser does,
    // then report the error the parse stopped at (a failed delimiter check
    // finishes no path).
    let mut at = PARSE_HEADER;
    let mut paths = Vec::with_capacity(u(out[PARSE_PATHS]));
    let mut joined = String::new();
    for _ in 0..out[PARSE_PATHS] {
        let n = u(out[at]);
        let toks: Vec<usize> = out[at + 1..at + 1 + n].iter().map(|&t| u(t)).collect();
        at += 1 + n;
        joined.clear();
        for (i, &t) in toks.iter().enumerate() {
            if i > 0 {
                joined.push_str("::");
            }
            joined.push_str(host.text(tokens[t].text));
        }
        let symbol = host.intern(&joined)?;
        paths.push(Path {
            tokens: toks,
            symbol,
        });
    }
    match err {
        CODE_OK => {}
        CODE_DEPTH => return Err(depth_error(max_depth)),
        CODE_UNBALANCED => return Err(ForgeError::UnbalancedDelimiters { token: u(e1) }),
        _ => {
            return Err(ForgeError::Parse {
                token: u(e1),
                expected: EXPECTED[u(e2 - WANT_END)],
            });
        }
    }
    let mut stack: Vec<Term> = Vec::new();
    let pop = |stack: &mut Vec<Term>| stack.pop().expect("post-order term");
    while at < out.len() {
        match out[at] {
            NODE_REF => {
                stack.push(Term::Ref(paths[u(out[at + 1])].clone()));
                at += NODE_WORDS;
            }
            NODE_LIT => {
                stack.push(Term::Lit(u(out[at + 1])));
                at += NODE_WORDS;
            }
            NODE_LET => {
                let body = pop(&mut stack);
                let value = pop(&mut stack);
                stack.push(Term::Let {
                    binder: u(out[at + 1]),
                    value: Box::new(value),
                    body: Box::new(body),
                });
                at += NODE_WORDS;
            }
            NODE_CALL => {
                let nargs = u(out[at + CALL_NARGS]);
                let args = stack.split_off(stack.len() - nargs);
                let callee = pop(&mut stack);
                stack.push(Term::Call {
                    callee: Box::new(callee),
                    open: u(out[at + CALL_OPEN]),
                    close: u(out[at + CALL_CLOSE]),
                    args,
                });
                at += CALL_WORDS;
            }
            NODE_HANDLE => {
                let body = pop(&mut stack);
                stack.push(Term::Handle {
                    keyword: u(out[at + HANDLE_KEYWORD]),
                    effect: paths[u(out[at + HANDLE_EFFECT])].clone(),
                    handler: paths[u(out[at + HANDLE_HANDLER])].clone(),
                    body: Box::new(body),
                });
                at += HANDLE_WORDS;
            }
            _ => {
                let n = u(out[at + 1]);
                let items = stack.split_off(stack.len() - n);
                stack.push(Term::Block(items));
                at += NODE_WORDS;
            }
        }
    }
    debug_assert_eq!(stack.len(), 1);
    Ok(pop(&mut stack))
}

fn encode_path(p: &Path, out: &mut Vec<u64>) {
    out.push(w(p.tokens.len()));
    out.extend(p.tokens.iter().map(|&t| w(t)));
    out.push(u64::from(p.symbol.0));
}

fn encode_term(t: &Term, out: &mut Vec<u64>) {
    match t {
        Term::Ref(p) => {
            out.push(NODE_REF);
            encode_path(p, out);
        }
        Term::Lit(i) => out.extend([NODE_LIT, w(*i)]),
        Term::Let {
            binder,
            value,
            body,
        } => {
            out.extend([NODE_LET, w(*binder)]);
            encode_term(value, out);
            encode_term(body, out);
        }
        Term::Call {
            callee,
            open,
            close,
            args,
        } => {
            out.extend([NODE_CALL, w(*open), w(*close), w(args.len())]);
            encode_term(callee, out);
            for a in args {
                encode_term(a, out);
            }
        }
        Term::Handle {
            keyword,
            effect,
            handler,
            body,
        } => {
            out.extend([NODE_HANDLE, w(*keyword)]);
            encode_path(effect, out);
            encode_path(handler, out);
            encode_term(body, out);
        }
        Term::Block(items) => {
            out.extend([NODE_BLOCK, w(items.len())]);
            for i in items {
                encode_term(i, out);
            }
        }
    }
}

// The header of the host table `g` (`G`) and the widths of its rows
// (`Global`, `Package`; `Def` for the definition rows of `g` and `w`).
const G_GLOBALS: usize = 0;
const G_GLOBAL_BASE: usize = 1;
const G_DEFS: usize = 2;
const G_DEF_BASE: usize = 3;
const G_PACKAGES: usize = 4;
const G_PACKAGE_BASE: usize = 5;
const G_HEADER: usize = 6;
const GLOBAL_WORDS: usize = 5;
const PACKAGE_WORDS: usize = 3;
const DEF_WORDS: usize = 6;

/// The resolver kernel's host table: the globals, their definitions and
/// the registry's packages (layout in vesper/src/resolve.ves), for a host
/// with `globals` globals.
#[derive(Debug)]
pub(crate) struct HostTables {
    globals: usize,
    words: Vec<u64>,
    text: Vec<u8>,
    defs: Vec<DefId>,
}

fn host_tables(host: &HygieneHost) -> HostTables {
    let defs: Vec<DefId> = host
        .globals
        .iter()
        .map(|g| g.def)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .filter(|&d| host.registry.definition(d).is_some())
        .collect();
    let packages: Vec<_> = host.registry.packages().collect();
    let mut words = vec![0u64; G_HEADER];
    let mut text = Vec::new();
    words[G_GLOBALS] = w(host.globals.len());
    words[G_GLOBAL_BASE] = w(words.len());
    let global_base = words.len();
    words.resize(global_base + host.globals.len() * GLOBAL_WORDS, 0);
    words[G_DEFS] = w(defs.len());
    words[G_DEF_BASE] = w(words.len());
    for &d in &defs {
        let info = host.registry.definition(d).expect("registered definition");
        words.extend(def_row(info, &mut text));
    }
    words[G_PACKAGES] = w(packages.len());
    words[G_PACKAGE_BASE] = w(words.len());
    let pkg_base = words.len();
    words.resize(pkg_base + packages.len() * PACKAGE_WORDS, 0);
    for (i, g) in host.globals.iter().enumerate() {
        let f = w(words.len());
        words.extend(g.scopes.iter().map(|s| u64::from(s.index)));
        let row = global_base + i * GLOBAL_WORDS;
        words[row..row + GLOBAL_WORDS].copy_from_slice(&[
            u64::from(g.symbol.0),
            f,
            w(g.scopes.len()),
            u64::from(g.def.package.0),
            u64::from(g.def.item),
        ]);
    }
    for (i, p) in packages.iter().enumerate() {
        let f = w(words.len());
        words.extend(p.dependencies.iter().map(|d| u64::from(d.0)));
        let row = pkg_base + i * PACKAGE_WORDS;
        words[row..row + PACKAGE_WORDS].copy_from_slice(&[
            u64::from(p.id.0),
            f,
            w(p.dependencies.len()),
        ]);
    }
    HostTables {
        globals: host.globals.len(),
        words,
        text,
        defs,
    }
}

fn def_row(info: &crate::registry::DefInfo, text: &mut Vec<u8>) -> [u64; DEF_WORDS] {
    let vis = match info.visibility {
        Visibility::Public => VIS_PUBLIC,
        Visibility::Package => VIS_PACKAGE,
    };
    let row = [
        u64::from(info.id.package.0),
        u64::from(info.id.item),
        def_kind_code(info.kind),
        vis,
        w(text.len()),
        w(info.path.len()),
    ];
    text.extend_from_slice(info.path.as_bytes());
    row
}

// The header of the resolver's input table `w` (`W`) and the widths of its
// token and origin rows (`Token`, `Origin`).
const W_MAX_DEPTH: usize = 0;
const W_NEXT_SCOPE: usize = 1;
const W_SCOPE_LIMIT: usize = 2;
const W_NEXT_BINDER: usize = 3;
const W_BINDER_LIMIT: usize = 4;
const W_TOKENS: usize = 5;
const W_TOKEN_BASE: usize = 6;
const W_ORIGINS: usize = 7;
const W_ORIGIN_BASE: usize = 8;
const W_DEFS: usize = 11;
const W_DEF_BASE: usize = 12;
const W_PARAMS: usize = 15;
const W_PARAM_BASE: usize = 16;
const W_TERM: usize = 17;
const W_HEADER: usize = 18;
const TOKEN_WORDS: usize = 10;
const ORIGIN_WORDS: usize = 2;
/// Words reserved per token for `w`: its row and the runs that follow it.
const TOKEN_CAPACITY_WORDS: usize = 16;
/// The emitting package of an origin the host cannot attribute.
const NO_PACKAGE: PackageId = PackageId(u32::MAX);

// The header of `fg_resolve`'s result (`Out`).
const OUT_ERROR: usize = 0;
const OUT_SCOPES: usize = 1;
const OUT_BINDERS: usize = 2;
const OUT_E1: usize = 3;
const OUT_E2: usize = 4;
const OUT_E3: usize = 5;
const OUT_E4: usize = 6;
const OUT_EXTRA: usize = 7;
const OUT_WORDS: usize = 8;

// The records of `fg_resolve`'s result (`Rec`; `Rec::Operation` takes the
// last arm) and their fixed words, tag included: a binder's before its
// scopes, a reference's, and an operation's before its origins.
const REC_BINDER: u64 = 1;
const REC_REFERENCE: u64 = 2;
const BINDER_WORDS: usize = 4;
const REFERENCE_WORDS: usize = 7;
const OPERATION_WORDS: usize = 8;
// An operation record's kind (`Op`; `Op::IndirectCall` takes the last arm).
const OP_USE: u64 = 1;
const OP_HANDLER: u64 = 2;
// A resolution's tag (`Tag`; `Tag::Global` takes the last arm), and the
// words of an ambiguous candidate (`Triple`): tag, a, b.
const TAG_LOCAL: u64 = 0;
const TRIPLE_WORDS: usize = 3;
/// The identity kind of `Code::Exhausted` that is a scope (`Identity`);
/// otherwise it is a binder.
const IDENTITY_SCOPE: u64 = 0;
/// The `Code::Parameter` detail of a parameter index with no token;
/// otherwise the parameter is not a distinct source identifier.
const PARAMETER_MISSING: u64 = 0;

/// What the resolver kernel returns on success.
pub(crate) struct Resolved {
    pub(crate) binders: Vec<BinderInfo>,
    pub(crate) references: Vec<ResolvedRef>,
    pub(crate) operations: Vec<EmittedOperation>,
}

/// `check_delimiters` followed by the `Resolver` over validated tokens.
pub(crate) fn check_and_resolve(
    host: &mut HygieneHost,
    tokens: &[HostToken],
    term: &Term,
    parameters: &[usize],
) -> Result<Resolved, ForgeError> {
    if host
        .port_tables
        .as_ref()
        .is_none_or(|t| t.globals != host.globals.len())
    {
        host.port_tables = Some(host_tables(host));
    }
    let tables = host.port_tables.take().expect("host tables");
    let result = resolve_with(host, &tables, tokens, term, parameters);
    host.port_tables = Some(tables);
    result
}

fn resolve_with(
    host: &mut HygieneHost,
    tables: &HostTables,
    tokens: &[HostToken],
    term: &Term,
    parameters: &[usize],
) -> Result<Resolved, ForgeError> {
    let max_depth = host.quote_limits.max_depth;
    let mut origins: Vec<Origin> = tokens.iter().map(|t| t.origin).collect();
    origins.sort_unstable();
    origins.dedup();
    let origin_index = |o: Origin| w(origins.binary_search(&o).expect("token origin"));
    // Claimed definitions outside the host table.
    let mut claimed: Vec<DefId> = tokens
        .iter()
        .filter_map(|t| t.claimed_def)
        .filter(|d| tables.defs.binary_search(d).is_err())
        .collect();
    claimed.sort_unstable();
    claimed.dedup();

    let text_len: usize = tokens.iter().map(|t| host.text(t.text).len()).sum();
    let mut text = Vec::with_capacity(text_len);
    let mut words = Vec::with_capacity(
        W_HEADER + tokens.len() * TOKEN_CAPACITY_WORDS + origins.len() * ORIGIN_WORDS,
    );
    words.resize(W_HEADER, 0);
    let (next_scope, scope_limit) = host.scope_counter();
    let (next_binder, binder_limit) = host.binder_counter();
    words[W_MAX_DEPTH] = w(max_depth);
    words[W_NEXT_SCOPE] = u64::from(next_scope);
    words[W_SCOPE_LIMIT] = u64::from(scope_limit);
    words[W_NEXT_BINDER] = u64::from(next_binder);
    words[W_BINDER_LIMIT] = u64::from(binder_limit);
    let tok_base = words.len();
    words[W_TOKENS] = w(tokens.len());
    words[W_TOKEN_BASE] = w(tok_base);
    words.resize(tok_base + tokens.len() * TOKEN_WORDS, 0);
    words[W_ORIGINS] = w(origins.len());
    words[W_ORIGIN_BASE] = w(words.len());
    for &o in &origins {
        let rank = match o {
            Origin::Source { .. } => 0,
            Origin::Expansion(x) => u64::from(x.index) + 1,
        };
        let p = host.emitting_package(o).unwrap_or(NO_PACKAGE);
        words.extend([rank, u64::from(p.0)]);
    }
    words[W_DEFS] = w(claimed.len());
    words[W_DEF_BASE] = w(words.len());
    for &d in &claimed {
        if let Some(info) = host.registry.definition(d) {
            words.extend(def_row(info, &mut text));
        }
    }
    // Claims of unknown definitions have no row.
    words[W_DEFS] = (w(words.len()) - words[W_DEF_BASE]) / w(DEF_WORDS);
    words[W_PARAMS] = w(parameters.len());
    words[W_PARAM_BASE] = w(words.len());
    words.extend(parameters.iter().map(|&p| w(p)));
    words[W_TERM] = w(words.len());
    encode_term(term, &mut words);
    for (i, t) in tokens.iter().enumerate() {
        let f = w(words.len());
        words.extend(t.scopes.iter().map(|s| u64::from(s.index)));
        let s = host.text(t.text).as_bytes();
        let (claim, cp, ci) = match t.claimed_def {
            Some(d) => (1, u64::from(d.package.0), u64::from(d.item)),
            None => (0, 0, 0),
        };
        let row = tok_base + i * TOKEN_WORDS;
        words[row..row + TOKEN_WORDS].copy_from_slice(&[
            kind(t.kind),
            u64::from(t.text.0),
            origin_index(t.origin),
            claim,
            cp,
            ci,
            f,
            w(t.scopes.len()),
            w(text.len()),
            w(s.len()),
        ]);
        text.extend_from_slice(s);
    }

    let out = binding::fg_resolve(&words, &text, &tables.words, &tables.text);
    // Replay the identities the kernel minted.
    for _ in 0..out[OUT_SCOPES] {
        host.fresh_scope()?;
    }
    for _ in 0..out[OUT_BINDERS] {
        host.fresh_binder()?;
    }
    let (e1, e2, e3, e4) = (out[OUT_E1], out[OUT_E2], out[OUT_E3], out[OUT_E4]);
    let extra = &out[out.len() - u(out[OUT_EXTRA])..];
    let res = |tag: u64, a: u64, b: u64| match tag {
        TAG_LOCAL => Resolution::Local(BinderId(a as u32)),
        _ => Resolution::Global(def(a, b)),
    };
    let name = |host: &HygieneHost, s: u64| host.text(Symbol(s as u32)).to_owned();
    match out[OUT_ERROR] {
        CODE_OK => {}
        CODE_DEPTH => return Err(depth_error(max_depth)),
        CODE_UNBALANCED => return Err(ForgeError::UnbalancedDelimiters { token: u(e1) }),
        CODE_EXHAUSTED => {
            return Err(ForgeError::IdentityExhausted {
                kind: if e1 == IDENTITY_SCOPE {
                    IdentityKind::Scope
                } else {
                    IdentityKind::Binder
                },
                limit: e2 as u32,
            });
        }
        CODE_PRERESOLVED_BINDER => {
            return Err(ForgeError::PreResolvedBinder {
                token: u(e1),
                def: def(e2, e3),
            });
        }
        CODE_MIXED_PATH => return Err(ForgeError::MixedPath { token: u(e1) }),
        CODE_UNBOUND => {
            return Err(ForgeError::Unbound {
                token: u(e1),
                name: name(host, e2),
            });
        }
        CODE_AMBIGUOUS => {
            return Err(ForgeError::Ambiguous {
                token: u(e1),
                name: name(host, e2),
                candidates: extra
                    .chunks(TRIPLE_WORDS)
                    .map(|c| res(c[0], c[1], c[2]))
                    .collect(),
            });
        }
        CODE_WRONG_KIND => {
            return Err(ForgeError::WrongDefinitionKind {
                token: u(e1),
                def: def(e2, e3),
                expected: def_kind(e4),
            });
        }
        CODE_EXPECTED_GLOBAL => return Err(ForgeError::ExpectedGlobal { token: u(e1) }),
        CODE_UNKNOWN_DEFINITION => return Err(ForgeError::UnknownDefinition(def(e1, e2))),
        CODE_UNKNOWN_PACKAGE => return Err(ForgeError::UnknownPackage(PackageId(e1 as u32))),
        CODE_NOT_A_DEPENDENCY => {
            return Err(ForgeError::NotADependency {
                from: PackageId(e1 as u32),
                def: def(e2, e3),
            });
        }
        CODE_PRIVATE => {
            return Err(ForgeError::PrivateDefinition {
                from: PackageId(e1 as u32),
                def: def(e2, e3),
            });
        }
        CODE_PRINTED_MISMATCH => {
            let d = def(e1, e2);
            return Err(ForgeError::PrintedNameMismatch {
                def: d,
                printed: name(host, e3),
                registered: host
                    .registry
                    .definition(d)
                    .map(|i| i.path.clone())
                    .unwrap_or_default(),
            });
        }
        _ => {
            return Err(ForgeError::Parse {
                token: u(e1),
                expected: if e2 == PARAMETER_MISSING {
                    "source parameter identifier"
                } else {
                    "distinct source parameter identifier"
                },
            });
        }
    }
    let session = host.session();
    let scope_set = |runs: &[u64]| {
        let mut s = ScopeSet::new();
        for &i in runs {
            s.insert(ScopeId {
                session,
                index: i as u32,
            });
        }
        s
    };
    let mut binders = Vec::new();
    let mut references = Vec::new();
    let mut operations = Vec::new();
    let mut at = OUT_WORDS;
    while at < out.len() {
        match out[at] {
            REC_BINDER => {
                let &[id, token, k] = &out[at + 1..at + BINDER_WORDS] else {
                    unreachable!("binder record")
                };
                let (token, k) = (u(token), u(k));
                let t = &tokens[token];
                binders.push(BinderInfo {
                    id: BinderId(id as u32),
                    token,
                    name: host.text(t.text).to_owned(),
                    origin: t.origin,
                    scopes: scope_set(&out[at + BINDER_WORDS..at + BINDER_WORDS + k]),
                });
                at += BINDER_WORDS + k;
            }
            REC_REFERENCE => {
                let &[token, symbol, tag, a, b, pre_resolved] = &out[at + 1..at + REFERENCE_WORDS]
                else {
                    unreachable!("reference record")
                };
                references.push(ResolvedRef {
                    token: u(token),
                    name: name(host, symbol),
                    origin: tokens[u(token)].origin,
                    resolution: res(tag, a, b),
                    pre_resolved: pre_resolved != 0,
                });
                at += REFERENCE_WORDS;
            }
            _ => {
                let &[op, a, b, c, d, token, k] = &out[at + 1..at + OPERATION_WORDS] else {
                    unreachable!("operation record")
                };
                let kind = match op {
                    OP_USE => OperationKind::Use { def: def(a, b) },
                    OP_HANDLER => OperationKind::Handler {
                        effect: def(a, b),
                        handler: def(c, d),
                    },
                    _ => OperationKind::IndirectCall,
                };
                let k = u(k);
                operations.push(EmittedOperation {
                    kind,
                    token: u(token),
                    origins: out[at + OPERATION_WORDS..at + OPERATION_WORDS + k]
                        .iter()
                        .map(|&o| origins[u(o)])
                        .collect(),
                });
                at += OPERATION_WORDS + k;
            }
        }
    }
    Ok(Resolved {
        binders,
        references,
        operations,
    })
}

// `fg_requirements`: the operation kinds it takes and the edge tags of its
// graph table (`op_kind` and `ek` in authority.ves).
const AUTH_OP_USE: u64 = 0;
const AUTH_OP_HANDLER: u64 = 1;
const EDGE_CALL: u64 = 0;
const EDGE_HANDLER: u64 = 1;
const EDGE_UNRESOLVED: u64 = 2;
// Its result: a code, then on success a count of (authority, path) records
// from `REQ_RECORDS`, or the faulting definition, the unresolved edge's
// note and the path to it (an unresolved edge, code 4, takes the last
// arm). A path is a count of (package, item) steps.
const REQ_CODE: usize = 0;
const REQ_OK: u64 = 0;
const REQ_UNKNOWN_CALLEE: u64 = 1;
const REQ_MISSING_NODE: u64 = 2;
const REQ_MISSING_HANDLER_RULE: u64 = 3;
const REQ_COUNT: usize = 1;
const REQ_RECORDS: usize = 2;
const FAULT_PACKAGE: usize = 1;
const FAULT_ITEM: usize = 2;
const FAULT_PATH: usize = 3;
const UNRESOLVED_NOTE: usize = 3;
const UNRESOLVED_PATH: usize = 4;
const PATH_STEP_WORDS: usize = 2;

pub(crate) fn graph_requirements(
    graph: &crate::authority::AuthorityGraph,
    op: &OperationKind,
) -> Result<crate::authority::Requirements, crate::authority::GraphFault> {
    use crate::authority::{Authority, AuthorityNode, GraphEdge, GraphFault, Requirements};
    use std::collections::BTreeMap;

    let (op_kind, op_a, op_b, op_c, op_d) = match *op {
        OperationKind::Use { def } => (
            AUTH_OP_USE,
            u64::from(def.package.0),
            u64::from(def.item),
            0,
            0,
        ),
        OperationKind::Handler { effect, handler } => (
            AUTH_OP_HANDLER,
            u64::from(effect.package.0),
            u64::from(effect.item),
            u64::from(handler.package.0),
            u64::from(handler.item),
        ),
        OperationKind::IndirectCall => return Err(GraphFault::UnknownCallee),
    };

    let (nodes, handler_rules) = graph.raw_tables();
    let mut auth_list: Vec<Authority> = Vec::new();
    let mut auth_ids: BTreeMap<Authority, u64> = BTreeMap::new();
    let mut intern_auth = |a: &Authority| -> u64 {
        if let Some(&id) = auth_ids.get(a) {
            return id;
        }
        let id = auth_list.len() as u64;
        auth_list.push(a.clone());
        auth_ids.insert(a.clone(), id);
        id
    };
    let mut notes: Vec<String> = Vec::new();

    let mut words = Vec::new();
    words.push(nodes.len() as u64);
    words.push(handler_rules.len() as u64);
    for (&def_id, node) in nodes {
        let node: &AuthorityNode = node;
        words.push(u64::from(def_id.package.0));
        words.push(u64::from(def_id.item));
        words.push(node.direct.len() as u64);
        for a in &node.direct {
            words.push(intern_auth(a));
        }
        words.push(node.edges.len() as u64);
        for e in &node.edges {
            match e {
                GraphEdge::Call(c) => {
                    words.push(EDGE_CALL);
                    words.push(u64::from(c.package.0));
                    words.push(u64::from(c.item));
                }
                GraphEdge::Handler { effect, handler } => {
                    words.push(EDGE_HANDLER);
                    words.push(u64::from(effect.package.0));
                    words.push(u64::from(effect.item));
                    words.push(u64::from(handler.package.0));
                    words.push(u64::from(handler.item));
                }
                GraphEdge::Unresolved { note } => {
                    let nid = notes.len() as u64;
                    notes.push(note.clone());
                    words.push(EDGE_UNRESOLVED);
                    words.push(nid);
                }
            }
        }
    }
    for (&eff_id, auths) in handler_rules {
        words.push(u64::from(eff_id.package.0));
        words.push(u64::from(eff_id.item));
        words.push(auths.len() as u64);
        for a in auths {
            words.push(intern_auth(a));
        }
    }

    let out = binding::fg_requirements(&words, op_kind, op_a, op_b, op_c, op_d);
    let read_path = |at: &mut usize| -> Vec<DefId> {
        let len = u(out[*at]);
        *at += 1;
        let mut p = Vec::with_capacity(len);
        for _ in 0..len {
            p.push(def(out[*at], out[*at + 1]));
            *at += PATH_STEP_WORDS;
        }
        p
    };
    match out[REQ_CODE] {
        REQ_OK => {
            let n = u(out[REQ_COUNT]);
            let mut at = REQ_RECORDS;
            let mut reqs = Requirements::new();
            for _ in 0..n {
                let aid = u(out[at]);
                at += 1;
                let path = read_path(&mut at);
                reqs.insert(auth_list[aid].clone(), path);
            }
            Ok(reqs)
        }
        REQ_UNKNOWN_CALLEE => Err(GraphFault::UnknownCallee),
        REQ_MISSING_NODE => {
            let d = def(out[FAULT_PACKAGE], out[FAULT_ITEM]);
            let mut at = FAULT_PATH;
            Err(GraphFault::MissingNode {
                def: d,
                path: read_path(&mut at),
            })
        }
        REQ_MISSING_HANDLER_RULE => {
            let eff = def(out[FAULT_PACKAGE], out[FAULT_ITEM]);
            let mut at = FAULT_PATH;
            Err(GraphFault::MissingHandlerRule {
                effect: eff,
                path: read_path(&mut at),
            })
        }
        _ => {
            let d = def(out[FAULT_PACKAGE], out[FAULT_ITEM]);
            let nid = u(out[UNRESOLVED_NOTE]);
            let mut at = UNRESOLVED_PATH;
            Err(GraphFault::Unresolved {
                at: d,
                note: notes[nid].clone(),
                path: read_path(&mut at),
            })
        }
    }
}
