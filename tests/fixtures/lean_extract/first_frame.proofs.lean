namespace VesperProofs.FirstFrame

/-! The first frame of a fiber, read from the machine code of the `first_frame`
routine of @vesper/fiber-abi. Its return address is the trampoline, which is the
rest of the routine after its own return. -/

inductive Field where
  | zero | context | entry | start | fp
  deriving DecidableEq

-- What the routine stores: an immediate, one of its arguments, or the address
-- of its own code at a byte offset.
inductive Value where
  | imm (w : UInt64) | context | entry | code (offset : Nat)
  deriving DecidableEq

-- The default MXCSR (0x1F80) and, above it, the default x87 control word
-- (0x037F). A zero FPCR is the AAPCS64 default.
def fpWord : UInt64 := 0x037f00001f80

def wordSize : Nat := 8
def byteRadix : Nat := 256
def signBit : Nat := 128
def signBit32 : Nat := 2147483648

def little (bytes : List UInt8) : Nat :=
  bytes.foldr (fun b n => n * byteRadix + b.toNat) 0

def field (link : Nat) : Value → Option Field
  | .imm w => if w == 0 then some .zero else if w == fpWord then some .fp else none
  | .context => some .context
  | .entry => some .entry
  | .code offset => if offset == link then some .start else none

-- Every word of the frame is written, by aligned stores inside it.
def frame (size link : Nat) (writes : List (Nat × Value)) : Option (List Field) := do
  guard (size % wordSize == 0)
  guard (writes.all fun w => w.1 % wordSize == 0 && decide (w.1 < size))
  (List.range (size / wordSize)).mapM fun i =>
    (writes.reverse.find? fun w => w.1 == i * wordSize).bind fun w => field link w.2

-- The stores after `LEA RAX,[RDI-size]`, with RCX the one scratch value. The
-- result holds the stores and the bytes after the final RET.
def body86 : List UInt8 → Nat → Option Value → List (Nat × Value) →
    Option (List (Nat × Value) × Nat × List UInt8)
  | 0x48 :: 0xb9 :: a :: b :: c :: d :: e :: f :: g :: h :: tail, at_, _, ws =>
    body86 tail (at_ + 10) (some (.imm (UInt64.ofNat (little [a, b, c, d, e, f, g, h])))) ws
  | 0x48 :: 0x89 :: 0x08 :: tail, at_, rcx, ws =>
    rcx.bind fun v => body86 tail (at_ + 3) rcx (ws ++ [(0, v)])
  | 0x48 :: 0xc7 :: 0x40 :: d :: a :: b :: c :: e :: tail, at_, rcx, ws =>
    if little [a, b, c, e] < signBit32 then
      body86 tail (at_ + 8) rcx (ws ++ [(d.toNat, .imm (UInt64.ofNat (little [a, b, c, e])))])
    else none
  | 0x48 :: 0x89 :: 0x70 :: d :: tail, at_, rcx, ws =>
    body86 tail (at_ + 4) rcx (ws ++ [(d.toNat, .context)])
  | 0x48 :: 0x89 :: 0x50 :: d :: tail, at_, rcx, ws =>
    body86 tail (at_ + 4) rcx (ws ++ [(d.toNat, .entry)])
  | 0x48 :: 0x89 :: 0x48 :: d :: tail, at_, rcx, ws =>
    rcx.bind fun v => body86 tail (at_ + 4) rcx (ws ++ [(d.toNat, v)])
  | 0x48 :: 0x8d :: 0x0d :: a :: b :: c :: d :: tail, at_, _, ws =>
    if little [a, b, c, d] < signBit32 then
      body86 tail (at_ + 7) (some (.code (at_ + 7 + little [a, b, c, d]))) ws
    else none
  | 0xc3 :: rest, at_, _, ws => some (ws, at_ + 1, rest)
  | _, _, _, _ => none

