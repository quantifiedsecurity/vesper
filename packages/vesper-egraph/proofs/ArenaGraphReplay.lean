namespace Vesper.ArenaCorrespondence

/-- Headroom for find_mut and a redundant union. -/
def replayHeadroom : Nat := 32

structure ReplayReady (g : EGraph) (k : GraphKey) (arity : UInt8) (prev : EGraph) : Prop where
  pushed : prev = pushedGraph g k
  pop : pop_pending (g.pending.push k.op) = (some k.op, g.pending)
  op : «EGraph::raw_op» g k.op = k.op
  kind : «EGraph::arity_of» g k.op = arity
  left : ∀ n, if arity ≥ 1 then
      «EGraph::find_mut$fuel» (m := Option) (n+replayHeadroom+7) g («EGraph::raw_child» g k.op 0) = some (k.left, g)
      else k.left = 0
  right : ∀ n, if arity ≥ 2 then
      «EGraph::find_mut$fuel» (m := Option) (n+replayHeadroom+5) g («EGraph::raw_child» g k.op 1) = some (k.right, g)
      else k.right = 0
  data : «EGraph::raw_data» g k.op = k.data
  valid : k.op ≠ noNode
  dense : DenseMemo g
  indexed : g.memo_hash[k.op.toNat]? = some k.hash
  stored : StoredKey g k (k.op+1)
  id : g.memo_id[k.op.toNat]? = some k.op
  same : ∀ n, «EGraph::union$fuel» (m := Option) (n+replayHeadroom+3) g k.op k.op = some (false, g)

theorem process_step {g prev : EGraph} {k : GraphKey} {arity : UInt8} (n : Nat)
    (enough : n ≥ probeBudget) (built : MemoBuilt g) (ready : ReplayReady g k arity prev) :
    pendingLoop prev (n+11) = pendingLoop g n := by
  obtain ⟨m, rfl⟩ : ∃ m, n = m+replayHeadroom := ⟨n-replayHeadroom, by unfold probeBudget memoSize at enough; unfold replayHeadroom; omega⟩
  have memo := memo_replay g k (m+replayHeadroom+4) (by omega) built ready.dense ready.valid ready.indexed ready.stored ready.id
  rw [ready.pushed, process_head g k (m+replayHeadroom+9) ready.pop,
      process_left g k arity (m+replayHeadroom+7) ready.op ready.kind (ready.left m),
      process_right g k arity (m+replayHeadroom+5) (ready.right m),
      process_tail g k (m+replayHeadroom) ready.data ready.valid memo (ready.same m)]

section GraphReplay
graph_recursion_budget
attribute [local cbv_opaque] GraphKey.hash graphWord
attribute [local cbv_eval] eval_bump

section ReplayAndExtract
graph_reduction_budget

theorem replay_capability (r : ArenaRequest) (b : ArenaBump) (slots : Array UInt32) :
    ReplayReady (pendingGraph r b slots 0) (keyCapability r) 0 (pendingGraph r b slots 1) := by
  constructor <;> intros <;> cbv

theorem replay_state (r : ArenaRequest) (b : ArenaBump) (slots : Array UInt32) :
    ReplayReady (pendingGraph r b slots 1) (keyState r) 1 (pendingGraph r b slots 2) := by
  constructor <;> intros <;> cbv

theorem replay_cursor (r : ArenaRequest) (b : ArenaBump) (slots : Array UInt32) :
    ReplayReady (pendingGraph r b slots 2) (keyCursor r) 1 (pendingGraph r b slots 3) := by
  constructor <;> intros <;> cbv

theorem replay_limit (r : ArenaRequest) (b : ArenaBump) (slots : Array UInt32) :
    ReplayReady (pendingGraph r b slots 3) (keyLimit r) 1 (pendingGraph r b slots 4) := by
  constructor <;> intros <;> cbv

theorem replay_perform (r : ArenaRequest) (b : ArenaBump) (slots : Array UInt32) :
    ReplayReady (pendingGraph r b slots 4) (keyPerform r) 1 (pendingGraph r b slots 5) := by
  constructor <;> intros <;> cbv

