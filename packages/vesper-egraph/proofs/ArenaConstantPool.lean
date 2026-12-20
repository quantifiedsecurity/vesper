namespace Resumption.Vesper.Temporaries
open Transfer

def poolByte (xs : Array UInt8) (i : UInt64) := «Option::unwrap_or» xs[i.toNat]? 0

def compareBytes (f : Func) (span : Bytes) (data : Array UInt8) (i : UInt64) : Nat → Bool
  | 0 => true
  | n+1 => if poolByte f.bytes (w span.b0+i) != poolByte data i then false
           else compareBytes f span data (i+1) n

def sameBytes (f : Func) (span : Bytes) (data : Array UInt8) :=
  if w span.bn != data.size.toUInt64 then false
  else compareBytes f span data 0 data.size.toUInt64.toNat

abbrev poolExitDepth : Nat := 2
abbrev poolCompareDepth : Nat := 5
abbrev poolEntryDepth : Nat := 4

theorem pool_index (i stop : UInt64) (n : Nat) (left : stop.toNat - i.toNat = n+1) :
    i < stop ∧ stop.toNat - (i+1).toNat = n := by
  have inc : (i+1).toNat = i.toNat + 1 := by
    rw [UInt64.toNat_add,UInt64.toNat_one,Nat.mod_eq_of_lt (by have := stop.toNat_lt; omega)]
  rw [UInt64.lt_iff_toNat_lt,inc]
  omega

theorem compare_bytes (f : Func) (span : Bytes) (data : Array UInt8) (i stop : UInt64)
    (n : Nat) (left : stop.toNat - i.toNat = n) :
    ∃ q, ∀ k ≥ q, «$block_Func::same_bytes_5$fuel» (m := Option)
      k i stop span data f = some (compareBytes f span data i n) := by
  induction n generalizing i with
  | zero =>
    have done : ¬i < stop := by rw [UInt64.lt_iff_toNat_lt]; omega
    refine ⟨poolExitDepth,?_⟩
    intro k hk
    obtain ⟨m,rfl⟩ := Nat.exists_eq_add_of_le' hk
    simp only [«$block_Func::same_bytes_5$fuel»,decide_eq_false done,Bool.false_eq_true,ite_false]
    rfl
  | succ n ih =>
    obtain ⟨more,step⟩ := pool_index i stop n left
    obtain ⟨q,run⟩ := ih (i+1) step
    refine ⟨q+poolCompareDepth,?_⟩
    intro k hk
    obtain ⟨m,rfl⟩ := Nat.exists_eq_add_of_le' (show poolCompareDepth ≤ k by omega)
    cases test : poolByte f.bytes (w span.b0+i) != poolByte data i <;>
      unfold poolByte at test <;>
      simp only [compareBytes,poolByte,«$block_Func::same_bytes_5$fuel»,«$block_Func::same_bytes_6$fuel»,
        «$block_Func::same_bytes_9$fuel»,«$block_Func::same_bytes_10$fuel»,«$block_Func::same_bytes_12$fuel»,
        decide_eq_true more,test,Bool.false_eq_true,ite_false,ite_true]
    · exact run m (by omega)
    · rfl

theorem same_bytes (f : Func) (span : Bytes) (data : Array UInt8) :
    ∃ q, ∀ k ≥ q, «Func::same_bytes$fuel» (m := Option) k f span data = some (sameBytes f span data) := by
  obtain ⟨q,run⟩ := compare_bytes f span data 0 data.size.toUInt64 _ rfl
  refine ⟨q+poolEntryDepth,?_⟩
  intro k hk
  obtain ⟨m,rfl⟩ := Nat.exists_eq_add_of_le' (show poolEntryDepth ≤ k by omega)
  cases test : w span.bn != data.size.toUInt64 <;>
    simp only [sameBytes,«Func::same_bytes$fuel»,«$block_Func::same_bytes_0$fuel»,
      «$block_Func::same_bytes_2$fuel»,«$block_Func::same_bytes_3$fuel»,test,Bool.false_eq_true,ite_false,ite_true]
  · exact run m (by omega)
  · rfl

