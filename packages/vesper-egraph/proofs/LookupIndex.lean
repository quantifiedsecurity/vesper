namespace Lookup
namespace Vesper.InternerProof

/-- A probe order depends only on a hash and the current mask.
Step n is the n-th candidate, counting the home slot as step zero. -/
def visit (mask hash : UInt64) : Nat → UInt64
  | 0 => hash &&& mask
  | k + 1 => (visit mask hash k + 1) &&& mask

def Capacity (slots : Array UInt32) (mask : UInt64) : Prop :=
  ∃ bits, bits ≤ 63 ∧ slots.size = 2^bits ∧ mask.toNat = slots.size - 1

theorem visit_exact {slots : Array UInt32} {mask : UInt64}
    (cap : Capacity slots mask) (hash : UInt64) (k : Nat) :
    (visit mask hash k).toNat = (hash.toNat + k) % slots.size := by
  obtain ⟨bits, bound, size, eq⟩ := cap
  have positive : 0 < slots.size := by rw [size]; exact Nat.two_pow_pos _
  have top : slots.size ≤ 2^63 := by rw [size]; exact Nat.pow_le_pow_right (by decide) bound
  have maskEq : ∀ i : UInt64, (i &&& mask).toNat = i.toNat % slots.size := by
    intro i
    rw [UInt64.toNat_and, eq, size, Nat.and_two_pow_sub_one_eq_mod]
  induction k with
  | zero => rw [visit, maskEq, Nat.add_zero]
  | succ k ih =>
    have pre := Nat.mod_lt (hash.toNat + k) positive
    rw [visit, maskEq, UInt64.toNat_add, ih, show (1 : UInt64).toNat = 1 by rfl,
      Nat.mod_eq_of_lt (show (hash.toNat + k) % slots.size + 1 < 2^64 by omega),
      Nat.mod_add_mod, Nat.add_assoc]

theorem visit_covers {slots : Array UInt32} {mask : UInt64}
    (cap : Capacity slots mask) (hash : UInt64) (i : Nat) (lt : i < slots.size) :
    ∃ k, k < slots.size ∧ (visit mask hash k).toNat = i := by
  let home := hash.toNat % slots.size
  have homeLt : home < slots.size := Nat.mod_lt _ (by omega)
  by_cases early : i < home
  · refine ⟨slots.size + i - home, by omega, ?_⟩
    rw [visit_exact cap, ← Nat.mod_add_mod]
    change (home + _) % _ = _
    rw [show home + (slots.size + i - home) = slots.size + i by omega,
      Nat.add_mod_left, Nat.mod_eq_of_lt lt]
  · refine ⟨i - home, by omega, ?_⟩
    rw [visit_exact cap, ← Nat.mod_add_mod]
    change (home + _) % _ = _
    rw [show home + (i - home) = i by omega, Nat.mod_eq_of_lt lt]

def Occupied (slots : Array UInt32) (mask hash : UInt64) (k : Nat) : Prop :=
  ∀ n, n < k → ∃ v, slots[(visit mask hash n).toNat]? = some v ∧ v ≠ 0

def Indexed (slots : Array UInt32) (mask : UInt64) (hashes : Array UInt64) : Prop :=
  ∀ (i : Nat) (h : UInt64), hashes[i]? = some h →
    ∃ k, Occupied slots mask h k ∧ slots[(visit mask h k).toNat]? = some (i.toUInt32 + 1) ∧
      i + 1 < 2^32

theorem preserve_slots (slots : Array UInt32) (i : Nat)
    (empty : slots[i]? = some 0) (entry : UInt32) :
    ∀ (j : Nat) (v : UInt32), slots[j]? = some v → v ≠ 0 →
      (slots.setIfInBounds i entry)[j]? = some v := by
  intro j v get nonzero
  have diff : i ≠ j := fun eq => nonzero (Option.some.inj (get.symm.trans (eq ▸ empty)))
  rw [Array.getElem?_setIfInBounds, ite_eq_right diff]
  exact get

