namespace Resumption.Vesper.Session
open Transfer ResumeEquations

theorem fork_available (b : Builder) (d : Fork) (id : UInt32)
    (ok : Available b id) (ne : id ≠ b.position) : Available (forked b d) id := by
  let mid := ensure (d.pending b)
  let a := n32 b.f.args.size.toUInt64
  let i := n32 b.f.dests.size.toUInt64
  have distinct : id ≠ mid.position := by
    unfold mid
    rw [(ensured _).2.2]
    exact ne
  exact different_mark (branchRecorded mid a i) id mid.position filledStatus _
    (other_status (d.pending b) id ok ne) distinct

theorem route_inputs (b : Builder) (ctx : UInt32) (n : Nat) (c : Value) (yes no : Block)
    (ok : Headroom b ctx (n+1)) (cond : InRange c.id b.f.vals.size)
    (y : InRange yes.id b.f.blocks.size) (z : InRange no.id b.f.blocks.size) :
    Small b ∧ (splitAt c yes no).Checked b ∧ (splitAt c yes no).Space b := by
  have g := budget_guard b ctx c.id no.id n ok cond z
  have width := Nat.lt_trans g.rows.fits (Nat.lt_trans invalid.toNat_lt (by decide : 2^32 < 2^64))
  exact ⟨⟨by rw [g.ready.1]; decide,width,g.values⟩,
    ⟨cond,y,z,by change 0 < 2^64; decide,by change 0 < 2^64; decide,
      by simp [splitAt],by simp [splitAt]⟩,
    ⟨g.insts,g.inside,g.dests,g.args⟩⟩

structure Selected (b t : Builder) (ctx : UInt32) (n : Nat) (id : UInt32) : Prop where
  room : Headroom t ctx n
  position : t.position = id
  blocks : t.f.blocks.size = b.f.blocks.size
  values : t.f.vals = b.f.vals
  available : ∀ x, Available b x → x ≠ b.position → Available t x
  pending : ∀ x, Waiting b.ssa x → Waiting t.ssa x

structure Routed (b t : Builder) : Prop where
  insts : t.f.insts.size = b.f.insts.size + 1
  args : t.f.args.size = b.f.args.size + 1
  results : t.f.results = b.f.results
  dests : t.f.dests.size = b.f.dests.size + 2
  blocks : t.f.blocks.size = b.f.blocks.size
  values : t.f.vals = b.f.vals

theorem route_space (b t : Builder) (ctx id : UInt32) (n : Nat)
    (ok : Headroom b ctx (n+1)) (ready : Ready t) (rows : RowsReady t) (status : IndexedStatus t)
    (live : InRange id t.f.blocks.size) (avail : Available t id) (h : Routed b t) :
    Headroom { t with position := id } ctx n := by
  have width := Nat.lt_trans rows.fits (Nat.lt_trans invalid.toNat_lt (by decide : 2^32 < 2^64))
  have a := ok.capacity
  have fits : t.status.size < 2^64 := Nat.lt_of_le_of_lt status width
  refine ⟨⟨ready,⟨live.1,open_target _ _ avail,fits⟩,live.2,?_,?_,?_,?_,?_⟩,
    ⟨⟨rows.fits,rows.sync⟩,rows.sealedSize,rows.undefSize⟩,status,?_,?_⟩
  all_goals dsimp only
  · rw [h.values]; exact a.context
  · rw [h.insts]; have := a.insts; omega
  · rw [h.args]; have := a.args; omega
  · rw [h.values]; have := a.vals; omega
  · rw [h.results]; have := a.results; omega
  · rw [h.blocks]; have := ok.blocks; omega
  rw [h.dests]; have := ok.dests; omega

theorem selected_ready (b : SessionBuilder) (ctx : UInt32) (n : Nat) (c : Value) (yes no x : Block)
    (ok : Headroom b.raw ctx (n+1)) (cond : InRange c.id b.raw.f.vals.size)
    (y : InRange yes.id b.raw.f.blocks.size) (z : InRange no.id b.raw.f.blocks.size)
    (target : Target b.raw x.id) :
    Selected b.raw (select b (splitAt c yes no) x).raw ctx n x.id := by
  let d := splitAt c yes no
  let t := forked b.raw d
  obtain ⟨small,checked,space⟩ := route_inputs _ _ _ _ _ _ ok cond y z
  have a := ok.capacity
  have ready : Ready t := fork_ready _ d a.ready a.writable
  have rows : RowsReady t := split_rows _ d ok.rows space checked
  obtain ⟨_,flags,free,blocks,values,dests,args⟩ := fork_shapes _ d space ok.rows.sync checked
  have live : InRange x.id t.f.blocks.size := by unfold t; rw [blocks]; exact target.inside
  have width : t.f.blocks.size < 2^64 := by unfold t; rw [blocks]; exact small.blocks
  have avail : Available t x.id := fork_available b.raw d x.id target.openSlot target.other
  have status : IndexedStatus t := by
    unfold IndexedStatus t
    rw [blocks]
    exact fork_status b.raw d b.raw.f.blocks.size a.inside ok.status
  have h : Routed b.raw t := ⟨(branch_stored _ d space).count,args,
    fork_results _ d a.writable a.ready,dests,blocks,values⟩
  have room := route_space _ _ _ _ _ ok ready rows status live avail h
  change Selected b.raw (switch (splitOut b d).2 x).raw ctx n x.id
  rw [switch_result (splitOut b d).2 x ready width live]
  exact ⟨room,rfl,blocks,values,fun id => fork_available b.raw d id,fun _ h => h.move flags free⟩

theorem untouched_row {α : Type} (a : Array α) (x y : UInt32) (v : α) (ne : x ≠ y) :
    (a.setIfInBounds (w y).toNat v)[(w x).toNat]? = a[(w x).toNat]? := by
  have different : (w x).toNat ≠ (w y).toNat := by
    rw [widen,widen]
    exact fun h => ne (UInt32.toNat.inj h)
  unfold Array.setIfInBounds
  split
  · simp only [Array.getElem?_set,Ne.symm different,ite_false]
  rfl

theorem waiting_after (a : Ssa) (f : Func) (x y : UInt32) (ne : x ≠ y) (h : Waiting a x) :
    Waiting (emptySeal (blank a) f y) x := by
  constructor
  · simp only [«Ssa::is_sealed»,«$block_Ssa::is_sealed_0»,emptySeal]
    split <;> simp only [finishedSeal,singlePred,marked,blank,untouched_row _ x y _ ne] <;> exact h.fresh
  simp only [vacant,emptySeal]
  split <;> simp only [finishedSeal,singlePred,marked,blank,untouched_row _ x y _ ne] <;> exact h.free

theorem sealed_space (b : Builder) (ctx id : UInt32) (n : Nat) (h : Headroom b ctx n) :
    Headroom (sealedBuilder b id) ctx n := by
  have a := h.capacity
  have changed := declared_rows b.ssa b.f id
  exact ⟨⟨a.ready,⟨a.writable.position,a.writable.openBlock,a.writable.fits⟩,
    a.inside,a.context,a.insts,a.args,a.vals,a.results⟩,
    ⟨⟨h.rows.fits,(congrArg Array.size changed.1).trans h.rows.sync⟩,
      changed.2.1.trans h.rows.sealedSize,changed.2.2.trans h.rows.undefSize⟩,
    h.status,h.blocks,h.dests⟩

end Resumption.Vesper.Session
