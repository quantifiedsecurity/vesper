namespace Resumption.Vesper.Temporaries
open Transfer

structure CallRoom (s : Ssa) : Prop where
  a : s.call_a.size = s.call_kind.size
  b : s.call_b.size = s.call_kind.size
  room : s.call_kind.size + 1 < 2^64

theorem trim_call (xs : Array UInt32) (x : UInt32) (size : xs.size < 2^64) :
    (xs.push x).extract 0 ((xs.push x).size.toUInt64 - 1).toNat = xs := by
  refine (Array.extract_eq_pop ?_).trans (Array.pop_push ..)
  rw [Array.size_push,Nat.toUInt64,UInt64.ofNat_add,show UInt64.ofNat 1 = 1 from rfl,
    UInt64.add_sub_cancel,Nat.add_sub_cancel]
  exact Nat.mod_eq_of_lt size

abbrev popCallDepth : Nat := 7

theorem pop_call (s : Ssa) (f : Func) (kind a b var ty : UInt32)
    (room : CallRoom s) (m : Nat) :
    «$block_Ssa::run_state_machine_1$fuel» (m := Option) (m+popCallDepth) f (pushCall s kind a b) ty var =
      if kind == lookupCall then
        «$block_Ssa::run_state_machine_13$fuel» (m := Option) m («Func::inst_block» f a) f s ty var
      else «$block_Ssa::run_state_machine_14$fuel» (m := Option) m a b f s ty var := by
  obtain ⟨ha,hb,h⟩ := room
  have nonzero : ((s.call_kind.size+1).toUInt64 == 0) = false := by
    have eq : (s.call_kind.size+1).toUInt64.toNat = s.call_kind.size+1 := Nat.mod_eq_of_lt h
    apply beq_eq_false_iff_ne.mpr
    intro zero
    rw [zero,UInt64.toNat_zero] at eq
    omega
  have ra := read_last s.call_a a (by omega)
  have rb := read_last s.call_b b (by omega)
  have ta := trim_call s.call_a a (by omega)
  have tb := trim_call s.call_b b (by omega)
  have rk := read_last s.call_kind kind (by omega)
  have tk := trim_call s.call_kind kind (by omega)
  simp only [Array.size_push,ha,hb] at ra rb ta tb rk tk
  cases tag : kind == lookupCall <;>
    cases mark : stage2_heap_mark != 0 <;>
    simp only [pushCall,«$block_Ssa::run_state_machine_1$fuel»,
      «$block_Ssa::run_state_machine_4$fuel»,
      «$block_Ssa::run_state_machine_5$fuel»,
      «$block_Ssa::run_state_machine_7$fuel»,
      «$block_Ssa::run_state_machine_8$fuel»,
      «$block_Ssa::run_state_machine_9$fuel»,
      «$block_Ssa::run_state_machine_10$fuel»,
      «$block_Ssa::run_state_machine_11$fuel»,
      «$block_Ssa::run_state_machine_12$fuel»,
      Array.size_push,nonzero,ra,rb,rk,ta,tb,tk,tag,mark,Bool.false_eq_true,ite_false,ite_true] <;> rfl

def Machine (s : Ssa) (f : Func) (var ty : UInt32) (out : UInt32 × Ssa × Func) :=
  ∃ q, ∀ k ≥ q, «$block_Ssa::run_state_machine_1$fuel» (m := Option) k f s ty var = some out

abbrev resumeCallDepth : Nat := 2
abbrev machineStepDepth : Nat := resumeCallDepth + popCallDepth

theorem machine_read (r : Resolver) (s : Ssa) (f : Func) (branch var ty x : UInt32)
    (out : UInt32 × Ssa × Func) (room : CallRoom s)
    (hit : valueAt s (key var («Func::inst_block» f branch)) = x) (present : x ≠ invalid)
    (rest : Machine (pushed s x) f var ty out) :
    Machine (pushCall s lookupCall branch 0) f var ty out := by
  obtain ⟨q,read⟩ := local_hit r s f var ty («Func::inst_block» f branch) x hit present
  obtain ⟨p,run⟩ := rest
  refine ⟨max p q + machineStepDepth,?_⟩
  intro k hk
  obtain ⟨m,rfl⟩ := Nat.exists_eq_add_of_le' (show machineStepDepth ≤ k by omega)
  rw [show m+machineStepDepth = m+resumeCallDepth+popCallDepth from rfl,
    pop_call s f lookupCall branch 0 var ty room (m+resumeCallDepth)]
  simp only [beq_self_eq_true,ite_true,«$block_Ssa::run_state_machine_13$fuel»,
    (read (m+1) (by omega)).2,Option.bind_eq_bind,Option.bind_some,«$block_Ssa::run_state_machine_15$fuel»]
  exact run m (by omega)

