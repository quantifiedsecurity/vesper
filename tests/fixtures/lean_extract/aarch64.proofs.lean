namespace VesperProofs.AArch64
open Vesper

-- AAPCS64 scalar inputs and result, plus the scratch registers and flag
-- used by these leaf functions. The test supplies both code lists from ELF.
structure Registers where
  x0 : UInt64
  x1 : UInt64
  x5 : UInt64
  x6 : UInt64
  carry : Bool

-- Decode only these register forms. RET X30 must end the symbol.
def retX30 : UInt32 := 0xd65f03c0
def addX0X0One : UInt32 := 0x91000400
def addX5X0X1 : UInt32 := 0x8b010005
def movnX6Zero : UInt32 := 0x92800006
def cmpX5X0 : UInt32 := 0xeb0000bf
def cselX0X6X5Lo : UInt32 := 0x9a8530c0

-- Only the kernel equations are needed for replay. Suppress the auxiliary
-- unsafe recursive implementation Lean would generate for a compiled def.
noncomputable def execute : List UInt32 → Registers → Option UInt64
  | [], _ => none
  | op :: rest, s =>
    if op == retX30 then
      if rest.isEmpty then some s.x0 else none
    else if op == addX0X0One then execute rest {s with x0 := s.x0 + 1}
    else if op == addX5X0X1 then execute rest {s with x5 := s.x0 + s.x1}
    else if op == movnX6Zero then execute rest {s with x6 := ~~~(0 : UInt64)}
    else if op == cmpX5X0 then execute rest {s with carry := decide (s.x0 ≤ s.x5)}
    else if op == cselX0X6X5Lo then execute rest {s with x0 := if s.carry then s.x5 else s.x6}
    else none

theorem increment_refines (s : Registers) : execute inc_code s = some (inc s.x0) := by
  rfl

theorem saturating_add_refines (s : Registers) :
    execute saturating_add_u64_code s = some (saturating_add_u64 s.x0 s.x1) := by
  change some (if decide (s.x0 ≤ s.x0 + s.x1) then s.x0 + s.x1 else ~~~(0 : UInt64)) = _
  by_cases overflow : s.x0 + s.x1 < s.x0
  · have borrow := UInt64.not_le.mpr overflow
    simp [saturating_add_u64, overflow, borrow]
    decide
  · have carry := UInt64.not_lt.mp overflow
    simp [saturating_add_u64, overflow, carry]

theorem changed_instruction_refuted :
    execute [addX5X0X1, retX30] ⟨0, 0, 0, 0, false⟩ ≠ some (inc 0) := by
  decide

end VesperProofs.AArch64
