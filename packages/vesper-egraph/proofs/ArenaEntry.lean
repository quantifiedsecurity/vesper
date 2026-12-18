namespace Vesper.ArenaCorrespondence
open TableEquations

abbrev OperatorLookup := Interner → Option (UInt32 × UInt32)
abbrev CheckedApply := Ast → Array TypeRow → Option (UInt32 × UInt32) → Proposal → Bool × Ast

variable (a : Ast) (codes : Array UInt64) (lookup : OperatorLookup) (propose : Proposal)

/-- Open only the two loop calls. The guards and both returned values are
the executable equations, including the state returned by specialization. -/
noncomputable def checkedEntry (read : Array UInt64 → Bool × Array TypeRow) (apply : CheckedApply) :=
  let yes := «open_$block_specialize_checked_4» apply «open_$block_specialize_checked_6»
  let no := «open_$block_specialize_checked_5» «open_$block_specialize_checked_6»
  let gate := «open_$block_specialize_checked_3» yes no
  let valid := «open_$block_specialize_checked_1» gate
  let invalid := «open_$block_specialize_checked_2» gate
  «open_specialize_checked» («open_$block_specialize_checked_0» read valid invalid)
    a codes lookup propose

theorem entry_equation (read : Array UInt64 → Bool × Array TypeRow) (apply : CheckedApply) :
    checkedEntry a codes lookup propose read apply =
      let t := read codes
      let out := if t.1 && «Arena::len» a.effect_decls != 0 then
        apply a t.2 (lookup a.names) propose else (false, a)
      ((out.1, t.2), out.2) := by
  unfold checkedEntry
  cases h : read codes with
  | mk ok rows =>
    simp only [«open_specialize_checked», «open_$block_specialize_checked_0», h]
    cases ok
    · rfl
    · simp only [«open_$block_specialize_checked_1», «open_$block_specialize_checked_3»,
        Bool.true_and]
      cases «Arena::len» a.effect_decls != 0 <;> rfl

theorem entry_fuel (n : Nat) :
    «specialize_checked$fuel» (m := Option) (n+1) a codes lookup propose =
      (do
        let t ← «checked_type_rows$fuel» (m := Option) n codes
        if t.1 && «Arena::len» a.effect_decls != 0 then
          let out ← «specialize_operators$fuel» (m := Option) n a t.2 (lookup a.names) propose
          pure ((out.1, t.2), out.2)
        else pure ((false, t.2), a)) := by
  simp only [«specialize_checked$fuel»]
  cases «checked_type_rows$fuel» (m := Option) n codes with
  | none => rfl
  | some t =>
    rcases t with ⟨ok, rows⟩
    simp only [Option.bind_eq_bind, Option.bind]
    split
    · cases «specialize_operators$fuel» (m := Option) n a rows (lookup a.names) propose <;> rfl
    · rfl

theorem entry_rejected (n : Nat) (rows : Array TypeRow)
    (invalid : «checked_type_rows$fuel» (m := Option) n codes = some (false, rows)) :
    «specialize_checked$fuel» (m := Option) (n+1) a codes lookup propose =
      some ((false, rows), a) := by
  rw [entry_fuel, invalid]
  rfl

theorem entry_changed (size : codes.size < 2^64) (n : Nat) (rows : Array TypeRow) (after : Ast) :
    «specialize_checked$fuel» (m := Option) (n+1) a codes lookup propose =
        some ((true, rows), after) ↔
      (codes.size + 4 ≤ n ∧ Prefix codes rows ∧ codes.size = rows.size * 3) ∧
      «Arena::len» a.effect_decls ≠ 0 ∧
      «specialize_operators$fuel» (m := Option) n a rows (lookup a.names) propose =
        some (true, after) := by
  rw [entry_fuel, ← checked_rows_iff codes size]
  cases «checked_type_rows$fuel» (m := Option) n codes with
  | none => simp
  | some t =>
    rcases t with ⟨ok, table⟩
    cases ok
    · simp
    · by_cases nonempty : «Arena::len» a.effect_decls = 0
      · simp [nonempty]
      simp [nonempty]
      constructor
      · intro found
        cases h : «specialize_operators$fuel» (m := Option) n a table (lookup a.names) propose with
        | none => simp [h] at found
        | some pair =>
          rcases pair with ⟨changed, result⟩
          simp [h] at found
          obtain ⟨⟨rfl, rfl⟩, rfl⟩ := found
          exact ⟨rfl, h⟩
      · rintro ⟨rfl, run⟩
        rw [run]
        rfl

/-- The open entry and fuel program agree on every completed table read
and exactly the specialization it invokes. No result is required from
the specialization when the executable takes the false branch. -/
theorem entry_agrees (n : Nat) (read : Array UInt64 → Bool × Array TypeRow) (apply : CheckedApply)
    (table : «checked_type_rows$fuel» (m := Option) n codes = some (read codes))
    (run : (read codes).1 = true → «Arena::len» a.effect_decls ≠ 0 →
      «specialize_operators$fuel» (m := Option) n a (read codes).2 (lookup a.names) propose =
        some (apply a (read codes).2 (lookup a.names) propose)) :
    «specialize_checked$fuel» (m := Option) (n+1) a codes lookup propose =
      some (checkedEntry a codes lookup propose read apply) := by
  rw [entry_fuel, entry_equation, table]
  by_cases ok : (read codes).1 = true
  · by_cases zero : «Arena::len» a.effect_decls = 0
    · simp [zero]
    · simp [ok, zero, run ok zero]
  · simp [ok]

theorem entry_linked (size : codes.size < 2^64) (fit : a.m_items.size < 2^64) (width : FitsAst a)
    (n : Nat) (rows : Array TypeRow) (after : Ast)
    (changed : «specialize_checked$fuel» (m := Option) (n+5) a codes lookup propose =
      some ((true, rows), after)) :
    Prefix codes rows ∧ codes.size = rows.size * 3 ∧
    ∃ le add, lookup a.names = some (le, add) ∧
      let p := operatorPass rows propose le add
      ∃ xs, (∀ j b, (j, b) ∈ xs ↔ Eligible (p.read a) j b) ∧
        Executed p a.m_items.size.toUInt64 0 xs a false (true, after) ∧
        ∀ pre post j body, xs = pre ++ (j, body) :: post →
          let before := drive p pre a false
          (p.step before.2 body).1 = true → ∀ caller cont, LinkedAttempt p before.2 body caller cont := by
  obtain ⟨⟨_, pref, len⟩, _, run⟩ :=
    (entry_changed a codes lookup propose size (n+4) rows after).mp changed
  refine ⟨pref, len, ?_⟩
  cases found : lookup a.names with
  | none =>
    rw [found, (specialize_fuel a rows propose 0 0 n).2] at run
    simp at run
  | some pair =>
    rcases pair with ⟨le, add⟩
    rw [found] at run
    obtain ⟨xs, _, _, all, go⟩ := specialization_execution a rows propose le add fit width
    obtain ⟨_, trace, each⟩ := go n (true, after) run
    exact ⟨le, add, rfl, xs, all, trace, fun pre post j body split => (each pre post j body split).2.2⟩

end Vesper.ArenaCorrespondence
