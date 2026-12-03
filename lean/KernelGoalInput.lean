import KernelObligation
import KernelLRAT
import Lean.Data.Json

/-! A request carries the caller's Boolean DAG and explicit axiom roots. A
different root, premise list or gate table must agree with every emitted
clause before LRAT replay can discharge the request. -/
namespace Vesper.Kernel.GoalInput

open Obligation

private def atomTag := 0
private def notTag := 1
private def andTag := 2
private def orTag := 3
private def impliesTag := 4
private def maxNodes := UInt64.size / 2 - 2
private def refutationTag : UInt8 := 2

def fromTables (tags a b : Array Nat) (root : Nat) (declared : List Nat) : Option Goal := do
  guard (tags.size ≤ maxNodes && tags.size == a.size && tags.size == b.size)
  let mut nodes : Array Node := #[]
  for i in [:tags.size] do
    let tag ← tags[i]?
    let x ← a[i]?
    let y ← b[i]?
    let n ← if tag == atomTag then some Node.atom
      else if tag == notTag then some (.neg x)
      else if tag == andTag then some (.conj x y)
      else if tag == orTag then some (.disj x y)
      else if tag == impliesTag then some (.implies x y)
      else none
    nodes := nodes.push n
  let q := Goal.mk nodes root declared
  guard (valid q)
  return q

def read (j : Lean.Json) : Except String Goal := do
  let ts ← j.getObjValAs? (Array Nat) "tags"
  let a ← j.getObjValAs? (Array Nat) "a"
  let b ← j.getObjValAs? (Array Nat) "b"
  let root ← j.getObjValAs? Nat "root"
  let declared ← j.getObjValAs? (List Nat) "declared"
  let some goal := fromTables ts a b root declared | throw "invalid Boolean DAG or axiom root"
  return goal

def Valid (q : Goal) : Prop := ∀ atom : Assignment,
  (∀ i ∈ q.declared, evaluate q atom i = true) → evaluate q atom q.root = true

def check (q : Goal) (ls os : Array UInt64) (tag : UInt8) (bytes : ByteArray) : Bool :=
  tag == refutationTag && valid q && decide (LRAT.clauses ls os = negated q) &&
    LRAT.accepts ls os bytes

theorem check_sound {q : Goal} {ls os : Array UInt64} {tag : UInt8} {bytes : ByteArray}
    (h : check q ls os tag bytes = true) : Valid q := by
  simp only [check, Bool.and_eq_true_iff, decide_eq_true_eq] at h
  apply exact_goal q h.1.1.2
  intro a
  have unsat := LRAT.accepts_sound h.2 a
  simpa only [LRAT.evalFlat, h.1.2, holds] using unsat

-- The same bytes can prove p from the explicit axiom p, but cannot prove p
-- unconditionally, either with the old CNF or with the regenerated one.
private def assumption : Goal := ⟨#[.atom], 0, [0]⟩
private def unitConflict : ByteArray := ⟨#[97,6,0,2,4,0]⟩
#guard check assumption #[2,3] #[0,1,2] refutationTag unitConflict
#guard !check {assumption with declared := []} #[2,3] #[0,1,2] refutationTag unitConflict
#guard !check {assumption with declared := []} #[3] #[0,1] refutationTag unitConflict

end Vesper.Kernel.GoalInput
