namespace Resumption.Vesper.Transfer
open ResumeEquations

abbrev StatusLoop := UInt32 → UInt32 → Builder → Unit × Builder

def updateAt (base : StatusLoop) : Nat → StatusLoop
  | 0 => base
  | n+1 => openF1 (updateAt base n)

def extraStatus (b : Builder) := { b with status := b.status.push 0 }

def mark (b : Builder) (id what : UInt32) : Nat → Builder
  | 0 => { b with status := b.status.setIfInBounds id.toNat what }
  | n+1 => mark (extraStatus b) id what n

theorem mark_fields (b : Builder) (id what : UInt32) (n : Nat) :
    (mark b id what n).f = b.f ∧ (mark b id what n).ssa = b.ssa ∧
    (mark b id what n).position = b.position ∧ (mark b id what n).srcloc = b.srcloc ∧
    (mark b id what n).status.size = b.status.size + n := by
  induction n generalizing b with
  | zero => simp [mark]
  | succ n ih =>
    rw [mark]
    simpa [extraStatus,Nat.add_assoc,Nat.add_comm 1] using ih (extraStatus b)

theorem mark_done (b : Builder) (id what : UInt32) (k : Nat) (base : StatusLoop)
    (done : b.status.size.toUInt64 > w id) :
    openF1 base id what b = ((),mark b id what 0) ∧
    «$block_Builder::set_status_1$fuel» (k+3) id what b = some ((),mark b id what 0) := by
  constructor
  · simp only [openF1,decide_eq_true done,widen]
    rfl
  · simp only [«$block_Builder::set_status_1$fuel»,«$block_Builder::set_status_3$fuel»,
      «$block_Builder::set_status_2$fuel»,decide_eq_true done,widen]
    rfl

theorem mark_more (b : Builder) (id what : UInt32) (k : Nat) (base : StatusLoop)
    (more : ¬b.status.size.toUInt64 > w id) :
    openF1 base id what b = base id what (extraStatus b) ∧
    «$block_Builder::set_status_1$fuel» (m := Option) (k+3) id what b =
      «$block_Builder::set_status_1$fuel» k id what (extraStatus b) := by
  constructor
  · simp only [openF1,decide_eq_false more]
    rfl
  · simp only [«$block_Builder::set_status_1$fuel»,decide_eq_false more]
    rfl

theorem status_loop (b : Builder) (id what : UInt32) (base : StatusLoop)
    (fits : b.status.size < 2^64) (n : Nat) (len : id.toNat+1-b.status.size = n) :
    Stable (fun k => updateAt base k id what b)
      (fun k => «$block_Builder::set_status_1$fuel» k id what b)
      ((),mark b id what n) := by
  induction n generalizing b with
  | zero =>
    have done : b.status.size.toUInt64 > w id := by
      rw [GT.gt,UInt64.lt_iff_toNat_lt,widen,show b.status.size.toUInt64.toNat = _ from Nat.mod_eq_of_lt fits]
      omega
    refine ⟨3,?_⟩
    intro k h
    obtain ⟨m,rfl⟩ : ∃ m, k = m+3 := ⟨k-3,by omega⟩
    exact mark_done b id what m (updateAt base (m+2)) done
  | succ n ih =>
    have more : ¬b.status.size.toUInt64 > w id := by
      rw [GT.gt,UInt64.lt_iff_toNat_lt,widen,show b.status.size.toUInt64.toNat = _ from Nat.mod_eq_of_lt fits]
      omega
    have mx := id.toNat_lt
    have plus : (extraStatus b).status.size = b.status.size + 1 := Array.size_push _
    obtain ⟨q,run⟩ := ih (extraStatus b) (by omega) (by omega)
    refine ⟨q+3,?_⟩
    intro k h
    obtain ⟨m,rfl⟩ : ∃ m, k = m+3 := ⟨k-3,by omega⟩
    have step := mark_more b id what m (updateAt base (m+2)) more
    exact ⟨step.1.trans (run (m+2) (by omega)).1,step.2.trans (run m (by omega)).2⟩

def markAt (b : Builder) (id what : UInt32) :=
  mark b id what (id.toNat+1-b.status.size)

theorem set_status (b : Builder) (id what : UInt32) (base : StatusLoop) (fits : b.status.size < 2^64) :
    Stable (fun k => openF (updateAt base k) b id what)
      (fun k => «Builder::set_status$fuel» k b id what)
      ((),markAt b id what) := by
  obtain ⟨q,run⟩ := status_loop b id what base fits _ rfl
  refine ⟨q+2,?_⟩
  intro k h
  obtain ⟨m,rfl⟩ : ∃ m, k = m+2 := ⟨k-2,by omega⟩
  exact ⟨(run (m+2) (by omega)).1,(run m (by omega)).2⟩

theorem mark_set (b : Builder) (id what : UInt32) (n : Nat) (len : id.toNat+1-b.status.size = n) :
    (mark b id what n).status[id.toNat]? = some what := by
  induction n generalizing b with
  | zero =>
    have inside : id.toNat < b.status.size := by omega
    simp [mark,Array.setIfInBounds,inside]
  | succ n ih =>
    rw [mark]
    exact ih (extraStatus b) (by simp only [extraStatus,Array.size_push]; omega)

theorem marked_size (b : Builder) (id what : UInt32) (fits : b.status.size < 2^64) :
    (markAt b id what).status.size < 2^64 := by
  rw [markAt,(mark_fields _ _ _ _).2.2.2.2]
  have limit := id.toNat_lt
  omega

-- The first insertion may need to link the block into the layout.
abbrev partialStatus : UInt32 := 1
abbrev filledStatus : UInt32 := 2

def inserted (b : Builder) :=
  if «Func::is_inserted» b.f b.position then b
  else { b with f := («Func::append_block» b.f b.position).2 }

def ensure (b : Builder) :=
  if «Builder::is_pristine» b b.position then
    markAt (inserted b) b.position partialStatus
  else b

structure Writable (b : Builder) : Prop where
  position : b.position ≠ invalid
  openBlock : «Builder::is_filled» b b.position = false
  fits : b.status.size < 2^64


