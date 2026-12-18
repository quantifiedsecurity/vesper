namespace Resumption.Vesper.Session
open Transfer ResumeEquations

theorem branch_results (b : Builder) (a d : UInt32) :
    (branchLayout b a d).results = b.f.results := by
  simp only [branchLayout]
  split <;> exact append_results _ _ _

theorem fork_results (b : Builder) (d : Fork) (ok : Writable b) (ready : Ready b) :
    (forked b d).f.results = b.f.results := by
  have write : Writable (d.pending b) := ⟨ok.position,ok.openBlock,ok.fits⟩
  let mid := ensure (d.pending b)
  let a := n32 b.f.args.size.toUInt64
  let i := n32 b.f.dests.size.toUInt64
  have fields : (forked b d).f = branchLayout mid a i :=
    (mark_fields (branchRecorded mid a i) mid.position filledStatus _).1
  rw [fields,branch_results]
  exact (ensure_ready _ write ready).2.2.2

theorem fork_status (b : Builder) (d : Fork) (n : Nat) (inside : b.position.toNat < n)
    (ok : b.status.size ≤ n) : (forked b d).status.size ≤ n := by
  let mid := ensure (d.pending b)
  obtain ⟨size,pos⟩ := status_bound (d.pending b) n inside ok
  let a := n32 b.f.args.size.toUInt64
  let i := n32 b.f.dests.size.toUInt64
  let out := branchRecorded mid a i
  have small : out.status.size ≤ n := size
  have loc : mid.position.toNat < n := pos
  change (markAt out mid.position filledStatus).status.size ≤ n
  rw [markAt,(mark_fields _ _ _ _).2.2.2.2]
  omega

structure Headroom (b : Builder) (ctx : UInt32) (n : Nat) : Prop where
  capacity : Capacity b ctx n
  rows : RowsReady b
  status : IndexedStatus b
  blocks : b.f.blocks.size + n < invalid.toNat
  dests : b.f.dests.size + 2*n ≤ invalid.toNat

theorem declared_rows (a : Ssa) (f : Func) (id : UInt32) :
    let c := emptySeal (blank a) f id
    c.preds = a.preds ∧ c.sealed.size = a.sealed.size ∧ c.undef.size = a.undef.size := by
  simp only [emptySeal]
  split <;> simp [finishedSeal,singlePred,marked,blank]


theorem fork_shapes (b : Builder) (d : Fork) (space : d.Space b)
    (sync : b.ssa.preds.size = b.f.blocks.size) (checked : d.Checked b) :
    let t := forked b d
    t.ssa.preds.size = b.ssa.preds.size ∧ t.ssa.sealed = b.ssa.sealed ∧
      t.ssa.undef = b.ssa.undef ∧ t.f.blocks.size = b.f.blocks.size ∧
      t.f.vals = b.f.vals ∧ t.f.dests.size = b.f.dests.size + 2 ∧
      t.f.args.size = b.f.args.size + 1 + d.positive.size + d.negative.size := by
  have h := branch_stored b d space
  have rows := record_rows b.ssa d.yes d.no (forked b d).last (by rw [sync]; exact checked.yes.2)
    (by rw [sync]; exact checked.no.2)
  dsimp only
  rw [branch_registered d b space]
  refine ⟨rows.1,rows.2.1,rows.2.2,h.kept.blocks,h.kept.vals,?_,?_⟩
  · rw [h.kept.dests]
    simp only [Fork.pending,Fork.second,Fork.first,packed,push,Array.size_push]
  rw [h.kept.args]
  simp only [Fork.pending,Fork.second,Fork.first,packed,push,Array.size_append]
  rfl

theorem guard_inputs (b : SessionBuilder) (c : Value) (bad : Block)
    (ok : GuardRoom b.raw c.id bad.id) :
    (guardFork b c bad).Space (unswitched b).2.raw := by
  have inside : b.raw.position.toNat < b.raw.f.blocks.size + 1 := Nat.lt_succ_of_lt ok.inside
  refine ⟨ok.insts,?_,ok.dests,ok.args⟩
  change b.raw.position.toNat < (fresh b.raw.f).blocks.size
  rw [fresh,Array.size_push]
  exact inside

