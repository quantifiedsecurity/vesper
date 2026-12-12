import CodegenFrameImage

/-! Prove RV64 image uniqueness and execute unconditional and
conditional branches from checked compacted AArch64 and x86-64 code. For an eliminated
reload, the previous slot store supplies the operand. For a retained load,
the decoded addressing mode selects the stack word. -/
namespace Vesper.CodegenCallEncoding.FrameImage
open Vesper.VerifiedCodegen Vesper.CodegenCallEncoding.FrameBytes
open Vesper.CodegenControlFlow (Labels sourceRow jump)
open Vesper.CodegenFlowValidation (program)
open Vesper.CodegenFlowValidation.CallSummaries
open Vesper.CodegenFailScope.ScopedCertificates (sourceFrameStepC)
open Vesper.CodegenFailScope.ScopedVariants (validateFrames checked_scoped_guarded_frames_preserved)

theorem checked_rv64_image_unique
    (left : checkRv64CompactedScopedImage rows labels external first = true)
    (right : checkRv64CompactedScopedImage rows labels external second = true) : first = second := by
  simp only [checkRv64CompactedScopedImage, Bool.and_eq_true, decide_eq_true_eq] at left right
  exact left.2.trans right.2.symm

theorem changed_rv64_image_rejected
    (accepted : checkRv64CompactedScopedImage rows labels external image = true)
    (different : changed ≠ image) : checkRv64CompactedScopedImage rows labels external changed = false := by
  cases verdict : checkRv64CompactedScopedImage rows labels external changed with
  | false => rfl
  | true => exact False.elim (different (checked_rv64_image_unique verdict accepted))

private def armWidth : Nat := 4
private def slotBytes : Nat := 8
private def signedLimit : Nat := 2 ^ 31
private def wordMod : Nat := 2 ^ 32

def skipLoad (rows : List Lir) (pc slot : Nat) : Bool :=
  dropsSlotReload (rv64CompactedPrior rows pc) (.ld .r0 (.slot slot))

private def branchOps (slot label : Nat) (skip : Bool) : List M :=
  if skip then [.bz label] else [.ld .r0 (.slot slot), .bz label]

private theorem compacted_branch (lookup : rows[pc]? = some (.branchZero slot label)) :
    (compactSelectedRows rows)[pc]? = some (branchOps slot label (skipLoad rows pc slot)) := by
  let prior := rv64CompactedPrior rows pc
  let load := M.ld .r0 (.slot slot)
  have keep (prev : Option M) : dropsSlotReload prev (.bz label) = false := by
    cases prev with
    | none => rfl
    | some op => cases op <;> first | rfl | rename_i loc _; cases loc <;> rfl
  rw [compactSelectedRows, compactSelectedRows_lookup lookup]
  change some (compactSlotReloadsFrom prior [load, .bz label]) =
    some (branchOps slot label (dropsSlotReload prior load))
  cases skip : dropsSlotReload prior load <;>
    simp only [compactSlotReloadsFrom, scanSlotReloads, List.foldr_cons, List.foldr_nil, skip, keep,
      branchOps, Bool.false_eq_true, ite_false, ite_true, load]

private theorem next_offset (size : M → Nat)
    (selected : (compactSelectedRows rows)[pc]? = some code) :
    offset size rows (pc + 1) = offset size rows pc + (code.map size).sum := by
  simp only [offset, List.take_add_one, selected, Option.toList_some, List.flatten_append,
    List.flatten_cons, List.flatten_nil, List.append_nil, List.map_append, List.sum_append,
    Int.natCast_add]

private theorem resolves_branch {target : Target} (linked : labels label = some dest) :
    resolved target rows labels external pc (.branchZero slot label) label =
      target.address 0 rows dest := by
  simp only [resolved, rv64ScopedAddress, linked, Option.map_some, Option.getD_some]

/-- Decode CBZ with or without its optional LDR. -/
def runArmBranch (bytes : List Nat) (site : Int) (s : Stack) (r0 : Int) : Option Int := do
  let word ← Rv64.Sem.readWordLE bytes
  match A64.decode word with
  | some (.ldr 0 base slot) =>
    if base = A64.sp then
      let branch ← Rv64.Sem.readWordLE (bytes.drop armWidth)
      a64ZeroSuccessor branch (site + armWidth) (s.mem (s.sp + (slot * slotBytes : Nat)))
    else none
  | _ => a64ZeroSuccessor word site r0

