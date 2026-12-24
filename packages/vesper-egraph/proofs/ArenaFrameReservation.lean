namespace NativeFrames.Vesper
open FrameBlocks Resumption.Vesper.Scalar

abbrev bounded (x : UInt64) := x.toNat ≤ displacementLimit

theorem round_stack (x : UInt64) (safe : x.toNat + stackAlign.toNat ≤ UInt64.size) :
    x.toNat ≤ (align_up x stackAlign).toNat ∧
    (align_up x stackAlign).toNat < x.toNat + stackAlign.toNat ∧
    (align_up x stackAlign).toNat % spillWordBytes.toNat = 0 := by
  obtain ⟨lo,hi,m⟩ := aligned_offset x stackAlign (by decide) (by decide) safe
  refine ⟨UInt64.le_iff_toNat_le.mp lo,?_,?_⟩
  · simp [stackAlign] at hi ⊢; omega
  · simp [stackAlign] at m ⊢
    change _ % 8 = 0
    omega

theorem sum64 (a b : UInt64) (safe : a.toNat + b.toNat < UInt64.size) :
    (a + b).toNat = a.toNat + b.toNat := by
  rw [UInt64.toNat_add,Nat.mod_eq_of_lt safe]

abbrev homeWord : UInt64 := 8
abbrev callBytes : Nat := 144

-- The leaf, non-Darwin caller and Darwin caller all reserve the
-- aligned local extent. Only the last path adds the frame record.
theorem arm_extent (f : ArmLayout) (out regs : UInt64)
    (outside : bounded out) (inside : bounded f.size) (count : bounded regs)
    (multiple : f.size.toNat % spillWordBytes.toNat = 0) :
    let area := align_up out stackAlign
    let locals := area + f.size
    let saved := align_up (regs * homeWord) stackAlign
    let stop := locals + saved
    let record := align_up stop stackAlign
    let enough (bytes : UInt64) := area.toNat + f.size.toNat ≤ bytes.toNat ∧
      bytes.toNat % spillWordBytes.toNat = 0
    enough locals ∧ enough (stop + call_frame_bytes) ∧ enough (record + stackAlign + call_frame_bytes) := by
  simp [bounded,displacementLimit,UInt32.size] at outside inside count
  have size : UInt64.size = 2^64 := rfl
  have align : stackAlign.toNat = 16 := rfl
  have word : spillWordBytes.toNat = 8 := rfl
  have space := round_stack out (by omega)
  let area := align_up out stackAlign
  let locals := area + f.size
  let saved := align_up (regs * homeWord) stackAlign
  let stop := locals + saved
  let record := align_up stop stackAlign
  have exactLocal := sum64 area f.size (by unfold area; omega)
  have home : homeWord.toNat = 8 := rfl
  have scaled : (regs * homeWord).toNat = regs.toNat * homeWord.toNat := by
    rw [UInt64.toNat_mul,Nat.mod_eq_of_lt (by rw [home]; omega)]
  have saves := round_stack (regs * homeWord) (by rw [home] at scaled; omega)
  have exactStop := sum64 locals saved (by unfold locals saved area at *; rw [home] at scaled; omega)
  have recAlign := round_stack stop (by unfold stop; unfold locals saved area at *; rw [home] at scaled; omega)
  have call : call_frame_bytes.toNat = callBytes := rfl
  unfold callBytes at call
  have direct := sum64 stop call_frame_bytes (by unfold stop locals saved area at *; rw [home] at scaled; omega)
  have first := sum64 record stackAlign (by unfold record stop locals saved area at *; rw [home] at scaled; omega)
  have full := sum64 (record + stackAlign) call_frame_bytes (by unfold record stop locals saved area at *; rw [home] at scaled; omega)
  let enough (bytes : UInt64) := area.toNat + f.size.toNat ≤ bytes.toNat ∧
    bytes.toNat % spillWordBytes.toNat = 0
  have ok : enough locals ∧ enough (stop + call_frame_bytes) ∧
      enough (record + stackAlign + call_frame_bytes) := by
    unfold enough record stop locals saved area at *
    rw [home] at scaled
    simp only [word] at *
    omega
  exact ok

