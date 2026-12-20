namespace Resumption.Vesper.Temporaries
open ResumeEquations Transfer

def Indexed (s : Ssa) : Prop :=
  ∀ p : UInt64, p.toNat < s.keys.size → slotKey s p ≠ vacant → find s (slotKey s p) = some p

def Represents (s : Ssa) (k : UInt64) (v : UInt32) : Prop :=
  ∃ p, p.toNat < s.keys.size ∧ slotKey s p = k ∧ slotValue s p = v

theorem set_key {s : Ssa} (ok : ProbeTable s) (k target : UInt64) (v : UInt32)
    (inside : target.toNat < s.keys.size) (found : find s k = some target)
    (other : UInt64) (q : UInt64) (old : find s other = some q)
    (present : other = k ∧ q = target ∨ slotKey s q = other ∧ other ≠ vacant) :
    find (install s k target v) other = some q := by
  let t := install s k target v
  have dest := seek_target found
  have atKey := (install_at ok k target v inside).1
  have keep (n : Nat) (p : UInt64) (slot : seek s other (capacity s) p n = some q) :
      seek t other (capacity s) p n = some q := by
    induction n generalizing p with
    | zero => simp [seek] at slot
    | succ n ih =>
      cases blank : slotKey s p == vacant
      · cases hit : slotKey s p == other
        · simp only [seek,blank,hit,Bool.false_eq_true,ite_false] at slot
          have same : slotKey t p = slotKey s p := by
            by_cases yes : p = target
            · subst p
              exact atKey.trans (dest.resolve_left (beq_eq_false_iff_ne.mp blank)).symm
            · exact (install_other yes).1
          simp only [seek,same,blank,hit,Bool.false_eq_true,ite_false]
          exact ih _ slot
        · simp only [seek,blank,hit,ite_true,ite_self] at slot
          have same : slotKey t p = slotKey s p := by
            by_cases yes : p = target
            · subst p
              exact atKey.trans (dest.resolve_left (beq_eq_false_iff_ne.mp blank)).symm
            · exact (install_other yes).1
          simp only [seek,same,hit,ite_true,ite_self]
          exact slot
      · simp only [seek,blank,ite_true,Option.some.injEq] at slot
        subst p
        rcases present with ⟨rfl,rfl⟩ | ⟨eq,ne⟩
        · simp only [seek,t,atKey,beq_self_eq_true,ite_true,ite_self]
        · exact (ne (eq.symm.trans (beq_iff_eq.mp blank))).elim
  unfold find
  rw [install_capacity]
  exact keep _ _ old

theorem set_lengths (s : Ssa) (k p : UInt64) (v : UInt32) :
    (install s k p v).keys.size = s.keys.size ∧ (install s k p v).defs.size = s.defs.size := by
  unfold install
  split <;> simp

theorem set_indexed {s : Ssa} (ok : ProbeTable s) (indexed : Indexed s)
    (k slot : UInt64) (v : UInt32) (inside : slot.toNat < s.keys.size)
    (found : find s k = some slot) :
    Indexed (install s k slot v) := by
  intro p valid live
  rw [(set_lengths _ _ _ _).1] at valid
  by_cases same : p = slot
  · subst p
    rw [(install_at ok k slot v inside).1]
    exact set_key ok _ _ _ inside found _ _ found (.inl ⟨rfl,rfl⟩)
  · have old : slotKey (install s k slot v) p = slotKey s p := (install_other same).1
    rw [old] at live ⊢
    exact set_key ok _ _ _ inside found _ _ (indexed p valid live) (.inr ⟨rfl,live⟩)

theorem set_count {s : Ssa} (k slot : UInt64) (v : UInt32) (inside : slot.toNat < s.keys.size)
    (fresh : slotKey s slot = vacant) (nonempty : k ≠ vacant) :
    (install s k slot v).keys.count vacant = s.keys.count vacant - 1 := by
  have empty : s.keys[slot.toNat] = vacant := by
    simp only [slotKey,Array.getElem?_eq_getElem inside] at fresh
    exact fresh
  simp only [install,fresh,beq_eq_false_iff_ne.mpr (Ne.symm nonempty),Bool.false_eq_true,ite_false,
    Array.setIfInBounds,inside,dite_true,Array.count_set,empty,beq_self_eq_true,ite_true,
    beq_eq_false_iff_ne.mpr nonempty,Nat.add_zero]

def repeatSlots (s : Ssa) (n : Nat) :=
  { s with keys := Array.replicate n vacant, defs := Array.replicate n invalid }

structure Copying (s : Ssa) (n : Nat) (t : Ssa) : Prop where
  shape : ProbeTable t
  indexed : Indexed t
  size : t.keys.size = s.keys.size * 2
  vacancies : t.keys.size ≤ t.keys.count vacant + n
  source : ∀ p : UInt64, p.toNat < t.keys.size → slotKey t p ≠ vacant →
    ∃ i : UInt64, i.toNat < n ∧ slotKey s i = slotKey t p
  saved : ∀ i : UInt64, i.toNat < n → slotKey s i ≠ vacant →
    Represents t (slotKey s i) (slotValue s i)