private theorem read_arm_word {word : Nat} (fits : word < 2 ^ 32) (tail : List Nat) :
    Rv64.Sem.readWordLE (A64.bytes word ++ tail) = some word := by
  have hi : word / 2 ^ 24 < 256 := by omega
  simp only [A64.bytes, List.cons_append, List.nil_append, Rv64.Sem.readWordLE,
    Nat.mod_lt _ (by decide : 0 < 256), hi, and_self, ite_true, Option.some.injEq]
  change word % 256 + 256 * (word / 256 % 256) + 65536 * (word / 65536 % 256) +
    16777216 * (word / 16777216) = word
  omega


private theorem arm_layout (address : Nat → Int) (fromWord destWord : Int) (slot label : Nat)
    (linked : address label = 0 + 4 * destWord) (skip : Bool) :
    armRow address (0 + 4 * fromWord) (branchOps slot label skip) =
      some (if skip then [.cbz 0 (destWord - fromWord)]
            else [.ldr 0 A64.sp slot, .cbz 0 (destWord - (fromWord + 1))]) := by
  have cbz (pos : Int) : armResolved address (0 + 4 * pos) (.br (.cbz 0) label) =
      some (.cbz 0 (destWord - pos)) := by
    change (if (address label - (0 + 4 * pos)) % (4:Int) = 0 then
      some (A64.Inst.cbz 0 ((address label - (0 + 4 * pos)) / 4)) else none) = _
    rw [linked, ite_eq_left (by omega)]
    congr 2
    omega
  cases skip
  · change (do
      let rest ← (do
        let inst ← armResolved address (0 + 4 * fromWord + 4) (.br (.cbz 0) label)
        return [inst])
      return (A64.Inst.ldr 0 A64.sp slot :: rest)) = _
    rw [show (0:Int) + 4 * fromWord + 4 = 0 + 4 * (fromWord + 1) by omega, cbz]
    rfl
  · change (do
      let inst ← armResolved address (0 + 4 * fromWord) (.br (.cbz 0) label)
      return [inst]) = _
    rw [cbz]
    rfl


theorem checked_arm_branch
    (accepted : check .arm rows labels owner external image = true)
    (lookup : rows[pc]? = some (.branchZero slot label)) (linked : labels label = some dest)
    (origin : Int) (stack : Stack) (r0 value : Int)
    (current : stack.mem (stack.sp + (slot * slotBytes : Nat)) = value)
    (cached : skipLoad rows pc slot = true → r0 = value) :
    runArmBranch (fetch .arm rows image pc) (Target.arm.address origin rows pc) stack r0 =
      some (Target.arm.address origin rows (if value = 0 then dest else pc + 1)) := by
  obtain ⟨code, placed, bytes, decodes⟩ := checked_arm_row accepted lookup
  have layout := arm_layout (resolved .arm rows labels external pc (.branchZero slot label))
    (offset a64Words rows pc) (offset a64Words rows dest) slot label
    (resolves_branch linked) (skipLoad rows pc slot)
  have selected := compacted_branch lookup
  rw [selected, Option.getD_some] at placed
  have same := Option.some.inj (placed.symm.trans layout)
  subst code
  have step := next_offset a64Words selected
  change runArmBranch _ (origin + 4 * offset a64Words rows pc) stack r0 =
    some (origin + 4 * offset a64Words rows (if value = 0 then dest else pc + 1))
  cases skip : skipLoad rows pc slot <;> rw [skip] at bytes decodes step
  · let load := A64.Inst.ldr 0 A64.sp slot
    let cbz := A64.Inst.cbz 0 (offset a64Words rows dest - (offset a64Words rows pc + 1))
    have first := decodes load (by simp [load])
    have second := decodes cbz (by simp [cbz])
    change offset a64Words rows (pc + 1) = offset a64Words rows pc + (2:Nat) at step
    change _ = A64.bytes (A64.encode load) ++ (A64.bytes (A64.encode cbz) ++ []) at bytes
    rw [bytes]
    simp only [runArmBranch, read_arm_word first.1, first.2, Option.bind_eq_bind, Option.bind_some]
    change (do
      let branch ← Rv64.Sem.readWordLE (A64.bytes (A64.encode cbz) ++ [])
      a64ZeroSuccessor branch (origin + 4 * offset a64Words rows pc + 4)
        (stack.mem (stack.sp + (slot * slotBytes : Nat)))) = _
    rw [current, read_arm_word second.1]
    simp only [Option.bind_eq_bind, Option.bind_some, a64ZeroSuccessor, second.2]
    change some (origin + 4 * offset a64Words rows pc + 4 + 4 *
      (if value = 0 then offset a64Words rows dest - (offset a64Words rows pc + 1) else 1)) = _
    congr 1
    split <;> omega
  · let cbz := A64.Inst.cbz 0 (offset a64Words rows dest - offset a64Words rows pc)
    have first := decodes cbz (by simp [cbz])
    change offset a64Words rows (pc + 1) = offset a64Words rows pc + (1:Nat) at step
    change _ = A64.bytes (A64.encode cbz) ++ [] at bytes
    rw [bytes, cached skip]
    simp only [runArmBranch, read_arm_word first.1, first.2, Option.bind_eq_bind, Option.bind_some]
    change a64ZeroSuccessor (A64.encode cbz) (origin + 4 * offset a64Words rows pc) value = _
    simp only [a64ZeroSuccessor, first.2]
    change some (origin + 4 * offset a64Words rows pc + 4 *
      (if value = 0 then offset a64Words rows dest - offset a64Words rows pc else 1)) = _
    congr 1
    split <;> omega


