namespace VesperProofs.AArch64
open Vesper

-- AAPCS64 scalar inputs and result, plus the scratch registers and flag
-- used by these leaf functions. The test supplies both code lists from ELF.
structure Registers where
  x0 : UInt64
  x1 : UInt64
  x2 : UInt64
  zero : Bool
  x5 : UInt64
  x6 : UInt64
  carry : Bool

-- Decode only these register forms. RET X30 must end the symbol.
def retX30 : UInt32 := 0xd65f03c0
def addX0X0One : UInt32 := 0x91000400
def addX1X0X1 : UInt32 := 0x8b010001
def cmpX1X0 : UInt32 := 0xeb00003f
def csetX0Lo : UInt32 := 0x9a9f27e0
def movnX2Zero : UInt32 := 0x92800002
def cmpX0Xzr : UInt32 := 0xeb1f001f
def cselX0X2X1Ne : UInt32 := 0x9a811040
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
    else if op == addX1X0X1 then execute rest {s with x1 := s.x0 + s.x1}
    else if op == cmpX1X0 then execute rest {s with carry := decide (s.x0 ≤ s.x1), zero := s.x1 == s.x0}
    else if op == csetX0Lo then execute rest {s with x0 := if s.carry then 0 else 1}
    else if op == movnX2Zero then execute rest {s with x2 := ~~~(0 : UInt64)}
    else if op == cmpX0Xzr then execute rest {s with zero := s.x0 == 0, carry := true}
    else if op == cselX0X2X1Ne then execute rest {s with x0 := if s.zero then s.x1 else s.x2}
    else if op == addX5X0X1 then execute rest {s with x5 := s.x0 + s.x1}
    else if op == movnX6Zero then execute rest {s with x6 := ~~~(0 : UInt64)}
    else if op == cmpX5X0 then execute rest {s with carry := decide (s.x0 ≤ s.x5)}
    else if op == cselX0X6X5Lo then execute rest {s with x0 := if s.carry then s.x5 else s.x6}
    else none

theorem increment_refines (s : Registers) : execute inc_code s = some (inc s.x0) := by
  rfl

theorem saturating_add_refines (s : Registers) :
    execute saturating_add_u64_code s = some (saturating_add_u64 s.x0 s.x1) := by
  have shape : saturating_add_u64_code =
      [addX1X0X1, cmpX1X0, csetX0Lo, movnX2Zero, cmpX0Xzr, cselX0X2X1Ne, retX30] ∨
      saturating_add_u64_code = [addX5X0X1, movnX6Zero, cmpX5X0, cselX0X6X5Lo, retX30] := by
    decide
  rcases shape with h | h <;> rw [h]
  · change some (if (if decide (s.x0 ≤ s.x0 + s.x1) then (0 : UInt64) else 1) == 0
        then s.x0 + s.x1 else ~~~(0 : UInt64)) = _
    by_cases overflow : s.x0 + s.x1 < s.x0
    · simp [saturating_add_u64, overflow, UInt64.not_le.mpr overflow]
      decide
    · simp [saturating_add_u64, overflow, UInt64.not_lt.mp overflow]
  · change some (if decide (s.x0 ≤ s.x0 + s.x1) then s.x0 + s.x1 else ~~~(0 : UInt64)) = _
    by_cases overflow : s.x0 + s.x1 < s.x0
    · simp [saturating_add_u64, overflow, UInt64.not_le.mpr overflow]
      decide
    · simp [saturating_add_u64, overflow, UInt64.not_lt.mp overflow]

theorem changed_instruction_refuted :
    execute (inc_code.map (fun op => if op == addX0X0One then addX1X0X1 else op))
      ⟨0, 0, 0, false, 0, 0, false⟩ ≠ some (inc 0) := by
  decide

end VesperProofs.AArch64
