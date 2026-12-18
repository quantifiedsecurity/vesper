namespace Resumption.Vesper.Transfer

def inputAt (pool : I) (pos : Nat) := pool[pos]?.getD invalid

theorem access_at (pool : I) (pos : UInt64) : u32_at pool pos = inputAt pool pos.toNat := by
  simp only [u32_at,«$block_u32_at_0»,inputAt]
  cases pool[pos.toNat]? <;> rfl

theorem old_read (pool : I) (x : UInt32) (i : Nat) (valid : i < pool.size) :
    inputAt (pool.push x) i = inputAt pool i := by
  simp only [inputAt,Array.getElem?_push_lt valid,Array.getElem?_eq_getElem valid]

theorem new_read (pool : I) (x : UInt32) :
    inputAt (pool.push x) pool.size = x := by
  simp [inputAt]

theorem copied_count (pool : I) (r : List) (i : UInt64) (n : Nat) :
    (copyPreds pool r i n).size = pool.size + n := by
  induction n generalizing pool i with
  | zero => rfl
  | succ n ih =>
    rw [copyPreds,ih,copyPred,Array.size_push]
    omega

theorem copied_prefix (pool : I) (r : List) (i : UInt64) (n j : Nat) (inside : j < pool.size) :
    inputAt (copyPreds pool r i n) j = inputAt pool j := by
  induction n generalizing pool i with
  | zero => rfl
  | succ n ih =>
    rw [copyPreds,ih _ _ (by rw [copyPred,Array.size_push]; omega),copyPred,old_read _ _ _ inside]

theorem copied_value (pool : I) (r : List) (i : UInt64) (n j : Nat)
    (inside : r.l0.toNat+i.toNat+n ≤ pool.size) (room : r.l0.toNat+i.toNat+n < 2^64) (lt : j < n) :
    inputAt (copyPreds pool r i n) (pool.size+j) = inputAt pool (r.l0.toNat+i.toNat+j) := by
  induction n generalizing pool i j with
  | zero => omega
  | succ n ih =>
    have next : (i+1).toNat = i.toNat+1 := by
      rw [UInt64.toNat_add,show (1:UInt64).toNat = 1 by rfl,Nat.mod_eq_of_lt (by omega)]
    rw [copyPreds]
    cases j with
    | zero =>
      rw [Nat.add_zero,Nat.add_zero,copied_prefix _ _ _ _ _ (by simp [copyPred]),
        copyPred,new_read,access_at,UInt64.toNat_add,widen,Nat.mod_eq_of_lt (by omega)]
    | succ j =>
      have plus : (copyPred pool r i).size = pool.size+1 := Array.size_push _
      rw [show pool.size + (j+1) = (copyPred pool r i).size+j by omega,
        ih _ _ _ (by omega) (by omega) (by omega),copyPred,old_read _ _ _ (by omega)]
      congr 1
      omega

structure PredSequence (pool : I) (r : List) (x : UInt32) (out : List × I) : Prop where
  count : out.1.ln.toNat = r.ln.toNat + 1
  added : inputAt out.2 (out.1.l0.toNat+r.ln.toNat) = x
  kept : ∀ j, j < r.ln.toNat →
    inputAt out.2 (out.1.l0.toNat+j) = inputAt pool (r.l0.toNat+j)
  earlier : ∀ j, j < pool.size → inputAt out.2 j = inputAt pool j

theorem pred_suffix (pool : I) (r : List) (x start : UInt32) (copied : I)
    (count : r.ln.toNat+1 < 2^32) (edge : start.toNat+r.ln.toNat = copied.size)
    (size : pool.size ≤ copied.size)
    (kept : ∀ j, j < r.ln.toNat → inputAt copied (start.toNat+j) = inputAt pool (r.l0.toNat+j))
    (prior : ∀ j, j < pool.size → inputAt copied j = inputAt pool j) :
    PredSequence pool r x (appended copied r start x) := by
  constructor
  · change (r.ln+1).toNat = _
    rw [UInt32.toNat_add,show (1:UInt32).toNat = 1 by rfl,Nat.mod_eq_of_lt count]
  · change inputAt (copied.push x) (start.toNat + r.ln.toNat) = x
    rw [edge,new_read]
  · intro j inside
    exact (old_read copied x _ (show start.toNat+j < copied.size by omega)).trans (kept j inside)
  · intro j inside
    exact (old_read copied x _ (by omega)).trans (prior j inside)

