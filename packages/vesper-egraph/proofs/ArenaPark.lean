namespace Resumption.Vesper.Session
open ResumeEquations Transfer

abbrev Issued := SessionParkEmit × SessionBuilder

structure ParkCalls where
  lit : ConstantCall
  save : SessionBuilder → UInt32 → Value → Value → Int32 → Sink
  invoke : SessionBuilder → FuncRef → I → UInt32 × SessionBuilder
  fresh : SessionBuilder → Placement
  branch : SessionBuilder → Value → Block → Block → Sink
  close : SessionBuilder → Block → Sink
  read : ReadCall
  compare : SessionBuilder → UInt32 → Value → Value → Binding
  test : SessionBuilder → UInt32 → Value → Int64 → Binding
  plus : AddCall

def ParkCalls.fields (c : ParkCalls) : ParkCalls :=
  ⟨fun b t i => rawResult b (c.lit b t i),
   fun b f x p o => rawResult b (c.save b f x p o),
   fun b ref xs => rawResult b (c.invoke b ref xs),
   fun b => rawResult b (c.fresh b),
   fun b x yes no => rawResult b (c.branch b x yes no),
   fun b block => rawResult b (c.close b block),
   readFields c.read,
   fun b cc x y => rawResult b (c.compare b cc x y),
   fun b cc x i => rawResult b (c.test b cc x i),
   addFields c.plus⟩

structure Request where
  ptr : Ty
  callee : FuncRef
  ctx : Value
  evidence : Value
  op : Int64
  arg0 : Int64
  arg1 : Int64
  violation : Block
  buffer : Bool
  staging : Int64

-- Absolute offsets in the context, independently of the generated additions.
abbrev parkEvidence : Int32 := 72
abbrev parkOp : Int32 := 80
abbrev parkFlags : Int32 := 84
abbrev parkFirst : Int32 := 88
abbrev parkSecond : Int32 := 96
abbrev signalEvidence : Int32 := 24
abbrev signalKind : Int32 := 0
abbrev signalValue : Int32 := 8
abbrev signalBase : Int32 := 16
abbrev responseValue : Int64 := 0
abbrev responseError : Int64 := 1
abbrev responseCancel : Int64 := 2

def issue (c : ParkCalls) (r : Request) (b : SessionBuilder) : Binding :=
  let x := c.lit b ty_i64 r.arg0
  let y := c.lit x.2 ty_i64 r.arg1
  let ev := c.save y.2 mem_trusted r.evidence r.ctx parkEvidence
  let op := c.lit ev.2 ty_i32 r.op
  let name := c.save op.2 mem_trusted op.1 r.ctx parkOp
  let flags := c.lit name.2 ty_i32 0
  let clear := c.save flags.2 mem_trusted flags.1 r.ctx parkFlags
  let first := c.save clear.2 mem_trusted x.1 r.ctx parkFirst
  let second := c.save first.2 mem_trusted y.1 r.ctx parkSecond
  let call := c.invoke second.2 r.callee #[r.ctx.id]
  inst_result call.2 0

def guardSignal (c : ParkCalls) (b : SessionBuilder) (cond : Value) (violation : Block) :=
  let dest := c.fresh b
  let split := c.branch dest.2 cond dest.1 violation
  (c.close (switch_to_block split.2 dest.1).2 dest.1).2

structure Signal where
  kind : Value
  value : Value
  base : Value
  builder : SessionBuilder

def decodeSignal (c : ParkCalls) (r : Request) (signal : Binding) : Signal :=
  let live := guardSignal c signal.2 signal.1 r.violation
  let echoed := c.read live ty_i64 mem_trusted signal.1 signalEvidence
  let same := c.compare echoed.2 cc_eq echoed.1 r.evidence
  let accepted := guardSignal c same.2 same.1 r.violation
  let kind := c.read accepted ty_i32 mem_trusted signal.1 signalKind
  let value := c.read kind.2 ty_i64 mem_trusted signal.1 signalValue
  let base := c.read value.2 r.ptr mem_trusted signal.1 signalBase
  ⟨kind.1,value.1,base.1,base.2⟩

def route (c : ParkCalls) (r : Request) (signal : Signal) : Issued :=
  let value := c.fresh signal.builder
  let error := c.fresh value.2
  let cancel := c.fresh error.2
  let join := c.fresh cancel.2
  let rest := c.fresh join.2
  let finalTest := c.fresh rest.2
  let v := c.test finalTest.2 cc_eq signal.kind responseValue
  let vb := c.branch v.2 v.1 value.1 rest.1
  let afterV := c.close (switch_to_block vb.2 rest.1).2 rest.1
  let e := c.test afterV.2 cc_eq signal.kind responseError
  let eb := c.branch e.2 e.1 error.1 finalTest.1
  let afterE := c.close (switch_to_block eb.2 finalTest.1).2 finalTest.1
  let x := c.test afterE.2 cc_eq signal.kind responseCancel
  let xb := c.branch x.2 x.1 cancel.1 r.violation
  let ready := (switch_to_block xb.2 value.1).2
  if r.buffer then
    let stage := c.plus ready signal.base r.staging
    (⟨signal.value,signal.base,error.1,cancel.1,join.1,true,stage.1⟩,stage.2)
  else (⟨signal.value,signal.base,error.1,cancel.1,join.1,false,value_of_word 0⟩,ready)

