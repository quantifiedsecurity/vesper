import MetatheoryOpen

/-!
A monotone allocator lets the ordered machine reconstruct all active
guards directly from the live store. In particular, a marked identifier
that currently names a continuation is never pushed. A release can be
checked by looking only for newer marked handles at the redex.
-/
namespace Vesper.MetatheoryOpen.StoreOrder

open Vesper.Metatheory.Polymorphism Vesper.OperationalGhostBridge
open Vesper.MetatheoryUnified

/-- Read active guards in reverse allocation order, skipping holes. -/
def scan (modes : GuardModes) (live : RCtx) : Nat → List Nat
  | 0 => []
  | n + 1 =>
    if orderedGuard modes n = true ∧ live n = some .hdl then
      n :: scan modes live n
    else scan modes live n

def guards (modes : GuardModes) (state : Conf) : List Nat :=
  scan modes state.live state.next

private theorem scan_mem :
    i ∈ scan modes live n ↔ i < n ∧ orderedGuard modes i = true ∧ live i = some .hdl := by
  induction n with
  | zero => simp [scan]
  | succ n ih =>
    rw [scan]
    split
    · next yes =>
      rw [List.mem_cons, ih]
      constructor
      · rintro (rfl | ⟨small, rest⟩)
        · exact ⟨Nat.lt_succ_self _, yes⟩
        · exact ⟨Nat.lt_succ_of_lt small, rest⟩
      · rintro ⟨small, rest⟩
        by_cases same : i = n
        · exact .inl same
        · exact .inr ⟨by omega, rest⟩
    · next no =>
      rw [ih]
      constructor
      · rintro ⟨small, rest⟩
        exact ⟨Nat.lt_succ_of_lt small, rest⟩
      · rintro ⟨small, rest⟩
        have ne : i ≠ n := by rintro rfl; exact no rest
        exact ⟨by omega, rest⟩

theorem guards_mem {id : Nat} (fresh : Fresh state.live state.next) :
    id ∈ guards modes state ↔ orderedGuard modes id = true ∧ state.live id = some .hdl := by
  rw [guards, scan_mem]
  refine ⟨And.right, fun active => ⟨?_, active⟩⟩
  exact Nat.lt_of_not_ge (fun ge => by have := fresh id ge; rw [active.2] at this; contradiction)

private theorem scan_nodup (modes : GuardModes) (live : RCtx) (n : Nat) :
    (scan modes live n).Nodup := by
  induction n with
  | zero => exact List.nodup_nil
  | succ n ih =>
    rw [scan]
    split
    · exact List.nodup_cons.mpr ⟨by simp [scan_mem], ih⟩
    · exact ih

theorem guards_live (modes : GuardModes) (state : State) :
    GuardsLive modes ⟨state, guards modes state.runtime⟩ :=
  ⟨scan_nodup .., fun _ member => (scan_mem.mp member).2⟩

theorem guards_empty (modes : GuardModes) (expression : Expr) (n : Nat) :
    guards modes ⟨expression, RCtx.empty, n⟩ = [] := by
  apply List.eq_nil_iff_forall_not_mem.mpr
  intro id
  simp [guards, scan_mem, RCtx.empty]

private theorem scan_congr (agreement : ∀ i < n,
    (orderedGuard modes i = true ∧ live i = some .hdl) ↔
      (orderedGuard modes i = true ∧ other i = some .hdl)) :
    scan modes live n = scan modes other n := by
  induction n with
  | zero => rfl
  | succ n ih =>
    rw [scan, scan, ih (fun i lt => agreement i (Nat.lt_succ_of_lt lt))]
    simp only [agreement n (Nat.lt_succ_self _)]

private theorem scan_set (modes : GuardModes) (live : RCtx) (n : Nat) (entry : Option Ent) :
    scan modes (live.set n entry) n = scan modes live n := by
  apply scan_congr
  intro i lt
  simp [RCtx.set, Nat.ne_of_lt lt]

private theorem newest_of_top {id : Nat} (eq : scan modes live n = id :: rest)
    (member : other ∈ scan modes live n) : other ≤ id := by
  induction n with
  | zero => contradiction
  | succ n ih =>
    have smaller := (scan_mem.mp member).1
    rw [scan] at eq member
    split at eq
    · next yes =>
      obtain ⟨rfl, _⟩ := List.cons.inj eq
      omega
    · next no => exact ih eq (by simpa [no] using member)

