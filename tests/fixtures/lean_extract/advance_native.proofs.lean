namespace VesperProofs.Calls
open Vesper

-- PC and LR are word offsets from the linked entry. The stack is a list of
-- aligned, disjoint, writable frames; each holds the saved link register in
-- its one live slot, so a frame is the value of X30 at entry. We assume
-- sufficient stack and model only the live condition flag. The frame size is
-- not observable here, so `sub sp` and `add sp` push and pop one slot.
structure CPU where
  pc : Nat
  x0 : UInt64
  x1 : UInt64
  lr : Nat
  frames : List Nat
  zero : Bool

def allocFrame : UInt32 := 0xd10243ff
def saveLr : UInt32 := 0xf90003fe
def cmpX0Zero : UInt32 := 0xf100001f
def bNeFive : UInt32 := 0x540000a1
def subX0One : UInt32 := 0xd1000400
def addX1One : UInt32 := 0x91000421
def blBackTen : UInt32 := 0x97fffff6
def bTwo : UInt32 := 0x14000002
def movX0X1 : UInt32 := 0xaa0103e0
def restoreLr : UInt32 := 0xf94003fe
def freeFrame : UInt32 := 0x910243ff
def retLr : UInt32 := 0xd65f03c0

-- Word displacements the encodings above carry: the conditional branch over
-- the base case, the backward BL to the entry, and the substituted forward B.
def skipBase : Nat := 5
def callDisplacement : Nat := 10
def forwardSkip : Nat := 2

def step (code : List UInt32) (s : CPU) : Option CPU := do
  let op ← code[s.pc]?
  let next := {s with pc := s.pc + 1}
  if op == allocFrame then return {next with frames := 0 :: s.frames}
  if op == saveLr then
    let _ :: rest := s.frames | none
    return {next with frames := s.lr :: rest}
  if op == cmpX0Zero then return {next with zero := s.x0 == 0}
  if op == bNeFive then return {s with pc := if s.zero then s.pc + 1 else s.pc + skipBase}
  if op == subX0One then return {next with x0 := s.x0 - 1}
  if op == addX1One then return {next with x1 := s.x1 + 1}
  if op == blBackTen then
    guard (s.pc ≥ callDisplacement)
    return {s with pc := s.pc - callDisplacement, lr := next.pc}
  if op == bTwo then return {s with pc := s.pc + forwardSkip}
  if op == movX0X1 then return {next with x0 := s.x1}
  if op == restoreLr then
    let top :: _ := s.frames | none
    return {next with lr := top}
  if op == freeFrame then
    let _ :: rest := s.frames | none
    return {next with frames := rest}
  if op == retLr then return {s with pc := s.lr}
  none

noncomputable def run (code : List UInt32) : Nat → CPU → Option CPU
  | 0, s => some s
  | k + 1, s => (step code s).bind (run code k)

theorem sequence (code : List UInt32) (a b : Nat) (s : CPU) :
    run code (a + b) s = (run code a s).bind (run code b) := by
  induction a generalizing s with
  | zero => simp [run]
  | succ a ih =>
    rw [Nat.succ_add, run, run]
    cases step code s <;> simp [ih]

def start (n a : UInt64) (lr : Nat) (frames : List Nat) (z : Bool) : CPU :=
  ⟨0, n, a, lr, frames, z⟩

def finish (value : UInt64) (lr : Nat) (frames : List Nat) : CPU :=
  ⟨lr, value, value, lr, frames, true⟩

-- The word after the recursive BL, where the callee returns to.
def returnPc : Nat := callDisplacement + 1
def prologueSteps : Nat := 3
def callTail : Nat := 4
-- Not taken branch, move, restore, free and return.
def baseTail : Nat := 5
def baseSteps : Nat := prologueSteps + baseTail
def callSteps : Nat := prologueSteps + callTail
def returnSteps : Nat := 3
def steps (n : UInt64) : Nat := baseSteps + (callSteps + returnSteps) * n.toNat

def compared (n a : UInt64) (lr : Nat) (frames : List Nat) (z : Bool) : CPU :=
  ⟨prologueSteps, n, a, lr, lr :: frames, z⟩

theorem prologue (n a : UInt64) (lr : Nat) (frames : List Nat) (z : Bool) :
    run advance_code prologueSteps (start n a lr frames z) =
      some (compared n a lr frames (n == 0)) := by rfl

theorem advance_refines (n a : UInt64) (lr : Nat) (frames : List Nat) (z : Bool) :
    run advance_code (steps n) (start n a lr frames z) =
      some (finish (advance n a) lr frames) := by
  induction n, a using advance.induct generalizing lr frames z with
  | case1 n a ih =>
    rw [advance]
    by_cases h : n = 0
    · subst n
      simp
      rfl
    · simp [h] at ih ⊢
      have pred : (n - 1).toNat + 1 = n.toNat := by
        rw [UInt64.toNat_sub_of_le]
        all_goals simp [← UInt64.toNat_inj, UInt64.le_iff_toNat_le] at * <;> omega
      have count : steps n = prologueSteps + callTail + steps (n - 1) + returnSteps := by
        unfold steps baseSteps baseTail callSteps prologueSteps callTail returnSteps
        omega
      rw [count, sequence, sequence, sequence, prologue, show (n == 0) = false by simp [h]]
      have call :
          run advance_code callTail (compared n a lr frames false) =
            some (start (n - 1) (a + 1) returnPc (lr :: frames) false) := by
        rfl
      simp only [Option.bind_some, call, ih]
      rfl

-- Substituting a forward branch for BL skips the recursive visit.
def callOffset : Nat := callDisplacement
theorem skipped_call_refuted :
    run (advance_code.set callOffset bTwo) (steps 1) (start 1 41 100 [] false) ≠
      some (finish 42 100 []) := by
  intro bad
  cases bad

end VesperProofs.Calls
