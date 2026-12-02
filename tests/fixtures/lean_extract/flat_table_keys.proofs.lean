namespace Vesper

-- Every position of the real key array after removing one dense entry.
-- The previous last key moves into the hole. Other surviving keys retain
-- their positions, and the previous last position is no longer readable.
theorem moved_keys_at (ks : Array K) (hole last : UInt64)
    (lastIndex : last.toNat + 1 = ks.size) (holeBound : hole.toNat ≤ last.toNat)
    (i : Nat) :
    (move_last_key ks hole last).2[i]? =
      if i < last.toNat then (if i = hole.toNat then ks[last.toNat]? else ks[i]?) else none := by
  have inBounds : last.toNat < ks.size := by omega
  have readLast : ks[last.toNat]? = some ks[last.toNat] := by simp [inBounds]
  by_cases same : hole = last
  · subst hole
    simp [move_last_key, Id.run, pure, Array.getElem?_pop, ← lastIndex]
    by_cases h : i = last.toNat <;> simp_all
  · have holeInBounds : hole.toNat < ks.size := by omega
    by_cases h : i = hole.toNat <;> simp_all [move_last_key, Id.run, pure, Array.getElem?_pop,
      ← lastIndex, Ne.symm]

end Vesper