private def signed32 (field : Nat) : Int :=
  if field < signedLimit then field else (field : Int) - wordMod

private theorem rel32_signed (delta : Int) (fits : -(signedLimit:Int) ≤ delta ∧ delta < signedLimit) :
    signed32 (X64.rel32 delta) = delta := by
  unfold signed32 X64.rel32 signedLimit wordMod at *
  split <;> omega

private def xJumpZero (cc field : Nat) (stop value : Int) : Option Int :=
  if cc = X64.JE then some (stop + (if value = 0 then signed32 field else 0))
  else none

private def xBranchFuel : Nat := 3
private def xPairSize : Nat := (X64.encode (.alu .test 0 0)).length + (X64.Br.jcc X64.JE).size
private theorem x_pair_size : xPairSize = 9 := rfl

/-- Decode up to three instructions. The JE displacement is relative to
the byte after the branch and the RSP displacement is signed. -/
def runXBranch (bytes : List Nat) (site : Int) (stack : Stack) (r0 : Int) : Option Int :=
  match X64.decodeAll xBranchFuel bytes with
  | some [.alu .test 0 0, .jcc cc field] => xJumpZero cc field (site + bytes.length) r0
  | some [.load 0 .rsp disp, .alu .test 0 0, .jcc cc field] =>
    xJumpZero cc field (site + bytes.length) (stack.mem (stack.sp + signed32 disp))
  | _ => none

private def xLoad (slot : Nat) := X64.Inst.load 0 .rsp (slot * slotBytes)

private def xBranchSize (slot : Nat) (skip : Bool) : Nat :=
  if skip then xPairSize else (X64.encode (xLoad slot)).length + xPairSize

private theorem x_width (slot label : Nat) (win skip : Bool) :
    ((branchOps slot label skip).map (x64Bytes win 0)).sum = xBranchSize slot skip := by
  cases skip
  · change ((X64.encode (xLoad slot)).length + 0) + 9 = (X64.encode (xLoad slot)).length + 9
    rfl
  · rfl

private def xCodeFor (slot : Nat) (skip : Bool) (delta : Int) : List X64.Inst :=
  let pair := [X64.Inst.alu .test 0 0, .jcc X64.JE (X64.rel32 delta)]
  if skip then pair else xLoad slot :: pair

