namespace Resumption.Vesper.Scalar
open ResumeEquations Transfer Temporaries


abbrev LocalSearch := UInt64 → UInt64 → Body → UInt64

def searchPass (seed : LocalSearch) : Nat → LocalSearch
  | 0 => seed
  | n+1 => openLookupLocal1 (searchPass seed n)

def lookupLocalAt (seed : LocalSearch) (k : Nat) := openLookupLocal (searchPass seed k)

-- The newest binding shadows every earlier occurrence of its name.
def recentSlot (body : Body) (name : UInt64) : Nat → UInt64
  | 0 => absentOffset
  | n+1 =>
    if body.snames[n]? = some name then body.sslots[n]?.getD 0 else recentSlot body name n

theorem lookup_loop (seed : LocalSearch) (body : Body) (name : UInt64) (n : Nat)
    (bound : n ≤ body.snames.size) (fits : n < 2^64) :
    Stable (fun k => searchPass seed k n.toUInt64 name body)
      (fun k => «$block_Body::lookup_1$fuel» k n.toUInt64 name body)
      (recentSlot body name n) := by
  induction n with
  | zero =>
    refine ⟨3,?_⟩
    intro k hk
    obtain ⟨m,rfl⟩ : ∃ m, k = m+3 := ⟨k-3,by omega⟩
    dsimp only
    rw [searchPass,«$block_Body::lookup_1$fuel»]
    simp only [openLookupLocal1,«$block_Body::lookup_3$fuel»,«$block_Body::lookup_2$fuel»,
      show Nat.toUInt64 0 = 0 from rfl,beq_self_eq_true,ite_true]
    exact ⟨rfl,rfl⟩
  | succ n ih =>
    obtain ⟨q,later⟩ := ih (by omega) (by omega)
    refine ⟨q+5,?_⟩
    intro k hk
    obtain ⟨m,rfl⟩ : ∃ m, k = m+5 := ⟨k-5,by omega⟩
    have size : (n+1).toUInt64.toNat = n+1 := Nat.mod_eq_of_lt fits
    have neq : (n+1).toUInt64 ≠ 0 := by
      intro h
      rw [h,UInt64.toNat_zero] at size
      omega
    have sub : (n+1).toUInt64 - 1 = n.toUInt64 := by
      rw [show (n+1).toUInt64 = n.toUInt64+1 from UInt64.ofNat_add n 1,UInt64.add_sub_cancel]
    have index : n.toUInt64.toNat = n := Nat.mod_eq_of_lt (by omega)
    have address : at64 body.sslots n.toUInt64 = body.sslots[n]?.getD 0 := by
      simp only [at64,«$block_at64_0»,index]
      cases body.sslots[n]? <;> rfl
    have guard : (at64 body.snames n.toUInt64 == name) = true ↔ body.snames[n]? = some name := by
      simp only [at64,«$block_at64_0»,index,Array.getElem?_eq_getElem bound,Option.some.injEq]
      rw [beq_iff_eq]
      rfl
    dsimp only
    rw [searchPass,«$block_Body::lookup_1$fuel»]
    by_cases hit : body.snames[n]? = some name
    · simp only [openLookupLocal1,«$block_Body::lookup_4$fuel»,«$block_Body::lookup_5$fuel»,
        «$block_Body::lookup_7$fuel»,beq_eq_false_iff_ne.mpr neq,Bool.false_eq_true,ite_false,
        sub,guard,address,recentSlot,ite_eq_left hit]
      exact ⟨rfl,rfl⟩
    · simp only [openLookupLocal1,«$block_Body::lookup_4$fuel»,«$block_Body::lookup_5$fuel»,
        «$block_Body::lookup_8$fuel»,«$block_Body::lookup_9$fuel»,beq_eq_false_iff_ne.mpr neq,
        Bool.false_eq_true,ite_false,sub,guard,recentSlot,ite_eq_right hit]
      exact ⟨(later (m+4) (by omega)).1,(later m (by omega)).2⟩

def boundSlot (body : Body) (name : UInt64) := recentSlot body name body.snames.size

theorem lookup_local_exact (seed : LocalSearch) (body : Body) (name : UInt64)
    (fits : body.snames.size < 2^64) :
    Stable (fun k => lookupLocalAt seed k body name)
      (fun k => «Body::lookup$fuel» k body name) (boundSlot body name) := by
  obtain ⟨q,run⟩ := lookup_loop seed body name _ (Nat.le_refl _) fits
  refine ⟨q+2,?_⟩
  intro k hk
  obtain ⟨m,rfl⟩ : ∃ m, k = m+2 := ⟨k-2,by omega⟩
  simp only [lookupLocalAt,openLookupLocal,«Body::lookup$fuel»,«$block_Body::lookup_0$fuel»]
  exact ⟨(run (m+2) (by omega)).1,(run m (by omega)).2⟩

structure Scoped (body : Body) : Prop where
  names : body.sslots.size = body.snames.size
  slots : body.saddr.size = body.svar.size
  registers : body.sreg.size = body.svar.size
  captures : body.scapture_size.size = body.svar.size
  bound : body.sbound.size = body.svar.size
  indices : ∀ j : Nat, j < body.snames.size →
    (body.sslots[j]?.getD 0).toNat < body.svar.size
  width : body.svar.size < 2^64

theorem slot_origin (body : Body) (name : UInt64) (n : Nat) (bound : n ≤ body.snames.size) :
    (recentSlot body name n = absentOffset ∧ ∀ j : Nat, j < n → body.snames[j]? ≠ some name) ∨
    ∃ j : Nat, j < n ∧ body.snames[j]? = some name ∧
      recentSlot body name n = body.sslots[j]?.getD 0 ∧
      ∀ k : Nat, j < k → k < n → body.snames[k]? ≠ some name := by
  induction n with
  | zero => exact .inl ⟨rfl,fun _ h => (Nat.not_lt_zero _ h).elim⟩
  | succ n ih =>
    rw [recentSlot]
    by_cases hit : body.snames[n]? = some name
    · rw [ite_eq_left hit]
      exact .inr ⟨n,Nat.lt_succ_self _,hit,rfl,fun _ h k => by omega⟩
    rw [ite_eq_right hit]
    rcases ih (by omega) with absent | present
    · left
      refine ⟨absent.1,?_⟩
      intro j h
      by_cases eq : j = n
      · exact eq ▸ hit
      · exact absent.2 j (by omega)
    · obtain ⟨j,old,found,value,last⟩ := present
      right
      refine ⟨j,by omega,found,value,?_⟩
      intro k lt h
      by_cases eq : k = n
      · exact eq ▸ hit
      · exact last k lt (by omega)


