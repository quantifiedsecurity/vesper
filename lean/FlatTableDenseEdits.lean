import Init.Data.Nat.Bitwise.Lemmas

/-! The dense value and index edits of FlatTable, using mathematical indices.
Keys here are equivalence classes of the lawful key equality. A position
denotes the result of probing, with the missing sentinel represented by none.
The separate refinement obligation is to show that the open-addressed index
implements these position changes, including through rebuild. -/
namespace Vesper.FlatTableDenseEdits

variable {K V : Type} [DecidableEq K]

structure Dense (K V : Type) where
  size : Nat
  position : K → Option Nat
  value : Nat → Option V

def lookup (t : Dense K V) (q : K) := (t.position q).bind t.value

def set (t : Dense K V) (k : K) (v : V) : Dense K V × Option V :=
  let old := t.position k
  let i := old.getD t.size
  (⟨if old.isSome then t.size else t.size + 1,
    fun q => if q = k then some i else t.position q,
    fun j => if j = i then some v else t.value j⟩, old.bind t.value)

theorem set_binding (t : Dense K V) (k : K) (v : V) :
    lookup (set t k v).1 k = some v ∧ (set t k v).2 = lookup t k := by
  simp [set, lookup]

-- Replace the removed key's position with the last entry, then pop the tail.
def erase (t : Dense K V) (k : K) : Dense K V × Option V :=
  match t.position k with
  | none => (t, none)
  | some hole =>
    let last := t.size - 1
    (⟨last,
      fun q => if q = k then none else (t.position q).map fun j => if j = last then hole else j,
      fun j => if j = last then none else if j = hole then t.value last else t.value j⟩,
      if hole = last then t.value last else t.value hole)

theorem erase_returns_binding (t : Dense K V) (k : K) :
    (erase t k).2 = lookup t k := by
  unfold erase lookup
  split
  · simp_all
  · rename_i i hi
    by_cases last : i = t.size - 1 <;> simp_all

theorem erase_absent (t : Dense K V) (k : K) : lookup (erase t k).1 k = none := by
  unfold erase lookup
  split <;> simp_all

-- Uniqueness follows from a one-to-one correspondence of occupied slots
-- with dense entries and lawful key equality. No equality on values is used.
theorem erase_preserves_other (t : Dense K V) (k q : K) (hne : q ≠ k)
    (unique : ∀ {a b i}, t.position a = some i → t.position b = some i → a = b) :
    lookup (erase t k).1 q = lookup t q := by
  unfold erase lookup
  split
  · rfl
  · rename_i hole hk
    cases hq : t.position q with
    | none => simp [hne, hq]
    | some j =>
      have apart : j ≠ hole := by
        intro eq
        apply hne
        exact unique (eq ▸ hq) hk
      by_cases isLast : j = t.size - 1
      · have other : hole ≠ t.size - 1 := by
          intro h
          exact apart (isLast.trans h.symm)
        simp [hne, hq, isLast, other]
      · simp [hne, hq, isLast, apart]

-- Scan one complete linear-probe cycle in cyclic order, stopping at the
-- first empty slot. Hashes must agree for equal keys as in the v4 clauses.
theorem next_probe (home distance power : Nat) :
    (((home + distance) % 2 ^ power + 1) &&& (2 ^ power - 1)) =
      (home + (distance + 1)) % 2 ^ power := by
  rw [Nat.and_two_pow_sub_one_eq_mod, Nat.mod_add_mod, Nat.add_assoc]

theorem probe_visits (home slot capacity : Nat) (hhome : home < capacity)
    (hslot : slot < capacity) : ∃ distance < capacity, (home + distance) % capacity = slot := by
  by_cases ahead : home ≤ slot
  · refine ⟨slot - home, by omega, ?_⟩
    have atSlot : home + (slot - home) = slot := by omega
    rw [atSlot, Nat.mod_eq_of_lt hslot]
  · refine ⟨capacity - home + slot, by omega, ?_⟩
    have wrapped : home + (capacity - home + slot) = slot + capacity := by omega
    rw [wrapped, Nat.add_mod_right, Nat.mod_eq_of_lt hslot]

inductive Slot (K : Type) where
  | empty
  | tombstone
  | occupied (key : K) (entry : Nat)

def probe (q : K) : List (Slot K) → Option Nat
  | [] | .empty :: _ => none
  | .tombstone :: rest => probe q rest
  | .occupied k i :: rest => if k = q then some i else probe q rest

def hasFree : List (Slot K) → Bool
  | [] => false
  | .empty :: _ | .tombstone :: _ => true
  | .occupied _ _ :: rest => hasFree rest

def placeFirst (k : K) (i : Nat) : List (Slot K) → List (Slot K)
  | [] => []
  | .empty :: rest | .tombstone :: rest => .occupied k i :: rest
  | .occupied a j :: rest => .occupied a j :: placeFirst k i rest

theorem probe_placed (slots : List (Slot K)) (k : K) (i : Nat)
    (absent : probe k slots = none) (free : hasFree slots = true) :
    probe k (placeFirst k i slots) = some i := by
  induction slots with
  | nil => simp [hasFree] at free
  | cons s rest ih =>
    cases s with
    | empty | tombstone => simp [placeFirst, probe]
    | occupied a j =>
      by_cases equal : a = k
      · simp [probe, equal] at absent
      · simp only [probe, equal, ite_false] at absent
        simpa [placeFirst, probe, equal] using ih absent free

def eraseSlot (k : K) (hole last : Nat) : Slot K → Slot K
  | .occupied a i =>
    if a = k then .tombstone else .occupied a (if i = last then hole else i)
  | s => s

-- The occupied entry for k is unique in a valid table. Mapping this edit
-- across a probe cycle describes tombstoning it and relabelling the former
-- last entry, including when both edits would designate the same slot.
theorem probe_erased (slots : List (Slot K)) (k q : K) (hole last : Nat) :
    probe q (slots.map (eraseSlot k hole last)) =
      if q = k then none else (probe q slots).map fun i => if i = last then hole else i := by
  induction slots with
  | nil => simp [probe]
  | cons s rest ih =>
    cases s with
    | empty => simp [probe, eraseSlot]
    | tombstone => simpa [probe, eraseSlot] using ih
    | occupied a i =>
      by_cases ak : a = k <;> by_cases aq : a = q <;> by_cases qk : q = k <;>
        simp_all [probe, eraseSlot]

end Vesper.FlatTableDenseEdits
