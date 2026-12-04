private def singleton : Table Bool Nat := ⟨#[false], #[10], #[0], #[1, 0, 0, 0], 3, 0⟩
private def distinctHash (k : Bool) : UInt64 := if k then 4 else 0
private def distinctPair : Table Bool Nat := { pair with hashes := #[mixWord 0, mixWord 4] }

-- With identical starting hashes the wrong dense index loses the newly
-- inserted binding. In the two-home removal case a misplaced rewrite
-- loses the other key on its original probe path.
theorem insert_readback_mutation :
    publicIndex singleton (· == ·) (fun _ => 0) = true ∧
    ((runInsert (· == ·) (fun _ => 0) singleton true 20).bind fun (t, _) => publicLookup (· == ·) (fun _ => 0) t true) = some 20 ∧
    ((changedInsert (· == ·) (fun _ => 0) singleton true 20).bind fun (t, _) => publicLookup (· == ·) (fun _ => 0) t true) = none := by decide
theorem remove_frame_mutation :
    publicIndex distinctPair (· == ·) distinctHash = true ∧
    publicLookup (· == ·) distinctHash distinctPair true = some 20 ∧
    ((runRemove (· == ·) distinctHash distinctPair false).bind fun (t, _) => publicLookup (· == ·) distinctHash t true) = some 20 ∧
    ((changedRemove (· == ·) distinctHash distinctPair false).bind fun (t, _) => publicLookup (· == ·) distinctHash t true) = none := by decide

theorem observed_lookup {rawHash : K → UInt64} (laws : LawfulKeys eq rawHash) (t : Table K V) (k : K)
    (valid : Valid (mixedLaws laws) t) :
    publicLookup eq rawHash t k = lookup (mixedLaws laws) t k ∧
    (publicContains eq rawHash t k = false ↔ position (mixedLaws laws) t k = none) := by
  let m := mixedLaws laws
  cases found : rawFind m (words t.slots) (rows t.keys) (rows t.hashes) t.slots.size k with
  | none =>
    have miss := find_word_absent m t k found
    change findWord t eq k (mixWord (rawHash k)) = 18446744073709551615 at miss
    have room := space_before_insert valid.raw
    have cap := valid.representable
    have bounded : t.vals.size ≤ (18446744073709551615 : UInt64).toNat := by
      rw [valid.values]; change _ ≤ 18446744073709551615; change _ < 18446744073709551616 at cap; omega
    simp [publicLookup, publicContains, publicPosition, source_find laws t k valid, miss, position, rawPosition, lookup, found]
    exact bounded
  | some p =>
    have ⟨live, addr, entry, _⟩ := find_word_hit m t k p valid found
    change findWord t eq k (mixWord (rawHash k)) ≠ 18446744073709551615 at live
    simp only [mixed] at addr entry
    rw [addr] at entry
    simp [publicLookup, publicPosition, publicContains, source_find laws t k valid, live, addr, entry, lookup,
      position, rawPosition, found, rows]

theorem insert_observations {rawHash : K → UInt64} (laws : LawfulKeys eq rawHash) (t : Table K V) (k : K) (v : V)
    (valid : Valid (mixedLaws laws) t) (limit : t.slots.size ≤ capacityLimit) :
    ∃ next result, runInsert eq rawHash t k v = some (next, result) ∧ Valid (mixedLaws laws) next ∧
      lookup (mixedLaws laws) next k = some v ∧ result = lookup (mixedLaws laws) t k := by
  let laws' := mixedLaws laws
  have agree : runInsert eq rawHash t k v = insertWith chooseNat laws' t k v := by
    cases found : rawFind laws' (words t.slots) (rows t.keys) (rows t.hashes) t.slots.size k with
    | some p =>
      have ⟨live, addr, entry, _⟩ := find_word_hit laws' t k p valid found
      simp only [mixed] at addr entry
      rw [addr] at entry
      change findWord t eq k (mixWord (rawHash k)) ≠ 18446744073709551615 at live
      unfold runInsert
      simp only [source_find laws t k valid]
      rw [ite_eq_left live, addr]
      simp only [replace_binding_exact, insertWith, position, rawPosition, found, Option.map_some, entry]
    | none =>
      have miss := find_word_absent laws' t k found
      change findWord t eq k (mixWord (rawHash k)) = 18446744073709551615 at miss
      have keys := UInt64.toNat_ofNat_of_lt' (show t.keys.size < UInt64.size by
        have := valid.representable; have := space_before_insert valid.raw; omega)
      have asNat (g : UInt64) : (if g ≠ 0 then g.toNat else 0) = g.toNat := by
        by_cases zero : g = 0 <;> simp [zero]
      simp only [runInsert, source_find laws t k valid, miss, ne_self_iff_false, ite_false, asNat, keys, insertWith, position,
        rawPosition, found, Option.map_none, chooseNat, UInt64.ofNat_toNat, mixed]
  rw [agree]
  exact insert_with_capacity laws' t k v valid limit

