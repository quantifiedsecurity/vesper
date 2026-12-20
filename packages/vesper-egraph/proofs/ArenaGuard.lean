namespace Resumption.Vesper.Transfer
open ResumeEquations

abbrev compareCat : UInt32 := 10
abbrev scalarByte : UInt32 := 1

def compareData (b : Builder) (cc x : UInt32) :=
  { row compareCat 0 («Builder::ty_of» b x) with flags := cc }

def compareOutput (b : Builder) (cc x y : UInt32) :=
  builtArgs b (compareData b cc x) #[x,y] (truthy («Builder::ty_of» b x))

def compareAt (s : ArithmeticSeeds) (k : Nat) := openI (oneAt s k)

theorem compare_exact (b : Builder) (room : Room b 2) (cc x y : UInt32)
    (code : ¬ cc > cc_ule)
    (left : InRange x b.f.vals.size) (right : InRange y b.f.vals.size) (s : ArithmeticSeeds) :
    let out := oneAnswer (compareOutput b cc x y)
    Stable (fun k => compareAt s k b cc x y) (fun k => «Builder::icmp$fuel» k b cc x y) out ∧
    Generated b (compareData b cc x) #[x,y] (truthy («Builder::ty_of» b x)) out := by
  have small : b.f.vals.size < 2^64 := by have := room.vals; have := invalid.toNat_lt; omega
  have cat : (compareData b cc x).cat = compareCat := rfl
  have fall : Straight (compareData b cc x) := by constructor <;> rw [cat] <;> decide
  obtain ⟨q,run⟩ := single_exact b room.writable room.ready small _ fall (truthy («Builder::ty_of» b x))
    #[x,y] (by change 2 < 2^64; decide) (by simp [left,right]) s
  have valid := accepted_value b x small left
  have args : Resumption.Vesper.pair x y = #[x,y] := rfl
  change ¬ cc > 9 at code
  refine ⟨⟨q+8,?_⟩,typed_one b _ _ #[x,y] room⟩
  intro k h
  obtain ⟨m,rfl⟩ : ∃ m, k = m+8 := ⟨k-8,by omega⟩
  constructor
  · have done := (run (m+8) (by omega)).1
    simp only [compareData,compareCat] at done
    simp only [args,done,compareAt,openI,no_error _ room.ready,
      decide_eq_false code,valid,Bool.not_true,Bool.false_eq_true,ite_false]
    rfl
  · simp only [«Builder::icmp$fuel»,«$block_Builder::icmp_0$fuel»,«$block_Builder::icmp_2$fuel»,
      «$block_Builder::icmp_3$fuel»,«$block_Builder::icmp_6$fuel»,«$block_Builder::icmp_7$fuel»,
      «$block_Builder::icmp_9$fuel»,«$block_Builder::icmp_10$fuel»,no_error _ room.ready,
      decide_eq_false code,valid,Bool.not_true,Bool.false_eq_true,ite_false]
    have done := (run m (by omega)).2
    simp only [compareData,compareCat] at done
    simp only [args,done,Option.bind_eq_bind,Option.bind_some]
    rfl

theorem compare_bad_code (b : Builder) (cc x y : UInt32) (code : cc > cc_ule)
    (s : ArithmeticSeeds) :
    Stable (fun k => compareAt s k b cc x y) (fun k => «Builder::icmp$fuel» k b cc x y)
      (invalid,(«Builder::fail» b "unknown IntCC").2) := by
  change cc > 9 at code
  refine ⟨3,?_⟩
  intro k h
  obtain ⟨m,rfl⟩ : ∃ m, k = m+3 := ⟨k-3,by omega⟩
  simp only [compareAt,openI,«Builder::icmp$fuel»,«$block_Builder::icmp_0$fuel»,
    «$block_Builder::icmp_1$fuel»,decide_eq_true code,ite_true,fail_frame]
  exact ⟨rfl,rfl⟩

inductive GuardOp where
  | equal | within

def GuardOp.code : GuardOp → UInt32
  | .equal => cc_eq
  | .within => cc_ule

def GuardOp.test (l r : UInt64) : GuardOp → Bool
  | .equal => l == r
  | .within => decide (l ≤ r)

abbrev machineEqual : UInt64 := 0
abbrev machineWithin : UInt64 := 9
abbrev registerCompare : UInt64 := 12
abbrev immediateCompare : UInt64 := 58

def decodeGuard (i : InstData) : Option GuardOp :=
  if i.cat != compareCat || i.op != 0 || integer_width i.ty != wordBits ||
      compare_op i.ty false != registerCompare then none
  else if w i.flags == machineEqual then some .equal
  else if w i.flags == machineWithin then some .within
  else none

