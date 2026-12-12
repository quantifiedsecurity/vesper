import CodegenImageExit

/-!
# Decoding scoped arithmetic failure branches

When a certified data row fails, identify the first failing abstract
operation after reload elimination. Locate its emitted branch, decode
the actual instruction in the accepted image and prove its taken target.
This connects abstract arithmetic and concrete control edges. It does
not simulate all preceding register or flag updates of either ISA.
-/
namespace Vesper.CodegenCallEncoding.FailureEdges
open Vesper.VerifiedCodegen Vesper.CodegenFlowValidation.CallSummaries
open Vesper.CodegenFlowValidation (program)
open Vesper.CodegenControlFlow (Labels sourceRow jump)
open Vesper.CodegenFailScope (scopeAt Scope)
open Vesper.CodegenFailScope.ScopedCertificates (sourceFrameStepC)
open Vesper.CodegenFailScope.ScopedVariants (validateFrames checked_scoped_guarded_handler)
open FrameBytes FrameImage

private def armWidth : Nat := 4
private def signedLimit : Int := 2 ^ 31
private def fieldMod : Int := 2 ^ 32

private def layout {I A : Type} (resolve : Int → I → Option A) (width : I → Nat)
    (items : List I) (site : Int) : Option (List A) :=
  items.foldr (fun item rest pos => do
    let inst ← resolve pos item
    return inst :: (← rest (pos + width item))) (fun _ => some []) site

private theorem layout_cons {I A : Type} (resolve : Int → I → Option A) (width : I → Nat)
    (item : I) (rest : List I) (site : Int) (code : List A)
    (placed : layout resolve width (item :: rest) site = some code) :
    ∃ first tail, resolve site item = some first ∧
      layout resolve width rest (site + width item) = some tail ∧ code = first :: tail := by
  change (do
    let inst ← resolve site item
    return inst :: (← layout resolve width rest (site + width item))) = some code at placed
  cases resolved : resolve site item <;> rw [resolved] at placed
  · contradiction
  cases next : layout resolve width rest (site + width item) <;> rw [next] at placed
  · contradiction
  exact ⟨_, _, rfl, rfl, (Option.some.inj placed).symm⟩

/-- The byte count before the instruction agrees with the accumulated
layout sizes, including variable length x86 memory operands. -/
private theorem split_layout {I A : Type} (resolve : Int → I → Option A) (width : I → Nat)
    (encode : A → List Nat)
    (sizes : ∀ pos item inst, resolve pos item = some inst → (encode inst).length = width item)
    (head : List I) (item : I) (tail : List I) (site : Int) (code : List A)
    (placed : layout resolve width (head ++ item :: tail) site = some code) :
    ∃ before inst after, code = before ++ inst :: after ∧
      (before.flatMap encode).length = (head.map width).sum ∧
      resolve (site + (head.map width).sum) item = some inst := by
  induction head generalizing site code with
  | nil =>
    obtain ⟨inst, rest, found, _, same⟩ := layout_cons resolve width item tail site code placed
    exact ⟨[], inst, rest, same, rfl, by simpa using found⟩
  | cons next rest ih =>
    obtain ⟨instr, more, first, others, same⟩ :=
      layout_cons resolve width next (rest ++ item :: tail) site code placed
    obtain ⟨before, inst, after, split, len, resolved⟩ := ih _ _ others
    refine ⟨instr :: before, inst, after, ?_, ?_, ?_⟩
    · rw [same, split]; rfl
    · simp only [List.flatMap_cons, List.length_append, sizes _ _ _ first, len, List.map_cons, List.sum_cons]
    · simpa only [List.map_cons, List.sum_cons, Int.natCast_add, Int.add_assoc] using resolved

private def armEncode (instr : A64.Inst) := A64.bytes (A64.encode instr)
private def armSize (_ : A64.Item) := armWidth

private theorem x_width (lab : Nat → Int) (pos : Int) (item : X64.Item) (inst : X64.Inst)
    (resolved : xResolved lab pos item = some inst) : (X64.encode inst).length = item.size := by
  cases item with
  | ins i => cases resolved; rfl
  | br b label =>
    simp only [xResolved] at resolved
    split at resolved
    · cases resolved; cases b <;> rfl
    contradiction


private def signed (field : Nat) : Int :=
  if (field : Int) < signedLimit then field else (field : Int) - fieldMod

private theorem signed_rel32 (delta : Int) (fits : -signedLimit ≤ delta ∧ delta < signedLimit) :
    signed (X64.rel32 delta) = delta := by
  unfold signed X64.rel32 signedLimit fieldMod at *
  split <;> omega