theorem pred_add (pool : I) (r : List) (x : UInt32)
    (room : pool.size < 2^32) (count : r.ln.toNat+1 < 2^32)
    (valid : r.ln ≠ 0 → r.l0.toNat + r.ln.toNat ≤ pool.size) :
    PredSequence pool r x (addPred pool r x) := by
  have start := narrow _ room
  unfold addPred
  split
  · rename_i zero
    have n : r.ln.toNat = 0 := by rw [beq_iff_eq.mp zero]; rfl
    exact pred_suffix _ _ _ _ _ count (by omega) (Nat.le_refl _) (by intro j hj; omega) (by intros; rfl)
  · rename_i nonzero
    have bounds := valid (by intro h; rw [h] at nonzero; exact nonzero rfl)
    split
    · apply pred_suffix _ _ _ _ _ count
      · rw [copied_count,widen,start]
      · rw [copied_count]; omega
      · intro j lt
        rw [start,widen]
        exact copied_value pool r 0 _ _ (by simpa) (by simp; omega) lt
      · intro j lt
        exact copied_prefix _ _ _ _ _ lt
    · rename_i contiguous
      have same : w r.l0 + w r.ln = pool.size.toUInt64 := by simpa using contiguous
      have endIndex := congrArg UInt64.toNat same
      rw [UInt64.toNat_add,widen,widen,Nat.mod_eq_of_lt (by omega),
        show pool.size.toUInt64.toNat = pool.size from Nat.mod_eq_of_lt (by omega)] at endIndex
      exact pred_suffix _ _ _ _ _ count endIndex (Nat.le_refl _) (by intros; rfl) (by intros; rfl)

theorem pred_read (s : Ssa) (id j : UInt32) :
    «Ssa::pred» s id j = inputAt s.pred_pool ((predRow s id).l0.toNat+j.toNat) := by
  change u32_at _ (w (predRow s id).l0 + w j) = _
  have first := (predRow s id).l0.toNat_lt
  have offset := j.toNat_lt
  rw [access_at,UInt64.toNat_add,widen,widen,Nat.mod_eq_of_lt (by omega)]

structure RecordedPred (s : Ssa) (id inst : UInt32) (out : Ssa) : Prop where
  count : («Ssa::npreds» out id).toNat = («Ssa::npreds» s id).toNat+1
  latest : «Ssa::pred» out id («Ssa::npreds» s id) = inst
  earlier : ∀ j, j < «Ssa::npreds» s id → «Ssa::pred» out id j = «Ssa::pred» s id j

theorem registered (s : Ssa) (id inst : UInt32)
    (existing : id.toNat < s.preds.size) (room : s.pred_pool.size < 2^32)
    (count : (predRow s id).ln.toNat+1 < 2^32)
    (valid : (predRow s id).ln ≠ 0 →
      (predRow s id).l0.toNat + (predRow s id).ln.toNat ≤ s.pred_pool.size) :
    RecordedPred s id inst (register s id inst) := by
  let old := predRow s id
  let pair := addPred s.pred_pool old inst
  have ready : prepare s id = s := by
    rw [prepare,show id.toNat+1-s.preds.size = 0 by omega]
    rfl
  have line : predRow (register s id inst) id = pair.1 := by
    simp only [register,ready,predRow,widen,Array.setIfInBounds,existing,
      dite_eq_left,Array.getElem?_set_self]
    simp only [pair,old,predRow,widen]
    rfl
  have table : (register s id inst).pred_pool = pair.2 := by rw [register,ready]
  have added := pred_add s.pred_pool old inst room count valid
  constructor
  · change (predRow (register s id inst) id).ln.toNat = _
    rw [line]
    exact added.count
  · rw [pred_read,line,table]
    exact added.added
  · intro j lt
    rw [pred_read,pred_read,line,table]
    exact added.kept j.toNat (UInt32.lt_iff_toNat_lt.mp lt)

