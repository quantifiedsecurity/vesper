import CodegenImageBranches

/-!
# Terminal transfers in compacted scoped images

RV64 executes instruction-level traces. AArch64 and x86-64 execute the
stack projection and explicit trap branches. The projection takes ordinary
leaf results and source edges as inputs.

An uncaught failure discards every source continuation. On the physical
side execution reaches the corresponding external stub. The stub and OS
are outside the function-body image. A caught failure instead follows a
label inside the body. Calls on the path to an uncaught failure need no
return site in the callee and no postcondition for a resumed caller.
-/
namespace Vesper.CodegenCallEncoding.ImageExit
open Vesper.VerifiedCodegen Vesper.CodegenFlowValidation.CallSummaries
open Vesper.CodegenFlowValidation (program)
open Vesper.CodegenControlFlow (Labels sourceRow jump)
open Vesper.CodegenControlFlow.Calls (Frame callInput enterFrame returnOutput)
open Vesper.CodegenFailScope (scopeAt Scope)
open Vesper.CodegenFailScope.ScopedCertificates (sourceFrameStepC)
open Vesper.CodegenFailScope.ScopedVariants (validateFrames checked_scoped_guarded_frames_preserved)

private theorem unhandled_address {failure : Failure} (scope : Scope)
    (uncaught : scope.target failure = none) (row : Lir) (addresses : Nat → Int) :
    rv64ScopedAddress scope row addresses (Rv64.trapLabel failure) =
      addresses (Rv64.trapLabel failure) := by
  cases row <;> first | rfl |
    (cases failure <;> simp only [rv64ScopedAddress, Rv64.trapLabel] <;>
      first | rfl | rw [uncaught]; rfl)

private theorem source_abort {failure : Failure}
    (lookup : rows[pc]? = some row) (data : DataRow row)
    (failed : lirStep row source = .abort failure)
    (uncaught : (scopeAt (fun i => rows[i]?) pc).target failure = none) :
    sourceFrameStepC (program rows labels) pc scratch source frames = (.abort failure, []) := by
  have abort : sourceRow labels pc row source = .abort failure := by
    rw [Vesper.CodegenFlowValidation.data_source_row labels pc row source data, failed]
    rfl
  have plain (scope : Scope) :
      Vesper.CodegenFailScope.sourceScopedFrameRow labels scope pc row scratch source frames =
      Vesper.CodegenControlFlow.Calls.advanceFrame Vesper.CodegenControlFlow.Calls.resumeSource frames
        (Vesper.CodegenFailScope.sourceRowC labels scope pc row source) := by
    cases row <;> first | rfl | contradiction
  simp only [sourceFrameStepC, program, lookup, plain, Vesper.CodegenFailScope.sourceRowC, abort, uncaught,
    Vesper.CodegenControlFlow.Calls.advanceFrame]


private theorem rv64_abort_step {failure : Failure}
    (valid : validateFrames rows labels entries owner post certificate = true)
    (lookup : rows[pc]? = some row) (data : DataRow row) (failed : lirStep row source = .abort failure)
    (uncaught : (scopeAt (fun i => rows[i]?) pc).target failure = none)
    (reserved : labels (Rv64.trapLabel failure) = none)
    (before : certificate.holds pc source) (fr : Rv64.Sem.Frame) (frameOk : fr.Ok)
    (negFlips : Rv64.Sem.FNegFlips) (state : Rv64.Sem.St) (base : Int) (external : Nat → Int)
    (related : Rel source memory) (corr : Rv64.Sem.Corr fr false memory state)
    (ready : PreviousSlotStoreAgrees (rv64CompactedPrior rows pc) memory)
    (fits : ∀ i ∈ select row, Rv64.Sem.Fits fr i) (heap : Rv64.Sem.RowHeap fr row source)
    (atRow : state.pc = rv64ChunkOffset (compactSelectedRows rows) pc) :
    ∃ final, Rv64.Sem.Steps base (rv64CompactedScopedText rows labels external) state final ∧
      final.pc = external (Rv64.trapLabel failure) := by
  have guarded : validateGuardedFrameProgram rows labels entries owner post certificate = true := by
    simp only [validateFrames, Bool.and_eq_true] at valid
    exact valid.1
  obtain ⟨operands, supported⟩ := guarded_frame_node_operands (guarded_frame_lookup guarded lookup).2 before
  have safe : failure ≠ .fault := by
    rintro rfl
    exact Vesper.CodegenComposition.row_has_no_fault row source supported failed
  have typed : Typed row source := by
    cases row <;> first | exact operands | contradiction
  let chunks := compactSelectedRows rows
  let prior := rv64CompactedPrior rows pc
  let ops := compactSlotReloadsFrom prior (select row)
  have selected : chunks[pc]? = some ops := compactSelectedRows_lookup lookup none
  have abort : run ops memory = .abort failure := by
    rw [compactSlotReloadsFrom_sound (select row) prior memory ready]
    have sim := select_simulates row source memory related data typed
    rw [failed] at sim
    cases done : run (select row) memory with
    | ok _ => rw [done] at sim; exact sim.elim
    | abort reason =>
      rw [done] at sim
      exact congrArg Res.abort (show failure = reason from sim).symm
  let addresses := fun label => ((labels label).map (rv64ChunkOffset chunks)).getD (external label)
  let lab := fun label => rv64ScopedAddress (scopeAt (fun i => rows[i]?) pc) row addresses label -
    rv64ChunkOffset chunks pc
  have resolved : lab (Rv64.trapLabel failure) =
      external (Rv64.trapLabel failure) - rv64ChunkOffset chunks pc := by
    dsimp only [lab]
    rw [unhandled_address _ uncaught]
    simp [addresses, reserved]
  obtain ⟨leading, trailing, size, text⟩ := rv64CompactedScopedText_row lookup selected labels external
  have initial : state.pc = 4 * leading.length := atRow.trans size.symm
  have req := Rv64.Sem.compacted_row_requirements row source memory fr prior related data fits heap ready
  have runRow := Rv64.Sem.run_sim fr frameOk negFlips ops (base + 4 * leading.length) lab false memory
    (Rv64.Sem.setPc state 0) req.1 req.2.1 req.2.2 (corr.setPc 0) rfl
  rw [abort] at runRow
  obtain ⟨localFinal, ran, position⟩ := runRow safe
  have start : Rv64.Sem.setPc (Rv64.Sem.setPc state 0) (0 + 4 * leading.length) = state := by
    rw [Rv64.Sem.setPc_setPc, Int.zero_add, ← initial, Rv64.Sem.setPc_self]
  have shifted := ran.shift leading
  rw [Rv64.Sem.setPc_pc, start] at shifted
  refine ⟨Rv64.Sem.setPc localFinal (localFinal.pc + 4 * leading.length), ?_, ?_⟩
  · rw [text]
    exact shifted.append trailing
  · rw [Rv64.Sem.setPc_pc, position, resolved, size]
    exact Int.sub_add_cancel _ _


/-- Recover the signed AUIPC field bound directly from the compacted image. -/
theorem rv64_call_reachable
    (accepted : checkRv64CompactedScopedImage rows labels external image = true)
    (call : rows[pc]? = some (.call label)) (linked : labels label = some callee) :
    let hi := Rv64.hiOf (rv64ChunkOffset (compactSelectedRows rows) callee -
        rv64ChunkOffset (compactSelectedRows rows) pc);
    -2 ^ 19 ≤ hi ∧ hi < 2 ^ 19 := by
  let chunks := compactSelectedRows rows
  let hi := Rv64.hiOf (rv64ChunkOffset chunks callee - rv64ChunkOffset chunks pc)
  have selected : chunks[pc]? = some [.call label] := by
    dsimp only [chunks]
    rw [compactSelectedRows, compactSelectedRows_lookup call]
    change some (scanSlotReloads (rv64CompactedPrior rows pc) [.call label]).2 = _
    cases rv64CompactedPrior rows pc with
    | none => rfl
    | some op => cases op <;> first | rfl | rename_i loc _; cases loc <;> rfl
  obtain ⟨left, right, _, layout⟩ := rv64CompactedScopedText_row call selected labels external
  have placed : Rv64.Inst.auipc Rv64.ra hi ∈ rv64CompactedScopedText rows labels external := by
    rw [layout]
    apply List.mem_append_left
    apply List.mem_append_right
    let lab := fun l => ((labels l).map (rv64ChunkOffset chunks)).getD (external l)
    change Rv64.Inst.auipc Rv64.ra hi ∈ [Rv64.Inst.auipc Rv64.ra (Rv64.hiOf
      (lab label - rv64ChunkOffset chunks pc - 4 * (0 : Nat))), _]
    simp [hi, lab, linked]
  simp only [checkRv64CompactedScopedImage, Bool.and_eq_true] at accepted
  have formed : (Rv64.Inst.auipc Rv64.ra hi).Wf :=
    of_decide_eq_true (List.all_eq_true.mp accepted.1 _ placed)
  exact formed.2

private theorem entry_ready {rows : List Lir} {pc words : Nat}
    (entry : rows[pc]? = some (.enter words)) (memory : Mach) :
    PreviousSlotStoreAgrees (rv64CompactedPrior rows (pc + 1)) memory := by
  have next : rv64CompactedPrior rows (pc + 1) =
      (scanSlotReloads (rv64CompactedPrior rows pc) [.enter words]).1 := by
    simp only [rv64CompactedPrior, List.take_add_one, entry, Option.toList_some,
      List.flatMap_append, List.flatMap_cons, List.flatMap_nil, List.append_nil, scanSlotReloads_append]
    rfl
  have last : rv64CompactedPrior rows (pc + 1) = some (.enter words) := by
    rw [next]
    cases rv64CompactedPrior rows pc with
    | none => rfl
    | some op => cases op <;> first | rfl | rename_i loc _; cases loc <;> rfl
  intro slot reg same
  rw [last] at same
  cases same


private theorem rv64_row_words
    (accepted : checkRv64CompactedScopedImage rows labels external image = true)
    (bound : 0 ≤ base ∧ base + image.length < W)
    (lookup : rows[pc]? = some row) :
    Rv64.Sem.Word (base + rv64ChunkOffset (compactSelectedRows rows) pc) ∧
    Rv64.Sem.Word (base + rv64ChunkOffset (compactSelectedRows rows) (pc + 1)) := by
  have bytes (text : List Rv64.Inst) : ((text.map Rv64.encode).flatMap Rv64.bytes).length =
      4 * text.length := by
    induction text with
    | nil => rfl
    | cons i rest ih =>
      simp only [List.map_cons, List.flatMap_cons, List.length_append, ih, List.length_cons,
        show (Rv64.bytes (Rv64.encode i)).length = 4 from rfl]
      omega
  have width (ops : List M) : (ops.map rv64Bytes).sum = 4 * (ops.flatMap Rv64.emit).length := by
    induction ops with
    | nil => rfl
    | cons op rest ih =>
      simp only [List.map_cons, List.sum_cons, ih, List.flatMap_cons, List.length_append, rv64Bytes]
      omega
  let ops := compactSlotReloadsFrom (rv64CompactedPrior rows pc) (select row)
  have selected : (compactSelectedRows rows)[pc]? = some ops := compactSelectedRows_lookup lookup none
  obtain ⟨left, right, start, layout⟩ := rv64CompactedScopedText_row lookup selected labels external
  have size : image.length = 4 * (left.length + (ops.flatMap Rv64.emit).length + right.length) := by
    simp only [checkRv64CompactedScopedImage, Bool.and_eq_true, decide_eq_true_eq] at accepted
    rw [accepted.2, rv64CompactedScopedBytes, bytes, layout, List.length_append, List.length_append]
    simp only [rv64CompactedRowCode, Rv64.Sem.code_length]
  have next : rv64ChunkOffset (compactSelectedRows rows) (pc + 1) =
      rv64ChunkOffset (compactSelectedRows rows) pc + (4 : Int) * (ops.flatMap Rv64.emit).length := by
    simp only [rv64ChunkOffset, List.take_add_one, selected, Option.toList_some,
      List.flatten_append, List.flatten_cons, List.flatten_nil, List.append_nil, List.map_append,
      List.sum_append, width ops]
    omega
  unfold Rv64.Sem.Word
  omega


