import KernelReceiptFrame
import KernelLRAT
import CertificateTheory
import ReceiptModel
import KernelMixedReceipt
import KernelGoalInput
import KernelDatatypeReceipt
import KernelWordAIG

namespace Vesper.Kernel.Stream

open Vesper.CertificateTheory
open Vesper.ReceiptModel

-- These are Coma's persisted record tags. The external obligation determines
-- the allowed family; the record never supplies its own matrix or CNF.
private def modelTag : UInt8 := 1
private def refutationTag : UInt8 := 2
private def mixedTag : UInt8 := 3
private def integerTag : UInt8 := 4
private def roundedTag : UInt8 := 5
private def datatypeTag : UInt8 := 6
private def splitTag : UInt8 := 7
private def integerModelTag : UInt8 := 8
private def datatypeModelTag : UInt8 := 9

private def maxRows := 256
private def maxColumns := 64
private def maxInputLimbs := 128
private def bitsPerLimb := 32
private def maxDecimalBytes := maxInputLimbs * 10 + 1
private def decimalMember (bytes : ByteArray) : Option Int := do
  guard (0 < bytes.size && bytes.size ≤ maxDecimalBytes)
  -- from_decimal accepts leading zeroes and negative zero. Lean's decimal
  -- reader uses the same optional-minus/ASCII-digits grammar.
  let n ← (← String.fromUTF8? bytes).toInt?
  guard (n.natAbs < 2 ^ (maxInputLimbs * bitsPerLimb))
  return n

private def words (xs : Array UInt64) := xs.toList.map UInt64.toNat

inductive Claim where
  | goal (q : Obligation.Goal) (literals offsets : Array UInt64)
  | refutation (literals offsets : Array UInt64)
  | model (variables : Nat) (literals offsets : Array UInt64)
  | integer (columns : Nat) (rows : List Row)
  | integerModel (columns : Nat) (rows : List Row)
  | mixed (q : Mixed.Query)
  | datatype (q : Datatype.Query)
  | datatypeModel (q : Datatype.Query) (signatures : List Datatype.Signature)
  | word (q : WordAIG.Query) (model : Bool)

abbrev Expected := Frame.Request Claim

def Claim.Valid : Claim → Prop
  | .goal q _ _ => GoalInput.Valid q
  | .refutation ls os => ∀ assignment, LRAT.evalFlat ls os assignment = false
  | .model _ ls os => ∃ v, Satisfies v (words ls) (words os)
  | .integer _ rows => ∀ x, ¬ ∀ r ∈ rows, r.Holds x
  | .integerModel _ rows => ∃ x, ∀ r ∈ rows, r.Holds x
  | .mixed q => Mixed.Valid q
  | .datatype q => Datatype.Valid q
  | .datatypeModel q ds => Datatype.InhabitedQuery q ds
  | .word q wantsModel => WordAIG.Valid q wantsModel

private def readIntegers (bytes : ByteArray) (pos expected : Nat) : Option (List Int × Nat) := do
  let count ← Frame.readWord bytes pos
  guard (count == expected && count ≤ maxRows)
  let mut p := pos + Frame.wordBytes
  let mut values := #[]
  for _ in [:count] do
    let len ← Frame.readWord bytes p
    p := p + Frame.wordBytes
    guard (0 < len && len ≤ maxDecimalBytes && p + len ≤ bytes.size)
    let n ← decimalMember (bytes.extract p (p + len))
    values := values.push n
    p := p + len
  return (values.toList, p)

#guard (decimalMember "01".toUTF8 == some 1)
#guard (decimalMember "-0".toUTF8 == some 0)
#guard (decimalMember "-".toUTF8 == none)
#guard (decimalMember "+1".toUTF8 == none)
#guard (decimalMember "1 ".toUTF8 == none)
#guard (decimalMember ⟨#[255]⟩ == none)

private inductive IntegerProof where
  | combination (weights divisors : List Int)
  | split (column : Nat) (floor : Int) (left right : List Int)

private def integerProof (columns rows : Nat) (tag : UInt8) (bytes : ByteArray) :
    Option IntegerProof := do
  if tag == splitTag then
    let column ← Frame.readWord bytes 0
    guard (column < columns)
    let (floors, p) ← readIntegers bytes Frame.wordBytes 1
    let [floor] := floors | none
    let (left, p) ← readIntegers bytes p (rows + 1)
    let (right, endPos) ← readIntegers bytes p (rows + 1)
    guard (endPos == bytes.size)
    return .split column floor left right
  guard (tag == integerTag || tag == roundedTag)
  let (weights, p) ← readIntegers bytes 0 rows
  let (divisors, endPos) ← if tag == roundedTag then readIntegers bytes p rows
                          else some (List.replicate rows 1, p)
  guard (endPos == bytes.size)
  return .combination weights divisors

