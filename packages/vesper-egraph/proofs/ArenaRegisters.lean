namespace Resumption.Vesper.Scalar
open ResumeEquations Transfer Temporaries

-- Fifty-percent occupancy is the production rehash threshold. The top
-- counter bound leaves room for both growth and multiplication by 100.
abbrev safeUsed : Nat := 2^51
abbrev safeBits : Nat := 52
abbrev spareReserve : Nat := 4

structure Reserved (s : Ssa) (n : Nat) : Prop where
  table : ReadyTable s
  bounded : ∃ bits, bits ≤ safeBits ∧ s.keys.size = 2^bits
  enough : 2 * spareReserve ≤ s.keys.size
  arithmetic : s.used.toNat + n < safeUsed
  vacantSlots : spareReserve ≤ s.keys.count vacant
  balance : s.keys.size + 2 * spareReserve ≤ 2 * (s.used.toNat + s.keys.count vacant)

theorem growth_iff (s : Ssa) (n : Nat) (r : Reserved s (n+1)) :
    needsGrowth s ↔ s.keys.size < 2 * (s.used.toNat + 1) := by
  obtain ⟨bits,bound,size⟩ := r.bounded
  have keys : s.keys.size ≤ 2^52 := by rw [size]; exact Nat.pow_le_pow_right (by decide) bound
  have count : s.used.toNat + n + 1 < 2^51 := by rw [Nat.add_assoc]; exact r.arithmetic
  have one : (s.used+1).toNat = s.used.toNat + 1 := by
    rw [UInt64.toNat_add,UInt64.toNat_one,Nat.mod_eq_of_lt (by omega)]
  have cap := (table_capacity r.table.shape).1
  unfold needsGrowth
  rw [gt_iff_lt,UInt64.lt_iff_toNat_lt,UInt64.toNat_mul,UInt64.toNat_mul,one,cap]
  change s.keys.size * 50 % _ < (s.used.toNat + 1) * 100 % _ ↔ _
  rw [Nat.mod_eq_of_lt (by omega),Nat.mod_eq_of_lt (by omega)]
  omega

theorem reservation (s : Ssa) (n : Nat) (r : Reserved s n) :
    TwoSlots s ∧ ∃ bits, bits < 61 ∧ s.keys.size = 2^bits := by
  obtain ⟨bits,bound,size⟩ := r.bounded
  have spare := r.vacantSlots
  unfold safeBits at bound
  unfold spareReserve at spare
  exact ⟨⟨r.table,⟨bits,by omega,size⟩,by omega⟩,bits,by omega,size⟩

theorem reserved_next {s out : Ssa} {x y v : UInt32} {n : Nat} (r : Reserved s (n+1))
    (saved : Defined s out x y v) : Reserved out n := by
  have ready := defined_again (reservation _ _ r).1 saved
  obtain ⟨t,p,stage,_,valid,rfl⟩ := saved.placed
  obtain ⟨bits,bound,size⟩ := r.bounded
  have enough := r.enough
  have arithmetic := r.arithmetic
  have balance := r.balance
  unfold safeBits at bound
  unfold safeUsed at arithmetic
  unfold spareReserve at enough balance
  have used : t.used = s.used ∧ 8 ≤ t.keys.size ∧ 5 ≤ t.keys.count vacant ∧
      t.keys.size + 8 ≤ 2 * (t.used.toNat + t.keys.count vacant) ∧
      ∃ m, m ≤ safeBits ∧ t.keys.size = 2^m := by
    rcases stage.route with ⟨keep,rfl⟩ | ⟨expand,grown⟩
    · rw [growth_iff _ n r] at keep
      exact ⟨rfl,enough,by omega,balance,bits,bound,size⟩
    · rw [growth_iff s n r] at expand
      have less : bits < 52 := by
        apply Nat.lt_of_not_ge
        intro h
        have high : 2^52 ≤ s.keys.size := by rw [size]; exact Nat.pow_le_pow_right (by decide) (by omega)
        omega
      have same : t.used = s.used := by rw [grown.kept]
      have fresh := grown.full.vacancies
      have len := grown.full.size
      rw [same]
      exact ⟨rfl,by omega,by omega,by omega,bits+1,less,by rw [len,size,Nat.pow_succ]⟩
  obtain ⟨same,minSize,room,held,power⟩ := used
  let k := key x y
  obtain ⟨len,_⟩ := set_lengths t k p v
  have post : (install t k p v).used.toNat + n < safeUsed ∧
      spareReserve ≤ (install t k p v).keys.count vacant ∧
      t.keys.size + 2 * spareReserve ≤ 2 * ((install t k p v).used.toNat + (install t k p v).keys.count vacant) := by
    have inc : (t.used + 1).toNat = t.used.toNat + 1 := by
      rw [UInt64.toNat_add,UInt64.toNat_one,Nat.mod_eq_of_lt (by rw [same]; omega)]
    rw [← same] at arithmetic
    unfold install safeUsed spareReserve
    split
    · dsimp only
      exact ⟨by omega,by omega,held⟩
    · simp only [Array.setIfInBounds,valid,dite_true,Array.count_set,inc]
      split <;> split <;> omega
  exact ⟨ready,by rw [len]; exact power,by rw [len]; exact minSize,post.1,post.2.1,
    by rw [len]; exact post.2.2⟩

abbrev initializerBudget : Nat := 3
abbrev integerConstant : UInt32 := 1
abbrev floatConstant : UInt32 := 2
abbrev doubleConstant : UInt32 := 3
abbrev concatenate : UInt32 := 27
abbrev floatLane : UInt64 := 2
abbrev doubleLane : UInt64 := 3
abbrev wideLane : UInt64 := 4
abbrev refreshLimit : UInt64 := 256

def integerAt (s : Seeds) (k : Nat) := openi (openc (oneAt s.emit k))
def floatAt (s : Seeds) (k : Nat) := openInsF32const (openRawF32const (oneAt s.emit k))
def doubleAt (s : Seeds) (k : Nat) := openInsF64const (openRawF64const (oneAt s.emit k))
def concatAt (s : Seeds) (k : Nat) := openInsIconcat (openRawIconcat (oneAt s.emit k))
def wideAt (s : Seeds) (k : Nat) := openWideConst (concatAt s k) (integerAt s k)
def zeroAt (s : Seeds) (k : Nat) :=
  openZeroOf (floatAt s k) (doubleAt s k) (wideAt s k) (integerAt s k)

def initializedAt (s : Seeds) (k : Nat) := openZeroed (zeroAt s k) (localWrite s k)

abbrev RoomFor (b : SessionBuilder) (n : Nat) := Available (state b (fun _ => 0)) n

theorem ensured_slots (b : Builder) : (ensure b).f.slots = b.f.slots := by
  unfold ensure
  split
  · rw [markAt,(mark_fields _ _ _ _).1]
    unfold inserted
    split
    · rfl
    · cases linked : («Func::blk» b.f b.position).inserted <;>
        cases empty : b.f.llast == invalid <;>
        simp only [invalid,«$block_invalid_0»,Id.run,pure] at empty <;>
        simp only [«Func::append_block»,«$block_Func::append_block_0»,«$block_Func::append_block_2»,
          «$block_Func::append_block_3»,linked,empty] <;> rfl
  · rfl

theorem appended_slots (f : Func) (i b : UInt32) :
    («Func::append_inst» f i b).2.slots = f.slots := by
  cases empty : («Func::blk» f b).last == invalid <;>
    simp only [invalid,«$block_invalid_0»,Id.run,pure] at empty <;>
    simp only [«Func::append_inst»,«$block_Func::append_inst_0»,empty] <;> rfl

theorem source_slots (f : Func) (i b src : UInt32) :
    let placed := («Func::append_inst» f i b).2
    (if src != invalid then («Func::set_srcloc» placed i src).2 else placed).slots = f.slots := by
  dsimp only
  split <;> exact appended_slots f i b

theorem built_slots (b : Builder) (d : InstData) (ty : UInt32) :
    (builtOne b d ty).2.f.slots = b.f.slots := by
  let first := «Func::make_inst» b.f d
  exact source_slots (singleResult first.2 first.1 ty) first.1 b.position b.srcloc

theorem placed_slots (b : Builder) (d : InstData) :
    (Transfer.place b d).f.slots = b.f.slots := by
  let first := «Func::make_inst» b.f d
  exact source_slots (Transfer.noResults first.2 first.1) first.1 b.position b.srcloc

