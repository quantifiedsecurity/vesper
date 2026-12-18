namespace Lookup.Vesper.InternerProof
open LookupEquations

theorem lane_difference (a b n : Nat) (pos : 0 < n) (le : b ≤ a) (lo : b%n ≤ a%n) :
    (a-b)/n = a/n - b/n ∧ (a-b)%n = a%n - b%n := by
  have eq : a-b = a%n - b%n + n*(a/n - b/n) := by
    rw [Nat.mul_sub]
    have order : n*(b/n) ≤ n*(a/n) := Nat.mul_le_mul_left n (Nat.div_le_div_right le)
    have x := Nat.div_add_mod a n
    have y := Nat.div_add_mod b n
    omega
  have small : a%n-b%n < n := Nat.lt_of_le_of_lt (Nat.sub_le ..) (Nat.mod_lt _ pos)
  rw [eq, Nat.add_mul_div_left _ _ pos, Nat.div_eq_of_lt small, Nat.zero_add,
    Nat.add_mul_mod_self_left, Nat.mod_eq_of_lt small]
  exact ⟨rfl,rfl⟩

theorem octet_sub (a b : UInt64) (i : Nat) (le : b ≤ a)
    (lo : b.toNat % 2^(i*8) ≤ a.toNat % 2^(i*8)) (lane : octet b i ≤ octet a i) :
    octet (a-b) i = octet a i - octet b i := by
  simp only [octet, Nat.shiftRight_eq_div_pow] at lane ⊢
  rw [UInt64.toNat_sub_of_le _ _ le,
    (lane_difference _ _ _ (Nat.two_pow_pos _) (UInt64.le_iff_toNat_le.mp le) lo).1]
  exact (lane_difference _ _ _ (Nat.two_pow_pos _)
    (Nat.div_le_div_right (UInt64.le_iff_toNat_le.mp le)) lane).2

theorem octet_and (x y : UInt64) (i : Nat) :
    octet (x &&& y) i = octet x i &&& octet y i := by
  simp only [octet, UInt64.toNat_and, Nat.shiftRight_and_distrib, Nat.and_mod_two_pow]

theorem octet_xor (x y : UInt64) (i : Nat) :
    octet (x ^^^ y) i = octet x i ^^^ octet y i := by
  simp only [octet, UInt64.toNat_xor, Nat.shiftRight_xor_distrib, Nat.xor_mod_two_pow]

def repeatedOne : UInt64 := 0x0101010101010101
def highBits : UInt64 := 0x8080808080808080
def foldedBits : UInt64 := 0x2020202020202020
def highBit : Nat := 128
def caseBit : Nat := 32

def Replicated (x : UInt64) (n : Nat) : Prop :=
  ∀ i < scanWidth.toNat, octet x i = n

theorem high_octets : Replicated highBits highBit ∧ Replicated foldedBits caseBit := by
  have all : (List.range scanWidth.toNat).all (fun i =>
      octet highBits i == highBit && octet foldedBits i == caseBit) := by decide
  simp only [List.all_eq_true, List.mem_range, Bool.and_eq_true, beq_iff_eq] at all
  exact ⟨fun i lt => (all i lt).1, fun i lt => (all i lt).2⟩

/-- Replication and the lower partial words that prevent borrowing across lanes. -/
def Threshold (lo : UInt64) : Bool :=
  let word := lo*repeatedOne
  decide (lo.toNat ≤ highBit) && decide (word ≤ highBits) && (List.range scanWidth.toNat).all (fun i =>
    decide (word.toNat % 2^(i*8) ≤ highBits.toNat % 2^(i*8)) && octet word i == lo.toNat)

theorem class_subtract (x lo : UInt64) (threshold : Threshold lo)
    (i : Nat) (inside : i < 8) :
    octet (bytes_ge (x ||| highBits) lo) i =
      ((octet x i ||| highBit) - lo.toNat) &&& highBit := by
  simp only [Threshold, Bool.and_eq_true, decide_eq_true_eq, List.all_eq_true, List.mem_range,
    beq_iff_eq] at threshold
  have bound := threshold.1.2
  obtain ⟨low, lane⟩ := threshold.2 i inside
  have le : lo * repeatedOne ≤ x ||| highBits := by
    rw [UInt64.le_iff_toNat_le, UInt64.toNat_or]
    exact Nat.le_trans (UInt64.le_iff_toNat_le.mp bound) Nat.right_le_or
  have lower : (lo*repeatedOne).toNat % 2^(i*8) ≤ (x ||| highBits).toNat % 2^(i*8) := by
    rw [UInt64.toNat_or, Nat.or_mod_two_pow]
    exact Nat.le_trans low Nat.right_le_or
  have small := threshold.1.1
  change octet ((x ||| highBits) - lo*repeatedOne &&& highBits) i = _
  rw [octet_and, octet_sub _ _ _ le lower, octet_or, high_octets.1 i inside, lane]
  rw [lane, octet_or, high_octets.1 i inside]
  exact Nat.le_trans small Nat.right_le_or

