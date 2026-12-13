//! §11 extraction breadth: structs, enums and `match`, recursion and bounded
//! loops (total fuel companions), `Fail` and state effects, and user contracts.
//! Each fixture is extracted, then compiled together with its proof script by
//! Lean 4.35.0 when `VESPER_LEAN` (or `lean` on PATH) is available. Every
//! theorem's axiom closure is printed and must not contain `sorryAx` or
//! `Lean.ofReduceBool`.
#[path = "common/lean_advance.rs"]
mod lean_advance;
#[path = "common/lean_refinement.rs"]
mod lean_refinement;

use object::{Object, ObjectSection, ObjectSymbol};
use std::{
    collections::BTreeMap,
    fs,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};
use vesper::{
    check, lean,
    lean::{ContractError, ExtractError, Totality},
    parser,
};
static NEXT: AtomicUsize = AtomicUsize::new(0);

fn world(source: &str) -> check::World {
    let p = parser::parse(source);
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    let c = check::check(&p.module);
    assert!(c.diagnostics.is_empty(), "{:?}", c.diagnostics);
    c.world
}

fn lean() -> Option<String> {
    let compiler = std::env::var("VESPER_LEAN").unwrap_or_else(|_| "lean".into());
    let available = Command::new(&compiler)
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success());
    assert!(
        available || std::env::var_os("VESPER_LEAN").is_none(),
        "configured Lean compiler failed to start"
    );
    available.then_some(compiler)
}

#[test]
fn byte_strings_are_never_extracted_as_lean_text() {
    let source =
        r#"fn main() -> u64 { let bytes = b"A\xFF\0"; if bytes.len() == 3 { 42 } else { 0 } }"#;
    assert_eq!(
        lean::extract(&world(source)).unwrap_err(),
        "byte strings are unsupported in Lean extraction"
    );
}

#[test]
fn indexed_assignment_refusal_names_the_whole_operator() {
    let source = "struct Words { cells: [u64; 2] } fn update(inout w: Words) { w.cells[0] = 4; } fn main() -> u64 {0}";
    assert_eq!(
        lean::extract(&world(source)).unwrap_err(),
        r#"unsupported Lean binary operator "[]""#
    );
}

#[test]
fn folded_scalar_constants_extract_without_getters() {
    let source =
        "const LIMIT: u64 = 40; const UNUSED: bool = true; fn main() -> u64 { LIMIT +% 2 }";
    let report = lean::extract_report(&world(source)).unwrap();
    assert_eq!(report.totality.get("main"), Some(&Totality::Total));
    for module in [&report.module, &report.proof_module] {
        let text = module.render().unwrap();
        assert!(text.contains("40"), "{text}");
        assert!(!text.contains("const$"), "{text}");
    }
}