/-- Layout facts for the stack beneath one call. Its code displacements
and saved continuation follow from the image. -/
structure CallLayout (rows : List Lir) (labels : Labels)
    (outer inner : Rv64.Sem.Frame) (pc callee : Nat) where
  label : Nat
  words : Nat
  call : rows[pc]? = some (.call label)
  linked : labels label = some callee
  marker : rows[callee]? = some (.label label)
  prologue : rows[callee + 1]? = some (.enter words)
  ok : inner.Ok
  size : inner.words = words
  below : inner.sp + 8 * inner.words + 16 = outer.sp
  arguments : inner.inWords = outer.out
  heap : inner.heapWords = outer.heapWords

private abbrev entryScratch (inner : Rv64.Sem.Frame) (state : Rv64.Sem.St) : Store :=
  fun loc => state.mem (inner.addr loc)

private theorem CallLayout.enter
    (layout : CallLayout rows labels outer inner pc callee)
    (accepted : checkRv64CompactedScopedImage rows labels external image = true)
    (valid : validateFrames rows labels entries owner post certificate = true)
    (bound : 0 ≤ base ∧ base + image.length < W) (aligned : base % 2 = 0)
    (owned : owner pc = some active) (facts : certificate.holds pc caller)
    (checked : CheckedGuardedFrames rows labels owner certificate active frames)
    (outerOk : outer.Ok) (related : Rel caller memory)
    (corr : Rv64.Sem.Corr outer false memory state)
    (atCall : state.pc = rv64ChunkOffset (compactSelectedRows rows) pc) :
    let scratch := entryScratch inner state
    let initial := enterFrame scratch (callInput scratch caller)
    let saved := Frame.mk (pc + 1) caller :: frames
    let header := inner.sp + 8 * inner.words
    ScopedCallPath rows labels pc caller frames (callee + 2) initial saved ∧
    owner (callee + 2) = some callee ∧ certificate.holds (callee + 2) initial ∧
    CheckedGuardedFrames rows labels owner certificate callee saved ∧
    ∃ after entered,
      Rv64.Sem.Steps base (rv64CompactedScopedText rows labels external) state entered ∧
      entered.pc = rv64ChunkOffset (compactSelectedRows rows) (callee + 2) ∧
      Rel initial after ∧ Rv64.Sem.Corr inner false after entered ∧
      PreviousSlotStoreAgrees (rv64CompactedPrior rows (callee + 2)) after ∧
      entered.mem header = Rv64.Sem.rx state Rv64.s0 ∧
      entered.mem (header + 8) = base + rv64ChunkOffset (compactSelectedRows rows) (pc + 1) ∧
      (∀ address, outer.sp ≤ address → entered.mem address = state.mem address) := by
  intro scratch initial saved header
  have reaches := rv64_call_reachable accepted layout.call layout.linked
  have destination := (rv64_row_words accepted bound layout.marker).1
  have continuation := (rv64_row_words accepted bound layout.call).2
  have space := layout.below
  have size := layout.size
  have enough : 16 + (layout.words : Int) * 8 ≤ outer.sp := by have := layout.ok.nonneg; omega
  have stackWord : outer.sp < W := by have := outerOk.fits; omega
  obtain ⟨callStep, prologue, owns, holds, savedOk, entered, ran, atEntry, sp, fp, frameWord, link,
      outside, _⟩ :=
    checked_rv64_compacted_call_enter valid layout.call layout.linked layout.marker layout.prologue
      owned facts checked state base outer.sp external atCall aligned destination continuation
      (by simpa only [atCall] using reaches) corr.sp enough stackWord outerOk.aligned (scratch := scratch)
  let after : Mach := ⟨fun loc => enc (initial loc), fun r => Rv64.Sem.rx entered (Rv64.regX r)⟩
  have headerEq : outer.sp - 16 = header := by unfold header; omega
  have mem : ∀ loc, inner.Valid loc → entered.mem (inner.addr loc) = after.mem loc := by
    intro loc validLoc
    obtain ⟨sep, sepLink⟩ := inner.addr_ne_header layout.ok validLoc
    rw [outside _ (by rw [headerEq]; exact sep) (by rw [headerEq]; exact sepLink)]
    have fromCaller (l : Loc) (ok : outer.Valid l) := (corr.frame l ok).trans (related l)
    have word := corr.mwords (inner.addr loc)
    change _ = enc (enterFrame scratch (callInput scratch caller) loc)
    cases loc with
    | slot n | out n => exact (Int.emod_eq_of_lt word.1 word.2).symm
    | inn n =>
      rw [Rv64.Sem.Frame.addr, space]
      exact fromCaller (.out n) (by simpa [Rv64.Sem.Frame.Valid, layout.arguments] using validLoc)
    | heap n =>
      exact fromCaller (.heap n) (by simpa [Rv64.Sem.Frame.Valid, layout.heap] using validLoc)
  obtain ⟨regs, words⟩ := ran.preserves_words corr.words corr.mwords
  have registers : Rv64.Sem.Corr inner false after entered :=
    ⟨regs, words, sp.trans (by omega), fp.trans headerEq, mem, rfl, rfl, by simp⟩
  rw [headerEq] at frameWord link
  exact ⟨.step callStep prologue.toCallPath, owns, holds, savedOk, after, entered, ran, atEntry,
    fun _ => rfl, registers, entry_ready layout.prologue _, frameWord, link,
    fun address lower => outside address (by omega) (by omega)⟩



private theorem CallLayout.restore
    (layout : CallLayout rows labels outer inner pc callee)
    (outerOk : outer.Ok) (state final : Rv64.Sem.St) (caller returned : Store)
    (sp : Rv64.Sem.rx final Rv64.sp = Rv64.Sem.rx state Rv64.sp)
    (fp : Rv64.Sem.rx final Rv64.s0 = Rv64.Sem.rx state Rv64.s0)
    (outerMem : ∀ loc, outer.Valid loc → state.mem (outer.addr loc) = enc (caller loc))
    (innerMem : ∀ loc, inner.Valid loc → final.mem (inner.addr loc) = enc (returned loc))
    (kept : ∀ a, outer.sp ≤ a → (∀ l, inner.Valid l → a ≠ inner.addr l) → final.mem a = state.mem a) :
    (∀ l, outer.Valid l → final.mem (outer.addr l) = enc (returnOutput caller returned l)) ∧
      Rv64.Sem.ActiveFramePreserved outer state final := by
  have below := layout.below
  have args := layout.arguments
  have heap := layout.heap
  have limit := outerOk.out_le
  have lower := layout.ok.out_le
  have privateWord (a : Int) (lo : outer.sp + 8 * outer.out ≤ a)
      (hi : a < outer.sp + 8 * outer.words + 16 + 8 * outer.inWords) : final.mem a = state.mem a := by
    apply kept a (by omega)
    intro l ok
    cases l <;> simp only [Rv64.Sem.Frame.Valid] at ok <;> simp only [Rv64.Sem.Frame.addr]
    all_goals first | omega | cases outerOk.apart <;> omega
  constructor
  · intro loc ok
    cases loc with
    | out n =>
      rw [Rv64.Sem.Frame.addr, ← below]
      exact innerMem (.inn n) (by simpa [Rv64.Sem.Frame.Valid, args] using ok)
    | heap n => exact innerMem (.heap n) (by simpa [Rv64.Sem.Frame.Valid, heap] using ok)
    | slot n | inn n =>
      rw [privateWord]
      · exact outerMem _ ok
      all_goals simp only [Rv64.Sem.Frame.Valid] at ok
      all_goals simp only [Rv64.Sem.Frame.addr]
      all_goals omega
  · refine ⟨⟨sp, fp, privateWord _ (by omega) (by omega), privateWord _ (by omega) (by omega)⟩, ?_⟩
    intro a lo outside
    apply kept a lo
    intro loc ok
    cases loc with
    | slot n | out n =>
      simp only [Rv64.Sem.Frame.Valid] at ok
      simp only [Rv64.Sem.Frame.addr]
      omega
    | inn n =>
      rw [Rv64.Sem.Frame.addr, below]
      exact outside (.out n) (by simpa [Rv64.Sem.Frame.Valid, args] using ok)
    | heap n => exact outside (.heap n) (by simpa [Rv64.Sem.Frame.Valid, heap] using ok)

private theorem call_ready {rows : List Lir} {pc label : Nat}
    (call : rows[pc]? = some (.call label)) (memory : Mach) :
    PreviousSlotStoreAgrees (rv64CompactedPrior rows (pc + 1)) memory := by
  have next : rv64CompactedPrior rows (pc + 1) =
      (scanSlotReloads (rv64CompactedPrior rows pc) [.call label]).1 := by
    simp only [rv64CompactedPrior, List.take_add_one, call, Option.toList_some,
      List.flatMap_append, List.flatMap_cons, List.flatMap_nil, List.append_nil, scanSlotReloads_append]
    rfl
  have last : rv64CompactedPrior rows (pc + 1) = some (.call label) := by
    rw [next]
    cases rv64CompactedPrior rows pc with
    | none => rfl
    | some op => cases op <;> first | rfl | rename_i loc _; cases loc <;> rfl
  intro slot reg same
  rw [last] at same
  cases same


/-- A finite source computation described by its allowed outcomes. A call
may return from a different row with a different store for each choice of
fresh scratch words. Sequencing must work for all allowed outcomes. -/
inductive Balanced (rows : List Lir) (labels : Labels) (entries : Nat → Option Summary) :
    Rv64.Sem.Frame → Nat → Store → (Nat → Store → Prop) → Prop where
  | localTrace (trace : Rv64CompactedTrace rows labels fr pc source stop result)
      (done : outcome stop result) :
      Balanced rows labels entries fr pc source outcome
  | seq (first : Balanced rows labels entries fr pc source middle)
      (next : ∀ i store, middle i store → Balanced rows labels entries fr i store outcome) :
      Balanced rows labels entries fr pc source outcome
  | call (layout : CallLayout rows labels outer inner pc callee) (summary : entries callee = some info)
      (body : ∀ scratch, Balanced rows labels entries inner (callee + 2)
        (enterFrame scratch (callInput scratch caller))
        (fun stop result => rows[stop]? = some .ret ∧ outcome (pc + 1) (returnOutput caller result))) :
      Balanced rows labels entries outer pc caller outcome

