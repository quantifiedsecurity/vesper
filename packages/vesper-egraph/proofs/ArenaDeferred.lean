namespace Resumption.Vesper.Temporaries
open ResumeEquations Transfer

def pendingRow (s : Ssa) (b : UInt32) :=
  «Option::unwrap_or» s.undef[(w b).toNat]? no_list

def queuedRead (s : Ssa) (b v : UInt32) : Ssa :=
  let next := addPred s.undef_pool (pendingRow s b) v
  {s with undef := s.undef.setIfInBounds (w b).toNat next.1, undef_pool := next.2}

def deferRead (s : Ssa) (b v x : UInt32) := pushed (queuedRead s b v) x

abbrev deferTail : Nat := 2
abbrev deferDepth : Nat := deferTail + 1

theorem defer_step (s t : Ssa) (f g : Func) (v ty b x : UInt32)
    (absent : parent s b = invalid) (unsealed : «Ssa::is_sealed» s b = false)
    (stored : Defined s t v b x) (k : Nat)
    (param : «Func::append_param$fuel» (m := Option) (k+deferTail) f b ty = some (x,g))
    (assign : «Ssa::def_var$fuel» (m := Option) (k+deferTail) s v x b = some ((),t))
    (push : «list_push$fuel» (m := Option) (k+1) s.undef_pool (pendingRow s b) v =
      some (addPred s.undef_pool (pendingRow s b) v)) :
    «$block_Ssa::find_var_1$fuel» (m := Option) (k+deferDepth+deferTail) b f s ty v =
      some ((x,b),deferRead t b v x,g) := by
  have same : «Ssa::is_sealed» t b = false := by
    rw [← stored.frame]
    exact unsealed
  unfold parent at absent
  unfold pendingRow at push
  simp only [«$block_Ssa::find_var_1$fuel»,«$block_Ssa::find_var_3$fuel»,
    «$block_Ssa::find_var_2$fuel»,«$block_Ssa::find_var_16$fuel»,«$block_Ssa::find_var_17$fuel»,
    missing_word,absent,beq_self_eq_true,ite_true,param,assign,stored.frame,same,
    Bool.false_eq_true,ite_false,push,Option.bind_eq_bind,Option.bind_some]
  rw [← stored.frame]
  rfl

abbrev deferSearchDepth : Nat := deferDepth + deferTail + searchEntryDepth

theorem deferred_search (table : TableSeeds) (move : MovePreds) (s : Ssa) (f g : Func)
    (v ty b x : UInt32) (absent : parent s b = invalid)
    (unsealed : «Ssa::is_sealed» s b = false) (valid : b ≠ invalid)
    (ready : ReadyTable (nextSearch s))
    (param : ∃ q, ∀ k ≥ q, «Func::append_param$fuel» (m := Option) k f b ty = some (x,g)) :
    ∃ t, Defined (nextSearch s) t v b x ∧
      ∃ q, ∀ k ≥ q, «Ssa::find_var$fuel» (m := Option) k s f v ty b =
        some ((x,b),deferRead t b v x,g) := by
  obtain ⟨qp,append⟩ := param
  obtain ⟨t,stored,qd,assign⟩ := define_read table (nextSearch s) ready v x b valid
  obtain ⟨ql,push⟩ := list_exact move s.undef_pool (pendingRow s b) v
  refine ⟨t,stored,max qp (max qd ql)+deferSearchDepth,?_⟩
  intro k enough
  obtain ⟨m,rfl⟩ := Nat.exists_eq_add_of_le' (show deferSearchDepth ≤ k by omega)
  simp only [«Ssa::find_var$fuel»,«$block_Ssa::find_var_0$fuel»]
  exact defer_step (nextSearch s) t f g v ty b x absent unsealed stored m
    (append _ (by omega)) (assign _ (by omega)).2 (push (m+1) (by omega)).2

def firstDeferred (f : Func) (b ty : UInt32) : Func :=
  {f with
    blocks := f.blocks.setIfInBounds (w b).toNat (paramRow f 1)
    params := f.params.push (answerId f)
    vals := f.vals.push ⟨paramKind,b,0,ty⟩}

abbrev firstParamDepth : Nat := 4

theorem first_deferred (f : Func) (b ty : UInt32) (empty : «Func::blk» f b = no_block) :
    ∃ q, ∀ k ≥ q, «Func::append_param$fuel» (m := Option) k f b ty =
      some (answerId f,firstDeferred f b ty) := by
  refine ⟨firstParamDepth,?_⟩
  intro k enough
  obtain ⟨m,rfl⟩ := Nat.exists_eq_add_of_le' enough
  simp only [«Func::append_param$fuel»,«$block_Func::append_param_0$fuel»,empty]
  rfl

