namespace NativeFrames.Vesper
open FrameBlocks Resumption.Vesper.Scalar

abbrev registerCount : Nat := 32
abbrev popShift : UInt64 := 56
abbrev popByteLimit : Nat := 256
abbrev argCapacity : UInt64 := 4096
abbrev argumentLimit : UInt64 := 517
abbrev gpRegs : UInt64 := 6
abbrev winRegs : UInt64 := 4

theorem argument_limits : arm_arg_limit = argCapacity ∧ x_arg_limit = argumentLimit := ⟨rfl,rfl⟩

theorem stack_argument (r : Record) (ok : stack_argument_fits r.right r.extra = true) :
    r.right ≤ argCapacity := by
  simp [stack_argument_fits,scalar_width,Id.run,pure] at ok
  split at ok
  · rename_i widths
    split at ok
    · rename_i bound
      have small : r.extra / 8 ≤ argCapacity := by
        have choices : r.extra = 8 ∨ r.extra = 16 ∨ r.extra = 32 ∨ r.extra = 64 := by
          by_cases a : r.extra = 8
          · exact Or.inl a
          by_cases b : r.extra = 16
          · exact Or.inr (Or.inl b)
          by_cases c : r.extra = 32
          · exact Or.inr (Or.inr (Or.inl c))
          exact Or.inr (Or.inr (Or.inr (widths a b c)))
        rcases choices with eq|eq|eq|eq <;> rw [eq] <;> decide
      apply UInt64.le_trans bound
      rw [UInt64.le_iff_toNat_le,UInt64.toNat_sub_of_le _ _ small]
      exact Nat.sub_le _ _
    · contradiction
  · contradiction

theorem arm_outgoing (r : Record) (old limit result : UInt64)
    (init : old ≤ argCapacity) (cap : limit ≤ argCapacity)
    (ok : stack_argument_fits r.right r.extra = true)
    (run : arm_arguments r old limit = some (result,r.right)) :
    result ≤ argCapacity ∧ r.right ≤ argCapacity := by
  refine ⟨?_,stack_argument r ok⟩
  simp [arm_arguments,Id.run,pure] at run
  split at run
  · contradiction
  · rename_i bound
    split at run
    · cases run; exact UInt64.le_trans (UInt64.not_lt.mp bound) cap
    · cases run; exact init

theorem callee_count (mask : UInt32) : bounded (arm_callee mask) := by
  have wide (x : UInt32) : bounded (UInt64.ofInt x.toNat) := by
    have bound := x.toNat_lt
    simp [bounded,displacementLimit,UInt32.size,UInt64.ofInt]; omega
  simp [arm_callee,Id.run,pure]
  split
  · exact show bounded 0 by decide
  · exact wide _

theorem signed_frame_limit (allow : Bool) : (x_limit_for allow).toNat ≤ dispMax := by
  cases allow <;> decide

def Outgoing (bytes : UInt64) : Prop :=
  bounded bytes ∧ bytes.toNat % spillWordBytes.toNat = 0

theorem outgoing_slots (slots : UInt64) (count : slots ≤ argumentLimit) :
    Outgoing (align_up (slots * homeWord) stackAlign) := by
  have small := UInt64.le_iff_toNat_le.mp count
  have scaled : (slots * homeWord).toNat = slots.toNat * homeWord.toNat := by
    rw [UInt64.toNat_mul,Nat.mod_eq_of_lt (by simp [argumentLimit,homeWord] at small ⊢; omega)]
  have round := round_stack (slots * homeWord) (by
    rw [scaled]
    simp [argumentLimit,homeWord,stackAlign,UInt64.size] at small ⊢; omega)
  refine ⟨?_,round.2.2⟩
  have high := round.2.1
  rw [scaled] at high
  simp [bounded,argumentLimit,homeWord,stackAlign,displacementLimit,UInt32.size] at high small ⊢
  omega