theorem slot_presence (body : Body) (name : UInt64) (ready : Scoped body) :
    (boundSlot body name = absentOffset ↔ ∀ j : Nat, j < body.snames.size →
      body.snames[j]? ≠ some name) ∧
    (boundSlot body name ≠ absentOffset → (boundSlot body name).toNat < body.svar.size) := by
  unfold boundSlot
  rcases slot_origin body name body.snames.size (Nat.le_refl _) with missing | present
  · exact ⟨⟨fun _ => missing.2,fun _ => missing.1⟩,fun h => (h missing.1).elim⟩
  obtain ⟨j,inside,hit,slot,_⟩ := present
  have bound := ready.indices j inside
  have valid : (body.sslots[j]?.getD 0) ≠ absentOffset := by
    have width := ready.width
    intro bad
    rw [bad] at bound
    have last : absentOffset.toNat+1 = 2^64 := by decide
    omega
  rw [slot]
  exact ⟨⟨fun h => (valid h).elim,fun miss => (miss j inside hit).elim⟩,fun _ => bound⟩

def slotBody (body : Body) (var : UInt32) (size : UInt64) (addr : UInt32) (reg : Bool) :=
  {body with
    svar := body.svar.push var
    scapture_size := body.scapture_size.push size
    saddr := body.saddr.push addr
    sreg := body.sreg.push (if reg then 1 else 0)
    sbound := body.sbound.push 0}

theorem new_slot_exact (body : Body) (var : UInt32) (size : UInt64) (addr : UInt32) (reg : Bool) :
    «Body::new_slot» body var size addr reg =
      (body.svar.size.toUInt64,slotBody body var size addr reg) := by
  cases reg <;> rfl

def localBinding (body : Body) (name : UInt64) (var : UInt32) (reg : Bool) :=
  {slotBody body var 0 invalid reg with
    snames := body.snames.push name
    sslots := body.sslots.push body.svar.size.toUInt64}

theorem slot_installed (body : Body) (name : UInt64) (var : UInt32) (reg : Bool)
    (ready : Scoped body) (fits : body.svar.size+1 < 2^64) :
    Scoped (localBinding body name var reg) := by
  constructor
  · simp only [localBinding,Array.size_push,ready.names]
  · simp only [localBinding,slotBody,Array.size_push,ready.slots]
  · simp only [localBinding,slotBody,Array.size_push,ready.registers]
  · simp only [localBinding,slotBody,Array.size_push,ready.captures]
  · simp only [localBinding,slotBody,Array.size_push,ready.bound]
  · intro j inside
    simp only [localBinding,slotBody,Array.size_push] at inside ⊢
    by_cases eq : j = body.snames.size
    · rw [eq,← ready.names,Array.getElem?_push_size]
      have size : body.svar.size.toUInt64.toNat = body.svar.size := Nat.mod_eq_of_lt ready.width
      exact Nat.lt_succ_of_le (Nat.le_of_eq size)
    · have old : j < body.snames.size := by omega
      have bound : j < body.sslots.size := by rw [ready.names]; exact old
      rw [Array.getElem?_push_lt bound,← Array.getElem?_eq_getElem bound]
      exact Nat.lt_succ_of_lt (ready.indices j old)
  · simpa only [localBinding,slotBody,Array.size_push] using fits

theorem slot_prefix (body : Body) (name key : UInt64) (var : UInt32) (reg : Bool)
    (ready : Scoped body) (n : Nat) (inside : n ≤ body.snames.size) :
    recentSlot (localBinding body name var reg) key n = recentSlot body key n := by
  induction n with
  | zero => rfl
  | succ n ih =>
    have slot : n < body.sslots.size := by rw [ready.names]; exact inside
    have index : n < body.snames.size := inside
    rw [recentSlot,recentSlot,ih (by omega)]
    simp only [localBinding,Array.getElem?_push_lt slot,Array.getElem?_push_lt index,
      Array.getElem?_eq_getElem index,Array.getElem?_eq_getElem slot]

theorem slot_resolves (body : Body) (name key : UInt64) (var : UInt32) (reg : Bool)
    (ready : Scoped body) :
    boundSlot (localBinding body name var reg) key =
      if name = key then body.svar.size.toUInt64 else boundSlot body key := by
  unfold boundSlot
  rw [show (localBinding body name var reg).snames.size = body.snames.size+1 from
    Array.size_push (xs := body.snames) name,recentSlot,slot_prefix _ _ _ _ _ ready _ (Nat.le_refl _)]
  have slot : (body.sslots.push body.svar.size.toUInt64)[body.snames.size]? =
      some body.svar.size.toUInt64 := by rw [← ready.names,Array.getElem?_push_size]
  simp only [localBinding,Array.getElem?_push_size,slot,Option.some.injEq,Option.getD_some]


-- The extracted loop carries the iteration variable and its source index
-- separately. Preserve both across binding, including the spill continuation.
structure NestedLocalRow where
  index : UInt64
  stop : UInt64
  key : UInt64
  name : UInt64
  lane : UInt64
  kind : UInt64
  size : UInt64
  treeStart : UInt64
  treeLength : UInt64
  ptr : Ty
  names : U
  rest : Words

abbrev LocalAnswer := Unit × Body × SessionBuilder × Words × U
abbrev SlotTail := UInt64 → UInt64 → UInt64 → UInt64 → UInt64 → UInt64 → UInt64 → UInt64 → UInt64 →
  Bool → Ty → SessionBuilder → U → Body → Words → LocalAnswer

def throughBinding (search : LocalSearch) (seed : Seeds) (tail : SlotTail) (k : Nat)
    (r : NestedLocalRow) (body : Body) (b : SessionBuilder) :=
  openGraphLocals6 (lookupLocalAt search k) (initializedAt seed k) tail r.index r.stop r.key
    r.name r.lane r.kind r.size r.treeStart r.treeLength r.ptr b r.names body r.rest

noncomputable def bindingFuel (k : Nat) (r : NestedLocalRow) (body : Body) (b : SessionBuilder) :
    Option LocalAnswer :=
  «$block_Body::graph_locals_6$fuel» k r.index r.stop r.key r.name r.lane r.kind r.size
    r.treeStart r.treeLength r.ptr b r.names body r.rest

