namespace VesperProofs.BTreeLeafCopy

open Vesper Vesper.BTreeArenaWords

private theorem countdown (count : UInt64) (positive : count ≠ 0) :
    (count - 1).toNat + 1 = count.toNat := by
  have nonzero : count.toNat ≠ 0 := fun h => positive (UInt64.toNat_inj.mp h)
  have earlier : (count - 1).toNat = count.toNat - 1 := by
    apply UInt64.toNat_sub_of_le
    apply UInt64.le_iff_toNat_le.mpr
    change 1 ≤ count.toNat
    omega
  omega

private theorem emitted_read (arena : Array K) (index : UInt64) (fallback : K) :
    Vesper.at arena index fallback = arena[index.toNat]?.getD fallback := by
  cases found : arena[index.toNat]? <;> simp [Vesper.at, found]

private theorem fuel_step (fuel : Nat) (arena : Array K)
    (source destination count : UInt64) (fallback : K) :
    «copy_leaf_range$fuel» (m := Option) (fuel + 1) arena source destination count fallback =
      if count = 0 then some ((), arena) else
        let last := count - 1
        let value := Vesper.at arena (source + last) fallback
        «copy_leaf_range$fuel» (m := Option) fuel
          (arena.setIfInBounds (destination + last).toNat value) source destination last fallback := by
  by_cases done : count = 0
  · simp [«copy_leaf_range$fuel», done]
  · rw [ite_eq_right done]
    have active : (count != 0) = true := by simpa using done
    simp only [«copy_leaf_range$fuel», active, ite_true]
    cases «copy_leaf_range$fuel» (m := Option) fuel
      (arena.setIfInBounds (destination + (count - 1)).toNat
        (Vesper.at arena (source + (count - 1)) fallback)) source destination (count - 1) fallback with
    | none => rfl
    | some result => cases result; rfl

/-- The emitted companion returns precisely after one attempt per copied
element and a final attempt at count zero. The word endpoints rule out wrap. -/
theorem emitted_copy_leaf_range (fuel : Nat) (arena : Array K)
    (source destination count : UInt64) (fallback : K)
    (sourceFits : source.toNat + count.toNat ≤ UInt64.size)
    (destinationFits : destination.toNat + count.toNat ≤ UInt64.size) :
    «copy_leaf_range$fuel» (m := Option) fuel arena source destination count fallback =
      if count.toNat < fuel then
        some ((), copyBackward source.toNat destination.toNat fallback count.toNat arena)
      else none := by
  induction fuel generalizing arena count with
  | zero => simp [«copy_leaf_range$fuel», VesperDiverge.diverge]
  | succ fuel ih =>
    rw [fuel_step]
    by_cases done : count = 0
    · subst count
      simp [copyBackward]
      rfl
    · rw [ite_eq_right done]
      dsimp only
      have step := countdown count done
      have sourceIndex : (source + (count - 1)).toNat = source.toNat + (count - 1).toNat := by
        rw [UInt64.toNat_add]
        apply Nat.mod_eq_of_lt
        change _ < UInt64.size
        omega
      have destinationIndex :
          (destination + (count - 1)).toNat = destination.toNat + (count - 1).toNat := by
        rw [UInt64.toNat_add]
        apply Nat.mod_eq_of_lt
        change _ < UInt64.size
        omega
      rw [ih _ _ (by omega) (by omega), emitted_read, sourceIndex, destinationIndex]
      have threshold : (count - 1).toNat < fuel ↔ count.toNat < fuel + 1 := by omega
      simp only [threshold]
      split
      · congr 2
        rw [← step]
        rfl
      · rfl

/-- An in-bounds destination reads the entry-state source, even when the
two ranges overlap. Any address outside the destination range is unchanged. -/
theorem emitted_copy_leaf_snapshot (fuel : Nat) (arena : Array K)
    (source destination count : UInt64) (fallback : K)
    (sourceFits : source.toNat + count.toNat ≤ UInt64.size)
    (destinationFits : destination.toNat + count.toNat ≤ UInt64.size)
    (enough : count.toNat < fuel) (direction : source.toNat ≤ destination.toNat)
    (within : destination.toNat + count.toNat ≤ arena.size) (probe : Nat) :
    (Vesper.«copy_leaf_range$fuel» (m := Option) fuel arena source destination count fallback).map
      (fun result => result.2[probe]?) =
      some (if destination.toNat ≤ probe ∧ probe < destination.toNat + count.toNat then
        some (arena[source.toNat + (probe - destination.toNat)]?.getD fallback)
      else arena[probe]?) := by
  rw [emitted_copy_leaf_range fuel arena source destination count fallback sourceFits destinationFits,
    ite_eq_left enough, Option.map_some,
    copyBackward_snapshot arena source.toNat destination.toNat count.toNat fallback direction within]

end VesperProofs.BTreeLeafCopy
