namespace Resumption.Vesper.Transfer
open ResumeEquations

def Ready (b : Builder) : Prop := b.error.size = 0 ∧ b.finalized = false

def InRange (id : UInt32) (len : Nat) : Prop :=
  id ≠ invalid ∧ id.toNat < len

theorem ready_iff (b : Builder) (size : b.error.size < 2^64) :
    «Builder::ok» b = true ↔ Ready b := by
  have zero : b.error.size.toUInt64 = 0 ↔ b.error.size = 0 := by
    rw [← UInt64.toNat_inj,show b.error.size.toUInt64.toNat = _ from Nat.mod_eq_of_lt size]
    rfl
  by_cases z : b.error.size.toUInt64 = 0
  · simp only [«Builder::ok»,«$block_Builder::ok_0»,Ready,zero.mp z]
    cases h : b.finalized <;> simp [Id.run,pure,h]
  · simp only [«Builder::ok»,«$block_Builder::ok_0»,beq_eq_false_iff_ne.mpr z,
      Ready,mt zero.mpr z]
    simp [Id.run,pure]

theorem valid_index (i : UInt32) (n : Nat) (fits : n < 2^64) :
    ¬w i ≥ n.toUInt64 ↔ i.toNat < n := by
  change ¬n.toUInt64 ≤ w i ↔ _
  rw [UInt64.le_iff_toNat_le,widen,show n.toUInt64.toNat = n from Nat.mod_eq_of_lt fits]
  omega

theorem accepted_value (b : Builder) (i : UInt32) (small : b.f.vals.size < 2^64)
    (valid : InRange i b.f.vals.size) : «Builder::valid» b i = (true,b) := by
  have lt : ¬w i ≥ «Func::nvalues» b.f := (valid_index i _ small).mpr valid.2
  have present : i ≠ 4294967295 := valid.1
  simp only [«Builder::valid»,«$block_Builder::valid_0»,«$block_Builder::valid_2»,
    beq_eq_false_iff_ne.mpr present,decide_eq_false lt]
  rfl

theorem accepted_block (b : Builder) (i : UInt32) (small : b.f.blocks.size < 2^64)
    (valid : InRange i b.f.blocks.size) : «Builder::valid_block» b i = (true,b) := by
  have lt : ¬w i ≥ «Func::nblocks» b.f := (valid_index i _ small).mpr valid.2
  have present : i ≠ 4294967295 := valid.1
  simp only [«Builder::valid_block»,«$block_Builder::valid_block_0»,«$block_Builder::valid_block_2»,
    beq_eq_false_iff_ne.mpr present,decide_eq_false lt]
  rfl

theorem rejected_value (b : Builder) (i : UInt32) (small : b.f.vals.size < 2^64)
    (bad : ¬ InRange i b.f.vals.size) : («Builder::valid» b i).1 = false := by
  by_cases id : i = 4294967295
  · subst i; rfl
  have ge : w i ≥ «Func::nvalues» b.f := by
    apply Classical.byContradiction
    intro h
    exact bad ⟨id,(valid_index i _ small).mp h⟩
  simp only [«Builder::valid»,«$block_Builder::valid_0»,«$block_Builder::valid_2»,
    beq_eq_false_iff_ne.mpr id,decide_eq_true ge]
  rfl

theorem rejected_block (b : Builder) (i : UInt32) (small : b.f.blocks.size < 2^64)
    (bad : ¬ InRange i b.f.blocks.size) : («Builder::valid_block» b i).1 = false := by
  by_cases id : i = 4294967295
  · subst i; rfl
  have ge : w i ≥ «Func::nblocks» b.f := by
    apply Classical.byContradiction
    intro h
    exact bad ⟨id,(valid_index i _ small).mp h⟩
  simp only [«Builder::valid_block»,«$block_Builder::valid_block_0»,«$block_Builder::valid_block_2»,
    beq_eq_false_iff_ne.mpr id,decide_eq_true ge]
  rfl

abbrev Checks := UInt64 → UInt64 → Builder → I → Bool × Builder

def checksAt (start : Checks) : Nat → Checks
  | 0 => start
  | n+1 => openX1 (checksAt start n)

def checkedArgs (b : Builder) : _root_.List UInt32 → Bool × Builder
  | [] => (true,b)
  | i :: xs =>
    let (ok,b') := «Builder::valid» b i
    if ok then checkedArgs b' xs else (false,b')