theorem registration_row (b : Builder) (d : UInt32)
    (small : b.f.insts.size < invalid.toNat) (inside : b.position.toNat < b.f.blocks.size) :
    let out := (emitJump (ensure b) d).2
    out.ssa = register b.ssa («Func::dest» b.f d).block out.last := by
  have layout : (ensure b).ssa = b.ssa := by
    unfold ensure
    split
    · rw [markAt,(mark_fields _ _ _ _).2.1]
      unfold inserted
      split <;> rfl
    · rfl
  have kept := (inserted_jump b d small inside).kept.dests
  have fieldFunc : (markAt (recorded (ensure b) d) (ensure b).position filledStatus).f =
      (recorded (ensure b) d).f := (mark_fields _ _ _ _).1
  simp only [emitJump,fieldFunc] at kept
  simp only [recorded] at kept
  have target : «Func::dest» (layOut (ensure b) d) d = «Func::dest» b.f d := by
    simp only [«Func::dest»,«$block_Func::dest_0»,kept]
  have field : (markAt (recorded (ensure b) d) (ensure b).position filledStatus).ssa =
      (recorded (ensure b) d).ssa := (mark_fields _ _ _ _).2.1
  simp only [emitJump,field]
  simp only [recorded,target,layout]

theorem registered_jump (b : Builder) (r : Route) (fits : Fits r)
    (small : r.f.insts.size < invalid.toNat) (inside : b.position.toNat < r.f.blocks.size)
    (existing : r.block.toNat < b.ssa.preds.size) (room : b.ssa.pred_pool.size < 2^32)
    (count : (predRow b.ssa r.block).ln.toNat+1 < 2^32)
    (valid : (predRow b.ssa r.block).ln ≠ 0 →
      (predRow b.ssa r.block).l0.toNat + (predRow b.ssa r.block).ln.toNat ≤ b.ssa.pred_pool.size) :
    let out := (emitJump (ensure (pending b r)) r.dest.1).2
    RecordedPred b.ssa r.block out.last out.ssa := by
  have target : («Func::dest» r.dest.2 r.dest.1).block = r.block :=
    congrArg Prod.fst (observe_exact id r fits)
  have eq := registration_row (pending b r) r.dest.1 small inside
  change _ = register b.ssa («Func::dest» r.dest.2 r.dest.1).block _ at eq
  rw [target] at eq
  dsimp only
  rw [eq]
  exact registered _ _ _ existing room count valid
end Resumption.Vesper.Transfer

namespace Vesper.ArenaCorrespondence
open HandlerGrades Resumption.Vesper.Transfer

-- The direct case allocates the continuation while both incoming names are
-- already in scope. Its fresh block and both parameters are computed by the
-- builder; no post-allocation function or preserved rows are supplied.
structure Direct where
  b : Resumption.Vesper.Builder
  prepared : Prepared b
  writable : Writable b
  inside : b.position.toNat < b.f.blocks.size
  insts : b.f.insts.size < Resumption.Vesper.invalid.toNat
  args : b.f.args.size + 2 < 2^32
  dests : b.f.dests.size + 1 < 2^32
  pool : b.ssa.pred_pool.size < 2^32
  resultType : UInt32
  stateType : UInt32
  before : U
  after : U
  key : UInt64
  lane : UInt64
  names : U
  params : U
  entries : I
  callee : UInt64
  result : UInt64
  state : UInt64
  values : I
  packet : before.size + 3 < 2^64
  depth : names.size + 1 < 2^64
  counts : params.size = names.size
  rows : entries.size = names.size
  answer : result.toNat < values.size
  cursor : state.toNat < values.size
  first : InRange (reads values result) b.f.vals.size
  second : InRange (reads values state) b.f.vals.size
  distinct : reads values state ≠ reads values result
  prior : UInt32 → ResumeValue
  seed : Seeds
  checks : Checks
  base : Relocate
  build : BuildSeeds

def Direct.route (a : Direct) : Route :=
  ⟨a.before,a.after,a.key,a.lane,a.names,a.params,a.entries,blockId a.b.f,
    a.callee,a.result,a.state,a.values,pair a.b.f a.resultType a.stateType⟩

theorem direct_fits (a : Direct) : Fits a.route :=
  ⟨a.packet,a.depth,a.counts,a.rows,a.answer,a.cursor,a.args,a.dests⟩

-- This is the semantic hand-off between the linked allocator and SSA.
-- A machine trap leaves the environment alone. Refusal binds no address
-- and passes the previous cursor. The allocator proof rules out a trap.
def passReply (env : UInt32 → ResumeValue) (answer state : UInt32)
    (start : UInt64) (response : Option Reply) (i : UInt32) : ResumeValue :=
  match response with
  | none => env i
  | some reply =>
    if i = answer then .result (reply.map Prod.fst)
    else if i = state then .cursor ((reply.map fun y => y.2.1).getD start)
    else env i

