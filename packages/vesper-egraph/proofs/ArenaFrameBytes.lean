namespace NativeFrames.Vesper
open FrameBlocks
theorem masked_rotate32 (x : UInt32) (n : Nat) (h : n < 32) :
    (x.toBitVec.rotateRight n &&& BitVec.ofNat 32 (2^(32-n)-1)) = x.toBitVec >>> n := by
  apply BitVec.eq_of_getElem_eq
  intro i hi
  have bit : (BitVec.ofNat 32 (2^(32-n)-1))[i] = decide (i < 32-n) := by
    change (BitVec.ofNat 32 _).getLsbD i = _
    rw [BitVec.getLsbD_ofNat, Nat.testBit_two_pow_sub_one]; simp [hi]
  rw [BitVec.getElem_and, bit, BitVec.getElem_rotateRight, BitVec.getElem_ushiftRight]
  have mod := Nat.mod_eq_of_lt h
  split
  · simp [show i < 32-n by omega, mod, BitVec.getElem_eq_testBit_toNat, BitVec.getLsbD]
  · have high : 32 ≤ n+i := by omega
    simp [show ¬ i < 32 - n by omega, BitVec.getLsbD]
    exact Nat.testBit_lt_two_pow (Nat.lt_of_lt_of_le x.toBitVec.isLt (Nat.pow_le_pow_right (by decide) high))

abbrev WResume := UInt64 → UInt64 → UInt32 → UInt64 → Array UInt8 → Unit × Array UInt8

def wSteps : Nat → WResume → WResume
  | 0, k => k
  | n+1, k => openW1 (wSteps n k)

abbrev instructionBytes : Nat := 4
abbrev secondByte : UInt32 := byteShift.toUInt32
abbrev thirdByte : UInt32 := halfShift.toUInt32
abbrev lastByte : UInt32 := topShift.toUInt32

def storeWord (out : Array UInt8) (i : Nat) (x : UInt32) :=
  (((out.setIfInBounds i x.toUInt8).setIfInBounds (i+1) (x >>> secondByte).toUInt8).setIfInBounds
    (i+2) (x >>> thirdByte).toUInt8).setIfInBounds (i+3) (x >>> lastByte).toUInt8

theorem patched (out : Array UInt8) (x : UInt32) (k : WResume) :
    openW (wSteps (instructionBytes+1) k) out 0 x = ((),storeWord out 0 x) := by
  have b : wrapping_shr_u32 x secondByte = x >>> secondByte := UInt32.toBitVec_inj.mp (masked_rotate32 x byteShift.toNat (by decide))
  have c : wrapping_shr_u32 x thirdByte = x >>> thirdByte := UInt32.toBitVec_inj.mp (masked_rotate32 x halfShift.toNat (by decide))
  have d : wrapping_shr_u32 x lastByte = x >>> lastByte := UInt32.toBitVec_inj.mp (masked_rotate32 x topShift.toNat (by decide))
  have byte (y : UInt32) : UInt8.ofInt y.toNat = y.toUInt8 := by
    apply UInt8.toNat_inj.mp
    simp [UInt8.ofInt]
    omega
  unfold storeWord
  rw [← b,← c,← d]
  simp [byte,openW,openW1,wSteps,Id.run,pure]
  rfl

abbrev RResume := UInt64 → UInt64 → Bool → UInt64 → UInt64 → Array UInt8 → Bool × Array UInt8

def runtimeSteps : Nat → RResume → RResume
  | 0, k => k
  | n + 1, k => openR7 openR6 (runtimeSteps n k)


def CheckedWord (out : Array UInt8) (off : UInt64) (x : UInt32) :=
  if off.toNat + instructionBytes ≤ out.size then (true, storeWord out off.toNat x)
  else (false, out)

abbrev byteMask : Nat := 255

theorem runtime_byte (word : UInt32) (n : Nat) (bound : n < 32)
    (shift : (wrapping_shr_u64 (UInt64.ofInt word.toNat) (UInt32.ofInt n)).toNat =
      word.toNat >>> n) :
    UInt8.ofInt ((wrapping_shr_u64 (UInt64.ofInt word.toNat) (UInt32.ofInt n)).toNat &&&
      byteMask : Nat) = (word >>> UInt32.ofNat n).toUInt8 := by
  rw [shift,Nat.and_two_pow_sub_one_eq_mod _ 8]
  apply UInt8.toNat_inj.mp
  have small : n < 2^32 := by omega
  simp [UInt8.ofInt,UInt32.toNat_shiftRight,Nat.mod_eq_of_lt bound,Nat.mod_eq_of_lt small]
  have trunc (x : Nat) : ((↑x : Int) % 256).toNat % 256 = x % 256 := by omega
  exact trunc _

