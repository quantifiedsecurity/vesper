//! Machine-verifiable normative LL(2) surface grammar for Vesper (Chapter 2.2, GRAM-01..06).
//!
//! This module encodes a left-factored subset of Section 2.2 and provides an LL(2)
//! `FIRST_2` / `FOLLOW_2` / `PREDICT_2` conflict verifier.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// Maximum lookahead depth verified by this analyzer.
pub const LOOKAHEAD_K: usize = 2;

/// Sentinel terminal representing end-of-input (`$`).
pub const EOF_TERMINAL: &str = "$";

/// Start nonterminal of the Vesper surface grammar.
pub const START_SYMBOL: &str = "ScriptFile";

/// A grammar symbol: either a terminal token class/literal or a nonterminal.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Symbol {
    Terminal(&'static str),
    NonTerminal(&'static str),
}

/// A single production `lhs -> rhs` (empty `rhs` denotes ε).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Production {
    pub lhs: &'static str,
    pub rhs: Vec<Symbol>,
}

/// A lookahead string of length `0..=LOOKAHEAD_K` terminals.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Lookahead(pub Vec<&'static str>);

impl Lookahead {
    fn epsilon() -> Self {
        Self(Vec::new())
    }

    fn single(term: &'static str) -> Self {
        Self(vec![term])
    }

    /// k-truncated concatenation (`u ⊕_k v`).
    fn concat(&self, other: &Self, k: usize) -> Self {
        let mut out = Vec::with_capacity(k);
        for &t in &self.0 {
            if out.len() == k {
                break;
            }
            out.push(t);
        }
        for &t in &other.0 {
            if out.len() == k {
                break;
            }
            out.push(t);
        }
        Self(out)
    }
}

impl fmt::Display for Lookahead {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0.is_empty() {
            write!(f, "ε")
        } else {
            write!(f, "{}", self.0.join(" "))
        }
    }
}

/// A single LL(2) prediction conflict between two alternatives of a nonterminal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ll2Conflict {
    pub nonterminal: &'static str,
    pub alt_a: usize,
    pub alt_b: usize,
    pub overlap: Vec<Lookahead>,
}

impl fmt::Display for Ll2Conflict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let samples: Vec<String> = self
            .overlap
            .iter()
            .take(5)
            .map(ToString::to_string)
            .collect();
        write!(
            f,
            "LL(2) conflict in `{}` between alt {} and alt {}: [{}]",
            self.nonterminal,
            self.alt_a,
            self.alt_b,
            samples.join(", ")
        )
    }
}

/// Summary report produced by [`Grammar::verify_ll2`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ll2Report {
    pub nonterminal_count: usize,
    pub production_count: usize,
    pub undefined_nonterminals: Vec<&'static str>,
    pub unreachable_nonterminals: Vec<&'static str>,
    pub unproductive_nonterminals: Vec<&'static str>,
    pub conflicts: Vec<Ll2Conflict>,
}

impl Ll2Report {
    /// Returns `true` iff the grammar is well-formed and has zero LL(2) conflicts.
    pub fn is_valid_ll2(&self) -> bool {
        self.undefined_nonterminals.is_empty()
            && self.unreachable_nonterminals.is_empty()
            && self.unproductive_nonterminals.is_empty()
            && self.conflicts.is_empty()
    }
}

/// A context-free grammar representation.
#[derive(Clone, Debug)]
pub struct Grammar {
    pub start: &'static str,
    pub productions: Vec<Production>,
}

type Words = BTreeSet<Lookahead>;
type Prefixes = BTreeMap<&'static str, Words>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Decision<'a> {
    index: usize,
    production: &'a Production,
}

/// A prediction table checked against every production of its grammar.
#[derive(Debug)]
pub struct Predictions<'a> {
    start: &'static str,
    rows: BTreeMap<&'static str, BTreeMap<Lookahead, Decision<'a>>>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum TraceError {
    Rejected,
    /// The budget ended before the parser reached a decision.
    Exhausted,
}

impl<'a> Predictions<'a> {
    /// Select by grammar token classes, including EOF on a short final prefix.
    pub fn select(&self, lhs: &str, prefix: &[&str]) -> Option<&'a Production> {
        Some(self.rows.get(lhs)?.get(prefix)?.production)
    }

    /// Return the zero-based alternative at each leftmost expansion.
    /// Charge one step per expansion or consumed terminal. EOF extends
    /// lookahead only and is never implicitly consumed as a terminal.
    pub fn parse_trace(
        &self,
        mut tokens: &[&str],
        mut budget: usize,
    ) -> Result<Vec<usize>, TraceError> {
        let mut stack = vec![Symbol::NonTerminal(self.start)];
        let mut trace = Vec::new();
        while let Some(symbol) = stack.pop() {
            budget = budget.checked_sub(1).ok_or(TraceError::Exhausted)?;
            match symbol {
                Symbol::Terminal(expected) => {
                    tokens = tokens
                        .strip_prefix(&[expected])
                        .ok_or(TraceError::Rejected)?;
                }
                Symbol::NonTerminal(name) => {
                    let mut prefix = [EOF_TERMINAL; LOOKAHEAD_K];
                    let count = tokens.len().min(LOOKAHEAD_K);
                    prefix[..count].copy_from_slice(&tokens[..count]);
                    let key = &prefix[..(count + 1).min(LOOKAHEAD_K)];
                    let choice = self
                        .rows
                        .get(name)
                        .and_then(|row| row.get(key))
                        .ok_or(TraceError::Rejected)?;
                    trace.push(choice.index);
                    stack.extend(choice.production.rhs.iter().rev().cloned());
                }
            }
        }
        tokens
            .is_empty()
            .then_some(trace)
            .ok_or(TraceError::Rejected)
    }
}

impl<'token> std::borrow::Borrow<[&'token str]> for Lookahead {
    fn borrow(&self) -> &[&'token str] {
        &self.0
    }
}

// Replay from the right. In contrast to the production analyzer's forward
// fold, each occurrence sees the entire suffix, including the caller's
// context. A complete prefix needs no further symbols.
fn prepend(prefixes: &Words, suffixes: &Words) -> Words {
    let mut result = Words::new();
    for prefix in prefixes {
        match prefix.0.len() {
            0 => result.extend(suffixes.iter().cloned()),
            LOOKAHEAD_K => {
                result.insert(prefix.clone());
            }
            _ => {
                for suffix in suffixes {
                    let tokens = prefix.0.iter().chain(&suffix.0).take(LOOKAHEAD_K);
                    result.insert(Lookahead(tokens.copied().collect()));
                }
            }
        }
    }
    result
}

fn replay<'a>(
    grammar: &'a Grammar,
    first: &Prefixes,
    follow: &Prefixes,
) -> Option<Predictions<'a>> {
    if !follow
        .get(grammar.start)?
        .contains(&Lookahead::single(EOF_TERMINAL))
    {
        return None;
    }
    let mut rows = BTreeMap::new();
    let mut counts = BTreeMap::new();
    for prod in &grammar.productions {
        let mut body = Words::from([Lookahead::epsilon()]);
        let mut context = follow.get(prod.lhs)?.clone();
        for symbol in prod.rhs.iter().rev() {
            let terminal;
            let prefixes = match symbol {
                Symbol::Terminal(token) => {
                    terminal = Words::from([Lookahead::single(token)]);
                    &terminal
                }
                Symbol::NonTerminal(name) => {
                    if !context.is_subset(follow.get(name)?) {
                        return None;
                    }
                    first.get(name)?
                }
            };
            body = prepend(prefixes, &body);
            context = prepend(prefixes, &context);
        }
        if context.is_empty() || !body.is_subset(first.get(prod.lhs)?) {
            return None;
        }
        let row = rows.entry(prod.lhs).or_insert_with(BTreeMap::new);
        let index = counts.entry(prod.lhs).or_default();
        let decision = Decision {
            index: *index,
            production: prod,
        };
        *index += 1;
        for key in context {
            if row.insert(key, decision).is_some() {
                return None;
            }
        }
    }
    Some(Predictions {
        start: grammar.start,
        rows,
    })
}

