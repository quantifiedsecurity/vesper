import KernelAcceptance
import SortPartitionSource

/-! Connect the Coma DAG emitted for the range fold in is_sorted to the
source-level scan. This checks the actual gate construction, including
the polarity of the predicate, the choice of suffix and the empty axiom
list. It does not assume that an arbitrary manifest describes that DAG. -/
namespace Vesper.SortAdjacencyReceipt

open Kernel Kernel.Obligation SortPartitionSource

-- Coma represents a branch by joining the two guarded continuations.
private def select (ns : Array Node) (test left right : Nat) : Array Node :=
  let neg := ns.push (.neg test)
  let yes := neg.push (.implies test left)
  let no := yes.push (.implies ns.size right)
  no.push (.conj neg.size yes.size)

private def less : Nat := 0
private def rest : Nat := 1
private def yes : Nat := 2
private def no : Nat := 3

def adjacentGoal (negated : Bool) : Goal :=
  let atoms : Array Node := #[.atom, .atom, .atom, .atom]
  let suffix := select atoms rest yes no
  let actual := if negated then select suffix less no (suffix.size - 1)
                else select suffix less (suffix.size - 1) no
  let ordered := select actual less no yes
  let expected := select ordered rest (ordered.size - 1) no
  let forward := expected.push (.implies (actual.size - 1) (expected.size - 1))
  let reverse := forward.push (.implies (expected.size - 1) (actual.size - 1))
  let same := reverse.push (.conj expected.size forward.size)
  let every := same.push (.implies less less)
  let opposite := every.push (.neg same.size)
  let query := opposite.push (.implies same.size reverse.size)
  ⟨query, opposite.size, []⟩

private def pairAssignment (i : Nat) : Bool := i == rest || i == yes

private theorem unnegated_pair :
    evaluate (adjacentGoal false) pairAssignment (adjacentGoal false).root = false := by
  decide +kernel

theorem accepted_observations {negated : Bool} {qs : List Stream.Expected}
    {bytes key : ByteArray} {ls os : Array UInt64}
    (accepted : Stream.check qs bytes = true)
    (asked : Frame.Request.mk key (Stream.Claim.goal (adjacentGoal negated) ls os) ∈ qs) :
    AdjacentObservations negated := by
  apply (adjacent_observations negated).mpr
  cases negated with
  | true => rfl
  | false =>
    have sat := Acceptance.accepted_exact_obligation accepted asked pairAssignment
      (by simp [adjacentGoal])
    exact Bool.noConfusion (unnegated_pair.symm.trans sat)

theorem accepted_sorted_scan {negated : Bool} {qs : List Stream.Expected}
    {bytes key : ByteArray} {ls os : Array UInt64}
    (accepted : Stream.check qs bytes = true)
    (asked : Frame.Request.mk key (Stream.Claim.goal (adjacentGoal negated) ls os) ∈ qs)
    (cmp : α → α → Ordering) (n : Nat) (view : Nat → α) (fit : n < UInt64.size) :
    sortedScan cmp n view negated = true ↔
      ∀ i, 0 < i → i < n → cmp (view i) (view (i - 1)) ≠ .lt :=
  sorted_scan (accepted_observations accepted asked) cmp n view fit

end Vesper.SortAdjacencyReceipt
