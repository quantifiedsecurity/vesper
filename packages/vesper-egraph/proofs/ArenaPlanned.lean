namespace Resumption.Vesper.Scalar
open ResumeEquations Transfer Temporaries

-- Each open equation is supplied by the corresponding emitted callee.
-- The remaining seeds belong to the loops in the underlying builders.
structure Seeds where
  tables : TableSeeds
  resolver : Resolver
  emit : ArithmeticSeeds

def immediateAt (s : Seeds) (n : Nat) := openInsBinaryImm (openRawBinaryImm (oneAt s.emit n))

def convertAt (s : Seeds) (n : Nat) := opend (conversionAt s.emit n)

def coerceAt (s : Seeds) (n : Nat) :=
  let imm := immediateAt s n
  let conv := convertAt s n
  openCoerce (openInsBandImm imm) (openInsIreduce conv) (openInsIshlImm imm)
    (openInsSextend conv) (openInsSshrImm imm) (openx conv)

def operandAt (s : Seeds) (n : Nat) := openOperand (coerceAt s n) (useAt s.resolver n)

def planAt (s : Seeds) (n : Nat) :=
  let one := oneAt s.emit n
  let unary := openInsUnary (openRawUnary one)
  let binary := openInsBinary (binaryAt s.emit n)
  let conv := convertAt s n
  let rot := openRotate (openInsIreduce conv) (openInsRotl binary) (openInsRotr binary)
    (openInsSextend conv) (openx conv)
  openPlanned (coerceAt s n) (openInsBand binary) (openInsBnot unary) (openInsBor binary)
    (openInsBxor binary) (openInsF64const (openRawF64const one)) (openInsIadd binary)
    (openInsIcmp (compareAt s.emit n)) (openInsIcmpImm (openRawIcmpImm one))
    (openInsImul binary) (openInsIneg unary) (openInsIshl binary) (openInsIsub binary)
    (openInsSrem binary) (openInsSshr binary) (openInsUdiv binary) (openInsUrem binary)
    (openInsUshr binary) (operandAt s n) rot (openi (openc one))
    (openk (openj (defineVar s.tables n))) (openx conv)

abbrev wordKind : UInt64 := 0
abbrev binaryPlan : UInt32 := 5
abbrev comparePlan : UInt32 := 4

-- The scalar plan has its own operation numbers. In particular the
-- unsigned remainder sent as 5 must become the builder's operation 6.
def request : WordOp → UInt64
  | .plus => 1
  | .minus => 2
  | .remainder => 5

theorem coerce_identity (s : Seeds) (b : SessionBuilder) (x : Value) (opt : Bool) (n : Nat) :
    coerceAt s n b x wordKind opt = (x,b) ∧
    «coerce$fuel» (n+5) b x wordKind opt = some (x,b) := by
  exact ⟨rfl,rfl⟩

theorem operand_word (s : Seeds) (b : SessionBuilder) (v : Var) (x : Value)
    (ok : LocalName b.raw v.id x.id) (opt : Bool) :
    Stable (fun n => operandAt s n b v wordKind opt)
      (fun n => «operand$fuel» n b v wordKind opt) (x,afterUse b) := by
  obtain ⟨q,read⟩ := use_local s.resolver b v x ok
  refine ⟨q+7,?_⟩
  intro k h
  obtain ⟨m,rfl⟩ : ∃ m, k = m+7 := ⟨k-7,by omega⟩
  constructor
  · simp only [operandAt,openOperand,(read (m+7) (by omega)).1]
    rfl
  · simp only [«operand$fuel»,«$block_operand_0$fuel»,(read (m+5) (by omega)).2,
      Option.bind_eq_bind,Option.bind_some]
    rfl

-- A word read may have linked a pristine block. Existing instructions,
-- types and indices still denote the same values.
def state (b : SessionBuilder) (env : UInt32 → UInt64) : MachineState := ⟨b.raw,env⟩

