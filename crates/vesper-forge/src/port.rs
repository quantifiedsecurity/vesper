//! The Vesper build of the hygiene core: thin adapters from the host's
//! types to the Vesper library `forge` (`vesper/`) through the generated
//! binding (`port/binding.rs`).
//!
//! The host is Rust. Each adapter flattens what its kernel reads into
//! word tables, runs the kernel, and replays the identities the kernel
//! minted (joined path symbols, scopes, binders) on the host in the order
//! the Rust code mints them, so both builds leave the host in the same
//! state on success and on every error.

use std::collections::BTreeSet;

use crate::authority::{Authority, AuthorityGrant};
use crate::error::{ForgeError, IdentityKind, SpliceFault};
use crate::host::{HygieneHost, InvocationSite};
use crate::identity::{BinderId, ExpansionId, ScopeId, ScopeSet, SessionId, SpliceHandle, Symbol};
use crate::registry::{DefId, DefKind, PackageId, Visibility};
use crate::resolve::{BinderInfo, EmittedOperation, OperationKind, Resolution, ResolvedRef};
use crate::syntax::{Path, Term};
use crate::token::{Delim, GeneratedToken, HostToken, Origin, QuoteLimits, TokenKind};
use crate::typed_quote::{LexClass, Token, TypedLimits};

// Generated and committed, but kept outside src/ so formatters, which
// check every file under src/, never reflow it (see the porting recipe).
#[allow(unsafe_code, missing_docs, clippy::all)]
#[rustfmt::skip]
#[path = "../port/binding.rs"]
mod binding;

// The authority closure and the authority gate (src/authority.rs).
mod authority;
pub(crate) use authority::{GraphCache, GraphTable, check_authority, graph_requirements};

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

fn token_kind(code: u64) -> TokenKind {
    match code {
        TK_IDENT => TokenKind::Ident,
        TK_INT => TokenKind::Int,
        TK_STR => TokenKind::Str,
        TK_OPEN_PAREN => TokenKind::Open(Delim::Paren),
        TK_OPEN_BRACKET => TokenKind::Open(Delim::Bracket),
        TK_OPEN_BRACE => TokenKind::Open(Delim::Brace),
        c if c == TK_OPEN_PAREN + TK_CLOSE => TokenKind::Close(Delim::Paren),
        c if c == TK_OPEN_BRACKET + TK_CLOSE => TokenKind::Close(Delim::Bracket),
        c if c == TK_OPEN_BRACE + TK_CLOSE => TokenKind::Close(Delim::Brace),
        _ => TokenKind::Punct,
    }
}

pub(crate) fn lex_ascii(src: &str) -> Vec<GeneratedToken> {
    const LEX_TRIPLE_WORDS: usize = 3;
    let raw = binding::fg_lex(src.as_bytes());
    let mut out = Vec::with_capacity(raw.len() / LEX_TRIPLE_WORDS);
    for triple in raw.as_chunks::<LEX_TRIPLE_WORDS>().0 {
        let kind = token_kind(triple[0]);
        let start = u(triple[1]);
        let end = u(triple[2]);
        out.push(GeneratedToken::new(kind, src[start..end].to_owned()));
    }
    out
}

const COUNTER_EXHAUSTED: u64 = u32::MAX as u64 + 1;

pub(crate) fn counter_mint(next: u32, limit: u32) -> Option<u32> {
    let res = binding::fg_counter_mint(u64::from(next), u64::from(limit));
    if res >= COUNTER_EXHAUSTED {
        None
    } else {
        Some(res as u32)
    }
}

#[cfg(test)]
pub(crate) fn counter_minted(index: u32, next: u32) -> bool {
    binding::fg_counter_minted(u64::from(index), u64::from(next))
}

pub(crate) fn registry_visible_from(
    from: PackageId,
    def: DefId,
    def_known: bool,
    from_known: bool,
    is_dep: bool,
    vis: Visibility,
) -> Result<(), ForgeError> {
    let vis_code = match vis {
        Visibility::Public => VIS_PUBLIC,
        Visibility::Package => VIS_PACKAGE,
    };
    let code = binding::fg_registry_visible_from(
        u64::from(from.0),
        u64::from(def.package.0),
        def_known,
        from_known,
        is_dep,
        vis_code,
    );
    match code {
        CODE_OK => Ok(()),
        CODE_UNKNOWN_DEFINITION => Err(ForgeError::UnknownDefinition(def)),
        CODE_UNKNOWN_PACKAGE => Err(ForgeError::UnknownPackage(from)),
        CODE_NOT_A_DEPENDENCY => Err(ForgeError::NotADependency { from, def }),
        _ => Err(ForgeError::PrivateDefinition { from, def }),
    }
}

