import CodegenCallEncoding

/-!
# Reading the stack projection from compacted AArch64 and x86-64 images

Check a complete, contiguous vector of function-body bytes. The caller
provides symbol addresses for external exits relative to this vector.
The loader and extra copies of abort stubs between functions are outside
this layout. The frame proof observes the stack effects of successful
leaf instructions, with the scoped source control edge and encoded R0
result as inputs. It uses the decoded call, prologue, trailing stack
store and epilogue from the supplied image.
-/
namespace Vesper.CodegenCallEncoding.FrameImage
open Vesper.VerifiedCodegen Vesper.CodegenCallEncoding.FrameBytes
open Vesper.CodegenControlFlow (Labels)
open Vesper.CodegenFlowValidation (program)
open Vesper.CodegenControlFlow.Calls (Frame returnOutput callInput enterFrame)
open Vesper.CodegenFlowValidation.CallSummaries
open Vesper.CodegenFailScope.ScopedCertificates (sourceFrameStepC)
open Vesper.CodegenFailScope.ScopedVariants (validateFrames checked_scoped_guarded_frames_preserved)

private def instructionSize : Int := 4
private def stackWord : Nat := 8
private def relBound : Int := 2 ^ 31

/-- The frame size field is used by the Windows epilogue. A named entry
has a zero-width marker before its ENTER instruction. -/
def allocation (rows : List Lir) (entry : Nat) : Option Nat :=
  match rows[entry]? with
  | some (.enter words) => some words
  | some (.label _) =>
    match rows[entry + 1]? with
    | some (.enter words) => some words
    | _ => none
  | _ => none

private theorem entry_allocation (site : Entry rows entry first words) :
    allocation rows entry = some words ∧ rows[first]? = some (.enter words) := by
  cases site with
  | direct row => simp only [allocation, row, and_self]
  | named label row => simp only [allocation, label, row, and_self]

/-- Extract the precise byte range of the compacted source row. -/
def fetch (target : Target) (rows : List Lir) (image : List Nat) (pc : Nat) : List Nat :=
  let start := target.address 0 rows pc
  let stop := target.address 0 rows (pc + 1)
  (image.drop start.toNat).take (stop - start).toNat

def armResolved (address : Nat → Int) (site : Int) : A64.Item → Option A64.Inst
  | .ins instr => some instr
  | .br branch label =>
    let delta := address label - site
    if delta % instructionSize = 0 then some (branch.inst (delta / instructionSize)) else none

def xResolved (address : Nat → Int) (site : Int) : X64.Item → Option X64.Inst
  | .ins instr => some instr
  | .br branch label =>
    let delta := address label - (site + branch.size)
    if -relBound ≤ delta ∧ delta < relBound then some (branch.inst (X64.rel32 delta)) else none

def armRow (address : Nat → Int) (site : Int) (ops : List M) : Option (List A64.Inst) :=
  (ops.flatMap A64.emit).foldr (fun item rest pos => do
    let instr ← armResolved address pos item
    return instr :: (← rest (pos + instructionSize))) (fun _ => some []) site

def xRow (address : Nat → Int) (site : Int) (win : Bool) (frame : Nat)
    (ops : List M) : Option (List X64.Inst) :=
  (ops.flatMap (X64.emit win frame)).foldr (fun item rest pos => do
    let instr ← xResolved address pos item
    return instr :: (← rest (pos + item.size))) (fun _ => some []) site

def resolved (target : Target) (rows : List Lir) (labels : Labels) (external : Nat → Int)
    (pc : Nat) (row : Lir) : Nat → Int :=
  let lookup := fun label => ((labels label).map (target.address 0 rows)).getD (external label)
  rv64ScopedAddress (Vesper.CodegenFailScope.scopeAt (fun i => rows[i]?) pc) row lookup

