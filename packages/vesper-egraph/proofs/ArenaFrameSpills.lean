namespace NativeFrames.Vesper
open FrameBlocks Resumption.Vesper.Scalar

abbrev SResume := UInt64 → UInt64 → UInt64 → UInt64 → Array UInt64 → UInt64 → Option UInt32 × Array UInt64

abbrev spillTag : UInt32 := 33

def Within (bytes : UInt64) (slots : Array UInt64) : Prop :=
  bytes.toNat + slots.size * homeWord.toNat ≤ armLimit.toNat

theorem assigned_offset (bytes : UInt64) (n : Nat)
    (cap : bytes.toNat + n * homeWord.toNat ≤ armLimit.toNat) :
    (spill_offset bytes (spillTag + UInt32.ofInt n)).toNat =
      bytes.toNat + n * homeWord.toNat := by
  have small : n < UInt32.size := by
    simp [armLimit,homeWord] at cap
    simp [UInt32.size]; omega
  have cast : (UInt64.ofInt (UInt32.ofInt n).toNat).toNat = n := by
    simp [UInt32.ofInt,UInt64.ofInt]
    unfold UInt32.size at small
    omega
  have cancel (x : UInt32) : spillTag + x - spillTag = x := by
    apply UInt32.toNat_inj.mp
    have bound := x.toNat_lt
    simp [spillTag,UInt32.toNat_sub]
    omega
  unfold spillTag at cancel
  simp [spill_offset,Id.run,pure,spillTag,cancel,cast,homeWord]
  simp [armLimit,homeWord] at cap
  omega

abbrev vectorCells : Nat := 2
abbrev missingIndex : UInt64 := UInt64.ofNat (UInt64.size - 1)

def Issued (bytes : UInt64) (before : Array UInt64) (cells : Nat)
    (result : Option UInt32 × Array UInt64) : Prop :=
  Within bytes result.2 ∧ before.size ≤ result.2.size ∧
    match result.1 with
    | none => result.2 = before
    | some id => ∃ i : Nat, i + cells ≤ result.2.size ∧
        id = spillTag + UInt32.ofInt i ∧
        (spill_offset bytes id).toNat = bytes.toNat + i * homeWord.toNat

theorem issue (bytes : UInt64) (before after : Array UInt64) (cells i : Nat)
    (good : Within bytes after) (kept : before.size ≤ after.size)
    (room : i + cells ≤ after.size) :
    Issued bytes before cells (some (spillTag + UInt32.ofInt i),after) := by
  refine ⟨good,kept,i,room,rfl,assigned_offset _ _ ?_⟩
  exact Nat.le_trans (Nat.add_le_add_left
    (Nat.mul_le_mul_right _ (Nat.le_of_add_right_le room)) _) good

theorem slot_count (bytes : UInt64) (slots : Array UInt64) (good : Within bytes slots) :
    slots.size < UInt64.size := by
  simp [Within,homeWord,armLimit] at good
  simp [UInt64.size]; omega

theorem spill_end (bytes : UInt64) (slots : Array UInt64) (good : Within bytes slots)
    (cells : Nat) (small : cells ≤ vectorCells) (amount : UInt64)
    (width : amount.toNat = cells * homeWord.toNat) :
    (spill_offset bytes (spillTag + UInt32.ofInt slots.size) + amount).toNat =
      bytes.toNat + (slots.size + cells) * homeWord.toNat := by
  rw [UInt64.toNat_add,assigned_offset _ _ good,width,Nat.add_mul,Nat.add_assoc]
  apply Nat.mod_eq_of_lt
  simp [Within,homeWord,armLimit] at good
  simp [homeWord]; unfold vectorCells at small
  omega

def spillSteps (step : SResume → SResume) : Nat → SResume → SResume
  | 0, k => k
  | n+1, k => step (spillSteps step n k)

