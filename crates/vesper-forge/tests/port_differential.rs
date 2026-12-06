//! The Vesper build of the hygiene core against the frozen Rust seed copy
//! (self-hosting SH1 lane 14, #1157): random fragments, expansions with
//! splices and claims, and tight identity and nesting limits, resolved by
//! both builds. A case passes only when the results (fragment or error)
//! are equal, and so is the host state after them (the next scope and the
//! next symbol). Under the default (Rust) build both sides are Rust, so the
//! test checks the generator; under `vesper-port` it checks the port.

#[macro_use]
#[path = "corpus/mod.rs"]
mod corpus;

use corpus::gate::gate_spec;
use corpus::{Case, case};

world!(port, vesper_forge, crate::Case);
world!(seed, forge_seed, crate::Case);
gate_world!(port_gate, port, vesper_forge);
gate_world!(seed_gate, seed, forge_seed);

/// Random graphs and policies per resolved fragment in the gate
/// differential.
const SPECS_PER_FRAGMENT: u64 = 6;

#[test]
fn builds_are_the_expected_ones() {
    assert_eq!(seed::implementation(), "rust");
    let expected = if cfg!(feature = "vesper-port") {
        "vesper"
    } else {
        "rust"
    };
    assert_eq!(port::implementation(), expected);
}

#[test]
fn random_fragments_resolve_identically() {
    let n: u64 = std::env::var("VESPER_FORGE_CASES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(4000);
    let mut outcomes = std::collections::BTreeMap::<String, u32>::new();
    for s in 0..n {
        let c = case(s);
        let a = port::run(&c);
        let b = seed::run(&c);
        assert_eq!(a, b, "case {s} differs: {c:#?}");
        let kind = b.split(['(', ' ', '{']).next().unwrap_or("").to_owned();
        let variant = b
            .strip_prefix("Err(\n    ")
            .map(|e| e.split([' ', '(', '\n']).next().unwrap_or("").to_owned())
            .unwrap_or(kind);
        *outcomes.entry(variant).or_default() += 1;
    }
    // The corpus reaches success and the main error classes.
    eprintln!("outcomes: {outcomes:?}");
    for needed in [
        "Ok",
        "Parse",
        "Unbound",
        "UnbalancedDelimiters",
        "IdentityExhausted",
        "PrintedNameMismatch",
        "WrongDefinitionKind",
        "Ambiguous",
        "MixedPath",
        "PreResolvedBinder",
        "NotADependency",
        "QuoteLimit",
    ] {
        assert!(
            outcomes.contains_key(needed),
            "no case ended in {needed}: {outcomes:?}"
        );
    }
}

/// What the gate differential must reach: acceptance, both denials, both
/// missing policies and every graph fault (as `{:#?}` text).
const GATE_OUTCOMES: &[&str] = &[
    "Ok(",
    "Exceeds",
    "MacroEmits",
    "CallerCeiling",
    "MissingMacroPolicy",
    "MissingCeiling",
    "UnknownCallee",
    "MissingNode",
    "MissingHandlerRule",
    "Unresolved",
];

/// The authority gate (`check_authority`) on every corpus fragment that
/// resolves, under random graphs (missing nodes, cycles, handler edges
/// with and without rules, unresolved edges) and random policies (missing
/// or partial `emits` and ceilings): both builds must give the same
/// rejection or the same audit.
#[test]
fn random_gates_decide_identically() {
    let n: u64 = std::env::var("VESPER_FORGE_CASES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(4000);
    let mut outcomes = std::collections::BTreeMap::<&str, u32>::new();
    let mut gates = 0;
    for s in 0..n {
        let c = case(s);
        let specs: Vec<_> = (0..SPECS_PER_FRAGMENT)
            .map(|k| gate_spec(s * SPECS_PER_FRAGMENT + k))
            .collect();
        let a = port_gate::run(&c, &specs);
        let b = seed_gate::run(&c, &specs);
        assert_eq!(
            a.is_some(),
            b.is_some(),
            "case {s} resolves on one build only"
        );
        for (k, (a, b)) in a.iter().flatten().zip(b.iter().flatten()).enumerate() {
            assert_eq!(a, b, "case {s} spec {k} differs: {c:#?} {:#?}", specs[k]);
            gates += 1;
            for class in GATE_OUTCOMES {
                if b.contains(class) {
                    *outcomes.entry(class).or_default() += 1;
                }
            }
        }
    }
    eprintln!("{gates} gates, outcomes: {outcomes:?}");
    for needed in GATE_OUTCOMES {
        assert!(
            outcomes.contains_key(needed),
            "no gate reached {needed}: {outcomes:?}"
        );
    }
}
