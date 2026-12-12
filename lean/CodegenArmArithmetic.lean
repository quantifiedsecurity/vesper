import CodegenFailureEdges

/-!
# AArch64 checked 64-bit addition and subtraction

Execute the complete compacted row from an accepted body. The live
registers are X0 and X1 and the live flags are C and V. Arithmetic uses
AddWithCarry for both ADDS and SUBS. The overflow test is a decoded
conditional branch on the freshly computed flags. Address arithmetic
uses the same mathematical stack and PC model as the frame projection.
-/
namespace Vesper.CodegenCallEncoding.ArmArithmetic
open Vesper.VerifiedCodegen Vesper.CodegenCallEncoding.FrameBytes
open Vesper.CodegenCallEncoding.FrameImage
open Vesper.CodegenFlowValidation.CallSummaries
open Vesper.CodegenFailScope.ScopedVariants (validateFrames)

def kind (signed : Bool) : Kind := if signed then .i64 else .u64
def operation (sub : Bool) : ArithOp := if sub then .sub else .add
def row (sub signed : Bool) (d a b : Nat) : Lir := .arith (operation sub) (kind signed) d a b
def value (sub : Bool) (x y : Int) : Int := if sub then x - y else x + y

def slotBytes : Nat := 8
def instructionBytes : Nat := 4
private def stride : Int := instructionBytes
@[match_pattern] private abbrev stackRegister := A64.sp

structure State where
  stack : Stack
  x0 : Int
  x1 : Int
  carry : Bool
  overflow : Bool

def State.load (s : State) (n : Nat) : Int := s.stack.mem (s.stack.sp + (n * slotBytes : Nat))

def State.store (s : State) (n : Nat) : State :=
  {s with stack := s.stack.store (s.stack.sp + (n * slotBytes : Nat)) s.x0}

/-- SUBS adds the bitwise complement and a carry-in. Carry indicates
no borrow on subtraction. Signed overflow compares the sign-extended
truncated result with the exact signed sum. -/
def State.alu (s : State) (sub : Bool) : State :=
  let right := if sub then W - 1 - s.x1 else s.x1
  let cin : Int := if sub then 1 else 0
  let total := s.x0 + right + cin
  let result := enc total
  { s with
    x0 := result
    carry := decide (W ≤ total)
    overflow := decide (toS result ≠ toS s.x0 + toS right + cin) }

def State.test (s : State) (cc : Nat) : Bool :=
  if cc = A64.VS then s.overflow
  else if cc = A64.HS then s.carry
  else if cc = A64.LO then !s.carry
  else false

def condition (sub signed : Bool) : Nat :=
  if signed then A64.VS else if sub then A64.LO else A64.HS

theorem flags (s : State) (sub signed : Bool) (x y : Int)
    (hx : InRange (kind signed) x) (hy : InRange (kind signed) y)
    (left : s.x0 = enc x) (right : s.x1 = enc y) :
    (s.alu sub).x0 = enc (value sub x y) ∧
    (s.alu sub).test (condition sub signed) = !fits (kind signed) (value sub x y) := by
  cases signed <;> cases sub
  all_goals
    simp [State.alu, State.test, left, right, condition, kind, value, fits, InRange, Kind.lo, Kind.hi,
      A64.VS, A64.HS, A64.LO, W, H, enc, toS] at *
    try apply And.intro (by omega)
    apply Bool.eq_iff_iff.mpr
    simp
    first | omega | (split <;> omega)

private theorem read_arm_word {word : Nat} (fits : word < 2 ^ 32) (tail : List Nat) :
    Rv64.Sem.readWordLE (A64.bytes word ++ tail) = some word := by
  have hi : word / 2 ^ 24 < 256 := by omega
  simp only [A64.bytes, List.cons_append, List.nil_append, Rv64.Sem.readWordLE,
    Nat.mod_lt _ (by decide : 0 < 256), hi, and_self, ite_true, Option.some.injEq]
  change word % 256 + 256 * (word / 256 % 256) + 65536 * (word / 65536 % 256) +
    16777216 * (word / 16777216) = word
  omega