pub(crate) fn registry_claim_error_code(err: &ForgeError) -> u64 {
    match err {
        ForgeError::UnknownDefinition(_) => CODE_UNKNOWN_DEFINITION,
        ForgeError::UnknownPackage(_) => CODE_UNKNOWN_PACKAGE,
        ForgeError::NotADependency { .. } => CODE_NOT_A_DEPENDENCY,
        ForgeError::PrivateDefinition { .. } => CODE_PRIVATE,
        _ => CODE_PRINTED_MISMATCH,
    }
}

pub(crate) fn registry_claim_matches_printed(printed_matches: bool) -> bool {
    binding::fg_registry_claim_valid(CODE_OK, printed_matches) == CODE_OK
}

const HOST_FOREIGN_SCOPE: u64 = 1;
const HOST_FORGED_SCOPE: u64 = 2;

const TOKEN_FORGED_SYMBOL: u64 = 1;
const TOKEN_UNKNOWN_PACKAGE: u64 = 2;
const TOKEN_FOREIGN_EXPANSION: u64 = 3;
const TOKEN_UNKNOWN_EXPANSION: u64 = 4;

pub(crate) const EXP_STATUS_MISSING: u64 = 0;
pub(crate) const EXP_STATUS_OPEN: u64 = 1;
pub(crate) const EXP_STATUS_FINISHED: u64 = 2;
pub(crate) const EXP_STATUS_FAILED: u64 = 3;

const SPLICE_FOREIGN: u64 = 1;
const SPLICE_STALE: u64 = 2;

pub(crate) fn host_validate_scope(
    s: ScopeId,
    host_session: SessionId,
    minted_next: u32,
) -> Result<(), ForgeError> {
    let code = binding::fg_host_validate_scope(
        s.session.0,
        u64::from(s.index),
        host_session.0,
        u64::from(minted_next),
    );
    match code {
        CODE_OK => Ok(()),
        HOST_FOREIGN_SCOPE => Err(ForgeError::ForeignScope(s)),
        HOST_FORGED_SCOPE => Err(ForgeError::ForgedScope(s)),
        _ => Err(ForgeError::ForgedScope(s)),
    }
}

pub(crate) fn host_validate_token_tail(
    t: &HostToken,
    symbols_len: usize,
    pkg_known: bool,
    host_session: SessionId,
    exp_status: u64,
) -> Result<(), ForgeError> {
    let (origin_is_exp, exp_id, exp_session, pkg) = match t.origin {
        Origin::Source { package } => (
            false,
            ExpansionId {
                session: host_session,
                index: 0,
            },
            0,
            package,
        ),
        Origin::Expansion(x) => (true, x, x.session.0, PackageId(0)),
    };
    let code = binding::fg_host_validate_token_tail(
        u64::from(t.text.0),
        symbols_len as u64,
        origin_is_exp,
        pkg_known,
        exp_session,
        host_session.0,
        exp_status,
    );
    match code {
        CODE_OK => Ok(()),
        TOKEN_FORGED_SYMBOL => Err(ForgeError::ForgedSymbol(t.text.0)),
        TOKEN_UNKNOWN_PACKAGE => Err(ForgeError::UnknownPackage(pkg)),
        TOKEN_FOREIGN_EXPANSION => Err(ForgeError::ForeignExpansion(exp_id)),
        TOKEN_UNKNOWN_EXPANSION => Err(ForgeError::UnknownExpansion(exp_id)),
        _ => Err(ForgeError::ExpansionNotFinished(exp_id)),
    }
}

pub(crate) fn host_check_splice(
    id: ExpansionId,
    h: SpliceHandle,
    host_session: SessionId,
    exp_exists: bool,
    nonce_exists: bool,
) -> Result<(), ForgeError> {
    let code = binding::fg_host_check_splice(
        h.session.0,
        h.expansion.session.0,
        u64::from(h.expansion.index),
        host_session.0,
        u64::from(id.index),
        exp_exists,
        nonce_exists,
    );
    match code {
        CODE_OK => Ok(()),
        SPLICE_FOREIGN => Err(ForgeError::Splice {
            fault: SpliceFault::Foreign,
            handle: h,
        }),
        SPLICE_STALE => Err(ForgeError::Splice {
            fault: SpliceFault::Stale,
            handle: h,
        }),
        _ => Err(ForgeError::Splice {
            fault: SpliceFault::Forged,
            handle: h,
        }),
    }
}