theorem mark_frame (b : Builder) (id what : UInt32) :
    { b with status := (markAt b id what).status } = markAt b id what := by
  unfold markAt
  generalize id.toNat+1-b.status.size = n
  induction n generalizing b with
  | zero => rfl
  | succ n ih => exact ih (extraStatus b)

theorem ensure_layout (b : Builder) (ok : Writable b) (base : StatusLoop) :
    Stable (fun k => openH (openF (updateAt base k)) b)
      (fun k => «Builder::ensure_inserted_block$fuel» k b) (true,ensure b) := by
  have fits : (inserted b).status.size < 2^64 := by
    unfold inserted
    split <;> exact ok.fits
  obtain ⟨q,run⟩ := set_status (inserted b) b.position partialStatus base fits
  refine ⟨q+8,?_⟩
  intro k h
  obtain ⟨m,rfl⟩ : ∃ m, k = m+8 := ⟨k-8,by omega⟩
  have e := (run (m+8) (by omega)).1
  have f := (run (m+1) (by omega)).2
  have present := beq_eq_false_iff_ne.mpr ok.position
  simp only [invalid,«$block_invalid_0»,Id.run,pure] at present
  cases pristine : «Builder::is_pristine» b b.position <;>
    cases linked : «Func::is_inserted» b.f b.position <;>
    simp only [inserted,linked,Bool.false_eq_true,ite_false,ite_true,partialStatus] at e f <;>
    constructor
  all_goals
    simp only [openH,«Builder::ensure_inserted_block$fuel»,
      «$block_Builder::ensure_inserted_block_0$fuel»,«$block_Builder::ensure_inserted_block_2$fuel»,
      «$block_Builder::ensure_inserted_block_3$fuel»,«$block_Builder::ensure_inserted_block_5$fuel»,
      «$block_Builder::ensure_inserted_block_8$fuel»,«$block_Builder::ensure_inserted_block_9$fuel»,
      «$block_Builder::ensure_inserted_block_10$fuel»,«$block_Builder::ensure_inserted_block_6$fuel»,
      «$block_Builder::ensure_inserted_block_12$fuel»,«$block_Builder::ensure_inserted_block_13$fuel»,
      «$block_Builder::ensure_inserted_block_7$fuel»,present,pristine,linked,ok.openBlock,
      Bool.not_true,Bool.not_false,e,f,Option.bind_eq_bind,Option.bind_some,ensure,inserted,mark_frame,
      Bool.false_eq_true,ite_false,ite_true]
    first | rfl | (conv => rhs; rw [← mark_frame])
    all_goals rfl

-- Moving a predecessor list off the middle of its pool uses the original
-- length as loop bound. The reference step reads from the growing array,
-- matching the emitted operation even for a malformed input list.
abbrev MovePreds := UInt64 → UInt64 → List → UInt64 → I → UInt32 → List × I

def moveAt (base : MovePreds) : Nat → MovePreds
  | 0 => base
  | n+1 => openL7 (moveAt base n)

def copyPred (pool : I) (r : List) (i : UInt64) :=
  pool.push (u32_at pool (w r.l0+i))

def copyPreds (pool : I) (r : List) (i : UInt64) : Nat → I
  | 0 => pool
  | n+1 => copyPreds (copyPred pool r i) r (i+1) n

def appended (pool : I) (r : List) (start : UInt32) (inst : UInt32) : List × I :=
  ({l0 := start,ln := r.ln+1},pool.push inst)

theorem move_done (base : MovePreds) (i bound : UInt64) (r : List) (start : UInt64)
    (pool : I) (inst : UInt32) (k : Nat) (done : ¬i < bound) :
    let out := appended pool r (n32 start) inst
    openL7 base i bound r start pool inst = out ∧
    «$block_list_push_7$fuel» (k+4) i bound r start pool inst = some out := by
  constructor
  · simp only [openL7,decide_eq_false done]
    rfl
  · simp only [«$block_list_push_7$fuel»,decide_eq_false done]
    rfl

theorem move_more (base : MovePreds) (i bound : UInt64) (r : List) (start : UInt64)
    (pool : I) (inst : UInt32) (k : Nat) (more : i < bound) :
    openL7 base i bound r start pool inst = base (i+1) bound r start (copyPred pool r i) inst ∧
    «$block_list_push_7$fuel» (m := Option) (k+3) i bound r start pool inst =
      «$block_list_push_7$fuel» k (i+1) bound r start (copyPred pool r i) inst := by
  constructor
  · simp only [openL7,decide_eq_true more]
    rfl
  · simp only [«$block_list_push_7$fuel»,decide_eq_true more]
    rfl

theorem move_preds (base : MovePreds) (i bound : UInt64) (r : List) (start : UInt64)
    (pool : I) (inst : UInt32) (n : Nat) (len : bound.toNat-i.toNat = n) :
    Stable (fun k => moveAt base k i bound r start pool inst)
      (fun k => «$block_list_push_7$fuel» k i bound r start pool inst)
      (appended (copyPreds pool r i n) r (n32 start) inst) := by
  induction n generalizing i pool with
  | zero =>
    refine ⟨4,?_⟩
    intro k h
    obtain ⟨m,rfl⟩ : ∃ m, k = m+4 := ⟨k-4,by omega⟩
    exact move_done (moveAt base (m+3)) i bound r start pool inst m (by rw [UInt64.lt_iff_toNat_lt]; omega)
  | succ n ih =>
    have more : i < bound := UInt64.lt_iff_toNat_lt.mpr (by omega)
    have step : bound.toNat-(i+1).toNat = n := by
      have top := bound.toNat_lt
      rw [UInt64.toNat_add,show (1 : UInt64).toNat = 1 by rfl,Nat.mod_eq_of_lt (by omega)]
      omega
    obtain ⟨q,run⟩ := ih (i+1) (copyPred pool r i) step
    refine ⟨q+3,?_⟩
    intro k h
    obtain ⟨m,rfl⟩ : ∃ m, k = m+3 := ⟨k-3,by omega⟩
    have moved := move_more (moveAt base (m+2)) i bound r start pool inst m more
    exact ⟨moved.1.trans (run (m+2) (by omega)).1,moved.2.trans (run m (by omega)).2⟩

