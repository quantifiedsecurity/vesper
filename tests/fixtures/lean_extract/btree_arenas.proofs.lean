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

-- The replacement returns the old payload itself, including for affine
-- payloads and IEEE NaNs. This equality never calls a payload comparator.
theorem replace_entry (values : Array V) (slot : UInt64) (v : V) :
    replace_value values slot v =
      (values[slot.toNat]?, values.setIfInBounds slot.toNat v) := by
  by_cases bound : slot.toNat < values.size <;>
    simp [replace_value, Id.run, pure, bound, Array.setIfInBounds]

-- The typed-IR Equal arm reads the ID at the same offset it compared, then
-- moves the new payload into that ID. Here the physical-to-logical binding
-- premise supplies the actual value-slot index at the occupied offset.
theorem replace_found (values : Array V) (ids : Array UInt64)
    (offset slot : UInt64) (v previous : V)
    (paired : ids[offset.toNat]? = some slot)
    (occupied : values[slot.toNat]? = some previous) :
    let (result, values') := replace_value values («at» ids offset none_id) v
    result = some previous ∧ values'[slot.toNat]? = some v ∧
      ∀ j, j ≠ slot.toNat → values'[j]? = values[j]? := by
  obtain ⟨valid, _⟩ := Array.getElem?_eq_some_iff.mp occupied
  simp [«at», paired, replace_entry, occupied, Id.run, bind, pure,
    Array.getElem?_setIfInBounds_self_of_lt valid]
  intro j unequal
  exact Array.getElem?_setIfInBounds_ne (Ne.symm unequal)

-- Exact frame for both cursor links, including the last-leaf sentinel.
-- Valid allocated indices give ordinary writes. Other slots are preserved.
theorem split_links (forward backward : Array UInt64) (leaf right next : UInt64) :
    link_leaf_after forward backward leaf right next =
      ((), (forward.setIfInBounds right.toNat next).setIfInBounds leaf.toNat right,
        let prev := backward.setIfInBounds right.toNat leaf
        if next = none_id then prev else prev.setIfInBounds next.toNat right) := by
  by_cases last : next = none_id <;> simp [link_leaf_after, last, Id.run, pure]
-- Reading a leaf follows its dense identifier, exactly the last two
-- accesses in position/get once the comparison at the leaf succeeds.
def bindingAt (keys : Array K) (ids : Array UInt64) (vals : Array V) (i : Nat) :
    Option (K × V) := do
  let key ← keys[i]?
  let id ← ids[i]?
  let val ← vals[id.toNat]?
  pure (key, val)

-- The fresh binding installed by the two production arena operations can
-- be read through its leaf, and every other occupied leaf retains its value.
theorem insert_readback (keys : Array K) (ids : Array UInt64) (vals : Array V)
    (vkeys : Array K) (slot : UInt64) (key : K) (val : V)
    (valid : slot.toNat < keys.size) (leafAligned : ids.size = keys.size)
    (denseAligned : vkeys.size = vals.size) (room : vals.size < UInt64.size) :
    let (id, vals', _) := push_value vals vkeys key val
    let (_, keys', ids') := write_leaf_entry keys ids slot key id
    bindingAt keys' ids' vals' slot.toNat = some (key, val) ∧
    ∀ j oldId, j ≠ slot.toNat → ids[j]? = some oldId → oldId.toNat < vals.size →
      bindingAt keys' ids' vals' j = bindingAt keys ids vals j := by
  have idEq : vals.size.toUInt64.toNat = vals.size := Nat.mod_eq_of_lt room
  have validId : slot.toNat < ids.size := leafAligned ▸ valid
  dsimp only [push_value, write_leaf_entry]
  constructor
  · simp [bindingAt, Array.getElem?_setIfInBounds_self_of_lt valid,
      Array.getElem?_setIfInBounds_self_of_lt validId, idEq]
  · intro j oldId different found allocated
    have valueUnchanged : (vals.push val)[oldId.toNat]? = vals[oldId.toNat]? := by
      simp [Array.getElem?_push, Nat.ne_of_lt allocated]
    simp [bindingAt, Array.getElem?_setIfInBounds_ne (Ne.symm different), found, valueUnchanged]

end BTreeArenas
