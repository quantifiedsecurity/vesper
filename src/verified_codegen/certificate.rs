//! Range certificates for the slot IR, and the production validator that
//! checks them before any machine code is emitted.
//!
//! `lean/CodegenFlowValidation.lean` proves that a per-row certificate
//! accepted by its executable checker (`validateProgram`) establishes the
//! control-flow invariant of `CodegenControlFlow`, and with it prefix
//! simulation, hardware-fault exclusion and divergence equivalence for the
//! selected code. This module closes the loop for compiler output:
//!
//! * [`generate`] (untrusted) computes a certificate for every lowered
//!   function by a forward range analysis over the slot IR. It is
//!   interprocedural: each function gets an entry summary (`In` facts every
//!   caller establishes) and an exit summary (`In` facts at every `Return`).
//! * [`validate`] (the trusted part) re-checks the certificate. For ordinary
//!   range-only rows the check is [`lean_check_node`], a
//!   line-by-line mirror of `checkNode` (and through it `checkRow`,
//!   `transfer`, `supports`, `entails` and `constantKind` from
//!   `CodegenValidation`, and `checkConst`; an abort row constrains no
//!   successor). [`validate_lean`] is the mirror of
//!   `validateProgram` alone, which the tests compare against Lean `#eval`.
//!   [`validate`] also accepts row-local guarded witnesses and
//!   uses the transfer and branch checks in Lean's `VariantFacts` namespace.
//! * [`check`] widens every comparison to the widest kind of its
//!   signedness ([`widen`]; Lean `widened_validation_sound`: the machine code
//!   and the source steps do not change), then generates and validates. The outcome is
//!   `Artifact::certificate`; with `Options::require_certificate`,
//!   compilation emits no code for a program whose certificate is rejected.
//!   If the ordinary range proof fails on a program with branches, the
//!   generator retries with guarded facts. The gate is enabled by default.
//!
//! Integer constants are 64-bit words in the slot IR and mathematical
//! integers in the Lean model. A word at or above 2^63 is the Lean constant
//! `word` (a `u64`) unless the certificate lists its row in
//! `signed_constants`, in which case it is `word - 2^64` (an `i64`). Both
//! encode to the same machine word, so the choice only picks which Lean
//! program the certificate is about; the generator picks the one the uses
//! need and the validator checks whatever it is given. A `Const` row may
//! give its destination any kind containing the value (`checkConst`), so a
//! value in `[2^32, 2^63)` can serve `u64` and `i64` uses.
//!
//! The rows outside the Lean model are checked by conservative rules that
//! are **not** covered by the Lean proofs; they rely on the calling
//! convention (`Call` preserves the caller's slots, the callee's incoming
//! area is the caller's outgoing area, `Enter` gives fresh slot and
//! outgoing words):
//!
//! * `Enter` must be row 1, right after the entry label in row 0. Only `In`
//!   facts survive it.
//! * Row 0's annotation is the function's entry summary and may name only
//!   `In` words; the program entry (function 0) must need nothing.
//! * `Call` must target a function entry label. The caller's facts must
//!   support the callee's entry summary with `In i` read as `Out i`; after
//!   the call every `Out` fact is dropped and replaced by the callee's exit
//!   summary, again with `In i` read as `Out i`, and the result must support
//!   the next row's annotation. A callee with no `Return` rows needs only
//!   the entry check because it cannot resume the caller.
//! * `Return` must support the function's exit summary (`post`), which may
//!   name only `In` words.
//! * Labels are unique across the program; `Jump` and `BranchZero` targets
//!   must be labels of the same function other than its entry label (the
//!   Lean model would treat an unknown label as an abort).
//! * Annotations never mention `f64` (the Lean model has no binary64 kind).
//! * Under a trap scope (`Scope`, milestone 7), a row that can fail with a
//!   caught `overflow`/`divZero` must establish the handler label's
//!   annotation from its own incoming facts ([`caught_targets`]); the
//!   handler must be a label of the same function. This follows
//!   `CodegenFailScope` but is not part of the Lean certificate proof.
//!
//! What the certificate establishes is the operand-range precondition the
//! Lean simulation needs (no hardware division fault, every checked row on
//! in-range operands). It does not prove the lowering correct, termination,
//! absence of language aborts, or the byte encodings.
use super::machine::{Cond, Kind, Label, Lir, Loc};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// The range facts that hold before a row (Lean `Annotation`).
pub type Annotation = Vec<(Loc, Kind)>;

/// The certificate of one function.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FunctionCertificate {
    /// One annotation per row; row 0's is the entry summary.
    pub annotations: Vec<Annotation>,
    /// The exit summary: facts on `In` words at every `Return`.
    pub post: Annotation,
    /// Rows whose `Const` word is read as `word - 2^64` in the Lean model.
    pub signed_constants: BTreeSet<usize>,
}

/// The certificate of a program, in the order of `Artifact::lir`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Certificate {
    pub functions: Vec<FunctionCertificate>,
    /// Optional guarded certificates in the same order as the functions.
    /// An empty list selects the original range-only format.
    pub variants: Vec<GuardedFunctionCertificate>,
}

/// Why the validator refused a certificate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rejection {
    pub function: String,
    pub row: usize,
    pub reason: String,
}

impl std::fmt::Display for Rejection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "range certificate rejected in '{}' at row {}: {}",
            self.function, self.row, self.reason
        )
    }
}

/// Widen, generate and validate the certificate of `program` (the rows the
/// code is selected from).
pub fn check(program: &[(String, Vec<Lir>)]) -> Result<Certificate, Rejection> {
    check_with_mode(program, false)
}

/// Synthesize and validate a guarded certificate for the widened slot IR.
pub fn check_guarded(program: &[(String, Vec<Lir>)]) -> Result<Certificate, Rejection> {
    check_with_mode(program, true)
}

fn check_with_mode(
    program: &[(String, Vec<Lir>)],
    guarded: bool,
) -> Result<Certificate, Rejection> {
    let widened: Vec<_> = program
        .iter()
        .map(|(name, rows)| (name.clone(), rows.iter().map(widen).collect()))
        .collect();
    if !guarded {
        let certificate = generate(&widened);
        return match validate(&widened, &certificate) {
            Ok(()) => Ok(certificate),
            Err(original)
                if widened.iter().any(|(_, rows)| {
                    rows.iter().any(|row| matches!(row, Lir::BranchZero { .. }))
                }) =>
            {
                validate_generated_guards(&widened).or(Err(original))
            }
            Err(original) => Err(original),
        };
    }
    validate_generated_guards(&widened)
}

fn validate_generated_guards(widened: &[(String, Vec<Lir>)]) -> Result<Certificate, Rejection> {
    // Discover guards before refining branches. A later predecessor can
    // establish a guard at a join and narrow a provisional branch range.
    let discovery = generate_with_mode(widened, true, &[]);
    let mut certificate = generate_with_mode(widened, true, &discovery.variants);
    certificate.variants = discovery.variants;
    validate(widened, &certificate)?;
    Ok(certificate)
}

// ---------------------------------------------------------------------------
// The Lean mirror (`CodegenValidation`, `CodegenFlowValidation`).