theorem machine_finish (s : Ssa) (f : Func) (sentinel dest var ty x : UInt32)
    (next : Ssa) (g : Func) (out : UInt32 × Ssa × Func) (room : CallRoom s)
    (lookup : ∃ q, ∀ k ≥ q, «Ssa::finish_predecessors_lookup$fuel» (m := Option)
      k s f sentinel dest = some (x,next,g))
    (rest : Machine (pushed next x) g var ty out) :
    Machine (pushCall s finishCall sentinel dest) f var ty out := by
  obtain ⟨q,finish⟩ := lookup
  obtain ⟨p,run⟩ := rest
  refine ⟨max p q + machineStepDepth,?_⟩
  intro k hk
  obtain ⟨m,rfl⟩ := Nat.exists_eq_add_of_le' (show machineStepDepth ≤ k by omega)
  rw [show m+machineStepDepth = m+resumeCallDepth+popCallDepth from rfl,
    pop_call s f finishCall sentinel dest var ty room (m+resumeCallDepth),ite_eq_right (by decide)]
  simp only [«$block_Ssa::run_state_machine_14$fuel»,finish (m+1) (by omega),
    Option.bind_eq_bind,Option.bind_some,«$block_Ssa::run_state_machine_15$fuel»]
  exact run m (by omega)

def edgeKey (s : Ssa) (f : Func) (dest var : UInt32) (i : Nat) :=
  key var («Func::inst_block» f («Ssa::pred» s dest (n32 i.toUInt64)))

def collectValues (xs : Array UInt32) (values : Nat → UInt32) : Nat → Array UInt32
  | 0 => xs
  | n+1 => (collectValues xs values n).push (values n)

theorem stack_read (s t : Ssa) (k : UInt64) (keys : s.keys = t.keys) (defs : s.defs = t.defs) :
    valueAt s k = valueAt t k := by
  have found : find s k = find t k := by
    unfold find capacity
    rw [keys]
    exact seek_keys keys _ _ _ _
  rw [valueAt,valueAt,found]
  cases find t k
  · rfl
  · simp only [resolve,slotKey,slotValue,keys,defs]
    rfl

theorem machine_queue (r : Resolver) (s : Ssa) (f : Func) (dest var ty : UInt32)
    (values : Nat → UInt32) (n : Nat) (out : UInt32 × Ssa × Func)
    (a : s.call_a.size = s.call_kind.size) (b : s.call_b.size = s.call_kind.size)
    (space : s.call_kind.size + n < 2^64)
    (hits : ∀ j < n, valueAt s (edgeKey s f dest var j) = values j ∧ values j ≠ invalid)
    (rest : Machine {s with results := collectValues s.results values n} f var ty out) :
    Machine (pendingCalls s dest n) f var ty out := by
  induction n generalizing s with
  | zero => exact rest
  | succ n ih =>
    let branch := «Ssa::pred» s dest (n32 n.toUInt64)
    let next := pushCall s lookupCall branch 0
    let ready := {s with results := collectValues s.results values n}
    rw [pendingCalls]
    apply ih next
    · simp only [next,pushCall,Array.size_push,a]
    · simp only [next,pushCall,Array.size_push,b]
    · simp only [next,pushCall,Array.size_push]
      omega
    · intro j hj
      rw [stack_read next s _ rfl rfl]
      exact hits j (by omega)
    · have room : CallRoom ready := ⟨a,b,by change s.call_kind.size + 1 < 2^64; omega⟩
      obtain ⟨hit,present⟩ := hits n (by omega)
      exact machine_read r ready f branch var ty (values n) out room
        ((stack_read ready s _ rfl rfl).trans hit) present rest

