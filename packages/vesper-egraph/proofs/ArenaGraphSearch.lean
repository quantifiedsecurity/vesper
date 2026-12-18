namespace Vesper.ArenaCorrespondence

theorem graph_bits (x : UInt64) : UInt64.ofInt (graphWord x).toInt = x := by
  change storedBits (graphWord x) = _
  rw [signed_bits]
  apply UInt64.toNat_inj.mp
  change x.toNat % 2^64 = x.toNat
  exact Nat.mod_eq_of_lt x.toNat_lt

section DecodeBits
attribute [local cbv_opaque] graphWord UInt64.ofInt Int64.toInt

theorem plan_decoded (r : ArenaRequest) (b : ArenaBump) (valid : Valid r b) :
    readPlan r (chosenPlan r b) = some b := by
  apply (decode_exact _ _ _ _ _ _).mpr
  refine ⟨by change (5 : UInt64) ≠ 0; decide, rfl, rfl, rfl, ?_, valid⟩
  simp only [PlanMatches, term_exact]
  refine ⟨by cbv, by cbv, by cbv, by cbv, by cbv, by cbv, by cbv, by cbv, by cbv, ?_⟩
  cbv
  simp only [graph_bits, ← valid.2.1, ← valid.2.2.1]

end DecodeBits

theorem finish_search (n : Nat) (r : ArenaRequest) (b : ArenaBump) (g h : EGraph)
    (start : buildArena n r b = some (5, g))
    (rebuild : «EGraph::rebuild$fuel» (m := Option) n g = some (0, h))
    (costs : «extractor$fuel» (m := Option) n h = some chosenCosts)
    (plan : «Extracted::find_best$fuel» (m := Option) n chosenCosts h 5 = some (true, chosenPlan r b)) :
    graphSearch n r b = some (some (chosenPlan r b)) := by
  rw [search_stages]
  simp only [start, Option.bind_eq_bind, Option.bind_some, rebuild, costs, plan]
  rfl

section GraphSearch
graph_recursion_budget

theorem search_complete (n : Nat) (r : ArenaRequest) (b : ArenaBump) :
    graphSearch (n+searchDepth) r b = some (some (chosenPlan r b)) := by
  obtain ⟨slots, built, start⟩ := build_arena_at (n+searchDepth) r b (by unfold probeBudget memoSize searchDepth; omega)
    (arena_new n) (union_plan n r b)
  exact finish_search _ _ _ _ _ start (rebuild_plan n r b slots built)
    (selected_costs n _ r b) (selected_plan n _ r b)

theorem search_generated (n : Nat) (r : ArenaRequest) (b : ArenaBump) :
    «search_arena$fuel» (m := Option) (n+searchDepth+2) r b = some (some (chosenPlan r b)) :=
  (solver_operands (n+(searchDepth-2)) r b).trans (search_complete n r b)

theorem proposal_complete (n : Nat) (r : ArenaRequest) :
    «production_proposal$fuel» (m := Option) (n+searchDepth+7) .Search r = some (checked_candidate r) := by
  refine (solver_outcome (n+(searchDepth-2)) r).trans ?_
  rw [candidate_guard]
  split
  · rename_i accepted
    change (graphSearch (n+searchDepth) r (arena_candidate r)).map _ = _
    rw [search_complete n]
    exact congrArg some (plan_decoded r _ ((check_exact r _).mp accepted))
  · rfl

end GraphSearch
end Vesper.ArenaCorrespondence