private theorem pop_newest {id : Nat} (small : id < n) (marked : orderedGuard modes id = true)
    (owner : live id = some .hdl)
    (newest : ∀ other, orderedGuard modes other = true → live other = some .hdl → other ≤ id) :
    scan modes live n = id :: scan modes (live.set id none) n := by
  induction n with
  | zero => omega
  | succ n ih =>
    by_cases same : id = n
    · subst id
      rw [scan, scan, ite_eq_left ⟨marked, owner⟩, ite_eq_right (by simp [RCtx.set]), scan_set]
    · have skip : ¬ (orderedGuard modes n = true ∧ live n = some .hdl) := by
        rintro ⟨mark, held⟩
        exact same (Nat.le_antisymm (Nat.le_of_lt_succ small) (newest n mark held))
      rw [scan, scan, ite_eq_right skip, ite_eq_right (by simpa [RCtx.set, Ne.symm same] using skip)]
      exact ih (by omega)

/-- A local side condition only on releases of marked handles. -/
def Newest (modes : GuardModes) (live : RCtx) : Act → Prop
  | .consume i => orderedGuard modes i = true →
      ∀ j, orderedGuard modes j = true → live j = some .hdl → j ≤ i
  | _ => True

private theorem head_order (head : Head Sig e live n action result other counter)
    (fresh : Fresh live n) (latest : Newest modes live action) :
    Vesper.OrderedContexts.Typed (scan modes live n)
      (guardEvents modes [action]) (scan modes other counter) := by
  cases head <;> try exact .done _
  case mint =>
    rw [scan, scan_set]
    cases marked : orderedGuard modes n <;>
      simp [guardEvents, guardEvent, marked, RCtx.set]
    · exact .done _
    · exact .acquire (by simp [scan_mem]) (.done _)
  case consume =>
    rename_i i owner
    by_cases mark : orderedGuard modes i = true
    · have small : i < n := Nat.lt_of_not_ge (by
        intro ge
        have free := fresh i ge
        rw [owner] at free
        contradiction)
      rw [pop_newest small mark owner (latest mark)]
      simp [guardEvents, guardEvent, mark]
      exact .release (.done _)
    · have same : scan modes (live.set i none) n = scan modes live n := by
        apply scan_congr
        intro j _
        by_cases eq : j = i
        · simp [eq, mark]
        · simp [RCtx.set, eq]
      simp [guardEvents, guardEvent, mark, same]
      exact .done _
  case capture =>
    rw [scan, scan_set, ite_eq_right (by simp [RCtx.set])]
    exact .done _
  case resume =>
    rename_i i _ _ _ _ _ _ owner
    have same : scan modes (live.set i none) n = scan modes live n := by
      apply scan_congr
      intro j _
      by_cases eq : j = i
      · simp [eq, RCtx.set, owner]
      · simp [RCtx.set, eq]
    rw [same]
    exact .done _

/-- All runtime redexes, including capture and resumption, admit a guard
transition precisely under the local newest-owner check. The resulting
stack is determined by the new store, even when there are many guards. -/
theorem step_order_iff (step : Step Sig before action after)
    (fresh : Fresh before.live before.next) :
    Vesper.OrderedContexts.Typed (guards modes before) (guardEvents modes [action]) output ↔
      Newest modes before.live action ∧ output = guards modes after := by
  have forward (ok : Newest modes before.live action) :
      Vesper.OrderedContexts.Typed (guards modes before)
        (guardEvents modes [action]) (guards modes after) := by
    cases step with
    | ctx _ head => exact head_order head fresh ok
  constructor
  · intro order
    have ok : Newest modes before.live action := by
      cases action <;> try exact True.intro
      case consume i =>
        intro mark j other held
        have member := (guards_mem fresh).mpr ⟨other, held⟩
        simp [guardEvents, guardEvent, mark] at order
        generalize same : guards modes before = stack at order
        cases order
        exact newest_of_top same member
    exact ⟨ok, Option.some.inj ((Vesper.OrderedContexts.typed_checks order).symm.trans
      (Vesper.OrderedContexts.typed_checks (forward ok)))⟩
  · rintro ⟨ok, rfl⟩
    exact forward ok


/-- The erased machine can enforce releases without a second store,
a list of events or a whole-program order certificate. -/
inductive Run (Sig : Nat → EffSig) (modes : GuardModes) : Conf → List Act → Conf → Prop where
  | refl : Run Sig modes state [] state
  | cons : Step Sig before action mid → Newest modes before.live action →
      Run Sig modes mid actions after → Run Sig modes before (action :: actions) after

private theorem concat (a : Vesper.OrderedContexts.Typed first xs mid)
    (b : Vesper.OrderedContexts.Typed mid ys last) :
    Vesper.OrderedContexts.Typed first (xs ++ ys) last := by
  induction a with
  | done => exact b
  | acquire fresh _ ih => exact .acquire fresh (ih b)
  | release _ ih => exact .release (ih b)