const BEGIN_UNKNOWN_DEFINITION: u64 = 1;
const BEGIN_NOT_A_MACRO: u64 = 2;
const BEGIN_UNKNOWN_PACKAGE: u64 = 3;
const BEGIN_FOREIGN_EXPANSION: u64 = 4;
const BEGIN_UNKNOWN_EXPANSION: u64 = 5;

pub(crate) fn host_check_begin_expansion(
    macro_def: DefId,
    def_known: bool,
    def_is_macro: bool,
    site: InvocationSite,
    pkg_known: bool,
    host_session: SessionId,
    parent_status: u64,
) -> Result<(), ForgeError> {
    let (site_is_exp, pkg, parent_id, parent_session) = match site {
        InvocationSite::Source(p) => (
            false,
            p,
            ExpansionId {
                session: host_session,
                index: 0,
            },
            0,
        ),
        InvocationSite::Expansion(parent) => (true, PackageId(0), parent, parent.session.0),
    };
    let code = binding::fg_host_check_begin_expansion(
        def_known,
        def_is_macro,
        site_is_exp,
        pkg_known,
        parent_session,
        host_session.0,
        parent_status,
    );
    match code {
        CODE_OK => Ok(()),
        BEGIN_UNKNOWN_DEFINITION => Err(ForgeError::UnknownDefinition(macro_def)),
        BEGIN_NOT_A_MACRO => Err(ForgeError::NotAMacro(macro_def)),
        BEGIN_UNKNOWN_PACKAGE => Err(ForgeError::UnknownPackage(pkg)),
        BEGIN_FOREIGN_EXPANSION => Err(ForgeError::ForeignExpansion(parent_id)),
        BEGIN_UNKNOWN_EXPANSION => Err(ForgeError::UnknownExpansion(parent_id)),
        _ => Err(ForgeError::ExpansionNotFinished(parent_id)),
    }
}

const QUOTE_BOUND_ITEMS: u64 = 1;
const QUOTE_BOUND_SPLICES: u64 = 2;
const QUOTE_BOUND_OUTPUT_TOKENS: u64 = 3;

pub(crate) fn host_check_quote_bounds(
    items_len: usize,
    splices: usize,
    out_len: usize,
    text_bytes: usize,
    lim: QuoteLimits,
) -> Result<(), ForgeError> {
    let code = binding::fg_host_check_quote_bounds(
        items_len as u64,
        lim.max_items as u64,
        splices as u64,
        lim.max_splices as u64,
        out_len as u64,
        lim.max_output_tokens as u64,
        text_bytes as u64,
        lim.max_text_bytes as u64,
    );
    match code {
        CODE_OK => Ok(()),
        QUOTE_BOUND_ITEMS => Err(ForgeError::QuoteLimit {
            what: "quotation items",
            limit: lim.max_items,
        }),
        QUOTE_BOUND_SPLICES => Err(ForgeError::QuoteLimit {
            what: "splices",
            limit: lim.max_splices,
        }),
        QUOTE_BOUND_OUTPUT_TOKENS => Err(ForgeError::QuoteLimit {
            what: "output tokens",
            limit: lim.max_output_tokens,
        }),
        _ => Err(ForgeError::QuoteLimit {
            what: "text bytes",
            limit: lim.max_text_bytes,
        }),
    }
}

const EXP_CHECK_FOREIGN: u64 = 1;
const EXP_CHECK_UNKNOWN: u64 = 2;

pub(crate) fn host_check_expansion_exists(
    x: ExpansionId,
    host_session: SessionId,
    exp_exists: bool,
) -> Result<(), ForgeError> {
    let code = binding::fg_host_check_expansion_exists(x.session.0, host_session.0, exp_exists);
    match code {
        CODE_OK => Ok(()),
        EXP_CHECK_FOREIGN => Err(ForgeError::ForeignExpansion(x)),
        _ => Err(ForgeError::UnknownExpansion(x)),
    }
}