def addPred (pool : I) (r : List) (inst : UInt32) :=
  if r.ln == 0 then appended pool r (n32 pool.size.toUInt64) inst
  else if w r.l0 + w r.ln != pool.size.toUInt64 then
    appended (copyPreds pool r 0 (w r.ln).toNat) r (n32 pool.size.toUInt64) inst
  else appended pool r r.l0 inst

theorem list_exact (base : MovePreds) (pool : I) (r : List) (inst : UInt32) :
    Stable (fun k => openL (moveAt base k) pool r inst)
      (fun k => «list_push$fuel» k pool r inst)
      (addPred pool r inst) := by
  obtain ⟨q,run⟩ := move_preds base 0 (w r.ln) r pool.size.toUInt64 pool inst _ (Nat.sub_zero _)
  refine ⟨q+6,?_⟩
  intro k h
  obtain ⟨m,rfl⟩ : ∃ m, k = m+6 := ⟨k-6,by omega⟩
  cases empty : r.ln == 0 <;> cases contiguous : w r.l0 + w r.ln != pool.size.toUInt64 <;>
    constructor
  all_goals
    simp only [openL,«list_push$fuel»,«$block_list_push_0$fuel»,«$block_list_push_2$fuel»,
      «$block_list_push_4$fuel»,addPred,empty,contiguous,Bool.false_eq_true,ite_false,ite_true]
  all_goals first | rfl | exact (run (m+6) (by omega)).1 | exact (run (m+2) (by omega)).2

-- Block declaration grows the parallel arrays up to and including the
-- destination. Do not assume that its predecessor row already exists.
def initAt (base : Declare) : Nat → Declare
  | 0 => base
  | n+1 => openT1 (initAt base n)

def expand (s : Ssa) : Nat → Ssa
  | 0 => s
  | n+1 => expand (extendSsa s) n

def prepare (s : Ssa) (id : UInt32) := expand s (id.toNat+1-s.preds.size)

theorem declaration_loop (s : Ssa) (id : UInt32) (base : Declare)
    (fits : s.preds.size < 2^64) (n : Nat) (len : id.toNat+1-s.preds.size = n) :
    Stable (fun k => initAt base k id s)
      (fun k => «$block_Ssa::declare_block_1$fuel» k id s)
      ((),expand s n) := by
  induction n generalizing s with
  | zero =>
    have done : s.preds.size.toUInt64 > w id := by
      rw [GT.gt,UInt64.lt_iff_toNat_lt,widen,show s.preds.size.toUInt64.toNat = _ from Nat.mod_eq_of_lt fits]
      omega
    refine ⟨3,?_⟩
    intro k h
    obtain ⟨m,rfl⟩ : ∃ m, k = m+3 := ⟨k-3,by omega⟩
    exact declared s id done (initAt base (m+2)) m
  | succ n ih =>
    have more : ¬s.preds.size.toUInt64 > w id := by
      rw [GT.gt,UInt64.lt_iff_toNat_lt,widen,show s.preds.size.toUInt64.toNat = _ from Nat.mod_eq_of_lt fits]
      omega
    have mx := id.toNat_lt
    have plus : (extendSsa s).preds.size = s.preds.size + 1 := Array.size_push _
    obtain ⟨q,run⟩ := ih (extendSsa s) (by omega) (by omega)
    refine ⟨q+3,?_⟩
    intro k h
    obtain ⟨m,rfl⟩ : ∃ m, k = m+3 := ⟨k-3,by omega⟩
    have step := declare_step s id more (initAt base (m+2)) m
    exact ⟨step.1.trans (run (m+2) (by omega)).1,step.2.trans (run m (by omega)).2⟩

def predRow (s : Ssa) (id : UInt32) := «Option::unwrap_or» s.preds[(w id).toNat]? no_list

def register (s : Ssa) (id inst : UInt32) :=
  let prior := prepare s id
  let written := addPred prior.pred_pool (predRow prior id) inst
  { prior with pred_pool := written.2, preds := prior.preds.setIfInBounds id.toNat written.1 }

theorem prepare_frame (s : Ssa) (id : UInt32) :
    let out := prepare s id
    { s with
      preds := out.preds
      sealed := out.sealed
      single := out.single
      stamp := out.stamp
      undef := out.undef } = out := by
  unfold prepare
  generalize id.toNat+1-s.preds.size = n
  induction n generalizing s with
  | zero => rfl
  | succ n ih => exact ih (extendSsa s)

theorem prepared_fields (s : Ssa) (id : UInt32) :
    (prepare s id).keys = s.keys ∧
    (prepare s id).defs = s.defs ∧
    (prepare s id).used = s.used ∧
    (prepare s id).pred_pool = s.pred_pool ∧
    (prepare s id).undef_pool = s.undef_pool ∧
    (prepare s id).generation = s.generation ∧
    (prepare s id).call_kind = s.call_kind ∧
    (prepare s id).call_a = s.call_a ∧
    (prepare s id).call_b = s.call_b ∧
    (prepare s id).results = s.results ∧
    (prepare s id).added = s.added := by
  rw [← prepare_frame]
  exact ⟨rfl,rfl,rfl,rfl,rfl,rfl,rfl,rfl,rfl,rfl,rfl⟩

theorem register_frame (s : Ssa) (id inst : UInt32) :
    let out := register s id inst
    { s with
      preds := out.preds
      pred_pool := out.pred_pool
      sealed := out.sealed
      single := out.single
      stamp := out.stamp
      undef := out.undef } = out := by
  simp only [register,prepared_fields]