theorem empty_slot (s : Ssa) (count : 0 < s.keys.count vacant) :
    ∃ i : Nat, s.keys[i]? = some vacant := by
  obtain ⟨i,inside,read⟩ := Array.mem_iff_getElem.mp (Array.count_pos_iff.mp count)
  exact ⟨i,by rw [Array.getElem?_eq_getElem inside,read]⟩

theorem copy_start (s : Ssa) (fit : ∃ bits, bits < 63 ∧ s.keys.size = 2^bits) :
    Copying s 0 (repeatSlots s (s.keys.size*2)) := by
  obtain ⟨bits,lt,eq⟩ := fit
  have pos : 0 < s.keys.size := by rw [eq]; exact Nat.two_pow_pos _
  let t := repeatSlots s (s.keys.size*2)
  have size : t.keys.size = s.keys.size*2 := by simp [t,repeatSlots]
  have count : t.keys.count vacant = s.keys.size*2 := by simp [t,repeatSlots]
  have empty (p : UInt64) (valid : p.toNat < t.keys.size) : slotKey t p = vacant := by
    rw [size] at valid
    simp only [t,slotKey,repeatSlots,Array.getElem?_replicate,valid,ite_true]
    rfl
  change Copying s 0 t
  refine ⟨⟨by simp [t,repeatSlots],⟨bits+1,by omega,by rw [size,eq,Nat.pow_succ]⟩,
    empty_slot _ (by omega)⟩,?_,size,by omega,?_,?_⟩
  · intro p valid live
    exact (live (empty p valid)).elim
  · intro p valid live
    exact (live (empty p valid)).elim
  · intro i bound
    omega

theorem copy_skip {s t : Ssa} {i : UInt64} (previous : Copying s i.toNat t)
    (free : slotKey s i = vacant) : Copying s (i.toNat+1) t := by
  refine ⟨previous.shape,previous.indexed,previous.size,by have := previous.vacancies; omega,?_,?_⟩
  · intro p valid live
    obtain ⟨j,lt,old⟩ := previous.source p valid live
    exact ⟨j,by omega,old⟩
  · intro j valid live
    have neq : j.toNat ≠ i.toNat := fun h => live (by rw [UInt64.toNat_inj.mp h,free])
    exact previous.saved j (by omega) live

theorem copy_fresh {s t : Ssa} {i : UInt64} (previous : Copying s i.toNat t)
    (indexed : Indexed s) (inside : i.toNat < s.keys.size) (live : slotKey s i ≠ vacant)
    {p : UInt64} (found : find t (slotKey s i) = some p) (valid : p.toNat < t.keys.size) :
    slotKey t p = vacant := by
  rcases seek_target found with empty | same
  · exact empty
  · have active : slotKey t p ≠ vacant := by rw [same]; exact live
    obtain ⟨j,lt,old⟩ := previous.source p valid active
    rw [same] at old
    have stored := indexed i inside live
    rw [← old,indexed j (by omega) (by rw [old]; exact live)] at stored
    have := congrArg UInt64.toNat (Option.some.inj stored)
    omega

theorem copy_add {s t : Ssa} {i : UInt64} (previous : Copying s i.toNat t)
    (inside : i.toNat < s.keys.size) (live : slotKey s i ≠ vacant)
    {p : UInt64} (found : find t (slotKey s i) = some p) (valid : p.toNat < t.keys.size)
    (free : slotKey t p = vacant) :
    Copying s (i.toNat+1) (install t (slotKey s i) p (slotValue s i)) := by
  let k := slotKey s i
  let v := slotValue s i
  let out := install t k p v
  obtain ⟨len,defs⟩ := set_lengths t k p v
  obtain ⟨atKey,atVal⟩ := install_at previous.shape k p v valid
  have count : out.keys.count vacant = t.keys.count vacant-1 := set_count _ _ _ valid free live
  have budget : out.keys.size ≤ out.keys.count vacant + (i.toNat+1) := by
    rw [len,count]
    have := previous.vacancies
    omega
  have total : out.keys.size = s.keys.size*2 := len.trans previous.size
  change Copying s (i.toNat+1) out
  refine ⟨⟨defs.trans (previous.shape.aligned.trans len.symm),?_,empty_slot _ (by omega)⟩,
    set_indexed previous.shape previous.indexed _ _ _ valid found,total,budget,?_,?_⟩
  · rw [len]
    exact previous.shape.power
  · intro q bound nonempty
    by_cases same : q = p
    · subst q
      exact ⟨i,by omega,atKey.symm⟩
    · have keyEq : slotKey out q = slotKey t q := (install_other same).1
      rw [keyEq] at nonempty ⊢
      obtain ⟨j,lt,old⟩ := previous.source q (by rw [len] at bound; exact bound) nonempty
      exact ⟨j,by omega,old⟩
  · intro j lt active
    by_cases eq : j.toNat = i.toNat
    · rw [UInt64.toNat_inj.mp eq]
      exact ⟨p,by rw [len]; exact valid,atKey,atVal⟩
    · obtain ⟨q,bound,oldKey,oldValue⟩ := previous.saved j (by omega) active
      have diff : q ≠ p := by
        intro h
        subst q
        exact active (oldKey.symm.trans free)
      obtain ⟨keyEq,valEq⟩ := install_other (s := t) (k := k) (v := v) diff
      exact ⟨q,by rw [len]; exact bound,keyEq.trans oldKey,valEq.trans oldValue⟩

