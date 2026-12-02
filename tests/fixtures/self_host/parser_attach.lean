-- Appended to the checked Lean extraction of the production declarations.
namespace ParserAttachment
open Vesper

abbrev Cells := Int64 → Int64
abbrev Memory := StateT Cells Option

local instance : Effect_SyntaxMemory Memory where
  read i := fun cells => some (cells i, cells)
  write i v := fun cells => some ((), fun j => if j = i then v else cells j)

local instance {E : Type} : Effect_Fail E Memory where
  raise _ := fun _ => none

local instance : VesperDiverge Memory where
  diverge := fun _ => none

def ownerCell (i : Nat) : Int64 :=
  syntax_token_base + Int64.ofNat i * syntax_token_cells + syntax_parent_field

private theorem attach_step (first last fuel : Nat) (cells : Cells)
    (step : first < last) (bound : last ≤ 65537) (owner : 0 ≤ cells 4) :
    («syntax_attach$fuel» (m := Memory) (fuel + 1) (Int64.ofNat first) (Int64.ofNat last)) cells =
    («syntax_attach$fuel» (m := Memory) fuel (Int64.ofNat (first + 1)) (Int64.ofNat last))
      (fun j => if j = ownerCell first then cells 4 else cells j) := by
  have firstVal := Int64.toInt_ofNat_of_lt (n := first) (by omega)
  have lastVal := Int64.toInt_ofNat_of_lt (n := last) (by omega)
  have productVal := Int64.toInt_ofNat_of_lt (n := first * 4) (by omega)
  have baseVal := Int64.toInt_ofNat_of_lt (n := 16 + first * 4) (by omega)
  have addrVal := Int64.toInt_ofNat_of_lt (n := 16 + first * 4 + 3) (by omega)
  have active : Int64.ofNat first < Int64.ofNat last :=
    Int64.lt_iff_toInt_lt.mpr (by omega)
  simp only [Int64.ofNat_add, Int64.ofNat_mul] at productVal baseVal addrVal
  change (Int64.ofNat first * 4).toInt = ((first * 4 : Nat) : Int) at productVal
  change (16 + Int64.ofNat first * 4).toInt = ((16 + first * 4 : Nat) : Int) at baseVal
  change (16 + Int64.ofNat first * 4 + 3).toInt = ((16 + first * 4 + 3 : Nat) : Int) at addrVal
  have hb : syntax_token_base = 16 := rfl
  have hw : syntax_token_cells = 4 := rfl
  have hp : syntax_parent_field = 3 := rfl
  have ho : syntax_open_node_cell = 4 := rfl
  have hm : syntax_buffer_cells = 1048576 := rfl
  have mulOk : inI64 ((Int64.ofNat first).toInt * (4 : Int64).toInt) = true := by
    change decide (_ ≤ _ * (4 : Int) ∧ _ * 4 ≤ _) = true
    rw [firstVal]; exact decide_eq_true (by omega)
  have baseOk : inI64 ((16 : Int64).toInt + (Int64.ofNat first * 4).toInt) = true := by
    change decide (_ ≤ (16 : Int) + _ ∧ 16 + _ ≤ _) = true
    rw [productVal]; exact decide_eq_true (by omega)
  have addrOk : inI64 ((16 + Int64.ofNat first * 4).toInt + (3 : Int64).toInt) = true := by
    change decide (_ ≤ _ + (3 : Int) ∧ _ + 3 ≤ _) = true
    rw [baseVal]; exact decide_eq_true (by omega)
  have incOk : inI64 ((Int64.ofNat first).toInt + (1 : Int64).toInt) = true := by
    change decide (_ ≤ _ + (1 : Int) ∧ _ + 1 ≤ _) = true
    rw [firstVal]; exact decide_eq_true (by omega)
  have lo : ¬ (16 + Int64.ofNat first * 4 + 3 < 0) := by
    rw [Int64.lt_iff_toInt_lt]; change ¬ _ < (0 : Int); omega
  have hi : ¬ (16 + Int64.ofNat first * 4 + 3 ≥ 1048576) := by
    change ¬ (1048576 : Int64) ≤ (16 + Int64.ofNat first * 4 + 3); rw [Int64.le_iff_toInt_le]; change ¬ (1048576 : Int) ≤ _; omega
  simp only [«syntax_attach$fuel», decide_eq_true active, ite_true, hb, hw, hp, ho, hm,
    syntax_cell, syntax_put, pure_bind, bind_pure_comp, bind_pure,
    mulOk, baseOk, addrOk, incOk, Bool.not_true, Bool.false_eq_true, ite_false,
    decide_eq_false lo, decide_eq_false hi]
  have nonneg : ¬ cells 4 < 0 := Int64.not_lt.mpr owner
  simp (config := { decide := true }) [StateT.bind, Bind.bind, Effect_SyntaxMemory.read,
    Effect_SyntaxMemory.write, nonneg, ownerCell, hb, hw, hp, Int64.ofNat_add]

