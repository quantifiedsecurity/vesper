namespace Lookup
namespace Vesper.InternerProof

/-- Agreement at every sufficiently large depth. The fuel companion
returns an outer Option for divergence. Wrapping an opened CFG result in
some lets the same relation compare it with a possibly optional answer. -/
def Settles {α : Type} (f : Nat → Option α) (v : α) := ∃ bound : Nat, ∀ n ≥ bound, f n = some v

theorem settles_unique {α : Type} (f : Nat → Option α) {v w : α}
    (hv : Settles f v) (hw : Settles f w) : v = w := by
  obtain ⟨a, ha⟩ := hv
  obtain ⟨b, hb⟩ := hw
  exact Option.some.inj ((ha (a+b) (by omega)).symm.trans (hb _ (by omega)))

open LookupEquations

abbrev Bytes := Array UInt8
abbrev ByteTest := Bytes → UInt64 → UInt64 → UInt64 → Bytes → Bool

abbrev HashLoop := UInt64 → UInt64 → UInt64 → Bytes → UInt64

/-- An arbitrary value for each recursive edge at exhausted depth. -/
structure Base where
  bytes : ByteTest
  words : ByteTest
  tail : HashLoop
  head : HashLoop
  probe : UInt64 → UInt64 → Bytes → Interner → UInt64

def byteTest (init : Base) : Nat → ByteTest
  | 0 => init.bytes
  | n+1 => openS14 (byteTest init n)

def wordTest (init : Base) : Nat → ByteTest
  | 0 => init.words
  | n+1 => openS4 (wordTest init n) (byteTest init n)

def spelling (init : Base) (n : Nat) := openS (wordTest init n)

def hashTail (init : Base) : Nat → HashLoop
  | 0 => init.tail
  | n+1 => openH7 (hashTail init n)

def hashMain (init : Base) : Nat → HashLoop
  | 0 => init.head
  | n+1 => openH1 (hashMain init n) (hashTail init n)

def hashing (init : Base) (n : Nat) := openH (hashMain init n)

def probeLoop (init : Base) : Nat → UInt64 → UInt64 → Bytes → Interner → UInt64
  | 0 => init.probe
  | n+1 => openP1 (probeLoop init n) (spelling init n)

def probing (init : Base) (n : Nat) := openP (probeLoop init n)

def lookup (init : Base) (n : Nat) := openL (hashing init n) (probing init n)

def word (b : Array UInt8) (i : Nat) :=
  ByteArray.toUInt64LE! ⟨b.extract i (i + 8)⟩

private theorem packed_eq (x7 x6 x5 x4 x3 x2 x1 x0 y7 y6 y5 y4 y3 y2 y1 y0 : UInt8)
    (eq : x7.toUInt64 <<< 56 ||| x6.toUInt64 <<< 48 ||| x5.toUInt64 <<< 40 ||| x4.toUInt64 <<< 32 ||| x3.toUInt64 <<< 24 ||| x2.toUInt64 <<< 16 ||| x1.toUInt64 <<< 8 ||| x0.toUInt64 =
      y7.toUInt64 <<< 56 ||| y6.toUInt64 <<< 48 ||| y5.toUInt64 <<< 40 ||| y4.toUInt64 <<< 32 ||| y3.toUInt64 <<< 24 ||| y2.toUInt64 <<< 16 ||| y1.toUInt64 <<< 8 ||| y0.toUInt64) :
    x0 = y0 ∧ x1 = y1 ∧ x2 = y2 ∧ x3 = y3 ∧ x4 = y4 ∧ x5 = y5 ∧ x6 = y6 ∧ x7 = y7 := by
  have bit (i : Nat) := congrArg (fun (v : UInt64) => v.toBitVec.getLsbD i) eq
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩
  all_goals
    apply UInt8.toBitVec_inj.mp
    apply BitVec.eq_of_getLsbD_eq
    intro i hi
  · simpa (disch := omega) [BitVec.getLsbD_of_ge, decide_eq_true, decide_eq_false] using bit (0 + i)
  · simpa (disch := omega) [BitVec.getLsbD_of_ge, decide_eq_true, decide_eq_false] using bit (8 + i)
  · simpa (disch := omega) [BitVec.getLsbD_of_ge, decide_eq_true, decide_eq_false] using bit (16 + i)
  · simpa (disch := omega) [BitVec.getLsbD_of_ge, decide_eq_true, decide_eq_false] using bit (24 + i)
  · simpa (disch := omega) [BitVec.getLsbD_of_ge, decide_eq_true, decide_eq_false] using bit (32 + i)
  · simpa (disch := omega) [BitVec.getLsbD_of_ge, decide_eq_true, decide_eq_false] using bit (40 + i)
  · simpa (disch := omega) [BitVec.getLsbD_of_ge, decide_eq_true, decide_eq_false] using bit (48 + i)
  · simpa (disch := omega) [BitVec.getLsbD_of_ge, decide_eq_true, decide_eq_false] using bit (56 + i)

