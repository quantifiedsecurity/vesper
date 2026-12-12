import Std.Tactic.BVDecide.LRAT.Actions
import Std.Tactic

/-! Binary LRAT on canonical, unsigned 64-bit fields. A receipt supplies only actions;
    the formula against which they are checked comes from the caller. -/
namespace Vesper.KernelReceipt
open Std.Tactic.BVDecide.LRAT

/-- Little-endian interpretation, over Nat rather than wrapping arithmetic. -/
def leValue : List UInt8 → Nat
  | [] => 0
  | b :: bs => b.toNat + 256 * leValue bs

private theorem leValue_bound (bytes : List UInt8) : leValue bytes < 256 ^ bytes.length := by
  induction bytes with
  | nil => decide
  | cons b bs ih =>
    simp only [leValue, List.length_cons, Nat.pow_succ]
    have hb : b.toNat < 256 := b.toFin.isLt
    omega

/-- Fixed-width reader used by Vesper's integer, mixed, and datatype receipt
    envelopes. A failed read does not return an advanced cursor. -/
def readLE64 (input : ByteArray) (pos : Nat) : Option (Nat × Nat) :=
  if pos + 8 ≤ input.size then
    some (leValue (input.extract pos (pos + 8)).data.toList, pos + 8)
  else none

theorem readLE64_spec {input : ByteArray} {pos n next : Nat} :
    readLE64 input pos = some (n, next) ↔
    pos + 8 ≤ input.size ∧ next = pos + 8 ∧
      n = leValue (input.extract pos next).data.toList ∧ n < 2 ^ 64 := by
  by_cases fits : pos + 8 ≤ input.size
  · unfold readLE64
    split <;> rename_i hcond
    case isFalse => contradiction
    simp only [Option.some.injEq, Prod.mk.injEq]
    constructor
    · rintro ⟨rfl, rfl⟩
      refine ⟨fits, rfl, rfl, ?_⟩
      have h := leValue_bound (input.extract pos (pos + 8)).data.toList
      have sz : (input.extract pos (pos + 8)).size = 8 := by
        rw [ByteArray.size_extract]
        omega
      simp only [Array.length_toList, ByteArray.size_data, sz] at h
      exact h
    · rintro ⟨_, rfl, rfl, _⟩
      exact ⟨rfl, rfl⟩
  · simp [readLE64, fits]

private def radix := 128
private def maxWord := 2 ^ 64 - 1
private def maxWordBytes := 10
private def maxProofBytes := 16777216
private def addTag := 'a'.toUInt8
private def deleteTag := 'd'.toUInt8

/-- Exact little-endian wire grammar. The final payload must be nonzero on
    multibyte encodings. Its denotation is an unbounded natural number. -/
inductive EncodesWord : List UInt8 → Nat → Prop
  | last {b : UInt8} (terminal : b.toNat < radix) : EncodesWord [b] b.toNat
  | more {b : UInt8} {bs : List UInt8} {n : Nat}
      (continued : radix ≤ b.toNat) (rest : EncodesWord bs n) (nonzero : n ≠ 0) :
      EncodesWord (b :: bs) (n * radix + b.toNat % radix)

private def word : Nat → List UInt8 → Option (Nat × List UInt8)
  | 0, _ | _, [] => none
  | k + 1, b :: bs =>
    if b.toNat < radix then some (b.toNat, bs)
    else do
      let (high, tailBytes) ← word k bs
      let value := high * radix + b.toNat % radix
      if high == 0 || value > maxWord then none else some (value, tailBytes)

/-- Successful decoding consumes exactly one canonical encoding, advances
    the cursor, and gives the mathematical value without modular overflow. -/
theorem word_spec {k : Nat} {bytes rest : List UInt8} {n : Nat}
    (h : word k bytes = some (n, rest)) :
    ∃ field, bytes = field ++ rest ∧ 0 < field.length ∧ field.length ≤ k ∧
      EncodesWord field n ∧ n ≤ maxWord := by
  induction k generalizing bytes n rest with
  | zero => simp [word] at h
  | succ k ih =>
    cases bytes with
    | nil => simp [word] at h
    | cons b bs =>
      by_cases term : b.toNat < radix
      · simp [word, term] at h
        obtain ⟨rfl, rfl⟩ := h
        exact ⟨[b], rfl, by simp, by simp, .last term,
          Nat.le_trans (Nat.le_of_lt term) (by decide)⟩
      · cases sub : word k bs with
        | none => simp [word, term, sub] at h
        | some v =>
          obtain ⟨high, tailBytes⟩ := v
          simp [word, term, sub] at h
          obtain ⟨⟨nz, bound⟩, rfl, rfl⟩ := h
          obtain ⟨field, rfl, _, size, wf, _⟩ := ih sub
          exact ⟨b :: field, rfl, by simp, by simp; omega, .more (by omega) wf nz, bound⟩