def instructionsMatch (target : Target) (address : Nat → Int) (site : Int) (frame : Nat)
    (ops : List M) (bytes : List Nat) : Bool :=
  match target with
  | .arm =>
    match armRow address site ops with
    | some code =>
      code.all (fun i => decide i.Wf) && decide (bytes = code.flatMap fun i => A64.bytes (A64.encode i))
    | none => false
  | .x86 win =>
    match xRow address site win frame ops with
    | some code => code.all (fun i => decide i.Wf) && decide (bytes = code.flatMap X64.encode)
    | none => false

def enterBytes (target : Target) (words : Nat) : List Nat :=
  match target with
  | .arm => armCode (.enter words)
  | .x86 win => xCode win 0 (.enter words)

def leaveBytes (target : Target) (words : Nat) : List Nat :=
  match target with
  | .arm => armCode .leave
  | .x86 win => xCode win (words * stackWord) .leave

def storeBytes (target : Target) (loc : Loc) : List Nat :=
  match target with
  | .arm => armCode (.st loc .r0)
  | .x86 win => xCode win 0 (.st loc .r0)

def suffix (bytes : List Nat) (len : Nat) := bytes.drop (bytes.length - len)

/-- Check boundaries used by the projection independently of instruction
resolution. A call needs a real label and a return needs an owned prologue. -/
def boundary (target : Target) (rows : List Lir) (labels : Labels) (frame : Option Nat)
    (pc : Nat) (row : Lir) (bytes : List Nat) : Bool :=
  match row with
  | .call label => ((labels label).map fun entry =>
      decide (bytes = target.callBytes rows pc entry)).getD false
  | .enter words => decide (bytes = enterBytes target words)
  | .ret => (frame.map fun words => decide (bytes = leaveBytes target words)).getD false
  | _ =>
    match (select row).getLast? with
    | some (.st loc .r0) =>
      let expected := storeBytes target loc
      decide (suffix bytes expected.length = expected)
    | _ => true

def checkRow (target : Target) (rows : List Lir) (labels : Labels) (owner : Nat → Option Nat)
    (external : Nat → Int) (image : List Nat) (pc : Nat) (row : Lir) : Bool :=
  let frame := (owner pc).bind (allocation rows)
  let bytes := fetch target rows image pc
  let address := resolved target rows labels external pc row
  let ops := (compactSelectedRows rows)[pc]?.getD []
  instructionsMatch target address (target.address 0 rows pc) (frame.getD 0 * stackWord) ops bytes &&
    boundary target rows labels frame pc row bytes

def check (target : Target) (rows : List Lir) (labels : Labels) (owner : Nat → Option Nat)
    (external : Nat → Int) (image : List Nat) : Bool :=
  decide ((image.length : Int) = target.address 0 rows rows.length) &&
    rows.zipIdx.all fun (row, pc) => checkRow target rows labels owner external image pc row

theorem checked_row (accepted : check target rows labels owner external image = true)
    (lookup : rows[pc]? = some row) :
    instructionsMatch target (resolved target rows labels external pc row) (target.address 0 rows pc)
      (((owner pc).bind (allocation rows)).getD 0 * stackWord)
      ((compactSelectedRows rows)[pc]?.getD []) (fetch target rows image pc) = true ∧
    boundary target rows labels ((owner pc).bind (allocation rows)) pc row (fetch target rows image pc) = true := by
  simp only [check, Bool.and_eq_true] at accepted
  have ok := List.all_eq_true.mp accepted.2 (row, pc)
    (List.mk_mem_zipIdx_iff_getElem?.mpr lookup)
  simpa only [checkRow, Bool.and_eq_true] using ok

theorem checked_arm_row (accepted : check .arm rows labels owner external image = true)
    (lookup : rows[pc]? = some row) :
    ∃ code, armRow (resolved .arm rows labels external pc row) (Target.arm.address 0 rows pc)
        ((compactSelectedRows rows)[pc]?.getD []) = some code ∧
      fetch .arm rows image pc = code.flatMap (fun i => A64.bytes (A64.encode i)) ∧
      ∀ i ∈ code, (A64.encode i < 2 ^ 32 ∧ A64.decode (A64.encode i) = some i) := by
  have corresponds := (checked_row accepted lookup).1
  simp only [instructionsMatch] at corresponds
  split at corresponds
  next code placed =>
    simp only [Bool.and_eq_true] at corresponds
    have pair := corresponds
    exact ⟨code, placed, of_decide_eq_true pair.2, fun i h =>
      A64.decode_encode i (of_decide_eq_true (List.all_eq_true.mp pair.1 i h))⟩
  contradiction