def appendBytes (xs data : Array UInt8) (i : UInt64) : Nat → Array UInt8
  | 0 => xs
  | n+1 => appendBytes (xs.push (poolByte data i)) data (i+1) n

abbrev poolPushDepth : Nat := 3
abbrev poolPushEntry : Nat := 2

theorem append_bytes (f : Func) (data : Array UInt8) (b : UInt32) (i stop : UInt64)
    (n : Nat) (left : stop.toNat - i.toNat = n) :
    ∃ q, ∀ k ≥ q, «$block_Func::push_bytes_1$fuel» (m := Option) k i stop b data f =
      some (⟨b,n32 data.size.toUInt64⟩,{f with bytes := appendBytes f.bytes data i n}) := by
  induction n generalizing i f with
  | zero =>
    have done : ¬i < stop := by rw [UInt64.lt_iff_toNat_lt]; omega
    refine ⟨poolExitDepth,?_⟩
    intro k hk
    obtain ⟨m,rfl⟩ := Nat.exists_eq_add_of_le' hk
    simp only [«$block_Func::push_bytes_1$fuel»,decide_eq_false done,Bool.false_eq_true,ite_false]
    rfl
  | succ n ih =>
    obtain ⟨more,step⟩ := pool_index i stop n left
    obtain ⟨q,run⟩ := ih {f with bytes := f.bytes.push (poolByte data i)} (i+1) step
    refine ⟨q+poolPushDepth,?_⟩
    intro k hk
    obtain ⟨m,rfl⟩ := Nat.exists_eq_add_of_le' (show poolPushDepth ≤ k by omega)
    simp only [«$block_Func::push_bytes_1$fuel»,«$block_Func::push_bytes_2$fuel»,
      «$block_Func::push_bytes_4$fuel»,decide_eq_true more,ite_true]
    exact run m (by omega)

def poolAppend (f : Func) (data : Array UInt8) : Bytes × Func :=
  (⟨n32 f.bytes.size.toUInt64,n32 data.size.toUInt64⟩,
    {f with bytes := appendBytes f.bytes data 0 data.size.toUInt64.toNat})

theorem pool_append (f : Func) (data : Array UInt8) :
    ∃ q, ∀ k ≥ q, «Func::push_bytes$fuel» (m := Option) k f data = some (poolAppend f data) := by
  obtain ⟨q,run⟩ := append_bytes f data (n32 f.bytes.size.toUInt64) 0 data.size.toUInt64 _ rfl
  refine ⟨q+poolPushEntry,?_⟩
  intro k hk
  obtain ⟨m,rfl⟩ := Nat.exists_eq_add_of_le' (show poolPushEntry ≤ k by omega)
  exact run m (by omega)

def appendConstant (f : Func) (data : Array UInt8) :=
  let pair := poolAppend f data
  (n32 f.constants.size.toUInt64,{pair.2 with constants := f.constants.push pair.1})

def poolSpan (f : Func) (i : UInt64) : Bytes := «Option::unwrap_or» f.constants[i.toNat]? ⟨0,0⟩

def scanPool (f : Func) (data : Array UInt8) (i : UInt64) : Nat → UInt32 × Func
  | 0 => appendConstant f data
  | n+1 => if sameBytes f (poolSpan f i) data then (n32 i,f) else scanPool f data (i+1) n

def insertConstant (f : Func) (data : Array UInt8) :=
  scanPool f data 0 f.constants.size.toUInt64.toNat

abbrev poolSearchDepth : Nat := 5
abbrev poolMatchDepth : Nat := 3

