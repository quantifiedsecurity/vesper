namespace Resumption.Vesper.Scalar
open ResumeEquations Transfer Temporaries

abbrev initialBits : Nat := 6
abbrev initialSlots : Nat := 2^initialBits

def blankTable (keys : U) (defs : I) : Ssa :=
  ⟨keys,defs,0,#[],#[],#[],#[],#[],#[],#[],0,#[],#[],#[],#[],#[]⟩

def initialTable := blankTable (Array.replicate initialSlots vacant) (Array.replicate initialSlots invalid)

abbrev TableInit := UInt64 → UInt64 → U → I → Ssa

def tableInitSteps (seed : TableInit) : Nat → TableInit
  | 0 => seed
  | k+1 => openNewSsa1 (tableInitSteps seed k)

theorem fill_row {α : Type} (s : Array α) (x : α) (n : Nat) :
    s ++ Array.replicate (n+1) x = s.push x ++ Array.replicate n x := by
  apply Array.toList_inj.mp
  simp [_root_.List.replicate_succ]

theorem init_rows (seed : TableInit) (n : Nat) (i stop : UInt64) (keys : U) (defs : I)
    (span : i.toNat+n = stop.toNat) (depth fuel : Nat)
    (enough : n+1 ≤ depth) (time : 3*n+2 ≤ fuel) :
    let state := blankTable (keys ++ Array.replicate n vacant) (defs ++ Array.replicate n invalid)
    tableInitSteps seed depth i stop keys defs = state ∧
    «$block_new_ssa_1$fuel» fuel i stop keys defs = some state := by
  induction n generalizing i keys defs depth fuel with
  | zero =>
    obtain _|k := depth
    · omega
    obtain ⟨m,rfl⟩ : ∃ m, fuel = m+2 := ⟨fuel-2,by omega⟩
    have done : ¬i < stop := by rw [UInt64.lt_iff_toNat_lt]; omega
    simp only [tableInitSteps,openNewSsa1,«$block_new_ssa_1$fuel»,
      decide_eq_false done,Bool.false_eq_true,ite_false,Array.replicate_zero,Array.append_empty]
    exact ⟨rfl,rfl⟩
  | succ n ih =>
    obtain _|k := depth
    · omega
    obtain ⟨m,rfl⟩ : ∃ m, fuel = m+3 := ⟨fuel-3,by omega⟩
    have more : i < stop := by rw [UInt64.lt_iff_toNat_lt]; omega
    have inc : (i+1).toNat = i.toNat + 1 := by
      rw [UInt64.toNat_add,UInt64.toNat_one,Nat.mod_eq_of_lt (by have := stop.toNat_lt; omega)]
    simp only [tableInitSteps,openNewSsa1,«$block_new_ssa_1$fuel»,«$block_new_ssa_2$fuel»,
      «$block_new_ssa_4$fuel»,decide_eq_true more,ite_true,fill_row]
    exact ih (i+1) (keys.push vacant) (defs.push invalid) (by omega) k m (by omega) (by omega)

theorem table_initial (seed : TableInit) :
    Stable (fun k => openNewSsa (tableInitSteps seed k))
      (fun k => «new_ssa$fuel» k) initialTable := by
  refine ⟨3*initialSlots+4,?_⟩
  intro k hk
  obtain ⟨m,rfl⟩ : ∃ m, k = m+2 := ⟨k-2,by omega⟩
  have scan := init_rows seed initialSlots 0 initialSlots.toUInt64 #[] #[] rfl
    (m+2) m (by omega) (by omega)
  simp only [Array.empty_append] at scan
  exact scan

