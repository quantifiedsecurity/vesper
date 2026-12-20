namespace Resumption.Vesper.Temporaries
open ResumeEquations Transfer

abbrev FoundVar := (UInt32 × UInt32) × Ssa × Func
abbrev SearchLoop := UInt32 → Func → Ssa → UInt32 → UInt32 → FoundVar

structure SearchSeeds where
  read : ReadLoop
  recur : SearchLoop
  beginLookup : Ssa → UInt32 → UInt32 → Unit × Ssa
  push : I → Vesper.List → UInt32 → Vesper.List × I
  param : Func → UInt32 → UInt32 → UInt32 × Func
  assign : Ssa → UInt32 → UInt32 → UInt32 → Unit × Ssa

def traceAt (r : SearchSeeds) : Nat → SearchLoop
  | 0 => r.recur
  | k+1 => openSearch1 r.beginLookup (openG (readAt r.read k)) r.push r.param (traceAt r k) r.assign

def parent (s : Ssa) (b : UInt32) := «Option::unwrap_or» s.single[(w b).toNat]? invalid
def marked (s : Ssa) (b : UInt32) := «Option::unwrap_or» s.stamp[(w b).toNat]? 0
def stampBlock (s : Ssa) (b : UInt32) := {s with stamp := s.stamp.setIfInBounds (w b).toNat s.generation}

structure Hop (s : Ssa) (b p : UInt32) : Prop where
  atParent : parent s b = p
  present : p ≠ invalid
  fresh : marked s b ≠ s.generation

theorem missing_word : (4294967295 : UInt32) = invalid := rfl

theorem trace_step (r : SearchSeeds) (s : Ssa) (f : Func) (v ty b p : UInt32)
    (h : Hop s b p) (k : Nat) :
    traceAt r (k+1) b f s ty v =
      let t := stampBlock s b
      let x := openG (readAt r.read k) t v p
      if x != invalid then ((x,p),pushed t x,f) else traceAt r k p f t ty v := by
  have pred := h.atParent
  have ne : (p == invalid) = false := beq_eq_false_iff_ne.mpr h.present
  have fresh : (marked s b == s.generation) = false := beq_eq_false_iff_ne.mpr h.fresh
  unfold marked at fresh
  unfold parent at pred
  simp only [traceAt,openSearch1,stampBlock,missing_word,pred,ne,fresh,Bool.false_eq_true,ite_false]
  split <;> rename_i test <;> simp only [test,ite_true] <;> rfl

abbrev traceTail : Nat := 2
abbrev tracePrefix : Nat := 6
abbrev traceDepth : Nat := tracePrefix + 1

theorem trace_path (s : Ssa) (f : Func) (v ty b p : UInt32)
    (h : Hop s b p) (k : Nat) :
    «$block_Ssa::find_var_1$fuel» (m := Option) (k+traceDepth) b f s ty v =
      (do let t := stampBlock s b
          let x ← «Ssa::get_def$fuel» (k+traceTail) t v p
          if x != invalid then return ((x,p),pushed t x,f)
          else «$block_Ssa::find_var_1$fuel» k p f t ty v) := by
  have pred := h.atParent
  have ne : (p == invalid) = false := beq_eq_false_iff_ne.mpr h.present
  have fresh : (marked s b == s.generation) = false := beq_eq_false_iff_ne.mpr h.fresh
  unfold marked at fresh
  unfold parent at pred
  simp only [«$block_Ssa::find_var_1$fuel»,«$block_Ssa::find_var_4$fuel»,
    «$block_Ssa::find_var_5$fuel»,«$block_Ssa::find_var_8$fuel»,«$block_Ssa::find_var_9$fuel»,
    «$block_Ssa::find_var_11$fuel»,«$block_Ssa::find_var_12$fuel»,«$block_Ssa::find_var_13$fuel»,
    missing_word,pred,ne,fresh,Bool.false_eq_true,ite_false]
  rfl

-- A single-predecessor search ends at the first block defining the
-- variable. Each recursive step uses the stamp array left by the last.
inductive Reaches (v x origin : UInt32) : Ssa → UInt32 → Ssa → Nat → Prop
  | hit {s b} (h : Hop s b origin) (found : valueAt (stampBlock s b) (key v origin) = x)
      (live : x ≠ invalid) : Reaches v x origin s b (stampBlock s b) 1
  | step {s b p t n} (h : Hop s b p) (miss : valueAt (stampBlock s b) (key v p) = invalid)
      (rest : Reaches v x origin (stampBlock s b) p t n) : Reaches v x origin s b t (n+1)

