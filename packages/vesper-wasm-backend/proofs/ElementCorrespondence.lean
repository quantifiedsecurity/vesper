import ElementExtracted
import ScopedMemory

namespace Vesper.ElementCorrespondence

open ScopedMemory ScopedMemory.Workers

-- Decode against the independent Wasm opcode table, so a change to the
-- Vesper emitter must still satisfy the byte-level specification.
@[match_pattern] def i64Load : UInt8 := 41
@[match_pattern] def i64Load8U : UInt8 := 49
@[match_pattern] def i64Store : UInt8 := 55
@[match_pattern] def i64Store8 : UInt8 := 60
@[match_pattern] def i64Const : UInt8 := 66
@[match_pattern] def i64Add : UInt8 := 124
@[match_pattern] def i64Shl : UInt8 := 134
@[match_pattern] def i32Wrap : UInt8 := 167
@[match_pattern] def wordLog : UInt8 := 3
def wordBytes : Nat := 8
def bitsInByte : Nat := 8
def scaledAddCount : Nat := 3
def positiveLebLimit : UInt8 := 64

def stride (byte : Bool) : Nat := if byte then 1 else wordBytes

theorem stride_exact (byte : Bool) : (element_stride byte).toNat = stride byte := by
  cases byte <;> rfl

def addressCode (wide byte : Bool) : List UInt8 :=
  (if byte then [] else [i64Const, wordLog, i64Shl]) ++ [i64Add] ++ if wide then [] else [i32Wrap]

def memoryCode (byte write : Bool) : List UInt8 :=
  if byte then [if write then i64Store8 else i64Load8U, 0, 0]
  else [if write then i64Store else i64Load, wordLog, 0]

theorem address_emission (bytes : Array UInt8) (wide byte : Bool) :
    (emit_element_address bytes wide (element_stride byte)).2.toList =
      bytes.toList ++ addressCode wide byte ∧
    (emit_element_address bytes wide (element_stride byte)).1.toNat =
      (if byte then 1 else scaledAddCount) + (if wide then 0 else 1) := by
  cases wide <;> cases byte <;>
    simp [emit_element_address, element_stride, addressCode, Id.run, pure, i64Const, i64Add,
      wordLog, i64Shl, i32Wrap, scaledAddCount]

theorem memory_emission (bytes : Array UInt8) (byte write : Bool) :
    (emit_element_memory bytes (element_stride byte) write).2.toList =
      bytes.toList ++ memoryCode byte write := by
  cases byte <;> cases write <;>
    simp [emit_element_memory, element_stride, memoryCode, Id.run, pure, i64Load, i64Load8U,
      i64Store, i64Store8, wordLog]

def width (wide : Bool) : Nat := if wide then 64 else 32

/-- Interpret the scalar address instructions. Local.get has already
placed the i64 index and base on top of the stack. i64.const here takes
a nonnegative signed single-byte LEB. An unexpected opcode, immediate
or address type is rejected. -/
def executeAddress (wide : Bool) : List UInt8 → List UInt64 → Option Nat
  | [], [a] => if wide then some a.toNat else none
  | [i32Wrap], [a] => if wide then none else some a.toUInt32.toNat
  | i64Const :: n :: rest, stack =>
    if n < positiveLebLimit then executeAddress wide rest (n.toUInt64 :: stack) else none
  | i64Shl :: rest, amount :: i :: stack =>
    executeAddress wide rest ((i <<< amount) :: stack)
  | i64Add :: rest, i :: a :: stack =>
    executeAddress wide rest ((a + i) :: stack)
  | _, _ => none