theorem scan_pool (f : Func) (data : Array UInt8) (i stop : UInt64)
    (n : Nat) (left : stop.toNat - i.toNat = n) :
    ∃ q, ∀ k ≥ q, «$block_Func::insert_constant_1$fuel» (m := Option)
      k i stop data f = some (scanPool f data i n) := by
  induction n generalizing i with
  | zero =>
    have done : ¬i < stop := by rw [UInt64.lt_iff_toNat_lt]; omega
    obtain ⟨q,run⟩ := pool_append f data
    refine ⟨q+poolExitDepth,?_⟩
    intro k hk
    obtain ⟨m,rfl⟩ := Nat.exists_eq_add_of_le' (show poolExitDepth ≤ k by omega)
    simp only [«$block_Func::insert_constant_1$fuel»,«$block_Func::insert_constant_3$fuel»,
      decide_eq_false done,Bool.false_eq_true,ite_false,run m (by omega)]
    rfl
  | succ n ih =>
    obtain ⟨more,step⟩ := pool_index i stop n left
    obtain ⟨q,run⟩ := ih (i+1) step
    obtain ⟨p,compare⟩ := same_bytes f (poolSpan f i) data
    refine ⟨max p q+poolSearchDepth,?_⟩
    intro k hk
    obtain ⟨m,rfl⟩ := Nat.exists_eq_add_of_le' (show poolSearchDepth ≤ k by omega)
    have test := compare (m+poolMatchDepth) (by omega)
    unfold poolSpan at test
    cases found : sameBytes f (poolSpan f i) data <;>
      unfold poolSpan at found <;>
      simp only [scanPool,poolSpan,«$block_Func::insert_constant_1$fuel»,«$block_Func::insert_constant_2$fuel»,
        «$block_Func::insert_constant_5$fuel»,«$block_Func::insert_constant_6$fuel»,
        «$block_Func::insert_constant_8$fuel»,decide_eq_true more,test,Option.bind_eq_bind,
        Option.bind_some,found,Bool.false_eq_true,ite_false,ite_true]
    · exact run m (by omega)
    · rfl

theorem insert_constant (f : Func) (data : Array UInt8) :
    ∃ q, ∀ k ≥ q, «Func::insert_constant$fuel» (m := Option) k f data = some (insertConstant f data) := by
  obtain ⟨q,run⟩ := scan_pool f data 0 f.constants.size.toUInt64 _ rfl
  refine ⟨q+poolPushEntry,?_⟩
  intro k hk
  obtain ⟨m,rfl⟩ := Nat.exists_eq_add_of_le' (show poolPushEntry ≤ k by omega)
  exact run m (by omega)

theorem append_suffix (xs data : Array UInt8) (i : UInt64) (tail : _root_.List UInt8)
    (len : i.toNat + tail.length = data.size.toUInt64.toNat)
    (contents : ∀ j (h : j < tail.length), data[i.toNat+j]? = some tail[j]) :
    appendBytes xs data i tail.length = xs ++ tail.toArray := by
  induction tail generalizing i xs with
  | nil => simp [appendBytes]
  | cons a tail ih =>
    rw [List.length_cons] at len
    have plus : (i+1).toNat = i.toNat+1 := by
      rw [UInt64.toNat_add,UInt64.toNat_one,Nat.mod_eq_of_lt (by have := data.size.toUInt64.toNat_lt; omega)]
    have head : data[i.toNat]? = some a := contents 0 (by simp)
    have read : poolByte data i = a := by rw [poolByte,head]; rfl
    rw [List.length_cons,appendBytes,read,List.toArray_cons,← Array.append_assoc,Array.append_singleton]
    apply ih _ _ (by omega)
    intro j lt
    rw [plus,Nat.add_assoc,Nat.add_comm 1]
    exact contents (j+1) (by simp [lt])

theorem appended_data (f : Func) (data : Array UInt8) (small : data.size < 2^64) :
    (appendConstant f data).2.bytes = f.bytes ++ data := by
  have bound : data.size.toUInt64.toNat = data.size := Nat.mod_eq_of_lt small
  have exactBytes := append_suffix f.bytes data 0 data.toList (by simp [bound])
    (by intro j h; simp at h; simp [h])
  simp only [Array.toArray_toList,Array.length_toList] at exactBytes
  simpa only [appendConstant,poolAppend,bound] using exactBytes

