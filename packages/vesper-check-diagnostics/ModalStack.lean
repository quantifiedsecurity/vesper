namespace Vesper.ModalCorrespondence

variable (rows : Array Local) (key absent : UInt32) (v : Value) (ghost borrowed : Bool)

theorem push_local_exact :
    push_local rows key v ghost borrowed absent =
      ((), rows.push ⟨key, v, ghost, borrowed, absent⟩) := by rfl

theorem record_alias_exact (slot : UInt64) (alias : UInt32) :
    record_alias rows slot alias absent =
      ((), if alias = absent then rows else
        match rows[slot.toNat]? with
        | none => rows
        | some old => rows.setIfInBounds slot.toNat {old with immutable_alias := alias}) := by
  by_cases same : alias = absent
  · simp [same, record_alias, Id.run, pure]
  · simp [record_alias, same, Id.run, pure]
    cases rows[slot.toNat]? <;> rfl

theorem close_exact (mark : UInt64) :
    end_locals rows mark = ((), rows.extract 0 mark.toNat) := by rfl

theorem alias_resolution (fallback : UInt32) (small : rows.size < 2 ^ 64) :
    (binding_alias rows key fallback = fallback ∧ ∀ i : Fin rows.size, rows[i].name ≠ key) ∨
    (∃ i : Fin rows.size, rows[i].name = key ∧ binding_alias rows key fallback =
        rows[i].immutable_alias ∧ ∀ j : Fin rows.size, i < j → rows[j].name ≠ key) := by
  have read : binding_alias rows key fallback =
      match rows[(lexicalIndex rows key).toNat]? with
      | none => fallback
      | some old => old.immutable_alias := by
    simp [binding_alias, lexicalIndex, Id.run, pure]
    cases rows[(local_row rows key).toNat]? <;> rfl
  rw [read]
  rcases innermost rows key small with ⟨miss, no⟩ | ⟨ok, hit, last⟩
  · left
    rw [miss, Array.getElem?_eq_none (Nat.le_refl _)]
    exact ⟨rfl, no⟩
  · right
    rw [Array.getElem?_eq_getElem ok]
    exact ⟨⟨_, ok⟩, hit, rfl, last⟩

theorem binding_installed (alias : UInt32) (small : rows.size < 2 ^ 64) :
    let next := (push_local rows key v ghost borrowed absent).2
    record_alias next rows.size.toUInt64 alias absent =
      ((), rows.push ⟨key, v, ghost, borrowed, alias⟩) := by
  rw [push_local_exact]
  simp only [record_alias_exact, show rows.size.toUInt64.toNat = rows.size from Nat.mod_eq_of_lt small,
    Array.getElem?_push_size]
  split
  · subst alias
    rfl
  · simp [Array.setIfInBounds, Array.set_push]

theorem binding_shadows (alias fallback : UInt32) (small : rows.size + 1 < 2 ^ 64)
    (order : Array UInt32) (items : Array ItemNode) (functions : Array FnNode) :
    let next := (push_local rows key v ghost borrowed absent).2
    let bound := (record_alias next rows.size.toUInt64 alias absent).2
    binding_alias bound key fallback = alias ∧
      name_target bound order items functions key absent = (rows.size.toUInt64, absent) := by
  have fit : rows.size < 2 ^ 64 := by omega
  simp only [binding_installed rows key absent v ghost borrowed alias fit]
  let binding : Local := ⟨key, v, ghost, borrowed, alias⟩
  let bound := rows.push binding
  have size : bound.size = rows.size + 1 := Array.size_push _
  have last : rows.size < bound.size := by omega
  have hit : bound[rows.size] = binding := by simp [bound]
  have chosen : (lexicalIndex bound key).toNat = rows.size := by
    rcases innermost bound key (by omega) with ⟨_, miss⟩ | ⟨inside, _, latest⟩
    · exact False.elim (miss ⟨rows.size, last⟩ (by simp [hit, binding]))
    · apply Classical.byContradiction
      intro different
      exact latest ⟨rows.size, last⟩ (show (lexicalIndex bound key).toNat < rows.size by omega)
        (by simp [hit, binding])
  change binding_alias bound key fallback = alias ∧ name_target bound order items functions key absent = _
  constructor
  · simp [binding_alias, Id.run, pure, ← show lexicalIndex bound key = local_row bound key from rfl,
      chosen, Array.getElem?_eq_getElem last, hit, binding]
  · have inBounds : lexicalIndex bound key ≠ bound.size.toUInt64 := by
      rw [Ne, ← UInt64.toNat_inj, chosen, show bound.size.toUInt64.toNat = bound.size from
        Nat.mod_eq_of_lt (by omega)]
      omega
    rw [name_target_exact]
    simp only [inBounds, ↓reduceIte]
    apply congrArg (fun id => (id, absent))
    exact UInt64.toNat_inj.mp (chosen.trans (show rows.size.toUInt64.toNat = rows.size from
      Nat.mod_eq_of_lt fit).symm)

theorem scope_restored (suffix : Array Local) (small : rows.size < 2 ^ 64) :
    end_locals (rows ++ suffix) rows.size.toUInt64 = ((), rows) := by
  rw [close_exact, show rows.size.toUInt64.toNat = rows.size from Nat.mod_eq_of_lt small,
    Array.extract_append_left]
  simp

end Vesper.ModalCorrespondence
