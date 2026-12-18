namespace Resumption.Vesper.Transfer
open ResumeEquations

-- append_param may relocate an old parameter vector. The fresh block's
-- parameters are installed consecutively. Neither insertion ever needs
-- that back edge, for an arbitrary function supplied at that edge.
abbrev Relocate := UInt64 → UInt64 → UInt64 → BlockData → UInt32 → Func → UInt32 → UInt32 × Func

def blockId (f : Func) := n32 f.blocks.size.toUInt64
def answerId (f : Func) := n32 f.vals.size.toUInt64
def cursorId (f : Func) := n32 (f.vals.size+1).toUInt64
def offset (f : Func) := n32 f.params.size.toUInt64
def paramRow (f : Func) (n : UInt32) := { no_block with p0 := offset f, pn := n }
-- ValKind::Param is folded to its numeric discriminant in new_value.
abbrev paramKind : UInt32 := 1
def paramValue (f : Func) (n ty : UInt32) : ValueData := ⟨paramKind,blockId f,n,ty⟩

def fresh (f : Func) := { f with blocks := f.blocks.push no_block }

def first (f : Func) (ty : UInt32) : Func :=
  { f with
    blocks := f.blocks.push (paramRow f 1)
    params := f.params.push (answerId f)
    vals := f.vals.push (paramValue f 0 ty) }

def pair (f : Func) (ty word : UInt32) : Func :=
  { f with
    blocks := f.blocks.push (paramRow f 2)
    params := (f.params.push (answerId f)).push (cursorId f)
    vals := (f.vals.push (paramValue f 0 ty)).push (paramValue f 1 word) }

structure Space (f : Func) : Prop where
  blocks : f.blocks.size + 1 < 2^32
  params : f.params.size + 2 < 2^32
  vals : f.vals.size + 2 < 2^32

theorem fresh_ids (f : Func) (ok : Space f) :
    «Func::make_block» f = (blockId f,fresh f) ∧
    (blockId f).toNat = f.blocks.size ∧ (answerId f).toNat = f.vals.size ∧
    (cursorId f).toNat = f.vals.size + 1 ∧ (offset f).toNat = f.params.size ∧
    answerId f ≠ cursorId f := by
  obtain ⟨b,p,v⟩ := ok
  have a : (answerId f).toNat = f.vals.size := narrow _ (by omega)
  have c : (cursorId f).toNat = f.vals.size + 1 := narrow _ (by omega)
  refine ⟨rfl,narrow _ (by omega),a,c,narrow _ (by omega),?_⟩
  intro h
  rw [h,c] at a
  omega

theorem set_last {α : Type} (xs : Array α) (old value : α) :
    (xs.push old).setIfInBounds xs.size value = xs.push value := by
  ext i h1 h2
  · simp
  · simp at h1 h2
    by_cases eq : i = xs.size
    · subst i
      simp [Array.setIfInBounds]
    · simp [Array.setIfInBounds,Array.getElem_set,Ne.symm eq, Array.getElem_push_lt (show i < xs.size by omega)]

theorem fresh_first (f : Func) (ok : Space f) (ty : UInt32) (base : Relocate) (k : Nat) :
    openP base (fresh f) (blockId f) ty = (answerId f,first f ty) ∧
    «Func::append_param$fuel» (k+4) (fresh f) (blockId f) ty = some (answerId f,first f ty) := by
  have index : (w (blockId f)).toNat = f.blocks.size :=
    (widen _).trans (fresh_ids f ok).2.1
  have row : «Func::blk» (fresh f) (blockId f) = no_block := by
    simp only [«Func::blk»,«$block_Func::blk_0»,fresh,index,Array.getElem?_push_size]
    rfl
  have store :
      (f.blocks.push no_block).setIfInBounds (w (blockId f)).toNat (paramRow f 1) =
        f.blocks.push (paramRow f 1) := by rw [index,set_last]
  let rows := (f.blocks.push no_block).setIfInBounds (w (blockId f)).toNat (paramRow f 1)
  let stored := (answerId f, { first f ty with blocks := rows })
  constructor
  · simp only [openP,row]
    change stored = _
    unfold stored rows
    rw [store]
    rfl
  · simp only [«Func::append_param$fuel»,«$block_Func::append_param_0$fuel»,row]
    change some stored = _
    unfold stored rows
    rw [store]
    rfl