theorem choose_guard (i : InstData) (op : GuardOp)
    (shape : i.cat = compareCat) (code : i.op = 0) (ty : i.ty = scalar64)
    (flags : i.flags = op.code) :
    decodeGuard i = some op ∧ truthy i.ty = scalarByte ∧
      (compare_op i.ty false,compare_op i.ty true) = (registerCompare,immediateCompare) := by
  simp only [decodeGuard,shape,code,ty,flags]
  cases op <;> exact ⟨rfl,rfl,rfl⟩

def observeGuard (env : UInt32 → UInt64) (out : UInt32 × Builder) : Option Bool := do
  let f := out.2.f
  let inst := «Func::value_inst» f out.1
  let op ← decodeGuard («Func::inst» f inst)
  let x := «Func::arg» f inst 0
  let y := «Func::arg» f inst 1
  if «Func::value_type» f out.1 != scalarByte || «Func::value_type» f x != scalar64 ||
      «Func::value_type» f x != «Func::value_type» f y then none
  else some (GuardOp.test (env x) (env y) op)

theorem read_guard (s : MachineState) (x y : UInt32) (l r : UInt64) (op : GuardOp)
    (left : SSAWord s x l) (right : SSAWord s y r) (room : Room s.b 2)
    (out : UInt32 × Builder)
    (saved : Generated s.b (compareData s.b op.code x) #[x,y]
      (truthy («Builder::ty_of» s.b x)) out) :
    observeGuard s.env out = some (GuardOp.test l r op) := by
  have type : «Builder::ty_of» s.b x = scalar64 := left.ty
  obtain ⟨cat,code,ty,_,_,_,_,_,flags,_⟩ := saved.data
  obtain ⟨select,kind,_⟩ := choose_guard («Func::inst» out.2.f out.2.last) op cat code (ty.trans type) flags
  rw [ty] at kind
  have result := saved.kind.trans kind
  obtain ⟨a,b⟩ := generated_pair saved room
  have kept : ∀ {id v}, SSAWord s id v → «Func::value_type» out.2.f id = scalar64 := by
    intro id v live
    have before : «Func::val» out.2.f id = «Func::val» s.b.f id := by
      simp only [«Func::val»,«$block_Func::val_0»,widen,saved.values,Array.getElem?_push_lt live.valid.2,
        Array.getElem?_eq_getElem live.valid.2]
    rw [← live.ty]
    simp only [«Func::value_type»,«$block_Func::value_type_0»,before]
  simp only [observeGuard,saved.owner,select,Option.bind_eq_bind,Option.bind_some,a,b,
    left.read,right.read,result,kept left,kept right]
  rfl

def updateGuard (s : MachineState) (out : UInt32 × Builder) : Option (MachineState × Bool) := do
  let result ← observeGuard s.env out
  pure (⟨out.2,fun id => if id = out.1 then (if result then 1 else 0) else s.env id⟩,result)

noncomputable def guardAt (seeds : ArithmeticSeeds) (s : MachineState) (op : GuardOp) (x y : UInt32) :
    Run (MachineState × Bool) :=
  ⟨fun k => updateGuard s (compareAt seeds k s.b op.code x y),
    fun k => («Builder::icmp$fuel» (m := Option) k s.b op.code x y).bind (updateGuard s)⟩

theorem guard_step (seeds : ArithmeticSeeds) (op : GuardOp)
    {s : MachineState} {x y : UInt32} {l r : UInt64} {n : Nat}
    (room : Available s (n+1)) (left : SSAWord s x l) (right : SSAWord s y r) :
    ∃ t, Finishes (guardAt seeds s op x y) (t,GuardOp.test l r op) ∧ Available t n ∧ Preserved s t := by
  have code : ¬op.code > cc_ule := by cases op <;> decide
  obtain ⟨⟨q,run⟩,saved⟩ := compare_exact _ (available_step room) _ _ _ code left.valid right.valid seeds
  let out := oneAnswer (compareOutput s.b op.code x y)
  let value : UInt64 := if GuardOp.test l r op then 1 else 0
  let t : MachineState := ⟨out.2,fun k => if k = out.1 then value else s.env k⟩
  have reads := read_guard s x y l r op left right (available_step room) _ saved
  have known : updateGuard s out = some (t,GuardOp.test l r op) := by
    unfold out
    simp only [updateGuard,reads,Option.bind_eq_bind,Option.bind_some]
    rfl
  refine ⟨t,⟨q,?_⟩,available_next (t := t) (id := out.1) room saved,
    previous_value (t := t) (id := out.1) (v := value) (available_step room) saved rfl⟩
  intro k h
  obtain ⟨step,evidence⟩ := run k h
  simp only [guardAt,step,evidence,Option.bind_some]
  exact ⟨known,known⟩

