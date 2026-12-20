namespace Resumption.Vesper.Session
open Transfer ResumeEquations Scalar Temporaries

theorem read_input (b : SessionBuilder) (x : Value) (n : Nat)
    (ok : SpillInput x n (x,b)) :
    let read := commitRaw b (afterUse b)
    SpillInput x n (x,read) ∧ read.raw.f.slots = b.raw.f.slots ∧
      (value_type read x).1 = (value_type b x).1 := by
  intro read
  have cap : Capacity b.raw x.id n := ok.space
  obtain ⟨ready,write,ssa,results⟩ := ensure_ready b.raw cap.writable cap.ready
  obtain ⟨saved,insts,pos⟩ := ensured b.raw
  have space : Capacity (ensure b.raw) x.id n := by
    refine ⟨ready,write,?_,?_,?_,?_,?_,?_⟩
    · rw [pos,saved.blocks]; exact cap.inside
    · rw [saved.vals]; exact cap.context
    · rw [insts]; exact cap.insts
    · rw [saved.args]; exact cap.args
    · rw [saved.vals]; exact cap.vals
    · rw [results]; exact cap.results
  have same : «Func::value_type» (ensure b.raw).f x.id = «Func::value_type» b.raw.f x.id := by
    simp only [«Func::value_type»,«$block_Func::value_type_0»,«Func::val»,«$block_Func::val_0»,saved.vals]
  have slots := ensured_slots b.raw
  have table : ReadyTable (cleared (ensure b.raw).ssa) := by
    rw [ssa]
    have t : ReadyTable b.raw.ssa := ok.table
    exact ⟨⟨t.shape.aligned,t.shape.power,t.shape.spare⟩,same_index (s := b.raw.ssa) rfl t.indexed,t.growth⟩
  have now : SpillInput x n (x,read) := by
    have typed : «Func::value_type» (ensure b.raw).f x.id ≠ invalid := by rw [same]; exact ok.value.type
    refine ⟨⟨⟨ready.1,ready.2⟩,⟨write.position,write.openBlock,write.fits⟩,space.inside,
      space.context,space.insts,space.args,space.vals,space.results⟩,
      typed,⟨space.context,typed⟩,table,?_⟩
    change (ensure b.raw).var_types.size < invalid.toNat
    rw [(ensured_types b.raw).1]; exact ok.names
  refine ⟨now,slots,?_⟩
  rw [spill_type read x x n now,spill_type b x x n ok]
  exact congrArg Ty.mk same

structure LocalWidths (body : Body) (n : Nat) : Prop where
  vars : body.locals.size = n
  addresses : body.addresses.size = n
  kinds : body.kinds.size = n

theorem finish_widths (body : Body) (n : Nat) (r : NestedLocalRow) (slot : UInt64)
    (fresh : Bool) (widths : LocalWidths body n) :
    LocalWidths (finishLocal body r slot fresh) n := by
  have tree (count : Nat) (i : UInt64) (state : Body) (ok : LocalWidths state n) :
      LocalWidths (copyTree r.rest r.treeStart count i state) n := by
    induction count generalizing i state with
    | zero => exact ok
    | succ count ih =>
      rw [copyTree]
      exact ih _ _ ⟨ok.vars,ok.addresses,ok.kinds⟩
  unfold finishLocal
  split
  · split
    · exact tree _ _ _ ⟨widths.vars,widths.addresses,widths.kinds⟩
    · exact ⟨widths.vars,widths.addresses,widths.kinds⟩
  · exact widths

-- A zeroed binding already carries the current SSA entry and its live
-- value. Bound the clearing cost by the widest slot the emitter requests.
abbrev freshSpillRows :=
  spillTailCost + spillWideBytes.toNat / spillWordBytes.toNat * clearCost + 1 + exitSlots