theorem budget_guard (b : Builder) (ctx cond bad : UInt32) (n : Nat)
    (ok : Headroom b ctx (n+1)) (live : InRange cond b.f.vals.size)
    (target : InRange bad b.f.blocks.size) : GuardRoom b cond bad := by
  have cap := ok.capacity
  have vals := cap.vals
  have width := invalid.toNat_lt
  have dests := ok.dests
  have args := cap.args
  have insts := cap.insts
  exact ⟨ok.rows,cap.ready,cap.writable,by omega,live,target,by omega,cap.inside,by omega,by omega⟩


structure GuardChange (b t : Builder) : Prop where
  ready : Ready t
  writable : Writable t
  rows : RowsReady t
  status : IndexedStatus t
  inside : t.position.toNat < t.f.blocks.size
  blocks : t.f.blocks.size = b.f.blocks.size + 1
  insts : t.f.insts.size = b.f.insts.size + 1
  dests : t.f.dests.size = b.f.dests.size + 2
  args : t.f.args.size = b.f.args.size + 1
  vals : t.f.vals = b.f.vals
  results : t.f.results = b.f.results

theorem end_guard (b : Builder) (x : UInt32) (n : Nat)
    (ready : Ready b) (rows : RowsReady b) (id : x.toNat = n)
    (live : InRange x b.f.blocks.size) (small : b.status.size ≤ n) :
    let t := sealedBuilder { b with position := x } x
    Ready t ∧ Writable t ∧ RowsReady t ∧ IndexedStatus t ∧ t.position.toNat < t.f.blocks.size := by
  have index := live.2
  have avail : Available b x := by
    unfold Available
    rw [Array.getElem?_eq_none (by omega)]
    simp
  have openSlot := open_target b x avail
  have fit : b.status.size < 2^64 := by have := rows.fits; have := invalid.toNat_lt; omega
  have update := declared_rows b.ssa b.f x
  have aligned : RowsReady (sealedBuilder { b with position := x } x) := by
    refine ⟨⟨rows.fits,?_⟩,?_,?_⟩
    · exact (congrArg Array.size update.1).trans rows.sync
    · exact update.2.1.trans rows.sealedSize
    exact update.2.2.trans rows.undefSize
  exact ⟨ready,⟨live.1,openSlot,fit⟩,aligned,by change b.status.size ≤ b.f.blocks.size; omega,index⟩

theorem split_rows (b : Builder) (d : Fork) (rows : RowsReady b)
    (space : d.Space b) (checked : d.Checked b) : RowsReady (forked b d) := by
  obtain ⟨p,f,u,count,_⟩ := fork_shapes _ _ space rows.sync checked
  refine ⟨⟨by rw [count]; exact rows.fits,by rw [p,count,rows.sync]⟩,?_,?_⟩
  · rw [f,count,rows.sealedSize]
  rw [u,count,rows.undefSize]

theorem grow_rows (b : Builder) (rows : RowsReady b) (fits : b.f.blocks.size + 1 < invalid.toNat) :
    RowsReady (created b) := by
  have count : (created b).f.blocks.size = b.f.blocks.size + 1 := Array.size_push _
  refine ⟨⟨by rw [count]; exact fits,?_⟩,?_,?_⟩
  all_goals simp only [created,extendSsa,fresh,Array.size_push,rows.sync,rows.sealedSize,rows.undefSize]


theorem guard_change (b : SessionBuilder) (c : Value) (bad : Block)
    (ok : GuardRoom b.raw c.id bad.id) (status : IndexedStatus b.raw)
    (fits : b.raw.f.blocks.size + 1 < invalid.toNat) :
    GuardChange b.raw (guarded b c bad).raw := by
  let dest := unswitched b
  let d := guardFork b c bad
  let u := dest.2.raw
  let t := forked u d
  have un : RowsReady u := grow_rows b.raw ok.rows fits
  have id : dest.1.id.toNat = b.raw.f.blocks.size :=
    Transfer.narrow _ (Nat.lt_trans ok.rows.fits invalid.toNat_lt)
  obtain ⟨small,sync,checked,_⟩ := guard_ready b c bad ok
  have write : Writable u := ⟨ok.writable.position,ok.writable.openBlock,ok.writable.fits⟩
  have space : d.Space u := guard_inputs b c bad ok
  have ready : Ready t := fork_ready u d ok.ready write
  have rows : RowsReady t := split_rows u d un space checked
  obtain ⟨_,_,_,blocks,values,dests,args⟩ := fork_shapes u d space sync checked
  have live : InRange dest.1.id t.f.blocks.size := by
    change InRange dest.1.id (forked u d).f.blocks.size
    rw [blocks]
    exact checked.yes
  have bound : t.status.size ≤ b.raw.f.blocks.size :=
    fork_status u d _ ok.inside status
  obtain ⟨r,w,aligned,indexed,inside⟩ := end_guard t dest.1.id _ ready rows id live bound
  have eq : (guarded b c bad).raw = sealedBuilder { t with position := dest.1.id } dest.1.id := by
    have width := Nat.lt_trans rows.fits (Nat.lt_trans invalid.toNat_lt (by decide : 2^32 < 2^64))
    have sw := switch_result (splitOut dest.2 d).2 dest.1 ready width live
    change (closedBlock (switch (splitOut dest.2 d).2 dest.1) dest.1).2.raw = _
    rw [sw]
    rfl
  rw [eq]
  exact ⟨r,w,aligned,indexed,inside,blocks.trans (Array.size_push _),(branch_stored u d space).count,
    dests,args,values,fork_results u d write ok.ready⟩

