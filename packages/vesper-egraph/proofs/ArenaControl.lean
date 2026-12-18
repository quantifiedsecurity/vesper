namespace Resumption.Vesper.Session
open Transfer ResumeEquations

def unswitched (b : SessionBuilder) : Placement :=
  (⟨blockId b.raw.f⟩,{ b with raw := created b.raw })

theorem park_block (s : ParkSeeds) (b : SessionBuilder) (ready : Ready b.raw) (ok : Aligned b.raw) :
    Stable (fun k => (parkOps s k).fresh b) (fun k => «create_block$fuel» k b) (unswitched b) := by
  have id : (blockId b.raw.f).toNat = b.raw.f.blocks.size :=
    Transfer.narrow _ (Nat.lt_trans ok.fits invalid.toNat_lt)
  refine ⟨newBlockDepth,?_⟩
  intro k h
  dsimp only
  obtain ⟨m,rfl⟩ : ∃ m, k = m+newBlockDepth := ⟨k-newBlockDepth,by omega⟩
  have made := create_empty b.raw ready id ok.sync s.declare m
  constructor
  · change opena (openZ (openT (openT1 (openT1 s.declare)))) b = _
    simp only [opena,made.1]
    rfl
  rw [show m+newBlockDepth = m+blockDepth+1 from rfl,block_path,made.2]
  rfl

def splitAt (c : Value) (yes no : Block) : Fork := ⟨c.id,yes.id,#[],no.id,#[]⟩

def splitOut (b : SessionBuilder) (d : Fork) : Sink := ((),{ b with raw := forked b.raw d })

theorem split_calls (s : ParkSeeds) (b : SessionBuilder) (c : Value) (yes no : Block) (k : Nat) :
    (parkOps s k).branch b c yes no = ((),{ b with raw := (branchAt s.arithmetic b.raw (splitAt c yes no) k).2 }) := by
  simp only [parkOps,forkAt,openBranch,branchAt,forkExec,splitAt]
  rfl

theorem split_path (b : SessionBuilder) (c : Value) (yes no : Block) (k : Nat) :
    «ins_brif0$fuel» (m := Option) (k+1) b c yes no =
      (do let out ← forkFuel b.raw (splitAt c yes no) k
          pure ((),{ b with raw := out.2 })) := by
  rfl

theorem split_exact (s : ParkSeeds) (b : SessionBuilder) (c : Value) (yes no : Block)
    (small : Small b.raw) (ready : Ready b.raw) (ok : Writable b.raw)
    (preds : b.raw.ssa.preds.size < 2^64) (valid : (splitAt c yes no).Checked b.raw) :
    Stable (fun k => (parkOps s k).branch b c yes no)
      (fun k => «ins_brif0$fuel» k b c yes no) (splitOut b (splitAt c yes no)) := by
  obtain ⟨q,run⟩ := branch_exact s.arithmetic b.raw small ready ok preds _ valid
  refine ⟨q+1,?_⟩
  intro k h
  dsimp only
  obtain ⟨m,rfl⟩ : ∃ m, k = m+1 := ⟨k-1,by omega⟩
  rw [split_calls,split_path,(run m (by omega)).2,(run (m+1) (by omega)).1]
  exact ⟨rfl,rfl⟩

def compared (b : SessionBuilder) (x y : Value) :=
  bindValue b (oneAnswer (compareOutput b.raw cc_eq x.id y.id))

theorem echo_path (b : SessionBuilder) (x y : Value) (k : Nat) :
    «ins_icmp$fuel» (m := Option) (k+1) b cc_eq x y =
      (do let out ← «Builder::icmp$fuel» k b.raw cc_eq x.id y.id
          pure (bindValue b out)) := by
  rfl

theorem echo_exact (s : ParkSeeds) (b : SessionBuilder) (x y : Value)
    (room : Room b.raw 2) (left : InRange x.id b.raw.f.vals.size) (right : InRange y.id b.raw.f.vals.size) :
    Stable (fun k => (parkOps s k).compare b cc_eq x y)
      (fun k => «ins_icmp$fuel» k b cc_eq x y) (compared b x y) := by
  obtain ⟨q,run⟩ := (compare_exact b.raw room cc_eq _ _ (by decide) left right s.arithmetic).1
  refine ⟨q+1,?_⟩
  intro k h
  dsimp only
  obtain ⟨m,rfl⟩ : ∃ m, k = m+1 := ⟨k-1,by omega⟩
  constructor
  · exact congrArg (bindValue b) (run (m+1) (by omega)).1
  simp only [echo_path,(run m (by omega)).2]
  rfl