open Vesper.CodegenFlowValidation.VariantFacts (VariantCertificate)

private def Completes (rows : List Lir) (labels : Labels) (owner : Nat → Option Nat)
    (certificate : VariantCertificate) (fr : Rv64.Sem.Frame) (active : Nat) (frames : List (Frame Store))
    (pc : Nat) (source : Store) (outcome : Nat → Store → Prop) (state : Rv64.Sem.St)
    (base : Int) (external : Nat → Int) : Prop :=
  ∃ stop result, outcome stop result ∧ ScopedCallPath rows labels pc source frames stop result frames ∧
    owner stop = some active ∧ certificate.holds stop result ∧
    ∃ after final, Rel result after ∧ PreviousSlotStoreAgrees (rv64CompactedPrior rows stop) after ∧
      Rv64.Sem.Steps base (rv64CompactedScopedText rows labels external) state final ∧
      final.pc = rv64ChunkOffset (compactSelectedRows rows) stop ∧
      Rv64.Sem.Corr fr false after final ∧ Rv64.Sem.ActiveFramePreserved fr state final

private theorem CallLayout.complete
    (layout : CallLayout rows labels outer inner pc callee) (summary : entries callee = some info)
    (valid : validateFrames rows labels entries owner post certificate = true)
    (accepted : checkRv64CompactedScopedImage rows labels external image = true)
    (bound : 0 ≤ base ∧ base + image.length < W) (aligned : base % 2 = 0)
    (negFlips : Rv64.Sem.FNegFlips) (outerOk : outer.Ok)
    (owned : owner pc = some active) (facts : certificate.holds pc caller)
    (checked : CheckedGuardedFrames rows labels owner certificate active frames)
    (related : Rel caller memory) (corr : Rv64.Sem.Corr outer false memory state)
    (atCall : state.pc = rv64ChunkOffset (compactSelectedRows rows) pc)
    (outcome : Nat → Store → Prop)
    (body : ∀ scratch, let initial := enterFrame scratch (callInput scratch caller)
      let saved := Frame.mk (pc + 1) caller :: frames
      ∀ entered machine, owner (callee + 2) = some callee → certificate.holds (callee + 2) initial →
      CheckedGuardedFrames rows labels owner certificate callee saved → Rel initial machine →
      Rv64.Sem.Corr inner false machine entered →
      PreviousSlotStoreAgrees (rv64CompactedPrior rows (callee + 2)) machine →
      entered.pc = rv64ChunkOffset (compactSelectedRows rows) (callee + 2) →
      Completes rows labels owner certificate inner callee saved (callee + 2) initial
        (fun stop result => rows[stop]? = some .ret ∧ outcome (pc + 1) (returnOutput caller result))
        entered base external) :
    Completes rows labels owner certificate outer active frames pc caller outcome state base external := by
  obtain ⟨startPath, owns, holds, saved, after, entered, enterRun, entryPc, rel, registers, ready,
      frameWord, link, outside⟩ :=
    layout.enter accepted valid bound aligned owned facts checked outerOk related corr atCall
  let scratch := entryScratch inner state
  obtain ⟨last, returned, ⟨ret, done⟩, bodyPath, lastOwner, lastFacts, lastMem, returning, lastRel,
      lastReady, bodyRun, lastPc, lastCorr, preserved⟩ :=
    body scratch entered after owns holds saved rel registers ready entryPc
  have frameFits : inner.sp + 8 * inner.words + 16 < W := by
    rw [layout.below]
    have := outerOk.fits
    omega
  have continuation := (rv64_row_words accepted bound layout.call).2
  have savedLink := preserved.header.2.2.2.trans link
  obtain ⟨_, resumed, final, epilogue, step, restored, atNext, sp, fp, _, mem, untouched⟩ :=
    checked_rv64_compacted_trace_then_return valid layout.call layout.linked summary facts .refl ret
      lastOwner lastFacts saved layout.ok negFlips base external lastMem returning lastRel lastCorr
      lastReady lastPc frameFits aligned continuation savedLink (scratch := scratch)
  have resumedEq : returnOutput caller returned = resumed := by
    simpa [sourceFrameStepC, program, ret, Vesper.CodegenFailScope.sourceScopedFrameRow,
      Vesper.CodegenFailScope.sourceRowC, sourceRow, Vesper.CodegenControlFlow.Calls.advanceFrame,
      Vesper.CodegenControlFlow.Calls.resumeSource] using step
  subst resumed
  have restoredSp := sp.trans (layout.below.trans corr.sp.symm)
  have restoredFp := fp.trans (preserved.header.2.2.1.trans frameWord)
  have below := layout.below
  obtain ⟨resumedMemory, kept⟩ := layout.restore outerOk state final caller returned
    restoredSp restoredFp (fun l validLoc => (corr.frame l validLoc).trans (related l)) mem
    (fun a low sep => (untouched a sep).trans ((preserved.outside a (by omega) sep).trans (outside a low)))
  have runAll := enterRun.trans (bodyRun.trans epilogue)
  have ⟨regs, words⟩ := runAll.preserves_words corr.words corr.mwords
  let resumedMem : Mach := ⟨fun l => enc (returnOutput caller returned l), fun r => Rv64.Sem.rx final (Rv64.regX r)⟩
  have resumedCorr : Rv64.Sem.Corr outer false resumedMem final :=
    ⟨regs, words, restoredSp.trans corr.sp, restoredFp.trans corr.s0, resumedMemory, rfl, rfl, by simp⟩
  have guarded : validateGuardedFrameProgram rows labels entries owner post certificate = true := by
    simp only [validateFrames, Bool.and_eq_true] at valid
    exact valid.1
  obtain ⟨_, _, _, ownsCall, _, ownsContinuation⟩ := guarded_call_edge_topology guarded layout.call layout.linked
  exact ⟨pc + 1, returnOutput caller returned, done,
    startPath.trans (bodyPath.trans (.step step .refl)), ownsContinuation.trans (ownsCall.symm.trans owned),
    restored, resumedMem, final, fun _ => rfl, call_ready layout.call _, runAll, atNext, resumedCorr, kept⟩


private theorem Balanced.execute
    (trace : Balanced rows labels entries fr pc source outcome)
    (valid : validateFrames rows labels entries owner post certificate = true)
    (accepted : checkRv64CompactedScopedImage rows labels external image = true)
    (bound : 0 ≤ base ∧ base + image.length < W) (aligned : base % 2 = 0)
    (negFlips : Rv64.Sem.FNegFlips) (frameOk : fr.Ok)
    (owned : owner pc = some active) (facts : certificate.holds pc source)
    (checked : CheckedGuardedFrames rows labels owner certificate active frames)
    (related : Rel source memory) (corr : Rv64.Sem.Corr fr false memory state)
    (ready : PreviousSlotStoreAgrees (rv64CompactedPrior rows pc) memory)
    (atRow : state.pc = rv64ChunkOffset (compactSelectedRows rows) pc) :
    Completes rows labels owner certificate fr active frames pc source outcome state base external := by
  induction trace generalizing active frames memory state with
  | localTrace path done =>
    obtain ⟨src, owns, holds, after, final, rel, agree, run, next, registers, kept⟩ :=
      Rv64CompactedBodyExecution.ofLocal (base := base) (fallback := external) valid path frameOk negFlips
        memory state owned facts checked related corr ready atRow
    exact ⟨_, _, done, src, owns, holds, after, final, rel, agree, run, next, registers, kept⟩
  | seq _ _ first second =>
    obtain ⟨i, mid, allowed, pre, owns, holds, m, s, rel, agree, ran, next, registers, kept⟩ :=
      first frameOk owned facts checked related corr ready atRow
    obtain ⟨stop, result, done, rest, ownerStop, holdsStop, after, final, agrees, readyNext, tail,
        position, corrFinal, preserved⟩ :=
      second i mid allowed frameOk owns holds checked rel registers agree next
    exact ⟨stop, result, done, pre.trans rest, ownerStop, holdsStop, after, final, agrees, readyNext,
      ran.trans tail, position, corrFinal, kept.trans preserved⟩
  | call layout summary _ ih =>
    exact layout.complete summary valid accepted bound aligned negFlips frameOk owned facts checked related
      corr atRow _ (fun scratch _ _ => ih scratch layout.ok)


/-- Execute balanced nested calls from accepted bytes. The result and return
site are existential. The source computation fixes their required property. -/
theorem Balanced.simulates_image
    (trace : Balanced rows labels entries fr pc source outcome)
    (valid : validateFrames rows labels entries owner post certificate = true)
    (accepted : checkRv64CompactedScopedImage rows labels external image = true)
    (bound : 0 ≤ base ∧ base + image.length < W) (aligned : base % 2 = 0)
    (negFlips : Rv64.Sem.FNegFlips) (frameOk : fr.Ok)
    (owned : owner pc = some active) (facts : certificate.holds pc source)
    (checked : CheckedGuardedFrames rows labels owner certificate active frames)
    (related : Rel source memory) (corr : Rv64.Sem.Corr fr false memory state)
    (ready : PreviousSlotStoreAgrees (rv64CompactedPrior rows pc) memory)
    (atRow : state.pc = rv64ChunkOffset (compactSelectedRows rows) pc) :
    ∃ stop result, outcome stop result ∧ ScopedCallPath rows labels pc source frames stop result frames ∧
      owner stop = some active ∧ certificate.holds stop result ∧
      ∃ after final, Rel result after ∧ PreviousSlotStoreAgrees (rv64CompactedPrior rows stop) after ∧
        Rv64.Sem.ByteSteps base image state final ∧
        final.pc = rv64ChunkOffset (compactSelectedRows rows) stop ∧
        Rv64.Sem.Corr fr false after final ∧ Rv64.Sem.ActiveFramePreserved fr state final := by
  obtain ⟨stop, result, done, src, owns, holds, after, final, rel, agree, run, next, registers, kept⟩ :=
    trace.execute valid accepted bound aligned negFlips frameOk owned facts checked related corr ready atRow
  exact ⟨stop, result, done, src, owns, holds, after, final, rel, agree,
    (checked_rv64_compacted_scoped_image_steps_iff accepted).mpr run, next, registers, kept⟩

/-- A source execution ending in an unhandled failure. It may first
complete calls, catch failures locally or enter arbitrarily many frames
without returning from them. No callee return row is required by descend. -/
inductive Aborts (rows : List Lir) (labels : Labels) (entries : Nat → Option Summary)
    (failure : Failure) : Rv64.Sem.Frame → Nat → Store → Prop where
  | terminal (lookup : rows[pc]? = some row) (data : DataRow row)
      (failed : lirStep row source = .abort failure)
      (uncaught : (scopeAt (fun i => rows[i]?) pc).target failure = none)
      (fits : ∀ i ∈ select row, Rv64.Sem.Fits fr i) (heap : Rv64.Sem.RowHeap fr row source) :
      Aborts rows labels entries failure fr pc source
  | seq (first : Balanced rows labels entries fr pc source outcome)
      (next : ∀ i store, outcome i store → Aborts rows labels entries failure fr i store) :
      Aborts rows labels entries failure fr pc source
  | descend (layout : CallLayout rows labels outer inner pc callee)
      (body : ∀ scratch, Aborts rows labels entries failure inner (callee + 2)
        (enterFrame scratch (callInput scratch caller))) :
      Aborts rows labels entries failure outer pc caller

