namespace Resumption.Vesper.Transfer

-- The instruction builder and the machine selector use different numeric
-- code spaces. The selection proof below evaluates both emitted selectors.
inductive WordOp where
  | plus | minus | remainder

def WordOp.source : WordOp → UInt32
  | .plus => 1
  | .minus => 2
  | .remainder => 6

def WordOp.selected : WordOp → UInt64
  | .plus => 1
  | .minus => 2
  | .remainder => 49

def WordOp.value (x y : UInt64) : WordOp → Option UInt64
  | .plus => some (x+y)
  | .minus => some (x-y)
  | .remainder => if y == 0 then none else some (x%y)

abbrev scalar64 : UInt32 := 4
abbrev wordBits : UInt64 := 64
abbrev declined : UInt64 := 18446744073709551615

def decodeOp (i : InstData) : Option WordOp :=
  if integer_width i.ty != wordBits then none
  else if division_op i == WordOp.remainder.selected then some .remainder
  else if binary_op i == WordOp.plus.selected then some .plus
  else if binary_op i == WordOp.minus.selected then some .minus
  else none

theorem choose_word (i : InstData) (op : WordOp)
    (shape : i.cat = binaryCat) (code : i.op = op.source) (ty : i.ty = scalar64) :
    decodeOp i = some op ∧
    (binary_op i,division_op i) = match op with
      | .remainder => (declined,op.selected)
      | _ => (op.selected,declined) := by
  cases i with
  | mk kind tag type _ _ _ _ _ _ _ _ _ _ _ _ _ _ =>
    simp only at shape code ty
    subst kind tag type
    cases op <;> exact ⟨rfl,rfl⟩

structure MachineState where
  b : Builder
  env : UInt32 → UInt64

structure SSAWord (st : MachineState) (id : UInt32) (v : UInt64) : Prop where
  valid : InRange id st.b.f.vals.size
  ty : «Func::value_type» st.b.f id = scalar64
  read : st.env id = v

def observeWord (env : UInt32 → UInt64) (out : UInt32 × Builder) : Option UInt64 := do
  let f := out.2.f
  let inst := «Func::value_inst» f out.1
  let op ← decodeOp («Func::inst» f inst)
  let x := «Func::arg» f inst 0
  let y := «Func::arg» f inst 1
  WordOp.value (env x) (env y) op