theorem checked_x86_row (accepted : check (.x86 win) rows labels owner external image = true)
    (lookup : rows[pc]? = some row) :
    ∃ code, xRow (resolved (.x86 win) rows labels external pc row)
        ((Target.x86 win).address 0 rows pc) win (((owner pc).bind (allocation rows)).getD 0 * stackWord)
        ((compactSelectedRows rows)[pc]?.getD []) = some code ∧
      fetch (.x86 win) rows image pc = code.flatMap X64.encode ∧
      X64.decodeAll code.length (fetch (.x86 win) rows image pc) = some code := by
  have corresponds := (checked_row accepted lookup).1
  simp only [instructionsMatch] at corresponds
  split at corresponds
  next code placed =>
    simp only [Bool.and_eq_true] at corresponds
    have pair := corresponds
    have same := of_decide_eq_true pair.2
    refine ⟨code, placed, same, ?_⟩
    rw [same]
    exact X64.decodeAll_encodeAll code
      (fun i h => of_decide_eq_true (List.all_eq_true.mp pair.1 i h)) _ (Nat.le_refl _)
  contradiction

private theorem checked_call (accepted : check target rows labels owner external image = true)
    (lookup : rows[pc]? = some (.call label)) (linked : labels label = some entry) :
    fetch target rows image pc = target.callBytes rows pc entry := by
  have shape := (checked_row accepted lookup).2
  simpa only [boundary, linked, Option.map_some, Option.getD_some, decide_eq_true_eq] using shape

private theorem checked_entry (accepted : check target rows labels owner external image = true)
    (entry : Entry rows pc prologue words) :
    fetch target rows image prologue = enterBytes target words := by
  have shape := (checked_row accepted (entry_allocation entry).2).2
  exact of_decide_eq_true shape

private theorem checked_leave (accepted : check target rows labels owner external image = true)
    (entry : Entry rows pc prologue words) (owned : owner last = some pc)
    (lookup : rows[last]? = some .ret) :
    fetch target rows image last = leaveBytes target words := by
  have shape := (checked_row accepted lookup).2
  simpa only [boundary, owned, Option.bind_some, (entry_allocation entry).1, Option.map_some,
    Option.getD_some, decide_eq_true_eq] using shape

private theorem checked_store (accepted : check target rows labels owner external image = true)
    (lookup : rows[pc]? = some row) (ordinary : leaf row)
    (changed : written labels pc row source = some loc) :
    suffix (fetch target rows image pc) (storeBytes target loc).length = storeBytes target loc := by
  have shape := (checked_row accepted lookup).2
  have endStore : (select row).getLast? = some (.st loc .r0) := by
    unfold written at changed
    split at changed
    · split at changed
      next saved last =>
        cases changed
        exact last
      contradiction
    contradiction
  cases row <;> simp only [leaf] at ordinary <;> first
    | contradiction
    | simpa only [boundary, endStore, decide_eq_true_eq] using shape

def commit (target : Target) (bytes : List Nat) (s : Stack) (result : Store) : Option Loc → Option Stack
  | none => some s
  | some loc =>
    let store := suffix bytes (storeBytes target loc).length
    match target with
    | .arm => armStore store s (enc (result loc))
    | .x86 _ => xStore store s (enc (result loc))

def invoke (target : Target) (call prologue : List Nat) (site : Int) (s : Stack) :
    Option (Int × Stack) := do
  match target with
  | .arm =>
    let (dest, link) ← runA64Call (← Rv64.Sem.readWordLE call) site
    return (dest, ← armEnter prologue s link)
  | .x86 _ =>
    let (dest, sp, memory) ← runX64Call call site s.sp s.mem
    return (dest, ← xEnter prologue { s with sp := sp, mem := memory })

