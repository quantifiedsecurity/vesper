import ExtractorSoundness
import VesperExtracted.ProductionWideMultiply
import VesperExtracted.SaturatingProduction
import VesperExtracted.SignedProductInput

namespace VesperProofs.SignedProduct

open Vesper.Generator.OwnedIR
open Vesper.ExtractorSoundness (invokeEmitted invocation_correspondence)

private def fixtureFuel : Nat := 12

private def returnedWord (result : Option Result) : Option UInt64 := do
  let .word word ← result.map Result.value | none
  return word

private def agrees (name : String) (left right result : UInt64) : Prop :=
  returnedWord (invokeEmitted sourceProgram fixtureFuel name [.word left, .word right]) =
    some result

private def word8 (value : Int8) : UInt64 := value.toBitVec.toNat.toUInt64
private def word16 (value : Int16) : UInt64 := value.toBitVec.toNat.toUInt64
private def word32 (value : Int32) : UInt64 := value.toBitVec.toNat.toUInt64
private def word64 (value : Int64) : UInt64 := value.toBitVec.toNat.toUInt64

private def agrees8 (left right : Int8) : Prop :=
  agrees "saturating_mul_i8" (word8 left) (word8 right) (word8 (Vesper.saturating_mul_i8 left right))

private def agrees16 (left right : Int16) : Prop :=
  agrees "saturating_mul_i16" (word16 left) (word16 right) (word16 (Vesper.saturating_mul_i16 left right))

private def agrees32 (left right : Int32) : Prop :=
  agrees "saturating_mul_i32" (word32 left) (word32 right) (word32 (Vesper.saturating_mul_i32 left right))

-- Reduce the source interpreter once per comparison. Expanding the monadic
-- compiler directly duplicates continuations across the clamp's branches.
private theorem agrees_source (name : String) (left right result : UInt64)
    (h : returnedWord (invoke sourceProgram fixtureFuel name [.word left, .word right]) =
      some result) : agrees name left right result := by
  unfold agrees
  rw [invocation_correspondence]
  exact h

/-- The fresh PlaceIR and Lean emissions agree below, above, and within the
signed byte range, across the call to the production clamp helper. -/
theorem signed_byte_clamp : agrees8 (-128) 2 ∧ agrees8 (-128) (-1) ∧ agrees8 (-3) 2 := by
  refine ⟨?_, ?_, ?_⟩ <;> unfold agrees8 <;> apply agrees_source <;> rfl

/-- The same three return paths agree at the signed halfword width. -/
theorem signed_halfword_clamp :
    agrees16 (-32768) 2 ∧ agrees16 (-32768) (-1) ∧ agrees16 (-3) 2 := by
  refine ⟨?_, ?_, ?_⟩ <;> unfold agrees16 <;> apply agrees_source <;> rfl

/-- The emitted 32-bit multiplier and clamp agree with the source at both
overflow boundaries and at an in-range negative product. -/
theorem signed_word_clamp :
    agrees32 (-2147483648) 2 ∧ agrees32 (-2147483648) (-1) ∧ agrees32 (-3) 2 := by
  refine ⟨?_, ?_, ?_⟩ <;> unfold agrees32 <;> apply agrees_source <;> rfl

private theorem wideFrame (extra : Nat) (left right : UInt64) :
    invoke sourceProgram (extra + 1) "mul_wide" [.word left, .word right] =
      some ⟨.pair (.word (Vesper.mul_wide left right).1) (.word (Vesper.mul_wide left right).2),
        [], []⟩ :=
  rfl

/-- Both returned words of the single-block production helper agree on all inputs. -/
theorem wide_product_pair (left right : UInt64) :
    (invokeEmitted sourceProgram 1 "mul_wide" [.word left, .word right]).map Result.value =
      some (.pair (.word (Vesper.mul_wide left right).1) (.word (Vesper.mul_wide left right).2)) := by
  rw [invocation_correspondence]
  rw [wideFrame 0]
  rfl

/-- The unsigned wrapper selects the same result on both branches for every input. -/
theorem unsigned_doubleword_product (left right : UInt64) :
    returnedWord (invokeEmitted sourceProgram 3 "saturating_mul_u64" [.word left, .word right]) =
      some (Vesper.saturating_mul_u64 left right) := by
  rw [invocation_correspondence]
  change returnedWord
    (let condition : UInt64 := if ((Vesper.mul_wide left right).2 == 0) != true then 1 else 0
     if condition == 1 then some ⟨.word 18446744073709551615, [], []⟩
     else if condition == 0 then some ⟨.word (Vesper.mul_wide left right).1, [], []⟩ else none) =
    some (if (Vesper.mul_wide left right).2 != 0 then 18446744073709551615 else
      (Vesper.mul_wide left right).1)
  cases highZero : ((Vesper.mul_wide left right).2 == 0) <;> simp_all [returnedWord]

