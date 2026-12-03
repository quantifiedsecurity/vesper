namespace BTreeAllocation
open Vesper

private def leafWidth : Nat := 16
private def internalWidth : Nat := 16
private def childWidth : Nat := internalWidth + 1
private def missing : UInt64 := 18446744073709551615

-- Appending the padding keeps the entire previous arena as a prefix,
-- including padding belonging to older nodes.
theorem pad_row (fuel : Nat) (arena : Array T) (count : UInt64) (value : T)
    (enough : count.toNat < fuel) :
    «pad_node_row$fuel» (m := Option) fuel arena count value =
      some ((), arena ++ Array.replicate count.toNat value) := by
  induction fuel generalizing arena count with
  | zero => omega
  | succ fuel ih =>
    by_cases zero : count = 0
    · subst count
      simp [«pad_node_row$fuel»]
    · have positive : 1 ≤ count := Nat.one_le_iff_ne_zero.mpr (fun hz => zero (UInt64.toNat_inj.mp hz))
      have next : (count - 1).toNat = count.toNat - 1 := UInt64.toNat_sub_of_le _ _ positive
      have posNat : 1 ≤ count.toNat := positive
      have pred : (count - 1).toNat + 1 = count.toNat := by omega
      have recurse := ih (arena.push value) (count - 1) (by omega)
      have padding : Array.replicate count.toNat value =
          #[value] ++ Array.replicate (count - 1).toNat value := by
        rw [← pred, Array.replicate_succ']
      simp [«pad_node_row$fuel», zero, recurse, padding]

-- The new leaf id is the old number of leaves. All five physical arrays
-- preserve their full prefixes. Its occupancy starts at zero and both links
-- are absent, independently of earlier node contents.
theorem allocate_leaf_frame (keys : Array K) (ids counts next prev : Array UInt64) (key : K)
    (room : counts.size < missing.toNat) :
    ∃ id : UInt64, id.toNat = counts.size ∧ id ≠ missing ∧
      «allocate_leaf$fuel» (m := Option) (leafWidth + 2) keys ids counts next prev key =
        some (id, keys ++ Array.replicate leafWidth key, ids ++ Array.replicate leafWidth missing,
          counts.push 0, next.push missing, prev.push missing) := by
  have index : counts.size.toUInt64.toNat = counts.size :=
    Nat.mod_eq_of_lt (Nat.lt_trans room missing.toNat_lt_size)
  have allocated : counts.size.toUInt64 ≠ missing := by
    intro absent
    rw [absent] at index
    omega
  refine ⟨counts.size.toUInt64, index, allocated, ?_⟩
  change «allocate_leaf$fuel» (m := Option) ((leafWidth + 1) + 1) keys ids counts next prev key = _
  rw [«allocate_leaf$fuel», pad_row (leafWidth + 1) keys 16 key (by decide),
    pad_row (leafWidth + 1) ids 16 none_id (by decide)]
  rfl

-- Internal nodes reserve one more child than separators, set every child to
-- the absent id, and leave existing separators, children and counts intact.
theorem allocate_internal_frame (keys : Array K) (kids counts : Array UInt64) (key : K)
    (room : counts.size < missing.toNat) :
    ∃ id : UInt64, id.toNat = counts.size ∧ id ≠ missing ∧
      «allocate_internal$fuel» (m := Option) (childWidth + 2) keys kids counts key =
        some (id, keys ++ Array.replicate internalWidth key, kids ++ Array.replicate childWidth missing,
          counts.push 0) := by
  have index : counts.size.toUInt64.toNat = counts.size :=
    Nat.mod_eq_of_lt (Nat.lt_trans room missing.toNat_lt_size)
  have allocated : counts.size.toUInt64 ≠ missing := by
    intro absent
    rw [absent] at index
    omega
  refine ⟨counts.size.toUInt64, index, allocated, ?_⟩
  change «allocate_internal$fuel» (m := Option) ((childWidth + 1) + 1) keys kids counts key = _
  rw [«allocate_internal$fuel», pad_row (childWidth + 1) keys 16 key (by decide),
    pad_row (childWidth + 1) kids 17 none_id (by decide)]
  rfl

end BTreeAllocation