theorem runtime_write (k : RResume) (out : Array UInt8) (off : UInt64) (word : UInt32)
    (fits : out.size < UInt64.size) :
    openR openR6 (runtimeSteps (instructionBytes+1) k) out off word = CheckedWord out off word := by
  have count : (UInt64.ofNat out.size).toNat = out.size := Nat.mod_eq_of_lt fits
  have cast : (UInt64.ofInt word.toNat).toNat = word.toNat := by
    have bound := word.toNat_lt
    simp [UInt64.ofInt]
    omega
  let wide := UInt64.ofInt word.toNat
  have b : wrapping_shr_u64 wide secondByte = wide >>> byteShift := UInt64.toBitVec_inj.mp (masked_rotate wide byteShift.toNat (by decide))
  have c : wrapping_shr_u64 wide thirdByte = wide >>> halfShift := UInt64.toBitVec_inj.mp (masked_rotate wide halfShift.toNat (by decide))
  have d : wrapping_shr_u64 wide lastByte = wide >>> topShift := UInt64.toBitVec_inj.mp (masked_rotate wide topShift.toNat (by decide))
  have lo := runtime_byte word 0 (by decide) cast
  have next := runtime_byte word byteShift.toNat (by decide) (by
    change (wrapping_shr_u64 wide secondByte).toNat = _
    rw [b,UInt64.toNat_shiftRight]; unfold wide; rw [cast]; rfl)
  have high := runtime_byte word halfShift.toNat (by decide) (by
    change (wrapping_shr_u64 wide thirdByte).toNat = _
    rw [c,UInt64.toNat_shiftRight]; unfold wide; rw [cast]; rfl)
  have top := runtime_byte word topShift.toNat (by decide) (by
    change (wrapping_shr_u64 wide lastByte).toNat = _
    rw [d,UInt64.toNat_shiftRight]; unfold wide; rw [cast]; rfl)
  simp [byteMask,byteShift,halfShift,topShift] at lo next high top
  by_cases room : off ≤ UInt64.ofNat out.size
  · have sub := UInt64.toNat_sub_of_le _ _ room
    rw [count] at sub
    have iff : (4 : UInt64) ≤ UInt64.ofNat out.size - off ↔ off.toNat + instructionBytes ≤ out.size := by
      rw [UInt64.le_iff_toNat_le,sub]
      simp [instructionBytes]; omega
    simp [openR,openR6,runtimeSteps,openR7,Id.run,pure,room,iff,CheckedWord,lo,next,high,top]
    split
    · rename_i inside
      unfold instructionBytes at inside
      unfold UInt64.size at fits
      simp [storeWord,Nat.mod_eq_of_lt (show off.toNat + 1 < 2^64 by omega),
        Nat.mod_eq_of_lt (show off.toNat + 2 < 2^64 by omega),
        Nat.mod_eq_of_lt (show off.toNat + 3 < 2^64 by omega)]
      exact inside
    · rename_i short; simp [short]
  · have short : ¬off.toNat + instructionBytes ≤ out.size := by
      rw [UInt64.le_iff_toNat_le,count] at room; omega
    simp [openR,openR6,Id.run,pure,room,CheckedWord,short]

def bytesOfWord (x : UInt32) : Array UInt8 :=
  #[x.toUInt8, (x >>> secondByte).toUInt8, (x >>> thirdByte).toUInt8, (x >>> lastByte).toUInt8]

theorem store_append (out : Array UInt8) (x : UInt32) :
    storeWord (out ++ Array.replicate instructionBytes 0) out.size x =
      out ++ bytesOfWord x := by
  simp [storeWord,bytesOfWord,instructionBytes]
  rfl