-- A projected inout call writes back exactly the selected fields.
theorem valid_frame (b : Builder) (i : UInt32) :
    let out := («Builder::valid» b i).2
    { b with f := out.f, error := out.error } = out := by
  cases id : i == 4294967295 <;> cases bound : decide (w i ≥ «Func::nvalues» b.f) <;>
    simp only [«Builder::valid»,«$block_Builder::valid_0»,«$block_Builder::valid_2»,id,bound] <;> rfl

theorem block_frame (b : Builder) (i : UInt32) :
    let out := («Builder::valid_block» b i).2
    { b with f := out.f, error := out.error } = out := by
  cases id : i == 4294967295 <;> cases bound : decide (w i ≥ «Func::nblocks» b.f) <;>
    simp only [«Builder::valid_block»,«$block_Builder::valid_block_0»,«$block_Builder::valid_block_2»,id,bound] <;> rfl

theorem arguments_frame (b : Builder) (xs : _root_.List UInt32) :
    let out := (checkedArgs b xs).2
    { b with f := out.f, error := out.error } = out := by
  induction xs generalizing b with
  | nil => rfl
  | cons x xs ih =>
    have frame := valid_frame b x
    obtain ⟨⟨ok,next⟩,result⟩ : ∃ r, «Builder::valid» b x = r := ⟨_,rfl⟩
    rw [result] at frame
    dsimp only at frame ⊢
    rw [checkedArgs,result]
    cases ok
    · exact frame
    · have tail := ih next
      dsimp only at tail
      have project (out : Builder) :
          { b with f := out.f, error := out.error } = { next with f := out.f, error := out.error } := by
        rw [← frame]
      exact (project _).trans tail

theorem argument_loop (base : Checks) (vals : I) (count i : UInt64) (b : Builder)
    (rest : _root_.List UInt32) (len : i.toNat + rest.length = count.toNat)
    (contents : ∀ j (h : j < rest.length), vals[i.toNat+j]? = some rest[j]) :
    Stable (fun n => checksAt base n i count b vals)
      (fun n => «$block_Builder::valid_all_1$fuel» n i count b vals)
      (checkedArgs b rest) := by
  induction rest generalizing i b with
  | nil =>
    have no : ¬i < count := by rw [UInt64.lt_iff_toNat_lt]; simp only [List.length_nil] at len; omega
    refine ⟨2,?_⟩
    intro n h
    obtain ⟨m,rfl⟩ : ∃ m, n = m+2 := ⟨n-2,by omega⟩
    simp only [checksAt,openX1,«$block_Builder::valid_all_1$fuel»,decide_eq_false no]
    exact ⟨rfl,rfl⟩
  | cons a rest ih =>
    rw [List.length_cons] at len
    have yes : i < count := by rw [UInt64.lt_iff_toNat_lt]; omega
    have plus : (i+1).toNat = i.toNat+1 := by
      rw [UInt64.toNat_add,show (1:UInt64).toNat = 1 from rfl,Nat.mod_eq_of_lt]
      have mx := count.toNat_lt
      omega
    have head : vals[i.toNat]? = some a := contents 0 (by simp)
    obtain ⟨⟨ok,b'⟩,result⟩ : ∃ r, «Builder::valid» b a = r := ⟨_,rfl⟩
    have unwrap : «Option::unwrap_or» (some a) 4294967295 = a := rfl
    have frame := valid_frame b a
    rw [result] at frame
    dsimp only at frame
    cases ok with
    | false =>
      refine ⟨3,?_⟩
      intro n h
      obtain ⟨m,rfl⟩ : ∃ m, n = m+3 := ⟨n-3,by omega⟩
      rw [checkedArgs,result]
      simp only [checksAt,openX1,«$block_Builder::valid_all_1$fuel»,
        «$block_Builder::valid_all_2$fuel»,decide_eq_true yes,head,unwrap,result,frame]
      exact ⟨rfl,rfl⟩
    | true =>
      obtain ⟨q,run⟩ := ih (i+1) b' (by omega) (by
        intro j h
        rw [plus,Nat.add_assoc,Nat.add_comm 1]
        exact contents (j+1) (by simp [h]))
      refine ⟨q+5,?_⟩
      intro n h
      obtain ⟨m,rfl⟩ : ∃ m, n = m+5 := ⟨n-5,by omega⟩
      rw [checkedArgs,result]
      dsimp only
      rw [checksAt]
      simp only [openX1,«$block_Builder::valid_all_1$fuel»,
        «$block_Builder::valid_all_2$fuel»,«$block_Builder::valid_all_5$fuel»,
        «$block_Builder::valid_all_6$fuel»,«$block_Builder::valid_all_8$fuel»,
        decide_eq_true yes,head,unwrap,result,frame]
      exact ⟨(run (m+4) (by omega)).1,(run m (by omega)).2⟩