theorem replay_resume (r : ArenaRequest) (b : ArenaBump) (slots : Array UInt32) :
    ReplayReady (pendingGraph r b slots 5) (keyResume r) 1 (pendingGraph r b slots 6) := by
  constructor <;> intros <;> cbv

theorem replay_work (r : ArenaRequest) (b : ArenaBump) (slots : Array UInt32) :
    ReplayReady (pendingGraph r b slots 6) (keyWork b) 0 (pendingGraph r b slots 7) := by
  constructor <;> intros <;> cbv

theorem replay_address (r : ArenaRequest) (b : ArenaBump) (slots : Array UInt32) :
    ReplayReady (pendingGraph r b slots 7) (keyAddress b) 1 (pendingGraph r b slots 8) := by
  constructor <;> intros <;> cbv

theorem replay_bump (r : ArenaRequest) (b : ArenaBump) (slots : Array UInt32) :
    ReplayReady (pendingGraph r b slots 8) (keyBump b) 2 (pendingGraph r b slots 9) := by
  constructor <;> intros <;> cbv

def solvedGraph (g : EGraph) (r : ArenaRequest) (b : ArenaBump) : EGraph :=
  { g with
    op_arity := solverArity
    orig_op := #[0,1,2,3,4,5,6,7,8]
    parent := #[0,1,2,3,4,5,6,7,5]
    class_starts := #[0,1,2,3,4,5,7,8,0]
    class_lens := #[1,1,1,1,1,2,1,1,0]
    sorted_op := #[0,1,2,3,4,5,8,6,7]
    sorted_data := #[graphWord r.handler, graphWord r.token, graphWord r.cursor, graphWord r.limit,
      graphWord r.bytes, graphWord r.alignment, graphWord b.next, graphWord b.work, graphWord b.address]
    sorted_child0 := #[0,0,1,2,3,4,1,0,6]
    sorted_child1 := #[0,0,0,0,0,0,7,0,0]
    live_roots := #[0,1,2,3,4,5,6,7] }

def infiniteCost : UInt64 := 18446744073709551615

def chosenCosts : Extracted :=
  ⟨#[1,2,3,4,5,5,1,2,infiniteCost], #[0,1,2,3,4,6,7,8,noNode], #[], #[], #[], #[]⟩