def emittedAddress (wide byte : Bool) (base index : UInt64) : Option Nat :=
  let code := (emit_element_address #[] wide (element_stride byte)).2.toList
  executeAddress wide code [index, base]

theorem address_decoded (wide byte : Bool) (base index : UInt64) :
    emittedAddress wide byte base index =
      some ((base.toNat + index.toNat * stride byte) % 2 ^ width wide) := by
  unfold emittedAddress
  have evaluated : executeAddress wide (addressCode wide byte) [index, base] =
      let result := base + (if byte then index else index <<< wordLog.toUInt64)
      some (if wide then result.toNat else result.toUInt32.toNat) := by
    cases wide <;> cases byte <;> rfl
  rw [(address_emission #[] wide byte).1, Array.toList_empty, List.nil_append, evaluated]
  cases wide <;> cases byte <;>
    simp [stride, width, wordLog, wordBytes, UInt64.toNat_toUInt32,
      UInt64.toNat_shiftLeft, UInt64.toNat_add, Nat.shiftLeft_eq, Nat.add_mod_mod]

/-- Only heap zero, natural alignment and no displacement. -/
def decodeMemory : List UInt8 → Option (Bool × Nat)
  | [i64Load8U, 0, 0] => some (false, 1)
  | [i64Store8, 0, 0] => some (true, 1)
  | [i64Load, wordLog, 0] => some (false, wordBytes)
  | [i64Store, wordLog, 0] => some (true, wordBytes)
  | _ => none

def emittedMemory (byte write : Bool) : Option (Bool × Nat) :=
  decodeMemory (emit_element_memory #[] (element_stride byte) write).2.toList

theorem memory_decoded (byte write : Bool) :
    emittedMemory byte write = some (write, stride byte) := by
  unfold emittedMemory
  rw [memory_emission]
  cases byte <;> cases write <;> rfl

/-- A view is an arbitrary chain of emitted sub-slices, after the
runtime interval checks. Only the root pointer is an input. In particular,
a child pointer need not be assumed to lie in the granted interval. -/
inductive View (wide byte : Bool) (base : BitVec (width wide)) (count : Nat) :
    Nat → Nat → UInt64 → Prop where
  | root {ptr : UInt64} :
    ptr.toNat = base.toNat → View wide byte base count 0 count ptr
  | slice {lo hi ptr child} {first last : UInt64} :
    View wide byte base count lo hi ptr →
    first.toNat ≤ last.toNat → lo + last.toNat ≤ hi →
    emittedAddress wide byte ptr first = some child.toNat →
    View wide byte base count (lo + first.toNat) (lo + last.toNat) child

variable {wide byte : Bool} {base : BitVec (width wide)} {count lo hi : Nat}
    {ptr : UInt64}

def Fits (base : BitVec (width wide)) (byte : Bool) (count : Nat) : Prop :=
  base.toNat + count * stride byte ≤ 2 ^ width wide

theorem stride_positive (byte : Bool) : 0 < stride byte := by
  cases byte <;> decide

theorem valid_offset (fits : Fits base byte count) {i : Nat} (inside : i < count) :
    base.toNat + i * stride byte < 2 ^ width wide := by
  exact Nat.lt_of_lt_of_le (Nat.add_lt_add_left
    (Nat.mul_lt_mul_of_pos_right inside (stride_positive _)) _) fits

theorem View.bounds (view : View wide byte base count lo hi ptr) :
    lo ≤ hi ∧ hi ≤ count := by
  induction view <;> omega

/-- At a one-past-the-end empty view, the base may wrap to zero. Such
a view permits no access. Every nonempty descendant is exact. -/
theorem View.exact (view : View wide byte base count lo hi ptr)
    (fits : Fits base byte count) (nonempty : lo < hi) :
    ptr.toNat = base.toNat + lo * stride byte := by
  induction view with
  | root origin => simpa using origin
  | @slice lo hi ptr child first last parent ordered within emitted ih =>
    have inside : lo + first.toNat < count := by have := parent.bounds; omega
    rw [address_decoded, ih (by omega)] at emitted
    rw [Nat.add_assoc, ← Nat.add_mul, Nat.mod_eq_of_lt (valid_offset fits inside)] at emitted
    exact (Option.some.inj emitted).symm

theorem indexed (view : View wide byte base count lo hi ptr)
    (fits : Fits base byte count) {index : UInt64} (within : lo + index.toNat < hi) :
    emittedAddress wide byte ptr index =
      some (base.toNat + (lo + index.toNat) * stride byte) := by
  rw [address_decoded, view.exact fits (by omega), Nat.add_assoc, ← Nat.add_mul]
  exact congrArg some (Nat.mod_eq_of_lt (valid_offset fits (Nat.lt_of_lt_of_le within view.bounds.2)))

/-- One physical byte of the decoded instruction, including little-endian
stores. A lane outside the decoded footprint cannot produce a request. -/
def request (wide byte : Bool) (ptr index : UInt64) (write : Bool)
    (value : UInt64) (lane : Nat) : Option Op := do
  let atByte ← emittedAddress wide byte ptr index
  let (store, bytes) ← emittedMemory byte write
  if lane < bytes then
    let a := atByte + lane
    if store then some (.store a (value >>> UInt64.ofNat (bitsInByte * lane)).toUInt8)
    else some (.load a)
  else none

def stepBytes (wide byte : Bool) : BitVec (width wide) :=
  BitVec.ofNat (width wide) (stride byte)

theorem stride_value (wide byte : Bool) :
    (stepBytes wide byte).toNat = stride byte := by
  cases wide <;> cases byte <;> decide

theorem request_exact (view : View wide byte base count lo hi ptr)
    (fits : Fits base byte count) {index : UInt64} (within : lo + index.toNat < hi)
    (write : Bool) (value : UInt64) (lane : Nat) :
    let a := base.toNat + (lo + index.toNat) * stride byte + lane
    request wide byte ptr index write value lane =
      if lane < stride byte then
        if write then some (.store a (value >>> UInt64.ofNat (bitsInByte * lane)).toUInt8)
        else some (.load a)
      else none := by
  simp [request, indexed view fits within, memory_decoded]

theorem request_covered (view : View wide byte base count lo hi ptr)
    (fits : Fits base byte count) {index : UInt64} (within : lo + index.toNat < hi)
    {write : Bool} {value : UInt64} {lane : Nat} {op : Op}
    (issued : request wide byte ptr index write value lane = some op) :
    InSlice base (stepBytes wide byte) lo hi op ∧ op.writes = write := by
  have strideBound : stride byte < 2 ^ width wide := by cases wide <;> cases byte <;> decide
  have inside := Nat.lt_of_lt_of_le within view.bounds.2
  have pos := stride_positive byte
  have indexBound : lo + index.toNat < 2 ^ width wide := by
    have := Nat.le_mul_of_pos_right (lo + index.toNat) pos
    have := valid_offset fits inside
    omega
  rw [request_exact view fits within] at issued
  split at issued
  next valid =>
    have bytes := Nat.mul_le_mul_right (stride byte) (Nat.succ_le_of_lt inside)
    rw [Nat.succ_mul] at bytes
    unfold Fits at fits
    have exactAddr :
        (address base (stepBytes wide byte) (BitVec.ofNat _ (lo + index.toNat))
          (BitVec.ofNat _ lane)).toNat =
          base.toNat + (lo + index.toNat) * stride byte + lane := by
      rw [(address_exact ..).mpr]
      all_goals rw [stride_value, BitVec.toNat_ofNat, BitVec.toNat_ofNat,
        Nat.mod_eq_of_lt indexBound, Nat.mod_eq_of_lt (Nat.lt_trans valid strideBound)]
      omega
    have read : op.address = base.toNat + (lo + index.toNat) * stride byte + lane ∧
        op.writes = write := by
      cases write <;> simp at issued <;> subst op <;> simp [Op.address, Op.writes]
    refine ⟨⟨BitVec.ofNat _ (lo + index.toNat), BitVec.ofNat _ lane, ?_, ?_, ?_,
      read.1.trans exactAddr.symm⟩, read.2⟩
    · simp [Nat.mod_eq_of_lt indexBound]
    · simpa [Nat.mod_eq_of_lt indexBound] using within
    · simpa [stride_value, Nat.mod_eq_of_lt (Nat.lt_trans valid strideBound)] using valid
  · contradiction

variable {ι L : Type} [DecidableEq ι]
    {env : Nat → Nat} {sections : ι → Section → Prop}
    {code : ScopedMemory.Workers.Code ι L}

/-- The layout certificate bounds each declared interval by the single
backing allocation. No individual request carries a machine bound. -/
structure Layout (base : BitVec (width wide)) (byte : Bool) (count : Nat)
    (env : Nat → Nat) (sections : ι → Section → Prop) : Prop where
  allocated : Fits base byte count
  bounded : ∀ i l, sections i l → env l.hi ≤ count

omit [DecidableEq ι] in
theorem Layout.fits (layout : Layout base byte count env sections) :
    ∀ i l, sections i l →
      base.toNat + env l.hi * (stepBytes wide byte).toNat ≤ 2 ^ width wide := by
  intro i l grant
  rw [stride_value]
  exact Nat.le_trans (Nat.add_le_add_left
    (Nat.mul_le_mul_right _ (layout.bounded i l grant)) _) layout.allocated

/-- The current private state determines a request. A nested view can
use any subinterval of the worker's grant. The request controls only
its local index, lane, access mode and stored value, not its address. -/
def Issued (base : BitVec (width wide)) (byte : Bool) (count : Nat)
    (env : Nat → Nat) (sections : ι → Section → Prop) (i : ι) (op : Op) : Prop :=
  ∃ l, sections i l ∧ ∃ lo hi ptr index write value lane,
    View wide byte base count lo hi ptr ∧ env l.lo ≤ lo ∧ hi ≤ env l.hi ∧
    lo + index.toNat < hi ∧ (write = true → l.mutable = true) ∧
    request wide byte ptr index write value lane = some op

omit [DecidableEq ι] in
theorem issue_covered {op : Op} {i : ι}
    (layout : Layout base byte count env sections)
    (issue : Issued base byte count env sections i op) :
    ∃ l, sections i l ∧ InSlice base (stepBytes wide byte) (env l.lo) (env l.hi) op ∧
      (op.writes → l.mutable) := by
  obtain ⟨l, grant, lo, hi, ptr, index, write, value, lane, view, bot, top,
    bound, mode, emitted⟩ := issue
  obtain ⟨⟨j, k, below, above, offset, atByte⟩, stores⟩ :=
    request_covered view layout.allocated bound emitted
  exact ⟨l, grant, ⟨j, k, Nat.le_trans bot below, Nat.lt_of_lt_of_le above top, offset,
    atByte⟩, fun h => mode (stores.symm.trans h)⟩

def EmittedRun (code : ScopedMemory.Workers.Code ι L) (base : BitVec (width wide)) (byte : Bool)
    (count : Nat) (env : Nat → Nat) (sections : ι → Section → Prop) :
    List ι → World ι L → World ι L → Prop
  | [], s, t => s = t
  | i :: rest, s, t =>
    Issued base byte count env sections i (code.issue i (s.locals i)) ∧
    EmittedRun code base byte count env sections rest (perform code i s) t

theorem checked_run {xs : List ι} {s t : World ι L}
    (layout : Layout base byte count env sections)
    (run : EmittedRun code base byte count env sections xs s t) :
    CheckedRun code base (stepBytes wide byte) env sections xs s t := by
  induction xs generalizing s with
  | nil => exact run
  | cons i xs ih => exact ⟨issue_covered layout run.1, ih run.2⟩

/-- Given one run of the emitted memory operations, every permutation
of worker steps is also a run of the emitted operations, including all
read-dependent requests. The endpoint fixes the full heap and all worker
observations. The first two premises are supplied by sibling_acceptance. -/
theorem reschedule_emitted {incoming : List Facts}
    {xs ys : List ι} {s t : World ι L}
    (entry : ∃ branch ∈ incoming, Holds branch env)
    (accepted : Accepted incoming sections)
    (layout : Layout base byte count env sections)
    (perm : xs.Perm ys)
    (run : EmittedRun code base byte count env sections xs s t) :
    EmittedRun code base byte count env sections ys s t := by
  induction perm generalizing s with
  | nil => exact run
  | cons i _ ih => exact ⟨run.1, ih run.2⟩
  | trans _ _ ih₁ ih₂ => exact ih₂ (ih₁ run)
  | swap i j rest =>
    by_cases eq : i = j
    · subst i; exact run
    obtain ⟨first, second, tail⟩ := run
    have original : EmittedRun code base byte count env sections [j, i] s
        (perform code i (perform code j s)) := ⟨first, second, rfl⟩
    rw [other_local code eq] at second
    have swapped : EmittedRun code base byte count env sections [i, j] s
        (perform code j (perform code i s)) := by
      refine ⟨second, ?_, rfl⟩
      rw [other_local code (Ne.symm eq)]
      exact first
    have same := machine_schedules code entry accepted layout.fits
      (checked_run layout original) (checked_run layout swapped)
      (fun a => (List.Perm.swap i j []).count_eq a)
    rw [same] at tail
    exact ⟨swapped.1, swapped.2.1, tail⟩

end Vesper.ElementCorrespondence
