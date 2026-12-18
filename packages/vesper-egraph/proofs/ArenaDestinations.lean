namespace Resumption.Vesper.Session
open Transfer ResumeEquations

theorem next_block (b : Builder) (ctx : UInt32) (n : Nat) (h : Headroom b ctx (n+1)) :
    Headroom (created b) ctx n := by
  have count : (created b).f.blocks.size = b.f.blocks.size + 1 := Array.size_push _
  have room := h.blocks
  have dests := h.dests
  have bound : b.status.size ≤ b.f.blocks.size := h.status
  have cap := reduce_capacity h.capacity (Nat.le_succ n)
  refine ⟨⟨cap.ready,⟨cap.writable.position,cap.writable.openBlock,cap.writable.fits⟩,
    ?_,cap.context,cap.insts,cap.args,cap.vals,cap.results⟩,
    grow_rows b h.rows (by omega),?_,?_,?_⟩
  · rw [count]
    exact Nat.lt_succ_of_lt cap.inside
  · unfold IndexedStatus
    rw [count]
    exact Nat.le_succ_of_le bound
  · rw [count]
    omega
  change b.f.dests.size + 2*n ≤ invalid.toNat
  omega

theorem still_waiting (b : Builder) (id : UInt32) (rows : RowsReady b)
    (lt : id.toNat < b.f.blocks.size) (wait : Waiting b.ssa id) :
    Waiting (created b).ssa id := by
  have small : (w id).toNat < b.ssa.sealed.size := by rw [widen,rows.sealedSize]; exact lt
  have inside : (w id).toNat < b.ssa.undef.size := by rw [widen,rows.undefSize]; exact lt
  constructor
  · simp only [«Ssa::is_sealed»,«$block_Ssa::is_sealed_0»,created,extendSsa,blank,
      Array.getElem?_push_lt small]
    simpa only [«Ssa::is_sealed»,«$block_Ssa::is_sealed_0»,blank,Array.getElem?_eq_getElem small] using wait.fresh
  · simp only [vacant,created,extendSsa,blank,Array.getElem?_push_lt inside]
    simpa only [vacant,blank,Array.getElem?_eq_getElem inside] using wait.free

structure Destinations where
  value : Block
  error : Block
  cancel : Block
  join : Block
  rest : Block
  finalTest : Block
  builder : SessionBuilder

def allocate (fresh : SessionBuilder → Placement) (b : SessionBuilder) : Destinations :=
  let v := fresh b
  let e := fresh v.2
  let x := fresh e.2
  let j := fresh x.2
  let r := fresh j.2
  let t := fresh r.2
  ⟨v.1,e.1,x.1,j.1,r.1,t.1,t.2⟩

noncomputable def allocateFuel (k : Nat) (b : SessionBuilder) : Option Destinations := do
  let v ← «create_block$fuel» k b
  let e ← «create_block$fuel» k v.2
  let x ← «create_block$fuel» k e.2
  let j ← «create_block$fuel» k x.2
  let r ← «create_block$fuel» k j.2
  let t ← «create_block$fuel» k r.2
  return ⟨v.1,e.1,x.1,j.1,r.1,t.1,t.2⟩

abbrev errorOffset : Nat := 1
abbrev cancelOffset : Nat := errorOffset + 1
abbrev joinOffset : Nat := cancelOffset + 1
abbrev restOffset : Nat := joinOffset + 1
abbrev finalTestOffset : Nat := restOffset + 1
abbrev routeBlocks : Nat := finalTestOffset + 1

structure Allocated (b : Builder) (ctx : UInt32) (n : Nat) (d : Destinations) : Prop where
  room : Headroom d.builder.raw ctx n
  values : d.builder.raw.f.vals = b.f.vals
  count : d.builder.raw.f.blocks.size = b.f.blocks.size + routeBlocks
  limit : d.builder.raw.status.size ≤ b.f.blocks.size
  pos : d.builder.raw.position.toNat < b.f.blocks.size
  value : d.value.id.toNat = b.f.blocks.size
  error : d.error.id.toNat = b.f.blocks.size + errorOffset
  cancel : d.cancel.id.toNat = b.f.blocks.size + cancelOffset
  join : d.join.id.toNat = b.f.blocks.size + joinOffset
  rest : d.rest.id.toNat = b.f.blocks.size + restOffset
  finalTest : d.finalTest.id.toNat = b.f.blocks.size + finalTestOffset
  restWait : Waiting d.builder.raw.ssa d.rest.id
  finalWait : Waiting d.builder.raw.ssa d.finalTest.id