-- `first_frame(top = RDI, context = RSI, main = RDX)`, which returns RAX.
def decodeSysv : List UInt8 → Option (List Field × List UInt8)
  | 0x48 :: 0x8d :: 0x47 :: d :: tail => do
    guard (signBit ≤ d.toNat)
    let size := byteRadix - d.toNat
    let (writes, link, rest) ← body86 tail 4 none []
    let slots ← frame size link writes
    return (slots, rest)
  | _ => none

def wordBytes32 : Nat := 4
def subMask : UInt32 := 0xffc003ff
def subX3X0 : UInt32 := 0xd1000003
def immediateShift : UInt32 := 10
def immediateMask : UInt32 := 0xfff
def stpMask : UInt32 := 0xffc003e0
def stpAtX3 : UInt32 := 0xa9000060
def offsetShift : UInt32 := 15
def offsetMask : UInt32 := 127
def offsetLimit : Nat := 64
def secondShift : UInt32 := 10
def registerMask : UInt32 := 31
def adrMask : UInt32 := 0x9f00001f
def adrX4 : UInt32 := 0x10000004
def adrLowShift : UInt32 := 29
def adrLowMask : UInt32 := 3
def adrHighShift : UInt32 := 5
def adrHighMask : UInt32 := 0x7ffff
def adrHighLimit : Nat := 262144
def movX0X3 : UInt32 := 0xaa0303e0
def retX30Word : UInt32 := 0xd65f03c0

-- X1 is the context, X2 the entry and register 31 XZR.
def register (r : Nat) (x4 : Option Nat) : Option Value :=
  match r with
  | 1 => some .context
  | 2 => some .entry
  | 4 => x4.map .code
  | 31 => some (.imm 0)
  | _ => none

-- The stores after `SUB X3,X0,#size`, with X4 holding the `ADR` target. The
-- routine ends with `MOV X0,X3; RET`.
def bodyArm : List UInt32 → Nat → Option Nat → List (Nat × Value) →
    Option (List (Nat × Value) × Nat × List UInt32)
  | w :: tail, at_, x4, ws =>
    if (w &&& stpMask) == stpAtX3 then
      let scaled := ((w >>> offsetShift) &&& offsetMask).toNat
      if scaled < offsetLimit then do
        let first ← register (w &&& registerMask).toNat x4
        let second ← register ((w >>> secondShift) &&& registerMask).toNat x4
        bodyArm tail (at_ + 1) x4
          (ws ++ [(scaled * wordSize, first), (scaled * wordSize + wordSize, second)])
      else none
    else if (w &&& adrMask) == adrX4 then
      let low := ((w >>> adrLowShift) &&& adrLowMask).toNat
      let high := ((w >>> adrHighShift) &&& adrHighMask).toNat
      if high < adrHighLimit then
        bodyArm tail (at_ + 1) (some (at_ * wordBytes32 + high * wordBytes32 + low)) ws
      else none
    else if w == movX0X3 then
      match tail with
      | r :: rest => if r == retX30Word then some (ws, (at_ + 2) * wordBytes32, rest) else none
      | [] => none
    else none
  | [], _, _, _ => none

-- `first_frame(top = X0, context = X1, main = X2)`, which returns X0.
def decodeArm : List UInt32 → Option (List Field × List UInt32)
  | w :: tail => do
    guard ((w &&& subMask) == subX3X0)
    let size := ((w >>> immediateShift) &&& immediateMask).toNat
    let (writes, link, rest) ← bodyArm tail 1 none []
    let slots ← frame size link writes
    return (slots, rest)
  | [] => none

-- The trampolines: what follows each routine's own return.
def start_x86_code : List UInt8 := ((decodeSysv first_frame_x86_code).map (·.2)).getD []
def start_code : List UInt32 := ((decodeArm first_frame_code).map (·.2)).getD []