def throughSlot (tail : SlotTail) (r : NestedLocalRow) (slot : UInt64) (fresh : Bool)
    (body : Body) (b : SessionBuilder) :=
  tail r.index r.stop r.key r.lane r.kind r.size r.treeStart r.treeLength slot fresh r.ptr b r.names body r.rest

noncomputable def slotFuel (k : Nat) (r : NestedLocalRow) (slot : UInt64) (fresh : Bool)
    (body : Body) (b : SessionBuilder) : Option LocalAnswer :=
  «$block_Body::graph_locals_9$fuel» k r.index r.stop r.key r.lane r.kind r.size
    r.treeStart r.treeLength slot fresh r.ptr b r.names body r.rest

abbrev nestedFlag : UInt64 := 65536

def localRegister (body : Body) (r : NestedLocalRow) := body.optimize && (r.kind &&& nestedFlag != 0)

def zeroBinding (body : Body) (b : SessionBuilder) (r : NestedLocalRow) :=
  localBinding body r.name (nextVar b.raw) (localRegister body r)

theorem bind_new (body : Body) (b next : SessionBuilder) (r : NestedLocalRow) (n : Nat)
    (search : LocalSearch) (seed : Seeds) (step : RegisterStep seed b next r.lane n)
    (small : body.snames.size < 2^64) (missing : boundSlot body r.name = absentOffset) :
    ∃ bound, ∀ k ≥ bound,
      (∀ tail, throughBinding search seed tail k r body b =
        throughSlot tail r body.svar.size.toUInt64 true (zeroBinding body b r) next) ∧
      bindingFuel (k+4) r body b =
        slotFuel k r body.svar.size.toUInt64 true (zeroBinding body b r) next := by
  obtain ⟨q,find⟩ := lookup_local_exact search body r.name small
  obtain ⟨p,zero⟩ := step.run
  dsimp only at find zero
  rw [missing] at find
  refine ⟨q+p,?_⟩
  intro k hk
  have hit := (find k (by omega)).1
  have actual := (find (k+3) (by omega)).2
  have initial := (zero k (by omega)).1
  have raw := (zero (k+2) (by omega)).2
  constructor
  · intro tail
    cases enabled : body.optimize <;>
      simp only [throughBinding,openGraphLocals6,hit,absentOffset,beq_self_eq_true,ite_true,
        initial,commit_helpers b next step.helpers,enabled,Bool.false_eq_true,ite_false,new_slot_exact,throughSlot,zeroBinding,
        localRegister,localBinding,slotBody,Bool.false_and,Bool.true_and] <;> rfl
  · cases enabled : body.optimize <;>
      simp only [bindingFuel,«$block_Body::graph_locals_6$fuel»,actual,absentOffset,
        Option.bind_eq_bind,Option.bind_some,beq_self_eq_true,ite_true,
        «$block_Body::graph_locals_7$fuel»,raw,commit_helpers b next step.helpers,enabled,Bool.false_eq_true,ite_false,
        «$block_Body::graph_locals_10$fuel»,«$block_Body::graph_locals_11$fuel»,
        «$block_Body::graph_locals_12$fuel»,new_slot_exact,slotFuel,zeroBinding,
        localRegister,localBinding,slotBody,Bool.false_and,Bool.true_and] <;> rfl


def promoteRegister (body : Body) (r : NestedLocalRow) (slot : UInt64) :=
  (at64 body.sbound slot != 0) && body.optimize && (r.kind &&& nestedFlag != 0) &&
    (at32 body.saddr slot == invalid)

def reusedBinding (body : Body) (r : NestedLocalRow) (slot : UInt64) :=
  if promoteRegister body r slot then
    {body with sreg := body.sreg.setIfInBounds slot.toNat 1}
  else body

theorem bind_existing (body : Body) (b : SessionBuilder) (r : NestedLocalRow)
    (search : LocalSearch) (seed : Seeds) (slot : UInt64)
    (small : body.snames.size < 2^64) (binding : boundSlot body r.name = slot)
    (existsSlot : slot ≠ absentOffset) :
    ∃ bound, ∀ k ≥ bound,
      (∀ tail, throughBinding search seed tail k r body b =
        throughSlot tail r slot false (reusedBinding body r slot) b) ∧
      bindingFuel (k+10) r body b =
        slotFuel k r slot false (reusedBinding body r slot) b := by
  obtain ⟨q,find⟩ := lookup_local_exact search body r.name small
  dsimp only at find
  rw [binding] at find
  refine ⟨q,?_⟩
  intro k hk
  have hit := (find k hk).1
  have actual := (find (k+9) (by omega)).2
  have neq := beq_eq_false_iff_ne.mpr existsSlot
  unfold absentOffset at neq
  have flag : nestedFlag = 65536 := rfl
  simp only [throughBinding,openGraphLocals6,bindingFuel,«$block_Body::graph_locals_6$fuel»,
    hit,actual,Option.bind_eq_bind,Option.bind_some,neq,Bool.false_eq_true,ite_false,
    «$block_Body::graph_locals_8$fuel»,«$block_Body::graph_locals_13$fuel»,
    «$block_Body::graph_locals_14$fuel»,«$block_Body::graph_locals_15$fuel»,
    «$block_Body::graph_locals_16$fuel»,«$block_Body::graph_locals_17$fuel»,
    «$block_Body::graph_locals_18$fuel»,«$block_Body::graph_locals_19$fuel»,
    «$block_Body::graph_locals_20$fuel»,«$block_Body::graph_locals_21$fuel»,
    «$block_Body::graph_locals_22$fuel»,«$block_Body::graph_locals_23$fuel»,
    «$block_Body::graph_locals_24$fuel»,throughSlot,slotFuel,reusedBinding,promoteRegister,flag]
  cases bind : (at64 body.sbound slot != 0) <;>
    simp only [Bool.false_eq_true,ite_false,Bool.false_and,ite_true,Bool.true_and] <;>
    try exact ⟨fun _ => rfl,trivial⟩
  cases flag : body.optimize <;>
    simp only [Bool.false_eq_true,ite_false,Bool.false_and,ite_true,Bool.true_and] <;>
    try exact ⟨fun _ => rfl,trivial⟩
  cases reg : (r.kind &&& 65536 != 0) <;>
    simp only [Bool.false_eq_true,ite_false,Bool.false_and,ite_true,Bool.true_and] <;>
    try exact ⟨fun _ => rfl,trivial⟩
  cases ptr : (at32 body.saddr slot == invalid) <;>
    simp only [Bool.false_eq_true,ite_false,ite_true] <;>
    exact ⟨fun _ => rfl,trivial⟩


