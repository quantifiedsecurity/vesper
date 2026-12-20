namespace Resumption.Vesper.Temporaries
open Transfer

structure PredTally where
  value : UInt32
  same : Bool
  seen : Bool

def includePred (a : PredTally) (sentinel v : UInt32) : PredTally :=
  if v != sentinel then
    if !a.seen then ⟨v,a.same,true⟩
    else if v != a.value then ⟨a.value,false,a.seen⟩ else a
  else a

def resultValue (s : Ssa) (f : Func) (start i : UInt64) :=
  aliasTarget f (u32_at s.results (start+i))

def tally (s : Ssa) (f : Func) (start : UInt64) (sentinel : UInt32)
    (a : PredTally) (i : UInt64) : Nat → PredTally
  | 0 => a
  | n+1 => tally s f start sentinel (includePred a sentinel (resultValue s f start i)) (i+1) n

abbrev tallyResolveDepth : Nat := 2
abbrev tallyStepDepth : Nat := 9
abbrev tallySkipDepth : Nat := 5
abbrev tallyFirstDepth : Nat := 7

theorem tally_loop (s : Ssa) (f : Func) (dest sentinel : UInt32) (start i stop scratch : UInt64)
    (a : PredTally) (n : Nat) (left : stop.toNat - i.toNat = n) (out : UInt32 × Ssa × Func)
    (last : let z := tally s f start sentinel a i n
            ∃ q, ∀ k ≥ q, «$block_Ssa::finish_predecessors_lookup_3$fuel» (m := Option)
              k start z.value z.same z.seen scratch stop dest f s sentinel = some out) :
    ∃ q, ∀ k ≥ q, «$block_Ssa::finish_predecessors_lookup_1$fuel» (m := Option)
      k i stop start a.value a.same a.seen scratch stop dest f s sentinel = some out := by
  induction n generalizing i a with
  | zero =>
    obtain ⟨q,run⟩ := last
    have done : ¬i < stop := by rw [UInt64.lt_iff_toNat_lt]; omega
    refine ⟨q+1,?_⟩
    rintro (_|m) hk
    · omega
    simp only [«$block_Ssa::finish_predecessors_lookup_1$fuel»,decide_eq_false done,Bool.false_eq_true,ite_false]
    exact run m (by omega)
  | succ n ih =>
    have more : i < stop := by rw [UInt64.lt_iff_toNat_lt]; omega
    have inc : (i+1).toNat = i.toNat+1 := by
      rw [UInt64.toNat_add,UInt64.toNat_one,Nat.mod_eq_of_lt (by have := stop.toNat_lt; omega)]
    obtain ⟨q,run⟩ := ih (i+1) (includePred a sentinel (resultValue s f start i)) (by omega) last
    obtain ⟨p,resolve⟩ := alias_target f (u32_at s.results (start+i))
    refine ⟨max p q+tallyStepDepth,?_⟩
    intro k hk
    obtain ⟨m,rfl⟩ := Nat.exists_eq_add_of_le' (show tallyStepDepth ≤ k by omega)
    have resolved := resolve (m+(tallyStepDepth-tallyResolveDepth)) (by omega)
    simp only [tallyStepDepth,tallyResolveDepth,Nat.reduceSub] at resolved
    simp only [«$block_Ssa::finish_predecessors_lookup_1$fuel»,«$block_Ssa::finish_predecessors_lookup_2$fuel»,
      decide_eq_true more,ite_true,resolved,Option.bind_eq_bind,Option.bind_some]
    cases test : resultValue s f start i != sentinel <;>
      cases seen : !a.seen <;>
      cases eq : resultValue s f start i != a.value <;>
      simp only [includePred,← show resultValue s f start i =
        aliasTarget f (u32_at s.results (start+i)) from rfl,test,seen,eq,
        «$block_Ssa::finish_predecessors_lookup_4$fuel»,
        «$block_Ssa::finish_predecessors_lookup_5$fuel»,
        «$block_Ssa::finish_predecessors_lookup_6$fuel»,
        «$block_Ssa::finish_predecessors_lookup_7$fuel»,
        «$block_Ssa::finish_predecessors_lookup_8$fuel»,
        «$block_Ssa::finish_predecessors_lookup_9$fuel»,
        «$block_Ssa::finish_predecessors_lookup_10$fuel»,
        «$block_Ssa::finish_predecessors_lookup_11$fuel»,
        «$block_Ssa::finish_predecessors_lookup_12$fuel»,
        «$block_Ssa::finish_predecessors_lookup_13$fuel»,
        Bool.false_eq_true,ite_false,ite_true] at run ⊢ <;>
      first
      | exact run m (by omega)
      | exact run (m+(tallyStepDepth-tallyFirstDepth)) (by omega)
      | exact run (m+(tallyStepDepth-tallySkipDepth)) (by omega)

