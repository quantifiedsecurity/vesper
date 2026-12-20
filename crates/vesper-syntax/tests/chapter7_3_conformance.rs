//! Chapter 7.3 conformance tests for the normative LL(2) grammar and Rust parser:
//! Coherence, Scoped Named Models (`model` / `use model`), Type-Branded Collections
//! (`[T-ModelBrand]` defaulted generic type parameters `M = Canonical[Ord, K]`),
//! and Existential Polymorphism (`in`/`inout`/`sink dyn Trait`, `Box[dyn Trait]`,
//! and `dyn Fn`/`FnMut`/`FnOnce`).

use vesper_syntax::{
    ast::{CANONICAL_TYPE, ConformanceKind, Item, Pass, Type},
    ll2_grammar::{Grammar, Symbol, normative_ll2_grammar},
    parser,
};

const FIRST_INDEX: usize = 0;
const SECOND_INDEX: usize = 1;
const THIRD_INDEX: usize = 2;
const EXPECTED_TREE_GENERICS: usize = 3;
const EXPECTED_CANONICAL_ARITY: usize = 2;
const EXPECTED_MODULE_ITEMS: usize = 6;
const EXPECTED_MODEL_USES: usize = 1;

const MANUSCRIPT_CH7_3_SOURCE: &str = r#"pub struct CacheBTree[K, V, M = Canonical[Ord, K]] {
    len: u64,
}

pub model ReverseOrd: Ord for u64 {
    fn cmp(in self, in other: u64) -> Ordering {
        other.cmp(self)
    }
}

pub trait StreamWriter {
    fn write(inout self, buf: Slice[u8]) -> usize eff [IO];
    fn close(sink self) eff [IO];
}

pub fn flush_borrowed(inout w: dyn StreamWriter, data: Slice[u8]) -> usize eff [IO] {
    w.write(data)
}

pub fn store_owned(sink w: Box[dyn StreamWriter]) -> Box[dyn StreamWriter] {
    w
}

pub fn apply_callback(
    in f: dyn Fn(u64) -> u64,
    in tree: CacheBTree[u64, String],
    in rev_tree: CacheBTree[u64, String, ReverseOrd],
) -> u64 {
    use model ReverseOrd;
    let _ = tree;
    let _ = rev_tree;
    f(42)
}
"#;

fn has_production(grammar: &Grammar, lhs: &str, rhs: &[Symbol]) -> bool {
    grammar
        .productions
        .iter()
        .any(|prod| prod.lhs == lhs && prod.rhs.as_slice() == rhs)
}

fn parse_clean(source: &str) -> parser::Parse {
    let parsed = parser::parse(source);
    assert!(
        parsed.diagnostics.is_empty(),
        "unexpected diagnostics for:\n{source}\n-> {:?}",
        parsed.diagnostics
    );
    assert_eq!(
        parsed.syntax().text().to_string(),
        source,
        "lossless CST round-trip mismatch"
    );
    parsed
}

#[test]
fn normative_ll2_grammar_chapter7_3_productions_are_conflict_free() {
    let grammar = normative_ll2_grammar();
    let report = grammar.verify_ll2();
    assert!(
        report.is_valid_ll2(),
        "normative LL(2) grammar check failed: {report:?}"
    );
    assert!(report.conflicts.is_empty());
    assert!(report.undefined_nonterminals.is_empty());
    assert!(report.unreachable_nonterminals.is_empty());
    assert!(report.unproductive_nonterminals.is_empty());

    assert!(has_production(
        &grammar,
        "TypeParam",
        &[
            Symbol::Terminal("UpperIdent"),
            Symbol::NonTerminal("ParamBoundsOpt"),
            Symbol::NonTerminal("TypeDefaultOpt"),
        ]
    ));
    assert!(has_production(
        &grammar,
        "TypeDefaultOpt",
        &[Symbol::Terminal("="), Symbol::NonTerminal("Type")]
    ));
    assert!(has_production(&grammar, "TypeDefaultOpt", &[]));
}