def decode : Nat → List Nat → Option (List A64.Inst)
  | 0, bytes => if bytes.isEmpty then some [] else none
  | n + 1, bytes => do
    let instr ← A64.decode (← Rv64.Sem.readWordLE bytes)
    return instr :: (← decode n (bytes.drop instructionBytes))

private theorem decoded (code : List A64.Inst)
    (valid : ∀ i ∈ code, A64.encode i < 2 ^ 32 ∧ A64.decode (A64.encode i) = some i) :
    let bytes := code.flatMap (fun i => A64.bytes (A64.encode i))
    decode (bytes.length / instructionBytes) bytes = some code := by
  induction code with
  | nil => rfl
  | cons i rest ih =>
    have head := valid i (by simp)
    have tail := ih (fun j h => valid j (by simp [h]))
    let more := rest.flatMap (fun i => A64.bytes (A64.encode i))
    let first := A64.bytes (A64.encode i)
    have size : first.length = 4 := rfl
    have offset : (first ++ more).length / 4 = more.length / 4 + 1 := by
      rw [List.length_append, size]
      omega
    change decode ((first ++ more).length / 4) (first ++ more) = _
    rw [offset, decode, instructionBytes, show (first ++ more).drop 4 = more from List.drop_left (l₁ := first)]
    simp only [first, read_arm_word head.1, Option.bind_eq_bind, Option.bind_some, head.2]
    change decode (more.length / 4) more = some rest at tail
    rw [tail]
    rfl

/-- Stop a row immediately at a taken branch, before the trailing STR. -/
def run : List A64.Inst → Int → State → Option (Bool × Int × State)
  | [], pc, s => some (false, pc, s)
  | .ldr 0 stackRegister n :: rest, pc, s => run rest (pc + stride) {s with x0 := s.load n}
  | .ldr 1 stackRegister n :: rest, pc, s => run rest (pc + stride) {s with x1 := s.load n}
  | .sreg .adds .lsl 0 0 1 0 :: rest, pc, s => run rest (pc + stride) (s.alu false)
  | .sreg .subs .lsl 0 0 1 0 :: rest, pc, s => run rest (pc + stride) (s.alu true)
  | .bcond cc delta :: rest, pc, s =>
    if s.test cc then some (true, pc + stride * delta, s) else run rest (pc + stride) s
  | .str 0 stackRegister n :: rest, pc, s => run rest (pc + stride) (s.store n)
  | _, _, _ => none

def execute (bytes : List Nat) (pc : Int) (s : State) : Option (Bool × Int × State) :=
  (decode (bytes.length / instructionBytes) bytes).bind fun code => run code pc s

private def ops (sub signed skip : Bool) (d a b : Nat) : List M :=
  let op := if sub then M.subchk (kind signed).sign else M.addchk (kind signed).sign
  let tail := [M.ld .r1 (.slot b), op, .st (.slot d) .r0]
  if skip then tail else .ld .r0 (.slot a) :: tail

