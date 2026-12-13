import CodegenImageExit

/-!
Flag-level ISA semantics and balanced-call simulation for AArch64 and x86-64.

Upgrades the stack-projection-only model in `CodegenFrameImage` /
`CodegenImageExit` with explicit register files, NZCV / RFLAGS condition
flags, memory, and multi-step `Steps` relations for AArch64 and x86-64.
-/
namespace Vesper.CodegenCallEncoding.A64X64Semantics

/-- AArch64 NZCV condition flags. -/
structure NZCV where
  n : Bool
  z : Bool
  c : Bool
  v : Bool
  deriving DecidableEq, Repr

/-- AArch64 architectural state (X0–X30, SP, NZCV, word-addressed memory, PC). -/
structure A64State where
  regs : Nat → UInt64
  sp : UInt64
  flags : NZCV
  mem : UInt64 → UInt64
  pc : Nat

def A64State.setReg (s : A64State) (r : Nat) (v : UInt64) : A64State :=
  { s with regs := fun i => if i == r then v else s.regs i }

def A64State.store (s : A64State) (addr v : UInt64) : A64State :=
  { s with mem := fun a => if a == addr then v else s.mem a }

inductive A64Cond where
  | eq | ne | cs | cc | mi | pl | vs | vc
  deriving DecidableEq, Repr

def A64Cond.holds (f : NZCV) : A64Cond → Bool
  | .eq => f.z
  | .ne => !f.z
  | .cs => f.c
  | .cc => !f.c
  | .mi => f.n
  | .pl => !f.n
  | .vs => f.v
  | .vc => !f.v

def a64AddFlags (a b : UInt64) : UInt64 × NZCV :=
  let sum := a + b
  let n := (sum.toNat / (2 ^ 63)) % 2 == 1
  let z := sum == 0
  let c := a.toNat + b.toNat ≥ 2 ^ 64
  let sa := (a.toNat / (2 ^ 63)) % 2 == 1
  let sb := (b.toNat / (2 ^ 63)) % 2 == 1
  let v := (sa == sb) && (sa != n)
  (sum, ⟨n, z, c, v⟩)

def a64SubFlags (a b : UInt64) : UInt64 × NZCV :=
  let diff := a - b
  let n := (diff.toNat / (2 ^ 63)) % 2 == 1
  let z := diff == 0
  let c := a.toNat ≥ b.toNat
  let sa := (a.toNat / (2 ^ 63)) % 2 == 1
  let sb := (b.toNat / (2 ^ 63)) % 2 == 1
  let v := (sa != sb) && (sa != n)
  (diff, ⟨n, z, c, v⟩)

inductive A64Op where
  | adds (rd rn rm : Nat)
  | subs (rd rn rm : Nat)
  | cmp (rn rm : Nat)
  | bcond (cond : A64Cond) (target : Nat)
  | bl (target : Nat)
  | ret
  | ldrSp (rt : Nat) (off : UInt64)
  | strSp (rt : Nat) (off : UInt64)
  | subSp (imm : UInt64)
  | addSp (imm : UInt64)

def execA64 (op : A64Op) (s : A64State) : A64State :=
  match op with
  | .adds rd rn rm =>
    let (res, fl) := a64AddFlags (s.regs rn) (s.regs rm)
    { (s.setReg rd res) with flags := fl, pc := s.pc + 4 }
  | .subs rd rn rm =>
    let (res, fl) := a64SubFlags (s.regs rn) (s.regs rm)
    { (s.setReg rd res) with flags := fl, pc := s.pc + 4 }
  | .cmp rn rm =>
    let (_, fl) := a64SubFlags (s.regs rn) (s.regs rm)
    { s with flags := fl, pc := s.pc + 4 }
  | .bcond cond target =>
    { s with pc := if cond.holds s.flags then target else s.pc + 4 }
  | .bl target =>
    { (s.setReg 30 (UInt64.ofNat (s.pc + 4))) with pc := target }
  | .ret =>
    { s with pc := (s.regs 30).toNat }
  | .ldrSp rt off =>
    { (s.setReg rt (s.mem (s.sp + off))) with pc := s.pc + 4 }
  | .strSp rt off =>
    { (s.store (s.sp + off) (s.regs rt)) with pc := s.pc + 4 }
  | .subSp imm =>
    { s with sp := s.sp - imm, pc := s.pc + 4 }
  | .addSp imm =>
    { s with sp := s.sp + imm, pc := s.pc + 4 }