theorem offset_index (f : Func) (ok : Space f) (i : UInt32) :
    (w (offset f) + w i).toNat = f.params.size + i.toNat := by
  rw [UInt64.toNat_add,widen,widen,(fresh_ids f ok).2.2.2.2.1]
  have p := ok.params
  have hi := i.toNat_lt
  exact Nat.mod_eq_of_lt (by omega)

theorem fresh_second (f : Func) (ok : Space f) (ty word : UInt32) (base : Relocate) (k : Nat) :
    openP base (first f ty) (blockId f) word = (cursorId f,pair f ty word) ∧
    «Func::append_param$fuel» (k+6) (first f ty) (blockId f) word =
      some (cursorId f,pair f ty word) := by
  have index : (w (blockId f)).toNat = f.blocks.size :=
    (widen _).trans (fresh_ids f ok).2.1
  have row : «Func::blk» (first f ty) (blockId f) = paramRow f 1 := by
    simp only [«Func::blk»,«$block_Func::blk_0»,first,index,Array.getElem?_push_size]
    rfl
  have stop : w (paramRow f 1).p0 + w (paramRow f 1).pn = (first f ty).params.size.toUInt64 := by
    apply UInt64.toNat_inj.mp
    change (w (offset f) + w 1).toNat = (f.params.push (answerId f)).size.toUInt64.toNat
    rw [offset_index f ok,Array.size_push]
    have p := ok.params
    exact (Nat.mod_eq_of_lt (by omega : f.params.size + 1 < 2^64)).symm
  have store :
      (f.blocks.push (paramRow f 1)).setIfInBounds (w (blockId f)).toNat (paramRow f 2) =
        f.blocks.push (paramRow f 2) := by rw [index,set_last]
  have id : (first f ty).vals.size = f.vals.size + 1 := Array.size_push _
  let saved := fun (v : UInt32) (rows : Array BlockData) =>
    (v, { pair f ty word with blocks := rows, params := (first f ty).params.push v })
  constructor
  · simp only [openP,row,stop,bne_self_eq_false]
    change (saved (n32 (first f ty).vals.size.toUInt64)
      ((f.blocks.push (paramRow f 1)).setIfInBounds (w (blockId f)).toNat (paramRow f 2))) = _
    rw [store,id]
    rfl
  · simp only [«Func::append_param$fuel»,«$block_Func::append_param_0$fuel»,
      «$block_Func::append_param_2$fuel»,row,stop,bne_self_eq_false]
    change some (saved (n32 (first f ty).vals.size.toUInt64)
      ((f.blocks.push (paramRow f 1)).setIfInBounds (w (blockId f)).toNat (paramRow f 2))) = _
    rw [store,id]
    rfl

def allocate (base : Relocate) (f : Func) (ty word : UInt32) :=
  let (b,f) := «Func::make_block» f
  let (v,f) := openP base f b ty
  let (s,f) := openP base f b word
  (b,v,s,f)

noncomputable def allocateFuel (k : Nat) (f : Func) (ty word : UInt32) :
    Option (UInt32 × UInt32 × UInt32 × Func) := do
  let (b,f) := «Func::make_block» f
  let (v,f) ← «Func::append_param$fuel» k f b ty
  let (s,f) ← «Func::append_param$fuel» k f b word
  return (b,v,s,f)

theorem fresh_pair (f : Func) (ok : Space f) (ty word : UInt32) (base : Relocate) (k : Nat) :
    allocate base f ty word = (blockId f,answerId f,cursorId f,pair f ty word) ∧
    allocateFuel (k+6) f ty word = some (blockId f,answerId f,cursorId f,pair f ty word) := by
  have one := fresh_first f ok ty base (k+2)
  have two := fresh_second f ok ty word base k
  constructor
  · simp only [allocate,(fresh_ids f ok).1,one.1,two.1]
  · simp only [allocateFuel,(fresh_ids f ok).1,show k+6 = k+2+4 from rfl,one.2,
      Option.bind_eq_bind,Option.bind_some]
    rw [show k+2+4 = k+6 from rfl,two.2]
    rfl

-- Lowering the clause may mutate other blocks and append values and
-- parameters before the jump. Keep only the two parameter coordinates
-- in the new block row and the prefixes through its two arguments.
structure Intact (f : Func) (ty word : UInt32) (g : Func) : Prop where
  block : ∃ row, g.blocks[f.blocks.size]? = some row ∧ row.p0 = offset f ∧ row.pn = 2
  params : ∃ tail, g.params = (pair f ty word).params ++ tail
  vals : ∃ tail, g.vals = (pair f ty word).vals ++ tail

