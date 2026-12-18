import WalExtracted
import WalSafety

namespace Vesper.WalSafety.SingleSlot

private theorem widen (v : UInt8) : UInt64.ofInt (.ofNat v.toNat) = v.toUInt64 := by
  have table : ∀ i : Fin 256, UInt64.ofInt (.ofNat i.val) = (UInt8.ofNat i.val).toUInt64 := by
    decide +kernel
  simpa using table ⟨v.toNat, v.toNat_lt⟩

private theorem check (p tag : UInt8) :
    validate_crc ⟨p, tag⟩ = (crc p == tag) := by
  have step : crc_step = wideStep := by
    funext v
    simp [crc_step, wideStep]
    split <;> rfl
  change (crc_nibble (crc_nibble (UInt64.ofInt (.ofNat p.toNat))) ==
    UInt64.ofInt (.ofNat tag.toNat)) = _
  rw [widen, widen]
  have nibble (x : UInt64) :
      crc_nibble x = crc_step (crc_step (crc_step (crc_step x))) := by rfl
  have byte (f : UInt64 → UInt64) (v : UInt64) :
      f (f (f (f (f (f (f (f v))))))) = Nat.repeat f 8 v := rfl
  rw [nibble, nibble, step, byte wideStep]
  apply Bool.eq_iff_iff.mpr
  simp only [beq_iff_eq, crc_correspondence]

private def brokerOf (s : State) : Vesper.Broker := ⟨s.index, s.metrics, s.config⟩

private def storageOf (s : State) (fail : Bool) : Vesper.Storage :=
  ⟨⟨s.active, s.slot, s.releasedPage, s.pinned⟩,
   s.recycledPayload, s.flushed, s.recycled, fail⟩

private def resultOf : Outcome → Except Vesper.IoError UInt64
  | .badCrc => .error .BadCrc
  | .overflow => .error .Overflow
  | .flush => .error .Flush
  | .ok slot => .ok slot

theorem emitted_append (s : State) (p tag : UInt8) (fail : Bool) :
    append_batch (brokerOf s) s.config
      (storageOf s fail) ⟨p, tag⟩ =
    (resultOf (append s p tag fail).2, brokerOf (append s p tag fail).1,
      storageOf (append s p tag fail).1 fail) := by
  have maximum : max_count = (18446744073709551615 : UInt64) := by rfl
  have cast : UInt64.ofInt ↑p.toNat = p.toUInt64 := widen p
  by_cases hc : crc p = tag <;> by_cases hm : s.metrics = 18446744073709551615 <;> cases fail <;>
    simp [append_batch, check, append, commit, brokerOf, storageOf, hc, hm, «WriteTxn::abort», «WriteTxn::commit»,
      release_slice, begin_txn, recycle_batch, resultOf, recycle, release, maximum, cast]

private abbrev Frame := Vesper.Broker × Vesper.Storage
private abbrev Answer := Except Vesper.IoError UInt64 × Frame
private abbrev Handler := HandlerCPS (Unit × Frame) Answer Option

-- Observe the frame synchronized before a raise, even when the return
-- continuation is discarded. This handler records both success and failure.
def handled (s : State) (p tag : UInt8) (fail : Bool) : Option Answer :=
  letI : Effect_Fail Vesper.IoError Handler :=
    ⟨fun e _ st => some (.error e, st.2)⟩
  append_or_fail (m := Handler)
    (brokerOf s) (storageOf s fail) ⟨p, tag⟩
    (fun frame k st => k () (st.1, frame))
    (fun result _ => some (.ok result.1, result.2))
    ((), brokerOf s, storageOf s fail)

private theorem preserved_config (s : State) (p tag : UInt8) (fail : Bool) :
    (append s p tag fail).1.config = s.config := by
  unfold append
  split
  · rfl
  split
  · rfl
  cases fail <;> rfl

theorem emitted_handler (s : State) (p tag : UInt8) (fail : Bool) :
    handled s p tag fail =
    some (resultOf (append s p tag fail).2, brokerOf (append s p tag fail).1,
      storageOf (append s p tag fail).1 fail) := by
  have eq := emitted_append s p tag fail
  simp only [handled, append_or_fail]
  simp only [show (brokerOf s).config = s.config by rfl, eq]
  have contract := preserved_config s p tag fail
  generalize append s p tag fail = pair at contract ⊢
  rcases pair with ⟨t, outcome⟩
  have config : t.config = s.config := contract
  cases outcome <;> simp only [brokerOf, config] <;> rfl

theorem emitted_examples : Vesper.main = 0 := by decide +kernel

#print axioms emitted_examples
#print axioms emitted_append
#print axioms emitted_handler

end Vesper.WalSafety.SingleSlot
