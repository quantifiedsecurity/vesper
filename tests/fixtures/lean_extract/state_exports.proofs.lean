namespace VesperProofs.Memory
open Vesper VesperProofs.AArch64

-- One valid, aligned, exclusively borrowed word at the incoming X0.
-- Other registers and NZCV bits do not affect these instruction forms.
structure CPU where
  x0 : UInt64
  x1 : UInt64
  x2 : UInt64
  zero : Bool
  cell : UInt64

def ldrX2 : UInt32 := 0xf9400002
def strX1 : UInt32 := 0xf9000001
def movX0X2 : UInt32 := 0xaa0203e0
def addX1X2X1 : UInt32 := 0x8b010041
def cmpX1Zero : UInt32 := 0xf100003f
def bNeFour : UInt32 := 0x54000081
def bEqFour : UInt32 := 0x54000080
def bEqSix : UInt32 := 0x540000c0

inductive Op where
  | cmpX1Zero | bNeFour | bEqFour | bEqSix | movX0X2 | addX1X2X1 | ldrX2 | strX1
  | ret | unsupported

def decode (op : UInt32) : Op :=
  if op == retX30 then .ret
  else if op == cmpX1Zero then .cmpX1Zero
  else if op == bNeFour then .bNeFour
  else if op == bEqFour then .bEqFour
  else if op == bEqSix then .bEqSix
  else if op == movX0X2 then .movX0X2
  else if op == addX1X2X1 then .addX1X2X1
  else if op == ldrX2 then .ldrX2
  else if op == strX1 then .strX1
  else .unsupported

-- Immediates count words from the branch itself. These forms only jump
-- forward, so the symbol length bounds the number of steps. A RET leaves
-- the function wherever it stands: only the instructions a path reaches
-- are executed, and the code after a RET is reachable only by a branch.
noncomputable def step (base : UInt64) :
    Nat → List Op → CPU → Option (UInt64 × UInt64)
  | 0, _, _ | _, [], _ => none
  | fuel + 1, op :: rest, s =>
    match op with
    | .unsupported => none
    | .ret => some (s.x0, s.cell)
    | .cmpX1Zero => step base fuel rest {s with zero := s.x1 == 0}
    | .bNeFour => step base fuel (if s.zero then rest else rest.drop (4 - 1)) s
    | .bEqFour => step base fuel (if s.zero then rest.drop (4 - 1) else rest) s
    | .bEqSix => step base fuel (if s.zero then rest.drop (6 - 1) else rest) s
    | .movX0X2 => step base fuel rest {s with x0 := s.x2}
    | .addX1X2X1 => step base fuel rest {s with x1 := s.x2 + s.x1}
    | .ldrX2 => if s.x0 != base then none else step base fuel rest {s with x2 := s.cell}
    | .strX1 => if s.x0 != base then none else step base fuel rest {s with cell := s.x1}

noncomputable def observe (code : List UInt32) (s : CPU) :=
  step s.x0 code.length (code.map decode) s

theorem replace_refines (s : CPU) :
    observe replace_code s = some (Vesper.replace s.cell s.x1) := by
  have decoded : replace_code.map decode =
      [.ldrX2, .strX1, .strX1, .movX0X2, .ret] := by rfl
  unfold observe
  rw [decoded, replace_code]
  simp [step] <;> rfl

theorem add_if_refines (s : CPU) :
    observe add_if_code s = some (Vesper.add_if s.cell s.x1) := by
  have decoded : add_if_code.map decode =
      [.ldrX2, .cmpX1Zero, .bEqSix, .addX1X2X1, .strX1, .strX1, .movX0X2, .ret, .movX0X2, .ret] := by rfl
  unfold observe
  rw [decoded, add_if_code]
  by_cases h : s.x1 = 0 <;> simp [step, Vesper.add_if, h] <;> rfl

theorem guarded_refines (s : CPU) :
    observe guarded_code s = some (Vesper.guarded s.cell s.x1) := by
  have decoded : guarded_code.map decode =
      [.cmpX1Zero, .bNeFour, .ldrX2, .movX0X2, .ret, .ldrX2, .strX1, .strX1, .movX0X2, .ret] := by rfl
  unfold observe
  rw [decoded, guarded_code]
  by_cases h : s.x1 = 0 <;> simp [step, Vesper.guarded, Vesper.replace, h] <;> rfl

def witness : CPU := ⟨0, 0, 0, false, 42⟩

theorem lost_store_refuted :
    observe (replace_code.filter (· != strX1)) witness ≠
      some (Vesper.replace witness.cell witness.x1) := by decide

theorem wrong_guard_refuted :
    observe (guarded_code.map (fun op => if op == bNeFour then bEqFour else op)) witness ≠
      some (guarded witness.cell witness.x1) := by decide

end VesperProofs.Memory
