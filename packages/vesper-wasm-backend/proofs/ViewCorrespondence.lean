-- Joined after ElementCorrespondence.lean by the Chapter 1 sweep.
namespace Vesper.ViewCorrespondence

open ElementCorrespondence ScopedMemory ScopedMemory.Workers

@[match_pattern] def i64And : UInt8 := 131
@[match_pattern] def i64Or : UInt8 := 132
@[match_pattern] def i64ShrU : UInt8 := 136
@[match_pattern] def i64GeU : UInt8 := 90
@[match_pattern] def i64GtU : UInt8 := 86
@[match_pattern] def i64LtU : UInt8 := 84
@[match_pattern] def i32Or : UInt8 := 114
@[match_pattern] def ifOp : UInt8 := 4
@[match_pattern] def blockEmpty : UInt8 := 64
@[match_pattern] def blockI64 : UInt8 := 126
@[match_pattern] def trapOp : UInt8 := 0
@[match_pattern] def endOp : UInt8 := 11

-- Five-byte signed LEBs used for masks, tag and escape length.
@[match_pattern] def onesGroup : UInt8 := 255
@[match_pattern] def zeroGroup : UInt8 := 128
@[match_pattern] def signGroup : UInt8 := 64
def highGroup : Nat := 2 ^ 28
def addressBits (wide : Bool) : Nat := if wide then 34 else 32
def limit (wide : Bool) : Nat := 2 ^ addressBits wide
def escapeLength : Nat := 2 ^ (64 - addressBits true) - 1
def tag : Nat := limit true * escapeLength

def guardCode (optional : Bool) : List UInt8 :=
  [if optional then i64LtU else i64GeU, ifOp, blockEmpty]

def intervalCode (last : Bool) : List UInt8 :=
  [i64GtU] ++ if last then [i32Or, ifOp, blockEmpty, trapOp, endOp] else []

theorem guard_emission (bytes : Array UInt8) (optional last : Bool) :
    (emit_index_guard bytes optional).2.toList = bytes.toList ++ guardCode optional ∧
    (emit_interval_guard bytes last).2.toList = bytes.toList ++ intervalCode last := by
  cases optional <;> cases last <;>
    simp [emit_index_guard, emit_interval_guard, Id.run, pure, guardCode, intervalCode,
      i64LtU, i64GeU, i64GtU, i32Or, ifOp, blockEmpty, trapOp, endOp]

def maskCode (wide : Bool) : List UInt8 :=
  [i64Const, onesGroup, onesGroup, onesGroup, onesGroup,
    UInt8.ofNat ((limit wide - 1) / highGroup), i64And]

def lengthCode (wide pack : Bool) : List UInt8 :=
  [i64Const, UInt8.ofNat (addressBits wide)] ++ if pack then [i64Shl, i64Or] else [i64ShrU]

theorem inline_emission (bytes : Array UInt8) (wide pack : Bool) :
    (emit_view_mask bytes wide).2.toList = bytes.toList ++ maskCode wide ∧
    (emit_view_length bytes wide pack).2.toList = bytes.toList ++ lengthCode wide pack := by
  cases wide <;> cases pack <;>
    simp [emit_view_mask, emit_view_length, Id.run, pure, maskCode, lengthCode,
      i64Const, i64Shl, i64Or, i64ShrU, i64And, onesGroup] <;> exact ⟨rfl, rfl⟩

def thresholdCode : List UInt8 :=
  [i64Const, onesGroup, onesGroup, onesGroup, onesGroup,
    UInt8.ofNat (escapeLength / highGroup), i64GeU, ifOp, blockEmpty]

def tagCode (pack : Bool) : List UInt8 :=
  [i64Const, zeroGroup, zeroGroup, zeroGroup, zeroGroup, signGroup] ++
    if pack then [i64Or] else [i64GeU, ifOp, blockI64]

def fieldCode (length write : Bool) : List UInt8 :=
  [if write then i64Store else i64Load, wordLog, if length then UInt8.ofNat wordBytes else 0]

