import CodegenValidation
import CodegenControlFlow

/-!
Finite certificates for the abstract control-flow selection model. Each row
has a finite list of range facts. The executable validator checks operands and
both branch successors, including back edges, using the proved transfer
function. Accepted intraprocedural certificates establish the operational
invariant. The frame checker establishes the operand premise at each checked
row and validates the facts carried through call entry and return. The frame
model uses abstract words and row indices.
-/
namespace Vesper.CodegenFlowValidation
open Vesper.VerifiedCodegen
open Vesper.CodegenValidation
open Vesper.CodegenControlFlow

abbrev Annotation := List (Loc × Kind)
abbrev Certificate := List Annotation

def annotation (certificate : Certificate) (pc : Nat) : Annotation :=
  certificate[pc]?.getD []

def factsOf (annotation : Annotation) (other : Loc) : Option Kind :=
  annotation.foldr (fun (location, kind) fallback =>
    if other = location then some kind else fallback) none

def HoldsAnnotation (facts : Annotation) (store : Store) : Prop :=
  ∀ location kind, (location, kind) ∈ facts → InRange kind (store location)

def entails (facts : Facts) (required : Annotation) : Bool :=
  required.all fun (location, kind) => supports facts location kind

def checkJump (labels : Labels) (certificate : Certificate) (facts : Facts) (label : Nat) : Bool :=
  match labels label with
  | none => true
  | some target => entails facts (annotation certificate target)

/-- A constant may give its destination any kind that contains the value
(`constantKind` picks one kind, and no single kind covers both `u64` and
`i64` uses of a value in `[2^32, 2^63)`). Every other fact must already hold. -/
def checkConst (facts : Facts) (d : Nat) (value : Int) (next : Annotation) : Bool :=
  next.all fun (location, kind) => if location = .slot d then fits kind value else supports facts location kind

def checkNode (labels : Labels) (certificate : Certificate) (pc : Nat) (row : Lir) : Bool :=
  let facts := factsOf (annotation certificate pc)
  match row with
  | .const d value => checkConst facts d value (annotation certificate (pc + 1))
  -- An abort has no successor, so it constrains no annotation.
  | .trap failure => checkRow facts (.trap failure)
  | .branchZero slot label => supports facts (.slot slot) .bool &&
      entails facts (annotation certificate (pc + 1)) && checkJump labels certificate facts label
  | .jump label => checkJump labels certificate facts label
  | .label _ => entails facts (annotation certificate (pc + 1))
  | .ret => true
  | _ => checkRow facts row && entails (transfer facts row) (annotation certificate (pc + 1))

def validateFrom (labels : Labels) (certificate : Certificate) (pc : Nat) (rows : List Lir) : Bool :=
  rows.foldr (fun row checkRest index =>
    checkNode labels certificate index row && checkRest (index + 1)) (fun _ => true) pc

private theorem validateFrom_cons (labels : Labels) (certificate : Certificate) (pc : Nat)
    (row : Lir) (rest : List Lir) : validateFrom labels certificate pc (row :: rest) =
      (checkNode labels certificate pc row && validateFrom labels certificate (pc + 1) rest) := rfl

def validateProgram (rows : List Lir) (labels : Labels) (certificate : Certificate) : Bool :=
  validateFrom labels certificate 0 rows

def program (rows : List Lir) (labels : Labels) : Program :=
  ⟨fun pc => rows[pc]?, labels⟩

theorem annotation_holds {facts : Annotation} {store : Store} (holds : HoldsAnnotation facts store) :
    Holds (factsOf facts) store := by
  induction facts with
  | nil => intro location kind impossible; cases impossible
  | cons head rest ih =>
    obtain ⟨location, kind⟩ := head
    intro other k known
    simp only [factsOf, List.foldr_cons] at known
    split at known
    · rename_i same
      subst other
      cases known
      exact holds location kind (by simp)
    · exact ih (fun l k mem => holds l k (by simp [mem])) other k known

theorem entailment_sound {facts : Facts} {required : Annotation} {store : Store}
    (accepted : entails facts required = true) (holds : Holds facts store) :
    HoldsAnnotation required store := by
  intro location kind member
  simp only [entails, List.all_eq_true] at accepted
  exact supports_sound holds (accepted (location, kind) member)

theorem lookup_checked {labels : Labels} {certificate : Certificate} {rows : List Lir}
    {offset index : Nat} (accepted : validateFrom labels certificate offset rows = true)
    {row : Lir} (lookup : rows[index]? = some row) :
    checkNode labels certificate (offset + index) row = true := by
  induction rows generalizing offset index with
  | nil => simp at lookup
  | cons head rest ih =>
    obtain ⟨first, tail⟩ : checkNode labels certificate offset head = true ∧
        validateFrom labels certificate (offset + 1) rest = true := by simpa [validateFrom_cons] using accepted
    cases index with
    | zero =>
      simp only [List.getElem?_cons_zero, Option.some.injEq] at lookup
      subst row
      simpa using first
    | succ index =>
      have remaining : rest[index]? = some row := by simpa using lookup
      simpa [Nat.add_assoc, Nat.add_comm, Nat.add_left_comm] using ih tail remaining

theorem node_operands {labels : Labels} {certificate : Certificate} {pc : Nat} {row : Lir}
    {store : Store} (accepted : checkNode labels certificate pc row = true)
    (holds : HoldsAnnotation (annotation certificate pc) store) :
    Supported row ∧ Operands row store := by
  have facts := annotation_holds holds
  cases row <;> simp_all [checkNode, Supported, Operands, checkRow, Typed]
  case arith op k d a b =>
    exact ⟨supports_sound facts accepted.1.1.2, supports_sound facts accepted.1.2⟩
  case wrapping op k d a b =>
    exact ⟨supports_sound facts accepted.1.1.2, supports_sound facts accepted.1.2⟩
  case bitwise op k d a b =>
    exact ⟨supports_sound facts accepted.1.1.2, supports_sound facts accepted.1.2⟩
  case neg k d a => exact supports_sound facts accepted.1.2
  case not d a => exact supports_sound facts accepted.1
  case compare c k d a b =>
    exact ⟨supports_sound facts accepted.1.1, supports_sound facts accepted.1.2⟩
  case branchZero slot label => exact supports_sound facts accepted.1.1
  case trap failure => cases failure <;> simp_all

theorem jump_preserves {labels : Labels} {certificate : Certificate} {facts : Facts}
    {store state : Store} {label next : Nat}
    (accepted : checkJump labels certificate facts label = true) (holds : Holds facts store)
    (result : jump labels label store = .next next state) :
    HoldsAnnotation (annotation certificate next) state := by
  cases target : labels label with
  | none => simp [jump, target] at result
  | some pc =>
    simp only [jump, target, Outcome.next.injEq] at result
    obtain ⟨rfl, rfl⟩ := result
    exact entailment_sound (by simpa [checkJump, target] using accepted) holds

theorem data_node_check (labels : Labels) (certificate : Certificate) (pc : Nat)
    (row : Lir) (data : DataRow row) (notConst : ∀ d value, row ≠ .const d value)
    (notTrap : ∀ failure, row ≠ .trap failure) :
    checkNode labels certificate pc row =
      (checkRow (factsOf (annotation certificate pc)) row &&
        entails (transfer (factsOf (annotation certificate pc)) row) (annotation certificate (pc + 1))) := by
  cases row <;> simp_all [DataRow, checkNode]

theorem data_source_row (labels : Labels) (pc : Nat) (row : Lir) (store : Store)
    (data : DataRow row) : sourceRow labels pc row store = advance pc (lirStep row store) := by
  cases row <;> simp_all [DataRow, sourceRow]

theorem checked_const_holds (check : checkConst facts d value next = true)
    (before : Holds facts store) : HoldsAnnotation next (upd store (.slot d) value) := by
  intro location kind member
  simp only [checkConst, List.all_eq_true] at check
  have one := check (location, kind) member
  by_cases same : location = .slot d
  · subst same
    simp only [↓reduceIte, fits, decide_eq_true_eq] at one
    simpa [upd, InRange] using one
  · simp only [same, ↓reduceIte] at one
    simpa [upd, same] using supports_sound before one

theorem node_preserves {labels : Labels} {certificate : Certificate} {pc next : Nat}
    {row : Lir} {store state : Store} (accepted : checkNode labels certificate pc row = true)
    (holds : HoldsAnnotation (annotation certificate pc) store)
    (result : sourceRow labels pc row store = .next next state) :
    HoldsAnnotation (annotation certificate next) state := by
  have facts := annotation_holds holds
  by_cases isConst : ∃ d value, row = .const d value
  · obtain ⟨d, value, rfl⟩ := isConst
    simp only [sourceRow, advance, lirStep, Outcome.next.injEq] at result
    obtain ⟨rfl, rfl⟩ := result
    have check : checkConst (factsOf (annotation certificate pc)) d value
        (annotation certificate (pc + 1)) = true := by simpa [checkNode] using accepted
    exact checked_const_holds check facts
  have notConst : ∀ d value, row ≠ .const d value := fun d value same => isConst ⟨d, value, same⟩
  by_cases isTrap : ∃ failure, row = .trap failure
  · obtain ⟨failure, rfl⟩ := isTrap
    simp [sourceRow, advance, lirStep] at result
  have notTrap : ∀ failure, row ≠ .trap failure := fun failure same => isTrap ⟨failure, same⟩
  by_cases data : DataRow row
  · rw [data_node_check labels certificate pc row data notConst notTrap] at accepted
    obtain ⟨check, edge⟩ : checkRow (factsOf (annotation certificate pc)) row = true ∧
        entails (transfer (factsOf (annotation certificate pc)) row) (annotation certificate (pc + 1)) = true :=
      by simpa using accepted
    rw [data_source_row labels pc row store data] at result
    cases step : lirStep row store with
    | abort failure => simp [step, advance] at result
    | ok output =>
      simp only [step, advance, Outcome.next.injEq] at result
      obtain ⟨rfl, rfl⟩ := result
      exact entailment_sound edge (transfer_sound facts check step)
  · cases row with
    | branchZero slot label =>
      obtain ⟨⟨_, fall⟩, taken⟩ :
          (supports (factsOf (annotation certificate pc)) (.slot slot) .bool = true ∧
            entails (factsOf (annotation certificate pc)) (annotation certificate (pc + 1)) = true) ∧
          checkJump labels certificate (factsOf (annotation certificate pc)) label = true :=
        by simpa [checkNode] using accepted
      by_cases zero : store (.slot slot) = 0
      · exact jump_preserves taken facts (by simpa [sourceRow, zero] using result)
      · simp only [sourceRow, zero, ↓reduceIte, Outcome.next.injEq] at result
        obtain ⟨rfl, rfl⟩ := result
        exact entailment_sound fall facts
    | jump label => exact jump_preserves accepted facts result
    | label label =>
      simp only [sourceRow, Outcome.next.injEq] at result
      obtain ⟨rfl, rfl⟩ := result
      exact entailment_sound accepted facts
    | ret | call _ | enter _ => cases result
    | _ => exact False.elim (data trivial)

/-- The executable certificate check constructs the operational invariant. -/
theorem validation_invariant {rows : List Lir} {labels : Labels} {certificate : Certificate}
    (accepted : validateProgram rows labels certificate = true) :
    Invariant (program rows labels) (fun pc store => HoldsAnnotation (annotation certificate pc) store) := by
  constructor
  · intro pc store row holds lookup
    exact node_operands (by simpa using lookup_checked accepted lookup) holds
  · intro pc store next state holds step
    cases lookup : rows[pc]? with
    | none => simp [sourceStep, program, lookup] at step
    | some row =>
      exact node_preserves (by simpa using lookup_checked accepted lookup) holds
        (by simpa [sourceStep, program, lookup] using step)

theorem validated_prefixes {rows : List Lir} {labels : Labels} {certificate : Certificate}
    (accepted : validateProgram rows labels certificate = true) (fuel pc : Nat)
    (store : Store) (machine : Mach) (holds : HoldsAnnotation (annotation certificate pc) store)
    (related : Rel store machine) :
    Related (runSource fuel (program rows labels) pc store) (runTarget fuel (program rows labels) pc machine) :=
  prefixes_simulate _ _ (validation_invariant accepted) fuel pc store machine holds related

theorem validated_fault_exclusion {rows : List Lir} {labels : Labels} {certificate : Certificate}
    (accepted : validateProgram rows labels certificate = true) (fuel pc : Nat)
    (store : Store) (machine : Mach) (holds : HoldsAnnotation (annotation certificate pc) store)
    (related : Rel store machine) :
    runTarget fuel (program rows labels) pc machine ≠ .abort .fault :=
  target_prefix_has_no_fault _ _ (validation_invariant accepted) fuel pc store machine holds related

theorem validated_divergence_iff {rows : List Lir} {labels : Labels} {certificate : Certificate}
    (accepted : validateProgram rows labels certificate = true) (pc : Nat)
    (store : Store) (machine : Mach) (holds : HoldsAnnotation (annotation certificate pc) store)
    (related : Rel store machine) :
    SourceDiverges (program rows labels) pc store ↔ TargetDiverges (program rows labels) pc machine :=
  divergence_iff _ _ (validation_invariant accepted) pc store machine holds related

theorem empty_annotation_holds (store : Store) : HoldsAnnotation [] store := by
  intro location kind impossible
  cases impossible

theorem loop_validated : validateProgram [.jump 0] loopProgram.labels [] = true := by decide

theorem loop_program_agrees : program [.jump 0] loopProgram.labels = loopProgram := by
  unfold program loopProgram
  congr 1
  funext pc
  cases pc <;> rfl

/-- A finite accepted certificate proves safety even for a nonterminating program. -/
theorem validated_loop_diverges (store : Store) (machine : Mach) (related : Rel store machine) :
    TargetDiverges loopProgram 0 machine := by
  have source : SourceDiverges (program [.jump 0] loopProgram.labels) 0 store := by
    rw [loop_program_agrees]
    exact fun fuel => ⟨0, store, loop_prefix fuel store⟩
  have target := (validated_divergence_iff loop_validated 0 store machine (empty_annotation_holds store) related).mp source
  simpa [loop_program_agrees] using target

def branchRows : List Lir :=
  [.const 0 1, .branchZero 0 9, .const 1 42, .jump 10, .const 1 7, .ret]

def branchLabels : Labels := fun label => if label = 9 then some 4 else if label = 10 then some 5 else none

def branchCertificate : Certificate :=
  [[], [(.slot 0, .bool)], [], [(.slot 1, .u8)], [], [(.slot 1, .u8)]]

theorem branch_validated : validateProgram branchRows branchLabels branchCertificate = true := by decide

theorem branch_source_result (store : Store) :
    runSource 6 (program branchRows branchLabels) 0 store = .halt (upd (upd store (.slot 0) 1) (.slot 1) 42) := by
  simp [runSource, sourceStep, sourceRow, program, branchRows, branchLabels, advance, lirStep, upd, jump]

theorem validated_branch_result (store : Store) (machine : Mach) (related : Rel store machine) :
    ∃ result, runTarget 6 (program branchRows branchLabels) 0 machine = .halt result ∧
      result.mem (.slot 1) = 42 := by
  have sim := validated_prefixes branch_validated 6 0 store machine (empty_annotation_holds store) related
  rw [branch_source_result] at sim
  cases outcome : runTarget 6 (program branchRows branchLabels) 0 machine with
  | next pc target => simp [outcome, Related] at sim
  | abort failure => simp [outcome, Related] at sim
  | halt target =>
    refine ⟨target, rfl, ?_⟩
    have relation : Rel (upd (upd store (.slot 0) 1) (.slot 1) 42) target :=
      by simpa [outcome, Related] using sim
    simpa [upd, enc, W] using relation (.slot 1)

/-- A declared Boolean at the target cannot hide a wide incoming integer. -/
theorem forged_branch_range_rejected :
    validateProgram [.const 0 W, .branchZero 0 0, .ret] (fun _ => some 2)
      [[], [(.slot 0, .bool)], []] = false := by decide

/-- The loop edge is checked even though the first iteration starts in range. -/
theorem bad_back_edge_rejected :
    validateProgram [.const 0 1, .label 0, .not 0 0, .const 0 2, .jump 0]
      (fun _ => some 1)
      [[], [(.slot 0, .bool)], [(.slot 0, .bool)], [], [(.slot 0, .u8)]] = false := by decide