def leave (target : Target) (epilogue : List Nat) (s : Stack) : Option (Int × Stack) :=
  match target with
  | .arm => armLeave epilogue s
  | .x86 _ => xLeave epilogue s

private theorem fetch_commit (accepted : check target rows labels owner external image = true)
    (lookup : rows[pc]? = some row) (ordinary : leaf row) (s : Stack) (result source : Store) :
    commit target (fetch target rows image pc) s result (written labels pc row source) =
      target.commit s result (written labels pc row source) := by
  cases shape : written labels pc row source with
  | none => rfl
  | some loc =>
    have reads := checked_store accepted lookup ordinary shape
    simp only [commit, reads]
    cases target <;> rfl

private theorem fetch_invoke (accepted : check target rows labels owner external image = true)
    (call : rows[pc]? = some (.call label)) (linked : labels label = some entry)
    (enter : Entry rows entry prologue words) (site : Int) (s : Stack) :
    invoke target (fetch target rows image pc) (fetch target rows image prologue) site s =
      target.invoke (target.callBytes rows pc entry) site words s := by
  rw [checked_call accepted call linked, checked_entry accepted enter]
  cases target <;> rfl

private theorem fetch_leave (accepted : check target rows labels owner external image = true)
    (entry : Entry rows pc prologue words) (owned : owner last = some pc)
    (lookup : rows[last]? = some .ret) (s : Stack) :
    leave target (fetch target rows image last) s = target.leave s words := by
  rw [checked_leave accepted entry owned lookup]
  cases target <;> rfl

/-- A projected execution over bytes in the supplied image. No expected
prologue, callee frame size or continuation is passed to the epilogue. -/
inductive Fetched (rows : List Lir) (labels : Labels) (target : Target) (origin : Int) (image : List Nat) :
    Nat → Store → Stack → Nat → Store → Stack → Prop where
  | done : Fetched rows labels target origin image pc source s pc source s
  | step (lookup : rows[pc]? = some row) (ordinary : leaf row)
      (ran : sourceFrameStepC (program rows labels) pc scratch source frames = (.next next result, frames))
      (store : commit target (fetch target rows image pc) s result (written labels pc row source) = some t) :
      Fetched rows labels target origin image pc source s next result t
  | call (site : rows[pc]? = some (.call label)) (linked : labels label = some entry)
      (enter : Entry rows entry prologue words) (ret : rows[last]? = some .ret)
      (called : invoke target (fetch target rows image pc) (fetch target rows image prologue)
        (target.address origin rows pc) s = some (target.address origin rows prologue, first))
      (body : Fetched rows labels target origin image (prologue + 1)
        (enterFrame scratch (callInput scratch source)) first last returned t)
      (exited : leave target (fetch target rows image last) t =
        some (target.address origin rows (pc + 1), final)) :
      Fetched rows labels target origin image pc source s (pc + 1) (returnOutput source returned) final
  | seq (first : Fetched rows labels target origin image pc source s middle midStore midStack)
      (second : Fetched rows labels target origin image middle midStore midStack stop result t) :
      Fetched rows labels target origin image pc source s stop result t

open Vesper.CodegenFlowValidation.VariantFacts (VariantCertificate)

private def Ready (rows : List Lir) (labels : Labels) (owner : Nat → Option Nat)
    (certificate : VariantCertificate) (pc : Nat) (source : Store) (frames : List (Frame Store)) : Prop :=
  certificate.holds pc source ∧
    ∃ active, owner pc = some active ∧ CheckedGuardedFrames rows labels owner certificate active frames