theorem deferred_resolver (r : Remote) (move : MovePreds) (s : Ssa) (f g : Func)
    (v ty b x : UInt32) (absent : parent s b = invalid)
    (unsealed : «Ssa::is_sealed» s b = false) (valid : b ≠ invalid)
    (ready : ReadyTable (nextSearch s)) (miss : valueAt s (key v b) = invalid)
    (idle : s.call_kind.size = 0) (small : s.results.size < UInt64.size)
    (param : ∃ q, ∀ k ≥ q, «Func::append_param$fuel» (m := Option) k f b ty = some (x,g)) :
    ∃ t, Defined (nextSearch s) t v b x ∧
      ∃ q, ∀ k ≥ q, «Ssa::use_var$fuel» (m := Option) k s f v ty b =
        some (x,queuedRead t b v,g) := by
  obtain ⟨p,get⟩ := lookup_exact r.resolver.read s v b
  unfold valueAt at miss
  rw [miss] at get
  obtain ⟨t,stored,q,find⟩ := deferred_search r.table move s f g v ty b x absent unsealed valid ready param
  obtain ⟨u,cache⟩ := cache_done r.resolver.trace r.table (deferRead t b v x) g v x b
  have empty : (queuedRead t b v).call_kind.size = 0 := by rw [← stored.frame]; exact idle
  have short : (queuedRead t b v).results.size < UInt64.size := by rw [← stored.frame]; exact small
  refine ⟨t,stored,p+q+u+remoteDepth+fetchDepth,?_⟩
  intro k enough
  obtain ⟨m,rfl⟩ := Nat.exists_eq_add_of_le' (show fetchDepth ≤ k by omega)
  have run : «Ssa::use_var_nonlocal$fuel» (m := Option) (m+popDepth) s f v ty b =
      some ((),pushed (queuedRead t b v) x,g) := by
    refine (remote_path s f v ty b (m+1) (get _ (by omega)).2).trans ?_
    simp only [find (m+1) (by omega),Option.bind_eq_bind,Option.bind_some]
    exact (cache (m+1) (by omega)).2
  simp only [«Ssa::use_var$fuel»,run,Option.bind_eq_bind,Option.bind_some,
    (pop_local r.resolver (queuedRead t b v) g v ty x empty short m).2]
  rfl

theorem queued_definition (s t : Ssa) (b v x : UInt32) (stored : Defined s t v b x)
    (row : (w b).toNat < s.undef.size)
    (room : s.undef_pool.size < 2^32) (count : (pendingRow s b).ln.toNat + 1 < 2^32)
    (valid : (pendingRow s b).ln ≠ 0 →
      (pendingRow s b).l0.toNat + (pendingRow s b).ln.toNat ≤ s.undef_pool.size) :
    let out := queuedRead t b v
    valueAt out (key v b) = x ∧
      PredSequence s.undef_pool (pendingRow s b) v (pendingRow out b,out.undef_pool) := by
  intro out
  constructor
  · have found : find out (key v b) = find t (key v b) := seek_keys (s := out) (t := t) rfl _ _ _ _
    refine Eq.trans ?_ stored.read
    rw [valueAt,valueAt,found]
    cases find t (key v b) <;> rfl
  have read : pendingRow out b = (addPred s.undef_pool (pendingRow s b) v).1 := by
    unfold out queuedRead
    rw [← stored.frame]
    simp only [pendingRow,Array.getElem?_setIfInBounds_self_of_lt row]
    rfl
  rw [read]
  unfold out queuedRead
  rw [← stored.frame]
  exact pred_add _ _ _ room count valid

