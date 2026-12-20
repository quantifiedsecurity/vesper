namespace Resumption.Vesper.Transfer
open ResumeEquations

-- Cat::Binary and the three branch classes are numeric in the emitted CFG.
abbrev binaryCat : UInt32 := 4
abbrev brifCat : UInt32 := 36
abbrev tableCat : UInt32 := 37
abbrev resultKind : UInt32 := 0
abbrev lastBinary : UInt32 := 38

structure Straight (d : InstData) : Prop where
  jump : d.cat ≠ jumpCat
  conditional : d.cat ≠ brifCat
  table : d.cat ≠ tableCat
  fall : is_terminator d.cat = false

def newResult (f : Func) (i ty : UInt32) :=
  { f with vals := f.vals.push ⟨resultKind,i,0,ty⟩, results := f.results.push (answerId f) }

def singleResult (f : Func) (i ty : UInt32) :=
  («Func::put_inst» (newResult f i ty) i
    { «Func::inst» f i with r0 := n32 f.results.size.toUInt64, rn := 1 }).2

theorem one_result (f : Func) (i ty : UInt32) (seed : Results) (k : Nat) :
    openR (openR1 (openR1 seed)) f i #[ty] = ((),singleResult f i ty) ∧
    «Func::make_results$fuel» (k+7) f i #[ty] = some ((),singleResult f i ty) := by
  exact ⟨rfl,rfl⟩

theorem direct_result (f : Func) (i ty : UInt32) :
    «Func::make_result» f i ty = ((),singleResult f i ty) := rfl

theorem result_agreement (f : Func) (i ty : UInt32) (seed : Results) (k : Nat) :
    openR (openR1 (openR1 seed)) f i #[ty] = «Func::make_result» f i ty ∧
    «Func::make_results$fuel» (k+7) f i #[ty] = some («Func::make_result» f i ty) := by
  rw [direct_result]
  exact one_result f i ty seed k

def builtOne (b : Builder) (d : InstData) (ty : UInt32) :=
  let (i,f) := «Func::make_inst» b.f d
  let placed := («Func::append_inst» (singleResult f i ty) i b.position).2
  let final := if b.srcloc != invalid then («Func::set_srcloc» placed i b.srcloc).2 else placed
  (i,{ b with f := final, last := i })

def buildOne (s : BuildSeeds) (k : Nat) := actualBuild { s with results := openR1 s.results } k

theorem straight_run (b next : Builder) (d : InstData) (straight : Straight d) (ty : UInt32)
    (s : BuildSeeds) (k : Nat)
    (enter : openH (openF (updateAt s.status k)) b = (true,next)) :
    buildOne s k b d #[ty] = builtOne next d ty := by
  have empty := (one_result («Func::make_inst» next.f d).2 («Func::make_inst» next.f d).1 ty s.results k).1
  have jump := beq_eq_false_iff_ne.mpr straight.jump
  have cond := beq_eq_false_iff_ne.mpr straight.conditional
  have table := beq_eq_false_iff_ne.mpr straight.table
  unfold jumpCat at jump
  unfold brifCat at cond
  unfold tableCat at table
  cases loc : next.srcloc != invalid <;>
    simp only [invalid,«$block_invalid_0»,Id.run,pure] at loc <;>
    simp (config := { implicitDefEqProofs := false }) only [buildOne,actualBuild,openB,enter,Bool.not_true,make_inst_frame,empty,loc,jump,cond,table,straight.fall]
  all_goals
    simp only [builtOne,invalid,«$block_invalid_0»,Id.run,pure,loc]
    rfl

theorem straight_report (b next : Builder) (d : InstData) (straight : Straight d) (ty : UInt32)
    (s : BuildSeeds) (k : Nat)
    (enter : «Builder::ensure_inserted_block$fuel» (k+12) b = some (true,next)) :
    «Builder::build$fuel» (k+14) b d #[ty] = some (builtOne next d ty) := by
  have result := (one_result («Func::make_inst» next.f d).2 («Func::make_inst» next.f d).1 ty s.results (k+3)).2
  have jump := beq_eq_false_iff_ne.mpr straight.jump
  have cond := beq_eq_false_iff_ne.mpr straight.conditional
  have table := beq_eq_false_iff_ne.mpr straight.table
  unfold jumpCat at jump
  unfold brifCat at cond
  unfold tableCat at table
  cases loc : next.srcloc != invalid <;>
    simp only [invalid,«$block_invalid_0»,Id.run,pure] at loc <;>
    simp (config := { implicitDefEqProofs := false }) only [«Builder::build$fuel»,«$block_Builder::build_0$fuel»,«$block_Builder::build_2$fuel»,
      «$block_Builder::build_3$fuel»,«$block_Builder::build_5$fuel»,«$block_Builder::build_6$fuel»,
      «$block_Builder::build_7$fuel»,«$block_Builder::build_9$fuel»,«$block_Builder::build_12$fuel»,
      «$block_Builder::build_18$fuel»,«$block_Builder::build_19$fuel»,«$block_Builder::build_13$fuel»,
      «$block_Builder::build_10$fuel»,«$block_Builder::build_35$fuel»,«$block_Builder::build_36$fuel»,
      enter,Bool.not_true,make_inst_frame,result,loc,jump,cond,table,straight.fall,Option.bind_eq_bind,Option.bind_some]
  all_goals
    simp only [builtOne,invalid,«$block_invalid_0»,Id.run,pure,loc]
    rfl