def directRead (r : ArenaRequest) (a : Direct) (c : Caller) :=
  passReply a.prior a.route.resultId a.route.stateId r.cursor
    (callLinked r.cursor r.bytes r.limit r.alignment c)

theorem reply_slots (r : ArenaRequest) (a : Direct) (c : Caller) :
    let read := directRead r a c
    let b := arena_candidate r
    read a.route.resultId = .result (if check_arena_bump r b then some b.address else none) ∧
    read a.route.stateId = .cursor (if check_arena_bump r b then b.next else r.cursor) ∧
    ∀ i, i ≠ a.route.resultId → i ≠ a.route.stateId → read i = a.prior i := by
  have different : a.route.stateId ≠ a.route.resultId := a.distinct
  dsimp only [directRead]
  rw [linked_dispatch,dispatch_exact]
  cases ok : check_arena_bump r (arena_candidate r) <;>
    simp [passReply,different] <;> intro i x y <;> simp [x,y]

def directBlock (r : ArenaRequest) (a : Direct) (c : Caller) : BlockSite r :=
  ⟨⟨a.route,direct_fits a,a.seed,directRead r a c,(reply_slots r a c).1,(reply_slots r a c).2.1⟩,
    a.b.f,a.prepared.space,a.resultType,a.stateType,a.base,rfl,preserved_pair _ _ _⟩

def Direct.builder (a : Direct) := preparedPair a.b a.resultType a.stateType

theorem direct_bounds (a : Direct) :
    Small a.builder ∧
    InRange a.route.resultId a.builder.f.vals.size ∧ InRange a.route.stateId a.builder.f.vals.size ∧
    a.builder.position.toNat < a.builder.f.blocks.size ∧ a.builder.ssa.preds.size < 2^64 := by
  have blocks : a.builder.f.blocks.size = a.b.f.blocks.size+1 := Array.size_push _
  have preds : a.builder.ssa.preds.size = a.b.ssa.preds.size+1 := Array.size_push _
  have vals : a.builder.f.vals.size = a.b.f.vals.size+2 := by
    simp only [Direct.builder,preparedPair,pair,Array.size_push]
  have answer : InRange a.route.resultId a.b.f.vals.size := a.first
  have state : InRange a.route.stateId a.b.f.vals.size := a.second
  have inside : a.builder.position.toNat < a.b.f.blocks.size := a.inside
  have b := a.prepared.space.blocks
  have n := a.prepared.space.vals
  have sync := a.prepared.sync
  have ready : Ready a.builder := a.prepared.ready
  exact ⟨⟨by rw [ready.1]; decide,by omega,by omega⟩,⟨answer.1,by have := answer.2; omega⟩,
    ⟨state.1,by have := state.2; omega⟩,by omega,by omega⟩

def directSite (r : ArenaRequest) (a : Direct) (c : Caller) : Insertion r :=
  let bounds := direct_bounds a
  ⟨⟨directBlock r a c,a.b,a.builder,rfl,rfl,a.prepared,a.prepared.ready,bounds.1,bounds.2.1,
      bounds.2.2.1,a.build.blocks,a.checks⟩,a.build,
    ⟨a.writable.position,a.writable.openBlock,a.writable.fits⟩,bounds.2.2.2.1,a.insts,bounds.2.2.2.2⟩

theorem direct_preds (a : Direct) :
    a.route.block.toNat < a.builder.ssa.preds.size ∧
      predRow a.builder.ssa a.route.block = Resumption.Vesper.no_list := by
  have block : a.route.block.toNat = a.b.ssa.preds.size :=
    (fresh_ids _ a.prepared.space).2.1.trans a.prepared.sync.symm
  have rows : a.builder.ssa.preds = a.b.ssa.preds.push Resumption.Vesper.no_list := rfl
  constructor
  · rw [block,rows,Array.size_push]; omega
  · rw [predRow,widen,block,rows,Array.getElem?_push_size]
    rfl