structure KeptWords (b c : SessionBuilder) : Prop where
  frame : Kept b.raw.f c.raw.f
  position : c.raw.position = b.raw.position
  insts : c.raw.f.insts = b.raw.f.insts
  results : c.raw.f.results = b.raw.f.results
  ready : Ready c.raw
  writable : Writable c.raw
  helpers : c.helpers = b.helpers

theorem KeptWords.trans {b c d : SessionBuilder} (h : KeptWords b c) (t : KeptWords c d) :
    KeptWords b d :=
  ⟨h.frame.trans t.frame,t.position.trans h.position,t.insts.trans h.insts,
    t.results.trans h.results,t.ready,t.writable,t.helpers.trans h.helpers⟩

theorem kept_after (b : SessionBuilder) (ready : Ready b.raw) (ok : Writable b.raw) :
    KeptWords b (afterUse b) := by
  obtain ⟨frame,insts,pos⟩ := ensured b.raw
  obtain ⟨r,w,_,results⟩ := ensure_ready b.raw ok ready
  exact ⟨frame,pos,insts,results,⟨r.1,r.2⟩,⟨w.position,w.openBlock,w.fits⟩,rfl⟩

theorem kept_room {b c : SessionBuilder} (saved : KeptWords b c) (env : UInt32 → UInt64)
    {n : Nat} (room : Available (state b env) n) : Available (state c env) n := by
  refine ⟨saved.ready,saved.writable,?_,?_,?_,?_,?_⟩
  all_goals
    simp only [state,saved.position,saved.insts,saved.results,saved.frame.vals,saved.frame.blocks,
      saved.frame.args]
  · exact room.inside
  · exact room.insts
  · exact room.vals
  · exact room.args
  · exact room.results

theorem kept_value {b c : SessionBuilder} (saved : KeptWords b c) (env : UInt32 → UInt64)
    {id : UInt32} {x : UInt64} (live : SSAWord (state b env) id x) : SSAWord (state c env) id x := by
  refine ⟨?_,?_,live.read⟩
  · simp only [state,saved.frame.vals]
    exact live.valid
  · have eq : «Func::val» c.raw.f id = «Func::val» b.raw.f id := by
      simp only [«Func::val»,«$block_Func::val_0»,saved.frame.vals]
    have type : «Func::value_type» c.raw.f id = «Func::value_type» b.raw.f id := by
      simp only [«Func::value_type»,«$block_Func::value_type_0»,eq]
    exact type.trans live.ty

structure Inputs (s : Seeds) (b last : SessionBuilder) (x y : Value) (opt : Bool) : Prop where
  kept : KeptWords b last
  steps : ∃ (fst snd : Var) (mid result after : SessionBuilder),
    mid.helpers = b.helpers ∧ result.helpers = b.helpers ∧
    after.helpers = b.helpers ∧ last.helpers = b.helpers ∧
    Stable (tempAt s.tables b x) (fun n => «temp$fuel» n b x) (fst,mid) ∧
    Stable (tempAt s.tables mid y) (fun n => «temp$fuel» n mid y) (snd,result) ∧
    Stable (fun n => operandAt s n result fst wordKind opt)
      (fun n => «operand$fuel» n result fst wordKind opt) (x,after) ∧
    Stable (fun n => operandAt s n after snd wordKind opt)
      (fun n => «operand$fuel» n after snd wordKind opt) (y,last)

structure Space (b : SessionBuilder) : Prop where
  idle : b.raw.ssa.call_kind.size = 0
  stack : b.raw.ssa.results.size < 2^64
  slots : TwoSlots b.raw.ssa
  room : b.raw.var_types.size+1 < invalid.toNat