/-- Both successors are checked, even if one is unreachable from this entry value. -/
theorem bad_branch_arm_rejected :
    validateProgram [.const 0 1, .branchZero 0 9, .const 1 42, .jump 10, .const 1 W, .ret]
      branchLabels branchCertificate = false := by decide

/-- Comparisons depend on their kind only through its signedness, so the
production validator checks each comparison at the widest kind of the same
signedness (an enum payload word may hold a `u8` in one variant and a `bool`
in another). The widened program has the same source steps and selects the
same machine instructions (`widened_validation_sound`). -/
def widenKind (k : Kind) : Kind := if k = .i64 then .i64 else .u64

def widen : Lir → Lir
  | .compare c k d a b => .compare c (widenKind k) d a b
  | row => row

theorem widen_select (row : Lir) : select (widen row) = select row := by
  cases row <;> try rfl
  case compare c k d a b => cases k <;> rfl

theorem widen_source_row (labels : Labels) (pc : Nat) (row : Lir) (s : Store) :
    sourceRow labels pc (widen row) s = sourceRow labels pc row s := by
  cases row <;> rfl

theorem widen_target_row (labels : Labels) (pc : Nat) (row : Lir) (m : Mach) :
    targetRow labels pc (widen row) m = targetRow labels pc row m := by
  simp only [targetRow, widen_select]

theorem widen_source_step (rows : List Lir) (labels : Labels) (pc : Nat) (s : Store) :
    sourceStep (program (rows.map widen) labels) pc s = sourceStep (program rows labels) pc s := by
  simp only [sourceStep, program, List.getElem?_map]
  cases rows[pc]? <;> simp [widen_source_row]

theorem widen_target_step (rows : List Lir) (labels : Labels) (pc : Nat) (m : Mach) :
    targetStep (program (rows.map widen) labels) pc m = targetStep (program rows labels) pc m := by
  simp only [targetStep, program, List.getElem?_map]
  cases rows[pc]? <;> simp [widen_target_row]

theorem widen_run_source (rows : List Lir) (labels : Labels) (fuel pc : Nat) (s : Store) :
    runSource fuel (program (rows.map widen) labels) pc s = runSource fuel (program rows labels) pc s := by
  induction fuel generalizing pc s with
  | zero => rfl
  | succ fuel ih =>
    unfold runSource at ih
    simp only [runSource, runSteps_succ, widen_source_step]
    cases sourceStep (program rows labels) pc s <;> simp [ih]

theorem widen_run_target (rows : List Lir) (labels : Labels) (fuel pc : Nat) (m : Mach) :
    runTarget fuel (program (rows.map widen) labels) pc m = runTarget fuel (program rows labels) pc m := by
  induction fuel generalizing pc m with
  | zero => rfl
  | succ fuel ih =>
    unfold runTarget at ih
    simp only [runTarget, runSteps_succ, widen_target_step]
    cases targetStep (program rows labels) pc m <;> simp [ih]

/-- What the production validator relies on: a certificate accepted for the
widened rows gives prefix simulation and fault exclusion for the original rows. -/
theorem widened_validation_sound {rows : List Lir} {labels : Labels} {certificate : Certificate}
    (accepted : validateProgram (rows.map widen) labels certificate = true) (fuel pc : Nat)
    (store : Store) (machine : Mach) (holds : HoldsAnnotation (annotation certificate pc) store)
    (related : Rel store machine) :
    Related (runSource fuel (program rows labels) pc store) (runTarget fuel (program rows labels) pc machine) ∧
      runTarget fuel (program rows labels) pc machine ≠ .abort .fault := by
  rw [← widen_run_source, ← widen_run_target]
  exact ⟨validated_prefixes accepted fuel pc store machine holds related,
    validated_fault_exclusion accepted fuel pc store machine holds related⟩

/-- An enum payload word that is a `u8` on one path and a `bool` on another. -/
theorem widened_payload_compare_validated :
    validateProgram ([.const 0 7, .const 1 1, .compare .eq .bool 2 0 1, .ret].map widen) (fun _ => none)
      [[], [(.slot 0, .u8)], [(.slot 0, .u8), (.slot 1, .bool)], []] = true := by decide

/-- A wide constant may serve an `i64` use: `constantKind` alone says `u64`. -/
theorem wide_constant_validated :
    validateProgram [.const 0 4294967296, .const 1 1, .arith .add .i64 2 0 1, .ret] (fun _ => none)
      [[], [(.slot 0, .i64)], [(.slot 0, .i64), (.slot 1, .u8)], []] = true := by decide

/-- An abort does not have to establish the annotation of the row after it. -/
theorem trap_has_no_successor :
    validateProgram [.trap .unreachable, .label 0, .not 0 0, .ret] (fun _ => some 1)
      [[], [(.slot 0, .bool)], [(.slot 0, .bool)], []] = true := by decide

/-- A constant cannot claim a kind that does not contain it. -/
theorem forged_constant_rejected :
    validateProgram [.const 0 (-1), .ret] (fun _ => none) [[], [(.slot 0, .u64)]] = false := by decide

namespace VariantFacts

/-- A tag value determines a range for one payload word. An enum and a
`Fail` status word can share this representation. -/
structure GuardedRange where
  tag : Loc
  discriminant : Int
  payload : Loc
  kind : Kind
  deriving DecidableEq

def GuardedRange.holds (fact : GuardedRange) (memory : Store) : Prop :=
  memory fact.tag = fact.discriminant → InRange fact.kind (memory fact.payload)

def matchingPayloads (facts : List GuardedRange) (tag : Loc) (discriminant : Int) : Annotation :=
  facts.filterMap fun fact =>
    if fact.tag = tag ∧ fact.discriminant = discriminant then some (fact.payload, fact.kind) else none

theorem matching_payloads_hold {facts : List GuardedRange} {memory : Store}
    (guarded : ∀ fact ∈ facts, GuardedRange.holds fact memory)
    (known : memory tag = discriminant) : HoldsAnnotation (matchingPayloads facts tag discriminant) memory := by
  intro payload kind member
  obtain ⟨fact, present, matched⟩ := List.mem_filterMap.mp member
  split at matched
  · rename_i tagMatch
    simp only [Option.some.injEq, Prod.mk.injEq] at matched
    obtain ⟨rfl, rfl⟩ := matched
    exact guarded fact present (by simpa only [tagMatch.1, tagMatch.2] using known)
  · contradiction

theorem guarded_range_survives_write {fact : GuardedRange} {memory : Store}
    (before : fact.holds memory) (tagUnchanged : fact.tag ≠ destination)
    (payloadUnchanged : fact.payload ≠ destination) : fact.holds (upd memory destination value) := by
  simpa only [GuardedRange.holds, upd, tagUnchanged, payloadUnchanged, ↓reduceIte] using before

/-- Drop facts mentioning either word overwritten by an instruction. -/
def keepAfterWrite (facts : List GuardedRange) (destination : Loc) : List GuardedRange :=
  facts.filter fun fact => decide (fact.tag ≠ destination ∧ fact.payload ≠ destination)

theorem kept_guarded_ranges_hold {facts : List GuardedRange} {memory : Store}
    (before : ∀ fact ∈ facts, fact.holds memory) :
    ∀ fact ∈ keepAfterWrite facts destination, fact.holds (upd memory destination value) := by
  intro fact member
  have retained := List.mem_filter.mp member
  have unchanged := of_decide_eq_true retained.2
  exact guarded_range_survives_write (before fact retained.1) unchanged.1 unchanged.2

private def copyLocation (source destination location : Loc) : Loc :=
  if location = source then destination else location

/-- Transport a guard to a copied word. If the copy overwrites a different
word of the same guard, the original pair can no longer be transported. -/
def copyGuard (fact : GuardedRange) (source destination : Loc) : Option GuardedRange :=
  if (fact.tag = source ∨ fact.tag ≠ destination) ∧
      (fact.payload = source ∨ fact.payload ≠ destination) then
    some { fact with tag := copyLocation source destination fact.tag,
                     payload := copyLocation source destination fact.payload }
  else none

private theorem copied_location_value {memory : Store} {source destination location : Loc}
    (present : location = source ∨ location ≠ destination) :
    upd memory destination (memory source) (copyLocation source destination location) = memory location := by
  by_cases copied : location = source
  · simp [upd, copyLocation, copied]
  · have untouched := present.resolve_left copied
    simp [upd, copyLocation, copied, untouched]

theorem copied_guard_holds {memory : Store} {fact copied : GuardedRange}
    (before : fact.holds memory) (available : copyGuard fact source destination = some copied) :
    copied.holds (upd memory destination (memory source)) := by
  unfold copyGuard at available
  split at available
  · rename_i present
    cases available
    simpa only [GuardedRange.holds, copied_location_value present.1, copied_location_value present.2] using before
  · contradiction

theorem moved_guard_holds {memory after : Store} {fact copied : GuardedRange}
    (before : fact.holds memory) (available : copyGuard fact (.slot source) (.slot destination) = some copied)
    (moved : lirStep (.move destination source) memory = .ok after) : copied.holds after := by
  simp only [lirStep, Res.ok.injEq] at moved
  subst after
  exact copied_guard_holds before available

theorem stored_argument_guard_holds {memory after : Store} {fact copied : GuardedRange}
    (before : fact.holds memory) (available : copyGuard fact (.slot source) (.out index) = some copied)
    (stored : lirStep (.storeOut index source) memory = .ok after) : copied.holds after := by
  simp only [lirStep, Res.ok.injEq] at stored
  subst after
  exact copied_guard_holds before available

theorem loaded_result_guard_holds {memory after : Store} {fact copied : GuardedRange}
    (before : fact.holds memory) (available : copyGuard fact (.out index) (.slot destination) = some copied)
    (loaded : lirStep (.loadOut destination index) memory = .ok after) : copied.holds after := by
  simp only [lirStep, Res.ok.injEq] at loaded
  subst after
  exact copied_guard_holds before available

def remapGuard (rename : Loc → Option Loc) (fact : GuardedRange) : Option GuardedRange := do
  let tag ← rename fact.tag
  let payload ← rename fact.payload
  pure { fact with tag := tag, payload := payload }

theorem remapped_guard_holds {before after : Store} {fact mapped : GuardedRange}
    (holds : fact.holds before) (available : remapGuard rename fact = some mapped)
    (reads : ∀ source destination, rename source = some destination → after destination = before source) :
    mapped.holds after := by
  cases tag : rename fact.tag with
  | none => simp [remapGuard, tag] at available
  | some newTag =>
    cases payload : rename fact.payload with
    | none => simp [remapGuard, tag, payload] at available
    | some newPayload =>
      simp [remapGuard, tag, payload] at available
      subst mapped
      simpa only [GuardedRange.holds, reads _ _ tag, reads _ _ payload] using holds

abbrev ExactValues := List (Loc × Int)

def HoldsValues (known : ExactValues) (memory : Store) : Prop :=
  ∀ (location : Loc) (value : Int), (location, value) ∈ known → memory location = value

def writeExactValue (known : ExactValues) (destination : Loc) (value : Int) : ExactValues :=
  (destination, value) :: known.filter (fun item => decide (item.1 ≠ destination))

theorem written_exact_values_hold {known : ExactValues} {memory : Store}
    (before : HoldsValues known memory) :
    HoldsValues (writeExactValue known destination value) (upd memory destination value) := by
  intro location expected member
  simp only [writeExactValue, List.mem_cons] at member
  rcases member with same | retained
  · obtain ⟨rfl, rfl⟩ := Prod.mk.inj same
    simp [upd]
  · have kept := List.mem_filter.mp retained
    simpa only [upd, of_decide_eq_true kept.2, ↓reduceIte] using before location expected kept.1

def excludesTag (facts : Facts) (required : GuardedRange) : Bool :=
  match facts required.tag with
  | none => false
  | some kind => !(fits kind required.discriminant)

/-- Each predecessor can establish a guard using an existing guarded fact,
an unconditional payload range, or evidence that the tag cannot match. -/
def checkGuard (guards : List GuardedRange) (facts : Facts) (values : ExactValues)
    (required : GuardedRange) : Bool :=
  decide (required ∈ guards) || supports facts required.payload required.kind || excludesTag facts required ||
    values.any fun (location, value) => decide (location = required.tag ∧ value ≠ required.discriminant)

theorem checked_guard_holds {memory : Store}
    (guarded : ∀ fact ∈ guards, GuardedRange.holds fact memory) (ranges : Holds facts memory)
    (known : HoldsValues values memory) (checked : checkGuard guards facts values required = true) :
    required.holds memory := by
  simp only [checkGuard, Bool.or_eq_true, decide_eq_true_eq] at checked
  rcases checked with ((present | payload) | outside) | incompatible
  · exact guarded required present
  · intro _
    exact supports_sound ranges payload
  · intro hit
    cases tagKind : facts required.tag with
    | none => simp [excludesTag, tagKind] at outside
    | some kind =>
      have inside := ranges required.tag kind tagKind
      rw [hit] at inside
      simp [excludesTag, tagKind, fits, InRange] at outside inside
      omega
  · obtain ⟨⟨location, value⟩, present, mismatch⟩ := List.any_eq_true.mp incompatible
    have different := of_decide_eq_true mismatch
    intro hit
    have tag : location = required.tag := different.1
    exact False.elim (different.2 ((known location value present).symm.trans (by simpa only [tag] using hit)))

theorem checked_guards_hold {memory : Store} {required : List GuardedRange}
    (guarded : ∀ fact ∈ guards, GuardedRange.holds fact memory) (ranges : Holds facts memory)
    (known : HoldsValues values memory) (checked : required.all (checkGuard guards facts values) = true) :
    ∀ fact ∈ required, GuardedRange.holds fact memory := by
  intro fact member
  exact checked_guard_holds guarded ranges known (List.all_eq_true.mp checked fact member)

private def boolPayload : GuardedRange := ⟨.slot 0, 0, .slot 1, .bool⟩

example : checkGuard [] (factsOf [(.slot 1, .bool)]) [] boolPayload = true := by decide

example : checkGuard [] (factsOf []) [(.slot 0, 1)] boolPayload = true := by decide

example : checkGuard [] (factsOf [(.slot 0, .bool)]) []
    { boolPayload with discriminant := 2 } = true := by decide

example : checkGuard [] (factsOf [(.slot 1, .u8)]) [(.slot 0, 0)] boolPayload = false := by decide

example : keepAfterWrite [boolPayload] (.slot 0) = [] := by decide

example : keepAfterWrite [boolPayload] (.slot 1) = [] := by decide

example : copyGuard boolPayload (.slot 0) (.slot 1) = none := by decide

example : copyGuard boolPayload (.slot 0) (.slot 2) =
    some { boolPayload with tag := .slot 2 } := by decide

theorem checked_tag_fallthrough {fact : GuardedRange} {memory compared : Store} {labels : Labels}
    (guarded : fact.holds memory) (tag : fact.tag = .slot tagSlot)
    (literal : memory (.slot literalSlot) = fact.discriminant)
    (unaliased : fact.payload ≠ .slot condition)
    (comparison : lirStep (.compare .eq .u64 condition tagSlot literalSlot) memory = .ok compared)
    (distinct : labels label ≠ some (pc + 1))
    (taken : sourceRow labels pc (.branchZero condition label) compared = .next (pc + 1) compared) :
    InRange fact.kind (compared fact.payload) := by
  simp only [lirStep, Vesper.VerifiedCodegen.cond, Res.ok.injEq] at comparison
  subst compared
  by_cases hit : memory fact.tag = fact.discriminant
  · simpa only [upd, unaliased, ↓reduceIte] using guarded hit
  · have mismatch : memory (.slot tagSlot) ≠ memory (.slot literalSlot) := by
      simpa only [tag, literal] using hit
    simp [sourceRow, upd, mismatch] at taken
    cases resolved : labels label with
    | none => simp [jump, resolved] at taken
    | some dest =>
      simp only [jump, resolved, Outcome.next.injEq] at taken
      exact False.elim (distinct (by rw [resolved, taken.1]))