private theorem x_layout (address : Nat → Int) (site target : Int) (win : Bool) (frame slot label : Nat)
    (linked : address label = target) (skip : Bool)
    (placed : xRow address site win frame (branchOps slot label skip) = some code) :
    let delta := target - (site + xBranchSize slot skip)
    code = xCodeFor slot skip delta ∧ -(signedLimit:Int) ≤ delta ∧ delta < signedLimit := by
  have branch (pos : Int) : xResolved address pos (.br (.jcc X64.JE) label) =
      (if -(signedLimit:Int) ≤ target - (pos + 6) ∧ target - (pos + 6) < signedLimit then
        some (.jcc X64.JE (X64.rel32 (target - (pos + 6)))) else none) := by
    rw [← linked]
    rfl
  dsimp only
  cases skip
  · change (do
      let rest ← (do
        let final ← (do
          let jump ← xResolved address (site + (X64.encode (xLoad slot)).length + 3) (.br (.jcc X64.JE) label)
          return [jump])
        return (X64.Inst.alu .test 0 0 :: final))
      return (xLoad slot :: rest)) = some code at placed
    rw [branch, show site + (X64.encode (xLoad slot)).length + 3 + 6 = site + xBranchSize slot false by
      simp only [xBranchSize, x_pair_size, Bool.false_eq_true, ite_false]; omega] at placed
    split at placed
    next fits => exact ⟨(Option.some.inj placed).symm, fits⟩
    contradiction
  · change (do
      let final ← (do
        let jump ← xResolved address (site + 3) (.br (.jcc X64.JE) label)
        return [jump])
      return (X64.Inst.alu .test 0 0 :: final)) = some code at placed
    rw [branch, show site + 3 + 6 = site + xBranchSize slot true by
      simp only [xBranchSize, x_pair_size, ite_true]; omega] at placed
    split at placed
    next fits => exact ⟨(Option.some.inj placed).symm, fits⟩
    contradiction


private theorem x_checked (accepted : check (.x86 win) rows labels owner external image = true)
    (lookup : rows[pc]? = some (.branchZero slot label)) (linked : labels label = some dest) :
    let bytes := fetch (.x86 win) rows image pc
    let delta := offset (x64Bytes win 0) rows dest - offset (x64Bytes win 0) rows (pc + 1)
    let skip := skipLoad rows pc slot
    X64.decodeAll xBranchFuel bytes = some (xCodeFor slot skip delta) ∧
    offset (x64Bytes win 0) rows pc + bytes.length = offset (x64Bytes win 0) rows (pc + 1) ∧
    -(signedLimit:Int) ≤ delta ∧ delta < signedLimit := by
  have checked := (checked_row accepted lookup).1
  simp only [instructionsMatch] at checked
  split at checked
  next code placed =>
    simp only [Bool.and_eq_true] at checked
    have bytes := of_decide_eq_true checked.2
    have selected := compacted_branch lookup
    have step := next_offset (x64Bytes win 0) selected
    rw [x_width] at step
    rw [selected, Option.getD_some] at placed
    obtain ⟨same, fits⟩ := x_layout _ _ ((Target.x86 win).address 0 rows dest) win _ slot label
      (resolves_branch linked) _ placed
    have addr (idx : Nat) : (Target.x86 win).address 0 rows idx = offset (x64Bytes win 0) rows idx :=
      Int.zero_add _
    rw [addr, addr, ← step] at same fits
    dsimp only
    refine ⟨?_, ?_, fits⟩
    · rw [bytes, ← same]
      exact X64.decodeAll_encodeAll code (fun i hi =>
        of_decide_eq_true (List.all_eq_true.mp checked.1 i hi)) _ (by
          rw [same]; unfold xCodeFor; split <;> simp [xBranchFuel])
    · rw [bytes, same]
      generalize offset (x64Bytes win 0) rows dest - offset (x64Bytes win 0) rows (pc + 1) = delta
      rw [step]
      cases skipLoad rows pc slot
      · simp only [xCodeFor, xBranchSize, Bool.false_eq_true, ite_false,
          List.flatMap_cons, List.length_append]
        rfl
      · rfl
  contradiction


