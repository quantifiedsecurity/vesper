namespace Resumption.Vesper.Temporaries
open ResumeEquations Transfer

-- The local path leaves the remote search, all nonlocal work and all
-- back edges arbitrary. No choice of their answers can affect a hit.
structure Resolver where
  read : ReadLoop
  trace : UInt32 → UInt32 → UInt32 → Func → Ssa → UInt32 → Unit × Ssa × Func
  search : Ssa → Func → UInt32 → UInt32 → UInt32 → (UInt32 × UInt32) × Ssa × Func
  assign : Ssa → UInt32 → UInt32 → UInt32 → Unit × Ssa
  finish : Ssa → Func → UInt32 → UInt32 → UInt32 × Ssa × Func
  revisit : Func → Ssa → UInt32 → UInt32 → UInt32 × Ssa × Func
  effects : UInt64 → UInt64 → Builder → Unit × Builder
  status : StatusLoop

def checkHere (r : Resolver) (k : Nat) :=
  openLocal (openG (readAt r.read k)) r.trace r.search r.assign

def dispatch (r : Resolver) (k : Nat) :=
  openMachine r.finish (checkHere r k) r.revisit

def lookupAt (r : Resolver) (k : Nat) :=
  openFetch (checkHere r k) (dispatch r k)

def pushed (s : Ssa) (x : UInt32) := { s with results := s.results.push x }

theorem local_hit (r : Resolver) (s : Ssa) (f : Func) (v ty block x : UInt32)
    (hit : valueAt s (key v block) = x) (present : x ≠ invalid) :
    Stable (fun n => checkHere r n s f v ty block)
      (fun n => «Ssa::use_var_nonlocal$fuel» n s f v ty block) ((),pushed s x,f) := by
  obtain ⟨q,get⟩ := lookup_exact r.read s v block
  unfold valueAt at hit
  rw [hit] at get
  have live : (x != 4294967295) = true := bne_iff_ne.mpr present
  refine ⟨q+3,?_⟩
  intro k h
  obtain ⟨m,rfl⟩ : ∃ m, k = m+3 := ⟨k-3,by omega⟩
  constructor
  · simp only [checkHere,openLocal,(get (m+3) (by omega)).1,live]
    rfl
  · simp only [«Ssa::use_var_nonlocal$fuel»,«$block_Ssa::use_var_nonlocal_0$fuel»,
      «$block_Ssa::use_var_nonlocal_1$fuel»,(get (m+1) (by omega)).2,Option.bind_eq_bind,
      Option.bind_some,live]
    rfl

theorem read_last (xs : I) (x : UInt32) (small : xs.size < 2^64) :
    u32_at (xs.push x) ((xs.push x).size.toUInt64 - 1) = x := by
  have prev : (xs.size+1).toUInt64 - 1 = xs.size.toUInt64 := by
    rw [Nat.toUInt64,UInt64.ofNat_add,show UInt64.ofNat 1 = 1 from rfl,UInt64.add_sub_cancel]
  simp only [u32_at,«$block_u32_at_0»,Array.size_push,prev,
    show xs.size.toUInt64.toNat = xs.size from Nat.mod_eq_of_lt small,Array.getElem?_push_size]
  rfl

