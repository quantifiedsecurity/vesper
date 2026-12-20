namespace Resumption.Vesper.Session
open Transfer Temporaries ResumeEquations

structure LocalInput (b : SessionBuilder) (ctx : Value) (n : Nat) (v : Var) (x : Value) : Prop where
  room : Headroom b.raw ctx.id n
  binding : LocalName b.raw v.id x.id
  live : InRange x.id b.raw.f.vals.size

theorem LocalInput.unary {b : SessionBuilder} {ctx : Value} {n : Nat} {v : Var} {x : Value}
    (h : LocalInput b ctx (n+1) v x) (src : Value) (row : InstData) (ty : UInt32) :
    LocalInput (unaryResult b src row ty).2 ctx n v x := by
  have a := h.room.capacity
  have space : Room b.raw #[src.id].size :=
    {a.space.toRoom with args := by change b.raw.f.args.size + 1 < _; have := a.args; omega}
  have e := (typed_one b.raw row ty #[src.id] space).preserves
  change Extends b.raw (unaryResult b src row ty).2.raw at e
  obtain ⟨room,_,keep,_⟩ := single_headroom b.raw ctx.id n 1 row #[src.id] ty h.room
    (by decide) (by change 1 ≤ 1; decide)
  have vars := (ensured_types (withArgs b.raw #[src.id])).1
  refine ⟨room,⟨e.ready,e.writable,?_,?_,?_,?_,h.binding.live⟩,keep h.live⟩
  · rw [e.ssa]; exact h.binding.idle
  · rw [e.ssa]; exact h.binding.stack
  · change ∃ t, (ensure (withArgs b.raw #[src.id])).var_types[(w v.id).toNat]? = some t ∧ t ≠ invalid
    rw [vars]; exact h.binding.declared
  · rw [e.ssa,e.position]; exact h.binding.read

theorem LocalInput.load {b : SessionBuilder} {ctx : Value} {n : Nat} {v : Var} {x : Value}
    (h : LocalInput b ctx (n+1) v x) (ty : Ty) (src : Value) (off : Int32) :
    LocalInput (loaded b ty mem_trusted src off).2 ctx n v x :=
  h.unary src (loadRow ty mem_trusted off) ty.code

theorem LocalInput.plus {b : SessionBuilder} {ctx : Value} {n : Nat} {v : Var} {x : Value}
    (h : LocalInput b ctx (n+1) v x) (src : Value) (off : Int64) :
    LocalInput (added b src off).2 ctx n v x :=
  h.unary src (plusRow b.raw src.id off) («Builder::ty_of» b.raw src.id)

theorem prepare_local (b : SessionBuilder) (ctx : Value) (ptr : Ty) (depth : UInt64)
    (buffer : Bool) (off : Int64) (n : Nat) (v : Var) (x : Value)
    (h : LocalInput b ctx (n + stageCount buffer + preparationSlots) v x) :
    LocalInput (prepare loaded added b ptr ctx depth buffer off).2 ctx n v x := by
  let m := n + stageCount buffer
  let vec := loaded b ptr mem_trusted ctx evidenceOffset
  let tab := loaded vec.2 ptr mem_trusted vec.1 slotsOffset
  let slot := added tab.2 tab.1 (displacement depth)
  let tag := loaded slot.2 ty_i64 mem_trusted slot.1 identityOffset
  let fn := loaded tag.2 ptr mem_trusted slot.1 handlerOffset
  let env := loaded fn.2 ptr mem_trusted slot.1 stateOffset
  have a : LocalInput vec.2 ctx (m+5) v x := h.load ptr ctx evidenceOffset
  have c : LocalInput tab.2 ctx (m+4) v x := a.load ptr vec.1 slotsOffset
  have d : LocalInput slot.2 ctx (m+3) v x := c.plus tab.1 (displacement depth)
  have e : LocalInput tag.2 ctx (m+2) v x := d.load ty_i64 slot.1 identityOffset
  have f : LocalInput fn.2 ctx (m+1) v x := e.load ptr slot.1 handlerOffset
  have g : LocalInput env.2 ctx m v x := f.load ptr slot.1 stateOffset
  cases buffer
  · exact g
  let base := loaded env.2 ptr mem_trusted ctx dataOffset
  have j : LocalInput base.2 ctx (n+1) v x := g.load ptr ctx dataOffset
  exact j.plus base.1 off

theorem prepared_binding (s : ArithmeticSeeds) (r : Request) (b : SessionBuilder) (depth : UInt64)
    (ty : UInt32) (n : Nat) (v : Var) (x : Value)
    (input : LocalInput b r.ctx (n + stageCount r.buffer + preparationSlots) v x)
    (bad : InRange r.violation.id b.raw.f.blocks.size)
    (abi : ParkSignature b.raw r.ctx r.callee ty) :
    ∃ p, PreparedCall r ty n p ∧ LocalInput p.2 r.ctx n v x ∧
      Stable (fun k => parkAt s k b r.ptr r.ctx depth r.buffer r.staging)
        (fun k => «session_park_prep_v2$fuel» k b r.ptr r.ctx depth r.buffer r.staging) p := by
  obtain ⟨p,h,q,prep⟩ := prepared_call s r b depth ty n input.room bad abi
  obtain ⟨u,exactRun⟩ := (park_exact s b r.ctx r.ptr depth r.buffer r.staging n input.room.capacity).1
  have eq := (prep (q+u) (by omega)).1.symm.trans (exactRun (q+u) (by omega)).1
  refine ⟨p,h,?_,q,prep⟩
  rw [eq]
  exact prepare_local b r.ctx r.ptr depth r.buffer r.staging n v x input

structure ParkInputs where
  body : Body
  ptr : Ty
  depth : UInt64
  op : UInt64
  len : UInt64
  offset : UInt64
  index : UInt64
  scalar : Bool

structure ParkLoops where
  seeds : ParkSeeds
  effects : EffectTail
  resolver : Resolver
  bytes : ByteLoop
  words : WordLoop

def ParkLoops.ops (l : ParkLoops) := withEffects l.seeds l.effects
def asSigned (x : UInt64) := Int64.ofInt (Int.ofNat x.toNat)
def ParkInputs.request (a : ParkInputs) (buffer : Bool) : Request :=
  ⟨a.ptr,a.body.session.park_fn,a.body.session.ctx,⟨invalid⟩,asSigned a.op,
    asSigned a.len,asSigned a.offset,a.body.session.violation,buffer,asSigned a.offset⟩

def requestAt (l : ParkLoops) (a : ParkInputs) (buffer : Bool) (b : SessionBuilder) (k : Nat) :=
  let c := parkOps l.ops k
  openParkRequest (parkAt l.ops.arithmetic k) (useAt l.resolver k) c.save
    (openCopyBytes (wordAt l.bytes l.words l.ops k))
    (openParkV (openPark c.lit c.save c.invoke c.fresh c.branch c.close c.read c.compare c.test c.plus))
    a.body b a.ptr a.depth a.op buffer a.len a.offset a.index a.scalar

noncomputable def requestFuelAt (a : ParkInputs) (buffer : Bool) (b : SessionBuilder) (k : Nat) :=
  «Body::park_request$fuel» (m := Option) k a.body b a.ptr a.depth a.op buffer a.len a.offset a.index a.scalar

def withSource (out : Issued) (src : Value) := ((out.1,src),out.2)

def sourceAt (a : ParkInputs) (x : Value) : Value :=
  if a.scalar then ⟨invalid⟩ else x

abbrev PrepOp := SessionBuilder → Ty → Value → UInt64 → Bool → Int64 → Preparation
abbrev LocalOp := SessionBuilder → Var → Binding
abbrev WriteOp := SessionBuilder → UInt32 → Value → Value → Int32 → Sink
abbrev CopyOp := Body → SessionBuilder → Value → Value → UInt64 → Sink
abbrev IssueOp := SessionBuilder → Ty → FuncRef → Value → Value → Int64 → Int64 → Int64 →
  Block → Bool → Int64 → Issued

theorem request_steps (prep : PrepOp) (get : LocalOp) (save : WriteOp) (copy : CopyOp)
    (issue : IssueOp) (a : ParkInputs) (b : SessionBuilder) :
    let p := rawResult b (prep b a.ptr a.body.session.ctx a.depth true (asSigned a.offset))
    let x := rawResult p.2 (get p.2 (var_at a.body.locals a.index))
    let t := if a.scalar then save x.2 plainFlags x.1 p.1.staged 0
             else copy a.body x.2 x.1 p.1.staged a.len
    openParkRequest prep get save copy issue a.body b a.ptr a.depth a.op true a.len a.offset
      a.index a.scalar =
      withSource (rawResult b (issue (rawResult p.2 t).2 a.ptr a.body.session.park_fn a.body.session.ctx p.1.identity
        (asSigned a.op) (asSigned a.len) (asSigned a.offset) a.body.session.violation
        true (asSigned a.offset))) (sourceAt a x.1) := by
  cases a with
  | mk _ _ _ _ _ _ _ scalar => cases scalar <;> rfl

theorem no_buffer_steps (prep : PrepOp) (get : LocalOp) (save : WriteOp) (copy : CopyOp)
    (issue : IssueOp) (a : ParkInputs) (b : SessionBuilder) :
    let p := rawResult b (prep b a.ptr a.body.session.ctx a.depth false (asSigned a.offset))
    openParkRequest prep get save copy issue a.body b a.ptr a.depth a.op false a.len a.offset
      a.index a.scalar =
      withSource (rawResult b (issue p.2 a.ptr a.body.session.park_fn a.body.session.ctx p.1.identity
        (asSigned a.op) 0 0 a.body.session.violation false (asSigned a.offset))) ⟨invalid⟩ := by
  rfl

-- Fuel remaining after each generated branch has dispatched its callees.
abbrev bufferedDepth : Nat := 10
abbrev directDepth : Nat := 8
abbrev beforeCopy : Nat := 6
abbrev beforePrep : Nat := 8

private theorem prep_frame {k : Nat} {b : SessionBuilder} {ptr : Ty} {ctx : Value}
    {depth : UInt64} {buffer : Bool} {off : Int64} {p : Preparation}
    (run : «session_park_prep_v2$fuel» (k+2) b ptr ctx depth buffer off = some p) :
    { b with raw := p.2.raw } = p.2 := by
  simp only [«session_park_prep_v2$fuel»,«$block_session_park_prep_v2_0$fuel»,
    Option.bind_eq_bind,Option.bind_eq_some_iff,Option.pure_def,Option.some.injEq] at run
  grind

private theorem issue_frame {k : Nat} {b : SessionBuilder} {r : Request} {out : Issued}
    (run : parkFuel k r b = some out) : {b with raw := out.2.raw} = out.2 := by
  match k with
  | 0 | 1 => cases run
  | n+2 =>
    simp only [parkFuel,«session_park_emit_v2$fuel»,«$block_session_park_emit_v2_0$fuel»,
      Option.bind_eq_bind,Option.bind_eq_some_iff,Option.pure_def,Option.some.injEq] at run
    grind

theorem buffered_path (a : ParkInputs) (b : SessionBuilder) (p : Preparation)
    (v : Binding) (t : Sink) (out : Issued) (k : Nat)
    (prep : «session_park_prep_v2$fuel» (k+beforePrep) b a.ptr a.body.session.ctx a.depth true
      (asSigned a.offset) = some p)
    (read : «use_var$fuel» (k+beforeCopy) p.2 (var_at a.body.locals a.index) = some v)
    (stage : stageFuel a.body a.scalar a.len p.1.staged (k+beforeCopy) (rawResult p.2 v) = some t)
    (emit : parkFuel k (fromPreparation (a.request true) p) (rawResult p.2 t).2 = some out) :
    requestFuelAt a true b (k+bufferedDepth) = some (withSource out (sourceAt a v.1)) := by
  have last := issue_frame emit
  change {p.2 with raw := out.2.raw} = out.2 at last
  simp only [parkFuel,fromPreparation,ParkInputs.request,asSigned,ite_true,rawResult] at emit
  unfold asSigned beforePrep at prep
  have frame := prep_frame (k := k+6) prep
  have helpers := congrArg SessionBuilder.helpers frame
  change b.helpers = p.2.helpers at helpers
  unfold beforeCopy at read
  cases eq : a.scalar <;>
    simp only [stageFuel,rawResult,eq,plainFlags,Bool.false_eq_true,ite_true,ite_false,beforeCopy] at stage <;>
    simp only [requestFuelAt,eq,«Body::park_request$fuel»,
    «$block_Body::park_request_0$fuel»,
    «$block_Body::park_request_1$fuel»,
    «$block_Body::park_request_4$fuel»,
    «$block_Body::park_request_5$fuel»,
    «$block_Body::park_request_6$fuel»,
    «$block_Body::park_request_3$fuel»,
    «$block_Body::park_request_7$fuel»,
    «$block_Body::park_request_9$fuel»,
    «$block_Body::park_request_10$fuel»,
    «$block_Body::park_request_12$fuel»,
    prep,frame,read,sourceAt,withSource,Option.bind_eq_bind,Option.bind_some,
    Option.pure_def,Bool.false_eq_true,ite_true,ite_false] <;>
    simp only [helpers,stage,emit,last,Option.bind_some]

theorem direct_path (a : ParkInputs) (b : SessionBuilder) (p : Preparation)
    (out : Issued) (k : Nat)
    (prep : «session_park_prep_v2$fuel» (k+beforeCopy) b a.ptr a.body.session.ctx a.depth false
      (asSigned a.offset) = some p)
    (emit : parkFuel k (fromPreparation (a.request false) p) p.2 = some out) :
    requestFuelAt a false b (k+directDepth) = some (withSource out ⟨invalid⟩) := by
  have last := issue_frame emit
  simp only [parkFuel,fromPreparation,ParkInputs.request,asSigned,Bool.false_eq_true,ite_false] at emit
  unfold asSigned beforeCopy at prep
  have frame := prep_frame (k := k+4) prep
  simp only [requestFuelAt,«Body::park_request$fuel»,
    «$block_Body::park_request_0$fuel»,
    «$block_Body::park_request_2$fuel»,
    «$block_Body::park_request_3$fuel»,
    «$block_Body::park_request_8$fuel»,
    «$block_Body::park_request_9$fuel»,
    «$block_Body::park_request_11$fuel»,
    «$block_Body::park_request_12$fuel»,
    prep,frame,emit,withSource,Option.bind_eq_bind,Option.bind_some,Option.pure_def,Bool.false_eq_true,ite_false]
  rw [raw_chain frame last]

theorem request_calls (l : ParkLoops) (a : ParkInputs) (b : SessionBuilder) (k : Nat) :
    let r := a.request true
    let p := parkAt l.ops.arithmetic k b r.ptr r.ctx a.depth true r.staging
    let x := rawResult p.2 (useAt l.resolver k p.2 (var_at a.body.locals a.index))
    let t := stageBuffer l.ops l.bytes l.words a.body a.scalar a.len p.1.staged k x
    requestAt l a true b k =
      withSource (emitPark (parkOps l.ops k) (fromPreparation r p) (rawResult p.2 t).2) (sourceAt a x.1) := by
  simp only [requestAt,request_steps,emitPark,fromPreparation,ParkInputs.request,stageBuffer,ite_true]
  simp only [rawResult,parkAt,openPrepV,openParkV,Id.run,pure]

theorem direct_calls (l : ParkLoops) (a : ParkInputs) (b : SessionBuilder) (k : Nat) :
    requestAt l a false b k =
      withSource (directPark l.ops k (a.request false) b a.depth) ⟨invalid⟩ := by
  simp only [requestAt,no_buffer_steps,directPark,emitPark,fromPreparation,ParkInputs.request,
    Bool.false_eq_true,ite_false]
  simp only [rawResult,parkAt,openPrepV,openParkV,Id.run,pure]

theorem direct_emission (l : ParkLoops) (a : ParkInputs) (b : SessionBuilder) (ty : UInt32)
    (ok : Headroom b.raw a.body.session.ctx.id (parkSpace + preparationSlots))
    (bad : InRange a.body.session.violation.id b.raw.f.blocks.size)
    (abi : ParkSignature b.raw a.body.session.ctx a.body.session.park_fn ty) :
    ∃ out, Stable (requestAt l a false b) (requestFuelAt a false b) (withSource out ⟨invalid⟩) := by
  let r := a.request false
  obtain ⟨p,h,q,run⟩ := prepared_call l.ops.arithmetic r b a.depth ty parkSpace ok bad abi
  obtain ⟨out,u,emit⟩ := park_ready l.seeds l.effects (fromPreparation r p) p.2 ty
    h.room h.evidence h.target h.signature
  refine ⟨out,q+u+directDepth,?_⟩
  intro k hk
  obtain ⟨j,rfl⟩ := Nat.exists_eq_add_of_le' (show directDepth ≤ k by omega)
  constructor
  · have prep := (run (j+directDepth) (by omega)).1
    have last := (emit (j+directDepth) (by omega)).1
    simp only [r,ParkInputs.request] at prep
    simp only [r,← show l.ops = withEffects l.seeds l.effects from rfl] at last
    rw [direct_calls]
    simp only [directPark,ParkInputs.request,prep]
    exact congrArg (fun z => withSource z ⟨invalid⟩) last
  · exact direct_path a b p out j (run (j+beforeCopy) (by omega)).2 (emit j (by omega)).2

theorem buffered_emission (l : ParkLoops) (a : ParkInputs) (b : SessionBuilder)
    (ty : UInt32) (reserve : Nat) (x : Value)
    (input : LocalInput b a.body.session.ctx
      (reserve + parkSpace + stageCost a.scalar a.len + stageCount true + preparationSlots)
      (var_at a.body.locals a.index) x)
    (bad : InRange a.body.session.violation.id b.raw.f.blocks.size)
    (abi : ParkSignature b.raw a.body.session.ctx a.body.session.park_fn ty) :
    ∃ out, Returned (a.request true) reserve out ∧ InRange x.id out.2.raw.f.vals.size ∧
      Stable (requestAt l a true b) (requestFuelAt a true b) (withSource out (sourceAt a x)) := by
  let r := a.request true
  let n := reserve + parkSpace + stageCost a.scalar a.len
  let v := var_at a.body.locals a.index
  obtain ⟨p,h,keep,q,run⟩ := prepared_binding l.ops.arithmetic r b a.depth ty n v x input bad abi
  have addr := h.stage
  change InRange p.1.staged.id p.2.raw.f.vals.size at addr
  obtain ⟨t,staged,g,stage⟩ := local_stage l.ops l.bytes l.words a.body a.scalar a.len
    p.1.staged r.ctx p.2 (reserve + parkSpace) l.resolver a.index x h.room addr keep.binding keep.live
  obtain ⟨u,read⟩ := use_local l.resolver p.2 v x keep.binding
  have projected : Staged p.2 (rawResult p.2 t).2 r.ctx (reserve + parkSpace) :=
    ⟨⟨staged.room,staged.blocks,staged.imports⟩,staged.keeps⟩
  obtain ⟨out,result,kept,m,emit⟩ :=
    staged_request l.seeds l.effects r ty n reserve p (rawResult p.2 t).2 h projected
  refine ⟨out,result,kept (staged.keeps keep.live),q+g+u+m+bufferedDepth,?_⟩
  intro k hk
  obtain ⟨j,rfl⟩ := Nat.exists_eq_add_of_le' (show bufferedDepth ≤ k by omega)
  constructor
  · have prep := (run (j+bufferedDepth) (by omega)).1
    have load := (read (j+bufferedDepth) (by omega)).1
    have save := (stage (j+bufferedDepth) (by omega)).1
    have last := (emit (j+bufferedDepth) (by omega)).1
    simp only [r,ParkInputs.request] at prep
    simp only [v] at load
    simp only [r,ParkInputs.request,← show l.ops = withEffects l.seeds l.effects from rfl] at last
    simp only [load] at save
    have binding : rawResult p.2 (x,afterUse p.2) = (x,afterUse p.2) := rfl
    simp only [request_calls,ParkInputs.request,prep,load,binding,save,last]
  · have load := (read (j+beforeCopy) (by omega)).2
    have save := (stage (j+beforeCopy) (by omega)).2
    simp only [v] at load
    simp only [load,Option.bind_eq_bind,Option.bind_some] at save
    exact buffered_path a b p (x,afterUse p.2) t out j (run (j+beforePrep) (by omega)).2
      load save (emit j (by omega)).2

def copyBackAt (l : ParkLoops) (a : ParkInputs) (b : SessionBuilder) (k : Nat) :=
  let req := requestAt l a true b k
  let join := rawResult req.2 ((parkOps l.ops k).fresh req.2)
  let saved := openCopyBytes (wordAt l.bytes l.words l.ops k) a.body join.2 req.1.1.staged req.1.2 a.len
  (req.1.1,join.1,(rawResult join.2 saved).2)

noncomputable def copyBackFuel (a : ParkInputs) (b : SessionBuilder) (k : Nat) :
    Option (SessionParkEmit × Block × SessionBuilder) := do
  let req ← requestFuelAt a true b k
  let block ← «create_block$fuel» k req.2
  let join := rawResult req.2 block
  let saved ← «Body::copy_buf_bytes$fuel» k a.body join.2 req.1.1.staged req.1.2 a.len
  return (req.1.1,join.1,(rawResult join.2 saved).2)

abbrev copyBackSpace (len : UInt64) (n : Nat) := n + pairCost * copyPairs len.toNat + 1

theorem buffer_copyback (l : ParkLoops) (a : ParkInputs) (b : SessionBuilder)
    (ty : UInt32) (n : Nat) (x : Value) (bytes : a.scalar = false)
    (input : LocalInput b a.body.session.ctx
      (copyBackSpace a.len n + parkSpace + stageCost a.scalar a.len + stageCount true + preparationSlots)
      (var_at a.body.locals a.index) x)
    (bad : InRange a.body.session.violation.id b.raw.f.blocks.size)
    (abi : ParkSignature b.raw a.body.session.ctx a.body.session.park_fn ty) :
    ∃ (em : SessionParkEmit) (join : Block) (t : SessionBuilder), Headroom t.raw a.body.session.ctx.id n ∧
      InRange em.park_val.id t.raw.f.vals.size ∧ InRange x.id t.raw.f.vals.size ∧
      InRange join.id t.raw.f.blocks.size ∧
      Stable (copyBackAt l a b) (copyBackFuel a b) (em,join,t) := by
  obtain ⟨out,h,live,p,run⟩ := buffered_emission l a b ty (copyBackSpace a.len n) x input bad abi
  have src := h.stage
  change InRange out.1.staged.id out.2.raw.f.vals.size at src
  obtain ⟨join,hj,q,new⟩ := add_destination l.ops out.2 a.body.session.ctx.id
    (n + pairCost * copyPairs a.len.toNat) h.room
  have keep : Keeps out.2 join.2 := by intro v hv; rw [hj.vals]; exact hv
  let next := (rawResult out.2 join).2
  obtain ⟨saved,hs,u,copy⟩ := copy_ready l.ops l.bytes l.words a.body a.body.session.ctx
    out.1.staged x a.len n next hj.space (keep src) (keep live)
  refine ⟨out.1,join.1,(rawResult next saved).2,hs.room,hs.keeps (keep h.value),
    hs.keeps (keep live),?_,p+q+u,?_⟩
  · change InRange join.1.id saved.2.raw.f.blocks.size
    rw [hs.blocks]
    change InRange join.1.id join.2.raw.f.blocks.size
    rw [hj.size]
    have idx := hj.index
    have limit := h.room.blocks
    exact ⟨fun eq => by rw [eq] at idx; omega,by omega⟩
  intro k hk
  have code := (copy k (by omega)).1
  have fuel := (copy k (by omega)).2
  unfold next at code fuel
  simp only [copyBackAt,copyBackFuel,(run k (by omega)).1,(run k (by omega)).2,
    withSource,sourceAt,bytes,Bool.false_eq_true,ite_false,(new k (by omega)).1,
    (new k (by omega)).2,code,fuel,
    Option.bind_eq_bind,Option.bind_some]
  exact ⟨rfl,rfl⟩

end Resumption.Vesper.Session
