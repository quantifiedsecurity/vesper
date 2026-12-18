namespace Vesper.ArenaCorrespondence

variable {α : Type}

theorem length_exact (rows : Array α) (project : α → ArenaList) (id : UInt32) :
    (arena_length rows project id).toNat =
      (rows[id.toNat]?.map fun r => (project r).len.toNat).getD 0 := by
  simp [arena_length, Id.run, pure, index_widen]
  cases rows[id.toNat]? <;> simp [index_widen]

def listRead (rows : Array α) (pool : Array UInt32) (project : α → ArenaList)
    (id : UInt32) (i : Nat) : Option UInt32 :=
  rows[id.toNat]?.bind fun r =>
    let span := project r
    if i < span.len.toNat then pool[span.first.toNat + i]? else none

theorem entry_exact (rows : Array α) (pool : Array UInt32) (project : α → ArenaList)
    (absent id : UInt32) (i : UInt64) :
    arena_entry rows pool project absent id i = (listRead rows pool project id i.toNat).getD absent := by
  cases hr : rows[id.toNat]? with
  | none => simp [arena_entry, listRead, Id.run, pure, index_widen, hr]
  | some r =>
    have bound := (project r).first.toNat_lt
    have size := (project r).len.toNat_lt
    by_cases h : i.toNat < (project r).len.toNat
    · have fits : ((project r).first.toNat + i.toNat) % 2^64 = (project r).first.toNat + i.toNat :=
        Nat.mod_eq_of_lt (by omega)
      simp [arena_entry, listRead, Id.run, pure, index_widen, hr, unwrap_exact, UInt64.lt_iff_toNat_lt, h, fits]
    · simp [arena_entry, listRead, Id.run, pure, index_widen, hr, UInt64.lt_iff_toNat_lt, h]

theorem adjacent_rejected (rows : Array α) (pool : Array UInt32) (project : α → ArenaList)
    (absent id : UInt32) (i : UInt64) (outside : arena_length rows project id ≤ i) :
    arena_entry rows pool project absent id i = absent := by
  rw [entry_exact]
  rw [UInt64.le_iff_toNat_le, length_exact] at outside
  cases h : rows[id.toNat]? <;> simp [listRead, h] at outside ⊢
  simp [Nat.not_lt.mpr outside]

theorem binding_exact (rows : Array α) (project : α → ArenaBinder)
    (tag : UInt8) (absent id : UInt32) :
    arena_binding rows project tag absent id =
      match rows[id.toNat]? with
      | none => absent
      | some r => if (project r).kind = tag then (project r).name else absent := by
  cases h : rows[id.toNat]? <;> simp [arena_binding, Id.run, pure, index_widen, h]

theorem argument_exact (rows : Array α) (project : α → ArenaArgument)
    (len : UInt32 → UInt64) (absent id : UInt32) :
    arena_argument rows project len absent id =
      match rows[id.toNat]? with
      | none => absent
      | some r => if (project r).explicit = false ∧ len (project r).projections = 0
                  then (project r).expr else absent := by
  cases h : rows[id.toNat]? <;> simp [arena_argument, Id.run, pure, index_widen, h] <;> grind

end Vesper.ArenaCorrespondence
