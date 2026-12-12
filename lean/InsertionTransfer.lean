import ComaSource
import SortPartitionSource

namespace Vesper.ComaTranslation.Insertion
open Kernel.Obligation SortPartitionSource

-- The matched transfer takes a condition and two
-- independently observable values. They need not have different keys.
def test : Nat := 0
def first : Nat := 1
def second : Nat := 2

def probes (c a b : Bool) : Assignment :=
  fun i => if i = test then c else if i = first then a else b

def always (f : Formula) := Formula.given (.given (.input test) (.input test)) f

theorem always_run (f : Formula) (σ : Assignment) :
    (always f).run σ = true ↔ f.run σ = true := by
  simp only [always, Formula.run_given, Formula.run]
  simp

def decisionCode (onLess otherwiseLess includesPair : Bool) : Code :=
  .branch (.var test)
    (.var (if onLess && includesPair then second else first))
    (.var (if otherwiseLess && includesPair then second else first))

def selectHead : Code := .branch (.var test) (.var second) (.var first)

def decisionFormula (onLess otherwiseLess includesPair : Bool) :=
  always (.same (decisionCode onLess otherwiseLess includesPair).formula selectHead.formula)

def writeCode (moveOld placeHeld : Bool) : Code × Code :=
  let saved := Code.var (if placeHeld then first else second)
  let moved := Code.var (if moveOld then second else first)
  (.branch (.var test) saved (.var second), .branch (.var test) moved saved)

def writeFormula (moveOld placeHeld : Bool) :=
  let actual := writeCode moveOld placeHeld
  let expected : Code × Code :=
    (.branch (.var test) (.var first) (.var second), .branch (.var test) (.var second) (.var first))
  always (.both (.same actual.1.formula expected.1.formula)
                (.same actual.2.formula expected.2.formula))

theorem decision_sound {onLess otherwiseLess : Bool} {cutoff : Nat} (bound : 2 ≤ cutoff)
    (proof : ∀ σ, (decisionFormula onLess otherwiseLess (decide (cutoff = 2))).run σ = true) :
    (∀ n, cutoff ≤ n ↔ 2 ≤ n) ∧
    ∀ less, shiftDecision onLess otherwiseLess true less = less := by
  apply decision_receipt bound
  intro less earlier later
  have h := proof (probes less earlier later)
  rw [decisionFormula, always_run, Formula.run_same, Code.formula_run, Code.formula_run] at h
  cases onLess <;> cases otherwiseLess <;>
    by_cases used : cutoff = 2 <;>
      simp [decisionCode, selectHead, Code.run, probes, first, second, test, used] at h ⊢ <;> exact h

theorem write_sound {moveOld placeHeld : Bool}
    (proof : ∀ σ, (writeFormula moveOld placeHeld).run σ = true) :
    ∀ shift held old, shiftPayload moveOld placeHeld shift held old =
      (if shift then (held, old) else (old, held)) := by
  intro shift held old
  have h := proof (probes shift held old)
  simp only [writeFormula, always_run, Formula.run_both, Formula.run_same, Code.formula_run] at h
  cases moveOld <;> cases placeHeld <;> cases shift <;>
    simp [writeCode, Code.run, shiftPayload, probes, first, second, test] at h ⊢ <;> exact h

-- This accepts a heterogeneous manifest including unrelated obligations.
-- Both independent recipes must be covered by requests in the same
-- checked stream. No obligations or source assumptions come from its keys.
def checks (manifest receipt : ByteArray) (onLess otherwiseLess moveOld placeHeld : Bool)
    (cutoff : Nat) :=
  checkDerived manifest receipt
    [decisionFormula onLess otherwiseLess (decide (cutoff = 2)), writeFormula moveOld placeHeld]

theorem checks_sound {manifest receipt : ByteArray} {onLess otherwiseLess moveOld placeHeld : Bool}
    {cutoff : Nat} (bound : 2 ≤ cutoff)
    (ok : checks manifest receipt onLess otherwiseLess moveOld placeHeld cutoff = true) :
    (∀ n, cutoff ≤ n ↔ 2 ≤ n) ∧
    (∀ less, shiftDecision onLess otherwiseLess true less = less) ∧
    (∀ shift held old, shiftPayload moveOld placeHeld shift held old =
      (if shift then (held, old) else (old, held))) := by
  have result := checkDerived_sound ok
  obtain ⟨entry, decision⟩ := decision_sound bound (onLess := onLess) (otherwiseLess := otherwiseLess)
    (result _ (List.Mem.head _))
  exact ⟨entry, decision, write_sound (result _ (List.Mem.tail _ (List.Mem.head _)))⟩

theorem checked_insertion_step {manifest receipt : ByteArray}
    {onLess otherwiseLess moveOld placeHeld : Bool} {cutoff : Nat} (bound : 2 ≤ cutoff)
    (ok : checks manifest receipt onLess otherwiseLess moveOld placeHeld cutoff = true)
    (cmp : α → α → Ordering) (x y hole : α) (pre rest post : List α) :
    let dst := pre ++ (y :: rest).reverse ++ hole :: post
    let j := pre.length + rest.length + 1
    (if shiftDecision onLess otherwiseLess true (decide (cmp x y = .lt)) then
      SortRunComposition.insertInto cmp x (dst.set j (if moveOld then y else x)) (j - 1) rest
    else dst.set j (if placeHeld then x else hole)) =
      pre ++ SortRunComposition.shiftInsert cmp x (y :: rest) ++ post := by
  obtain ⟨_, decisions, writes⟩ := checks_sound bound ok
  exact shift_step (cmp := cmp) decisions writes x y hole pre rest post