theorem source_input (b : SessionBuilder) (x : Value) (budget : Nat)
    (rows : RoomFor b budget) (room : freshSpillRows ≤ budget)
    (live : Live b.raw x.id) (table : ReadyTable b.raw.ssa) (names : b.raw.var_types.size < invalid.toNat) :
    SpillInput x (spillCost b x) (x,b) := by
  have count : spillWords b x ≤ spillWideBytes.toNat / spillWordBytes.toNat := by
    unfold spillWords spillWidth
    split <;> decide
  have cost : spillCost b x + exitSlots ≤ budget := by
    apply Nat.le_trans _ room
    unfold spillCost freshSpillRows
    have := Nat.mul_le_mul_right clearCost count
    omega
  refine ⟨⟨rows.ready,rows.writable,rows.inside,live.valid,?_,?_,?_,?_⟩,
    live.type,live,table,names⟩
  all_goals dsimp only
  · have h : b.raw.f.insts.size + budget ≤ invalid.toNat := rows.insts
    omega
  · have h : b.raw.f.args.size + 2 * budget < 2^32 := rows.args
    omega
  · have h : b.raw.f.vals.size + budget ≤ invalid.toNat := rows.vals
    unfold exitSlots at cost
    omega
  · have h : b.raw.f.results.size + budget ≤ 2^32 := rows.results
    unfold exitSlots at cost
    omega

theorem fresh_input {s : Scalar.Seeds} {b next : SessionBuilder} {lane : UInt64}
    {lanes : Nat} (step : RegisterStep s b next lane lanes)
    (room : freshSpillRows ≤ initializerBudget * lanes + followingRows) :
    ∃ x : Value, LocalName next.raw (nextVar b.raw) x.id ∧
      SpillInput x (spillCost next x) (x,next) := by
  obtain ⟨v,live,typed,saved⟩ := step.bound
  let x := Value.mk v
  have rows := step.ready.rows
  have name : LocalName next.raw (nextVar b.raw) x.id := by
    refine ⟨rows.ready,rows.writable,step.ready.idle,step.ready.stack,
      ⟨(lane_type lane).code,?_,typed⟩,?_,live.valid.1⟩
    · simp only [step.names,widen,step.fresh,Array.getElem?_push_size]
    · rw [step.pos]
      exact saved.read
  exact ⟨x,name,source_input next x _ rows room live step.ready.reserve.table (by have := step.ready.names; omega)⟩

def ScopeSources (body : Body) (b : SessionBuilder) : Prop :=
  ∀ v ∈ body.svar, ∃ id, SourceAt b.raw v id

theorem binding_sources {search : LocalSearch} {seed : Scalar.Seeds} {r : NestedLocalRow}
    {body : Body} {b : SessionBuilder} {lanes : Nat} {answer : BindingResult}
    (sources : ScopeSources body b)
    (space : (∀ j : Nat, j < body.snames.size → body.snames[j]? ≠ some r.name) →
      RegisterRoom b (lanes+1))
    (installed : InstalledBinding search seed r body b lanes answer) :
    ScopeSources answer.body answer.builder := by
  have binding := installed.binding
  split at binding
  · rename_i fresh
    have step := binding.2
    have room := space (installed.fresh.mp fresh)
    rw [binding.1]
    intro v atV
    change v ∈ body.svar.push (nextVar b.raw) at atV
    rcases Array.mem_push.mp atV with old | rfl
    · obtain ⟨id,src⟩ := sources v old
      have name : LocalName b.raw v id :=
        ⟨room.rows.ready,room.rows.writable,room.idle,room.stack,src.declared,src.read,src.live.valid.1⟩
      obtain ⟨next,live⟩ := step.preserve name src.live
      exact ⟨id,next.declared,next.read,live⟩
    · obtain ⟨id,live,typed,stored⟩ := step.bound
      refine ⟨id,⟨⟨(lane_type r.lane).code,?_,typed⟩,?_,live⟩⟩
      · simp only [step.names,widen,step.fresh,Array.getElem?_push_size]
      · rw [step.pos]; exact stored.read
  · rw [binding.1,binding.2]
    unfold reusedBinding
    split <;> exact sources

-- Only unpromoted slots without a home can enter the spill read.
def SpillSources (body : Body) (b : SessionBuilder) : Prop :=
  ∀ slot : UInt64, slot.toNat < body.svar.size → at64 body.sreg slot = 0 →
    at32 body.saddr slot = invalid → ∃ id, SourceAt b.raw (at32 body.svar slot) id