theorem ready_empty (s : Ssa) (n : Nat) (keys : s.keys = Array.replicate initialSlots vacant)
    (defs : s.defs = Array.replicate initialSlots invalid) (unused : s.used = 0)
    (width : n < safeUsed) : Reserved s n := by
  have size : s.keys.size = 2^initialBits := by rw [keys,Array.size_replicate]
  have hits : s.keys.count vacant = initialSlots := by
    rw [keys]
    simp
  have table : ProbeTable s :=
    ⟨by rw [defs,keys,Array.size_replicate,Array.size_replicate],
      ⟨initialBits,by decide,size⟩,empty_slot s (by rw [hits]; decide)⟩
  have indexed : Indexed s := by
    intro p valid live
    have room : p.toNat < initialSlots := by rw [size] at valid; exact valid
    have read : slotKey s p = vacant := by
      rw [slotKey,keys,Array.getElem?_eq_getElem (by rw [Array.size_replicate]; exact room),
        Array.getElem_replicate]
      rfl
    contradiction
  have ready : ReadyTable s := ⟨table,indexed,fun _ => ⟨initialBits,by decide,size⟩⟩
  exact ⟨ready,⟨initialBits,by decide,size⟩,by rw [size]; decide,
    by rw [unused,UInt64.toNat_zero,Nat.zero_add]; exact width,by rw [hits]; decide,
    by rw [size,hits,unused]; decide⟩

theorem initialized_table (seed : TableInit) (n : Nat) (width : n < safeUsed) :
    Reserved initialTable n ∧ Stable (fun k => openNewSsa (tableInitSteps seed k))
      (fun k => «new_ssa$fuel» k) initialTable :=
  ⟨ready_empty _ _ rfl rfl rfl width,table_initial seed⟩

abbrev AbiRows := Array AbiParam
abbrev AbiLoop := UInt64 → UInt64 → AbiRows → AbiRows → SigData → Func