theorem preserved_pair (f : Func) (ty word : UInt32) :
    Intact f ty word (pair f ty word) := by
  exact ⟨⟨paramRow f 2,by simp [pair],rfl,rfl⟩,⟨#[],by simp⟩,⟨#[],by simp⟩⟩

theorem row_reads {α : Type} (a : Array α) (x y : α) (tail : Array α) :
    ((a.push x).push y ++ tail)[a.size]? = some x ∧
    ((a.push x).push y ++ tail)[a.size+1]? = some y := by
  rw [Array.getElem?_append_left (by simp; omega),Array.getElem?_append_left (by simp)]
  constructor
  · rw [Array.getElem?_push_lt (by simp),Array.getElem_push_eq]
  · rw [← Array.size_push (xs := a) x,Array.getElem?_push_size]

theorem param_types (f g : Func) (ok : Space f) (ty word : UInt32)
    (live : Intact f ty word g) :
    g.vals[(answerId f).toNat]? = some (paramValue f 0 ty) ∧
    g.vals[(cursorId f).toNat]? = some (paramValue f 1 word) := by
  obtain ⟨tail,eq⟩ := live.vals
  obtain ⟨_,_,a,c,_⟩ := fresh_ids f ok
  rw [a,c,eq]
  exact row_reads f.vals (paramValue f 0 ty) (paramValue f 1 word) tail

theorem read_param (g : Func) (b i id : UInt32) (row : BlockData)
    (present : «Func::blk» g b = row) (valid : i < row.pn)
    (stored : g.params[(w row.p0 + w i).toNat]? = some id) :
    «Func::param» g b i = id := by
  have smaller : ¬i ≥ row.pn := fun h =>
    Nat.not_le.mpr (UInt32.lt_iff_toNat_lt.mp valid) (UInt32.le_iff_toNat_le.mp h)
  simp only [«Func::param»,«$block_Func::param_0»,«$block_Func::param_2»,
    «$block_Func::param_3»,present,decide_eq_false smaller,u32_at,«$block_u32_at_0»,stored]
  rfl

theorem parameters (f g : Func) (ok : Space f) (ty word : UInt32)
    (live : Intact f ty word g) :
    «Func::nparams» g (blockId f) = 2 ∧
    «Func::param» g (blockId f) 0 = answerId f ∧
    «Func::param» g (blockId f) 1 = cursorId f ∧
    «Func::param» g (blockId f) 2 = invalid := by
  obtain ⟨row,eq,start,arity⟩ := live.block
  have present : «Func::blk» g (blockId f) = row := by
    simp only [«Func::blk»,«$block_Func::blk_0»,widen,(fresh_ids f ok).2.1,eq]
    rfl
  obtain ⟨tail,items⟩ := live.params
  have reads := row_reads f.params (answerId f) (cursorId f) tail
  refine ⟨?_,read_param g _ _ _ row present (by rw [arity]; decide) ?_,
    read_param g _ _ _ row present (by rw [arity]; decide) ?_,?_⟩
  · simp only [«Func::nparams»,«$block_Func::nparams_0»,present,arity]
    rfl
  · rw [start,offset_index f ok,items]
    exact reads.1
  · rw [start,offset_index f ok,items]
    exact reads.2
  · simp only [«Func::param»,«$block_Func::param_0»,present,arity]
    rfl

-- Reading a jump at its actual destination also reads the entry parameters.
-- Keep the incoming identifiers distinct from the block's fresh SSA names.
def enter {α : Type} (read : UInt32 → α) (d : UInt32 × Func) :
    UInt32 × UInt32 × (UInt32 × α) × (UInt32 × α) :=
  let (entry,arity,answer,state) := observe read d
  (entry,arity,(«Func::param» d.2 entry 0,answer),(«Func::param» d.2 entry 1,state))

theorem enter_exact {α : Type} (read : UInt32 → α) (f : Func) (ok : Space f)
    (ty word : UInt32) (r : Route) (good : Fits r) (entry : r.block = blockId f)
    (live : Intact f ty word r.f) :
    enter read r.dest =
      (blockId f,2,(answerId f,read r.resultId),(cursorId f,read r.stateId)) := by
  have kept : Intact f ty word r.dest.2 := ⟨live.block, live.params, live.vals⟩
  obtain ⟨_,ans,state,_⟩ := parameters f _ ok ty word kept
  simp only [enter,observe_exact read r good,entry,ans,state]