theorem direct_registration (a : Direct) :
    let out := (emitJump (ensure (pending a.builder a.route)) a.route.dest.1).2
    Resumption.Vesper.«Ssa::npreds» out.ssa a.route.block = 1 ∧
    Resumption.Vesper.«Ssa::pred» out.ssa a.route.block 0 = out.last := by
  obtain ⟨inside,empty⟩ := direct_preds a
  have space : (predRow a.builder.ssa a.route.block).ln.toNat+1 < 2^32 := by rw [empty]; decide
  have saved := registered_jump a.builder a.route (direct_fits a) a.insts (direct_bounds a).2.2.2.1
    inside a.pool space (by rw [empty]; intro h; exact False.elim (h rfl))
  have old : Resumption.Vesper.«Ssa::npreds» a.builder.ssa a.route.block = 0 :=
    congrArg Resumption.Vesper.List.ln empty
  have count := saved.count
  have latest := saved.latest
  rw [old] at count latest
  exact ⟨UInt32.toNat_inj.mp count,latest⟩

theorem direct_link (r : ArenaRequest) (a : Direct) (c : Caller) :
    let site := directSite r a c
    let p := a.b.f
    ∃ q, ∀ k ≥ q,
      let out := (insertAt r site k).2
      builderPair a.b a.resultType a.stateType a.build.blocks a.base =
        (blockId p,answerId p,cursorId p,a.builder) ∧
      builderFuel a.b a.resultType a.stateType k =
        some (blockId p,answerId p,cursorId p,a.builder) ∧
      Stored (pending a.builder a.route) a.route.dest.1 out ∧
      Resumption.Vesper.«Ssa::npreds» out.ssa (blockId p) = 1 ∧
      Resumption.Vesper.«Ssa::pred» out.ssa (blockId p) 0 = out.last ∧
      insertReport r site k = some (insertAt r site k) ∧
      fromRow r site.g (insertAt r site k) = callLinked r.cursor r.bytes r.limit r.alignment c := by
  let site := directSite r a c
  obtain ⟨q,run⟩ := insertion_link r site c
  obtain ⟨m,forward⟩ := submitted_link r site.g c
  let b := pending a.builder a.route
  have writable : Writable b := ⟨a.writable.position,a.writable.openBlock,a.writable.fits⟩
  obtain ⟨t,exec⟩ := build_jump b writable (direct_bounds a).2.2.2.2 a.route.dest.1 a.build
  refine ⟨max q (max m t)+12,?_⟩
  intro k h
  obtain ⟨n,rfl⟩ : ∃ n, k = n+12 := ⟨k-12,by omega⟩
  have pair := builder_pair a.b a.prepared a.resultType a.stateType a.build.blocks a.base n
  obtain ⟨stored,evidence,reply⟩ := run (n+12) (by omega)
  have eq : (insertAt r site (n+12)).2 = (emitJump (ensure b) a.route.dest.1).2 := by
    have submit := (forward (n+12) (by omega)).1.1 (actualBuild a.build (n+12))
    exact (congrArg Prod.snd submit).trans (congrArg Prod.snd (exec (n+12) (by omega)).1)
  refine ⟨pair.1,pair.2,stored,?_,?_,evidence,reply⟩
  · rw [eq]; exact (direct_registration a).1
  · rw [eq]; exact (direct_registration a).2

def directSites (sites : List UInt64 → ArenaRequest → Direct) (callers : List UInt64 → Caller) :
    Insertions := fun h r => directSite r (sites h r) (callers h)

theorem direct_total (s : Scope) (sites : List UInt64 → ArenaRequest → Direct)
    (callers : List UInt64 → Caller) (history : List UInt64) (p : UInt64) (jobs : Schedule Program) :
    let code := directSites sites callers
    ∃ bs last value q,
      ((∃ body, Selected s p jobs bs last body ∧
        value = charge (bs.map fun b => b.work.toNat).sum
          (viaPrelude (arena s.limit.toNat) body (finish (arena s.limit.toNat)) last.toNat)) ∨
      (∃ denied, FirstRefusal s p jobs bs last denied ∧
        value = (⟨(.value s.limit.toNat,last.toNat),(bs.map fun b => b.work.toNat).sum⟩ : Result))) ∧
      linkedRun s callers history p jobs = some value ∧
      ∀ k ≥ q, routed s (fromCode code k) history p jobs = some (some value) ∧
        routed s (fromEvidence code k) history p jobs = some (some value) := by
  exact insertions_total s (directSites sites callers) callers history p jobs

end Vesper.ArenaCorrespondence
