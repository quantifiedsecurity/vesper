namespace Vesper.ArenaCorrespondence
open TableEquations

abbrev Proposal := ArenaRequest → Option ArenaBump
abbrev Traverse := Ast → MatchKinds → Array TypeRow → ArenaSyntax → ArenaTags → UInt8 →
    Proposal → Bool × Ast

variable (a : Ast) (rows : Array TypeRow) (propose : Proposal) (le add : UInt32)

def operatorPass : Pass where
  tag := 2
  k := ⟨1, 10, 1, 4294967295⟩
  propose := propose
  syn := ⟨4294967295, 5, 6, 7, 3, 1⟩
  keys := ⟨16, 2, 13, 11, 2, le, add⟩
  rows := rows

noncomputable def openSpecialization (call : Traverse) (ids : Option (UInt32 × UInt32)) :=
  let hit := «open_$block_specialize_operators_3» («open_$block_specialize_operators_1» call)
  «open_specialize_operators»
    («open_$block_specialize_operators_0» «open_$block_specialize_operators_2» hit)
    a rows ids propose

theorem tag_ids :
    tag_operators (some (le, add)) = some ⟨16, 2, 13, 11, 2, le, add⟩ ∧
    tag_operators Option.none = Option.none := by
  constructor <;> rfl

theorem syntax_ids :
    arena_syntax = ⟨4294967295, 5, 6, 7, 3, 1⟩ ∧
    match_kinds arena_syntax = ⟨1, 10, 1, 4294967295⟩ := by
  constructor <;> rfl

theorem specialize_call (call : Traverse) :
    let p := operatorPass rows propose le add
    openSpecialization a rows propose call (some (le, add)) =
      call a p.k rows p.syn p.keys p.tag propose ∧
    openSpecialization a rows propose call Option.none = (false, a) := by
  constructor <;> rfl

theorem specialize_fuel (n : Nat) :
    let p := operatorPass rows propose le add
    «specialize_operators$fuel» (m := Option) (n+4) a rows (some (le, add)) propose =
      «rewrite_module$fuel» (m := Option) n a p.k rows p.syn p.keys p.tag propose ∧
    «specialize_operators$fuel» (m := Option) (n+4) a rows Option.none propose = some (false, a) := by
  constructor
  · simp only [«specialize_operators$fuel», «$block_specialize_operators_0$fuel»,
      «$block_specialize_operators_3$fuel», «$block_specialize_operators_1$fuel»,
      (tag_ids le add).1, operatorPass]
    rw [syntax_ids.2, syntax_ids.1]
    cases «rewrite_module$fuel» (m := Option) n a ⟨1, 10, 1, 4294967295⟩ rows
        ⟨4294967295, 5, 6, 7, 3, 1⟩ ⟨16, 2, 13, 11, 2, le, add⟩ 2 propose <;> rfl
  · rfl

theorem specialization_execution (fit : a.m_items.size < 2^64) (width : FitsAst a) :
    let p := operatorPass rows propose le add
    ∃ xs need, xs.Pairwise (fun x y : RowVisit => x.1 < y.1) ∧
      (∀ j b, (j, b) ∈ xs ↔ Eligible (p.read a) j b) ∧
      ∀ n answer, «specialize_operators$fuel» (m := Option) (n+4) a rows (some (le, add)) propose =
        some answer →
          need ≤ n ∧ Executed p a.m_items.size.toUInt64 0 xs a false answer ∧
          ∀ pre post j body, xs = pre ++ (j, body) :: post →
            let before := drive p pre a false
            let event := p.step before.2 body
            answer = drive p post event.2 (event.1 || before.1) ∧
            (event.1 = false → event.2 = before.2) ∧
            (event.1 = true → ∀ caller cont, LinkedAttempt p before.2 body caller cont) := by
  obtain ⟨xs, need, order, all, go⟩ :=
    module_linked (operatorPass rows propose le add) a fit width (by change (16 : UInt8) ≠ 0; decide)
  refine ⟨xs, need, order, all, ?_⟩
  intro n answer found
  rw [(specialize_fuel a rows propose le add n).1] at found
  exact go n answer found

theorem operator_selection (ready : ReadyLookup a.names) (n : Nat) :
    ∃ ids, OperatorIds a.names ids ∧
    ((∀ le add, arena_operators a.names.starts a.names.text.toUTF8.data
        («Interner::len» a.names) le add = false) →
      ids = Option.none ∧
      «specialize_operators$fuel» (m := Option) (n+4) a rows ids propose = some (false, a) ∧
      ∀ k syn keys id, interner_request a k rows syn keys id = Option.none) ∧
    (∀ k syn keys id r, interner_request a k rows syn keys id = some r →
      ids = some (keys.le, keys.add) ∧
      let p := operatorPass rows propose keys.le keys.add
      «specialize_operators$fuel» (m := Option) (n+4) a rows ids propose =
        «rewrite_module$fuel» (m := Option) n a p.k rows p.syn p.keys p.tag propose) := by
  obtain ⟨ids, result⟩ := operator_ids_total a.names ready
  have unique {other} (run : OperatorIds a.names other) : ids = other :=
    _root_.Lookup.Vesper.InternerProof.settles_unique _ (result emptyBase).1 (run emptyBase).1
  have selected (k syn keys id r) (ok : interner_request a k rows syn keys id = some r) :
      ids = some (keys.le, keys.add) :=
    unique (selected_operator_ids a k rows syn keys id r ready ok)
  refine ⟨ids, result, ?_, ?_⟩
  · intro missing
    have miss := unique ((operator_ids_missing _ ready).mpr missing)
    refine ⟨miss, miss.symm ▸ (specialize_fuel a rows propose 0 0 n).2, ?_⟩
    intro k syn keys id
    cases ok : interner_request a k rows syn keys id with
    | none => rfl
    | some r =>
      have found := selected _ _ _ _ _ ok
      rw [miss] at found
      contradiction
  · intro k syn keys id r ok
    have found := selected _ _ _ _ _ ok
    refine ⟨found, ?_⟩
    rw [found]
    exact (specialize_fuel a rows propose keys.le keys.add n).1

end Vesper.ArenaCorrespondence