theorem word_scan (slots : Array UInt64) (bytes last value stop : UInt64)
    (good : Within bytes slots) (count : stop.toNat = slots.size)
    (n : Nat) (k : SResume) (i : UInt64) (time : stop.toNat - i.toNat < n) :
    Issued bytes slots 1 (spillSteps openS1 n k i stop bytes last slots value) := by
  induction n generalizing i with
  | zero => omega
  | succ n ih =>
    have fits := slot_count bytes slots good
    have exactCount : (↑slots.size : Int) % (↑UInt64.size : Int) = ↑slots.size := by
      exact Int.emod_eq_of_lt (by omega) (by omega)
    simp [UInt64.size] at exactCount
    simp [spillSteps,openS1,Id.run,pure,exactCount]
    split
    · rename_i more
      rw [UInt64.lt_iff_toNat_lt] at more
      split
      · apply issue
        · simpa [Within] using good
        · simp
        · simp; omega
      · apply ih
        rw [UInt64.toNat_add,Nat.mod_eq_of_lt (by simp; omega)]
        simp; omega
    · split
      · exact ⟨good,Nat.le_refl _,rfl⟩
      · rename_i fit
        have bound := UInt64.le_iff_toNat_le.mp (UInt64.not_lt.mp fit)
        change (spill_offset bytes (spillTag + UInt32.ofInt slots.size) + homeWord).toNat ≤ armLimit.toNat at bound
        rw [spill_end bytes slots good 1 (by decide) homeWord (by simp)] at bound
        apply issue
        · unfold Within; rw [Array.size_push]; exact bound
        · simp
        · simp

abbrev vectorBytes : UInt64 := 16

-- A missing high half produces the sentinel. A real value index
-- cannot satisfy that comparison, so reuse requires both cells.
theorem vector_scan (slots : Array UInt64) (bytes last value stop : UInt64)
    (valid : value < missingIndex) (good : Within bytes slots) (count : stop.toNat = slots.size)
    (n : Nat) (k : SResume) (i : UInt64) (time : stop.toNat - i.toNat < n) :
    Issued bytes slots vectorCells (spillSteps openV1 n k i stop bytes last slots value) := by
  induction n generalizing i with
  | zero => omega
  | succ n ih =>
    have fits := slot_count bytes slots good
    have exactCount : (↑slots.size : Int) % (↑UInt64.size : Int) = ↑slots.size := by
      exact Int.emod_eq_of_lt (by omega) (by omega)
    simp [UInt64.size] at exactCount
    simp [spillSteps,openV1,Id.run,pure,exactCount]
    split
    · rename_i more
      rw [UInt64.lt_iff_toNat_lt] at more
      have next := ih (i+1) (by
        rw [UInt64.toNat_add,Nat.mod_eq_of_lt (by simp; omega)]
        simp; omega)
      split
      · split
        · rename_i readable
          have high : i.toNat + 1 < slots.size := by
            apply Classical.byContradiction
            intro past
            have eq : i.toNat + 1 = slots.size := by omega
            simp [eq,Nat.mod_eq_of_lt fits,«Option::unwrap_or»,Id.run,pure] at readable
            exact (UInt64.not_le.mpr valid) readable
          apply issue
          · simpa [Within] using good
          · simp
          · simp [vectorCells]; omega
        · exact next
      · exact next
    · split
      · exact ⟨good,Nat.le_refl _,rfl⟩
      · rename_i fit
        have bound := UInt64.le_iff_toNat_le.mp (UInt64.not_lt.mp fit)
        change (spill_offset bytes (spillTag + UInt32.ofInt slots.size) + vectorBytes).toNat ≤ armLimit.toNat at bound
        rw [spill_end bytes slots good vectorCells (by decide) vectorBytes (by decide)] at bound
        apply issue
        · unfold Within; rw [Array.size_push,Array.size_push]; exact bound
        · simp; omega
        · simp [vectorCells]