abbrev Rows := UInt64 → UInt64 → Array UInt32 → UInt64 → Array UInt64 → Ssa → Unit × Ssa
abbrev Probe := UInt64 → UInt64 → Array UInt32 → UInt64 → UInt64 → UInt64 → UInt64 →
  Array UInt64 → Ssa → Unit × Ssa

def loopsAt (seed : Rows × Probe) : Nat → Rows × Probe
  | 0 => seed
  | n+1 =>
    let prior := loopsAt seed n
    (openM5 prior.1 prior.2,openM11 prior.2 prior.1)

def rowAt (seed : Rows × Probe) (s : Ssa) (size : UInt64) (i : UInt64) (t : Ssa) (n : Nat) :=
  (loopsAt seed n).1 i (capacity s) t.defs size t.keys s

noncomputable def rowFuel (s : Ssa) (size : UInt64) (i : UInt64) (t : Ssa) (n : Nat) :
    Option (Unit × Ssa) :=
  «$block_Ssa::grow_5$fuel» n i (capacity s) t.defs size t.keys s

def probeAt (seed : Rows × Probe) (s : Ssa) (size : UInt64) (i p : UInt64) (t : Ssa) (n : Nat) :=
  (loopsAt seed n).2 i (capacity s) t.defs size i (slotKey s i) p t.keys s

noncomputable def probeFuel (s : Ssa) (size : UInt64) (i p : UInt64) (t : Ssa) (n : Nat) :
    Option (Unit × Ssa) :=
  «$block_Ssa::grow_11$fuel» n i (capacity s) t.defs size i (slotKey s i) p t.keys s

theorem probe_place (seed : Rows × Probe) (s t : Ssa) (size i p : UInt64)
    (free : slotKey t p = vacant) (live : slotKey s i ≠ vacant) (n : Nat) :
    let next := install t (slotKey s i) p (slotValue s i)
    probeAt seed s size i p t (n+1) = rowAt seed s size (i+1) next n ∧
    probeFuel s size i p t (n+5) = rowFuel s size (i+1) next n := by
  have ne : (slotKey t p == slotKey s i) = false := by rw [free]; exact beq_eq_false_iff_ne.mpr (Ne.symm live)
  simp only [install,ne,Bool.false_eq_true,ite_false]
  have blank := beq_iff_eq.mpr free
  unfold slotKey vacant at blank
  simp only [probeAt,probeFuel,loopsAt,openM11,«$block_Ssa::grow_11$fuel»,«$block_Ssa::grow_13$fuel»,
    «$block_Ssa::grow_12$fuel»,«$block_Ssa::grow_10$fuel»,«$block_Ssa::grow_17$fuel»,blank]
  exact ⟨rfl,rfl⟩

theorem probe_pass (seed : Rows × Probe) (s t : Ssa) (size i p : UInt64)
    (busy : (slotKey t p == vacant) = false) (n : Nat) :
    probeAt seed s size i p t (n+1) = probeAt seed s size i (advance p size) t n ∧
    probeFuel s size i p t (n+3) = probeFuel s size i (advance p size) t n := by
  unfold slotKey vacant at busy
  simp only [probeAt,probeFuel,loopsAt,openM11,«$block_Ssa::grow_11$fuel»,«$block_Ssa::grow_14$fuel»,
    «$block_Ssa::grow_15$fuel»,busy]
  exact ⟨rfl,rfl⟩

theorem probe_exact (seed : Rows × Probe) (s t : Ssa) (size i : UInt64)
    (live : slotKey s i ≠ vacant) (steps : Nat) (p dest : UInt64)
    (found : seek t (slotKey s i) size p steps = some dest) (free : slotKey t dest = vacant)
    (out : Ssa) (rest : Stable (rowAt seed s size (i+1) (install t (slotKey s i) dest (slotValue s i)))
      (rowFuel s size (i+1) (install t (slotKey s i) dest (slotValue s i))) ((),out)) :
    Stable (probeAt seed s size i p t) (probeFuel s size i p t) ((),out) := by
  induction steps generalizing p with
  | zero => simp [seek] at found
  | succ n ih =>
    cases blank : slotKey t p == vacant
    · cases eq : slotKey t p == slotKey s i
      · simp only [seek,blank,eq,Bool.false_eq_true,ite_false] at found
        obtain ⟨q,run⟩ := ih _ found
        refine ⟨q+3,?_⟩
        intro k h
        obtain ⟨m,rfl⟩ : ∃ m, k = m+3 := ⟨k-3,by omega⟩
        exact ⟨(probe_pass seed s t size i p blank (m+2)).1.trans (run (m+2) (by omega)).1,
          (probe_pass seed s t size i p blank m).2.trans (run m (by omega)).2⟩
      · simp only [seek,eq,ite_true,ite_self,Option.some.injEq] at found
        subst p
        exact (live ((beq_iff_eq.mp eq).symm.trans free)).elim
    · simp only [seek,blank,ite_true,Option.some.injEq] at found
      subst p
      obtain ⟨q,run⟩ := rest
      refine ⟨q+5,?_⟩
      intro k h
      obtain ⟨m,rfl⟩ : ∃ m, k = m+5 := ⟨k-5,by omega⟩
      exact ⟨(probe_place seed s t size i dest free live (m+4)).1.trans (run (m+4) (by omega)).1,
        (probe_place seed s t size i dest free live m).2.trans (run m (by omega)).2⟩