theorem checked_x86_branch
    (accepted : check (.x86 win) rows labels owner external image = true)
    (lookup : rows[pc]? = some (.branchZero slot label)) (linked : labels label = some dest)
    (origin : Int) (stack : Stack) (r0 value : Int)
    (current : stack.mem (stack.sp + (slot * slotBytes : Nat)) = value)
    (cached : skipLoad rows pc slot = true → r0 = value)
    (disp : skipLoad rows pc slot = false → slot * slotBytes < signedLimit) :
    runXBranch (fetch (.x86 win) rows image pc) ((Target.x86 win).address origin rows pc) stack r0 =
      some ((Target.x86 win).address origin rows (if value = 0 then dest else pc + 1)) := by
  obtain ⟨decoded, step, fits⟩ := x_checked accepted lookup linked
  have signed := rel32_signed _ fits
  change runXBranch _ (origin + offset (x64Bytes win 0) rows pc) stack r0 =
    some (origin + offset (x64Bytes win 0) rows (if value = 0 then dest else pc + 1))
  rw [runXBranch, decoded]
  cases skip : skipLoad rows pc slot
  · have pos : signed32 (slot * slotBytes) = (slot * slotBytes : Nat) := by
      rw [signed32, ite_eq_left (disp skip)]
    simp only [xCodeFor, Bool.false_eq_true, ite_false, xLoad, xJumpZero, ite_true, pos, current,
      signed, Option.some.injEq]
    split <;> omega
  · simp only [xCodeFor, ite_true, xJumpZero, cached skip, signed, Option.some.injEq]
    split <;> omega


def runBranch (target : Target) (bytes : List Nat) (site : Int) (stack : Stack) (r0 : Int) :
    Option Int :=
  match target with
  | .arm => runArmBranch bytes site stack r0
  | .x86 _ => runXBranch bytes site stack r0

/-- A checked image executes the scoped source conditional, including
the optimized form that retains R0 from a preceding store. The only
extra displacement bound is for a retained signed x86 memory operand.
No branch displacement, decoded instruction or successor is assumed. -/
theorem checked_scoped_branch
    (accepted : check target rows labels owner external image = true)
    (valid : validateFrames rows labels entries owner post certificate = true)
    (lookup : rows[pc]? = some (.branchZero slot label)) (linked : labels label = some dest)
    (owned : owner pc = some active) (before : certificate.holds pc source)
    (framesOk : CheckedGuardedFrames rows labels owner certificate active frames)
    (related : Rel source memory) (ready : PreviousSlotStoreAgrees (rv64CompactedPrior rows pc) memory)
    (origin : Int) (stack : Stack)
    (placed : stack.mem (stack.sp + (slot * slotBytes : Nat)) = memory.mem (.slot slot))
    (disp : ∀ win, target = .x86 win → skipLoad rows pc slot = false → slot * slotBytes < signedLimit) :
    let next := if source (.slot slot) = 0 then dest else pc + 1
    sourceFrameStepC (program rows labels) pc scratch source frames = (.next next source, frames) ∧
      next < rows.length ∧ owner next = some active ∧ certificate.holds next source ∧
      runBranch target (fetch target rows image pc) (target.address origin rows pc) stack
        (memory.reg .r0) = some (target.address origin rows next) := by
  have frameValid : validateGuardedFrameProgram rows labels entries owner post certificate = true := by
    simp only [validateFrames, Bool.and_eq_true] at valid
    exact valid.1
  let next := if source (.slot slot) = 0 then dest else pc + 1
  have unscoped : sourceRow labels pc (.branchZero slot label) source = .next next source := by
    by_cases zero : source (.slot slot) = 0 <;> simp [next, sourceRow, zero, jump, linked]
  have step : sourceFrameStepC (program rows labels) pc scratch source frames =
      (.next next source, frames) := by
    simp [sourceFrameStepC, program, lookup, Vesper.CodegenFailScope.sourceScopedFrameRow,
      Vesper.CodegenFailScope.sourceRowC, unscoped, Vesper.CodegenControlFlow.Calls.advanceFrame]
  have node := guarded_frame_lookup frameValid lookup
  obtain ⟨bound, sameOwner⟩ := local_edge_topology node.1 unscoped
  have preserved := (checked_scoped_guarded_frames_preserved valid owned before framesOk step).2.1
  refine ⟨step, bound, sameOwner.trans owned, preserved, ?_⟩
  have boolean : InRange .bool (source (.slot slot)) := (guarded_frame_node_operands node.2 before).1
  have encoded : memory.mem (.slot slot) = source (.slot slot) := by
    rcases boolean with ⟨low, high⟩
    simp only [Kind.lo, Kind.hi] at low high
    exact (related _).trans (Int.emod_eq_of_lt low (by unfold W; omega))
  have cached : skipLoad rows pc slot = true → memory.reg .r0 = source (.slot slot) := by
    intro skip
    have stored : setReg memory .r0 (memory.mem (.slot slot)) = memory :=
      Res.ok.inj (droppedSlotReload_preserves (op := .ld .r0 (.slot slot)) skip ready)
    exact (congrArg (fun m => m.reg .r0) stored).symm.trans encoded
  cases target with
  | arm => exact checked_arm_branch accepted lookup linked origin stack _ _ (placed.trans encoded) cached
  | x86 win =>
    exact checked_x86_branch accepted lookup linked origin stack _ _ (placed.trans encoded)
      cached (disp win rfl)