structure BindingResult where
  slot : UInt64
  fresh : Bool
  body : Body
  builder : SessionBuilder

structure InstalledBinding (search : LocalSearch) (seed : Seeds) (r : NestedLocalRow)
    (body : Body) (b : SessionBuilder) (lanes : Nat) (answer : BindingResult) : Prop where
  scope : Scoped answer.body
  live : answer.slot.toNat < answer.body.svar.size
  newSlot : answer.fresh = true → answer.slot = body.svar.size.toUInt64
  found : ∀ key, boundSlot answer.body key =
    if key = r.name then answer.slot else boundSlot body key
  fresh : answer.fresh = true ↔ ∀ j : Nat, j < body.snames.size → body.snames[j]? ≠ some r.name
  binding : if answer.fresh then
      answer.body = zeroBinding body b r ∧ RegisterStep seed b answer.builder r.lane lanes
    else answer.body = reusedBinding body r answer.slot ∧ answer.builder = b
  equations : ∃ depth bound, ∀ k ≥ bound,
    (∀ tail, throughBinding search seed tail k r body b =
      throughSlot tail r answer.slot answer.fresh answer.body answer.builder) ∧
    bindingFuel (k+depth) r body b =
      slotFuel k r answer.slot answer.fresh answer.body answer.builder

theorem reused_scope (body : Body) (r : NestedLocalRow) (slot : UInt64) (ready : Scoped body) :
    Scoped (reusedBinding body r slot) ∧ (reusedBinding body r slot).svar = body.svar ∧
      ∀ key, boundSlot (reusedBinding body r slot) key = boundSlot body key := by
  unfold reusedBinding
  split
  · have same (key : UInt64) (n : Nat) :
        recentSlot {body with sreg := body.sreg.setIfInBounds slot.toNat 1} key n =
          recentSlot body key n := by
      induction n with
      | zero => rfl
      | succ n ih => rw [recentSlot,recentSlot,ih]
    refine ⟨⟨ready.names,ready.slots,?_,ready.captures,ready.bound,ready.indices,ready.width⟩,
      rfl,fun key => same key _⟩
    exact Array.size_setIfInBounds.trans ready.registers
  · exact ⟨ready,rfl,fun _ => rfl⟩

theorem graph_binding (search : LocalSearch) (seed : Seeds) (r : NestedLocalRow)
    (body : Body) (b : SessionBuilder) (lanes : Nat) (scope : Scoped body)
    (small : body.snames.size < 2^64)
    (space : (∀ j : Nat, j < body.snames.size → body.snames[j]? ≠ some r.name) →
      body.svar.size+1 < 2^64 ∧ RegisterRoom b (lanes+1)) :
    ∃ answer, InstalledBinding search seed r body b lanes answer := by
  obtain ⟨missing,present⟩ := slot_presence body r.name scope
  by_cases fresh : boundSlot body r.name = absentOffset
  · obtain ⟨width,room⟩ := space (missing.mp fresh)
    obtain ⟨next,step⟩ := initialize_register seed b r.lane lanes room
    refine ⟨⟨body.svar.size.toUInt64,true,zeroBinding body b r,next⟩,
      slot_installed _ _ _ _ scope width,?_,fun _ => rfl,?_,⟨fun _ => missing.mp fresh,fun _ => rfl⟩,
      ⟨rfl,step⟩,4,bind_new body b next r lanes search seed step small fresh⟩
    · have size : body.svar.size.toUInt64.toNat = body.svar.size := Nat.mod_eq_of_lt scope.width
      simp only [zeroBinding,localBinding,slotBody,Array.size_push,size,Nat.lt_succ_self]
    · intro key
      exact (slot_resolves body r.name key _ _ scope).trans (by simp only [eq_comm (a := r.name)])
  · let slot := boundSlot body r.name
    obtain ⟨valid,same,lookup⟩ := reused_scope body r slot scope
    refine ⟨⟨slot,false,reusedBinding body r slot,b⟩,valid,?_,by simp,?_,
      ⟨fun h => by contradiction,fun h => (fresh (missing.mpr h)).elim⟩,
      ⟨rfl,rfl⟩,10,bind_existing body b r search seed slot small rfl fresh⟩
    · change slot.toNat < (reusedBinding body r slot).svar.size
      rw [same]
      exact present fresh
    · intro key
      change boundSlot (reusedBinding body r slot) key = _
      rw [lookup]
      split
      · subst key
        rfl
      · rfl

abbrev fieldsSlotFlag : UInt64 := 524288
abbrev LocalBindingStep := UInt64 → UInt64 → UInt64 → UInt64 → UInt64 → UInt64 →
  UInt64 → UInt64 → UInt64 → Ty → SessionBuilder → U → Body → Words → LocalAnswer

-- Keep the cursor in the original word array, including a wrapping tree skip.
def decodedLocal (i stop : UInt64) (ptr : Ty) (names : U) (w : Words) : NestedLocalRow :=
  let (name,w) := «Words::next» w
  let (lane,w) := «Words::next» w
  let (kind,w) := «Words::next» w
  let row : NestedLocalRow := ⟨i,stop,i,name,lane,kind,0,w.«at»,0,ptr,names.push name,w⟩
  if kind &&& fieldsSlotFlag != 0 then
    let (size,w) := «Words::next» w
    let (length,w) := «Words::next» w
    { row with
      size := size
      treeStart := w.«at»
      treeLength := length
      rest := { w with «at» := w.«at» + length } }
  else row

def applyLocal (step : LocalBindingStep) (r : NestedLocalRow) (body : Body) (b : SessionBuilder) :=
  step r.index r.stop r.key r.name r.lane r.kind r.size r.treeStart r.treeLength r.ptr b r.names body r.rest