theorem row_end (seed : Rows × Probe) (s t : Ssa) (size i : UInt64)
    (stop : ¬i < capacity s) (n : Nat) :
    let out := { s with keys := t.keys, defs := t.defs }
    rowAt seed s size i t (n+1) = ((),out) ∧ rowFuel s size i t (n+2) = some ((),out) := by
  simp only [rowAt,rowFuel,loopsAt,openM5,«$block_Ssa::grow_5$fuel»,«$block_Ssa::grow_7$fuel»,
    decide_eq_false stop]
  exact ⟨rfl,rfl⟩

theorem row_skip (seed : Rows × Probe) (s t : Ssa) (size i : UInt64)
    (more : i < capacity s) (free : slotKey s i = vacant) (n : Nat) :
    rowAt seed s size i t (n+1) = rowAt seed s size (i+1) t n ∧
      rowFuel s size i t (n+5) = rowFuel s size (i+1) t n := by
  have empty : (slotKey s i != vacant) = false := by simp [free]
  unfold slotKey vacant at empty
  simp only [rowAt,rowFuel,loopsAt,openM5,«$block_Ssa::grow_5$fuel»,«$block_Ssa::grow_6$fuel»,
    «$block_Ssa::grow_9$fuel»,«$block_Ssa::grow_10$fuel»,«$block_Ssa::grow_17$fuel»,
    decide_eq_true more,empty]
  exact ⟨rfl,rfl⟩

theorem row_copy (seed : Rows × Probe) (s t : Ssa) (size i : UInt64)
    (more : i < capacity s) (live : slotKey s i ≠ vacant) (n : Nat) :
    let p := slot_of (slotKey s i) size
    rowAt seed s size i t (n+1) = probeAt seed s size i p t n ∧
      rowFuel s size i t (n+3) = probeFuel s size i p t n := by
  have nonempty : (slotKey s i != vacant) = true := by simp [live]
  unfold slotKey vacant at nonempty
  simp only [rowAt,rowFuel,loopsAt,openM5,«$block_Ssa::grow_5$fuel»,«$block_Ssa::grow_6$fuel»,
    «$block_Ssa::grow_8$fuel»,decide_eq_true more,nonempty]
  exact ⟨rfl,rfl⟩

def doubled (s : Ssa) := capacity s * 2

structure Rehashed (s t : Ssa) : Prop where
  full : Copying s s.keys.size t
  kept : t = { s with keys := t.keys, defs := t.defs }

theorem seek_keys {s t : Ssa} (same : s.keys = t.keys) (k size p : UInt64) (n : Nat) :
    seek s k size p n = seek t k size p n := by
  induction n generalizing p with
  | zero => rfl
  | succ n ih => simp only [seek,slotKey,same,ih]; rfl

theorem same_index {s t : Ssa} (same : s.keys = t.keys) (idx : Indexed s) : Indexed t := by
  intro p bound active
  have eq : slotKey t p = slotKey s p := by simp only [slotKey,same]
  rw [← same] at bound
  rw [eq] at active ⊢
  rw [find,← seek_keys same,show capacity t = capacity s by rw [capacity,capacity,same]]
  exact idx _ bound active

theorem copy_end {s t : Ssa} (complete : Copying s s.keys.size t) :
    Rehashed s { s with keys := t.keys, defs := t.defs } := by
  obtain ⟨⟨aligned,power,spare⟩,idx,size,space,origin,stored⟩ := complete
  exact ⟨⟨⟨aligned,power,spare⟩,same_index (s := t) rfl idx,size,space,origin,stored⟩,rfl⟩