private def checkIntegerPayload (columns : Nat) (rows : List Row) (tag : UInt8)
    (bytes : ByteArray) : Bool :=
  columns ≤ maxColumns && !rows.isEmpty && rows.length ≤ maxRows &&
  rows.all (fun r => r.coeffs.length == columns) &&
  match integerProof columns rows.length tag bytes with
  | none => false
  | some (.combination weights divisors) => checkInteger rows weights divisors
  | some (.split column floor left right) => checkSplit rows column floor left right

def accepts : Claim → UInt8 → ByteArray → Bool
  | .goal q ls os, tag, p => GoalInput.check q ls os tag p
  | .refutation lits offsets, tag, p => tag == refutationTag && LRAT.accepts lits offsets p
  | .model variables lits offsets, tag, p =>
    tag == modelTag && acceptModel variables (words lits) (words offsets) (p.data.toList.map UInt8.toNat)
  | .integer columns rows, tag, p => checkIntegerPayload columns rows tag p
  | .integerModel columns rows, tag, p =>
    tag == integerModelTag && columns ≤ maxColumns && rows.length ≤ maxRows &&
    match readIntegers p 0 columns with
    | none => false
    | some (values, endPos) =>
      endPos == p.size && rows.all fun r =>
        r.coeffs.length == columns && decide (dot r.coeffs (fun i => values[i]?.getD 0) ≤ r.bound)
  | .mixed q, tag, p => tag == mixedTag && Mixed.check q p
  | .datatype q, tag, p => tag == datatypeTag && Datatype.check q p
  | .datatypeModel q ds, tag, p => tag == datatypeModelTag && Datatype.checkWitness q ds p
  | .word q wantsModel, tag, p =>
    tag == (if wantsModel then modelTag else refutationTag) && WordAIG.check q wantsModel p

theorem accepts_sound (claim : Claim) (tag : UInt8) (p : ByteArray)
    (h : accepts claim tag p = true) : claim.Valid := by
  cases claim with
  | goal q ls os => exact GoalInput.check_sound h
  | word q wantsModel =>
    simp only [accepts, Bool.and_eq_true] at h
    exact WordAIG.check_sound h.2
  | datatype q =>
    simp only [accepts, Bool.and_eq_true] at h
    exact Datatype.check_sound h.2
  | datatypeModel q ds =>
    simp only [accepts, Bool.and_eq_true] at h
    exact Datatype.checkWitness_sound h.2
  | refutation ls os =>
    simp only [accepts, Bool.and_eq_true] at h
    exact LRAT.accepts_sound h.2
  | model v ls os =>
    simp only [accepts, Bool.and_eq_true] at h
    exact ⟨_, acceptModel_sound h.2⟩
  | mixed q =>
    simp only [accepts, Bool.and_eq_true] at h
    exact Mixed.check_sound h.2
  | integerModel columns rows =>
    simp only [accepts, Bool.and_eq_true] at h
    have ok := h.2
    cases hd : readIntegers p 0 columns with
    | none => simp [hd] at ok
    | some pair =>
      obtain ⟨values, endPos⟩ := pair
      simp only [hd, Bool.and_eq_true, List.all_eq_true, decide_eq_true_eq] at ok
      exact ⟨fun i => values[i]?.getD 0, fun r hr => (ok.2 r hr).2⟩
  | integer cols rows =>
    simp only [accepts, checkIntegerPayload, Bool.and_eq_true] at h
    have ok := h.2
    cases hp : integerProof cols rows.length tag p with
    | none => simp [hp] at ok
    | some witness =>
      cases witness with
      | combination ws ds => exact checkInteger_sound (by simpa [hp] using ok)
      | split c f l r => exact checkSplit_sound (by simpa [hp] using ok)

def check := Frame.check accepts

theorem check_sound {qs : List Expected} {bytes : ByteArray} (h : check qs bytes = true) :
    ∀ q ∈ qs, q.claim.Valid := Frame.check_sound accepts_sound h

end Vesper.Kernel.Stream
