namespace NativeFrames.Vesper
open FrameBlocks Resumption.Vesper.Scalar

-- The emitted shift helper uses a rotate and mask. Its result at every
-- representable bit index agrees with logical right shift.
theorem masked_rotate (x : UInt64) (n : Nat) (h : n < 64) :
    (x.toBitVec.rotateRight n &&& BitVec.ofNat 64 (2^(64-n)-1)) = x.toBitVec >>> n := by
  apply BitVec.eq_of_getElem_eq
  intro i hi
  have bit : (BitVec.ofNat 64 (2^(64-n)-1))[i] = decide (i < 64-n) := by
    change (BitVec.ofNat 64 _).getLsbD i = _
    rw [BitVec.getLsbD_ofNat, Nat.testBit_two_pow_sub_one]; simp [hi]
  rw [BitVec.getElem_and, bit, BitVec.getElem_rotateRight, BitVec.getElem_ushiftRight]
  have mod := Nat.mod_eq_of_lt h
  split
  · simp [show i < 64-n by omega, mod, BitVec.getElem_eq_testBit_toNat, BitVec.getLsbD]
  · have high : 64 ≤ n+i := by omega
    simp [show ¬ i < 64 - n by omega, BitVec.getLsbD]
    exact Nat.testBit_lt_two_pow (Nat.lt_of_lt_of_le x.toBitVec.isLt (Nat.pow_le_pow_right (by decide) high))

abbrev IResume := UInt64 → UInt64 → UInt64 → Array UInt8 → Unit × Array UInt8

def iSteps : Nat → IResume → IResume
  | 0, k => k
  | n+1, k => openI1 (iSteps n k)

abbrev immBytes : UInt64 := 4
abbrev immSteps := immBytes.toNat + 1
abbrev rexWide : UInt8 := 0x48
abbrev aluShort : UInt8 := 0x83
abbrev aluLong : UInt8 := 0x81
abbrev subRsp : UInt8 := 0xec
abbrev subExtension : UInt8 := 5
abbrev shortMax : UInt32 := 127

abbrev byteShift : UInt64 := 8
abbrev halfShift : UInt64 := byteShift + byteShift
abbrev topShift : UInt64 := halfShift + byteShift

theorem immediate_bytes (k : IResume) (out : Array UInt8) (x : UInt64) :
    openI (iSteps immSteps k) out x immBytes =
    ((), (((out.push x.toUInt8).push (x >>> byteShift).toUInt8).push (x >>> halfShift).toUInt8).push
      (x >>> topShift).toUInt8) := by
  have b : wrapping_shr_u64 x byteShift.toUInt32 = x >>> byteShift := UInt64.toBitVec_inj.mp (masked_rotate x byteShift.toNat (by decide))
  have c : wrapping_shr_u64 x halfShift.toUInt32 = x >>> halfShift := UInt64.toBitVec_inj.mp (masked_rotate x halfShift.toNat (by decide))
  have d : wrapping_shr_u64 x topShift.toUInt32 = x >>> topShift := UInt64.toBitVec_inj.mp (masked_rotate x topShift.toNat (by decide))
  rw [← b, ← c, ← d]
  have byte (y : UInt64) : UInt8.ofInt y.toNat = y.toUInt8 := by
    apply UInt8.toNat_inj.mp
    simp [UInt8.ofInt]
    omega
  simp [byte, openI, iSteps, openI1, immBytes, Id.run, pure]
  rfl

-- The supplied output already includes any page probes.
theorem x_adjust (k : IResume) (out : Array UInt8) (size : UInt32) :
    openD (openI (iSteps immSteps k)) out subExtension size =
    ((), if size = 0 then out else if size ≤ shortMax then
      (((out.push rexWide).push aluShort).push subRsp).push size.toUInt8
    else let pre := ((out.push rexWide).push aluLong).push subRsp
         let x := size.toUInt64
         (((pre.push x.toUInt8).push (x >>> byteShift).toUInt8).push (x >>> halfShift).toUInt8).push
           (x >>> topShift).toUInt8) := by
  have byte : UInt8.ofInt size.toNat = size.toUInt8 := by
    apply UInt8.toNat_inj.mp
    simp [UInt8.ofInt]
    omega
  have wide : UInt64.ofInt size.toNat = size.toUInt64 := by
    apply UInt64.toNat_inj.mp
    have bound := size.toNat_lt
    simp [UInt64.ofInt]
    omega
  simp [byte, wide, openD, Id.run, pure, shortMax]
  split
  · rfl
  split
  · rfl
  rw [immediate_bytes, UInt32.toUInt8_toUInt64]
  rfl

