namespace Lookup.Vesper.InternerProof
open LookupEquations

def packed (b : Array UInt8) (p : Nat) : Nat → UInt64
  | 0 => 0
  | n+1 => packed b p n ||| ((b[p+n]?.getD 0).toUInt64 <<< (n*8).toUInt64)

def octet (x : UInt64) (i : Nat) : Nat := (x.toNat >>> (i*8)) % 2^8

theorem octet_or (x y : UInt64) (i : Nat) :
    octet (x ||| y) i = octet x i ||| octet y i := by
  simp only [octet, UInt64.toNat_or, Nat.shiftRight_or_distrib, Nat.or_mod_two_pow]

theorem octet_shift (x : UInt8) (i n : Nat) (inside : i < 8) (valid : n < 8) :
    octet (x.toUInt64 <<< (n*8).toUInt64) i = if i = n then x.toNat else 0 := by
  have width : (n*8).toUInt64.toNat = n*8 := Nat.mod_eq_of_lt (by omega)
  apply Nat.eq_of_testBit_eq
  intro j
  simp only [octet, UInt64.toNat_shiftLeft, UInt8.toNat_toUInt64, width,
    Nat.mod_eq_of_lt (show n * 8 < 64 by omega), Nat.testBit_mod_two_pow,
    Nat.testBit_shiftRight, Nat.testBit_shiftLeft]
  have bit (k : Nat) (ge : 8 ≤ k) : x.toNat.testBit k = false := by
    have h := Nat.testBit_mod_two_pow x.toNat 8 k
    rw [Nat.mod_eq_of_lt x.toNat_lt, decide_eq_false (by omega)] at h
    exact h
  by_cases same : i = n
  · subst n
    by_cases hj : j < 8
    · simp [hj, show i * 8 + j < 64 by omega]
    · simp [hj, bit _ (by omega : 8 ≤ j)]
  rw [ite_eq_right same]
  by_cases hj : j < 8
  · by_cases before : i < n
    · simp [show ¬i * 8 + j ≥ n * 8 by omega]
    · simp [bit (i*8+j-n*8) (by omega)]
  · simp [hj]

theorem packed_lane (b : Array UInt8) (p i n : Nat) (inside : i < 8) (valid : n ≤ 8) :
    octet (packed b p n) i = if i < n then (b[p+i]?.getD 0).toNat else 0 := by
  induction n with
  | zero => simp [packed, octet]
  | succ n ih =>
    rw [packed, octet_or, octet_shift _ i n inside (by omega), ih (by omega)]
    by_cases equal : i = n
    · simp [equal]
    · rw [ite_eq_right equal, Nat.or_zero]
      simp [show i < n + 1 ↔ i < n by omega]

theorem packed_window (s : String) (p : UInt64) :
    Window s p (packed s.toUTF8.data p.toNat 8) := by
  intro i inside
  have h := packed_lane s.toUTF8.data p.toNat i.toNat 8 inside (by decide)
  rw [octet, Nat.shiftRight_eq_div_pow, ite_eq_left inside] at h
  exact h

theorem little_endian (b : Array UInt8) (p : Nat) (fits : p + 8 ≤ b.size) :
    (ByteArray.mk (b.extract p (p+8))).toUInt64LE! = packed b p 8 := by
  have size : (b.extract p (p+8)).size = 8 := by
    rw [Array.size_extract, Nat.min_eq_left fits]
    omega
  have byteEq (i : Nat) (ok : i < 8) :
      (ByteArray.mk (b.extract p (p+8))).get! i = b[p+i]?.getD 0 := by
    change (b.extract p (p+8))[i]! = _
    rw [getElem!_pos _ _ (by omega), Array.getElem_extract, getElem?_pos b (p+i) (by omega)]
    rfl
  rw [ByteArray.toUInt64LE!, ite_eq_left (beq_iff_eq.mpr (show (ByteArray.mk (b.extract p (p+8))).size = 8 from size))]
  have rev (n : Nat) :
      packed b p (n+1) = ((b[p+n]?.getD 0).toUInt64 <<< (n*8).toUInt64) ||| packed b p n := by
    rw [packed, UInt64.or_comm]
  simp only [byteEq 0 (by decide), byteEq 1 (by decide), byteEq 2 (by decide),
    byteEq 3 (by decide), byteEq 4 (by decide), byteEq 5 (by decide), byteEq 6 (by decide),
    byteEq 7 (by decide), rev, show packed b p 0 = 0 by rfl, UInt64.or_zero, UInt64.or_assoc,
    show (0*8 : Nat).toUInt64 = 0 by decide, UInt64.shiftLeft_zero]
  rfl

