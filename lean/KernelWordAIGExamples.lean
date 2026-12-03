import KernelWordAIG

/-! The original root depends on x and an intermediate x ∧ x. Its support
has just one input even when the original graph has many primary inputs. In
both cases the producer rewrites the root, drops the now-dead gates and adds
a checked unit for the complementary first gate. -/
namespace Vesper.Kernel.WordAIG.Examples

-- Source graph: z = x ∧ ¬x, t = x ∧ x, r = x ∧ ¬t. Fields root and reduced
-- use zero-based indices internally; these Wire literals correspond to +r/+z.
private def zero : Query := {
  inputs := 1
  gates := #[((0,true),(0,false)), ((0,true),(0,true)), ((0,true),(2,false))]
  root := (3,true), reduced := (1,true), variables := 2
  literals := #[5,2, 5,3, 4,3,2, 4, 5], offsets := #[0,2,4,7,8,9]
}
private def proofBytes : ByteArray := ⟨#[97,12,0,8,10,0]⟩
#guard check zero false proofBytes

private def one : Query := { zero with
  root := (3,false), reduced := (1,false)
  literals := #[5,2, 5,3, 4,3,2, 5, 5] }
#guard check one true ⟨#[0,0]⟩
#guard check one true ⟨#[1,0]⟩
#guard !check one true ⟨#[1,1]⟩

-- Same refutation and same CNF, but change the original root to x, flip
-- a dead (after rewriting) gate or substitute the signed unit. The claims
-- no longer describe the original query.
#guard !check { zero with root := (0,true) } false proofBytes
#guard !check { zero with gates := zero.gates.set! 1 ((0,false),(0,false)) } false proofBytes
#guard !check { zero with literals := #[5,2, 5,3, 4,3,2, 5, 5] } false proofBytes
#guard !check { zero with literals := #[5,2, 5,3, 4,3,2, 4], offsets := #[0,2,4,7,8] }
  false proofBytes
#guard !check { one with root := (0,true) } true ⟨#[0,0]⟩

end Vesper.Kernel.WordAIG.Examples