/// Extract `source`, check the reported totality and the evaluator's `main`,
/// then compile the extraction with `proofs` and audit every theorem.
fn proves(source: &str, proofs: &str, totality: &[(&str, Totality)], main: &str) {
    let world = world(source);
    let report = lean::extract_report(&world).unwrap();
    for (function, expected) in totality {
        assert_eq!(report.totality.get(*function), Some(expected), "{function}");
    }
    let value = vesper::runtime::Runtime::new(&world)
        .run("main", vec![])
        .unwrap()
        .to_string();
    assert_eq!(value, main, "reference evaluator");
    let text = report.module.render().unwrap();
    for (function, expected) in totality {
        // Only members of recursive groups stay `partial`; their callers are
        // ordinary definitions that the kernel reasons about via `f$fuel`.
        if *expected == Totality::Total {
            assert!(
                !text.contains(&format!("partial def «{function}» ")),
                "{text}"
            );
        }
        let companion = text.contains(&format!("def «{function}$fuel» "));
        assert_eq!(
            companion,
            *expected == Totality::Fuel,
            "{function} in\n{text}"
        );
    }
    for forbidden in ["sorry", "admit", "native_decide", "bv_decide", "axiom "] {
        assert!(!proofs.contains(forbidden), "proof script uses {forbidden}");
    }
    let Some(compiler) = lean() else {
        eprintln!("Lean validation skipped: set VESPER_LEAN or install the pinned toolchain");
        return;
    };
    let mut namespace = String::new();
    let mut theorems = vec![];
    for line in proofs.lines() {
        if let Some(n) = line.strip_prefix("namespace ") {
            namespace = n.trim().to_owned();
        }
        if let Some(rest) = line.strip_prefix("theorem ") {
            let name = rest.split_whitespace().next().unwrap();
            theorems.push(format!("{namespace}.{name}"));
        }
    }
    assert!(!theorems.is_empty(), "fixture proves nothing");
    // Check every fixture's proofs against both the complete extraction and
    // the total projection used for strict artifact replay.
    for text in [text, report.proof_module.render().unwrap()] {
        let mut file = text;
        file.push('\n');
        file.push_str(proofs);
        for theorem in &theorems {
            file.push_str(&format!("\n#print axioms {theorem}"));
        }
        file.push('\n');
        let path = std::env::temp_dir().join(format!(
            "vesper-lean-extract-{}-{}.lean",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::write(&path, &file).unwrap();
        let result = Command::new(&compiler).arg(&path).output().unwrap();
        let _ = fs::remove_file(&path);
        let stdout = String::from_utf8_lossy(&result.stdout);
        assert!(
            result.status.success(),
            "{stdout}\n{}\n{file}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(!stdout.contains("sorry"), "{stdout}");
        assert!(!stdout.contains("ofReduceBool"), "{stdout}");
        for theorem in &theorems {
            assert!(
                stdout.contains(&format!("'{theorem}' depends on axioms"))
                    || stdout.contains(&format!("'{theorem}' does not depend on any axioms")),
                "missing axiom report for {theorem}:\n{stdout}"
            );
        }
    }
}

macro_rules! fixture {
    ($name:literal) => {
        (
            include_str!(concat!("fixtures/lean_extract/", $name, ".ves")),
            include_str!(concat!("fixtures/lean_extract/", $name, ".proofs.lean")),
        )
    };
}

#[test]
fn structs_are_structures_with_lawful_frames() {
    let (source, proofs) = fixture!("structs");
    proves(
        source,
        proofs,
        &[
            ("swap", Totality::Total),
            ("move_start", Totality::Total),
            ("main", Totality::Total),
        ],
        "2",
    );
}

#[test]
fn enums_and_match_with_checked_arithmetic() {
    let (source, proofs) = fixture!("enums");
    proves(
        source,
        proofs,
        &[
            ("area", Totality::Total),
            ("is_round", Totality::Total),
            ("main", Totality::Total),
        ],
        "42",
    );
}

#[test]
fn structural_and_mutual_recursion_use_checked_total_definitions() {
    let (source, proofs) = fixture!("recursion");
    let report = lean::extract_report(&world(source)).unwrap();
    // Only the `inout` countdown keeps a fuel companion: its state is not
    // an `in` measure, so the proof projection omits its CFG executable.
    assert_eq!(
        report.omitted_executable_definitions,
        [
            "Vesper.$block_drain_state_0",
            "Vesper.$block_drain_state_1",
            "Vesper.$block_drain_state_2",
            "Vesper.$block_drain_state_3",
            "Vesper.drain_state",
        ]
    );
    let text = report.module.render().unwrap();
    assert_eq!(text.matches("termination_by").count(), 3);
    let companions: Vec<_> = text
        .match_indices("def «")
        .filter_map(|(at, head)| text[at + head.len()..].split('»').next())
        .filter(|name| name.ends_with("$fuel"))
        .collect();
    assert_eq!(companions, ["drain_state$fuel"], "{text}");
    proves(
        source,
        proofs,
        &[
            ("length", Totality::Total),
            ("drain", Totality::Total),
            ("drain_state", Totality::Fuel),
            ("is_even", Totality::Total),
            ("is_odd", Totality::Total),
            ("main", Totality::Total),
        ],
        "2",
    );
    // A single unchecked back edge invalidates the entire mutual group.
    let changed = source.replace("is_even(wrapping_sub(n, 1))", "is_even(n)");
    let report = lean::extract_report(&world(&changed)).unwrap();
    assert_eq!(report.totality["is_even"], Totality::Fuel);
    assert_eq!(report.totality["is_odd"], Totality::Fuel);
    let changed = source.replace(
        "length(sink tail)",
        "length(List::Cons { head: head, tail: tail })",
    );
    let report = lean::extract_report(&world(&changed)).unwrap();
    assert_eq!(report.totality["length"], Totality::Fuel);
    assert_eq!(report.totality["main"], Totality::Fuel);
}

#[test]
fn bitwise_and_wrapping_shifts_preserve_word_semantics() {
    let (source, proofs) = fixture!("bitwise");
    proves(
        source,
        proofs,
        &[
            ("mask_u64", Totality::Total),
            ("xor_i64", Totality::Total),
            ("shift_signed", Totality::Total),
            ("shift_unsigned", Totality::Total),
            ("shift_down", Totality::Fuel),
            ("xor_down", Totality::Fuel),
            ("main", Totality::Total),
        ],
        "42",
    );
}

#[test]
fn checked_shifts_guard_the_original_integer_count() {
    let (source, proofs) = fixture!("checked_shift");
    proves(
        source,
        proofs,
        &[
            ("checked_left", Totality::Total),
            ("checked_right", Totality::Total),
            ("fixed_high_word", Totality::Total),
            ("handle_left", Totality::Total),
            ("handle_right", Totality::Total),
            ("shift_after_write", Totality::Total),
            ("state_after_shift_failure", Totality::Total),
            ("main", Totality::Total),
        ],
        "42",
    );
}

#[test]
fn bounded_loops_as_tail_recursion() {
    let (source, proofs) = fixture!("loops");
    proves(
        source,
        proofs,
        &[
            ("sum_to", Totality::Fuel),
            ("triangle", Totality::Fuel),
            ("main", Totality::Fuel),
        ],
        "55",
    );
}

#[test]
fn fail_and_state_effects() {
    let (source, proofs) = fixture!("effects");
    proves(
        source,
        proofs,
        &[
            ("twice", Totality::Total),
            ("checked_halve", Totality::Total),
            ("halve_or_zero", Totality::Total),
        ],
        "11",
    );
}

#[test]
fn contracts_are_lean_propositions() {
    let (source, proofs) = fixture!("contracts");
    let report = lean::extract_report(&world(source)).unwrap();
    assert_eq!(report.contracts, ["add_small", "clamp", "countdown"]);
    proves(
        source,
        proofs,
        &[
            ("clamp", Totality::Total),
            ("add_small", Totality::Total),
            ("countdown", Totality::Total),
        ],
        "4",
    );
}

#[test]
fn generic_inout_contracts_with_two_labeled_failure_channels() {
    let (source, proofs) = fixture!("combined_contracts");
    let report = lean::extract_report(&world(source)).unwrap();
    assert_eq!(report.contracts, ["bump", "settle"]);
    // Updating the tag does not duplicate the generic payload. Adding
    // Copy bounds should leave both extracted projections unchanged.
    let bounded = source
        .replace("[T](", "[T: mod copy](")
        .replace("[U](", "[U: mod copy](")
        .replace("[A](", "[A: mod copy](")
        .replace("struct Tagged[T]", "struct Tagged[T: mod copy]");
    assert_ne!(bounded, source);
    let other = lean::extract_report(&world(&bounded)).unwrap();
    assert_eq!(report.module, other.module);
    assert_eq!(report.proof_module, other.proof_module);
    proves(
        source,
        proofs,
        &[("bump", Totality::Total), ("settle", Totality::Fuel)],
        "42",
    );
}

// Read the actual exported instructions. Reject code needing a linker
// fixup, and let the Lean decoder reject unknown words.
fn aarch64_code(file: &object::File<'_>, name: &str) -> Vec<u32> {
    let symbol = file.symbol_by_name(name).unwrap();
    assert_eq!(symbol.kind(), object::SymbolKind::Text);
    let section = file
        .section_by_index(symbol.section_index().unwrap())
        .unwrap();
    let end = symbol.address().checked_add(symbol.size()).unwrap();
    for (offset, _) in section.relocations() {
        assert!(!(symbol.address()..end).contains(&(section.address() + offset)));
    }
    let bytes = section
        .data_range(symbol.address(), symbol.size())
        .unwrap()
        .unwrap();
    assert!(!bytes.is_empty());
    let (words, tail) = bytes.as_chunks::<{ size_of::<u32>() }>();
    assert!(tail.is_empty());
    words.iter().copied().map(u32::from_le_bytes).collect()
}

// Cross-link when LLD is available (including the pinned Lean toolchain).
// Only a missing tool can skip this check. A failed link must fail the test.
fn link_aarch64_exports(object: &[u8], symbols: &[&str]) -> Option<Vec<u8>> {
    const INPUT: &str = "refinement.o";
    const OUTPUT: &str = "refinement.elf";
    let stage = vesper::proof_commands::Stage::new().unwrap();
    fs::write(stage.0.join(INPUT), object).unwrap();
    // Scalar inout exports bring unused sequence runtime sections into the
    // object. Keep all tested roots, discard unreachable runtime stubs, and
    // reject any remaining imports. No host startup code is involved.
    let (entry, others) = symbols.split_first().unwrap();
    let result = Command::new("ld.lld")
        .current_dir(&stage.0)
        .args(["--gc-sections", "--no-undefined", "--entry", entry])
        .args(others.iter().map(|name| format!("--undefined={name}")))
        .args([INPUT, "-o", OUTPUT])
        .output();
    if let Err(e) = &result
        && e.kind() == std::io::ErrorKind::NotFound
    {
        eprintln!("ld.lld unavailable, checking the relocatable object only");
        return None;
    }
    let result = result.unwrap();
    assert!(result.status.success(), "{result:?}");
    Some(fs::read(stage.0.join(OUTPUT)).unwrap())
}

#[test]
fn extracted_word_operations_refine_aarch64_exports() {
    use vesper::native::export::{LibraryOptions, compile_source};

    // Take these production declarations verbatim. A changed body must be
    // recompiled on both sides before the universal proofs can pass.
    let mut source = lean_refinement::declarations();
    let options = LibraryOptions {
        library: "refinement",
        target: Some("aarch64-unknown-linux-gnu"),
        optimize: true,
    };
    let library = compile_source("refinement.ves", &source, &options).unwrap();
    let file = object::File::parse(library.object.as_slice()).unwrap();
    assert!(file.is_little_endian());
    assert_eq!(file.architecture(), object::Architecture::Aarch64);
    let symbols = lean_refinement::EXPORTS
        .iter()
        .map(|&(_, name)| {
            library
                .interface
                .functions
                .iter()
                .find(|f| f.name == name)
                .unwrap()
                .symbol
                .as_str()
        })
        .collect::<Vec<_>>();
    let image = link_aarch64_exports(&library.object, &symbols);
    let linked = image.as_deref().map(|bytes| {
        let elf = object::File::parse(bytes).unwrap();
        assert_eq!(elf.kind(), object::ObjectKind::Executable);
        assert_eq!(elf.architecture(), file.architecture());
        assert!(elf.is_little_endian());
        assert!(
            elf.dynamic_relocations()
                .into_iter()
                .flatten()
                .next()
                .is_none()
        );
        elf
    });
    let mut proofs = String::new();
    for (&(_, name), symbol) in lean_refinement::EXPORTS.iter().zip(symbols) {
        let words = aarch64_code(&file, symbol);
        if let Some(elf) = &linked {
            assert_eq!(aarch64_code(elf, symbol), words, "{name}");
        }
        proofs.push_str(&format!("def {name}_code : List UInt32 := {words:?}\n"));
    }
    proofs.push_str(include_str!("fixtures/lean_extract/aarch64.proofs.lean"));
    proofs.push_str(include_str!(
        "fixtures/lean_extract/state_exports.proofs.lean"
    ));
    source.push_str(lean_refinement::MAIN);
    proves(
        &source,
        &proofs,
        &[
            ("inc", Totality::Total),
            ("saturating_add_u64", Totality::Total),
            ("add_if", Totality::Total),
            ("replace", Totality::Total),
            ("guarded", Totality::Total),
        ],
        "42",
    );

    // Printing axioms alone does not inspect the auxiliary implementations
    // generated for recursive decoders. Replay the exact compiled artifact.
    audit_refinement(
        &source,
        &proofs,
        &[
            "VesperProofs.AArch64.increment_refines",
            "VesperProofs.AArch64.saturating_add_refines",
            "VesperProofs.AArch64.changed_instruction_refuted",
            "VesperProofs.Memory.add_if_refines",
            "VesperProofs.Memory.replace_refines",
            "VesperProofs.Memory.guarded_refines",
            "VesperProofs.Memory.lost_store_refuted",
            "VesperProofs.Memory.wrong_guard_refuted",
        ],
    );
}

fn audit_refinement(source: &str, proofs: &str, theorems: &[&str]) {
    if let Some(compiler) = lean() {
        const MODULE: &str = "WordRefinement";
        let stage = vesper::proof_commands::Stage::new().unwrap();
        let model = lean::extract_report(&world(source))
            .unwrap()
            .proof_module
            .render()
            .unwrap();
        let input = format!("{MODULE}.lean");
        fs::write(stage.0.join(&input), format!("{model}\n{proofs}")).unwrap();
        let result = Command::new(&compiler)
            .current_dir(&stage.0)
            .arg("-o")
            .arg(format!("{MODULE}.olean"))
            .arg(input)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stdout)
        );
        vesper::proof_commands::audit_generated_with_policy(
            &stage.0,
            MODULE,
            theorems,
            &["propext", "Classical.choice", "Quot.sound"],
            &compiler,
            vesper::proof_commands::MAX_TIMEOUT_SECONDS,
        )
        .unwrap();
    }
}

#[test]
fn linked_recursive_call_restores_the_stack_and_refines_advance() {
    use vesper::native::export::{LibraryOptions, compile_source};

    let source = include_str!("fixtures/lean_extract/decreases.ves");
    let (entry, _) = source.split_once("fn advance_last(").unwrap();
    let library = compile_source(
        "advance.ves",
        entry,
        &LibraryOptions {
            library: "refinement",
            target: Some("aarch64-unknown-linux-gnu"),
            optimize: true,
        },
    )
    .unwrap();
    let symbol = library
        .interface
        .functions
        .iter()
        .find(|f| f.name == "advance")
        .unwrap()
        .symbol
        .as_str();
    // The relocatable object's BL immediate is a placeholder. Only the linked
    // image supplies a concrete target that can participate in the theorem.
    let Some(image) = link_aarch64_exports(&library.object, &[symbol]) else {
        return;
    };
    let elf = object::File::parse(image.as_slice()).unwrap();
    assert_eq!(elf.kind(), object::ObjectKind::Executable);
    assert_eq!(elf.architecture(), object::Architecture::Aarch64);
    assert!(elf.is_little_endian());
    assert!(
        elf.dynamic_relocations()
            .into_iter()
            .flatten()
            .next()
            .is_none()
    );
    let words = aarch64_code(&elf, symbol);
    let mut program = vesper::ir::lower_world(&world(entry));
    let function = program.functions.get_mut("advance").unwrap();
    let ir = lean_advance::blocks(function);
    lean_advance::wrong_increment(function);
    let mutant = lean_advance::blocks(function);
    let proofs = format!(
        "def advance_code : List UInt32 := {words:?}\n{}\n{}\n{}\n\
         def lowered : List Block := {ir}\ndef faulty : List Block := {mutant}\n{}",
        include_str!("fixtures/lean_extract/decreases.proofs.lean"),
        include_str!("fixtures/lean_extract/advance_native.proofs.lean"),
        include_str!("fixtures/lean_extract/advance_ir.lean"),
        include_str!("fixtures/lean_extract/advance_ir.proofs.lean"),
    );
    audit_refinement(
        source,
        &proofs,
        &[
            "VesperProofs.Decreases.advance_spec",
            "VesperProofs.Calls.advance_refines",
            "VesperProofs.Calls.skipped_call_refuted",
            "VesperProofs.Lowering.lowering_correct",
            "VesperProofs.Lowering.wrong_lowering_refuted",
            "VesperProofs.Lowering.source_to_linked",
        ],
    );
}

#[test]
fn decreases_requires_a_guard_and_a_strict_step_on_every_recursive_edge() {
    let source = include_str!("fixtures/lean_extract/decreases.ves");
    let report = lean::extract_report(&world(source)).unwrap();
    for module in [&report.module, &report.proof_module] {
        let text = module.render().unwrap();
        assert!(text.contains("termination_by «remaining».toNat"), "{text}");
        assert!(text.contains("decreasing_by"), "{text}");
    }
    proves(
        source,
        include_str!("fixtures/lean_extract/decreases.proofs.lean"),
        &[("advance", Totality::Total), ("main", Totality::Total)],
        "42",
    );
    for changed in [
        source.replace("remaining == 0", "remaining == 1"),
        source.replace("wrapping_sub(remaining, 1)", "remaining"),
        source.replace("wrapping_sub(remaining, 1)", "wrapping_sub(remaining, 2)"),
        source.replace("wrapping_add(acc, 1)", "advance(remaining, acc)"),
    ] {
        let report = lean::extract_report(&world(&changed)).unwrap();
        assert_eq!(report.totality["advance"], Totality::Fuel, "{changed}");
        assert_eq!(report.totality["main"], Totality::Fuel);
        assert!(!report.module.render().unwrap().contains("termination_by"));
    }
}

#[test]
fn generic_contracts_quantify_types_and_instantiate_renamed_predicates() {
    let (source, proofs) = fixture!("generic_contracts");
    let report = lean::extract_report(&world(source)).unwrap();
    assert_eq!(
        report.contracts,
        [
            "checked_tag",
            "copy_flag",
            "countdown",
            "package",
            "phantom",
            "second",
            "tag"
        ]
    );
    proves(
        source,
        proofs,
        &[
            ("tag", Totality::Total),
            ("package", Totality::Total),
            ("copy_flag", Totality::Total),
            ("second", Totality::Total),
            ("phantom", Totality::Total),
            ("checked_tag", Totality::Total),
            ("countdown", Totality::Fuel),
        ],
        "42",
    );
}

#[test]
fn generic_contracts_reject_incompatible_predicate_parameters() {
    for post in [
        "fn ensures_f(x: u64, result: bool) -> bool { true }",
        "fn ensures_f[A, B](x: A, result: bool) -> bool { true }",
        "fn ensures_f[A: mod copy](x: A, result: bool) -> bool { true }",
        "fn ensures_f[A](x: u64, result: bool) -> bool { true }",
    ] {
        assert!(matches!(
            contract_error(&format!("fn f[T](x: T) -> bool {{ true }} {post} fn main() -> u64 {{ 0 }}")),
            ContractError::Signature { function, .. } if function == "f"
        ));
    }
    assert!(matches!(
        contract_error("fn f[T](x: T) -> bool { true } fn requires_f(x: u64) -> bool { true } fn ensures_f[U](x: U, result: bool) -> bool { true } fn main() -> u64 { 0 }"),
        ContractError::Signature { function, .. } if function == "f"
    ));
    assert!(matches!(
        contract_error("fn f[T, U](x: T, y: U) -> bool { true } fn ensures_f[A, B](x: B, y: A, result: bool) -> bool { true } fn main() -> u64 { 0 }"),
        ContractError::Signature { function, .. } if function == "f"
    ));
    assert!(matches!(
        contract_error("fn f[e: eff](x: u64) -> bool eff [e] { true } fn ensures_f(x: u64, result: bool) -> bool { true } fn main() -> u64 { 0 }"),
        ContractError::Unsupported { function, .. } if function == "f"
    ));
}

#[test]
fn labeled_fail_contracts_cover_success_and_preserve_raised_payloads() {
    let (source, proofs) = fixture!("labeled_fail_contracts");
    let report = lean::extract_report(&world(source)).unwrap();
    assert_eq!(report.contracts, ["choose", "descend", "forward"]);
    proves(
        source,
        proofs,
        &[
            ("choose", Totality::Total),
            ("forward", Totality::Total),
            ("descend", Totality::Fuel),
        ],
        "42",
    );
}

#[test]
fn mixed_effect_contracts_still_require_a_distinct_model() {
    assert!(
        matches!(contract_error("linear effect Ask { fn ask() -> bool; } fn f(n: u64) -> u64 eff [left: Fail[u64], right: Ask] { n } fn ensures_f(n: u64, result: u64) -> bool { result == n } fn main() -> u64 { 0 }"), ContractError::Unsupported { function, .. } if function == "f")
    );
}

#[test]
fn multiple_fail_contracts_tag_each_effect_instance_in_row_order() {
    let (source, proofs) = fixture!("multi_fail_contracts");
    let report = lean::extract_report(&world(source)).unwrap();
    assert_eq!(report.contracts, ["descend", "distinct", "forward", "pick"]);
    proves(
        source,
        proofs,
        &[
            ("pick", Totality::Total),
            ("forward", Totality::Total),
            ("distinct", Totality::Total),
            ("descend", Totality::Fuel),
        ],
        "42",
    );
}

fn contract_error(source: &str) -> ContractError {
    match lean::extract_report(&world(source)) {
        Err(ExtractError::Contract(e)) => e,
        Err(other) => panic!("expected a contract error, got {other}"),
        Ok(_) => panic!("expected a contract error"),
    }
}

#[test]
fn malformed_contracts_are_typed_errors() {
    assert!(matches!(
        contract_error(
            "fn f(x: u64) -> u64 { x } fn ensures_f(x: u64) -> bool { true } fn main() -> u64 { 0 }"
        ),
        ContractError::Signature { function, .. } if function == "f"
    ));
    assert!(matches!(
        contract_error(
            "fn f(x: u64) -> u64 { x } fn ensures_f(x: u64, r: u64) -> u64 { r } fn main() -> u64 { 0 }"
        ),
        ContractError::Predicate { function, .. } if function == "ensures_f"
    ));
    assert!(matches!(
        contract_error(
            "fn f(x: u64) -> u64 { x } fn ensures_f(x: u64, r: u64) -> bool eff [Fail[ArithOverflow]] { r + 1 > x } fn main() -> u64 { 0 }"
        ),
        ContractError::Predicate { .. }
    ));
    assert!(matches!(
        contract_error(
            "fn f(inout x: u64) -> u64 { x = 1; x } fn ensures_f(x: u64, r: u64) -> bool { true } fn main() -> u64 { 0 }"
        ),
        ContractError::Signature { function, .. } if function == "f"
    ));
    assert!(matches!(
        contract_error(
            "linear effect Ask { fn ask() -> u64; } fn f(x: u64) -> u64 eff [Ask] { Ask::ask() } fn ensures_f(x: u64, r: u64) -> bool { true } fn main() -> u64 { 0 }"
        ),
        ContractError::Unsupported { .. }
    ));
}

#[test]
fn recursive_callbacks_keep_generic_types_labels_and_fuel() {
    let (source, proofs) = fixture!("recursive_callbacks");
    proves(
        source,
        proofs,
        &[
            ("apply", Totality::Total),
            ("bounce", Totality::Fuel),
            ("tagged", Totality::Fuel),
            ("down", Totality::Fuel),
            ("main", Totality::Fuel),
        ],
        "42",
    );
}

#[test]
fn pure_callback_that_is_not_a_forwarder_stays_partial() {
    let source = "fn apply(sink f: fn(u64) -> u64, x: u64) -> u64 { wrapping_add(f(x), 1) } fn spin(n: u64) -> u64 { if n == 0 { 0 } else { apply(spin, wrapping_sub(n, 1)) } } fn ensures_spin(n: u64, r: u64) -> bool { true } fn main() -> u64 { 0 }";
    let world = world(source);
    let without_contract = {
        let source = source.replace("fn ensures_spin(n: u64, r: u64) -> bool { true } ", "");
        lean::extract_report(&self::world(&source)).unwrap()
    };
    let totality: BTreeMap<_, _> = without_contract.totality;
    assert!(
        matches!(&totality["spin"], Totality::Partial(reason) if reason.contains("as a value")),
        "{:?}",
        totality["spin"]
    );
    assert_eq!(totality["apply"], Totality::Total);
    assert!(matches!(
        lean::extract_report(&world),
        Err(ExtractError::Contract(ContractError::Unsupported { function, .. })) if function == "spin"
    ));
}

#[test]
fn effectful_recursive_values_capture_predecessor_fuel() {
    let (source, proofs) = fixture!("recursive_values");
    let report = lean::extract_report(&world(source)).unwrap();
    let full = report.module.render().unwrap();
    let proof = report.proof_module.render().unwrap();
    assert!(full.contains("partial def «down»"));
    assert!(!proof.contains("partial def"));
    assert!(!proof.contains("def «down» "));
    assert!(proof.contains("noncomputable def «down$fuel»"));
    proves(
        source,
        proofs,
        &[
            ("apply", Totality::Total),
            ("run", Totality::Total),
            ("down", Totality::Fuel),
            ("spin", Totality::Fuel),
            ("stored", Totality::Fuel),
        ],
        "42",
    );
}

#[test]
fn non_recursive_functions_are_ordinary_definitions_in_dependency_order() {
    let text = lean::extract(&world(
        "fn b(x: u64) -> u64 { wrapping_add(x, 1) } fn a(x: u64) -> u64 { b(b(x)) } fn main() -> u64 { a(1) }",
    ))
    .unwrap();
    assert!(!text.contains("partial def"), "{text}");
    let position = |n: &str| text.find(&format!("def «{n}» ")).unwrap();
    assert!(position("b") < position("a") && position("a") < position("main"));
}

#[test]
fn a_parameter_shadowing_a_function_is_not_recursion() {
    let source = "fn f(f: u64) -> u64 eff [Fail[ArithOverflow]] { f + 1 } fn main() -> u64 { 0 }";
    let report = lean::extract_report(&world(source)).unwrap();
    assert_eq!(report.totality["f"], Totality::Total);
    let text = report.module.render().unwrap();
    assert!(!text.contains("partial def"), "{text}");
    compiles(&text);
}

#[test]
fn block_inputs_preserve_values_shadowing_global_functions() {
    let (source, proofs) = fixture!("shadowed_values");
    proves(
        source,
        proofs,
        &[("pack", Totality::Total), ("local", Totality::Total)],
        "42",
    );
}

#[test]
fn recursion_through_a_pure_closure_stays_partial_and_compiles() {
    let source = "fn down(n: u64) -> u64 { if n == 0 { 0 } else { let step = |x: u64| down(x); step(wrapping_sub(n, 1)) } } fn main() -> u64 { down(3) }";
    let report = lean::extract_report(&world(source)).unwrap();
    assert!(
        matches!(&report.totality["down"], Totality::Partial(reason) if reason.contains("pure closure")),
        "{:?}",
        report.totality["down"]
    );
    assert!(matches!(&report.totality["main"], Totality::Partial(_)));
    compiles(&report.module.render().unwrap());
}

fn compiles(text: &str) {
    let Some(compiler) = lean() else {
        return;
    };
    let path = std::env::temp_dir().join(format!(
        "vesper-lean-extract-{}-{}.lean",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::write(&path, text).unwrap();
    let result = Command::new(compiler).arg(&path).output().unwrap();
    let _ = fs::remove_file(&path);
    assert!(
        result.status.success(),
        "{}\n{text}",
        String::from_utf8_lossy(&result.stdout)
    );
}

#[test]
fn generated_unsigned_simp_bundle_preserves_machine_ranges() {
    let mut proofs = String::from("namespace VesperProofs.UnsignedArithmetic\n");
    for (kind, width) in [("UInt8", 8), ("UInt16", 16), ("UInt32", 32), ("UInt64", 64)] {
        let modulus = 1u128 << width;
        proofs.push_str(&format!(
            "theorem {kind}_bound (x : {kind}) : x.toNat < {modulus} ∧ {kind}.ofNat x.toNat = x := by\n  simp only [Vesper.«$arith_simps», and_self]\n"
        ));
        for target in [8, 16, 32, 64] {
            if target != width {
                let modulus = if width > target {
                    format!(" % {}", 1u128 << target)
                } else {
                    String::new()
                };
                proofs.push_str(&format!(
                    "theorem {kind}_to{target} (x : {kind}) : x.toUInt{target}.toNat = x.toNat{modulus} := by\n  simp only [Vesper.«$arith_simps»]\n"
                ));
            }
        }
        proofs.push_str(&format!(
            "theorem {kind}_divmod (x y : {kind}) : (x / y).toNat = x.toNat / y.toNat ∧ (x % y).toNat = x.toNat % y.toNat := by\n  constructor <;> simp only [Vesper.«$arith_simps»]\n"
        ));
        proofs.push_str(&format!(
            "theorem {kind}_addition (x y : {kind}) (h : x.toNat + y.toNat < {modulus}) : (x + y).toNat = x.toNat + y.toNat := by\n  simp only [Vesper.«$arith_simps»]; omega\n\
             theorem {kind}_multiplication (x y : {kind}) (h : x.toNat * y.toNat < {modulus}) : (x * y).toNat = x.toNat * y.toNat := by\n  simp only [Vesper.«$arith_simps»]; omega\n\
             theorem {kind}_underflow : ((0 : {kind}) - 1).toNat = {} := by\n  simp only [Vesper.«$arith_simps»] <;> decide\n\
             theorem {kind}_overflow : (({} : {kind}) + 1).toNat = 0 := by\n  simp only [Vesper.«$arith_simps»] <;> decide\n",
            modulus - 1, modulus - 1,
        ));
    }
    proofs.push_str("end VesperProofs.UnsignedArithmetic\n");
    proves(
        "fn arith_simps() -> u64 { 42 } fn main() -> u64 { arith_simps() }",
        &proofs,
        &[("arith_simps", Totality::Total), ("main", Totality::Total)],
        "42",
    );
}

#[test]
fn inout_contracts_relate_original_inputs_results_and_final_states() {
    let (source, proofs) = fixture!("inout_contracts");
    let report = lean::extract_report(&world(source)).unwrap();
    assert_eq!(
        report.contracts,
        [
            "drain",
            "exchange",
            "increment",
            "replace",
            "reset",
            "set_cell"
        ]
    );
    proves(
        source,
        proofs,
        &[
            ("drain", Totality::Fuel),
            ("exchange", Totality::Total),
            ("increment", Totality::Total),
            ("replace", Totality::Total),
            ("reset", Totality::Total),
            ("set_cell", Totality::Total),
        ],
        "42",
    );
}

#[test]
fn generic_type_binders_and_inout_post_state_compose() {
    proves(
        "fn replace[T](inout x: u64, value: u64) -> u64 { let old = x; x = value; old } fn ensures_replace[U](before: u64, value: u64, result: u64, after: u64) -> bool { result == before && after == value } fn main() -> u64 { let mut x: u64 = 5; replace[bool](inout x, 42); x }",
        "namespace VesperProofs.GenericInout\nopen Vesper\ntheorem replace_contract : «replace$contract» := by\n  intro T before value\n  simp [ensures_replace, replace]\ntheorem replace_input : «replace$admissible» := ⟨Bool, 5, 42, trivial⟩\nend VesperProofs.GenericInout\n",
        &[("replace", Totality::Total)],
        "42",
    );
}

#[test]
fn inout_contracts_reject_missing_mistyped_and_mutating_postconditions() {
    for post in [
        "fn ensures_f(before: u64, result: u64) -> bool { true }",
        "fn ensures_f(before: u64, result: u64, after: bool) -> bool { true }",
        "fn ensures_f(before: u64, result: u64, after: u64, extra: u64) -> bool { true }",
    ] {
        assert!(matches!(
            contract_error(&format!("fn f(inout x: u64) -> u64 {{ x = 1; x }} {post} fn main() -> u64 {{ 0 }}")),
            ContractError::Signature { function, .. } if function == "f"
        ));
    }
    assert!(matches!(
        contract_error("fn f(inout x: u64) -> u64 { x } fn ensures_f(before: u64, result: u64, inout after: u64) -> bool { true } fn main() -> u64 { 0 }"),
        ContractError::Predicate { function, .. } if function == "ensures_f"
    ));
}

#[test]
fn inout_postconditions_use_the_changed_value_not_the_original_input() {
    proves(
        "fn bad_reset(inout x: u64) { x = 0; } fn ensures_bad_reset(before: u64, result: (), after: u64) -> bool { after == before } fn main() -> u64 { 42 }",
        "namespace VesperProofs.IncorrectState\nopen Vesper\ntheorem changed_state_refutes_old_value_contract : ¬ «bad_reset$contract» := by\n  intro h\n  have impossible := h (1 : UInt64)\n  simpa [ensures_bad_reset, bad_reset] using impossible\nend VesperProofs.IncorrectState\n",
        &[("bad_reset", Totality::Total)],
        "42",
    );
}