theorem pop_local (r : Resolver) (s : Ssa) (f : Func) (v ty x : UInt32)
    (idle : s.call_kind.size = 0) (small : s.results.size < 2^64) (k : Nat) :
    dispatch r k (pushed s x) f v ty = (x,s,f) ∧
    «Ssa::run_state_machine$fuel» (k+5) (pushed s x) f v ty = some (x,s,f) := by
  have endWork : (s.call_kind.size.toUInt64 == 0) = true := by rw [idle]; rfl
  have trim : (s.results.push x).extract 0 ((s.results.push x).size.toUInt64 - 1).toNat = s.results := by
    refine (Array.extract_eq_pop ?_).trans (Array.pop_push ..)
    rw [Array.size_push,Nat.toUInt64,UInt64.ofNat_add,show UInt64.ofNat 1 = 1 from rfl,
      UInt64.add_sub_cancel,Nat.add_sub_cancel]; exact Nat.mod_eq_of_lt small
  constructor
  · simp only [dispatch,openMachine,pushed,endWork,read_last s.results x small,trim]
    rfl
  · simp only [«Ssa::run_state_machine$fuel»,«$block_Ssa::run_state_machine_0$fuel»,
      «$block_Ssa::run_state_machine_1$fuel»,«$block_Ssa::run_state_machine_3$fuel»,
      «$block_Ssa::run_state_machine_2$fuel»,pushed,endWork,read_last s.results x small,trim]
    rfl

theorem local_resolver (r : Resolver) (s : Ssa) (f : Func) (v ty block x : UInt32)
    (idle : s.call_kind.size = 0) (small : s.results.size < 2^64)
    (hit : valueAt s (key v block) = x) (present : x ≠ invalid) :
    Stable (fun n => lookupAt r n s f v ty block)
      (fun n => «Ssa::use_var$fuel» n s f v ty block) (x,s,f) := by
  obtain ⟨q,here⟩ := local_hit r s f v ty block x hit present
  refine ⟨q+6,?_⟩
  intro k h
  obtain ⟨m,rfl⟩ : ∃ m, k = m+6 := ⟨k-6,by omega⟩
  constructor
  · simp only [lookupAt,openFetch,(here (m+6) (by omega)).1,
      (pop_local r s f v ty x idle small (m+6)).1]
    rfl
  · simp only [«Ssa::use_var$fuel»,(here (m+5) (by omega)).2,Option.bind_eq_bind,Option.bind_some,
      (pop_local r s f v ty x idle small m).2]
    rfl

def cleared (s : Ssa) := { s with added := Array.emptyWithCapacity 0 }

theorem cleared_read (s : Ssa) (k : UInt64) : valueAt (cleared s) k = valueAt s k := by
  have found : find (cleared s) k = find s k := seek_keys (s := cleared s) (t := s) rfl _ _ _ _
  rw [valueAt,valueAt,found]
  cases find s k <;> rfl

def settled (b : Builder) := { b with ssa := cleared b.ssa }

def effectsAt (r : Resolver) (k : Nat) := openEffects r.effects (openF (updateAt r.status k))

theorem effects_none (r : Resolver) (k : Nat) (b : Builder) :
    effectsAt r k (settled b) = ((),settled b) ∧
    «Builder::handle_side_effects$fuel» (k+4) (settled b) = some ((),settled b) := by
  exact ⟨rfl,rfl⟩

def readVar (r : Resolver) (k : Nat) :=
  openRead (effectsAt r k) (lookupAt r k) (openH (openF (updateAt r.status k)))

theorem marked_types (b : Builder) (id what : UInt32) (n : Nat) :
    (mark b id what n).var_types = b.var_types := by
  induction n generalizing b with
  | zero => rfl
  | succ n ih => exact ih (extraStatus b)

theorem ensured_types (b : Builder) :
    (ensure b).var_types = b.var_types ∧ (ensure b).position = b.position := by
  unfold ensure
  split
  · rw [markAt,marked_types,(mark_fields _ _ _ _).2.2.1]
    unfold inserted
    split <;> exact ⟨rfl,rfl⟩
  · exact ⟨rfl,rfl⟩