abbrev fieldShift : UInt32 := 10
abbrev fieldScale : UInt32 := 1 <<< fieldShift
abbrev spDest : UInt32 := 31
abbrev sourceShift : UInt32 := 5
abbrev spSource : UInt32 := spDest <<< sourceShift
abbrev subOpcode : UInt32 := 0xd1000000
abbrev armSubSp : UInt32 := subOpcode ||| spSource ||| spDest
abbrev scaledBit : UInt32 := 0x00400000
abbrev pageShift : Nat := 12
abbrev armPage : UInt64 := UInt64.ofNat (2 ^ pageShift)
abbrev armMax : UInt64 := armPage - 1

theorem arm_word (n : UInt64) (flag : UInt32) :
    stack_adjust subOpcode (flag ||| sh (UInt32.ofInt n.toNat) fieldShift) =
      subOpcode ||| spSource ||| spDest ||| flag ||| (n.toUInt32 <<< fieldShift) := by
  have val : UInt32.ofInt n.toNat = n.toUInt32 := by
    apply UInt32.toNat_inj.mp
    simp [UInt32.ofInt]
    omega
  have shift : sh n.toUInt32 fieldShift = n.toUInt32 <<< fieldShift := by
    change n.toUInt32 * fieldScale = _
    apply UInt32.toNat_inj.mp
    simp [Nat.shiftLeft_eq,fieldShift,fieldScale]
  rw [val,shift]
  change subOpcode ||| (flag ||| n.toUInt32 <<< fieldShift) ||| spSource ||| spDest = _
  ac_rfl

-- Unscaled immediates account for partial pages. Larger requests round
-- up to whole pages and set the scale bit on the subtraction word.
theorem arm_sub (bytes : UInt64) (fits : bytes ≤ armLimit) :
    bytes ≤ allocation_size bytes ∧
    ∃ field : UInt64, field ≤ armMax ∧ ∃ scaled : Bool,
      (allocation_size bytes).toNat = field.toNat * (if scaled then armPage.toNat else 1) ∧
      arm_adjust bytes = armSubSp ||| (if scaled then scaledBit else 0) |||
        (field.toUInt32 <<< fieldShift) := by
  have page : armPage.toNat = 2^pageShift := rfl
  have limit : armMax = UInt64.ofNat (2^pageShift - 1) := rfl
  by_cases small : bytes ≤ armMax
  · rw [limit] at small
    simp [pageShift] at small
    have size : allocation_size bytes = bytes := by simp [allocation_size, small,Id.run,pure]
    rw [size]
    refine ⟨UInt64.le_refl _,bytes,small,false,by simp,?_⟩
    have word := arm_word bytes 0
    rw [UInt32.zero_or] at word
    simp [arm_adjust,size,arithmetic_immediate,small,«Option::unwrap_or»,Id.run,pure]
    exact word
  · rw [limit] at small
    simp [pageShift] at small
    have notSmall := UInt64.not_le.mpr small
    have size : allocation_size bytes = align_up bytes armPage := by
      simp [allocation_size,notSmall,Id.run,pure,armPage,pageShift]
    have rounded := aligned_offset bytes armPage (by decide) (by decide)
      (by simp [armLimit,UInt64.le_iff_toNat_le] at fits; simp [armPage,pageShift,UInt64.size]; omega)
    rw [size]
    let field := align_up bytes armPage >>> UInt64.ofNat pageShift
    have div : field.toNat = (align_up bytes armPage).toNat / 2^pageShift := by
      simp [field,UInt64.toNat_shiftRight,Nat.shiftRight_eq_div_pow,pageShift]
    have upper : field ≤ armMax := by
      have lim := rounded.2.1
      simp [armLimit,UInt64.le_iff_toNat_le] at fits
      rw [page] at lim
      simp [UInt64.le_iff_toNat_le,armPage,armMax,pageShift]
      simp [pageShift] at lim div
      omega
    refine ⟨rounded.1,field,upper,true,?_,?_⟩
    · have eq := rounded.2.2
      rw [page] at eq
      simp only [ite_true, page]
      unfold pageShift at *
      omega
    have low : align_up bytes armPage &&& (armMax : UInt64) = 0 := by
      apply UInt64.toNat_inj.mp
      rw [UInt64.toNat_and]
      exact (Nat.and_two_pow_sub_one_eq_mod _ pageShift).trans rounded.2.2
    have big : ¬align_up bytes armPage ≤ armMax := fun h => notSmall (UInt64.le_trans rounded.1 h)
    have shr : wrapping_shr_u64 (align_up bytes armPage) (UInt32.ofNat pageShift) = field :=
      UInt64.toBitVec_inj.mp (masked_rotate _ pageShift (by decide))
    rw [limit] at low big upper
    simp [pageShift,armPage] at low big upper
    have over := UInt64.not_le.mpr big
    simp [armPage,pageShift] at shr
    simp [arm_adjust,size,arithmetic_immediate,over,low,shr,upper,armPage,pageShift,«Option::unwrap_or»,Id.run,pure]
    exact arm_word field scaledBit

