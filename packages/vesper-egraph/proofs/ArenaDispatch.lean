namespace Resumption.Vesper.Session
open Transfer ResumeEquations

def choose (c : ParkCalls) (r : Request) (x : Value) (d : Destinations) : SessionBuilder :=
  let v := advance c d.builder x responseValue d.value d.rest
  let e := advance c v x responseError d.error d.finalTest
  turn c e x responseCancel d.cancel r.violation d.value

noncomputable def chooseFuel (k : Nat) (r : Request) (x : Value) (d : Destinations) :
    Option SessionBuilder := do
  let v ← advanceFuel k d.builder x responseValue d.value d.rest
  let e ← advanceFuel k v x responseError d.error d.finalTest
  turnFuel k e x responseCancel d.cancel r.violation d.value

def deliver (c : ParkCalls) (r : Request) (signal : Signal) (d : Destinations)
    (ready : SessionBuilder) : Issued :=
  if r.buffer then
    let stage := c.plus ready signal.base r.staging
    (⟨signal.value,signal.base,d.error,d.cancel,d.join,true,stage.1⟩,stage.2)
  else (⟨signal.value,signal.base,d.error,d.cancel,d.join,false,value_of_word 0⟩,ready)

noncomputable def deliverFuel (k : Nat) (r : Request) (signal : Signal) (d : Destinations)
    (ready : SessionBuilder) : Option Issued := do
  if r.buffer then
    let stage ← «ins_iadd_imm$fuel» k ready signal.base r.staging
    return (⟨signal.value,signal.base,d.error,d.cancel,d.join,true,stage.1⟩,stage.2)
  else return (⟨signal.value,signal.base,d.error,d.cancel,d.join,false,value_of_word 0⟩,ready)

theorem route_calls (c : ParkCalls) (r : Request) (signal : Signal) :
    route c r signal =
      let d := allocate c.fresh signal.builder
      deliver c r signal d (choose c r signal.kind d) := by
  rfl

theorem route_path (k : Nat) (r : Request) (signal : Signal) :
    routeFuel k r signal =
      (do let d ← allocateFuel k signal.builder
          let b ← chooseFuel k r signal.kind d
          deliverFuel k r signal d b) := by
  simp only [routeFuel,allocateFuel,chooseFuel,advanceFuel,turnFuel,deliverFuel,
    Option.bind_eq_bind,Option.bind_assoc,Option.pure_def,Option.bind_some,switch]

structure Delivery (r : Request) (signal : Signal) (d : Destinations)
    (b : SessionBuilder) (n : Nat) (out : Issued) : Prop where
  room : Headroom out.2.raw r.ctx.id n
  keeps : Keeps b out.2
  blocks : out.2.raw.f.blocks.size = b.raw.f.blocks.size
  value : out.1.park_val = signal.value
  base : out.1.park_db = signal.base
  error : out.1.on_error = d.error
  cancel : out.1.on_cancel = d.cancel
  join : out.1.join = d.join
  mode : out.1.has_staged = r.buffer
  stage : if r.buffer then InRange out.1.staged.id out.2.raw.f.vals.size else out.1.staged.id = 0

