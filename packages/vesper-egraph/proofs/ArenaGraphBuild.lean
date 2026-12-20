-- Shared elaboration options for the three graph proofs in this module.
local macro "graph_recursion_budget" : command => `(set_option maxRecDepth 32768)
local macro "graph_reduction_budget" : command => `(set_option maxHeartbeats 2000000)

namespace Vesper.ArenaCorrespondence

def pushParent (graph : EGraph) (child parent : UInt32) : EGraph :=
  let state := («EGraph::push_parent» graph child parent).2
  { graph with
    cell_next := state.cell_next, cell_parent := state.cell_parent,
    parent_head := state.parent_head, parent_len := state.parent_len, parent_tail := state.parent_tail }

def newClass (g : EGraph) (k : GraphKey) (arity : UInt8) : EGraph :=
  let rows := { g with
    parent := g.parent.push k.op
    orig_op := g.orig_op.push k.op
    orig_data := g.orig_data.push k.data
    orig_child0 := g.orig_child0.push k.left
    orig_child1 := g.orig_child1.push k.right
    parent_len := g.parent_len.push 0
    parent_head := g.parent_head.push noNode
    parent_tail := g.parent_tail.push noNode
    holds_leaf := g.holds_leaf.push (if arity == 0 then 1 else 0)
    class_starts := g.class_starts.push 0
    class_lens := g.class_lens.push 0 }
  let first := if arity ≥ 1 then pushParent rows k.left k.op else rows
  let second := if arity ≥ 2 then pushParent first k.right k.op else first
  { second with pending := second.pending.push k.op }

def finishClass (g : EGraph) : EGraph := { g with classes := g.classes+1, clean := false }

variable (g : EGraph) (k : GraphKey)

theorem class_call (n : Nat) (arity : UInt8)
    (kind : «EGraph::arity_of» g k.op = arity)
    (label : UInt32.ofInt (Int.ofNat g.orig_op.size.toUInt64.toNat) = k.op) :
    «EGraph::make_class$fuel» (m := Option) (n+8) g k.op k.data k.left k.right k.left k.right =
      («EGraph::memo_insert$fuel» (m := Option) n (newClass g k arity)
        k.op k.data k.left k.right k.op).bind fun out => some (k.op, finishClass out.2) := by
  simp only [«EGraph::make_class$fuel», «$block_EGraph::make_class_0$fuel», label]
  have eq : «EGraph::arity_of» { g with
      parent := g.parent.push k.op, orig_op := g.orig_op.push k.op, orig_data := g.orig_data.push k.data,
      orig_child0 := g.orig_child0.push k.left, orig_child1 := g.orig_child1.push k.right,
      parent_len := g.parent_len.push 0, parent_head := g.parent_head.push noNode,
      parent_tail := g.parent_tail.push noNode } k.op = arity := kind
  unfold noNode at eq
  rw [eq]
  by_cases leaf : arity == 0 <;> by_cases unary : arity ≥ 1 <;> by_cases binary : arity ≥ 2 <;>
    simp only [leaf, unary, binary, decide_eq_true_eq, ↓reduceIte, «$block_EGraph::make_class_1$fuel»,
      «$block_EGraph::make_class_2$fuel», «$block_EGraph::make_class_3$fuel»,
      «$block_EGraph::make_class_4$fuel», «$block_EGraph::make_class_5$fuel»,
      «$block_EGraph::make_class_6$fuel», «$block_EGraph::make_class_7$fuel»,
      «$block_EGraph::make_class_8$fuel», «$block_EGraph::make_class_9$fuel»,
      newClass, pushParent, noNode, finishClass] <;> rfl

end Vesper.ArenaCorrespondence

namespace Vesper.ArenaCorrespondence

variable (g : EGraph) (k : GraphKey) (arity : UInt8)

def CanonicalChildren (n : Nat) : Prop :=
  (if arity ≥ 1 then «EGraph::find$fuel» (m := Option) (n+13) g k.left = some k.left
    else k.left = 0) ∧
  (if arity ≥ 2 then «EGraph::find$fuel» (m := Option) (n+11) g k.right = some k.right
    else k.right = 0)