theorem guard_next (b : SessionBuilder) (ctx c : Value) (bad : Block) (n : Nat)
    (ok : Headroom b.raw ctx.id (n+1)) (live : InRange c.id b.raw.f.vals.size)
    (target : InRange bad.id b.raw.f.blocks.size) :
    let t := (guarded b c bad).raw
    GuardRoom b.raw c.id bad.id ∧ Headroom t ctx.id n ∧ t.f.vals = b.raw.f.vals ∧
      InRange bad.id t.f.blocks.size := by
  have room := budget_guard _ _ _ _ _ ok live target
  have blocks := ok.blocks
  have h := guard_change b c bad room ok.status (by omega)
  have a := ok.capacity
  have dests := ok.dests
  dsimp only
  refine ⟨room,⟨⟨h.ready,h.writable,h.inside,?_,?_,?_,?_,?_⟩,h.rows,h.status,?_,?_⟩,h.vals,?_⟩
  · rw [h.vals]; exact a.context
  · rw [h.insts]; have := a.insts; omega
  · rw [h.args]; have := a.args; omega
  · rw [h.vals]; have := a.vals; omega
  · rw [h.results]; have := a.results; omega
  · rw [h.blocks]; omega
  · rw [h.dests]; omega
  rw [h.blocks]
  exact ⟨target.1,Nat.lt_succ_of_lt target.2⟩


theorem single_headroom (b : Builder) (ctx : UInt32) (n cost : Nat)
    (d : InstData) (vals : I) (ty : UInt32)
    (ok : Headroom b ctx (n+cost)) (positive : 0 < cost) (bound : vals.size ≤ cost) :
    let out := oneAnswer (builtArgs b d vals ty)
    Headroom out.2 ctx n ∧ InRange out.1 out.2.f.vals.size ∧
      (∀ {v}, InRange v b.f.vals.size → InRange v out.2.f.vals.size) ∧
      out.2.f.blocks.size = b.f.blocks.size := by
  have a := ok.capacity
  have room : Room b vals.size := {a.space.toRoom with args := by have := a.args; omega}
  have h := typed_one b d ty vals room
  have e := h.preserves
  let t := (oneAnswer (builtArgs b d vals ty)).2
  have keep : ∀ {v}, InRange v b.f.vals.size → InRange v t.f.vals.size := by
    intro v live
    unfold t
    rw [h.values,Array.size_push]
    exact ⟨live.1,Nat.lt_succ_of_lt live.2⟩
  have active : Capacity t ctx n := by
    refine ⟨e.ready,e.writable,?_,keep a.context,?_,?_,?_,?_⟩
    all_goals unfold t
    · rw [e.position,e.blocks]; exact a.inside
    · rw [h.count]; have := a.insts; omega
    · rw [h.args,Array.size_append]; have := a.args; omega
    · rw [h.values,Array.size_push]; have := a.vals; omega
    · rw [h.results,Array.size_push]; have := a.results; omega
  have rows : RowsReady t := by
    refine ⟨ok.rows.toAligned.extend e,?_,?_⟩
    · unfold t; rw [e.ssa,e.blocks,ok.rows.sealedSize]
    unfold t; rw [e.ssa,e.blocks,ok.rows.undefSize]
  have status : IndexedStatus t := by
    unfold IndexedStatus t
    rw [e.blocks]
    exact (status_bound (withArgs b vals) _ a.inside ok.status).1
  refine ⟨⟨active,rows,status,?_,?_⟩,h.valid,keep,e.blocks⟩
  · rw [e.blocks]; have := ok.blocks; omega
  rw [e.dests]; have := ok.dests; omega