theorem all_checked (base : Checks) (vals : I) (b : Builder) (fits : vals.size < 2^64) :
    Stable (fun n => openX (checksAt base n) b vals)
      (fun n => «Builder::valid_all$fuel» n b vals)
      (checkedArgs b vals.toList) := by
  have bound : vals.size.toUInt64.toNat = vals.size := Nat.mod_eq_of_lt fits
  obtain ⟨q,run⟩ := argument_loop base vals vals.size.toUInt64 0 b vals.toList
    (by simp [bound]) (by intro j h; simp at h; simp [h])
  refine ⟨q+2,?_⟩
  intro n h
  obtain ⟨m,rfl⟩ : ∃ m, n = m+2 := ⟨n-2,by omega⟩
  exact ⟨(run (m+2) (by omega)).1,(run m (by omega)).2⟩

theorem arguments_iff (b : Builder) (small : b.f.vals.size < 2^64) (xs : _root_.List UInt32) :
    ((checkedArgs b xs).1 = true ↔ ∀ i ∈ xs, InRange i b.f.vals.size) ∧
    ((checkedArgs b xs).1 = true → (checkedArgs b xs).2 = b) := by
  induction xs with
  | nil => simp [checkedArgs]
  | cons i xs ih =>
    by_cases good : InRange i b.f.vals.size
    · simp only [checkedArgs,accepted_value b i small good,↓reduceIte,List.forall_mem_cons]
      simpa only [good,true_and] using ih
    · have no := rejected_value b i small good
      simp [checkedArgs,no,good]

def jumpChecks (b : Builder) (block : UInt32) (values : I) (check : Checks) (n : Nat) :=
  «Builder::ok» b && («Builder::valid_block» b block).1 &&
    (openX (checksAt check n) b values).1

noncomputable def checkReport (b : Builder) (block : UInt32) (values : I) (n : Nat) : Option Bool :=
  if !«Builder::ok» b || !(«Builder::valid_block» b block).1 then some false
  else Option.map Prod.fst («Builder::valid_all$fuel» n b values)

structure Small (b : Builder) : Prop where
  errors : b.error.size < 2^64
  blocks : b.f.blocks.size < 2^64
  vals : b.f.vals.size < 2^64

theorem jump_checked (b : Builder) (small : Small b) (block : UInt32) (values : I)
    (fits : values.size < 2^64) (base : Checks) :
    ∃ result, Stable (jumpChecks b block values base) (checkReport b block values) result ∧
      (result = true ↔ Ready b ∧ InRange block b.f.blocks.size ∧
        ∀ i ∈ values.toList, InRange i b.f.vals.size) := by
  obtain ⟨q,run⟩ := all_checked base values b fits
  have blockOK : («Builder::valid_block» b block).1 = true ↔ InRange block b.f.blocks.size := by
    by_cases good : InRange block b.f.blocks.size
    · rw [accepted_block b _ small.blocks good]
      simp [good]
    · rw [rejected_block b _ small.blocks good]
      simp [good]
  refine ⟨«Builder::ok» b && («Builder::valid_block» b block).1 &&
      (checkedArgs b values.toList).1,⟨q,?_⟩,?_⟩
  · intro n h
    simp only [jumpChecks,checkReport,(run n h).1,(run n h).2]
    cases «Builder::ok» b <;> cases («Builder::valid_block» b block).1 <;> exact ⟨trivial,rfl⟩
  · simp only [Bool.and_eq_true,blockOK,(arguments_iff b small.vals values.toList).1,
      ready_iff b small.errors,and_assoc]

abbrev Declare := UInt32 → Ssa → Unit × Ssa