/-- A terminal source step drops all pending continuations. -/
def SourceAbort (rows : List Lir) (labels : Labels) (failure : Failure)
    (pc : Nat) (source : Store) (frames : List (Frame Store)) : Prop :=
  ∃ stop result rest, ScopedCallPath rows labels pc source frames stop result rest ∧
    ∀ scratch, sourceFrameStepC (program rows labels) stop scratch result rest = (.abort failure, [])

theorem SourceAbort.prepend {failure : Failure}
    (trace : ScopedCallPath rows labels pc source frames next result rest)
    (terminal : SourceAbort rows labels failure next result rest) :
    SourceAbort rows labels failure pc source frames := by
  obtain ⟨last, final, saved, path, abort⟩ := terminal
  exact ⟨last, final, saved, trace.trans path, abort⟩


private theorem Aborts.execute {failure : Failure}
    (trace : Aborts rows labels entries failure fr pc source)
    (valid : validateFrames rows labels entries owner post certificate = true)
    (accepted : checkRv64CompactedScopedImage rows labels external image = true)
    (reserved : labels (Rv64.trapLabel failure) = none)
    (bound : 0 ≤ base ∧ base + image.length < W) (aligned : base % 2 = 0)
    (negFlips : Rv64.Sem.FNegFlips) (frameOk : fr.Ok)
    (owned : owner pc = some active) (facts : certificate.holds pc source)
    (checked : CheckedGuardedFrames rows labels owner certificate active frames)
    (related : Rel source memory) (corr : Rv64.Sem.Corr fr false memory state)
    (ready : PreviousSlotStoreAgrees (rv64CompactedPrior rows pc) memory)
    (atRow : state.pc = rv64ChunkOffset (compactSelectedRows rows) pc) :
    SourceAbort rows labels failure pc source frames ∧
    ∃ final, Rv64.Sem.Steps base (rv64CompactedScopedText rows labels external) state final ∧
      final.pc = external (Rv64.trapLabel failure) := by
  induction trace generalizing active frames memory state with
  | terminal lookup data failed uncaught fits heap =>
    exact ⟨⟨_, _, _, .refl, fun _ => source_abort lookup data failed uncaught⟩,
      rv64_abort_step valid lookup data failed uncaught reserved facts _ frameOk negFlips state base
        external related corr ready fits heap atRow⟩
  | seq first _ ih =>
    obtain ⟨stop, result, done, src, owns, holds, after, mid, rel, agree, run, next, registers, _⟩ :=
      first.execute valid accepted bound aligned negFlips frameOk owned facts checked related corr ready atRow
    obtain ⟨abort, final, tail, exitPc⟩ :=
      ih stop result done frameOk owns holds checked rel registers agree next
    exact ⟨abort.prepend src, final, run.trans tail, exitPc⟩
  | descend layout _ ih =>
    obtain ⟨src, owns, holds, saved, after, mid, enterRun, next, rel, registers, agree, _⟩ :=
      layout.enter accepted valid bound aligned owned facts checked frameOk related corr atRow
    obtain ⟨abort, final, tail, exitPc⟩ :=
      ih _ layout.ok owns holds saved rel registers agree next
    exact ⟨abort.prepend src, final, enterRun.trans tail, exitPc⟩

/-- The compacted RV64 image reaches the supplied external exit after
any finite nesting of returning and non-returning calls. No pending
continuations survive on the source side. The physical trace stops at
the destination of the transfer, before executing any stub code. -/
theorem Aborts.simulates_image {failure : Failure}
    (trace : Aborts rows labels entries failure fr pc source)
    (valid : validateFrames rows labels entries owner post certificate = true)
    (accepted : checkRv64CompactedScopedImage rows labels external image = true)
    (reserved : labels (Rv64.trapLabel failure) = none)
    (bound : 0 ≤ base ∧ base + image.length < W) (aligned : base % 2 = 0)
    (negFlips : Rv64.Sem.FNegFlips) (frameOk : fr.Ok)
    (owned : owner pc = some active) (facts : certificate.holds pc source)
    (checked : CheckedGuardedFrames rows labels owner certificate active frames)
    (related : Rel source memory) (corr : Rv64.Sem.Corr fr false memory state)
    (ready : PreviousSlotStoreAgrees (rv64CompactedPrior rows pc) memory)
    (atRow : state.pc = rv64ChunkOffset (compactSelectedRows rows) pc) :
    SourceAbort rows labels failure pc source frames ∧
    ∃ final, Rv64.Sem.ByteSteps base image state final ∧ final.pc = external (Rv64.trapLabel failure) := by
  obtain ⟨abort, final, run, exitPc⟩ :=
    trace.execute valid accepted reserved bound aligned negFlips frameOk owned facts checked related corr ready atRow
  exact ⟨abort, final, (checked_rv64_compacted_scoped_image_steps_iff accepted).mpr run, exitPc⟩


/-- Inputs at a top-level prologue. No constraints on scratch contents,
temporary registers, saved frame words or compactor state are required. -/
structure EntryInputs (fr : Rv64.Sem.Frame) (state : Rv64.Sem.St) (source : Store) : Prop where
  ok : fr.Ok
  stack : Rv64.Sem.rx state Rv64.sp = fr.sp + 8 * fr.words + 16
  words : ∀ r, Rv64.Sem.Word (state.x r)
  mwords : ∀ a, Rv64.Sem.Word (state.mem a)
  incoming : ∀ i, fr.Valid (.inn i) → state.mem (fr.addr (.inn i)) = enc (source (.inn i))
  heap : ∀ i, fr.Valid (.heap i) → state.mem (fr.addr (.heap i)) = enc (source (.heap i))

private theorem EntryInputs.enter
    (inputs : EntryInputs fr state source)
    (valid : validateFrames rows labels entries owner post certificate = true)
    (entry : rows[pc]? = some (.enter fr.words))
    (owned : owner pc = some active) (facts : certificate.holds pc source)
    (atEntry : state.pc = rv64ChunkOffset (compactSelectedRows rows) pc)
    (base : Int) (external : Nat → Int) :
    let initial := enterFrame (entryScratch fr state) source
    let header := fr.sp + 8 * fr.words
    ScopedCallPath rows labels pc source [] (pc + 1) initial [] ∧
    owner (pc + 1) = some active ∧ certificate.holds (pc + 1) initial ∧
    ∃ after entered,
      Rv64.Sem.Steps base (rv64CompactedScopedText rows labels external) state entered ∧
      entered.pc = rv64ChunkOffset (compactSelectedRows rows) (pc + 1) ∧
      Rel initial after ∧ Rv64.Sem.Corr fr false after entered ∧
      PreviousSlotStoreAgrees (rv64CompactedPrior rows (pc + 1)) after ∧
      entered.mem header = Rv64.Sem.rx state Rv64.s0 ∧
      entered.mem (header + 8) = Rv64.Sem.rx state Rv64.ra ∧
      (∀ a, header + 16 ≤ a → entered.mem a = state.mem a) := by
  intro initial header
  let stack := header + 16
  have space : 16 + (fr.words : Int) * 8 ≤ stack := by
    have := inputs.ok.nonneg
    unfold stack header
    omega
  have bound : stack < W := by
    change fr.sp + 8 * fr.words + 16 < W
    rw [← inputs.stack]
    exact (inputs.words Rv64.sp).2
  have aligned : stack % 8 = 0 := by
    have := inputs.ok.aligned
    unfold stack header
    omega
  obtain ⟨step, owns, holds, entered, ran, next, sp, fp, frameWord, link, outside, _⟩ :=
    checked_rv64_compacted_enter_step valid entry owned facts state base stack external atEntry
      inputs.stack space bound aligned (scratch := entryScratch fr state) (frames := [])
  let after : Mach := ⟨fun loc => enc (initial loc), fun r => Rv64.Sem.rx entered (Rv64.regX r)⟩
  have headerEq : stack - 16 = header := by unfold stack; omega
  have mem : ∀ loc, fr.Valid loc → entered.mem (fr.addr loc) = after.mem loc := by
    intro loc ok
    obtain ⟨sep, sepLink⟩ := fr.addr_ne_header inputs.ok ok
    rw [outside _ (by rw [headerEq]; exact sep) (by rw [headerEq]; exact sepLink)]
    have word := inputs.mwords (fr.addr loc)
    change _ = enc (enterFrame (entryScratch fr state) source loc)
    cases loc with
    | slot n | out n => exact (Int.emod_eq_of_lt word.1 word.2).symm
    | inn n => exact inputs.incoming n ok
    | heap n => exact inputs.heap n ok
  obtain ⟨regs, words⟩ := ran.preserves_words inputs.words inputs.mwords
  have registers : Rv64.Sem.Corr fr false after entered :=
    ⟨regs, words, sp.trans (by rw [headerEq]; unfold header; omega), fp.trans headerEq,
      mem, rfl, rfl, by simp⟩
  rw [headerEq] at frameWord link
  exact ⟨.step step .refl, owns, holds, after, entered, ran, next, fun _ => rfl, registers,
    entry_ready entry _, frameWord, link, fun a lower => outside a (by omega) (by omega)⟩