theorem offset_shift (i : UInt64) (inside : i.toNat < 8) (x : UInt64) :
    shl x (narrow (shl i 3)) = x <<< (i.toNat*8).toUInt64 := by
  have table : ∀ j : Fin 8, let count := narrow (shl j.val.toUInt64 3)
                 UInt64.ofInt (Int.ofNat count.toNat % 64) = (j.val*8).toUInt64 := by decide
  have step := table ⟨i.toNat, inside⟩
  dsimp only at step
  have back : i.toNat.toUInt64 = i := UInt64.ofNat_toNat
  rw [back] at step
  rw [← step]
  rfl

def appendByte (b : Array UInt8) (p i acc : UInt64) : UInt64 :=
  acc ||| shl (UInt64.ofInt (Int.ofNat (byte b (add p i)).toNat)) (narrow (shl i 3))

theorem append_byte (b : Array UInt8) (p i : UInt64)
    (inside : i.toNat < 8) (fits : p.toNat + 8 ≤ 2^64) :
    appendByte b p i (packed b p.toNat i.toNat) = packed b p.toNat (i.toNat+1) := by
  have idx : (add p i).toNat = p.toNat + i.toNat := by
    change (p+i).toNat = _
    rw [UInt64.toNat_add, Nat.mod_eq_of_lt (by omega)]
  have get : byte b (add p i) = b[p.toNat+i.toNat]?.getD 0 := by
    simp only [byte, «$block_byte_0», idx, Id.run]
    cases b[p.toNat+i.toNat]? <;> rfl
  have widen (x : UInt8) : UInt64.ofInt (Int.ofNat x.toNat) = x.toUInt64 := by
    rw [← UInt64.toNat_inj, UInt8.toNat_toUInt64, UInt64.ofInt, UInt64.toNat_ofNat',
      Int.toNat_emod (x := Int.ofNat x.toNat) (Int.natCast_nonneg _) (by decide)]
    change x.toNat % 2^64 % 2^64 = _
    rw [Nat.mod_mod, Nat.mod_eq_of_lt (Nat.lt_trans x.toNat_lt (by decide))]
  rw [appendByte, get, packed, offset_shift i inside, widen]

abbrev Reader := UInt64 → UInt64 → UInt64 → UInt64 → Array UInt8 → UInt64

def readLoop (base : Reader) : Nat → Reader
  | 0 => base
  | n+1 => openR1 (readLoop base n)

theorem read_step (base : Reader) (k : Nat) (b : Array UInt8) (p i w : UInt64) (lt : i < 8) :
    readLoop base (k+1) i 8 w p b = readLoop base k (i+1) 8 (appendByte b p i w) p b ∧
    «$block_word_slow_1$fuel» (m := Option) (k+3) i 8 w p b =
      «$block_word_slow_1$fuel» k (i+1) 8 (appendByte b p i w) p b := by
  constructor
  · rw [readLoop]
    simp only [openR1, decide_eq_true lt, ite_true]
    rfl
  · simp only [«$block_word_slow_1$fuel», «$block_word_slow_2$fuel»,
      «$block_word_slow_4$fuel», decide_eq_true lt, ite_true]
    rfl