#[test]
fn manuscript_chapter7_3_model_brands_and_existentials_parse_and_lower_losslessly() {
    let parsed = parse_clean(MANUSCRIPT_CH7_3_SOURCE);
    assert_eq!(parsed.module.items.len(), EXPECTED_MODULE_ITEMS);
    assert_eq!(parsed.module.model_uses.len(), EXPECTED_MODEL_USES);
    assert_eq!(parsed.module.model_uses[FIRST_INDEX].model, "ReverseOrd");

    let Item::Adt(btree_adt) = &parsed.module.items[FIRST_INDEX] else {
        panic!("expected CacheBTree Adt");
    };
    assert_eq!(btree_adt.name, "CacheBTree");
    assert_eq!(btree_adt.generics.len(), EXPECTED_TREE_GENERICS);
    assert!(btree_adt.generics[FIRST_INDEX].default_type.is_none());
    assert!(btree_adt.generics[SECOND_INDEX].default_type.is_none());
    assert_eq!(btree_adt.generics[THIRD_INDEX].name, "M");
    let Some(Type::Named(brand_name, brand_args)) = &btree_adt.generics[THIRD_INDEX].default_type
    else {
        panic!("expected Canonical[Ord, K] default_type on M");
    };
    assert_eq!(brand_name, CANONICAL_TYPE);
    assert_eq!(brand_args.len(), EXPECTED_CANONICAL_ARITY);
    assert_eq!(brand_args[FIRST_INDEX], Type::Named("Ord".into(), vec![]));
    assert_eq!(brand_args[SECOND_INDEX], Type::Named("K".into(), vec![]));

    let Item::Conformance(rev_model) = &parsed.module.items[SECOND_INDEX] else {
        panic!("expected ReverseOrd Conformance");
    };
    assert_eq!(
        rev_model.kind,
        ConformanceKind::Model {
            name: "ReverseOrd".into(),
            public: true,
        }
    );
    assert_eq!(rev_model.trait_ref.name, "Ord");

    let Item::Function(flush_fn) = &parsed.module.items[3] else {
        panic!("expected flush_borrowed Function");
    };
    assert_eq!(flush_fn.params[FIRST_INDEX].pass, Pass::Inout);
    assert_eq!(
        flush_fn.params[FIRST_INDEX].ty,
        Type::Named(
            "dyn".into(),
            vec![Type::Named("StreamWriter".into(), vec![])],
        )
    );
}

#[test]
fn receiverless_static_trait_functions_and_call_forms_parse_losslessly() {
    let source = r#"pub trait WireCodec {
    type Wire: mod copy;
    fn encode(in self) -> Self::Wire;
    fn decode(w: Self::Wire) -> Self;
    fn magic() -> u64;
}

pub copy struct Uuid {
    bits: u64,
}

impl WireCodec for Uuid {
    type Wire = u64;
    fn encode(in self) -> u64 { self.bits }
    fn decode(w: u64) -> Self { Uuid { bits: w +% Self::magic() } }
    fn magic() -> u64 { 10 }
}

pub model BigEndianUuidCodec: WireCodec for Uuid {
    type Wire = u64;
    fn encode(in self) -> u64 { self.bits }
    fn decode(w: u64) -> Self { Uuid { bits: w +% Self::magic() } }
    fn magic() -> u64 { 20 }
}

pub fn round_trip[T: WireCodec](in x: T) -> T {
    let w = x.encode();
    let _ = T::magic();
    let _ = WireCodec::decode[T](w);
    T::decode(w)
}

pub fn run_all() -> Uuid {
    let a = Uuid::decode(1);
    let b = BigEndianUuidCodec::decode(a.bits);
    let c = WireCodec::decode[Uuid](b.bits);
    let d: Uuid = WireCodec::decode(c.bits);
    d
}
"#;
    let parsed = parse_clean(source);
    let Item::Trait(wire_trait) = &parsed.module.items[FIRST_INDEX] else {
        panic!("expected WireCodec Trait");
    };
    assert_eq!(wire_trait.name, "WireCodec");
    assert_eq!(wire_trait.methods.len(), 3);
    assert_eq!(wire_trait.methods[FIRST_INDEX].name, "encode");
    assert_eq!(
        wire_trait.methods[FIRST_INDEX].params[FIRST_INDEX].name,
        "self"
    );
    assert_eq!(wire_trait.methods[SECOND_INDEX].name, "decode");
    assert_eq!(wire_trait.methods[SECOND_INDEX].params.len(), 1);
    assert_eq!(
        wire_trait.methods[SECOND_INDEX].params[FIRST_INDEX].name,
        "w"
    );
    assert_eq!(wire_trait.methods[THIRD_INDEX].name, "magic");
    assert!(wire_trait.methods[THIRD_INDEX].params.is_empty());
}
