namespace Vesper.ClifCastProof

theorem extracted_w (x : UInt32) : (Vesper.w x).toBitVec = x.toBitVec.setWidth 64 := by
  exact WordCastWire.widenCast64 x

theorem extracted_n32 (x : UInt64) : (Vesper.n32 x).toBitVec = x.toBitVec.setWidth 32 := by
  exact WordCastWire.narrowCast32 x

theorem extracted_w_wire (x : UInt32) (index : Nat) :
    WordCastWire.castWire 32 64 x.toBitVec.getLsbD index = (Vesper.w x).toBitVec.getLsbD index := by
  rw [extracted_w]
  exact WordCastWire.castWire_matches_setWidth x.toBitVec 64 index

theorem extracted_n32_wire (x : UInt64) (index : Nat) :
    WordCastWire.castWire 64 32 x.toBitVec.getLsbD index = (Vesper.n32 x).toBitVec.getLsbD index := by
  rw [extracted_n32]
  exact WordCastWire.castWire_matches_setWidth x.toBitVec 32 index

end Vesper.ClifCastProof