/-- Completeness on the same wire grammar. The field following this one
    may start with an arbitrary byte, including another record tag. -/
theorem word_complete {bs : List UInt8} {n : Nat} (enc : EncodesWord bs n)
    (bounded : n ≤ maxWord) (rest : List UInt8) (k : Nat) (fits : bs.length ≤ k) :
    word k (bs ++ rest) = some (n, rest) := by
  induction enc generalizing k with
  | last term =>
    cases k with
    | zero => simp at fits
    | succ => simp [word, term]
  | more cont enc nz ih =>
    cases k with
    | zero => simp at fits
    | succ k =>
      simp only [List.length_cons, Nat.add_le_add_iff_right] at fits
      have highBound : _ ≤ maxWord := Nat.le_trans (Nat.le_add_right_of_le
        (Nat.le_mul_of_pos_right _ (by decide : 0 < radix))) bounded
      simp [word, Nat.not_lt.mpr cont, ih highBound k fits, nz, Nat.not_lt.mpr bounded]

/-- Machine-word recurrence used by lrat_binary.read_varint_bounded. The
    two arithmetic expressions here are the postconditions of the production
    varint_overflow_bits and append_varint_digit source contracts. -/
private def kernelWord : Nat → List UInt8 → Option (Nat × List UInt8)
  | 0, _ | _, [] => none
  | k + 1, b :: bs =>
    if b.toNat < radix then some (b.toNat, bs)
    else do
      let (high, tailBytes) ← kernelWord k bs
      if high == 0 || high / 144115188075855872 != 0 then none
      else some ((high * radix + b.toNat % radix) % 2^64, tailBytes)

/-- The overflow guard and modular join implement the exact Nat parser,
    for all inputs and every fuel limit. -/
theorem kernelWord_eq_word (k : Nat) (bytes : List UInt8) :
    kernelWord k bytes = word k bytes := by
  induction k generalizing bytes with
  | zero => rfl
  | succ k ih =>
    cases bytes with
    | nil => rfl
    | cons b bs =>
      simp only [kernelWord, word, ih]
      split
      · rfl
      · cases word k bs with
        | none => rfl
        | some p =>
          obtain ⟨high, tail⟩ := p
          by_cases hn : high = 0
          · simp [hn]
          · have low : b.toNat % radix < 128 := Nat.mod_lt _ (by decide)
            by_cases fits : high / 144115188075855872 = 0
            · have v : high * radix + b.toNat % radix < 2^64 := by
                dsimp [radix] at *; omega
              have bound : high * radix + b.toNat % radix ≤ maxWord := by
                dsimp [maxWord]; omega
              simp [hn, Nat.mod_eq_of_lt v, Nat.not_lt.mpr bound]; omega
            · have huge : high * radix + b.toNat % radix > maxWord := by
                dsimp [radix, maxWord] at *; omega
              simp [hn, huge]; omega

noncomputable abbrev payloadBits := 7
noncomputable abbrev retainedBits := 64 - payloadBits
noncomputable abbrev digitRadix := radix
noncomputable abbrev overflowUnit := 2^retainedBits

/-- Fixed-width recurrence of read_varint_bounded. The overflow and digit
operations are parameters so the same proof can use freshly extracted code. -/
noncomputable def sourceVarint (overflow : UInt64 → UInt64) (append : UInt64 → UInt64 → UInt64) :
    Nat → List UInt8 → Option (UInt64 × List UInt8)
  | 0, _ | _, [] => none
  | k+1, b :: bs =>
    if b.toNat < radix then some (b.toUInt64, bs) else do
      let (high, rest) ← sourceVarint overflow append k bs
      if high == 0 || overflow high != 0 then none
      else some (append high b.toUInt64, rest)

theorem sourceVarint_exact (overflow : UInt64 → UInt64) (append : UInt64 → UInt64 → UInt64)
    (overflowSpec : ∀ v, (overflow v).toNat = v.toNat / overflowUnit)
    (appendSpec : ∀ v b, (append v b).toNat = (v.toNat * radix + b.toNat % radix) % 2^64)
    (k : Nat) (xs : List UInt8) :
    (sourceVarint overflow append k xs).map (fun (n,rest) => (n.toNat,rest)) = word k xs := by
  rw [← kernelWord_eq_word]
  induction k generalizing xs with
  | zero => rfl
  | succ k ih =>
    cases xs with
    | nil => rfl
    | cons b bs =>
      rw [sourceVarint, kernelWord]
      split
      · simp
      · rw [← ih]
        cases sourceVarint overflow append k bs with
        | none => rfl
        | some pair =>
          obtain ⟨v, rest⟩ := pair
          have zero : ∀ n : UInt64, n = 0 ↔ n.toNat = 0 := by
            intro n
            exact UInt64.toNat_inj.symm
          simp [zero, overflowSpec, overflowUnit, retainedBits, payloadBits]
          split <;> simp [appendSpec]