theorem rows_exact (seed : Rows × Probe) (s : Ssa) (old : ProbeTable s) (idx : Indexed s)
    (remaining : Nat) (i : UInt64) (t : Ssa) (done : Copying s i.toNat t)
    (len : i.toNat + remaining = s.keys.size) :
    ∃ out, Rehashed s out ∧ Stable (rowAt seed s (doubled s) i t) (rowFuel s (doubled s) i t) ((),out) := by
  have cap := (table_capacity old).1
  induction remaining generalizing i t with
  | zero =>
    have stop : ¬i < capacity s := by rw [UInt64.lt_iff_toNat_lt,cap]; omega
    have eq : i.toNat = s.keys.size := by omega
    rw [eq] at done
    refine ⟨_,copy_end done,2,?_⟩
    intro k h
    obtain ⟨m,rfl⟩ : ∃ m, k = m+2 := ⟨k-2,by omega⟩
    exact ⟨(row_end seed s t _ i stop (m+1)).1,(row_end seed s t _ i stop m).2⟩
  | succ n ih =>
    have inside : i.toNat < s.keys.size := by omega
    have more : i < capacity s := by rw [UInt64.lt_iff_toNat_lt,cap]; exact inside
    have next : (i+1).toNat = i.toNat + 1 := by
      rw [UInt64.toNat_add,show (1 : UInt64).toNat = 1 from rfl,Nat.mod_eq_of_lt (by
        have := (table_capacity old).2.2
        omega)]
    by_cases free : slotKey s i = vacant
    · have part := copy_skip done free
      rw [← next] at part
      obtain ⟨out,complete,q,run⟩ := ih _ t part (by omega)
      refine ⟨out,complete,q+5,?_⟩
      intro k h
      obtain ⟨m,rfl⟩ : ∃ m, k = m+5 := ⟨k-5,by omega⟩
      exact ⟨(row_skip seed s t _ i more free (m+4)).1.trans (run (m+4) (by omega)).1,
        (row_skip seed s t _ i more free m).2.trans (run m (by omega)).2⟩
    · obtain ⟨p,found,valid⟩ := find_total done.shape (slotKey s i)
      have blank := copy_fresh done idx inside free found valid
      have part := copy_add done inside free found valid blank
      rw [← next] at part
      obtain ⟨out,complete,run⟩ := ih _ _ part (by omega)
      have eq : capacity t = doubled s := by
        apply UInt64.toNat_inj.mp
        rw [(table_capacity done.shape).1,done.size,doubled,UInt64.toNat_mul,cap,
          show (2 : UInt64).toNat = 2 from rfl,Nat.mod_eq_of_lt (by
            have := (table_capacity done.shape).2.2
            rw [done.size] at this
            omega)]
      unfold find at found
      rw [eq] at found
      obtain ⟨q,probe⟩ := probe_exact seed s t (doubled s) i free _ _ _ found blank _ run
      refine ⟨out,complete,q+3,?_⟩
      intro k h
      obtain ⟨m,rfl⟩ : ∃ m, k = m+3 := ⟨k-3,by omega⟩
      exact ⟨(row_copy seed s t _ i more free (m+2)).1.trans (probe (m+2) (by omega)).1,
        (row_copy seed s t _ i more free m).2.trans (probe m (by omega)).2⟩

structure GrowSeeds where
  fill : Rows
  loops : Rows × Probe

def fillAt (seed : GrowSeeds) : Nat → Rows
  | 0 => seed.fill
  | n+1 => openM1 (fillAt seed n) (loopsAt seed.loops n).1

def growAt (seed : GrowSeeds) (k : Nat) := openM (fillAt seed k)

def fillRun (seed : GrowSeeds) (s : Ssa) (i : UInt64) (k : Nat) :=
  fillAt seed k i (doubled s) (Array.replicate i.toNat invalid) (doubled s)
    (Array.replicate i.toNat vacant) s

noncomputable def fillFuel (s : Ssa) (i : UInt64) (k : Nat) : Option (Unit × Ssa) :=
  «$block_Ssa::grow_1$fuel» k i (doubled s) (Array.replicate i.toNat invalid) (doubled s)
    (Array.replicate i.toNat vacant) s

theorem fill_complete (seed : GrowSeeds) (s : Ssa) (i : UInt64) (done : ¬i < doubled s) (n : Nat) :
    let t := repeatSlots s i.toNat
    fillRun seed s i (n+1) = rowAt seed.loops s (doubled s) 0 t n ∧
    fillFuel s i (n+2) = rowFuel s (doubled s) 0 t n := by
  simp only [fillRun,fillFuel,fillAt,openM1,«$block_Ssa::grow_1$fuel»,«$block_Ssa::grow_3$fuel»,
    decide_eq_false done]
  exact ⟨rfl,rfl⟩

theorem fill_step (seed : GrowSeeds) (s : Ssa) (i : UInt64) (more : i < doubled s) (n : Nat) :
    fillRun seed s i (n+1) = fillRun seed s (i+1) n ∧
    fillFuel s i (n+3) = fillFuel s (i+1) n := by
  have next : (i+1).toNat = i.toNat+1 := by
    rw [UInt64.toNat_add,show (1 : UInt64).toNat = 1 from rfl,Nat.mod_eq_of_lt (by
      rw [UInt64.lt_iff_toNat_lt] at more
      have := (doubled s).toNat_lt
      omega)]
  simp only [fillRun,fillFuel,fillAt,openM1,«$block_Ssa::grow_1$fuel»,«$block_Ssa::grow_2$fuel»,
    «$block_Ssa::grow_4$fuel»,decide_eq_true more,next,Array.replicate_succ]
  exact ⟨rfl,rfl⟩