theorem binding_spill_sources {search : LocalSearch} {seed : Scalar.Seeds} {r : NestedLocalRow}
    {body : Body} {b : SessionBuilder} {lanes : Nat} {answer : BindingResult}
    (sources : SpillSources body b)
    (space : (∀ j : Nat, j < body.snames.size → body.snames[j]? ≠ some r.name) →
      RegisterRoom b (lanes+1))
    (installed : InstalledBinding search seed r body b lanes answer) :
    SpillSources answer.body answer.builder := by
  have binding := installed.binding
  split at binding
  · rename_i fresh
    have step := binding.2
    have room := space (installed.fresh.mp fresh)
    rw [binding.1]
    intro slot atV reg addr
    simp only [zeroBinding,localBinding,slotBody,Array.size_push] at atV reg addr ⊢
    by_cases old : slot.toNat < body.svar.size
    · have registers : slot.toNat < body.sreg.size := by
        have := installed.scope.registers
        rw [binding.1] at this
        simp only [zeroBinding,localBinding,slotBody,Array.size_push] at this
        omega
      have addresses : slot.toNat < body.saddr.size := by
        have := installed.scope.slots
        rw [binding.1] at this
        simp only [zeroBinding,localBinding,slotBody,Array.size_push] at this
        omega
      have keep32 (xs : Array UInt32) (x : UInt32) (inside : slot.toNat < xs.size) :
          at32 (xs.push x) slot = at32 xs slot := by
        simp only [at32,«$block_at32_0»,Array.getElem?_push_lt inside,Array.getElem?_eq_getElem inside]
      have keep64 (x : UInt64) : at64 (body.sreg.push x) slot = at64 body.sreg slot := by
        simp only [at64,«$block_at64_0»,Array.getElem?_push_lt registers,Array.getElem?_eq_getElem registers]
      rw [keep64] at reg
      rw [keep32 _ _ addresses] at addr
      rw [keep32 _ _ old]
      obtain ⟨id,src⟩ := sources slot old reg addr
      have name : LocalName b.raw (at32 body.svar slot) id :=
        ⟨room.rows.ready,room.rows.writable,room.idle,room.stack,src.declared,src.read,src.live.valid.1⟩
      obtain ⟨next,live⟩ := step.preserve name src.live
      exact ⟨id,next.declared,next.read,live⟩
    · have endSlot : slot.toNat = body.svar.size := by omega
      have freshId : at32 (body.svar.push (nextVar b.raw)) slot = nextVar b.raw := by
        simp only [at32,«$block_at32_0»,endSlot,Array.getElem?_push_size]
        rfl
      rw [freshId]
      obtain ⟨id,live,typed,stored⟩ := step.bound
      refine ⟨id,⟨⟨(lane_type r.lane).code,?_,typed⟩,?_,live⟩⟩
      · simp only [step.names,widen,step.fresh,Array.getElem?_push_size]
      · rw [step.pos]; exact stored.read
  · rw [binding.1,binding.2]
    unfold reusedBinding
    split
    · intro slot atV reg addr
      apply sources slot atV _ addr
      by_cases eq : answer.slot.toNat = slot.toNat
      · have live : answer.slot.toNat < body.sreg.size := by
          have := installed.scope.registers
          rw [binding.1] at this
          unfold reusedBinding at this
          split at this <;> simp only [Array.size_setIfInBounds] at this <;>
            (change slot.toNat < body.svar.size at atV; omega)
        simp only [at64,«$block_at64_0»,← eq,Array.getElem?_setIfInBounds_self_of_lt live] at reg
        contradiction
      · simp only [at64,«$block_at64_0»,Array.getElem?_setIfInBounds_ne eq] at reg
        exact reg
    · exact sources

structure ReuseSpace (b : SessionBuilder) : Prop where
  rows : RoomFor b freshSpillRows
  idle : b.raw.ssa.call_kind.size = 0
  stack : b.raw.ssa.results.size < 2^64
  table : ReadyTable b.raw.ssa
  names : b.raw.var_types.size < invalid.toNat