private theorem arm_edge
    (ops : List M) (address : Nat → Int) (site : Int)
    (accepted : instructionsMatch .arm address site frame ops bytes = true)
    (locate : ops.flatMap A64.emit = head ++ .br branch label :: tail) :
    let offset := (head.map armSize).sum
    ∃ delta, (Rv64.Sem.readWordLE (bytes.drop offset)).bind A64.decode = some (branch.inst delta) ∧
      site + offset + armWidth * delta = address label := by
  simp only [instructionsMatch] at accepted
  split at accepted
  next code placed =>
    simp only [Bool.and_eq_true] at accepted
    change layout (armResolved address) armSize (ops.flatMap A64.emit) site = some code at placed
    rw [locate] at placed
    obtain ⟨before, instr, after, split, length, read⟩ :=
      split_layout _ _ armEncode (fun _ _ _ _ => rfl) head _ tail site code placed
    subst code
    have wf : instr.Wf := of_decide_eq_true (List.all_eq_true.mp accepted.1 instr (by simp))
    let gap := address label - (site + (head.map armSize).sum)
    change (if gap % 4 = 0 then some (branch.inst (gap / 4)) else none) = some instr at read
    split at read
    next divisible =>
      have decoded : (Rv64.Sem.readWordLE (bytes.drop (head.map armSize).sum)).bind A64.decode =
          some instr := by
        have same : bytes = (before.flatMap armEncode) ++ (armEncode instr ++ after.flatMap armEncode) := by
          rw [of_decide_eq_true accepted.2, List.flatMap_append, List.flatMap_cons]
          rfl
        rw [same, ← length, List.drop_left]
        have readWord : Rv64.Sem.readWordLE (armEncode instr ++ after.flatMap armEncode) =
            some (A64.encode instr) := by
          obtain ⟨a, b, c, d, total⟩ := A64.bytes_encode instr wf
          simp only [armEncode, A64.bytes, List.cons_append, List.nil_append, Rv64.Sem.readWordLE,
            a, b, c, d, and_self, ite_true, Option.some.injEq]
          exact total
        rw [readWord]
        exact (A64.decode_encode instr wf).2
      refine ⟨gap / 4, decoded.trans read.symm, ?_⟩
      unfold armWidth
      dsimp only [gap] at *
      omega
    contradiction
  contradiction

private theorem x_edge (win : Bool)
    (ops : List M) (address : Nat → Int) (site : Int)
    (accepted : instructionsMatch (.x86 win) address site frame ops bytes = true)
    (locate : ops.flatMap (X64.emit win frame) = head ++ .br branch label :: tail) :
    let offset := (head.map X64.Item.size).sum
    ∃ field rest, X64.decode (bytes.drop offset) = some (branch.inst field, rest) ∧
      site + offset + branch.size + signed field = address label := by
  simp only [instructionsMatch] at accepted
  split at accepted
  next code placed =>
    simp only [Bool.and_eq_true] at accepted
    change layout (xResolved address) X64.Item.size (ops.flatMap (X64.emit win frame)) site = some code at placed
    rw [locate] at placed
    obtain ⟨before, instr, after, split, length, read⟩ :=
      split_layout _ _ X64.encode (x_width address) head _ tail site code placed
    subst code
    have wf : instr.Wf := of_decide_eq_true (List.all_eq_true.mp accepted.1 instr (by simp))
    let gap := address label - (site + (head.map X64.Item.size).sum + branch.size)
    change (if -signedLimit ≤ gap ∧ gap < signedLimit
        then some (branch.inst (X64.rel32 gap)) else none) = some instr at read
    split at read
    next fits =>
      cases read
      refine ⟨X64.rel32 gap, after.flatMap X64.encode, ?_, ?_⟩
      · rw [of_decide_eq_true accepted.2, List.flatMap_append, List.flatMap_cons, ← length, List.drop_left]
        exact X64.decode_encode _ wf _
      · rw [signed_rel32 gap fits]
        unfold gap
        omega
    contradiction
  contradiction


/-- The condition at the first failing selected instruction and the
corresponding pair of physical branch forms. R0 and R1 contain the
operands. R2 holds a high word, a mask or a comparison bound. -/
inductive Trigger (m : Mach) : M → Failure → A64.Br → X64.Br → Prop where
  | addSigned (overflow : neg? (m.reg .r0) = neg? (m.reg .r1) ∧
      neg? ((m.reg .r0 + m.reg .r1) % W) ≠ neg? (m.reg .r0)) :
      Trigger m (.addchk .s) .overflow (.bcond A64.VS) (.jcc X64.JO)
  | addUnsigned (carry : m.reg .r0 + m.reg .r1 ≥ W) :
      Trigger m (.addchk .u) .overflow (.bcond A64.HS) (.jcc X64.JB)
  | subSigned (overflow : neg? (m.reg .r0) ≠ neg? (m.reg .r1) ∧
      neg? ((m.reg .r0 - m.reg .r1) % W) ≠ neg? (m.reg .r0)) :
      Trigger m (.subchk .s) .overflow (.bcond A64.VS) (.jcc X64.JO)
  | subUnsigned (borrow : m.reg .r0 < m.reg .r1) :
      Trigger m (.subchk .u) .overflow (.bcond A64.LO) (.jcc X64.JB)
  | mulSigned (overflow : let p := toS (m.reg .r0) * toS (m.reg .r1); toS (p % W) ≠ p) :
      Trigger m (.mulchk .s) .overflow (.bcond A64.NE) (.jcc X64.JO)
  | mulUnsigned (upper : m.reg .r0 * m.reg .r1 / W ≠ 0) :
      Trigger m (.mulchk .u) .overflow (.cbnz 2) (.jcc X64.JO)
  | narrow (above : m.reg .r0 > m.reg .r2) :
      Trigger m .trapgtu .overflow (.bcond A64.HI) (.jcc X64.JA)
  | zero (divisor : m.reg .r1 = 0) :
      Trigger m .trapzero .divZero (.cbz 1) (.jcc X64.JE)
  | division (quotient : m.reg .r0 = H ∧ m.reg .r1 = W - 1) :
      Trigger m .trapdivovf .overflow (.bcond A64.EQ) (.jcc X64.JE)
  | negSigned (min : m.reg .r0 = H) :
      Trigger m (.negchk .s) .overflow (.bcond A64.VS) (.jcc X64.JO)
  | negUnsigned (nonzero : m.reg .r0 ≠ 0) :
      Trigger m (.negchk .u) .overflow (.cbnz 0) (.jcc X64.JNE)
  | trap (reason : Failure) : Trigger m (.trap reason) reason .b .jmp

