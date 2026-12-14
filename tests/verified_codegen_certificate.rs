//! Range certificates for verified codegen (`verified_codegen::certificate`).
//!
//! * Every fixture's lowered program gets a certificate the production
//!   validator accepts (compilation already refuses otherwise).
//! * Forged certificates and malformed programs are rejected.
//! * The Rust mirror of `validateProgram` agrees with Lean `#eval` of
//!   `lean/CodegenFlowValidation.lean` on accepted and mutated certificates
//!   (with `VESPER_LEAN` set, as in CI).
//! * Rust, Vesper and Lean also validate the same complete frames, including
//!   their calls, guarded states, scoped failures and entry preconditions.
#[path = "common/check_harness.rs"]
mod check_harness;
#[path = "common/verified_certificate_words.rs"]
mod verified_certificate_words;

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use vesper::verified_codegen::certificate::{
    self, Annotation, Certificate, constant_value, labels_of, validate, validate_lean, widen,
};
use vesper::verified_codegen::{
    self as vc, ArithOp, Cond, FloatOp, Kind, Label, Lir, Loc, Options, Target, TrapKind, WordRead,
    WrapOp,
};
use vesper::{check, parser};

type Program = Vec<(String, Vec<Lir>)>;

#[test]
fn guarded_checker_matches_lean_variant_witness() {
    use Loc::Slot;
    use certificate::{
        GuardedFunctionCertificate, GuardedRange, VariantState, validate_variant_lean,
    };

    // The rows, ranges and mutations are also evaluated in CodegenFlowValidation.lean.
    let rows = [
        Lir::BranchZero {
            cond: 0,
            target: 40,
        },
        Lir::Const { dst: 1, word: 1 },
        Lir::Const { dst: 2, word: 200 },
        Lir::Jump(60),
        Lir::Const { dst: 1, word: 0 },
        Lir::Const { dst: 2, word: 1 },
        Lir::BranchZero {
            cond: 1,
            target: 80,
        },
        Lir::Return,
        Lir::Not { dst: 3, a: 2 },
        Lir::Return,
    ];
    let labels = HashMap::from([(40, 4), (60, 6), (80, 8)]);
    let ranges = [
        vec![(Slot(0), Kind::Bool)],
        vec![],
        vec![(Slot(1), Kind::Bool)],
        vec![(Slot(1), Kind::Bool)],
        vec![],
        vec![(Slot(1), Kind::Bool)],
        vec![(Slot(1), Kind::Bool)],
        vec![],
        vec![(Slot(2), Kind::Bool)],
        vec![],
    ];
    let signed = BTreeSet::new();
    let mut states = vec![VariantState::default(); 7];
    states[2].values.push((Slot(1), 1));
    states[3].values.push((Slot(1), 1));
    states[6].guards.push(GuardedRange {
        tag: Slot(1),
        discriminant: 0,
        payload: Slot(2),
        kind: Kind::Bool,
    });
    assert!(validate_variant_lean(
        &rows, &labels, &ranges, &signed, &states
    ));
    states[6].guards[0].discriminant = 1;
    assert!(!validate_variant_lean(
        &rows, &labels, &ranges, &signed, &states
    ));
    assert!(!validate_lean(&rows, &labels, &ranges, &signed));

    // An uncaught trap has no fallthrough, even when the next row has facts.
    let mut unreachable = VariantState::default();
    unreachable.values.push((Slot(0), 1));
    assert!(validate_variant_lean(
        &[Lir::Trap(TrapKind::Overflow), Lir::Return],
        &HashMap::new(),
        &[vec![], vec![(Slot(0), Kind::Bool)]],
        &signed,
        &[VariantState::default(), unreachable],
    ));

    let program = vec![(
        "main".into(),
        vec![
            Lir::Label(10),
            Lir::Enter { words: 4 },
            Lir::Const { dst: 0, word: 1 },
            rows[0].clone(),
            rows[1].clone(),
            rows[2].clone(),
            rows[3].clone(),
            Lir::Label(40),
            rows[4].clone(),
            rows[5].clone(),
            Lir::Label(60),
            rows[6].clone(),
            Lir::Return,
            Lir::Label(80),
            rows[8].clone(),
            Lir::Return,
        ],
    )];
    let mut annotations = vec![vec![]; program[0].1.len()];
    for (pc, range) in [
        (3, 0),
        (5, 2),
        (6, 3),
        (9, 5),
        (10, 6),
        (11, 6),
        (13, 8),
        (14, 8),
    ] {
        annotations[pc] = ranges[range].clone();
    }
    let mut cert = Certificate {
        functions: vec![certificate::FunctionCertificate {
            annotations,
            ..Default::default()
        }],
        ..Default::default()
    };
    assert!(validate(&program, &cert).is_err());
    cert.variants = vec![GuardedFunctionCertificate {
        states: vec![VariantState::default(); 12],
        ..Default::default()
    }];
    cert.variants[0].states[5] = states[2].clone();
    cert.variants[0].states[6] = states[3].clone();
    cert.variants[0].states[10] = states[6].clone();
    cert.variants[0].states[11] = states[6].clone();
    assert!(validate(&program, &cert).is_err());
    cert.variants[0].states[10].guards[0].discriminant = 0;
    cert.variants[0].states[11].guards[0].discriminant = 0;
    validate(&program, &cert).unwrap();
    cert.variants[0].states[0].values.push((Slot(0), 1));
    assert!(validate(&program, &cert).is_err());
}

/// Lower `source` to the widened rows and require a valid certificate.
fn lower(source: &str) -> Program {
    let p = parser::parse(source);
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    let c = check::check(&p.module);
    assert!(c.diagnostics.is_empty(), "{:?}", c.diagnostics);
    let target = Target::from_triple("x86_64-unknown-linux-gnu").unwrap();
    let artifact = vc::compile(&c.world, "main", &Options::new(target)).expect("compiles");
    artifact
        .lir
        .into_iter()
        .map(|(n, rows)| (n, rows.iter().map(widen).collect()))
        .collect()
}

