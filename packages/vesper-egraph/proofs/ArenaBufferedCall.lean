namespace Resumption.Vesper.Session
open Transfer Temporaries ResumeEquations

theorem use_staged (b : SessionBuilder) (ctx : Value) (n : Nat)
    (h : Headroom b.raw ctx.id n) : Staged b (afterUse b) ctx n := by
  have a := h.capacity
  obtain ⟨ready,write,ssa,results⟩ := ensure_ready b.raw a.writable a.ready
  obtain ⟨saved,insts,pos⟩ := ensured b.raw
  have cap : Capacity (ensure b.raw) ctx.id n := by
    refine ⟨ready,write,?_,?_,?_,?_,?_,?_⟩
    · rw [pos,saved.blocks]; exact a.inside
    · rw [saved.vals]; exact a.context
    · rw [insts]; exact a.insts
    · rw [saved.args]; exact a.args
    · rw [saved.vals]; exact a.vals
    · rw [results]; exact a.results
  have rows : RowsReady (ensure b.raw) := by
    constructor
    · constructor
      · rw [saved.blocks]; exact h.rows.fits
      · rw [ssa,saved.blocks]; exact h.rows.sync
    · rw [ssa,saved.blocks]; exact h.rows.sealedSize
    · rw [ssa,saved.blocks]; exact h.rows.undefSize
  have status : IndexedStatus (ensure b.raw) := by
    unfold IndexedStatus
    rw [saved.blocks]
    exact (status_bound b.raw _ a.inside h.status).1
  have blocks := saved.blocks
  refine ⟨⟨⟨?_,?_,status,?_,?_⟩,blocks,ready_tables _⟩,?_⟩
  · exact ⟨cap.ready,⟨write.position,write.openBlock,write.fits⟩,cap.inside,cap.context,cap.insts,cap.args,cap.vals,cap.results⟩
  · exact ⟨⟨rows.fits,rows.sync⟩,rows.sealedSize,rows.undefSize⟩
  · change (ensure b.raw).f.blocks.size + n < _
    rw [blocks]; exact h.blocks
  · change (ensure b.raw).f.dests.size + 2*n ≤ _
    rw [saved.dests]; exact h.dests
  · intro v live
    change InRange v (ensure b.raw).f.vals.size
    rw [saved.vals]; exact live

def stageCost (scalar : Bool) (len : UInt64) :=
  if scalar then storeOperands else pairCost * copyPairs len.toNat

def stageBuffer (s : ParkSeeds) (tail : ByteLoop) (seed : WordLoop) (body : Body)
    (scalar : Bool) (len : UInt64) (dst : Value) (k : Nat) (v : Binding) :=
  if scalar then (parkOps s k).save v.2 plainFlags v.1 dst 0
  else openCopyBytes (wordAt tail seed s k) body v.2 v.1 dst len

noncomputable def stageFuel (body : Body) (scalar : Bool) (len : UInt64) (dst : Value)
    (k : Nat) (v : Binding) : Option Sink :=
  if scalar then «ins_store$fuel» k v.2 plainFlags v.1 dst 0
  else «Body::copy_buf_bytes$fuel» k body v.2 v.1 dst len

theorem local_stage (s : ParkSeeds) (tail : ByteLoop) (seed : WordLoop) (body : Body)
    (scalar : Bool) (len : UInt64) (dst ctx : Value) (b : SessionBuilder) (n : Nat)
    (res : Resolver) (i : UInt64) (x : Value)
    (room : Headroom b.raw ctx.id (n+stageCost scalar len))
    (addr : InRange dst.id b.raw.f.vals.size)
    (localName : LocalName b.raw (var_at body.locals i).id x.id)
    (live : InRange x.id b.raw.f.vals.size) :
    ∃ out : Sink, Staged b out.2 ctx n ∧
      Stable (fun k => stageBuffer s tail seed body scalar len dst k (useAt res k b (var_at body.locals i)))
        (fun k => do
          let v ← «use_var$fuel» k b (var_at body.locals i)
          stageFuel body scalar len dst k v) out := by
  obtain ⟨q,read⟩ := use_local res b (var_at body.locals i) x localName
  have t := use_staged b ctx _ room
  have run : ∃ out : Sink, Staged (afterUse b) out.2 ctx n ∧
      Stable (fun k => stageBuffer s tail seed body scalar len dst k (x,afterUse b))
        (fun k => stageFuel body scalar len dst k (x,afterUse b)) out := by
    cases scalar
    · exact copy_ready s tail seed body ctx x dst len n (afterUse b) t.room (t.keeps live) (t.keeps addr)
    · exact stage_write s (afterUse b) ctx dst x 0 n t.room (t.keeps addr) (t.keeps live)
  obtain ⟨out,u,p,emit⟩ := run
  refine ⟨out,t.chain u,q+p,?_⟩
  intro k hk
  simp only [(read k (by omega)).1,(read k (by omega)).2,Option.bind_eq_bind,Option.bind_some]
  exact emit k (by omega)

theorem buffered_ready (s : ParkSeeds) (effects : EffectTail) (tail : ByteLoop)
    (seed : WordLoop) (body : Body) (scalar : Bool) (len : UInt64) (res : Resolver)
    (i : UInt64) (x : Value) (r : Request) (ty : UInt32) (p : Preparation)
    (buffer : r.buffer = true) (size : r.arg0 = Int64.ofInt (Int.ofNat len.toNat))
    (h : PreparedCall r ty (parkSpace + stageCost scalar len) p)
    (localName : LocalName p.2.raw (var_at body.locals i).id x.id)
    (live : InRange x.id p.2.raw.f.vals.size) :
    let request := { fromPreparation r p with arg0 := Int64.ofInt (Int.ofNat len.toNat) }
    ∃ out, Stable (fun k =>
      let ops := withEffects s effects
      let v := useAt res k p.2 (var_at body.locals i)
      let staged := stageBuffer ops tail seed body scalar len p.1.staged k v
      emitPark (parkOps ops k) request staged.2)
      (fun k => do
        let v ← «use_var$fuel» k p.2 (var_at body.locals i)
        let staged ← stageFuel body scalar len p.1.staged k v
        parkFuel k request staged.2) out := by
  have addr := h.stage
  simp only [buffer,ite_true] at addr
  let ops := withEffects s effects
  obtain ⟨b,t,q,stage⟩ := local_stage ops tail seed body scalar len p.1.staged r.ctx p.2
    parkSpace res i x h.room addr localName live
  obtain ⟨out,_,_,u,emit⟩ := staged_request s effects r ty _ 0 p b.2 h t
  have same : { fromPreparation r p with arg0 := Int64.ofInt (Int.ofNat len.toNat) } =
      fromPreparation r p := by simp only [fromPreparation,buffer,ite_true,size]
  refine ⟨out,q+u,?_⟩
  intro k hk
  obtain ⟨exec,fuel⟩ := stage k (by omega)
  simp only [Option.bind_eq_bind] at fuel
  simp only [same,← show ops = withEffects s effects from rfl,exec,Option.bind_eq_bind]
  have run := emit k (by omega)
  refine ⟨run.1,?_⟩
  cases eq : «use_var$fuel» (m := Option) k p.2 (var_at body.locals i) with
  | none => simp only [eq,Option.bind_none,reduceCtorEq] at fuel
  | some v =>
    simp only [eq,Option.bind_some] at fuel
    simp only [Option.bind_some,fuel]
    exact run.2

end Resumption.Vesper.Session