def initialFunction (sig : SigData) (own : AbiRows) : Func :=
  { work := work_vectors, name_ns := invalid, name_index := 0, cold_index := 0
    sig := ⟨sig.cc,0,sig.pn,sig.pn,sig.rn⟩, abi := own
    vals := #[], blocks := #[], insts := #[], params := #[], args := #[], results := #[]
    dests := #[], sigs := #[], names := #[], ext_funcs := #[], globals := #[], slots := #[]
    tables := #[], constants := #[], immediates := #[], bytes := #[], lfirst := invalid, llast := invalid
    packet := #[] }

def abiRow (abi : AbiRows) (offset : UInt32) (i : Nat) :=
  abi[offset.toNat+i]?.getD ⟨0,0⟩

def abiSlice (abi : AbiRows) (offset : UInt32) : Nat → Nat → AbiRows → AbiRows
  | 0,_,rows => rows
  | n+1,i,rows => abiSlice abi offset n (i+1) (rows.push (abiRow abi offset i))

theorem abi_read (abi : AbiRows) (offset : UInt32) (i : UInt64) (small : i.toNat < 2^32) :
    «Option::unwrap_or» abi[(w offset+i).toNat]? (AbiParam.mk 0 0) = abiRow abi offset i.toNat := by
  have width := offset.toNat_lt
  rw [UInt64.toNat_add,widen,Nat.mod_eq_of_lt (by omega),abiRow]
  cases abi[offset.toNat+i.toNat]? <;> rfl

theorem abi_length (abi : AbiRows) (offset : UInt32) (n i : Nat) (rows : AbiRows) :
    (abiSlice abi offset n i rows).size = rows.size+n := by
  induction n generalizing i rows with
  | zero => rfl
  | succ n ih => rw [abiSlice,ih,Array.size_push]; omega

theorem abi_preserves (abi : AbiRows) (offset : UInt32) (n i : Nat) (rows : AbiRows)
    (j : Nat) (before : j < rows.size) :
    (abiSlice abi offset n i rows)[j]? = rows[j]? := by
  induction n generalizing i rows with
  | zero => rfl
  | succ n ih =>
    rw [abiSlice,ih _ _ (by rw [Array.size_push]; omega)]
    simp only [Array.getElem?_push,Nat.ne_of_lt before,ite_false]

theorem abi_item (abi : AbiRows) (offset : UInt32) (n i : Nat) (rows : AbiRows)
    (j : Nat) (inside : j < n) :
    (abiSlice abi offset n i rows)[rows.size+j]? = some (abiRow abi offset (i+j)) := by
  induction n generalizing i rows j with
  | zero => omega
  | succ n ih =>
    rw [abiSlice]
    cases j with
    | zero =>
      rw [abi_preserves _ _ _ _ _ _ (by rw [Array.size_push]; omega),Nat.add_zero,Array.getElem?_push_size,Nat.add_zero]
    | succ j =>
      have found := ih (i+1) (rows.push (abiRow abi offset i)) j (by omega)
      rw [Array.size_push,show rows.size+1+j = rows.size+(j+1) by omega,
        show i+1+j = i+(j+1) by omega] at found
      exact found

def copiedAbi (sig : SigData) (abi : AbiRows) :=
  let params := abiSlice abi sig.p0 sig.pn.toNat 0 #[]
  abiSlice abi sig.r0 sig.rn.toNat 0 params

theorem owned_signature (sig : SigData) (abi : AbiRows) :
    let own := copiedAbi sig abi
    own.size = sig.pn.toNat + sig.rn.toNat ∧
    (∀ i, i < sig.pn.toNat → own[i]? = some (abiRow abi sig.p0 i)) ∧
    (∀ i, i < sig.rn.toNat → own[sig.pn.toNat+i]? = some (abiRow abi sig.r0 i)) := by
  let params := abiSlice abi sig.p0 sig.pn.toNat 0 #[]
  have len : params.size = sig.pn.toNat := by
    simp only [params,abi_length,Array.size_empty,Nat.zero_add]
  unfold copiedAbi
  refine ⟨by rw [abi_length,len],?_,?_⟩
  · intro i bound
    rw [abi_preserves _ _ _ _ _ _ (by rw [len]; exact bound)]
    simpa only [Array.size_empty,Nat.zero_add] using abi_item abi sig.p0 sig.pn.toNat 0 #[] i bound
  · intro i bound
    simpa only [len,Nat.zero_add] using abi_item abi sig.r0 sig.rn.toNat 0 params i bound

def resultSteps (seed : AbiLoop) : Nat → AbiLoop
  | 0 => seed
  | k+1 => openNewFunc5 (resultSteps seed k)

def paramSteps (seed returns : AbiLoop) : Nat → AbiLoop
  | 0 => seed
  | k+1 => openNewFunc1 (paramSteps seed returns k) returns

def functionAt (p r : AbiLoop) (n : Nat) :=
  openNewFunc (paramSteps p (resultSteps r n) n)

theorem result_rows (seed : AbiLoop) (n : Nat) (i stop : UInt64) (own abi : AbiRows) (sig : SigData)
    (span : i.toNat+n = stop.toNat) (small : stop.toNat < 2^32) (depth fuel : Nat)
    (enough : n+1 ≤ depth) (time : 3*n+2 ≤ fuel) :
    let f := initialFunction sig (abiSlice abi sig.r0 n i.toNat own)
    resultSteps seed depth i stop own abi sig = f ∧
    «$block_new_func_5$fuel» fuel i stop own abi sig = some f := by
  induction n generalizing i own depth fuel with
  | zero =>
    obtain _|k := depth
    · omega
    obtain ⟨m,rfl⟩ : ∃ m, fuel = m+2 := ⟨fuel-2,by omega⟩
    have done : ¬i < stop := by rw [UInt64.lt_iff_toNat_lt]; omega
    simp only [resultSteps,openNewFunc5,«$block_new_func_5$fuel»,
      decide_eq_false done,Bool.false_eq_true,ite_false]
    exact ⟨rfl,rfl⟩
  | succ n ih =>
    obtain _|k := depth
    · omega
    obtain ⟨m,rfl⟩ : ∃ m, fuel = m+3 := ⟨fuel-3,by omega⟩
    have more : i < stop := by rw [UInt64.lt_iff_toNat_lt]; omega
    have inc : (i+1).toNat = i.toNat + 1 := by
      rw [UInt64.toNat_add,UInt64.toNat_one,Nat.mod_eq_of_lt (by omega)]
    simp only [resultSteps,openNewFunc5,«$block_new_func_5$fuel»,«$block_new_func_6$fuel»,
      «$block_new_func_8$fuel»,decide_eq_true more,ite_true,abiSlice,
      abi_read abi sig.r0 i (by omega)]
    rw [← inc]
    exact ih (i+1) (own.push (abiRow abi sig.r0 i.toNat)) (by omega) k m (by omega) (by omega)

theorem param_rows (p r : AbiLoop) (n : Nat) (i stop : UInt64) (own abi : AbiRows) (sig : SigData)
    (span : i.toNat+n = stop.toNat) (small : stop.toNat < 2^32) (depth tail fuel : Nat)
    (enough : n+1 ≤ depth) (rest : sig.rn.toNat+1 ≤ tail)
    (time : 3*(n+sig.rn.toNat)+4 ≤ fuel) :
    let f := initialFunction sig (abiSlice abi sig.r0 sig.rn.toNat 0 (abiSlice abi sig.p0 n i.toNat own))
    paramSteps p (resultSteps r tail) depth i stop own abi sig = f ∧
    «$block_new_func_1$fuel» fuel i stop own abi sig = some f := by
  induction n generalizing i own depth fuel with
  | zero =>
    obtain _|k := depth
    · omega
    obtain ⟨m,rfl⟩ : ∃ m, fuel = m+2 := ⟨fuel-2,by omega⟩
    have done : ¬i < stop := by rw [UInt64.lt_iff_toNat_lt]; omega
    simp only [paramSteps,openNewFunc1,«$block_new_func_1$fuel»,«$block_new_func_3$fuel»,
      decide_eq_false done,Bool.false_eq_true,ite_false]
    exact result_rows r sig.rn.toNat 0 (w sig.rn) own abi sig
      (by rw [UInt64.toNat_zero,Nat.zero_add,widen]) (by rw [widen]; exact sig.rn.toNat_lt)
      tail m rest (by omega)
  | succ n ih =>
    obtain _|k := depth
    · omega
    obtain ⟨m,rfl⟩ : ∃ m, fuel = m+3 := ⟨fuel-3,by omega⟩
    have more : i < stop := by rw [UInt64.lt_iff_toNat_lt]; omega
    have inc : (i+1).toNat = i.toNat + 1 := by
      rw [UInt64.toNat_add,UInt64.toNat_one,Nat.mod_eq_of_lt (by omega)]
    simp only [paramSteps,openNewFunc1,«$block_new_func_1$fuel»,«$block_new_func_2$fuel»,
      «$block_new_func_4$fuel»,decide_eq_true more,ite_true,abiSlice,
      abi_read abi sig.p0 i (by omega)]
    rw [← inc]
    exact ih (i+1) (own.push (abiRow abi sig.p0 i.toNat)) (by omega) k m (by omega) (by omega)

theorem function_initial (p r : AbiLoop) (sig : SigData) (abi : AbiRows) :
    Stable (fun k => functionAt p r k sig abi) (fun k => «new_func$fuel» k sig abi)
      (initialFunction sig (copiedAbi sig abi)) := by
  refine ⟨3*(sig.pn.toNat+sig.rn.toNat)+6,?_⟩
  intro k hk
  obtain ⟨m,rfl⟩ : ∃ m, k = m+2 := ⟨k-2,by omega⟩
  exact param_rows p r sig.pn.toNat 0 (w sig.pn) #[] abi sig
    (by rw [UInt64.toNat_zero,Nat.zero_add,widen]) (by rw [widen]; exact sig.pn.toNat_lt)
    (m+2) (m+2) m (by omega) (by omega) (by omega)

structure ConstructorSeeds where
  params : AbiLoop
  returns : AbiLoop
  slots : TableInit
  blocks : Declare

def builderAt (s : ConstructorSeeds) (n : Nat) :=
  openNewBuilder (functionAt s.params s.returns n) (openNewSsa (tableInitSteps s.slots n))

def initialBuilder (sig : SigData) (abi : AbiRows) : Builder :=
  ⟨initialFunction sig (copiedAbi sig abi),initialTable,#[],#[],invalid,invalid,invalid,#[],false⟩

theorem builder_initial (s : ConstructorSeeds) (sig : SigData) (abi : AbiRows) :
    Stable (fun k => builderAt s k sig abi) (fun k => «new_builder$fuel» k sig abi)
      (initialBuilder sig abi) := by
  obtain ⟨q,make⟩ := function_initial s.params s.returns sig abi
  obtain ⟨r,slots⟩ := table_initial s.slots
  refine ⟨q+r+2,?_⟩
  intro k hk
  obtain ⟨m,rfl⟩ : ∃ m, k = m+2 := ⟨k-2,by omega⟩
  simp only [builderAt,openNewBuilder,«new_builder$fuel»,«$block_new_builder_0$fuel»,
    (make (m+2) (by omega)).1,(slots (m+2) (by omega)).1,(make m (by omega)).2,
    (slots m (by omega)).2,Option.bind_eq_bind,Option.bind_some]
  exact ⟨rfl,rfl⟩

def blankBuilder (sig : SigData) (abi : AbiRows) (helpers : Array Func) : SessionBuilder :=
  ⟨initialBuilder sig abi,helpers⟩

def firstBlock (b : SessionBuilder) : Block × SessionBuilder :=
  (⟨blockId b.raw.f⟩,{b with raw := created b.raw})

def enterBlock (b : SessionBuilder) : SessionBuilder :=
  {b with raw := {created b.raw with position := blockId b.raw.f}}

def makeFirst (base : Declare) :=
  opena (openZ (openT (openT1 (openT1 base))))

theorem initial_block (base : Declare) (sig : SigData) (abi : AbiRows) (helpers : Array Func) :
    let b := blankBuilder sig abi helpers
    let made := firstBlock b
    makeFirst base b = made ∧ (∀ n, «create_block$fuel» (n+blockDepth+1) b = some made) ∧
      (switch_to_block made.2 made.1).2 = enterBlock b := by
  intro b made
  have ready : Ready b.raw := ⟨rfl,rfl⟩
  have create := create_empty b.raw ready rfl rfl base
  refine ⟨?_,?_,?_⟩
  · simp only [makeFirst,opena,(create 0).1]
    rfl
  · intro n
    simp only [«create_block$fuel»,(create n).2,Option.bind_eq_bind,Option.bind_some]
    rfl
  · have active : Ready made.2.raw := ⟨rfl,rfl⟩
    have width : made.2.raw.f.blocks.size < 2^64 := by change 1 < 2^64; decide
    have valid : InRange made.1.id made.2.raw.f.blocks.size := by
      change InRange 0 1
      exact ⟨by decide,by decide⟩
    simp only [switch_to_block,«$block_switch_to_block_0»,«Builder::switch_to_block»,
      «$block_Builder::switch_to_block_0»,«$block_Builder::switch_to_block_2»,
      «$block_Builder::switch_to_block_3»,no_error _ active,accepted_block _ _ width valid,
      Bool.not_true,Bool.false_eq_true,ite_false]
    rfl

theorem first_capacity (sig : SigData) (abi : AbiRows) (helpers : Array Func) (n : Nat)
    (width : 2 * (initializerBudget * n + followingRows) < 2^32) :
    RegisterRoom (enterBlock (blankBuilder sig abi helpers)) n := by
  let b := enterBlock (blankBuilder sig abi helpers)
  have ready : Ready b.raw := ⟨rfl,rfl⟩
  have writable : Writable b.raw := ⟨by change (0:UInt32) ≠ invalid; decide,rfl,
    by change 0 < 2^64; decide⟩
  unfold initializerBudget followingRows at width
  have room : 3*n+2 ≤ invalid.toNat := by
    change 3*n+2 ≤ 4294967295
    omega
  have names : n+1 < invalid.toNat := by
    change n+1 < 4294967295
    omega
  exact ⟨⟨ready,writable,by change 0 < 1; decide,
    by change 0+(3*n+2) ≤ _; omega,by change 0+(3*n+2) ≤ _; omega,
    by change 0+2*(3*n+2) < _; omega,by change 0+(3*n+2) ≤ _; omega⟩,
    by change 0+n+1 < _; omega,ready_empty _ _ rfl rfl rfl (by unfold safeUsed; omega),
    rfl,by change 0 < 2^64; decide⟩

-- Sequence the emitted calls at their common approximant depth. The
-- caller supplies helpers and a body with empty register caches.
def constructAt (s : ConstructorSeeds) (base : InitLoop) (ops : Seeds)
    (sig : SigData) (abi : AbiRows) (helpers : Array Func) (body : Body) (w : Words) (k : Nat) :=
  let raw := builderAt s k sig abi
  let first := makeFirst s.blocks ⟨raw,helpers⟩
  let active := (switch_to_block first.2 first.1).2
  declareAt base ops k body active w

noncomputable def constructFuel (sig : SigData) (abi : AbiRows) (helpers : Array Func)
    (body : Body) (w : Words) (k : Nat) : Option ((UInt64 × UInt64) × Body × SessionBuilder × Words) := do
  let raw ← «new_builder$fuel» k sig abi
  let first ← «create_block$fuel» k ⟨raw,helpers⟩
  let active := (switch_to_block first.2 first.1).2
  «Body::declare_registers$fuel» k body active w

theorem first_registers (s : ConstructorSeeds) (base : InitLoop) (ops : Seeds)
    (sig : SigData) (abi : AbiRows) (helpers : Array Func) (body : Body)
    (before lanes after : U) (start : EmptyRegisters body)
    (fits : before.size+1+lanes.size < 2^64)
    (width : 2 * (initializerBudget * lanes.size + followingRows) < 2^32) :
    let w := registerPacket before lanes after
    let b := enterBlock (blankBuilder sig abi helpers)
    ∃ final last, InitializedRegisters body b lanes final last ∧
      Stable (constructAt s base ops sig abi helpers body w) (constructFuel sig abi helpers body w)
        ((lanes.size.toUInt64,(before.size+1).toUInt64),final,last,⟨w.args,(before.size+1+lanes.size).toUInt64⟩) := by
  intro w b
  obtain ⟨q,build⟩ := builder_initial s sig abi
  obtain ⟨make,report,switch⟩ := initial_block s.blocks sig abi helpers
  obtain ⟨final,last,initialized,r,setup⟩ := register_stream base ops b body before lanes after start fits
    (first_capacity sig abi helpers lanes.size width)
  refine ⟨final,last,initialized,q+r+blockDepth+1,?_⟩
  intro k hk
  obtain ⟨m,rfl⟩ : ∃ m, k = m+blockDepth+1 := ⟨k-blockDepth-1,by omega⟩
  obtain ⟨opened,raw⟩ := build (m+blockDepth+1) (by omega)
  obtain ⟨declared,filled⟩ := setup (m+blockDepth+1) (by omega)
  dsimp only at opened raw
  have wrap : (SessionBuilder.mk (initialBuilder sig abi) helpers) = blankBuilder sig abi helpers := rfl
  constructor
  · simp only [constructAt,opened,wrap,make,switch]
    exact declared
  · simp only [constructFuel,raw,wrap,report m,switch,Option.bind_eq_bind,Option.bind_some]
    exact filled

end Resumption.Vesper.Scalar
