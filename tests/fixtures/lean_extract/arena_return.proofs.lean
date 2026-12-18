namespace VesperProofs.ArenaReturn

-- Scalar return semantics for the Linux leaf code emitted for a closed
-- expression. No argument or live incoming register is a known constant.
-- The ordinary ABI return address and space for one saved RBP are assumed.
def armRet : UInt32 := 0xd65f03c0
def movMask : UInt32 := 0xff80001f
def movZ : UInt32 := 0xd2800000
def movN : UInt32 := 0x92800000
def movK : UInt32 := 0xf2800000
def halfMask : UInt64 := 0xffff
def halfBits : UInt64 := 16
def halfIndexShift : UInt32 := 21
def halfIndexMask : UInt32 := 3
def literalShift : UInt32 := 5

def writeX0 (word : UInt32) (prior : Option UInt64) : Option UInt64 :=
  let op := word &&& movMask
  let shift := ((word >>> halfIndexShift) &&& halfIndexMask).toUInt64 * halfBits
  let literal := ((word >>> literalShift).toUInt64 &&& halfMask) <<< shift
  if op == movZ then some literal
  else if op == movN then some (~~~literal)
  else if op == movK then prior.map (fun old => old &&& ~~~(halfMask <<< shift) ||| literal)
  else none

def runArm : List UInt32 → Option UInt64 → Option UInt64
  | [], _ => none
  | [word], value => if word == armRet then value else none
  | word :: next :: more, value =>
    match writeX0 word value with
    | none => none
    | some v => runArm (next :: more) (some v)

-- Acceptance from an unknown register forces an initializing write before
-- any read/modify/write. The remainder starts in the same concrete state.
theorem independent (words : List UInt32) (value initial : UInt64)
    (ok : runArm words none = some value) :
    runArm words (some initial) = some value := by
  match words with
  | [] => simp [runArm] at ok
  | [word] => simp [runArm] at ok
  | word :: next :: more =>
    have written : writeX0 word (some initial) = writeX0 word none := by
      have first : writeX0 word none ≠ none := by
        intro missing
        simp [runArm, missing] at ok
      simp only [writeX0, Option.map_none, Option.map_some] at first ⊢
      grind
    rw [runArm, written]
    exact ok

def pushFrame : List UInt8 := [0x55, 0x48, 0x89, 0xe5]
def popFrame : List UInt8 := [0x48, 0x89, 0xec, 0x5d]
def x86Ret : UInt8 := 0xc3
def loadEax : List UInt8 := [0xb8]
def loadRax : List UInt8 := [0x48, 0xb8]
def clearEax : List UInt8 := [0x31, 0xc0]
def eaxBytes : Nat := 4
def raxBytes : Nat := 8
def byteBits : UInt64 := 8

def littleEndian (bytes : List UInt8) : UInt64 :=
  bytes.foldr (fun b x => b.toUInt64 ||| (x <<< byteBits)) 0

-- Accept the paired frame setup and teardown or neither. Reject extra
-- instructions before and after RET and all partial immediates.
def runX86 (bytes : List UInt8) : Option UInt64 :=
  let framed := bytes.take pushFrame.length == pushFrame
  let body := if framed then bytes.drop pushFrame.length else bytes
  let epilogue := (if framed then popFrame else []) ++ [x86Ret]
  if body == clearEax ++ epilogue then some 0
  else
    let wide := body.take loadRax.length == loadRax
    let opcode := if wide then loadRax else loadEax
    let width := if wide then raxBytes else eaxBytes
    let data := (body.drop opcode.length).take width
    if data.length == width && body == opcode ++ data ++ epilogue
    then some (littleEndian data) else none

def verify (before after : UInt64) (words : List UInt32) (bytes : List UInt8) : Bool :=
  before == after && runArm words none == some after && runX86 bytes == some after

theorem verified_result (before after : UInt64) (words : List UInt32) (bytes : List UInt8)
    (ok : verify before after words bytes = true) (initial : UInt64) :
    before = after ∧ runArm words (some initial) = some before ∧ runX86 bytes = some before := by
  simp [verify] at ok
  obtain ⟨⟨rfl, arm⟩, x86⟩ := ok
  exact ⟨rfl, independent words before initial arm, x86⟩

-- Recomputed from the original --no-opt body, the optimized extraction
-- and the linked symbols. No manually supplied expected return value.
theorem emitted_result (initial : UInt64) :
    BeforeFusion.Vesper.allocate_once = AfterFusion.Vesper.allocate_once ∧
    runArm allocator_arm (some initial) = some BeforeFusion.Vesper.allocate_once ∧
    runX86 allocator_x86 = some BeforeFusion.Vesper.allocate_once := by
  exact verified_result _ _ _ _ (by decide +kernel) initial

theorem altered_return_rejected :
    verify BeforeFusion.Vesper.allocate_once AfterFusion.Vesper.allocate_once
      allocator_arm (allocator_x86 ++ [x86Ret]) = false ∧
    verify BeforeFusion.Vesper.allocate_once AfterFusion.Vesper.allocate_once
      [movK, armRet] allocator_x86 = false := by decide +kernel

end VesperProofs.ArenaReturn