private theorem selected (lookup : rows[pc]? = some (row sub signed d a b)) :
    (compactSelectedRows rows)[pc]? = some (ops sub signed (skipLoad rows pc a) d a b) := by
  let prior := rv64CompactedPrior rows pc
  let op := if sub then M.subchk (kind signed).sign else M.addchk (kind signed).sign
  have body : select (row sub signed d a b) =
      [.ld .r0 (.slot a), .ld .r1 (.slot b), op, .st (.slot d) .r0] := by
    cases sub <;> cases signed <;> rfl
  have second : dropsSlotReload prior (.ld .r0 (.slot a)) = true →
      dropsSlotReload prior (.ld .r1 (.slot b)) = false := by
    cases prior with
    | none => simp [dropsSlotReload]
    | some last =>
      cases last <;> try simp [dropsSlotReload]
      rename_i l r
      cases l <;> cases r <;> simp
  rw [compactSelectedRows, compactSelectedRows_lookup lookup, body]
  change some (compactSlotReloadsFrom prior _) = some (ops sub signed
    (dropsSlotReload prior (.ld .r0 (.slot a))) d a b)
  cases h : dropsSlotReload prior (.ld .r0 (.slot a)) with
  | false =>
    simp only [compactSlotReloadsFrom, scanSlotReloads, List.foldr_cons, h, Bool.false_eq_true,
      ite_false]
    cases sub <;> rfl
  | true =>
    simp only [compactSlotReloadsFrom, scanSlotReloads, List.foldr_cons, h, second h, Bool.false_eq_true,
      ite_true, ite_false]
    cases sub <;> rfl

private def aluInst (sub : Bool) : A64.Inst :=
  if sub then .sreg .subs .lsl 0 0 1 0 else .sreg .adds .lsl 0 0 1 0

private def code (sub signed skip : Bool) (d a b : Nat) (delta : Int) : List A64.Inst :=
  let tail := [A64.Inst.ldr 1 A64.sp b, aluInst sub, .bcond (condition sub signed) delta, .str 0 A64.sp d]
  if skip then tail else .ldr 0 A64.sp a :: tail

private def branchPc (site : Int) (skip : Bool) :=
  if skip then site + stride + stride else site + stride + stride + stride

private theorem layout (address : Nat → Int) (site : Int)
    (placed : armRow address site (ops sub signed skip d a b) = some insts) :
    ∃ delta, insts = code sub signed skip d a b delta ∧
      branchPc site skip + 4 * delta = address A64.ovf := by
  let branch := A64.Item.br (.bcond (condition sub signed)) A64.ovf
  let pc := branchPc site skip
  let delta := (address A64.ovf - pc) / 4
  let suffix : Option (List A64.Inst) := (do
      let tail ← (do
        let rest ← (do
          let inst ← armResolved address pc branch
          return [inst, A64.Inst.str 0 A64.sp d])
        return aluInst sub :: rest)
      return A64.Inst.ldr 1 A64.sp b :: tail)
  have splitCode : armRow address site (ops sub signed skip d a b) =
      (if skip then suffix else (do return A64.Inst.ldr 0 A64.sp a :: (← suffix))) := by
    cases skip <;> cases sub <;> cases signed <;> rfl
  rw [splitCode] at placed
  have formula : armResolved address pc branch =
      if (address A64.ovf - pc) % 4 = 0 then some (.bcond (condition sub signed) delta)
      else none := rfl
  unfold suffix at placed
  rw [formula] at placed
  by_cases aligned : (address A64.ovf - pc) % 4 = 0
  · rw [ite_eq_left aligned] at placed
    refine ⟨delta, ?_, ?_⟩
    · cases skip <;> exact (Option.some.inj placed).symm
    · change pc + 4 * delta = _
      unfold delta
      omega
  · rw [ite_eq_right aligned] at placed
    cases skip <;> contradiction

private theorem stepSize (selected : (compactSelectedRows rows)[pc]? =
    some (ops sub signed skip d a b)) (origin : Int) :
    Target.arm.address origin rows (pc + 1) =
      branchPc (Target.arm.address origin rows pc) skip + 4 + 4 := by
  have next : offset a64Words rows (pc + 1) =
      offset a64Words rows pc + ((ops sub signed skip d a b).map a64Words).sum := by
    simp only [offset, List.take_add_one, selected, Option.toList_some, List.flatten_append,
      List.flatten_cons, List.flatten_nil, List.append_nil, List.map_append, List.sum_append,
      Int.natCast_add]
  have width : ((ops sub signed skip d a b).map a64Words).sum = (if skip then 4 else 5) := by
    cases skip <;> cases signed <;> cases sub <;> rfl
  change origin + 4 * offset a64Words rows (pc + 1) =
    branchPc (origin + 4 * offset a64Words rows pc) skip + 4 + 4
  rw [next, width]
  cases skip <;> simp [branchPc, stride, instructionBytes] <;> omega

