namespace Resumption.Vesper.Transfer
open ResumeEquations

abbrev convertCat : UInt32 := 7
abbrev lastConvert : UInt32 := 15
abbrev extendUnsigned : UInt32 := 1
abbrev byteBits : UInt64 := 8

def conversionAt (s : ArithmeticSeeds) (k : Nat) := openK (oneAt s k)

def convertAnswer (b : Builder) (op ty x : UInt32) :=
  oneAnswer (builtArgs b (row convertCat op ty) #[x] ty)

theorem conversion_exact (s : ArithmeticSeeds) (b : Builder) (op ty x : UInt32)
    (room : Room b 1) (code : op ≠ 0 ∧ ¬op > lastConvert) (valid : InRange x b.f.vals.size) :
    Stable (fun k => conversionAt s k b op ty x)
      (fun k => «Builder::convert$fuel» k b op ty x) (convertAnswer b op ty x) ∧
    Generated b (row convertCat op ty) #[x] ty (convertAnswer b op ty x) := by
  have small : b.f.vals.size < 2^64 := by have := room.vals; have := invalid.toNat_lt; omega
  have cat : (row convertCat op ty).cat = convertCat := rfl
  have fall : Straight (row convertCat op ty) := by constructor <;> rw [cat] <;> decide
  obtain ⟨q,run⟩ := single_exact b room.writable room.ready small _ fall ty
    #[x] (by change 1 < 2^64; decide) (by simp [valid]) s
  have bound := code.2
  unfold lastConvert at bound
  have one : single x = #[x] := rfl
  refine ⟨⟨q+6,?_⟩,typed_one b _ _ #[x] room⟩
  intro k h
  obtain ⟨m,rfl⟩ : ∃ m, k = m+6 := ⟨k-6,by omega⟩
  constructor
  · have done := (run (m+6) (by omega)).1
    simp only [convertCat] at done
    simp only [one,done,conversionAt,openK,beq_eq_false_iff_ne.mpr code.1,
      decide_eq_false bound,Bool.false_eq_true,ite_false]
    rfl
  · simp only [«Builder::convert$fuel»,«$block_Builder::convert_0$fuel»,«$block_Builder::convert_2$fuel»,
      «$block_Builder::convert_3$fuel»,«$block_Builder::convert_5$fuel»,«$block_Builder::convert_6$fuel»,
      beq_eq_false_iff_ne.mpr code.1,decide_eq_false bound,Bool.false_eq_true,ite_false]
    have done := (run m (by omega)).2
    simp only [convertCat] at done
    simp only [one,done,Option.bind_eq_bind,Option.bind_some]
    rfl

theorem conversion_denied (s : ArithmeticSeeds) (b : Builder) (op ty x : UInt32)
    (bad : op = 0 ∨ op > lastConvert) :
    Stable (fun k => conversionAt s k b op ty x)
      (fun k => «Builder::convert$fuel» k b op ty x)
      (invalid,(«Builder::fail» b "unknown convert opcode").2) := by
  refine ⟨5,?_⟩
  intro k h
  obtain ⟨m,rfl⟩ : ∃ m, k = m+5 := ⟨k-5,by omega⟩
  unfold lastConvert at bad
  by_cases zero : op = 0
  · subst op
    simp only [conversionAt,openK,«Builder::convert$fuel»,«$block_Builder::convert_0$fuel»,
      «$block_Builder::convert_1$fuel»,«$block_Builder::convert_3$fuel»,«$block_Builder::convert_4$fuel»,
      beq_self_eq_true,ite_true,fail_frame]
    exact ⟨rfl,rfl⟩
  · simp only [conversionAt,openK,«Builder::convert$fuel»,«$block_Builder::convert_0$fuel»,
      «$block_Builder::convert_2$fuel»,«$block_Builder::convert_3$fuel»,«$block_Builder::convert_4$fuel»,
      beq_eq_false_iff_ne.mpr zero,decide_eq_true (bad.resolve_left zero),Bool.false_eq_true,ite_false,ite_true,fail_frame]
    exact ⟨rfl,rfl⟩

def observesByte (i : InstData) (source target : UInt32) : Bool :=
  is_unary i && is_cv i extendUnsigned && integer_width source == byteBits &&
    integer_width source < integer_width target && integer_width target == wordBits

theorem unsigned_byte (i : InstData) (cat : i.cat = convertCat) (code : i.op = extendUnsigned) :
    observesByte i scalarByte ty_i64.code = true := by
  cases i with
  | mk kind op _ _ _ _ _ _ _ _ _ _ _ _ _ _ _ =>
    simp only at cat code
    subst kind op
    rfl

def extendValue (env : UInt32 → UInt64) (out : UInt32 × Builder) : Option UInt64 :=
  let f := out.2.f
  let inst := «Func::value_inst» f out.1
  let x := «Func::arg» f inst 0
  if observesByte («Func::inst» f inst) («Func::value_type» f x) («Func::value_type» f out.1)
  then some (env x).toUInt8.toUInt64 else none

theorem extended_value (b : Builder) (x : UInt32) (room : Room b 1)
    (valid : InRange x b.f.vals.size) (kind : «Func::value_type» b.f x = scalarByte)
    (out : UInt32 × Builder)
    (saved : Generated b (row convertCat extendUnsigned ty_i64.code) #[x] ty_i64.code out)
    (env : UInt32 → UInt64) :
    extendValue env out = some (env x).toUInt8.toUInt64 := by
  have operand : «Func::arg» out.2.f out.2.last 0 = x :=
    generated_operand saved room 0 (by change 0 < 1; decide)
  obtain ⟨cat,code,_⟩ := saved.data
  have selected := unsigned_byte («Func::inst» out.2.f out.2.last) cat code
  have kept : «Func::val» out.2.f x = «Func::val» b.f x := by
    simp only [«Func::val»,«$block_Func::val_0»,widen,saved.values,Array.getElem?_push_lt valid.2,
      Array.getElem?_eq_getElem valid.2]
  have same : «Func::value_type» out.2.f x = «Func::value_type» b.f x := by
    simp only [«Func::value_type»,«$block_Func::value_type_0»,kept]
  simp only [extendValue,saved.owner,operand,same,kind,saved.kind,selected,ite_true]

def asWord (flag : Bool) : UInt64 := if flag then 1 else 0

def forwardBit (s : MachineState) (out : UInt32 × Builder) : Option MachineState := do
  let value ← extendValue s.env out
  pure ⟨out.2,fun k => if k = out.1 then value else s.env k⟩

noncomputable def extendAt (s : MachineState) (seed : ArithmeticSeeds) (x : UInt32) :
    Run (MachineState × UInt32) :=
  let update := fun out => (forwardBit s out).map fun t => (t,out.1)
  ⟨fun k => update (conversionAt seed k s.b extendUnsigned ty_i64.code x),
    fun k => («Builder::convert$fuel» (m := Option) k s.b extendUnsigned ty_i64.code x).bind update⟩

theorem extend_guard (seed : ArithmeticSeeds) (s : MachineState) (x : UInt32) (flag : Bool)
    (room : Room s.b 1) (valid : InRange x s.b.f.vals.size)
    (kind : «Func::value_type» s.b.f x = scalarByte) (bit : s.env x = asWord flag) :
    ∃ t id, Finishes (extendAt s seed x) (t,id) ∧ SSAWord t id (asWord flag) ∧
      Generated s.b (row convertCat extendUnsigned ty_i64.code) #[x] ty_i64.code (id,t.b) := by
  obtain ⟨⟨q,run⟩,saved⟩ := conversion_exact seed s.b extendUnsigned ty_i64.code x room (by decide) valid
  let out := convertAnswer s.b extendUnsigned ty_i64.code x
  let t : MachineState := ⟨out.2,fun k => if k = out.1 then asWord flag else s.env k⟩
  have same : (asWord flag).toUInt8.toUInt64 = asWord flag := by cases flag <;> rfl
  have read := extended_value _ _ room valid kind _ saved s.env
  have known : forwardBit s out = some t := by
    unfold out
    simp only [forwardBit,read,bit,same,Option.bind_eq_bind,Option.bind_some]
    rfl
  refine ⟨t,out.1,⟨q,?_⟩,⟨saved.valid,saved.kind,?_⟩,saved⟩
  · intro k h
    obtain ⟨step,evidence⟩ := run k h
    unfold out at known
    simp only [extendAt,step,evidence,Option.bind_some,known,Option.map_some]
    exact ⟨rfl,rfl⟩
  · simp only [t,ite_true]

def recordFlag (s : MachineState) (out : UInt32 × Builder) : Option (MachineState × UInt32) :=
  (updateGuard s out).map fun p => (p.1,out.1)

noncomputable def compareBit (seed : ArithmeticSeeds) (s : MachineState)
    (op : GuardOp) (x y : UInt32) : Run (MachineState × UInt32) :=
  ⟨fun k => recordFlag s (compareAt seed k s.b (cc_of op.tag) x y),
    fun k => («Builder::icmp$fuel» (m := Option) k s.b (cc_of op.tag) x y).bind (recordFlag s)⟩

theorem comparison_bit (seed : ArithmeticSeeds) (s : MachineState) (op : GuardOp)
    (x y : UInt32) (l r : UInt64) (n : Nat)
    (room : Available s (n+1)) (left : SSAWord s x l) (right : SSAWord s y r) :
    ∃ t id, Finishes (compareBit seed s op x y) (t,id) ∧ Available t n ∧ Preserved s t ∧
      InRange id t.b.f.vals.size ∧ «Func::value_type» t.b.f id = scalarByte ∧
      t.env id = asWord (GuardOp.test l r op) := by
  have code : ¬op.code > cc_ule := by cases op <;> decide
  have chosen : cc_of op.tag = op.code := by
    cases op
    · exact emitter_condition.1
    · exact emitter_condition.2
  obtain ⟨⟨q,run⟩,saved⟩ := compare_exact _ (available_step room) _ _ _ code left.valid right.valid seed
  let out := oneAnswer (compareOutput s.b op.code x y)
  let value := asWord (GuardOp.test l r op)
  let t : MachineState := ⟨out.2,fun k => if k = out.1 then value else s.env k⟩
  have reads := read_guard s x y l r op left right (available_step room) _ saved
  have known : recordFlag s out = some (t,out.1) := by
    unfold out
    simp only [recordFlag,updateGuard,reads,Option.bind_eq_bind,Option.bind_some]
    rfl
  refine ⟨t,out.1,⟨q,?_⟩,available_next (t := t) (id := out.1) room saved,
    previous_value (t := t) (id := out.1) (v := value) (available_step room) saved rfl,
    saved.valid,saved.kind.trans ?_,?_⟩
  · intro k h
    obtain ⟨step,proof⟩ := run k h
    simp only [compareBit,chosen,step,proof,Option.bind_some]
    exact ⟨known,known⟩
  · rw [show «Builder::ty_of» s.b x = scalar64 from left.ty]
    rfl
  · simp only [t,ite_true]
    rfl

noncomputable def extendedAt (seed : ArithmeticSeeds) (s : MachineState)
    (op : GuardOp) (x y : UInt32) : Run (MachineState × UInt32) :=
  (compareBit seed s op x y).thenDo fun pair => extendAt pair.1 seed pair.2

theorem comparison_word (seed : ArithmeticSeeds) (s : MachineState) (op : GuardOp)
    (x y : UInt32) (l r : UInt64) (n : Nat)
    (room : Available s (n+2)) (left : SSAWord s x l) (right : SSAWord s y r) :
    ∃ t id, Finishes (extendedAt seed s op x y) (t,id) ∧ Available t n ∧
      Extends s.b t.b ∧ SSAWord t id (asWord (GuardOp.test l r op)) := by
  obtain ⟨u,i,step,valid,keep,live,ty,flag⟩ := comparison_bit seed s op x y l r _ room left right
  have cap := available_step valid
  have single : Room u.b 1 := ⟨cap.ready,cap.writable,cap.inside,cap.insts,cap.vals,
    by have := cap.args; omega,cap.results⟩
  obtain ⟨t,id,run,read,saved⟩ := extend_guard seed u i _ single live ty flag
  refine ⟨t,id,finishes_then step run,?_,keep.kept.trans saved.preserves,read⟩
  have a : t.b.f.vals.size = u.b.f.vals.size+1 := by simpa using congrArg Array.size saved.values
  have b : t.b.f.args.size = u.b.f.args.size+1 := by simpa using congrArg Array.size saved.args
  have c : t.b.f.results.size = u.b.f.results.size+1 := by simpa using congrArg Array.size saved.results
  have d : t.b.f.insts.size = u.b.f.insts.size+1 := saved.count
  have pos : t.b.position = u.b.position := saved.preserves.position
  have len : t.b.f.blocks.size = u.b.f.blocks.size := saved.preserves.blocks
  obtain ⟨_,_,inside,insts,vals,args,results⟩ := valid
  exact ⟨saved.preserves.ready,saved.preserves.writable,by rw [pos,len]; exact inside,
    by omega,by omega,by omega,by omega⟩

noncomputable def branchWord (seed : ArithmeticSeeds) (s : MachineState)
    (id yes no : UInt32) : Run UInt32 :=
  let fork : Fork := ⟨id,yes,#[],no,#[]⟩
  ⟨fun k => nextBlock s (branchAt seed s.b fork k),
   fun k => (forkFuel s.b fork k).bind (nextBlock s)⟩

theorem branch_word (seed : ArithmeticSeeds) (s : MachineState) (d : Destinations s.b)
    (id : UInt32) (v : UInt64) (live : SSAWord s id v) (room : Available s 1) :
    Finishes (branchWord seed s id d.yes d.no) (if v == 0 then d.no else d.yes) := by
  let fork := d.empty id
  have small : Small s.b := ⟨by rw [room.ready.1]; decide,d.blocks,
    by have := room.vals; have := invalid.toNat_lt; omega⟩
  have ok : fork.Checked s.b := ⟨live.valid,d.liveYes,d.liveNo,by change 0 < 2^64; decide,
    by change 0 < 2^64; decide,by simp [fork,Destinations.empty],by simp [fork,Destinations.empty]⟩
  have space : fork.Space s.b := ⟨by have := room.insts; omega,room.inside,d.dests,
    by change s.b.f.args.size + 1 + 0 + 0 < 2^32; have := room.args; omega⟩
  obtain ⟨q,run⟩ := branch_exact seed s.b small room.ready room.writable d.preds fork ok
  have pick := branch_selected space (branch_stored _ _ space) s.env
  have chosen : nextBlock s ((),forked s.b fork) = some (if v == 0 then d.no else d.yes) := by
    simp only [nextBlock,pick]
    simp only [fork,Destinations.empty,live.read]
    split <;> rfl
  refine ⟨q,?_⟩
  intro k h
  obtain ⟨step,proof⟩ := run k h
  change nextBlock s (branchAt seed s.b fork k) = _ ∧ (forkFuel s.b fork k).bind _ = _
  rw [step,proof]
  exact ⟨chosen,chosen⟩

noncomputable def extendedBranch (seed : ArithmeticSeeds) (s : MachineState) (d : Destinations s.b)
    (op : GuardOp) (x y : UInt32) : Run UInt32 :=
  (extendedAt seed s op x y).thenDo fun pair => branchWord seed pair.1 pair.2 d.yes d.no

theorem extended_branch (seed : ArithmeticSeeds) (s : MachineState) (d : Destinations s.b)
    (op : GuardOp) (x y : UInt32) (l r : UInt64)
    (room : Available s 3) (left : SSAWord s x l) (right : SSAWord s y r) :
    Finishes (extendedBranch seed s d op x y) (if GuardOp.test l r op then d.yes else d.no) := by
  obtain ⟨t,id,run,space,keep,word⟩ := comparison_word seed s op x y l r 1 room left right
  let after : Destinations t.b :=
    ⟨d.yes,d.no,by rw [keep.blocks]; exact d.liveYes,by rw [keep.blocks]; exact d.liveNo,
      by rw [keep.blocks]; exact d.blocks,by rw [keep.ssa]; exact d.preds,
      by rw [keep.dests]; exact d.dests⟩
  apply finishes_then run
  have same : (if asWord (GuardOp.test l r op) == 0 then d.no else d.yes) =
      (if GuardOp.test l r op then d.yes else d.no) := by
    cases GuardOp.test l r op <;> rfl
  rw [← same]
  exact branch_word seed t after id _ word space

end Resumption.Vesper.Transfer
