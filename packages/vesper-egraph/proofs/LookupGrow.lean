namespace Lookup.Vesper.InternerProof
open LookupEquations

/-- Both loops of the generated rehash CFG share two back edges.
At zero depth each continuation has an arbitrary result. -/
structure Growth where
  outer : UInt64 → UInt64 → UInt64 → Interner → Unit × Interner
  inner : UInt64 → UInt64 → UInt64 → UInt64 → Interner → Unit × Interner

def growth (init : Growth) : Nat → Growth
  | 0 => init
  | n+1 => ⟨openG1 (growth init n).inner, openG10 (growth init n).outer (growth init n).inner⟩

def Outer (init : Growth) (n id mask : UInt64) (t u : Interner) : Prop :=
  Settles (fun k => «$block_Interner::grow_1$fuel» k n id mask t) ((), u) ∧
  Settles (fun k => some ((growth init k).outer n id mask t)) ((), u)

def Inner (init : Growth) (n id i mask : UInt64) (t u : Interner) : Prop :=
  Settles (fun k => «$block_Interner::grow_10$fuel» k n id i mask t) ((), u) ∧
  Settles (fun k => some ((growth init k).inner n id i mask t)) ((), u)

def placed (t : Interner) (i id : UInt64) :=
  { t with slots := t.slots.setIfInBounds i.toNat (UInt32.ofInt id.toNat + 1) }

theorem grow_inner_empty (init : Growth) (n id i mask : UInt64) (t u : Interner)
    (empty : t.slots[i.toNat]? = some 0)
    (next : Outer init n (id+1) mask (placed t i id) u) :
    Inner init n id i mask t u := by
  obtain ⟨⟨b, tail⟩, ⟨d, cont⟩⟩ := next
  refine ⟨⟨b+5, ?_⟩, ⟨d+1, ?_⟩⟩
  · intro k ge
    obtain ⟨m, lower, rfl⟩ := show ∃ m, b ≤ m ∧ k = m+5 from ⟨k-5, by omega, by omega⟩
    simp only [«$block_Interner::grow_10$fuel», empty]
    exact tail m lower
  · intro k ge
    cases k with
    | zero => omega
    | succ k =>
      simp only [growth, openG10, empty]
      exact cont k (by omega)

theorem grow_inner_busy (init : Growth) (n id i mask : UInt64) (t u : Interner)
    (v : UInt32) (get : t.slots[i.toNat]? = some v) (nz : v ≠ 0)
    (next : Inner init n id ((i+1) &&& mask) mask t u) :
    Inner init n id i mask t u := by
  obtain ⟨⟨b, tail⟩, ⟨d, cont⟩⟩ := next
  refine ⟨⟨b+5, ?_⟩, ⟨d+1, ?_⟩⟩
  · intro k ge
    obtain ⟨m, lower, rfl⟩ := show ∃ m, b ≤ m ∧ k = m+5 from ⟨k-5, by omega, by omega⟩
    simp only [«$block_Interner::grow_10$fuel», get, «$block_Interner::grow_13$fuel»,
      «$block_Interner::grow_12$fuel», beq_iff_eq, nz, ↓reduceIte]
    exact tail m lower
  · intro k ge
    cases k with
    | zero => omega
    | succ k =>
      simp only [growth, openG10, get, beq_iff_eq, nz, ↓reduceIte]
      exact cont k (by omega)

theorem grow_outer_read (init : Growth) (n id mask h : UInt64) (t u : Interner)
    (pos : id < n) (get : t.hashes[id.toNat]? = some h)
    (next : Inner init n id (h &&& mask) mask t u) :
    Outer init n id mask t u := by
  obtain ⟨⟨b, tail⟩, ⟨d, cont⟩⟩ := next
  have test : decide (id ≥ n) = false := decide_eq_false (fun ge => Nat.not_le_of_lt (UInt64.lt_iff_toNat_lt.mp pos) (UInt64.le_iff_toNat_le.mp ge))
  refine ⟨⟨b+5, ?_⟩, ⟨d+1, ?_⟩⟩
  · intro k ge
    obtain ⟨m, lower, rfl⟩ := show ∃ m, b ≤ m ∧ k = m+5 from ⟨k-5, by omega, by omega⟩
    simp only [«$block_Interner::grow_1$fuel», test, Bool.false_eq_true, ↓reduceIte,
      «$block_Interner::grow_4$fuel», «$block_Interner::grow_5$fuel», get]
    exact tail m lower
  · intro k ge
    cases k with
    | zero => omega
    | succ k =>
      simp only [growth, openG1, test, Bool.false_eq_true, ↓reduceIte, get]
      exact cont k (by omega)

