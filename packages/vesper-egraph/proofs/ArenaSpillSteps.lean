namespace Resumption.Vesper.Session
open Transfer ResumeEquations Scalar Temporaries

structure SpillFrame (b c : Builder) : Prop where
  ssa : c.ssa = b.ssa
  names : c.var_types = b.var_types
  position : c.position = b.position
  values : RetainsValues b.f c.f

theorem SpillFrame.chain {a b c : Builder} (fst : SpillFrame a b) (snd : SpillFrame b c) :
    SpillFrame a c :=
  ⟨snd.ssa.trans fst.ssa,snd.names.trans fst.names,snd.position.trans fst.position,
    fst.values.chain snd.values⟩

-- One unit covers one emitted row and its inputs. A store consumes
-- storeOperands units so the same bound also covers its argument count.
structure RowCost (a b : Builder) (n : Nat) : Prop where
  insts : b.f.insts.size ≤ a.f.insts.size + n
  vals : b.f.vals.size ≤ a.f.vals.size + n
  args : b.f.args.size ≤ a.f.args.size + n
  results : b.f.results.size ≤ a.f.results.size + n

theorem RowCost.chain {a b c : Builder} {m n : Nat} (x : RowCost a b m) (y : RowCost b c n) :
    RowCost a c (m+n) := by
  obtain ⟨xi,xv,xa,xr⟩ := x
  obtain ⟨yi,yv,ya,yr⟩ := y
  constructor <;> omega

theorem RowCost.weaken {a b : Builder} {m n : Nat} (x : RowCost a b m) (le : m ≤ n) :
    RowCost a b n := by
  obtain ⟨xi,xv,xa,xr⟩ := x
  constructor <;> omega

structure ConversionFrame (b c : Builder) (n : Nat) : Prop extends SpillFrame b c where
  slots : c.f.slots = b.f.slots
  cost : RowCost b c n

theorem ConversionFrame.same (b : Builder) {n : Nat} : ConversionFrame b b n :=
  ⟨⟨rfl,rfl,rfl,fun _ h => ⟨h,rfl⟩⟩,rfl,by constructor <;> omega⟩

theorem ConversionFrame.chain {a b c : Builder} {m n : Nat} (fst : ConversionFrame a b m)
    (snd : ConversionFrame b c n) : ConversionFrame a c (m+n) :=
  ⟨fst.toSpillFrame.chain snd.toSpillFrame,snd.slots.trans fst.slots,fst.cost.chain snd.cost⟩

theorem ConversionFrame.weaken {a b : Builder} {m n : Nat} (frame : ConversionFrame a b m)
    (le : m ≤ n) : ConversionFrame a b n :=
  ⟨frame.toSpillFrame,frame.slots,frame.cost.weaken le⟩

theorem generated_frame (b : Builder) (d : InstData) (ty : UInt32) (args : I) :
    let out := oneAnswer (builtArgs b d args ty)
    Generated b d args ty out → ConversionFrame b out.2 (max 1 args.size) := by
  intro out gen
  refine ⟨⟨gen.preserves.ssa,emitted_names _ _ _ _,gen.preserves.position,generated_values gen⟩,
    emitted_slots _ _ _ _,?_⟩
  constructor
  · rw [gen.count]; omega
  · rw [gen.values,Array.size_push]; omega
  · rw [gen.args,Array.size_append]; omega
  · rw [gen.results,Array.size_push]; omega