theorem jump_pair {α : Type} (read : UInt32 → α) (f : Func) (ok : Space f)
    (ty word : UInt32) (r : Route) (good : Fits r) (entry : r.block = blockId f)
    (live : Intact f ty word r.f) (seed : Seeds) :
    Stable (fun n => (lower r seed n).map (enter read))
      (fun n => (report r n).map (Option.map (enter read)))
      (some (blockId f,2,(answerId f,read r.resultId),(cursorId f,read r.stateId))) := by
  obtain ⟨q,run⟩ := state_transfer r seed good
  refine ⟨q,?_⟩
  intro n h
  dsimp only
  rw [(run n h).1,(run n h).2,← enter_exact read f ok ty word r good entry live]
  exact ⟨rfl,rfl⟩

theorem new_counts (f : Func) (ok : Space f) (ty word : UInt32) :
    («Func::nvalues» (pair f ty word)).toNat = f.vals.size + 2 ∧
    («Func::nblocks» (pair f ty word)).toNat = f.blocks.size + 1 ∧
    «Func::nparams» (pair f ty word) (blockId f) = 2 := by
  refine ⟨?_,?_,(parameters f _ ok ty word (preserved_pair f ty word)).1⟩
  · have v := ok.vals
    change ((pair f ty word).vals.size.toUInt64).toNat = _
    simp only [pair,Array.size_push]
    exact Nat.mod_eq_of_lt (by omega)
  · have b := ok.blocks
    change ((pair f ty word).blocks.size.toUInt64).toNat = _
    simp only [pair,Array.size_push]
    exact Nat.mod_eq_of_lt (by omega)

end Resumption.Vesper.Transfer

namespace Vesper.ArenaCorrespondence
open HandlerGrades Resumption.Vesper.Transfer

structure BlockSite (r : ArenaRequest) where
  site : ResumeSite r
  before : Resumption.Vesper.Func
  space : Space before
  resultType : UInt32
  stateType : UInt32
  base : Relocate
  entry : site.route.block = blockId before
  live : Intact before resultType stateType site.route.f

abbrev EntryData := UInt32 × UInt32 × UInt32 × Resumption.Vesper.Func
abbrev Incoming := UInt32 × UInt32 × (UInt32 × ResumeValue) × (UInt32 × ResumeValue)

-- The operation's original parameter and the later read of parameter 1
-- must name the very same two definitions the jump supplies.
def returnVia (start : UInt64) (allocated : EntryData) : Option Incoming → Option Reply
  | some (b,n,(v,answer),(s,state)) =>
    if v = allocated.2.1 ∧ s = allocated.2.2.1 then
      returned start allocated.1 (some (b,n,answer,state))
    else none
  | none => none

def jumpAt (r : ArenaRequest) (p : BlockSite r) (n : Nat) :=
  let frame := allocate p.base p.before p.resultType p.stateType
  returnVia r.cursor frame ((lower p.site.route p.site.seed n).map (enter p.site.read))

noncomputable def jumpReport (r : ArenaRequest) (p : BlockSite r) (n : Nat) := do
  let frame ← allocateFuel n p.before p.resultType p.stateType
  let data ← report p.site.route n
  pure (returnVia r.cursor frame (data.map (enter p.site.read)))

theorem parameter_link (r : ArenaRequest) (p : BlockSite r) (caller : Caller) :
    Stable (jumpAt r p) (jumpReport r p) (callLinked r.cursor r.bytes r.limit r.alignment caller) ∧
    answerId p.before ≠ cursorId p.before ∧
    p.site.route.f.vals[(answerId p.before).toNat]? = some (paramValue p.before 0 p.resultType) ∧
    p.site.route.f.vals[(cursorId p.before).toNat]? = some (paramValue p.before 1 p.stateType) := by
  refine ⟨?_,(fresh_ids p.before p.space).2.2.2.2.2,param_types _ _ p.space _ _ p.live⟩
  obtain ⟨q,run⟩ := state_transfer p.site.route p.site.seed p.site.fits
  obtain ⟨t,reply⟩ := resume_linked r p.site caller
  refine ⟨max q t + 6,?_⟩
  intro n h
  obtain ⟨m,rfl⟩ : ∃ m, n = m+6 := ⟨n-6,by omega⟩
  have frame := fresh_pair p.before p.space p.resultType p.stateType p.base m
  have done := run (m+6) (by omega)
  have target := (reply (m+6) (by omega)).1
  simp only [resumeAt,done.1,Option.map_some,observe_exact p.site.read _ p.site.fits,p.entry] at target
  have incoming := enter_exact p.site.read _ p.space _ _ _ p.site.fits p.entry p.live
  simp only [jumpAt,jumpReport,frame.1,frame.2,done.1,done.2,Option.map_some,
    Option.bind_eq_bind,Option.bind_some,incoming,returnVia,and_self,↓reduceIte]
  exact ⟨target,congrArg some target⟩

