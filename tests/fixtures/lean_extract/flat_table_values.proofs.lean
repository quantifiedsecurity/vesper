namespace Vesper

-- No copy or equality assumption on payloads. Replacing a missing index
-- returns none and leaves the sequence untouched.
theorem replace_binding_exact (vs : Array V) (e : UInt64) (v : V) :
    replace_binding vs e v = (vs[e.toNat]?, vs.setIfInBounds e.toNat v) := by
  by_cases bound : e.toNat < vs.size <;> simp [replace_binding, Id.run, pure, bound,
    Array.setIfInBounds]

-- The removed payload leaves once. When another payload moves, its only
-- new location is the hole in the already-popped dense array.
theorem remove_binding_exact (vs : Array V) (e last : UInt64)
    (lastIndex : last.toNat + 1 = vs.size) (holeBound : e.toNat ≤ last.toNat) :
    (remove_binding vs e last).1 = vs[e.toNat]? ∧
    ∀ i : Nat, (remove_binding vs e last).2[i]? =
      if i < last.toNat then (if i = e.toNat then vs[last.toNat]? else vs[i]?) else none := by
  have inBounds : last.toNat < vs.size := by omega
  have readLast : vs[last.toNat]? = some vs[last.toNat] := by simp [inBounds]
  have back : vs.back? = some vs[last.toNat] := by
    rw [Array.back?_eq_getElem?, ← lastIndex]
    simp
  by_cases same : e = last
  · subst e
    simp [remove_binding, Id.run, bind, pure, back, Array.getElem?_pop, ← lastIndex]
    intro i
    by_cases h : i = last.toNat <;> simp_all
  · have beforeLast : e.toNat < last.toNat := by
      have ne : e.toNat ≠ last.toNat := fun eq => same (UInt64.toNat_inj.mp eq)
      omega
    simp [remove_binding, Id.run, bind, pure, back, same, replace_binding_exact,
      ← lastIndex, beforeLast]
    intro i
    rw [Array.getElem?_setIfInBounds, Array.getElem?_pop]
    by_cases h : i = e.toNat
    · subst i
      simp [← lastIndex, beforeLast]
    · simp [h, Ne.symm h, ← lastIndex]

end Vesper