theorem arm_reserved (f : ArmLayout) (out regs : UInt64) (calls darwin used : Bool)
    (h c : UInt32) (inMemory : Bool) (vectors : UInt32) (u : ArmUse) (live : used = true ∨ h ≠ c)
    (outside : bounded out) (inside : bounded f.size) (count : bounded regs)
    (multiple : f.size.toNat % spillWordBytes.toNat = 0)
    (run : arm_use f out used h c regs darwin calls inMemory vectors = some u) :
    u.bytes ≤ armLimit ∧ u.outgoing = align_up out stackAlign ∧
    u.outgoing.toNat + f.size.toNat ≤ u.bytes.toNat ∧
    u.bytes.toNat % spillWordBytes.toNat = 0 := by
  have ok := arm_extent f out regs outside inside count multiple
  let area := align_up out stackAlign
  let enough (bytes : UInt64) := area.toNat + f.size.toNat ≤ bytes.toNat ∧
    bytes.toNat % spillWordBytes.toNat = 0
  have valid : (used = false → h ≠ c) := by intro unused; simp [unused] at live; exact live
  have last (bytes : UInt64) (good : enough bytes)
      (eq : «$block_arm_use_27» area bytes = some u) :
      u.bytes ≤ armLimit ∧ u.outgoing = area ∧
      u.outgoing.toNat + f.size.toNat ≤ u.bytes.toNat ∧
      u.bytes.toNat % spillWordBytes.toNat = 0 := by
    simp [Id.run,pure] at eq
    split at eq
    · contradiction
    · rename_i fit
      cases eq
      exact ⟨UInt64.not_lt.mp fit,rfl,good⟩
  have plain := last _ ok.1
  have callOnly := last _ ok.2.1
  have framed := last _ ok.2.2
  have post : «$block_arm_use_15» area regs darwin calls (area + f.size) = some u := by
    cases used
    · have diff := valid rfl
      simp [arm_use,Id.run,pure,diff,-«$block_arm_use_15»] at run
      exact run
    · simp [arm_use,Id.run,pure,-«$block_arm_use_15»] at run
      exact run
  cases calls <;> cases darwin <;> simp [Id.run,pure,-«$block_arm_use_27»] at post
  · exact plain post
  · exact plain post
  · exact callOnly post
  · split at post
    · exact callOnly post
    · exact framed post

theorem arm_frame_bound (n : Nat) (out : ArmLayout) (i count used : UInt64)
    (slots : Array FrameSlot) (words : Array UInt64) (within : used ≤ armLimit)
    (ok : aSteps n i count slots used words = some out) :
    bounded out.size ∧ out.size.toNat % spillWordBytes.toNat = 0 := by
  induction n generalizing i slots used with
  | zero => simp [aSteps] at ok
  | succ n ih =>
    have aligned : bounded (align_up used stackAlign) ∧
        (align_up used stackAlign).toNat % spillWordBytes.toNat = 0 := by
      simp [armLimit, UInt64.le_iff_toNat_le] at within
      have rounded := round_stack used (by simp [stackAlign,UInt64.size]; omega)
      refine ⟨?_, rounded.2.2⟩
      have cap := rounded.2.1
      simp [bounded,displacementLimit,UInt32.size,stackAlign] at cap ⊢
      omega
    simp [aSteps, openA1, Id.run, pure] at ok
    repeat' first | split at ok | contradiction
    · rename_i _ _ _ _ _ _ _ room
      exact ih _ _ _ (UInt64.not_lt.mp room) ok
    · cases ok; exact aligned
    · cases ok; exact aligned

theorem page_room (bytes : UInt64) (safe : bytes.toNat + armPage.toNat ≤ UInt64.size)
    (aligned : bytes.toNat % spillWordBytes.toNat = 0) :
    bytes.toNat ≤ (allocation_size bytes).toNat ∧
    (allocation_size bytes).toNat % spillWordBytes.toNat = 0 := by
  have rounded := aligned_offset bytes armPage (by decide) (by decide) safe
  suffices allocation_size bytes = bytes ∨ allocation_size bytes = align_up bytes armPage by
    rcases this with small | large
    · rw [small]; exact ⟨Nat.le_refl _, aligned⟩
    · rw [large]
      refine ⟨UInt64.le_iff_toNat_le.mp rounded.1,?_⟩
      have multiple := rounded.2.2
      rw [show armPage.toNat = 2 ^ pageShift by rfl] at multiple
      change _ % 8 = 0
      unfold pageShift at multiple
      omega
  by_cases small : bytes ≤ armMax
  · left
    simp [armMax,armPage,pageShift] at small
    simp [allocation_size,Id.run,pure,small]
  · right
    simp [armMax,armPage,pageShift] at small
    simp [allocation_size,Id.run,pure,UInt64.not_le.mpr small,armPage,pageShift]