theorem run_iff (fresh : Fresh before.live before.next) :
    Run Sig modes before actions after ↔
      Steps Sig before actions after ∧
        Vesper.OrderedContexts.Typed (guards modes before)
          (guardEvents modes actions) (guards modes after) := by
  constructor
  · intro run
    induction run with
    | refl => exact ⟨.refl _, .done _⟩
    | cons step ok _ ih =>
      obtain ⟨taken, valid⟩ := ih (step_fresh step fresh)
      have first := (step_order_iff step fresh).mpr ⟨ok, rfl⟩
      exact ⟨.cons step taken, by
        simpa only [guardEvents, ← List.filterMap_append, List.singleton_append] using concat first valid⟩
  · rintro ⟨taken, valid⟩
    induction taken with
    | refl => exact .refl
    | @cons before action mid actions after step _ ih =>
      rw [show action :: actions = [action] ++ actions from rfl,
        guardEvents, List.filterMap_append] at valid
      obtain ⟨stack, first, tail⟩ := Vesper.OrderedContexts.typed_prefix valid
      obtain ⟨ok, rfl⟩ := (step_order_iff step fresh).mp first
      exact .cons step ok (ih (step_fresh step fresh) tail)

theorem order_reconstructs (taken : Steps Sig before actions after)
    (fresh : Fresh before.live before.next)
    (order : Vesper.OrderedContexts.Typed (guards modes before)
      (guardEvents modes actions) output) : output = guards modes after := by
  induction taken with
  | refl =>
    exact Option.some.inj (Vesper.OrderedContexts.typed_checks order).symm
  | @cons before action mid actions after step _ ih =>
    rw [show action :: actions = [action] ++ actions from rfl,
      guardEvents, List.filterMap_append] at order
    obtain ⟨stack, first, tail⟩ := Vesper.OrderedContexts.typed_prefix order
    obtain ⟨_, rfl⟩ := (step_order_iff step fresh).mp first
    exact ih (step_fresh step fresh) tail

/-- Works at every prefix, including partially drained annotations.
No typing or order certificate is required. -/
theorem empty_prefix
    (taken : Transitions Sig instrument modes
      ⟨⟨⟨expression, RCtx.empty, counter⟩, pending⟩, []⟩ actions after) :
    after.guards = guards modes after.annotated.runtime ∧
      ∀ i, i ∈ after.guards ↔
        orderedGuard modes i = true ∧ after.annotated.runtime.live i = some .hdl := by
  obtain ⟨annotated, order⟩ := erase_ordered taken
  have run := erase_annotated_steps annotated
  have fresh : Fresh RCtx.empty counter := fun _ _ => rfl
  have same : after.guards = guards modes after.annotated.runtime :=
    order_reconstructs run fresh (by simp only [guards_empty]; exact order)
  exact ⟨same, fun i => by rw [same]; exact guards_mem (steps_fresh run fresh)⟩

/-- Forget both the ghost annotations and the ordered stack. Every
locally admitted erased trace lifts with exactly the same tick cost. -/
theorem erase_iff (fresh : Fresh before.live before.next) :
    ClockedTransitions Sig instrument modes budget
      ⟨⟨before, pending⟩, guards modes before⟩ actions remaining ⟨⟨after, []⟩, output⟩ ↔
    Run Sig modes before actions after ∧ output = guards modes after ∧
      actions.length + remaining = budget := by
  rw [clocked_ghost_erasure_bisimulation, run_iff fresh]
  constructor
  · rintro ⟨run, valid, cost⟩
    obtain rfl := order_reconstructs run fresh valid
    exact ⟨⟨run, valid⟩, rfl, cost⟩
  · rintro ⟨⟨run, valid⟩, rfl, cost⟩
    exact ⟨run, valid, cost⟩

/-- No reachable release targets a marked handle older than a live
marked sibling. The predicate uses only ordinary runtime configurations. -/
def NoInversion (Sig : Nat → EffSig) (modes : GuardModes) (initial : Conf) : Prop :=
  ∀ ⦃actions current i after⦄, Steps Sig initial actions current →
    Step Sig current (.consume i) after → orderedGuard modes i = true →
    ∀ j, orderedGuard modes j = true → current.live j = some .hdl → j ≤ i

private theorem snoc (taken : Steps Sig initial actions current)
    (step : Step Sig current action after) :
    Steps Sig initial (actions ++ [action]) after := by
  induction taken with
  | refl => exact .cons step (.refl _)
  | cons head _ ih => exact .cons head (ih step)

