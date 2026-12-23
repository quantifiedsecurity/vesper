namespace VesperProofs.FiberSwitchX86

/-!
SysV projection of the `swap_stacks` routine of @vesper/fiber-abi, ABI v2.
The companion definition switch_x86_code is the complete symbol of the linked
image the compiler builds.
The decoder accepts only the instruction forms below, with RET at the end.
Memory is the aligned-word view of little-endian memory, indexed by byte
address. Only the FP instructions access subwords. Natural stack addresses
denote nonwrapping effective addresses under the frame bounds below.
-/

def wordBytes : Nat := 8
def stackAlign : Nat := 16
def frameBytes : Nat := 64
def retOffset : Nat := 56
def r15Offset : Nat := 8
def r14Offset : Nat := 16
def r13Offset : Nat := 24
def r12Offset : Nat := 32
def rbxOffset : Nat := 40
def rbpOffset : Nat := 48
def addressLimit : Nat := 2 ^ 64

-- The first cell has MXCSR at +0, the x87 control word at +4 and two
-- bytes of untouched padding at +6. Other cells are complete GPR words.
structure Cell where
  low : UInt32
  middle : UInt16
  high : UInt16

def splitWord (x : UInt64) : Cell :=
  ⟨UInt32.ofNat x.toNat, UInt16.ofNat (x.toNat / 2^32), UInt16.ofNat (x.toNat / 2^48)⟩

def Cell.word (x : Cell) : UInt64 :=
  UInt64.ofNat (x.low.toNat + 2^32 * x.middle.toNat + 2^48 * x.high.toNat)