private theorem Trigger.emits {reason : Failure}
    (trigger : Trigger m op reason arm x) (win : Bool) (frame : Nat) :
    A64.emit op = (A64.emit op).dropLast ++ [.br arm (Rv64.trapLabel reason)] ∧
    X64.emit win frame op = (X64.emit win frame op).dropLast ++ [.br x (Rv64.trapLabel reason)] := by
  cases trigger <;> first | exact ⟨rfl, rfl⟩ | rename_i f; cases f <;> exact ⟨rfl, rfl⟩

private theorem trigger_of_abort {reason : Failure} (failed : Mach.step op m = .abort reason)
    (safe : reason ≠ .fault) : ∃ arm x, Trigger m op reason arm x := by
  cases op <;> simp only [Mach.step] at failed
  all_goals try contradiction
  case trap f =>
    cases failed
    exact ⟨_, _, .trap _⟩
  all_goals try (rename_i sign; cases sign <;> simp only at failed)
  all_goals split at failed
  all_goals try split at failed
  all_goals try contradiction
  all_goals cases failed
  all_goals first
    | contradiction
    | exact ⟨_, _, .addSigned ‹_›⟩
    | exact ⟨_, _, .addUnsigned ‹_›⟩
    | exact ⟨_, _, .subSigned ‹_›⟩
    | exact ⟨_, _, .subUnsigned ‹_›⟩
    | exact ⟨_, _, .mulSigned ‹_›⟩
    | exact ⟨_, _, .mulUnsigned ‹_›⟩
    | exact ⟨_, _, .narrow ‹_›⟩
    | exact ⟨_, _, .zero ‹_›⟩
    | exact ⟨_, _, .division ‹_›⟩
    | exact ⟨_, _, .negSigned ‹_›⟩
    | exact ⟨_, _, .negUnsigned ‹_›⟩

private theorem first_failure {reason : Failure} (failed : run ops memory = .abort reason) :
    ∃ before op after state, ops = before ++ op :: after ∧
      run before memory = .ok state ∧ Mach.step op state = .abort reason := by
  induction ops generalizing memory with
  | nil => simp [run] at failed
  | cons op rest ih =>
    rw [run] at failed
    cases step : Mach.step op memory <;> rw [step] at failed
    · obtain ⟨before, failedOp, after, state, shape, ran, exitOp⟩ := ih failed
      refine ⟨op :: before, failedOp, after, state, by rw [shape]; rfl, ?_, exitOp⟩
      rw [run, step]
      exact ran
    · exact ⟨[], op, rest, memory, rfl, rfl, step.trans (by exact failed)⟩


/-- Decode the instruction ending the emitted block for the failing
operation. The byte offset includes all preceding retained operations
and the nonbranch part of the failing operation itself. -/
def Decoded (target : Target) (before : List M) (op : M) (arm : A64.Br) (x : X64.Br)
    (bytes : List Nat) (site destination : Int) : Prop :=
  match target with
  | .arm =>
    let head := before.flatMap A64.emit ++ (A64.emit op).dropLast
    let offset := (head.map armSize).sum
    ∃ delta, (Rv64.Sem.readWordLE (bytes.drop offset)).bind A64.decode = some (arm.inst delta) ∧
      site + offset + armWidth * delta = destination
  | .x86 win =>
    let head := before.flatMap (X64.emit win 0) ++ (X64.emit win 0 op).dropLast
    let offset := (head.map X64.Item.size).sum
    ∃ field rest, X64.decode (bytes.drop offset) = some (x.inst field, rest) ∧
      site + offset + x.size + signed field = destination

private theorem x_data_layout {ops : List M} (win : Bool) (frame : Nat)
    (data : ∀ i ∈ ops, Rv64.Sem.DataM i) : ops.flatMap (X64.emit win frame) = ops.flatMap (X64.emit win 0) := by
  induction ops with
  | nil => rfl
  | cons op tail ih =>
    have head : X64.emit win frame op = X64.emit win 0 op := by
      have ok := data op (List.mem_cons_self ..)
      cases op <;> first | rfl | contradiction | rename_i k; cases k <;> rfl
    rw [List.flatMap_cons, List.flatMap_cons, head, ih (fun i hi => data i (List.mem_cons_of_mem _ hi))]