theorem decode_local (i stop : UInt64) (more : i < stop) (ptr : Ty) (names : U) (w : Words)
    (body : Body) (b : SessionBuilder) (k : Nat) :
    let row := decodedLocal i stop ptr names w
    (∀ step, openGraphLocals1 step i stop ptr b names body w = applyLocal step row body b) ∧
      «$block_Body::graph_locals_1$fuel» (k+3) i stop ptr b names body w = bindingFuel k row body b := by
  let kind := («Words::next» («Words::next» («Words::next» w).2).2).1
  cases flag : kind &&& fieldsSlotFlag != 0 <;>
    simp only [kind,fieldsSlotFlag] at flag <;>
    simp only [openGraphLocals1,decodedLocal,fieldsSlotFlag,flag,decide_eq_true more,
      Bool.false_eq_true,ite_true,ite_false,«$block_Body::graph_locals_1$fuel»,
      «$block_Body::graph_locals_2$fuel»,«$block_Body::graph_locals_4$fuel»,
      «$block_Body::graph_locals_5$fuel»] <;> exact ⟨fun _ => rfl,rfl⟩

theorem local_stop (i stop : UInt64) (done : ¬i < stop) (ptr : Ty) (names : U) (w : Words)
    (body : Body) (b : SessionBuilder) (k : Nat) :
    (∀ step, openGraphLocals1 step i stop ptr b names body w = ((),body,b,w,names)) ∧
    «$block_Body::graph_locals_1$fuel» (k+2) i stop ptr b names body w = some ((),body,b,w,names) := by
  simp only [openGraphLocals1,decide_eq_false done,Bool.false_eq_true,ite_false,
    «$block_Body::graph_locals_1$fuel»,«$block_Body::graph_locals_3$fuel»]
  exact ⟨fun _ => rfl,rfl⟩

theorem graph_local_step (search : LocalSearch) (seed : Seeds)
    (i stop : UInt64) (more : i < stop) (ptr : Ty) (names : U) (w : Words)
    (body : Body) (b : SessionBuilder) (lanes : Nat) (scope : Scoped body)
    (small : body.snames.size < 2^64)
    (space : (∀ j : Nat, j < body.snames.size → body.snames[j]? ≠ some («Words::next» w).1) →
      body.svar.size+1 < 2^64 ∧ RegisterRoom b (lanes+1)) :
    let r := decodedLocal i stop ptr names w
    ∃ answer, InstalledBinding search seed r body b lanes answer ∧
      ∃ depth bound, ∀ k ≥ bound,
        (∀ tail, openGraphLocals1 (openGraphLocals6 (lookupLocalAt search k) (initializedAt seed k) tail)
          i stop ptr b names body w = throughSlot tail r answer.slot answer.fresh answer.body answer.builder) ∧
        «$block_Body::graph_locals_1$fuel» (k+depth+3) i stop ptr b names body w =
          slotFuel k r answer.slot answer.fresh answer.body answer.builder := by
  intro r
  have name : r.name = («Words::next» w).1 := by
    dsimp only [r,decodedLocal]
    split <;> rfl
  obtain ⟨answer,installed⟩ := graph_binding search seed r body b lanes scope small (by rw [name]; exact space)
  obtain ⟨depth,bound,equations⟩ := installed.equations
  refine ⟨answer,installed,depth,bound,?_⟩
  intro k hk
  obtain ⟨opened,fuel⟩ := decode_local i stop more ptr names w body b (k+depth)
  constructor
  · intro tail
    rw [opened]
    have boundStep := (equations k hk).1 tail
    unfold throughBinding at boundStep
    unfold applyLocal
    exact boundStep
  · rw [fuel]
    exact (equations k hk).2

abbrev productLane : UInt64 := 5
abbrev localKindMask : UInt64 := 65535
abbrev dropSlotFlag : UInt64 := 262144
abbrev ownedParamFlag : UInt64 := 1048576
abbrev SpillResult := Unit × Body × SessionBuilder
abbrev SpillAction := Body → SessionBuilder → Ty → UInt64 → SpillResult
abbrev DropTail := UInt64 → UInt64 → UInt64 → UInt64 → UInt64 → UInt64 → UInt64 →
  Ty → SessionBuilder → U → Body → Words → Bool → LocalAnswer

def appendLocal (body : Body) (r : NestedLocalRow) (slot : UInt64) :=
  { body with
    locals := body.locals.push (at32 body.svar slot)
    kinds := body.kinds.push (r.kind &&& localKindMask)
    addresses := body.addresses.push (at32 body.saddr slot) }

def needsSpill (body : Body) (r : NestedLocalRow) (slot : UInt64) :=
  (r.lane != productLane) && (at64 body.sreg slot == 0) && (at32 body.saddr slot == invalid)

def commitSpill (body : Body) (b : SessionBuilder) (r : NestedLocalRow) (slot : UInt64)
    (out : SpillResult) : SpillResult :=
  let state := out.2.1
  ((),{ body with
    addresses := state.addresses
    kinds := state.kinds
    locals := state.locals
    optimize := state.optimize
    saddr := body.saddr.setIfInBounds slot.toNat (at32 state.addresses r.key) },
    commitRaw b out.2.2)

def dropNeeded (r : NestedLocalRow) (fresh : Bool) :=
  (r.kind &&& dropSlotFlag != 0) && (fresh || r.kind &&& ownedParamFlag != 0)

-- The test of the drop slot takes two more steps when the slot flag is set.
def dropSteps (r : NestedLocalRow) := if r.kind &&& dropSlotFlag != 0 then 4 else 2

def toDrop (tail : DropTail) (r : NestedLocalRow) (slot : UInt64) (fresh : Bool) (out : SpillResult) :=
  tail r.index r.stop r.kind r.size r.treeStart r.treeLength slot r.ptr out.2.2 r.names out.2.1 r.rest
    (dropNeeded r fresh)

def spillLocal (spill : SpillAction) (r : NestedLocalRow) (slot : UInt64) (body : Body)
    (b : SessionBuilder) : SpillResult :=
  let extended := appendLocal body r slot
  if needsSpill body r slot then commitSpill extended b r slot (spill extended b r.ptr r.key)
  else ((),extended,b)