theorem reuse_input (body : Body) (b : SessionBuilder) (slot : UInt64)
    (valid : slot.toNat < body.svar.size) (sources : SpillSources body b)
    (reg : at64 body.sreg slot = 0) (addr : at32 body.saddr slot = invalid) (ok : ReuseSpace b) :
    ∃ x : Value, LocalName b.raw (at32 body.svar slot) x.id ∧
      SpillInput x (spillCost b x) (x,b) := by
  have found : at32 body.svar slot = body.svar[slot.toNat] := by
    simp only [at32,«$block_at32_0»,Array.getElem?_eq_getElem valid]
    rfl
  obtain ⟨id,src⟩ := sources slot valid reg addr
  rw [found] at src ⊢
  let x := Value.mk id
  have name : LocalName b.raw body.svar[slot.toNat] x.id :=
    ⟨ok.rows.ready,ok.rows.writable,ok.idle,ok.stack,src.declared,src.read,src.live.valid.1⟩
  exact ⟨x,name,source_input b x freshSpillRows ok.rows (Nat.le_refl _) src.live ok.table ok.names⟩

-- Each emitted graph starts with fresh local arrays. A row requiring a
-- spill reads the variable of the chosen slot at the just-appended index.
def RowResources (r : NestedLocalRow) (answer : BindingResult) (lanes : Nat) : Prop :=
  needsSpill answer.body r answer.slot = true →
    if answer.fresh then freshSpillRows ≤ initializerBudget * lanes + followingRows
    else ReuseSpace answer.builder

def localDescriptor (ty : Ty) : SlotData := ⟨spillWidth ty,spillAlignShift⟩

def SlotGrowth (b : SessionBuilder) (n : Nat) (last : SessionBuilder) : Prop :=
  ∃ types : Array Ty, types.size ≤ n ∧
    last.raw.f.slots = b.raw.f.slots ++ types.map localDescriptor

theorem SlotGrowth.chain {b mid last : SessionBuilder} {n : Nat}
    (head : SlotGrowth b 1 mid) (tail : SlotGrowth mid n last) :
    SlotGrowth b (n+1) last := by
  obtain ⟨xs,left,first⟩ := head
  obtain ⟨ys,right,second⟩ := tail
  refine ⟨xs ++ ys,by rw [Array.size_append]; omega,?_⟩
  rw [second,first,Array.map_append,Array.append_assoc]

-- RegisterRoom counts initializer groups. Round up the widest spill
-- and reserve a separate group for a possible new binding.
abbrev spillGroups := (freshSpillRows + initializerBudget - 1) / initializerBudget
abbrev localGroups := spillGroups + 1

def RemainingRoom (b out : SessionBuilder) : Prop :=
  ∀ n, RegisterRoom b (n+spillGroups) → RegisterRoom out n

theorem reduce_room {b : SessionBuilder} {n m : Nat} (room : RegisterRoom b n) (le : m ≤ n) :
    RegisterRoom b m := by
  have names := room.names
  have r := room.reserve
  have count := r.arithmetic
  obtain ⟨ready,writable,inside,insts,vals,args,results⟩ := room.rows
  refine ⟨⟨ready,writable,inside,?_,?_,?_,?_⟩,by omega,{r with arithmetic := by omega},
    room.idle,room.stack⟩ <;> unfold initializerBudget at * <;> omega

theorem read_room {b : SessionBuilder} {n : Nat} (room : RegisterRoom b n) :
    RegisterRoom (commitRaw b (afterUse b)) n := by
  obtain ⟨ready,write,ssa,results⟩ := ensure_ready b.raw room.rows.writable room.rows.ready
  obtain ⟨saved,insts,pos⟩ := ensured b.raw
  obtain ⟨_,_,inside,count,vals,args,limit⟩ := room.rows
  simp only [state] at inside count vals args limit
  refine ⟨⟨⟨ready.1,ready.2⟩,⟨write.position,write.openBlock,write.fits⟩,?_,?_,?_,?_,?_⟩,
    ?_,?_,?_,?_⟩
  · change (ensure b.raw).position.toNat < (ensure b.raw).f.blocks.size
    rw [pos,saved.blocks]; exact inside
  · change (ensure b.raw).f.insts.size + _ ≤ _
    rw [insts]; exact count
  · change (ensure b.raw).f.vals.size + _ ≤ _
    rw [saved.vals]; exact vals
  · change (ensure b.raw).f.args.size + _ < _
    rw [saved.args]; exact args
  · change (ensure b.raw).f.results.size + _ ≤ _
    rw [results]; exact limit
  · change (ensure b.raw).var_types.size + n + 1 < _
    rw [(ensured_types b.raw).1]; exact room.names
  · change Reserved (cleared (ensure b.raw).ssa) n
    rw [ssa]
    have r := room.reserve
    have t := r.table
    exact ⟨⟨⟨t.shape.aligned,t.shape.power,t.shape.spare⟩,same_index (s := b.raw.ssa) rfl t.indexed,t.growth⟩,
      r.bounded,r.enough,r.arithmetic,r.vacantSlots,r.balance⟩
  · change (ensure b.raw).ssa.call_kind.size = 0
    rw [ssa,room.idle]
  · change (ensure b.raw).ssa.results.size < 2^64
    rw [ssa]; exact room.stack

