import ScopedMemory

/-!
# Loan Coverage: Element Loans, Subranges, Branch Joins, and Word-Width Bounds

A model of element-range loans, subrange projection and a two-way branch join,
related to byte-level `ScopedMemory.Separate`, `ScopedMemory.serializable` and
word-width bounds (`2 ^ width`). It is not extracted from the compiler.
-/

namespace Vesper.LoanCoverage

open Vesper.ScopedMemory

structure SourceLoan where
  base : Nat
  lo : Nat
  hi : Nat
  stride : Nat
  mutable : Bool
  deriving DecidableEq

def SourceLoan.toByteLoan (l : SourceLoan) : Loan :=
  ⟨l.base + l.lo * l.stride, l.base + l.hi * l.stride, l.mutable⟩

/-- Field/subslice lens projection narrowing `[lo, hi)` by `[subLo, subHi)`. -/
def SourceLoan.projectSubrange (l : SourceLoan) (subLo subHi : Nat) : SourceLoan :=
  { l with lo := l.lo + subLo, hi := l.lo + subHi }

def SourceDisjoint (l r : SourceLoan) : Prop :=
  l.base = r.base ∧ l.stride = r.stride ∧
    (l.hi ≤ r.lo ∨ r.hi ≤ l.lo ∨ (l.mutable = false ∧ r.mutable = false))

theorem source_disjoint_implies_byte_separate {l r : SourceLoan}
    (h : SourceDisjoint l r) :
    Separate l.toByteLoan r.toByteLoan := by
  obtain ⟨hbase, hstride, hord⟩ := h
  rcases hord with hle | hge | himm
  · left
    simp only [SourceLoan.toByteLoan, hbase, hstride]
    have := Nat.mul_le_mul_right r.stride hle
    omega
  · right
    left
    simp only [SourceLoan.toByteLoan, hbase, hstride]
    have := Nat.mul_le_mul_right r.stride hge
    omega
  · right
    right
    exact himm

def FitsMachine (width : Nat) (l : SourceLoan) : Prop :=
  l.base + l.hi * l.stride ≤ 2 ^ width

theorem subrange_preserves_machine_bounds {width : Nat} {l : SourceLoan}
    {subLo subHi : Nat} (hsub : l.lo + subHi ≤ l.hi) (hfit : FitsMachine width l) :
    FitsMachine width (l.projectSubrange subLo subHi) := by
  simp only [FitsMachine, SourceLoan.projectSubrange] at *
  have hmul : (l.lo + subHi) * l.stride ≤ l.hi * l.stride :=
    Nat.mul_le_mul_right l.stride hsub
  omega

theorem projected_loan_machine_bounds {width : Nat} {l : SourceLoan} {op : Op}
    (hfit : FitsMachine width l)
    (hallow : Allows l.toByteLoan op) :
    op.address < 2 ^ width := by
  have hlt : op.address < l.base + l.hi * l.stride := hallow.2.1
  unfold FitsMachine at hfit
  omega

theorem joined_loan_serializable {width : Nat} {l r : SourceLoan}
    (truth : Bool) (yesL noL yesR noR : SourceLoan)
    (hpickL : l = if truth then yesL else noL)
    (hpickR : r = if truth then yesR else noR)
    (hYes : SourceDisjoint yesL yesR)
    (hNo : SourceDisjoint noL noR)
    (hFitL : FitsMachine width l)
    (hFitR : FitsMachine width r)
    {xs ys : List Op} {s t : State}
    (hx : ∀ x ∈ xs, Allows l.toByteLoan x)
    (hy : ∀ y ∈ ys, Allows r.toByteLoan y)
    (trace : Schedule xs ys s t) :
    t = ScopedMemory.run false ys (ScopedMemory.run true xs s) ∧
    (∀ x ∈ xs, x.address < 2 ^ width) ∧
    (∀ y ∈ ys, y.address < 2 ^ width) := by
  have hdisj : SourceDisjoint l r := by
    cases truth <;> simp [hpickL, hpickR, hYes, hNo]
  have hsep : Separate l.toByteLoan r.toByteLoan := source_disjoint_implies_byte_separate hdisj
  have hsafe : Safe xs ys := fun x hxm y hym =>
    separate_bytes hsep (hx x hxm) (hy y hym)
  exact ⟨serializable trace hsafe,
         fun x hxm => projected_loan_machine_bounds hFitL (hx x hxm),
         fun y hym => projected_loan_machine_bounds hFitR (hy y hym)⟩

end Vesper.LoanCoverage