private theorem trigger_bytes {reason : Failure}
    (accepted : check target rows labels owner external image = true)
    (lookup : rows[pc]? = some row) (data : DataRow row)
    (shape : compactSlotReloadsFrom (rv64CompactedPrior rows pc) (select row) = before ++ op :: after)
    (trigger : Trigger m op reason arm x) (origin : Int) :
    Decoded target before op arm x (fetch target rows image pc) (target.address origin rows pc)
      (origin + resolved target rows labels external pc row (Rv64.trapLabel reason)) := by
  have acceptedRow := (checked_row accepted lookup).1
  have selected : (compactSelectedRows rows)[pc]? = some (before ++ op :: after) :=
    (compactSelectedRows_lookup lookup none).trans (congrArg some shape)
  rw [selected, Option.getD_some] at acceptedRow
  cases target with
  | arm =>
    have shapeArm : (before ++ op :: after).flatMap A64.emit =
        (before.flatMap A64.emit ++ (A64.emit op).dropLast) ++
          .br arm (Rv64.trapLabel reason) :: after.flatMap A64.emit := by
      rw [List.flatMap_append, List.flatMap_cons, (trigger.emits false 0).1]
      simp [List.append_assoc]
    obtain ⟨delta, read, landed⟩ := arm_edge _ _ _ acceptedRow shapeArm
    refine ⟨delta, read, ?_⟩
    rw [← landed]
    simp only [Target.address]
    omega
  | x86 win =>
    have shapeX (frame : Nat) : (before ++ op :: after).flatMap (X64.emit win frame) =
        (before.flatMap (X64.emit win 0) ++ (X64.emit win 0 op).dropLast) ++
          .br x (Rv64.trapLabel reason) :: after.flatMap (X64.emit win 0) := by
      have allData : ∀ i ∈ before ++ op :: after, Rv64.Sem.DataM i := by
        rw [← shape]
        exact fun i hi => Rv64.Sem.select_data row data i (compactSlotReloadsFrom_mem hi)
      rw [x_data_layout win frame allData, List.flatMap_append, List.flatMap_cons, (trigger.emits win 0).2]
      simp [List.append_assoc]
    obtain ⟨field, rest, read, landed⟩ := x_edge win _ _ _ acceptedRow (shapeX _)
    refine ⟨field, rest, read, ?_⟩
    rw [← landed]
    simp only [Target.address]
    omega


/-- Evaluate a decoded AArch64 failure condition on the abstract inputs
to the expansion. In the signed multiply case the high word is compared
with the sign extension of the low word. Division's internal skip guard
is included, so an equal divisor alone is insufficient. -/
private def armGuard (op : M) (m : Mach) (cc : Nat) : Bool :=
  let a := m.reg .r0
  let b := m.reg .r1
  match op with
  | .addchk .s => cc == A64.VS && neg? a == neg? b && neg? ((a + b) % W) != neg? a
  | .addchk .u => cc == A64.HS && decide (W ≤ a + b)
  | .subchk .s => cc == A64.VS && neg? a != neg? b && neg? ((a - b) % W) != neg? a
  | .subchk .u => cc == A64.LO && decide (a < b)
  | .mulchk .s =>
    let p := toS a * toS b
    cc == A64.NE && p / W != (if neg? (p % W) then -1 else 0)
  | .trapgtu => cc == A64.HI && decide (a > m.reg .r2)
  | .trapdivovf => cc == A64.EQ && a == H && (b + 1) % W == 0
  | .negchk .s => cc == A64.VS && a == H
  | _ => false

private def xGuard (op : M) (m : Mach) (cc : Nat) : Bool :=
  let a := m.reg .r0
  let b := m.reg .r1
  match op with
  | .addchk .s => cc == X64.JO && neg? a == neg? b && neg? ((a + b) % W) != neg? a
  | .addchk .u => cc == X64.JB && decide (a + b ≥ W)
  | .subchk .s => cc == X64.JO && neg? a != neg? b && neg? ((a - b) % W) != neg? a
  | .subchk .u => cc == X64.JB && decide (a < b)
  | .mulchk .s =>
    let p := toS a * toS b
    cc == X64.JO && decide (p < -H ∨ H ≤ p)
  | .mulchk .u => cc == X64.JO && a * b / W != 0
  | .trapgtu => cc == X64.JA && decide (a > m.reg .r2)
  | .trapzero => cc == X64.JE && b == 0
  | .trapdivovf => cc == X64.JE && a == H && b == W - 1
  | .negchk .s => cc == X64.JO && a == H
  | .negchk .u => cc == X64.JNE && a != 0
  | _ => false

private def armTaken (op : M) (m : Mach) : A64.Inst → Bool
  | .b _ => true
  | .bcond cc _ => armGuard op m cc
  | .cbz 1 _ => m.reg .r1 == 0
  | .cbnz 0 _ => m.reg .r0 != 0
  | .cbnz 2 _ => m.reg .r0 * m.reg .r1 / W != 0
  | _ => false

private def xTaken (op : M) (m : Mach) : X64.Inst → Bool
  | .jmp _ => true
  | .jcc cc _ => xGuard op m cc
  | _ => false

private theorem multiply_overflow (p : Int) (overflow : toS (p % W) ≠ p) :
    p / W ≠ (if neg? (p % W) then -1 else 0) ∧ (p < -H ∨ H ≤ p) := by
  unfold toS W H at overflow
  unfold neg? W H
  simp only [decide_eq_true_eq]
  split at overflow <;> split <;> omega

private theorem Trigger.taken {reason : Failure} (trigger : Trigger m op reason arm x)
    (delta : Int) (field : Nat) :
    armTaken op m (arm.inst delta) = true ∧ xTaken op m (x.inst field) = true := by
  cases trigger
  case addSigned over =>
    simpa [A64.Br.inst, X64.Br.inst, armTaken, xTaken, armGuard, xGuard] using over
  case mulSigned over =>
    obtain ⟨high, signedOverflow⟩ := multiply_overflow _ over
    simp [A64.Br.inst, X64.Br.inst, armTaken, xTaken, armGuard, xGuard, high, signedOverflow]
  case division over =>
    rcases over with ⟨a, b⟩
    simp [A64.Br.inst, X64.Br.inst, armTaken, xTaken, armGuard, xGuard, a, b]
  all_goals simp_all [A64.Br.inst, X64.Br.inst, armTaken, xTaken, armGuard, xGuard]