def sysv : List Field := [.fp, .zero, .zero, .zero, .context, .entry, .zero, .start, .zero, .zero]
def arm : List Field :=
  [.entry,.context,.zero,.zero,.zero,.zero,.zero,.zero,.zero,.zero,.zero,.start,
   .zero,.zero,.zero,.zero,.zero,.zero,.zero,.zero,.zero,.zero,.zero,.zero]

theorem layout : decodeSysv first_frame_x86_code = some (sysv, start_x86_code) := by
  decide +kernel

theorem arm_layout : decodeArm first_frame_code = some (arm, start_code) := by decide +kernel

-- Negative controls, on the extracted code. Store RDX for the context, then
-- move each return target one instruction early.
def contextModRM : Nat := 43
def entryModRM : UInt8 := 0x50
def linkDisp : Nat := 60
def shortLink : UInt8 := 0x14
def swappedPair : UInt32 := 0xa9000861
def shortAdr : UInt32 := 0x10000124
def adrIndex : Nat := 6

theorem wrong_context :
    (decodeSysv (first_frame_x86_code.set contextModRM entryModRM)).map (·.1) ≠ some sysv ∧
    (decodeArm (first_frame_code.set 1 swappedPair)).map (·.1) ≠ some arm := by decide +kernel

theorem wrong_link :
    decodeSysv (first_frame_x86_code.set linkDisp shortLink) = none ∧
    decodeArm (first_frame_code.set adrIndex shortAdr) = none := by decide +kernel

structure Args where
  entry : UInt64
  context : UInt64
  start : UInt64

def Args.get (a : Args) : Field → UInt64
  | .zero => 0
  | .entry => a.entry
  | .context => a.context
  | .start => a.start
  | .fp => fpWord

end VesperProofs.FirstFrame

namespace VesperProofs.FirstFrame.SysV
open FiberSwitchX86

-- The copy and terminator loops write consecutive aligned words.
-- Outside that range the pre-existing caller memory is preserved.
def image (mem : Memory) (base : Nat) (words : List UInt64) : Memory :=
  fun k =>
    if base ≤ k ∧ (k-base) % wordBytes = 0 then
      match words[(k-base) / wordBytes]? with
      | some w => splitWord w
      | none => mem k
    else mem k

theorem word_at (m : Memory) (b k : Nat) (ws : List UInt64) (w : UInt64)
    (h : ws[k]? = some w) :
    image m b ws (b + k * wordBytes) = splitWord w := by
  simp [image, wordBytes, h]

theorem outside (m : Memory) (b k : Nat) (ws : List UInt64)
    (h : k < b ∨ b + ws.length * wordBytes ≤ k) :
    image m b ws k = m k := by
  unfold image
  split
  · rw [List.getElem?_eq_none (by unfold wordBytes at *; omega)]
  · rfl

def install (s : Machine) (top : Nat) (a : Args) (slots : List Field) : Machine :=
  let b := top - slots.length * wordBytes
  {s with rsi := b, mem := image s.mem b (slots.map a.get)}

theorem contents (m : Memory) (b : Nat) (a : Args) :
    let memory := image m b (sysv.map a.get)
    readFrame memory b = ⟨0,a.entry,a.context,0,0,0,(splitWord fpWord).low,(splitWord fpWord).middle⟩ ∧
    (memory (b + retOffset)).word = a.start ∧
    (memory (b + frameBytes)).word = 0 ∧
    (memory (b + (frameBytes + wordBytes))).word = 0 := by
  dsimp only
  simp [readFrame, image, wordBytes, sysv, Args.get, rbpOffset, rbxOffset, r12Offset,
    r13Offset, r14Offset, r15Offset, retOffset, frameBytes, word_roundtrip]

def bytes := sysv.length * wordBytes
def terminatorWords : Nat := 2

theorem size_eq : bytes = frameBytes + terminatorWords * wordBytes := rfl