theorem read_loop (base : Reader) (b : Array UInt8) (p : UInt64)
    (fits : p.toNat + 8 ≤ 2^64) (i : UInt64) (le : i.toNat ≤ 8) :
    Settles (fun k => some (readLoop base k i 8 (packed b p.toNat i.toNat) p b)) (packed b p.toNat 8) ∧
    Settles (fun k => «$block_word_slow_1$fuel» k i 8 (packed b p.toNat i.toNat) p b)
      (packed b p.toNat 8) := by
  induction gap : 8 - i.toNat generalizing i with
  | zero =>
    have done : i = 8 := UInt64.toNat_inj.mp (show i.toNat = 8 by omega)
    subst i
    refine ⟨⟨1, ?_⟩, ⟨2, ?_⟩⟩
    · intro k bound
      obtain ⟨n, rfl⟩ : ∃ n, k = n+1 := ⟨k-1, by omega⟩
      dsimp only
      rw [readLoop]
      rfl
    · intro k bound
      obtain ⟨n, rfl⟩ : ∃ n, k = n+2 := ⟨k-2, by omega⟩
      dsimp only
      rw [«$block_word_slow_1$fuel»]
      rfl
  | succ n ih =>
    have inside : i.toNat < 8 := by omega
    have lt : i < 8 := UInt64.lt_iff_toNat_lt.mpr inside
    have next : (i+1).toNat = i.toNat+1 := by
      rw [UInt64.toNat_add, UInt64.toNat_one, Nat.mod_eq_of_lt (by omega)]
    obtain ⟨⟨a, actual⟩, ⟨f, fuel⟩⟩ := ih (i+1) (by omega) (by omega)
    refine ⟨⟨a+1, ?_⟩, ⟨f+3, ?_⟩⟩
    · intro k bound
      obtain ⟨m, rfl⟩ : ∃ m, k = m+1 := ⟨k-1, by omega⟩
      dsimp only
      rw [(read_step base m b p i _ lt).1, append_byte b _ _ inside fits, ← next]
      exact actual _ (by omega)
    · intro k bound
      obtain ⟨m, rfl⟩ : ∃ m, k = m+3 := ⟨k-3, by omega⟩
      dsimp only
      rw [(read_step base m b p i _ lt).2, append_byte b _ _ inside fits, ← next]
      exact fuel _ (by omega)

theorem slow_window (base : Reader) (b : Array UInt8) (p : UInt64)
    (fits : p.toNat + 8 ≤ 2^64) :
    Settles (fun k => some (openR (readLoop base k) b p 8)) (packed b p.toNat 8) ∧
    Settles (fun k => «word_slow$fuel» k b p 8) (packed b p.toNat 8) := by
  obtain ⟨actual, ⟨f, fuel⟩⟩ := read_loop base b p fits 0 (by decide)
  refine ⟨actual, ⟨f+2, ?_⟩⟩
  intro k bound
  obtain ⟨m, rfl⟩ : ∃ m, k = m+2 := ⟨k-2, by omega⟩
  exact fuel m (by omega)

theorem read_eight (base : Reader) (b : Array UInt8) (p : UInt64)
    (fits : p.toNat + 8 ≤ 2^64) :
    Settles (fun k => some (openW (openR (readLoop base k)) b p 8)) (packed b p.toNat 8) ∧
    Settles (fun k => «word_at$fuel» k b p 8) (packed b p.toNat 8) := by
  obtain ⟨⟨a, actual⟩, ⟨f, fuel⟩⟩ := slow_window base b p fits
  refine ⟨⟨a, ?_⟩, ⟨f+5, ?_⟩⟩
  · intro k ge
    dsimp only
    by_cases h : p.toNat + 8 ≤ b.size
    · simp only [openW, decide_eq_true (show (8 : UInt64) ≥ 8 by decide),
        decide_eq_true h, ite_true, little_endian b p.toNat h]
      rfl
    · simp only [openW, decide_eq_true (show (8 : UInt64) ≥ 8 by decide),
        decide_eq_false h, ite_true]
      exact actual k ge
  · intro k ge
    obtain ⟨n, rfl⟩ : ∃ n, k = n+5 := ⟨k-5, by omega⟩
    dsimp only
    by_cases h : p.toNat + 8 ≤ b.size
    · simp only [«word_at$fuel», «$block_word_at_0$fuel», «$block_word_at_1$fuel»,
        decide_eq_true (show (8 : UInt64) ≥ 8 by decide), decide_eq_true h, ite_true,
        little_endian b p.toNat h]
      rfl
    · have got := fuel (n+1) (by omega)
      dsimp only at got
      simp only [«word_at$fuel», «$block_word_at_0$fuel», «$block_word_at_1$fuel»,
        «$block_word_at_6$fuel», decide_eq_true (show (8 : UInt64) ≥ 8 by decide),
        decide_eq_false h, ite_true, got]
      rfl

theorem loaded_window (base : Reader) (s : String) (p : UInt64)
    (fits : p.toNat + 8 ≤ 2^64) :
    ∃ x, Window s p x ∧
      Settles (fun k => some (openW (openR (readLoop base k)) s.toUTF8.data p 8)) x ∧
      Settles (fun k => «word_at$fuel» k s.toUTF8.data p 8) x :=
  ⟨_, packed_window s p, read_eight base s.toUTF8.data p fits⟩

end Lookup.Vesper.InternerProof