theorem read_word (s : MachineState) (x y : UInt32) (l r : UInt64) (op : WordOp)
    (left : SSAWord s x l) (right : SSAWord s y r) (room : Room s.b 2)
    (out : UInt32 × Builder)
    (saved : Generated s.b (binData s.b op.source x) #[x,y] («Builder::ty_of» s.b x) out) :
    observeWord s.env out = WordOp.value l r op := by
  have type : «Builder::ty_of» s.b x = scalar64 := left.ty
  obtain ⟨cat,code,ty,_⟩ := saved.data
  have select := (choose_word («Func::inst» out.2.f out.2.last) op cat code (ty.trans type)).1
  obtain ⟨a,b⟩ := generated_pair saved room
  simp only [observeWord,saved.owner,select,Option.bind_eq_bind,Option.bind_some,a,b,left.read,right.read]

-- A finite computation has one interpretation using executable CFG
-- equations and another using the framework's fuel companions.
structure Run (α : Type) where
  step : Nat → Option α
  report : Nat → Option α

def Run.yield (x : α) : Run α := ⟨fun _ => some x,fun _ => some x⟩

def Run.thenDo (m : Run α) (next : α → Run β) : Run β :=
  ⟨fun k => (m.step k).bind fun x => (next x).step k,
   fun k => (m.report k).bind fun x => (next x).report k⟩

def Finishes (m : Run α) (x : α) : Prop :=
  ∃ q, ∀ k ≥ q, m.step k = some x ∧ m.report k = some x

theorem finishes_yield (x : α) : Finishes (Run.yield x) x := ⟨0,fun _ _ => ⟨rfl,rfl⟩⟩

theorem finishes_then {m : Run α} {x : α} {next : α → Run β} {y : β}
    (first : Finishes m x) (rest : Finishes (next x) y) : Finishes (m.thenDo next) y := by
  obtain ⟨q,before⟩ := first
  obtain ⟨p,after⟩ := rest
  refine ⟨max p q,?_⟩
  intro k h
  obtain ⟨a,b⟩ := before k (by omega)
  simp only [Run.thenDo,a,b,Option.bind_some]
  exact after k (by omega)

def updateWord (s : MachineState) (out : UInt32 × Builder) :
    Option (MachineState × UInt32) := do
  let v ← observeWord s.env out
  pure (⟨out.2,fun id => if id = out.1 then v else s.env id⟩,out.1)

noncomputable def wordAt (seeds : ArithmeticSeeds) (s : MachineState) (op : WordOp) (x y : UInt32) :
    Run (MachineState × UInt32) :=
  ⟨fun k => updateWord s (binaryAt seeds k s.b op.source x y),
    fun k => («Builder::binary$fuel» (m := Option) k s.b op.source x y).bind (updateWord s)⟩

structure Available (s : MachineState) (n : Nat) : Prop where
  ready : Ready s.b
  writable : Writable s.b
  inside : s.b.position.toNat < s.b.f.blocks.size
  insts : s.b.f.insts.size+n ≤ invalid.toNat
  vals : s.b.f.vals.size+n ≤ invalid.toNat
  args : s.b.f.args.size+2*n < 2^32
  results : s.b.f.results.size+n ≤ 2^32

theorem available_step {s : MachineState} {n : Nat} (available : Available s (n+1)) : Room s.b 2 := by
  obtain ⟨r,w,i,f,v,a,t⟩ := available
  exact ⟨r,w,i,by omega,by omega,by omega,by omega⟩

theorem available_less {s : MachineState} {m n : Nat} (available : Available s n)
    (smaller : m ≤ n) : Available s m := by
  obtain ⟨r,w,i,f,v,a,t⟩ := available
  exact ⟨r,w,i,by omega,by omega,by omega,by omega⟩

structure Preserved (s t : MachineState) : Prop where
  kept : Extends s.b t.b
  old : ∀ {id v}, SSAWord s id v → SSAWord t id v

theorem previous_value {s t : MachineState} {d : InstData} {ty : UInt32} {x y : UInt32} {v : UInt64}
    {id : UInt32} (room : Room s.b 2)
    (saved : Generated s.b d #[x,y] ty (id,t.b))
    (env : t.env = fun k => if k = id then v else s.env k) :
    Preserved s t := by
  refine ⟨saved.preserves,?_⟩
  intro k value live
  have bounds := live.valid.2
  have index : id.toNat = s.b.f.vals.size := by
    have fresh : id = answerId s.b.f := saved.newId
    rw [fresh]
    exact narrow _ (Nat.lt_trans room.vals invalid.toNat_lt)
  have before : k ≠ id := by intro same; rw [same] at bounds; omega
  have values : t.b.f.vals = s.b.f.vals.push ⟨resultKind,t.b.last,0,ty⟩ := saved.values
  refine ⟨⟨live.valid.1,by rw [values,Array.size_push]; omega⟩,?_,?_⟩
  · have kept : «Func::val» t.b.f k = «Func::val» s.b.f k := by
      simp only [«Func::val»,«$block_Func::val_0»,widen,values,Array.getElem?_push_lt bounds,
        Array.getElem?_eq_getElem bounds]
    have same : «Func::value_type» t.b.f k = «Func::value_type» s.b.f k := by
      simp only [«Func::value_type»,«$block_Func::value_type_0»,kept]
    exact same.trans live.ty
  · simp only [env,ite_eq_right before,live.read]

theorem available_next {s t : MachineState} {n : Nat} {d : InstData} {ty : UInt32} {x y id : UInt32}
    (room : Available s (n+1))
    (saved : Generated s.b d #[x,y] ty (id,t.b)) :
    Available t n := by
  have a : t.b.f.vals.size = s.b.f.vals.size+1 := by
    have eq := saved.values
    simpa using congrArg Array.size eq
  have b : t.b.f.args.size = s.b.f.args.size+2 := by simpa using congrArg Array.size saved.args
  have c : t.b.f.results.size = s.b.f.results.size+1 := by simpa using congrArg Array.size saved.results
  have d : t.b.f.insts.size = s.b.f.insts.size+1 := saved.count
  have pos : t.b.position = s.b.position := saved.preserves.position
  have len : t.b.f.blocks.size = s.b.f.blocks.size := saved.preserves.blocks
  obtain ⟨_,_,inside,insts,vals,args,results⟩ := room
  exact ⟨saved.preserves.ready,saved.preserves.writable,by rw [pos,len]; exact inside,
    by omega,by omega,by omega,by omega⟩

theorem word_step (seeds : ArithmeticSeeds) (op : WordOp)
    {s : MachineState} {x y : UInt32} {l r v : UInt64} {n : Nat}
    (room : Available s (n+1)) (left : SSAWord s x l) (right : SSAWord s y r)
    (success : WordOp.value l r op = some v) :
    ∃ t id, Finishes (wordAt seeds s op x y) (t,id) ∧ Available t n ∧
      Preserved s t ∧ SSAWord t id v := by
  have code : op.source ≠ 0 ∧ ¬op.source > lastBinary := by cases op <;> decide
  obtain ⟨⟨q,run⟩,saved,_⟩ := binary_stored _ _ _ _ (available_step room) code left.valid right.valid seeds
  let out := oneAnswer (binOutput s.b op.source x y)
  let t : MachineState := ⟨out.2,fun k => if k = out.1 then v else s.env k⟩
  have reads := (read_word s x y l r op left right (available_step room) _ saved).trans success
  have known : updateWord s out = some (t,out.1) := by
    unfold out
    simp only [updateWord,reads,Option.bind_eq_bind,Option.bind_some]
    rfl
  refine ⟨t,out.1,⟨q,?_⟩,available_next (d := binData s.b op.source x) (ty := «Builder::ty_of» s.b x)
      (x := x) (y := y) (id := out.1) room saved,
    previous_value (d := binData s.b op.source x) (ty := «Builder::ty_of» s.b x)
      (x := x) (y := y) (id := out.1) (v := v) (available_step room) saved rfl,
    ⟨saved.valid,saved.kind.trans left.ty,?_⟩⟩
  · intro k h
    obtain ⟨step,evidence⟩ := run k h
    simp only [wordAt,step,evidence,Option.bind_some]
    exact ⟨known,known⟩
  · simp only [t,ite_true]

theorem Preserved.trans {a b c : MachineState} (p : Preserved a b) (q : Preserved b c) :
    Preserved a c := ⟨p.kept.trans q.kept,fun x => q.old (p.old x)⟩

-- With an actual zero divisor the selector still chooses unsigned
-- remainder. The arithmetic interpretation rejects evaluation in that case.
theorem zero_remainder (s : MachineState) (x y : UInt32) (l : UInt64)
    (left : SSAWord s x l) (right : SSAWord s y 0) (room : Room s.b 2)
    (out : UInt32 × Builder)
    (saved : Generated s.b (binData s.b WordOp.remainder.source x)
      #[x,y] («Builder::ty_of» s.b x) out) :
    observeWord s.env out = none := by
  rw [read_word _ _ _ _ _ .remainder left right room out saved]
  rfl

noncomputable def alignWord (seed : ArithmeticSeeds) (s : MachineState)
    (cursor alignment zero : UInt32) : Run (MachineState × UInt32) :=
  (wordAt seed s .remainder cursor alignment).thenDo fun p =>
    if p.1.env p.2 == 0 then Run.yield (p.1,zero)
    else wordAt seed p.1 .minus alignment p.2

def padWord (p alignment : UInt64) :=
  if p % alignment == 0 then 0 else alignment - (p % alignment)

theorem align_word (seed : ArithmeticSeeds) {s : MachineState} {cursor alignment zero : UInt32}
    {p a : UInt64} {n : Nat} (room : Available s (n+2))
    (start : SSAWord s cursor p) (align : SSAWord s alignment a)
    (z : SSAWord s zero 0) (positive : a ≠ 0) :
    ∃ t id, Finishes (alignWord seed s cursor alignment zero) (t,id) ∧
      Available t n ∧ Preserved s t ∧ SSAWord t id (padWord p a) := by
  have safe : WordOp.value p a .remainder = some (p % a) := by simp [WordOp.value,positive]
  obtain ⟨t,i,run,space,old,read⟩ := word_step seed .remainder room start align safe
  unfold alignWord padWord
  cases test : p % a == 0
  · obtain ⟨u,j,sub,valid,keep,val⟩ :=
      word_step seed .minus space (old.old align) read (v := a - (p%a)) rfl
    refine ⟨u,j,finishes_then run ?_,valid,old.trans keep,?_⟩
    · simp only [read.read,test,Bool.false_eq_true,ite_false]; exact sub
    · exact val
  · refine ⟨t,zero,finishes_then run ?_,available_less space (by omega),old,old.old z⟩
    simp only [read.read,test,ite_true]
    exact finishes_yield _

noncomputable def bumpWords (seed : ArithmeticSeeds) (s : MachineState)
    (cursor alignment zero amount : UInt32) : Run (MachineState × UInt32 × UInt32) :=
  (alignWord seed s cursor alignment zero).thenDo fun pad =>
    (wordAt seed pad.1 .plus cursor pad.2).thenDo fun address =>
      (wordAt seed address.1 .plus address.2 amount).thenDo fun next =>
        Run.yield (next.1,address.2,next.2)

theorem bump_words (seed : ArithmeticSeeds) {s : MachineState}
    {cursor alignment zero amount : UInt32} {p a bytes : UInt64} {n : Nat}
    (room : Available s (n+4)) (start : SSAWord s cursor p) (align : SSAWord s alignment a)
    (z : SSAWord s zero 0) (size : SSAWord s amount bytes) (positive : a ≠ 0) :
    ∃ t addr next, Finishes (bumpWords seed s cursor alignment zero amount) (t,addr,next) ∧
      Available t n ∧ Preserved s t ∧ SSAWord t addr (p+padWord p a) ∧
      SSAWord t next (p+padWord p a+bytes) := by
  obtain ⟨u,i,pad,left,h,read⟩ := align_word seed room start align z positive
  obtain ⟨v,addr,add,mid,g,addrRead⟩ :=
    word_step seed .plus left (h.old start) read (v := p+padWord p a) rfl
  obtain ⟨t,next,inc,last,f,nextRead⟩ :=
    word_step seed .plus mid addrRead (g.old (h.old size)) (v := p+padWord p a+bytes) rfl
  refine ⟨t,addr,next,?_,last,h.trans (g.trans f),f.old addrRead,nextRead⟩
  unfold bumpWords
  exact finishes_then pad (finishes_then add (finishes_then inc (finishes_yield _)))
end Resumption.Vesper.Transfer

namespace Vesper.ArenaCorrespondence
open HandlerGrades Resumption.Vesper.Transfer

abbrev bumpBudget : Nat := 5

-- The operands are supplied as live 64-bit SSA identifiers. They may
-- alias when their values agree. No result identifier is assumed.
structure DynamicSite (r : ArenaRequest) where
  s : MachineState
  seed : ArithmeticSeeds
  start : UInt32
  alignment : UInt32
  amount : UInt32
  limit : UInt32
  zero : UInt32
  ready : Available s bumpBudget
  p : SSAWord s start r.cursor
  a : SSAWord s alignment r.alignment
  n : SSAWord s amount r.bytes
  bound : SSAWord s limit r.limit
  z : SSAWord s zero 0

def fitsWord (start addr next limit : UInt64) : Bool :=
  start ≤ addr && addr ≤ next && next ≤ limit

-- Arithmetic is evaluated by reading the stored instruction, selecting
-- the native operation and fetching both SSA inputs. The guard and option
-- construction are semantic control flow, checked against dispatch_arena.
noncomputable def dynamicAt (r : ArenaRequest) (a : DynamicSite r) : Run Reply :=
  if a.s.env a.alignment == 0 then Run.yield none
  else
    (bumpWords a.seed a.s a.start a.alignment a.zero a.amount).thenDo fun out =>
      let (s,address,next) := out
      if fitsWord (s.env a.start) (s.env address) (s.env next) (s.env a.limit) then
        (wordAt a.seed s .minus next a.start).thenDo fun charged =>
          let (t,work) := charged
          Run.yield (some (t.env address,t.env next,t.env work))
      else Run.yield none

def computedReply (r : ArenaRequest) : Reply :=
  let address := r.cursor + padWord r.cursor r.alignment
  let next := address + r.bytes
  if r.alignment == 0 then none
  else if fitsWord r.cursor address next r.limit then some (address,next,next-r.cursor)
  else none

theorem computed_dispatch (r : ArenaRequest) :
    computedReply r = dispatch_arena r.cursor r.bytes r.limit r.alignment := by
  by_cases zero : r.alignment = 0
  · simp [computedReply,zero,dispatch_arena,Id.run,pure,bind]
  by_cases remainder : r.cursor % r.alignment = 0 <;>
    simp [computedReply,fitsWord,padWord,dispatch_arena,Id.run,pure,bind,zero,remainder,and_assoc] <;> split <;> rfl

theorem dynamic_words (r : ArenaRequest) (a : DynamicSite r) :
    Finishes (dynamicAt r a) (computedReply r) := by
  unfold dynamicAt computedReply
  rw [a.a.read]
  by_cases zero : r.alignment = 0
  · simp only [zero,beq_self_eq_true,ite_true]; exact finishes_yield _
  have space : Available a.s (1+4) := a.ready
  obtain ⟨s,addr,next,steps,last,early,address,cursor⟩ :=
    bump_words a.seed space a.p a.a a.z a.n zero
  have p := early.old a.p
  have limit := early.old a.bound
  simp only [beq_eq_false_iff_ne.mpr zero,Bool.false_eq_true,ite_false]
  apply finishes_then steps
  simp only [p.read,limit.read,address.read,cursor.read]
  split
  · obtain ⟨t,work,charge,_,keep,value⟩ := word_step a.seed .minus last cursor p
      (v := r.cursor+padWord r.cursor r.alignment+r.bytes-r.cursor) rfl
    apply finishes_then charge
    simp only [(keep.old address).read,(keep.old cursor).read,value.read]
    exact finishes_yield _
  · exact finishes_yield _

theorem dynamic_link (r : ArenaRequest) (a : DynamicSite r) (caller : Caller) :
    ∃ q, ∀ k ≥ q,
      (dynamicAt r a).step k = callLinked r.cursor r.bytes r.limit r.alignment caller ∧
      (dynamicAt r a).report k = callLinked r.cursor r.bytes r.limit r.alignment caller := by
  rw [linked_dispatch,← computed_dispatch r]
  exact dynamic_words r a

theorem computed_layout (r : ArenaRequest) (a : DynamicSite r) (b : ArenaBump)
    (check : check_arena_bump r b = true) :
    Finishes (dynamicAt r a) (some (b.address,b.next,b.work)) ∧
    b.address.toNat % r.alignment.toNat = 0 ∧ b.work.toNat = b.next.toNat-r.cursor.toNat := by
  obtain ⟨reply,layout⟩ := dispatched_bump r b check
  rw [← reply,← computed_dispatch r]
  exact ⟨dynamic_words r a,layout⟩

abbrev DynamicSites := List UInt64 → (r : ArenaRequest) → DynamicSite r

noncomputable def wordSteps (sites : DynamicSites) (k : Nat) : Edge :=
  fun h r => ((dynamicAt r (sites h r)).step k).map some

noncomputable def wordReports (sites : DynamicSites) (k : Nat) : Edge :=
  fun h r => ((dynamicAt r (sites h r)).report k).map some

theorem computed_total (s : Scope) (sites : DynamicSites) (callers : List UInt64 → Caller)
    (history : List UInt64) (p : UInt64) (jobs : Schedule Program) :
    ∃ bs last value q,
      ((∃ body, Selected s p jobs bs last body ∧
        value = charge (bs.map fun b => b.work.toNat).sum
          (viaPrelude (arena s.limit.toNat) body (finish (arena s.limit.toNat)) last.toNat)) ∨
      (∃ denied, FirstRefusal s p jobs bs last denied ∧
        value = (⟨(.value s.limit.toNat,last.toNat),(bs.map fun b => b.work.toNat).sum⟩ : Result))) ∧
      linkedRun s callers history p jobs = some value ∧
      ∀ k ≥ q, routed s (wordSteps sites k) history p jobs = some (some value) ∧
        routed s (wordReports sites k) history p jobs = some (some value) := by
  obtain ⟨q,run⟩ := routed_agree s callers (wordSteps sites) (by
    intro h r
    obtain ⟨q,link⟩ := dynamic_link r (sites h r) (callers h)
    refine ⟨q,?_⟩
    intro k hk
    rw [wordSteps,(link k hk).1,linked_dispatch,Option.map_some]) history p jobs
  obtain ⟨u,report⟩ := routed_agree s callers (wordReports sites) (by
    intro h r
    obtain ⟨q,link⟩ := dynamic_link r (sites h r) (callers h)
    refine ⟨q,?_⟩
    intro k hk
    rw [wordReports,(link k hk).2,linked_dispatch,Option.map_some]) history p jobs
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