theorem checked_variant_edge {facts : List GuardedRange} {memory compared : Store} {labels : Labels}
    (guarded : ∀ fact ∈ facts, fact.holds memory)
    (literal : memory (.slot literalSlot) = discriminant)
    (unaliased : ∀ fact ∈ facts, fact.tag = .slot tagSlot → fact.discriminant = discriminant →
      fact.payload ≠ .slot condition)
    (comparison : lirStep (.compare .eq .u64 condition tagSlot literalSlot) memory = .ok compared)
    (distinct : labels label ≠ some (pc + 1))
    (taken : sourceRow labels pc (.branchZero condition label) compared = .next (pc + 1) compared) :
    HoldsAnnotation (matchingPayloads facts (.slot tagSlot) discriminant) compared := by
  intro payload kind member
  obtain ⟨fact, present, matched⟩ := List.mem_filterMap.mp member
  split at matched
  · rename_i tagMatch
    simp only [Option.some.injEq, Prod.mk.injEq] at matched
    obtain ⟨rfl, rfl⟩ := matched
    exact checked_tag_fallthrough (guarded fact present) tagMatch.1 (literal.trans tagMatch.2.symm)
      (unaliased fact present tagMatch.1 tagMatch.2) comparison distinct taken
  · contradiction

/-- A comparison result records which tag it tested. It remains valid
until an instruction overwrites the condition or the tag. -/
structure TagTest where
  condition : Nat
  tag : Loc
  discriminant : Int
  deriving DecidableEq

def TagTest.holds (test : TagTest) (memory : Store) : Prop :=
  memory (.slot test.condition) = (if memory test.tag = test.discriminant then 1 else 0)

theorem compare_establishes_tag_test {memory after : Store}
    (literal : memory (.slot literalSlot) = discriminant) (distinct : tagSlot ≠ condition)
    (comparison : lirStep (.compare .eq .u64 condition tagSlot literalSlot) memory = .ok after) :
    (TagTest.mk condition (.slot tagSlot) discriminant).holds after := by
  simp only [lirStep, Vesper.VerifiedCodegen.cond, Res.ok.injEq] at comparison
  subst after
  have untouched : Loc.slot tagSlot ≠ .slot condition := fun same => distinct (Loc.slot.inj same)
  simp [TagTest.holds, upd, untouched, literal]

theorem tag_test_survives_write {test : TagTest} {memory : Store} (before : test.holds memory)
    (conditionUnchanged : Loc.slot test.condition ≠ destination) (tagUnchanged : test.tag ≠ destination) :
    test.holds (upd memory destination value) := by
  simpa only [TagTest.holds, upd, conditionUnchanged, tagUnchanged, ↓reduceIte] using before

def keepTagTestsAfterWrite (tests : List TagTest) (destination : Loc) : List TagTest :=
  tests.filter fun test => decide (Loc.slot test.condition ≠ destination ∧ test.tag ≠ destination)

theorem kept_tag_tests_hold {tests : List TagTest} {memory : Store}
    (before : ∀ test ∈ tests, TagTest.holds test memory) :
    ∀ test ∈ keepTagTestsAfterWrite tests destination, TagTest.holds test (upd memory destination value) := by
  intro test member
  have retained := List.mem_filter.mp member
  have unchanged := of_decide_eq_true retained.2
  exact tag_test_survives_write (before test retained.1) unchanged.1 unchanged.2

theorem tag_test_refines_fallthrough {test : TagTest} {memory : Store} {labels : Labels}
    (tested : test.holds memory) (guarded : ∀ fact ∈ facts, GuardedRange.holds fact memory)
    (distinct : labels label ≠ some (pc + 1))
    (fallthrough : sourceRow labels pc (.branchZero test.condition label) memory = .next (pc + 1) memory) :
    HoldsAnnotation (matchingPayloads facts test.tag test.discriminant) memory := by
  apply matching_payloads_hold guarded
  by_cases same : memory test.tag = test.discriminant
  · exact same
  · have zero : memory (.slot test.condition) = 0 := by
      simpa only [TagTest.holds, same, ↓reduceIte] using tested
    simp only [sourceRow, zero, ↓reduceIte] at fallthrough
    cases linked : labels label with
    | none => simp [jump, linked] at fallthrough
    | some dest =>
      simp only [jump, linked, Outcome.next.injEq] at fallthrough
      exact False.elim (distinct (by rw [linked, fallthrough.1]))

def matchingNonzeroPayloads (tests : List TagTest) (guards : List GuardedRange) (condition : Nat) : Annotation :=
  (tests.filter fun test => test.condition == condition).flatMap fun test =>
    matchingPayloads guards test.tag test.discriminant

theorem checked_nonzero_payloads {tests : List TagTest} {memory : Store} {labels : Labels}
    (tested : ∀ test ∈ tests, TagTest.holds test memory)
    (guarded : ∀ fact ∈ guards, GuardedRange.holds fact memory)
    (distinct : labels label ≠ some (pc + 1))
    (fallthrough : sourceRow labels pc (.branchZero condition label) memory = .next (pc + 1) memory) :
    HoldsAnnotation (matchingNonzeroPayloads tests guards condition) memory := by
  intro payload kind member
  obtain ⟨test, validTest, payloadMember⟩ := List.mem_flatMap.mp member
  have selected := List.mem_filter.mp validTest
  have same : test.condition = condition := beq_iff_eq.mp selected.2
  have followed : sourceRow labels pc (.branchZero test.condition label) memory = .next (pc + 1) memory := by
    simpa only [same] using fallthrough
  exact tag_test_refines_fallthrough (tested test selected.1) guarded distinct followed payload kind payloadMember

theorem checked_zero_payloads {memory : Store} {labels : Labels}
    (guarded : ∀ fact ∈ guards, GuardedRange.holds fact memory)
    (distinct : target ≠ pc + 1)
    (taken : sourceRow labels pc (.branchZero condition label) memory = .next target memory) :
    HoldsAnnotation (matchingPayloads guards (.slot condition) 0) memory := by
  apply matching_payloads_hold guarded
  by_cases zero : memory (.slot condition) = 0
  · exact zero
  · simp only [sourceRow, zero, ↓reduceIte, Outcome.next.injEq] at taken
    exact False.elim (distinct taken.1.symm)

/-- Guarded state used on the data rows that build, copy, and test variants. -/
structure VariantState where
  guards : List GuardedRange := []
  values : ExactValues := []
  tests : List TagTest := []

def VariantState.holds (state : VariantState) (memory : Store) : Prop :=
  (∀ fact ∈ state.guards, GuardedRange.holds fact memory) ∧ HoldsValues state.values memory ∧
    (∀ test ∈ state.tests, TagTest.holds test memory)

private def VariantState.forgetWrite (state : VariantState) (destination : Loc) : VariantState :=
  ⟨keepAfterWrite state.guards destination,
   state.values.filter (fun item => decide (item.1 ≠ destination)),
   keepTagTestsAfterWrite state.tests destination⟩

private theorem VariantState.forgotten_write_holds {state : VariantState} {memory : Store}
    (before : state.holds memory) : (state.forgetWrite destination).holds (upd memory destination value) := by
  refine ⟨kept_guarded_ranges_hold before.1, ?_, kept_tag_tests_hold before.2.2⟩
  intro location expected member
  have kept := List.mem_filter.mp member
  simp only [upd, of_decide_eq_true kept.2, ↓reduceIte]
  exact before.2.1 location expected kept.1

private def copiedGuards (guards : List GuardedRange) (source destination : Loc) : List GuardedRange :=
  (guards.filter fun fact => decide (fact.tag = source ∨ fact.payload = source)).filterMap
    (fun fact => copyGuard fact source destination)

private def VariantState.copy (state : VariantState) (source destination : Loc) : VariantState :=
  let retained := state.forgetWrite destination
  let values := (state.values.filter fun item => item.1 == source).map
    fun item => (destination, item.2)
  { retained with
    guards := retained.guards ++ copiedGuards state.guards source destination
    values := retained.values ++ values }

private theorem VariantState.copy_holds {state : VariantState} {memory : Store} (before : state.holds memory) :
    (state.copy source destination).holds (upd memory destination (memory source)) := by
  have retained := VariantState.forgotten_write_holds before (destination := destination) (value := memory source)
  refine ⟨?_, ?_, retained.2.2⟩
  · intro fact member
    rcases List.mem_append.mp member with old | copied
    · exact retained.1 fact old
    · obtain ⟨original, found, available⟩ := List.mem_filterMap.mp copied
      exact copied_guard_holds (before.1 original (List.mem_filter.mp found).1) available
  · intro location value member
    rcases List.mem_append.mp member with old | copied
    · exact retained.2.1 location value old
    · obtain ⟨⟨original, expected⟩, found, equal⟩ := List.mem_map.mp copied
      obtain ⟨rfl, rfl⟩ := Prod.mk.inj equal
      obtain ⟨exactValue, sameSource⟩ := List.mem_filter.mp found
      have here : original = source := by simpa only [beq_iff_eq] using sameSource
      subst original
      simpa [upd] using before.2.1 source expected exactValue

private def VariantState.compare (state : VariantState) (condition tagSlot literalSlot : Nat) : VariantState :=
  let retained := state.forgetWrite (.slot condition)
  match state.values.find? (fun item => decide (item.1 = .slot literalSlot)) with
  | some (_, value) =>
    if tagSlot = condition then retained
    else { retained with tests := ⟨condition, .slot tagSlot, value⟩ :: retained.tests }
  | none => retained

private theorem VariantState.compare_holds {state : VariantState} {memory output : Store}
    (before : state.holds memory)
    (step : lirStep (.compare .eq .u64 condition tagSlot literalSlot) memory = .ok output) :
    (state.compare condition tagSlot literalSlot).holds output := by
  have retained : (state.forgetWrite (.slot condition)).holds output := by
    simp only [lirStep, Res.ok.injEq] at step
    rw [← step]
    exact VariantState.forgotten_write_holds before
  cases found : state.values.find? (fun item => decide (item.1 = .slot literalSlot)) with
  | none => simpa only [VariantState.compare, found] using retained
  | some item =>
    obtain ⟨location, value⟩ := item
    by_cases aliased : tagSlot = condition
    · simpa only [VariantState.compare, found, aliased, ↓reduceIte] using retained
    · have matched := List.find?_some (p := fun item : Loc × Int => decide (item.1 = .slot literalSlot)) found
      have testedLocation : location = .slot literalSlot := of_decide_eq_true matched
      have testedValue : memory (.slot literalSlot) = value := by
        rw [← testedLocation]
        exact before.2.1 location value (List.mem_of_find?_eq_some found)
      have tested := compare_establishes_tag_test testedValue aliased step
      simp only [VariantState.compare, found, aliased, ↓reduceIte]
      refine ⟨retained.1, retained.2.1, ?_⟩
      intro test member
      cases List.mem_cons.mp member with
      | inl same => subst test; exact tested
      | inr already => exact retained.2.2 test already

/-- A typed word read is a copy when the source already fits that interpretation. -/
def preservesWord (facts : Facts) (index : Nat) (mode : WordRead) : Bool :=
  match mode.kind with
  | none => true
  | some kind => supports facts (.out index) kind

theorem preserved_word_eq {memory : Store} (ranges : Holds facts memory)
    (checked : preservesWord facts index mode = true) :
    mode.value (memory (.out index)) = memory (.out index) := by
  cases mode with
  | raw => rfl
  | unsigned =>
    have fits : InRange .u64 (memory (.out index)) := supports_sound ranges checked
    apply Int.emod_eq_of_lt fits.1
    simp only [InRange, Kind.hi, Kind.lo] at fits
    unfold W
    omega
  | signed => exact (toS_mod_eq _).mpr (supports_sound ranges checked)

def transferVariant (facts : Facts) (state : VariantState) : Lir → VariantState
  | .const d value => { state.forgetWrite (.slot d) with values := writeExactValue state.values (.slot d) value }
  | .move d a => state.copy (.slot a) (.slot d)
  | .storeOut index src => state.copy (.slot src) (.out index)
  | .loadIn dst index => state.copy (.inn index) (.slot dst)
  | .loadOut dst index => state.copy (.out index) (.slot dst)
  | .readOut dst index mode =>
    if preservesWord facts index mode then state.copy (.out index) (.slot dst)
    else state.forgetWrite (.slot dst)
  | .storeIn index src => state.copy (.slot src) (.inn index)
  | .compare .eq .u64 d a b => state.compare d a b
  | .arith _ _ d _ _ | .wrapping _ _ d _ _ | .bitwise _ _ d _ _ | .neg _ d _
  | .not d _ | .compare _ _ d _ _ | .farith _ d _ _ | .fneg d _
  | .fcompare _ d _ _ | .loadPtr d _ _ _ => state.forgetWrite (.slot d)
  | .scope _ _ => state
  | _ => {}

theorem transfer_variant_sound {state : VariantState} {memory output : Store}
    (ranges : Holds facts memory) (before : state.holds memory)
    (step : lirStep row memory = .ok output) :
    (transferVariant facts state row).holds output := by
  have empty : ({} : VariantState).holds output := by simp [VariantState.holds, HoldsValues]
  cases row
  all_goals try exact empty
  case readOut d index mode =>
    simp only [lirStep, Res.ok.injEq] at step
    subst output
    simp only [transferVariant]
    split
    next checked =>
      rw [preserved_word_eq ranges checked]
      exact VariantState.copy_holds before
    next => exact VariantState.forgotten_write_holds before
  case const d value =>
    simp only [lirStep, Res.ok.injEq] at step
    subst output
    have retained := VariantState.forgotten_write_holds before (destination := .slot d) (value := value)
    exact ⟨retained.1, written_exact_values_hold before.2.1, retained.2.2⟩
  case compare cond kind d a b =>
    have retained : (state.forgetWrite (.slot d)).holds output := by
      simp only [lirStep, Res.ok.injEq] at step
      subst output
      exact VariantState.forgotten_write_holds before
    cases cond <;> cases kind <;> first
      | exact retained
      | exact VariantState.compare_holds before step
  case arith op kind d a b =>
    simp only [lirStep] at step
    cases result : checkedArith op kind (memory (.slot a)) (memory (.slot b)) with
    | abort failure => simp [result, Res.bind] at step
    | ok value =>
      simp only [result, Res.bind, Res.ok.injEq] at step
      subst output
      exact VariantState.forgotten_write_holds before
  case neg kind d a =>
    simp only [lirStep] at step
    split at step
    · cases step
      exact VariantState.forgotten_write_holds before
    · contradiction
  case scope overflow divZero =>
    simp only [lirStep, Res.ok.injEq] at step
    rwa [← step]
  all_goals
    simp only [lirStep, Res.ok.injEq] at step
    subst output
    first
      | exact VariantState.copy_holds before
      | exact VariantState.forgotten_write_holds before

private def checkVariantJoinWith (incoming : VariantState) (ranges extra : Facts)
    (required : VariantState) : Bool :=
  required.guards.all (fun guard => checkGuard incoming.guards ranges incoming.values guard ||
    supports extra guard.payload guard.kind) &&
    required.values.all (fun value => decide (value ∈ incoming.values)) &&
    required.tests.all (fun test => decide (test ∈ incoming.tests))

private theorem checked_variant_join_with_holds {incoming required : VariantState} {memory : Store}
    (variant : incoming.holds memory) (values : Holds ranges memory) (more : Holds extra memory)
    (checked : checkVariantJoinWith incoming ranges extra required = true) : required.holds memory := by
  simp only [checkVariantJoinWith, Bool.and_eq_true] at checked
  refine ⟨?_, ?_, ?_⟩
  · intro guard member
    have supported := List.all_eq_true.mp checked.1.1 guard member
    simp only [Bool.or_eq_true] at supported
    rcases supported with original | additional
    · exact checked_guard_holds variant.1 values variant.2.1 original
    · intro _
      exact supports_sound more additional
  · intro location value member
    exact variant.2.1 location value (of_decide_eq_true (List.all_eq_true.mp checked.1.2 _ member))
  · intro test member
    exact variant.2.2 test (of_decide_eq_true (List.all_eq_true.mp checked.2 test member))

/-- Require each predecessor to establish the successor's guarded state. -/
def checkVariantJoin (incoming : VariantState) (ranges : Facts) (required : VariantState) : Bool :=
  checkVariantJoinWith incoming ranges (fun _ => none) required

theorem checked_variant_join_holds {incoming required : VariantState} {memory : Store}
    (variant : incoming.holds memory) (values : Holds ranges memory)
    (checked : checkVariantJoin incoming ranges required = true) : required.holds memory :=
  checked_variant_join_with_holds variant values (by intro _ _ found; cases found) checked

