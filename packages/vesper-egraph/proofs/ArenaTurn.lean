namespace Resumption.Vesper.Session
open Transfer ResumeEquations

structure ComparedTag (b : Builder) (out : Binding) (ctx : UInt32) (n : Nat) : Prop where
  space : Headroom out.2.raw ctx n
  condition : InRange out.1.id out.2.raw.f.vals.size
  values : ∀ {x}, InRange x b.f.vals.size → InRange x out.2.raw.f.vals.size
  blocks : out.2.raw.f.blocks.size = b.f.blocks.size
  position : out.2.raw.position = b.position
  ssa : out.2.raw.ssa = b.ssa
  available : ∀ x, Available b x → x ≠ b.position → Available out.2.raw x

theorem tested (s : ParkSeeds) (b : SessionBuilder) (ctx x : Value) (v : Int64) (n : Nat)
    (ok : Headroom b.raw ctx.id (n+1)) (live : InRange x.id b.raw.f.vals.size) :
    ∃ out, ComparedTag b.raw out ctx.id n ∧ Stable (fun k => (parkOps s k).test b cc_eq x v)
      (fun k => «ins_icmp_imm$fuel» k b cc_eq x v) out := by
  let d := testData b.raw x v
  let ty := testType b.raw x
  obtain ⟨run,p⟩ := tag_exact s b ctx x v n ok.capacity live
  obtain ⟨h,valid,keep,count⟩ := single_headroom b.raw ctx.id n 1 d #[x.id] ty ok
    (by decide) (by change 1 ≤ 1; decide)
  have e := p.emitted.preserves
  exact ⟨unaryResult b x d ty,⟨h,valid,keep,count,e.position,e.ssa,
    fun id => other_status (withArgs b.raw #[x.id]) id⟩,run⟩

structure Turn (b t : Builder) (ctx : UInt32) (n : Nat) (id : UInt32) : Prop where
  room : Headroom t ctx n
  position : t.position = id
  blocks : t.f.blocks.size = b.f.blocks.size
  values : ∀ {x}, InRange x b.f.vals.size → InRange x t.f.vals.size
  available : ∀ x, Available b x → x ≠ b.position → Available t x
  pending : ∀ x, Waiting b.ssa x → Waiting t.ssa x

theorem turn_state (b t : Builder) (out : Binding) (ctx : UInt32) (n : Nat) (id : UInt32)
    (first : ComparedTag b out ctx (n+1)) (second : Selected out.2.raw t ctx n id) :
    Turn b t ctx n id := by
  refine ⟨second.room,second.position,second.blocks.trans first.blocks,?_,?_,?_⟩
  · intro x live
    rw [second.values]
    exact first.values live
  · intro x ok ne
    exact second.available x (first.available x ok ne) (by rw [first.position]; exact ne)
  intro x h
  exact second.pending x (by rw [first.ssa]; exact h)

def turn (c : ParkCalls) (b : SessionBuilder) (x : Value) (tag : Int64) (yes no dest : Block) :=
  let v := c.test b cc_eq x tag
  switch (c.branch v.2 v.1 yes no).2 dest

noncomputable def turnFuel (k : Nat) (b : SessionBuilder) (x : Value) (tag : Int64)
    (yes no dest : Block) : Option SessionBuilder := do
  let v ← «ins_icmp_imm$fuel» k b cc_eq x tag
  let branch ← «ins_brif0$fuel» k v.2 v.1 yes no
  return switch branch.2 dest

theorem turn_ready (s : ParkSeeds) (b : SessionBuilder) (ctx x : Value) (tag : Int64)
    (yes no dest : Block) (n : Nat) (ok : Headroom b.raw ctx.id (n+2))
    (live : InRange x.id b.raw.f.vals.size) (y : InRange yes.id b.raw.f.blocks.size)
    (z : InRange no.id b.raw.f.blocks.size) (target : Target b.raw dest.id) :
    ∃ t : SessionBuilder, Turn b.raw t.raw ctx.id n dest.id ∧
      Stable (fun k => turn (parkOps s k) b x tag yes no dest)
        (fun k => turnFuel k b x tag yes no dest) t := by
  obtain ⟨v,h,p,test⟩ := tested s b ctx x tag (n+1) ok live
  rw [← h.blocks] at y z
  have next : Target v.2.raw dest.id :=
    ⟨h.space.rows.toAligned,h.space.status,by rw [h.blocks]; exact target.inside,
      by rw [h.position]; exact target.other,h.available _ target.openSlot target.other⟩
  obtain ⟨small,checked,_⟩ := route_inputs _ _ _ _ _ _ h.space h.condition y z
  have a := h.space.capacity
  have preds : v.2.raw.ssa.preds.size < 2^64 := by rw [h.space.rows.sync]; exact small.blocks
  obtain ⟨q,branch⟩ := split_exact s v.2 v.1 yes no small a.ready a.writable preds checked
  have post := selected_ready v.2 ctx.id n v.1 yes no dest h.space h.condition y z next
  refine ⟨select v.2 (splitAt v.1 yes no) dest,turn_state _ _ _ _ _ _ h post,p+q,?_⟩
  intro k hk
  simp only [turn,turnFuel,(test k (by omega)).1,(test k (by omega)).2,
    (branch k (by omega)).1,(branch k (by omega)).2,Option.bind_eq_bind,Option.bind_some]
  exact ⟨rfl,rfl⟩

structure ClosedTurn (b t : Builder) (ctx : UInt32) (n : Nat) (id : UInt32) : Prop where
  room : Headroom t ctx n
  position : t.position = id
  blocks : t.f.blocks.size = b.f.blocks.size
  values : ∀ {x}, InRange x b.f.vals.size → InRange x t.f.vals.size
  available : ∀ x, Available b x → x ≠ b.position → Available t x
  pending : ∀ x, x ≠ id → Waiting b.ssa x → Waiting t.ssa x

def advance (c : ParkCalls) (b : SessionBuilder) (x : Value) (tag : Int64) (yes no : Block) :=
  (c.close (turn c b x tag yes no no) no).2

noncomputable def advanceFuel (k : Nat) (b : SessionBuilder) (x : Value) (tag : Int64)
    (yes no : Block) : Option SessionBuilder := do
  let t ← turnFuel k b x tag yes no no
  let finish ← «seal_block$fuel» k t no
  return finish.2

theorem advance_ready (s : ParkSeeds) (tail : EffectTail) (b : SessionBuilder)
    (ctx x : Value) (tag : Int64) (yes no : Block) (n : Nat)
    (ok : Headroom b.raw ctx.id (n+2)) (live : InRange x.id b.raw.f.vals.size)
    (y : InRange yes.id b.raw.f.blocks.size) (target : Target b.raw no.id)
    (waiting : Waiting b.raw.ssa no.id) :
    ∃ t : SessionBuilder, ClosedTurn b.raw t.raw ctx.id n no.id ∧
      Stable (fun k => advance (parkOps (withEffects s tail) k) b x tag yes no)
        (fun k => advanceFuel k b x tag yes no) t := by
  obtain ⟨v,h,p,branch⟩ := turn_ready (withEffects s tail) b ctx x tag yes no no n ok live y
    target.inside target
  have untouched := h.pending _ waiting
  have valid : CanSeal v.raw no.id := ⟨h.room.capacity.ready,
    Nat.lt_trans h.room.rows.fits (Nat.lt_trans invalid.toNat_lt (by decide : 2^32 < 2^64)),
    by rw [h.blocks]; exact target.inside,untouched.fresh,untouched.free⟩
  obtain ⟨q,finish⟩ := close_exact s tail v no valid
  refine ⟨(closedBlock v no).2,
    ⟨sealed_space _ _ _ _ h.room,h.position,h.blocks,h.values,h.available,
      fun id ne w => waiting_after _ _ _ _ ne (h.pending id w)⟩,p+q,?_⟩
  intro k hk
  simp only [advance,advanceFuel,(branch k (by omega)).1,(branch k (by omega)).2,
    (finish k (by omega)).1,(finish k (by omega)).2,Option.bind_eq_bind,Option.bind_some]
  exact ⟨trivial,rfl⟩

end Resumption.Vesper.Session