theorem word_allocate (slots : Array UInt64) (bytes last value : UInt64)
    (good : Within bytes slots) (n : Nat) (k : SResume)
    (time : slots.size < n) :
    Issued bytes slots 1 (openS (spillSteps openS1 n k) slots bytes value last) := by
  have count : (UInt64.ofNat slots.size).toNat = slots.size :=
    Nat.mod_eq_of_lt (slot_count bytes slots good)
  simp [openS, Id.run,pure]
  exact word_scan slots bytes last value _ good count n k 0 (by rw [count]; simpa using time)

theorem vector_allocate (slots : Array UInt64) (bytes last value : UInt64)
    (valid : value < missingIndex) (good : Within bytes slots) (n : Nat) (k : SResume)
    (time : slots.size < n) :
    Issued bytes slots vectorCells (openV (spillSteps openV1 n k) slots bytes value last) := by
  have count : (UInt64.ofNat slots.size).toNat = slots.size :=
    Nat.mod_eq_of_lt (slot_count bytes slots good)
  simp [openV, Id.run,pure]
  exact vector_scan slots bytes last value _ valid good count n k 0 (by rw [count]; simpa using time)

-- Every successful, reused or refused allocation has its own output
-- table. Consecutive requests may mix scalar and vector widths.
inductive SpillTrace (bytes : UInt64) : Array UInt64 → Prop
  | empty : SpillTrace bytes #[]
  | word {slots value last result n k} (trace : SpillTrace bytes slots) (time : slots.size < n)
      (run : openS (spillSteps openS1 n k) slots bytes value last = result) :
      SpillTrace bytes result.2
  | vector {slots value last result n k} (trace : SpillTrace bytes slots) (time : slots.size < n)
      (valid : value < missingIndex)
      (run : openV (spillSteps openV1 n k) slots bytes value last = result) :
      SpillTrace bytes result.2

theorem trace_room {bytes : UInt64} {slots : Array UInt64} (small : bytes ≤ armLimit)
    (trace : SpillTrace bytes slots) : Within bytes slots := by
  induction trace with
  | empty => simpa [Within] using UInt64.le_iff_toNat_le.mp small
  | word trace time run ih =>
    rw [← run]
    exact (word_allocate _ _ _ _ ih _ _ time).1
  | vector trace time valid run ih =>
    rw [← run]
    exact (vector_allocate _ _ _ _ valid ih _ _ time).1

theorem rounded_limit (used a : UInt64) (small : used ≤ armLimit) (nz : a ≠ 0)
    (mask : a &&& (a - 1) = 0) (alignment : a = stackAlign ∨ a = armPage) :
    align_up used a ≤ armLimit := by
  have cap := UInt64.le_iff_toNat_le.mp small
  have safe : used.toNat + a.toNat ≤ UInt64.size := by
    rcases alignment with eq|eq <;>
      simp [eq,armLimit,stackAlign,armPage,pageShift,UInt64.size] at cap ⊢ <;> omega
  obtain ⟨_,high,multiple⟩ := aligned_offset used a nz mask safe
  rw [UInt64.le_iff_toNat_le]
  rcases alignment with eq|eq <;>
    simp [eq,armLimit,stackAlign,armPage,pageShift] at cap high multiple ⊢ <;> omega

def patchedBytes (bytes : UInt64) (slots : Array UInt64) :=
  align_up (bytes + UInt64.ofNat slots.size * homeWord) stackAlign

theorem spill_request {bytes : UInt64} {slots : Array UInt64} (good : Within bytes slots) :
    bytes.toNat + slots.size * homeWord.toNat ≤ (patchedBytes bytes slots).toNat ∧
    patchedBytes bytes slots ≤ armLimit := by
  have small := slot_count _ _ good
  have count : (UInt64.ofNat slots.size).toNat = slots.size := Nat.mod_eq_of_lt small
  have limit : armLimit.toNat < 2^64 := by decide
  unfold Within at good
  have exactSum : (bytes + UInt64.ofNat slots.size * homeWord).toNat =
      bytes.toNat + slots.size * homeWord.toNat := by
    rw [UInt64.toNat_add,UInt64.toNat_mul,count,Nat.mod_eq_of_lt (a := slots.size * _) (by omega),
      Nat.mod_eq_of_lt (by omega)]
  have cap : bytes + UInt64.ofNat slots.size * homeWord ≤ armLimit :=
    UInt64.le_iff_toNat_le.mpr (exactSum ▸ good)
  exact ⟨exactSum ▸ arm_room _ cap,rounded_limit _ _ cap (by decide) (by decide) (Or.inl rfl)⟩

