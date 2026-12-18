namespace VesperProofs.Memory
open Vesper VesperProofs.AArch64

-- One valid, aligned, exclusively borrowed word at the incoming X0.
-- Other registers and NZCV bits do not affect these instruction forms.
structure CPU where
  x0 : UInt64
  x1 : UInt64
  x2 : UInt64
  x3 : UInt64
  x4 : UInt64
  x5 : UInt64
  x7 : UInt64
  zero : Bool
  cell : UInt64

def ldrX2 : UInt32 := 0xf9400002
def addX1X2X1 : UInt32 := 0x8b010041
def movX0X2 : UInt32 := 0xaa0203e0
def bNeFour : UInt32 := 0x54000081
def bEqFour : UInt32 := 0x54000080
def ldrX0 : UInt32 := 0xf9400000
def ldrX3 : UInt32 := 0xf9400003
def ldrX4 : UInt32 := 0xf9400004
def ldrX5 : UInt32 := 0xf9400005
def strX1 : UInt32 := 0xf9000001
def strX7 : UInt32 := 0xf9000007
def movX0X3 : UInt32 := 0xaa0303e0
def movX0X4 : UInt32 := 0xaa0403e0
def movX0X5 : UInt32 := 0xaa0503e0
def addX7X4X1 : UInt32 := 0x8b010087
def cmpX1Zero : UInt32 := 0xf100003f
def bNeThree : UInt32 := 0x54000061
def bEqSix : UInt32 := 0x540000c0
def bNeSix : UInt32 := 0x540000c1
def bFive : UInt32 := 0x14000005
def bTwo : UInt32 := 0x14000002

inductive Op where
  | cmpX1Zero | bNeThree | bEqSix | bNeSix | bFive | bTwo | movX0X3 | movX0X4 | movX0X5 | addX7X4X1 | ldrX0 | ldrX3 | ldrX4 | ldrX5 | strX1 | strX7
  | ldrX2 | movX0X2 | addX1X2X1 | bNeFour | bEqFour
  | ret | unsupported
  deriving DecidableEq

def decode (op : UInt32) : Op :=
  if op == retX30 then .ret
  else if op == cmpX1Zero then .cmpX1Zero
  else if op == bNeThree then .bNeThree
  else if op == bEqSix then .bEqSix
  else if op == bNeSix then .bNeSix
  else if op == bFive then .bFive
  else if op == bTwo then .bTwo
  else if op == movX0X3 then .movX0X3
  else if op == movX0X4 then .movX0X4
  else if op == movX0X5 then .movX0X5
  else if op == addX7X4X1 then .addX7X4X1
  else if op == ldrX2 then .ldrX2
  else if op == movX0X2 then .movX0X2
  else if op == addX1X2X1 then .addX1X2X1
  else if op == bNeFour then .bNeFour
  else if op == bEqFour then .bEqFour
  else if op == ldrX0 then .ldrX0
  else if op == ldrX3 then .ldrX3
  else if op == ldrX4 then .ldrX4
  else if op == ldrX5 then .ldrX5
  else if op == strX1 then .strX1
  else if op == strX7 then .strX7
  else .unsupported

