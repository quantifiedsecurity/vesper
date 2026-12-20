namespace Resumption.Vesper.Scalar
open ResumeEquations Transfer Temporaries

abbrev spillAlignShift : UInt32 := 3
abbrev spillWordBytes : UInt32 := 8
abbrev spillWideBytes : UInt32 := 16

def spillWidth (ty : Ty) :=
  if ty.code == ty_i128.code then spillWideBytes else spillWordBytes

def savedSlot (b : SessionBuilder) (size shift : UInt32) :=
  let old := b.raw.f
  (Slot.mk (n32 old.slots.size.toUInt64),
    { b with raw := { b.raw with f := { old with slots := old.slots.push ⟨size,shift⟩ } } })

theorem slot_create (b : SessionBuilder) (size shift : UInt32) :
    create_stack_slot b size shift =
      if «Builder::ok» b.raw then savedSlot b size shift else (⟨invalid⟩, b) := by
  cases ready : «Builder::ok» b.raw <;>
    simp only [create_stack_slot,«$block_create_stack_slot_0»,«Builder::stack_slot»,
      «$block_Builder::stack_slot_0»,ready] <;> rfl

theorem spill_allocation (b : SessionBuilder) (ty : Ty) (ok : «Builder::ok» b.raw = true)
    (space : b.raw.f.slots.size < invalid.toNat) :
    let (slot,out) := create_stack_slot b (spillWidth ty) spillAlignShift
    slot.id ≠ invalid ∧ slot.id.toNat = b.raw.f.slots.size ∧
      out.raw.f.slots[slot.id.toNat]? = some ⟨spillWidth ty,spillAlignShift⟩ ∧
      out.raw.f.slots.size = b.raw.f.slots.size + 1 ∧
      (∀ j, j < b.raw.f.slots.size → out.raw.f.slots[j]? = b.raw.f.slots[j]?) ∧
      (spillWidth ty).toNat % (2 ^ spillAlignShift.toNat) = 0 := by
  have fits := narrow b.raw.f.slots.size (Nat.lt_trans space invalid.toNat_lt)
  rw [slot_create,ok,ite_eq_left rfl]
  dsimp only [savedSlot]
  rw [fits,Array.getElem?_push_size,Array.size_push]
  refine ⟨fun equal => ?_,rfl,rfl,rfl,?_,?_⟩
  · rw [equal] at fits
    exact (Nat.ne_of_lt space) fits.symm
  · intro j hj
    rw [Array.getElem?_push_lt hj,Array.getElem?_eq_getElem hj]
  · unfold spillWidth
    split <;> decide

abbrev SpillRead := SessionBuilder → Var → Value × SessionBuilder
abbrev SpillAddress := SessionBuilder → Ty → Slot → Int32 → Value × SessionBuilder
abbrev SpillLoop := UInt32 → Value → UInt32 → Value → SessionBuilder → UInt64 → Body → SpillResult

def planSlot (b : SessionBuilder) (x : Value) :=
  let ty := value_type b x
  let typed := commitRaw b ty.2
  let bytes := spillWidth ty.1
  let out := create_stack_slot typed bytes spillAlignShift
  (bytes,out.1,commitRaw typed out.2)

def startSpill (read : SpillRead) (address : SpillAddress) (loop : SpillLoop)
    (body : Body) (b : SessionBuilder) (ptr : Ty) (key : UInt64) :=
  let source := read b (var_at body.locals key)
  let plan := planSlot (commitRaw b source.2) source.1
  let addr := address plan.2.2 ptr plan.2.1 0
  loop plan.1 addr.1 0 source.1 (commitRaw plan.2.2 addr.2) key body

theorem spill_start (read : SpillRead) (address : SpillAddress) (loop : SpillLoop)
    (body : Body) (b : SessionBuilder) (ptr : Ty) (key : UInt64) :
    openSpill read address loop body b ptr key = startSpill read address loop body b ptr key := by
  unfold openSpill startSpill planSlot spillWidth commitRaw
  dsimp only
  split
  · rename_i wide
    erw [ite_eq_left wide]
    rfl
  · rename_i narrowValue
    erw [ite_eq_right narrowValue]
    rfl

noncomputable def allocateFuel (k : Nat) (body : Body) (ptr : Ty) (key : UInt64)
    (b : SessionBuilder) (x : Value) : Option SpillResult :=
  let plan := planSlot b x
  («ins_stack_addr$fuel» (m := Option) k plan.2.2 ptr plan.2.1 0).bind fun addr =>
    «$block_Body::spill_4$fuel» k plan.1 addr.1 0 x (commitRaw plan.2.2 addr.2) key body