private def extendFacts (before : Facts) (refined : Annotation) : Facts :=
  fun location => (factsOf refined location).or (before location)

private theorem extended_facts_hold {before : Facts} {refined : Annotation} {memory : Store}
    (holds : Holds before memory) (extra : HoldsAnnotation refined memory) :
    Holds (extendFacts before refined) memory := by
  intro location kind found
  cases h : factsOf refined location with
  | none => exact holds location kind (by simpa [extendFacts, h] using found)
  | some chosen => exact annotation_holds extra location kind (by simpa [extendFacts, h] using found)

def checkVariantDataEdge (row : Lir) (before : Facts) (incoming : VariantState)
    (after : Annotation) (required : VariantState) : Bool :=
  let guarded := transferVariant before incoming row
  match row with
  | .const d value => checkConst before d value after &&
    checkVariantJoinWith guarded (transfer before row) (factsOf after) required
  | _ =>
    let transferred := transfer before row
    checkRow before row && entails transferred after && checkVariantJoin guarded transferred required

theorem checked_variant_data_edge_holds {memory output : Store} {incoming required : VariantState}
    (variant : incoming.holds memory) (values : Holds before memory)
    (checked : checkVariantDataEdge row before incoming after required = true)
    (step : lirStep row memory = .ok output) :
    HoldsAnnotation after output ∧ required.holds output := by
  have guarded := transfer_variant_sound values variant step
  cases row
  case const d value =>
    simp only [checkVariantDataEdge, Bool.and_eq_true] at checked
    have canonical := transfer_sound values (by rfl) step
    simp only [lirStep, Res.ok.injEq] at step
    subst output
    have ranges := checked_const_holds checked.1 values
    exact ⟨ranges, checked_variant_join_with_holds guarded canonical (annotation_holds ranges) checked.2⟩
  all_goals
    simp only [checkVariantDataEdge, Bool.and_eq_true] at checked
    have ranges := transfer_sound values checked.1.1 step
    exact ⟨entailment_sound checked.1.2 ranges, checked_variant_join_holds guarded ranges checked.2⟩

private def readsGuardedTag (source : Kind) (mode : WordRead) : Bool :=
  checkVariantDataEdge (.readOut 0 0 mode) (factsOf [(.out 0, source)])
    {guards := [⟨.out 0, 2, .out 1, .bool⟩]} []
    {guards := [⟨.slot 0, 2, .out 1, .bool⟩]}

example : readsGuardedTag .u8 .unsigned = true := by decide
example : readsGuardedTag .i64 .signed = true := by decide
example : readsGuardedTag .i64 .unsigned = false := by decide
example : readsGuardedTag .u64 .signed = false := by decide

/-- Check the normal branch edges with separate refinements and require
distinct physical row destinations before using either refinement. -/
def checkVariantBranch (labels : Labels) (certificate : Certificate) (pc condition label : Nat)
    (before : Facts) (variant : VariantState) : Bool :=
  let fall := extendFacts before (matchingNonzeroPayloads variant.tests variant.guards condition)
  let zero := extendFacts before (matchingPayloads variant.guards (.slot condition) 0)
  supports before (.slot condition) .bool && decide (labels label ≠ some (pc + 1)) &&
    entails fall (annotation certificate (pc + 1)) &&
    checkJump labels certificate zero label

theorem checked_variant_branch_sound {memory output : Store} {before : Facts} {variant : VariantState}
    (holds : Holds before memory) (guarded : variant.holds memory)
    (checked : checkVariantBranch labels certificate pc condition label before variant = true)
    (step : sourceRow labels pc (.branchZero condition label) memory = .next next output) :
    HoldsAnnotation (annotation certificate next) output := by
  simp only [checkVariantBranch, Bool.and_eq_true, decide_eq_true_eq] at checked
  by_cases zero : memory (.slot condition) = 0
  · have refined := matching_payloads_hold guarded.1 zero
    exact jump_preserves checked.2 (extended_facts_hold holds refined) (by simpa [sourceRow, zero] using step)
  · have atFall : sourceRow labels pc (.branchZero condition label) memory = .next (pc + 1) memory := by
      simp [sourceRow, zero]
    have refined := checked_nonzero_payloads guarded.2.2 guarded.1 checked.1.1.2 atFall
    rw [atFall] at step
    cases step
    exact entailment_sound checked.1.2 (extended_facts_hold holds refined)

def checkVariantBranchState (labels : Labels) (certificate : Certificate) (pc condition label : Nat)
    (before : Facts) (variant : VariantState) (successor : Nat → VariantState) : Bool :=
  let fall := extendFacts before (matchingNonzeroPayloads variant.tests variant.guards condition)
  let zero := extendFacts before (matchingPayloads variant.guards (.slot condition) 0)
  checkVariantBranch labels certificate pc condition label before variant &&
    checkVariantJoin variant fall (successor (pc + 1)) &&
    ((labels label).map (fun target => checkVariantJoin variant zero (successor target))).getD true

theorem checked_variant_branch_state_holds {memory output : Store} {variant : VariantState}
    (holds : Holds before memory) (guarded : variant.holds memory)
    (checked : checkVariantBranchState labels certificate pc condition label before variant successor = true)
    (step : sourceRow labels pc (.branchZero condition label) memory = .next next output) :
    HoldsAnnotation (annotation certificate next) output ∧ (successor next).holds output := by
  simp only [checkVariantBranchState, Bool.and_eq_true] at checked
  refine ⟨checked_variant_branch_sound holds guarded checked.1.1 step, ?_⟩
  by_cases zero : memory (.slot condition) = 0
  · simp only [sourceRow, zero, ↓reduceIte] at step
    cases linked : labels label with
    | none => simp [jump, linked] at step
    | some target =>
      simp only [jump, linked, Outcome.next.injEq] at step
      obtain ⟨rfl, rfl⟩ := step
      have refined := matching_payloads_hold guarded.1 zero
      apply checked_variant_join_holds guarded (extended_facts_hold holds refined)
      simpa only [linked, Option.map_some, Option.getD_some] using checked.2
  · have atFall : sourceRow labels pc (.branchZero condition label) memory = .next (pc + 1) memory := by
      simp [sourceRow, zero]
    have allEdges := checked.1.1
    simp only [checkVariantBranch, Bool.and_eq_true, decide_eq_true_eq] at allEdges
    have refined := checked_nonzero_payloads guarded.2.2 guarded.1 allEdges.1.1.2 atFall
    rw [atFall] at step
    cases step
    exact checked_variant_join_holds guarded (extended_facts_hold holds refined) checked.1.2

structure VariantCertificate where
  ranges : Certificate
  states : List VariantState

def variantAt (certificate : VariantCertificate) (pc : Nat) : VariantState :=
  certificate.states[pc]?.getD {}

def VariantCertificate.holds (certificate : VariantCertificate) (pc : Nat) (memory : Store) : Prop :=
  HoldsAnnotation (annotation certificate.ranges pc) memory ∧ (variantAt certificate pc).holds memory

def checkVariantNode (labels : Labels) (certificate : VariantCertificate) (pc : Nat) (row : Lir) : Bool :=
  let facts := factsOf (annotation certificate.ranges pc)
  let incoming := variantAt certificate pc
  let unchanged := fun target => entails facts (annotation certificate.ranges target) &&
    checkVariantJoin incoming facts (variantAt certificate target)
  match row with
  | .branchZero condition label =>
    checkVariantBranchState labels certificate.ranges pc condition label facts incoming (variantAt certificate)
  | .jump label => ((labels label).map unchanged).getD true
  | .label _ => unchanged (pc + 1)
  | .ret => true
  | .trap _ => checkRow facts row
  | _ => checkVariantDataEdge row facts incoming (annotation certificate.ranges (pc + 1))
      (variantAt certificate (pc + 1))

def validateVariantProgram (rows : List Lir) (labels : Labels) (certificate : VariantCertificate) : Bool :=
  rows.zipIdx.all fun (row, pc) => checkVariantNode labels certificate pc row

private theorem variant_node_lookup (valid : validateVariantProgram rows labels certificate = true)
    (found : rows[pc]? = some row) : checkVariantNode labels certificate pc row = true :=
  List.all_eq_true.mp valid (row, pc) (List.mk_mem_zipIdx_iff_getElem?.mpr found)

private theorem variant_node_operands (checked : checkVariantNode labels certificate pc row = true)
    (before : certificate.holds pc memory) : Supported row ∧ Operands row memory := by
  have facts := annotation_holds before.1
  by_cases data : DataRow row
  · have accepted : checkRow (factsOf (annotation certificate.ranges pc)) row = true := by
      cases row <;> simp_all only [DataRow, checkVariantNode, checkVariantDataEdge, Bool.and_eq_true]
      case const => rfl
    obtain ⟨_, allowed, typed⟩ := check_row_sound facts accepted
    exact ⟨by cases row <;> simp_all [DataRow, Supported],
      by cases row <;> simp_all [DataRow, Operands]⟩
  · cases row <;> simp only [DataRow] at data
    all_goals try contradiction
    case branchZero condition label =>
      simp only [checkVariantNode, checkVariantBranchState, checkVariantBranch, Bool.and_eq_true] at checked
      exact ⟨trivial, supports_sound facts checked.1.1.1.1.1⟩
    all_goals simp_all [checkVariantNode, Supported, Operands, Typed]

private theorem variant_node_preserves (checked : checkVariantNode labels certificate pc row = true)
    (before : certificate.holds pc memory) (step : sourceRow labels pc row memory = .next next state) :
    certificate.holds next state := by
  have facts := annotation_holds before.1
  have noTrap (failure : Failure) : row ≠ .trap failure := by
    intro equality
    subst row
    simp [sourceRow, advance, lirStep] at step
  by_cases data : DataRow row
  · have accepted : checkVariantDataEdge row (factsOf (annotation certificate.ranges pc))
        (variantAt certificate pc) (annotation certificate.ranges (pc + 1))
        (variantAt certificate (pc + 1)) = true := by
      cases row <;> simp_all only [DataRow, checkVariantNode]
      case trap failure => exact (noTrap failure rfl).elim
    rw [data_source_row labels pc row memory data] at step
    cases executed : lirStep row memory with
    | abort failure => simp [advance, executed] at step
    | ok output =>
      simp only [executed, advance, Outcome.next.injEq] at step
      obtain ⟨rfl, rfl⟩ := step
      exact checked_variant_data_edge_holds before.2 facts accepted executed
  · cases row <;> simp only [DataRow] at data
    all_goals try contradiction
    case branchZero condition label => exact checked_variant_branch_state_holds facts before.2 checked step
    case jump label =>
      cases target : labels label with
      | none => simp [sourceRow, jump, target] at step
      | some dest =>
        simp only [sourceRow, jump, target, Outcome.next.injEq] at step
        obtain ⟨rfl, rfl⟩ := step
        simp only [checkVariantNode, target, Option.map_some, Option.getD_some, Bool.and_eq_true] at checked
        exact ⟨entailment_sound checked.1 facts, checked_variant_join_holds before.2 facts checked.2⟩
    case label label =>
      simp only [sourceRow, Outcome.next.injEq] at step
      obtain ⟨rfl, rfl⟩ := step
      simp only [checkVariantNode, Bool.and_eq_true] at checked
      exact ⟨entailment_sound checked.1 facts, checked_variant_join_holds before.2 facts checked.2⟩

theorem variant_validation_invariant (valid : validateVariantProgram rows labels certificate = true) :
    Invariant (program rows labels) certificate.holds := by
  constructor
  · intro pc memory row holds found
    exact variant_node_operands (variant_node_lookup valid found) holds
  · intro pc memory next state holds step
    cases found : rows[pc]? with
    | none => simp [sourceStep, program, found] at step
    | some row =>
      exact variant_node_preserves (variant_node_lookup valid found) holds
        (by simpa only [sourceStep, program, found] using step)

theorem checked_variant_prefixes (valid : validateVariantProgram rows labels certificate = true)
    (fuel pc : Nat) (memory : Store) (machine : Mach) (before : certificate.holds pc memory)
    (related : Rel memory machine) :
    Related (runSource fuel (program rows labels) pc memory) (runTarget fuel (program rows labels) pc machine) :=
  prefixes_simulate _ _ (variant_validation_invariant valid) fuel pc memory machine before related

private def variantRows : List Lir :=
  [.branchZero 0 40, .const 1 1, .const 2 200, .jump 60, .const 1 0,
   .const 2 1, .branchZero 1 80, .ret, .not 3 2, .ret]

private def variantLabels : Labels := fun label =>
  if label = 40 then some 4 else if label = 60 then some 6 else if label = 80 then some 8 else none

private def variantRanges : Certificate :=
  [[(.slot 0, .bool)], [], [(.slot 1, .bool)], [(.slot 1, .bool)], [],
   [(.slot 1, .bool)], [(.slot 1, .bool)], [], [(.slot 2, .bool)], []]

private def variantWitness (discriminant : Int) : VariantCertificate :=
  ⟨variantRanges,
   [{}, {}, { values := [(.slot 1, 1)] }, { values := [(.slot 1, 1)] }, {}, {},
    { guards := [⟨.slot 1, discriminant, .slot 2, .bool⟩] }]⟩

example : validateVariantProgram variantRows variantLabels (variantWitness 0) = true := by decide

example : validateVariantProgram variantRows variantLabels (variantWitness 1) = false := by decide

example : validateProgram variantRows variantLabels variantRanges = false := by decide

example : validateVariantProgram [.trap .overflow, .ret] (fun _ => none)
    ⟨[[], [(.slot 0, .bool)]], [{}, {values := [(.slot 0, 1)]}]⟩ = true := by decide

example : checkVariantDataEdge (.not 3 2) (factsOf [(.slot 2, .bool)])
    {guards := [boolPayload]} [] {guards := [boolPayload]} = true := by decide

example : checkVariantDataEdge (.const 1 200) (factsOf [])
    {guards := [boolPayload]} [] {guards := [boolPayload]} = false := by decide

example : checkVariantBranch (fun _ => some 2) [[], [(.slot 1, .bool)], []] 0 2 42
    (factsOf [(.slot 2, .bool)]) { guards := [boolPayload], tests := [⟨2, .slot 0, 0⟩] } = true := by decide

example : checkVariantBranch (fun _ => some 2) [[], [], [(.slot 1, .bool)]] 0 0 42
    (factsOf [(.slot 0, .bool)]) { guards := [boolPayload] } = true := by decide

example : checkVariantBranch (fun _ => some 1) [[], [(.slot 1, .bool)]] 0 0 42
    (factsOf [(.slot 0, .bool)]) { guards := [boolPayload] } = false := by decide

end VariantFacts

namespace CallSummaries

open Vesper.CodegenControlFlow.Calls
open VariantFacts

def outgoingAsIncoming : Loc → Option Loc
  | .out index => some (.inn index)
  | _ => none

def incomingAsOutgoing : Loc → Option Loc
  | .inn index => some (.out index)
  | _ => none

theorem call_input_guard_holds {fact mapped : GuardedRange}
    (holds : fact.holds caller) (available : remapGuard outgoingAsIncoming fact = some mapped) :
    mapped.holds (callInput scratch caller) := by
  apply remapped_guard_holds holds available
  intro source destination known
  cases source <;> simp only [outgoingAsIncoming, Option.some.injEq] at known
  all_goals first | contradiction | (subst destination; rfl)

theorem return_output_guard_holds {fact mapped : GuardedRange}
    (holds : fact.holds callee) (available : remapGuard incomingAsOutgoing fact = some mapped) :
    mapped.holds (returnOutput caller callee) := by
  apply remapped_guard_holds holds available
  intro source destination known
  cases source <;> simp only [incomingAsOutgoing, Option.some.injEq] at known
  all_goals first | contradiction | (subst destination; rfl)

/-- Check guarded entry requirements against the caller's outgoing words.
A caller can establish the requirement by a range or an incompatible tag
as well as by carrying the guard itself. -/
def checkIncomingGuards (before : Facts) (state : VariantState)
    (requirements : List GuardedRange) : Bool :=
  requirements.all fun required =>
    match remapGuard incomingAsOutgoing required with
    | none => false
    | some mapped => checkGuard state.guards before state.values mapped

