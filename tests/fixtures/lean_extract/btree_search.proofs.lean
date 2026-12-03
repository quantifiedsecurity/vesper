namespace BTreeSearch
open Vesper

-- The checked HIR of both search loops starts at zero, returns the payload
-- of Some and advances one slot on None. The step is the extracted function.
noncomputable def scan (step : UInt64 → Option UInt64) : Nat → UInt64 → Option UInt64
  | 0, _ => none
  | fuel + 1, i =>
    match step i with
    | some result => some result
    | none => scan step fuel (i + 1)

private theorem scan_to_first (keys : Array K) (base count : UInt64) (stop : K → Bool)
    (answer : UInt64) (bound : answer ≤ count)
    (observed : ∀ i : UInt64, i < count → ∃ x,
      keys[(base + i).toNat]? = some x ∧
      (i < answer → stop x = false) ∧ (i = answer → stop x = true))
    (fuel : Nat) (i : UInt64) (start : i ≤ answer) (enough : count.toNat - i.toNat < fuel) :
    scan (fun j => row_probe keys base count j stop) fuel i = some answer := by
  induction fuel generalizing i with
  | zero => omega
  | succ f ih =>
    by_cases done : i = count
    · subst i
      have same : answer = count := UInt64.toNat_inj.mp (Nat.le_antisymm bound start)
      simp [scan, row_probe, same, Id.run, bind, pure]
    have inside : i < count :=
      Nat.lt_of_le_of_ne (Nat.le_trans start bound) (fun h => done (UInt64.toNat_inj.mp h))
    obtain ⟨x, atIndex, before, hit⟩ := observed i inside
    simp only [UInt64.toNat_add] at atIndex
    by_cases found : i = answer
    · subst answer
      simp [scan, row_probe, UInt64.not_le.mpr inside, Id.run, bind, pure, atIndex, hit rfl]
    have smaller : i.toNat < answer.toNat := Nat.lt_of_le_of_ne start (fun h => found (UInt64.toNat_inj.mp h))
    have inc : (i + 1).toNat = i.toNat + 1 := by
      rw [UInt64.toNat_add]
      apply Nat.mod_eq_of_lt
      have lim := count.toNat_lt_size
      change i.toNat < count.toNat at inside
      change i.toNat + 1 < UInt64.size
      omega
    have next : i + 1 ≤ answer := by change (i + 1).toNat ≤ answer.toNat; omega
    have ic : i.toNat < count.toNat := inside
    have rest := ih (i + 1) next (by omega)
    simpa [scan, row_probe, UInt64.not_le.mpr inside, Id.run, bind, pure, atIndex, before smaller] using rest

-- A row is the occupied keys of the physical arena. No sortedness is
-- needed to locate a first match, so this also covers lawful equal keys.
theorem first_selected (keys : Array K) (base count : UInt64) (row : List K)
    (stop : K → Bool) (size : row.length = count.toNat)
    (occupied : ∀ i : UInt64, i < count → keys[(base + i).toNat]? = row[i.toNat]?) :
    scan (fun i => row_probe keys base count i stop) (count.toNat + 1) 0 =
      some (row.findIdx stop).toUInt64 := by
  let a := (row.findIdx stop).toUInt64
  have bound : row.findIdx stop ≤ count.toNat := size ▸ List.findIdx_le_length
  have fits : row.findIdx stop < UInt64.size := Nat.lt_of_le_of_lt bound count.toNat_lt_size
  have aNat : a.toNat = row.findIdx stop := Nat.mod_eq_of_lt fits
  have selected : ∀ i : UInt64, i < count → ∃ x, keys[(base + i).toNat]? = some x ∧
      (i < a → stop x = false) ∧ (i = a → stop x = true) := by
    intro i inside
    have iRow : i.toNat < row.length := size ▸ inside
    refine ⟨row[i.toNat], (occupied i inside).trans (List.getElem?_eq_getElem iRow), ?_, ?_⟩
    · intro less
      have before : i.toNat < row.findIdx stop := aNat ▸ less
      exact List.not_of_lt_findIdx before
    · intro eq
      subst i
      apply List.findIdx_of_getElem?_eq_some (xs := row)
      rw [← aNat]
      exact List.getElem?_eq_getElem iRow
  exact scan_to_first keys base count stop a (show a.toNat ≤ count.toNat from aNat ▸ bound)
    selected (count.toNat + 1) 0 (Nat.zero_le _) (by simp)

theorem leaf_slot (keys : Array K) (base count : UInt64) (row : List K) (key : K)
    (less : K → K → Bool) (size : row.length = count.toNat)
    (occupied : ∀ i : UInt64, i < count → keys[(base + i).toNat]? = row[i.toNat]?) :
    scan (fun i => leaf_probe keys base count i key less) (count.toNat + 1) 0 =
      some (row.findIdx fun x => !less x key).toUInt64 :=
  first_selected keys base count row (fun x => !less x key) size occupied

theorem child_slot (keys : Array K) (base count : UInt64) (row : List K) (key : K)
    (less : K → K → Bool) (size : row.length = count.toNat)
    (occupied : ∀ i : UInt64, i < count → keys[(base + i).toNat]? = row[i.toNat]?) :
    scan (fun i => child_probe keys base count i key less) (count.toNat + 1) 0 =
      some (row.findIdx fun x => less key x).toUInt64 :=
  first_selected keys base count row (fun x => less key x) size occupied

end BTreeSearch