pub(crate) fn host_check_expansion_open(
    id: ExpansionId,
    host_session: SessionId,
    exp_status: u64,
    typed_alive: bool,
) -> Result<(), ForgeError> {
    let code = binding::fg_host_check_expansion_open(
        id.session.0,
        host_session.0,
        exp_status,
        typed_alive,
    );
    match code {
        CODE_OK => Ok(()),
        EXP_CHECK_FOREIGN => Err(ForgeError::ForeignExpansion(id)),
        EXP_CHECK_UNKNOWN => Err(ForgeError::UnknownExpansion(id)),
        _ => Err(ForgeError::ExpansionClosed(id)),
    }
}

const REG_ADD_DUPLICATE: u64 = 1;

pub(crate) fn registry_check_add_package(
    id: PackageId,
    pkg_exists: bool,
) -> Result<(), ForgeError> {
    let code = binding::fg_registry_check_add_package(pkg_exists);
    match code {
        CODE_OK => Ok(()),
        REG_ADD_DUPLICATE => Err(ForgeError::DuplicateEntry {
            what: "package",
            id: id.to_string(),
        }),
        _ => Ok(()),
    }
}

pub(crate) fn registry_check_add_definition(
    id: DefId,
    pkg_exists: bool,
    def_exists: bool,
) -> Result<(), ForgeError> {
    let code = binding::fg_registry_check_add_definition(pkg_exists, def_exists);
    match code {
        CODE_OK => Ok(()),
        REG_ADD_DUPLICATE => Err(ForgeError::DuplicateEntry {
            what: "definition",
            id: id.to_string(),
        }),
        _ => Err(ForgeError::UnknownPackage(id.package)),
    }
}

pub(crate) fn check_schema(
    what: &'static str,
    found: u32,
    expected: u32,
) -> Result<(), ForgeError> {
    if binding::fg_check_schema(u64::from(found), u64::from(expected)) {
        Ok(())
    } else {
        Err(ForgeError::Schema {
            what,
            found,
            expected,
        })
    }
}

pub(crate) fn authority_check_duplicate(
    what: &'static str,
    id: impl std::fmt::Display,
    exists: bool,
) -> Result<(), ForgeError> {
    if binding::fg_authority_check_duplicate(exists) {
        Ok(())
    } else {
        Err(ForgeError::DuplicateEntry {
            what,
            id: id.to_string(),
        })
    }
}

pub(crate) fn host_check_package_known(
    package: PackageId,
    pkg_known: bool,
) -> Result<(), ForgeError> {
    if binding::fg_host_check_package_known(pkg_known) {
        Ok(())
    } else {
        Err(ForgeError::UnknownPackage(package))
    }
}

pub(crate) fn authority_grant_permits(grant: &AuthorityGrant, a: &Authority) -> bool {
    match grant {
        AuthorityGrant::Exact(g) => binding::fg_authority_grant_permits(
            false,
            u64::from(g.effect.package.0),
            u64::from(a.effect.package.0),
            g.effect.name == a.effect.name,
            g.args == a.args,
        ),
        AuthorityGrant::AnyArguments(e) => binding::fg_authority_grant_permits(
            true,
            u64::from(e.package.0),
            u64::from(a.effect.package.0),
            e.name == a.effect.name,
            false,
        ),
    }
}

pub(crate) fn quote_bound(n: usize, max: usize) -> bool {
    binding::fg_quote_bound(n as u64, max as u64)
}

pub(crate) fn quote_checked_add(a: usize, b: usize) -> Option<usize> {
    if binding::fg_quote_checked_add_ok(a as u64, b as u64, usize::MAX as u64) {
        Some(a + b)
    } else {
        None
    }
}

#[cfg(feature = "sandbox-transport")]
fn unpack_quote_answer(raw: u64) -> Option<usize> {
    if raw == 0 {
        None
    } else {
        usize::try_from(raw - 1).ok()
    }
}

#[cfg(feature = "sandbox-transport")]
pub(crate) fn quote_entry_valid(entry: &str, max_bytes: usize) -> bool {
    binding::fg_quote_entry_valid(entry.as_bytes(), max_bytes as u64)
}

#[cfg(feature = "sandbox-transport")]
pub(crate) fn quote_invocation_work(encoded: usize, scopes: usize) -> Option<usize> {
    unpack_quote_answer(binding::fg_quote_invocation_work(
        encoded as u64,
        scopes as u64,
        usize::MAX as u64,
    ))
}