/// Facts as a finite map; a missing location is Lean's `none`.
pub type Facts = BTreeMap<Loc, Kind>;

const TWO_64: i128 = 1 << 64;
const SIGN_BIT: u64 = 1 << (u64::BITS - 1);

/// Whether `kind` exists in the Lean model (`Kind`).
fn lean_kind(kind: Kind) -> bool {
    kind != Kind::F64
}

/// `Kind.lo` (only meaningful for Lean kinds).
fn lo(kind: Kind) -> i128 {
    match kind {
        Kind::I64 => -(1 << 63),
        _ => 0,
    }
}

/// `Kind.hi` (only meaningful for Lean kinds).
fn hi(kind: Kind) -> i128 {
    match kind {
        Kind::U8 => 255,
        Kind::U32 => 4_294_967_295,
        Kind::U64 => TWO_64 - 1,
        Kind::I64 => (1 << 63) - 1,
        Kind::Bool => 1,
        Kind::F64 => -1,
    }
}

fn fits(kind: Kind, value: i128) -> bool {
    lo(kind) <= value && value <= hi(kind)
}

/// The Lean integer of a `Const` row.
pub fn constant_value(word: u64, signed: bool) -> i128 {
    if signed {
        word as i128 - TWO_64
    } else {
        word as i128
    }
}

/// `constantKind`.
pub fn constant_kind(value: i128) -> Option<Kind> {
    [Kind::Bool, Kind::U8, Kind::U32, Kind::U64, Kind::I64]
        .into_iter()
        .find(|k| fits(*k, value))
}

/// `factsOf`: the first fact for a location wins.
pub fn facts_of(annotation: &[(Loc, Kind)]) -> Facts {
    let mut facts = Facts::new();
    for (location, kind) in annotation {
        facts.entry(*location).or_insert(*kind);
    }
    facts
}

/// `supports`.
pub fn supports(facts: &Facts, location: Loc, kind: Kind) -> bool {
    match facts.get(&location) {
        None => false,
        Some(known) => {
            lean_kind(kind) && lean_kind(*known) && lo(kind) <= lo(*known) && hi(*known) <= hi(kind)
        }
    }
}

/// `entails`.
pub fn entails(facts: &Facts, required: &[(Loc, Kind)]) -> bool {
    required.iter().all(|(l, k)| supports(facts, *l, *k))
}

fn put(facts: &mut Facts, location: Loc, kind: Option<Kind>) {
    match kind {
        Some(k) => {
            facts.insert(location, k);
        }
        None => {
            facts.remove(&location);
        }
    }
}

/// `checkRow`. `Call` and `Enter` are rejected, as in Lean.
pub fn check_row(facts: &Facts, row: &Lir) -> bool {
    use Loc::Slot;
    match *row {
        Lir::Arith { kind, a, b, .. }
        | Lir::Wrapping { kind, a, b, .. }
        | Lir::Bitwise { kind, a, b, .. } => {
            kind != Kind::Bool && supports(facts, Slot(a), kind) && supports(facts, Slot(b), kind)
        }
        Lir::Neg { kind, a, .. } => kind != Kind::Bool && supports(facts, Slot(a), kind),
        Lir::Not { a, .. } => supports(facts, Slot(a), Kind::Bool),
        Lir::Compare { kind, a, b, .. } => {
            supports(facts, Slot(a), kind) && supports(facts, Slot(b), kind)
        }
        Lir::BranchZero { .. }
        | Lir::Jump(_)
        | Lir::Label(_)
        | Lir::Call { .. }
        | Lir::Enter { .. }
        | Lir::Return => false,
        // The slot IR has no `trap .fault` row.
        Lir::Const { .. }
        | Lir::Move { .. }
        | Lir::FArith { .. }
        | Lir::FNeg { .. }
        | Lir::FCompare { .. }
        | Lir::StoreOut { .. }
        | Lir::LoadOut { .. }
        | Lir::ReadOut { .. }
        | Lir::LoadIn { .. }
        | Lir::StoreIn { .. }
        | Lir::Scope { .. }
        | Lir::LoadPtr { .. }
        | Lir::StorePtr { .. }
        | Lir::Trap(_) => true,
    }
}

/// `transfer`; `signed` says how a `Const` word is read.
pub fn transfer(facts: &Facts, row: &Lir, signed: bool) -> Facts {
    use Loc::{In, Out, Slot};
    let mut next = facts.clone();
    match *row {
        Lir::Const { dst, word } => put(
            &mut next,
            Slot(dst),
            constant_kind(constant_value(word, signed)),
        ),
        Lir::Move { dst, src } => put(&mut next, Slot(dst), facts.get(&Slot(src)).copied()),
        Lir::Arith { kind, dst, .. }
        | Lir::Wrapping { kind, dst, .. }
        | Lir::Bitwise { kind, dst, .. }
        | Lir::Neg { kind, dst, .. } => put(&mut next, Slot(dst), Some(kind)),
        Lir::Not { dst, .. } | Lir::Compare { dst, .. } | Lir::FCompare { dst, .. } => {
            put(&mut next, Slot(dst), Some(Kind::Bool))
        }
        Lir::FArith { dst, .. } | Lir::FNeg { dst, .. } => put(&mut next, Slot(dst), None),
        Lir::StoreOut { index, src } => put(&mut next, Out(index), facts.get(&Slot(src)).copied()),
        Lir::LoadOut { dst, index } => put(&mut next, Slot(dst), facts.get(&Out(index)).copied()),
        Lir::LoadIn { dst, index } => put(&mut next, Slot(dst), facts.get(&In(index)).copied()),
        Lir::StoreIn { index, src } => put(&mut next, In(index), facts.get(&Slot(src)).copied()),
        // A heap load knows nothing. A store would forget every heap fact,
        // but this mirror tracks none (`Loc` has no heap words).
        Lir::LoadPtr { dst, mode, .. } | Lir::ReadOut { dst, mode, .. } => {
            let kind = match mode {
                super::WordRead::Raw => None,
                super::WordRead::Unsigned => Some(Kind::U64),
                super::WordRead::Signed => Some(Kind::I64),
            };
            put(&mut next, Slot(dst), kind);
        }
        _ => {}
    }
    next
}

fn annotation(annotations: &[Annotation], pc: usize) -> &[(Loc, Kind)] {
    annotations.get(pc).map(Vec::as_slice).unwrap_or(&[])
}

/// `checkJump`: an unknown label is the modelled unreachable abort.
fn check_jump(
    labels: &HashMap<Label, usize>,
    annotations: &[Annotation],
    facts: &Facts,
    label: Label,
) -> bool {
    match labels.get(&label) {
        None => true,
        Some(target) => entails(facts, annotation(annotations, *target)),
    }
}

/// `widen`: a comparison at the widest kind of the same signedness. It
/// selects the same instructions (Lean `widen_select`) and takes the same
/// source step, so the certificate is checked on widened rows.
pub fn widen(row: &Lir) -> Lir {
    match *row {
        Lir::Compare {
            cond,
            kind,
            dst,
            a,
            b,
        } if lean_kind(kind) => Lir::Compare {
            cond,
            kind: if kind == Kind::I64 {
                Kind::I64
            } else {
                Kind::U64
            },
            dst,
            a,
            b,
        },
        _ => row.clone(),
    }
}