def chosenPlan (r : ArenaRequest) (b : ArenaBump) : Extracted :=
  { chosenCosts with
    expr_op := #[6,7,0,1,8]
    expr_data := #[graphWord b.work, graphWord b.address, graphWord r.handler, graphWord r.token, graphWord b.next]
    expr_child0 := #[0,0,0,2,3]
    expr_child1 := #[0,0,0,0,1] }

theorem selected_costs (n : Nat) (g : EGraph) (r : ArenaRequest) (b : ArenaBump) :
    «extractor$fuel» (m := Option) (n+searchDepth) (solvedGraph g r b) = some chosenCosts := by
  cbv

theorem selected_plan (n : Nat) (g : EGraph) (r : ArenaRequest) (b : ArenaBump) :
    «Extracted::find_best$fuel» (m := Option) (n+searchDepth) chosenCosts (solvedGraph g r b) 5 =
      some (true, chosenPlan r b) := by
  cbv

end ReplayAndExtract

/-- Rebuild, process_unions and its entry block take one layer each.
Each popped id then takes eleven blocks to reach the loop again. -/
def pendingDepth (count : Nat) := searchDepth - 3 - (9 - count) * 11

section ClassSorting
local macro "class_sorting_budget " cmd:command : command =>
  `(command| set_option maxHeartbeats 4000000 in $cmd)

class_sorting_budget
theorem classes_plan (n : Nat) (r : ArenaRequest) (b : ArenaBump) (slots : Array UInt32) :
    «EGraph::rebuild_classes$fuel» (m := Option) (n+(searchDepth-1)) (pendingGraph r b slots 0) =
      some ((), solvedGraph (pendingGraph r b slots 0) r b) := by
  cbv

end ClassSorting

theorem no_pending (n : Nat) (r : ArenaRequest) (b : ArenaBump) (slots : Array UInt32) :
    pendingLoop (pendingGraph r b slots 0) (n+pendingDepth 0) = some (0, pendingGraph r b slots 0) := by
  cbv

-- The 9 pending classes consume 11 blocks each. The remaining
-- 922 layers suffice even when every memo key has the same hash.
theorem drain_pending (n : Nat) (r : ArenaRequest) (b : ArenaBump) (slots : Array UInt32)
    (built : MemoBuilt (withMemoSlots (graphBump r b) slots)) :
    «EGraph::process_unions$fuel» (m := Option) (n+(searchDepth-1)) (pendingGraph r b slots 9) =
      some (0, pendingGraph r b slots 0) := by
  have memo (i : Nat) : MemoBuilt (pendingGraph r b slots i) := by
    unfold MemoBuilt pendingGraph
    exact built
  have room (i : Nat) : n+pendingDepth i ≥ probeBudget := by
    unfold pendingDepth probeBudget memoSize searchDepth
    omega
  change «EGraph::process_unions$fuel» (m := Option) (n+pendingDepth 9+2) _ = _
  rw [«EGraph::process_unions$fuel», «$block_EGraph::process_unions_0$fuel»]
  change pendingLoop (pendingGraph r b slots 9) (n+pendingDepth 9) = _
  calc
    _ = pendingLoop (pendingGraph r b slots 8) (n+pendingDepth 8) :=
      process_step (n+pendingDepth 8) (room _) (memo 8) (replay_bump r b slots)
    _ = pendingLoop (pendingGraph r b slots 7) (n+pendingDepth 7) :=
      process_step (n+pendingDepth 7) (room _) (memo 7) (replay_address r b slots)
    _ = pendingLoop (pendingGraph r b slots 6) (n+pendingDepth 6) :=
      process_step (n+pendingDepth 6) (room _) (memo 6) (replay_work r b slots)
    _ = pendingLoop (pendingGraph r b slots 5) (n+pendingDepth 5) :=
      process_step (n+pendingDepth 5) (room _) (memo 5) (replay_resume r b slots)
    _ = pendingLoop (pendingGraph r b slots 4) (n+pendingDepth 4) :=
      process_step (n+pendingDepth 4) (room _) (memo 4) (replay_perform r b slots)
    _ = pendingLoop (pendingGraph r b slots 3) (n+pendingDepth 3) :=
      process_step (n+pendingDepth 3) (room _) (memo 3) (replay_limit r b slots)
    _ = pendingLoop (pendingGraph r b slots 2) (n+pendingDepth 2) :=
      process_step (n+pendingDepth 2) (room _) (memo 2) (replay_cursor r b slots)
    _ = pendingLoop (pendingGraph r b slots 1) (n+pendingDepth 1) :=
      process_step (n+pendingDepth 1) (room _) (memo 1) (replay_state r b slots)
    _ = pendingLoop (pendingGraph r b slots 0) (n+pendingDepth 0) :=
      process_step (n+pendingDepth 0) (room _) (memo 0) (replay_capability r b slots)
    _ = _ := no_pending n r b slots

theorem rebuild_plan (n : Nat) (r : ArenaRequest) (b : ArenaBump) (slots : Array UInt32)
    (built : MemoBuilt (withMemoSlots (graphBump r b) slots)) :
    «EGraph::rebuild$fuel» (m := Option) (n+searchDepth) (pendingGraph r b slots 9) =
      some (0, solvedGraph { pendingGraph r b slots 0 with clean := true } r b) := by
  change «EGraph::rebuild$fuel» (m := Option) (n+(searchDepth-1)+1) _ = _
  simp only [«EGraph::rebuild$fuel», drain_pending n r b slots built,
    classes_plan n r b slots,
    Option.bind_eq_bind, Option.bind_some]
  rfl

end GraphReplay

end Vesper.ArenaCorrespondence