theorem win_outgoing (r : Record) (old : UInt64) (good : Outgoing old)
    (count : r.right ≤ argumentLimit) : Outgoing (win_arguments r old) := by
  simp [win_arguments,Id.run,pure]
  split <;> split
  · exact outgoing_slots r.right count
  · exact good
  · exact outgoing_slots winRegs (by decide)
  · exact good

theorem sysv_outgoing (args old : UInt64) (good : Outgoing old)
    (count : args ≤ argumentLimit) : Outgoing (sysv_arguments args old) := by
  simp [sysv_arguments,Id.run,pure]
  split
  · rename_i extra
    split
    · apply outgoing_slots (args - gpRegs)
      rw [UInt64.le_iff_toNat_le,UInt64.toNat_sub_of_le _ _ (UInt64.le_of_lt extra)]
      exact Nat.le_trans (Nat.sub_le _ _) (UInt64.le_iff_toNat_le.mp count)
    · exact good
  · exact good

abbrev GResume := UInt64 → UInt64 → UInt64 → UInt64 → UInt32 → UInt64
abbrev ZResume := UInt64 → UInt64 → UInt64 → UInt64 → UInt64 → UInt64 → FrameLayout →
   Array UInt64 → UInt64 → Option UInt32 × Array UInt64


def gSteps : Nat → GResume → GResume
  | 0, k => k
  | n+1, k => openG4 (gSteps n k)

def zSteps : Nat → ZResume → ZResume
  | 0, k => k
  | n+1, k => openZ7 (zSteps n k)

theorem save_scan (n : Nat) (k : GResume) (i stop slots old : UInt64)
    (mask : UInt32) (before : i ≤ stop) (live : slots ≤ i)
    (cap : bounded stop) (safe : bounded old)
    (time : stop.toNat - i.toNat < n) : bounded (gSteps n k i stop slots old mask) := by
  induction n generalizing i slots with
  | zero => omega
  | succ n ih =>
    simp [gSteps,openG4,Id.run,pure]
    split
    · rename_i more
      have step := next_index i stop more
      have strict := UInt64.lt_iff_toNat_lt.mp more
      have next := ih (i+1) slots step.2 (UInt64.le_trans live
        (UInt64.le_iff_toNat_le.mpr (by rw [step.1]; omega))) (by rw [step.1]; omega)
      split
      · exact next
      · have nextSlot := next_index slots stop (UInt64.lt_of_le_of_lt live more)
        apply ih _ _ step.2
        · rw [UInt64.le_iff_toNat_le,step.1,nextSlot.1]
          exact Nat.add_le_add_right (UInt64.le_iff_toNat_le.mp live) _
        · rw [step.1]; omega
    · split
      · exact Nat.le_trans (UInt64.le_iff_toNat_le.mp (UInt64.le_trans live before)) cap
      · exact safe

theorem save_count (n : Nat) (k : GResume) (f : FrameLayout) (mask : UInt32)
    (old : UInt64) (safe : bounded old) (time : registerCount < n) :
    bounded (openG (gSteps n k) f mask old) := by
  simp [openG,Id.run,pure]
  split
  · exact save_scan n k _ _ _ _ _ UInt64.zero_le UInt64.zero_le (by decide) safe time
  · exact save_scan n k _ _ _ _ _ UInt64.zero_le UInt64.zero_le (by decide) safe
      (Nat.lt_of_le_of_lt (by decide) time)

-- Only the high byte of the final product can reach the count.
-- This bound suffices for the save-area products without assuming
-- that the mask uses a particular subset of registers.
theorem pop_bound (x : UInt64) : (count_ones_u64 x).toNat < popByteLimit := by
  have high (y : UInt64) : (UInt32.ofInt (y >>> popShift).toNat).toNat < popByteLimit := by
    have max := y.toNat_lt
    simp [UInt32.ofInt,UInt64.toNat_shiftRight,Nat.shiftRight_eq_div_pow,popShift,popByteLimit]
    omega
  unfold count_ones_u64 «$block_count_ones_u64_0»
  dsimp only [Id.run,pure]
  apply high