/// `checkConst`: the destination may get any kind containing the value.
pub fn check_const(facts: &Facts, dst: u32, value: i128, next: &[(Loc, Kind)]) -> bool {
    next.iter().all(|(l, k)| {
        if *l == Loc::Slot(dst) {
            lean_kind(*k) && fits(*k, value)
        } else {
            supports(facts, *l, *k)
        }
    })
}

/// `checkNode`.
pub fn lean_check_node(
    labels: &HashMap<Label, usize>,
    annotations: &[Annotation],
    signed: &BTreeSet<usize>,
    pc: usize,
    row: &Lir,
) -> bool {
    let facts = facts_of(annotation(annotations, pc));
    let next = annotation(annotations, pc + 1);
    match *row {
        Lir::BranchZero { cond, target } => {
            supports(&facts, Loc::Slot(cond), Kind::Bool)
                && entails(&facts, next)
                && check_jump(labels, annotations, &facts, target)
        }
        Lir::Jump(label) => check_jump(labels, annotations, &facts, label),
        Lir::Label(_) => entails(&facts, next),
        Lir::Const { dst, word } => check_const(
            &facts,
            dst,
            constant_value(word, signed.contains(&pc)),
            next,
        ),
        // An abort has no successor.
        Lir::Trap(_) => check_row(&facts, row),
        Lir::Return => true,
        _ => check_row(&facts, row) && entails(&transfer(&facts, row, signed.contains(&pc)), next),
    }
}

/// `validateProgram` (with `validateFrom` from row 0).
pub fn validate_lean(
    rows: &[Lir],
    labels: &HashMap<Label, usize>,
    annotations: &[Annotation],
    signed: &BTreeSet<usize>,
) -> bool {
    rows.iter()
        .enumerate()
        .all(|(pc, row)| lean_check_node(labels, annotations, signed, pc, row))
}

/// A payload range that holds when the tag equals the discriminant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GuardedRange {
    pub tag: Loc,
    pub discriminant: i128,
    pub payload: Loc,
    pub kind: Kind,
}

/// A comparison whose nonzero result establishes a discriminant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TagTest {
    pub condition: u32,
    pub tag: Loc,
    pub discriminant: i128,
}

/// The extra facts at a row in Lean's `VariantFacts.VariantCertificate`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VariantState {
    pub guards: Vec<GuardedRange>,
    pub values: Vec<(Loc, i128)>,
    pub tests: Vec<TagTest>,
}

/// Guarded row annotations and the guarantees made at every return.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GuardedFunctionCertificate {
    pub states: Vec<VariantState>,
    pub post: Vec<GuardedRange>,
}

impl VariantState {
    fn forget_write(&self, dst: Loc) -> Self {
        let mut next = self.clone();
        next.guards.retain(|g| g.tag != dst && g.payload != dst);
        next.values.retain(|(loc, _)| *loc != dst);
        next.tests
            .retain(|t| Loc::Slot(t.condition) != dst && t.tag != dst);
        next
    }

    fn copy(&self, src: Loc, dst: Loc) -> Self {
        let mut next = self.forget_write(dst);
        let remap = |loc| if loc == src { dst } else { loc };
        for guard in &self.guards {
            if (guard.tag == src || guard.payload == src)
                && (src == dst || (guard.tag != dst && guard.payload != dst))
            {
                next.guards.push(GuardedRange {
                    tag: remap(guard.tag),
                    payload: remap(guard.payload),
                    ..*guard
                });
            }
        }
        next.values.extend(
            self.values
                .iter()
                .filter_map(|&(location, value)| (location == src).then_some((dst, value))),
        );
        next
    }

    fn transfer(&self, row: &Lir, signed: bool) -> Self {
        use Loc::{In, Out, Slot};
        match *row {
            Lir::Const { dst, word } => {
                let mut next = self.forget_write(Slot(dst));
                next.values
                    .insert(0, (Slot(dst), constant_value(word, signed)));
                next
            }
            Lir::Move { dst, src } => self.copy(Slot(src), Slot(dst)),
            Lir::StoreOut { index, src } => self.copy(Slot(src), Out(index)),
            Lir::LoadIn { dst, index } => self.copy(In(index), Slot(dst)),
            Lir::LoadOut { dst, index } => self.copy(Out(index), Slot(dst)),
            Lir::StoreIn { index, src } => self.copy(Slot(src), In(index)),
            Lir::Compare {
                cond: Cond::Eq,
                kind: Kind::U64,
                dst,
                a,
                b,
            } => {
                let mut next = self.forget_write(Slot(dst));
                if a != dst
                    && let Some((_, value)) = self.values.iter().find(|(loc, _)| *loc == Slot(b))
                {
                    next.tests.insert(
                        0,
                        TagTest {
                            condition: dst,
                            tag: Slot(a),
                            discriminant: *value,
                        },
                    );
                }
                next
            }
            Lir::LoadPtr { dst, .. } | Lir::ReadOut { dst, .. } => self.forget_write(Slot(dst)),
            Lir::Scope { .. } => self.clone(),
            _ => destination(row).map_or_else(Self::default, |dst| self.forget_write(Slot(dst))),
        }
    }

    fn entails(&self, ranges: &Facts, required: &Self) -> bool {
        self.entails_with(ranges, &Facts::new(), required)
    }

    fn entails_with(&self, ranges: &Facts, extra: &Facts, required: &Self) -> bool {
        required
            .guards
            .iter()
            .all(|g| self.entails_guard(ranges, *g) || supports(extra, g.payload, g.kind))
            && required.values.iter().all(|v| self.values.contains(v))
            && required.tests.iter().all(|t| self.tests.contains(t))
    }

    fn entails_guard(&self, ranges: &Facts, guard: GuardedRange) -> bool {
        self.guards.contains(&guard)
            || supports(ranges, guard.payload, guard.kind)
            || ranges
                .get(&guard.tag)
                .is_some_and(|kind| !fits(*kind, guard.discriminant))
            || self
                .values
                .iter()
                .any(|&(loc, value)| loc == guard.tag && value != guard.discriminant)
    }

    fn payloads(&self, tag: Loc, discriminant: i128) -> impl Iterator<Item = (Loc, Kind)> + '_ {
        self.guards
            .iter()
            .filter(move |g| g.tag == tag && g.discriminant == discriminant)
            .map(|g| (g.payload, g.kind))
    }
}

fn refine(before: &Facts, payloads: impl Iterator<Item = (Loc, Kind)>) -> Facts {
    let mut facts = Facts::new();
    for (payload, kind) in payloads {
        facts.entry(payload).or_insert(kind);
    }
    for (&loc, &kind) in before {
        facts.entry(loc).or_insert(kind);
    }
    facts
}

/// Check the intraprocedural fragment of Lean's `validateVariantProgram`.
/// The caller supplies the initial annotation. Production entry and call
/// checks are separate and cannot assume initial variant facts.
pub fn validate_variant_lean(
    rows: &[Lir],
    labels: &HashMap<Label, usize>,
    annotations: &[Annotation],
    signed: &BTreeSet<usize>,
    states: &[VariantState],
) -> bool {
    rows.iter()
        .enumerate()
        .all(|(pc, row)| variant_check_node(labels, annotations, signed, states, pc, row))
}

