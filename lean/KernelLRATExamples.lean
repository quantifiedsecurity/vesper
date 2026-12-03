import KernelLRAT

/-! Replays use actual binary records, including the signed field identifying
a RAT resolution target. All literals and offsets are in Vesper's flat format. -/
namespace Vesper.Kernel.LRAT.Examples

private def lits : Array UInt64 := #[2, 3, 5, 2]
private def offsets : Array UInt64 := #[0, 1, 2, 4]
private def bytes (data : Array UInt8) : ByteArray := ⟨data⟩

-- Input clauses x, ¬x, and ¬y ∨ x. Add y at sparse ID 10 as a RAT with
-- target 3 and hint 1, delete x, then use the new y to derive the empty
-- clause at sparse ID 12. Removing the RAT inference breaks the final chain.
private def ratAndDelete : ByteArray := bytes #[
  97,20,4,0,7,2,0, 100,2,0, 97,24,0,20,6,4,0]

#guard acceptsMixed lits offsets ratAndDelete == true
#guard accepts lits offsets ratAndDelete == false

-- Flip the input's negative unit, making the exact input satisfiable.
#guard acceptsMixed #[2, 2, 5, 2] offsets ratAndDelete == false
-- Change clause boundaries, leaving the literal bytes untouched.
#guard acceptsMixed lits #[0, 2, 3, 4] ratAndDelete == false
-- Truncate a clause, invent a variable zero, or truncate a large literal.
#guard acceptsMixed lits #[0, 1, 2, 3] ratAndDelete == false
#guard acceptsClauses [[0], [3], [5, 2]] ratAndDelete == false
#guard acceptsClauses [[2^64 + 2], [3], [5, 2]] ratAndDelete == false

-- Dropping the resolution group leaves the opposite pivot uncovered.
#guard acceptsMixed lits offsets (bytes #[
  97,20,4,0,0, 100,2,0, 97,24,0,20,6,4,0]) == false
-- Use the deleted ID 1, or an ID 4 which never appeared.
#guard acceptsMixed lits offsets (bytes #[
  97,20,4,0,7,2,0, 100,2,0, 97,24,0,2,4,0]) == false
#guard acceptsMixed lits offsets (bytes #[
  97,20,4,0,7,2,0, 100,2,0, 97,24,0,8,6,4,0]) == false
-- Reusing ID 10 at the final step or appending another record both fail.
#guard acceptsMixed lits offsets (bytes #[
  97,20,4,0,7,2,0, 100,2,0, 97,20,0,20,6,4,0]) == false
#guard acceptsMixed lits offsets (ratAndDelete ++ bytes #[100,4,0]) == false

-- From x, ¬x ∨ y and ¬y derive y at ID 10, delete x, then refute using
-- y and ¬y. Both packaged RUP entry points recheck this exact byte stream.
private def rupAndDelete := bytes #[
  97,20,4,0,2,4,0, 100,2,0, 97,24,0,20,6,0]
#guard accepts #[2, 3, 4, 5] #[0, 1, 3, 4] rupAndDelete
#guard acceptsClauses [[2], [3,4], [5]] rupAndDelete
-- The nonfalsified duplicate y in the second clause is one distinct unit.
#guard acceptsClauses [[2], [3,4,4], [5]] rupAndDelete
-- The hint after a conflict, a satisfied hint, and a second pending unit
-- are each rejected by the same per-occurrence rule as the Vesper checker.
#guard !acceptsClauses [[2], [3,4], [5]] (bytes #[
  97,20,4,0,2,4,6,0, 100,2,0, 97,24,0,20,6,0])
#guard !acceptsClauses [[2], [2,4], [5]] rupAndDelete
#guard !acceptsClauses [[2], [3,4,6], [5]] rupAndDelete
-- Fast RUP checks the last addition and validates subsequent deletions.
-- A previously derived empty clause is live and can be used as a hint.
#guard acceptsClauses [[2],[3]] (bytes #[97,6,0,2,4,0, 100,6,0])
#guard !acceptsClauses [[2],[3]] (bytes #[97,6,0,2,4,0, 100,8,0])
#guard acceptsClauses [[2],[3]] (bytes #[97,6,0,2,4,0, 97,8,0,6,0])

end Vesper.Kernel.LRAT.Examples