theorem arm_extra (bytes slots : UInt64) (small : bytes ≤ armLimit) (room : bounded slots) :
    bytes.toNat + slots.toNat * homeWord.toNat ≤ (arm_spills bytes slots).toNat ∧
    (arm_spills bytes slots).toNat % spillWordBytes.toNat = 0 := by
  simp [armLimit,UInt64.le_iff_toNat_le] at small
  simp [bounded,displacementLimit,UInt32.size] at room
  have size : UInt64.size = 2^64 := rfl
  have home : homeWord.toNat = 8 := rfl
  have scaled : (slots * homeWord).toNat = slots.toNat * homeWord.toNat := by
    rw [UInt64.toNat_mul,Nat.mod_eq_of_lt (by rw [home]; omega)]
  have used := sum64 bytes (slots * homeWord) (by rw [home] at scaled; omega)
  have align : stackAlign.toNat = 16 := rfl
  have frame := round_stack (bytes + slots * homeWord) (by rw [home] at scaled; omega)
  have page : armPage.toNat = 2^pageShift := rfl
  unfold pageShift at page
  have total := page_room (align_up (bytes + slots * homeWord) stackAlign)
    (by rw [home] at scaled; omega) frame.2.2
  rw [← scaled,← used]
  exact ⟨Nat.le_trans frame.1 total.1,total.2⟩

-- The late spill pass increases the reservation after the initial
-- allocation. Its word count can be arbitrary within the index bound.
theorem arm_stack (f : ArmLayout) (out regs : UInt64) (calls darwin used : Bool)
    (h c : UInt32) (inMemory : Bool) (vectors : UInt32) (u : ArmUse) (live : used = true ∨ h ≠ c)
    (outside : bounded out) (count : bounded regs)
    (n : Nat) (words : Array UInt64) (records : UInt64)
    (layout : openA (aSteps n) words records = some f)
    (run : arm_use f out used h c regs darwin calls inMemory vectors = some u)
    (slots : UInt64) (room : bounded slots) (spillMode : Bool) (entry : UInt64)
    (base : entry.toNat % spillWordBytes.toNat = 0)
    (space : (if spillMode then arm_spills u.bytes slots else allocation_size u.bytes) ≤ entry) :
    StackRoom entry (if spillMode then arm_spills u.bytes slots else allocation_size u.bytes)
      u.outgoing f.size := by
  obtain ⟨inside,multiple⟩ := arm_frame_bound n f 0 records 0 #[] words UInt64.zero_le layout
  obtain ⟨small,eq,reserved,aligned⟩ :=
    arm_reserved f out regs calls darwin used h c inMemory vectors u live outside inside count multiple run
  have start := (round_stack out (by
    simp [bounded,displacementLimit,UInt32.size] at outside
    simp [stackAlign,UInt64.size]; omega)).2.2
  rw [← eq] at start
  cases spillMode
  · have total := page_room u.bytes (by
      simp [armLimit,UInt64.le_iff_toNat_le] at small
      simp [armPage,pageShift,UInt64.size]; omega) aligned
    exact ⟨space,Nat.le_trans reserved total.1,base,total.2,start⟩
  · have total := arm_extra u.bytes slots small room
    exact ⟨space,Nat.le_trans reserved (Nat.le_trans (Nat.le_add_right _ _) total.1),
      base,total.2,start⟩

def XReserved (f : FrameLayout) (u : XUse) : Prop :=
  u.frame_size.toNat ≤ dispMax ∧ u.local_frame.toNat + f.size.toNat ≤ u.frame_size.toNat ∧
  u.frame_size.toNat % spillWordBytes.toNat = 0 ∧
  u.local_frame.toNat % spillWordBytes.toNat = 0