theorem slot_report (k : Nat) (body : Body) (b : SessionBuilder) (ptr : Ty) (key : UInt64)
    (x : Value) :
    let ty := value_type b x
    «$block_Body::spill_3$fuel» (m := Option) (k+1) x ptr (commitRaw b ty.2) key body
      (spillWidth ty.1) = allocateFuel k body ptr key b x := by
  intro ty
  rw [«$block_Body::spill_3$fuel»]
  rfl

theorem spill_start_report (k : Nat) (body : Body) (b : SessionBuilder) (ptr : Ty) (key : UInt64) :
    «Body::spill$fuel» (m := Option) (k+4) body b ptr key =
      («use_var$fuel» (m := Option) (k+2) b (var_at body.locals key)).bind fun source =>
        allocateFuel k body ptr key (commitRaw b source.2) source.1 := by
  rw [«Body::spill$fuel»,«$block_Body::spill_0$fuel»]
  dsimp only
  cases «use_var$fuel» (m := Option) (k+2) b (var_at body.locals key) with
  | none => rfl
  | some source =>
    obtain ⟨x,state⟩ := source
    simp only [Option.bind_eq_bind,Option.bind_some]
    rw [← slot_report]
    unfold spillWidth commitRaw
    split
    · rename_i wide
      erw [«$block_Body::spill_1$fuel»,ite_eq_left wide]
    · rename_i narrowValue
      erw [«$block_Body::spill_2$fuel»,ite_eq_right narrowValue]

abbrev SpillCoerce := SessionBuilder → Value → UInt64 → Bool → Value × SessionBuilder
abbrev SpillStore := SessionBuilder → UInt32 → Value → Value → Int32 → Unit × SessionBuilder
abbrev SpillDefine := SessionBuilder → Var → Value → Unit × SessionBuilder
abbrev SpillConst := SessionBuilder → Ty → Int64 → Value × SessionBuilder

def clearWord (constant : SpillConst) (store : SpillStore) (b : SessionBuilder)
    (ptr : Value) (offset : UInt32) :=
  let zero := constant b ty_i64 0
  let ready := commitRaw b zero.2
  commitRaw ready (store ready 0 zero.1 ptr (Int32.ofInt (Int.ofNat offset.toNat))).2

theorem before_end {offset bytes : UInt32} (more : offset < bytes) : ¬offset ≥ bytes := by
  intro past
  exact Nat.not_le_of_gt (UInt32.lt_iff_toNat_lt.mp more) (UInt32.le_iff_toNat_le.mp past)

theorem clear_step (loop : SpillLoop) (coerce : SpillCoerce) (store : SpillStore)
    (define : SpillDefine) (constant : SpillConst) (body : Body) (b : SessionBuilder)
    (bytes offset : UInt32) (ptr x : Value) (key : UInt64) (more : offset < bytes) :
    openSpill4 loop coerce store define constant bytes ptr offset x b key body =
      loop bytes ptr (offset+spillWordBytes) x (clearWord constant store b ptr offset) key body := by
  simp only [openSpill4,decide_eq_false (before_end more),
    Bool.false_eq_true,ite_false]
  rfl

noncomputable def clearFuel (k : Nat) (b : SessionBuilder) (ptr : Value) (offset : UInt32) :
    Option SessionBuilder := do
  let zero ← «ins_iconst$fuel» (m := Option) k b ty_i64 0
  let ready := commitRaw b zero.2
  let written ← «ins_store$fuel» (m := Option) k ready 0 zero.1 ptr
    (Int32.ofInt (Int.ofNat offset.toNat))
  pure (commitRaw ready written.2)

theorem clear_report (k : Nat) (body : Body) (b : SessionBuilder) (bytes offset : UInt32)
    (ptr x : Value) (key : UInt64) (more : offset < bytes) :
    «$block_Body::spill_4$fuel» (m := Option) (k+3) bytes ptr offset x b key body =
      (clearFuel k b ptr offset).bind fun next =>
        «$block_Body::spill_4$fuel» k bytes ptr (offset+spillWordBytes) x next key body := by
  rw [«$block_Body::spill_4$fuel»,decide_eq_false (before_end more),
    ite_eq_right Bool.false_ne_true,«$block_Body::spill_7$fuel»,«$block_Body::spill_8$fuel»]
  unfold clearFuel commitRaw
  dsimp only
  cases «ins_iconst$fuel» (m := Option) k b ty_i64 0 with
  | none => rfl
  | some zero =>
    obtain ⟨v,state⟩ := zero
    simp only [Option.bind_eq_bind,Option.bind_some]
    cases «ins_store$fuel» (m := Option) k {b with raw := state.raw} 0 v ptr
        (Int32.ofInt (Int.ofNat offset.toNat)) with
    | none => rfl
    | some result => obtain ⟨_,_⟩ := result; rfl