theorem rejects_wrong_step {manifest receipt : ByteArray} {onLess otherwiseLess moveOld placeHeld : Bool}
    {cutoff : Nat} (bound : 2 ≤ cutoff)
    (wrong : cutoff ≠ 2 ∨ onLess = false ∨ otherwiseLess = true ∨ moveOld = false ∨ placeHeld = false) :
    checks manifest receipt onLess otherwiseLess moveOld placeHeld cutoff = false := by
  apply Bool.eq_false_iff.mpr
  intro ok
  obtain ⟨entry, decisions, writes⟩ := checks_sound bound ok
  obtain ⟨rfl, rfl, rfl, rfl⟩ := shift_observations decisions writes
  have eq := Nat.le_antisymm ((entry 2).mpr (Nat.le_refl _)) bound
  simp [eq] at wrong

-- The four choices read by sort_steps.insertion. A missing final store
-- leaves the hole unchanged. It does not restore the previous element.
structure Step where
  onLess : Bool
  otherwiseLess : Bool
  moveOld : Bool
  placeHeld : Bool

namespace Step

def validatesBytes (s : Step) (manifest receipt : ByteArray) : Bool :=
  checks manifest receipt s.onLess s.otherwiseLess s.moveOld s.placeHeld 2

theorem validated {s : Step} {manifest receipt : ByteArray}
    (ok : s.validatesBytes manifest receipt = true) :
    s = ⟨true, false, true, true⟩ := by
  obtain ⟨_, decisions, writes⟩ := checks_sound (Nat.le_refl 2) ok
  obtain ⟨yes, no, moved, placed⟩ := shift_observations decisions writes
  cases s
  simp_all

def move (s : Step) (cmp : α → α → Ordering) (x : α) (lo : Nat)
    (dst : List α) (j : Nat) : List α :=
  let finish := if s.placeHeld then dst.set j x else dst
  if lo < j then
    let y := dst[j - 1]?.getD x
    if (if cmp x y = .lt then s.onLess else s.otherwiseLess) then
      move s cmp x lo (dst.set j (if s.moveOld then y else x)) (j - 1)
    else finish
  else finish
termination_by j
decreasing_by omega

def iterate (s : Step) (cmp : α → α → Ordering) (lo : Nat) (dst : List α) (i : Nat) :
    Nat → List α
  | 0 => dst
  | count + 1 =>
    let next := match dst[i]? with
      | none => dst
      | some x => s.move cmp x lo dst i
    iterate s cmp lo next (i + 1) count

theorem checked_move {s : Step} {manifest receipt : ByteArray}
    (ok : s.validatesBytes manifest receipt = true)
    (cmp : α → α → Ordering) (x : α) (lo : Nat) (dst : List α) (j : Nat) :
    s.move cmp x lo dst j = moveHole cmp x lo dst j := by
  induction j generalizing dst with
  | zero => rw [move, moveHole, validated ok]; simp
  | succ j ih =>
    rw [move, moveHole]
    by_cases active : lo < j + 1
    · by_cases less : cmp x (dst[j]?.getD x) = .lt
      · have aligned := ih (dst.set (j + 1) (dst[j]?.getD x))
        rw [validated ok] at aligned ⊢
        simpa [active, less] using aligned
      · rw [validated ok]
        simp [active, less]
    · rw [validated ok]
      simp [active]

theorem checked_iteration {s : Step} {manifest receipt : ByteArray}
    (ok : s.validatesBytes manifest receipt = true)
    (cmp : α → α → Ordering) (lo : Nat) (dst : List α) (i count : Nat) :
    s.iterate cmp lo dst i count = insertionSteps cmp lo dst i count := by
  induction count generalizing dst i with
  | zero => rfl
  | succ count ih =>
    rw [iterate, insertionSteps]
    cases dst[i]? <;> simp only [checked_move ok, ih]

-- The insertion helper starts at a wrapped u64 successor. The model of
-- count handles the maximal empty suffix without assuming lo+1 is valid.
-- The resulting permutation witness applies to every subrange. Both
-- the prefix and suffix remain unchanged, even for a nonzero offset.
theorem checked_insertion_run {s : Step} {manifest receipt : ByteArray}
    (ok : s.validatesBytes manifest receipt = true) {cmp : α → α → Ordering}
    (laws : SortRunComposition.Lawful cmp) (pre xs post : List α)
    (fits : pre.length + xs.length < UInt64.size) :
    let i := successor pre.length
    ∃ out, s.iterate cmp pre.length (pre ++ xs ++ post) i (pre.length + xs.length - i) =
      pre ++ out ++ post ∧ SortRunComposition.StableResult cmp xs out := by
  refine ⟨SortRunComposition.insertRun cmp xs, ?_, ?_⟩
  · rw [checked_iteration ok]
    exact insertion_words cmp pre xs post fits
  · exact SortRunComposition.stable_contract cmp laws (SortRunComposition.insert_run_spec cmp laws xs)

end Step

end Vesper.ComaTranslation.Insertion