/-- The fresh source IR computes the exact unsigned product clamped to one word. -/
theorem unsigned_doubleword_specification (left right : UInt64) :
    (returnedWord (invoke sourceProgram 3 "saturating_mul_u64" [.word left, .word right])).map
      UInt64.toNat = some (min (left.toNat * right.toNat) (UInt64.size - 1)) := by
  rw [← invocation_correspondence, unsigned_doubleword_product]
  exact congrArg some (ProductionWideMultiply.emitted_saturation_matches left right)

private theorem magnitudeFrame (extra : Nat) (value : Int64) :
    invoke sourceProgram (extra + 3) "magnitude_i64" [.word (word64 value)] =
      some ⟨.word (Vesper.magnitude_i64 value), [], []⟩ := by
  change
    (let condition : UInt64 := if WordWidth.less .bits64 true (word64 value) 0 then 1 else 0
     let word := WordWidth.signedCast .bits64 .bits64 (word64 value)
     if condition == 1 then some (Result.mk (.word (0 - word)) [] [])
     else if condition == 0 then some (Result.mk (.word word) [] []) else none) =
    some (Result.mk (.word (if value < 0 then 0 - UInt64.ofInt value.toInt else
      UInt64.ofInt value.toInt)) [] [])
  have sameComparison : WordWidth.less .bits64 true (word64 value) 0 = decide (value < 0) := by
    simp [WordWidth.less, WordWidth.bits, word64, Int64.lt_iff_toInt_lt]
  have sameBits : WordWidth.signedCast .bits64 .bits64 (word64 value) = UInt64.ofInt value.toInt := by
    apply UInt64.toNat_inj.mp
    simp [WordWidth.signedCast, WordWidth.bits, word64]
    symm
    rw [UInt64.ofInt, UInt64.toNat_ofNat']
    change (BitVec.ofInt 64 value.toBitVec.toInt).toNat % 2^64 = _
    rw [BitVec.ofInt_toInt, Nat.mod_eq_of_lt value.toBitVec.isLt]
    rfl
  rw [sameComparison, sameBits]
  by_cases negative : value < 0 <;> simp [negative]

/-- The magnitude helper agrees for every signed word, including the signed minimum. -/
theorem signed_magnitude (value : Int64) :
    returnedWord (invokeEmitted sourceProgram 3 "magnitude_i64" [.word (word64 value)]) =
      some (Vesper.magnitude_i64 value) := by
  rw [invocation_correspondence, magnitudeFrame 0]
  rfl

/-- The saturation bound agrees for each sign. -/
theorem signed_bound (negative : Bool) :
    returnedWord (invokeEmitted sourceProgram 3 "bound_i64" [.word (if negative then 1 else 0)]) =
      some (word64 (Vesper.bound_i64 negative)) := by
  cases negative <;> decide +kernel

theorem source_and_emitted_caller (name : String) (left right : UInt64) :
    invokeEmitted sourceProgram fixtureFuel name [.word left, .word right] =
      invoke sourceProgram fixtureFuel name [.word left, .word right] :=
  invocation_correspondence sourceProgram fixtureFuel name [.word left, .word right] (fun _ _ => false)

private abbrev positiveBoundWord : UInt64 := 9223372036854775807
private abbrev negativeBoundWord : UInt64 := 9223372036854775808

private def signedModel : Function :=
  (sourceProgram.lookup "saturating_mul_i64").getD ⟨"", [], []⟩

private def finishState (lo hi : UInt64) (locals : Locals) (regs : Regs) : State :=
  ⟨[("$slot14_lo", .word lo), ("$slot15_hi", .word hi)] ++ locals, regs, []⟩

private def finishResult (word : UInt64) : Option Result :=
  some ⟨.word word, [], []⟩

private theorem positive_finish (lo hi : UInt64) (locals : Locals) (regs : Regs) :
    run evalSourceBlock returnValues sourceProgram (fun _ _ => false) 8 signedModel 2
      (finishState lo hi locals regs) =
    (if hi == 0 then
      if (positiveBoundWord : UInt64) < lo then finishResult positiveBoundWord
      else finishResult lo
    else finishResult positiveBoundWord) := by
  change
    (let high : UInt64 := if (hi == 0) != true then 1 else 0
     if high == 1 then finishResult positiveBoundWord
     else if high == 0 then
       let overflow : UInt64 :=
         if WordWidth.less .bits64 false positiveBoundWord lo then 1 else 0
       if overflow == 1 then finishResult positiveBoundWord
       else if overflow == 0 then finishResult (WordWidth.signedCast .bits64 .bits64 lo)
       else none
     else none) = _
  have cast : WordWidth.signedCast .bits64 .bits64 lo = lo := by
    simp [WordWidth.signedCast, WordWidth.bits]
  have compare : WordWidth.less .bits64 false positiveBoundWord lo =
      decide ((positiveBoundWord : UInt64) < lo) := by
    simp [WordWidth.less, WordWidth.bits, UInt64.lt_iff_toNat_lt, positiveBoundWord]
  rw [cast, compare]
  cases h : (hi == 0) <;> simp_all
private theorem negative_finish (lo hi : UInt64) (locals : Locals) (regs : Regs) :
    run evalSourceBlock returnValues sourceProgram (fun _ _ => false) 8 signedModel 1
      (finishState lo hi locals regs) =
    (if hi == 0 then
      if (negativeBoundWord : UInt64) < lo then finishResult negativeBoundWord
      else finishResult (0 - lo)
    else finishResult negativeBoundWord) := by
  change
    (let high : UInt64 := if (hi == 0) != true then 1 else 0
     if high == 1 then finishResult negativeBoundWord
     else if high == 0 then
       let overflow : UInt64 :=
         if WordWidth.less .bits64 false negativeBoundWord lo then 1 else 0
       if overflow == 1 then finishResult negativeBoundWord
       else if overflow == 0 then finishResult (WordWidth.signedCast .bits64 .bits64 (0 - lo))
       else none
     else none) = _
  have cast : WordWidth.signedCast .bits64 .bits64 (0 - lo) = 0 - lo := by
    generalize 0 - lo = word
    simp [WordWidth.signedCast, WordWidth.bits]
  have compare : WordWidth.less .bits64 false negativeBoundWord lo =
      decide ((negativeBoundWord : UInt64) < lo) := by
    simp [WordWidth.less, WordWidth.bits, UInt64.lt_iff_toNat_lt, negativeBoundWord]
  rw [cast, compare]
  cases h : (hi == 0) <;> simp_all

private def bitWord (flag : Bool) : UInt64 := if flag then 1 else 0

private def signWord (a b : Int64) : UInt64 :=
  bitWord ((bitWord (WordWidth.less .bits64 true (word64 a) 0) ==
    bitWord (WordWidth.less .bits64 true (word64 b) 0)) != true)

private def initial (a b : Int64) : State :=
  ⟨[("a", .word (word64 a)), ("b", .word (word64 b))], [], []⟩

/-- Entry rows before the first helper call establish the two sign bits and their parity. -/
private def afterSign (a b : Int64) : State :=
  ⟨("$slot7_negative", .word (signWord a b)) :: (initial a b).locals,
    [(9, .word (word64 a)), (8, .unit), (6, .word (signWord a b)),
     (5, .word (bitWord (WordWidth.less .bits64 true (word64 b) 0))), (4, .word 0),
     (3, .word (word64 b)), (2, .word (bitWord (WordWidth.less .bits64 true (word64 a) 0))),
     (1, .word 0), (0, .word (word64 a))], []⟩

private def afterLeft (a b : Int64) : State :=
  { afterSign a b with regs := (10, .word (Vesper.magnitude_i64 a)) :: (afterSign a b).regs }

private def afterRight (a b : Int64) : State :=
  { afterLeft a b with regs :=
    [(12, .word (Vesper.magnitude_i64 b)), (11, .word (word64 b))] ++ (afterLeft a b).regs }

private def product (a b : Int64) : UInt64 × UInt64 :=
  Vesper.mul_wide (Vesper.magnitude_i64 a) (Vesper.magnitude_i64 b)

private def productPair (a b : Int64) : Value :=
  .pair (.word (product a b).1) (.word (product a b).2)

private def afterWide (a b : Int64) : State :=
  { afterRight a b with regs := (13, productPair a b) :: (afterRight a b).regs }

private def entryState (a b : Int64) : State :=
  finishState (product a b).1 (product a b).2 (afterWide a b).locals
    ([(17, .word (signWord a b)), (16, .unit)] ++ (afterWide a b).regs)

private def entryCode : List (Nat × Instr) :=
  ((signedModel.blocks[0]?).map Block.code).getD []

private abbrev runModel := run evalSourceBlock returnValues sourceProgram (fun _ _ => false)

private def entryCall : Invoke := fun name modes values => do
  let target ← sourceProgram.lookup name
  guard (target.params.length == values.length && target.params.map Prod.snd == modes)
  runModel 8 target 0 ⟨(target.params.map Prod.fst).zip values, [], []⟩

private def evalSlice (start count : Nat) (state : State) : Option State :=
  evalSourceBlock 9 entryCall ((entryCode.drop start).take count) state

private theorem evalSign (a b : Int64) : evalSlice 0 9 (initial a b) = some (afterSign a b) := rfl

private theorem evalLeft (a b : Int64) : evalSlice 9 1 (afterSign a b) = some (afterLeft a b) := by
  change (do
    let result ← invoke sourceProgram 8 "magnitude_i64" [.word (word64 a)]
    guard (0 == result.outputs.length)
    pure (State.mk (afterSign a b).locals ((10, result.value) :: (afterSign a b).regs) result.calls)) >>= some = _
  have known : invoke sourceProgram 8 "magnitude_i64" [.word (word64 a)] =
      some ⟨.word (Vesper.magnitude_i64 a), [], []⟩ := magnitudeFrame 5 a
  rw [known]
  rfl

private theorem evalRight (a b : Int64) : evalSlice 10 2 (afterLeft a b) = some (afterRight a b) := by
  change (do
    let result ← invoke sourceProgram 8 "magnitude_i64" [.word (word64 b)]
    guard (0 == result.outputs.length)
    pure { afterLeft a b with regs :=
      [(12, result.value), (11, .word (word64 b))] ++ (afterLeft a b).regs, calls := result.calls }) >>= some = _
  have known : invoke sourceProgram 8 "magnitude_i64" [.word (word64 b)] =
      some ⟨.word (Vesper.magnitude_i64 b), [], []⟩ := magnitudeFrame 5 b
  rw [known]
  rfl

private theorem evalWide (a b : Int64) : evalSlice 12 1 (afterRight a b) = some (afterWide a b) := by
  change (do
    let result ← invoke sourceProgram 8 "mul_wide"
      [.word (Vesper.magnitude_i64 a), .word (Vesper.magnitude_i64 b)]
    guard (0 == result.outputs.length)
    pure (State.mk (afterRight a b).locals ((13, result.value) :: (afterRight a b).regs)
      result.calls)) >>= some = _
  rw [show 8 = 7 + 1 by rfl, wideFrame]
  rfl

private theorem evalPair (a b : Int64) : evalSlice 13 2 (afterWide a b) = some (entryState a b) := rfl

/-- Split at the three helper calls so each callee's checked result can be reused. -/
private theorem evalEntry (a b : Int64) :
    evalSourceBlock 9 entryCall entryCode (initial a b) = some (entryState a b) := by
  have partition : entryCode = (entryCode.drop 0).take 9 ++ (entryCode.drop 9).take 1 ++
      (entryCode.drop 10).take 2 ++ (entryCode.drop 12).take 1 ++ (entryCode.drop 13).take 2 := rfl
  conv => lhs; arg 3; rw [partition]
  simp only [evalSourceBlock, List.foldlM_append]
  change (((evalSlice 0 9 (initial a b) >>= evalSlice 9 1) >>= evalSlice 10 2) >>=
    evalSlice 12 1) >>= evalSlice 13 2 = _
  simp [evalSign, evalLeft, evalRight, evalWide, evalPair]

private def negateProduct (a b : Int64) : Bool := decide (a < 0) != decide (b < 0)

private theorem signWord_eq (a b : Int64) : signWord a b = bitWord (negateProduct a b) := by
  have compare (x : Int64) : WordWidth.less .bits64 true (word64 x) 0 = decide (x < 0) := by
    simp [WordWidth.less, WordWidth.bits, word64, Int64.lt_iff_toInt_lt]
  unfold signWord negateProduct
  rw [compare, compare]
  by_cases ha : a < 0 <;> by_cases hb : b < 0 <;> simp [ha, hb, bitWord]

private def selectProduct (negative : Bool) (lo hi : UInt64) : UInt64 :=
  let limit : UInt64 := if negative then negativeBoundWord else positiveBoundWord
  if hi != 0 || decide (limit < lo) then limit
  else if negative then 0 - lo else lo

/-- Enter the appropriate signed path with the product words and the caller's actual frame. -/
private theorem signed_source_product (a b : Int64) :
    invoke sourceProgram 9 "saturating_mul_i64" [.word (word64 a), .word (word64 b)] =
      finishResult (selectProduct (negateProduct a b) (product a b).1 (product a b).2) := by
  change (do
    let frame ← evalSourceBlock 9 entryCall entryCode (initial a b)
    let .word signed ← frame.regs.lookup 17 | none
    if signed == 1 then runModel 8 signedModel 1 frame
    else if signed == 0 then runModel 8 signedModel 2 frame else none) = _
  rw [evalEntry]
  change (if signWord a b == 1 then runModel 8 signedModel 1 (entryState a b)
    else if signWord a b == 0 then runModel 8 signedModel 2 (entryState a b) else none) = _
  rw [signWord_eq]
  unfold entryState runModel
  rw [positive_finish, negative_finish]
  cases hsign : negateProduct a b <;> cases hhigh : ((product a b).2 == 0) <;>
    simp_all [bitWord, selectProduct]
  all_goals split <;> rfl

private theorem readSignedBits (word : UInt64) :
    word64 (Int64.ofInt (word.toNat : Int)) = word := by
  apply UInt64.toNat_inj.mp
  simp [word64, Int64.toBitVec_ofInt]

private theorem emitted_selectProduct (a b : Int64) :
    word64 (Vesper.saturating_mul_i64 a b) =
      selectProduct (negateProduct a b) (product a b).1 (product a b).2 := by
  unfold Vesper.saturating_mul_i64 Vesper.«$block_saturating_mul_i64_0» product
  dsimp only
  generalize Vesper.mul_wide (Vesper.magnitude_i64 a) (Vesper.magnitude_i64 b) = words
  obtain ⟨lo, hi⟩ := words
  change word64 (if negateProduct a b then Vesper.«$block_saturating_mul_i64_1» lo hi
    else Vesper.«$block_saturating_mul_i64_2» lo hi) = selectProduct (negateProduct a b) lo hi
  cases hsign : negateProduct a b <;> cases hhigh : (hi != 0) <;>
    simp only [hhigh, Bool.false_eq_true, reduceIte, selectProduct, Bool.false_or, Bool.true_or,
      Vesper.«$block_saturating_mul_i64_1», Vesper.«$block_saturating_mul_i64_2»,
      Vesper.«$block_saturating_mul_i64_4», Vesper.«$block_saturating_mul_i64_5»,
      Vesper.«$block_saturating_mul_i64_10», Vesper.«$block_saturating_mul_i64_11»,
      Id.run, pure] <;> try rfl
  all_goals
    split <;> rename_i bound <;>
      simp only [bound, reduceIte, Vesper.«$block_saturating_mul_i64_6», Vesper.«$block_saturating_mul_i64_12»,
        Vesper.«$block_saturating_mul_i64_7», Vesper.«$block_saturating_mul_i64_13»,
        Vesper.«$block_saturating_mul_i64_8», Vesper.«$block_saturating_mul_i64_14»,
        Vesper.«$block_saturating_mul_i64_15», Vesper.«$block_saturating_mul_i64_9»,
        Vesper.«$block_saturating_mul_i64_3», Id.run, pure] <;> first | rfl | exact readSignedBits _

/-- The complete signed invocation agrees with the emitted Lean definition for every input. -/
theorem signed_doubleword_product (a b : Int64) :
    invoke sourceProgram 9 "saturating_mul_i64" [.word (word64 a), .word (word64 b)] =
      finishResult (word64 (Vesper.saturating_mul_i64 a b)) := by
  rw [signed_source_product, emitted_selectProduct]

private def asSignedInt (result : Option Result) : Option Int := do
  let .word word ← result.map Result.value | none
  return word.toInt64.toInt

/-- The fresh source IR computes the exact signed product clamped to the signed word range. -/
theorem signed_doubleword_specification (a b : Int64) :
    asSignedInt (invoke sourceProgram 9 "saturating_mul_i64" [.word (word64 a), .word (word64 b)]) =
      some (min Int64.maxValue.toInt (max Int64.minValue.toInt (a.toInt * b.toInt))) := by
  rw [signed_doubleword_product]
  change some (word64 (Vesper.saturating_mul_i64 a b)).toInt64.toInt = _
  have roundtrip (x : Int64) : (word64 x).toInt64 = x := by simp [word64]
  rw [roundtrip]
  exact congrArg some (ProductionSignedMultiply.emitted_signed_saturation_matches a b)

end VesperProofs.SignedProduct