#[cfg(feature = "sandbox-transport")]
#[allow(clippy::too_many_arguments)]
pub(crate) fn quote_invocation_metadata(
    tokens: usize,
    token_size: usize,
    slots: usize,
    slot_size: usize,
    args: usize,
    arg_size: usize,
    encoded: usize,
) -> Option<usize> {
    unpack_quote_answer(binding::fg_quote_invocation_metadata(
        tokens as u64,
        token_size as u64,
        slots as u64,
        slot_size as u64,
        args as u64,
        arg_size as u64,
        encoded as u64,
        usize::MAX as u64,
    ))
}

#[cfg(feature = "sandbox-transport")]
pub(crate) fn quote_outcome_work(n: usize, text: usize, scopes: usize) -> Option<usize> {
    unpack_quote_answer(binding::fg_quote_outcome_work(
        n as u64,
        text as u64,
        scopes as u64,
        usize::MAX as u64,
    ))
}

#[cfg(feature = "sandbox-transport")]
pub(crate) fn quote_outcome_metadata(items: usize, item_size: usize, text: usize) -> Option<usize> {
    unpack_quote_answer(binding::fg_quote_outcome_metadata(
        items as u64,
        item_size as u64,
        text as u64,
        usize::MAX as u64,
    ))
}

#[cfg(feature = "sandbox-transport")]
pub(crate) fn quote_outcome_charge(
    items_len: usize,
    gen_text_lens: &[u64],
    diag_msg_lens: &[u64],
) -> Option<usize> {
    unpack_quote_answer(binding::fg_quote_outcome_charge(
        items_len as u64,
        gen_text_lens,
        diag_msg_lens,
        usize::MAX as u64,
    ))
}

pub(crate) fn typed_limits_valid(lim: TypedLimits) -> bool {
    binding::fg_typed_limits_valid(
        lim.max_slots as u64,
        lim.max_input_tokens as u64,
        lim.max_input_bytes as u64,
        lim.max_output_tokens as u64,
        lim.max_output_bytes as u64,
        lim.max_scope_entries as u64,
        lim.max_slot_occurrences as u64,
        lim.max_depth as u64,
        lim.max_metadata_bytes as u64,
        lim.max_work as u64,
    )
}

const TYPED_BUDGET_EXHAUSTED: u64 = 0;

pub(crate) fn typed_budget_charge_work(remaining: usize, n: usize) -> Option<usize> {
    let res = binding::fg_typed_budget_charge_work(remaining as u64, n as u64);
    if res == TYPED_BUDGET_EXHAUSTED {
        None
    } else {
        Some((res - 1) as usize)
    }
}

pub(crate) fn typed_budget_metadata_ok(used: usize, n: usize, max_metadata_bytes: usize) -> bool {
    binding::fg_typed_budget_metadata_ok(used as u64, n as u64, max_metadata_bytes as u64)
}

const TYPED_PARSE_EXHAUSTED: u64 = 0;
const TYPED_PARSE_OVERFLOW: u64 = 1;
const TYPED_PARSE_OK_BASE: u64 = 2;

pub(crate) fn typed_budget_parse(remaining: usize, n: usize) -> Result<usize, bool> {
    let res = binding::fg_typed_budget_parse(remaining as u64, n as u64, usize::MAX as u64);
    match res {
        TYPED_PARSE_EXHAUSTED => Err(true),
        TYPED_PARSE_OVERFLOW => Err(false),
        _ => Ok((res - TYPED_PARSE_OK_BASE) as usize),
    }
}

#[cfg(feature = "sandbox-transport")]
const TK_CLOSE_PAREN: u64 = 8;
#[cfg(feature = "sandbox-transport")]
const TK_CLOSE_BRACKET: u64 = 9;

#[cfg(feature = "sandbox-transport")]
pub(crate) fn transport_kind_from_code(k: u64) -> TokenKind {
    match binding::fg_transport_kind_normalize(k) {
        TK_IDENT => TokenKind::Ident,
        TK_PUNCT => TokenKind::Punct,
        TK_INT => TokenKind::Int,
        TK_STR => TokenKind::Str,
        TK_OPEN_PAREN => TokenKind::Open(Delim::Paren),
        TK_OPEN_BRACKET => TokenKind::Open(Delim::Bracket),
        TK_OPEN_BRACE => TokenKind::Open(Delim::Brace),
        TK_CLOSE_PAREN => TokenKind::Close(Delim::Paren),
        TK_CLOSE_BRACKET => TokenKind::Close(Delim::Bracket),
        _ => TokenKind::Close(Delim::Brace),
    }
}