// The same large constant at i64 and u64, and words above 2^63.
fn wide_constants() -> Program {
    lower(
        "fn f(a: i64) -> i64 eff [Fail[ArithOverflow]] { a + 4294967296 }\n\
         fn g(a: u64) -> u64 eff [Fail[ArithOverflow]] { a + 4294967296 }\n\
         fn main() -> (i64, u64, i64, u64) eff [Fail[ArithOverflow]] {\n\
           (f(-9223372036854775807), g(18446744069414584319), -1, 18446744073709551615)\n\
         }",
    )
}

fn fixtures() -> Vec<(String, Program)> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/verified_codegen");
    let mut names: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "ves"))
        .collect();
    names.sort();
    let mut out: Vec<(String, Program)> = names
        .iter()
        .map(|p| (p.file_name().unwrap().to_string_lossy().into_owned(), p))
        .map(|(name, p)| (name, lower(&std::fs::read_to_string(p).unwrap())))
        .collect();
    out.push(("wide".into(), wide_constants()));
    let bits = lower(
        "fn combine(a: u64, b: u64) -> (u64, u64, u64) { (a & b, a | b, a ^ b) }\n\
         fn main() -> (u64, u64, u64) { combine(5, 3) }",
    );
    for op in vc::BitOp::ALL {
        assert!(
            bits.iter()
                .flat_map(|(_, rows)| rows)
                .any(|row| matches!(row, Lir::Bitwise { op: actual, .. } if *actual == op))
        );
    }
    out.push(("bitwise".into(), bits));
    out
}

#[test]
fn every_fixture_has_an_accepted_certificate() {
    for (name, program) in fixtures() {
        let cert = certificate::check(&program).unwrap_or_else(|r| panic!("{name}: {r}"));
        let facts: usize = cert
            .functions
            .iter()
            .flat_map(|f| &f.annotations)
            .map(Vec::len)
            .sum();
        assert!(facts > 0, "{name}: an empty certificate");
    }
}

#[test]
fn negative_and_large_constants_get_their_reading() {
    let program = wide_constants();
    let cert = certificate::generate(&program);
    let main = &cert.functions[0];
    let signed: Vec<u64> = main
        .signed_constants
        .iter()
        .map(|pc| match program[0].1[*pc] {
            Lir::Const { word, .. } => word,
            _ => unreachable!(),
        })
        .collect();
    // The i64 argument is read as a negative integer because `f` adds to it
    // at `i64`; result words nobody computes with keep the unsigned reading.
    assert!(
        signed.contains(&(-9223372036854775807i64 as u64)),
        "{signed:?}"
    );
    assert!(!signed.contains(&u64::MAX), "{signed:?}");
}

fn first_rejection(program: &Program, cert: &Certificate) -> String {
    validate(program, cert).expect_err("rejected").reason
}

fn nonreturning_callee() -> (Program, Certificate) {
    let program = vec![
        (
            "main".into(),
            vec![
                Lir::Label(10),
                Lir::Enter { words: 1 },
                Lir::Call { callee: 20 },
                Lir::Return,
            ],
        ),
        (
            "forever".into(),
            vec![
                Lir::Label(20),
                Lir::Enter { words: 0 },
                Lir::Label(21),
                Lir::Jump(21),
            ],
        ),
    ];
    let mut cert = certificate::generate(&program);
    cert.functions[0].annotations[3] = vec![(Loc::Out(0), Kind::Bool)];
    (program, cert)
}

#[test]
fn a_callee_without_a_return_needs_no_continuation_facts() {
    let (mut program, cert) = nonreturning_callee();
    validate(&program, &cert).unwrap();

    program[1].1[3] = Lir::Return;
    let rejected = validate(&program, &cert).unwrap_err();
    assert_eq!(rejected.row, 2);
}

/// The first row of `f` whose next annotation names a slot, and that slot.
fn some_fact(cert: &Certificate) -> (usize, usize, usize) {
    for (f, fc) in cert.functions.iter().enumerate() {
        for (pc, a) in fc.annotations.iter().enumerate() {
            if let Some(i) = a.iter().position(|(l, _)| matches!(l, Loc::Slot(_))) {
                return (f, pc, i);
            }
        }
    }
    panic!("no slot fact")
}

fn addition_call() -> Program {
    lower(
        "fn add(a: u8, b: u8) -> u8 eff [Fail[ArithOverflow]] { a + b }\n\
         fn main() -> u8 eff [Fail[ArithOverflow]] { add(200, 3) }",
    )
}

#[test]
fn forged_certificates_are_rejected() {
    let program = addition_call();
    let good = certificate::generate(&program);
    validate(&program, &good).unwrap();

    // Narrowing a fact the analysis proved (u8 to bool) cannot be established.
    let mut forged = good.clone();
    let (f, pc, i) = some_fact(&forged);
    forged.functions[f].annotations[pc][i].1 = Kind::Bool;
    assert!(validate(&program, &forged).is_err());

    // Dropping the callee's entry summary leaves its additions unestablished.
    let mut forged = good.clone();
    forged.functions[1].annotations[0].clear();
    assert!(first_rejection(&program, &forged).contains("is not established"));

    // A forged exit summary claims a result range nothing establishes.
    let mut forged = good.clone();
    forged.functions[1].post = vec![(Loc::In(0), Kind::Bool)];
    assert!(validate(&program, &forged).is_err());

    // The entry may not assume anything; summaries name incoming words only.
    let mut forged = good.clone();
    forged.functions[0].annotations[0] = vec![(Loc::In(0), Kind::U8)];
    assert!(first_rejection(&program, &forged).contains("precondition"));
    let mut forged = good.clone();
    forged.functions[1].annotations[0].push((Loc::Slot(9), Kind::U8));
    assert!(first_rejection(&program, &forged).contains("non-incoming"));

    // f64 has no Lean kind; annotations are one per row.
    let mut forged = good.clone();
    forged.functions[1].annotations[3].push((Loc::Slot(1), Kind::F64));
    assert!(first_rejection(&program, &forged).contains("f64"));
    let mut forged = good.clone();
    forged.functions[1].annotations.pop();
    assert!(first_rejection(&program, &forged).contains("one annotation per row"));

    // A signed reading must be on a constant row.
    let mut forged = good.clone();
    forged.functions[1].signed_constants.insert(1);
    assert!(first_rejection(&program, &forged).contains("non-constant"));
}