theorem inputs_ready (s : Seeds) (b : SessionBuilder) (free : Space b)
    (env : UInt32 → UInt64) {n : Nat} (room : Available (state b env) (n+1))
    (x y : Value) {l r : UInt64} (left : SSAWord (state b env) x.id l)
    (right : SSAWord (state b env) y.id r) (opt : Bool) :
    ∃ last, Inputs s b last x y opt := by
  have cap := available_step room
  have small : b.raw.f.vals.size < 2^64 := by
    have v : b.raw.f.vals.size < invalid.toNat := cap.vals
    have := invalid.toNat_lt
    omega
  have lx : Live b.raw x.id := ⟨left.valid,by rw [show «Func::value_type» b.raw.f x.id = scalar64 from left.ty]; decide⟩
  have ly : Live b.raw y.id := ⟨right.valid,by rw [show «Func::value_type» b.raw.f y.id = scalar64 from right.ty]; decide⟩
  obtain ⟨fst,snd,mid,result,_,_,_,pos,ctx,f,midCtx,a,e,lhs,rhs⟩ :=
    local_declarations s.tables b cap.ready cap.writable free.idle free.stack small free.slots free.room x y lx ly
  have preserved : KeptWords b result :=
    ⟨by rw [f]; exact Kept.self _,pos,by rw [f],by rw [f],lhs.ready,lhs.writable,ctx⟩
  have first := kept_after result lhs.ready lhs.writable
  have second := kept_after (afterUse result) first.ready first.writable
  exact ⟨_,preserved.trans (first.trans second),fst,snd,mid,result,afterUse result,midCtx,ctx,ctx,ctx,a,e,
    operand_word s result fst x lhs opt,
    operand_word s (afterUse result) snd y (still_local result _ _ rhs) opt⟩

def combine (b : SessionBuilder) (out : UInt32 × Builder) : Value × SessionBuilder :=
  (⟨out.1⟩,{ b with raw := out.2 })

def rawBinary (s : Seeds) (n : Nat) (b : SessionBuilder) (op : WordOp) (x y : Value) :=
  combine b (binaryAt s.emit n b.raw op.source x.id y.id)

def commitRaw (b out : SessionBuilder) : SessionBuilder := { b with raw := out.raw }

theorem commit_helpers (b out : SessionBuilder) (same : out.helpers = b.helpers) :
    { b with raw := out.raw } = out := by
  rw [← same]


def plannedInputs (s : Seeds) (n : Nat) (b : SessionBuilder) (x y : Value) (opt : Bool) :=
  let (fst,mid) := tempAt s.tables b x n
  let (snd,result) := tempAt s.tables (commitRaw b mid) y n
  let (lhs,after) := operandAt s n (commitRaw b result) fst wordKind opt
  let (rhs,last) := operandAt s n (commitRaw b after) snd wordKind opt
  (commitRaw b last,lhs,rhs)

theorem binary_path (s : Seeds) (n : Nat) (b : SessionBuilder) (op : WordOp) (x y : Value) (opt : Bool) :
    planAt s n b binaryPlan (request op) wordKind opt x y =
      let (last,lhs,rhs) := plannedInputs s n b x y opt
      rawBinary s n last op lhs rhs := by
  dsimp only [planAt,plannedInputs,rawBinary,tempAt]
  generalize openk (openj (defineVar s.tables n)) = store
  generalize operandAt s n = read
  generalize binaryAt s.emit n = emit
  cases op <;> rfl

def rawComparison (s : Seeds) (n : Nat) (b : SessionBuilder) (op : GuardOp) (x y : Value) :=
  let (cmp,m) := compareAt s.emit n b.raw op.code x.id y.id
  combine b (conversionAt s.emit n m extendUnsigned scalar64 cmp)

theorem comparison_path (s : Seeds) (n : Nat) (b : SessionBuilder) (op : GuardOp) (x y : Value)
    (opt : Bool) :
    planAt s n b comparePlan op.tag wordKind opt x y =
      let (last,lhs,rhs) := plannedInputs s n b x y opt
      rawComparison s n last op lhs rhs := by
  dsimp only [planAt,plannedInputs,rawComparison,tempAt,convertAt]
  generalize openk (openj (defineVar s.tables n)) = store
  generalize operandAt s n = read
  generalize compareAt s.emit n = emit
  generalize conversionAt s.emit n = widen
  cases op <;> rfl

