namespace Lookup.Vesper.InternerProof

/-- Live table invariant after initialization or a completed insertion. -/
structure Active (t : Interner) : Prop where
  consistent : Consistent t
  stable : WellIndexed t.slots t.mask t.hashes
  space : t.hashes.size * 2 ≤ t.slots.size
  width : t.hashes.size < 2^32
  count : t.starts.size = t.hashes.size + 1
  last : t.starts[t.hashes.size]? = some t.text.toUTF8.data.size.toUInt64

theorem free_slot {t : Interner} (active : Active t) : t.hashes.size < t.slots.size := by
  obtain ⟨bits, _, len, _⟩ := active.stable.1
  have positive : 0 < t.slots.size := by rw [len]; exact Nat.two_pow_pos _
  have := active.space
  omega

/-- Appending changes only the text, offset and hash arrays.
The slot array and mask here may be the results of a resize. -/
def writeRows (t : Interner) (s : String) (h : UInt64) (slots : Array UInt32)
    (mask : UInt64) : Interner :=
  ⟨t.text ++ s, t.starts.push (t.text ++ s).toUTF8.data.size.toUInt64, t.hashes.push h, slots, mask⟩

theorem text_append (x y : String) :
    (x ++ y).toUTF8.data = x.toUTF8.data ++ y.toUTF8.data := by
  change (x ++ y).toByteArray.data = _
  rw [String.toByteArray_append, ByteArray.data_append]
  rfl

theorem spelled_at (t : Interner) (q : Bytes) (i : Nat) (a b : UInt64)
    (left : t.starts[i]? = some a) (right : t.starts[i+1]? = some b) :
    Spelled t q i ↔ b.toNat = a.toNat + q.size ∧ MatchFrom t.text.toUTF8.data q a.toNat 0 := by
  simp [Spelled, left, right]

theorem row_before (t : Interner) (s : String) (h : UInt64) (slots : Array UInt32)
    (mask : UInt64) (active : Active t) (q : Bytes) (id : UInt32)
    (prior : id.toNat < t.hashes.size) :
    Named (writeRows t s h slots mask) q id ↔ Named t q id := by
  obtain ⟨a, b, left, right, _, range⟩ :=
    active.consistent.1.2 (widen id) (by rw [widen_nat]; exact prior)
  rw [widen_nat] at left right
  have size := active.count
  have inBounds : id.toNat < (writeRows t s h slots mask).hashes.size := by
    simp only [writeRows, Array.size_push]; omega
  rw [Named, Named, and_iff_right prior, and_iff_right inBounds, spelled_at t q _ a b left right,
    spelled_at _ _ _ a b (by simp [writeRows, Array.getElem?_push, show id.toNat ≠ t.starts.size by omega, left])
      (by simp [writeRows, Array.getElem?_push, show id.toNat+1 ≠ t.starts.size by omega, right])]
  simp only [writeRows, text_append]
  apply and_congr_right
  intro len
  constructor
  · intro valid j low top
    have byte := valid j low top
    rwa [Array.getElem?_append_left (by omega)] at byte
  · intro valid j low top
    rw [Array.getElem?_append_left (by omega)]
    exact valid j low top

theorem row_last (t : Interner) (s : String) (h : UInt64) (slots : Array UInt32)
    (mask : UInt64) (active : Active t) (q : Bytes) (id : UInt32)
    (fresh : id.toNat = t.hashes.size)
    (width : t.text.toUTF8.data.size + s.toUTF8.data.size < 2^64) :
    Named (writeRows t s h slots mask) q id ↔ q = s.toUTF8.data := by
  have start : t.text.toUTF8.data.size.toUInt64.toNat = t.text.toUTF8.data.size :=
    Nat.mod_eq_of_lt active.consistent.1.1
  have stop : (t.text.toUTF8.data.size + s.toUTF8.data.size).toUInt64.toNat =
      t.text.toUTF8.data.size + s.toUTF8.data.size := Nat.mod_eq_of_lt width
  have length := active.count
  rw [Named, fresh, and_iff_right (by simp [writeRows])]
  rw [spelled_at _ _ _ t.text.toUTF8.data.size.toUInt64 (t.text ++ s).toUTF8.data.size.toUInt64
    (by simp only [writeRows, Array.getElem?_push, ite_eq_right (show t.hashes.size ≠ t.starts.size by omega), active.last])
    (by simp only [writeRows, Array.getElem?_push, ite_eq_left length.symm])]
  simp only [writeRows, text_append, Array.size_append, start, stop]
  constructor
  · rintro ⟨len, valid⟩
    have eq := (_root_.Vesper.ArenaCorrespondence.bytes_match _ _ _
      (by rw [Array.size_append]; omega)).mpr valid
    rw [Array.extract_append_right, show q.size = s.toUTF8.data.size by omega] at eq
    have take (a : Array UInt8) : a.extract 0 a.size = a := by simp
    rw [take] at eq
    exact eq.symm
  · rintro rfl
    refine ⟨rfl, ?_⟩
    intro j low top
    rw [Array.getElem?_append_right (by omega), Nat.add_sub_cancel_left]