#[test]
fn malformed_programs_are_rejected() {
    let program = lower(
        "fn add(a: u8, b: u8) -> u8 eff [Fail[ArithOverflow]] { a + b }\n\
         fn main() -> u8 eff [Fail[ArithOverflow]] { add(200, 3) }",
    );
    let cert = certificate::generate(&program);
    let reject = |edit: &dyn Fn(&mut Program)| {
        let mut p = program.clone();
        edit(&mut p);
        let mut c = cert.clone();
        for (f, (_, rows)) in p.iter().enumerate() {
            c.functions[f].annotations.resize(rows.len(), vec![]);
        }
        validate(&p, &c)
            .expect_err("malformed program accepted")
            .reason
    };
    let add_label = match program[1].1[0] {
        Lir::Label(l) => l,
        _ => unreachable!(),
    };
    let (call_at, _) = program[0]
        .1
        .iter()
        .enumerate()
        .find(|(_, r)| matches!(r, Lir::Call { .. }))
        .unwrap();
    assert!(reject(&|p| p[0].1[call_at] = Lir::Call { callee: 9999 }).contains("non-entry label"));
    assert!(reject(&|p| p[1].1[1] = Lir::Label(9998)).contains("row 1 is not Enter"));
    assert!(reject(&|p| p[1].1.push(Lir::Enter { words: 2 })).contains("Enter outside"));
    assert!(reject(&|p| p[1].1.push(Lir::Jump(add_label))).contains("outside the body"));
    assert!(reject(&|p| p[1].1.push(Lir::Jump(9997))).contains("outside the body"));
    assert!(reject(&|p| p[1].1.push(Lir::Label(add_label))).contains("defined twice"));
    assert!(reject(&|p| p[0].1.push(Lir::Label(9997))).contains("fallthrough"));
    assert!(reject(&|p| p[1].1.insert(0, Lir::Return)).contains("entry label"));
}

#[test]
fn compilation_refuses_a_program_whose_certificate_fails() {
    // The hook runs on the rows the code is selected from: forge rows whose
    // operand is out of range for the row kind and check it is refused.
    let program: Program = vec![(
        "main".into(),
        vec![
            Lir::Label(3),
            Lir::Enter { words: 2 },
            Lir::Const { dst: 0, word: 300 },
            Lir::Not { dst: 1, a: 0 },
            Lir::Return,
        ],
    )];
    let err = certificate::check(&program).expect_err("refused");
    assert!(err.to_string().contains("Not"), "{err}");
}

fn world(source: &str) -> vesper::check::World {
    let p = parser::parse(source);
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    let c = check::check(&p.module);
    assert!(c.diagnostics.is_empty(), "{:?}", c.diagnostics);
    c.world
}

const MIXED_ENUM_SOURCE: &str = "copy enum E { Byte(u8), Flag(bool) }
    fn f(e: E) -> bool { match e { E::Flag(b) => !b, E::Byte(_) => false } }
    fn main() -> (bool, bool) { (f(E::Byte(7)), f(E::Flag(true))) }";

#[test]
fn generated_guards_certify_mixed_variant_payloads() {
    let program = lower(MIXED_ENUM_SOURCE);
    let mut guarded = certificate::check(&program).expect("guarded enum certificate");
    let flag = guarded
        .variants
        .iter_mut()
        .filter_map(|f| f.states.first_mut())
        .flat_map(|entry| &mut entry.guards)
        .find(|g| matches!((g.tag, g.payload), (Loc::In(_), Loc::In(_))) && g.kind == Kind::Bool)
        .expect("callee's Boolean payload guard");
    flag.discriminant = 1 - flag.discriminant;
    assert!(validate(&program, &guarded).is_err());
}

/// Results and payloads of functions that can fail share the result words,
/// so their ranges must survive the join of a callee's exits.
const STATUS_RESULTS_SOURCE: &str = "copy enum Diag { Lex(i64), Expected(i64, i64) }
    fn fail(d: Diag) -> i64 eff [Fail[Diag]] { Fail::raise(d) }
    fn at(x: i64) -> i64 eff [Fail[Diag], Fail[ArithOverflow]] {
        if x < 0 { fail(Diag::Expected(x, 7)) } else { x + 1 }
    }
    fn small(x: i64) -> bool eff [Fail[Diag], Fail[ArithOverflow]] {
        if x > 90 { fail(Diag::Lex(x)) < 0 } else { at(x) < 10 }
    }
    fn step(inout p: i64) eff [Fail[Diag], Fail[ArithOverflow]] {
        p = at(p);
    }
    fn walk(x: i64) -> i64 eff [Fail[Diag], Fail[ArithOverflow]] {
        let mut p = x;
        step(inout p);
        if small(p) { at(p) * 2 } else { p - 1 }
    }
    fn code(d: Diag) -> i64 eff [Fail[ArithOverflow]] {
        match d { Diag::Lex(a) => a + 1, Diag::Expected(a, b) => a * 100 + b }
    }
    fn run(x: i64) -> i64 eff [Fail[ArithOverflow]] {
        handle Fail[Diag] in { walk(x) } with {
            return v => v,
            raise(d, resume) => code(d),
        }
    }
    fn main() -> (i64, i64, i64) eff [Fail[ArithOverflow]] { (run(3), run(-4), run(95)) }";