theorem remaining_spill (b out : SessionBuilder) (x : Value)
    (cost : SpillRoom (commitRaw b (afterUse b)) out (spillCost (commitRaw b (afterUse b)) x)) :
    RemainingRoom b out := by
  intro n room
  apply cost n (spillGroups-1)
  · unfold spillCost spillWords spillWidth
    split <;> decide
  · rw [Nat.add_assoc,show spillGroups-1+1 = spillGroups by decide]
    exact read_room room

theorem row_ready (s : ParkSeeds) (seed : Scalar.Seeds) (r : NestedLocalRow)
    (answer : BindingResult) (widths : LocalWidths answer.body r.key.toNat)
    {search : LocalSearch} {body : Body} {b : SessionBuilder} {lanes : Nat}
    (installed : InstalledBinding search seed r body b lanes answer)
    (sources : SpillSources answer.body answer.builder)
    (typed : r.ptr.code ≠ invalid) (capacity : b.raw.f.slots.size < invalid.toNat)
    (ok : RowResources r answer lanes) :
    ∃ out : SpillResult, LocalWidths out.2.1 (r.key.toNat+1) ∧ SlotGrowth b 1 out.2.2 ∧
      PreservesSources answer.builder.raw out.2.2.raw ∧ RemainingRoom answer.builder out.2.2 ∧
      ∃ bound, ∀ k ≥ bound, spillFuel k r answer.slot answer.body answer.builder = some out := by
  have before : answer.builder.raw.f.slots = b.raw.f.slots := by
    have binding := installed.binding
    split at binding
    · exact binding.2.slots
    · rw [binding.2]
  let ext := appendLocal answer.body r answer.slot
  have pos := widths.vars.symm
  have idx := widths.addresses.symm
  have pushed : LocalWidths ext (r.key.toNat+1) := by
    constructor <;> simp only [ext,appendLocal,Array.size_push,widths.vars,widths.addresses,widths.kinds]
  by_cases need : needsSpill answer.body r answer.slot = true
  · have resources := ok need
    have slots : answer.builder.raw.f.slots.size < invalid.toNat := by rw [before]; exact capacity
    have sourceReady : ∃ x : Value,
        LocalName answer.builder.raw (at32 answer.body.svar answer.slot) x.id ∧
        SpillInput x (spillCost answer.builder x) (x,answer.builder) := by
      split at resources
      · rename_i fresh
        have binding := installed.binding
        simp only [fresh,ite_true] at binding
        have fits := installed.scope.width
        simp only [binding.1,zeroBinding,localBinding,slotBody,Array.size_push] at fits
        have idx : answer.slot.toNat = body.svar.size := by
          rw [installed.newSlot fresh]
          exact Nat.mod_eq_of_lt (by omega)
        have localId : at32 answer.body.svar answer.slot = nextVar b.raw := by
          simp only [binding.1,zeroBinding,localBinding,slotBody,at32,«$block_at32_0»,idx,
            Array.getElem?_push_size]
          rfl
        rw [localId]
        exact fresh_input binding.2 resources
      · simp only [needsSpill,Bool.and_eq_true,beq_iff_eq] at need
        exact reuse_input _ _ _ installed.live sources need.1.2 need.2 resources
    obtain ⟨x,source,input⟩ := sourceReady
    have variableAt : (var_at ext.locals r.key).id = at32 answer.body.svar answer.slot := by
      change at32 (answer.body.locals.push (at32 answer.body.svar answer.slot)) r.key = _
      simp only [at32,«$block_at32_0»,pos,Array.getElem?_push_size]
      rfl
    have valid : r.key.toNat < ext.addresses.size := by
      simp only [ext,appendLocal,Array.size_push,idx,Nat.lt_succ_self]
    rw [← variableAt] at source
    obtain ⟨ready,count,ty⟩ := read_input answer.builder x _ input
    let next := commitRaw answer.builder (afterUse answer.builder)
    have cost : spillCost next x = spillCost answer.builder x := by
      unfold spillCost spillWords
      rw [ty]
    obtain ⟨state,address,_,_,descriptor,keeps,budget,bound,run⟩ :=
      local_spill_sources s seed ext answer.builder r.ptr r.key x valid source typed
        (by rw [cost]; exact ready) (by rw [count]; exact slots)
    refine ⟨commitSpill ext answer.builder r answer.slot ((),spillAddress ext r.key address,state),
      ⟨pushed.vars,?_,pushed.kinds⟩,?_,keeps,?_,bound,?_⟩
    · simp only [commitSpill,spillAddress,Array.size_setIfInBounds,pushed.addresses]
    · refine ⟨#[(value_type next x).1],Nat.le_refl _,?_⟩
      change state.raw.f.slots = _
      simp only [descriptor,before,Array.map_singleton,Array.append_singleton,localDescriptor,next]
    · intro n room
      have tail := remaining_spill answer.builder state x budget n room
      exact ⟨tail.rows,tail.names,tail.reserve,tail.idle,tail.stack⟩
    intro k hk
    simp only [spillFuel,need,ite_true,show appendLocal answer.body r answer.slot = ext from rfl,run k hk]
    rfl
  · refine ⟨((),ext,answer.builder),pushed,⟨#[],Nat.zero_le _,?_⟩,fun _ _ h => h,
      fun _ h => reduce_room h (Nat.le_add_right _ _),0,?_⟩
    · simpa using before
    intro k _
    simp only [spillFuel,need,Bool.false_eq_true,ite_false,ext]