theorem compared_range (f : Func) (span : Bytes) (data : Array UInt8) (i stop : UInt64)
    (n : Nat) (left : stop.toNat - i.toNat = n) :
    compareBytes f span data i n = true ↔
      ∀ j : UInt64, i.toNat ≤ j.toNat → j.toNat < stop.toNat →
        poolByte f.bytes (w span.b0+j) = poolByte data j := by
  induction n generalizing i with
  | zero =>
    simp only [compareBytes,true_iff]
    intro j low high
    omega
  | succ n ih =>
    obtain ⟨more,next⟩ := pool_index i stop n left
    rw [UInt64.lt_iff_toNat_lt] at more
    have inc : (i+1).toNat = i.toNat+1 := by
      rw [UInt64.toNat_add,UInt64.toNat_one,Nat.mod_eq_of_lt (by have := stop.toNat_lt; omega)]
    rw [compareBytes]
    split
    · rename_i ne
      exact ⟨by simp,fun all => False.elim (bne_iff_ne.mp ne (all i (by omega) more))⟩
    · rename_i eq
      rw [ih _ next]
      constructor
      · intro rest j low high
        by_cases same : j.toNat = i.toNat
        · rw [UInt64.toNat_inj.mp same]
          simpa using eq
        · exact rest j (by omega) high
      · exact fun all j low => all j (by omega)

theorem same_range (f : Func) (span : Bytes) (data : Array UInt8) :
    sameBytes f span data = true ↔
      w span.bn = data.size.toUInt64 ∧ ∀ j : UInt64, j.toNat < data.size.toUInt64.toNat →
        poolByte f.bytes (w span.b0+j) = poolByte data j := by
  unfold sameBytes
  split
  · rename_i ne
    simp [bne_iff_ne.mp ne]
  · rename_i eq
    have len : w span.bn = data.size.toUInt64 := by simpa using eq
    rw [compared_range f span data 0 data.size.toUInt64 data.size.toUInt64.toNat rfl]
    simp [len]

def poolMiss (f : Func) (data : Array UInt8) (i stop : UInt64) : Prop :=
  ∀ j : UInt64, i.toNat ≤ j.toNat → j.toNat < stop.toNat → sameBytes f (poolSpan f j) data = false

theorem first_constant (f : Func) (data : Array UInt8) (i stop : UInt64)
    (n : Nat) (left : stop.toNat - i.toNat = n) :
    (poolMiss f data i stop ∧ scanPool f data i n = appendConstant f data) ∨
    ∃ j : UInt64, i.toNat ≤ j.toNat ∧ j.toNat < stop.toNat ∧ poolMiss f data i j ∧
      sameBytes f (poolSpan f j) data = true ∧ scanPool f data i n = (n32 j,f) := by
  induction n generalizing i with
  | zero => exact .inl ⟨fun j lo hi => by omega,rfl⟩
  | succ n ih =>
    obtain ⟨more,next⟩ := pool_index i stop n left
    rw [UInt64.lt_iff_toNat_lt] at more
    rw [scanPool]
    cases test : sameBytes f (poolSpan f i) data
    · have inc : (i+1).toNat = i.toNat+1 := by
        rw [UInt64.toNat_add,UInt64.toNat_one,Nat.mod_eq_of_lt (by have := stop.toNat_lt; omega)]
      have extend (k : UInt64) (miss : poolMiss f data (i+1) k) : poolMiss f data i k := by
        intro j lo hi
        by_cases eq : j.toNat = i.toNat
        · rw [UInt64.toNat_inj.mp eq]; exact test
        · exact miss j (by omega) hi
      simp only [Bool.false_eq_true,ite_false]
      rcases ih (i+1) next with ⟨miss,added⟩ | ⟨j,lo,hi,miss,found,result⟩
      · exact .inl ⟨extend stop miss,added⟩
      · exact .inr ⟨j,by omega,hi,extend j miss,found,result⟩
    · exact .inr ⟨i,by omega,more,fun j lo hi => by omega,test,rfl⟩

end Resumption.Vesper.Temporaries