theorem word_roundtrip (x : UInt64) : (splitWord x).word = x := by
  apply UInt64.toNat_inj.mp
  have bound := x.toNat_lt
  simp only [Cell.word, splitWord, UInt64.toNat_ofNat', UInt32.toNat_ofNat', UInt16.toNat_ofNat']
  omega

abbrev Memory := Nat → Cell

def put (mem : Memory) (addr : Nat) (cell : Cell) : Memory :=
  fun atAddr => if atAddr = addr then cell else mem atAddr

structure Preserved where
  rbp : UInt64
  rbx : UInt64
  r12 : UInt64
  r13 : UInt64
  r14 : UInt64
  r15 : UInt64
  mxcsr : UInt32
  control : UInt16

structure Machine where
  saved : Preserved
  rsp : Nat
  rdi : Nat
  rsi : Nat
  rdx : UInt64
  rax : UInt64
  rip : UInt64
  mem : Memory

-- The registers a switch preserves, in the order of the saved frame.
inductive Reg where
  | r15 | r14 | r13 | r12 | rbx | rbp
  deriving DecidableEq

def Preserved.get (p : Preserved) : Reg → UInt64
  | .r15 => p.r15
  | .r14 => p.r14
  | .r13 => p.r13
  | .r12 => p.r12
  | .rbx => p.rbx
  | .rbp => p.rbp

def Preserved.set (p : Preserved) (v : UInt64) : Reg → Preserved
  | .r15 => { p with r15 := v }
  | .r14 => { p with r14 := v }
  | .r13 => { p with r13 := v }
  | .r12 => { p with r12 := v }
  | .rbx => { p with rbx := v }
  | .rbp => { p with rbp := v }

inductive Instruction where
  | reserve (bytes : Nat) | release (bytes : Nat) | stmxcsr | fnstcw4
  | store (reg : Reg) (offset : Nat) | load (reg : Reg) (offset : Nat)
  | storeRsp | installRsp | ldmxcsr | fldcw4 | movRaxRdx | ret
  deriving DecidableEq

-- `LEA RSP,[RSP+disp8]` moves the stack pointer by a signed byte.
def signedByte : Nat := 256
def negativeFrom : Nat := 128

def adjust (disp : UInt8) : Instruction :=
  if disp.toNat < negativeFrom then .release disp.toNat
  else .reserve (signedByte - disp.toNat)

-- The ModRM byte of `MOV [RSP+disp8]`, with REX.R selecting the high GPRs.
def lowRegister : UInt8 → Option Reg
  | 0x5c => some .rbx
  | 0x6c => some .rbp
  | _ => none

def highRegister : UInt8 → Option Reg
  | 0x64 => some .r12
  | 0x6c => some .r13
  | 0x74 => some .r14
  | 0x7c => some .r15
  | _ => none

-- The REX, ModRM and SIB bytes fix the base register and operand width, and
-- the x87 and MOV forms require the one-byte displacement.
def decode : List UInt8 → Option (List Instruction)
  | 0x48 :: 0x8d :: 0x64 :: 0x24 :: d :: tail => (adjust d :: ·) <$> decode tail
  | 0x0f :: 0xae :: 0x1c :: 0x24 :: tail => (.stmxcsr :: ·) <$> decode tail
  | 0xd9 :: 0x7c :: 0x24 :: 0x04 :: tail => (.fnstcw4 :: ·) <$> decode tail
  | 0x48 :: 0x89 :: 0x27 :: tail => (.storeRsp :: ·) <$> decode tail
  | 0x48 :: 0x89 :: 0xf4 :: tail => (.installRsp :: ·) <$> decode tail
  | 0x0f :: 0xae :: 0x14 :: 0x24 :: tail => (.ldmxcsr :: ·) <$> decode tail
  | 0xd9 :: 0x6c :: 0x24 :: 0x04 :: tail => (.fldcw4 :: ·) <$> decode tail
  | 0x48 :: 0x89 :: 0xd0 :: tail => (.movRaxRdx :: ·) <$> decode tail
  | 0x48 :: 0x89 :: m :: 0x24 :: d :: tail =>
    (lowRegister m).bind fun r => (.store r d.toNat :: ·) <$> decode tail
  | 0x4c :: 0x89 :: m :: 0x24 :: d :: tail =>
    (highRegister m).bind fun r => (.store r d.toNat :: ·) <$> decode tail
  | 0x48 :: 0x8b :: m :: 0x24 :: d :: tail =>
    (lowRegister m).bind fun r => (.load r d.toNat :: ·) <$> decode tail
  | 0x4c :: 0x8b :: m :: 0x24 :: d :: tail =>
    (highRegister m).bind fun r => (.load r d.toNat :: ·) <$> decode tail
  | [0xc3] => some [.ret]
  | _ => none

def instructions : List Instruction :=
  [.reserve retOffset, .stmxcsr, .fnstcw4, .store .r15 r15Offset, .store .r14 r14Offset,
   .store .r13 r13Offset, .store .r12 r12Offset, .store .rbx rbxOffset,
   .store .rbp rbpOffset, .storeRsp, .installRsp, .ldmxcsr, .fldcw4,
   .load .r15 r15Offset, .load .r14 r14Offset, .load .r13 r13Offset,
   .load .r12 r12Offset, .load .rbx rbxOffset, .load .rbp rbpOffset, .movRaxRdx,
   .release retOffset, .ret]

theorem decode_switch : decode switch_x86_code = some instructions := by decide

def step (s : Machine) : Instruction → Machine
  | .reserve n => { s with rsp := s.rsp - n }
  | .release n => { s with rsp := s.rsp + n }
  | .stmxcsr => { s with mem := put s.mem s.rsp {s.mem s.rsp with low := s.saved.mxcsr} }
  | .fnstcw4 => { s with mem := put s.mem s.rsp {s.mem s.rsp with middle := s.saved.control} }
  | .store r off => { s with mem := put s.mem (s.rsp + off) (splitWord (s.saved.get r)) }
  | .load r off => { s with saved := s.saved.set (s.mem (s.rsp + off)).word r }
  | .storeRsp => { s with mem := put s.mem s.rdi (splitWord (UInt64.ofNat s.rsp)) }
  | .installRsp => { s with rsp := s.rsi }
  | .ldmxcsr => { s with saved := {s.saved with mxcsr := (s.mem s.rsp).low} }
  | .fldcw4 => { s with saved := {s.saved with control := (s.mem s.rsp).middle} }
  | .movRaxRdx => { s with rax := s.rdx }
  | .ret => { s with rip := (s.mem s.rsp).word, rsp := s.rsp + wordBytes }

def execute (bytes : List UInt8) (s : Machine) : Option Machine :=
  (decode bytes).map fun ops => ops.foldl step s

def readFrame (mem : Memory) (base : Nat) : Preserved :=
  ⟨(mem (base + rbpOffset)).word, (mem (base + rbxOffset)).word,
   (mem (base + r12Offset)).word, (mem (base + r13Offset)).word,
   (mem (base + r14Offset)).word, (mem (base + r15Offset)).word,
   (mem base).low, (mem base).middle⟩

def savedMemory (s : Machine) (base : Nat) : Memory :=
  let m := put s.mem base {s.mem base with low := s.saved.mxcsr}
  let m := put m base {m base with middle := s.saved.control}
  let m := put m (base + r15Offset) (splitWord s.saved.r15)
  let m := put m (base + r14Offset) (splitWord s.saved.r14)
  let m := put m (base + r13Offset) (splitWord s.saved.r13)
  let m := put m (base + r12Offset) (splitWord s.saved.r12)
  let m := put m (base + rbxOffset) (splitWord s.saved.rbx)
  let m := put m (base + rbpOffset) (splitWord s.saved.rbp)
  put m s.rdi (splitWord (UInt64.ofNat base))

theorem execution (s : Machine) (base : Nat) (entry : s.rsp = base + retOffset) :
    let mem := savedMemory s base
    execute switch_x86_code s = some {s with
      saved := readFrame mem s.rsi, rsp := s.rsi + frameBytes, rax := s.rdx,
      rip := (mem (s.rsi + retOffset)).word, mem := mem} := by
  rw [execute, decode_switch]
  cases s
  simp only at entry
  subst_vars
  rfl

-- The caller supplies mapped memory, legal FP control words for the
-- current processor, and executable return targets. The ISA fragment
-- assumes x87/SSE are enabled, no pending unmasked fault, an empty x87
-- stack, SysV call discipline and no active shadow stack or cross-switch
-- unwinding. Flags, vector data and caller-saved scratch are not observed.
structure Platform where
  readable : Nat → Prop
  writable : Nat → Prop
  executable : UInt64 → Prop
  legalFP : UInt32 → UInt16 → Prop

def disjoint (x n y m : Nat) : Prop := x + n ≤ y ∨ y + m ≤ x

structure Valid (p : Platform) (s : Machine) (base : Nat) : Prop where
  entry : s.rsp = base + retOffset
  currentAligned : base % stackAlign = 0
  targetAligned : s.rsi % stackAlign = 0
  slotAligned : s.rdi % wordBytes = 0
  currentFits : base + frameBytes < addressLimit
  targetFits : s.rsi + frameBytes < addressLimit
  slotFits : s.rdi + wordBytes ≤ addressLimit
  separateStacks : disjoint base frameBytes s.rsi frameBytes
  separateSlot : disjoint base frameBytes s.rdi wordBytes
  separateTarget : disjoint s.rsi frameBytes s.rdi wordBytes
  writeStack : ∀ a, base ≤ a → a < base + retOffset → p.writable a
  writeSlot : ∀ a, s.rdi ≤ a → a < s.rdi + wordBytes → p.writable a
  readStack : ∀ a, s.rsi ≤ a → a < s.rsi + frameBytes → p.readable a
  sourceReturn : p.executable (s.mem s.rsp).word
  targetReturn : p.executable (s.mem (s.rsi + retOffset)).word
  sourceFP : p.legalFP s.saved.mxcsr s.saved.control
  targetFP : p.legalFP (s.mem s.rsi).low (s.mem s.rsi).middle

theorem save_frame (s : Machine) (base : Nat)
    (separate : disjoint base frameBytes s.rdi wordBytes) :
    readFrame (savedMemory s base) base = s.saved ∧
    (savedMemory s base base).high = (s.mem base).high := by
  unfold disjoint frameBytes wordBytes at separate
  simp (disch := omega) [ite_eq_right, readFrame, savedMemory, put, rbpOffset, rbxOffset, r12Offset,
    r13Offset, r14Offset, r15Offset, word_roundtrip]

theorem memory_outside (s : Machine) (base a : Nat)
    (outside : a < base ∨ base + retOffset ≤ a) (other : a ≠ s.rdi) :
    savedMemory s base a = s.mem a := by
  unfold retOffset at outside
  simp (disch := omega) [ite_eq_right, savedMemory, put, rbpOffset, rbxOffset, r12Offset,
    r13Offset, r14Offset, r15Offset, other]

theorem save_pointer (p : Platform) (s : Machine) (base : Nat) (valid : Valid p s base) :
    (savedMemory s base s.rdi).word.toNat = base := by
  have bound := valid.currentFits
  unfold frameBytes addressLimit at bound
  simp only [savedMemory, put, ite_true, word_roundtrip, UInt64.toNat_ofNat']
  exact Nat.mod_eq_of_lt (by omega)

theorem target_intact (p : Platform) (s : Machine) (base : Nat) (valid : Valid p s base)
    (a : Nat) (lo : s.rsi ≤ a) (hi : a < s.rsi + frameBytes) :
    savedMemory s base a = s.mem a := by
  have stacks := valid.separateStacks
  have slot := valid.separateTarget
  unfold disjoint frameBytes at stacks slot
  unfold frameBytes at hi
  apply memory_outside
  · unfold retOffset
    omega
  · unfold wordBytes at slot
    omega

def resumed (s : Machine) (base : Nat) : Machine :=
  {s with
    saved := readFrame s.mem s.rsi, rsp := s.rsi + frameBytes,
    rax := s.rdx, rip := (s.mem (s.rsi + retOffset)).word, mem := savedMemory s base}

theorem restore_frame (p : Platform) (s : Machine) (base : Nat) (valid : Valid p s base) :
    execute switch_x86_code s = some (resumed s base) := by
  rw [execution s base valid.entry]
  have intact := target_intact p s base valid
  unfold frameBytes at intact
  simp (disch := omega) [resumed, readFrame, intact, rbpOffset, rbxOffset,
    r12Offset, r13Offset, r14Offset, r15Offset, retOffset]

def mxcsrBytes : Nat := 4
def controlBytes : Nat := 2

def permitted (access : Nat → Prop) (addr width : Nat) : Prop :=
  addr + width ≤ addressLimit ∧ ∀ a, addr ≤ a → a < addr + width → access a

-- Data accesses per instruction. STMXCSR and FNSTCW write only their
-- own bytes, so the old padding need not be readable.
def access (p : Platform) (s : Machine) : Instruction → Prop
  | .reserve n => n ≤ s.rsp
  | .release n => s.rsp + n < addressLimit
  | .stmxcsr => permitted p.writable s.rsp mxcsrBytes
  | .fnstcw4 => permitted p.writable (s.rsp + mxcsrBytes) controlBytes
  | .store _ off => permitted p.writable (s.rsp + off) wordBytes
  | .load _ off => permitted p.readable (s.rsp + off) wordBytes
  | .storeRsp => permitted p.writable s.rdi wordBytes
  | .installRsp => s.rsi < addressLimit
  | .ldmxcsr => permitted p.readable s.rsp mxcsrBytes
  | .fldcw4 => permitted p.readable (s.rsp + mxcsrBytes) controlBytes
  | .ret => s.rsp + wordBytes < addressLimit ∧ permitted p.readable s.rsp wordBytes
  | .movRaxRdx => True

def safe (p : Platform) (s : Machine) : List Instruction → Prop
  | [] => True
  | op :: rest => access p s op ∧ safe p (step s op) rest

theorem accesses_safe (p : Platform) (s : Machine) (base : Nat) (valid : Valid p s base) :
    ∃ ops, decode switch_x86_code = some ops ∧ safe p s ops := by
  refine ⟨instructions, decode_switch, ?_⟩
  have old := valid.currentFits
  have target := valid.targetFits
  have slot := valid.slotFits
  have write := valid.writeStack
  have read := valid.readStack
  have store := valid.writeSlot
  unfold retOffset at write
  unfold frameBytes at old target read
  unfold wordBytes at slot store
  simp only [instructions, safe, access, step, valid.entry, wordBytes, retOffset,
    r15Offset, r14Offset, r13Offset, r12Offset, rbxOffset, rbpOffset, mxcsrBytes,
    controlBytes, permitted, and_true, true_and]
  repeat' apply And.intro
  all_goals first
    | omega
    | exact store
    | (intro a lo hi; apply write <;> omega)
    | (intro a lo hi; apply read <;> omega)

theorem switch_correct (p : Platform) (s : Machine) (base : Nat) (valid : Valid p s base) :
    ∃ out, execute switch_x86_code s = some out ∧
      out.saved = readFrame s.mem s.rsi ∧ out.rsp = s.rsi + frameBytes ∧
      out.rsp % stackAlign = 0 ∧ out.rsp < addressLimit ∧
      out.rip = (s.mem (s.rsi + retOffset)).word ∧ p.executable out.rip ∧
      p.legalFP out.saved.mxcsr out.saved.control ∧ out.rax = s.rdx ∧
      (out.mem s.rdi).word.toNat = base ∧ readFrame out.mem base = s.saved ∧
      base % stackAlign = 0 ∧ (out.mem base).high = (s.mem base).high ∧
      out.mem (base + retOffset) = s.mem s.rsp ∧
      p.executable (out.mem (base + retOffset)).word ∧
      p.legalFP (out.mem base).low (out.mem base).middle ∧
      (∀ a, (a < base ∨ base + retOffset ≤ a) → a ≠ s.rdi → out.mem a = s.mem a) := by
  obtain ⟨saved, padding⟩ := save_frame s base valid.separateSlot
  have intact : savedMemory s base (base + retOffset) = s.mem s.rsp := by
    rw [valid.entry]
    have apart := valid.separateSlot
    unfold disjoint frameBytes wordBytes at apart
    exact memory_outside s base _ (Or.inr (by exact Nat.le_refl _))
      (by unfold retOffset; omega)
  refine ⟨resumed s base, restore_frame p s base valid, rfl, rfl, ?_, valid.targetFits,
    rfl, valid.targetReturn, valid.targetFP, rfl, save_pointer p s base valid, saved,
    valid.currentAligned, padding, intact, ?_, ?_, memory_outside s base⟩
  · have aligned := valid.targetAligned
    simp only [resumed, frameBytes, stackAlign] at *
    omega
  · change p.executable (savedMemory s base (base + retOffset)).word
    rw [intact]
    exact valid.sourceReturn
  · change p.legalFP (readFrame (savedMemory s base) base).mxcsr
      (readFrame (savedMemory s base) base).control
    rw [saved]
    exact valid.sourceFP

-- The target can run arbitrary intervening code before switching back.
-- Only the suspended frame must remain intact and the saved slot must
-- supply the load pointer. The second call has its own argument.
theorem resume_saved (p : Platform) (s out back : Machine) (base other : Nat)
    (valid : Valid p s base) (switched : execute switch_x86_code s = some out)
    (validBack : Valid p back other) (load : back.rsi = (out.mem s.rdi).word.toNat)
    (stable : ∀ a, base ≤ a → a < base + frameBytes → back.mem a = out.mem a) :
    ∃ final, execute switch_x86_code back = some final ∧ final.saved = s.saved ∧
      final.rip = (s.mem s.rsp).word ∧ final.rsp = s.rsp + wordBytes ∧ final.rax = back.rdx := by
  obtain ⟨first, result, _, _, _, _, _, _, _, _, slot, saved, _, _, ret, _⟩ :=
    switch_correct p s base valid
  have eq := Option.some.inj (switched.symm.trans result)
  subst first
  rw [slot] at load
  unfold frameBytes at stable
  refine ⟨resumed back other, restore_frame p back other validBack, ?_, ?_, ?_, rfl⟩
  · change readFrame back.mem back.rsi = s.saved
    rw [load, ← saved]
    simp (disch := omega) [readFrame, stable, rbpOffset, rbxOffset, r12Offset, r13Offset,
      r14Offset, r15Offset]
  · change (back.mem (back.rsi + retOffset)).word = _
    rw [load, stable _ (by omega) (by unfold retOffset; omega), ret]
  · change back.rsi + frameBytes = _
    rw [load, valid.entry]
    rfl

-- Negative controls. These use the extracted bytes and the same decoder.
theorem missing_ret : decode switch_x86_code.dropLast = none := by decide

-- Store RBX in the RBP slot: the ModRM byte of the last spill.
def rbpSpillModRM : Nat := 40
def rbxModRM : UInt8 := 0x5c
def wrongSpill : List UInt8 := switch_x86_code.set rbpSpillModRM rbxModRM
def rbpSpill : Nat := 8

theorem wrong_spill_detected (p : Platform) (s : Machine) (base : Nat)
    (valid : Valid p s base) (different : s.saved.rbp ≠ s.saved.rbx) :
    execute wrongSpill s ≠ execute switch_x86_code s := by
  have decoded : decode wrongSpill =
      some (instructions.set rbpSpill (.store .rbx rbpOffset)) := by decide
  let altered := {s with saved := {s.saved with rbp := s.saved.rbx}}
  have mutant : (execute wrongSpill s).map (fun m => (m.mem (base + rbpOffset)).word) =
      some s.saved.rbx := by
    have ran : execute wrongSpill s =
        (execute switch_x86_code altered).map fun m => {m with saved := m.saved} := by
      rw [execute, execute, decode_switch, decoded]
      rfl
    have separate := valid.separateSlot
    unfold disjoint frameBytes wordBytes at separate
    rw [ran, execution altered base valid.entry, Option.map_some, Option.map_some]
    change some (savedMemory altered base (base + rbpOffset)).word = _
    simp (disch := omega) [ite_eq_right, savedMemory, put, altered, rbpOffset, rbxOffset,
      r12Offset, r13Offset, r14Offset, r15Offset, word_roundtrip]
  have right : (execute switch_x86_code s).map (fun m => (m.mem (base + rbpOffset)).word) =
      some s.saved.rbp := by
    rw [execution s base valid.entry, Option.map_some]
    have saved := (save_frame s base valid.separateSlot).1
    exact congrArg some (congrArg Preserved.rbp saved)
  intro same
  rw [same, right] at mutant
  exact different (Option.some.inj mutant)

def movRaxRdxBytes : Nat := 3
def releaseBytes : Nat := 5
def retBytes : Nat := 1
def withoutArgument : List UInt8 :=
  switch_x86_code.take (switch_x86_code.length - (movRaxRdxBytes + releaseBytes + retBytes)) ++
    switch_x86_code.drop (switch_x86_code.length - (releaseBytes + retBytes))

private theorem unchanged_rax (s : Machine) (ops : List Instruction)
    (noArg : Instruction.movRaxRdx ∉ ops) : (ops.foldl step s).rax = s.rax := by
  induction ops generalizing s with
  | nil => rfl
  | cons op ops ih =>
    simp only [List.mem_cons, not_or] at noArg
    rw [List.foldl_cons, ih _ noArg.2]
    cases op <;> first | rfl | exact (noArg.1 rfl).elim

def withoutMove : List Instruction :=
  instructions.filter (· != .movRaxRdx)

theorem missing_argument_detected (s : Machine) (different : s.rax ≠ s.rdx) :
    execute withoutArgument s ≠ execute switch_x86_code s := by
  have decoded : decode withoutArgument = some withoutMove := by decide
  have left : (execute withoutArgument s).map Machine.rax = some s.rax := by
    rw [execute, decoded, Option.map_some, Option.map_some, unchanged_rax s _ (by decide)]
  have right : (execute switch_x86_code s).map Machine.rax = some s.rdx := by
    rw [execute, decode_switch, Option.map_some, Option.map_some]
    simp only [instructions, List.foldl_cons, List.foldl_nil, step]
  intro same
  rw [same, right] at left
  exact different (Option.some.inj left.symm)

#print axioms word_roundtrip
#print axioms decode_switch
#print axioms execution
#print axioms save_frame
#print axioms memory_outside
#print axioms save_pointer
#print axioms target_intact
#print axioms restore_frame
#print axioms accesses_safe
#print axioms switch_correct
#print axioms resume_saved
#print axioms missing_ret
#print axioms wrong_spill_detected
#print axioms missing_argument_detected

end VesperProofs.FiberSwitchX86