structure Placement (p : Platform) (s : Machine) (base top : Nat) (a : Args) : Prop where
  entry : s.rsp = base + retOffset
  aligned : base % stackAlign = 0
  slot : s.rdi % wordBytes = 0
  oldFits : base + frameBytes < addressLimit
  slotFits : s.rdi + wordBytes ≤ addressLimit
  room : bytes ≤ top
  limit : top < addressLimit
  topAligned : top % stackAlign = 0
  stacks : disjoint base frameBytes (top - bytes) bytes
  separateSlot : disjoint base frameBytes s.rdi wordBytes
  separateTarget : disjoint (top - bytes) bytes s.rdi wordBytes
  writeStack : ∀ k, base ≤ k → k < base + retOffset → p.writable k
  writeSlot : ∀ k, s.rdi ≤ k → k < s.rdi + wordBytes → p.writable k
  readStack : ∀ k, top - bytes ≤ k → k < top → p.readable k
  sourceReturn : p.executable (s.mem s.rsp).word
  start : p.executable a.start
  sourceFP : p.legalFP s.saved.mxcsr s.saved.control
  defaultFP : p.legalFP (splitWord fpWord).low (splitWord fpWord).middle

theorem valid (p : Platform) (s : Machine) (base top : Nat) (a : Args)
    (h : Placement p s base top a) : Valid p (install s top a sysv) base := by
  have size := size_eq
  have fits := h.room
  have limit := h.limit
  have aligned := h.topAligned
  have stacks := h.stacks
  have slot := h.separateTarget
  have entry := h.entry
  unfold disjoint at stacks
  unfold disjoint at slot
  unfold stackAlign at aligned
  have multiple : bytes % stackAlign = 0 := by decide
  have enough : frameBytes ≤ bytes := by decide
  have ret : retOffset < frameBytes := by decide
  refine ⟨h.entry,h.aligned,?_,h.slot,h.oldFits,?_,h.slotFits,?_,h.separateSlot,?_,
          h.writeStack,h.writeSlot,?_,?_,?_,h.sourceFP,?_⟩
  · change (top - bytes) % stackAlign = 0
    unfold stackAlign at multiple ⊢
    omega
  · change top - bytes + frameBytes < addressLimit
    omega
  · change disjoint base frameBytes (top - bytes) frameBytes
    unfold disjoint
    omega
  · change disjoint (top - bytes) frameBytes s.rdi wordBytes
    unfold disjoint
    omega
  · change ∀ k, top - bytes ≤ k → k < top - bytes + frameBytes → p.readable k
    intro k lo hi
    exact h.readStack k lo (by omega)
  · change p.executable (image s.mem (top - bytes) (sysv.map a.get) s.rsp).word
    rw [outside _ _ _ _ (by rw [List.length_map]; change s.rsp < top - bytes ∨ top - bytes + bytes ≤ s.rsp; omega)]
    exact h.sourceReturn
  · change p.executable (image s.mem (top - bytes) (sysv.map a.get) (top - bytes + retOffset)).word
    rw [(contents s.mem (top - bytes) a).2.1]
    exact h.start
  · simpa [install,image,sysv,Args.get] using h.defaultFP

theorem launch (p : Platform) (s : Machine) (base top : Nat) (a : Args)
    (h : Placement p s base top a) :
    ∃ slots out, decodeSysv first_frame_x86_code = some (slots,start_x86_code) ∧
      execute switch_x86_code (install s top a slots) = some out ∧
      out.rip = a.start ∧ out.rsp + terminatorWords * wordBytes = top ∧ out.rsp % stackAlign = 0 ∧
      out.saved.rbx = a.entry ∧ out.saved.r12 = a.context ∧ out.rax = s.rdx ∧
      out.saved.mxcsr = 0x1f80 ∧ out.saved.control = 0x037f := by
  obtain ⟨out, ran, saved, sp, aligned, _, pc, _, _, arg, _⟩ :=
    switch_correct p _ base (valid p s base top a h)
  have frame := contents s.mem (top - bytes) a
  have got := saved.trans frame.1
  have low : (splitWord fpWord).low = 0x1f80 := by decide
  have middle : (splitWord fpWord).middle = 0x037f := by decide
  refine ⟨sysv,out,layout,ran,pc.trans frame.2.1,?_,aligned,?_,?_,arg,?_,?_⟩
  · change out.rsp = top - bytes + frameBytes at sp
    have := h.room
    have size := size_eq
    omega
  all_goals rw [got]
  · exact low
  · exact middle