theorem callee_masks (mask : UInt32) :
    bounded (saved_bytes mask).1 ∧ bounded (saved_bytes mask).2 := by
  have width (v : UInt32) (small : v.toNat < popByteLimit) (slot : UInt64) (kind : slot = homeWord ∨ slot = stackAlign) :
      bounded (UInt64.ofInt (Int.ofNat v.toNat) * slot) := by
    unfold popByteLimit at small
    rcases kind with eq|eq <;>
      simp [bounded,displacementLimit,UInt32.size,UInt64.ofInt,homeWord,stackAlign,eq] <;> omega
  unfold saved_bytes «$block_saved_bytes_0»
  dsimp only [Id.run,pure]
  constructor
  · refine width _ ?_ _ (Or.inl rfl)
    apply pop_bound
  · refine width _ ?_ _ (Or.inr rfl)
    apply pop_bound

def SpillCount (slots : Array UInt64) := slots.size ≤ displacementLimit

theorem count_index (slots : Array UInt64) (safe : SpillCount slots) :
    (UInt64.ofNat slots.size).toNat = slots.size := by
  simp [SpillCount,displacementLimit,UInt32.size] at safe
  apply Nat.mod_eq_of_lt; omega

theorem can_grow (slots : Array UInt64) (safe : SpillCount slots)
    (base width limit endPos : UInt64)
    (space : base.toNat ≤ displacementLimit + displacementLimit)
    (kind : width = homeWord ∨ width = stackAlign) (signed : limit.toNat ≤ dispMax)
    (fits : aligned_frame_size (base + UInt64.ofNat slots.size * width + width) ≤ limit) :
    SpillCount (slots.push endPos) := by
  have count := count_index slots safe
  simp [SpillCount,displacementLimit,UInt32.size] at safe space
  have length : width.toNat = 8 ∨ width.toNat = 16 := by
    rcases kind with eq|eq <;> rw [eq] <;> decide
  have scaled : (UInt64.ofNat slots.size * width).toNat = slots.size * width.toNat := by
    rw [UInt64.toNat_mul,count]
    apply Nat.mod_eq_of_lt
    rcases length with eq|eq <;> rw [eq] <;> omega
  have offset := sum64 base (UInt64.ofNat slots.size * width) (by
    rw [scaled]; rcases length with eq|eq <;> rw [eq] <;> simp [UInt64.size] <;> omega)
  have size : UInt64.size = 2^64 := rfl
  have addr : returnBytes.toNat = 8 := rfl
  have align : stackAlign.toNat = 16 := rfl
  have last := sum64 (base + UInt64.ofNat slots.size * width) width (by
    rw [offset,scaled]; rcases length with eq|eq <;> rw [eq] <;> omega)
  have lower := x_rounded (base + UInt64.ofNat slots.size * width + width) (by
    rw [last,offset,scaled]; rcases length with eq|eq <;> rw [eq] <;> omega)
  have upper := Nat.le_trans lower.1 (Nat.le_trans (UInt64.le_iff_toNat_le.mp fits) signed)
  rw [last,offset,scaled] at upper
  unfold dispMax at upper
  simp [SpillCount,displacementLimit,UInt32.size]
  rcases length with eq|eq <;> rw [eq] at upper <;> omega

theorem spill_scan (f : FrameLayout) (slots : Array UInt64) (safe : SpillCount slots)
    (signed : f.limit.toNat ≤ dispMax) (width base value last : UInt64)
    (kind : width = homeWord ∨ width = stackAlign)
    (space : base.toNat ≤ displacementLimit + displacementLimit)
    (n : Nat) (k : ZResume) (i stop : UInt64)
    (count : stop = UInt64.ofNat slots.size) (time : stop.toNat - i.toNat < n) :
    SpillCount (zSteps n k i stop width stop base last f slots value).2 := by
  subst stop
  induction n generalizing i with
  | zero => omega
  | succ n ih =>
    simp [zSteps,openZ7,Id.run,pure]
    split
    · rename_i more
      split
      · rename_i reusable
        simp [UInt64.ne_of_lt more,SpillCount]
        exact safe
      · apply ih
        rw [(next_index _ _ more).1]
        have strict := UInt64.lt_iff_toNat_lt.mp more
        omega
    · split
      · exact safe
      · rename_i cap
        exact can_grow slots safe base width f.limit last space kind signed (UInt64.not_lt.mp cap)