theorem store_head (head rest : Array UInt8) (size : head.size = instructionBytes) (x : UInt32) :
    storeWord (head ++ rest) 0 x = bytesOfWord x ++ rest := by
  simp [storeWord,Array.setIfInBounds_append_left,size,instructionBytes]
  congr 1
  apply Array.ext_getElem?
  intro i
  by_cases inside : i < instructionBytes
  · unfold instructionBytes at inside
    have cases : i = 0 ∨ i = 1 ∨ i = 2 ∨ i = 3 := by omega
    rcases cases with eq|eq|eq|eq <;> subst i <;>
      simp [bytesOfWord,size,instructionBytes]
  · rw [Array.getElem?_eq_none (by simp [size]; omega),Array.getElem?_eq_none (by
      simp [bytesOfWord]; unfold instructionBytes at inside; omega)]

theorem checked_write (out : Array UInt8) (off : UInt64) (x : UInt32) :
    checked_word out off x = CheckedWord out off x := by
  simp [checked_word, CheckedWord, Id.run,pure,instructionBytes,storeWord]
  split <;> simp_all
  rfl

theorem structured_write (out : Array UInt8) (off : UInt64) (x : UInt32) :
    structured_word out off x = (((checked_word out off x).1, (checked_word out off x).2.back?),
      (checked_word out off x).2) := by
  rfl

theorem emit_word (out : Array UInt8) (x : UInt32) (room : out.size + instructionBytes < UInt64.size) :
    push32 out x = ((),out ++ bytesOfWord x) := by
  have bound : out.size < UInt64.size := by omega
  have count : (UInt64.ofNat out.size).toNat = out.size := Nat.mod_eq_of_lt bound
  have grown : grow out (UInt64.ofNat instructionBytes) = (UInt64.ofNat out.size,out ++ Array.replicate instructionBytes 0) := by
    unfold instructionBytes UInt64.size at room
    simp [grow,Id.run,pure,count,Nat.mod_eq_of_lt room,instructionBytes]
  have eq : push32 out x = ((),(checked_word (out ++ Array.replicate instructionBytes 0)
      (UInt64.ofNat out.size) x).2) := by
    unfold instructionBytes at grown ⊢
    simp at grown
    simp [push32,grown,checked_word,Id.run,pure]
  rw [eq, checked_write]
  simp [CheckedWord,count,store_append]

theorem write_agreement (k : RResume) (out : Array UInt8) (off : UInt64) (x : UInt32)
    (fits : out.size < UInt64.size) :
    let result := openR openR6 (runtimeSteps (instructionBytes+1) k) out off x
    checked_word out off x = result ∧
      structured_word out off x = ((result.1,result.2.back?),result.2) := by
  rw [runtime_write _ _ _ _ fits,structured_write,checked_write]
  exact ⟨rfl,rfl⟩

theorem prologue (out : Array UInt8) (bytes : UInt64)
    (room : out.size + instructionBytes < UInt64.size) (fits : bytes ≤ armLimit) :
    ∃ field : UInt64, field ≤ armMax ∧ ∃ scaled : Bool,
      (allocation_size bytes).toNat = field.toNat * (if scaled then armPage.toNat else 1) ∧
      push32 out (arm_adjust bytes) = ((),out ++
        bytesOfWord (armSubSp ||| (if scaled then scaledBit else 0) ||| (field.toUInt32 <<< fieldShift))) := by
  obtain ⟨field,small,scaled,size,encoding⟩ := (arm_sub bytes fits).2
  exact ⟨field,small,scaled,size,by rw [emit_word out _ room,encoding]⟩

theorem prologue_patch {bytes : UInt64} {slots : Array UInt64}
    (small : bytes ≤ armLimit) (trace : SpillTrace bytes slots)
    (k : WResume) (head rest : Array UInt8) (length : head.size = instructionBytes) :
    let total := arm_spills bytes (UInt64.ofNat slots.size)
    let sub := stack_adjust subOpcode («Option::unwrap_or» (arithmetic_immediate total) 0)
    ∃ field : UInt64, field ≤ armMax ∧ ∃ scaled : Bool,
      total.toNat = field.toNat * (if scaled then armPage.toNat else 1) ∧
      openW (wSteps (instructionBytes+1) k) (head ++ rest) 0 sub = ((),
        bytesOfWord (armSubSp ||| (if scaled then scaledBit else 0) ||| (field.toUInt32 <<< fieldShift)) ++ rest) := by
  obtain ⟨field,fit,scaled,size,encoding⟩ := spill_adjust small trace
  intro total sub
  refine ⟨field,fit,scaled,size,?_⟩
  unfold sub total
  rw [patched,store_head head rest length,encoding]

end NativeFrames.Vesper