end VesperProofs.FirstFrame.SysV

namespace VesperProofs.FirstFrame.Arm
open FiberSwitch

def base (top : UInt64) := top - UInt64.ofNat frameBytes

noncomputable def install (s : CPU) (top : UInt64) (a : Args) (slots : List Field) : CPU :=
  {s with x := put s.x 1 (base top),
          mem := writeWords (base top) s.mem 0 (slots.map a.get)}

structure Placement (s : CPU) (top : UInt64) : Prop where
  room : frameBytes ≤ s.sp.toNat
  topAligned : s.sp.toNat % stackAlign = 0
  roomNew : frameBytes ≤ top.toNat
  aligned : top.toNat % stackAlign = 0
  cellAligned : (s.x 0).toNat % wordBytes = 0
  cellFits : (s.x 0).toNat + wordBytes ≤ UInt64.size
  stacks : s.sp.toNat + frameBytes ≤ top.toNat ∨ top.toNat ≤ (savedSp s).toNat
  cellOld : (s.x 0).toNat + wordBytes ≤ (savedSp s).toNat ∨ s.sp.toNat ≤ (s.x 0).toNat
  cellNew : (s.x 0).toNat + wordBytes + frameBytes ≤ top.toNat ∨ top.toNat ≤ (s.x 0).toNat

theorem position (top : UInt64) (room : frameBytes ≤ top.toNat) :
    (base top).toNat + frameBytes = top.toNat := by
  have size : (UInt64.ofNat frameBytes).toNat = frameBytes := by decide
  rw [base, UInt64.toNat_sub_of_le, size, Nat.sub_add_cancel room]
  rwa [UInt64.le_iff_toNat_le, size]

theorem valid (s : CPU) (top : UInt64) (a : Args) (h : Placement s top) :
    Valid (install s top a arm) := by
  have pos := position top h.roomNew
  have aligned := h.aligned
  have lim := top.toNat_lt
  have stacks := h.stacks
  have slot := h.cellNew
  refine ⟨h.room,h.topAligned,?_,h.cellAligned,?_,h.cellFits,?_,h.cellOld,?_⟩
  · change (base top).toNat % stackAlign = 0
    unfold frameBytes at pos
    unfold stackAlign at *
    omega
  · change (base top).toNat + frameBytes < UInt64.size
    rw [pos]
    exact lim
  · change s.sp.toNat ≤ (base top).toNat ∨
      (base top).toNat + frameBytes ≤ (savedSp s).toNat
    omega
  · change (s.x 0).toNat + wordBytes ≤ (base top).toNat ∨
      (base top).toNat + frameBytes ≤ (s.x 0).toNat
    omega

theorem take_words (m : Memory) (b : UInt64) (i k n : Nat) (le : k ≤ n) :
    (readWords m b i n).take k = readWords m b i k := by
  induction k generalizing i n with
  | zero => simp [readWords]
  | succ k ih =>
    cases n with
    | zero => omega
    | succ n => simp [readWords, ih _ n (by omega)]

theorem contents (s : CPU) (top : UInt64) (a : Args) (h : Placement s top) :
    readWords (install s top a arm).mem (base top) 0 frameWords =
      (arm.map a.get).take frameWords := by
  have fit : (base top).toNat + (0 + (arm.map a.get).length) * wordBytes ≤ UInt64.size := by
    change (base top).toNat + frameBytes ≤ UInt64.size
    rw [position top h.roomNew]
    exact Nat.le_of_lt top.toNat_lt
  exact (take_words _ _ 0 frameWords (arm.map a.get).length (by rw [List.length_map]; decide)).symm.trans
    (congrArg (List.take frameWords) (read_after_write (base top) s.mem 0 (arm.map a.get) fit))