theorem trace_exact (r : SearchSeeds) (f : Func) (ty v x origin : UInt32) {s t : Ssa} {b : UInt32}
    {distance : Nat} (path : Reaches v x origin s b t distance) :
    Stable (fun n => traceAt r n b f s ty v)
      (fun n => «$block_Ssa::find_var_1$fuel» n b f s ty v) ((x,origin),pushed t x,f) := by
  induction path with
  | @hit s b h found live =>
    obtain ⟨q,run⟩ := lookup_exact r.read (stampBlock s b) v origin
    unfold valueAt at found
    rw [found] at run
    refine ⟨q+traceDepth,?_⟩
    intro n hn
    obtain ⟨k,rfl⟩ := Nat.exists_eq_add_of_le' (show traceDepth ≤ n by omega)
    have ne : (x != invalid) = true := bne_iff_ne.mpr live
    dsimp only
    rw [trace_path _ _ _ _ _ _ h,show k+traceDepth = k+tracePrefix+1 from rfl,trace_step _ _ _ _ _ _ _ h]
    simp only [(run (k+tracePrefix) (by omega)).1,(run (k+traceTail) (by omega)).2,ne,ite_true,
      Option.bind_eq_bind,Option.bind_some]
    exact ⟨trivial,rfl⟩
  | @step s b p t n h miss rest ih =>
    obtain ⟨q,run⟩ := lookup_exact r.read (stampBlock s b) v p
    unfold valueAt at miss
    rw [miss] at run
    obtain ⟨u,more⟩ := ih
    refine ⟨q+u+traceDepth,?_⟩
    intro n hn
    obtain ⟨k,rfl⟩ := Nat.exists_eq_add_of_le' (show traceDepth ≤ n by omega)
    dsimp only
    rw [trace_path _ _ _ _ _ _ h,show k+traceDepth = k+tracePrefix+1 from rfl,trace_step _ _ _ _ _ _ _ h]
    simp only [(run (k+tracePrefix) (by omega)).1,(run (k+traceTail) (by omega)).2,bne_self_eq_false,
      Bool.false_eq_true,ite_false,Option.bind_eq_bind,Option.bind_some]
    exact ⟨(more (k+tracePrefix) (by omega)).1,(more k (by omega)).2⟩

def nextSearch (s : Ssa) := {s with generation := s.generation + 1}

def searchAt (r : SearchSeeds) (n : Nat) :=
  openSearch r.beginLookup (openG (readAt r.read n)) r.push r.param (traceAt r n) r.assign

theorem search_start (r : SearchSeeds) (n : Nat) (s : Ssa) (f : Func) (v ty b : UInt32) :
    searchAt r n s f v ty b = traceAt r (n+1) b f (nextSearch s) ty v := by
  rfl

abbrev searchEntryDepth : Nat := 2

theorem search_exact (r : SearchSeeds) (s : Ssa) (f : Func) (ty v x origin b : UInt32) {t : Ssa}
    {distance : Nat} (path : Reaches v x origin (nextSearch s) b t distance) :
    Stable (fun n => searchAt r n s f v ty b)
      (fun n => «Ssa::find_var$fuel» n s f v ty b) ((x,origin),pushed t x,f) := by
  obtain ⟨q,run⟩ := trace_exact r f ty v x origin path
  refine ⟨q+searchEntryDepth,?_⟩
  intro k hk
  obtain ⟨m,rfl⟩ := Nat.exists_eq_add_of_le' (show searchEntryDepth ≤ k by omega)
  constructor
  · exact (search_start r (m+searchEntryDepth) s f v ty b).trans (run _ (by omega)).1
  · simp only [«Ssa::find_var$fuel»,«$block_Ssa::find_var_0$fuel»]
    exact (run m (by omega)).2

-- Keep the last table doubling representable by a UInt64 index.
abbrev cacheBitLimit : Nat := 63

structure CacheSpace (s : Ssa) (n : Nat) : Prop where
  ready : ReadyTable s
  range : ∃ bits, bits + n < cacheBitLimit ∧ s.keys.size = 2^bits
  spare : n + 1 ≤ s.keys.count vacant