noncomputable def reportedInputs (b : SessionBuilder) (x y : Value) (opt : Bool) (n : Nat) :
    Option (SessionBuilder × Value × Value) := do
  let (fst,mid) ← «temp$fuel» n b x
  let (snd,result) ← «temp$fuel» n (commitRaw b mid) y
  let (lhs,after) ← «operand$fuel» n (commitRaw b result) fst wordKind opt
  let (rhs,last) ← «operand$fuel» n (commitRaw b after) snd wordKind opt
  pure (commitRaw b last,lhs,rhs)

theorem inputs_exact {s : Seeds} {b last : SessionBuilder} {x y : Value} {opt : Bool}
    (live : Inputs s b last x y opt) :
    Stable (fun k => plannedInputs s k b x y opt) (reportedInputs b x y opt) (last,x,y) := by
  obtain ⟨fst,snd,mid,result,after,hmid,hresult,hafter,hlast,⟨p,a⟩,⟨q,c⟩,⟨u,e⟩,⟨v,f⟩⟩ := live.steps
  refine ⟨max p (max q (max u v)),?_⟩
  intro k h
  obtain ⟨a1,a2⟩ := a k (by omega)
  obtain ⟨c1,c2⟩ := c k (by omega)
  obtain ⟨e1,e2⟩ := e k (by omega)
  obtain ⟨f1,f2⟩ := f k (by omega)
  simp only [plannedInputs,reportedInputs,commitRaw,a1,a2,c1,c2,e1,e2,f1,f2,commit_helpers b mid hmid,commit_helpers b result hresult,commit_helpers b after hafter,commit_helpers b last hlast,Option.bind_eq_bind,Option.bind_some]
  exact ⟨trivial,rfl⟩

noncomputable def binaryTail (n : Nat) (op : WordOp) (opt : Bool) (last : SessionBuilder) (x y : Value) :
    Option (Value × SessionBuilder) :=
  if request op == 1 then «$block_planned_16$fuel» n x y last wordKind opt
  else «$block_planned_17$fuel» n x y (request op) last wordKind opt

noncomputable def compareTail (n : Nat) (op : GuardOp) (opt : Bool) (last : SessionBuilder) (x y : Value) :
    Option (Value × SessionBuilder) := do
  let (cmp,mid) ← «ins_icmp$fuel» n last (cc_of op.tag) x y
  let (bit,post) ← «ins_uextend$fuel» n (commitRaw last mid) ty_i64 cmp
  let (value,b) ← «coerce$fuel» n (commitRaw last post) bit wordKind opt
  «$block_planned_12$fuel» n (commitRaw last b) value

noncomputable def afterInputs (n : Nat) (b : SessionBuilder) (x y : Value) (opt : Bool)
    (finish : SessionBuilder → Value → Value → Option (Value × SessionBuilder)) :
    Option (Value × SessionBuilder) := do
  let (fst,mid) ← «temp$fuel» n b x
  let (snd,result) ← «temp$fuel» n (commitRaw b mid) y
  let (lhs,after) ← «operand$fuel» n (commitRaw b result) fst wordKind opt
  let (rhs,last) ← «operand$fuel» n (commitRaw b after) snd wordKind opt
  finish (commitRaw b last) lhs rhs

theorem reported_binary (n : Nat) (b : SessionBuilder) (op : WordOp) (x y : Value) (opt : Bool) :
    «planned$fuel» (n+7) b binaryPlan (request op) wordKind opt x y =
      afterInputs n b x y opt (binaryTail n op opt) := by
  rfl

theorem reported_compare (n : Nat) (b : SessionBuilder) (op : GuardOp) (x y : Value) (opt : Bool) :
    «planned$fuel» (n+6) b comparePlan op.tag wordKind opt x y =
      afterInputs n b x y opt (compareTail n op opt) := by
  rfl