/-- Execute the top-level epilogue. Its link is a hardware input and need
not name a call row inside the certified image. -/
private theorem return_to_link
    (ret : rows[pc]? = some .ret)
    (state : Rv64.Sem.St) (base : Int) (labels : Labels) (external : Nat → Int)
    (position : state.pc = rv64ChunkOffset (compactSelectedRows rows) pc)
    (fp : Rv64.Sem.rx state Rv64.s0 = header)
    (lo : 0 ≤ header) (hi : header + 16 < W) (aligned : header % 8 = 0)
    (saved : Rv64.Sem.Word (state.mem header))
    (link : state.mem (header + 8) = address)
    (addressWord : Rv64.Sem.Word address) (even : address % 2 = 0) :
    ∃ final, Rv64.Sem.Steps base (rv64CompactedScopedText rows labels external) state final ∧
      final.pc = address - base ∧ Rv64.Sem.rx final Rv64.sp = header + 16 ∧
      Rv64.Sem.rx final Rv64.s0 = state.mem header ∧ Rv64.Sem.rx final Rv64.ra = address ∧
      final.mem = state.mem := by
  have selected : (compactSelectedRows rows)[pc]? = some [.leave] := by
    rw [compactSelectedRows, compactSelectedRows_lookup ret]
    change some (scanSlotReloads (rv64CompactedPrior rows pc) [.leave]).2 = _
    cases rv64CompactedPrior rows pc with
    | none => rfl
    | some op => cases op <;> first | rfl | rename_i loc _; cases loc <;> rfl
  obtain ⟨left, right, size, layout⟩ := rv64CompactedScopedText_row ret selected labels external
  let code : List Rv64.Inst :=
    [.i .addi Rv64.sp Rv64.s0 0, .ld Rv64.s0 Rv64.sp 0, .ld Rv64.ra Rv64.sp 8,
      .i .addi Rv64.sp Rv64.sp 16, .jalr Rv64.zero Rv64.ra 0]
  have placed : rv64CompactedScopedText rows labels external = left ++ code ++ right := layout
  have pos := position.trans size.symm
  have pick (offset : Int) (s : Rv64.Sem.St) (i : Rv64.Inst)
      (here : s.pc = offset + 4 * left.length) (found : Rv64.Sem.fetch code offset = some i) :
      Rv64.Sem.fetch (left ++ code) s.pc = some i := by
    rw [here]
    exact Rv64.Sem.fetch_shift left found
  have frameMod : header % W = header := Int.emod_eq_of_lt lo (by omega)
  have slotMod : (header + 8) % W = header + 8 := Int.emod_eq_of_lt (by omega) (by omega)
  have spMod : (header + 16) % W = header + 16 := Int.emod_eq_of_lt (by omega) hi
  have slotAligned : (header + 8) % 8 = 0 := by omega
  have savedMod := Int.emod_eq_of_lt saved.1 saved.2
  have linkMod := Int.emod_eq_of_lt addressWord.1 addressWord.2
  let s1 := Rv64.Sem.next (Rv64.Sem.wx state Rv64.sp header)
  let s2 := Rv64.Sem.next (Rv64.Sem.wx s1 Rv64.s0 (state.mem header))
  let s3 := Rv64.Sem.next (Rv64.Sem.wx s2 Rv64.ra address)
  let s4 := Rv64.Sem.next (Rv64.Sem.wx s3 Rv64.sp (header + 16))
  let final := Rv64.Sem.setPc (Rv64.Sem.wx s4 Rv64.zero (base + s4.pc + 4)) (address - base)
  refine ⟨final, ?_, rfl, ?_, ?_, ?_, rfl⟩
  · rw [placed]
    apply Rv64.Sem.Steps.append
    refine .step _ s1 _ (.i .addi Rv64.sp Rv64.s0 0) (pick 0 _ _ (by omega) rfl) ?_
      (.step _ s2 _ (.ld Rv64.s0 Rv64.sp 0) (pick 4 _ _ (by simp [s1, pos, Int.add_comm]) rfl) ?_
      (.step _ s3 _ (.ld Rv64.ra Rv64.sp 8) (pick 8 _ _ (by simp [s2, s1]; omega) rfl) ?_
      (.step _ s4 _ (.i .addi Rv64.sp Rv64.sp 16) (pick 12 _ _ (by simp [s3, s2, s1]; omega) rfl) ?_
      (.step _ final _ (.jalr Rv64.zero Rv64.ra 0) (pick 16 _ _ (by simp [s4, s3, s2, s1]; omega) rfl)
        ?_ (.refl _)))))
    · simp [Rv64.Sem.exec, Rv64.Sem.iop, fp, s1]
    · simp [Rv64.Sem.exec, s2, s1, Rv64.sp, frameMod, enc, aligned]
    · simp [Rv64.Sem.exec, s3, s2, s1, Rv64.sp, Rv64.s0, frameMod, enc, slotMod, slotAligned, link]
    · simp [Rv64.Sem.exec, Rv64.Sem.iop, s4, s3, s2, s1, Rv64.sp, Rv64.s0, Rv64.ra, frameMod]
    · simp [Rv64.Sem.exec, final, s4, s3, Rv64.sp, Rv64.ra, enc, linkMod, even]
  · simp [final, s4, Rv64.sp, Rv64.zero, spMod]
  · simp [final, s4, s3, s2, Rv64.s0, Rv64.sp, Rv64.ra, Rv64.zero, savedMod]
  · simp [final, s4, s3, Rv64.sp, Rv64.ra, Rv64.zero, linkMod]

open Vesper.CodegenFailScope.ScopedVariants (validateEntryFrames)

/-- Entry symbols may name either the prologue itself or any sequence
of labels immediately before it. All have the same machine address. -/
inductive EntryLabels (rows : List Lir) : Nat → Nat → Prop where
  | here : EntryLabels rows pc pc
  | label (lookup : rows[start]? = some (.label key)) (rest : EntryLabels rows (start + 1) pc) :
      EntryLabels rows start pc

private theorem EntryLabels.advance
    (prefixRows : EntryLabels rows start pc)
    (valid : validateFrames rows labels entries owner post certificate = true)
    (owned : owner start = some active) (facts : certificate.holds start source) :
    ScopedCallPath rows labels start source [] pc source [] ∧
    owner pc = some active ∧ certificate.holds pc source ∧
    rv64ChunkOffset (compactSelectedRows rows) start = rv64ChunkOffset (compactSelectedRows rows) pc := by
  induction prefixRows with
  | here => exact ⟨.refl, owned, facts, rfl⟩
  | @label i key j lookup _ ih =>
    have guarded : validateGuardedFrameProgram rows labels entries owner post certificate = true := by
      simp only [validateFrames, Bool.and_eq_true] at valid
      exact valid.1
    have same := (local_edge_topology (guarded_frame_lookup guarded lookup).1
      (show sourceRow labels i (.label key) source = .next (i + 1) source from rfl)).2
    have step : sourceFrameStepC (program rows labels) i source source [] = (.next (i + 1) source, []) := by
      simp [sourceFrameStepC, program, lookup, Vesper.CodegenFailScope.sourceScopedFrameRow,
        Vesper.CodegenFailScope.sourceRowC, sourceRow, Vesper.CodegenControlFlow.Calls.advanceFrame]
    have holds := (checked_scoped_guarded_frames_preserved valid owned facts .empty step).2.1
    obtain ⟨path, owns, final, address⟩ := ih (same.trans owned) holds
    let blank : Mach := ⟨fun _ => 0, fun _ => 0⟩
    exact ⟨.step step path, owns, final, (rv64_compacted_label_entry lookup blank).1.symm.trans address⟩

open Vesper.CodegenFlowValidation Vesper.CodegenFlowValidation.VariantFacts in
private theorem EntryLabels.checked
    (prefixRows : EntryLabels rows start pc)
    (valid : validateEntryFrames rows labels entries owner post certificate start = true)
    (source : Store) :
    validateFrames rows labels entries owner post certificate = true ∧
    ScopedCallPath rows labels start source [] pc source [] ∧
    owner pc = some start ∧ certificate.holds pc source ∧
    rv64ChunkOffset (compactSelectedRows rows) start = rv64ChunkOffset (compactSelectedRows rows) pc := by
  simp only [validateEntryFrames, Bool.and_eq_true, decide_eq_true_eq, beq_iff_eq] at valid
  obtain ⟨⟨⟨⟨⟨⟨framesValid, _⟩, owned⟩, ranges⟩, guards⟩, values⟩, tests⟩ := valid
  have facts : certificate.holds start source := by
    simp [VariantCertificate.holds, HoldsAnnotation, VariantState.holds, HoldsValues,
      List.isEmpty_iff.mp ranges, List.isEmpty_iff.mp guards, List.isEmpty_iff.mp values, List.isEmpty_iff.mp tests]
  exact ⟨framesValid, prefixRows.advance framesValid owned facts⟩

/-- Run an entire top-level function, from the first instruction of its
prologue through the final jump to the incoming link. The body may make
nested calls. Its scratch store comes from the actual initial memory.
Only incoming arguments and heap data must represent source inputs. -/
theorem Balanced.returns_from_entry {outcome : Nat → Store → Prop}
    (inputs : EntryInputs fr state source)
    (prefixRows : EntryLabels rows start pc) (entry : rows[pc]? = some (.enter fr.words))
    (trace : Balanced rows labels entries fr (pc + 1)
      (enterFrame (fun loc => state.mem (fr.addr loc)) source)
      (fun stop result => rows[stop]? = some .ret ∧ outcome stop result))
    (checked : validateEntryFrames rows labels entries owner post certificate start = true)
    (accepted : checkRv64CompactedScopedImage rows labels external image = true)
    (bound : 0 ≤ base ∧ base + image.length < W) (aligned : base % 2 = 0)
    (negFlips : Rv64.Sem.FNegFlips)
    (atEntry : state.pc = rv64ChunkOffset (compactSelectedRows rows) start)
    (even : Rv64.Sem.rx state Rv64.ra % 2 = 0) :
    ∃ stop result final, outcome stop result ∧
      ScopedCallPath rows labels start source [] stop result [] ∧
      (∀ scratch, sourceFrameStepC (program rows labels) stop scratch result [] = (.halt result, [])) ∧
      owner stop = some start ∧ certificate.holds stop result ∧
      Rv64.Sem.ByteSteps base image state final ∧
      final.pc = Rv64.Sem.rx state Rv64.ra - base ∧
      Rv64.Sem.rx final Rv64.sp = Rv64.Sem.rx state Rv64.sp ∧
      Rv64.Sem.rx final Rv64.s0 = Rv64.Sem.rx state Rv64.s0 ∧
      Rv64.Sem.rx final Rv64.ra = Rv64.Sem.rx state Rv64.ra ∧
      (∀ loc, fr.Valid loc → final.mem (fr.addr loc) = enc (result loc)) ∧
      (∀ a, Rv64.Sem.rx state Rv64.sp ≤ a → (∀ loc, fr.Valid loc → a ≠ fr.addr loc) →
        final.mem a = state.mem a) := by
  obtain ⟨valid, pathToEntry, owned, facts, address⟩ := prefixRows.checked checked source
  obtain ⟨toBody, owns, holds, after, entered, first, next, related, registers, ready, frameWord, link,
      outside⟩ := inputs.enter valid entry owned facts (atEntry.trans address) base external
  obtain ⟨stop, result, ⟨ret, done⟩, path, stopOwns, stopHolds, machine, returning, rel, _, body,
      atReturn, corr, kept⟩ :=
    trace.execute valid accepted bound aligned negFlips inputs.ok owns holds .empty
      related registers ready next
  have space := inputs.ok.nonneg
  have stackAligned := inputs.ok.aligned
  have stackBound : fr.sp + 8 * fr.words + 16 < W := by
    rw [← inputs.stack]
    exact (inputs.words Rv64.sp).2
  obtain ⟨final, last, position, sp, fp, ra, mem⟩ :=
    return_to_link ret returning base labels external atReturn corr.s0 (by omega) stackBound
      (by omega) (corr.mwords _) (kept.header.2.2.2.trans link) (inputs.words Rv64.ra) even
  refine ⟨stop, result, final, done, pathToEntry.trans (toBody.trans path), ?_, stopOwns, stopHolds,
    (checked_rv64_compacted_scoped_image_steps_iff accepted).mpr (first.trans (body.trans last)),
    position, sp.trans inputs.stack.symm, fp.trans (kept.header.2.2.1.trans frameWord), ra,
    fun loc ok => (congrFun mem _).trans ((corr.frame loc ok).trans (rel loc)), ?_⟩
  · intro scratch
    simp [sourceFrameStepC, program, ret, Vesper.CodegenFailScope.sourceScopedFrameRow,
      Vesper.CodegenFailScope.sourceRowC, sourceRow, Vesper.CodegenControlFlow.Calls.advanceFrame]
  · intro a lower separate
    rw [inputs.stack] at lower
    exact (congrFun mem a).trans ((kept.outside a (by omega) separate).trans (outside a lower))