theorem x_limit (f : FrameLayout) (u : XUse) (area bytes : UInt64)
    (limit : f.limit.toNat ≤ dispMax)
    (inside : area.toNat + f.size.toNat ≤ bytes.toNat)
    (size : bytes.toNat % spillWordBytes.toNat = 0)
    (base : area.toNat % spillWordBytes.toNat = 0)
    (run : «$block_x_use_24» area f bytes = some u) : XReserved f u := by
  simp [Id.run,pure] at run
  split at run
  · contradiction
  · rename_i fit
    have safe := Nat.le_trans (UInt64.le_iff_toNat_le.mp (UInt64.not_lt.mp fit)) limit
    have narrow : (UInt32.ofInt bytes.toNat).toNat = bytes.toNat := by
      unfold dispMax at safe
      simp [UInt32.ofInt]
      omega
    cases run
    simp only [XReserved,narrow]
    exact ⟨safe,inside,size,base⟩

theorem x_rounded (used : UInt64)
    (room : used.toNat + returnBytes.toNat + stackAlign.toNat ≤ UInt64.size) :
    used.toNat ≤ (aligned_frame_size used).toNat ∧
    (aligned_frame_size used).toNat % spillWordBytes.toNat = 0 := by
  have align : stackAlign.toNat = 16 := rfl
  have bytes : returnBytes.toNat = 8 := rfl
  have exactSum := sum64 used returnBytes (by omega)
  have round := round_stack (used + returnBytes) (by omega)
  have lo : returnBytes ≤ align_up (used + returnBytes) stackAlign :=
    UInt64.le_iff_toNat_le.mpr (by omega)
  change used.toNat ≤ (align_up (used + returnBytes) stackAlign - returnBytes).toNat ∧
    (align_up (used + returnBytes) stackAlign - returnBytes).toNat % spillWordBytes.toNat = 0
  rw [UInt64.toNat_sub_of_le _ _ lo]
  rw [show spillWordBytes.toNat = 8 from rfl] at round ⊢
  omega

theorem x_saved (f : FrameLayout) (u : XUse) (area start gp xmm : UInt64) (calls : Bool)
    (limit : f.limit.toNat ≤ dispMax)
    (base : area.toNat % spillWordBytes.toNat = 0)
    (inside : area.toNat + f.size.toNat ≤ start.toNat)
    (room : start.toNat + gp.toNat + stackAlign.toNat + xmm.toNat + returnBytes.toNat +
      stackAlign.toNat ≤ UInt64.size)
    (run : «$block_x_use_15» area start gp xmm f calls = some u) : XReserved f u := by
  have align : stackAlign.toNat = 16 := rfl
  have sum := sum64 start gp (by omega)
  have round := round_stack (start + gp) (by omega)
  have vector := sum64 (align_up (start + gp) stackAlign) xmm (by omega)
  have endSize : start.toNat ≤ (callee_save_end start gp xmm).toNat ∧
      (callee_save_end start gp xmm).toNat + returnBytes.toNat + stackAlign.toNat ≤ UInt64.size := by
    have shape : callee_save_end start gp xmm = start + gp ∨
        callee_save_end start gp xmm = align_up (start + gp) stackAlign + xmm := by
      by_cases zero : xmm = 0
      · left; simp [callee_save_end,zero,Id.run,pure]
      · right; simp [callee_save_end,zero,stackAlign,Id.run,pure]
    rcases shape with eq|eq <;> rw [eq] <;> omega
  have aligned := x_rounded _ endSize.2
  have enough := Nat.le_trans inside endSize.1
  have regular := x_limit f u area _ limit (Nat.le_trans enough aligned.1) aligned.2 base
  simp [Id.run,pure,-«$block_x_use_24»] at run
  split at run
  · rename_i zero
    split at run
    · rw [zero] at enough
      exact x_limit f u area 0 limit enough rfl base run
    · exact regular run
  · exact regular run

structure XInputs (f : FrameLayout) (spills saves gp xmm : UInt64) : Prop where
  live : f.used = true
  limit : f.limit.toNat ≤ dispMax
  aligned : f.outgoing.toNat % spillWordBytes.toNat = 0
  area : bounded f.outgoing
  localSize : bounded f.size
  spillsFit : bounded spills
  savesFit : bounded saves
  gpFit : bounded gp
  xmmFit : bounded xmm

