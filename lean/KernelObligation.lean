/-
Boolean kernel inputs use zero-based node IDs. A literal (i, true) denotes
node i and (i, false) its complement, matching the wire code 2*(i+1)+sign.
The gate clauses below follow negate_to_cnf in vesper-coma/src/lib.ves in
emission order. Clause equality at final acceptance includes every gate,
the caller's declared axioms, and the negation of the requested root.
-/
namespace Vesper.Kernel.Obligation

abbrev Literal := Nat × Bool
abbrev Clause := List Literal
abbrev Assignment := Nat → Bool

inductive Node where
  | atom
  | neg (x : Nat)
  | conj (x y : Nat)
  | disj (x y : Nat)
  | implies (x y : Nat)
deriving Repr, DecidableEq

def Node.prior (i : Nat) : Node → Bool
  | .atom => true
  | .neg x => x < i
  | .conj x y | .disj x y | .implies x y => x < i && y < i

def Node.value (i : Nat) (atom a : Assignment) : Node → Bool
  | .atom => atom i
  | .neg x => !(a x)
  | .conj x y => a x && a y
  | .disj x y => a x || a y
  | .implies x y => !(a x) || a y

def gates (i : Nat) : Node → List Clause
  | .atom => []
  | .neg x => [[(i,false),(x,false)], [(i,true),(x,true)]]
  | .conj x y => [[(i,false),(x,true)], [(i,false),(y,true)], [(i,true),(x,false),(y,false)]]
  | .disj x y => [[(i,true),(x,false)], [(i,true),(y,false)], [(i,false),(x,true),(y,true)]]
  | .implies x y => [[(i,true),(x,true)], [(i,true),(y,false)], [(i,false),(x,false),(y,true)]]

def holds (a : Assignment) (clauses : List Clause) : Bool :=
  clauses.all (fun c => c.any (fun p => a p.1 == p.2))

theorem holds_append (a : Assignment) (xs ys : List Clause) :
    holds a (xs ++ ys) = (holds a xs && holds a ys) := List.all_append

private theorem gates_hold (i : Nat) (n : Node) (atom a : Assignment)
    (h : a i = n.value i atom a) : holds a (gates i n) = true := by
  cases n with
  | atom => rfl
  | neg x => cases hx : a x <;> simp_all [Node.value, gates, holds]
  | conj x y | disj x y | implies x y =>
    cases hx : a x <;> cases hy : a y <;> simp_all [Node.value, gates, holds]

structure Goal where
  nodes : Array Node
  root : Nat
  declared : List Nat
deriving Repr

def valid (q : Goal) : Bool :=
  q.root < q.nodes.size && q.declared.all (· < q.nodes.size) &&
  (List.range q.nodes.size).all fun i => (q.nodes[i]?.getD .atom).prior i

/-- Acyclic evaluation of the caller's graph in the caller's atom model.
Invalid child references have a total default; valid queries never take it. -/
def evaluate (q : Goal) (atom : Assignment) (i : Nat) : Bool :=
  let n := q.nodes[i]?.getD .atom
  n.value i atom (fun j => if _h : j < i then evaluate q atom j else false)
termination_by i

private theorem evaluate_gate (q : Goal) (atom : Assignment) (i : Nat) (n : Node)
    (hn : q.nodes[i]?.getD .atom = n) (good : n.prior i = true) :
    evaluate q atom i = n.value i atom (evaluate q atom) := by
  conv => lhs; rw [evaluate]
  rw [hn]
  cases n <;> simp_all [Node.prior, Node.value]

def definitions (q : Goal) : List Clause :=
  (List.range q.nodes.size).flatMap fun i => gates i (q.nodes[i]?.getD .atom)

def axioms (q : Goal) : List Clause := q.declared.map fun i => [(i,true)]

def negated (q : Goal) : List Clause := definitions q ++ axioms q ++ [[(q.root,false)]]

theorem definitions_hold (q : Goal) (atom : Assignment) (good : valid q = true) :
    holds (evaluate q atom) (definitions q) = true := by
  unfold valid at good
  simp only [Bool.and_eq_true, List.all_eq_true] at good
  unfold definitions holds
  rw [List.all_eq_true]
  intro c hc
  obtain ⟨i, hi, hm⟩ := List.mem_flatMap.mp hc
  have hg := gates_hold i (q.nodes[i]?.getD .atom) atom (evaluate q atom)
    (evaluate_gate q atom i _ rfl (good.2 i hi))
  exact List.all_eq_true.mp hg c hm

/-- Only the explicitly declared roots become assumptions. Every original
gate is independently satisfied by evaluating the graph. -/
theorem exact_goal (q : Goal) (good : valid q = true)
    (refuted : ∀ a, holds a (negated q) = false) (atom : Assignment)
    (declared : ∀ i ∈ q.declared, evaluate q atom i = true) :
    evaluate q atom q.root = true := by
  have ax : holds (evaluate q atom) (axioms q) = true := by
    simpa [holds, axioms, List.all_eq_true] using declared
  have h := refuted (evaluate q atom)
  rw [negated, holds_append, holds_append, definitions_hold q atom good, ax] at h
  simp [holds] at h
  exact h

end Vesper.Kernel.Obligation