def flaggedBetween (c lo hi : Nat) :=
  (((c ||| highBit) - lo) &&& highBit) &&& ((((c ||| highBit) - (hi+1)) &&& highBit) ^^^ highBit)

theorem range_flag (x lo hi : UInt64) (a : Threshold lo) (b : Threshold (inc hi))
    (fit : hi.toNat < 2^64-1) (i : Nat) (inside : i < 8) :
    octet (bytes_in (x ||| highBits) lo hi) i = flaggedBetween (octet x i) lo.toNat hi.toNat := by
  have last : (inc hi).toNat = hi.toNat + 1 := by
    rw [show inc hi = hi+1 by rfl, UInt64.toNat_add,
      show (1 : UInt64).toNat = 1 by rfl, Nat.mod_eq_of_lt (by omega)]
  change octet (bytes_ge (x ||| highBits) lo &&&
    (bytes_ge (x ||| highBits) (inc hi) ^^^ highBits)) i = _
  rw [octet_and, octet_xor, class_subtract _ _ a _ inside, class_subtract _ _ b _ inside,
    high_octets.1 i inside, last]
  rfl

def identifierFlag (x : Nat) :=
  let letters := flaggedBetween (x ||| caseBit) 'a'.toNat 'z'.toNat
  let digits := flaggedBetween x '0'.toNat '9'.toNat
  let underscore := flaggedBetween x '_'.toNat '_'.toNat
  ((letters ||| digits ||| underscore) &&& (x ^^^ highBit)) ^^^ highBit

def identifierByte (x : Nat) : Bool :=
  ('a'.toNat ≤ x && x ≤ 'z'.toNat) || ('A'.toNat ≤ x && x ≤ 'Z'.toNat) ||
    ('0'.toNat ≤ x && x ≤ '9'.toNat) || x == '_'.toNat

def maskBits : Nat := 64

def classHit (lo hi : UInt64) (high : Bool) (byte : UInt8) : Bool :=
  let x := byte.toNat
  if x.blt maskBits then lo.toNat.testBit x
  else if x.blt highBit then hi.toNat.testBit (Nat.sub x maskBits)
  else high

theorem identifier_flags (x : Nat) (small : x < 256) :
    identifierFlag x = (if identifierByte x then 0 else highBit) ∧
    classHit digit_class ident_class_hi false x.toUInt8 = identifierByte x := by
  have cover : (List.range nibbles).all (fun hi => (List.range nibbles).all (fun lo =>
    let i := hi * nibbles + lo
    (identifierFlag i == if identifierByte i then 0 else highBit) &&
      (classHit digit_class ident_class_hi false i.toUInt8 == identifierByte i))) := by decide
  have upper := List.all_eq_true.mp cover (x/nibbles) (List.mem_range.mpr (by unfold nibbles; omega))
  have code := List.all_eq_true.mp upper (x%nibbles) (List.mem_range.mpr (by unfold nibbles; omega))
  have split : x/nibbles*nibbles + x%nibbles = x := by rw [Nat.mul_comm, Nat.div_add_mod]
  simpa only [split, Bool.and_eq_true, beq_iff_eq] using code