theorem cache_room {s t : Ssa} {n : Nat} {v b x : UInt32}
    (slots : CacheSpace s (n+1)) (saved : Defined s t v b x) :
    CacheSpace t n ∧ t.single = s.single ∧ t.added = s.added := by
  obtain ⟨bits,less,power⟩ := slots.range
  have size := slots.spare
  have ready := defined_again ⟨slots.ready,⟨bits,by unfold cacheBitLimit at less; omega,power⟩,by omega⟩ saved
  obtain ⟨old,p,pre,_,valid,rfl⟩ := saved.placed
  have capacity : n+1+1 ≤ s.keys.size := Nat.le_trans size Array.count_le_size
  have bound : n+1+1 ≤ old.keys.count vacant := by
    rcases pre.route with ⟨_,rfl⟩ | ⟨_,fresh⟩
    · exact size
    · have enough := fresh.full.vacancies
      rw [fresh.full.size] at enough
      omega
  have len := (set_lengths old (key v b) p x).1
  refine ⟨⟨ready,?_,?_⟩,?_⟩
  · rw [len]
    rcases pre.route with ⟨_,rfl⟩ | ⟨_,fresh⟩
    · exact ⟨bits,by omega,power⟩
    · exact ⟨bits+1,by omega,by rw [fresh.full.size,power,Nat.pow_succ]⟩
  · unfold install
    split
    · exact Nat.le_of_succ_le bound
    · simp only [Array.setIfInBounds,valid,dite_true,Array.count_set]
      split <;> split <;> omega
  · have kept : old.single = s.single ∧ old.added = s.added := by
      rcases pre.route with ⟨_,rfl⟩ | ⟨_,fresh⟩
      · exact ⟨rfl,rfl⟩
      · rw [fresh.kept]; exact ⟨rfl,rfl⟩
    unfold install
    split <;> exact kept

abbrev CacheLoop := UInt32 → UInt32 → UInt32 → Func → Ssa → UInt32 → Unit × Ssa × Func

def cacheAt (seed : CacheLoop) (table : TableSeeds) : Nat → CacheLoop
  | 0 => seed
  | n+1 => openLocal5 (cacheAt seed table n) (defineAt table n)

abbrev cachePrefix : Nat := 4
abbrev cacheDepth : Nat := cachePrefix + 1
abbrev cacheTail : Nat := 2

abbrev cacheStopDepth : Nat := 3

theorem cache_done (seed : CacheLoop) (table : TableSeeds) (s : Ssa) (f : Func) (v x origin : UInt32) :
    Stable (fun n => cacheAt seed table n x origin origin f s v)
      (fun n => «$block_Ssa::use_var_nonlocal_5$fuel» n x origin origin f s v) ((),s,f) := by
  refine ⟨cacheStopDepth,?_⟩
  intro n h
  obtain ⟨m,rfl⟩ := Nat.exists_eq_add_of_le' (show cacheStopDepth ≤ n by omega)
  simp only [cacheAt,openLocal5,«$block_Ssa::use_var_nonlocal_5$fuel»,
    «$block_Ssa::use_var_nonlocal_7$fuel»,«$block_Ssa::use_var_nonlocal_6$fuel»,beq_self_eq_true,ite_true]
  exact ⟨rfl,rfl⟩

theorem cache_step (seed : CacheLoop) (table : TableSeeds) (s t : Ssa) (f : Func)
    (v x b origin p : UInt32) (ne : b ≠ origin) (pred : parent s b = p) (valid : p ≠ invalid)
    (saved : Defined s t v b x) (save : Stable (fun n => defineAt table n s v x b)
      (fun n => «Ssa::def_var$fuel» n s v x b) ((),t))
    (out : Ssa)
    (next : Stable (fun n => cacheAt seed table n x origin p f t v)
      (fun n => «$block_Ssa::use_var_nonlocal_5$fuel» n x origin p f t v) ((),out,f)) :
    Stable (fun n => cacheAt seed table n x origin b f s v)
      (fun n => «$block_Ssa::use_var_nonlocal_5$fuel» n x origin b f s v) ((),out,f) := by
  obtain ⟨q,write⟩ := save
  obtain ⟨u,run⟩ := next
  refine ⟨q+u+cacheDepth,?_⟩
  intro k hk
  obtain ⟨m,rfl⟩ := Nat.exists_eq_add_of_le' (show cacheDepth ≤ k by omega)
  have diff := beq_eq_false_iff_ne.mpr ne
  have present := beq_eq_false_iff_ne.mpr valid
  unfold parent at pred
  constructor
  · rw [show m+cacheDepth = (m+cachePrefix)+1 from rfl]
    dsimp only
    rw [cacheAt]
    simp only [openLocal5,diff,missing_word,pred,present,Bool.false_eq_true,ite_false,
      (write (m+cachePrefix) (by omega)).1,saved.frame]
    exact (run (m+cachePrefix) (by omega)).1
  · simp only [«$block_Ssa::use_var_nonlocal_5$fuel»,«$block_Ssa::use_var_nonlocal_8$fuel»,
      «$block_Ssa::use_var_nonlocal_9$fuel»,«$block_Ssa::use_var_nonlocal_12$fuel»,
      «$block_Ssa::use_var_nonlocal_13$fuel»,diff,missing_word,pred,present,Bool.false_eq_true,
      ite_false,(write (m+cacheTail) (by omega)).2,saved.frame,Option.bind_eq_bind,Option.bind_some]
    exact (run m (by omega)).2

