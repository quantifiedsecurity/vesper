namespace VesperProofs.FiberSwitch

/-! Decode and execute the AAPCS64 `swap_stacks` routine of @vesper/fiber-abi. Memory addresses name
aligned 64-bit words. The low halves of SIMD registers and the valid FPCR
and FPSR register images are words. Execution presumes ordinary accessible
stacks, enabled floating point and an unsigned, executable return address. -/

abbrev Memory := UInt64 → UInt64
abbrev Bank := Nat → UInt64

structure CPU where
  x : Bank
  d : Bank
  sp : UInt64
  fpcr : UInt64
  fpsr : UInt64
  mem : Memory
  pc : UInt64

def wordBytes : Nat := 8
def stackAlign : Nat := 16
def frameBytes : Nat := 192
def frameWords : Nat := 22
def lrSlot : Nat := 11
def fpcrSlot : Nat := 20
def fpsrSlot : Nat := 21

def addr (base : UInt64) (slot : Nat) := base + UInt64.ofNat (slot * wordBytes)

def put {α : Type} [DecidableEq α] (bank : α → UInt64) (index : α) (value : UInt64) :=
  fun k => if k = index then value else bank k

inductive Op where
  | subSp (bytes : UInt64)
  | addSp (bytes : UInt64)
  | stpX (first second slot : Nat)
  | stpD (first second slot : Nat)
  | ldpX (first second slot : Nat)
  | ldpD (first second slot : Nat)
  | readControl | readStatus | writeControl | writeStatus
  | copySp | publishSp | installSp | copyArg | ret | unsupported
  deriving DecidableEq

-- Nonnegative scaled imm7, signed-offset addressing, Rn = SP. The mask
-- fixes the sign bit. Exclude XZR and overlapping pair destinations.
def pairMask : UInt32 := 0xffe003e0
def stpXBase : UInt32 := 0xa90003e0
def ldpXBase : UInt32 := 0xa94003e0
def stpDBase : UInt32 := 0x6d0003e0
def ldpDBase : UInt32 := 0x6d4003e0
def spImmediateMask : UInt32 := 0xffc003ff
def subSpBase : UInt32 := 0xd10003ff
def addSpBase : UInt32 := 0x910003ff
def mrsX9Fpcr : UInt32 := 0xd53b4409
def mrsX10Fpsr : UInt32 := 0xd53b442a
def msrFpcrX9 : UInt32 := 0xd51b4409
def msrFpsrX10 : UInt32 := 0xd51b442a
def movX9Sp : UInt32 := 0x910003e9
def strX9AtX0 : UInt32 := 0xf9000009
def movSpX1 : UInt32 := 0x9100003f
def movX0X2 : UInt32 := 0xaa0203e0
def retX30 : UInt32 := 0xd65f03c0
def registerMask : UInt32 := 31
def secondShift : UInt32 := 10
def offsetShift : UInt32 := 15
def offsetMask : UInt32 := 63
def immediateShift : UInt32 := 10
def immediateMask : UInt32 := 0xfff

def decode (word : UInt32) : Op :=
  let first := (word &&& registerMask).toNat
  let second := ((word >>> secondShift) &&& registerMask).toNat
  let slot := ((word >>> offsetShift) &&& offsetMask).toNat
  let bytes := ((word >>> immediateShift) &&& immediateMask).toUInt64
  let pair := word &&& pairMask
  if word == retX30 then .ret
  else if word == mrsX9Fpcr then .readControl
  else if word == mrsX10Fpsr then .readStatus
  else if word == msrFpcrX9 then .writeControl
  else if word == msrFpsrX10 then .writeStatus
  else if word == movX9Sp then .copySp
  else if word == strX9AtX0 then .publishSp
  else if word == movSpX1 then .installSp
  else if word == movX0X2 then .copyArg
  else if (word &&& spImmediateMask) == subSpBase then .subSp bytes
  else if (word &&& spImmediateMask) == addSpBase then .addSp bytes
  else if first == second || first == registerMask.toNat || second == registerMask.toNat then
    .unsupported
  else if pair == stpXBase then .stpX first second slot
  else if pair == ldpXBase then .ldpX first second slot
  else if pair == stpDBase then .stpD first second slot
  else if pair == ldpDBase then .ldpD first second slot
  else .unsupported

