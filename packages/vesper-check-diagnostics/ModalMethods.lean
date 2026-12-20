namespace Vesper.ModalCorrespondence

/-- First usable row in a declared interval. An empty interval cannot
borrow a method from a neighbouring list, even when the pool is shared. -/
def firstUsable (read : Nat → UInt32) (absent : UInt32) (start count : Nat) : UInt32 :=
  (((List.range' start count).map read).find? fun id => id != absent).getD absent

theorem interval_search_exact (read : Nat → UInt32) (absent : UInt32) (i n : UInt64)
    (fits : i.toNat + n.toNat < 2 ^ 64) :
    let pos := first_match (fun j => read j.toNat != absent) i n
    (if pos == i + n then absent else read pos.toNat) =
      firstUsable read absent i.toNat n.toNat := by
  rw [first_match]
  by_cases empty : n = 0
  · subst n; simp [firstUsable, Id.run, pure, bind]
  have pos : 0 < n.toNat := Nat.pos_of_ne_zero fun e => empty (UInt64.toNat_inj.mp e)
  have sub : (n - 1).toNat = n.toNat - 1 :=
    UInt64.toNat_sub_of_le n 1 (UInt64.le_iff_toNat_le.mpr pos)
  have step : (i + 1).toNat = i.toNat + 1 := by
    rw [UInt64.toNat_add]
    exact Nat.mod_eq_of_lt (by change i.toNat + 1 < 2 ^ 64; omega)
  have rest := interval_search_exact read absent (i + 1) (n - 1) (by omega)
  have stop : i + 1 + (n - 1) = i + n := by
    apply UInt64.toNat_inj.mp
    rw [UInt64.toNat_add, step, sub, UInt64.toNat_add]
    congr 1; omega
  have range : List.range' i.toNat n.toNat =
      i.toNat :: List.range' (i.toNat + 1) (n.toNat - 1) :=
    List.range'_eq_cons_iff.mpr ⟨rfl, pos, rfl⟩
  dsimp only [firstUsable] at rest ⊢
  rw [step, sub, stop] at rest
  have ne : i ≠ i + n := by
    rw [Ne, ← UInt64.toNat_inj, UInt64.toNat_add, Nat.mod_eq_of_lt fits]
    omega
  by_cases hit : read i.toNat = absent
  · simpa [Id.run, pure, bind, empty, range, hit] using rest
  · simp [Id.run, pure, bind, empty, range, hit, ne]
termination_by n.toNat
decreasing_by omega

variable (impls : Array ImplNode) (types : Array TypeNode) (lists : Array ListRef)
  (pool : Array UInt32) (functions : Array FnNode)

theorem method_scan_exact (key absent : UInt32) (n i : UInt64) :
    (method_scan pool functions key absent n ⟨i⟩).position =
      first_match (fun j => method_entry pool functions j key absent != absent) i n := by
  apply direct_table_scan
  · intro k; rw [method_scan]; simp [Id.run, pure, bind]
  · intro count pos ne
    rw [method_scan]
    cases h : (fun j => method_entry pool functions j key absent != absent) pos <;>
      simp [method_probe, Id.run, pure, bind, ne, h]

theorem impl_scan_exact (owner key absent : UInt32) (n i : UInt64) :
    (impl_scan impls types lists pool functions owner key absent n ⟨i⟩).position =
      first_match (fun j => impl_entry impls types lists pool functions j owner key absent != absent) i n := by
  apply direct_table_scan
  · intro k; rw [impl_scan]; simp [Id.run, pure, bind]
  · intro count pos ne
    rw [impl_scan]
    cases h : (fun j => impl_entry impls types lists pool functions j owner key absent != absent) pos <;>
      simp [impl_probe, Id.run, pure, bind, ne, h]

def spelledMethod (t : TextTable) (name : String) (absent : UInt32) (index : Nat) : UInt32 :=
  match pool[index]? with
  | none => absent
  | some id =>
    match functions[id.toNat]? with
    | none => absent
    | some row => if t.spell row.name == some name then id else absent

def spelledImpl (t : TextTable) (receiver name : String) (absent : UInt32) (index : Nat) : UInt32 :=
  match impls[index]? with
  | none => absent
  | some item =>
    match types[item.ty.toNat]? with
    | none => absent
    | some ty =>
      if ty.kind == namedTag && t.spell ty.a == some receiver then
        match lists[item.methods.toNat]? with
        | none => absent
        | some span => firstUsable (spelledMethod pool functions t name absent)
            absent span.first.toNat span.len.toNat
      else absent

variable {t : TextTable} {owner key : UInt32} {receiver name : String}

private theorem same_spelling (valid : t.unique) (query : t.spell key = some name) (i : UInt32) :
    (t.spell i == some name) = (i == key) := by
  apply Bool.eq_iff_iff.mpr
  rw [beq_iff_eq, beq_iff_eq]
  exact ⟨fun eq => valid _ _ _ eq query, fun eq => eq.symm ▸ query⟩

theorem method_entry_exact (valid : t.unique) (query : t.spell key = some name)
    (absent : UInt32) (i : UInt64) :
    method_entry pool functions i key absent = spelledMethod pool functions t name absent i.toNat := by
  simp [method_entry, spelledMethod, Id.run, pure, getter_index, same_spelling valid query]
  cases pool[i.toNat]? with
  | none => rfl
  | some id => simp only; cases functions[id.toNat]? <;> rfl

theorem impl_entry_exact (valid : t.unique) (target : t.spell owner = some receiver)
    (query : t.spell key = some name) (absent : UInt32) (i : UInt64) :
    impl_entry impls types lists pool functions i owner key absent =
      spelledImpl impls types lists pool functions t receiver name absent i.toNat := by
  simp [impl_entry, spelledImpl, Id.run, pure, getter_index, same_spelling valid target,
    method_scan_exact, method_entry_exact pool functions valid query]
  cases impls[i.toNat]? with
  | none => rfl
  | some item =>
    simp only
    cases types[item.ty.toNat]? with
    | none => rfl
    | some ty =>
      simp only [namedTag]
      by_cases hk : ty.kind = namedTag
      all_goals unfold namedTag at hk
      · by_cases ha : ty.a = owner
        · simp [hk, ha]
          cases lists[item.methods.toNat]? with
          | none => rfl
          | some span =>
            have fit : (UInt64.ofInt ↑span.first.toNat).toNat +
                (UInt64.ofInt ↑span.len.toNat).toNat < 2 ^ 64 := by
              rw [getter_index, getter_index]
              have := span.first.toNat_lt
              have := span.len.toNat_lt
              omega
            simpa only [getter_index, beq_iff_eq] using interval_search_exact
              (spelledMethod pool functions t name absent) absent _ _ fit
        · simp [hk, ha]
      · simp [hk]

/-- For valid receiver and method symbols the production resolver selects
the first method with matching spelling, in impl order and then list order. -/
theorem method_row_exact (valid : t.unique) (target : t.spell owner = some receiver)
    (query : t.spell key = some name) (absent : UInt32) (missing : t.spell absent = none)
    (fits : impls.size < 2 ^ 64) :
    method_row impls types lists pool functions owner key absent =
      firstUsable (spelledImpl impls types lists pool functions t receiver name absent)
        absent 0 impls.size := by
  have live : owner ≠ absent := by intro eq; rw [eq, missing] at target; contradiction
  have named : key ≠ absent := by intro eq; rw [eq, missing] at query; contradiction
  have width : impls.size.toUInt64.toNat = impls.size := Nat.mod_eq_of_lt fits
  simp [method_row, Id.run, pure, live, named, impl_scan_exact,
    impl_entry_exact impls types lists pool functions valid target query]
  have search := interval_search_exact
    (spelledImpl impls types lists pool functions t receiver name absent)
    absent 0 impls.size.toUInt64 (by simpa [width] using fits)
  simp only [UInt64.toNat_zero, width, UInt64.zero_add, beq_iff_eq] at search
  rw [← search]
  split
  · rename_i eq
    rw [eq, width]
    simp [spelledImpl]
  · rfl

private theorem firstUsable_found {read : Nat → UInt32} {absent id : UInt32}
    {start count : Nat} (result : firstUsable read absent start count = id) (live : id ≠ absent) :
    ∃ i ∈ List.range' start count, read i = id := by
  obtain eq | ⟨_, miss⟩ := Option.getD_eq_iff.mp result
  · exact List.mem_map.mp (List.mem_of_find?_eq_some eq)
  · exact False.elim (live miss.symm)

/-- Every successful search witnesses the owner, the list span, and
the linked function. The selected signature includes the receiver slot. -/
theorem method_signature (valid : t.unique) (target : t.spell owner = some receiver)
    (query : t.spell key = some name) (params : Array ParamNode) (r : SignatureArena)
    (base : UInt32) (missing : t.spell r.absent = none) (fits : impls.size < 2 ^ 64)
    (resolved : method_row impls types lists pool functions owner key r.absent ≠ r.absent)
    {n k : Nat} (ds : Declarations n) (ok : accepted ds k) (expected : PackedSignature) :
    let arena := storedArena r functions params
    let selected := method_row impls types lists pool functions owner key r.absent
    let value : Callable := ⟨r.absent, selected, base, 0⟩
    ∃ (i : Nat) (item : ImplNode) (ty : TypeNode) (span : ListRef) (j : Nat),
      impls[i]? = some item ∧ types[item.ty.toNat]? = some ty ∧
      ty.kind = namedTag ∧ t.spell ty.a = some receiver ∧
      lists[item.methods.toNat]? = some span ∧ j ∈ List.range' span.first.toNat span.len.toNat ∧
      pool[j]? = some selected ∧
    ∃ f, functions[selected.toNat]? = some f ∧ t.spell f.name = some name ∧
      (let provided : PackedSignature := ⟨f.params, f.result, 0, false⟩
       arena.selected value = some provided ∧
       (arena.compare ds (sourceRun ds k) provided expected ↔
          arena.count provided = arena.count expected ∧
          (arena.ty provided.result).erased = (arena.ty expected.result).erased ∧
          (∀ a, actualOrigin ds (arena.ty provided.result) provided.inferred a →
            actualOrigin ds (arena.ty expected.result) expected.inferred a) ∧
          ∀ i < arena.count expected,
            (arena.parameter provided i).erased = (arena.parameter expected i).erased ∧
            ∀ a, typeOrigin ds [] (arena.parameter expected i) (restriction a) →
              typeOrigin ds [] (arena.parameter provided i) (restriction a))) := by
  dsimp only
  have chosen := method_row_exact impls types lists pool functions valid target query r.absent missing fits
  obtain ⟨i, _, outer⟩ := firstUsable_found chosen.symm resolved
  unfold spelledImpl at outer
  split at outer
  · exact False.elim (resolved outer.symm)
  split at outer
  · exact False.elim (resolved outer.symm)
  split at outer
  case isFalse => exact False.elim (resolved outer.symm)
  rename_i item hi _ ty ht matchPair
  simp only [Bool.and_eq_true, beq_iff_eq] at matchPair
  split at outer
  · exact False.elim (resolved outer.symm)
  rename_i span hs
  obtain ⟨j, hj, inner⟩ := firstUsable_found outer resolved
  unfold spelledMethod at inner
  split at inner
  · exact False.elim (resolved inner.symm)
  split at inner
  · exact False.elim (resolved inner.symm)
  split at inner
  case isFalse => exact False.elim (resolved inner.symm)
  rename_i id poolRow _ f row same
  rw [inner] at poolRow row
  refine ⟨i, item, ty, span, j, hi, ht, matchPair.1, matchPair.2, hs, hj, poolRow,
    f, row, beq_iff_eq.mp same, ?_, packed_signature _ ds ok _ _⟩
  simp [signature_selection, SignatureArena.lookup, storedArena, resolved, function_signature_exact, row]

end Vesper.ModalCorrespondence