/-- An uncaught failure may leave multiple frames live on the physical
stack. As on the returning path, the only machine inputs are the raw
registers and memory at the top-level prologue. -/
theorem Aborts.from_entry {failure : Failure}
    (inputs : EntryInputs fr state source)
    (prefixRows : EntryLabels rows start pc) (entry : rows[pc]? = some (.enter fr.words))
    (trace : Aborts rows labels entries failure fr (pc + 1)
      (enterFrame (fun loc => state.mem (fr.addr loc)) source))
    (checked : validateEntryFrames rows labels entries owner post certificate start = true)
    (accepted : checkRv64CompactedScopedImage rows labels external image = true)
    (reserved : labels (Rv64.trapLabel failure) = none)
    (bound : 0 ≤ base ∧ base + image.length < W) (aligned : base % 2 = 0)
    (negFlips : Rv64.Sem.FNegFlips)
    (atEntry : state.pc = rv64ChunkOffset (compactSelectedRows rows) start) :
    SourceAbort rows labels failure start source [] ∧
    ∃ final, Rv64.Sem.ByteSteps base image state final ∧ final.pc = external (Rv64.trapLabel failure) := by
  obtain ⟨valid, pathToEntry, owned, facts, address⟩ := prefixRows.checked checked source
  obtain ⟨toBody, owns, holds, after, entered, first, next, related, registers, ready, _⟩ :=
    inputs.enter valid entry owned facts (atEntry.trans address) base external
  obtain ⟨abort, final, run, exitPc⟩ :=
    trace.execute valid accepted reserved bound aligned negFlips inputs.ok owns holds .empty
      related registers ready next
  exact ⟨abort.prepend (pathToEntry.trans toBody), final,
    (checked_rv64_compacted_scoped_image_steps_iff accepted).mpr (first.trans run), exitPc⟩

/-- A direct return after either form of frame allocation has no
floating-point, displacement or nested call assumptions. -/
theorem direct_return_from_entry
    (inputs : EntryInputs fr state source)
    (prefixRows : EntryLabels rows start pc) (entry : rows[pc]? = some (.enter fr.words))
    (ret : rows[pc + 1]? = some .ret)
    (checked : validateEntryFrames rows labels entries owner post certificate start = true)
    (accepted : checkRv64CompactedScopedImage rows labels external image = true)
    (base : Int)
    (atEntry : state.pc = rv64ChunkOffset (compactSelectedRows rows) start)
    (even : Rv64.Sem.rx state Rv64.ra % 2 = 0) :
    let result := enterFrame (fun loc => state.mem (fr.addr loc)) source
    ScopedCallPath rows labels start source [] (pc + 1) result [] ∧
    (∀ scratch, sourceFrameStepC (program rows labels) (pc + 1) scratch result [] = (.halt result, [])) ∧
    ∃ final, Rv64.Sem.ByteSteps base image state final ∧
      final.pc = Rv64.Sem.rx state Rv64.ra - base ∧
      Rv64.Sem.rx final Rv64.sp = Rv64.Sem.rx state Rv64.sp ∧
      Rv64.Sem.rx final Rv64.s0 = Rv64.Sem.rx state Rv64.s0 ∧
      Rv64.Sem.rx final Rv64.ra = Rv64.Sem.rx state Rv64.ra ∧
      (∀ loc, fr.Valid loc → final.mem (fr.addr loc) = enc (result loc)) ∧
      (∀ a, Rv64.Sem.rx state Rv64.sp ≤ a → final.mem a = state.mem a) := by
  intro result
  obtain ⟨valid, pathToEntry, owned, facts, address⟩ := prefixRows.checked checked source
  obtain ⟨toBody, _, _, after, entered, first, next, related, registers, _, frameWord, link,
      outside⟩ := inputs.enter valid entry owned facts (atEntry.trans address) base external
  have space := inputs.ok.nonneg
  have stackAligned := inputs.ok.aligned
  have stackBound : fr.sp + 8 * fr.words + 16 < W := by
    rw [← inputs.stack]
    exact (inputs.words Rv64.sp).2
  obtain ⟨final, last, position, sp, fp, ra, mem⟩ :=
    return_to_link ret entered base labels external next registers.s0 (by omega) stackBound
      (by omega) (registers.mwords _) link (inputs.words Rv64.ra) even
  refine ⟨pathToEntry.trans toBody, ?_, final,
    (checked_rv64_compacted_scoped_image_steps_iff accepted).mpr (first.trans last),
    position, sp.trans inputs.stack.symm, fp.trans frameWord, ra,
    fun loc ok => (congrFun mem _).trans ((registers.frame loc ok).trans (related loc)), ?_⟩
  · intro scratch
    simp [sourceFrameStepC, program, ret, Vesper.CodegenFailScope.sourceScopedFrameRow,
      Vesper.CodegenFailScope.sourceRowC, sourceRow, Vesper.CodegenControlFlow.Calls.advanceFrame]
  · intro a lower
    rw [inputs.stack] at lower
    exact (congrFun mem a).trans (outside a lower)

/-- A closed nonempty frame with a relocated text base and a return link
outside the image. The source check and byte check are both reduced. -/
theorem direct_return_witness :
    let rows : List Lir := [.label 0, .enter 2, .ret]
    let image := rv64CompactedScopedBytes rows (fun _ => some 0) (fun _ => 0)
    let initial : Rv64.Sem.St :=
      ⟨fun r => if r = 2 then 128 else if r = 8 then 160 else if r = 1 then 8192 else 0,
        fun _ => 0, fun _ => 37, 0⟩
    ∃ final, Rv64.Sem.ByteSteps 4096 image initial final ∧
      final.pc = 4096 ∧ Rv64.Sem.rx final Rv64.sp = 128 ∧
      Rv64.Sem.rx final Rv64.s0 = 160 ∧ Rv64.Sem.rx final Rv64.ra = 8192 ∧
      final.mem 96 = 37 ∧ final.mem 128 = 37 := by
  intro rows image initial
  let fr : Rv64.Sem.Frame := ⟨96, 0, 2, 0, 0⟩
  have inputs : EntryInputs fr initial (fun _ => 0) := by
    refine ⟨?_, rfl, ?_, ?_, ?_, ?_⟩
    · constructor <;> simp [fr, W]
    · intro r
      simp [initial, Rv64.Sem.Word, W]
      split
      · decide
      split
      · decide
      split <;> decide
    · intro a
      simp [initial, Rv64.Sem.Word, W]
    · simp [fr, Rv64.Sem.Frame.Valid]
    · simp [fr, Rv64.Sem.Frame.Valid]
  have checked : validateEntryFrames rows (fun _ => some 0) (fun _ => some ⟨[], []⟩)
      (fun _ => some 0) (fun _ => []) ⟨[], []⟩ 0 = true := by unfold rows; decide
  have accepted : checkRv64CompactedScopedImage rows (fun _ => some 0) (fun _ => 0) image = true := by
    unfold image rows
    decide
  have prefixRows : EntryLabels rows 0 1 := .label (key := 0) rfl .here
  obtain ⟨_, _, final, run, pos, sp, fp, ra, mem, kept⟩ :=
    direct_return_from_entry inputs prefixRows rfl rfl checked accepted 4096 rfl (by rfl)
  exact ⟨final, run, pos, sp, fp, ra, mem (.slot 0) (by simp [Rv64.Sem.Frame.Valid, fr]),
    kept 128 (by exact Int.le_refl _)⟩

open FrameBytes FrameImage

private def wordSize : Nat := 8
private def frameLimit : Nat := 2 ^ 24
private def signedBound : Int := 2 ^ 31

private theorem arm_control
    (accepted : check .arm rows labels owner external image = true) (lookup : rows[pc]? = some row)
    (emit : ((compactSelectedRows rows)[pc]?.getD []).flatMap A64.emit = [.br branch label])
    (address : resolved .arm rows labels external pc row label = dest) :
    ∃ displacement, dest = Target.arm.address 0 rows pc + 4 * displacement ∧
      (branch.inst displacement).Wf ∧
      Rv64.Sem.readWordLE (fetch .arm rows image pc) = some (A64.encode (branch.inst displacement)) := by
  let site := Target.arm.address 0 rows pc
  let lab := resolved .arm rows labels external pc row
  have ok := (checked_row accepted lookup).1
  simp only [instructionsMatch] at ok
  split at ok
  next code placed =>
    rw [armRow, emit] at placed
    change (do
      let inst ← armResolved lab site (.br branch label)
      return [inst]) = some code at placed
    have key : armResolved lab site (.br branch label) =
        (if (dest - site) % 4 = 0 then some (branch.inst ((dest - site) / 4)) else none) := by
      subst dest
      rfl
    rw [key] at placed
    split at placed
    next divisible =>
      let delta := (dest - site) / 4
      let op := branch.inst delta
      have same : [op] = code := Option.some.inj placed
      subst code
      simp only [Bool.and_eq_true] at ok
      have wf : op.Wf := of_decide_eq_true (List.all_eq_true.mp ok.1 op (by simp))
      refine ⟨delta, ?_, wf, ?_⟩
      · change dest = site + 4 * delta
        unfold delta
        omega
      · rw [of_decide_eq_true ok.2]
        obtain ⟨a, b, c, d, total⟩ := A64.bytes_encode op wf
        change Rv64.Sem.readWordLE (A64.bytes (A64.encode op) ++ []) = some (A64.encode op)
        simp only [A64.bytes, List.cons_append, List.nil_append, Rv64.Sem.readWordLE,
          a, b, c, d, and_self, ite_true, Option.some.injEq]
        exact total
    contradiction
  contradiction

private theorem x_control
    (accepted : check (.x86 win) rows labels owner external image = true) (lookup : rows[pc]? = some row)
    (emit : ∀ frame, ((compactSelectedRows rows)[pc]?.getD []).flatMap (X64.emit win frame) =
      [.br branch label])
    (address : resolved (.x86 win) rows labels external pc row label = dest) :
    let bytes := fetch (.x86 win) rows image pc
    let delta := dest - ((Target.x86 win).address 0 rows pc + branch.size)
    (-signedBound ≤ delta ∧ delta < signedBound) ∧
      X64.decodeAll 1 bytes = some [branch.inst (X64.rel32 delta)] ∧
      bytes = X64.encode (branch.inst (X64.rel32 delta)) := by
  let site := (Target.x86 win).address 0 rows pc
  let lab := resolved (.x86 win) rows labels external pc row
  let delta := dest - (site + branch.size)
  obtain ⟨code, placed, bytes, decodes⟩ := checked_x86_row accepted lookup
  rw [xRow, emit] at placed
  change (do
    let inst ← xResolved lab site (.br branch label)
    return [inst]) = some code at placed
  have key : xResolved lab site (.br branch label) =
      (if -signedBound ≤ delta ∧ delta < signedBound then some (branch.inst (X64.rel32 delta)) else none) := by
    subst dest
    rfl
  rw [key] at placed
  split at placed
  next fits =>
    have same : [branch.inst (X64.rel32 delta)] = code := Option.some.inj placed
    subst code
    exact ⟨fits, decodes, by simpa only [List.flatMap_cons, List.flatMap_nil, List.append_nil] using bytes⟩
  contradiction


