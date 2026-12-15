import CodegenControlFlow
import CodegenFlowValidation

/-!
# Trap scopes: caught `overflow` and `divZero` aborts (Milestone 7)

Abort-only `Fail[E]` is compiled as a structured early exit. Explicit raises,
`?` and the status test after a call are built from existing slot-IR rows
(`const`, `compare`, `branchZero`, `jump`, `storeIn`, `loadOut`, `ret`), whose
simulation `CodegenControlFlow` already proves. The one new row is
`.scope ovf div0`: from there on, in emission order, a checked instruction
that would abort with `overflow` (`divZero`) jumps to label `ovf` (`div0`)
instead, unless the label is the program-wide abort exit (`0`, `1`: the
Rust `TrapKind::label()`s), which keeps the abort.

This file extends the control-flow model of `CodegenControlFlow` with that
scope and proves that the selected code still simulates the slot IR,
including the caught case: the source row fails and control moves to the
handler label with the store the row started from, and the target block
branches to the same label with a machine state that is related to that same
store. The key fact is `abort_preserves_memory`: every selected row writes
memory only in its trailing stores, which cannot abort, so at the instruction
that aborts nothing has been written yet.

The scope in effect at a row is the last `.scope` row before it in program
order (`scopeAt`), the way the assembler applies `M.scope` during its single
linear pass; it does not depend on how control reached the row.

Not modelled: the Rust lowering (which rows it emits for a raise, a status
test or a handler), the call convention that carries the status word, byte
encodings and hardware. Those are covered by differential tests.
-/
namespace Vesper.CodegenFailScope
open Vesper.VerifiedCodegen
open Vesper.CodegenControlFlow

/-! ## Scopes -/

/-- The program-wide abort exits (`TrapKind::Overflow.label()`,
`TrapKind::DivisionByZero.label()`). -/
def ovfExit : Nat := 0
def div0Exit : Nat := 1

structure Scope where
  ovf : Nat
  div0 : Nat
  deriving DecidableEq

def Scope.default : Scope := ⟨ovfExit, div0Exit⟩

/-- The handler label a failure jumps to, or `none` when it aborts. -/
def Scope.target (sc : Scope) : Failure → Option Nat
  | .overflow => if sc.ovf = ovfExit then none else some sc.ovf
  | .divZero => if sc.div0 = div0Exit then none else some sc.div0
  | _ => none

theorem default_catches_nothing (f : Failure) : Scope.default.target f = none := by
  cases f <;> simp [Scope.target, Scope.default]

/-- Hardware faults and unreachable code are never caught. -/
theorem fault_not_caught (sc : Scope) : sc.target .fault = none ∧ sc.target .unreachable = none :=
  ⟨rfl, rfl⟩

/-- The scope in effect at row `pc`: set by the last `scope` row before it. -/
def scopeAt (rows : Nat → Option Lir) (pc : Nat) : Scope :=
  Nat.rec .default (fun index previous => match rows index with
    | some (.scope o d) => ⟨o, d⟩
    | _ => previous) pc

@[simp] private theorem scopeAt_zero (rows : Nat → Option Lir) : scopeAt rows 0 = .default := rfl

@[simp] private theorem scopeAt_succ (rows : Nat → Option Lir) (pc : Nat) :
    scopeAt rows (pc + 1) = (match rows pc with
      | some (.scope o d) => ⟨o, d⟩
      | _ => scopeAt rows pc) := rfl

/-! ## Machine blocks that keep the state at an abort -/

inductive Exit (α : Type)
  | ok (a : α)
  | abort (f : Failure) (m : Mach)

def Exit.toRes {α : Type} : Exit α → Res α
  | .ok a => .ok a
  | .abort f _ => .abort f

private def blockInstructionX (instruction : M) (rest : Mach → Exit (Control × Mach))
    (m : Mach) : Exit (Control × Mach) :=
  match instruction with
  | .jmp label => .ok (.jump label, m)
  | .bz label => if m.reg .r0 = 0 then .ok (.jump label, m) else rest m
  | .leave => .ok (.halt, m)
  | .call _ | .enter _ => .abort .fault m
  | data =>
      match Mach.step data m with
      | .ok next => rest next
      | .abort f => .abort f m

/-- `runBlock`, but an abort also returns the machine state the aborting
instruction started from (the state its branch to the handler sees). -/
def runBlockX (code : List M) : Mach → Exit (Control × Mach) :=
  code.foldr blockInstructionX (fun m => .ok (.fall, m))

private theorem runBlockX_cons (instruction : M) (rest : List M) (m : Mach) :
    runBlockX (instruction :: rest) m = blockInstructionX instruction (runBlockX rest) m := rfl

theorem runBlockX_toRes (code : List M) (m : Mach) :
    (runBlockX code m).toRes = runBlock code m := by
  induction code generalizing m with
  | nil => rfl
  | cons i rest ih =>
    cases i
    all_goals simp only [runBlockX_cons, blockInstructionX, runBlock_cons, blockInstruction]
    all_goals try rfl
    all_goals try (split <;> simp_all [Exit.toRes])
    all_goals (cases h : Mach.step _ m <;> simp [Res.bind, Exit.toRes, ih])

def isSt : M → Bool
  | .st _ _ => true
  -- A heap store (milestone 8) writes memory too.
  | .sth _ => true
  | _ => false

/-- Memory is written only by a trailing run of stores. -/
noncomputable def storesLast (code : List M) : Bool :=
  List.rec true (fun i rest validTail => if isSt i then rest.all isSt else validTail) code

@[simp] private theorem storesLast_nil : storesLast [] = true := rfl

@[simp] private theorem storesLast_cons (i : M) (rest : List M) :
    storesLast (i :: rest) = (if isSt i then rest.all isSt else storesLast rest) := rfl

/-- Removing reloads preserves the property that every store is in the
tail. If a store has been reached, all remaining retained operations are stores. -/
theorem compactSlotReloads_storesLast (ordered : storesLast ops = true) :
    storesLast (compactSlotReloadsFrom previous ops) = true := by
  induction ops generalizing previous with
  | nil => rfl
  | cons op rest ih =>
    by_cases skip : dropsSlotReload previous op = true
    · obtain ⟨r, n, rfl⟩ := droppedSlotReload_is_load skip
      have tail : storesLast rest = true := by simpa [isSt] using ordered
      simpa only [compactSlotReloadsFrom, scanSlotReloads, List.foldr_cons, skip, ite_true] using
        ih (previous := previous) tail
    · have retained : compactSlotReloadsFrom previous (op :: rest) =
          op :: compactSlotReloadsFrom (some op) rest := by
        simp only [compactSlotReloadsFrom, scanSlotReloads, List.foldr_cons, skip, Bool.false_eq_true, ite_false]
      rw [retained, storesLast_cons]
      by_cases store : isSt op = true
      · have allStores : rest.all isSt = true := by simpa [store] using ordered
        rw [ite_eq_left store]
        exact List.all_eq_true.mpr fun i member =>
          List.all_eq_true.mp allStores i (compactSlotReloadsFrom_mem member)
      · have tail : storesLast rest = true := by simpa [store] using ordered
        rw [ite_eq_right store]
        exact ih tail

