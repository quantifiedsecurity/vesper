namespace Resumption.Vesper.Session
open Transfer ResumeEquations

abbrev callCat : UInt32 := 32
def callData (callee : FuncRef) := { row callCat 0 0 with ent := callee.id }
def signature (b : Builder) (callee : FuncRef) := («Func::ext_func» b.f callee.id).sig

def callResult (built : UInt32 × Builder) :=
  (if built.1 == invalid then invalid else «Func::nresults» built.2.f built.1,built.2)

def delivered (b : SessionBuilder) (built : UInt32 × Builder) :=
  ((callResult built).1,{b with raw := built.2})

def invokeRow (b : Builder) (callee : FuncRef) (ctx : Value) :=
  operandRow b (callData callee) #[ctx.id]

def parameter (b : Builder) (ctx : Value) := withArgs b #[ctx.id]

def ParkSignature (b : Builder) (ctx : Value) (callee : FuncRef) (ty : UInt32) :=
  let f := (parameter b ctx).f
  let sig := signature b callee
  («Func::sig_data» f sig).rn = 1 ∧ («Func::sig_return_abi» f sig 0).ty = ty

theorem return_loop (build : Build) (b : Builder) (sig ty : UInt32)
    (d : InstData) (code : («Func::sig_return_abi» b.f sig 0).ty = ty) :
    openInvoke8 build d b sig = callResult (build b d #[ty]) := by
  subst ty
  let out := build b d #[(«Func::sig_return_abi» b.f sig 0).ty]
  change (if out.1 == invalid then (invalid,out.2) else («Func::nresults» out.2.f out.1,out.2)) =
    callResult out
  unfold callResult
  split <;> rfl

theorem call_entry (s : ParkSeeds) (k : Nat) (b : SessionBuilder) (callee : FuncRef) (ctx : Value)
    (ok : Ready b.raw)
    (valid : openX (checksAt s.arithmetic.checks k) b.raw #[ctx.id] = (true,b.raw))
    (pack : openA (args s.arithmetic.operands k) b.raw.f #[ctx.id] = packed b.raw.f #[ctx.id]) :
    callAt s k b callee #[ctx.id] =
      let sig := signature b.raw callee
      let raw := parameter b.raw ctx
      let sd := «Func::sig_data» raw.f sig
      let data := invokeRow b.raw callee ctx
      let build := buildOne s.arithmetic.build k
      let out := if sd.rn == 1 then openInvoke8 build data raw sig
        else openInvoke9 build (returnTypes s k k) data sd raw sig
      (out.1, { b with raw := out.2 }) := by
  simp only [callAt,openInsCall,openCall,openInvoke,no_error _ ok,valid,pack,
    Bool.not_true,Bool.false_eq_true,ite_false]
  rfl

theorem invoke_calls (s : ParkSeeds) (k : Nat) (b : SessionBuilder) (callee : FuncRef) (ctx : Value)
    (ty : UInt32) (ok : Ready b.raw) (abi : ParkSignature b.raw ctx callee ty)
    (valid : openX (checksAt s.arithmetic.checks (k+2)) b.raw #[ctx.id] = (true,b.raw))
    (pack : openA (args s.arithmetic.operands (k+2)) b.raw.f #[ctx.id] = packed b.raw.f #[ctx.id]) :
    callAt s (k+2) b callee #[ctx.id] =
      delivered b (buildOne s.arithmetic.build (k+2) (parameter b.raw ctx)
        (invokeRow b.raw callee ctx) #[ty]) := by
  rw [call_entry s (k+2) b callee ctx ok valid pack]
  dsimp only
  rw [abi.1]
  rw [beq_self_eq_true,ite_eq_left rfl,return_loop _ _ _ ty _ abi.2]
  rfl


-- The single-result branch calls the builder one step after pushing the arguments.
abbrev callBuildSlack : Nat := 6

theorem return_path_one (k : Nat) (b : Builder) (sig ty : UInt32) (d : InstData)
    (code : («Func::sig_return_abi» b.f sig 0).ty = ty)
    (built : UInt32 × Builder)
    (run : «Builder::build$fuel» (k+callBuildSlack) b d #[ty] = some built) :
    «$block_Builder::call_with_8$fuel» (k+7) d b sig = some (callResult built) := by
  unfold callBuildSlack at run
  have result : single ty = #[ty] := rfl
  cases h : built.1 == invalid <;>
    simp only [invalid,«$block_invalid_0»,Id.run,pure] at h <;>
    simp only [«$block_Builder::call_with_8$fuel»,«$block_Builder::call_with_10$fuel»,
      «$block_Builder::call_with_18$fuel»,«$block_Builder::call_with_19$fuel»,
      «$block_Builder::call_with_20$fuel»,code,result,run,Option.bind_eq_bind,
      Option.bind_some,ite_true,ite_false,Bool.false_eq_true,callResult,invalid,«$block_invalid_0»,Id.run,pure,h]

theorem invoke_path (k : Nat) (b : SessionBuilder) (callee : FuncRef) (ctx : Value) (ty : UInt32)
    (ok : Ready b.raw) (abi : ParkSignature b.raw ctx callee ty)
    (check : «Builder::valid_all$fuel» (k+10) b.raw #[ctx.id] = some (true,b.raw))
    (pack : «Func::push_args$fuel» (k+7) b.raw.f #[ctx.id] = some (packed b.raw.f #[ctx.id]))
    (out : UInt32 × Builder)
    (build : «Builder::build$fuel» (k+callBuildSlack) (parameter b.raw ctx) (invokeRow b.raw callee ctx) #[ty] = some out) :
    «ins_call$fuel» (k+18) b callee #[ctx.id] = some (delivered b out) := by
  have run := return_path_one k (parameter b.raw ctx) (signature b.raw callee) ty
    (invokeRow b.raw callee ctx) abi.2 out build
  simp only [«ins_call$fuel»,«Builder::call$fuel»,«$block_Builder::call_0$fuel»,
    «$block_Builder::call_2$fuel»,«$block_Builder::call_3$fuel»,«Builder::call_with$fuel»,
    «$block_Builder::call_with_0$fuel»,«$block_Builder::call_with_2$fuel»,
    «$block_Builder::call_with_3$fuel»,«$block_Builder::call_with_5$fuel»,
    «$block_Builder::call_with_6$fuel»,no_error _ ok,check,pack,Bool.not_true,
    Bool.false_eq_true,ite_false,Option.bind_eq_bind,Option.bind_some]
  let raw := parameter b.raw ctx
  let sig := signature b.raw callee
  let sd := «Func::sig_data» raw.f sig
  let data := invokeRow b.raw callee ctx
  change (((if sd.rn == 1 then «$block_Builder::call_with_8$fuel» (m := Option) (k+7) data raw sig
      else «$block_Builder::call_with_9$fuel» (k+7) data sd raw sig) >>= fun p => pure (p.1,p.2)) >>= fun z =>
      pure (z.1,{b with raw := z.2})) = some (delivered b out)
  have one : sd.rn = 1 := abi.1
  rw [one,beq_self_eq_true,ite_eq_left rfl,run]
  rfl


def called (b : SessionBuilder) (ctx : Value) (callee : FuncRef) (ty : UInt32) :=
  builtArgs b.raw (callData callee) #[ctx.id] ty

theorem invoke_exact (s : ParkSeeds) (b : SessionBuilder) (ctx : Value) (callee : FuncRef)
    (ty : UInt32) (room : Room b.raw 1) (valid : InRange ctx.id b.raw.f.vals.size)
    (abi : ParkSignature b.raw ctx callee ty) :
    Stable (fun k => callAt s k b callee #[ctx.id])
      (fun k => «ins_call$fuel» k b callee #[ctx.id]) (delivered b (called b ctx callee ty)) := by
  have size : b.raw.f.vals.size < 2^64 := by have := room.vals; have := invalid.toNat_lt; omega
  have bound : #[ctx.id].size < 2^64 := by change 1 < 2^64; decide
  obtain ⟨p,check⟩ := all_checked s.arithmetic.checks #[ctx.id] b.raw bound
  have accepted := arguments_iff b.raw size #[ctx.id].toList
  have good : ∀ v ∈ #[ctx.id].toList, InRange v b.raw.f.vals.size := by simp [valid]
  have success : checkedArgs b.raw #[ctx.id].toList = (true,b.raw) :=
    Prod.ext (accepted.1.mpr good) (accepted.2 (accepted.1.mpr good))
  rw [success] at check
  obtain ⟨q,pack⟩ := pack_exact s.arithmetic.operands b.raw.f #[ctx.id] bound
  have ok : Writable (parameter b.raw ctx) :=
    ⟨room.writable.position,room.writable.openBlock,room.writable.fits⟩
  have cat : (invokeRow b.raw callee ctx).cat = callCat := rfl
  have straight : Straight (invokeRow b.raw callee ctx) := by constructor <;> rw [cat] <;> decide
  obtain ⟨r,build⟩ := straight_build _ ok _ straight ty s.arithmetic.build
  refine ⟨p+q+r+18,?_⟩
  intro k hk
  obtain ⟨m,rfl⟩ : ∃ m, k = m+18 := ⟨k-18,by omega⟩
  refine ⟨?_,invoke_path m b callee ctx ty room.ready abi (check (m+10) (by omega)).2
    (pack (m+7) (by omega)).2 _ (build (m+callBuildSlack) (by omega)).2⟩
  dsimp only
  rw [invoke_calls s (m+16) b callee ctx ty room.ready abi (check (m+18) (by omega)).1
    (pack (m+18) (by omega)).1]
  exact congrArg (delivered b) (build (m+18) (by omega)).1

theorem fetch_result (b : SessionBuilder) (out : UInt32 × Builder) (ready : Ready out.2)
    (mark : out.2.last = out.1) (present : out.1 ≠ invalid)
    (live : «Func::result» out.2.f out.1 0 ≠ invalid) :
    inst_result {b with raw := out.2} 0 = bindValue b (oneAnswer out) := by
  have good := beq_eq_false_iff_ne.mpr present
  have result := beq_eq_false_iff_ne.mpr live
  simp only [invalid,«$block_invalid_0»,Id.run,pure] at good result
  simp only [inst_result,«$block_inst_result_0»,«Builder::inst_result»,
    «$block_Builder::inst_result_0»,«$block_Builder::inst_result_2»,
    «$block_Builder::inst_result_3»,«$block_Builder::inst_result_6»,
    «$block_Builder::inst_result_7»,«$block_Builder::inst_result_10»,
    «$block_Builder::inst_result_11»,no_error _ ready,mark,good,result,oneAnswer,
    invalid,«$block_invalid_0»,Id.run,pure,Bool.not_true,Bool.false_eq_true,ite_false]
  rfl

theorem received (b : SessionBuilder) (ctx : Value) (callee : FuncRef) (ty : UInt32)
    (room : Room b.raw 1) :
    let built := called b ctx callee ty
    let call := delivered b built
    call.1 = 1 ∧ inst_result call.2 0 = bindValue b (oneAnswer built) ∧
    Generated b.raw (callData callee) #[ctx.id] ty (oneAnswer built) := by
  let input := parameter b.raw ctx
  let next := ensure input
  obtain ⟨kept,rows,pos⟩ := ensured input
  have size : next.f.insts.size < invalid.toNat := by rw [show next.f.insts = _ from rows]; exact room.insts
  have inside : next.position.toNat < next.f.blocks.size := by
    unfold next
    rw [pos,kept.blocks]
    exact room.inside
  let out := called b ctx callee ty
  have paid : Allocated next (invokeRow b.raw callee ctx) ty out := allocated_one next _ _ size inside
  have gen : Generated b.raw (callData callee) #[ctx.id] ty (oneAnswer out) :=
    typed_one _ _ _ #[ctx.id] room
  have rn : «Func::nresults» out.2.f out.1 = 1 := paid.data.2.2.2.2.2.2.2.1
  have good := beq_eq_false_iff_ne.mpr paid.present
  have live : «Func::result» out.2.f out.1 0 ≠ invalid := by
    have valid := gen.valid.1
    simp only [oneAnswer,good,Bool.false_eq_true,ite_false] at valid
    exact valid
  have ready : Ready out.2 := gen.preserves.ready
  refine ⟨?_,?_,gen⟩
  · change (callResult out).1 = 1
    simp only [callResult,good,Bool.false_eq_true,ite_false,rn]
  · exact fetch_result b out ready paid.marked paid.present live

end Resumption.Vesper.Session