theorem builder_read (r : Resolver) (b : Builder) (v ty x : UInt32)
    (ready : Ready b) (writable : Writable b)
    (idle : b.ssa.call_kind.size = 0) (small : b.ssa.results.size < 2^64)
    (declaredTy : b.var_types[(w v).toNat]? = some ty) (typed : ty ≠ invalid)
    (hit : valueAt b.ssa (key v b.position) = x) (present : x ≠ invalid) :
    Stable (fun n => readVar r n b v) (fun n => «Builder::use_var$fuel» n b v)
      (x,settled (ensure b)) := by
  obtain ⟨_,_,ssa,_⟩ := ensure_ready b writable ready
  obtain ⟨vars,pos⟩ := ensured_types b
  rw [← vars] at declaredTy
  have idle' : (cleared (ensure b).ssa).call_kind.size = 0 := by rw [ssa]; exact idle
  have small' : (cleared (ensure b).ssa).results.size < 2^64 := by rw [ssa]; exact small
  have hit' : valueAt (cleared (ensure b).ssa) (key v (ensure b).position) = x := by
    rw [cleared_read,ssa,pos,hit]
  obtain ⟨p,enter⟩ := ensure_layout b writable r.status
  obtain ⟨q,get⟩ := local_resolver r _ (ensure b).f v ty _ x idle' small' hit' present
  have ok : «Option::unwrap_or» (some ty) (4294967295 : UInt32) = ty := rfl
  have valid : (ty == 4294967295) = false := beq_eq_false_iff_ne.mpr typed
  refine ⟨max p q+12,?_⟩
  intro k h
  obtain ⟨m,rfl⟩ : ∃ m, k = m+12 := ⟨k-12,by omega⟩
  have complete := (effects_none r (m+12) (ensure b)).1
  have completeFuel := (effects_none r m (ensure b)).2
  unfold settled cleared at complete completeFuel
  unfold cleared at get
  constructor
  · simp only [readVar,openRead,no_error _ ready,(enter (m+12) (by omega)).1,
      Bool.not_true,declaredTy,ok,valid,(get (m+12) (by omega)).1,
      complete,Bool.false_eq_true,ite_false]
    rfl
  · simp only [«Builder::use_var$fuel»,«$block_Builder::use_var_0$fuel»,
      «$block_Builder::use_var_2$fuel»,«$block_Builder::use_var_3$fuel»,
      «$block_Builder::use_var_6$fuel»,«$block_Builder::use_var_7$fuel»,
      «$block_Builder::use_var_10$fuel»,«$block_Builder::use_var_11$fuel»,
      no_error _ ready,(enter (m+8) (by omega)).2,Bool.not_true,declaredTy,ok,valid,
      (get (m+4) (by omega)).2,completeFuel,Bool.false_eq_true,ite_false,
      Option.bind_eq_bind,Option.bind_some]
    rfl

structure LocalName (b : Builder) (v x : UInt32) : Prop where
  ready : Ready b
  writable : Writable b
  idle : b.ssa.call_kind.size = 0
  stack : b.ssa.results.size < 2^64
  declared : ∃ ty, b.var_types[(w v).toNat]? = some ty ∧ ty ≠ invalid
  read : valueAt b.ssa (key v b.position) = x
  live : x ≠ invalid

def afterUse (b : SessionBuilder) := { b with raw := settled (ensure b.raw) }

theorem still_local (b : SessionBuilder) (v x : UInt32) (ok : LocalName b.raw v x) :
    LocalName (afterUse b).raw v x := by
  obtain ⟨ready,writable,ssa,_⟩ := ensure_ready b.raw ok.writable ok.ready
  obtain ⟨vars,pos⟩ := ensured_types b.raw
  refine ⟨⟨ready.1,ready.2⟩,⟨writable.position,writable.openBlock,writable.fits⟩,?_,?_,?_,?_,ok.live⟩
  · change (ensure b.raw).ssa.call_kind.size = 0
    rw [ssa,ok.idle]
  · change (ensure b.raw).ssa.results.size < 2^64
    rw [ssa]
    exact ok.stack
  · change ∃ ty, (ensure b.raw).var_types[(w v).toNat]? = some ty ∧ ty ≠ invalid
    rw [vars]
    exact ok.declared
  · change valueAt (cleared (ensure b.raw).ssa) (key v (ensure b.raw).position) = x
    rw [cleared_read,ssa,pos,ok.read]

