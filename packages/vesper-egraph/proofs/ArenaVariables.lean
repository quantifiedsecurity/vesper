namespace Resumption.Vesper.Temporaries
open ResumeEquations Transfer

-- Each variable and block contributes a full 32-bit lane.
abbrev vacant : UInt64 := 18446744073709551615

theorem key_value (v b : UInt32) : (key v b).toNat = 2^32 * v.toNat + b.toNat := by
  change ((w v * 4294967296) ||| w b).toNat = _
  rw [UInt64.toNat_or,UInt64.toNat_mul,widen,widen,show (4294967296 : UInt64).toNat = 2^32 from rfl,
    Nat.mul_comm,Nat.mod_eq_of_lt (by have := v.toNat_lt; omega),← Nat.two_pow_add_eq_or_of_lt b.toNat_lt]

theorem key_identity (v b x y : UInt32) : key v b = key x y ↔ v = x ∧ b = y := by
  constructor
  · intro h
    have eq := congrArg UInt64.toNat h
    rw [key_value,key_value] at eq
    have := b.toNat_lt
    have := y.toNat_lt
    exact ⟨UInt32.toNat_inj.mp (by omega),UInt32.toNat_inj.mp (by omega)⟩
  · rintro ⟨rfl,rfl⟩
    rfl

theorem sentinel (v b : UInt32) : key v b = vacant ↔ v = invalid ∧ b = invalid := by
  rw [show vacant = key invalid invalid from rfl,key_identity]

abbrev ReadLoop := UInt64 → UInt64 → UInt64 → UInt64 → UInt64 → Ssa → UInt32

def readAt (seed : ReadLoop) : Nat → ReadLoop
  | 0 => seed
  | n+1 => openG1 (readAt seed n)

def slotKey (s : Ssa) (atSlot : UInt64) :=
  «Option::unwrap_or» s.keys[atSlot.toNat]? vacant

def slotValue (s : Ssa) (atSlot : UInt64) :=
  «Option::unwrap_or» s.defs[atSlot.toNat]? invalid

def advance (atSlot size : UInt64) := (atSlot + 1) &&& (size - 1)

def seek (s : Ssa) (k size : UInt64) (atSlot : UInt64) : Nat → Option UInt64
  | 0 => none
  | n+1 =>
    if slotKey s atSlot == vacant then some atSlot
    else if slotKey s atSlot == k then some atSlot
    else seek s k size (advance atSlot size) n

def resolve (s : Ssa) (k : UInt64) : Option UInt64 → UInt32
  | none => invalid
  | some p => if slotKey s p == vacant then invalid else if slotKey s p == k then slotValue s p else invalid

def capacity (s : Ssa) := s.keys.size.toUInt64

def find (s : Ssa) (k : UInt64) :=
  seek s k (capacity s) (slot_of k (capacity s)) (capacity s).toNat

theorem no_more (seed : ReadLoop) (i size p k : UInt64) (s : Ssa) (stop : ¬i < size) (n : Nat) :
    openG1 seed i size p k size s = invalid ∧
      «$block_Ssa::get_def_1$fuel» (m := Option) (n+2) i size p k size s = some invalid := by
  simp only [openG1,«$block_Ssa::get_def_1$fuel»,«$block_Ssa::get_def_3$fuel»,decide_eq_false stop]
  exact ⟨rfl,rfl⟩

theorem free_slot (seed : ReadLoop) (i size p k : UInt64) (s : Ssa) (more : i < size)
    (empty : (slotKey s p == vacant) = true) (n : Nat) :
    openG1 seed i size p k size s = invalid ∧
      «$block_Ssa::get_def_1$fuel» (m := Option) (n+3) i size p k size s = some invalid := by
  unfold slotKey vacant at empty
  simp only [openG1,«$block_Ssa::get_def_1$fuel»,«$block_Ssa::get_def_2$fuel»,
    «$block_Ssa::get_def_4$fuel»,decide_eq_true more,empty]
  exact ⟨rfl,rfl⟩