pub(crate) fn typed_budget_used(max_work: usize, remaining: usize) -> usize {
    binding::fg_typed_budget_used(max_work as u64, remaining as u64) as usize
}

pub(crate) fn typed_resolution_tail_work(
    remaining: usize,
    tokens_len: usize,
    parameters: usize,
    global_dups: usize,
    local_dups: usize,
    max_depth: usize,
) -> Result<usize, bool> {
    let res = binding::fg_typed_resolution_tail_work(
        remaining as u64,
        tokens_len as u64,
        parameters as u64,
        global_dups as u64,
        local_dups as u64,
        max_depth as u64,
        usize::MAX as u64,
    );
    match res {
        TYPED_PARSE_EXHAUSTED => Err(true),
        TYPED_PARSE_OVERFLOW => Err(false),
        _ => Ok((res - TYPED_PARSE_OK_BASE) as usize),
    }
}

pub(crate) const HEAD_OK: u64 = 0;
pub(crate) const HEAD_ERR_GLOBALS_CAP: u64 = 1;
pub(crate) const HEAD_ERR_WORK_OVERFLOW: u64 = 2;
pub(crate) const HEAD_ERR_WORK_EXHAUSTED: u64 = 3;
pub(crate) const HEAD_ERR_METADATA: u64 = 4;

pub(crate) fn typed_resolution_head_status(
    remaining: usize,
    globals: usize,
    max_input_tokens: usize,
    tokens_len: usize,
    ptr_size: usize,
    metadata_used: usize,
    max_metadata_bytes: usize,
) -> u64 {
    binding::fg_typed_resolution_head_status(
        remaining as u64,
        globals as u64,
        max_input_tokens as u64,
        tokens_len as u64,
        ptr_size as u64,
        metadata_used as u64,
        max_metadata_bytes as u64,
    )
}

// The outcome word and the token classes of `fg_typed_lex`
// (vesper/src/typed_lex.ves); a token is a (class, start, end) row after
// the outcome.
const TYPED_LEX_CLEAN: u64 = 0;
const TYPED_LEX_LIMITED: u64 = 2;
const TYPED_LEX_DIAGNOSTICS: u64 = 3;
const TYPED_LEX_HEAD: usize = 1;
const TYPED_LEX_ROW: usize = 3;
const CLASS_TRIVIA: u64 = 0;
const CLASS_EOF: u64 = 1;
const CLASS_LOWER: u64 = 2;
const CLASS_SELF: u64 = 3;
const CLASS_WORD: u64 = 4;
const CLASS_INT: u64 = 5;
const CLASS_STRING: u64 = 6;
const CLASS_LPAREN: u64 = 7;
const CLASS_RPAREN: u64 = 8;
const CLASS_LBRACE: u64 = 9;
const CLASS_RBRACE: u64 = 10;
const CLASS_PUNCT: u64 = 11;

/// What lexing one typed Expr source produced.
#[derive(Debug)]
pub(crate) enum TypedLex {
    /// The whole source, trivia and the final end of input included.
    Clean(Vec<Token>),
    /// The lexer refused the limits or the source size.
    Refused,
    /// The lexer stopped at its token limit.
    Limited,
    /// The lexer reported a diagnostic.
    Diagnostics,
}

fn lex_class(code: u64) -> LexClass {
    match code {
        CLASS_TRIVIA => LexClass::Trivia,
        CLASS_EOF => LexClass::Eof,
        CLASS_LOWER => LexClass::Lower,
        CLASS_SELF => LexClass::SelfKw,
        CLASS_WORD => LexClass::Word,
        CLASS_INT => LexClass::Int,
        CLASS_STRING => LexClass::String,
        CLASS_LPAREN => LexClass::LParen,
        CLASS_RPAREN => LexClass::RParen,
        CLASS_LBRACE => LexClass::LBrace,
        CLASS_RBRACE => LexClass::RBrace,
        CLASS_PUNCT => LexClass::Punct,
        _ => LexClass::Other,
    }
}