theorem reported_tail (n : Nat) (b : SessionBuilder) (x y : Value) (opt : Bool)
    (finish : SessionBuilder → Value → Value → Option (Value × SessionBuilder)) :
    afterInputs n b x y opt finish =
      (reportedInputs b x y opt n).bind (fun (last,lhs,rhs) => finish last lhs rhs) := by
  simp only [afterInputs,reportedInputs,Option.bind_eq_bind,Option.bind_assoc,Option.pure_def,Option.bind_some]

-- Tail offsets count the CFG blocks before Builder.binary. The remainder
-- reaches its call after four more tests than addition does.
def binaryDepth : WordOp → Nat
  | .plus => 3
  | .minus => 4
  | .remainder => 7

theorem binary_done (n : Nat) (op : WordOp) (b : SessionBuilder) (x y : Value) (opt : Bool)
    (out : UInt32 × Builder)
    (done : «Builder::binary$fuel» (n+(15-binaryDepth op)) b.raw op.source x.id y.id = some out) :
    binaryTail (n+15) op opt b x y = some (combine b out) := by
  cases op with
  | plus =>
    change «Builder::binary$fuel» (n+12) b.raw 1 x.id y.id = some out at done
    change «$block_planned_16$fuel» (n+15) x y b wordKind opt = _
    simp only [«$block_planned_16$fuel»,«ins_iadd$fuel»,«ins_binary$fuel»,done,
      Option.bind_eq_bind,Option.bind_some]
    rfl
  | minus =>
    change «Builder::binary$fuel» (n+11) b.raw 2 x.id y.id = some out at done
    change «$block_planned_19$fuel» (n+14) x y b wordKind opt = _
    simp only [«$block_planned_19$fuel»,«ins_isub$fuel»,«ins_binary$fuel»,done,
      Option.bind_eq_bind,Option.bind_some]
    rfl
  | remainder =>
    change «Builder::binary$fuel» (n+8) b.raw 6 x.id y.id = some out at done
    change «$block_planned_28$fuel» (n+11) x y b wordKind opt = _
    simp only [«$block_planned_28$fuel»,«ins_urem$fuel»,«ins_binary$fuel»,done,
      Option.bind_eq_bind,Option.bind_some]
    rfl

theorem planned_binary (s : Seeds) (op : WordOp) (b last : SessionBuilder)
    (x y : Value) (opt : Bool) (inputs : Inputs s b last x y opt)
    (out : UInt32 × Builder)
    (binary : Stable (fun n => binaryAt s.emit n last.raw op.source x.id y.id)
      (fun n => «Builder::binary$fuel» n last.raw op.source x.id y.id) out) :
    Stable (fun n => planAt s n b binaryPlan (request op) wordKind opt x y)
      (fun n => «planned$fuel» n b binaryPlan (request op) wordKind opt x y) (combine last out) := by
  obtain ⟨p,read⟩ := inputs_exact inputs
  obtain ⟨q,run⟩ := binary
  refine ⟨max p q+22,?_⟩
  intro k h
  obtain ⟨m,rfl⟩ : ∃ m, k = m+22 := ⟨k-22,by omega⟩
  dsimp only at read ⊢
  constructor
  · rw [binary_path,(read (m+22) (by omega)).1]
    exact congrArg (combine last) (run (m+22) (by omega)).1
  · rw [reported_binary (m+15),reported_tail,(read (m+15) (by omega)).2,Option.bind_some]
    exact binary_done m op last x y opt out (run _ (by omega)).2

theorem compare_done (n : Nat) (op : GuardOp) (b : SessionBuilder) (x y : Value) (opt : Bool)
    (cmp out : UInt32 × Builder)
    (compared : «Builder::icmp$fuel» (n+4) b.raw op.code x.id y.id = some cmp)
    (extended : «Builder::convert$fuel» (n+3) cmp.2 extendUnsigned scalar64 cmp.1 = some out) :
    compareTail (n+5) op opt b x y = some (combine b out) := by
  have cc : cc_of op.tag = op.code := by cases op <;> rfl
  have extend : «Builder::convert$fuel» (n+3) cmp.2 1 ty_i64.code cmp.1 = some out := extended
  simp only [compareTail,commitRaw,«ins_icmp$fuel»,cc,compared,Option.bind_eq_bind,Option.bind_some,
    «ins_uextend$fuel»,«ins_convert$fuel»,Option.pure_def,extend]
  rfl