def extendSsa (ssa : Ssa) :=
  { ssa with
    preds := ssa.preds.push no_list
    undef := ssa.undef.push no_list
    sealed := ssa.sealed.push false
    single := ssa.single.push invalid
    stamp := ssa.stamp.push 0 }

theorem declared (ssa : Ssa) (id : UInt32) (done : ssa.preds.size.toUInt64 > w id)
    (base : Declare) (k : Nat) :
    openT1 base id ssa = ((),ssa) ∧
    «$block_Ssa::declare_block_1$fuel» (k+3) id ssa = some ((),ssa) := by
  constructor
  · simp only [openT1,decide_eq_true done]
    rfl
  · simp only [«$block_Ssa::declare_block_1$fuel»,decide_eq_true done]
    rfl

theorem declare_step (ssa : Ssa) (id : UInt32) (more : ¬ssa.preds.size.toUInt64 > w id)
    (base : Declare) (k : Nat) :
    openT1 base id ssa = base id (extendSsa ssa) ∧
    «$block_Ssa::declare_block_1$fuel» (m := Option) (k+3) id ssa =
      «$block_Ssa::declare_block_1$fuel» k id (extendSsa ssa) := by
  constructor
  · simp only [openT1,decide_eq_false more]
    rfl
  · simp only [«$block_Ssa::declare_block_1$fuel»,decide_eq_false more]
    rfl

theorem declare_one (ssa : Ssa) (id : UInt32) (sync : ssa.preds.size = id.toNat)
    (base : Declare) (k : Nat) :
    openT (openT1 (openT1 base)) ssa id = ((),extendSsa ssa) ∧
    «Ssa::declare_block$fuel» (k+8) ssa id = some ((),extendSsa ssa) := by
  have mx := id.toNat_lt
  have more : ¬ssa.preds.size.toUInt64 > w id := by
    rw [GT.gt,UInt64.lt_iff_toNat_lt,widen,sync]
    have same : id.toNat.toUInt64.toNat = id.toNat := Nat.mod_eq_of_lt (by omega)
    omega
  have done : (ssa.preds.push no_list).size.toUInt64 > w id := by
    rw [GT.gt,UInt64.lt_iff_toNat_lt,widen,Array.size_push,sync]
    rw [show (id.toNat+1).toUInt64.toNat = id.toNat+1 from Nat.mod_eq_of_lt (by omega)]
    omega
  have first := declare_step ssa id more (openT1 base) (k+3)
  have second := declared (extendSsa ssa) id done base k
  exact ⟨first.1.trans second.1,first.2.trans second.2⟩

structure Prepared (b : Builder) : Prop where
  ready : Ready b
  space : Space b.f
  sync : b.ssa.preds.size = b.f.blocks.size

def created (b : Builder) : Builder :=
  { b with f := fresh b.f, ssa := extendSsa b.ssa }

theorem no_error (b : Builder) (ready : Ready b) : «Builder::ok» b = true :=
  (ready_iff b (by rw [ready.1]; decide)).mpr ready

-- Depth through the raw builder and the two SSA declaration passes.
abbrev blockDepth : Nat := 12

theorem create_empty (b : Builder) (ok : Ready b) (id : (blockId b.f).toNat = b.f.blocks.size)
    (sync : b.ssa.preds.size = b.f.blocks.size) (base : Declare) (k : Nat) :
    openZ (openT (openT1 (openT1 base))) b = (blockId b.f,created b) ∧
    «Builder::create_block$fuel» (k+blockDepth) b = some (blockId b.f,created b) := by
  unfold blockDepth
  have made : «Func::make_block» b.f = (blockId b.f,fresh b.f) := rfl
  have next := declare_one b.ssa (blockId b.f) (sync.trans id.symm) base k
  constructor
  · simp only [openZ,no_error b ok,made,next.1]
    rfl
  · simp only [«Builder::create_block$fuel»,«$block_Builder::create_block_0$fuel»,
      «$block_Builder::create_block_2$fuel»,«$block_Builder::create_block_3$fuel»,
      no_error b ok,made,next.2]
    rfl

theorem create (b : Builder) (p : Prepared b) (base : Declare) (k : Nat) :
    openZ (openT (openT1 (openT1 base))) b = (blockId b.f,created b) ∧
    «Builder::create_block$fuel» (k+blockDepth) b = some (blockId b.f,created b) := by
  exact create_empty b p.ready (fresh_ids b.f p.space).2.1 p.sync base k