fn variant_check_node(
    labels: &HashMap<Label, usize>,
    annotations: &[Annotation],
    signed: &BTreeSet<usize>,
    states: &[VariantState],
    pc: usize,
    row: &Lir,
) -> bool {
    let empty = VariantState::default();
    let at = |pc| states.get(pc).unwrap_or(&empty);
    let edge = |pc, facts: &Facts, state: &VariantState| {
        entails(facts, annotation(annotations, pc)) && state.entails(facts, at(pc))
    };
    let facts = facts_of(annotation(annotations, pc));
    let state = at(pc);
    match *row {
        Lir::BranchZero { cond, target } => {
            let target = labels.get(&target).copied();
            if !supports(&facts, Loc::Slot(cond), Kind::Bool) || target == Some(pc + 1) {
                return false;
            }
            let fall = refine(
                &facts,
                state
                    .tests
                    .iter()
                    .filter(|t| t.condition == cond)
                    .flat_map(|t| state.payloads(t.tag, t.discriminant)),
            );
            edge(pc + 1, &fall, state)
                && target.is_none_or(|taken| {
                    let zero = refine(&facts, state.payloads(Loc::Slot(cond), 0));
                    edge(taken, &zero, state)
                })
        }
        Lir::Jump(label) => labels
            .get(&label)
            .is_none_or(|&target| edge(target, &facts, state)),
        Lir::Label(_) => edge(pc + 1, &facts, state),
        Lir::Const { dst, word } => {
            let signed = signed.contains(&pc);
            let after = annotation(annotations, pc + 1);
            check_const(&facts, dst, constant_value(word, signed), after)
                && state.transfer(row, signed).entails_with(
                    &transfer(&facts, row, signed),
                    &facts_of(after),
                    at(pc + 1),
                )
        }
        Lir::Return => true,
        Lir::Trap(_) => check_row(&facts, row),
        _ => {
            let signed = signed.contains(&pc);
            check_row(&facts, row)
                && edge(
                    pc + 1,
                    &transfer(&facts, row, signed),
                    &state.transfer(row, signed),
                )
        }
    }
}

/// The label resolver of one function: each `Label` row's label to its row.
pub fn labels_of(rows: &[Lir]) -> HashMap<Label, usize> {
    let mut labels = HashMap::new();
    for (pc, row) in rows.iter().enumerate() {
        if let Lir::Label(l) = row {
            labels.entry(*l).or_insert(pc);
        }
    }
    labels
}

// ---------------------------------------------------------------------------
// Trap scopes (milestone 7).

/// The handler labels each row can jump to when it fails, under the trap
/// scope in effect (the last `Scope` row before it in emission order, across
/// functions, as the assembler applies `M::Scope`; `CodegenFailScope.scopeAt`).
/// A caught failure jumps with the store the row started from
/// (`abort_preserves_memory`), so the row's own facts must establish the
/// handler's annotation. Program-wide exits are aborts, not edges.
pub fn caught_targets(program: &[(String, Vec<Lir>)]) -> Vec<Vec<Vec<Label>>> {
    use super::machine::TrapKind;
    let (ovf_exit, div0_exit) = (TrapKind::Overflow.label(), TrapKind::DivisionByZero.label());
    let mut scope = (ovf_exit, div0_exit);
    let mut out = vec![];
    for (_, rows) in program {
        let mut per_row = vec![];
        for row in rows {
            let (ovf, div0) = scope;
            let ovf = (ovf != ovf_exit).then_some(ovf);
            let div0 = (div0 != div0_exit).then_some(div0);
            let (may_overflow, may_divide_by_zero) = row.catchable_traps();
            let targets = ovf
                .filter(|_| may_overflow)
                .into_iter()
                .chain(div0.filter(|_| may_divide_by_zero))
                .collect();
            per_row.push(targets);
            if let Lir::Scope { ovf, div0 } = *row {
                scope = (ovf, div0);
            }
        }
        out.push(per_row);
    }
    out
}

// ---------------------------------------------------------------------------
// The production validator.

fn in_to_out(annotation: &[(Loc, Kind)]) -> Annotation {
    annotation
        .iter()
        .filter_map(|(l, k)| match l {
            Loc::In(i) => Some((Loc::Out(*i), *k)),
            _ => None,
        })
        .collect()
}

fn only_in(annotation: &[(Loc, Kind)]) -> bool {
    annotation.iter().all(|(l, _)| matches!(l, Loc::In(_)))
}

fn incoming_guard(guard: &GuardedRange) -> bool {
    matches!((guard.tag, guard.payload), (Loc::In(_), Loc::In(_)))
}

fn outgoing_guard(guard: GuardedRange) -> Option<GuardedRange> {
    let (Loc::In(tag), Loc::In(payload)) = (guard.tag, guard.payload) else {
        return None;
    };
    Some(GuardedRange {
        tag: Loc::Out(tag),
        payload: Loc::Out(payload),
        ..guard
    })
}