theorem read_next (b : SessionBuilder) (ctx x : Value) (ty : Ty) (off : Int32) (n : Nat)
    (ok : Headroom b.raw ctx.id (n+1)) :
    let out := loaded b ty mem_trusted x off
    Headroom out.2.raw ctx.id n ∧ InRange out.1.id out.2.raw.f.vals.size ∧
      Keeps b out.2 ∧ out.2.raw.f.blocks.size = b.raw.f.blocks.size :=
  single_headroom b.raw ctx.id n 1 (loadRow ty mem_trusted off) #[x.id] ty.code ok (by decide)
    (by change 1 ≤ 1; decide)

theorem compare_next (b : SessionBuilder) (ctx x y : Value) (n : Nat)
    (ok : Headroom b.raw ctx.id (n+2)) :
    let out := compared b x y
    Headroom out.2.raw ctx.id n ∧ InRange out.1.id out.2.raw.f.vals.size ∧
      Keeps b out.2 ∧ out.2.raw.f.blocks.size = b.raw.f.blocks.size :=
  single_headroom b.raw ctx.id n 2 (compareData b.raw cc_eq x.id) #[x.id,y.id]
    (truthy («Builder::ty_of» b.raw x.id)) ok (by decide) (by change 2 ≤ 2; decide)


theorem checked_guard (s : ParkSeeds) (tail : EffectTail) (b : SessionBuilder)
    (ctx c : Value) (bad : Block) (n : Nat)
    (ok : Headroom b.raw ctx.id (n+1)) (live : InRange c.id b.raw.f.vals.size)
    (target : InRange bad.id b.raw.f.blocks.size) :
    ∃ (out : SessionBuilder) (q : Nat), Headroom out.raw ctx.id n ∧ Keeps b out ∧
      InRange bad.id out.raw.f.blocks.size ∧ ∀ k ≥ q,
      guardSignal (parkOps (withEffects s tail) k) b c bad = out ∧
      guardFuel k b c bad = some out := by
  obtain ⟨room,h,vals,active⟩ := guard_next b ctx c bad n ok live target
  obtain ⟨q,run⟩ := guard_exact s tail b c bad room
  exact ⟨_,q,h,fun {_} good => by rw [vals]; exact good,active,run⟩

theorem checked_read (s : ParkSeeds) (b : SessionBuilder) (ctx x : Value)
    (ty : Ty) (off : Int32) (n : Nat) (ok : Headroom b.raw ctx.id (n+1))
    (live : InRange x.id b.raw.f.vals.size) :
    ∃ (out : Binding) (q : Nat), Headroom out.2.raw ctx.id n ∧ Keeps b out.2 ∧
      out.2.raw.f.blocks.size = b.raw.f.blocks.size ∧ InRange out.1.id out.2.raw.f.vals.size ∧
      ∀ k ≥ q, (parkOps s k).read b ty mem_trusted x off = out ∧
      «ins_load$fuel» k b ty mem_trusted x off = some out := by
  obtain ⟨h,v,t,nblocks⟩ := read_next b ctx x ty off n ok
  obtain ⟨q,run⟩ := (load_exact s.arithmetic b ctx n ty mem_trusted x off ok.capacity live).1
  exact ⟨_,q,h,t,nblocks,v,run⟩

theorem checked_echo (s : ParkSeeds) (b : SessionBuilder) (ctx x y : Value)
    (n : Nat) (ok : Headroom b.raw ctx.id (n+2))
    (left : InRange x.id b.raw.f.vals.size) (right : InRange y.id b.raw.f.vals.size) :
    ∃ (out : Binding) (q : Nat), Headroom out.2.raw ctx.id n ∧ Keeps b out.2 ∧
      out.2.raw.f.blocks.size = b.raw.f.blocks.size ∧ InRange out.1.id out.2.raw.f.vals.size ∧
      ∀ k ≥ q, (parkOps s k).compare b cc_eq x y = out ∧
      «ins_icmp$fuel» k b cc_eq x y = some out := by
  obtain ⟨h,v,t,nblocks⟩ := compare_next b ctx x y n ok
  have room : Room b.raw 2 := {ok.capacity.space.toRoom with args := by have := ok.capacity.args; omega}
  obtain ⟨q,run⟩ := echo_exact s b x y room left right
  exact ⟨_,q,h,t,nblocks,v,run⟩