impl Grammar {
    /// Returns all nonterminals defined on the left-hand side of at least one production.
    pub fn nonterminals(&self) -> BTreeSet<&'static str> {
        self.productions.iter().map(|p| p.lhs).collect()
    }

    /// Verifies that the grammar is well-formed and unambiguously LL(2).
    pub fn verify_ll2(&self) -> Ll2Report {
        self.analyze(|_, _, _| {}).0
    }

    /// Recheck FIRST and FOLLOW closure and each alternative's exact
    /// prediction set before making parser decisions available to clients.
    pub fn checked_predictions(&self) -> Option<Predictions<'_>> {
        let mut forward = BTreeMap::new();
        let (report, first, follow) = self.analyze(|index, production, set| {
            let row = forward.entry(production.lhs).or_insert_with(BTreeMap::new);
            let choice = Decision { index, production };
            row.extend(set.iter().cloned().map(|word| (word, choice)));
        });
        if !report.is_valid_ll2() {
            return None;
        }
        let replayed = replay(self, &first, &follow)?;
        (forward == replayed.rows).then_some(replayed)
    }

    // Expose the actual prediction sets to the parser correspondence tests.
    // All four fixed points only add elements to finite sets of grammar names
    // or bounded terminal sequences. Stopping early can hide a conflict.
    fn analyze<'a>(
        &'a self,
        mut predict: impl FnMut(usize, &'a Production, &Words),
    ) -> (Ll2Report, Prefixes, Prefixes) {
        let defined = self.nonterminals();

        // 1. Check undefined nonterminals.
        let mut undefined = BTreeSet::new();
        if !defined.contains(self.start) {
            undefined.insert(self.start);
        }
        for prod in &self.productions {
            for sym in &prod.rhs {
                if let Symbol::NonTerminal(nt) = sym
                    && !defined.contains(nt)
                {
                    undefined.insert(*nt);
                }
            }
        }

        // 2. Check reachability from start symbol.
        let mut reachable = BTreeSet::new();
        if defined.contains(self.start) {
            reachable.insert(self.start);
        }
        loop {
            let mut changed = false;
            for prod in &self.productions {
                if reachable.contains(prod.lhs) {
                    for sym in &prod.rhs {
                        if let Symbol::NonTerminal(nt) = sym
                            && reachable.insert(*nt)
                        {
                            changed = true;
                        }
                    }
                }
            }
            if !changed {
                break;
            }
        }
        let unreachable: Vec<&'static str> = defined.difference(&reachable).copied().collect();

        // 3. Check productivity (derives at least one terminal string).
        let mut productive = BTreeSet::new();
        loop {
            let mut changed = false;
            for prod in &self.productions {
                if productive.contains(prod.lhs) {
                    continue;
                }
                let all_prod = prod.rhs.iter().all(|sym| match sym {
                    Symbol::Terminal(_) => true,
                    Symbol::NonTerminal(nt) => productive.contains(nt),
                });
                if all_prod && productive.insert(prod.lhs) {
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        let unproductive: Vec<&'static str> = defined.difference(&productive).copied().collect();

        // 4. Compute FIRST_2 for all nonterminals.
        let mut first: BTreeMap<&'static str, BTreeSet<Lookahead>> = BTreeMap::new();
        for &nt in &defined {
            first.insert(nt, BTreeSet::new());
        }
        loop {
            let mut changed = false;
            for prod in &self.productions {
                let rhs_first = first_of_seq(&prod.rhs, &first, LOOKAHEAD_K);
                let entry = first.entry(prod.lhs).or_default();
                for la in rhs_first {
                    if entry.insert(la) {
                        changed = true;
                    }
                }
            }
            if !changed {
                break;
            }
        }

        // 5. Compute FOLLOW_2 for all nonterminals.
        let mut follow: BTreeMap<&'static str, BTreeSet<Lookahead>> = BTreeMap::new();
        for &nt in &defined {
            follow.insert(nt, BTreeSet::new());
        }
        if let Some(start_follow) = follow.get_mut(self.start) {
            start_follow.insert(Lookahead::single(EOF_TERMINAL));
        }
        loop {
            let mut changed = false;
            for prod in &self.productions {
                let lhs_follow = follow.get(prod.lhs).cloned().unwrap_or_default();
                for (i, sym) in prod.rhs.iter().enumerate() {
                    let Symbol::NonTerminal(nt) = sym else {
                        continue;
                    };
                    let suffix_first = first_of_seq(&prod.rhs[i + 1..], &first, LOOKAHEAD_K);
                    let combined = concat_sets(&suffix_first, &lhs_follow, LOOKAHEAD_K);
                    let entry = follow.entry(*nt).or_default();
                    for la in combined {
                        if entry.insert(la) {
                            changed = true;
                        }
                    }
                }
            }
            if !changed {
                break;
            }
        }

        // 6. Check PREDICT_2 disjointness for every nonterminal's alternatives.
        let mut by_lhs: BTreeMap<&'static str, Vec<&Production>> = BTreeMap::new();
        for prod in &self.productions {
            by_lhs.entry(prod.lhs).or_default().push(prod);
        }

        let mut conflicts = Vec::new();
        for (&nt, alts) in &by_lhs {
            let nt_follow = follow.get(nt).cloned().unwrap_or_default();
            let predict_sets: Vec<BTreeSet<Lookahead>> = alts
                .iter()
                .enumerate()
                .map(|(index, prod)| {
                    let rhs_first = first_of_seq(&prod.rhs, &first, LOOKAHEAD_K);
                    let set = concat_sets(&rhs_first, &nt_follow, LOOKAHEAD_K);
                    predict(index, prod, &set);
                    set
                })
                .collect();

            for i in 0..predict_sets.len() {
                for j in (i + 1)..predict_sets.len() {
                    let overlap: Vec<Lookahead> = predict_sets[i]
                        .intersection(&predict_sets[j])
                        .cloned()
                        .collect();
                    if !overlap.is_empty() {
                        conflicts.push(Ll2Conflict {
                            nonterminal: nt,
                            alt_a: i,
                            alt_b: j,
                            overlap,
                        });
                    }
                }
            }
        }

        let report = Ll2Report {
            nonterminal_count: defined.len(),
            production_count: self.productions.len(),
            undefined_nonterminals: undefined.into_iter().collect(),
            unreachable_nonterminals: unreachable,
            unproductive_nonterminals: unproductive,
            conflicts,
        };
        (report, first, follow)
    }
}

fn first_of_seq(
    seq: &[Symbol],
    first: &BTreeMap<&'static str, BTreeSet<Lookahead>>,
    k: usize,
) -> BTreeSet<Lookahead> {
    let mut acc = BTreeSet::new();
    acc.insert(Lookahead::epsilon());
    for sym in seq {
        let sym_set = match sym {
            Symbol::Terminal(t) => {
                let mut s = BTreeSet::new();
                s.insert(Lookahead::single(t));
                s
            }
            Symbol::NonTerminal(nt) => first.get(nt).cloned().unwrap_or_default(),
        };
        acc = concat_sets(&acc, &sym_set, k);
        if acc.is_empty() {
            break;
        }
    }
    acc
}

fn concat_sets(a: &BTreeSet<Lookahead>, b: &BTreeSet<Lookahead>, k: usize) -> BTreeSet<Lookahead> {
    let mut out = BTreeSet::new();
    for u in a {
        if u.0.len() >= k {
            out.insert(u.clone());
        } else {
            for v in b {
                out.insert(u.concat(v, k));
            }
        }
    }
    out
}

/// Helper to construct a terminal symbol.
const fn t(s: &'static str) -> Symbol {
    Symbol::Terminal(s)
}

/// Helper to construct a nonterminal symbol.
const fn n(s: &'static str) -> Symbol {
    Symbol::NonTerminal(s)
}

/// Helper to add a production.
fn p(lhs: &'static str, rhs: Vec<Symbol>) -> Production {
    Production { lhs, rhs }
}

/// Constructs the normative LL(2) surface grammar of Vesper (Chapter 2.2).
///
/// Key disambiguations encoded directly in the CFG:
/// 1. `UpperIdent` (types, constructors, effects, traits) vs `LowerIdent` (values, fields, functions).
/// 2. `PackageRoot` (`@pkg/sub` or `@pkg::sub`) is lexed as a single root token, disjoint from `@index`.
/// 3. `TagIdent` (adjacent `LowerIdent` before `"` or `{`) vs spaced `LowerIdent`.
/// 4. `BracketType` left-factors `[T; N]` and `[T as Trait]::Assoc`.
/// 5. `ImplTarget` distinguishes `impl [T] Target` from `impl [T; N]` via LL(2) (`[` followed by `TypeParam` vs `Type`).
/// 6. `RetType` excludes unparenthesized `FnType` with trailing `eff [...]` so `fn f() -> T eff [E]` is unambiguous.
/// 7. `HeaderExpr` excludes struct literals (`Path { ... }`) in `if`/`while`/`match`/`for` headers.
/// 8. `LetInitExpr` excludes bare `if` without `else` before `let ... else { ... }` to prevent dangling-else.
/// 9. `MatchArmList` and `OpClauseList` require `,` between arms/clauses (optional trailing `,` before `}`).
/// 10. `PatAtom` left-factors range patterns (`..=` and `..`) and LL(2)-disambiguates `PatternSugar`.
/// 11. `@0` is modeled as a single quantitative-zero presence terminal (matched as `@` + `0` in the parsers), disjoint from `@Attr` and `@index`.
pub fn normative_ll2_grammar() -> Grammar {
    let productions = vec![
        // ==================== 1. MODULES & TOP-LEVEL DECLARATIONS ==============
        p(
            "ScriptFile",
            vec![
                n("Utf8BomOpt"),
                n("ShebangLineOpt"),
                n("InnerDocLines"),
                n("Module"),
            ],
        ),
        p("Utf8BomOpt", vec![t("UTF8BOM")]),
        p("Utf8BomOpt", vec![]),
        p("ShebangLineOpt", vec![t("ShebangLine")]),
        p("ShebangLineOpt", vec![]),
        p("InnerDocLines", vec![t("InnerDocLine"), n("InnerDocLines")]),
        p("InnerDocLines", vec![]),
        p("Module", vec![n("ModuleItem"), n("Module")]),
        p("Module", vec![]),
        p("ModuleItem", vec![n("TestBlock")]),
        p("ModuleItem", vec![t("use"), n("UseDeclTail")]),
        p("ModuleItem", vec![t("pub"), n("PubModuleItem")]),
        p("ModuleItem", vec![n("Attr"), n("AttrList"), n("Item")]),
        p("ModuleItem", vec![n("Item")]),
        p("PubModuleItem", vec![t("use"), n("UseDeclTail")]),
        p("PubModuleItem", vec![n("PubItem")]),
        p("TestBlock", vec![t("test"), t("{"), n("Module"), t("}")]),
        p(
            "UseDeclTail",
            vec![n("UseRoot"), t("::"), n("UsePathTail"), t(";")],
        ),
        p("UseRoot", vec![t("PackageRoot")]),
        p("UseRoot", vec![t("self")]),
        p("UseRoot", vec![t("super"), n("SuperTail")]),
        p("SuperTail", vec![t("::"), t("super"), n("SuperTail")]),
        p("SuperTail", vec![]),
        p("UsePathTail", vec![t("{"), n("UseNameList"), t("}")]),
        p("UsePathTail", vec![t("UpperIdent"), n("UseAliasOpt")]),
        p("UsePathTail", vec![t("LowerIdent"), n("UseLowerTail")]),
        p("UseLowerTail", vec![t("::"), n("UsePathTail")]),
        p("UseLowerTail", vec![n("UseAliasOpt")]),
        p("UseNameList", vec![n("UseName"), n("UseNameListTail")]),
        p("UseNameListTail", vec![t(","), n("UseNameListAfterComma")]),
        p("UseNameListTail", vec![]),
        p(
            "UseNameListAfterComma",
            vec![n("UseName"), n("UseNameListTail")],
        ),
        p("UseNameListAfterComma", vec![]),
        p("UseName", vec![n("Ident"), n("UseAliasOpt")]),
        p("UseAliasOpt", vec![t("as"), n("Ident")]),
        p("UseAliasOpt", vec![]),
        p("Ident", vec![t("UpperIdent")]),
        p("Ident", vec![t("LowerIdent")]),
        p("AttrList", vec![n("Attr"), n("AttrList")]),
        p("AttrList", vec![]),
        p("Attr", vec![t("@"), t("LowerIdent"), n("AttrArgsOpt")]),
        p(
            "Attr",
            vec![t("#["), t("LowerIdent"), n("AttrArgsOpt"), t("]")],
        ),
        p("AttrArgsOpt", vec![t("("), n("AttrArgs"), t(")")]),
        p("AttrArgsOpt", vec![]),
        p("AttrArgs", vec![n("ExprList")]),
        p("AttrArgs", vec![]),
        // Items (left-factored for LL(2))
        p("Item", vec![n("PubItem")]),
        p("Item", vec![n("ItemSugar")]),
        p("PubItem", vec![n("GhostMod"), n("GhostItem")]),
        p("PubItem", vec![n("StorageSpec"), n("StorageItem")]),
        p("PubItem", vec![t("open"), n("OpenEnumItem")]),
        p(
            "PubItem",
            vec![n("ModeAxis"), n("ModeSpecTail"), n("ModedItem")],
        ),
        p("PubItem", vec![n("UnmodedItem")]),
        p("GhostItem", vec![n("StorageSpec"), n("StorageItem")]),
        p("GhostItem", vec![t("open"), n("OpenEnumItem")]),
        p(
            "GhostItem",
            vec![n("ModeAxis"), n("ModeSpecTail"), n("GhostModedItem")],
        ),
        p("GhostItem", vec![t("struct"), n("StructTail")]),
        p("GhostItem", vec![t("enum"), n("EnumTail")]),
        p("GhostItem", vec![t("fn"), n("FnTail")]),
        p("GhostItem", vec![t("measure"), n("MeasureTail")]),
        p("GhostModedItem", vec![t("struct"), n("StructTail")]),
        p("GhostModedItem", vec![t("enum"), n("EnumTail")]),
        p(
            "StorageItem",
            vec![
                n("ModeAxis"),
                n("ModeSpecTail"),
                t("struct"),
                n("StructTail"),
            ],
        ),
        p("StorageItem", vec![t("struct"), n("StructTail")]),
        p(
            "OpenEnumItem",
            vec![n("ModeAxis"), n("ModeSpecTail"), t("enum"), n("EnumTail")],
        ),
        p("OpenEnumItem", vec![t("enum"), n("EnumTail")]),
        p("ModedItem", vec![t("struct"), n("StructTail")]),
        p("ModedItem", vec![t("enum"), n("EnumTail")]),
        p("ModedItem", vec![t("quotient"), n("QuotientTail")]),
        p("ModedItem", vec![t("effect"), n("EffectDeclTail")]),
        p("ModedItem", vec![t("gen"), t("fn"), n("GenFnTail")]),
        p("UnmodedItem", vec![t("struct"), n("StructTail")]),
        p("UnmodedItem", vec![t("enum"), n("EnumTail")]),
        p("UnmodedItem", vec![t("quotient"), n("QuotientTail")]),
        p("UnmodedItem", vec![t("type"), n("TypeAliasTail")]),
        p("UnmodedItem", vec![t("effect"), n("EffectAfterKw")]),
        p("UnmodedItem", vec![t("trait"), n("TraitTail")]),
        p("UnmodedItem", vec![t("impl"), n("ImplTail")]),
        p("UnmodedItem", vec![t("model"), n("ModelTail")]),
        p("UnmodedItem", vec![t("sugar"), n("SugarTail")]),
        p("UnmodedItem", vec![t("macro"), n("MacroTail")]),
        p("UnmodedItem", vec![t("fn"), n("FnTail")]),
        p("UnmodedItem", vec![t("gen"), t("fn"), n("GenFnTail")]),
        p("UnmodedItem", vec![t("const"), n("ConstTail")]),
        // LL(2) disambiguation: `effect alias` vs `effect UpperIdent`
        p("EffectAfterKw", vec![t("alias"), n("EffectAliasTail")]),
        p("EffectAfterKw", vec![n("EffectDeclTail")]),
        p("ItemSugar", vec![t("LowerIdent"), n("SugarGroup")]),
        // ==================== 2. MODALITIES, GHOST & GENERIC BINDERS ===========
        p("StorageSpec", vec![t("wire")]),
        p("StorageSpec", vec![t("tiled"), t("("), t("IntLit"), t(")")]),
        p("UsageMode", vec![t("copy")]),
        p("UsageMode", vec![t("affine")]),
        p("UsageMode", vec![t("linear")]),
        p("ModeAxis", vec![n("UsageMode")]),
        p("ModeAxis", vec![t("portable")]),
        p("ModeAxis", vec![t("pinned")]),
        p("ModeAxis", vec![t("uncontended")]),
        p("ModeAxis", vec![t("contended")]),
        p("ModeAxis", vec![t("unordered")]),
        p("ModeAxis", vec![t("lifo")]),
        p("ModeSpec", vec![n("ModeAxis"), n("ModeSpecTail")]),
        p(
            "ModeSpecTail",
            vec![t("+"), n("ModeAxis"), n("ModeSpecTail")],
        ),
        p("ModeSpecTail", vec![]),
        p("ModeSpecOpt", vec![n("ModeSpec")]),
        p("ModeSpecOpt", vec![]),
        p("GhostMod", vec![t("ghost")]),
        p("GhostMod", vec![t("@0")]),
        p("TypeParamsOpt", vec![t("["), n("TypeParamList"), t("]")]),
        p("TypeParamsOpt", vec![]),
        p(
            "TypeParamList",
            vec![n("TypeParam"), n("TypeParamListTail")],
        ),
        p(
            "TypeParamListTail",
            vec![t(","), n("TypeParamListAfterComma")],
        ),
        p("TypeParamListTail", vec![]),
        p(
            "TypeParamListAfterComma",
            vec![n("TypeParam"), n("TypeParamListTail")],
        ),
        p("TypeParamListAfterComma", vec![]),
        p(
            "TypeParam",
            vec![t("UpperIdent"), n("ParamBoundsOpt"), n("TypeDefaultOpt")],
        ),
        p(
            "TypeParam",
            vec![t("LowerIdent"), t(":"), n("LowerTypeParamKind")],
        ),
        p(
            "TypeParam",
            vec![t("@"), t("LowerIdent"), t(":"), n("PrimType")],
        ),
        p("TypeDefaultOpt", vec![t("="), n("Type")]),
        p("TypeDefaultOpt", vec![]),
        p("LowerTypeParamKind", vec![t("eff"), n("EffDefaultOpt")]),
        p("LowerTypeParamKind", vec![t("clock")]),
        p(
            "LowerTypeParamKind",
            vec![t("pred"), t("("), n("TypeList"), t(")")],
        ),
        p("EffDefaultOpt", vec![t("="), n("EffDefaultValue")]),
        p("EffDefaultOpt", vec![]),
        p("EffDefaultValue", vec![t("["), n("EffRowOpt"), t("]")]),
        p("EffDefaultValue", vec![n("EffClause")]),
        p("ParamBoundsOpt", vec![t(":"), n("ParamBounds")]),
        p("ParamBoundsOpt", vec![]),
        p("ParamBounds", vec![n("ParamBound"), n("ParamBoundsTail")]),
        p(
            "ParamBoundsTail",
            vec![t("+"), n("ParamBound"), n("ParamBoundsTail")],
        ),
        p("ParamBoundsTail", vec![]),
        p("ParamBound", vec![t("mod"), n("ModeAxis")]),
        p("ParamBound", vec![n("ModeAxis")]),
        p("ParamBound", vec![n("Path"), n("TypeArgsOpt")]),
        // ==================== 3. ADTS, QUOTIENTS, EFFECTS & TRAITS =============
        p(
            "StructTail",
            vec![t("UpperIdent"), n("TypeParamsOpt"), n("StructBody")],
        ),
        p("StructBody", vec![t("{"), n("FieldDeclListOpt"), t("}")]),
        p("StructBody", vec![t(";")]),
        p(
            "FieldDeclListOpt",
            vec![n("FieldDecl"), n("FieldDeclListTail")],
        ),
        p("FieldDeclListOpt", vec![]),
        p("FieldDeclListTail", vec![t(","), n("FieldDeclListOpt")]),
        p("FieldDeclListTail", vec![]),
        p(
            "FieldDecl",
            vec![
                n("VisOpt"),
                n("GhostOpt"),
                n("TempTierOpt"),
                n("UsageModeOpt"),
                t("LowerIdent"),
                t(":"),
                n("Type"),
                n("AtAtModeOpt"),
            ],
        ),
        p("VisOpt", vec![t("pub")]),
        p("VisOpt", vec![]),
        p("GhostOpt", vec![n("GhostMod")]),
        p("GhostOpt", vec![]),
        p("TempTierOpt", vec![t("hot")]),
        p("TempTierOpt", vec![t("cold")]),
        p("TempTierOpt", vec![]),
        p("UsageModeOpt", vec![n("UsageMode")]),
        p("UsageModeOpt", vec![]),
        p("AtAtModeOpt", vec![t("@@"), n("ModeSpec")]),
        p("AtAtModeOpt", vec![]),
        p(
            "EnumTail",
            vec![t("UpperIdent"), n("TypeParamsOpt"), n("EnumBody")],
        ),
        p("EnumBody", vec![t("{"), n("VariantListOpt"), t("}")]),
        p(
            "EnumBody",
            vec![
                t(":"),
                n("ValueEnumRepr"),
                t("{"),
                n("MemberListOpt"),
                t("}"),
            ],
        ),
        p("ValueEnumRepr", vec![t("_")]),
        p("ValueEnumRepr", vec![n("Type")]),
        p("VariantListOpt", vec![n("Variant"), n("VariantListTail")]),
        p("VariantListOpt", vec![]),
        p("VariantListTail", vec![t(","), n("VariantListOpt")]),
        p("VariantListTail", vec![]),
        p("Variant", vec![t("UpperIdent"), n("VariantPayloadOpt")]),
        p("VariantPayloadOpt", vec![t("("), n("TypeListOpt"), t(")")]),
        p(
            "VariantPayloadOpt",
            vec![t("{"), n("FieldDeclListOpt"), t("}")],
        ),
        p("VariantPayloadOpt", vec![]),
        p("MemberListOpt", vec![n("Member"), n("MemberListTail")]),
        p("MemberListOpt", vec![]),
        p("MemberListTail", vec![t(","), n("MemberListOpt")]),
        p("MemberListTail", vec![]),
        p("Member", vec![t("UpperIdent"), n("MemberInitOpt")]),
        p("MemberInitOpt", vec![t("="), n("Expr")]),
        p("MemberInitOpt", vec![]),
        p(
            "QuotientTail",
            vec![
                t("UpperIdent"),
                n("TypeParamsOpt"),
                t("="),
                t("repr"),
                n("Type"),
                t("modulo"),
                n("Path"),
                t("{"),
                n("QuotientFnList"),
                t("}"),
            ],
        ),
        p(
            "QuotientFnList",
            vec![
                n("AttrList"),
                n("VisOpt"),
                t("fn"),
                n("FnTail"),
                n("QuotientFnList"),
            ],
        ),
        p("QuotientFnList", vec![]),
        p(
            "TypeAliasTail",
            vec![
                t("UpperIdent"),
                n("TypeParamsOpt"),
                t("="),
                n("Type"),
                t(";"),
            ],
        ),
        p(
            "EffectDeclTail",
            vec![
                t("UpperIdent"),
                n("TypeParamsOpt"),
                t("{"),
                n("EffectOpList"),
                t("}"),
            ],
        ),
        p("EffectOpList", vec![n("EffectOp"), n("EffectOpList")]),
        p("EffectOpList", vec![]),
        p(
            "EffectOp",
            vec![
                t("fn"),
                t("LowerIdent"),
                n("TypeParamsOpt"),
                t("("),
                n("ParamListOpt"),
                t(")"),
                n("RetTypeOpt"),
                t(";"),
            ],
        ),
        p(
            "EffectAliasTail",
            vec![
                t("UpperIdent"),
                t("="),
                t("["),
                n("EffectAliasRowOpt"),
                t("]"),
                t(";"),
            ],
        ),
        p(
            "EffectAliasRowOpt",
            vec![n("EffInst"), n("EffectAliasRowTail")],
        ),
        p("EffectAliasRowOpt", vec![]),
        p("EffectAliasRowTail", vec![t(","), n("EffectAliasRowOpt")]),
        p("EffectAliasRowTail", vec![]),
        p(
            "TraitTail",
            vec![
                t("UpperIdent"),
                n("TypeParamsOpt"),
                t("{"),
                n("TraitItemList"),
                t("}"),
            ],
        ),
        p("TraitItemList", vec![n("TraitItem"), n("TraitItemList")]),
        p("TraitItemList", vec![]),
        p(
            "TraitItem",
            vec![t("type"), t("UpperIdent"), n("ParamBoundsOpt"), t(";")],
        ),
        p(
            "TraitItem",
            vec![
                t("fn"),
                t("LowerIdent"),
                n("TypeParamsOpt"),
                t("("),
                n("ParamListOpt"),
                t(")"),
                n("RetTypeOpt"),
                n("EffClauseOpt"),
                n("WhereClauseOpt"),
                t(";"),
            ],
        ),
        // Impl: `impl [TypeParams] NonBracketType` vs `impl NonBracketType` (array/assoc impls use type params or parens)
        p(
            "ImplTail",
            vec![
                n("TypeParamsOpt"),
                n("ImplTarget"),
                n("ImplForOpt"),
                n("WhereClauseOpt"),
                t("{"),
                n("ImplItemList"),
                t("}"),
            ],
        ),
        p("ImplTarget", vec![n("Path"), n("TypeArgsOpt")]),
        p("ImplTarget", vec![n("PrimType")]),
        p("ImplTarget", vec![t("("), n("TypeListOpt"), t(")")]),
        p("ImplForOpt", vec![t("for"), n("Type")]),
        p("ImplForOpt", vec![]),
        p("ImplItemList", vec![n("ImplItem"), n("ImplItemList")]),
        p("ImplItemList", vec![]),
        p("ImplItem", vec![n("VisOpt"), n("ImplItemAfterVis")]),
        p(
            "ImplItemAfterVis",
            vec![t("type"), t("UpperIdent"), t("="), n("Type"), t(";")],
        ),
        p("ImplItemAfterVis", vec![t("fn"), n("FnTail")]),
        p("ImplItemAfterVis", vec![t("gen"), t("fn"), n("GenFnTail")]),
        p(
            "ImplItemAfterVis",
            vec![t("linear"), t("gen"), t("fn"), n("GenFnTail")],
        ),
        p(
            "ImplItemAfterVis",
            vec![t("affine"), t("gen"), t("fn"), n("GenFnTail")],
        ),
        p(
            "ModelTail",
            vec![
                t("UpperIdent"),
                n("TypeParamsOpt"),
                t(":"),
                n("Path"),
                n("TypeArgsOpt"),
                t("for"),
                n("Type"),
                n("WhereClauseOpt"),
                t("{"),
                n("ModelFnList"),
                t("}"),
            ],
        ),
        p("ModelFnList", vec![n("ImplItem"), n("ModelFnList")]),
        p("ModelFnList", vec![]),
        p(
            "MeasureTail",
            vec![
                t("LowerIdent"),
                n("TypeParamsOpt"),
                t("("),
                t("in"),
                t("LowerIdent"),
                t(":"),
                n("Type"),
                t(")"),
                t("->"),
                n("BaseType"),
                n("Block"),
            ],
        ),
        p(
            "SugarTail",
            vec![
                t("LowerIdent"),
                t(":"),
                n("SugarSort"),
                n("SugarEmitsOpt"),
                t("{"),
                n("SugarRuleList"),
                t("}"),
            ],
        ),
        p("SugarSort", vec![t("stmt")]),
        p("SugarSort", vec![t("expr")]),
        p("SugarSort", vec![t("call")]),
        p("SugarSort", vec![t("pat")]),
        p("SugarSort", vec![t("tag")]),
        p("SugarSort", vec![t("item")]),
        p(
            "SugarSort",
            vec![
                t("infix"),
                t("("),
                t("CustomSym"),
                t(","),
                n("PrecBand"),
                t(","),
                n("Assoc"),
                t(")"),
            ],
        ),
        p("PrecBand", vec![t("pipeline")]),
        p("PrecBand", vec![t("logical")]),
        p("PrecBand", vec![t("compare")]),
        p("PrecBand", vec![t("additive")]),
        p("PrecBand", vec![t("multiplicative")]),
        p("Assoc", vec![t("left")]),
        p("Assoc", vec![t("right")]),
        p("Assoc", vec![t("none")]),
        p("SugarEmitsOpt", vec![t("emits"), n("EffClause")]),
        p("SugarEmitsOpt", vec![]),
        p(
            "SugarRuleList",
            vec![n("SugarRule"), n("SugarRuleListTail")],
        ),
        p(
            "SugarRuleListTail",
            vec![n("SugarRule"), n("SugarRuleListTail")],
        ),
        p("SugarRuleListTail", vec![]),
        p(
            "SugarRule",
            vec![
                t("rule"),
                t("("),
                t("SugarToken"),
                t(")"),
                t("=>"),
                n("Block"),
            ],
        ),
        p(
            "MacroTail",
            vec![t("LowerIdent"), t("{"), n("SugarGroup"), t("}")],
        ),
        p(
            "ConstTail",
            vec![
                t("UpperIdent"),
                t(":"),
                n("Type"),
                t("="),
                n("Expr"),
                t(";"),
            ],
        ),
        // ==================== 4. FUNCTIONS, PROJECTIONS & STRONG UPDATES =======
        p(
            "FnTail",
            vec![
                t("LowerIdent"),
                n("TypeParamsOpt"),
                t("("),
                n("ParamListOpt"),
                t(")"),
                n("RetGhostTypeOpt"),
                n("EffClauseOpt"),
                n("WhereClauseOpt"),
                n("EnsuresClauseOpt"),
                n("Block"),
            ],
        ),
        p(
            "GenFnTail",
            vec![
                t("LowerIdent"),
                n("TypeParamsOpt"),
                t("("),
                n("ParamListOpt"),
                t(")"),
                n("RetTypeOpt"),
                n("EffClauseOpt"),
                n("WhereClauseOpt"),
                n("Block"),
            ],
        ),
        // Return types use NonEffType so a trailing `eff [...]` unambiguously belongs to the enclosing fn/gen/closure.
        p("RetTypeOpt", vec![t("->"), n("NonEffType")]),
        p("RetTypeOpt", vec![]),
        p(
            "RetGhostTypeOpt",
            vec![t("->"), n("GhostOpt"), n("NonEffType")],
        ),
        p("RetGhostTypeOpt", vec![]),
        p("ParamListOpt", vec![n("Param"), n("ParamListTail")]),
        p("ParamListOpt", vec![]),
        p("ParamListTail", vec![t(","), n("ParamListOpt")]),
        p("ParamListTail", vec![]),
        p(
            "Param",
            vec![n("GhostOpt"), n("PassModeOpt"), n("ParamBody")],
        ),
        p("ParamBody", vec![t("self"), n("SelfPlaceOpt")]),
        p(
            "ParamBody",
            vec![t("LowerIdent"), n("ParamPlaceOpt"), n("ParamTypeOpt")],
        ),
        p("SelfPlaceOpt", vec![t("."), n("PlaceTree")]),
        p("SelfPlaceOpt", vec![]),
        p("ParamPlaceOpt", vec![t("."), n("PlaceTree")]),
        p("ParamPlaceOpt", vec![t("["), n("IndexSel"), t("]")]),
        p("ParamPlaceOpt", vec![]),
        p(
            "ParamTypeOpt",
            vec![t(":"), n("Type"), n("StrongUpdateOpt")],
        ),
        p("ParamTypeOpt", vec![]),
        p("StrongUpdateOpt", vec![t("~>"), n("Type")]),
        p("StrongUpdateOpt", vec![]),
        p("PassModeOpt", vec![n("PassMode")]),
        p("PassModeOpt", vec![]),
        p("PassMode", vec![t("in")]),
        p("PassMode", vec![t("inout")]),
        p("PassMode", vec![t("out")]),
        p("PassMode", vec![t("sink")]),
        p("PlaceTree", vec![n("BorrowModeOpt"), n("PlaceTreeBody")]),
        p("BorrowModeOpt", vec![t("in")]),
        p("BorrowModeOpt", vec![t("inout")]),
        p("BorrowModeOpt", vec![]),
        p("PlaceTreeBody", vec![t("LowerIdent"), n("SelfPlaceOpt")]),
        p("PlaceTreeBody", vec![t("{"), n("PlaceTreeList"), t("}")]),
        p(
            "PlaceTreeList",
            vec![n("PlaceTree"), n("PlaceTreeListTail")],
        ),
        p(
            "PlaceTreeListTail",
            vec![t(","), n("PlaceTreeListAfterComma")],
        ),
        p("PlaceTreeListTail", vec![]),
        p(
            "PlaceTreeListAfterComma",
            vec![n("PlaceTree"), n("PlaceTreeListTail")],
        ),
        p("PlaceTreeListAfterComma", vec![]),
        p("IndexSel", vec![t(".."), n("ExprOpt")]),
        p("IndexSel", vec![n("Expr"), n("IndexSelTail")]),
        p("IndexSelTail", vec![t(".."), n("ExprOpt")]),
        p("IndexSelTail", vec![t(","), n("Expr"), n("ExprCommaTail")]),
        p("IndexSelTail", vec![]),
        p("ExprCommaTail", vec![t(","), n("Expr"), n("ExprCommaTail")]),
        p("ExprCommaTail", vec![]),
        p("WhereClauseOpt", vec![t("where"), n("ConstraintList")]),
        p("WhereClauseOpt", vec![]),
        p(
            "ConstraintList",
            vec![n("Constraint"), n("ConstraintListTail")],
        ),
        p(
            "ConstraintListTail",
            vec![t(","), n("ConstraintListAfterComma")],
        ),
        p("ConstraintListTail", vec![]),
        p(
            "ConstraintListAfterComma",
            vec![n("Constraint"), n("ConstraintListTail")],
        ),
        p("ConstraintListAfterComma", vec![]),
        // LL(2): `UpperIdent ':'` -> type bound; otherwise refinement predicate
        p(
            "Constraint",
            vec![t("UpperIdent"), t(":"), n("ParamBounds")],
        ),
        p("Constraint", vec![n("RefinePred")]),
        p("EnsuresClauseOpt", vec![t("ensures"), n("RefinePred")]),
        p("EnsuresClauseOpt", vec![]),
        p("RefinePred", vec![t("RefineToken")]),
        // ==================== 5. TYPES, REFINEMENTS & GRADED EFFECT ROWS =======
        p("Type", vec![n("SubsetRefType")]),
        p("Type", vec![n("FnType")]),
        p("Type", vec![n("DynType")]),
        p("Type", vec![n("PatternRefType")]),
        // NonEffType: used in return positions so a trailing `eff [...]` attaches to the outer fn/closure.
        p("NonEffType", vec![n("SubsetRefType")]),
        p("NonEffType", vec![n("NoEffFnType")]),
        p("NonEffType", vec![n("DynType")]),
        p("NonEffType", vec![n("PatternRefType")]),
        p(
            "SubsetRefType",
            vec![
                t("{"),
                t("LowerIdent"),
                t(":"),
                n("BaseType"),
                t("|"),
                n("RefinePred"),
                t("}"),
            ],
        ),
        p("DynType", vec![t("dyn"), n("Path"), n("TypeArgsOpt")]),
        p("FnType", vec![n("UsageMode"), t("fn"), n("FnTypeTail")]),
        p("FnType", vec![t("fn"), n("FnTypeTail")]),
        p(
            "FnTypeTail",
            vec![
                n("FnAtModeOpt"),
                t("("),
                n("ParamTypeListOpt"),
                t(")"),
                n("RetGhostTypeOpt"),
                n("EffClauseOpt"),
            ],
        ),
        p(
            "NoEffFnType",
            vec![n("UsageMode"), t("fn"), n("NoEffFnTypeTail")],
        ),
        p("NoEffFnType", vec![t("fn"), n("NoEffFnTypeTail")]),
        p(
            "NoEffFnTypeTail",
            vec![
                n("FnAtModeOpt"),
                t("("),
                n("ParamTypeListOpt"),
                t(")"),
                n("RetGhostTypeOpt"),
            ],
        ),
        p("FnAtModeOpt", vec![t("@"), n("ModeSpecOpt")]),
        p("FnAtModeOpt", vec![]),
        p(
            "ParamTypeListOpt",
            vec![n("ParamType"), n("ParamTypeListTail")],
        ),
        p("ParamTypeListOpt", vec![]),
        p("ParamTypeListTail", vec![t(","), n("ParamTypeListOpt")]),
        p("ParamTypeListTail", vec![]),
        p(
            "ParamType",
            vec![
                n("GhostOpt"),
                n("PassModeOpt"),
                n("Type"),
                n("StrongUpdateOpt"),
            ],
        ),
        p(
            "PatternRefType",
            vec![n("BaseType"), n("RefPatOpt"), n("TypeModeOpt")],
        ),
        p("RefPatOpt", vec![t("is"), n("RefinePat")]),
        p("RefPatOpt", vec![]),
        p("RefinePat", vec![n("Path")]),
        p("RefinePat", vec![n("Literal")]),
        p("RefinePat", vec![t("_")]),
        p("TypeModeOpt", vec![t("@"), n("ModeSpec")]),
        p("TypeModeOpt", vec![]),
        p("BaseType", vec![n("PrimType")]),
        p("BaseType", vec![t("("), n("TypeListOpt"), t(")")]),
        p("BaseType", vec![n("BracketType")]),
        p("BaseType", vec![n("Path"), n("TypeArgsOpt")]),
        // Left-factored `[T; N]` vs `[T as Trait]::Assoc`
        p("BracketType", vec![t("["), n("Type"), n("BracketTypeTail")]),
        p("BracketTypeTail", vec![t(";"), t("IntLit"), t("]")]),
        p(
            "BracketTypeTail",
            vec![
                t("as"),
                t("UpperIdent"),
                n("TypeArgsOpt"),
                t("]"),
                t("::"),
                t("UpperIdent"),
            ],
        ),
        p("TypeArgsOpt", vec![t("["), n("TypeArgList"), t("]")]),
        p("TypeArgsOpt", vec![]),
        p("TypeArgList", vec![n("TypeArg"), n("TypeArgListTail")]),
        p("TypeArgListTail", vec![t(","), n("TypeArgListAfterComma")]),
        p("TypeArgListTail", vec![]),
        p(
            "TypeArgListAfterComma",
            vec![n("TypeArg"), n("TypeArgListTail")],
        ),
        p("TypeArgListAfterComma", vec![]),
        p("TypeArg", vec![t("eff"), n("EffTypeArg")]),
        p("TypeArg", vec![t("@"), n("IndexArg")]),
        p("TypeArg", vec![t("LowerIdent"), n("LowerTypeArgTail")]),
        p("TypeArg", vec![t("UpperIdent"), t("="), n("Type")]),
        p("TypeArg", vec![n("Type"), n("TypeArgPipeOpt")]),
        p(
            "LowerTypeArgTail",
            vec![t(":"), n("Path"), n("TypeArgsOpt"), n("EffRowVarTail")],
        ),
        p("LowerTypeArgTail", vec![n("EffRowVarTail")]),
        p(
            "TypeArgPipeOpt",
            vec![t("|"), t("LowerIdent"), n("EffRowVarTail")],
        ),
        p("TypeArgPipeOpt", vec![]),
        p(
            "LabeledRowArg",
            vec![
                t("LowerIdent"),
                t(":"),
                t("UpperIdent"),
                n("TypeArgsOpt"),
                n("RowTailOpt"),
            ],
        ),
        p("RowTailOpt", vec![t("|"), t("LowerIdent")]),
        p("RowTailOpt", vec![]),
        p("EffTypeArg", vec![t("LowerIdent")]),
        p("EffTypeArg", vec![t("["), n("EffRowOpt"), t("]")]),
        p("IndexArg", vec![t("("), n("Expr"), t(")")]),
        p("IndexArg", vec![t("IntLit")]),
        p("IndexArg", vec![t("LowerIdent")]),
        p("IndexArg", vec![t("UpperIdent")]),
        p("TypeListOpt", vec![n("Type"), n("TypeListTail")]),
        p("TypeListOpt", vec![]),
        p("TypeList", vec![n("Type"), n("TypeListTail")]),
        p("TypeListTail", vec![t(","), n("TypeListOpt")]),
        p("TypeListTail", vec![]),
        p("PrimType", vec![n("IntKind")]),
        p("PrimType", vec![n("FloatKind")]),
        p("PrimType", vec![t("bool")]),
        p("PrimType", vec![t("Unit")]),
        p("PrimType", vec![t("Never")]),
        p("PrimType", vec![t("u16le")]),
        p("PrimType", vec![t("u32le")]),
        p("PrimType", vec![t("u64le")]),
        p("PrimType", vec![t("u16be")]),
        p("PrimType", vec![t("u32be")]),
        p("PrimType", vec![t("u64be")]),
        p("EffClauseOpt", vec![n("EffClause")]),
        p("EffClauseOpt", vec![]),
        p("EffClause", vec![t("eff"), t("["), n("EffRowOpt"), t("]")]),
        p("EffRowOpt", vec![n("EffRow")]),
        p("EffRowOpt", vec![]),
        // LL(2): `LowerIdent ':'` -> labeled EffInst; `LowerIdent` with `|` / `]` -> row var union
        p("EffRow", vec![n("EffInst"), n("EffRowTail")]),
        p("EffRow", vec![t("LowerIdent"), n("EffRowVarTail")]),
        p("EffRowTail", vec![t(","), n("EffRowAfterComma")]),
        p(
            "EffRowTail",
            vec![t("|"), t("LowerIdent"), n("EffRowVarTail")],
        ),
        p("EffRowTail", vec![]),
        p("EffRowAfterComma", vec![n("EffInst"), n("EffRowTail")]),
        p(
            "EffRowAfterComma",
            vec![t("LowerIdent"), n("EffRowVarTail")],
        ),
        p(
            "EffRowVarTail",
            vec![t("|"), t("LowerIdent"), n("EffRowVarTail")],
        ),
        p("EffRowVarTail", vec![]),
        p(
            "EffInst",
            vec![
                t("LowerIdent"),
                t(":"),
                n("Path"),
                n("TypeArgsOpt"),
                n("GradeOpt"),
            ],
        ),
        p("EffInst", vec![n("Path"), n("TypeArgsOpt"), n("GradeOpt")]),
        p("GradeOpt", vec![t("@"), n("GradeExpr")]),
        p("GradeOpt", vec![]),
        p("GradeExpr", vec![t("<="), n("RefinePred")]),
        p("GradeExpr", vec![t("=="), n("RefinePred")]),
        p("GradeExpr", vec![t("exact")]),
        // ==================== 6. STATEMENTS, EXPRESSIONS & HANDLERS ============
        p("Block", vec![t("{"), n("BlockItems"), t("}")]),
        p("BlockItems", vec![n("LetStmt"), n("BlockItems")]),
        p("BlockItems", vec![n("UseModelStmt"), n("BlockItems")]),
        p("BlockItems", vec![n("Expr"), n("BlockExprTail")]),
        p("BlockItems", vec![]),
        p("BlockExprTail", vec![t(";"), n("BlockItems")]),
        p("BlockExprTail", vec![]),
        p(
            "LetStmt",
            vec![
                t("let"),
                n("GhostOpt"),
                n("MutOpt"),
                n("Pat"),
                n("TypeAnnOpt"),
                t("="),
                n("LetInitExpr"),
                n("LetElseOpt"),
                t(";"),
            ],
        ),
        // LetInitExpr: excludes bare `if` without `else` so `let p = e else { ... };` has no dangling-else.
        p("LetInitExpr", vec![n("FallbackExpr")]),
        p("MutOpt", vec![t("mut")]),
        p("MutOpt", vec![]),
        p("TypeAnnOpt", vec![t(":"), n("Type")]),
        p("TypeAnnOpt", vec![]),
        p("LetElseOpt", vec![t("else"), n("Block")]),
        p("LetElseOpt", vec![]),
        p(
            "UseModelStmt",
            vec![t("use"), t("model"), n("Path"), t(";")],
        ),
        p("ExprOpt", vec![n("Expr")]),
        p("ExprOpt", vec![]),
        p("Expr", vec![n("ControlExpr")]),
        p("ControlExpr", vec![n("HandleExpr")]),
        p("ControlExpr", vec![n("ModelScopeExpr")]),
        p("ControlExpr", vec![n("IfExpr")]),
        p("ControlExpr", vec![n("LoopExpr")]),
        p("ControlExpr", vec![n("WhileExpr")]),
        p("ControlExpr", vec![n("ForExpr")]),
        p("ControlExpr", vec![n("ClosureExpr")]),
        p("ControlExpr", vec![n("ReturnExpr")]),
        p("ControlExpr", vec![n("BreakExpr")]),
        p("ControlExpr", vec![n("ContinueExpr")]),
        p("ControlExpr", vec![n("GhostExpr")]),
        p("ControlExpr", vec![n("GenExpr")]),
        p("ControlExpr", vec![n("YieldExpr")]),
        p("Expr", vec![n("AssignExpr")]),
        // HeaderExpr: expression in `if`/`while`/`match` headers (no bare struct literal before `{`).
        p("HeaderExpr", vec![n("HeaderBinaryExpr")]),
        p(
            "HeaderBinaryExpr",
            vec![n("HeaderCastExpr"), n("HeaderBinaryTail")],
        ),
        p(
            "HeaderBinaryTail",
            vec![n("BinOp"), n("HeaderCastExpr"), n("HeaderBinaryTail")],
        ),
        p(
            "HeaderBinaryTail",
            vec![t("DottedBinOp"), n("HeaderCastExpr"), n("HeaderBinaryTail")],
        ),
        p("HeaderBinaryTail", vec![]),
        p("HeaderCastExpr", vec![n("HeaderUnaryExpr"), n("CastTail")]),
        p("HeaderUnaryExpr", vec![t("!"), n("HeaderPostfixExpr")]),
        p("HeaderUnaryExpr", vec![t("-"), n("HeaderPostfixExpr")]),
        p("HeaderUnaryExpr", vec![t("~"), n("HeaderPostfixExpr")]),
        p("HeaderUnaryExpr", vec![n("HeaderPostfixExpr")]),
        p(
            "HeaderPostfixExpr",
            vec![n("HeaderPrimaryExpr"), n("PostfixOpList")],
        ),
        p("HeaderPrimaryExpr", vec![n("Literal")]),
        p("HeaderPrimaryExpr", vec![n("TaggedDelimExpr")]),
        p("HeaderPrimaryExpr", vec![n("FloatBitPath")]),
        p("HeaderPrimaryExpr", vec![t("("), n("ParenExprTail")]),
        p("HeaderPrimaryExpr", vec![n("ArrayExpr")]),
        p(
            "HeaderPrimaryExpr",
            vec![t("UpperIdent"), n("UpperPathTail")],
        ),
        p(
            "HeaderPrimaryExpr",
            vec![t("LowerIdent"), n("HeaderLowerTail")],
        ),
        p(
            "HeaderPrimaryExpr",
            vec![n("UseRoot"), t("::"), n("PathAfterRoot")],
        ),
        p("HeaderLowerTail", vec![t("::"), n("PathAfterRoot")]),
        p("HeaderLowerTail", vec![]),
        p(
            "HandleExpr",
            vec![
                t("handle"),
                n("HandlerHeadList"),
                t("in"),
                n("Block"),
                t("with"),
                t("{"),
                n("ReturnClauseOpt"),
                n("OpClauseListOpt"),
                t("}"),
            ],
        ),
        p(
            "HandlerHeadList",
            vec![n("HandlerHead"), n("HandlerHeadListTail")],
        ),
        p(
            "HandlerHeadListTail",
            vec![t(","), n("HandlerHead"), n("HandlerHeadListTail")],
        ),
        p("HandlerHeadListTail", vec![]),
        p(
            "HandlerHead",
            vec![
                t("LowerIdent"),
                t(":"),
                n("Path"),
                n("TypeArgsOpt"),
                n("HandlerStateOpt"),
            ],
        ),
        p(
            "HandlerHead",
            vec![n("Path"), n("TypeArgsOpt"), n("HandlerStateOpt")],
        ),
        p(
            "HandlerStateOpt",
            vec![t("state"), n("Pat"), t("="), n("Expr")],
        ),
        p("HandlerStateOpt", vec![]),
        p(
            "ModelScopeExpr",
            vec![t("with"), t("model"), t("UpperIdent"), n("Block")],
        ),
        p(
            "ReturnClauseOpt",
            vec![t("return"), n("Pat"), t("=>"), n("Expr"), t(",")],
        ),
        p("ReturnClauseOpt", vec![]),
        p("CommaOpt", vec![t(",")]),
        p("CommaOpt", vec![]),
        p(
            "OpClauseListOpt",
            vec![n("OpClause"), n("OpClauseListTail")],
        ),
        p("OpClauseListOpt", vec![]),
        p("OpClauseListTail", vec![t(","), n("OpClauseListOpt")]),
        p("OpClauseListTail", vec![]),
        // LL(2): `LowerIdent '('` -> unqualified op; `LowerIdent '::'` -> labeled op; `UpperIdent ... '('` -> qualified op
        p("OpClause", vec![t("LowerIdent"), n("OpClauseLowerTail")]),
        p(
            "OpClause",
            vec![
                t("UpperIdent"),
                n("UpperPathTail"),
                t("("),
                n("PatListOpt"),
                t(")"),
                t("=>"),
                n("Expr"),
            ],
        ),
        p(
            "OpClauseLowerTail",
            vec![t("("), n("PatListOpt"), t(")"), t("=>"), n("Expr")],
        ),
        p(
            "OpClauseLowerTail",
            vec![
                t("::"),
                t("LowerIdent"),
                t("("),
                n("PatListOpt"),
                t(")"),
                t("=>"),
                n("Expr"),
            ],
        ),
        p(
            "MatchExpr",
            vec![
                t("match"),
                n("HeaderExpr"),
                t("{"),
                n("MatchArmListOpt"),
                t("}"),
            ],
        ),
        p(
            "MatchArmListOpt",
            vec![n("MatchArm"), n("MatchArmListTail")],
        ),
        p("MatchArmListOpt", vec![]),
        p("MatchArmListTail", vec![t(","), n("MatchArmListOpt")]),
        p("MatchArmListTail", vec![]),
        p(
            "MatchArm",
            vec![n("Pat"), n("MatchGuardOpt"), t("=>"), n("Expr")],
        ),
        p("MatchGuardOpt", vec![t("if"), n("HeaderExpr")]),
        p("MatchGuardOpt", vec![]),
        p(
            "IfExpr",
            vec![t("if"), n("CondHead"), n("Block"), n("ElseOpt")],
        ),
        p(
            "CondHead",
            vec![t("let"), n("Pat"), t("="), n("HeaderExpr")],
        ),
        p("CondHead", vec![n("HeaderExpr")]),
        p("ElseOpt", vec![t("else"), n("ElseBody")]),
        p("ElseOpt", vec![]),
        p("ElseBody", vec![n("IfExpr")]),
        p("ElseBody", vec![n("Block")]),
        p("LoopExpr", vec![t("loop"), n("Block")]),
        p("WhileExpr", vec![t("while"), n("CondHead"), n("Block")]),
        p(
            "ForExpr",
            vec![t("for"), n("Pat"), t("in"), n("ForIter"), n("Block")],
        ),
        p("ForIter", vec![t("inout"), n("HeaderPostfixExpr")]),
        p("ForIter", vec![n("HeaderBinaryExpr"), n("RangeTailOpt")]),
        p("RangeTailOpt", vec![t(".."), n("HeaderBinaryExpr")]),
        p("RangeTailOpt", vec![t("..="), n("HeaderBinaryExpr")]),
        p("RangeTailOpt", vec![]),
        p(
            "GenExpr",
            vec![
                t("linear"),
                t("gen"),
                n("RetTypeOpt"),
                n("EffClauseOpt"),
                n("Block"),
            ],
        ),
        p(
            "GenExpr",
            vec![t("gen"), n("RetTypeOpt"), n("EffClauseOpt"), n("Block")],
        ),
        p("YieldExpr", vec![t("yield"), n("YieldTail")]),
        p("YieldTail", vec![t("from"), n("InoutOpt"), n("Expr")]),
        p("YieldTail", vec![n("Expr")]),
        p("YieldTail", vec![]),
        p("InoutOpt", vec![t("inout")]),
        p("InoutOpt", vec![]),
        p("ReturnExpr", vec![t("return"), n("ExprOpt")]),
        p("BreakExpr", vec![t("break"), n("ExprOpt")]),
        p("ContinueExpr", vec![t("continue")]),
        p("ClosureExpr", vec![t("||"), n("ClosureTail")]),
        p(
            "ClosureExpr",
            vec![t("|"), n("ClosureParams"), t("|"), n("ClosureTail")],
        ),
        p("ClosureTail", vec![n("TypeModeOpt"), n("ClosureBody")]),
        p(
            "ClosureBody",
            vec![t("->"), n("NonEffType"), n("EffClauseOpt"), n("Block")],
        ),
        p("ClosureBody", vec![n("EffClause"), n("Block")]),
        p("ClosureBody", vec![n("Expr")]),
        p(
            "ClosureParams",
            vec![n("ClosureParam"), n("ClosureParamsTail")],
        ),
        p("ClosureParamsTail", vec![t(","), n("ClosureParams")]),
        p("ClosureParamsTail", vec![]),
        p("ClosureParam", vec![t("cap"), t("LowerIdent")]),
        p("ClosureParam", vec![n("Param")]),
        p("GhostExpr", vec![n("GhostMod"), n("PrimaryExpr")]),
        p(
            "RegionExpr",
            vec![t("region"), t("LowerIdent"), n("RegionCapOpt"), n("Block")],
        ),
        p("RegionCapOpt", vec![t("("), n("RegionCapArg"), t(")")]),
        p("RegionCapOpt", vec![]),
        p("RegionCapArg", vec![t("cap"), t("="), t("IntLit")]),
        p("RegionCapArg", vec![t("IntLit")]),
        p("AssignExpr", vec![n("FallbackExpr"), n("AssignTailOpt")]),
        p("AssignTailOpt", vec![n("AssignOp"), n("Expr")]),
        p("AssignTailOpt", vec![]),
        p("AssignOp", vec![t("=")]),
        p("AssignOp", vec![t("+=")]),
        p("AssignOp", vec![t("-=")]),
        p("AssignOp", vec![t("*=")]),
        p("AssignOp", vec![t("/=")]),
        p("AssignOp", vec![t("%=")]),
        p("AssignOp", vec![t("|=")]),
        p("AssignOp", vec![t("&=")]),
        p("AssignOp", vec![t("^=")]),
        p("AssignOp", vec![t("<<=")]),
        p("AssignOp", vec![t(">>=")]),
        p("FallbackExpr", vec![n("PipeExpr"), n("FallbackTailOpt")]),
        p("FallbackTailOpt", vec![t("??"), n("FallbackExpr")]),
        p("FallbackTailOpt", vec![t("!?"), n("FallbackExpr")]),
        p("FallbackTailOpt", vec![]),
        p("PipeExpr", vec![n("BinaryExpr"), n("PipeTail")]),
        p("PipeTail", vec![t("|>"), n("BinaryExpr"), n("PipeTail")]),
        p("PipeTail", vec![t("|?>"), n("BinaryExpr"), n("PipeTail")]),
        p("PipeTail", vec![]),
        p("BinaryExpr", vec![n("CastExpr"), n("BinaryTail")]),
        p(
            "BinaryTail",
            vec![n("BinOp"), n("CastExpr"), n("BinaryTail")],
        ),
        p(
            "BinaryTail",
            vec![t("DottedBinOp"), n("CastExpr"), n("BinaryTail")],
        ),
        p("BinaryTail", vec![]),
        p("CastExpr", vec![n("UnaryExpr"), n("CastTail")]),
        p("CastTail", vec![t(":>"), n("CastKind"), n("CastTail")]),
        p("CastTail", vec![t("as%"), n("IntKind"), n("CastTail")]),
        p("CastTail", vec![t("as?"), n("IntKind"), n("CastTail")]),
        p("CastTail", vec![t("as|"), n("IntKind"), n("CastTail")]),
        p("CastTail", vec![]),
        p("CastKind", vec![n("IntKind")]),
        p("CastKind", vec![n("FloatKind")]),
        p("IntKind", vec![t("u8")]),
        p("IntKind", vec![t("u16")]),
        p("IntKind", vec![t("u32")]),
        p("IntKind", vec![t("u64")]),
        p("IntKind", vec![t("u128")]),
        p("IntKind", vec![t("usize")]),
        p("IntKind", vec![t("i8")]),
        p("IntKind", vec![t("i16")]),
        p("IntKind", vec![t("i32")]),
        p("IntKind", vec![t("i64")]),
        p("IntKind", vec![t("i128")]),
        p("IntKind", vec![t("isize")]),
        p("FloatKind", vec![t("f32")]),
        p("FloatKind", vec![t("f64")]),
        p("BinOp", vec![t("||")]),
        p("BinOp", vec![t("&&")]),
        p("BinOp", vec![t("==")]),
        p("BinOp", vec![t("!=")]),
        p("BinOp", vec![t("<")]),
        p("BinOp", vec![t("<=")]),
        p("BinOp", vec![t(">")]),
        p("BinOp", vec![t(">=")]),
        p("BinOp", vec![t("|")]),
        p("BinOp", vec![t("^")]),
        p("BinOp", vec![t("&")]),
        p("BinOp", vec![t("<<")]),
        p("BinOp", vec![t(">>")]),
        p("BinOp", vec![t("<<%")]),
        p("BinOp", vec![t(">>%")]),
        p("BinOp", vec![t("+")]),
        p("BinOp", vec![t("-")]),
        p("BinOp", vec![t("+%")]),
        p("BinOp", vec![t("-%")]),
        p("BinOp", vec![t("+|")]),
        p("BinOp", vec![t("-|")]),
        p("BinOp", vec![t("*")]),
        p("BinOp", vec![t("/")]),
        p("BinOp", vec![t("%")]),
        p("BinOp", vec![t("*%")]),
        p("BinOp", vec![t("*|")]),
        p("PrefixExpr", vec![t("!"), n("PostfixExpr")]),
        p("PrefixExpr", vec![t("-"), n("PostfixExpr")]),
        p("PrefixExpr", vec![t("~"), n("PostfixExpr")]),
        p("UnaryExpr", vec![n("PrefixExpr")]),
        p("UnaryExpr", vec![n("PostfixExpr")]),
        p("PostfixExpr", vec![n("PrimaryExpr"), n("PostfixOpList")]),
        p("PostfixOpList", vec![n("PostfixOp"), n("PostfixOpList")]),
        p("PostfixOpList", vec![]),
        p("PostfixOp", vec![t("("), n("ArgListOpt"), t(")")]),
        p("PostfixOp", vec![t("["), n("BracketPostfixTail")]),
        p("PostfixOp", vec![t("."), t("LowerIdent")]),
        p("PostfixOp", vec![t("?")]),
        // LL(2) bracket postfix: `'[' '?'` vs `'[' TypeArgs` vs `'[' IndexSel`
        p("BracketPostfixTail", vec![t("?"), n("Expr"), t("]")]),
        p(
            "BracketPostfixTail",
            vec![t("eff"), n("EffTypeArg"), n("GenericCallTail")],
        ),
        p(
            "BracketPostfixTail",
            vec![t("@"), n("IndexArg"), n("GenericCallTail")],
        ),
        p(
            "BracketPostfixTail",
            vec![n("PrimType"), n("GenericCallTail")],
        ),
        p(
            "BracketPostfixTail",
            vec![n("LabeledRowArg"), n("GenericCallTail")],
        ),
        p(
            "GenericCallTail",
            vec![
                n("TypeArgListTail"),
                t("]"),
                t("("),
                n("ArgListOpt"),
                t(")"),
            ],
        ),
        // Generic arguments take precedence only at the first token of a
        // postfix bracket. Keep the unrestricted Expr in parameter places,
        // parenthesized expressions, later indices and right operands.
        p(
            "BracketPostfixTail",
            vec![n("FnType"), n("GenericCallTail")],
        ),
        p(
            "BracketPostfixTail",
            vec![n("DynType"), n("GenericCallTail")],
        ),
        p(
            "BracketPostfixTail",
            vec![n("BracketType"), n("GenericCallTail")],
        ),
        p(
            "BracketPostfixTail",
            vec![
                t("UpperIdent"),
                n("UpperPathTail"),
                n("TypeArgsOpt"),
                n("GenericCallTail"),
            ],
        ),
        p(
            "BracketPostfixTail",
            vec![
                n("UseRoot"),
                t("::"),
                n("PathAfterRoot"),
                n("TypeArgsOpt"),
                n("GenericCallTail"),
            ],
        ),
        p("BracketPostfixTail", vec![n("PostfixIndex"), t("]")]),
        p("PostfixIndex", vec![t(".."), n("ExprOpt")]),
        p("PostfixIndex", vec![n("ControlExpr"), n("IndexSelTail")]),
        p(
            "PostfixIndex",
            vec![
                n("IndexHead"),
                n("CastTail"),
                n("BinaryTail"),
                n("PipeTail"),
                n("FallbackTailOpt"),
                n("AssignTailOpt"),
                n("IndexSelTail"),
            ],
        ),
        p("IndexHead", vec![n("PrefixExpr")]),
        p("IndexHead", vec![n("IndexPrimary"), n("PostfixOpList")]),
        p("ArgListOpt", vec![n("Arg"), n("ArgListTail")]),
        p("ArgListOpt", vec![]),
        p("ArgListTail", vec![t(","), n("ArgListOpt")]),
        p("ArgListTail", vec![]),
        // `ghost`/`@0` in an argument is parsed via `GhostExpr` inside `Expr` (or `GhostMod PassMode Expr`).
        p("Arg", vec![n("PassMode"), n("Expr"), n("ArgPlaceOpt")]),
        p(
            "Arg",
            vec![n("GhostMod"), n("PassMode"), n("Expr"), n("ArgPlaceOpt")],
        ),
        p("Arg", vec![n("Expr"), n("ArgPlaceOpt")]),
        p(
            "ArgPlaceOpt",
            vec![t("."), t("{"), n("PlaceTreeList"), t("}")],
        ),
        p("ArgPlaceOpt", vec![]),
        // PrimaryExpr (LL(2) disambiguates `(` PassMode vs `(` Expr, and `LowerIdent ::` vs `LowerIdent`)
        p("PrimaryExpr", vec![n("IndexPrimary")]),
        p("PrimaryExpr", vec![n("ArrayExpr")]),
        p("IndexPrimary", vec![n("Literal")]),
        p("IndexPrimary", vec![n("TaggedDelimExpr")]),
        p("IndexPrimary", vec![n("FloatBitPath")]),
        p("IndexPrimary", vec![t("("), n("ParenExprTail")]),
        p("IndexPrimary", vec![n("Block")]),
        p("IndexPrimary", vec![n("MatchExpr")]),
        p("IndexPrimary", vec![n("RegionExpr")]),
        p(
            "PrimaryExpr",
            vec![t("UpperIdent"), n("UpperPathTail"), n("StructInitOpt")],
        ),
        p("IndexPrimary", vec![t("LowerIdent"), n("LowerPrimaryTail")]),
        p(
            "PrimaryExpr",
            vec![
                n("UseRoot"),
                t("::"),
                n("PathAfterRoot"),
                n("StructInitOpt"),
            ],
        ),
        p(
            "ParenExprTail",
            vec![
                n("PassMode"),
                n("Expr"),
                t(")"),
                t("."),
                t("LowerIdent"),
                n("TypeArgsOpt"),
                t("("),
                n("ArgListOpt"),
                t(")"),
            ],
        ),
        p("ParenExprTail", vec![n("ExprListOpt"), t(")")]),
        p(
            "LowerPrimaryTail",
            vec![t("::"), n("PathAfterRoot"), n("StructInitOpt")],
        ),
        p("LowerPrimaryTail", vec![]),
        p("StructInitOpt", vec![t("{"), n("FieldInitListOpt"), t("}")]),
        p("StructInitOpt", vec![]),
        p("FieldInitListOpt", vec![t(".."), n("Expr"), n("CommaOpt")]),
        p(
            "FieldInitListOpt",
            vec![t("LowerIdent"), n("FieldInitValOpt"), n("FieldInitTail")],
        ),
        p("FieldInitListOpt", vec![]),
        p("FieldInitValOpt", vec![t(":"), n("Expr")]),
        p("FieldInitValOpt", vec![]),
        p("FieldInitTail", vec![t(","), n("FieldInitListOpt")]),
        p("FieldInitTail", vec![]),
        p("ArrayExpr", vec![t("["), n("ArrayBodyOpt"), t("]")]),
        p("ArrayBodyOpt", vec![n("Expr"), n("ArrayBodyTail")]),
        p("ArrayBodyOpt", vec![]),
        p("ArrayBodyTail", vec![t(";"), t("IntLit")]),
        p("ArrayBodyTail", vec![t(","), n("ExprListOpt")]),
        p("ArrayBodyTail", vec![]),
        p("ExprListOpt", vec![n("Expr"), n("ExprListTail")]),
        p("ExprListOpt", vec![]),
        p("ExprList", vec![n("Expr"), n("ExprListTail")]),
        p("ExprListTail", vec![t(","), n("ExprListOpt")]),
        p("ExprListTail", vec![]),
        p("TaggedDelimExpr", vec![t("TagIdent"), n("TaggedDelimBody")]),
        p("TaggedDelimBody", vec![t("StringLit")]),
        p("TaggedDelimBody", vec![n("SugarGroup")]),
        p("SugarGroup", vec![t("{"), t("SugarToken"), t("}")]),
        p(
            "FloatBitPath",
            vec![n("FloatKind"), t("::"), t("from_bits")],
        ),
        // Paths (left-factored for LL(2))
        p("Path", vec![t("UpperIdent"), n("UpperPathTail")]),
        p("Path", vec![t("LowerIdent"), t("::"), n("PathAfterRoot")]),
        p("Path", vec![n("UseRoot"), t("::"), n("PathAfterRoot")]),
        p("PathAfterRoot", vec![t("UpperIdent"), n("UpperPathTail")]),
        p("PathAfterRoot", vec![t("LowerIdent"), n("LowerPathTail")]),
        p("LowerPathTail", vec![t("::"), n("PathAfterRoot")]),
        p("LowerPathTail", vec![]),
        p(
            "UpperPathTail",
            vec![t("::"), n("Ident"), n("UpperPathTail")],
        ),
        p("UpperPathTail", vec![]),
        // ==================== 7. PATTERNS & LEXICAL TOKENS =====================
        p("Pat", vec![n("PatAtom"), n("PatOrTail")]),
        p("PatOrTail", vec![t("|"), n("PatAtom"), n("PatOrTail")]),
        p("PatOrTail", vec![]),
        p("PatAtom", vec![t("_")]),
        p("PatAtom", vec![t("("), n("PatListOpt"), t(")")]),
        p("PatAtom", vec![t("-"), t("IntLit"), n("RangePatTailOpt")]),
        p("PatAtom", vec![t("IntLit"), n("RangePatTailOpt")]),
        p("PatAtom", vec![t("CharacterLit"), n("RangePatTailOpt")]),
        p("PatAtom", vec![t("ByteLit"), n("RangePatTailOpt")]),
        p("PatAtom", vec![t("FloatLit")]),
        p("PatAtom", vec![t("StringLit")]),
        p("PatAtom", vec![t("ByteStringLit")]),
        p("PatAtom", vec![t("true")]),
        p("PatAtom", vec![t("false")]),
        p(
            "PatAtom",
            vec![t("UpperIdent"), n("UpperPathTail"), n("PathPatTail")],
        ),
        p(
            "PatAtom",
            vec![n("UseRoot"), t("::"), n("PathAfterRoot"), n("PathPatTail")],
        ),
        p("PatAtom", vec![t("LowerIdent"), n("LowerPatTail")]),
        p(
            "LowerPatTail",
            vec![t("::"), n("PathAfterRoot"), n("PathPatTail")],
        ),
        p("LowerPatTail", vec![n("SugarGroup")]),
        p("LowerPatTail", vec![]),
        p("PathPatTail", vec![t("("), n("PatListOpt"), t(")")]),
        p("PathPatTail", vec![t("{"), n("FieldPatListOpt"), t("}")]),
        p("PathPatTail", vec![n("RangePatOp"), n("RangeBound")]),
        p("PathPatTail", vec![]),
        p("RangePatTailOpt", vec![n("RangePatOp"), n("RangeBound")]),
        p("RangePatTailOpt", vec![]),
        p("RangePatOp", vec![t("..=")]),
        p("RangePatOp", vec![t("..")]),
        p("RangeBound", vec![t("-"), t("IntLit")]),
        p("RangeBound", vec![t("IntLit")]),
        p("RangeBound", vec![t("CharacterLit")]),
        p("RangeBound", vec![t("ByteLit")]),
        p("RangeBound", vec![n("Path")]),
        p("PatListOpt", vec![n("Pat"), n("PatListTail")]),
        p("PatListOpt", vec![]),
        p("PatListTail", vec![t(","), n("PatListOpt")]),
        p("PatListTail", vec![]),
        p("FieldPatListOpt", vec![t(".."), n("CommaOpt")]),
        p(
            "FieldPatListOpt",
            vec![t("LowerIdent"), n("FieldPatBindOpt"), n("FieldPatTail")],
        ),
        p("FieldPatListOpt", vec![]),
        p("FieldPatBindOpt", vec![t(":"), n("Pat")]),
        p("FieldPatBindOpt", vec![]),
        p("FieldPatTail", vec![t(","), n("FieldPatListOpt")]),
        p("FieldPatTail", vec![]),
        p("Literal", vec![t("IntLit")]),
        p("Literal", vec![t("FloatLit")]),
        p("Literal", vec![t("StringLit")]),
        p("Literal", vec![t("CharacterLit")]),
        p("Literal", vec![t("ByteLit")]),
        p("Literal", vec![t("ByteStringLit")]),
        p("Literal", vec![t("true")]),
        p("Literal", vec![t("false")]),
    ];

    Grammar {
        start: START_SYMBOL,
        productions,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normative_surface_grammar_is_unambiguously_ll2() {
        let grammar = normative_ll2_grammar();
        let report = grammar.verify_ll2();
        assert!(
            report.undefined_nonterminals.is_empty(),
            "undefined nonterminals: {:?}",
            report.undefined_nonterminals
        );
        assert!(
            report.unreachable_nonterminals.is_empty(),
            "unreachable nonterminals: {:?}",
            report.unreachable_nonterminals
        );
        assert!(
            report.unproductive_nonterminals.is_empty(),
            "unproductive nonterminals: {:?}",
            report.unproductive_nonterminals
        );
        assert!(
            report.conflicts.is_empty(),
            "LL(2) conflicts found:\n{}",
            report
                .conflicts
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("\n")
        );
        assert!(report.is_valid_ll2());
    }

    #[test]
    fn missing_start_is_not_an_empty_language_certificate() {
        let report = Grammar {
            start: START_SYMBOL,
            productions: Vec::new(),
        }
        .verify_ll2();
        assert_eq!(report.undefined_nonterminals, [START_SYMBOL]);
        assert!(!report.is_valid_ll2());
    }

    #[test]
    fn nullable_predictions_include_the_callers_suffix_and_eof() {
        let grammar = Grammar {
            start: "S",
            productions: vec![
                p("S", vec![n("Nested"), n("Tail")]),
                p("Nested", vec![n("Prefix")]),
                p("Prefix", vec![]),
                p("Prefix", vec![t("a")]),
                p("Tail", vec![]),
                p("Tail", vec![t("b")]),
            ],
        };
        let choices = grammar.checked_predictions().unwrap();
        for prefix in [&[EOF_TERMINAL][..], &["b", EOF_TERMINAL]] {
            assert!(choices.select("Prefix", prefix).unwrap().rhs.is_empty());
        }
        for prefix in [["a", "b"], ["a", EOF_TERMINAL]] {
            assert_eq!(choices.select("Prefix", &prefix).unwrap().rhs, [t("a")]);
        }
        assert!(choices.select("Prefix", &["b"]).is_none());
        assert!(
            choices
                .select("Prefix", &["a", "b", EOF_TERMINAL])
                .is_none()
        );
        assert!(choices.select("Prefix", &[]).is_none());
        assert!(choices.select("Missing", &[EOF_TERMINAL]).is_none());
        for (tokens, expected) in [
            (&[][..], [0, 0, 0, 0]),
            (&["a"], [0, 0, 1, 0]),
            (&["b"], [0, 0, 0, 1]),
            (&["a", "b"], [0, 0, 1, 1]),
        ] {
            let cost = tokens.len() + expected.len();
            assert_eq!(choices.parse_trace(tokens, cost), Ok(expected.to_vec()));
            assert_eq!(
                choices.parse_trace(tokens, cost - 1),
                Err(TraceError::Exhausted)
            );
        }
        for tokens in [
            &["b", "a"][..],
            &["a", "b", "b"],
            &[EOF_TERMINAL],
            &["a", EOF_TERMINAL],
        ] {
            assert_eq!(
                choices.parse_trace(tokens, usize::MAX),
                Err(TraceError::Rejected)
            );
        }
    }

    #[test]
    fn complete_module_trace_matches_alternatives_in_declaration_order() {
        let grammar = normative_ll2_grammar();
        let table = grammar.checked_predictions().unwrap();
        let tokens = ["test", "{", "test", "{", "}", "}"];
        // ScriptFile, then its three empty optional parts (BOM, shebang, inner
        // docs), then Module, ModuleItem, TestBlock, the nested module and
        // three empty Modules.
        let expected = vec![0, 1, 1, 1, 0, 0, 0, 0, 0, 0, 1, 1, 1];
        let budget = tokens.len() + expected.len();
        assert_eq!(table.parse_trace(&tokens, budget), Ok(expected));
        assert_eq!(table.parse_trace(&[], 0), Err(TraceError::Exhausted));
        for invalid in [
            &tokens[..tokens.len() - 1],
            &["test", "{", "}", "}"],
            &["test", "{", ")", "}"],
        ] {
            assert_eq!(
                table.parse_trace(invalid, budget),
                Err(TraceError::Rejected)
            );
        }
    }

    /// Export actual analyzed facts, replayed decisions and stack outcomes
    /// as data for the independent Lean checker. The ordinary Rust test
    /// always checks the selected production references and trace boundaries.
    #[test]
    fn certificate_covers_every_decision_and_trace_boundary() {
        use std::fmt::Write;

        const OUTPUT: &str = "VESPER_GRAMMAR_CERTIFICATE";
        const HEADER: &str = "grammar";
        const RULE: &str = "rule";
        const TERMINAL: &str = "t";
        const REFERENCE: &str = "n";
        const FIRST: &str = "first";
        const FOLLOW: &str = "follow";
        const PICK: &str = "pick";
        const TRACE: &str = "trace";
        const EXHAUSTED: &str = "exhausted";
        const REJECTED: &str = "rejected";
        const SEPARATOR: &str = "\t";
        const NESTED: &[&str] = &["test", "{", "test", "{", "}", "}"];
        const TRACE_BUDGET: usize = 24;

        let grammar = normative_ll2_grammar();
        let table = grammar.checked_predictions().unwrap();
        let (report, first, follow) = grammar.analyze(|_, _, _| {});
        assert!(report.is_valid_ll2());
        let mut data = format!(
            "{HEADER}\t{LOOKAHEAD_K}\t{}\t{EOF_TERMINAL}\n",
            grammar.start
        );
        let mut rules = BTreeMap::new();
        for production in &grammar.productions {
            let name = production.lhs;
            assert!(!name.contains(['\t', '\n', '\r']));
            rules.entry(name).or_insert_with(Vec::new).push(production);
            write!(data, "{RULE}\t{name}").unwrap();
            for symbol in &production.rhs {
                let (tag, text) = match symbol {
                    Symbol::Terminal(text) => (TERMINAL, text),
                    Symbol::NonTerminal(text) => (REFERENCE, text),
                };
                assert!(!text.contains(['\t', '\n', '\r']));
                write!(data, "\t{tag}{text}").unwrap();
            }
            data.push('\n');
        }
        for (tag, facts) in [(FIRST, first), (FOLLOW, follow)] {
            for (name, words) in facts {
                for word in words {
                    write!(data, "{tag}\t{name}").unwrap();
                    for token in word.0 {
                        write!(data, "\t{token}").unwrap();
                    }
                    data.push('\n');
                }
            }
        }
        for (&name, row) in &table.rows {
            for (key, decision) in row {
                let i = decision.index;
                assert!(std::ptr::eq(rules[name][i], decision.production));
                write!(data, "{PICK}\t{name}\t{i}").unwrap();
                for token in &key.0 {
                    write!(data, "\t{token}").unwrap();
                }
                data.push('\n');
            }
        }
        let complete = table.parse_trace(NESTED, TRACE_BUDGET).unwrap();
        let cost = NESTED.len() + complete.len();
        assert_eq!(table.parse_trace(NESTED, cost), Ok(complete));
        assert_eq!(
            table.parse_trace(NESTED, cost - 1),
            Err(TraceError::Exhausted)
        );
        let inputs = (0..=NESTED.len()).map(|end| &NESTED[..end]).chain([
            &[EOF_TERMINAL][..],
            &["test", "{", "}", "}"],
            &["test", "{", ")", "}"],
        ]);
        for input in inputs {
            for fuel in 0..=TRACE_BUDGET {
                let expected = match table.parse_trace(input, fuel) {
                    Ok(trace) => trace
                        .iter()
                        .map(usize::to_string)
                        .collect::<Vec<_>>()
                        .join(","),
                    Err(TraceError::Exhausted) => EXHAUSTED.into(),
                    Err(TraceError::Rejected) => REJECTED.into(),
                };
                write!(data, "{TRACE}\t{fuel}\t{expected}").unwrap();
                if !input.is_empty() {
                    write!(data, "\t{}", input.join(SEPARATOR)).unwrap();
                }
                data.push('\n');
            }
        }
        if let Some(path) = std::env::var_os(OUTPUT) {
            std::fs::write(path, data).unwrap();
        }
    }

    #[test]
    fn prediction_replay_rejects_missing_closure_facts() {
        let grammar = Grammar {
            start: "S",
            productions: vec![p("S", vec![n("A"), t("b"), t("c")]), p("A", vec![t("a")])],
        };
        let (_, first, follow) = grammar.analyze(|_, _, _| {});
        let table = replay(&grammar, &first, &follow).unwrap();
        assert!(table.select("A", &["a", "b"]).is_some());
        let mut missing = first.clone();
        missing.get_mut("S").unwrap().clear();
        assert!(replay(&grammar, &missing, &follow).is_none());
        for name in ["A", "S"] {
            let mut missing = follow.clone();
            missing.get_mut(name).unwrap().clear();
            assert!(replay(&grammar, &first, &missing).is_none());
        }
    }

    #[test]
    fn nullable_and_nonempty_alternatives_can_conflict_at_the_call_site() {
        let grammar = Grammar {
            start: "S",
            productions: vec![
                p("S", vec![n("A"), t("x"), t("x")]),
                p("A", vec![]),
                p("A", vec![t("x")]),
            ],
        };
        let (report, first, follow) = grammar.analyze(|_, _, _| {});
        assert_eq!(report.conflicts[0].overlap, [Lookahead(vec!["x", "x"])]);
        assert!(replay(&grammar, &first, &follow).is_none());
        assert!(grammar.checked_predictions().is_none());
    }

    #[test]
    fn bracket_predictions_agree_with_the_parser() {
        use crate::ast::{ExprKind, Item, Statement};
        use crate::lexer::{TokenKind, lex};
        use crate::parser::parse;
        const BRACKET: &str = "BracketPostfixTail";
        const INDEX: &str = "PostfixIndex";
        const PRIMITIVE: &str = "PrimType";
        const UPPER: &str = "UpperIdent";
        const DYN: &str = "dyn";
        const LOWER: &str = "LowerIdent";
        const INTEGER: &str = "IntLit";
        const EFFECT: &str = "eff";
        let grammar = normative_ll2_grammar();
        let predictions = grammar.checked_predictions().expect("invalid LL(2) table");
        for (operand, expected) in [
            ("k", n(INDEX)),
            ("eff", n(INDEX)),
            ("r#eff", n(INDEX)),
            ("1", n(INDEX)),
            ("eff /* row */ k", t(EFFECT)),
            ("eff [Log]", t(EFFECT)),
            ("@k", t("@")),
            ("@16", t("@")),
            ("@(k + 1)", t("@")),
            ("io: Log | k", n("LabeledRowArg")),
            ("u8", n(PRIMITIVE)),
            ("u16le", n(PRIMITIVE)),
            ("u32le", n(PRIMITIVE)),
            ("u64le", n(PRIMITIVE)),
            ("u16be", n(PRIMITIVE)),
            ("u32be", n(PRIMITIVE)),
            ("u64be", n(PRIMITIVE)),
            ("u8be", n(INDEX)),
            ("f32", n(PRIMITIVE)),
            ("f64", n(PRIMITIVE)),
            ("f32::from_bits(1)", n(INDEX)),
            ("f64 /* bits */ ::from_bits(2)", n(INDEX)),
            ("dyn self::Trait", n("DynType")),
            ("dyn m::Trait", n("DynType")),
            ("u64, eff k", n(PRIMITIVE)),
            ("T", t(UPPER)),
            ("Box[T]", t(UPPER)),
            ("[u8; 4]", n("BracketType")),
            ("fn(u8) -> u8", n("FnType")),
            ("linear fn() -> u64", n("FnType")),
            ("self::m::T", n("UseRoot")),
            ("dyn Trait", n("DynType")),
            ("dyn", n(INDEX)),
            ("(T)", n(INDEX)),
            ("k + T", n(INDEX)),
        ] {
            let source = format!("fn test_case() {{ f[{operand}](x); }}");
            let (tokens, errors) = lex(&source);
            assert!(errors.is_empty(), "{source}: {errors:?}");
            let mut tokens = tokens.iter().filter(|token| !token.kind.trivia());
            tokens
                .find(|token| token.kind == TokenKind::LBracket)
                .unwrap();
            let look: Vec<_> = tokens.take(LOOKAHEAD_K + 1).collect();
            let pair = &look[..LOOKAHEAD_K];
            let mut names = Vec::new();
            for (i, token) in pair.iter().enumerate() {
                let spelling = &source[token.span.start..token.span.end];
                let class = match token.kind {
                    TokenKind::Upper => UPPER,
                    TokenKind::Lower
                        if spelling == DYN
                            && i == 0
                            && (pair[1].kind == TokenKind::Upper
                                || (matches!(
                                    pair[1].kind,
                                    TokenKind::Lower | TokenKind::SelfKw
                                ) && look
                                    .get(LOOKAHEAD_K)
                                    .is_some_and(|token| token.kind == TokenKind::ColonColon))) =>
                    {
                        DYN
                    }
                    TokenKind::Lower if crate::parser::argument_type_name(spelling) => spelling,
                    TokenKind::Lower => LOWER,
                    TokenKind::Int => INTEGER,
                    TokenKind::Eff
                        if i == 0
                            && !matches!(pair[1].kind, TokenKind::LBracket | TokenKind::Lower) =>
                    {
                        LOWER
                    }
                    _ => spelling,
                };
                names.push(class);
            }
            let selected = predictions
                .select(BRACKET, &names)
                .and_then(|prod| prod.rhs.first());
            assert_eq!(selected, Some(&expected), "{source}");
            let parsed = parse(&source);
            assert!(
                parsed.diagnostics.is_empty(),
                "{source}: {:?}",
                parsed.diagnostics
            );
            let Item::Function(function) = &parsed.module.items[0] else {
                panic!("{source}")
            };
            let ExprKind::Block { statements, .. } = &function.body.as_ref().unwrap().kind else {
                panic!("{source}")
            };
            let Statement::Expr(call) = &statements[0] else {
                panic!("{source}")
            };
            let ExprKind::Call { callee, types, .. } = &call.kind else {
                panic!("{source}")
            };
            if expected == n(PRIMITIVE) {
                assert_eq!(types[0].name(), names[0], "{source}");
            }
            let indexed = expected == n(INDEX);
            assert_eq!(
                matches!(callee.kind, ExprKind::Index(..)),
                indexed,
                "{source}"
            );
            assert_eq!(types.is_empty(), indexed, "{source}");
        }
    }

    #[test]
    fn ll2_verifier_detects_ambiguous_grammar() {
        let ambiguous = Grammar {
            start: "S",
            productions: vec![
                p("S", vec![t("a"), t("b"), t("c")]),
                p("S", vec![t("a"), t("b"), t("d")]),
            ],
        };
        let report = ambiguous.verify_ll2();
        assert!(!report.is_valid_ll2());
        assert!(ambiguous.checked_predictions().is_none());
        assert_eq!(report.conflicts.len(), 1);
        assert_eq!(report.conflicts[0].nonterminal, "S");
    }
}
