namespace Resumption.Vesper.Session
open Transfer ResumeEquations

-- Body.copy_buf_bytes and the scalar path use plain, potentially unaligned accesses.
abbrev plainFlags : UInt32 := 0
abbrev storeOperands : Nat := 2

theorem Headroom.rebase {b : Builder} {ctx : UInt32} {n : Nat}
    (h : Headroom b ctx n) {v : UInt32} (live : InRange v b.f.vals.size) :
    Headroom b v n :=
  ⟨{h.capacity with context := live},h.rows,h.status,h.blocks,h.dests⟩

structure Staged (b t : SessionBuilder) (ctx : Value) (n : Nat) : Prop extends PreservedInput b t ctx n where
  keeps : Keeps b t

theorem Staged.chain {b t u : SessionBuilder} {ctx : Value} {n m : Nat}
    (left : Staged b t ctx n) (right : Staged t u ctx m) : Staged b u ctx m :=
  ⟨left.toPreservedInput.chain right.toPreservedInput,fun {_} h => right.keeps (left.keeps h)⟩

theorem stage_write (s : ParkSeeds) (b : SessionBuilder) (ctx dst v : Value) (off : Int32)
    (n : Nat) (h : Headroom b.raw ctx.id (n+storeOperands))
    (addr : InRange dst.id b.raw.f.vals.size) (live : InRange v.id b.raw.f.vals.size) :
    ∃ out : Sink, Staged b out.2 ctx n ∧
      Stable (fun k => (parkOps s k).save b plainFlags v dst off)
        (fun k => «ins_store$fuel» k b plainFlags v dst off) out := by
  have room := h.rebase addr
  obtain ⟨out,q,eq,_,_,run⟩ := write_field s b dst n v off room.capacity live plainFlags
  obtain ⟨space,keep,count⟩ := stored_headroom b dst v off n room plainFlags
  refine ⟨out,?_,q,run⟩
  rw [← eq]
  exact ⟨⟨space.rebase (keep h.capacity.context),count,store_tables _ _ _ _ plainFlags⟩,keep⟩

theorem stage_read (s : ParkSeeds) (b : SessionBuilder) (ctx src : Value) (ty : Ty) (off : Int32)
    (n : Nat) (h : Headroom b.raw ctx.id (n+1)) (addr : InRange src.id b.raw.f.vals.size) :
    ∃ out : Binding, Staged b out.2 ctx n ∧ InRange out.1.id out.2.raw.f.vals.size ∧
      Stable (fun k => (parkOps s k).read b ty plainFlags src off)
        (fun k => «ins_load$fuel» k b ty plainFlags src off) out := by
  have run := (load_exact s.arithmetic b ctx n ty plainFlags src off h.capacity addr).1
  let d := loadRow ty plainFlags off
  obtain ⟨out,eq,room⟩ := preparation_step b ctx src n d ty.code h
  obtain ⟨_,live,keep,_⟩ := single_headroom b.raw ctx.id n 1 d #[src.id] ty.code h
    (by decide) (by change 1 ≤ 1; decide)
  refine ⟨out,?_⟩
  rw [← eq] at room ⊢
  exact ⟨⟨room,keep⟩,live,run⟩

theorem staged_request (s : ParkSeeds) (tail : EffectTail) (r : Request) (ty : UInt32)
    (n reserve : Nat) (p : Preparation) (b : SessionBuilder) (h : PreparedCall r ty n p)
    (staged : Staged p.2 b r.ctx (reserve+parkSpace)) :
    ∃ out, Returned r reserve out ∧ Keeps b out.2 ∧
      Stable (fun k => emitPark (parkOps (withEffects s tail) k) (fromPreparation r p) b)
      (fun k => parkFuel k (fromPreparation r p) b) out := by
  obtain ⟨out,hout,kept,run⟩ := park_returns s tail (fromPreparation r p) b ty reserve staged.room
    (staged.keeps h.evidence) (by rw [staged.blocks]; exact h.target) (transfer_signature staged.imports h.signature)
  exact ⟨out,⟨hout.room,hout.value,hout.base,hout.error,hout.cancel,hout.join,hout.mode,hout.stage⟩,kept,run⟩

end Resumption.Vesper.Session