theorem delivery_exact (s : ParkSeeds) (r : Request) (signal : Signal) (d : Destinations)
    (b : SessionBuilder) (n : Nat) (ok : Headroom b.raw r.ctx.id (n+1))
    (live : InRange signal.base.id b.raw.f.vals.size) :
    ∃ out, Delivery r signal d b n out ∧ Stable (fun k => deliver (parkOps s k) r signal d b)
      (fun k => deliverFuel k r signal d b) out := by
  obtain ⟨q,run⟩ := (add_exact s.arithmetic b r.ctx n signal.base r.staging ok.capacity live).1
  have exec (m : Nat) (hm : m ≥ q) :
      (parkOps s m).plus b signal.base r.staging = added b signal.base r.staging := (run m hm).1
  refine ⟨deliver (parkOps s q) r signal d b,?_,q,?_⟩
  · simp only [deliver,exec q (Nat.le_refl _)]
    cases flag : r.buffer
    · have room : Headroom b.raw r.ctx.id n :=
        ⟨reduce_capacity ok.capacity (by omega),ok.rows,ok.status,
          by have := ok.blocks; omega,by have := ok.dests; omega⟩
      simp only [Bool.false_eq_true,ite_false]
      exact ⟨room,fun {_} h => h,rfl,rfl,rfl,rfl,rfl,rfl,flag.symm,by rw [flag]; rfl⟩
    obtain ⟨room,stage,kept,count⟩ := single_headroom b.raw r.ctx.id n 1
      (plusRow b.raw signal.base.id r.staging) #[signal.base.id] («Builder::ty_of» b.raw signal.base.id)
      ok (by decide) (by change 1 ≤ 1; decide)
    simp only [ite_true]
    exact ⟨room,kept,count,rfl,rfl,rfl,rfl,rfl,flag.symm,by rw [flag]; exact stage⟩
  intro k h
  simp only [deliver,deliverFuel,exec q (Nat.le_refl _),exec k h,(run k h).2,
    Option.bind_eq_bind,Option.bind_some]
  split <;> exact ⟨trivial,rfl⟩


abbrev compareBranchSlots : Nat := 2
abbrev dispatchSlots : Nat := 3 * compareBranchSlots + 1

structure Entries (r : Request) (signal : Signal) (d : Destinations) (n : Nat) : Prop where
  room : Headroom d.builder.raw r.ctx.id (n+dispatchSlots)
  live : InRange signal.kind.id d.builder.raw.f.vals.size
  base : InRange signal.base.id d.builder.raw.f.vals.size
  value : Target d.builder.raw d.value.id
  rest : Target d.builder.raw d.rest.id
  finalTest : Target d.builder.raw d.finalTest.id
  error : InRange d.error.id d.builder.raw.f.blocks.size
  cancel : InRange d.cancel.id d.builder.raw.f.blocks.size
  join : InRange d.join.id d.builder.raw.f.blocks.size
  bad : InRange r.violation.id d.builder.raw.f.blocks.size
  restWait : Waiting d.builder.raw.ssa d.rest.id
  finalWait : Waiting d.builder.raw.ssa d.finalTest.id
  diff : d.finalTest.id ≠ d.rest.id
  first : d.value.id ≠ d.rest.id
  second : d.value.id ≠ d.finalTest.id

theorem entries_ready (r : Request) (signal : Signal) (d : Destinations)
    (n : Nat) (ok : Decoded r (n+dispatchSlots+routeBlocks) signal)
    (h : Allocated signal.builder.raw r.ctx.id (n+dispatchSlots) d) :
    Entries r signal d n := by
  have count := h.count
  have inside := h.pos
  have bound := h.limit
  have width := h.room.rows.fits
  have value := h.value
  have rest := h.rest
  have last := h.finalTest
  have error := h.error
  have cancel := h.cancel
  have join := h.join
  unfold joinOffset cancelOffset errorOffset at join
  unfold routeBlocks finalTestOffset restOffset joinOffset cancelOffset errorOffset at count
  unfold finalTestOffset restOffset joinOffset cancelOffset errorOffset at last
  unfold restOffset joinOffset cancelOffset errorOffset at rest
  unfold cancelOffset errorOffset at cancel
  unfold errorOffset at error
  have valid (id : UInt32) (lt : id.toNat < d.builder.raw.f.blocks.size) :
      InRange id d.builder.raw.f.blocks.size := ⟨fun e => by rw [e] at lt; omega,lt⟩
  have target (id : UInt32) (lo : signal.builder.raw.f.blocks.size ≤ id.toNat)
      (hi : id.toNat < d.builder.raw.f.blocks.size) : Target d.builder.raw id := by
    refine ⟨h.room.rows.toAligned,h.room.status,valid id hi,?_,?_⟩
    · intro e
      rw [e] at lo
      omega
    unfold Available
    rw [Array.getElem?_eq_none (by omega)]
    simp
  refine ⟨h.room,?_,?_,target _ (by omega) (by omega),target _ (by omega) (by omega),
    target _ (by omega) (by omega),valid _ (by omega),valid _ (by omega),
    valid _ (by omega),valid _ (by have := ok.target.2; omega),h.restWait,h.finalWait,?_,?_,?_⟩
  · rw [h.values]; exact ok.kind
  · rw [h.values]; exact ok.base
  all_goals intro e; have := congrArg UInt32.toNat e; omega

