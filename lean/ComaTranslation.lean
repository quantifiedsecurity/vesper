import KernelAcceptance

/-! Check a structural refinement of each source-derived Boolean recipe
against the decoded request before using a production receipt. Sharing,
extra unreachable nodes and interleaved independent goals are permitted.
A single graph atom cannot be used for two independent source inputs. -/
namespace Vesper.ComaTranslation
open Kernel Kernel.Obligation

inductive Operator
  | both | either | given
  deriving DecidableEq

def Operator.run : Operator → Bool → Bool → Bool
  | .both, a, b => a && b
  | .either, a, b => a || b
  | .given, a, b => !a || b

-- Only first-order Boolean observations. The source input identities are
-- independent of gate numbering, and need not be dense.
inductive Formula
  | input (name : Nat)
  | neg (arg : Formula)
  | pair (op : Operator) (left right : Formula)

namespace Formula
def run (σ : Assignment) : Formula → Bool
  | .input x => σ x
  | .neg a => !(run σ a)
  | .pair op a b => op.run (run σ a) (run σ b)

def both := pair .both
def either := pair .either
def given := pair .given
def same (a b : Formula) := both (given a b) (given b a)
def choose (c t f : Formula) := both (given c t) (given (.neg c) f)

theorem run_both (σ : Assignment) (a b : Formula) :
    (both a b).run σ = true ↔ a.run σ = true ∧ b.run σ = true := by
  simp [both, run, Operator.run]

theorem run_given (σ : Assignment) (a b : Formula) :
    (given a b).run σ = true ↔ (a.run σ = true → b.run σ = true) := by
  cases ha : a.run σ <;> simp [given, run, Operator.run, ha]

theorem run_same (σ : Assignment) (a b : Formula) :
    (same a b).run σ = true ↔ a.run σ = b.run σ := by
  rw [same, run_both, run_given, run_given]
  cases a.run σ <;> cases b.run σ <;> decide

theorem run_choose (σ : Assignment) (c t f : Formula) :
    (choose c t f).run σ = if c.run σ then t.run σ else f.run σ := by
  cases hc : c.run σ <;> simp [choose, both, given, run, Operator.run, hc]

end Formula

-- Decompose only the matching gate kind. In particular an implication
-- cannot stand in for a conjunction even with identical child indices.
def children : Node → Option (Operator × Nat × Nat)
  | .conj a b => some (.both, a, b)
  | .disj a b => some (.either, a, b)
  | .implies a b => some (.given, a, b)
  | _ => none

def inputLabel (label : Nat → Nat) (name : Nat) (i : Nat) (n : Option Node) : Bool :=
  decide (n = some .atom) && label i == name

-- Recurse on the source, not on the supplied graph. Check every edge
-- points backwards, even if no independent well-formedness proof is given.
def matchesAt (q : Goal) (label : Nat → Nat) : Formula → Nat → Bool
  | .input x, i => inputLabel label x i q.nodes[i]?
  | .neg a, i =>
    match q.nodes[i]? with
    | some (.neg j) => decide (j < i) && matchesAt q label a j
    | _ => false
  | .pair op a b, i =>
    match q.nodes[i]?.bind children with
    | some (op', j, k) =>
      decide (op' = op) && decide (j < i) && decide (k < i) &&
        matchesAt q label a j && matchesAt q label b k
    | none => false

private theorem pair_value {q : Goal} (atom : Assignment) {i j k : Nat} {op : Operator}
    (edge : q.nodes[i]?.bind children = some (op,j,k))
    (left : j < i) (right : k < i) :
    evaluate q atom i = op.run (evaluate q atom j) (evaluate q atom k) := by
  rw [evaluate]
  obtain ⟨n, lookup, child⟩ := Option.bind_eq_some_iff.mp edge
  cases n <;> simp [children] at child
  all_goals
    obtain ⟨rfl, rfl, rfl⟩ := child
    simp [lookup, Node.value, Operator.run, left, right]

theorem matchesAt_sound {q : Goal} {label : Nat → Nat} {f : Formula} {i : Nat}
    (m : matchesAt q label f i = true) (σ : Assignment) :
    evaluate q (σ ∘ label) i = f.run σ := by
  induction f generalizing i with
  | input name =>
    simp only [matchesAt, inputLabel, Bool.and_eq_true, decide_eq_true_eq, beq_iff_eq] at m
    rw [evaluate]
    simp [m.1, m.2, Node.value, Formula.run]
  | neg arg ih =>
    rw [matchesAt] at m
    split at m
    · rename_i j lookup
      simp only [Bool.and_eq_true, decide_eq_true_eq] at m
      rw [evaluate]
      simp [lookup, Node.value, m.1, ih m.2, Formula.run]
    · contradiction
  | pair op lhs rhs il ir =>
    rw [matchesAt] at m
    split at m
    · rename_i actual j k edge
      simp only [Bool.and_eq_true, decide_eq_true_eq] at m
      obtain ⟨⟨⟨⟨rfl, lj⟩, lk⟩, ml⟩, mr⟩ := m
      rw [pair_value _ edge lj lk, il ml, ir mr]
      rfl
    · contradiction

-- A caller with axioms must supply them in the expression as ordinary
-- implications. No implicit declared roots are admitted in this rule.
def validates (label : Nat → Nat) (f : Formula) (q : Goal) : Bool :=
  q.declared.isEmpty && matchesAt q label f q.root

theorem validates_sound {q : Goal} {label : Nat → Nat} {f : Formula}
    (m : validates label f q = true) (proof : GoalInput.Valid q) (σ : Assignment) :
    f.run σ = true := by
  simp only [validates, Bool.and_eq_true, List.isEmpty_iff] at m
  rw [← matchesAt_sound m.2 σ]
  exact proof _ (by simp [m.1])

def Requested (qs : List Stream.Expected) (label : Nat → Nat) (f : Formula) : Prop :=
  ∃ key q ls os, Frame.Request.mk key (Stream.Claim.goal q ls os) ∈ qs ∧
    validates label f q = true

theorem requested_valid {qs : List Stream.Expected} {bytes : ByteArray}
    {label : Nat → Nat} {f : Formula}
    (accepted : Stream.check qs bytes = true) (asked : Requested qs label f) (σ : Assignment) :
    f.run σ = true := by
  obtain ⟨_, _, _, _, present, matched⟩ := asked
  exact validates_sound matched (Acceptance.accepted_exact_obligation accepted present) σ

end Vesper.ComaTranslation
