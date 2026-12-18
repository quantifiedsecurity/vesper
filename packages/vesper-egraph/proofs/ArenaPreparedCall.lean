namespace Resumption.Vesper.Session
open Transfer ResumeEquations

structure PreservedInput (b t : SessionBuilder) (ctx : Value) (n : Nat) : Prop where
  room : Headroom t.raw ctx.id n
  blocks : t.raw.f.blocks.size = b.raw.f.blocks.size
  imports : tables t.raw.f = tables b.raw.f

theorem preparation_step (b : SessionBuilder) (ctx x : Value) (n : Nat) (d : InstData) (ty : UInt32)
    (ok : Headroom b.raw ctx.id (n+1)) :
    ∃ out : Binding, unaryResult b x d ty = out ∧ PreservedInput b out.2 ctx n := by
  have h := single_headroom b.raw ctx.id n 1 d #[x.id] ty ok (by decide) (by change 1 ≤ 1; decide)
  refine ⟨_,rfl,h.1,h.2.2.2,?_⟩
  simp only [unaryResult,bindValue,oneAnswer,builtArgs,build_tables,ready_tables]
  rfl

theorem prep_read (b : SessionBuilder) (ctx x : Value) (ty : Ty) (off : Int32) (n : Nat)
    (ok : Headroom b.raw ctx.id (n+1)) :
    ∃ out : Binding, loaded b ty mem_trusted x off = out ∧ PreservedInput b out.2 ctx n :=
  preparation_step b ctx x n (loadRow ty mem_trusted off) ty.code ok

theorem prep_add (b : SessionBuilder) (ctx x : Value) (off : Int64) (n : Nat)
    (ok : Headroom b.raw ctx.id (n+1)) :
    ∃ out : Binding, added b x off = out ∧ PreservedInput b out.2 ctx n :=
  preparation_step b ctx x n (plusRow b.raw x.id off) («Builder::ty_of» b.raw x.id) ok

theorem PreservedInput.chain {b t u : SessionBuilder} {ctx : Value} {n m : Nat}
    (left : PreservedInput b t ctx n) (right : PreservedInput t u ctx m) :
    PreservedInput b u ctx m :=
  ⟨right.room,right.blocks.trans left.blocks,right.imports.trans left.imports⟩

abbrev preparationSlots : Nat := 6

theorem prepare_preserves (b : SessionBuilder) (ctx : Value) (ptr : Ty)
    (depth : UInt64) (buffer : Bool) (off : Int64) (n : Nat)
    (ok : Headroom b.raw ctx.id (n + stageCount buffer + preparationSlots)) :
    PreservedInput b (prepare loaded added b ptr ctx depth buffer off).2 ctx n := by
  let m := n + stageCount buffer
  obtain ⟨vec,ev,h⟩ := prep_read b ctx ctx ptr evidenceOffset (m+5) ok
  obtain ⟨tab,tbl,j⟩ := prep_read vec.2 ctx vec.1 ptr slotsOffset (m+4) h.room
  obtain ⟨slot,loc,l⟩ := prep_add tab.2 ctx tab.1 (displacement depth) (m+3) j.room
  obtain ⟨tag,key,y⟩ := prep_read slot.2 ctx slot.1 ty_i64 identityOffset (m+2) l.room
  obtain ⟨fn,handler,z⟩ := prep_read tag.2 ctx slot.1 ptr handlerOffset (m+1) y.room
  obtain ⟨env,state,g⟩ := prep_read fn.2 ctx slot.1 ptr stateOffset m z.room
  have preserved := ((((h.chain j).chain l).chain y).chain z).chain g
  simp only [prepare,ev,tbl,loc,key,handler,state]
  cases buffer
  · exact preserved
  obtain ⟨base,db,br⟩ := prep_read env.2 ctx ctx ptr dataOffset (n+1) g.room
  obtain ⟨dest,st,dr⟩ := prep_add base.2 ctx base.1 off n br.room
  simp only [ite_true,address,db,st]
  exact (preserved.chain br).chain dr


def fromPreparation (r : Request) (p : Preparation) : Request :=
  { r with
    evidence := p.1.identity
    arg0 := if r.buffer then r.arg0 else 0
    arg1 := if r.buffer then r.staging else 0 }

structure PreparedCall (r : Request) (ty : UInt32) (n : Nat) (p : Preparation) : Prop where
  room : Headroom p.2.raw r.ctx.id n
  evidence : InRange p.1.identity.id p.2.raw.f.vals.size
  target : InRange r.violation.id p.2.raw.f.blocks.size
  signature : ParkSignature p.2.raw r.ctx r.callee ty
  buffer : p.1.has_staged = r.buffer
  stage : if r.buffer then InRange p.1.staged.id p.2.raw.f.vals.size else p.1.staged.id = 0

theorem prepared_call (s : ArithmeticSeeds) (r : Request) (b : SessionBuilder) (depth : UInt64)
    (ty : UInt32) (n : Nat)
    (ok : Headroom b.raw r.ctx.id (n + stageCount r.buffer + preparationSlots))
    (bad : InRange r.violation.id b.raw.f.blocks.size)
    (abi : ParkSignature b.raw r.ctx r.callee ty) :
    ∃ p, PreparedCall r ty n p ∧
      Stable (fun k => parkAt s k b r.ptr r.ctx depth r.buffer r.staging)
        (fun k => «session_park_prep_v2$fuel» k b r.ptr r.ctx depth r.buffer r.staging) p := by
  obtain ⟨run,_,identity,mode,stage⟩ :=
    park_exact s b r.ctx r.ptr depth r.buffer r.staging n ok.capacity
  have h := prepare_preserves b r.ctx r.ptr depth r.buffer r.staging n ok
  exact ⟨_,⟨h.room,identity,by rw [h.blocks]; exact bad,transfer_signature h.imports abi,mode,stage⟩,run⟩

def directPark (s : ParkSeeds) (k : Nat) (r : Request) (b : SessionBuilder) (depth : UInt64) :=
  let p := parkAt s.arithmetic k b r.ptr r.ctx depth false r.staging
  emitPark (parkOps s k) (fromPreparation r p) p.2

noncomputable def directFuel (k : Nat) (r : Request) (b : SessionBuilder) (depth : UInt64) :
    Option Issued := do
  let p ← «session_park_prep_v2$fuel» k b r.ptr r.ctx depth false r.staging
  parkFuel k (fromPreparation r p) p.2

theorem direct_ready (s : ParkSeeds) (tail : EffectTail) (r : Request) (b : SessionBuilder)
    (depth : UInt64) (ty : UInt32) (direct : r.buffer = false)
    (ok : Headroom b.raw r.ctx.id (parkSpace + preparationSlots))
    (bad : InRange r.violation.id b.raw.f.blocks.size)
    (abi : ParkSignature b.raw r.ctx r.callee ty) :
    ∃ out, Stable (fun k => directPark (withEffects s tail) k r b depth)
      (fun k => directFuel k r b depth) out := by
  let a := withEffects s tail
  obtain ⟨p,h,q,prep⟩ := prepared_call a.arithmetic r b depth ty parkSpace
    (by rw [direct]; exact ok) bad abi
  obtain ⟨out,u,run⟩ := park_ready s tail (fromPreparation r p) p.2 ty h.room h.evidence h.target h.signature
  refine ⟨out,q+u,?_⟩
  intro k hk
  have start := prep k (by omega)
  rw [direct] at start
  simp only [directPark,directFuel,← show a = withEffects s tail from rfl,start.1,start.2,
    Option.bind_eq_bind,Option.bind_some]
  exact run k (by omega)

end Resumption.Vesper.Session