structure Cached (s t : Ssa) : Prop where
  calls : t.call_kind = s.call_kind
  results : t.results = s.results
  added : t.added = s.added

def Caches (seed : CacheLoop) (table : TableSeeds) (f : Func) (v x origin b : UInt32) (s : Ssa) :=
  ∃ out, Cached s out ∧ Stable (fun n => cacheAt seed table n x origin b f s v)
    (fun n => «$block_Ssa::use_var_nonlocal_5$fuel» n x origin b f s v) ((),out,f)

theorem cache_cons (seed : CacheLoop) (table : TableSeeds) (f : Func)
    (v x origin b p : UInt32) (s : Ssa) (n : Nat) (space : CacheSpace s (n+1))
    (valid : b ≠ invalid) (pred : parent s b = p) (live : p ≠ invalid)
    (next : ∀ t : Ssa, CacheSpace t n → t.single = s.single → Caches seed table f v x origin p t) :
    Caches seed table f v x origin b s := by
  by_cases e : b = origin
  · subst b
    exact ⟨s,⟨rfl,rfl,rfl⟩,cache_done seed table s f v x origin⟩
  obtain ⟨t,saved,write⟩ := define_read table s space.ready v x b valid
  obtain ⟨room,kept,added⟩ := cache_room space saved
  obtain ⟨out,h,run⟩ := next t room kept
  obtain ⟨calls,results⟩ := saved_stacks saved

  exact ⟨out,⟨h.calls.trans calls,h.results.trans results,h.added.trans added⟩,
    cache_step seed table s t f v x b origin p e pred live saved write out run⟩

theorem cache_exact (seed : CacheLoop) (table : TableSeeds) (f : Func) (v x origin : UInt32)
    {s t : Ssa} {b : UInt32} {n : Nat} (path : Reaches v x origin s b t n)
    (u : Ssa) (space : CacheSpace u n) (single : u.single = s.single) (valid : b ≠ invalid) :
    Caches seed table f v x origin b u := by
  induction path generalizing u with
  | hit h found live =>
    apply cache_cons seed table f _ _ _ _ _ _ _ space valid _ h.present
    · intro z _ _
      exact ⟨z,⟨rfl,rfl,rfl⟩,cache_done seed table z f v x origin⟩
    · unfold parent; rw [single]; exact h.atParent
  | step h miss rest ih =>
    apply cache_cons seed table f _ _ _ _ _ _ _ space valid _ h.present
    · intro z room same
      exact ih z room (same.trans single) h.present
    · unfold parent; rw [single]; exact h.atParent

theorem Reaches.frame {s t : Ssa} {v x origin b : UInt32} {n : Nat}
    (path : Reaches v x origin s b t n) :
    t.single = s.single ∧ t.keys = s.keys ∧ t.defs = s.defs ∧ t.used = s.used ∧
      t.results = s.results ∧ t.call_kind = s.call_kind ∧ t.added = s.added := by
  induction path with
  | hit => exact ⟨rfl,rfl,rfl,rfl,rfl,rfl,rfl⟩
  | step _ _ _ ih => exact ih