#[test]
fn failing_callees_results_and_payloads_keep_their_ranges() {
    let program = lower(STATUS_RESULTS_SOURCE);
    // The plain certificate suffices: no guards on the status word.
    let cert = certificate::generate(&program);
    validate(&program, &cert).unwrap_or_else(|r| panic!("{r}"));
    let reads: Vec<&Lir> = program
        .iter()
        .flat_map(|(_, rows)| rows)
        .filter(|row| matches!(row, Lir::ReadOut { .. }))
        .collect();
    assert!(
        reads.iter().any(
            |row| matches!(row, Lir::ReadOut { mode: WordRead::Signed, index, .. } if *index >= 1)
        ),
        "{reads:?}"
    );
    // A raw read of a result or payload word loses the range again.
    let mut raw = program.clone();
    for (_, rows) in &mut raw {
        for row in rows {
            if let Lir::ReadOut { dst, index, .. } = *row {
                *row = Lir::LoadOut { dst, index };
            }
        }
    }
    assert!(validate(&raw, &certificate::generate(&raw)).is_err());
}

#[test]
fn imprecise_programs_require_disabling_the_default_gate() {
    let target = Target::from_triple("x86_64-unknown-linux-gnu").unwrap();
    // `spin` never returns, so its continuation has no facts (a `u8`
    // result word is read raw).
    let source = "fn spin() -> u8 { spin() }
                  fn main() -> u8 eff [Fail[ArithOverflow]] { spin() + 1 }";
    let world = world(source);
    let err = vc::compile(&world, "main", &Options::new(target)).expect_err("refused");
    assert!(
        err.to_string().contains("range certificate rejected"),
        "{err}"
    );
    let unchecked = Options {
        require_certificate: false,
        ..Options::new(target)
    };
    let artifact = vc::compile(&world, "main", &unchecked).expect("compiles");
    let rejection = artifact.certificate.expect_err("imprecise");
    assert!(rejection.reason.contains("Arith"), "{rejection}");
}

/// Under a trap scope a failing row jumps to the handler with its incoming
/// store, so the handler's annotation must follow from the row's facts.
fn scoped_arithmetic(handler: Label) -> Program {
    vec![(
        "main".into(),
        vec![
            Lir::Label(3),
            Lir::Enter { words: 4 },
            Lir::Scope {
                ovf: handler,
                div0: TrapKind::DivisionByZero.label(),
            },
            Lir::Const { dst: 0, word: 1 },
            Lir::Const { dst: 1, word: 255 },
            Lir::Arith {
                op: ArithOp::Add,
                kind: Kind::U8,
                dst: 2,
                a: 0,
                b: 1,
            },
            Lir::Return,
            Lir::Label(9),
            Lir::Not { dst: 3, a: 0 },
            Lir::Return,
        ],
    )]
}

#[test]
fn trap_scope_handlers_are_checked() {
    let program = scoped_arithmetic(9);
    let cert = certificate::check(&program).expect("the handler reads a fact the row has");
    assert!(
        cert.functions[0].annotations[7].contains(&(Loc::Slot(0), Kind::Bool)),
        "{:?}",
        cert.functions[0].annotations[7]
    );
    // The result of the failing row is not available in the handler.
    let mut forged = cert.clone();
    forged.functions[0].annotations[7].push((Loc::Slot(2), Kind::U8));
    assert!(first_rejection(&program, &forged).contains("handler at label 9"));
    // A handler must be a label of the same function.
    let program = scoped_arithmetic(77);
    let cert = certificate::generate(&program);
    assert!(first_rejection(&program, &cert).contains("outside the body"));
}

#[test]
fn a_malformed_callee_certificate_is_a_rejection_not_a_panic() {
    let program = lower(
        "fn add(a: u8, b: u8) -> u8 eff [Fail[ArithOverflow]] { a + b }\n\
         fn main() -> u8 eff [Fail[ArithOverflow]] { add(200, 3) }",
    );
    let mut cert = certificate::generate(&program);
    cert.functions[1].annotations.clear();
    assert!(first_rejection(&program, &cert).contains("one annotation per row"));
}

/// Facts of temporaries nobody reads again are pruned: the certificate of a
/// long straight-line function stays linear in its length.
#[test]
fn dead_facts_are_pruned() {
    let mut rows = vec![Lir::Label(3), Lir::Enter { words: 4000 }];
    for dst in 0..3998 {
        rows.push(Lir::Const { dst, word: 1 });
    }
    rows.push(Lir::Return);
    let program: Program = vec![("main".into(), rows)];
    let cert = certificate::check(&program).expect("accepted");
    let facts: usize = cert.functions[0].annotations.iter().map(Vec::len).sum();
    assert_eq!(facts, 0);
}

// ---------------------------------------------------------------------------
// Differential test of the Rust mirror against Lean `#eval`.

struct Case {
    rows: Vec<Lir>,
    labels: HashMap<Label, usize>,
    annotations: Vec<Annotation>,
    signed: BTreeSet<usize>,
}

/// Rows the Lean flow validator models: `Enter` becomes a fresh label and a
/// `Call` an abort (the comparison is between two checkers, not a claim
/// about these programs).
fn lean_fragment(rows: &[Lir]) -> Vec<Lir> {
    rows.iter()
        .map(|r| match r {
            Lir::Enter { .. } => Lir::Label(1_000_000),
            Lir::Call { .. } => Lir::Trap(TrapKind::Unreachable),
            r => r.clone(),
        })
        .collect()
}

/// A deterministic generator (no new dependency).
struct Lcg(u64);
impl Lcg {
    fn next(&mut self, n: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.0 >> 33) % n as u64) as usize
    }
}

const KINDS: [Kind; 5] = [Kind::Bool, Kind::U8, Kind::U32, Kind::U64, Kind::I64];

fn mutate(case: &Case, rng: &mut Lcg) -> Case {
    let mut annotations = case.annotations.clone();
    let mut signed = case.signed.clone();
    for _ in 0..1 + rng.next(3) {
        let pc = rng.next(annotations.len().max(1));
        let Some(a) = annotations.get_mut(pc) else {
            continue;
        };
        match rng.next(4) {
            0 if !a.is_empty() => {
                let i = rng.next(a.len());
                a.remove(i);
            }
            1 if !a.is_empty() => {
                let i = rng.next(a.len());
                a[i].1 = KINDS[rng.next(5)];
            }
            2 => {
                let n = rng.next(48) as u32;
                let l = [Loc::Slot(n), Loc::Out(n % 8), Loc::In(n % 8)][rng.next(3)];
                a.insert(rng.next(a.len() + 1), (l, KINDS[rng.next(5)]));
            }
            _ => {
                let consts: Vec<usize> = case
                    .rows
                    .iter()
                    .enumerate()
                    .filter(|(_, r)| matches!(r, Lir::Const { .. }))
                    .map(|(pc, _)| pc)
                    .collect();
                if !consts.is_empty() {
                    let pc = consts[rng.next(consts.len())];
                    if !signed.remove(&pc) {
                        signed.insert(pc);
                    }
                }
            }
        }
    }
    Case {
        rows: case.rows.clone(),
        labels: case.labels.clone(),
        annotations,
        signed,
    }
}

