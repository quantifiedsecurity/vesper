namespace Resumption.Vesper.Session
open Transfer ResumeEquations Scalar Temporaries

-- The declaration, the current block's definition and the value type
-- survive independently of the capacity needed to read again.
structure SourceAt (b : Builder) (v id : UInt32) : Prop where
  declared : ∃ ty, b.var_types[(w v).toNat]? = some ty ∧ ty ≠ invalid
  read : valueAt b.ssa (key v b.position) = id
  live : Live b id

def PreservesSources (b c : Builder) := ∀ v id, SourceAt b v id → SourceAt c v id

theorem SpillFrame.sources {b c : Builder} (frame : SpillFrame b c) : PreservesSources b c := by
  intro v id src
  obtain ⟨live,same⟩ := frame.values id src.live.valid
  refine ⟨?_,?_,live,?_⟩
  · rw [frame.names]; exact src.declared
  · rw [frame.ssa,frame.position]; exact src.read
  · rw [same]; exact src.live.type

theorem read_sources (b : SessionBuilder) (ready : Ready b.raw) (write : Writable b.raw) :
    PreservesSources b.raw (afterUse b).raw := by
  intro v id src
  obtain ⟨_,_,ssa,_⟩ := ensure_ready b.raw write ready
  obtain ⟨vars,pos⟩ := ensured_types b.raw
  have same := (ensured b.raw).1.vals
  refine ⟨?_,?_,?_,?_⟩
  · change ∃ ty, (ensure b.raw).var_types[(w v).toNat]? = some ty ∧ ty ≠ invalid
    rw [vars]; exact src.declared
  · change valueAt (cleared (ensure b.raw).ssa) (key v (ensure b.raw).position) = id
    rw [cleared_read,ssa,pos,src.read]
  · change InRange id (ensure b.raw).f.vals.size
    rw [same]; exact src.live.valid
  · change «Func::value_type» (ensure b.raw).f id ≠ invalid
    simp only [«Func::value_type»,«$block_Func::value_type_0»,«Func::val»,«$block_Func::val_0»,same]
    exact src.live.type

theorem written_sources (b : SessionBuilder) (x : Value) (out : Ssa)
    (room : b.raw.var_types.size < invalid.toNat)
    (stored : Defined b.raw.ssa out (nextVar b.raw) b.raw.position x.id) :
    PreservesSources b.raw (writeTemp b x out).raw := by
  intro v id src
  obtain ⟨ty,atV,typed⟩ := src.declared
  have inside := (Array.getElem?_eq_some_iff.mp atV).choose
  have distinct : v ≠ nextVar b.raw := by
    intro eq
    rw [eq,widen,show (nextVar b.raw).toNat = b.raw.var_types.size from
      Transfer.narrow _ (Nat.lt_trans room invalid.toNat_lt)] at inside
    omega
  refine ⟨⟨ty,?_,typed⟩,?_,src.live.valid,src.live.type⟩
  · simp only [writeTemp,Temporaries.recorded,Temporaries.declared,Array.getElem?_push_lt inside]
    simpa only [Array.getElem?_eq_getElem inside] using atV
  · exact (stored.keeps v b.raw.position (Or.inl distinct)
      (by rw [src.read]; exact src.live.valid.1)).trans src.read