-- Token owner cells are disjoint from the metadata containing the open node.
private theorem owner_not_header (i : Nat) (bound : i < 65537) : (4 : Int64) ≠ ownerCell i := by
  intro eq
  have value := congrArg Int64.toInt eq
  have address := Int64.toInt_ofNat_of_lt (n := 16 + i * 4 + 3) (by omega)
  simp only [Int64.ofNat_add, Int64.ofNat_mul] at address
  change (16 + Int64.ofNat i * 4 + 3).toInt = ((16 + i * 4 + 3 : Nat) : Int) at address
  change (4 : Int) = (16 + Int64.ofNat i * 4 + 3).toInt at value
  omega

noncomputable def attached (first count : Nat) (cells : Cells) : Cells := by
  classical
  exact fun j => if ∃ i, first ≤ i ∧ i < first + count ∧ j = ownerCell i
    then cells syntax_open_node_cell else cells j

-- All addresses in the owner column of the half-open range receive the
-- open node; every other address retains its old value. The fuel companion
-- executes exactly once per token plus the terminating call.
theorem attach_range (first count : Nat) (cells : Cells)
    (bound : first + count ≤ syntax_token_budget.toInt.toNat) (owner : 0 ≤ cells syntax_open_node_cell) :
    («syntax_attach$fuel» (m := Memory) (count+1) (Int64.ofNat first) (Int64.ofNat (first+count))) cells =
    some ((), attached first count cells) := by
  classical
  change first + count ≤ 65537 at bound
  change 0 ≤ cells 4 at owner
  have openNode : syntax_open_node_cell = 4 := rfl
  induction count generalizing first cells with
  | zero =>
    have noRange (j : Int64) : ¬ ∃ i, first ≤ i ∧ i < first + 0 ∧ j = ownerCell i := by
      rintro ⟨i, lo, hi, _⟩; omega
    have empty : attached first 0 cells = cells := by
      funext j
      simp only [attached, noRange j, ite_false]
    simp [«syntax_attach$fuel», empty, Int64.lt_irrefl]
    rfl
  | succ n ih =>
    let next : Cells := fun j => if j = ownerCell first then cells 4 else cells j
    have header : next 4 = cells 4 := ite_eq_right (owner_not_header first (by omega))
    have more := ih (first+1) next (by omega) (by simpa [header] using owner)
    have stop : first + (n+1) = (first+1) + n := by omega
    rw [attach_step first (first + (n+1)) (n+1) cells (by omega) bound owner, stop, more]
    congr 2
    funext j
    by_cases head : j = ownerCell first
    · have yes : ∃ i, first ≤ i ∧ i < first + (n+1) ∧ j = ownerCell i :=
        ⟨first, by omega, by omega, head⟩
      simp only [attached, ite_eq_left yes, openNode, header]
      split <;> simp [next, head]
    · have same : (∃ i, first+1 ≤ i ∧ i < (first+1)+n ∧ j = ownerCell i) ↔
                    (∃ i, first ≤ i ∧ i < first+(n+1) ∧ j = ownerCell i) := by
        constructor
        · rintro ⟨i,a,b,c⟩; exact ⟨i,by omega,by omega,c⟩
        · rintro ⟨i,a,b,c⟩
          have ne : i ≠ first := by rintro rfl; exact head c
          exact ⟨i,by omega,by omega,c⟩
      simp only [attached, same, openNode, header, next, ite_eq_right head]

end ParserAttachment