theorem collect_size (xs : Array UInt32) (values : Nat → UInt32) (n : Nat) :
    (collectValues xs values n).size = xs.size + n := by
  induction n with
  | zero => rfl
  | succ n ih => simp only [collectValues,Array.size_push,ih,Nat.add_assoc]

theorem collect_entry (xs : Array UInt32) (values : Nat → UInt32) (n j : Nat) (lt : j < n) :
    (collectValues xs values n)[xs.size+j]? = some (values j) := by
  induction n with
  | zero => omega
  | succ n ih =>
    rw [collectValues]
    by_cases eq : j = n
    · subst j
      rw [← collect_size xs values n,Array.getElem?_push_size]
    · rw [Array.getElem?_push_lt (by rw [collect_size]; omega), ← Array.getElem?_eq_getElem]
      exact ih (by omega)

theorem collect_trim (xs : Array UInt32) (values : Nat → UInt32) (n : Nat) :
    (collectValues xs values n).extract 0 xs.size = xs := by
  induction n with
  | zero => simp [collectValues]
  | succ n ih =>
    rw [collectValues,Array.extract_push_of_le (by rw [collect_size]; omega)]
    exact ih

def collected (s : Ssa) (dest : UInt32) (values : Nat → UInt32) :=
  {s with results := collectValues s.results values (predCount s dest).toNat}

theorem collected_start (s : Ssa) (dest : UInt32) (values : Nat → UInt32) :
    predStart (collected s dest values) dest = s.results.size.toUInt64 := by
  change (collectValues s.results values (predCount s dest).toNat).size.toUInt64 - predCount s dest = _
  rw [collect_size,Nat.toUInt64,UInt64.ofNat_add,UInt64.ofNat_toNat,UInt64.add_sub_cancel]

theorem collected_value (s : Ssa) (f : Func) (dest : UInt32) (values : Nat → UInt32)
    (space : s.results.size + (predCount s dest).toNat < 2^64)
    (j : UInt64) (lt : j.toNat < (predCount s dest).toNat) :
    resultValue (collected s dest values) f (predStart (collected s dest values) dest) j =
      aliasTarget f (values j.toNat) := by
  have sum : (s.results.size.toUInt64+j).toNat = s.results.size+j.toNat := by
    rw [UInt64.toNat_add,show s.results.size.toUInt64.toNat = s.results.size from
      Nat.mod_eq_of_lt (by omega : s.results.size < 2^64),Nat.mod_eq_of_lt (by omega)]
  rw [collected_start]
  simp only [resultValue,collected,u32_at,«$block_u32_at_0»,sum,collect_entry _ _ _ _ lt]
  rfl

theorem collected_lookup (s : Ssa) (f : Func) (dest sentinel target : UInt32) (values : Nat → UInt32)
    (space : s.results.size + (predCount s dest).toNat < 2^64) (diff : target ≠ sentinel)
    (agree : ∀ j < (predCount s dest).toNat,
      aliasTarget f (values j) = sentinel ∨ aliasTarget f (values j) = target)
    (hit : ∃ j < (predCount s dest).toNat, aliasTarget f (values j) = target) :
    ∃ q, ∀ k ≥ q, «Ssa::finish_predecessors_lookup$fuel» (m := Option) k
      (collected s dest values) f sentinel dest =
      some (target,s,linkAlias (removedParam f sentinel) sentinel target) := by
  have trim : {collected s dest values with results := (collected s dest values).results.extract 0 (predStart (collected s dest values) dest).toNat} = s := by
    rw [collected_start,show s.results.size.toUInt64.toNat = s.results.size from
      Nat.mod_eq_of_lt (by omega : s.results.size < 2^64)]
    simp only [collected,collect_trim]
  have run := lookup_common (collected s dest values) f sentinel dest target diff
  rw [trim] at run
  apply run
  · intro j lt
    rw [collected_value s f dest values space j lt]
    exact agree j.toNat lt
  · obtain ⟨j,lt,eq⟩ := hit
    have small : j.toUInt64.toNat = j := Nat.mod_eq_of_lt (by omega : j < 2^64)
    have ok : j.toUInt64.toNat < (predCount s dest).toNat := by omega
    exact ⟨j.toUInt64,ok,by rw [collected_value s f dest values space _ ok,small,eq]⟩

