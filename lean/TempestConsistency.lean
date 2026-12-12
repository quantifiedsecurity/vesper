/- Chapter 25.4 and 25.6. These are properties of explicit models. The
   explorer must supply equivariance and canonicalization laws. The DSG
   result assumes that every inferred edge respects the proposed serial
   order. It does not establish the correctness of edge inference. -/
namespace Vesper.Tempest

variable {State Perm : Type}

theorem symmetry_quotient_preserves_violation
    (act : Perm → State → State) (canonPerm : State → Perm)
    (safe : State → Prop) (h_inv : ∀ p s, safe (act p s) ↔ safe s)
    (s_bad : State) (h_viol : ¬ safe s_bad) :
    ¬ safe (act (canonPerm s_bad) s_bad) :=
  fun h => h_viol ((h_inv _ _).mp h)

/-- Reachability includes the initial state, even at a zero depth bound. -/
inductive Reach (step : State → State → Prop) (initial : State) : State → Prop where
  | start : Reach step initial initial
  | next {s t} : Reach step initial s → step s t → Reach step initial t

/-- The explorer expands a representative and canonicalizes each successor. -/
def quotientStep (step : State → State → Prop) (canon : State → State)
    (s t : State) : Prop := ∃ u, step s u ∧ canon u = t

theorem reachable_quotient_violation
    (act : Perm → State → State) (canonPerm : State → Perm)
    (step : State → State → Prop) (safe : State → Prop)
    (h_equiv : ∀ p s t, step s t → step (act p s) (act p t))
    (h_canon : ∀ p s, act (canonPerm (act p s)) (act p s) = act (canonPerm s) s)
    (h_inv : ∀ p s, safe (act p s) ↔ safe s)
    {initial bad : State} (path : Reach step initial bad) (viol : ¬ safe bad) :
    let canon := fun s => act (canonPerm s) s
    Reach (quotientStep step canon) (canon initial) (canon bad) ∧ ¬ safe (canon bad) := by
  refine ⟨?_, symmetry_quotient_preserves_violation act canonPerm safe h_inv bad viol⟩
  clear viol
  induction path with
  | start => exact .start
  | @next s t _ h ih =>
    exact .next ih ⟨act (canonPerm s) t, h_equiv _ _ _ h, h_canon _ _⟩

/-- A nonempty walk in a directed serialization graph, including self-loops. -/
inductive DsgReach (edge : Nat → Nat → Prop) : Nat → Nat → Prop where
  | single {u v} : edge u v → DsgReach edge u v
  | step {u w v} : edge u w → DsgReach edge w v → DsgReach edge u v

theorem dsg_reach_strictly_monotone
    (edge : Nat → Nat → Prop) (rank : Nat → Nat)
    (h_order : ∀ u v, edge u v → rank u < rank v)
    {u v : Nat} (h_path : DsgReach edge u v) : rank u < rank v := by
  induction h_path with
  | single h => exact h_order _ _ h
  | step h _ ih => exact Nat.lt_trans (h_order _ _ h) ih

/-- The rank must cover every ww, wr, rw, process and real-time edge. -/
theorem strict_serializable_implies_acyclic_dsg
    (edge : Nat → Nat → Prop) (rank : Nat → Nat)
    (h_order : ∀ u v, edge u v → rank u < rank v)
    (t : Nat) : ¬ DsgReach edge t t :=
  fun cycle => Nat.lt_irrefl _ (dsg_reach_strictly_monotone edge rank h_order cycle)

/-- info: 'Vesper.Tempest.symmetry_quotient_preserves_violation' does not depend on any axioms -/
#guard_msgs in
#print axioms symmetry_quotient_preserves_violation
/-- info: 'Vesper.Tempest.reachable_quotient_violation' does not depend on any axioms -/
#guard_msgs in
#print axioms reachable_quotient_violation
/-- info: 'Vesper.Tempest.dsg_reach_strictly_monotone' does not depend on any axioms -/
#guard_msgs in
#print axioms dsg_reach_strictly_monotone
/-- info: 'Vesper.Tempest.strict_serializable_implies_acyclic_dsg' does not depend on any axioms -/
#guard_msgs in
#print axioms strict_serializable_implies_acyclic_dsg

namespace Nightmare

structure PageCacheSlot where
  durable : Nat
  visible : Nat
  dirty : Bool
  deriving DecidableEq

def writePage (p : PageCacheSlot) (v : Nat) : PageCacheSlot :=
  { p with visible := v, dirty := true }

/-- KeepClean clears the dirty bit before I/O. The new cache state survives
    even an error, so the transition returns both the state and the result. -/
def sync (p : PageCacheSlot) (injectEio : Bool) : PageCacheSlot × Except Unit PageCacheSlot :=
  if !p.dirty then (p, .ok p)
  else if injectEio then ({ p with dirty := false }, .error ())
  else
    let clean := { p with durable := p.visible, dirty := false }
    (clean, .ok clean)

def fsyncExt4 (p : PageCacheSlot) (injectEio : Bool) := (sync p injectEio).2
def fsyncStateAfter (p : PageCacheSlot) (injectEio : Bool) := (sync p injectEio).1

def evictCleanOrPowerCut (p : PageCacheSlot) : PageCacheSlot :=
  { durable := p.durable, visible := p.durable, dirty := false }

theorem fsyncgate_retry_loses_unrewritten_page
    (v_old v_new : Nat) (h_diff : v_new ≠ v_old) :
    let p0 := writePage { durable := v_old, visible := v_old, dirty := false } v_new
    let p1 := fsyncStateAfter p0 true
    fsyncExt4 p1 false = .ok p1 ∧ (evictCleanOrPowerCut p1).visible ≠ v_new :=
  ⟨rfl, Ne.symm h_diff⟩

/-- Rewriting the page after the error makes a successful sync durable. -/
theorem rewrite_after_eio (p : PageCacheSlot) (v : Nat) :
    let written := writePage p v
    let failed := fsyncStateAfter written true
    let rewritten := writePage failed v
    let saved := fsyncStateAfter rewritten false
    fsyncExt4 written true = .error () ∧ failed.visible = v ∧
    fsyncExt4 rewritten false = .ok saved ∧ (evictCleanOrPowerCut saved).visible = v :=
  ⟨rfl, rfl, rfl, rfl⟩

/-- info: 'Vesper.Tempest.Nightmare.fsyncgate_retry_loses_unrewritten_page' does not depend on any axioms -/
#guard_msgs in
#print axioms fsyncgate_retry_loses_unrewritten_page
/-- info: 'Vesper.Tempest.Nightmare.rewrite_after_eio' does not depend on any axioms -/
#guard_msgs in
#print axioms rewrite_after_eio

end Nightmare
end Vesper.Tempest
