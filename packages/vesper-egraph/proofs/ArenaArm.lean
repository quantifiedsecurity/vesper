-- The linked leaf certificates share a decoder depth and reduction budget.
local macro "arena_decode_depth " cmd:command : command =>
  `(command| set_option maxRecDepth 4096 in $cmd)
local macro "arena_leaf_reductions " cmd:command : command =>
  `(command| set_option maxHeartbeats 2000000 in $cmd)

namespace Vesper.ArenaArm

local macro "arm_trace_depth " cmd:command : command =>
  `(command| set_option maxRecDepth 10000 in $cmd)

-- AAPCS64 leaf. Stack and result are distinct, aligned regions, both
-- writable. Slot indices below are in 64-bit words. No call can observe
-- the temporary stack contents.
def sp : Nat := 31
def zr : Nat := 31
def frameBytes : Nat := 128
def wordBytes : Nat := 8
def resultWords : Nat := 4

inductive Op
  | frame | ret | udf
  | imm (d k : Nat)
  | mov (d n : Nat)
  | cmpi (n k : Nat)
  | cmp (n m : Nat)
  | b (target : Nat)
  | bne (target : Nat)
  | bhi (target : Nat)
  | cbnz (n target : Nat)
  | cset (d : Nat)
  | csel (d n m : Nat)
  | udiv (d n m : Nat)
  | msub (d n m a : Nat)
  | sub (d n m : Nat)
  | add (d n m : Nat)
  | addr (d n k : Nat)
  | str (d n k : Nat)
  | ldr (d n k : Nat)

-- Each constructor fixes all opcode and condition bits. Branch displacements
-- are signed offsets in instructions from the address of the branch.
def regN (n : Nat) := n <<< 5
def regM (m : Nat) := m <<< 16
def regA (a : Nat) := a <<< 10
def immediate (k : Nat) := k <<< 10
def branchBits : Nat := 26
def conditionalBits : Nat := 19
def relative (bits pc target : Nat) := (target + 2^bits - pc) % 2^bits
def subImmBase : Nat := 0xd1000000
def retLinkBase : Nat := 0xd65f03c0
def undefinedTrapBase : Nat := 0x0000c11f
def movzBase : Nat := 0xd2800000
def movRegBase : Nat := 0xaa0003e0
def cmpImmBase : Nat := 0xf100001f
def cmpRegBase : Nat := 0xeb00001f
def branchBase : Nat := 0x14000000
def branchNEBase : Nat := 0x54000001
def branchHIBase : Nat := 0x54000008
def cbnzBase : Nat := 0xb5000000
def csetEQBase : Nat := 0x9a9f17e0
def cselNEBase : Nat := 0x9a801000
def udivBase : Nat := 0x9ac00800
def msubBase : Nat := 0x9b008000
def subRegBase : Nat := 0xcb000000
def addRegBase : Nat := 0x8b000000
def addImmBase : Nat := 0x91000000
def strUnsignedBase : Nat := 0xf9000000
def ldrUnsignedBase : Nat := 0xf9400000

def encode (pc : Nat) : Op → Nat
  | .frame => subImmBase + immediate frameBytes + regN sp + sp
  | .ret => retLinkBase
  | .udf => undefinedTrapBase
  | .imm d k => movzBase + regN k + d
  | .mov d n => movRegBase + regM n + d
  | .cmpi n k => cmpImmBase + immediate k + regN n
  | .cmp n m => cmpRegBase + regM m + regN n
  | .b t => branchBase + relative branchBits pc t
  | .bne t => branchNEBase + regN (relative conditionalBits pc t)
  | .bhi t => branchHIBase + regN (relative conditionalBits pc t)
  | .cbnz n t => cbnzBase + regN (relative conditionalBits pc t) + n
  | .cset d => csetEQBase + d
  | .csel d n m => cselNEBase + regM m + regN n + d
  | .udiv d n m => udivBase + regM m + regN n + d
  | .msub d n m a => msubBase + regM m + regA a + regN n + d
  | .sub d n m => subRegBase + regM m + regN n + d
  | .add d n m => addRegBase + regM m + regN n + d
  | .addr d n k => addImmBase + immediate k + regN n + d
  | .str d n k => strUnsignedBase + immediate k + regN n + d
  | .ldr d n k => ldrUnsignedBase + immediate k + regN n + d

def body : List Op :=
  [.frame, .imm 5 0, .cmpi 4 0, .mov 15 0, .mov 8 1,
   .mov 11 2, .mov 14 3, .mov 9 4, .str 5 sp 14, .bne 13,
   .imm 0 0, .mov 10 0, .b 18, .cbnz 9 15, .udf,
   .udiv 16 8 9, .msub 0 16 9 8, .mov 10 0, .cmpi 9 0, .bne 26,
   .addr 0 sp 0, .imm 1 0, .str 1 sp 0, .mov 9 0, .mov 10 8,
   .b 39, .cmpi 10 0, .cset 0, .imm 1 0, .sub 2 9 10,
   .cmp 0 zr, .csel 0 1 2, .add 0 8 0, .add 1 0 11, .cmp 8 0,
   .mov 12 0, .mov 13 1, .bhi 49, .b 46, .ldr 0 9 0,
   .ldr 1 9 1, .cmpi 0 1, .mov 12 0, .mov 11 1, .bne 56,
   .b 50, .cmp 12 13, .bhi 62, .b 59, .b 62,
   .sub 0 10 8, .imm 1 1, .mov 8 1, .mov 9 11, .mov 11 0,
   .b 63, .cmpi 12 0, .bne 77, .b 70, .cmp 13 14,
   .bhi 85, .b 78, .b 85, .str 8 15 0, .str 9 15 1,
   .str 10 15 2, .str 11 15 3, .imm 0 0, .addr sp sp frameBytes, .ret,
   .ldr 0 sp 14, .imm 1 0, .mov 8 1, .mov 9 0, .mov 10 0, .mov 11 0,
   .b 63, .udf, .addr 0 sp 16, .imm 1 1, .str 1 sp 2,
   .str 12 sp 3, .mov 9 0, .mov 10 13, .b 39, .addr 0 sp 32,
   .imm 1 0, .str 1 sp 4, .mov 9 0, .mov 10 8, .b 39]

arena_decode_depth
theorem encoded : body.mapIdx encode = allocator_dynamic_arm.map UInt32.toNat := by decide

inductive Value
  | word (x : UInt64)
  | stack (byte : Nat)
  | result

abbrev Memory := Nat → UInt64

structure State where
  reg : Nat → Value
  frame : Memory
  out : Memory
  left : UInt64
  right : UInt64

def put {α : Type} (f : Nat → α) (i : Nat) (v : α) : Nat → α :=
  fun j => if j = i then v else f j

def State.set (s : State) (d : Nat) (v : Value) : State :=
  { s with reg := put s.reg d v }

def State.data (s : State) (d : Nat) (x : UInt64) := s.set d (.word x)

def State.read (s : State) (n : Nat) : UInt64 :=
  if n = zr then 0 else match s.reg n with
    | .word x => x
    | _ => 0

abbrev Return := UInt64 × UInt64 × UInt64 × UInt64 × UInt64

def State.finish (s : State) : Option Return :=
  match s.reg sp, s.reg 0 with
  | .stack p, .word status =>
    if p = frameBytes then some (status, s.out 0, s.out 1, s.out 2, s.out 3) else none
  | _, _ => none

-- A return needs an intact SP and a scalar status. Any use of an
-- address as arithmetic data, bad memory access or trap fails closed.
def State.scalar (s : State) (n : Nat) : Bool :=
  n == zr || match s.reg n with
    | .word _ => true
    | _ => false

def run (code : List Op) : Nat → Nat → State → Option Return
  | 0, _, _ => none
  | fuel + 1, pc, s =>
    let next := run code fuel (pc+1)
    let jump (t : Nat) := run code fuel t s
    let binary (d n m : Nat) (f : UInt64 → UInt64 → UInt64) :=
      if s.scalar n && s.scalar m then next (s.data d (f (s.read n) (s.read m))) else none
    match code[pc]? with
    | none | some .udf => none
    | some .ret => s.finish
    | some .frame =>
      match s.reg sp with
      | .stack p => if p = frameBytes then next (s.set sp (.stack 0)) else none
      | _ => none
    | some (.imm d k) => next (s.data d (UInt64.ofNat k))
    | some (.mov d n) => next (s.set d (s.reg n))
    | some (.cmpi n k) =>
      if s.scalar n then next {s with left := s.read n, right := UInt64.ofNat k} else none
    | some (.cmp n m) =>
      if s.scalar n && s.scalar m then next {s with left := s.read n, right := s.read m} else none
    | some (.b t) => jump t
    | some (.bne t) => if s.left = s.right then next s else jump t
    | some (.bhi t) => if s.left ≤ s.right then next s else jump t
    | some (.cbnz n t) =>
      if s.scalar n then (if s.read n = 0 then next s else jump t) else none
    | some (.cset d) => next (s.data d (if s.left = s.right then 1 else 0))
    | some (.csel d n m) =>
      if s.scalar n && s.scalar m then
        next (s.data d (if s.left = s.right then s.read m else s.read n))
      else none
    | some (.udiv d n m) => binary d n m (· / ·)
    | some (.msub d n m a) =>
      if s.scalar a then binary d n m (fun x y => s.read a - x * y) else none
    | some (.sub d n m) => binary d n m (· - ·)
    | some (.add d n m) => binary d n m (· + ·)
    | some (.addr d n k) =>
      match s.reg n with
      | .stack p => next (s.set d (.stack (p+k)))
      | _ => none
    | some (.str d n k) =>
      if s.scalar d then
        match s.reg n with
        | .stack p =>
          let i := p / wordBytes + k
          if p % wordBytes = 0 ∧ i < frameBytes / wordBytes then
            next {s with frame := put s.frame i (s.read d)}
          else none
        | .result =>
          if k < resultWords then next {s with out := put s.out k (s.read d)} else none
        | _ => none
      else none
    | some (.ldr d n k) =>
      match s.reg n with
      | .stack p =>
        let i := p / wordBytes + k
        if p % wordBytes = 0 ∧ i < frameBytes / wordBytes then
          next (s.data d (s.frame i))
        else none
      | _ => none

def entry (start amount limit alignment : UInt64) (regs frame out : Memory) : State :=
  ⟨fun n => if n = sp then .stack frameBytes else
    match n with
    | 0 => .result
    | 1 => .word start
    | 2 => .word amount
    | 3 => .word limit
    | 4 => .word alignment
    | i => .word (regs i), frame, out, 0, 0⟩

def rejected : Option Return := some (0, 0, 0, 0, 0)

def checked (p n lim pad : UInt64) : Option Return :=
  let a := p + pad
  let b := a + n
  if p ≤ a then
    if a ≤ b then
      if b ≤ lim then some (0, 1, a, b, b - p) else rejected
    else rejected
  else rejected

def computed (p n lim al rem : UInt64) :=
  checked p n lim (if (if rem = 0 then (1 : UInt64) else 0) = 0 then al - rem else 0)

arm_trace_depth
arena_leaf_reductions
theorem trace (p n lim al : UInt64) (regs frame out : Memory) :
    run body body.length 0 (entry p n lim al regs frame out) =
    if al = 0 then
      if al = 0 then rejected else computed p n lim al 0
    else
      if al = 0 then none else
        if al = 0 then rejected else computed p n lim al (p - p / al * al) := by
  rfl

theorem remainder (p al : UInt64) : p - p / al * al = p % al := by
  have h := congrArg UInt64.ofNat (Nat.mod_add_div p.toNat al.toNat)
  rw [Nat.mul_comm] at h
  simp only [UInt64.ofNat_add, UInt64.ofNat_mul, ← UInt64.toNat_div,
    ← UInt64.toNat_mod, UInt64.ofNat_toNat] at h
  exact (congrArg (· - p / al * al) h.symm).trans (UInt64.add_sub_cancel ..)

def expected : Option (UInt64 × UInt64 × UInt64) → Option Return
  | none => rejected
  | some (a, b, work) => some (0, 1, a, b, work)

def invoke (words : List UInt32) (initial : State) :=
  if body.mapIdx encode = words.map UInt32.toNat then run body body.length 0 initial else none

theorem emitted_result (p n lim al : UInt64) (regs frame out : Memory) :
    invoke allocator_dynamic_arm (entry p n lim al regs frame out) =
      expected (dispatch_arena p n lim al) := by
  unfold invoke
  rw [ite_eq_left encoded, trace, remainder]
  by_cases ha : al = 0
  · simp [ha, dispatch_arena, Id.run, pure, bind, expected]
  by_cases hz : p % al = 0 <;>
    simp [ha, hz, computed, checked, dispatch_arena, Id.run, pure, bind] <;>
    (repeat' split) <;> simp_all [expected]

theorem reject_mutation (words : List UInt32) (h : words ≠ allocator_dynamic_arm) (s : State) :
    invoke words s = none := by
  unfold invoke
  rw [encoded]
  split
  · rename_i eq
    have back := congrArg (List.map UInt32.ofNat) eq
    simp [List.map_map, Function.comp_def] at back
    exact (h back.symm).elim
  · rfl

end Vesper.ArenaArm