theorem following_target {b t : Builder} {ctx id : UInt32} {n : Nat} (h : ClosedTurn b t ctx n id)
    {x : UInt32} (old : Target b x) (ne : x ≠ id) : Target t x :=
  ⟨h.room.rows.toAligned,h.room.status,by rw [h.blocks]; exact old.inside,
    by rw [h.position]; exact ne,h.available x old.openSlot old.other⟩


theorem choice_ready (s : ParkSeeds) (tail : EffectTail) (r : Request) (signal : Signal)
    (d : Destinations) (n : Nat) (h : Entries r signal d n) :
    ∃ b : SessionBuilder, Headroom b.raw r.ctx.id (n+1) ∧ Keeps d.builder b ∧
      b.raw.f.blocks.size = d.builder.raw.f.blocks.size ∧
      Stable (fun k => choose (parkOps (withEffects s tail) k) r signal.kind d)
        (fun k => chooseFuel k r signal.kind d) b := by
  obtain ⟨v,hv,p,testV⟩ := advance_ready s tail d.builder r.ctx signal.kind
    responseValue d.value d.rest (n+2*compareBranchSlots+1) h.room h.live h.value.inside h.rest h.restWait
  obtain ⟨e,he,q,testE⟩ := advance_ready s tail v r.ctx signal.kind
    responseError d.error d.finalTest (n+compareBranchSlots+1) hv.room (hv.values h.live)
    (by rw [hv.blocks]; exact h.error) (following_target hv h.finalTest h.diff)
    (hv.pending _ h.diff h.finalWait)
  have target := following_target he (following_target hv h.value h.first) h.second
  obtain ⟨b,hb,u,testX⟩ := turn_ready (withEffects s tail) e r.ctx signal.kind
    responseCancel d.cancel r.violation d.value (n+1) he.room (he.values (hv.values h.live))
    (by rw [he.blocks,hv.blocks]; exact h.cancel) (by rw [he.blocks,hv.blocks]; exact h.bad) target
  refine ⟨b,hb.room,fun {_} x => hb.values (he.values (hv.values x)),
    hb.blocks.trans (he.blocks.trans hv.blocks),p+q+u,?_⟩
  intro k hk
  simp only [choose,chooseFuel,(testV k (by omega)).1,(testV k (by omega)).2,
    (testE k (by omega)).1,(testE k (by omega)).2,(testX k (by omega)).1,
    (testX k (by omega)).2,Option.bind_eq_bind,Option.bind_some]
  exact ⟨trivial,trivial⟩

abbrev routeSpace : Nat := dispatchSlots + routeBlocks

structure Returned (r : Request) (n : Nat) (out : Issued) : Prop where
  room : Headroom out.2.raw r.ctx.id n
  value : InRange out.1.park_val.id out.2.raw.f.vals.size
  base : InRange out.1.park_db.id out.2.raw.f.vals.size
  error : InRange out.1.on_error.id out.2.raw.f.blocks.size
  cancel : InRange out.1.on_cancel.id out.2.raw.f.blocks.size
  join : InRange out.1.join.id out.2.raw.f.blocks.size
  mode : out.1.has_staged = r.buffer
  stage : if r.buffer then InRange out.1.staged.id out.2.raw.f.vals.size else out.1.staged.id = 0