theorem fill_exact (seed : GrowSeeds) (s out : Ssa) (n : Nat) (i : UInt64)
    (left : i.toNat + n = (doubled s).toNat)
    (run : Stable (rowAt seed.loops s (doubled s) 0 (repeatSlots s (doubled s).toNat))
      (rowFuel s (doubled s) 0 (repeatSlots s (doubled s).toNat)) ((),out)) :
    Stable (fillRun seed s i) (fillFuel s i) ((),out) := by
  obtain ⟨q,work⟩ := run
  induction n generalizing i with
  | zero =>
    have stop : ¬i < doubled s := by rw [UInt64.lt_iff_toNat_lt]; omega
    have equal : i.toNat = (doubled s).toNat := by omega
    refine ⟨q+2,?_⟩
    intro k h
    obtain ⟨m,rfl⟩ : ∃ m, k = m+2 := ⟨k-2,by omega⟩
    have first := (fill_complete seed s i stop (m+1)).1
    have second := (fill_complete seed s i stop m).2
    rw [equal] at first second
    exact ⟨first.trans (work (m+1) (by omega)).1,second.trans (work m (by omega)).2⟩
  | succ n ih =>
    have more : i < doubled s := by rw [UInt64.lt_iff_toNat_lt]; omega
    have next : (i+1).toNat + n = (doubled s).toNat := by
      rw [UInt64.toNat_add,show (1 : UInt64).toNat = 1 from rfl,Nat.mod_eq_of_lt (by
        have := (doubled s).toNat_lt
        omega)]
      omega
    obtain ⟨p,rest⟩ := ih (i+1) next
    refine ⟨p+3,?_⟩
    intro k h
    obtain ⟨m,rfl⟩ : ∃ m, k = m+3 := ⟨k-3,by omega⟩
    exact ⟨(fill_step seed s i more (m+2)).1.trans (rest (m+2) (by omega)).1,
      (fill_step seed s i more m).2.trans (rest m (by omega)).2⟩

theorem grow_exact (seed : GrowSeeds) (s : Ssa) (old : ProbeTable s) (idx : Indexed s)
    (fit : ∃ bits, bits < 63 ∧ s.keys.size = 2^bits) :
    ∃ out, Rehashed s out ∧ Stable (fun k => growAt seed k s)
      (fun k => «Ssa::grow$fuel» k s) ((),out) := by
  have beginCopy := copy_start s fit
  have eq : (doubled s).toNat = s.keys.size*2 := by
    rw [doubled,UInt64.toNat_mul,(table_capacity old).1,show (2 : UInt64).toNat = 2 from rfl]
    have bound := (table_capacity beginCopy.shape).2.2
    rw [beginCopy.size] at bound
    exact Nat.mod_eq_of_lt (by omega)
  obtain ⟨out,complete,work⟩ := rows_exact seed.loops s old idx s.keys.size 0 _ beginCopy (by simp)
  rw [← eq] at work
  obtain ⟨q,run⟩ := fill_exact seed s out (doubled s).toNat 0 (by simp) work
  refine ⟨out,complete,q+2,?_⟩
  intro k h
  obtain ⟨m,rfl⟩ : ∃ m, k = m+2 := ⟨k-2,by omega⟩
  exact ⟨(run (m+2) (by omega)).1,(run m (by omega)).2⟩

abbrev percent : UInt64 := 100
abbrev loadPercent : UInt64 := 50

def needsGrowth (s : Ssa) : Prop :=
  (s.used+1)*percent > capacity s * loadPercent

def valueAt (s : Ssa) (k : UInt64) := resolve s k (find s k)

theorem value_read {s : Ssa} (indexed : Indexed s) (k : UInt64) (live : k ≠ vacant)
    (v : UInt32) (saved : Represents s k v) : valueAt s k = v := by
  obtain ⟨p,bound,eq,read⟩ := saved
  have located := indexed p bound (by rw [eq]; exact live)
  rw [eq] at located
  simp only [valueAt,located,resolve,eq,beq_eq_false_iff_ne.mpr live,Bool.false_eq_true,ite_false,
    beq_self_eq_true,ite_true,read]

theorem value_source {s : Ssa} (ok : ProbeTable s) (k : UInt64)
    (present : valueAt s k ≠ invalid) :
    ∃ p : UInt64, p.toNat < s.keys.size ∧ slotKey s p = k ∧ k ≠ vacant ∧ slotValue s p = valueAt s k := by
  obtain ⟨p,locate,inside⟩ := find_total ok k
  unfold valueAt at present ⊢
  rw [locate,resolve] at present ⊢
  split at present
  · contradiction
  · split at present
    · rename_i live eq
      have same := beq_iff_eq.mp eq
      refine ⟨p,inside,same,?_,?_⟩
      · exact fun h => live (beq_iff_eq.mpr (same.trans h))
      · rw [ite_eq_right live,ite_eq_left eq]
    · contradiction