def savePair (s : CPU) (r : Bank) (first second slot : Nat) : CPU :=
  let one := put s.mem (addr s.sp slot) (r first)
  {s with mem := put one (addr s.sp (slot + 1)) (r second)}

def loadPair (s : CPU) (r : Bank) (first second slot : Nat) : Bank :=
  let one := put r first (s.mem (addr s.sp slot))
  put one second (s.mem (addr s.sp (slot + 1)))

-- The list cursor is the fall-through PC. Only a final RET transfers
-- control and exposes the next PC. Unknown and truncated bodies fail.
noncomputable def run : List Op → CPU → Option CPU
  | [], _ => none
  | op :: rest, s =>
    match op with
    | .unsupported => none
    | .ret => if rest.isEmpty then some {s with pc := s.x 30} else none
    | .subSp n => run rest {s with sp := s.sp - n}
    | .addSp n => run rest {s with sp := s.sp + n}
    | .stpX i j k => run rest (savePair s s.x i j k)
    | .stpD i j k => run rest (savePair s s.d i j k)
    | .ldpX i j k => run rest {s with x := loadPair s s.x i j k}
    | .ldpD i j k => run rest {s with d := loadPair s s.d i j k}
    | .readControl => run rest {s with x := put s.x 9 s.fpcr}
    | .readStatus => run rest {s with x := put s.x 10 s.fpsr}
    | .writeControl => run rest {s with fpcr := s.x 9}
    | .writeStatus => run rest {s with fpsr := s.x 10}
    | .copySp => run rest {s with x := put s.x 9 s.sp}
    | .publishSp => run rest {s with mem := put s.mem (s.x 0) (s.x 9)}
    | .installSp => run rest {s with sp := s.x 1}
    | .copyArg => run rest {s with x := put s.x 0 (s.x 2)}

noncomputable def execute (code : List UInt32) (s : CPU) : Option CPU :=
  run (code.map decode) s

def body : List Op :=
  [.subSp (UInt64.ofNat frameBytes), .stpX 19 20 0, .stpX 21 22 2, .stpX 23 24 4,
   .stpX 25 26 6, .stpX 27 28 8, .stpX 29 30 10, .stpD 8 9 12,
   .stpD 10 11 14, .stpD 12 13 16, .stpD 14 15 18,
   .readControl, .readStatus, .stpX 9 10 20, .copySp, .publishSp, .installSp,
   .ldpX 19 20 0, .ldpX 21 22 2, .ldpX 23 24 4, .ldpX 25 26 6,
   .ldpX 27 28 8, .ldpX 29 30 10, .ldpD 8 9 12, .ldpD 10 11 14,
   .ldpD 12 13 16, .ldpD 14 15 18, .ldpX 9 10 20, .writeControl,
   .writeStatus, .copyArg, .addSp (UInt64.ofNat frameBytes), .ret]

theorem decoded_switch : switch_code.map decode = body := by decide

-- The ABI's v2 layout, excluding the two unused padding words.
def registers (s : CPU) : List UInt64 :=
  [s.x 19, s.x 20, s.x 21, s.x 22, s.x 23, s.x 24, s.x 25, s.x 26,
   s.x 27, s.x 28, s.x 29, s.x 30, s.d 8, s.d 9, s.d 10, s.d 11,
   s.d 12, s.d 13, s.d 14, s.d 15, s.fpcr, s.fpsr]

def savedSp (s : CPU) := s.sp - UInt64.ofNat frameBytes

noncomputable def readWords (mem : Memory) (base : UInt64) : Nat → Nat → List UInt64
  | _, 0 => []
  | i, n + 1 => mem (addr base i) :: readWords mem base (i + 1) n

noncomputable def writeWords (base : UInt64) : Memory → Nat → List UInt64 → Memory
  | mem, _, [] => mem
  | mem, i, x :: xs => writeWords base (put mem (addr base i) x) (i + 1) xs

noncomputable def published (s : CPU) : Memory :=
  put (writeWords (savedSp s) s.mem 0 (registers s)) (s.x 0) (savedSp s)

noncomputable def result (s : CPU) : CPU := (run body s).getD s

theorem runs (s : CPU) : execute switch_code s = some (result s) := by
  rw [execute, decoded_switch]
  rfl

