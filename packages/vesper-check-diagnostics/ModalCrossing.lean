namespace Vesper.ModalCorrespondence.Crossing
noncomputable section

def inoutPass : UInt8 := 1
def sinkPass : UInt8 := 2

variable (facts : UInt32 → UInt32 → UInt64) (marks : UInt32 → UInt64)
  (caller missing : UInt32) (lists : Array ListRef) (required : FnNode → UInt32 → UInt64)
  (headName : UInt32 → UInt32) (beyond : UInt32 → UInt64 → UInt64)
  (isSelf : UInt32 → Bool) (receiverBounds : UInt32 → UInt32 → UInt64)
  (foreignCall : UInt32 → Bool) (read : ReadExpr) (prior : Option GateDiagnostic) (selfArg adopted : Bool)
  (id : UInt32) (f : FnNode) (p : ParamNode) (v : Value) (pass : UInt8) (e : ExprNode) (arg : UInt32)

def record (reason : GateReason) (site : ExprNode) : Option GateDiagnostic :=
  prior.or (some ⟨reason, site.start.toUInt64, site.end.toUInt64⟩)

theorem first_error (reason : GateReason) (site : ExprNode) :
    Vesper.fail prior reason site = ((), record prior reason site) := by
  have widen (i : UInt32) : UInt64.ofInt ↑i.toNat = i.toUInt64 := by
    have small := i.toNat_lt
    rw [← UInt64.toNat_inj]
    simp [UInt64.ofInt]
    omega
  cases prior <;> simp [Vesper.fail, reject_gate, Id.run, pure, record, Option.or, widen]

def contended : Bool :=
  if v.bits &&& layout.contended = 0 then false else if v.ty = missing then true
  else (facts v.ty caller ||| marks v.ty) &&& layout.contended != 0

theorem contended_exact :
    definitely_contended facts marks caller missing v = contended facts marks caller missing v := by
  simp [definitely_contended, Id.run, pure]
  rfl

def exclusive := pass == inoutPass && contended facts marks caller missing v

def mode (need : UInt64) : Option GateDiagnostic :=
  if call_conflict v.bits need (exclusive facts marks caller missing v pass) layout then
    record prior .ModeMismatch (read arg)
  else prior

theorem mode_exact (need : UInt64) :
    «$block_argument_crossing_33» need layout marks arg caller missing pass read prior facts v =
      ((), mode facts marks caller missing read prior v pass arg need) := by
  by_cases ex : pass = inoutPass
  · unfold inoutPass at ex
    simp [ex, Id.run, pure, mode, exclusive, inoutPass, contended_exact, first_error]
    split <;> rfl
  · unfold inoutPass at ex
    simp [Id.run, pure, mode, exclusive, inoutPass, first_error, show (pass == 1) = false from beq_eq_false_iff_ne.mpr ex]
    split <;> rfl

def foreignOrder : Bool := v.bits &&& layout.lifo != 0 && pass != Dispatch.inPass && foreignCall f.effects

def diagnostic (need : UInt64) (order : Bool) : Option GateDiagnostic :=
  let state := if order then record prior .Lifo e else prior
  mode facts marks caller missing read state v pass arg need

theorem diagnostic_exact (need : UInt64) (order : Bool) :
    «$block_argument_crossing_24» need layout marks arg caller e missing pass read prior facts v order =
      ((), diagnostic facts marks caller missing read prior v pass e arg need order) := by
  cases order <;> simp [diagnostic, Id.run, pure, first_error, -«$block_argument_crossing_33», mode_exact]

theorem order_exact (need formal : UInt64) (moved : Bool) :
    «$block_argument_crossing_21» need layout moved marks arg caller e f foreignCall missing pass
      read prior facts v formal =
      ((), diagnostic facts marks caller missing read prior v pass e arg need
        (loses_order v.bits need formal moved layout || foreignOrder foreignCall f v pass)) := by
  simp [Id.run, pure, -«$block_argument_crossing_24», diagnostic_exact, foreignOrder, Dispatch.inPass]
  grind

def orderFailure (need : UInt64) : Bool :=
  let moved := pass == sinkPass
  let formal := if moved && (v.bits &&& layout.lifo != 0) then facts p.ty f.generics else 0
  loses_order v.bits need formal moved layout || foreignOrder foreignCall f v pass