/// `lex_with_limits` of the Vesper front end over `src`.
pub(crate) fn typed_lex(
    src: &str,
    max_source_bytes: usize,
    max_tokens: usize,
    max_diagnostics: usize,
) -> TypedLex {
    let raw = binding::fg_typed_lex(
        src.as_bytes(),
        max_source_bytes as u64,
        max_tokens as u64,
        max_diagnostics as u64,
    );
    match raw.first().copied() {
        Some(TYPED_LEX_CLEAN) => {}
        Some(TYPED_LEX_LIMITED) => return TypedLex::Limited,
        Some(TYPED_LEX_DIAGNOSTICS) => return TypedLex::Diagnostics,
        _ => return TypedLex::Refused,
    }
    let rows = raw[TYPED_LEX_HEAD..].as_chunks::<TYPED_LEX_ROW>().0;
    TypedLex::Clean(
        rows.iter()
            .map(|row| Token {
                kind: lex_class(row[0]),
                span: u(row[1])..u(row[2]),
            })
            .collect(),
    )
}

// The answer of `fg_typed_parse` (vesper/src/typed_parse.ves): the head
// `[status, remaining, metadata_used]`, then the tree in post-order.
const TYPED_PARSE_HEAD: usize = 3;
const TYPED_PARSE_STATUS: usize = 0;
const TYPED_PARSE_REMAINING: usize = 1;
const TYPED_PARSE_METADATA_USED: usize = 2;
/// The words of one token row handed to the parser: kind, slot, start, length.
pub(crate) const PARSE_TOKEN_WORDS: usize = 4;
pub(crate) const PARSE_KIND_SLOT: u64 = 0;
pub(crate) const PARSE_KIND_IDENT: u64 = 1;
pub(crate) const PARSE_KIND_INT: u64 = 2;
pub(crate) const PARSE_KIND_STR: u64 = 3;
pub(crate) const PARSE_KIND_OPEN_PAREN: u64 = 4;
pub(crate) const PARSE_KIND_CLOSE_PAREN: u64 = 5;
pub(crate) const PARSE_KIND_OPEN_BRACE: u64 = 6;
pub(crate) const PARSE_KIND_CLOSE_BRACE: u64 = 7;
pub(crate) const PARSE_KIND_PUNCT: u64 = 8;
pub(crate) const PARSE_KIND_OTHER: u64 = 9;
pub(crate) const PARSE_OK: u64 = 0;
pub(crate) const PARSE_CATEGORY: u64 = 1;
pub(crate) const PARSE_DEPTH: u64 = 2;
pub(crate) const PARSE_METADATA: u64 = 3;
pub(crate) const PARSE_WORK: u64 = 4;
pub(crate) const PARSE_ROW_REF: u64 = 1;
pub(crate) const PARSE_ROW_LIT: u64 = 2;
pub(crate) const PARSE_ROW_SLOT: u64 = 3;
pub(crate) const PARSE_ROW_TUPLE: u64 = 4;
pub(crate) const PARSE_ROW_CALL: u64 = 5;
pub(crate) const PARSE_ROW_BLOCK: u64 = 6;
pub(crate) const PARSE_ROW_LET: u64 = 7;
pub(crate) const PARSE_ROW_EXPR: u64 = 8;
// The payload of each row, after its tag: the offset of every word and the
// number of words (a `Ref` is its token count, then that many tokens).
pub(crate) const PARSE_REF_COUNT: usize = 0;
pub(crate) const PARSE_REF_TOKENS: usize = 1;
pub(crate) const PARSE_ATOM_TOKEN: usize = 0;
pub(crate) const PARSE_ATOM_WORDS: usize = 1;
pub(crate) const PARSE_LIST_OPEN: usize = 0;
pub(crate) const PARSE_LIST_CLOSE: usize = 1;
pub(crate) const PARSE_LIST_COUNT: usize = 2;
pub(crate) const PARSE_LIST_WORDS: usize = 3;
pub(crate) const PARSE_BLOCK_OPEN: usize = 0;
pub(crate) const PARSE_BLOCK_CLOSE: usize = 1;
pub(crate) const PARSE_BLOCK_COUNT: usize = 2;
pub(crate) const PARSE_BLOCK_TAIL: usize = 3;
pub(crate) const PARSE_BLOCK_WORDS: usize = 4;

/// What the Vesper parser answered for one typed Expr token stream.
pub(crate) struct TypedParsed {
    /// One of the `PARSE_*` outcomes.
    pub(crate) status: u64,
    /// The work left, whatever the outcome.
    pub(crate) remaining: usize,
    /// The metadata bytes charged, whatever the outcome.
    pub(crate) metadata_used: usize,
    /// The tree in post-order, empty unless the outcome is `PARSE_OK`.
    pub(crate) rows: Vec<u64>,
}

