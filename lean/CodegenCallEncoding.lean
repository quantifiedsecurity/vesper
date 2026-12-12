import CodegenFlowValidation
import CodegenFailScope
import CodegenA64Encoding
import CodegenRv64Semantics
import CodegenX64Encoding

/-! Resolve certified calls and conditional branches in the row-order
layout. Addresses include the instruction lengths through each branch site. -/
namespace Vesper.CodegenCallEncoding
open Vesper.VerifiedCodegen Vesper.CodegenFlowValidation.CallSummaries
open Vesper.CodegenFlowValidation (program)
open Vesper.CodegenControlFlow (sourceRow jump)
open Vesper.CodegenControlFlow.Calls (sourceFrameStep callInput resumeSource enterFrame)

def rowOffset (size : M → Nat) (rows : List Lir) (pc : Nat) : Int :=
  (((rows.take pc).flatMap select).map size).sum

def a64Words (instruction : M) : Nat := (A64.emit instruction).length
def rv64Bytes (instruction : M) : Nat := 4 * (Rv64.emit instruction).length
def x64Bytes (win : Bool) (frame : Nat) (instruction : M) : Nat := X64.size (X64.emit win frame instruction)

private theorem rowOffset_next (size : M → Nat) (lookup : rows[pc]? = some row) :
    rowOffset size rows (pc + 1) = rowOffset size rows pc + ((select row).map size).sum := by
  simp [rowOffset, List.take_add_one, lookup]

private theorem rv64_row_aligned (rows : List Lir) (pc : Nat) :
    rowOffset rv64Bytes rows pc % 2 = 0 := by
  unfold rowOffset
  generalize (rows.take pc).flatMap select = instructions
  induction instructions with
  | nil => rfl
  | cons instruction rest ih =>
    simp only [List.map_cons, List.sum_cons, rv64Bytes] at *
    omega

/-- The three link addresses saved by the selected call sequences coincide
with the machine address of the next row. AArch64 row offsets count words. -/
theorem selected_call_return_addresses (lookup : rows[pc]? = some (.call label))
    (win : Bool) (frame : Nat) :
    4 * rowOffset a64Words rows pc + 4 = 4 * rowOffset a64Words rows (pc + 1) ∧
    rowOffset rv64Bytes rows pc + 8 = rowOffset rv64Bytes rows (pc + 1) ∧
    rowOffset (x64Bytes win frame) rows pc + 5 = rowOffset (x64Bytes win frame) rows (pc + 1) := by
  rw [rowOffset_next a64Words lookup, rowOffset_next rv64Bytes lookup,
    rowOffset_next (x64Bytes win frame) lookup]
  have a64 : ((select (.call label)).map a64Words).sum = 1 := rfl
  have rv64 : ((select (.call label)).map rv64Bytes).sum = 8 := rfl
  have x64 : ((select (.call label)).map (x64Bytes win frame)).sum = 5 := rfl
  rw [a64, rv64, x64]
  refine ⟨?_, rfl, rfl⟩
  omega

/-- The emitted call sequences decode at the assigned row addresses. -/
def CallEncodingsAt (rows : List Lir) (owner : Nat → Option Nat)
    (pc callee label : Nat) (win : Bool) (frame : Nat) : Prop :=
    let a64PC := rowOffset a64Words rows pc
    let a64Target := rowOffset a64Words rows callee
    let rv64PC := rowOffset rv64Bytes rows pc
    let rv64Target := rowOffset rv64Bytes rows callee
    let x64PC := rowOffset (x64Bytes win frame) rows pc
    let x64Target := rowOffset (x64Bytes win frame) rows callee
    let a64Call := A64.Inst.bl (a64Target - a64PC)
    let rv64High := Rv64.Inst.auipc Rv64.ra (Rv64.hiOf (rv64Target - rv64PC))
    let rv64Low := Rv64.Inst.jalr Rv64.ra Rv64.ra (Rv64.loOf (rv64Target - rv64PC))
    let x64Field := X64.rel32 (x64Target - (x64PC + 5))
    let x64Call := X64.Inst.call x64Field
    let x64Displacement : Int := if x64Field < 2 ^ 31 then x64Field else (x64Field : Int) - 2 ^ 32
    let rv64Address := rv64PC + Rv64.hiOf (rv64Target - rv64PC) * 4096 + Rv64.loOf (rv64Target - rv64PC)
    callee < rows.length ∧ owner callee = some callee ∧
      ((select (.call label)).flatMap A64.emit = [.br .bl label] ∧
        A64.decode (A64.encode a64Call) = some a64Call ∧
        4 * a64PC + 4 * (a64Target - a64PC) = 4 * a64Target) ∧
      ((select (.call label)).flatMap Rv64.emit = [.farHi Rv64.ra label, .farLo Rv64.ra label] ∧
        Rv64.decode (Rv64.encode rv64High) = some rv64High ∧
        Rv64.decode (Rv64.encode rv64Low) = some rv64Low ∧
        rv64Address - rv64Address % 2 = rv64Target) ∧
      ((select (.call label)).flatMap (X64.emit win frame) = [.br .call label] ∧
        X64.decode (X64.encode x64Call) = some (x64Call, []) ∧
        x64PC + 5 + x64Displacement = x64Target)

private theorem resolved_call_encodings (label : Nat)
    (inBounds : callee < rows.length) (belongs : owner callee = some callee)
    (a64Reach : A64.Fits 25 (rowOffset a64Words rows callee - rowOffset a64Words rows pc))
    (rv64Reach : let hi := Rv64.hiOf (rowOffset rv64Bytes rows callee - rowOffset rv64Bytes rows pc);
      -2 ^ 19 ≤ hi ∧ hi < 2 ^ 19)
    (x64Reach : let diff := rowOffset (x64Bytes win frame) rows callee - (rowOffset (x64Bytes win frame) rows pc + 5);
      -2 ^ 31 ≤ diff ∧ diff < 2 ^ 31) :
    CallEncodingsAt rows owner pc callee label win frame := by
  have a64 := A64.selected_call_at label _ _ a64Reach
  have rv64 := Rv64.selected_call_at label _ _ rv64Reach (rv64_row_aligned rows callee)
  have x64 := X64.selected_call_at win frame label _ _ x64Reach
  exact ⟨inBounds, belongs, a64, rv64, x64⟩


theorem checked_call_encodings
    (valid : validateFrameProgram rows labels entries owner certificate = true)
    (lookup : rows[pc]? = some (.call label)) (linked : labels label = some callee)
    (a64Reach : A64.Fits 25 (rowOffset a64Words rows callee - rowOffset a64Words rows pc))
    (rv64Reach : let hi := Rv64.hiOf (rowOffset rv64Bytes rows callee - rowOffset rv64Bytes rows pc);
      -2 ^ 19 ≤ hi ∧ hi < 2 ^ 19)
    (x64Reach : let diff := rowOffset (x64Bytes win frame) rows callee - (rowOffset (x64Bytes win frame) rows pc + 5);
      -2 ^ 31 ≤ diff ∧ diff < 2 ^ 31) :
    CallEncodingsAt rows owner pc callee label win frame := by
  have topology := call_edge_topology valid lookup linked
  exact resolved_call_encodings (label := label) topology.1 topology.2.1 a64Reach rv64Reach x64Reach

theorem checked_guarded_call_encodings
    (valid : validateGuardedFrameProgram rows labels entries owner post certificate = true)
    (lookup : rows[pc]? = some (.call label)) (linked : labels label = some callee)
    (a64Reach : A64.Fits 25 (rowOffset a64Words rows callee - rowOffset a64Words rows pc))
    (rv64Reach : let hi := Rv64.hiOf (rowOffset rv64Bytes rows callee - rowOffset rv64Bytes rows pc);
      -2 ^ 19 ≤ hi ∧ hi < 2 ^ 19)
    (x64Reach : let diff := rowOffset (x64Bytes win frame) rows callee - (rowOffset (x64Bytes win frame) rows pc + 5);
      -2 ^ 31 ≤ diff ∧ diff < 2 ^ 31) :
    CallEncodingsAt rows owner pc callee label win frame := by
  have topology := guarded_call_edge_topology valid lookup linked
  exact resolved_call_encodings (label := label) topology.1 topology.2.1 a64Reach rv64Reach x64Reach

/-- A guarded call establishes the certified callee state at the row reached
by the decoded call. Its saved link addresses all denote the continuation
row pushed by the abstract step. -/
theorem checked_guarded_call_layout
    (valid : validateGuardedFrameProgram rows labels entries owner post certificate = true)
    (lookup : rows[pc]? = some (.call label)) (linked : labels label = some callee)
    (before : certificate.holds pc caller)
    (a64Reach : A64.Fits 25 (rowOffset a64Words rows callee - rowOffset a64Words rows pc))
    (rv64Reach : let hi := Rv64.hiOf (rowOffset rv64Bytes rows callee - rowOffset rv64Bytes rows pc);
      -2 ^ 19 ≤ hi ∧ hi < 2 ^ 19)
    (x64Reach : let diff := rowOffset (x64Bytes win frame) rows callee - (rowOffset (x64Bytes win frame) rows pc + 5);
      -2 ^ 31 ≤ diff ∧ diff < 2 ^ 31) :
    sourceFrameStep (program rows labels) pc scratch caller frames =
        (.next callee (callInput scratch caller), ⟨pc + 1, caller⟩ :: frames) ∧
    certificate.holds callee (callInput scratch caller) ∧
    CallEncodingsAt rows owner pc callee label win frame ∧
    4 * rowOffset a64Words rows pc + 4 = 4 * rowOffset a64Words rows (pc + 1) ∧
    rowOffset rv64Bytes rows pc + 8 = rowOffset rv64Bytes rows (pc + 1) ∧
    rowOffset (x64Bytes win frame) rows pc + 5 = rowOffset (x64Bytes win frame) rows (pc + 1) := by
  obtain ⟨step, calleeState⟩ := validated_guarded_call_enters valid lookup linked before
  exact ⟨step, calleeState, checked_guarded_call_encodings valid lookup linked a64Reach rv64Reach x64Reach,
    selected_call_return_addresses lookup win frame⟩

private def a64InstructionBytes : Int := 4
private def x64StackWordBytes : Int := 8

/-- The decoded branch writes the next instruction address to LR. -/
def runA64Call (word : Nat) (address : Int) : Option (Int × Int) :=
  match A64.decode word with
  | some (.bl delta) =>
    some (address + a64InstructionBytes * delta, address + a64InstructionBytes)
  | _ => none

/-- The decoded near call pushes its return address to the addressed stack word. -/
def runX64Call (bytes : List Nat) (address stack : Int)
    (memory : Int → Int) : Option (Int × Int × (Int → Int)) :=
  match X64.decode bytes with
  | some (.call field, []) =>
    let displacement : Int := if field < 2 ^ 31 then field else (field : Int) - 2 ^ 32
    let continuation := address + X64.Br.size .call
    let nextStack := stack - x64StackWordBytes
    some (continuation + displacement, nextStack,
      fun location => if location = nextStack then continuation else memory location)
  | _ => none

/-- At independently relocated text addresses, both selected calls reach the
certified callee and save the address of the source continuation. -/
theorem checked_guarded_a64_x64_call_simulates
    (valid : validateGuardedFrameProgram rows labels entries owner post certificate = true)
    (lookup : rows[pc]? = some (.call label)) (linked : labels label = some callee)
    (before : certificate.holds pc caller) (win : Bool) (frame : Nat)
    (a64Origin x64Origin stack : Int) (memory : Int → Int)
    (a64Reach : A64.Fits 25 (rowOffset a64Words rows callee - rowOffset a64Words rows pc))
    (x64Reach : let diff := rowOffset (x64Bytes win frame) rows callee -
        (rowOffset (x64Bytes win frame) rows pc + X64.Br.size .call);
      -2 ^ 31 ≤ diff ∧ diff < 2 ^ 31) :
    let a64PC := rowOffset a64Words rows pc
    let a64Target := rowOffset a64Words rows callee
    let x64PC := rowOffset (x64Bytes win frame) rows pc
    let x64Target := rowOffset (x64Bytes win frame) rows callee
    let continuation := x64Origin + rowOffset (x64Bytes win frame) rows (pc + 1)
    let delta := x64Target - (x64PC + X64.Br.size .call)
    sourceFrameStep (program rows labels) pc scratch caller frames =
      (.next callee (callInput scratch caller), ⟨pc + 1, caller⟩ :: frames) ∧
    certificate.holds callee (callInput scratch caller) ∧
    ((select (.call label)).flatMap A64.emit = [.br .bl label]) ∧
    ((select (.call label)).flatMap (X64.emit win frame) = [.br .call label]) ∧
    runA64Call (A64.encode (.bl (a64Target - a64PC)))
      (a64Origin + a64InstructionBytes * a64PC) =
      some (a64Origin + a64InstructionBytes * a64Target,
        a64Origin + a64InstructionBytes * rowOffset a64Words rows (pc + 1)) ∧
    runX64Call (X64.encode (.call (X64.rel32 delta))) (x64Origin + x64PC) stack memory =
      some (x64Origin + x64Target, stack - x64StackWordBytes,
        fun location => if location = stack - x64StackWordBytes then continuation else memory location) := by
  obtain ⟨step, calleeState⟩ := validated_guarded_call_enters valid lookup linked before
  obtain ⟨a64Selected, a64Decode, a64Address⟩ := A64.selected_call_at label _ _ a64Reach
  obtain ⟨x64Selected, x64Decode, x64Address⟩ := X64.selected_call_at win frame label _ _ x64Reach
  obtain ⟨a64Next, _, x64Next⟩ := selected_call_return_addresses lookup win frame
  refine ⟨step, calleeState, a64Selected, x64Selected, ?_, ?_⟩
  · simp only [runA64Call, a64Decode, a64InstructionBytes, Int.add_assoc, a64Address, a64Next]
  · have width : (X64.Br.size .call : Int) = 5 := rfl
    rw [width, runX64Call, x64Decode]
    simp only [width, Int.add_assoc]
    rw [← Int.add_assoc (rowOffset (x64Bytes win frame) rows pc) 5, x64Address, x64Next]

/-- Execute the two words selected for an RV64 far call. -/
def runRv64Call (base : Int) (upper lower : Nat) (state : Rv64.Sem.St) : Option Rv64.Sem.St := do
  let next ← Rv64.Sem.exec base (← Rv64.decode upper) state
  Rv64.Sem.exec base (← Rv64.decode lower) next

private theorem rv64_call_simulates_at
    (valid : validateGuardedFrameProgram rows labels entries owner post certificate = true)
    (lookup : rows[pc]? = some (.call label)) (linked : labels label = some callee)
    (before : certificate.holds pc caller) (state : Rv64.Sem.St) (base : Int)
    (destination continuation : Int) (targetAligned : destination % 2 = 0)
    (atCall : state.pc + 8 = continuation)
    (baseAligned : base % 2 = 0)
    (targetWord : Rv64.Sem.Word (base + destination))
    (linkWord : Rv64.Sem.Word (base + continuation))
    (reachable : let hi := Rv64.hiOf (destination - state.pc);
      -2 ^ 19 ≤ hi ∧ hi < 2 ^ 19) :
    let offset := destination - state.pc
    let upper := Rv64.encode (.auipc Rv64.ra (Rv64.hiOf offset))
    let lower := Rv64.encode (.jalr Rv64.ra Rv64.ra (Rv64.loOf offset))
    sourceFrameStep (program rows labels) pc scratch caller frames =
      (.next callee (callInput scratch caller), ⟨pc + 1, caller⟩ :: frames) ∧
    certificate.holds callee (callInput scratch caller) ∧
    ((select (.call label)).flatMap Rv64.emit = [.farHi Rv64.ra label, .farLo Rv64.ra label]) ∧
    ∃ final, runRv64Call base upper lower state = some final ∧
      final.pc = destination ∧
      Rv64.Sem.rx final Rv64.ra = base + continuation ∧
      final.mem = state.mem ∧ final.f = state.f ∧
      ∀ reg, reg ≠ Rv64.ra → Rv64.Sem.rx final reg = Rv64.Sem.rx state reg := by
  obtain ⟨step, calleeState⟩ := validated_guarded_call_enters valid lookup linked before
  obtain ⟨selected, upper, lower, _⟩ := Rv64.selected_call_at label state.pc
    destination reachable targetAligned
  have link : base + (state.pc + 4) + 4 = base + continuation := by omega
  let offset := destination - state.pc
  have resolved :
      enc ((base + state.pc + Rv64.hiOf offset * 4096) % W + Rv64.loOf offset) =
        base + destination := by
    unfold enc
    rw [Int.emod_add_emod]
    have combined : base + state.pc + Rv64.hiOf offset * 4096 + Rv64.loOf offset =
        base + destination := by
      dsimp only [Rv64.loOf, offset]
      omega
    rw [combined, Int.emod_eq_of_lt targetWord.1 targetWord.2]
  have aligned : (base + destination) % 2 = 0 := by
    omega
  refine ⟨step, calleeState, selected,
    Rv64.Sem.setPc (Rv64.Sem.wx state Rv64.ra (base + continuation))
      (destination), ?_, rfl, ?_, rfl, rfl, ?_⟩
  · have raNonzero : Rv64.ra ≠ 0 := by decide
    simp [runRv64Call, upper, lower, Rv64.Sem.exec, Rv64.Sem.next, Rv64.Sem.rx,
      raNonzero, resolved, offset, aligned, link, Rv64.Sem.wx, Rv64.Sem.setPc]
    refine ⟨funext fun reg => ?_, by omega⟩
    by_cases same : reg = Rv64.ra <;> simp [same]
  · simp [Rv64.Sem.rx, Rv64.Sem.setPc, Rv64.ra, Int.emod_eq_of_lt linkWord.1 linkWord.2]
  · intro reg other
    simp [Rv64.Sem.rx, Rv64.Sem.setPc, other]

/-- The decoded AUIPC/JALR pair reaches the certified callee row and
writes the address of the continuation row to the link register. -/
theorem checked_guarded_rv64_call_simulates
    (valid : validateGuardedFrameProgram rows labels entries owner post certificate = true)
    (lookup : rows[pc]? = some (.call label)) (linked : labels label = some callee)
    (before : certificate.holds pc caller) (state : Rv64.Sem.St) (base : Int)
    (atCall : state.pc = rowOffset rv64Bytes rows pc)
    (baseAligned : base % 2 = 0)
    (targetWord : Rv64.Sem.Word (base + rowOffset rv64Bytes rows callee))
    (linkWord : Rv64.Sem.Word (base + rowOffset rv64Bytes rows (pc + 1)))
    (reachable : let hi := Rv64.hiOf (rowOffset rv64Bytes rows callee - state.pc);
      -2 ^ 19 ≤ hi ∧ hi < 2 ^ 19) :
    let offset := rowOffset rv64Bytes rows callee - state.pc
    let upper := Rv64.encode (.auipc Rv64.ra (Rv64.hiOf offset))
    let lower := Rv64.encode (.jalr Rv64.ra Rv64.ra (Rv64.loOf offset))
    sourceFrameStep (program rows labels) pc scratch caller frames =
      (.next callee (callInput scratch caller), ⟨pc + 1, caller⟩ :: frames) ∧
    certificate.holds callee (callInput scratch caller) ∧
    ((select (.call label)).flatMap Rv64.emit = [.farHi Rv64.ra label, .farLo Rv64.ra label]) ∧
    ∃ final, runRv64Call base upper lower state = some final ∧
      final.pc = rowOffset rv64Bytes rows callee ∧
      Rv64.Sem.rx final Rv64.ra = base + rowOffset rv64Bytes rows (pc + 1) ∧
      final.mem = state.mem ∧ final.f = state.f ∧
      ∀ reg, reg ≠ Rv64.ra → Rv64.Sem.rx final reg = Rv64.Sem.rx state reg := by
  have next := (selected_call_return_addresses lookup false 0).2.1
  exact rv64_call_simulates_at valid lookup linked before state base _ _ (rv64_row_aligned rows callee)
    (atCall ▸ next) baseAligned targetWord linkWord reachable

/-- The instruction at the end of each selected epilogue decodes as a
return through the architecture's link register or saved stack address. -/
def ReturnEncodings (win : Bool) (frame : Nat) : Prop :=
  let a64 := A64.Inst.ret A64.lr
  let rv64 := Rv64.Inst.jalr Rv64.zero Rv64.ra 0
  let x64 := X64.Inst.ret
  ((select .ret).flatMap A64.emit).getLast? = some (.ins a64) ∧
  A64.decode (A64.encode a64) = some a64 ∧
  ((select .ret).flatMap Rv64.emit).getLast? = some (.ins rv64) ∧
  Rv64.decode (Rv64.encode rv64) = some rv64 ∧
  ((select .ret).flatMap (X64.emit win frame)).getLast? = some (.ins x64) ∧
  X64.decode (X64.encode x64) = some (x64, [])

theorem selected_return_encodings (win : Bool) (frame : Nat) : ReturnEncodings win frame := by
  cases win <;> exact ⟨rfl, rfl, rfl, rfl, rfl, rfl⟩

/-- The abstract return resumes the certified continuation at the row
whose address was saved by the call's encoding. The epilogue ends with
the corresponding decoded return instruction. -/
theorem checked_guarded_return_layout
    (valid : validateGuardedFrameProgram rows labels entries owner post certificate = true)
    (call : rows[callPc]? = some (.call label)) (ret : rows[returnPc]? = some .ret)
    (linked : labels label = some entry) (owned : owner returnPc = some entry)
    (summary : entries entry = some info)
    (callerFacts : certificate.holds callPc caller)
    (returnedFacts : certificate.holds returnPc callee) (win : Bool) (frame : Nat) :
    ∃ resumed,
      resumeSource ⟨callPc + 1, caller⟩ (.halt callee) = .next (callPc + 1) resumed ∧
      certificate.holds (callPc + 1) resumed ∧ ReturnEncodings win frame ∧
      4 * rowOffset a64Words rows callPc + 4 = 4 * rowOffset a64Words rows (callPc + 1) ∧
      rowOffset rv64Bytes rows callPc + 8 = rowOffset rv64Bytes rows (callPc + 1) ∧
      rowOffset (x64Bytes win frame) rows callPc + 5 =
        rowOffset (x64Bytes win frame) rows (callPc + 1) := by
  obtain ⟨resumed, step, restored⟩ :=
    validated_guarded_frame_return valid call ret linked owned summary callerFacts returnedFacts
  exact ⟨resumed, step, restored, selected_return_encodings win frame,
    selected_call_return_addresses call win frame⟩

/-- The selected final AArch64 instruction returns through LR. -/
def runA64Return (word : Nat) (link : Int) : Option Int :=
  match A64.decode word with
  | some (.ret reg) => if reg = A64.lr then some link else none
  | _ => none

/-- The selected final x86-64 instruction pops the return address. -/
def runX64Return (bytes : List Nat) (stack : Int) (memory : Int → Int) : Option (Int × Int) :=
  match X64.decode bytes with
  | some (.ret, []) => some (memory stack, stack + x64StackWordBytes)
  | _ => none

/-- After the epilogue restores the saved link and the stack top, the
decoded return resumes the row certified by the source call summary. -/
theorem checked_guarded_a64_x64_return_simulates
    (valid : validateGuardedFrameProgram rows labels entries owner post certificate = true)
    (call : rows[callPc]? = some (.call label)) (ret : rows[returnPc]? = some .ret)
    (linked : labels label = some entry) (owned : owner returnPc = some entry)
    (summary : entries entry = some info)
    (callerFacts : certificate.holds callPc caller) (returnedFacts : certificate.holds returnPc callee)
    (win : Bool) (frame : Nat) (a64Origin x64Origin link stack : Int) (memory : Int → Int)
    (savedLink : link = a64Origin + (a64InstructionBytes * rowOffset a64Words rows callPc +
      a64InstructionBytes))
    (savedWord : memory (stack - x64StackWordBytes) =
      x64Origin + (rowOffset (x64Bytes win frame) rows callPc + X64.Br.size .call)) :
    ∃ resumed,
      resumeSource ⟨callPc + 1, caller⟩ (.halt callee) = .next (callPc + 1) resumed ∧
      certificate.holds (callPc + 1) resumed ∧ ReturnEncodings win frame ∧
      runA64Return (A64.encode (.ret A64.lr)) link =
        some (a64Origin + a64InstructionBytes * rowOffset a64Words rows (callPc + 1)) ∧
      runX64Return (X64.encode .ret) (stack - x64StackWordBytes) memory =
        some (x64Origin + rowOffset (x64Bytes win frame) rows (callPc + 1), stack) := by
  obtain ⟨resumed, step, restored, encodings, a64Next, _, x64Next⟩ :=
    checked_guarded_return_layout valid call ret linked owned summary callerFacts returnedFacts win frame
  have a64Decode := encodings.2.1
  have x64Decode := encodings.2.2.2.2.2
  refine ⟨resumed, step, restored, encodings, ?_, ?_⟩
  · simp only [runA64Return, a64Decode, ite_true, savedLink, a64InstructionBytes, a64Next]
  · have width : (X64.Br.size .call : Int) = 5 := rfl
    simp only [runX64Return, x64Decode, savedWord, width, x64Next, Int.sub_add_cancel]

private theorem rv64_decoded_sequence (base : Int) (instructions : List Rv64.Inst)
    (state : Rv64.Sem.St)
    (decoded : ∀ i ∈ instructions, Rv64.decode (Rv64.encode i) = some i) :
    (instructions.map Rv64.encode).foldlM (fun st word => do
      Rv64.Sem.exec base (← Rv64.decode word) st) state =
      instructions.foldlM (fun st i => Rv64.Sem.exec base i st) state := by
  induction instructions generalizing state with
  | nil => rfl
  | cons i rest ih =>
    simp only [List.map_cons, List.foldlM_cons, decoded i (by simp)]
    congr 1
    funext next
    exact ih next (fun j member => decoded j (List.mem_cons_of_mem i member))

private def rv64SmallEntrySequence (bytes : Nat) : List Rv64.Inst :=
  [.i .addi Rv64.sp Rv64.sp (-16), .sd Rv64.ra Rv64.sp 8, .sd Rv64.s0 Rv64.sp 0,
    .i .addi Rv64.s0 Rv64.sp 0, .i .addi Rv64.sp Rv64.sp (-(bytes : Int))]

private theorem rv64SmallEntrySequence_decodes (small : bytes < 2048) :
    ∀ i ∈ rv64SmallEntrySequence bytes, Rv64.decode (Rv64.encode i) = some i := by
  intro i member
  simp only [rv64SmallEntrySequence, List.mem_cons, List.not_mem_nil, or_false] at member
  rcases member with rfl | rfl | rfl | rfl | rfl
  all_goals try rfl
  exact (Rv64.decode_encode (.i .addi Rv64.sp Rv64.sp (-(bytes : Int)))
    ⟨by decide, by decide, by unfold Rv64.Imm12; omega⟩).2

private theorem rv64_small_enter_simulates_at
    {words : Nat}
    (valid : validateGuardedFrameProgram rows labels entries owner post certificate = true)
    (lookup : rows[pc]? = some (.enter words))
    (before : certificate.holds pc memory)
    (state : Rv64.Sem.St) (base stack : Int)
    (stackRegister : Rv64.Sem.rx state Rv64.sp = stack)
    (allocation : words * 8 < 2048)
    (stackSpace : 16 + (words : Int) * 8 ≤ stack)
    (stackWord : stack < W) (stackAligned : stack % 8 = 0) :
    let header := stack - 16
    let instructions := rv64SmallEntrySequence (words * 8)
    ((select (.enter words)).flatMap Rv64.emit = instructions.map Rv64.Item.ins) ∧
    sourceFrameStep (program rows labels) pc scratch memory frames =
      (.next (pc + 1) (enterFrame scratch memory), frames) ∧
    certificate.holds (pc + 1) (enterFrame scratch memory) ∧
    ∃ final,
      (instructions.map Rv64.encode).foldlM (fun st word => do
        Rv64.Sem.exec base (← Rv64.decode word) st) state = some final ∧
      final.pc = state.pc + 20 ∧
      Rv64.Sem.rx final Rv64.sp = header - (words : Int) * 8 ∧
      Rv64.Sem.rx final Rv64.s0 = header ∧
      final.mem header = Rv64.Sem.rx state Rv64.s0 ∧
      final.mem (header + 8) = Rv64.Sem.rx state Rv64.ra ∧
      (∀ address, address ≠ header → address ≠ header + 8 → final.mem address = state.mem address) ∧
      final.f = state.f := by
  obtain ⟨step, facts⟩ := validated_guarded_enter valid lookup before
  have selected : (select (.enter words)).flatMap Rv64.emit =
      (rv64SmallEntrySequence (words * 8)).map Rv64.Item.ins := by
    simp [select, Rv64.emit, Rv64.subSp, allocation, rv64SmallEntrySequence, Rv64.addi]
  let header := stack - 16
  let allocated := header - (words : Int) * 8
  have headerMod : header % W = header := Int.emod_eq_of_lt (by dsimp [header]; omega)
    (by dsimp [header]; omega)
  have linkMod : (header + 8) % W = header + 8 := Int.emod_eq_of_lt (by dsimp [header]; omega)
    (by dsimp [header]; omega)
  have allocatedMod : allocated % W = allocated := Int.emod_eq_of_lt (by dsimp [allocated, header]; omega)
    (by dsimp [allocated, header]; omega)
  have headerAligned : header % 8 = 0 := by dsimp [header]; omega
  have linkAligned : (header + 8) % 8 = 0 := by omega
  have sp : state.x Rv64.sp = stack := stackRegister
  simp only [Rv64.sp] at sp
  let entered : Rv64.Sem.St :=
    { state with
      pc := state.pc + 4 + 4 + 4 + 4 + 4
      x := fun reg => if reg = Rv64.sp then allocated
        else if reg = Rv64.s0 then header else state.x reg
      mem := fun address => if address = header then Rv64.Sem.rx state Rv64.s0
        else if address = header + 8 then Rv64.Sem.rx state Rv64.ra else state.mem address }
  refine ⟨selected, step, facts, entered, ?_, ?_, rfl, rfl, ?_, ?_, ?_, rfl⟩
  · rw [rv64_decoded_sequence _ _ _ (rv64SmallEntrySequence_decodes allocation)]
    simp [rv64SmallEntrySequence, List.foldlM_cons, Rv64.Sem.exec, Rv64.Sem.next,
      Rv64.Sem.iop, Rv64.Sem.setPc, Rv64.Sem.wx, Rv64.Sem.rx, Rv64.Sem.wmem,
      Rv64.sp, Rv64.s0, Rv64.ra, sp, enc, headerMod, linkMod, allocatedMod,
      headerAligned, linkAligned, entered, allocated, header, ← Int.sub_eq_add_neg]
    funext reg
    by_cases atStack : reg = Rv64.sp <;> simp [Rv64.sp] at atStack ⊢ <;> simp [atStack] <;> rfl
  · dsimp [entered]
    omega
  · change entered.mem header = _
    simp [entered]
  · change entered.mem (header + 8) = _
    have distinct : header + 8 ≠ header := by omega
    simp [entered, distinct]
  · intro address outsideFrame outsideLink
    change address ≠ header at outsideFrame
    change address ≠ header + 8 at outsideLink
    simp [entered, outsideFrame, outsideLink]

/-- A frame that fits in the immediate allocation path saves the caller's
frame pointer and link in the two words consumed by the return epilogue. -/
theorem checked_guarded_rv64_small_enter_simulates
    {words : Nat}
    (valid : validateGuardedFrameProgram rows labels entries owner post certificate = true)
    (lookup : rows[pc]? = some (.enter words))
    (before : certificate.holds pc memory)
    (state : Rv64.Sem.St) (base stack : Int)
    (atEntry : state.pc = rowOffset rv64Bytes rows pc)
    (stackRegister : Rv64.Sem.rx state Rv64.sp = stack)
    (allocation : words * 8 < 2048)
    (stackSpace : 16 + (words : Int) * 8 ≤ stack)
    (stackWord : stack < W) (stackAligned : stack % 8 = 0) :
    let header := stack - 16
    let instructions := rv64SmallEntrySequence (words * 8)
    ((select (.enter words)).flatMap Rv64.emit = instructions.map Rv64.Item.ins) ∧
    sourceFrameStep (program rows labels) pc scratch memory frames =
      (.next (pc + 1) (enterFrame scratch memory), frames) ∧
    certificate.holds (pc + 1) (enterFrame scratch memory) ∧
    ∃ final,
      (instructions.map Rv64.encode).foldlM (fun st word => do
        Rv64.Sem.exec base (← Rv64.decode word) st) state = some final ∧
      final.pc = rowOffset rv64Bytes rows (pc + 1) ∧
      Rv64.Sem.rx final Rv64.sp = header - (words : Int) * 8 ∧
      Rv64.Sem.rx final Rv64.s0 = header ∧
      final.mem header = Rv64.Sem.rx state Rv64.s0 ∧
      final.mem (header + 8) = Rv64.Sem.rx state Rv64.ra ∧
      (∀ address, address ≠ header → address ≠ header + 8 → final.mem address = state.mem address) ∧
      final.f = state.f := by
  obtain ⟨selected, step, facts, final, execution, next, sp, fp, savedFrame, savedLink, outside, floats⟩ :=
    rv64_small_enter_simulates_at valid lookup before state base stack stackRegister allocation
      stackSpace stackWord stackAligned (scratch := scratch) (frames := frames)
  refine ⟨selected, step, facts, final, execution, ?_, sp, fp, savedFrame, savedLink, outside, floats⟩
  rw [next, atEntry, rowOffset_next rv64Bytes lookup]
  simp [select, rv64Bytes, Rv64.emit, Rv64.subSp, allocation]

private theorem rv64_large_enter_simulates_at
    {words : Nat}
    (valid : validateGuardedFrameProgram rows labels entries owner post certificate = true)
    (lookup : rows[pc]? = some (.enter words))
    (before : certificate.holds pc memory)
    (state : Rv64.Sem.St) (base stack : Int) (atEntry : state.pc = 0)
    (stackRegister : Rv64.Sem.rx state Rv64.sp = stack)
    (allocation : 2048 ≤ words * 8)
    (stackSpace : 16 + (words : Int) * 8 ≤ stack)
    (stackWord : stack < W) (stackAligned : stack % 8 = 0) :
    let header := stack - 16
    let code := Rv64.Sem.code (fun _ => 0) ((select (.enter words)).flatMap Rv64.emit)
    (code.map Rv64.encode).mapM Rv64.decode = some code ∧
    sourceFrameStep (program rows labels) pc scratch memory frames =
      (.next (pc + 1) (enterFrame scratch memory), frames) ∧
    certificate.holds (pc + 1) (enterFrame scratch memory) ∧
    Rv64.Sem.Lands base code state fun final =>
      final.pc = 64 ∧
      Rv64.Sem.rx final Rv64.sp = header - (words : Int) * 8 ∧
      Rv64.Sem.rx final Rv64.s0 = header ∧
      final.mem header = Rv64.Sem.rx state Rv64.s0 ∧
      final.mem (header + 8) = Rv64.Sem.rx state Rv64.ra ∧
      (∀ address, address ≠ header → address ≠ header + 8 → final.mem address = state.mem address) ∧
      final.f = state.f := by
  obtain ⟨step, facts⟩ := validated_guarded_enter valid lookup before
  let bytes := words * 8
  let header := stack - 16
  let out := header - (bytes : Int)
  let finish := Rv64.Inst.r .sub Rv64.sp Rv64.sp Rv64.t0
  let prologue := [Rv64.Inst.i .addi Rv64.sp Rv64.sp (-16), .sd Rv64.ra Rv64.sp 8,
    .sd Rv64.s0 Rv64.sp 0, .i .addi Rv64.s0 Rv64.sp 0]
  let materialize := Rv64.Sem.code (fun _ => 0) (Rv64.imm Rv64.t0 bytes)
  have layout : Rv64.Sem.code (fun _ => 0) ((select (.enter words)).flatMap Rv64.emit) =
      prologue ++ materialize ++ [finish] := by
    simp only [select, List.flatMap_cons, List.flatMap_nil, List.append_nil, Rv64.emit, Rv64.subSp,
      ite_eq_right (Nat.not_lt.mpr allocation)]
    rfl
  have bound : bytes < 2 ^ 64 := by unfold bytes; unfold W at stackWord; omega
  have headerMod : header % W = header :=
    Int.emod_eq_of_lt (by dsimp [header]; omega) (by dsimp [header]; omega)
  have slotMod : (header + 8) % W = header + 8 :=
    Int.emod_eq_of_lt (by dsimp [header]; omega) (by dsimp [header]; omega)
  have outMod : out % W = out :=
    Int.emod_eq_of_lt (by dsimp [out, header, bytes]; omega) (by dsimp [out, header, bytes]; omega)
  have headerAligned : header % 8 = 0 := by dsimp [header]; omega
  have slotAligned : (header + 8) % 8 = 0 := by omega
  have headerStore : enc (header + 0) = header := by simpa [enc] using headerMod
  have linkStore : enc (header + 8) = header + 8 := slotMod
  dsimp only
  rw [layout]
  refine ⟨?_, step, facts, ?_⟩
  · have allDecoded : ∀ i ∈ prologue ++ materialize ++ [finish], Rv64.decode (Rv64.encode i) = some i := by
      intro i member
      simp only [List.mem_append, List.mem_singleton] at member
      rcases member with (main | imm) | rfl
      · simp only [prologue, List.mem_cons, List.not_mem_nil, or_false] at main
        rcases main with rfl | rfl | rfl | rfl <;> rfl
      · apply (Rv64.decode_encode i ?_).2
        apply (Rv64.imm_ok Rv64.t0 bytes (by decide) bound) (.ins i)
        simpa [materialize, Rv64.Sem.code, Rv64.imm, Rv64.addi, Rv64.Sem.atL] using imm
      · exact (Rv64.decode_encode finish (by decide)).2
    generalize prologue ++ materialize ++ [finish] = code at allDecoded ⊢
    induction code with
    | nil => rfl
    | cons i rest ih =>
      simp [List.mapM_cons, allDecoded i (by simp), ih (fun j h => allDecoded j (List.mem_cons_of_mem i h))]
  · refine Rv64.Sem.lands_step 0 (by simpa using atEntry) rfl rfl ?_
    have headerReg :
        Rv64.Sem.rx (Rv64.Sem.next (Rv64.Sem.wx state Rv64.sp
          (Rv64.Sem.iop .addi (Rv64.Sem.rx state Rv64.sp) (-16)))) Rv64.sp = header := by
      simp only [Rv64.Sem.rx_next, Rv64.Sem.rx_wx, stackRegister, Rv64.Sem.iop,
        show Rv64.sp ≠ 0 by decide, reduceIte, ← Int.sub_eq_add_neg]
      exact headerMod
    refine Rv64.Sem.lands_step 1 (by simp [atEntry]) rfl
      (Rv64.Sem.exec_sd _ _ Rv64.ra Rv64.sp 8 _ (by rw [headerReg]; exact linkStore) slotAligned) ?_
    refine Rv64.Sem.lands_step 2 (by simp [atEntry]) rfl
      (Rv64.Sem.exec_sd _ _ Rv64.s0 Rv64.sp 0 _ (by simpa only [Rv64.Sem.rx_next, Rv64.Sem.rx_wmem, headerReg] using headerStore)
        headerAligned) ?_
    refine Rv64.Sem.lands_step 3 (by simp [atEntry]) rfl rfl ?_
    refine Rv64.Sem.imm_lands_at 4 Rv64.t0 bytes (by decide) bound (by simp [atEntry]) rfl ?_
    refine Rv64.Sem.lands_step 15 (by simp [atEntry]) rfl rfl ?_
    apply Rv64.Sem.lands_done
    have distinct : header + 8 ≠ header := by omega
    simp only [Rv64.sp] at stackRegister
    simp [header, out, bytes] at headerMod outMod
    simp [Rv64.Sem.iop, Rv64.Sem.rop, Rv64.Sem.rx_next, Rv64.Sem.rx_wx, Rv64.Sem.rx_wmem,
      Rv64.Sem.rx_setPc, Rv64.sp, Rv64.s0, Rv64.t0, Rv64.ra, stackRegister, atEntry,
      ← Int.sub_eq_add_neg, header, headerMod, bytes, distinct]
    refine ⟨outMod, ?_⟩
    intro address outsideHeader outsideLink
    simp [outsideHeader, outsideLink]

/-- The large-frame entry path uses the six-chunk immediate materializer
before subtracting the allocation from the stack pointer. The execution
uses a PC relative to the entry row. -/
theorem checked_guarded_rv64_large_enter_simulates
    {words : Nat}
    (valid : validateGuardedFrameProgram rows labels entries owner post certificate = true)
    (lookup : rows[pc]? = some (.enter words))
    (before : certificate.holds pc memory)
    (state : Rv64.Sem.St) (base stack : Int) (atEntry : state.pc = 0)
    (stackRegister : Rv64.Sem.rx state Rv64.sp = stack)
    (allocation : 2048 ≤ words * 8)
    (stackSpace : 16 + (words : Int) * 8 ≤ stack)
    (stackWord : stack < W) (stackAligned : stack % 8 = 0) :
    let header := stack - 16
    let code := Rv64.Sem.code (fun _ => 0) ((select (.enter words)).flatMap Rv64.emit)
    (code.map Rv64.encode).mapM Rv64.decode = some code ∧
    sourceFrameStep (program rows labels) pc scratch memory frames =
      (.next (pc + 1) (enterFrame scratch memory), frames) ∧
    certificate.holds (pc + 1) (enterFrame scratch memory) ∧
    Rv64.Sem.Lands base code state fun final =>
      rowOffset rv64Bytes rows pc + final.pc = rowOffset rv64Bytes rows (pc + 1) ∧
      Rv64.Sem.rx final Rv64.sp = header - (words : Int) * 8 ∧
      Rv64.Sem.rx final Rv64.s0 = header ∧
      final.mem header = Rv64.Sem.rx state Rv64.s0 ∧
      final.mem (header + 8) = Rv64.Sem.rx state Rv64.ra ∧
      (∀ address, address ≠ header → address ≠ header + 8 → final.mem address = state.mem address) ∧
      final.f = state.f := by
  obtain ⟨decoded, step, facts, final, execution, next, sp, fp, savedFrame, savedLink, outside, floats⟩ :=
    rv64_large_enter_simulates_at valid lookup before state base stack atEntry stackRegister allocation
      stackSpace stackWord stackAligned (scratch := scratch) (frames := frames)
  refine ⟨decoded, step, facts, final, execution, ?_, sp, fp, savedFrame, savedLink, outside, floats⟩
  rw [next, rowOffset_next rv64Bytes lookup]
  simp [select, rv64Bytes, Rv64.emit, Rv64.subSp, Nat.not_lt.mpr allocation, Rv64.imm]

/-- The decoded far call supplies the exact link word that either frame
entry sequence saves for the return epilogue. Large-frame entry is modeled
with a PC relative to the callee row. -/
theorem checked_guarded_rv64_call_then_enter
    {words : Nat}
    (valid : validateGuardedFrameProgram rows labels entries owner post certificate = true)
    (call : rows[pc]? = some (.call label)) (linked : labels label = some callee)
    (entry : rows[callee]? = some (.enter words))
    (before : certificate.holds pc caller) (state : Rv64.Sem.St) (base stack : Int)
    (atCall : state.pc = rowOffset rv64Bytes rows pc)
    (baseAligned : base % 2 = 0)
    (targetWord : Rv64.Sem.Word (base + rowOffset rv64Bytes rows callee))
    (linkWord : Rv64.Sem.Word (base + rowOffset rv64Bytes rows (pc + 1)))
    (reachable : let hi := Rv64.hiOf (rowOffset rv64Bytes rows callee - state.pc);
      -2 ^ 19 ≤ hi ∧ hi < 2 ^ 19)
    (stackRegister : Rv64.Sem.rx state Rv64.sp = stack)
    (stackSpace : 16 + (words : Int) * 8 ≤ stack)
    (stackWord : stack < W) (stackAligned : stack % 8 = 0)
    (frameWord : Rv64.Sem.Word (Rv64.Sem.rx state Rv64.s0)) :
    let header := stack - 16
    let input := callInput scratch caller
    let saved := ⟨pc + 1, caller⟩ :: frames
    let offset := rowOffset rv64Bytes rows callee - state.pc
    let upper := Rv64.encode (.auipc Rv64.ra (Rv64.hiOf offset))
    let lower := Rv64.encode (.jalr Rv64.ra Rv64.ra (Rv64.loOf offset))
    let code := Rv64.Sem.code (fun _ => 0) ((select (.enter words)).flatMap Rv64.emit)
    sourceFrameStep (program rows labels) pc scratch caller frames = (.next callee input, saved) ∧
    sourceFrameStep (program rows labels) callee scratch input saved =
      (.next (callee + 1) (enterFrame scratch input), saved) ∧
    certificate.holds (callee + 1) (enterFrame scratch input) ∧
    ∃ called entered,
      runRv64Call base upper lower state = some called ∧
      ((words * 8 < 2048 ∧
        ((rv64SmallEntrySequence (words * 8)).map Rv64.encode).foldlM (fun st word => do
          Rv64.Sem.exec base (← Rv64.decode word) st) called = some entered ∧
        entered.pc = rowOffset rv64Bytes rows (callee + 1)) ∨
       (2048 ≤ words * 8 ∧ (code.map Rv64.encode).mapM Rv64.decode = some code ∧
        Rv64.Sem.Steps (base + called.pc) code { called with pc := 0 } entered ∧
        called.pc + entered.pc = rowOffset rv64Bytes rows (callee + 1))) ∧
      Rv64.Sem.rx entered Rv64.sp = header - (words : Int) * 8 ∧
      Rv64.Sem.rx entered Rv64.s0 = header ∧
      Rv64.Sem.Word (entered.mem header) ∧
      entered.mem header = Rv64.Sem.rx state Rv64.s0 ∧
      entered.mem (header + 8) = base + rowOffset rv64Bytes rows (pc + 1) ∧
      (∀ address, address ≠ header → address ≠ header + 8 → entered.mem address = state.mem address) ∧
      entered.f = state.f := by
  obtain ⟨callStep, callFacts, _, called, ran, atCallee, link, mem, floats, preserved⟩ :=
    checked_guarded_rv64_call_simulates valid call linked before state base atCall baseAligned
      targetWord linkWord reachable (scratch := scratch) (frames := frames)
  have stackAtEntry := (preserved Rv64.sp (by decide)).trans stackRegister
  have sameFrame := preserved Rv64.s0 (by decide)
  by_cases small : words * 8 < 2048
  · obtain ⟨_, enterStep, entryFacts, entered, execution, next, sp, fp, savedFrame, savedLink,
      outside, sameFloats⟩ :=
      checked_guarded_rv64_small_enter_simulates valid entry callFacts called base stack atCallee
        stackAtEntry small stackSpace stackWord stackAligned
        (scratch := scratch) (frames := ⟨pc + 1, caller⟩ :: frames)
    have originalFrame := savedFrame.trans sameFrame
    exact ⟨callStep, enterStep, entryFacts, called, entered, ran, .inl ⟨small, execution, next⟩,
      sp, fp, originalFrame ▸ frameWord, originalFrame, savedLink.trans link,
      fun address h₁ h₂ => (outside address h₁ h₂).trans (congrFun mem address), sameFloats.trans floats⟩
  · obtain ⟨decoded, enterStep, entryFacts, entered, execution, next, sp, fp, savedFrame, savedLink,
      outside, sameFloats⟩ :=
      checked_guarded_rv64_large_enter_simulates valid entry callFacts { called with pc := 0 }
        (base + called.pc) stack rfl stackAtEntry (Nat.le_of_not_lt small) stackSpace stackWord stackAligned
        (scratch := scratch) (frames := ⟨pc + 1, caller⟩ :: frames)
    have originalFrame : entered.mem (stack - 16) = Rv64.Sem.rx state Rv64.s0 :=
      savedFrame.trans sameFrame
    exact ⟨callStep, enterStep, entryFacts, called, entered, ran,
      .inr ⟨Nat.le_of_not_lt small, decoded, execution, atCallee ▸ next⟩,
      sp, fp, originalFrame ▸ frameWord, originalFrame, savedLink.trans link,
      fun address h₁ h₂ => (outside address h₁ h₂).trans (congrFun mem address), sameFloats.trans floats⟩

private def rv64ReturnSequence : List Rv64.Inst :=
  [.i .addi Rv64.sp Rv64.s0 0, .ld Rv64.s0 Rv64.sp 0, .ld Rv64.ra Rv64.sp 8,
    .i .addi Rv64.sp Rv64.sp 16, .jalr Rv64.zero Rv64.ra 0]

private theorem rv64ReturnSequence_decodes :
    ∀ i ∈ rv64ReturnSequence, Rv64.decode (Rv64.encode i) = some i := by
  intro i member
  simp only [rv64ReturnSequence, List.mem_cons, List.not_mem_nil, or_false] at member
  rcases member with rfl | rfl | rfl | rfl | rfl <;> rfl

private theorem rv64_decoded_steps (base : Int) (leading instructions : List Rv64.Inst)
    (initial final : Rv64.Sem.St) (atStart : initial.pc = 4 * leading.length)
    (decoded : ∀ i ∈ instructions, Rv64.decode (Rv64.encode i) = some i)
    (sequential : ∀ i ∈ instructions.dropLast, ∀ state next,
      Rv64.Sem.exec base i state = some next → next.pc = state.pc + 4)
    (executed : (instructions.map Rv64.encode).foldlM (fun st word => do
      Rv64.Sem.exec base (← Rv64.decode word) st) initial = some final) :
    Rv64.Sem.Steps base (leading ++ instructions) initial final := by
  rw [rv64_decoded_sequence _ _ _ decoded] at executed
  let text := leading ++ instructions
  have walk : ∀ (instructions : List Rv64.Inst) (state : Rv64.Sem.St) (index : Nat),
      text.drop index = instructions → state.pc = 4 * index →
      (∀ i ∈ instructions.dropLast, ∀ s next, Rv64.Sem.exec base i s = some next → next.pc = s.pc + 4) →
      instructions.foldlM (fun current i => Rv64.Sem.exec base i current) state = some final →
      Rv64.Sem.Steps base text state final := by
    intro instructions
    induction instructions with
    | nil =>
      intro state index _ _ _ run
      cases run
      exact .refl _
    | cons i tail ih =>
      intro state index located pc advance run
      have fetched : text[index]? = some i := by
        rw [← Nat.add_zero index, ← List.getElem?_drop, located]
        rfl
      have fetchOk : Rv64.Sem.fetch text state.pc = some i := by
        unfold Rv64.Sem.fetch
        rw [ite_eq_left (by omega), show (state.pc / 4).toNat = index by omega]
        exact fetched
      rw [List.foldlM_cons] at run
      cases stepped : Rv64.Sem.exec base i state with
      | none => simp [stepped] at run
      | some next =>
        refine .step _ _ _ i fetchOk stepped ?_
        cases tail with
        | nil =>
          have same : next = final := by simpa [stepped] using run
          subst final
          exact .refl _
        | cons j rest =>
          have following : text.drop (index + 1) = j :: rest := by
            simpa [List.drop_drop, Nat.add_comm] using congrArg (List.drop 1) located
          have nextPc : next.pc = 4 * (index + 1) := by
            rw [advance i (by simp) state next stepped, pc]
            omega
          refine ih next (index + 1) following nextPc ?_ (by simpa [stepped] using run)
          intro instruction member
          exact advance instruction (by simp [member])
  exact walk instructions initial leading.length (by simp [text]) atStart sequential executed

private theorem rv64ReturnSequence_steps (base : Int) (leading : List Rv64.Inst)
    (initial final : Rv64.Sem.St) (atReturn : initial.pc = 4 * leading.length)
    (executed : (rv64ReturnSequence.map Rv64.encode).foldlM (fun st word => do
      Rv64.Sem.exec base (← Rv64.decode word) st) initial = some final) :
    Rv64.Sem.Steps base (leading ++ rv64ReturnSequence) initial final := by
  refine rv64_decoded_steps base leading _ initial final atReturn rv64ReturnSequence_decodes ?_ executed
  intro i member state next step
  simp [rv64ReturnSequence] at member
  rcases member with rfl | rfl | rfl | rfl
  all_goals
    simp only [Rv64.Sem.exec] at step
    first | (cases step; rfl) | (split at step <;> first | (cases step; rfl) | contradiction)

private theorem rv64_return_simulates_at
    (valid : validateGuardedFrameProgram rows labels entries owner post certificate = true)
    (call : rows[callPc]? = some (.call label)) (ret : rows[returnPc]? = some .ret)
    (linked : labels label = some entry) (owned : owner returnPc = some entry)
    (summary : entries entry = some info)
    (callerFacts : certificate.holds callPc caller)
    (returnedFacts : certificate.holds returnPc callee)
    (state : Rv64.Sem.St) (base frame : Int)
    (atFrame : Rv64.Sem.rx state Rv64.s0 = frame)
    (frameStart : 0 ≤ frame) (frameEnd : frame + 16 < W) (frameAligned : frame % 8 = 0)
    (savedFrameWord : Rv64.Sem.Word (state.mem frame))
    (continuation : Int) (aligned : (base + continuation) % 2 = 0)
    (linkWord : Rv64.Sem.Word (base + continuation))
    (savedLink : state.mem (frame + 8) = base + continuation) :
    ((select .ret).flatMap Rv64.emit = rv64ReturnSequence.map Rv64.Item.ins) ∧
    ∃ resumed final,
      resumeSource ⟨callPc + 1, caller⟩ (.halt callee) = .next (callPc + 1) resumed ∧
      certificate.holds (callPc + 1) resumed ∧
      (rv64ReturnSequence.map Rv64.encode).foldlM (fun st word => do
        Rv64.Sem.exec base (← Rv64.decode word) st) state = some final ∧
      final.pc = continuation ∧
      Rv64.Sem.rx final Rv64.sp = frame + 16 ∧
      Rv64.Sem.rx final Rv64.s0 = state.mem frame ∧
      Rv64.Sem.rx final Rv64.ra = base + continuation ∧
      final.mem = state.mem ∧ final.f = state.f := by
  obtain ⟨resumed, step, restored⟩ :=
    validated_guarded_frame_return valid call ret linked owned summary callerFacts returnedFacts
  have frameMod : frame % W = frame := Int.emod_eq_of_lt frameStart (by omega)
  have linkSlotMod : (frame + 8) % W = frame + 8 := Int.emod_eq_of_lt (by omega) (by omega)
  have stackMod : (frame + 16) % W = frame + 16 := Int.emod_eq_of_lt (by omega) frameEnd
  have linkSlotAligned : (frame + 8) % 8 = 0 := by omega
  have linkMod : (base + continuation) % W = base + continuation :=
    Int.emod_eq_of_lt linkWord.1 linkWord.2
  have savedFrameMod := Int.emod_eq_of_lt savedFrameWord.1 savedFrameWord.2
  have fp : state.x Rv64.s0 = frame := atFrame
  simp only [Rv64.s0] at fp
  let restoredState : Rv64.Sem.St :=
    { state with pc := continuation, x := fun reg =>
        if reg = Rv64.zero then enc (base + (state.pc + 4 + 4 + 4 + 4) + 4)
        else if reg = Rv64.sp then frame + 16
        else if reg = Rv64.ra then base + continuation
        else if reg = Rv64.s0 then state.mem frame else state.x reg }
  refine ⟨rfl, resumed, restoredState, step, restored, ?_, rfl, ?_, ?_, ?_, rfl, rfl⟩
  · rw [rv64_decoded_sequence _ _ _ rv64ReturnSequence_decodes]
    simp [rv64ReturnSequence, List.foldlM_cons, Rv64.Sem.exec, Rv64.Sem.next,
      Rv64.Sem.iop, Rv64.Sem.setPc, Rv64.Sem.wx, Rv64.Sem.rx, Rv64.sp, Rv64.s0, Rv64.ra,
      Rv64.zero, fp, enc, frameMod, linkSlotMod, stackMod, frameAligned, linkSlotAligned,
      savedLink, savedFrameMod, linkMod, aligned, restoredState]
    refine ⟨funext fun reg => ?_, by omega⟩
    by_cases zero : reg = Rv64.zero <;> by_cases sp : reg = Rv64.sp <;>
      by_cases ra : reg = Rv64.ra <;> by_cases fp : reg = Rv64.s0 <;>
      simp_all [Rv64.zero, Rv64.sp, Rv64.ra, Rv64.s0]
  · rfl
  · rfl
  · rfl

/-- Execute the emitted epilogue words from a state with the caller's frame
pointer and link saved in the callee's frame header. -/
theorem checked_guarded_rv64_return_simulates
    (valid : validateGuardedFrameProgram rows labels entries owner post certificate = true)
    (call : rows[callPc]? = some (.call label)) (ret : rows[returnPc]? = some .ret)
    (linked : labels label = some entry) (owned : owner returnPc = some entry)
    (summary : entries entry = some info)
    (callerFacts : certificate.holds callPc caller)
    (returnedFacts : certificate.holds returnPc callee)
    (state : Rv64.Sem.St) (base frame : Int)
    (atFrame : Rv64.Sem.rx state Rv64.s0 = frame)
    (frameStart : 0 ≤ frame) (frameEnd : frame + 16 < W) (frameAligned : frame % 8 = 0)
    (savedFrameWord : Rv64.Sem.Word (state.mem frame))
    (baseAligned : base % 2 = 0)
    (linkWord : Rv64.Sem.Word (base + rowOffset rv64Bytes rows (callPc + 1)))
    (savedLink : state.mem (frame + 8) = base + rowOffset rv64Bytes rows (callPc + 1)) :
    ((select .ret).flatMap Rv64.emit = rv64ReturnSequence.map Rv64.Item.ins) ∧
    ∃ resumed final,
      resumeSource ⟨callPc + 1, caller⟩ (.halt callee) = .next (callPc + 1) resumed ∧
      certificate.holds (callPc + 1) resumed ∧
      (rv64ReturnSequence.map Rv64.encode).foldlM (fun st word => do
        Rv64.Sem.exec base (← Rv64.decode word) st) state = some final ∧
      final.pc = rowOffset rv64Bytes rows (callPc + 1) ∧
      Rv64.Sem.rx final Rv64.sp = frame + 16 ∧
      Rv64.Sem.rx final Rv64.s0 = state.mem frame ∧
      Rv64.Sem.rx final Rv64.ra = base + rowOffset rv64Bytes rows (callPc + 1) ∧
      final.mem = state.mem ∧ final.f = state.f := by
  have aligned : (base + rowOffset rv64Bytes rows (callPc + 1)) % 2 = 0 := by
    have := rv64_row_aligned rows (callPc + 1)
    omega
  exact rv64_return_simulates_at valid call ret linked owned summary callerFacts returnedFacts state base frame
    atFrame frameStart frameEnd frameAligned savedFrameWord _ aligned linkWord savedLink

private theorem rv64_row_length (row : Lir) :
    (4 : Int) * ((select row).flatMap Rv64.emit).length = ((select row).map rv64Bytes).sum := by
  generalize select row = instructions
  induction instructions with
  | nil => rfl
  | cons i rest ih =>
    simp only [List.flatMap_cons, List.length_append, List.map_cons, List.sum_cons, rv64Bytes,
      Int.natCast_add, Int.natCast_mul, Int.cast_ofNat_Int] at *
    omega

/-- A successful certified data row preserves the frame header and reaches
the physical offset assigned to its fallthrough row. -/
theorem checked_guarded_rv64_data_keeps_header
    (valid : validateGuardedFrameProgram rows labels entries owner post certificate = true)
    (lookup : rows[pc]? = some row) (before : certificate.holds pc source)
    (data : DataRow row) (success : lirStep row source = .ok updated)
    (fr : Rv64.Sem.Frame) (base : Int) (lab : Nat → Int) (frameOk : fr.Ok)
    (negFlips : Rv64.Sem.FNegFlips) (memory : Mach) (state : Rv64.Sem.St)
    (related : Rel source memory) (registers : Rv64.Sem.Corr fr false memory state)
    (fits : ∀ i ∈ select row, Rv64.Sem.Fits fr i) (heap : Rv64.Sem.RowHeap fr row source)
    (atRow : state.pc = 0) :
    sourceRow labels pc row source = .next (pc + 1) updated ∧
    (pc + 1 < rows.length ∧ owner (pc + 1) = owner pc) ∧
    ∃ after, Rel updated after ∧
      Rv64.Sem.Lands base (Rv64.Sem.code lab ((select row).flatMap Rv64.emit)) state fun final =>
        rowOffset rv64Bytes rows pc + final.pc = rowOffset rv64Bytes rows (pc + 1) ∧
        Rv64.Sem.Corr fr (Rv64.Sem.flagL (select row) false) after final ∧
        Rv64.Sem.FramePreserved fr state final := by
  have checked := guarded_frame_lookup valid lookup
  have operands := (guarded_frame_node_operands checked.2 before).1
  have typed : Typed row source := by
    cases row <;> first | exact operands | contradiction
  have step : sourceRow labels pc row source = .next (pc + 1) updated := by
    rw [Vesper.CodegenFlowValidation.data_source_row labels pc row source data, success]
    rfl
  obtain ⟨after, agrees, final, executed, next, corr, header⟩ :=
    Rv64.Sem.row_sim_keeps_header row source updated memory state fr base lab frameOk negFlips
      related data typed fits heap registers atRow success
  refine ⟨step, local_edge_topology checked.1 step, after, agrees, final, executed, ?_, corr, header⟩
  rw [rowOffset_next rv64Bytes lookup, next, Rv64.Sem.code_length]
  rw [rv64_row_length]

/-- A consecutive successful source trace of data rows with modeled
frame-fit and heap-index evidence at each row. -/
inductive Rv64DataPrefix (rows : List Lir) (fr : Rv64.Sem.Frame) :
    Nat → Store → List Lir → Store → Prop where
  | nil : Rv64DataPrefix rows fr pc state [] state
  | cons : rows[pc]? = some row → DataRow row → lirStep row state = .ok next →
      (∀ i ∈ select row, Rv64.Sem.Fits fr i) → Rv64.Sem.RowHeap fr row state →
      Rv64DataPrefix rows fr (pc + 1) next suffix final →
      Rv64DataPrefix rows fr pc state (row :: suffix) final

private theorem Rv64DataPrefix.code_length (run : Rv64DataPrefix rows fr pc source segment updated) :
    rowOffset rv64Bytes rows (pc + segment.length) = rowOffset rv64Bytes rows pc +
      4 * (segment.flatMap (fun row => (select row).flatMap Rv64.emit)).length := by
  induction run with
  | nil => simp
  | @cons pc row source next suffix updated lookup _ _ _ _ _ ih =>
    rw [rowOffset_next rv64Bytes lookup, ← rv64_row_length row] at ih
    simp only [List.length_cons, List.flatMap_cons, List.length_append, Int.natCast_add]
    rw [show pc + (suffix.length + 1) = pc + 1 + suffix.length by omega]
    omega

/-- The emitted instructions for a successful data prefix preserve the
header, reach the next physical row, and establish its certificate facts. -/
theorem checked_guarded_rv64_data_prefix
    (valid : validateGuardedFrameProgram rows labels entries owner post certificate = true)
    (frameOk : fr.Ok) (negFlips : Rv64.Sem.FNegFlips)
    (prefixRun : Rv64DataPrefix rows fr pc source segment updated)
    (owned : owner pc = some active) (before : certificate.holds pc source)
    (base : Int) (lab : Nat → Int) (memory : Mach) (state : Rv64.Sem.St)
    (related : Rel source memory) (registers : Rv64.Sem.Corr fr false memory state)
    (atStart : state.pc = 0) :
    let stop := pc + segment.length
    let items := segment.flatMap (fun row => (select row).flatMap Rv64.emit)
    owner stop = some active ∧ certificate.holds stop updated ∧
    ∃ after, Rel updated after ∧
      Rv64.Sem.Lands base (Rv64.Sem.code lab items) state fun final =>
        rowOffset rv64Bytes rows pc + final.pc = rowOffset rv64Bytes rows stop ∧
        Rv64.Sem.Corr fr false after final ∧ Rv64.Sem.FramePreserved fr state final := by
  induction prefixRun generalizing base lab memory state with
  | nil =>
    exact ⟨owned, before, memory, related, state, .refl _, by simp [atStart],
      registers, ⟨rfl, rfl, rfl, rfl⟩, fun _ _ => rfl⟩
  | @cons pc row source next suffix updated lookup data success fits heap _ ih =>
    obtain ⟨step, ⟨_, sameOwner⟩, middle, agrees, first, ran, firstPc, firstCorr, header1⟩ :=
      checked_guarded_rv64_data_keeps_header valid lookup before data success fr base lab frameOk
        negFlips memory state related registers fits heap atStart
    have framed : sourceFrameStep (program rows labels) pc source source [] =
        (.next (pc + 1) next, []) := by
      have shape : Vesper.CodegenControlFlow.Calls.sourceFrameRow labels pc row source source [] =
          Vesper.CodegenControlFlow.Calls.advanceFrame resumeSource [] (sourceRow labels pc row source) := by
        cases row <;> first | rfl | contradiction
      simp [sourceFrameStep, program, lookup, shape, step, Vesper.CodegenControlFlow.Calls.advanceFrame]
    have nextFacts :=
      (checked_guarded_frames_preserved valid owned before .empty framed).2.1
    let head := (select row).flatMap Rv64.emit
    have pcFirst : first.pc = 4 * head.length := by
      rw [rowOffset_next rv64Bytes lookup, ← rv64_row_length row] at firstPc
      dsimp [head]
      omega
    have reset : Rv64.Sem.Corr fr false middle (Rv64.Sem.setPc first 0) :=
      ⟨firstCorr.words, firstCorr.mwords, firstCorr.sp, firstCorr.s0, firstCorr.frame,
        firstCorr.r0, firstCorr.r1, by simp⟩
    obtain ⟨ownerEnd, endFacts, after, finalRel, final, rest, endPc, endCorr, header2⟩ :=
      ih (sameOwner.trans owned) nextFacts (base + 4 * head.length)
        (Rv64.Sem.shiftLab lab head.length) middle (Rv64.Sem.setPc first 0) agrees reset rfl
    refine ⟨?_, ?_, after, finalRel, _, Rv64.Sem.steps_seq ran pcFirst rest, ?_,
      endCorr.setPc _,
      ⟨header1.header.trans header2.header,
        fun address outside => (header2.outside address outside).trans (header1.outside address outside)⟩⟩
    · simpa only [List.length_cons, show pc + 1 + suffix.length = pc + (suffix.length + 1) by omega]
        using ownerEnd
    · simpa only [List.length_cons, show pc + 1 + suffix.length = pc + (suffix.length + 1) by omega]
        using endFacts
    · simp only [Rv64.Sem.setPc_pc, List.length_cons]
      rw [show pc + (suffix.length + 1) = pc + 1 + suffix.length by omega]
      dsimp [head] at pcFirst ⊢
      omega

/-- A certified data prefix ending at a return supplies the certificate and
saved words consumed by the emitted epilogue. The entire span executes in
the text address space and lands at the caller's continuation. -/
theorem checked_guarded_rv64_data_prefix_then_return
    (valid : validateGuardedFrameProgram rows labels entries owner post certificate = true)
    (call : rows[callPc]? = some (.call label))
    (linked : labels label = some entry) (summary : entries entry = some info)
    (callerFacts : certificate.holds callPc caller)
    (fr : Rv64.Sem.Frame) (frameOk : fr.Ok) (negFlips : Rv64.Sem.FNegFlips)
    (prefixRun : Rv64DataPrefix rows fr pc source segment callee)
    (ret : rows[pc + segment.length]? = some .ret)
    (owned : owner pc = some entry) (before : certificate.holds pc source)
    (base : Int) (lab : Nat → Int) (memory : Mach) (entered : Rv64.Sem.St)
    (textBefore : List Rv64.Inst) (beforeSize : 4 * textBefore.length = rowOffset rv64Bytes rows pc)
    (related : Rel source memory) (registers : Rv64.Sem.Corr fr false memory entered)
    (atStart : entered.pc = 0)
    (stackWord : fr.sp + 8 * fr.words + 16 < W)
    (baseAligned : base % 2 = 0)
    (linkWord : Rv64.Sem.Word (base + rowOffset rv64Bytes rows (callPc + 1)))
    (entryLink : entered.mem (fr.sp + 8 * fr.words + 8) = base + rowOffset rv64Bytes rows (callPc + 1)) :
    let items := segment.flatMap (fun row => (select row).flatMap Rv64.emit)
    let returnPc := pc + segment.length
    ((select .ret).flatMap Rv64.emit = rv64ReturnSequence.map Rv64.Item.ins) ∧
    ∃ after returning resumed final,
      Rv64.Sem.Steps (base + rowOffset rv64Bytes rows pc) (Rv64.Sem.code lab items) entered returning ∧
      rowOffset rv64Bytes rows pc + returning.pc = rowOffset rv64Bytes rows returnPc ∧
      Rel callee after ∧ Rv64.Sem.Corr fr false after returning ∧
      Rv64.Sem.FramePreserved fr entered returning ∧
      resumeSource ⟨callPc + 1, caller⟩ (.halt callee) = .next (callPc + 1) resumed ∧
      certificate.holds (callPc + 1) resumed ∧
      (rv64ReturnSequence.map Rv64.encode).foldlM (fun st word => do
        Rv64.Sem.exec base (← Rv64.decode word) st)
          (Rv64.Sem.setPc returning (rowOffset rv64Bytes rows pc + returning.pc)) = some final ∧
      Rv64.Sem.Steps base (textBefore ++ Rv64.Sem.code lab items ++ rv64ReturnSequence)
        (Rv64.Sem.setPc entered (rowOffset rv64Bytes rows pc)) final ∧
      final.pc = rowOffset rv64Bytes rows (callPc + 1) ∧
      Rv64.Sem.rx final Rv64.sp = fr.sp + 8 * fr.words + 16 ∧
      Rv64.Sem.rx final Rv64.s0 = entered.mem (fr.sp + 8 * fr.words) ∧ final.mem = returning.mem := by
  obtain ⟨ownerEnd, returnFacts, after, finalRel, returning, ran, returnPc, corr, header⟩ :=
    checked_guarded_rv64_data_prefix valid frameOk negFlips prefixRun owned before
      (base + rowOffset rv64Bytes rows pc) lab memory entered related registers atStart
  have nonneg := frameOk.nonneg
  have aligned := frameOk.aligned
  let returnState := Rv64.Sem.setPc returning (rowOffset rv64Bytes rows pc + returning.pc)
  obtain ⟨selected, resumed, final, step, facts, executed, nextPc, sp, fp, _, mem, _⟩ :=
    checked_guarded_rv64_return_simulates valid call ret linked ownerEnd summary callerFacts returnFacts
      returnState base _ corr.s0 (by omega) stackWord (by omega) (corr.mwords _)
      baseAligned linkWord (header.header.2.2.2.trans entryLink)
  have bodyTrace := Rv64.Sem.Steps.shift (base := base) textBefore (beforeSize ▸ ran.append rv64ReturnSequence)
  rw [beforeSize, atStart, Int.zero_add, Int.add_comm returning.pc, ← List.append_assoc] at bodyTrace
  have epiloguePc : returnState.pc =
      4 * (textBefore ++ Rv64.Sem.code lab (segment.flatMap (fun row => (select row).flatMap Rv64.emit))).length := by
    rw [List.length_append, Rv64.Sem.code_length, Int.natCast_add, Int.mul_add, beforeSize]
    simpa only [returnState, Rv64.Sem.setPc_pc, prefixRun.code_length] using returnPc
  have complete := bodyTrace.trans (rv64ReturnSequence_steps base _ returnState final epiloguePc executed)
  exact ⟨selected, after, returning, resumed, final, ran, returnPc, finalRel, corr, header,
    step, facts, executed, complete, nextPc, sp, fp.trans header.header.2.2.1, mem⟩

private theorem Rv64DataPrefix.row_slice (run : Rv64DataPrefix rows fr pc source segment updated) :
    rows.drop pc = segment ++ rows.drop (pc + segment.length) := by
  induction run with
  | nil => simp
  | @cons pc row source next suffix updated lookup _ _ _ _ _ ih =>
    obtain ⟨inBounds, identified⟩ := List.getElem?_eq_some_iff.mp lookup
    rw [List.drop_eq_getElem_cons inBounds, identified, ih]
    simp only [List.cons_append, List.length_cons]
    rw [show pc + (suffix.length + 1) = pc + 1 + suffix.length by omega]

private def rv64RowItems (rows : List Lir) : List Rv64.Item :=
  rows.flatMap (fun row => (select row).flatMap Rv64.emit)

private theorem rv64RowItems_length (rows : List Lir) :
    (4 : Int) * (rv64RowItems rows).length = rowOffset rv64Bytes rows rows.length := by
  simp only [rowOffset, List.take_length, rv64RowItems]
  induction rows with
  | nil => rfl
  | cons row rest ih =>
    simp only [List.flatMap_cons, List.length_append, List.map_append, List.sum_append,
      Int.natCast_add, Int.mul_add]
    rw [rv64_row_length, ih]

/-- Resolve user labels to row addresses. The fallback supplies linker
addresses for labels outside the row table, including trap stubs. -/
def rv64TextAddress (rows : List Lir) (labels : Vesper.CodegenControlFlow.Labels)
    (fallback : Nat → Int) (label : Nat) : Int :=
  ((labels label).map (rowOffset rv64Bytes rows)).getD (fallback label)

/-- Lay out the full row list using text-relative label addresses. -/
def rv64Text (rows : List Lir) (labels : Vesper.CodegenControlFlow.Labels)
    (fallback : Nat → Int) : List Rv64.Inst :=
  Rv64.Sem.code (rv64TextAddress rows labels fallback) (rv64RowItems rows)

private theorem rv64Text_row (lookup : rows[pc]? = some row)
    (labels : Vesper.CodegenControlFlow.Labels) (fallback : Nat → Int) :
    let addresses := rv64TextAddress rows labels fallback
    let head := rv64RowItems (rows.take pc)
    let leading := Rv64.Sem.code addresses head
    let current := Rv64.Sem.code (Rv64.Sem.shiftLab addresses head.length)
      ((select row).flatMap Rv64.emit)
    (4 : Int) * leading.length = rowOffset rv64Bytes rows pc ∧
    ∃ trailing, rv64Text rows labels fallback = leading ++ current ++ trailing := by
  obtain ⟨inBounds, identified⟩ := List.getElem?_eq_some_iff.mp lookup
  let head := rv64RowItems (rows.take pc)
  let addresses := rv64TextAddress rows labels fallback
  have headSize : (4 : Int) * head.length = rowOffset rv64Bytes rows pc := by
    rw [rv64RowItems_length]
    have takeLength : (rows.take pc).length = pc := by
      rw [List.length_take, Nat.min_eq_left (by omega)]
    have nested : (rows.take pc).take pc = rows.take pc := List.take_of_length_le (by omega)
    simp [rowOffset, takeLength, nested]
  have rowSplit : rows = rows.take pc ++ row :: rows.drop (pc + 1) := by
    calc
      rows = rows.take pc ++ rows.drop pc := (List.take_append_drop ..).symm
      _ = _ := by rw [List.drop_eq_getElem_cons inBounds, identified]
  have items := congrArg rv64RowItems rowSplit
  dsimp only
  refine ⟨by simpa only [Rv64.Sem.code_length] using headSize, ?_⟩
  unfold rv64Text
  rw [show rv64RowItems rows = head ++ ((select row).flatMap Rv64.emit ++ rv64RowItems (rows.drop (pc + 1))) by
    simpa only [rv64RowItems, List.flatMap_append, List.flatMap_cons, head] using items]
  rw [Rv64.Sem.code_append, Rv64.Sem.code_append]
  exact ⟨_, (List.append_assoc ..).symm⟩

/-- The certified data-and-return span runs inside the full row-layout text.
The start and return offsets and the intervening instruction slice are
derived from the row table. -/
theorem checked_guarded_rv64_data_prefix_in_text
    (valid : validateGuardedFrameProgram rows labels entries owner post certificate = true)
    (call : rows[callPc]? = some (.call label))
    (linked : labels label = some entry) (summary : entries entry = some info)
    (callerFacts : certificate.holds callPc caller)
    (fr : Rv64.Sem.Frame) (frameOk : fr.Ok) (negFlips : Rv64.Sem.FNegFlips)
    (prefixRun : Rv64DataPrefix rows fr pc source segment callee)
    (ret : rows[pc + segment.length]? = some .ret)
    (owned : owner pc = some entry) (before : certificate.holds pc source)
    (base : Int) (fallback : Nat → Int) (memory : Mach) (entered : Rv64.Sem.St)
    (related : Rel source memory) (registers : Rv64.Sem.Corr fr false memory entered)
    (atStart : entered.pc = 0)
    (stackWord : fr.sp + 8 * fr.words + 16 < W)
    (baseAligned : base % 2 = 0)
    (linkWord : Rv64.Sem.Word (base + rowOffset rv64Bytes rows (callPc + 1)))
    (entryLink : entered.mem (fr.sp + 8 * fr.words + 8) = base + rowOffset rv64Bytes rows (callPc + 1)) :
    ∃ resumed final,
      Rv64.Sem.Steps base (rv64Text rows labels fallback)
        (Rv64.Sem.setPc entered (rowOffset rv64Bytes rows pc)) final ∧
      resumeSource ⟨callPc + 1, caller⟩ (.halt callee) = .next (callPc + 1) resumed ∧
      certificate.holds (callPc + 1) resumed ∧
      final.pc = rowOffset rv64Bytes rows (callPc + 1) ∧
      Rv64.Sem.rx final Rv64.sp = fr.sp + 8 * fr.words + 16 ∧
      Rv64.Sem.rx final Rv64.s0 = entered.mem (fr.sp + 8 * fr.words) := by
  let head := rv64RowItems (rows.take pc)
  let addresses := rv64TextAddress rows labels fallback
  let headText := Rv64.Sem.code addresses head
  obtain ⟨inBounds, identified⟩ := List.getElem?_eq_some_iff.mp ret
  have headSize : (4 : Int) * headText.length = rowOffset rv64Bytes rows pc := by
    rw [Rv64.Sem.code_length, rv64RowItems_length]
    have takeLength : (rows.take pc).length = pc := by
      rw [List.length_take, Nat.min_eq_left (by omega)]
    have nested : (rows.take pc).take pc = rows.take pc :=
      List.take_of_length_le (by omega)
    simp [rowOffset, takeLength, nested]
  obtain ⟨selected, _, _, resumed, final, _, _, _, _, _, step, facts, _, ran, next, sp, fp, _⟩ :=
    checked_guarded_rv64_data_prefix_then_return valid call linked summary callerFacts fr frameOk negFlips
      prefixRun ret owned before base (Rv64.Sem.shiftLab addresses head.length) memory entered
      headText headSize related registers atStart stackWord baseAligned linkWord entryLink
  have splitRows : rows = rows.take pc ++ (segment ++ [.ret]) ++ rows.drop (pc + segment.length + 1) := by
    calc
      rows = rows.take pc ++ rows.drop pc := (List.take_append_drop ..).symm
      _ = _ := by
        rw [prefixRun.row_slice, List.drop_eq_getElem_cons inBounds, identified]
        simp only [List.append_assoc, List.singleton_append]
  let span := rv64RowItems segment ++ rv64ReturnSequence.map Rv64.Item.ins
  let tail := rv64RowItems (rows.drop (pc + segment.length + 1))
  have emitted : rv64RowItems rows = (head ++ span) ++ tail := by
    have splitItems := congrArg rv64RowItems splitRows
    simpa only [rv64RowItems, List.flatMap_append, List.flatMap_cons, List.flatMap_nil,
      List.append_nil, selected, head, span, tail] using splitItems
  have epilogue : ∀ lab, Rv64.Sem.code lab (rv64ReturnSequence.map Rv64.Item.ins) =
      rv64ReturnSequence := fun _ => rfl
  have joined : Rv64.Sem.code addresses (head ++ span) =
      headText ++ Rv64.Sem.code (Rv64.Sem.shiftLab addresses head.length) (rv64RowItems segment) ++
        rv64ReturnSequence := by
    rw [Rv64.Sem.code_append addresses head span]
    rw [show span = _ ++ _ from rfl, Rv64.Sem.code_append, epilogue]
    simp only [headText, List.append_assoc]
  have full : rv64Text rows labels fallback = Rv64.Sem.code addresses (head ++ span) ++
      Rv64.Sem.code (Rv64.Sem.shiftLab addresses (head ++ span).length) tail := by
    unfold rv64Text
    rw [emitted, Rv64.Sem.code_append]
  refine ⟨resumed, final, ?_, step, facts, next, sp, fp⟩
  rw [full, joined]
  exact ran.append _

/-- A checked body trace carries the header installed at entry to the
decoded epilogue, which then reaches the certified caller continuation. -/
theorem checked_guarded_rv64_body_then_return
    (valid : validateGuardedFrameProgram rows labels entries owner post certificate = true)
    (call : rows[callPc]? = some (.call label)) (ret : rows[returnPc]? = some .ret)
    (linked : labels label = some entry) (owned : owner returnPc = some entry)
    (summary : entries entry = some info)
    (callerFacts : certificate.holds callPc caller)
    (returnedFacts : certificate.holds returnPc callee)
    (fr : Rv64.Sem.Frame) (frameOk : fr.Ok)
    (body : Rv64.Sem.Steps base code entered returning)
    (checked : ∀ current instruction next, Rv64.Sem.Steps base code entered current →
      Rv64.Sem.fetch code current.pc = some instruction → Rv64.Sem.exec base instruction current = some next →
      Rv64.Sem.Steps base code next returning → Rv64.Sem.FrameBodyInstruction fr current instruction)
    (entryFrame : Rv64.Sem.rx entered Rv64.s0 = fr.sp + 8 * fr.words)
    (stackWord : fr.sp + 8 * fr.words + 16 < W)
    (savedFrameWord : Rv64.Sem.Word (entered.mem (fr.sp + 8 * fr.words)))
    (baseAligned : base % 2 = 0)
    (linkWord : Rv64.Sem.Word (base + rowOffset rv64Bytes rows (callPc + 1)))
    (entryLink : entered.mem (fr.sp + 8 * fr.words + 8) = base + rowOffset rv64Bytes rows (callPc + 1)) :
    Rv64.Sem.FramePreserved fr entered returning ∧
    ∃ resumed final,
      resumeSource ⟨callPc + 1, caller⟩ (.halt callee) = .next (callPc + 1) resumed ∧
      certificate.holds (callPc + 1) resumed ∧
      (rv64ReturnSequence.map Rv64.encode).foldlM (fun st word => do
        Rv64.Sem.exec base (← Rv64.decode word) st) returning = some final ∧
      final.pc = rowOffset rv64Bytes rows (callPc + 1) ∧
      Rv64.Sem.rx final Rv64.sp = fr.sp + 8 * fr.words + 16 ∧
      Rv64.Sem.rx final Rv64.s0 = entered.mem (fr.sp + 8 * fr.words) ∧ final.mem = returning.mem := by
  have same := Rv64.Sem.checked_body_keeps_frame_header frameOk body checked
  have frame := same.header.2.1.trans entryFrame
  have savedFrame := same.header.2.2.1
  have savedLink := same.header.2.2.2.trans entryLink
  have nonneg := frameOk.nonneg
  have aligned := frameOk.aligned
  obtain ⟨_, resumed, final, step, facts, executed, pc, sp, fp, _, mem, _⟩ :=
    checked_guarded_rv64_return_simulates valid call ret linked owned summary callerFacts returnedFacts
      returning base _ frame (by omega) stackWord (by omega) (savedFrame.symm ▸ savedFrameWord)
      baseAligned linkWord savedLink
  exact ⟨same, resumed, final, step, facts, executed, pc, sp, fp.trans savedFrame, mem⟩

/-- Displacements from each ISA's reference address for a selected zero test.
RV64 references the `jal` after the inverted comparison, while x86-64
references the end of the near conditional branch. -/
def branchZeroDisplacements (rows : List Lir) (pc target condition : Nat)
    (win : Bool) (frame : Nat) : Int × Int × Int :=
  let load := M.ld .r0 (.slot condition)
  let a64 := rowOffset a64Words rows target - (rowOffset a64Words rows pc + a64Words load)
  let rv64 := rowOffset rv64Bytes rows target - (rowOffset rv64Bytes rows pc + rv64Bytes load + 4)
  let x64 := rowOffset (x64Bytes win frame) rows target -
    (rowOffset (x64Bytes win frame) rows pc + x64Bytes win frame load + x64Bytes win frame (.bz 0))
  (a64, rv64, x64)

theorem checked_guarded_branch_zero_encodings
    (valid : validateGuardedFrameProgram rows labels entries owner post certificate = true)
    (lookup : rows[pc]? = some (.branchZero condition label)) (linked : labels label = some target)
    (win : Bool) (frame : Nat)
    (reachable : let (a64, rv64, x64) := branchZeroDisplacements rows pc target condition win frame
      A64.Fits 18 a64 ∧ (-2 ^ 20 ≤ rv64 ∧ rv64 < 2 ^ 20 ∧ rv64 % 2 = 0) ∧
      -2 ^ 31 ≤ x64 ∧ x64 < 2 ^ 31) :
    let (a64, rv64, x64) := branchZeroDisplacements rows pc target condition win frame
    let load := M.ld .r0 (.slot condition)
    let x64Field := X64.rel32 x64
    let x64Signed : Int := if x64Field < 2 ^ 31 then x64Field else (x64Field : Int) - 2 ^ 32
    target < rows.length ∧ owner target = owner pc ∧
    pc + 1 < rows.length ∧ owner (pc + 1) = owner pc ∧
    ((select (.branchZero condition label)).flatMap A64.emit =
        A64.emit load ++ [.br (.cbz 0) label] ∧
      A64.decode (A64.encode (.cbz 0 a64)) = some (.cbz 0 a64) ∧
      4 * (rowOffset a64Words rows pc + a64Words load + a64) = 4 * rowOffset a64Words rows target ∧
      rowOffset a64Words rows (pc + 1) = rowOffset a64Words rows pc + a64Words load + 1) ∧
    ((select (.branchZero condition label)).flatMap Rv64.emit =
        Rv64.emit load ++ [.ins (.branch .bne Rv64.a0 Rv64.zero 8), .jump Rv64.zero label] ∧
      Rv64.decode (Rv64.encode (.branch .bne Rv64.a0 Rv64.zero 8)) =
        some (.branch .bne Rv64.a0 Rv64.zero 8) ∧
      Rv64.decode (Rv64.encode (.jal Rv64.zero rv64)) = some (.jal Rv64.zero rv64) ∧
      rowOffset rv64Bytes rows pc + rv64Bytes load + 4 + rv64 = rowOffset rv64Bytes rows target ∧
      rowOffset rv64Bytes rows (pc + 1) = rowOffset rv64Bytes rows pc + rv64Bytes load + 8) ∧
    ((select (.branchZero condition label)).flatMap (X64.emit win frame) =
        X64.emit win frame load ++ [.ins (.alu .test 0 0), .br (.jcc X64.JE) label] ∧
      X64.decode (X64.encode (.jcc X64.JE x64Field)) = some (.jcc X64.JE x64Field, []) ∧
      rowOffset (x64Bytes win frame) rows pc + x64Bytes win frame load +
        x64Bytes win frame (.bz label) + x64Signed = rowOffset (x64Bytes win frame) rows target ∧
      rowOffset (x64Bytes win frame) rows (pc + 1) = rowOffset (x64Bytes win frame) rows pc +
        x64Bytes win frame load + x64Bytes win frame (.bz label)) := by
  have edges := (guarded_frame_lookup valid lookup).1
  have topology : target < rows.length ∧ owner target = owner pc ∧
      pc + 1 < rows.length ∧ owner (pc + 1) = owner pc := by
    cases found : owner pc with
    | none => simp [checkFrameEdges, found] at edges
    | some entry =>
      simp only [checkFrameEdges, found, linked, Option.map_some, Option.getD_some,
        Bool.and_eq_true, decide_eq_true_eq, beq_iff_eq] at edges
      exact ⟨edges.2.2.1, edges.2.2.2, edges.2.1.1, edges.2.1.2⟩
  obtain ⟨targetBound, targetOwner, fallBound, fallOwner⟩ := topology
  dsimp only [branchZeroDisplacements] at reachable ⊢
  rcases reachable with ⟨a64Reach, rv64Reach, x64Reach⟩
  refine ⟨targetBound, targetOwner, fallBound, fallOwner, ⟨rfl, ?_, ?_, ?_⟩,
    ⟨rfl, ?_, ?_, ?_, ?_⟩, ⟨rfl, ?_, ?_, ?_⟩⟩
  · exact (A64.decode_encode (.cbz 0 _) ⟨by decide, a64Reach⟩).2
  · omega
  · rw [rowOffset_next a64Words lookup]
    simp [select, a64Words, A64.emit, Int.add_assoc]
  · exact (Rv64.decode_encode (.branch .bne Rv64.a0 Rv64.zero 8) (by decide)).2
  · exact (Rv64.decode_encode (.jal Rv64.zero _) ⟨by decide, rv64Reach⟩).2
  · omega
  · rw [rowOffset_next rv64Bytes lookup]
    simp [select, rv64Bytes, Rv64.emit, Rv64.branchTo, Int.add_assoc]
  · have h (d : Int) : X64.rel32 d < 2 ^ 32 := by unfold X64.rel32; omega
    simpa only [List.append_nil] using X64.decode_encode (.jcc X64.JE _) ⟨by decide, h _⟩ []
  · have size (l : Nat) : x64Bytes win frame (.bz l) = x64Bytes win frame (.bz 0) := rfl
    rw [size]
    unfold X64.rel32
    split <;> omega
  · rw [rowOffset_next (x64Bytes win frame) lookup]
    simp [select, Int.add_assoc]

/-- The selected AArch64 `CBZ` reads X0 and measures its displacement in
instruction words from its own address. -/
def a64ZeroSuccessor (word : Nat) (address value : Int) : Option Int :=
  match A64.decode word with
  | some (.cbz 0 displacement) =>
    some (address + 4 * (if value = 0 then displacement else 1))
  | _ => none

/-- The selected x86-64 `TEST` sets ZF exactly when its RAX input is zero.
The following `JE` uses a signed displacement from the end of the pair. -/
def x64ZeroSuccessor (bytes : List Nat) (nextAddress value : Int) : Option Int :=
  match X64.decode bytes with
  | some (.alu .test 0 0, tail) =>
    match X64.decode tail with
    | some (.jcc condition field, []) =>
      if condition != X64.JE then none else
        let displacement : Int := if field < 2 ^ 31 then field else (field : Int) - 2 ^ 32
        some (nextAddress + (if value = 0 then displacement else 0))
    | _ => none
  | _ => none

theorem a64_zero_successor_translate (word : Nat) (address origin value : Int) :
    a64ZeroSuccessor word (origin + address) value =
      (a64ZeroSuccessor word address value).map (origin + ·) := by
  unfold a64ZeroSuccessor
  split <;> simp [Int.add_assoc]

theorem x64_zero_successor_translate (bytes : List Nat) (address origin value : Int) :
    x64ZeroSuccessor bytes (origin + address) value =
      (x64ZeroSuccessor bytes address value).map (origin + ·) := by
  unfold x64ZeroSuccessor
  split
  next tail => split <;> simp [Int.add_assoc]
  next => rfl

/-- After the condition load, the decoded AArch64 and x86-64 branches choose
the same byte address as the certified source successor on either outcome. -/
theorem checked_guarded_a64_x64_zero_successors
    (valid : validateGuardedFrameProgram rows labels entries owner post certificate = true)
    (lookup : rows[pc]? = some (.branchZero condition label)) (linked : labels label = some target)
    (win : Bool) (frame : Nat) (memory : Store)
    (reachable : let (a64, rv64, x64) := branchZeroDisplacements rows pc target condition win frame
      A64.Fits 18 a64 ∧ (-2 ^ 20 ≤ rv64 ∧ rv64 < 2 ^ 20 ∧ rv64 % 2 = 0) ∧
      -2 ^ 31 ≤ x64 ∧ x64 < 2 ^ 31) :
    let (a64, _, x64) := branchZeroDisplacements rows pc target condition win frame
    let load := M.ld .r0 (.slot condition)
    let value := memory (.slot condition)
    let next := if value = 0 then target else pc + 1
    let a64Address := 4 * (rowOffset a64Words rows pc + a64Words load)
    let x64End := rowOffset (x64Bytes win frame) rows pc + x64Bytes win frame load +
      x64Bytes win frame (.bz label)
    sourceRow labels pc (.branchZero condition label) memory = .next next memory ∧
    a64ZeroSuccessor (A64.encode (.cbz 0 a64)) a64Address value =
      some (4 * rowOffset a64Words rows next) ∧
    x64ZeroSuccessor (X64.encode (.alu .test 0 0) ++ X64.encode (.jcc X64.JE (X64.rel32 x64)))
      x64End value = some (rowOffset (x64Bytes win frame) rows next) := by
  obtain ⟨_, _, _, _, ⟨_, a64Decode, a64Taken, a64Fall⟩, _,
    ⟨_, x64Decode, x64Taken, x64Fall⟩⟩ :=
    checked_guarded_branch_zero_encodings valid lookup linked win frame reachable
  have testDecode := X64.decode_encode (.alu .test 0 0) (by decide)
    (X64.encode (.jcc X64.JE (X64.rel32 (branchZeroDisplacements rows pc target condition win frame).2.2)))
  dsimp only [branchZeroDisplacements] at testDecode ⊢
  by_cases zero : memory (.slot condition) = 0
  · refine ⟨by simp [sourceRow, jump, linked, zero], ?_, ?_⟩
    · simp only [a64ZeroSuccessor, a64Decode, zero, ite_true, Option.some.injEq]
      omega
    · simpa [x64ZeroSuccessor, testDecode, x64Decode, zero] using x64Taken
  · refine ⟨by simp [sourceRow, zero], ?_, ?_⟩
    · simp only [a64ZeroSuccessor, a64Decode, zero, ite_false, Option.some.injEq]
      omega
    · simpa [x64ZeroSuccessor, testDecode, x64Decode, zero] using x64Fall.symm

private def branchSlotWordBytes : Nat := 8

def a64LoadedZeroSuccessor (load branch : Nat) (stack branchAddress : Int)
    (words : Int → Int) : Option Int :=
  match A64.decode load with
  | some (.ldr 0 base slot) =>
    if base = A64.sp then
      a64ZeroSuccessor branch branchAddress (words (stack + (slot * branchSlotWordBytes : Nat)))
    else none
  | _ => none

def x64LoadedZeroSuccessor (bytes : List Nat) (stack nextAddress : Int)
    (words : Int → Int) : Option Int :=
  match X64.decode bytes with
  | some (.load 0 .rsp displacement, tail) =>
    if displacement < 2 ^ 31 then
      x64ZeroSuccessor tail nextAddress (words (stack + displacement))
    else none
  | _ => none

/-- Decode the selected stack load before evaluating the branch at a text
origin. The memory premises relate the addressed word to the source slot. -/
theorem checked_guarded_a64_x64_loaded_zero_successors
    (valid : validateGuardedFrameProgram rows labels entries owner post certificate = true)
    (lookup : rows[pc]? = some (.branchZero condition label)) (linked : labels label = some target)
    (win : Bool) (frame : Nat) (memory : Store)
    (a64Stack x64Stack a64Origin x64Origin : Int) (a64Memory x64Memory : Int → Int)
    (a64Word : a64Memory (a64Stack + (condition * branchSlotWordBytes : Nat)) = memory (.slot condition))
    (x64Word : x64Memory (x64Stack + (condition * branchSlotWordBytes : Nat)) = memory (.slot condition))
    (slotBound : condition < 4096)
    (reachable : let (a64, rv64, x64) := branchZeroDisplacements rows pc target condition win frame
      A64.Fits 18 a64 ∧ (-2 ^ 20 ≤ rv64 ∧ rv64 < 2 ^ 20 ∧ rv64 % 2 = 0) ∧
      -2 ^ 31 ≤ x64 ∧ x64 < 2 ^ 31) :
    let (a64, _, x64) := branchZeroDisplacements rows pc target condition win frame
    let load := M.ld .r0 (.slot condition)
    let next := if memory (.slot condition) = 0 then target else pc + 1
    let a64Address := 4 * (rowOffset a64Words rows pc + a64Words load)
    let x64End := rowOffset (x64Bytes win frame) rows pc + x64Bytes win frame load +
      x64Bytes win frame (.bz label)
    let a64Load := A64.Inst.ldr 0 A64.sp condition
    let x64Load := X64.Inst.load 0 .rsp (condition * branchSlotWordBytes)
    A64.emit load = [.ins a64Load] ∧ X64.emit win frame load = [.ins x64Load] ∧
    sourceRow labels pc (.branchZero condition label) memory = .next next memory ∧
    a64LoadedZeroSuccessor (A64.encode a64Load) (A64.encode (.cbz 0 a64))
      a64Stack (a64Origin + a64Address) a64Memory = some (a64Origin + 4 * rowOffset a64Words rows next) ∧
    x64LoadedZeroSuccessor (X64.encode x64Load ++ X64.encode (.alu .test 0 0) ++
      X64.encode (.jcc X64.JE (X64.rel32 x64))) x64Stack (x64Origin + x64End) x64Memory =
        some (x64Origin + rowOffset (x64Bytes win frame) rows next) := by
  obtain ⟨source, a64Branch, x64Branch⟩ :=
    checked_guarded_a64_x64_zero_successors valid lookup linked win frame memory reachable
  have a64Decode := (A64.decode_encode (.ldr 0 A64.sp condition) ⟨by decide, by decide, slotBound⟩).2
  have x64Bound : condition * branchSlotWordBytes < 2 ^ 31 := by
    unfold branchSlotWordBytes
    omega
  have x64Decode := X64.decode_encode (.load 0 .rsp (condition * branchSlotWordBytes))
    ⟨by decide, by omega⟩ (X64.encode (.alu .test 0 0) ++
      X64.encode (.jcc X64.JE (X64.rel32 (branchZeroDisplacements rows pc target condition win frame).2.2)))
  dsimp only [branchZeroDisplacements] at x64Decode ⊢
  refine ⟨rfl, rfl, source, ?_, ?_⟩
  · simpa only [a64LoadedZeroSuccessor, a64Decode, ite_true, a64Word,
      a64_zero_successor_translate, Option.map_some] using
      congrArg (Option.map (a64Origin + ·)) a64Branch
  · simpa only [x64LoadedZeroSuccessor, List.append_assoc, x64Decode,
      x64Bound, ite_true, x64Word, x64_zero_successor_translate, Option.map_some] using
      congrArg (Option.map (x64Origin + ·)) x64Branch

/-- Execute the decoded RV64 branch pair after the condition load. The
local BNE skips the JAL for a nonzero operand. -/
def runRv64Branch (base : Int) (branch jumpWord : Nat) (state : Rv64.Sem.St) :
    Option Rv64.Sem.St := do
  let first ← Rv64.decode branch
  let next ← Rv64.Sem.exec base first state
  if next.pc = state.pc + 4 then
    Rv64.Sem.exec base (← Rv64.decode jumpWord) next
  else
    some next

/-- The decoded branch pair reaches the byte address of the same successor
as the certified source row, given the state after its condition load. -/
theorem checked_guarded_rv64_branch_simulates
    (valid : validateGuardedFrameProgram rows labels entries owner post certificate = true)
    (lookup : rows[pc]? = some (.branchZero condition label)) (linked : labels label = some target)
    (state : Rv64.Sem.St) (memory : Store) (base : Int)
    (atBranch : state.pc = rowOffset rv64Bytes rows pc + rv64Bytes (.ld .r0 (.slot condition)))
    (loaded : Rv64.Sem.rx state Rv64.a0 = memory (.slot condition))
    (reachable : let offset := rowOffset rv64Bytes rows target - (state.pc + 4);
      -2 ^ 20 ≤ offset ∧ offset < 2 ^ 20 ∧ offset % 2 = 0) :
    let next := if memory (.slot condition) = 0 then target else pc + 1
    let branch := Rv64.encode (.branch .bne Rv64.a0 Rv64.zero 8)
    let jumpWord := Rv64.encode (.jal Rv64.zero (rowOffset rv64Bytes rows target - (state.pc + 4)))
    sourceRow labels pc (.branchZero condition label) memory = .next next memory ∧
    next < rows.length ∧ owner next = owner pc ∧
    ((select (.branchZero condition label)).flatMap Rv64.emit =
      Rv64.emit (.ld .r0 (.slot condition)) ++
        [.ins (.branch .bne Rv64.a0 Rv64.zero 8), .jump Rv64.zero label]) ∧
    ∃ final, runRv64Branch base branch jumpWord state = some final ∧
      final.pc = rowOffset rv64Bytes rows next ∧ final.mem = state.mem ∧ final.f = state.f ∧
      ∀ reg, Rv64.Sem.rx final reg = Rv64.Sem.rx state reg := by
  dsimp only
  have source : sourceRow labels pc (.branchZero condition label) memory =
      .next (if memory (.slot condition) = 0 then target else pc + 1) memory := by
    by_cases zero : memory (.slot condition) = 0 <;> simp [sourceRow, jump, linked, zero]
  have localEdge := local_edge_topology (guarded_frame_lookup valid lookup).1 source
  have first := (Rv64.decode_encode (.branch .bne Rv64.a0 Rv64.zero 8) (by decide)).2
  have second := (Rv64.decode_encode
    (.jal Rv64.zero (rowOffset rv64Bytes rows target - (state.pc + 4))) ⟨by decide, reachable⟩).2
  have zeroReg : Rv64.Sem.rx state Rv64.zero = 0 := rfl
  refine ⟨source, localEdge.1, localEdge.2, rfl, ?_⟩
  by_cases zero : memory (.slot condition) = 0
  · simp only [ite_eq_left zero]
    refine ⟨Rv64.Sem.setPc (Rv64.Sem.wx state Rv64.zero (base + (state.pc + 4) + 4))
        (rowOffset rv64Bytes rows target), ?_, rfl, rfl, rfl, ?_⟩
    · simp [runRv64Branch, first, second, Rv64.Sem.exec, Rv64.Sem.bcond,
        loaded, zeroReg, zero, Rv64.Sem.setPc, Rv64.Sem.wx]
    · intro reg
      by_cases fixed : reg = 0 <;> simp [Rv64.Sem.rx, Rv64.Sem.wx, Rv64.Sem.setPc, Rv64.zero, fixed]
  · simp only [ite_eq_right zero]
    have fall : rowOffset rv64Bytes rows (pc + 1) = state.pc + 8 := by
      rw [rowOffset_next rv64Bytes lookup, atBranch]
      simp [select, rv64Bytes, Rv64.emit, Rv64.branchTo, Int.add_assoc]
    refine ⟨Rv64.Sem.setPc state (state.pc + 8), ?_, fall.symm, rfl, rfl, fun _ => rfl⟩
    have skips : state.pc + 8 ≠ state.pc + 4 := by omega
    simp [runRv64Branch, first, Rv64.Sem.exec, Rv64.Sem.bcond,
      loaded, zeroReg, zero, Rv64.Sem.setPc, skips]

theorem checked_guarded_jump_encodings
    (valid : validateGuardedFrameProgram rows labels entries owner post certificate = true)
    (lookup : rows[pc]? = some (.jump label)) (linked : labels label = some target)
    (a64Reach : A64.Fits 25 (rowOffset a64Words rows target - rowOffset a64Words rows pc))
    (rv64Reach : let d := rowOffset rv64Bytes rows target - rowOffset rv64Bytes rows pc;
      -2 ^ 20 ≤ d ∧ d < 2 ^ 20 ∧ d % 2 = 0)
    (x64Reach : let d := rowOffset (x64Bytes win frame) rows target - (rowOffset (x64Bytes win frame) rows pc + 5);
      -2 ^ 31 ≤ d ∧ d < 2 ^ 31) :
    let a64 := rowOffset a64Words rows target - rowOffset a64Words rows pc
    let rv64 := rowOffset rv64Bytes rows target - rowOffset rv64Bytes rows pc
    let x64 := X64.rel32 (rowOffset (x64Bytes win frame) rows target - (rowOffset (x64Bytes win frame) rows pc + 5))
    let x64Signed : Int := if x64 < 2 ^ 31 then x64 else (x64 : Int) - 2 ^ 32
    target < rows.length ∧ owner target = owner pc ∧
    ((select (.jump label)).flatMap A64.emit = [.br .b label] ∧
      A64.decode (A64.encode (.b a64)) = some (.b a64) ∧
      4 * (rowOffset a64Words rows pc + a64) = 4 * rowOffset a64Words rows target) ∧
    ((select (.jump label)).flatMap Rv64.emit = [.jump Rv64.zero label] ∧
      Rv64.decode (Rv64.encode (.jal Rv64.zero rv64)) = some (.jal Rv64.zero rv64) ∧
      rowOffset rv64Bytes rows pc + rv64 = rowOffset rv64Bytes rows target) ∧
    ((select (.jump label)).flatMap (X64.emit win frame) = [.br .jmp label] ∧
      X64.decode (X64.encode (.jmp x64)) = some (.jmp x64, []) ∧
      rowOffset (x64Bytes win frame) rows pc + 5 + x64Signed =
        rowOffset (x64Bytes win frame) rows target) := by
  have edges := (guarded_frame_lookup valid lookup).1
  have topology : target < rows.length ∧ owner target = owner pc := by
    cases found : owner pc with
    | none => simp [checkFrameEdges, found] at edges
    | some entry =>
      simp only [checkFrameEdges, found, linked, Option.map_some, Option.getD_some,
        Bool.and_eq_true, decide_eq_true_eq, beq_iff_eq] at edges
      exact edges.2
  dsimp only at rv64Reach x64Reach ⊢
  refine ⟨topology.1, topology.2, ⟨rfl, ?_, ?_⟩, ⟨rfl, ?_, ?_⟩, ⟨rfl, ?_, ?_⟩⟩
  · exact (A64.decode_encode (.b _) a64Reach).2
  · omega
  · exact (Rv64.decode_encode (.jal Rv64.zero _) ⟨by decide, rv64Reach⟩).2
  · omega
  · have h (d : Int) : X64.rel32 d < 2 ^ 32 := by unfold X64.rel32; omega
    simpa only [List.append_nil] using X64.decode_encode (.jmp _) (h _) []
  · unfold X64.rel32
    split <;> omega

/-- A certified RV64 jump fetches its JAL from the complete row-layout text
and reaches the target row without changing observable registers or memory. -/
theorem checked_guarded_rv64_jump_in_text
    (valid : validateGuardedFrameProgram rows labels entries owner post certificate = true)
    (lookup : rows[pc]? = some (.jump label)) (linked : labels label = some target)
    (owned : owner pc = some active) (before : certificate.holds pc memory)
    (state : Rv64.Sem.St) (base : Int) (fallback : Nat → Int)
    (atJump : state.pc = rowOffset rv64Bytes rows pc)
    (reachable : let offset := rowOffset rv64Bytes rows target - rowOffset rv64Bytes rows pc;
      -2 ^ 20 ≤ offset ∧ offset < 2 ^ 20 ∧ offset % 2 = 0) :
    let instruction := Rv64.Inst.jal Rv64.zero (rowOffset rv64Bytes rows target - rowOffset rv64Bytes rows pc)
    sourceRow labels pc (.jump label) memory = .next target memory ∧
    target < rows.length ∧ owner target = some active ∧ certificate.holds target memory ∧
    Rv64.Sem.fetch (rv64Text rows labels fallback) state.pc = some instruction ∧
    Rv64.decode (Rv64.encode instruction) = some instruction ∧
    ∃ final, Rv64.Sem.Steps base (rv64Text rows labels fallback) state final ∧
      final.pc = rowOffset rv64Bytes rows target ∧ final.mem = state.mem ∧ final.f = state.f ∧
      Rv64.Sem.Word (final.x 0) ∧
      ∀ reg, Rv64.Sem.rx final reg = Rv64.Sem.rx state reg := by
  have step : sourceRow labels pc (.jump label) memory = .next target memory := by
    simp [sourceRow, jump, linked]
  have framed : sourceFrameStep (program rows labels) pc memory memory [] = (.next target memory, []) := by
    simp [sourceFrameStep, program, lookup, Vesper.CodegenControlFlow.Calls.sourceFrameRow, step,
      Vesper.CodegenControlFlow.Calls.advanceFrame]
  have ⟨bound, sameOwner⟩ := local_edge_topology (guarded_frame_lookup valid lookup).1 step
  have facts := (checked_guarded_frames_preserved valid owned before .empty framed).2.1
  obtain ⟨size, tail, text⟩ := rv64Text_row lookup labels fallback
  let head := rv64RowItems (rows.take pc)
  let addresses := rv64TextAddress rows labels fallback
  let leading := Rv64.Sem.code addresses head
  let instruction := Rv64.Inst.jal Rv64.zero (rowOffset rv64Bytes rows target - rowOffset rv64Bytes rows pc)
  have resolved : addresses label = rowOffset rv64Bytes rows target := by
    simp [addresses, rv64TextAddress, linked]
  have rowCode : Rv64.Sem.code (Rv64.Sem.shiftLab addresses head.length)
      ((select (.jump label)).flatMap Rv64.emit) = [instruction] := by
    have headSize : (4 : Int) * head.length = rowOffset rv64Bytes rows pc := by
      simpa only [Rv64.Sem.code_length, head, addresses] using size
    change [Rv64.Inst.jal Rv64.zero (addresses label - 4 * head.length - 4 * (0 : Nat))] = _
    simp [resolved, headSize, instruction]
  have fetched : Rv64.Sem.fetch (rv64Text rows labels fallback) state.pc = some instruction := by
    change rv64Text rows labels fallback = leading ++
      Rv64.Sem.code (Rv64.Sem.shiftLab addresses head.length) ((select (.jump label)).flatMap Rv64.emit) ++ tail at text
    rw [rowCode] at text
    have pc : state.pc = 4 * leading.length := atJump.trans size.symm
    unfold Rv64.Sem.fetch
    rw [ite_eq_left (by omega), show (state.pc / 4).toNat = leading.length by omega, text, List.append_assoc]
    simp
  let final := Rv64.Sem.setPc (Rv64.Sem.wx state Rv64.zero (base + state.pc + 4))
    (rowOffset rv64Bytes rows target)
  have exec : Rv64.Sem.exec base instruction state = some final := by
    simp [Rv64.Sem.exec, instruction, final, atJump]
  refine ⟨step, bound, sameOwner.trans owned, facts, fetched,
    (Rv64.decode_encode instruction ⟨by decide, reachable⟩).2,
    final, .step _ _ _ instruction fetched exec (.refl _), rfl, rfl, rfl, Rv64.Sem.word_mod _, ?_⟩
  intro reg
  by_cases fixed : reg = 0 <;>
    simp [final, Rv64.Sem.rx, Rv64.Sem.wx, Rv64.Sem.setPc, Rv64.zero, fixed]

private theorem rv64_branch_in_layout
    (valid : validateGuardedFrameProgram rows labels entries owner post certificate = true)
    (lookup : rows[pc]? = some (.branchZero condition label)) (linked : labels label = some target)
    (owned : owner pc = some active) (before : certificate.holds pc source)
    (fr : Rv64.Sem.Frame) (frameOk : fr.Ok) (negFlips : Rv64.Sem.FNegFlips)
    (memory : Mach) (state : Rv64.Sem.St) (base : Int) (fallback : Nat → Int)
    (related : Rel source memory) (registers : Rv64.Sem.Corr fr false memory state)
    (atRow : state.pc = rowOffset rv64Bytes rows pc) (slot : fr.Valid (.slot condition))
    (text leading trailing : List Rv64.Inst)
    (size : (4 : Int) * leading.length = rowOffset rv64Bytes rows pc)
    (layout : text = leading ++
      Rv64.Sem.code (fun label => rv64TextAddress rows labels fallback label - 4 * leading.length)
        ((select (.branchZero condition label)).flatMap Rv64.emit) ++ trailing)
    (reachable : let offset := rowOffset rv64Bytes rows target -
        (state.pc + rv64Bytes (.ld .r0 (.slot condition)) + 4);
      -2 ^ 20 ≤ offset ∧ offset < 2 ^ 20 ∧ offset % 2 = 0) :
    let next := if source (.slot condition) = 0 then target else pc + 1
    sourceRow labels pc (.branchZero condition label) source = .next next source ∧
    next < rows.length ∧ owner next = some active ∧ certificate.holds next source ∧
    ∃ final, Rv64.Sem.Steps base text state final ∧
      final.pc = rowOffset rv64Bytes rows next ∧
      Rv64.Sem.Corr fr false (setReg memory .r0 (memory.mem (.slot condition))) final ∧
      Rv64.Sem.FramePreserved fr state final := by
  let load := M.ld .r0 (.slot condition)
  let branch := Rv64.Inst.branch .bne Rv64.a0 Rv64.zero 8
  let offset := rowOffset rv64Bytes rows target - (state.pc + rv64Bytes load + 4)
  let jumpInst := Rv64.Inst.jal Rv64.zero offset
  let addresses := rv64TextAddress rows labels fallback
  let localLab := fun label => addresses label - 4 * leading.length
  let loadCode := Rv64.Sem.code localLab (Rv64.emit load)
  let next := if source (.slot condition) = 0 then target else pc + 1
  have headSize : (4 : Int) * leading.length = state.pc := size.trans atRow.symm
  have fits : Rv64.Sem.Fits fr load := ⟨slot, trivial⟩
  obtain ⟨localLoaded, ranLoad, finishedLoad, loadCorr, loadHeader⟩ :=
    Rv64.Sem.emit_sim_keeps_header fr (base + state.pc) localLab false memory
      (Rv64.Sem.setPc state 0) (registers.setPc _) rfl load frameOk negFlips
      trivial fits trivial (by simp [load, Rv64.Sem.needs2]) rfl
  have boolean : InRange .bool (source (.slot condition)) :=
    (guarded_frame_node_operands (guarded_frame_lookup valid lookup).2 before).1
  have encoded : enc (source (.slot condition)) = source (.slot condition) := by
    rcases boolean with ⟨low, high⟩
    simp only [Kind.lo, Kind.hi] at low high
    exact Int.emod_eq_of_lt low (by unfold W; omega)
  let loaded := Rv64.Sem.setPc localLoaded (state.pc + localLoaded.pc)
  have loadPc : loaded.pc = state.pc + rv64Bytes load := by
    simp only [loaded, Rv64.Sem.setPc_pc, finishedLoad, Rv64.Sem.code_length, rv64Bytes, Int.natCast_mul,
      Int.cast_ofNat_Int]
  have loadedValue : Rv64.Sem.rx loaded Rv64.a0 = source (.slot condition) := by
    simpa [loaded, Rv64.a0, related (.slot condition), encoded] using loadCorr.r0
  have rowItems : ((select (.branchZero condition label)).flatMap Rv64.emit) =
      Rv64.emit load ++ [.ins branch, .jump Rv64.zero label] := rfl
  have resolved : addresses label = rowOffset rv64Bytes rows target := by
    simp [addresses, rv64TextAddress, linked]
  have pairCode : Rv64.Sem.code (Rv64.Sem.shiftLab localLab (Rv64.emit load).length)
      [.ins branch, .jump Rv64.zero label] = [branch, jumpInst] := by
    change [branch, .jal Rv64.zero
      (addresses label - 4 * leading.length - 4 * (Rv64.emit load).length - 4 * (1 : Nat))] = _
    rw [resolved, headSize]
    have displacement : rowOffset rv64Bytes rows target - state.pc - 4 * (Rv64.emit load).length -
        4 * (1 : Nat) = offset := by
      simp only [offset, rv64Bytes, Int.natCast_mul, Int.cast_ofNat_Int]
      omega
    rw [displacement]
  have splitText : text = leading ++ loadCode ++ [branch, jumpInst] ++ trailing := by
    change text = leading ++ Rv64.Sem.code localLab ((select (.branchZero condition label)).flatMap Rv64.emit) ++ trailing at layout
    simpa only [rowItems, Rv64.Sem.code_append localLab, pairCode, List.append_assoc] using layout
  have loadedRun : Rv64.Sem.Steps base text state loaded := by
    have baseSize : (base + state.pc) = base + 4 * leading.length := by
      rw [headSize]
    rw [baseSize] at ranLoad
    have relocated := ranLoad.shift leading
    have start : Rv64.Sem.setPc (Rv64.Sem.setPc state 0) (0 + 4 * leading.length) = state := by
      rw [Rv64.Sem.setPc_setPc, Int.zero_add, headSize, Rv64.Sem.setPc_self]
    rw [Rv64.Sem.setPc_pc, start, headSize, Int.add_comm localLoaded.pc] at relocated
    rw [splitText]
    exact (relocated.append _).append _
  have branchPc : loaded.pc = 4 * (leading ++ loadCode).length := by
    rw [loadPc, List.length_append, Rv64.Sem.code_length, Int.natCast_add, Int.mul_add, headSize]
    simp [rv64Bytes]
  have fetchAt (k : Nat) (address : Int) (instruction : Rv64.Inst)
      (pcEq : address = 4 * ((leading ++ loadCode).length + k))
      (member : ([branch, jumpInst] ++ trailing)[k]? = some instruction) :
      Rv64.Sem.fetch text address = some instruction := by
    unfold Rv64.Sem.fetch
    rw [ite_eq_left (by omega), show (address / 4).toNat = (leading ++ loadCode).length + k by omega]
    rw [splitText, List.append_assoc (leading ++ loadCode), List.getElem?_append_right (by omega)]
    simpa using member
  have branchFetched : Rv64.Sem.fetch text loaded.pc = some branch :=
    fetchAt 0 _ _ (by simpa using branchPc) rfl
  have jumpFetched : Rv64.Sem.fetch text (loaded.pc + 4) = some jumpInst :=
    fetchAt 1 _ _ (by rw [branchPc]; omega) rfl
  have branchReach : let d := rowOffset rv64Bytes rows target - (loaded.pc + 4);
      -2 ^ 20 ≤ d ∧ d < 2 ^ 20 ∧ d % 2 = 0 := by simpa only [loadPc] using reachable
  obtain ⟨sourceStep, bound, sameOwner, _, final, decoded, finalPc, finalMem, _, finalRegs⟩ :=
    checked_guarded_rv64_branch_simulates valid lookup linked loaded source base
      (by rw [loadPc, atRow]) loadedValue branchReach
  have framed : sourceFrameStep (program rows labels) pc source source [] = (.next next source, []) := by
    simp only [sourceFrameStep, program, lookup, Vesper.CodegenControlFlow.Calls.sourceFrameRow,
      sourceStep, Vesper.CodegenControlFlow.Calls.advanceFrame, next]
  have facts := (checked_guarded_frames_preserved valid owned before .empty framed).2.1
  have firstDecode := (Rv64.decode_encode branch (by decide)).2
  have jumpDecode := (Rv64.decode_encode jumpInst ⟨by decide, reachable⟩).2
  have decodedRun : runRv64Branch base (Rv64.encode branch) (Rv64.encode jumpInst) loaded = some final := by
    simpa only [jumpInst, offset, loadPc] using decoded
  have ⟨controls, wordZero⟩ : Rv64.Sem.Steps base text loaded final ∧ Rv64.Sem.Word (final.x 0) := by
    by_cases zero : source (.slot condition) = 0
    · let jumpedFrom := Rv64.Sem.setPc loaded (loaded.pc + 4)
      have fall : Rv64.Sem.exec base branch loaded = some jumpedFrom := by
        simp [branch, jumpedFrom, Rv64.Sem.exec, Rv64.Sem.bcond, loadedValue, Rv64.zero, zero]
      have jumped : Rv64.Sem.exec base jumpInst jumpedFrom = some final := by
        simpa [runRv64Branch, firstDecode, fall, jumpedFrom, jumpDecode] using decodedRun
      refine ⟨.step _ _ _ branch branchFetched fall (.step _ _ _ jumpInst jumpFetched jumped (.refl _)), ?_⟩
      simp only [jumpInst, Rv64.Sem.exec, Option.some.injEq] at jumped
      rw [← jumped]
      exact Rv64.Sem.word_mod _
    · let skipped := Rv64.Sem.setPc loaded (loaded.pc + 8)
      have taken : Rv64.Sem.exec base branch loaded = some skipped := by
        simp [branch, skipped, Rv64.Sem.exec, Rv64.Sem.bcond, loadedValue, Rv64.zero, zero]
      have skip : skipped.pc ≠ loaded.pc + 4 := by simp [skipped]
      have same : skipped = final := by
        simpa [runRv64Branch, firstDecode, taken, skip] using decodedRun
      subst final
      exact ⟨.step _ _ _ branch branchFetched taken (.refl _), loadCorr.words _⟩
  have header2 : Rv64.Sem.FramePreserved fr loaded final :=
    ⟨⟨finalRegs _, finalRegs _, congrFun finalMem _, congrFun finalMem _⟩, fun a _ => congrFun finalMem a⟩
  have corr : Rv64.Sem.Corr fr false (setReg memory .r0 (memory.mem (.slot condition))) final :=
    ⟨fun reg => by
      by_cases zero : reg = 0
      · simpa only [zero] using wordZero
      · have same := finalRegs reg
        simp only [Rv64.Sem.rx, ite_eq_right zero] at same
        rw [same]
        exact loadCorr.words _,
      fun address => finalMem.symm ▸ loadCorr.mwords address,
      (finalRegs _).trans loadCorr.sp, (finalRegs _).trans loadCorr.s0,
      fun l valid => (congrFun finalMem _).trans (loadCorr.frame l valid),
      (finalRegs _).trans loadCorr.r0, (finalRegs _).trans loadCorr.r1, by simp⟩
  exact ⟨sourceStep, bound, sameOwner.trans owned, facts, final, loadedRun.trans controls,
    finalPc, corr, ⟨loadHeader.header.trans header2.header,
      fun address outside => (header2.outside address outside).trans (loadHeader.outside address outside)⟩⟩

/-- A certified RV64 zero branch loads its condition from the modeled frame
and fetches the appropriate branch instructions from the full text. -/
theorem checked_guarded_rv64_branch_in_text
    (valid : validateGuardedFrameProgram rows labels entries owner post certificate = true)
    (lookup : rows[pc]? = some (.branchZero condition label)) (linked : labels label = some target)
    (owned : owner pc = some active) (before : certificate.holds pc source)
    (fr : Rv64.Sem.Frame) (frameOk : fr.Ok) (negFlips : Rv64.Sem.FNegFlips)
    (memory : Mach) (state : Rv64.Sem.St) (base : Int) (fallback : Nat → Int)
    (related : Rel source memory) (registers : Rv64.Sem.Corr fr false memory state)
    (atRow : state.pc = rowOffset rv64Bytes rows pc) (slot : fr.Valid (.slot condition))
    (reachable : let offset := rowOffset rv64Bytes rows target -
        (state.pc + rv64Bytes (.ld .r0 (.slot condition)) + 4);
      -2 ^ 20 ≤ offset ∧ offset < 2 ^ 20 ∧ offset % 2 = 0) :
    let next := if source (.slot condition) = 0 then target else pc + 1
    sourceRow labels pc (.branchZero condition label) source = .next next source ∧
    next < rows.length ∧ owner next = some active ∧ certificate.holds next source ∧
    ∃ final, Rv64.Sem.Steps base (rv64Text rows labels fallback) state final ∧
      final.pc = rowOffset rv64Bytes rows next ∧
      Rv64.Sem.Corr fr false (setReg memory .r0 (memory.mem (.slot condition))) final ∧
      Rv64.Sem.FramePreserved fr state final := by
  obtain ⟨size, trailing, layout⟩ := rv64Text_row lookup labels fallback
  exact rv64_branch_in_layout valid lookup linked owned before fr frameOk negFlips memory state base fallback
    related registers atRow slot _ _ trailing size
    (by rw [Rv64.Sem.code_length]; exact layout) reachable

private theorem rv64_data_step_in_text
    (valid : validateGuardedFrameProgram rows labels entries owner post certificate = true)
    (lookup : rows[pc]? = some row) (before : certificate.holds pc source)
    (data : DataRow row) (success : lirStep row source = .ok updated)
    (fr : Rv64.Sem.Frame) (base : Int) (fallback : Nat → Int) (frameOk : fr.Ok)
    (negFlips : Rv64.Sem.FNegFlips) (memory : Mach) (state : Rv64.Sem.St)
    (related : Rel source memory) (registers : Rv64.Sem.Corr fr false memory state)
    (fits : ∀ i ∈ select row, Rv64.Sem.Fits fr i) (heap : Rv64.Sem.RowHeap fr row source)
    (atRow : state.pc = rowOffset rv64Bytes rows pc) :
    sourceRow labels pc row source = .next (pc + 1) updated ∧ owner (pc + 1) = owner pc ∧
    ∃ after final, Rel updated after ∧
      Rv64.Sem.Steps base (rv64Text rows labels fallback) state final ∧
      final.pc = rowOffset rv64Bytes rows (pc + 1) ∧
      Rv64.Sem.Corr fr false after final ∧ Rv64.Sem.FramePreserved fr state final := by
  obtain ⟨size, tail, layout⟩ := rv64Text_row lookup labels fallback
  let head := rv64RowItems (rows.take pc)
  let addresses := rv64TextAddress rows labels fallback
  let localLab := Rv64.Sem.shiftLab addresses head.length
  let leading := Rv64.Sem.code addresses head
  have headSize : (4 : Int) * head.length = state.pc := by
    simpa only [Rv64.Sem.code_length, head, addresses, atRow] using size
  obtain ⟨step, ⟨_, sameOwner⟩, after, finalRel, localFinal, executed, localNext, corr, header⟩ :=
    checked_guarded_rv64_data_keeps_header valid lookup before data success fr
      (base + state.pc) localLab frameOk negFlips memory (Rv64.Sem.setPc state 0)
      related (registers.setPc _) fits heap rfl
  have baseSize : base + state.pc = base + 4 * leading.length := by
    rw [Rv64.Sem.code_length, headSize]
  rw [baseSize] at executed
  have relocated := executed.shift leading
  have start : Rv64.Sem.setPc (Rv64.Sem.setPc state 0) (0 + 4 * leading.length) = state := by
    rw [Rv64.Sem.setPc_setPc, Int.zero_add, Rv64.Sem.code_length, headSize, Rv64.Sem.setPc_self]
  rw [Rv64.Sem.setPc_pc, start, Rv64.Sem.code_length, headSize] at relocated
  let final := Rv64.Sem.setPc localFinal (localFinal.pc + state.pc)
  have reset : Rv64.Sem.Corr fr false after final :=
    ⟨corr.words, corr.mwords, corr.sp, corr.s0, corr.frame, corr.r0, corr.r1, by simp⟩
  refine ⟨step, sameOwner, after, final, finalRel, ?_, ?_, reset, ⟨header.header, header.outside⟩⟩
  · rw [layout]
    exact relocated.append tail
  · simp only [final, Rv64.Sem.setPc_pc, atRow]
    omega

/-- One successful source step that stays within a frame. Layout-dependent
premises bound the loads, stores, and encoded branch displacements. -/
inductive Rv64LocalStep (rows : List Lir) (labels : Vesper.CodegenControlFlow.Labels)
    (fr : Rv64.Sem.Frame) : Nat → Store → Nat → Store → Prop where
  | data : rows[pc]? = some row → DataRow row → lirStep row source = .ok updated →
      (∀ i ∈ select row, Rv64.Sem.Fits fr i) → Rv64.Sem.RowHeap fr row source →
      Rv64LocalStep rows labels fr pc source (pc + 1) updated
  | label : rows[pc]? = some (.label label) →
      Rv64LocalStep rows labels fr pc source (pc + 1) source
  | jump : rows[pc]? = some (.jump label) → labels label = some target →
      (let d := rowOffset rv64Bytes rows target - rowOffset rv64Bytes rows pc;
        -2 ^ 20 ≤ d ∧ d < 2 ^ 20 ∧ d % 2 = 0) →
      Rv64LocalStep rows labels fr pc source target source
  | branch : rows[pc]? = some (.branchZero condition label) → labels label = some target →
      fr.Valid (.slot condition) →
      (let d := rowOffset rv64Bytes rows target -
          (rowOffset rv64Bytes rows pc + rv64Bytes (.ld .r0 (.slot condition)) + 4);
        -2 ^ 20 ≤ d ∧ d < 2 ^ 20 ∧ d % 2 = 0) →
      Rv64LocalStep rows labels fr pc source
        (if source (.slot condition) = 0 then target else pc + 1) source

/-- Finite successful same-frame execution, including repeated visits to
rows reached through backward branches and jumps. -/
inductive Rv64LocalTrace (rows : List Lir) (labels : Vesper.CodegenControlFlow.Labels)
    (fr : Rv64.Sem.Frame) : Nat → Store → Nat → Store → Prop where
  | refl : Rv64LocalTrace rows labels fr pc state pc state
  | step : Rv64LocalStep rows labels fr pc state next updated →
      Rv64LocalTrace rows labels fr next updated stop final →
      Rv64LocalTrace rows labels fr pc state stop final

private theorem checked_guarded_rv64_local_step
    (valid : validateGuardedFrameProgram rows labels entries owner post certificate = true)
    (step : Rv64LocalStep rows labels fr pc source next updated)
    (owned : owner pc = some active) (before : certificate.holds pc source)
    (frameOk : fr.Ok) (negFlips : Rv64.Sem.FNegFlips) (base : Int) (fallback : Nat → Int)
    (memory : Mach) (state : Rv64.Sem.St)
    (related : Rel source memory) (registers : Rv64.Sem.Corr fr false memory state)
    (atRow : state.pc = rowOffset rv64Bytes rows pc) :
    owner next = some active ∧ certificate.holds next updated ∧
    ∃ after final, Rel updated after ∧
      Rv64.Sem.Steps base (rv64Text rows labels fallback) state final ∧
      final.pc = rowOffset rv64Bytes rows next ∧
      Rv64.Sem.Corr fr false after final ∧ Rv64.Sem.FramePreserved fr state final := by
  have localFacts (row : Lir) (lookup : rows[pc]? = some row)
      (shape : Vesper.CodegenControlFlow.Calls.sourceFrameRow labels pc row source source [] =
        Vesper.CodegenControlFlow.Calls.advanceFrame resumeSource [] (sourceRow labels pc row source))
      (step : sourceRow labels pc row source = .next next updated) : certificate.holds next updated := by
    have framed : sourceFrameStep (program rows labels) pc source source [] = (.next next updated, []) := by
      simp [sourceFrameStep, program, lookup, shape, step, Vesper.CodegenControlFlow.Calls.advanceFrame]
    exact (checked_guarded_frames_preserved valid owned before .empty framed).2.1
  cases step with
  | data lookup data success fits heap =>
    obtain ⟨step, sameOwner, after, final, agrees, executed, pc, corr, header⟩ :=
      rv64_data_step_in_text valid lookup before data success fr base fallback frameOk negFlips
        memory state related registers fits heap atRow
    refine ⟨sameOwner.trans owned, localFacts _ lookup ?_ step, after, final, agrees, executed, pc, corr, header⟩
    rename_i row
    cases row <;> first | rfl | contradiction
  | @label pc label lookup =>
    have step : sourceRow labels pc (.label label) source = .next (pc + 1) source := rfl
    have topology := local_edge_topology (guarded_frame_lookup valid lookup).1 step
    have nextPc : state.pc = rowOffset rv64Bytes rows (pc + 1) := by
      rw [rowOffset_next rv64Bytes lookup, atRow]
      simp [select, rv64Bytes, Rv64.emit]
    exact ⟨topology.2.trans owned, localFacts _ lookup rfl step, memory, state, related,
      .refl _, nextPc, registers, ⟨rfl, rfl, rfl, rfl⟩, fun _ _ => rfl⟩
  | jump lookup linked reachable =>
    obtain ⟨_, _, ownerAfter, facts, _, _, final, executed, pc, mem, _, zeroWord, regs⟩ :=
      checked_guarded_rv64_jump_in_text valid lookup linked owned before state base fallback atRow reachable
    have corr : Rv64.Sem.Corr fr false memory final :=
      ⟨fun reg => by
        by_cases zero : reg = 0
        · simpa only [zero] using zeroWord
        · have same := regs reg
          simp only [Rv64.Sem.rx, ite_eq_right zero] at same
          rw [same]
          exact registers.words _,
        fun address => mem.symm ▸ registers.mwords address,
        (regs _).trans registers.sp, (regs _).trans registers.s0,
        fun l valid => (congrFun mem _).trans (registers.frame l valid),
        (regs _).trans registers.r0, (regs _).trans registers.r1, by simp⟩
    exact ⟨ownerAfter, facts, memory, final, related, executed, pc, corr,
      ⟨⟨regs _, regs _, congrFun mem _, congrFun mem _⟩, fun a _ => congrFun mem a⟩⟩
  | branch lookup linked slot reachable =>
    obtain ⟨_, _, ownerAfter, facts, final, executed, pc, corr, header⟩ :=
      checked_guarded_rv64_branch_in_text valid lookup linked owned before fr frameOk negFlips
        memory state base fallback related registers atRow slot  (by simpa only [atRow] using reachable)
    have agrees (condition : Nat) : Rel source (setReg memory .r0 (memory.mem (.slot condition))) := related
    exact ⟨ownerAfter, facts, _, final, agrees _, executed, pc, corr, header⟩

/-- Execute the same finite local control-flow trace in the full RV64
text, preserving its frame header and certificate at the endpoint. -/
theorem checked_guarded_rv64_local_trace
    (valid : validateGuardedFrameProgram rows labels entries owner post certificate = true)
    (trace : Rv64LocalTrace rows labels fr pc source stop updated)
    (owned : owner pc = some active) (before : certificate.holds pc source)
    (frameOk : fr.Ok) (negFlips : Rv64.Sem.FNegFlips) (base : Int) (fallback : Nat → Int)
    (memory : Mach) (state : Rv64.Sem.St)
    (related : Rel source memory) (registers : Rv64.Sem.Corr fr false memory state)
    (atRow : state.pc = rowOffset rv64Bytes rows pc) :
    owner stop = some active ∧ certificate.holds stop updated ∧
    ∃ after final, Rel updated after ∧
      Rv64.Sem.Steps base (rv64Text rows labels fallback) state final ∧
      final.pc = rowOffset rv64Bytes rows stop ∧
      Rv64.Sem.Corr fr false after final ∧ Rv64.Sem.FramePreserved fr state final := by
  induction trace generalizing memory state with
  | refl =>
    exact ⟨owned, before, memory, state, related, .refl _, atRow, registers, ⟨rfl, rfl, rfl, rfl⟩, fun _ _ => rfl⟩
  | step step _ ih =>
    obtain ⟨ownerNext, nextFacts, middle, nextState, agrees, first, nextPc, corr, header1⟩ :=
      checked_guarded_rv64_local_step valid step owned before frameOk negFlips base fallback
        memory state related registers atRow
    obtain ⟨ownerEnd, endFacts, after, final, finalRel, rest, finalPc, finalCorr, header2⟩ :=
      ih ownerNext nextFacts middle nextState agrees corr nextPc
    exact ⟨ownerEnd, endFacts, after, final, finalRel, first.trans rest, finalPc, finalCorr, header1.trans header2⟩

private theorem rv64_text_return_layout (ret : rows[pc]? = some .ret)
    (labels : Vesper.CodegenControlFlow.Labels) (fallback : Nat → Int) :
    ∃ leading trailing, (4 : Int) * leading.length = rowOffset rv64Bytes rows pc ∧
      rv64Text rows labels fallback = leading ++ rv64ReturnSequence ++ trailing := by
  obtain ⟨size, trailing, layout⟩ := rv64Text_row ret labels fallback
  exact ⟨_, trailing, size, layout⟩

private theorem rv64_body_then_return_at
    (valid : validateGuardedFrameProgram rows labels entries owner post certificate = true)
    (call : rows[callPc]? = some (.call label)) (linked : labels label = some entry)
    (summary : entries entry = some info) (callerFacts : certificate.holds callPc caller)
    (ret : rows[returnPc]? = some .ret)
    (frameOk : fr.Ok) (base returnAddress continuation : Int) (text : List Rv64.Inst)
    (layout : ∃ leading trailing, (4 : Int) * leading.length = returnAddress ∧
      text = leading ++ rv64ReturnSequence ++ trailing)
    (entered returning : Rv64.Sem.St) (after : Mach)
    (returnOwner : owner returnPc = some entry) (returnFacts : certificate.holds returnPc callee)
    (returnedRel : Rel callee after) (corr : Rv64.Sem.Corr fr false after returning)
    (body : Rv64.Sem.Steps base text entered returning)
    (returningPc : returning.pc = returnAddress)
    (header : Rv64.Sem.SameFrameHeader fr entered returning)
    (kept : Int → Prop)
    (outside : ∀ address, kept address → (∀ loc, fr.Valid loc → address ≠ fr.addr loc) →
      returning.mem address = entered.mem address)
    (stackWord : fr.sp + 8 * fr.words + 16 < W)
    (aligned : (base + continuation) % 2 = 0)
    (linkWord : Rv64.Sem.Word (base + continuation))
    (entryLink : entered.mem (fr.sp + 8 * fr.words + 8) = base + continuation) :
    ∃ resumed final,
      Rv64.Sem.Steps base text entered final ∧
      resumeSource ⟨callPc + 1, caller⟩ (.halt callee) = .next (callPc + 1) resumed ∧
      certificate.holds (callPc + 1) resumed ∧
      final.pc = continuation ∧
      Rv64.Sem.rx final Rv64.sp = fr.sp + 8 * fr.words + 16 ∧
      Rv64.Sem.rx final Rv64.s0 = entered.mem (fr.sp + 8 * fr.words) ∧
      Rv64.Sem.rx final Rv64.ra = base + continuation ∧
      (∀ loc, fr.Valid loc → final.mem (fr.addr loc) = enc (callee loc)) ∧
      (∀ address, kept address → (∀ loc, fr.Valid loc → address ≠ fr.addr loc) →
        final.mem address = entered.mem address) := by
  have nonneg := frameOk.nonneg
  have frameAligned := frameOk.aligned
  obtain ⟨_, resumed, final, sourceStep, facts, executed, nextPc, sp, fp, ra, mem, _⟩ :=
    rv64_return_simulates_at valid call ret linked returnOwner summary callerFacts returnFacts
      returning base _ corr.s0 (by omega) stackWord (by omega) (corr.mwords _)
      continuation aligned linkWord (header.2.2.2.trans entryLink)
  obtain ⟨leading, trailing, size, placed⟩ := layout
  have epilogue := rv64ReturnSequence_steps base leading returning final (returningPc.trans size.symm) executed
  have returnRun : Rv64.Sem.Steps base text returning final := by
    rw [placed]
    exact epilogue.append trailing
  exact ⟨resumed, final, body.trans returnRun, sourceStep, facts, nextPc, sp,
    fp.trans header.2.2.1, ra,
    fun loc validLoc => (congrFun mem _).trans ((corr.frame loc validLoc).trans (returnedRel loc)),
    fun address protects separate => (congrFun mem _).trans (outside address protects separate)⟩

private theorem rv64_body_then_return
    (valid : validateGuardedFrameProgram rows labels entries owner post certificate = true)
    (call : rows[callPc]? = some (.call label)) (linked : labels label = some entry)
    (summary : entries entry = some info) (callerFacts : certificate.holds callPc caller)
    (ret : rows[returnPc]? = some .ret)
    (frameOk : fr.Ok) (base : Int) (text : List Rv64.Inst)
    (layout : ∃ leading trailing, (4 : Int) * leading.length = rowOffset rv64Bytes rows returnPc ∧
      text = leading ++ rv64ReturnSequence ++ trailing)
    (entered returning : Rv64.Sem.St) (after : Mach)
    (returnOwner : owner returnPc = some entry) (returnFacts : certificate.holds returnPc callee)
    (returnedRel : Rel callee after) (corr : Rv64.Sem.Corr fr false after returning)
    (body : Rv64.Sem.Steps base text entered returning)
    (returningPc : returning.pc = rowOffset rv64Bytes rows returnPc)
    (header : Rv64.Sem.SameFrameHeader fr entered returning)
    (kept : Int → Prop)
    (outside : ∀ address, kept address → (∀ loc, fr.Valid loc → address ≠ fr.addr loc) →
      returning.mem address = entered.mem address)
    (stackWord : fr.sp + 8 * fr.words + 16 < W)
    (baseAligned : base % 2 = 0)
    (linkWord : Rv64.Sem.Word (base + rowOffset rv64Bytes rows (callPc + 1)))
    (entryLink : entered.mem (fr.sp + 8 * fr.words + 8) = base + rowOffset rv64Bytes rows (callPc + 1)) :
    ∃ resumed final,
      Rv64.Sem.Steps base text entered final ∧
      resumeSource ⟨callPc + 1, caller⟩ (.halt callee) = .next (callPc + 1) resumed ∧
      certificate.holds (callPc + 1) resumed ∧
      final.pc = rowOffset rv64Bytes rows (callPc + 1) ∧
      Rv64.Sem.rx final Rv64.sp = fr.sp + 8 * fr.words + 16 ∧
      Rv64.Sem.rx final Rv64.s0 = entered.mem (fr.sp + 8 * fr.words) ∧
      Rv64.Sem.rx final Rv64.ra = base + rowOffset rv64Bytes rows (callPc + 1) ∧
      (∀ loc, fr.Valid loc → final.mem (fr.addr loc) = enc (callee loc)) ∧
      (∀ address, kept address → (∀ loc, fr.Valid loc → address ≠ fr.addr loc) →
        final.mem address = entered.mem address) := by
  have aligned : (base + rowOffset rv64Bytes rows (callPc + 1)) % 2 = 0 := by
    have := rv64_row_aligned rows (callPc + 1)
    omega
  exact rv64_body_then_return_at valid call linked summary callerFacts ret frameOk base _ _ text layout
    entered returning after returnOwner returnFacts returnedRel corr body returningPc header kept outside
    stackWord aligned linkWord entryLink

/-- A finite same-frame trace ending at a return continues through the
decoded epilogue in the same text. The saved header comes from the trace's
initial state, and the return certificate comes from its endpoint. -/
theorem checked_guarded_rv64_local_trace_then_return
    (valid : validateGuardedFrameProgram rows labels entries owner post certificate = true)
    (call : rows[callPc]? = some (.call label)) (linked : labels label = some entry)
    (summary : entries entry = some info) (callerFacts : certificate.holds callPc caller)
    (trace : Rv64LocalTrace rows labels fr pc source returnPc callee)
    (ret : rows[returnPc]? = some .ret)
    (owned : owner pc = some entry) (before : certificate.holds pc source)
    (frameOk : fr.Ok) (negFlips : Rv64.Sem.FNegFlips) (base : Int) (fallback : Nat → Int)
    (memory : Mach) (entered : Rv64.Sem.St)
    (related : Rel source memory) (registers : Rv64.Sem.Corr fr false memory entered)
    (atRow : entered.pc = rowOffset rv64Bytes rows pc)
    (stackWord : fr.sp + 8 * fr.words + 16 < W)
    (baseAligned : base % 2 = 0)
    (linkWord : Rv64.Sem.Word (base + rowOffset rv64Bytes rows (callPc + 1)))
    (entryLink : entered.mem (fr.sp + 8 * fr.words + 8) = base + rowOffset rv64Bytes rows (callPc + 1)) :
    ∃ resumed final,
      Rv64.Sem.Steps base (rv64Text rows labels fallback) entered final ∧
      resumeSource ⟨callPc + 1, caller⟩ (.halt callee) = .next (callPc + 1) resumed ∧
      certificate.holds (callPc + 1) resumed ∧
      final.pc = rowOffset rv64Bytes rows (callPc + 1) ∧
      Rv64.Sem.rx final Rv64.sp = fr.sp + 8 * fr.words + 16 ∧
      Rv64.Sem.rx final Rv64.s0 = entered.mem (fr.sp + 8 * fr.words) ∧
      Rv64.Sem.rx final Rv64.ra = base + rowOffset rv64Bytes rows (callPc + 1) ∧
      (∀ loc, fr.Valid loc → final.mem (fr.addr loc) = enc (callee loc)) ∧
      (∀ address, (∀ loc, fr.Valid loc → address ≠ fr.addr loc) →
        final.mem address = entered.mem address) := by
  obtain ⟨returnOwner, returnFacts, after, returning, returnedRel, body, returningPc, corr, header⟩ :=
    checked_guarded_rv64_local_trace valid trace owned before frameOk negFlips base fallback
      memory entered related registers atRow
  obtain ⟨resumed, final, run, sourceStep, facts, nextPc, sp, fp, ra, mem, outside⟩ :=
    rv64_body_then_return valid call linked summary callerFacts ret frameOk base
      (rv64Text rows labels fallback) (rv64_text_return_layout ret labels fallback) entered returning after returnOwner returnFacts returnedRel corr body returningPc header.header
      (fun _ => True) (fun address _ separate => header.outside address separate)
      stackWord baseAligned linkWord entryLink
  exact ⟨resumed, final, run, sourceStep, facts, nextPc, sp, fp, ra, mem,
    fun address separate => outside address trivial separate⟩

private theorem rv64_fetch_span {text leading span : List Rv64.Inst} {address : Int} {k : Nat}
    (layout : text = leading ++ span) (pc : address = 4 * (leading.length + k))
    (instruction : span[k]? = some inst) : Rv64.Sem.fetch text address = some inst := by
  unfold Rv64.Sem.fetch
  rw [ite_eq_left (by omega), show (address / 4).toNat = leading.length + k by omega, layout]
  rw [List.getElem?_append_right (by omega)]
  simpa using instruction

private theorem rv64_call_in_physical_layout
    (valid : validateGuardedFrameProgram rows labels entries owner post certificate = true)
    (lookup : rows[pc]? = some (.call label)) (linked : labels label = some callee)
    (owned : owner pc = some active) (before : certificate.holds pc caller)
    (stack : CheckedGuardedFrames rows labels owner certificate active frames)
    (state : Rv64.Sem.St) (base destination continuation : Int) (addresses : Nat → Int)
    (targetAligned : destination % 2 = 0) (resolved : addresses label = destination)
    (next : state.pc + 8 = continuation)
    (baseAligned : base % 2 = 0)
    (targetWord : Rv64.Sem.Word (base + destination))
    (linkWord : Rv64.Sem.Word (base + continuation))
    (text leading trailing : List Rv64.Inst)
    (size : (4 : Int) * leading.length = state.pc)
    (layout : text = leading ++
      Rv64.Sem.code (fun label => addresses label - 4 * leading.length)
        ((select (.call label)).flatMap Rv64.emit) ++ trailing)
    (reachable : let hi := Rv64.hiOf (destination - state.pc);
      -2 ^ 19 ≤ hi ∧ hi < 2 ^ 19) :
    let offset := destination - state.pc
    let upper := Rv64.Inst.auipc Rv64.ra (Rv64.hiOf offset)
    let lower := Rv64.Inst.jalr Rv64.ra Rv64.ra (Rv64.loOf offset)
    let saved : List (Vesper.CodegenControlFlow.Calls.Frame Store) := ⟨pc + 1, caller⟩ :: frames
    sourceFrameStep (program rows labels) pc scratch caller frames =
      (.next callee (callInput scratch caller), saved) ∧
    certificate.holds callee (callInput scratch caller) ∧
    owner callee = some callee ∧ CheckedGuardedFrames rows labels owner certificate callee saved ∧
    Rv64.Sem.fetch text state.pc = some upper ∧
    Rv64.Sem.fetch text (state.pc + 4) = some lower ∧
    Rv64.decode (Rv64.encode upper) = some upper ∧ Rv64.decode (Rv64.encode lower) = some lower ∧
    ∃ final, Rv64.Sem.Steps base text state final ∧
      final.pc = destination ∧
      Rv64.Sem.rx final Rv64.ra = base + continuation ∧
      final.mem = state.mem ∧ final.f = state.f ∧
      ∀ reg, reg ≠ Rv64.ra → Rv64.Sem.rx final reg = Rv64.Sem.rx state reg := by
  obtain ⟨step, facts, selected, final, executed, finalPc, link, mem, floats, registers⟩ :=
    rv64_call_simulates_at valid lookup linked before state base destination continuation targetAligned next baseAligned
      targetWord linkWord reachable (scratch := scratch) (frames := frames)
  have ownerCallee := (guarded_call_edge_topology valid lookup linked).2.1
  obtain ⟨_, _, calleeOwner, ownerFact, stackFact⟩ :=
    checked_guarded_frames_preserved valid owned before stack step
  have ownerEq : calleeOwner = callee := Option.some.inj (ownerFact.symm.trans ownerCallee)
  subst calleeOwner
  let offset := destination - state.pc
  let upper := Rv64.Inst.auipc Rv64.ra (Rv64.hiOf offset)
  let lower := Rv64.Inst.jalr Rv64.ra Rv64.ra (Rv64.loOf offset)
  let lab := fun l => addresses l - 4 * leading.length
  have headSize : (4 : Int) * leading.length = state.pc := size
  have pair : Rv64.Sem.code lab
      ((select (.call label)).flatMap Rv64.emit) = [upper, lower] := by
    rw [selected]
    change [Rv64.Inst.auipc Rv64.ra (Rv64.hiOf (addresses label - 4 * leading.length - 4 * (0 : Nat))),
      Rv64.Inst.jalr Rv64.ra Rv64.ra (Rv64.loOf (addresses label - 4 * leading.length - 4 * (1 : Nat) + 4))] = _
    simp [resolved, headSize, upper, lower, offset]
  have splitText : text = leading ++ ([upper, lower] ++ trailing) := by
    change text = leading ++ Rv64.Sem.code lab
      ((select (.call label)).flatMap Rv64.emit) ++ trailing at layout
    rw [pair, List.append_assoc] at layout
    exact layout
  have wordPc : state.pc = (4 : Int) * leading.length := size.symm
  have upperFetch : Rv64.Sem.fetch text state.pc = some upper :=
    rv64_fetch_span splitText (k := 0) (by simpa using wordPc) rfl
  have lowerFetch : Rv64.Sem.fetch text (state.pc + 4) = some lower :=
    rv64_fetch_span splitText (k := 1) (by rw [wordPc]; omega) rfl
  obtain ⟨_, upperDecode, lowerDecode, _⟩ := Rv64.selected_call_at label state.pc
    destination reachable targetAligned
  let middle := Rv64.Sem.next (Rv64.Sem.wx state Rv64.ra (base + state.pc + Rv64.hiOf offset * 4096))
  have first : Rv64.Sem.exec base upper state = some middle := rfl
  change Rv64.decode (Rv64.encode upper) = some upper at upperDecode
  change Rv64.decode (Rv64.encode lower) = some lower at lowerDecode
  change runRv64Call base (Rv64.encode upper) (Rv64.encode lower) state = some final at executed
  have second : Rv64.Sem.exec base lower middle = some final := by
    simpa [runRv64Call, upperDecode, lowerDecode, first] using executed
  exact ⟨step, facts, ownerCallee, stackFact, upperFetch, lowerFetch, upperDecode, lowerDecode,
    final, .step _ _ _ upper upperFetch first (.step _ _ _ lower lowerFetch second (.refl _)),
    finalPc, link, mem, floats, registers⟩

private theorem rv64_call_in_layout
    (valid : validateGuardedFrameProgram rows labels entries owner post certificate = true)
    (lookup : rows[pc]? = some (.call label)) (linked : labels label = some callee)
    (owned : owner pc = some active) (before : certificate.holds pc caller)
    (stack : CheckedGuardedFrames rows labels owner certificate active frames)
    (state : Rv64.Sem.St) (base : Int) (fallback : Nat → Int)
    (atCall : state.pc = rowOffset rv64Bytes rows pc)
    (baseAligned : base % 2 = 0)
    (targetWord : Rv64.Sem.Word (base + rowOffset rv64Bytes rows callee))
    (linkWord : Rv64.Sem.Word (base + rowOffset rv64Bytes rows (pc + 1)))
    (text leading trailing : List Rv64.Inst)
    (size : (4 : Int) * leading.length = rowOffset rv64Bytes rows pc)
    (layout : text = leading ++
      Rv64.Sem.code (fun label => rv64TextAddress rows labels fallback label - 4 * leading.length)
        ((select (.call label)).flatMap Rv64.emit) ++ trailing)
    (reachable : let hi := Rv64.hiOf (rowOffset rv64Bytes rows callee - state.pc);
      -2 ^ 19 ≤ hi ∧ hi < 2 ^ 19) :
    let offset := rowOffset rv64Bytes rows callee - state.pc
    let upper := Rv64.Inst.auipc Rv64.ra (Rv64.hiOf offset)
    let lower := Rv64.Inst.jalr Rv64.ra Rv64.ra (Rv64.loOf offset)
    let saved : List (Vesper.CodegenControlFlow.Calls.Frame Store) := ⟨pc + 1, caller⟩ :: frames
    sourceFrameStep (program rows labels) pc scratch caller frames =
      (.next callee (callInput scratch caller), saved) ∧
    certificate.holds callee (callInput scratch caller) ∧
    owner callee = some callee ∧ CheckedGuardedFrames rows labels owner certificate callee saved ∧
    Rv64.Sem.fetch text state.pc = some upper ∧
    Rv64.Sem.fetch text (state.pc + 4) = some lower ∧
    Rv64.decode (Rv64.encode upper) = some upper ∧ Rv64.decode (Rv64.encode lower) = some lower ∧
    ∃ final, Rv64.Sem.Steps base text state final ∧
      final.pc = rowOffset rv64Bytes rows callee ∧
      Rv64.Sem.rx final Rv64.ra = base + rowOffset rv64Bytes rows (pc + 1) ∧
      final.mem = state.mem ∧ final.f = state.f ∧
      ∀ reg, reg ≠ Rv64.ra → Rv64.Sem.rx final reg = Rv64.Sem.rx state reg := by
  have next := (selected_call_return_addresses lookup false 0).2.1
  have resolved : rv64TextAddress rows labels fallback label = rowOffset rv64Bytes rows callee := by
    simp [rv64TextAddress, linked]
  exact rv64_call_in_physical_layout valid lookup linked owned before stack state base _ _
    (rv64TextAddress rows labels fallback) (rv64_row_aligned rows callee) resolved (atCall ▸ next)
    baseAligned targetWord linkWord text leading trailing (size.trans atCall.symm) layout reachable

/-- Fetch and execute the certified far call in the full RV64 text.
The physical link is the address of the continuation that the source call
pushes, and the new source call stack satisfies the guarded certificate. -/
theorem checked_guarded_rv64_call_in_text
    (valid : validateGuardedFrameProgram rows labels entries owner post certificate = true)
    (lookup : rows[pc]? = some (.call label)) (linked : labels label = some callee)
    (owned : owner pc = some active) (before : certificate.holds pc caller)
    (stack : CheckedGuardedFrames rows labels owner certificate active frames)
    (state : Rv64.Sem.St) (base : Int) (fallback : Nat → Int)
    (atCall : state.pc = rowOffset rv64Bytes rows pc)
    (baseAligned : base % 2 = 0)
    (targetWord : Rv64.Sem.Word (base + rowOffset rv64Bytes rows callee))
    (linkWord : Rv64.Sem.Word (base + rowOffset rv64Bytes rows (pc + 1)))
    (reachable : let hi := Rv64.hiOf (rowOffset rv64Bytes rows callee - state.pc);
      -2 ^ 19 ≤ hi ∧ hi < 2 ^ 19) :
    let offset := rowOffset rv64Bytes rows callee - state.pc
    let upper := Rv64.Inst.auipc Rv64.ra (Rv64.hiOf offset)
    let lower := Rv64.Inst.jalr Rv64.ra Rv64.ra (Rv64.loOf offset)
    let saved : List (Vesper.CodegenControlFlow.Calls.Frame Store) := ⟨pc + 1, caller⟩ :: frames
    sourceFrameStep (program rows labels) pc scratch caller frames =
      (.next callee (callInput scratch caller), saved) ∧
    certificate.holds callee (callInput scratch caller) ∧
    owner callee = some callee ∧ CheckedGuardedFrames rows labels owner certificate callee saved ∧
    Rv64.Sem.fetch (rv64Text rows labels fallback) state.pc = some upper ∧
    Rv64.Sem.fetch (rv64Text rows labels fallback) (state.pc + 4) = some lower ∧
    Rv64.decode (Rv64.encode upper) = some upper ∧ Rv64.decode (Rv64.encode lower) = some lower ∧
    ∃ final, Rv64.Sem.Steps base (rv64Text rows labels fallback) state final ∧
      final.pc = rowOffset rv64Bytes rows callee ∧
      Rv64.Sem.rx final Rv64.ra = base + rowOffset rv64Bytes rows (pc + 1) ∧
      final.mem = state.mem ∧ final.f = state.f ∧
      ∀ reg, reg ≠ Rv64.ra → Rv64.Sem.rx final reg = Rv64.Sem.rx state reg := by
  obtain ⟨size, trailing, layout⟩ := rv64Text_row lookup labels fallback
  exact rv64_call_in_layout valid lookup linked owned before stack state base fallback
    atCall baseAligned targetWord linkWord _ _ trailing size
    (by rw [Rv64.Sem.code_length]; exact layout) reachable

private theorem rv64_enter_in_physical_layout
    {words : Nat}
    (valid : validateGuardedFrameProgram rows labels entries owner post certificate = true)
    (lookup : rows[pc]? = some (.enter words)) (owned : owner pc = some active)
    (before : certificate.holds pc memory)
    (state : Rv64.Sem.St) (base stack : Int) (lab : Nat → Int)
    (stackRegister : Rv64.Sem.rx state Rv64.sp = stack)
    (stackSpace : 16 + (words : Int) * 8 ≤ stack)
    (text leading trailing : List Rv64.Inst)
    (start : state.pc = 4 * leading.length)
    (layout : text = leading ++
      Rv64.Sem.code lab
        ((select (.enter words)).flatMap Rv64.emit) ++ trailing)
    (stackWord : stack < W) (stackAligned : stack % 8 = 0) :
    let header := stack - 16
    sourceFrameStep (program rows labels) pc scratch memory frames =
      (.next (pc + 1) (enterFrame scratch memory), frames) ∧
    owner (pc + 1) = some active ∧ certificate.holds (pc + 1) (enterFrame scratch memory) ∧
    ∃ final, Rv64.Sem.Steps base text state final ∧
      final.pc = state.pc + ((select (.enter words)).map rv64Bytes).sum ∧
      Rv64.Sem.rx final Rv64.sp = header - (words : Int) * 8 ∧
      Rv64.Sem.rx final Rv64.s0 = header ∧
      final.mem header = Rv64.Sem.rx state Rv64.s0 ∧
      final.mem (header + 8) = Rv64.Sem.rx state Rv64.ra ∧
      (∀ address, address ≠ header → address ≠ header + 8 → final.mem address = state.mem address) ∧
      final.f = state.f := by
  have ownerNext : owner (pc + 1) = some active := by
    have checked := (guarded_frame_lookup valid lookup).1
    simp only [checkFrameEdges, owned, Bool.and_eq_true, decide_eq_true_eq, beq_iff_eq] at checked
    exact checked.2.2
  by_cases small : words * 8 < 2048
  · obtain ⟨selected, step, facts, final, ran, next, sp, fp, savedFrame, savedLink, outside, floats⟩ :=
      rv64_small_enter_simulates_at valid lookup before state base stack
        stackRegister small stackSpace stackWord stackAligned (scratch := scratch) (frames := frames)
    rw [selected] at layout
    have inText : Rv64.Sem.Steps base text state final := by
      rw [layout]
      have run := rv64_decoded_steps base leading _ state final start (rv64SmallEntrySequence_decodes small) ?_ ran
      · exact run.append trailing
      · intro i member initial next execution
        simp [rv64SmallEntrySequence] at member
        rcases member with rfl | rfl | rfl | rfl
        all_goals
          simp only [Rv64.Sem.exec] at execution
          first | (cases execution; rfl) | (split at execution <;> first | (cases execution; rfl) | contradiction)
    refine ⟨step, ownerNext, facts, final, inText, ?_, sp, fp, savedFrame, savedLink, outside, floats⟩
    rw [next]
    simp [select, rv64Bytes, Rv64.emit, Rv64.subSp, small]
  · let localState := Rv64.Sem.setPc state 0
    obtain ⟨_, step, facts, localFinal, ran, next, sp, fp, savedFrame, savedLink, outside, floats⟩ :=
      rv64_large_enter_simulates_at valid lookup before localState
        (base + 4 * leading.length) stack rfl stackRegister (Nat.le_of_not_lt small)
        stackSpace stackWord stackAligned (scratch := scratch) (frames := frames)
    let final := Rv64.Sem.setPc localFinal (localFinal.pc + 4 * leading.length)
    have sameLayout : Rv64.Sem.code lab
        ((select (.enter words)).flatMap Rv64.emit) =
        Rv64.Sem.code (fun _ => 0) ((select (.enter words)).flatMap Rv64.emit) := by
      simp only [select, List.flatMap_cons, List.flatMap_nil, List.append_nil, Rv64.emit,
        Rv64.subSp, ite_eq_right small]
      rfl
    have inText : Rv64.Sem.Steps base text state final := by
      rw [sameLayout] at layout
      rw [layout]
      have relocated := ran.shift leading
      have initial : Rv64.Sem.setPc localState (localState.pc + 4 * leading.length) = state := by
        simp only [localState, Rv64.Sem.setPc_pc, Int.zero_add, Rv64.Sem.setPc_setPc, ← start,
          Rv64.Sem.setPc_self]
      rw [initial] at relocated
      exact relocated.append trailing
    have finalPc : final.pc = state.pc + ((select (.enter words)).map rv64Bytes).sum := by
      change localFinal.pc + 4 * leading.length = _
      rw [← start, next, Int.add_comm]
      simp [select, rv64Bytes, Rv64.emit, Rv64.subSp, small, Rv64.imm]
    exact ⟨step, ownerNext, facts, final, inText, finalPc, sp, fp, savedFrame, savedLink, outside, floats⟩

private theorem rv64_enter_in_layout
    {words : Nat}
    (valid : validateGuardedFrameProgram rows labels entries owner post certificate = true)
    (lookup : rows[pc]? = some (.enter words)) (owned : owner pc = some active)
    (before : certificate.holds pc memory)
    (state : Rv64.Sem.St) (base stack : Int) (fallback : Nat → Int)
    (atEntry : state.pc = rowOffset rv64Bytes rows pc)
    (stackRegister : Rv64.Sem.rx state Rv64.sp = stack)
    (stackSpace : 16 + (words : Int) * 8 ≤ stack)
    (text leading trailing : List Rv64.Inst)
    (size : (4 : Int) * leading.length = rowOffset rv64Bytes rows pc)
    (layout : text = leading ++
      Rv64.Sem.code (fun label => rv64TextAddress rows labels fallback label - 4 * leading.length)
        ((select (.enter words)).flatMap Rv64.emit) ++ trailing)
    (stackWord : stack < W) (stackAligned : stack % 8 = 0) :
    let header := stack - 16
    sourceFrameStep (program rows labels) pc scratch memory frames =
      (.next (pc + 1) (enterFrame scratch memory), frames) ∧
    owner (pc + 1) = some active ∧ certificate.holds (pc + 1) (enterFrame scratch memory) ∧
    ∃ final, Rv64.Sem.Steps base text state final ∧
      final.pc = rowOffset rv64Bytes rows (pc + 1) ∧
      Rv64.Sem.rx final Rv64.sp = header - (words : Int) * 8 ∧
      Rv64.Sem.rx final Rv64.s0 = header ∧
      final.mem header = Rv64.Sem.rx state Rv64.s0 ∧
      final.mem (header + 8) = Rv64.Sem.rx state Rv64.ra ∧
      (∀ address, address ≠ header → address ≠ header + 8 → final.mem address = state.mem address) ∧
      final.f = state.f := by
  obtain ⟨step, ownerNext, facts, final, ran, next, sp, fp, savedFrame, savedLink, outside, floats⟩ :=
    rv64_enter_in_physical_layout valid lookup owned before state base stack _ stackRegister
      stackSpace text leading trailing (atEntry.trans size.symm) layout stackWord stackAligned
      (scratch := scratch) (frames := frames)
  refine ⟨step, ownerNext, facts, final, ran, ?_, sp, fp, savedFrame, savedLink, outside, floats⟩
  rw [next, atEntry, rowOffset_next rv64Bytes lookup]

/-- Both RV64 frame-allocation paths fetch and execute in the full modeled
text. They save exactly the words consumed by the decoded epilogue. -/
theorem checked_guarded_rv64_enter_in_text
    {words : Nat}
    (valid : validateGuardedFrameProgram rows labels entries owner post certificate = true)
    (lookup : rows[pc]? = some (.enter words)) (owned : owner pc = some active)
    (before : certificate.holds pc memory)
    (state : Rv64.Sem.St) (base stack : Int) (fallback : Nat → Int)
    (atEntry : state.pc = rowOffset rv64Bytes rows pc)
    (stackRegister : Rv64.Sem.rx state Rv64.sp = stack)
    (stackSpace : 16 + (words : Int) * 8 ≤ stack)
    (stackWord : stack < W) (stackAligned : stack % 8 = 0) :
    let header := stack - 16
    sourceFrameStep (program rows labels) pc scratch memory frames =
      (.next (pc + 1) (enterFrame scratch memory), frames) ∧
    owner (pc + 1) = some active ∧ certificate.holds (pc + 1) (enterFrame scratch memory) ∧
    ∃ final, Rv64.Sem.Steps base (rv64Text rows labels fallback) state final ∧
      final.pc = rowOffset rv64Bytes rows (pc + 1) ∧
      Rv64.Sem.rx final Rv64.sp = header - (words : Int) * 8 ∧
      Rv64.Sem.rx final Rv64.s0 = header ∧
      final.mem header = Rv64.Sem.rx state Rv64.s0 ∧
      final.mem (header + 8) = Rv64.Sem.rx state Rv64.ra ∧
      (∀ address, address ≠ header → address ≠ header + 8 → final.mem address = state.mem address) ∧
      final.f = state.f := by
  obtain ⟨size, trailing, layout⟩ := rv64Text_row lookup labels fallback
  exact rv64_enter_in_layout valid lookup owned before state base stack fallback atEntry stackRegister
    stackSpace _ _ trailing size (by rw [Rv64.Sem.code_length]; exact layout) stackWord stackAligned

private def Rv64RowPlaced (rows : List Lir) (labels : Vesper.CodegenControlFlow.Labels)
    (fallback : Nat → Int) (text : List Rv64.Inst) (pc : Nat) (row : Lir) : Prop :=
  ∃ leading trailing, (4 : Int) * leading.length = rowOffset rv64Bytes rows pc ∧
    text = leading ++ Rv64.Sem.code
      (fun label => rv64TextAddress rows labels fallback label - 4 * leading.length)
      ((select row).flatMap Rv64.emit) ++ trailing

private theorem rv64_call_enter_in_layout
    {words : Nat}
    (valid : validateGuardedFrameProgram rows labels entries owner post certificate = true)
    (call : rows[pc]? = some (.call label)) (linked : labels label = some callee)
    (entry : rows[callee]? = some (.enter words))
    (owned : owner pc = some active) (before : certificate.holds pc caller)
    (framesChecked : CheckedGuardedFrames rows labels owner certificate active frames)
    (state : Rv64.Sem.St) (base stack : Int) (fallback : Nat → Int)
    (atCall : state.pc = rowOffset rv64Bytes rows pc)
    (baseAligned : base % 2 = 0)
    (targetWord : Rv64.Sem.Word (base + rowOffset rv64Bytes rows callee))
    (linkWord : Rv64.Sem.Word (base + rowOffset rv64Bytes rows (pc + 1)))
    (reachable : let hi := Rv64.hiOf (rowOffset rv64Bytes rows callee - state.pc);
      -2 ^ 19 ≤ hi ∧ hi < 2 ^ 19)
    (stackRegister : Rv64.Sem.rx state Rv64.sp = stack)
    (stackSpace : 16 + (words : Int) * 8 ≤ stack) (stackWord : stack < W)
    (text : List Rv64.Inst)
    (callLayout : Rv64RowPlaced rows labels fallback text pc (.call label))
    (entryLayout : Rv64RowPlaced rows labels fallback text callee (.enter words))
    (stackAligned : stack % 8 = 0) :
    let saved : List (Vesper.CodegenControlFlow.Calls.Frame Store) := ⟨pc + 1, caller⟩ :: frames
    let input := callInput scratch caller
    let header := stack - 16
    sourceFrameStep (program rows labels) pc scratch caller frames = (.next callee input, saved) ∧
    sourceFrameStep (program rows labels) callee scratch input saved =
      (.next (callee + 1) (enterFrame scratch input), saved) ∧
    owner (callee + 1) = some callee ∧
    certificate.holds (callee + 1) (enterFrame scratch input) ∧
    CheckedGuardedFrames rows labels owner certificate callee saved ∧
    ∃ final, Rv64.Sem.Steps base text state final ∧
      final.pc = rowOffset rv64Bytes rows (callee + 1) ∧
      Rv64.Sem.rx final Rv64.sp = header - (words : Int) * 8 ∧
      Rv64.Sem.rx final Rv64.s0 = header ∧
      final.mem header = Rv64.Sem.rx state Rv64.s0 ∧
      final.mem (header + 8) = base + rowOffset rv64Bytes rows (pc + 1) ∧
      (∀ address, address ≠ header → address ≠ header + 8 → final.mem address = state.mem address) ∧
      final.f = state.f := by
  obtain ⟨callLeading, callTrailing, callSize, callText⟩ := callLayout
  obtain ⟨entryLeading, entryTrailing, entrySize, entryText⟩ := entryLayout
  obtain ⟨callStep, facts, ownerCallee, savedFrames, _, _, _, _, called, machineCall, atEntry,
      savedLink, callMem, callFloats, registers⟩ :=
    rv64_call_in_layout valid call linked owned before framesChecked state base fallback
      atCall baseAligned targetWord linkWord text callLeading callTrailing callSize callText reachable (scratch := scratch)
  have stackAtEntry := (registers Rv64.sp (by decide)).trans stackRegister
  obtain ⟨entryStep, ownerNext, entryFacts, final, machineEntry, next, sp, fp, frameWord, link, outside, floats⟩ :=
    rv64_enter_in_layout valid entry ownerCallee facts called base stack fallback atEntry
      stackAtEntry stackSpace text entryLeading entryTrailing entrySize entryText stackWord stackAligned (scratch := scratch) (frames := ⟨pc + 1, caller⟩ :: frames)
  exact ⟨callStep, entryStep, ownerNext, entryFacts, savedFrames, final, machineCall.trans machineEntry,
    next, sp, fp, frameWord.trans (registers Rv64.s0 (by decide)), link.trans savedLink,
    fun address outsideFrame outsideLink =>
      (outside address outsideFrame outsideLink).trans (congrFun callMem address), floats.trans callFloats⟩

/-- A full-text far call and callee entry form one trace. The saved link
word is the physical address of the certified caller continuation. -/
theorem checked_guarded_rv64_call_enter_in_text
    {words : Nat}
    (valid : validateGuardedFrameProgram rows labels entries owner post certificate = true)
    (call : rows[pc]? = some (.call label)) (linked : labels label = some callee)
    (entry : rows[callee]? = some (.enter words))
    (owned : owner pc = some active) (before : certificate.holds pc caller)
    (framesChecked : CheckedGuardedFrames rows labels owner certificate active frames)
    (state : Rv64.Sem.St) (base stack : Int) (fallback : Nat → Int)
    (atCall : state.pc = rowOffset rv64Bytes rows pc)
    (baseAligned : base % 2 = 0)
    (targetWord : Rv64.Sem.Word (base + rowOffset rv64Bytes rows callee))
    (linkWord : Rv64.Sem.Word (base + rowOffset rv64Bytes rows (pc + 1)))
    (reachable : let hi := Rv64.hiOf (rowOffset rv64Bytes rows callee - state.pc);
      -2 ^ 19 ≤ hi ∧ hi < 2 ^ 19)
    (stackRegister : Rv64.Sem.rx state Rv64.sp = stack)
    (stackSpace : 16 + (words : Int) * 8 ≤ stack) (stackWord : stack < W)
    (stackAligned : stack % 8 = 0) :
    let saved : List (Vesper.CodegenControlFlow.Calls.Frame Store) := ⟨pc + 1, caller⟩ :: frames
    let input := callInput scratch caller
    let header := stack - 16
    sourceFrameStep (program rows labels) pc scratch caller frames = (.next callee input, saved) ∧
    sourceFrameStep (program rows labels) callee scratch input saved =
      (.next (callee + 1) (enterFrame scratch input), saved) ∧
    owner (callee + 1) = some callee ∧
    certificate.holds (callee + 1) (enterFrame scratch input) ∧
    CheckedGuardedFrames rows labels owner certificate callee saved ∧
    ∃ final, Rv64.Sem.Steps base (rv64Text rows labels fallback) state final ∧
      final.pc = rowOffset rv64Bytes rows (callee + 1) ∧
      Rv64.Sem.rx final Rv64.sp = header - (words : Int) * 8 ∧
      Rv64.Sem.rx final Rv64.s0 = header ∧
      final.mem header = Rv64.Sem.rx state Rv64.s0 ∧
      final.mem (header + 8) = base + rowOffset rv64Bytes rows (pc + 1) ∧
      (∀ address, address ≠ header → address ≠ header + 8 → final.mem address = state.mem address) ∧
      final.f = state.f := by
  obtain ⟨callSize, callTrailing, callText⟩ := rv64Text_row call labels fallback
  obtain ⟨entrySize, entryTrailing, entryText⟩ := rv64Text_row entry labels fallback
  exact rv64_call_enter_in_layout valid call linked entry owned before framesChecked state base stack fallback
    atCall baseAligned targetWord linkWord reachable stackRegister stackSpace stackWord (rv64Text rows labels fallback)
    ⟨_, callTrailing, callSize, by rw [Rv64.Sem.code_length]; exact callText⟩
    ⟨_, entryTrailing, entrySize, by rw [Rv64.Sem.code_length]; exact entryText⟩ stackAligned

/-- A body simulation in one active frame. A completed nested call can
change memory below this frame, but preserves its saved header and the
protected addresses of its ancestors. -/
def Rv64BodyExecutionIn (rows : List Lir) (labels : Vesper.CodegenControlFlow.Labels) (owner : Nat → Option Nat)
    (certificate : Vesper.CodegenFlowValidation.VariantFacts.VariantCertificate) (fr : Rv64.Sem.Frame) (base : Int)
    (text : List Rv64.Inst) (active : Nat) (frames : List (Vesper.CodegenControlFlow.Calls.Frame Store))
    (pc : Nat) (source : Store) (stop : Nat) (updated : Store) : Prop :=
  ∀ memory state, owner pc = some active → certificate.holds pc source →
    CheckedGuardedFrames rows labels owner certificate active frames →
    Rel source memory → Rv64.Sem.Corr fr false memory state →
    state.pc = rowOffset rv64Bytes rows pc →
    owner stop = some active ∧ certificate.holds stop updated ∧
    ∃ after final, Rel updated after ∧
      Rv64.Sem.Steps base text state final ∧
      final.pc = rowOffset rv64Bytes rows stop ∧
      Rv64.Sem.Corr fr false after final ∧ Rv64.Sem.ActiveFramePreserved fr state final

abbrev Rv64BodyExecution (rows : List Lir) (labels : Vesper.CodegenControlFlow.Labels) (owner : Nat → Option Nat)
    (certificate : Vesper.CodegenFlowValidation.VariantFacts.VariantCertificate) (fr : Rv64.Sem.Frame) (base : Int)
    (fallback : Nat → Int) (active : Nat) (frames : List (Vesper.CodegenControlFlow.Calls.Frame Store))
    (pc : Nat) (source : Store) (stop : Nat) (updated : Store) : Prop :=
  Rv64BodyExecutionIn rows labels owner certificate fr base (rv64Text rows labels fallback)
    active frames pc source stop updated

theorem Rv64BodyExecutionIn.trans
    (first : Rv64BodyExecutionIn rows labels owner certificate fr base text active frames pc source mid middle)
    (second : Rv64BodyExecutionIn rows labels owner certificate fr base text active frames mid middle stop updated) :
    Rv64BodyExecutionIn rows labels owner certificate fr base text active frames pc source stop updated := by
  intro memory state owned facts stack related corr atRow
  obtain ⟨ownerMid, factsMid, memMid, stateMid, relMid, ranFirst, atMid, corrMid, preservedFirst⟩ :=
    first memory state owned facts stack related corr atRow
  obtain ⟨ownerStop, factsStop, memStop, final, relStop, ranSecond, atStop, corrStop, preservedSecond⟩ :=
    second memMid stateMid ownerMid factsMid stack relMid corrMid atMid
  exact ⟨ownerStop, factsStop, memStop, final, relStop, ranFirst.trans ranSecond, atStop,
    corrStop, preservedFirst.trans preservedSecond⟩

theorem Rv64BodyExecution.localTrace
    (valid : validateGuardedFrameProgram rows labels entries owner post certificate = true)
    (trace : Rv64LocalTrace rows labels fr pc source stop updated)
    (frameOk : fr.Ok) (negFlips : Rv64.Sem.FNegFlips) :
    Rv64BodyExecution rows labels owner certificate fr base fallback active frames pc source stop updated := by
  intro memory state owned facts _ related corr atRow
  obtain ⟨ownerStop, factsStop, after, final, agrees, executed, atStop, finalCorr, preserved⟩ :=
    checked_guarded_rv64_local_trace valid trace owned facts frameOk negFlips base fallback
      memory state related corr atRow
  exact ⟨ownerStop, factsStop, after, final, agrees, executed, atStop, finalCorr, preserved.active⟩

private theorem rv64_callee_input_memory
    (fr callerFrame : Rv64.Sem.Frame) (frameOk : fr.Ok) (stack : Int)
    (frameLayout : fr.sp + 8 * fr.words + 16 = stack) (callerSp : callerFrame.sp = stack)
    (sharedArgs : fr.inWords = callerFrame.out) (sharedHeap : fr.heapWords = callerFrame.heapWords)
    (state entered : Rv64.Sem.St) (scratch caller : Store)
    (outside : ∀ address, address ≠ stack - 16 → address ≠ stack - 16 + 8 →
      entered.mem address = state.mem address)
    (localWords : ∀ n, fr.Valid (.slot n) →
      state.mem (fr.addr (.slot n)) = enc (scratch (.slot n)))
    (outgoingWords : ∀ n, fr.Valid (.out n) →
      state.mem (fr.addr (.out n)) = enc (scratch (.out n)))
    (callerMemory : ∀ loc, callerFrame.Valid loc →
      state.mem (callerFrame.addr loc) = enc (caller loc)) :
    ∀ loc, fr.Valid loc → entered.mem (fr.addr loc) = enc (enterFrame scratch (callInput scratch caller) loc) := by
  have frameEq : stack - 16 = fr.sp + 8 * fr.words := by omega
  intro l validLoc
  have ⟨outsideFrame, outsideLink⟩ := fr.addr_ne_header frameOk validLoc
  rw [outside _ (frameEq.symm ▸ outsideFrame) (by rw [frameEq]; exact outsideLink)]
  cases l with
  | slot n => exact localWords n validLoc
  | out n => exact outgoingWords n validLoc
  | inn n =>
    rw [Rv64.Sem.Frame.addr, frameLayout]
    have validOut : callerFrame.Valid (.out n) := by
      simpa [Rv64.Sem.Frame.Valid, sharedArgs] using validLoc
    simpa [Rv64.Sem.Frame.addr, callerSp, enterFrame, callInput] using
      callerMemory (.out n) validOut
  | heap n =>
    exact callerMemory (.heap n) (by simpa [Rv64.Sem.Frame.Valid, sharedHeap] using validLoc)

private theorem rv64_caller_restored_memory
    (fr callerFrame : Rv64.Sem.Frame) (frameOk : fr.Ok) (callerFrameOk : callerFrame.Ok)
    (stack : Int) (frameLayout : fr.sp + 8 * fr.words + 16 = stack) (callerSp : callerFrame.sp = stack)
    (sharedArgs : fr.inWords = callerFrame.out) (sharedHeap : fr.heapWords = callerFrame.heapWords)
    (state entered final : Rv64.Sem.St) (caller returned resumed : Store)
    (output : Vesper.CodegenControlFlow.Calls.returnOutput caller returned = resumed)
    (outside : ∀ address, address ≠ stack - 16 → address ≠ stack - 16 + 8 →
      entered.mem address = state.mem address)
    (outsideCallee : ∀ address, fr.sp ≤ address → (∀ loc, fr.Valid loc → address ≠ fr.addr loc) →
      final.mem address = entered.mem address)
    (callerMemory : ∀ loc, callerFrame.Valid loc →
      state.mem (callerFrame.addr loc) = enc (caller loc))
    (calleeMemory : ∀ loc, fr.Valid loc → final.mem (fr.addr loc) = enc (returned loc))
    (restoredSp : Rv64.Sem.rx final Rv64.sp = Rv64.Sem.rx state Rv64.sp)
    (restoredFp : Rv64.Sem.rx final Rv64.s0 = Rv64.Sem.rx state Rv64.s0) :
    (∀ loc, callerFrame.Valid loc → final.mem (callerFrame.addr loc) = enc (resumed loc)) ∧
    Rv64.Sem.ActiveFramePreserved callerFrame state final := by
  have preservePrivate (address : Int)
      (lower : callerFrame.sp + 8 * callerFrame.out ≤ address)
      (upper : address < callerFrame.sp + 8 * callerFrame.words + 16 + 8 * callerFrame.inWords) :
      final.mem address = state.mem address := by
    have outLe := frameOk.out_le
    rw [outsideCallee address (by omega), outside address (by omega) (by omega)]
    intro loc validLoc
    cases loc with
    | slot n | out n | inn n =>
      simp only [Rv64.Sem.Frame.Valid] at validLoc
      simp only [Rv64.Sem.Frame.addr]
      omega
    | heap n =>
      simp only [Rv64.Sem.Frame.Valid] at validLoc
      simp only [Rv64.Sem.Frame.addr]
      cases callerFrameOk.apart <;> omega
  have resumedMemory (loc : Loc) (validLoc : callerFrame.Valid loc) :
      final.mem (callerFrame.addr loc) = enc (resumed loc) := by
    rw [← output]
    cases loc with
    | out n =>
      have validIn : fr.Valid (.inn n) := by
        simpa [Rv64.Sem.Frame.Valid, sharedArgs] using validLoc
      simpa [Rv64.Sem.Frame.addr, callerSp, frameLayout,
        Vesper.CodegenControlFlow.Calls.returnOutput] using calleeMemory (.inn n) validIn
    | heap n =>
      exact calleeMemory (.heap n) (by simpa [Rv64.Sem.Frame.Valid, sharedHeap] using validLoc)
    | slot n | inn n =>
      have outLe := callerFrameOk.out_le
      rw [preservePrivate]
      · exact callerMemory _ validLoc
      all_goals simp only [Rv64.Sem.Frame.Valid] at validLoc
      all_goals simp only [Rv64.Sem.Frame.addr]
      all_goals omega
  have preserveAbove (address : Int) (lower : callerFrame.sp ≤ address)
      (separate : ∀ loc, callerFrame.Valid loc → address ≠ callerFrame.addr loc) :
      final.mem address = state.mem address := by
    have outLe := frameOk.out_le
    rw [outsideCallee address (by omega), outside address (by omega) (by omega)]
    intro loc validLoc
    cases loc with
    | slot n | out n =>
      simp only [Rv64.Sem.Frame.Valid] at validLoc
      simp only [Rv64.Sem.Frame.addr]
      omega
    | inn n =>
      have validOut : callerFrame.Valid (.out n) := by
        simpa [Rv64.Sem.Frame.Valid, sharedArgs] using validLoc
      simpa [Rv64.Sem.Frame.addr, frameLayout, callerSp] using separate (.out n) validOut
    | heap n =>
      exact separate (.heap n) (by simpa [Rv64.Sem.Frame.Valid, sharedHeap] using validLoc)
  have header : Rv64.Sem.SameFrameHeader callerFrame state final :=
    ⟨restoredSp, restoredFp, preserveAbove _ (by omega)
      (fun _ locValid => (callerFrame.addr_ne_header callerFrameOk locValid).1.symm),
      preserveAbove _ (by omega)
        (fun _ locValid => (callerFrame.addr_ne_header callerFrameOk locValid).2.symm)⟩
  exact ⟨resumedMemory, ⟨header, preserveAbove⟩⟩

private theorem rv64_call_body_return_in_layout
    {words : Nat}
    (valid : validateGuardedFrameProgram rows labels entries owner post certificate = true)
    (call : rows[pc]? = some (.call label)) (linked : labels label = some callee)
    (entry : rows[callee]? = some (.enter words)) (summary : entries callee = some info)
    (owned : owner pc = some active) (before : certificate.holds pc caller)
    (framesChecked : CheckedGuardedFrames rows labels owner certificate active frames)
    (fr : Rv64.Sem.Frame) (frameOk : fr.Ok)
    (ret : rows[returnPc]? = some .ret)
    (state : Rv64.Sem.St) (base stack : Int) (fallback : Nat → Int)
    (atCall : state.pc = rowOffset rv64Bytes rows pc)
    (baseAligned : base % 2 = 0)
    (targetWord : Rv64.Sem.Word (base + rowOffset rv64Bytes rows callee))
    (linkWord : Rv64.Sem.Word (base + rowOffset rv64Bytes rows (pc + 1)))
    (reachable : let hi := Rv64.hiOf (rowOffset rv64Bytes rows callee - state.pc);
      -2 ^ 19 ≤ hi ∧ hi < 2 ^ 19)
    (stackRegister : Rv64.Sem.rx state Rv64.sp = stack)
    (stackWord : stack < W) (stackAligned : stack % 8 = 0)
    (frameWords : fr.words = words) (frameLayout : fr.sp + 8 * fr.words + 16 = stack)
    (registerWords : ∀ r, Rv64.Sem.Word (state.x r))
    (memoryWords : ∀ address, Rv64.Sem.Word (state.mem address))
    (localWords : ∀ n, fr.Valid (.slot n) →
      state.mem (fr.addr (.slot n)) = enc (scratch (.slot n)))
    (outgoingWords : ∀ n, fr.Valid (.out n) →
      state.mem (fr.addr (.out n)) = enc (scratch (.out n)))
    (callerFrame : Rv64.Sem.Frame) (callerFrameOk : callerFrame.Ok)
    (callerSp : callerFrame.sp = stack)
    (callerFp : Rv64.Sem.rx state Rv64.s0 = callerFrame.sp + 8 * callerFrame.words)
    (sharedArgs : fr.inWords = callerFrame.out)
    (sharedHeap : fr.heapWords = callerFrame.heapWords)
    (callerMemory : ∀ loc, callerFrame.Valid loc →
      state.mem (callerFrame.addr loc) = enc (caller loc))
    (text : List Rv64.Inst)
    (callLayout : Rv64RowPlaced rows labels fallback text pc (.call label))
    (entryLayout : Rv64RowPlaced rows labels fallback text callee (.enter words))
    (returnLayout : ∃ leading trailing, (4 : Int) * leading.length = rowOffset rv64Bytes rows returnPc ∧
      text = leading ++ rv64ReturnSequence ++ trailing)
    (body : Rv64BodyExecutionIn rows labels owner certificate fr base text callee
      (⟨pc + 1, caller⟩ :: frames) (callee + 1)
      (enterFrame scratch (callInput scratch caller)) returnPc returned) :
    let saved : List (Vesper.CodegenControlFlow.Calls.Frame Store) := ⟨pc + 1, caller⟩ :: frames
    let input := callInput scratch caller
    sourceFrameStep (program rows labels) pc scratch caller frames = (.next callee input, saved) ∧
    sourceFrameStep (program rows labels) callee scratch input saved =
      (.next (callee + 1) (enterFrame scratch input), saved) ∧
    ∃ resumed final,
      sourceFrameStep (program rows labels) returnPc scratch returned saved = (.next (pc + 1) resumed, frames) ∧
      certificate.holds (pc + 1) resumed ∧
      Rv64.Sem.Steps base text state final ∧
      final.pc = rowOffset rv64Bytes rows (pc + 1) ∧
      Rv64.Sem.rx final Rv64.sp = Rv64.Sem.rx state Rv64.sp ∧
      Rv64.Sem.rx final Rv64.s0 = Rv64.Sem.rx state Rv64.s0 ∧
      Rv64.Sem.rx final Rv64.ra = base + rowOffset rv64Bytes rows (pc + 1) ∧
      owner (pc + 1) = some active ∧
      Rv64.Sem.ActiveFramePreserved callerFrame state final ∧
      ∃ memory, Rel resumed memory ∧ Rv64.Sem.Corr callerFrame false memory final := by
  have space : 16 + (words : Int) * 8 ≤ stack := by
    have lower := frameOk.nonneg
    omega
  obtain ⟨callStep, entryStep, ownerNext, entryFacts, savedFrames, entered, machineEntry, entryPc,
      sp, fp, frameWord, link, outside, _⟩ :=
    rv64_call_enter_in_layout valid call linked entry owned before framesChecked
      state base stack fallback atCall baseAligned targetWord linkWord reachable stackRegister
      space stackWord text callLayout entryLayout stackAligned (scratch := scratch)
  let initial := enterFrame scratch (callInput scratch caller)
  let abstract : Mach := ⟨fun l => enc (initial l), fun r => Rv64.Sem.rx entered (Rv64.regX r)⟩
  have ⟨enteredWords, enteredMemory⟩ := machineEntry.preserves_words registerWords memoryWords
  have frameEq : stack - 16 = fr.sp + 8 * fr.words := by omega
  have inputMem := rv64_callee_input_memory fr callerFrame frameOk stack frameLayout callerSp
    sharedArgs sharedHeap state entered scratch caller outside localWords outgoingWords callerMemory
  have initialCorr : Rv64.Sem.Corr fr false abstract entered :=
    ⟨enteredWords, enteredMemory, sp.trans (by omega), fp.trans frameEq, inputMem,
      rfl, rfl, by simp⟩
  obtain ⟨returnOwner, returnFacts, after, returning, returnedRel, executed, returnAddress,
      returnCorr, preserved⟩ :=
    body abstract entered ownerNext entryFacts savedFrames (fun _ => rfl) initialCorr entryPc
  obtain ⟨resumed, final, run, returnStep, facts, continuation, stackRestored,
      frameRestored, savedLink, calleeMemory, outsideCallee⟩ :=
    rv64_body_then_return valid call linked summary before ret frameOk base
      text returnLayout entered returning
      after returnOwner returnFacts returnedRel returnCorr executed returnAddress preserved.header
      (fun address => fr.sp ≤ address) preserved.outside
      (frameLayout ▸ stackWord) baseAligned linkWord (by rw [← frameEq]; exact link)
  have sourceReturn : sourceFrameStep (program rows labels) returnPc scratch returned (⟨pc + 1, caller⟩ :: frames) =
      (.next (pc + 1) resumed, frames) := by
    simp only [sourceFrameStep, program, ret, Vesper.CodegenControlFlow.Calls.sourceFrameRow,
      sourceRow, Vesper.CodegenControlFlow.Calls.advanceFrame, returnStep]
  have output : Vesper.CodegenControlFlow.Calls.returnOutput caller returned = resumed := by
    simpa [resumeSource] using returnStep
  have restoredSp := stackRestored.trans (frameLayout.trans stackRegister.symm)
  have restoredFp : Rv64.Sem.rx final Rv64.s0 = Rv64.Sem.rx state Rv64.s0 :=
    frameRestored.trans (frameEq ▸ frameWord)
  obtain ⟨resumedMemory, activeFrame⟩ :=
    rv64_caller_restored_memory fr callerFrame frameOk callerFrameOk stack frameLayout callerSp
      sharedArgs sharedHeap state entered final caller returned resumed output outside outsideCallee
      callerMemory calleeMemory restoredSp restoredFp
  obtain ⟨_, _, callerOwner, ownsCall, _, ownsContinuation⟩ := guarded_call_edge_topology valid call linked
  have ownerEq : callerOwner = active := Option.some.inj (ownsCall.symm.trans owned)
  have execution := machineEntry.trans run
  have ⟨finalWords, finalMemory⟩ := execution.preserves_words registerWords memoryWords
  let memory : Mach := ⟨fun loc => enc (resumed loc), fun r => Rv64.Sem.rx final (Rv64.regX r)⟩
  have corr : Rv64.Sem.Corr callerFrame false memory final :=
    ⟨finalWords, finalMemory, restoredSp.trans (stackRegister.trans callerSp.symm),
      restoredFp.trans callerFp, resumedMemory, rfl, rfl, by simp⟩
  exact ⟨callStep, entryStep, resumed, final, sourceReturn, facts, execution, continuation,
    restoredSp, restoredFp, savedLink, ownerEq ▸ ownsContinuation, activeFrame,
    memory, (fun _ => rfl), corr⟩

theorem checked_guarded_rv64_call_execution_return_in_text
    {words : Nat}
    (valid : validateGuardedFrameProgram rows labels entries owner post certificate = true)
    (call : rows[pc]? = some (.call label)) (linked : labels label = some callee)
    (entry : rows[callee]? = some (.enter words)) (summary : entries callee = some info)
    (owned : owner pc = some active) (before : certificate.holds pc caller)
    (framesChecked : CheckedGuardedFrames rows labels owner certificate active frames)
    (fr : Rv64.Sem.Frame) (frameOk : fr.Ok)
    (ret : rows[returnPc]? = some .ret)
    (state : Rv64.Sem.St) (base stack : Int) (fallback : Nat → Int)
    (atCall : state.pc = rowOffset rv64Bytes rows pc)
    (baseAligned : base % 2 = 0)
    (targetWord : Rv64.Sem.Word (base + rowOffset rv64Bytes rows callee))
    (linkWord : Rv64.Sem.Word (base + rowOffset rv64Bytes rows (pc + 1)))
    (reachable : let hi := Rv64.hiOf (rowOffset rv64Bytes rows callee - state.pc);
      -2 ^ 19 ≤ hi ∧ hi < 2 ^ 19)
    (stackRegister : Rv64.Sem.rx state Rv64.sp = stack)
    (stackWord : stack < W) (stackAligned : stack % 8 = 0)
    (frameWords : fr.words = words) (frameLayout : fr.sp + 8 * fr.words + 16 = stack)
    (registerWords : ∀ r, Rv64.Sem.Word (state.x r))
    (memoryWords : ∀ address, Rv64.Sem.Word (state.mem address))
    (localWords : ∀ n, fr.Valid (.slot n) →
      state.mem (fr.addr (.slot n)) = enc (scratch (.slot n)))
    (outgoingWords : ∀ n, fr.Valid (.out n) →
      state.mem (fr.addr (.out n)) = enc (scratch (.out n)))
    (callerFrame : Rv64.Sem.Frame) (callerFrameOk : callerFrame.Ok)
    (callerSp : callerFrame.sp = stack)
    (callerFp : Rv64.Sem.rx state Rv64.s0 = callerFrame.sp + 8 * callerFrame.words)
    (sharedArgs : fr.inWords = callerFrame.out)
    (sharedHeap : fr.heapWords = callerFrame.heapWords)
    (callerMemory : ∀ loc, callerFrame.Valid loc →
      state.mem (callerFrame.addr loc) = enc (caller loc))
    (body : Rv64BodyExecution rows labels owner certificate fr base fallback callee
      (⟨pc + 1, caller⟩ :: frames) (callee + 1)
      (enterFrame scratch (callInput scratch caller)) returnPc returned) :
    let saved : List (Vesper.CodegenControlFlow.Calls.Frame Store) := ⟨pc + 1, caller⟩ :: frames
    let input := callInput scratch caller
    sourceFrameStep (program rows labels) pc scratch caller frames = (.next callee input, saved) ∧
    sourceFrameStep (program rows labels) callee scratch input saved =
      (.next (callee + 1) (enterFrame scratch input), saved) ∧
    ∃ resumed final,
      sourceFrameStep (program rows labels) returnPc scratch returned saved = (.next (pc + 1) resumed, frames) ∧
      certificate.holds (pc + 1) resumed ∧
      Rv64.Sem.Steps base (rv64Text rows labels fallback) state final ∧
      final.pc = rowOffset rv64Bytes rows (pc + 1) ∧
      Rv64.Sem.rx final Rv64.sp = Rv64.Sem.rx state Rv64.sp ∧
      Rv64.Sem.rx final Rv64.s0 = Rv64.Sem.rx state Rv64.s0 ∧
      Rv64.Sem.rx final Rv64.ra = base + rowOffset rv64Bytes rows (pc + 1) ∧
      owner (pc + 1) = some active ∧
      Rv64.Sem.ActiveFramePreserved callerFrame state final ∧
      ∃ memory, Rel resumed memory ∧ Rv64.Sem.Corr callerFrame false memory final := by
  obtain ⟨callSize, callTrailing, callText⟩ := rv64Text_row call labels fallback
  obtain ⟨entrySize, entryTrailing, entryText⟩ := rv64Text_row entry labels fallback
  exact rv64_call_body_return_in_layout valid call linked entry summary owned before framesChecked
    fr frameOk ret state base stack fallback atCall baseAligned targetWord linkWord reachable stackRegister
    stackWord stackAligned frameWords frameLayout registerWords memoryWords localWords outgoingWords
    callerFrame callerFrameOk callerSp callerFp sharedArgs sharedHeap callerMemory (rv64Text rows labels fallback)
    ⟨_, callTrailing, callSize, by rw [Rv64.Sem.code_length]; exact callText⟩
    ⟨_, entryTrailing, entrySize, by rw [Rv64.Sem.code_length]; exact entryText⟩
    (rv64_text_return_layout ret labels fallback) body

/-- A certified far call, entry, finite same-frame body, and return execute
as one RV64 trace, preserving the resumed caller's modeled memory. The
callee's incoming words alias the caller's outgoing words. -/
theorem checked_guarded_rv64_call_body_return_in_text
    {words : Nat}
    (valid : validateGuardedFrameProgram rows labels entries owner post certificate = true)
    (call : rows[pc]? = some (.call label)) (linked : labels label = some callee)
    (entry : rows[callee]? = some (.enter words)) (summary : entries callee = some info)
    (owned : owner pc = some active) (before : certificate.holds pc caller)
    (framesChecked : CheckedGuardedFrames rows labels owner certificate active frames)
    (fr : Rv64.Sem.Frame) (frameOk : fr.Ok) (negFlips : Rv64.Sem.FNegFlips)
    (trace : Rv64LocalTrace rows labels fr (callee + 1)
      (enterFrame scratch (callInput scratch caller)) returnPc returned)
    (ret : rows[returnPc]? = some .ret)
    (state : Rv64.Sem.St) (base stack : Int) (fallback : Nat → Int)
    (atCall : state.pc = rowOffset rv64Bytes rows pc)
    (baseAligned : base % 2 = 0)
    (targetWord : Rv64.Sem.Word (base + rowOffset rv64Bytes rows callee))
    (linkWord : Rv64.Sem.Word (base + rowOffset rv64Bytes rows (pc + 1)))
    (reachable : let hi := Rv64.hiOf (rowOffset rv64Bytes rows callee - state.pc);
      -2 ^ 19 ≤ hi ∧ hi < 2 ^ 19)
    (stackRegister : Rv64.Sem.rx state Rv64.sp = stack)
    (stackWord : stack < W) (stackAligned : stack % 8 = 0)
    (frameWords : fr.words = words) (frameLayout : fr.sp + 8 * fr.words + 16 = stack)
    (registerWords : ∀ r, Rv64.Sem.Word (state.x r))
    (memoryWords : ∀ address, Rv64.Sem.Word (state.mem address))
    (localWords : ∀ n, fr.Valid (.slot n) →
      state.mem (fr.addr (.slot n)) = enc (scratch (.slot n)))
    (outgoingWords : ∀ n, fr.Valid (.out n) →
      state.mem (fr.addr (.out n)) = enc (scratch (.out n)))
    (callerFrame : Rv64.Sem.Frame) (callerFrameOk : callerFrame.Ok)
    (callerSp : callerFrame.sp = stack)
    (callerFp : Rv64.Sem.rx state Rv64.s0 = callerFrame.sp + 8 * callerFrame.words)
    (sharedArgs : fr.inWords = callerFrame.out)
    (sharedHeap : fr.heapWords = callerFrame.heapWords)
    (callerMemory : ∀ loc, callerFrame.Valid loc →
      state.mem (callerFrame.addr loc) = enc (caller loc)) :
    let saved : List (Vesper.CodegenControlFlow.Calls.Frame Store) := ⟨pc + 1, caller⟩ :: frames
    let input := callInput scratch caller
    sourceFrameStep (program rows labels) pc scratch caller frames = (.next callee input, saved) ∧
    sourceFrameStep (program rows labels) callee scratch input saved =
      (.next (callee + 1) (enterFrame scratch input), saved) ∧
    ∃ resumed final,
      sourceFrameStep (program rows labels) returnPc scratch returned saved = (.next (pc + 1) resumed, frames) ∧
      certificate.holds (pc + 1) resumed ∧
      Rv64.Sem.Steps base (rv64Text rows labels fallback) state final ∧
      final.pc = rowOffset rv64Bytes rows (pc + 1) ∧
      Rv64.Sem.rx final Rv64.sp = Rv64.Sem.rx state Rv64.sp ∧
      Rv64.Sem.rx final Rv64.s0 = Rv64.Sem.rx state Rv64.s0 ∧
      Rv64.Sem.rx final Rv64.ra = base + rowOffset rv64Bytes rows (pc + 1) ∧
      owner (pc + 1) = some active ∧
      Rv64.Sem.ActiveFramePreserved callerFrame state final ∧
      ∃ memory, Rel resumed memory ∧ Rv64.Sem.Corr callerFrame false memory final := by
  exact checked_guarded_rv64_call_execution_return_in_text valid call linked entry summary owned before
    framesChecked fr frameOk ret state base stack fallback atCall baseAligned targetWord linkWord
    reachable stackRegister stackWord stackAligned frameWords frameLayout registerWords memoryWords
    localWords outgoingWords callerFrame callerFrameOk callerSp callerFp sharedArgs sharedHeap
    callerMemory (Rv64BodyExecution.localTrace valid trace frameOk negFlips)

/-- A certified call and return form one step of the active caller body.
The callee proof may itself use completed calls. Its result for the caller
must agree for every initial choice of the callee's private scratch words. -/
private theorem rv64_body_call_in_layout
    (valid : validateGuardedFrameProgram rows labels entries owner post certificate = true)
    (lookup : rows[pc]? = some (.call label)) (linked : labels label = some callee)
    (entry : rows[callee]? = some (.enter words)) (summary : entries callee = some info)
    (ret : rows[returnPc]? = some .ret)
    (fr calleeFrame : Rv64.Sem.Frame) (frameOk : fr.Ok) (calleeOk : calleeFrame.Ok)
    (frameWords : calleeFrame.words = words)
    (layout : calleeFrame.sp + 8 * calleeFrame.words + 16 = fr.sp)
    (sharedArgs : calleeFrame.inWords = fr.out) (sharedHeap : calleeFrame.heapWords = fr.heapWords)
    (baseAligned : base % 2 = 0)
    (targetWord : Rv64.Sem.Word (base + rowOffset rv64Bytes rows callee))
    (linkWord : Rv64.Sem.Word (base + rowOffset rv64Bytes rows (pc + 1)))
    (reachable : let hi := Rv64.hiOf (rowOffset rv64Bytes rows callee - rowOffset rv64Bytes rows pc);
      -2 ^ 19 ≤ hi ∧ hi < 2 ^ 19)
    (text : List Rv64.Inst)
    (callLayout : Rv64RowPlaced rows labels fallback text pc (.call label))
    (entryLayout : Rv64RowPlaced rows labels fallback text callee (.enter words))
    (returnLayout : ∃ leading trailing, (4 : Int) * leading.length = rowOffset rv64Bytes rows returnPc ∧
      text = leading ++ rv64ReturnSequence ++ trailing)
    (body : ∀ scratch, ∃ returned,
      Rv64BodyExecutionIn rows labels owner certificate calleeFrame base text callee
        (⟨pc + 1, caller⟩ :: frames) (callee + 1)
        (enterFrame scratch (callInput scratch caller)) returnPc returned ∧
      Vesper.CodegenControlFlow.Calls.returnOutput caller returned = updated) :
    Rv64BodyExecutionIn rows labels owner certificate fr base text active frames pc caller (pc + 1) updated := by
  intro memory state owned before checked related corr atCall
  let scratch : Store := fun loc => state.mem (calleeFrame.addr loc)
  have scratchWords (loc : Loc) : state.mem (calleeFrame.addr loc) = enc (scratch loc) := by
    have range := corr.mwords (calleeFrame.addr loc)
    exact (Int.emod_eq_of_lt range.1 range.2).symm
  obtain ⟨returned, runs, output⟩ := body scratch
  have stackWord : fr.sp < W := by have := frameOk.fits; omega
  obtain ⟨_, _, resumed, final, sourceReturn, facts, executed, atNext, _, _, _, ownerNext,
      preserved, after, agrees, corrNext⟩ :=
    rv64_call_body_return_in_layout valid lookup linked entry summary owned before
      checked calleeFrame calleeOk ret state base fr.sp fallback atCall baseAligned targetWord linkWord
      (by simpa only [atCall] using reachable) corr.sp stackWord frameOk.aligned frameWords layout
      corr.words corr.mwords (fun n _ => scratchWords (.slot n)) (fun n _ => scratchWords (.out n))
      fr frameOk rfl corr.s0 sharedArgs sharedHeap
      (fun loc validLoc => (corr.frame loc validLoc).trans (related loc)) text callLayout entryLayout returnLayout runs
  have resumedEq : updated = resumed := by
    simpa [sourceFrameStep, program, ret, Vesper.CodegenControlFlow.Calls.sourceFrameRow,
      sourceRow, Vesper.CodegenControlFlow.Calls.advanceFrame, resumeSource, output] using sourceReturn
  subst resumed
  exact ⟨ownerNext, facts, after, final, agrees, executed, atNext, corrNext, preserved⟩

/-- Successful finite traces in the row model. A call's body is checked
for each possible initial scratch store and has a common caller result. -/
inductive Rv64BodyTraceWith (rows : List Lir) (labels : Vesper.CodegenControlFlow.Labels)
    (entries : Nat → Option Summary) (base : Int)
    (localTrace : Rv64.Sem.Frame → Nat → Store → Nat → Store → Prop) :
    Rv64.Sem.Frame → Nat → List (Vesper.CodegenControlFlow.Calls.Frame Store) →
      Nat → Store → Nat → Store → Prop where
  | localTrace (trace : localTrace fr pc source stop updated) :
      Rv64BodyTraceWith rows labels entries base localTrace fr active frames pc source stop updated
  | seq (first : Rv64BodyTraceWith rows labels entries base localTrace fr active frames pc source mid middle)
      (second : Rv64BodyTraceWith rows labels entries base localTrace fr active frames mid middle stop updated) :
      Rv64BodyTraceWith rows labels entries base localTrace fr active frames pc source stop updated
  | call {fr calleeFrame : Rv64.Sem.Frame} (lookup : rows[pc]? = some (.call label)) (linked : labels label = some callee)
      (entry : rows[callee]? = some (.enter words)) (summary : entries callee = some info)
      (ret : rows[returnPc]? = some .ret)
      (calleeOk : calleeFrame.Ok) (frameWords : calleeFrame.words = words)
      (layout : calleeFrame.sp + 8 * calleeFrame.words + 16 = fr.sp)
      (sharedArgs : calleeFrame.inWords = fr.out) (sharedHeap : calleeFrame.heapWords = fr.heapWords)
      (targetWord : Rv64.Sem.Word (base + rowOffset rv64Bytes rows callee))
      (linkWord : Rv64.Sem.Word (base + rowOffset rv64Bytes rows (pc + 1)))
      (reachable : let hi := Rv64.hiOf (rowOffset rv64Bytes rows callee - rowOffset rv64Bytes rows pc);
        -2 ^ 19 ≤ hi ∧ hi < 2 ^ 19)
      (returned : Store → Store)
      (body : ∀ scratch, Rv64BodyTraceWith rows labels entries base localTrace calleeFrame callee
        (⟨pc + 1, caller⟩ :: frames) (callee + 1)
        (enterFrame scratch (callInput scratch caller)) returnPc (returned scratch))
      (output : ∀ scratch, Vesper.CodegenControlFlow.Calls.returnOutput caller (returned scratch) = updated) :
      Rv64BodyTraceWith rows labels entries base localTrace fr active frames pc caller (pc + 1) updated

/-- Induction over the trace permits any finite depth of successful calls. -/
private theorem rv64_body_trace_in_layout
    (valid : validateGuardedFrameProgram rows labels entries owner post certificate = true)
    (trace : Rv64BodyTraceWith rows labels entries base localTrace fr active frames pc source stop updated)
    (frameOk : fr.Ok) (baseAligned : base % 2 = 0)
    (localSim : ∀ {fr active frames pc source stop updated},
      localTrace fr pc source stop updated → fr.Ok →
      Rv64BodyExecutionIn rows labels owner certificate fr base text active frames pc source stop updated)
    (callPlaced : ∀ {pc label}, rows[pc]? = some (.call label) →
      Rv64RowPlaced rows labels fallback text pc (.call label))
    (entryPlaced : ∀ {pc words}, rows[pc]? = some (.enter words) →
      Rv64RowPlaced rows labels fallback text pc (.enter words))
    (returnPlaced : ∀ {pc}, rows[pc]? = some .ret →
      ∃ leading trailing, (4 : Int) * leading.length = rowOffset rv64Bytes rows pc ∧
        text = leading ++ rv64ReturnSequence ++ trailing) :
    Rv64BodyExecutionIn rows labels owner certificate fr base text active frames pc source stop updated := by
  induction trace with
  | localTrace trace =>
    exact localSim trace frameOk
  | seq _ _ first second =>
    exact (first frameOk).trans (second frameOk)
  | call lookup linked entry summary ret calleeOk frameWords layout sharedArgs sharedHeap
      targetWord linkWord reachable returned _ output ih =>
    exact rv64_body_call_in_layout valid lookup linked entry summary ret _ _ frameOk calleeOk
      frameWords layout sharedArgs sharedHeap baseAligned targetWord linkWord reachable text
      (callPlaced lookup) (entryPlaced entry) (returnPlaced ret)
      (fun scratch => ⟨returned scratch, ih scratch calleeOk, output scratch⟩)

/-- Successful nested calls with local unscoped control flow. -/
abbrev Rv64BodyTrace (rows : List Lir) (labels : Vesper.CodegenControlFlow.Labels)
    (entries : Nat → Option Summary) (base : Int) :=
  Rv64BodyTraceWith rows labels entries base (Rv64LocalTrace rows labels)

private theorem rv64_row_placed (lookup : rows[pc]? = some row)
    (labels : Vesper.CodegenControlFlow.Labels) (fallback : Nat → Int) :
    Rv64RowPlaced rows labels fallback (rv64Text rows labels fallback) pc row := by
  obtain ⟨size, trailing, layout⟩ := rv64Text_row lookup labels fallback
  exact ⟨_, trailing, size, by rw [Rv64.Sem.code_length]; exact layout⟩

/-- Induction over the trace permits any finite depth of successful calls. -/
theorem Rv64BodyTrace.simulates
    (valid : validateGuardedFrameProgram rows labels entries owner post certificate = true)
    (trace : Rv64BodyTrace rows labels entries base fr active frames pc source stop updated)
    (frameOk : fr.Ok) (negFlips : Rv64.Sem.FNegFlips) (baseAligned : base % 2 = 0) :
    Rv64BodyExecution rows labels owner certificate fr base fallback active frames pc source stop updated := by
  exact rv64_body_trace_in_layout valid trace frameOk baseAligned
    (fun step ok => Rv64BodyExecution.localTrace valid step ok negFlips)
    (fun lookup => rv64_row_placed lookup labels fallback)
    (fun lookup => rv64_row_placed lookup labels fallback)
    (fun ret => rv64_text_return_layout ret labels fallback)

/-- A certified data row that fails transfers to the corresponding RV64
trap address in the laid-out text. The source failure discards its call stack. -/
theorem checked_guarded_rv64_data_abort_in_text
    {failure : Failure}
    (valid : validateGuardedFrameProgram rows labels entries owner post certificate = true)
    (lookup : rows[pc]? = some row) (before : certificate.holds pc source)
    (data : DataRow row) (failed : lirStep row source = .abort failure)
    (handled : failure ≠ .fault)
    (fr : Rv64.Sem.Frame) (base : Int) (fallback : Nat → Int) (frameOk : fr.Ok)
    (negFlips : Rv64.Sem.FNegFlips) (memory : Mach) (state : Rv64.Sem.St)
    (related : Rel source memory) (registers : Rv64.Sem.Corr fr false memory state)
    (fits : ∀ i ∈ select row, Rv64.Sem.Fits fr i) (heap : Rv64.Sem.RowHeap fr row source)
    (atRow : state.pc = rowOffset rv64Bytes rows pc) :
    sourceFrameStep (program rows labels) pc scratch source frames = (.abort failure, []) ∧
    ∃ final, Rv64.Sem.Steps base (rv64Text rows labels fallback) state final ∧
      final.pc = rv64TextAddress rows labels fallback (Rv64.trapLabel failure) := by
  have checked := guarded_frame_lookup valid lookup
  have operands := (guarded_frame_node_operands checked.2 before).1
  have typed : Typed row source := by
    cases row <;> first | exact operands | contradiction
  have step : sourceRow labels pc row source = .abort failure := by
    rw [Vesper.CodegenFlowValidation.data_source_row labels pc row source data, failed]
    rfl
  have unframed : Vesper.CodegenControlFlow.Calls.sourceFrameRow labels pc row scratch source frames =
      Vesper.CodegenControlFlow.Calls.advanceFrame resumeSource frames (sourceRow labels pc row source) := by
    cases row <;> first | rfl | contradiction
  have sourceFailure : sourceFrameStep (program rows labels) pc scratch source frames = (.abort failure, []) := by
    simp [sourceFrameStep, program, lookup, unframed, step, Vesper.CodegenControlFlow.Calls.advanceFrame]
  obtain ⟨size, tail, layout⟩ := rv64Text_row lookup labels fallback
  let head := rv64RowItems (rows.take pc)
  let addresses := rv64TextAddress rows labels fallback
  let localLab := Rv64.Sem.shiftLab addresses head.length
  let leading := Rv64.Sem.code addresses head
  have headSize : (4 : Int) * head.length = state.pc := by
    simpa only [Rv64.Sem.code_length, head, addresses, atRow] using size
  have baseSize : base + state.pc = base + 4 * leading.length := by
    rw [Rv64.Sem.code_length, headSize]
  obtain ⟨abstract, execution⟩ := Rv64.Sem.row_sim row source memory (Rv64.Sem.setPc state 0)
    fr (base + state.pc) localLab frameOk negFlips related data typed fits heap (registers.setPc _) rfl
  have abort : run (select row) memory = .abort failure := by
    rw [failed] at abstract
    cases done : run (select row) memory with
    | ok _ => rw [done] at abstract; exact abstract.elim
    | abort f =>
      rw [done] at abstract
      exact congrArg Res.abort (show failure = f from abstract).symm
  rw [abort] at execution
  obtain ⟨localFinal, executed, destination⟩ := execution handled
  rw [baseSize] at executed
  have relocated := executed.shift leading
  have start : Rv64.Sem.setPc (Rv64.Sem.setPc state 0) (0 + 4 * leading.length) = state := by
    rw [Rv64.Sem.setPc_setPc, Int.zero_add, Rv64.Sem.code_length, headSize, Rv64.Sem.setPc_self]
  rw [Rv64.Sem.setPc_pc, start] at relocated
  refine ⟨sourceFailure, Rv64.Sem.setPc localFinal (localFinal.pc + 4 * leading.length), ?_, ?_⟩
  · rw [layout]
    exact relocated.append tail
  · simp only [Rv64.Sem.setPc_pc, destination, localLab, Rv64.Sem.shiftLab,
      leading, Rv64.Sem.code_length, head, addresses]
    omega

/-- After any successful body prefix, including nested calls, a certified
failing data row transfers to the matching trap address. -/
theorem checked_guarded_rv64_trace_then_abort
    {failure : Failure}
    (valid : validateGuardedFrameProgram rows labels entries owner post certificate = true)
    (trace : Rv64BodyTrace rows labels entries base fr active frames pc source stop updated)
    (frameOk : fr.Ok) (negFlips : Rv64.Sem.FNegFlips) (baseAligned : base % 2 = 0)
    (owned : owner pc = some active) (before : certificate.holds pc source)
    (stack : CheckedGuardedFrames rows labels owner certificate active frames)
    (related : Rel source memory) (registers : Rv64.Sem.Corr fr false memory state)
    (atRow : state.pc = rowOffset rv64Bytes rows pc)
    (lookup : rows[stop]? = some row) (data : DataRow row)
    (failed : lirStep row updated = .abort failure) (handled : failure ≠ .fault)
    (fits : ∀ i ∈ select row, Rv64.Sem.Fits fr i) (heap : Rv64.Sem.RowHeap fr row updated) :
    sourceFrameStep (program rows labels) stop scratch updated frames = (.abort failure, []) ∧
    ∃ final, Rv64.Sem.Steps base (rv64Text rows labels fallback) state final ∧
      final.pc = rv64TextAddress rows labels fallback (Rv64.trapLabel failure) := by
  obtain ⟨_, facts, after, failing, agrees, ranPrefix, atFailure, corr, _⟩ :=
    trace.simulates valid frameOk negFlips baseAligned  memory state owned before stack related registers atRow
  obtain ⟨sourceFailure, final, ranFailure, destination⟩ :=
    checked_guarded_rv64_data_abort_in_text valid lookup facts data failed handled fr base fallback
      frameOk negFlips after failing agrees corr fits heap atFailure (scratch := scratch) (frames := frames)
  exact ⟨sourceFailure, final, ranPrefix.trans ranFailure, destination⟩

open Vesper.CodegenFailScope (scopeAt Scope caught_frame_keeps_continuations)

def rv64ScopedAddress (scope : Scope) (row : Lir) (addresses : Nat → Int)
    (label : Nat) : Int :=
  match row with
  | .arith .. | .neg .. | .trap _ =>
    if label = Rv64.trapLabel .overflow then addresses ((scope.target .overflow).getD label)
    else if label = Rv64.trapLabel .divZero then addresses ((scope.target .divZero).getD label)
    else addresses label
  | _ => addresses label

private def rv64ScopedRowCode (rows : List Lir) (labels : Vesper.CodegenControlFlow.Labels)
    (fallback : Nat → Int) (row : Lir) (pc : Nat) : List Rv64.Inst :=
  let addresses := rv64ScopedAddress (scopeAt (fun index => rows[index]?) pc)
    row (rv64TextAddress rows labels fallback)
  Rv64.Sem.code (fun label => addresses label - rowOffset rv64Bytes rows pc)
    ((select row).flatMap Rv64.emit)

/-- Resolve trap labels using the lexical scope in effect at each row.
Each row retains the same instruction count as in the unscoped text. -/
def rv64ScopedText (rows : List Lir) (labels : Vesper.CodegenControlFlow.Labels)
    (fallback : Nat → Int) : List Rv64.Inst :=
  rows.zipIdx.flatMap fun (row, pc) => rv64ScopedRowCode rows labels fallback row pc

private theorem rv64ScopedText_row (lookup : rows[pc]? = some row)
    (labels : Vesper.CodegenControlFlow.Labels) (fallback : Nat → Int) :
    ∃ leading trailing, (4 : Int) * leading.length = rowOffset rv64Bytes rows pc ∧
      rv64ScopedText rows labels fallback =
        leading ++ rv64ScopedRowCode rows labels fallback row pc ++ trailing := by
  obtain ⟨bound, identified⟩ := List.getElem?_eq_some_iff.mp lookup
  let emitRow := fun (pair : Lir × Nat) => rv64ScopedRowCode rows labels fallback pair.1 pair.2
  let leading := (rows.take pc).zipIdx.flatMap emitRow
  let trailing := ((rows.drop (pc + 1)).zipIdx (pc + 1)).flatMap emitRow
  have length (segment : List Lir) (start : Nat) :
      ((segment.zipIdx start).flatMap emitRow).length = (rv64RowItems segment).length := by
    induction segment generalizing start with
    | nil => rfl
    | cons row rest ih =>
      have rowLength : (emitRow (row, start)).length = ((select row).flatMap Rv64.emit).length := by
        simp only [emitRow, rv64ScopedRowCode, Rv64.Sem.code_length]
      rw [List.zipIdx_cons, List.flatMap_cons, List.length_append, rowLength, ih]
      simp only [rv64RowItems, List.flatMap_cons, List.length_append]
  have takeLength : (rows.take pc).length = pc := by
    rw [List.length_take, Nat.min_eq_left (by omega)]
  have splitRows : rows = rows.take pc ++ row :: rows.drop (pc + 1) := by
    calc
      rows = rows.take pc ++ rows.drop pc := (List.take_append_drop ..).symm
      _ = _ := by rw [List.drop_eq_getElem_cons bound, identified]
  refine ⟨leading, trailing, ?_, ?_⟩
  · rw [show leading.length = (rv64RowItems (rows.take pc)).length from length _ 0, rv64RowItems_length]
    have nested : (rows.take pc).take pc = rows.take pc := List.take_of_length_le (by omega)
    simp [rowOffset, takeLength, nested]
  · change rows.zipIdx.flatMap emitRow = _
    calc
      _ = (rows.take pc ++ row :: rows.drop (pc + 1)).zipIdx.flatMap emitRow :=
        congrArg (fun segment => segment.zipIdx.flatMap emitRow) splitRows
      _ = _ := by
        rw [List.zipIdx_append, takeLength, Nat.zero_add, List.zipIdx_cons, List.flatMap_append,
          List.flatMap_cons, List.append_assoc]

/-- Check the resolved instruction stream, including the displacement
fields for normal branches, calls, and lexical trap jumps. -/
def checkRv64ScopedText (rows : List Lir) (labels : Vesper.CodegenControlFlow.Labels)
    (fallback : Nat → Int) : Bool :=
  (rv64ScopedText rows labels fallback).all fun instruction => decide instruction.Wf

theorem checked_rv64_scoped_instruction
    (checked : checkRv64ScopedText rows labels fallback = true)
    (member : instruction ∈ rv64ScopedText rows labels fallback) : instruction.Wf := by
  exact of_decide_eq_true (List.all_eq_true.mp checked _ member)

private theorem checked_rv64_scoped_row_instruction
    (checked : checkRv64ScopedText rows labels fallback = true)
    (lookup : rows[pc]? = some row)
    (member : instruction ∈ rv64ScopedRowCode rows labels fallback row pc) : instruction.Wf := by
  obtain ⟨leading, trailing, _, layout⟩ := rv64ScopedText_row lookup labels fallback
  apply checked_rv64_scoped_instruction checked
  rw [layout]
  simp only [List.mem_append]
  exact Or.inl (Or.inr member)

theorem checked_rv64_scoped_jump_reachable
    (checked : checkRv64ScopedText rows labels fallback = true)
    (lookup : rows[pc]? = some (.jump label)) (linked : labels label = some target) :
    let offset := rowOffset rv64Bytes rows target - rowOffset rv64Bytes rows pc;
    -2 ^ 20 ≤ offset ∧ offset < 2 ^ 20 ∧ offset % 2 = 0 := by
  let offset := rowOffset rv64Bytes rows target - rowOffset rv64Bytes rows pc
  have code : rv64ScopedRowCode rows labels fallback (.jump label) pc = [.jal Rv64.zero offset] := by
    change [Rv64.Inst.jal Rv64.zero (_ - 4 * (0 : Nat))] = _
    simp [rv64ScopedAddress, rv64TextAddress, linked, offset]
  have formed : (Rv64.Inst.jal Rv64.zero offset).Wf :=
    checked_rv64_scoped_row_instruction checked lookup (by rw [code]; simp)
  exact formed.2

theorem checked_rv64_scoped_branch_reachable
    (checked : checkRv64ScopedText rows labels fallback = true)
    (lookup : rows[pc]? = some (.branchZero condition label)) (linked : labels label = some target) :
    let offset := rowOffset rv64Bytes rows target -
      (rowOffset rv64Bytes rows pc + rv64Bytes (.ld .r0 (.slot condition)) + 4);
    -2 ^ 20 ≤ offset ∧ offset < 2 ^ 20 ∧ offset % 2 = 0 := by
  let load := M.ld .r0 (.slot condition)
  let offset := rowOffset rv64Bytes rows target - (rowOffset rv64Bytes rows pc + rv64Bytes load + 4)
  let lab := fun label => rv64TextAddress rows labels fallback label - rowOffset rv64Bytes rows pc
  have rowItems : (select (.branchZero condition label)).flatMap Rv64.emit =
      Rv64.emit load ++ [.ins (.branch .bne Rv64.a0 Rv64.zero 8), .jump Rv64.zero label] := rfl
  have formed : (Rv64.Inst.jal Rv64.zero offset).Wf := by
    apply checked_rv64_scoped_row_instruction checked lookup
    change _ ∈ Rv64.Sem.code lab _
    rw [rowItems, Rv64.Sem.code_append]
    apply List.mem_append_right
    change Rv64.Inst.jal Rv64.zero offset ∈ [_, Rv64.Inst.jal Rv64.zero
      (rv64TextAddress rows labels fallback label - rowOffset rv64Bytes rows pc -
        4 * (Rv64.emit load).length - 4 * (1 : Nat))]
    have targetAddress : rv64TextAddress rows labels fallback label = rowOffset rv64Bytes rows target := by
      simp [rv64TextAddress, linked]
    have displacement : rv64TextAddress rows labels fallback label - rowOffset rv64Bytes rows pc -
        4 * (Rv64.emit load).length - 4 * (1 : Nat) = offset := by
      rw [targetAddress]
      simp only [offset, rv64Bytes, Int.natCast_mul, Int.cast_ofNat_Int]
      omega
    rw [displacement]
    simp
  exact formed.2

theorem checked_rv64_scoped_call_reachable
    (checked : checkRv64ScopedText rows labels fallback = true)
    (lookup : rows[pc]? = some (.call label)) (linked : labels label = some target) :
    let hi := Rv64.hiOf (rowOffset rv64Bytes rows target - rowOffset rv64Bytes rows pc);
    -2 ^ 19 ≤ hi ∧ hi < 2 ^ 19 := by
  let hi := Rv64.hiOf (rowOffset rv64Bytes rows target - rowOffset rv64Bytes rows pc)
  have formed : (Rv64.Inst.auipc Rv64.ra hi).Wf := by
    apply checked_rv64_scoped_row_instruction checked lookup
    change Rv64.Inst.auipc Rv64.ra hi ∈ [Rv64.Inst.auipc Rv64.ra (Rv64.hiOf
      (rv64TextAddress rows labels fallback label - rowOffset rv64Bytes rows pc - 4 * (0 : Nat))), _]
    simp [hi, rv64TextAddress, linked]
  exact formed.2

private theorem rv64_stores_never_abort {failure : Failure} (is : List M) (m : Mach)
    (stores : is.all Vesper.CodegenFailScope.isSt = true) :
    run is m ≠ .abort failure := by
  induction is generalizing m with
  | nil => simp [run]
  | cons i rest ih =>
    simp only [List.all_cons, Bool.and_eq_true] at stores
    obtain ⟨head, tail⟩ := stores
    cases i <;> simp only [Vesper.CodegenFailScope.isSt] at head
    all_goals try contradiction
    all_goals (simp only [run, Mach.step, Res.bind_ok]; exact ih _ tail)

private theorem rv64_run_abort_keeps_memory {failure : Failure} (fr : Rv64.Sem.Frame)
    (frameOk : fr.Ok) (negFlips : Rv64.Sem.FNegFlips)
    (is : List M) (base : Int) (lab : Nat → Int) (k : Bool) (m : Mach) (state : Rv64.Sem.St)
    (fits : ∀ i ∈ is, Rv64.Sem.DataM i ∧ Rv64.Sem.Fits fr i)
    (r2 : Rv64.Sem.R2Ok k is) (heap : Rv64.Sem.HeapOk fr is m)
    (corr : Rv64.Sem.Corr fr k m state) (start : state.pc = 0)
    (storesLast : Vesper.CodegenFailScope.storesLast is = true)
    (failed : run is m = .abort failure) (supported : failure ≠ .fault) :
    Rv64.Sem.Lands base (Rv64.Sem.code lab (is.flatMap Rv64.emit)) state fun final =>
      final.pc = lab (Rv64.trapLabel failure) ∧
      Rv64.Sem.rx final Rv64.sp = Rv64.Sem.rx state Rv64.sp ∧
      Rv64.Sem.rx final Rv64.s0 = Rv64.Sem.rx state Rv64.s0 ∧ final.mem = state.mem := by
  induction is generalizing base lab k m state with
  | nil => simp [run] at failed
  | cons i rest ih =>
    change (if Vesper.CodegenFailScope.isSt i then rest.all Vesper.CodegenFailScope.isSt
      else Vesper.CodegenFailScope.storesLast rest) = true at storesLast
    have notStore : Vesper.CodegenFailScope.isSt i = false := by
      cases store : Vesper.CodegenFailScope.isSt i with
      | false => rfl
      | true =>
        have allStores : (i :: rest).all Vesper.CodegenFailScope.isSt = true := by
          simpa [store] using storesLast
        exact (rv64_stores_never_abort _ m allStores failed).elim
    have noFrameStore (l : Loc) (r : Reg) : i ≠ .st l r := by
      intro eq
      simp [eq, Vesper.CodegenFailScope.isSt] at notStore
    have noHeapStore (off : Nat) : i ≠ .sth off := by
      intro eq
      simp [eq, Vesper.CodegenFailScope.isSt] at notStore
    have current := fits i (List.mem_cons_self ..)
    have single := Rv64.Sem.emit_sim fr base lab k m state corr start i frameOk negFlips
      current.1 current.2 heap.1 r2.1
    cases step : Mach.step i m with
    | abort f =>
      have same : f = failure := by simpa [run, step, Res.bind] using failed
      subst f
      rw [step] at single
      obtain ⟨final, ran, pc⟩ := single supported
      refine ⟨final, ?_, pc, Rv64.Sem.nonstore_steps_preserve_memory i current.1
        noFrameStore noHeapStore ran⟩
      rw [List.flatMap_cons, Rv64.Sem.code_append]
      exact ran.append _
    | ok middle =>
      rw [step] at single
      obtain ⟨next, ran, pc, nextCorr⟩ := single
      rw [Rv64.Sem.code_length] at pc
      have firstPreserved := Rv64.Sem.nonstore_steps_preserve_memory i current.1 noFrameStore noHeapStore ran
      have restFailed : run rest middle = .abort failure := by simpa [run, step, Res.bind] using failed
      have restFits : ∀ j ∈ rest, Rv64.Sem.DataM j ∧ Rv64.Sem.Fits fr j :=
        fun j hj => fits j (List.mem_cons_of_mem i hj)
      obtain ⟨final, restRan, trapPc, sp, fp, mem⟩ :=
        ih (base + 4 * (Rv64.emit i).length) (Rv64.Sem.shiftLab lab (Rv64.emit i).length)
          (Rv64.Sem.flag i k) middle (Rv64.Sem.setPc next 0) restFits r2.2 (heap.2 middle step)
          (nextCorr.setPc 0) rfl
          (by simpa [notStore] using storesLast) restFailed
      refine ⟨_, Rv64.Sem.steps_seq ran pc restRan, ?_, sp.trans firstPreserved.1, fp.trans firstPreserved.2.1,
        mem.trans firstPreserved.2.2⟩
      simp only [Rv64.Sem.setPc_pc, trapPc, Rv64.Sem.shiftLab]
      omega

private theorem rv64_jal_in_layout
    (state : Rv64.Sem.St) (base destination : Int) (text leading trailing : List Rv64.Inst)
    (atRow : state.pc = 4 * leading.length)
    (registers : Rv64.Sem.Corr fr false memory state)
    (layout : text = leading ++ [.jal Rv64.zero (destination - state.pc)] ++ trailing) :
    let instruction := Rv64.Inst.jal Rv64.zero (destination - state.pc)
    Rv64.Sem.fetch text state.pc = some instruction ∧
    ∃ final, Rv64.Sem.Steps base text state final ∧
      final.pc = destination ∧ Rv64.Sem.Corr fr false memory final ∧
      Rv64.Sem.FramePreserved fr state final := by
  let offset := destination - state.pc
  let instruction := Rv64.Inst.jal Rv64.zero offset
  rw [List.append_assoc] at layout
  have fetched : Rv64.Sem.fetch text state.pc = some instruction :=
    rv64_fetch_span layout (by simpa using atRow) (k := 0) rfl
  let final := Rv64.Sem.setPc (Rv64.Sem.wx state Rv64.zero (base + state.pc + 4))
    destination
  have ran : Rv64.Sem.exec base instruction state = some final := by
    simp [Rv64.Sem.exec, instruction, offset, final]
  have execution : Rv64.Sem.Steps base text state final :=
    .step _ _ _ instruction fetched ran (.refl _)
  have rx (reg : Nat) : Rv64.Sem.rx final reg = Rv64.Sem.rx state reg := by
    by_cases zero : reg = 0 <;>
      simp [final, Rv64.Sem.rx, Rv64.Sem.wx, Rv64.Sem.setPc, Rv64.zero, zero]
  have ⟨words, memWords⟩ := execution.preserves_words registers.words registers.mwords
  have corr : Rv64.Sem.Corr fr false memory final :=
    ⟨words, memWords, (rx _).trans registers.sp, (rx _).trans registers.s0, registers.frame,
      (rx _).trans registers.r0, (rx _).trans registers.r1, by simp⟩
  exact ⟨fetched, final, execution, rfl, corr, ⟨⟨rx _, rx _, rfl, rfl⟩, fun _ _ => rfl⟩⟩

private theorem rv64_scoped_jal
    (lookup : rows[pc]? = some row) (state : Rv64.Sem.St) (base : Int) (fallback : Nat → Int)
    (atRow : state.pc = rowOffset rv64Bytes rows pc)
    (registers : Rv64.Sem.Corr fr false memory state)
    (rowCode : rv64ScopedRowCode rows labels fallback row pc =
      [.jal Rv64.zero (rowOffset rv64Bytes rows target - rowOffset rv64Bytes rows pc)]) :
    let instruction := Rv64.Inst.jal Rv64.zero (rowOffset rv64Bytes rows target - rowOffset rv64Bytes rows pc)
    Rv64.Sem.fetch (rv64ScopedText rows labels fallback) state.pc = some instruction ∧
    ∃ final, Rv64.Sem.Steps base (rv64ScopedText rows labels fallback) state final ∧
      final.pc = rowOffset rv64Bytes rows target ∧ Rv64.Sem.Corr fr false memory final ∧
      Rv64.Sem.FramePreserved fr state final := by
  obtain ⟨leading, trailing, size, layout⟩ := rv64ScopedText_row lookup labels fallback
  rw [rowCode] at layout
  rw [← atRow] at layout
  simpa only [atRow] using
    rv64_jal_in_layout state base (rowOffset rv64Bytes rows target) _ leading trailing
      (atRow.trans size.symm) registers layout

/-- An explicit caught overflow or division-by-zero trap fetches its
decoded jump from the scoped RV64 text and resumes the same frame. -/
theorem checked_scoped_rv64_explicit_trap_in_text
    {failure : Failure}
    (valid : Vesper.CodegenFailScope.ScopedVariants.validateFrames rows labels entries owner post certificate = true)
    (lookup : rows[pc]? = some (.trap failure))
    (caught : (scopeAt (fun index => rows[index]?) pc).target failure = some label)
    (linked : labels label = some target)
    (owned : owner pc = some active) (before : certificate.holds pc source)
    (state : Rv64.Sem.St) (base : Int) (fallback : Nat → Int)
    (atTrap : state.pc = rowOffset rv64Bytes rows pc)
    (reachable : let offset := rowOffset rv64Bytes rows target - rowOffset rv64Bytes rows pc;
      -2 ^ 20 ≤ offset ∧ offset < 2 ^ 20 ∧ offset % 2 = 0)
    (registers : Rv64.Sem.Corr fr false memory state) :
    let offset := rowOffset rv64Bytes rows target - rowOffset rv64Bytes rows pc
    let instruction := Rv64.Inst.jal Rv64.zero offset
    Vesper.CodegenFailScope.ScopedCertificates.sourceFrameStepC
      (program rows labels) pc scratch source frames = (.next target source, frames) ∧
    target < rows.length ∧ owner target = some active ∧ certificate.holds target source ∧
    Rv64.Sem.fetch (rv64ScopedText rows labels fallback) state.pc = some instruction ∧
    Rv64.decode (Rv64.encode instruction) = some instruction ∧
    ∃ final, Rv64.Sem.Steps base (rv64ScopedText rows labels fallback) state final ∧
      final.pc = rowOffset rv64Bytes rows target ∧
      Rv64.Sem.Corr fr false memory final ∧ Rv64.Sem.FramePreserved fr state final := by
  have supported : Vesper.CodegenControlFlow.Supported (.trap failure) := by
    cases failure <;> simp_all [Vesper.CodegenControlFlow.Supported, Scope.target]
  have failed : sourceRow labels pc (.trap failure) source = .abort failure := rfl
  have caughtStep := caught_frame_keeps_continuations (scratch := scratch) (frames := frames)
    supported failed caught linked
  have sourceStep : Vesper.CodegenFailScope.ScopedCertificates.sourceFrameStepC
      (program rows labels) pc scratch source frames = (.next target source, frames) := by
    simpa only [Vesper.CodegenFailScope.ScopedCertificates.sourceFrameStepC, program, lookup] using caughtStep
  obtain ⟨bound, handlerOwner, facts⟩ :=
    Vesper.CodegenFailScope.ScopedVariants.checked_scoped_guarded_handler valid lookup owned before
      failed caught linked
  let offset := rowOffset rv64Bytes rows target - rowOffset rv64Bytes rows pc
  let instruction := Rv64.Inst.jal Rv64.zero offset
  have resolved : rv64TextAddress rows labels fallback label = rowOffset rv64Bytes rows target := by
    simp [rv64TextAddress, linked]
  have rowCode : rv64ScopedRowCode rows labels fallback (.trap failure) pc = [instruction] := by
    cases failure <;> try contradiction
    all_goals
      change [Rv64.Inst.jal Rv64.zero (_ - 4 * (0 : Nat))] = _
      simp only [rv64ScopedAddress, Rv64.trapLabel, reduceIte, Nat.reduceEqDiff, caught,
        Option.getD_some, resolved, instruction, offset, Int.natCast_zero, Int.mul_zero, Int.sub_zero]
  obtain ⟨fetched, final, execution, nextPc, corr, preserved⟩ :=
    rv64_scoped_jal lookup state base fallback atTrap registers rowCode
  exact ⟨sourceStep, bound, handlerOwner, facts, fetched,
    (Rv64.decode_encode instruction ⟨by decide, reachable⟩).2, final, execution, nextPc, corr, preserved⟩

private theorem rv64_scoped_caught_row
    {failure : Failure}
    (valid : Vesper.CodegenFailScope.ScopedVariants.validateFrames rows labels entries owner post certificate = true)
    (lookup : rows[pc]? = some row) (data : DataRow row) (failed : lirStep row source = .abort failure)
    (caught : (scopeAt (fun index => rows[index]?) pc).target failure = some label)
    (linked : labels label = some target)
    (owned : owner pc = some active) (before : certificate.holds pc source)
    (related : Rel source memory) :
    Vesper.CodegenFailScope.ScopedCertificates.sourceFrameStepC
      (program rows labels) pc scratch source frames = (.next target source, frames) ∧
    target < rows.length ∧ owner target = some active ∧ certificate.holds target source ∧
    run (select row) memory = .abort failure ∧ failure ≠ .fault ∧
    (∀ addresses, rv64ScopedAddress (scopeAt (fun index => rows[index]?) pc) row addresses
      (Rv64.trapLabel failure) = addresses label) := by
  have sourceFailure : sourceRow labels pc row source = .abort failure := by
    rw [Vesper.CodegenFlowValidation.data_source_row labels pc row source data, failed]
    rfl
  have kind : failure = .overflow ∨ failure = .divZero := by
    cases failure <;> simp_all [Scope.target]
  have canCatch := Vesper.CodegenFailScope.ScopedVariants.caught_row_is_catchable sourceFailure caught
  have supported : failure ≠ .fault := by rcases kind with rfl | rfl <;> decide
  have supportedRow : Vesper.CodegenControlFlow.Supported row := by
    cases row <;> try (first | trivial | contradiction)
    rename_i reason
    cases reason <;> simp_all [Vesper.CodegenFailScope.ScopedVariants.catchable,
      Vesper.CodegenControlFlow.Supported]
  have caughtStep := caught_frame_keeps_continuations (scratch := scratch) (frames := frames)
    supportedRow sourceFailure caught linked
  have sourceStep : Vesper.CodegenFailScope.ScopedCertificates.sourceFrameStepC
      (program rows labels) pc scratch source frames = (.next target source, frames) := by
    simpa only [Vesper.CodegenFailScope.ScopedCertificates.sourceFrameStepC, program, lookup] using caughtStep
  obtain ⟨bound, handlerOwner, facts⟩ :=
    Vesper.CodegenFailScope.ScopedVariants.checked_scoped_guarded_handler valid lookup owned before
      sourceFailure caught linked
  have frameValid : validateGuardedFrameProgram rows labels entries owner post certificate = true := by
    simp only [Vesper.CodegenFailScope.ScopedVariants.validateFrames, Bool.and_eq_true] at valid
    exact valid.1
  have checked := guarded_frame_lookup frameValid lookup
  have operands := (guarded_frame_node_operands checked.2 before).1
  have typed : Typed row source := by
    cases row <;> first | exact operands | contradiction
  have abstract := select_simulates row source memory related data typed
  rw [failed] at abstract
  have abort : run (select row) memory = .abort failure := by
    cases done : run (select row) memory with
    | ok _ => rw [done] at abstract; exact abstract.elim
    | abort reason =>
      rw [done] at abstract
      exact congrArg Res.abort (show failure = reason from abstract).symm
  refine ⟨sourceStep, bound, handlerOwner, facts, abort, supported, ?_⟩
  intro addresses
  rcases kind with rfl | rfl <;> cases row <;>
    simp_all [rv64ScopedAddress, Vesper.CodegenFailScope.ScopedVariants.catchable, Rv64.trapLabel]

/-- A checked data row can enter its lexical failure handler.
Its abort happens before any result store, so the same frame and store
satisfy the certificate at the handler. -/
theorem checked_scoped_rv64_data_failure_in_text
    {failure : Failure}
    (valid : Vesper.CodegenFailScope.ScopedVariants.validateFrames rows labels entries owner post certificate = true)
    (lookup : rows[pc]? = some row) (data : DataRow row) (failed : lirStep row source = .abort failure)
    (caught : (scopeAt (fun index => rows[index]?) pc).target failure = some label)
    (linked : labels label = some target)
    (owned : owner pc = some active) (before : certificate.holds pc source)
    (fr : Rv64.Sem.Frame) (frameOk : fr.Ok) (negFlips : Rv64.Sem.FNegFlips)
    (state : Rv64.Sem.St) (base : Int) (fallback : Nat → Int) (memory : Mach)
    (registers : Rv64.Sem.Corr fr false memory state) (related : Rel source memory)
    (fits : ∀ i ∈ select row, Rv64.Sem.Fits fr i) (heap : Rv64.Sem.RowHeap fr row source)
    (atRow : state.pc = rowOffset rv64Bytes rows pc) :
    Vesper.CodegenFailScope.ScopedCertificates.sourceFrameStepC
      (program rows labels) pc scratch source frames = (.next target source, frames) ∧
    target < rows.length ∧ owner target = some active ∧ certificate.holds target source ∧
    ∃ after final, Rel source after ∧
      Rv64.Sem.Steps base (rv64ScopedText rows labels fallback) state final ∧
      final.pc = rowOffset rv64Bytes rows target ∧ Rv64.Sem.Corr fr false after final ∧
      final.mem = state.mem ∧ Rv64.Sem.FramePreserved fr state final := by
  obtain ⟨sourceStep, bound, handlerOwner, facts, abort, supported, handlerAddress⟩ :=
    rv64_scoped_caught_row valid lookup data failed caught linked owned before related
      (scratch := scratch) (frames := frames)
  let addresses := rv64ScopedAddress (scopeAt (fun index => rows[index]?) pc) row
    (rv64TextAddress rows labels fallback)
  let localLab := fun l => addresses l - rowOffset rv64Bytes rows pc
  have resolved : addresses (Rv64.trapLabel failure) = rowOffset rv64Bytes rows target := by
    dsimp only [addresses]
    rw [handlerAddress]
    simp [rv64TextAddress, linked]
  obtain ⟨leading, trailing, size, text⟩ := rv64ScopedText_row lookup labels fallback
  have entryPc : state.pc = 4 * leading.length := atRow.trans size.symm
  obtain ⟨localFinal, ran, trapPc, sp, fp, mem⟩ :=
    rv64_run_abort_keeps_memory fr frameOk negFlips (select row) (base + 4 * leading.length)
      localLab false memory (Rv64.Sem.setPc state 0)
      (fun i hi => ⟨Rv64.Sem.select_data row data i hi, fits i hi⟩) (Rv64.Sem.select_r2 row)
      (Rv64.Sem.select_heapOk fr row source memory related heap) (registers.setPc _) rfl
      (Vesper.CodegenFailScope.select_storesLast row) abort supported
  let final := Rv64.Sem.setPc localFinal (localFinal.pc + 4 * leading.length)
  have start : Rv64.Sem.setPc (Rv64.Sem.setPc state 0) (0 + 4 * leading.length) = state := by
    rw [Rv64.Sem.setPc_setPc, Int.zero_add, ← entryPc, Rv64.Sem.setPc_self]
  have relocated := ran.shift leading
  rw [Rv64.Sem.setPc_pc, start] at relocated
  have execution : Rv64.Sem.Steps base (rv64ScopedText rows labels fallback) state final := by
    rw [text]
    exact relocated.append trailing
  have finalPc : final.pc = rowOffset rv64Bytes rows target := by
    simp only [final, Rv64.Sem.setPc_pc, trapPc, localLab, resolved, size]
    omega
  obtain ⟨words, memoryWords⟩ := execution.preserves_words registers.words registers.mwords
  let after : Mach := ⟨memory.mem, fun r => Rv64.Sem.rx final (Rv64.regX r)⟩
  have frame : Rv64.Sem.Corr fr false after final :=
    ⟨words, memoryWords, sp.trans registers.sp, fp.trans registers.s0,
      fun l validLoc => (congrFun mem _).trans (registers.frame l validLoc),
      rfl, rfl, by simp⟩
  exact ⟨sourceStep, bound, handlerOwner, facts, after, final, related, execution, finalPc, frame, mem,
    ⟨⟨sp, fp, congrFun mem _, congrFun mem _⟩, fun address _ => congrFun mem address⟩⟩

open Vesper.CodegenFailScope.ScopedCertificates (sourceFrameStepC)
open Vesper.CodegenFailScope.ScopedVariants (validateFrames checked_scoped_guarded_frames_preserved)

/-- A scoped far call and either frame allocation path save the certified
caller continuation in the same text that contains the callee's handlers. -/
theorem checked_scoped_rv64_call_enter_in_text
    {words : Nat}
    (valid : validateFrames rows labels entries owner post certificate = true)
    (call : rows[pc]? = some (.call label)) (linked : labels label = some callee)
    (entry : rows[callee]? = some (.enter words))
    (owned : owner pc = some active) (before : certificate.holds pc caller)
    (framesChecked : CheckedGuardedFrames rows labels owner certificate active frames)
    (state : Rv64.Sem.St) (base stack : Int) (fallback : Nat → Int)
    (atCall : state.pc = rowOffset rv64Bytes rows pc)
    (baseAligned : base % 2 = 0)
    (targetWord : Rv64.Sem.Word (base + rowOffset rv64Bytes rows callee))
    (linkWord : Rv64.Sem.Word (base + rowOffset rv64Bytes rows (pc + 1)))
    (reachable : let hi := Rv64.hiOf (rowOffset rv64Bytes rows callee - state.pc);
      -2 ^ 19 ≤ hi ∧ hi < 2 ^ 19)
    (stackRegister : Rv64.Sem.rx state Rv64.sp = stack)
    (stackSpace : 16 + (words : Int) * 8 ≤ stack) (stackWord : stack < W)
    (stackAligned : stack % 8 = 0) :
    let saved : List (Vesper.CodegenControlFlow.Calls.Frame Store) := ⟨pc + 1, caller⟩ :: frames
    let input := callInput scratch caller
    let header := stack - 16
    sourceFrameStepC (program rows labels) pc scratch caller frames = (.next callee input, saved) ∧
    sourceFrameStepC (program rows labels) callee scratch input saved =
      (.next (callee + 1) (enterFrame scratch input), saved) ∧
    owner (callee + 1) = some callee ∧
    certificate.holds (callee + 1) (enterFrame scratch input) ∧
    CheckedGuardedFrames rows labels owner certificate callee saved ∧
    ∃ final, Rv64.Sem.Steps base (rv64ScopedText rows labels fallback) state final ∧
      final.pc = rowOffset rv64Bytes rows (callee + 1) ∧
      Rv64.Sem.rx final Rv64.sp = header - (words : Int) * 8 ∧
      Rv64.Sem.rx final Rv64.s0 = header ∧
      final.mem header = Rv64.Sem.rx state Rv64.s0 ∧
      final.mem (header + 8) = base + rowOffset rv64Bytes rows (pc + 1) ∧
      (∀ address, address ≠ header → address ≠ header + 8 → final.mem address = state.mem address) ∧
      final.f = state.f := by
  have frameValid : validateGuardedFrameProgram rows labels entries owner post certificate = true := by
    simp only [validateFrames, Bool.and_eq_true] at valid
    exact valid.1
  obtain ⟨callLeading, callTrailing, callSize, callText⟩ := rv64ScopedText_row call labels fallback
  obtain ⟨entryLeading, entryTrailing, entrySize, entryText⟩ := rv64ScopedText_row entry labels fallback
  obtain ⟨callStep, entryStep, nextOwner, facts, saved, final, ran, next, sp, fp,
      frameWord, returnWord, outside, floats⟩ :=
    rv64_call_enter_in_layout frameValid call linked entry owned before framesChecked state base stack
      fallback atCall baseAligned targetWord linkWord reachable stackRegister stackSpace stackWord
      (rv64ScopedText rows labels fallback)
      ⟨callLeading, callTrailing, callSize, by simpa only [rv64ScopedRowCode, rv64ScopedAddress, callSize] using callText⟩
      ⟨entryLeading, entryTrailing, entrySize, by simpa only [rv64ScopedRowCode, rv64ScopedAddress, entrySize] using entryText⟩
      stackAligned (scratch := scratch)
  have scopedCall : sourceFrameStepC (program rows labels) pc scratch caller frames =
      (.next callee (callInput scratch caller), ⟨pc + 1, caller⟩ :: frames) := by
    simpa only [sourceFrameStepC, sourceFrameStep, program, call,
      Vesper.CodegenFailScope.sourceScopedFrameRow] using callStep
  have scopedEntry : sourceFrameStepC (program rows labels) callee scratch (callInput scratch caller)
      (⟨pc + 1, caller⟩ :: frames) =
      (.next (callee + 1) (enterFrame scratch (callInput scratch caller)), ⟨pc + 1, caller⟩ :: frames) := by
    simpa only [sourceFrameStepC, sourceFrameStep, program, entry,
      Vesper.CodegenFailScope.sourceScopedFrameRow] using entryStep
  exact ⟨scopedCall, scopedEntry, nextOwner, facts, saved, final, ran, next, sp, fp,
    frameWord, returnWord, outside, floats⟩

private theorem rv64_scoped_data_success
    (valid : validateFrames rows labels entries owner post certificate = true)
    (lookup : rows[pc]? = some row) (data : DataRow row) (success : lirStep row source = .ok updated)
    (owned : owner pc = some active) (before : certificate.holds pc source)
    (stack : CheckedGuardedFrames rows labels owner certificate active frames)
    (fr : Rv64.Sem.Frame) (frameOk : fr.Ok) (negFlips : Rv64.Sem.FNegFlips)
    (state : Rv64.Sem.St) (base : Int) (fallback : Nat → Int) (memory : Mach)
    (registers : Rv64.Sem.Corr fr false memory state) (related : Rel source memory)
    (fits : ∀ i ∈ select row, Rv64.Sem.Fits fr i) (heap : Rv64.Sem.RowHeap fr row source)
    (atRow : state.pc = rowOffset rv64Bytes rows pc) :
    sourceFrameStepC (program rows labels) pc scratch source frames = (.next (pc + 1) updated, frames) ∧
    owner (pc + 1) = some active ∧ certificate.holds (pc + 1) updated ∧
    ∃ after final, Rel updated after ∧
      Rv64.Sem.Steps base (rv64ScopedText rows labels fallback) state final ∧
      final.pc = rowOffset rv64Bytes rows (pc + 1) ∧ Rv64.Sem.Corr fr false after final ∧
      Rv64.Sem.FramePreserved fr state final := by
  have frameValid : validateGuardedFrameProgram rows labels entries owner post certificate = true := by
    simp only [validateFrames, Bool.and_eq_true] at valid
    exact valid.1
  let addresses := rv64ScopedAddress (scopeAt (fun index => rows[index]?) pc) row
    (rv64TextAddress rows labels fallback)
  let lab := fun label => addresses label - rowOffset rv64Bytes rows pc
  obtain ⟨leading, trailing, size, text⟩ := rv64ScopedText_row lookup labels fallback
  obtain ⟨step, ⟨_, ownerNext⟩, after, agrees, localFinal, ran, localPc, corr, preserved⟩ :=
    checked_guarded_rv64_data_keeps_header frameValid lookup before data success fr (base + 4 * leading.length)
      lab frameOk negFlips memory (Rv64.Sem.setPc state 0) related (registers.setPc _) fits heap rfl
  have scopedStep : Vesper.CodegenFailScope.sourceRowC labels (scopeAt (fun index => rows[index]?) pc)
      pc row source = .next (pc + 1) updated := by
    simp [Vesper.CodegenFailScope.sourceRowC, step]
  have shape : Vesper.CodegenFailScope.sourceScopedFrameRow labels
      (scopeAt (fun index => rows[index]?) pc) pc row scratch source frames =
      Vesper.CodegenControlFlow.Calls.advanceFrame resumeSource frames
        (Vesper.CodegenFailScope.sourceRowC labels (scopeAt (fun index => rows[index]?) pc) pc row source) := by
    cases row <;> first | rfl | contradiction
  have sourceStep : sourceFrameStepC (program rows labels) pc scratch source frames =
      (.next (pc + 1) updated, frames) := by
    simp [sourceFrameStepC, program, lookup, shape, scopedStep, Vesper.CodegenControlFlow.Calls.advanceFrame]
  have facts := (checked_scoped_guarded_frames_preserved valid owned before stack sourceStep).2.1
  have start : Rv64.Sem.setPc (Rv64.Sem.setPc state 0) (0 + 4 * leading.length) = state := by
    rw [Rv64.Sem.setPc_setPc, Int.zero_add, size, ← atRow, Rv64.Sem.setPc_self]
  have shifted := ran.shift leading
  rw [Rv64.Sem.setPc_pc, start] at shifted
  let final := Rv64.Sem.setPc localFinal (localFinal.pc + 4 * leading.length)
  have execution : Rv64.Sem.Steps base (rv64ScopedText rows labels fallback) state final := by
    rw [text]
    exact shifted.append trailing
  have finalPc : final.pc = rowOffset rv64Bytes rows (pc + 1) := by
    simp only [final, Rv64.Sem.setPc_pc, size]
    omega
  exact ⟨sourceStep, ownerNext.trans owned, facts, after, final, agrees, execution, finalPc,
    ⟨corr.words, corr.mwords, corr.sp, corr.s0, corr.frame, corr.r0, corr.r1, by simp⟩,
    ⟨preserved.header, preserved.outside⟩⟩

private theorem rv64_scoped_jump
    (valid : validateFrames rows labels entries owner post certificate = true)
    (lookup : rows[pc]? = some (.jump label)) (linked : labels label = some target)
    (owned : owner pc = some active) (before : certificate.holds pc source)
    (stack : CheckedGuardedFrames rows labels owner certificate active frames)
    (state : Rv64.Sem.St) (base : Int) (fallback : Nat → Int)
    (atRow : state.pc = rowOffset rv64Bytes rows pc)
    (reachable : let offset := rowOffset rv64Bytes rows target - rowOffset rv64Bytes rows pc;
      -2 ^ 20 ≤ offset ∧ offset < 2 ^ 20 ∧ offset % 2 = 0)
    (registers : Rv64.Sem.Corr fr false memory state) :
    sourceFrameStepC (program rows labels) pc scratch source frames = (.next target source, frames) ∧
    owner target = some active ∧ certificate.holds target source ∧
    (let instruction := Rv64.Inst.jal Rv64.zero (rowOffset rv64Bytes rows target - rowOffset rv64Bytes rows pc)
     Rv64.decode (Rv64.encode instruction) = some instruction) ∧
    ∃ final, Rv64.Sem.Steps base (rv64ScopedText rows labels fallback) state final ∧
      final.pc = rowOffset rv64Bytes rows target ∧ Rv64.Sem.Corr fr false memory final ∧
      Rv64.Sem.FramePreserved fr state final := by
  have frameValid : validateGuardedFrameProgram rows labels entries owner post certificate = true := by
    simp only [validateFrames, Bool.and_eq_true] at valid
    exact valid.1
  have step : sourceRow labels pc (.jump label) source = .next target source := by
    simp [sourceRow, jump, linked]
  have ownerNext := (local_edge_topology (guarded_frame_lookup frameValid lookup).1 step).2.trans owned
  have sourceStep : sourceFrameStepC (program rows labels) pc scratch source frames =
      (.next target source, frames) := by
    simp [sourceFrameStepC, program, lookup, Vesper.CodegenFailScope.sourceScopedFrameRow,
      Vesper.CodegenFailScope.sourceRowC, step, Vesper.CodegenControlFlow.Calls.advanceFrame]
  have facts := (checked_scoped_guarded_frames_preserved valid owned before stack sourceStep).2.1
  let offset := rowOffset rv64Bytes rows target - rowOffset rv64Bytes rows pc
  let instruction := Rv64.Inst.jal Rv64.zero offset
  have rowCode : rv64ScopedRowCode rows labels fallback (.jump label) pc = [instruction] := by
    change [Rv64.Inst.jal Rv64.zero (_ - 4 * (0 : Nat))] = _
    simp [rv64ScopedAddress, rv64TextAddress, linked, offset, instruction]
  obtain ⟨_, final, execution, nextPc, corr, preserved⟩ :=
    rv64_scoped_jal lookup state base fallback atRow registers rowCode
  exact ⟨sourceStep, ownerNext, facts, (Rv64.decode_encode instruction ⟨by decide, reachable⟩).2,
    final, execution, nextPc, corr, preserved⟩

/-- Both outcomes of a guarded zero branch execute in the scoped text.
The row's normal control labels use the same addresses as the unscoped text. -/
theorem checked_scoped_rv64_branch_in_text
    (valid : validateFrames rows labels entries owner post certificate = true)
    (lookup : rows[pc]? = some (.branchZero condition label)) (linked : labels label = some target)
    (owned : owner pc = some active) (before : certificate.holds pc source)
    (fr : Rv64.Sem.Frame) (frameOk : fr.Ok) (negFlips : Rv64.Sem.FNegFlips)
    (memory : Mach) (state : Rv64.Sem.St) (base : Int) (fallback : Nat → Int)
    (related : Rel source memory) (registers : Rv64.Sem.Corr fr false memory state)
    (atRow : state.pc = rowOffset rv64Bytes rows pc) (slot : fr.Valid (.slot condition))
    (reachable : let offset := rowOffset rv64Bytes rows target -
        (state.pc + rv64Bytes (.ld .r0 (.slot condition)) + 4);
      -2 ^ 20 ≤ offset ∧ offset < 2 ^ 20 ∧ offset % 2 = 0) :
    let next := if source (.slot condition) = 0 then target else pc + 1
    sourceFrameStepC (program rows labels) pc scratch source frames = (.next next source, frames) ∧
    owner next = some active ∧ certificate.holds next source ∧
    ∃ final, Rv64.Sem.Steps base (rv64ScopedText rows labels fallback) state final ∧
      final.pc = rowOffset rv64Bytes rows next ∧
      Rv64.Sem.Corr fr false (setReg memory .r0 (memory.mem (.slot condition))) final ∧
      Rv64.Sem.FramePreserved fr state final := by
  have frameValid : validateGuardedFrameProgram rows labels entries owner post certificate = true := by
    simp only [validateFrames, Bool.and_eq_true] at valid
    exact valid.1
  obtain ⟨leading, trailing, size, layout⟩ := rv64ScopedText_row lookup labels fallback
  obtain ⟨step, _, ownerNext, facts, final, execution, nextPc, corr, preserved⟩ :=
    rv64_branch_in_layout frameValid lookup linked owned before fr frameOk negFlips memory state base
      fallback related registers atRow slot _ leading trailing size
      (by simpa only [rv64ScopedRowCode, rv64ScopedAddress, size] using layout) reachable
  have scopedStep : sourceFrameStepC (program rows labels) pc scratch source frames =
      (.next (if source (.slot condition) = 0 then target else pc + 1) source, frames) := by
    simp [sourceFrameStepC, program, lookup, Vesper.CodegenFailScope.sourceScopedFrameRow,
      Vesper.CodegenFailScope.sourceRowC, step, Vesper.CodegenControlFlow.Calls.advanceFrame]
  exact ⟨scopedStep, ownerNext, facts, final, execution, nextPc, corr, preserved⟩

/-- A scoped trace within one frame may run successful data rows, pass
labels, take branches and jumps, and recover from caught data-row failures. -/
inductive Rv64ScopedTrace (rows : List Lir) (labels : Vesper.CodegenControlFlow.Labels)
    (fr : Rv64.Sem.Frame) : Nat → Store → Nat → Store → Prop where
  | refl : Rv64ScopedTrace rows labels fr pc source pc source
  | data : rows[pc]? = some row → DataRow row → lirStep row source = .ok updated →
      (∀ i ∈ select row, Rv64.Sem.Fits fr i) → Rv64.Sem.RowHeap fr row source →
      Rv64ScopedTrace rows labels fr (pc + 1) updated stop final →
      Rv64ScopedTrace rows labels fr pc source stop final
  | label : rows[pc]? = some (.label l) →
      Rv64ScopedTrace rows labels fr (pc + 1) source stop final →
      Rv64ScopedTrace rows labels fr pc source stop final
  | jump : rows[pc]? = some (.jump label) → labels label = some target →
      (let offset := rowOffset rv64Bytes rows target - rowOffset rv64Bytes rows pc;
        -2 ^ 20 ≤ offset ∧ offset < 2 ^ 20 ∧ offset % 2 = 0) →
      Rv64ScopedTrace rows labels fr target source stop final →
      Rv64ScopedTrace rows labels fr pc source stop final
  | branch : rows[pc]? = some (.branchZero condition label) → labels label = some target →
      fr.Valid (.slot condition) →
      (let offset := rowOffset rv64Bytes rows target -
          (rowOffset rv64Bytes rows pc + rv64Bytes (.ld .r0 (.slot condition)) + 4);
        -2 ^ 20 ≤ offset ∧ offset < 2 ^ 20 ∧ offset % 2 = 0) →
      Rv64ScopedTrace rows labels fr (if source (.slot condition) = 0 then target else pc + 1)
        source stop final →
      Rv64ScopedTrace rows labels fr pc source stop final
  | caught {failure : Failure} :
      rows[pc]? = some row → DataRow row → lirStep row source = .abort failure →
      (scopeAt (fun index => rows[index]?) pc).target failure = some label →
      labels label = some target →
      (∀ i ∈ select row, Rv64.Sem.Fits fr i) → Rv64.Sem.RowHeap fr row source →
      Rv64ScopedTrace rows labels fr target source stop final →
      Rv64ScopedTrace rows labels fr pc source stop final

/-- The source steps witnessed by a scoped native trace keep the same
pending call stack at every row boundary. -/
inductive ScopedFramePath (rows : List Lir) (labels : Vesper.CodegenControlFlow.Labels)
    (scratch : Store) (frames : List (Vesper.CodegenControlFlow.Calls.Frame Store)) :
    Nat → Store → Nat → Store → Prop where
  | refl : ScopedFramePath rows labels scratch frames pc source pc source
  | step : sourceFrameStepC (program rows labels) pc scratch source frames = (.next next updated, frames) →
      ScopedFramePath rows labels scratch frames next updated stop final →
      ScopedFramePath rows labels scratch frames pc source stop final

/-- Simulate a mixed successful and caught trace in the same scoped text.
The handler's certificate reestablishes the invariant for subsequent rows. -/
theorem Rv64ScopedTrace.simulates
    (valid : validateFrames rows labels entries owner post certificate = true)
    (trace : Rv64ScopedTrace rows labels fr pc source stop updated)
    (owned : owner pc = some active) (before : certificate.holds pc source)
    (stack : CheckedGuardedFrames rows labels owner certificate active frames)
    (frameOk : fr.Ok) (negFlips : Rv64.Sem.FNegFlips) (base : Int) (fallback : Nat → Int)
    (memory : Mach) (state : Rv64.Sem.St)
    (related : Rel source memory) (registers : Rv64.Sem.Corr fr false memory state)
    (atRow : state.pc = rowOffset rv64Bytes rows pc) :
    ScopedFramePath rows labels scratch frames pc source stop updated ∧
    owner stop = some active ∧ certificate.holds stop updated ∧
    ∃ after final, Rel updated after ∧
      Rv64.Sem.Steps base (rv64ScopedText rows labels fallback) state final ∧
      final.pc = rowOffset rv64Bytes rows stop ∧ Rv64.Sem.Corr fr false after final ∧
      Rv64.Sem.FramePreserved fr state final := by
  induction trace generalizing memory state with
  | refl =>
    exact ⟨.refl, owned, before, memory, state, related, .refl _, atRow, registers,
      ⟨rfl, rfl, rfl, rfl⟩, fun _ _ => rfl⟩
  | data lookup data success fits heap _ ih =>
    obtain ⟨step, ownerNext, nextFacts, middle, next, agrees, first, nextPc, corr, preserved⟩ :=
      rv64_scoped_data_success valid lookup data success owned before stack fr frameOk negFlips
        state base fallback memory registers related fits heap atRow (scratch := scratch)
    obtain ⟨path, ownerStop, stopFacts, after, final, finalRel, rest, finalPc, finalCorr, finalPreserved⟩ :=
      ih ownerNext nextFacts middle next agrees corr nextPc
    exact ⟨.step step path, ownerStop, stopFacts, after, final, finalRel, first.trans rest, finalPc,
      finalCorr, preserved.trans finalPreserved⟩
  | label lookup _ ih =>
    rename_i labelPc labelSource _ _ label _
    have frameValid : validateGuardedFrameProgram rows labels entries owner post certificate = true := by
      simp only [validateFrames, Bool.and_eq_true] at valid
      exact valid.1
    have unscoped : sourceRow labels labelPc (.label label) labelSource = .next (labelPc + 1) labelSource := rfl
    have ownerNext := (local_edge_topology (guarded_frame_lookup frameValid lookup).1 unscoped).2.trans owned
    have step : sourceFrameStepC (program rows labels) labelPc scratch labelSource frames =
        (.next (labelPc + 1) labelSource, frames) := by
      simp [sourceFrameStepC, program, lookup, Vesper.CodegenFailScope.sourceScopedFrameRow,
        Vesper.CodegenFailScope.sourceRowC, sourceRow, Vesper.CodegenControlFlow.Calls.advanceFrame]
    have facts := (checked_scoped_guarded_frames_preserved valid owned before stack step).2.1
    have nextPc : state.pc = rowOffset rv64Bytes rows (labelPc + 1) := by
      rw [rowOffset_next rv64Bytes lookup, atRow]
      simp [select, rv64Bytes, Rv64.emit]
    obtain ⟨path, rest⟩ := ih ownerNext facts memory state related registers nextPc
    exact ⟨.step step path, rest⟩
  | jump lookup linked reachable _ ih =>
    obtain ⟨step, ownerNext, nextFacts, _, next, first, nextPc, corr, preserved⟩ :=
      rv64_scoped_jump valid lookup linked owned before stack state base fallback atRow reachable registers
        (scratch := scratch)
    obtain ⟨path, ownerStop, stopFacts, after, final, finalRel, rest, finalPc, finalCorr, finalPreserved⟩ :=
      ih ownerNext nextFacts memory next related corr nextPc
    exact ⟨.step step path, ownerStop, stopFacts, after, final, finalRel, first.trans rest, finalPc,
      finalCorr, preserved.trans finalPreserved⟩
  | branch lookup linked slot reachable _ ih =>
    obtain ⟨step, ownerNext, nextFacts, next, first, nextPc, corr, preserved⟩ :=
      checked_scoped_rv64_branch_in_text valid lookup linked owned before fr frameOk negFlips
        memory state base fallback related registers atRow slot (by simpa only [atRow] using reachable)
        (scratch := scratch) (frames := frames)
    have agrees (condition : Nat) : Rel _ (setReg memory .r0 (memory.mem (.slot condition))) := related
    obtain ⟨path, ownerStop, stopFacts, after, final, finalRel, rest, finalPc, finalCorr, finalPreserved⟩ :=
      ih ownerNext nextFacts _ next (agrees _) corr nextPc
    exact ⟨.step step path, ownerStop, stopFacts, after, final, finalRel, first.trans rest, finalPc,
      finalCorr, preserved.trans finalPreserved⟩
  | caught lookup data failed caught linked fits heap _ ih =>
    obtain ⟨step, _, ownerNext, nextFacts, middle, next, agrees, first, nextPc, corr, _, preserved⟩ :=
      checked_scoped_rv64_data_failure_in_text valid lookup data failed caught linked owned before fr
        frameOk negFlips state base fallback memory registers related fits heap atRow
        (scratch := scratch) (frames := frames)
    obtain ⟨path, ownerStop, stopFacts, after, final, finalRel, rest, finalPc, finalCorr, finalPreserved⟩ :=
      ih ownerNext nextFacts middle next agrees corr nextPc
    exact ⟨.step step path, ownerStop, stopFacts, after, final, finalRel, first.trans rest, finalPc,
      finalCorr, preserved.trans finalPreserved⟩

/-- Nested scoped traces allow catch and resume at every active call depth. -/
abbrev Rv64ScopedBodyTrace (rows : List Lir) (labels : Vesper.CodegenControlFlow.Labels)
    (entries : Nat → Option Summary) (base : Int) :=
  Rv64BodyTraceWith rows labels entries base (Rv64ScopedTrace rows labels)

private theorem rv64_scoped_call_placed (lookup : rows[pc]? = some (.call label))
    (labels : Vesper.CodegenControlFlow.Labels) (fallback : Nat → Int) :
    Rv64RowPlaced rows labels fallback (rv64ScopedText rows labels fallback) pc (.call label) := by
  obtain ⟨leading, trailing, size, layout⟩ := rv64ScopedText_row lookup labels fallback
  exact ⟨leading, trailing, size, by simpa only [rv64ScopedRowCode, rv64ScopedAddress, size] using layout⟩

private theorem rv64_scoped_entry_placed (lookup : rows[pc]? = some (.enter words))
    (labels : Vesper.CodegenControlFlow.Labels) (fallback : Nat → Int) :
    Rv64RowPlaced rows labels fallback (rv64ScopedText rows labels fallback) pc (.enter words) := by
  obtain ⟨leading, trailing, size, layout⟩ := rv64ScopedText_row lookup labels fallback
  exact ⟨leading, trailing, size, by simpa only [rv64ScopedRowCode, rv64ScopedAddress, size] using layout⟩

/-- Finite nested calls, with local scoped traces between calls and returns,
execute in the same text and reestablish the certified active frame. -/
theorem Rv64ScopedBodyTrace.simulates
    (valid : validateFrames rows labels entries owner post certificate = true)
    (trace : Rv64ScopedBodyTrace rows labels entries base fr active frames pc source stop updated)
    (frameOk : fr.Ok) (negFlips : Rv64.Sem.FNegFlips) (baseAligned : base % 2 = 0) :
    Rv64BodyExecutionIn rows labels owner certificate fr base (rv64ScopedText rows labels fallback)
      active frames pc source stop updated := by
  have frameValid : validateGuardedFrameProgram rows labels entries owner post certificate = true := by
    simp only [validateFrames, Bool.and_eq_true] at valid
    exact valid.1
  refine rv64_body_trace_in_layout frameValid trace frameOk baseAligned ?_
    (fun lookup => rv64_scoped_call_placed lookup labels fallback)
    (fun lookup => rv64_scoped_entry_placed lookup labels fallback) ?_
  · intro localFrame localOwner localStack start source stop updated step ok
    intro memory state owned facts checked related corr atRow
    obtain ⟨_, ownerStop, factsStop, after, final, agrees, executed, atStop, finalCorr, preserved⟩ :=
      step.simulates valid owned facts checked ok negFlips base fallback memory state related corr atRow
        (scratch := source)
    exact ⟨ownerStop, factsStop, after, final, agrees, executed, atStop, finalCorr, preserved.active⟩
  · intro pc ret
    obtain ⟨leading, trailing, size, layout⟩ := rv64ScopedText_row ret labels fallback
    exact ⟨leading, trailing, size, layout⟩

/-- With the resolved text checked, a nested scoped trace executes by
fetching and decoding the actual output of the modeled word encoder. -/
theorem Rv64ScopedBodyTrace.simulates_encoded
    (valid : validateFrames rows labels entries owner post certificate = true)
    (checkedText : checkRv64ScopedText rows labels fallback = true)
    (trace : Rv64ScopedBodyTrace rows labels entries base fr active frames pc source stop updated)
    (frameOk : fr.Ok) (negFlips : Rv64.Sem.FNegFlips) (baseAligned : base % 2 = 0)
    (owned : owner pc = some active) (before : certificate.holds pc source)
    (stack : CheckedGuardedFrames rows labels owner certificate active frames)
    (memory : Mach) (state : Rv64.Sem.St)
    (related : Rel source memory) (registers : Rv64.Sem.Corr fr false memory state)
    (atRow : state.pc = rowOffset rv64Bytes rows pc) :
    owner stop = some active ∧ certificate.holds stop updated ∧
    ∃ after final, Rel updated after ∧
      Rv64.Sem.EncodedSteps base ((rv64ScopedText rows labels fallback).map Rv64.encode) state final ∧
      final.pc = rowOffset rv64Bytes rows stop ∧ Rv64.Sem.Corr fr false after final ∧
      Rv64.Sem.ActiveFramePreserved fr state final := by
  obtain ⟨ownerStop, facts, after, final, agrees, executed, atStop, corr, preserved⟩ :=
    trace.simulates valid frameOk negFlips baseAligned (fallback := fallback)
      memory state owned before stack related registers atRow
  have formed := fun i member => checked_rv64_scoped_instruction checkedText (instruction := i) member
  exact ⟨ownerStop, facts, after, final, agrees, (Rv64.Sem.encodedSteps_encode_iff formed).2 executed,
    atStop, corr, preserved⟩

/-- Serialize the scoped RV64 text as little-endian instruction bytes. -/
def rv64ScopedBytes (rows : List Lir) (labels : Vesper.CodegenControlFlow.Labels)
    (fallback : Nat → Int) : List Nat :=
  ((rv64ScopedText rows labels fallback).map Rv64.encode).flatMap Rv64.bytes

/-- Executing a nested scoped trace fetches the modeled encoder's bytes at
text-relative byte addresses and decodes the same instructions. -/
theorem Rv64ScopedBodyTrace.simulates_bytes
    (valid : validateFrames rows labels entries owner post certificate = true)
    (checkedText : checkRv64ScopedText rows labels fallback = true)
    (trace : Rv64ScopedBodyTrace rows labels entries base fr active frames pc source stop updated)
    (frameOk : fr.Ok) (negFlips : Rv64.Sem.FNegFlips) (baseAligned : base % 2 = 0)
    (owned : owner pc = some active) (before : certificate.holds pc source)
    (stack : CheckedGuardedFrames rows labels owner certificate active frames)
    (memory : Mach) (state : Rv64.Sem.St)
    (related : Rel source memory) (registers : Rv64.Sem.Corr fr false memory state)
    (atRow : state.pc = rowOffset rv64Bytes rows pc) :
    owner stop = some active ∧ certificate.holds stop updated ∧
    ∃ after final, Rel updated after ∧
      Rv64.Sem.ByteSteps base (rv64ScopedBytes rows labels fallback) state final ∧
      final.pc = rowOffset rv64Bytes rows stop ∧ Rv64.Sem.Corr fr false after final ∧
      Rv64.Sem.ActiveFramePreserved fr state final := by
  obtain ⟨ownerStop, facts, after, final, agrees, executed, atStop, corr, preserved⟩ :=
    trace.simulates_encoded valid checkedText frameOk negFlips baseAligned owned before stack
      memory state related registers atRow
  have bounded : ∀ word ∈ (rv64ScopedText rows labels fallback).map Rv64.encode, word < 2 ^ 32 := by
    intro word member
    obtain ⟨instruction, present, rfl⟩ := List.mem_map.mp member
    exact (Rv64.decode_encode instruction (checked_rv64_scoped_instruction checkedText present)).1
  have byteTrace : Rv64.Sem.ByteSteps base (rv64ScopedBytes rows labels fallback) state final :=
    (Rv64.Sem.byteSteps_words_iff bounded).2 executed
  exact ⟨ownerStop, facts, after, final, agrees, byteTrace, atStop, corr, preserved⟩

/-- The byte offset of a row after the native slot-reload pass. -/
def rv64ChunkOffset (chunks : List (List M)) (pc : Nat) : Int :=
  (((chunks.take pc).flatten).map rv64Bytes).sum

private theorem rv64_chunkOffset_length (chunks : List (List M)) (pc : Nat) :
    (4 : Int) * (((chunks.take pc).flatten).flatMap Rv64.emit).length = rv64ChunkOffset chunks pc := by
  unfold rv64ChunkOffset
  induction (chunks.take pc).flatten with
  | nil => rfl
  | cons op rest ih =>
    simp only [List.flatMap_cons, List.length_append, Int.natCast_add, Int.mul_add,
      List.map_cons, List.sum_cons]
    rw [ih]
    simp [rv64Bytes]

def rv64CompactedRowCode (rows : List Lir) (chunks : List (List M))
    (labels : Vesper.CodegenControlFlow.Labels) (fallback : Nat → Int)
    (row : Lir) (ops : List M) (pc : Nat) : List Rv64.Inst :=
  let addresses := fun label => ((labels label).map (rv64ChunkOffset chunks)).getD (fallback label)
  let scopedAddresses := rv64ScopedAddress (scopeAt (fun index => rows[index]?) pc) row addresses
  Rv64.Sem.code (fun label => scopedAddresses label - rv64ChunkOffset chunks pc) (ops.flatMap Rv64.emit)

/-- Lay out compacted row chunks before resolving normal labels and lexical
trap targets. The fallback supplies addresses such as external exit stubs. -/
def rv64CompactedScopedText (rows : List Lir) (labels : Vesper.CodegenControlFlow.Labels)
    (fallback : Nat → Int) : List Rv64.Inst :=
  let chunks := compactSelectedRows rows
  (rows.zip chunks).zipIdx.flatMap fun ((row, ops), pc) =>
    rv64CompactedRowCode rows chunks labels fallback row ops pc

theorem rv64CompactedScopedText_row
    (lookup : rows[pc]? = some row) (selected : (compactSelectedRows rows)[pc]? = some ops)
    (labels : Vesper.CodegenControlFlow.Labels) (fallback : Nat → Int) :
    let chunks := compactSelectedRows rows
    ∃ leading trailing, (4 : Int) * leading.length = rv64ChunkOffset chunks pc ∧
      rv64CompactedScopedText rows labels fallback =
        leading ++ rv64CompactedRowCode rows chunks labels fallback row ops pc ++ trailing := by
  let chunks := compactSelectedRows rows
  let indexed := (rows.zip chunks).zipIdx
  let emitRow := fun (item : (Lir × List M) × Nat) =>
    rv64CompactedRowCode rows chunks labels fallback item.1.1 item.1.2 item.2
  have found : indexed[pc]? = some ((row, ops), pc) := by
    simp [indexed, chunks, List.zip, List.getElem?_zipWith, List.getElem?_zipIdx, lookup, selected]
  obtain ⟨bound, identified⟩ := List.getElem?_eq_some_iff.mp found
  let leading := (indexed.take pc).flatMap emitRow
  let trailing := (indexed.drop (pc + 1)).flatMap emitRow
  have splitRows : indexed = indexed.take pc ++ ((row, ops), pc) :: indexed.drop (pc + 1) := by
    calc
      indexed = indexed.take pc ++ indexed.drop pc := (List.take_append_drop ..).symm
      _ = _ := by rw [List.drop_eq_getElem_cons bound, identified]
  have size (items : List ((Lir × List M) × Nat)) :
      (items.flatMap emitRow).length =
        ((items.map (fun item => item.1.2)).flatten.flatMap Rv64.emit).length := by
    induction items with
    | nil => rfl
    | cons item rest ih =>
      simp only [List.flatMap_cons, List.map_cons, List.flatten_cons, List.flatMap_append,
        List.length_append, emitRow, rv64CompactedRowCode, Rv64.Sem.code_length] at *
      rw [ih]
  have takeBound : pc ≤ rows.length := by
    have := (List.getElem?_eq_some_iff.mp lookup).1
    omega
  have chunksLength : chunks.length = rows.length := compactSelectedRows_length rows none
  have taken : (indexed.take pc).map (fun item => item.1.2) = chunks.take pc := by
    apply List.ext_getElem?
    intro index
    simp only [List.getElem?_map, List.getElem?_take]
    by_cases inPrefix : index < pc
    · have rowPresent : index < rows.length := by omega
      have chunkPresent : index < chunks.length := by omega
      simp [inPrefix, indexed, List.zip, List.getElem?_zipWith, List.getElem?_zipIdx,
        List.getElem?_eq_getElem rowPresent, List.getElem?_eq_getElem chunkPresent]
    · simp [inPrefix]
  refine ⟨leading, trailing, ?_, ?_⟩
  · rw [show leading.length = _ from size (indexed.take pc), taken, rv64_chunkOffset_length]
  · change indexed.flatMap emitRow = _
    calc
      _ = (indexed.take pc ++ ((row, ops), pc) :: indexed.drop (pc + 1)).flatMap emitRow :=
        congrArg (List.flatMap emitRow) splitRows
      _ = _ := by rw [List.flatMap_append, List.flatMap_cons, List.append_assoc]

/-- The previous retained abstract operation at the start of a row. -/
def rv64CompactedPrior (rows : List Lir) (pc : Nat) : Option M :=
  (scanSlotReloads none ((rows.take pc).flatMap select)).1

private theorem rv64_compactedPrior_next (lookup : rows[pc]? = some row) :
    rv64CompactedPrior rows (pc + 1) =
      (scanSlotReloads (rv64CompactedPrior rows pc) (select row)).1 := by
  simp only [rv64CompactedPrior, List.take_add_one, lookup, Option.toList_some,
    List.flatMap_append, List.flatMap_cons, List.flatMap_nil, List.append_nil, scanSlotReloads_append]

/-- Landing at a label breaks the reload adjacency. Its next row shares
the label's machine address and needs no incoming slot-store agreement. -/
theorem rv64_compacted_label_entry (lookup : rows[pc]? = some (.label label)) (memory : Mach) :
    rv64ChunkOffset (compactSelectedRows rows) (pc + 1) =
      rv64ChunkOffset (compactSelectedRows rows) pc ∧
    PreviousSlotStoreAgrees (rv64CompactedPrior rows (pc + 1)) memory := by
  have keepsLabel : scanSlotReloads (rv64CompactedPrior rows pc) [.label label] =
      (some (.label label), [.label label]) := by
    cases rv64CompactedPrior rows pc with
    | none => rfl
    | some op => cases op <;> first | rfl | rename_i loc _; cases loc <;> rfl
  have selected : (compactSelectedRows rows)[pc]? = some [.label label] := by
    rw [compactSelectedRows, compactSelectedRows_lookup lookup]
    change some (scanSlotReloads (rv64CompactedPrior rows pc) [.label label]).2 = _
    rw [keepsLabel]
  refine ⟨?_, ?_⟩
  · rw [← rv64_chunkOffset_length _ (pc + 1), ← rv64_chunkOffset_length _ pc,
      List.take_add_one, selected, Option.toList_some, List.flatten_append, List.flatten_cons,
      List.flatten_nil, List.append_nil, List.flatMap_append]
    simp [Rv64.emit]
  · rw [rv64_compactedPrior_next lookup, show select (.label label) = [.label label] from rfl, keepsLabel]
    intro _ _ impossible
    cases impossible

private theorem rv64_compacted_nextOffset (selected : (compactSelectedRows rows)[pc]? = some ops) :
    rv64ChunkOffset (compactSelectedRows rows) (pc + 1) =
      rv64ChunkOffset (compactSelectedRows rows) pc + 4 * (ops.flatMap Rv64.emit).length := by
  rw [← rv64_chunkOffset_length _ (pc + 1), ← rv64_chunkOffset_length _ pc,
    List.take_add_one, selected, Option.toList_some, List.flatten_append, List.flatten_cons,
    List.flatten_nil, List.append_nil, List.flatMap_append, List.length_append, Int.natCast_add, Int.mul_add]

private theorem rv64_compacted_label_source
    (valid : validateFrames rows labels entries owner post certificate = true)
    (lookup : rows[pc]? = some (.label label))
    (owned : owner pc = some active) (before : certificate.holds pc source)
    (stack : CheckedGuardedFrames rows labels owner certificate active frames) :
    sourceFrameStepC (program rows labels) pc scratch source frames = (.next (pc + 1) source, frames) ∧
    owner (pc + 1) = some active ∧ certificate.holds (pc + 1) source := by
  have frameValid : validateGuardedFrameProgram rows labels entries owner post certificate = true := by
    simp only [validateFrames, Bool.and_eq_true] at valid
    exact valid.1
  have ownerNext := (local_edge_topology (guarded_frame_lookup frameValid lookup).1
    (show sourceRow labels pc (.label label) source = .next (pc + 1) source from rfl)).2.trans owned
  have sourceStep : sourceFrameStepC (program rows labels) pc scratch source frames =
      (.next (pc + 1) source, frames) := by
    simp [sourceFrameStepC, program, lookup, Vesper.CodegenFailScope.sourceScopedFrameRow,
      Vesper.CodegenFailScope.sourceRowC, sourceRow, Vesper.CodegenControlFlow.Calls.advanceFrame]
  exact ⟨sourceStep, ownerNext, (checked_scoped_guarded_frames_preserved valid owned before stack sourceStep).2.1⟩

/-- A successful data row runs in the optimized text when the entry
registers agree with the previous retained store. The successor carries
the agreement required for any omitted reload in the following row. -/
theorem checked_rv64_compacted_data_step
    (valid : validateFrames rows labels entries owner post certificate = true)
    (lookup : rows[pc]? = some row) (data : DataRow row) (success : lirStep row source = .ok updated)
    (owned : owner pc = some active) (before : certificate.holds pc source)
    (stack : CheckedGuardedFrames rows labels owner certificate active frames)
    (fr : Rv64.Sem.Frame) (frameOk : fr.Ok) (negFlips : Rv64.Sem.FNegFlips)
    (state : Rv64.Sem.St) (base : Int) (fallback : Nat → Int) (memory : Mach)
    (registers : Rv64.Sem.Corr fr false memory state) (related : Rel source memory)
    (ready : PreviousSlotStoreAgrees (rv64CompactedPrior rows pc) memory)
    (fits : ∀ i ∈ select row, Rv64.Sem.Fits fr i) (heap : Rv64.Sem.RowHeap fr row source)
    (atRow : state.pc = rv64ChunkOffset (compactSelectedRows rows) pc) :
    sourceFrameStepC (program rows labels) pc scratch source frames = (.next (pc + 1) updated, frames) ∧
    owner (pc + 1) = some active ∧ certificate.holds (pc + 1) updated ∧
    ∃ after final, Rel updated after ∧
      PreviousSlotStoreAgrees (rv64CompactedPrior rows (pc + 1)) after ∧
      Rv64.Sem.Steps base (rv64CompactedScopedText rows labels fallback) state final ∧
      final.pc = rv64ChunkOffset (compactSelectedRows rows) (pc + 1) ∧
      Rv64.Sem.Corr fr false after final ∧ Rv64.Sem.FramePreserved fr state final := by
  have frameValid : validateGuardedFrameProgram rows labels entries owner post certificate = true := by
    simp only [validateFrames, Bool.and_eq_true] at valid
    exact valid.1
  have checked := guarded_frame_lookup frameValid lookup
  have operands := (guarded_frame_node_operands checked.2 before).1
  have typed : Typed row source := by
    cases row <;> first | exact operands | contradiction
  have unscoped : sourceRow labels pc row source = .next (pc + 1) updated := by
    rw [Vesper.CodegenFlowValidation.data_source_row labels pc row source data, success]
    rfl
  have scopedStep : Vesper.CodegenFailScope.sourceRowC labels (scopeAt (fun index => rows[index]?) pc)
      pc row source = .next (pc + 1) updated := by
    simp [Vesper.CodegenFailScope.sourceRowC, unscoped]
  have shape : Vesper.CodegenFailScope.sourceScopedFrameRow labels
      (scopeAt (fun index => rows[index]?) pc) pc row scratch source frames =
      Vesper.CodegenControlFlow.Calls.advanceFrame resumeSource frames
        (Vesper.CodegenFailScope.sourceRowC labels (scopeAt (fun index => rows[index]?) pc) pc row source) := by
    cases row <;> first | rfl | contradiction
  have sourceStep : sourceFrameStepC (program rows labels) pc scratch source frames =
      (.next (pc + 1) updated, frames) := by
    simp [sourceFrameStepC, program, lookup, shape, scopedStep, Vesper.CodegenControlFlow.Calls.advanceFrame]
  have facts := (checked_scoped_guarded_frames_preserved valid owned before stack sourceStep).2.1
  have ownerNext := (local_edge_topology checked.1 unscoped).2.trans owned
  let chunks := compactSelectedRows rows
  let ops := compactSlotReloadsFrom (rv64CompactedPrior rows pc) (select row)
  have selected : chunks[pc]? = some ops := compactSelectedRows_lookup lookup none
  obtain ⟨leading, trailing, size, layout⟩ := rv64CompactedScopedText_row lookup selected labels fallback
  let addresses := fun label => ((labels label).map (rv64ChunkOffset chunks)).getD (fallback label)
  let scope := scopeAt (fun index => rows[index]?) pc
  let lab := fun label => rv64ScopedAddress scope row addresses label - rv64ChunkOffset chunks pc
  obtain ⟨after, agrees, nextReady, localFinal, ran, localPc, corr, preserved⟩ :=
    Rv64.Sem.compacted_row_sim_keeps_header row source updated memory (Rv64.Sem.setPc state 0) fr
      (base + 4 * leading.length) lab (rv64CompactedPrior rows pc) frameOk negFlips
      related data typed fits heap (registers.setPc _) rfl ready success
  have start : Rv64.Sem.setPc (Rv64.Sem.setPc state 0) (0 + 4 * leading.length) = state := by
    rw [Rv64.Sem.setPc_setPc, Int.zero_add, size, ← atRow, Rv64.Sem.setPc_self]
  have shifted := ran.shift leading
  rw [Rv64.Sem.setPc_pc, start] at shifted
  let final := Rv64.Sem.setPc localFinal (localFinal.pc + 4 * leading.length)
  have execution : Rv64.Sem.Steps base (rv64CompactedScopedText rows labels fallback) state final := by
    rw [layout]
    exact shifted.append trailing
  have nextOffset := rv64_compacted_nextOffset selected
  have finalPc : final.pc = rv64ChunkOffset chunks (pc + 1) := by
    change localFinal.pc + 4 * leading.length = rv64ChunkOffset chunks (pc + 1)
    have prefixSize : (4 : Int) * leading.length = rv64ChunkOffset chunks pc := size
    have bodySize : localFinal.pc = (4 : Int) * (ops.flatMap Rv64.emit).length := by
      rw [Rv64.Sem.code_length] at localPc
      exact localPc
    rw [nextOffset, prefixSize, bodySize, Int.add_comm]
  exact ⟨sourceStep, ownerNext, facts, after, final, agrees,
    (rv64_compactedPrior_next lookup).symm ▸ nextReady, execution, finalPc,
    ⟨corr.words, corr.mwords, corr.sp, corr.s0, corr.frame, corr.r0, corr.r1, by simp⟩,
    ⟨preserved.header, preserved.outside⟩⟩

/-- Consecutive successful optimized rows establish the next row's
reload agreement without requiring a separate premise at each boundary. -/
theorem checked_rv64_compacted_data_prefix
    (valid : validateFrames rows labels entries owner post certificate = true)
    (trace : Rv64DataPrefix rows fr pc source segment updated)
    (owned : owner pc = some active) (before : certificate.holds pc source)
    (stack : CheckedGuardedFrames rows labels owner certificate active frames)
    (frameOk : fr.Ok) (negFlips : Rv64.Sem.FNegFlips)
    (state : Rv64.Sem.St) (base : Int) (fallback : Nat → Int) (memory : Mach)
    (registers : Rv64.Sem.Corr fr false memory state) (related : Rel source memory)
    (ready : PreviousSlotStoreAgrees (rv64CompactedPrior rows pc) memory)
    (atRow : state.pc = rv64ChunkOffset (compactSelectedRows rows) pc) :
    let stop := pc + segment.length
    ScopedFramePath rows labels scratch frames pc source stop updated ∧
    owner stop = some active ∧ certificate.holds stop updated ∧
    ∃ after final, Rel updated after ∧
      PreviousSlotStoreAgrees (rv64CompactedPrior rows stop) after ∧
      Rv64.Sem.Steps base (rv64CompactedScopedText rows labels fallback) state final ∧
      final.pc = rv64ChunkOffset (compactSelectedRows rows) stop ∧
      Rv64.Sem.Corr fr false after final ∧ Rv64.Sem.FramePreserved fr state final := by
  induction trace generalizing memory state with
  | nil =>
    simp only [List.length_nil, Nat.add_zero]
    exact ⟨.refl, owned, before, memory, state, related, ready, .refl _, atRow, registers,
      ⟨rfl, rfl, rfl, rfl⟩, fun _ _ => rfl⟩
  | @cons pc row source next suffix updated lookup data success fits heap _ ih =>
    obtain ⟨step, ownerNext, facts, middle, nextState, agrees, nextReady, ran, nextPc, corr, preserved⟩ :=
      checked_rv64_compacted_data_step valid lookup data success owned before stack fr frameOk negFlips
        state base fallback memory registers related ready fits heap atRow (scratch := scratch)
    obtain ⟨path, ownerStop, stopFacts, after, final, finalRel, finalReady, rest, finalPc, finalCorr,
        finalPreserved⟩ := ih ownerNext facts nextState middle corr agrees nextReady nextPc
    simp only [List.length_cons, show pc + (suffix.length + 1) = pc + 1 + suffix.length by omega]
    exact ⟨.step step path, ownerStop, stopFacts, after, final, finalRel, finalReady, ran.trans rest, finalPc,
      finalCorr, preserved.trans finalPreserved⟩

/-- A compacted failing data row enters its lexical handler before any
result store. The handler label resets the reload agreement for resumption. -/
theorem checked_rv64_compacted_caught_step
    {failure : Failure}
    (valid : validateFrames rows labels entries owner post certificate = true)
    (lookup : rows[pc]? = some row) (data : DataRow row) (failed : lirStep row source = .abort failure)
    (caught : (scopeAt (fun index => rows[index]?) pc).target failure = some label)
    (linked : labels label = some target) (handler : rows[target]? = some (.label label))
    (owned : owner pc = some active) (before : certificate.holds pc source)
    (stack : CheckedGuardedFrames rows labels owner certificate active frames)
    (fr : Rv64.Sem.Frame) (frameOk : fr.Ok) (negFlips : Rv64.Sem.FNegFlips)
    (state : Rv64.Sem.St) (base : Int) (fallback : Nat → Int) (memory : Mach)
    (registers : Rv64.Sem.Corr fr false memory state) (related : Rel source memory)
    (ready : PreviousSlotStoreAgrees (rv64CompactedPrior rows pc) memory)
    (fits : ∀ i ∈ select row, Rv64.Sem.Fits fr i) (heap : Rv64.Sem.RowHeap fr row source)
    (atRow : state.pc = rv64ChunkOffset (compactSelectedRows rows) pc) :
    ScopedFramePath rows labels scratch frames pc source (target + 1) source ∧
    owner (target + 1) = some active ∧ certificate.holds (target + 1) source ∧
    ∃ after final, Rel source after ∧
      PreviousSlotStoreAgrees (rv64CompactedPrior rows (target + 1)) after ∧
      Rv64.Sem.Steps base (rv64CompactedScopedText rows labels fallback) state final ∧
      final.pc = rv64ChunkOffset (compactSelectedRows rows) (target + 1) ∧
      Rv64.Sem.Corr fr false after final ∧ final.mem = state.mem ∧
      Rv64.Sem.FramePreserved fr state final := by
  obtain ⟨caughtStep, _, handlerOwner, handlerFacts, abort, supported, handlerAddress⟩ :=
    rv64_scoped_caught_row valid lookup data failed caught linked owned before related
      (scratch := scratch) (frames := frames)
  obtain ⟨labelStep, nextOwner, facts⟩ :=
    rv64_compacted_label_source valid handler handlerOwner handlerFacts stack (scratch := scratch)
  let chunks := compactSelectedRows rows
  let prior := rv64CompactedPrior rows pc
  let ops := compactSlotReloadsFrom prior (select row)
  have selected : chunks[pc]? = some ops := compactSelectedRows_lookup lookup none
  have compactAbort : run ops memory = .abort failure :=
    (compactSlotReloadsFrom_sound (select row) prior memory ready).trans abort
  have requirements := Rv64.Sem.compacted_row_requirements row source memory fr prior
    related data fits heap ready
  let addresses := fun label => ((labels label).map (rv64ChunkOffset chunks)).getD (fallback label)
  let localLab := fun label => rv64ScopedAddress (scopeAt (fun index => rows[index]?) pc) row addresses label
    - rv64ChunkOffset chunks pc
  have resolved : localLab (Rv64.trapLabel failure) =
      rv64ChunkOffset chunks target - rv64ChunkOffset chunks pc := by
    dsimp only [localLab]
    rw [handlerAddress]
    simp [addresses, linked]
  obtain ⟨leading, trailing, size, text⟩ := rv64CompactedScopedText_row lookup selected labels fallback
  have entryPc : state.pc = 4 * leading.length := atRow.trans size.symm
  obtain ⟨localFinal, ran, trapPc, sp, fp, mem⟩ :=
    rv64_run_abort_keeps_memory fr frameOk negFlips ops (base + 4 * leading.length)
      localLab false memory (Rv64.Sem.setPc state 0) requirements.1 requirements.2.1 requirements.2.2
      (registers.setPc _) rfl
      (Vesper.CodegenFailScope.compactSlotReloads_storesLast
        (Vesper.CodegenFailScope.select_storesLast row)) compactAbort supported
  let final := Rv64.Sem.setPc localFinal (localFinal.pc + 4 * leading.length)
  have start : Rv64.Sem.setPc (Rv64.Sem.setPc state 0) (0 + 4 * leading.length) = state := by
    rw [Rv64.Sem.setPc_setPc, Int.zero_add, ← entryPc, Rv64.Sem.setPc_self]
  have relocated := ran.shift leading
  rw [Rv64.Sem.setPc_pc, start] at relocated
  have execution : Rv64.Sem.Steps base (rv64CompactedScopedText rows labels fallback) state final := by
    rw [text]
    exact relocated.append trailing
  obtain ⟨words, memoryWords⟩ := execution.preserves_words registers.words registers.mwords
  let after : Mach := ⟨memory.mem, fun r => Rv64.Sem.rx final (Rv64.regX r)⟩
  obtain ⟨labelOffset, nextReady⟩ := rv64_compacted_label_entry handler after
  have finalPc : final.pc = rv64ChunkOffset chunks (target + 1) := by
    change localFinal.pc + 4 * leading.length = _
    have prefixSize : (4 : Int) * leading.length = rv64ChunkOffset chunks pc := size
    have exit : localFinal.pc = rv64ChunkOffset chunks target - rv64ChunkOffset chunks pc :=
      trapPc.trans resolved
    calc
      localFinal.pc + 4 * leading.length =
          (rv64ChunkOffset chunks target - rv64ChunkOffset chunks pc) + rv64ChunkOffset chunks pc := by
        rw [exit, prefixSize]
      _ = rv64ChunkOffset chunks target := Int.sub_add_cancel _ _
      _ = rv64ChunkOffset chunks (target + 1) := labelOffset.symm
  have frame : Rv64.Sem.Corr fr false after final :=
    ⟨words, memoryWords, sp.trans registers.sp, fp.trans registers.s0,
      fun l validLoc => (congrFun mem _).trans (registers.frame l validLoc),
      rfl, rfl, by simp⟩
  exact ⟨.step caughtStep (.step labelStep .refl), nextOwner, facts, after, final, related, nextReady,
    execution, finalPc, frame, mem, ⟨⟨sp, fp, congrFun mem _, congrFun mem _⟩, fun address _ => congrFun mem address⟩⟩

theorem ScopedFramePath.trans
    (first : ScopedFramePath rows labels scratch frames pc source middle output)
    (second : ScopedFramePath rows labels scratch frames middle output stop updated) :
    ScopedFramePath rows labels scratch frames pc source stop updated := by
  induction first with
  | refl => exact second
  | step sourceStep _ ih => exact .step sourceStep (ih second)

private theorem scan_slot_reload_control (previous : Option M)
    (op : M) (kept : ∀ r n, op ≠ .ld r (.slot n)) :
    scanSlotReloads previous [op] = (some op, [op]) := by
  have skip : dropsSlotReload previous op = false := by
    cases dropped : dropsSlotReload previous op with
    | false => rfl
    | true =>
      obtain ⟨r, n, same⟩ := droppedSlotReload_is_load dropped
      exact (kept r n same).elim
  simp only [scanSlotReloads, List.foldr_cons, List.foldr_nil, skip, Bool.false_eq_true, ite_false]

private theorem rv64_chunkOffset_aligned (chunks : List (List M)) (pc : Nat) :
    rv64ChunkOffset chunks pc % 2 = 0 := by
  rw [← rv64_chunkOffset_length]
  omega

private theorem rv64_compacted_control_selected
    {rows : List Lir} {pc : Nat} {row : Lir} {op : M}
    (lookup : rows[pc]? = some row) (selects : select row = [op])
    (kept : ∀ r n, op ≠ .ld r (.slot n)) :
    (compactSelectedRows rows)[pc]? = some [op] := by
  rw [compactSelectedRows, compactSelectedRows_lookup lookup, selects]
  change some (scanSlotReloads _ [op]).2 = _
  rw [scan_slot_reload_control _ _ kept]

/-- A compacted far call saves the compacted continuation and reaches the
callee's label. The label then advances the certified source stack to entry. -/
theorem checked_rv64_compacted_call_step
    (valid : validateFrames rows labels entries owner post certificate = true)
    (lookup : rows[pc]? = some (.call label)) (linked : labels label = some callee)
    (calleeLabel : rows[callee]? = some (.label label))
    (owned : owner pc = some active) (before : certificate.holds pc caller)
    (stack : CheckedGuardedFrames rows labels owner certificate active frames)
    (state : Rv64.Sem.St) (base : Int) (fallback : Nat → Int)
    (atCall : state.pc = rv64ChunkOffset (compactSelectedRows rows) pc)
    (baseAligned : base % 2 = 0)
    (targetWord : Rv64.Sem.Word (base + rv64ChunkOffset (compactSelectedRows rows) callee))
    (linkWord : Rv64.Sem.Word (base + rv64ChunkOffset (compactSelectedRows rows) (pc + 1)))
    (reachable : let hi := Rv64.hiOf (rv64ChunkOffset (compactSelectedRows rows) callee - state.pc);
      -2 ^ 19 ≤ hi ∧ hi < 2 ^ 19) :
    let saved : List (Vesper.CodegenControlFlow.Calls.Frame Store) := ⟨pc + 1, caller⟩ :: frames
    let input := callInput scratch caller
    sourceFrameStepC (program rows labels) pc scratch caller frames = (.next callee input, saved) ∧
    sourceFrameStepC (program rows labels) callee scratch input saved = (.next (callee + 1) input, saved) ∧
    owner (callee + 1) = some callee ∧ certificate.holds (callee + 1) input ∧
    CheckedGuardedFrames rows labels owner certificate callee saved ∧
    ∃ final, Rv64.Sem.Steps base (rv64CompactedScopedText rows labels fallback) state final ∧
      final.pc = rv64ChunkOffset (compactSelectedRows rows) (callee + 1) ∧
      Rv64.Sem.rx final Rv64.ra = base + rv64ChunkOffset (compactSelectedRows rows) (pc + 1) ∧
      final.mem = state.mem ∧ final.f = state.f ∧
      ∀ reg, reg ≠ Rv64.ra → Rv64.Sem.rx final reg = Rv64.Sem.rx state reg := by
  have frameValid : validateGuardedFrameProgram rows labels entries owner post certificate = true := by
    simp only [validateFrames, Bool.and_eq_true] at valid
    exact valid.1
  let chunks := compactSelectedRows rows
  let addresses := fun label => ((labels label).map (rv64ChunkOffset chunks)).getD (fallback label)
  have selected := rv64_compacted_control_selected lookup (show select (.call label) = [.call label] from rfl)
    (by intro _ _ impossible; cases impossible)
  have next : state.pc + 8 = rv64ChunkOffset chunks (pc + 1) := by
    rw [atCall, rv64_compacted_nextOffset selected]
    rfl
  have resolved : addresses label = rv64ChunkOffset chunks callee := by simp [addresses, linked]
  obtain ⟨leading, trailing, size, layout⟩ := rv64CompactedScopedText_row lookup selected labels fallback
  have placed : rv64CompactedScopedText rows labels fallback = leading ++ Rv64.Sem.code
      (fun label => addresses label - 4 * leading.length) ((select (.call label)).flatMap Rv64.emit) ++ trailing := by
    have physicalSize : (4 : Int) * leading.length = rv64ChunkOffset chunks pc := size
    rw [physicalSize]
    exact layout
  obtain ⟨call, inputFacts, targetOwner, savedFrames, _, _, _, _, final, ran, targetPc, link, mem,
      floats, registers⟩ :=
    rv64_call_in_physical_layout frameValid lookup linked owned before stack state base _ _ addresses
      (rv64_chunkOffset_aligned chunks callee) resolved next baseAligned targetWord linkWord
      _ leading trailing (size.trans atCall.symm) placed reachable (scratch := scratch)
  have scopedCall : sourceFrameStepC (program rows labels) pc scratch caller frames =
      (.next callee (callInput scratch caller), ⟨pc + 1, caller⟩ :: frames) := by
    simpa only [sourceFrameStepC, sourceFrameStep, program, lookup,
      Vesper.CodegenFailScope.sourceScopedFrameRow] using call
  obtain ⟨labelStep, nextOwner, facts⟩ := rv64_compacted_label_source valid calleeLabel
    targetOwner inputFacts savedFrames (scratch := scratch)
  have labelOffset := (rv64_compacted_label_entry calleeLabel (⟨fun _ => 0, fun _ => 0⟩ : Mach)).1
  exact ⟨scopedCall, labelStep, nextOwner, facts, savedFrames, final, ran, targetPc.trans labelOffset.symm,
    link, mem, floats, registers⟩

/-- Either frame-allocation path executes in the compacted text. Entry is
a reload barrier and therefore needs no incoming slot-store agreement. -/
theorem checked_rv64_compacted_enter_step
    {words : Nat}
    (valid : validateFrames rows labels entries owner post certificate = true)
    (lookup : rows[pc]? = some (.enter words)) (owned : owner pc = some active)
    (before : certificate.holds pc memory)
    (state : Rv64.Sem.St) (base stack : Int) (fallback : Nat → Int)
    (atEntry : state.pc = rv64ChunkOffset (compactSelectedRows rows) pc)
    (stackRegister : Rv64.Sem.rx state Rv64.sp = stack)
    (stackSpace : 16 + (words : Int) * 8 ≤ stack)
    (stackWord : stack < W) (stackAligned : stack % 8 = 0) :
    let header := stack - 16
    sourceFrameStepC (program rows labels) pc scratch memory frames =
      (.next (pc + 1) (enterFrame scratch memory), frames) ∧
    owner (pc + 1) = some active ∧ certificate.holds (pc + 1) (enterFrame scratch memory) ∧
    ∃ final, Rv64.Sem.Steps base (rv64CompactedScopedText rows labels fallback) state final ∧
      final.pc = rv64ChunkOffset (compactSelectedRows rows) (pc + 1) ∧
      Rv64.Sem.rx final Rv64.sp = header - (words : Int) * 8 ∧
      Rv64.Sem.rx final Rv64.s0 = header ∧
      final.mem header = Rv64.Sem.rx state Rv64.s0 ∧
      final.mem (header + 8) = Rv64.Sem.rx state Rv64.ra ∧
      (∀ address, address ≠ header → address ≠ header + 8 → final.mem address = state.mem address) ∧
      final.f = state.f := by
  have frameValid : validateGuardedFrameProgram rows labels entries owner post certificate = true := by
    simp only [validateFrames, Bool.and_eq_true] at valid
    exact valid.1
  have selected := rv64_compacted_control_selected lookup (show select (.enter words) = [.enter words] from rfl)
    (by intro _ _ impossible; cases impossible)
  obtain ⟨leading, trailing, size, layout⟩ := rv64CompactedScopedText_row lookup selected labels fallback
  let lab := fun label => ((labels label).map (rv64ChunkOffset (compactSelectedRows rows))).getD (fallback label)
    - rv64ChunkOffset (compactSelectedRows rows) pc
  have placed : rv64CompactedScopedText rows labels fallback = leading ++
      Rv64.Sem.code lab ((select (.enter words)).flatMap Rv64.emit) ++ trailing := by
    exact layout
  obtain ⟨entry, ownerNext, facts, final, ran, next, sp, fp, frameWord, link, outside, floats⟩ :=
    rv64_enter_in_physical_layout frameValid lookup owned before state base stack lab stackRegister
      stackSpace _ leading trailing (atEntry.trans size.symm) placed stackWord stackAligned
      (scratch := scratch) (frames := frames)
  have scopedEntry : sourceFrameStepC (program rows labels) pc scratch memory frames =
      (.next (pc + 1) (enterFrame scratch memory), frames) := by
    simpa only [sourceFrameStepC, sourceFrameStep, program, lookup,
      Vesper.CodegenFailScope.sourceScopedFrameRow] using entry
  have nextPc : final.pc = rv64ChunkOffset (compactSelectedRows rows) (pc + 1) := by
    rw [next, atEntry, rv64_compacted_nextOffset selected, ← rv64_row_length (.enter words)]
    rfl
  exact ⟨scopedEntry, ownerNext, facts, final, ran, nextPc, sp, fp, frameWord, link, outside, floats⟩

/-- The compacted far call and either frame allocation path form one
instruction trace through the callee's label and entry row. -/
theorem checked_rv64_compacted_call_enter
    {words : Nat}
    (valid : validateFrames rows labels entries owner post certificate = true)
    (lookup : rows[pc]? = some (.call label)) (linked : labels label = some callee)
    (calleeLabel : rows[callee]? = some (.label label)) (entry : rows[callee + 1]? = some (.enter words))
    (owned : owner pc = some active) (before : certificate.holds pc caller)
    (framesChecked : CheckedGuardedFrames rows labels owner certificate active frames)
    (state : Rv64.Sem.St) (base stack : Int) (fallback : Nat → Int)
    (atCall : state.pc = rv64ChunkOffset (compactSelectedRows rows) pc)
    (baseAligned : base % 2 = 0)
    (targetWord : Rv64.Sem.Word (base + rv64ChunkOffset (compactSelectedRows rows) callee))
    (linkWord : Rv64.Sem.Word (base + rv64ChunkOffset (compactSelectedRows rows) (pc + 1)))
    (reachable : let hi := Rv64.hiOf (rv64ChunkOffset (compactSelectedRows rows) callee - state.pc);
      -2 ^ 19 ≤ hi ∧ hi < 2 ^ 19)
    (stackRegister : Rv64.Sem.rx state Rv64.sp = stack)
    (stackSpace : 16 + (words : Int) * 8 ≤ stack)
    (stackWord : stack < W) (stackAligned : stack % 8 = 0) :
    let saved : List (Vesper.CodegenControlFlow.Calls.Frame Store) := ⟨pc + 1, caller⟩ :: frames
    let input := callInput scratch caller
    let header := stack - 16
    sourceFrameStepC (program rows labels) pc scratch caller frames = (.next callee input, saved) ∧
    ScopedFramePath rows labels scratch saved callee input (callee + 1 + 1) (enterFrame scratch input) ∧
    owner (callee + 1 + 1) = some callee ∧ certificate.holds (callee + 1 + 1) (enterFrame scratch input) ∧
    CheckedGuardedFrames rows labels owner certificate callee saved ∧
    ∃ final, Rv64.Sem.Steps base (rv64CompactedScopedText rows labels fallback) state final ∧
      final.pc = rv64ChunkOffset (compactSelectedRows rows) (callee + 1 + 1) ∧
      Rv64.Sem.rx final Rv64.sp = header - (words : Int) * 8 ∧
      Rv64.Sem.rx final Rv64.s0 = header ∧
      final.mem header = Rv64.Sem.rx state Rv64.s0 ∧
      final.mem (header + 8) = base + rv64ChunkOffset (compactSelectedRows rows) (pc + 1) ∧
      (∀ address, address ≠ header → address ≠ header + 8 → final.mem address = state.mem address) ∧
      final.f = state.f := by
  obtain ⟨call, labelStep, entryOwner, entryFacts, saved, called, callRun, entryPc, link, mem, floats,
      registers⟩ :=
    checked_rv64_compacted_call_step valid lookup linked calleeLabel owned before framesChecked state
      base fallback atCall baseAligned targetWord linkWord reachable (scratch := scratch)
  obtain ⟨entryStep, nextOwner, facts, final, entryRun, nextPc, sp, fp, frameWord, savedLink, outside,
      finalFloats⟩ :=
    checked_rv64_compacted_enter_step valid entry entryOwner entryFacts called base stack fallback
      entryPc ((registers Rv64.sp (by decide)).trans stackRegister) stackSpace stackWord stackAligned
      (scratch := scratch) (frames := ⟨pc + 1, caller⟩ :: frames)
  exact ⟨call, .step labelStep (.step entryStep .refl), nextOwner, facts, saved, final,
    callRun.trans entryRun, nextPc, sp, fp, frameWord.trans (registers Rv64.s0 (by decide)),
    savedLink.trans link,
    fun address frameSeparate linkSeparate =>
      (outside address frameSeparate linkSeparate).trans (congrFun mem address), finalFloats.trans floats⟩

/-- An optimized jump lands at a label, then resumes the following row
with no assumption about the previous lexical store. -/
theorem checked_rv64_compacted_jump_step
    (valid : validateFrames rows labels entries owner post certificate = true)
    (lookup : rows[pc]? = some (.jump label))
    (linked : labels label = some target) (handler : rows[target]? = some (.label label))
    (owned : owner pc = some active) (before : certificate.holds pc source)
    (stack : CheckedGuardedFrames rows labels owner certificate active frames)
    (state : Rv64.Sem.St) (base : Int) (fallback : Nat → Int) (memory : Mach)
    (registers : Rv64.Sem.Corr fr false memory state)
    (atRow : state.pc = rv64ChunkOffset (compactSelectedRows rows) pc) :
    ScopedFramePath rows labels scratch frames pc source (target + 1) source ∧
    owner (target + 1) = some active ∧ certificate.holds (target + 1) source ∧
    ∃ final, PreviousSlotStoreAgrees (rv64CompactedPrior rows (target + 1)) memory ∧
      Rv64.Sem.Steps base (rv64CompactedScopedText rows labels fallback) state final ∧
      final.pc = rv64ChunkOffset (compactSelectedRows rows) (target + 1) ∧
      Rv64.Sem.Corr fr false memory final ∧ Rv64.Sem.FramePreserved fr state final := by
  have frameValid : validateGuardedFrameProgram rows labels entries owner post certificate = true := by
    simp only [validateFrames, Bool.and_eq_true] at valid
    exact valid.1
  have unscoped : sourceRow labels pc (.jump label) source = .next target source := by
    simp [sourceRow, jump, linked]
  have targetOwner := (local_edge_topology (guarded_frame_lookup frameValid lookup).1 unscoped).2.trans owned
  have step : sourceFrameStepC (program rows labels) pc scratch source frames = (.next target source, frames) := by
    simp [sourceFrameStepC, program, lookup, Vesper.CodegenFailScope.sourceScopedFrameRow,
      Vesper.CodegenFailScope.sourceRowC, unscoped, Vesper.CodegenControlFlow.Calls.advanceFrame]
  have targetFacts := (checked_scoped_guarded_frames_preserved valid owned before stack step).2.1
  obtain ⟨labelStep, nextOwner, facts⟩ := rv64_compacted_label_source valid handler targetOwner
    targetFacts stack (scratch := scratch)
  let chunks := compactSelectedRows rows
  have selected : chunks[pc]? = some [.jmp label] := by
    dsimp only [chunks]
    rw [compactSelectedRows, compactSelectedRows_lookup lookup]
    change some (scanSlotReloads (rv64CompactedPrior rows pc) [.jmp label]).2 = _
    rw [scan_slot_reload_control _ (M.jmp label) (by intro _ _ impossible; cases impossible)]
  obtain ⟨leading, trailing, size, layout⟩ := rv64CompactedScopedText_row lookup selected labels fallback
  have rowCode : rv64CompactedRowCode rows chunks labels fallback (.jump label) [.jmp label] pc =
      [.jal Rv64.zero (rv64ChunkOffset chunks target - state.pc)] := by
    change [Rv64.Inst.jal Rv64.zero (_ - 4 * (0 : Nat))] = _
    simp [rv64ScopedAddress, linked, atRow, chunks]
  rw [rowCode] at layout
  obtain ⟨_, final, ran, targetPc, corr, preserved⟩ :=
    rv64_jal_in_layout state base (rv64ChunkOffset chunks target) _ leading trailing
      (atRow.trans size.symm) registers layout
  obtain ⟨labelOffset, ready⟩ := rv64_compacted_label_entry handler memory
  exact ⟨.step step (.step labelStep .refl), nextOwner, facts, final, ready, ran,
    targetPc.trans labelOffset.symm, corr, preserved⟩

/-- A compacted zero branch uses either its retained load or the value
already held in the register. The taken edge resumes after its target label. -/
theorem checked_rv64_compacted_branch_step
    (valid : validateFrames rows labels entries owner post certificate = true)
    (lookup : rows[pc]? = some (.branchZero condition label))
    (linked : labels label = some target) (handler : rows[target]? = some (.label label))
    (owned : owner pc = some active) (before : certificate.holds pc source)
    (stack : CheckedGuardedFrames rows labels owner certificate active frames)
    (fr : Rv64.Sem.Frame) (frameOk : fr.Ok) (negFlips : Rv64.Sem.FNegFlips)
    (state : Rv64.Sem.St) (base : Int) (fallback : Nat → Int) (memory : Mach)
    (registers : Rv64.Sem.Corr fr false memory state) (related : Rel source memory)
    (ready : PreviousSlotStoreAgrees (rv64CompactedPrior rows pc) memory)
    (slot : fr.Valid (.slot condition)) (atRow : state.pc = rv64ChunkOffset (compactSelectedRows rows) pc) :
    let next := if source (.slot condition) = 0 then target + 1 else pc + 1
    ScopedFramePath rows labels scratch frames pc source next source ∧
    owner next = some active ∧ certificate.holds next source ∧
    ∃ after final, Rel source after ∧ PreviousSlotStoreAgrees (rv64CompactedPrior rows next) after ∧
      Rv64.Sem.Steps base (rv64CompactedScopedText rows labels fallback) state final ∧
      final.pc = rv64ChunkOffset (compactSelectedRows rows) next ∧
      Rv64.Sem.Corr fr false after final ∧ Rv64.Sem.FramePreserved fr state final := by
  let row := Lir.branchZero condition label
  let chunks := compactSelectedRows rows
  let load := M.ld .r0 (.slot condition)
  let prior := rv64CompactedPrior rows pc
  let loadOps := compactSlotReloadsFrom prior [load]
  let ops := loadOps ++ [.bz label]
  have scan : scanSlotReloads prior (select row) = (some (.bz label), ops) := by
    change scanSlotReloads prior ([load] ++ [.bz label]) = _
    rw [scanSlotReloads_append]
    dsimp only
    rw [scan_slot_reload_control _ (M.bz label) (by intro _ _ impossible; cases impossible)]
    rfl
  have selected : chunks[pc]? = some ops := by
    dsimp only [chunks]
    rw [compactSelectedRows, compactSelectedRows_lookup lookup]
    change some (scanSlotReloads prior (select row)).2 = _
    rw [scan]
  have frameValid : validateGuardedFrameProgram rows labels entries owner post certificate = true := by
    simp only [validateFrames, Bool.and_eq_true] at valid
    exact valid.1
  let branchNext := if source (.slot condition) = 0 then target else pc + 1
  have unscoped : sourceRow labels pc row source = .next branchNext source := by
    by_cases zero : source (.slot condition) = 0 <;> simp [row, branchNext, sourceRow, zero, jump, linked]
  have nextOwner := (local_edge_topology (guarded_frame_lookup frameValid lookup).1 unscoped).2.trans owned
  have branchStep : sourceFrameStepC (program rows labels) pc scratch source frames =
      (.next branchNext source, frames) := by
    simp [sourceFrameStepC, program, lookup, Vesper.CodegenFailScope.sourceScopedFrameRow,
      Vesper.CodegenFailScope.sourceRowC, unscoped, Vesper.CodegenControlFlow.Calls.advanceFrame, row]
  have branchFacts := (checked_scoped_guarded_frames_preserved valid owned before stack branchStep).2.1
  obtain ⟨leading, trailing, size, layout⟩ := rv64CompactedScopedText_row lookup selected labels fallback
  let lab := fun label => ((labels label).map (rv64ChunkOffset chunks)).getD (fallback label)
    - rv64ChunkOffset chunks pc
  let loadCode := Rv64.Sem.code lab (loadOps.flatMap Rv64.emit)
  let after := setReg memory .r0 (memory.mem (.slot condition))
  have agrees : Rel source after := related
  have loadSuccess : run loadOps memory = .ok after :=
    (compactSlotReloadsFrom_sound [load] prior memory ready).trans rfl
  have loadSafe : Rv64.Sem.R2Ok false loadOps ∧ Rv64.Sem.HeapOk fr loadOps memory := by
    by_cases skip : dropsSlotReload prior load = true <;>
      simp [loadOps, compactSlotReloadsFrom, scanSlotReloads, skip, load,
        Rv64.Sem.HeapOk, Rv64.Sem.HeapIdx, Rv64.Sem.needs2]
  obtain ⟨localLoaded, ranLoad, localPc, loadCorr, loadPreserved⟩ :=
    Rv64.Sem.run_sim_keeps_header fr frameOk negFlips loadOps (base + 4 * leading.length) lab false
      memory after (Rv64.Sem.setPc state 0)
      (fun op member => by
        have same : op = load := List.mem_singleton.mp (compactSlotReloadsFrom_mem member)
        subst op
        exact ⟨trivial, slot, trivial⟩)
      loadSafe.1 loadSafe.2 (registers.setPc 0) rfl loadSuccess
  let loaded := Rv64.Sem.setPc localLoaded (localLoaded.pc + 4 * leading.length)
  let branch := Rv64.Inst.branch .bne Rv64.a0 Rv64.zero 8
  let offset := rv64ChunkOffset chunks target -
    (rv64ChunkOffset chunks pc + 4 * (loadOps.flatMap Rv64.emit).length + 4)
  let jumpInst := Rv64.Inst.jal Rv64.zero offset
  have rowCode : rv64CompactedRowCode rows chunks labels fallback row ops pc =
      loadCode ++ [branch, jumpInst] := by
    change Rv64.Sem.code lab (ops.flatMap Rv64.emit) = _
    rw [show ops = loadOps ++ [M.bz label] from rfl, List.flatMap_append, Rv64.Sem.code_append]
    apply congrArg (List.append loadCode)
    have displacement : lab label - 4 * (loadOps.flatMap Rv64.emit).length - 4 * (1 : Nat) =
        offset := by
      simp only [lab, linked, Option.map_some, Option.getD_some, offset]
      omega
    change [branch, .jal Rv64.zero (lab label - 4 * (loadOps.flatMap Rv64.emit).length - 4 * (1 : Nat))] = _
    rw [displacement]
  have whole : rv64CompactedScopedText rows labels fallback =
      (leading ++ loadCode) ++ ([branch, jumpInst] ++ trailing) := by
    rw [layout, rowCode]
    simp only [List.append_assoc]
  have start : Rv64.Sem.setPc (Rv64.Sem.setPc state 0) (0 + 4 * leading.length) = state := by
    rw [Rv64.Sem.setPc_setPc, Int.zero_add, size, ← atRow, Rv64.Sem.setPc_self]
  have loadedRun : Rv64.Sem.Steps base (rv64CompactedScopedText rows labels fallback) state loaded := by
    have relocated := ranLoad.shift leading
    rw [Rv64.Sem.setPc_pc, start] at relocated
    rw [whole]
    exact relocated.append _
  have loadedPc : loaded.pc = 4 * (leading ++ loadCode).length := by
    change localLoaded.pc + 4 * leading.length = _
    have loadSize : localLoaded.pc = (4 : Int) * loadCode.length := localPc
    rw [loadSize, List.length_append, Int.natCast_add, Int.mul_add, Int.add_comm]
  have fetchBranch : Rv64.Sem.fetch (rv64CompactedScopedText rows labels fallback) loaded.pc = some branch :=
    rv64_fetch_span whole (k := 0) (by simpa using loadedPc) rfl
  have fetchJump : Rv64.Sem.fetch (rv64CompactedScopedText rows labels fallback) (loaded.pc + 4) = some jumpInst :=
    rv64_fetch_span whole (k := 1) (by rw [loadedPc]; omega) rfl
  have boolean : InRange .bool (source (.slot condition)) :=
    (guarded_frame_node_operands (guarded_frame_lookup frameValid lookup).2 before).1
  have encoded : enc (source (.slot condition)) = source (.slot condition) := by
    rcases boolean with ⟨low, high⟩
    simp only [Kind.lo, Kind.hi] at low high
    exact Int.emod_eq_of_lt low (by unfold W; omega)
  have conditionValue : Rv64.Sem.rx loaded Rv64.a0 = source (.slot condition) := by
    simpa [loaded, after, setReg, related (.slot condition), encoded, Rv64.a0] using loadCorr.r0
  have nextOffset := rv64_compacted_nextOffset selected
  have rowBytes : (4 : Int) * (ops.flatMap Rv64.emit).length =
      4 * loadCode.length + 8 := by
    change (4 : Int) * ((loadOps ++ [M.bz label]).flatMap Rv64.emit).length = _
    simp [List.flatMap_append, loadCode, Rv64.Sem.code_length, Rv64.emit, Rv64.branchTo, Int.mul_add]
  have branchAddress : loaded.pc = rv64ChunkOffset chunks pc + 4 * (loadOps.flatMap Rv64.emit).length := by
    have length : loadCode.length = (loadOps.flatMap Rv64.emit).length := Rv64.Sem.code_length _ _
    rw [loadedPc, List.length_append, Int.natCast_add, Int.mul_add, size, length]
  have finish (final : Rv64.Sem.St)
      (ran : Rv64.Sem.Steps base (rv64CompactedScopedText rows labels fallback) loaded final)
      (rx : ∀ r, Rv64.Sem.rx final r = Rv64.Sem.rx loaded r) (mem : final.mem = loaded.mem) :
      Rv64.Sem.Corr fr false after final ∧ Rv64.Sem.FramePreserved fr state final := by
    obtain ⟨words, memWords⟩ := (loadedRun.trans ran).preserves_words registers.words registers.mwords
    exact ⟨⟨words, memWords, (rx _).trans loadCorr.sp, (rx _).trans loadCorr.s0,
      fun loc h => (congrFun mem _).trans (loadCorr.frame loc h),
      (rx _).trans loadCorr.r0, (rx _).trans loadCorr.r1, by simp⟩,
      ⟨loadPreserved.header.trans ⟨rx _, rx _, congrFun mem _, congrFun mem _⟩,
        fun address separate => (congrFun mem _).trans (loadPreserved.outside address separate)⟩⟩
  by_cases zero : source (.slot condition) = 0
  · have toLabel : sourceFrameStepC (program rows labels) pc scratch source frames =
        (.next target source, frames) := by simpa only [branchNext, zero, ite_true] using branchStep
    have targetOwner : owner target = some active := by
      simpa only [branchNext, zero, ite_true] using nextOwner
    have targetFacts : certificate.holds target source := by
      simpa only [branchNext, zero, ite_true] using branchFacts
    obtain ⟨labelStep, handlerOwner, facts⟩ :=
      rv64_compacted_label_source valid handler targetOwner targetFacts stack (scratch := scratch)
    let jumping := Rv64.Sem.setPc loaded (loaded.pc + 4)
    let final := Rv64.Sem.setPc (Rv64.Sem.wx jumping Rv64.zero (base + jumping.pc + 4))
      (rv64ChunkOffset chunks target)
    have fall : Rv64.Sem.exec base branch loaded = some jumping := by
      simp [branch, jumping, Rv64.Sem.exec, Rv64.Sem.bcond, conditionValue, Rv64.zero, zero]
    have jumpRun : Rv64.Sem.exec base jumpInst jumping = some final := by
      simp [jumpInst, offset, jumping, final, Rv64.Sem.exec, branchAddress]
    have controls := Rv64.Sem.Steps.step loaded jumping final branch fetchBranch fall
      (.step _ _ _ jumpInst fetchJump jumpRun (.refl _))
    have rx (r : Nat) : Rv64.Sem.rx final r = Rv64.Sem.rx loaded r := by
      by_cases zeroReg : r = 0 <;> simp [final, jumping, Rv64.Sem.rx, Rv64.Sem.wx, Rv64.Sem.setPc, Rv64.zero, zeroReg]
    obtain ⟨corr, preserved⟩ := finish final controls rx rfl
    obtain ⟨labelOffset, nextReady⟩ := rv64_compacted_label_entry handler after
    simp only [zero, ite_true]
    exact ⟨.step toLabel (.step labelStep .refl), handlerOwner, facts, after, final, agrees, nextReady,
      loadedRun.trans controls, labelOffset.symm, corr, preserved⟩
  · let final := Rv64.Sem.setPc loaded (loaded.pc + 8)
    have taken : Rv64.Sem.exec base branch loaded = some final := by
      simp [branch, final, Rv64.Sem.exec, Rv64.Sem.bcond, conditionValue, Rv64.zero, zero]
    have controls := Rv64.Sem.Steps.step loaded final final branch fetchBranch taken (.refl _)
    obtain ⟨corr, preserved⟩ := finish final controls (fun _ => rfl) rfl
    have nextReady : PreviousSlotStoreAgrees (rv64CompactedPrior rows (pc + 1)) after := by
      rw [rv64_compactedPrior_next lookup, scan]
      intro _ _ impossible
      cases impossible
    have pcFinal : final.pc = rv64ChunkOffset chunks (pc + 1) := by
      change loaded.pc + 8 = _
      have length : loadCode.length = (loadOps.flatMap Rv64.emit).length := Rv64.Sem.code_length _ _
      have nextEq : rv64ChunkOffset chunks (pc + 1) =
          rv64ChunkOffset chunks pc + (4 * loadCode.length + 8) :=
        nextOffset.trans (congrArg (fun n => rv64ChunkOffset chunks pc + n) rowBytes)
      rw [nextEq, branchAddress, length, Int.add_assoc]
    simp only [zero, ite_false]
    exact ⟨.step (by simpa only [branchNext, zero, ite_false] using branchStep) .refl,
      by simpa only [branchNext, zero, ite_false] using nextOwner,
      by simpa only [branchNext, zero, ite_false] using branchFacts,
      after, final, agrees, nextReady, loadedRun.trans controls, pcFinal, corr, preserved⟩

/-- A compacted trace may interleave successful data prefixes, local
control transfers, and caught failures whose destinations are handler labels. -/
inductive Rv64CompactedTrace (rows : List Lir) (labels : Vesper.CodegenControlFlow.Labels)
    (fr : Rv64.Sem.Frame) : Nat → Store → Nat → Store → Prop where
  | refl : Rv64CompactedTrace rows labels fr pc source pc source
  | dataPrefix : Rv64DataPrefix rows fr pc source segment middle →
      Rv64CompactedTrace rows labels fr (pc + segment.length) middle stop updated →
      Rv64CompactedTrace rows labels fr pc source stop updated
  | label : rows[pc]? = some (.label label) →
      Rv64CompactedTrace rows labels fr (pc + 1) source stop updated →
      Rv64CompactedTrace rows labels fr pc source stop updated
  | jump : rows[pc]? = some (.jump label) → labels label = some target →
      rows[target]? = some (.label label) →
      Rv64CompactedTrace rows labels fr (target + 1) source stop updated →
      Rv64CompactedTrace rows labels fr pc source stop updated
  | branch : rows[pc]? = some (.branchZero condition label) → labels label = some target →
      rows[target]? = some (.label label) → fr.Valid (.slot condition) →
      Rv64CompactedTrace rows labels fr
        (if source (.slot condition) = 0 then target + 1 else pc + 1) source stop updated →
      Rv64CompactedTrace rows labels fr pc source stop updated
  | caught {failure : Failure} :
      rows[pc]? = some row → DataRow row → lirStep row source = .abort failure →
      (scopeAt (fun index => rows[index]?) pc).target failure = some label →
      labels label = some target → rows[target]? = some (.label label) →
      (∀ i ∈ select row, Rv64.Sem.Fits fr i) → Rv64.Sem.RowHeap fr row source →
      Rv64CompactedTrace rows labels fr (target + 1) source stop updated →
      Rv64CompactedTrace rows labels fr pc source stop updated

theorem Rv64CompactedTrace.simulates
    (valid : validateFrames rows labels entries owner post certificate = true)
    (trace : Rv64CompactedTrace rows labels fr pc source stop updated)
    (owned : owner pc = some active) (before : certificate.holds pc source)
    (stack : CheckedGuardedFrames rows labels owner certificate active frames)
    (frameOk : fr.Ok) (negFlips : Rv64.Sem.FNegFlips)
    (state : Rv64.Sem.St) (base : Int) (fallback : Nat → Int) (memory : Mach)
    (registers : Rv64.Sem.Corr fr false memory state) (related : Rel source memory)
    (ready : PreviousSlotStoreAgrees (rv64CompactedPrior rows pc) memory)
    (atRow : state.pc = rv64ChunkOffset (compactSelectedRows rows) pc) :
    ScopedFramePath rows labels scratch frames pc source stop updated ∧
    owner stop = some active ∧ certificate.holds stop updated ∧
    ∃ after final, Rel updated after ∧ PreviousSlotStoreAgrees (rv64CompactedPrior rows stop) after ∧
      Rv64.Sem.Steps base (rv64CompactedScopedText rows labels fallback) state final ∧
      final.pc = rv64ChunkOffset (compactSelectedRows rows) stop ∧
      Rv64.Sem.Corr fr false after final ∧ Rv64.Sem.FramePreserved fr state final := by
  induction trace generalizing state memory with
  | refl =>
    exact ⟨.refl, owned, before, memory, state, related, ready, .refl _, atRow, registers,
      ⟨rfl, rfl, rfl, rfl⟩, fun _ _ => rfl⟩
  | dataPrefix prefixTrace _ ih =>
    obtain ⟨firstPath, ownerNext, nextFacts, middleMem, middleState, agrees, nextReady, first,
        nextPc, nextCorr, firstPreserved⟩ :=
      checked_rv64_compacted_data_prefix valid prefixTrace owned before stack frameOk negFlips
        state base fallback memory registers related ready atRow (scratch := scratch)
    obtain ⟨restPath, ownerStop, stopFacts, after, final, finalRel, finalReady, rest, finalPc,
        finalCorr, restPreserved⟩ := ih ownerNext nextFacts middleState middleMem nextCorr agrees nextReady nextPc
    exact ⟨firstPath.trans restPath, ownerStop, stopFacts, after, final, finalRel, finalReady,
      first.trans rest, finalPc, finalCorr, firstPreserved.trans restPreserved⟩
  | label lookup _ ih =>
    obtain ⟨labelStep, nextOwner, facts⟩ :=
      rv64_compacted_label_source valid lookup owned before stack (scratch := scratch)
    obtain ⟨sameAddress, nextReady⟩ := rv64_compacted_label_entry lookup memory
    obtain ⟨path, rest⟩ := ih nextOwner facts state memory registers related nextReady (atRow.trans sameAddress.symm)
    exact ⟨.step labelStep path, rest⟩
  | jump lookup linked handler _ ih =>
    obtain ⟨firstPath, ownerNext, nextFacts, middleState, nextReady, first, nextPc, nextCorr, firstPreserved⟩ :=
      checked_rv64_compacted_jump_step valid lookup linked handler owned before stack state base fallback
        memory registers atRow (scratch := scratch)
    obtain ⟨restPath, ownerStop, stopFacts, after, final, finalRel, finalReady, rest, finalPc,
        finalCorr, restPreserved⟩ := ih ownerNext nextFacts middleState memory nextCorr related nextReady nextPc
    exact ⟨firstPath.trans restPath, ownerStop, stopFacts, after, final, finalRel, finalReady,
      first.trans rest, finalPc, finalCorr, firstPreserved.trans restPreserved⟩
  | branch lookup linked handler slot _ ih =>
    obtain ⟨firstPath, ownerNext, nextFacts, middleMem, middleState, agrees, nextReady, first,
        nextPc, nextCorr, firstPreserved⟩ :=
      checked_rv64_compacted_branch_step valid lookup linked handler owned before stack fr frameOk negFlips
        state base fallback memory registers related ready slot atRow (scratch := scratch)
    obtain ⟨restPath, ownerStop, stopFacts, after, final, finalRel, finalReady, rest, finalPc,
        finalCorr, restPreserved⟩ := ih ownerNext nextFacts middleState middleMem nextCorr agrees nextReady nextPc
    exact ⟨firstPath.trans restPath, ownerStop, stopFacts, after, final, finalRel, finalReady,
      first.trans rest, finalPc, finalCorr, firstPreserved.trans restPreserved⟩
  | caught lookup data failed caught linked handler fits heap _ ih =>
    obtain ⟨firstPath, ownerNext, nextFacts, middleMem, middleState, agrees, nextReady, first,
        nextPc, nextCorr, _, firstPreserved⟩ :=
      checked_rv64_compacted_caught_step valid lookup data failed caught linked handler owned before stack
        fr frameOk negFlips state base fallback memory registers related ready fits heap atRow (scratch := scratch)
    obtain ⟨restPath, ownerStop, stopFacts, after, final, finalRel, finalReady, rest, finalPc,
        finalCorr, restPreserved⟩ := ih ownerNext nextFacts middleState middleMem nextCorr agrees nextReady nextPc
    exact ⟨firstPath.trans restPath, ownerStop, stopFacts, after, final, finalRel, finalReady,
      first.trans rest, finalPc, finalCorr, firstPreserved.trans restPreserved⟩

/-- Source execution where individual steps may choose fresh frame scratch
and may push or pop a saved continuation. -/
inductive ScopedCallPath (rows : List Lir) (labels : Vesper.CodegenControlFlow.Labels) :
    Nat → Store → List (Vesper.CodegenControlFlow.Calls.Frame Store) →
    Nat → Store → List (Vesper.CodegenControlFlow.Calls.Frame Store) → Prop where
  | refl : ScopedCallPath rows labels pc source frames pc source frames
  | step : sourceFrameStepC (program rows labels) pc scratch source frames = (.next next updated, nextFrames) →
      ScopedCallPath rows labels next updated nextFrames stop final finalFrames →
      ScopedCallPath rows labels pc source frames stop final finalFrames

theorem ScopedCallPath.trans
    (first : ScopedCallPath rows labels pc source frames middle output middleFrames)
    (second : ScopedCallPath rows labels middle output middleFrames stop updated finalFrames) :
    ScopedCallPath rows labels pc source frames stop updated finalFrames := by
  induction first with
  | refl => exact second
  | step sourceStep _ ih => exact .step sourceStep (ih second)

theorem ScopedFramePath.toCallPath
    (path : ScopedFramePath rows labels scratch frames pc source stop updated) :
    ScopedCallPath rows labels pc source frames stop updated frames := by
  induction path with
  | refl => exact .refl
  | step sourceStep _ ih => exact .step sourceStep ih

/-- A balanced optimized body can change its source stack internally.
Its active frame and all higher addresses outside its own words survive. -/
def Rv64CompactedBodyExecution (rows : List Lir) (labels : Vesper.CodegenControlFlow.Labels)
    (owner : Nat → Option Nat) (certificate : Vesper.CodegenFlowValidation.VariantFacts.VariantCertificate) (active : Nat)
    (frames : List (Vesper.CodegenControlFlow.Calls.Frame Store))
    (fr : Rv64.Sem.Frame) (base : Int) (fallback : Nat → Int)
    (pc : Nat) (source : Store) (stop : Nat) (updated : Store) : Prop :=
  ∀ (memory : Mach) (state : Rv64.Sem.St),
    owner pc = some active → certificate.holds pc source →
    CheckedGuardedFrames rows labels owner certificate active frames →
    Rel source memory → Rv64.Sem.Corr fr false memory state →
    PreviousSlotStoreAgrees (rv64CompactedPrior rows pc) memory →
    state.pc = rv64ChunkOffset (compactSelectedRows rows) pc →
    ScopedCallPath rows labels pc source frames stop updated frames ∧
    owner stop = some active ∧ certificate.holds stop updated ∧
    ∃ after final, Rel updated after ∧ PreviousSlotStoreAgrees (rv64CompactedPrior rows stop) after ∧
      Rv64.Sem.Steps base (rv64CompactedScopedText rows labels fallback) state final ∧
      final.pc = rv64ChunkOffset (compactSelectedRows rows) stop ∧
      Rv64.Sem.Corr fr false after final ∧ Rv64.Sem.ActiveFramePreserved fr state final

theorem Rv64CompactedBodyExecution.ofLocal
    (valid : validateFrames rows labels entries owner post certificate = true)
    (trace : Rv64CompactedTrace rows labels fr pc source stop updated)
    (frameOk : fr.Ok) (negFlips : Rv64.Sem.FNegFlips) :
    Rv64CompactedBodyExecution rows labels owner certificate active frames fr base fallback pc source stop updated := by
  intro memory state owned facts stack related corr ready atRow
  obtain ⟨path, owned, facts, after, final, related, ready, run, atStop, corr, kept⟩ :=
    trace.simulates valid owned facts stack frameOk negFlips state base fallback memory corr related ready atRow
      (scratch := source)
  exact ⟨path.toCallPath, owned, facts, after, final, related, ready, run, atStop, corr, kept.active⟩

theorem Rv64CompactedBodyExecution.trans
    (first : Rv64CompactedBodyExecution rows labels owner certificate active frames fr base fallback
      pc source middle output)
    (second : Rv64CompactedBodyExecution rows labels owner certificate active frames fr base fallback
      middle output stop updated) :
    Rv64CompactedBodyExecution rows labels owner certificate active frames fr base fallback pc source stop updated := by
  intro memory state owned facts stack related corr ready atRow
  obtain ⟨path, owned, facts, intermediate, middleState, related, ready, run, atMiddle, corr, kept⟩ :=
    first memory state owned facts stack related corr ready atRow
  obtain ⟨rest, owned, facts, after, final, related, ready, ran, atStop, corr, preserved⟩ :=
    second intermediate middleState owned facts stack related corr ready atMiddle
  exact ⟨path.trans rest, owned, facts, after, final, related, ready, run.trans ran, atStop, corr,
    kept.trans preserved⟩

/-- An optimized callee trace, including successful recovery from caught
failures, returns to the compacted caller address stored at entry. -/
theorem checked_rv64_compacted_trace_then_return
    (valid : validateFrames rows labels entries owner post certificate = true)
    (call : rows[callPc]? = some (.call label)) (linked : labels label = some entry)
    (summary : entries entry = some info) (callerFacts : certificate.holds callPc caller)
    (trace : Rv64CompactedTrace rows labels fr pc source returnPc callee) (ret : rows[returnPc]? = some .ret)
    (owned : owner pc = some entry) (before : certificate.holds pc source)
    (stack : CheckedGuardedFrames rows labels owner certificate entry (⟨callPc + 1, caller⟩ :: frames))
    (frameOk : fr.Ok) (negFlips : Rv64.Sem.FNegFlips) (base : Int) (fallback : Nat → Int)
    (memory : Mach) (entered : Rv64.Sem.St)
    (related : Rel source memory) (registers : Rv64.Sem.Corr fr false memory entered)
    (ready : PreviousSlotStoreAgrees (rv64CompactedPrior rows pc) memory)
    (atRow : entered.pc = rv64ChunkOffset (compactSelectedRows rows) pc)
    (stackWord : fr.sp + 8 * fr.words + 16 < W)
    (baseAligned : base % 2 = 0)
    (linkWord : Rv64.Sem.Word (base + rv64ChunkOffset (compactSelectedRows rows) (callPc + 1)))
    (entryLink : entered.mem (fr.sp + 8 * fr.words + 8) =
      base + rv64ChunkOffset (compactSelectedRows rows) (callPc + 1)) :
    ScopedFramePath rows labels scratch (⟨callPc + 1, caller⟩ :: frames) pc source returnPc callee ∧
    ∃ resumed final,
      Rv64.Sem.Steps base (rv64CompactedScopedText rows labels fallback) entered final ∧
      sourceFrameStepC (program rows labels) returnPc scratch callee (⟨callPc + 1, caller⟩ :: frames) =
        (.next (callPc + 1) resumed, frames) ∧
      certificate.holds (callPc + 1) resumed ∧
      final.pc = rv64ChunkOffset (compactSelectedRows rows) (callPc + 1) ∧
      Rv64.Sem.rx final Rv64.sp = fr.sp + 8 * fr.words + 16 ∧
      Rv64.Sem.rx final Rv64.s0 = entered.mem (fr.sp + 8 * fr.words) ∧
      Rv64.Sem.rx final Rv64.ra = base + rv64ChunkOffset (compactSelectedRows rows) (callPc + 1) ∧
      (∀ loc, fr.Valid loc → final.mem (fr.addr loc) = enc (callee loc)) ∧
      (∀ address, (∀ loc, fr.Valid loc → address ≠ fr.addr loc) →
        final.mem address = entered.mem address) := by
  have frameValid : validateGuardedFrameProgram rows labels entries owner post certificate = true := by
    simp only [validateFrames, Bool.and_eq_true] at valid
    exact valid.1
  obtain ⟨path, returnOwner, facts, after, returning, returnedRel, _, ran, returnAddress, corr, preserved⟩ :=
    trace.simulates valid owned before stack frameOk negFlips entered base fallback memory registers
      related ready atRow (scratch := scratch)
  have selected := rv64_compacted_control_selected ret (show select .ret = [.leave] from rfl)
    (by intro _ _ impossible; cases impossible)
  obtain ⟨leading, trailing, size, layout⟩ := rv64CompactedScopedText_row ret selected labels fallback
  have aligned : (base + rv64ChunkOffset (compactSelectedRows rows) (callPc + 1)) % 2 = 0 := by
    have := rv64_chunkOffset_aligned (compactSelectedRows rows) (callPc + 1)
    omega
  obtain ⟨resumed, final, run, resumeStep, finalFacts, nextPc, sp, fp, ra, mem, outside⟩ :=
    rv64_body_then_return_at frameValid call linked summary callerFacts ret frameOk base _ _
      (rv64CompactedScopedText rows labels fallback) ⟨leading, trailing, size, layout⟩
      entered returning after returnOwner facts returnedRel corr ran returnAddress preserved.header
      (fun _ => True) (fun address _ separate => preserved.outside address separate)
      stackWord aligned linkWord entryLink
  have returnStep : sourceFrameStepC (program rows labels) returnPc scratch callee
      (⟨callPc + 1, caller⟩ :: frames) = (.next (callPc + 1) resumed, frames) := by
    simp [sourceFrameStepC, program, ret, Vesper.CodegenFailScope.sourceScopedFrameRow,
      Vesper.CodegenFailScope.sourceRowC, sourceRow, Vesper.CodegenControlFlow.Calls.advanceFrame, resumeStep]
  exact ⟨path, resumed, final, run, returnStep, finalFacts, nextPc, sp, fp, ra, mem,
    fun address separate => outside address trivial separate⟩

private theorem rv64_compacted_control_ready
    (lookup : rows[pc]? = some row) (selects : select row = [op])
    (kept : ∀ r n, op ≠ .ld r (.slot n)) (notStore : ∀ r n, op ≠ .st (.slot n) r)
    (memory : Mach) : PreviousSlotStoreAgrees (rv64CompactedPrior rows (pc + 1)) memory := by
  rw [rv64_compactedPrior_next lookup, selects, scan_slot_reload_control _ _ kept]
  intro slot reg same
  exact (notStore reg slot (Option.some.inj same)).elim

/-- A compacted far call, callee trace with handlers, and return execute in
one text. The caller's aliased words reflect the callee result and private
words and saved header remain intact. -/
theorem checked_rv64_compacted_call_round_trip
    {words : Nat}
    (valid : validateFrames rows labels entries owner post certificate = true)
    (call : rows[pc]? = some (.call label)) (linked : labels label = some callee)
    (calleeLabel : rows[callee]? = some (.label label))
    (entry : rows[callee + 1]? = some (.enter words)) (summary : entries callee = some info)
    (owned : owner pc = some active) (before : certificate.holds pc caller)
    (framesChecked : CheckedGuardedFrames rows labels owner certificate active frames)
    (fr : Rv64.Sem.Frame) (frameOk : fr.Ok) (negFlips : Rv64.Sem.FNegFlips)
    (trace : Rv64CompactedTrace rows labels fr (callee + 1 + 1)
      (enterFrame scratch (callInput scratch caller)) returnPc returned)
    (ret : rows[returnPc]? = some .ret)
    (state : Rv64.Sem.St) (base stack : Int) (fallback : Nat → Int)
    (atCall : state.pc = rv64ChunkOffset (compactSelectedRows rows) pc)
    (baseAligned : base % 2 = 0)
    (targetWord : Rv64.Sem.Word (base + rv64ChunkOffset (compactSelectedRows rows) callee))
    (linkWord : Rv64.Sem.Word (base + rv64ChunkOffset (compactSelectedRows rows) (pc + 1)))
    (reachable : let hi := Rv64.hiOf (rv64ChunkOffset (compactSelectedRows rows) callee - state.pc);
      -2 ^ 19 ≤ hi ∧ hi < 2 ^ 19)
    (stackRegister : Rv64.Sem.rx state Rv64.sp = stack)
    (stackWord : stack < W) (stackAligned : stack % 8 = 0)
    (frameWords : fr.words = words) (frameLayout : fr.sp + 8 * fr.words + 16 = stack)
    (registerWords : ∀ r, Rv64.Sem.Word (state.x r))
    (memoryWords : ∀ address, Rv64.Sem.Word (state.mem address))
    (localWords : ∀ n, fr.Valid (.slot n) →
      state.mem (fr.addr (.slot n)) = enc (scratch (.slot n)))
    (outgoingWords : ∀ n, fr.Valid (.out n) →
      state.mem (fr.addr (.out n)) = enc (scratch (.out n)))
    (callerFrame : Rv64.Sem.Frame) (callerFrameOk : callerFrame.Ok)
    (callerSp : callerFrame.sp = stack)
    (callerFp : Rv64.Sem.rx state Rv64.s0 = callerFrame.sp + 8 * callerFrame.words)
    (sharedArgs : fr.inWords = callerFrame.out)
    (sharedHeap : fr.heapWords = callerFrame.heapWords)
    (callerMemory : ∀ loc, callerFrame.Valid loc →
      state.mem (callerFrame.addr loc) = enc (caller loc)) :
    let saved : List (Vesper.CodegenControlFlow.Calls.Frame Store) := ⟨pc + 1, caller⟩ :: frames
    sourceFrameStepC (program rows labels) pc scratch caller frames =
      (.next callee (callInput scratch caller), saved) ∧
    ScopedFramePath rows labels scratch saved callee (callInput scratch caller) returnPc returned ∧
    ∃ resumed final,
      sourceFrameStepC (program rows labels) returnPc scratch returned saved = (.next (pc + 1) resumed, frames) ∧
      owner (pc + 1) = some active ∧ certificate.holds (pc + 1) resumed ∧
      Rv64.Sem.Steps base (rv64CompactedScopedText rows labels fallback) state final ∧
      final.pc = rv64ChunkOffset (compactSelectedRows rows) (pc + 1) ∧
      Rv64.Sem.rx final Rv64.ra = base + rv64ChunkOffset (compactSelectedRows rows) (pc + 1) ∧
      Rv64.Sem.ActiveFramePreserved callerFrame state final ∧
      ∃ memory, Rel resumed memory ∧ Rv64.Sem.Corr callerFrame false memory final ∧
        PreviousSlotStoreAgrees (rv64CompactedPrior rows (pc + 1)) memory := by
  have stackSpace : 16 + (words : Int) * 8 ≤ stack := by have := frameOk.nonneg; omega
  obtain ⟨callStep, entryPath, ownerNext, entryFacts, saved, entered, machineEntry, entryPc, sp, fp,
      frameWord, link, outside, _⟩ :=
    checked_rv64_compacted_call_enter valid call linked calleeLabel entry owned before framesChecked
      state base stack fallback atCall baseAligned targetWord linkWord reachable stackRegister
      stackSpace stackWord stackAligned (scratch := scratch)
  let initial := enterFrame scratch (callInput scratch caller)
  let abstract : Mach := ⟨fun loc => enc (initial loc), fun r => Rv64.Sem.rx entered (Rv64.regX r)⟩
  have ⟨entryWords, entryMemory⟩ := machineEntry.preserves_words registerWords memoryWords
  have frameEq : stack - 16 = fr.sp + 8 * fr.words := by omega
  have entryMem := rv64_callee_input_memory fr callerFrame frameOk stack frameLayout callerSp
    sharedArgs sharedHeap state entered scratch caller outside localWords outgoingWords callerMemory
  have entryCorr : Rv64.Sem.Corr fr false abstract entered :=
    ⟨entryWords, entryMemory, sp.trans (by omega), fp.trans frameEq, entryMem, rfl, rfl, by simp⟩
  have ready := rv64_compacted_control_ready entry (show select (.enter words) = [.enter words] from rfl)
    (by intro _ _ impossible; cases impossible) (by intro _ _ impossible; cases impossible) abstract
  obtain ⟨bodyPath, resumed, final, run, returnStep, facts, continuation, stackRestored,
      frameRestored, savedLink, calleeMemory, outsideCallee⟩ :=
    checked_rv64_compacted_trace_then_return valid call linked summary before trace ret ownerNext entryFacts saved
      frameOk negFlips base fallback abstract entered (fun _ => rfl) entryCorr ready entryPc
      (frameLayout ▸ stackWord) baseAligned linkWord (by rw [← frameEq]; exact link)
  have output : Vesper.CodegenControlFlow.Calls.returnOutput caller returned = resumed := by
    simpa [sourceFrameStepC, program, ret, Vesper.CodegenFailScope.sourceScopedFrameRow,
      Vesper.CodegenFailScope.sourceRowC, sourceRow, Vesper.CodegenControlFlow.Calls.advanceFrame, resumeSource]
      using returnStep
  have restoredSp := stackRestored.trans (frameLayout.trans stackRegister.symm)
  have restoredFp : Rv64.Sem.rx final Rv64.s0 = Rv64.Sem.rx state Rv64.s0 :=
    frameRestored.trans (frameEq ▸ frameWord)
  obtain ⟨resumedMemory, activeFrame⟩ :=
    rv64_caller_restored_memory fr callerFrame frameOk callerFrameOk stack frameLayout callerSp
      sharedArgs sharedHeap state entered final caller returned resumed output outside
      (fun address _ separate => outsideCallee address separate)
      callerMemory calleeMemory restoredSp restoredFp
  have frameValid : validateGuardedFrameProgram rows labels entries owner post certificate = true := by
    simp only [validateFrames, Bool.and_eq_true] at valid
    exact valid.1
  obtain ⟨_, _, callerOwner, ownsCall, _, ownsContinuation⟩ := guarded_call_edge_topology frameValid call linked
  have ownerEq : callerOwner = active := Option.some.inj (ownsCall.symm.trans owned)
  have execution := machineEntry.trans run
  have ⟨finalWords, finalMemory⟩ := execution.preserves_words registerWords memoryWords
  let memory : Mach := ⟨fun loc => enc (resumed loc), fun r => Rv64.Sem.rx final (Rv64.regX r)⟩
  have corr : Rv64.Sem.Corr callerFrame false memory final :=
    ⟨finalWords, finalMemory, restoredSp.trans (stackRegister.trans callerSp.symm),
      restoredFp.trans callerFp, resumedMemory, rfl, rfl, by simp⟩
  have nextReady := rv64_compacted_control_ready call (show select (.call label) = [.call label] from rfl)
    (by intro _ _ impossible; cases impossible) (by intro _ _ impossible; cases impossible) memory
  exact ⟨callStep, entryPath.trans bodyPath, resumed, final, returnStep, ownerEq ▸ ownsContinuation,
    facts, execution, continuation, savedLink, activeFrame, memory, (fun _ => rfl), corr, nextReady⟩

theorem checked_rv64_compacted_call_execution_round_trip
    {words : Nat}
    (valid : validateFrames rows labels entries owner post certificate = true)
    (call : rows[pc]? = some (.call label)) (linked : labels label = some callee)
    (calleeLabel : rows[callee]? = some (.label label))
    (entry : rows[callee + 1]? = some (.enter words)) (summary : entries callee = some info)
    (owned : owner pc = some active) (before : certificate.holds pc caller)
    (framesChecked : CheckedGuardedFrames rows labels owner certificate active frames)
    (fr : Rv64.Sem.Frame) (frameOk : fr.Ok)
    (ret : rows[returnPc]? = some .ret)
    (state : Rv64.Sem.St) (base stack : Int) (fallback : Nat → Int)
    (body : Rv64CompactedBodyExecution rows labels owner certificate callee (⟨pc + 1, caller⟩ :: frames)
      fr base fallback (callee + 1 + 1) (enterFrame scratch (callInput scratch caller)) returnPc returned)
    (atCall : state.pc = rv64ChunkOffset (compactSelectedRows rows) pc)
    (baseAligned : base % 2 = 0)
    (targetWord : Rv64.Sem.Word (base + rv64ChunkOffset (compactSelectedRows rows) callee))
    (linkWord : Rv64.Sem.Word (base + rv64ChunkOffset (compactSelectedRows rows) (pc + 1)))
    (reachable : let hi := Rv64.hiOf (rv64ChunkOffset (compactSelectedRows rows) callee - state.pc);
      -2 ^ 19 ≤ hi ∧ hi < 2 ^ 19)
    (stackRegister : Rv64.Sem.rx state Rv64.sp = stack)
    (stackWord : stack < W) (stackAligned : stack % 8 = 0)
    (frameWords : fr.words = words) (frameLayout : fr.sp + 8 * fr.words + 16 = stack)
    (registerWords : ∀ r, Rv64.Sem.Word (state.x r))
    (memoryWords : ∀ address, Rv64.Sem.Word (state.mem address))
    (localWords : ∀ n, fr.Valid (.slot n) →
      state.mem (fr.addr (.slot n)) = enc (scratch (.slot n)))
    (outgoingWords : ∀ n, fr.Valid (.out n) →
      state.mem (fr.addr (.out n)) = enc (scratch (.out n)))
    (callerFrame : Rv64.Sem.Frame) (callerFrameOk : callerFrame.Ok)
    (callerSp : callerFrame.sp = stack)
    (callerFp : Rv64.Sem.rx state Rv64.s0 = callerFrame.sp + 8 * callerFrame.words)
    (sharedArgs : fr.inWords = callerFrame.out)
    (sharedHeap : fr.heapWords = callerFrame.heapWords)
    (callerMemory : ∀ loc, callerFrame.Valid loc →
      state.mem (callerFrame.addr loc) = enc (caller loc)) :
    let saved : List (Vesper.CodegenControlFlow.Calls.Frame Store) := ⟨pc + 1, caller⟩ :: frames
    sourceFrameStepC (program rows labels) pc scratch caller frames =
      (.next callee (callInput scratch caller), saved) ∧
    ScopedCallPath rows labels callee (callInput scratch caller) saved returnPc returned saved ∧
    ∃ resumed final,
      sourceFrameStepC (program rows labels) returnPc scratch returned saved = (.next (pc + 1) resumed, frames) ∧
      owner (pc + 1) = some active ∧ certificate.holds (pc + 1) resumed ∧
      Rv64.Sem.Steps base (rv64CompactedScopedText rows labels fallback) state final ∧
      final.pc = rv64ChunkOffset (compactSelectedRows rows) (pc + 1) ∧
      Rv64.Sem.rx final Rv64.ra = base + rv64ChunkOffset (compactSelectedRows rows) (pc + 1) ∧
      Rv64.Sem.ActiveFramePreserved callerFrame state final ∧
      ∃ memory, Rel resumed memory ∧ Rv64.Sem.Corr callerFrame false memory final ∧
        PreviousSlotStoreAgrees (rv64CompactedPrior rows (pc + 1)) memory := by
  have stackSpace : 16 + (words : Int) * 8 ≤ stack := by have := frameOk.nonneg; omega
  obtain ⟨callStep, entryPath, ownerNext, entryFacts, saved, entered, machineEntry, entryPc, sp, fp,
      frameWord, link, outside, _⟩ :=
    checked_rv64_compacted_call_enter valid call linked calleeLabel entry owned before framesChecked
      state base stack fallback atCall baseAligned targetWord linkWord reachable stackRegister
      stackSpace stackWord stackAligned (scratch := scratch)
  let initial := enterFrame scratch (callInput scratch caller)
  let abstract : Mach := ⟨fun loc => enc (initial loc), fun r => Rv64.Sem.rx entered (Rv64.regX r)⟩
  have ⟨entryWords, entryMemory⟩ := machineEntry.preserves_words registerWords memoryWords
  have frameEq : stack - 16 = fr.sp + 8 * fr.words := by omega
  have entryMem := rv64_callee_input_memory fr callerFrame frameOk stack frameLayout callerSp
    sharedArgs sharedHeap state entered scratch caller outside localWords outgoingWords callerMemory
  have entryCorr : Rv64.Sem.Corr fr false abstract entered :=
    ⟨entryWords, entryMemory, sp.trans (by omega), fp.trans frameEq, entryMem, rfl, rfl, by simp⟩
  have ready := rv64_compacted_control_ready entry (show select (.enter words) = [.enter words] from rfl)
    (by intro _ _ impossible; cases impossible) (by intro _ _ impossible; cases impossible) abstract
  have frameValid : validateGuardedFrameProgram rows labels entries owner post certificate = true := by
    simp only [validateFrames, Bool.and_eq_true] at valid
    exact valid.1
  obtain ⟨bodyPath, returnOwner, returnedFacts, after, returning, returnedRel, _, ran, returnAddress, corr,
      preserved⟩ := body abstract entered ownerNext entryFacts saved (fun _ => rfl) entryCorr ready entryPc
  have selected := rv64_compacted_control_selected ret (show select .ret = [.leave] from rfl)
    (by intro _ _ impossible; cases impossible)
  obtain ⟨leading, trailing, size, textLayout⟩ := rv64CompactedScopedText_row ret selected labels fallback
  have aligned : (base + rv64ChunkOffset (compactSelectedRows rows) (pc + 1)) % 2 = 0 := by
    have := rv64_chunkOffset_aligned (compactSelectedRows rows) (pc + 1)
    omega
  obtain ⟨resumed, final, run, resumeStep, facts, continuation, stackRestored, frameRestored, savedLink,
      calleeMemory, outsideCallee⟩ :=
    rv64_body_then_return_at frameValid call linked summary before ret frameOk base _ _
      (rv64CompactedScopedText rows labels fallback) ⟨leading, trailing, size, textLayout⟩
      entered returning after returnOwner returnedFacts returnedRel corr ran returnAddress preserved.header
      (fun address => fr.sp ≤ address) preserved.outside (frameLayout ▸ stackWord) aligned linkWord
      (by rw [← frameEq]; exact link)
  have returnStep : sourceFrameStepC (program rows labels) returnPc scratch returned
      (⟨pc + 1, caller⟩ :: frames) = (.next (pc + 1) resumed, frames) := by
    simp [sourceFrameStepC, program, ret, Vesper.CodegenFailScope.sourceScopedFrameRow,
      Vesper.CodegenFailScope.sourceRowC, sourceRow, Vesper.CodegenControlFlow.Calls.advanceFrame, resumeStep]
  have output : Vesper.CodegenControlFlow.Calls.returnOutput caller returned = resumed := by
    simpa [sourceFrameStepC, program, ret, Vesper.CodegenFailScope.sourceScopedFrameRow,
      Vesper.CodegenFailScope.sourceRowC, sourceRow, Vesper.CodegenControlFlow.Calls.advanceFrame, resumeSource]
      using returnStep
  have restoredSp := stackRestored.trans (frameLayout.trans stackRegister.symm)
  have restoredFp : Rv64.Sem.rx final Rv64.s0 = Rv64.Sem.rx state Rv64.s0 :=
    frameRestored.trans (frameEq ▸ frameWord)
  obtain ⟨resumedMemory, activeFrame⟩ :=
    rv64_caller_restored_memory fr callerFrame frameOk callerFrameOk stack frameLayout callerSp
      sharedArgs sharedHeap state entered final caller returned resumed output outside
      (fun address _ separate => outsideCallee address (by omega) separate)
      callerMemory calleeMemory restoredSp restoredFp
  obtain ⟨_, _, callerOwner, ownsCall, _, ownsContinuation⟩ := guarded_call_edge_topology frameValid call linked
  have ownerEq : callerOwner = active := Option.some.inj (ownsCall.symm.trans owned)
  have execution := machineEntry.trans run
  have ⟨finalWords, finalMemory⟩ := execution.preserves_words registerWords memoryWords
  let memory : Mach := ⟨fun loc => enc (resumed loc), fun r => Rv64.Sem.rx final (Rv64.regX r)⟩
  have corr : Rv64.Sem.Corr callerFrame false memory final :=
    ⟨finalWords, finalMemory, restoredSp.trans (stackRegister.trans callerSp.symm),
      restoredFp.trans callerFp, resumedMemory, rfl, rfl, by simp⟩
  have nextReady := rv64_compacted_control_ready call (show select (.call label) = [.call label] from rfl)
    (by intro _ _ impossible; cases impossible) (by intro _ _ impossible; cases impossible) memory
  exact ⟨callStep, entryPath.toCallPath.trans bodyPath, resumed, final, returnStep, ownerEq ▸ ownsContinuation,
    facts, execution, continuation, savedLink, activeFrame, memory, (fun _ => rfl), corr, nextReady⟩
/-- Finite balanced traces in compacted scoped RV64 text. A callee trace
can itself contain calls and must give the same caller result for any
initial scratch words. -/
inductive Rv64CompactedBodyTrace (rows : List Lir) (labels : Vesper.CodegenControlFlow.Labels)
    (entries : Nat → Option Summary) (base : Int) :
    Rv64.Sem.Frame → Nat → List (Vesper.CodegenControlFlow.Calls.Frame Store) →
      Nat → Store → Nat → Store → Prop where
  | localTrace (trace : Rv64CompactedTrace rows labels fr pc source stop updated) :
      Rv64CompactedBodyTrace rows labels entries base fr active frames pc source stop updated
  | seq (first : Rv64CompactedBodyTrace rows labels entries base fr active frames pc source middle output)
      (second : Rv64CompactedBodyTrace rows labels entries base fr active frames middle output stop updated) :
      Rv64CompactedBodyTrace rows labels entries base fr active frames pc source stop updated
  | call {fr calleeFrame : Rv64.Sem.Frame} (lookup : rows[pc]? = some (.call label))
      (linked : labels label = some callee) (calleeLabel : rows[callee]? = some (.label label))
      (entry : rows[callee + 1]? = some (.enter words)) (summary : entries callee = some info)
      (ret : rows[returnPc]? = some .ret)
      (calleeOk : calleeFrame.Ok) (frameWords : calleeFrame.words = words)
      (layout : calleeFrame.sp + 8 * calleeFrame.words + 16 = fr.sp)
      (sharedArgs : calleeFrame.inWords = fr.out) (sharedHeap : calleeFrame.heapWords = fr.heapWords)
      (targetWord : Rv64.Sem.Word (base + rv64ChunkOffset (compactSelectedRows rows) callee))
      (linkWord : Rv64.Sem.Word (base + rv64ChunkOffset (compactSelectedRows rows) (pc + 1)))
      (reachable : let hi := Rv64.hiOf (rv64ChunkOffset (compactSelectedRows rows) callee -
        rv64ChunkOffset (compactSelectedRows rows) pc); -2 ^ 19 ≤ hi ∧ hi < 2 ^ 19)
      (returned : Store → Store)
      (body : ∀ scratch, Rv64CompactedBodyTrace rows labels entries base calleeFrame callee
        (⟨pc + 1, caller⟩ :: frames) (callee + 1 + 1)
        (enterFrame scratch (callInput scratch caller)) returnPc (returned scratch))
      (output : ∀ scratch, Vesper.CodegenControlFlow.Calls.returnOutput caller (returned scratch) = updated) :
      Rv64CompactedBodyTrace rows labels entries base fr active frames pc caller (pc + 1) updated

theorem Rv64CompactedBodyTrace.simulates
    (valid : validateFrames rows labels entries owner post certificate = true)
    (trace : Rv64CompactedBodyTrace rows labels entries base fr active frames pc source stop updated)
    (frameOk : fr.Ok) (negFlips : Rv64.Sem.FNegFlips) (baseAligned : base % 2 = 0) :
    Rv64CompactedBodyExecution rows labels owner certificate active frames fr base fallback pc source stop updated := by
  induction trace with
  | localTrace trace =>
    exact .ofLocal valid trace frameOk negFlips
  | seq _ _ first second =>
    exact (first frameOk).trans (second frameOk)
  | @call callPc label callee words info returnPc caller savedFrames result callerOwner callerFrame calleeFrame
      lookup linked calleeLabel entry summary ret calleeOk frameWords layout sharedArgs sharedHeap
      targetWord linkWord reachable returned _ output ih =>
    intro memory state owned before checked related corr ready atCall
    let scratch : Store := fun loc => state.mem (calleeFrame.addr loc)
    have scratchWords (loc : Loc) : state.mem (calleeFrame.addr loc) = enc (scratch loc) := by
      have range := corr.mwords (calleeFrame.addr loc)
      exact (Int.emod_eq_of_lt range.1 range.2).symm
    have stackWord : callerFrame.sp < W := by
      have := frameOk.fits
      omega
    obtain ⟨callStep, bodyPath, resumed, final, returnStep, ownedNext, facts, run, atNext, _, preserved,
        after, agrees, nextCorr, nextReady⟩ :=
      checked_rv64_compacted_call_execution_round_trip valid lookup linked calleeLabel entry summary owned before
        checked calleeFrame calleeOk ret state base callerFrame.sp fallback (ih scratch calleeOk) atCall
        baseAligned targetWord linkWord (by simpa only [atCall] using reachable)
        corr.sp stackWord frameOk.aligned frameWords layout corr.words corr.mwords
        (fun n _ => scratchWords (.slot n)) (fun n _ => scratchWords (.out n)) callerFrame frameOk rfl
        corr.s0 sharedArgs sharedHeap (fun loc validLoc => (corr.frame loc validLoc).trans (related loc))
    have resumedEq : result = resumed := by
      simpa [sourceFrameStepC, program, ret, Vesper.CodegenFailScope.sourceScopedFrameRow,
        Vesper.CodegenFailScope.sourceRowC, sourceRow, Vesper.CodegenControlFlow.Calls.advanceFrame,
        resumeSource, output] using returnStep
    subst resumed
    exact ⟨.step callStep (bodyPath.trans (.step returnStep .refl)), ownedNext, facts, after, final,
      agrees, nextReady, run, atNext, nextCorr, preserved⟩

/-- Serialize the modeled compacted function text. This excludes the
entry trampoline and any separately placed program-wide exit copies. -/
def rv64CompactedScopedBytes (rows : List Lir) (labels : Vesper.CodegenControlFlow.Labels)
    (fallback : Nat → Int) : List Nat :=
  ((rv64CompactedScopedText rows labels fallback).map Rv64.encode).flatMap Rv64.bytes

def checkRv64CompactedScopedImage (rows : List Lir) (labels : Vesper.CodegenControlFlow.Labels)
    (fallback : Nat → Int) (image : List Nat) : Bool :=
  (rv64CompactedScopedText rows labels fallback).all (fun instruction => decide instruction.Wf) &&
    decide (image = rv64CompactedScopedBytes rows labels fallback)

theorem checked_rv64_compacted_scoped_image_fetch
    (checked : checkRv64CompactedScopedImage rows labels fallback image = true) (pc : Int) :
    Rv64.Sem.fetchBytes image pc = Rv64.Sem.fetch (rv64CompactedScopedText rows labels fallback) pc := by
  simp only [checkRv64CompactedScopedImage, Bool.and_eq_true, decide_eq_true_eq] at checked
  let text := rv64CompactedScopedText rows labels fallback
  have formed : ∀ i ∈ text, i.Wf :=
    fun i member => of_decide_eq_true (List.all_eq_true.mp checked.1 i member)
  have bounded : ∀ word ∈ text.map Rv64.encode, word < 2 ^ 32 := by
    intro word member
    obtain ⟨instruction, present, rfl⟩ := List.mem_map.mp member
    exact (Rv64.decode_encode instruction (formed instruction present)).1
  rw [checked.2]
  exact (Rv64.Sem.fetchBytes_words _ pc bounded).trans (Rv64.Sem.fetchEncoded_encode text pc formed)

/-- A checked optimized image preserves and reflects the modeled execution,
so optimized row-prefix traces can also be run from the supplied bytes. -/
theorem checked_rv64_compacted_scoped_image_steps_iff
    (checked : checkRv64CompactedScopedImage rows labels fallback image = true) :
    Rv64.Sem.ByteSteps base image initial final ↔
      Rv64.Sem.Steps base (rv64CompactedScopedText rows labels fallback) initial final := by
  constructor
  · intro trace
    induction trace with
    | refl => exact .refl _
    | step _ _ _ instruction fetched executed _ ih =>
      rw [checked_rv64_compacted_scoped_image_fetch checked] at fetched
      exact .step _ _ _ instruction fetched executed ih
  · intro trace
    induction trace with
    | refl => exact .refl _
    | step _ _ _ instruction fetched executed _ ih =>
      exact .step _ _ _ instruction
        (checked_rv64_compacted_scoped_image_fetch checked _ ▸ fetched) executed ih

/-- Execute a finite balanced call trace directly from accepted compacted bytes. -/
theorem Rv64CompactedBodyTrace.simulates_image
    (valid : validateFrames rows labels entries owner post certificate = true)
    (trace : Rv64CompactedBodyTrace rows labels entries base fr active frames pc source stop updated)
    (frameOk : fr.Ok) (negFlips : Rv64.Sem.FNegFlips) (baseAligned : base % 2 = 0)
    (checked : checkRv64CompactedScopedImage rows labels fallback image = true)
    (owned : owner pc = some active) (before : certificate.holds pc source)
    (stack : CheckedGuardedFrames rows labels owner certificate active frames)
    (related : Rel source memory) (corr : Rv64.Sem.Corr fr false memory state)
    (ready : PreviousSlotStoreAgrees (rv64CompactedPrior rows pc) memory)
    (atRow : state.pc = rv64ChunkOffset (compactSelectedRows rows) pc) :
    ScopedCallPath rows labels pc source frames stop updated frames ∧
    owner stop = some active ∧ certificate.holds stop updated ∧
    ∃ after final, Rel updated after ∧ PreviousSlotStoreAgrees (rv64CompactedPrior rows stop) after ∧
      Rv64.Sem.ByteSteps base image state final ∧
      final.pc = rv64ChunkOffset (compactSelectedRows rows) stop ∧
      Rv64.Sem.Corr fr false after final ∧ Rv64.Sem.ActiveFramePreserved fr state final := by
  obtain ⟨path, owned, facts, after, final, agrees, nextReady, run, nextPc, corr, preserved⟩ :=
    trace.simulates valid frameOk negFlips baseAligned memory state owned before stack related corr ready atRow
  exact ⟨path, owned, facts, after, final, agrees, nextReady,
    (checked_rv64_compacted_scoped_image_steps_iff checked).mpr run, nextPc, corr, preserved⟩

/-- An accepted compacted text image executes mixed data, local control
flow, and caught failures by fetching the actual bytes. -/
theorem Rv64CompactedTrace.simulates_image
    (valid : validateFrames rows labels entries owner post certificate = true)
    (trace : Rv64CompactedTrace rows labels fr pc source stop updated)
    (owned : owner pc = some active) (before : certificate.holds pc source)
    (stack : CheckedGuardedFrames rows labels owner certificate active frames)
    (frameOk : fr.Ok) (negFlips : Rv64.Sem.FNegFlips)
    (state : Rv64.Sem.St) (base : Int) (fallback : Nat → Int) (memory : Mach)
    (checkedImage : checkRv64CompactedScopedImage rows labels fallback image = true)
    (registers : Rv64.Sem.Corr fr false memory state) (related : Rel source memory)
    (ready : PreviousSlotStoreAgrees (rv64CompactedPrior rows pc) memory)
    (atRow : state.pc = rv64ChunkOffset (compactSelectedRows rows) pc) :
    ScopedFramePath rows labels scratch frames pc source stop updated ∧
    owner stop = some active ∧ certificate.holds stop updated ∧
    ∃ after final, Rel updated after ∧ PreviousSlotStoreAgrees (rv64CompactedPrior rows stop) after ∧
      Rv64.Sem.ByteSteps base image state final ∧
      final.pc = rv64ChunkOffset (compactSelectedRows rows) stop ∧
      Rv64.Sem.Corr fr false after final ∧ Rv64.Sem.FramePreserved fr state final := by
  obtain ⟨path, ownerStop, facts, after, final, agrees, finalReady, execution, nextPc, corr, preserved⟩ :=
    trace.simulates valid owned before stack frameOk negFlips state base fallback memory registers
      related ready atRow (scratch := scratch)
  exact ⟨path, ownerStop, facts, after, final, agrees, finalReady,
    (checked_rv64_compacted_scoped_image_steps_iff checkedImage).2 execution, nextPc, corr, preserved⟩

/-- Check a supplied native text image against the resolved row model. -/
def checkRv64ScopedImage (rows : List Lir) (labels : Vesper.CodegenControlFlow.Labels)
    (fallback : Nat → Int) (image : List Nat) : Bool :=
  checkRv64ScopedText rows labels fallback && decide (image = rv64ScopedBytes rows labels fallback)

/-- An independently supplied image inherits the scoped RV64 trace theorem
when the image check establishes byte equality. -/
theorem Rv64ScopedBodyTrace.simulates_image
    (valid : validateFrames rows labels entries owner post certificate = true)
    (image : List Nat) (checkedImage : checkRv64ScopedImage rows labels fallback image = true)
    (trace : Rv64ScopedBodyTrace rows labels entries base fr active frames pc source stop updated)
    (frameOk : fr.Ok) (negFlips : Rv64.Sem.FNegFlips) (baseAligned : base % 2 = 0)
    (owned : owner pc = some active) (before : certificate.holds pc source)
    (stack : CheckedGuardedFrames rows labels owner certificate active frames)
    (memory : Mach) (state : Rv64.Sem.St)
    (related : Rel source memory) (registers : Rv64.Sem.Corr fr false memory state)
    (atRow : state.pc = rowOffset rv64Bytes rows pc) :
    owner stop = some active ∧ certificate.holds stop updated ∧
    ∃ after final, Rel updated after ∧
      Rv64.Sem.ByteSteps base image state final ∧
      final.pc = rowOffset rv64Bytes rows stop ∧ Rv64.Sem.Corr fr false after final ∧
      Rv64.Sem.ActiveFramePreserved fr state final := by
  simp only [checkRv64ScopedImage, Bool.and_eq_true, decide_eq_true_eq] at checkedImage
  rw [checkedImage.2]
  exact trace.simulates_bytes valid checkedImage.1 frameOk negFlips baseAligned owned before stack
    memory state related registers atRow

/-- A scoped trace with caught failures can finish with the decoded return
sequence and restore the caller saved in the original frame header. -/
theorem checked_scoped_rv64_trace_then_return
    (valid : validateFrames rows labels entries owner post certificate = true)
    (call : rows[callPc]? = some (.call label)) (linked : labels label = some entry)
    (summary : entries entry = some info) (callerFacts : certificate.holds callPc caller)
    (trace : Rv64ScopedTrace rows labels fr pc source returnPc callee) (ret : rows[returnPc]? = some .ret)
    (owned : owner pc = some entry) (before : certificate.holds pc source)
    (stack : CheckedGuardedFrames rows labels owner certificate entry (⟨callPc + 1, caller⟩ :: frames))
    (frameOk : fr.Ok) (negFlips : Rv64.Sem.FNegFlips) (base : Int) (fallback : Nat → Int)
    (memory : Mach) (entered : Rv64.Sem.St)
    (related : Rel source memory) (registers : Rv64.Sem.Corr fr false memory entered)
    (atRow : entered.pc = rowOffset rv64Bytes rows pc)
    (stackWord : fr.sp + 8 * fr.words + 16 < W)
    (baseAligned : base % 2 = 0)
    (linkWord : Rv64.Sem.Word (base + rowOffset rv64Bytes rows (callPc + 1)))
    (entryLink : entered.mem (fr.sp + 8 * fr.words + 8) = base + rowOffset rv64Bytes rows (callPc + 1)) :
    ScopedFramePath rows labels scratch (⟨callPc + 1, caller⟩ :: frames) pc source returnPc callee ∧
    ∃ resumed final,
      Rv64.Sem.Steps base (rv64ScopedText rows labels fallback) entered final ∧
      sourceFrameStepC (program rows labels) returnPc scratch callee (⟨callPc + 1, caller⟩ :: frames) =
        (.next (callPc + 1) resumed, frames) ∧
      certificate.holds (callPc + 1) resumed ∧
      final.pc = rowOffset rv64Bytes rows (callPc + 1) ∧
      Rv64.Sem.rx final Rv64.sp = fr.sp + 8 * fr.words + 16 ∧
      Rv64.Sem.rx final Rv64.s0 = entered.mem (fr.sp + 8 * fr.words) ∧
      Rv64.Sem.rx final Rv64.ra = base + rowOffset rv64Bytes rows (callPc + 1) ∧
      (∀ loc, fr.Valid loc → final.mem (fr.addr loc) = enc (callee loc)) ∧
      (∀ address, (∀ loc, fr.Valid loc → address ≠ fr.addr loc) →
        final.mem address = entered.mem address) := by
  have frameValid : validateGuardedFrameProgram rows labels entries owner post certificate = true := by
    simp only [validateFrames, Bool.and_eq_true] at valid
    exact valid.1
  obtain ⟨path, returnOwner, facts, after, returning, returnedRel, ran, returnAddress, corr, preserved⟩ :=
    trace.simulates valid owned before stack frameOk negFlips base fallback memory entered related
      registers atRow (scratch := scratch)
  obtain ⟨leading, trailing, size, layout⟩ := rv64ScopedText_row ret labels fallback
  obtain ⟨resumed, final, run, resume, finalFacts, nextPc, sp, fp, ra, mem, outside⟩ :=
    rv64_body_then_return frameValid call linked summary callerFacts ret frameOk base
      (rv64ScopedText rows labels fallback) ⟨leading, trailing, size, layout⟩ entered returning after
      returnOwner facts returnedRel corr ran returnAddress preserved.header (fun _ => True)
      (fun address _ separate => preserved.outside address separate) stackWord baseAligned linkWord entryLink
  have returnStep : sourceFrameStepC (program rows labels) returnPc scratch callee
      (⟨callPc + 1, caller⟩ :: frames) = (.next (callPc + 1) resumed, frames) := by
    simp [sourceFrameStepC, program, ret, Vesper.CodegenFailScope.sourceScopedFrameRow,
      Vesper.CodegenFailScope.sourceRowC, sourceRow, Vesper.CodegenControlFlow.Calls.advanceFrame, resume]
  exact ⟨path, resumed, final, run, returnStep, finalFacts, nextPc, sp, fp, ra, mem,
    fun address separate => outside address trivial separate⟩

/-- A scoped call, its callee trace, and return execute in the same text
and reestablish the caller frame at the certified continuation. -/
theorem checked_scoped_rv64_call_body_return_in_text
    {words : Nat}
    (valid : validateFrames rows labels entries owner post certificate = true)
    (call : rows[pc]? = some (.call label)) (linked : labels label = some callee)
    (entry : rows[callee]? = some (.enter words)) (summary : entries callee = some info)
    (owned : owner pc = some active) (before : certificate.holds pc caller)
    (framesChecked : CheckedGuardedFrames rows labels owner certificate active frames)
    (fr : Rv64.Sem.Frame) (frameOk : fr.Ok)
    (ret : rows[returnPc]? = some .ret)
    (state : Rv64.Sem.St) (base stack : Int) (fallback : Nat → Int)
    (atCall : state.pc = rowOffset rv64Bytes rows pc)
    (baseAligned : base % 2 = 0)
    (targetWord : Rv64.Sem.Word (base + rowOffset rv64Bytes rows callee))
    (linkWord : Rv64.Sem.Word (base + rowOffset rv64Bytes rows (pc + 1)))
    (reachable : let hi := Rv64.hiOf (rowOffset rv64Bytes rows callee - state.pc);
      -2 ^ 19 ≤ hi ∧ hi < 2 ^ 19)
    (stackRegister : Rv64.Sem.rx state Rv64.sp = stack)
    (stackWord : stack < W) (stackAligned : stack % 8 = 0)
    (frameWords : fr.words = words) (frameLayout : fr.sp + 8 * fr.words + 16 = stack)
    (registerWords : ∀ r, Rv64.Sem.Word (state.x r))
    (memoryWords : ∀ address, Rv64.Sem.Word (state.mem address))
    (localWords : ∀ n, fr.Valid (.slot n) →
      state.mem (fr.addr (.slot n)) = enc (scratch (.slot n)))
    (outgoingWords : ∀ n, fr.Valid (.out n) →
      state.mem (fr.addr (.out n)) = enc (scratch (.out n)))
    (callerFrame : Rv64.Sem.Frame) (callerFrameOk : callerFrame.Ok)
    (callerSp : callerFrame.sp = stack)
    (callerFp : Rv64.Sem.rx state Rv64.s0 = callerFrame.sp + 8 * callerFrame.words)
    (sharedArgs : fr.inWords = callerFrame.out)
    (sharedHeap : fr.heapWords = callerFrame.heapWords)
    (callerMemory : ∀ loc, callerFrame.Valid loc →
      state.mem (callerFrame.addr loc) = enc (caller loc))
    (negFlips : Rv64.Sem.FNegFlips)
    (trace : Rv64ScopedTrace rows labels fr (callee + 1)
      (enterFrame scratch (callInput scratch caller)) returnPc returned) :
    let saved : List (Vesper.CodegenControlFlow.Calls.Frame Store) := ⟨pc + 1, caller⟩ :: frames
    let input := callInput scratch caller
    sourceFrameStepC (program rows labels) pc scratch caller frames = (.next callee input, saved) ∧
    sourceFrameStepC (program rows labels) callee scratch input saved =
      (.next (callee + 1) (enterFrame scratch input), saved) ∧
    ∃ resumed final,
      sourceFrameStepC (program rows labels) returnPc scratch returned saved = (.next (pc + 1) resumed, frames) ∧
      certificate.holds (pc + 1) resumed ∧
      Rv64.Sem.Steps base (rv64ScopedText rows labels fallback) state final ∧
      final.pc = rowOffset rv64Bytes rows (pc + 1) ∧
      Rv64.Sem.rx final Rv64.sp = Rv64.Sem.rx state Rv64.sp ∧
      Rv64.Sem.rx final Rv64.s0 = Rv64.Sem.rx state Rv64.s0 ∧
      Rv64.Sem.rx final Rv64.ra = base + rowOffset rv64Bytes rows (pc + 1) ∧
      owner (pc + 1) = some active ∧
      Rv64.Sem.ActiveFramePreserved callerFrame state final ∧
      ∃ memory, Rel resumed memory ∧ Rv64.Sem.Corr callerFrame false memory final := by
  have frameValid : validateGuardedFrameProgram rows labels entries owner post certificate = true := by
    simp only [validateFrames, Bool.and_eq_true] at valid
    exact valid.1
  obtain ⟨callLeading, callTrailing, callSize, callText⟩ := rv64ScopedText_row call labels fallback
  obtain ⟨entryLeading, entryTrailing, entrySize, entryText⟩ := rv64ScopedText_row entry labels fallback
  obtain ⟨returnLeading, returnTrailing, returnSize, returnText⟩ := rv64ScopedText_row ret labels fallback
  have body : Rv64BodyExecutionIn rows labels owner certificate fr base (rv64ScopedText rows labels fallback)
      callee (⟨pc + 1, caller⟩ :: frames) (callee + 1)
      (enterFrame scratch (callInput scratch caller)) returnPc returned := by
    intro memory entered ownerNext facts stack related corr entryPc
    obtain ⟨_, returnOwner, returnFacts, after, returning, agrees, execution, returnPc, returnCorr, preserved⟩ :=
      trace.simulates valid ownerNext facts stack frameOk negFlips base fallback memory entered related corr entryPc
        (scratch := scratch)
    exact ⟨returnOwner, returnFacts, after, returning, agrees, execution, returnPc, returnCorr, preserved.active⟩
  obtain ⟨callStep, entryStep, resumed, final, returnStep, facts, ran, nextPc, sp, fp, ra, ownerNext,
      preserved, after, agrees, corr⟩ :=
    rv64_call_body_return_in_layout frameValid call linked entry summary owned before framesChecked
      fr frameOk ret state base stack fallback atCall baseAligned targetWord linkWord reachable stackRegister
      stackWord stackAligned frameWords frameLayout registerWords memoryWords localWords outgoingWords
      callerFrame callerFrameOk callerSp callerFp sharedArgs sharedHeap callerMemory (rv64ScopedText rows labels fallback)
      ⟨callLeading, callTrailing, callSize, by simpa only [rv64ScopedRowCode, rv64ScopedAddress, callSize] using callText⟩
      ⟨entryLeading, entryTrailing, entrySize, by simpa only [rv64ScopedRowCode, rv64ScopedAddress, entrySize] using entryText⟩
      ⟨returnLeading, returnTrailing, returnSize, returnText⟩ body
  have scopedCall : sourceFrameStepC (program rows labels) pc scratch caller frames =
      (.next callee (callInput scratch caller), ⟨pc + 1, caller⟩ :: frames) := by
    simpa only [sourceFrameStepC, sourceFrameStep, program, call,
      Vesper.CodegenFailScope.sourceScopedFrameRow] using callStep
  have scopedEntry : sourceFrameStepC (program rows labels) callee scratch (callInput scratch caller)
      (⟨pc + 1, caller⟩ :: frames) =
      (.next (callee + 1) (enterFrame scratch (callInput scratch caller)), ⟨pc + 1, caller⟩ :: frames) := by
    simpa only [sourceFrameStepC, sourceFrameStep, program, entry,
      Vesper.CodegenFailScope.sourceScopedFrameRow] using entryStep
  have scopedReturn : sourceFrameStepC (program rows labels) returnPc scratch returned
      (⟨pc + 1, caller⟩ :: frames) = (.next (pc + 1) resumed, frames) := by
    simpa only [sourceFrameStepC, sourceFrameStep, program, ret, Vesper.CodegenFailScope.sourceScopedFrameRow,
      Vesper.CodegenFailScope.sourceRowC, Vesper.CodegenControlFlow.Calls.sourceFrameRow, sourceRow] using returnStep
  exact ⟨scopedCall, scopedEntry, resumed, final, scopedReturn, facts, ran, nextPc, sp, fp, ra, ownerNext,
    preserved, after, agrees, corr⟩

/-! ### Concrete AArch64 and x86-64 frame bytes

The observation here is the stack and the returned address. It projects away
flags, temporaries and faults. Stack addresses are mathematical byte addresses
with a word at each aligned location. As for the call model, the projection
assumes accessible stack pages and no address wraparound. In particular the
Windows TEST probes have no write effect on this projection. -/
namespace FrameBytes

private def wordBytes : Int := x64StackWordBytes
private abbrev slotWidth : Nat := 8
private abbrev slotLimit : Nat := 2 ^ 12
private abbrev armFrameLimit : Nat := 2 ^ 24
private def pageBytes : Nat := 4096
private def smallImmediateLimit : Nat := 2 ^ 31

structure Stack where
  sp : Int
  fp : Int
  mem : Int → Int

def Stack.store (s : Stack) (atAddress value : Int) : Stack :=
  { s with mem := fun a => if a = atAddress then value else s.mem a }

def Stack.push (s : Stack) (value : Int) : Stack :=
  { s.store (s.sp - wordBytes) value with sp := s.sp - wordBytes }

def Stack.allocate (s : Stack) (bytes : Nat) : Stack :=
  { s with sp := s.sp - bytes }

/-- The shared frame shape, immediately after the callee's prologue. -/
def Stack.enter (s : Stack) (link : Int) (bytes : Nat) : Stack :=
  let saved := (s.push link).push s.fp
  { saved.allocate bytes with fp := saved.sp }

private def armBytes (code : List A64.Inst) : List Nat :=
  code.flatMap fun i => A64.bytes (A64.encode i)

private def armRead (fuel : Nat) (input : List Nat) : Option (List A64.Inst) :=
  Nat.rec (motive := fun _ => List Nat → Option (List A64.Inst))
    (fun bs => if bs.isEmpty then some [] else none)
    (fun _ readRest bs => do
      let i ← A64.decode (← Rv64.Sem.readWordLE bs)
      return i :: (← readRest (bs.drop a64InstructionBytes.toNat))) fuel input

private theorem armRead_encode (code : List A64.Inst) (wf : ∀ i ∈ code, i.Wf) :
    armRead code.length (armBytes code) = some code := by
  induction code with
  | nil => rfl
  | cons i rest ih =>
    have h := wf i (by simp)
    have read : Rv64.Sem.readWordLE (A64.bytes (A64.encode i) ++ armBytes rest) =
        some (A64.encode i) := by
      obtain ⟨a, b, c, d, total⟩ := A64.bytes_encode i h
      simp only [A64.bytes, List.cons_append, List.nil_append, Rv64.Sem.readWordLE,
        a, b, c, d, and_self, ite_true, Option.some.injEq]
      exact total
    change (do
      let ins ← A64.decode (← Rv64.Sem.readWordLE (A64.bytes (A64.encode i) ++ armBytes rest))
      return ins :: (← armRead rest.length (armBytes rest))) = some (i :: rest)
    rw [read]
    simp only [Option.bind_eq_bind, Option.bind_some, (A64.decode_encode i h).2,
      ih (fun j hj => wf j (List.mem_cons_of_mem i hj))]
    rfl

def armCode (m : M) : List Nat := armBytes (A64.layout (A64.emit m))

private def armAdjust (s : Stack) : A64.Inst → Option Stack
  | .aimm .sub dst src imm shift =>
    if dst = A64.sp ∧ src = A64.sp then
      some (s.allocate (imm * (if shift = 0 then 1 else pageBytes)))
    else none
  | _ => none

/-- STP pre-index writes the old FP and link at offsets 0 and 8, then
MOV sets FP to the new SP. The decoded SUBs consume their actual fields. -/
def armEnter (code : List Nat) (s : Stack) (link : Int) : Option Stack := do
  let .stpPre a b base delta :: .aimm .add dst src imm _ :: tail ←
    armRead (code.length / a64InstructionBytes.toNat) code | none
  if a = A64.fp ∧ b = A64.lr ∧ base = A64.sp ∧ delta = -2 ∧
      dst = A64.fp ∧ src = A64.sp ∧ imm = 0 then
    let saved := (s.push link).push s.fp
    tail.foldlM armAdjust { saved with fp := saved.sp }
  else none

private def armAllocations (bytes : Nat) : List A64.Inst :=
  (if bytes / pageBytes ≠ 0 then
    [.aimm .sub A64.sp A64.sp (bytes / pageBytes) 1] else []) ++
  (if bytes % pageBytes ≠ 0 ∨ bytes = 0 then
    [.aimm .sub A64.sp A64.sp (bytes % pageBytes) 0] else [])

private def armPrologue (bytes : Nat) : List A64.Inst :=
  .stpPre A64.fp A64.lr A64.sp (-2) :: .aimm .add A64.fp A64.sp 0 0 :: armAllocations bytes

private theorem arm_layout (words : Nat) :
    A64.layout (A64.emit (.enter words)) = armPrologue (words * slotWidth) := by
  simp only [A64.layout, A64.emit, A64.subSp, armPrologue, armAllocations, pageBytes, slotWidth]
  by_cases hi : words * 8 / 4096 = 0 <;>
    by_cases lo : words * 8 % 4096 ≠ 0 ∨ words * 8 = 0 <;>
    simp only [hi, ne_eq, not_true_eq_false, not_false_eq_true, lo, ite_false, ite_true] <;> rfl

private theorem arm_adjustment (bytes : Nat) (s : Stack) :
    (armAllocations bytes).foldlM armAdjust s = some (s.allocate bytes) := by
  unfold armAllocations pageBytes
  split <;> split <;>
    simp only [List.cons_append, List.nil_append, List.foldlM_cons, List.foldlM_nil,
      armAdjust, and_self, ite_true, Nat.one_ne_zero, ite_false, Nat.mul_one, pure,
      Option.bind_eq_bind, Option.bind_some, Stack.allocate, Option.some.injEq,
      Stack.mk.injEq, and_true, pageBytes] <;> omega

private theorem arm_bytes_length (code : List A64.Inst) :
    (armBytes code).length / a64InstructionBytes.toNat = code.length := by
  have size : (armBytes code).length = 4 * code.length := by
    unfold armBytes
    induction code with
    | nil => rfl
    | cons i rest ih =>
      rw [List.flatMap_cons, List.length_append, ih, List.length_cons]
      change 4 + _ = _
      omega
  rw [size]
  simp [a64InstructionBytes]

theorem arm_enter_bytes (s : Stack) (link : Int) (bound : words * slotWidth < armFrameLimit) :
    armEnter (armCode (.enter words)) s link = some (s.enter link (words * slotWidth)) := by
  have wf : ∀ i ∈ A64.layout (A64.emit (.enter words)), i.Wf := by
    apply A64.place_wf _ (by have := A64.emit_length (.enter words); omega)
    · simp
    · exact A64.emit_ok (.enter words) (by simp only [A64.mBounded]; unfold slotWidth armFrameLimit at bound; omega)
  rw [armCode, armEnter, arm_bytes_length, armRead_encode _ wf, arm_layout]
  simp only [armPrologue, Option.bind_eq_bind, Option.bind_some, true_and, ite_true,
    arm_adjustment, Stack.enter]
  rfl

def xCode (win : Bool) (bytes : Nat) (m : M) : List Nat :=
  (X64.layout (X64.emit win bytes m)).flatMap X64.encode

private def signedField (n : Nat) : Int :=
  if n < smallImmediateLimit then n else (n : Int) - 2 ^ 32

private def xEntryStep (s : Stack) : X64.Inst → Option Stack
  | .push src => if src = X64.rbp then some (s.push s.fp) else none
  | .alu .mov dst src =>
    if dst = X64.rbp ∧ src = X64.rsp then some { s with fp := s.sp } else none
  | .testM src _ => if src = X64.rsp then some s else none
  | .grpI32 .sub dst n =>
    if dst = X64.rsp then some { s with sp := s.sp - signedField n } else none
  | _ => none

def xEnter (code : List Nat) (s : Stack) : Option Stack := do
  let decoded ← X64.decodeAll code.length code
  decoded.foldlM xEntryStep s

private def probeInst (k : Nat) : X64.Inst :=
  .testM X64.rsp (2 ^ 32 - (k + 1) * pageBytes)

private def xPrologue (win : Bool) (bytes : Nat) : List X64.Inst :=
  .push X64.rbp :: .alu .mov X64.rbp X64.rsp ::
    ((if win then (List.range (bytes / pageBytes)).map probeInst else []) ++
     [.grpI32 .sub X64.rsp bytes])

private theorem x_layout_plain (bound offset : Nat) (code : List X64.Inst) :
    X64.place bound offset (code.map X64.Item.ins) = code := by
  induction code generalizing offset with
  | nil => rfl
  | cons i rest ih => rw [List.map_cons, X64.place_cons, ih]; rfl

private theorem x_layout (win : Bool) (frame words : Nat) :
    X64.layout (X64.emit win frame (.enter words)) = xPrologue win (words * slotWidth) := by
  have emitted : X64.emit win frame (.enter words) =
      (xPrologue win (words * slotWidth)).map X64.Item.ins := by
    cases win <;> simp only [X64.emit, X64.prologue, X64.probes, xPrologue,
      Bool.false_eq_true, ite_true, ite_false, List.map_append, List.map_cons,
      List.map_map, List.map_nil] <;> rfl
  rw [emitted, X64.layout, x_layout_plain]

private theorem x_probe_project (s : Stack) (pages : List Nat) (tail : List X64.Inst) :
    (pages.map probeInst ++ tail).foldlM xEntryStep s = tail.foldlM xEntryStep s := by
  induction pages with
  | nil => rfl
  | cons k pages ih =>
    rw [List.map_cons, List.cons_append, List.foldlM_cons]
    exact ih

theorem x_enter_bytes (win : Bool) (frame : Nat) (s : Stack) (link : Int)
    (bound : words * slotWidth < smallImmediateLimit) :
    xEnter (xCode win frame (.enter words)) (s.push link) = some (s.enter link (words * slotWidth)) := by
  have decoded := (X64.emit_decodes win frame (.enter words)
    (by simp only [X64.mBounded]; unfold smallImmediateLimit slotWidth at bound; omega)).2
  rw [xEnter, xCode, decoded, x_layout]
  have skip (st : Stack) (tail : List X64.Inst) :
      ((if win then (List.range (words * slotWidth / pageBytes)).map probeInst else []) ++ tail).foldlM
          xEntryStep st = tail.foldlM xEntryStep st := by
    cases win
    · rfl
    · exact x_probe_project _ _ _
  simp only [xPrologue, Option.bind_eq_bind, Option.bind_some, List.foldlM_cons, xEntryStep,
    and_self, ite_true, skip, signedField, bound]
  rfl

/-- Load the previous FP, then the saved address. Both words are above the
local allocation. On x86 the second load and increment are effects of RET. -/
def Stack.unwind (s : Stack) (base : Int) : Int × Stack :=
  (s.mem (base + wordBytes), { s with sp := base + 2 * wordBytes, fp := s.mem base })

def armLeave (code : List Nat) (s : Stack) : Option (Int × Stack) := do
  let [.aimm .add dst src imm _, .ldpPost a b base delta, .ret reg] ←
    armRead (code.length / a64InstructionBytes.toNat) code | none
  if dst = A64.sp ∧ src = A64.fp ∧ imm = 0 ∧ a = A64.fp ∧ b = A64.lr ∧
      base = A64.sp ∧ delta = 2 ∧ reg = A64.lr then
    some (s.unwind s.fp)
  else none

def xLeave (code : List Nat) (s : Stack) : Option (Int × Stack) := do
  let [restore, .pop reg, .ret] ← X64.decodeAll code.length code | none
  if reg = X64.rbp then
    match restore with
    | .alu .mov dst src =>
      if dst = X64.rsp ∧ src = X64.rbp then some (s.unwind s.fp) else none
    | .grpI32 .add dst frame =>
      if dst = X64.rsp then some (s.unwind (s.sp + signedField frame)) else none
    | _ => none
  else none

theorem arm_leave_bytes (s : Stack) :
    armLeave (armCode .leave) s = some (s.unwind s.fp) := by
  have wf : ∀ i ∈ A64.layout (A64.emit .leave), i.Wf :=
    A64.place_wf _ (by decide) _ _ (by decide) (A64.emit_ok .leave trivial)
  rw [armCode, armLeave, arm_bytes_length, armRead_encode _ wf]
  rfl

theorem x_leave_bytes (s : Stack) (win : Bool) (bound : frame < smallImmediateLimit) :
    xLeave (xCode win frame .leave) s =
      some (s.unwind (if win then s.sp + frame else s.fp)) := by
  have decoded := (X64.emit_decodes win frame .leave
    (by simp only [X64.mBounded]; unfold smallImmediateLimit at bound; omega)).2
  rw [xLeave, xCode, decoded]
  cases win
  · rfl
  · change some (s.unwind (s.sp + signedField frame)) = some (s.unwind (s.sp + frame))
    simp only [signedField, bound, ite_true]

/-- A projection of a finite callee execution onto its stack effects. Local
stores must name an allocated word. Incoming stores (return payloads and
status words) must fall below the caller's saved FP. Nested calls have their
own such limit. No saved-word invariant is a constructor premise. -/
inductive Effects : Int → Stack → Stack → Prop where
  | done (s) : Effects limit s s
  | write (s : Stack) (slot : Nat) (value : Int)
      (bound : slot < slotLimit)
      (inside : s.sp + slot * wordBytes < s.fp) :
      Effects limit s (s.store (s.sp + slot * wordBytes) value)
  | incoming (s : Stack) (slot : Nat) (value : Int)
      (bound : slot + 2 < slotLimit)
      (inside : s.fp + (2 + slot) * wordBytes < limit) :
      Effects limit s (s.store (s.fp + (2 + slot) * wordBytes) value)
  | nested (s : Stack) (link : Int) (words : Nat) {t : Stack}
      (bound : words * slotWidth < armFrameLimit)
      (body : Effects s.fp (s.enter link (words * slotWidth)) t) :
      Effects limit s (t.unwind t.fp).2
  | seq (first : Effects limit s t) (second : Effects limit t u) : Effects limit s u

private theorem saved (s : Stack) (link : Int) (bytes : Nat) :
    let t := s.enter link bytes
    t.mem t.fp = s.fp ∧ t.mem (t.fp + wordBytes) = link ∧
      ∀ address, s.sp ≤ address → t.mem address = s.mem address := by
  simp only [Stack.enter, Stack.allocate, Stack.push, Stack.store, ite_true, Int.sub_add_cancel]
  refine ⟨trivial, ?_, ?_⟩
  · have neq : s.sp - wordBytes ≠ s.sp - wordBytes - wordBytes := by
      unfold wordBytes x64StackWordBytes
      omega
    simp only [neq, ite_false]
  · intro address above
    have first : address ≠ s.sp - wordBytes - wordBytes := by
      unfold wordBytes x64StackWordBytes
      omega
    have second : address ≠ s.sp - wordBytes := by
      unfold wordBytes x64StackWordBytes
      omega
    simp only [first, second, ite_false]

theorem Effects.preserves (exec : Effects limit s t) (ordered : s.sp ≤ s.fp) :
    t.sp = s.sp ∧ t.fp = s.fp ∧
    ∀ address, s.fp ≤ address → (address < s.fp + 2 * wordBytes ∨ limit ≤ address) →
      t.mem address = s.mem address := by
  induction exec with
  | done => exact ⟨rfl, rfl, fun _ _ _ => rfl⟩
  | write s slot value bound inside =>
    refine ⟨rfl, rfl, ?_⟩
    intro address above _
    simp only [Stack.store, ite_eq_right_iff]
    intro eq
    omega
  | incoming s slot value bound inside =>
    refine ⟨rfl, rfl, ?_⟩
    intro address _ outside
    simp only [Stack.store, ite_eq_right_iff]
    intro eq
    unfold wordBytes x64StackWordBytes at *
    omega
  | @nested _ s link words t bound body ih =>
    have tiny : (s.enter link (words * slotWidth)).sp ≤ (s.enter link (words * slotWidth)).fp := by
      simp only [Stack.enter, Stack.allocate]
      omega
    obtain ⟨_, fp, preserves⟩ := ih tiny
    obtain ⟨savedFP, _, outside⟩ := saved s link (words * slotWidth)
    simp only [Stack.unwind, fp]
    refine ⟨?_, ?_, ?_⟩
    · simp only [Stack.enter, Stack.push]
      omega
    · exact (preserves _ (Int.le_refl _) (.inl (by unfold wordBytes x64StackWordBytes; omega))).trans savedFP
    · intro address above _
      have lower : (s.enter link (words * slotWidth)).fp ≤ address := by
        simp only [Stack.enter, Stack.push, wordBytes, x64StackWordBytes]
        omega
      exact (preserves address lower (.inr above)).trans (outside address (by omega))
  | seq first second ihFirst ihSecond =>
    obtain ⟨sp1, fp1, mem1⟩ := ihFirst ordered
    obtain ⟨sp2, fp2, mem2⟩ := ihSecond (by omega)
    exact ⟨sp2.trans sp1, fp2.trans fp1, fun address above h =>
      (mem2 address (by omega) (by rwa [fp1])).trans (mem1 address above h)⟩

theorem Effects.returns {s : Stack} (exec : Effects limit (s.enter link bytes) t) :
    t.sp + bytes = t.fp ∧ t.unwind t.fp = (link, { s with mem := t.mem }) := by
  obtain ⟨sp, fp, preserves⟩ := exec.preserves (by simp only [Stack.enter, Stack.allocate]; omega)
  obtain ⟨savedFP, savedLink, _⟩ := saved s link bytes
  rw [sp, fp]
  have oldLink := (preserves ((s.enter link bytes).fp + wordBytes)
    (by unfold wordBytes x64StackWordBytes; omega)
    (.inl (by unfold wordBytes x64StackWordBytes; omega))).trans savedLink
  have oldFP := (preserves _ (Int.le_refl _)
    (.inl (by unfold wordBytes x64StackWordBytes; omega))).trans savedFP
  simp only [Stack.unwind, oldLink, oldFP, Prod.mk.injEq, Stack.mk.injEq, and_true, true_and]
  simp only [Stack.enter, Stack.allocate, Stack.push]
  omega

/-- The selector writes a local slot, outgoing word or incoming result
with R0. Project the addressing mode of that decoded store. -/
def armStore (code : List Nat) (s : Stack) (value : Int) : Option Stack := do
  let [.str 0 base n] ← armRead (code.length / a64InstructionBytes.toNat) code | none
  let address ← if base = A64.sp then some s.sp else if base = A64.fp then some s.fp else none
  return s.store (address + n * wordBytes) value

def xStore (code : List Nat) (s : Stack) (value : Int) : Option Stack := do
  let [.store 0 base n] ← X64.decodeAll code.length code | none
  let address := match base with | .rsp => s.sp | .rbp => s.fp
  return s.store (address + signedField n) value

inductive Target where
  | arm
  | x86 (win : Bool)

def Target.write (target : Target) (loc : Loc) (s : Stack) (value : Int) : Option Stack :=
  match target with
  | .arm => armStore (armCode (.st loc .r0)) s value
  | .x86 win => xStore (xCode win 0 (.st loc .r0)) s value

def Target.enter (target : Target) (s : Stack) (words : Nat) (link : Int) : Option Stack :=
  match target with
  | .arm => armEnter (armCode (.enter words)) s link
  | .x86 win => xEnter (xCode win 0 (.enter words)) (s.push link)

def Target.leave (target : Target) (s : Stack) (words : Nat) : Option (Int × Stack) :=
  match target with
  | .arm => armLeave (armCode .leave) s
  | .x86 win => xLeave (xCode win (words * slotWidth) .leave) s

private theorem arm_store (loc : Loc) (s : Stack) (value : Int)
    (bound : A64.mBounded (.st loc .r0)) :
    armStore (armCode (.st loc .r0)) s value =
      some (s.store ((if (A64.frame loc).1 = A64.sp then s.sp else s.fp) +
        (A64.frame loc).2 * wordBytes) value) := by
  have wf : ∀ i ∈ A64.layout (A64.emit (.st loc .r0)), i.Wf := by
    apply A64.place_wf _ (by have := A64.emit_length (.st loc .r0); omega)
    · simp
    · exact A64.emit_ok _ bound
  rw [armCode, armStore, arm_bytes_length, armRead_encode _ wf]
  cases loc <;> rfl

private theorem x_store (loc : Loc) (s : Stack) (value : Int) (win : Bool)
    (bound : A64.mBounded (.st loc .r0)) (direct : ∀ n, loc ≠ .heap n) :
    xStore (xCode win 0 (.st loc .r0)) s value =
      some (s.store ((if (A64.frame loc).1 = A64.sp then s.sp else s.fp) +
        (A64.frame loc).2 * wordBytes) value) := by
  have bounded : X64.mBounded 0 (.st loc .r0) := by
    cases loc <;> simp only [X64.mBounded, A64.mBounded] at * <;> omega
  rw [xStore, xCode, (X64.emit_decodes win 0 _ bounded).2]
  cases loc with
  | slot i | out i =>
    change some (s.store (s.sp + signedField (i * 8)) value) =
      some (s.store (s.sp + i * wordBytes) value)
    have below : i * 8 < smallImmediateLimit := by
      simp only [A64.mBounded] at bound
      unfold smallImmediateLimit
      omega
    simp only [signedField, below, ite_true, wordBytes, x64StackWordBytes, Int.natCast_mul]
    rfl
  | inn i =>
    change some (s.store (s.fp + signedField (16 + i * 8)) value) =
      some (s.store (s.fp + ((i + 2 : Nat) : Int) * wordBytes) value)
    have below : 16 + i * 8 < smallImmediateLimit := by
      simp only [A64.mBounded] at bound
      unfold smallImmediateLimit
      omega
    have offset : signedField (16 + i * 8) = ((i + 2 : Nat) : Int) * wordBytes := by
      simp only [signedField, below, ite_true, wordBytes, x64StackWordBytes]
      omega
    rw [offset]
  | heap i => exact absurd rfl (direct i)

theorem Target.store_bytes (target : Target) (loc : Loc) (s : Stack) (value : Int)
    (bound : A64.mBounded (.st loc .r0)) (direct : ∀ n, loc ≠ .heap n) :
    target.write loc s value =
      some (s.store ((if (A64.frame loc).1 = A64.sp then s.sp else s.fp) +
        (A64.frame loc).2 * wordBytes) value) := by
  cases target with
  | arm => exact arm_store loc s value bound
  | x86 win => exact x_store loc s value win bound direct

theorem Target.enter_bytes (target : Target) (s : Stack) (link : Int)
    (bound : words * slotWidth < armFrameLimit) :
    target.enter s words link = some (s.enter link (words * slotWidth)) := by
  cases target with
  | arm => exact arm_enter_bytes s link bound
  | x86 win => exact x_enter_bytes win _ s link (by unfold smallImmediateLimit; unfold armFrameLimit at bound; omega)

theorem Target.leave_bytes (target : Target) {s : Stack}
    (bound : words * slotWidth < armFrameLimit) (effects : Effects limit (s.enter link (words * slotWidth)) t) :
    target.leave t words = some (link, { s with mem := t.mem }) := by
  obtain ⟨frame, returns⟩ := effects.returns
  cases target with
  | arm => rw [Target.leave, arm_leave_bytes, returns]
  | x86 win =>
    rw [Target.leave, x_leave_bytes _ _ (by unfold smallImmediateLimit; unfold armFrameLimit at bound; omega), frame, ite_self, returns]

/-- Offsets in the compacted, row-ordered function bodies. The selected
loads omitted by the native adjacency pass contribute no bytes. Start-up
code belongs to the text origin. Additional inter-function abort stubs are
outside this layout. -/
def offset (size : M → Nat) (rows : List Lir) (pc : Nat) : Int :=
  ((((compactSelectedRows rows).take pc).flatten).map size).sum

private theorem offset_step (size : M → Nat) (lookup : rows[pc]? = some row)
    (stable : ∀ previous, compactSlotReloadsFrom previous (select row) = select row) :
    offset size rows (pc + 1) = offset size rows pc + ((select row).map size).sum := by
  have selected : (compactSelectedRows rows)[pc]? = some (select row) := by
    rw [compactSelectedRows, compactSelectedRows_lookup lookup, stable]
  simp only [offset, List.take_add_one, selected, Option.toList_some, List.flatten_append,
    List.flatten_cons, List.flatten_nil, List.append_nil, List.map_append, List.sum_append,
    Int.natCast_add]

theorem x_size_independent (win : Bool) (frame : Nat) (op : M) :
    x64Bytes win frame op = x64Bytes win 0 op := by
  cases op <;> first | rfl | (rename_i kind; cases kind <;> rfl) | (cases win <;> rfl)

theorem call_continuations (call : rows[pc]? = some (.call label)) (win : Bool) :
    4 * offset a64Words rows pc + 4 = 4 * offset a64Words rows (pc + 1) ∧
    offset (x64Bytes win 0) rows pc + 5 = offset (x64Bytes win 0) rows (pc + 1) := by
  have stays : ∀ previous, compactSlotReloadsFrom previous (select (.call label)) = select (.call label) := by
    intro previous
    cases previous with
    | none => rfl
    | some op => cases op <;> first | rfl | rename_i loc _; cases loc <;> rfl
  rw [offset_step a64Words call stays, offset_step (x64Bytes win 0) call stays]
  have a64 : ((select (.call label)).map a64Words).sum = 1 := rfl
  have x64 : ((select (.call label)).map (x64Bytes win 0)).sum = 5 := rfl
  rw [a64, x64]
  constructor <;> omega

def Target.address (target : Target) (origin : Int) (rows : List Lir) (pc : Nat) : Int :=
  match target with
  | .arm => origin + a64InstructionBytes * offset a64Words rows pc
  | .x86 win => origin + offset (x64Bytes win 0) rows pc

def Target.Reachable (target : Target) (rows : List Lir) (pc entry : Nat) : Prop :=
  match target with
  | .arm => A64.Fits 25 (offset a64Words rows entry - offset a64Words rows pc)
  | .x86 win =>
    let diff := offset (x64Bytes win 0) rows entry - (offset (x64Bytes win 0) rows pc + X64.Br.size .call);
    -2 ^ 31 ≤ diff ∧ diff < 2 ^ 31

/-- The resolved BL word or CALL rel32 field for this row-order layout.
The x86 frame size affects the Windows epilogue immediate but not its length. -/
def Target.callBytes (target : Target) (rows : List Lir) (pc entry : Nat) : List Nat :=
  match target with
  | .arm => A64.bytes (A64.encode (.bl (offset a64Words rows entry - offset a64Words rows pc)))
  | .x86 win =>
    let diff := offset (x64Bytes win 0) rows entry - (offset (x64Bytes win 0) rows pc + X64.Br.size .call)
    X64.encode (.call (X64.rel32 diff))

def Target.invoke (target : Target) (code : List Nat) (site : Int) (words : Nat)
    (s : Stack) : Option (Int × Stack) := do
  match target with
  | .arm =>
    let (dest, link) ← runA64Call (← Rv64.Sem.readWordLE code) site
    return (dest, ← armEnter (armCode (.enter words)) s link)
  | .x86 win =>
    let (dest, sp, memory) ← runX64Call code site s.sp s.mem
    return (dest, ← xEnter (xCode win 0 (.enter words)) { s with sp := sp, mem := memory })

theorem Target.call_enter_bytes (target : Target) (origin : Int) (s : Stack)
    (call : rows[pc]? = some (.call label)) (reachable : target.Reachable rows pc entry)
    (bound : words * slotWidth < armFrameLimit) :
    target.invoke (target.callBytes rows pc entry) (target.address origin rows pc) words s =
      some (target.address origin rows entry, s.enter (target.address origin rows (pc + 1)) (words * slotWidth)) := by
  cases target with
  | arm =>
    have arm := A64.selected_call_at label _ _ (show A64.Fits 25
      (offset a64Words rows entry - offset a64Words rows pc) from reachable)
    let instruction := A64.Inst.bl (offset a64Words rows entry - offset a64Words rows pc)
    have read : Rv64.Sem.readWordLE (A64.bytes (A64.encode instruction)) = some (A64.encode instruction) := by
      obtain ⟨a, b, c, d, total⟩ := A64.bytes_encode instruction reachable
      simp only [A64.bytes, Rv64.Sem.readWordLE, a, b, c, d, and_self, ite_true, Option.some.injEq]
      exact total
    have next := (call_continuations call false).1
    unfold instruction at read
    simp only [Target.invoke, Target.callBytes, Target.address, runA64Call, read,
      Option.bind_eq_bind, Option.bind_some, arm.2.1, arm_enter_bytes _ _ bound,
      a64InstructionBytes, Int.add_assoc, arm.2.2, next]
    rfl
  | x86 win =>
    have x := X64.selected_call_at win 0 label (offset (x64Bytes win 0) rows pc)
      (offset (x64Bytes win 0) rows entry) reachable
    have next := (call_continuations call win).2
    have width : (X64.Br.size .call : Int) = 5 := rfl
    have addr := x.2.2
    have decoder := x.2.1
    simp only [Target.invoke, Target.callBytes, Target.address, width, runX64Call, decoder,
      Option.bind_eq_bind, Option.bind_some, Int.add_assoc]
    rw [← Int.add_assoc (offset (x64Bytes win 0) rows pc) 5, addr, next]
    have ran := x_enter_bytes win 0 s (origin + offset (x64Bytes win 0) rows (pc + 1))
      (words := words) (by unfold smallImmediateLimit; unfold armFrameLimit at bound; omega)
    exact congrArg (fun result : Option Stack =>
      result.bind fun st => some (origin + offset (x64Bytes win 0) rows entry, st)) ran

open Vesper.CodegenControlFlow.Calls (Frame returnOutput)
open Vesper.CodegenControlFlow (Labels)

/-- Only a completed row can commit a trailing R0 store. A caught failure
escapes before that store (see CodegenFailScope.abort_preserves_memory).
The stack projection ignores heap writes under stack/heap separation. -/
def written (labels : Labels) (pc : Nat) (row : Lir) (store : Store) : Option Loc :=
  match sourceRow labels pc row store with
  | .next .. =>
    match (select row).getLast? with
    | some (.st loc .r0) => some loc
    | _ => none
  | _ => none

def leaf : Lir → Prop
  | .call _ | .enter _ | .ret => False
  | _ => True

inductive Write (limit : Int) (s : Stack) (result : Store) : Option Loc → Stack → Prop where
  | skip : Write limit s result none s
  | slot (n : Nat) (fits : n < slotLimit) (below : s.sp + n * wordBytes < s.fp) :
      Write limit s result (some (.slot n))
        (s.store (s.sp + n * wordBytes) (enc (result (.slot n))))
  | out (n : Nat) (fits : n < slotLimit) (below : s.sp + n * wordBytes < s.fp) :
      Write limit s result (some (.out n))
        (s.store (s.sp + n * wordBytes) (enc (result (.out n))))
  | incoming (n : Nat) (fits : n + 2 < slotLimit) (below : s.fp + (2 + n) * wordBytes < limit) :
      Write limit s result (some (.inn n))
        (s.store (s.fp + (2 + n) * wordBytes) (enc (result (.inn n))))

def Target.commit (target : Target) (s : Stack) (result : Store) : Option Loc → Option Stack
  | none => some s
  | some l => target.write l s (enc (result l))

theorem Write.decoded (target : Target) (write : Write limit s result loc t) :
    Effects limit s t ∧ target.commit s result loc = some t := by
  cases write with
  | skip => exact ⟨.done _, rfl⟩
  | slot n fits below =>
    exact ⟨.write s n _ fits below, target.store_bytes (.slot n) s _ fits (by simp)⟩
  | out n fits below =>
    exact ⟨.write s n _ fits below, target.store_bytes (.out n) s _ fits (by simp)⟩
  | incoming n fits below =>
    refine ⟨.incoming s n _ fits below, ?_⟩
    rw [Target.commit, target.store_bytes (.inn n) s _ fits (by simp)]
    change some (s.store (s.fp + ((n + 2 : Nat) : Int) * wordBytes) _) = _
    have offset : ((n + 2 : Nat) : Int) = (2 + (n : Int)) := by omega
    rw [offset]

/-- The certificate may point directly to ENTER or to the zero-width label
immediately before it, as in lowered function bodies. -/
inductive Entry (rows : List Lir) : Nat → Nat → Nat → Prop where
  | direct (lookup : rows[pc]? = some (.enter words)) : Entry rows pc pc words
  | named (marker : rows[pc]? = some (.label label))
      (lookup : rows[pc + 1]? = some (.enter words)) : Entry rows pc (pc + 1) words

theorem Entry.address (entry : Entry rows pc prologue words) (target : Target) (origin : Int) :
    target.address origin rows pc = target.address origin rows prologue := by
  cases entry with
  | direct => rfl
  | @named tag _ marker _ =>
    have stays : ∀ previous, compactSlotReloadsFrom previous (select (.label tag)) =
        select (.label tag) := by
      intro previous
      cases previous with
      | none => rfl
      | some op => cases op <;> first | rfl | rename_i loc _; cases loc <;> rfl
    cases target with
    | arm =>
      rw [Target.address, Target.address, offset_step a64Words marker stays]
      simp [select, a64Words, A64.emit]
    | x86 win =>
      rw [Target.address, Target.address, offset_step (x64Bytes win 0) marker stays]
      simp [select, x64Bytes, X64.emit, X64.size]

theorem Entry.path (entry : Entry rows pc prologue words) (labels : Labels)
    (source scratch : Store) (frames : List (Frame Store)) :
    ScopedCallPath rows labels pc source frames (prologue + 1) (enterFrame scratch source) frames := by
  cases entry with
  | direct lookup =>
    refine .step (scratch := scratch) ?_ .refl
    simp only [sourceFrameStepC, program, lookup, Vesper.CodegenFailScope.sourceScopedFrameRow,
      Vesper.CodegenControlFlow.Calls.sourceFrameRow]
  | named marker lookup =>
    refine .step (scratch := scratch) (next := pc + 1) (updated := source) (nextFrames := frames) ?_
      (.step (scratch := scratch) ?_ .refl)
    · simp only [sourceFrameStepC, program, marker, Vesper.CodegenFailScope.sourceScopedFrameRow,
        Vesper.CodegenFailScope.sourceRowC, sourceRow, Vesper.CodegenControlFlow.Calls.advanceFrame]
    · simp only [sourceFrameStepC, program, lookup, Vesper.CodegenFailScope.sourceScopedFrameRow,
        Vesper.CodegenControlFlow.Calls.sourceFrameRow]

/-- Balanced paths of scoped source steps with the frame layout obligations
on the executed stores. Values are the encoded source results. This relation
does not assume the machine has preserved either saved header word. -/
inductive Path (rows : List Lir) (labels : Labels) (target : Target) (origin : Int) :
    Int → List (Frame Store) → Nat → Store → Stack → Nat → Store → Stack → Prop where
  | done : Path rows labels target origin limit frames pc source s pc source s
  | step (lookup : rows[pc]? = some row) (ordinary : leaf row)
      (ran : sourceFrameStepC (program rows labels) pc scratch source frames = (.next next result, frames))
      (write : Write limit s result (written labels pc row source) t) :
      Path rows labels target origin limit frames pc source s next result t
  | invoke (call : rows[pc]? = some (.call label)) (linked : labels label = some entry)
      (enter : Entry rows entry prologue words) (ret : rows[last]? = some .ret)
      (reachable : target.Reachable rows pc entry) (bound : words * slotWidth < armFrameLimit)
      (body : Path rows labels target origin (Stack.fp s) (⟨pc + 1, source⟩ :: frames) (prologue + 1)
        (enterFrame scratch (callInput scratch source))
        (s.enter (target.address origin rows (pc + 1)) (words * slotWidth)) last returned t) :
      Path rows labels target origin limit frames pc source s (pc + 1)
        (returnOutput source returned) { s with mem := t.mem }
  | seq (first : Path rows labels target origin limit frames pc source s middle midStore midStack)
      (second : Path rows labels target origin limit frames middle midStore midStack stop result t) :
      Path rows labels target origin limit frames pc source s stop result t

/-- Byte execution of the stack projection. A leaf takes its non-stack
control edge and R0 result from the source execution. Each invocation decodes
the call at its relocated address, executes the complete prologue, runs the
body, then executes the complete epilogue and returns to the next row. -/
inductive Decoded (rows : List Lir) (labels : Labels) (target : Target) (origin : Int) :
    Nat → Store → Stack → Nat → Store → Stack → Prop where
  | done : Decoded rows labels target origin pc source s pc source s
  | step (lookup : rows[pc]? = some row) (ordinary : leaf row)
      (ran : sourceFrameStepC (program rows labels) pc scratch source frames = (.next next result, frames))
      (store : target.commit s result (written labels pc row source) = some t) :
      Decoded rows labels target origin pc source s next result t
  | invoke (call : rows[pc]? = some (.call label)) (linked : labels label = some entry)
      (enter : Entry rows entry prologue words) (ret : rows[last]? = some .ret)
      (callBytes : target.invoke (target.callBytes rows pc entry) (target.address origin rows pc) words s =
        some (target.address origin rows prologue, first))
      (body : Decoded rows labels target origin (prologue + 1)
        (enterFrame scratch (callInput scratch source)) first last returned t)
      (epilogue : target.leave t words = some (target.address origin rows (pc + 1), final)) :
      Decoded rows labels target origin pc source s (pc + 1) (returnOutput source returned) final
  | seq (first : Decoded rows labels target origin pc source s middle midStore midStack)
      (second : Decoded rows labels target origin middle midStore midStack stop result t) :
      Decoded rows labels target origin pc source s stop result t

theorem Path.simulates
    (path : Path rows labels target origin limit frames pc source s stop result t) :
    ScopedCallPath rows labels pc source frames stop result frames ∧
    Effects limit s t ∧ Decoded rows labels target origin pc source s stop result t := by
  induction path with
  | done => exact ⟨.refl, .done _, .done⟩
  | step lookup ordinary ran write =>
    have effect := write.decoded target
    exact ⟨.step ran .refl, effect.1, .step lookup ordinary ran effect.2⟩
  | @invoke pc label entry prologue words last s source frames scratch returned t limit call linked enter ret reachable bound body ih =>
    obtain ⟨path, effects, decoded⟩ := ih
    have called := target.call_enter_bytes origin s call reachable bound
    rw [enter.address target origin] at called
    refine ⟨?_, ?_, .invoke call linked enter ret called decoded (target.leave_bytes bound effects)⟩
    · refine .step (next := entry) (scratch := scratch) (updated := callInput scratch source)
        (nextFrames := ⟨pc + 1, source⟩ :: frames) ?_
        ((enter.path labels _ scratch _).trans (path.trans (.step (scratch := scratch) ?_ .refl)))
      · simp only [sourceFrameStepC, program, call, Vesper.CodegenFailScope.sourceScopedFrameRow,
          Vesper.CodegenControlFlow.Calls.sourceFrameRow, Vesper.CodegenControlFlow.Calls.callJump, linked]
      · simp only [sourceFrameStepC, program, ret, Vesper.CodegenFailScope.sourceScopedFrameRow,
          Vesper.CodegenFailScope.sourceRowC, sourceRow, Vesper.CodegenControlFlow.Calls.advanceFrame,
          resumeSource]
    · have nested := Effects.nested _ _ _ bound effects (limit := limit)
      rwa [effects.returns.2] at nested
  | seq _ _ first second =>
    exact ⟨first.1.trans second.1, .seq first.2.1 second.2.1, .seq first.2.2 second.2.2⟩

private theorem scoped_facts
    (valid : validateFrames rows labels entries owner post certificate = true)
    (path : ScopedCallPath rows labels pc source frames stop result rest)
    (owned : owner pc = some active) (facts : certificate.holds pc source)
    (checked : CheckedGuardedFrames rows labels owner certificate active frames) :
    certificate.holds stop result ∧
      ∃ final, owner stop = some final ∧ CheckedGuardedFrames rows labels owner certificate final rest := by
  induction path generalizing active with
  | refl => exact ⟨facts, _, owned, checked⟩
  | step ran _ ih =>
    obtain ⟨_, holds, _, owns, saved⟩ :=
      checked_scoped_guarded_frames_preserved valid owned facts checked ran
    exact ih owns holds saved

private theorem suspended_owner (call : rows[pc]? = some (.call label))
    (linked : labels label = some entry)
    (stack : CheckedGuardedFrames rows labels owner certificate active (⟨pc + 1, source⟩ :: frames)) :
    active = entry := by
  cases stack with
  | push called jumps _ _ _ =>
    rw [call] at called
    cases called
    exact Option.some.inj (jumps.symm.trans linked)

/-- A scoped invocation reaches the checked entry state even for a callee
with no return. In that case no scoped path with the same suspended stack
can reach a return instruction, including paths through caught failures. -/
theorem checked_scoped_call_enter
    (valid : validateFrames rows labels entries owner post certificate = true)
    (owned : owner pc = some active) (facts : certificate.holds pc source)
    (checked : CheckedGuardedFrames rows labels owner certificate active frames)
    (call : rows[pc]? = some (.call label)) (linked : labels label = some entry)
    (enter : Entry rows entry prologue words)
    (target : Target) (origin : Int) (s : Stack) (scratch : Store)
    (reachable : target.Reachable rows pc entry) (bound : words * slotWidth < armFrameLimit) :
    let saved := Frame.mk (pc + 1) source :: frames
    let input := enterFrame scratch (callInput scratch source)
    ScopedCallPath rows labels pc source frames (prologue + 1) input saved ∧
    certificate.holds (prologue + 1) input ∧
    target.invoke (target.callBytes rows pc entry) (target.address origin rows pc) words s =
      some (target.address origin rows prologue,
        s.enter (target.address origin rows (pc + 1)) (words * slotWidth)) ∧
    (hasOwnedReturn rows owner entry = false →
      ∀ last returned, ScopedCallPath rows labels (prologue + 1) input saved last returned saved →
        rows[last]? ≠ some .ret) := by
  intro saved input
  have sourcePath : ScopedCallPath rows labels pc source frames (prologue + 1) input saved := by
    refine .step (scratch := scratch) ?_ (enter.path labels (callInput scratch source) scratch saved)
    simp only [sourceFrameStepC, program, call, Vesper.CodegenFailScope.sourceScopedFrameRow,
      Vesper.CodegenControlFlow.Calls.sourceFrameRow, Vesper.CodegenControlFlow.Calls.callJump,
      linked, saved]
  have ran := target.call_enter_bytes origin s call reachable bound
  rw [enter.address target origin] at ran
  refine ⟨sourcePath, (scoped_facts valid sourcePath owned facts checked).1, ran, ?_⟩
  intro noReturn last returned path ret
  obtain ⟨_, _, ownerLast, stack⟩ := scoped_facts valid (sourcePath.trans path) owned facts checked
  have ownerEntry := suspended_owner call linked stack
  have present := owned_return_detected ret (ownerLast.trans (congrArg some ownerEntry))
  rw [noReturn] at present
  contradiction

/-- Scoped certificates propagate through nested returns and caught failures.
The stack projection recovers both caller registers without a premise
assuming a restored link register or return-address word. -/
theorem checked_scoped_frame_bytes
    (valid : validateFrames rows labels entries owner post certificate = true)
    (path : Path rows labels target origin limit frames pc source s stop result t)
    (owned : owner pc = some active) (facts : certificate.holds pc source)
    (checked : CheckedGuardedFrames rows labels owner certificate active frames)
    (ordered : s.sp ≤ s.fp) :
    ScopedCallPath rows labels pc source frames stop result frames ∧
    certificate.holds stop result ∧
    Decoded rows labels target origin pc source s stop result t ∧
    t.sp = s.sp ∧ t.fp = s.fp ∧
    ∀ address, s.fp ≤ address → (address < s.fp + 2 * wordBytes ∨ limit ≤ address) →
      t.mem address = s.mem address := by
  obtain ⟨sourcePath, effects, decoded⟩ := path.simulates
  exact ⟨sourcePath, (scoped_facts valid sourcePath owned facts checked).1, decoded,
    effects.preserves ordered⟩

/-- A one-word error in the Windows ADD cannot restore the original RSP,
even if a different word happens to contain the correct return address. -/
theorem windows_wrong_frame_rejected (s : Stack) (link : Int)
    (fits : bytes + slotWidth < smallImmediateLimit) :
    ∀ final, xLeave (xCode true (bytes + slotWidth) .leave) (s.enter link bytes) = some (link, final) →
      final.sp ≠ s.sp := by
  intro final returned
  rw [x_leave_bytes _ _ fits] at returned
  have sp := congrArg (fun p : Int × Stack => p.2.sp) (Option.some.inj returned)
  dsimp only at sp
  rw [← sp]
  simp only [Stack.unwind, Stack.enter, Stack.allocate, Stack.push, wordBytes, x64StackWordBytes,
    slotWidth, ite_true]
  omega

private def sampleRows : List Lir :=
  [.call 20, .ret, .label 20, .enter 514, .call 30, .ret, .label 30, .enter 2,
   .scope 40 1, .trap .overflow, .label 40, .ret]
private def sampleLabels : Labels := fun l =>
  if l = 20 then some 2 else if l = 30 then some 6 else if l = 40 then some 10 else none
private def sampleOwner : Nat → Option Nat := fun pc =>
  if pc < 2 then some 0 else if pc < 6 then some 2 else some 6
private def sampleEntries : Nat → Option Summary := fun _ => some ⟨[], []⟩
private def samplePost : Nat → List Vesper.CodegenFlowValidation.VariantFacts.GuardedRange := fun _ => []
private def sampleCertificate : Vesper.CodegenFlowValidation.VariantFacts.VariantCertificate := ⟨[], []⟩

private theorem sample_valid :
    validateFrames sampleRows sampleLabels sampleEntries sampleOwner samplePost sampleCertificate = true :=
  by decide

private theorem sample_reach (target : Target) :
    target.Reachable sampleRows 0 2 ∧ target.Reachable sampleRows 4 6 := by
  cases target with
  | arm => simp only [Target.Reachable, A64.Fits]; decide
  | x86 win => cases win <;> simp only [Target.Reachable] <;> decide

/-- A frame spanning one page plus two words, a nested call and a caught
overflow. The caller stack contents and the text base are arbitrary. -/
theorem nested_caught_witness (target : Target) (origin : Int) (s : Stack) (ordered : s.sp ≤ s.fp)
    (source : Store) :
    ∃ result final, Decoded sampleRows sampleLabels target origin 0 source s 1 result final ∧
      final.sp = s.sp ∧ final.fp = s.fp := by
  let scratch : Store := fun _ => 0
  let first := enterFrame scratch (callInput scratch source)
  let second := enterFrame scratch (callInput scratch first)
  let frame1 := s.enter (target.address origin sampleRows 1) (514 * slotWidth)
  let frame2 := frame1.enter (target.address origin sampleRows 5) (2 * slotWidth)
  let frames : List (Frame Store) := [⟨5, first⟩, ⟨1, source⟩]
  have body : Path sampleRows sampleLabels target origin frame1.fp frames 8 second frame2 11 second frame2 := by
    have step1 : Path sampleRows sampleLabels target origin frame1.fp frames 8 second frame2 9 second frame2 :=
      .step (row := .scope 40 1) (scratch := scratch) rfl trivial rfl .skip
    have step2 : Path sampleRows sampleLabels target origin frame1.fp frames 9 second frame2 10 second frame2 :=
      .step (row := .trap .overflow) (scratch := scratch) rfl trivial rfl .skip
    have step3 : Path sampleRows sampleLabels target origin frame1.fp frames 10 second frame2 11 second frame2 :=
      .step (row := .label 40) (scratch := scratch) rfl trivial rfl .skip
    exact .seq step1 (.seq step2 step3)
  have inner : Path sampleRows sampleLabels target origin s.fp [⟨1, source⟩] 4 first frame1 5
      (returnOutput first second) { frame1 with mem := frame2.mem } :=
    .invoke (label := 30) (entry := 6) (last := 11) (words := 2) (scratch := scratch) rfl rfl
      (.named (label := 30) rfl rfl) rfl (sample_reach target).2 (by decide) body
  have outer : Path sampleRows sampleLabels target origin s.fp [] 0 source s 1
      (returnOutput source (returnOutput first second)) { s with mem := frame2.mem } :=
    .invoke (label := 20) (entry := 2) (words := 514) (last := 5) (scratch := scratch)
      (t := { frame1 with mem := frame2.mem }) rfl rfl
      (.named (label := 20) rfl rfl) rfl (sample_reach target).1 (by decide) inner
  have facts : sampleCertificate.holds 0 source := by
    simp [sampleCertificate, Vesper.CodegenFlowValidation.VariantFacts.VariantCertificate.holds,
      Vesper.CodegenFlowValidation.annotation, Vesper.CodegenFlowValidation.HoldsAnnotation,
      Vesper.CodegenFlowValidation.VariantFacts.variantAt, Vesper.CodegenFlowValidation.VariantFacts.VariantState.holds,
      Vesper.CodegenFlowValidation.VariantFacts.HoldsValues]
  obtain ⟨_, _, decoded, sp, fp, _⟩ :=
    checked_scoped_frame_bytes sample_valid outer (active := 0) rfl facts .empty ordered
  exact ⟨_, _, decoded, sp, fp⟩

end FrameBytes

end Vesper.CodegenCallEncoding

#print axioms Vesper.CodegenCallEncoding.selected_call_return_addresses
#print axioms Vesper.CodegenCallEncoding.checked_call_encodings

#print axioms Vesper.CodegenCallEncoding.checked_guarded_call_encodings
#print axioms Vesper.CodegenCallEncoding.checked_guarded_rv64_call_simulates
#print axioms Vesper.CodegenCallEncoding.checked_guarded_rv64_small_enter_simulates
#print axioms Vesper.CodegenCallEncoding.checked_guarded_rv64_large_enter_simulates
#print axioms Vesper.CodegenCallEncoding.checked_guarded_rv64_call_then_enter
#print axioms Vesper.CodegenCallEncoding.checked_guarded_rv64_return_simulates
#print axioms Vesper.CodegenCallEncoding.checked_guarded_a64_x64_call_simulates
#print axioms Vesper.CodegenCallEncoding.checked_guarded_a64_x64_return_simulates
#print axioms Vesper.CodegenCallEncoding.checked_guarded_rv64_body_then_return
#print axioms Vesper.CodegenCallEncoding.checked_guarded_rv64_data_keeps_header
#print axioms Vesper.CodegenCallEncoding.checked_guarded_rv64_data_prefix
#print axioms Vesper.CodegenCallEncoding.checked_guarded_rv64_data_prefix_then_return
#print axioms Vesper.CodegenCallEncoding.checked_guarded_rv64_data_prefix_in_text
#print axioms Vesper.CodegenCallEncoding.checked_guarded_branch_zero_encodings
#print axioms Vesper.CodegenCallEncoding.checked_guarded_a64_x64_zero_successors
#print axioms Vesper.CodegenCallEncoding.checked_guarded_a64_x64_loaded_zero_successors
#print axioms Vesper.CodegenCallEncoding.checked_guarded_rv64_branch_simulates
#print axioms Vesper.CodegenCallEncoding.checked_guarded_jump_encodings
#print axioms Vesper.CodegenCallEncoding.checked_guarded_rv64_jump_in_text
#print axioms Vesper.CodegenCallEncoding.checked_guarded_rv64_branch_in_text
#print axioms Vesper.CodegenCallEncoding.checked_guarded_rv64_local_trace
#print axioms Vesper.CodegenCallEncoding.checked_guarded_rv64_local_trace_then_return
#print axioms Vesper.CodegenCallEncoding.checked_guarded_rv64_call_in_text
#print axioms Vesper.CodegenCallEncoding.checked_guarded_rv64_enter_in_text
#print axioms Vesper.CodegenCallEncoding.checked_guarded_rv64_call_enter_in_text
#print axioms Vesper.CodegenCallEncoding.checked_guarded_rv64_call_body_return_in_text

#print axioms Vesper.CodegenCallEncoding.checked_guarded_rv64_call_execution_return_in_text
#print axioms Vesper.CodegenCallEncoding.Rv64BodyTrace.simulates
#print axioms Vesper.CodegenCallEncoding.checked_guarded_rv64_trace_then_abort
#print axioms Vesper.CodegenCallEncoding.checked_scoped_rv64_explicit_trap_in_text
#print axioms Vesper.CodegenCallEncoding.checked_scoped_rv64_data_failure_in_text
#print axioms Vesper.CodegenCallEncoding.Rv64ScopedTrace.simulates
#print axioms Vesper.CodegenCallEncoding.checked_scoped_rv64_branch_in_text
#print axioms Vesper.CodegenCallEncoding.checked_scoped_rv64_trace_then_return
#print axioms Vesper.CodegenCallEncoding.checked_scoped_rv64_call_enter_in_text
#print axioms Vesper.CodegenCallEncoding.checked_scoped_rv64_call_body_return_in_text
#print axioms Vesper.CodegenCallEncoding.Rv64ScopedBodyTrace.simulates
#print axioms Vesper.CodegenCallEncoding.Rv64ScopedBodyTrace.simulates_encoded
#print axioms Vesper.CodegenCallEncoding.Rv64ScopedBodyTrace.simulates_bytes
#print axioms Vesper.CodegenCallEncoding.Rv64ScopedBodyTrace.simulates_image
#print axioms Vesper.CodegenCallEncoding.rv64CompactedScopedText_row
#print axioms Vesper.CodegenCallEncoding.checked_rv64_compacted_scoped_image_fetch
#print axioms Vesper.CodegenCallEncoding.checked_rv64_compacted_data_step
#print axioms Vesper.CodegenCallEncoding.checked_rv64_compacted_data_prefix
#print axioms Vesper.CodegenCallEncoding.rv64_compacted_label_entry
#print axioms Vesper.CodegenCallEncoding.checked_rv64_compacted_scoped_image_steps_iff
#print axioms Vesper.CodegenCallEncoding.checked_rv64_compacted_caught_step
#print axioms Vesper.CodegenCallEncoding.Rv64CompactedTrace.simulates
#print axioms Vesper.CodegenCallEncoding.Rv64CompactedTrace.simulates_image
#print axioms Vesper.CodegenCallEncoding.checked_rv64_compacted_branch_step
#print axioms Vesper.CodegenCallEncoding.checked_rv64_compacted_call_step
#print axioms Vesper.CodegenCallEncoding.checked_rv64_compacted_enter_step
#print axioms Vesper.CodegenCallEncoding.checked_rv64_compacted_trace_then_return
#print axioms Vesper.CodegenCallEncoding.checked_rv64_compacted_call_enter
#print axioms Vesper.CodegenCallEncoding.checked_rv64_compacted_call_round_trip
#print axioms Vesper.CodegenCallEncoding.Rv64CompactedBodyTrace.simulates_image
#print axioms Vesper.CodegenCallEncoding.FrameBytes.arm_enter_bytes
#print axioms Vesper.CodegenCallEncoding.FrameBytes.x_enter_bytes
#print axioms Vesper.CodegenCallEncoding.FrameBytes.arm_leave_bytes
#print axioms Vesper.CodegenCallEncoding.FrameBytes.x_leave_bytes
#print axioms Vesper.CodegenCallEncoding.FrameBytes.Target.store_bytes
#print axioms Vesper.CodegenCallEncoding.FrameBytes.x_size_independent
#print axioms Vesper.CodegenCallEncoding.FrameBytes.call_continuations
#print axioms Vesper.CodegenCallEncoding.FrameBytes.Target.call_enter_bytes
#print axioms Vesper.CodegenCallEncoding.FrameBytes.Effects.preserves
#print axioms Vesper.CodegenCallEncoding.FrameBytes.Effects.returns
#print axioms Vesper.CodegenCallEncoding.FrameBytes.Path.simulates
#print axioms Vesper.CodegenCallEncoding.FrameBytes.checked_scoped_call_enter
#print axioms Vesper.CodegenCallEncoding.FrameBytes.checked_scoped_frame_bytes
#print axioms Vesper.CodegenCallEncoding.FrameBytes.windows_wrong_frame_rejected
#print axioms Vesper.CodegenCallEncoding.FrameBytes.nested_caught_witness
