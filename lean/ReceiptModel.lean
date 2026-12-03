import Std

/- Independent replay of the model payload of a Boolean or word receipt.
   Variables are one-based. Each pair of adjacent offsets in the external
   obligation names a clause, including repeated offsets for empty clauses. -/
namespace Vesper.ReceiptModel

def valuation (model : List Nat) (var : Nat) : Bool :=
  model[var - 1]? == some 1

def Satisfies (v : Nat → Bool) (literals offsets : List Nat) : Prop :=
  ∀ lo hi, (lo, hi) ∈ offsets.zip offsets.tail →
    ∃ i word, lo ≤ i ∧ i < hi ∧ literals[i]? = some word ∧
      (v (word / 2) = true ↔ word % 2 = 0)

private def checkClause (model literals : List Nat) (lo hi : Nat) : Bool :=
  lo ≤ hi && hi ≤ literals.length &&
    (List.range (hi - lo)).any fun j =>
      match literals[lo + j]? with
      | none => false
      | some w => decide (valuation model (w / 2) = true ↔ w % 2 = 0)

def acceptModel (variables : Nat) (literals offsets model : List Nat) : Bool :=
  model.length == variables && model.all (· ≤ 1) &&
    offsets.head? == some 0 && offsets.getLast? == some literals.length &&
    literals.all (fun w => 2 ≤ w && w / 2 ≤ variables) &&
    (offsets.zipWithTR Prod.mk offsets.tail).all (fun p => checkClause model literals p.1 p.2)

theorem acceptModel_sound {variables : Nat} {literals offsets model : List Nat}
    (h : acceptModel variables literals offsets model = true) :
    Satisfies (valuation model) literals offsets := by
  simp only [acceptModel, ← List.zipWith_eq_zipWithTR, ← List.zip_eq_zipWith, Bool.and_eq_true, List.all_eq_true] at h
  intro lo hi member
  have hc := h.2 (lo, hi) member
  simp only [checkClause, Bool.and_eq_true, List.any_eq_true] at hc
  obtain ⟨j, hj, holds⟩ := hc.2
  have lt := List.mem_range.mp hj
  cases hw : literals[lo + j]? with
  | none => simp [hw] at holds
  | some w =>
    exact ⟨lo + j, w, by omega, by omega, hw, by simpa only [hw, decide_eq_true_eq] using holds⟩

-- An empty formula and one empty clause have different truth conditions.
example : acceptModel 0 [] [0] [] = true := by decide
example : acceptModel 0 [] [0, 0] [] = false := by decide
example : acceptModel 1 [2] [0, 1] [1] = true := by decide
example : acceptModel 1 [3] [0, 1] [1] = false := by decide
example : acceptModel 1 [2] [0, 1] [2] = false := by decide
example : acceptModel 1 [2] [0] [1] = false := by decide

end Vesper.ReceiptModel