def loaded (s : State) (a b : Nat) : State := { s with x0 := s.load a, x1 := s.load b }

private theorem executed (s : State) (sub signed skip : Bool) (d a b : Nat)
    (site delta : Int) (cached : skip = true → s.x0 = s.load a) :
    let t := (loaded s a b).alu sub
    run (code sub signed skip d a b delta) site s =
      if t.test (condition sub signed) then
        some (true, branchPc site skip + 4 * delta, t)
      else some (false, branchPc site skip + 4 + 4, t.store d) := by
  cases skip
  · cases sub <;> rfl
  · have eq : loaded s a b = {s with x1 := s.load b} := by
      unfold loaded
      rw [← cached rfl]
    dsimp only
    rw [eq]
    cases sub <;> rfl

/-- Only specified frame slots must correspond. X0 is live on entry
exactly when a preceding retained store would elide its reload. -/
structure Agrees (slots : Nat → Prop) (rows : List Lir) (pc : Nat)
    (source : Store) (s : State) : Prop where
  mem : ∀ n, slots n → s.load n = enc (source (.slot n))
  cache : ∀ n, slots n → skipLoad rows pc n = true → s.x0 = s.load n

private theorem lastOp (lookup : rows[pc]? = some (row sub signed d a b)) :
    rv64CompactedPrior rows (pc + 1) = some (.st (.slot d) .r0) := by
  let op := if sub then M.subchk (kind signed).sign else M.addchk (kind signed).sign
  let head := [M.ld .r0 (.slot a), .ld .r1 (.slot b), op]
  have body : select (row sub signed d a b) = head ++ [.st (.slot d) .r0] := by
    cases sub <;> cases signed <;> rfl
  have last (previous : Option M) :
      (scanSlotReloads previous [.st (.slot d) .r0]).1 = some (.st (.slot d) .r0) := by
    cases previous with
    | none => rfl
    | some op => cases op <;> first | rfl | rename_i loc _; cases loc <;> rfl
  simp only [rv64CompactedPrior, List.take_add_one, lookup, Option.toList_some,
    List.flatMap_append, List.flatMap_cons, List.flatMap_nil, List.append_nil, body, scanSlotReloads_append]
  exact last _

private theorem store_agrees {t : State}
    (lookup : rows[pc]? = some (row sub signed d a b))
    (agree : Agrees slots rows pc source s)
    (same : t.stack = s.stack) (result : t.x0 = enc v) :
    Agrees slots rows (pc + 1) (upd source (.slot d) v) (t.store d) := by
  constructor
  · intro n ok
    by_cases eq : n = d
    · subst n
      simp [State.load, State.store, Stack.store, result, upd]
    · have neq : s.stack.sp + (n * slotBytes : Nat) ≠ s.stack.sp + (d * slotBytes : Nat) := by unfold slotBytes; omega
      simp only [State.load, State.store, Stack.store, ite_eq_right neq, same]
      simpa [upd, eq, State.load] using agree.mem n ok
  · intro n _ skip
    simp [skipLoad, lastOp lookup, dropsSlotReload] at skip
    subst n
    simp [State.load, State.store, Stack.store]

private theorem sourceResult (s : Store) (sub signed : Bool) (d a b : Nat) :
    let v := value sub (s (.slot a)) (s (.slot b))
    lirStep (row sub signed d a b) s =
      if fits (kind signed) v then .ok (upd s (.slot d) v) else .abort .overflow := by
  cases sub <;> simp [row, operation, lirStep, checkedArith, value] <;> split <;> rfl

