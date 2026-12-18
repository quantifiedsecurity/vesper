namespace Vesper.ArenaCorrespondence
open HandlerGrades

abbrev PlanSearch := ArenaRequest → ArenaBump → Option Extracted

def readPlan (r : ArenaRequest) (p : Extracted) :=
  decode_arena r p.expr_op p.expr_data p.expr_child0 p.expr_child1

theorem candidate_guard (r : ArenaRequest) :
    checked_candidate r =
      if check_arena_bump r (arena_candidate r) then some (arena_candidate r) else none := by
  have fixed : ArenaBump.mk r.handler r.token (arena_candidate r).address
      (arena_candidate r).next (arena_candidate r).work = arena_candidate r := by
    simp [arena_candidate, Id.run, pure] <;> repeat' first | rfl | split
  simp only [checked_candidate, «$block_checked_candidate_0», Id.run, pure, dispatch_exact]
  by_cases yes : check_arena_bump r (arena_candidate r) = true
  · simp only [«$block_checked_candidate_2», «$block_checked_candidate_1»,
        «$block_checked_candidate_6», «$block_checked_candidate_7», Id.run, pure, fixed, yes,
        Bool.not_true, Bool.false_eq_true, ↓reduceIte]
  · rw [ite_eq_right yes, ite_eq_right yes]

theorem plan_result (r : ArenaRequest) (result : Option Extracted) :
    checked_proposal r result = result.bind (readPlan r) := by
  cases result <;> rfl

theorem proposal_source (r : ArenaRequest) (search : PlanSearch) (supplied : Option ArenaBump) :
    proposal .Search r search = fuse_tail_arena r search ∧
    proposal (.Supplied supplied) r search = supplied := by
  constructor <;> rfl

theorem proposal_exact (r : ArenaRequest) (search : PlanSearch) :
    proposal .Search r search =
      if check_arena_bump r (arena_candidate r) then
        (search r (arena_candidate r)).bind (readPlan r)
      else none := by
  rw [(proposal_source r search none).1]
  simp only [fuse_tail_arena, «$block_fuse_tail_arena_0», Id.run, pure, candidate_guard]
  cases check_arena_bump r (arena_candidate r)
  · rfl
  · exact plan_result r (search r (arena_candidate r))

theorem proposal_accepted (r : ArenaRequest) (search : PlanSearch) (b : ArenaBump) :
    proposal .Search r search = some b ↔
      r.alignment ≠ 0 ∧ r.cursor.toNat + padding r.cursor.toNat r.alignment.toNat +
        r.bytes.toNat ≤ r.limit.toNat ∧
      ∃ p, search r (arena_candidate r) = some p ∧ readPlan r p = some b := by
  rw [proposal_exact]
  by_cases valid : check_arena_bump r (arena_candidate r) = true
  · obtain ⟨ha, bound⟩ := (candidate_exact r).mp valid
    rw [ite_eq_left valid]
    cases search r (arena_candidate r) <;> simp [ha, bound]
  · rw [ite_eq_right valid]
    have bad := mt (candidate_exact r).mpr valid
    simp only [reduceCtorEq]
    exact iff_of_false id (fun h => bad ⟨h.1, h.2.1⟩)

theorem proposal_linked (r : ArenaRequest) (search : PlanSearch) (b : ArenaBump)
    (ok : proposal .Search r search = some b) (caller : Caller) (k : Nat → Program) :
    callLinked r.cursor r.bytes r.limit r.alignment caller =
      some (some (b.address, b.next, b.work)) ∧
    b.address.toNat % r.alignment.toNat = 0 ∧
    b.work.toNat = b.next.toNat - r.cursor.toNat ∧
    extract (arena r.limit.toNat) (dispatch r k) (finish (arena r.limit.toNat)) r.cursor.toNat =
      execute r b k := by
  obtain ⟨_, _, p, _, decoded⟩ := (proposal_accepted ..).mp ok
  exact decoded_linked r p.expr_op p.expr_data p.expr_child0 p.expr_child1 b decoded caller k

open TableEquations

variable (a : Ast) (codes : Array UInt64) (lookup : OperatorLookup) (search : PlanSearch)

abbrev Specializer := Ast → Array UInt64 → OperatorLookup → Proposal → (Bool × Array TypeRow) × Ast

theorem plans_call (apply : Specializer) :
    let callback := «open_$lambda_specialize_tail_arenas_3» «open_$block_$lambda_specialize_tail_arenas_3_0»
    «open_specialize_tail_arenas» («open_$block_specialize_tail_arenas_0» apply callback) a codes lookup search =
      apply a codes lookup (fun r => proposal .Search r search) := by
  rfl

theorem plans_fuel (n : Nat) :
    «specialize_tail_arenas$fuel» (m := Option) (n+1) a codes lookup search =
      «specialize_checked$fuel» (m := Option) n a codes lookup (fun r => proposal .Search r search) := by
  simp only [«specialize_tail_arenas$fuel», Id.run, pure]
  cases «specialize_checked$fuel» (m := Option) n a codes lookup (fun r => proposal .Search r search)
    <;> rfl

theorem plans_linked (size : codes.size < 2^64) (fit : a.m_items.size < 2^64) (width : FitsAst a)
    (n : Nat) (rows : Array TypeRow) (after : Ast)
    (changed : «specialize_tail_arenas$fuel» (m := Option) (n+6) a codes lookup search =
      some ((true, rows), after)) :
    Prefix codes rows ∧ codes.size = rows.size * 3 ∧
    ∃ le add, lookup a.names = some (le, add) ∧
      let p := operatorPass rows (fun r => proposal .Search r search) le add
      ∃ xs, (∀ j b, (j, b) ∈ xs ↔ Eligible (p.read a) j b) ∧
        Executed p a.m_items.size.toUInt64 0 xs a false (true, after) ∧
        ∀ pre post j body, xs = pre ++ (j, body) :: post →
          let before := drive p pre a false
          (p.step before.2 body).1 = true → ∀ caller cont,
          LinkedAttempt p before.2 body caller cont ∧
          ∃ id r b plan, tail_at before.2.exprs.items before.2.lists.items p.syn body = some id ∧
            interner_request before.2 p.k rows p.syn p.keys id = some r ∧
            search r (arena_candidate r) = some plan ∧ readPlan r plan = some b ∧
            callLinked r.cursor r.bytes r.limit r.alignment caller =
              some (some (b.address, b.next, b.work)) ∧
            b.address.toNat % r.alignment.toNat = 0 ∧
            b.work.toNat = b.next.toNat - r.cursor.toNat ∧
            extract (arena r.limit.toNat) (dispatch r cont) (finish (arena r.limit.toNat)) r.cursor.toNat =
              execute r b cont := by
  rw [plans_fuel a codes lookup search (n+5)] at changed
  obtain ⟨pref, len, le, add, ids, xs, all, trace, visits⟩ :=
    entry_linked a codes lookup _ size fit width n rows after changed
  refine ⟨pref, len, le, add, ids, xs, all, trace, ?_⟩
  intro pre post j body split before hit caller cont
  have done := visits pre post j body split hit caller cont
  refine ⟨done, ?_⟩
  obtain ⟨id, r, b, tail, request, chosen, _⟩ := done
  obtain ⟨_, _, plan, found, decoded⟩ := (proposal_accepted r search b).mp chosen
  exact ⟨id, r, b, plan, tail, request, found, decoded, proposal_linked r search b chosen caller cont⟩

end Vesper.ArenaCorrespondence