theorem grow_outer_done (init : Growth) (n mask : UInt64) (t : Interner) :
    Outer init n n mask t t := by
  refine ⟨⟨3, ?_⟩, ⟨1, ?_⟩⟩
  · intro k ge
    obtain ⟨m, rfl⟩ := show ∃ m, k = m+3 from ⟨k-3, by omega⟩
    simp only [«$block_Interner::grow_1$fuel», show decide (n ≥ n) = true by simp,
      ↓reduceIte]
    rfl
  · intro k ge
    cases k with
    | zero => omega
    | succ k =>
      simp only [growth, openG1, show decide (n ≥ n) = true by simp, ↓reduceIte]
      rfl

theorem grow_over_chain (init : Growth) (n id mask h : UInt64) (t u : Interner)
    (pos : id < n) (get : t.hashes[id.toNat]? = some h)
    (k : Nat) (occupied : Occupied t.slots mask h k)
    (empty : t.slots[(visit mask h k).toNat]? = some 0)
    (next : Outer init n (id+1) mask (placed t (visit mask h k) id) u) :
    Outer init n id mask t u := by
  have walk : ∀ j, j ≤ k → Inner init n id (visit mask h j) mask t u := by
    intro j le
    induction gap : k-j generalizing j with
    | zero =>
      rw [show j = k by omega]
      exact grow_inner_empty init n id _ mask t u empty next
    | succ n ih =>
      obtain ⟨v, read, nz⟩ := occupied j (by omega)
      exact grow_inner_busy _ _ _ _ _ _ _ v read nz (ih (j+1) (by omega) (by omega))
  exact grow_outer_read _ _ _ _ _ _ _ pos get (walk 0 (Nat.zero_le k))

theorem grow_rebuild (size : Nat) (mask n : UInt64)
    (cap : Capacity (Array.replicate size 0) mask)
    (fit : n.toNat < 2^32) (room : n.toNat ≤ size)
    (seen : Array UInt64) (todo : List UInt64) (id : UInt64) (t : Interner)
    (count : n.toNat = t.hashes.size) (current : id.toNat = seen.size)
    (split : t.hashes = seen ++ todo.toArray)
    (built : Rebuilt size mask seen t.slots) :
    ∃ finalSlots, Rebuilt size mask t.hashes finalSlots ∧
      ∀ init, Outer init n id mask t {t with slots := finalSlots} := by
  induction todo generalizing seen id t with
  | nil =>
    simp at split
    have eq : id = n := UInt64.toNat_inj.mp (by rw [count, split, current])
    subst id
    refine ⟨t.slots, split.symm ▸ built, ?_⟩
    exact fun init => grow_outer_done _ _ _ _
  | cons h todo ih =>
    have width : t.hashes.size = seen.size + (todo.length+1) := by
      conv => lhs; rw [split]
      simp
    have pos : id < n := UInt64.lt_iff_toNat_lt.mpr (by omega)
    have get : t.hashes[id.toNat]? = some h := by
      rw [current, split, Array.getElem?_append_right (Nat.le_refl _), Nat.sub_self]
      simp
    obtain ⟨len, stable⟩ := reindexed cap (by omega) built
    obtain ⟨k, _, occ, empty⟩ := indexed_available stable (by omega) h
    let i := visit mask h k
    let u := placed t i id
    have updated : Rebuilt size mask (seen.push h) u.slots := by
      have code : UInt32.ofInt id.toNat = seen.size.toUInt32 := by
        rw [current]
        apply UInt32.toNat_inj.mp
        simp [UInt32.ofInt]
        omega
      unfold u placed
      rw [code]
      exact .place built h k occ empty
    have inc : (id+1).toNat = (seen.push h).size := by
      rw [UInt64.toNat_add, show (1 : UInt64).toNat = 1 by rfl, Array.size_push,
        Nat.mod_eq_of_lt (by omega), current]
    have rest : u.hashes = seen.push h ++ todo.toArray := by
      change t.hashes = _
      rw [split]
      apply Array.toList_inj.mp
      simp
    obtain ⟨finalSlots, complete, run⟩ := ih (seen.push h) (id+1) u count inc rest updated
    exact ⟨finalSlots, complete, fun init =>
      grow_over_chain init n id mask h t _ pos get k occ empty (run init)⟩