theorem required_exact (need : UInt64) :
    «$block_argument_crossing_15» need marks arg caller e f foreignCall missing p pass read prior facts v =
      ((), diagnostic facts marks caller missing read prior v pass e arg need
        (orderFailure facts foreignCall f p v pass need)) := by
  simp [Id.run, pure, GraphRun.actual_layout, -«$block_argument_crossing_21», order_exact,
    orderFailure, sinkPass]
  grind

def demand : UInt64 :=
  let base := if selfArg && list_len lists f.generics != 0 then marks p.ty else required f p.ty
  let shaped := if adopted then beyond (headName p.ty) base else base
  if selfArg || isSelf p.name then shaped ||| receiverBounds id f.name else shaped

def check := argument_crossing facts marks caller missing lists required headName beyond isSelf receiverBounds foreignCall read prior selfArg adopted id f p v pass e arg

theorem check_exact :
    let need := demand marks lists required headName beyond isSelf receiverBounds selfArg adopted id f p
    check facts marks caller missing lists required headName beyond isSelf receiverBounds foreignCall read prior selfArg adopted id f p v pass e arg =
      ((), diagnostic facts marks caller missing read prior v pass e arg need
        (orderFailure facts foreignCall f p v pass need)) := by
  simp [check, argument_crossing, Id.run, pure, -«$block_argument_crossing_15», required_exact, demand]
  grind

theorem rejected :
    let need := demand marks lists required headName beyond isSelf receiverBounds selfArg adopted id f p
    (check facts marks caller missing lists required headName beyond isSelf receiverBounds foreignCall read prior selfArg adopted id f p v pass e arg).2.isSome = true ↔
      prior.isSome = true ∨ callRejected v.bits need (facts p.ty f.generics) (pass == sinkPass)
        (exclusive facts marks caller missing v pass) = true ∨ foreignOrder foreignCall f v pass = true := by
  rw [check_exact]
  cases prior <;> simp [diagnostic, mode, record, Option.or, orderFailure, callRejected]
  all_goals grind

theorem preserved (earlier : GateDiagnostic) :
    (check facts marks caller missing lists required headName beyond isSelf receiverBounds foreignCall read (some earlier) selfArg adopted id f p v pass e arg).2 =
      some earlier := by
  rw [check_exact]
  simp [diagnostic, mode, record, Option.or]

theorem argument_origins {n k : Nat} (ds : Declarations n) (ok : accepted ds k)
    (actual formal : Ty) (extra : UInt64)
    (observed : v.bits = fieldFacts ds [] (sourceRun ds k) actual ||| extra)
    (parameter : facts p.ty f.generics = fieldFacts ds [] (sourceRun ds k) formal) :
    let need := demand marks lists required headName beyond isSelf receiverBounds selfArg adopted id f p
    (check facts marks caller missing lists required headName beyond isSelf receiverBounds foreignCall read none selfArg adopted id f p v pass e arg).2.isSome = true ↔
      (pass = sinkPass ∧ actualOrigin ds actual extra .order ∧
        ¬ (typeOrigin ds [] formal (restriction .order) ∨ has need (restriction .order) = true)) ∨
      (malformedUsage need = true ∨ ∃ a, has need (positive a) = true ∧
        (actualOrigin ds actual extra a ∨ has need (restriction a) = true)) ∨
      (exclusive facts marks caller missing v pass = true ∧ actualOrigin ds actual extra .contention) ∨
      (actualOrigin ds actual extra .order ∧ pass ≠ Dispatch.inPass ∧ foreignCall f.effects = true) := by
  dsimp only
  have test := rejected facts marks caller missing lists required headName beyond isSelf receiverBounds foreignCall read none selfArg adopted id f p v pass e arg
  dsimp only at test
  rw [test]
  have bit : (v.bits &&& layout.lifo != 0) = true ↔ actualOrigin ds actual extra .order := by
    change (v.bits &&& flag (restriction .order) != 0) = true ↔ _
    rw [flag_present, observed, has_union, axis_paths ds ok]
    rfl
  simp only [observed, parameter, call_origins ds ok, Option.isSome_none, Bool.false_eq_true,
    false_or, beq_iff_eq]
  simp only [foreignOrder, Bool.and_eq_true, bit, bne_iff_ne]
  simp only [and_assoc, or_assoc]

end
end Vesper.ModalCorrespondence.Crossing