theorem match_slot (seed : ReadLoop) (i size p k : UInt64) (s : Ssa) (more : i < size)
    (live : (slotKey s p == vacant) = false) (hit : (slotKey s p == k) = true) (n : Nat) :
    openG1 seed i size p k size s = slotValue s p ∧
      «$block_Ssa::get_def_1$fuel» (m := Option) (n+5) i size p k size s = some (slotValue s p) := by
  unfold slotKey vacant at live
  unfold slotKey vacant at hit
  simp only [openG1,«$block_Ssa::get_def_1$fuel»,«$block_Ssa::get_def_2$fuel»,
    «$block_Ssa::get_def_5$fuel»,«$block_Ssa::get_def_6$fuel»,«$block_Ssa::get_def_8$fuel»,
    decide_eq_true more,live,hit]
  exact ⟨rfl,rfl⟩

theorem probe_next (seed : ReadLoop) (i size p k : UInt64) (s : Ssa) (more : i < size)
    (live : (slotKey s p == vacant) = false) (miss : (slotKey s p == k) = false) (n : Nat) :
    openG1 seed i size p k size s = seed (i+1) size (advance p size) k size s ∧
      «$block_Ssa::get_def_1$fuel» (m := Option) (n+7) i size p k size s =
        «$block_Ssa::get_def_1$fuel» n (i+1) size (advance p size) k size s := by
  unfold slotKey vacant at live miss
  simp only [openG1,«$block_Ssa::get_def_1$fuel»,«$block_Ssa::get_def_2$fuel»,
    «$block_Ssa::get_def_5$fuel»,«$block_Ssa::get_def_6$fuel»,«$block_Ssa::get_def_9$fuel»,
    «$block_Ssa::get_def_10$fuel»,«$block_Ssa::get_def_12$fuel»,decide_eq_true more,live,miss]
  exact ⟨rfl,rfl⟩

theorem bounded_lookup (seed : ReadLoop) (s : Ssa) (size k : UInt64) (steps : Nat)
    (i p : UInt64) (remaining : size.toNat - i.toNat = steps) :
    Stable (fun n => readAt seed n i size p k size s)
      (fun n => «$block_Ssa::get_def_1$fuel» n i size p k size s)
      (resolve s k (seek s k size p steps)) := by
  induction steps generalizing i p with
  | zero =>
    have stop : ¬i < size := by rw [UInt64.lt_iff_toNat_lt]; omega
    refine ⟨2,?_⟩
    intro n h
    obtain ⟨m,rfl⟩ : ∃ m, n = m+2 := ⟨n-2,by omega⟩
    exact no_more (readAt seed (m+1)) i size p k s stop m
  | succ n ih =>
    have more : i < size := by rw [UInt64.lt_iff_toNat_lt]; omega
    cases empty : slotKey s p == vacant
    · cases hit : slotKey s p == k
      · have decrement : size.toNat - (i+1).toNat = n := by
          rw [UInt64.toNat_add,show (1 : UInt64).toNat = 1 from rfl,Nat.mod_eq_of_lt (by
            have := size.toNat_lt
            omega)]
          omega
        obtain ⟨q,run⟩ := ih (i+1) (advance p size) decrement
        refine ⟨q+7,?_⟩
        intro u h
        obtain ⟨m,rfl⟩ : ∃ m, u = m+7 := ⟨u-7,by omega⟩
        obtain ⟨step,proof⟩ := probe_next (readAt seed (m+6)) i size p k s more empty hit m
        simp only [seek,empty,hit,Bool.false_eq_true,ite_false]
        exact ⟨step.trans (run (m+6) (by omega)).1,proof.trans (run m (by omega)).2⟩
      · refine ⟨5,?_⟩
        intro u h
        obtain ⟨m,rfl⟩ : ∃ m, u = m+5 := ⟨u-5,by omega⟩
        simp only [seek,resolve,empty,hit,Bool.false_eq_true,ite_false,ite_true]
        exact match_slot (readAt seed (m+4)) i size p k s more empty hit m
    · refine ⟨3,?_⟩
      intro u h
      obtain ⟨m,rfl⟩ : ∃ m, u = m+3 := ⟨u-3,by omega⟩
      simp only [seek,resolve,empty,ite_true]
      exact free_slot (readAt seed (m+2)) i size p k s more empty m

