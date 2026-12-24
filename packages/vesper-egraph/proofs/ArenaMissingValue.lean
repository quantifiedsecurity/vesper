namespace Resumption.Vesper.Temporaries
open ResumeEquations Transfer

abbrev vectorByteCount : UInt64 := 16
abbrev zeroEmissionDepth : Nat := 25
abbrev zeroInsertDepth : Nat := 12
abbrev zeroExtendDepth : Nat := 22
abbrev zeroSplatDepth : Nat := 9
abbrev singlePackDepth : Nat := 7

def scratchFunc (f : Func) :=
  {f with work := {f.work with bytes := (take_vector f.work.bytes).2}}

def scratchBytes (f : Func) :=
  let xs := (take_vector f.work.bytes).1
  Array.append (xs.extract 0 vectorByteCount.toNat) (Array.replicate (vectorByteCount.toNat-xs.size) 0)

def emittedZero := openZero packed insertConstant

theorem single_packed (f : Func) (x : UInt32) (m : Nat) :
    «Func::push_args$fuel» (m := Option) (m+singlePackDepth) f (single x) = some (packed f (single x)) := by
  rfl

theorem emit_zero (f : Func) (ty block : UInt32) :
    ∃ q, ∀ k ≥ q, «emit_zero$fuel» (m := Option) k f ty block = some (emittedZero f ty block) := by
  obtain ⟨q,run⟩ := insert_constant (scratchFunc f) (scratchBytes f)
  refine ⟨q+zeroEmissionDepth,?_⟩
  intro k hk
  obtain ⟨m,rfl⟩ := Nat.exists_eq_add_of_le' (show zeroEmissionDepth ≤ k by omega)
  have constant := run (m+zeroInsertDepth) (by omega)
  unfold scratchFunc scratchBytes at constant
  simp only [emittedZero,openZero,«emit_zero$fuel»,
    «$block_emit_zero_1$fuel»,
    «$block_emit_zero_8$fuel»,
    «$block_emit_zero_12$fuel»,
    «$block_emit_zero_16$fuel»,
    «$block_emit_zero_20$fuel»,
    «$block_emit_zero_26$fuel»,
    «$block_emit_zero_24$fuel»,
    «$block_emit_zero_25$fuel»,
    «$block_emit_zero_22$fuel»,
    «$block_emit_zero_21$fuel»,
    «$block_emit_zero_18$fuel»,
    «$block_emit_zero_17$fuel»,
    «$block_emit_zero_14$fuel»,
    «$block_emit_zero_13$fuel»,
    «$block_emit_zero_10$fuel»,
    «$block_emit_zero_9$fuel»,
    «$block_emit_zero_7$fuel»,
    «$block_emit_zero_5$fuel»,
    «$block_emit_zero_6$fuel»,
    «$block_emit_zero_3$fuel»,
    «$block_emit_zero_2$fuel»,
    «$block_emit_zero_0$fuel»]
  have wide (g : Func) (x : UInt32) := single_packed g x (m+(zeroExtendDepth-singlePackDepth))
  have splat (g : Func) (x : UInt32) := single_packed g x (m+(zeroSplatDepth-singlePackDepth))
  simp only [zeroExtendDepth,zeroSplatDepth,singlePackDepth,Nat.reduceSub,Nat.add_assoc,Nat.reduceAdd] at wide splat
  simp only [zeroInsertDepth,vectorByteCount] at constant
  simp only [wide,splat,constant]
  have idPure {α : Type} (x : α) : (pure x : Id α) = x := rfl
  simp only [Id.run,idPure,apply_ite (f := some)]
  rfl

def insertDest (f : Func) (dest : UInt32) :=
  if !«Func::is_inserted» f dest then («Func::append_block» f dest).2 else f

def missingValue (f : Func) (sentinel dest : UInt32) :=
  let g := insertDest f dest
  emittedZero g («Func::value_type» g sentinel) dest

def missingLookup (s : Ssa) (f : Func) (sentinel dest : UInt32) (start : UInt64) :=
  let z := missingValue f sentinel dest
  (z.1,{s with results := s.results.extract 0 start.toNat, added := s.added.push dest},
    linkAlias (removedParam z.2 sentinel) sentinel z.1)

abbrev missingDepth : Nat := 7