def useAt (r : Resolver) (n : Nat) := openUse (readVar r n)

theorem use_local (r : Resolver) (b : SessionBuilder) (v : Var) (x : Value)
    (ok : LocalName b.raw v.id x.id) :
    Stable (fun n => useAt r n b v)
      (fun n => «use_var$fuel» n b v) (x,afterUse b) := by
  obtain ⟨ty,declared,valid⟩ := ok.declared
  obtain ⟨q,run⟩ := builder_read r b.raw v.id ty x.id ok.ready ok.writable
    ok.idle ok.stack declared valid ok.read ok.live
  refine ⟨q+1,?_⟩
  intro k h
  obtain ⟨m,rfl⟩ : ∃ m, k = m+1 := ⟨k-1,by omega⟩
  constructor
  · simp only [useAt,openUse,(run (m+1) (by omega)).1]
    rfl
  · simp only [«use_var$fuel»,(run m (by omega)).2,Option.bind_eq_bind,Option.bind_some]
    rfl

theorem saved_stacks {s out : Ssa} {var block val : UInt32}
    (stored : Defined s out var block val) :
    out.call_kind = s.call_kind ∧ out.results = s.results := by
  obtain ⟨t,slot,stage,_,_,rfl⟩ := stored.placed
  have same : t.call_kind = s.call_kind ∧ t.results = s.results := by
    rcases stage.route with ⟨_,rfl⟩ | ⟨_,grown⟩
    · exact ⟨rfl,rfl⟩
    · rw [grown.kept]
      exact ⟨rfl,rfl⟩
  unfold install
  split <;> exact same

def viaAPI (seed : TableSeeds) (r : Resolver) (b : SessionBuilder) (x y : Value) (n : Nat) :=
  let (fst,left) := tempAt seed b x n
  let (snd,right) := tempAt seed left y n
  let (lhs,a) := useAt r n right fst
  let (rhs,z) := useAt r n a snd
  (fst,snd,lhs,rhs,z)

noncomputable def viaFuel (b : SessionBuilder) (x y : Value) (n : Nat) :
    Option (Var × Var × Value × Value × SessionBuilder) := do
  let (fst,left) ← «temp$fuel» n b x
  let (snd,right) ← «temp$fuel» n left y
  let (lhs,a) ← «use_var$fuel» n right fst
  let (rhs,z) ← «use_var$fuel» n a snd
  pure (fst,snd,lhs,rhs,z)

theorem read_two (seed : TableSeeds) (resolver : Resolver) (b mid result : SessionBuilder)
    (fst snd : Var) (x y : Value)
    (a : Stable (tempAt seed b x) (fun k => «temp$fuel» k b x) (fst,mid))
    (e : Stable (tempAt seed mid y) (fun k => «temp$fuel» k mid y) (snd,result))
    (lhs : LocalName result.raw fst.id x.id) (rhs : LocalName result.raw snd.id y.id) :
    Stable (viaAPI seed resolver b x y) (viaFuel b x y) (fst,snd,x,y,afterUse (afterUse result)) := by
  obtain ⟨q,assignL⟩ := a
  obtain ⟨p,assignR⟩ := e
  obtain ⟨u,getL⟩ := use_local resolver result fst x lhs
  obtain ⟨v,getR⟩ := use_local resolver (afterUse result) snd y (still_local result _ _ rhs)
  refine ⟨max q (max p (max u v)),?_⟩
  intro k h
  obtain ⟨a,c⟩ := assignL k (by omega)
  obtain ⟨e,f⟩ := assignR k (by omega)
  obtain ⟨l,m⟩ := getL k (by omega)
  obtain ⟨r,n⟩ := getR k (by omega)
  simp only [viaAPI,viaFuel,a,c,e,f,l,m,r,n,Option.bind_eq_bind,Option.bind_some]
  exact ⟨trivial,rfl⟩