/-- Decode the physical branch and evaluate its projected condition.
The input state comes from the selected abstract prefix. The instruction
bytes supply the condition code, register test and signed displacement. -/
def takenTarget (target : Target) (before : List M) (op : M) (m : Mach) (bytes : List Nat)
    (site : Int) : Option Int := do
  match target with
  | .arm =>
    let head := before.flatMap A64.emit ++ (A64.emit op).dropLast
    let offset := (head.map armSize).sum
    let instr ← (Rv64.Sem.readWordLE (bytes.drop offset)).bind A64.decode
    if armTaken op m instr then
      match instr with
      | .b delta | .bcond _ delta | .cbz _ delta | .cbnz _ delta =>
        some (site + offset + armWidth * delta)
      | _ => none
    else none
  | .x86 win =>
    let head := before.flatMap (X64.emit win 0) ++ (X64.emit win 0 op).dropLast
    let offset := (head.map X64.Item.size).sum
    let (instr, _) ← X64.decode (bytes.drop offset)
    if xTaken op m instr then
      match instr with
      | .jmp field => some (site + offset + X64.Br.jmp.size + signed field)
      | .jcc cc field => some (site + offset + (X64.Br.jcc cc).size + signed field)
      | _ => none
    else none

private theorem Trigger.follows {reason : Failure}
    (trigger : Trigger m op reason arm x)
    (decoded : Decoded target before op arm x bytes site dest) :
    takenTarget target before op m bytes site = some dest := by
  cases target with
  | arm =>
    obtain ⟨delta, read, destination⟩ := decoded
    have fires := (trigger.taken delta 0).1
    simp only [takenTarget, read, Option.bind_eq_bind, Option.bind_some, fires, ite_true]
    cases arm <;> first | exact congrArg some destination | contradiction
  | x86 win =>
    obtain ⟨field, rest, read, destination⟩ := decoded
    have fires := (trigger.taken 0 field).2
    simp only [takenTarget, read, Option.bind_eq_bind, Option.bind_some, fires, ite_true]
    cases x <;> first | exact congrArg some destination | contradiction

open Vesper.CodegenFailScope (storesLast isSt step_memory compactSlotReloads_storesLast select_storesLast)

private theorem no_prior_store {reason : Failure} (trigger : Trigger state op reason arm x)
    (ordered : storesLast (before ++ op :: after) = true) (ran : run before memory = .ok state) :
    state.mem = memory.mem := by
  have notStore : isSt op = false := by cases trigger <;> rfl
  induction before generalizing memory with
  | nil =>
    cases ran
    rfl
  | cons i rest ih =>
    change (if isSt i then (rest ++ op :: after).all isSt else storesLast (rest ++ op :: after)) =
      true at ordered
    cases store : isSt i with
    | true =>
      rw [ite_eq_left store] at ordered
      have := List.all_eq_true.mp ordered op (by simp)
      rw [notStore] at this
      contradiction
    | false =>
      simp only [store, Bool.false_eq_true, ite_false] at ordered
      rw [run] at ran
      cases next : Mach.step i memory <;> rw [next] at ran
      · exact (ih ordered ran).trans (step_memory _ _ _ next store)
      contradiction

/-- A witness identifies the precise operation, the successful abstract
prefix and the concrete branch in its native expansion. No prior store
can have committed, including to shared heap words. -/
def Edge (target : Target) (rows : List Lir) (pc : Nat) (row : Lir) (reason : Failure)
    (memory : Mach) (origin : Int) (image : List Nat) (destination : Int) : Prop :=
  ∃ before op after state arm x,
    compactSlotReloadsFrom (rv64CompactedPrior rows pc) (select row) = before ++ op :: after ∧
    run before memory = .ok state ∧ state.mem = memory.mem ∧ Mach.step op state = .abort reason ∧
    Trigger state op reason arm x ∧
    Decoded target before op arm x (fetch target rows image pc) (target.address origin rows pc) destination ∧
    takenTarget target before op state (fetch target rows image pc) (target.address origin rows pc) =
      some destination

theorem checked_failure {reason : Failure}
    (accepted : check target rows labels owner external image = true)
    (valid : validateFrames rows labels entries owner post certificate = true)
    (lookup : rows[pc]? = some row) (data : DataRow row) (failed : lirStep row source = .abort reason)
    (facts : certificate.holds pc source) (related : Rel source memory)
    (ready : PreviousSlotStoreAgrees (rv64CompactedPrior rows pc) memory) (origin : Int) :
    reason ≠ .fault ∧ Edge target rows pc row reason memory origin image
      (origin + resolved target rows labels external pc row (Rv64.trapLabel reason)) := by
  have guarded : validateGuardedFrameProgram rows labels entries owner post certificate = true := by
    simp only [validateFrames, Bool.and_eq_true] at valid
    exact valid.1
  obtain ⟨operands, possible⟩ :=
    guarded_frame_node_operands (guarded_frame_lookup guarded lookup).2 facts
  have safe : reason ≠ .fault := by
    rintro rfl
    exact Vesper.CodegenComposition.row_has_no_fault row source possible failed
  have typed : Typed row source := by
    cases row <;> first | exact operands | contradiction
  have abort : run (compactSlotReloadsFrom (rv64CompactedPrior rows pc) (select row)) memory =
      .abort reason := by
    rw [compactSlotReloadsFrom_sound (select row) _ memory ready]
    have sim := select_simulates row source memory related data typed
    rw [failed] at sim
    cases result : run (select row) memory with
    | ok _ => rw [result] at sim; exact sim.elim
    | abort f =>
      rw [result] at sim
      exact congrArg Res.abort (show reason = f from sim).symm
  obtain ⟨before, op, after, state, shape, ran, bad⟩ := first_failure abort
  obtain ⟨arm, x, trigger⟩ := trigger_of_abort bad safe
  have ordered := compactSlotReloads_storesLast (previous := rv64CompactedPrior rows pc)
    (select_storesLast row)
  rw [shape] at ordered
  have decoded := trigger_bytes accepted lookup data shape trigger origin
  exact ⟨safe, before, op, after, state, arm, x, shape, ran, no_prior_store trigger ordered ran, bad,
    trigger, decoded, trigger.follows decoded⟩