theorem spill_path (spill : SpillAction) (tail : DropTail) (r : NestedLocalRow)
    (slot : UInt64) (fresh : Bool) (body : Body) (b : SessionBuilder) :
    throughSlot (openGraphLocals9 spill tail) r slot fresh body b =
      toDrop tail r slot fresh (spillLocal spill r slot body b) := by
  cases lane : r.lane != productLane <;>
    cases register : at64 body.sreg slot == 0 <;>
    cases addr : at32 body.saddr slot == invalid <;>
    cases flag : r.kind &&& (262144 : UInt64) != 0 <;>
    cases owned : r.kind &&& (1048576 : UInt64) != 0 <;>
    cases fresh <;>
    simp only [productLane] at lane <;>
    simp only [throughSlot,openGraphLocals9,toDrop,spillLocal,appendLocal,needsSpill,
      productLane,localKindMask,dropNeeded,dropSlotFlag,ownedParamFlag,flag,owned,lane,register,addr,
      Bool.and_true,Bool.and_false,Bool.true_and,Bool.false_and,Bool.or_true,Bool.or_false,
      Bool.true_or,Bool.false_or,Bool.false_eq_true,ite_true,ite_false] <;> rfl

noncomputable def dropFuel (k : Nat) (r : NestedLocalRow) (slot : UInt64) (fresh : Bool)
    (out : SpillResult) : Option LocalAnswer :=
  «$block_Body::graph_locals_51$fuel» (k+2) r.index r.stop r.kind r.size r.treeStart r.treeLength
    slot fresh r.ptr out.2.2 r.names out.2.1 r.rest

noncomputable def spillFuel (k : Nat) (r : NestedLocalRow) (slot : UInt64) (body : Body)
    (b : SessionBuilder) : Option SpillResult :=
  let extended := appendLocal body r slot
  if needsSpill body r slot then
    («Body::spill$fuel» (m := Option) k extended b r.ptr r.key).map (commitSpill extended b r slot)
  else some ((),extended,b)

theorem spill_test (k : Nat) (r : NestedLocalRow) (slot : UInt64) (fresh : Bool)
    (body : Body) (b : SessionBuilder) :
    slotFuel (k+5) r slot fresh body b =
      if needsSpill body r slot then
        «$block_Body::graph_locals_31$fuel» k r.index r.stop r.key r.kind r.size r.treeStart
          r.treeLength slot fresh r.ptr b r.names (appendLocal body r slot) r.rest
      else
        «$block_Body::graph_locals_32$fuel» k r.index r.stop r.kind r.size r.treeStart
          r.treeLength slot fresh r.ptr b r.names (appendLocal body r slot) r.rest := by
  unfold slotFuel needsSpill
  rw [«$block_Body::graph_locals_9$fuel»]
  dsimp only
  cases lane : r.lane != productLane
  · rw [ite_eq_right Bool.false_ne_true,«$block_Body::graph_locals_26$fuel»]
    rfl
  · rw [ite_eq_left rfl,«$block_Body::graph_locals_25$fuel»]
    dsimp only
    rw [«$block_Body::graph_locals_27$fuel»]
    cases register : at64 body.sreg slot == 0
    · rw [ite_eq_right Bool.false_ne_true,«$block_Body::graph_locals_29$fuel»]
      rfl
    · rw [ite_eq_left rfl,«$block_Body::graph_locals_28$fuel»]
      dsimp only
      rw [«$block_Body::graph_locals_30$fuel»]
      rfl

theorem drop_test (k : Nat) (r : NestedLocalRow) (slot : UInt64) (fresh : Bool)
    (body : Body) (b : SessionBuilder) :
    «$block_Body::graph_locals_51$fuel» (m := Option) (k+dropSteps r) r.index r.stop r.kind r.size
      r.treeStart r.treeLength slot fresh r.ptr b r.names body r.rest =
        «$block_Body::graph_locals_36$fuel» k r.index r.stop r.kind r.size r.treeStart
          r.treeLength slot r.ptr b r.names body r.rest (dropNeeded r fresh) := by
  unfold dropSteps dropNeeded
  cases owned : r.kind &&& dropSlotFlag != 0
  · rw [ite_eq_right Bool.false_ne_true,«$block_Body::graph_locals_51$fuel»]
    rw [show (r.kind &&& (262144 : UInt64) != 0) = false from owned,ite_eq_right Bool.false_ne_true,
      «$block_Body::graph_locals_35$fuel»]
    rfl
  · rw [ite_eq_left rfl,«$block_Body::graph_locals_51$fuel»]
    rw [show (r.kind &&& (262144 : UInt64) != 0) = true from owned,ite_eq_left rfl,
      «$block_Body::graph_locals_33$fuel»]
    cases fresh
    · rw [ite_eq_right Bool.false_ne_true,«$block_Body::graph_locals_53$fuel»,
        «$block_Body::graph_locals_54$fuel»]
      rfl
    · rw [ite_eq_left rfl,«$block_Body::graph_locals_52$fuel»,«$block_Body::graph_locals_54$fuel»]
      rfl

theorem spill_report (k : Nat) (r : NestedLocalRow) (slot : UInt64) (fresh : Bool)
    (body : Body) (b : SessionBuilder) :
    slotFuel (k+8) r slot fresh body b =
      (spillFuel (k+2) r slot body b).bind (dropFuel k r slot fresh) := by
  rw [spill_test (k+3)]
  unfold spillFuel
  dsimp only
  split
  · rw [«$block_Body::graph_locals_31$fuel»]
    cases «Body::spill$fuel» (m := Option) (k+2) (appendLocal body r slot) b r.ptr r.key with
    | none => simp only [Option.bind_eq_bind,Option.bind_none,Option.map_none]
    | some out =>
      obtain ⟨_,state,next⟩ := out
      simp only [Option.bind_eq_bind,Option.bind_some,Option.map_some]
      rfl
  · rw [«$block_Body::graph_locals_32$fuel»]
    rfl