-- Immediates count words from the branch itself. These forms only jump
-- forward, so the symbol length bounds the number of steps.
noncomputable def step (base : UInt64) :
    Nat → List Op → CPU → Option (UInt64 × UInt64)
  | 0, _, _ | _, [], _ => none
  | fuel + 1, op :: rest, s =>
    match op with
    | .unsupported => none
    -- RET ends the executed path. An untaken arm may follow in the symbol.
    | .ret => some (s.x0, s.cell)
    | .ldrX2 => if s.x0 != base then none else step base fuel rest {s with x2 := s.cell}
    | .movX0X2 => step base fuel rest {s with x0 := s.x2}
    | .addX1X2X1 => step base fuel rest {s with x1 := s.x2 + s.x1}
    | .bNeFour => step base fuel (if s.zero then rest else rest.drop (4 - 1)) s
    | .bEqFour => step base fuel (if s.zero then rest.drop (4 - 1) else rest) s
    | .cmpX1Zero => step base fuel rest {s with zero := s.x1 == 0}
    | .bNeThree => step base fuel (if s.zero then rest else rest.drop (3 - 1)) s
    | .bEqSix => step base fuel (if s.zero then rest.drop (6 - 1) else rest) s
    | .bNeSix => step base fuel (if s.zero then rest else rest.drop (6 - 1)) s
    | .bFive => step base fuel (rest.drop (5 - 1)) s
    | .bTwo => step base fuel (rest.drop (2 - 1)) s
    | .movX0X3 => step base fuel rest {s with x0 := s.x3}
    | .movX0X4 => step base fuel rest {s with x0 := s.x4}
    | .movX0X5 => step base fuel rest {s with x0 := s.x5}
    | .addX7X4X1 => step base fuel rest {s with x7 := s.x4 + s.x1}
    | .ldrX0 => if s.x0 != base then none else step base fuel rest {s with x0 := s.cell}
    | .ldrX3 => if s.x0 != base then none else step base fuel rest {s with x3 := s.cell}
    | .ldrX4 => if s.x0 != base then none else step base fuel rest {s with x4 := s.cell}
    | .ldrX5 => if s.x0 != base then none else step base fuel rest {s with x5 := s.cell}
    | .strX1 => if s.x0 != base then none else step base fuel rest {s with cell := s.x1}
    | .strX7 => if s.x0 != base then none else step base fuel rest {s with cell := s.x7}

noncomputable def observe (code : List UInt32) (s : CPU) :=
  step s.x0 code.length (code.map decode) s

theorem replace_refines (s : CPU) :
    observe replace_code s = some (Vesper.replace s.cell s.x1) := by
  have decoded : replace_code.map decode =
      [.ldrX2, .strX1, .strX1, .movX0X2, .ret] ∨
      replace_code.map decode =
      [.ldrX3, .strX1, .strX1, .movX0X3, .ret] := by decide
  unfold observe
  rcases decoded with hcode | hcode <;> rw [hcode, replace_code]
  all_goals simp [step] <;> rfl

theorem add_if_refines (s : CPU) :
    observe add_if_code s = some (Vesper.add_if s.cell s.x1) := by
  have decoded : add_if_code.map decode =
      [.ldrX2, .cmpX1Zero, .bEqSix, .addX1X2X1, .strX1, .strX1, .movX0X2, .ret, .movX0X2, .ret] ∨
      add_if_code.map decode =
      [.ldrX4, .cmpX1Zero, .bNeThree, .movX0X4, .bFive, .addX7X4X1, .strX7, .strX7, .movX0X4, .ret] := by decide
  unfold observe
  rcases decoded with hcode | hcode <;> rw [hcode, add_if_code]
  all_goals by_cases h : s.x1 = 0 <;> simp [step, Vesper.add_if, h] <;> rfl

theorem guarded_refines (s : CPU) :
    observe guarded_code s = some (Vesper.guarded s.cell s.x1) := by
  have decoded : guarded_code.map decode =
      [.cmpX1Zero, .bNeFour, .ldrX2, .movX0X2, .ret, .ldrX2, .strX1, .strX1, .movX0X2, .ret] ∨
      guarded_code.map decode =
      [.cmpX1Zero, .bEqSix, .ldrX5, .strX1, .strX1, .movX0X5, .bTwo, .ldrX0, .ret] := by decide
  unfold observe
  rcases decoded with hcode | hcode <;> rw [hcode, guarded_code]
  all_goals by_cases h : s.x1 = 0 <;> simp [step, Vesper.guarded, Vesper.replace, h] <;> rfl

def witness : CPU := ⟨0, 0, 0, 0, 0, 0, 0, false, 42⟩

theorem lost_store_refuted :
    observe (replace_code.filter (· != strX1)) witness ≠
      some (Vesper.replace witness.cell witness.x1) := by decide

theorem wrong_guard_refuted :
    observe (guarded_code.map (fun op => if op == bNeFour then bEqFour else if op == bEqSix then bNeSix else op)) witness ≠
      some (guarded witness.cell witness.x1) := by decide

end VesperProofs.Memory