def emitPark (c : ParkCalls) (r : Request) (b : SessionBuilder) :=
  openParkV (openPark c.lit c.save c.invoke c.fresh c.branch c.close c.read c.compare c.test c.plus)
    b r.ptr r.callee r.ctx r.evidence r.op r.arg0 r.arg1 r.violation r.buffer r.staging

local macro "check_park_chain" : command => `(set_option maxHeartbeats 2000000)

section

check_park_chain
theorem park_calls (c : ParkCalls) (r : Request) (b : SessionBuilder) :
    emitPark c r b = route c.fields r (decodeSignal c.fields r (issue c.fields r b)) := by
  cases r with
  | mk _ _ _ _ _ _ _ _ buffer _ =>
    cases buffer <;>
      simp only [emitPark,openParkV,openPark,route,decodeSignal,guardSignal,issue,ParkCalls.fields,
        readFields,addFields,rawResult,Id.run,pure,inst_result,«$block_inst_result_0»,switch_to_block,
        «$block_switch_to_block_0»,Bool.false_eq_true,ite_true,ite_false] <;> rfl


noncomputable def issueFuel (k : Nat) (r : Request) (b : SessionBuilder) : Option Binding := do
  let x ← «ins_iconst$fuel» k b ty_i64 r.arg0
  let y ← «ins_iconst$fuel» k x.2 ty_i64 r.arg1
  let ev ← «ins_store$fuel» k y.2 mem_trusted r.evidence r.ctx parkEvidence
  let op ← «ins_iconst$fuel» k ev.2 ty_i32 r.op
  let name ← «ins_store$fuel» k op.2 mem_trusted op.1 r.ctx parkOp
  let flags ← «ins_iconst$fuel» k name.2 ty_i32 0
  let clear ← «ins_store$fuel» k flags.2 mem_trusted flags.1 r.ctx parkFlags
  let first ← «ins_store$fuel» k clear.2 mem_trusted x.1 r.ctx parkFirst
  let second ← «ins_store$fuel» k first.2 mem_trusted y.1 r.ctx parkSecond
  let call ← «ins_call$fuel» k second.2 r.callee #[r.ctx.id]
  return inst_result call.2 0

noncomputable def guardFuel (k : Nat) (b : SessionBuilder) (cond : Value) (violation : Block) :
    Option SessionBuilder := do
  let dest ← «create_block$fuel» k b
  let split ← «ins_brif0$fuel» k dest.2 cond dest.1 violation
  let closed ← «seal_block$fuel» k (switch_to_block split.2 dest.1).2 dest.1
  return closed.2

noncomputable def decodeFuel (k : Nat) (r : Request) (signal : Binding) : Option Signal := do
  let live ← guardFuel k signal.2 signal.1 r.violation
  let echoed ← «ins_load$fuel» k live ty_i64 mem_trusted signal.1 signalEvidence
  let same ← «ins_icmp$fuel» k echoed.2 cc_eq echoed.1 r.evidence
  let accepted ← guardFuel k same.2 same.1 r.violation
  let kind ← «ins_load$fuel» k accepted ty_i32 mem_trusted signal.1 signalKind
  let value ← «ins_load$fuel» k kind.2 ty_i64 mem_trusted signal.1 signalValue
  let base ← «ins_load$fuel» k value.2 r.ptr mem_trusted signal.1 signalBase
  return ⟨kind.1,value.1,base.1,base.2⟩

noncomputable def routeFuel (k : Nat) (r : Request) (signal : Signal) : Option Issued := do
  let value ← «create_block$fuel» k signal.builder
  let error ← «create_block$fuel» k value.2
  let cancel ← «create_block$fuel» k error.2
  let join ← «create_block$fuel» k cancel.2
  let rest ← «create_block$fuel» k join.2
  let finalTest ← «create_block$fuel» k rest.2
  let v ← «ins_icmp_imm$fuel» k finalTest.2 cc_eq signal.kind responseValue
  let vb ← «ins_brif0$fuel» k v.2 v.1 value.1 rest.1
  let afterV ← «seal_block$fuel» k (switch_to_block vb.2 rest.1).2 rest.1
  let e ← «ins_icmp_imm$fuel» k afterV.2 cc_eq signal.kind responseError
  let eb ← «ins_brif0$fuel» k e.2 e.1 error.1 finalTest.1
  let afterE ← «seal_block$fuel» k (switch_to_block eb.2 finalTest.1).2 finalTest.1
  let x ← «ins_icmp_imm$fuel» k afterE.2 cc_eq signal.kind responseCancel
  let xb ← «ins_brif0$fuel» k x.2 x.1 cancel.1 r.violation
  let ready := (switch_to_block xb.2 value.1).2
  if r.buffer then
    let stage ← «ins_iadd_imm$fuel» k ready signal.base r.staging
    return (⟨signal.value,signal.base,error.1,cancel.1,join.1,true,stage.1⟩,stage.2)
  else return (⟨signal.value,signal.base,error.1,cancel.1,join.1,false,value_of_word 0⟩,ready)

noncomputable def parkFuel (k : Nat) (r : Request) (b : SessionBuilder) : Option Issued :=
  «session_park_emit_v2$fuel» k b r.ptr r.callee r.ctx r.evidence r.op r.arg0 r.arg1
    r.violation r.buffer r.staging

theorem pair_return {α β : Type} (v : Option (α × β)) :
    (v >>= fun p => pure (p.1,p.2)) = v := by
  cases v <;> rfl

theorem park_path (k : Nat) (r : Request) (b : SessionBuilder) :
    parkFuel (k+3) r b = (issueFuel k r b >>= decodeFuel k r >>= routeFuel k r) := by
  refine Eq.trans ?_ (pair_return (issueFuel k r b >>= decodeFuel k r >>= routeFuel k r))
  simp only [parkFuel,«session_park_emit_v2$fuel»,«$block_session_park_emit_v2_0$fuel»,
    «emit_session_park_emit$fuel»,issueFuel,decodeFuel,guardFuel,routeFuel,
    bind_assoc,pure_bind]
  cases k with
  | zero => rfl
  | succ k =>
    cases r.buffer <;>
      simp only [ «ins_iconst$fuel», «ins_store$fuel», «ins_call$fuel», «create_block$fuel»,
      «ins_brif0$fuel», «seal_block$fuel», «ins_load$fuel», «ins_icmp$fuel», «ins_icmp_imm$fuel»,
      «ins_iadd_imm$fuel», inst_result, «$block_inst_result_0», switch_to_block,
      «$block_switch_to_block_0», Id.run, Bool.false_eq_true, ite_true, ite_false, bind_assoc, pure_bind]
    all_goals rfl

end

-- These are the arguments of the two generated recursive regions. The
-- seal loop consults the resolver only for unresolved block parameters.
abbrev ReturnsLoop := UInt64 → UInt64 → InstData → I → Builder → UInt32 → UInt32 × Builder
abbrev UnresolvedLoop := UInt64 → UInt64 → List → UInt32 → UInt32 → Func → Ssa → Unit × Ssa × Func

structure ParkSeeds where
  arithmetic : ArithmeticSeeds
  declare : Declare
  returns : ReturnsLoop
  unresolved : UnresolvedLoop
  beginLookup : Ssa → UInt32 → UInt32 → Unit × Ssa
  machine : Ssa → Func → UInt32 → UInt32 → UInt32 × Ssa × Func
  effects : Builder → Unit × Builder

def returnTypes (s : ParkSeeds) (k : Nat) : Nat → ReturnsLoop
  | 0 => s.returns
  | n+1 => openInvoke14 (returnTypes s k n) (buildOne s.arithmetic.build k)

def sealParams (s : ParkSeeds) : Nat → UnresolvedLoop
  | 0 => s.unresolved
  | n+1 => openSealOne8 (sealParams s n) s.beginLookup s.machine

def callAt (s : ParkSeeds) (k : Nat) :=
  let check := openX (checksAt s.arithmetic.checks k)
  let pack := openA (args s.arithmetic.operands k)
  let build := buildOne s.arithmetic.build k
  openInsCall (openCall (openInvoke check pack (openInvoke8 build) (openInvoke9 build (returnTypes s k k))))

def closeAt (s : ParkSeeds) (k : Nat) :=
  openSeal (openSealRaw (openSealSsa (openSealOne (sealParams s k))) s.effects)

def forkAt (s : ArithmeticSeeds) (k : Nat) :=
  let pack := openA (args s.operands k)
  openBranch (openQ (openX (checksAt s.checks k)) pack (openD pack) (actualBuild s.build k))

def parkOps (s : ParkSeeds) (k : Nat) : ParkCalls :=
  let a := s.arithmetic
  let c := (nativeAt a s.declare k).calls
  ⟨c.lit,c.store,callAt s k,c.fresh,forkAt a k,closeAt s k,readAt a k,
    openInsIcmp (openI (oneAt a k)),openInsIcmpImm (openRawIcmpImm (oneAt a k)),plusAt a k⟩

theorem park_fields (s : ParkSeeds) (k : Nat) : (parkOps s k).fields = parkOps s k := by
  rfl

theorem emitted_park (s : ParkSeeds) (k : Nat) (r : Request) (b : SessionBuilder)
    (entry : issueFuel k r b = some (issue (parkOps s (k+3)) r b))
    (readback : decodeFuel k r (issue (parkOps s (k+3)) r b) =
      some (decodeSignal (parkOps s (k+3)) r (issue (parkOps s (k+3)) r b)))
    (dispatch : let c := parkOps s (k+3)
                let signal := decodeSignal c r (issue c r b)
                routeFuel k r signal = some (route c r signal)) :
    parkFuel (k+3) r b = some (emitPark (parkOps s (k+3)) r b) := by
  simp only [park_path,park_calls,park_fields,entry,Option.bind_eq_bind,Option.bind_some,readback]
  exact dispatch

end Resumption.Vesper.Session