private theorem scoped_row (lookup : rows[pc]? = some row) (data : DataRow row) :
    sourceFrameStepC (program rows labels) pc scratch source frames =
      Vesper.CodegenControlFlow.Calls.advanceFrame Vesper.CodegenControlFlow.Calls.resumeSource frames
        (Vesper.CodegenFailScope.sourceRowC labels (scopeAt (fun i => rows[i]?) pc) pc row source) := by
  simp only [sourceFrameStepC, program, lookup]
  cases row <;> first | rfl | contradiction

private theorem scoped_address {reason : Failure}
    (data : DataRow row) (failed : lirStep row source = .abort reason)
    (scope : Scope) (lab : Nat → Int) :
    rv64ScopedAddress scope row lab (Rv64.trapLabel reason) =
      lab ((scope.target reason).getD (Rv64.trapLabel reason)) := by
  cases row <;> first
    | contradiction
    | (simp only [lirStep] at failed; contradiction)
    | (cases reason <;> simp [rv64ScopedAddress, Rv64.trapLabel, Scope.target])

/-- A caught data-row failure preserves the scoped source continuations,
owner and facts. The decoded branch names the physical handler address. -/
theorem checked_caught_edge {reason : Failure}
    (accepted : check target rows labels owner external image = true)
    (valid : validateFrames rows labels entries owner post certificate = true)
    (lookup : rows[pc]? = some row) (data : DataRow row) (failed : lirStep row source = .abort reason)
    (caught : (scopeAt (fun i => rows[i]?) pc).target reason = some label)
    (linked : labels label = some handler)
    (owned : owner pc = some active) (facts : certificate.holds pc source) (related : Rel source memory)
    (ready : PreviousSlotStoreAgrees (rv64CompactedPrior rows pc) memory) (origin : Int) :
    sourceFrameStepC (program rows labels) pc scratch source frames = (.next handler source, frames) ∧
      handler < rows.length ∧ owner handler = some active ∧ certificate.holds handler source ∧
      Edge target rows pc row reason memory origin image (target.address origin rows handler) := by
  have abort : sourceRow labels pc row source = .abort reason := by
    rw [Vesper.CodegenFlowValidation.data_source_row labels pc row source data, failed]
    rfl
  obtain ⟨inside, owns, holds⟩ := checked_scoped_guarded_handler valid lookup owned facts abort caught linked
  have edge := (checked_failure accepted valid lookup data failed facts related ready origin).2
  refine ⟨?_, inside, owns, holds, ?_⟩
  · rw [scoped_row lookup data]
    simp [Vesper.CodegenFailScope.sourceRowC, abort, caught, jump, linked,
      Vesper.CodegenControlFlow.Calls.advanceFrame]
  · have addr : origin + resolved target rows labels external pc row (Rv64.trapLabel reason) =
        target.address origin rows handler := by
      simp only [resolved, scoped_address data failed, caught, Option.getD_some, linked, Option.map_some]
      cases target <;> simp [Target.address]
    exact addr ▸ edge

/-- An uncaught data-row failure drops the entire source stack. The
decoded taken destination is the supplied external exit. -/
theorem checked_uncaught_edge {reason : Failure}
    (accepted : check target rows labels owner external image = true)
    (valid : validateFrames rows labels entries owner post certificate = true)
    (lookup : rows[pc]? = some row) (data : DataRow row) (failed : lirStep row source = .abort reason)
    (uncaught : (scopeAt (fun i => rows[i]?) pc).target reason = none)
    (reserved : labels (Rv64.trapLabel reason) = none)
    (facts : certificate.holds pc source) (related : Rel source memory)
    (ready : PreviousSlotStoreAgrees (rv64CompactedPrior rows pc) memory) (origin : Int) :
    sourceFrameStepC (program rows labels) pc scratch source frames = (.abort reason, []) ∧
      Edge target rows pc row reason memory origin image (origin + external (Rv64.trapLabel reason)) := by
  have abort : sourceRow labels pc row source = .abort reason := by
    rw [Vesper.CodegenFlowValidation.data_source_row labels pc row source data, failed]
    rfl
  have edge := (checked_failure accepted valid lookup data failed facts related ready origin).2
  constructor
  · rw [scoped_row lookup data]
    simp [Vesper.CodegenFailScope.sourceRowC, abort, uncaught, Vesper.CodegenControlFlow.Calls.advanceFrame]
  · simp only [resolved, scoped_address data failed, uncaught, Option.getD_none, reserved,
      Option.map_none] at edge
    exact edge


open Vesper.CodegenControlFlow.Calls (Frame enterFrame callInput)
open Vesper.CodegenFailScope.ScopedVariants (checked_scoped_guarded_frames_preserved)
open ImageExit (Area Projected SourceAbort)

private def slotBytes : Nat := 8
private def maxFrameSize : Nat := 2 ^ 24

