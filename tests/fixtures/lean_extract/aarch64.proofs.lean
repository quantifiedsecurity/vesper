namespace VesperProofs.AArch64
open Vesper

-- AAPCS64 scalar inputs and result, plus the scratch register, the carry
-- ("lo") flag and the zero flag used by these leaf functions. The sweep
-- supplies both code lists from the exports of the aarch64 object.
structure Registers where
  x0 : UInt64
  x1 : UInt64
  x2 : UInt64
  lo : Bool
  zero : Bool

-- Decode only these register forms. RET X30 must end the symbol.
def retX30 : UInt32 := 0xd65f03c0
def addX0X0One : UInt32 := 0x91000400
def addX1X0X1 : UInt32 := 0x8b010001
def movnX2Zero : UInt32 := 0x92800002
def cmpX1X0 : UInt32 := 0xeb00003f
def csetX0Lo : UInt32 := 0x9a9f27e0
def cmpX0Zero : UInt32 := 0xeb1f001f
def cselX0X2X1Ne : UInt32 := 0x9a811040

-- Only the kernel equations are needed for replay. Suppress the auxiliary
-- unsafe recursive implementation Lean would generate for a compiled def.
noncomputable def execute : List UInt32 → Registers → Option UInt64
  | [], _ => none
  | op :: rest, s =>
    if op == retX30 then
      if rest.isEmpty then some s.x0 else none
    else if op == addX0X0One then execute rest {s with x0 := s.x0 + 1}
    else if op == addX1X0X1 then execute rest {s with x1 := s.x0 + s.x1}
    else if op == movnX2Zero then execute rest {s with x2 := ~~~(0 : UInt64)}
    else if op == cmpX1X0 then execute rest {s with lo := decide (s.x1 < s.x0)}
    else if op == csetX0Lo then execute rest {s with x0 := if s.lo then 1 else 0}
    else if op == cmpX0Zero then execute rest {s with zero := decide (s.x0 = 0)}
    else if op == cselX0X2X1Ne then execute rest {s with x0 := if s.zero then s.x1 else s.x2}
    else none

theorem increment_refines (s : Registers) : execute inc_code s = some (inc s.x0) := by
  rfl

theorem saturating_add_refines (s : Registers) :
    execute saturating_add_u64_code s = some (saturating_add_u64 s.x0 s.x1) := by
  by_cases overflow : s.x0 + s.x1 < s.x0
  · simp [execute, saturating_add_u64_code, retX30, addX0X0One, addX1X0X1, movnX2Zero, cmpX1X0,
      csetX0Lo, cmpX0Zero, cselX0X2X1Ne, saturating_add_u64, overflow]
    decide
  · simp [execute, saturating_add_u64_code, retX30, addX0X0One, addX1X0X1, movnX2Zero, cmpX1X0,
      csetX0Lo, cmpX0Zero, cselX0X2X1Ne, saturating_add_u64, overflow]

theorem changed_instruction_refuted :
    execute [addX1X0X1, retX30] ⟨0, 0, 0, false, false⟩ ≠ some (inc 0) := by
  decide

end VesperProofs.AArch64