theorem clear_stop (k : Nat) (body : Body) (b : SessionBuilder) (bytes offset : UInt32)
    (ptr x : Value) (key : UInt64) (done : offset ≥ bytes) :
    «$block_Body::spill_4$fuel» (m := Option) (k+2) bytes ptr offset x b key body =
      «$block_Body::spill_5$fuel» k ptr x b key body := by
  rw [«$block_Body::spill_4$fuel»,decide_eq_true done,ite_eq_left rfl,
    «$block_Body::spill_6$fuel»]

-- Each cleared word visits the test, fall-through and write blocks.
def clearDepth : Nat → Nat
  | 0 => 2
  | n+1 => clearDepth n + 3

noncomputable def clearWords (k : Nat) (ptr : Value) :
    Nat → UInt32 → SessionBuilder → Option SessionBuilder
  | 0, _, b => some b
  | n+1, offset, b =>
    (clearFuel (k+clearDepth n) b ptr offset).bind (clearWords k ptr n (offset+spillWordBytes))

theorem clear_exact (k : Nat) (body : Body) (b : SessionBuilder) (bytes offset : UInt32)
    (ptr x : Value) (key : UInt64) (n : Nat)
    (cover : offset.toNat + n * spillWordBytes.toNat = bytes.toNat) :
    «$block_Body::spill_4$fuel» (m := Option) (k+clearDepth n) bytes ptr offset x b key body =
      (clearWords k ptr n offset b).bind fun ready =>
        «$block_Body::spill_5$fuel» k ptr x ready key body := by
  induction n generalizing offset b with
  | zero =>
    simp only [Nat.zero_mul,Nat.add_zero] at cover
    have done : offset ≥ bytes := UInt32.le_iff_toNat_le.mpr (Nat.le_of_eq cover.symm)
    exact clear_stop k body b bytes offset ptr x key done
  | succ n ih =>
    rw [Nat.succ_mul] at cover
    have positive : 0 < spillWordBytes.toNat := by decide
    have more : offset < bytes := UInt32.lt_iff_toNat_lt.mpr (by omega)
    have next : (offset+spillWordBytes).toNat + n * spillWordBytes.toNat = bytes.toNat := by
      rw [UInt32.toNat_add,Nat.mod_eq_of_lt (by have := bytes.toNat_lt; omega)]
      omega
    rw [clearDepth,← Nat.add_assoc,clear_report _ _ _ _ _ _ _ _ more,clearWords]
    cases clearFuel (k+clearDepth n) b ptr offset with
    | none => rfl
    | some ready => exact ih ready _ next

theorem clear_slot (k : Nat) (body : Body) (b : SessionBuilder) (ty : Ty)
    (ptr x : Value) (key : UInt64) :
    let bytes := spillWidth ty
    let words := bytes.toNat / spillWordBytes.toNat
    «$block_Body::spill_4$fuel» (m := Option) (k+clearDepth words) bytes ptr 0 x b key body =
      (clearWords k ptr words 0 b).bind fun ready =>
        «$block_Body::spill_5$fuel» k ptr x ready key body := by
  apply clear_exact
  unfold spillWidth
  split <;> decide

def spillAddress (body : Body) (key : UInt64) (address : Var) :=
  { body with addresses := body.addresses.setIfInBounds key.toNat address.id }

def bindPointer (b : SessionBuilder) (ptr : Value) :=
  let typed := value_type b ptr
  let state := commitRaw b typed.2
  let address := declare_var state typed.1
  (address.1,commitRaw state address.2)

def finishSpill (coerce : SpillCoerce) (store : SpillStore) (define : SpillDefine)
    (body : Body) (b : SessionBuilder) (ptr x : Value) (key : UInt64) : SpillResult :=
  let converted := coerce b x (at64 body.kinds key) body.optimize
  let ready := commitRaw b converted.2
  let written := store ready 0 converted.1 ptr 0
  let bound := bindPointer (commitRaw ready written.2) ptr
  let saved := define bound.2 bound.1 ptr
  ((),spillAddress body key bound.1,commitRaw bound.2 saved.2)