/-- Byte-level correspondence for successful and malformed inputs.
In particular the consumed prefix fits UInt64 and is minimally encoded. -/
theorem sourceVarint_iff {overflow : UInt64 → UInt64} {append : UInt64 → UInt64 → UInt64}
    (overflowSpec : ∀ v, (overflow v).toNat = v.toNat / overflowUnit)
    (appendSpec : ∀ v b, (append v b).toNat = (v.toNat * radix + b.toNat % radix) % 2^64)
    (k : Nat) (input rest : List UInt8) (value : UInt64) :
    sourceVarint overflow append k input = some (value,rest) ↔
      ∃ field, input = field ++ rest ∧ field.length ≤ k ∧ EncodesWord field value.toNat := by
  have spec := sourceVarint_exact overflow append overflowSpec appendSpec k input
  constructor
  · intro accepted
    rw [accepted] at spec
    obtain ⟨field, h, _, fit, enc, _⟩ := word_spec
      (show word k input = some (value.toNat,rest) from spec.symm)
    exact ⟨field, h, fit, enc⟩
  · rintro ⟨field, rfl, fit, enc⟩
    have bound : value.toNat ≤ maxWord := by
      have := value.toNat_lt
      unfold maxWord
      omega
    rw [word_complete enc bound rest k fit] at spec
    obtain ⟨⟨v, bs⟩, h, equal⟩ := Option.map_eq_some_iff.mp spec
    simp only [Prod.mk.injEq, UInt64.toNat_inj] at equal
    rw [h, equal.1, equal.2]


private structure Addition where
  id : Nat
  clause : Array Int := #[]
  rup : Array Nat := #[]
  rat : Array (Nat × Array Nat) := #[]