theorem straight_build (b : Builder) (ok : Writable b) (d : InstData) (straight : Straight d)
    (ty : UInt32) (s : BuildSeeds) :
    Stable (fun k => buildOne s k b d #[ty]) (fun k => «Builder::build$fuel» k b d #[ty])
      (builtOne (ensure b) d ty) := by
  obtain ⟨q,run⟩ := ensure_layout b ok s.status
  refine ⟨q+14,?_⟩
  intro k h
  obtain ⟨m,rfl⟩ : ∃ m, k = m+14 := ⟨k-14,by omega⟩
  exact ⟨straight_run _ _ _ straight ty s _ (run (m+14) (by omega)).1,
    straight_report _ _ _ straight ty s _ (run (m+12) (by omega)).2⟩

structure ArithmeticSeeds where
  checks : Checks
  operands : Args
  build : BuildSeeds

def oneAt (s : ArithmeticSeeds) (k : Nat) :=
  openO (openX (checksAt s.checks k)) (openA (args s.operands k)) (buildOne s.build k)
    (openH (openF (updateAt s.build.status k)))

theorem packed_frame (f : Func) (vals : I) :
    { f with args := (packed f vals).2.args } = (packed f vals).2 := rfl

def withArgs (b : Builder) (vals : I) := { b with f := (packed b.f vals).2 }

def operandRow (b : Builder) (d : InstData) (vals : I) :=
  { d with a0 := (packed b.f vals).1, an := n32 vals.size.toUInt64 }

def builtArgs (b : Builder) (d : InstData) (vals : I) (ty : UInt32) :=
  builtOne (ensure (withArgs b vals)) (operandRow b d vals) ty

def oneAnswer (out : UInt32 × Builder) :=
  (if out.1 == invalid then invalid else «Func::result» out.2.f out.1 0,out.2)

theorem single_run (b next : Builder) (ready : Ready b) (d : InstData) (straight : Straight d)
    (ty : UInt32) (vals : I) (s : ArithmeticSeeds) (k : Nat)
    (check : openX (checksAt s.checks k) b vals = (true,b))
    (pack : openA (args s.operands k) b.f vals = packed b.f vals)
    (enter : openH (openF (updateAt s.build.status k)) (withArgs b vals) = (true,next)) :
    oneAt s k b d vals ty = oneAnswer (builtOne next (operandRow b d vals) ty) := by
  unfold withArgs at enter
  cases loc : next.srcloc != invalid <;>
    simp only [invalid,«$block_invalid_0»,Id.run,pure] at loc <;>
    simp (config := { implicitDefEqProofs := false }) only [oneAt,openO,no_error _ ready,check,pack,packed_frame,straight.fall,
      enter,Bool.not_true,make_inst_frame,direct_result,loc,Bool.false_eq_true,ite_false,ite_true,
      oneAnswer,builtOne,operandRow,invalid,«$block_invalid_0»,Id.run,pure] <;>
    split <;> rfl

theorem single_report (b next : Builder) (ready : Ready b) (d : InstData) (straight : Straight d)
    (ty : UInt32) (vals : I) (k : Nat)
    (check : «Builder::valid_all$fuel» (k+11) b vals = some (true,b))
    (pack : «Func::push_args$fuel» (k+8) b.f vals = some (packed b.f vals))
    (enter : «Builder::ensure_inserted_block$fuel» (k+7) (withArgs b vals) = some (true,next)) :
    «Builder::one$fuel» (k+14) b d vals ty = some (oneAnswer (builtOne next (operandRow b d vals) ty)) := by
  unfold withArgs at enter
  cases loc : next.srcloc != invalid <;>
    simp only [invalid,«$block_invalid_0»,Id.run,pure] at loc <;>
    simp (config := { implicitDefEqProofs := false }) only [«Builder::one$fuel»,«$block_Builder::one_0$fuel»,«$block_Builder::one_2$fuel»,
      «$block_Builder::one_3$fuel»,«$block_Builder::one_5$fuel»,«$block_Builder::one_6$fuel»,
      «$block_Builder::one_9$fuel»,«$block_Builder::one_12$fuel»,«$block_Builder::one_13$fuel»,
      «$block_Builder::one_15$fuel»,«$block_Builder::one_16$fuel»,«$block_Builder::one_17$fuel»,
      «$block_Builder::one_10$fuel»,no_error _ ready,check,pack,packed_frame,straight.fall,
      enter,Bool.not_true,make_inst_frame,direct_result,loc,Bool.false_eq_true,ite_false,ite_true,
      Option.bind_eq_bind,Option.bind_some,oneAnswer,builtOne,operandRow,invalid,«$block_invalid_0»,Id.run,pure] <;>
    split <;> rfl

theorem single_exact (b : Builder) (ok : Writable b) (ready : Ready b)
    (small : b.f.vals.size < 2^64) (d : InstData) (straight : Straight d)
    (ty : UInt32) (vals : I) (bounded : vals.size < 2^64)
    (good : ∀ v ∈ vals.toList, InRange v b.f.vals.size) (s : ArithmeticSeeds) :
    Stable (fun k => oneAt s k b d vals ty) (fun k => «Builder::one$fuel» k b d vals ty)
      (oneAnswer (builtArgs b d vals ty)) := by
  obtain ⟨q,check⟩ := all_checked s.checks vals b bounded
  have accepted := arguments_iff b small vals.toList
  have argsOK : checkedArgs b vals.toList = (true,b) :=
    Prod.ext (accepted.1.mpr good) (accepted.2 (accepted.1.mpr good))
  rw [argsOK] at check
  obtain ⟨p,pack⟩ := pack_exact s.operands b.f vals bounded
  have writable : Writable (withArgs b vals) := ⟨ok.position,ok.openBlock,ok.fits⟩
  obtain ⟨r,enter⟩ := ensure_layout _ writable s.build.status
  refine ⟨max p (max q r) + 14,?_⟩
  intro k h
  obtain ⟨m,rfl⟩ : ∃ m, k = m+14 := ⟨k-14,by omega⟩
  exact ⟨single_run _ _ ready _ straight _ _ s _ (check (m+14) (by omega)).1
    (pack (m+14) (by omega)).1 (enter (m+14) (by omega)).1,
    single_report _ _ ready _ straight _ _ m (check (m+11) (by omega)).2
    (pack (m+8) (by omega)).2 (enter (m+7) (by omega)).2⟩

-- Both paths reach the same instruction, result, layout and builder state.
theorem single_build_agreement (b : Builder) (ok : Writable b) (ready : Ready b)
    (small : b.f.vals.size < 2^64) (d : InstData) (straight : Straight d)
    (ty : UInt32) (vals : I) (bounded : vals.size < 2^64)
    (good : ∀ v ∈ vals.toList, InRange v b.f.vals.size) (s : ArithmeticSeeds) :
    ∃ bound, ∀ k ≥ bound,
      oneAt s k b d vals ty =
        oneAnswer (buildOne s.build k (withArgs b vals) (operandRow b d vals) #[ty]) ∧
      «Builder::one$fuel» (m := Option) k b d vals ty =
        Option.map oneAnswer («Builder::build$fuel» k (withArgs b vals) (operandRow b d vals) #[ty]) := by
  obtain ⟨p,direct⟩ := single_exact b ok ready small d straight ty vals bounded good s
  have writable : Writable (withArgs b vals) := ⟨ok.position,ok.openBlock,ok.fits⟩
  have fall : Straight (operandRow b d vals) :=
    ⟨straight.jump,straight.conditional,straight.table,straight.fall⟩
  obtain ⟨q,general⟩ := straight_build _ writable _ fall ty s.build
  refine ⟨max p q,?_⟩
  intro k hk
  obtain ⟨opened,fuel⟩ := general k (by omega)
  dsimp only at opened fuel
  rw [opened,fuel]
  exact direct k (by omega)

def binData (b : Builder) (op x : UInt32) := row binaryCat op («Builder::ty_of» b x)

def binOutput (b : Builder) (op x y : UInt32) :=
  builtArgs b (binData b op x) #[x,y] («Builder::ty_of» b x)

def binaryAt (s : ArithmeticSeeds) (k : Nat) := openN (oneAt s k)

theorem binary_exact (b : Builder) (ok : Writable b) (ready : Ready b)
    (small : b.f.vals.size < 2^64) (op x y : UInt32) (code : op ≠ 0 ∧ ¬op > lastBinary)
    (left : InRange x b.f.vals.size) (right : InRange y b.f.vals.size) (s : ArithmeticSeeds) :
    Stable (fun k => binaryAt s k b op x y)
      (fun k => «Builder::binary$fuel» k b op x y) (oneAnswer (binOutput b op x y)) := by
  have category : (binData b op x).cat = binaryCat := rfl
  have fall : Straight (binData b op x) := by constructor <;> rw [category] <;> decide
  obtain ⟨q,run⟩ := single_exact b ok ready small _ fall («Builder::ty_of» b x)
    #[x,y] (by change 2 < 2^64; decide) (by simp [left,right]) s
  have bound := code.2
  unfold lastBinary at bound
  have valid := accepted_value b x small left
  refine ⟨q+10,?_⟩
  intro k h
  obtain ⟨m,rfl⟩ : ∃ m, k = m+10 := ⟨k-10,by omega⟩
  have args : Resumption.Vesper.pair x y = #[x,y] := rfl
  constructor
  · have term := (run (m+10) (by omega)).1
    simp only [binData,binaryCat] at term
    simp only [args,term,binaryAt,openN,no_error _ ready,beq_eq_false_iff_ne.mpr code.1,
      decide_eq_false bound,valid,Bool.not_true,Bool.false_eq_true,ite_false]
    rfl
  · simp only [«Builder::binary$fuel»,«$block_Builder::binary_0$fuel»,«$block_Builder::binary_2$fuel»,
      «$block_Builder::binary_3$fuel»,«$block_Builder::binary_5$fuel»,«$block_Builder::binary_6$fuel»,
      «$block_Builder::binary_9$fuel»,«$block_Builder::binary_10$fuel»,«$block_Builder::binary_12$fuel»,
      «$block_Builder::binary_13$fuel»,no_error _ ready,beq_eq_false_iff_ne.mpr code.1,
      decide_eq_false bound,valid,Bool.not_true,Bool.false_eq_true,ite_false]
    have done := (run m (by omega)).2
    simp only [binData,binaryCat] at done
    simp only [args,done,Option.bind_eq_bind,Option.bind_some]
    rfl

theorem append_results (f : Func) (i b : UInt32) :
    («Func::append_inst» f i b).2.results = f.results := by
  cases empty : («Func::blk» f b).last == invalid <;>
    simp only [invalid,«$block_invalid_0»,Id.run,pure] at empty <;>
    simp only [«Func::append_inst»,«$block_Func::append_inst_0»,empty] <;> rfl

def freshInst (f : Func) := n32 f.insts.size.toUInt64

def SingleRow (b : Builder) (d : InstData) (f : Func) (i : UInt32) : Prop :=
  let row := «Func::inst» f i
  row.cat = d.cat ∧ row.op = d.op ∧ row.ty = d.ty ∧ row.block = b.position ∧
    row.a0 = d.a0 ∧ row.an = d.an ∧ row.r0 = n32 b.f.results.size.toUInt64 ∧ row.rn = 1 ∧
    row.flags = d.flags ∧ row.imm = d.imm ∧ row.offset = d.offset

structure Allocated (b : Builder) (d : InstData) (ty : UInt32) (out : UInt32 × Builder) : Prop where
  id : out.1 = freshInst b.f
  fresh : out.1.toNat = b.f.insts.size
  present : out.1 ≠ invalid
  marked : out.2.last = out.1
  kept : Kept (newResult b.f out.1 ty) out.2.f
  results : out.2.f.results = b.f.results.push (answerId b.f)
  count : out.2.f.insts.size = b.f.insts.size+1
  last : («Func::blk» out.2.f b.position).last = out.1
  data : SingleRow b d out.2.f out.1

theorem allocated_one (b : Builder) (d : InstData) (ty : UInt32)
    (small : b.f.insts.size < invalid.toNat) (inside : b.position.toNat < b.f.blocks.size) :
    Allocated b d ty (builtOne b d ty) := by
  let i := («Func::make_inst» b.f d).1
  let f := («Func::make_inst» b.f d).2
  have size : f.insts.size = b.f.insts.size+1 := Array.size_push _
  have fresh : i.toNat = b.f.insts.size := narrow _ (Nat.lt_trans small invalid.toNat_lt)
  have present : i ≠ invalid := by intro h; rw [h] at fresh; omega
  have ok : i.toNat < f.insts.size := by omega
  have saved : «Func::inst» f i = d := by
    have rows : f.insts = b.f.insts.push d := rfl
    simp only [«Func::inst»,«$block_Func::inst_0»,widen,fresh,rows,Array.getElem?_push_size]
    rfl
  let g := singleResult f i ty
  have init := put_inst_reads (newResult f i ty) i { «Func::inst» f i with
    r0 := n32 f.results.size.toUInt64, rn := 1 } ok
  have count : g.insts.size = f.insts.size := init.2
  have initial : «Func::inst» g i = { d with r0 := n32 f.results.size.toUInt64, rn := 1 } := by
    have eq : «Func::inst» g i = { «Func::inst» f i with r0 := n32 f.results.size.toUInt64, rn := 1 } :=
      init.1
    rw [saved] at eq
    exact eq
  let mid := («Func::append_inst» g i b.position).2
  have app := append_read g i b.position (by rw [count]; exact ok) inside
  have kept : Kept (newResult b.f i ty) mid :=
    Kept.trans (g := g) ⟨rfl,rfl,rfl,rfl,rfl,fun _ => rfl⟩ app.1
  have rows : mid.insts.size = b.f.insts.size+1 := app.2.2.1.trans (count.trans size)
  have placed : «Func::inst» mid i =
      { «Func::inst» g i with block := b.position, prev := («Func::blk» g b.position).last, next := invalid } :=
    app.2.1
  rw [initial] at placed
  have results : mid.results = b.f.results.push (answerId b.f) := append_results g i b.position
  have data : SingleRow b d mid i := by
    simp only [SingleRow,placed,true_and,and_true]
    rfl
  have complete (m : Func) (keep : Kept (newResult b.f i ty) m)
      (res : m.results = b.f.results.push (answerId b.f)) (size : m.insts.size = b.f.insts.size+1)
      (last : («Func::blk» m b.position).last = i) (stored : SingleRow b d m i) :
      Allocated b d ty (i,{ b with f := if b.srcloc != invalid then
        («Func::set_srcloc» m i b.srcloc).2 else m, last := i }) := by
    cases loc : b.srcloc != invalid <;> simp only [Bool.false_eq_true,ite_false,ite_true]
    · exact ⟨rfl,fresh,present,rfl,keep,res,size,last,stored⟩
    · let final := («Func::set_srcloc» m i b.srcloc).2
      have src := put_inst_reads m i { «Func::inst» m i with srcloc := b.srcloc }
        (by rw [size,fresh]; omega)
      have copy : «Func::inst» final i = { «Func::inst» m i with srcloc := b.srcloc } := src.1
      have intact : Kept m final := ⟨rfl,rfl,rfl,rfl,rfl,fun _ => rfl⟩
      refine ⟨rfl,fresh,present,rfl,keep.trans intact,res,src.2.trans size,last,?_⟩
      change SingleRow b d final i
      simp only [SingleRow,copy]
      exact stored
  exact complete mid kept results rows app.2.2.2 data

theorem result_reads (b : Builder) (d : InstData) (ty : UInt32) (out : UInt32 × Builder)
    (paid : Allocated b d ty out) (room : b.f.results.size < 2^32) :
    oneAnswer out = (answerId b.f,out.2) := by
  obtain ⟨_,_,_,_,_,_,start,len,_⟩ := paid.data
  have offset : (w (n32 b.f.results.size.toUInt64) + w 0).toNat = b.f.results.size := by
    rw [show w 0 = 0 by rfl,UInt64.add_zero,widen,narrow _ room]
  have valid := beq_eq_false_iff_ne.mpr paid.present
  simp only [oneAnswer,valid,«Func::result»,«$block_Func::result_0»,«$block_Func::result_2»,
    «$block_Func::result_3»,start,len,paid.results,access_at,offset,new_read]
  rfl

theorem result_type (b : Builder) (d : InstData) (ty : UInt32) (out : UInt32 × Builder)
    (paid : Allocated b d ty out) (room : b.f.vals.size < 2^32) :
    «Func::value_type» out.2.f (answerId b.f) = ty ∧ «Func::value_inst» out.2.f (answerId b.f) = out.1 := by
  have ix : (w (answerId b.f)).toNat = b.f.vals.size := (widen _).trans (narrow _ room)
  have newVal : «Func::val» out.2.f (answerId b.f) = ⟨resultKind,out.1,0,ty⟩ := by
    simp only [«Func::val»,«$block_Func::val_0»,ix,paid.kept.vals,newResult,Array.getElem?_push_size]
    rfl
  simp only [«Func::value_type»,«$block_Func::value_type_0»,«Func::value_inst»,
    «$block_Func::value_inst_0»,newVal]
  exact ⟨rfl,rfl⟩

theorem mark_ready (b : Builder) (id what : UInt32) (n : Nat) (ready : Ready b) :
    Ready (mark b id what n) := by
  induction n generalizing b with
  | zero => exact ⟨ready.1,ready.2⟩
  | succ n ih => exact ih (extraStatus b) ⟨ready.1,ready.2⟩

theorem ensure_ready (b : Builder) (ok : Writable b) (ready : Ready b) :
    Ready (ensure b) ∧ Writable (ensure b) ∧ (ensure b).ssa = b.ssa ∧
      (ensure b).f.results = b.f.results := by
  unfold ensure
  split
  · let m := markAt (inserted b) b.position partialStatus
    have r : Ready (inserted b) := by unfold inserted; split <;> exact ⟨ready.1,ready.2⟩
    have count : (inserted b).status.size < 2^64 := by unfold inserted; split <;> exact ok.fits
    have same : m.position = b.position := by
      rw [show m.position = (inserted b).position from (mark_fields _ _ _ _).2.2.1]
      unfold inserted
      split <;> rfl
    have status : «Builder::is_filled» m m.position = false := by
      have saved : m.status[b.position.toNat]? = some partialStatus := mark_set _ _ _ _ rfl
      simp only [«Builder::is_filled»,«$block_Builder::is_filled_0»,«Builder::status_of»,
        «$block_Builder::status_of_0»,widen,same,saved]
      rfl
    refine ⟨mark_ready _ _ _ _ r,⟨fun h => ok.position (same.symm.trans h),status,marked_size _ _ _ count⟩,?_⟩
    rw [markAt,(mark_fields _ _ _ _).1,(mark_fields _ _ _ _).2.1]
    unfold inserted
    split
    · exact ⟨rfl,rfl⟩
    · cases linked : («Func::blk» b.f b.position).inserted <;> cases empty : b.f.llast == invalid <;>
        simp only [invalid,«$block_invalid_0»,Id.run,pure] at empty <;>
        simp only [«Func::append_block»,«$block_Func::append_block_0»,«$block_Func::append_block_2»,
          «$block_Func::append_block_3»,linked,empty] <;> exact ⟨True.intro,rfl⟩
  · exact ⟨ready,ok,rfl,rfl⟩

structure Extends (a b : Builder) : Prop where
  ready : Ready b
  writable : Writable b
  ssa : b.ssa = a.ssa
  position : b.position = a.position
  blocks : b.f.blocks.size = a.f.blocks.size
  slots : ∀ id, shape («Func::blk» b.f id) = shape («Func::blk» a.f id)
  params : b.f.params = a.f.params
  dests : b.f.dests = a.f.dests
  vals : ∃ suffix, b.f.vals = a.f.vals ++ suffix

theorem Extends.trans {a b c : Builder} (first : Extends a b) (next : Extends b c) : Extends a c := by
  obtain ⟨s,old⟩ := first.vals
  obtain ⟨t,new⟩ := next.vals
  exact ⟨next.ready,next.writable,next.ssa.trans first.ssa,next.position.trans first.position,
    next.blocks.trans first.blocks,fun id => (next.slots id).trans (first.slots id),
    next.params.trans first.params,next.dests.trans first.dests,
    ⟨s ++ t,by rw [new,old,Array.append_assoc]⟩⟩

theorem Extends.live {a b : Builder} (step : Extends a b) (f : Func) (ok : Space f) (ty word : UInt32)
    (before : Intact f ty word a.f) : Intact f ty word b.f := by
  obtain ⟨row,eq,start,arity⟩ := before.block
  have inside : f.blocks.size < a.f.blocks.size := by
    by_cases no : f.blocks.size < a.f.blocks.size
    · exact no
    rw [Array.getElem?_eq_none (Nat.le_of_not_gt no)] at eq
    contradiction
  have after : f.blocks.size < b.f.blocks.size := by rw [step.blocks]; exact inside
  have pos := (fresh_ids f ok).2.1
  have old : «Func::blk» a.f (blockId f) = row := by
    simp only [«Func::blk»,«$block_Func::blk_0»,widen,pos,eq]
    rfl
  have new : «Func::blk» b.f (blockId f) = b.f.blocks[f.blocks.size] := by
    simp only [«Func::blk»,«$block_Func::blk_0»,widen,pos,Array.getElem?_eq_getElem after]
    rfl
  have slots := step.slots (blockId f)
  rw [old,new] at slots
  obtain ⟨suffix,more⟩ := step.vals
  obtain ⟨prior,values⟩ := before.vals
  exact ⟨⟨_,Array.getElem?_eq_getElem after,(congrArg Prod.fst slots).trans start,
      (congrArg Prod.snd slots).trans arity⟩,
    by rw [step.params]; exact before.params,⟨prior ++ suffix,by rw [more,values,Array.append_assoc]⟩⟩

structure Room (b : Builder) (n : Nat) : Prop where
  ready : Ready b
  writable : Writable b
  inside : b.position.toNat < b.f.blocks.size
  insts : b.f.insts.size < invalid.toNat
  vals : b.f.vals.size < invalid.toNat
  args : b.f.args.size+n < 2^32
  results : b.f.results.size < 2^32

structure Generated (b : Builder) (d : InstData) (inputs : I) (ty : UInt32)
    (out : UInt32 × Builder) : Prop where
  preserves : Extends b out.2
  args : out.2.f.args = b.f.args ++ inputs
  values : out.2.f.vals = b.f.vals.push ⟨resultKind,out.2.last,0,ty⟩
  results : out.2.f.results = b.f.results.push out.1
  newId : out.1 = answerId b.f
  valid : InRange out.1 out.2.f.vals.size
  kind : «Func::value_type» out.2.f out.1 = ty
  owner : «Func::value_inst» out.2.f out.1 = out.2.last
  tail : («Func::blk» out.2.f b.position).last = out.2.last
  count : out.2.f.insts.size = b.f.insts.size+1
  data : SingleRow b (operandRow b d inputs) out.2.f out.2.last

theorem typed_one (b : Builder) (d : InstData) (ty : UInt32) (inputs : I)
    (room : Room b inputs.size) :
    Generated b d inputs ty (oneAnswer (builtArgs b d inputs ty)) := by
  let next := ensure (withArgs b inputs)
  have writable : Writable (withArgs b inputs) :=
    ⟨room.writable.position,room.writable.openBlock,room.writable.fits⟩
  have ready : Ready (withArgs b inputs) := room.ready
  obtain ⟨ok,valid,ssa,results⟩ := ensure_ready _ writable ready
  obtain ⟨kept,rows,pos⟩ := ensured (withArgs b inputs)
  have size : next.f.insts.size < invalid.toNat := by rw [show next.f.insts = _ from rows]; exact room.insts
  have inside : next.position.toNat < next.f.blocks.size := by
    unfold next
    rw [pos,kept.blocks]
    exact room.inside
  let out := builtArgs b d inputs ty
  have paid : Allocated next (operandRow b d inputs) ty out := allocated_one next _ _ size inside
  have bounds : next.f.results.size < 2^32 := by unfold next; rw [results]; exact room.results
  have current : next.f.vals = b.f.vals := kept.vals
  have width : next.f.vals.size < 2^32 := by rw [current]; exact Nat.lt_trans room.vals invalid.toNat_lt
  have read := result_reads _ _ _ _ paid bounds
  have kind := result_type _ _ _ _ paid width
  have row : SingleRow b (operandRow b d inputs) out.2.f out.1 := by
    have eq1 : next.position = b.position := pos
    have eq2 : next.f.results = b.f.results := results
    have present := paid.data
    simp only [SingleRow,eq1,eq2] at present
    exact present
  have preserved : Extends b out.2 := by
    have grows : out.2.f.vals = b.f.vals.push ⟨resultKind,out.1,0,ty⟩ := by
      rw [paid.kept.vals,newResult,current]
    refine ⟨⟨ok.1,ok.2⟩,⟨valid.position,valid.openBlock,valid.fits⟩,?_,?_,paid.kept.blocks.trans kept.blocks,
      fun x => (paid.kept.slots x).trans (kept.slots x),paid.kept.params.trans kept.params,
      paid.kept.dests.trans kept.dests,⟨#[⟨resultKind,out.1,0,ty⟩],by rw [grows]; simp⟩⟩
    · exact ssa
    · exact pos
  change Generated b d inputs ty (oneAnswer out)
  rw [read]
  have answer : answerId next.f = answerId b.f := by rw [answerId,current]; rfl
  refine ⟨preserved,paid.kept.args.trans kept.args,?_,?_,answer,?_,kind.1,kind.2.trans paid.marked.symm,
    ?_,?_,?_⟩
  · simp only [paid.kept.vals,newResult,current,paid.marked]
  · have eq2 : next.f.results = b.f.results := results
    rw [paid.results,eq2]
  · have ix : (answerId next.f).toNat = b.f.vals.size := (narrow _ width).trans (congrArg Array.size current)
    have cap := room.vals
    refine ⟨fun h => ?_,?_⟩
    · change answerId next.f = invalid at h
      rw [h] at ix; omega
    · simp only [paid.kept.vals,newResult,current,Array.size_push,ix,Nat.lt_add_one]
  · have eq1 : next.position = b.position := pos
    rw [← eq1,paid.marked]
    exact paid.last
  · exact paid.count.trans (congrArg (fun xs => Array.size xs + 1) rows)
  · rw [paid.marked]; exact row

theorem generated_operand {b : Builder} {d : InstData} {ty : UInt32} {vals : I}
    {out : UInt32 × Builder} (saved : Generated b d vals ty out) (room : Room b vals.size)
    (k : UInt32) (valid : k.toNat < vals.size) :
    «Func::arg» out.2.f out.2.last k = inputAt vals k.toNat := by
  obtain ⟨_,_,_,_,start,count,_⟩ := saved.data
  have space := room.args
  have smaller : ¬k ≥ («Func::inst» out.2.f out.2.last).an := by
    rw [count,GE.ge,UInt32.le_iff_toNat_le]
    change ¬(n32 vals.size.toUInt64).toNat ≤ k.toNat
    rw [narrow _ (by omega)]
    omega
  have offset : (w («Func::inst» out.2.f out.2.last).a0 + w k).toNat =
      b.f.args.size+k.toNat := by
    rw [start,UInt64.toNat_add,widen,widen]
    change ((n32 b.f.args.size.toUInt64).toNat+k.toNat) % _ = _
    rw [narrow _ (by omega),Nat.mod_eq_of_lt (by omega)]
  simp only [«Func::arg»,«$block_Func::arg_0»,«$block_Func::arg_2»,«$block_Func::arg_3»,
    decide_eq_false smaller,access_at,offset,saved.args,inputAt]
  rw [Array.getElem?_append_right (by omega),Nat.add_sub_cancel_left]
  rfl

theorem generated_pair {b : Builder} {d : InstData} {ty x y : UInt32}
    {out : UInt32 × Builder} (saved : Generated b d #[x,y] ty out) (room : Room b 2) :
    «Func::arg» out.2.f out.2.last 0 = x ∧ «Func::arg» out.2.f out.2.last 1 = y := by
  rw [generated_operand saved room 0 (by change 0 < 2; decide),
    generated_operand saved room 1 (by change 1 < 2; decide)]
  exact ⟨rfl,rfl⟩

theorem binary_stored (b : Builder) (op x y : UInt32) (room : Room b 2)
    (code : op ≠ 0 ∧ ¬op > lastBinary) (left : InRange x b.f.vals.size)
    (right : InRange y b.f.vals.size) (s : ArithmeticSeeds) :
    let out := oneAnswer (binOutput b op x y)
    Stable (fun k => binaryAt s k b op x y)
      (fun k => «Builder::binary$fuel» k b op x y) out ∧
    Generated b (binData b op x) #[x,y] («Builder::ty_of» b x) out ∧
    «Func::arg» out.2.f out.2.last 0 = x ∧ «Func::arg» out.2.f out.2.last 1 = y := by
  have roomValues : b.f.vals.size < 2^64 := by have := room.vals; have := invalid.toNat_lt; omega
  have typed := typed_one b (binData b op x) («Builder::ty_of» b x) #[x,y] room
  exact ⟨binary_exact _ room.writable room.ready roomValues _ _ _ code left right s,typed,
    generated_pair typed room⟩

-- An intervening clause may use any number of single-result,
-- non-terminating operations. Input identifiers are checked against the
-- table at that point, so they can include earlier results of this clause.
structure Operation where
  data : InstData
  inputs : I
  ty : UInt32

def Operation.emit (op : Operation) (b : Builder) :=
  oneAnswer (builtArgs b op.data op.inputs op.ty)

inductive StraightClause : Builder → _root_.List Operation → Builder → Prop where
  | done (b : Builder) (ready : Ready b) (writable : Writable b) : StraightClause b [] b
  | step (b : Builder) (op : Operation) (ops : _root_.List Operation) (out : Builder)
      (room : Room b op.inputs.size) (straight : Straight op.data)
      (valid : ∀ x ∈ op.inputs.toList, InRange x b.f.vals.size)
      (rest : StraightClause (op.emit b).2 ops out) : StraightClause b (op :: ops) out

def straightAt (s : ArithmeticSeeds) (k : Nat) (b : Builder) : _root_.List Operation → Builder
  | [] => b
  | op :: ops => straightAt s k (oneAt s k b op.data op.inputs op.ty).2 ops

noncomputable def straightFuel (k : Nat) (b : Builder) :
    _root_.List Operation → Option Builder
  | [] => some b
  | op :: ops => do
    let (_,next) ← «Builder::one$fuel» k b op.data op.inputs op.ty
    straightFuel k next ops

theorem clause_exact (s : ArithmeticSeeds) {b out : Builder} {ops : _root_.List Operation}
    (clause : StraightClause b ops out) :
    Stable (fun k => straightAt s k b ops) (fun k => straightFuel k b ops) out ∧ Extends b out := by
  induction clause with
  | done b ready writable =>
    exact ⟨⟨0,fun _ _ => ⟨rfl,rfl⟩⟩,
      ⟨ready,writable,rfl,rfl,rfl,fun _ => rfl,rfl,rfl,⟨#[],by simp⟩⟩⟩
  | step b op ops out room straight valid _ ih =>
    have limit : b.f.vals.size < 2^64 := by have := room.vals; have := invalid.toNat_lt; omega
    have width : op.inputs.size < 2^64 := by have := room.args; omega
    obtain ⟨q,first⟩ := single_exact _ room.writable room.ready limit _ straight op.ty _ width valid s
    have typed := typed_one _ op.data op.ty _ room
    obtain ⟨⟨p,next⟩,kept⟩ := ih
    refine ⟨⟨max q p,?_⟩,typed.preserves.trans kept⟩
    intro k h
    obtain ⟨a,f⟩ := first k (by omega)
    simp only [straightAt,straightFuel,a,f,Option.bind_eq_bind,Option.bind_some]
    exact next k (by omega)

theorem clause_frame (s : ArithmeticSeeds) (b : Builder) (p : Prepared b)
    (ty word : UInt32) (ops : _root_.List Operation) (out : Builder)
    (clause : StraightClause (preparedPair b ty word) ops out) :
    Stable (fun k => straightAt s k (preparedPair b ty word) ops)
      (fun k => straightFuel k (preparedPair b ty word) ops) out ∧
    Intact b.f ty word out.f ∧ Extends (preparedPair b ty word) out := by
  obtain ⟨run,ext⟩ := clause_exact s clause
  exact ⟨run,ext.live b.f p.space ty word (preserved_pair _ _ _),ext⟩
end Resumption.Vesper.Transfer

namespace Vesper.ArenaCorrespondence
open HandlerGrades Resumption.Vesper.Transfer

structure BuilderClause (r : ArenaRequest) where
  first : Resumption.Vesper.Builder
  last : Resumption.Vesper.Builder
  ready : Prepared first
  position : first.position.toNat < first.f.blocks.size
  resultType : UInt32
  stateType : UInt32
  ops : List Operation
  code : StraightClause (preparedPair first resultType stateType) ops last
  room : last.f.insts.size < Resumption.Vesper.invalid.toNat
  values : last.f.vals.size < 2^64
  site : ResumeSite r
  source : last.f = site.route.f
  entry : site.route.block = blockId first.f
  result : InRange site.route.resultId last.f.vals.size
  state : InRange site.route.stateId last.f.vals.size
  base : Relocate
  seed : ArithmeticSeeds

theorem clause_bounds {r : ArenaRequest} (a : BuilderClause r) :
    Small a.last ∧ a.last.position.toNat < a.last.f.blocks.size ∧ a.last.ssa.preds.size < 2^64 := by
  have step := (clause_exact a.seed a.code).2
  have blocks : a.last.f.blocks.size = a.first.f.blocks.size+1 :=
    step.blocks.trans (Array.size_push _)
  have start : a.last.position = a.first.position := step.position
  have inside := a.position
  have space := a.ready.space.blocks
  have sync := a.ready.sync
  have preds : a.last.ssa.preds.size = a.first.ssa.preds.size+1 := by
    rw [step.ssa]
    exact Array.size_push _
  exact ⟨⟨by rw [step.ready.1]; decide,by omega,a.values⟩,by rw [start]; omega,by omega⟩

def clauseSite (r : ArenaRequest) (a : BuilderClause r) : Insertion r :=
  let frame := clause_frame a.seed a.first a.ready a.resultType a.stateType a.ops a.last a.code
  let block : BlockSite r :=
    ⟨a.site,a.first.f,a.ready.space,a.resultType,a.stateType,a.base,a.entry,a.source ▸ frame.2.1⟩
  let bounds := clause_bounds a
  ⟨⟨block,a.first,a.last,rfl,a.source,a.ready,frame.2.2.ready,bounds.1,a.result,a.state,
    a.seed.build.blocks,a.seed.checks⟩,a.seed.build,frame.2.2.writable,bounds.2.1,a.room,bounds.2.2⟩

def clauseAt (r : ArenaRequest) (a : BuilderClause r) (k : Nat) :=
  let start := builderPair a.first a.resultType a.stateType a.seed.build.blocks a.base
  let b := straightAt a.seed k start.2.2.2 a.ops
  jumpExec a.seed.checks a.site.seed.a (actualBuild a.seed.build k)
    b a.site.route.block a.site.route.inputs k

noncomputable def clauseReport (r : ArenaRequest) (a : BuilderClause r) (k : Nat) := do
  let start ← builderFuel a.first a.resultType a.stateType k
  let b ← straightFuel k start.2.2.2 a.ops
  jumpFuel b a.site.route.block a.site.route.inputs k

theorem clause_link (r : ArenaRequest) (a : BuilderClause r) (c : Caller) :
    ∃ q, ∀ k ≥ q, clauseReport r a k = some (clauseAt r a k) ∧
      Stored (pending a.last a.site.route) a.site.route.dest.1 (clauseAt r a k).2 ∧
      fromRow r (clauseSite r a).g (clauseAt r a k) = callLinked r.cursor r.bytes r.limit r.alignment c := by
  obtain ⟨q,run⟩ := insertion_link r (clauseSite r a) c
  obtain ⟨p,ops⟩ := (clause_exact a.seed a.code).1
  refine ⟨max q p + 12,?_⟩
  intro k h
  obtain ⟨m,rfl⟩ : ∃ m, k = m+12 := ⟨k-12,by omega⟩
  have frame := builder_pair a.first a.ready a.resultType a.stateType a.seed.build.blocks a.base m
  obtain ⟨exec,proof⟩ := ops (m+12) (by omega)
  obtain ⟨saved,evidence,reply⟩ := run (m+12) (by omega)
  simp only [clauseReport,clauseAt,frame.1,frame.2,exec,proof,Option.bind_eq_bind,Option.bind_some]
  exact ⟨evidence,saved,reply⟩

abbrev BuilderClauses := List UInt64 → (r : ArenaRequest) → BuilderClause r

def clauseCode (sites : BuilderClauses) (k : Nat) : Edge := fun h r =>
  some (fromRow r (clauseSite r (sites h r)).g (clauseAt r (sites h r) k))

noncomputable def clauseEvidence (sites : BuilderClauses) (k : Nat) : Edge := fun h r =>
  (clauseReport r (sites h r) k).map (fromRow r (clauseSite r (sites h r)).g)

theorem clauses_total (s : Scope) (sites : BuilderClauses) (callers : List UInt64 → Caller)
    (history : List UInt64) (p : UInt64) (jobs : Schedule Program) :
    ∃ bs last value q,
      ((∃ body, Selected s p jobs bs last body ∧
        value = charge (bs.map fun b => b.work.toNat).sum
          (viaPrelude (arena s.limit.toNat) body (finish (arena s.limit.toNat)) last.toNat)) ∨
      (∃ denied, FirstRefusal s p jobs bs last denied ∧
        value = (⟨(.value s.limit.toNat,last.toNat),(bs.map fun b => b.work.toNat).sum⟩ : Result))) ∧
      linkedRun s callers history p jobs = some value ∧
      ∀ k ≥ q, routed s (clauseCode sites k) history p jobs = some (some value) ∧
        routed s (clauseEvidence sites k) history p jobs = some (some value) := by
  obtain ⟨q,run⟩ := routed_agree s callers (clauseCode sites) (by
    intro h r
    obtain ⟨q,link⟩ := clause_link r (sites h r) (callers h)
    exact ⟨q,fun k hk => congrArg some (link k hk).2.2⟩) history p jobs
  obtain ⟨u,report⟩ := routed_agree s callers (clauseEvidence sites) (by
    intro h r
    obtain ⟨q,link⟩ := clause_link r (sites h r) (callers h)
    refine ⟨q,?_⟩
    intro k hk
    rw [clauseEvidence,(link k hk).1,Option.map_some,(link k hk).2.2]) history p jobs
  obtain ⟨bs,last,value,_,out,linked,_⟩ :=
    insertions_total s (fun h r => clauseSite r (sites h r)) callers history p jobs
  refine ⟨bs,last,value,max q u,out,linked,?_⟩
  intro k hk
  rw [run k (by omega),report k (by omega),linked]
  exact ⟨rfl,rfl⟩

end Vesper.ArenaCorrespondence