theorem spill_length (f : FrameLayout) (slots : Array UInt64) (safe : SpillCount slots)
    (signed : f.limit.toNat ≤ dispMax) (area : bounded f.outgoing) (locals : bounded f.size)
    (n : Nat) (k : ZResume) (value last : UInt64) (time : slots.size < n) :
    SpillCount (openZ (zSteps n k) f slots value last).2 := by
  have count : (UInt64.ofNat slots.size).toNat - (0 : UInt64).toNat < n := by
    rw [count_index _ safe]; simpa using time
  have small : f.outgoing.toNat ≤ displacementLimit + displacementLimit := Nat.le_trans area (Nat.le_add_left _ _)
  have both : (f.outgoing + f.size).toNat ≤ displacementLimit + displacementLimit := by
    rw [UInt64.toNat_add]
    exact Nat.le_trans (Nat.mod_le _ _) (Nat.add_le_add area locals)
  simp [openZ,Id.run,pure]
  split <;> split
  · exact spill_scan f slots safe signed stackAlign _ value last (Or.inr rfl) both n k _ _ rfl count
  · exact spill_scan f slots safe signed homeWord _ value last (Or.inl rfl) both n k _ _ rfl count
  · exact spill_scan f slots safe signed stackAlign _ value last (Or.inr rfl) small n k _ _ rfl count
  · exact spill_scan f slots safe signed homeWord _ value last (Or.inl rfl) small n k _ _ rfl count

inductive ArmCalls : UInt64 → UInt64 → Prop where
  | start : ArmCalls 0 arm_arg_limit
  | reset {bytes limit} (prior : ArmCalls bytes limit) : ArmCalls bytes arm_arg_limit
  | push {bytes limit next} (prior : ArmCalls bytes limit) (r : Record)
      (fits : stack_argument_fits r.right r.extra = true)
      (step : arm_arguments r bytes limit = some (next,r.right)) : ArmCalls next r.right

theorem arm_call_bound {bytes limit : UInt64} (history : ArmCalls bytes limit) :
    bytes ≤ argCapacity ∧ limit ≤ argCapacity := by
  induction history with
  | start => rw [argument_limits.1]; exact ⟨UInt64.zero_le,UInt64.le_refl _⟩
  | reset _ ih => rw [argument_limits.1]; exact ⟨ih.1,UInt64.le_refl _⟩
  | push _ r fits step ih => exact arm_outgoing r _ _ _ ih.1 ih.2 fits step

theorem arm_caller (f : ArmLayout) (out limit : UInt64) (mask : UInt32) (calls darwin used : Bool)
    (h c : UInt32) (inMemory : Bool) (vectors : UInt32) (u : ArmUse) (live : used = true ∨ h ≠ c)
    (history : ArmCalls out limit)
    (n : Nat) (words : Array UInt64) (records : UInt64)
    (layout : openA (aSteps n) words records = some f)
    (run : arm_use f out used h c (arm_callee mask) darwin calls inMemory vectors = some u)
    (slots : Array UInt64) (trace : SpillTrace u.bytes slots)
    (entry : UInt64) (base : entry.toNat % spillWordBytes.toNat = 0)
    (space : armLimit ≤ entry) :
    StackRoom entry (arm_spills u.bytes (UInt64.ofNat slots.size)) u.outgoing f.size := by
  have cap := UInt64.le_iff_toNat_le.mp (arm_call_bound history).1
  exact spill_stack f out _ _ _ _ _ _ _ _ u live (Nat.le_trans cap (by decide))
    (callee_count mask) n words records layout run slots trace entry base space

