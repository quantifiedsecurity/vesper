namespace VesperProofs.Calls
open Vesper

-- PC and LR are word offsets from the linked entry. The stack is a list
-- of aligned, disjoint, writable 16-byte frames. FP denotes a frame depth.
-- We assume sufficient stack and model only the live condition flag.
structure CPU where
  pc : Nat
  x0 : UInt64
  x1 : UInt64
  fp : Nat
  lr : Nat
  frames : List (Nat × Nat)
  zero : Bool

def pushFpLr : UInt32 := 0xa9bf7bfd
def setFp : UInt32 := 0x910003fd
def cmpX0Zero : UInt32 := 0xf100001f
def bEqFive : UInt32 := 0x540000a0
def subX0One : UInt32 := 0xd1000400
def addX1One : UInt32 := 0x91000421
def blBackSix : UInt32 := 0x97fffffa
def bTwo : UInt32 := 0x14000002
def movX0X1 : UInt32 := 0xaa0103e0
def popFpLr : UInt32 := 0xa8c17bfd
def retLr : UInt32 := 0xd65f03c0

def step (code : List UInt32) (s : CPU) : Option CPU := do
  let op ← code[s.pc]?
  let next := {s with pc := s.pc + 1}
  if op == pushFpLr then return {next with frames := (s.fp, s.lr) :: s.frames}
  if op == setFp then return {next with fp := s.frames.length}
  if op == cmpX0Zero then return {next with zero := s.x0 == 0}
  if op == bEqFive then return {s with pc := if s.zero then s.pc + 5 else s.pc + 1}
  if op == subX0One then return {next with x0 := s.x0 - 1}
  if op == addX1One then return {next with x1 := s.x1 + 1}
  if op == blBackSix then
    guard (s.pc ≥ 6)
    return {s with pc := s.pc - 6, lr := next.pc}
  if op == bTwo then return {s with pc := s.pc + 2}
  if op == movX0X1 then return {next with x0 := s.x1}
  if op == popFpLr then
    let (fp, lr) :: rest := s.frames | none
    return {next with fp, lr, frames := rest}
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

def start (n a : UInt64) (fp lr : Nat) (frames : List (Nat × Nat)) (z : Bool) : CPU :=
  ⟨0, n, a, fp, lr, frames, z⟩

def finish (value : UInt64) (fp lr : Nat) (frames : List (Nat × Nat)) : CPU :=
  ⟨lr, value, value, fp, lr, frames, true⟩

def prologueSteps : Nat := 3
def callTail : Nat := 4
def baseSteps : Nat := prologueSteps + 4
def callSteps : Nat := prologueSteps + callTail
def returnSteps : Nat := 3
def steps (n : UInt64) : Nat := baseSteps + (callSteps + returnSteps) * n.toNat

def compared (n a : UInt64) (fp lr : Nat) (frames : List (Nat × Nat)) (z : Bool) : CPU :=
  ⟨prologueSteps, n, a, frames.length + 1, lr, (fp, lr) :: frames, z⟩

theorem prologue (n a : UInt64) (fp lr : Nat) (frames : List (Nat × Nat)) (z : Bool) :
    run advance_code prologueSteps (start n a fp lr frames z) =
      some (compared n a fp lr frames (n == 0)) := by rfl

theorem advance_refines (n a : UInt64) (fp lr : Nat) (frames : List (Nat × Nat)) (z : Bool) :
    run advance_code (steps n) (start n a fp lr frames z) =
      some (finish (advance n a) fp lr frames) := by
  induction n, a using advance.induct generalizing fp lr frames z with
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
        unfold steps baseSteps callSteps prologueSteps callTail returnSteps
        omega
      rw [count, sequence, sequence, sequence, prologue, show (n == 0) = false by simp [h]]
      let saved := (fp, lr) :: frames
      have call :
          run advance_code callTail (compared n a fp lr frames false) =
            some (start (n - 1) (a + 1) saved.length callSteps saved false) := by rfl
      simp only [Option.bind_some, call, ih]
      rfl

-- Substituting a forward branch for BL skips the recursive visit.
def callOffset : Nat := callSteps - 1
theorem skipped_call_refuted :
    run (advance_code.set callOffset bTwo) (steps 1) (start 1 41 0 100 [] false) ≠
      some (finish 42 0 100 []) := by
  intro bad
  cases bad

end VesperProofs.Calls