theorem word_eq (t q : Array UInt8) (a i : Nat) (tlen : a + i + 8 ≤ t.size)
    (qlen : i + 8 ≤ q.size)
    (eq : word t (a+i) = word q i) :
    ∀ j : Nat, j < 8 → t[a+i+j]? = q[i+j]? := by
  have repr (b : Array UInt8) (k : Nat) (ok : k + 8 ≤ b.size) :
      word b k = (b[k+7]'(by omega)).toUInt64 <<< 56 |||
        (b[k+6]'(by omega)).toUInt64 <<< 48 ||| (b[k+5]'(by omega)).toUInt64 <<< 40 |||
        (b[k+4]'(by omega)).toUInt64 <<< 32 ||| (b[k+3]'(by omega)).toUInt64 <<< 24 |||
        (b[k+2]'(by omega)).toUInt64 <<< 16 ||| (b[k+1]'(by omega)).toUInt64 <<< 8 |||
        (b[k]'(by omega)).toUInt64 := by
    have len : (b.extract k (k + 8)).size = 8 := by simp; omega
    simp [word, ByteArray.toUInt64LE!, ByteArray.size, ByteArray.get!, len]
  rw [repr t _ tlen, repr q _ qlen] at eq
  obtain ⟨h0,h1,h2,h3,h4,h5,h6,h7⟩ := packed_eq _ _ _ _ _ _ _ _ _ _ _ _ _ _ _ _ eq
  intro j lt
  rw [Array.getElem?_eq_getElem (by omega), Array.getElem?_eq_getElem (by omega)]
  congr 1
  match j with
  | 0 => exact h0
  | 1 => exact h1
  | 2 => exact h2
  | 3 => exact h3
  | 4 => exact h4
  | 5 => exact h5
  | 6 => exact h6
  | 7 => exact h7
  | j+8 => omega


def MatchFrom (t q : Array UInt8) (a i : Nat) : Prop :=
  ∀ j, i ≤ j → j < q.size → t[a + j]? = q[j]?

theorem byte_suffix (init : Base) (self : Interner) (t q : Array UInt8) (a i : UInt64)
    (limit : a.toNat + q.size ≤ t.size) (top : t.size < 2^64) :
    ∃ ok, Settles (fun n => «$block_Interner::spells_14$fuel» n t i q.size.toUInt64 a q self)
      ok ∧ Settles (fun n => some (byteTest init n t i q.size.toUInt64 a q)) ok ∧
      (ok = true ↔ MatchFrom t q a.toNat i.toNat) := by
  have len : q.size.toUInt64.toNat = q.size := Nat.mod_eq_of_lt (by omega)
  by_cases stop : q.size.toUInt64 ≤ i
  · have done := UInt64.le_iff_toNat_le.mp stop
    refine ⟨true, ⟨4, ?_⟩, ⟨1, ?_⟩, iff_of_true rfl (fun j lower upper => by omega)⟩
    case refine_2 =>
      intro n ge
      cases n with
      | zero => omega
      | succ n =>
        simp only [byteTest, openS14, show decide (i ≥ q.size.toUInt64) = true from decide_eq_true stop,
          ↓reduceIte]
        rfl
    intro n ge
    obtain ⟨k, rfl⟩ := Nat.exists_eq_add_of_le ge
    dsimp only
    rw [Nat.add_comm, «$block_Interner::spells_14$fuel»]
    simp only [show decide (i ≥ q.size.toUInt64) = true from decide_eq_true stop, ↓reduceIte]
    rfl
  have lt : i.toNat < q.size := by
    have := mt UInt64.le_iff_toNat_le.mpr stop
    omega
  have inc : (i+1).toNat = i.toNat+1 := by
    rw [UInt64.toNat_add, show (1 : UInt64).toNat = 1 by rfl, Nat.mod_eq_of_lt (by omega)]
  have pos : (a+i).toNat = a.toNat + i.toNat := by
    rw [UInt64.toNat_add, Nat.mod_eq_of_lt (by omega)]
  have left := Array.getElem?_eq_getElem (xs := t) (i := (a+i).toNat) (by omega)
  have right := Array.getElem?_eq_getElem (xs := q) lt
  let x := t[(a+i).toNat]'(by omega)
  let y := q[i.toNat]'lt
  let wide := fun (b : UInt8) => UInt32.ofInt (Int.ofNat b.toNat)
  have step (n : Nat) :
      («$block_Interner::spells_14$fuel» (n+6) t i q.size.toUInt64 a q self : Option Bool) =
      «$block_Interner::spells_23$fuel» n t i q.size.toUInt64 a (wide x) q self (wide y) := by
    simp only [«$block_Interner::spells_14$fuel», show decide (i ≥ q.size.toUInt64) = false from
      decide_eq_false stop, Bool.false_eq_true, ↓reduceIte, «$block_Interner::spells_17$fuel»,
      «$block_Interner::spells_18$fuel», left, «$block_Interner::spells_21$fuel»,
      «$block_Interner::spells_20$fuel», right, «$block_Interner::spells_24$fuel»]
    rfl
  have byte : t[a.toNat+i.toNat]? = q[i.toNat]? ↔ x = y := by
    rw [← pos, left, right, Option.some.injEq]
  by_cases same : x = y
  · obtain ⟨b, ⟨bound, tail⟩, ⟨d, cont⟩, exactMatch⟩ := byte_suffix init self t q a (i+1) limit top
    refine ⟨b, ⟨bound + 9, ?_⟩, ⟨d+1, ?_⟩, exactMatch.trans ?_⟩
    · intro n ge
      obtain ⟨m, lower, rfl⟩ := show ∃ m, bound ≤ m ∧ n = m + 9 from ⟨n-9, by omega, by omega⟩
      dsimp only
      rw [step (m+3), «$block_Interner::spells_23$fuel»]
      simp only [same, bne_self_eq_false, Bool.false_eq_true, ↓reduceIte]
      exact tail m lower
    · intro n ge
      cases n with
      | zero => omega
      | succ n =>
        have eq : t[(a+i).toNat]? = q[i.toNat]? := by rw [pos]; exact byte.mpr same
        simp only [byteTest, openS14,
          show decide (i ≥ q.size.toUInt64) = false from decide_eq_false stop,
          Bool.false_eq_true, ↓reduceIte, eq, right, bne_self_eq_false]
        exact cont n (by omega)
    · rw [inc]
      constructor
      · intro h j lower upper
        by_cases eq : j = i.toNat
        · rw [eq]; exact byte.mpr same
        · exact h j (by omega) upper
      · exact fun h j lower upper => h j (by omega) upper
  · have ne : wide x ≠ wide y := by
      intro eq
      have t := congrArg UInt32.toNat eq
      have bx := x.toNat_lt
      have by' := y.toNat_lt
      simp [wide, UInt32.ofInt] at t
      exact same (UInt8.toNat_inj.mp (by omega))
    refine ⟨false, ⟨10, ?_⟩, ⟨1, ?_⟩, ?_⟩
    · intro n ge
      obtain ⟨m, rfl⟩ := show ∃ m, n = m + 10 from ⟨n-10, by omega⟩
      dsimp only
      rw [step (m+4), «$block_Interner::spells_23$fuel»]
      simp only [show (wide x != wide y) = true from by simp [ne], ↓reduceIte]
      rfl
    · intro n ge
      cases n with
      | zero => omega
      | succ n =>
        have different : (UInt32.ofInt (Int.ofNat x.toNat) != UInt32.ofInt (Int.ofNat y.toNat)) = true :=
          show (wide x != wide y) = true by simp [ne]
        unfold x y at different
        simp only [byteTest, openS14,
          show decide (i ≥ q.size.toUInt64) = false from decide_eq_false stop,
          Bool.false_eq_true, ↓reduceIte, left, right, different]
        rfl
    · exact iff_of_false (by decide) fun h => same (byte.mp (h _ (Nat.le_refl _) lt))
termination_by q.size - i.toNat
decreasing_by omega


private theorem unwrap_some {α : Type} (x fallback : α) :
    «Option::unwrap_or» (some x) fallback = x := rfl

theorem word_suffix (init : Base) (self : Interner) (t q : Array UInt8) (a i : UInt64)
    (limit : a.toNat + q.size ≤ t.size) (top : t.size < 2^64)
    (small : q.size + 8 < 2^64) (pos : i.toNat ≤ q.size) :
    ∃ ok, Settles (fun n => «$block_Interner::spells_4$fuel» n t i q.size.toUInt64 a q self)
      ok ∧ Settles (fun n => some (wordTest init n t i q.size.toUInt64 a q)) ok ∧
      (ok = true ↔ MatchFrom t q a.toNat i.toNat) := by
  have len : q.size.toUInt64.toNat = q.size := Nat.mod_eq_of_lt (by omega)
  have inc : (i+8).toNat = i.toNat+8 := by
    rw [UInt64.toNat_add, show (8 : UInt64).toNat = 8 by rfl, Nat.mod_eq_of_lt (by omega)]
  by_cases stop : q.size.toUInt64 < i + 8
  · obtain ⟨ok, ⟨bound, tail⟩, ⟨d, cont⟩, exactMatch⟩ := byte_suffix init self t q a i limit top
    refine ⟨ok, ⟨bound+3, ?_⟩, ⟨d+1, ?_⟩, exactMatch⟩
    case refine_2 =>
      intro n ge
      cases n with
      | zero => omega
      | succ n =>
        simp only [wordTest, openS4,
          show decide (i + 8 > q.size.toUInt64) = true from decide_eq_true stop, ↓reduceIte]
        exact cont n (by omega)
    intro n ge
    obtain ⟨m, lower, rfl⟩ := show ∃ m, bound ≤ m ∧ n = m + 3 from ⟨n-3, by omega, by omega⟩
    simp only [«$block_Interner::spells_4$fuel»,
      show decide (i + 8 > q.size.toUInt64) = true from decide_eq_true stop, ↓reduceIte]
    exact tail m lower
  have lt := mt UInt64.lt_iff_toNat_lt.mpr stop
  have offset : (a+i).toNat = a.toNat + i.toNat := by
    rw [UInt64.toNat_add, Nat.mod_eq_of_lt (by omega)]
  have right : i.toNat + 8 ≤ q.size := by omega
  let x := word t (a.toNat + i.toNat)
  let y := word q i.toNat
  have step (n : Nat) :
      («$block_Interner::spells_4$fuel» (n+2) t i q.size.toUInt64 a q self : Option Bool) =
      «$block_Interner::spells_8$fuel» n t i q.size.toUInt64 a q self := by
    simp only [«$block_Interner::spells_4$fuel», show decide (i + 8 > q.size.toUInt64) = false from
      decide_eq_false stop, Bool.false_eq_true, ↓reduceIte, «$block_Interner::spells_7$fuel»]
  by_cases same : x = y
  · obtain ⟨b, ⟨bound, tail⟩, ⟨d, cont⟩, exactMatch⟩ :=
      word_suffix init self t q a (i+8) limit top small (by omega)
    refine ⟨b, ⟨bound + 5, ?_⟩, ⟨d+1, ?_⟩, exactMatch.trans ?_⟩
    · intro n ge
      obtain ⟨m, lower, rfl⟩ := show ∃ m, bound ≤ m ∧ n = m + 5 from ⟨n-5, by omega, by omega⟩
      dsimp only
      rw [step (m+3), «$block_Interner::spells_8$fuel»]
      unfold x y word at same
      simp only [decide_eq_true (show a.toNat + i.toNat + 8 ≤ t.size by omega),
        decide_eq_true right, unwrap_some, offset, same, bne_self_eq_false, Bool.false_eq_true, ↓reduceIte]
      exact tail m lower
    · intro n ge
      cases n with
      | zero => omega
      | succ n =>
        have fact : (word t (a.toNat + i.toNat) != word q i.toNat) = false :=
          show (x != y) = false by simp [same]
        unfold word at fact
        simp only [wordTest, openS4,
          show decide (i + 8 > q.size.toUInt64) = false from decide_eq_false stop,
          Bool.false_eq_true, ↓reduceIte, decide_eq_true (show a.toNat + i.toNat + 8 ≤ t.size by omega),
          decide_eq_true right, offset, unwrap_some, fact]
        exact cont n (by omega)
    · rw [inc]
      constructor
      · intro h j lower upper
        by_cases late : i.toNat + 8 ≤ j
        · exact h j late upper
        · have byte := word_eq t q a.toNat i.toNat (by omega) right same (j-i.toNat) (by omega)
          rw [Nat.add_assoc, Nat.add_sub_of_le lower] at byte
          exact byte
      · exact fun h j lower upper => h j (by omega) upper
  · obtain ⟨ok, ⟨bound, tail⟩, ⟨d, cont⟩, exactMatch⟩ := byte_suffix init self t q a i limit top
    refine ⟨ok, ⟨bound + 5, ?_⟩, ⟨d+1, ?_⟩, exactMatch⟩
    case refine_2 =>
      intro n ge
      cases n with
      | zero => omega
      | succ n =>
        have fact : (word t (a.toNat + i.toNat) != word q i.toNat) = true :=
          show (x != y) = true by simp [same]
        unfold word at fact
        simp only [wordTest, openS4,
          show decide (i + 8 > q.size.toUInt64) = false from decide_eq_false stop,
          Bool.false_eq_true, ↓reduceIte, decide_eq_true (show a.toNat + i.toNat + 8 ≤ t.size by omega),
          decide_eq_true right, offset, unwrap_some, fact]
        exact cont n (by omega)
    intro n ge
    obtain ⟨m, lower, rfl⟩ := show ∃ m, bound ≤ m ∧ n = m + 5 from ⟨n-5, by omega, by omega⟩
    dsimp only
    rw [step (m+3), «$block_Interner::spells_8$fuel»]
    have ne : (x != y) = true := by simp [same]
    unfold x y word at ne
    simp only [decide_eq_true (show a.toNat + i.toNat + 8 ≤ t.size by omega),
        decide_eq_true right, unwrap_some, offset, ne, ↓reduceIte]
    exact tail m lower
termination_by q.size - i.toNat
decreasing_by omega

def Fits (self : Interner) : Prop :=
  self.text.toUTF8.data.size < 2^64 ∧
  ∀ i : UInt64, i.toNat < self.hashes.size →
    ∃ a b, self.starts[i.toNat]? = some a ∧ self.starts[i.toNat + 1]? = some b ∧
      a.toNat ≤ b.toNat ∧ b.toNat ≤ self.text.toUTF8.data.size

def Spelled (self : Interner) (q : Array UInt8) (i : Nat) : Prop :=
  ∃ a b : UInt64, self.starts[i]? = some a ∧ self.starts[i + 1]? = some b ∧
    b.toNat = a.toNat + q.size ∧ MatchFrom self.text.toUTF8.data q a.toNat 0

theorem spells_exact (init : Base) (self : Interner) (q : Array UInt8) (i : UInt64)
    (fits : Fits self) (bound : i.toNat < self.hashes.size)
    (inc : i.toNat + 1 < 2^64) (small : q.size + 8 < 2^64) :
    ∃ ok, Settles (fun n => «Interner::spells$fuel» n self i q) ok ∧
       Settles (fun n => some (spelling init n self i q)) ok ∧
       (ok = true ↔ Spelled self q i.toNat) := by
  obtain ⟨a, b, start, stop, lo, hi⟩ := fits.2 i bound
  have read : «Interner::range» self i = (a, b) := by
    have pos : (i + 1).toNat = i.toNat + 1 := by
      rw [UInt64.toNat_add, show (1 : UInt64).toNat = 1 by rfl, Nat.mod_eq_of_lt inc]
    simp [«Interner::range», Id.run, pure, start, pos, stop, unwrap_some, -UInt64.toNat_add]
  have target : Spelled self q i.toNat ↔
      b.toNat = a.toNat + q.size ∧ MatchFrom self.text.toUTF8.data q a.toNat 0 := by
    simp [Spelled, start, stop]
  have size : q.size.toUInt64.toNat = q.size := Nat.mod_eq_of_lt (by omega)
  have diff := UInt64.toNat_sub_of_le b a (UInt64.le_iff_toNat_le.mpr lo)
  by_cases same : b - a = q.size.toUInt64
  · have len := UInt64.toNat_inj.mpr same
    obtain ⟨ok, ⟨bound, tail⟩, ⟨d, cont⟩, accurate⟩ :=
      word_suffix init self self.text.toUTF8.data q a 0 (by omega) fits.1 small (by simp)
    refine ⟨ok, ⟨bound + 3, ?_⟩, ⟨d, ?_⟩, ?_⟩
    · intro n ge
      obtain ⟨m, lower, rfl⟩ := show ∃ m, bound ≤ m ∧ n = m + 3 from ⟨n-3, by omega, by omega⟩
      simp only [«Interner::spells$fuel», «$block_Interner::spells_0$fuel», read, same,
        bne_self_eq_false, Bool.false_eq_true, ↓reduceIte]
      exact tail m lower
    · intro n ge
      simp only [spelling, openS, read, same, bne_self_eq_false, Bool.false_eq_true, ↓reduceIte]
      exact cont n ge
    · rw [target, and_iff_right (by omega)]
      exact accurate
  · have ne := mt UInt64.toNat_inj.mp same
    refine ⟨false, ⟨4, ?_⟩, ⟨0, ?_⟩, ?_⟩
    · intro n ge
      obtain ⟨m, rfl⟩ := show ∃ m, n = m + 4 from ⟨n-4, by omega⟩
      simp only [«Interner::spells$fuel», «$block_Interner::spells_0$fuel», read,
        show (b - a != q.size.toUInt64) = true by simp [same], ↓reduceIte]
      rfl
    · intro n _
      simp only [spelling, openS, read,
        show (b - a != q.size.toUInt64) = true by simp [same], ↓reduceIte]
      rfl
    · rw [target]
      exact iff_of_false (by decide) (fun ⟨h, _⟩ => by omega)

end Vesper.InternerProof
end Lookup