theorem preserved_growth {s out : Ssa} (old : ProbeTable s) (rebuilt : Rehashed s out)
    (k : UInt64) (live : valueAt s k ≠ invalid) : valueAt out k = valueAt s k := by
  obtain ⟨p,valid,eq,active,read⟩ := value_source old k live
  have copy := rebuilt.full.saved p valid (by rw [eq]; exact active)
  rw [eq,read] at copy
  exact value_read rebuilt.full.indexed k active _ copy

structure TableSeeds where
  edit : EditLoop
  grow : GrowSeeds

def defineAt (seeds : TableSeeds) (k : Nat) :=
  openU (editAt seeds.edit k) (growAt seeds.grow k)

structure Prepared (s t : Ssa) : Prop where
  table : ProbeTable t
  indexed : Indexed t
  same : ∀ k, valueAt s k ≠ invalid → valueAt t k = valueAt s k
  route : (¬needsGrowth s ∧ t = s) ∨ (needsGrowth s ∧ Rehashed s t)

theorem prep (seeds : TableSeeds) (s : Ssa) (old : ProbeTable s) (idx : Indexed s)
    (fit : needsGrowth s → ∃ bits, bits < 63 ∧ s.keys.size = 2^bits) :
    ∃ t, Prepared s t ∧ (needsGrowth s →
      Stable (fun k => growAt seeds.grow k s) (fun k => «Ssa::grow$fuel» k s) ((),t)) := by
  by_cases expand : needsGrowth s
  · obtain ⟨t,copy,run⟩ := grow_exact seeds.grow s old idx (fit expand)
    exact ⟨t,⟨copy.full.shape,copy.full.indexed,preserved_growth old copy,.inr ⟨expand,copy⟩⟩,fun _ => run⟩
  · exact ⟨s,⟨old,idx,fun _ _ => rfl,.inl ⟨expand,rfl⟩⟩,fun h => (expand h).elim⟩

theorem fresh_path (seed : EditLoop) (growth : Ssa → Unit × Ssa) (s : Ssa)
    (small : ¬needsGrowth s) (var val block : UInt32) (n : Nat) :
    let k := key var block
    let size := capacity s
    let slot := slot_of k size
    openU seed growth s var val block = seed k size slot s val ∧
    «Ssa::def_var$fuel» (m := Option) (n+4) s var val block =
      «$block_Ssa::def_var_4$fuel» n k size slot s val := by
  unfold needsGrowth capacity percent loadPercent at small
  simp only [openU,«Ssa::def_var$fuel»,«$block_Ssa::def_var_0$fuel»,
    «$block_Ssa::def_var_2$fuel»,«$block_Ssa::def_var_3$fuel»,decide_eq_false small]
  exact ⟨rfl,rfl⟩

theorem resized_path (seed : EditLoop) (growth : Ssa → Unit × Ssa) (s t : Ssa)
    (more : needsGrowth s) (copy : Rehashed s t) (var val block : UInt32) (n : Nat)
    (changed : growth s = ((),t)) (fuel : «Ssa::grow$fuel» (m := Option) (n+1) s = some ((),t)) :
    let k := key var block
    let size := capacity t
    let slot := slot_of k size
    openU seed growth s var val block = seed k size slot t val ∧
    «Ssa::def_var$fuel» (m := Option) (n+4) s var val block =
      «$block_Ssa::def_var_4$fuel» n k size slot t val := by
  unfold needsGrowth capacity percent loadPercent at more
  simp only [openU,«Ssa::def_var$fuel»,«$block_Ssa::def_var_0$fuel»,
    «$block_Ssa::def_var_1$fuel»,«$block_Ssa::def_var_3$fuel»,decide_eq_true more,
    changed,fuel,← copy.kept,Option.bind_eq_bind,Option.bind_some]
  exact ⟨rfl,rfl⟩

theorem define_exact (seeds : TableSeeds) (s t : Ssa) (prior : Prepared s t)
    (grow : needsGrowth s →
      Stable (fun k => growAt seeds.grow k s) (fun k => «Ssa::grow$fuel» k s) ((),t))
    (var val block : UInt32) (target : UInt64) (found : find t (key var block) = some target) :
    Stable (fun k => defineAt seeds k s var val block)
      (fun k => «Ssa::def_var$fuel» k s var val block) ((),install t (key var block) target val) := by
  obtain ⟨q,run⟩ := edit_exact seeds.edit t (key var block) (capacity t) target val _ _ found
  rcases prior.route with ⟨small,rfl⟩ | ⟨more,copy⟩
  · refine ⟨q+4,?_⟩
    intro k h
    obtain ⟨m,rfl⟩ : ∃ m, k = m+4 := ⟨k-4,by omega⟩
    obtain ⟨a,b⟩ := fresh_path (editAt seeds.edit (m+4)) (growAt seeds.grow (m+4)) t small var val block m
    exact ⟨a.trans (run (m+4) (by omega)).1,b.trans (run m (by omega)).2⟩
  · obtain ⟨p,resize⟩ := grow more
    refine ⟨max p q+4,?_⟩
    intro k h
    obtain ⟨m,rfl⟩ : ∃ m, k = m+4 := ⟨k-4,by omega⟩
    obtain ⟨a,b⟩ := resized_path (editAt seeds.edit (m+4)) (growAt seeds.grow (m+4)) s t more copy var val block m
      (resize (m+4) (by omega)).1 (resize (m+1) (by omega)).2
    exact ⟨a.trans (run (m+4) (by omega)).1,b.trans (run m (by omega)).2⟩