theorem lookup_exact (seed : ReadLoop) (s : Ssa) (v block : UInt32) :
    Stable (fun n => openG (readAt seed n) s v block)
      (fun n => «Ssa::get_def$fuel» n s v block)
      (resolve s (key v block) (find s (key v block))) := by
  obtain ⟨q,run⟩ := bounded_lookup seed s (capacity s) (key v block) (capacity s).toNat
    0 (slot_of (key v block) (capacity s)) (by simp)
  refine ⟨q+2,?_⟩
  intro u h
  obtain ⟨m,rfl⟩ : ∃ m, u = m+2 := ⟨u-2,by omega⟩
  exact ⟨(run (m+2) (by omega)).1,(run m (by omega)).2⟩

abbrev EditLoop := UInt64 → UInt64 → UInt64 → Ssa → UInt32 → Unit × Ssa

def editAt (seed : EditLoop) : Nat → EditLoop
  | 0 => seed
  | n+1 => openU4 (editAt seed n)

def install (s : Ssa) (k p : UInt64) (value : UInt32) :=
  let values := s.defs.setIfInBounds p.toNat value
  if slotKey s p == k then { s with defs := values }
  else { s with keys := s.keys.setIfInBounds p.toNat k, defs := values, used := s.used+1 }

theorem edit_existing (seed : EditLoop) (s : Ssa) (k size p : UInt64) (value : UInt32)
    (hit : (slotKey s p == k) = true) (n : Nat) :
    openU4 seed k size p s value = ((),install s k p value) ∧
      «$block_Ssa::def_var_4$fuel» (m := Option) (n+2) k size p s value = some ((),install s k p value) := by
  simp only [install,hit,ite_true]
  unfold slotKey vacant at hit
  simp only [openU4,«$block_Ssa::def_var_4$fuel»,«$block_Ssa::def_var_6$fuel»,hit]
  exact ⟨rfl,rfl⟩

theorem edit_new (seed : EditLoop) (s : Ssa) (k size p : UInt64) (value : UInt32)
    (empty : (slotKey s p == vacant) = true) (miss : (slotKey s p == k) = false) (n : Nat) :
    openU4 seed k size p s value = ((),install s k p value) ∧
      «$block_Ssa::def_var_4$fuel» (m := Option) (n+4) k size p s value = some ((),install s k p value) := by
  simp only [install,miss,Bool.false_eq_true,ite_false]
  unfold slotKey vacant at empty miss
  simp only [openU4,«$block_Ssa::def_var_4$fuel»,«$block_Ssa::def_var_7$fuel»,
    «$block_Ssa::def_var_8$fuel»,«$block_Ssa::def_var_10$fuel»,miss,empty]
  exact ⟨rfl,rfl⟩

theorem edit_next (seed : EditLoop) (s : Ssa) (k size p : UInt64) (value : UInt32)
    (live : (slotKey s p == vacant) = false) (miss : (slotKey s p == k) = false) (n : Nat) :
    openU4 seed k size p s value = seed k size (advance p size) s value ∧
      «$block_Ssa::def_var_4$fuel» (m := Option) (n+5) k size p s value =
        «$block_Ssa::def_var_4$fuel» n k size (advance p size) s value := by
  unfold slotKey vacant at live miss
  simp only [openU4,«$block_Ssa::def_var_4$fuel»,«$block_Ssa::def_var_7$fuel»,
    «$block_Ssa::def_var_8$fuel»,«$block_Ssa::def_var_11$fuel»,«$block_Ssa::def_var_12$fuel»,miss,live]
  exact ⟨rfl,rfl⟩