theorem CacheSpace.transfer {s t : Ssa} {n : Nat} (space : CacheSpace s n)
    (keys : t.keys = s.keys) (defs : t.defs = s.defs) (used : t.used = s.used) :
    CacheSpace t n := by
  have eq : capacity t = capacity s := by unfold capacity; rw [keys]
  have slot (p : UInt64) : slotKey t p = slotKey s p := by unfold slotKey; rw [keys]
  refine ⟨⟨⟨?_,?_,?_⟩,?_,?_⟩,?_,?_⟩
  · rw [defs,keys]; exact space.ready.shape.aligned
  · rw [keys]; exact space.ready.shape.power
  · rw [keys]; exact space.ready.shape.spare
  · intro p bound present
    rw [keys] at bound
    rw [slot] at present ⊢
    unfold find
    rw [eq,seek_keys keys]
    exact space.ready.indexed p bound present
  · unfold needsGrowth
    rw [used,eq,keys]
    exact space.ready.growth
  · rw [keys]; exact space.range
  · rw [keys]; exact space.spare

structure Remote where
  resolver : Resolver
  search : SearchSeeds
  table : TableSeeds

def Remote.atDepth (r : Remote) (n : Nat) : Resolver :=
  {r.resolver with
    search := searchAt r.search n
    assign := defineAt r.table n
    trace := cacheAt r.resolver.trace r.table n}

theorem remote_step (r : Remote) (s : Ssa) (f : Func) (v ty b : UInt32) (n : Nat)
    (here : openG (readAt r.resolver.read n) s v b = invalid) :
    checkHere (r.atDepth n) n s f v ty b =
      let a := searchAt r.search n s f v ty b
      cacheAt r.resolver.trace r.table (n+1) a.1.1 a.1.2 b a.2.2 a.2.1 v := by
  simp only [checkHere,Remote.atDepth,openLocal,here,missing_word,bne_self_eq_false,Bool.false_eq_true,ite_false]
  rfl

abbrev remoteReadTail : Nat := 2
abbrev remoteDepth : Nat := 4

theorem remote_path (s : Ssa) (f : Func) (v ty b : UInt32) (n : Nat)
    (here : «Ssa::get_def$fuel» (n+remoteReadTail) s v b = some invalid) :
    «Ssa::use_var_nonlocal$fuel» (m := Option) (n+remoteDepth) s f v ty b =
      (do let a ← «Ssa::find_var$fuel» n s f v ty b
          «$block_Ssa::use_var_nonlocal_5$fuel» n a.1.1 a.1.2 b a.2.2 a.2.1 v) := by
  simp only [«Ssa::use_var_nonlocal$fuel»,«$block_Ssa::use_var_nonlocal_0$fuel»,
    «$block_Ssa::use_var_nonlocal_2$fuel»,«$block_Ssa::use_var_nonlocal_3$fuel»,here,missing_word,
    bne_self_eq_false,Bool.false_eq_true,ite_false,Option.bind_eq_bind,Option.bind_some]

theorem remote_lookup (r : Remote) (s : Ssa) (f : Func) (v ty b x origin : UInt32)
    {t : Ssa} {distance : Nat} (valid : b ≠ invalid) (miss : valueAt s (key v b) = invalid)
    (path : Reaches v x origin (nextSearch s) b t distance) (space : CacheSpace s distance) :
    ∃ out, Cached (pushed s x) out ∧ Stable (fun n => checkHere (r.atDepth n) n s f v ty b)
      (fun n => «Ssa::use_var_nonlocal$fuel» n s f v ty b) ((),out,f) := by
  obtain ⟨p,get⟩ := lookup_exact r.resolver.read s v b
  unfold valueAt at miss
  rw [miss] at get
  obtain ⟨q,find⟩ := search_exact r.search s f ty v x origin b path
  obtain ⟨single,keys,defs,used,results,calls,added⟩ := path.frame
  have room : CacheSpace (pushed t x) distance := space.transfer keys defs used
  obtain ⟨out,kept,u,save⟩ := cache_exact r.resolver.trace r.table f v x origin path
    (pushed t x) room single valid
  refine ⟨out,⟨kept.calls.trans calls,kept.results.trans (congrArg (fun xs => Array.push xs x) results),kept.added.trans added⟩,
    p+q+u+remoteDepth,?_⟩
  intro n hn
  obtain ⟨k,rfl⟩ := Nat.exists_eq_add_of_le' (show remoteDepth ≤ n by omega)
  dsimp only
  rw [remote_step _ _ _ _ _ _ _ (get _ (by omega)).1,
    remote_path _ _ _ _ _ _ (get _ (by omega)).2]
  simp only [(find (k+remoteDepth) (by omega)).1,(find k (by omega)).2,Option.bind_eq_bind,Option.bind_some]
  exact ⟨(save (k+remoteDepth+1) (by omega)).1,(save k (by omega)).2⟩

