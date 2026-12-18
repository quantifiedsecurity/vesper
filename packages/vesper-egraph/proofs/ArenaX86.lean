/- The wrapper supplies ArenaExtracted and the linked ELF symbol allocator_dynamic_x86.
   Decode by checking an assembly certificate. Each block must occupy exactly its
   interval in the symbol, including the displacement from the *end* of each jump.
   No relocations, padding bytes or unexamined branch targets are admitted. -/
namespace VesperProofs.ArenaX86

local macro "x86_execution_budget " cmd:command : command =>
  `(command| set_option maxRecDepth 8192 in
      set_option maxHeartbeats 4000000 in $cmd)

inductive Reg where
  | ax | cx | dx | bx | sp | bp | si | di | r8 | r9 | r10 | r11 | r12 | r13 | r14 | r15
  deriving BEq

inductive Op where
  | subRsp | addRsp
  | mov (dst src : Reg)
  | load (dst base : Reg) (offset : Nat)
  | store (base : Reg) (offset : Nat) (src : Reg)
  | lea (dst : Reg) (offset : Nat)
  | clear (dst : Reg)
  | test (r : Reg)
  | cmp (left right : Reg)
  | setEq (dst : Reg) | setBE (dst : Reg)
  | add (dst src : Reg)
  | sub (dst src : Reg)
  | divRCX | cmoveR8RDX | cmpRCXOne | setEBXOne | storeSome

def wordBytes := 8
def frameBytes := 0xa8
def someSlot := 0x10
def someTag : UInt64 := 1
def noneTag : UInt64 := 0

namespace Encoding

def byteBits := 8
def little32 (v : UInt32) : List UInt8 :=
  [v.toUInt8, (v >>> byteBits.toUInt32).toUInt8,
   (v >>> (2 * byteBits).toUInt32).toUInt8, (v >>> (3 * byteBits).toUInt32).toUInt8]

def regBank := 8
def rexBase := 0x40
def rexW := 8
def rexR := 4
def rexB := 1
def rex (wide : Bool) (reg base : Reg) : UInt8 :=
  (rexBase + (if wide then rexW else 0) + rexR * (reg.ctorIdx / regBank) +
   rexB * (base.ctorIdx / regBank)).toUInt8

def modScale := 64
def direct := 3
def disp32 := 2
def disp8 := 1
def maxDisp8 := 127
def rspSib : UInt8 := 0x24
def modRM (mode : Nat) (reg base : Reg) : UInt8 :=
  (mode * modScale + reg.ctorIdx % regBank * regBank + base.ctorIdx % regBank).toUInt8

def mem (opcode : UInt8) (reg base : Reg) (off : Nat) : List UInt8 :=
  let mode := if off == 0 then 0 else if off ≤ maxDisp8 then disp8 else disp32
  let sib := if base == .sp then [rspSib] else []
  let disp := if mode == 0 then [] else if mode == disp8 then [off.toUInt8] else little32 off.toUInt32
  [rex true reg base, opcode, modRM mode reg base] ++ sib ++ disp

def binary (opcode : UInt8) (dst src : Reg) : List UInt8 :=
  [rex true src dst, opcode, modRM direct src dst]

def escape : UInt8 := 0x0f
def movToRM : UInt8 := 0x89
def movzx : UInt8 := 0xb6
def lowByteRex := 4
def setcc (opcode : UInt8) (dst : Reg) : List UInt8 :=
  let pre := fun reg => if dst.ctorIdx < lowByteRex then [] else [rex false reg dst]
  pre .ax ++ [escape, opcode, modRM direct .ax dst] ++
    pre dst ++ [escape, movzx, modRM direct dst dst]

def subRM : UInt8 := 0x29
def xorRM : UInt8 := 0x31
def cmpRM : UInt8 := 0x39
def cmove : UInt8 := 0x44
def rexWide : UInt8 := 0x48
def group1Imm32 : UInt8 := 0x81
def group1Imm8 : UInt8 := 0x83
def testRM : UInt8 := 0x85
def setEqual : UInt8 := 0x94
def setBelowEqual : UInt8 := 0x96
def subRspModRM : UInt8 := 0xec
def addRspModRM : UInt8 := 0xc4
def movFromRM : UInt8 := 0x8b
def lea : UInt8 := 0x8d
def addRM : UInt8 := 0x01
def group3 : UInt8 := 0xf7
def divRcxModRM : UInt8 := 0xf1
def rexWideR : UInt8 := 0x4c
def cmoveR8RdxModRM : UInt8 := 0xc2
def cmpRcxModRM : UInt8 := 0xf9
def movEbxImm32 : UInt8 := 0xbb
def movImmToRM : UInt8 := 0xc7
def jumpEqual : UInt8 := 0x84
def jumpNotEqual : UInt8 := 0x85
def jumpAbove : UInt8 := 0x87
def jumpNear : UInt8 := 0xe9
def returnNear : UInt8 := 0xc3
def undefinedInstruction : UInt8 := 0x0b

-- Only the forms used by the certificate are needed. XOR32 and MOVZX32 both
-- clear the high half, so each SETcc/MOVZX pair yields a whole 64-bit word.
def op : Op → List UInt8
  | .subRsp => [rexWide, group1Imm32, subRspModRM] ++ little32 frameBytes.toUInt32
  | .addRsp => [rexWide, group1Imm32, addRspModRM] ++ little32 frameBytes.toUInt32
  | .mov d s => binary movToRM d s
  | .load d b o => mem movFromRM d b o
  | .store b o s => mem movToRM s b o
  | .lea d o => mem lea d .sp o
  | .clear d => (if d.ctorIdx < regBank then [] else [rex false d d]) ++ [xorRM, modRM direct d d]
  | .test r => binary testRM r r
  | .cmp l r => binary cmpRM l r
  | .setEq d => setcc setEqual d
  | .setBE d => setcc setBelowEqual d
  | .add d s => binary addRM d s
  | .sub d s => binary subRM d s
  | .divRCX => [rexWide, group3, divRcxModRM]
  | .cmoveR8RDX => [rexWideR, escape, cmove, cmoveR8RdxModRM]
  | .cmpRCXOne => [rexWide, group1Imm8, cmpRcxModRM, someTag.toUInt8]
  | .setEBXOne => [movEbxImm32] ++ little32 someTag.toUInt32
  | .storeSome => mem movImmToRM .ax .sp someSlot ++ little32 someTag.toUInt32

end Encoding

inductive Label where
  | entry | noDiv | divide | alignTest | invalid | allocate | checkSize
  | resume | gotSome | sizeTest | checkLimit | badAddress | accept | tagTest
  | gotNone | limitTest | good | overflow | epilogue | reject | trap | pack | fail

def Label.pc : Label → Nat
  | .entry => 0 | .noDiv => 0x5a | .divide => 0x64 | .alignTest => 0x72
  | .invalid => 0x7e | .allocate => 0x96 | .checkSize => 0xda | .resume => 0xdf
  | .gotSome => 0x102 | .sizeTest => 0x107 | .checkLimit => 0x118 | .badAddress => 0x11d
  | .accept => 0x122 | .tagTest => 0x13e | .gotNone => 0x14a | .limitTest => 0x14f
  | .good => 0x162 | .overflow => 0x167 | .epilogue => 0x16c | .reject => 0x1bb
  | .trap => 0x1d3 | .pack => 0x1d5 | .fail => 0x1fb

def layout : List Label :=
  [.entry, .noDiv, .divide, .alignTest, .invalid, .allocate, .checkSize,
   .resume, .gotSome, .sizeTest, .checkLimit, .badAddress, .accept, .tagTest,
   .gotNone, .limitTest, .good, .overflow, .epilogue, .reject, .trap, .pack, .fail]

inductive Exit where
  | je (yes no : Label) | jne (yes no : Label) | ja (yes no : Label)
  | jmp (target : Label) | fall (target : Label) | ret | ud2

def saveBX := 0x78
def saveR12 := 0x80
def saveR13 := 0x88
def saveR14 := 0x90
def saveR15 := 0x98
def nextSlot := 0x58
def limitSlot := 0x60
def outSlot := 0x68
def zeroSlot := 0x70
def failedSlot := 0x20

def block : Label → List Op × Exit
  | .entry =>
    ([.subRsp, .store .sp saveBX .bx, .store .sp saveR12 .r12,
      .store .sp saveR13 .r13, .store .sp saveR14 .r14, .store .sp saveR15 .r15,
      .clear .ax, .test .r8, .setEq .r9, .store .sp outSlot .di,
      .mov .bx .si, .mov .r14 .dx, .store .sp limitSlot .cx, .mov .r12 .r8,
      .store .sp zeroSlot .ax, .test .r9], .je .divide .noDiv)
  | .noDiv => ([.clear .ax, .mov .r13 .ax], .jmp .alignTest)
  | .divide => ([.mov .ax .bx, .mov .cx .r12, .clear .dx, .divRCX, .mov .r13 .dx], .fall .alignTest)
  | .alignTest => ([.mov .ax .r12, .test .ax], .jne .allocate .invalid)
  | .invalid =>
    ([.mov .ax .bx, .lea .cx 0, .clear .dx, .store .sp 0 .dx,
      .mov .r12 .cx, .mov .r13 .ax], .jmp .resume)
  | .allocate =>
    ([.mov .ax .bx, .mov .cx .r14, .mov .dx .r12, .mov .si .r13,
      .test .si, .setEq .di, .clear .r8, .sub .dx .si, .test .di, .cmoveR8RDX,
      .add .r8 .ax, .add .cx .r8, .cmp .ax .r8, .setBE .ax, .mov .r15 .r8,
      .store .sp nextSlot .cx, .test .ax], .je .badAddress .checkSize)
  | .checkSize => ([], .jmp .sizeTest)
  | .resume =>
    ([.mov .ax .r12, .load .cx .ax 0, .load .ax .ax wordBytes, .cmpRCXOne,
      .setEq .dx, .mov .r15 .cx, .mov .r14 .ax, .test .dx], .je .tagTest .gotSome)
  | .gotSome => ([], .jmp .accept)
  | .sizeTest => ([.mov .ax .r15, .load .cx .sp nextSlot, .cmp .ax .cx], .ja .overflow .checkLimit)
  | .checkLimit => ([], .jmp .limitTest)
  | .badAddress => ([], .jmp .overflow)
  | .accept =>
    ([.mov .ax .bx, .mov .cx .r13, .mov .dx .r14, .sub .cx .ax,
      .setEBXOne, .mov .r12 .dx, .mov .r14 .cx], .jmp .epilogue)
  | .tagTest => ([.mov .ax .r15, .test .ax], .jne .trap .gotNone)
  | .gotNone => ([], .jmp .reject)
  | .limitTest => ([.load .ax .sp limitSlot, .load .cx .sp nextSlot, .cmp .cx .ax], .ja .fail .good)
  | .good => ([], .jmp .pack)
  | .overflow => ([], .jmp .fail)
  | .epilogue =>
    ([.load .ax .sp outSlot, .mov .cx .bx, .mov .dx .r12, .mov .si .r13, .mov .di .r14,
      .store .ax 0 .cx, .store .ax wordBytes .dx, .store .ax (2 * wordBytes) .si,
      .store .ax (3 * wordBytes) .di, .clear .ax, .load .bx .sp saveBX, .load .r12 .sp saveR12,
      .load .r13 .sp saveR13, .load .r14 .sp saveR14, .load .r15 .sp saveR15, .addRsp], .ret)
  | .reject =>
    ([.load .ax .sp zeroSlot, .clear .cx, .mov .bx .cx, .mov .r12 .ax,
      .mov .r13 .ax, .mov .r14 .ax], .jmp .epilogue)
  | .trap => ([], .ud2)
  | .pack =>
    ([.mov .ax .r15, .load .cx .sp nextSlot, .lea .dx someSlot, .storeSome,
      .store .sp (someSlot + wordBytes) .ax, .mov .r12 .dx, .mov .r13 .cx], .jmp .resume)
  | .fail =>
    ([.mov .ax .bx, .lea .cx failedSlot, .clear .dx, .store .sp failedSlot .dx,
      .mov .r12 .cx, .mov .r13 .ax], .jmp .resume)

def rel32Bytes := 4

def endBytes (pc : Nat) (e : Exit) : List UInt8 × Bool :=
  let jump := fun (code : List UInt8) (target : Label) (fall : Option Label) =>
    let after := pc + code.length + rel32Bytes
    (code ++ Encoding.little32 (target.pc.toUInt32 - after.toUInt32),
     fall.all fun l => l.pc == after)
  match e with
  | .je y n => jump [Encoding.escape, Encoding.jumpEqual] y (some n)
  | .jne y n => jump [Encoding.escape, Encoding.jumpNotEqual] y (some n)
  | .ja y n => jump [Encoding.escape, Encoding.jumpAbove] y (some n)
  | .jmp y => jump [Encoding.jumpNear] y none
  | .fall y => ([], y.pc == pc)
  | .ret => ([Encoding.returnNear], true)
  | .ud2 => ([Encoding.escape, Encoding.undefinedInstruction], true)

def verify (pc : Nat) (bytes : List UInt8) : List Label → Bool
  | [] => bytes.isEmpty
  | l :: ls =>
    let (ops, e) := block l
    let body := ops.flatMap Encoding.op
    let (tail, ok) := endBytes (pc + body.length) e
    let code := body ++ tail
    l.pc == pc && ok && bytes.take code.length == code &&
      verify (pc + code.length) (bytes.drop code.length) ls

def decode (bytes : List UInt8) : Option (Label → List Op × Exit) :=
  if verify 0 bytes layout then some block else none

arena_decode_depth
arena_leaf_reductions
theorem decode_linked : decode allocator_dynamic_x86 = some block := by rfl

theorem layout_complete (l : Label) : l ∈ layout := by cases l <;> simp [layout]

theorem verified_unique (labels : List Label) (pc : Nat) (a b : List UInt8)
    (ha : verify pc a labels = true) (hb : verify pc b labels = true) : a = b := by
  induction labels generalizing pc a b with
  | nil => simp [verify] at ha hb; exact ha.trans hb.symm
  | cons l ls ih =>
    simp only [verify, Bool.and_eq_true, beq_iff_eq] at ha hb
    have front := ha.1.2.trans hb.1.2.symm
    have back := ih _ _ _ ha.2 hb.2
    exact (List.take_append_drop _ a).symm.trans
      ((congr (congrArg List.append front) back).trans (List.take_append_drop _ b))

-- Includes truncated symbols, appended data and modifications on untaken paths.
theorem reject_mutation (bytes : List UInt8) (h : bytes ≠ allocator_dynamic_x86) :
    decode bytes = none := by
  unfold decode
  split
  · rename_i ok
    exact False.elim (h (verified_unique layout 0 bytes allocator_dynamic_x86 ok (by rfl)))
  · rfl

/- The ABI grants separate regions for the caller-provided result, the leaf's
   scratch frame, and the return PC at entry RSP. Region-relative addresses
   avoid choosing a stack or result base. Every memory access is a whole word.
   Invalid operands or addresses poison the run, including a discarded load.
   Irrelevant flags are invalidated, and consumers require defined flags. -/
inductive Value where
  | word (v : UInt64)
  | frame (offset : Nat)
  | out (base : UInt64)

structure Caller where
  regs : Reg → UInt64
  scratch : Nat → UInt64
  output : Nat → UInt64
  rsp : UInt64
  returnPC : UInt64
  destination : UInt64

structure Flags where
  zero : Bool
  belowEq : Bool

structure Machine where
  regs : Reg → Value
  stack : Nat → Value
  output : Nat → UInt64 × Value
  flags : Option Flags := none
  valid : Bool := true

def initial (c : Caller) (start amount limit alignment : UInt64) : Machine where
  regs := fun
    | .di => .out c.destination
    | .si => .word start
    | .dx => .word amount
    | .cx => .word limit
    | .r8 => .word alignment
    | .sp => .frame frameBytes
    | r => .word (c.regs r)
  stack := fun off => .word (c.scratch off)
  output := fun off => (c.destination + off.toUInt64, .word (c.output off))

def resultBytes := 4 * wordBytes

namespace Machine

def fault (m : Machine) : Machine := { m with valid := false }

def write (m : Machine) (r : Reg) (v : Value) : Machine :=
  { m with regs := fun k => if k == r then v else m.regs k }

def fits (o size : Nat) := o % wordBytes == 0 && decide (o + wordBytes ≤ size)

def load (m : Machine) (d b : Reg) (off : Nat) : Machine :=
  match m.regs b, m.regs .sp with
  | .frame p, .frame 0 =>
    if fits (p + off) frameBytes then m.write d (m.stack (p + off)) else m.fault
  | _, _ => m.fault

def store (m : Machine) (b : Reg) (off : Nat) (v : Value) : Machine :=
  match m.regs b, m.regs .sp with
  | .frame p, .frame 0 =>
    if fits (p + off) frameBytes then
      { m with stack := fun k => if k == p + off then v else m.stack k }
    else m.fault
  | .out base, _ =>
    if fits off resultBytes then
      { m with output := fun k =>
          if k == off then (base + off.toUInt64, v) else m.output k }
    else m.fault
  | _, _ => m.fault

def adjust (m : Machine) (before after : Nat) : Machine :=
  match m.regs .sp with
  | .frame p =>
    if p == before then { m.write .sp (.frame after) with flags := none } else m.fault
  | _ => m.fault

def compare (m : Machine) (x y : Value) : Machine :=
  match x, y with
  | .word a, .word b => { m with flags := some ⟨a == b, decide (a ≤ b)⟩ }
  | _, _ => m.fault

def setcc (m : Machine) (r : Reg) (cond : Flags → Bool) : Machine :=
  match m.flags with
  | some f => m.write r (.word (if cond f then 1 else 0))
  | none => m.fault

def arith (m : Machine) (d s : Reg) (f : UInt64 → UInt64 → UInt64) : Machine :=
  match m.regs d, m.regs s with
  | .word a, .word b => { m.write d (.word (f a b)) with flags := none }
  | _, _ => m.fault

-- With RDX cleared, the unsigned 128-bit dividend is exactly RAX and
-- the quotient necessarily fits. Reject any use outside this domain.
def divide (m : Machine) : Machine :=
  match m.regs .dx, m.regs .ax, m.regs .cx with
  | .word hi, .word lo, .word divisor =>
    { (m.write .ax (.word (lo / divisor))).write .dx (.word (lo % divisor)) with
      flags := none, valid := m.valid && hi == 0 && divisor != 0 }
  | _, _, _ => m.fault

def step (m : Machine) : Op → Machine
  | .subRsp => m.adjust frameBytes 0
  | .addRsp => m.adjust 0 frameBytes
  | .mov d s => m.write d (m.regs s)
  | .load d b o => m.load d b o
  | .store b o s => m.store b o (m.regs s)
  | .lea d o =>
    match m.regs .sp with
    | .frame p => m.write d (.frame (p + o))
    | _ => m.fault
  | .clear d => { m.write d (.word 0) with flags := none }
  | .test r => m.compare (m.regs r) (.word 0)
  | .cmp l r => m.compare (m.regs l) (m.regs r)
  | .setEq d => m.setcc d Flags.zero
  | .setBE d => m.setcc d Flags.belowEq
  | .add d s => m.arith d s (· + ·)
  | .sub d s => m.arith d s (· - ·)
  | .divRCX => m.divide
  | .cmoveR8RDX =>
    match m.flags, m.regs .dx, m.regs .r8 with
    | some f, .word x, .word y => m.write .r8 (.word (if f.zero then x else y))
    | _, _, _ => m.fault
  | .cmpRCXOne => m.compare (m.regs .cx) (.word someTag)
  | .setEBXOne => m.write .bx (.word someTag)
  | .storeSome => m.store .sp someSlot (.word someTag)

-- Force the preceding step to a record before projecting its fields.
-- This keeps kernel replay linear in the number of register updates.
def advance (m : Machine) (op : Op) : Machine :=
  Machine.casesOn (motive := fun _ => Machine) m fun regs stack output flags valid =>
    step ⟨regs, stack, output, flags, valid⟩ op

end Machine

structure Observation where
  pc : UInt64
  rsp : UInt64
  saved : Value × Value × Value × Value × Value × Value
  status : Value
  result : (UInt64 × Value) × (UInt64 × Value) × (UInt64 × Value) × (UInt64 × Value)

def returned (c : Caller) (m : Machine) : Option Observation :=
  match m.regs .sp with
  | .frame p =>
    if p == frameBytes && m.valid then
      some ⟨c.returnPC, c.rsp + wordBytes.toUInt64,
        (m.regs .bx, m.regs .bp, m.regs .r12, m.regs .r13, m.regs .r14, m.regs .r15),
        m.regs .ax, (m.output 0, m.output wordBytes, m.output (2 * wordBytes), m.output (3 * wordBytes))⟩
    else none
  | _ => none

def execute (c : Caller) (program : Label → List Op × Exit) :
    Nat → Label → Machine → Option Observation
  | 0, _, _ => none
  | fuel + 1, l, m =>
    let (ops, edge) := program l
    let s := ops.foldl Machine.advance m
    let go := fun next => execute c program fuel next s
    let branch := fun (test : Flags → Bool) yes no =>
      match s.flags with
      | some f => if test f then go yes else go no
      | none => none
    match edge with
    | .je y n => branch Flags.zero y n
    | .jne y n => branch Flags.zero n y
    | .ja y n => branch Flags.belowEq n y
    | .jmp y | .fall y => go y
    | .ret => returned c s
    | .ud2 => none

def run (bytes : List UInt8) (c : Caller) (a n l k : UInt64) : Option Observation :=
  (decode bytes).bind fun program =>
    execute c program layout.length .entry (initial c a n l k)

def expected (c : Caller) (result : Option (UInt64 × UInt64 × UInt64)) : Observation :=
  let cell := fun (index : Nat) (v : UInt64) =>
    (c.destination + (index * wordBytes).toUInt64, Value.word v)
  ⟨c.returnPC, c.rsp + wordBytes.toUInt64,
   (.word (c.regs .bx), .word (c.regs .bp), .word (c.regs .r12), .word (c.regs .r13),
    .word (c.regs .r14), .word (c.regs .r15)), .word 0,
   match result with
   | some (a, n, d) => (cell 0 someTag, cell 1 a, cell 2 n, cell 3 d)
   | none => (cell 0 noneTag, cell 1 0, cell 2 0, cell 3 0)⟩

def isZeroBit (b : Bool) : Bool := ((if b then 1 else 0 : UInt64) == 0)

def reduced (c : Caller) (a n l k r : UInt64) (ok : Bool) : Option Observation :=
  let padding := if isZeroBit (r == 0) then k - r else 0
  let addr := padding + a
  let next := n + addr
  let fail := if ok then some (expected c none) else none
  if k == 0 then fail
  else if isZeroBit (decide (a ≤ addr)) then fail
  else if decide (addr ≤ next) then
    if decide (next ≤ l) then
      if ok then some (expected c (some (addr, next, next - a))) else none
    else fail
  else fail

x86_execution_budget
theorem execute_blocks (c : Caller) (a n l k : UInt64) :
    execute c block layout.length .entry (initial c a n l k) =
      if isZeroBit (k == 0) then reduced c a n l k (a % k) (k != 0)
      else reduced c a n l k 0 true := by rfl

theorem isZeroBit_eq (b : Bool) : isZeroBit b = !b := by cases b <;> rfl

theorem emitted_result (c : Caller) (start amount limit alignment : UInt64) :
    run allocator_dynamic_x86 c start amount limit alignment =
      some (expected c (Vesper.dispatch_arena start amount limit alignment)) := by
  unfold run
  rw [decode_linked, Option.bind_some, execute_blocks]
  by_cases ha : alignment = 0
  · simp [ha, reduced, isZeroBit_eq, Vesper.dispatch_arena, Id.run, pure, bind]
  by_cases hz : start % alignment = 0 <;>
    simp [ha, hz, reduced, isZeroBit_eq, Vesper.dispatch_arena, Id.run, pure, bind,
      UInt64.add_comm] <;> (repeat' split) <;> simp_all
  rename_i hlt h
  exact False.elim ((UInt64.not_lt.mpr h.1.1) hlt)

end VesperProofs.ArenaX86