theorem edit_exact (seed : EditLoop) (s : Ssa) (k size target : UInt64) (value : UInt32)
    (n : Nat) (p : UInt64) (slot : seek s k size p n = some target) :
    Stable (fun i => editAt seed i k size p s value)
      (fun i => «$block_Ssa::def_var_4$fuel» i k size p s value) ((),install s k target value) := by
  induction n generalizing p with
  | zero => simp [seek] at slot
  | succ n ih =>
    cases hit : slotKey s p == k
    · cases empty : slotKey s p == vacant
      · simp only [seek,empty,hit,Bool.false_eq_true,ite_false] at slot
        obtain ⟨q,run⟩ := ih _ slot
        refine ⟨q+5,?_⟩
        intro i h
        obtain ⟨m,rfl⟩ : ∃ m, i = m+5 := ⟨i-5,by omega⟩
        obtain ⟨step,proof⟩ := edit_next (editAt seed (m+4)) s k size p value empty hit m
        exact ⟨step.trans (run (m+4) (by omega)).1,proof.trans (run m (by omega)).2⟩
      · simp only [seek,empty,ite_true,Option.some.injEq] at slot
        subst target
        refine ⟨4,?_⟩
        intro i h
        obtain ⟨m,rfl⟩ : ∃ m, i = m+4 := ⟨i-4,by omega⟩
        exact edit_new (editAt seed (m+3)) s k size p value empty hit m
    · simp only [seek,hit,ite_true,ite_self,Option.some.injEq] at slot
      subst target
      refine ⟨2,?_⟩
      intro i h
      obtain ⟨m,rfl⟩ : ∃ m, i = m+2 := ⟨i-2,by omega⟩
      exact edit_existing (editAt seed (m+1)) s k size p value hit m

structure ProbeTable (s : Ssa) : Prop where
  aligned : s.defs.size = s.keys.size
  power : ∃ bits, bits ≤ 63 ∧ s.keys.size = 2^bits
  spare : ∃ i : Nat, s.keys[i]? = some vacant

theorem table_capacity {s : Ssa} (ok : ProbeTable s) :
    (capacity s).toNat = s.keys.size ∧ 0 < s.keys.size ∧ s.keys.size ≤ 2^63 := by
  obtain ⟨bits,small,size⟩ := ok.power
  have bound : s.keys.size ≤ 2^63 := by rw [size]; exact Nat.pow_le_pow_right (by decide) small
  refine ⟨?_,by rw [size]; exact Nat.two_pow_pos _,bound⟩
  change s.keys.size % 2^64 = _
  exact Nat.mod_eq_of_lt (by omega)

theorem table_mask {s : Ssa} (ok : ProbeTable s) (i : UInt64) :
    (i &&& (capacity s - 1)).toNat = i.toNat % s.keys.size := by
  obtain ⟨bits,_,size⟩ := ok.power
  obtain ⟨cap,pos,bound⟩ := table_capacity ok
  have value : (capacity s - 1).toNat = s.keys.size - 1 := by
    rw [UInt64.toNat_sub,cap,show (1 : UInt64).toNat = 1 from rfl]
    omega
  rw [UInt64.toNat_and,value,size,Nat.and_two_pow_sub_one_eq_mod]

theorem advance_slot {s : Ssa} (ok : ProbeTable s) (p : UInt64) (valid : p.toNat < s.keys.size) :
    (advance p (capacity s)).toNat = (p.toNat + 1) % s.keys.size := by
  have top := (table_capacity ok).2.2
  rw [advance,table_mask ok,UInt64.toNat_add,show (1 : UInt64).toNat = 1 from rfl,
    Nat.mod_eq_of_lt (show p.toNat+1 < 2^64 by omega)]

theorem seek_total {s : Ssa} (ok : ProbeTable s) (k : UInt64)
    (n : Nat) (p : UInt64) (valid : p.toNat < s.keys.size)
    (j : Nat) (less : j < n) (empty : s.keys[(p.toNat+j) % s.keys.size]? = some vacant) :
    ∃ slot, seek s k (capacity s) p n = some slot ∧ slot.toNat < s.keys.size := by
  induction n generalizing j p with
  | zero => omega
  | succ n ih =>
    cases free : slotKey s p == vacant
    · cases hit : slotKey s p == k
      · cases j with
        | zero =>
          rw [Nat.add_zero,Nat.mod_eq_of_lt valid] at empty
          have same : slotKey s p = vacant := by rw [slotKey,empty]; rfl
          rw [same,beq_self_eq_true] at free
          contradiction
        | succ j =>
          have lt : (advance p (capacity s)).toNat < s.keys.size := by
            rw [advance_slot ok p valid]
            exact Nat.mod_lt _ (by omega)
          rw [seek,free,hit]
          apply ih _ lt j (by omega)
          rw [advance_slot ok p valid,Nat.mod_add_mod,
            show p.toNat + 1 + j = p.toNat + (j+1) by omega]
          exact empty
      · exact ⟨p,by simp only [seek,free,hit,ite_true,ite_self],valid⟩
    · exact ⟨p,by simp only [seek,free,ite_true],valid⟩