structure ReadyTable (s : Ssa) : Prop where
  shape : ProbeTable s
  indexed : Indexed s
  growth : needsGrowth s → ∃ bits, bits < 63 ∧ s.keys.size = 2^bits

structure Defined (s out : Ssa) (var block val : UInt32) : Prop where
  indexed : Indexed out
  read : valueAt out (key var block) = val
  keeps : ∀ x y, (x ≠ var ∨ y ≠ block) → valueAt s (key x y) ≠ invalid →
    valueAt out (key x y) = valueAt s (key x y)
  placed : ∃ t slot, Prepared s t ∧ find t (key var block) = some slot ∧ slot.toNat < t.keys.size ∧
    out = install t (key var block) slot val

theorem Defined.frame {s out : Ssa} {var block val : UInt32} (stored : Defined s out var block val) :
    { s with keys := out.keys, defs := out.defs, used := out.used } = out := by
  obtain ⟨t,p,prior,_,_,rfl⟩ := stored.placed
  rcases prior.route with ⟨_,rfl⟩ | ⟨_,copy⟩
  · unfold install
    split <;> rfl
  · rw [copy.kept]
    unfold install
    split <;> rfl

theorem define_read (seeds : TableSeeds) (s : Ssa) (good : ReadyTable s)
    (var val block : UInt32) (present : block ≠ invalid) :
    ∃ out, Defined s out var block val ∧
      Stable (fun k => defineAt seeds k s var val block)
        (fun k => «Ssa::def_var$fuel» k s var val block) ((),out) := by
  obtain ⟨t,prior,grow⟩ := prep seeds s good.shape good.indexed good.growth
  obtain ⟨slot,found,valid⟩ := find_total prior.table (key var block)
  have ne : key var block ≠ vacant := fun h => present ((sentinel var block).mp h).2
  refine ⟨_,⟨set_indexed prior.table prior.indexed _ _ _ valid found,
    installed prior.table _ _ _ ne valid found,?_,⟨t,slot,prior,found,valid,rfl⟩⟩,
    define_exact seeds s t prior grow var val block slot found⟩
  intro x y diff live
  have first := prior.same _ live
  have distinct : key var block ≠ key x y := by
    intro h
    obtain ⟨rfl,rfl⟩ := (key_identity _ _ _ _).mp h
    simp at diff
  exact (retained _ _ _ _ distinct found (show valueAt t (key x y) ≠ invalid by rw [first]; exact live)).trans first

structure TwoSlots (s : Ssa) : Prop where
  ready : ReadyTable s
  range : ∃ bits, bits < 62 ∧ s.keys.size = 2^bits
  spare : 2 ≤ s.keys.count vacant

theorem defined_again {s t : Ssa} (slots : TwoSlots s) {x y v : UInt32}
    (saved : Defined s t x y v) : ReadyTable t := by
  obtain ⟨old,p,pre,_,valid,rfl⟩ := saved.placed
  obtain ⟨bits,less,power⟩ := slots.range
  have size := slots.spare
  have capacity : 2 ≤ s.keys.size := Nat.le_trans size Array.count_le_size
  have bound : 2 ≤ old.keys.count vacant := by
    rcases pre.route with ⟨_,rfl⟩ | ⟨_,fresh⟩
    · exact size
    · have enough := fresh.full.vacancies
      rw [fresh.full.size] at enough
      omega
  let k := key x y
  have remain : 0 < (install old k p v).keys.count vacant := by
    unfold install
    split
    · exact Nat.lt_of_lt_of_le (by decide : 0 < 2) bound
    · simp only [Array.setIfInBounds,valid,dite_true,Array.count_set]
      split <;> split <;> omega
  obtain ⟨len,defs⟩ := set_lengths old k p v
  exact ⟨⟨defs.trans (pre.table.aligned.trans len.symm),by rw [len]; exact pre.table.power,
    empty_slot _ remain⟩,saved.indexed,by
      intro _
      rw [len]
      rcases pre.route with ⟨_,rfl⟩ | ⟨_,fresh⟩
      · exact ⟨bits,by omega,power⟩
      · exact ⟨bits+1,by omega,by rw [fresh.full.size,power,Nat.pow_succ]⟩⟩

end Resumption.Vesper.Temporaries