theorem non_ident_lane (x : UInt64) (i : Nat) (inside : i < 8) :
    octet (non_ident x) i = (if identifierByte (octet x i) then 0 else highBit) := by
  have small : octet x i < 256 := Nat.mod_lt _ (by decide)
  rw [← (identifier_flags _ small).1]
  change octet (((bytes_in ((x ||| highBits) ||| foldedBits) 97 122 |||
    bytes_in (x ||| highBits) 48 57 ||| bytes_in (x ||| highBits) 95 95) &&&
    (x ^^^ highBits)) ^^^ highBits) i = _
  have swap : (x ||| highBits) ||| foldedBits = (x ||| foldedBits) ||| highBits := by
    rw [UInt64.or_assoc, UInt64.or_comm highBits, ← UInt64.or_assoc]
  rw [swap, octet_xor, octet_and, octet_or, octet_or, octet_xor,
    range_flag _ _ _ (by decide) (by decide) (by decide) i inside,
    range_flag _ _ _ (by decide) (by decide) (by decide) i inside,
    range_flag _ _ _ (by decide) (by decide) (by decide) i inside,
    octet_or, high_octets.1 i inside, high_octets.2 i inside]
  rfl

def flagAt (i : Nat) : UInt64 := highBit.toUInt8.toUInt64 <<< (i*8).toUInt64

/-- Traverse the complete binary tree of possible high-bit masks. -/
def checkMasks (f : UInt64 → Bool) : Nat → UInt64 → Bool
  | 0, w => f w
  | n+1, w => checkMasks f n w && checkMasks f n (w ||| flagAt n)

theorem check_masks (f : UInt64 → Bool) (x : UInt64)
    (shape : ∀ i < 8, octet x i = 0 ∨ octet x i = highBit)
    (n : Nat) (small : n ≤ 8) (w : UInt64)
    (part : ∀ i < 8, octet w i = if i < n then 0 else octet x i)
    (ok : checkMasks f n w) : f x := by
  induction n generalizing w with
  | zero =>
    have eq := lanes_ext w x (by simpa only [Nat.not_lt_zero, ite_false] using part)
    exact eq ▸ (show f w = true from ok)
  | succ n ih =>
    rw [checkMasks, Bool.and_eq_true] at ok
    rcases shape n small with empty | full
    · apply ih (by omega) w _ ok.1
      intro i lt
      rw [part i lt]
      split <;> split <;> grind
    · apply ih (by omega) (w ||| flagAt n) _ ok.2
      intro i lt
      rw [octet_or, flagAt, octet_shift _ _ _ lt small, part i lt]
      by_cases same : i = n
      · subst i
        rw [ite_eq_left (Nat.lt_succ_self _), ite_eq_left rfl, ite_eq_right (Nat.lt_irrefl _), full]
        rfl
      · rw [ite_eq_right same, Nat.or_zero]
        split <;> split <;> grind

def byteIndexShift : UInt32 := 3

def firstFlag (w : UInt64) := widened (trailing_zeros_u64 w >>> byteIndexShift)

def flagsExact (w : UInt64) : Bool :=
  let k := (firstFlag w).toNat
  w == 0 || (decide (k < 8) && octet w k != 0 &&
    (List.range k).all fun i => octet w i == 0)

theorem flag_table : checkMasks flagsExact 8 0 := by decide

theorem first_flag (w : UInt64) (found : non_ident w ≠ 0) :
    let k := (firstFlag (non_ident w)).toNat
    k < 8 ∧ ¬identifierByte (octet w k) ∧ ∀ i < k, identifierByte (octet w i) := by
  have shape (i : Nat) (small : i < 8) :
      octet (non_ident w) i = 0 ∨ octet (non_ident w) i = highBit := by
    rw [non_ident_lane _ _ small]
    split <;> simp
  have all := check_masks _ _ shape 8 (Nat.le_refl _) 0 (by
    intro i lt
    rw [ite_eq_left lt]
    simp [octet]) flag_table
  simp only [flagsExact, Bool.or_eq_true, Bool.and_eq_true, decide_eq_true_eq, beq_iff_eq, bne_iff_ne,
    List.all_eq_true, List.mem_range] at all
  intro k
  obtain ⟨⟨lt, stop⟩, prior⟩ := all.resolve_left found
  refine ⟨lt, ?_, ?_⟩
  · intro hit
    exact stop ((non_ident_lane _ _ lt).trans (ite_eq_left hit))
  · intro i before
    have h := prior i before
    rw [non_ident_lane _ _ (Nat.lt_trans before lt)] at h
    split at h
    · assumption
    · contradiction

def NextByte (b : Array UInt8) (p : Nat) := b[p]?.getD 0

def FirstOutside (b : Array UInt8) (p q : Nat) (test : UInt8 → Bool) : Prop :=
  p ≤ q ∧ q ≤ b.size ∧
    (q < b.size → ¬test (NextByte b q)) ∧
    ∀ i, p ≤ i → i < q → test (NextByte b i)