theorem spill_end (loop : SpillLoop) (coerce : SpillCoerce) (store : SpillStore)
    (define : SpillDefine) (constant : SpillConst) (body : Body) (b : SessionBuilder)
    (bytes offset : UInt32) (ptr x : Value) (key : UInt64) (done : offset ≥ bytes) :
    openSpill4 loop coerce store define constant bytes ptr offset x b key body =
      finishSpill coerce store define body b ptr x key := by
  unfold openSpill4
  dsimp only
  rw [decide_eq_true done,ite_eq_left rfl]
  rfl

noncomputable def finishSpillFuel (k : Nat) (body : Body) (b : SessionBuilder)
    (ptr x : Value) (key : UInt64) : Option SpillResult := do
  let (converted,after) ← «body_coerce$fuel» (m := Option) k b x (at64 body.kinds key) body.optimize
  let ready := commitRaw b after
  let (_,written) ← «ins_store$fuel» (m := Option) k ready 0 converted ptr 0
  let bound := bindPointer (commitRaw ready written) ptr
  let (_,saved) ← «def_var$fuel» (m := Option) k bound.2 bound.1 ptr
  pure ((),spillAddress body key bound.1,commitRaw bound.2 saved)

theorem finish_spill_report (k : Nat) (body : Body) (b : SessionBuilder)
    (ptr x : Value) (key : UInt64) :
    «$block_Body::spill_5$fuel» (m := Option) (k+1) ptr x b key body =
      finishSpillFuel k body b ptr x key := by
  rw [«$block_Body::spill_5$fuel»]
  rfl

theorem spill_address_set (body : Body) (key : UInt64) (address : Var)
    (valid : key.toNat < body.addresses.size) :
    (spillAddress body key address).addresses[key.toNat]? = some address.id ∧
    ∀ j, j ≠ key.toNat → (spillAddress body key address).addresses[j]? = body.addresses[j]? := by
  simp only [spillAddress,Array.setIfInBounds,valid,dite_eq_left]
  constructor
  · simp [valid]
  · intro j distinct
    simp [Ne.symm distinct]

theorem spill_writes (k : Nat) (body : Body) (b : SessionBuilder) (ty : Ty)
    (ptr x : Value) (key : UInt64) :
    let bytes := spillWidth ty
    let words := bytes.toNat / spillWordBytes.toNat
    «$block_Body::spill_4$fuel» (m := Option) (k+1+clearDepth words) bytes ptr 0 x b key body =
      (clearWords (k+1) ptr words 0 b).bind fun ready =>
        finishSpillFuel k body ready ptr x key := by
  intro bytes words
  rw [clear_slot]
  exact congrArg (Option.bind (clearWords (k+1) ptr words 0 b))
    (funext fun ready => finish_spill_report k body ready ptr x key)

def spillWords (b : SessionBuilder) (x : Value) :=
  (spillWidth (value_type b x).1).toNat / spillWordBytes.toNat

def spillBudget (k : Nat) (b : SessionBuilder) (x : Value) :=
  k + 1 + clearDepth (spillWords b x)

theorem spill_execution (k : Nat) (body : Body) (b : SessionBuilder) (ty : Ty) (key : UInt64)
    (x ptr : Value) (readState addrState : SessionBuilder) :
    let ready := commitRaw b readState
    let plan := planSlot ready x
    let fuel := spillBudget k ready x
    «use_var$fuel» (m := Option) (fuel+2) b (var_at body.locals key) = some (x,readState) →
    «ins_stack_addr$fuel» (m := Option) fuel plan.2.2 ty plan.2.1 0 = some (ptr,addrState) →
    «Body::spill$fuel» (m := Option) (fuel+4) body b ty key =
      (clearWords (k+1) ptr (spillWords ready x) 0 (commitRaw plan.2.2 addrState)).bind fun next =>
        finishSpillFuel k body next ptr x key := by
  intro ready plan fuel read addr
  rw [spill_start_report,read,Option.bind_some]
  unfold allocateFuel
  dsimp only
  rw [addr,Option.bind_some]
  exact spill_writes k body (commitRaw plan.2.2 addrState) (value_type ready x).1 ptr x key

def savePointer (body : Body) (key : UInt64) (saved : Var × SessionBuilder) : SpillResult :=
  ((),spillAddress body key saved.1,saved.2)