def Grow (t u : Interner) : Prop :=
  ∀ init : Growth,
    Settles (fun k => «Interner::grow$fuel» k t) ((), u) ∧
    Settles (fun k => some (openG (growth init k).outer t)) ((), u)

def doubled (t : Interner) := t.slots.size.toUInt64 * 2

def cleared (t : Interner) :=
  {t with slots := Array.replicate (doubled t).toNat 0, mask := doubled t - 1}

theorem grow_start (t u : Interner)
    (loop : ∀ init, Outer init t.hashes.size.toUInt64 0 (doubled t - 1) (cleared t) u) :
    Grow t u := by
  intro init
  have empty (xs : Array UInt32) : Array.append #[] xs = xs := Array.empty_append
  obtain ⟨⟨b, tail⟩, cont⟩ := loop init
  refine ⟨⟨b+2, ?_⟩, ?_⟩
  · intro k ge
    obtain ⟨m, lower, rfl⟩ := show ∃ m, b ≤ m ∧ k = m+2 from ⟨k-2, by omega, by omega⟩
    simp only [«Interner::grow$fuel», «$block_Interner::grow_0$fuel»,
      Array.emptyWithCapacity_eq, Array.extract_empty, Array.size_empty, Nat.sub_zero,
      empty]
    exact tail m lower
  · obtain ⟨d, cont⟩ := cont
    refine ⟨d, ?_⟩
    intro k ge
    simp only [openG, Array.emptyWithCapacity_eq, Array.extract_empty, Array.size_empty,
      Nat.sub_zero, empty]
    exact cont k ge

theorem grow_exact (t : Interner) (capacity : Capacity t.slots t.mask)
    (fit : t.hashes.size < 2^32) (room : t.hashes.size ≤ t.slots.size)
    (width : t.slots.size < 2^63) :
    ∃ slots, Grow t { t with slots := slots, mask := doubled t - 1 } ∧
      slots.size = t.slots.size * 2 ∧ WellIndexed slots (doubled t - 1) t.hashes := by
  have size : (doubled t).toNat = t.slots.size * 2 := by
    have old : t.slots.size.toUInt64.toNat = t.slots.size := Nat.mod_eq_of_lt (by omega)
    rw [doubled, UInt64.toNat_mul, old, show (2 : UInt64).toNat = 2 by rfl,
      Nat.mod_eq_of_lt (by omega)]
  have cap : Capacity (Array.replicate (doubled t).toNat 0) (doubled t - 1) := by
    obtain ⟨bits, bound, len, _⟩ := capacity
    have lt : bits < 63 := by
      by_cases eq : bits = 63
      · subst bits; omega
      · omega
    have positive : 1 ≤ t.slots.size := by rw [len]; exact Nat.two_pow_pos _
    have lo : (1 : UInt64) ≤ doubled t := UInt64.le_iff_toNat_le.mpr (by
      rw [show (1 : UInt64).toNat = 1 by rfl]; omega)
    exact ⟨bits+1, by omega, by rw [Array.size_replicate, size, len, Nat.pow_succ],
      by rw [UInt64.toNat_sub_of_le _ _ lo, Array.size_replicate]; rfl⟩
  have count : t.hashes.size.toUInt64.toNat = t.hashes.size := Nat.mod_eq_of_lt (by omega)
  obtain ⟨slots, rebuilt, loop⟩ := grow_rebuild (doubled t).toNat (doubled t - 1)
    t.hashes.size.toUInt64 cap (by omega) (by omega) #[] t.hashes.toList 0 (cleared t) count rfl
    (by simp [cleared]) .empty
  obtain ⟨len, stable⟩ := reindexed cap fit rebuilt
  exact ⟨slots, grow_start t _ loop, len.trans size, stable⟩

end Lookup.Vesper.InternerProof
