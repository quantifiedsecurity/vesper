namespace Resumption.Vesper.Transfer
open ResumeEquations

abbrev U := Array UInt64
abbrev I := Array UInt32
abbrev Slots := UInt64 → UInt64 → UInt64 → U → UInt64 → U → UInt64
abbrev Operands := UInt64 → UInt64 → I → U → I → Unit × I
abbrev Args := UInt64 → UInt64 → UInt32 → Func → I → UInt32 × Func

def Stable {α : Type} (exec : Nat → α) (fuel : Nat → Option α) (x : α) :=
  ∃ bound, ∀ k ≥ bound, exec k = x ∧ fuel k = some x

def slots (base : Slots) : Nat → Slots
  | 0 => base
  | n+1 => openS1 (slots base n)

def operands (base : Operands) : Nat → Operands
  | 0 => base
  | n+1 => openV1 (operands base n)

def args (base : Args) : Nat → Args
  | 0 => base
  | n+1 => openA1 (args base n)

abbrev absent : UInt64 := 18446744073709551615

theorem access (values : I) (entries : U) (i : UInt64) :
    at32 values i = values[i.toNat]?.getD 4294967295 ∧
    at64 entries i = entries[i.toNat]?.getD 0 := by
  constructor
  · simp only [at32, «$block_at32_0»]
    cases values[i.toNat]? <;> rfl
  · simp only [at64, «$block_at64_0»]
    cases entries[i.toNat]? <;> rfl

def checkArity (params : U) (count i : UInt64) : UInt64 :=
  if i = absent then absent else if count = 0 then absent
  else if params[i.toNat]?.getD 0 = count-1 then i else absent

theorem no_slot (next : Slots) (n : Nat) (names params : U) (key count : UInt64) :
    openS1 next absent 0 key names count params = absent ∧
    «$block_continuation_slot_1$fuel» (n+9) absent 0 key names count params = some absent := by
  constructor <;> rfl

theorem skip_slot (next : Slots) (n : Nat) (names params : U) (key count i : UInt64)
    (pos : i ≠ 0) (skip : at64 names (i-1) ≠ key) :
    openS1 next absent i key names count params = next absent (i-1) key names count params ∧
    «$block_continuation_slot_1$fuel» (m := Option) (n+5) absent i key names count params =
      «$block_continuation_slot_1$fuel» n absent (i-1) key names count params := by
  constructor
  · simp only [openS1,beq_eq_false_iff_ne.mpr pos,beq_eq_false_iff_ne.mpr skip]
    rfl
  · simp only [«$block_continuation_slot_1$fuel»,«$block_continuation_slot_4$fuel»,
      «$block_continuation_slot_5$fuel»,«$block_continuation_slot_8$fuel»,
      «$block_continuation_slot_9$fuel»,beq_eq_false_iff_ne.mpr pos,beq_eq_false_iff_ne.mpr skip]
    rfl