theorem written_slots (b : SessionBuilder) (ptr v : Value) (off : Int32) :
    (written b ptr v off plainFlags).2.raw.f.slots = b.raw.f.slots :=
  (placed_slots (ensure (withArgs b.raw #[v.id,ptr.id]))
    (operandRow b.raw (storeRow off plainFlags) #[v.id,ptr.id])).trans
    (ensured_slots (withArgs b.raw #[v.id,ptr.id]))

theorem cleared_slots (ptr : Value) (n : Nat) (offset : UInt32) (b : SessionBuilder) :
    (zeroStores ptr n offset b).raw.f.slots = b.raw.f.slots := by
  induction n generalizing b offset with
  | zero => rfl
  | succ n ih =>
    rw [zeroStores, ih]
    exact (written_slots (made b ty_i64 0).2 ptr (made b ty_i64 0).1 _).trans
      (emitted_slots b.raw (constantRow ty_i64 0) #[] ty_i64.code)

abbrev signedExtendOp : UInt32 := 2
abbrev reduceOp : UInt32 := 3

structure SpillInput (ptr : Value) (n : Nat) (input : Binding) : Prop where
  space : Capacity input.2.raw ptr.id n
  pointer : «Func::value_type» input.2.raw.f ptr.id ≠ invalid
  value : Live input.2.raw input.1.id
  table : ReadyTable input.2.raw.ssa
  names : input.2.raw.var_types.size < invalid.toNat

theorem SpillInput.weaken {ptr : Value} {n m : Nat} {input : Binding}
    (ok : SpillInput ptr n input) (le : m ≤ n) : SpillInput ptr m input :=
  ⟨reduce_capacity ok.space le,ok.pointer,ok.value,ok.table,ok.names⟩

theorem spill_type (b : SessionBuilder) (ptr x : Value) (n : Nat) (ok : SpillInput ptr n (x,b)) :
    value_type b x = (⟨«Func::value_type» b.raw.f x.id⟩,b) := by
  refine operand_type b x ok.space.ready ?_ ok.value
  have bound : b.raw.f.vals.size + n + 1 < invalid.toNat := ok.space.vals
  have := invalid.toNat_lt
  omega

theorem spill_step (b : SessionBuilder) (ptr x : Value) (n : Nat) (d : InstData)
    (ty : UInt32) (valid : ty ≠ invalid) (ok : SpillInput ptr (n+1) (x,b)) :
    let out := oneAnswer (builtArgs b.raw d #[x.id] ty)
    Generated b.raw d #[x.id] ty out →
    Capacity out.2 ptr.id n → SpillInput ptr n (bindValue b out) := by
  intro out saved space
  have live : InRange ptr.id b.raw.f.vals.size := ok.space.context
  have kept : «Func::val» out.2.f ptr.id = «Func::val» b.raw.f ptr.id := by
    simp only [«Func::val»,«$block_Func::val_0»,widen,saved.values,Array.getElem?_push_lt live.2,
      Array.getElem?_eq_getElem live.2]
  refine ⟨space,?_,⟨saved.valid,?_⟩,?_,?_⟩
  · change «Func::value_type» out.2.f ptr.id ≠ invalid
    simp only [«Func::value_type»,«$block_Func::value_type_0»,kept]
    exact ok.pointer
  · change «Func::value_type» out.2.f out.1 ≠ invalid
    rw [saved.kind]
    exact valid
  · change ReadyTable out.2.ssa
    rw [saved.preserves.ssa]
    exact ok.table
  · change out.2.var_types.size < invalid.toNat
    rw [emitted_names]
    exact ok.names

theorem spill_convert (s : ArithmeticSeeds) (b : SessionBuilder) (ptr x : Value)
    (n : Nat) (op : UInt32) (ty : Ty) (valid : ty.code ≠ invalid)
    (code : op ≠ 0 ∧ ¬op > lastConvert) (ok : SpillInput ptr (n+1) (x,b)) :
    let out := convertAnswer b.raw op ty.code x.id
    SpillInput ptr n (bindValue b out) ∧
    Generated b.raw (row convertCat op ty.code) #[x.id] ty.code out ∧
    ∃ bound, ∀ k ≥ bound, «ins_convert$fuel» (m := Option) k b op ty x = some (bindValue b out) := by
  obtain ⟨⟨q,run⟩,generated,space⟩ := converted s b.raw x.id ptr.id op ty.code n ok.space ok.value.valid code
  refine ⟨spill_step b ptr x n _ _ valid ok generated space,generated,q+1,?_⟩
  intro k hk
  obtain ⟨j,rfl⟩ : ∃ j, k = j+1 := ⟨k-1,by omega⟩
  dsimp only at run
  simp only [«ins_convert$fuel»,(run j (by omega)).2]
  rfl

inductive NarrowImmediate where
  | mask
  | left
  | signedRight

def NarrowImmediate.op : NarrowImmediate → UInt32
  | .mask => 10
  | .left => 16
  | .signedRight => 18

def NarrowImmediate.data (op : NarrowImmediate) (b : Builder) (x : UInt32) (imm : Int64) :=
  { row immediateCat op.op («Builder::ty_of» b x) with imm := UInt64.ofInt imm.toInt }

noncomputable def NarrowImmediate.run (op : NarrowImmediate) (k : Nat) (b : SessionBuilder)
    (x : Value) (imm : Int64) : Option Binding :=
  match op with
  | .mask => «ins_band_imm$fuel» k b x imm
  | .left => «ins_ishl_imm$fuel» k b x imm
  | .signedRight => «ins_sshr_imm$fuel» k b x imm

-- Mask recognition skips the last range check in Builder.binary_imm.
def NarrowImmediate.depth : NarrowImmediate → Nat
  | .mask => 22
  | .left | .signedRight => 24

theorem immediate_path (op : NarrowImmediate) (k : Nat) (b : SessionBuilder) (x : Value)
    (imm : Int64) (ready : Ready b.raw) (valid : «Builder::valid» b.raw x.id = (true,b.raw))
    (out : UInt32 × Builder)
    (done : «Builder::one$fuel» k b.raw (op.data b.raw x.id imm) #[x.id]
      («Builder::ty_of» b.raw x.id) = some out) :
    op.run (k+op.depth) b x imm = some (bindValue b out) := by
  have arg : single x.id = #[x.id] := rfl
  cases op <;>
    simp only [NarrowImmediate.run,NarrowImmediate.depth,«ins_band_imm$fuel»,«ins_ishl_imm$fuel»,
      «ins_sshr_imm$fuel»,«ins_binary_imm$fuel»,«Builder::binary_imm$fuel»,
      «$block_Builder::binary_imm_0$fuel»,
      «$block_Builder::binary_imm_1$fuel»,
      «$block_Builder::binary_imm_3$fuel»,
      «$block_Builder::binary_imm_5$fuel»,
      «$block_Builder::binary_imm_7$fuel»,
      «$block_Builder::binary_imm_9$fuel»,
      «$block_Builder::binary_imm_6$fuel»,
      «$block_Builder::binary_imm_10$fuel»,
      «$block_Builder::binary_imm_11$fuel»,
      «$block_Builder::binary_imm_13$fuel»,
      «$block_Builder::binary_imm_15$fuel»,
      «$block_Builder::binary_imm_12$fuel»,
      «$block_Builder::binary_imm_17$fuel»,
      «$block_Builder::binary_imm_18$fuel»,
      «$block_Builder::binary_imm_21$fuel»,
      «$block_Builder::binary_imm_22$fuel»,
      «$block_Builder::binary_imm_24$fuel»,
      «$block_Builder::binary_imm_25$fuel»,
      «$block_Builder::binary_imm_28$fuel»,
      «$block_Builder::binary_imm_29$fuel»,
      «$block_Builder::binary_imm_31$fuel»,
      «$block_Builder::binary_imm_32$fuel»,
      no_error _ ready,valid,Bool.not_true,Bool.false_eq_true,ite_false] <;>
    simp only [NarrowImmediate.data,NarrowImmediate.op,immediateCat] at done <;>
    simp only [arg,done,Option.bind_eq_bind,Option.bind_some] <;> rfl

theorem spill_immediate (s : ArithmeticSeeds) (op : NarrowImmediate) (b : SessionBuilder)
    (ptr x : Value) (imm : Int64) (n : Nat) (ok : SpillInput ptr (n+1) (x,b)) :
    let d := op.data b.raw x.id imm
    let ty := «Builder::ty_of» b.raw x.id
    let out := oneAnswer (builtArgs b.raw d #[x.id] ty)
    SpillInput ptr n (bindValue b out) ∧ Generated b.raw d #[x.id] ty out ∧
    ∃ bound, ∀ k ≥ bound, op.run k b x imm = some (bindValue b out) := by
  intro d ty out
  have cat : d.cat = immediateCat := rfl
  have straight : Straight d := by constructor <;> rw [cat] <;> decide
  obtain ⟨⟨q,run⟩,made⟩ := unary_exact s b ptr n x d ty straight ok.space ok.value.valid
  have generated : Generated b.raw d #[x.id] ty out := made.emitted
  have small : b.raw.f.vals.size < 2^64 := by
    have bound : b.raw.f.vals.size + (n+1) + 1 < invalid.toNat := ok.space.vals
    have := invalid.toNat_lt
    omega
  refine ⟨spill_step b ptr x n d ty ok.value.type ok generated made.capacity,generated,q+op.depth,?_⟩
  intro k hk
  rw [← Nat.sub_add_cancel (show op.depth ≤ k by omega)]
  exact immediate_path op _ b x imm ok.space.ready (accepted_value _ _ small ok.value.valid)
    out (run (k-op.depth) (by omega)).2

inductive SpillCast where
  | reduce
  | signed
  | unsigned

def SpillCast.op : SpillCast → UInt32
  | .reduce => reduceOp
  | .signed => signedExtendOp
  | .unsigned => unsignedOp

noncomputable def SpillCast.run (op : SpillCast) (k : Nat) (b : SessionBuilder)
    (ty : Ty) (x : Value) : Option Binding :=
  match op with
  | .reduce => «ins_ireduce$fuel» k b ty x
  | .signed => «ins_sextend$fuel» k b ty x
  | .unsigned => «ins_uextend$fuel» k b ty x

theorem spill_cast (s : ArithmeticSeeds) (op : SpillCast) (b : SessionBuilder) (ptr x : Value)
    (n : Nat) (ty : Ty) (valid : ty.code ≠ invalid) (ok : SpillInput ptr (n+1) (x,b)) :
    let out := convertAnswer b.raw op.op ty.code x.id
    SpillInput ptr n (bindValue b out) ∧
    Generated b.raw (row convertCat op.op ty.code) #[x.id] ty.code out ∧
    ∃ bound, ∀ k ≥ bound, op.run k b ty x = some (bindValue b out) := by
  have code : op.op ≠ 0 ∧ ¬op.op > lastConvert := by cases op <;> decide
  obtain ⟨state,generated,q,run⟩ := spill_convert s b ptr x n op.op ty valid code ok
  refine ⟨state,generated,q+1,?_⟩
  intro k hk
  obtain ⟨j,rfl⟩ : ∃ j, k = j+1 := ⟨k-1,by omega⟩
  have done := run j (by omega)
  cases op <;>
    simp only [SpillCast.op,reduceOp,signedExtendOp,unsignedOp] at done <;>
    simp only [SpillCast.run,«ins_ireduce$fuel»,«ins_sextend$fuel»,«ins_uextend$fuel»,done] <;> rfl

abbrev scalarWordBits : UInt64 := 64

def shiftAmount (kind : UInt64) := Int64.ofInt (Int.ofNat (scalarWordBits - kind_bits kind).toNat)

noncomputable def scalarConversion (k : Nat) (b : SessionBuilder) (x : Value)
    (kind : UInt64) (opt : Bool) : Option Binding := do
  if kind == wordKind then return (x,b)
  let typed := value_type b x
  let b := commitRaw b typed.2
  if code typed.1 != scalar64 then return (x,b)
  if opt then
    let low ← SpillCast.reduce.run (k+3) b (narrow_type (kind_bits kind)) x
    let mid := commitRaw b low.2
    if kind_unsigned kind then
      return keepBuilder mid (← SpillCast.unsigned.run (k+2) mid ty_i64 low.1)
    else
      return keepBuilder mid (← SpillCast.signed.run (k+2) mid ty_i64 low.1)
  if kind_unsigned kind then
    return keepBuilder b (← NarrowImmediate.mask.run (k+1) b x (kind_mask kind))
  let high ← NarrowImmediate.left.run k b x (shiftAmount kind)
  let mid := commitRaw b high.2
  return keepBuilder mid (← NarrowImmediate.signedRight.run k mid high.1 (shiftAmount kind))

theorem scalar_conversion (k : Nat) (b : SessionBuilder) (x : Value) (kind : UInt64) (opt : Bool) :
    «coerce$fuel» (m := Option) (k+10) b x kind opt = scalarConversion k b x kind opt := by
  simp only [scalarConversion,wordKind,scalar64,scalarWordBits,shiftAmount,keepBuilder,commitRaw,
    SpillCast.run,NarrowImmediate.run,«coerce$fuel»,
    «$block_coerce_0$fuel»,«$block_coerce_1$fuel»,«$block_coerce_2$fuel»,«$block_coerce_3$fuel»,
    «$block_coerce_4$fuel»,«$block_coerce_5$fuel»,«$block_coerce_6$fuel»,«$block_coerce_8$fuel»,
    «$block_coerce_9$fuel»,«$block_coerce_10$fuel»,«$block_coerce_11$fuel»,«$block_coerce_12$fuel»,
    «$block_coerce_13$fuel»,«$block_coerce_15$fuel»,«$block_coerce_16$fuel»,«$block_coerce_17$fuel»,
    ite_true]

theorem narrow_valid (bits : UInt64) : (narrow_type bits).code ≠ invalid := by
  simp only [narrow_type,«$block_narrow_type_0»,«$block_narrow_type_2»,Id.run]
  split
  · decide
  · split <;> decide

-- Narrowing uses at most two one-result instructions.
abbrev scalarCost : Nat := 2

theorem scalar_ready (s : ArithmeticSeeds) (b : SessionBuilder) (ptr x : Value) (kind : UInt64)
    (opt : Bool) (n : Nat) (ok : SpillInput ptr (n+scalarCost) (x,b)) :
    ∃ out, SpillInput ptr n (bindValue b out) ∧ ConversionFrame b.raw out.2 scalarCost ∧
      ∃ bound, ∀ k ≥ bound, «coerce$fuel» (m := Option) k b x kind opt = some (bindValue b out) := by
  suffices ∃ out, SpillInput ptr n (bindValue b out) ∧ ConversionFrame b.raw out.2 scalarCost ∧
      ∃ bound, ∀ k ≥ bound, scalarConversion k b x kind opt = some (bindValue b out) by
    obtain ⟨out,valid,slots,q,run⟩ := this
    refine ⟨out,valid,slots,q+10,?_⟩
    intro k hk
    rw [← Nat.sub_add_cancel (show 10 ≤ k by omega),scalar_conversion,run _ (by omega)]
  have same : SpillInput ptr n (bindValue b (x.id,b.raw)) := ok.weaken (Nat.le_add_right _ _)
  have sameRaw : commitRaw b b = b := rfl
  have raw (out : UInt32 × Builder) : commitRaw b (bindValue b out).2 = (bindValue b out).2 := rfl
  simp only [scalarConversion,spill_type b ptr x _ ok,sameRaw]
  split
  · exact ⟨_,same,ConversionFrame.same _,0,fun _ _ => rfl⟩
  split
  · exact ⟨_,same,ConversionFrame.same _,0,fun _ _ => rfl⟩
  split
  · obtain ⟨low,first,p,reduce⟩ :=
      spill_cast s .reduce b ptr x (n+1) _ (narrow_valid (kind_bits kind)) ok
    let cut := bindValue b (convertAnswer b.raw SpillCast.reduce.op (narrow_type (kind_bits kind)).code x.id)
    split
    · obtain ⟨valid,second,q,extend⟩ :=
        spill_cast s .unsigned cut.2 ptr cut.1 n ty_i64 (by decide) low
      refine ⟨_,valid,?_,max p q,?_⟩
      · exact (generated_frame _ _ _ _ first).chain (generated_frame _ _ _ _ second)
      intro k hk
      unfold cut at extend
      simp only [reduce (k+3) (by omega),Option.bind_eq_bind,Option.bind_some,raw,
        extend (k+2) (by omega)]
      rfl
    · obtain ⟨valid,second,q,extend⟩ :=
        spill_cast s .signed cut.2 ptr cut.1 n ty_i64 (by decide) low
      refine ⟨_,valid,?_,max p q,?_⟩
      · exact (generated_frame _ _ _ _ first).chain (generated_frame _ _ _ _ second)
      intro k hk
      unfold cut at extend
      simp only [reduce (k+3) (by omega),Option.bind_eq_bind,Option.bind_some,raw,
        extend (k+2) (by omega)]
      rfl
  split
  · obtain ⟨valid,second,q,run⟩ := spill_immediate s .mask b ptr x (kind_mask kind) n
      (ok.weaken (by unfold scalarCost; omega))
    refine ⟨_,valid,?_,q,?_⟩
    · exact (generated_frame _ _ _ _ second).weaken (by simp [scalarCost])
    intro k hk
    simp only [run (k+1) (by omega)]
    rfl
  · obtain ⟨high,first,p,left⟩ := spill_immediate s .left b ptr x (shiftAmount kind) (n+1) ok
    let shifted := unaryResult b x (NarrowImmediate.left.data b.raw x.id (shiftAmount kind))
      («Builder::ty_of» b.raw x.id)
    obtain ⟨valid,second,q,right⟩ :=
      spill_immediate s .signedRight shifted.2 ptr shifted.1 (shiftAmount kind) n high
    refine ⟨_,valid,?_,max p q,?_⟩
    · exact (generated_frame _ _ _ _ first).chain (generated_frame _ _ _ _ second)
    intro k hk
    unfold shifted unaryResult at right
    simp only [left k (by omega),Option.bind_eq_bind,Option.bind_some,raw,right k (by omega)]
    rfl

-- An i128 source can require a low-word reduction before scalar narrowing.
abbrev spillConversionCost : Nat := scalarCost + 1

theorem conversion_ready (s : ArithmeticSeeds) (body : Body) (key : UInt64)
    (b : SessionBuilder) (ptr x : Value)
    (ok : SpillInput ptr (storeOperands+spillConversionCost) (x,b)) :
    ∃ out, ConvertedSpill body key b ptr x out ∧ ConversionFrame b.raw out.2.raw spillConversionCost := by
  let kind := at64 body.kinds key
  let opt := body.optimize
  suffices ∃ out, SpillInput ptr storeOperands out ∧ ConversionFrame b.raw out.2.raw spillConversionCost ∧
      ∃ bound, ∀ k ≥ bound, spillConversion k b x kind opt = some out by
    obtain ⟨out,valid,slots,run⟩ := this
    exact ⟨out,⟨valid.value.valid,valid.pointer,valid.space,valid.table,valid.names,run⟩,slots⟩
  have same := ok.weaken (Nat.le_add_right storeOperands spillConversionCost)
  have sameRaw : commitRaw b b = b := rfl
  have raw (out : UInt32 × Builder) : commitRaw b (bindValue b out).2 = (bindValue b out).2 := rfl
  simp only [spillConversion,spill_type b ptr x _ ok,sameRaw]
  split
  · exact ⟨_,same,ConversionFrame.same _,0,fun _ _ => rfl⟩
  split
  · split
    · split
      · obtain ⟨valid,second,p,run⟩ := spill_cast s .signed b ptr x storeOperands ty_i128
          (by decide) (ok.weaken (by decide))
        refine ⟨_,valid,?_,p,?_⟩
        · exact (generated_frame _ _ _ _ second).weaken (by simp [spillConversionCost,scalarCost])
        intro k hk
        have step := run (k+1) (by omega)
        unfold SpillCast.run at step
        simp only [step]
        rfl
      · obtain ⟨valid,second,p,run⟩ := spill_cast s .unsigned b ptr x storeOperands ty_i128
          (by decide) (ok.weaken (by decide))
        refine ⟨_,valid,?_,p,?_⟩
        · exact (generated_frame _ _ _ _ second).weaken (by simp [spillConversionCost,scalarCost])
        intro k hk
        have step := run (k+1) (by omega)
        unfold SpillCast.run at step
        simp only [step]
        rfl
    · exact ⟨_,same,ConversionFrame.same _,0,fun _ _ => rfl⟩
  split
  · obtain ⟨low,first,p,run⟩ := spill_cast s .reduce b ptr x (storeOperands+scalarCost)
      ty_i64 (by decide) ok
    let cut := bindValue b (convertAnswer b.raw SpillCast.reduce.op ty_i64.code x.id)
    obtain ⟨out,valid,slots,q,narrowing⟩ := scalar_ready s cut.2 ptr cut.1 kind opt storeOperands low
    refine ⟨_,valid,?_,max p q,?_⟩
    · exact (generated_frame _ _ _ _ first).chain slots
    intro k hk
    have step := run (k+1) (by omega)
    unfold SpillCast.run at step
    unfold cut at narrowing
    simp only [step,Option.bind_eq_bind,Option.bind_some,raw,narrowing (k+1) (by omega)]
    rfl
  · obtain ⟨out,valid,slots,q,narrowing⟩ := scalar_ready s b ptr x kind opt storeOperands
      (ok.weaken (by decide))
    refine ⟨_,valid,slots.weaken (by decide),q,?_⟩
    intro k hk
    simp only [narrowing k hk]
    rfl

end Resumption.Vesper.Session