/-- Execute the physical loads (or reuse X0), ADDS or SUBS, B.cond and
successful STR. The taken branch leaves the stack untouched. On success
the result in X0 and the stack update establish the next load invariant. -/
theorem checked_row_execution
    (accepted : check .arm rows labels owner external image = true)
    (valid : validateFrames rows labels entries owner post certificate = true)
    (lookup : rows[pc]? = some (row sub signed d a b))
    (facts : certificate.holds pc source)
    (agree : Agrees slots rows pc source s) (left : slots a) (right : slots b)
    (origin : Int) :
    let exit := origin + resolved .arm rows labels external pc (row sub signed d a b) A64.ovf
    let ran := execute (fetch .arm rows image pc) (Target.arm.address origin rows pc) s
    match lirStep (row sub signed d a b) source with
    | .abort failure => failure = .overflow ∧
        ∃ t, ran = some (true, exit, t) ∧ t.stack = s.stack
    | .ok result =>
        ∃ t, ran = some (false, Target.arm.address origin rows (pc + 1), t) ∧
          t.x0 = enc (result (.slot d)) ∧
          t.stack = s.stack.store (s.stack.sp + (d * slotBytes : Nat)) t.x0 ∧
          Agrees slots rows (pc + 1) result t := by
  have guarded : validateGuardedFrameProgram rows labels entries owner post certificate = true := by
    simp only [validateFrames, Bool.and_eq_true] at valid
    exact valid.1
  have typed : Typed (row sub signed d a b) source :=
    (guarded_frame_node_operands (guarded_frame_lookup guarded lookup).2 facts).1
  obtain ⟨_, hx, hy⟩ := typed
  obtain ⟨insts, placed, bytes, reads⟩ := checked_arm_row accepted lookup
  have opsAt := selected lookup
  rw [opsAt, Option.getD_some] at placed
  obtain ⟨delta, rfl, dest⟩ := layout _ _ placed
  let skip := skipLoad rows pc a
  let site := Target.arm.address origin rows pc
  have target : branchPc site skip + 4 * delta =
      origin + resolved .arm rows labels external pc (row sub signed d a b) A64.ovf := by
    change branchPc (origin + 4 * offset a64Words rows pc) skip + 4 * delta = _
    change branchPc (0 + 4 * offset a64Words rows pc) skip + 4 * delta = _ at dest
    rw [← dest]
    cases skip <;> simp [branchPc, stride, instructionBytes] <;> omega
  have resultFlags := flags (loaded s a b) sub signed _ _ hx hy (agree.mem a left) (agree.mem b right)
  let t := (loaded s a b).alu sub
  have keeps : t.stack = s.stack := rfl
  have execution := executed s sub signed skip d a b site delta (agree.cache a left)
  dsimp only
  rw [execute, bytes, decoded _ reads]
  dsimp only [site, skip] at execution target
  rw [Option.bind_some, execution, resultFlags.2, target, ← stepSize opsAt origin, sourceResult]
  by_cases fitsValue : fits (kind signed) (value sub (source (.slot a)) (source (.slot b))) = true
  · simp only [fitsValue, Bool.not_true, Bool.false_eq_true, ite_false, ite_true]
    refine ⟨t.store d, rfl, ?_, rfl, store_agrees lookup agree keeps resultFlags.1⟩
    simpa [State.store, upd] using resultFlags.1
  · simp only [Bool.not_eq_true] at fitsValue
    simp only [fitsValue, Bool.not_false, ite_true, Bool.false_eq_true, ite_false]
    exact ⟨trivial, t, rfl, rfl⟩

open Vesper.CodegenFlowValidation (program)
open Vesper.CodegenFailScope (scopeAt)
open Vesper.CodegenFailScope.ScopedCertificates (sourceFrameStepC)