theorem descriptor_emission (bytes : Array UInt8) (length write : Bool) :
    (emit_descriptor_test bytes).2.toList = bytes.toList ++ thresholdCode ∧
    (emit_descriptor_tag bytes write).2.toList = bytes.toList ++ tagCode write ∧
    (emit_descriptor_word bytes length write).2.toList = bytes.toList ++ fieldCode length write := by
  cases length <;> cases write <;>
    simp [emit_descriptor_test, emit_descriptor_tag, emit_descriptor_word, Id.run, pure,
      thresholdCode, tagCode, fieldCode, i64Const, i64Or, i64GeU, ifOp, blockEmpty, blockI64,
      zeroGroup, onesGroup, signGroup, i64Store, i64Load, wordLog, wordBytes] <;> rfl

/-- The optional form takes the then arm on success. The raising form
takes the then arm to signal the error. No element instruction belongs to
that arm. -/
def compareBranch (x y : UInt64) : List UInt8 → Option Bool
  | [i64LtU, ifOp, blockEmpty] => some (decide (x < y))
  | [i64GeU, ifOp, blockEmpty] => some (decide (x ≥ y))
  | _ => none

def passes (optional : Bool) (index n : UInt64) : Prop :=
  compareBranch index n (emit_index_guard #[] optional).2.toList = some optional

theorem passes_iff (optional : Bool) (index n : UInt64) :
    passes optional index n ↔ index.toNat < n.toNat := by
  unfold passes
  rw [(guard_emission #[] optional false).1, Array.toList_empty, List.nil_append]
  cases optional
  · change some (decide (n.toNat ≤ index.toNat)) = some false ↔ _
    simp
  · change some (decide (index.toNat < n.toNat)) = some true ↔ _
    simp

def intervalTest (first last n : UInt64) : List UInt8 → List UInt8 → Option Bool
  | [i64GtU], [i64GtU, i32Or, ifOp, blockEmpty, trapOp, endOp] =>
    some (!(decide (first > last) || decide (last > n)))
  | _, _ => none

def subSlice (first last n : UInt64) : Prop :=
  intervalTest first last n (emit_interval_guard #[] false).2.toList
    (emit_interval_guard #[] true).2.toList = some true

theorem subSlice_iff (first last n : UInt64) :
    subSlice first last n ↔ first.toNat ≤ last.toNat ∧ last.toNat ≤ n.toNat := by
  unfold subSlice
  rw [(guard_emission #[] false false).2, (guard_emission #[] false true).2]
  change some (!(decide (last.toNat < first.toNat) || decide (n.toNat < last.toNat))) =
    some true ↔ _
  simp

/-- A constant opcode and its immediate, followed by the rest of the
fragment. Reject noncanonical inputs outside the emitter's three signed
LEB128 shapes. The zero low groups followed by the sign bit denote
-2^34, sign-extended to i64. -/
def immediate : List UInt8 → Option (UInt64 × List UInt8)
  | i64Const :: onesGroup :: onesGroup :: onesGroup :: onesGroup :: top :: rest =>
    if top < positiveLebLimit then some (UInt64.ofNat (highGroup * (top.toNat + 1) - 1), rest)
    else none
  | i64Const :: zeroGroup :: zeroGroup :: zeroGroup :: zeroGroup :: signGroup :: rest =>
    some (0 - UInt64.ofNat (highGroup * signGroup.toNat), rest)
  | i64Const :: n :: rest => if n < positiveLebLimit then some (n.toUInt64, rest) else none
  | _ => none

def scalar (x : UInt64) (code : List UInt8) : Option UInt64 := do
  let (operand, ops) ← immediate code
  match ops with
  | [i64And] => some (x &&& operand)
  | [i64ShrU] => some (x >>> operand)
  | [i64Or] => some (x ||| operand)
  | _ => none

def combine (ptr n : UInt64) (code : List UInt8) : Option UInt64 := do
  let (amount, ops) ← immediate code
  match ops with
  | [i64Shl, i64Or] => some (ptr ||| (n <<< amount))
  | _ => none

def gate (x : UInt64) (blockType : UInt8) (code : List UInt8) : Option Bool := do
  let (operand, ops) ← immediate code
  match ops with
  | [i64GeU, ifOp, result] =>
    if result == blockType then some (decide (x ≥ operand)) else none
  | _ => none

def mask (wide : Bool) (p : UInt64) : Option UInt64 :=
  scalar p (emit_view_mask #[] wide).2.toList

def readLength (wide : Bool) (view : UInt64) : Option UInt64 :=
  scalar view (emit_view_length #[] wide false).2.toList

def inlineView (wide : Bool) (p n : UInt64) : Option UInt64 := do
  let ptr ← mask wide p
  combine ptr n (emit_view_length #[] wide true).2.toList

def maskValue (wide : Bool) (p : UInt64) := p &&& UInt64.ofNat (limit wide - 1)

theorem mask_decoded (wide : Bool) (p : UInt64) :
    mask wide p = some (maskValue wide p) := by
  unfold mask
  rw [(inline_emission #[] wide false).1]
  cases wide <;> rfl

theorem mask_value (wide : Bool) (p : UInt64) :
    (maskValue wide p).toNat = p.toNat % limit wide := by
  unfold maskValue
  rw [UInt64.toNat_and, UInt64.toNat_ofNat',
    Nat.mod_eq_of_lt (show limit wide - 1 < 2 ^ 64 from by cases wide <;> decide)]
  exact Nat.and_two_pow_sub_one_eq_mod _ _

def combined (wide : Bool) (p n : UInt64) :=
  maskValue wide p ||| (n <<< UInt64.ofNat (addressBits wide))

theorem inline_decoded (wide : Bool) (p n : UInt64) :
    inlineView wide p n = some (combined wide p n) ∧
    readLength wide p = some (p >>> UInt64.ofNat (addressBits wide)) := by
  unfold inlineView readLength
  rw [mask_decoded, (inline_emission #[] wide true).2, (inline_emission #[] wide false).2]
  cases wide <;> exact ⟨rfl, rfl⟩

theorem combined_value (wide : Bool) (p n : UInt64)
    (small : limit wide * n.toNat < 2 ^ 64) :
    (combined wide p n).toNat = limit wide * n.toNat + p.toNat % limit wide := by
  have amt : (UInt64.ofNat (addressBits wide)).toNat % 64 = addressBits wide := by
    cases wide <;> decide
  have low := Nat.mod_lt p.toNat (show 0 < limit wide by cases wide <;> decide)
  unfold combined
  rw [UInt64.toNat_or, mask_value, UInt64.toNat_shiftLeft, amt, Nat.shiftLeft_eq, Nat.mul_comm]
  unfold limit at small low ⊢
  rw [Nat.mod_eq_of_lt small, Nat.or_comm, Nat.two_pow_add_eq_or_of_lt low]

theorem read_value (wide : Bool) (p : UInt64) :
    (p >>> UInt64.ofNat (addressBits wide)).toNat = p.toNat / limit wide := by
  have amt : (UInt64.ofNat (addressBits wide)).toNat % 64 = addressBits wide := by
    cases wide <;> decide
  rw [UInt64.toNat_shiftRight, amt, Nat.shiftRight_eq_div_pow]
  rfl

def testDescriptor (n : UInt64) : Option Bool :=
  gate n blockEmpty (emit_descriptor_test #[]).2.toList

def writeTag (desc : UInt64) : Option UInt64 :=
  scalar desc (emit_descriptor_tag #[] true).2.toList

def testTag (view : UInt64) : Option Bool :=
  gate view blockI64 (emit_descriptor_tag #[] false).2.toList

theorem descriptor_decoded (n desc view : UInt64) :
    testDescriptor n = some (decide (escapeLength ≤ n.toNat)) ∧
    writeTag desc = some (desc ||| UInt64.ofNat tag) ∧
    testTag view = some (decide (tag ≤ view.toNat)) := by
  unfold testDescriptor writeTag testTag
  rw [(descriptor_emission #[] false true).1, (descriptor_emission #[] false true).2.1,
    (descriptor_emission #[] false false).2.1]
  exact ⟨rfl, rfl, rfl⟩

/-- A projection of descriptor memory onto the two naturally aligned
words. Allocation, lifetime, and stability of those words are premises
of the access proof. -/
abbrev Words := Nat → UInt64

def fieldOffset (length write : Bool) : Option Nat :=
  match (emit_descriptor_word #[] length write).2.toList with
  | [i64Load, wordLog, offset] => if !write && offset < positiveLebLimit then some offset.toNat else none
  | [i64Store, wordLog, offset] => if write && offset < positiveLebLimit then some offset.toNat else none
  | _ => none

theorem offset_decoded (length write : Bool) :
    fieldOffset length write = some (if length then wordBytes else 0) := by
  unfold fieldOffset
  rw [(descriptor_emission #[] length write).2.2]
  cases length <;> cases write <;> rfl

def writeWord (m : Words) (desc value : UInt64) (length : Bool) : Option Words := do
  let off ← fieldOffset length true
  some (fun a => if a = desc.toNat + off then value else m a)

def readWord (m : Words) (desc : UInt64) (length : Bool) : Option UInt64 := do
  let off ← fieldOffset length false
  some (m (desc.toNat + off))

def packView (wide : Bool) (m : Words) (desc p n : UInt64) : Option (UInt64 × Words) := do
  if wide then
    if ← testDescriptor n then
      let m₁ ← writeWord m desc p false
      let m₂ ← writeWord m₁ desc n true
      return (← writeTag desc, m₂)
  return (← inlineView wide p n, m)

def resolve (wide : Bool) (view : UInt64) (m : Words) : Option (UInt64 × UInt64) := do
  if wide then
    if ← testTag view then
      let desc ← mask wide view
      return (← readWord m desc false, ← readWord m desc true)
  return (← mask wide view, ← readLength wide view)

def large (wide : Bool) (n : UInt64) : Prop :=
  wide = true ∧ escapeLength ≤ n.toNat

def allocated (wide : Bool) (desc n : UInt64) : Prop :=
  large wide n → desc.toNat + wordBytes + wordBytes ≤ limit true

def stable (wide : Bool) (desc n : UInt64) (m m' : Words) : Prop :=
  large wide n →
    m' desc.toNat = m desc.toNat ∧ m' (desc.toNat + wordBytes) = m (desc.toNat + wordBytes)

theorem tag_value (desc : UInt64) (valid : desc.toNat < limit true) :
    (desc ||| UInt64.ofNat tag).toNat = tag + desc.toNat := by
  rw [UInt64.toNat_or, UInt64.toNat_ofNat', Nat.mod_eq_of_lt (show tag < 2^64 by decide), Nat.or_comm]
  exact (Nat.two_pow_add_eq_or_of_lt (i := addressBits true) valid escapeLength).symm

variable {wide byte : Bool} {p n desc view : UInt64} {m m' current : Words}

theorem resolve_inline (small : n.toNat < limit false) (short : ¬ large wide n)
    (write : packView wide m desc p n = some (view, m')) :
    resolve wide view current = some (maskValue wide p, n) := by
  have inline : limit wide * n.toNat < 2 ^ 64 ∧ (wide = true → limit wide * n.toNat +
      p.toNat % limit wide < tag) := by
    cases wide <;> simp [large, tag, escapeLength, limit, addressBits] at small short ⊢ <;> omega
  have bind : view = combined wide p n := by
    cases wide
    · simp [packView, (inline_decoded false p n).1] at write
      exact write.1.symm
    · have smallN : ¬ escapeLength ≤ n.toNat := fun h => short ⟨rfl, h⟩
      simp [packView, (descriptor_decoded n desc view).1, smallN, (inline_decoded true p n).1] at write
      exact write.1.symm
  have parts : view.toNat = limit wide * n.toNat + p.toNat % limit wide :=
    bind ▸ combined_value wide p n inline.1
  have base : mask wide view = some (maskValue wide p) := by
    rw [mask_decoded]
    apply congrArg some
    apply UInt64.toNat_inj.mp
    rw [mask_value, mask_value, parts]
    cases wide <;> simp [limit, addressBits] <;> omega
  have len : readLength wide view = some n := by
    rw [(inline_decoded wide view n).2]
    apply congrArg some
    apply UInt64.toNat_inj.mp
    rw [read_value, parts]
    cases wide <;> simp [limit, addressBits] <;> omega
  cases wide
  · simp [resolve, base, len]
  · have shortV : ¬ tag ≤ view.toNat := by rw [parts]; exact Nat.not_le.mpr (inline.2 rfl)
    simp [resolve, (descriptor_decoded n desc view).2.2, shortV, base, len]

theorem resolve_descriptor (extended : large wide n) (room : allocated wide desc n)
    (write : packView wide m desc p n = some (view, m')) (lives : stable wide desc n m' current) :
    resolve wide view current = some (p, n) := by
  have allocatedWords := room extended
  have addr : desc.toNat < limit true := by unfold wordBytes at allocatedWords; omega
  have ⟨base, len⟩ := lives extended
  obtain ⟨rfl, long⟩ := extended
  obtain ⟨test, encode, decode⟩ := descriptor_decoded n desc view
  simp [packView, test, long, encode, writeWord, offset_decoded] at write
  obtain ⟨word, stores⟩ := write
  have bits : view.toNat = tag + desc.toNat := word ▸ tag_value desc addr
  have high : tag ≤ view.toNat := by rw [bits]; omega
  have masked : mask true view = some desc := by
    rw [mask_decoded]
    apply congrArg some
    apply UInt64.toNat_inj.mp
    rw [mask_value, bits]
    simp [tag, escapeLength, limit, addressBits] at addr ⊢
    omega
  subst m'
  simp [wordBytes] at base len
  simp [resolve, decode, high, masked, readWord, offset_decoded, base, len, wordBytes]

/-- A packed view recovers its exact length even for a one-past
pointer, and the exact address of any nonempty view. -/
theorem resolve_exact (length : n.toNat < limit false) (room : allocated wide desc n)
    (write : packView wide m desc p n = some (view, m')) (lives : stable wide desc n m' current)
    (ptr : n.toNat ≠ 0 → p.toNat < limit wide) :
    ∃ q, resolve wide view current = some (q, n) ∧ (n.toNat ≠ 0 → q = p) := by
  by_cases largeView : large wide n
  · exact ⟨p, resolve_descriptor largeView room write lives, fun _ => rfl⟩
  refine ⟨_, resolve_inline length largeView write, fun nz => UInt64.toNat_inj.mp ?_⟩
  rw [mask_value, Nat.mod_eq_of_lt (ptr nz)]

/-- Successful packing and resolution. Between them the payload may be
modified. Only the two descriptor words, if allocated, must be live. -/
def Decoded (wide : Bool) (p n q len : UInt64) : Prop :=
  ∃ desc view m m' current, allocated wide desc n ∧
    packView wide m desc p n = some (view, m') ∧ stable wide desc n m' current ∧
    resolve wide view current = some (q, len)

theorem Decoded.exact {q len : UInt64} (decoded : Decoded wide p n q len)
    (length : n.toNat < limit false) (ptr : n.toNat ≠ 0 → p.toNat < limit wide) :
    len = n ∧ (n.toNat ≠ 0 → q = p) := by
  obtain ⟨_, _, _, _, _, room, write, lives, read⟩ := decoded
  obtain ⟨q', same, exact⟩ := resolve_exact length room write lives ptr
  rw [same] at read
  obtain ⟨rfl, rfl⟩ := Prod.mk.inj (Option.some.inj read)
  exact ⟨rfl, exact⟩

theorem empty_rejected {q len : UInt64} (decoded : Decoded wide p 0 q len)
    (optional : Bool) (i : UInt64) : ¬ passes optional i len := by
  have eq := decoded.exact (by decide) (by simp)
  rw [passes_iff, eq.1]
  simp

/-- The original buffer header stores a 32-bit count. The allocator
limits backing storage to 32 or 34 address bits, including a legal
one-past end at the memory limit. -/
structure Buffer (base : BitVec (width wide)) (byte : Bool) (count : Nat) : Prop where
  countFits : count < limit false
  endFits : base.toNat + count * stride byte ≤ limit wide

variable {base : BitVec (width wide)} {count lo hi : Nat}

theorem Buffer.fits (buf : Buffer base byte count) : Fits base byte count :=
  Nat.le_trans buf.endFits (by cases wide <;> decide)

theorem Buffer.inside (buf : Buffer base byte count) {i : Nat} (lt : i < count) :
    base.toNat + i * stride byte < limit wide :=
  Nat.lt_of_lt_of_le (Nat.add_lt_add_left
    (Nat.mul_lt_mul_of_pos_right lt (stride_positive _)) _) buf.endFits

/-- Every sub-slice is packed and resolved independently. The decoded
length of the parent feeds the next emitted interval check. No interior
address, length or index bound is supplied to the relation. -/
inductive Traced (wide byte : Bool) (base : BitVec (width wide)) (count : Nat) :
    List UInt64 → Nat → Nat → UInt64 → UInt64 → Prop where
  | root {p n q len : UInt64} : n.toNat = count → (count ≠ 0 → p.toNat = base.toNat) →
    Decoded wide p n q len → Traced wide byte base count [] 0 count q len
  | slice {starts lo hi p n first last child q len} :
    Traced wide byte base count starts lo hi p n →
    subSlice first last n →
    emittedAddress wide byte p first = some child.toNat →
    Decoded wide child (last - first) q len →
    Traced wide byte base count (first :: starts) (lo + first.toNat) (lo + last.toNat) q len

/-- The logical offset of a view is the sum of its successive parent
starts, in the same innermost-first order as the source checker. -/
theorem Traced.offset {starts : List UInt64}
    (path : Traced wide byte base count starts lo hi p n) :
    lo = (starts.map UInt64.toNat).sum := by
  induction path with
  | root => rfl
  | slice _ _ _ _ ih => simp [ih, Nat.add_comm]

def Nested (wide byte : Bool) (base : BitVec (width wide)) (count lo hi : Nat)
    (p n : UInt64) : Prop :=
  ∃ starts, Traced wide byte base count starts lo hi p n

theorem Nested.exact (buf : Buffer base byte count)
    (path : Nested wide byte base count lo hi p n) :
    lo + n.toNat = hi ∧ hi ≤ count ∧ (lo < hi → View wide byte base count lo hi p) := by
  have countFit := buf.countFits
  obtain ⟨_, path⟩ := path
  induction path with
  | @root p n q len size start decoded =>
    have ptr (nz : n.toNat ≠ 0) : p.toNat < limit wide := by
      rw [start (by omega)]
      simpa using buf.inside (i := 0) (by omega)
    obtain ⟨rfl, exact⟩ := decoded.exact (by omega) ptr
    refine ⟨by omega, Nat.le_refl _, fun pos => View.root ?_⟩
    rw [exact (by omega), start (by omega)]
  | @slice starts lo hi p n first last child q len parent passed add decoded ih =>
    obtain ⟨ordered, bound⟩ := (subSlice_iff ..).mp passed
    obtain ⟨size, top, active⟩ := ih
    have diff : (last - first).toNat = last.toNat - first.toNat :=
      UInt64.toNat_sub_of_le _ _ ordered
    have ptr (nz : (last - first).toNat ≠ 0) : child.toNat < limit wide := by
      rw [indexed (active (by omega)) buf.fits (by omega)] at add
      rw [← Option.some.inj add]
      exact buf.inside (by omega)
    obtain ⟨rfl, exact⟩ := decoded.exact (by omega) ptr
    refine ⟨by omega, by omega, fun pos => ?_⟩
    rw [exact (by omega)]
    exact View.slice (active (by omega)) ordered (by omega) add

theorem guarded_access (buf : Buffer base byte count)
    (path : Nested wide byte base count lo hi p n) {optional : Bool} {index : UInt64}
    (passed : passes optional index n) :
    View wide byte base count lo hi p ∧ lo + index.toNat < hi := by
  obtain ⟨size, _, exact⟩ := path.exact buf
  have inside := (passes_iff ..).mp passed
  exact ⟨exact (by omega), by omega⟩

theorem guarded_coverage (buf : Buffer base byte count)
    (path : Nested wide byte base count lo hi p n) {optional : Bool} {index : UInt64}
    (passed : passes optional index n)
    {write : Bool} {value : UInt64} {lane : Nat} {op : Op}
    (issued : request wide byte p index write value lane = some op) :
    InSlice base (stepBytes wide byte) lo hi op ∧ op.writes = write := by
  obtain ⟨view, bound⟩ := guarded_access buf path passed
  exact request_covered view buf.fits bound issued

/-- The emitted interval and element guards yield the absolute checked
endpoints and a nonwrapping machine access, including each byte lane.
The pointer of a one-past empty slice need not be representable. -/
theorem guarded_byte (buf : Buffer base byte count) {parents : List UInt64}
    (parent : Traced wide byte base count parents lo hi p n)
    {first last child q len : UInt64} (sliceOk : subSlice first last n)
    (add : emittedAddress wide byte p first = some child.toNat)
    (pack : Decoded wide child (last - first) q len)
    {optional : Bool} {index : UInt64} (passed : passes optional index len)
    {write : Bool} {value : UInt64} {lane : Nat} {op : Op}
    (issued : request wide byte q index write value lane = some op) :
    SliceByte base (stepBytes wide byte) parents first last op ∧ op.writes = write := by
  have path : Nested wide byte base count (lo + first.toNat) (lo + last.toNat) q len :=
    ⟨_, .slice parent sliceOk add pack⟩
  obtain ⟨size, top, _⟩ := path.exact buf
  obtain ⟨access, mode⟩ := guarded_coverage buf path passed issued
  have countBound : count < UInt64.size := Nat.lt_trans buf.countFits (by decide)
  have exact (i : Nat) (fit : i ≤ count) : (UInt64.ofNat i).toNat = i := by
    exact Nat.mod_eq_of_lt (Nat.lt_of_le_of_lt fit countBound)
  refine ⟨⟨UInt64.ofNat (lo + first.toNat), UInt64.ofNat (lo + last.toNat), ?_, ?_, ?_, ?_⟩, mode⟩
  · rw [exact _ (by omega), parent.offset, Nat.add_comm]
  · rw [exact _ top, parent.offset, Nat.add_comm]
  · rw [exact _ top, stride_value]
    exact Nat.le_trans (Nat.add_le_add_left (Nat.mul_le_mul_right _ top) _) buf.fits
  · rwa [exact _ (by omega), exact _ top]

variable {ι L : Type} [DecidableEq ι] {code : ScopedMemory.Workers.Code ι L}
    {env : Nat → Nat} {sections : ι → Section → Prop}

/-- The worker's source grant supplies the root section, not the access
address. In particular there is no assumption that the index is valid. -/
def Guarded (base : BitVec (width wide)) (byte : Bool) (count : Nat)
    (env : Nat → Nat) (sections : ι → Section → Prop) (i : ι) (op : Op) : Prop :=
  ∃ l, sections i l ∧ ∃ lo hi p n optional index write value lane,
    Nested wide byte base count lo hi p n ∧ env l.lo ≤ lo ∧ hi ≤ env l.hi ∧
    passes optional index n ∧ (write = true → l.mutable = true) ∧
    request wide byte p index write value lane = some op

omit [DecidableEq ι] in
theorem guarded_issue {op : Op} {i : ι} (buf : Buffer base byte count)
    (issue : Guarded base byte count env sections i op) :
    Issued base byte count env sections i op := by
  obtain ⟨l, grant, lo, hi, p, n, optional, index, write, value, lane,
    path, bot, top, passed, mode, emitted⟩ := issue
  obtain ⟨view, bound⟩ := guarded_access buf path passed
  exact ⟨l, grant, lo, hi, p, index, write, value, lane, view, bot, top, bound, mode, emitted⟩

def GuardedRun (code : ScopedMemory.Workers.Code ι L) (base : BitVec (width wide)) (byte : Bool)
    (count : Nat) (env : Nat → Nat) (sections : ι → Section → Prop) :
    List ι → World ι L → World ι L → Prop
  | [], s, t => s = t
  | i :: rest, s, t =>
    Guarded base byte count env sections i (code.issue i (s.locals i)) ∧
    GuardedRun code base byte count env sections rest (perform code i s) t

theorem emitted_run {xs : List ι} {s t : World ι L}
    (buf : Buffer base byte count)
    (run : GuardedRun code base byte count env sections xs s t) :
    EmittedRun code base byte count env sections xs s t := by
  induction xs generalizing s with
  | nil => exact run
  | cons i xs ih => exact ⟨guarded_issue buf run.1, ih run.2⟩

theorem reschedule_guarded {incoming : List Facts}
    {xs ys : List ι} {s t : World ι L}
    (entry : ∃ branch ∈ incoming, Holds branch env)
    (accepted : Accepted incoming sections)
    (buf : Buffer base byte count)
    (grants : ∀ i l, sections i l → env l.hi ≤ count)
    (perm : xs.Perm ys)
    (run : GuardedRun code base byte count env sections xs s t) :
    GuardedRun code base byte count env sections ys s t := by
  have layout : Layout base byte count env sections := ⟨buf.fits, grants⟩
  induction perm generalizing s with
  | nil => exact run
  | cons i _ ih => exact ⟨run.1, ih run.2⟩
  | trans _ _ ih₁ ih₂ => exact ih₂ (ih₁ run)
  | swap i j rest =>
    by_cases eq : i = j
    · subst i; exact run
    obtain ⟨first, second, tail⟩ := run
    have original : GuardedRun code base byte count env sections [j, i] s
        (perform code i (perform code j s)) := ⟨first, second, rfl⟩
    have swapped := reschedule_emitted entry accepted layout (List.Perm.swap i j [])
      (emitted_run buf original)
    have same : perform code j (perform code i s) = perform code i (perform code j s) :=
      swapped.2.2
    rw [other_local code eq] at second
    refine ⟨second, ?_, ?_⟩
    · rw [other_local code (Ne.symm eq)]
      exact first
    · rw [same]
      exact tail

end Vesper.ViewCorrespondence