/-- A compatible abstract state always exists. Only a preceding store
can constrain a register at a row boundary in the abstract model. -/
theorem compatible_state (rows : List Lir) (pc : Nat) (source : Store) :
    ∃ memory, Rel source memory ∧ PreviousSlotStoreAgrees (rv64CompactedPrior rows pc) memory := by
  let previous := rv64CompactedPrior rows pc
  let reg := match previous with
    | some (.st (.slot n) _) => enc (source (.slot n))
    | _ => 0
  refine ⟨⟨fun l => enc (source l), fun _ => reg⟩, fun _ => rfl, ?_⟩
  intro n r store
  change enc (source (.slot n)) = reg
  simp only [reg, previous, store]

/-- Every compatible abstract state yields a branch in the supplied
image. Compatibility includes the prior-store agreement after compaction. -/
def AllEdges (target : Target) (rows : List Lir) (pc : Nat) (row : Lir) (source : Store)
    (reason : Failure) (origin : Int) (image : List Nat) (destination : Int) : Prop :=
  ∀ memory, Rel source memory → PreviousSlotStoreAgrees (rv64CompactedPrior rows pc) memory →
    Edge target rows pc row reason memory origin image destination

/-- A projected path with explicit caught edges and any number of open
calls. Balanced subpaths include returns, successful rows and local edges. -/
inductive OpenPath (rows : List Lir) (labels : Labels) :
    Area → List (Frame Store) → Nat → Store →
    Area → List (Frame Store) → Nat → Store → Prop where
  | balanced (trace : Projected rows labels area frames pc source stop result) :
      OpenPath rows labels area frames pc source area frames stop result
  | caught (lookup : rows[pc]? = some row) (data : DataRow row)
      (failed : lirStep row source = .abort reason)
      (handler : (scopeAt (fun i => rows[i]?) pc).target reason = some label)
      (linked : labels label = some dest) :
      OpenPath rows labels area frames pc source area frames dest source
  | descend {area : Area} (call : rows[pc]? = some (.call label)) (linked : labels label = some entry)
      (enter : Entry rows entry prologue words) (bound : words * slotBytes < maxFrameSize) :
      OpenPath rows labels area frames pc source (area.child words) (⟨pc + 1, source⟩ :: frames)
        (prologue + 1) (enterFrame scratch (callInput scratch source))
  | seq (first : OpenPath rows labels area frames pc source mid pending next updated)
      (rest : OpenPath rows labels mid pending next updated last saved stop result) :
      OpenPath rows labels area frames pc source last saved stop result

/-- Observed stack changes and decoded failure destinations. A caught
failure performs no stack write and resumes in the same frame. -/
inductive Observed (rows : List Lir) (labels : Labels) (target : Target) (origin : Int) (image : List Nat) :
    Nat → Store → Stack → Nat → Store → Stack → Prop where
  | balanced (trace : Fetched rows labels target origin image pc source stack stop result final) :
      Observed rows labels target origin image pc source stack stop result final
  | caught (lookup : rows[pc]? = some row) (failed : lirStep row source = .abort reason)
      (branches : AllEdges target rows pc row source reason origin image (target.address origin rows dest)) :
      Observed rows labels target origin image pc source stack dest source stack
  | descend (call : rows[pc]? = some (.call label)) (linked : labels label = some entry)
      (enter : Entry rows entry prologue words)
      (called : invoke target (fetch target rows image pc) (fetch target rows image prologue)
        (target.address origin rows pc) stack = some (target.address origin rows prologue, first)) :
      Observed rows labels target origin image pc source stack (prologue + 1)
        (enterFrame scratch (callInput scratch source)) first
  | seq (first : Observed rows labels target origin image pc source stack next updated mid)
      (rest : Observed rows labels target origin image next updated mid stop result final) :
      Observed rows labels target origin image pc source stack stop result final


private theorem path_facts
    (path : ScopedCallPath rows labels pc source frames stop result saved)
    (valid : validateFrames rows labels entries owner post certificate = true)
    (owned : owner pc = some active) (facts : certificate.holds pc source)
    (checked : CheckedGuardedFrames rows labels owner certificate active frames) :
    certificate.holds stop result ∧
      ∃ current, owner stop = some current ∧ CheckedGuardedFrames rows labels owner certificate current saved := by
  induction path generalizing active with
  | refl => exact ⟨facts, active, owned, checked⟩
  | step ran _ ih =>
    obtain ⟨_, live, _, owns, ok⟩ := checked_scoped_guarded_frames_preserved valid owned facts checked ran
    exact ih owns live ok