theorem appended_rows (t : Interner) (s : String) (h : UInt64) (slots : Array UInt32)
    (mask : UInt64) (active : Active t)
    (width : t.text.toUTF8.data.size + s.toUTF8.data.size < 2^64)
    (q : Bytes) (id : UInt32) :
    Named (writeRows t s h slots mask) q id ↔
      Named t q id ∨ id.toNat = t.hashes.size ∧ q = s.toUTF8.data := by
  by_cases prior : id.toNat < t.hashes.size
  · rw [row_before _ _ _ _ _ active _ _ prior, or_iff_left (fun x => Nat.ne_of_lt prior x.1)]
  by_cases fresh : id.toNat = t.hashes.size
  · rw [row_last _ _ _ _ _ active _ _ fresh width, or_iff_right (fun x => prior x.1),
      and_iff_right fresh]
  have after : ¬ id.toNat < t.hashes.size + 1 := by omega
  simp only [Named, writeRows, Array.size_push, prior, after, fresh, false_and, or_self]

theorem appended_fits (t : Interner) (s : String) (h : UInt64) (slots : Array UInt32)
    (mask : UInt64) (active : Active t)
    (width : t.text.toUTF8.data.size + s.toUTF8.data.size < 2^64) :
    Fits (writeRows t s h slots mask) := by
  have count := active.count
  refine ⟨by simp only [writeRows, text_append, Array.size_append, width], ?_⟩
  intro i bound
  simp only [writeRows, Array.size_push] at bound
  by_cases prior : i.toNat < t.hashes.size
  · obtain ⟨a, b, left, right, lo, hi⟩ := active.consistent.1.2 i prior
    refine ⟨a, b, ?_, ?_, lo, ?_⟩
    · simp only [writeRows, Array.getElem?_push, ite_eq_right (show i.toNat ≠ t.starts.size by omega), left]
    · simp only [writeRows, Array.getElem?_push, ite_eq_right (show i.toNat+1 ≠ t.starts.size by omega), right]
    · rw [writeRows, text_append, Array.size_append]
      omega
  have fresh : i.toNat = t.hashes.size := by omega
  refine ⟨t.text.toUTF8.data.size.toUInt64, (t.text ++ s).toUTF8.data.size.toUInt64, ?_, ?_, ?_, ?_⟩
  · simp only [writeRows, Array.getElem?_push, ite_eq_right (show t.hashes.size ≠ t.starts.size by omega), fresh, active.last]
  · simp only [writeRows, Array.getElem?_push, ite_eq_left (show i.toNat+1 = t.starts.size by omega)]
  · have start : t.text.toUTF8.data.size.toUInt64.toNat = t.text.toUTF8.data.size :=
      Nat.mod_eq_of_lt active.consistent.1.1
    rw [start, text_append, Array.size_append]
    exact Nat.le_trans (Nat.le_add_right _ _) (Nat.le_of_eq (Nat.mod_eq_of_lt width).symm)
  · simp only [writeRows, text_append, Array.size_append]
    exact Nat.le_of_eq (Nat.mod_eq_of_lt width)

theorem appended_active (t : Interner) (s : String) (h : UInt64) (slots : Array UInt32)
    (mask : UInt64) (active : Active t)
    (width : t.text.toUTF8.data.size + s.toUTF8.data.size < 2^64)
    (fit : t.hashes.size + 1 < 2^32) (hash : HashOf s.toUTF8.data h)
    (newName : ∀ id, ¬ Named t s.toUTF8.data id)
    (stable : WellIndexed slots mask (t.hashes.push h))
    (space : (t.hashes.size+1)*2 ≤ slots.size) :
    Active (writeRows t s h slots mask) := by
  have rows := appended_rows t s h slots mask active width
  have count := active.count
  refine ⟨⟨appended_fits _ _ _ _ _ active width, stable.2.1, ?_, ?_⟩, stable, ?_, ?_, ?_, ?_⟩
  · intro q id named
    rcases (rows _ _).mp named with old | ⟨fresh, rfl⟩
    · obtain ⟨x, get, correct⟩ := active.consistent.2.2.1 q id old
      refine ⟨x, ?_, correct⟩
      simp only [writeRows, Array.getElem?_push, ite_eq_right (Nat.ne_of_lt old.1), get]
    · exact ⟨h, by simp only [writeRows, Array.getElem?_push, ite_eq_left fresh], hash⟩
  · intro q i j ni nj
    rcases (rows _ _).mp ni with old | ⟨fresh, rfl⟩
    · rcases (rows _ _).mp nj with other | ⟨_, rfl⟩
      · exact active.consistent.2.2.2 _ _ _ old other
      · exact (newName _ old).elim
    · rcases (rows _ _).mp nj with other | ⟨eq, _⟩
      · exact (newName _ other).elim
      · exact UInt32.toNat_inj.mp (fresh.trans eq.symm)
  · simpa only [writeRows, Array.size_push] using space
  · simpa only [writeRows, Array.size_push] using fit
  · simp only [writeRows, Array.size_push, count]
  · simp only [writeRows, Array.size_push, Array.getElem?_push, ite_eq_left count.symm]

end Lookup.Vesper.InternerProof
