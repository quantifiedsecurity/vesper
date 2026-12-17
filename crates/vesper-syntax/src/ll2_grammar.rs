//! Machine-verifiable normative LL(2) surface grammar for Vesper (Chapter 2.2, GRAM-01..06).
//!
//! This module encodes the complete left-factored, non-left-recursive context-free grammar
//! corresponding to Section 2.2 of the Vesper manuscript and provides an exact LL(2)
//! `FIRST_2` / `FOLLOW_2` / `PREDICT_2` conflict verifier.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// Maximum lookahead depth verified by this analyzer.
pub const LOOKAHEAD_K: usize = 2;

/// Upper bound on fixed-point iterations to guard against malformed inputs.
const MAX_FIXPOINT_ITERS: usize = 2048;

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

impl Grammar {
    /// Returns all nonterminals defined on the left-hand side of at least one production.
    pub fn nonterminals(&self) -> BTreeSet<&'static str> {
        self.productions.iter().map(|p| p.lhs).collect()
    }

    /// Verifies that the grammar is well-formed and unambiguously LL(2).
    pub fn verify_ll2(&self) -> Ll2Report {
        let defined = self.nonterminals();

        // 1. Check undefined nonterminals.
        let mut undefined = BTreeSet::new();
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
        for _ in 0..MAX_FIXPOINT_ITERS {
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
        for _ in 0..MAX_FIXPOINT_ITERS {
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
        for _ in 0..MAX_FIXPOINT_ITERS {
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
        for _ in 0..MAX_FIXPOINT_ITERS {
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
                .map(|prod| {
                    let rhs_first = first_of_seq(&prod.rhs, &first, LOOKAHEAD_K);
                    concat_sets(&rhs_first, &nt_follow, LOOKAHEAD_K)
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

        Ll2Report {
            nonterminal_count: defined.len(),
            production_count: self.productions.len(),
            undefined_nonterminals: undefined.into_iter().collect(),
            unreachable_nonterminals: unreachable,
            unproductive_nonterminals: unproductive,
            conflicts,
        }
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
        p("TypeParam", vec![t("UpperIdent"), n("ParamBoundsOpt")]),
        p(
            "TypeParam",
            vec![t("LowerIdent"), t(":"), n("LowerTypeParamKind")],
        ),
        p(
            "TypeParam",
            vec![t("@"), t("LowerIdent"), t(":"), n("PrimType")],
        ),
        p("LowerTypeParamKind", vec![t("eff"), n("EffDefaultOpt")]),
        p("LowerTypeParamKind", vec![t("clock")]),
        p(
            "LowerTypeParamKind",
            vec![t("pred"), t("("), n("TypeList"), t(")")],
        ),
        p("EffDefaultOpt", vec![t("="), n("EffClause")]),
        p("EffDefaultOpt", vec![]),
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
        p("ParamBound", vec![n("Path")]),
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
        p("TraitItem", vec![n("EffectOp")]),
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
                t("for"),
                n("Type"),
                n("WhereClauseOpt"),
                t("{"),
                n("ModelFnList"),
                t("}"),
            ],
        ),
        p(
            "ModelFnList",
            vec![n("VisOpt"), t("fn"), n("FnTail"), n("ModelFnList")],
        ),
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
        p("DynType", vec![t("dyn"), n("Path")]),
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
        p("TypeArg", vec![n("Type")]),
        p("EffTypeArg", vec![t("LowerIdent")]),
        p("EffTypeArg", vec![t("["), n("EffRowOpt"), t("]")]),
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
        // LL(2): `LowerIdent ':'` -> labeled EffInst; `LowerIdent` alone -> row var
        p("EffRow", vec![n("EffInst"), n("EffRowTail")]),
        p("EffRow", vec![t("LowerIdent")]),
        p("EffRowTail", vec![t(","), n("EffInst"), n("EffRowTail")]),
        p("EffRowTail", vec![t("|"), t("LowerIdent")]),
        p("EffRowTail", vec![]),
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
        p("Expr", vec![n("HandleExpr")]),
        p("Expr", vec![n("ModelScopeExpr")]),
        p("Expr", vec![n("IfExpr")]),
        p("Expr", vec![n("LoopExpr")]),
        p("Expr", vec![n("WhileExpr")]),
        p("Expr", vec![n("ForExpr")]),
        p("Expr", vec![n("ClosureExpr")]),
        p("Expr", vec![n("ReturnExpr")]),
        p("Expr", vec![n("BreakExpr")]),
        p("Expr", vec![n("ContinueExpr")]),
        p("Expr", vec![n("GhostExpr")]),
        p("Expr", vec![n("GenExpr")]),
        p("Expr", vec![n("YieldExpr")]),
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
        p("UnaryExpr", vec![t("!"), n("PostfixExpr")]),
        p("UnaryExpr", vec![t("-"), n("PostfixExpr")]),
        p("UnaryExpr", vec![t("~"), n("PostfixExpr")]),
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
            vec![
                t("eff"),
                n("EffTypeArg"),
                n("TypeArgListTail"),
                t("]"),
                t("("),
                n("ArgListOpt"),
                t(")"),
            ],
        ),
        p(
            "BracketPostfixTail",
            vec![
                t("@"),
                n("IndexArg"),
                n("TypeArgListTail"),
                t("]"),
                t("("),
                n("ArgListOpt"),
                t(")"),
            ],
        ),
        p("BracketPostfixTail", vec![n("IndexSel"), t("]")]),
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
        p("PrimaryExpr", vec![n("Literal")]),
        p("PrimaryExpr", vec![n("TaggedDelimExpr")]),
        p("PrimaryExpr", vec![n("FloatBitPath")]),
        p("PrimaryExpr", vec![t("("), n("ParenExprTail")]),
        p("PrimaryExpr", vec![n("ArrayExpr")]),
        p("PrimaryExpr", vec![n("Block")]),
        p("PrimaryExpr", vec![n("MatchExpr")]),
        p("PrimaryExpr", vec![n("RegionExpr")]),
        p(
            "PrimaryExpr",
            vec![t("UpperIdent"), n("UpperPathTail"), n("StructInitOpt")],
        ),
        p("PrimaryExpr", vec![t("LowerIdent"), n("LowerPrimaryTail")]),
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
        assert_eq!(report.conflicts.len(), 1);
        assert_eq!(report.conflicts[0].nonterminal, "S");
    }
}