theorem indexed_extend {slots : Array UInt32} {mask : UInt64} {hashes : Array UInt64}
    (index : Indexed slots mask hashes)
    (hash : UInt64) (k : Nat) (occupied : Occupied slots mask hash k)
    (empty : slots[(visit mask hash k).toNat]? = some 0)
    (fit : hashes.size + 1 < 2^32) :
    Indexed (slots.setIfInBounds (visit mask hash k).toNat (hashes.size.toUInt32 + 1))
      mask (hashes.push hash) := by
  let i := (visit mask hash k).toNat
  let entry := hashes.size.toUInt32 + 1
  have preserve := preserve_slots slots i empty entry
  have keep {h n} (before : Occupied slots mask h n) :
      Occupied (slots.setIfInBounds i entry) mask h n := by
    intro j lt
    obtain ⟨v, get, nz⟩ := before j lt
    exact ⟨v, preserve _ _ get nz, nz⟩
  intro j value read
  rw [Array.getElem?_push] at read
  split at read
  · rename_i eq
    have heq := Option.some.inj read
    subst value j
    refine ⟨k, keep occupied, ?_, fit⟩
    have valid := (Array.getElem?_eq_some_iff.mp empty).1
    simp only [Array.getElem?_setIfInBounds, valid, ↓reduceIte]
  · obtain ⟨n, prior, get, width⟩ := index _ _ read
    have nz : j.toUInt32 + 1 ≠ 0 := by
      intro zero
      have t := congrArg UInt32.toNat zero
      simp at t
      omega
    exact ⟨n, keep prior, preserve _ _ get nz, width⟩

theorem empty_indexed (slots : Array UInt32) (mask : UInt64) : Indexed slots mask #[] := by
  intro i h get
  simp at get

theorem index_has_target {slots : Array UInt32} {mask : UInt64} {hashes : Array UInt64}
    (index : Indexed slots mask hashes) {id : UInt32} {hash : UInt64}
    (get : hashes[id.toNat]? = some hash) :
    ∃ k, Occupied slots mask hash k ∧
      slots[(visit mask hash k).toNat]? = some (id + 1) ∧ id + 1 ≠ 0 := by
  obtain ⟨k, occupied, slot, width⟩ := index _ _ get
  refine ⟨k, occupied, by simpa using slot, ?_⟩
  intro zero
  have t := congrArg UInt32.toNat zero
  simp at t
  omega

theorem first_empty {slots : Array UInt32} {mask : UInt64} (cap : Capacity slots mask)
    (available : ∃ i : Nat, slots[i]? = some 0) (hash : UInt64) :
    ∃ k, k < slots.size ∧ Occupied slots mask hash k ∧
      slots[(visit mask hash k).toNat]? = some 0 := by
  obtain ⟨i, atZero⟩ := available
  obtain ⟨k, bound, hit⟩ := visit_covers cap hash i (Array.getElem?_eq_some_iff.mp atZero).1
  rw [← hit] at atZero
  have find (steps : Nat) (le : steps < slots.size)
      (empty : slots[(visit mask hash steps).toNat]? = some 0) :
      ∃ j, j ≤ steps ∧ Occupied slots mask hash j ∧
        slots[(visit mask hash j).toNat]? = some 0 := by
    induction steps using Nat.strongRecOn with
    | ind n ih =>
      by_cases prior : ∃ j, j < n ∧ slots[(visit mask hash j).toNat]? = some 0
      · obtain ⟨j, earlier, seen⟩ := prior
        obtain ⟨t, tb, rest⟩ := ih j earlier (by omega) seen
        exact ⟨t, by omega, rest⟩
      refine ⟨n, Nat.le_refl _, ?_, empty⟩
      intro j lt
      have inside : (visit mask hash j).toNat < slots.size := by
        rw [visit_exact cap]
        exact Nat.mod_lt _ (by omega)
      have lookup := Array.getElem?_eq_getElem (xs := slots) inside
      exact ⟨_, lookup, fun eq => prior ⟨j, lt, by rw [lookup, eq]⟩⟩
  obtain ⟨j, jl, out⟩ := find k bound atZero
  exact ⟨j, by omega, out⟩