/// Validate the certificate in `Artifact::lir` order, program entry first.
/// A callee can require guards over incoming words and publish guards over
/// result words. Functions with no guarded row annotations use range-only
/// checks for ordinary rows.
pub fn validate(
    program: &[(String, Vec<Lir>)],
    certificate: &Certificate,
) -> Result<(), Rejection> {
    let variants = &certificate.variants;
    let reject = |f: usize, row: usize, reason: String| Rejection {
        function: program.get(f).map(|(n, _)| n.clone()).unwrap_or_default(),
        row,
        reason,
    };
    if certificate.functions.len() != program.len() {
        return Err(reject(0, 0, "one function certificate per function".into()));
    }
    if !variants.is_empty() && variants.len() != program.len() {
        return Err(reject(0, 0, "one guarded certificate per function".into()));
    }
    let mut entries = HashMap::new();
    let mut all_labels = HashSet::new();
    let mut has_return = Vec::with_capacity(program.len());
    for (f, (_, rows)) in program.iter().enumerate() {
        has_return.push(rows.iter().any(|row| matches!(row, Lir::Return)));
        match rows.first() {
            Some(Lir::Label(l)) => {
                entries.insert(*l, f);
            }
            _ => return Err(reject(f, 0, "row 0 is not the entry label".into())),
        }
        for (pc, row) in rows.iter().enumerate() {
            if let Lir::Label(l) = row
                && !all_labels.insert(*l)
            {
                return Err(reject(f, pc, format!("label {l} is defined twice")));
            }
        }
    }
    // Every shape first: a call reads its callee's entry annotation.
    for (f, ((_, rows), cert)) in program.iter().zip(&certificate.functions).enumerate() {
        if cert.annotations.len() != rows.len() {
            return Err(reject(f, 0, "one annotation per row".into()));
        }
    }
    for (f, guarded) in variants.iter().enumerate() {
        if !guarded.post.iter().all(incoming_guard) {
            return Err(reject(
                f,
                0,
                "a guarded exit summary names a non-incoming word".into(),
            ));
        }
    }
    let caught = caught_targets(program);
    let empty = VariantState::default();
    let no_variants = GuardedFunctionCertificate::default();
    for (f, ((_, rows), cert)) in program.iter().zip(&certificate.functions).enumerate() {
        let annotations = &cert.annotations;
        let guarded = variants.get(f).unwrap_or(&no_variants);
        let states = &guarded.states;
        if states.len() > rows.len() {
            return Err(reject(
                f,
                0,
                "guarded state past the end of the function".into(),
            ));
        }
        let at = |pc| states.get(pc).unwrap_or(&empty);
        let entry_state = at(0);
        if (f == 0 && entry_state != &empty)
            || !entry_state.values.is_empty()
            || !entry_state.tests.is_empty()
            || !entry_state.guards.iter().all(incoming_guard)
        {
            return Err(reject(
                f,
                0,
                "the function entry assumes guarded facts".into(),
            ));
        }
        if states
            .iter()
            .flat_map(|state| &state.guards)
            .chain(&guarded.post)
            .any(|guard| !lean_kind(guard.kind))
        {
            return Err(reject(f, 0, "a guarded annotation names f64".into()));
        }
        if let Some(pc) = cert
            .signed_constants
            .iter()
            .find(|pc| !matches!(rows.get(**pc), Some(Lir::Const { .. })))
        {
            return Err(reject(
                f,
                *pc,
                "signed constant on a non-constant row".into(),
            ));
        }
        if annotations
            .iter()
            .chain(std::iter::once(&cert.post))
            .flatten()
            .any(|(_, k)| !lean_kind(*k))
        {
            return Err(reject(f, 0, "an annotation names f64".into()));
        }
        if !only_in(&annotations[0]) || !only_in(&cert.post) {
            return Err(reject(f, 0, "a summary names a non-incoming word".into()));
        }
        if f == 0 && !annotations[0].is_empty() {
            return Err(reject(f, 0, "the program entry has a precondition".into()));
        }
        let labels = labels_of(rows);
        let Some(Lir::Label(entry)) = rows.first() else {
            unreachable!()
        };
        for (pc, row) in rows.iter().enumerate() {
            match *row {
                Lir::Enter { .. } if pc != 1 => {
                    return Err(reject(f, pc, "Enter outside the prologue".into()));
                }
                _ if pc == 1 && !matches!(row, Lir::Enter { .. }) => {
                    return Err(reject(f, pc, "row 1 is not Enter".into()));
                }
                Lir::Jump(l) | Lir::BranchZero { target: l, .. }
                    if l == *entry || !labels.contains_key(&l) =>
                {
                    return Err(reject(f, pc, format!("jump to label {l} outside the body")));
                }
                _ => {}
            }
            let facts = || facts_of(annotation(annotations, pc));
            let next = annotation(annotations, pc + 1);
            for t in &caught[f][pc] {
                match labels.get(t) {
                    Some(target) if t != entry => {
                        let before = facts();
                        if !entails(&before, annotation(annotations, *target))
                            || !at(pc).entails(&before, at(*target))
                        {
                            return Err(reject(
                                f,
                                pc,
                                format!("the handler at label {t} is not established"),
                            ));
                        }
                    }
                    _ => {
                        return Err(reject(
                            f,
                            pc,
                            format!("trap scope label {t} outside the body"),
                        ));
                    }
                }
            }
            let accepted = match *row {
                Lir::Enter { .. } => {
                    let mut facts = facts();
                    facts.retain(|l, _| matches!(l, Loc::In(_)));
                    let guards = at(pc)
                        .guards
                        .iter()
                        .filter(|g| incoming_guard(g))
                        .copied()
                        .collect();
                    let preserved = VariantState {
                        guards,
                        ..VariantState::default()
                    };
                    entails(&facts, next) && preserved.entails(&facts, at(pc + 1))
                }
                Lir::Call { callee } => {
                    let Some(&g) = entries.get(&callee) else {
                        return Err(reject(f, pc, format!("call to non-entry label {callee}")));
                    };
                    let callee = &certificate.functions[g];
                    let mut facts = facts();
                    if !entails(&facts, &in_to_out(&callee.annotations[0])) {
                        return Err(reject(
                            f,
                            pc,
                            format!("arguments do not establish the entry of '{}'", program[g].0),
                        ));
                    }
                    let callee_guards = variants.get(g).unwrap_or(&no_variants);
                    if let Some(entry_state) = callee_guards.states.first()
                        && !entry_state.guards.iter().all(|guard| {
                            outgoing_guard(*guard)
                                .is_some_and(|mapped| at(pc).entails_guard(&facts, mapped))
                        })
                    {
                        return Err(reject(
                            f,
                            pc,
                            format!(
                                "arguments do not establish the guarded entry of '{}'",
                                program[g].0
                            ),
                        ));
                    }
                    if has_return[g] {
                        facts.retain(|l, _| !matches!(l, Loc::Out(_)));
                        for (l, k) in facts_of(&in_to_out(&callee.post)) {
                            facts.insert(l, k);
                        }
                        let returned = VariantState {
                            guards: callee_guards
                                .post
                                .iter()
                                .copied()
                                .filter_map(outgoing_guard)
                                .collect(),
                            ..VariantState::default()
                        };
                        entails(&facts, next) && returned.entails(&facts, at(pc + 1))
                    } else {
                        true
                    }
                }
                Lir::Return => {
                    let facts = facts();
                    entails(&facts, &cert.post)
                        && guarded
                            .post
                            .iter()
                            .all(|g| at(pc).entails_guard(&facts, *g))
                }
                _ if !states.is_empty() => variant_check_node(
                    &labels,
                    annotations,
                    &cert.signed_constants,
                    states,
                    pc,
                    row,
                ),
                _ => lean_check_node(&labels, annotations, &cert.signed_constants, pc, row),
            };
            if !accepted {
                return Err(reject(f, pc, format!("{row:?} is not established")));
            }
        }
        if !matches!(rows.last(), Some(Lir::Return | Lir::Trap(_) | Lir::Jump(_))) {
            return Err(reject(
                f,
                rows.len() - 1,
                "fallthrough leaves the function body".into(),
            ));
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// The generator (untrusted: everything it produces is validated).

/// A `Const` row: (function, row).
type ConstId = (usize, usize);

/// Abstract state: Lean facts plus, per location, the unsigned large
/// constants it may hold (so a use at `i64` can flip their reading).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct State {
    facts: Facts,
    origins: BTreeMap<Loc, BTreeSet<ConstId>>,
    variant: VariantState,
}

/// The narrowest Lean kind containing both ranges.
fn join_kind(a: Kind, b: Kind) -> Option<Kind> {
    let (l, h) = (lo(a).min(lo(b)), hi(a).max(hi(b)));
    [Kind::Bool, Kind::U8, Kind::U32, Kind::U64, Kind::I64]
        .into_iter()
        .find(|k| lo(*k) <= l && h <= hi(*k))
}

impl State {
    fn join(&self, other: &State) -> State {
        let mut facts = Facts::new();
        for (l, a) in &self.facts {
            if let Some(b) = other.facts.get(l)
                && let Some(k) = join_kind(*a, *b)
            {
                facts.insert(*l, k);
            }
        }
        let mut origins = self.origins.clone();
        for (l, o) in &other.origins {
            origins.entry(*l).or_default().extend(o.iter().copied());
        }
        let mut variant = VariantState::default();
        // Keep established conditional facts even when this particular join
        // also establishes an unconditional payload range.
        let inferred = self
            .inferred_guards()
            .chain(other.inferred_guards())
            .filter(|guard| !supports(&facts, guard.payload, guard.kind));
        for guard in self
            .variant
            .guards
            .iter()
            .chain(&other.variant.guards)
            .copied()
            .chain(inferred)
        {
            if self.variant.entails_guard(&self.facts, guard)
                && other.variant.entails_guard(&other.facts, guard)
                && !variant.guards.contains(&guard)
            {
                variant.guards.push(guard);
            }
        }
        variant.guards.sort_by_key(guard_order);
        variant.values = self
            .variant
            .values
            .iter()
            .copied()
            .filter(|value| other.variant.values.contains(value))
            .collect();
        variant.tests = self
            .variant
            .tests
            .iter()
            .copied()
            .filter(|test| other.variant.tests.contains(test))
            .collect();
        State {
            facts,
            origins,
            variant,
        }
    }

    fn inferred_guards(&self) -> impl Iterator<Item = GuardedRange> + '_ {
        self.variant.values.iter().flat_map(|&(tag, discriminant)| {
            self.facts.iter().filter_map(move |(&payload, &kind)| {
                (tag != payload).then_some(GuardedRange {
                    tag,
                    discriminant,
                    payload,
                    kind,
                })
            })
        })
    }

    /// Carry the exact return discriminants as guards over the typed payloads.
    fn return_guards(&self) -> Vec<GuardedRange> {
        let mut guards = self.variant.guards.clone();
        guards.extend(self.inferred_guards());
        guards.sort_by_key(guard_order);
        guards.dedup();
        guards
    }

    fn copy(&mut self, dst: Loc, src: Loc) {
        let kind = self.facts.get(&src).copied();
        put(&mut self.facts, dst, kind);
        match self.origins.get(&src).cloned() {
            Some(o) => {
                self.origins.insert(dst, o);
            }
            None => {
                self.origins.remove(&dst);
            }
        }
    }

    fn set(&mut self, dst: Loc, kind: Option<Kind>) {
        put(&mut self.facts, dst, kind);
        self.origins.remove(&dst);
    }

    fn retain(&mut self, keep: impl Fn(&Loc) -> bool) {
        self.facts.retain(|l, _| keep(l));
        self.origins.retain(|l, _| keep(l));
        self.variant
            .guards
            .retain(|g| keep(&g.tag) && keep(&g.payload));
        self.variant.values.retain(|(loc, _)| keep(loc));
        self.variant
            .tests
            .retain(|t| keep(&Loc::Slot(t.condition)) && keep(&t.tag));
    }

    /// The `In` part, renamed to `Out` (or back).
    fn rename(&self, from: fn(&Loc) -> Option<Loc>) -> State {
        State {
            facts: self
                .facts
                .iter()
                .filter_map(|(l, k)| from(l).map(|l| (l, *k)))
                .collect(),
            origins: self
                .origins
                .iter()
                .filter_map(|(l, o)| from(l).map(|l| (l, o.clone())))
                .collect(),
            variant: VariantState {
                guards: self
                    .variant
                    .guards
                    .iter()
                    .filter_map(|g| {
                        Some(GuardedRange {
                            tag: from(&g.tag)?,
                            payload: from(&g.payload)?,
                            ..*g
                        })
                    })
                    .collect(),
                values: self
                    .variant
                    .values
                    .iter()
                    .filter_map(|(loc, value)| Some((from(loc)?, *value)))
                    .collect(),
                tests: vec![],
            },
        }
    }
}

fn guard_order(g: &GuardedRange) -> (Loc, i128, Loc, i128, Kind) {
    (
        g.tag,
        g.discriminant,
        g.payload,
        hi(g.kind) - lo(g.kind),
        g.kind,
    )
}

fn out_as_in(l: &Loc) -> Option<Loc> {
    match l {
        Loc::Out(i) => Some(Loc::In(*i)),
        _ => None,
    }
}

fn in_as_out(l: &Loc) -> Option<Loc> {
    match l {
        Loc::In(i) => Some(Loc::Out(*i)),
        _ => None,
    }
}

fn join_into(slot: &mut Option<State>, state: &State) -> bool {
    let joined = match slot {
        None => state.clone(),
        Some(old) => old.join(state),
    };
    if slot.as_ref() == Some(&joined) {
        false
    } else {
        *slot = Some(joined);
        true
    }
}

/// The operands a row requires, as Lean `checkRow` checks them.
fn required(row: &Lir) -> Vec<(Loc, Kind)> {
    use Loc::Slot;
    match *row {
        Lir::Arith { kind, a, b, .. }
        | Lir::Wrapping { kind, a, b, .. }
        | Lir::Bitwise { kind, a, b, .. }
        | Lir::Compare { kind, a, b, .. } => vec![(Slot(a), kind), (Slot(b), kind)],
        Lir::Neg { kind, a, .. } => vec![(Slot(a), kind)],
        Lir::Not { a, .. } => vec![(Slot(a), Kind::Bool)],
        Lir::BranchZero { cond, .. } => vec![(Slot(cond), Kind::Bool)],
        _ => vec![],
    }
}

struct Summaries {
    pre: Vec<Option<State>>,
    post: Vec<Option<State>>,
}

/// The locations whose facts row `pc` or a later row can still need
/// (backward liveness over the certificate's edges). Annotations keep only
/// these, so they stay proportional to the live values rather than to every
/// temporary the function ever wrote. `In` and `Out` words are few and stay
/// live across `Return` and `Call` (the summaries read them).
fn live_locations(rows: &[Lir], caught: &[Vec<Label>]) -> Vec<BTreeSet<Loc>> {
    let labels = labels_of(rows);
    let mut ins = BTreeSet::new();
    let mut outs = BTreeSet::new();
    for row in rows {
        match *row {
            Lir::LoadIn { index, .. } | Lir::StoreIn { index, .. } => {
                ins.insert(Loc::In(index));
            }
            Lir::LoadOut { index, .. }
            | Lir::ReadOut { index, .. }
            | Lir::StoreOut { index, .. } => {
                outs.insert(Loc::Out(index));
            }
            _ => {}
        }
    }
    let successors = |pc: usize| -> Vec<usize> {
        let next = (pc + 1 < rows.len()).then_some(pc + 1);
        match rows[pc] {
            Lir::Jump(l) => labels.get(&l).copied().into_iter().collect(),
            Lir::BranchZero { target, .. } => labels
                .get(&target)
                .copied()
                .into_iter()
                .chain(next)
                .collect(),
            Lir::Return | Lir::Trap(_) => vec![],
            _ => next.into_iter().collect(),
        }
    };
    let mut live: Vec<BTreeSet<Loc>> = vec![BTreeSet::new(); rows.len()];
    loop {
        let mut changed = false;
        for pc in (0..rows.len()).rev() {
            let mut after = BTreeSet::new();
            for s in successors(pc) {
                after.extend(live[s].iter().copied());
            }
            let copy = |dst: Loc, src: Loc, after: &mut BTreeSet<Loc>| {
                if after.remove(&dst) {
                    after.insert(src);
                }
            };
            match rows[pc] {
                Lir::Move { dst, src } => copy(Loc::Slot(dst), Loc::Slot(src), &mut after),
                Lir::StoreOut { index, src } => copy(Loc::Out(index), Loc::Slot(src), &mut after),
                Lir::LoadOut { dst, index } => copy(Loc::Slot(dst), Loc::Out(index), &mut after),
                Lir::LoadIn { dst, index } => copy(Loc::Slot(dst), Loc::In(index), &mut after),
                Lir::StoreIn { index, src } => copy(Loc::In(index), Loc::Slot(src), &mut after),
                Lir::Return => after.extend(ins.iter().copied()),
                Lir::Call { .. } => {
                    after.retain(|l| !matches!(l, Loc::Out(_)));
                    after.extend(outs.iter().copied());
                }
                Lir::Enter { .. } => after.retain(|l| matches!(l, Loc::In(_))),
                ref row => {
                    if let Lir::Const { dst, .. } = row {
                        after.remove(&Loc::Slot(*dst));
                    }
                    if let Some(dst) = destination(row) {
                        after.remove(&Loc::Slot(dst));
                    }
                    for (l, _) in required(row) {
                        after.insert(l);
                    }
                }
            }
            // A caught failure carries the row's incoming facts.
            for t in &caught[pc] {
                if let Some(target) = labels.get(t) {
                    after.extend(live[*target].iter().copied());
                }
            }
            if after != live[pc] {
                live[pc] = after;
                changed = true;
            }
        }
        if !changed {
            return live;
        }
    }
}

/// Analyse function `f` under the current summaries; returns the state
/// before each row, and updates the callees' entry and this exit summary.
/// What [`analyse`] needs about the whole program.
struct Program<'a> {
    functions: &'a [(String, Vec<Lir>)],
    entries: HashMap<Label, usize>,
    lives: Vec<Vec<BTreeSet<Loc>>>,
    caught: Vec<Vec<Vec<Label>>>,
    guarded: bool,
    guard_plan: &'a [GuardedFunctionCertificate],
}