theorem graph_local_spill (search : LocalSearch) (seed : Seeds)
    (i stop : UInt64) (more : i < stop) (ptr : Ty) (names : U) (w : Words)
    (body : Body) (b : SessionBuilder) (lanes : Nat) (scope : Scoped body)
    (small : body.snames.size < 2^64)
    (space : (∀ j : Nat, j < body.snames.size → body.snames[j]? ≠ some («Words::next» w).1) →
      body.svar.size+1 < 2^64 ∧ RegisterRoom b (lanes+1)) :
    let r := decodedLocal i stop ptr names w
    ∃ answer, InstalledBinding search seed r body b lanes answer ∧
      ∃ depth bound, ∀ k ≥ bound,
        (∀ spill tail, openGraphLocals1 (openGraphLocals6 (lookupLocalAt search (k+8))
          (initializedAt seed (k+8)) (openGraphLocals9 spill tail)) i stop ptr b names body w =
          toDrop tail r answer.slot answer.fresh (spillLocal spill r answer.slot answer.body answer.builder)) ∧
        «$block_Body::graph_locals_1$fuel» (k+8+depth+3) i stop ptr b names body w =
          (spillFuel (k+2) r answer.slot answer.body answer.builder).bind
            (dropFuel k r answer.slot answer.fresh) := by
  intro r
  obtain ⟨answer,installed,depth,bound,step⟩ :=
    graph_local_step search seed i stop more ptr names w body b lanes scope small space
  refine ⟨answer,installed,depth,bound,?_⟩
  intro k hk
  obtain ⟨opened,fuel⟩ := step (k+8) (Nat.le_trans hk (Nat.le_add_right k 8))
  constructor
  · intro spill tail
    rw [opened,spill_path]
  · rw [fuel,spill_report]

abbrev NextLocal := UInt64 → UInt64 → Ty → SessionBuilder → U → Body → Words → LocalAnswer
abbrev TreeStep := UInt64 → UInt64 → UInt64 → UInt64 → UInt64 → Ty → SessionBuilder → U →
  Body → Words → LocalAnswer

def treeSteps (seed : TreeStep) (done : NextLocal) : Nat → TreeStep
  | 0 => seed
  | k+1 => openGraphLocals43 (treeSteps seed done k) done

def appendTreeWord (body : Body) (w : Words) (start i : UInt64) :=
  { body with field_trees := body.field_trees.push («Words::arg» w (start+i)) }

def copyTree (w : Words) (start : UInt64) : Nat → UInt64 → Body → Body
  | 0, _, body => body
  | n+1, i, body => copyTree w start n (i+1) (appendTreeWord body w start i)

-- A tree iteration visits the test, the append and the increment blocks.
def treeDepth : Nat → Nat
  | 0 => 2
  | n+1 => treeDepth n + 3

theorem tree_exact (seed : TreeStep) (done : NextLocal) (r : NestedLocalRow)
    (body : Body) (b : SessionBuilder) (i : UInt64) (n k : Nat)
    (count : i.toNat + n = r.treeLength.toNat) :
    let out := copyTree r.rest r.treeStart n i body
    treeSteps seed done (k+n+1) i r.treeLength r.index r.stop r.treeStart r.ptr b r.names body r.rest =
      done r.index r.stop r.ptr b r.names out r.rest ∧
    «$block_Body::graph_locals_43$fuel» (m := Option) (k+treeDepth n) i r.treeLength r.index
      r.stop r.treeStart r.ptr b r.names body r.rest =
      «$block_Body::graph_locals_42$fuel» k r.index r.stop r.ptr b r.names out r.rest := by
  induction n generalizing i body with
  | zero =>
    have stop : ¬i < r.treeLength := by rw [UInt64.lt_iff_toNat_lt]; omega
    constructor
    · simp only [treeSteps,copyTree,openGraphLocals43,decide_eq_false stop,
        Bool.false_eq_true,ite_false]
      rfl
    · rw [treeDepth,«$block_Body::graph_locals_43$fuel»,decide_eq_false stop,
        ite_eq_right Bool.false_ne_true,«$block_Body::graph_locals_45$fuel»]
      rfl
  | succ n ih =>
    have more : i < r.treeLength := by rw [UInt64.lt_iff_toNat_lt]; omega
    have next : (i+1).toNat + n = r.treeLength.toNat := by
      rw [UInt64.toNat_add,UInt64.toNat_one,Nat.mod_eq_of_lt (by have := r.treeLength.toNat_lt; omega)]
      omega
    obtain ⟨opened,fuel⟩ := ih (appendTreeWord body r.rest r.treeStart i) (i+1) next
    constructor
    · rw [treeSteps]
      simp only [openGraphLocals43,decide_eq_true more,ite_true]
      exact opened
    · rw [treeDepth,← Nat.add_assoc,«$block_Body::graph_locals_43$fuel»]
      rw [decide_eq_true more,ite_eq_left rfl,«$block_Body::graph_locals_44$fuel»,
        «$block_Body::graph_locals_46$fuel»]
      exact fuel

def registerDrop (body : Body) (slot : UInt64) :=
  { body with
    fn_locals := body.fn_locals.push (at32 body.svar slot)
    fn_addresses := body.fn_addresses.push (at32 body.saddr slot)
    drops := body.drops.push body.fn_locals.size.toUInt64 }

def registerFields (body : Body) (r : NestedLocalRow) (slot : UInt64) :=
  let slots := body.field_slots.push body.fn_locals.size.toUInt64
  let slots := (slots.push r.size).push body.field_trees.size.toUInt64
  { registerDrop body slot with
    field_slots := (slots.push r.treeLength).push (UInt64.ofInt (Int.ofNat invalid.toNat)) }

def finishLocal (body : Body) (r : NestedLocalRow) (slot : UInt64) (fresh : Bool) :=
  if dropNeeded r fresh then
    if r.kind &&& fieldsSlotFlag != 0 then
      copyTree r.rest r.treeStart r.treeLength.toNat 0 (registerFields body r slot)
    else registerDrop body slot
  else body

def finishDepth (r : NestedLocalRow) (fresh : Bool) :=
  if dropNeeded r fresh then
    if r.kind &&& fieldsSlotFlag != 0 then 3 + treeDepth r.treeLength.toNat + 5
    else 8
  else if r.kind &&& dropSlotFlag != 0 then 6 else 4

theorem drop_finish (k : Nat) (r : NestedLocalRow) (slot : UInt64) (fresh : Bool)
    (body : Body) (b : SessionBuilder) (rest : Nat)
    (depth : finishDepth r fresh + 2 = rest + dropSteps r) :
    dropFuel (k+finishDepth r fresh) r slot fresh ((),body,b) =
      «$block_Body::graph_locals_36$fuel» (k+rest) r.index r.stop r.kind r.size r.treeStart
        r.treeLength slot r.ptr b r.names body r.rest (dropNeeded r fresh) := by
  unfold dropFuel
  rw [Nat.add_assoc,depth,← Nat.add_assoc]
  exact drop_test (k+rest) r slot fresh body b