/// The parser of `typed_quote::parse`: `tokens` is one row of
/// `PARSE_TOKEN_WORDS` words per token, `text` their spellings.
#[allow(clippy::too_many_arguments)]
pub(crate) fn typed_parse(
    tokens: &[u64],
    text: &[u8],
    max_depth: usize,
    remaining: usize,
    metadata_used: usize,
    max_metadata: usize,
    element_bytes: usize,
    node_bytes: usize,
) -> TypedParsed {
    let raw = binding::fg_typed_parse(
        tokens,
        text,
        max_depth as u64,
        remaining as u64,
        metadata_used as u64,
        max_metadata as u64,
        element_bytes as u64,
        node_bytes as u64,
    );
    TypedParsed {
        status: raw[TYPED_PARSE_STATUS],
        remaining: u(raw[TYPED_PARSE_REMAINING]),
        metadata_used: u(raw[TYPED_PARSE_METADATA_USED]),
        rows: raw[TYPED_PARSE_HEAD..].to_vec(),
    }
}

// The answer of `fg_typed_tree_facts` (vesper/src/typed_tree.ves).
const TREE_FACTS_OK: u64 = 0;
const TREE_FACTS_STATUS: usize = 0;
const TREE_FACTS_HEIGHT: usize = 1;
const TREE_FACTS_DUPLICATES: usize = 2;

/// What the Vesper tree scan read off one shape.
pub(crate) struct TreeFacts {
    /// The height of the term the shape lowers to.
    pub(crate) height: usize,
    /// The most `let` binders of the shape that spell one name.
    pub(crate) local_duplicates: usize,
}

/// The facts of the shape whose post-order rows are `rows`; `symbols` is the
/// interned text of each token. `None` when the rows are not a shape.
pub(crate) fn typed_tree_facts(rows: &[u64], symbols: &[u64]) -> Option<TreeFacts> {
    let raw = binding::fg_typed_tree_facts(rows, symbols);
    (raw[TREE_FACTS_STATUS] == TREE_FACTS_OK).then(|| TreeFacts {
        height: u(raw[TREE_FACTS_HEIGHT]),
        local_duplicates: u(raw[TREE_FACTS_DUPLICATES]),
    })
}

/// Whether the string-literal token `text` decodes.
pub(crate) fn typed_string_ok(text: &str) -> bool {
    binding::fg_typed_string_ok(text.as_bytes())
}

pub(crate) const LEX_KIND_UNSUPPORTED: u64 = 0;
pub(crate) const LEX_KIND_IDENT: u64 = 1;
pub(crate) const LEX_KIND_INT: u64 = 2;
pub(crate) const LEX_KIND_STRING: u64 = 3;
pub(crate) const LEX_KIND_LPAREN: u64 = 4;
pub(crate) const LEX_KIND_RPAREN: u64 = 5;
pub(crate) const LEX_KIND_LBRACE: u64 = 6;
pub(crate) const LEX_KIND_RBRACE: u64 = 7;
pub(crate) const LEX_KIND_PUNCT: u64 = 8;

const TK_CLOSE_PAREN_CODE: u64 = 8;
const TK_CLOSE_BRACE_CODE: u64 = 10;

pub(crate) fn typed_mapped_kind(k: u64) -> Option<TokenKind> {
    match binding::fg_typed_mapped_kind(k) {
        TK_IDENT => Some(TokenKind::Ident),
        TK_INT => Some(TokenKind::Int),
        TK_STR => Some(TokenKind::Str),
        TK_OPEN_PAREN => Some(TokenKind::Open(Delim::Paren)),
        TK_CLOSE_PAREN_CODE => Some(TokenKind::Close(Delim::Paren)),
        TK_OPEN_BRACE => Some(TokenKind::Open(Delim::Brace)),
        TK_CLOSE_BRACE_CODE => Some(TokenKind::Close(Delim::Brace)),
        TK_PUNCT => Some(TokenKind::Punct),
        _ => None,
    }
}

pub(crate) fn host_emitting_package(is_exp: bool, src_pkg: u32, exp_pkg: u32) -> PackageId {
    PackageId(
        binding::fg_host_emitting_package(is_exp, u64::from(src_pkg), u64::from(exp_pkg)) as u32,
    )
}