theorem order_iff_no_inversion (fresh : Fresh initial.live initial.next) :
    OrderSafe Sig modes initial (guards modes initial) ↔ NoInversion Sig modes initial := by
  constructor
  · intro ordered actions current i after taken step
    obtain ⟨stack, valid⟩ := ordered _ _ (snoc taken step)
    rw [guardEvents, List.filterMap_append] at valid
    obtain ⟨middle, first, last⟩ := Vesper.OrderedContexts.typed_prefix valid
    obtain rfl := order_reconstructs taken fresh first
    exact ((step_order_iff step (steps_fresh taken fresh)).mp last).1
  · intro ok actions after taken
    refine ⟨guards modes after, ((run_iff (Sig := Sig) fresh).mp ?_).2⟩
    induction taken with
    | refl => exact .refl
    | @cons before action mid rest last step _ ih =>
      refine .cons step ?_ (ih (step_fresh step fresh) ?_)
      · cases action <;> try exact True.intro
        exact ok (.refl _) step
      · intro events current i after taken
        exact ok (.cons step taken)

/-- For closed effect rows, the sole extra requirement for a graph
is the absence of a pair of inverted owners at an actual release. -/
theorem certificate_iff (typed : WT Sig initial ty mode row)
    (closed : ∀ label, Label.user label ∉ row) :
    GuardTyping.Certified Sig modes initial.e initial.next (guards modes initial) ↔
      NoInversion Sig modes initial := by
  rw [GuardTyping.certified_iff_order_safe typed closed, order_iff_no_inversion typed.2]

/-- A certificate for a larger set of ordered owners transfers to any
subset. The marked identifiers need not be contiguous. -/
theorem restrict_guards (typed : WT Sig initial ty mode row)
    (subset : ∀ i, orderedGuard fewer i = true → orderedGuard more i = true)
    (all : GuardTyping.Certified Sig more initial.e initial.next (guards more initial)) :
    GuardTyping.Certified Sig fewer initial.e initial.next (guards fewer initial) := by
  have ordered : OrderSafe Sig fewer initial (guards fewer initial) := by
    have moreCheck := (order_iff_no_inversion typed.2).mp (GuardTyping.certified_order all)
    apply (order_iff_no_inversion typed.2).mpr
    intro events current i after taken step marked j other held
    exact moreCheck taken step (subset i marked) j (subset j other) held
  apply Classical.byContradiction
  intro denied
  obtain ⟨events, current, taken, failure⟩ := (counterexample_iff typed).mpr denied
  rcases failure with bad | blocked
  · obtain ⟨output, valid⟩ := ordered events current taken
    rw [Vesper.OrderedContexts.typed_checks valid] at bad
    contradiction
  · exact (counterexample_iff typed).mp ⟨events, current, taken, .inr blocked⟩ all

/-- Every marked handle returned by a program starting from empty is
on the final stack, and every stack entry belongs to the exact value
typing. The statement also covers linear results and open effect rows. -/
theorem returned_guards
    (taken : Transitions Sig instrument modes
      ⟨⟨⟨expression, RCtx.empty, counter⟩, pending⟩, []⟩ actions after)
    (typed : HasType Sig Ctx.empty RCtx.empty expression ty mode row)
    (value : IsVal after.annotated.runtime.e) :
    ∃ returned discarded, SplitR after.annotated.runtime.live returned discarded ∧
      DiscardR discarded ∧ VT Sig returned after.annotated.runtime.e ty ∧
      (∀ i, i ∈ after.guards ↔ orderedGuard modes i = true ∧ returned i = some .hdl) ∧
      (∀ i, Obligation RCtx.empty actions i → ¬ LinearAt returned i →
        relCount i actions = 1) := by
  have run := erase_annotated_steps (erase_ordered taken).1
  obtain ⟨returned, discarded, split, safe, actual, _, once⟩ :=
    returned_owners run ⟨typed, fun _ _ => rfl⟩ value
  refine ⟨returned, discarded, split, safe, actual, ?_, once⟩
  intro i
  rw [(empty_prefix taken).2 i]
  refine and_congr_right fun _ => ⟨?_, sub_left split (fun _ _ h => h) i _⟩
  intro held
  rcases split i with ⟨_, rest⟩ | ⟨_, entry⟩
  · have impossible := safe i .hdl (rest.symm.trans held)
    cases impossible
  · exact entry.symm.trans held