def runJump (target : Target) (bytes : List Nat) (site : Int) : Option Int :=
  match target with
  | .arm => do
    let word ← Rv64.Sem.readWordLE bytes
    match A64.decode word with
    | some (.b displacement) => some (site + armWidth * displacement)
    | _ => none
  | .x86 _ =>
    match X64.decodeAll 1 bytes with
    | some [.jmp field] => some (site + bytes.length + signed32 field)
    | _ => none

private theorem jump_ops {rows : List Lir} {pc label : Nat} (lookup : rows[pc]? = some (.jump label)) :
    (compactSelectedRows rows)[pc]? = some [.jmp label] := by
  rw [compactSelectedRows, compactSelectedRows_lookup lookup]
  change some (scanSlotReloads (rv64CompactedPrior rows pc) [.jmp label]).2 = _
  cases rv64CompactedPrior rows pc with
  | none => rfl
  | some op => cases op <;> first | rfl | rename_i loc _; cases loc <;> rfl

private theorem x_jump_layout (address : Nat → Int) (site target : Int) (win : Bool) (frame label : Nat)
    (linked : address label = target)
    (placed : xRow address site win frame [.jmp label] = some code) :
    let delta := target - (site + X64.Br.jmp.size)
    code = [.jmp (X64.rel32 delta)] ∧ -(signedLimit:Int) ≤ delta ∧ delta < signedLimit := by
  let delta := target - (site + X64.Br.jmp.size)
  have branch : xResolved address site (.br .jmp label) =
      (if -(signedLimit:Int) ≤ delta ∧ delta < signedLimit then
        some (.jmp (X64.rel32 delta)) else none) := by
    subst target
    rfl
  change (do
    let inst ← xResolved address site (.br .jmp label)
    return [inst]) = some code at placed
  rw [branch] at placed
  split at placed
  next fits => exact ⟨(Option.some.inj placed).symm, fits⟩
  contradiction

private theorem arm_jump_layout (address : Nat → Int) (pos destWord : Int) (label : Nat)
    (linked : address label = 0 + 4 * destWord) :
    armRow address (0 + 4 * pos) [.jmp label] = some [.b (destWord - pos)] := by
  have branch : armResolved address (0 + 4 * pos) (.br .b label) = some (.b (destWord - pos)) := by
    change (if (address label - (0 + 4 * pos)) % (4:Int) = 0 then
      some (A64.Inst.b ((address label - (0 + 4 * pos)) / 4)) else none) = _
    rw [linked, ite_eq_left (by omega)]
    congr 2
    omega
  change (do
    let inst ← armResolved address (0 + 4 * pos) (.br .b label)
    return [inst]) = _
  rw [branch]
  rfl