abbrev compareImmediateCat : UInt32 := 11
abbrev tagDepth : Nat := 13

def testData (b : Builder) (x : Value) (v : Int64) :=
  { row compareImmediateCat 0 («Builder::ty_of» b x.id) with
    flags := cc_eq, imm := UInt64.ofInt v.toInt }

def testType (b : Builder) (x : Value) := truthy («Builder::ty_of» b x.id)

theorem tag_calls (one : One) (b : SessionBuilder) (x : Value) (v : Int64)
    (ready : Ready b.raw) (width : b.raw.f.vals.size < 2^64)
    (live : InRange x.id b.raw.f.vals.size) :
    openInsIcmpImm (openRawIcmpImm one) b cc_eq x v =
      bindValue b (one b.raw (testData b.raw x v) #[x.id] (testType b.raw x)) := by
  simp only [openInsIcmpImm,openRawIcmpImm,no_error _ ready,accepted_value _ _ width live,
    Bool.not_true,Bool.false_eq_true,ite_false]
  rfl

theorem tag_path (k : Nat) (b : SessionBuilder) (x : Value) (v : Int64)
    (ready : Ready b.raw) (width : b.raw.f.vals.size < 2^64)
    (live : InRange x.id b.raw.f.vals.size) :
    «ins_icmp_imm$fuel» (m := Option) (k+tagDepth) b cc_eq x v =
      (do let out ← «Builder::one$fuel» k b.raw (testData b.raw x v) #[x.id] (testType b.raw x)
          pure (bindValue b out)) := by
  have valid : ¬ cc_eq > cc_ule := by decide
  have unsigned : ¬ cc_eq ≥ cc_slt := by decide
  change ¬ cc_eq > 9 at valid
  change ¬ cc_eq ≥ 2 at unsigned
  simp only [«ins_icmp_imm$fuel»,«Builder::icmp_imm$fuel»,
    «$block_Builder::icmp_imm_0$fuel»,«$block_Builder::icmp_imm_2$fuel»,«$block_Builder::icmp_imm_3$fuel»,
    «$block_Builder::icmp_imm_6$fuel»,«$block_Builder::icmp_imm_7$fuel»,«$block_Builder::icmp_imm_9$fuel»,
    «$block_Builder::icmp_imm_10$fuel»,«$block_Builder::icmp_imm_13$fuel»,«$block_Builder::icmp_imm_14$fuel»,
    «$block_Builder::icmp_imm_16$fuel»,«$block_Builder::icmp_imm_17$fuel»,
    no_error _ ready,accepted_value _ _ width live,Bool.not_true,Bool.false_eq_true,ite_false,
    decide_eq_false valid,decide_eq_false unsigned,
    bind_assoc,pure_bind]
  rfl

theorem tag_exact (s : ParkSeeds) (b : SessionBuilder) (ctx x : Value) (v : Int64) (n : Nat)
    (ok : Capacity b.raw ctx.id (n+1)) (live : InRange x.id b.raw.f.vals.size) :
    let d := testData b.raw x v
    let ty := testType b.raw x
    let out := unaryResult b x d ty
    Stable (fun k => (parkOps s k).test b cc_eq x v)
      (fun k => «ins_icmp_imm$fuel» k b cc_eq x v) out ∧ Produced b ctx n x d ty out := by
  have cat : (testData b.raw x v).cat = compareImmediateCat := rfl
  have fall : Straight (testData b.raw x v) := by constructor <;> rw [cat] <;> decide
  have width : b.raw.f.vals.size < 2^64 := by have := ok.vals; have := invalid.toNat_lt; omega
  obtain ⟨⟨q,run⟩,row⟩ := unary_exact s.arithmetic b ctx n x _ (testType b.raw x) fall ok live
  refine ⟨⟨q+tagDepth,?_⟩,row⟩
  intro k h
  obtain ⟨m,rfl⟩ : ∃ m, k = m+tagDepth := ⟨k-tagDepth,by omega⟩
  constructor
  · change openInsIcmpImm (openRawIcmpImm (oneAt s.arithmetic (m+tagDepth))) b cc_eq x v = _
    rw [tag_calls _ _ _ _ ok.ready width live]
    exact congrArg (bindValue b) (run (m+tagDepth) (by omega)).1
  simp only [tag_path m b x v ok.ready width live,(run m (by omega)).2]
  rfl


def vacant (a : Ssa) (id : UInt32) :=
  («Option::unwrap_or» a.undef[(w id).toNat]? no_list).ln = 0

def marked (a : Ssa) (id : UInt32) :=
  { a with sealed := a.sealed.setIfInBounds (w id).toNat true }

def singlePred (a : Ssa) (f : Func) (id : UInt32) :=
  let pred := «Func::inst_block» f («Ssa::pred» a id 0)
  { a with single := a.single.setIfInBounds (w id).toNat pred }

def finishedSeal (a : Ssa) (id : UInt32) :=
  { a with undef := a.undef.setIfInBounds (w id).toNat no_list }

def emptySeal (a : Ssa) (f : Func) (id : UInt32) :=
  let m := marked a id
  finishedSeal (if «Ssa::npreds» m id == 1 then singlePred m f id else m) id

abbrev sealDepth : Nat := 8

theorem seal_empty (s : ParkSeeds) (k : Nat) (a : Ssa) (f : Func) (id : UInt32)
    (fresh : «Ssa::is_sealed» a id = false) (none : vacant a id) :
    openSealOne (sealParams s (k+1)) a f id = ((),emptySeal a f id,f) := by
  unfold vacant at none
  cases count : «Ssa::npreds» (marked a id) id == 1 <;>
    simp only [marked] at count <;>
    simp only [openSealOne,sealParams,openSealOne8,fresh,none,count,emptySeal,marked,
      Bool.false_eq_true,ite_false,ite_true] <;> rfl

theorem seal_empty_path (k : Nat) (a : Ssa) (f : Func) (id : UInt32)
    (fresh : «Ssa::is_sealed» a id = false) (none : vacant a id) :
    «Ssa::seal_one_block$fuel» (m := Option) (k+sealDepth) a f id = some ((),emptySeal a f id,f) := by
  unfold vacant at none
  cases count : «Ssa::npreds» (marked a id) id == 1 <;>
    simp only [marked] at count <;>
    simp only [«Ssa::seal_one_block$fuel»,«$block_Ssa::seal_one_block_0$fuel»,
      «$block_Ssa::seal_one_block_2$fuel»,«$block_Ssa::seal_one_block_3$fuel»,
      «$block_Ssa::seal_one_block_5$fuel»,«$block_Ssa::seal_one_block_6$fuel»,
      «$block_Ssa::seal_one_block_7$fuel»,«$block_Ssa::seal_one_block_8$fuel»,
      «$block_Ssa::seal_one_block_10$fuel»,fresh,none,count,emptySeal,marked,
      Bool.false_eq_true,ite_false,ite_true] <;> rfl


abbrev EffectTail := UInt64 → UInt64 → Builder → Unit × Builder
def withEffects (s : ParkSeeds) (tail : EffectTail) : ParkSeeds :=
  { s with effects := openEffects tail (openF s.arithmetic.build.status) }

def blank (a : Ssa) := { a with added := Array.emptyWithCapacity 0 }

def sealedBuilder (b : Builder) (id : UInt32) :=
  { b with ssa := emptySeal (blank b.ssa) b.f id }

def closedBlock (b : SessionBuilder) (x : Block) : Sink :=
  ((),{ b with raw := sealedBuilder b.raw x.id })

theorem no_additions (a : Ssa) (f : Func) (id : UInt32) :
    (emptySeal (blank a) f id).added = Array.emptyWithCapacity 0 := by
  simp only [emptySeal]
  split <;> rfl

theorem effects_clear (s : ParkSeeds) (tail : EffectTail) (b : Builder) (id : UInt32) (k : Nat) :
    let c := sealedBuilder b id
    (withEffects s tail).effects c = ((),c) ∧
      «Builder::handle_side_effects$fuel» (k+4) c = some ((),c) := by
  have e : (sealedBuilder b id).ssa.added = Array.emptyWithCapacity 0 := no_additions _ _ _
  have general (c : Builder) (h : c.ssa.added = Array.emptyWithCapacity 0) :
      (withEffects s tail).effects c = ((),c) ∧
      «Builder::handle_side_effects$fuel» (k+4) c = some ((),c) := by
    have eq : c = { c with ssa := blank c.ssa } := by simp only [blank,← h]
    rw [eq]
    exact ⟨rfl,rfl⟩
  exact general _ e

structure CanSeal (b : Builder) (id : UInt32) : Prop where
  ready : Ready b
  width : b.f.blocks.size < 2^64
  valid : InRange id b.f.blocks.size
  fresh : «Ssa::is_sealed» (blank b.ssa) id = false
  free : vacant (blank b.ssa) id

theorem close_calls (s : ParkSeeds) (tail : EffectTail) (k : Nat)
    (b : SessionBuilder) (x : Block) (ok : CanSeal b.raw x.id) :
    closeAt (withEffects s tail) (k+1) b x = closedBlock b x := by
  have run := seal_empty (withEffects s tail) k _ b.raw.f _ ok.fresh ok.free
  have done := (effects_clear s tail b.raw x.id k).1
  simp only [sealedBuilder,blank] at run done
  simp only [closeAt,openSeal,openSealRaw,no_error _ ok.ready,accepted_block _ _ ok.width ok.valid,
    Bool.not_true,Bool.false_eq_true,ite_false,openSealSsa,run,Id.run,pure,done]
  rfl

abbrev closeDepth : Nat := sealDepth + 8

theorem close_path (s : ParkSeeds) (tail : EffectTail) (k : Nat) (b : SessionBuilder) (x : Block) (ok : CanSeal b.raw x.id) :
    «seal_block$fuel» (m := Option) (k+closeDepth) b x = some (closedBlock b x) := by
  have run := seal_empty_path k _ b.raw.f _ ok.fresh ok.free
  have done := (effects_clear s tail b.raw x.id (k+5)).2
  simp only [sealedBuilder,blank] at run done
  simp only [«seal_block$fuel»,«Builder::seal_block$fuel»,
    «$block_Builder::seal_block_0$fuel»,«$block_Builder::seal_block_2$fuel»,
    «$block_Builder::seal_block_3$fuel»,«$block_Builder::seal_block_5$fuel»,
    «$block_Builder::seal_block_6$fuel»,«Ssa::seal_block$fuel»,
    no_error _ ok.ready,accepted_block _ _ ok.width ok.valid,Bool.not_true,Bool.false_eq_true,ite_false,
    run,done,Option.bind_eq_bind,Option.bind_some,Option.pure_def]
  rfl


structure RowsReady (b : Builder) : Prop extends Aligned b where
  sealedSize : b.ssa.sealed.size = b.f.blocks.size
  undefSize : b.ssa.undef.size = b.f.blocks.size

structure Waiting (a : Ssa) (id : UInt32) : Prop where
  fresh : «Ssa::is_sealed» (blank a) id = false
  free : vacant (blank a) id

theorem register_rows (a : Ssa) (id inst : UInt32) (small : id.toNat < a.preds.size) :
    let after := register a id inst
    after.preds.size = a.preds.size ∧ after.sealed = a.sealed ∧ after.undef = a.undef := by
  have eq : id.toNat+1-a.preds.size = 0 := by omega
  simp only [register,Transfer.prepare,eq,expand,Array.size_setIfInBounds]
  exact ⟨trivial,trivial,trivial⟩

theorem record_rows (a : Ssa) (yes no inst : UInt32) (left : yes.toNat < a.preds.size)
    (right : no.toNat < a.preds.size) :
    let after := recordBoth a yes no inst
    after.preds.size = a.preds.size ∧ after.sealed = a.sealed ∧ after.undef = a.undef := by
  obtain ⟨size,flags,free⟩ := register_rows a yes inst left
  unfold recordBoth
  dsimp only
  split
  · obtain ⟨n,s,u⟩ := register_rows (register a yes inst) no inst (by rw [size]; exact right)
    exact ⟨n.trans size,s.trans flags,u.trans free⟩
  exact ⟨size,flags,free⟩

theorem Waiting.move {a t : Ssa} {id : UInt32} (h : Waiting a id)
    (flags : t.sealed = a.sealed) (free : t.undef = a.undef) : Waiting t id := by
  constructor
  · simp only [«Ssa::is_sealed»,«$block_Ssa::is_sealed_0»,blank,flags]
    exact h.fresh
  · simp only [vacant,blank,free]
    exact h.free

theorem awaiting (b : Builder) (rows : RowsReady b) :
    Waiting (created b).ssa (blockId b.f) := by
  have id : (blockId b.f).toNat = b.f.blocks.size :=
    Transfer.narrow _ (Nat.lt_trans rows.fits invalid.toNat_lt)
  have index : (w (blockId b.f)).toNat = b.f.blocks.size := by
    rw [widen]
    exact id
  constructor
  · simp only [«Ssa::is_sealed»,«$block_Ssa::is_sealed_0»,created,extendSsa,blank,index,
      ← rows.sealedSize,Array.getElem?_push_size]
    rfl
  · simp only [vacant,created,extendSsa,blank,index,← rows.undefSize,Array.getElem?_push_size]
    rfl

theorem fork_ready (b : Builder) (d : Fork) (ready : Ready b) (ok : Writable b) :
    Ready (forked b d) := by
  let mid := ensure (d.pending b)
  have write : Writable (d.pending b) := ⟨ok.position,ok.openBlock,ok.fits⟩
  have h : Ready mid := (ensure_ready _ write ready).1
  let a := n32 b.f.args.size.toUInt64
  let i := n32 b.f.dests.size.toUInt64
  have good : Ready (branchRecorded mid a i) := h
  exact mark_ready (branchRecorded mid a i) mid.position filledStatus
    (mid.position.toNat+1-(branchRecorded mid a i).status.size) good


def switch (b : SessionBuilder) (x : Block) := (switch_to_block b x).2

theorem switch_result (b : SessionBuilder) (x : Block) (ready : Ready b.raw)
    (width : b.raw.f.blocks.size < 2^64) (valid : InRange x.id b.raw.f.blocks.size) :
    switch b x = { b with raw := { b.raw with position := x.id } } := by
  simp only [switch,switch_to_block,«$block_switch_to_block_0»,«Builder::switch_to_block»,
    «$block_Builder::switch_to_block_0»,«$block_Builder::switch_to_block_2»,
    «$block_Builder::switch_to_block_3»,no_error _ ready,accepted_block _ _ width valid,
    Bool.not_true,Bool.false_eq_true,ite_false]
  rfl

def select (b : SessionBuilder) (d : Fork) (x : Block) := switch (splitOut b d).2 x

theorem can_switch (b : SessionBuilder) (x : Block)
    (ready : Ready b.raw) (width : b.raw.f.blocks.size < 2^64)
    (live : InRange x.id b.raw.f.blocks.size) (waiting : Waiting b.raw.ssa x.id) :
    CanSeal (switch b x).raw x.id := by
  rw [switch_result _ _ ready width live]
  exact ⟨ready,width,live,waiting.fresh,waiting.free⟩

theorem can_select (b : SessionBuilder) (d : Fork) (x : Block)
    (ok : Writable b.raw) (small : Small b.raw) (ready : Ready b.raw)
    (sync : b.raw.ssa.preds.size = b.raw.f.blocks.size)
    (checked : d.Checked b.raw) (space : d.Space b.raw)
    (valid : InRange x.id b.raw.f.blocks.size) (waiting : Waiting b.raw.ssa x.id) :
    CanSeal (select b d x).raw x.id := by
  have saved := branch_stored _ _ space
  have count : (forked b.raw d).f.blocks.size = b.raw.f.blocks.size := saved.kept.blocks
  have width : (forked b.raw d).f.blocks.size < 2^64 := by rw [count]; exact small.blocks
  have live : InRange x.id (forked b.raw d).f.blocks.size := by rw [count]; exact valid
  have next := fork_ready _ d ready ok
  have moved : Waiting (forked b.raw d).ssa x.id := by
    rw [branch_registered _ _ space]
    obtain ⟨_,flags,free⟩ := record_rows b.raw.ssa d.yes d.no (forked b.raw d).last
      (by rw [sync]; exact checked.yes.2) (by rw [sync]; exact checked.no.2)
    exact waiting.move flags free
  exact can_switch (splitOut b d).2 x next width live moved

structure GuardRoom (b : Builder) (cond bad : UInt32) : Prop where
  rows : RowsReady b
  ready : Ready b
  writable : Writable b
  values : b.f.vals.size < 2^64
  condition : InRange cond b.f.vals.size
  violation : InRange bad b.f.blocks.size
  insts : b.f.insts.size < invalid.toNat
  inside : b.position.toNat < b.f.blocks.size
  dests : b.f.dests.size + 2 ≤ invalid.toNat
  args : b.f.args.size + 1 < 2^32

def guardFork (b : SessionBuilder) (c : Value) (bad : Block) :=
  splitAt c (unswitched b).1 bad

def guarded (b : SessionBuilder) (c : Value) (bad : Block) :=
  let dest := unswitched b
  (closedBlock (select dest.2 (guardFork b c bad) dest.1) dest.1).2

theorem guard_ready (b : SessionBuilder) (c : Value) (bad : Block)
    (ok : GuardRoom b.raw c.id bad.id) :
    let dest := unswitched b
    let d := guardFork b c bad
    Small dest.2.raw ∧ dest.2.raw.ssa.preds.size = dest.2.raw.f.blocks.size ∧
      d.Checked dest.2.raw ∧ CanSeal (select dest.2 d dest.1).raw dest.1.id := by
  let dest := unswitched b
  let d := guardFork b c bad
  have fit := ok.rows.fits
  have width := invalid.toNat_lt
  have count : dest.2.raw.f.blocks.size = b.raw.f.blocks.size + 1 := Array.size_push _
  have sync : dest.2.raw.ssa.preds.size = dest.2.raw.f.blocks.size :=
    (Array.size_push _).trans ((congrArg Nat.succ ok.rows.sync).trans count.symm)
  have index : dest.1.id.toNat = b.raw.f.blocks.size := Transfer.narrow _ (by omega)
  have fresh : InRange dest.1.id dest.2.raw.f.blocks.size :=
    ⟨fun h => by rw [h] at index; omega,by omega⟩
  have old : InRange bad.id dest.2.raw.f.blocks.size :=
    ⟨ok.violation.1,by have := ok.violation.2; omega⟩
  have checked : d.Checked dest.2.raw :=
    ⟨ok.condition,fresh,old,by change 0 < 2^64; decide,by change 0 < 2^64; decide,
      by simp [d,guardFork,splitAt],by simp [d,guardFork,splitAt]⟩
  have small : Small dest.2.raw :=
    ⟨by change b.raw.error.size < 2^64; rw [ok.ready.1]; decide,by omega,ok.values⟩
  have space : d.Space dest.2.raw :=
    ⟨ok.insts,by rw [count]; exact Nat.lt_succ_of_lt ok.inside,ok.dests,ok.args⟩
  have write : Writable dest.2.raw := ⟨ok.writable.position,ok.writable.openBlock,ok.writable.fits⟩
  exact ⟨small,sync,checked,can_select dest.2 d dest.1 write small ok.ready sync checked space fresh
    (awaiting _ ok.rows)⟩


theorem close_exact (s : ParkSeeds) (tail : EffectTail) (b : SessionBuilder) (x : Block)
    (ok : CanSeal b.raw x.id) :
    Stable (fun k => (parkOps (withEffects s tail) k).close b x)
      (fun k => «seal_block$fuel» k b x) (closedBlock b x) := by
  refine ⟨closeDepth,?_⟩
  intro k h
  obtain ⟨m,rfl⟩ : ∃ m, k = m+closeDepth := ⟨k-closeDepth,by omega⟩
  exact ⟨close_calls s tail (m+(closeDepth-1)) b x ok,close_path s tail m b x ok⟩

theorem guard_exact (s : ParkSeeds) (tail : EffectTail) (b : SessionBuilder) (c : Value) (bad : Block)
    (ok : GuardRoom b.raw c.id bad.id) :
    Stable (fun k => guardSignal (parkOps (withEffects s tail) k) b c bad)
      (fun k => guardFuel k b c bad) (guarded b c bad) := by
  let a := withEffects s tail
  let dest := unswitched b
  let d := guardFork b c bad
  obtain ⟨small,sync,checked,can⟩ := guard_ready b c bad ok
  have write : Writable dest.2.raw := ⟨ok.writable.position,ok.writable.openBlock,ok.writable.fits⟩
  have preds : dest.2.raw.ssa.preds.size < 2^64 := by rw [sync]; exact small.blocks
  obtain ⟨p,new⟩ := park_block a b ok.ready ok.rows.toAligned
  obtain ⟨q,branch⟩ := split_exact a dest.2 c dest.1 bad small ok.ready write preds checked
  obtain ⟨r,finish⟩ := close_exact s tail (select dest.2 d dest.1) dest.1 can
  refine ⟨p+q+r,?_⟩
  intro k hk
  have last := finish k (by omega)
  simp only [select,switch,d,guardFork,dest] at last
  have first := new k (by omega)
  have middle := branch k (by omega)
  simp only [a,dest] at first middle
  simp only [guardSignal,guardFuel,first.1,first.2,middle.1,middle.2,last.1,last.2,
    Option.bind_eq_bind,Option.bind_some]
  exact ⟨rfl,rfl⟩

end Resumption.Vesper.Session
