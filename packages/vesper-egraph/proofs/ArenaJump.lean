namespace Resumption.Vesper.Transfer
open ResumeEquations

abbrev Build := Builder → InstData → I → UInt32 × Builder

-- Cat::Jump is folded by the compiler into both generated interpretations.
abbrev jumpCat : UInt32 := 35

def instruction (dest : UInt32) := { row jumpCat 0 0 with d0 := dest, dn := 1 }

def selected (b : Builder) (block : UInt32) (values : I) :=
  { b with f := (push b.f block values).2 }

def jumpExec (x : Checks) (a : Args) (build : Build)
    (b : Builder) (block : UInt32) (values : I) (k : Nat) :=
  openJ (openX (checksAt x k)) (openD (openA (args a k))) build b block values

noncomputable def jumpFuel (b : Builder) (block : UInt32) (values : I) (k : Nat) :
    Option (Unit × Builder) :=
  «Builder::jump$fuel» (k+8) b block values

theorem forward_jump (x : Checks) (a : Args) (b : Builder) (small : Small b) (ready : Ready b)
    (block : UInt32) (valid : InRange block b.f.blocks.size)
    (values : I) (bounded : values.size < 2^64)
    (good : ∀ v ∈ values.toList, InRange v b.f.vals.size) :
    let entered := selected b block values
    let data := instruction (n32 b.f.dests.size.toUInt64)
    ∃ q, ∀ k ≥ q,
      (∀ build, jumpExec x a build b block values k = ((),(build entered data #[]).2)) ∧
      jumpFuel b block values k =
        Option.map (fun built => ((),built.2)) («Builder::build$fuel» k entered data #[]) := by
  dsimp only
  obtain ⟨p,check⟩ := all_checked x values b bounded
  have accepted := arguments_iff b small.vals values.toList
  have argsOK : checkedArgs b values.toList = (true,b) :=
    Prod.ext (accepted.1.mpr good) (accepted.2 (accepted.1.mpr good))
  rw [argsOK] at check
  obtain ⟨q,save⟩ := dest_exact a b.f block values bounded
  refine ⟨max p q,?_⟩
  intro k h
  have target := accepted_block b block small.blocks valid
  constructor
  · intro build
    simp only [jumpExec,openJ,no_error _ ready,target,(check k (by omega)).1,(save k (by omega)).1]
    rfl
  · simp only [jumpFuel,«Builder::jump$fuel»,«$block_Builder::jump_0$fuel»,
      «$block_Builder::jump_2$fuel»,«$block_Builder::jump_3$fuel»,«$block_Builder::jump_5$fuel»,
      «$block_Builder::jump_6$fuel»,«$block_Builder::jump_8$fuel»,«$block_Builder::jump_9$fuel»,
      no_error _ ready,target,(check (k+3) (by omega)).2,(save k (by omega)).2,
      Option.bind_eq_bind,Option.bind_some]
    change Option.bind («Builder::build$fuel» k (selected b block values)
      (instruction (n32 b.f.dests.size.toUInt64)) #[]) (fun built => some ((),built.2)) = _
    cases «Builder::build$fuel» (m := Option) k (selected b block values)
        (instruction (n32 b.f.dests.size.toUInt64)) #[] <;> rfl

theorem blocked_jump (x : Checks) (a : Args) (b : Builder) (small : Small b)
    (block : UInt32) (values : I) (k : Nat)
    (bad : ¬Ready b ∨ ¬InRange block b.f.blocks.size) :
    ∃ stopped, (∀ build, jumpExec x a build b block values k = ((),stopped)) ∧
      jumpFuel b block values k = some ((),stopped) := by
  by_cases ok : Ready b
  · have no := rejected_block b block small.blocks (bad.resolve_left (fun h => h ok))
    refine ⟨(«Builder::valid_block» b block).2,?_,?_⟩
    · intro build
      simp only [jumpExec,openJ,no_error _ ok,no,block_frame]
      rfl
    · simp only [jumpFuel,«Builder::jump$fuel»,«$block_Builder::jump_0$fuel»,
        «$block_Builder::jump_2$fuel»,no_error _ ok,no,block_frame]
      rfl
  · have no : «Builder::ok» b = false :=
      Bool.eq_false_iff.mpr (mt (ready_iff _ small.errors).mp ok)
    refine ⟨b,?_,?_⟩
    · intro build
      simp only [jumpExec,openJ,no]
      rfl
    · simp only [jumpFuel,«Builder::jump$fuel»,«$block_Builder::jump_0$fuel»,no]
      rfl

theorem invalid_operand (x : Checks) (a : Args) (b : Builder) (small : Small b)
    (ready : Ready b) (block : UInt32) (valid : InRange block b.f.blocks.size)
    (values : I) (bounded : values.size < 2^64)
    (bad : ∃ v ∈ values.toList, ¬InRange v b.f.vals.size) :
    ∃ q, ∀ k ≥ q, (∀ build, jumpExec x a build b block values k =
        ((),(checkedArgs b values.toList).2)) ∧
      jumpFuel b block values k = some ((),(checkedArgs b values.toList).2) := by
  obtain ⟨p,check⟩ := all_checked x values b bounded
  obtain ⟨v,member,invalidValue⟩ := bad
  have rejected : (checkedArgs b values.toList).1 = false :=
    Bool.eq_false_iff.mpr (fun h =>
      invalidValue ((arguments_iff b small.vals _).1.mp h v member))
  refine ⟨p,?_⟩
  intro k h
  have target := accepted_block b block small.blocks valid
  constructor
  · intro build
    simp only [jumpExec,openJ,no_error _ ready,target,(check k h).1,rejected,arguments_frame]
    rfl
  · simp only [jumpFuel,«Builder::jump$fuel»,«$block_Builder::jump_0$fuel»,
      «$block_Builder::jump_2$fuel»,«$block_Builder::jump_3$fuel»,«$block_Builder::jump_5$fuel»,
      «$block_Builder::jump_6$fuel»,no_error _ ready,target,(check (k+3) (by omega)).2,
      Option.bind_eq_bind,Option.bind_some,rejected,arguments_frame]
    rfl

def pending (b : Builder) (r : Route) := { b with f := r.dest.2 }

def jumpData (r : Route) := instruction r.dest.1

def Route.inputs (r : Route) : I := #[r.resultId,r.stateId]

theorem state_jump (x : Checks) (a : Args) (b : Builder) (small : Small b) (ready : Ready b)
    (r : Route) (same : b.f = r.f) (valid : InRange r.block b.f.blocks.size)
    (first : InRange r.resultId b.f.vals.size) (second : InRange r.stateId b.f.vals.size) :
    ∃ q, ∀ k ≥ q,
      (∀ build, jumpExec x a build b r.block r.inputs k =
        ((),(build (pending b r) (jumpData r) #[]).2)) ∧
      jumpFuel b r.block r.inputs k =
        Option.map (fun built => ((),built.2))
          («Builder::build$fuel» k (pending b r) (jumpData r) #[]) := by
  have h := forward_jump x a b small ready r.block valid r.inputs (by change 2 < 2^64; decide)
    (by simp [Route.inputs,first,second])
  simp only [selected,same] at h
  exact h

def jumpOperands {α : Type} (read : UInt32 → α) (b : Builder) (data : InstData) :=
  enter read (data.d0,b.f)

theorem pending_operands {α : Type} (read : UInt32 → α) (f : Func) (ok : Space f)
    (ty word : UInt32) (r : Route) (good : Fits r) (entry : r.block = blockId f)
    (live : Intact f ty word r.f) (b : Builder) :
    (jumpData r).cat = jumpCat ∧ (jumpData r).dn = 1 ∧
    jumpOperands read (pending b r) (jumpData r) =
      (blockId f,2,(answerId f,read r.resultId),(cursorId f,read r.stateId)) := by
  exact ⟨rfl,rfl,enter_exact read f ok ty word r good entry live⟩

end Resumption.Vesper.Transfer

namespace Vesper.ArenaCorrespondence
open HandlerGrades Resumption.Vesper.Transfer

-- Observe the argument bindings in the exact instruction submitted by
-- Builder.jump to Builder.build. This statement does not presume that
-- the latter returns, inserts a row or succeeds with a valid program.
def submitted (r : ArenaRequest) (g : BuilderSite r) (frame : EntryData) :=
  let route := g.p.site.route
  returnVia r.cursor frame
    (some (jumpOperands g.p.site.read (pending g.after route) (jumpData route)))

def Forwarded (g : BuilderSite r) (k : Nat) : Prop :=
  let route := g.p.site.route
  (∀ build, jumpExec g.validate g.p.site.seed.a build g.after route.block route.inputs k =
    ((),(build (pending g.after route) (jumpData route) #[]).2)) ∧
  jumpFuel g.after route.block route.inputs k =
    Option.map (fun built => ((),built.2))
      (Resumption.Vesper.«Builder::build$fuel» k (pending g.after route) (jumpData route) #[])

theorem submitted_link (r : ArenaRequest) (g : BuilderSite r) (caller : Caller) :
    ∃ q, ∀ k ≥ q, Forwarded g k ∧
      submitted r g (returnedFrame g.after
        (builderPair g.before g.p.resultType g.p.stateType g.declare g.p.base)) =
        callLinked r.cursor r.bytes r.limit r.alignment caller ∧
      guardedReport r g k = some (callLinked r.cursor r.bytes r.limit r.alignment caller) := by
  have valid : InRange g.p.site.route.block g.after.f.blocks.size := by
    rw [g.afterFunc,g.p.entry]
    exact live_range _ g.p.space _ _ _ g.p.live
  obtain ⟨q,send⟩ := state_jump g.validate g.p.site.seed.a g.after g.small g.ready
    g.p.site.route g.afterFunc valid g.first g.second
  obtain ⟨p,result⟩ := guarded_link r g caller
  obtain ⟨v,run⟩ := state_transfer g.p.site.route g.p.site.seed g.p.site.fits
  have live : Intact g.p.before g.p.resultType g.p.stateType g.after.f := by
    rw [g.afterFunc]
    exact g.p.live
  obtain ⟨t,check⟩ := checked_jump _ g.p.space g.after g.ready g.small _ _ live
    _ _ g.first g.second g.validate
  refine ⟨max q (max p (max v t)) + 12,?_⟩
  intro k h
  obtain ⟨n,rfl⟩ : ∃ n, k = n+12 := ⟨k-12,by omega⟩
  obtain ⟨left,right⟩ := result (n+12) (by omega)
  have frame := (builder_pair g.before g.prepared g.p.resultType g.p.stateType g.declare g.p.base n).1
  rw [g.beforeFunc] at frame
  refine ⟨send _ (by omega),?_,right⟩
  rw [frame]
  simp only [guardedStep,frame,(check (n+12) (by omega)).1,
    (run (n+12) (by omega)).1,Option.map_some,↓reduceIte] at left
  exact left

def submissions (sites : BuilderSites) : Edge := fun h r =>
  let g := sites h r
  some (submitted r g (returnedFrame g.after
    (builderPair g.before g.p.resultType g.p.stateType g.declare g.p.base)))

theorem submissions_total (s : Scope) (sites : BuilderSites) (callers : List UInt64 → Caller)
    (history : List UInt64) (p : UInt64) (jobs : Schedule Program) :
    ∃ bs last value,
      ((∃ body, Selected s p jobs bs last body ∧
        value = charge (bs.map fun b => b.work.toNat).sum
          (viaPrelude (arena s.limit.toNat) body (finish (arena s.limit.toNat)) last.toNat)) ∨
      (∃ denied, FirstRefusal s p jobs bs last denied ∧
        value = (⟨(.value s.limit.toNat,last.toNat),(bs.map fun b => b.work.toNat).sum⟩ : Result))) ∧
      linkedRun s callers history p jobs = some value ∧
      routed s (submissions sites) history p jobs = some (some value) := by
  obtain ⟨k,eq⟩ := routed_agree s callers (fun _ => submissions sites) (by
    intro h r
    obtain ⟨q,link⟩ := submitted_link r (sites h r) (callers h)
    exact ⟨q,fun n hn => congrArg some (link n hn).2.1⟩) history p jobs
  obtain ⟨bs,last,value,_,out,linked,_⟩ := guarded_total s sites callers history p jobs
  rw [linked] at eq
  exact ⟨bs,last,value,out,linked,eq k (Nat.le_refl _)⟩

end Vesper.ArenaCorrespondence