theorem append (b : Builder) (ready : Ready b) (block ty id : UInt32)
    (small : b.f.blocks.size < 2^64) (valid : InRange block b.f.blocks.size)
    (base : Relocate) (k : Nat) (after : Func)
    (exec : openP base b.f block ty = (id,after))
    (fuel : «Func::append_param$fuel» k b.f block ty = some (id,after)) :
    openY (openP base) b block ty = (id,{ b with f := after }) ∧
    «Builder::append_block_param$fuel» (k+6) b block ty = some (id,{ b with f := after }) := by
  have checked := accepted_block b block small valid
  constructor
  · simp only [openY,no_error _ ready,checked,exec]
    rfl
  · simp only [«Builder::append_block_param$fuel»,«$block_Builder::append_block_param_0$fuel»,
      «$block_Builder::append_block_param_2$fuel»,«$block_Builder::append_block_param_3$fuel»,
      «$block_Builder::append_block_param_5$fuel»,«$block_Builder::append_block_param_6$fuel»,
      no_error _ ready,checked,fuel]
    rfl

theorem allocated_range (f : Func) (ok : Space f) :
    InRange (blockId f) (f.blocks.size+1) ∧ f.blocks.size+1 < 2^64 := by
  have h := (fresh_ids f ok).2.1
  have n := ok.blocks
  refine ⟨⟨?_,by omega⟩,by omega⟩
  intro bad
  rw [bad] at h
  change 4294967295 = f.blocks.size at h
  omega

def preparedPair (b : Builder) (ty word : UInt32) :=
  { b with f := pair b.f ty word, ssa := extendSsa b.ssa }

def builderPair (b : Builder) (ty word : UInt32) (ssa : Declare) (base : Relocate) :=
  let (entry,b) := openZ (openT (openT1 (openT1 ssa))) b
  let (v,b) := openY (openP base) b entry ty
  let (s,b) := openY (openP base) b entry word
  (entry,v,s,b)

noncomputable def builderFuel (b : Builder) (ty word : UInt32) (k : Nat) :
    Option (UInt32 × UInt32 × UInt32 × Builder) := do
  let (entry,b) ← «Builder::create_block$fuel» k b
  let (v,b) ← «Builder::append_block_param$fuel» k b entry ty
  let (s,b) ← «Builder::append_block_param$fuel» k b entry word
  return (entry,v,s,b)