private theorem Ready.advance (valid : validateFrames rows labels entries owner post certificate = true)
    (path : ScopedCallPath rows labels pc source frames stop result rest)
    (ready : Ready rows labels owner certificate pc source frames) :
    Ready rows labels owner certificate stop result rest := by
  induction path with
  | refl => exact ready
  | step ran _ ih =>
    obtain ⟨holds, _, owns, saved⟩ := ready
    exact ih (checked_scoped_guarded_frames_preserved valid owns holds saved ran).2

private theorem Ready.return_owner (call : rows[pc]? = some (.call label))
    (linked : labels label = some entry)
    (ready : Ready rows labels owner certificate last returned (⟨pc + 1, source⟩ :: frames)) :
    owner last = some entry := by
  obtain ⟨_, active, owns, stack⟩ := ready
  cases stack with
  | push called jumps _ _ _ =>
    rw [call] at called
    cases called
    exact owns.trans (jumps.symm.trans linked)

private theorem fetches (valid : validateFrames rows labels entries owner post certificate = true)
    (accepted : check target rows labels owner external image = true)
    (path : Path rows labels target origin limit frames pc source s stop result t)
    (ready : Ready rows labels owner certificate pc source frames) :
    Fetched rows labels target origin image pc source s stop result t := by
  induction path with
  | done => exact .done
  | step lookup ordinary ran write =>
    refine .step lookup ordinary ran ?_
    rw [fetch_commit accepted lookup ordinary]
    exact (write.decoded target).2
  | @invoke pc label entry prologue words last s source frames scratch returned t limit
      call linked enter ret reachable bound body ih =>
    obtain ⟨facts, active, owned, stack⟩ := ready
    obtain ⟨started, _, called, _⟩ :=
      checked_scoped_call_enter valid owned facts stack call linked enter target origin s scratch reachable bound
    have atEntry := Ready.advance valid started (show Ready rows labels owner certificate pc source frames
      from ⟨facts, active, owned, stack⟩)
    have atReturn := Ready.advance valid body.simulates.1 atEntry
    have lastOwner := Ready.return_owner call linked atReturn
    refine .call call linked enter ret ?_ (ih atEntry) ?_
    · rw [fetch_invoke accepted call linked enter]
      exact called
    · rw [fetch_leave accepted enter lastOwner ret]
      exact target.leave_bytes bound body.simulates.2.1
  | seq first _ ihFirst ihSecond =>
    exact .seq (ihFirst ready) (ihSecond (Ready.advance valid first.simulates.1 ready))

/-- An accepted image supports the certified balanced trace directly from its
bytes, including Windows frame-size restoration. The return-word and prior
frame-pointer premises are discharged by the frame proof. -/
theorem checked_scoped_image (valid : validateFrames rows labels entries owner post certificate = true)
    (accepted : check target rows labels owner external image = true)
    (path : Path rows labels target origin limit frames pc source s stop result t)
    (owned : owner pc = some active) (facts : certificate.holds pc source)
    (checked : CheckedGuardedFrames rows labels owner certificate active frames)
    (ordered : s.sp ≤ s.fp) :
    ScopedCallPath rows labels pc source frames stop result frames ∧
    certificate.holds stop result ∧
    Fetched rows labels target origin image pc source s stop result t ∧
    t.sp = s.sp ∧ t.fp = s.fp ∧ t.mem s.fp = s.mem s.fp ∧
    t.mem (s.fp + stackWord) = s.mem (s.fp + stackWord) := by
  obtain ⟨ran, holds, _, sp, fp, kept⟩ :=
    checked_scoped_frame_bytes valid path owned facts checked ordered
  have width : (8 : Int) = stackWord := rfl
  refine ⟨ran, holds, fetches valid accepted path ⟨facts, active, owned, checked⟩, sp, fp,
    kept _ (Int.le_refl _) (.inl ?_), kept _ ?_ (.inl ?_)⟩
  · change s.fp < s.fp + 2 * (8 : Int)
    omega
  · omega
  · change s.fp + stackWord < s.fp + 2 * (8 : Int)
    omega