fn kind(k: Kind) -> &'static str {
    match k {
        Kind::U8 => ".u8",
        Kind::U32 => ".u32",
        Kind::U64 => ".u64",
        Kind::I64 => ".i64",
        Kind::Bool => ".bool",
        Kind::F64 => unreachable!("no Lean kind"),
    }
}

fn arith(op: ArithOp) -> &'static str {
    match op {
        ArithOp::Add => ".add",
        ArithOp::Sub => ".sub",
        ArithOp::Mul => ".mul",
        ArithOp::Div => ".div",
        ArithOp::Rem => ".rem",
    }
}

fn wrap(op: WrapOp) -> &'static str {
    match op {
        WrapOp::Add => ".add",
        WrapOp::Sub => ".sub",
        WrapOp::Mul => ".mul",
    }
}

fn float(op: FloatOp) -> &'static str {
    match op {
        FloatOp::Add => ".add",
        FloatOp::Sub => ".sub",
        FloatOp::Mul => ".mul",
        FloatOp::Div => ".div",
    }
}

fn cond(c: Cond) -> &'static str {
    match c {
        Cond::Eq => ".eq",
        Cond::Ne => ".ne",
        Cond::Lt => ".lt",
        Cond::Le => ".le",
        Cond::Gt => ".gt",
        Cond::Ge => ".ge",
    }
}

fn loc(l: Loc) -> String {
    match l {
        Loc::Slot(n) => format!(".slot {n}"),
        Loc::Out(n) => format!(".out {n}"),
        Loc::In(n) => format!(".inn {n}"),
    }
}

/// The Lean term of a row; `None` when it has no Lean counterpart.
fn word_read(mode: WordRead) -> &'static str {
    match mode {
        WordRead::Raw => ".raw",
        WordRead::Unsigned => ".unsigned",
        WordRead::Signed => ".signed",
    }
}

fn lean_row(pc: usize, row: &Lir, signed: &BTreeSet<usize>) -> Option<String> {
    Some(match *row {
        Lir::Const { dst, word } => {
            format!(
                "Lir.const {dst} ({})",
                constant_value(word, signed.contains(&pc))
            )
        }
        Lir::Move { dst, src } => format!("Lir.move {dst} {src}"),
        Lir::Arith {
            op,
            kind: k,
            dst,
            a,
            b,
        } if k != Kind::F64 => format!("Lir.arith {} {} {dst} {a} {b}", arith(op), kind(k)),
        Lir::Wrapping {
            op,
            kind: k,
            dst,
            a,
            b,
        } if k != Kind::F64 => format!("Lir.wrapping {} {} {dst} {a} {b}", wrap(op), kind(k)),
        Lir::Bitwise {
            op,
            kind: k,
            dst,
            a,
            b,
        } if k != Kind::F64 => {
            let operation = match op {
                vc::BitOp::And => ".and",
                vc::BitOp::Or => ".or",
                vc::BitOp::Xor => ".xor",
            };
            format!("Lir.bitwise {operation} {} {dst} {a} {b}", kind(k))
        }
        Lir::Neg { kind: k, dst, a } if k != Kind::F64 => format!("Lir.neg {} {dst} {a}", kind(k)),
        Lir::Not { dst, a } => format!("Lir.not {dst} {a}"),
        Lir::Compare {
            cond: c,
            kind: k,
            dst,
            a,
            b,
        } if k != Kind::F64 => format!("Lir.compare {} {} {dst} {a} {b}", cond(c), kind(k)),
        Lir::FArith { op, dst, a, b } => format!("Lir.farith {} {dst} {a} {b}", float(op)),
        Lir::FNeg { dst, a } => format!("Lir.fneg {dst} {a}"),
        Lir::FCompare { cond: c, dst, a, b } => format!("Lir.fcompare {} {dst} {a} {b}", cond(c)),
        Lir::StoreOut { index, src } => format!("Lir.storeOut {index} {src}"),
        Lir::LoadOut { dst, index } => format!("Lir.loadOut {dst} {index}"),
        Lir::ReadOut { dst, index, mode } => {
            format!("Lir.readOut {dst} {index} {}", word_read(mode))
        }
        Lir::LoadIn { dst, index } => format!("Lir.loadIn {dst} {index}"),
        Lir::StoreIn { index, src } => format!("Lir.storeIn {index} {src}"),
        Lir::LoadPtr {
            dst,
            ptr,
            offset,
            mode,
        } => {
            format!("Lir.loadPtr {dst} {ptr} {offset} {}", word_read(mode))
        }
        Lir::StorePtr { ptr, offset, src } => format!("Lir.storePtr {ptr} {offset} {src}"),
        Lir::BranchZero { cond, target } => format!("Lir.branchZero {cond} {target}"),
        Lir::Jump(l) => format!("Lir.jump {l}"),
        Lir::Label(l) => format!("Lir.label {l}"),
        Lir::Call { callee } => format!("Lir.call {callee}"),
        Lir::Enter { words } => format!("Lir.enter {words}"),
        Lir::Return => "Lir.ret".into(),
        Lir::Trap(TrapKind::Overflow) => "Lir.trap .overflow".into(),
        Lir::Trap(TrapKind::DivisionByZero) => "Lir.trap .divZero".into(),
        Lir::Trap(TrapKind::Unreachable) => "Lir.trap .unreachable".into(),
        Lir::Trap(TrapKind::Region) => "Lir.trap .region".into(),
        Lir::Scope { ovf, div0 } => format!("Lir.scope {ovf} {div0}"),
        _ => return None,
    })
}