def WellIndexed (slots : Array UInt32) (mask : UInt64) (hashes : Array UInt64) : Prop :=
  Capacity slots mask ∧ Indexed slots mask hashes ∧
    slots.size ≤ slots.count 0 + hashes.size

theorem indexed_available {slots : Array UInt32} {mask : UInt64} {hashes : Array UInt64}
    (stable : WellIndexed slots mask hashes) (room : hashes.size < slots.size)
    (h : UInt64) :
    ∃ k, k < slots.size ∧ Occupied slots mask h k ∧
      slots[(visit mask h k).toNat]? = some 0 := by
  have count := stable.2.2
  have existsSlot := Array.mem_iff_getElem?.mp (Array.count_pos_iff.mp
    (show 0 < slots.count 0 by omega))
  exact first_empty stable.1 existsSlot h

theorem indexed_insert {slots : Array UInt32} {mask : UInt64} {hashes : Array UInt64}
    (stable : WellIndexed slots mask hashes) (hash : UInt64) (k : Nat)
    (occupied : Occupied slots mask hash k)
    (empty : slots[(visit mask hash k).toNat]? = some 0)
    (fit : hashes.size + 1 < 2^32) :
    WellIndexed (slots.setIfInBounds (visit mask hash k).toNat (hashes.size.toUInt32 + 1))
      mask (hashes.push hash) := by
  refine ⟨?_, indexed_extend stable.2.1 hash k occupied empty fit, ?_⟩
  · simpa [Capacity] using stable.1
  · have count := stable.2.2
    have bound := (Array.getElem?_eq_some_iff.mp empty).1
    simp only [Array.setIfInBounds, bound, ↓reduceDIte, Array.size_set, Array.size_push,
      Array.count_set]
    split <;> split <;> omega

inductive Rebuilt (size : Nat) (mask : UInt64) : Array UInt64 → Array UInt32 → Prop where
  | empty : Rebuilt size mask #[] (Array.replicate size 0)
  | place {slots hashes} (built : Rebuilt size mask hashes slots)
      (hash : UInt64) (k : Nat) (occupied : Occupied slots mask hash k)
      (empty : slots[(visit mask hash k).toNat]? = some 0) :
      Rebuilt size mask (hashes.push hash)
        (slots.setIfInBounds (visit mask hash k).toNat (hashes.size.toUInt32 + 1))

theorem reindexed {size : Nat} {mask : UInt64} {hashes : Array UInt64} {slots : Array UInt32}
    (cap : Capacity (Array.replicate size 0) mask) (fit : hashes.size < 2^32)
    (built : Rebuilt size mask hashes slots) :
    slots.size = size ∧ WellIndexed slots mask hashes := by
  induction built with
  | empty => exact ⟨by simp, cap, empty_indexed _ _, by simp⟩
  | place built hash k occupied empty ih =>
    rw [Array.size_push] at fit
    obtain ⟨len, stable⟩ := ih (by omega)
    exact ⟨by simp [len], indexed_insert stable hash k occupied empty fit⟩

theorem rebuild_total (size : Nat) (mask : UInt64) (hashes : Array UInt64)
    (cap : Capacity (Array.replicate size 0) mask) (fit : hashes.size < 2^32)
    (room : hashes.size ≤ size) : ∃ slots, Rebuilt size mask hashes slots := by
  by_cases e : hashes = #[]
  · subst hashes
    exact ⟨_, .empty⟩
  · obtain ⟨hs, h, rfl⟩ := Array.exists_push_of_ne_empty e
    rw [Array.size_push] at fit room
    obtain ⟨slots, built⟩ := rebuild_total size mask hs cap (by omega) (by omega)
    obtain ⟨len, stable⟩ := reindexed cap (by omega) built
    obtain ⟨k, _, occupied, empty⟩ := indexed_available stable (by omega) h
    exact ⟨_, .place built h k occupied empty⟩
termination_by hashes.size
decreasing_by subst hashes; simp

end Vesper.InternerProof
end Lookup