theorem checked_incoming_guards (checked : checkIncomingGuards before state requirements = true)
    (ranges : Holds before caller) (guarded : state.holds caller) :
    ∀ required ∈ requirements, required.holds (callInput scratch caller) := by
  intro required member
  have accepted := List.all_eq_true.mp checked required member
  cases tag : required.tag <;> cases payload : required.payload <;>
    simp [remapGuard, tag, payload, incomingAsOutgoing] at accepted
  all_goals try contradiction
  case inn.inn tagIndex payloadIndex =>
    have proved := checked_guard_holds guarded.1 ranges guarded.2.1 accepted
    intro known
    have callerTag : caller (.out tagIndex) = required.discriminant := by
      simpa [tag, callInput] using known
    simpa [payload, callInput] using proved callerTag

/-- The prologue changes the local frame and outgoing area, preserving a
guard whose tag and payload are both incoming words. -/
theorem enter_preserves_incoming_guard {guard : GuardedRange} (before : guard.holds memory)
    (tag : guard.tag = .inn tagIndex) (payload : guard.payload = .inn payloadIndex) :
    guard.holds (enterFrame scratch memory) := by
  intro hit
  have known : memory (.inn tagIndex) = guard.discriminant := by
    simpa [tag, enterFrame] using hit
  simpa [payload, enterFrame] using before (by simpa [tag] using known)

/-- A return can publish guards over the result words in its incoming area. -/
def checkReturnGuards (before : Facts) (state : VariantState) (summary : List GuardedRange) : Bool :=
  summary.all fun guard =>
    (remapGuard incomingAsOutgoing guard).isSome &&
      checkGuard state.guards before state.values guard

theorem checked_return_guards (checked : checkReturnGuards before state summary = true)
    (ranges : Holds before callee) (guarded : state.holds callee) :
    ∀ mapped ∈ summary.filterMap (remapGuard incomingAsOutgoing),
      mapped.holds (returnOutput caller callee) := by
  intro mapped member
  obtain ⟨guard, included, renamed⟩ := List.mem_filterMap.mp member
  have accepted := List.all_eq_true.mp checked guard included
  simp only [Bool.and_eq_true] at accepted
  have captured := checked_guard_holds guarded.1 ranges guarded.2.1 accepted.2
  exact return_output_guard_holds captured renamed

example : checkReturnGuards (factsOf [(.inn 1, .bool)]) {}
    [⟨.inn 0, 0, .inn 1, .bool⟩] = true := by decide

example : checkReturnGuards (factsOf [(.inn 1, .bool)]) {}
    [⟨.slot 0, 0, .inn 1, .bool⟩] = false := by decide

example : checkIncomingGuards (factsOf [(.out 1, .u8)]) { values := [(.out 0, 1)] }
    [⟨.inn 0, 0, .inn 1, .bool⟩] = true := by decide

example : checkIncomingGuards (factsOf [(.out 1, .u8)]) { values := [(.out 0, 0)] }
    [⟨.inn 0, 0, .inn 1, .bool⟩] = false := by decide

structure Summary where
  entry : Annotation
  exit : Annotation

def onlyIncoming (annotation : Annotation) : Bool :=
  annotation.all fun (location, _) => match location with
    | .inn _ => true
    | _ => false

def incomingToOutgoing (annotation : Annotation) : Annotation :=
  annotation.filterMap fun (location, kind) => match location with
    | .inn index => some (.out index, kind)
    | _ => none

def enterFacts (facts : Facts) : Facts
  | .inn index => facts (.inn index)
  | _ => none

def returnFacts (caller : Facts) (callee : Summary) : Facts
  | .out index => factsOf (incomingToOutgoing callee.exit) (.out index)
  | .heap _ => none
  | location => caller location

def checkEnter (before : Facts) (after : Annotation) : Bool :=
  entails (enterFacts before) after

def checkCallWithReturn (before : Facts) (callee : Summary) (continuation : Annotation)
    (mayReturn : Bool) : Bool :=
  onlyIncoming callee.entry && onlyIncoming callee.exit &&
    entails before (incomingToOutgoing callee.entry) &&
    (!mayReturn || entails (returnFacts before callee) continuation)

def checkCall (before : Facts) (callee : Summary) (continuation : Annotation) : Bool :=
  checkCallWithReturn before callee continuation true

def checkReturn (before : Facts) (summary : Summary) : Bool :=
  onlyIncoming summary.exit && entails before summary.exit

private theorem incoming_member {annotation : Annotation} {location : Loc} {kind : Kind}
    (incoming : onlyIncoming annotation = true) (member : (location, kind) ∈ annotation) :
    ∃ index, location = .inn index := by
  have found := List.all_eq_true.mp incoming (location, kind) member
  cases location <;> simp_all [onlyIncoming]

private theorem callee_entry {summary : Summary} (incoming : onlyIncoming summary.entry = true)
    (before : HoldsAnnotation (incomingToOutgoing summary.entry) caller) :
    HoldsAnnotation summary.entry (callInput scratch caller) := by
  intro location kind member
  obtain ⟨index, rfl⟩ := incoming_member incoming member
  apply before (.out index) kind
  exact List.mem_filterMap.mpr ⟨(.inn index, kind), member, rfl⟩

private theorem entered_facts_hold (holds : Holds before memory) :
    Holds (enterFacts before) (enterFrame scratch memory) := by
  intro location kind known
  cases location <;> first | exact holds _ _ known | cases known

theorem enter_preserves (checked : checkEnter before after = true) (holds : Holds before memory) :
    HoldsAnnotation after (enterFrame scratch memory) :=
  entailment_sound checked (entered_facts_hold holds)

theorem call_establishes_entry (checked : checkCallWithReturn before callee continuation mayReturn = true)
    (holds : Holds before caller) :
    HoldsAnnotation callee.entry (callInput scratch caller) := by
  obtain ⟨⟨⟨onlyEntry, _⟩, checkEntry⟩, _⟩ := by
    simpa only [checkCallWithReturn, Bool.and_eq_true] using checked
  exact callee_entry onlyEntry (entailment_sound checkEntry holds)

private theorem callee_exit {summary : Summary} (holds : HoldsAnnotation summary.exit callee) :
    HoldsAnnotation (incomingToOutgoing summary.exit) (returnOutput caller callee) := by
  intro location kind member
  obtain ⟨⟨incoming, incomingKind⟩, inSummary, converted⟩ := List.mem_filterMap.mp member
  cases incoming with
  | slot _ | out _ | heap _ => cases converted
  | inn index =>
    simp only [Option.some.injEq, Prod.mk.injEq] at converted
    obtain ⟨rfl, rfl⟩ := converted
    exact holds (.inn index) incomingKind inSummary

private theorem returned_facts_hold (callerFacts : Holds before caller)
    (returned : HoldsAnnotation summary.exit callee) :
    Holds (returnFacts before summary) (returnOutput caller callee) := by
  intro location kind known
  cases location with
  | slot index => exact callerFacts (.slot index) kind known
  | inn index => exact callerFacts (.inn index) kind known
  | out index => exact annotation_holds (callee_exit returned) (.out index) kind known
  | heap _ => cases known

theorem call_preserves_continuation (checked : checkCall before summary continuation = true)
    (callerFacts : Holds before caller) (returned : HoldsAnnotation summary.exit callee) :
    HoldsAnnotation continuation (returnOutput caller callee) := by
  simp only [checkCall, checkCallWithReturn, Bool.not_true, Bool.false_or, Bool.and_eq_true] at checked
  exact entailment_sound checked.2 (returned_facts_hold callerFacts returned)

theorem return_establishes_exit (checked : checkReturn before summary = true)
    (holds : Holds before callee) :
    HoldsAnnotation summary.exit callee := by
  simp only [checkReturn, Bool.and_eq_true] at checked
  exact entailment_sound checked.2 holds

theorem checked_return_resumes (frame : Frame Store)
    (callChecked : checkCall before summary continuation = true)
    (returnChecked : checkReturn atReturn summary = true)
    (callerFacts : Holds before frame.caller) (calleeFacts : Holds atReturn callee) :
    ∃ resumed, resumeSource frame (.halt callee) = .next frame.continuation resumed ∧
      HoldsAnnotation continuation resumed :=
  ⟨returnOutput frame.caller callee, rfl,
    call_preserves_continuation callChecked callerFacts
      (return_establishes_exit returnChecked calleeFacts)⟩

/-- Return restores the caller's slots and incoming words. Both ends of a
guard must be restored: the callee supplies the outgoing words and heap. -/
def savedLocation : Loc → Bool
  | .slot _ | .inn _ => true
  | .out _ | .heap _ => false

def returnedGuardState (saved : VariantState) (post : List GuardedRange) : VariantState :=
  {guards := (post.filterMap (remapGuard incomingAsOutgoing)) ++
    saved.guards.filter (fun guard => savedLocation guard.tag && savedLocation guard.payload)}

example : (returnedGuardState {guards := [
    ⟨.slot 0, 0, .inn 1, .bool⟩, ⟨.out 0, 0, .slot 1, .bool⟩,
    ⟨.slot 0, 0, .out 1, .bool⟩, ⟨.slot 0, 0, .heap 1, .bool⟩]}
    [⟨.inn 0, 1, .inn 1, .bool⟩]).guards =
    [⟨.out 0, 1, .out 1, .bool⟩, ⟨.slot 0, 0, .inn 1, .bool⟩] := by decide

theorem checked_guarded_return_resumes (frame : Frame Store)
    (callChecked : checkCall before summary continuation = true)
    (returnChecked : checkReturn atReturn summary = true)
    (guardChecked : checkReturnGuards atReturn state post = true)
    (continueChecked : checkVariantJoin (returnedGuardState saved post)
      (returnFacts before summary) needed = true)
    (callerFacts : Holds before frame.caller) (calleeFacts : Holds atReturn callee)
    (callerGuarded : saved.holds frame.caller) (guarded : state.holds callee) :
    ∃ resumed, resumeSource frame (.halt callee) = .next frame.continuation resumed ∧
      HoldsAnnotation continuation resumed ∧ needed.holds resumed := by
  let resumed := returnOutput frame.caller callee
  have returned := return_establishes_exit returnChecked calleeFacts
  have returnGuards : (returnedGuardState saved post).holds resumed := by
    refine ⟨?_, ?_, ?_⟩
    · intro guard member
      rcases List.mem_append.mp member with published | retained
      · exact checked_return_guards guardChecked calleeFacts guarded guard published
      · obtain ⟨known, kept⟩ := List.mem_filter.mp retained
        have restored (location : Loc) (safe : savedLocation location = true) :
            resumed location = frame.caller location := by
          cases location <;> first | rfl | cases safe
        simp only [Bool.and_eq_true] at kept
        unfold GuardedRange.holds
        rw [restored guard.tag kept.1, restored guard.payload kept.2]
        exact callerGuarded.1 guard known
    · simp [HoldsValues, returnedGuardState]
    · simp [returnedGuardState]
  exact ⟨resumed, rfl, call_preserves_continuation callChecked callerFacts returned,
    checked_variant_join_holds returnGuards (returned_facts_hold callerFacts returned) continueChecked⟩

/-- A conservative non-returning summary scans every row owned by the callee.
Calls to other functions do not count as returns from the callee. -/
def hasOwnedReturn (rows : List Lir) (owner : Nat → Option Nat) (entry : Nat) : Bool :=
  rows.zipIdx.any fun (row, pc) => match row with
    | .ret => owner pc == some entry
    | _ => false

theorem owned_return_detected {rows : List Lir} {owner : Nat → Option Nat}
    (ret : rows[pc]? = some .ret) (owns : owner pc = some entry) :
    hasOwnedReturn rows owner entry = true := by
  apply List.any_eq_true.mpr
  refine ⟨(.ret, pc), List.mk_mem_zipIdx_iff_getElem?.mpr ret, ?_⟩
  simp [owns]

/-- A function's summary is indexed by its entry row. Each row's owner
determines the summary used at return. -/
def checkFrameNode (rows : List Lir) (labels : Labels) (entries : Nat → Option Summary) (owner : Nat → Option Nat)
    (certificate : Certificate) (pc : Nat) (row : Lir) : Bool :=
  let before := factsOf (annotation certificate pc)
  let after := annotation certificate (pc + 1)
  match row with
  | .enter _ => checkEnter before after
  | .call label =>
    match labels label with
    | none => false
    | some target =>
      match entries target with
      | none => false
      | some summary => owner target == some target &&
          checkCallWithReturn before summary after (hasOwnedReturn rows owner target) &&
          entails (factsOf summary.entry) (annotation certificate target)
  | .ret =>
    match (owner pc).bind entries with
    | none => false
    | some summary => checkReturn before summary
  | _ => checkNode labels certificate pc row

def checkFrameEdges (labels : Labels) (owner : Nat → Option Nat) (size pc : Nat) (row : Lir) : Bool :=
  match owner pc with
  | none => false
  | some entry =>
    let localEdge := fun target => target < size && owner target == some entry
    let jumpEdge := fun label => ((labels label).map localEdge).getD false
    entry < size && owner entry == some entry && (match row with
      | .ret | .trap _ => true
      | .jump label => jumpEdge label
      | .branchZero _ label => localEdge (pc + 1) && jumpEdge label
      | .call label => localEdge (pc + 1) && ((labels label).map fun target => decide (target < size)).getD false
      | _ => localEdge (pc + 1))

def validateFrameProgram (rows : List Lir) (labels : Labels) (entries : Nat → Option Summary)
    (owner : Nat → Option Nat)
    (certificate : Certificate) : Bool :=
  rows.zipIdx.all fun (row, pc) =>
    checkFrameEdges labels owner rows.length pc row && checkFrameNode rows labels entries owner certificate pc row

theorem frame_lookup_checked (valid : validateFrameProgram rows labels entries owner certificate = true)
    (lookup : rows[pc]? = some row) :
    checkFrameEdges labels owner rows.length pc row = true ∧
      checkFrameNode rows labels entries owner certificate pc row = true := by
  have checks := List.all_eq_true.mp valid (row, pc) (List.mk_mem_zipIdx_iff_getElem?.mpr lookup)
  simpa only [Bool.and_eq_true] using checks

def incomingGuard (guard : GuardedRange) : Bool :=
  (remapGuard incomingAsOutgoing guard).isSome

/-- Frame boundaries check numeric summaries and guarded summaries together.
Ordinary rows may use guarded payload refinements to check successor ranges. -/
def checkGuardedFrameNode (rows : List Lir) (labels : Labels) (entries : Nat → Option Summary)
    (owner : Nat → Option Nat) (post : Nat → List GuardedRange)
    (certificate : VariantCertificate) (pc : Nat) (row : Lir) : Bool :=
  let before := factsOf (annotation certificate.ranges pc)
  let state := variantAt certificate pc
  let rangeChecked := checkFrameNode rows labels entries owner certificate.ranges pc row
  match row with
  | .enter _ =>
    rangeChecked && checkVariantJoin { guards := state.guards.filter incomingGuard }
      (enterFacts before) (variantAt certificate (pc + 1))
  | .call label =>
    match labels label with
    | none => false
    | some entry =>
      match entries entry with
      | none => false
      | some summary =>
        let required := variantAt certificate entry
        rangeChecked && required.values.isEmpty && required.tests.isEmpty &&
          checkIncomingGuards before state required.guards &&
          (!hasOwnedReturn rows owner entry || checkVariantJoin (returnedGuardState state (post entry))
            (returnFacts before summary) (variantAt certificate (pc + 1)))
  | .ret =>
    match owner pc with
    | none => false
    | some entry => rangeChecked && checkReturnGuards before state (post entry)
  | _ => checkVariantNode labels certificate pc row

def validateGuardedFrameProgram (rows : List Lir) (labels : Labels) (entries : Nat → Option Summary)
    (owner : Nat → Option Nat) (post : Nat → List GuardedRange) (certificate : VariantCertificate) : Bool :=
  rows.zipIdx.all fun (row, pc) =>
    checkFrameEdges labels owner rows.length pc row &&
      checkGuardedFrameNode rows labels entries owner post certificate pc row

theorem guarded_frame_lookup (valid : validateGuardedFrameProgram rows labels entries owner post certificate = true)
    (lookup : rows[pc]? = some row) :
    checkFrameEdges labels owner rows.length pc row = true ∧
      checkGuardedFrameNode rows labels entries owner post certificate pc row = true := by
  have checks := List.all_eq_true.mp valid (row, pc) (List.mk_mem_zipIdx_iff_getElem?.mpr lookup)
  simpa only [Bool.and_eq_true] using checks