-- The tail needs resources for each reachable state. No row is assumed
-- to return a result, even for the first spill of a fresh variable.
def GraphResources (search : LocalSearch) (seed : Scalar.Seeds) (ptr : Ty) (stop : UInt64) :
    Nat → UInt64 → U → Words → Body → SessionBuilder → Prop
  | 0, _, _, _, _, _ => True
  | n+1, i, names, w, body, b =>
    let r := decodedLocal i stop ptr names w
    ∃ lanes,
      ((∀ j : Nat, j < body.snames.size → body.snames[j]? ≠ some («Words::next» w).1) →
        RegisterRoom b (lanes+1)) ∧
      ∀ answer, InstalledBinding search seed r body b lanes answer →
        RowResources r answer lanes ∧
        ∀ out k, spillFuel k r answer.slot answer.body answer.builder = some out →
          RemainingRoom answer.builder out.2.2 →
          GraphResources search seed ptr stop n (i+1) r.names r.rest
            (finishLocal out.2.1 r answer.slot answer.fresh) out.2.2

theorem initial_resources (search : LocalSearch) (seed : Scalar.Seeds) (ptr : Ty)
    (stop : UInt64) (n : Nat) (i : UInt64) (names : U) (w : Words) (body : Body) (b : SessionBuilder)
    (room : RegisterRoom b (n*localGroups)) :
    GraphResources search seed ptr stop n i names w body b := by
  induction n generalizing i names w body b with
  | zero => trivial
  | succ n ih =>
    rw [GraphResources]
    let lanes := n*localGroups + spillGroups
    have full : RegisterRoom b (lanes+1) := by
      rw [Nat.succ_mul] at room
      unfold lanes
      rw [Nat.add_assoc]
      exact room
    refine ⟨lanes,fun _ => full,?_⟩
    intro answer installed
    have next : RegisterRoom answer.builder lanes := by
      have binding := installed.binding
      split at binding
      · exact binding.2.ready
      · rw [binding.2]; exact reduce_room full (Nat.le_succ _)
    constructor
    · intro _
      have enough : freshSpillRows ≤ initializerBudget * lanes + followingRows := by
        have minimum : freshSpillRows ≤ initializerBudget * spillGroups + followingRows := by decide
        have mul := Nat.mul_le_mul_left initializerBudget (Nat.le_add_left spillGroups (n*localGroups))
        unfold lanes
        omega
      split
      · exact enough
      · have names := next.names
        obtain ⟨ready,write,inside,insts,vals,args,results⟩ := next.rows
        refine ⟨⟨ready,write,inside,?_,?_,?_,?_⟩,next.idle,next.stack,next.reserve.table,?_⟩ <;> omega
    · intro out _ _ charged
      exact ih _ _ _ _ _ (charged _ next)