private def Addition.hint (a : Addition) (encoded : Nat) : Option Addition := do
  let id := encoded / 2
  if id == 0 then none
  else if encoded % 2 == 1 then some { a with rat := a.rat.push (id, #[]) }
  else if let some (target, hs) := a.rat.back? then
    some { a with rat := a.rat.pop.push (target, hs.push id) }
  else some { a with rup := a.rup.push id }

private def Addition.finish (a : Addition) : Option IntAction := do
  if let some first := a.clause[0]? then
    if a.rat.isEmpty && !a.rup.isEmpty then return .addRup a.id a.clause a.rup
    return .addRat a.id a.clause (first.natAbs, first > 0) a.rup a.rat
  if a.rat.isEmpty then return .addEmpty a.id a.rup
  none

private inductive Phase where
  | record
  | deletes (ids : Array Nat)
  | addId
  | literals (a : Addition)
  | hints (a : Addition)

private structure State where
  phase : Phase := .record
  result : Array IntAction := #[]

-- Record semantics is independent of byte parsing. Each zero closes exactly
-- one list, and an action is emitted only when its last list is closed.
private def State.field (s : State) (n : Nat) : Option State := do
  match s.phase with
  | .deletes ids =>
    if n == 0 then return ⟨.record, s.result.push (.del ids)⟩
    if n % 2 == 0 then return { s with phase := .deletes (ids.push (n / 2)) }
    none
  | .addId =>
    if n == 0 || n % 2 != 0 then none
    else return { s with phase := .literals { id := n / 2 } }
  | .literals a =>
    if n == 0 then return { s with phase := .hints a }
    if n == 1 then none
    else
      let mag : Int := n / 2
      let lit := if n % 2 == 1 then -mag else mag
      return { s with phase := .literals { a with clause := a.clause.push lit } }
  | .hints a =>
    if n == 0 then return ⟨.record, s.result.push (← a.finish)⟩
    return { s with phase := .hints (← a.hint n) }
  | .record => none

private def State.tag (s : State) (b : UInt8) : Option State :=
  if b == addTag then some { s with phase := .addId }
  else if b == deleteTag then some { s with phase := .deletes #[] }
  else none

private def boundary : Phase → Bool
  | .record => true
  | _ => false

-- The wire grammar is independent of the decoder, its fuel, and word
-- arithmetic. It ends only at a record boundary with the entire input used.
private inductive Records : List UInt8 → State → Array IntAction → Prop
  | eof {s : State} (h : boundary s.phase = true) : Records [] s s.result
  | tag {s t : State} {b : UInt8} {tail : List UInt8} {out : Array IntAction}
      (h : boundary s.phase = true) (adv : s.tag b = some t) (rest : Records tail t out) :
      Records (b :: tail) s out
  | field {s t : State} {bs tail : List UInt8} {n : Nat} {out : Array IntAction}
      (h : boundary s.phase = false) (enc : EncodesWord bs n) (width : bs.length ≤ maxWordBytes)
      (bound : n ≤ maxWord) (adv : s.field n = some t) (rest : Records tail t out) :
      Records (bs ++ tail) s out

def EncodesActions (bytes : ByteArray) (out : Array IntAction) : Prop :=
  bytes.size ≤ maxProofBytes ∧ Records bytes.data.toList {} out

private def actions : Nat → List UInt8 → State → Option (Array IntAction)
  | _, [], s => if boundary s.phase then some s.result else none
  | 0, _ :: _, _ => none
  | fuel + 1, b :: bs, s => do
    if boundary s.phase then actions fuel bs (← s.tag b)
    else
      let (n, rest) ← kernelWord maxWordBytes (b :: bs)
      actions fuel rest (← s.field n)

private theorem actions_sound {k : Nat} {bytes : List UInt8} {s : State} {out : Array IntAction}
    (h : actions k bytes s = some out) : Records bytes s out := by
  induction k generalizing bytes s with
  | zero =>
    cases bytes with
    | nil =>
      simp [actions] at h
      obtain ⟨bound, rfl⟩ := h
      exact .eof bound
    | cons => simp [actions] at h
  | succ k ih =>
    cases bytes with
    | nil =>
      simp [actions] at h
      obtain ⟨bound, rfl⟩ := h
      exact .eof bound
    | cons b bs =>
      cases hb : boundary s.phase with
      | true =>
        cases ht : s.tag b with
        | none => simp [actions, hb, ht] at h
        | some t =>
          simp [actions, hb, ht] at h
          exact .tag hb ht (ih h)
      | false =>
        cases hw : word maxWordBytes (b :: bs) with
        | none => simp [actions, hb, kernelWord_eq_word, hw] at h
        | some p =>
          obtain ⟨n, rest⟩ := p
          cases ht : s.field n with
          | none => simp [actions, hb, kernelWord_eq_word, hw, ht] at h
          | some t =>
            simp [actions, hb, kernelWord_eq_word, hw, ht] at h
            obtain ⟨field, eqn, _, width, enc, bound⟩ := word_spec hw
            rw [eqn]
            exact .field hb enc width bound ht (ih h)

private theorem actions_complete {bytes : List UInt8} {s : State} {out : Array IntAction}
    (h : Records bytes s out) (k : Nat) (enough : bytes.length ≤ k) :
    actions k bytes s = some out := by
  induction h generalizing k with
  | eof hb => simp [actions, hb]
  | tag hb ht tail ih =>
    cases k with
    | zero => simp at enough
    | succ k =>
      simpa [actions, hb, ht] using ih k (by simpa using enough)
  | @field s t field rest n out hb enc width bound ht tail ih =>
    cases field with
    | nil => cases enc
    | cons b bs =>
      cases k with
      | zero => simp at enough
      | succ k =>
        have hw := word_complete enc bound rest maxWordBytes width
        simp only [List.cons_append] at hw ⊢
        simp only [List.length_append, List.length_cons] at enough
        simpa [actions, hb, kernelWord_eq_word, hw, ht] using ih k (by omega)

def decodeActions (input : ByteArray) : Option (Array IntAction) :=
  if input.size > maxProofBytes then none else actions input.size input.data.toList {}

theorem decodeActions_iff {input : ByteArray} {out : Array IntAction} :
    decodeActions input = some out ↔ EncodesActions input out := by
  by_cases bound : input.size ≤ maxProofBytes
  · simp [decodeActions, EncodesActions, bound, Nat.not_lt.mpr bound]
    exact ⟨actions_sound, fun h => actions_complete h _ (by simp [ByteArray.size_data])⟩
  · simp [decodeActions, EncodesActions, bound, Nat.lt_of_not_ge bound]

-- Byte-level controls include a sparse ID beyond the 32-bit parser limit,
-- polarity, mixed hint groups, full consumption, and the UInt64 boundary.
example : decodeActions ⟨#[97,128,128,128,128,32,3,0,2,7,4,0,100,4,0]⟩ ==
    some #[.addRat (2^32) #[-1] (1,false) #[1] #[(3,#[2])], .del #[2]] := by decide
example : decodeActions ⟨#[97,2,0,0,128]⟩ = none := by decide
example : decodeActions ⟨#[97,2,1,0,0]⟩ = none := by decide
example : decodeActions ⟨#[100,2]⟩ = none := by decide
example : word maxWordBytes [128,0] = none := by decide
example : word maxWordBytes [255,255,255,255,255,255,255,255,255,1] =
    some (maxWord, []) := by decide
example : word maxWordBytes [255,255,255,255,255,255,255,255,255,2] = none := by decide

end Vesper.KernelReceipt