private theorem OpenPath.fetch
    (trace : OpenPath rows labels area frames pc source last saved stop result)
    (accepted : check target rows labels owner external image = true)
    (valid : validateFrames rows labels entries owner post certificate = true)
    (owned : owner pc = some active) (facts : certificate.holds pc source)
    (checked : CheckedGuardedFrames rows labels owner certificate active frames)
    (origin : Int) (stack : Stack) (same : area.matchesStack stack) (ordered : stack.sp ≤ stack.fp) :
    ScopedCallPath rows labels pc source frames stop result saved ∧
    ∃ final, Observed rows labels target origin image pc source stack stop result final ∧
      last.matchesStack final ∧ final.sp ≤ final.fp := by
  induction trace generalizing active stack with
  | balanced path =>
    obtain ⟨src, _, final, observed, agrees, sp, fp, _⟩ :=
      path.simulates_image accepted valid owned facts checked origin stack same ordered
    exact ⟨src, final, .balanced observed, agrees, by rw [sp, fp]; exact ordered⟩
  | @caught index row store reason label dest zone pending lookup data failed caught linked =>
    have edges := fun machine rel ready => checked_caught_edge accepted valid lookup data failed caught
      linked owned facts (memory := machine) rel ready origin (scratch := store) (frames := pending)
    obtain ⟨machine, rel, ready⟩ := compatible_state rows index store
    exact ⟨.step (edges machine rel ready).1 .refl, stack, .caught lookup failed
      (fun m related agreement => (edges m related agreement).2.2.2.2), same, ordered⟩
  | @descend index label entry prologue words pending store scratch zone call linked enter bound =>
    obtain ⟨src, _, _, ran, _⟩ := ImageExit.checked_call_enter accepted valid call linked enter bound
      owned facts checked origin stack scratch
    refine ⟨src, _, .descend call linked enter ran, ?_, ?_⟩
    · have pushed (s : Stack) (v : Int) : (s.push v).sp = s.sp - slotBytes := rfl
      simp only [Area.matchesStack, Stack.enter, Stack.allocate, Area.child, pushed, same.1]
      change zone.sp - slotBytes - slotBytes - (words * slotBytes : Nat) =
        zone.sp - 2 * (slotBytes : Int) - (words * slotBytes : Nat) ∧
          zone.sp - slotBytes - slotBytes = zone.sp - 2 * (slotBytes : Int)
      constructor <;> omega
    · simp only [Stack.enter, Stack.allocate]
      omega
  | seq _ _ first rest =>
    obtain ⟨initial, mid, ran, agrees, orderedMid⟩ := first owned facts checked stack same ordered
    obtain ⟨live, _, owns, ok⟩ := path_facts initial valid owned facts checked
    obtain ⟨tail, final, later, matchesFinal, finalOrder⟩ := rest owns live ok mid agrees orderedMid
    exact ⟨initial.trans tail, final, .seq ran later, matchesFinal, finalOrder⟩


/-- Carry the checked source facts and saved frame obligations across
the stack projection and any marked caught arithmetic edges. -/
theorem OpenPath.simulates_image
    (trace : OpenPath rows labels area frames pc source last saved stop result)
    (accepted : check target rows labels owner external image = true)
    (valid : validateFrames rows labels entries owner post certificate = true)
    (owned : owner pc = some active) (facts : certificate.holds pc source)
    (checked : CheckedGuardedFrames rows labels owner certificate active frames)
    (origin : Int) (stack : Stack) (same : area.matchesStack stack) (ordered : stack.sp ≤ stack.fp) :
    ScopedCallPath rows labels pc source frames stop result saved ∧ certificate.holds stop result ∧
      (∃ current, owner stop = some current ∧ CheckedGuardedFrames rows labels owner certificate current saved) ∧
      ∃ final, Observed rows labels target origin image pc source stack stop result final ∧
        last.matchesStack final ∧ final.sp ≤ final.fp := by
  obtain ⟨src, observed⟩ := trace.fetch accepted valid owned facts checked origin stack same ordered
  obtain ⟨live, current⟩ := path_facts src valid owned facts checked
  exact ⟨src, live, current, observed⟩

/-- An uncaught terminal failure, including arithmetic overflow and
division by zero, may follow balanced calls and non-returning descents.
The source discards the entire stack. Every compatible abstract state
gives the same decoded taken destination in the supplied image. -/
theorem OpenPath.then_abort {reason : Failure}
    (trace : OpenPath rows labels area frames pc source last saved stop result)
    (accepted : check target rows labels owner external image = true)
    (valid : validateFrames rows labels entries owner post certificate = true)
    (owned : owner pc = some active) (facts : certificate.holds pc source)
    (checked : CheckedGuardedFrames rows labels owner certificate active frames)
    (origin : Int) (stack : Stack) (same : area.matchesStack stack) (ordered : stack.sp ≤ stack.fp)
    (lookup : rows[stop]? = some row) (data : DataRow row) (failed : lirStep row result = .abort reason)
    (uncaught : (scopeAt (fun i => rows[i]?) stop).target reason = none)
    (reserved : labels (Rv64.trapLabel reason) = none) :
    SourceAbort rows labels reason pc source frames ∧
    (∃ final, Observed rows labels target origin image pc source stack stop result final ∧
      last.matchesStack final ∧ final.sp ≤ final.fp) ∧
    AllEdges target rows stop row result reason origin image (origin + external (Rv64.trapLabel reason)) := by
  obtain ⟨src, live, _, observed⟩ :=
    trace.simulates_image accepted valid owned facts checked origin stack same ordered
  obtain ⟨memory, related, ready⟩ := compatible_state rows stop result
  refine ⟨⟨stop, result, saved, src, fun scratch => ?_⟩, observed, ?_⟩
  · exact (checked_uncaught_edge accepted valid lookup data failed uncaught reserved live
      related ready origin (frames := saved) (scratch := scratch)).1
  · intro m rel agrees
    exact (checked_uncaught_edge accepted valid lookup data failed uncaught reserved live
      rel agrees origin (frames := saved) (scratch := result)).2

end Vesper.CodegenCallEncoding.FailureEdges

#print axioms Vesper.CodegenCallEncoding.FailureEdges.checked_failure
#print axioms Vesper.CodegenCallEncoding.FailureEdges.checked_caught_edge
#print axioms Vesper.CodegenCallEncoding.FailureEdges.checked_uncaught_edge
#print axioms Vesper.CodegenCallEncoding.FailureEdges.compatible_state
#print axioms Vesper.CodegenCallEncoding.FailureEdges.OpenPath.simulates_image
#print axioms Vesper.CodegenCallEncoding.FailureEdges.OpenPath.then_abort
