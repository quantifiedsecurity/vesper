/-
  RegionSeq containment and checkpoint exclusion (§13.2).

  The model uses lexical region levels and finite value trees. Environments
  and fields are represented as nested pairs. A sequence descriptor names
  its region even when empty. Packaging a value retains its dependencies.

  The call graph is indexed by (callable, formal region). An edge relates a
  callee formal to the caller formal that instantiates it. This permits
  recursive call graphs, callbacks and renaming. The proof requires a
  conservative fixed point, not any particular algorithm for finding one.
  The model abstracts from storage layout and source-to-graph lowering.
-/
namespace Vesper.RegionSeqContainment

inductive Value where
  | scalar
  | sequence (brand : Nat)
  | pair (left right : Value)
  | closure (signature : List Nat) (captures : Value)
  | object (payload : Value)

def free : Value → List Nat
  | .scalar => []
  | .sequence r => [r]
  | .pair x y => free x ++ free y
  | .closure sig env => sig ++ free env
  | .object payload => free payload

/-- An owner reachable through fields, captures or the erased payload. -/
inductive Reaches (r : Nat) : Value → Prop where
  | here : Reaches r (.sequence r)
  | left : Reaches r x → Reaches r (.pair x y)
  | right : Reaches r y → Reaches r (.pair x y)
  | captured : Reaches r env → Reaches r (.closure sig env)
  | boxed : Reaches r payload → Reaches r (.object payload)

theorem transitive_capture (h : Reaches r v) : r ∈ free v := by
  induction h with
  | here => simp [free]
  | left _ ih => exact List.mem_append_left _ ih
  | right _ ih => exact List.mem_append_right _ ih
  | captured _ ih => exact List.mem_append_right _ ih
  | boxed _ ih => exact ih

/-- Every capability in the concrete value must survive coercion. -/
def retains (advertised : List Nat) (v : Value) : Bool :=
  (free v).all fun r => advertised.contains r

/-- At exit, level n and every nested level become inaccessible. -/
theorem escape_freedom {n : Nat} {advertised : List Nat}
    (typed : retains advertised v = true)
    (live : ∀ r ∈ advertised, r < n) (ended : n ≤ r) : ¬ Reaches r v := by
  intro path
  have mem := List.all_eq_true.mp typed r (transitive_capture path)
  exact Nat.not_lt.mpr ended (live r (by simpa using mem))

inductive Operation where
  | create
  | checkpoint

structure Site where
  callable : Nat
  formal : Nat

structure Graph where
  direct : Site → Operation → Prop
  calls : Site → Site → Prop
  unavailable : Site → Prop

/-- A finite execution path may revisit a recursive callable arbitrarily often. -/
inductive May (g : Graph) (op : Operation) : Site → Prop where
  | localOp : g.direct s op → May g op s
  | call : g.calls s t → May g op t → May g op s
  | unknown : g.unavailable s → May g op s

abbrev Summary := Site → Operation → Bool

structure Closed (g : Graph) (summary : Summary) : Prop where
  localOp : ∀ s op, g.direct s op → summary s op = true
  propagate : ∀ s t op, g.calls s t → summary t op = true → summary s op = true
  unknown : ∀ s op, g.unavailable s → summary s op = true

theorem summary_soundness (closed : Closed g summary) (path : May g op s) :
    summary s op = true := by
  induction path with
  | localOp h => exact closed.localOp _ _ h
  | call edge _ ih => exact closed.propagate _ _ _ edge ih
  | unknown h => exact closed.unknown _ _ h

/-- Live places include owners behind outstanding loans, even after a move.
    The actual label is supplied by the caller's brand substitution. -/
def allowed (summary : Summary) (s : Site) (actual : Nat)
    (places : Value) (marks : List Nat) : Bool :=
  !((free places).contains actual && summary s .checkpoint) &&
  !(marks.contains actual && summary s .create)

theorem checkpoint_exclusion (closed : Closed g summary)
    (ok : allowed summary s actual places marks = true) :
    (Reaches actual places → ¬ May g .checkpoint s) ∧
    (actual ∈ marks → ¬ May g .create s) := by
  constructor
  · intro owner path
    have seen := transitive_capture owner
    simp [allowed, seen, summary_soundness closed path] at ok
  · intro mark path
    simp [allowed, mark, summary_soundness closed path] at ok

end Vesper.RegionSeqContainment

#print axioms Vesper.RegionSeqContainment.transitive_capture
#print axioms Vesper.RegionSeqContainment.escape_freedom
#print axioms Vesper.RegionSeqContainment.summary_soundness
#print axioms Vesper.RegionSeqContainment.checkpoint_exclusion
