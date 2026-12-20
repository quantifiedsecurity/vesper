namespace Resumption.Vesper.Transfer
open ResumeEquations

abbrev equalityTag : UInt64 := 1
abbrev withinTag : UInt64 := 8

theorem emitter_condition :
    cc_of equalityTag = GuardOp.equal.code ∧ cc_of withinTag = GuardOp.within.code := ⟨rfl,rfl⟩

structure Fork where
  condition : UInt32
  yes : UInt32
  positive : I
  no : UInt32
  negative : I

structure Fork.Checked (d : Fork) (b : Builder) : Prop where
  valid : InRange d.condition b.f.vals.size
  yes : InRange d.yes b.f.blocks.size
  no : InRange d.no b.f.blocks.size
  left : d.positive.size < 2^64
  right : d.negative.size < 2^64
  positive : ∀ v ∈ d.positive.toList, InRange v b.f.vals.size
  negative : ∀ v ∈ d.negative.toList, InRange v b.f.vals.size

theorem push_frame (f : Func) (args : I) (block : UInt32) (vals : I) :
    let out := (push (packed f args).2 block vals).2
    { f with args := out.args, dests := out.dests } = out := rfl

def Fork.first (d : Fork) (b : Builder) := (packed b.f #[d.condition]).2
def Fork.second (d : Fork) (b : Builder) := (push (d.first b) d.yes d.positive).2
def Fork.pending (d : Fork) (b : Builder) := { b with f := (push (d.second b) d.no d.negative).2 }

def branchRow (a dest : UInt32) :=
  { row brifCat 0 0 with a0 := a, an := 1, d0 := dest, dn := 2 }

def forkRow (b : Builder) := branchRow (n32 b.f.args.size.toUInt64) (n32 b.f.dests.size.toUInt64)

def forkExec (s : ArithmeticSeeds) (b : Builder) (d : Fork) (k : Nat) (build : Build) :=
  let pack := openA (args s.operands k)
  openQ (openX (checksAt s.checks k)) pack (openD pack) build b d.condition d.yes d.positive d.no d.negative

noncomputable def forkFuel (b : Builder) (d : Fork) (k : Nat) : Option (Unit × Builder) :=
  «Builder::brif$fuel» k b d.condition d.yes d.positive d.no d.negative

theorem forward_branch (s : ArithmeticSeeds) (b : Builder) (small : Small b) (ready : Ready b)
    (d : Fork) (ok : d.Checked b) :
    ∃ q, ∀ k ≥ q,
      (∀ build, forkExec s b d k build = ((),(build (d.pending b) (forkRow b) #[]).2)) ∧
      forkFuel b d (k+14) =
        Option.map (fun built => ((),built.2)) («Builder::build$fuel» k (d.pending b) (forkRow b) #[]) := by
  obtain ⟨q,c⟩ := all_checked s.checks d.positive b ok.left
  obtain ⟨p,e⟩ := all_checked s.checks d.negative b ok.right
  have valid (values : I) (good : ∀ v ∈ values.toList, InRange v b.f.vals.size) :
      checkedArgs b values.toList = (true,b) := by
    have accepted := arguments_iff b small.vals values.toList
    exact Prod.ext (accepted.1.mpr good) (accepted.2 (accepted.1.mpr good))
  rw [valid _ ok.positive] at c
  rw [valid _ ok.negative] at e
  obtain ⟨r,guard⟩ := pack_exact s.operands b.f #[d.condition] (by change 1 < 2^64; decide)
  obtain ⟨u,yes⟩ := dest_exact s.operands (d.first b) d.yes d.positive ok.left
  obtain ⟨v,no⟩ := dest_exact s.operands (d.second b) d.no d.negative ok.right
  refine ⟨max (max q p) (max r (max u v)),?_⟩
  intro k h
  have predicate := accepted_value b d.condition small.vals ok.valid
  have left := accepted_block b d.yes small.blocks ok.yes
  have right := accepted_block b d.no small.blocks ok.no
  have one : single d.condition = #[d.condition] := rfl
  constructor
  · intro build
    have first := (yes k (by omega)).1
    have second := (no k (by omega)).1
    simp only [Fork.second,Fork.first] at first second
    simp (config := { implicitDefEqProofs := false }) only [forkExec,openQ,no_error _ ready,predicate,left,right,(c k (by omega)).1,
      (e k (by omega)).1,one,(guard k (by omega)).1,packed_frame,push_frame,first,second]
    rfl
  · have first := (yes k (by omega)).2
    have second := (no k (by omega)).2
    simp only [Fork.second,Fork.first] at first second
    simp (config := { implicitDefEqProofs := false }) only [forkFuel,«Builder::brif$fuel»,«$block_Builder::brif_0$fuel»,«$block_Builder::brif_2$fuel»,
      «$block_Builder::brif_3$fuel»,«$block_Builder::brif_5$fuel»,«$block_Builder::brif_6$fuel»,
      «$block_Builder::brif_8$fuel»,«$block_Builder::brif_9$fuel»,«$block_Builder::brif_11$fuel»,
      «$block_Builder::brif_12$fuel»,«$block_Builder::brif_15$fuel»,«$block_Builder::brif_16$fuel»,
      «$block_Builder::brif_18$fuel»,«$block_Builder::brif_19$fuel»,no_error _ ready,predicate,left,right,
      (c (k+4) (by omega)).2,(e (k+3) (by omega)).2,one,(guard k (by omega)).2,packed_frame,push_frame,first,second,
      Option.bind_eq_bind,Option.bind_some]
    change Option.bind («Builder::build$fuel» k (d.pending b) (forkRow b) #[]) (fun built => some ((),built.2)) = _
    cases «Builder::build$fuel» (m := Option) k (d.pending b) (forkRow b) #[] <;> rfl

def branchMake (b : Builder) (a d : UInt32) := «Func::make_inst» b.f (branchRow a d)

def branchLayout (b : Builder) (a d : UInt32) :=
  let (i,f) := branchMake b a d
  let placed := («Func::append_inst» (noResults f i) i b.position).2
  if b.srcloc != invalid then («Func::set_srcloc» placed i b.srcloc).2 else placed

def branchDest (b : Builder) (a d id : UInt32) := («Func::dest» (branchLayout b a d) id).block

theorem register_pair_frame (s : Ssa) (yes no i : UInt32) :
    let out := register (register s yes i) no i
    { s with
      preds := out.preds
      pred_pool := out.pred_pool
      sealed := out.sealed
      single := out.single
      stamp := out.stamp
      undef := out.undef } = out := by
  dsimp only
  refine Eq.trans ?_ (register_frame (register s yes i) no i)
  generalize register (register s yes i) no i = out
  rw [← register_frame s yes i]

def recordBoth (s : Ssa) (yes no i : UInt32) :=
  let first := register s yes i
  if yes != no then register first no i else first

def branchRecorded (b : Builder) (a d : UInt32) :=
  { b with
    f := branchLayout b a d
    ssa := recordBoth b.ssa (branchDest b a d d) (branchDest b a d (d+1)) (branchMake b a d).1 }

def emitBranch (b : Builder) (a d : UInt32) : UInt32 × Builder :=
  let i := (branchMake b a d).1
  (i,{ markAt (branchRecorded b a d) b.position filledStatus with last := i })

theorem branch_run (b next : Builder) (a d : UInt32) (s : BuildSeeds) (k : Nat)
    (entered : openH (openF (updateAt s.status k)) b = (true,next))
    (pred : openC (openT (initAt s.blocks k)) (openL (moveAt s.preds k)) next.ssa
        (branchDest next a d d) (branchMake next a d).1 =
        ((),register next.ssa (branchDest next a d d) (branchMake next a d).1))
    (again : openC (openT (initAt s.blocks k)) (openL (moveAt s.preds k))
        (register next.ssa (branchDest next a d d) (branchMake next a d).1)
        (branchDest next a d (d+1)) (branchMake next a d).1 =
        ((),register (register next.ssa (branchDest next a d d) (branchMake next a d).1)
          (branchDest next a d (d+1)) (branchMake next a d).1))
    (marked : openF (updateAt s.status k) (branchRecorded next a d) next.position filledStatus =
        ((),markAt (branchRecorded next a d) next.position filledStatus)) :
    actualBuild s k b (branchRow a d) #[] = emitBranch next a d := by
  have empty := (no_results (branchMake next a d).2 (branchMake next a d).1 s.results k).1
  have term : is_terminator brifCat = true := by decide
  have cat : (branchRow a d).cat = brifCat := rfl
  have field : (branchRow a d).d0 = d := rfl
  have skip : (brifCat == 35) = false := by decide
  have yes : (brifCat == 36) = true := by decide
  cases same : (branchDest next a d d != branchDest next a d (d+1)) <;>
    simp only [branchRecorded,recordBoth,same,Bool.false_eq_true,ite_false,ite_true] at marked ⊢ <;>
    cases loc : next.srcloc != invalid <;>
    simp only [branchDest,branchLayout,branchMake,loc,filledStatus,Bool.false_eq_true,ite_false,ite_true]
      at pred again marked same <;>
    simp only [branchMake] at empty <;>
    simp only [invalid,«$block_invalid_0»,Id.run,pure] at loc <;>
    simp (config := { implicitDefEqProofs := false }) only [actualBuild,openB,entered,Bool.not_true,make_inst_frame,empty,loc,cat,field,skip,yes,term,pred,same,again,register_frame,register_pair_frame,marked,
      Bool.false_eq_true,ite_false,ite_true]
  all_goals
    simp only [emitBranch,branchRecorded,recordBoth,branchDest,branchLayout,branchMake,invalid,
      «$block_invalid_0»,Id.run,pure,loc]
    simp only [same,Bool.false_eq_true,ite_false,ite_true]
    conv => rhs; rw [← mark_frame]


theorem branch_fuel (b next : Builder) (a d : UInt32) (s : BuildSeeds) (k : Nat)
    (entered : «Builder::ensure_inserted_block$fuel» (k+12) b = some (true,next))
    (pred : «Ssa::declare_block_predecessor$fuel» (k+6) next.ssa
        (branchDest next a d d) (branchMake next a d).1 =
        some ((),register next.ssa (branchDest next a d d) (branchMake next a d).1))
    (again : «Ssa::declare_block_predecessor$fuel» (k+5)
        (register next.ssa (branchDest next a d d) (branchMake next a d).1)
        (branchDest next a d (d+1)) (branchMake next a d).1 =
        some ((),register (register next.ssa (branchDest next a d d) (branchMake next a d).1)
          (branchDest next a d (d+1)) (branchMake next a d).1))
    (marked : «Builder::set_status$fuel» (k+1) (branchRecorded next a d) next.position filledStatus =
        some ((),markAt (branchRecorded next a d) next.position filledStatus)) :
    «Builder::build$fuel» (k+14) b (branchRow a d) #[] = some (emitBranch next a d) := by
  have empty := (no_results (branchMake next a d).2 (branchMake next a d).1 s.results (k+6)).2
  have term : is_terminator brifCat = true := by decide
  have cat : (branchRow a d).cat = brifCat := rfl
  have field : (branchRow a d).d0 = d := rfl
  have skip : (brifCat == 35) = false := by decide
  have yes : (brifCat == 36) = true := by decide
  cases same : (branchDest next a d d != branchDest next a d (d+1)) <;>
    simp only [branchRecorded,recordBoth,same,Bool.false_eq_true,ite_false,ite_true] at marked ⊢ <;>
    cases loc : next.srcloc != invalid <;>
    simp only [branchDest,branchLayout,branchMake,loc,filledStatus,Bool.false_eq_true,ite_false,ite_true]
      at pred again marked same <;>
    simp only [branchMake] at empty <;>
    simp only [invalid,«$block_invalid_0»,Id.run,pure] at loc <;>
    simp (config := { implicitDefEqProofs := false }) only [«Builder::build$fuel»,«$block_Builder::build_0$fuel»,«$block_Builder::build_2$fuel»,
      «$block_Builder::build_3$fuel»,«$block_Builder::build_5$fuel»,«$block_Builder::build_6$fuel»,
      «$block_Builder::build_7$fuel»,«$block_Builder::build_9$fuel»,«$block_Builder::build_11$fuel»,
      «$block_Builder::build_14$fuel»,«$block_Builder::build_15$fuel»,«$block_Builder::build_16$fuel»,
      «$block_Builder::build_13$fuel»,«$block_Builder::build_10$fuel»,«$block_Builder::build_34$fuel»,
      «$block_Builder::build_36$fuel»,Option.bind_eq_bind,Option.bind_some,entered,
      Bool.not_true,make_inst_frame,empty,loc,cat,field,skip,yes,term,pred,same,again,register_frame,register_pair_frame,marked,
      Bool.false_eq_true,ite_false,ite_true]
  all_goals
    simp only [emitBranch,branchRecorded,recordBoth,branchDest,branchLayout,branchMake,invalid,
      «$block_invalid_0»,Id.run,pure,loc]
    simp only [same,Bool.false_eq_true,ite_false,ite_true]
    conv => rhs; rw [← mark_frame]


theorem register_size (s : Ssa) (id i : UInt32) (small : s.preds.size < 2^64) :
    (register s id i).preds.size < 2^64 := by
  have len (n : Nat) (t : Ssa) : (expand t n).preds.size = t.preds.size+n := by
    induction n generalizing t with
    | zero => rfl
    | succ n ih =>
      rw [expand,ih,show (extendSsa t).preds.size = t.preds.size+1 from Array.size_push _]
      omega
  have := id.toNat_lt
  simp only [register,Array.size_setIfInBounds,prepare,len]
  omega

theorem branch_build (b : Builder) (ok : Writable b) (small : b.ssa.preds.size < 2^64)
    (a d : UInt32) (s : BuildSeeds) :
    Stable (fun k => actualBuild s k b (branchRow a d) #[])
      (fun k => «Builder::build$fuel» k b (branchRow a d) #[]) (emitBranch (ensure b) a d) := by
  have fits : (ensure b).status.size < 2^64 := by
    unfold ensure
    split
    · apply marked_size
      unfold inserted
      split <;> exact ok.fits
    · exact ok.fits
  have preds : (ensure b).ssa.preds.size < 2^64 := by
    unfold ensure
    split
    · rw [markAt,(mark_fields _ _ _ _).2.1]
      unfold inserted
      split <;> exact small
    · exact small
  let i := (branchMake (ensure b) a d).1
  let yes := branchDest (ensure b) a d d
  let no := branchDest (ensure b) a d (d+1)
  obtain ⟨q,run⟩ := ensure_layout b ok s.status
  obtain ⟨p,prev⟩ := predecessor (ensure b).ssa yes i s.blocks s.preds preds
  obtain ⟨r,again⟩ := predecessor (register (ensure b).ssa yes i) no i s.blocks s.preds
    (register_size _ _ _ preds)
  obtain ⟨u,write⟩ := set_status (branchRecorded (ensure b) a d) (ensure b).position filledStatus s.status fits
  refine ⟨max q (max p (max r u))+14,?_⟩
  intro k h
  obtain ⟨m,rfl⟩ : ∃ m, k = m+14 := ⟨k-14,by omega⟩
  exact ⟨branch_run _ _ _ _ _ _ (run (m+14) (by omega)).1 (prev (m+14) (by omega)).1
    (again (m+14) (by omega)).1 (write (m+14) (by omega)).1,
    branch_fuel _ _ _ _ s _ (run (m+12) (by omega)).2 (prev (m+6) (by omega)).2
      (again (m+5) (by omega)).2 (write (m+1) (by omega)).2⟩

def branchAt (s : ArithmeticSeeds) (b : Builder) (d : Fork) (k : Nat) :=
  forkExec s b d k (actualBuild s.build k)

def forked (b : Builder) (d : Fork) :=
  (emitBranch (ensure (d.pending b)) (n32 b.f.args.size.toUInt64) (n32 b.f.dests.size.toUInt64)).2

theorem branch_exact (s : ArithmeticSeeds) (b : Builder) (small : Small b) (ready : Ready b)
    (writable : Writable b) (preds : b.ssa.preds.size < 2^64) (d : Fork) (ok : d.Checked b) :
    Stable (branchAt s b d) (forkFuel b d) ((),forked b d) := by
  obtain ⟨q,run⟩ := forward_branch s b small ready d ok
  have write : Writable (d.pending b) := ⟨writable.position,writable.openBlock,writable.fits⟩
  obtain ⟨p,build⟩ := branch_build _ write preds (n32 b.f.args.size.toUInt64)
    (n32 b.f.dests.size.toUInt64) s.build
  dsimp only at build
  refine ⟨max q p+14,?_⟩
  intro k h
  obtain ⟨m,rfl⟩ : ∃ m, k = m+14 := ⟨k-14,by omega⟩
  constructor
  · rw [branchAt,(run (m+14) (by omega)).1,forkRow,(build (m+14) (by omega)).1]
    rfl
  · rw [(run m (by omega)).2,forkRow,(build m (by omega)).2]
    rfl

theorem branch_placed (b : Builder) (a d : UInt32) (small : b.f.insts.size < invalid.toNat)
    (inside : b.position.toNat < b.f.blocks.size) :
    let f := branchLayout b a d
    let i := (branchMake b a d).1
    let data := «Func::inst» f i
    Kept b.f f ∧ i.toNat = b.f.insts.size ∧ i ≠ invalid ∧ f.insts.size = b.f.insts.size+1 ∧
      («Func::blk» f b.position).last = i ∧ data.cat = brifCat ∧ data.d0 = d ∧ data.dn = 2 ∧
      data.a0 = a ∧ data.an = 1 ∧
      data.rn = 0 ∧ data.block = b.position := by
  let i := (branchMake b a d).1
  let f := (branchMake b a d).2
  have size : f.insts.size = b.f.insts.size+1 := Array.size_push _
  have fresh : i.toNat = b.f.insts.size := narrow _ (Nat.lt_trans small invalid.toNat_lt)
  have present : i ≠ invalid := by intro h; rw [h] at fresh; omega
  have ok : i.toNat < f.insts.size := by omega
  have saved : «Func::inst» f i = branchRow a d := by
    have rows : f.insts = b.f.insts.push (branchRow a d) := rfl
    simp only [«Func::inst»,«$block_Func::inst_0»,widen,fresh,rows,Array.getElem?_push_size]
    rfl
  let g := noResults f i
  have init := put_inst_reads f i { «Func::inst» f i with r0 := n32 f.results.size.toUInt64, rn := 0 } ok
  have count : g.insts.size = f.insts.size := init.2
  have initial : «Func::inst» g i = { branchRow a d with r0 := n32 f.results.size.toUInt64, rn := 0 } := by
    rw [← saved]
    exact init.1
  let mid := («Func::append_inst» g i b.position).2
  have app := append_read g i b.position (by rw [count]; exact ok) inside
  have kept : Kept b.f mid := Kept.trans (g := g) ⟨rfl,rfl,rfl,rfl,rfl,fun _ => rfl⟩ app.1
  have rows : mid.insts.size = b.f.insts.size+1 := app.2.2.1.trans (count.trans size)
  have placed : «Func::inst» mid i =
      { «Func::inst» g i with block := b.position, prev := («Func::blk» g b.position).last, next := invalid } :=
    app.2.1
  rw [initial] at placed
  unfold branchLayout
  cases loc : b.srcloc != invalid <;> simp only [Bool.false_eq_true,ite_false,ite_true]
  · refine ⟨kept,fresh,present,rows,app.2.2.2,?_⟩
    change («Func::inst» mid i).cat = _ ∧ («Func::inst» mid i).d0 = _ ∧
      («Func::inst» mid i).dn = _ ∧ («Func::inst» mid i).a0 = _ ∧
      («Func::inst» mid i).an = _ ∧ («Func::inst» mid i).rn = _ ∧ («Func::inst» mid i).block = _
    rw [placed]
    exact ⟨rfl,rfl,rfl,rfl,rfl,rfl,rfl⟩
  · let final := («Func::set_srcloc» mid i b.srcloc).2
    have src := put_inst_reads mid i { «Func::inst» mid i with srcloc := b.srcloc }
      (by rw [rows,fresh]; omega)
    have copy : «Func::inst» final i = { «Func::inst» mid i with srcloc := b.srcloc } := src.1
    have intact : Kept mid final := ⟨rfl,rfl,rfl,rfl,rfl,fun _ => rfl⟩
    refine ⟨kept.trans intact,fresh,present,src.2.trans rows,app.2.2.2,?_⟩
    change («Func::inst» final i).cat = _ ∧ («Func::inst» final i).d0 = _ ∧
      («Func::inst» final i).dn = _ ∧ («Func::inst» final i).a0 = _ ∧
      («Func::inst» final i).an = _ ∧ («Func::inst» final i).rn = _ ∧ («Func::inst» final i).block = _
    rw [copy,placed]
    exact ⟨rfl,rfl,rfl,rfl,rfl,rfl,rfl⟩

structure Fork.Space (d : Fork) (b : Builder) : Prop where
  insts : b.f.insts.size < invalid.toNat
  inside : b.position.toNat < b.f.blocks.size
  dests : b.f.dests.size + 2 ≤ invalid.toNat
  args : b.f.args.size + 1 + d.positive.size + d.negative.size < 2^32

structure Fork.Stored (d : Fork) (b t : Builder) : Prop where
  kept : Kept (d.pending b).f t.f
  fresh : t.last.toNat = b.f.insts.size
  valid : t.last ≠ invalid
  count : t.f.insts.size = b.f.insts.size+1
  linked : («Func::blk» t.f b.position).last = t.last
  cat : («Func::inst» t.f t.last).cat = brifCat
  offset : («Func::inst» t.f t.last).d0 = n32 b.f.dests.size.toUInt64
  number : («Func::inst» t.f t.last).dn = 2
  start : («Func::inst» t.f t.last).a0 = n32 b.f.args.size.toUInt64
  arity : («Func::inst» t.f t.last).an = 1
  none : («Func::inst» t.f t.last).rn = 0
  block : («Func::inst» t.f t.last).block = b.position
  closed : t.status[b.position.toNat]? = some filledStatus

theorem branch_stored (b : Builder) (d : Fork) (space : d.Space b) : d.Stored b (forked b d) := by
  let a := n32 b.f.args.size.toUInt64
  let i := n32 b.f.dests.size.toUInt64
  let mid := ensure (d.pending b)
  obtain ⟨kept,rows,pos⟩ := ensured (d.pending b)
  have count : mid.f.insts.size < invalid.toNat := by unfold mid; rw [rows]; exact space.insts
  have ok : mid.position.toNat < mid.f.blocks.size := by
    unfold mid
    rw [pos,kept.blocks]
    exact space.inside
  obtain ⟨stay,fresh,valid,inc,link,cat,start,num,offset,n,none,source⟩ := branch_placed mid a i count ok
  have midRows : mid.f.insts = b.f.insts := rows
  have midPos : mid.position = b.position := pos
  rw [midRows] at fresh inc
  rw [midPos] at link source
  let laid := branchRecorded mid a i
  let after := forked b d
  have fields : after.f = branchLayout mid a i := (mark_fields laid mid.position filledStatus _).1
  have index : after.last = (branchMake mid a i).1 := rfl
  change d.Stored b after
  refine ⟨?_,?_,?_,?_,?_,?_,?_,?_,?_,?_,?_,?_,?_⟩
  all_goals try rw [fields]
  all_goals try rw [index]
  · exact kept.trans stay
  · exact fresh
  · exact valid
  · exact inc
  · exact link
  · exact cat
  · exact start
  · exact num
  · exact offset
  · exact n
  · exact none
  · exact source
  · rw [← midPos]
    have status := mark_set laid mid.position filledStatus _ rfl
    exact status

def trueRow (b : Builder) (d : Fork) : Dest :=
  ⟨d.yes,n32 (b.f.args.size+1).toUInt64,n32 d.positive.size.toUInt64⟩

def falseRow (b : Builder) (d : Fork) : Dest :=
  ⟨d.no,n32 (b.f.args.size+1+d.positive.size).toUInt64,n32 d.negative.size.toUInt64⟩

def branchTarget (t : Builder) (k : UInt32) :=
  «Func::dest» t.f («Func::dest_id» t.f t.last k)

theorem branch_rows {d : Fork} {b t : Builder} (room : d.Space b) (saved : d.Stored b t) :
    «Func::ndests» t.f t.last = 2 ∧
      branchTarget t 0 = trueRow b d ∧ branchTarget t 1 = falseRow b d := by
  have bound := room.dests
  have := invalid.toNat_lt
  have before : (w (n32 b.f.dests.size.toUInt64)).toNat = b.f.dests.size :=
    (widen _).trans (narrow _ (by omega))
  have after : (w (n32 b.f.dests.size.toUInt64 + 1)).toNat = b.f.dests.size+1 := by
    rw [widen,UInt32.toNat_add,narrow _ (by omega),show (1 : UInt32).toNat = 1 from rfl,
      Nat.mod_eq_of_lt (by omega)]
  have rows : t.f.dests = (b.f.dests.push (trueRow b d)).push (falseRow b d) := by
    rw [saved.kept.dests]
    simp only [Fork.pending,Fork.second,Fork.first,push,packed,Array.size_append,trueRow,falseRow]
    rfl
  have other : (brifCat == 37) = false := rfl
  simp only [branchTarget,«Func::ndests»,«$block_Func::ndests_0»,«$block_Func::ndests_2»,
    «$block_Func::ndests_3»,«Func::dest_id»,«$block_Func::dest_id_0»,«$block_Func::dest_id_2»,
    «$block_Func::dest_id_3»,saved.cat,saved.offset,saved.number,other,Bool.false_eq_true,ite_false,
    «Func::dest»,«$block_Func::dest_0»,rows,UInt32.add_zero,Id.run,pure,before,after]
  have size : (b.f.dests.push (trueRow b d)).size = b.f.dests.size+1 := Array.size_push _
  rw [Array.getElem?_push_lt (by rw [size]; omega),Array.getElem_push_eq,← size,
    Array.getElem?_push_size]
  exact ⟨trivial,rfl,rfl⟩

theorem branch_condition {d : Fork} {b t : Builder} (room : d.Space b) (saved : d.Stored b t) :
    «Func::arg» t.f t.last 0 = d.condition := by
  have len := room.args
  have args : t.f.args = b.f.args ++ #[d.condition] ++ d.positive ++ d.negative := saved.kept.args
  have before : (w (n32 b.f.args.size.toUInt64)).toNat = b.f.args.size :=
    (widen _).trans (narrow _ (by omega))
  have check : ¬(0 : UInt32) ≥ 1 := by decide
  simp only [«Func::arg»,«$block_Func::arg_0»,«$block_Func::arg_2»,«$block_Func::arg_3»,
    saved.arity,saved.start,decide_eq_false check,access_at,show w 0 = 0 by rfl,UInt64.add_zero,
    before,args,inputAt]
  rw [Array.getElem?_append_left (by simp; omega),Array.getElem?_append_left (by simp),
    Array.getElem?_append_right (by omega),Nat.sub_self]
  rfl

def branchInput (t : Builder) (target : UInt32) (k : Nat) :=
  let dest := branchTarget t target
  u32_at t.f.args (w dest.a0 + k.toUInt64)

theorem branch_inputs {d : Fork} {b t : Builder} (room : d.Space b) (saved : d.Stored b t) :
    (branchTarget t 0).an.toNat = d.positive.size ∧
    (branchTarget t 1).an.toNat = d.negative.size ∧
    (∀ k < d.positive.size, branchInput t 0 k = inputAt d.positive k) ∧
    (∀ k < d.negative.size, branchInput t 1 k = inputAt d.negative k) := by
  have len := room.args
  have args : t.f.args = b.f.args ++ #[d.condition] ++ d.positive ++ d.negative := saved.kept.args
  obtain ⟨_,yes,no⟩ := branch_rows room saved
  have base : (b.f.args ++ #[d.condition]).size = b.f.args.size+1 := by simp
  have middle : (b.f.args ++ #[d.condition] ++ d.positive).size = b.f.args.size+1+d.positive.size := by
    rw [Array.size_append,base]
  rw [yes,no]
  refine ⟨narrow _ (by omega),narrow _ (by omega),?_,?_⟩
  · intro k h
    have offset : (w (trueRow b d).a0 + k.toUInt64).toNat = b.f.args.size+1+k := by
      simp only [trueRow,UInt64.toNat_add,widen,narrow _ (show b.f.args.size+1 < 2^32 by omega),
        show k.toUInt64.toNat = k % 2^64 from rfl,Nat.mod_eq_of_lt (show k < 2^64 by omega)]
      rw [Nat.mod_eq_of_lt (by omega)]
    rw [branchInput,yes,access_at,offset,args,← base]
    simp only [inputAt]
    rw [Array.getElem?_append_left (by rw [middle,base]; omega),
      Array.getElem?_append_right (by omega),Nat.add_sub_cancel_left]
  · intro k h
    have offset : (w (falseRow b d).a0 + k.toUInt64).toNat = b.f.args.size+1+d.positive.size+k := by
      simp only [falseRow,UInt64.toNat_add,widen,narrow _ (show b.f.args.size+1+d.positive.size < 2^32 by omega),
        show k.toUInt64.toNat = k % 2^64 from rfl,Nat.mod_eq_of_lt (show k < 2^64 by omega)]
      rw [Nat.mod_eq_of_lt (by omega)]
    rw [branchInput,no,access_at,offset,args,← middle]
    simp only [inputAt]
    rw [Array.getElem?_append_right (by omega),Nat.add_sub_cancel_left]

theorem branch_registered (d : Fork) (b : Builder) (space : d.Space b) :
    (forked b d).ssa = recordBoth b.ssa d.yes d.no (forked b d).last := by
  let t := forked b d
  let mid := ensure (d.pending b)
  let a := n32 b.f.args.size.toUInt64
  let i := n32 b.f.dests.size.toUInt64
  have saved := branch_stored b d space
  obtain ⟨_,yes,no⟩ := branch_rows space saved
  have other : (brifCat == 37) = false := rfl
  simp only [branchTarget,«Func::dest_id»,«$block_Func::dest_id_0»,«$block_Func::dest_id_2»,
    «$block_Func::dest_id_3»,saved.cat,saved.offset,other,Bool.false_eq_true,ite_false,
    UInt32.add_zero,Id.run,pure] at yes no
  have fields : t.f = branchLayout mid a i := (mark_fields (branchRecorded mid a i) mid.position filledStatus _).1
  have left : «Func::dest» t.f i = trueRow b d := yes
  have right : «Func::dest» t.f (i+1) = falseRow b d := no
  rw [fields] at left right
  have prior : mid.ssa = b.ssa := by
    unfold mid ensure
    split
    · rw [markAt,(mark_fields _ _ _ _).2.1]
      unfold inserted
      split <;> rfl
    · rfl
  have field : t.ssa = (branchRecorded mid a i).ssa :=
    (mark_fields (branchRecorded mid a i) mid.position filledStatus _).2.1
  change t.ssa = recordBoth b.ssa d.yes d.no t.last
  rw [field]
  simp only [branchRecorded,branchDest,prior,left,right,trueRow,falseRow]
  rfl

theorem branch_denied (s : ArithmeticSeeds) (b : Builder) (d : Fork)
    (small : Small b) (h : ¬Ready b) :
    Stable (branchAt s b d) (forkFuel b d) ((),b) := by
  have bad := ready_iff b small.errors
  refine ⟨10,?_⟩
  intro k hk
  obtain ⟨m,rfl⟩ : ∃ m, k = m+10 := ⟨k-10,by omega⟩
  have rejected : «Builder::ok» b = false := Bool.eq_false_iff.mpr (mt bad.mp h)
  simp only [branchAt,forkExec,openQ,forkFuel,«Builder::brif$fuel»,«$block_Builder::brif_0$fuel»,
    «$block_Builder::brif_1$fuel»,«$block_Builder::brif_3$fuel»,«$block_Builder::brif_4$fuel»,
    «$block_Builder::brif_6$fuel»,«$block_Builder::brif_7$fuel»,«$block_Builder::brif_9$fuel»,
    «$block_Builder::brif_10$fuel»,rejected]
  exact ⟨rfl,rfl⟩

theorem invalid_condition (s : ArithmeticSeeds) (b : Builder) (d : Fork)
    (small : Small b) (ready : Ready b) (bad : ¬ InRange d.condition b.f.vals.size) :
    Stable (branchAt s b d) (forkFuel b d) ((),(«Builder::valid» b d.condition).2) := by
  have rejected := rejected_value b d.condition small.vals bad
  refine ⟨10,?_⟩
  intro k hk
  obtain ⟨m,rfl⟩ : ∃ m, k = m+10 := ⟨k-10,by omega⟩
  simp only [branchAt,forkExec,openQ,forkFuel,«Builder::brif$fuel»,«$block_Builder::brif_0$fuel»,
    «$block_Builder::brif_2$fuel»,«$block_Builder::brif_3$fuel»,«$block_Builder::brif_4$fuel»,
    «$block_Builder::brif_6$fuel»,«$block_Builder::brif_7$fuel»,«$block_Builder::brif_9$fuel»,
    «$block_Builder::brif_10$fuel»,no_error _ ready,rejected,valid_frame]
  exact ⟨rfl,rfl⟩

def branchDecision (read : UInt32 → UInt64) (t : Builder) : Option Dest :=
  if («Func::inst» t.f t.last).cat != brifCat || «Func::ndests» t.f t.last != 2 then none
  else some (branchTarget t (if read («Func::arg» t.f t.last 0) == 0 then 1 else 0))

theorem branch_selected {b t : Builder} {d : Fork} (space : d.Space b)
    (saved : d.Stored b t) (read : UInt32 → UInt64) :
    branchDecision read t =
      some (if read d.condition == 0 then falseRow b d else trueRow b d) := by
  obtain ⟨n,l,r⟩ := branch_rows space saved
  have other : (brifCat != brifCat || (2 : UInt32) != 2) = false := rfl
  simp only [branchDecision,saved.cat,n,other,Bool.false_eq_true,ite_false,branch_condition space saved]
  split <;> simp only [l,r]

structure Destinations (b : Builder) where
  yes : UInt32
  no : UInt32
  liveYes : InRange yes b.f.blocks.size
  liveNo : InRange no b.f.blocks.size
  blocks : b.f.blocks.size < 2^64
  preds : b.ssa.preds.size < 2^64
  dests : b.f.dests.size+2 ≤ invalid.toNat

def Destinations.empty {b : Builder} (d : Destinations b) (condition : UInt32) : Fork :=
  ⟨condition,d.yes,#[],d.no,#[]⟩

-- A direct comparison branch has no block arguments. Resolve the
-- condition through the branch row and choose the recorded target.
def nextBlock (s : MachineState) (out : Unit × Builder) : Option UInt32 :=
  (branchDecision s.env out.2).map Dest.block

noncomputable def followGuard (seed : ArithmeticSeeds) (s : MachineState) (d : Destinations s.b)
    (out : UInt32 × Builder) : Run UInt32 :=
  let forks := d.empty out.1
  ⟨fun k => (updateGuard s out).bind fun checked =>
      nextBlock checked.1 (branchAt seed out.2 forks k),
    fun k => (updateGuard s out).bind fun checked =>
      (forkFuel out.2 forks k).bind (nextBlock checked.1)⟩

def GuardOp.tag : GuardOp → UInt64
  | .equal => equalityTag
  | .within => withinTag

noncomputable def conditionalAt (seed : ArithmeticSeeds) (s : MachineState) (d : Destinations s.b)
    (op : GuardOp) (x y : UInt32) : Run UInt32 :=
  ⟨fun k => (followGuard seed s d (compareAt seed k s.b (cc_of op.tag) x y)).step k,
    fun k => («Builder::icmp$fuel» (m := Option) k s.b (cc_of op.tag) x y).bind fun out =>
      (followGuard seed s d out).report k⟩

theorem branch_after_guard (seed : ArithmeticSeeds) (s : MachineState) (d : Destinations s.b)
    (op : GuardOp) (x y : UInt32) (l r : UInt64)
    (room : Available s 2) (left : SSAWord s x l) (right : SSAWord s y r)
    (out : UInt32 × Builder)
    (saved : Generated s.b (compareData s.b op.code x) #[x,y] (truthy («Builder::ty_of» s.b x)) out) :
    Finishes (followGuard seed s d out) (if GuardOp.test l r op then d.yes else d.no) := by
  have size : out.2.f.vals.size = s.b.f.vals.size + 1 := by simpa using congrArg Array.size saved.values
  have amount : out.2.f.args.size = s.b.f.args.size + 2 := by simpa using congrArg Array.size saved.args
  have less := room.vals
  have slots := room.args
  have rows := room.insts
  have := invalid.toNat_lt
  have small : Small out.2 :=
    ⟨by rw [saved.preserves.ready.1]; decide,by rw [saved.preserves.blocks]; exact d.blocks,by omega⟩
  let fork := d.empty out.1
  have ok : fork.Checked out.2 := by
    unfold fork
    refine ⟨saved.valid,?_,?_,by change 0 < 2^64; decide,by change 0 < 2^64; decide,?_,?_⟩
    · rw [saved.preserves.blocks]; exact d.liveYes
    · rw [saved.preserves.blocks]; exact d.liveNo
    · simp [Destinations.empty]
    · simp [Destinations.empty]
  have space : fork.Space out.2 := by
    refine ⟨by rw [saved.count]; omega,?_,?_,?_⟩
    · rw [saved.preserves.position,saved.preserves.blocks]
      exact room.inside
    · rw [saved.preserves.dests]
      exact d.dests
    · change out.2.f.args.size + 1 + 0 + 0 < 2^32
      omega
  obtain ⟨q,run⟩ := branch_exact seed out.2 small saved.preserves.ready saved.preserves.writable
    (by rw [saved.preserves.ssa]; exact d.preds) fork ok
  have reads := read_guard s x y l r op left right (available_step room) _ saved
  let env : UInt32 → UInt64 := fun id =>
    if id = out.1 then (if GuardOp.test l r op then 1 else 0) else s.env id
  have seen : updateGuard s out = some (⟨out.2,env⟩,GuardOp.test l r op) := by
    simp only [updateGuard,reads,Option.bind_eq_bind,Option.bind_some]
    rfl
  have pick := branch_selected space (branch_stored _ _ space) env
  have chosen : nextBlock ⟨out.2,env⟩ ((),forked out.2 fork) =
      some (if GuardOp.test l r op then d.yes else d.no) := by
    simp only [nextBlock,pick]
    cases h : GuardOp.test l r op <;> simp only [env,fork,Destinations.empty,h,ite_true,
      Bool.false_eq_true,ite_false] <;> rfl
  refine ⟨q,?_⟩
  intro k h
  obtain ⟨step,report⟩ := run k h
  simp only [followGuard,seen,Option.bind_some]
  change nextBlock _ (branchAt seed out.2 fork k) = _ ∧ (forkFuel out.2 fork k).bind _ = _
  rw [step,report]
  exact ⟨chosen,chosen⟩

theorem conditional_exact (seed : ArithmeticSeeds) (s : MachineState) (d : Destinations s.b)
    (op : GuardOp) (x y : UInt32) (l r : UInt64)
    (room : Available s 2) (left : SSAWord s x l) (right : SSAWord s y r) :
    Finishes (conditionalAt seed s d op x y) (if GuardOp.test l r op then d.yes else d.no) := by
  have code : ¬op.code > cc_ule := by cases op <;> decide
  obtain ⟨⟨q,run⟩,saved⟩ := compare_exact _ (available_step room) _ _ _ code left.valid right.valid seed
  obtain ⟨p,branch⟩ := branch_after_guard seed s d op x y l r room left right _ saved
  have chosen : cc_of op.tag = op.code := by
    cases op
    · exact emitter_condition.1
    · exact emitter_condition.2
  refine ⟨max p q,?_⟩
  intro k h
  obtain ⟨step,proof⟩ := run k (by omega)
  simp only [conditionalAt,chosen,step,proof,Option.bind_some]
  exact branch k (by omega)

end Resumption.Vesper.Transfer