def signalSpace : Nat := 2 + 4 + 2

structure Decoded (r : Request) (n : Nat) (signal : Signal) : Prop where
  space : Headroom signal.builder.raw r.ctx.id n
  kind : InRange signal.kind.id signal.builder.raw.f.vals.size
  value : InRange signal.value.id signal.builder.raw.f.vals.size
  base : InRange signal.base.id signal.builder.raw.f.vals.size
  target : InRange r.violation.id signal.builder.raw.f.blocks.size

theorem decode_ready (s : ParkSeeds) (tail : EffectTail) (r : Request)
    (signal : Binding) (n : Nat) (ok : Headroom signal.2.raw r.ctx.id (n+signalSpace))
    (live : InRange signal.1.id signal.2.raw.f.vals.size)
    (ev : InRange r.evidence.id signal.2.raw.f.vals.size)
    (bad : InRange r.violation.id signal.2.raw.f.blocks.size) :
    ∃ (out : Signal) (q : Nat), Decoded r n out ∧ Keeps signal.2 out.builder ∧ ∀ k ≥ q,
      decodeSignal (parkOps (withEffects s tail) (k+3)) r signal = out ∧
      decodeFuel k r signal = some out := by
  let a := withEffects s tail
  obtain ⟨first,p₁,h₁,t₁,b₁,a₁⟩ := checked_guard s tail signal.2 r.ctx signal.1 r.violation (n+7)
    ok live bad
  obtain ⟨echo,p₂,h₂,t₂,b₂,v₂,a₂⟩ := checked_read a first r.ctx signal.1 ty_i64 signalEvidence (n+6)
    h₁ (t₁ live)
  obtain ⟨same,p₃,h₃,t₃,b₃,v₃,a₃⟩ := checked_echo a echo.2 r.ctx echo.1 r.evidence (n+4)
    h₂ v₂ (t₂ (t₁ ev))
  obtain ⟨next,p₄,h₄,t₄,b₄,a₄⟩ := checked_guard s tail same.2 r.ctx same.1 r.violation (n+3)
    h₃ v₃ (by rw [b₃,b₂]; exact b₁)
  have signalLive := t₄ (t₃ (t₂ (t₁ live)))
  obtain ⟨kind,p₅,h₅,t₅,b₅,v₅,a₅⟩ := checked_read a next r.ctx signal.1 ty_i32 signalKind (n+2)
    h₄ signalLive
  obtain ⟨value,p₆,h₆,t₆,b₆,v₆,a₆⟩ := checked_read a kind.2 r.ctx signal.1 ty_i64 signalValue (n+1)
    h₅ (t₅ signalLive)
  obtain ⟨base,p₇,h₇,t₇,b₇,v₇,a₇⟩ := checked_read a value.2 r.ctx signal.1 r.ptr signalBase n
    h₆ (t₆ (t₅ signalLive))
  have active : InRange r.violation.id base.2.raw.f.blocks.size := by rw [b₇,b₆,b₅]; exact b₄
  refine ⟨⟨kind.1,value.1,base.1,base.2⟩,p₁+p₂+p₃+p₄+p₅+p₆+p₇,⟨h₇,t₇ (t₆ v₅),t₇ v₆,v₇,active⟩,
    fun {_} h => t₇ (t₆ (t₅ (t₄ (t₃ (t₂ (t₁ h)))))),?_⟩
  intro k hk
  simp only [a] at a₂ a₃ a₅ a₆ a₇
  simp only [decodeSignal,decodeFuel,
    (a₁ (k+3) (by omega)).1,(a₁ k (by omega)).2,
    (a₂ (k+3) (by omega)).1,(a₂ k (by omega)).2,
    (a₃ (k+3) (by omega)).1,(a₃ k (by omega)).2,
    (a₄ (k+3) (by omega)).1,(a₄ k (by omega)).2,
    (a₅ (k+3) (by omega)).1,(a₅ k (by omega)).2,
    (a₆ (k+3) (by omega)).1,(a₆ k (by omega)).2,
    (a₇ (k+3) (by omega)).1,(a₇ k (by omega)).2,
    Option.bind_eq_bind,Option.bind_some]
  exact ⟨trivial,rfl⟩

end Resumption.Vesper.Session