abbrev popDepth : Nat := 5
abbrev fetchDepth : Nat := popDepth + 1

theorem remote_resolver (r : Remote) (s : Ssa) (f : Func) (v ty b x origin : UInt32)
    {t : Ssa} {distance : Nat} (valid : b ≠ invalid) (miss : valueAt s (key v b) = invalid)
    (path : Reaches v x origin (nextSearch s) b t distance) (space : CacheSpace s distance)
    (idle : s.call_kind.size = 0) (small : s.results.size < UInt64.size) :
    ∃ out, Cached s out ∧ Stable (fun n => lookupAt (r.atDepth n) n s f v ty b)
      (fun n => «Ssa::use_var$fuel» n s f v ty b) (x,out,f) := by
  obtain ⟨last,kept,q,run⟩ := remote_lookup r s f v ty b x origin valid miss path space
  let out := {last with results := s.results}
  have agree : last = pushed out x := by
    have eq : last.results = s.results.push x := kept.results
    unfold out pushed
    rw [← eq]
  have empty : out.call_kind.size = 0 := by
    change last.call_kind.size = 0
    rw [kept.calls]; exact idle
  rw [agree] at run
  refine ⟨out,⟨kept.calls,rfl,kept.added⟩,q+fetchDepth,?_⟩
  intro k h
  obtain ⟨m,rfl⟩ := Nat.exists_eq_add_of_le' (show fetchDepth ≤ k by omega)
  constructor
  · simp only [lookupAt,openFetch,(run (m+fetchDepth) (by omega)).1,
      (pop_local (r.atDepth (m+fetchDepth)) out f v ty x empty small (m+fetchDepth)).1]
    rfl
  · simp only [«Ssa::use_var$fuel»,(run (m+popDepth) (by omega)).2,Option.bind_eq_bind,Option.bind_some,
      (pop_local r.resolver out f v ty x empty small m).2]
    rfl

abbrev effectsTail : Nat := 4
abbrev lookupTail : Nat := 8
abbrev builderReadDepth : Nat := 12

theorem builder_remote (r : Remote) (b : Builder) (v ty x : UInt32)
    (ready : Ready b) (writable : Writable b)
    (idle : b.ssa.call_kind.size = 0) (small : b.ssa.results.size < UInt64.size)
    (declaredTy : b.var_types[(w v).toNat]? = some ty) (typed : ty ≠ invalid)
    (miss : valueAt b.ssa (key v b.position) = invalid)
    {t : Ssa} {distance : Nat} {origin : UInt32}
    (path : Reaches v x origin (nextSearch (cleared b.ssa)) b.position t distance)
    (space : CacheSpace b.ssa distance) :
    ∃ out, Cached (cleared b.ssa) out ∧
      Stable (fun n => readVar (r.atDepth n) n b v) (fun n => «Builder::use_var$fuel» n b v)
        (x,{ensure b with ssa := out}) := by
  obtain ⟨_,_,ssa,_⟩ := ensure_ready b writable ready
  obtain ⟨vars,pos⟩ := ensured_types b
  rw [← vars] at declaredTy
  have idle' : (cleared (ensure b).ssa).call_kind.size = 0 := by rw [ssa]; exact idle
  have small' : (cleared (ensure b).ssa).results.size < UInt64.size := by rw [ssa]; exact small
  rw [← ssa,← pos] at path miss
  rw [← ssa] at space
  have good := writable.position
  rw [← pos] at good
  rw [← cleared_read] at miss
  obtain ⟨p,enter⟩ := ensure_layout b writable r.resolver.status
  obtain ⟨out,hout,q,get⟩ := remote_resolver r _ (ensure b).f v ty _ x _ good miss path
    (space.transfer rfl rfl rfl) idle' small'
  have ok : «Option::unwrap_or» (some ty) invalid = ty := rfl
  have valid : (ty == invalid) = false := beq_eq_false_iff_ne.mpr typed
  refine ⟨out,by rw [ssa] at hout; exact hout,max p q+builderReadDepth,?_⟩
  intro k h
  obtain ⟨m,rfl⟩ := Nat.exists_eq_add_of_le' (show builderReadDepth ≤ k by omega)
  let last := {ensure b with ssa := out}
  have unchanged : settled last = last := by
    have e : out.added = Array.emptyWithCapacity 0 := hout.added
    show {ensure b with ssa := {out with added := Array.emptyWithCapacity 0}} = _
    rw [← e]
  have complete := (effects_none (r.atDepth (m+builderReadDepth)) (m+builderReadDepth) last).1
  have completeFuel := (effects_none r.resolver m last).2
  rw [unchanged] at complete completeFuel
  unfold last at complete completeFuel
  unfold cleared at get
  have status : (r.atDepth (m+builderReadDepth)).status = r.resolver.status := rfl
  constructor
  · simp only [readVar,openRead,status,no_error _ ready,(enter (m+builderReadDepth) (by omega)).1,
      Bool.not_true,declaredTy,missing_word,ok,valid,(get (m+builderReadDepth) (by omega)).1,
      complete,Bool.false_eq_true,ite_false]
    rfl
  · simp only [«Builder::use_var$fuel»,«$block_Builder::use_var_0$fuel»,
      «$block_Builder::use_var_2$fuel»,«$block_Builder::use_var_3$fuel»,
      «$block_Builder::use_var_6$fuel»,«$block_Builder::use_var_7$fuel»,
      «$block_Builder::use_var_10$fuel»,«$block_Builder::use_var_11$fuel»,
      no_error _ ready,(enter (m+lookupTail) (by omega)).2,Bool.not_true,declaredTy,missing_word,ok,valid,
      (get (m+effectsTail) (by omega)).2,completeFuel,Bool.false_eq_true,ite_false,
      Option.bind_eq_bind,Option.bind_some]
    rfl

