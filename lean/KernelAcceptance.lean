import KernelReceiptStream

/-! The user-facing receipt auditor checks a heterogeneous stream of requests
regenerated independently of the evidence. For every Boolean goal record, its
success entails the caller's precise root under exactly the declared axioms.
No property of the lookup key or cryptographic hash occurs in the conclusion. -/
namespace Vesper.Kernel.Acceptance

theorem accepted_exact_obligation {expected : List Stream.Expected} {bytes key : ByteArray}
    {q : Obligation.Goal} {ls os : Array UInt64} (accepted : Stream.check expected bytes = true)
    (requested : Frame.Request.mk key (Stream.Claim.goal q ls os) ∈ expected)
    (atom : Obligation.Assignment)
    (declared : ∀ i ∈ q.declared, Obligation.evaluate q atom i = true) :
    Obligation.evaluate q atom q.root = true :=
  Stream.check_sound accepted _ requested atom declared

end Vesper.Kernel.Acceptance