theorem after_metadata (b : SessionBuilder) :
    (afterUse b).raw.position = b.raw.position ∧ (afterUse b).helpers = b.helpers :=
  ⟨(ensured_types b.raw).2,rfl⟩

theorem two_accesses (seed : TableSeeds) (resolver : Resolver) (b mid result : SessionBuilder)
    (fst snd : Var) (x y : Value)
    (first : fst.id.toNat = b.raw.var_types.size)
    (second : snd.id.toNat = b.raw.var_types.size + 1)
    (diff : fst.id ≠ snd.id) (pos : result.raw.position = b.raw.position)
    (ctx : result.helpers = b.helpers)
    (a : Stable (tempAt seed b x) (fun k => «temp$fuel» k b x) (fst,mid))
    (e : Stable (tempAt seed mid y) (fun k => «temp$fuel» k mid y) (snd,result))
    (lhs : LocalName result.raw fst.id x.id) (rhs : LocalName result.raw snd.id y.id) :
    ∃ first second last, first.id.toNat = b.raw.var_types.size ∧ second.id.toNat = b.raw.var_types.size+1 ∧
      first.id ≠ second.id ∧ last.raw.position = b.raw.position ∧ last.helpers = b.helpers ∧
      LocalName last.raw first.id x.id ∧ LocalName last.raw second.id y.id ∧
      Stable (viaAPI seed resolver b x y) (viaFuel b x y) (first,second,x,y,last) := by
  let last := afterUse (afterUse result)
  have same : last.raw.position = b.raw.position :=
    (after_metadata (afterUse result)).1.trans ((after_metadata result).1.trans pos)
  have prior : last.helpers = b.helpers :=
    (after_metadata (afterUse result)).2.trans ((after_metadata result).2.trans ctx)
  exact ⟨fst,snd,last,first,second,diff,same,prior,
    still_local (afterUse result) _ _ (still_local result _ _ lhs),
    still_local (afterUse result) _ _ (still_local result _ _ rhs),
    read_two seed resolver b mid result fst snd x y a e lhs rhs⟩