theorem spill_pointer (k : Nat) (body : Body) (b : SessionBuilder) (ptr x v : Value)
    (key : UInt64) (converted written : SessionBuilder)
    (conversion : «body_coerce$fuel» (m := Option) k b x (at64 body.kinds key) body.optimize =
      some (v,converted))
    (store : «ins_store$fuel» (m := Option) k (commitRaw b converted) 0 v ptr 0 =
      some ((),written)) :
    let state := commitRaw (commitRaw b converted) written
    finishSpillFuel k body b ptr x key =
      («temp$fuel» (m := Option) (k+1) state ptr).map (savePointer body key) := by
  intro state
  simp only [finishSpillFuel,conversion,Option.bind_eq_bind,Option.bind_some,store]
  rw [«temp$fuel»]
  change (do
      let (_,saved) ← «def_var$fuel» (m := Option) k (bindPointer state ptr).2
        (bindPointer state ptr).1 ptr
      pure ((),spillAddress body key (bindPointer state ptr).1,commitRaw (bindPointer state ptr).2 saved)) =
    (Option.map (savePointer body key) (do
      let out ← «def_var$fuel» (m := Option) k (bindPointer state ptr).2
        (bindPointer state ptr).1 ptr
      pure ((bindPointer state ptr).1,commitRaw (bindPointer state ptr).2 out.2)))
  cases «def_var$fuel» (m := Option) k (bindPointer state ptr).2 (bindPointer state ptr).1 ptr with
  | none => rfl
  | some result => obtain ⟨_,_⟩ := result; rfl

theorem spill_defined (seed : TableSeeds) (body : Body) (b : SessionBuilder) (ptr : Value)
    (key : UInt64) (ready : Ready b.raw) (small : b.raw.f.vals.size < 2^64)
    (position : b.raw.position ≠ invalid) (table : ReadyTable b.raw.ssa)
    (room : b.raw.var_types.size < invalid.toNat) (live : Live b.raw ptr.id)
    (valid : key.toNat < body.addresses.size) :
    ∃ out, Defined b.raw.ssa out (nextVar b.raw) b.raw.position ptr.id ∧
      ∃ bound, ∀ k ≥ bound,
        («temp$fuel» (m := Option) (k+1) b ptr).map (savePointer body key) =
          some ((),spillAddress body key ⟨nextVar b.raw⟩,writeTemp b ptr out) ∧
        (spillAddress body key ⟨nextVar b.raw⟩).addresses[key.toNat]? = some (nextVar b.raw) ∧
        nextVar b.raw ≠ invalid := by
  obtain ⟨out,stored,bound,run⟩ := temp_stored seed b ptr ready small position table room live
  refine ⟨out,stored,bound,?_⟩
  intro k hk
  have storedAt := (run (k+1) (by omega)).2
  dsimp only at storedAt
  rw [storedAt]
  exact ⟨rfl,(spill_address_set body key _ valid).1,
    (declaration b.raw («Func::value_type» b.raw.f ptr.id) ready room).2.2.1⟩

-- The address table may acquire a spilled pointer. Its length and all other
-- scope tables stay fixed until the next declaration.
structure ScopeFrame (before after : Body) : Prop where
  names : after.snames = before.snames
  slots : after.sslots = before.sslots
  vars : after.svar = before.svar
  registers : after.sreg = before.sreg
  captures : after.scapture_size = before.scapture_size
  bound : after.sbound = before.sbound
  addresses : after.saddr.size = before.saddr.size

theorem ScopeFrame.preserve {before after : Body} (frame : ScopeFrame before after)
    (scope : Scoped before) : Scoped after ∧ ∀ name, boundSlot after name = boundSlot before name := by
  constructor
  · constructor <;>
      simp only [frame.names,frame.slots,frame.vars,frame.registers,frame.captures,
        frame.bound,frame.addresses] <;> first
        | exact scope.names
        | exact scope.slots
        | exact scope.registers
        | exact scope.captures
        | exact scope.bound
        | exact scope.indices
        | exact scope.width
  · intro name
    have same : ∀ n, recentSlot after name n = recentSlot before name n := by
      intro n
      induction n with
      | zero => rfl
      | succ n ih => rw [recentSlot,recentSlot,frame.names,frame.slots,ih]
    rw [boundSlot,boundSlot,frame.names,same]

theorem tree_frame (w : Words) (start : UInt64) (n : Nat) (i : UInt64) (body : Body) :
    ScopeFrame body (copyTree w start n i body) := by
  induction n generalizing i body with
  | zero => constructor <;> rfl
  | succ n ih =>
    rw [copyTree]
    have step := ih (i+1) (appendTreeWord body w start i)
    exact ⟨step.names,step.slots,step.vars,step.registers,step.captures,step.bound,step.addresses⟩