theorem planned_compare (s : Seeds) (op : GuardOp) (b last : SessionBuilder)
    (x y : Value) (opt : Bool) (inputs : Inputs s b last x y opt)
    (cmp out : UInt32 × Builder)
    (compare : Stable (fun n => compareAt s.emit n last.raw op.code x.id y.id)
      (fun n => «Builder::icmp$fuel» n last.raw op.code x.id y.id) cmp)
    (extend : Stable (fun n => conversionAt s.emit n cmp.2 extendUnsigned scalar64 cmp.1)
      (fun n => «Builder::convert$fuel» n cmp.2 extendUnsigned scalar64 cmp.1) out) :
    Stable (fun n => planAt s n b comparePlan op.tag wordKind opt x y)
      (fun n => «planned$fuel» n b comparePlan op.tag wordKind opt x y) (combine last out) := by
  obtain ⟨p,read⟩ := inputs_exact inputs
  obtain ⟨q,run⟩ := compare
  obtain ⟨u,widen⟩ := extend
  refine ⟨max p (max q u)+11,?_⟩
  intro k h
  obtain ⟨m,rfl⟩ : ∃ m, k = m+11 := ⟨k-11,by omega⟩
  dsimp only at read ⊢
  constructor
  · rw [comparison_path,(read (m+11) (by omega)).1]
    change rawComparison s (m+11) last op x y = _
    simp only [rawComparison,(run (m+11) (by omega)).1,(widen (m+11) (by omega)).1]
  · rw [reported_compare (m+5),reported_tail,(read (m+5) (by omega)).2,Option.bind_some]
    exact compare_done m op last x y opt cmp out (run (m+4) (by omega)).2 (widen (m+3) (by omega)).2

def unpack (out : Value × SessionBuilder) := (out.1.id,out.2.raw)

theorem planned_word (s : Seeds) (b : SessionBuilder) (free : Space b) (env : UInt32 → UInt64)
    (room : Available (state b env) 1) (op : WordOp) (x y : Value) (l r : UInt64)
    (left : SSAWord (state b env) x.id l) (right : SSAWord (state b env) y.id r) (opt : Bool) :
    ∃ out, Stable (fun n => planAt s n b binaryPlan (request op) wordKind opt x y)
      (fun n => «planned$fuel» n b binaryPlan (request op) wordKind opt x y) out ∧
      out.1.id ≠ invalid ∧ out.2.helpers = b.helpers ∧ out.2.raw.position = b.raw.position ∧
      observeWord env (unpack out) = WordOp.value l r op := by
  obtain ⟨last,inputs⟩ := inputs_ready s b free env room x y left right opt
  have cap := available_step (kept_room inputs.kept env room)
  have lhs := kept_value inputs.kept env left
  have rhs := kept_value inputs.kept env right
  have code : op.source ≠ 0 ∧ ¬op.source > lastBinary := by cases op <;> decide
  obtain ⟨done,saved,_⟩ := binary_stored last.raw op.source x.id y.id cap code lhs.valid rhs.valid s.emit
  exact ⟨_,planned_binary s op b last x y opt inputs _ done,saved.valid.1,inputs.kept.helpers,
    saved.preserves.position.trans inputs.kept.position,read_word _ _ _ _ _ op lhs rhs cap _ saved⟩

-- The first row supplies the boolean consumed by the extension. Read the
-- flag from the pair of stored operands, then feed that value to the
-- emitted widening operation.
def readComparison (env : UInt32 → UInt64) (cmp : UInt32 × Builder)
    (out : Value × SessionBuilder) : Option UInt64 := do
  let bit ← observeGuard env cmp
  extendValue (fun id => if id = cmp.1 then asWord bit else env id) (unpack out)

