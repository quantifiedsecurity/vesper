import KernelReceiptMain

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

open Vesper.ReceiptModel

/-- A model encoded for one-based wire variables satisfies exactly the
zero-based CNF evaluated by the refutation checker. Literal zero and one
are excluded before subtracting one from the encoded variable. -/
theorem model_evaluates {variables : Nat} {ls os : Array UInt64} {bits : List Nat}
    (accepted : acceptModel variables (ls.toList.map UInt64.toNat)
      (os.toList.map UInt64.toNat) bits = true) :
    LRAT.evalFlat ls os (fun i => valuation bits (i+1)) = true := by
  have sat := acceptModel_sound accepted
  simp only [acceptModel, Bool.and_eq_true, List.all_eq_true, decide_eq_true_eq] at accepted
  have bounds := accepted.1.2
  apply List.all_eq_true.mpr
  intro clause mem
  obtain ⟨⟨lo,hi⟩, pair, rfl⟩ := List.mem_map.mp mem
  have adjacent : (lo.toNat,hi.toNat) ∈
      (os.toList.map UInt64.toNat).zip (os.toList.map UInt64.toNat).tail := by
    rw [← List.map_tail, List.zip_map]
    apply List.mem_map.mpr
    refine ⟨(lo,hi), ?_, rfl⟩
    rw [List.zip_eq_zipWith, List.zipWith_eq_zipWithTR]
    exact pair
  obtain ⟨i, literal, low, high, atIndex, value⟩ := sat _ _ adjacent
  have inRange := (bounds _ (List.mem_of_getElem? atIndex)).1
  rw [List.getElem?_map] at atIndex
  obtain ⟨w, wire, rfl⟩ := Option.map_eq_some_iff.mp atIndex
  have found : w ∈ (ls.extract lo.toNat hi.toNat).toList := by
    apply List.mem_of_getElem? (i := i - lo.toNat)
    rw [Array.toList_extract, List.extract, List.getElem?_take_of_lt (by omega),
      List.getElem?_drop, Nat.add_sub_of_le low]
    exact wire
  apply List.any_eq_true.mpr
  refine ⟨LRAT.literal w, List.mem_map_of_mem found, ?_⟩
  have shift : w.toNat / 2 - 1 + 1 = w.toNat / 2 := by omega
  simp only [LRAT.literal, shift, beq_iff_eq]
  exact Bool.eq_iff_iff.mpr (by simpa using value)


/-- Families with two possible verdicts. Keys and proofs are deliberately
absent from this relation. A word graph, datatype arena, integer matrix or
flat formula is supplied by the client and is identical on the two sides. -/
inductive Opposite : Stream.Claim → Stream.Claim → Prop where
  | cnf (vars : Nat) (ls os : Array UInt64) : Opposite (.model vars ls os) (.refutation ls os)
  | integer (cols rows) : Opposite (.integerModel cols rows) (.integer cols rows)
  | datatype (q ds) : Opposite (.datatypeModel q ds) (.datatype q)
  | word (q) : Opposite (.word q true) (.word q false)

private theorem accepted_payload {key bytes : ByteArray} {claim : Stream.Claim}
    {qs : List Stream.Expected} {pos : Nat}
    (trace : Frame.Replay Stream.accepts bytes pos qs)
    (asked : Frame.Request.mk key claim ∈ qs) :
    ∃ tag payload, Stream.accepts claim tag payload = true := by
  induction trace with
  | finished => contradiction
  | next _ ok _ ih =>
    rcases List.mem_cons.mp asked with rfl | later
    · exact ⟨_, _, ok⟩
    · exact ih later

/-- Even across distinct streams with different keys and other unrelated
records, accepted models and refutations for the same query cannot coexist. -/
theorem accepted_excludes_refutation {qs rs : List Stream.Expected}
    {models proofs k₁ k₂ : ByteArray} {model refutation : Stream.Claim}
    (opposite : Opposite model refutation)
    (left : Stream.check qs models = true)
    (modelRequest : Frame.Request.mk k₁ model ∈ qs)
    (proofRequest : Frame.Request.mk k₂ refutation ∈ rs) :
    Stream.check rs proofs = false := by
  apply Bool.eq_false_iff.mpr
  intro right
  have no := Stream.check_sound right _ proofRequest
  change refutation.Valid at no
  obtain ⟨tag, payload, ok⟩ := accepted_payload (Frame.check_trace left) modelRequest
  have yes := Stream.accepts_sound _ _ _ ok
  cases opposite with
  | cnf vars ls os =>
    simp only [Stream.accepts, Bool.and_eq_true] at ok
    have sat := model_evaluates (ls := ls) (os := os) ok.2
    exact Bool.noConfusion (sat.symm.trans (no _))
  | integer cols rows =>
    obtain ⟨point, sat⟩ := yes
    exact no point sat
  | datatype q ds =>
    obtain ⟨m, _, sat⟩ := Datatype.InhabitedQuery.model yes
    exact no m sat
  | word q =>
    simp only [Stream.Claim.Valid, WordAIG.Valid, ite_true, Bool.false_eq_true, ite_false] at yes no
    obtain ⟨input, sat⟩ := yes
    exact Bool.noConfusion (sat.symm.trans (no input))


private theorem checkBytes_replays {text : String} {m : CLI.Manifest} {manifest receipt pins : ByteArray}
    (decoded : String.fromUTF8? manifest = some text) (parsed : CLI.parseManifest text = .ok m)
    (ok : CLI.checkBytes manifest receipt pins = true) :
    Stream.check m.obligations receipt = true := by
  unfold CLI.checkBytes at ok
  split at ok <;> try contradiction
  simp only [decoded, parsed, CLI.verify, Bool.and_eq_true] at ok
  exact ok.2

/-- This result applies at the exported component boundary. It requires
only that the caller's manifests parse and name opposite claims, without
requiring any relationship between keys, pins, proofs or other records. -/
theorem component_verdicts_disjoint {leftText rightText : String} {m n : CLI.Manifest}
    {models proofs leftManifest rightManifest leftPins rightPins k₁ k₂ : ByteArray}
    {model refutation : Stream.Claim}
    (leftBytes : String.fromUTF8? leftManifest = some leftText)
    (rightBytes : String.fromUTF8? rightManifest = some rightText)
    (left : CLI.parseManifest leftText = .ok m)
    (right : CLI.parseManifest rightText = .ok n)
    (opposite : Opposite model refutation)
    (modelRequest : Frame.Request.mk k₁ model ∈ m.obligations)
    (proofRequest : Frame.Request.mk k₂ refutation ∈ n.obligations)
    (ok : CLI.checkBytes leftManifest models leftPins = true) :
    CLI.checkBytes rightManifest proofs rightPins = false := by
  apply Bool.eq_false_iff.mpr
  intro other
  have rejected := accepted_excludes_refutation (proofs := proofs) opposite
    (checkBytes_replays leftBytes left ok) modelRequest proofRequest
  exact Bool.noConfusion (rejected.symm.trans (checkBytes_replays rightBytes right other))


end Vesper.Kernel.Acceptance