theorem deferred_builder (r : Remote) (move : MovePreds) (b : Builder) (g : Func)
    (v ty x : UInt32) (ready : Ready b) (writable : Writable b)
    (idle : b.ssa.call_kind.size = 0) (small : b.ssa.results.size < UInt64.size)
    (declaredTy : b.var_types[(w v).toNat]? = some ty) (typed : ty ≠ invalid)
    (miss : valueAt b.ssa (key v b.position) = invalid)
    (absent : parent b.ssa b.position = invalid) (unsealed : «Ssa::is_sealed» b.ssa b.position = false)
    (table : ReadyTable (nextSearch (cleared b.ssa)))
    (param : ∃ q, ∀ k ≥ q, «Func::append_param$fuel» (m := Option) k (ensure b).f b.position ty = some (x,g)) :
    ∃ t, Defined (nextSearch (cleared b.ssa)) t v b.position x ∧
      ∃ q, ∀ k ≥ q, «Builder::use_var$fuel» (m := Option) k b v =
        some (x,{ensure b with f := g, ssa := queuedRead t b.position v}) := by
  obtain ⟨_,_,ssa,_⟩ := ensure_ready b writable ready
  obtain ⟨vars,pos⟩ := ensured_types b
  rw [← vars] at declaredTy
  obtain ⟨p,enter⟩ := ensure_layout b writable r.resolver.status
  obtain ⟨t,stored,q,get⟩ := deferred_resolver r move (cleared b.ssa) (ensure b).f g v ty b.position x
    absent unsealed writable.position table ((cleared_read _ _).trans miss) idle small param
  have ok : «Option::unwrap_or» (some ty) invalid = ty := rfl
  have valid : (ty == invalid) = false := beq_eq_false_iff_ne.mpr typed
  refine ⟨t,stored,max p q+builderReadDepth,?_⟩
  intro k h
  obtain ⟨m,rfl⟩ := Nat.exists_eq_add_of_le' (show builderReadDepth ≤ k by omega)
  let last := {ensure b with f := g, ssa := queuedRead t b.position v}
  have unchanged : settled last = last := by
    unfold last
    rw [← stored.frame]
    rfl
  have completeFuel := (effects_none r.resolver m last).2
  rw [unchanged] at completeFuel
  unfold last at completeFuel
  rw [← ssa,← pos] at get
  unfold cleared at get
  simp only [«Builder::use_var$fuel»,«$block_Builder::use_var_0$fuel»,
    «$block_Builder::use_var_2$fuel»,«$block_Builder::use_var_3$fuel»,
    «$block_Builder::use_var_6$fuel»,«$block_Builder::use_var_7$fuel»,
    «$block_Builder::use_var_10$fuel»,«$block_Builder::use_var_11$fuel»,
    no_error _ ready,(enter (m+lookupTail) (by omega)).2,Bool.not_true,declaredTy,missing_word,ok,valid,
    get (m+effectsTail) (by omega),Bool.false_eq_true,ite_false,
    Option.bind_eq_bind,Option.bind_some]
  rw [← pos] at completeFuel ⊢
  rw [completeFuel]
  rfl

end Resumption.Vesper.Temporaries

namespace Resumption.Vesper.Session
open Transfer Scalar Temporaries

def withDeferred (b : SessionBuilder) (t : Ssa) (v ty : UInt32) :=
  let start := ensure b.raw
  {b with raw := {start with f := growParams start.f b.raw.position ty,
                              ssa := queuedRead t b.raw.position v}}

theorem deferred_room (b : SessionBuilder) (t : Ssa) (v ty : UInt32) (n : Nat)
    (room : RoomFor b (n+1)) : RoomFor (withDeferred b t v ty) n := by
  obtain ⟨ready,write,_,results⟩ := ensure_ready b.raw room.writable room.ready
  obtain ⟨kept,insts,pos⟩ := ensured b.raw
  obtain ⟨_,_,inside,rows,vals,args,ends⟩ := room
  dsimp only [state] at inside rows vals args ends
  refine ⟨⟨ready.1,ready.2⟩,⟨write.position,write.openBlock,write.fits⟩,?_,?_,?_,?_,?_⟩
  all_goals simp only [state,withDeferred,growParams,installParam,Array.size_setIfInBounds,Array.size_push,
    pos,kept.blocks,insts,kept.vals,kept.args,results] <;> omega

theorem deferred_table (b : SessionBuilder) (t : Ssa) (v ty x : UInt32)
    (room : TwoSlots b.raw.ssa)
    (stored : Defined (nextSearch (cleared b.raw.ssa)) t v b.raw.position x) :
    ReadyTable (withDeferred b t v ty).raw.ssa := by
  have pre : TwoSlots (nextSearch (cleared b.raw.ssa)) :=
    ⟨⟨⟨room.ready.shape.aligned,room.ready.shape.power,room.ready.shape.spare⟩,
      same_index (s := b.raw.ssa) rfl room.ready.indexed,room.ready.growth⟩,room.range,room.spare⟩
  have post := defined_again pre stored
  exact ⟨⟨post.shape.aligned,post.shape.power,post.shape.spare⟩,same_index (s := t) rfl post.indexed,post.growth⟩