theorem guarded_frame_node_operands
    (checked : checkGuardedFrameNode rows labels entries owner post certificate pc row = true)
    (holds : certificate.holds pc store) :
    Operands row store ∧ row ≠ .trap .fault := by
  have ordinary : checkVariantNode labels certificate pc row = true →
      Operands row store ∧ row ≠ .trap .fault := by
    intro accepted
    obtain ⟨supported, typed⟩ := variant_node_operands accepted holds
    refine ⟨typed, ?_⟩
    rintro rfl
    exact supported
  cases row <;> first | exact ordinary checked | exact ⟨trivial, by simp⟩

theorem checked_guarded_frame_step_simulates
    (valid : validateGuardedFrameProgram rows labels entries owner post certificate = true)
    (holds : certificate.holds pc source)
    (frames : FramesRelated sources targets) (related : Rel source target)
    (scratch : ∀ location, targetScratch location = enc (sourceScratch location)) :
    StackRelated (sourceFrameStep (program rows labels) pc sourceScratch source sources)
      (targetFrameStep (program rows labels) pc targetScratch target targets) := by
  apply frame_step_simulates (program rows labels) pc _ frames related scratch
  intro row lookup
  exact guarded_frame_node_operands (guarded_frame_lookup valid lookup).2 holds

private theorem call_checks_topology
    (edges : checkFrameEdges labels owner rows.length pc (.call label) = true)
    (summary : checkFrameNode rows labels entries owner certificate pc (.call label) = true)
    (linked : labels label = some target) :
    target < rows.length ∧ owner target = some target ∧
      ∃ caller, owner pc = some caller ∧ pc + 1 < rows.length ∧ owner (pc + 1) = some caller := by
  have targetOwner : owner target = some target := by
    cases found : entries target with
    | none => simp [checkFrameNode, linked, found] at summary
    | some foundSummary =>
      simp only [checkFrameNode, linked, found, Bool.and_eq_true, beq_iff_eq] at summary
      exact summary.1.1
  cases caller : owner pc with
  | none => simp [checkFrameEdges, caller] at edges
  | some entry =>
    simp only [checkFrameEdges, caller, linked, Option.map_some, Option.getD_some,
      Bool.and_eq_true, decide_eq_true_eq, beq_iff_eq] at edges
    exact ⟨edges.2.2, targetOwner, entry, rfl, edges.2.1.1, edges.2.1.2⟩

theorem call_edge_topology (valid : validateFrameProgram rows labels entries owner certificate = true)
    (lookup : rows[pc]? = some (.call label)) (linked : labels label = some target) :
    target < rows.length ∧ owner target = some target ∧
      ∃ caller, owner pc = some caller ∧ pc + 1 < rows.length ∧ owner (pc + 1) = some caller := by
  obtain ⟨edges, summary⟩ := frame_lookup_checked valid lookup
  exact call_checks_topology edges summary linked

theorem guarded_call_edge_topology
    (valid : validateGuardedFrameProgram rows labels entries owner post certificate = true)
    (lookup : rows[pc]? = some (.call label)) (linked : labels label = some target) :
    target < rows.length ∧ owner target = some target ∧
      ∃ caller, owner pc = some caller ∧ pc + 1 < rows.length ∧ owner (pc + 1) = some caller := by
  obtain ⟨edges, summary⟩ := guarded_frame_lookup valid lookup
  cases found : entries target with
  | none => simp [checkGuardedFrameNode, linked, found] at summary
  | some info =>
    simp only [checkGuardedFrameNode, linked, found, Bool.and_eq_true] at summary
    exact call_checks_topology edges summary.1.1.1.1 linked

private theorem checked_jump_is_local {labels : Labels} {owner : Nat → Option Nat}
    (checked : ((labels label).map fun target =>
      decide (target < size) && owner target == some entry).getD false = true)
    (step : jump labels label memory = .next next state) : next < size ∧ owner next = some entry := by
  cases linked : labels label with
  | none => simp [jump, linked] at step
  | some target =>
    simp only [jump, linked, Outcome.next.injEq] at step
    obtain ⟨rfl, _⟩ := step
    simpa only [linked, Option.map_some, Option.getD_some, Bool.and_eq_true,
      decide_eq_true_eq, beq_iff_eq] using checked

theorem local_edge_topology (checked : checkFrameEdges labels owner size pc row = true)
    (step : sourceRow labels pc row memory = .next next state) :
    next < size ∧ owner next = owner pc := by
  cases here : owner pc with
  | none => simp [checkFrameEdges, here] at checked
  | some entry =>
    simp only [checkFrameEdges, here, Bool.and_eq_true] at checked
    have edge := checked.2
    by_cases data : DataRow row
    · have fall : (decide (pc + 1 < size) && owner (pc + 1) == some entry) = true := by
        cases row <;> simp_all only [DataRow]
        simp [sourceRow, advance, lirStep] at step
      rw [data_source_row labels pc row memory data] at step
      cases done : lirStep row memory with
      | abort failure => simp [advance, done] at step
      | ok output =>
        simp only [advance, done, Outcome.next.injEq] at step
        obtain ⟨rfl, _⟩ := step
        simpa only [Bool.and_eq_true, decide_eq_true_eq, beq_iff_eq] using fall
    · cases row <;> simp only [DataRow] at data
      all_goals try contradiction
      case jump label => exact checked_jump_is_local edge step
      case label label =>
        simp only [sourceRow, Outcome.next.injEq] at step
        obtain ⟨rfl, _⟩ := step
        simpa only [Bool.and_eq_true, decide_eq_true_eq, beq_iff_eq] using edge
      case branchZero slot label =>
        have branch : (decide (pc + 1 < size) && owner (pc + 1) == some entry) = true ∧
            ((labels label).map fun target => decide (target < size) && owner target == some entry).getD false = true :=
          by simpa only [Bool.and_eq_true] using edge
        by_cases zero : memory (.slot slot) = 0
        · exact checked_jump_is_local branch.2 (by simpa [sourceRow, zero] using step)
        · simp only [sourceRow, zero, ↓reduceIte, Outcome.next.injEq] at step
          obtain ⟨rfl, _⟩ := step
          simpa only [Bool.and_eq_true, decide_eq_true_eq, beq_iff_eq] using branch.1

theorem frame_node_operands (checked : checkFrameNode rows labels entries owner certificate pc row = true)
    (holds : HoldsAnnotation (annotation certificate pc) store) :
    Operands row store ∧ row ≠ .trap .fault := by
  have ordinary : checkNode labels certificate pc row = true → Operands row store ∧ row ≠ .trap .fault := by
    intro accepted
    obtain ⟨supported, typed⟩ := node_operands accepted holds
    refine ⟨typed, ?_⟩
    rintro rfl
    exact supported
  cases row <;> first | exact ordinary checked | exact ⟨trivial, by simp⟩

theorem checked_frame_step_simulates
    (valid : validateFrameProgram rows labels entries owner certificate = true)
    (holds : HoldsAnnotation (annotation certificate pc) source)
    (frames : FramesRelated sources targets) (related : Rel source target)
    (scratch : ∀ location, targetScratch location = enc (sourceScratch location)) :
    StackRelated (sourceFrameStep (program rows labels) pc sourceScratch source sources)
      (targetFrameStep (program rows labels) pc targetScratch target targets) := by
  apply frame_step_simulates (program rows labels) pc _ frames related scratch
  intro row lookup
  exact frame_node_operands (frame_lookup_checked valid lookup).2 holds

theorem checked_call_enters (linked : labels label = some target) (entry : entries target = some summary)
    (checked : checkFrameNode rows labels entries owner certificate pc (.call label) = true)
    (callerFacts : HoldsAnnotation (annotation certificate pc) caller) :
    HoldsAnnotation (annotation certificate target) (callInput scratch caller) := by
  simp only [checkFrameNode, linked, entry, Bool.and_eq_true] at checked
  exact entailment_sound checked.2
    (annotation_holds (call_establishes_entry checked.1.2 (annotation_holds callerFacts)))

theorem checked_frame_call (valid : validateFrameProgram rows labels entries owner certificate = true)
    (lookup : rows[pc]? = some (.call label)) (linked : labels label = some target)
    (callerFacts : HoldsAnnotation (annotation certificate pc) caller) :
    sourceFrameStep (program rows labels) pc scratch caller frames =
      (.next target (callInput scratch caller), ⟨pc + 1, caller⟩ :: frames) ∧
    HoldsAnnotation (annotation certificate target) (callInput scratch caller) := by
  refine ⟨?_, ?_⟩
  · simp only [sourceFrameStep, program, lookup, sourceFrameRow, callJump, linked]
  · have checked := (frame_lookup_checked valid lookup).2
    cases found : entries target with
    | none => simp [checkFrameNode, linked, found] at checked
    | some summary => exact checked_call_enters linked found checked callerFacts

theorem checked_guarded_frame_call {certificate : VariantCertificate}
    (valid : validateFrameProgram rows labels entries owner certificate.ranges = true)
    (lookup : rows[pc]? = some (.call label)) (linked : labels label = some target)
    (checked : checkIncomingGuards (factsOf (annotation certificate.ranges pc))
      (variantAt certificate pc) (variantAt certificate target).guards = true)
    (before : certificate.holds pc caller)
    (entryValues : (variantAt certificate target).values = [])
    (entryTests : (variantAt certificate target).tests = []) :
    sourceFrameStep (program rows labels) pc scratch caller frames =
      (.next target (callInput scratch caller), ⟨pc + 1, caller⟩ :: frames) ∧
    certificate.holds target (callInput scratch caller) := by
  obtain ⟨step, ranges⟩ := checked_frame_call valid lookup linked before.1
  refine ⟨step, ranges, checked_incoming_guards checked (annotation_holds before.1) before.2, ?_, ?_⟩
  · simp [HoldsValues, entryValues]
  · simp [entryTests]

theorem checked_frame_return (linked : labels label = some entry)
    (owned : owner returnPc = some entry) (summaryFound : entries entry = some summary)
    (returns : hasOwnedReturn rows owner entry = true)
    (callChecked : checkFrameNode rows labels entries owner certificate callPc (.call label) = true)
    (returnChecked : checkFrameNode rows labels entries owner certificate returnPc .ret = true)
    (callerFacts : HoldsAnnotation (annotation certificate callPc) caller)
    (returnedFacts : HoldsAnnotation (annotation certificate returnPc) callee) :
    ∃ resumed, resumeSource ⟨callPc + 1, caller⟩ (.halt callee) = .next (callPc + 1) resumed ∧
      HoldsAnnotation (annotation certificate (callPc + 1)) resumed := by
  simp only [checkFrameNode, linked, summaryFound, Bool.and_eq_true] at callChecked
  have returned : checkReturn (factsOf (annotation certificate returnPc)) summary = true := by
    simpa [checkFrameNode, owned, summaryFound] using returnChecked
  exact checked_return_resumes ⟨callPc + 1, caller⟩ (by simpa only [checkCall, returns] using callChecked.1.2) returned
    (annotation_holds callerFacts) (annotation_holds returnedFacts)

theorem checked_guarded_frame_return {certificate : VariantCertificate}
    (linked : labels label = some entry) (owned : owner returnPc = some entry)
    (summaryFound : entries entry = some summary) (returns : hasOwnedReturn rows owner entry = true)
    (callChecked : checkFrameNode rows labels entries owner certificate.ranges callPc (.call label) = true)
    (returnChecked : checkFrameNode rows labels entries owner certificate.ranges returnPc .ret = true)
    (guardChecked : checkReturnGuards (factsOf (annotation certificate.ranges returnPc))
      (variantAt certificate returnPc) post = true)
    (continueChecked : checkVariantJoin (returnedGuardState (variantAt certificate callPc) post)
      (returnFacts (factsOf (annotation certificate.ranges callPc)) summary)
      (variantAt certificate (callPc + 1)) = true)
    (callerFacts : certificate.holds callPc caller)
    (returnedFacts : certificate.holds returnPc callee) :
    ∃ resumed, resumeSource ⟨callPc + 1, caller⟩ (.halt callee) = .next (callPc + 1) resumed ∧
      certificate.holds (callPc + 1) resumed := by
  simp only [checkFrameNode, linked, summaryFound, Bool.and_eq_true] at callChecked
  have returned : checkReturn (factsOf (annotation certificate.ranges returnPc)) summary = true := by
    simpa [checkFrameNode, owned, summaryFound] using returnChecked
  exact checked_guarded_return_resumes ⟨callPc + 1, caller⟩
    (by simpa only [checkCall, returns] using callChecked.1.2) returned guardChecked continueChecked
    (annotation_holds callerFacts.1) (annotation_holds returnedFacts.1) callerFacts.2 returnedFacts.2

theorem validated_guarded_call_enters {certificate : VariantCertificate}
    (valid : validateGuardedFrameProgram rows labels entries owner post certificate = true)
    (lookup : rows[pc]? = some (.call label)) (linked : labels label = some entry)
    (before : certificate.holds pc caller) :
    sourceFrameStep (program rows labels) pc scratch caller frames =
      (.next entry (callInput scratch caller), ⟨pc + 1, caller⟩ :: frames) ∧
    certificate.holds entry (callInput scratch caller) := by
  have checked := (guarded_frame_lookup valid lookup).2
  cases summary : entries entry with
  | none => simp [checkGuardedFrameNode, linked, summary] at checked
  | some info =>
    simp only [checkGuardedFrameNode, linked, summary, Bool.and_eq_true] at checked
    obtain ⟨⟨⟨⟨rangeChecked, values⟩, tests⟩, guards⟩, _⟩ := checked
    refine ⟨?_, checked_call_enters linked summary rangeChecked before.1,
      checked_incoming_guards guards (annotation_holds before.1) before.2, ?_, ?_⟩
    · simp only [sourceFrameStep, program, lookup, sourceFrameRow, callJump, linked]
    · simp [HoldsValues, List.isEmpty_iff.mp values]
    · simp [List.isEmpty_iff.mp tests]

theorem validated_guarded_enter {certificate : VariantCertificate}
    (valid : validateGuardedFrameProgram rows labels entries owner post certificate = true)
    (lookup : rows[pc]? = some (.enter words))
    (before : certificate.holds pc memory) :
    sourceFrameStep (program rows labels) pc scratch memory frames =
      (.next (pc + 1) (enterFrame scratch memory), frames) ∧
    certificate.holds (pc + 1) (enterFrame scratch memory) := by
  have checked := (guarded_frame_lookup valid lookup).2
  simp only [checkGuardedFrameNode, checkFrameNode, Bool.and_eq_true] at checked
  let retained : VariantState := {guards := (variantAt certificate pc).guards.filter incomingGuard}
  have retainedHolds : retained.holds (enterFrame scratch memory) := by
    refine ⟨?_, by simp [retained, HoldsValues], by simp [retained]⟩
    intro guard found
    obtain ⟨member, shape⟩ := List.mem_filter.mp found
    cases tag : guard.tag <;> cases payload : guard.payload <;>
      simp [incomingGuard, remapGuard, tag, payload, incomingAsOutgoing] at shape
    exact enter_preserves_incoming_guard (before.2.1 guard member) tag payload
  have facts := annotation_holds before.1
  refine ⟨?_, enter_preserves checked.1 facts,
    checked_variant_join_holds retainedHolds (entered_facts_hold facts) checked.2⟩
  simp only [sourceFrameStep, program, lookup, sourceFrameRow]

theorem validated_guarded_frame_return {certificate : VariantCertificate}
    (valid : validateGuardedFrameProgram rows labels entries owner post certificate = true)
    (call : rows[callPc]? = some (.call label)) (ret : rows[returnPc]? = some .ret)
    (linked : labels label = some entry) (owned : owner returnPc = some entry)
    (summary : entries entry = some info)
    (callerFacts : certificate.holds callPc caller)
    (returnedFacts : certificate.holds returnPc callee) :
    ∃ resumed, resumeSource ⟨callPc + 1, caller⟩ (.halt callee) = .next (callPc + 1) resumed ∧
      certificate.holds (callPc + 1) resumed := by
  have callChecked := (guarded_frame_lookup valid call).2
  have returnChecked := (guarded_frame_lookup valid ret).2
  have returns := owned_return_detected ret owned
  simp only [checkGuardedFrameNode, linked, summary, returns, Bool.not_true, Bool.false_or,
    Bool.and_eq_true] at callChecked
  simp only [checkGuardedFrameNode, owned, Bool.and_eq_true] at returnChecked
  exact checked_guarded_frame_return linked owned summary returns callChecked.1.1.1.1
    returnChecked.1 returnChecked.2 callChecked.2 callerFacts returnedFacts