/-- Starting at an empty store, every erased prefix of a certified
program determines a unique safe annotated state up to its ghost queue.
No existential stack witness or separate live-guard hypothesis remains. -/
theorem reachable (instrument : Instrumentation) (pending : List CheckedGhost)
    (typed : HasType Sig Ctx.empty RCtx.empty expression ty mode row)
    (cert : GuardTyping.Certified Sig modes expression counter [])
    (taken : Steps Sig ⟨expression, RCtx.empty, counter⟩ actions current) :
    Transitions Sig instrument modes ⟨⟨⟨expression, RCtx.empty, counter⟩, pending⟩, []⟩
        actions ⟨⟨current, []⟩, guards modes current⟩ ∧
      ∀ ghosts, Reachable.Safe Sig instrument modes
        ⟨⟨current, ghosts⟩, guards modes current⟩ ty mode row := by
  have checked : GuardTyping.Checked Sig modes
      ⟨⟨⟨expression, RCtx.empty, counter⟩, pending⟩, []⟩ ty mode row :=
    ⟨⟨typed, fun _ _ => rfl⟩, ⟨List.nodup_nil, by simp⟩, cert⟩
  obtain ⟨stack, run, safe, _⟩ := reachable_safety checked taken instrument
  have eq : stack = guards modes current := (empty_prefix run).1
  subst stack
  exact ⟨run, safe⟩


/-- Retain the declarations at two identifiers, even when one or both
are unmarked. -/
def pair (modes : GuardModes) (i j : Nat) : GuardModes where
  lookup k := if k = i ∨ k = j then modes.lookup k else none
  orderedLinear := by
    intro k mode found lifo
    split at found
    · exact modes.orderedLinear k mode found lifo
    · contradiction

theorem pair_marked :
    orderedGuard (pair modes i j) k = true ↔
      (k = i ∨ k = j) ∧ orderedGuard modes k = true := by
  by_cases selected : k = i ∨ k = j <;> simp [orderedGuard, pair, selected]

/-- Order safety for arbitrarily many marked owners reduces exactly to
the restrictions to pairs. The same statement holds for graph certificates
at open rows because any stuck control prefix persists in each restriction. -/
theorem certificate_iff_pairs (typed : WT Sig initial ty mode row) :
    GuardTyping.Certified Sig modes initial.e initial.next (guards modes initial) ↔
      ∀ i j, GuardTyping.Certified Sig (pair modes i j) initial.e initial.next
        (guards (pair modes i j) initial) := by
  constructor
  · intro all i j
    exact restrict_guards typed (fun _ h => (pair_marked.mp h).2) all
  · intro pairs
    have ordered : OrderSafe Sig modes initial (guards modes initial) := by
      apply (order_iff_no_inversion typed.2).mpr
      intro events current i after taken step marked j other held
      have valid := GuardTyping.certified_order (pairs i j)
      exact (order_iff_no_inversion typed.2).mp valid taken step
        (pair_marked.mpr ⟨.inl rfl, marked⟩) j (pair_marked.mpr ⟨.inr rfl, other⟩) held
    apply Classical.byContradiction
    intro denied
    obtain ⟨events, current, taken, failure⟩ := (counterexample_iff typed).mpr denied
    rcases failure with bad | blocked
    · obtain ⟨output, valid⟩ := ordered events current taken
      rw [Vesper.OrderedContexts.typed_checks valid] at bad
      contradiction
    · exact (counterexample_iff typed).mp ⟨events, current, taken, .inr blocked⟩ (pairs 0 0)

end Vesper.MetatheoryOpen.StoreOrder

#print axioms Vesper.MetatheoryOpen.StoreOrder.guards_mem
#print axioms Vesper.MetatheoryOpen.StoreOrder.guards_live
#print axioms Vesper.MetatheoryOpen.StoreOrder.guards_empty
#print axioms Vesper.MetatheoryOpen.StoreOrder.step_order_iff
#print axioms Vesper.MetatheoryOpen.StoreOrder.run_iff
#print axioms Vesper.MetatheoryOpen.StoreOrder.order_reconstructs
#print axioms Vesper.MetatheoryOpen.StoreOrder.empty_prefix
#print axioms Vesper.MetatheoryOpen.StoreOrder.erase_iff
#print axioms Vesper.MetatheoryOpen.StoreOrder.order_iff_no_inversion
#print axioms Vesper.MetatheoryOpen.StoreOrder.certificate_iff
#print axioms Vesper.MetatheoryOpen.StoreOrder.restrict_guards
#print axioms Vesper.MetatheoryOpen.StoreOrder.returned_guards
#print axioms Vesper.MetatheoryOpen.StoreOrder.reachable
#print axioms Vesper.MetatheoryOpen.StoreOrder.pair_marked
#print axioms Vesper.MetatheoryOpen.StoreOrder.certificate_iff_pairs