fn lean_case(i: usize, case: &Case) -> Option<String> {
    let rows: Option<Vec<String>> = case
        .rows
        .iter()
        .enumerate()
        .map(|(pc, r)| lean_row(pc, r, &case.signed))
        .collect();
    let mut labels: Vec<_> = case.labels.iter().collect();
    labels.sort();
    let arms: String = labels
        .iter()
        .map(|(l, pc)| format!("  | {l} => some {pc}\n"))
        .collect();
    let annotations: Vec<String> = case
        .annotations
        .iter()
        .map(|a| {
            let facts: Vec<String> = a
                .iter()
                .map(|(l, k)| format!("({}, {})", loc(*l), kind(*k)))
                .collect();
            format!("[{}]", facts.join(", "))
        })
        .collect();
    Some(format!(
        "def rows{i} : List Lir := [{}]\n\
         def labels{i} : Labels := fun label => match label with\n{arms}  | _ => none\n\
         def cert{i} : Certificate := [{}]\n",
        rows?.join(", "),
        annotations.join(", ")
    ))
}

fn lean_range(facts: &Annotation) -> String {
    let entries: Vec<_> = facts
        .iter()
        .map(|(l, k)| format!("({}, {})", loc(*l), kind(*k)))
        .collect();
    format!("[{}]", entries.join(", "))
}

fn lean_guards(guards: &[certificate::GuardedRange]) -> String {
    let entries: Vec<_> = guards
        .iter()
        .map(|g| {
            format!(
                "⟨{}, ({}), {}, {}⟩",
                loc(g.tag),
                g.discriminant,
                loc(g.payload),
                kind(g.kind)
            )
        })
        .collect();
    format!("[{}]", entries.join(", "))
}

fn lean_guarded_state(state: &certificate::VariantState) -> String {
    let values: Vec<_> = state
        .values
        .iter()
        .map(|(l, value)| format!("({}, ({}))", loc(*l), value))
        .collect();
    let tests: Vec<_> = state
        .tests
        .iter()
        .map(|test| {
            format!(
                "⟨{}, {}, ({})⟩",
                test.condition,
                loc(test.tag),
                test.discriminant
            )
        })
        .collect();
    format!(
        "{{guards := {}, values := [{}], tests := [{}]}}",
        lean_guards(&state.guards),
        values.join(", "),
        tests.join(", ")
    )
}

// The paged syntax fixture is too large to elaborate as one literal within
// Lean's default heartbeat budget. Preserve the exact sequence and let Lean
// flatten the chunks before validating the complete control-flow graph.
fn lean_table(name: &str, element: &str, rows: &[String]) -> String {
    use std::fmt::Write as _;
    const ROWS_PER_DEFINITION: usize = 128;
    let mut output = String::new();
    let mut parts = Vec::new();
    for (index, rows) in rows.chunks(ROWS_PER_DEFINITION).enumerate() {
        let part = format!("{name}_part{index}");
        writeln!(
            output,
            "def {part} : List {element} := [{}]",
            rows.join(", ")
        )
        .unwrap();
        parts.push(part);
    }
    writeln!(
        output,
        "def {name} : List {element} := List.flatten [{}]",
        parts.join(", ")
    )
    .unwrap();
    output
}

fn lean_guarded_program(i: usize, program: &Program, cert: &Certificate) -> String {
    use std::fmt::Write as _;
    let mut program_rows = Vec::new();
    let mut ranges = Vec::new();
    let mut variants = Vec::new();
    let mut labels = std::collections::BTreeMap::new();
    let mut entries = String::new();
    let mut owners = String::new();
    let mut posts = String::new();
    assert_eq!(program.len(), cert.functions.len());
    assert!(cert.variants.is_empty() || cert.variants.len() == program.len());
    let unguarded = certificate::GuardedFunctionCertificate::default();
    for (index, ((_, rows), function)) in program.iter().zip(&cert.functions).enumerate() {
        let guarded = cert.variants.get(index).unwrap_or(&unguarded);
        assert_eq!(function.annotations.len(), rows.len());
        assert!(guarded.states.len() <= rows.len());
        let entry = program_rows.len();
        for (pc, row) in rows.iter().enumerate() {
            if let Lir::Label(label) = row {
                labels.insert(*label, entry + pc);
            }
            program_rows.push(lean_row(pc, row, &function.signed_constants).expect("modeled row"));
        }
        ranges.extend(function.annotations.iter().map(lean_range));
        // Both validators default missing states to empty. Fill gaps
        // between functions to maintain global PCs for later states.
        if !guarded.states.is_empty() {
            variants.resize_with(entry, || "{}".to_owned());
            variants.extend(guarded.states.iter().map(lean_guarded_state));
        }
        writeln!(
            entries,
            "  | {entry} => some ⟨{}, {}⟩",
            lean_range(&function.annotations[0]),
            lean_range(&function.post)
        )
        .unwrap();
        writeln!(posts, "  | {entry} => {}", lean_guards(&guarded.post)).unwrap();
        writeln!(
            owners,
            "  if pc < {} then some {entry} else",
            program_rows.len()
        )
        .unwrap();
    }
    let mut label_arms = String::new();
    for (label, pc) in labels {
        writeln!(label_arms, "  | {label} => some {pc}").unwrap();
    }
    let rows = lean_table(&format!("guardedRows{i}"), "Lir", &program_rows);
    let ranges = lean_table(&format!("guardedRanges{i}"), "Annotation", &ranges);
    let states = lean_table(
        &format!("guardedStates{i}"),
        "VariantFacts.VariantState",
        &variants,
    );
    format!(
        "{rows}{ranges}{states}\
         def guardedLabels{i} : Labels := fun label => match label with\n{label_arms}  | _ => none\n\
         def guardedEntries{i} : Nat → Option CallSummaries.Summary := fun pc => match pc with\n{entries}  | _ => none\n\
         def guardedOwners{i} : Nat → Option Nat := fun pc =>\n{owners}  none\n\
         def guardedPosts{i} : Nat → List VariantFacts.GuardedRange := fun pc => match pc with\n{posts}  | _ => []\n\
         def guardedCert{i} : VariantFacts.VariantCertificate := ⟨guardedRanges{i}, guardedStates{i}⟩\n\
         #eval guardedRows{i}.zipIdx.forM fun (row, pc) => do\n\
           unless CallSummaries.checkFrameEdges guardedLabels{i} guardedOwners{i} guardedRows{i}.length pc row do\n\
             IO.println s!\"guarded {i} row {{pc}} has an invalid frame edge\"\n\
           unless CallSummaries.checkGuardedFrameNode guardedRows{i} guardedLabels{i} guardedEntries{i} guardedOwners{i} guardedPosts{i} guardedCert{i} pc row do\n\
             IO.println s!\"guarded {i} row {{pc}} has invalid facts\"\n\
         #eval IO.println s!\"case guarded{i} {{Vesper.CodegenFailScope.ScopedVariants.validateEntryFrames \
            guardedRows{i} guardedLabels{i} guardedEntries{i} guardedOwners{i} guardedPosts{i} guardedCert{i} 0}}\"\n",
    )
}