theorem launch (s : CPU) (top : UInt64) (a : Args) (h : Placement s top) :
    ∃ slots out, decodeArm first_frame_code = some (slots,start_code) ∧
      execute switch_code (install s top a slots) = some out ∧
      out.pc = a.start ∧ out.sp = top ∧ out.sp.toNat % stackAlign = 0 ∧
      out.x 19 = a.entry ∧ out.x 20 = a.context ∧ out.x 0 = s.x 2 ∧
      out.fpcr = 0 ∧ out.fpsr = 0 := by
  obtain ⟨out, ran, arg, _, pc, _, sp, aligned, regs, _⟩ :=
    switch_refines _ (valid s top a h)
  have image := regs.trans (contents s top a h)
  refine ⟨arm,out,arm_layout,ran,pc.trans ?_,UInt64.toNat_inj.mp (sp.trans (position top h.roomNew)),
    aligned,?_,?_,arg,?_,?_⟩
  all_goals simp [registers,arm,frameWords,Args.get] at image
  all_goals grind

end VesperProofs.FirstFrame.Arm

namespace VesperProofs.FirstFrame.SysV
open FiberSwitchX86

-- Decode the supported MOVs in order. CALL pushes the next PC onto
-- the stack. The inaccessible fall-through must be UD2.
def moveContext : List UInt8 := [0x4c,0x89,0xe7]
def moveArg : List UInt8 := [0x48,0x89,0xc6]
def callEntry : List UInt8 := [0xff,0xd3]
def invalid : List UInt8 := [0x0f,0x0b]
def returnOffset := moveContext.length + moveArg.length + callEntry.length

structure Invocation where
  target : UInt64
  context : UInt64
  argument : UInt64
  sp : Nat
  memory : Memory

def invoke (code : List UInt8) (s : Machine) : Option Invocation := do
  guard (code.take moveContext.length == moveContext)
  let rdi := s.saved.r12
  let rest := code.drop moveContext.length
  guard (rest.take moveArg.length == moveArg)
  let rsi := s.rax
  guard (rest.drop moveArg.length == callEntry ++ invalid)
  let sp := s.rsp - wordBytes
  let mem := put s.mem sp (splitWord (s.rip + UInt64.ofNat returnOffset))
  return ⟨s.saved.rbx,rdi,rsi,sp,mem⟩

theorem no_call (s : Machine) : invoke (moveContext ++ moveArg ++ invalid) s = none := rfl