theorem spill_count_bound {bytes : UInt64} {slots : Array UInt64} (good : Within bytes slots) :
    bounded (UInt64.ofNat slots.size) := by
  unfold bounded displacementLimit
  rw [show (UInt64.ofNat slots.size).toNat = slots.size from Nat.mod_eq_of_lt (slot_count _ _ good)]
  simp [Within,homeWord,armLimit] at good
  simp [UInt32.size]; omega

theorem spill_total {bytes : UInt64} {slots : Array UInt64} (small : bytes ≤ armLimit)
    (trace : SpillTrace bytes slots) :
    let total := arm_spills bytes (UInt64.ofNat slots.size)
    bytes.toNat + slots.size * homeWord.toNat ≤ total.toNat ∧ total ≤ armLimit ∧
    total.toNat % spillWordBytes.toNat = 0 := by
  have good := trace_room small trace
  have requested := spill_request good
  have count : (UInt64.ofNat slots.size).toNat = slots.size :=
    Nat.mod_eq_of_lt (slot_count _ _ good)
  have fits := spill_count_bound good
  have total := arm_extra bytes _ small fits
  rw [count] at total
  refine ⟨total.1,?_,total.2⟩
  change allocation_size (patchedBytes bytes slots) ≤ armLimit
  have bound := rounded_limit _ armPage requested.2 (by decide) (by decide) (Or.inr rfl)
  simp [allocation_size,Id.run,pure]
  split
  · exact requested.2
  · exact bound

theorem spill_adjust {bytes : UInt64} {slots : Array UInt64} (small : bytes ≤ armLimit)
    (trace : SpillTrace bytes slots) :
    ∃ field : UInt64, field ≤ armMax ∧ ∃ scaled : Bool,
      (arm_spills bytes (UInt64.ofNat slots.size)).toNat =
        field.toNat * (if scaled then armPage.toNat else 1) ∧
      stack_adjust subOpcode («Option::unwrap_or»
          (arithmetic_immediate (arm_spills bytes (UInt64.ofNat slots.size))) 0) =
        armSubSp ||| (if scaled then scaledBit else 0) ||| (field.toUInt32 <<< fieldShift) := by
  exact (arm_sub _ (spill_request (trace_room small trace)).2).2

theorem spill_stack (f : ArmLayout) (out regs : UInt64) (calls darwin used : Bool)
    (h c : UInt32) (inMemory : Bool) (vectors : UInt32) (u : ArmUse) (live : used = true ∨ h ≠ c)
    (outside : bounded out) (count : bounded regs)
    (n : Nat) (words : Array UInt64) (records : UInt64)
    (layout : openA (aSteps n) words records = some f)
    (run : arm_use f out used h c regs darwin calls inMemory vectors = some u)
    (slots : Array UInt64) (trace : SpillTrace u.bytes slots)
    (entry : UInt64) (base : entry.toNat % spillWordBytes.toNat = 0)
    (space : armLimit ≤ entry) :
    StackRoom entry (arm_spills u.bytes (UInt64.ofNat slots.size)) u.outgoing f.size := by
  have info := arm_frame_bound n f 0 records 0 #[] words UInt64.zero_le layout
  have small := (arm_reserved f out regs calls darwin used h c inMemory vectors u live outside info.1 count info.2 run).1
  have fits := spill_count_bound (trace_room small trace)
  have within := UInt64.le_trans (spill_total small trace).2.1 space
  exact arm_stack f out regs calls darwin used h c inMemory vectors u live outside count n words records
    layout run _ fits true entry base within

end NativeFrames.Vesper