inductive XCalls : UInt64 → Prop where
  | start : XCalls 0
  | windows {old} (prior : XCalls old) (r : Record)
      (fit : r.right ≤ x_arg_limit) : XCalls (win_arguments r old)
  | sysv {old} (prior : XCalls old) (args : UInt64)
      (fit : args ≤ x_arg_limit) : XCalls (sysv_arguments args old)

theorem x_call_bound {bytes : UInt64} (history : XCalls bytes) : Outgoing bytes := by
  induction history with
  | start => exact ⟨by decide,rfl⟩
  | windows _ r fit ih => rw [argument_limits.2] at fit; exact win_outgoing r _ ih fit
  | sysv _ args fit ih => rw [argument_limits.2] at fit; exact sysv_outgoing args _ ih fit

-- The spill table changes only through first-fit selection and growth.
-- Counting the live save mask can also raise the caller-save maximum.
inductive XAllocation (f : FrameLayout) : UInt64 → Array UInt64 → Prop where
  | start : XAllocation f 0 #[]
  | save {old slots} (prior : XAllocation f old slots) (mask : UInt32)
      (n : Nat) (k : GResume) (time : registerCount < n) :
      XAllocation f (openG (gSteps n k) f mask old) slots
  | spill {old slots} (prior : XAllocation f old slots) (value last : UInt64)
      (n : Nat) (k : ZResume) (time : slots.size < n) :
      XAllocation f old (openZ (zSteps n k) f slots value last).2

theorem x_counts {f : FrameLayout} {saves : UInt64} {slots : Array UInt64}
    (signed : f.limit.toNat ≤ dispMax) (area : bounded f.outgoing) (locals : bounded f.size)
    (trace : XAllocation f saves slots) : bounded saves ∧ SpillCount slots := by
  induction trace with
  | start => exact ⟨by decide,by simp [SpillCount]⟩
  | save _ mask n k time ih => exact ⟨save_count n k f mask _ ih.1 time,ih.2⟩
  | spill _ value last n k time ih =>
    exact ⟨ih.1,spill_length f _ ih.2 signed area locals n k value last time⟩

theorem x_caller (initial f : FrameLayout) (mask : UInt32) (saves : UInt64) (slots : Array UInt64)
    (calls allow : Bool) (u : XUse) (active : f.used = true)
    (n : Nat) (words : Array UInt64) (records : UInt64)
    (layout : openX (xSteps n) words records (x_limit_for allow) = some initial)
    (limit : f.limit = x_limit_for allow) (kept : f.size = initial.size)
    (history : XCalls f.outgoing) (trace : XAllocation f saves slots)
    (run : x_use f (UInt64.ofNat slots.size) saves (saved_bytes mask).1 (saved_bytes mask).2 calls = some u)
    (entry : UInt64) (base : entry.toNat % spillWordBytes.toNat = 0)
    (space : u.frame_size.toUInt64 ≤ entry) :
    u.frame_size.toNat ≤ dispMax ∧ StackRoom entry u.frame_size.toUInt64 u.local_frame f.size := by
  have signed := signed_frame_limit allow
  have cap := Nat.le_trans signed (show dispMax ≤ displacementLimit by decide)
  have locals : bounded f.size := by
    rw [kept]
    exact Nat.le_trans (UInt64.le_iff_toNat_le.mp (x86_frame n initial cap layout).2.2) cap
  rw [← limit] at signed
  obtain ⟨area,aligned⟩ := x_call_bound history
  obtain ⟨save,spill⟩ := x_counts signed area locals trace
  have table : bounded (UInt64.ofNat slots.size) := by
    unfold bounded
    rw [count_index slots spill]
    exact spill
  have masks := callee_masks mask
  exact x_stack f _ _ _ _ _ u ⟨active,signed,aligned,area,locals,table,save,masks.1,masks.2⟩
    run entry base space

end NativeFrames.Vesper