fn analyse(
    whole: &Program<'_>,
    signed: &BTreeSet<ConstId>,
    f: usize,
    summaries: &mut Summaries,
    flips: &mut BTreeSet<ConstId>,
) -> (Vec<Option<State>>, bool) {
    let (entries, lives, caught) = (&whole.entries, &whole.lives, &whole.caught);
    let rows = &whole.functions[f].1;
    let labels = labels_of(rows);
    let live = &lives[f];
    let written: BTreeSet<Loc> = rows
        .iter()
        .filter_map(|r| match *r {
            Lir::StoreIn { index, .. } => Some(Loc::In(index)),
            _ => None,
        })
        .collect();
    let mut states: Vec<Option<State>> = vec![None; rows.len()];
    let mut changed = false;
    let Some(pre) = summaries.pre[f].clone() else {
        return (states, false);
    };
    if rows.is_empty() {
        return (states, false);
    }
    let mut pre = pre;
    if whole.guarded {
        pre.variant.values.clear();
        pre.variant.tests.clear();
    } else {
        pre.retain(|l| live[0].contains(l));
    }
    states[0] = Some(pre);
    let mut work = vec![0usize];
    let mut queued = vec![false; rows.len()];
    queued[0] = true;
    // Rows the entry does not reach (handler stubs no failure is routed
    // to, continuations of calls that never return) are still checked, so
    // they are analysed from the exit summary once the reachable part is
    // done. Their `Return`s and calls do not feed the summaries.
    let mut seeded = false;
    loop {
        while let Some(pc) = work.pop() {
            queued[pc] = false;
            let mut state = states[pc].clone().expect("queued rows have a state");
            let row = &rows[pc];
            for (l, k) in required(row) {
                if k == Kind::I64 && !supports(&state.facts, l, k) {
                    flips.extend(state.origins.get(&l).into_iter().flatten().copied());
                }
            }
            let mut successors: Vec<(usize, State)> = caught[f][pc]
                .iter()
                .filter_map(|t| labels.get(t).map(|target| (*target, state.clone())))
                .collect();
            if whole.guarded
                && whole.guard_plan.is_empty()
                && !matches!(
                    row,
                    Lir::Jump(_)
                        | Lir::BranchZero { .. }
                        | Lir::Label(_)
                        | Lir::Enter { .. }
                        | Lir::Call { .. }
                        | Lir::Return
                        | Lir::Trap(_)
                )
            {
                let negative = matches!(row, Lir::Const { word, .. } if *word >= SIGN_BIT)
                    && signed.contains(&(f, pc));
                state.variant = state.variant.transfer(row, negative);
            }
            match *row {
                Lir::Jump(l) => {
                    if let Some(t) = labels.get(&l) {
                        successors.push((*t, state));
                    }
                }
                Lir::BranchZero { cond, target } => {
                    if let Some(t) = labels.get(&target) {
                        let mut taken = state.clone();
                        if *t != pc + 1
                            && let Some(guarded) =
                                whole.guard_plan.get(f).and_then(|f| f.states.get(pc))
                        {
                            taken.facts =
                                refine(&state.facts, guarded.payloads(Loc::Slot(cond), 0));
                            state.facts = refine(
                                &state.facts,
                                guarded
                                    .tests
                                    .iter()
                                    .filter(|t| t.condition == cond)
                                    .flat_map(|t| guarded.payloads(t.tag, t.discriminant)),
                            );
                        }
                        successors.push((*t, taken));
                    }
                    successors.push((pc + 1, state));
                }
                Lir::Trap(_) => {}
                Lir::Return => {
                    if !seeded {
                        // Only the words this function writes back (results,
                        // `inout` parameters) are its callers' business.
                        let mut exit = state.rename(|l| matches!(l, Loc::In(_)).then_some(*l));
                        exit.retain(|l| written.contains(l));
                        changed |= join_into(&mut summaries.post[f], &exit);
                    }
                }
                Lir::Enter { .. } => {
                    state.retain(|l| matches!(l, Loc::In(_)));
                    state.variant.values.clear();
                    state.variant.tests.clear();
                    successors.push((pc + 1, state));
                }
                Lir::Call { callee } => {
                    if let Some(&g) = entries.get(&callee) {
                        if !seeded {
                            changed |= join_into(&mut summaries.pre[g], &state.rename(out_as_in));
                        }
                        if let Some(post) = &summaries.post[g] {
                            state.retain(|l| !matches!(l, Loc::Out(_)));
                            let results = post.rename(in_as_out);
                            let guards = results.return_guards();
                            state.facts.extend(results.facts);
                            state.origins.extend(results.origins);
                            state.variant = VariantState {
                                guards,
                                ..VariantState::default()
                            };
                            successors.push((pc + 1, state));
                        }
                    }
                }
                Lir::Const { dst, word } => {
                    // A flagged constant is read as an `i64` (wrapping words at
                    // or above 2^63); the others get `constantKind` and remember
                    // their row if an `i64` use could need the flag.
                    let flagged = signed.contains(&(f, pc));
                    let value = constant_value(word, flagged && word >= SIGN_BIT);
                    let kind = if flagged && fits(Kind::I64, value) {
                        Some(Kind::I64)
                    } else {
                        constant_kind(value)
                    };
                    state.set(Loc::Slot(dst), kind);
                    if !flagged && word > u32::MAX as u64 {
                        state
                            .origins
                            .insert(Loc::Slot(dst), BTreeSet::from([(f, pc)]));
                    }
                    successors.push((pc + 1, state));
                }
                Lir::Move { dst, src } => {
                    state.copy(Loc::Slot(dst), Loc::Slot(src));
                    successors.push((pc + 1, state));
                }
                Lir::StoreOut { index, src } => {
                    state.copy(Loc::Out(index), Loc::Slot(src));
                    successors.push((pc + 1, state));
                }
                Lir::LoadOut { dst, index } => {
                    state.copy(Loc::Slot(dst), Loc::Out(index));
                    successors.push((pc + 1, state));
                }
                Lir::LoadIn { dst, index } => {
                    state.copy(Loc::Slot(dst), Loc::In(index));
                    successors.push((pc + 1, state));
                }
                Lir::StoreIn { index, src } => {
                    state.copy(Loc::In(index), Loc::Slot(src));
                    successors.push((pc + 1, state));
                }
                _ => {
                    let facts = transfer(&state.facts, row, false);
                    let mut next = State {
                        facts,
                        origins: state.origins,
                        variant: state.variant,
                    };
                    if let Some(dst) = destination(row) {
                        next.origins.remove(&Loc::Slot(dst));
                    }
                    successors.push((pc + 1, next));
                }
            }
            for (target, mut s) in successors {
                if target >= rows.len() {
                    continue;
                }
                if !whole.guarded {
                    s.retain(|l| live[target].contains(l));
                }
                if join_into(&mut states[target], &s) && !queued[target] {
                    queued[target] = true;
                    work.push(target);
                }
            }
        }
        match states.iter().position(Option::is_none) {
            Some(pc) => {
                seeded = true;
                // The continuation of a call whose callee never returns
                // (no exit summary) is still checked against the call's
                // facts when the callee has `Return` rows, so it starts from
                // them. Any other such row has no incoming edge and may
                // assume the exit summary its `Return`s are checked against.
                let at_call = pc.checked_sub(1).and_then(|call| match &rows[call] {
                    Lir::Call { callee }
                        if entries
                            .get(callee)
                            .is_some_and(|&g| whole.functions[g].1.contains(&Lir::Return)) =>
                    {
                        states[call].clone()
                    }
                    _ => None,
                });
                let mut seed = match at_call {
                    Some(mut state) => {
                        state.retain(|l| !matches!(l, Loc::Out(_)));
                        state.variant = VariantState::default();
                        state
                    }
                    None => summaries.post[f].clone().unwrap_or_default(),
                };
                seed.origins.clear();
                states[pc] = Some(seed);
                queued[pc] = true;
                work.push(pc);
            }
            None => break,
        }
    }
    (states, changed)
}