theorem add_left (n : Nat) (kind : «EGraph::arity_of» g k.op = arity)
    (first : if arity ≥ 1 then «EGraph::find$fuel» (m := Option) (n+13) g k.left = some k.left
      else k.left = 0) : «EGraph::add_uncanonical$fuel» (m := Option) (n+16) g k.op k.data k.left k.right =
      «$block_EGraph::add_uncanonical_3$fuel» (m := Option) (n+13) arity k.data k.op k.left k.right g k.left := by
    simp only [«EGraph::add_uncanonical$fuel», «$block_EGraph::add_uncanonical_0$fuel»,
      kind, decide_eq_true_eq]
    split at first
    · rename_i h
      rw [ite_eq_left h, «$block_EGraph::add_uncanonical_1$fuel», first]
      rfl
    · rename_i h
      rw [ite_eq_right h, first]
      rfl

theorem add_right (n : Nat) (second : if arity ≥ 2 then
    «EGraph::find$fuel» (m := Option) n g k.right = some k.right else k.right = 0) : «$block_EGraph::add_uncanonical_3$fuel» (m := Option) (n+2) arity k.data k.op
      k.left k.right g k.left =
      «$block_EGraph::add_uncanonical_6$fuel» (m := Option) n k.left k.data k.op k.left k.right g k.right := by
    simp only [«$block_EGraph::add_uncanonical_3$fuel», decide_eq_true_eq]
    split at second
    · rename_i h
      rw [ite_eq_left h, «$block_EGraph::add_uncanonical_4$fuel», second]
      rfl
    · rename_i h
      rw [ite_eq_right h, second]
      rfl

theorem add_call (n : Nat)
    (kind : «EGraph::arity_of» g k.op = arity)
    (children : CanonicalChildren g k arity n)
    (miss : «EGraph::memo_get$fuel» (m := Option) (n+10) g k.op k.data k.left k.right = some noNode) :
    «EGraph::add_uncanonical$fuel» (m := Option) (n+16) g k.op k.data k.left k.right =
      «EGraph::make_class$fuel» (m := Option) (n+8) g k.op k.data k.left k.right k.left k.right := by
  obtain ⟨first, second⟩ := children
  rw [add_left g k arity n kind first, add_right g k arity (n+11) second, «$block_EGraph::add_uncanonical_6$fuel», miss]
  simp only [Option.bind_eq_bind, Option.bind_some, noNode, bne_self_eq_false, Bool.false_eq_true,
    ↓reduceIte, «$block_EGraph::add_uncanonical_8$fuel», «$block_EGraph::add_uncanonical_9$fuel»]
  cases «EGraph::make_class$fuel» (m := Option) (n+8) g k.op k.data k.left k.right k.left k.right <;> rfl

end Vesper.ArenaCorrespondence

namespace Vesper.ArenaCorrespondence

def withMemoSlots (g : EGraph) (slots : Array UInt32) := { g with slots := slots }

def addedGraph (g : EGraph) (k : GraphKey) (arity : UInt8) (slots : Array UInt32) :=
  finishClass (appendMemo (newClass g k arity) k slots)

structure AddReady (g : EGraph) (k : GraphKey) (arity : UInt8) (next : EGraph) : Prop where
  before : DenseMemo g
  arity_eq : «EGraph::arity_of» g k.op = arity
  label : UInt32.ofInt (Int.ofNat g.orig_op.size.toUInt64.toNat) = k.op
  children : ∀ n, CanonicalChildren g k arity n
  fresh : k.op.toNat = g.memo_hash.size
  after : DenseMemo (newClass g k arity)
  ids : (newClass g k arity).memo_id.size = g.memo_hash.size
  space : g.memo_hash.size < memoLimit
  hashes : (newClass g k arity).memo_hash = g.memo_hash
  slots : (newClass g k arity).slots = g.slots
  outcome : ∀ table, addedGraph g k arity table = withMemoSlots next table
  canonical : ∀ n table, «EGraph::find$fuel» (m := Option) (n+16) (withMemoSlots next table) k.op = some k.op