theorem found_slot (next : Slots) (n : Nat) (names params : U) (key count i : UInt64)
    (pos : i ≠ 0) (same : at64 names (i-1) = key) :
    openS1 next absent i key names count params = checkArity params count (i-1) ∧
    «$block_continuation_slot_1$fuel» (n+11) absent i key names count params =
      some (checkArity params count (i-1)) := by
  have val := (access #[] params (i-1)).2
  constructor
  · simp only [openS1,beq_eq_false_iff_ne.mpr pos,same,beq_self_eq_true,val]
    by_cases eq : i-1 = absent
    · rw [eq]; rfl
    by_cases zero : count = 0
    · rw [zero]
      simp only [checkArity,eq,absent,beq_eq_false_iff_ne.mpr eq]
      rfl
    by_cases ok : params[(i-1).toNat]?.getD 0 = count-1 <;>
      simp [checkArity,eq,zero,ok,absent,Id.run,pure] at *
  · simp only [«$block_continuation_slot_1$fuel»,«$block_continuation_slot_4$fuel»,
      «$block_continuation_slot_5$fuel»,«$block_continuation_slot_7$fuel»,
      «$block_continuation_slot_2$fuel»,«$block_continuation_slot_11$fuel»,
      «$block_continuation_slot_12$fuel»,«$block_continuation_slot_13$fuel»,
      «$block_continuation_slot_14$fuel»,«$block_continuation_slot_15$fuel»,
      «$block_continuation_slot_16$fuel»,«$block_continuation_slot_17$fuel»,
      «$block_continuation_slot_18$fuel»,«$block_continuation_slot_19$fuel»,
      beq_eq_false_iff_ne.mpr pos,same,beq_self_eq_true,val]
    by_cases eq : i-1 = absent
    · rw [eq]; rfl
    by_cases zero : count = 0
    · rw [zero]
      simp only [checkArity,eq,absent,beq_eq_false_iff_ne.mpr eq]
      rfl
    by_cases ok : params[(i-1).toNat]?.getD 0 = count-1 <;>
      simp [checkArity,eq,zero,ok,absent,pure] at *

def resolve (names params : U) (key count : UInt64) : Nat → UInt64
  | 0 => absent
  | i+1 =>
    if names[i]? = some key then checkArity params count i.toUInt64
    else resolve names params key count i

theorem slot_loop (base : Slots) (names params : U) (key count : UInt64) (j : Nat)
    (inside : j ≤ names.size) (small : j < 2^64) :
    Stable (fun n => slots base n absent j.toUInt64 key names count params)
      (fun n => «$block_continuation_slot_1$fuel» n absent j.toUInt64 key names count params)
      (resolve names params key count j) := by
  induction j with
  | zero =>
    refine ⟨9,?_⟩
    intro n h
    obtain ⟨m,rfl⟩ : ∃ m, n = m+9 := ⟨n-9,by omega⟩
    exact no_slot (slots base (m+8)) m names params key count
  | succ j ih =>
    have pos : (j+1).toUInt64 ≠ 0 := by
      intro h
      have nat := congrArg UInt64.toNat h
      rw [Nat.toUInt64,UInt64.toNat_ofNat',Nat.mod_eq_of_lt small] at nat
      exact Nat.succ_ne_zero _ nat
    have prev : (j+1).toUInt64 - 1 = j.toUInt64 := by
      rw [Nat.toUInt64,UInt64.ofNat_add,show UInt64.ofNat 1 = 1 from rfl,UInt64.add_sub_cancel]
    have coord : j.toUInt64.toNat = j := Nat.mod_eq_of_lt (by omega)
    have test : at64 names ((j+1).toUInt64-1) = key ↔ names[j]? = some key := by
      rw [prev,(access #[] names _).2,coord, Array.getElem?_eq_getElem (by omega : j < names.size)]
      simp
    by_cases eq : names[j]? = some key
    · refine ⟨11,?_⟩
      intro n h
      obtain ⟨m,rfl⟩ : ∃ m, n = m+11 := ⟨n-11,by omega⟩
      have hit := found_slot (slots base (m+10)) m names params key count _ pos (test.mpr eq)
      rw [prev] at hit
      rw [resolve,ite_eq_left eq]
      exact hit
    · obtain ⟨q,run⟩ := ih (by omega) (by omega)
      refine ⟨q+5,?_⟩
      intro n h
      obtain ⟨m,rfl⟩ : ∃ m, n = m+5 := ⟨n-5,by omega⟩
      have step := skip_slot (slots base (m+4)) m names params key count _ pos (mt test.mp eq)
      rw [prev] at step
      rw [resolve,ite_eq_right eq]
      exact ⟨step.1.trans (run (m+4) (by omega)).1,step.2.trans (run m (by omega)).2⟩

theorem resolve_exact (base : Slots) (names params : U) (key count : UInt64)
    (small : names.size < 2^64) :
    Stable (fun n => openS (slots base n) names params key count)
      (fun n => «continuation_slot$fuel» n names params key count)
      (resolve names params key count names.size) := by
  obtain ⟨q,run⟩ := slot_loop base names params key count _ (Nat.le_refl _) small
  refine ⟨q+2,?_⟩
  intro n h
  obtain ⟨m,rfl⟩ : ∃ m, n = m+2 := ⟨n-2,by omega⟩
  exact ⟨(run (m+2) (by omega)).1,(run m (by omega)).2⟩

def Latest (names : U) (key : UInt64) (i : Nat) : Prop :=
  names[i]? = some key ∧ ∀ j, i < j → j < names.size → names[j]? ≠ some key

theorem latest_slot (names params : U) (key count : UInt64) (i : Nat)
    (last : Latest names key i) (j : Nat) (found : i < j) (bound : j ≤ names.size) :
    resolve names params key count j = checkArity params count i.toUInt64 := by
  induction j with
  | zero => omega
  | succ j ih =>
    by_cases h : i = j
    · subst j
      rw [resolve,ite_eq_left last.1]
    · rw [resolve,ite_eq_right (last.2 j (by omega) bound)]
      exact ih (by omega) (by omega)

theorem active_slot (base : Slots) (names params : U) (key count : UInt64) (i : Nat)
    (last : Latest names key i) (small : names.size < 2^64) :
    Stable (fun n => openS (slots base n) names params key count)
      (fun n => «continuation_slot$fuel» n names params key count)
      (if count ≠ 0 ∧ params[i]?.getD 0 = count-1 then i.toUInt64 else absent) := by
  have ok : i < names.size := Array.getElem?_eq_some_iff.mp last.1 |>.choose
  have coord : i.toUInt64.toNat = i := Nat.mod_eq_of_lt (by omega)
  have good : i.toUInt64 ≠ absent := by
    intro h
    rw [h] at coord
    change 18446744073709551615 = i at coord
    omega
  have spec := resolve_exact base names params key count small
  rw [latest_slot names params key count i last _ ok (Nat.le_refl _),
    checkArity, ite_eq_right good,coord] at spec
  by_cases zero : count = 0 <;> simpa [zero] using spec

theorem unbound (base : Slots) (names params : U) (key count : UInt64)
    (miss : ∀ i, i < names.size → names[i]? ≠ some key) (small : names.size < 2^64) :
    Stable (fun n => openS (slots base n) names params key count)
      (fun n => «continuation_slot$fuel» n names params key count) absent := by
  have missing : ∀ j, j ≤ names.size → resolve names params key count j = absent := by
    intro j
    induction j with
    | zero => exact fun _ => rfl
    | succ j ih =>
      intro bound
      rw [resolve,ite_eq_right (miss j bound)]
      exact ih (by omega)
  exact missing _ (Nat.le_refl _) ▸ resolve_exact base names params key count small

def reads (values : I) (op : UInt64) := values[op.toNat]?.getD 4294967295

theorem operands_loop (base : Operands) (values : I) (ops : U) (count : UInt64)
    (i : UInt64) (out : I) (rest : _root_.List UInt64)
    (len : i.toNat + rest.length = count.toNat)
    (contents : ∀ j (h : j < rest.length), ops[i.toNat+j]? = some rest[j]) :
    Stable (fun n => operands base n i count out ops values)
      (fun n => «$block_resume_values_1$fuel» n i count out ops values)
      ((), out ++ (rest.map (reads values)).toArray) := by
  induction rest generalizing i out with
  | nil =>
    have no : ¬i < count := by rw [UInt64.lt_iff_toNat_lt]; simp only [List.length_nil] at len; omega
    refine ⟨2,?_⟩
    intro n h
    obtain ⟨m,rfl⟩ : ∃ m, n = m+2 := ⟨n-2,by omega⟩
    simp only [operands,openV1,«$block_resume_values_1$fuel»,«$block_resume_values_3$fuel»,
      decide_eq_false no,List.map_nil,Array.append_empty]
    exact ⟨rfl,rfl⟩
  | cons a rest ih =>
    rw [List.length_cons] at len
    have yes : i < count := by rw [UInt64.lt_iff_toNat_lt]; omega
    have plus : (i+1).toNat = i.toNat+1 := by
      rw [UInt64.toNat_add,show (1:UInt64).toNat = 1 from rfl,Nat.mod_eq_of_lt]
      have mx := count.toNat_lt
      omega
    have head : ops[i.toNat]? = some a := contents 0 (by simp)
    have step : at32 values (at64 ops i) = reads values a := by
      rw [(access values ops i).2,head]
      exact (access values ops a).1
    obtain ⟨q,run⟩ := ih (i+1) (out.push (reads values a)) (by omega) (by
      intro j h
      rw [plus,Nat.add_assoc,Nat.add_comm 1]
      exact contents (j+1) (by simp [h]))
    refine ⟨q+3,?_⟩
    intro n h
    obtain ⟨m,rfl⟩ : ∃ m, n = m+3 := ⟨n-3,by omega⟩
    rw [List.map_cons,List.toArray_cons,← Array.append_assoc,Array.append_singleton]
    simp only [operands,openV1,«$block_resume_values_1$fuel»,«$block_resume_values_2$fuel»,
      «$block_resume_values_4$fuel»,decide_eq_true yes,step]
    exact ⟨(run (m+2) (by omega)).1,(run m (by omega)).2⟩

theorem operand_order (base : Operands) (values : I) (callee : UInt64) (out : I)
    (ids : _root_.List UInt64) (small : ids.length + 1 < 2^64) :
    Stable (fun n => openV (operands base n) values (callee :: ids).toArray out)
      (fun n => «resume_values$fuel» n values (callee :: ids).toArray out)
      ((), out ++ (ids.map (reads values)).toArray) := by
  have bound : (callee :: ids).toArray.size.toUInt64.toNat = ids.length + 1 := by
    rw [List.size_toArray,List.length_cons]
    exact Nat.mod_eq_of_lt small
  obtain ⟨q,run⟩ := operands_loop base values (callee :: ids).toArray
    (callee :: ids).toArray.size.toUInt64 1 out ids (by rw [bound,Nat.add_comm]; rfl)
    (by intro j h; rw [Nat.add_comm]; simp [h])
  refine ⟨q+2,?_⟩
  intro n h
  obtain ⟨m,rfl⟩ : ∃ m, n = m+2 := ⟨n-2,by omega⟩
  exact ⟨(run (m+2) (by omega)).1,(run m (by omega)).2⟩

theorem args_loop (base : Args) (a0 : UInt32) (vals : I) (count : UInt64)
    (i : UInt64) (f : Func) (rest : _root_.List UInt32)
    (len : i.toNat + rest.length = count.toNat)
    (contents : ∀ j (h : j < rest.length), vals[i.toNat+j]? = some rest[j]) :
    Stable (fun n => args base n i count a0 f vals)
      (fun n => «$block_Func::push_args_1$fuel» n i count a0 f vals)
      (a0,{ f with args := f.args ++ rest.toArray }) := by
  induction rest generalizing i f with
  | nil =>
    have no : ¬i < count := by rw [UInt64.lt_iff_toNat_lt]; simp only [List.length_nil] at len; omega
    refine ⟨2,?_⟩
    intro n h
    obtain ⟨m,rfl⟩ : ∃ m, n = m+2 := ⟨n-2,by omega⟩
    simp only [args,openA1,«$block_Func::push_args_1$fuel»,«$block_Func::push_args_3$fuel»,
      decide_eq_false no,Array.append_empty]
    exact ⟨rfl,rfl⟩
  | cons a rest ih =>
    rw [List.length_cons] at len
    have yes : i < count := by rw [UInt64.lt_iff_toNat_lt]; omega
    have plus : (i+1).toNat = i.toNat+1 := by
      rw [UInt64.toNat_add,show (1:UInt64).toNat = 1 from rfl,Nat.mod_eq_of_lt]
      have mx := count.toNat_lt
      omega
    have head : vals[i.toNat]? = some a := contents 0 (by simp)
    obtain ⟨q,run⟩ := ih (i+1) { f with args := f.args.push a } (by omega) (by
      intro j h
      rw [plus,Nat.add_assoc,Nat.add_comm 1]
      exact contents (j+1) (by simp [h]))
    refine ⟨q+3,?_⟩
    intro n h
    obtain ⟨m,rfl⟩ : ∃ m, n = m+3 := ⟨n-3,by omega⟩
    rw [List.toArray_cons,← Array.append_assoc,Array.append_singleton]
    simp only [args,openA1,«$block_Func::push_args_1$fuel»,«$block_Func::push_args_2$fuel»,
      «$block_Func::push_args_4$fuel»,decide_eq_true yes,head]
    exact ⟨(run (m+2) (by omega)).1,(run m (by omega)).2⟩

def packed (f : Func) (vals : I) := (n32 f.args.size.toUInt64,{ f with args := f.args ++ vals })

def push (f : Func) (block : UInt32) (vals : I) : UInt32 × Func :=
  (n32 f.dests.size.toUInt64, { f with args := f.args ++ vals, dests := f.dests.push ⟨block,n32 f.args.size.toUInt64,n32 vals.size.toUInt64⟩ })

theorem pack_exact (base : Args) (f : Func) (vals : I) (small : vals.size < 2^64) :
    Stable (fun n => openA (args base n) f vals)
      (fun n => «Func::push_args$fuel» n f vals) (packed f vals) := by
  have bound : vals.size.toUInt64.toNat = vals.size := Nat.mod_eq_of_lt small
  obtain ⟨q,run⟩ := args_loop base (n32 f.args.size.toUInt64) vals vals.size.toUInt64
    0 f vals.toList (by simp [bound])
    (by intro j h; simp at h; simp [h])
  rw [Array.toArray_toList] at run
  refine ⟨q+2,?_⟩
  intro n h
  obtain ⟨m,rfl⟩ : ∃ m, n = m+2 := ⟨n-2,by omega⟩
  exact ⟨(run (m+2) (by omega)).1,(run m (by omega)).2⟩

theorem dest_exact (base : Args) (f : Func) (block : UInt32) (vals : I)
    (small : vals.size < 2^64) :
    Stable (fun n => openD (openA (args base n)) f block vals)
      (fun n => «Func::push_dest$fuel» n f block vals) (push f block vals) := by
  obtain ⟨q,run⟩ := pack_exact base f vals small
  refine ⟨q+1,?_⟩
  intro n h
  obtain ⟨m,rfl⟩ : ∃ m, n = m+1 := ⟨n-1,by omega⟩
  constructor
  · simp only [openD,(run (m+1) (by omega)).1]
    rfl
  · simp only [«Func::push_dest$fuel»,(run m (by omega)).2]
    rfl

theorem narrow (j : Nat) (small : j < 2^32) : (n32 j.toUInt64).toNat = j := by
  have wide : j.toUInt64.toNat = j := Nat.mod_eq_of_lt (by omega)
  change (UInt32.ofInt (Int.ofNat j.toUInt64.toNat)).toNat = j
  rw [wide,UInt32.ofInt,UInt32.toNat_ofNat',
    Int.toNat_emod (x := Int.ofNat j) (Int.natCast_nonneg _) (by decide)]
  change j % 2^32 % 2^32 = _
  rw [Nat.mod_mod,Nat.mod_eq_of_lt small]

-- Three sequential metadata reads at any position, including in nested bodies.
def header (w : Words) : UInt64 × UInt64 × UInt64 :=
  let (name,w) := «Words::next» w
  let (tail,w) := «Words::next» w
  let (lane,_) := «Words::next» w
  (name,tail,lane)

def packet (before after : U) (key tail lane : UInt64) : Words :=
  ⟨before ++ #[key,tail,lane] ++ after,before.size.toUInt64⟩

theorem header_exact (before after : U) (key tail lane : UInt64)
    (fits : before.size + 3 < 2^64) :
    header (packet before after key tail lane) = (key,tail,lane) := by
  have h : before.size.toUInt64.toNat = before.size := Nat.mod_eq_of_lt (by omega)
  have h1 : (before.size.toUInt64+1).toNat = before.size+1 := by
    rw [UInt64.toNat_add,h,show (1:UInt64).toNat = 1 from rfl,Nat.mod_eq_of_lt (by omega)]
  have h2 : (before.size.toUInt64+1+1).toNat = before.size+2 := by
    rw [UInt64.toNat_add,h1,show (1:UInt64).toNat = 1 from rfl,Nat.mod_eq_of_lt (by omega)]
  have read (i : Nat) (hi : i < 3) :
      (before ++ #[key,tail,lane] ++ after)[before.size+i]? = #[key,tail,lane][i]? := by
    rw [Array.getElem?_append_left (by simp; omega),Array.getElem?_append_right (by omega)]
    simp
  have zero := read 0 (by decide)
  rw [Nat.add_zero] at zero
  simp only [header,packet,«Words::next»,«$block_Words::next_0»,Id.run,pure,
    «Words::arg»,«$block_Words::arg_0»,h,h1,h2,zero,read 1 (by decide),
    read 2 (by decide)]
  rfl

structure Route where
  before : U
  after : U
  key : UInt64
  lane : UInt64
  names : U
  params : U
  entries : I
  block : UInt32
  callee : UInt64
  result : UInt64
  state : UInt64
  values : I
  f : Func

def Route.word (r : Route) := packet r.before r.after r.key 1 r.lane
def Route.resultId (r : Route) := reads r.values r.result
def Route.stateId (r : Route) := reads r.values r.state
def Route.dest (r : Route) := push r.f r.block #[r.resultId,r.stateId]

structure Fits (r : Route) : Prop where
  packet : r.before.size + 3 < 2^64
  depth : r.names.size + 1 < 2^64
  params : r.params.size = r.names.size
  entries : r.entries.size = r.names.size
  result : r.result.toNat < r.values.size
  state : r.state.toNat < r.values.size
  args : r.f.args.size + 2 < 2^32
  dests : r.f.dests.size + 1 < 2^32

-- The operation has pushed its binding. An outer binding may have the same
-- name and an unrelated signature. The new entry receives both parameters.
theorem bind_state (base : Slots) (r : Route) (good : Fits r) :
    Stable (fun n => openS (slots base n) (r.names.push r.key) (r.params.push 2)
      (header r.word).1 3)
      (fun n => «continuation_slot$fuel» n (r.names.push r.key) (r.params.push 2)
        (header r.word).1 3) r.names.size.toUInt64 ∧
    at32 (r.entries.push r.block) r.names.size.toUInt64 = r.block ∧
    r.names.size.toUInt64 ≠ absent ∧ (header r.word).2 = (1,r.lane) := by
  have head : header r.word = (r.key,1,r.lane) := header_exact _ _ _ _ _ good.packet
  rw [head]
  have d := good.depth
  have coord : r.names.size.toUInt64.toNat = r.names.size := Nat.mod_eq_of_lt (by omega)
  have latest : Latest (r.names.push r.key) r.key r.names.size := by
    refine ⟨by simp, ?_⟩
    intro j lo hi
    rw [Array.size_push] at hi
    omega
  refine ⟨?_,?_,?_,rfl⟩
  · have sel := active_slot base _ (r.params.push 2) _ 3 _ latest (by simpa using d)
    rw [ite_eq_left (by
      refine ⟨by decide,?_⟩
      rw [← good.params,Array.getElem?_push_size]
      rfl)] at sel
    exact sel
  · rw [(access _ #[] _).1,coord,← good.entries,Array.getElem?_push_size]
    rfl
  · intro h
    rw [h] at coord
    change 18446744073709551615 = r.names.size at coord
    omega

structure Seeds where
  s : Slots
  v : Operands
  a : Args

-- Compose the three generated loops at the tail-call site. none is a
-- refusal, distinct in the report from running out of proof fuel.
def forward (r : Route) {m : Type → Type} [Monad m]
    (slot : U → U → UInt64 → UInt64 → m UInt64)
    (values : I → U → I → m (Unit × I))
    (dest : Func → UInt32 → I → m (UInt32 × Func)) : m (Option (UInt32 × Func)) := do
  let (key,tail,_) := header r.word
  let ops := #[r.callee,r.result,r.state]
  let i ← slot (r.names.push r.key) (r.params.push 2) key ops.size.toUInt64
  if i = absent ∨ tail = 0 then return none
  let entry := at32 (r.entries.push r.block) i
  let (_,vals) ← values r.values ops #[]
  return some (← dest r.f entry vals)

def lower (r : Route) (seed : Seeds) (n : Nat) :=
  Id.run (forward r (m := Id) (openS (slots seed.s n)) (openV (operands seed.v n))
    (openD (openA (args seed.a n))))

noncomputable def report (r : Route) (n : Nat) :=
  forward r (m := Option) («continuation_slot$fuel» n) («resume_values$fuel» n)
    («Func::push_dest$fuel» n)

theorem state_transfer (r : Route) (seed : Seeds) (good : Fits r) :
    Stable (lower r seed) (report r) (some r.dest) := by
  obtain ⟨⟨s,slot⟩,entry,present,tail⟩ := bind_state seed.s r good
  obtain ⟨v,vals⟩ := operand_order seed.v r.values r.callee #[] [r.result,r.state] (by change 3 < 2^64; decide)
  obtain ⟨a,dest⟩ := dest_exact seed.a r.f r.block #[r.resultId,r.stateId] (by change 2 < 2^64; decide)
  refine ⟨max s (max v a),?_⟩
  intro n h
  obtain ⟨hs,hs'⟩ := slot n (by omega)
  obtain ⟨hv,hv'⟩ := vals n (by omega)
  obtain ⟨ha,ha'⟩ := dest n (by omega)
  have live : ¬(r.names.size.toUInt64 = absent ∨ (header r.word).2.1 = 0) := by
    rw [tail]
    exact not_or.mpr ⟨present,by simp⟩
  have size : #[r.callee,r.result,r.state].size.toUInt64 = 3 := rfl
  change openV _ r.values #[r.callee,r.result,r.state] #[] =
      ((),#[r.resultId,r.stateId]) at hv
  change «resume_values$fuel» n r.values #[r.callee,r.result,r.state] #[] =
      some ((),#[r.resultId,r.stateId]) at hv'
  constructor
  · simp only [lower,forward,Id.run,bind,pure,size,hs,ite_eq_right live,entry,hv,ha]
    rfl
  · simp only [report,forward,size,hs',Option.bind_eq_bind,Option.bind_some,
      ite_eq_right live,entry,hv',ha']
    rfl

theorem widen (j : UInt32) : (w j).toNat = j.toNat := by
  change (UInt64.ofInt (Int.ofNat j.toNat)).toNat = _
  rw [UInt64.ofInt,UInt64.toNat_ofNat',
    Int.toNat_emod (x := Int.ofNat j.toNat) (Int.natCast_nonneg _) (by decide)]
  change j.toNat % 2^64 % 2^64 = _
  have mx := j.toNat_lt
  rw [Nat.mod_mod,Nat.mod_eq_of_lt (by omega)]

def observe {α : Type} (read : UInt32 → α) (d : UInt32 × Func) : UInt32 × UInt32 × α × α :=
  let dest := «Func::dest» d.2 d.1
  let i := w dest.a0
  (dest.block,dest.an,read (u32_at d.2.args i),read (u32_at d.2.args (i+1)))

theorem observe_exact {α : Type} (read : UInt32 → α) (r : Route) (good : Fits r) :
    observe read r.dest = (r.block,2,read r.resultId,read r.stateId) := by
  have mx := good.args
  have md := good.dests
  have di : (w (n32 r.f.dests.size.toUInt64)).toNat = r.f.dests.size :=
    (widen _).trans (narrow _ (by omega))
  have dst : «Func::dest» r.dest.2 r.dest.1 =
      ⟨r.block,n32 r.f.args.size.toUInt64,2⟩ := by
    simp only [Route.dest,push,«Func::dest»,«$block_Func::dest_0»,di,Array.getElem?_push_size]
    rfl
  have ai : (w (n32 r.f.args.size.toUInt64)).toNat = r.f.args.size :=
    (widen _).trans (narrow _ (by omega))
  have ai1 : (w (n32 r.f.args.size.toUInt64)+1).toNat = r.f.args.size + 1 := by
    rw [UInt64.toNat_add,ai,show (1:UInt64).toNat = 1 from rfl,Nat.mod_eq_of_lt (by omega)]
  simp only [observe,dst]
  simp only [Route.dest,push,u32_at,«$block_u32_at_0»,ai,ai1,
    Array.getElem?_append_right (Nat.le_refl _),
    Array.getElem?_append_right (Nat.le_succ _),Nat.sub_self,show r.f.args.size.succ - r.f.args.size = 1 from by omega]
  rfl

theorem transfer_exact {α : Type} (read : UInt32 → α) (r : Route) (seed : Seeds)
    (good : Fits r) :
    Stable (fun n => (lower r seed n).map (observe read))
      (fun n => (report r n).map (Option.map (observe read)))
      (some (r.block,2,read r.resultId,read r.stateId)) := by
  obtain ⟨q,run⟩ := state_transfer r seed good
  refine ⟨q,?_⟩
  intro n h
  dsimp only
  rw [(run n h).1,(run n h).2,← observe_exact read r good]
  exact ⟨rfl,rfl⟩

theorem mismatched_shadow (base : Slots) (r : Route) (good : Fits r) (arity : UInt64)
    (bad : arity ≠ 2) :
    Stable (fun n => openS (slots base n) (r.names.push r.key) (r.params.push arity) r.key 3)
      (fun n => «continuation_slot$fuel» n (r.names.push r.key) (r.params.push arity) r.key 3)
      absent := by
  have latest : Latest (r.names.push r.key) r.key r.names.size := by
    refine ⟨by simp,?_⟩
    intro j lo hi
    rw [Array.size_push] at hi
    omega
  have sel := active_slot base _ (r.params.push arity) _ 3 _ latest (by simpa using good.depth)
  rw [ite_eq_right (by
    rw [← good.params,Array.getElem?_push_size]
    exact fun h => bad h.2)] at sel
  exact sel

end Resumption.Vesper.Transfer

namespace Vesper.ArenaCorrespondence
open HandlerGrades Resumption.Vesper.Transfer

-- Interpret a continuation block in a typed SSA environment. The two
-- hypotheses below constrain values at source operands only, before
-- lookup, argument packing, destination creation or block reads.
inductive ResumeValue where
  | result (address : Option UInt64)
  | cursor (next : UInt64)

structure ResumeSite (r : ArenaRequest) where
  route : Route
  fits : Fits route
  seed : Seeds
  read : UInt32 → ResumeValue
  answer : read route.resultId = .result
    (if check_arena_bump r (arena_candidate r) then some (arena_candidate r).address else none)
  state : read route.stateId = .cursor
    (if check_arena_bump r (arena_candidate r) then (arena_candidate r).next else r.cursor)

def makeSite (r : ArenaRequest) (route : Route) (fits : Fits route) (seed : Seeds)
    (sep : route.stateId ≠ route.resultId) : ResumeSite r :=
  let b := arena_candidate r
  ⟨route,fits,seed,fun i =>
    if i = route.resultId then .result (if check_arena_bump r b then some b.address else none)
    else .cursor (if check_arena_bump r b then b.next else r.cursor),
    by simp [b],by simp [sep,b]⟩

def returned (start : UInt64) (entry : UInt32) :
    Option (UInt32 × UInt32 × ResumeValue × ResumeValue) → Option Reply
  | some (block,arity,.result addr,.cursor next) =>
    if block = entry ∧ arity = 2 then
      match addr with
      | some address => some (some (address,next,next-start))
      | none => if next = start then some none else none
    else none
  | _ => none

def resumeAt (r : ArenaRequest) (site : ResumeSite r) (n : Nat) :=
  returned r.cursor site.route.block ((lower site.route site.seed n).map (observe site.read))

noncomputable def reportAt (r : ArenaRequest) (site : ResumeSite r) (n : Nat) :=
  (report site.route n).map (fun d =>
    returned r.cursor site.route.block (d.map (observe site.read)))

theorem resume_linked (r : ArenaRequest) (site : ResumeSite r) (caller : Caller) :
    Stable (resumeAt r site) (reportAt r site)
      (callLinked r.cursor r.bytes r.limit r.alignment caller) := by
  rw [linked_dispatch,dispatch_exact]
  obtain ⟨q,run⟩ := state_transfer site.route site.seed site.fits
  refine ⟨q,?_⟩
  intro n h
  simp only [resumeAt,reportAt,(run n h).1,(run n h).2,Option.map_some,
    observe_exact site.read site.route site.fits,site.answer,site.state]
  let b := arena_candidate r
  by_cases ok : check_arena_bump r b = true
  · have eq : b.next - r.cursor = b.work := by
      obtain ⟨_,_,_,address,next,cost,_⟩ := (check_exact r b).mp ok
      rw [← UInt64.toNat_inj,cost,UInt64.toNat_sub_of_le]
      rw [UInt64.le_iff_toNat_le]
      omega
    simp only [b] at ok eq
    simp [ok,returned,eq]
  · simp only [b] at ok
    simp [ok,returned]


abbrev Routing := List UInt64 → (r : ArenaRequest) → ResumeSite r
abbrev Edge := List UInt64 → ArenaRequest → Option (Option Reply)

-- The outer option records fuel exhaustion, then a bad transfer, then
-- ordinary allocator refusal. Each next request may depend on the address.
def routed (s : Scope) (edge : Edge) (history : List UInt64)
    (p : UInt64) : Schedule Program → Option (Option Result)
  | .done body =>
    some (some (viaPrelude (arena s.limit.toNat) body (finish (arena s.limit.toNat)) p.toNat))
  | .alloc a next =>
    match edge history (s.request p a) with
    | none => none
    | some none => some none
    | some (some none) => some (some ⟨(.value s.limit.toNat,p.toNat),0⟩)
    | some (some (some (address,state,work))) =>
      (routed s edge (address :: history) state (next address.toNat)).map
        (Option.map (charge work.toNat))

def loweredAt (sites : Routing) (k : Nat) : Edge :=
  fun history r => some (resumeAt r (sites history r) k)

noncomputable def reportedAt (sites : Routing) (k : Nat) : Edge :=
  fun history r => reportAt r (sites history r) k

theorem routed_linked (s : Scope) (sites : Routing) (callers : List UInt64 → Caller)
    (history : List UInt64) (p : UInt64) (jobs : Schedule Program) :
    ∃ bound, ∀ k ≥ bound,
      routed s (loweredAt sites k) history p jobs = some (linkedRun s callers history p jobs) ∧
      routed s (reportedAt sites k) history p jobs = some (linkedRun s callers history p jobs) := by
  induction jobs generalizing history p with
  | done body => exact ⟨0,fun _ _ => ⟨rfl,rfl⟩⟩
  | alloc a next ih =>
    let r := s.request p a
    obtain ⟨q,run⟩ := resume_linked r (sites history r) (callers history)
    have step (k : Nat) (h : k ≥ q) :
        loweredAt sites k history (s.request p a) =
          some (callLinked p a.bytes s.limit a.alignment (callers history)) ∧
        reportedAt sites k history (s.request p a) =
          some (callLinked p a.bytes s.limit a.alignment (callers history)) :=
      ⟨congrArg some (run k h).1,(run k h).2⟩
    cases reply : callLinked p a.bytes s.limit a.alignment (callers history) with
    | none =>
      refine ⟨q,?_⟩
      intro k h
      rw [routed,routed,(step k h).1,(step k h).2,linkedRun,reply]
      exact ⟨rfl,rfl⟩
    | some result =>
      cases result with
      | none =>
        refine ⟨q,?_⟩
        intro k h
        rw [routed,routed,(step k h).1,(step k h).2,linkedRun,reply]
        exact ⟨rfl,rfl⟩
      | some result =>
        obtain ⟨address,state,work⟩ := result
        obtain ⟨q',more⟩ := ih address.toNat (address :: history) state
        refine ⟨max q q',?_⟩
        intro k h
        rw [routed,routed,(step k (by omega)).1,(step k (by omega)).2,linkedRun,reply]
        simp only [(more k (by omega)).1,(more k (by omega)).2,Option.map_some]
        exact ⟨trivial,trivial⟩

theorem routed_total (s : Scope) (sites : Routing) (callers : List UInt64 → Caller)
    (history : List UInt64) (p : UInt64) (jobs : Schedule Program) :
    ∃ bs last value bound,
      ((∃ body, Selected s p jobs bs last body ∧
        value = charge (bs.map fun b => b.work.toNat).sum
          (viaPrelude (arena s.limit.toNat) body (finish (arena s.limit.toNat)) last.toNat)) ∨
      (∃ denied, FirstRefusal s p jobs bs last denied ∧
        value = (⟨(.value s.limit.toNat,last.toNat),(bs.map fun b => b.work.toNat).sum⟩ : Result))) ∧
      linkedRun s callers history p jobs = some value ∧
      ∀ k ≥ bound,
        routed s (loweredAt sites k) history p jobs = some (some value) ∧
        routed s (reportedAt sites k) history p jobs = some (some value) := by
  obtain ⟨q,run⟩ := routed_linked s sites callers history p jobs
  obtain ⟨bs,last,out⟩ := linked_total s callers history p jobs
  rcases out with ⟨body,selected,eq⟩ | ⟨denied,refused,eq⟩
  · rw [eq] at run
    exact ⟨bs,last,_,q,.inl ⟨body,selected,rfl⟩,eq,run⟩
  · rw [eq] at run
    exact ⟨bs,last,_,q,.inr ⟨denied,refused,rfl⟩,eq,run⟩

end Vesper.ArenaCorrespondence