theorem stores (s : CPU) : (result s).mem = published s := by
  simp only [result, body, run, loadPair, savePair, Option.getD, List.isEmpty, ↓reduceIte]
  rfl

theorem loads (s : CPU) :
    registers (result s) = readWords (published s) (s.x 1) 0 frameWords := by
  simp only [result, body, run, loadPair, savePair, Option.getD, List.isEmpty, ↓reduceIte]
  rfl

theorem control (s : CPU) :
    (result s).x 0 = s.x 2 ∧ (result s).sp = s.x 1 + UInt64.ofNat frameBytes ∧
    (result s).x 18 = s.x 18 ∧ (result s).pc = (result s).x 30 ∧
    (result s).pc = published s (addr (s.x 1) lrSlot) ∧
    (result s).fpcr = published s (addr (s.x 1) fpcrSlot) ∧
    (result s).fpsr = published s (addr (s.x 1) fpsrSlot) := by
  simp only [result, body, run, loadPair, savePair, Option.getD, List.isEmpty, ↓reduceIte]
  exact ⟨rfl, rfl, rfl, trivial, rfl, rfl, rfl⟩

/-- `s.x 0` is the writable cell for the old SP. `s.x 1` is the base
of the next frame. All three areas are disjoint, including padding. -/
structure Valid (s : CPU) : Prop where
  room : frameBytes ≤ s.sp.toNat
  topAligned : s.sp.toNat % stackAlign = 0
  nextAligned : (s.x 1).toNat % stackAlign = 0
  cellAligned : (s.x 0).toNat % wordBytes = 0
  nextFits : (s.x 1).toNat + frameBytes < UInt64.size
  cellFits : (s.x 0).toNat + wordBytes ≤ UInt64.size
  stacks : s.sp.toNat ≤ (s.x 1).toNat ∨ (s.x 1).toNat + frameBytes ≤ (savedSp s).toNat
  cellOld : (s.x 0).toNat + wordBytes ≤ (savedSp s).toNat ∨ s.sp.toNat ≤ (s.x 0).toNat
  cellNext : (s.x 0).toNat + wordBytes ≤ (s.x 1).toNat ∨
    (s.x 1).toNat + frameBytes ≤ (s.x 0).toNat