abbrev hashMultiplier : UInt64 := 11400714819323198485
abbrev hashShift : UInt32 := 32

theorem find_total {s : Ssa} (ok : ProbeTable s) (k : UInt64) :
    ∃ slot, find s k = some slot ∧ slot.toNat < s.keys.size := by
  obtain ⟨i,empty⟩ := ok.spare
  have inside := (Array.getElem?_eq_some_iff.mp empty).1
  let p := slot_of k (capacity s)
  have start : p.toNat < s.keys.size := by
    change ((wrapping_shr_u64 (k * hashMultiplier) hashShift) &&& (capacity s - 1)).toNat < _
    rw [table_mask ok]
    exact Nat.mod_lt _ (by omega)
  unfold find
  rw [(table_capacity ok).1]
  by_cases prior : i < p.toNat
  · apply seek_total ok k _ p start (s.keys.size + i - p.toNat) (by omega)
    rw [show p.toNat + (s.keys.size + i - p.toNat) = s.keys.size + i by omega,
      Nat.add_mod_left,Nat.mod_eq_of_lt inside]
    exact empty
  · apply seek_total ok k _ p start (i - p.toNat) (by omega)
    rw [show p.toNat + (i-p.toNat) = i by omega,Nat.mod_eq_of_lt inside]
    exact empty

theorem seek_target {s : Ssa} {k size slot : UInt64} {n : Nat} {p : UInt64}
    (found : seek s k size p n = some slot) :
    slotKey s slot = vacant ∨ slotKey s slot = k := by
  induction n generalizing p with
  | zero => simp [seek] at found
  | succ n ih =>
    rw [seek] at found
    split at found
    · obtain rfl := Option.some.inj found
      exact Or.inl (by simpa using ‹(slotKey s p == vacant) = true›)
    · split at found
      · obtain rfl := Option.some.inj found
        exact Or.inr (by simpa using ‹(slotKey s p == k) = true›)
      · exact ih found

theorem install_capacity (s : Ssa) (k p : UInt64) (v : UInt32) :
    capacity (install s k p v) = capacity s := by
  unfold install
  split <;> simp only [capacity,Array.size_setIfInBounds]

theorem install_at {s : Ssa} (ok : ProbeTable s) (k p : UInt64) (v : UInt32)
    (inside : p.toNat < s.keys.size) :
    slotKey (install s k p v) p = k ∧ slotValue (install s k p v) p = v := by
  have live : p.toNat < s.defs.size := by rw [ok.aligned]; exact inside
  cases hit : slotKey s p == k
  · simp only [install,hit,Bool.false_eq_true,ite_false]
    simp only [slotKey,slotValue,Array.setIfInBounds,
      inside,live,dite_true,Array.getElem?_set_self]
    exact ⟨rfl,rfl⟩
  · simp only [install,hit,ite_true]
    refine ⟨beq_iff_eq.mp hit,?_⟩
    simp only [slotValue,Array.setIfInBounds,live,dite_true,Array.getElem?_set_self]
    rfl

theorem install_other {s : Ssa} {k p slot : UInt64} {v : UInt32} (other : p ≠ slot) :
    slotKey (install s k slot v) p = slotKey s p ∧ slotValue (install s k slot v) p = slotValue s p := by
  have diff : slot.toNat ≠ p.toNat := fun h => other (UInt64.toNat_inj.mp h.symm)
  unfold install
  split <;> simp only [slotKey,slotValue,Array.getElem?_setIfInBounds,diff,ite_false,and_true]