theorem checked_jump
    (accepted : check target rows labels owner external image = true)
    (lookup : rows[pc]? = some (.jump label)) (linked : labels label = some dest) (origin : Int) :
    runJump target (fetch target rows image pc) (target.address origin rows pc) =
      some (target.address origin rows dest) := by
  have selected := jump_ops lookup
  have address : resolved target rows labels external pc (.jump label) label = target.address 0 rows dest := by
    simp only [resolved, rv64ScopedAddress, linked, Option.map_some, Option.getD_some]
  cases target with
  | arm =>
    obtain ⟨code, placed, bytes, decodes⟩ := checked_arm_row accepted lookup
    rw [selected, Option.getD_some] at placed
    have layout := arm_jump_layout _ (offset a64Words rows pc) (offset a64Words rows dest) label address
    have same := Option.some.inj (placed.symm.trans layout)
    subst code
    let op := A64.Inst.b (offset a64Words rows dest - offset a64Words rows pc)
    have decoded := decodes op (by simp [op])
    change _ = A64.bytes (A64.encode op) ++ [] at bytes
    rw [bytes]
    simp only [runJump, read_arm_word decoded.1, Option.bind_eq_bind, Option.bind_some, decoded.2]
    change some (origin + 4 * offset a64Words rows pc + 4 *
      (offset a64Words rows dest - offset a64Words rows pc)) = some (origin + 4 * offset a64Words rows dest)
    congr 1
    omega
  | x86 win =>
    obtain ⟨code, placed, bytes, decodes⟩ := checked_x86_row accepted lookup
    rw [selected, Option.getD_some] at placed
    obtain ⟨same, fits⟩ := x_jump_layout _ _ _ win _ label address placed
    subst code
    rw [runJump]
    rw [show [X64.Inst.jmp _].length = 1 by rfl] at decodes
    simp only [decodes, rel32_signed _ fits]
    simp only [bytes, List.flatMap_cons, List.flatMap_nil, List.length_append, List.length_nil,
      Nat.add_zero]
    have width (field : Nat) : (X64.encode (.jmp field)).length = X64.Br.jmp.size := rfl
    rw [width]
    simp only [Target.address, Option.some.injEq]
    omega


/-- The source jump, owner, guarded facts and concrete branch destination
agree for an accepted image. A jump preserves the operand store. -/
theorem checked_scoped_jump
    (accepted : check target rows labels owner external image = true)
    (valid : validateFrames rows labels entries owner post certificate = true)
    (lookup : rows[pc]? = some (.jump label)) (linked : labels label = some dest)
    (owned : owner pc = some active) (before : certificate.holds pc source)
    (framesOk : CheckedGuardedFrames rows labels owner certificate active frames) (origin : Int) :
    sourceFrameStepC (program rows labels) pc scratch source frames = (.next dest source, frames) ∧
      dest < rows.length ∧ owner dest = some active ∧ certificate.holds dest source ∧
      runJump target (fetch target rows image pc) (target.address origin rows pc) =
        some (target.address origin rows dest) := by
  have frameValid : validateGuardedFrameProgram rows labels entries owner post certificate = true := by
    simp only [validateFrames, Bool.and_eq_true] at valid
    exact valid.1
  have unscoped : sourceRow labels pc (.jump label) source = .next dest source := by
    simp [sourceRow, jump, linked]
  have step : sourceFrameStepC (program rows labels) pc scratch source frames =
      (.next dest source, frames) := by
    simp [sourceFrameStepC, program, lookup, Vesper.CodegenFailScope.sourceScopedFrameRow,
      Vesper.CodegenFailScope.sourceRowC, unscoped, Vesper.CodegenControlFlow.Calls.advanceFrame]
  obtain ⟨bound, sameOwner⟩ := local_edge_topology (guarded_frame_lookup frameValid lookup).1 unscoped
  have preserved := (checked_scoped_guarded_frames_preserved valid owned before framesOk step).2.1
  exact ⟨step, bound, sameOwner.trans owned, preserved, checked_jump accepted lookup linked origin⟩

end Vesper.CodegenCallEncoding.FrameImage

#print axioms Vesper.CodegenCallEncoding.FrameImage.checked_rv64_image_unique
#print axioms Vesper.CodegenCallEncoding.FrameImage.changed_rv64_image_rejected
#print axioms Vesper.CodegenCallEncoding.FrameImage.checked_arm_branch
#print axioms Vesper.CodegenCallEncoding.FrameImage.checked_x86_branch
#print axioms Vesper.CodegenCallEncoding.FrameImage.checked_scoped_branch
#print axioms Vesper.CodegenCallEncoding.FrameImage.checked_jump
#print axioms Vesper.CodegenCallEncoding.FrameImage.checked_scoped_jump