theorem add_ready (g next : EGraph) (k : GraphKey) (arity : UInt8)
    (built : MemoBuilt g) (ready : AddReady g k arity next) :
    ∃ slots, MemoBuilt (withMemoSlots next slots) ∧
      ∀ n ≥ probeBudget+19, «EGraph::add$fuel» (m := Option) n g k.op k.data k.left k.right =
        some (k.op, withMemoSlots next slots) := by
  have same : MemoBuilt (newClass g k arity) := by
    unfold MemoBuilt
    rw [ready.hashes, ready.slots]
    exact built
  obtain ⟨slots, stored, write⟩ := memo_append (newClass g k arity) k same ready.after
    (ready.fresh.trans (congrArg Array.size ready.hashes.symm)) (ready.ids.trans (congrArg Array.size ready.hashes.symm))
    (by rw [ready.hashes]; exact ready.space)
  refine ⟨slots, ?_, ?_⟩
  · rw [← ready.outcome]
    exact stored
  intro n enough
  obtain ⟨m, rfl⟩ : ∃ m, n = m+17 := ⟨n-17, by omega⟩
  have miss := memo_miss g k (m+10) (by omega) built ready.before ready.fresh
  have add := add_call g k arity m ready.arity_eq (ready.children m) miss
  rw [class_call g k m arity ready.arity_eq ready.label, write m (by omega)] at add
  change _ = some (k.op, addedGraph g k arity slots) at add
  rw [ready.outcome] at add
  simp only [«EGraph::add$fuel», add, Option.bind_eq_bind, Option.bind_some, ready.canonical]
  rfl

end Vesper.ArenaCorrespondence

namespace Vesper.ArenaCorrespondence

section GraphBuild
graph_recursion_budget

-- Leave symbolic words and hashes as-is. Probe and insertion are proved for
-- arbitrary hash values, including complete collisions.
attribute [local cbv_opaque] GraphKey.hash graphWord

def emptyArenaGraph : EGraph :=
  { (default : EGraph) with op_arity := solverArity, slot_mask := memoMask, clean := true }

theorem arena_new (n : Nat) :
    «egraph_new$fuel» (m := Option) (n+searchDepth) solverArity =
      some (withMemoSlots emptyArenaGraph (Array.replicate memoSize 0)) := by
  cbv