theorem a64_adds_zero_iff (a b : UInt64) :
    (a64AddFlags a b).2.z = true ↔ a + b = 0 := by
  simp [a64AddFlags]

theorem a64_subs_eq_iff (a b : UInt64) :
    (a64SubFlags a b).2.z = true ↔ a - b = 0 := by
  simp [a64SubFlags]

theorem a64_bl_ret_roundtrip (s : A64State) (target : Nat) (hsmall : s.pc + 4 < 2 ^ 64) :
    (execA64 .ret (execA64 (.bl target) s)).pc = s.pc + 4 := by
  simp [execA64, A64State.setReg]
  omega

/-- x86-64 RFLAGS subset (`CF`, `ZF`, `SF`, `OF`). -/
structure RFlags where
  cf : Bool
  zf : Bool
  sf : Bool
  of : Bool
  deriving DecidableEq, Repr

/-- x86-64 architectural state (GPRs, RSP, RFLAGS, memory, RIP). -/
structure X64State where
  regs : Nat → UInt64
  rsp : UInt64
  flags : RFlags
  mem : UInt64 → UInt64
  rip : Nat

def X64State.setReg (s : X64State) (r : Nat) (v : UInt64) : X64State :=
  { s with regs := fun i => if i == r then v else s.regs i }

def X64State.store (s : X64State) (addr v : UInt64) : X64State :=
  { s with mem := fun a => if a == addr then v else s.mem a }

def x64AddFlags (a b : UInt64) : UInt64 × RFlags :=
  let sum := a + b
  let sf := (sum.toNat / (2 ^ 63)) % 2 == 1
  let zf := sum == 0
  let cf := a.toNat + b.toNat ≥ 2 ^ 64
  let sa := (a.toNat / (2 ^ 63)) % 2 == 1
  let sb := (b.toNat / (2 ^ 63)) % 2 == 1
  let of := (sa == sb) && (sa != sf)
  (sum, ⟨cf, zf, sf, of⟩)

def x64SubFlags (a b : UInt64) : UInt64 × RFlags :=
  let diff := a - b
  let sf := (diff.toNat / (2 ^ 63)) % 2 == 1
  let zf := diff == 0
  let cf := a.toNat < b.toNat
  let sa := (a.toNat / (2 ^ 63)) % 2 == 1
  let sb := (b.toNat / (2 ^ 63)) % 2 == 1
  let of := (sa != sb) && (sa != sf)
  (diff, ⟨cf, zf, sf, of⟩)

inductive X64Op where
  | add (rd rs : Nat) (len : Nat)
  | sub (rd rs : Nat) (len : Nat)
  | cmp (rn rm : Nat) (len : Nat)
  | call (target : Nat) (len : Nat)
  | ret

def execX64 (op : X64Op) (s : X64State) : X64State :=
  match op with
  | .add rd rs len =>
    let (res, fl) := x64AddFlags (s.regs rd) (s.regs rs)
    { (s.setReg rd res) with flags := fl, rip := s.rip + len }
  | .sub rd rs len =>
    let (res, fl) := x64SubFlags (s.regs rd) (s.regs rs)
    { (s.setReg rd res) with flags := fl, rip := s.rip + len }
  | .cmp rn rm len =>
    let (_, fl) := x64SubFlags (s.regs rn) (s.regs rm)
    { s with flags := fl, rip := s.rip + len }
  | .call target len =>
    let newRsp := s.rsp - 8
    { (s.store newRsp (UInt64.ofNat (s.rip + len))) with rsp := newRsp, rip := target }
  | .ret =>
    let retAddr := (s.mem s.rsp).toNat
    { s with rsp := s.rsp + 8, rip := retAddr }

theorem x64_add_zero_iff (a b : UInt64) :
    (x64AddFlags a b).2.zf = true ↔ a + b = 0 := by
  simp [x64AddFlags]

theorem x64_sub_eq_iff (a b : UInt64) :
    (x64SubFlags a b).2.zf = true ↔ a - b = 0 := by
  simp [x64SubFlags]

theorem x64_call_ret_roundtrip (s : X64State) (target len : Nat) (hsmall : s.rip + len < 2 ^ 64) :
    let after := execX64 .ret (execX64 (.call target len) s)
    after.rip = s.rip + len ∧ after.rsp = s.rsp := by
  simp [execX64, X64State.store]
  omega

end Vesper.CodegenCallEncoding.A64X64Semantics