theorem tally_common (s : Ssa) (f : Func) (sentinel target : UInt32) (start i stop : UInt64)
    (n : Nat) (left : stop.toNat - i.toNat = n) (a : PredTally)
    (diff : target ≠ sentinel) (ok : a.same = true) (prior : a.seen = true → a.value = target)
    (agree : ∀ j : UInt64, i.toNat ≤ j.toNat → j.toNat < stop.toNat →
      resultValue s f start j = sentinel ∨ resultValue s f start j = target)
    (hit : a.seen = true ∨ ∃ j : UInt64, i.toNat ≤ j.toNat ∧ j.toNat < stop.toNat ∧ resultValue s f start j = target) :
    tally s f start sentinel a i n = ⟨target,true,true⟩ := by
  induction n generalizing i a with
  | zero =>
    rcases hit with yes | ⟨j,hj,lt,_⟩
    · have value := prior yes
      cases a
      simp only at value ok yes
      simp only [tally,value,ok,yes]
    · omega
  | succ n ih =>
    have more : i.toNat < stop.toNat := by omega
    have inc : (i+1).toNat = i.toNat+1 := by
      rw [UInt64.toNat_add,UInt64.toNat_one,Nat.mod_eq_of_lt (by have := stop.toNat_lt; omega)]
    rw [tally]
    apply ih (i+1) (by omega)
    · rcases agree i (by omega) more with skip | found
      · simp [includePred,skip,ok]
      · cases seen : a.seen
        · simp [includePred,found,diff,seen,ok]
        · simp [includePred,found,diff,seen,ok,prior seen]
    · rcases agree i (by omega) more with skip | found
      · simpa [includePred,skip] using prior
      · cases seen : a.seen
        · simp [includePred,found,diff,seen]
        · simp [includePred,found,diff,seen,prior seen]
    · exact fun j lower => agree j (by omega)
    · rcases hit with yes | ⟨j,hj,lt,v⟩
      · left
        unfold includePred
        split <;> first | exact yes | simp only [yes,Bool.not_true,Bool.false_eq_true,ite_false]
        split <;> first | rfl | exact yes
      · by_cases eq : j = i
        · subst j
          left
          cases seen : a.seen
          · simp [includePred,v,diff,seen]
          · simp [includePred,v,diff,seen,prior seen]
        · have ne : j.toNat ≠ i.toNat := fun e => eq (UInt64.toNat_inj.mp e)
          exact .inr ⟨j,by omega,lt,v⟩

abbrev commonDepth : Nat := 5
abbrev lookupDepth : Nat := 2

def predCount (s : Ssa) (dest : UInt32) := w («Ssa::npreds» s dest)
def predStart (s : Ssa) (dest : UInt32) := s.results.size.toUInt64 - predCount s dest

theorem lookup_common (s : Ssa) (f : Func) (sentinel dest target : UInt32)
    (diff : target ≠ sentinel)
    (agree : ∀ j : UInt64, j.toNat < (predCount s dest).toNat →
      resultValue s f (predStart s dest) j = sentinel ∨ resultValue s f (predStart s dest) j = target)
    (hit : ∃ j : UInt64, j.toNat < (predCount s dest).toNat ∧ resultValue s f (predStart s dest) j = target) :
    ∃ q, ∀ k ≥ q, «Ssa::finish_predecessors_lookup$fuel» (m := Option) k s f sentinel dest =
      some (target,{s with results := s.results.extract 0 (predStart s dest).toNat},
        linkAlias (removedParam f sentinel) sentinel target) := by
  let start := predStart s dest
  let stop := predCount s dest
  let init : PredTally := ⟨invalid,true,false⟩
  obtain ⟨j,lt,found⟩ := hit
  have result := tally_common s f sentinel target start 0 stop stop.toNat rfl init diff rfl
    (by simp [init]) (fun i _ => agree i) (.inr ⟨j,Nat.zero_le _,lt,found⟩)
  obtain ⟨q,run⟩ := finish_same s f start target sentinel
  suffices last : ∃ p, ∀ k ≥ p, «$block_Ssa::finish_predecessors_lookup_3$fuel» (m := Option)
      k start target true true stage2_heap_mark stop dest f s sentinel =
      some (target,{s with results := s.results.extract 0 start.toNat},
        linkAlias (removedParam f sentinel) sentinel target) by
    obtain ⟨p,loop⟩ := tally_loop s f dest sentinel start 0 stop stage2_heap_mark init stop.toNat rfl
      (target,{s with results := s.results.extract 0 start.toNat},
        linkAlias (removedParam f sentinel) sentinel target) (by rw [result]; exact last)
    refine ⟨p+lookupDepth,?_⟩
    intro k hk
    obtain ⟨m,rfl⟩ := Nat.exists_eq_add_of_le' (show lookupDepth ≤ k by omega)
    exact loop m (by omega)
  refine ⟨q+commonDepth,?_⟩
  intro k hk
  obtain ⟨m,rfl⟩ := Nat.exists_eq_add_of_le' (show commonDepth ≤ k by omega)
  cases test : stage2_heap_mark != 0 <;>
    simp only [«$block_Ssa::finish_predecessors_lookup_3$fuel»,
      «$block_Ssa::finish_predecessors_lookup_14$fuel»,
      «$block_Ssa::finish_predecessors_lookup_15$fuel»,
      «$block_Ssa::finish_predecessors_lookup_16$fuel»,
      «$block_Ssa::finish_predecessors_lookup_18$fuel»,
      «$block_Ssa::finish_predecessors_lookup_19$fuel»,
      test,Bool.not_true,Bool.false_eq_true,ite_false,ite_true] <;>
    exact run m (by omega)

end Resumption.Vesper.Temporaries