-- dispatch_arena has a pre-handler zero test and a second test in
-- allocate. Both compare the same live alignment and zero identifiers.
noncomputable def remainderAt (seed : ArithmeticSeeds) (s : MachineState)
    (cursor alignment zero : UInt32) : Run (MachineState × UInt32) :=
  (guardAt seed s .equal alignment zero).thenDo fun p =>
    if p.2 then Run.yield (p.1,zero)
    else wordAt seed p.1 .remainder cursor alignment

theorem safe_remainder (seed : ArithmeticSeeds) {s : MachineState} {cursor alignment zero : UInt32}
    {p a : UInt64} {n : Nat} (room : Available s (n+2))
    (start : SSAWord s cursor p) (align : SSAWord s alignment a) (z : SSAWord s zero 0) :
    ∃ t id, Finishes (remainderAt seed s cursor alignment zero) (t,id) ∧
      Available t n ∧ Preserved s t ∧ SSAWord t id (if a == 0 then 0 else p%a) := by
  obtain ⟨t,test,space,old⟩ := guard_step seed .equal room align z
  unfold remainderAt
  by_cases h : a = 0
  · refine ⟨t,zero,finishes_then test ?_,available_less space (by omega),old,?_⟩
    · simp only [GuardOp.test,h,beq_self_eq_true,ite_true]
      exact finishes_yield _
    · simp only [h,beq_self_eq_true,ite_true]
      exact old.old z
  · obtain ⟨u,i,run,valid,keep,read⟩ := word_step seed .remainder space (old.old start)
      (old.old align) (v := p%a) (by simp [WordOp.value,h])
    refine ⟨u,i,finishes_then test ?_,valid,old.trans keep,?_⟩
    · simp only [GuardOp.test,beq_eq_false_iff_ne.mpr h,Bool.false_eq_true,ite_false]
      exact run
    · simp only [beq_eq_false_iff_ne.mpr h,Bool.false_eq_true,ite_false]
      exact read

noncomputable def paddingAt (seed : ArithmeticSeeds) (s : MachineState)
    (remainder alignment zero : UInt32) : Run (MachineState × UInt32) :=
  (guardAt seed s .equal remainder zero).thenDo fun p =>
    if p.2 then Run.yield (p.1,zero)
    else wordAt seed p.1 .minus alignment remainder

theorem checked_padding (seed : ArithmeticSeeds) {s : MachineState} {remainder alignment zero : UInt32}
    {p a : UInt64} {n : Nat} (room : Available s (n+2))
    (rem : SSAWord s remainder (p%a)) (align : SSAWord s alignment a) (z : SSAWord s zero 0) :
    ∃ t id, Finishes (paddingAt seed s remainder alignment zero) (t,id) ∧
      Available t n ∧ Preserved s t ∧ SSAWord t id (padWord p a) := by
  obtain ⟨t,test,space,old⟩ := guard_step seed .equal room rem z
  unfold paddingAt padWord
  cases h : p%a == 0
  · obtain ⟨u,i,run,valid,keep,read⟩ := word_step seed .minus space (old.old align)
      (old.old rem) (v := a-p%a) rfl
    refine ⟨u,i,finishes_then test ?_,valid,old.trans keep,read⟩
    simp only [GuardOp.test,h,Bool.false_eq_true,ite_false]
    exact run
  · refine ⟨t,zero,finishes_then test ?_,available_less space (by omega),old,old.old z⟩
    simp only [GuardOp.test,h,ite_true]
    exact finishes_yield _

noncomputable def withinAt (seed : ArithmeticSeeds) (s : MachineState)
    (start address next limit : UInt32) : Run (MachineState × Bool) :=
  (guardAt seed s .within start address).thenDo fun lower =>
    if lower.2 then
      (guardAt seed lower.1 .within address next).thenDo fun upper =>
        if upper.2 then guardAt seed upper.1 .within next limit
        else Run.yield (upper.1,false)
    else Run.yield (lower.1,false)