theorem route_ready (s : ParkSeeds) (tail : EffectTail) (r : Request) (signal : Signal)
    (n : Nat) (h : Decoded r (n+routeSpace) signal) :
    ∃ out, Returned r n out ∧ Keeps signal.builder out.2 ∧
      Stable (fun k => route (parkOps (withEffects s tail) k) r signal)
      (fun k => routeFuel k r signal) out := by
  obtain ⟨d,hd,p,new⟩ := allocate_ready (withEffects s tail) signal.builder r.ctx.id (n+dispatchSlots) h.space
  have entry := entries_ready r signal d n h hd
  obtain ⟨b,hb,keep,count,q,path⟩ := choice_ready s tail r signal d n entry
  obtain ⟨out,result,u,finish⟩ := delivery_exact (withEffects s tail) r signal d b n hb (keep entry.base)
  have kept : Keeps signal.builder out.2 := by
    intro x live
    apply result.keeps
    apply keep
    rw [hd.values]
    exact live
  refine ⟨out,⟨result.room,?_,?_,?_,?_,?_,result.mode,result.stage⟩,kept,p+q+u,?_⟩
  · rw [result.value]; exact kept h.value
  · rw [result.base]; exact kept h.base
  · rw [result.error,result.blocks,count]; exact entry.error
  · rw [result.cancel,result.blocks,count]; exact entry.cancel
  · rw [result.join,result.blocks,count]; exact entry.join
  intro k hk
  simp only [route_calls,route_path,(new k (by omega)).1,(new k (by omega)).2,
    (path k (by omega)).1,(path k (by omega)).2,(finish k (by omega)).1,
    (finish k (by omega)).2,Option.bind_eq_bind,Option.bind_some]
  exact ⟨trivial,trivial⟩

abbrev parkSpace : Nat := routeSpace + signalSpace + requestSpace

theorem park_returns (s : ParkSeeds) (tail : EffectTail) (r : Request) (b : SessionBuilder)
    (ty : UInt32) (n : Nat) (ok : Headroom b.raw r.ctx.id (n+parkSpace))
    (ev : InRange r.evidence.id b.raw.f.vals.size) (bad : InRange r.violation.id b.raw.f.blocks.size)
    (abi : ParkSignature b.raw r.ctx r.callee ty) :
    ∃ out, Returned r n out ∧ Keeps b out.2 ∧
      Stable (fun k => emitPark (parkOps (withEffects s tail) k) r b)
      (fun k => parkFuel k r b) out := by
  obtain ⟨signal,p,h,first,decode⟩ := through_response s tail r b ty (n+routeSpace) ok ev bad abi
  obtain ⟨out,returned,last,q,dispatch⟩ := route_ready s tail r signal n h
  refine ⟨out,returned,fun {_} live => last (first live),p+q+3,?_⟩
  intro k hk
  obtain ⟨m,rfl⟩ : ∃ m, k = m+3 := ⟨k-3,by omega⟩
  simp only [park_calls,park_fields,(decode m (by omega)).1,(decode m (by omega)).2]
  exact ⟨(dispatch (m+3) (by omega)).1,(dispatch m (by omega)).2⟩

theorem park_ready (s : ParkSeeds) (tail : EffectTail) (r : Request) (b : SessionBuilder)
    (ty : UInt32) (ok : Headroom b.raw r.ctx.id parkSpace)
    (ev : InRange r.evidence.id b.raw.f.vals.size) (bad : InRange r.violation.id b.raw.f.blocks.size)
    (abi : ParkSignature b.raw r.ctx r.callee ty) :
    ∃ out, Stable (fun k => emitPark (parkOps (withEffects s tail) k) r b)
      (fun k => parkFuel k r b) out := by
  obtain ⟨out,_,_,stable⟩ := park_returns s tail r b ty 0 ok ev bad abi
  exact ⟨out,stable⟩

end Resumption.Vesper.Session
