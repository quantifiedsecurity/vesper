namespace Resumption.Vesper.Session
open Transfer ResumeEquations

def constantRow (ty : Ty) (code : Int64) :=
  { row constantCat 0 ty.code with imm := mask (UInt64.ofInt code.toInt) (lane_bits (lane ty.code)) }

def made (b : SessionBuilder) (ty : Ty) (code : Int64) :=
  bindValue b (oneAnswer (builtArgs b.raw (constantRow ty code) #[] ty.code))

def written (b : SessionBuilder) (ctx v : Value) (off : Int32) (flags : UInt32 := mem_trusted) :=
  saved b (stored b.raw v.id ctx.id off flags)

def Keeps (b c : SessionBuilder) :=
  ∀ {v : UInt32}, InRange v b.raw.f.vals.size → InRange v c.raw.f.vals.size

theorem constant_path (k : Nat) (b : SessionBuilder) (ty : Ty) (code : Int64) :
    «ins_iconst$fuel» (m := Option) (k+wrapperDepth) b ty code =
      (do let r ← «Builder::one$fuel» k b.raw (constantRow ty code) #[] ty.code
          pure (bindValue b r)) := by
  simp only [«ins_iconst$fuel»,«Builder::iconst$fuel»,bind_assoc,pure_bind]
  rfl

theorem make_constant (s : ParkSeeds) (b : SessionBuilder) (ctx : Value) (n : Nat)
    (ty : Ty) (code : Int64) (ok : Capacity b.raw ctx.id (n+1)) :
    ∃ (out : Binding) (q : Nat), made b ty code = out ∧
      Capacity out.2.raw ctx.id n ∧ Keeps b out.2 ∧ InRange out.1.id out.2.raw.f.vals.size ∧
      ∀ k ≥ q, (parkOps s k).lit b ty code = out ∧ «ins_iconst$fuel» k b ty code = some out := by
  have room : Room b.raw 0 := {ok.space.toRoom with args := by have := ok.args; omega}
  have width := Nat.lt_trans room.vals (Nat.lt_trans invalid.toNat_lt (by decide : 2^32 < 2^64))
  have cat : (constantRow ty code).cat = constantCat := rfl
  have fall : Straight (constantRow ty code) := by constructor <;> rw [cat] <;> decide
  obtain ⟨q,run⟩ := single_exact b.raw room.writable room.ready width _ fall ty.code #[]
    (by decide) (by simp) s.arithmetic
  have h := typed_one b.raw (constantRow ty code) ty.code #[] room
  have keeps : Keeps b (made b ty code).2 := by
    intro v live
    simp only [made,bindValue,h.values,Array.size_push]
    exact ⟨live.1,Nat.lt_succ_of_lt live.2⟩
  refine ⟨_,q+wrapperDepth,rfl,?_,keeps,h.valid,?_⟩
  · refine ⟨h.preserves.ready,h.preserves.writable,?_,keeps ok.context,?_,?_,?_,?_⟩
    all_goals simp only [made,bindValue]
    · rw [h.preserves.position,h.preserves.blocks]; exact ok.inside
    · rw [h.count]; have := ok.insts; omega
    · rw [h.args,Array.append_empty]; have := ok.args; omega
    · rw [h.values,Array.size_push]; have := ok.vals; omega
    · rw [h.results,Array.size_push]; have := ok.results; omega
  · intro k hk
    refine ⟨congrArg (bindValue b) (run k (by omega)).1,?_⟩
    rw [show k = k - wrapperDepth + wrapperDepth by omega,constant_path]
    simp only [(run (k-wrapperDepth) (by omega)).2]
    rfl

theorem save_call (many : Many) (b : SessionBuilder) (v ctx : Value) (off : Int32) (flags : UInt32 := mem_trusted) :
    opens (openw many) b flags v ctx off =
      saved b (many b.raw (storeRow off flags) #[v.id,ctx.id]) := by
  rfl

theorem write_field (s : ParkSeeds) (b : SessionBuilder) (ctx : Value) (n : Nat)
    (v : Value) (off : Int32) (ok : Capacity b.raw ctx.id (n+2))
    (valid : InRange v.id b.raw.f.vals.size) (flags : UInt32 := mem_trusted) :
    ∃ (out : Sink) (q : Nat), written b ctx v off flags = out ∧
      Capacity out.2.raw ctx.id n ∧ Keeps b out.2 ∧
      ∀ k ≥ q, (parkOps s k).save b flags v ctx off = out ∧
        «ins_store$fuel» k b flags v ctx off = some out := by
  have room : Room b.raw 2 := {ok.space.toRoom with args := by have := ok.args; omega}
  have width := Nat.lt_trans room.vals (Nat.lt_trans invalid.toNat_lt (by decide : 2^32 < 2^64))
  have cat : (storeRow off flags).cat = storeCat := rfl
  have localRow : LocalRow (storeRow off flags) := by constructor <;> rw [cat] <;> decide
  obtain ⟨q,run⟩ := no_values b.raw room.writable room.ready width _ localRow #[v.id,ctx.id]
    (by change 2 < 2^64; decide) (by simp [valid,ok.context]) s.arithmetic
  have h := record b.raw (storeRow off flags) #[v.id,ctx.id] room
  have writable := after_store b.raw v.id ctx.id off room flags
  have keeps : Keeps b (written b ctx v off flags).2 := by
    intro x live
    simp only [written,saved,stored,h.unchanged]
    exact live
  refine ⟨_,q+storeDepth,rfl,?_,keeps,?_⟩
  · refine ⟨writable.1,writable.2,?_,keeps ok.context,?_,?_,?_,?_⟩
    all_goals simp only [written,saved,stored]
    · rw [h.position,h.blocks]; exact ok.inside
    · rw [h.count]; have := ok.insts; omega
    · rw [h.args,Array.size_append]; have := ok.args
      change b.raw.f.args.size + 2 + n + exitSlots < _
      omega
    · rw [h.unchanged]; have := ok.vals; omega
    · rw [h.results]; have := ok.results; omega
  · intro k hk
    constructor
    · change opens (openw (insertAt s.arithmetic k)) b flags v ctx off = _
      rw [save_call _ _ _ _ _ flags]
      exact congrArg (saved b) (run k (by omega)).1
    rw [show k = k - storeDepth + storeDepth by omega,store_path _ _ _ _ _ flags]
    simp only [(run (k-storeDepth) (by omega)).2]
    rfl


def tables (f : Func) := (f.ext_funcs,f.sigs,f.abi)

theorem link_tables (f : Func) (id : UInt32) :
    tables («Func::append_block» f id).2 = tables f := by
  cases linked : («Func::blk» f id).inserted <;> cases empty : f.llast == invalid <;>
    simp only [invalid,«$block_invalid_0»,Id.run,pure] at empty <;>
    simp only [«Func::append_block»,«$block_Func::append_block_0»,«$block_Func::append_block_2»,
      «$block_Func::append_block_3»,linked,empty] <;> rfl

theorem ready_tables (b : Builder) : tables (ensure b).f = tables b.f := by
  unfold ensure
  split
  · rw [markAt,(mark_fields _ _ _ _).1]
    unfold inserted
    split
    · rfl
    exact link_tables _ _
  rfl

theorem append_tables (f : Func) (i id : UInt32) :
    tables («Func::append_inst» f i id).2 = tables f := by
  cases empty : («Func::blk» f id).last == invalid <;>
    simp only [invalid,«$block_invalid_0»,Id.run,pure] at empty <;>
    simp only [«Func::append_inst»,«$block_Func::append_inst_0»,empty] <;> rfl

theorem locate_tables (f : Func) (i loc : UInt32) :
    tables (if loc != invalid then («Func::set_srcloc» f i loc).2 else f) = tables f := by
  split <;> rfl

theorem build_tables (b : Builder) (d : InstData) (ty : UInt32) :
    tables (builtOne b d ty).2.f = tables b.f := by
  simp only [builtOne,locate_tables,append_tables]
  rfl

theorem place_tables (b : Builder) (d : InstData) :
    tables (installed b d).2.f = tables b.f := by
  have h : tables (Transfer.place b d).f = tables b.f := by
    simp only [Transfer.place,locate_tables,append_tables]
    rfl
  simp only [installed]
  split
  · rw [markAt,(mark_fields _ _ _ _).1]
    exact h
  exact h

theorem constant_tables (b : SessionBuilder) (ty : Ty) (code : Int64) :
    tables (made b ty code).2.raw.f = tables b.raw.f := by
  simp only [made,bindValue,oneAnswer,builtArgs,build_tables,ready_tables]
  rfl

theorem store_tables (b : SessionBuilder) (ctx v : Value) (off : Int32) (flags : UInt32 := mem_trusted) :
    tables (written b ctx v off flags).2.raw.f = tables b.raw.f := by
  simp only [written,saved,stored,commit,place_tables,ready_tables]
  rfl

theorem transfer_signature {b c : Builder} (same : tables c.f = tables b.f)
    {ctx : Value} {callee : FuncRef} {ty : UInt32} (abi : ParkSignature b ctx callee ty) :
    ParkSignature c ctx callee ty := by
  simp only [tables,Prod.mk.injEq] at same
  simp only [ParkSignature,parameter,withArgs,packed,signature,«Func::ext_func»,«$block_Func::ext_func_0»,
    «Func::sig_data»,«$block_Func::sig_data_0»,«Func::sig_return_abi»,«$block_Func::sig_return_abi_0»,
    same.1,same.2.1,same.2.2] at abi ⊢
  exact abi


-- Four literals, five two-operand stores and a unary call.
def requestSpace : Nat := 4 + 5 * 2 + 1

def beforeCall (b : SessionBuilder) (r : Request) :=
  let x := made b ty_i64 r.arg0
  let y := made x.2 ty_i64 r.arg1
  let ev := written y.2 r.ctx r.evidence parkEvidence
  let op := made ev.2 ty_i32 r.op
  let name := written op.2 r.ctx op.1 parkOp
  let flags := made name.2 ty_i32 0
  let clear := written flags.2 r.ctx flags.1 parkFlags
  let first := written clear.2 r.ctx x.1 parkFirst
  (written first.2 r.ctx y.1 parkSecond).2

theorem request_ready (s : ParkSeeds) (r : Request) (b : SessionBuilder) (ty : UInt32)
    (ok : Capacity b.raw r.ctx.id requestSpace)
    (live : InRange r.evidence.id b.raw.f.vals.size)
    (abi : ParkSignature b.raw r.ctx r.callee ty) :
    ∃ (last : SessionBuilder) (q : Nat),
      last = beforeCall b r ∧ Room last.raw 1 ∧ ParkSignature last.raw r.ctx r.callee ty ∧
      ∀ k ≥ q, issue (parkOps s (k+3)) r b =
          bindValue last (oneAnswer (called last r.ctx r.callee ty)) ∧
        issueFuel k r b = some (issue (parkOps s (k+3)) r b) := by
  obtain ⟨x,p₁,e₁,h₁,t₁,vx,a₁⟩ := make_constant s b r.ctx 14 ty_i64 r.arg0 ok
  obtain ⟨y,p₂,e₂,h₂,t₂,vy,a₂⟩ := make_constant s x.2 r.ctx 13 ty_i64 r.arg1 h₁
  obtain ⟨ev,p₃,e₃,h₃,t₃,a₃⟩ := write_field s y.2 r.ctx 11 r.evidence parkEvidence h₂ (t₂ (t₁ live))
  obtain ⟨op,p₄,e₄,h₄,t₄,vo,a₄⟩ := make_constant s ev.2 r.ctx 10 ty_i32 r.op h₃
  obtain ⟨name,p₅,e₅,h₅,t₅,a₅⟩ := write_field s op.2 r.ctx 8 op.1 parkOp h₄ vo
  obtain ⟨flags,p₆,e₆,h₆,t₆,vf,a₆⟩ := make_constant s name.2 r.ctx 7 ty_i32 0 h₅
  obtain ⟨clear,p₇,e₇,h₇,t₇,a₇⟩ := write_field s flags.2 r.ctx 5 flags.1 parkFlags h₆ vf
  obtain ⟨first,p₈,e₈,h₈,t₈,a₈⟩ := write_field s clear.2 r.ctx 3 x.1 parkFirst h₇
    (t₇ (t₆ (t₅ (t₄ (t₃ (t₂ vx))))))
  obtain ⟨last,p₉,e₉,h₉,_,a₉⟩ := write_field s first.2 r.ctx 1 y.1 parkSecond h₈
    (t₈ (t₇ (t₆ (t₅ (t₄ (t₃ vy))))))
  have room : Room last.2.raw 1 := {h₉.space.toRoom with args := by have := h₉.args; omega}
  have good : ParkSignature last.2.raw r.ctx r.callee ty := by
    apply transfer_signature _ abi
    rw [← e₉,store_tables,← e₈,store_tables,← e₇,store_tables,← e₆,constant_tables,
      ← e₅,store_tables,← e₄,constant_tables,← e₃,store_tables,← e₂,constant_tables,← e₁,constant_tables]
  obtain ⟨p,call⟩ := invoke_exact s last.2 r.ctx r.callee ty room h₉.context good
  refine ⟨last.2,p₁+p₂+p₃+p₄+p₅+p₆+p₇+p₈+p₉+p,?_,room,good,?_⟩
  · simp only [beforeCall,e₁,e₂,e₃,e₄,e₅,e₆,e₇,e₈,e₉]
  intro k hk
  have act : (parkOps s (k+3)).invoke last.2 r.callee #[r.ctx.id] =
      delivered last.2 (called last.2 r.ctx r.callee ty) := (call (k+3) (by omega)).1
  simp only [issue,issueFuel,
    (a₁ (k+3) (by omega)).1,(a₁ k (by omega)).2,
    (a₂ (k+3) (by omega)).1,(a₂ k (by omega)).2,
    (a₃ (k+3) (by omega)).1,(a₃ k (by omega)).2,
    (a₄ (k+3) (by omega)).1,(a₄ k (by omega)).2,
    (a₅ (k+3) (by omega)).1,(a₅ k (by omega)).2,
    (a₆ (k+3) (by omega)).1,(a₆ k (by omega)).2,
    (a₇ (k+3) (by omega)).1,(a₇ k (by omega)).2,
    (a₈ (k+3) (by omega)).1,(a₈ k (by omega)).2,
    (a₉ (k+3) (by omega)).1,(a₉ k (by omega)).2,
    act,(call k (by omega)).2,Option.bind_eq_bind,Option.bind_some]
  exact ⟨(received last.2 r.ctx r.callee ty room).2.1,rfl⟩

end Resumption.Vesper.Session