theorem addr_nat {base : UInt64} {i : Nat}
    (fits : base.toNat + i * wordBytes < UInt64.size) :
    (addr base i).toNat = base.toNat + i * wordBytes := by
  rw [addr, UInt64.toNat_add, UInt64.toNat_ofNat_of_lt' (by omega)]
  exact Nat.mod_eq_of_lt fits

theorem saved_nat {s : CPU} (v : Valid s) :
    (savedSp s).toNat + frameBytes = s.sp.toNat := by
  have enough := v.room
  have representable : (UInt64.ofNat frameBytes).toNat = frameBytes := by decide
  rw [savedSp, UInt64.toNat_sub_of_le, representable, Nat.sub_add_cancel enough]
  rwa [UInt64.le_iff_toNat_le, representable]

theorem read_congr {m m' : Memory} {base : UInt64} {start n : Nat}
    (same : ∀ i, start ≤ i → i < start + n → m (addr base i) = m' (addr base i)) :
    readWords m base start n = readWords m' base start n := by
  induction n generalizing start with
  | zero => rfl
  | succ n ih =>
    rw [readWords, readWords, same start (Nat.le_refl _) (by omega)]
    exact congrArg (List.cons _) (ih (fun i lo hi => same i (by omega) (by omega)))

theorem write_outside {base ptr : UInt64} (m : Memory) (start : Nat) (xs : List UInt64)
    (fits : base.toNat + (start + xs.length) * wordBytes ≤ UInt64.size)
    (apart : ptr.toNat < base.toNat + start * wordBytes ∨
      base.toNat + (start + xs.length) * wordBytes ≤ ptr.toNat) :
    writeWords base m start xs ptr = m ptr := by
  induction xs generalizing m start with
  | nil => rfl
  | cons x xs ih =>
    simp only [List.length_cons, wordBytes] at fits apart
    have atStart := addr_nat (base := base) (i := start) (by unfold wordBytes; omega)
    have different : ptr ≠ addr base start := by
      intro eq
      rw [eq, atStart] at apart
      unfold wordBytes at apart
      omega
    rw [writeWords, ih _ _ (by unfold wordBytes; omega) (by unfold wordBytes; omega)]
    simp [put, different]

theorem read_after_write (base : UInt64) (m : Memory) (start : Nat) (xs : List UInt64)
    (fits : base.toNat + (start + xs.length) * wordBytes ≤ UInt64.size) :
    readWords (writeWords base m start xs) base start xs.length = xs := by
  induction xs generalizing m start with
  | nil => rfl
  | cons x xs ih =>
    simp only [List.length_cons, wordBytes] at fits
    have rest : base.toNat + (start + 1 + xs.length) * wordBytes ≤ UInt64.size := by
      unfold wordBytes
      omega
    have first := addr_nat (base := base) (i := start) (by unfold wordBytes; omega)
    rw [List.length_cons, readWords, writeWords, ih _ _ rest,
      write_outside _ _ _ rest (.inl (by rw [first]; unfold wordBytes; omega))]
    simp [put]

theorem register_count (s : CPU) : (registers s).length = frameWords := rfl

theorem save_fits {s : CPU} (v : Valid s) :
    (savedSp s).toNat + (0 + (registers s).length) * wordBytes ≤ UInt64.size := by
  have room := saved_nat v
  have bound : s.sp.toNat < UInt64.size := UInt64.toNat_lt s.sp
  rw [register_count]
  unfold frameWords wordBytes
  unfold frameBytes at room
  omega

/-- The padding is outside the writes as well. -/
theorem untouched {s : CPU} (v : Valid s) (p : UInt64) (cell : p ≠ s.x 0)
    (outside : p.toNat < (savedSp s).toNat ∨
      (savedSp s).toNat + frameWords * wordBytes ≤ p.toNat) :
    published s p = s.mem p := by
  rw [published, put, ite_eq_right cell]
  exact write_outside _ _ _ (save_fits v) (by simpa [register_count] using outside)

theorem incoming_word {s : CPU} (v : Valid s) {i : Nat} (small : i < frameWords) :
    published s (addr (s.x 1) i) = s.mem (addr (s.x 1) i) := by
  have next := v.nextFits
  have sep := v.stacks
  have save := v.cellNext
  have top := saved_nat v
  simp only [frameWords, wordBytes, frameBytes] at small next sep save top
  have word := addr_nat (base := s.x 1) (i := i) (by unfold wordBytes; omega)
  unfold wordBytes at word
  apply untouched v
  · intro eq
    rw [eq] at word
    omega
  · unfold frameWords wordBytes
    omega

theorem saved_words {s : CPU} (v : Valid s) :
    readWords (published s) (savedSp s) 0 frameWords = registers s := by
  rw [← register_count s]
  refine Eq.trans (read_congr ?_) (read_after_write _ s.mem _ _ (save_fits v))
  intro i _ bound
  have top := saved_nat v
  have sep := v.cellOld
  have size : s.sp.toNat < UInt64.size := UInt64.toNat_lt s.sp
  rw [register_count] at bound
  simp only [frameWords, wordBytes, frameBytes] at bound top sep
  have word := addr_nat (base := savedSp s) (i := i) (by unfold wordBytes; omega)
  have apart : addr (savedSp s) i ≠ s.x 0 := by
    intro eq
    rw [eq] at word
    unfold wordBytes at word
    omega
  rw [published, put, ite_eq_right apart]

theorem restored_words {s : CPU} (v : Valid s) :
    registers (result s) = readWords s.mem (s.x 1) 0 frameWords := by
  rw [loads]
  exact read_congr (fun i _ bound => incoming_word v (by omega))

theorem stack_bounds {s : CPU} (v : Valid s) :
    (savedSp s).toNat % stackAlign = 0 ∧
    (result s).sp.toNat = (s.x 1).toNat + frameBytes ∧
    (result s).sp.toNat % stackAlign = 0 := by
  have top := saved_nat v
  have source := v.topAligned
  have target := v.nextAligned
  have sp := (control s).2.1
  rw [sp, UInt64.toNat_add, UInt64.toNat_ofNat_of_lt' (by decide), Nat.mod_eq_of_lt v.nextFits]
  rw [← top, Nat.add_mod, show frameBytes % stackAlign = 0 from by decide,
    Nat.add_zero, Nat.mod_mod] at source
  rw [Nat.add_mod (s.x 1).toNat frameBytes, target,
    show frameBytes % stackAlign = 0 from by decide]
  exact ⟨source, rfl, rfl⟩

/-- Every register in the ABI image, including both floating point environment
words, comes from the *original* incoming frame. The outgoing image and
saved stack pointer remain in memory after RET. -/
theorem switch_refines (s : CPU) (v : Valid s) :
    ∃ out, execute switch_code s = some out ∧
      out.x 0 = s.x 2 ∧ out.x 18 = s.x 18 ∧
      out.pc = out.x 30 ∧ out.pc = s.mem (addr (s.x 1) lrSlot) ∧
      out.sp.toNat = (s.x 1).toNat + frameBytes ∧ out.sp.toNat % stackAlign = 0 ∧
      registers out = readWords s.mem (s.x 1) 0 frameWords ∧
      out.fpcr = s.mem (addr (s.x 1) fpcrSlot) ∧
      out.fpsr = s.mem (addr (s.x 1) fpsrSlot) ∧
      out.mem (s.x 0) = savedSp s ∧
      (savedSp s).toNat + frameBytes = s.sp.toNat ∧ (savedSp s).toNat % stackAlign = 0 ∧
      readWords out.mem (savedSp s) 0 frameWords = registers s ∧
      (∀ p : UInt64, p ≠ s.x 0 →
        (p.toNat < (savedSp s).toNat ∨ (savedSp s).toNat + frameWords * wordBytes ≤ p.toNat) →
        out.mem p = s.mem p) := by
  obtain ⟨arg, _, reserved, ret, link, controlWord, statusWord⟩ := control s
  obtain ⟨oldAligned, newTop, newAligned⟩ := stack_bounds v
  refine ⟨result s, runs s, arg, reserved, ret,
    link.trans (incoming_word v (by decide)), newTop, newAligned, restored_words v,
    controlWord.trans (incoming_word v (by decide)), statusWord.trans (incoming_word v (by decide)),
    ?_, saved_nat v, oldAligned, ?_, ?_⟩
  · rw [stores, published, put, ite_eq_left rfl]
  · rw [stores]
    exact saved_words v
  · rw [stores]
    exact untouched v

-- Mutation of LDP X9,X10,[SP,#160] to LDP X10,X9,[SP,#160].
-- This remains a supported instruction and still reaches RET.
def loadFpEnvironmentIndex : Nat := 27
def swappedFpLoad : UInt32 := 0xa94a27ea

theorem changed_instruction_refuted (s : CPU) (v : Valid s)
    (distinct : s.mem (addr (s.x 1) fpsrSlot) ≠ s.mem (addr (s.x 1) fpcrSlot)) :
    (execute (switch_code.set loadFpEnvironmentIndex swappedFpLoad) s).map CPU.fpcr ≠
      some (s.mem (addr (s.x 1) fpcrSlot)) := by
  have changed : (switch_code.set loadFpEnvironmentIndex swappedFpLoad).map decode =
      body.set loadFpEnvironmentIndex (.ldpX 10 9 fpcrSlot) := by decide
  have loaded : (execute (switch_code.set loadFpEnvironmentIndex swappedFpLoad) s).map CPU.fpcr =
      some (published s (addr (s.x 1) fpsrSlot)) := by
    rw [execute, changed]
    simp only [body, loadFpEnvironmentIndex, List.set, run, loadPair, savePair, Option.map,
      List.isEmpty, ↓reduceIte]
    rfl
  rw [loaded, incoming_word v (by decide)]
  exact fun bad => distinct (Option.some.inj bad)

-- A legal ADD SP,SP,#176 instead of #192 skips the frame padding.
def releaseIndex : Nat := 31
def shortRelease : UInt32 := 0x9102c3ff
def shortBytes : UInt64 := 176

theorem short_release_refuted (s : CPU) :
    (execute (switch_code.set releaseIndex shortRelease) s).map CPU.sp ≠
      some (s.x 1 + UInt64.ofNat frameBytes) := by
  have changed : (switch_code.set releaseIndex shortRelease).map decode =
      body.set releaseIndex (.addSp shortBytes) := by decide
  have loaded : (execute (switch_code.set releaseIndex shortRelease) s).map CPU.sp =
      some (s.x 1 + shortBytes) := by
    rw [execute, changed]
    simp only [body, releaseIndex, List.set, run, loadPair, savePair, Option.map,
      List.isEmpty, ↓reduceIte]
    rfl
  rw [loaded]
  intro same
  have eq := (UInt64.add_right_inj _).mp (Option.some.inj same)
  exact (by decide : shortBytes ≠ UInt64.ofNat frameBytes) eq

/-- Prepare an immediate switch back. X1 is read from the saved-SP cell
before entering the second call. Only the three argument registers change. -/
def callBack (s active : CPU) (arg : UInt64) : CPU :=
  {active with x := put (put (put active.x 0 (s.x 0)) 1 (active.mem (s.x 0))) 2 arg}

theorem callBack_valid {s active : CPU} (v : Valid s) (arg : UInt64)
    (next : active.sp.toNat = (s.x 1).toNat + frameBytes)
    (aligned : active.sp.toNat % stackAlign = 0)
    (pointer : active.mem (s.x 0) = savedSp s) :
    Valid (callBack s active arg) ∧ savedSp (callBack s active arg) = s.x 1 := by
  have base : savedSp (callBack s active arg) = s.x 1 := by
    have sp : active.sp = s.x 1 + UInt64.ofNat frameBytes := by
      rw [← UInt64.toNat_inj, next, UInt64.toNat_add, UInt64.toNat_ofNat_of_lt' (by decide),
        Nat.mod_eq_of_lt v.nextFits]
    change active.sp - UInt64.ofNat frameBytes = _
    rw [sp, UInt64.add_sub_cancel]
  have cell : (callBack s active arg).x 0 = s.x 0 := rfl
  have target : (callBack s active arg).x 1 = savedSp s := pointer
  refine ⟨⟨?_, aligned, ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩, base⟩
  · change frameBytes ≤ active.sp.toNat
    omega
  · rw [target]
    exact (stack_bounds v).1
  · rw [cell]
    exact v.cellAligned
  · rw [target, saved_nat v]
    exact UInt64.toNat_lt_size _
  · rw [cell]
    exact v.cellFits
  · rw [base, target, saved_nat v]
    change active.sp.toNat ≤ _ ∨ _
    rw [next]
    exact v.stacks.symm
  · rw [base, cell]
    change _ ∨ active.sp.toNat ≤ _
    rw [next]
    exact v.cellNext
  · rw [cell, target, saved_nat v]
    exact v.cellOld

/-- Switching back through the saved pointer restores the original image
and return address, including both environment words, for arbitrary
caller registers and any second resume value. -/
theorem round_trip (s : CPU) (v : Valid s) (arg : UInt64) :
    ∃ active back, execute switch_code s = some active ∧
      execute switch_code (callBack s active arg) = some back ∧
      back.x 0 = arg ∧ back.x 18 = s.x 18 ∧ back.sp = s.sp ∧ back.pc = s.x 30 ∧
      registers back = registers s ∧ back.mem (s.x 0) = s.x 1 ∧
      readWords back.mem (s.x 1) 0 frameWords = registers active := by
  obtain ⟨active, switched, _, reserved, _, _, next, aligned, _, _, _, ptr, _, _, saved, _⟩ :=
    switch_refines s v
  obtain ⟨valid, base⟩ := callBack_valid v arg next aligned ptr
  obtain ⟨back, returned, value, kept, _, link, sp, _, restored, _, _, written, _, _, frame, _⟩ :=
    switch_refines _ valid
  have target : (callBack s active arg).x 1 = savedSp s := ptr
  rw [target, saved_nat v] at sp
  rw [target] at restored link
  rw [base] at written frame
  refine ⟨active, back, switched, returned, value, kept.trans reserved,
    UInt64.toNat_inj.mp sp, ?_, restored.trans saved, written, frame⟩
  have lr := congrArg (fun xs => xs[lrSlot]?) saved
  change some (active.mem (addr (savedSp s) lrSlot)) = some (s.x 30) at lr
  exact link.trans (Option.some.inj lr)

end VesperProofs.FiberSwitch
