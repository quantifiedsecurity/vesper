namespace Lookup.Vesper.InternerProof

/-- A source header addresses the bytes of the String, and its end
is representable. Scratch reads are arbitrary, including at EOF. -/
structure SourceMemory (s : String) (base : UInt64) (read : UInt64 → UInt8) : Prop where
  fits : base.toNat + s.utf8ByteSize < 2^64
  byte : ∀ (i : UInt64) (h : i.toNat < s.toByteArray.size),
    read (base + i) = s.toByteArray[i.toNat]

variable {s : String} {base : UInt64} {read : UInt64 → UInt8}

theorem memory_boundary (mem : SourceMemory s base read)
    (scratch i : UInt64) (inside : i.toNat ≤ s.utf8ByteSize) :
    boundaryIR s.utf8ByteSize.toUInt64 base i scratch read = true ↔
      String.Pos.Raw.IsValid s ⟨i.toNat⟩ := by
  have size : s.utf8ByteSize.toUInt64.toNat = s.utf8ByteSize :=
    Nat.mod_eq_of_lt (by have := mem.fits; omega)
  have atEnd : i = s.utf8ByteSize.toUInt64 ↔ i.toNat = s.utf8ByteSize := by
    rw [← UInt64.toNat_inj, size]
  rw [String.Pos.Raw.isValid_iff_isUTF8FirstByte, String.Pos.Raw.ext_iff]
  by_cases last : i.toNat = s.utf8ByteSize
  · exact iff_of_true (by simp [boundaryIR, atEnd, last]) (.inl last)
  have h : i.toNat < s.toByteArray.size := Nat.lt_of_le_of_ne inside last
  rw [or_iff_right (show i.toNat ≠ s.rawEndPos.byteIdx from last)]
  simp only [boundaryIR, beq_iff_eq, atEnd, last, ↓reduceIte, mem.byte i h]
  have extend : ∀ b : UInt8, (b.toUInt64 &&& 192 != 128) = (b &&& 192 != 128) := by
    have all : ∀ hi lo : Fin 16, let b := (16 * hi.val + lo.val).toUInt8
                (b.toUInt64 &&& 192 != 128) = (b &&& 192 != 128) := by decide
    intro b
    have bound := b.toNat_lt
    have pair := all ⟨b.toNat / 16, by omega⟩ ⟨b.toNat % 16, by omega⟩
    dsimp only at pair
    rw [Nat.div_add_mod] at pair
    simpa using pair
  simp only [extend]
  have ok := leader_exact _ (source_byte_bound s i.toNat h)
  have ne : i ≠ UInt64.ofNat s.utf8ByteSize := fun e => last (atEnd.mp e)
  constructor
  · intro good
    exact ⟨h, ok.mp (by simpa [ne] using good)⟩
  · rintro ⟨_, good⟩
    simpa [ne] using ok.mpr good

def sliceResult (s : String) (base a b : UInt64) (read : UInt64 → UInt8)
    (first last : UInt64) :=
  sliceIR s.utf8ByteSize.toUInt64 base a b first last read

theorem slice_ir_exact (mem : SourceMemory s base read) (a b first last : UInt64) :
    sliceResult s base a b read first last =
      if a ≤ b ∧ b.toNat ≤ s.utf8ByteSize then
        if «Str::is_char_boundary» s a && «Str::is_char_boundary» s b then
          (0, b - a, 0, base + a)
        else (2, 0, 0, base)
      else (1, 0, 0, base) := by
  have fit : s.utf8ByteSize < 2^64 := by have := mem.fits; omega
  have inside : b ≤ s.utf8ByteSize.toUInt64 ↔ b.toNat ≤ s.utf8ByteSize := by
    rw [UInt64.le_iff_toNat_le, show s.utf8ByteSize.toUInt64.toNat = _ from Nat.mod_eq_of_lt fit]
  by_cases yes : a ≤ b ∧ b.toNat ≤ s.utf8ByteSize
  · have lo := Nat.le_trans (UInt64.le_iff_toNat_le.mp yes.1) yes.2
    simp [sliceResult, sliceIR, inside, yes, memory_boundary mem first a lo,
      memory_boundary mem last b yes.2, emitted_boundary s fit]
    split <;> simp_all
  · simp [sliceResult, sliceIR, inside, yes]