theorem checked_bounds (seed : ArithmeticSeeds) {s : MachineState} {start address next limit : UInt32}
    {p a b l : UInt64} {n : Nat} (room : Available s (n+3))
    (cursor : SSAWord s start p) (addr : SSAWord s address a)
    (after : SSAWord s next b) (bound : SSAWord s limit l) :
    ∃ t, Finishes (withinAt seed s start address next limit)
      (t,decide (p ≤ a) && decide (a ≤ b) && decide (b ≤ l)) ∧ Available t n ∧ Preserved s t := by
  obtain ⟨t,check,space,old⟩ := guard_step seed .within room cursor addr
  unfold withinAt
  by_cases first : p ≤ a
  · obtain ⟨u,second,ready,keep⟩ := guard_step seed .within space (old.old addr) (old.old after)
    have good := old.trans keep
    by_cases fits : a ≤ b
    · obtain ⟨v,third,ok,last⟩ := guard_step seed .within ready (good.old after) (good.old bound)
      refine ⟨v,finishes_then check ?_,ok,good.trans last⟩
      simp only [GuardOp.test,decide_eq_true first,decide_eq_true fits,ite_true,Bool.true_and]
      apply finishes_then second
      simp only [GuardOp.test,decide_eq_true fits,ite_true]
      exact third
    · refine ⟨u,finishes_then check ?_,available_less ready (by omega),good⟩
      simp only [GuardOp.test,decide_eq_true first,decide_eq_false fits,ite_true,Bool.and_false,Bool.false_and]
      apply finishes_then second
      simp only [GuardOp.test,decide_eq_false fits,Bool.false_eq_true,ite_false]
      exact finishes_yield _
  · refine ⟨t,finishes_then check ?_,available_less space (by omega),old⟩
    simp only [GuardOp.test,decide_eq_false first,Bool.false_eq_true,ite_false,Bool.false_and]
    exact finishes_yield _

end Resumption.Vesper.Transfer

namespace Vesper.ArenaCorrespondence
open HandlerGrades Resumption.Vesper.Transfer

-- At most five arithmetic instructions and six comparisons. A refused
-- request or a short-circuited guard need not fill its whole allowance.
abbrev guardedBudget : Nat := 11

structure GuardedSite (r : ArenaRequest) extends DynamicSite r where
  room : Available s guardedBudget

noncomputable def guardedAt (r : ArenaRequest) (a : GuardedSite r) : Run Reply :=
  (remainderAt a.seed a.s a.start a.alignment a.zero).thenDo fun rem =>
    (guardAt a.seed rem.1 .equal a.alignment a.zero).thenDo fun check =>
      if check.2 then Run.yield none
      else
        (paddingAt a.seed check.1 rem.2 a.alignment a.zero).thenDo fun pad =>
          (wordAt a.seed pad.1 .plus a.start pad.2).thenDo fun address =>
            (wordAt a.seed address.1 .plus address.2 a.amount).thenDo fun next =>
              (withinAt a.seed next.1 a.start address.2 next.2 a.limit).thenDo fun allowed =>
                if allowed.2 then
                  (wordAt a.seed allowed.1 .minus next.2 a.start).thenDo fun charged =>
                    Run.yield (some (charged.1.env address.2,charged.1.env next.2,charged.1.env charged.2))
                else Run.yield none

theorem guarded_words (r : ArenaRequest) (a : GuardedSite r) :
    Finishes (guardedAt r a) (computedReply r) := by
  have capacity : Available a.s (9+2) := a.room
  obtain ⟨pre,rem,first,space,old,remainder⟩ := safe_remainder a.seed capacity a.p a.a a.z
  obtain ⟨clause,test,room,keep⟩ := guard_step a.seed .equal space (old.old a.a) (old.old a.z)
  unfold guardedAt computedReply
  apply finishes_then first
  apply finishes_then test
  by_cases zero : r.alignment = 0
  · simp only [GuardOp.test,zero,beq_self_eq_true,ite_true]
    exact finishes_yield _
  have before := old.trans keep
  simp only [GuardOp.test,beq_eq_false_iff_ne.mpr zero,Bool.false_eq_true,ite_false] at remainder ⊢
  obtain ⟨padded,pad,run,left,h,padValue⟩ :=
    checked_padding a.seed room (keep.old remainder) (before.old a.a) (before.old a.z)
  have early := before.trans h
  obtain ⟨addr,i,add,mid,g,address⟩ := word_step a.seed .plus left (early.old a.p) padValue
    (v := r.cursor+padWord r.cursor r.alignment) rfl
  let base := r.cursor+padWord r.cursor r.alignment
  obtain ⟨after,j,inc,last,f,cursor⟩ := word_step a.seed .plus mid address (g.old (early.old a.n))
    (v := base+r.bytes) rfl
  have all := early.trans (g.trans f)
  obtain ⟨final,guards,available,k⟩ :=
    checked_bounds a.seed last (all.old a.p) (f.old address) cursor (all.old a.bound)
  apply finishes_then run
  apply finishes_then add
  apply finishes_then inc
  apply finishes_then guards
  change Finishes (if fitsWord r.cursor base (base+r.bytes) r.limit then _ else _) _
  split
  · obtain ⟨t,work,charge,_,kept,value⟩ := word_step a.seed .minus available
      (k.old cursor) (k.old (all.old a.p)) (v := base+r.bytes-r.cursor) rfl
    apply finishes_then charge
    simp only [(kept.old (k.old (f.old address))).read,(kept.old (k.old cursor)).read,value.read]
    exact finishes_yield _
  · exact finishes_yield _