theorem remove_observations {rawHash : K → UInt64} (laws : LawfulKeys eq rawHash) (t : Table K V) (k : K)
    (valid : Valid (mixedLaws laws) t) :
    ∃ next result, runRemove eq rawHash t k = some (next, result) ∧ Valid (mixedLaws laws) next ∧
      position (mixedLaws laws) next k = none ∧ result = lookup (mixedLaws laws) t k ∧
      ∀ q, eq q k = false → lookup (mixedLaws laws) next q = lookup (mixedLaws laws) t q := by
  let laws' := mixedLaws laws
  have agree : runRemove eq rawHash t k = removeWith publicEdits laws' t k := by
    cases found : rawFind laws' (words t.slots) (rows t.keys) (rows t.hashes) t.slots.size k with
    | some p =>
      have ⟨live, addr, entry, last⟩ := find_word_hit laws' t k p valid found
      simp only [mixed] at addr entry
      rw [addr] at entry
      change findWord t eq k (mixWord (rawHash k)) ≠ 18446744073709551615 at live
      have nonempty : 0 < t.keys.size := by
        obtain ⟨_, cell⟩ := raw_slot_refines laws' (rows t.keys) (words t.slots) (words t.hashes) k _ p found
        have := ((source_index_refines valid.raw).decoded _ _ _ cell).1
        omega
      have fits : t.keys.size - 1 < t.hashes.size := by rw [valid.hashes]; omega
      let e := t.slots[p]?.getD 1 - 1
      let l := UInt64.ofNat t.keys.size - 1
      have count : t.keys.size = l.toNat + 1 := by change t.keys.size = _; rw [show l.toNat = _ from last]; omega
      have bound : e.toNat ≤ l.toNat := by
        obtain ⟨_, cell⟩ := raw_slot_refines laws' (rows t.keys) (words t.slots) (words t.hashes) k _ p found
        have h := ((source_index_refines valid.raw).decoded _ _ _ cell).1
        change (t.slots[p]?.getD 1 - 1).toNat ≤ (UInt64.ofNat t.keys.size - 1).toNat
        rw [entry, last]; omega
      have ks := extracted_keys t.keys e l count bound
      have vs := extracted_values t.vals e l (valid.values.trans count) bound
      dsimp only [e, l] at ks vs
      simp only [runRemove, source_find laws t k valid, removeWith, found, live, ite_false, addr]
      simp only [ks, vs, entry, last, moved_hashes _ _ _ fits]
    | none =>
      have miss := find_word_absent laws' t k found
      simp only [mixed] at miss
      simp [runRemove, source_find laws t k valid, removeWith, found, miss, tombstoneWord]
  rw [agree]
  exact remove_with_edits laws' t k valid

private theorem accepted_index {rawHash : K → UInt64} (laws : LawfulKeys eq rawHash) (t : Table K V)
    (valid : Valid (mixedLaws laws) t) : publicIndex t eq rawHash = true := by
  have cap := valid.representable
  have room := space_before_insert valid.raw
  have keys : t.keys.size < UInt64.size := by omega
  exact (public_index_iff rawHash (mixedLaws laws) t cap keys
    (valid.values ▸ keys) (valid.hashes ▸ keys)).2 valid

-- The only ambient hypotheses are the representable lengths of runtime
-- arrays. The remaining premises and postconditions use package observers.
theorem public_insert {rawHash : K → UInt64} (laws : LawfulKeys eq rawHash) (t : Table K V) (k : K) (v : V)
    (cap : t.slots.size < UInt64.size) (keys : t.keys.size < UInt64.size)
    (vals : t.vals.size < UInt64.size) (hashes : t.hashes.size < UInt64.size)
    (index : publicIndex t eq rawHash = true) (limit : t.slots.size ≤ capacityLimit) :
    ∃ next result, runInsert eq rawHash t k v = some (next, result) ∧ publicIndex next eq rawHash = true ∧
      publicLookup eq rawHash next k = some v ∧ result = publicLookup eq rawHash t k := by
  have valid := (public_index_iff rawHash (mixedLaws laws) t cap keys vals hashes).1 index
  obtain ⟨next, result, ran, kept, read, prior⟩ := insert_observations laws t k v valid limit
  exact ⟨next, result, ran, accepted_index laws next kept, ((observed_lookup laws next k kept).1).trans read,
    prior.trans (observed_lookup laws t k valid).1.symm⟩

theorem public_remove {rawHash : K → UInt64} (laws : LawfulKeys eq rawHash) (t : Table K V) (k : K)
    (cap : t.slots.size < UInt64.size) (keys : t.keys.size < UInt64.size)
    (vals : t.vals.size < UInt64.size) (hashes : t.hashes.size < UInt64.size)
    (index : publicIndex t eq rawHash = true) :
    ∃ next result, runRemove eq rawHash t k = some (next, result) ∧ publicIndex next eq rawHash = true ∧
      publicContains eq rawHash next k = false ∧ result = publicLookup eq rawHash t k ∧
      ∀ q, eq q k = false → publicLookup eq rawHash next q = publicLookup eq rawHash t q := by
  have valid := (public_index_iff rawHash (mixedLaws laws) t cap keys vals hashes).1 index
  obtain ⟨next, result, ran, kept, absent, prior, others⟩ := remove_observations laws t k valid
  refine ⟨next, result, ran, accepted_index laws next kept, (observed_lookup laws next k kept).2.mpr absent,
    prior.trans (observed_lookup laws t k valid).1.symm, ?_⟩
  intro q different
  rw [(observed_lookup laws next q kept).1, (observed_lookup laws t q valid).1]
  exact others q different
end Vesper.FlatTableDriverSource