theorem emitted_slots (b : Builder) (d : InstData) (args : I) (ty : UInt32) :
    (oneAnswer (builtArgs b d args ty)).2.f.slots = b.f.slots :=
  (built_slots (ensure (withArgs b args)) (operandRow b d args) ty).trans (ensured_slots (withArgs b args))

def RetainsValues (before after : Func) : Prop :=
  ∀ id, InRange id before.vals.size →
    InRange id after.vals.size ∧ «Func::value_type» after id = «Func::value_type» before id

theorem RetainsValues.chain {a b c : Func} (old : RetainsValues a b)
    (new : RetainsValues b c) : RetainsValues a c := by
  intro id valid
  obtain ⟨mid,first⟩ := old id valid
  obtain ⟨last,second⟩ := new id mid
  exact ⟨last,second.trans first⟩

theorem generated_values {b : Builder} {d : InstData} {args : I} {ty : UInt32}
    {out : UInt32 × Builder} (gen : Generated b d args ty out) : RetainsValues b.f out.2.f := by
  intro id valid
  have kept : «Func::val» out.2.f id = «Func::val» b.f id := by
    simp only [«Func::val»,«$block_Func::val_0»,widen,gen.values,Array.getElem?_push_lt valid.2,
      Array.getElem?_eq_getElem valid.2]
  refine ⟨⟨valid.1,?_⟩,?_⟩
  · rw [gen.values,Array.size_push]; exact Nat.lt_succ_of_lt valid.2
  · simp only [«Func::value_type»,«$block_Func::value_type_0»,kept]

structure Made (start : SessionBuilder) (n : Nat) (ty : UInt32) (answer : Value × SessionBuilder) : Prop where
  remains : RoomFor answer.2 n
  ssa : answer.2.raw.ssa = start.raw.ssa
  prior : RetainsValues start.raw.f answer.2.raw.f
  slots : answer.2.raw.f.slots = start.raw.f.slots
  names : answer.2.raw.var_types = start.raw.var_types
  position : answer.2.raw.position = start.raw.position
  valid : InRange answer.1.id answer.2.raw.f.vals.size
  typed : «Func::value_type» answer.2.raw.f answer.1.id = ty
  helpers : answer.2.helpers = start.helpers