theorem finish_addresses (body : Body) (r : NestedLocalRow) (slot : UInt64) (fresh : Bool) :
    (finishLocal body r slot fresh).saddr = body.saddr := by
  have tree (count : Nat) (i : UInt64) (state : Body) :
      (copyTree r.rest r.treeStart count i state).saddr = state.saddr := by
    induction count generalizing i state with
    | zero => rfl
    | succ n ih => rw [copyTree,ih]; rfl
  unfold finishLocal
  split
  · split
    · rw [tree]; rfl
    · rfl
  · rfl

theorem prior_address {body : Body} {r : NestedLocalRow} {b : SessionBuilder} {k : Nat}
    {slot : UInt64} {out : SpillResult} (success : spillFuel k r slot body b = some out)
    (i : UInt64) (missing : at32 out.2.1.saddr i = invalid) :
    at32 body.saddr i = invalid := by
  unfold spillFuel at success
  dsimp only at success
  split at success
  · rename_i needs
    obtain ⟨state,_,rfl⟩ := Option.map_eq_some_iff.mp success
    by_cases eq : slot.toNat = i.toNat
    · simp only [needsSpill,Bool.and_eq_true,beq_iff_eq] at needs
      rw [← UInt64.toNat_inj.mp eq]
      exact needs.2
    · simp only [commitSpill,appendLocal,at32,«$block_at32_0»,Array.getElem?_setIfInBounds_ne eq] at missing
      exact missing
  · cases success
    exact missing

theorem graph_resources (s : ParkSeeds) (search : LocalSearch) (seed : Scalar.Seeds)
    (ptr : Ty) (stop : UInt64) (n : Nat) (i : UInt64) (names : U) (w : Words)
    (body : Body) (b : SessionBuilder)
    (sources : SpillSources body b) (typed : ptr.code ≠ invalid)
    (capacity : b.raw.f.slots.size + n ≤ invalid.toNat)
    (widths : LocalWidths body i.toNat) (count : i.toNat + n = stop.toNat)
    (room : GraphResources search seed ptr stop n i names w body b) :
    ∀ post : SessionBuilder → Prop, (∀ last, SlotGrowth b n last → post last) →
      LocalResources post search seed ptr stop n i names w body b := by
  induction n generalizing i names w body b with
  | zero =>
    intro post done
    exact done b ⟨#[],Nat.le_refl _,by simp⟩
  | succ n ih =>
    rw [GraphResources] at room
    obtain ⟨lanes,space,step⟩ := room
    intro post done
    rw [LocalResources]
    refine ⟨lanes,space,?_⟩
    intro answer installed
    obtain ⟨input,tail⟩ := step answer installed
    let r := decodedLocal i stop ptr names w
    have key : r.key = i := by unfold r decodedLocal; dsimp only; split <;> rfl
    have aligned : LocalWidths answer.body r.key.toNat := by
      rw [key]
      have binding := installed.binding
      split at binding
      · rw [binding.1]
        exact ⟨widths.vars,widths.addresses,widths.kinds⟩
      · rw [binding.1]
        unfold reusedBinding
        split
        · exact ⟨widths.vars,widths.addresses,widths.kinds⟩
        · exact widths
    have ptrEq : r.ptr = ptr := by unfold r decodedLocal; dsimp only; split <;> rfl
    have bound : SpillSources answer.body answer.builder :=
      binding_spill_sources sources (by
        intro miss
        apply space
        have name : r.name = («Words::next» w).1 := by
          unfold r decodedLocal; dsimp only; split <;> rfl
        rw [name] at miss
        exact miss) installed
    obtain ⟨out,next,growth,keeps,budget,q,run⟩ :=
      row_ready s seed r answer aligned installed bound (by rw [ptrEq]; exact typed) (by omega) input
    have preserved : SpillSources (finishLocal out.2.1 r answer.slot answer.fresh) out.2.2 := by
      intro slot valid reg addr
      have finish := finish_frame out.2.1 r answer.slot answer.fresh
      have step := run q (Nat.le_refl _)
      have spill := spill_frame _ _ _ _ _ out step
      rw [finish.vars,spill.vars] at valid ⊢
      rw [finish.registers,spill.registers] at reg
      rw [finish_addresses] at addr
      obtain ⟨id,src⟩ := bound slot valid reg (prior_address step slot addr)
      exact ⟨id,keeps _ id src⟩
    have remaining : out.2.2.raw.f.slots.size + n ≤ invalid.toNat := by
      obtain ⟨tys,size,eq⟩ := growth
      rw [eq,Array.size_append,Array.size_map]
      omega
    have inc : (i+1).toNat = i.toNat+1 := by
      rw [UInt64.toNat_add,UInt64.toNat_one,Nat.mod_eq_of_lt (by have := stop.toNat_lt; omega)]
    rw [key,← inc] at next
    exact ⟨out,q,run,ih _ _ _ _ _ preserved remaining (finish_widths _ _ r answer.slot answer.fresh next)
      (by rw [inc]; omega) (tail out q (run q (Nat.le_refl _)) budget) post
      (fun last more => done last (growth.chain more))⟩