private theorem same_fetch
    (left : check target rows labels owner external first = true)
    (right : check target rows labels owner external second = true)
    (lookup : rows[pc]? = some row) :
    fetch target rows first pc = fetch target rows second pc := by
  cases target with
  | arm =>
    obtain ⟨code, a, bytes, _⟩ := checked_arm_row left lookup
    obtain ⟨other, b, otherBytes, _⟩ := checked_arm_row right lookup
    cases Option.some.inj (a.symm.trans b)
    exact bytes.trans otherBytes.symm
  | x86 win =>
    obtain ⟨code, a, bytes, _⟩ := checked_x86_row left lookup
    obtain ⟨other, b, otherBytes, _⟩ := checked_x86_row right lookup
    cases Option.some.inj (a.symm.trans b)
    exact bytes.trans otherBytes.symm

private theorem address_order (target : Target) (rows : List Lir) (pc : Nat) :
    0 ≤ target.address 0 rows pc ∧ target.address 0 rows pc ≤ target.address 0 rows (pc + 1) := by
  cases target with
  | arm =>
    change 0 ≤ 0 + 4 * offset a64Words rows pc ∧
      0 + 4 * offset a64Words rows pc ≤ 0 + 4 * offset a64Words rows (pc + 1)
    simp only [offset, List.take_add_one, List.flatten_append, List.map_append,
      List.sum_append, Int.natCast_add]
    omega
  | x86 win =>
    simp only [Target.address, offset, List.take_add_one, List.flatten_append,
      List.map_append, List.sum_append, Int.natCast_add]
    omega

private theorem extend (target : Target) (rows : List Lir) (bytes : List Nat) (pc : Nat) :
    bytes.take (target.address 0 rows (pc + 1)).toNat =
      bytes.take (target.address 0 rows pc).toNat ++ fetch target rows bytes pc := by
  obtain ⟨nonneg, ordered⟩ := address_order target rows pc
  have total : (target.address 0 rows pc).toNat +
      (target.address 0 rows (pc + 1) - target.address 0 rows pc).toNat =
        (target.address 0 rows (pc + 1)).toNat := by omega
  rw [← total, List.take_add]
  rfl

/-- For fixed source rows, addresses and stack-frame ownership, the checker
accepts at most one byte vector. This covers changes to any byte in a leaf
instruction as well as frame bytes, truncation and added trailing data. -/
theorem checked_image_unique
    (left : check target rows labels owner external first = true)
    (right : check target rows labels owner external second = true) : first = second := by
  have same : ∀ pc, pc ≤ rows.length →
      first.take (target.address 0 rows pc).toNat = second.take (target.address 0 rows pc).toNat := by
    intro pc bound
    induction pc with
    | zero => cases target <;> rfl
    | succ pc ih =>
      have inside : pc < rows.length := bound
      rw [extend, extend, ih (Nat.le_of_lt inside),
        same_fetch left right (List.getElem?_eq_getElem inside)]
  have final := same rows.length (Nat.le_refl _)
  simp only [check, Bool.and_eq_true, decide_eq_true_eq] at left right
  rw [List.take_of_length_le (by omega), List.take_of_length_le (by omega)] at final
  exact final

theorem changed_image_rejected
    (accepted : check target rows labels owner external image = true)
    (different : changed ≠ image) : check target rows labels owner external changed = false := by
  cases verdict : check target rows labels owner external changed with
  | false => rfl
  | true => exact False.elim (different (checked_image_unique verdict accepted))

end Vesper.CodegenCallEncoding.FrameImage

#print axioms Vesper.CodegenCallEncoding.FrameImage.checked_row
#print axioms Vesper.CodegenCallEncoding.FrameImage.checked_arm_row
#print axioms Vesper.CodegenCallEncoding.FrameImage.checked_x86_row
#print axioms Vesper.CodegenCallEncoding.FrameImage.checked_scoped_image
#print axioms Vesper.CodegenCallEncoding.FrameImage.checked_image_unique
#print axioms Vesper.CodegenCallEncoding.FrameImage.changed_image_rejected
