import Std

/-!
# Modal Coverage: Graph Propagation and Crossing Containment

A model of monotone restriction-bit propagation over a declaration graph
(`pinned`, `contended`, `linear`). It is not extracted from the compiler.
-/

namespace Vesper.ModalCoverage

inductive Axis where
  | pinned
  | contended
  | linear
  deriving DecidableEq, Repr

def axisBit : Axis → UInt64
  | .pinned => 1
  | .contended => 2
  | .linear => 4

def hasAxis (word : UInt64) (a : Axis) : Bool :=
  (word &&& axisBit a) != 0

structure GraphNode where
  id : Nat
  seed : UInt64
  children : List Nat

def graphStep (nodes : Nat → GraphNode) (state : Nat → UInt64) (v : Nat) : UInt64 :=
  (nodes v).children.foldl (fun acc c => acc ||| state c) (state v ||| (nodes v).seed)

private theorem hasAxis_or_left (x y : UInt64) (a : Axis) (h : hasAxis x a = true) :
    hasAxis (x ||| y) a = true := by
  simp only [hasAxis, bne_iff_ne, ne_eq] at h ⊢
  intro hzero
  have hbit : ∀ (k : Nat) (hk : k < 64),
      ((x ||| y) &&& axisBit a).toBitVec[k] = false := by
    intro k hk
    rw [hzero]
    simp
  have hx0 : ∀ (k : Nat) (hk : k < 64), (x &&& axisBit a).toBitVec[k] = false := by
    intro k hk
    have hk0 := hbit k hk
    simp only [UInt64.toBitVec_and, UInt64.toBitVec_or, BitVec.getElem_and, BitVec.getElem_or] at hk0 ⊢
    cases hx : x.toBitVec[k] <;> cases hy : y.toBitVec[k] <;> cases ha : (axisBit a).toBitVec[k] <;>
      simp [hx, hy, ha] at hk0 ⊢
  apply h
  apply UInt64.eq_of_toBitVec_eq
  apply BitVec.eq_of_getElem_eq
  intro k hk
  simpa [UInt64.toBitVec_zero] using hx0 k hk

theorem graph_seed_included (nodes : Nat → GraphNode) (state : Nat → UInt64)
    (v : Nat) (a : Axis) (h : hasAxis (nodes v).seed a = true) :
    hasAxis (graphStep nodes state v) a = true := by
  have fold_mono : ∀ (cs : List Nat) (init : UInt64),
      hasAxis init a = true → hasAxis (cs.foldl (fun acc c => acc ||| state c) init) a = true := by
    intro cs
    induction cs with
    | nil =>
      intro init hi
      exact hi
    | cons c rest ih =>
      intro init hi
      exact ih (init ||| state c) (hasAxis_or_left init (state c) a hi)
  apply fold_mono
  have hcomm : (state v ||| (nodes v).seed) = ((nodes v).seed ||| state v) := by
    apply UInt64.eq_of_toBitVec_eq
    simp [BitVec.or_comm]
  rw [hcomm]
  exact hasAxis_or_left (nodes v).seed (state v) a h

def visitOccurrences (nodes : Nat → GraphNode) : Nat → Nat → UInt64
  | 0, v => (nodes v).seed
  | fuel + 1, v =>
    (nodes v).children.foldl (fun acc c => acc ||| visitOccurrences nodes fuel c) (nodes v).seed

theorem recursive_visit_retains_seed (nodes : Nat → GraphNode) (fuel v : Nat) (a : Axis)
    (h : hasAxis (nodes v).seed a = true) :
    hasAxis (visitOccurrences nodes fuel v) a = true := by
  cases fuel with
  | zero =>
    simpa [visitOccurrences] using h
  | succ f =>
    simp only [visitOccurrences]
    have fold_mono : ∀ (cs : List Nat) (init : UInt64),
        hasAxis init a = true →
        hasAxis (cs.foldl (fun acc c => acc ||| visitOccurrences nodes f c) init) a = true := by
      intro cs
      induction cs with
      | nil =>
        intro init hi
        exact hi
      | cons c rest ih =>
        intro init hi
        exact ih (init ||| visitOccurrences nodes f c)
          (hasAxis_or_left init (visitOccurrences nodes f c) a hi)
    exact fold_mono (nodes v).children (nodes v).seed h

private theorem foldl_or_keeps (f : Nat → UInt64) (a : Axis) (cs : List Nat) (init : UInt64)
    (h : hasAxis init a = true) :
    hasAxis (cs.foldl (fun acc c => acc ||| f c) init) a = true := by
  induction cs generalizing init with
  | nil => exact h
  | cons c rest ih => exact ih (init ||| f c) (hasAxis_or_left init (f c) a h)

private theorem foldl_or_member (f : Nat → UInt64) (a : Axis) (cs : List Nat) (init : UInt64)
    (c : Nat) (mem : c ∈ cs) (h : hasAxis (f c) a = true) :
    hasAxis (cs.foldl (fun acc c => acc ||| f c) init) a = true := by
  induction cs generalizing init with
  | nil => cases mem
  | cons d rest ih =>
    rcases List.mem_cons.mp mem with rfl | tail
    · have comm : init ||| f c = f c ||| init := by
        apply UInt64.eq_of_toBitVec_eq
        simp [BitVec.or_comm]
      apply foldl_or_keeps f a rest
      show hasAxis (init ||| f c) a = true
      rw [comm]
      exact hasAxis_or_left (f c) init a h
    · exact ih (init ||| f d) tail

theorem recursive_visit_reaches_child (nodes : Nat → GraphNode) (fuel v c : Nat) (a : Axis)
    (mem : c ∈ (nodes v).children)
    (h : hasAxis (visitOccurrences nodes fuel c) a = true) :
    hasAxis (visitOccurrences nodes (fuel + 1) v) a = true :=
  foldl_or_member (visitOccurrences nodes fuel) a _ _ c mem h

def crossingAllowed (actual expected : UInt64) : Prop :=
  ∀ a : Axis, hasAxis actual a = true → hasAxis expected a = true

/-- A crossing that admits a declaration's visit admits every restriction
declared by the declaration itself and by each of its direct children. -/
theorem admitted_crossing_covers_children (nodes : Nat → GraphNode) (fuel v : Nat)
    (expected : UInt64)
    (admitted : crossingAllowed (visitOccurrences nodes (fuel + 1) v) expected) :
    crossingAllowed (nodes v).seed expected ∧
    ∀ c ∈ (nodes v).children, crossingAllowed (nodes c).seed expected :=
  ⟨fun a h => admitted a (recursive_visit_retains_seed nodes (fuel + 1) v a h),
   fun c mem a h => admitted a (recursive_visit_reaches_child nodes fuel v c a mem
     (recursive_visit_retains_seed nodes fuel c a h))⟩

end Vesper.ModalCoverage