theorem graph_locals_ready (s : ParkSeeds) (search : LocalSearch) (seed : Scalar.Seeds) (ptr : Ty) (names : U)
    (w : Words) (body : Body) (b : SessionBuilder) (scope : Scoped body)
    (empty : LocalWidths body 0) (sources : SpillSources body b) (typed : ptr.code ≠ invalid)
    (capacity : b.raw.f.slots.size + («Words::next» w).1.toNat ≤ invalid.toNat)
    (small : body.snames.size + («Words::next» w).1.toNat < 2^64)
    (width : body.svar.size + («Words::next» w).1.toNat < 2^64)
    (room : GraphResources search seed ptr («Words::next» w).1 («Words::next» w).1.toNat
      0 names («Words::next» w).2 body b) :
    let stop := («Words::next» w).1
    ∃ state builder, SlotGrowth b stop.toNat builder ∧ Scoped state ∧ state.svar.size ≤ body.svar.size + stop.toNat ∧
      state.snames.size ≤ body.snames.size + stop.toNat ∧
      ∃ bound, ∀ k ≥ bound, «Body::graph_locals$fuel» (m := Option) k body b ptr w names =
        some ((),state,builder,localPacket ptr stop stop.toNat 0 names («Words::next» w).2) := by
  exact graph_locals search seed ptr names w body b scope small width _
    (graph_resources s search seed ptr _ _ 0 _ _ _ _ sources typed capacity empty (by simp) room _ (fun _ h => h))

theorem graph_locals_budget (s : ParkSeeds) (search : LocalSearch) (seed : Scalar.Seeds) (ptr : Ty) (names : U)
    (w : Words) (body : Body) (b : SessionBuilder) (scope : Scoped body)
    (empty : LocalWidths body 0) (sources : SpillSources body b) (typed : ptr.code ≠ invalid)
    (capacity : b.raw.f.slots.size + («Words::next» w).1.toNat ≤ invalid.toNat)
    (small : body.snames.size + («Words::next» w).1.toNat < 2^64)
    (width : body.svar.size + («Words::next» w).1.toNat < 2^64)
    (room : RegisterRoom b ((«Words::next» w).1.toNat * localGroups)) :
    let stop := («Words::next» w).1
    ∃ state builder, SlotGrowth b stop.toNat builder ∧ Scoped state ∧ state.svar.size ≤ body.svar.size + stop.toNat ∧
      state.snames.size ≤ body.snames.size + stop.toNat ∧
      ∃ bound, ∀ k ≥ bound, «Body::graph_locals$fuel» (m := Option) k body b ptr w names =
        some ((),state,builder,localPacket ptr stop stop.toNat 0 names («Words::next» w).2) := by
  exact graph_locals_ready s search seed ptr names w body b scope empty sources typed capacity small width
    (initial_resources search seed ptr _ _ _ _ _ _ _ room)

end Resumption.Vesper.Session