def scanClass (a : Array UInt8) (lo hi : UInt64) :=
  (a.toList.findIdx? fun x => !(classHit lo hi false x)).map Nat.toUInt64

theorem run_end_call (b : Array UInt8) (p lo hi : UInt64) (inside : p < b.size.toUInt64) :
    run_end b p lo hi = match scanClass (b.extract p.toNat b.size.toUInt64.toNat) lo hi with
      | some j => p+j
      | none => b.size.toUInt64 := by
  have go : ¬p ≥ b.size.toUInt64 := UInt64.not_le.mpr inside
  simp only [run_end, «$block_run_end_0», «$block_run_end_2», Id.run, pure, go, decide_false,
    Bool.false_eq_true, ite_false]
  change (match scanClass (b.extract p.toNat b.size.toUInt64.toNat) lo hi with
    | some j => «$block_run_end_5» j p
    | none => «$block_run_end_6» b.size.toUInt64) = _
  cases scanClass (b.extract p.toNat b.size.toUInt64.toNat) lo hi <;> rfl

theorem run_end_exact (b : Array UInt8) (p lo hi : UInt64)
    (fits : b.size < 2^64) (inside : p.toNat ≤ b.size) :
    FirstOutside b p.toNat (run_end b p lo hi).toNat (classHit lo hi false) := by
  have size : b.size.toUInt64.toNat = b.size := Nat.mod_eq_of_lt fits
  by_cases done : p ≥ b.size.toUInt64
  · have atEnd : p.toNat = b.size := by
      rw [ge_iff_le, UInt64.le_iff_toNat_le, size] at done
      omega
    have endAt : run_end b p lo hi = b.size.toUInt64 := by
      simp only [run_end, «$block_run_end_0», Id.run, pure, done, decide_true, ite_true]
      rfl
    rw [endAt, size, atEnd, FirstOutside]
    grind
  rw [run_end_call _ _ _ _ (UInt64.not_le.mp done), size, scanClass]
  let a := (b.extract p.toNat b.size).toList
  have len : a.length = b.size-p.toNat := by simp [a]
  have get (i : Nat) (lt : i < a.length) : a[i] = NextByte b (p.toNat+i) := by
    simp only [a, Array.getElem_toList, Array.getElem_extract, NextByte,
      Array.getElem?_eq_getElem (by omega : p.toNat+i < b.size), Option.getD_some]
  cases eq : a.findIdx? (fun x => !(classHit lo hi false x)) with
  | none =>
    rw [List.findIdx?_eq_none_iff] at eq
    change FirstOutside b p.toNat b.size.toUInt64.toNat _
    rw [size]
    refine ⟨inside, Nat.le_refl _, fun h => False.elim (Nat.lt_irrefl _ h), ?_⟩
    intro i start before
    have lt : i-p.toNat < a.length := by omega
    have member := eq _ (List.getElem_mem lt)
    rw [get _ lt, Nat.add_sub_of_le start] at member
    simpa only [Bool.not_eq_false'] using member
  | some j =>
    obtain ⟨lt, exit, all⟩ := List.findIdx?_eq_some_iff_getElem.mp eq
    change FirstOutside b p.toNat (p+j.toUInt64).toNat _
    rw [UInt64.toNat_add, show j.toUInt64.toNat = j by exact Nat.mod_eq_of_lt (by omega),
      Nat.mod_eq_of_lt (by omega)]
    refine ⟨by omega, by omega, ?_, ?_⟩
    · intro _
      rw [← get _ lt]
      simpa only [Bool.not_eq_true', Bool.not_eq_true] using exit
    · intro i start before
      have member := all (i-p.toNat) (by omega)
      rw [get, Nat.add_sub_of_le start] at member
      simpa only [Bool.not_eq_true', Bool.not_eq_false] using member

def identifierEnd (b : Array UInt8) (p : UInt64) :=
  run_from b p (non_ident (packed b p.toNat 8)) digit_class ident_class_hi

def continuesName (x : UInt8) := identifierByte x.toNat

theorem continuation_class : classHit digit_class ident_class_hi false = continuesName := by
  funext x
  have h := (identifier_flags x.toNat x.toNat_lt).2
  simpa [continuesName] using h

theorem run_from_call (b : Array UInt8) (p w lo hi : UInt64) :
    run_from b p w lo hi =
      if w = 0 then run_end b (p+scanWidth) lo hi else p+firstFlag w := by
  by_cases zero : w = 0
  · subst w
    rfl
  · simp only [run_from, «$block_run_from_0», Id.run, pure, bne_iff_ne, ite_eq_left zero,
      ite_eq_right zero]
    rfl

theorem earlier_bytes (b : Array UInt8) (p : UInt64) (n : Nat) (size : n ≤ 8)
    (inside : p.toNat ≤ b.size) (prior : ∀ i < n, identifierByte (octet (packed b p.toNat 8) i)) :
    p.toNat+n ≤ b.size ∧ ∀ i, p.toNat ≤ i → i < p.toNat+n → continuesName (NextByte b i) := by
  have read (i : Nat) (start : p.toNat ≤ i) (before : i < p.toNat+n) :
      continuesName (NextByte b i) := by
    have hit := prior (i-p.toNat) (by omega)
    rw [packed_lane _ _ _ _ (by omega) (by decide), ite_eq_left (by omega),
      Nat.add_sub_of_le start] at hit
    exact hit
  refine ⟨?_, read⟩
  by_cases bound : p.toNat+n ≤ b.size
  · exact bound
  have past := read b.size inside (by omega)
  rw [NextByte, Array.getElem?_eq_none (Nat.le_refl _), Option.getD_none] at past
  contradiction

theorem identifier_end (b : Array UInt8) (p : UInt64) (fits : b.size < 2^64)
    (inside : p.toNat ≤ b.size) :
    FirstOutside b p.toNat (identifierEnd b p).toNat continuesName := by
  rw [identifierEnd, run_from_call]
  let w := packed b p.toNat 8
  by_cases none : non_ident w = 0
  · rw [ite_eq_left none]
    have prior (i : Nat) (lt : i < 8) : identifierByte (octet w i) := by
      have flag := non_ident_lane w i lt
      rw [none, show octet 0 i = 0 by simp [octet]] at flag
      split at flag
      · assumption
      · contradiction
    obtain ⟨bound, all⟩ := earlier_bytes b p 8 (Nat.le_refl _) inside prior
    have start : (p+scanWidth).toNat = p.toNat+8 := by
      rw [UInt64.toNat_add, show scanWidth.toNat = 8 by decide, Nat.mod_eq_of_lt (by omega)]
    have rest := run_end_exact b (p+scanWidth) digit_class ident_class_hi fits (by omega)
    rw [continuation_class, start] at rest
    obtain ⟨ge, le, outside, tail⟩ := rest
    refine ⟨by omega, le, outside, ?_⟩
    intro i fromP before
    by_cases first : i < p.toNat+8
    · exact all i fromP first
    exact tail i (by omega) before
  rw [ite_eq_right none]
  obtain ⟨lt, stop, prior⟩ := first_flag w none
  obtain ⟨bound, all⟩ := earlier_bytes b p _ (Nat.le_of_lt lt) inside prior
  change FirstOutside b p.toNat (p+firstFlag (non_ident w)).toNat _
  rw [UInt64.toNat_add, Nat.mod_eq_of_lt (by omega)]
  refine ⟨by omega, bound, ?_, all⟩
  intro _
  unfold w at stop
  rw [packed_lane _ _ _ _ lt (by decide), ite_eq_left lt] at stop
  exact stop

theorem unescaped (b : Array UInt8) (p stop : UInt64) (fits : b.size < 2^64)
    (scan : FirstOutside b p.toNat stop.toNat continuesName) :
    escapedName k_lower p stop (packed b p.toNat 8) = false := by
  apply Classical.byContradiction
  intro test
  have eq : escapedName k_lower p stop (packed b p.toNat 8) = true := by simpa using test
  simp only [escapedName, Bool.and_eq_true, beq_iff_eq, decide_eq_true_eq] at eq
  obtain ⟨⟨_, hash⟩, length⟩ := eq
  rw [fixed_byte _ _ _ (by decide), show (1 : UInt32).toNat = 1 by rfl] at hash
  by_cases enough : p.toNat + 1 < b.size
  · rw [gt_iff_lt, UInt64.lt_iff_toNat_lt, UInt64.toNat_add,
      show escapedWidth.toNat = 2 by rfl, Nat.mod_eq_of_lt (by omega)] at length
    have byte := scan.2.2.2 (p.toNat+1) (by omega) (by omega)
    rw [NextByte, hash] at byte
    contradiction
  · rw [Array.getElem?_eq_none (by omega), Option.getD_none] at hash
    contradiction

theorem name_nonzero (b : Array UInt8) (p stop : UInt64) (target : String)
    (spelling : NameSpan b p stop target)
    (scan : FirstOutside b p.toNat stop.toNat continuesName) : NoZeroPrefix target := by
  intro i _ zero
  by_cases lt : i < target.toUTF8.data.size
  · have byte := scan.2.2.2 (p.toNat+i) (Nat.le_add_right ..) (by rw [spelling.1]; omega)
    rw [NextByte, spelling.2 i lt, zero, Option.getD_some] at byte
    contradiction
  rw [Array.getElem?_eq_none (by omega)] at zero
  contradiction

open Vesper.GrammarNonMalleability.LL Vesper.GrammarNonMalleability.LL.Certificate

theorem lower_call (b : Array UInt8) (p : UInt64) :
    lower b p (packed b p.toNat 8) =
      let n := identifierEnd b p - p
      (keyword n (prefix_word (packed b p.toNat 8) n), identifierEnd b p) := by rfl

theorem keyword_target (t : String) (member : t ∈ Casts.targets) (n : UInt64) :
    keyword n (targetWord t) = k_lower := by
  have all : Casts.targets.all (fun x => keyword_word (targetWord x) == k_lower) := by decide
  have eq := beq_iff_eq.mp (List.all_eq_true.mp all t member)
  simp only [keyword, «$block_keyword_0», Id.run, pure]
  split
  · exact eq
  · rfl

theorem keyword_guard (n w : UInt64) (isCast : is_cast_target_word (lower_word_of w) false) :
    keyword n w = k_lower := by
  obtain ⟨t, member, rfl⟩ := target_sound w isCast
  exact keyword_target t member n

/-- If the next maximal identifier is a cast target it cannot be tokenized as a keyword.
    In the other direction the same source bytes must justify the contextual code. -/
theorem classified_target (g : Grammar String String) (decisions : Decisions String String)
    (checked : Casts.checks g decisions) (op : Casts.Op)
    (r : LexerRun) (reader : SymbolReader) (calls : SymbolCalls) (base : MoveBase)
    (t : Tokens) (p d : UInt64) (classify : r.classify = true)
    (space : t.kind.size.toUInt64 < r.maxTok) (target : String)
    (size : r.src.size < 2^64) (inside : p.toNat ≤ r.src.size)
    (spelling : NameSpan r.src p (identifierEnd r.src p) target)
    (bits : Nat) (ready : SlotReady t bits)
    (small : bits+1 < 63) (fits : (freshID t).toNat < 2^32)
    (u : Tokens) (write : attempt (symbolsRun r reader (liveIntern calls base)) t p d
      (packed r.src p.toNat 8) (lower r.src p (packed r.src p.toNat 8)) =
        Sum.inr ((u, identifierEnd r.src p), d))
    (q : P) (rest : Successful r.src r.profile r.classify r.maxTok r.maxDiag
      u (identifierEnd r.src p) q.t)
    (atSlot : (idx q 0).toNat = t.sym.size) :
    (lower r.src p (packed r.src p.toNat 8)).1 = k_lower ∧
      CastDecision g decisions op q ↔ target ∈ Casts.targets := by
  have scan := identifier_end _ _ size inside
  rw [lower_call] at write ⊢
  dsimp only at write ⊢
  rw [target_prefix _ _ _ _ spelling] at write ⊢
  have row (h : keyword (identifierEnd r.src p - p) (targetWord target) = k_lower) :
      CastDecision g decisions op q ↔ target ∈ Casts.targets := by
    rw [h] at write
    exact (stable_target g decisions checked op r reader calls base t p _ d classify space
      target spelling (unescaped _ _ _ size scan) (name_nonzero _ _ _ _ spelling scan)
      bits ready small fits u write q rest atSlot).2
  constructor
  · exact fun h => (row h.1).mp h.2
  · intro mem
    have kind := keyword_guard (identifierEnd r.src p - p) _ (target_complete _ mem)
    exact ⟨kind, (row kind).mpr mem⟩


end Lookup.Vesper.InternerProof