abbrev Blocks := List UInt64 → (r : ArenaRequest) → BlockSite r

def blockSteps (sites : Blocks) (k : Nat) : Edge :=
  fun h r => some (jumpAt r (sites h r) k)

noncomputable def blockReports (sites : Blocks) (k : Nat) : Edge :=
  fun h r => jumpReport r (sites h r) k

-- Each selected edge may have its own bound. Only the path actually taken
-- needs to contribute to the bound for a complete schedule.
theorem routed_agree (s : Scope) (callers : List UInt64 → Caller) (steps : Nat → Edge)
    (exactStep : ∀ h r, ∃ q, ∀ k ≥ q, steps k h r =
      some (callLinked r.cursor r.bytes r.limit r.alignment (callers h)))
    (history : List UInt64) (p : UInt64) (jobs : Schedule Program) :
    ∃ q, ∀ k ≥ q, routed s (steps k) history p jobs = some (linkedRun s callers history p jobs) := by
  induction jobs generalizing history p with
  | done body => exact ⟨0,fun _ _ => rfl⟩
  | alloc a next ih =>
    obtain ⟨q,step⟩ := exactStep history (s.request p a)
    change ∀ k ≥ q, steps k history (s.request p a) =
      some (callLinked p a.bytes s.limit a.alignment (callers history)) at step
    have link := linked_dispatch p a.bytes s.limit a.alignment (callers history)
    cases reply : dispatch_arena p a.bytes s.limit a.alignment with
    | none =>
      refine ⟨q,?_⟩
      intro k h
      rw [routed,linkedRun,step k h,link,reply]
    | some result =>
      obtain ⟨address,state,work⟩ := result
      obtain ⟨q',more⟩ := ih address.toNat (address :: history) state
      refine ⟨max q q',?_⟩
      intro k h
      rw [routed,linkedRun,step k (by omega),link,reply]
      simp only [more k (by omega),Option.map_some]

theorem blocks_total (s : Scope) (sites : Blocks) (callers : List UInt64 → Caller)
    (history : List UInt64) (p : UInt64) (jobs : Schedule Program) :
    ∃ bs last value bound,
      ((∃ body, Selected s p jobs bs last body ∧
        value = charge (bs.map fun b => b.work.toNat).sum
          (viaPrelude (arena s.limit.toNat) body (finish (arena s.limit.toNat)) last.toNat)) ∨
      (∃ denied, FirstRefusal s p jobs bs last denied ∧
        value = (⟨(.value s.limit.toNat,last.toNat),(bs.map fun b => b.work.toNat).sum⟩ : Result))) ∧
      linkedRun s callers history p jobs = some value ∧
      ∀ k ≥ bound,
        routed s (blockSteps sites k) history p jobs = some (some value) ∧
        routed s (blockReports sites k) history p jobs = some (some value) := by
  obtain ⟨a,left⟩ := routed_agree s callers (blockSteps sites) (by
    intro h r
    obtain ⟨q,run⟩ := (parameter_link r (sites h r) (callers h)).1
    exact ⟨q,fun k ok => congrArg some (run k ok).1⟩) history p jobs
  obtain ⟨b,right⟩ := routed_agree s callers (blockReports sites) (by
    intro h r
    obtain ⟨q,run⟩ := (parameter_link r (sites h r) (callers h)).1
    exact ⟨q,fun k ok => (run k ok).2⟩) history p jobs
  obtain ⟨bs,last,value,_,out,eq,_⟩ :=
    routed_total s (fun h r => (sites h r).site) callers history p jobs
  rw [eq] at left right
  exact ⟨bs,last,value,max a b,out,eq,fun k h => ⟨left k (by omega),right k (by omega)⟩⟩

end Vesper.ArenaCorrespondence