fn cases() -> Vec<Case> {
    let mut rng = Lcg(0x5eed_c0de);
    let mut out = vec![];
    for (_, program) in fixtures() {
        let cert = certificate::generate(&program);
        for ((_, rows), fc) in program.iter().zip(&cert.functions) {
            let rows = lean_fragment(rows);
            let base = Case {
                labels: labels_of(&rows),
                rows,
                annotations: fc.annotations.clone(),
                signed: fc.signed_constants.clone(),
            };
            for _ in 0..4 {
                out.push(mutate(&base, &mut rng));
            }
            out.push(base);
        }
    }
    out
}

#[test]
fn rust_mirror_accepts_and_rejects_a_mix() {
    let verdicts: Vec<bool> = cases()
        .iter()
        .map(|c| validate_lean(&c.rows, &c.labels, &c.annotations, &c.signed))
        .collect();
    let accepted = verdicts.iter().filter(|v| **v).count();
    assert!(accepted >= 10, "{accepted} accepted");
    assert!(verdicts.len() - accepted >= 10, "too few rejections");
}

struct FrameCase {
    definitions: String,
    expected: String,
    name: String,
}

// Always compare both production validators, even on a host without Lean.
// Serialize the same inputs before discarding the mutable test objects.
fn full_frame_cases() -> (Vec<FrameCase>, usize) {
    let validator = check_harness::Package::load("packages/vesper-verified-codegen")
        .entry("validate_text", true);
    let mut frames = Vec::new();
    let mut accepted = 0;
    let mut compare = |name: &str, program: &Program, cert: &Certificate, valid: bool| {
        let rust = validate(program, cert);
        assert_eq!(rust.is_ok(), valid, "{name}: {rust:?}");
        let mut words = Vec::new();
        verified_certificate_words::program_words(program, &mut words);
        verified_certificate_words::cert_words(cert, &mut words);
        let vesper = validator.text(&verified_certificate_words::bytes_of(&words));
        let verdict = match rust {
            Ok(()) => "ok\n".to_owned(),
            Err(rejection) => format!("{rejection}\n"),
        };
        assert_eq!(vesper, verdict, "{name}");
        accepted += usize::from(valid);
        let id = frames.len();
        frames.push(FrameCase {
            definitions: lean_guarded_program(id, program, cert),
            expected: format!("case guarded{id} {valid}"),
            name: name.to_owned(),
        });
    };
    for (name, program) in fixtures().into_iter().chain([
        ("mixed enum".into(), lower(MIXED_ENUM_SOURCE)),
        ("guarded status".into(), lower(GUARDED_STATUS_SOURCE)),
    ]) {
        let cert = certificate::check(&program).unwrap_or_else(|e| panic!("{name}: {e}"));
        compare(&name, &program, &cert, true);
        // The entry must supply its own facts. Each source also gets a
        // mutation that fails independently of the behavior of its callees.
        let mut forged = cert.clone();
        forged.functions[0].annotations[0].push((Loc::In(0), Kind::U8));
        compare(&format!("{name} entry"), &program, &forged, false);
        if name == "mixed enum" || name == "guarded status" {
            let mut forged = cert;
            let mut guards = forged.variants.iter_mut().flat_map(|f| {
                f.states
                    .first_mut()
                    .into_iter()
                    .flat_map(|state| &mut state.guards)
                    .chain(&mut f.post)
            });
            guards.next().expect("at least one boundary guard").tag = Loc::Slot(0);
            compare(&format!("{name} tag"), &program, &forged, false);
        }
    }
    let (mut program, cert) = nonreturning_callee();
    compare("nonreturning", &program, &cert, true);
    program[1].1[3] = Lir::Return;
    compare("return inserted", &program, &cert, false);

    let program = addition_call();
    let cert = certificate::generate(&program);
    compare("addition", &program, &cert, true);
    let mut forged = cert.clone();
    forged.functions[1].annotations[0].clear();
    compare("missing callee input", &program, &forged, false);
    let mut forged = cert;
    forged.functions[1].post = vec![(Loc::In(0), Kind::Bool)];
    compare("forged callee output", &program, &forged, false);

    let program = scoped_arithmetic(9);
    let mut cert = certificate::check(&program).unwrap();
    compare("arithmetic handler", &program, &cert, true);
    cert.functions[0].annotations[7].push((Loc::Slot(2), Kind::U8));
    compare("unwritten handler result", &program, &cert, false);
    (frames, accepted)
}