theorem finish_missing (s : Ssa) (f : Func) (sentinel dest old : UInt32)
    (start stop scratch : UInt64) (same : Bool) :
    ∃ q, ∀ k ≥ q, «$block_Ssa::finish_predecessors_lookup_41$fuel» (m := Option)
      k start (toPhi ⟨old,same,false⟩) scratch stop dest f s sentinel =
      some (missingLookup s f sentinel dest start) := by
  let g := insertDest f dest
  let z := missingValue f sentinel dest
  obtain ⟨p,zero⟩ := emit_zero g («Func::value_type» g sentinel) dest
  obtain ⟨q,finish⟩ := finish_same {s with added := s.added.push dest} z.2 start z.1 sentinel
  refine ⟨max p q+missingDepth,?_⟩
  intro k hk
  obtain ⟨m,rfl⟩ := Nat.exists_eq_add_of_le' (show missingDepth ≤ k by omega)
  have made := zero (m+1) (by omega)
  unfold g insertDest at made
  cases test : !«Func::is_inserted» f dest <;>
    cases mark : scratch != 0 <;>
    simp only [test,Bool.false_eq_true,ite_false,ite_true] at made <;>
    simp only [«$block_Ssa::finish_predecessors_lookup_41$fuel»,
      «$block_Ssa::finish_predecessors_lookup_43$fuel»,
      «$block_Ssa::finish_predecessors_lookup_44$fuel»,
      «$block_Ssa::finish_predecessors_lookup_45$fuel»,
      «$block_Ssa::finish_predecessors_lookup_17$fuel»,
      «$block_Ssa::finish_predecessors_lookup_20$fuel»,
      «$block_Ssa::finish_predecessors_lookup_21$fuel»,
      «$block_Ssa::finish_predecessors_lookup_47$fuel»,
      «$block_Ssa::finish_predecessors_lookup_19$fuel»,
      toPhi,mark,test,Bool.not_false,Bool.false_eq_true,ite_false,ite_true,made,Option.bind_eq_bind,Option.bind_some] <;>
    simp only [missingLookup,z,missingValue,insertDest,test,Bool.false_eq_true,ite_false,ite_true] at finish ⊢ <;>
    exact finish _ (by omega)

theorem tally_self (s : Ssa) (f : Func) (sentinel : UInt32) (start i stop : UInt64)
    (a : PredTally) (n : Nat) (left : stop.toNat - i.toNat = n)
    (self : ∀ j : UInt64, i.toNat ≤ j.toNat → j.toNat < stop.toNat → resultValue s f start j = sentinel) :
    tally s f start sentinel a i n = a := by
  induction n generalizing i with
  | zero => rfl
  | succ n ih =>
    obtain ⟨more,next⟩ := pool_index i stop n left
    rw [UInt64.lt_iff_toNat_lt] at more
    have inc : (i+1).toNat = i.toNat+1 := by
      rw [UInt64.toNat_add,UInt64.toNat_one,Nat.mod_eq_of_lt (by have := stop.toNat_lt; omega)]
    have skip : includePred a sentinel (resultValue s f start i) = a := by
      simp [includePred,self i (by omega) more]
    rw [tally,skip,ih _ next (fun j low => self j (by omega))]

theorem lookup_missing (s : Ssa) (f : Func) (sentinel dest : UInt32)
    (self : ∀ j : UInt64, j.toNat < (predCount s dest).toNat →
      resultValue s f (predStart s dest) j = sentinel) :
    ∃ q, ∀ k ≥ q, «Ssa::finish_predecessors_lookup$fuel» (m := Option) k s f sentinel dest =
      some (missingLookup s f sentinel dest (predStart s dest)) := by
  let start := predStart s dest
  let stop := predCount s dest
  let init : PredTally := ⟨invalid,true,false⟩
  have result := tally_self s f sentinel start 0 stop init stop.toNat rfl (fun j _ => self j)
  obtain ⟨q,run⟩ := tally_loop s f dest sentinel start 0 stop stage2_heap_mark init stop.toNat rfl
    (missingLookup s f sentinel dest start) (by
      rw [result]
      exact finish_missing s f sentinel dest invalid start stop stage2_heap_mark true)
  refine ⟨q+lookupDepth,?_⟩
  intro k hk
  obtain ⟨m,rfl⟩ := Nat.exists_eq_add_of_le' (show lookupDepth ≤ k by omega)
  exact run m (by omega)

theorem queue_missing (r : Resolver) (s : Ssa) (f : Func) (dest sentinel var ty : UInt32)
    (values : Nat → UInt32) (idle : s.call_kind.size = 0) (a : s.call_a.size = 0) (b : s.call_b.size = 0)
    (space : s.results.size + (predCount s dest).toNat < 2^64)
    (hits : ∀ j < (predCount s dest).toNat,
      valueAt s (edgeKey s f dest var j) = values j ∧ values j ≠ invalid)
    (self : ∀ j < (predCount s dest).toNat, aliasTarget f (values j) = sentinel) :
    let z := missingValue f sentinel dest
    ∃ q, ∀ k ≥ q, (do
      let (_,queued) ← «Ssa::begin_predecessors_lookup$fuel» (m := Option) k s sentinel dest
      «Ssa::run_state_machine$fuel» (m := Option) k queued f var ty) =
      some (z.1,{s with added := s.added.push dest},linkAlias (removedParam z.2 sentinel) sentinel z.1) := by
  let z := missingValue f sentinel dest
  apply queue_result r s f dest sentinel var ty z.1 values idle a b hits
    {s with added := s.added.push dest} _ idle (by change s.results.size < 2^64; omega)
  have onlySelf (j : UInt64) (lt : j.toNat < (predCount s dest).toNat) :
      resultValue (collected s dest values) f (predStart (collected s dest values) dest) j = sentinel := by
    rw [collected_value s f dest values space j lt,self _ lt]
  have run := lookup_missing (collected s dest values) f sentinel dest onlySelf
  unfold missingLookup at run
  rw [collected_start,show s.results.size.toUInt64.toNat = s.results.size from
    Nat.mod_eq_of_lt (by omega : s.results.size < 2^64)] at run
  simp only [collected,collect_trim] at run
  exact run

end Resumption.Vesper.Temporaries
