import Init.Data.BitVec.Lemmas

namespace Vesper.WordCastWire

/-- The unsigned cast retains low wires and fills new high wires with false. -/
def castWire (sourceWidth targetWidth : Nat) (read : Nat → Bool) (index : Nat) : Bool :=
  if index < min sourceWidth targetWidth then read index else false

theorem castWire_matches_setWidth (word : BitVec sourceWidth) (targetWidth index : Nat) :
    castWire sourceWidth targetWidth word.getLsbD index =
      (word.setWidth targetWidth).getLsbD index := by
  rw [BitVec.getLsbD_setWidth]
  by_cases source : index < sourceWidth
  · simp [castWire, Nat.lt_min, source]
  · have clear := BitVec.getLsbD_of_ge word index (Nat.le_of_not_gt source)
    simp [castWire, clear]

theorem widen_narrow_roundtrip (word : BitVec 32) :
    (word.setWidth 64).setWidth 32 = word := by
  rw [BitVec.setWidth_setWidth_of_le word (by decide : 32 ≤ 64), BitVec.setWidth_eq]

theorem narrowCast32 (x : UInt64) :
    (UInt32.ofInt (Int.ofNat x.toNat)).toBitVec = x.toBitVec.setWidth 32 := by
  apply BitVec.eq_of_toNat_eq
  simp only [UInt32.ofInt, UInt32.toBitVec_ofNat', BitVec.toNat_ofNat, BitVec.toNat_setWidth, UInt64.toNat_toBitVec]
  change (((x.toNat : Int) % 2 ^ 32).toNat % 2 ^ 32) = _
  rw [Int.toNat_emod (Int.natCast_nonneg _) (by decide)]
  exact Nat.mod_mod _ _

theorem widenCast64 (x : UInt32) :
    (UInt64.ofInt (Int.ofNat x.toNat)).toBitVec = x.toBitVec.setWidth 64 := by
  have fits : (x.toNat : Int) < 2 ^ 64 := by
    have bound := x.toNat_lt
    omega
  unfold UInt64.ofInt
  change (UInt64.ofNat (((x.toNat : Int) % 2 ^ 64).toNat)).toBitVec = _
  rw [Int.emod_eq_of_lt (Int.natCast_nonneg _) fits, Int.toNat_natCast,
    UInt64.toBitVec_ofNat']
  apply BitVec.eq_of_toNat_eq
  rw [BitVec.toNat_setWidth_of_le (by decide), UInt32.toNat_toBitVec, BitVec.toNat_ofNat]
  exact Nat.mod_eq_of_lt (Nat.lt_trans x.toNat_lt (by decide))

/-- A signed cast retains low wires and copies the source sign to new high wires. -/
def signedCastWire (sourceWidth targetWidth : Nat) (read : Nat → Bool) (index : Nat) : Bool :=
  decide (index < targetWidth) &&
    if index < sourceWidth then read index else read (sourceWidth - 1)

theorem signedCastWire_matches_signExtend (word : BitVec sourceWidth) (targetWidth index : Nat) :
    signedCastWire sourceWidth targetWidth word.getLsbD index =
      (word.signExtend targetWidth).getLsbD index := by
  rw [BitVec.getLsbD_signExtend, BitVec.msb_eq_getLsbD_last]
  rfl

end Vesper.WordCastWire