#[test]
fn rust_mirror_agrees_with_lean_eval() {
    let (frames, accepted) = full_frame_cases();
    let Ok(lean) = std::env::var("VESPER_LEAN") else {
        eprintln!(
            "VESPER_LEAN unset; Lean differential check of the certificate validator skipped"
        );
        return;
    };
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "vesper-codegen-certificate-{}-{nanos}",
        std::process::id()
    ));
    std::fs::create_dir(&dir).unwrap();
    struct Cleanup(PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let _cleanup = Cleanup(dir.clone());
    for module in [
        "VerifiedCodegen",
        "CodegenComposition",
        "CodegenControlFlow",
        "CodegenValidation",
        "CodegenFlowValidation",
        "CodegenFailScope",
    ] {
        let file = dir.join(format!("{module}.lean"));
        std::fs::copy(root.join(format!("lean/{module}.lean")), &file).unwrap();
        let out = std::process::Command::new(&lean)
            .current_dir(&dir)
            .env("LEAN_PATH", &dir)
            .arg("-o")
            .arg(dir.join(format!("{module}.olean")))
            .arg(&file)
            .output()
            .expect("spawn Lean");
        assert!(
            out.status.success(),
            "{module}: {}\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }
    let cases = cases();
    let header = "import CodegenFailScope\nopen Vesper.VerifiedCodegen Vesper.CodegenValidation \
                  Vesper.CodegenControlFlow Vesper.CodegenFlowValidation\nset_option maxRecDepth 4096\n\n";
    let file = dir.join("CertificateDifferential.lean");
    let run_batch = |source: &str, expected: &[String]| {
        std::fs::write(&file, source).unwrap();
        let out = std::process::Command::new(&lean)
            .current_dir(&dir)
            .env("LEAN_PATH", &dir)
            .arg(&file)
            .output()
            .expect("spawn Lean");
        let stdout = String::from_utf8(out.stdout).unwrap();
        assert!(
            out.status.success(),
            "Lean failed:\n{stdout}\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let got: Vec<&str> = stdout
            .lines()
            .filter(|line| line.starts_with("case "))
            .collect();
        assert_eq!(
            got.len(),
            expected.len(),
            "Lean reported fewer cases than expected"
        );
        for (actual, expected) in got.into_iter().zip(expected) {
            assert_eq!(
                actual,
                expected,
                "{}",
                stdout
                    .lines()
                    .filter(|line| line.starts_with("guarded "))
                    .collect::<Vec<_>>()
                    .join("\n")
            );
        }
    };
    let mut source = String::from(header);
    const LEAN_BATCH_BYTES: usize = 512 * 1024;
    let mut expected = vec![];
    let mut names = Vec::new();
    let count = frames.len();
    for frame in frames {
        names.push(frame.name);
        source.push_str(&frame.definitions);
        expected.push(frame.expected);
        if source.len() >= LEAN_BATCH_BYTES {
            eprintln!("frame cases: {names:?}");
            run_batch(&source, &expected);
            source.truncate(header.len());
            expected.clear();
            names.clear();
        }
    }
    if !expected.is_empty() {
        eprintln!("frame cases: {names:?}");
        run_batch(&source, &expected);
    }
    source.truncate(header.len());
    expected.clear();
    let mut checked = 0;
    for (i, case) in cases.iter().enumerate() {
        let defs = lean_case(i, case).unwrap_or_else(|| panic!("unmodeled row in case {i}"));
        source.push_str(&defs);
        source.push_str(&format!(
            "#eval IO.println s!\"case {i} {{validateProgram rows{i} labels{i} cert{i}}}\"\n\n"
        ));
        let verdict = validate_lean(&case.rows, &case.labels, &case.annotations, &case.signed);
        expected.push(format!("case {i} {verdict}"));
        // Keep the Lean elaborator from retaining one enormous module.
        if source.len() >= LEAN_BATCH_BYTES {
            run_batch(&source, &expected);
            checked += expected.len();
            source.truncate(header.len());
            expected.clear();
        }
    }
    if !expected.is_empty() {
        run_batch(&source, &expected);
        checked += expected.len();
    }
    assert!(checked >= 50, "{checked} Lean cases");
    assert_eq!(checked, cases.len());
    eprintln!(
        "{checked} Rust/Lean projected cases, {count} Rust/Vesper/Lean full frame cases ({accepted} accepted, {} rejected)",
        count - accepted
    );
}

/// A `u8` result is read raw, so only a guard on the status word gives the
/// caller's arithmetic its range.
const GUARDED_STATUS_SOURCE: &str = "fn bump(x: u8) -> u8 eff [Fail[ArithOverflow]] { x + 200 }
    fn twice(x: u8) -> u8 eff [Fail[ArithOverflow]] { bump(x) + 1 }
    fn main() -> (u8, u8) {
        handle Fail[ArithOverflow] in { (twice(10), twice(100)) } with {
            return v => v,
            raise(_, _) => (0, 0),
        }
    }";

#[test]
fn generated_guards_certify_implicit_fail_payloads() {
    let program = lower(GUARDED_STATUS_SOURCE);
    assert!(validate(&program, &certificate::generate(&program)).is_err());
    let certificate = certificate::check(&program).expect("guarded status certificate");
    assert!(certificate.variants.iter().any(|f| !f.post.is_empty()));
}

#[test]
fn raw_heap_load_cannot_supply_an_interpreted_range() {
    let mut program = lower(include_str!("fixtures/verified_codegen/region_unit.ves"));
    let certificate = certificate::check(&program).expect("region certificate");
    let mode = program
        .iter_mut()
        .flat_map(|(_, rows)| rows)
        .find_map(|row| match row {
            Lir::LoadPtr { mode, .. } if *mode == WordRead::Unsigned => Some(mode),
            _ => None,
        })
        .expect("allocator metadata load");
    *mode = WordRead::Raw;
    assert!(validate(&program, &certificate).is_err());
}

#[test]
fn raw_failure_payload_loads_cannot_supply_interpreted_ranges() {
    let mut program = lower(include_str!("fixtures/verified_codegen/fail_try.ves"));
    let certificate = certificate::check(&program).expect("nested failure certificate");
    for (_, rows) in &mut program {
        for row in rows {
            if let Lir::ReadOut { dst, index, .. } = *row {
                *row = Lir::LoadOut { dst, index };
            }
        }
    }
    assert!(validate(&program, &certificate).is_err());
}