def finishAt (seed : TreeStep) (tail : NextLocal) (k : Nat) :=
  let next := openGraphLocals39 tail
  let done := openGraphLocals42 next
  openGraphLocals36 (treeSteps seed done k) done next

theorem finish_local (seed : TreeStep) (tail : NextLocal) (k : Nat) (r : NestedLocalRow)
    (slot : UInt64) (fresh : Bool) (body : Body) (b : SessionBuilder) :
    let out := finishLocal body r slot fresh
    toDrop (finishAt seed tail (k+r.treeLength.toNat+1)) r slot fresh ((),body,b) =
      tail (r.index+1) r.stop r.ptr b r.names out r.rest ∧
    dropFuel (k+finishDepth r fresh) r slot fresh ((),body,b) =
      «$block_Body::graph_locals_1$fuel» k (r.index+1) r.stop r.ptr b r.names out r.rest := by
  intro out
  unfold toDrop finishAt
  dsimp only
  unfold out finishLocal
  cases drop : dropNeeded r fresh
  · constructor
    · rfl
    · rw [drop_finish k r slot fresh body b 4 (by
          unfold finishDepth dropSteps; rw [drop]
          cases r.kind &&& dropSlotFlag != 0 <;> rfl),drop,
        «$block_Body::graph_locals_36$fuel»,
        ite_eq_right Bool.false_ne_true,«$block_Body::graph_locals_38$fuel»,
        «$block_Body::graph_locals_39$fuel»,«$block_Body::graph_locals_47$fuel»]
      rfl
  · simp only [ite_true]
    have flag : (r.kind &&& dropSlotFlag != 0) = true := by
      simp only [dropNeeded,Bool.and_eq_true] at drop
      exact drop.1
    cases fields : r.kind &&& fieldsSlotFlag != 0
    · constructor
      · unfold openGraphLocals36
        dsimp only
        rw [fields]
        rfl
      · rw [ite_eq_right Bool.false_ne_true,drop_finish k r slot fresh body b 6 (by
            unfold finishDepth dropSteps; rw [drop,fields,flag]; rfl),drop,
          «$block_Body::graph_locals_36$fuel»,ite_eq_left rfl,
          «$block_Body::graph_locals_37$fuel»]
        dsimp only
        rw [fields,ite_eq_right Bool.false_ne_true,«$block_Body::graph_locals_41$fuel»,
          «$block_Body::graph_locals_42$fuel»]
        rfl
    · simp only [ite_true]
      constructor
      · unfold openGraphLocals36
        dsimp only
        rw [fields]
        exact (tree_exact seed (openGraphLocals42 (openGraphLocals39 tail)) r
          (registerFields body r slot) b 0 r.treeLength.toNat k (by simp)).1
      · rw [drop_finish k r slot fresh body b (3+treeDepth r.treeLength.toNat+3) (by
            unfold finishDepth dropSteps; rw [drop,fields,flag]; simp only [ite_true]),drop,
          ← Nat.add_assoc,← Nat.add_assoc,«$block_Body::graph_locals_36$fuel»,ite_eq_left rfl,
          «$block_Body::graph_locals_37$fuel»]
        dsimp only
        rw [fields,ite_eq_left rfl,«$block_Body::graph_locals_40$fuel»]
        exact (tree_exact seed (openGraphLocals42 (openGraphLocals39 tail)) r
          (registerFields body r slot) b 0 r.treeLength.toNat (k+3) (by simp)).2

def continueLocal (tail : NextLocal) (r : NestedLocalRow) (slot : UInt64) (fresh : Bool)
    (out : SpillResult) :=
  tail (r.index+1) r.stop r.ptr out.2.2 r.names (finishLocal out.2.1 r slot fresh) r.rest

noncomputable def continueFuel (k : Nat) (r : NestedLocalRow) (slot : UInt64) (fresh : Bool)
    (out : SpillResult) : Option LocalAnswer :=
  «$block_Body::graph_locals_1$fuel» k (r.index+1) r.stop r.ptr out.2.2 r.names
    (finishLocal out.2.1 r slot fresh) r.rest

theorem graph_local_iteration (search : LocalSearch) (seed : Seeds)
    (i stop : UInt64) (more : i < stop) (ptr : Ty) (names : U) (w : Words)
    (body : Body) (b : SessionBuilder) (lanes : Nat) (scope : Scoped body)
    (small : body.snames.size < 2^64)
    (space : (∀ j : Nat, j < body.snames.size → body.snames[j]? ≠ some («Words::next» w).1) →
      body.svar.size+1 < 2^64 ∧ RegisterRoom b (lanes+1)) :
    let r := decodedLocal i stop ptr names w
    ∃ answer, InstalledBinding search seed r body b lanes answer ∧
      ∃ depth bound, ∀ k ≥ bound,
        let m := k + finishDepth r answer.fresh
        (∀ spill trees tail, openGraphLocals1 (openGraphLocals6 (lookupLocalAt search (m+8))
          (initializedAt seed (m+8)) (openGraphLocals9 spill
            (finishAt trees tail (k+r.treeLength.toNat+1)))) i stop ptr b names body w =
          continueLocal tail r answer.slot answer.fresh
            (spillLocal spill r answer.slot answer.body answer.builder)) ∧
        «$block_Body::graph_locals_1$fuel» (m+8+depth+3) i stop ptr b names body w =
          (spillFuel (m+2) r answer.slot answer.body answer.builder).bind
            (continueFuel k r answer.slot answer.fresh) := by
  intro r
  obtain ⟨answer,installed,depth,bound,step⟩ :=
    graph_local_spill search seed i stop more ptr names w body b lanes scope small space
  refine ⟨answer,installed,depth,bound,?_⟩
  intro k hk m
  obtain ⟨opened,fuel⟩ := step m (Nat.le_trans hk (Nat.le_add_right k _))
  constructor
  · intro spill trees tail
    rw [opened]
    exact (finish_local trees tail k r answer.slot answer.fresh _ _).1
  · rw [fuel]
    cases spillFuel (m+2) r answer.slot answer.body answer.builder with
    | none => rfl
    | some out =>
      obtain ⟨_,state,next⟩ := out
      let done : NextLocal := fun _ _ _ builder localNames st words => ((),st,builder,words,localNames)
      let trees : TreeStep := fun _ _ j endIx _ => done j endIx
      exact (finish_local trees done k r answer.slot answer.fresh state next).2

end Resumption.Vesper.Scalar