/-- If the frame has installed a handler, the decoded overflow branch
in this physical execution reaches that handler with the stack intact. -/
theorem checked_caught_overflow
    (accepted : check .arm rows labels owner external image = true)
    (valid : validateFrames rows labels entries owner post certificate = true)
    (lookup : rows[pc]? = some (row sub signed d a b))
    (facts : certificate.holds pc source)
    (agree : Agrees slots rows pc source s) (left : slots a) (right : slots b)
    (failed : lirStep (row sub signed d a b) source = .abort .overflow)
    (caught : (scopeAt (fun i => rows[i]?) pc).target .overflow = some label)
    (linked : labels label = some handler) (owned : owner pc = some active)
    (origin : Int) :
    sourceFrameStepC (program rows labels) pc scratch source frames = (.next handler source, frames) ∧
      handler < rows.length ∧ owner handler = some active ∧ certificate.holds handler source ∧
      ∃ t, execute (fetch .arm rows image pc) (Target.arm.address origin rows pc) s =
          some (true, Target.arm.address origin rows handler, t) ∧ t.stack = s.stack := by
  obtain ⟨_, rel, ready⟩ := FailureEdges.compatible_state rows pc source
  obtain ⟨step, inside, owns, holds, _⟩ := FailureEdges.checked_caught_edge
    (scratch := scratch) (frames := frames) accepted valid lookup (by trivial) failed caught linked
    owned facts rel ready origin
  have result := checked_row_execution accepted valid lookup facts agree left right origin
  dsimp only at result
  rw [failed] at result
  have dest : origin + resolved .arm rows labels external pc (row sub signed d a b) A64.ovf =
      Target.arm.address origin rows handler := by
    simp [resolved, row, rv64ScopedAddress, A64.ovf, A64.trapLabel, Rv64.trapLabel, caught, linked, Target.address]
  exact ⟨step, inside, owns, holds, by rw [← dest]; exact result.2⟩

/-- Without a handler the overflow branch targets the external exit. The
source unwinds, while the machine has not yet run the exit code. -/
theorem checked_uncaught_overflow
    (accepted : check .arm rows labels owner external image = true)
    (valid : validateFrames rows labels entries owner post certificate = true)
    (lookup : rows[pc]? = some (row sub signed d a b))
    (facts : certificate.holds pc source)
    (agree : Agrees slots rows pc source s) (left : slots a) (right : slots b)
    (failed : lirStep (row sub signed d a b) source = .abort .overflow)
    (uncaught : (scopeAt (fun i => rows[i]?) pc).target .overflow = none)
    (reserved : labels A64.ovf = none) (origin : Int) :
    sourceFrameStepC (program rows labels) pc scratch source frames = (.abort .overflow, []) ∧
      ∃ t, execute (fetch .arm rows image pc) (Target.arm.address origin rows pc) s =
          some (true, origin + external A64.ovf, t) ∧ t.stack = s.stack := by
  obtain ⟨_, rel, ready⟩ := FailureEdges.compatible_state rows pc source
  have step := (FailureEdges.checked_uncaught_edge (scratch := scratch) (frames := frames)
    accepted valid lookup (by trivial) failed uncaught reserved facts rel ready origin).1
  have result := checked_row_execution accepted valid lookup facts agree left right origin
  dsimp only at result
  rw [failed] at result
  have dest : resolved .arm rows labels external pc (row sub signed d a b) A64.ovf =
      external A64.ovf := by
    have same : A64.ovf = Rv64.trapLabel .overflow := rfl
    simp [resolved, row, rv64ScopedAddress, ← same, uncaught, reserved]
  rw [dest] at result
  exact ⟨step, result.2⟩
end Vesper.CodegenCallEncoding.ArmArithmetic
#print axioms Vesper.CodegenCallEncoding.ArmArithmetic.flags
#print axioms Vesper.CodegenCallEncoding.ArmArithmetic.checked_row_execution
#print axioms Vesper.CodegenCallEncoding.ArmArithmetic.checked_caught_overflow
#print axioms Vesper.CodegenCallEncoding.ArmArithmetic.checked_uncaught_overflow