/-- Both branch encoders reject destinations outside the signed field's
representable range. This includes calls with no reachable return. -/
theorem call_reachable
    (accepted : check target rows labels owner external image = true)
    (lookup : rows[pc]? = some (.call label)) (linked : labels label = some callee) :
    target.Reachable rows pc callee := by
  have selected : (compactSelectedRows rows)[pc]? = some [.call label] := by
    rw [compactSelectedRows, compactSelectedRows_lookup lookup]
    change some (scanSlotReloads (rv64CompactedPrior rows pc) [.call label]).2 = _
    cases rv64CompactedPrior rows pc with
    | none => rfl
    | some op => cases op <;> first | rfl | rename_i loc _; cases loc <;> rfl
  have lab : resolved target rows labels external pc (.call label) label = target.address 0 rows callee := by
    simp only [resolved, rv64ScopedAddress, linked, Option.map_some, Option.getD_some]
  cases target with
  | arm =>
    obtain ⟨disp, next, wf, _⟩ := arm_control (branch := .bl) accepted lookup (by rw [selected]; rfl) lab
    change 0 + 4 * offset a64Words rows callee = 0 + 4 * offset a64Words rows pc + 4 * disp at next
    have exactDisp : disp = offset a64Words rows callee - offset a64Words rows pc := by omega
    subst disp
    exact wf
  | x86 win =>
    have fit := (x_control (branch := .call) accepted lookup (by intro frame; rw [selected]; rfl) lab).1
    simp only [Target.address, Int.zero_add] at fit
    exact fit

private theorem trap_transfer {failure : Failure}
    (accepted : check target rows labels owner external image = true)
    (lookup : rows[pc]? = some (.trap failure)) (origin : Int) :
    runJump target (fetch target rows image pc) (target.address origin rows pc) =
      some (origin + resolved target rows labels external pc (.trap failure) (Rv64.trapLabel failure)) := by
  have selected : (compactSelectedRows rows)[pc]? = some [.trap failure] := by
    rw [compactSelectedRows, compactSelectedRows_lookup lookup]
    change some (scanSlotReloads (rv64CompactedPrior rows pc) [.trap failure]).2 = _
    cases rv64CompactedPrior rows pc with
    | none => rfl
    | some op => cases op <;> first | rfl | rename_i loc _; cases loc <;> rfl
  cases target with
  | arm =>
    have label : A64.trapLabel failure = Rv64.trapLabel failure := by cases failure <;> rfl
    let dest := resolved .arm rows labels external pc (.trap failure) (Rv64.trapLabel failure)
    obtain ⟨disp, next, wf, read⟩ := arm_control (dest := dest) (branch := .b) (label := Rv64.trapLabel failure)
      accepted lookup (by rw [selected, ← label]; rfl) rfl
    simp only [runJump, read, Option.bind_eq_bind, Option.bind_some, (A64.decode_encode _ wf).2]
    change some (origin + 4 * offset a64Words rows pc + 4 * disp) = some (origin + dest)
    change dest = 0 + 4 * offset a64Words rows pc + 4 * disp at next
    congr 1
    omega
  | x86 win =>
    have label : X64.trapLabel failure = Rv64.trapLabel failure := by cases failure <;> rfl
    let dest := resolved (.x86 win) rows labels external pc (.trap failure) (Rv64.trapLabel failure)
    obtain ⟨fits, decodes, bytes⟩ := x_control (dest := dest) (branch := .jmp) (label := Rv64.trapLabel failure)
      accepted lookup (by intro frame; rw [selected, ← label]; rfl) rfl
    let site := (Target.x86 win).address 0 rows pc
    let delta := dest - (site + X64.Br.jmp.size)
    let field := X64.rel32 delta
    have width : (fetch (.x86 win) rows image pc).length = X64.Br.jmp.size := by rw [bytes]; rfl
    rw [runJump, decodes]
    change some ((Target.x86 win).address origin rows pc + (fetch (.x86 win) rows image pc).length +
      (if field < 2 ^ 31 then (field : Int) else (field : Int) - 2 ^ 32)) = some (origin + dest)
    have signed : (if field < 2 ^ 31 then (field : Int) else (field : Int) - 2 ^ 32) = delta := by
      change -signedBound ≤ delta ∧ delta < signedBound at fits
      unfold signedBound at fits
      unfold field X64.rel32
      split <;> omega
    rw [signed, width]
    simp only [delta, site, Target.address, Option.some.injEq]
    omega


/-- A caught explicit trap transfers to the linked handler while keeping
its frame stack and propagating guarded facts. -/
theorem caught_trap {failure : Failure}
    (accepted : check target rows labels owner external image = true)
    (valid : validateFrames rows labels entries owner post certificate = true)
    (lookup : rows[pc]? = some (.trap failure))
    (caught : (scopeAt (fun i => rows[i]?) pc).target failure = some label)
    (linked : labels label = some handler) (owned : owner pc = some active)
    (facts : certificate.holds pc source) (origin : Int) :
    sourceFrameStepC (program rows labels) pc scratch source frames = (.next handler source, frames) ∧
      handler < rows.length ∧ owner handler = some active ∧ certificate.holds handler source ∧
      runJump target (fetch target rows image pc) (target.address origin rows pc) =
        some (target.address origin rows handler) := by
  have failed : sourceRow labels pc (.trap failure) source = .abort failure := rfl
  obtain ⟨inside, owns, holds⟩ := Vesper.CodegenFailScope.ScopedVariants.checked_scoped_guarded_handler
    valid lookup owned facts failed caught linked
  refine ⟨?_, inside, owns, holds, ?_⟩
  · simp [sourceFrameStepC, program, lookup, Vesper.CodegenFailScope.sourceScopedFrameRow,
      Vesper.CodegenFailScope.sourceRowC, failed, caught, jump, linked,
      Vesper.CodegenControlFlow.Calls.advanceFrame]
  · have address (lab : Nat → Int) : rv64ScopedAddress (scopeAt (fun i => rows[i]?) pc)
        (.trap failure) lab (Rv64.trapLabel failure) = lab label := by
      cases failure <;> simp [rv64ScopedAddress, Rv64.trapLabel, caught]
      all_goals simp [Scope.target] at caught
    rw [trap_transfer accepted lookup, resolved, address, linked]
    cases target <;> simp [Target.address]

/-- The decoded terminal instruction transfers to the supplied exit.
The scoped source semantics discard the stack of pending continuations. -/
theorem uncaught_trap {failure : Failure}
    (accepted : check target rows labels owner external image = true)
    (lookup : rows[pc]? = some (.trap failure))
    (uncaught : (scopeAt (fun i => rows[i]?) pc).target failure = none)
    (reserved : labels (Rv64.trapLabel failure) = none) (origin : Int) :
    sourceFrameStepC (program rows labels) pc scratch source frames = (.abort failure, []) ∧
      runJump target (fetch target rows image pc) (target.address origin rows pc) =
        some (origin + external (Rv64.trapLabel failure)) := by
  refine ⟨source_abort lookup (by trivial) rfl uncaught, ?_⟩
  rw [trap_transfer accepted lookup, resolved, unhandled_address _ uncaught, reserved]
  rfl

private theorem advance
    (valid : validateFrames rows labels entries owner post certificate = true)
    (trace : ScopedCallPath rows labels pc source frames next result rest)
    (facts : certificate.holds pc source) (owned : owner pc = some active)
    (checked : CheckedGuardedFrames rows labels owner certificate active frames) :
    ∃ current, owner next = some current ∧ CheckedGuardedFrames rows labels owner certificate current rest := by
  induction trace generalizing active with
  | refl => exact ⟨active, owned, checked⟩
  | step ran _ ih =>
    obtain ⟨_, live, _, owns, ok⟩ := checked_scoped_guarded_frames_preserved valid owned facts checked ran
    exact ih live owns ok

/-- Enter the callee directly from the supplied bytes. This does not
require a return instruction, a continuation certificate or a range
witness for the call branch. -/
theorem checked_call_enter
    (accepted : check target rows labels owner external image = true)
    (valid : validateFrames rows labels entries owner post certificate = true)
    (call : rows[pc]? = some (.call label)) (linked : labels label = some entry)
    (enter : Entry rows entry prologue words) (bound : words * wordSize < frameLimit)
    (owned : owner pc = some active) (facts : certificate.holds pc source)
    (checked : CheckedGuardedFrames rows labels owner certificate active frames)
    (origin : Int) (stack : Stack) (scratch : Store) :
    let initial := enterFrame scratch (callInput scratch source)
    let saved := Frame.mk (pc + 1) source :: frames
    ScopedCallPath rows labels pc source frames (prologue + 1) initial saved ∧
      certificate.holds (prologue + 1) initial ∧
      (∃ active, owner (prologue + 1) = some active ∧
        CheckedGuardedFrames rows labels owner certificate active saved) ∧
      invoke target (fetch target rows image pc) (fetch target rows image prologue)
          (target.address origin rows pc) stack =
        some (target.address origin rows prologue,
          stack.enter (target.address origin rows (pc + 1)) (words * wordSize)) ∧
      (hasOwnedReturn rows owner entry = false →
        ∀ last returned, ScopedCallPath rows labels (prologue + 1) initial saved last returned saved →
          rows[last]? ≠ some .ret) := by
  obtain ⟨path, holds, started, noReturn⟩ := checked_scoped_call_enter valid owned facts checked call
    linked enter target origin stack scratch (call_reachable accepted call linked) bound
  have fetched : fetch target rows image pc = target.callBytes rows pc entry := by
    simpa only [boundary, linked, Option.map_some, Option.getD_some, decide_eq_true_eq] using
      (checked_row accepted call).2
  have row : rows[prologue]? = some (.enter words) := by cases enter <;> assumption
  have code : fetch target rows image prologue = enterBytes target words :=
    of_decide_eq_true (checked_row accepted row).2
  refine ⟨path, holds, ?_, ?_, noReturn⟩
  · exact advance valid path facts owned checked
  · rw [fetched, code]
    cases target <;> exact started


private def slotCount : Nat := 2 ^ 12
private def headerBytes : Int := 2 * (wordSize : Int)

/-- The numeric layout of a frame. No memory values occur in these
bounds. Incoming words must fit below the suspended caller's frame pointer. -/
structure Area where
  limit : Int
  sp : Int
  fp : Int

def Area.child (area : Area) (words : Nat) : Area :=
  ⟨area.fp, area.sp - headerBytes - (words * wordSize : Nat), area.sp - headerBytes⟩

def Area.fits (area : Area) : Option Loc → Prop
  | none => True
  | some (.slot i) | some (.out i) =>
    i < slotCount ∧ area.sp + i * (wordSize : Int) < area.fp
  | some (.inn i) =>
    i + 2 < slotCount ∧ area.fp + (2 + (i : Int)) * wordSize < area.limit
  | some (.heap _) => False

