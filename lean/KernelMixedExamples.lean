import KernelMixedReceipt

namespace Vesper.Kernel.Mixed.Examples

-- The caller asserts t ≠ t in its input clause. The sole theory lemma is
-- t = t by reflexivity, permitting a RUP conflict on clauses one and two.
private def q : Query :=
  ⟨[[3]], #[⟨7, []⟩], #[⟨1, 0, 0, [], 0⟩], 0, #[none], false⟩

private def payload (literal rule fromTerm toTerm : UInt8) : ByteArray :=
  let fields : List UInt8 := [0, 1, 1,literal, 1,rule, 1,fromTerm, 1,toTerm,
    1,0, 1,0, 0, 1,1, 1,0]
  let header := fields.flatMap fun n => [n,0,0,0,0,0,0,0]
  ⟨(header ++ [97,6,0,2,4,0]).toArray⟩

#guard check q (payload 2 0 0 0)
#guard !check q (payload 0 0 0 0)  -- variable zero may not alias the first atom
#guard !check q (payload 4 0 0 0)  -- receipt cannot add an undeclared atom
#guard !check q (payload 2 1 0 0)  -- an assumption needs a negative source literal
#guard !check q (payload 2 0 1 1)  -- the term table is external
#guard !check {q with clauses := [[2]]} (payload 2 0 0 0)

end Vesper.Kernel.Mixed.Examples