def constantValue (b : SessionBuilder) (cat ty : UInt32) :=
  oneAnswer (builtArgs b.raw (row cat 0 ty) #[] ty)

theorem constant_row (b : SessionBuilder) (n : Nat) (cat ty : UInt32)
    (room : RoomFor b (n+1)) :
    let out := constantValue b cat ty
    Generated b.raw (row cat 0 ty) #[] ty out ∧ Made b n ty (combine b out) := by
  have cap := available_step room
  have single : Room b.raw 0 :=
    ⟨cap.ready,cap.writable,cap.inside,cap.insts,cap.vals,
      by have h : b.raw.f.args.size+2 < 2^32 := cap.args; omega,cap.results⟩
  have saved := typed_one b.raw (row cat 0 ty) ty #[] single
  let out := constantValue b cat ty
  change Generated b.raw (row cat 0 ty) #[] ty out at saved
  have a : out.2.f.vals.size = b.raw.f.vals.size+1 := by
    simpa using congrArg Array.size saved.values
  have args : out.2.f.args.size = b.raw.f.args.size := by simpa using congrArg Array.size saved.args
  have r : out.2.f.results.size = b.raw.f.results.size+1 := by simpa using congrArg Array.size saved.results
  have d : out.2.f.insts.size = b.raw.f.insts.size+1 := saved.count
  have pos : out.2.position = b.raw.position := saved.preserves.position
  have len : out.2.f.blocks.size = b.raw.f.blocks.size := saved.preserves.blocks
  have sufficient : RoomFor (combine b out).2 n := by
    obtain ⟨_,_,inside,insts,vals,space,results⟩ := room
    change Available ⟨out.2,fun _ => 0⟩ n
    simp only [state] at inside insts vals space results
    refine ⟨saved.preserves.ready,saved.preserves.writable,?_,?_,?_,?_,?_⟩ <;> dsimp only
    · rw [pos,len]; exact inside
    all_goals omega
  exact ⟨saved,sufficient,saved.preserves.ssa,generated_values saved,
    emitted_slots b.raw _ _ _,emitted_names b.raw _ _ _,pos,saved.valid,saved.kind,rfl⟩

theorem constant_run (s : Seeds) (b : SessionBuilder) (n : Nat) (cat ty : UInt32)
    (room : RoomFor b (n+1)) (straight : Straight (row cat 0 ty)) :
    Stable (fun k => oneAt s.emit k b.raw (row cat 0 ty) #[] ty)
      (fun k => «Builder::one$fuel» k b.raw (row cat 0 ty) #[] ty) (constantValue b cat ty) := by
  have cap := available_step room
  have small : b.raw.f.vals.size < 2^64 := by
    have v : b.raw.f.vals.size < invalid.toNat := cap.vals
    have := invalid.toNat_lt
    omega
  exact single_exact b.raw cap.writable cap.ready small _ straight _ _ (by decide) (by simp) s.emit

theorem integer_path (s : Seeds) (k : Nat) (b : SessionBuilder) :
    integerAt s k b ty_i64 0 = combine b (oneAt s.emit k b.raw (row integerConstant 0 scalar64) #[] scalar64) ∧
    «ins_iconst$fuel» (m := Option) (k+2) b ty_i64 0 =
      (do let r ← «Builder::one$fuel» k b.raw (row integerConstant 0 scalar64) #[] scalar64
          pure (combine b r)) := by
  have rowEq : {row 1 0 ty_i64.code with imm := mask (UInt64.ofInt (Int64.toInt 0)) (lane_bits (lane ty_i64.code))} =
      row integerConstant 0 scalar64 := rfl
  simp only [integerAt,openi,openc,Id.run,rowEq,
    show Array.emptyWithCapacity (α := UInt32) 0 = #[] from rfl,
    «ins_iconst$fuel»,«Builder::iconst$fuel»,bind_assoc,pure_bind]
  exact ⟨rfl,rfl⟩

theorem integer_zero (s : Seeds) (b : SessionBuilder) (n : Nat) (room : RoomFor b (n+1)) :
    Stable (fun k => integerAt s k b ty_i64 0) (fun k => «ins_iconst$fuel» k b ty_i64 0)
      (combine b (constantValue b integerConstant scalar64)) := by
  obtain ⟨q,run⟩ := constant_run s b n integerConstant scalar64 room
    ⟨(by decide : integerConstant ≠ jumpCat),(by decide : integerConstant ≠ brifCat),
      (by decide : integerConstant ≠ tableCat),rfl⟩
  refine ⟨q+2,?_⟩
  intro k hk
  obtain ⟨m,rfl⟩ : ∃ m, k = m+2 := ⟨k-2,by omega⟩
  dsimp only at run ⊢
  constructor
  · rw [(integer_path s (m+2) b).1,(run (m+2) (by omega)).1]
  · rw [(integer_path s m b).2,(run m (by omega)).2]
    rfl

theorem float_path (s : Seeds) (k : Nat) (b : SessionBuilder) :
    floatAt s k b 0 = combine b (oneAt s.emit k b.raw (row floatConstant 0 ty_f32.code) #[] ty_f32.code) ∧
    «ins_f32const$fuel» (m := Option) (k+3) b 0 =
      (do let r ← «Builder::one$fuel» k b.raw (row floatConstant 0 ty_f32.code) #[] ty_f32.code
          pure (combine b r)) := by
  have rowEq : {row 2 0 6 with imm := w 0} =
      row floatConstant 0 ty_f32.code := rfl
  simp only [floatAt,openInsF32const,openRawF32const,Id.run,rowEq,
    show Array.emptyWithCapacity (α := UInt32) 0 = #[] from rfl,
    «ins_f32const$fuel»,«Builder::f32const$fuel»,«$block_Builder::f32const_0$fuel»,bind_assoc,pure_bind]
  exact ⟨rfl,rfl⟩

theorem float_zero (s : Seeds) (b : SessionBuilder) (n : Nat) (room : RoomFor b (n+1)) :
    Stable (fun k => floatAt s k b 0) (fun k => «ins_f32const$fuel» k b 0)
      (combine b (constantValue b floatConstant ty_f32.code)) := by
  obtain ⟨q,run⟩ := constant_run s b n floatConstant ty_f32.code room
    ⟨(by decide : floatConstant ≠ jumpCat),(by decide : floatConstant ≠ brifCat),
      (by decide : floatConstant ≠ tableCat),rfl⟩
  refine ⟨q+3,?_⟩
  intro k hk
  obtain ⟨m,rfl⟩ : ∃ m, k = m+3 := ⟨k-3,by omega⟩
  dsimp only at run ⊢
  constructor
  · rw [(float_path s (m+3) b).1,(run (m+3) (by omega)).1]
  · rw [(float_path s m b).2,(run m (by omega)).2]
    rfl

theorem double_path (s : Seeds) (k : Nat) (b : SessionBuilder) :
    doubleAt s k b 0 = combine b (oneAt s.emit k b.raw (row doubleConstant 0 ty_f64.code) #[] ty_f64.code) ∧
    «ins_f64const$fuel» (m := Option) (k+3) b 0 =
      (do let r ← «Builder::one$fuel» k b.raw (row doubleConstant 0 ty_f64.code) #[] ty_f64.code
          pure (combine b r)) := by
  have rowEq : {row 3 0 7 with imm := 0} =
      row doubleConstant 0 ty_f64.code := rfl
  simp only [doubleAt,openInsF64const,openRawF64const,Id.run,rowEq,
    show Array.emptyWithCapacity (α := UInt32) 0 = #[] from rfl,
    «ins_f64const$fuel»,«Builder::f64const$fuel»,«$block_Builder::f64const_0$fuel»,bind_assoc,pure_bind]
  exact ⟨rfl,rfl⟩

theorem double_zero (s : Seeds) (b : SessionBuilder) (n : Nat) (room : RoomFor b (n+1)) :
    Stable (fun k => doubleAt s k b 0) (fun k => «ins_f64const$fuel» k b 0)
      (combine b (constantValue b doubleConstant ty_f64.code)) := by
  obtain ⟨q,run⟩ := constant_run s b n doubleConstant ty_f64.code room
    ⟨(by decide : doubleConstant ≠ jumpCat),(by decide : doubleConstant ≠ brifCat),
      (by decide : doubleConstant ≠ tableCat),rfl⟩
  refine ⟨q+3,?_⟩
  intro k hk
  obtain ⟨m,rfl⟩ : ∃ m, k = m+3 := ⟨k-3,by omega⟩
  dsimp only at run ⊢
  constructor
  · rw [(double_path s (m+3) b).1,(run (m+3) (by omega)).1]
  · rw [(double_path s m b).2,(run m (by omega)).2]
    rfl


def joinedZero (b : SessionBuilder) (lo hi : Value) :=
  oneAnswer (builtArgs b.raw (row concatenate 0 scalar64) #[lo.id,hi.id] ty_i128.code)

theorem concat_zero (s : Seeds) (b : SessionBuilder) (lo hi : Value) (n : Nat)
    (room : RoomFor b (n+1)) (low : InRange lo.id b.raw.f.vals.size)
    (high : InRange hi.id b.raw.f.vals.size) (kind : «Builder::ty_of» b.raw lo.id = scalar64) :
    let out := combine b (joinedZero b lo hi)
    Made b n ty_i128.code out ∧ Stable (fun k => concatAt s k b lo hi)
      (fun k => «ins_iconcat$fuel» k b lo hi) out := by
  have cap := available_step room
  have small : b.raw.f.vals.size < 2^64 := by
    have v : b.raw.f.vals.size < invalid.toNat := cap.vals
    have := invalid.toNat_lt
    omega
  have straight : Straight (row concatenate 0 scalar64) :=
    ⟨(by decide : concatenate ≠ jumpCat),(by decide : concatenate ≠ brifCat),
      (by decide : concatenate ≠ tableCat),rfl⟩
  have saved := typed_one b.raw (row concatenate 0 scalar64) ty_i128.code #[lo.id,hi.id] cap
  have valid := accepted_value b.raw _ small low
  have args : Resumption.Vesper.pair lo.id hi.id = #[lo.id,hi.id] := rfl
  have next := available_next (t := state (combine b (joinedZero b lo hi)).2 (fun _ => 0))
    (id := (joinedZero b lo hi).1) room saved
  obtain ⟨q,run⟩ := single_exact b.raw cap.writable cap.ready small _ straight ty_i128.code
    #[lo.id,hi.id] (by change 2 < 2^64; decide) (by simp [low,high]) s.emit
  refine ⟨⟨next,saved.preserves.ssa,generated_values saved,
    emitted_slots b.raw _ _ _,emitted_names b.raw _ _ _,saved.preserves.position,
    saved.valid,saved.kind,rfl⟩,q+7,?_⟩
  intro k hk
  obtain ⟨m,rfl⟩ : ∃ m, k = m+7 := ⟨k-7,by omega⟩
  have ty : double scalar64 = ty_i128.code := by decide
  have ok := no_error b.raw cap.ready
  unfold concatenate at run
  constructor
  · simp only [concatAt,openInsIconcat,openRawIconcat,ok,valid,Bool.not_true,
      Bool.false_eq_true,ite_false,args,kind,ty,(run (m+7) (by omega)).1]
    rfl
  · simp only [«ins_iconcat$fuel»,«Builder::iconcat$fuel»,«$block_Builder::iconcat_0$fuel»,
      «$block_Builder::iconcat_2$fuel»,«$block_Builder::iconcat_3$fuel»,
      «$block_Builder::iconcat_5$fuel»,«$block_Builder::iconcat_6$fuel»,
      ok,valid,Bool.not_true,Bool.false_eq_true,ite_false,args,kind,ty,
      (run m (by omega)).2,Option.bind_eq_bind,Option.bind_some]
    rfl

theorem wide_steps (s : Seeds) (b : SessionBuilder) (lo hi out : Value × SessionBuilder)
    (lowCtx : lo.2.helpers = b.helpers) (highCtx : hi.2.helpers = b.helpers) (outCtx : out.2.helpers = b.helpers)
    (a : Stable (fun k => integerAt s k b ty_i64 0) (fun k => «ins_iconst$fuel» k b ty_i64 0) lo)
    (c : Stable (fun k => integerAt s k lo.2 ty_i64 0) (fun k => «ins_iconst$fuel» k lo.2 ty_i64 0) hi)
    (d : Stable (fun k => concatAt s k hi.2 lo.1 hi.1) (fun k => «ins_iconcat$fuel» k hi.2 lo.1 hi.1) out) :
    Stable (fun k => wideAt s k b 0 0) (fun k => «wide_const$fuel» k b 0 0) out := by
  obtain ⟨q,low⟩ := a
  obtain ⟨r,high⟩ := c
  obtain ⟨p,concat⟩ := d
  refine ⟨q+r+p+1,?_⟩
  rintro (_|k) h
  · omega
  have cast : Int64.ofInt (Int.ofNat (0:UInt64).toNat) = 0 := rfl
  simp only [wideAt,openWideConst,commit_helpers b lo.2 lowCtx,commit_helpers b hi.2 highCtx,commit_helpers b out.2 outCtx,«wide_const$fuel»,cast,(low (k+1) (by omega)).1,
    (high (k+1) (by omega)).1,(concat (k+1) (by omega)).1,(low k (by omega)).2,
    (high k (by omega)).2,(concat k (by omega)).2,Option.bind_eq_bind,Option.bind_some]
  exact ⟨rfl,rfl⟩

theorem preserved_low (b : SessionBuilder) (v : Value)
    (live : InRange v.id b.raw.f.vals.size) (ty : «Func::value_type» b.raw.f v.id = scalar64)
    (n : Nat) (room : RoomFor b (n+1)) :
    let out := constantValue b integerConstant scalar64
    InRange v.id out.2.f.vals.size ∧ «Builder::ty_of» out.2 v.id = scalar64 := by
  intro out
  have generated := (constant_row b n integerConstant scalar64 room).1
  have values : out.2.f.vals = b.raw.f.vals.push ⟨resultKind,out.2.last,0,scalar64⟩ := generated.values
  have bound := live.2
  refine ⟨⟨live.1,by rw [values,Array.size_push]; omega⟩,?_⟩
  have kept : «Func::val» out.2.f v.id = «Func::val» b.raw.f v.id := by
    simp only [«Func::val»,«$block_Func::val_0»,widen,values,Array.getElem?_push_lt bound,
      Array.getElem?_eq_getElem bound]
  change «Func::value_type» out.2.f v.id = scalar64
  rw [← ty]
  simp only [«Func::value_type»,«$block_Func::value_type_0»,kept]

theorem wide_zero (s : Seeds) (b : SessionBuilder) (n : Nat) (room : RoomFor b (n+initializerBudget)) :
    ∃ out, Made b n ty_i128.code out ∧
      Stable (fun k => wideAt s k b 0 0) (fun k => «wide_const$fuel» k b 0 0) out := by
  let lo := combine b (constantValue b integerConstant scalar64)
  let hi := combine lo.2 (constantValue lo.2 integerConstant scalar64)
  have first : Made b (n+2) scalar64 lo := (constant_row b (n+2) _ _ room).2
  have second : Made lo.2 (n+1) scalar64 hi := (constant_row lo.2 (n+1) _ _ first.remains).2
  obtain ⟨valid,ty⟩ := preserved_low lo.2 lo.1 first.valid first.typed (n+1) first.remains
  obtain ⟨last,concat⟩ := concat_zero s hi.2 lo.1 hi.1 n second.remains valid second.valid ty
  let out := combine hi.2 (joinedZero hi.2 lo.1 hi.1)
  have hiCtx := second.helpers.trans first.helpers
  have outCtx := last.helpers.trans hiCtx
  refine ⟨out,⟨last.remains,last.ssa.trans (second.ssa.trans first.ssa),
    first.prior.chain (second.prior.chain last.prior),last.slots.trans (second.slots.trans first.slots),
    last.names.trans (second.names.trans first.names),last.position.trans (second.position.trans first.position),
    last.valid,last.typed,outCtx⟩,?_⟩
  exact wide_steps s b lo hi out first.helpers hiCtx outCtx (integer_zero s b (n+2) room)
    (integer_zero s lo.2 (n+1) first.remains) concat

theorem lane_zeros (s : Seeds) (b : SessionBuilder) (lane : UInt64) (n : Nat)
    (room : RoomFor b (n+initializerBudget)) :
    (lane_type lane).code ≠ invalid ∧ ∃ out, Made b n (lane_type lane).code out ∧
      Stable (fun k => zeroAt s k b lane) (fun k => «zero_of$fuel» k b lane) out := by
  have one : RoomFor b (n+1) := available_less room (by unfold initializerBudget; omega)
  by_cases f : lane = floatLane
  · subst lane
    obtain ⟨q,run⟩ := float_zero s b n one
    refine ⟨by decide,_,(constant_row b n floatConstant ty_f32.code one).2,q+8,?_⟩
    intro k hk
    obtain ⟨m,rfl⟩ : ∃ m, k = m+8 := ⟨k-8,by omega⟩
    simp only [zeroAt,openZeroOf,floatLane,«zero_of$fuel»,«$block_zero_of_0$fuel»,
      «$block_zero_of_1$fuel»,beq_self_eq_true,ite_true,(run (m+8) (by omega)).1,
      (run (m+5) (by omega)).2,Option.bind_eq_bind,Option.bind_some]
    exact ⟨rfl,rfl⟩
  by_cases d : lane = doubleLane
  · subst lane
    obtain ⟨q,run⟩ := double_zero s b n one
    refine ⟨by decide,_,(constant_row b n doubleConstant ty_f64.code one).2,q+8,?_⟩
    intro k hk
    obtain ⟨m,rfl⟩ : ∃ m, k = m+8 := ⟨k-8,by omega⟩
    simp only [zeroAt,openZeroOf,doubleLane,«zero_of$fuel»,«$block_zero_of_0$fuel»,
      «$block_zero_of_2$fuel»,«$block_zero_of_4$fuel»,beq_self_eq_true,ite_true,
      show ((3:UInt64) == 2) = false from rfl,Bool.false_eq_true,ite_false,
      (run (m+8) (by omega)).1,(run (m+4) (by omega)).2,Option.bind_eq_bind,Option.bind_some]
    exact ⟨rfl,rfl⟩
  by_cases w : lane = wideLane
  · subst lane
    obtain ⟨out,made,q,run⟩ := wide_zero s b n room
    refine ⟨by decide,out,made,q+8,?_⟩
    intro k hk
    obtain ⟨m,rfl⟩ : ∃ m, k = m+8 := ⟨k-8,by omega⟩
    simp only [zeroAt,openZeroOf,wideLane,commit_helpers b out.2 made.helpers,«zero_of$fuel»,«$block_zero_of_0$fuel»,
      «$block_zero_of_2$fuel»,«$block_zero_of_5$fuel»,«$block_zero_of_7$fuel»,
      beq_self_eq_true,ite_true,show ((4:UInt64) == 2) = false from rfl,
      show ((4:UInt64) == 3) = false from rfl,Bool.false_eq_true,ite_false,
      (run (m+8) (by omega)).1,(run (m+3) (by omega)).2,Option.bind_eq_bind,Option.bind_some]
    exact ⟨rfl,rfl⟩
  unfold floatLane at f
  unfold doubleLane at d
  unfold wideLane at w
  have kind : lane_type lane = ty_i64 := by
    simp only [lane_type,«$block_lane_type_0»,«$block_lane_type_2»,«$block_lane_type_5»,
      beq_eq_false_iff_ne.mpr f,beq_eq_false_iff_ne.mpr d,beq_eq_false_iff_ne.mpr w,
      Bool.false_eq_true,ite_false]
    rfl
  rw [kind]
  obtain ⟨q,run⟩ := integer_zero s b n one
  refine ⟨by decide,_,(constant_row b n integerConstant scalar64 one).2,q+8,?_⟩
  intro k hk
  obtain ⟨m,rfl⟩ : ∃ m, k = m+8 := ⟨k-8,by omega⟩
  simp only [zeroAt,openZeroOf,«zero_of$fuel»,«$block_zero_of_0$fuel»,
    «$block_zero_of_2$fuel»,«$block_zero_of_5$fuel»,«$block_zero_of_8$fuel»,
    beq_eq_false_iff_ne.mpr f,beq_eq_false_iff_ne.mpr d,beq_eq_false_iff_ne.mpr w,
    Bool.false_eq_true,ite_false,(run (m+8) (by omega)).1,(run (m+3) (by omega)).2,
    Option.bind_eq_bind,Option.bind_some]
  exact ⟨rfl,rfl⟩

-- Enough room for all constants followed by a comparison and extension.
abbrev followingRows : Nat := 2

structure RegisterRoom (b : SessionBuilder) (n : Nat) : Prop where
  rows : RoomFor b (initializerBudget * n + followingRows)
  names : b.raw.var_types.size + n + 1 < invalid.toNat
  reserve : Reserved b.raw.ssa n
  idle : b.raw.ssa.call_kind.size = 0
  stack : b.raw.ssa.results.size < 2^64

def extendNames (b : SessionBuilder) (lane : UInt64) :=
  {b with raw := Temporaries.declared b.raw (lane_type lane).code}

theorem initialize_one (s : Seeds) (b : SessionBuilder) (lane : UInt64) (mid : Value × SessionBuilder)
    (last : SessionBuilder) (midCtx : mid.2.helpers = b.helpers) (lastCtx : last.helpers = b.helpers)
    (name : declare_var b (lane_type lane) = (⟨nextVar b.raw⟩,extendNames b lane))
    (zero : Stable (fun k => zeroAt s k (extendNames b lane) lane)
      (fun k => «zero_of$fuel» k (extendNames b lane) lane) mid)
    (stored : Stable (fun k => localWrite s k mid.2 ⟨nextVar b.raw⟩ mid.1)
      (fun k => «def_var$fuel» k mid.2 ⟨nextVar b.raw⟩ mid.1) ((),last)) :
    Stable (fun k => initializedAt s k b lane)
      (fun k => «zeroed$fuel» k b lane) (nextVar b.raw,last) := by
  obtain ⟨q,make⟩ := zero
  obtain ⟨r,save⟩ := stored
  refine ⟨q+r+1,?_⟩
  rintro (_|k) hk
  · omega
  simp only [initializedAt,openZeroed,«zeroed$fuel»,name,commit_helpers b (extendNames b lane) rfl,commit_helpers b mid.2 midCtx,commit_helpers b last lastCtx,(make (k+1) (by omega)).1,
    (make k (by omega)).2,(save (k+1) (by omega)).1,(save k (by omega)).2,
    Option.bind_eq_bind,Option.bind_some]
  exact ⟨rfl,rfl⟩

structure RegisterStep (s : Seeds) (b next : SessionBuilder) (lane : UInt64) (n : Nat) : Prop where
  ready : RegisterRoom next n
  helpers : next.helpers = b.helpers
  run : Stable (fun k => initializedAt s k b lane)
    (fun k => «zeroed$fuel» k b lane) (nextVar b.raw,next)
  fresh : (nextVar b.raw).toNat = b.raw.var_types.size
  pos : next.raw.position = b.raw.position
  names : next.raw.var_types = b.raw.var_types.push (lane_type lane).code
  prior : RetainsValues b.raw.f next.raw.f
  slots : next.raw.f.slots = b.raw.f.slots
  bound : ∃ v, Live next.raw v ∧ (lane_type lane).code ≠ invalid ∧
    Defined b.raw.ssa next.raw.ssa (nextVar b.raw) b.raw.position v

theorem RegisterStep.preserve {s : Seeds} {b next : SessionBuilder} {lane : UInt64} {n : Nat}
    (step : RegisterStep s b next lane n) {var id : UInt32}
    (name : LocalName b.raw var id) (live : Live b.raw id) :
    LocalName next.raw var id ∧ Live next.raw id := by
  obtain ⟨ty,atVar,typed⟩ := name.declared
  have inside := (Array.getElem?_eq_some_iff.mp atVar).choose
  have distinct : var ≠ nextVar b.raw := by
    intro eq
    rw [eq,widen,step.fresh] at inside
    omega
  obtain ⟨_,_,_,stored⟩ := step.bound
  obtain ⟨valid,same⟩ := step.prior id live.valid
  refine ⟨⟨step.ready.rows.ready,step.ready.rows.writable,step.ready.idle,step.ready.stack,
    ⟨ty,?_,typed⟩,?_,name.live⟩,valid,?_⟩
  · rw [step.names,Array.getElem?_push_lt inside,← Array.getElem?_eq_getElem inside,atVar]
  · rw [step.pos,stored.keeps var b.raw.position (Or.inl distinct)
      (by rw [name.read]; exact name.live),name.read]
  · rw [same]; exact live.type

theorem initialize_register (s : Seeds) (b : SessionBuilder) (lane : UInt64) (n : Nat)
    (room : RegisterRoom b (n+1)) : ∃ next, RegisterStep s b next lane n := by
  let after := initializerBudget * n + followingRows
  have enough := room.names
  obtain ⟨decl,fresh,_,typed⟩ := declaration b.raw (lane_type lane).code room.rows.ready (by omega)
  have name : declare_var b (lane_type lane) = (⟨nextVar b.raw⟩,extendNames b lane) := by
    simp only [declare_var,«$block_declare_var_0»,decl]
    rfl
  have rows : RoomFor (extendNames b lane) (after+initializerBudget) := by
    have w := room.rows.writable
    obtain ⟨ready,_,inside,insts,vals,args,results⟩ := room.rows
    have eq : after+initializerBudget = initializerBudget*(n+1)+followingRows := by
      unfold after initializerBudget
      omega
    rw [eq]
    exact ⟨ready,⟨w.position,w.openBlock,w.fits⟩,inside,insts,vals,args,results⟩
  obtain ⟨ty,mid,ok,zero⟩ := lane_zeros s _ lane after rows
  have names : mid.2.raw.var_types = (Temporaries.declared b.raw (lane_type lane).code).var_types := ok.names
  have pos : mid.2.raw.position = b.raw.position := ok.position
  have original : mid.2.raw.ssa = b.raw.ssa := ok.ssa
  have small : mid.2.raw.f.vals.size < 2^64 := by
    have cap : mid.2.raw.f.vals.size + after ≤ invalid.toNat := ok.remains.vals
    have := invalid.toNat_lt
    omega
  obtain ⟨out,definition,write⟩ := local_write s mid.2 ⟨nextVar b.raw⟩ mid.1 ok.remains.ready small
    ok.remains.writable.position (by rw [original]; exact room.reserve.table)
    ⟨ok.valid,by rw [ok.typed]; exact ty⟩ (by rw [names,ok.typed]; exact typed)
  let next := updateLocal mid.2 out
  have saved : Defined b.raw.ssa out (nextVar b.raw) b.raw.position mid.1.id := by
    rw [original,pos] at definition
    exact definition
  obtain ⟨calls,stack⟩ := saved_stacks saved
  have step := initialize_one s b lane mid next ok.helpers ok.helpers name zero write
  have live : Live next.raw mid.1.id := ⟨ok.valid,by
    change «Func::value_type» mid.2.raw.f mid.1.id ≠ invalid
    rw [ok.typed]
    exact ty⟩
  refine ⟨next,⟨?_,ok.helpers,step,fresh,pos,names,ok.prior,ok.slots,mid.1.id,live,ty,saved⟩⟩
  have w := ok.remains.writable
  obtain ⟨ready,_,inside,insts,vals,args,results⟩ := ok.remains
  refine ⟨⟨ready,⟨w.position,w.openBlock,w.fits⟩,inside,insts,vals,args,results⟩,
    ?_,reserved_next room.reserve saved,?_,?_⟩
  · change mid.2.raw.var_types.size + n + 1 < _
    rw [names,Temporaries.declared,Array.size_push]
    omega
  · change out.call_kind.size = 0
    rw [calls,room.idle]
  · change out.results.size < 2^64
    rw [stack]
    exact room.stack

def takeLanes : Nat → Words → _root_.List UInt64 × Words
  | 0,w => ([],w)
  | n+1,w =>
    let head := «Words::next» w
    let tail := takeLanes n head.2
    (head.1 :: tail.1,tail.2)

theorem lane_count (n : Nat) (w : Words) : (takeLanes n w).1.length = n := by
  induction n generalizing w with
  | zero => rfl
  | succ n ih => simp only [takeLanes,_root_.List.length_cons,ih]

def addRegister (body : Body) (reg : UInt32) :=
  {body with registers := body.registers.push reg, values := body.values.push invalid, params := body.params.push invalid}

def finishRegisters (body : Body) (count : UInt64) :=
  {body with refresh_all := !body.optimize && decide (count ≤ refreshLimit)}

inductive RegisterRun (s : Seeds) : Body → SessionBuilder → _root_.List UInt64 → Body → SessionBuilder → Prop where
  | empty {body b} (ready : RegisterRoom b 0) : RegisterRun s body b [] body b
  | step {body b lane rest mid final last} (head : RegisterStep s b mid lane rest.length)
      (tail : RegisterRun s (addRegister body (nextVar b.raw)) mid rest final last) :
      RegisterRun s body b (lane :: rest) final last

abbrev InitLoop := UInt64 → UInt64 → UInt64 → UInt64 → SessionBuilder → Body → Words →
  (UInt64 × UInt64) × Body × SessionBuilder × Words

def declaring (base : InitLoop) (s : Seeds) : Nat → InitLoop
  | 0 => base
  | n+1 => openRegisters1 (declaring base s n) (initializedAt s (n+1))

def declareAt (base : InitLoop) (s : Seeds) (k : Nat) := openRegisters (declaring base s k)

theorem register_loop (base : InitLoop) (s : Seeds) (n : Nat) (i stop : UInt64)
    (span : i.toNat + n = stop.toNat) (lanes : UInt64) (b : SessionBuilder) (body : Body)
    (w : Words) (room : RegisterRoom b n) :
    let rows := takeLanes n w
    ∃ final last, RegisterRun s body b rows.1 final last ∧
      Stable (fun k => declaring base s k stop i stop lanes b body w)
        (fun k => «$block_Body::declare_registers_1$fuel» k stop i stop lanes b body w)
        ((stop,lanes),finishRegisters final stop,last,rows.2) := by
  induction n generalizing i b body w with
  | zero =>
    refine ⟨body,b,.empty room,4,?_⟩
    intro k hk
    obtain ⟨m,rfl⟩ : ∃ m, k = m+4 := ⟨k-4,by omega⟩
    have done : ¬i < stop := by rw [UInt64.lt_iff_toNat_lt]; omega
    dsimp only
    rw [declaring]
    cases opt : body.optimize <;>
      simp only [openRegisters1,«$block_Body::declare_registers_1$fuel»,
        «$block_Body::declare_registers_3$fuel»,«$block_Body::declare_registers_5$fuel»,
        «$block_Body::declare_registers_6$fuel»,«$block_Body::declare_registers_7$fuel»,
        decide_eq_false done,Bool.false_eq_true,ite_false,
        opt,Bool.not_true,Bool.not_false,ite_true,takeLanes,
        finishRegisters,Bool.true_and,Bool.false_and] <;>
      exact ⟨rfl,rfl⟩
  | succ n ih =>
    have more : i < stop := by rw [UInt64.lt_iff_toNat_lt]; omega
    have inc : (i+1).toNat = i.toNat + 1 := by
      rw [UInt64.toNat_add,UInt64.toNat_one,Nat.mod_eq_of_lt (by have := stop.toNat_lt; omega)]
    let head := «Words::next» w
    obtain ⟨mid,step⟩ := initialize_register s b head.1 n room
    obtain ⟨final,last,tail,q,later⟩ := ih (i+1) (by omega) mid
      (addRegister body (nextVar b.raw)) head.2 step.ready
    have first : RegisterStep s b mid head.1 (takeLanes n head.2).1.length := by
      rw [lane_count]; exact step
    obtain ⟨r,run⟩ := step.run
    refine ⟨final,last,.step first tail,q+r+3,?_⟩
    intro k hk
    obtain ⟨m,rfl⟩ : ∃ m, k = m+3 := ⟨k-3,by omega⟩
    unfold head at run
    dsimp only
    rw [declaring]
    simp only [openRegisters1,«$block_Body::declare_registers_1$fuel»,
      «$block_Body::declare_registers_2$fuel»,«$block_Body::declare_registers_4$fuel»,
      decide_eq_true more,ite_true,(run (m+3) (by omega)).1,(run (m+1) (by omega)).2,
      Option.bind_eq_bind,Option.bind_some]
    have next := (later (m+2) (by omega)).1
    have fuel := (later m (by omega)).2
    simp only [head,addRegister] at next fuel
    simp only [next,fuel,takeLanes,commit_helpers b mid step.helpers]
    exact ⟨rfl,trivial⟩

def decodedRegisters (w : Words) :=
  let count := «Words::next» w
  takeLanes count.1.toNat count.2

theorem declare_exact (base : InitLoop) (s : Seeds) (b : SessionBuilder) (body : Body) (w : Words)
    (room : RegisterRoom b («Words::next» w).1.toNat) :
    let rows := decodedRegisters w
    ∃ final last, RegisterRun s body b rows.1 final last ∧
      Stable (fun k => declareAt base s k body b w)
        (fun k => «Body::declare_registers$fuel» k body b w)
        (((«Words::next» w).1,(«Words::next» w).2.at),finishRegisters final («Words::next» w).1,last,rows.2) := by
  let header := «Words::next» w
  obtain ⟨final,last,run,q,done⟩ := register_loop base s header.1.toNat 0 header.1
    (by rw [UInt64.toNat_zero,Nat.zero_add]) header.2.at b body header.2 room
  refine ⟨final,last,run,q+2,?_⟩
  intro k hk
  obtain ⟨m,rfl⟩ : ∃ m, k = m+2 := ⟨k-2,by omega⟩
  have openRun := (done (m+2) (by omega)).1
  have fuel := (done m (by omega)).2
  simp only [header] at openRun fuel
  simp only [declareAt,openRegisters,«Body::declare_registers$fuel»,
    «$block_Body::declare_registers_0$fuel»,openRun,fuel,decodedRegisters]
  exact ⟨rfl,trivial⟩

theorem next_lane (args : U) (i : Nat) (x : UInt64) (fits : i < 2^64) (read : args[i]? = some x) :
    «Words::next» ⟨args,i.toUInt64⟩ = (x,⟨args,(i+1).toUInt64⟩) := by
  have here : i.toUInt64.toNat = i := Nat.mod_eq_of_lt fits
  simp only [«Words::next»,«$block_Words::next_0»,«Words::arg»,«$block_Words::arg_0»,here,read]
  have step : i.toUInt64 + 1 = (i+1).toUInt64 := by
    rw [← UInt64.toNat_inj,UInt64.toNat_add,here,UInt64.toNat_one]
    rfl
  rw [step]
  rfl

theorem lane_slice (args : U) (i : Nat) (lanes : _root_.List UInt64)
    (fits : i+lanes.length < 2^64)
    (read : ∀ j, j < lanes.length → args[i+j]? = lanes[j]?) :
    takeLanes lanes.length ⟨args,i.toUInt64⟩ = (lanes,⟨args,(i+lanes.length).toUInt64⟩) := by
  induction lanes generalizing i with
  | nil => rfl
  | cons x xs ih =>
    have value : args[i]? = some x := read 0 (by simp)
    have next := next_lane args i x (by omega) value
    have tail := ih (i+1) (by simp only [_root_.List.length_cons] at fits; omega)
      (fun j h => by rw [show i+1+j = i+(j+1) by omega,read _ (by simp; exact h)]; rfl)
    simp only [_root_.List.length_cons,takeLanes,next,tail,show i+1+xs.length = i+(xs.length+1) by omega]

def registerPacket (before lanes after : U) : Words :=
  ⟨before ++ #[lanes.size.toUInt64] ++ lanes ++ after,before.size.toUInt64⟩

theorem register_lane (before lanes after : U) (fits : before.size+1+lanes.size < 2^64)
    (i : UInt64) :
    let w := registerPacket before lanes after
    let cursor : Words := ⟨w.args,(before.size+1+lanes.size).toUInt64⟩
    (if i < lanes.size.toUInt64 then «Words::arg» cursor ((before.size+1).toUInt64 + i)
      else 0) = (lanes[i.toNat]?).getD 0 := by
  intro w cursor
  have count : lanes.size.toUInt64.toNat = lanes.size := Nat.mod_eq_of_lt (by omega)
  simp only [UInt64.lt_iff_toNat_lt,count]
  split
  · rename_i bound
    have offset : ((before.size+1).toUInt64 + i).toNat = before.size+1+i.toNat := by
      rw [UInt64.toNat_add,show (before.size+1).toUInt64.toNat = before.size+1 from
        Nat.mod_eq_of_lt (by omega),Nat.mod_eq_of_lt (by omega)]
    have cell : w.args[before.size+1+i.toNat]? = lanes[i.toNat]? := by
      simp only [w,registerPacket]
      rw [Array.getElem?_append_left (by simp; omega),
        Array.getElem?_append_right (by simp)]
      simp
    simp only [«Words::arg»,«$block_Words::arg_0»,cursor,offset,cell]
    cases lanes[i.toNat]? <;> rfl
  · rename_i bound
    rw [Array.getElem?_eq_none (by omega)]
    rfl

theorem register_header (before lanes after : U) (fits : before.size+1+lanes.size < 2^64) :
    let w := registerPacket before lanes after
    «Words::next» w = (lanes.size.toUInt64,⟨w.args,(before.size+1).toUInt64⟩) ∧
    decodedRegisters w = (lanes.toList,⟨w.args,(before.size+1+lanes.size).toUInt64⟩) := by
  intro w
  have count : lanes.size.toUInt64.toNat = lanes.size := Nat.mod_eq_of_lt (by omega)
  have one : w.args[before.size]? = some lanes.size.toUInt64 := by
    simp only [w,registerPacket,Array.append_assoc,Array.getElem?_append_right (Nat.le_refl _),Nat.sub_self]
    rw [Array.getElem?_append_left (by simp)]
    rfl
  have header := next_lane w.args before.size _ (by omega) one
  change «Words::next» w = _ at header
  refine ⟨header,?_⟩
  unfold decodedRegisters
  rw [header]
  simp only [count]
  have rows : ∀ j, j < lanes.toList.length →
      w.args[before.size+1+j]? = lanes.toList[j]? := by
    intro j bound
    simp only [w,registerPacket,Array.length_toList,Array.getElem?_toList] at bound ⊢
    rw [Array.getElem?_append_left (by simp; omega),
      Array.getElem?_append_right (by simp)]
    simp
  have taken := lane_slice w.args (before.size+1) lanes.toList (by simpa using fits) rows
  simpa only [Array.length_toList] using taken

structure RegisterCell (body : Body) (b : SessionBuilder) (i : Nat) (lane : UInt64)
    (reg v : UInt32) : Prop where
  register : body.registers[i]? = some reg
  param : body.params[i]? = some invalid
  cached : body.values[i]? = some invalid
  typed : b.raw.var_types[(w reg).toNat]? = some (lane_type lane).code
  read : valueAt b.raw.ssa (key reg b.raw.position) = v
  live : v ≠ invalid

def AlignedCaches (body : Body) :=
  body.values.size = body.registers.size ∧ body.params.size = body.registers.size

theorem first_cell {s : Seeds} {body : Body} {b next : SessionBuilder}
    {lane : UInt64} {n : Nat} (step : RegisterStep s b next lane n) (aligned : AlignedCaches body) :
    ∃ v, RegisterCell (addRegister body (nextVar b.raw)) next body.registers.size lane (nextVar b.raw) v := by
  obtain ⟨v,live,_,saved⟩ := step.bound
  refine ⟨v,?_,?_,?_,?_,?_,live.valid.1⟩
  · simp only [addRegister,Array.getElem?_push_size]
  · simp only [addRegister,← aligned.2,Array.getElem?_push_size]
  · simp only [addRegister,← aligned.1,Array.getElem?_push_size]
  · simp only [step.names,widen,step.fresh,Array.getElem?_push_size]
  · rw [step.pos]
    exact saved.read

theorem next_cell {s : Seeds} {body : Body} {b next : SessionBuilder}
    {lane : UInt64} {n : Nat} (step : RegisterStep s b next lane n)
    {i : Nat} {prior : UInt64} {reg v : UInt32} (cell : RegisterCell body b i prior reg v) :
    RegisterCell (addRegister body (nextVar b.raw)) next i prior reg v := by
  have fresh := step.fresh
  have range := (Array.getElem?_eq_some_iff.mp cell.typed).choose
  have distinct : reg ≠ nextVar b.raw := by
    intro same
    rw [same,widen,fresh] at range
    omega
  obtain ⟨x,_,_,stored⟩ := step.bound
  refine ⟨?_,?_,?_,?_,?_,cell.live⟩
  · simp only [addRegister,Array.getElem?_push,Nat.ne_of_lt (Array.getElem?_eq_some_iff.mp cell.register).choose,
      ite_false,cell.register]
  · simp only [addRegister,Array.getElem?_push,Nat.ne_of_lt (Array.getElem?_eq_some_iff.mp cell.param).choose,
      ite_false,cell.param]
  · simp only [addRegister,Array.getElem?_push,Nat.ne_of_lt (Array.getElem?_eq_some_iff.mp cell.cached).choose,
      ite_false,cell.cached]
  · simp only [step.names,Array.getElem?_push,Nat.ne_of_lt range,ite_false,cell.typed]
  · rw [step.pos]
    exact (stored.keeps reg b.raw.position (.inl distinct) (by rw [cell.read]; exact cell.live)).trans cell.read

theorem keep_cell {s : Seeds} {body final : Body} {b last : SessionBuilder} {rows : _root_.List UInt64}
    (run : RegisterRun s body b rows final last)
    {i : Nat} {lane : UInt64} {reg v : UInt32} (cell : RegisterCell body b i lane reg v) :
    RegisterCell final last i lane reg v := by
  induction run with
  | empty => exact cell
  | step head _ ih => exact ih (next_cell head cell)

theorem indexed_register {s : Seeds} {body final : Body} {b last : SessionBuilder} {rows : _root_.List UInt64}
    (run : RegisterRun s body b rows final last) (aligned : AlignedCaches body)
    (i : Nat) (lane : UInt64) (read : rows[i]? = some lane) :
    ∃ reg v, reg.toNat = b.raw.var_types.size+i ∧
      RegisterCell final last (body.registers.size+i) lane reg v := by
  induction run generalizing i with
  | empty => simp at read
  | @step body b tag rest mid final last head tail ih =>
    cases i with
    | zero =>
      have same : tag = lane := Option.some.inj read
      subst lane
      obtain ⟨v,cell⟩ := first_cell head aligned
      exact ⟨_,v,head.fresh,keep_cell tail cell⟩
    | succ i =>
      have shape : AlignedCaches (addRegister body (nextVar b.raw)) := by
        simp only [AlignedCaches,addRegister,Array.size_push,aligned.1,aligned.2,and_self]
      obtain ⟨reg,v,fresh,cell⟩ := ih shape i read
      rw [head.names,Array.size_push] at fresh
      simp only [addRegister,Array.size_push] at cell
      rw [show body.registers.size+1+i = body.registers.size+(i+1) by omega] at cell
      exact ⟨reg,v,by omega,cell⟩

theorem register_shape {s : Seeds} {body final : Body} {b last : SessionBuilder}
    {rows : _root_.List UInt64} (run : RegisterRun s body b rows final last) :
    RegisterRoom last 0 ∧ final.registers.size = body.registers.size + rows.length ∧
    final.params.size = body.params.size + rows.length ∧
    final.values.size = body.values.size + rows.length ∧
    final.fhomes = body.fhomes ∧ final.placed = body.placed ∧ final.optimize = body.optimize ∧
    last.raw.position = b.raw.position ∧ last.raw.var_types.size = b.raw.var_types.size + rows.length := by
  induction run with
  | empty ready => exact ⟨ready,rfl,rfl,rfl,rfl,rfl,rfl,rfl,rfl⟩
  | step head _ ih =>
    simp only [addRegister,Array.size_push,head.names,head.pos,_root_.List.length_cons] at ih ⊢
    obtain ⟨ready,regs,params,vals,homes,places,mode,pos,names⟩ := ih
    exact ⟨ready,by omega,by omega,by omega,homes,places,mode,pos,by omega⟩

def currentValue (body : Body) (b : SessionBuilder) (i : UInt64) : Value :=
  let reg := var_at body.registers i
  ⟨valueAt b.raw.ssa (key reg.id b.raw.position)⟩

structure RegisterLayout (body : Body) (b : SessionBuilder) (lanes : U) : Prop where
  space : Space b
  available : RoomFor b followingRows
  range : ∃ bits, bits < 61 ∧ b.raw.ssa.keys.size = 2^bits
  spare : 3 ≤ b.raw.ssa.keys.count vacant
  count : body.registers.size = lanes.size
  cache : body.values.size = lanes.size
  width : lanes.size < 2^64
  typed : ∀ (i : UInt64) (lane : UInt64), lanes[i.toNat]? = some lane →
    b.raw.var_types[(w (var_at body.registers i).id).toNat]? = some (lane_type lane).code
  live : ∀ i : UInt64, i.toNat < lanes.size →
    LocalName b.raw (var_at body.registers i).id (currentValue body b i).id

structure EmptyRegisters (body : Body) : Prop where
  aligned : AlignedCaches body
  empty : body.registers.size = 0

structure InitializedRegisters (body : Body) (b : SessionBuilder) (lanes : U)
    (final : Body) (last : SessionBuilder) : Prop where
  layout : RegisterLayout final last lanes
  controls : final.fhomes = body.fhomes ∧ final.placed = body.placed ∧
    final.optimize = body.optimize ∧ final.refresh_all = (!body.optimize && decide (lanes.size.toUInt64 ≤ refreshLimit))
  cells : ∀ (i : UInt64) (lane : UInt64), lanes[i.toNat]? = some lane →
    (var_at final.registers i).id.toNat = b.raw.var_types.size + i.toNat ∧
    RegisterCell final last i.toNat lane (var_at final.registers i).id (currentValue final last i).id

theorem actual_index (body : Body) (i : UInt64) (reg : UInt32)
    (hit : body.registers[i.toNat]? = some reg) : (var_at body.registers i).id = reg := by
  change at32 body.registers i = reg
  rw [(Transfer.access _ #[] i).1,hit]
  rfl

theorem declared_cells {s : Seeds} {body final : Body} {b last : SessionBuilder} {lanes : U}
    (run : RegisterRun s body b lanes.toList final last) (start : EmptyRegisters body)
    (i : UInt64) (lane : UInt64) (read : lanes[i.toNat]? = some lane) :
    (var_at final.registers i).id.toNat = b.raw.var_types.size+i.toNat ∧
    RegisterCell final last i.toNat lane (var_at final.registers i).id (currentValue final last i).id := by
  obtain ⟨reg,v,fresh,cell⟩ := indexed_register run start.aligned i.toNat lane
    (by simpa only [Array.getElem?_toList] using read)
  rw [start.empty,Nat.zero_add] at cell
  have actual := actual_index final i reg cell.register
  have value : (currentValue final last i).id = v := by
    simp only [currentValue,actual,cell.read]
  rw [actual,value]
  exact ⟨fresh,cell⟩

theorem lane_valid (lane : UInt64) : (lane_type lane).code ≠ invalid := by
  by_cases f : lane = floatLane
  · subst lane; decide
  by_cases d : lane = doubleLane
  · subst lane; decide
  by_cases w : lane = wideLane
  · subst lane; decide
  unfold floatLane at f
  unfold doubleLane at d
  unfold wideLane at w
  simp only [lane_type,«$block_lane_type_0»,«$block_lane_type_2»,«$block_lane_type_5»,
    beq_eq_false_iff_ne.mpr f,beq_eq_false_iff_ne.mpr d,beq_eq_false_iff_ne.mpr w,
    Bool.false_eq_true,ite_false]
  change ty_i64.code ≠ invalid
  decide

theorem initial_layout {s : Seeds} {body final : Body} {b last : SessionBuilder} {lanes : U}
    (run : RegisterRun s body b lanes.toList final last) (start : EmptyRegisters body)
    (fits : lanes.size < 2^64) :
    InitializedRegisters body b lanes (finishRegisters final lanes.size.toUInt64) last := by
  obtain ⟨room,count,_,cache,homes,places,opt,_,_⟩ := register_shape run
  rw [Array.length_toList,start.empty,Nat.zero_add] at count
  rw [Array.length_toList,start.aligned.1,start.empty,Nat.zero_add] at cache
  obtain ⟨slots,range⟩ := reservation _ _ room.reserve
  have space : Space last := ⟨room.idle,room.stack,slots,room.names⟩
  have spare := room.reserve.vacantSlots
  unfold spareReserve at spare
  exact ⟨⟨space,room.rows,range,by omega,count,cache,fits,
    fun i lane read => (declared_cells run start i lane read).2.typed,
    fun i inside => by
      have read := Array.getElem?_eq_getElem inside
      have cell := (declared_cells run start i _ read).2
      exact ⟨room.rows.ready,room.rows.writable,room.idle,room.stack,⟨_,cell.typed,lane_valid _⟩,
        cell.read,cell.live⟩⟩,
    ⟨homes,places,opt,by simp only [finishRegisters,opt]⟩,
    fun i lane read => by
      obtain ⟨fresh,cell⟩ := declared_cells run start i lane read
      exact ⟨fresh,cell.register,cell.param,cell.cached,cell.typed,cell.read,cell.live⟩⟩

theorem register_stream (base : InitLoop) (s : Seeds) (b : SessionBuilder) (body : Body)
    (before lanes after : U) (start : EmptyRegisters body)
    (fits : before.size+1+lanes.size < 2^64) (room : RegisterRoom b lanes.size) :
    let w := registerPacket before lanes after
    ∃ final last, InitializedRegisters body b lanes final last ∧
      Stable (fun k => declareAt base s k body b w)
        (fun k => «Body::declare_registers$fuel» k body b w)
        ((lanes.size.toUInt64,(before.size+1).toUInt64),final,last,⟨w.args,(before.size+1+lanes.size).toUInt64⟩) := by
  intro w
  obtain ⟨head,rows⟩ := register_header before lanes after fits
  have count : lanes.size.toUInt64.toNat = lanes.size := Nat.mod_eq_of_lt (by omega)
  have cap : RegisterRoom b («Words::next» w).1.toNat := by
    unfold w; rw [head]; exact count.symm ▸ room
  have result := declare_exact base s b body w cap
  unfold w at result
  rw [rows,head] at result
  obtain ⟨final,last,run,done⟩ := result
  dsimp only at done
  exact ⟨_,last,initial_layout run start (by omega),done⟩

structure RegisterSite (a : Request) (lanes : U) (j k : UInt64) : Prop where
  setup : RegisterLayout a.body a.builder lanes
  target : lanes[(instructionDest a).toNat]? = some wordLane
  left : j.toNat < lanes.size
  right : k.toNat < lanes.size
  paired : a.body.tag_records.size % 2 = 0
  tags : a.body.tag_records.size + 2 * visitCount a.body #[j,k] < 2^64
  fields : FitsLookup a.body
  permitted : permitted a.body (instructionDest a)

def namedValue (a : Request) := currentValue a.body a.builder

theorem registered_inputs (a : Request) (lanes : U) (j k : UInt64) (site : RegisterSite a lanes j k) :
    LiveInputs a (namedValue a) j k := by
  have ready := site.setup
  refine ⟨site.paired,site.tags,by rw [ready.count]; exact ready.width,?_,?_⟩
  · intro i which
    rw [ready.cache,ready.count]
    rcases which with rfl | rfl
    · exact ⟨site.left,site.left⟩
    · exact ⟨site.right,site.right⟩
  · intro i inside
    apply ready.live
    unfold visitCount at inside
    unfold sourceIndex
    by_cases refresh : a.body.refresh_all = true
    · rw [ite_eq_left refresh,ready.count] at inside
      rw [ite_eq_left refresh]
      exact inside
    · rw [ite_eq_right refresh] at inside ⊢
      change i.toNat < 2 at inside
      have indices : i = 0 ∨ i = 1 := by
        rw [← UInt64.toNat_inj,← UInt64.toNat_inj,UInt64.toNat_zero,UInt64.toNat_one]
        omega
      rcases indices with rfl | rfl
      · exact site.left
      · exact site.right

theorem registered_destination (a : Request) (lanes : U) (j k : UInt64)
    (site : RegisterSite a lanes j k) : instructionDest a ≠ absentOffset ∧ PlacementReady a := by
  have ready := site.setup
  have inside := (Array.getElem?_eq_some_iff.mp site.target).choose
  refine ⟨?_,site.fields,site.permitted,by rw [ready.cache]; exact inside,
    ready.range,ready.spare,ready.typed _ _ site.target⟩
  intro missing
  rw [missing] at inside
  change 18446744073709551615 < lanes.size at inside
  have := ready.width
  omega

theorem registered_capacity (body : Body) (b : SessionBuilder) (lanes : U)
    (ready : RegisterLayout body b lanes) (env : UInt32 → UInt64) :
    Available (state b env) followingRows := by
  obtain ⟨r,w,i,f,v,a,t⟩ := ready.available
  exact ⟨r,w,i,f,v,a,t⟩

theorem registered_word (t : Transport) (i : Index) (p : Place) (a : Request)
    (pub : Publication) (lanes : U) (j k : UInt64)
    (wrapping : Bool) (op : WordOp) (symbols : Unshadowed p.ops wrapping op)
    (ok : RowInputs i p a (spelling p.ops wrapping op) j k)
    (pos : Positioned i p (spelling p.ops wrapping op))
    (room : p.words.size + 10 < 2^64)
    (site : RegisterSite a lanes j k) (env : UInt32 → UInt64) (l r : UInt64)
    (lhs : SSAWord (state a.builder env) (actualValue a (namedValue a) j).id l)
    (rhs : SSAWord (state a.builder env) (actualValue a (namedValue a) k).id r) :
    ∃ v b out, PublishedInstruction t i p a pub (namedValue a) (spelling p.ops wrapping op) j k
      binaryPlan.toUInt64 (request op) v b out ∧
      observeWord env (unpack (cachedOutput a (namedValue a) j k v b out)) = WordOp.value l r op := by
  obtain ⟨dest,ready⟩ := registered_destination a lanes j k site
  have capacity := registered_capacity _ _ _ site.setup env
  exact published_word t i p a pub (namedValue a) j k wrapping op symbols ok pos dest room
    (registered_inputs a lanes j k site) ready env l r site.setup.space
    (available_less capacity (by decide)) lhs rhs

theorem registered_guard (t : Transport) (i : Index) (p : Place) (a : Request)
    (pub : Publication) (lanes : U) (j k : UInt64)
    (op : GuardOp) (symbols : GuardSymbol p.ops op)
    (ok : RowInputs i p a (guardKey p.ops op) j k)
    (pos : Positioned i p (guardKey p.ops op))
    (room : p.words.size + 10 < 2^64)
    (site : RegisterSite a lanes j k) (env : UInt32 → UInt64) (l r : UInt64)
    (lhs : SSAWord (state a.builder env) (actualValue a (namedValue a) j).id l)
    (rhs : SSAWord (state a.builder env) (actualValue a (namedValue a) k).id r) :
    ∃ last cmp ext out,
      PublishedInstruction t i p a pub (namedValue a) (guardKey p.ops op) j k comparePlan.toUInt64 op.tag
        (combine last ext).1 (combine last ext).2 out ∧
      Generated last.raw (compareData last.raw op.code (actualValue a (namedValue a) j).id)
        #[(actualValue a (namedValue a) j).id,(actualValue a (namedValue a) k).id]
        (truthy («Builder::ty_of» last.raw (actualValue a (namedValue a) j).id)) cmp ∧
      Generated cmp.2 (row convertCat extendUnsigned scalar64) #[cmp.1] scalar64 ext ∧
      readComparison env cmp (cachedOutput a (namedValue a) j k (combine last ext).1 (combine last ext).2 out) =
        some (asWord (GuardOp.test l r op)) := by
  obtain ⟨dest,ready⟩ := registered_destination a lanes j k site
  have capacity := registered_capacity _ _ _ site.setup env
  exact published_guard t i p a pub (namedValue a) j k op symbols ok pos dest room
    (registered_inputs a lanes j k site) ready env l r site.setup.space
    capacity lhs rhs


end Resumption.Vesper.Scalar
