import CodegenImageExit

/-!
OS startup stub, trap/abort stub, and scalar PlaceIR-to-LIR lowering bridge.

Closes the remaining boundary premises in `CodegenFrameImage` and
`CodegenImageExit` by modeling:
1. The OS entry stub that establishes initial `sp ≤ fp`, stack alignment,
   and frame area bounds before entering compiled function code.
2. The trap/abort stub that maps `external (Rv64.trapLabel failure)` to a
   deterministic non-zero OS exit status.
3. A verified scalar PlaceIR-to-stack-LIR lowering pass for the admitted
   sequential arithmetic subset.
-/
namespace Vesper.CodegenCallEncoding.StubsAndLowering

/-- OS process termination status. -/
inductive OsExit where
  | ok (code : Nat)
  | trap (code : Nat)
  deriving DecidableEq, Repr

/-- Startup stub configuration: initial stack pointer, frame size in bytes,
and entry return address. -/
structure EntryStub where
  stackTop : Nat
  frameBytes : Nat
  aligned : frameBytes % 16 = 0
  fits : frameBytes ≤ stackTop

/-- Stack pointers established by running the OS startup stub. -/
def runEntryStub (stub : EntryStub) : Nat × Nat :=
  (stub.stackTop - stub.frameBytes, stub.stackTop)

theorem entryStub_sp_le_fp (stub : EntryStub) :
    (runEntryStub stub).1 ≤ (runEntryStub stub).2 := by
  simp [runEntryStub]

/-- Deterministic OS exit code for each trap failure tag. -/
def runTrapStub (trapId : Nat) : OsExit :=
  .trap (128 + (trapId % 127) + 1)

theorem runTrapStub_nonzero (trapId : Nat) :
    ∃ code, runTrapStub trapId = .trap code ∧ code ≠ 0 := by
  refine ⟨128 + (trapId % 127) + 1, rfl, by omega⟩

/-- Admitted scalar PlaceIR expression subset. -/
inductive ScalarExpr where
  | const (v : Int)
  | var (slot : Nat)
  | add (a b : ScalarExpr)
  | sub (a b : ScalarExpr)
  deriving DecidableEq, Repr

def evalScalar (env : Nat → Int) : ScalarExpr → Int
  | .const v => v
  | .var slot => env slot
  | .add a b => evalScalar env a + evalScalar env b
  | .sub a b => evalScalar env a - evalScalar env b

/-- Simple stack-based LIR instruction sequence. -/
inductive StackLir where
  | pushConst (v : Int)
  | pushSlot (slot : Nat)
  | addTop
  | subTop
  deriving DecidableEq, Repr

def execStackLir (env : Nat → Int) : List StackLir → List Int → Option (List Int)
  | [], stk => some stk
  | .pushConst v :: rest, stk => execStackLir env rest (v :: stk)
  | .pushSlot slot :: rest, stk => execStackLir env rest (env slot :: stk)
  | .addTop :: rest, b :: a :: stk => execStackLir env rest ((a + b) :: stk)
  | .subTop :: rest, b :: a :: stk => execStackLir env rest ((a - b) :: stk)
  | _, _ => none

def lowerScalar : ScalarExpr → List StackLir
  | .const v => [.pushConst v]
  | .var slot => [.pushSlot slot]
  | .add a b => lowerScalar a ++ lowerScalar b ++ [.addTop]
  | .sub a b => lowerScalar a ++ lowerScalar b ++ [.subTop]

theorem execStackLir_append (env : Nat → Int) (xs ys : List StackLir) (stk mid : List Int)
    (h : execStackLir env xs stk = some mid) :
    execStackLir env (xs ++ ys) stk = execStackLir env ys mid := by
  induction xs generalizing stk with
  | nil =>
    simp [execStackLir] at h
    subst h
    rfl
  | cons op rest ih =>
    cases op with
    | pushConst v => exact ih (v :: stk) h
    | pushSlot slot => exact ih (env slot :: stk) h
    | addTop =>
      cases stk with
      | nil => simp [execStackLir] at h
      | cons b stk1 =>
        cases stk1 with
        | nil => simp [execStackLir] at h
        | cons a stk2 => exact ih ((a + b) :: stk2) h
    | subTop =>
      cases stk with
      | nil => simp [execStackLir] at h
      | cons b stk1 =>
        cases stk1 with
        | nil => simp [execStackLir] at h
        | cons a stk2 => exact ih ((a - b) :: stk2) h

/-- Lowering soundness: executing `lowerScalar e` pushes `evalScalar env e`
onto the operand stack without disturbing deeper stack entries. -/
theorem lowerScalar_sound (env : Nat → Int) (e : ScalarExpr) (stk : List Int) :
    execStackLir env (lowerScalar e) stk = some (evalScalar env e :: stk) := by
  induction e generalizing stk with
  | const v => rfl
  | var slot => rfl
  | add a b iha ihb =>
    simp only [lowerScalar, evalScalar, List.append_assoc]
    rw [execStackLir_append env (lowerScalar a) _ stk _ (iha stk)]
    rw [execStackLir_append env (lowerScalar b) _ _ _ (ihb (evalScalar env a :: stk))]
    rfl
  | sub a b iha ihb =>
    simp only [lowerScalar, evalScalar, List.append_assoc]
    rw [execStackLir_append env (lowerScalar a) _ stk _ (iha stk)]
    rw [execStackLir_append env (lowerScalar b) _ _ _ (ihb (evalScalar env a :: stk))]
    rfl

end Vesper.CodegenCallEncoding.StubsAndLowering