theorem comparisons_link (r : ArenaRequest) (a : GuardedSite r) (caller : Caller) :
    ∃ q, ∀ k ≥ q,
      (guardedAt r a).step k = callLinked r.cursor r.bytes r.limit r.alignment caller ∧
      (guardedAt r a).report k = callLinked r.cursor r.bytes r.limit r.alignment caller := by
  rw [linked_dispatch,← computed_dispatch r]
  exact guarded_words r a

theorem guarded_layout (r : ArenaRequest) (a : GuardedSite r) (b : ArenaBump)
    (check : check_arena_bump r b = true) :
    Finishes (guardedAt r a) (some (b.address,b.next,b.work)) ∧
    b.address.toNat % r.alignment.toNat = 0 ∧ b.work.toNat = b.next.toNat-r.cursor.toNat := by
  obtain ⟨reply,layout⟩ := dispatched_bump r b check
  rw [← reply,← computed_dispatch r]
  exact ⟨guarded_words r a,layout⟩

abbrev GuardedSites := List UInt64 → (r : ArenaRequest) → GuardedSite r

noncomputable def guardSteps (sites : GuardedSites) (k : Nat) : Edge :=
  fun h r => ((guardedAt r (sites h r)).step k).map some

noncomputable def guardReports (sites : GuardedSites) (k : Nat) : Edge :=
  fun h r => ((guardedAt r (sites h r)).report k).map some

theorem comparisons_total (s : Scope) (sites : GuardedSites) (callers : List UInt64 → Caller)
    (history : List UInt64) (p : UInt64) (jobs : Schedule Program) :
    ∃ bs last value q,
      ((∃ body, Selected s p jobs bs last body ∧
        value = charge (bs.map fun b => b.work.toNat).sum
          (viaPrelude (arena s.limit.toNat) body (finish (arena s.limit.toNat)) last.toNat)) ∨
      (∃ denied, FirstRefusal s p jobs bs last denied ∧
        value = (⟨(.value s.limit.toNat,last.toNat),(bs.map fun b => b.work.toNat).sum⟩ : Result))) ∧
      linkedRun s callers history p jobs = some value ∧
      ∀ k ≥ q, routed s (guardSteps sites k) history p jobs = some (some value) ∧
        routed s (guardReports sites k) history p jobs = some (some value) := by
  obtain ⟨q,run⟩ := routed_agree s callers (guardSteps sites) (by
    intro h r
    obtain ⟨q,link⟩ := comparisons_link r (sites h r) (callers h)
    refine ⟨q,?_⟩
    intro k hk
    rw [guardSteps,(link k hk).1,linked_dispatch,Option.map_some]) history p jobs
  obtain ⟨u,report⟩ := routed_agree s callers (guardReports sites) (by
    intro h r
    obtain ⟨q,link⟩ := comparisons_link r (sites h r) (callers h)
    refine ⟨q,?_⟩
    intro k hk
    rw [guardReports,(link k hk).2,linked_dispatch,Option.map_some]) history p jobs
  obtain ⟨bs,last,out⟩ := linked_total s callers history p jobs
  rcases out with ⟨body,ok,linked⟩ | ⟨denied,stop,linked⟩
  · refine ⟨bs,last,_,max q u,Or.inl ⟨body,ok,rfl⟩,linked,?_⟩
    intro k hk
    rw [run k (by omega),report k (by omega),linked]
    exact ⟨rfl,rfl⟩
  · refine ⟨bs,last,_,max q u,Or.inr ⟨denied,stop,rfl⟩,linked,?_⟩
    intro k hk
    rw [run k (by omega),report k (by omega),linked]
    exact ⟨rfl,rfl⟩

end Vesper.ArenaCorrespondence