theorem new_index (b : SessionBuilder) (rows : RowsReady b.raw) :
    (unswitched b).1.id.toNat = b.raw.f.blocks.size ∧
    (unswitched b).2.raw.f.blocks.size = b.raw.f.blocks.size + 1 :=
  ⟨Transfer.narrow _ (Nat.lt_trans rows.fits invalid.toNat_lt), Array.size_push _⟩

structure Added (b : Builder) (ctx : UInt32) (n : Nat) (p : Placement) : Prop where
  space : Headroom p.2.raw ctx n
  index : p.1.id.toNat = b.f.blocks.size
  size : p.2.raw.f.blocks.size = b.f.blocks.size + 1
  vals : p.2.raw.f.vals = b.f.vals
  status : p.2.raw.status = b.status
  position : p.2.raw.position = b.position
  pending : Waiting p.2.raw.ssa p.1.id
  kept : ∀ id : UInt32, id.toNat < b.f.blocks.size → Waiting b.ssa id → Waiting p.2.raw.ssa id

theorem add_destination (s : ParkSeeds) (b : SessionBuilder) (ctx : UInt32) (n : Nat)
    (h : Headroom b.raw ctx (n+1)) :
    ∃ p, Added b.raw ctx n p ∧ Stable (fun k => (parkOps s k).fresh b)
      (fun k => «create_block$fuel» k b) p := by
  obtain ⟨i,c⟩ := new_index b h.rows
  exact ⟨unswitched b,⟨next_block _ _ _ h,i,c,rfl,rfl,rfl,awaiting _ h.rows,
    fun id => still_waiting b.raw id h.rows⟩,park_block s b h.capacity.ready h.rows.toAligned⟩

theorem allocate_ready (s : ParkSeeds) (b : SessionBuilder) (ctx : UInt32) (n : Nat)
    (h : Headroom b.raw ctx (n+routeBlocks)) :
    ∃ d, Allocated b.raw ctx n d ∧ Stable (fun k => allocate (parkOps s k).fresh b)
      (fun k => allocateFuel k b) d := by
  obtain ⟨v,hv,qv,av⟩ := add_destination s b ctx (n+5) h
  obtain ⟨e,he,qe,ae⟩ := add_destination s v.2 ctx (n+4) hv.space
  obtain ⟨x,hx,qx,ax⟩ := add_destination s e.2 ctx (n+3) he.space
  obtain ⟨j,hj,qj,aj⟩ := add_destination s x.2 ctx (n+2) hx.space
  obtain ⟨r,hr,qr,ar⟩ := add_destination s j.2 ctx (n+1) hj.space
  obtain ⟨t,ht,qt,at'⟩ := add_destination s r.2 ctx n hr.space
  have cv := hv.size
  have ce := he.size
  have cx := hx.size
  have cj := hj.size
  have cr := hr.size
  have ct := ht.size
  refine ⟨⟨v.1,e.1,x.1,j.1,r.1,t.1,t.2⟩,?_,qv+qe+qx+qj+qr+qt,?_⟩
  · constructor <;> dsimp only
    · exact ht.space
    · rw [ht.vals,hr.vals,hj.vals,hx.vals,he.vals,hv.vals]
    · unfold routeBlocks finalTestOffset restOffset joinOffset cancelOffset errorOffset
      omega
    · rw [ht.status,hr.status,hj.status,hx.status,he.status,hv.status]
      exact h.status
    · rw [ht.position,hr.position,hj.position,hx.position,he.position,hv.position]
      exact h.capacity.inside
    · exact hv.index
    · rw [he.index,cv]
    · rw [hx.index,ce,cv]
      rfl
    · rw [hj.index,cx,ce,cv]
      rfl
    · rw [hr.index,cj,cx,ce,cv]
      rfl
    · rw [ht.index,cr,cj,cx,ce,cv]
      rfl
    · exact ht.kept _ (by rw [hr.index,cr]; omega) hr.pending
    exact ht.pending
  intro k hk
  simp only [allocate,allocateFuel,(av k (by omega)).1,(av k (by omega)).2,
    (ae k (by omega)).1,(ae k (by omega)).2,(ax k (by omega)).1,(ax k (by omega)).2,
    (aj k (by omega)).1,(aj k (by omega)).2,(ar k (by omega)).1,(ar k (by omega)).2,
    (at' k (by omega)).1,(at' k (by omega)).2,Option.bind_eq_bind,Option.bind_some]
  exact ⟨trivial,rfl⟩

end Resumption.Vesper.Session