def afterRemote (b : SessionBuilder) (out : Ssa) :=
  {b with raw := {ensure b.raw with ssa := out}}

theorem use_remote (r : Remote) (b : SessionBuilder) (v : Var) (x : Value) (ty : UInt32)
    (ready : Ready b.raw) (writable : Writable b.raw)
    (idle : b.raw.ssa.call_kind.size = 0) (small : b.raw.ssa.results.size < UInt64.size)
    (declared : b.raw.var_types[(w v.id).toNat]? = some ty) (typed : ty ≠ invalid)
    (miss : valueAt b.raw.ssa (key v.id b.raw.position) = invalid)
    {t : Ssa} {distance : Nat} {origin : UInt32}
    (path : Reaches v.id x.id origin (nextSearch (cleared b.raw.ssa)) b.raw.position t distance)
    (space : CacheSpace b.raw.ssa distance) :
    ∃ out, Cached (cleared b.raw.ssa) out ∧
      Stable (fun n => useAt (r.atDepth n) n b v)
        (fun n => «use_var$fuel» n b v) (x,afterRemote b out) := by
  obtain ⟨out,kept,q,run⟩ := builder_remote r b.raw v.id ty x.id ready writable idle small
    declared typed miss path space
  refine ⟨out,kept,q+1,?_⟩
  intro k h
  obtain ⟨m,rfl⟩ : ∃ m, k = m+1 := ⟨k-1,by omega⟩
  constructor
  · simp only [useAt,openUse,(run (m+1) (by omega)).1]
    rfl
  · simp only [«use_var$fuel»,(run m (by omega)).2,Option.bind_eq_bind,Option.bind_some]
    rfl

theorem stopped_search {v x origin b : UInt32} {s t : Ssa} {n : Nat}
    (stop : parent s b = invalid ∨ marked s b = s.generation) :
    ¬ Reaches v x origin s b t n := by
  have blocked (p : UInt32) (h : Hop s b p) : False :=
    stop.elim (fun dead => h.present (h.atParent.symm.trans dead)) h.fresh
  intro path
  cases path with
  | hit h => exact blocked _ h
  | step h => exact blocked _ h

theorem nearest_definition {v x origin b p y : UInt32} {s t : Ssa} {n : Nat}
    (path : Reaches v x origin s b t n) (edge : parent s b = p)
    (hit : valueAt (stampBlock s b) (key v p) = y) (live : y ≠ invalid) :
    n = 1 ∧ origin = p ∧ x = y := by
  cases path with
  | hit h found =>
    have same := h.atParent.symm.trans edge
    rw [← same] at hit
    exact ⟨rfl,same,found.symm.trans hit⟩
  | step h miss =>
    rw [← h.atParent.symm.trans edge] at hit
    exact False.elim (live (hit.symm.trans miss))

end Resumption.Vesper.Temporaries