abbrev addressOp : UInt64 := 31
abbrev loadOp : UInt64 := 32
abbrev storeOp : UInt64 := 36
abbrev wordBits : UInt64 := 64

theorem arm_slot (f : ArmLayout) (s : FrameSlot) (i delta area : UInt64)
    (row : f.slots[i.toNat]? = some s)
    (fits : delta.toNat + spillWordBytes.toNat ≤ s.size.toNat) :
    arm_local f ⟨addressOp,i,delta,0⟩ area = area + (s.offset + delta) ∧
    arm_local f ⟨loadOp,i,delta,wordBits⟩ area = area + (s.offset + delta) ∧
    ∀ src, arm_local f ⟨storeOp,src,i,delta⟩ area = area + (s.offset + delta) := by
  have bound : delta ≤ s.size := UInt64.le_iff_toNat_le.mpr (Nat.le_of_add_right_le fits)
  have room : (8 : UInt64) ≤ s.size - delta := by
    rw [UInt64.le_iff_toNat_le,UInt64.toNat_sub_of_le _ _ bound]
    exact Nat.le_sub_of_add_le (by rw [Nat.add_comm]; exact fits)
  simp [arm_local,arm_displacement,is_stack_store,arm_store_width,addressOp,loadOp,storeOp,
    wordBits,Id.run,pure,row,bound,room,«Option::unwrap_or»]

theorem x_slot (f : FrameLayout) (s : FrameSlot) (i delta area : UInt64)
    (row : f.slots[i.toNat]? = some s)
    (fits : delta.toNat + spillWordBytes.toNat ≤ s.size.toNat) :
    local_displacement f ⟨addressOp,i,delta,0⟩ area = some (area + (s.offset + delta)).toUInt32 ∧
    local_displacement f ⟨loadOp,i,delta,wordBits⟩ area = some (area + (s.offset + delta)).toUInt32 ∧
    ∀ src, local_displacement f ⟨storeOp,src,i,delta⟩ area = some (area + (s.offset + delta)).toUInt32 := by
  have bound : delta ≤ s.size := UInt64.le_iff_toNat_le.mpr (Nat.le_of_add_right_le fits)
  have room : (8 : UInt64) ≤ s.size - delta := by
    rw [UInt64.le_iff_toNat_le,UInt64.toNat_sub_of_le _ _ bound]
    exact Nat.le_sub_of_add_le (by rw [Nat.add_comm]; exact fits)
  simp [local_displacement,stack_displacement,is_stack_store,store_width,valid_width,addressOp,loadOp,storeOp,
    wordBits,Id.run,pure,row,bound,room]
  apply UInt32.toNat_inj.mp
  simp [UInt32.ofInt,UInt64.ofInt]
  omega

abbrev dispMax : Nat := 0x7fffffff

-- The area before explicit locals can include outgoing arguments and
-- caller saves. The reservation must cover that area and the frame.
structure StackRoom (entry total area extent : UInt64) : Prop where
  capacity : total ≤ entry
  reserved : area.toNat + extent.toNat ≤ total.toNat
  base : entry.toNat % spillWordBytes.toNat = 0
  shift : total.toNat % spillWordBytes.toNat = 0
  start : area.toNat % spillWordBytes.toNat = 0

def Addresses (entry total area : UInt64) (s : FrameSlot) (delta disp : UInt64) : Prop :=
  disp.toNat = area.toNat + s.offset.toNat + delta.toNat ∧
  (entry - total + disp).toNat = entry.toNat - total.toNat + disp.toNat ∧
  (entry - total + disp).toNat % spillWordBytes.toNat = 0 ∧
  (entry - total + disp).toNat + spillWordBytes.toNat ≤ entry.toNat