theorem predecessor (s : Ssa) (id inst : UInt32) (base : Declare) (pool : MovePreds)
    (fits : s.preds.size < 2^64) :
    Stable (fun k => openC (openT (initAt base k)) (openL (moveAt pool k)) s id inst)
      (fun k => «Ssa::declare_block_predecessor$fuel» k s id inst)
      ((),register s id inst) := by
  obtain ⟨q,grow⟩ := declaration_loop s id base fits _ rfl
  obtain ⟨p,save⟩ := list_exact pool (prepare s id).pred_pool (predRow (prepare s id) id) inst
  refine ⟨max q p + 3,?_⟩
  intro k h
  obtain ⟨m,rfl⟩ : ∃ m, k = m+3 := ⟨k-3,by omega⟩
  have e : openT (initAt base (m+3)) s id = ((),prepare s id) := (grow (m+3) (by omega)).1
  have f : «Ssa::declare_block$fuel» (m+2) s id = some ((),prepare s id) := (grow m (by omega)).2
  have ex := (save (m+3) (by omega)).1
  have fu := (save (m+2) (by omega)).2
  simp only [predRow,prepared_fields] at ex fu
  constructor
  · simp only [openC,e,ex]
    simp only [register,prepared_fields]
    rw [← widen id]
    rfl
  · simp only [«Ssa::declare_block_predecessor$fuel»,f,fu,Option.bind_eq_bind,Option.bind_some]
    simp only [register,prepared_fields]
    rw [← widen id]
    rfl

abbrev Results := UInt64 → UInt64 → InstData → UInt32 → Func → I → Unit × Func
abbrev Table := UInt64 → UInt64 → UInt32 → UInt32 → I → Builder → UInt32 × Builder

def noResults (f : Func) (i : UInt32) :=
  («Func::put_inst» f i { «Func::inst» f i with r0 := n32 f.results.size.toUInt64, rn := 0 }).2

theorem no_results (f : Func) (id : UInt32) (seed : Results) (k : Nat) :
    openR (openR1 seed) f id #[] = ((),noResults f id) ∧
    «Func::make_results$fuel» (k+4) f id #[] = some ((),noResults f id) := by
  exact ⟨rfl,rfl⟩

def make (b : Builder) (d : UInt32) := «Func::make_inst» b.f (instruction d)

def layOut (b : Builder) (d : UInt32) :=
  let (i,f) := make b d
  let placed := («Func::append_inst» (noResults f i) i b.position).2
  if b.srcloc != invalid then («Func::set_srcloc» placed i b.srcloc).2 else placed

def recorded (b : Builder) (d : UInt32) :=
  let f := layOut b d
  { b with f := f, ssa := register b.ssa («Func::dest» f d).block (make b d).1 }

def emitJump (b : Builder) (d : UInt32) : UInt32 × Builder :=
  let i := (make b d).1
  (i,{ markAt (recorded b d) b.position filledStatus with last := i })

structure BuildSeeds where
  table : Table
  status : StatusLoop
  results : Results
  blocks : Declare
  preds : MovePreds

def actualBuild (s : BuildSeeds) (k : Nat) : Build :=
  let status := openF (updateAt s.status k)
  openB s.table (openH status) (openR (openR1 s.results))
    (openC (openT (initAt s.blocks k)) (openL (moveAt s.preds k))) status

theorem make_inst_frame (f : Func) (row : InstData) :
    { f with insts := («Func::make_inst» f row).2.insts } = («Func::make_inst» f row).2 := rfl

theorem build_run (b next : Builder) (d : UInt32) (s : BuildSeeds) (k : Nat)
    (entered : openH (openF (updateAt s.status k)) b = (true,next))
    (pred : openC (openT (initAt s.blocks k)) (openL (moveAt s.preds k)) next.ssa
        («Func::dest» (layOut next d) d).block (make next d).1 = ((),(recorded next d).ssa))
    (marked : openF (updateAt s.status k) (recorded next d) next.position filledStatus =
        ((),markAt (recorded next d) next.position filledStatus)) :
    actualBuild s k b (instruction d) #[] = emitJump next d := by
  have empty := (no_results (make next d).2 (make next d).1 s.results k).1
  have term : is_terminator jumpCat = true := by decide
  have cat : (instruction d).cat = jumpCat := rfl
  have field : (instruction d).d0 = d := rfl
  cases loc : next.srcloc != invalid <;>
    simp only [recorded,layOut,make,loc,filledStatus,Bool.false_eq_true,ite_false,ite_true] at pred marked <;>
    simp only [make] at empty <;>
    simp only [invalid,«$block_invalid_0»,Id.run,pure] at loc <;>
    simp (config := { implicitDefEqProofs := false }) only [actualBuild,openB,entered,Bool.not_true,make_inst_frame,empty,loc,cat,field,term,pred,register_frame,marked]
  all_goals
    simp only [emitJump,recorded,layOut,invalid,«$block_invalid_0»,Id.run,pure,loc]
    conv => rhs; rw [← mark_frame]
    rfl

theorem build_fuel (b next : Builder) (d : UInt32) (s : BuildSeeds) (k : Nat)
    (entered : «Builder::ensure_inserted_block$fuel» (k+8) b = some (true,next))
    (pred : «Ssa::declare_block_predecessor$fuel» (k+3) next.ssa
        («Func::dest» (layOut next d) d).block (make next d).1 = some ((),(recorded next d).ssa))
    (marked : «Builder::set_status$fuel» (k+1) (recorded next d) next.position filledStatus =
        some ((),markAt (recorded next d) next.position filledStatus)) :
    «Builder::build$fuel» (k+10) b (instruction d) #[] = some (emitJump next d) := by
  have empty := (no_results (make next d).2 (make next d).1 s.results (k+2)).2
  have term : is_terminator jumpCat = true := by decide
  have cat : (instruction d).cat = jumpCat := rfl
  have field : (instruction d).d0 = d := rfl
  cases loc : next.srcloc != invalid <;>
    simp only [recorded,layOut,make,loc,filledStatus,Bool.false_eq_true,ite_false,ite_true] at pred marked <;>
    simp only [make] at empty <;>
    simp only [invalid,«$block_invalid_0»,Id.run,pure] at loc <;>
    simp (config := { implicitDefEqProofs := false }) only [«Builder::build$fuel»,«$block_Builder::build_0$fuel»,«$block_Builder::build_2$fuel»,
      «$block_Builder::build_3$fuel»,«$block_Builder::build_5$fuel»,«$block_Builder::build_6$fuel»,
      «$block_Builder::build_7$fuel»,«$block_Builder::build_8$fuel»,«$block_Builder::build_10$fuel»,
      «$block_Builder::build_34$fuel»,«$block_Builder::build_36$fuel»,entered,Bool.not_true,
      make_inst_frame,empty,loc,cat,field,term,pred,register_frame,marked,Option.bind_eq_bind,Option.bind_some]
  all_goals
    simp only [emitJump,recorded,layOut,invalid,«$block_invalid_0»,Id.run,pure,loc]
    conv => rhs; rw [← mark_frame]
    rfl