theorem checked_enter_step (valid : validateFrameProgram rows labels entries owner certificate = true)
    (lookup : rows[pc]? = some (.enter words))
    (before : HoldsAnnotation (annotation certificate pc) memory) :
    sourceFrameStep (program rows labels) pc scratch memory frames =
      (.next (pc + 1) (enterFrame scratch memory), frames) ∧
    HoldsAnnotation (annotation certificate (pc + 1)) (enterFrame scratch memory) := by
  refine ⟨?_, ?_⟩
  · simp only [sourceFrameStep, program, lookup, sourceFrameRow]
  · exact enter_preserves (frame_lookup_checked valid lookup).2 (annotation_holds before)

theorem checked_return_step (valid : validateFrameProgram rows labels entries owner certificate = true)
    (callRow : rows[callPc]? = some (.call label)) (returnRow : rows[returnPc]? = some .ret)
    (linked : labels label = some entry) (owned : owner returnPc = some entry)
    (summaryFound : entries entry = some summary)
    (callerFacts : HoldsAnnotation (annotation certificate callPc) caller)
    (returnFacts : HoldsAnnotation (annotation certificate returnPc) callee) :
    ∃ resumed, sourceFrameStep (program rows labels) returnPc scratch callee
        (⟨callPc + 1, caller⟩ :: frames) = (.next (callPc + 1) resumed, frames) ∧
      HoldsAnnotation (annotation certificate (callPc + 1)) resumed := by
  have callChecked := (frame_lookup_checked valid callRow).2
  have returnChecked := (frame_lookup_checked valid returnRow).2
  obtain ⟨resumed, resumedStep, facts⟩ :=
    checked_frame_return linked owned summaryFound (owned_return_detected returnRow owned)
      callChecked returnChecked callerFacts returnFacts
  refine ⟨resumed, ?_, facts⟩
  simpa only [sourceFrameStep, program, returnRow, sourceFrameRow, sourceRow, advanceFrame] using
    congrArg (fun outcome => (outcome, frames)) resumedStep

theorem checked_local_step (valid : validateFrameProgram rows labels entries owner certificate = true)
    (lookup : rows[pc]? = some row) (before : HoldsAnnotation (annotation certificate pc) memory)
    (localStep : sourceRow labels pc row memory = .next next state) :
    sourceFrameStep (program rows labels) pc scratch memory frames = (.next next state, frames) ∧
      HoldsAnnotation (annotation certificate next) state := by
  have checked := (frame_lookup_checked valid lookup).2
  cases row
  case call => cases localStep
  case enter => cases localStep
  case ret => cases localStep
  all_goals
    refine ⟨by simp only [sourceFrameStep, program, lookup, sourceFrameRow, localStep, advanceFrame], ?_⟩
    exact node_preserves (labels := labels) (by exact checked) before localStep

/-- A suspended caller records the validated call edge and its saved facts. -/
inductive CheckedFrames (rows : List Lir) (labels : Labels) (owner : Nat → Option Nat)
    (certificate : Certificate) : Nat → List (Frame Store) → Prop where
  | empty : CheckedFrames rows labels owner certificate active []
  | push (call : rows[pc]? = some (.call label)) (linked : labels label = some callee)
      (continuation : owner (pc + 1) = some caller)
      (facts : HoldsAnnotation (annotation certificate pc) saved)
      (tail : CheckedFrames rows labels owner certificate caller frames) :
      CheckedFrames rows labels owner certificate callee (⟨pc + 1, saved⟩ :: frames)

private theorem source_halt_is_return
    (halted : sourceRow labels pc row memory = .halt state) : row = .ret := by
  by_cases data : DataRow row
  · rw [data_source_row labels pc row memory data] at halted
    cases h : lirStep row memory <;> simp [advance, h] at halted
  · cases row <;> simp only [DataRow] at data
    all_goals try contradiction
    all_goals try rfl
    all_goals simp [sourceRow, jump] at halted
    all_goals repeat' (split at halted <;> simp_all)

/-- A successful step in a function with no owned return cannot pop any frame. -/
theorem nonreturn_step_preserves_stack
    (noReturn : hasOwnedReturn rows owner active = false) (owned : owner pc = some active)
    (step : sourceFrameStep (program rows labels) pc scratch memory frames = (.next next output, rest)) :
    ∃ pushed, rest = pushed ++ frames := by
  cases found : rows[pc]? with
  | none => simp [sourceFrameStep, program, found] at step
  | some row =>
    have ordinary (unframed : sourceFrameRow labels pc row scratch memory frames =
        advanceFrame resumeSource frames (sourceRow labels pc row memory)) :
        ∃ pushed, rest = pushed ++ frames := by
      simp only [sourceFrameStep, program, found, unframed] at step
      cases outcome : sourceRow labels pc row memory with
      | abort failure => simp [outcome, advanceFrame] at step
      | halt state =>
        rw [source_halt_is_return outcome] at found
        rw [owned_return_detected found owned] at noReturn
        cases noReturn
      | next dest state =>
        simp only [outcome, advanceFrame, Prod.mk.injEq, Outcome.next.injEq] at step
        exact ⟨[], step.2.symm⟩
    cases row with
    | enter words =>
      simp only [sourceFrameStep, program, found, sourceFrameRow, Prod.mk.injEq, Outcome.next.injEq] at step
      exact ⟨[], step.2.symm⟩
    | call label =>
      cases linked : labels label with
      | none => simp [sourceFrameStep, program, found, sourceFrameRow, callJump, linked] at step
      | some target =>
        simp only [sourceFrameStep, program, found, sourceFrameRow, callJump, linked, Prod.mk.injEq,
          Outcome.next.injEq] at step
        exact ⟨[⟨pc + 1, memory⟩], step.2.symm⟩
    | _ => exact ordinary rfl

theorem checked_frames_preserved
    (valid : validateFrameProgram rows labels entries owner certificate = true)
    (owned : owner pc = some active) (before : HoldsAnnotation (annotation certificate pc) memory)
    (stack : CheckedFrames rows labels owner certificate active frames)
    (step : sourceFrameStep (program rows labels) pc scratch memory frames = (.next next output, rest)) :
    next < rows.length ∧ HoldsAnnotation (annotation certificate next) output ∧
      ∃ nextOwner, owner next = some nextOwner ∧ CheckedFrames rows labels owner certificate nextOwner rest := by
  cases lookup : rows[pc]? with
  | none => simp [sourceFrameStep, program, lookup] at step
  | some row =>
    have checks := frame_lookup_checked valid lookup
    have localCase (unframed : sourceFrameRow labels pc row scratch memory frames =
        advanceFrame resumeSource frames (sourceRow labels pc row memory)) (notReturn : row ≠ .ret) :
        next < rows.length ∧ HoldsAnnotation (annotation certificate next) output ∧
          ∃ nextOwner, owner next = some nextOwner ∧ CheckedFrames rows labels owner certificate nextOwner rest := by
      simp only [sourceFrameStep, program, lookup, unframed] at step
      cases rowStep : sourceRow labels pc row memory with
      | halt state => exact False.elim (notReturn (source_halt_is_return rowStep))
      | abort failure => simp [rowStep, advanceFrame] at step
      | next dest state =>
        simp only [rowStep, advanceFrame, Prod.mk.injEq, Outcome.next.injEq] at step
        obtain ⟨⟨rfl, rfl⟩, rfl⟩ := step
        obtain ⟨bound, sameOwner⟩ := local_edge_topology checks.1 rowStep
        exact ⟨bound, (checked_local_step valid lookup before rowStep
          (scratch := scratch) (frames := frames)).2, active, sameOwner.trans owned, stack⟩
    cases row with
    | call label =>
      cases linked : labels label with
      | none => simp [sourceFrameStep, program, lookup, sourceFrameRow, callJump, linked] at step
      | some target =>
        obtain ⟨bound, targetOwner, caller, callerOwner, _, continuation⟩ := call_edge_topology valid lookup linked
        have call := checked_frame_call valid lookup linked before (scratch := scratch) (frames := frames)
        rw [call.1] at step
        cases step
        have same : caller = active := Option.some.inj (callerOwner.symm.trans owned)
        subst caller
        exact ⟨bound, call.2, _, targetOwner, .push lookup linked continuation before stack⟩
    | enter words =>
      have enter := checked_enter_step valid lookup before (scratch := scratch) (frames := frames)
      rw [enter.1] at step
      cases step
      simp only [checkFrameEdges, owned, Bool.and_eq_true, decide_eq_true_eq, beq_iff_eq] at checks
      exact ⟨checks.1.2.1, enter.2, active, checks.1.2.2, stack⟩
    | ret =>
      cases stack with
      | empty => simp [sourceFrameStep, program, lookup, sourceFrameRow, sourceRow, advanceFrame] at step
      | push call linked continuation facts tail =>
        cases summaryFound : entries active with
        | none => simp [checkFrameNode, owned, summaryFound] at checks
        | some summary =>
          obtain ⟨_, _, _, _, bound, _⟩ := call_edge_topology valid call linked
          obtain ⟨resumed, h, holds⟩ := checked_return_step valid call lookup linked owned summaryFound facts before
            (scratch := scratch)
          rw [h] at step
          cases step
          exact ⟨bound, holds, _, continuation, tail⟩
    | _ => exact localCase rfl (by simp)

inductive CheckedGuardedFrames (rows : List Lir) (labels : Labels) (owner : Nat → Option Nat)
    (certificate : VariantCertificate) : Nat → List (Frame Store) → Prop where
  | empty : CheckedGuardedFrames rows labels owner certificate active []
  | push (call : rows[pc]? = some (.call label)) (linked : labels label = some callee)
      (continuation : owner (pc + 1) = some caller) (facts : certificate.holds pc saved)
      (tail : CheckedGuardedFrames rows labels owner certificate caller frames) :
      CheckedGuardedFrames rows labels owner certificate callee (⟨pc + 1, saved⟩ :: frames)

theorem checked_guarded_frames_preserved
    (valid : validateGuardedFrameProgram rows labels entries owner post certificate = true)
    (owned : owner pc = some active) (before : certificate.holds pc memory)
    (stack : CheckedGuardedFrames rows labels owner certificate active frames)
    (step : sourceFrameStep (program rows labels) pc scratch memory frames = (.next next output, rest)) :
    next < rows.length ∧ certificate.holds next output ∧
      ∃ nextOwner, owner next = some nextOwner ∧ CheckedGuardedFrames rows labels owner certificate nextOwner rest := by
  cases lookup : rows[pc]? with
  | none => simp [sourceFrameStep, program, lookup] at step
  | some row =>
    have checks := guarded_frame_lookup valid lookup
    have localCase (unframed : sourceFrameRow labels pc row scratch memory frames =
        advanceFrame resumeSource frames (sourceRow labels pc row memory)) (notReturn : row ≠ .ret)
        (accepted : checkVariantNode labels certificate pc row = true) :
        next < rows.length ∧ certificate.holds next output ∧
          ∃ nextOwner, owner next = some nextOwner ∧ CheckedGuardedFrames rows labels owner certificate nextOwner rest := by
      simp only [sourceFrameStep, program, lookup, unframed] at step
      cases rowStep : sourceRow labels pc row memory with
      | halt state => exact False.elim (notReturn (source_halt_is_return rowStep))
      | abort failure => simp [rowStep, advanceFrame] at step
      | next dest state =>
        simp only [rowStep, advanceFrame, Prod.mk.injEq, Outcome.next.injEq] at step
        obtain ⟨⟨rfl, rfl⟩, rfl⟩ := step
        obtain ⟨bound, sameOwner⟩ := local_edge_topology checks.1 rowStep
        exact ⟨bound, variant_node_preserves accepted before rowStep, active, sameOwner.trans owned, stack⟩
    cases row with
    | call label =>
      cases linked : labels label with
      | none => simp [sourceFrameStep, program, lookup, sourceFrameRow, callJump, linked] at step
      | some target =>
        obtain ⟨bound, targetOwner, caller, callerOwner, _, continuation⟩ :=
          guarded_call_edge_topology valid lookup linked
        have call := validated_guarded_call_enters valid lookup linked before (scratch := scratch) (frames := frames)
        rw [call.1] at step
        cases step
        have same : caller = active := Option.some.inj (callerOwner.symm.trans owned)
        subst caller
        exact ⟨bound, call.2, _, targetOwner, .push lookup linked continuation before stack⟩
    | enter words =>
      have enter := validated_guarded_enter valid lookup before (scratch := scratch) (frames := frames)
      rw [enter.1] at step
      cases step
      have edges := checks.1
      simp only [checkFrameEdges, owned, Bool.and_eq_true, decide_eq_true_eq, beq_iff_eq] at edges
      exact ⟨edges.2.1, enter.2, active, edges.2.2, stack⟩
    | ret =>
      cases stack with
      | empty => simp [sourceFrameStep, program, lookup, sourceFrameRow, sourceRow, advanceFrame] at step
      | push call linked continuation facts tail =>
        cases summaryFound : entries active with
        | none => simp [checkGuardedFrameNode, checkFrameNode, owned, summaryFound] at checks
        | some info =>
          obtain ⟨_, _, _, _, bound, _⟩ := guarded_call_edge_topology valid call linked
          obtain ⟨resumed, h, holds⟩ :=
            validated_guarded_frame_return valid call lookup linked owned summaryFound facts before
          simp only [sourceFrameStep, program, lookup, sourceFrameRow, sourceRow, advanceFrame, h,
            Prod.mk.injEq, Outcome.next.injEq] at step
          obtain ⟨⟨rfl, rfl⟩, rfl⟩ := step
          exact ⟨bound, holds, _, continuation, tail⟩
    | _ => exact localCase rfl (by simp) checks.2

/-- Run at most `fuel` steps, preserving terminal outcomes and their stacks. -/
def runFrames (step : Nat → α → List (Frame α) → Outcome α × List (Frame α))
    (fuel : Nat) : Nat → α → List (Frame α) → Outcome α × List (Frame α) :=
  Nat.rec (motive := fun _ => Nat → α → List (Frame α) → Outcome α × List (Frame α))
    (fun pc state frames => (.next pc state, frames))
    (fun _ runLess pc state frames => match step pc state frames with
      | (.next dest output, rest) => runLess dest output rest
      | terminal => terminal) fuel

theorem frame_prefixes_simulate
    {sourceStep : Nat → Store → List (Frame Store) → Outcome Store × List (Frame Store)}
    {targetStep : Nat → Mach → List (Frame Mach) → Outcome Mach × List (Frame Mach)}
    {invariant : Nat → Store → List (Frame Store) → Prop}
    (preserved : ∀ pc source sources dest output rest, invariant pc source sources →
      sourceStep pc source sources = (.next dest output, rest) → invariant dest output rest)
    (simulated : ∀ pc source sources target targets, invariant pc source sources →
      FramesRelated sources targets → Rel source target →
      StackRelated (sourceStep pc source sources) (targetStep pc target targets))
    (fuel : Nat) (initial : invariant pc source sources)
    (frames : FramesRelated sources targets) (related : Rel source target) :
    StackRelated (runFrames sourceStep fuel pc source sources)
      (runFrames targetStep fuel pc target targets) := by
  induction fuel generalizing pc source target sources targets with
  | zero => exact ⟨⟨rfl, related⟩, frames⟩
  | succ fuel ih =>
    have sim := simulated pc source sources target targets initial frames related
    dsimp only [runFrames, Nat.add]
    cases hs : sourceStep pc source sources with
    | mk sourceOutcome sourceRest =>
      cases ht : targetStep pc target targets with
      | mk targetOutcome targetRest =>
        rw [hs, ht] at sim
        cases sourceOutcome <;> cases targetOutcome <;> simp only [StackRelated, Related] at sim
        all_goals try exact False.elim sim.1
        all_goals try exact sim
        case next.next dest output dest' output' =>
          obtain ⟨⟨rfl, nextRelated⟩, nextFrames⟩ := sim
          exact ih (preserved _ _ _ _ _ _ initial hs) nextFrames nextRelated

