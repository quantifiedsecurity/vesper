-- Replay against the package declarations selected by the corpus runner.
namespace BTreeArenas
open Vesper

-- The old size is returned as the value-slot index. Both arrays grow in
-- lockstep, the new binding lives at that index, and every other lookup is
-- preserved. The capacity hypothesis prevents truncating a Nat to UInt64.
theorem append_binding (vals : Array V) (vkeys : Array K) (k : K) (v : V)
    (aligned : vkeys.size = vals.size) (room : vals.size < UInt64.size) :
    let (slot, vals', vkeys') := push_value vals vkeys k v
    slot.toNat = vals.size ∧ vals'.size = vals.size + 1 ∧ vkeys'.size = vals'.size ∧
    vals'[slot.toNat]? = some v ∧ vkeys'[slot.toNat]? = some k ∧
    ∀ i, i ≠ slot.toNat → vals'[i]? = vals[i]? ∧ vkeys'[i]? = vkeys[i]? := by
  have idEq : vals.size.toUInt64.toNat = vals.size := Nat.mod_eq_of_lt room
  change vals.size.toUInt64.toNat = vals.size ∧ _
  refine ⟨idEq, Array.size_push .., by simp [aligned], ?_, ?_, ?_⟩
  · rw [idEq]; exact Array.getElem?_push_size
  · rw [idEq, ← aligned]; exact Array.getElem?_push_size
  · rw [idEq]
    intro i hi
    simp only [Array.getElem?_push, aligned, hi, ↓reduceIte, and_self]

-- For an allocated leaf slot both writes take effect. No other leaf row or
-- slot changes, for any key type or arena size.
theorem write_entry (keys : Array K) (ids : Array UInt64) (slot : UInt64)
    (key : K) (valueId : UInt64) (valid : slot.toNat < keys.size)
    (aligned : ids.size = keys.size) :
    let (_, keys', ids') := write_leaf_entry keys ids slot key valueId
    keys'.size = keys.size ∧ ids'.size = ids.size ∧
    keys'[slot.toNat]? = some key ∧ ids'[slot.toNat]? = some valueId ∧
    ∀ j, j ≠ slot.toNat → keys'[j]? = keys[j]? ∧ ids'[j]? = ids[j]? := by
  have validId : slot.toNat < ids.size := aligned ▸ valid
  simp [write_leaf_entry, Array.getElem?_setIfInBounds_self_of_lt valid,
    Array.getElem?_setIfInBounds_self_of_lt validId]
  intro j hj
  simp [Array.getElem?_setIfInBounds_ne (Ne.symm hj)]

end BTreeArenas