def Area.matchesStack (area : Area) (stack : Stack) : Prop :=
  stack.sp = area.sp ∧ stack.fp = area.fp

private theorem Area.entered {area : Area} (same : area.matchesStack stack) (link : Int) (words : Nat) :
    (area.child words).matchesStack (stack.enter link (words * wordSize)) := by
  have pushed (s : Stack) (v : Int) : (s.push v).sp = s.sp - wordSize := rfl
  simp only [matchesStack, Stack.enter, Stack.allocate, child, pushed, headerBytes, same.1]
  constructor <;> omega

private theorem Area.writes {area : Area} (same : area.matchesStack stack) (loc : Option Loc)
    (fits : area.fits loc) (result : Store) :
    ∃ final, Write area.limit stack result loc final ∧ area.matchesStack final := by
  rcases same with ⟨sp, fp⟩
  cases loc with
  | none => exact ⟨stack, .skip, sp, fp⟩
  | some l =>
    cases l with
    | slot i =>
      obtain ⟨valid, below⟩ := fits
      exact ⟨_, .slot i valid (by rw [sp, fp]; exact below), sp, fp⟩
    | out i =>
      obtain ⟨valid, below⟩ := fits
      exact ⟨_, .out i valid (by rw [sp, fp]; exact below), sp, fp⟩
    | inn i =>
      obtain ⟨valid, below⟩ := fits
      exact ⟨_, .incoming i valid (by rw [fp]; exact below), sp, fp⟩
    | heap => exact False.elim fits

/-- Balanced scoped source steps with only numeric frame bounds. Neither
the physical stack contents nor call displacements are inputs. -/
inductive Projected (rows : List Lir) (labels : Labels) :
    Area → List (Frame Store) → Nat → Store → Nat → Store → Prop where
  | done : Projected rows labels area frames pc source pc source
  | step {area : Area} (lookup : rows[pc]? = some row) (ordinary : leaf row)
      (ran : sourceFrameStepC (program rows labels) pc scratch source frames = (.next next result, frames))
      (fits : area.fits (written labels pc row source)) :
      Projected rows labels area frames pc source next result
  | call {area : Area} (call : rows[pc]? = some (.call label)) (linked : labels label = some entry)
      (enter : Entry rows entry prologue words) (ret : rows[last]? = some .ret)
      (bound : words * wordSize < frameLimit)
      (body : Projected rows labels (area.child words) (⟨pc + 1, source⟩ :: frames) (prologue + 1)
        (enterFrame scratch (callInput scratch source)) last returned) :
      Projected rows labels area frames pc source (pc + 1) (returnOutput source returned)
  | seq (first : Projected rows labels area frames pc source next result)
      (second : Projected rows labels area frames next result stop final) :
      Projected rows labels area frames pc source stop final

private theorem Projected.path
    (trace : Projected rows labels area frames pc source stop result)
    (accepted : check target rows labels owner external image = true)
    (origin : Int) (stack : Stack) (same : area.matchesStack stack) :
    ∃ final, Path rows labels target origin area.limit frames pc source stack stop result final ∧
      area.matchesStack final := by
  induction trace generalizing stack with
  | done => exact ⟨_, .done, same⟩
  | step lookup ordinary ran fits =>
    obtain ⟨final, write, agrees⟩ := Area.writes same _ fits _
    exact ⟨_, .step lookup ordinary ran write, agrees⟩
  | call call linked enter ret bound _ ih =>
    obtain ⟨final, body, _⟩ := ih _ (Area.entered same (target.address origin rows (_ + 1)) _)
    simp only [Area.child, ← same.2] at body
    exact ⟨_, .invoke call linked enter ret (call_reachable accepted call linked) bound body, same⟩
  | seq _ _ ihFirst ihSecond =>
    obtain ⟨mid, first, midOk⟩ := ihFirst _ same
    obtain ⟨final, second, agrees⟩ := ihSecond _ midOk
    exact ⟨_, .seq first second, agrees⟩


/-- Obtain a stack execution from a bounded source path. Every saved
frame pointer and link survives, and the final memory is constructed
from the writes and nested frame operations. -/
theorem Projected.simulates_image
    (trace : Projected rows labels area frames pc source stop result)
    (accepted : check target rows labels owner external image = true)
    (valid : validateFrames rows labels entries owner post certificate = true)
    (owned : owner pc = some active) (facts : certificate.holds pc source)
    (checked : CheckedGuardedFrames rows labels owner certificate active frames)
    (origin : Int) (stack : Stack) (same : area.matchesStack stack) (ordered : stack.sp ≤ stack.fp) :
    ScopedCallPath rows labels pc source frames stop result frames ∧
      certificate.holds stop result ∧
      ∃ final, Fetched rows labels target origin image pc source stack stop result final ∧
        area.matchesStack final ∧ final.sp = stack.sp ∧ final.fp = stack.fp ∧
        final.mem stack.fp = stack.mem stack.fp ∧
        final.mem (stack.fp + wordSize) = stack.mem (stack.fp + wordSize) := by
  obtain ⟨final, path, agrees⟩ := trace.path accepted origin stack same
  obtain ⟨src, holds, fetched, sp, fp, header, link⟩ :=
    checked_scoped_image valid accepted path owned facts checked ordered
  exact ⟨src, holds, final, fetched, agrees, sp, fp, header, link⟩

/-- Bounded scoped prefixes and calls followed by an explicit terminal
trap. This is a stack projection. Successful leaf results and ordinary
source edges are inputs, as for FrameImage.checked_scoped_image. -/
inductive ProjectedAbort (rows : List Lir) (labels : Labels) (failure : Failure) :
    Area → List (Frame Store) → Nat → Store → Prop where
  | trap (lookup : rows[pc]? = some (.trap failure))
      (uncaught : (scopeAt (fun i => rows[i]?) pc).target failure = none) :
      ProjectedAbort rows labels failure area frames pc source
  | seq (first : Projected rows labels area frames pc source next result)
      (rest : ProjectedAbort rows labels failure area frames next result) :
      ProjectedAbort rows labels failure area frames pc source
  | descend {area : Area} (call : rows[pc]? = some (.call label)) (linked : labels label = some entry)
      (enter : Entry rows entry prologue words) (bound : words * wordSize < frameLimit)
      (body : ProjectedAbort rows labels failure (area.child words) (⟨pc + 1, source⟩ :: frames)
        (prologue + 1) (enterFrame scratch (callInput scratch source))) :
      ProjectedAbort rows labels failure area frames pc source

/-- Read the call, prologue and terminal branch from actual image slices.
Unlike a balanced call, a descent never reads the suspended continuation. -/
inductive FetchedAbort (rows : List Lir) (labels : Labels) (target : Target) (origin : Int)
    (image : List Nat) (destination : Int) : Nat → Store → Stack → Prop where
  | trap {failure : Failure} (lookup : rows[pc]? = some (.trap failure))
      (branch : runJump target (fetch target rows image pc) (target.address origin rows pc) =
        some destination) :
      FetchedAbort rows labels target origin image destination pc source stack
  | seq (first : Fetched rows labels target origin image pc source stack next result mid)
      (rest : FetchedAbort rows labels target origin image destination next result mid) :
      FetchedAbort rows labels target origin image destination pc source stack
  | descend (call : rows[pc]? = some (.call label)) (linked : labels label = some entry)
      (enter : Entry rows entry prologue words)
      (started : invoke target (fetch target rows image pc) (fetch target rows image prologue)
        (target.address origin rows pc) stack = some (target.address origin rows prologue, first))
      (body : FetchedAbort rows labels target origin image destination
        (prologue + 1) (enterFrame scratch (callInput scratch source)) first) :
      FetchedAbort rows labels target origin image destination pc source stack

/-- Complete the projected trap transfer through nested calls, including
frames with no return row. This result does not execute the external exit. -/
theorem ProjectedAbort.simulates_image {failure : Failure}
    (trace : ProjectedAbort rows labels failure area frames pc source)
    (accepted : check target rows labels owner external image = true)
    (valid : validateFrames rows labels entries owner post certificate = true)
    (reserved : labels (Rv64.trapLabel failure) = none)
    (owned : owner pc = some active) (facts : certificate.holds pc source)
    (checked : CheckedGuardedFrames rows labels owner certificate active frames)
    (origin : Int) (stack : Stack) (same : area.matchesStack stack) (ordered : stack.sp ≤ stack.fp) :
    SourceAbort rows labels failure pc source frames ∧
      FetchedAbort rows labels target origin image (origin + external (Rv64.trapLabel failure))
        pc source stack := by
  induction trace generalizing active stack with
  | @trap pc area frames source lookup uncaught =>
    exact ⟨⟨_, _, _, .refl, fun _ => source_abort lookup (by trivial) rfl uncaught⟩,
      .trap lookup (uncaught_trap accepted lookup uncaught reserved origin
        (source := source) (scratch := source) (frames := frames)).2⟩
  | seq first _ ih =>
    obtain ⟨path, holds, mid, ran, matchesMid, sp, fp, _⟩ :=
      first.simulates_image accepted valid owned facts checked origin stack same ordered
    obtain ⟨_, owns, live⟩ := advance valid path facts owned checked
    obtain ⟨abort, tail⟩ := ih owns holds live mid matchesMid (by rw [sp, fp]; exact ordered)
    exact ⟨abort.prepend path, .seq ran tail⟩
  | descend call linked enter bound _ ih =>
    obtain ⟨src, holds, ⟨_, owns, live⟩, ran, _⟩ :=
      checked_call_enter accepted valid call linked enter bound owned facts checked origin stack _
    obtain ⟨abort, tail⟩ := ih owns holds live _ (Area.entered same _ _) (by
      simp only [Stack.enter, Stack.allocate]
      omega)
    exact ⟨abort.prepend src, .descend call linked enter ran tail⟩

end Vesper.CodegenCallEncoding.ImageExit

#print axioms Vesper.CodegenCallEncoding.ImageExit.rv64_call_reachable
#print axioms Vesper.CodegenCallEncoding.ImageExit.Balanced.simulates_image
#print axioms Vesper.CodegenCallEncoding.ImageExit.SourceAbort.prepend
#print axioms Vesper.CodegenCallEncoding.ImageExit.Aborts.simulates_image
#print axioms Vesper.CodegenCallEncoding.ImageExit.Balanced.returns_from_entry
#print axioms Vesper.CodegenCallEncoding.ImageExit.Aborts.from_entry
#print axioms Vesper.CodegenCallEncoding.ImageExit.direct_return_from_entry
#print axioms Vesper.CodegenCallEncoding.ImageExit.direct_return_witness
#print axioms Vesper.CodegenCallEncoding.ImageExit.call_reachable
#print axioms Vesper.CodegenCallEncoding.ImageExit.caught_trap
#print axioms Vesper.CodegenCallEncoding.ImageExit.uncaught_trap
#print axioms Vesper.CodegenCallEncoding.ImageExit.checked_call_enter
#print axioms Vesper.CodegenCallEncoding.ImageExit.Projected.simulates_image
#print axioms Vesper.CodegenCallEncoding.ImageExit.ProjectedAbort.simulates_image