fn destination(row: &Lir) -> Option<u32> {
    match *row {
        Lir::Arith { dst, .. }
        | Lir::Wrapping { dst, .. }
        | Lir::Bitwise { dst, .. }
        | Lir::Neg { dst, .. }
        | Lir::Not { dst, .. }
        | Lir::Compare { dst, .. }
        | Lir::FArith { dst, .. }
        | Lir::FNeg { dst, .. }
        | Lir::FCompare { dst, .. }
        | Lir::ReadOut { dst, .. }
        | Lir::LoadPtr { dst, .. } => Some(dst),
        _ => None,
    }
}

fn to_annotation(state: Option<&State>) -> Annotation {
    state
        .map(|s| s.facts.iter().map(|(l, k)| (*l, *k)).collect())
        .unwrap_or_default()
}

/// Compute a certificate for `program` (function 0 is the program entry).
/// Rows the analysis never reaches get empty annotations.
pub fn generate(program: &[(String, Vec<Lir>)]) -> Certificate {
    generate_with_mode(program, false, &[])
}

fn generate_with_mode(
    program: &[(String, Vec<Lir>)],
    guarded: bool,
    guard_plan: &[GuardedFunctionCertificate],
) -> Certificate {
    let mut entries = HashMap::new();
    for (f, (_, rows)) in program.iter().enumerate() {
        if let Some(Lir::Label(l)) = rows.first() {
            entries.entry(*l).or_insert(f);
        }
    }
    let caught = caught_targets(program);
    let lives: Vec<_> = program
        .iter()
        .zip(&caught)
        .map(|((_, rows), caught)| live_locations(rows, caught))
        .collect();
    let whole = Program {
        functions: program,
        entries,
        lives,
        caught,
        guarded,
        guard_plan,
    };
    let mut signed = BTreeSet::new();
    loop {
        let mut summaries = Summaries {
            pre: vec![None; program.len()],
            post: vec![None; program.len()],
        };
        if !program.is_empty() {
            summaries.pre[0] = Some(State::default());
        }
        let mut flips = BTreeSet::new();
        let states = loop {
            let mut changed = false;
            let mut states = vec![];
            flips.clear();
            for f in 0..program.len() {
                let (s, c) = analyse(&whole, &signed, f, &mut summaries, &mut flips);
                changed |= c;
                states.push(s);
            }
            if !changed {
                break states;
            }
        };
        let new: Vec<_> = flips.difference(&signed).copied().collect();
        if new.is_empty() {
            return Certificate {
                functions: states
                    .iter()
                    .enumerate()
                    .map(|(f, s)| {
                        let mut annotations: Vec<Annotation> =
                            s.iter().map(|s| to_annotation(s.as_ref())).collect();
                        // The program entry needs nothing; summaries are `In` only.
                        if let Some(first) = annotations.first_mut() {
                            first.retain(|(l, _)| matches!(l, Loc::In(_)));
                        }
                        FunctionCertificate {
                            annotations,
                            post: to_annotation(summaries.post[f].as_ref()),
                            signed_constants: signed
                                .iter()
                                .filter(|(g, pc)| {
                                    *g == f
                                        && matches!(
                                            program[f].1[*pc],
                                            Lir::Const { word, .. } if word >= SIGN_BIT
                                        )
                                })
                                .map(|(_, pc)| *pc)
                                .collect(),
                        }
                    })
                    .collect(),
                variants: if guarded {
                    states
                        .iter()
                        .enumerate()
                        .map(|(f, rows)| GuardedFunctionCertificate {
                            states: rows
                                .iter()
                                .map(|state| {
                                    state
                                        .as_ref()
                                        .map(|s| s.variant.clone())
                                        .unwrap_or_default()
                                })
                                .collect(),
                            post: summaries.post[f]
                                .as_ref()
                                .map(State::return_guards)
                                .unwrap_or_default(),
                        })
                        .collect()
                } else {
                    vec![]
                },
            };
        }
        signed.extend(new);
    }
}