theorem build_jump (b : Builder) (ok : Writable b) (small : b.ssa.preds.size < 2^64)
    (d : UInt32) (s : BuildSeeds) :
    Stable (fun k => actualBuild s k b (instruction d) #[])
      (fun k => «Builder::build$fuel» k b (instruction d) #[]) (emitJump (ensure b) d) := by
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
  obtain ⟨q,run⟩ := ensure_layout b ok s.status
  obtain ⟨p,prev⟩ := predecessor (ensure b).ssa («Func::dest» (layOut (ensure b) d) d).block
    (make (ensure b) d).1 s.blocks s.preds preds
  obtain ⟨u,write⟩ := set_status (recorded (ensure b) d) (ensure b).position filledStatus s.status fits
  refine ⟨max q (max p u)+10,?_⟩
  intro k h
  obtain ⟨m,rfl⟩ : ∃ m, k = m+10 := ⟨k-10,by omega⟩
  exact ⟨build_run _ _ _ _ _ (run (m+10) (by omega)).1 (prev (m+10) (by omega)).1
    (write (m+10) (by omega)).1,
    build_fuel _ _ _ s _ (run (m+8) (by omega)).2 (prev (m+3) (by omega)).2 (write (m+1) (by omega)).2⟩

def shape (r : BlockData) := (r.p0,r.pn)

structure Kept (f g : Func) : Prop where
  args : g.args = f.args
  dests : g.dests = f.dests
  params : g.params = f.params
  vals : g.vals = f.vals
  blocks : g.blocks.size = f.blocks.size
  slots : ∀ x, shape («Func::blk» g x) = shape («Func::blk» f x)

theorem Kept.self (f : Func) : Kept f f := ⟨rfl,rfl,rfl,rfl,rfl,fun _ => rfl⟩

theorem Kept.trans {f g h : Func} (a : Kept f g) (b : Kept g h) : Kept f h :=
  ⟨b.args.trans a.args,b.dests.trans a.dests,b.params.trans a.params,b.vals.trans a.vals,
    b.blocks.trans a.blocks,fun x => (b.slots x).trans (a.slots x)⟩

theorem kept_write (f : Func) (b : UInt32) (row : BlockData)
    (same : shape row = shape («Func::blk» f b)) :
    Kept f («Func::put_blk» f b row).2 := by
  have changeBlocks : («Func::put_blk» f b row).2.blocks = f.blocks.setIfInBounds b.toNat row := by
    simp only [«Func::put_blk»,«$block_Func::put_blk_0»,widen]
    rfl
  refine ⟨rfl,rfl,rfl,rfl,by rw [changeBlocks]; simp,?_⟩
  intro x
  by_cases inRange : b.toNat < f.blocks.size
  · by_cases hit : x.toNat = b.toNat
    · have id : x = b := UInt32.toNat_inj.mp hit
      subst x
      rw [← same]
      simp only [«Func::blk»,«$block_Func::blk_0»,widen,changeBlocks,
        Array.setIfInBounds,inRange,dite_eq_left,Array.getElem?_set_self]
      rfl
    · simp only [«Func::blk»,«$block_Func::blk_0»,widen,changeBlocks,
        Array.setIfInBounds,inRange,dite_eq_left,Array.getElem?_set_ne inRange (Ne.symm hit)]
  · simp only [«Func::blk»,«$block_Func::blk_0»,widen,changeBlocks,
      Array.setIfInBounds,dite_eq_right inRange]

theorem linked_block (f : Func) (id : UInt32) :
    let g := («Func::append_block» f id).2
    Kept f g ∧ g.insts = f.insts := by
  let old := «Func::blk» f id
  let new := { old with inserted := true, prev := f.llast, next := invalid }
  let previous := { «Func::blk» f f.llast with next := id }
  have changed := kept_write f f.llast previous rfl
  cases linked : («Func::blk» f id).inserted <;> cases empty : f.llast == invalid <;>
    simp only [invalid,«$block_invalid_0»,Id.run,pure] at empty <;>
    simp only [«Func::append_block»,«$block_Func::append_block_0»,«$block_Func::append_block_2»,
      «$block_Func::append_block_3»,linked,empty]
  · have write := kept_write { («Func::put_blk» f f.llast previous).2 with llast := id }
      id new (changed.slots id).symm
    refine ⟨changed.trans (Kept.trans ?_ write),rfl⟩
    exact ⟨rfl,rfl,rfl,rfl,rfl,fun _ => rfl⟩
  · have write := kept_write { f with lfirst := id, llast := id } id new rfl
    refine ⟨Kept.trans ?_ write,rfl⟩
    exact ⟨rfl,rfl,rfl,rfl,rfl,fun _ => rfl⟩
  · exact ⟨Kept.self f,rfl⟩
  · exact ⟨Kept.self f,rfl⟩

theorem ensured (b : Builder) :
    Kept b.f (ensure b).f ∧ (ensure b).f.insts = b.f.insts ∧ (ensure b).position = b.position := by
  unfold ensure
  split
  · rw [markAt,(mark_fields _ _ _ _).1,(mark_fields _ _ _ _).2.2.1]
    unfold inserted
    split
    · exact ⟨Kept.self _,rfl,rfl⟩
    · have app := linked_block b.f b.position
      exact ⟨app.1,app.2,rfl⟩
  · exact ⟨Kept.self _,rfl,rfl⟩

theorem put_inst_reads (f : Func) (i : UInt32) (data : InstData) (valid : i.toNat < f.insts.size) :
    let g := («Func::put_inst» f i data).2
    «Func::inst» g i = data ∧ g.insts.size = f.insts.size := by
  have changeInst : («Func::put_inst» f i data).2.insts = f.insts.setIfInBounds i.toNat data := by
    simp only [«Func::put_inst»,«$block_Func::put_inst_0»,widen]
    rfl
  simp only [«Func::inst»,«$block_Func::inst_0»,widen,changeInst,Array.setIfInBounds,
    valid,dite_eq_left,Array.getElem?_set_self,Array.size_set]
  exact ⟨rfl,True.intro⟩

theorem put_blk_reads (f : Func) (id : UInt32) (row : BlockData) (valid : id.toNat < f.blocks.size) :
    «Func::blk» («Func::put_blk» f id row).2 id = row := by
  simp only [«Func::blk»,«$block_Func::blk_0»,«Func::put_blk»,«$block_Func::put_blk_0»,
    widen,Id.run,pure,Array.setIfInBounds,valid,dite_eq_left,Array.getElem?_set_self]
  rfl

theorem append_write (f : Func) (i id : UInt32) (data : InstData) (row : BlockData)
    (valid : i.toNat < f.insts.size) (inside : id.toNat < f.blocks.size)
    (same : shape row = shape («Func::blk» f id)) :
    let g := («$block_Func::append_inst_3» data row id i f).2
    Kept f g ∧ «Func::inst» g i = data ∧ g.insts.size = f.insts.size ∧
      («Func::blk» g id).last = i := by
  let mid := («Func::put_inst» f i data).2
  let last := { row with last := i }
  have written := put_inst_reads f i data valid
  have kept := kept_write mid id last same
  have saved := put_blk_reads mid id last inside
  refine ⟨Kept.trans (g := mid) ⟨rfl,rfl,rfl,rfl,rfl,fun _ => rfl⟩ kept,written.1,written.2,?_⟩
  exact congrArg BlockData.last saved

theorem append_read (f : Func) (i id : UInt32) (valid : i.toNat < f.insts.size)
    (inside : id.toNat < f.blocks.size) :
    let g := («Func::append_inst» f i id).2
    let data := { «Func::inst» f i with block := id, prev := («Func::blk» f id).last, next := invalid }
    Kept f g ∧ «Func::inst» g i = data ∧ g.insts.size = f.insts.size ∧
      («Func::blk» g id).last = i := by
  let block := «Func::blk» f id
  let data := { «Func::inst» f i with block := id, prev := block.last, next := invalid }
  let previous := { «Func::inst» f block.last with next := i }
  let mid := («Func::put_inst» f block.last previous).2
  have size : mid.insts.size = f.insts.size := by
    simp only [mid,«Func::put_inst»,«$block_Func::put_inst_0»,Id.run,pure,Array.size_setIfInBounds]
  cases empty : («Func::blk» f id).last == invalid <;>
    simp only [invalid,«$block_invalid_0»,Id.run,pure] at empty <;>
    simp only [«Func::append_inst»,«$block_Func::append_inst_0»,empty]
  · have h := append_write mid i id data block (by rw [size]; exact valid) inside rfl
    exact ⟨Kept.trans (g := mid) ⟨rfl,rfl,rfl,rfl,rfl,fun _ => rfl⟩ h.1,h.2.1,h.2.2.1.trans size,h.2.2.2⟩
  · exact append_write f i id data { block with first := i } valid inside rfl

def place (b : Builder) (d : InstData) : Builder :=
  let (i,f) := «Func::make_inst» b.f d
  let placed := («Func::append_inst» (noResults f i) i b.position).2
  let final := if b.srcloc != invalid then («Func::set_srcloc» placed i b.srcloc).2 else placed
  { b with f := final }

def SameRow (d x : InstData) (block : UInt32) : Prop :=
  x.cat = d.cat ∧ x.op = d.op ∧ x.ty = d.ty ∧ x.imm = d.imm ∧ x.flags = d.flags ∧
  x.offset = d.offset ∧ x.a0 = d.a0 ∧ x.an = d.an ∧ x.d0 = d.d0 ∧ x.dn = d.dn ∧ x.rn = 0 ∧ x.block = block

theorem read_back (b : Builder) (d : InstData) (small : b.f.insts.size < invalid.toNat)
    (inside : b.position.toNat < b.f.blocks.size) :
    let f := (place b d).f
    let i := («Func::make_inst» b.f d).1
    Kept b.f f ∧ i.toNat = b.f.insts.size ∧ i ≠ invalid ∧ f.insts.size = b.f.insts.size+1 ∧
      («Func::blk» f b.position).last = i ∧ SameRow d («Func::inst» f i) b.position := by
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
  let g := noResults f i
  have init := put_inst_reads f i { «Func::inst» f i with r0 := n32 f.results.size.toUInt64, rn := 0 } ok
  have count : g.insts.size = f.insts.size := init.2
  have initial : «Func::inst» g i = { d with r0 := n32 f.results.size.toUInt64, rn := 0 } := by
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
  unfold place
  cases loc : b.srcloc != invalid <;> simp only [Bool.false_eq_true,ite_false,ite_true]
  · refine ⟨kept,fresh,present,rows,app.2.2.2,?_⟩
    change SameRow d («Func::inst» mid i) b.position
    rw [placed]
    simp only [SameRow, and_self]
  · let final := («Func::set_srcloc» mid i b.srcloc).2
    have src := put_inst_reads mid i { «Func::inst» mid i with srcloc := b.srcloc }
      (by rw [rows,fresh]; omega)
    have copy : «Func::inst» final i = { «Func::inst» mid i with srcloc := b.srcloc } := src.1
    have intact : Kept mid final := ⟨rfl,rfl,rfl,rfl,rfl,fun _ => rfl⟩
    refine ⟨kept.trans intact,fresh,present,src.2.trans rows,app.2.2.2,?_⟩
    change SameRow d («Func::inst» final i) b.position
    rw [copy,placed]
    simp only [SameRow, and_self]

theorem placed (b : Builder) (d : UInt32) (small : b.f.insts.size < invalid.toNat)
    (inside : b.position.toNat < b.f.blocks.size) :
    let f := layOut b d
    let i := (make b d).1
    let data := «Func::inst» f i
    Kept b.f f ∧ i.toNat = b.f.insts.size ∧ i ≠ invalid ∧ f.insts.size = b.f.insts.size+1 ∧
      («Func::blk» f b.position).last = i ∧ data.cat = jumpCat ∧ data.d0 = d ∧ data.dn = 1 ∧
      data.rn = 0 ∧ data.block = b.position := by
  obtain ⟨kept,idx,fresh,count,tail,h⟩ := read_back b (instruction d) small inside
  obtain ⟨cat,_,_,_,_,_,_,_,dest,n,empty,block⟩ := h
  exact ⟨kept,idx,fresh,count,tail,cat,dest,n,empty,block⟩

theorem kept_param {f g : Func} (kept : Kept f g) (block k : UInt32) :
    «Func::param» g block k = «Func::param» f block k := by
  have start : («Func::blk» g block).p0 = («Func::blk» f block).p0 := congrArg Prod.fst (kept.slots block)
  have len : («Func::blk» g block).pn = («Func::blk» f block).pn := congrArg Prod.snd (kept.slots block)
  simp only [«Func::param»,«$block_Func::param_0»,«$block_Func::param_2»,«$block_Func::param_3»,
    start,len,kept.params]

theorem kept_enter {f g : Func} (kept : Kept f g) {α : Type} (read : UInt32 → α) (d : UInt32) :
    enter read (d,g) = enter read (d,f) := by
  have dest : «Func::dest» g d = «Func::dest» f d := by
    simp only [«Func::dest»,«$block_Func::dest_0»,kept.dests]
  simp only [enter,observe,dest,kept_param kept,kept.args]

def placedRow (out : Builder) := «Func::inst» out.f out.last

structure Stored (b : Builder) (d : UInt32) (out : Builder) : Prop where
  kept : Kept b.f out.f
  fresh : out.last.toNat = b.f.insts.size
  present : out.last ≠ invalid
  count : out.f.insts.size = b.f.insts.size+1
  block : («Func::blk» out.f b.position).last = out.last
  status : out.status[b.position.toNat]? = some filledStatus
  op : (placedRow out).cat = jumpCat
  start : (placedRow out).d0 = d
  arity : (placedRow out).dn = 1
  results : (placedRow out).rn = 0
  source : (placedRow out).block = b.position

theorem inserted_jump (b : Builder) (d : UInt32)
    (small : b.f.insts.size < invalid.toNat) (inside : b.position.toNat < b.f.blocks.size) :
    Stored b d (emitJump (ensure b) d).2 := by
  obtain ⟨kept,rows,pos⟩ := ensured b
  have count : (ensure b).f.insts.size < invalid.toNat := by rw [rows]; exact small
  have valid : (ensure b).position.toNat < (ensure b).f.blocks.size := by
    rw [pos,kept.blocks]
    exact inside
  obtain ⟨alive,fresh,present,added,linked,op,start,arity,results,source⟩ := placed _ d count valid
  rw [rows] at fresh added
  rw [pos] at linked source
  let laid := recorded (ensure b) d
  have fields : (markAt (recorded (ensure b) d) (ensure b).position filledStatus).f = layOut (ensure b) d :=
    (mark_fields _ _ _ _).1
  have status := mark_set laid (ensure b).position filledStatus _ rfl
  constructor
  all_goals simp only [placedRow,emitJump,fields]
  · exact kept.trans alive
  · exact fresh
  · exact present
  · exact added
  · exact linked
  · rw [← pos]
    exact status
  · exact op
  · exact start
  · exact arity
  · exact results
  · exact source

theorem stored_operands {b out : Builder} {d : UInt32} (saved : Stored b d out)
    {α : Type} (read : UInt32 → α) :
    jumpOperands read out (placedRow out) = jumpOperands read b (instruction d) := by
  rw [jumpOperands,saved.start,kept_enter saved.kept]
  rfl

theorem fail_frame (b : Builder) (reason : String) :
    { b with error := («Builder::fail» b reason).2.error } = («Builder::fail» b reason).2 := by
  cases empty : b.error.size.toUInt64 == 0 <;>
    simp only [«Builder::fail»,«$block_Builder::fail_0»,empty] <;> rfl

theorem build_denied (b : Builder) (s : BuildSeeds) (d : UInt32)
    (blocked : b.position = invalid ∨ «Builder::is_filled» b b.position = true) :
    ∃ out, out.f = b.f ∧ out.ssa = b.ssa ∧
      Stable (fun k => actualBuild s k b (instruction d) #[])
        (fun k => «Builder::build$fuel» k b (instruction d) #[]) (invalid,out) := by
  have fail (reason : String) :
      («Builder::fail» b reason).2.f = b.f ∧ («Builder::fail» b reason).2.ssa = b.ssa := by
    cases empty : b.error.size.toUInt64 == 0 <;>
      simp only [«Builder::fail»,«$block_Builder::fail_0»,empty] <;> exact ⟨rfl,rfl⟩
  by_cases missing : b.position = invalid
  · have absent := beq_iff_eq.mpr missing
    simp only [invalid,«$block_invalid_0»,Id.run,pure] at absent
    let reason := "no block to insert into: call switch_to_block first"
    refine ⟨_,(fail reason).1,(fail reason).2,5,?_⟩
    intro k h
    obtain ⟨m,rfl⟩ : ∃ m, k = m+5 := ⟨k-5,by omega⟩
    constructor
    · simp (config := { implicitDefEqProofs := false }) only [actualBuild,openB,openH,absent,fail_frame]
      rfl
    · simp (config := { implicitDefEqProofs := false }) only [«Builder::build$fuel»,«$block_Builder::build_0$fuel»,
        «Builder::ensure_inserted_block$fuel»,«$block_Builder::ensure_inserted_block_0$fuel»,«$block_Builder::ensure_inserted_block_1$fuel»,absent,fail_frame]
      rfl
  · have filled := blocked.resolve_left missing
    have pristine : «Builder::is_pristine» b b.position = false := by
      change («Builder::status_of» b b.position == filledStatus) = true at filled
      change («Builder::status_of» b b.position == 0) = false
      rw [beq_iff_eq.mp filled]
      rfl
    have present := beq_eq_false_iff_ne.mpr missing
    simp only [invalid,«$block_invalid_0»,Id.run,pure] at present
    let reason := "you cannot add an instruction to a block already filled"
    refine ⟨_,(fail reason).1,(fail reason).2,8,?_⟩
    intro k h
    obtain ⟨m,rfl⟩ : ∃ m, k = m+8 := ⟨k-8,by omega⟩
    constructor
    · simp (config := { implicitDefEqProofs := false }) only [actualBuild,openB,openH,present,pristine,filled,fail_frame]
      rfl
    · simp (config := { implicitDefEqProofs := false }) only [«Builder::build$fuel»,«$block_Builder::build_0$fuel»,
        «Builder::ensure_inserted_block$fuel»,«$block_Builder::ensure_inserted_block_0$fuel»,
        «$block_Builder::ensure_inserted_block_2$fuel»,«$block_Builder::ensure_inserted_block_3$fuel»,
        «$block_Builder::ensure_inserted_block_6$fuel»,«$block_Builder::ensure_inserted_block_11$fuel»,present,pristine,filled,fail_frame]
      rfl

end Resumption.Vesper.Transfer

namespace Vesper.ArenaCorrespondence
open HandlerGrades Resumption.Vesper.Transfer

structure Insertion (r : ArenaRequest) where
  g : BuilderSite r
  s : BuildSeeds
  writable : Writable g.after
  position : g.after.position.toNat < g.after.f.blocks.size
  small : g.after.f.insts.size < Resumption.Vesper.invalid.toNat
  preds : g.after.ssa.preds.size < 2^64

def insertAt (r : ArenaRequest) (a : Insertion r) (k : Nat) :=
  let x := a.g.p.site
  jumpExec a.g.validate x.seed.a (actualBuild a.s k) a.g.after x.route.block x.route.inputs k

noncomputable def insertReport (r : ArenaRequest) (a : Insertion r) (k : Nat) :=
  let x := a.g.p.site
  jumpFuel a.g.after x.route.block x.route.inputs k

def fromRow (r : ArenaRequest) (g : BuilderSite r) (result : Unit × Resumption.Vesper.Builder) :=
  let frame := builderPair g.before g.p.resultType g.p.stateType g.declare g.p.base
  returnVia r.cursor (returnedFrame g.after frame)
    (some (jumpOperands g.p.site.read result.2 (placedRow result.2)))

theorem insertion_link (r : ArenaRequest) (a : Insertion r) (c : Caller) :
    let g := a.g
    let x := g.p.site.route
    ∃ q, ∀ k ≥ q,
      Stored (pending g.after x) x.dest.1 (insertAt r a k).2 ∧
      insertReport r a k = some (insertAt r a k) ∧
      fromRow r g (insertAt r a k) = callLinked r.cursor r.bytes r.limit r.alignment c := by
  let g := a.g
  let x := g.p.site.route
  let b := pending g.after x
  have writable : Writable b := ⟨a.writable.position,a.writable.openBlock,a.writable.fits⟩
  have small : b.f.insts.size < Resumption.Vesper.invalid.toNat := by
    have size := a.small
    rw [g.afterFunc] at size
    exact size
  have position : b.position.toNat < b.f.blocks.size := by
    have pos := a.position
    rw [g.afterFunc] at pos
    exact pos
  obtain ⟨q,send⟩ := submitted_link r g c
  obtain ⟨p,build⟩ := build_jump b writable a.preds x.dest.1 a.s
  have stored := inserted_jump b x.dest.1 small position
  refine ⟨max q p,?_⟩
  intro k h
  obtain ⟨forward,link,_⟩ := send k (by omega)
  obtain ⟨actual,evidence⟩ := build k (by omega)
  have inserted : insertAt r a k = ((),(emitJump (ensure b) x.dest.1).2) :=
    (forward.1 (actualBuild a.s k)).trans (congrArg (fun out => ((),out.2)) actual)
  rw [inserted]
  refine ⟨stored,?_,?_⟩
  · exact forward.2.trans (congrArg (Option.map (fun out => ((),out.2))) evidence)
  · simp only [fromRow,stored_operands stored]
    exact link

abbrev Insertions := List UInt64 → (r : ArenaRequest) → Insertion r

def fromCode (sites : Insertions) (k : Nat) : Edge := fun h r =>
  some (fromRow r (sites h r).g (insertAt r (sites h r) k))

noncomputable def fromEvidence (sites : Insertions) (k : Nat) : Edge := fun h r =>
  (insertReport r (sites h r) k).map (fromRow r (sites h r).g)

theorem insertions_total (s : Scope) (sites : Insertions) (callers : List UInt64 → Caller)
    (history : List UInt64) (p : UInt64) (jobs : Schedule Program) :
    ∃ bs last value q,
      ((∃ body, Selected s p jobs bs last body ∧
        value = charge (bs.map fun b => b.work.toNat).sum
          (viaPrelude (arena s.limit.toNat) body (finish (arena s.limit.toNat)) last.toNat)) ∨
      (∃ denied, FirstRefusal s p jobs bs last denied ∧
        value = (⟨(.value s.limit.toNat,last.toNat),(bs.map fun b => b.work.toNat).sum⟩ : Result))) ∧
      linkedRun s callers history p jobs = some value ∧
      ∀ k ≥ q, routed s (fromCode sites k) history p jobs = some (some value) ∧
        routed s (fromEvidence sites k) history p jobs = some (some value) := by
  obtain ⟨q,run⟩ := routed_agree s callers (fromCode sites) (by
    intro h r
    obtain ⟨q,link⟩ := insertion_link r (sites h r) (callers h)
    exact ⟨q,fun k hk => congrArg some (link k hk).2.2⟩) history p jobs
  obtain ⟨u,report⟩ := routed_agree s callers (fromEvidence sites) (by
    intro h r
    obtain ⟨q,link⟩ := insertion_link r (sites h r) (callers h)
    refine ⟨q,?_⟩
    intro k hk
    rw [fromEvidence,(link k hk).2.1,Option.map_some,(link k hk).2.2]) history p jobs
  obtain ⟨bs,last,value,out,linked,_⟩ :=
    submissions_total s (fun h r => (sites h r).g) callers history p jobs
  refine ⟨bs,last,value,max q u,out,linked,?_⟩
  intro k hk
  rw [run k (by omega),report k (by omega),linked]
  exact ⟨rfl,rfl⟩

end Vesper.ArenaCorrespondence