theorem enter (p : Platform) (s : Machine) (base top : Nat) (a : Args)
    (h : Placement p s base top a)
    (write : ∀ k, top - bytes ≤ k → k < top → p.writable k)
    (entry : p.executable a.entry)
    (fits : a.start.toNat + start_x86_code.length ≤ addressLimit) :
    ∃ slots out call, decodeSysv first_frame_x86_code = some (slots,start_x86_code) ∧
      execute switch_x86_code (install s top a slots) = some out ∧
      invoke start_x86_code out = some call ∧
      call.target = a.entry ∧ p.executable call.target ∧
      call.context = a.context ∧ call.argument = s.rdx ∧
      call.sp + wordBytes = out.rsp ∧ (call.sp + wordBytes) % stackAlign = 0 ∧
      (∀ k, call.sp ≤ k → k < out.rsp → p.writable k) ∧
      (call.memory call.sp).word.toNat = a.start.toNat + returnOffset ∧
      ∀ k, k ≠ call.sp → call.memory k = out.mem k := by
  obtain ⟨slots,out,layoutEq,ran,pc,sp,aligned,main,ctx,arg,_,_⟩ := launch p s base top a h
  have room := h.room
  rw [size_eq] at room
  have enough : wordBytes ≤ frameBytes := by decide
  have roomPush : wordBytes ≤ out.rsp := by omega
  let next := out.rsp - wordBytes
  let ret := out.rip + UInt64.ofNat returnOffset
  let mem := put out.mem next (splitWord ret)
  refine ⟨slots,out,⟨out.saved.rbx,out.saved.r12,out.rax,next,mem⟩,
    layoutEq,ran,rfl,main,main.symm ▸ entry,ctx,arg, Nat.sub_add_cancel roomPush,?_,?_,?_,?_⟩
  · exact (congrArg (· % stackAlign) (Nat.sub_add_cancel roomPush)).trans aligned
  · intro k lo hi
    change out.rsp - wordBytes ≤ k at lo
    apply write
    · rw [size_eq]
      omega
    · omega
  · change (put out.mem next (splitWord ret) next).word.toNat = _
    rw [put, ite_eq_left rfl, word_roundtrip]
    have short : returnOffset < start_x86_code.length := by decide
    have representable : (UInt64.ofNat returnOffset).toNat = returnOffset := by decide
    unfold ret
    rw [pc, UInt64.toNat_add, representable, Nat.mod_eq_of_lt]
    change a.start.toNat + returnOffset < addressLimit
    omega
  · intro k ne
    exact ite_eq_right ne

end VesperProofs.FirstFrame.SysV

namespace VesperProofs.FirstFrame.Arm
open FiberSwitch

def moveArg : UInt32 := 0xaa0003e1
def moveContext : UInt32 := 0xaa1403e0
def branchLink : UInt32 := 0xd63f0260
def breakpoint : UInt32 := 0xd4200000
def instructionBytes : Nat := 4
def beforeReturn := [moveArg, moveContext, branchLink]
def returnOffset := beforeReturn.length * instructionBytes

def invoke (code : List UInt32) (s : CPU) : Option CPU := do
  let [first,second,third,trap] := code | none
  guard (first == moveArg)
  let args := put s.x 1 (s.x 0)
  guard (second == moveContext)
  let ctx := put args 0 (args 20)
  guard (third == branchLink && trap == breakpoint)
  return {s with pc := ctx 19, x := put ctx 30 (s.pc + UInt64.ofNat returnOffset)}

theorem swapped_moves (s : CPU) :
    invoke [moveContext,moveArg,branchLink,breakpoint] s = none := rfl

theorem enter (s : CPU) (top : UInt64) (a : Args) (h : Placement s top)
    (fits : a.start.toNat + start_code.length * instructionBytes ≤ UInt64.size) :
    ∃ slots out call, decodeArm first_frame_code = some (slots,start_code) ∧
      execute switch_code (install s top a slots) = some out ∧
      invoke start_code out = some call ∧ call.pc = a.entry ∧
      call.x 0 = a.context ∧ call.x 1 = s.x 2 ∧
      call.sp = top ∧ call.sp.toNat % stackAlign = 0 ∧
      (call.x 30).toNat = a.start.toNat + returnOffset ∧ call.mem = out.mem := by
  obtain ⟨slots,out,layoutEq,ran,pc,sp,aligned,main,ctx,arg,_⟩ := launch s top a h
  let regs := put (put (put out.x 1 (out.x 0)) 0 (out.x 20)) 30 (out.pc + UInt64.ofNat returnOffset)
  refine ⟨slots,out,{out with pc := out.x 19, x := regs},
    layoutEq,ran,rfl,main,ctx,arg,sp,aligned,?_,rfl⟩
  change (out.pc + UInt64.ofNat returnOffset).toNat = _
  have short : returnOffset < start_code.length * instructionBytes := by decide
  have representable : (UInt64.ofNat returnOffset).toNat = returnOffset := by decide
  rw [pc, UInt64.toNat_add, representable, Nat.mod_eq_of_lt]
  change a.start.toNat + returnOffset < UInt64.size
  omega

end VesperProofs.FirstFrame.Arm