theorem memory_view (mem : SourceMemory s base read) (a b first last : UInt64)
    {word : String} (slice : SliceText s a b word) :
    let view := sliceResult s base a b read first last
    view.1 = 0 ∧ view.2.1.toNat = word.utf8ByteSize ∧ view.2.2.1 = 0 ∧
      SourceMemory word view.2.2.2 read := by
  have fit : s.utf8ByteSize < 2^64 := by have := mem.fits; omega
  have lo := (emitted_boundary _ fit a).mpr slice.1
  have hi := (emitted_boundary _ fit b).mpr slice.2.1
  have order := slice.2.2.1
  have stop : b.toNat ≤ s.utf8ByteSize := slice.2.2.2.1
  have start := UInt64.le_iff_toNat_le.mp order
  obtain ⟨bytes, size⟩ := slice_bytes slice
  change word.utf8ByteSize = _ at size
  rw [slice_ir_exact mem, ite_eq_left ⟨order, stop⟩, lo, hi]
  simp only [Bool.and_self, ↓reduceIte, UInt64.toNat_sub_of_le _ _ order, size, true_and]
  constructor
  · rw [UInt64.toNat_add, size]
    have := mem.fits
    omega
  · intro j bound
    change j.toNat < word.utf8ByteSize at bound
    have full := mem.fits
    have plus : (a + j).toNat = a.toNat + j.toNat := by
      rw [UInt64.toNat_add, Nat.mod_eq_of_lt (by omega)]
    have good : (a + j).toNat < s.toByteArray.size := by
      change (a + j).toNat < s.utf8ByteSize
      omega
    rw [UInt64.add_assoc, mem.byte _ good]
    change s.toUTF8.data[(a+j).toNat] = word.toUTF8.data[j.toNat]
    simp only [bytes, Array.getElem_extract, plus]

theorem memory_accepts (mem : SourceMemory s base read) (a b first last : UInt64) :
    (sliceResult s base a b read first last).1 = 0 ↔ accepted s a b := by
  have fit : s.utf8ByteSize < 2^64 := by have := mem.fits; omega
  rw [slice_ir_exact mem]
  by_cases outer : a ≤ b ∧ b.toNat ≤ s.utf8ByteSize
  · rw [ite_eq_left outer]
    unfold accepted
    simp only [Bool.and_eq_true, outer.1, true_and]
    split <;> simp_all
  · rw [ite_eq_right outer]
    refine iff_of_false (by change (1 : UInt64) ≠ 0; decide) ?_
    intro ok
    obtain ⟨word, slice⟩ := (accepted_iff s fit a b).mp ok
    exact outer ⟨slice.2.2.1, slice.2.2.2.1⟩

theorem memory_registration (mem : SourceMemory s base read)
    {t : Interner} {prior : List String} (reg : Registered t prior)
    {tokens : Tokens} {map : Array UInt32} {i a b : UInt64}
    (branch : token_name tokens map i = TokenName.TokenSourceRange a b)
    (count : t.hashes.size + 1 < 2^32)
    (query : b.toNat - a.toNat + 8 < 2^64)
    (width : t.text.toUTF8.data.size + (b.toNat - a.toNat) < 2^64)
    (first last : UInt64) :
    let view := sliceResult s base a b read first last
    view.1 = 0 ↔ ∃ word id u,
      SourceCall s tokens map i t id u ∧ SliceText s a b word ∧
      SourceMemory word view.2.2.2 read ∧ view.2.1.toNat = word.utf8ByteSize ∧
      view.2.2.1 = 0 ∧ Registered u (prior ++ [word]) ∧
      id.toNat = (prior ++ [word]).eraseDups.idxOf word ∧
      Named u (s.toUTF8.data.extract a.toNat b.toNat) id := by
  have fit : s.utf8ByteSize < 2^64 := by have := mem.fits; omega
  constructor
  · intro ok
    have valid := (memory_accepts mem a b first last).mp ok
    obtain ⟨word, id, u, call, slice, _, registered, index, names⟩ :=
      (accepted_registration reg s fit branch count query width).mp valid
    obtain ⟨_, len, cap, bytes⟩ := memory_view mem a b first last slice
    exact ⟨word, id, u, call, slice, bytes, len, cap, registered, index, names⟩
  · rintro ⟨_, _, _, _, slice, _⟩
    exact (memory_view mem a b first last slice).1

end Lookup.Vesper.InternerProof
