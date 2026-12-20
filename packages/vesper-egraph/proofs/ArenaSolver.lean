namespace Vesper.ArenaCorrespondence

theorem pending_pop (pending : Array UInt32) (fits : pending.size < 2^64) :
    pop_pending pending = (pending.back?, pending.pop) := by
  by_cases empty : pending.size = 0
  · rw [Array.size_eq_zero_iff.mp empty]
    rfl
  have fits' : pending.size.toUInt64.toNat = pending.size := by
    simp [Nat.toUInt64, Nat.mod_eq_of_lt fits]
  have nz : pending.size.toUInt64 ≠ 0 := by
    rw [Ne, ← UInt64.toNat_inj, fits', UInt64.toNat_zero]
    exact empty
  have last : (pending.size.toUInt64 - 1).toNat = pending.size - 1 := by
    rw [UInt64.toNat_sub_of_le _ _ (UInt64.le_iff_toNat_le.mpr (by rw [fits', UInt64.toNat_one]; omega)),
      fits', UInt64.toNat_one]
  simp only [pop_pending, «$block_pop_pending_0», Id.run, pure, beq_iff_eq, nz, ↓reduceIte,
    «$block_pop_pending_2», «$block_pop_pending_3», last, Array.back?_eq_getElem?,
    Array.extract_eq_pop (as := pending) rfl]

theorem key_unpack (high low : UInt32) :
    (key_pair high low >>> 32).toUInt32 = high ∧ (key_pair high low).toUInt32 = low := by
  have wide (x : UInt32) : UInt64.ofInt (Int.ofNat x.toNat) = x.toUInt64 :=
    UInt64.toNat_inj.mp ((index_widen x).trans (by simp))
  change (((UInt64.ofInt (Int.ofNat high.toNat) <<< 32) |||
    UInt64.ofInt (Int.ofNat low.toNat)) >>> 32).toUInt32 = high ∧
    ((UInt64.ofInt (Int.ofNat high.toNat) <<< 32) ||| UInt64.ofInt (Int.ofNat low.toNat)).toUInt32 = low
  rw [wide, wide]
  constructor <;> rw [← UInt32.toBitVec_inj] <;>
    apply BitVec.eq_of_getLsbD_eq <;> intro i h <;> simp [h]
  simp [show 32 + i < 64 by omega, show ¬ 32 + i < 32 by omega, show i < 64 by omega]

/- One call to the emitted graph builder at the supplied depth per edge.
   An outer none is exhausted fuel. An inner none records a completed search
   with no plan. Preserve both outcomes all the way through the decoder. -/
namespace PlanOpcode
def cursor : UInt32 := 2
def limit : UInt32 := 3
def perform : UInt32 := 4
def resume : UInt32 := 5
end PlanOpcode

def solverArity : Array UInt8 := #[0, 1, 1, 1, 1, 1, 0, 1, 2]

theorem solver_arity : arena_arity = solverArity := by rfl

def graphWord (x : UInt64) : Int64 := Int64.ofInt (Int.ofNat x.toNat)

/-- Only the fields in each callee's write set return to the caller. -/
def afterUnion (graph state : EGraph) : EGraph :=
  { graph with
    cell_next := state.cell_next, classes := state.classes,
    clean := state.clean, holds_leaf := state.holds_leaf, parent := state.parent,
    parent_head := state.parent_head, parent_len := state.parent_len,
    parent_tail := state.parent_tail, pending := state.pending, cell_parent := state.cell_parent }

def afterSelection (plan state : Extracted) : Extracted :=
  { plan with
    expr_child0 := state.expr_child0, expr_child1 := state.expr_child1,
    expr_data := state.expr_data, expr_op := state.expr_op, best_node := state.best_node }

noncomputable def graphSearch (n : Nat) (r : ArenaRequest) (b : ArenaBump) :
    Option (Option Extracted) := do
  let graph ← «egraph_new$fuel» n solverArity
  let (cap, graph) ← «EGraph::add$fuel» n graph PlanOpcode.capability (graphWord r.handler) 0 0
  let (state, graph) ← «EGraph::add$fuel» n graph PlanOpcode.state (graphWord r.token) cap 0
  let (cursor, graph) ← «EGraph::add$fuel» n graph PlanOpcode.cursor (graphWord r.cursor) state 0
  let (limit, graph) ← «EGraph::add$fuel» n graph PlanOpcode.limit (graphWord r.limit) cursor 0
  let (call, graph) ← «EGraph::add$fuel» n graph PlanOpcode.perform (graphWord r.bytes) limit 0
  let (source, graph) ← «EGraph::add$fuel» n graph PlanOpcode.resume (graphWord r.alignment) call 0
  let (work, graph) ← «EGraph::add$fuel» n graph PlanOpcode.work (graphWord b.work) 0 0
  let (result, graph) ← «EGraph::add$fuel» n graph PlanOpcode.address (graphWord b.address) work 0
  let (direct, graph) ← «EGraph::add$fuel» n graph PlanOpcode.bump (graphWord b.next) state result
  let (_, merged) ← «EGraph::union$fuel» n graph source direct
  let graph := afterUnion graph merged
  let (_, graph) ← «EGraph::rebuild$fuel» n graph
  let plan ← «extractor$fuel» n graph
  let (found, chosen) ← «Extracted::find_best$fuel» n plan graph source
  if !found then pure none else pure (some (afterSelection plan chosen))

theorem solver_operands (n : Nat) (r : ArenaRequest) (b : ArenaBump) :
    «search_arena$fuel» (m := Option) (n+4) r b = graphSearch (n+2) r b := by
  unfold graphSearch
  rw [← solver_arity]
  change «$block_search_arena_0$fuel» (m := Option) (n+3) b r = _
  simp only [«$block_search_arena_0$fuel», «$block_search_arena_1$fuel»,
    «$block_search_arena_2$fuel», «$block_search_arena_3$fuel», graphWord,
    afterUnion, afterSelection, PlanOpcode.capability, PlanOpcode.state,
    PlanOpcode.cursor, PlanOpcode.limit, PlanOpcode.perform, PlanOpcode.resume,
    PlanOpcode.work, PlanOpcode.address, PlanOpcode.bump]

theorem solver_binding (n : Nat) (r : ArenaRequest) :
    «production_fuse$fuel» (m := Option) (n+4) r =
      match checked_candidate r with
      | none => some none
      | some b => («search_arena$fuel» (m := Option) n r b).map (checked_proposal r) := by
  simp only [«production_fuse$fuel», «$block_production_fuse_0$fuel»]
  cases checked_candidate r with
  | none => rfl
  | some b =>
    simp only [«$block_production_fuse_2$fuel», «$block_production_fuse_1$fuel»]
    cases «search_arena$fuel» (m := Option) n r b <;> rfl

theorem solver_dispatch (n : Nat) (r : ArenaRequest) (plans : ArenaPlans) :
    «production_proposal$fuel» (m := Option) (n+1) plans r =
      match plans with
      | .Search => «production_fuse$fuel» (m := Option) n r
      | .Supplied value => some value := by
  simp only [«production_proposal$fuel»]
  cases plans with
  | Supplied => rfl
  | Search => cases «production_fuse$fuel» (m := Option) n r <;> rfl

/-- Actual outcomes include exhaustion, rejection and a decoded plan. -/
theorem solver_outcome (n : Nat) (r : ArenaRequest) :
    «production_proposal$fuel» (m := Option) (n+9) .Search r =
      if check_arena_bump r (arena_candidate r) then
        (graphSearch (n+2) r (arena_candidate r)).map (fun plan => plan.bind (readPlan r))
      else some none := by
  rw [solver_dispatch (n+8)]
  change «production_fuse$fuel» (m := Option) (n+8) r = _
  rw [solver_binding (n+4), candidate_guard]
  cases check_arena_bump r (arena_candidate r)
  · rfl
  · simp only [↓reduceIte, solver_operands]
    exact congrArg (fun f => Option.map f _) (funext (plan_result r))

/-- Project only for success witnesses. Use solver_outcome for the
distinction between exhaustion and an explicit rejection. -/
noncomputable def emittedSearch (n : Nat) (r : ArenaRequest) (b : ArenaBump) : Option Extracted :=
  («search_arena$fuel» (m := Option) n r b).join

theorem bound_proposal (n : Nat) (r : ArenaRequest) (result : ArenaBump) :
    proposal .Search r (emittedSearch n) = some result ↔
      «production_proposal$fuel» (m := Option) (n+5) .Search r = some (some result) := by
  rw [solver_dispatch (n+4)]
  change fuse_tail_arena r (emittedSearch n) = some result ↔
    «production_fuse$fuel» (m := Option) (n+4) r = some (some result)
  rw [solver_binding]
  simp only [fuse_tail_arena, «$block_fuse_tail_arena_0», Id.run, pure]
  cases checked_candidate r with
  | none => simp
  | some b =>
    simp only [«$block_fuse_tail_arena_2», «$block_fuse_tail_arena_1», emittedSearch, Id.run, pure]
    cases «search_arena$fuel» (m := Option) n r b with
    | none => exact iff_of_false (by exact fun h => nomatch h) (by simp)
    | some plan => simp

theorem emitted_result (n : Nat) (r : ArenaRequest) (b : ArenaBump) (plan : Extracted) :
    emittedSearch (n+4) r b = some plan ↔ graphSearch (n+2) r b = some (some plan) := by
  unfold emittedSearch
  rw [solver_operands]
  cases graphSearch (n+2) r b <;> simp

open _root_.Lookup.Vesper.InternerProof

/-- Every successful visit uses the actual lookup and graph solver with
the very request read from the current AST, even after earlier writes. -/
theorem solver_history (a : Ast) {capacity : UInt64} {initial : Lookup.Vesper.Interner}
    {history : List String} (start : Initializes capacity initial)
    (added : Added initial history (lookupTable a.names))
    (base : Base) (codes : Array UInt64) (depth : Nat)
    (size : codes.size < 2^64) (fit : a.m_items.size < 2^64) (width : FitsAst a) :
    ∃ limit, ∀ d ≥ limit, ∀ n rows after,
      «specialize_tail_arenas$fuel» (m := Option) (n+6) a codes (lookupFrom base d)
        (emittedSearch (depth+4)) = some ((true, rows), after) →
      Prefix codes rows ∧ codes.size = rows.size * 3 ∧
      "<=" ∈ history ∧ "+%" ∈ history ∧
      let le := (history.eraseDups.idxOf "<=").toUInt32
      let add := (history.eraseDups.idxOf "+%").toUInt32
      let p := operatorPass rows (fun r => proposal .Search r (emittedSearch (depth+4))) le add
      ∃ xs, (∀ j b, (j, b) ∈ xs ↔ Eligible (p.read a) j b) ∧
        Executed p a.m_items.size.toUInt64 0 xs a false (true, after) ∧
        after.names = a.names ∧
        ∀ pre post j body, xs = pre ++ (j, body) :: post →
          let before := drive p pre a false
          before.2.names = a.names ∧
          _root_.Lookup.Vesper.«arena_operator_ids$fuel» d (lookupTable before.2.names) =
            some (some (le, add)) ∧
          ((p.step before.2 body).1 = true → ∀ caller cont,
            LinkedAttempt p before.2 body caller cont ∧
            ∃ id r b plan, tail_at before.2.exprs.items before.2.lists.items p.syn body = some id ∧
              interner_request before.2 p.k rows p.syn p.keys id = some r ∧
              graphSearch (depth+2) r (arena_candidate r) = some (some plan) ∧
              «production_proposal$fuel» (m := Option) (depth+9) .Search r = some (some b) ∧
              readPlan r plan = some b) := by
  obtain ⟨limit, run⟩ := history_plans a start added base codes (emittedSearch (depth+4)) size fit width
  refine ⟨limit, ?_⟩
  intro d ge n rows after changed
  obtain ⟨pref, len, le, add, xs, all, trace, names, each⟩ := run d ge n rows after changed
  refine ⟨pref, len, le, add, xs, all, trace, names, ?_⟩
  intro pre post j body split before
  obtain ⟨same, lookup, visit⟩ := each pre post j body split
  refine ⟨same, lookup, ?_⟩
  intro hit caller cont
  have linked := (visit hit caller cont).1
  refine ⟨linked, ?_⟩
  obtain ⟨id, r, b, tail, request, chosen, _⟩ := linked
  have result := (bound_proposal (depth+4) r b).mp chosen
  obtain ⟨_, _, plan, found, decoded⟩ :=
    (proposal_accepted r (emittedSearch (depth+4)) b).mp chosen
  exact ⟨id, r, b, plan, tail, request, (emitted_result depth _ _ _).mp found, result, decoded⟩

end Vesper.ArenaCorrespondence