theorem store_frame (b : SessionBuilder) (ptr v : Value) (off : Int32)
    (room : Room b.raw storeOperands) :
    ConversionFrame b.raw (written b ptr v off plainFlags).2.raw storeOperands := by
  let state := (written b ptr v off plainFlags).2.raw
  have same : state.f.vals = b.raw.f.vals :=
    (record b.raw (storeRow off plainFlags) #[v.id,ptr.id] room).unchanged
  have spent : RowCost b.raw state storeOperands := by
    have cert := record b.raw (storeRow off plainFlags) #[v.id,ptr.id] room
    change RowCost b.raw (commit b.raw (storeRow off plainFlags) #[v.id,ptr.id]).2 storeOperands
    constructor
    · rw [cert.count]; unfold storeOperands; omega
    · rw [cert.unchanged]; omega
    · rw [cert.args,Array.size_append]; exact Nat.le_refl _
    · rw [cert.results]; omega
  refine ⟨?_,written_slots _ _ _ _,spent⟩
  refine ⟨(store_state b.raw v.id ptr.id off room plainFlags).1,
    (ensured_types (withArgs b.raw #[v.id,ptr.id])).1,
    (record b.raw (storeRow off plainFlags) #[v.id,ptr.id] room).position,?_⟩
  intro id valid
  change InRange id state.f.vals.size ∧ «Func::value_type» state.f id = _
  simp only [«Func::value_type»,«$block_Func::value_type_0»,«Func::val»,«$block_Func::val_0»,same]
  exact ⟨valid,trivial⟩

theorem SpillFrame.transport {b c : SessionBuilder} {x ptr : Value} {n m : Nat}
    (frame : SpillFrame b.raw c.raw) (ok : SpillInput ptr n (x,b))
    (cap : Capacity c.raw ptr.id m) : SpillInput ptr m (x,c) := by
  obtain ⟨live,typed⟩ := frame.values x.id ok.value.valid
  refine ⟨cap,?_,⟨live,?_⟩,?_,?_⟩ <;> dsimp only
  · rw [(frame.values ptr.id ok.space.context).2]; exact ok.pointer
  · rw [typed]; exact ok.value.type
  · rw [frame.ssa]; exact ok.table
  · rw [frame.names]; exact ok.names

theorem clear_input (s : ParkSeeds) (b : SessionBuilder) (ptr x : Value) (offset : UInt64)
    (n spare : Nat) (ok : SpillInput ptr (spare+n*clearCost) (x,b)) :
    SpillInput ptr spare (x,zeroStores ptr n offset b) ∧ ConversionFrame b.raw (zeroStores ptr n offset b).raw (n*clearCost) := by
  induction n generalizing offset b with
  | zero => exact ⟨ok.weaken (Nat.le_add_right _ _),ConversionFrame.same _⟩
  | succ n ih =>
    rw [Nat.succ_mul,← Nat.add_assoc] at ok
    let zero := made b ty_i64 0
    obtain ⟨_,_,rfl,space,_,_,_⟩ :=
      make_constant s b ptr (spare+n*clearCost+storeOperands) ty_i64 0 ok.space
    have room : Room b.raw 0 := {ok.space.space.toRoom with args := by have h := ok.space.args; dsimp only at h; omega}
    have first : ConversionFrame b.raw zero.2.raw 1 :=
      generated_frame b.raw _ _ _ (typed_one b.raw (constantRow ty_i64 0) ty_i64.code #[] room)
    have next : Room zero.2.raw storeOperands :=
      {space.space.toRoom with args := by have := space.args; unfold zero; omega}
    have second := store_frame zero.2 ptr zero.1 (Int32.ofInt (Int.ofNat offset.toNat)) next
    have mid := SpillFrame.transport (c := zero.2) first.toSpillFrame ok space
    have final := (zero_store s b ptr offset (spare+n*clearCost) ok.space).1
    obtain ⟨done,rest⟩ := ih (zeroStore b ptr offset) _ (SpillFrame.transport second.toSpillFrame mid final)
    rw [Nat.succ_mul,Nat.add_comm (n*clearCost)]
    exact ⟨done,(first.chain second).chain rest⟩

theorem slot_input (b : SessionBuilder) (x : Value) (n : Nat)
    (ok : SpillInput x n (x,b)) (slots : b.raw.f.slots.size < invalid.toNat) :
    let plan := planSlot b x
    plan.2.1.id ≠ invalid ∧
      plan.2.2.raw.f.slots[plan.2.1.id.toNat]? = some ⟨plan.1,spillAlignShift⟩ ∧
      SpillInput x n (x,plan.2.2) := by
  have good : «Builder::ok» b.raw = true := no_error _ ok.space.ready
  let ty := Ty.mk («Func::value_type» b.raw.f x.id)
  have alloc := spill_allocation b ty good slots
  simp only [planSlot,spill_type b x x n ok,commitRaw,slot_create,good,ite_true]
  simp only [slot_create,good,ite_true] at alloc
  have cap := ok.space
  exact ⟨alloc.1,alloc.2.2.1,
    ⟨⟨⟨cap.ready.1,cap.ready.2⟩,⟨cap.writable.position,cap.writable.openBlock,cap.writable.fits⟩,
      cap.inside,cap.context,cap.insts,cap.args,cap.vals,cap.results⟩,
      ok.pointer,⟨ok.value.valid,ok.value.type⟩,ok.table,ok.names⟩⟩

theorem address_input (s : Scalar.Seeds) (b : SessionBuilder) (x : Value) (ty : Ty)
    (slot : Slot) (n : Nat) (ok : SpillInput x (n+1) (x,b)) (valid : ty.code ≠ invalid) :
    ∃ ptr next, SpillInput ptr n (x,next) ∧ commitRaw b next = next ∧
      ConversionFrame b.raw next.raw 1 ∧
      ∃ bound, ∀ k ≥ bound,
        «ins_stack_addr$fuel» (m := Option) k b ty slot 0 = some (ptr,next) := by
  have room : Room b.raw 0 := by
    have h := ok.space.args
    dsimp only at h
    exact {ok.space.space.toRoom with args := by omega}
  obtain ⟨gen,q,run⟩ := address_generated s b ty slot 0 room
  let d := addressRow ty slot 0
  let out := oneAnswer (builtArgs b.raw d #[] ty.code)
  have frame := generated_frame b.raw d ty.code #[] gen
  have cap := address_capacity b.raw d ty.code x.id n out ok.space gen
  obtain ⟨live,typed⟩ := frame.values x.id ok.value.valid
  refine ⟨(combine b out).1,(combine b out).2,⟨cap.1,?_,⟨live,?_⟩,?_,?_⟩,rfl,frame,q,
    fun k hk => (run k hk).2⟩
  · change «Func::value_type» out.2.f out.1 ≠ invalid
    rw [gen.kind]; exact valid
  · change «Func::value_type» out.2.f x.id ≠ invalid
    rw [typed]; exact ok.value.type
  · change ReadyTable out.2.ssa
    rw [frame.ssa]; exact ok.table
  · change out.2.var_types.size < invalid.toNat
    rw [frame.names]; exact ok.names

abbrev spillTailCost := storeOperands + spillConversionCost

def spillCost (b : SessionBuilder) (x : Value) := spillTailCost + spillWords b x * clearCost + 1

theorem planned_slots (b : SessionBuilder) (x : Value) (n : Nat)
    (ok : SpillInput x n (x,b)) :
    (planSlot b x).2.2.raw.f.slots =
      b.raw.f.slots.push ⟨spillWidth (value_type b x).1,spillAlignShift⟩ := by
  have good : «Builder::ok» b.raw = true := no_error _ ok.space.ready
  simp only [planSlot,spill_type b x x n ok,commitRaw,slot_create,good,ite_true]
  rfl

-- A spill declares one pointer and consumes no more rows than its
-- instruction budget. Reserve enough initializer groups to cover both.
def SpillRoom (b c : SessionBuilder) (cost : Nat) :=
  ∀ n groups, cost ≤ initializerBudget * (groups+1) →
    RegisterRoom b (n+groups+1) → RegisterRoom c n

theorem restore_room (b mid : SessionBuilder) (v : Value) (out : Ssa) (cost : Nat)
    (frame : SpillFrame b.raw mid.raw) (spent : RowCost b.raw mid.raw cost)
    (cap : Capacity mid.raw v.id 0) (saved : Defined mid.raw.ssa out (nextVar mid.raw) mid.raw.position v.id) :
    SpillRoom b (writeTemp mid v out) cost := by
  intro n groups bound room
  obtain ⟨calls,stack⟩ := saved_stacks saved
  have reserved : Reserved mid.raw.ssa (n+1) := by
    rw [frame.ssa]
    have r := room.reserve
    have count := r.arithmetic
    exact {r with arithmetic := by omega}
  have size := room.names
  have openBlock := cap.writable
  refine ⟨⟨cap.ready,⟨openBlock.position,openBlock.openBlock,openBlock.fits⟩,cap.inside,
    ?_,?_,?_,?_⟩,?_,reserved_next reserved saved,?_,?_⟩
  · have h : b.raw.f.insts.size + (initializerBudget * (n+groups+1) + followingRows) ≤ invalid.toNat :=
      room.rows.insts
    change mid.raw.f.insts.size + _ ≤ _
    have := spent.insts
    unfold initializerBudget at *
    omega
  · have h : b.raw.f.vals.size + (initializerBudget * (n+groups+1) + followingRows) ≤ invalid.toNat :=
      room.rows.vals
    change mid.raw.f.vals.size + _ ≤ _
    have := spent.vals
    unfold initializerBudget at *
    omega
  · have h : b.raw.f.args.size + 2 * (initializerBudget * (n+groups+1) + followingRows) < 2^32 :=
      room.rows.args
    change mid.raw.f.args.size + _ < _
    have := spent.args
    unfold initializerBudget at *
    omega
  · have h : b.raw.f.results.size + (initializerBudget * (n+groups+1) + followingRows) ≤ 2^32 :=
      room.rows.results
    change mid.raw.f.results.size + _ ≤ _
    have := spent.results
    unfold initializerBudget at *
    omega
  · change (mid.raw.var_types.push _).size + n + 1 < _
    rw [Array.size_push,frame.names]
    omega
  · change out.call_kind.size = 0
    rw [calls,frame.ssa,room.idle]
  · change out.results.size < 2^64
    rw [stack,frame.ssa]; exact room.stack

theorem spill_after_read (s : ParkSeeds) (seed : Scalar.Seeds) (body : Body) (b : SessionBuilder)
    (ty : Ty) (key : UInt64) (x : Value) (valid : key.toNat < body.addresses.size)
    (used : SessionBuilder)
    (readable : ∃ u, ∀ k ≥ u, «use_var$fuel» (m := Option) k b (var_at body.locals key) = some (x,used)) (typed : ty.code ≠ invalid) :
    let ready := commitRaw b used
    SpillInput x (spillCost ready x) (x,ready) → ready.raw.f.slots.size < invalid.toNat →
    ∃ (state : SessionBuilder) (address : Var), address.id ≠ invalid ∧
      (spillAddress body key address).addresses[key.toNat]? = some address.id ∧
      state.raw.f.slots = ready.raw.f.slots.push ⟨spillWidth (value_type ready x).1,spillAlignShift⟩ ∧
      PreservesSources ready.raw state.raw ∧ SpillRoom ready state (spillCost ready x) ∧
      ∃ bound, ∀ k ≥ bound, «Body::spill$fuel» (m := Option) k body b ty key =
        some ((),spillAddress body key address,state) := by
  intro ready input slots
  let plan := planSlot ready x
  let words := spillWords ready x
  obtain ⟨u,read⟩ := readable
  obtain ⟨_,_,allocated⟩ := slot_input ready x _ input slots
  obtain ⟨ptr,next,start,same,slotsAfter,p,addr⟩ := address_input seed plan.2.2 x ty plan.2.1
    (spillTailCost+words*clearCost) allocated typed
  let cleared := zeroStores ptr words 0 next
  obtain ⟨_,_,q,clear⟩ := zero_stores s next ptr 0 words spillTailCost start.space
  obtain ⟨enough,clearFrame⟩ := clear_input s next ptr x 0 words spillTailCost start
  obtain ⟨out,ok,convertedSlots⟩ := conversion_ready seed.emit body key cleared ptr x enough
  obtain ⟨r,convert⟩ := ok.converted
  obtain ⟨saved,storedDef,t,publish⟩ := spill_published s seed.tables body cleared ptr x out.1 key out.2 valid
    ok.space ok.live ok.pointer ok.table ok.names
  let state := (written (commitRaw cleared out.2) ptr out.1 0 plainFlags).2
  let bound := max (max u p) (max q (max r t))
  have done (j : Nat) (hj : j ≥ bound) :=
    publish (j+8) (by unfold bound at hj; omega)
      (by rw [spill_conversion]; exact convert j (by unfold bound at hj; omega))
  obtain ⟨_,stored,fresh⟩ := done bound (Nat.le_refl _)
  refine ⟨writeTemp state ptr saved,⟨nextVar state.raw⟩,fresh,stored,?_,?_⟩
  · change state.raw.f.slots = _
    refine Eq.trans ((written_slots (commitRaw cleared out.2) ptr out.1 0).trans
      (convertedSlots.slots.trans ((cleared_slots ptr words 0 next).trans slotsAfter.slots))) ?_
    rw [show plan.2.2.raw.f.slots = _ from planned_slots ready x _ input]
  · have planFrame : SpillFrame ready.raw plan.2.2.raw := by
      have good := no_error _ input.space.ready
      simp only [plan,planSlot,spill_type ready x x _ input,commitRaw,slot_create,good,ite_true]
      exact ⟨rfl,rfl,rfl,fun _ h => ⟨h,rfl⟩⟩
    have room : Room out.2.raw storeOperands := by
      have h : out.2.raw.f.args.size + storeOperands + exitSlots < 2^32 := ok.space.args
      exact {ok.space.space.toRoom with args := by omega}
    have write := store_frame out.2 ptr out.1 0 room
    have path : SpillFrame ready.raw state.raw :=
      (((planFrame.chain slotsAfter.toSpillFrame).chain clearFrame.toSpillFrame).chain convertedSlots.toSpillFrame).chain write.toSpillFrame
    have capacity : state.raw.var_types.size < invalid.toNat := by rw [path.names]; exact input.names
    constructor
    · intro v id original
      exact written_sources state ptr saved capacity storedDef v id (path.sources v id original)
    refine ⟨?_,spillBudget (bound+8) ready x + 4,?_⟩
    · obtain ⟨cap,_,_⟩ := spill_store s body cleared ptr x out.1 key out.2 0 ok.space ok.live
      refine restore_room ready state ptr saved _ path ?_ cap storedDef
      have all := ((slotsAfter.cost.chain clearFrame.cost).chain convertedSlots.cost).chain write.cost
      have same : RowCost ready.raw plan.2.2.raw 0 := by
        have good := no_error _ input.space.ready
        simp only [plan,planSlot,spill_type ready x x _ input,commitRaw,slot_create,good,ite_true]
        constructor <;> exact Nat.le_refl _
      apply (same.chain all).weaken
      unfold spillCost spillTailCost words
      omega

    intro k hk
    obtain ⟨j,hj,rfl⟩ : ∃ j ≥ bound, k = spillBudget (j+8) ready x + 4 := by
      unfold spillBudget at *
      exact ⟨k - (8 + 3 + clearDepth (spillWords ready x) + 4),by omega,by omega⟩
    have fuel : bound ≤ spillBudget (j+8) ready x := by unfold spillBudget; omega
    have finish := done (j+3+clearDepth (spillWords ready x)) (by omega)
    have level : spillBudget (j+8) ready x = (j+3+clearDepth (spillWords ready x))+8 := by
      unfold spillBudget; omega
    unfold bound at hj fuel
    rw [spill_execution (j+8) body b ty key x ptr used next
      (read (spillBudget (j+8) ready x+2) (by omega))
      (addr (spillBudget (j+8) ready x) (by omega))]
    rw [same,clear (j+8+1) (by omega),Option.bind_some,level]
    exact finish.1

theorem local_spill_sources (s : ParkSeeds) (seed : Scalar.Seeds) (body : Body) (b : SessionBuilder)
    (ty : Ty) (key : UInt64) (x : Value) (valid : key.toNat < body.addresses.size)
    (source : LocalName b.raw (var_at body.locals key).id x.id) (typed : ty.code ≠ invalid) :
    let ready := commitRaw b (afterUse b)
    SpillInput x (spillCost ready x) (x,ready) → ready.raw.f.slots.size < invalid.toNat →
    ∃ (state : SessionBuilder) (address : Var), address.id ≠ invalid ∧
      (spillAddress body key address).addresses[key.toNat]? = some address.id ∧
      state.raw.f.slots = b.raw.f.slots.push ⟨spillWidth (value_type ready x).1,spillAlignShift⟩ ∧
      PreservesSources b.raw state.raw ∧ SpillRoom ready state (spillCost ready x) ∧
      ∃ bound, ∀ k ≥ bound, «Body::spill$fuel» (m := Option) k body b ty key =
        some ((),spillAddress body key address,state) := by
  intro ready input slots
  obtain ⟨u,read⟩ := use_local seed.resolver b (var_at body.locals key) x source
  obtain ⟨state,address,fresh,stored,descriptors,keeps,rest⟩ :=
    spill_after_read s seed body b ty key x valid (afterUse b) ⟨u,fun k hk => (read k hk).2⟩ typed input slots
  refine ⟨state,address,fresh,stored,?_,?_,rest⟩
  · exact descriptors.trans (congrArg (fun slots => slots.push ⟨spillWidth (value_type ready x).1,spillAlignShift⟩)
      (ensured_slots b.raw))
  · exact fun v id src => keeps v id (read_sources b source.ready source.writable v id src)

theorem local_spill_slots (s : ParkSeeds) (seed : Scalar.Seeds) (body : Body) (b : SessionBuilder)
    (ty : Ty) (key : UInt64) (x : Value) (valid : key.toNat < body.addresses.size)
    (source : LocalName b.raw (var_at body.locals key).id x.id) (typed : ty.code ≠ invalid) :
    let ready := commitRaw b (afterUse b)
    SpillInput x (spillCost ready x) (x,ready) → ready.raw.f.slots.size < invalid.toNat →
    ∃ (state : SessionBuilder) (address : Var), address.id ≠ invalid ∧
      (spillAddress body key address).addresses[key.toNat]? = some address.id ∧
      state.raw.f.slots = b.raw.f.slots.push ⟨spillWidth (value_type ready x).1,spillAlignShift⟩ ∧
      ∃ bound, ∀ k ≥ bound, «Body::spill$fuel» (m := Option) k body b ty key =
        some ((),spillAddress body key address,state) := by
  intro ready input slots
  obtain ⟨state,address,fresh,stored,desc,_,_,run⟩ :=
    local_spill_sources s seed body b ty key x valid source typed input slots
  exact ⟨state,address,fresh,stored,desc,run⟩

theorem local_spill_ready (s : ParkSeeds) (seed : Scalar.Seeds) (body : Body) (b : SessionBuilder)
    (ty : Ty) (key : UInt64) (x : Value) (valid : key.toNat < body.addresses.size)
    (source : LocalName b.raw (var_at body.locals key).id x.id) (typed : ty.code ≠ invalid) :
    let ready := commitRaw b (afterUse b)
    SpillInput x (spillCost ready x) (x,ready) → ready.raw.f.slots.size < invalid.toNat →
    ∃ (state : SessionBuilder) (address : Var), address.id ≠ invalid ∧
      (spillAddress body key address).addresses[key.toNat]? = some address.id ∧
      ∃ bound, ∀ k ≥ bound, «Body::spill$fuel» (m := Option) k body b ty key =
        some ((),spillAddress body key address,state) := by
  intro ready input slots
  obtain ⟨state, address, fresh, stored, _, run⟩ :=
    local_spill_slots s seed body b ty key x valid source typed input slots
  exact ⟨state, address, fresh, stored, run⟩

end Resumption.Vesper.Session