-- Compute each symbolic prefix once. The subtype records the equality
-- checked by the kernel, so later reductions reuse that proof.
local macro "evaluate_graph " e:term : tactic => `(tactic| (
  have h := Eq.refl $e
  conv at h => rhs; cbv
  exact ⟨_, h⟩))

def keyCapability (r : ArenaRequest) : GraphKey := ⟨PlanOpcode.capability, graphWord r.handler, 0, 0⟩

def graphCapability (r : ArenaRequest) := addedGraph emptyArenaGraph (keyCapability r) 0 #[]

noncomputable def evaluatedCapability (r : ArenaRequest) : { g : EGraph // graphCapability r = g } := by
  evaluate_graph (graphCapability r)

@[local cbv_eval] theorem eval_capability (r : ArenaRequest) :
    graphCapability r = (evaluatedCapability r).val := (evaluatedCapability r).property

theorem ready_capability (r : ArenaRequest) (slots : Array UInt32) :
    AddReady (withMemoSlots emptyArenaGraph slots) (keyCapability r) 0 (graphCapability r) := by
  constructor <;> intros <;> cbv

def keyState (r : ArenaRequest) : GraphKey :=
  ⟨PlanOpcode.state, graphWord r.token, 0, 0⟩

def graphState (r : ArenaRequest) :=
  addedGraph (graphCapability r) (keyState r) 1 #[]

noncomputable def evaluatedState (r : ArenaRequest) : { g : EGraph // graphState r = g } := by
  evaluate_graph (graphState r)

@[local cbv_eval] theorem eval_state (r : ArenaRequest) :
    graphState r = (evaluatedState r).val := (evaluatedState r).property

theorem ready_state (r : ArenaRequest) (slots : Array UInt32) :
    AddReady (withMemoSlots (graphCapability r) slots) (keyState r) 1 (graphState r) := by
  constructor <;> intros <;> cbv

def keyCursor (r : ArenaRequest) : GraphKey :=
  ⟨PlanOpcode.cursor, graphWord r.cursor, 1, 0⟩

def graphCursor (r : ArenaRequest) :=
  addedGraph (graphState r) (keyCursor r) 1 #[]

noncomputable def evaluatedCursor (r : ArenaRequest) : { g : EGraph // graphCursor r = g } := by
  evaluate_graph (graphCursor r)

@[local cbv_eval] theorem eval_cursor (r : ArenaRequest) :
    graphCursor r = (evaluatedCursor r).val := (evaluatedCursor r).property

theorem ready_cursor (r : ArenaRequest) (slots : Array UInt32) :
    AddReady (withMemoSlots (graphState r) slots) (keyCursor r) 1 (graphCursor r) := by
  constructor <;> intros <;> cbv

def keyLimit (r : ArenaRequest) : GraphKey :=
  ⟨PlanOpcode.limit, graphWord r.limit, 2, 0⟩

def graphLimit (r : ArenaRequest) :=
  addedGraph (graphCursor r) (keyLimit r) 1 #[]

noncomputable def evaluatedLimit (r : ArenaRequest) : { g : EGraph // graphLimit r = g } := by
  evaluate_graph (graphLimit r)

@[local cbv_eval] theorem eval_limit (r : ArenaRequest) :
    graphLimit r = (evaluatedLimit r).val := (evaluatedLimit r).property

theorem ready_limit (r : ArenaRequest) (slots : Array UInt32) :
    AddReady (withMemoSlots (graphCursor r) slots) (keyLimit r) 1 (graphLimit r) := by
  constructor <;> intros <;> cbv

def keyPerform (r : ArenaRequest) : GraphKey :=
  ⟨PlanOpcode.perform, graphWord r.bytes, 3, 0⟩

def graphPerform (r : ArenaRequest) :=
  addedGraph (graphLimit r) (keyPerform r) 1 #[]

noncomputable def evaluatedPerform (r : ArenaRequest) : { g : EGraph // graphPerform r = g } := by
  evaluate_graph (graphPerform r)

@[local cbv_eval] theorem eval_perform (r : ArenaRequest) :
    graphPerform r = (evaluatedPerform r).val := (evaluatedPerform r).property

theorem ready_perform (r : ArenaRequest) (slots : Array UInt32) :
    AddReady (withMemoSlots (graphLimit r) slots) (keyPerform r) 1 (graphPerform r) := by
  constructor <;> intros <;> cbv

def keyResume (r : ArenaRequest) : GraphKey :=
  ⟨PlanOpcode.resume, graphWord r.alignment, 4, 0⟩

def graphResume (r : ArenaRequest) :=
  addedGraph (graphPerform r) (keyResume r) 1 #[]

noncomputable def evaluatedResume (r : ArenaRequest) : { g : EGraph // graphResume r = g } := by
  evaluate_graph (graphResume r)

@[local cbv_eval] theorem eval_resume (r : ArenaRequest) :
    graphResume r = (evaluatedResume r).val := (evaluatedResume r).property

theorem ready_resume (r : ArenaRequest) (slots : Array UInt32) :
    AddReady (withMemoSlots (graphPerform r) slots) (keyResume r) 1 (graphResume r) := by
  constructor <;> intros <;> cbv

def keyWork (b : ArenaBump) : GraphKey :=
  ⟨PlanOpcode.work, graphWord b.work, 0, 0⟩

def graphWork (r : ArenaRequest) (b : ArenaBump) :=
  addedGraph (graphResume r) (keyWork b) 0 #[]

noncomputable def evaluatedWork (r : ArenaRequest) (b : ArenaBump) : { g : EGraph // graphWork r b = g } := by
  evaluate_graph (graphWork r b)

@[local cbv_eval] theorem eval_work (r : ArenaRequest) (b : ArenaBump) :
    graphWork r b = (evaluatedWork r b).val := (evaluatedWork r b).property

theorem ready_work (r : ArenaRequest) (b : ArenaBump) (slots : Array UInt32) :
    AddReady (withMemoSlots (graphResume r) slots) (keyWork b) 0 (graphWork r b) := by
  constructor <;> intros <;> cbv

def keyAddress (b : ArenaBump) : GraphKey :=
  ⟨PlanOpcode.address, graphWord b.address, 6, 0⟩

def graphAddress (r : ArenaRequest) (b : ArenaBump) :=
  addedGraph (graphWork r b) (keyAddress b) 1 #[]

noncomputable def evaluatedAddress (r : ArenaRequest) (b : ArenaBump) : { g : EGraph // graphAddress r b = g } := by
  evaluate_graph (graphAddress r b)

@[local cbv_eval] theorem eval_address (r : ArenaRequest) (b : ArenaBump) :
    graphAddress r b = (evaluatedAddress r b).val := (evaluatedAddress r b).property

theorem ready_address (r : ArenaRequest) (b : ArenaBump) (slots : Array UInt32) :
    AddReady (withMemoSlots (graphWork r b) slots) (keyAddress b) 1 (graphAddress r b) := by
  constructor <;> intros <;> cbv

def keyBump (b : ArenaBump) : GraphKey :=
  ⟨PlanOpcode.bump, graphWord b.next, 1, 7⟩

def graphBump (r : ArenaRequest) (b : ArenaBump) :=
  addedGraph (graphAddress r b) (keyBump b) 2 #[]

noncomputable def evaluatedBump (r : ArenaRequest) (b : ArenaBump) : { g : EGraph // graphBump r b = g } := by
  evaluate_graph (graphBump r b)

@[local cbv_eval] theorem eval_bump (r : ArenaRequest) (b : ArenaBump) :
    graphBump r b = (evaluatedBump r b).val := (evaluatedBump r b).property

theorem ready_bump (r : ArenaRequest) (b : ArenaBump) (slots : Array UInt32) :
    AddReady (withMemoSlots (graphAddress r b) slots) (keyBump b) 2 (graphBump r b) := by
  constructor <;> intros <;> cbv

noncomputable def pendingLoop (g : EGraph) (n : Nat) : Option (UInt64 × EGraph) :=
  «$block_EGraph::process_unions_1$fuel» n 0 g

def pushedGraph (g : EGraph) (k : GraphKey) : EGraph := { g with pending := g.pending.push k.op }

variable (g : EGraph) (k : GraphKey) (arity : UInt8)

theorem process_head (n : Nat) (pop : pop_pending (g.pending.push k.op) = (some k.op, g.pending)) :
    pendingLoop (pushedGraph g k) (n+2) =
      «$block_EGraph::process_unions_3$fuel» (m := Option) n 0 g k.op := by
  unfold pendingLoop
  rw [«$block_EGraph::process_unions_1$fuel»]
  simp only [pushedGraph, pop]
  rfl

theorem process_left (n : Nat) (op : «EGraph::raw_op» g k.op = k.op)
    (kind : «EGraph::arity_of» g k.op = arity)
    (left : if arity ≥ 1 then
      «EGraph::find_mut$fuel» (m := Option) n g («EGraph::raw_child» g k.op 0) = some (k.left, g)
      else k.left = 0) :
    «$block_EGraph::process_unions_3$fuel» (m := Option) (n+2) 0 g k.op =
      «$block_EGraph::process_unions_9$fuel» (m := Option) n k.op k.op 0 arity g k.left := by
  rw [«$block_EGraph::process_unions_3$fuel»]
  simp only [op, kind, decide_eq_true_eq]
  split at left
  · rename_i h
    rw [ite_eq_left h, «$block_EGraph::process_unions_7$fuel», left]
    rfl
  · rename_i h
    rw [ite_eq_right h, left]
    rfl

theorem process_right (n : Nat) (right : if arity ≥ 2 then
      «EGraph::find_mut$fuel» (m := Option) n g («EGraph::raw_child» g k.op 1) = some (k.right, g)
      else k.right = 0) :
    «$block_EGraph::process_unions_9$fuel» (m := Option) (n+2) k.op k.op 0 arity g k.left =
      «$block_EGraph::process_unions_12$fuel» (m := Option) n k.op k.op 0 k.left g k.right := by
  rw [«$block_EGraph::process_unions_9$fuel»]
  simp only [decide_eq_true_eq]
  split at right
  · rename_i h
    rw [ite_eq_left h, «$block_EGraph::process_unions_10$fuel», right]
    rfl
  · rename_i h
    rw [ite_eq_right h, right]
    rfl

theorem process_tail (n : Nat) (data : «EGraph::raw_data» g k.op = k.data) (valid : k.op ≠ noNode)
    (memo : «EGraph::memo_insert$fuel» (m := Option) (n+4) g k.op k.data k.left k.right k.op = some (k.op, g))
    (same : «EGraph::union$fuel» (m := Option) (n+3) g k.op k.op = some (false, g)) :
    «$block_EGraph::process_unions_12$fuel» (m := Option) (n+5) k.op k.op 0 k.left g k.right =
      pendingLoop g n := by
  rw [«$block_EGraph::process_unions_12$fuel»]
  unfold noNode at valid
  simp only [data, memo, Option.bind_eq_bind, Option.bind_some, bne_iff_ne]
  rw [ite_eq_left valid, «$block_EGraph::process_unions_13$fuel»]
  simp only [same, Option.bind_eq_bind, Option.bind_some]
  rfl

def pendingGraph (r : ArenaRequest) (b : ArenaBump) (slots : Array UInt32) (count : Nat) : EGraph :=
  { withMemoSlots (graphBump r b) slots with
    parent := #[0,1,2,3,4,5,6,7,5]
    classes := 8
    pending := (Array.range count).map Nat.toUInt32 }

graph_reduction_budget

theorem union_plan (n : Nat) (r : ArenaRequest) (b : ArenaBump) (slots : Array UInt32) :
    «EGraph::union$fuel» (m := Option) (n+searchDepth) (withMemoSlots (graphBump r b) slots) 5 8 =
      some (true, pendingGraph r b slots 9) := by
  cbv

noncomputable def buildArena (n : Nat) (r : ArenaRequest) (b : ArenaBump) : Option (UInt32 × EGraph) := do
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
  pure (source, afterUnion graph merged)

theorem build_arena_at (n : Nat) (r : ArenaRequest) (b : ArenaBump)
    (enough : n ≥ probeBudget+19)
    (new : «egraph_new$fuel» (m := Option) n solverArity =
      some (withMemoSlots emptyArenaGraph (Array.replicate memoSize 0)))
    (merge : ∀ slots, «EGraph::union$fuel» (m := Option) n (withMemoSlots (graphBump r b) slots) 5 8 =
      some (true, pendingGraph r b slots 9)) :
    ∃ slots, MemoBuilt (withMemoSlots (graphBump r b) slots) ∧
      buildArena n r b = some (5, pendingGraph r b slots 9) := by

  have m0 : MemoBuilt (withMemoSlots emptyArenaGraph (Array.replicate memoSize 0)) := .empty
  obtain ⟨s1, m1, a1⟩ := add_ready _ _ _ _ m0 (ready_capability r _)
  specialize a1 _ enough
  obtain ⟨s2, m2, a2⟩ := add_ready _ _ _ _ m1 (ready_state r _)
  specialize a2 _ enough
  obtain ⟨s3, m3, a3⟩ := add_ready _ _ _ _ m2 (ready_cursor r _)
  specialize a3 _ enough
  obtain ⟨s4, m4, a4⟩ := add_ready _ _ _ _ m3 (ready_limit r _)
  specialize a4 _ enough
  obtain ⟨s5, m5, a5⟩ := add_ready _ _ _ _ m4 (ready_perform r _)
  specialize a5 _ enough
  obtain ⟨s6, m6, a6⟩ := add_ready _ _ _ _ m5 (ready_resume r _)
  specialize a6 _ enough
  obtain ⟨s7, m7, a7⟩ := add_ready _ _ _ _ m6 (ready_work r b _)
  specialize a7 _ enough
  obtain ⟨s8, m8, a8⟩ := add_ready _ _ _ _ m7 (ready_address r b _)
  specialize a8 _ enough
  obtain ⟨s9, m9, a9⟩ := add_ready _ _ _ _ m8 (ready_bump r b _)
  specialize a9 _ enough
  refine ⟨s9, m9, ?_⟩
  dsimp only [keyCapability, PlanOpcode.capability] at a1
  dsimp only [keyState, PlanOpcode.state] at a2
  dsimp only [keyCursor, PlanOpcode.cursor] at a3
  dsimp only [keyLimit, PlanOpcode.limit] at a4
  dsimp only [keyPerform, PlanOpcode.perform] at a5
  dsimp only [keyResume, PlanOpcode.resume] at a6
  dsimp only [keyWork, PlanOpcode.work] at a7
  dsimp only [keyAddress, PlanOpcode.address] at a8
  dsimp only [keyBump, PlanOpcode.bump] at a9
  simp only [buildArena, new, Option.bind_eq_bind, Option.bind_some,
    PlanOpcode.capability,
    PlanOpcode.state,
    PlanOpcode.cursor,
    PlanOpcode.limit,
    PlanOpcode.perform,
    PlanOpcode.resume,
    PlanOpcode.work,
    PlanOpcode.address,
    PlanOpcode.bump,
    a1, a2, a3, a4, a5, a6, a7, a8, a9, merge]
  simp only [afterUnion, pendingGraph, withMemoSlots, Option.pure_def]

theorem search_stages (n : Nat) (r : ArenaRequest) (b : ArenaBump) :
    graphSearch n r b = (do
      let (source, graph) ← buildArena n r b
      let (_, graph) ← «EGraph::rebuild$fuel» n graph
      let plan ← «extractor$fuel» n graph
      let (found, chosen) ← «Extracted::find_best$fuel» n plan graph source
      if !found then pure none else pure (some (afterSelection plan chosen))) := by
  simp only [buildArena, graphSearch, bind_assoc, pure_bind]

end GraphBuild

end Vesper.ArenaCorrespondence