theorem installed {s : Ssa} (ok : ProbeTable s) (k target : UInt64) (v : UInt32)
    (distinct : k ≠ vacant) (inside : target.toNat < s.keys.size)
    (found : find s k = some target) :
    resolve (install s k target v) k (find (install s k target v) k) = v := by
  let t := install s k target v
  obtain ⟨atKey,atValue⟩ := install_at ok k target v inside
  have keep (n : Nat) (p : UInt64) (slot : seek s k (capacity s) p n = some target) :
      seek t k (capacity s) p n = some target := by
    induction n generalizing p with
    | zero => simp [seek] at slot
    | succ n ih =>
      by_cases same : p = target
      · subst p
        simp only [t,seek,atKey,beq_self_eq_true,ite_true,ite_self]
      · have prior : slotKey t p = slotKey s p := (install_other same).1
        rw [seek,prior]
        rw [seek] at slot
        split at slot
        · exact (same (Option.some.inj slot)).elim
        · split at slot
          · exact (same (Option.some.inj slot)).elim
          · rw [ite_eq_right ‹¬(slotKey s p == vacant) = true›,ite_eq_right ‹¬(slotKey s p == k) = true›]
            exact ih _ slot
  have hit : find t k = some target := by
    unfold find
    rw [show capacity t = capacity s from install_capacity _ _ _ _]
    exact keep _ _ found
  simp only [t] at hit
  simp only [hit,resolve,atKey,beq_eq_false_iff_ne.mpr distinct,Bool.false_eq_true,ite_false,
    beq_self_eq_true,ite_true,atValue]

theorem retained {s : Ssa} (k target other : UInt64) (v : UInt32)
    (distinct : k ≠ other) (found : find s k = some target)
    (live : resolve s other (find s other) ≠ invalid) :
    resolve (install s k target v) other (find (install s k target v) other) =
      resolve s other (find s other) := by
  let t := install s k target v
  have write := seek_target found
  have keep (n : Nat) (p : UInt64)
      (existsDef : resolve s other (seek s other (capacity s) p n) ≠ invalid) :
      resolve t other (seek t other (capacity s) p n) =
        resolve s other (seek s other (capacity s) p n) := by
    induction n generalizing p with
    | zero => simp only [seek,resolve]
    | succ n ih =>
      rw [seek] at existsDef ⊢
      rw [seek]
      cases empty : slotKey s p == vacant
      · cases hit : slotKey s p == other
        · have busy : slotKey t p ≠ vacant ∧ slotKey t p ≠ other := by
            by_cases same : p = target
            · subst p
              have eq : slotKey s target = k := write.resolve_left (beq_eq_false_iff_ne.mp empty)
              simp only [t,install,beq_iff_eq.mpr eq,ite_true]
              exact ⟨beq_eq_false_iff_ne.mp empty,beq_eq_false_iff_ne.mp hit⟩
            · rw [show slotKey t p = slotKey s p from (install_other same).1]
              exact ⟨beq_eq_false_iff_ne.mp empty,beq_eq_false_iff_ne.mp hit⟩
          simp only [empty,hit,Bool.false_eq_true,ite_false,beq_eq_false_iff_ne.mpr busy.1,
            beq_eq_false_iff_ne.mpr busy.2] at existsDef ⊢
          exact ih _ existsDef
        · have diff : p ≠ target := by
            intro same
            subst p
            exact distinct ((write.resolve_left (beq_eq_false_iff_ne.mp empty)).symm.trans (beq_iff_eq.mp hit))
          obtain ⟨keepKey,keepValue⟩ := install_other (s := s) (k := k) (v := v) diff
          simp only [t,keepKey,empty,hit,Bool.false_eq_true,ite_false,ite_true,resolve,keepValue]
      · simp only [empty,ite_true,resolve,ne_eq,not_true_eq_false] at existsDef
  unfold find
  rw [install_capacity]
  exact keep _ _ live

end Resumption.Vesper.Temporaries