theorem slot_scale (n width : UInt64) (fits : bounded n)
    (kind : width = homeWord ∨ width = stackAlign) :
    (n * width).toNat ≤ displacementLimit * stackAlign.toNat := by
  simp [bounded,displacementLimit,UInt32.size] at fits
  rcases kind with eq|eq <;>
    simp [eq,UInt64.toNat_mul,homeWord,stackAlign,displacementLimit,UInt32.size] <;> omega

-- Both orders of the caller-save area cover the explicit locals.
-- Moving it in front of the locals shifts all following save slots.
theorem x_selected (f : FrameLayout) (spills saves gp xmm : UInt64) (calls : Bool)
    (u : XUse) (inputs : XInputs f spills saves gp xmm)
    (width : UInt64) (kind : width = homeWord ∨ width = stackAlign)
    (run : «$block_x_use_6» (f.outgoing + f.size) gp xmm f calls saves spills width = some u) :
    XReserved f u := by
  obtain ⟨_,limit,base,area,locals,s,e,registers,vectors⟩ := inputs
  have spill := slot_scale _ _ s kind
  have save := slot_scale _ _ e kind
  simp only [bounded,displacementLimit,UInt32.size,show stackAlign.toNat = 16 from rfl] at area locals spill save registers vectors
  have align : stackAlign.toNat = 16 := rfl
  have size : UInt64.size = 2^64 := rfl
  have bytes : returnBytes.toNat = 8 := rfl
  have prefixSum := sum64 f.outgoing f.size (by omega)
  have endSpill := sum64 (f.outgoing + f.size) (spills * width) (by omega)
  have endSave := sum64 (f.outgoing + f.size + spills * width) (saves * width) (by omega)
  have regular := x_saved f u f.outgoing (f.outgoing + f.size + spills * width + saves * width)
    gp xmm calls limit base (by omega) (by omega)
  have first := sum64 f.outgoing (saves * width) (by omega)
  have rounded := round_stack (f.outgoing + saves * width) (by omega)
  have shift := UInt64.toNat_sub_of_le (align_up (f.outgoing + saves * width) stackAlign) f.outgoing
    (UInt64.le_iff_toNat_le.mpr (by omega))
  have endShift := sum64 (f.outgoing + f.size + spills * width)
    (align_up (f.outgoing + saves * width) stackAlign - f.outgoing) (by omega)
  have moved := x_saved f u (align_up (f.outgoing + saves * width) stackAlign)
    (f.outgoing + f.size + spills * width +
      (align_up (f.outgoing + saves * width) stackAlign - f.outgoing))
    gp xmm calls limit rounded.2.2 (by omega) (by omega)
  simp [Id.run,pure,-«$block_x_use_15»] at run
  split at run
  · exact regular run
  split at run
  · split at run
    · split at run
      · exact moved run
      · exact regular run
    · exact regular run
  · exact regular run

theorem x_stack (f : FrameLayout) (spills saves gp xmm : UInt64) (calls : Bool)
    (u : XUse) (inputs : XInputs f spills saves gp xmm)
    (run : x_use f spills saves gp xmm calls = some u)
    (entry : UInt64) (base : entry.toNat % spillWordBytes.toNat = 0)
    (space : u.frame_size.toUInt64 ≤ entry) :
    u.frame_size.toNat ≤ dispMax ∧ StackRoom entry u.frame_size.toUInt64 u.local_frame f.size := by
  have reserved : XReserved f u := by
    simp [x_use,Id.run,pure,inputs.live,-«$block_x_use_6»] at run
    split at run
    · exact x_selected f spills saves gp xmm calls u inputs stackAlign (Or.inr rfl) run
    · exact x_selected f spills saves gp xmm calls u inputs homeWord (Or.inl rfl) run
  obtain ⟨limit,inside,aligned,start⟩ := reserved
  exact ⟨limit,space,by rw [UInt32.toNat_toUInt64]; exact inside,
    base,by rw [UInt32.toNat_toUInt64]; exact aligned,start⟩

end NativeFrames.Vesper