theorem local_declarations (seed : TableSeeds) (b : SessionBuilder)
    (ready : Ready b.raw) (writable : Writable b.raw)
    (idle : b.raw.ssa.call_kind.size = 0) (stack : b.raw.ssa.results.size < 2^64)
    (small : b.raw.f.vals.size < 2^64)
    (table : TwoSlots b.raw.ssa) (room : b.raw.var_types.size+1 < invalid.toNat)
    (x y : Value) (left : Live b.raw x.id) (right : Live b.raw y.id) :
    ∃ (fst snd : Var) (mid result : SessionBuilder),
      fst.id.toNat = b.raw.var_types.size ∧ snd.id.toNat = b.raw.var_types.size+1 ∧
      fst.id ≠ snd.id ∧ result.raw.position = b.raw.position ∧ result.helpers = b.helpers ∧
      result.raw.f = b.raw.f ∧ mid.helpers = b.helpers ∧
      Stable (tempAt seed b x) (fun n => «temp$fuel» n b x) (fst,mid) ∧
      Stable (tempAt seed mid y) (fun n => «temp$fuel» n mid y) (snd,result) ∧
      LocalName result.raw fst.id x.id ∧ LocalName result.raw snd.id y.id := by
  have position := writable.position
  obtain ⟨t,saved,q,assignL⟩ := temp_stored seed b x ready small position table.ready (by omega) left
  let mid := writeTemp b x t
  have len : mid.raw.var_types.size = b.raw.var_types.size+1 := Array.size_push _
  have cap : mid.raw.var_types.size < invalid.toNat := by rw [len]; exact room
  obtain ⟨out,added,p,assignR⟩ := temp_stored seed mid y ready small position
    (defined_again table saved) cap ⟨right.valid,right.type⟩
  have first := (declaration b.raw («Func::value_type» b.raw.f x.id) ready (by omega)).2.1
  have second := (declaration mid.raw («Func::value_type» mid.raw.f y.id) ready cap).2.1
  rw [len] at second
  have diff : nextVar b.raw ≠ nextVar mid.raw := by intro eq; rw [eq] at first; omega
  have live : valueAt t (key (nextVar b.raw) b.raw.position) ≠ invalid := by rw [saved.read]; exact left.valid.1
  have firstRead := (added.keeps (nextVar b.raw) b.raw.position (.inl diff) live).trans saved.read
  have secondRead : valueAt out (key (nextVar mid.raw) b.raw.position) = y.id := added.read
  let result := writeTemp mid y out
  obtain ⟨k1,r1⟩ := saved_stacks saved
  obtain ⟨k2,r2⟩ := saved_stacks added
  change out.call_kind = t.call_kind at k2
  change out.results = t.results at r2
  have empty : result.raw.ssa.call_kind.size = 0 := by
    change out.call_kind.size = 0
    rw [k2,k1,idle]
  have fits : result.raw.ssa.results.size < 2^64 := by
    change out.results.size < 2^64
    rw [r2,r1]
    exact stack
  have canWrite : Writable result.raw := ⟨position,writable.openBlock,writable.fits⟩
  let fst : Var := ⟨nextVar b.raw⟩
  let snd : Var := ⟨nextVar mid.raw⟩
  have lhs : LocalName result.raw fst.id x.id := by
    refine ⟨ready,canWrite,empty,fits,⟨_,?_,left.type⟩,firstRead,left.valid.1⟩
    have inBounds : (w (nextVar b.raw)).toNat < mid.raw.var_types.size := by rw [widen,first,len]; omega
    change (mid.raw.var_types.push _)[(w (nextVar b.raw)).toNat]? = _
    rw [Array.getElem?_push,ite_eq_right (Nat.ne_of_lt inBounds)]
    exact (declaration b.raw («Func::value_type» b.raw.f x.id) ready (by omega)).2.2.2
  have rhs : LocalName result.raw snd.id y.id :=
    ⟨ready,canWrite,empty,fits,⟨_,(declaration mid.raw («Func::value_type» mid.raw.f y.id) ready cap).2.2.2,right.type⟩,secondRead,right.valid.1⟩
  exact ⟨fst,snd,mid,result,first,second,diff,rfl,rfl,rfl,rfl,⟨q,assignL⟩,⟨p,assignR⟩,lhs,rhs⟩

theorem resolved_pair (seed : TableSeeds) (resolver : Resolver) (b : SessionBuilder)
    (ready : Ready b.raw) (writable : Writable b.raw)
    (idle : b.raw.ssa.call_kind.size = 0) (stack : b.raw.ssa.results.size < 2^64)
    (small : b.raw.f.vals.size < 2^64)
    (table : TwoSlots b.raw.ssa) (room : b.raw.var_types.size+1 < invalid.toNat)
    (x y : Value) (left : Live b.raw x.id) (right : Live b.raw y.id) :
    ∃ first second last, first.id.toNat = b.raw.var_types.size ∧ second.id.toNat = b.raw.var_types.size+1 ∧
      first.id ≠ second.id ∧ last.raw.position = b.raw.position ∧ last.helpers = b.helpers ∧
      LocalName last.raw first.id x.id ∧ LocalName last.raw second.id y.id ∧
      Stable (viaAPI seed resolver b x y) (viaFuel b x y) (first,second,x,y,last) := by
  obtain ⟨fst,snd,mid,result,first,second,diff,pos,ctx,_,_,a,e,lhs,rhs⟩ :=
    local_declarations seed b ready writable idle stack small table room x y left right
  exact two_accesses seed resolver b mid result fst snd x y first second diff pos ctx a e lhs rhs

end Resumption.Vesper.Temporaries