theorem builder_pair (b : Builder) (p : Prepared b) (ty word : UInt32)
    (ssa : Declare) (base : Relocate) (k : Nat) :
    builderPair b ty word ssa base =
      (blockId b.f,answerId b.f,cursorId b.f,preparedPair b ty word) ∧
    builderFuel b ty word (k+12) =
      some (blockId b.f,answerId b.f,cursorId b.f,preparedPair b ty word) := by
  have start := create b p ssa k
  obtain ⟨range,bound⟩ := allocated_range b.f p.space
  have freshArgs : (created b).f.blocks.size = b.f.blocks.size+1 := Array.size_push _
  have one := fresh_first b.f p.space ty base (k+2)
  have two := fresh_second b.f p.space ty word base k
  let b' := { created b with f := first b.f ty }
  have firstArgs : b'.f.blocks.size = b.f.blocks.size+1 := Array.size_push _
  have fst := append (created b) p.ready (blockId b.f) ty (answerId b.f)
    (by rw [freshArgs]; exact bound) (by rw [freshArgs]; exact range)
    base (k+6) (first b.f ty) one.1 one.2
  have snd := append b' p.ready (blockId b.f) word (cursorId b.f)
    (by rw [firstArgs]; exact bound) (by rw [firstArgs]; exact range)
    base (k+6) (pair b.f ty word) two.1 two.2
  constructor
  · simp only [builderPair,start.1,fst.1]
    change (_,_,(openY (openP base) b' (blockId b.f) word)) = _
    rw [snd.1]
    rfl
  · simp only [builderFuel,start.2,fst.2,Option.bind_eq_bind,Option.bind_some]
    change («Builder::append_block_param$fuel» (m := Option) (k+12) b' (blockId b.f) word >>=
      fun (s,b'') => some (blockId b.f,answerId b.f,s,b'')) = _
    rw [show k+12 = k+6+6 from rfl,snd.2]
    rfl

theorem live_range (f : Func) (ok : Space f) (g : Func) (ty word : UInt32)
    (live : Intact f ty word g) : InRange (blockId f) g.blocks.size := by
  obtain ⟨row,atRow,_⟩ := live.block
  refine ⟨(allocated_range f ok).1.1,?_⟩
  rw [(fresh_ids f ok).2.1]
  exact (Array.getElem?_eq_some_iff.mp atRow).choose

theorem builder_param (b : Builder) (ready : Ready b) (small : b.f.blocks.size < 2^64)
    (block i id : UInt32) (valid : InRange block b.f.blocks.size)
    (present : «Func::param» b.f block i = id) (existsId : id ≠ invalid) :
    «Builder::block_param» b block i = (id,b) := by
  have good : id ≠ 4294967295 := existsId
  simp only [«Builder::block_param»,«$block_Builder::block_param_0»,«$block_Builder::block_param_2»,
    «$block_Builder::block_param_3»,«$block_Builder::block_param_5»,«$block_Builder::block_param_6»,
    no_error _ ready,accepted_block b _ small valid,present,beq_eq_false_iff_ne.mpr good]
  rfl

theorem builder_read (f : Func) (ok : Space f) (b : Builder) (ready : Ready b)
    (small : b.f.blocks.size < 2^64) (ty word : UInt32)
    (live : Intact f ty word b.f) :
    «Builder::block_param» b (blockId f) 0 = (answerId f,b) ∧
    «Builder::block_param» b (blockId f) 1 = (cursorId f,b) := by
  have range := live_range f ok b.f ty word live
  obtain ⟨_,a,c,_⟩ := parameters f b.f ok ty word live
  obtain ⟨_,_,first,second,_⟩ := fresh_ids f ok
  have space := ok.vals
  refine ⟨builder_param b ready small _ _ _ range a ?_,builder_param b ready small _ _ _ range c ?_⟩
  · intro bad
    rw [bad] at first
    change 4294967295 = f.vals.size at first
    omega
  · intro bad
    rw [bad] at second
    change 4294967295 = f.vals.size+1 at second
    omega

theorem checked_jump (f : Func) (ok : Space f) (b : Builder) (ready : Ready b)
    (small : Small b) (ty word : UInt32) (live : Intact f ty word b.f)
    (v s : UInt32) (first : InRange v b.f.vals.size) (second : InRange s b.f.vals.size)
    (base : Checks) :
    Stable (jumpChecks b (blockId f) #[v,s] base) (checkReport b (blockId f) #[v,s]) true := by
  obtain ⟨result,stable,iff⟩ := jump_checked b small (blockId f) #[v,s]
    (by change 2 < 2^64; decide) base
  rw [iff.mpr ⟨ready,live_range f ok _ ty word live,by simp [first,second]⟩] at stable
  exact stable

end Resumption.Vesper.Transfer

namespace Vesper.ArenaCorrespondence
open HandlerGrades Resumption.Vesper.Transfer
open Resumption.Vesper («Builder::block_param» Builder)

-- The nested clause changes the current builder. Its environment supplies
-- the two typed SSA values and preserves the continuation's rows.
structure BuilderSite (r : ArenaRequest) where
  p : BlockSite r
  before : Builder
  after : Builder
  beforeFunc : before.f = p.before
  afterFunc : after.f = p.site.route.f
  prepared : Prepared before
  ready : Ready after
  small : Small after
  first : InRange p.site.route.resultId after.f.vals.size
  second : InRange p.site.route.stateId after.f.vals.size
  declare : Declare
  validate : Checks

def returnedFrame (b : Builder) (frame : UInt32 × UInt32 × UInt32 × Builder) : EntryData :=
  (frame.1,frame.2.1,(«Builder::block_param» b frame.1 1).1,frame.2.2.2.f)

def guardedStep (r : ArenaRequest) (g : BuilderSite r) (n : Nat) : Option Reply :=
  let site := g.p.site
  let frame := builderPair g.before g.p.resultType g.p.stateType g.declare g.p.base
  if jumpChecks g.after frame.1 #[site.route.resultId,site.route.stateId] g.validate n then
    returnVia r.cursor (returnedFrame g.after frame)
      ((lower site.route site.seed n).map (enter site.read))
  else none

noncomputable def guardedReport (r : ArenaRequest) (g : BuilderSite r) (n : Nat) :
    Option (Option Reply) := do
  let site := g.p.site
  let frame ← builderFuel g.before g.p.resultType g.p.stateType n
  let ok ← checkReport g.after frame.1 #[site.route.resultId,site.route.stateId] n
  if !ok then return none
  let data ← report site.route n
  return returnVia r.cursor (returnedFrame g.after frame) (data.map (enter site.read))

theorem guarded_link (r : ArenaRequest) (g : BuilderSite r) (caller : Caller) :
    Stable (guardedStep r g) (guardedReport r g)
      (callLinked r.cursor r.bytes r.limit r.alignment caller) := by
  have live : Intact g.p.before g.p.resultType g.p.stateType g.after.f := by
    rw [g.afterFunc]
    exact g.p.live
  have cursor := (builder_read g.p.before g.p.space g.after g.ready g.small.blocks _ _ live).2
  obtain ⟨q,valid⟩ := checked_jump _ g.p.space g.after g.ready g.small _ _ live
    _ _ g.first g.second g.validate
  obtain ⟨v,step⟩ := (parameter_link r g.p caller).1
  refine ⟨max q v + 12,?_⟩
  intro n h
  obtain ⟨k,rfl⟩ : ∃ k, n = k+12 := ⟨n-12,by omega⟩
  have create := builder_pair g.before g.prepared g.p.resultType g.p.stateType g.declare g.p.base k
  rw [g.beforeFunc] at create
  have check := valid (k+12) (by omega)
  have eq := step (k+12) (by omega)
  have frame := fresh_pair g.p.before g.p.space g.p.resultType g.p.stateType g.p.base (k+6)
  simp only [jumpAt,jumpReport,frame.1,show k+12 = k+6+6 from rfl,frame.2,
    Option.bind_eq_bind,Option.bind_some] at eq
  simp only [guardedStep,guardedReport,create.1,create.2,returnedFrame,cursor,
    check.1,check.2,Option.bind_eq_bind,Option.bind_some,↓reduceIte]
  exact eq

abbrev BuilderSites := List UInt64 → (r : ArenaRequest) → BuilderSite r

def checkedSteps (sites : BuilderSites) (k : Nat) : Edge :=
  fun h r => some (guardedStep r (sites h r) k)

noncomputable def checkedReports (sites : BuilderSites) (k : Nat) : Edge :=
  fun h r => guardedReport r (sites h r) k

theorem guarded_total (s : Scope) (sites : BuilderSites) (callers : List UInt64 → Caller)
    (history : List UInt64) (p : UInt64) (jobs : Schedule Program) :
    ∃ bs last value bound,
      ((∃ body, Selected s p jobs bs last body ∧
        value = charge (bs.map fun b => b.work.toNat).sum
          (viaPrelude (arena s.limit.toNat) body (finish (arena s.limit.toNat)) last.toNat)) ∨
      (∃ denied, FirstRefusal s p jobs bs last denied ∧
        value = (⟨(.value s.limit.toNat,last.toNat),(bs.map fun b => b.work.toNat).sum⟩ : Result))) ∧
      linkedRun s callers history p jobs = some value ∧
      ∀ k ≥ bound,
        routed s (checkedSteps sites k) history p jobs = some (some value) ∧
        routed s (checkedReports sites k) history p jobs = some (some value) := by
  obtain ⟨a,left⟩ := routed_agree s callers (checkedSteps sites) (by
    intro h r
    obtain ⟨q,run⟩ := guarded_link r (sites h r) (callers h)
    exact ⟨q,fun k ok => congrArg some (run k ok).1⟩) history p jobs
  obtain ⟨b,right⟩ := routed_agree s callers (checkedReports sites) (by
    intro h r
    obtain ⟨q,run⟩ := guarded_link r (sites h r) (callers h)
    exact ⟨q,fun k ok => (run k ok).2⟩) history p jobs
  obtain ⟨bs,last,value,_,out,eq,_⟩ :=
    blocks_total s (fun h r => (sites h r).p) callers history p jobs
  rw [eq] at left right
  exact ⟨bs,last,value,max a b,out,eq,fun k h => ⟨left k (by omega),right k (by omega)⟩⟩

end Vesper.ArenaCorrespondence
