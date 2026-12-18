namespace Lookup.Vesper.InternerProof

/-- The emitted boundary check accepts any non-continuation byte.
Bytes starting with five one bits would be invalid leaders. No character
encoding contributes such a byte. -/
theorem utf8_byte_bound (c : Char) (b : UInt8) (entry : b ∈ String.utf8EncodeChar c) :
    b.toNat < 248 := by
  unfold String.utf8EncodeChar at entry
  dsimp only at entry
  repeat' first | split at entry
  all_goals
    simp only [List.mem_cons, List.not_mem_nil, or_false] at entry
    repeat' first | subst b | rcases entry with h | entry
    all_goals rw [UInt8.toNat_ofNat']; omega

theorem source_byte_bound (s : String) (i : Nat) (inside : i < s.toByteArray.size) :
    s.toByteArray[i].toNat < 248 := by
  suffices ∀ l : List Char, ∀ j, ∀ h : j < l.utf8Encode.size, (l.utf8Encode[j]'h).toNat < 248 by
    have h := this s.toList
    rw [String.utf8Encode_toList] at h
    exact h i inside
  intro l
  induction l with
  | nil => simp
  | cons c cs ih =>
    rw [List.utf8Encode_cons]
    intro j h
    by_cases first : j < [c].utf8Encode.size
    · rw [ByteArray.getElem_append_left first]
      simp only [List.utf8Encode_singleton, List.getElem_toByteArray]
      exact utf8_byte_bound c _ (List.getElem_mem _)
    · rw [ByteArray.getElem_append_right (Nat.le_of_not_lt first)]
      exact ih _ _

theorem leader_exact (b : UInt8) (upper : b.toNat < 248) :
    b &&& 192 ≠ 128 ↔ b.IsUTF8FirstByte := by
  have table : ∀ h l : Fin 16, let x := (16 * h.val + l.val).toUInt8
                  x.toNat < 248 → (x &&& 192 ≠ 128 ↔ x.IsUTF8FirstByte) := by decide
  have sub := table ⟨b.toNat / 16, by omega⟩ ⟨b.toNat % 16, by omega⟩
  dsimp only at sub
  have back : b.toNat.toUInt8 = b := UInt8.toNat_inj.mp (Nat.mod_eq_of_lt b.toNat_lt)
  rw [Nat.div_add_mod, back] at sub
  exact sub upper

theorem emitted_boundary (s : String) (fit : s.utf8ByteSize < 2^64) (i : UInt64) :
    «Str::is_char_boundary» s i = true ↔ String.Pos.Raw.IsValid s ⟨i.toNat⟩ := by
  have atEnd : i = s.utf8ByteSize.toUInt64 ↔ i.toNat = s.utf8ByteSize := by
    rw [← UInt64.toNat_inj, show s.utf8ByteSize.toUInt64.toNat = s.utf8ByteSize from
      Nat.mod_eq_of_lt fit]
  rw [String.Pos.Raw.isValid_iff_isUTF8FirstByte, String.Pos.Raw.ext_iff]
  simp only [«Str::is_char_boundary», «$block_Str::is_char_boundary_0», beq_iff_eq, atEnd]
  by_cases last : i.toNat = s.utf8ByteSize
  · rw [ite_eq_left last]
    exact iff_of_true rfl (.inl last)
  rw [ite_eq_right last, or_iff_right (show i.toNat ≠ s.rawEndPos.byteIdx from last)]
  simp only [«$block_Str::is_char_boundary_2»]
  by_cases inside : i.toNat < s.toUTF8.data.size
  · rw [getElem?_pos s.toUTF8.data i.toNat inside]
    have good := leader_exact _ (source_byte_bound s i.toNat inside)
    constructor
    · intro accepted
      refine ⟨inside, good.mp ?_⟩
      exact bne_iff_ne.mp accepted
    · rintro ⟨h, ok⟩
      exact bne_iff_ne.mpr (good.mpr ok)
  · rw [getElem?_neg s.toUTF8.data i.toNat inside]
    exact iff_of_false (by change false ≠ true; decide) (fun ⟨h,_⟩ => inside h)

theorem string_boundary (s : String) (fit : s.utf8ByteSize < 2^64) (i : UInt64) :
    «String::is_char_boundary» s i = true ↔ String.Pos.Raw.IsValid s ⟨i.toNat⟩ := by
  exact emitted_boundary s fit i

/-- Both endpoints, including the end of the source, are checked.
The conversion uses byte positions and therefore needs no conversion
from code-point indices even for non-ASCII tokens. -/
def accepted (s : String) (a b : UInt64) : Prop :=
  a ≤ b ∧ «Str::is_char_boundary» s a = true ∧ «Str::is_char_boundary» s b = true

theorem accepted_iff (s : String) (fit : s.utf8ByteSize < 2^64) (a b : UInt64) :
    accepted s a b ↔ ∃ word, SliceText s a b word := by
  rw [accepted, emitted_boundary _ fit, emitted_boundary _ fit]
  constructor
  · rintro ⟨order, left, right⟩
    let start : s.Pos := ⟨⟨a.toNat⟩, left⟩
    let stop : s.Pos := ⟨⟨b.toNat⟩, right⟩
    let word := String.extract start stop
    refine ⟨word, left, right, order,
      (String.Pos.Raw.isValid_iff_isValidUTF8_extract_zero.mp right).1, ?_⟩
    rw [← ByteArray.data_extract]
    change String.fromUTF8? (s.toByteArray.extract start.offset.byteIdx stop.offset.byteIdx)
      = some word
    rw [← String.toByteArray_extract (b := start) (e := stop)]
    rw [String.fromUTF8?, dite_eq_left word.isValidUTF8]
    rfl
  · rintro ⟨word, left, right, order, _⟩
    exact ⟨order, left, right⟩

theorem rejected_no_call (s : String) (fit : s.utf8ByteSize < 2^64)
    {tokens : Tokens} {map : Array UInt32} {i a b : UInt64}
    (branch : token_name tokens map i = TokenName.TokenSourceRange a b)
    (rejected : ¬ accepted s a b) (t : Interner) (id : UInt32) (u : Interner) :
    ¬ SourceCall s tokens map i t id u := by
  rintro ⟨x, y, word, dispatch, slice, _⟩
  rw [branch] at dispatch
  obtain ⟨rfl, rfl⟩ := TokenName.TokenSourceRange.inj dispatch
  exact rejected ((accepted_iff s fit _ _).mpr ⟨word, slice⟩)

theorem slice_bytes {s word : String} {a b : UInt64} (slice : SliceText s a b word) :
    word.toUTF8.data = s.toUTF8.data.extract a.toNat b.toNat ∧
    word.toUTF8.data.size = b.toNat - a.toNat := by
  have decoded := slice.2.2.2.2
  unfold String.fromUTF8? at decoded
  split at decoded
  · have bytes : word.toUTF8.data = s.toUTF8.data.extract a.toNat b.toNat := by
      rw [← Option.some.inj decoded]
      rfl
    exact ⟨bytes, by rw [bytes, Array.size_extract, Nat.min_eq_left slice.2.2.2.1]⟩
  · contradiction

/-- Under the interner's count and byte bounds, the emitted checks
characterize when the source arm can register a token, and the returned
symbol names exactly the source byte interval. -/
theorem accepted_registration {t : Interner} {prior : List String} (reg : Registered t prior)
    (s : String) (fit : s.utf8ByteSize < 2^64)
    {tokens : Tokens} {map : Array UInt32} {i a b : UInt64}
    (branch : token_name tokens map i = TokenName.TokenSourceRange a b)
    (count : t.hashes.size + 1 < 2^32)
    (query : b.toNat - a.toNat + 8 < 2^64)
    (width : t.text.toUTF8.data.size + (b.toNat - a.toNat) < 2^64) :
    accepted s a b ↔ ∃ word id u,
      SourceCall s tokens map i t id u ∧ SliceText s a b word ∧
      Added t [word] u ∧ Registered u (prior ++ [word]) ∧
      id.toNat = (prior ++ [word]).eraseDups.idxOf word ∧
      Named u (s.toUTF8.data.extract a.toNat b.toNat) id := by
  constructor
  · intro ok
    obtain ⟨word, slice⟩ := (accepted_iff _ fit _ _).mp ok
    obtain ⟨bytes, length⟩ := slice_bytes slice
    rw [← length] at query width
    obtain ⟨id, u, put, _, present, _⟩ := intern_exact t word reg.1 count query width
    obtain ⟨next, index⟩ := registered_step reg count query width put
    exact ⟨word, id, u, ⟨a, b, word, branch, slice, register_text_exact put⟩,
      slice, .step count query width put (.done _), next, index, bytes ▸ present⟩
  · rintro ⟨word, id, u, call, _⟩
    exact Classical.byContradiction (fun bad => rejected_no_call s fit branch bad t id u call)

end Lookup.Vesper.InternerProof