theorem planned_guard (s : Seeds) (b : SessionBuilder) (free : Space b) (env : UInt32 → UInt64)
    (room : Available (state b env) 2) (op : GuardOp) (x y : Value) (l r : UInt64)
    (left : SSAWord (state b env) x.id l) (right : SSAWord (state b env) y.id r) (opt : Bool) :
    ∃ last cmp ext, Inputs s b last x y opt ∧
      Generated last.raw (compareData last.raw op.code x.id) #[x.id,y.id]
        (truthy («Builder::ty_of» last.raw x.id)) cmp ∧
      Generated cmp.2 (row convertCat extendUnsigned scalar64) #[cmp.1] scalar64 ext ∧
      Stable (fun n => planAt s n b comparePlan op.tag wordKind opt x y)
        (fun n => «planned$fuel» n b comparePlan op.tag wordKind opt x y) (combine last ext) ∧
      last.helpers = b.helpers ∧ ext.2.position = b.raw.position ∧
      readComparison env cmp (combine last ext) = some (asWord (GuardOp.test l r op)) := by
  obtain ⟨last,inputs⟩ := inputs_ready s b free env room x y left right opt
  have cap := kept_room inputs.kept env room
  have lhs := kept_value inputs.kept env left
  have rhs := kept_value inputs.kept env right
  have code : ¬op.code > cc_ule := by cases op <;> decide
  obtain ⟨compare,saved⟩ := compare_exact last.raw (available_step cap) _ x.id y.id code lhs.valid rhs.valid s.emit
  let cmp := oneAnswer (compareOutput last.raw op.code x.id y.id)
  have read : observeGuard env cmp = some (GuardOp.test l r op) :=
    read_guard _ _ _ _ _ op lhs rhs (available_step cap) _ saved
  let mid : MachineState := ⟨cmp.2,env⟩
  have valid := available_step (available_next (t := mid) (id := cmp.1) cap saved)
  have single : Room cmp.2 1 :=
    ⟨valid.ready,valid.writable,valid.inside,valid.insts,valid.vals,
      by have := valid.args; change cmp.2.f.args.size+2 < 2^32 at this; omega,valid.results⟩
  have kind : «Func::value_type» cmp.2.f cmp.1 = scalarByte := by
    refine saved.kind.trans ?_
    rw [show «Builder::ty_of» last.raw x.id = scalar64 from lhs.ty]
    rfl
  obtain ⟨extend,wide⟩ :=
    conversion_exact s.emit cmp.2 extendUnsigned scalar64 cmp.1 single (by decide) saved.valid
  let result := convertAnswer cmp.2 extendUnsigned scalar64 cmp.1
  refine ⟨last,cmp,result,inputs,saved,wide,planned_compare s op b last x y opt inputs cmp result compare extend,
    inputs.kept.helpers,wide.preserves.position.trans (saved.preserves.position.trans inputs.kept.position),?_⟩
  simp only [readComparison,read,Option.bind_eq_bind,Option.bind_some]
  change extendValue _ result = _
  rw [extended_value cmp.2 cmp.1 single saved.valid kind result wide]
  simp only [ite_true]
  cases GuardOp.test l r op <;> rfl
-- A zero divisor must not acquire a successful machine interpretation.
theorem zero_modulus (s : Seeds) (b : SessionBuilder) (free : Space b) (env : UInt32 → UInt64)
    (room : Available (state b env) 1) (x y : Value) (l : UInt64)
    (left : SSAWord (state b env) x.id l) (right : SSAWord (state b env) y.id 0) (opt : Bool) :
    ∃ out, Stable (fun n => planAt s n b binaryPlan (request .remainder) wordKind opt x y)
      (fun n => «planned$fuel» n b binaryPlan (request .remainder) wordKind opt x y) out ∧
      observeWord env (unpack out) = none := by
  obtain ⟨out,run,_,_,_,read⟩ := planned_word s b free env room .remainder x y l 0 left right opt
  exact ⟨out,run,read⟩

end Resumption.Vesper.Scalar