theorem finish_frame (body : Body) (r : NestedLocalRow) (slot : UInt64) (fresh : Bool) :
    ScopeFrame body (finishLocal body r slot fresh) := by
  unfold finishLocal
  split
  · split
    · have step := tree_frame r.rest r.treeStart r.treeLength.toNat 0 (registerFields body r slot)
      exact ⟨step.names,step.slots,step.vars,step.registers,step.captures,step.bound,step.addresses⟩
    · constructor <;> rfl
  · constructor <;> rfl

theorem spill_frame (k : Nat) (body : Body) (b : SessionBuilder) (r : NestedLocalRow)
    (slot : UInt64) (out : SpillResult) (success : spillFuel k r slot body b = some out) :
    ScopeFrame body out.2.1 := by
  unfold spillFuel at success
  dsimp only at success
  split at success
  · obtain ⟨state,_,rfl⟩ := Option.map_eq_some_iff.mp success
    exact ⟨rfl,rfl,rfl,rfl,rfl,rfl,Array.size_setIfInBounds⟩
  · cases success
    constructor <;> rfl

theorem local_scope {search : LocalSearch} {seed : Seeds} {r : NestedLocalRow}
    {body : Body} {b : SessionBuilder} {lanes k : Nat} {answer : BindingResult}
    (installed : InstalledBinding search seed r body b lanes answer) (out : SpillResult)
    (success : spillFuel k r answer.slot answer.body answer.builder = some out) :
    let next := finishLocal out.2.1 r answer.slot answer.fresh
    Scoped next ∧ answer.slot.toNat < next.svar.size ∧
      next.snames = (if answer.fresh then body.snames.push r.name else body.snames) ∧
      next.svar.size = body.svar.size + (if answer.fresh then 1 else 0) ∧
      ∀ key, boundSlot next key = if key = r.name then answer.slot else boundSlot body key := by
  intro next
  have spill := spill_frame _ _ _ _ _ out success
  have finish := finish_frame out.2.1 r answer.slot answer.fresh
  obtain ⟨middle,first⟩ := spill.preserve installed.scope
  obtain ⟨scope,last⟩ := finish.preserve middle
  refine ⟨scope,?_,?_,?_,fun key => (last key).trans ((first key).trans (installed.found key))⟩
  · rw [finish.vars,spill.vars]
    exact installed.live
  · rw [finish.names,spill.names]
    have binding := installed.binding
    split at binding <;> rename_i fresh <;> simp only [fresh,binding.1,↓reduceIte]
    · rfl
    · unfold reusedBinding
      split <;> rfl
  · rw [finish.vars,spill.vars]
    have binding := installed.binding
    split at binding <;> rename_i fresh <;> simp only [fresh,binding.1,↓reduceIte]
    · exact Array.size_push _
    · unfold reusedBinding
      split <;> rfl

-- Resource requirements for the remaining rows. Each binding needs space
-- only on a miss. Spill termination concerns one call, never the locals loop.
-- Thread a postcondition through reachable rows. Taking it to be True
-- recovers the traversal guarantee without any final-state restriction.
def LocalResources (post : SessionBuilder → Prop) (search : LocalSearch) (seed : Seeds) (ptr : Ty) (stop : UInt64) :
    Nat → UInt64 → U → Words → Body → SessionBuilder → Prop
  | 0, _, _, _, _, b => post b
  | n+1, i, names, w, body, b =>
    let r := decodedLocal i stop ptr names w
    ∃ lanes,
      ((∀ j : Nat, j < body.snames.size → body.snames[j]? ≠ some («Words::next» w).1) →
        RegisterRoom b (lanes+1)) ∧
      ∀ answer, InstalledBinding search seed r body b lanes answer →
        ∃ out bound, (∀ k ≥ bound, spillFuel k r answer.slot answer.body answer.builder = some out) ∧
          LocalResources post search seed ptr stop n (i+1) r.names r.rest
            (finishLocal out.2.1 r answer.slot answer.fresh) out.2.2

def localPacket (ptr : Ty) (stop : UInt64) : Nat → UInt64 → U → Words → Words × U
  | 0, _, names, w => (w,names)
  | n+1, i, names, w =>
    let r := decodedLocal i stop ptr names w
    localPacket ptr stop n (i+1) r.names r.rest