-- Word offsets include the second half of a two-word spill.
theorem deployed {entry total area extent : UInt64} (room : StackRoom entry total area extent)
    {slots : Array FrameSlot} {i : UInt64} {ty : Resumption.Vesper.Ty}
    (placed : Placed slots extent i.toNat ty) (delta : UInt64)
    (aligned : delta.toNat % spillWordBytes.toNat = 0)
    (word : delta.toNat + spillWordBytes.toNat ≤ (spillWidth ty).toNat) :
    ∃ s, slots[i.toNat]? = some s ∧ delta.toNat + spillWordBytes.toNat ≤ s.size.toNat ∧
      Addresses entry total area s delta (area + (s.offset + delta)) := by
  obtain ⟨s,row,width,off,last,_⟩ := placed
  obtain ⟨capacity,reserved,base,shift,start⟩ := room
  rw [← width] at word
  refine ⟨s,row,word,?_⟩
  have bytes : spillWordBytes.toNat = 8 := rfl
  rw [bytes] at aligned word off base shift start
  have bound := entry.toNat_lt
  have cap := UInt64.le_iff_toNat_le.mp capacity
  have disp : (area + (s.offset + delta)).toNat = area.toNat + s.offset.toNat + delta.toNat := by
    rw [UInt64.toNat_add, UInt64.toNat_add, Nat.mod_eq_of_lt (a := s.offset.toNat + delta.toNat) (by omega),
      Nat.mod_eq_of_lt (by omega), Nat.add_assoc]
  have addr : (entry - total + (area + (s.offset + delta))).toNat =
      entry.toNat - total.toNat + (area + (s.offset + delta)).toNat := by
    rw [UInt64.toNat_add, UInt64.toNat_sub_of_le _ _ capacity, Nat.mod_eq_of_lt (by omega)]
  exact ⟨disp,addr,by rw [bytes,addr,disp]; omega,by rw [bytes,addr,disp]; omega⟩

theorem x_address (frame : FrameLayout) (size : UInt32) (fits : size.toNat ≤ dispMax)
    {entry area : UInt64} (room : StackRoom entry size.toUInt64 area frame.size)
    {i : UInt64} {ty : Resumption.Vesper.Ty}
    (placed : Placed frame.slots frame.size i.toNat ty) (delta : UInt64)
    (aligned : delta.toNat % spillWordBytes.toNat = 0)
    (word : delta.toNat + spillWordBytes.toNat ≤ (spillWidth ty).toNat) :
    ∃ (s : FrameSlot) (disp : UInt32), frame.slots[i.toNat]? = some s ∧
      Addresses entry size.toUInt64 area s delta disp.toUInt64 ∧
      local_displacement frame ⟨addressOp,i,delta,0⟩ area = some disp ∧
      local_displacement frame ⟨loadOp,i,delta,wordBits⟩ area = some disp ∧
      ∀ src, local_displacement frame ⟨storeOp,src,i,delta⟩ area = some disp := by
  obtain ⟨s,row,inside,addr⟩ := deployed room placed delta aligned word
  refine ⟨s,_,row,?_,x_slot _ _ _ _ _ row inside⟩
  have exactDisp : (area + (s.offset + delta)).toUInt32.toUInt64 = area + (s.offset + delta) := by
    apply UInt64.toNat_inj.mp
    rw [UInt32.toNat_toUInt64,UInt64.toNat_toUInt32]
    have endPos := addr.2.2.2
    rw [addr.2.1, UInt32.toNat_toUInt64] at endPos
    unfold dispMax at fits
    exact Nat.mod_eq_of_lt (by omega)
  rw [exactDisp]
  exact addr

theorem arm_address (frame : ArmLayout) (bytes : UInt64)
    {entry area : UInt64} (room : StackRoom entry (allocation_size bytes) area frame.size)
    {i : UInt64} {ty : Resumption.Vesper.Ty}
    (placed : Placed frame.slots frame.size i.toNat ty) (delta : UInt64)
    (aligned : delta.toNat % spillWordBytes.toNat = 0)
    (word : delta.toNat + spillWordBytes.toNat ≤ (spillWidth ty).toNat) :
    ∃ (s : FrameSlot) (disp : UInt64), frame.slots[i.toNat]? = some s ∧
      Addresses entry (allocation_size bytes) area s delta disp ∧
      arm_local frame ⟨addressOp,i,delta,0⟩ area = disp ∧
      arm_local frame ⟨loadOp,i,delta,wordBits⟩ area = disp ∧
      ∀ src, arm_local frame ⟨storeOp,src,i,delta⟩ area = disp := by
  obtain ⟨s,row,inside,addr⟩ := deployed room placed delta aligned word
  exact ⟨s,_,row,addr,arm_slot _ _ _ _ _ row inside⟩

end NativeFrames.Vesper