theorem deferred_live (b : SessionBuilder) (t : Ssa) (v ty : UInt32)
    (typed : ty ≠ invalid) (rows : RoomFor (withDeferred b t v ty) freshSpillRows) :
    Live (withDeferred b t v ty).raw (answerId (ensure b.raw).f) := by
  let f := (ensure b.raw).f
  have size : (f.vals.push ⟨paramKind,b.raw.position,(«Func::blk» f b.raw.position).pn,ty⟩).size + freshSpillRows ≤ invalid.toNat := rows.vals
  rw [Array.size_push] at size
  have index : (answerId f).toNat = f.vals.size := Transfer.narrow _ (by have := invalid.toNat_lt; omega)
  have valid : answerId f ≠ invalid := by
    intro bad
    rw [bad] at index
    omega
  refine ⟨⟨valid,?_⟩,?_⟩
  · change (answerId f).toNat < (f.vals.push ⟨paramKind,b.raw.position,(«Func::blk» f b.raw.position).pn,ty⟩).size
    rw [index,Array.size_push]
    omega
  · change «Func::value_type» (growParams f b.raw.position ty) (answerId f) ≠ invalid
    simp only [«Func::value_type»,«$block_Func::value_type_0»,«Func::val»,«$block_Func::val_0»,
      growParams,installParam,widen,index,Array.getElem?_push_size]
    exact typed

theorem deferred_spill (s : ParkSeeds) (seed : Scalar.Seeds) (r : Remote) (move : MovePreds)
    (body : Body) (b : SessionBuilder) (ptr : Ty) (index : UInt64) (ty : UInt32)
    (valid : index.toNat < body.addresses.size) (typed : ptr.code ≠ invalid)
    (space : RoomFor b (freshSpillRows+1))
    (idle : b.raw.ssa.call_kind.size = 0) (small : b.raw.ssa.results.size < UInt64.size)
    (unsealed : «Ssa::is_sealed» b.raw.ssa b.raw.position = false)
    (absent : parent b.raw.ssa b.raw.position = invalid)
    (table : TwoSlots b.raw.ssa) :
    let v := var_at body.locals index
    let x := Value.mk (answerId (ensure b.raw).f)
    b.raw.var_types[(w v.id).toNat]? = some ty → ty ≠ invalid →
    valueAt b.raw.ssa (key v.id b.raw.position) = invalid →
    b.raw.var_types.size < invalid.toNat → b.raw.f.slots.size < invalid.toNat →
    ∃ t, Defined (nextSearch (cleared b.raw.ssa)) t v.id b.raw.position x.id ∧
      let used := withDeferred b t v.id ty
      ∃ (state : SessionBuilder) (address : Var), address.id ≠ invalid ∧
        (spillAddress body index address).addresses[index.toNat]? = some address.id ∧
        state.raw.f.slots = used.raw.f.slots.push ⟨spillWidth (value_type used x).1,spillAlignShift⟩ ∧
        PreservesSources used.raw state.raw ∧ SpillRoom used state (spillCost used x) ∧
        ∃ bound, ∀ k ≥ bound, «Body::spill$fuel» (m := Option) k body b ptr index =
          some ((),spillAddress body index address,state) := by
  intro v x declared good miss names slots
  have pre : ReadyTable (nextSearch (cleared b.raw.ssa)) :=
    ⟨⟨table.ready.shape.aligned,table.ready.shape.power,table.ready.shape.spare⟩,
      same_index (s := b.raw.ssa) rfl table.ready.indexed,table.ready.growth⟩
  obtain ⟨t,stored,q,get⟩ := deferred_builder r move b.raw _ v.id ty x.id space.ready space.writable idle small
    declared good miss absent unsealed pre (append_params _ _ ty)
  refine ⟨t,stored,?_⟩
  intro used
  have rows := deferred_room b t v.id ty _ space
  have reserve := deferred_table b t v.id ty x.id table stored
  have input := source_input used x _ rows (Nat.le_refl _) (deferred_live b t v.id ty good rows) reserve
    (by change (ensure b.raw).var_types.size < _; rw [(ensured_types b.raw).1]; exact names)
  apply spill_after_read s seed body b ptr index x valid used _ typed input
    (by change (ensure b.raw).f.slots.size < _; rw [ensured_slots]; exact slots)
  refine ⟨q+1,?_⟩
  intro k high
  obtain ⟨j,rfl⟩ : ∃ j, k = j+1 := ⟨k-1,by omega⟩
  change «use_var$fuel» (m := Option) (j+1) b v = _
  simp only [«use_var$fuel»,get j (by omega),Option.bind_eq_bind,Option.bind_some]
  rfl

end Resumption.Vesper.Session