theorem local_rows (search : LocalSearch) (seed : Seeds) (ptr : Ty) (stop : UInt64)
    (n : Nat) (i : UInt64) (names : U) (w : Words) (body : Body) (b : SessionBuilder)
    (count : i.toNat + n = stop.toNat) (scope : Scoped body)
    (small : body.snames.size + n < 2^64) (width : body.svar.size + n < 2^64)
    (post : SessionBuilder → Prop) (room : LocalResources post search seed ptr stop n i names w body b) :
    ∃ state builder, post builder ∧ Scoped state ∧ state.svar.size ≤ body.svar.size + n ∧
      state.snames.size ≤ body.snames.size + n ∧
      ∃ bound, ∀ k ≥ bound,
        «$block_Body::graph_locals_1$fuel» (m := Option) k i stop ptr b names body w =
          some ((),state,builder,localPacket ptr stop n i names w) := by
  induction n generalizing i names w body b with
  | zero =>
    refine ⟨body,b,room,scope,Nat.le_refl _,Nat.le_refl _,2,?_⟩
    intro k hk
    have done : ¬i < stop := by rw [UInt64.lt_iff_toNat_lt]; omega
    rw [← Nat.sub_add_cancel hk]
    exact (local_stop i stop done ptr names w body b (k-2)).2
  | succ n ih =>
    let r := decodedLocal i stop ptr names w
    have more : i < stop := by rw [UInt64.lt_iff_toNat_lt]; omega
    have index : r.index = i ∧ r.stop = stop ∧ r.ptr = ptr := by
      dsimp only [r,decodedLocal]
      split <;> exact ⟨rfl,rfl,rfl⟩
    rw [LocalResources] at room
    obtain ⟨lanes,space,resources⟩ := room
    obtain ⟨answer,installed,depth,start,step⟩ :=
      graph_local_iteration search seed i stop more ptr names w body b lanes scope
        (by omega) (fun miss => ⟨by omega,space miss⟩)
    obtain ⟨out,limit,run,rest⟩ := resources answer installed
    let next := finishLocal out.2.1 r answer.slot answer.fresh
    obtain ⟨valid,_,keys,slots,_⟩ := local_scope installed out (run limit (Nat.le_refl _))
    have vars : next.svar.size ≤ body.svar.size + 1 := by
      rw [slots]
      split <;> omega
    have size : next.snames.size ≤ body.snames.size + 1 := by
      rw [keys]
      split
      · exact Nat.le_of_eq (Array.size_push _)
      · omega
    obtain ⟨state,builder,kept,final,vs,ns,tail,loop⟩ :=
      ih (i+1) r.names r.rest next out.2.2 (by
        rw [UInt64.toNat_add,UInt64.toNat_one,Nat.mod_eq_of_lt (by have := stop.toNat_lt; omega)]
        omega) valid (by omega) (by omega) rest
    let cost := finishDepth r answer.fresh + 8 + depth + 3
    refine ⟨state,builder,kept,final,by omega,by omega,max start (max limit tail) + cost,?_⟩
    intro k hk
    let j := k - cost
    have enough : j ≥ max start (max limit tail) := by unfold j; omega
    have fuel : k = j + finishDepth r answer.fresh + 8 + depth + 3 := by
      unfold j cost at *
      omega
    rw [fuel,(step j (by omega)).2,run _ (by omega)]
    change continueFuel j r answer.slot answer.fresh out = _
    unfold continueFuel
    rw [index.1,index.2.1,index.2.2]
    exact loop j (by omega)

theorem graph_locals (search : LocalSearch) (seed : Seeds) (ptr : Ty) (names : U)
    (w : Words) (body : Body) (b : SessionBuilder) (scope : Scoped body)
    (small : body.snames.size + («Words::next» w).1.toNat < 2^64)
    (width : body.svar.size + («Words::next» w).1.toNat < 2^64)
    (post : SessionBuilder → Prop) (room : LocalResources post search seed ptr («Words::next» w).1 («Words::next» w).1.toNat
      0 names («Words::next» w).2 body b) :
    let stop := («Words::next» w).1
    ∃ state builder, post builder ∧ Scoped state ∧ state.svar.size ≤ body.svar.size + stop.toNat ∧
      state.snames.size ≤ body.snames.size + stop.toNat ∧
      ∃ bound, ∀ k ≥ bound, «Body::graph_locals$fuel» (m := Option) k body b ptr w names =
        some ((),state,builder,localPacket ptr stop stop.toNat 0 names («Words::next» w).2) := by
  intro stop
  obtain ⟨state,builder,kept,valid,vs,ns,bound,run⟩ :=
    local_rows search seed ptr stop stop.toNat 0 names («Words::next» w).2 body b
      (Nat.zero_add _) scope small width post room
  refine ⟨state,builder,kept,valid,vs,ns,bound+2,?_⟩
  intro k hk
  rw [← Nat.sub_add_cancel (show 2 ≤ k by omega)]
  simp only [«Body::graph_locals$fuel»,«$block_Body::graph_locals_0$fuel»]
  exact run (k-2) (by omega)

