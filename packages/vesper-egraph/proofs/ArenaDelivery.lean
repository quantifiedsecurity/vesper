namespace Resumption.Vesper.Session
open Transfer ResumeEquations

theorem store_state (b : Builder) (v ctx : UInt32) (off : Int32) (room : Room b 2) (flags : UInt32 := mem_trusted) :
    let t := (stored b v ctx off flags).2
    t.ssa = b.ssa ∧ t.f.dests = b.f.dests := by
  have w : Writable (withArgs b #[v,ctx]) :=
    ⟨room.writable.position,room.writable.openBlock,room.writable.fits⟩
  let next := ensure (withArgs b #[v,ctx])
  have saved := (ensure_ready _ w room.ready).2.2.1
  obtain ⟨kept,rows,pos⟩ := ensured (withArgs b #[v,ctx])
  have size : next.f.insts.size < invalid.toNat := by rw [show next.f.insts = _ from rows]; exact room.insts
  have inside : next.position.toNat < next.f.blocks.size := by
    unfold next
    rw [pos,kept.blocks]
    exact room.inside
  have h := (read_back next (operandRow b (storeRow off flags) #[v,ctx]) size inside).1
  have term : is_terminator (operandRow b (storeRow off flags) #[v,ctx]).cat = false := rfl
  simp only [stored,commit,installed,term,Bool.false_eq_true,ite_false]
  exact ⟨saved,h.dests.trans kept.dests⟩

theorem stored_headroom (b : SessionBuilder) (ctx v : Value) (off : Int32)
    (n : Nat) (ok : Headroom b.raw ctx.id (n+2)) (flags : UInt32 := mem_trusted) :
    let out := (written b ctx v off flags).2
    Headroom out.raw ctx.id n ∧ Keeps b out ∧ out.raw.f.blocks.size = b.raw.f.blocks.size := by
  have a := ok.capacity
  have room : Room b.raw 2 := {a.space.toRoom with args := by have := a.args; omega}
  let t := (stored b.raw v.id ctx.id off flags).2
  have h := record b.raw (storeRow off flags) #[v.id,ctx.id] room
  have writable := after_store b.raw v.id ctx.id off room flags
  obtain ⟨ssa,dests⟩ := store_state b.raw v.id ctx.id off room flags
  have rows : RowsReady t := by
    refine ⟨(committed _ _ _ room ok.rows.toAligned).2,?_,?_⟩
    · change t.ssa.sealed.size = t.f.blocks.size
      rw [show t.ssa = _ from ssa,show t.f.blocks.size = _ from h.blocks,ok.rows.sealedSize]
    rw [show t.ssa = _ from ssa,show t.f.blocks.size = _ from h.blocks,ok.rows.undefSize]
  have next : Capacity t ctx.id n := by
    refine ⟨writable.1,writable.2,?_,?_,?_,?_,?_,?_⟩
    all_goals unfold t stored
    · rw [h.position,h.blocks]; exact a.inside
    · rw [h.unchanged]; exact a.context
    · rw [h.count]; have := a.insts; omega
    · rw [h.args,Array.size_append]; have := a.args
      change b.raw.f.args.size + 2 + n + exitSlots < _
      omega
    · rw [h.unchanged]; have := a.vals; omega
    · rw [h.results]; have := a.results; omega
  have size : t.f.blocks.size = b.raw.f.blocks.size := h.blocks
  have dest : t.f.dests = b.raw.f.dests := dests
  have state : Headroom t ctx.id n := by
    refine ⟨next,rows,status_commit _ _ _ room ok.status,?_,?_⟩
    · rw [size]; have := ok.blocks; omega
    rw [dest]; have := ok.dests; omega
  refine ⟨state,?_,size⟩
  intro x live
  simp only [written,saved,stored,h.unchanged]
  exact live

theorem immediate_headroom (b : SessionBuilder) (ctx : Value) (ty : Ty) (v : Int64)
    (n : Nat) (ok : Headroom b.raw ctx.id (n+1)) :
    let out := (made b ty v).2
    Headroom out.raw ctx.id n ∧ Keeps b out ∧ out.raw.f.blocks.size = b.raw.f.blocks.size := by
  obtain ⟨h,_,t,c⟩ := single_headroom b.raw ctx.id n 1 (constantRow ty v) #[] ty.code ok
    (by decide) (by change 0 ≤ 1; decide)
  exact ⟨h,t,c⟩

theorem stored_step (b : SessionBuilder) (ctx v : Value) (off : Int32)
    (n : Nat) (ok : Headroom b.raw ctx.id (n+2)) :
    ∃ out, written b ctx v off = out ∧ Headroom out.2.raw ctx.id n ∧ Keeps b out.2 ∧
      out.2.raw.f.blocks.size = b.raw.f.blocks.size :=
  ⟨_,rfl,stored_headroom b ctx v off n ok⟩

theorem immediate_step (b : SessionBuilder) (ctx : Value) (ty : Ty) (v : Int64)
    (n : Nat) (ok : Headroom b.raw ctx.id (n+1)) :
    ∃ out, made b ty v = out ∧ Headroom out.2.raw ctx.id n ∧ Keeps b out.2 ∧
      out.2.raw.f.blocks.size = b.raw.f.blocks.size :=
  ⟨_,rfl,immediate_headroom b ctx ty v n ok⟩

theorem before_space (r : Request) (b : SessionBuilder) (n : Nat)
    (ok : Headroom b.raw r.ctx.id (n+requestSpace)) :
    let out := beforeCall b r
    Headroom out.raw r.ctx.id (n+1) ∧ Keeps b out ∧ out.raw.f.blocks.size = b.raw.f.blocks.size := by
  obtain ⟨x,e₁,h₁,t₁,b₁⟩ := immediate_step b r.ctx ty_i64 r.arg0 (n+14) ok
  obtain ⟨y,e₂,h₂,t₂,b₂⟩ := immediate_step x.2 r.ctx ty_i64 r.arg1 (n+13) h₁
  obtain ⟨ev,e₃,h₃,t₃,b₃⟩ := stored_step y.2 r.ctx r.evidence parkEvidence (n+11) h₂
  obtain ⟨op,e₄,h₄,t₄,b₄⟩ := immediate_step ev.2 r.ctx ty_i32 r.op (n+10) h₃
  obtain ⟨name,e₅,h₅,t₅,b₅⟩ := stored_step op.2 r.ctx op.1 parkOp (n+8) h₄
  obtain ⟨flags,e₆,h₆,t₆,b₆⟩ := immediate_step name.2 r.ctx ty_i32 0 (n+7) h₅
  obtain ⟨clear,e₇,h₇,t₇,b₇⟩ := stored_step flags.2 r.ctx flags.1 parkFlags (n+5) h₆
  obtain ⟨first,e₈,h₈,t₈,b₈⟩ := stored_step clear.2 r.ctx x.1 parkFirst (n+3) h₇
  obtain ⟨last,e₉,h₉,t₉,b₉⟩ := stored_step first.2 r.ctx y.1 parkSecond (n+1) h₈
  simp only [beforeCall,e₁,e₂,e₃,e₄,e₅,e₆,e₇,e₈,e₉]
  exact ⟨h₉,fun {_} h => t₉ (t₈ (t₇ (t₆ (t₅ (t₄ (t₃ (t₂ (t₁ h)))))))),
    b₉.trans (b₈.trans (b₇.trans (b₆.trans (b₅.trans (b₄.trans (b₃.trans (b₂.trans b₁)))))))⟩

theorem issued_signal (s : ParkSeeds) (r : Request) (b : SessionBuilder) (ty : UInt32)
    (n : Nat) (ok : Headroom b.raw r.ctx.id (n+requestSpace))
    (ev : InRange r.evidence.id b.raw.f.vals.size) (bad : InRange r.violation.id b.raw.f.blocks.size)
    (abi : ParkSignature b.raw r.ctx r.callee ty) :
    ∃ (out : Binding) (q : Nat), Headroom out.2.raw r.ctx.id n ∧ InRange out.1.id out.2.raw.f.vals.size ∧
      InRange r.evidence.id out.2.raw.f.vals.size ∧ InRange r.violation.id out.2.raw.f.blocks.size ∧
      Keeps b out.2 ∧ ∀ k ≥ q, issue (parkOps s (k+3)) r b = out ∧ issueFuel k r b = some out := by
  obtain ⟨last,q,eq,_,_,run⟩ := request_ready s r b ty
    (reduce_capacity ok.capacity (by omega)) ev abi
  have avail := before_space r b n ok
  rw [← eq] at avail
  obtain ⟨h,kept,blocks⟩ := avail
  obtain ⟨ready,valid,keep,count⟩ :=
    single_headroom last.raw r.ctx.id n 1 (callData r.callee) #[r.ctx.id] ty h
      (by decide) (by change 1 ≤ 1; decide)
  refine ⟨bindValue last (oneAnswer (called last r.ctx r.callee ty)),
    q,ready,valid,keep (kept ev),?_,fun {_} live => keep (kept live),?_⟩
  · rw [← blocks,← count] at bad
    exact bad
  intro k hk
  exact ⟨(run k hk).1,(run k hk).2.trans (congrArg some (run k hk).1)⟩

theorem through_response (s : ParkSeeds) (tail : EffectTail) (r : Request) (b : SessionBuilder)
    (ty : UInt32) (n : Nat) (ok : Headroom b.raw r.ctx.id (n+signalSpace+requestSpace))
    (ev : InRange r.evidence.id b.raw.f.vals.size) (bad : InRange r.violation.id b.raw.f.blocks.size)
    (abi : ParkSignature b.raw r.ctx r.callee ty) :
    ∃ (out : Signal) (q : Nat), Decoded r n out ∧ Keeps b out.builder ∧ ∀ k ≥ q,
      let c := parkOps (withEffects s tail) (k+3)
      decodeSignal c r (issue c r b) = out ∧ parkFuel (k+3) r b = routeFuel k r out := by
  obtain ⟨signal,p,h,live,e,t,first,run⟩ := issued_signal (withEffects s tail) r b ty (n+signalSpace) ok ev bad abi
  obtain ⟨out,q,valid,last,agree⟩ := decode_ready s tail r signal n h live e t
  refine ⟨out,p+q,valid,fun {_} z => last (first z),?_⟩
  intro k hk
  simp only [park_path,(run k (by omega)).1,(run k (by omega)).2,Option.bind_eq_bind,
    Option.bind_some,(agree k (by omega)).1,(agree k (by omega)).2]
  exact ⟨trivial,trivial⟩

end Resumption.Vesper.Session