abbrev machineEntryDepth : Nat := 2
abbrev machineExitDepth : Nat := 3

theorem queue_result (r : Resolver) (s : Ssa) (f : Func) (dest sentinel var ty target : UInt32)
    (values : Nat → UInt32) (idle : s.call_kind.size = 0) (a : s.call_a.size = 0) (b : s.call_b.size = 0)
    (hits : ∀ j < (predCount s dest).toNat,
      valueAt s (edgeKey s f dest var j) = values j ∧ values j ≠ invalid)
    (next : Ssa) (g : Func) (empty : next.call_kind.size = 0) (small : next.results.size < 2^64)
    (lookup : ∃ q, ∀ k ≥ q, «Ssa::finish_predecessors_lookup$fuel» (m := Option)
      k (collected s dest values) f sentinel dest = some (target,next,g)) :
    ∃ q, ∀ k ≥ q, (do
      let (_,queued) ← «Ssa::begin_predecessors_lookup$fuel» (m := Option) k s sentinel dest
      «Ssa::run_state_machine$fuel» (m := Option) k queued f var ty) =
      some (target,next,g) := by
  let ready := collected s dest values
  let finish := pushCall s finishCall sentinel dest
  have exit : Machine (pushed next target) g var ty (target,next,g) := by
    refine ⟨machineExitDepth,?_⟩
    intro k hk
    obtain ⟨m,rfl⟩ := Nat.exists_eq_add_of_le' hk
    exact (pop_local r next g var ty target empty small m).2
  have room : CallRoom ready := ⟨a.trans idle.symm,b.trans idle.symm,by
    change s.call_kind.size + 1 < 2^64
    rw [idle]
    decide⟩
  have last := machine_finish ready f sentinel dest var ty target next g (target,next,g) room
    lookup exit
  have count : (predCount s dest).toNat < 2^32 := by
    unfold predCount
    rw [widen]
    exact UInt32.toNat_lt _
  have reads : Machine (pendingCalls finish dest (predCount s dest).toNat) f var ty (target,next,g) := by
    apply machine_queue r finish f dest var ty values
    · simp only [finish,pushCall,Array.size_push,a,idle]
    · simp only [finish,pushCall,Array.size_push,b,idle]
    · simp only [finish,pushCall,Array.size_push,idle]
      omega
    · intro j lt
      rw [stack_read finish s _ rfl rfl]
      exact hits j lt
    · exact last
  obtain ⟨p,run⟩ := reads
  obtain ⟨q,beginRun⟩ := queue_begin s sentinel dest
  refine ⟨max p q + machineEntryDepth,?_⟩
  intro k hk
  obtain ⟨m,rfl⟩ := Nat.exists_eq_add_of_le' (show machineEntryDepth ≤ k by omega)
  rw [beginRun _ (by omega)]
  exact run m (by omega)

theorem queue_complete (r : Resolver) (s : Ssa) (f : Func) (dest sentinel var ty target : UInt32)
    (values : Nat → UInt32) (idle : s.call_kind.size = 0) (a : s.call_a.size = 0) (b : s.call_b.size = 0)
    (space : s.results.size + (predCount s dest).toNat < 2^64)
    (hits : ∀ j < (predCount s dest).toNat,
      valueAt s (edgeKey s f dest var j) = values j ∧ values j ≠ invalid)
    (diff : target ≠ sentinel)
    (agree : ∀ j < (predCount s dest).toNat,
      aliasTarget f (values j) = sentinel ∨ aliasTarget f (values j) = target)
    (hit : ∃ j < (predCount s dest).toNat, aliasTarget f (values j) = target) :
    ∃ q, ∀ k ≥ q, (do
      let (_,queued) ← «Ssa::begin_predecessors_lookup$fuel» (m := Option) k s sentinel dest
      «Ssa::run_state_machine$fuel» (m := Option) k queued f var ty) =
      some (target,s,linkAlias (removedParam f sentinel) sentinel target) := by
  exact queue_result r s f dest sentinel var ty target values idle a b hits s _ idle (by omega)
    (collected_lookup s f dest sentinel target values space diff agree hit)

end Resumption.Vesper.Temporaries