abbrev stackAddressCat : UInt32 := 15

def addressRow (ty : Ty) (slot : Slot) (off : Int32) :=
  { row stackAddressCat 0 ty.code with
    ent := slot.id, offset := UInt64.ofInt (Int64.ofInt off.toInt).toInt }

def addressAt (s : Seeds) (k : Nat) := openInsAddr (openSlotAddr (oneAt s.emit k))

theorem address_path (s : Seeds) (k : Nat) (b : SessionBuilder) (ty : Ty) (slot : Slot) (off : Int32) :
    addressAt s k b ty slot off =
      combine b (oneAt s.emit k b.raw (addressRow ty slot off) #[] ty.code) ∧
    «ins_stack_addr$fuel» (m := Option) (k+2) b ty slot off =
      (do let r ← «Builder::one$fuel» k b.raw (addressRow ty slot off) #[] ty.code
          pure (combine b r)) := by
  simp only [addressAt,openInsAddr,openSlotAddr,Id.run,addressRow,stackAddressCat,
    show Array.emptyWithCapacity (α := UInt32) 0 = #[] from rfl,
    «ins_stack_addr$fuel»,«Builder::stack_addr$fuel»,bind_assoc,pure_bind]
  exact ⟨rfl,rfl⟩

theorem address_generated (s : Seeds) (b : SessionBuilder) (ty : Ty) (slot : Slot) (off : Int32)
    (room : Room b.raw 0) :
    let d := addressRow ty slot off
    let out := oneAnswer (builtArgs b.raw d #[] ty.code)
    Generated b.raw d #[] ty.code out ∧
      Stable (fun k => addressAt s k b ty slot off)
        (fun k => «ins_stack_addr$fuel» k b ty slot off) (combine b out) := by
  intro d out
  have straight : Straight d :=
    ⟨(by decide : stackAddressCat ≠ jumpCat),(by decide : stackAddressCat ≠ brifCat),
      (by decide : stackAddressCat ≠ tableCat),rfl⟩
  have small : b.raw.f.vals.size < 2^64 := by
    have := room.vals
    have := invalid.toNat_lt
    omega
  obtain ⟨q,run⟩ := single_exact b.raw room.writable room.ready small d straight ty.code #[]
    (by decide) (by simp) s.emit
  refine ⟨typed_one b.raw d ty.code #[] room,q+2,?_⟩
  intro k hk
  obtain ⟨m,rfl⟩ : ∃ m, k = m+2 := ⟨k-2,by omega⟩
  dsimp only at run ⊢
  constructor
  · rw [(address_path s (m+2) b ty slot off).1,(run (m+2) (by omega)).1]
  · rw [(address_path s m b ty slot off).2,(run m (by omega)).2]
    rfl

theorem spill_address_generated (s : Seeds) (body : Body) (b : SessionBuilder) (ty : Ty)
    (key : UInt64) (x : Value) (readState : SessionBuilder) :
    let ready := commitRaw b readState
    let plan := planSlot ready x
    let d := addressRow ty plan.2.1 0
    Room plan.2.2.raw 0 →
    ∃ out, Generated plan.2.2.raw d #[] ty.code out ∧
      ∃ bound, ∀ k ≥ bound,
        let fuel := spillBudget k ready x
        let addr := combine plan.2.2 out
        «use_var$fuel» (m := Option) (fuel+2) b (var_at body.locals key) = some (x,readState) →
        «Body::spill$fuel» (m := Option) (fuel+4) body b ty key =
          (clearWords (k+1) addr.1 (spillWords ready x) 0 (commitRaw plan.2.2 addr.2)).bind fun next =>
            finishSpillFuel k body next addr.1 x key := by
  intro ready plan d room
  obtain ⟨generated,bound,run⟩ := address_generated s plan.2.2 ty plan.2.1 0 room
  refine ⟨_,generated,bound,?_⟩
  intro k hk fuel addr read
  have enough : fuel ≥ bound := by unfold fuel spillBudget; omega
  exact spill_execution k body b ty key x addr.1 readState addr.2 read (run fuel enough).2

end Resumption.Vesper.Scalar