theorem step_memory (i : M) (m next : Mach) (h : Mach.step i m = .ok next)
    (hst : isSt i = false) : next.mem = m.mem := by
  cases i
  all_goals simp only [isSt] at hst
  case st => contradiction
  case sth => contradiction
  all_goals simp only [Mach.step] at h
  all_goals repeat' (first | contradiction | (injection h with h; subst h; rfl) | split at h)

theorem stores_never_abort (code : List M) (m : Mach) (h : code.all isSt = true)
    (f : Failure) (m' : Mach) : runBlockX code m ≠ .abort f m' := by
  induction code generalizing m with
  | nil => simp [runBlockX]
  | cons i rest ih =>
    simp only [List.all_cons, Bool.and_eq_true] at h
    obtain ⟨head, tail⟩ := h
    cases i <;> simp only [isSt] at head
    all_goals try contradiction
    all_goals (simp only [runBlockX_cons, blockInstructionX, Mach.step]; exact ih _ tail)

theorem abort_preserves_memory (code : List M) (m : Mach) (h : storesLast code = true)
    (f : Failure) (m' : Mach) (abort : runBlockX code m = .abort f m') : m'.mem = m.mem := by
  induction code generalizing m with
  | nil => simp [runBlockX] at abort
  | cons i rest ih =>
    by_cases hst : isSt i = true
    · have tail : rest.all isSt = true := by simpa [hst] using h
      cases i <;> simp only [isSt] at hst
      all_goals try contradiction
      all_goals (simp only [runBlockX_cons, blockInstructionX, Mach.step] at abort
                 exact absurd abort (stores_never_abort rest _ tail f m'))
    · have tail : storesLast rest = true := by simpa [hst] using h
      have hst' : isSt i = false := by simpa using hst
      cases i
      all_goals simp only [runBlockX_cons, blockInstructionX] at abort
      all_goals try (cases abort <;> rfl)
      all_goals try (split at abort <;> first | cases abort | exact ih m tail abort)
      all_goals
        (cases hs : Mach.step _ m with
          | ok next =>
            rw [hs] at abort
            rw [ih next tail abort]
            exact step_memory _ m next hs (by simpa using hst')
          | abort g =>
            rw [hs] at abort
            cases abort; rfl)

theorem select_storesLast (row : Lir) : storesLast (select row) = true := by
  cases row
  case arith op k d a b =>
    cases op <;> cases k <;> simp [select, binary, rangeCheck, Kind.mask, Kind.sign,
      isSt]
  case wrapping op k d a b =>
    cases k <;> simp [select, binary, Kind.mask, isSt]
  all_goals simp [select, binary, isSt]

/-! ## Rows under a scope -/

/-- A row of the slot IR under scope `sc`: a caught failure jumps to its
handler label with the store the row started from. -/
def sourceRowC (labels : Labels) (sc : Scope) (pc : Nat) (row : Lir) (s : Store) :
    Outcome Store :=
  match sourceRow labels pc row s with
  | .abort f =>
    match sc.target f with
    | some l => jump labels l s
    | none => .abort f
  | other => other

/-- The selected block under scope `sc`: an aborting checked instruction
branches to the scope's label instead. -/
def targetRowC (labels : Labels) (sc : Scope) (pc : Nat) (row : Lir) (m : Mach) :
    Outcome Mach :=
  match runBlockX (select row) m with
  | .abort f m' =>
    match sc.target f with
    | some l => jump labels l m'
    | none => .abort f
  | .ok r => finish labels pc (.ok r)

theorem targetRow_eq (labels : Labels) (pc : Nat) (row : Lir) (m : Mach) :
    targetRow labels pc row m =
      match runBlockX (select row) m with
      | .abort f _ => .abort f
      | .ok r => finish labels pc (.ok r) := by
  unfold targetRow
  rw [← runBlockX_toRes]
  cases runBlockX (select row) m <;> rfl

theorem rel_of_memory (s : Store) (m m' : Mach) (related : Rel s m) (h : m'.mem = m.mem) :
    Rel s m' := by
  intro l; rw [h]; exact related l

/-- Forward simulation of one row under a scope, caught failures included. -/
theorem row_simulatesC (labels : Labels) (sc : Scope) (pc : Nat) (row : Lir)
    (s : Store) (m : Mach) (supported : Supported row) (typed : Operands row s)
    (related : Rel s m) :
    Related (sourceRowC labels sc pc row s) (targetRowC labels sc pc row m) := by
  have sim := row_simulates labels pc row s m supported typed related
  rw [targetRow_eq] at sim
  unfold sourceRowC targetRowC
  cases hx : runBlockX (select row) m with
  | abort f m' =>
    rw [hx] at sim
    dsimp only at sim ⊢
    have mem := abort_preserves_memory _ m (select_storesLast row) f m' hx
    cases hs : sourceRow labels pc row s with
    | abort g =>
      rw [hs] at sim
      have same : g = f := by simpa [Related] using sim
      subst same
      dsimp only
      cases ht : sc.target g with
      | none => simp [Related]
      | some l =>
        simpa using jump_related labels l s m' (rel_of_memory s m m' related mem)
    | next q st => rw [hs] at sim; simp [Related] at sim
    | halt st => rw [hs] at sim; simp [Related] at sim
  | ok r =>
    rw [hx] at sim
    dsimp only at sim ⊢
    cases hs : sourceRow labels pc row s with
    | abort g =>
      rw [hs] at sim
      dsimp only
      -- A non-aborting block only "aborts" through an unresolved jump label.
      cases hf : finish labels pc (.ok r) with
      | abort g' =>
        rw [hf] at sim
        have same : g = g' := by simpa [Related] using sim
        subst same
        have unreachable : g = .unreachable := by
          obtain ⟨c, mr⟩ := r
          cases c <;> simp [finish, jump] at hf
          split at hf <;> simp_all
        subst unreachable
        simp [Scope.target, Related]
      | next q mt => rw [hf] at sim; simp [Related] at sim
      | halt mt => rw [hf] at sim; simp [Related] at sim
    | next q st => rw [hs] at sim; simpa using sim
    | halt st => rw [hs] at sim; simpa using sim

/-! ## Programs -/

open Vesper.CodegenControlFlow.Calls in
def sourceScopedFrameRow (labels : Labels) (scope : Scope) (pc : Nat) (row : Lir)
    (scratch store : Store) (frames : List (Frame Store)) : Outcome Store × List (Frame Store) :=
  match row with
  | .enter _ | .call _ => sourceFrameRow labels pc row scratch store frames
  | _ => advanceFrame resumeSource frames (sourceRowC labels scope pc row store)

open Vesper.CodegenControlFlow.Calls in
def targetScopedFrameRow (labels : Labels) (scope : Scope) (pc : Nat) (row : Lir)
    (scratch : Store) (machine : Mach) (frames : List (Frame Mach)) : Outcome Mach × List (Frame Mach) :=
  match row with
  | .enter _ | .call _ => targetFrameRow labels pc row scratch machine frames
  | _ => advanceFrame resumeTarget frames (targetRowC labels scope pc row machine)

open Vesper.CodegenControlFlow.Calls in
theorem scoped_frame_row_simulates (row : Lir) (frames : FramesRelated sources targets)
    (related : Rel source target) (typed : Operands row source) (allowed : row ≠ .trap .fault)
    (scratch : ∀ location, targetScratch location = enc (sourceScratch location)) :
    StackRelated (sourceScopedFrameRow labels scope pc row sourceScratch source sources)
      (targetScopedFrameRow labels scope pc row targetScratch target targets) := by
  cases row
  case enter => exact frame_enter_simulates related frames scratch
  case call => exact frame_call_simulates related frames scratch
  all_goals
    exact advance_frame_related
      (row_simulatesC labels scope pc _ source target
        (by first | trivial | simp_all [Supported]) typed related) frames

open Vesper.CodegenControlFlow.Calls in
theorem caught_frame_keeps_continuations {failure : Failure} (supported : Supported row)
    (failed : sourceRow labels pc row store = .abort failure)
    (caught : scope.target failure = some label) (linked : labels label = some target) :
    sourceScopedFrameRow labels scope pc row scratch store frames = (.next target store, frames) := by
  have handled : sourceRowC labels scope pc row store = .next target store := by
    simp only [sourceRowC, failed, caught, jump, linked]
  cases row <;> first
    | exact False.elim supported
    | simp only [sourceScopedFrameRow, handled, advanceFrame]

namespace ScopedCertificates
open Vesper.CodegenFlowValidation Vesper.CodegenFlowValidation.CallSummaries
open Vesper.CodegenControlFlow.Calls

def sourceFrameStepC (program : Program) (pc : Nat) (scratch store : Store)
    (frames : List (Frame Store)) : Outcome Store × List (Frame Store) :=
  match program.rows pc with
  | some row => sourceScopedFrameRow program.labels (scopeAt program.rows pc) pc row scratch store frames
  | none => (.abort .unreachable, [])

def targetFrameStepC (program : Program) (pc : Nat) (scratch : Store) (machine : Mach)
    (frames : List (Frame Mach)) : Outcome Mach × List (Frame Mach) :=
  match program.rows pc with
  | some row => targetScopedFrameRow program.labels (scopeAt program.rows pc) pc row scratch machine frames
  | none => (.abort .unreachable, [])

def checkHandlerEdge (labels : Labels) (owner : Nat → Option Nat) (size : Nat)
    (certificate : Certificate) (pc : Nat) (handler : Option Nat) : Bool :=
  match handler with
  | none => true
  | some label =>
    match labels label, owner pc with
    | some target, some entry => target < size && owner target == some entry &&
        entails (factsOf (annotation certificate pc)) (annotation certificate target)
    | _, _ => false

def validate (rows : List Lir) (labels : Labels) (entries : Nat → Option Summary)
    (owner : Nat → Option Nat) (certificate : Certificate) : Bool :=
  validateFrameProgram rows labels entries owner certificate && rows.zipIdx.all fun (_, pc) =>
    let scope := scopeAt (fun index => rows[index]?) pc
    checkHandlerEdge labels owner rows.length certificate pc (scope.target .overflow) &&
      checkHandlerEdge labels owner rows.length certificate pc (scope.target .divZero)

theorem checked_handler_entry (checked : checkHandlerEdge labels owner size certificate pc (some label) = true)
    (linked : labels label = some target)
    (before : HoldsAnnotation (annotation certificate pc) store) :
    HoldsAnnotation (annotation certificate target) store := by
  cases owned : owner pc with
  | none => simp [checkHandlerEdge, linked, owned] at checked
  | some entry =>
    simp only [checkHandlerEdge, linked, owned, Bool.and_eq_true] at checked
    exact entailment_sound checked.2 (annotation_holds before)

open Vesper.CodegenControlFlow.Calls in
theorem checked_scoped_frame_row
    (valid : validate rows labels entries owner certificate = true)
    (lookup : rows[pc]? = some row)
    (before : HoldsAnnotation (annotation certificate pc) source)
    (frames : FramesRelated sources targets) (related : Rel source target)
    (scratch : ∀ location, targetScratch location = enc (sourceScratch location)) :
    let scope := scopeAt (fun index => rows[index]?) pc
    StackRelated (sourceScopedFrameRow labels scope pc row sourceScratch source sources)
      (targetScopedFrameRow labels scope pc row targetScratch target targets) := by
  simp only [validate, Bool.and_eq_true] at valid
  obtain ⟨typed, allowed⟩ := frame_node_operands (frame_lookup_checked valid.1 lookup).2 before
  exact scoped_frame_row_simulates row frames related typed allowed scratch

private theorem validated_handler_edge {failure : Failure}
    (valid : validate rows labels entries owner certificate = true)
    (lookup : rows[pc]? = some row)
    (caught : (scopeAt (fun index => rows[index]?) pc).target failure = some label) :
    checkHandlerEdge labels owner rows.length certificate pc (some label) = true := by
  simp only [validate, Bool.and_eq_true] at valid
  have checks := List.all_eq_true.mp valid.2 (row, pc) (List.mk_mem_zipIdx_iff_getElem?.mpr lookup)
  simp only [Bool.and_eq_true] at checks
  cases failure <;> first
    | exact caught ▸ checks.1
    | exact caught ▸ checks.2
    | simp [Scope.target] at caught

theorem checked_scoped_handler {failure : Failure}
    (valid : validate rows labels entries owner certificate = true)
    (lookup : rows[pc]? = some row)
    (caught : (scopeAt (fun index => rows[index]?) pc).target failure = some label)
    (linked : labels label = some target)
    (before : HoldsAnnotation (annotation certificate pc) store) :
    HoldsAnnotation (annotation certificate target) store :=
  checked_handler_entry (validated_handler_edge valid lookup caught) linked before

open Vesper.CodegenControlFlow.Calls in
theorem checked_caught_frame_preserved {failure : Failure}
    (valid : validate rows labels entries owner certificate = true)
    (lookup : rows[pc]? = some row) (owned : owner pc = some active)
    (before : HoldsAnnotation (annotation certificate pc) store)
    (framesChecked : CheckedFrames rows labels owner certificate active frames)
    (supported : Supported row) (failed : sourceRow labels pc row store = .abort failure)
    (caught : (scopeAt (fun index => rows[index]?) pc).target failure = some label)
    (linked : labels label = some target) :
    sourceScopedFrameRow labels (scopeAt (fun index => rows[index]?) pc) pc row scratch store frames =
      (.next target store, frames) ∧ target < rows.length ∧ owner target = some active ∧
      HoldsAnnotation (annotation certificate target) store ∧ CheckedFrames rows labels owner certificate active frames := by
  have checked := validated_handler_edge valid lookup caught
  have targetFacts := checked_handler_entry checked linked before
  simp only [checkHandlerEdge, linked, owned, Bool.and_eq_true, decide_eq_true_eq, beq_iff_eq] at checked
  exact ⟨caught_frame_keeps_continuations supported failed caught linked, checked.1.1, checked.1.2,
    targetFacts, framesChecked⟩

theorem checked_scoped_frames_preserved
    (valid : validate rows labels entries owner certificate = true)
    (owned : owner pc = some active) (before : HoldsAnnotation (annotation certificate pc) store)
    (stack : CheckedFrames rows labels owner certificate active frames)
    (step : sourceFrameStepC (program rows labels) pc scratch store frames = (.next next output, rest)) :
    next < rows.length ∧ HoldsAnnotation (annotation certificate next) output ∧
      ∃ nextOwner, owner next = some nextOwner ∧ CheckedFrames rows labels owner certificate nextOwner rest := by
  have frameValid := (by simpa only [validate, Bool.and_eq_true] using valid :
    validateFrameProgram rows labels entries owner certificate = true ∧ _).1
  cases lookup : rows[pc]? with
  | none => simp [sourceFrameStepC, program, lookup] at step
  | some row =>
    let scope := scopeAt (fun index => rows[index]?) pc
    have scopedStep : sourceScopedFrameRow labels scope pc row scratch store frames =
        (.next next output, rest) := by
      simpa only [sourceFrameStepC, program, lookup] using step
    have unaltered (same : sourceRowC labels scope pc row store = sourceRow labels pc row store) :
        next < rows.length ∧ HoldsAnnotation (annotation certificate next) output ∧
          ∃ nextOwner, owner next = some nextOwner ∧ CheckedFrames rows labels owner certificate nextOwner rest := by
      have ordinary : sourceScopedFrameRow labels scope pc row scratch store frames =
          sourceFrameRow labels pc row scratch store frames := by
        cases row <;> simp only [sourceScopedFrameRow, sourceFrameRow, same]
      rw [ordinary] at scopedStep
      apply checked_frames_preserved frameValid owned before stack (scratch := scratch)
      simpa only [sourceFrameStep, program, lookup] using scopedStep
    cases outcome : sourceRow labels pc row store with
    | next dest state => exact unaltered (by simp only [sourceRowC, outcome])
    | halt state => exact unaltered (by simp only [sourceRowC, outcome])
    | abort failure =>
      cases handler : scope.target failure with
      | none => exact unaltered (by simp only [sourceRowC, outcome, handler])
      | some label =>
        cases linked : labels label with
        | none =>
          have checked := validated_handler_edge valid lookup handler
          simp [checkHandlerEdge, linked] at checked
        | some target =>
          have allowed := (frame_node_operands (frame_lookup_checked frameValid lookup).2 before).2
          have supported : Supported row := by
            cases row <;> simp_all [Supported, sourceRow, Scope.target]
            all_goals subst failure; simp at handler
          obtain ⟨handled, bound, ownerTarget, facts, framesChecked⟩ :=
            checked_caught_frame_preserved valid lookup owned before stack supported outcome handler linked
          rw [handled] at scopedStep
          cases scopedStep
          exact ⟨bound, facts, active, ownerTarget, framesChecked⟩

theorem checked_scoped_frame_step
    (valid : validate rows labels entries owner certificate = true)
    (before : HoldsAnnotation (annotation certificate pc) source)
    (frames : FramesRelated sources targets) (related : Rel source target)
    (scratch : ∀ location, targetScratch location = enc (sourceScratch location)) :
    StackRelated (sourceFrameStepC (program rows labels) pc sourceScratch source sources)
      (targetFrameStepC (program rows labels) pc targetScratch target targets) := by
  cases lookup : rows[pc]? with
  | none => simpa [sourceFrameStepC, targetFrameStepC, program, lookup, StackRelated, Related] using FramesRelated.nil
  | some row =>
    simpa only [sourceFrameStepC, targetFrameStepC, program, lookup] using
      checked_scoped_frame_row valid lookup before frames related scratch

theorem checked_scoped_frame_prefixes
    (valid : validate rows labels entries owner certificate = true)
    (fuel : Nat) (owned : owner pc = some active)
    (before : HoldsAnnotation (annotation certificate pc) source)
    (stack : CheckedFrames rows labels owner certificate active sources)
    (frames : FramesRelated sources targets) (related : Rel source target)
    (scratch : ∀ location, targetScratch location = enc (sourceScratch location)) :
    StackRelated
      (runFrames (fun atPC => sourceFrameStepC (program rows labels) atPC sourceScratch) fuel pc source sources)
      (runFrames (fun atPC => targetFrameStepC (program rows labels) atPC targetScratch) fuel pc target targets) := by
  apply frame_prefixes_simulate
    (invariant := fun pc store frames =>
      HoldsAnnotation (annotation certificate pc) store ∧
        ∃ active, owner pc = some active ∧ CheckedFrames rows labels owner certificate active frames)
    _ _ fuel ⟨before, active, owned, stack⟩ frames related
  · rintro _ _ _ _ _ _ ⟨holds, _, owns, saved⟩ step
    exact (checked_scoped_frames_preserved valid owns holds saved step).2
  · rintro _ _ _ _ _ ⟨holds, _⟩ saved relatedState
    exact checked_scoped_frame_step valid holds saved relatedState scratch

theorem checked_scoped_entry_prefixes
    (valid : validate rows labels entries owner certificate = true)
    (entryOwned : owner entry = some entry) (entryFacts : annotation certificate entry = [])
    (fuel : Nat) (related : Rel source target)
    (scratch : ∀ location, targetScratch location = enc (sourceScratch location)) :
    StackRelated
      (runFrames (fun pc => sourceFrameStepC (program rows labels) pc sourceScratch) fuel entry source [])
      (runFrames (fun pc => targetFrameStepC (program rows labels) pc targetScratch) fuel entry target []) := by
  have initial : HoldsAnnotation (annotation certificate entry) source :=
    entryFacts ▸ empty_annotation_holds source
  exact checked_scoped_frame_prefixes valid fuel entryOwned initial .empty .nil related scratch

example : checkHandlerEdge (fun _ => some 1) (fun _ => some 0) 2
    [[(.slot 0, .bool)], [(.slot 0, .bool)]] 0 (some 42) = true := by decide

example : checkHandlerEdge (fun _ => some 1) some 2
    [[(.slot 0, .bool)], [(.slot 0, .bool)]] 0 (some 42) = false := by decide

example : checkHandlerEdge (fun _ => some 1) (fun _ => some 0) 2
    [[], [(.slot 0, .bool)]] 0 (some 42) = false := by decide

end ScopedCertificates

def sourceStepC (program : Program) (pc : Nat) (s : Store) : Outcome Store :=
  match program.rows pc with
  | some row => sourceRowC program.labels (scopeAt program.rows pc) pc row s
  | none => .abort .unreachable

def targetStepC (program : Program) (pc : Nat) (m : Mach) : Outcome Mach :=
  match program.rows pc with
  | some row => targetRowC program.labels (scopeAt program.rows pc) pc row m
  | none => .abort .unreachable

structure InvariantC (program : Program) (condition : Nat → Store → Prop) : Prop where
  operands : ∀ pc s row, condition pc s → program.rows pc = some row →
    Supported row ∧ Operands row s
  preserved : ∀ pc s next state, condition pc s →
    sourceStepC program pc s = .next next state → condition next state

theorem step_simulatesC (program : Program) (condition : Nat → Store → Prop)
    (invariant : InvariantC program condition) (pc : Nat) (s : Store) (m : Mach)
    (holds : condition pc s) (related : Rel s m) :
    Related (sourceStepC program pc s) (targetStepC program pc m) := by
  cases row : program.rows pc with
  | none => simp [sourceStepC, targetStepC, row, Related]
  | some instruction =>
    obtain ⟨supported, operands⟩ := invariant.operands pc s instruction holds row
    simpa [sourceStepC, targetStepC, row] using
      row_simulatesC program.labels _ pc instruction s m supported operands related

def runSourceC (fuel : Nat) (program : Program) := runSteps (sourceStepC program) fuel
def runTargetC (fuel : Nat) (program : Program) := runSteps (targetStepC program) fuel

/-- Every finite execution prefix agrees under trap scopes: the same rows
run, the same handler labels are reached, and the same failures abort. -/
theorem prefixes_simulateC (program : Program) (condition : Nat → Store → Prop)
    (invariant : InvariantC program condition) (fuel pc : Nat) (s : Store) (m : Mach)
    (holds : condition pc s) (related : Rel s m) :
    Related (runSourceC fuel program pc s) (runTargetC fuel program pc m) := by
  induction fuel generalizing pc s m with
  | zero => exact ⟨rfl, related⟩
  | succ fuel ih =>
    have sim := step_simulatesC program condition invariant pc s m holds related
    simp only [runSourceC, runTargetC, runSteps_succ]
    cases hs : sourceStepC program pc s with
    | next next state =>
      cases ht : targetStepC program pc m with
      | next target machine =>
        obtain ⟨same, rel⟩ : next = target ∧ Rel state machine := by
          simpa [hs, ht, Related] using sim
        subst target
        exact ih next state machine (invariant.preserved pc s next state holds hs) rel
      | halt machine => simp [hs, ht, Related] at sim
      | abort failure => simp [hs, ht, Related] at sim
    | halt state =>
      cases ht : targetStepC program pc m with
      | halt machine => simpa [hs, ht, Related] using sim
      | next target machine => simp [hs, ht, Related] at sim
      | abort failure => simp [hs, ht, Related] at sim
    | abort failure =>
      cases ht : targetStepC program pc m with
      | abort target => simpa [hs, ht, Related] using sim
      | next target machine => simp [hs, ht, Related] at sim
      | halt machine => simp [hs, ht, Related] at sim

namespace ScopedVariants

open Vesper.CodegenFlowValidation Vesper.CodegenFlowValidation.VariantFacts

/-- A caught failure carries both numeric and guarded facts from the
failing row's incoming state to the handler. -/
def checkVariantHandler (labels : Labels) (certificate : VariantCertificate)
    (pc : Nat) (handler : Option Nat) : Bool :=
  match handler with
  | none => true
  | some label =>
    match labels label with
    | none => false
    | some target =>
      let before := factsOf (annotation certificate.ranges pc)
      entails before (annotation certificate.ranges target) &&
        checkVariantJoin (variantAt certificate pc) before (variantAt certificate target)

def validate (rows : List Lir) (labels : Labels) (certificate : VariantCertificate) : Bool :=
  validateVariantProgram rows labels certificate && rows.zipIdx.all fun (_, pc) =>
    let scope := scopeAt (fun index => rows[index]?) pc
    checkVariantHandler labels certificate pc (scope.target .overflow) &&
      checkVariantHandler labels certificate pc (scope.target .divZero)

theorem checked_variant_handler
    (checked : checkVariantHandler labels certificate pc (some label) = true)
    (linked : labels label = some target) (before : certificate.holds pc memory) :
    certificate.holds target memory := by
  simp only [checkVariantHandler, linked, Bool.and_eq_true] at checked
  have facts := annotation_holds before.1
  exact ⟨entailment_sound checked.1 facts, checked_variant_join_holds before.2 facts checked.2⟩

theorem variant_scoped_invariant (valid : validate rows labels certificate = true) :
    InvariantC (program rows labels) certificate.holds := by
  simp only [validate, Bool.and_eq_true] at valid
  have ordinary := variant_validation_invariant valid.1
  refine ⟨ordinary.operands, ?_⟩
  intro pc memory next state before step
  cases found : rows[pc]? with
  | none => simp [sourceStepC, program, found] at step
  | some row =>
    simp only [sourceStepC, program, found, sourceRowC] at step
    cases executed : sourceRow labels pc row memory with
    | next destination output =>
      simp only [executed, Outcome.next.injEq] at step
      obtain ⟨rfl, rfl⟩ := step
      exact ordinary.preserved pc memory destination output before
        (by simpa only [sourceStep, program, found] using executed)
    | halt output => simp [executed] at step
    | abort failure =>
      let scope := scopeAt (fun index => rows[index]?) pc
      rw [executed] at step
      change (match scope.target failure with
        | some label => jump labels label memory
        | none => .abort failure) = .next next state at step
      have allChecks := List.all_eq_true.mp valid.2 (row, pc) (List.mk_mem_zipIdx_iff_getElem?.mpr found)
      change (checkVariantHandler labels certificate pc (scope.target .overflow) &&
        checkVariantHandler labels certificate pc (scope.target .divZero)) = true at allChecks
      simp only [Bool.and_eq_true] at allChecks
      cases caught : scope.target failure with
      | none => simp [caught] at step
      | some label =>
        have checked : checkVariantHandler labels certificate pc (some label) = true := by
          cases failure <;> first
            | exact caught ▸ allChecks.1
            | exact caught ▸ allChecks.2
            | simp [Scope.target] at caught
        have handlerStep : jump labels label memory = .next next state := by
          simpa only [caught] using step
        cases linked : labels label with
        | none => simp [jump, linked] at handlerStep
        | some target =>
          simp only [jump, linked, Outcome.next.injEq] at handlerStep
          obtain ⟨rfl, rfl⟩ := handlerStep
          exact checked_variant_handler checked linked before

theorem checked_scoped_variant_prefixes (valid : validate rows labels certificate = true)
    (fuel pc : Nat) (memory : Store) (machine : Mach) (before : certificate.holds pc memory)
    (related : Rel memory machine) :
    Related (runSourceC fuel (program rows labels) pc memory)
      (runTargetC fuel (program rows labels) pc machine) :=
  prefixes_simulateC _ _ (variant_scoped_invariant valid) fuel pc memory machine before related

open Vesper.CodegenFlowValidation.CallSummaries Vesper.CodegenControlFlow.Calls

def checkFrameHandler (labels : Labels) (owner : Nat → Option Nat) (size : Nat)
    (certificate : VariantCertificate) (pc : Nat) (handler : Option Nat) : Bool :=
  ScopedCertificates.checkHandlerEdge labels owner size certificate.ranges pc handler &&
    checkVariantHandler labels certificate pc handler

def catchable (row : Lir) (failure : Failure) : Bool :=
  match row, failure with
  | .arith .., .overflow | .arith .., .divZero | .neg .., .overflow => true
  | .trap .overflow, .overflow | .trap .divZero, .divZero => true
  | _, _ => false

theorem caught_row_is_catchable {failure : Failure} {scope : Scope}
    (failed : sourceRow labels pc row store = .abort failure)
    (caught : scope.target failure = some label) : catchable row failure = true := by
  have kind : failure = .overflow ∨ failure = .divZero := by
    cases failure <;> simp_all [Scope.target]
  have noJump {destination : Nat} (jumped : jump labels destination store = .abort failure) : False := by
    cases linked : labels destination with
    | some target => simp [jump, linked] at jumped
    | none =>
      simp [jump, linked] at jumped
      simp [← jumped] at kind
  cases row
  all_goals try solve | simp [sourceRow, lirStep, advance] at failed
  case arith => rcases kind with rfl | rfl <;> rfl
  case neg k d a =>
    by_cases fitsValue : fits k (-(store (.slot a))) = true
    · simp [sourceRow, lirStep, advance, fitsValue] at failed
    · simp [sourceRow, lirStep, advance, fitsValue] at failed
      rw [← failed]
      rfl
  case trap f =>
    simp [sourceRow, lirStep, advance] at failed
    rw [← failed]
    have trapKind : f = .overflow ∨ f = .divZero := by simpa only [← failed] using kind
    rcases trapKind with rfl | rfl <;> rfl
  case call => simp [sourceRow] at failed; simp [← failed] at kind
  case enter => simp [sourceRow] at failed; simp [← failed] at kind
  case jump => exact False.elim (noJump failed)
  case branchZero =>
    simp only [sourceRow] at failed
    split at failed
    · exact False.elim (noJump failed)
    · contradiction

def validateFrames (rows : List Lir) (labels : Labels) (entries : Nat → Option Summary)
    (owner : Nat → Option Nat) (post : Nat → List GuardedRange) (certificate : VariantCertificate) : Bool :=
  validateGuardedFrameProgram rows labels entries owner post certificate && rows.zipIdx.all fun (row, pc) =>
    let scope := scopeAt (fun index => rows[index]?) pc
    (!catchable row .overflow || checkFrameHandler labels owner rows.length certificate pc (scope.target .overflow)) &&
      (!catchable row .divZero || checkFrameHandler labels owner rows.length certificate pc (scope.target .divZero))

private theorem validated_frame_handler {failure : Failure}
    (valid : validateFrames rows labels entries owner post certificate = true)
    (lookup : rows[pc]? = some row)
    (failed : sourceRow labels pc row store = .abort failure)
    (caught : (scopeAt (fun index => rows[index]?) pc).target failure = some label) :
    checkFrameHandler labels owner rows.length certificate pc (some label) = true := by
  simp only [validateFrames, Bool.and_eq_true] at valid
  have checks := List.all_eq_true.mp valid.2 (row, pc) (List.mk_mem_zipIdx_iff_getElem?.mpr lookup)
  simp only [Bool.and_eq_true] at checks
  have possible := caught_row_is_catchable failed caught
  cases failure <;> first
    | simpa only [possible, Bool.not_true, Bool.false_or, caught] using checks.1
    | simpa only [possible, Bool.not_true, Bool.false_or, caught] using checks.2
    | simp [Scope.target] at caught

/-- The guarded check carries the active owner and its store facts to a
caught failure's handler. -/
theorem checked_scoped_guarded_handler {failure : Failure}
    (valid : validateFrames rows labels entries owner post certificate = true)
    (lookup : rows[pc]? = some row) (owned : owner pc = some active)
    (before : certificate.holds pc store)
    (failed : sourceRow labels pc row store = .abort failure)
    (caught : (scopeAt (fun index => rows[index]?) pc).target failure = some label)
    (linked : labels label = some target) :
    target < rows.length ∧ owner target = some active ∧ certificate.holds target store := by
  have checked := validated_frame_handler valid lookup failed caught
  simp only [checkFrameHandler, Bool.and_eq_true] at checked
  have facts := checked_variant_handler checked.2 linked before
  simp only [ScopedCertificates.checkHandlerEdge, linked, owned, Bool.and_eq_true,
    decide_eq_true_eq, beq_iff_eq] at checked
  exact ⟨checked.1.1.1, checked.1.1.2, facts⟩

theorem checked_scoped_guarded_frames_preserved
    (valid : validateFrames rows labels entries owner post certificate = true)
    (owned : owner pc = some active) (before : certificate.holds pc store)
    (stack : CheckedGuardedFrames rows labels owner certificate active frames)
    (step : ScopedCertificates.sourceFrameStepC (program rows labels) pc scratch store frames =
      (.next next output, rest)) :
    next < rows.length ∧ certificate.holds next output ∧
      ∃ nextOwner, owner next = some nextOwner ∧ CheckedGuardedFrames rows labels owner certificate nextOwner rest := by
  have frameValid : validateGuardedFrameProgram rows labels entries owner post certificate = true := by
    simp only [validateFrames, Bool.and_eq_true] at valid
    exact valid.1
  cases lookup : rows[pc]? with
  | none => simp [ScopedCertificates.sourceFrameStepC, program, lookup] at step
  | some row =>
    let scope := scopeAt (fun index => rows[index]?) pc
    have scopedStep : sourceScopedFrameRow labels scope pc row scratch store frames =
        (.next next output, rest) := by
      simpa only [ScopedCertificates.sourceFrameStepC, program, lookup] using step
    have unaltered (same : sourceRowC labels scope pc row store = sourceRow labels pc row store) :
        next < rows.length ∧ certificate.holds next output ∧
          ∃ nextOwner, owner next = some nextOwner ∧ CheckedGuardedFrames rows labels owner certificate nextOwner rest := by
      have ordinary : sourceScopedFrameRow labels scope pc row scratch store frames =
          sourceFrameRow labels pc row scratch store frames := by
        cases row <;> simp only [sourceScopedFrameRow, sourceFrameRow, same]
      rw [ordinary] at scopedStep
      apply checked_guarded_frames_preserved frameValid owned before stack (scratch := scratch)
      simpa only [sourceFrameStep, program, lookup] using scopedStep
    cases outcome : sourceRow labels pc row store with
    | next dest state => exact unaltered (by simp only [sourceRowC, outcome])
    | halt state => exact unaltered (by simp only [sourceRowC, outcome])
    | abort failure =>
      cases handler : scope.target failure with
      | none => exact unaltered (by simp only [sourceRowC, outcome, handler])
      | some label =>
        have checked := validated_frame_handler valid lookup outcome handler
        simp only [checkFrameHandler, Bool.and_eq_true] at checked
        cases linked : labels label with
        | none => simp [ScopedCertificates.checkHandlerEdge, linked] at checked
        | some target =>
          have allowed := (guarded_frame_node_operands (guarded_frame_lookup frameValid lookup).2 before).2
          have supported : Supported row := by
            cases row <;> simp_all [Supported, sourceRow, Scope.target]
            all_goals subst failure; simp at handler
          have handled := caught_frame_keeps_continuations supported (scratch := scratch)
            (frames := frames) outcome handler linked
          rw [handled] at scopedStep
          cases scopedStep
          have facts := checked_variant_handler checked.2 linked before
          simp only [ScopedCertificates.checkHandlerEdge, linked, owned, Bool.and_eq_true,
            decide_eq_true_eq, beq_iff_eq] at checked
          exact ⟨checked.1.1.1, facts, active, checked.1.1.2, stack⟩

theorem checked_scoped_guarded_frame_prefixes
    (valid : validateFrames rows labels entries owner post certificate = true)
    (fuel : Nat) (owned : owner pc = some active) (before : certificate.holds pc source)
    (stack : CheckedGuardedFrames rows labels owner certificate active sources)
    (frames : FramesRelated sources targets) (related : Rel source target)
    (scratch : ∀ location, targetScratch location = enc (sourceScratch location)) :
    StackRelated
      (runFrames (fun atPC => ScopedCertificates.sourceFrameStepC (program rows labels) atPC sourceScratch)
        fuel pc source sources)
      (runFrames (fun atPC => ScopedCertificates.targetFrameStepC (program rows labels) atPC targetScratch)
        fuel pc target targets) := by
  apply frame_prefixes_simulate
    (invariant := fun pc store frames =>
      certificate.holds pc store ∧
        ∃ active, owner pc = some active ∧ CheckedGuardedFrames rows labels owner certificate active frames)
    _ _ fuel ⟨before, active, owned, stack⟩ frames related
  · rintro _ _ _ _ _ _ ⟨holds, _, owns, saved⟩ step
    exact (checked_scoped_guarded_frames_preserved valid owns holds saved step).2
  · rintro atPc s ss m ms ⟨holds, _⟩ saved rel
    cases found : rows[atPc]? with
    | none =>
      simpa [ScopedCertificates.sourceFrameStepC, ScopedCertificates.targetFrameStepC,
        program, found, StackRelated, Related] using FramesRelated.nil
    | some row =>
      have frameValid : validateGuardedFrameProgram rows labels entries owner post certificate = true := by
        simp only [validateFrames, Bool.and_eq_true] at valid
        exact valid.1
      obtain ⟨typed, allowed⟩ := guarded_frame_node_operands (guarded_frame_lookup frameValid found).2 holds
      simpa only [ScopedCertificates.sourceFrameStepC, ScopedCertificates.targetFrameStepC,
        program, found] using scoped_frame_row_simulates row saved rel typed allowed scratch

def validateEntryFrames (rows : List Lir) (labels : Labels) (entries : Nat → Option Summary)
    (owner : Nat → Option Nat) (post : Nat → List GuardedRange)
    (certificate : VariantCertificate) (entry : Nat) : Bool :=
  let state := variantAt certificate entry
  validateFrames rows labels entries owner post certificate &&
    decide (entry < rows.length) && owner entry == some entry &&
    (annotation certificate.ranges entry).isEmpty &&
    state.guards.isEmpty && state.values.isEmpty && state.tests.isEmpty

/-- A validated program entry starts with no required facts and an empty
call stack. Its finite prefixes preserve the source/target relation. -/
theorem checked_scoped_guarded_entry_prefixes
    (valid : validateEntryFrames rows labels entries owner post certificate entry = true)
    (fuel : Nat) (related : Rel source target)
    (scratch : ∀ location, targetScratch location = enc (sourceScratch location)) :
    StackRelated
      (runFrames (fun atPC => ScopedCertificates.sourceFrameStepC (program rows labels) atPC sourceScratch)
        fuel entry source [])
      (runFrames (fun atPC => ScopedCertificates.targetFrameStepC (program rows labels) atPC targetScratch)
        fuel entry target []) := by
  simp only [validateEntryFrames, Bool.and_eq_true, decide_eq_true_eq, beq_iff_eq] at valid
  obtain ⟨⟨⟨⟨⟨⟨framesValid, _⟩, owned⟩, ranges⟩, guards⟩, values⟩, tests⟩ := valid
  have initial : certificate.holds entry source := by
    simp [VariantCertificate.holds, HoldsAnnotation, VariantState.holds, HoldsValues,
      List.isEmpty_iff.mp ranges, List.isEmpty_iff.mp guards, List.isEmpty_iff.mp values, List.isEmpty_iff.mp tests]
  exact checked_scoped_guarded_frame_prefixes framesValid fuel owned initial .empty .nil related scratch

end ScopedVariants

/-- With no `scope` row the scoped semantics is the original one. -/
theorem scopeAt_default (rows : Nat → Option Lir)
    (none : ∀ pc o d, rows pc ≠ some (.scope o d)) (pc : Nat) :
    scopeAt rows pc = .default := by
  induction pc with
  | zero => rfl
  | succ pc ih =>
    rw [scopeAt_succ]
    split
    · rename_i o d h; exact absurd h (none pc o d)
    · exact ih

theorem sourceRowC_default (labels : Labels) (pc : Nat) (row : Lir) (s : Store) :
    sourceRowC labels .default pc row s = sourceRow labels pc row s := by
  unfold sourceRowC
  cases sourceRow labels pc row s <;> simp [default_catches_nothing]

theorem targetRowC_default (labels : Labels) (pc : Nat) (row : Lir) (m : Mach) :
    targetRowC labels .default pc row m = targetRow labels pc row m := by
  rw [targetRow_eq]
  unfold targetRowC
  cases runBlockX (select row) m <;> simp [default_catches_nothing]

/-! ## Example: `u8` overflow caught by a handler -/

/-- `scope 5 1; 255 + 1 (u8); ret; label 5 (the handler); ret`. -/
def caughtProgram : Program where
  rows := fun pc =>
    match pc with
    | 0 => some (.scope 5 div0Exit)
    | 1 => some (.const 0 255)
    | 2 => some (.const 1 1)
    | 3 => some (.arith .add .u8 2 0 1)
    | 4 => some .ret
    | 5 => some (.label 5)
    | 6 => some .ret
    | _ => none
  labels := fun l => if l = 5 then some 5 else none

/-- The source reaches the handler and halts there. -/
theorem caught_source (s : Store) :
    runSourceC 6 caughtProgram 0 s = .halt (upd (upd s (.slot 0) 255) (.slot 1) 1) := by
  simp [runSourceC, sourceStepC, sourceRowC, sourceRow, caughtProgram, lirStep,
    advance, checkedArith, fits, Kind.lo, Kind.hi, upd, Scope.target, ovfExit, div0Exit,
    jump, Res.bind]

/-- The operand ranges the example's rows rely on, as an invariant. -/
def caughtCondition (pc : Nat) (s : Store) : Prop :=
  (pc = 3 → s (.slot 0) = 255 ∧ s (.slot 1) = 1) ∧ (pc = 2 → s (.slot 0) = 255)

theorem caught_invariant : InvariantC caughtProgram caughtCondition := by
  constructor
  · intro pc s row h fetch
    simp only [caughtProgram] at fetch
    split at fetch <;> simp only [Option.some.injEq, reduceCtorEq] at fetch <;> subst fetch
    all_goals simp [Supported, Operands, Typed]
    obtain ⟨h0, h1⟩ := h.1 rfl
    simp [InRange, Kind.lo, Kind.hi, h0, h1]
  · intro pc s next state h step
    rcases pc with _ | _ | _ | _ | _ | _ | _ | pc
    all_goals simp [sourceStepC, sourceRowC, sourceRow, lirStep, advance, caughtProgram,
      checkedArith, fits, Kind.lo, Kind.hi, Scope.target, ovfExit, div0Exit, jump,
      Res.bind] at step
    all_goals try (obtain ⟨rfl, rfl⟩ := step)
    all_goals simp_all [caughtCondition, upd]

/-- The compiled code takes the same path, and the general theorem gives a
machine state related to the source's at the handler. -/
theorem caught_target (s : Store) (m : Mach) (related : Rel s m) :
    ∃ m', runTargetC 6 caughtProgram 0 m = .halt m' ∧
      Rel (upd (upd s (.slot 0) 255) (.slot 1) 1) m' := by
  have sim := prefixes_simulateC caughtProgram caughtCondition caught_invariant 6 0 s m
    (by simp [caughtCondition]) related
  rw [caught_source] at sim
  cases ht : runTargetC 6 caughtProgram 0 m with
  | halt m' => exact ⟨m', rfl, by simpa [ht, Related] using sim⟩
  | next q m' => simp [ht, Related] at sim
  | abort f => simp [ht, Related] at sim

end Vesper.CodegenFailScope

#print axioms Vesper.CodegenFailScope.default_catches_nothing
#print axioms Vesper.CodegenFailScope.fault_not_caught
#print axioms Vesper.CodegenFailScope.runBlockX_toRes
#print axioms Vesper.CodegenFailScope.step_memory
#print axioms Vesper.CodegenFailScope.stores_never_abort
#print axioms Vesper.CodegenFailScope.abort_preserves_memory
#print axioms Vesper.CodegenFailScope.select_storesLast
#print axioms Vesper.CodegenFailScope.targetRow_eq
#print axioms Vesper.CodegenFailScope.rel_of_memory
#print axioms Vesper.CodegenFailScope.row_simulatesC
#print axioms Vesper.CodegenFailScope.scoped_frame_row_simulates
#print axioms Vesper.CodegenFailScope.caught_frame_keeps_continuations
#print axioms Vesper.CodegenFailScope.ScopedCertificates.checked_handler_entry
#print axioms Vesper.CodegenFailScope.ScopedCertificates.checked_scoped_frame_row
#print axioms Vesper.CodegenFailScope.ScopedCertificates.checked_scoped_handler
#print axioms Vesper.CodegenFailScope.ScopedCertificates.checked_caught_frame_preserved
#print axioms Vesper.CodegenFailScope.ScopedCertificates.checked_scoped_frame_prefixes
#print axioms Vesper.CodegenFailScope.ScopedCertificates.checked_scoped_entry_prefixes
#print axioms Vesper.CodegenFailScope.step_simulatesC
#print axioms Vesper.CodegenFailScope.prefixes_simulateC
#print axioms Vesper.CodegenFailScope.ScopedVariants.checked_variant_handler
#print axioms Vesper.CodegenFailScope.ScopedVariants.checked_scoped_variant_prefixes
#print axioms Vesper.CodegenFailScope.ScopedVariants.checked_scoped_guarded_frame_prefixes
#print axioms Vesper.CodegenFailScope.ScopedVariants.checked_scoped_guarded_entry_prefixes
#print axioms Vesper.CodegenFailScope.scopeAt_default
#print axioms Vesper.CodegenFailScope.sourceRowC_default
#print axioms Vesper.CodegenFailScope.targetRowC_default
#print axioms Vesper.CodegenFailScope.caught_source
#print axioms Vesper.CodegenFailScope.caught_invariant
#print axioms Vesper.CodegenFailScope.caught_target
#print axioms Vesper.CodegenFailScope.ScopedCertificates.checked_scoped_frame_step
#print axioms Vesper.CodegenFailScope.ScopedCertificates.checked_scoped_frames_preserved
#print axioms Vesper.CodegenFailScope.ScopedVariants.caught_row_is_catchable
#print axioms Vesper.CodegenFailScope.ScopedVariants.checked_scoped_guarded_frames_preserved
#print axioms Vesper.CodegenFailScope.ScopedVariants.checked_scoped_guarded_handler
#print axioms Vesper.CodegenFailScope.ScopedVariants.variant_scoped_invariant
#print axioms Vesper.CodegenFailScope.compactSlotReloads_storesLast
