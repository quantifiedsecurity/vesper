import KernelReceiptFrame
import Lean.Data.Json.FromToJson.Basic

/- Mixed receipts serialize links, ordered theory lemmas, then binary LRAT.
   The externally supplied term table, arithmetic rows and original CNF
   are deliberately absent from this decoder. -/
namespace Vesper.Kernel.Mixed

inductive AtomKind where
  | boolean | equality | integer

def atomKind : Nat → Option AtomKind
  | 0 => some .boolean
  | 1 => some .equality
  | 2 => some .integer
  | _ => none

structure Link where
  equality : Nat
  forward : Nat
  reverse : Nat

structure EqualityLemma where
  clause : List Nat
  rules : Array Nat
  left : Array Nat
  right : Array Nat
  refA : Array Nat
  refB : Array Nat

structure IntegerLemma where
  clause : List Nat
  divisors : List Int
  weights : List Int

structure Evidence where
  links : List Link
  equalities : Array EqualityLemma
  integers : Array IntegerLemma
  order : List (Nat × Nat)
  proof : ByteArray

private abbrev Reader := StateT Nat Option
private def word (bytes : ByteArray) : Reader Nat := do
  let pos ← get
  let n ← liftM (Frame.readWord bytes pos)
  set (pos + Frame.wordBytes)
  return n

private def items (bytes : ByteArray) (minimumWords maxItems : Nat) (item : Reader α) :
    Reader (Array α) := do
  let count ← word bytes
  guard (count ≤ maxItems && count * minimumWords * Frame.wordBytes ≤ bytes.size - (← get))
  let mut out := #[]
  for _ in [:count] do out := out.push (← item)
  return out

private def words (b : ByteArray) := items b 1 b.size (word b)
private def signed (n : Nat) : Int :=
  if n < 2^63 then (n : Int) else (n : Int) - 2^64

private theorem signed_eq_int64 (x : UInt64) :
    signed x.toNat = x.toInt64.toInt := by
  change signed x.toNat = x.toBitVec.toInt
  rw [BitVec.toInt_eq_toNat_cond, UInt64.toNat_toBitVec]
  unfold signed
  split <;> split <;> omega

/-- The signed multipliers and divisors in mixed_receipt.read_signed use
wrapping_i64 on the little-endian word. No mathematical precision is lost
in the independent decoder, including at the signed minimum. -/
theorem read_signed_exact {bytes : ByteArray} {pos n : Nat}
    (h : Frame.readWord bytes pos = some n) :
    n < 2^64 ∧ signed n = n.toUInt64.toInt64.toInt := by
  obtain ⟨⟨value, stop⟩, found, eq⟩ := Option.map_eq_some_iff.mp h
  change value = n at eq
  subst value
  have bound := (Vesper.KernelReceipt.readLE64_spec.mp found).2.2.2
  exact ⟨bound, by rw [← signed_eq_int64, show n.toUInt64.toNat = n from Nat.mod_eq_of_lt bound]⟩


private def maxLemmas := 256
private def linkFields := 3
private def equalityLemmaFields := 6
private def integerLemmaFields := 3
private def decode (b : ByteArray) (atoms : Nat) : Reader Evidence := do
  let links ← items b linkFields atoms (do return ⟨← word b, ← word b, ← word b⟩)
  let equalities ← items b equalityLemmaFields maxLemmas (do
    return ⟨(← words b).toList, ← words b, ← words b, ← words b, ← words b, ← words b⟩)
  let integers ← items b integerLemmaFields (maxLemmas - equalities.size) (do
    return ⟨(← words b).toList, (← words b).toList.map signed, (← words b).toList.map signed⟩)
  let kinds ← words b
  let indices ← words b
  guard (kinds.size == indices.size && kinds.size == equalities.size + integers.size)
  let order := kinds.toList.zip indices.toList
  guard (order.eraseDups.length == order.length)
  return ⟨links.toList, equalities, integers, order, b.extract (← get) b.size⟩

def decodeEvidence (bytes : ByteArray) (atoms : Nat) : Option Evidence := do
  guard (bytes.size ≤ Frame.maxBytes)
  (decode bytes atoms).run' 0

-- These arrays are supplied by the caller, independently of the serialized
-- proof. Term children and initial clauses use structured lists so offsets
-- cannot accidentally join two different applications or clauses.
structure NodeInput where
  symbol : Nat
  children : List Nat
deriving Lean.FromJson

structure AtomInput where
  kind : Nat
  left : Nat
  right : Nat
  coefficients : List Int
  bound : Int
deriving Lean.FromJson

structure Query where
  clauses : List (List Nat)
  nodes : Array NodeInput
  atoms : Array AtomInput
  columns : Nat
  termColumns : Array (Option Nat)
  derived : Bool := false
deriving Lean.FromJson

def fromJson (j : Lean.Json) : Except String Query := do
  let obj ← j.getObj?
  if obj.contains "derived" then Lean.fromJson? j
  else Lean.fromJson? (j.setObjVal! "derived" (.bool false))
end Vesper.Kernel.Mixed