theorem checked_frame_prefixes_simulate
    (valid : validateFrameProgram rows labels entries owner certificate = true)
    (fuel : Nat) (owned : owner pc = some active)
    (facts : HoldsAnnotation (annotation certificate pc) source)
    (stack : CheckedFrames rows labels owner certificate active sources)
    (frames : FramesRelated sources targets) (related : Rel source target)
    (scratch : ∀ location, targetScratch location = enc (sourceScratch location)) :
    StackRelated
      (runFrames (fun atPC => sourceFrameStep (program rows labels) atPC sourceScratch) fuel pc source sources)
      (runFrames (fun atPC => targetFrameStep (program rows labels) atPC targetScratch) fuel pc target targets) := by
  apply frame_prefixes_simulate
    (invariant := fun pc state frames =>
      HoldsAnnotation (annotation certificate pc) state ∧
        ∃ active, owner pc = some active ∧ CheckedFrames rows labels owner certificate active frames)
    _ _ fuel ⟨facts, active, owned, stack⟩ frames related
  · rintro _ _ _ _ _ _ ⟨holds, _, owns, saved⟩ step
    exact (checked_frames_preserved valid owns holds saved step).2
  · rintro _ _ _ _ _ ⟨holds, _⟩ saved relatedState
    exact checked_frame_step_simulates valid holds saved relatedState scratch

theorem checked_guarded_frame_prefixes_simulate
    (valid : validateGuardedFrameProgram rows labels entries owner post certificate = true)
    (fuel : Nat) (owned : owner pc = some active) (facts : certificate.holds pc source)
    (stack : CheckedGuardedFrames rows labels owner certificate active sources)
    (frames : FramesRelated sources targets) (related : Rel source target)
    (scratch : ∀ location, targetScratch location = enc (sourceScratch location)) :
    StackRelated
      (runFrames (fun atPC => sourceFrameStep (program rows labels) atPC sourceScratch) fuel pc source sources)
      (runFrames (fun atPC => targetFrameStep (program rows labels) atPC targetScratch) fuel pc target targets) := by
  apply frame_prefixes_simulate
    (invariant := fun pc state frames =>
      certificate.holds pc state ∧
        ∃ active, owner pc = some active ∧ CheckedGuardedFrames rows labels owner certificate active frames)
    _ _ fuel ⟨facts, active, owned, stack⟩ frames related
  · rintro _ _ _ _ _ _ ⟨holds, _, owns, saved⟩ step
    exact (checked_guarded_frames_preserved valid owns holds saved step).2
  · rintro _ _ _ _ _ ⟨holds, _⟩ saved relatedState
    exact checked_guarded_frame_step_simulates valid holds saved relatedState scratch

private def guardedCallRows : List Lir :=
  [.label 10, .enter 2, .const 0 1, .const 1 200, .storeOut 0 0, .storeOut 1 1, .call 20, .ret,
   .label 20, .enter 3, .loadIn 0 0, .loadIn 1 1, .branchZero 0 22, .ret, .label 22, .not 2 1, .ret]

private def guardedCallLabels : Labels := fun label =>
  if label = 10 then some 0 else if label = 20 then some 8 else if label = 22 then some 14 else none

private def guardedCallEntries : Nat → Option Summary := fun pc =>
  if pc = 0 then some ⟨[], []⟩ else if pc = 8 then some ⟨[(.inn 0, .bool)], []⟩ else none

private def guardedCallOwner : Nat → Option Nat := fun pc => some (if pc < 8 then 0 else 8)

private def guardedCallPost (discriminant : Int) : Nat → List GuardedRange := fun pc =>
  if pc = 8 then [⟨.inn 0, discriminant, .inn 1, .bool⟩] else []

private def guardedCallCertificate : VariantCertificate :=
  let flag := fun (loc : Loc) => [(loc, Kind.bool)]
  let guard := fun tag payload => GuardedRange.mk tag 0 payload .bool
  let incoming : VariantState := {guards := [guard (.inn 0) (.inn 1)]}
  ⟨[[], [], [], flag (.slot 0), flag (.slot 0), flag (.out 0), flag (.out 0), [],
    flag (.inn 0), flag (.inn 0), flag (.inn 0), flag (.slot 0), flag (.slot 0), [],
    flag (.slot 1), flag (.slot 1), []],
   [{}, {}, {}, {values := [(.slot 0, 1)]},
    {guards := [guard (.slot 0) (.slot 1)]}, {guards := [guard (.out 0) (.slot 1)]},
    {guards := [guard (.out 0) (.out 1)]}, {guards := [guard (.out 0) (.out 1)]},
    incoming, incoming, incoming,
    {guards := incoming.guards ++ [guard (.slot 0) (.inn 1)]},
    {guards := incoming.guards ++ [guard (.slot 0) (.slot 1)]},
    incoming, incoming, incoming, incoming]⟩

example : validateGuardedFrameProgram guardedCallRows guardedCallLabels guardedCallEntries
    guardedCallOwner (guardedCallPost 0) guardedCallCertificate = true := by decide

example : validateGuardedFrameProgram guardedCallRows guardedCallLabels guardedCallEntries
    guardedCallOwner (guardedCallPost 1) guardedCallCertificate = false := by decide

private def exampleSummary : Summary :=
  ⟨[(.inn 0, .bool)], [(.inn 0, .u64)]⟩

example : checkCall (factsOf [(.out 0, .bool)]) exampleSummary [(.out 0, .u64)] = true := by
  decide

example : checkCall (factsOf [(.out 0, .u64)]) exampleSummary [(.out 0, .u64)] = false := by
  decide

example : checkCall (factsOf [(.out 0, .bool)]) exampleSummary [(.out 0, .i64)] = false := by
  decide

private def exampleRows : List Lir := [.call 42, .ret, .enter 0, .ret]
private def exampleLabels : Labels := fun label => if label = 42 then some 2 else none
private def exampleEntries : Nat → Option Summary := fun pc =>
  if pc = 0 then some ⟨[], []⟩
  else if pc = 2 then some ⟨[(.inn 0, .bool)], [(.inn 0, .bool)]⟩ else none
private def exampleOwner : Nat → Option Nat := fun pc =>
  if pc < 2 then some 0 else if pc < 4 then some 2 else none
private def exampleCertificate : Certificate :=
  [[(.out 0, .bool)], [(.out 0, .bool)], [(.inn 0, .bool)], [(.inn 0, .bool)]]

example : validateFrameProgram exampleRows exampleLabels exampleEntries exampleOwner exampleCertificate =
    true := by decide

example : validateFrameProgram exampleRows (fun _ => some 3) exampleEntries exampleOwner
    exampleCertificate = false := by decide

example : validateFrameProgram [.jump 42, .ret, .enter 0, .ret] exampleLabels exampleEntries
    exampleOwner exampleCertificate = false := by decide

private def noReturnRows : List Lir := [.call 42, .ret, .enter 0, .trap .unreachable]
private def noReturnCertificate : Certificate := [[], [(.out 0, .bool)], [], []]
private def emptySummaries : Nat → Option Summary := fun _ => some ⟨[], []⟩

example : validateFrameProgram noReturnRows exampleLabels emptySummaries exampleOwner
    noReturnCertificate = true := by decide

example : validateFrameProgram exampleRows exampleLabels emptySummaries exampleOwner
    noReturnCertificate = false := by decide

example :
    (match runFrames (fun pc => sourceFrameStep (program exampleRows exampleLabels) pc (fun _ => 0))
        4 0 (fun _ => 1) [] with
      | (.halt memory, []) => memory (.out 0)
      | _ => 0) = 1 := by decide

end CallSummaries

end Vesper.CodegenFlowValidation

#print axioms Vesper.CodegenFlowValidation.VariantFacts.checked_tag_fallthrough
#print axioms Vesper.CodegenFlowValidation.VariantFacts.matching_payloads_hold
#print axioms Vesper.CodegenFlowValidation.VariantFacts.checked_variant_edge
#print axioms Vesper.CodegenFlowValidation.VariantFacts.checked_guards_hold
#print axioms Vesper.CodegenFlowValidation.VariantFacts.written_exact_values_hold
#print axioms Vesper.CodegenFlowValidation.VariantFacts.moved_guard_holds
#print axioms Vesper.CodegenFlowValidation.VariantFacts.compare_establishes_tag_test
#print axioms Vesper.CodegenFlowValidation.VariantFacts.tag_test_refines_fallthrough
#print axioms Vesper.CodegenFlowValidation.VariantFacts.checked_nonzero_payloads
#print axioms Vesper.CodegenFlowValidation.VariantFacts.checked_zero_payloads
#print axioms Vesper.CodegenFlowValidation.VariantFacts.preserved_word_eq
#print axioms Vesper.CodegenFlowValidation.VariantFacts.transfer_variant_sound
#print axioms Vesper.CodegenFlowValidation.VariantFacts.checked_variant_branch_sound
#print axioms Vesper.CodegenFlowValidation.VariantFacts.checked_variant_data_edge_holds
#print axioms Vesper.CodegenFlowValidation.VariantFacts.checked_variant_branch_state_holds
#print axioms Vesper.CodegenFlowValidation.VariantFacts.checked_variant_prefixes
#print axioms Vesper.CodegenFlowValidation.CallSummaries.call_input_guard_holds
#print axioms Vesper.CodegenFlowValidation.CallSummaries.return_output_guard_holds
#print axioms Vesper.CodegenFlowValidation.CallSummaries.checked_incoming_guards
#print axioms Vesper.CodegenFlowValidation.CallSummaries.enter_preserves_incoming_guard
#print axioms Vesper.CodegenFlowValidation.CallSummaries.checked_return_guards
#print axioms Vesper.CodegenFlowValidation.CallSummaries.enter_preserves
#print axioms Vesper.CodegenFlowValidation.CallSummaries.call_establishes_entry
#print axioms Vesper.CodegenFlowValidation.CallSummaries.call_preserves_continuation
#print axioms Vesper.CodegenFlowValidation.CallSummaries.return_establishes_exit
#print axioms Vesper.CodegenFlowValidation.CallSummaries.checked_return_resumes
#print axioms Vesper.CodegenFlowValidation.CallSummaries.checked_guarded_return_resumes
#print axioms Vesper.CodegenFlowValidation.CallSummaries.checked_call_enters
#print axioms Vesper.CodegenFlowValidation.CallSummaries.checked_guarded_frame_call
#print axioms Vesper.CodegenFlowValidation.CallSummaries.checked_frame_step_simulates
#print axioms Vesper.CodegenFlowValidation.CallSummaries.call_edge_topology
#print axioms Vesper.CodegenFlowValidation.CallSummaries.local_edge_topology
#print axioms Vesper.CodegenFlowValidation.CallSummaries.checked_frame_call
#print axioms Vesper.CodegenFlowValidation.CallSummaries.checked_frame_return
#print axioms Vesper.CodegenFlowValidation.CallSummaries.checked_guarded_frame_return
#print axioms Vesper.CodegenFlowValidation.CallSummaries.checked_guarded_frame_step_simulates
#print axioms Vesper.CodegenFlowValidation.CallSummaries.checked_guarded_frame_prefixes_simulate
#print axioms Vesper.CodegenFlowValidation.CallSummaries.validated_guarded_call_enters
#print axioms Vesper.CodegenFlowValidation.CallSummaries.validated_guarded_enter
#print axioms Vesper.CodegenFlowValidation.CallSummaries.validated_guarded_frame_return
#print axioms Vesper.CodegenFlowValidation.CallSummaries.checked_enter_step
#print axioms Vesper.CodegenFlowValidation.CallSummaries.checked_return_step
#print axioms Vesper.CodegenFlowValidation.CallSummaries.checked_local_step
#print axioms Vesper.CodegenFlowValidation.CallSummaries.checked_frames_preserved
#print axioms Vesper.CodegenFlowValidation.CallSummaries.nonreturn_step_preserves_stack
#print axioms Vesper.CodegenFlowValidation.CallSummaries.checked_frame_prefixes_simulate

#print axioms Vesper.CodegenFlowValidation.annotation_holds
#print axioms Vesper.CodegenFlowValidation.entailment_sound
#print axioms Vesper.CodegenFlowValidation.lookup_checked
#print axioms Vesper.CodegenFlowValidation.node_operands
#print axioms Vesper.CodegenFlowValidation.jump_preserves
#print axioms Vesper.CodegenFlowValidation.data_node_check
#print axioms Vesper.CodegenFlowValidation.data_source_row
#print axioms Vesper.CodegenFlowValidation.node_preserves
#print axioms Vesper.CodegenFlowValidation.validation_invariant
#print axioms Vesper.CodegenFlowValidation.validated_prefixes
#print axioms Vesper.CodegenFlowValidation.validated_fault_exclusion
#print axioms Vesper.CodegenFlowValidation.validated_divergence_iff
#print axioms Vesper.CodegenFlowValidation.empty_annotation_holds
#print axioms Vesper.CodegenFlowValidation.loop_validated
#print axioms Vesper.CodegenFlowValidation.loop_program_agrees
#print axioms Vesper.CodegenFlowValidation.validated_loop_diverges
#print axioms Vesper.CodegenFlowValidation.branch_validated
#print axioms Vesper.CodegenFlowValidation.branch_source_result
#print axioms Vesper.CodegenFlowValidation.validated_branch_result
#print axioms Vesper.CodegenFlowValidation.forged_branch_range_rejected
#print axioms Vesper.CodegenFlowValidation.bad_back_edge_rejected
#print axioms Vesper.CodegenFlowValidation.bad_branch_arm_rejected
#print axioms Vesper.CodegenFlowValidation.widen_select
#print axioms Vesper.CodegenFlowValidation.widen_source_row
#print axioms Vesper.CodegenFlowValidation.widen_target_row
#print axioms Vesper.CodegenFlowValidation.widen_source_step
#print axioms Vesper.CodegenFlowValidation.widen_target_step
#print axioms Vesper.CodegenFlowValidation.widen_run_source
#print axioms Vesper.CodegenFlowValidation.widen_run_target
#print axioms Vesper.CodegenFlowValidation.widened_validation_sound
#print axioms Vesper.CodegenFlowValidation.widened_payload_compare_validated
#print axioms Vesper.CodegenFlowValidation.wide_constant_validated
#print axioms Vesper.CodegenFlowValidation.trap_has_no_successor
#print axioms Vesper.CodegenFlowValidation.forged_constant_rejected
#print axioms Vesper.CodegenFlowValidation.CallSummaries.checked_guarded_frames_preserved
#print axioms Vesper.CodegenFlowValidation.CallSummaries.frame_lookup_checked
#print axioms Vesper.CodegenFlowValidation.CallSummaries.frame_node_operands
#print axioms Vesper.CodegenFlowValidation.CallSummaries.frame_prefixes_simulate
#print axioms Vesper.CodegenFlowValidation.CallSummaries.guarded_call_edge_topology
#print axioms Vesper.CodegenFlowValidation.CallSummaries.guarded_frame_lookup
#print axioms Vesper.CodegenFlowValidation.CallSummaries.guarded_frame_node_operands
#print axioms Vesper.CodegenFlowValidation.CallSummaries.owned_return_detected
#print axioms Vesper.CodegenFlowValidation.VariantFacts.checked_guard_holds
#print axioms Vesper.CodegenFlowValidation.VariantFacts.checked_variant_join_holds
#print axioms Vesper.CodegenFlowValidation.VariantFacts.copied_guard_holds
#print axioms Vesper.CodegenFlowValidation.VariantFacts.guarded_range_survives_write
#print axioms Vesper.CodegenFlowValidation.VariantFacts.kept_guarded_ranges_hold
#print axioms Vesper.CodegenFlowValidation.VariantFacts.kept_tag_tests_hold
#print axioms Vesper.CodegenFlowValidation.VariantFacts.loaded_result_guard_holds
#print axioms Vesper.CodegenFlowValidation.VariantFacts.remapped_guard_holds
#print axioms Vesper.CodegenFlowValidation.VariantFacts.stored_argument_guard_holds
#print axioms Vesper.CodegenFlowValidation.VariantFacts.tag_test_survives_write
#print axioms Vesper.CodegenFlowValidation.VariantFacts.variant_validation_invariant
#print axioms Vesper.CodegenFlowValidation.checked_const_holds
