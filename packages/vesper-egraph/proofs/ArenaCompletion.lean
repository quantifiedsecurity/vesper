namespace Resumption.Vesper.Session
open Transfer ResumeEquations

-- One instruction, value, operand and result per conversion, followed
-- by the store, status constant and return. The context survives all steps.
structure Capacity (b : Builder) (ctx : UInt32) (n : Nat) : Prop where
  ready : Ready b
  writable : Writable b
  inside : b.position.toNat < b.f.blocks.size
  context : InRange ctx b.f.vals.size
  insts : b.f.insts.size + n + exitSlots ≤ invalid.toNat
  args : b.f.args.size + n + exitSlots < 2^32
  vals : b.f.vals.size + n + 1 < invalid.toNat
  results : b.f.results.size + n + 1 < 2^32

def conversions (kind : UInt64) : Nat :=
  if kind == wide then 1 else if kind == narrow then 2 else 0

def packedResult (b : SessionBuilder) (kind : UInt64) (v : Value) : Binding :=
  if kind == wide then bindValue b (convertAnswer b.raw bitcastOp ty_i64.code v.id)
  else if kind == narrow then
    let bits := convertAnswer b.raw bitcastOp ty_i32.code v.id
    bindValue b (convertAnswer bits.2 unsignedOp ty_i64.code bits.1)
  else (v,b)

theorem Capacity.space {b : Builder} {ctx n} (cap : Capacity b ctx n) : Space b := by
  obtain ⟨r,w,p,_,i,a,v,z⟩ := cap
  unfold exitSlots at i a
  refine ⟨⟨r,w,p,?_,?_,?_,?_⟩,?_,?_,?_⟩
  all_goals first | omega | unfold exitSlots; omega

theorem converted (s : ArithmeticSeeds) (b : Builder) (x ctx op ty : UInt32) (n : Nat)
    (ok : Capacity b ctx (n+1)) (input : InRange x b.f.vals.size)
    (opcode : op ≠ 0 ∧ ¬op > lastConvert) :
    let out := convertAnswer b op ty x
    Stable (fun k => conversionAt s k b op ty x)
      (fun k => «Builder::convert$fuel» k b op ty x) out ∧
    Generated b (row convertCat op ty) #[x] ty out ∧
    Capacity out.2 ctx n := by
  have enough := ok.space
  have a := ok.args
  unfold exitSlots at a
  have room : Room b 1 := { enough.toRoom with args := by omega }
  obtain ⟨run,h⟩ := conversion_exact s b op ty x room opcode input
  refine ⟨run,h,h.preserves.ready,h.preserves.writable,?_,?_,?_,?_,?_,?_⟩
  · rw [h.preserves.position,h.preserves.blocks]; exact ok.inside
  · rw [h.values,Array.size_push]
    exact ⟨ok.context.1,Nat.lt_succ_of_lt ok.context.2⟩
  · rw [h.count]; have := ok.insts; omega
  · rw [h.args,Array.size_append]; have := ok.args
    change b.f.args.size + 1 + n + exitSlots < _
    omega
  · rw [h.values,Array.size_push]; have := ok.vals; omega
  · rw [h.results,Array.size_push]; have := ok.results; omega


theorem pack_result (seed : ArithmeticSeeds) (b : SessionBuilder) (ctx : Value)
    (kind : UInt64) (v : Value) (ok : Capacity b.raw ctx.id (conversions kind))
    (valid : InRange v.id b.raw.f.vals.size) :
    let word := packedResult b kind v
    Space word.2.raw ∧ InRange word.1.id word.2.raw.f.vals.size ∧
    InRange ctx.id word.2.raw.f.vals.size ∧
    ∃ bound, ∀ k ≥ bound, Packed k b kind v word := by
  have cast : bitcastOp ≠ 0 ∧ ¬bitcastOp > lastConvert := by decide
  have extend : unsignedOp ≠ 0 ∧ ¬unsignedOp > lastConvert := by decide
  unfold conversions at ok
  unfold packedResult
  split
  next w =>
    rw [ite_eq_left w] at ok
    obtain ⟨⟨a,run⟩,read,cap⟩ := converted seed b.raw v.id ctx.id bitcastOp ty_i64.code 0 ok valid cast
    refine ⟨cap.space,read.valid,cap.context,a+wrapperDepth,?_⟩
    intro k h
    obtain ⟨m,rfl⟩ : ∃ m, k = m+wrapperDepth := ⟨k-wrapperDepth,by omega⟩
    rw [fuel_shapes,ite_eq_left w]
    exact ⟨_,(run m (by omega)).2,rfl⟩
  next w =>
    rw [ite_eq_right w] at ok
    split
    next n =>
      rw [ite_eq_left n] at ok
      obtain ⟨⟨a,run⟩,read,cap⟩ := converted seed b.raw v.id ctx.id bitcastOp ty_i32.code 1 ok valid cast
      obtain ⟨⟨d,more⟩,last,final⟩ := converted seed _ _ ctx.id unsignedOp ty_i64.code 0 cap read.valid extend
      refine ⟨final.space,last.valid,final.context,max a d + wrapperDepth,?_⟩
      intro k h
      obtain ⟨m,rfl⟩ : ∃ m, k = m+wrapperDepth := ⟨k-wrapperDepth,by omega⟩
      rw [fuel_shapes,ite_eq_right w,ite_eq_left n]
      exact ⟨_,_,(run m (by omega)).2,(more m (by omega)).2,rfl⟩
    next n =>
      exact ⟨ok.space,valid,ok.context,0,fun _ _ => by rw [Packed,ite_eq_right w,ite_eq_right n]⟩

def finishedBody (b : SessionBuilder) (ctx : Value) (off : Int32) (code : Int64) (kind : UInt64)
    (v : Value) : SessionBuilder :=
  let word := packedResult b kind v
  { word.2 with raw := (pipeline word.2.raw word.1.id ctx.id off code).2 }

theorem all_results (seed : ArithmeticSeeds) (b : SessionBuilder) (ctx : Value) (off : Int32)
    (code : Int64) (kind : UInt64) (v : Value) (dead : Bool)
    (ok : Capacity b.raw ctx.id (conversions kind)) (valid : InRange v.id b.raw.f.vals.size) :
    ∃ bound, ∀ k ≥ bound, ∀ out, Finished k (finishedBody b ctx off code kind v) dead out →
      «emit_session_exit$fuel» (k+1) b ctx off code kind v dead = some out := by
  obtain ⟨room,x,c,a,pack⟩ := pack_result seed b ctx kind v ok valid
  obtain ⟨d,run⟩ := emitted_exit b ctx off code kind v dead _ room x c seed
  exact ⟨max a d,fun k h => run k (by omega) (pack k (by omega))⟩


structure Aligned (b : Builder) : Prop where
  fits : b.f.blocks.size < invalid.toNat
  sync : b.ssa.preds.size = b.f.blocks.size

theorem Aligned.extend {b u : Builder} (ok : Aligned b) (h : Extends b u) : Aligned u := by
  constructor
  · rw [h.blocks]; exact ok.fits
  · rw [h.ssa,h.blocks]; exact ok.sync

theorem packing_aligned (seed : ArithmeticSeeds) (b : SessionBuilder) (ctx : Value) (kind : UInt64)
    (v : Value) (ok : Capacity b.raw ctx.id (conversions kind)) (valid : InRange v.id b.raw.f.vals.size)
    (aligned : Aligned b.raw) : Aligned (packedResult b kind v).2.raw := by
  unfold conversions at ok
  unfold packedResult
  split
  next w =>
    rw [ite_eq_left w] at ok
    have h := converted seed b.raw v.id ctx.id bitcastOp ty_i64.code 0 ok valid (by decide)
    exact aligned.extend h.2.1.preserves
  next w =>
    rw [ite_eq_right w] at ok
    split
    next n =>
      rw [ite_eq_left n] at ok
      obtain ⟨_,read,cap⟩ := converted seed b.raw v.id ctx.id bitcastOp ty_i32.code 1 ok valid (by decide)
      have h := converted seed _ _ ctx.id unsignedOp ty_i64.code 0 cap read.valid (by decide)
      exact (aligned.extend read.preserves).extend h.2.1.preserves
    next => exact aligned

theorem committed (b : Builder) (d : InstData) (vals : I) (room : Room b vals.size)
    (ok : Aligned b) : Ready (commit b d vals).2 ∧ Aligned (commit b d vals).2 := by
  have w : Writable (withArgs b vals) := ⟨room.writable.position,room.writable.openBlock,room.writable.fits⟩
  obtain ⟨r,_,s,_⟩ := ensure_ready _ w room.ready
  let next := ensure (withArgs b vals)
  let out := Transfer.place next (operandRow b d vals)
  have ready : Ready out := r
  have pass : Ready (commit b d vals).2 ∧ (commit b d vals).2.ssa = b.ssa := by
    unfold commit installed
    dsimp only
    split
    · have good := mark_ready out next.position filledStatus (next.position.toNat+1-out.status.size) ready
      exact ⟨⟨good.1,good.2⟩,(mark_fields _ _ _ _).2.1.trans s⟩
    · exact ⟨⟨ready.1,ready.2⟩,s⟩
  have h := record b d vals room
  refine ⟨pass.1,?_,?_⟩
  · rw [h.blocks]; exact ok.fits
  · rw [pass.2,h.blocks]; exact ok.sync

theorem body_aligned (seed : ArithmeticSeeds) (b : SessionBuilder) (ctx : Value) (off : Int32)
    (code : Int64) (kind : UInt64) (v : Value) (ok : Capacity b.raw ctx.id (conversions kind))
    (valid : InRange v.id b.raw.f.vals.size) (aligned : Aligned b.raw) :
    let out := (finishedBody b ctx off code kind v).raw
    Ready out ∧ Aligned out := by
  have start := packing_aligned seed b ctx kind v ok valid aligned
  have room := (pack_result seed b ctx kind v ok valid).1
  let word := packedResult b kind v
  obtain ⟨a,m,z⟩ := capacity word.2.raw word.1.id ctx.id off code room
  have saved := (committed _ (storeRow off) _ a start).2
  have gen := typed_one _ (statusRow code) ty_i64.code #[] m
  exact committed _ (row returnCat 0 0) _ z (saved.extend gen.preserves)


def afterBlock (b : SessionBuilder) : Placement :=
  let id := blockId b.raw.f
  (⟨id⟩,{ b with raw := { created b.raw with position := id } })

theorem switched (b : SessionBuilder) (ready : Ready b.raw) (ok : Aligned b.raw) :
    let id := blockId b.raw.f
    (switch_to_block { b with raw := created b.raw } ⟨id⟩).2 = (afterBlock b).2 := by
  have fit := ok.fits
  have width := invalid.toNat_lt
  have index : (blockId b.raw.f).toNat = b.raw.f.blocks.size := Transfer.narrow _ (by omega)
  have len : (created b.raw).f.blocks.size = b.raw.f.blocks.size + 1 := Array.size_push _
  have good : InRange (blockId b.raw.f) (created b.raw).f.blocks.size := by
    refine ⟨fun h => ?_,?_⟩
    · rw [h] at index; omega
    · omega
  have accepted := accepted_block _ _ (by omega) good
  have valid : Ready (created b.raw) := ready
  simp only [switch_to_block,«$block_switch_to_block_0»,«Builder::switch_to_block»,
    «$block_Builder::switch_to_block_0»,«$block_Builder::switch_to_block_2»,
    «$block_Builder::switch_to_block_3»,no_error _ valid,accepted,Bool.not_true,
    Bool.false_eq_true,ite_false]
  rfl

-- One API call followed by the builder and its two declaration steps.
abbrev newBlockDepth : Nat := blockDepth + 1

theorem finish_block (b : SessionBuilder) (ready : Ready b.raw) (ok : Aligned b.raw)
    (base : Declare) (k : Nat) :
    Finished (k+newBlockDepth) b true (afterBlock b) := by
  have id : (blockId b.raw.f).toNat = b.raw.f.blocks.size :=
    Transfer.narrow _ (Nat.lt_trans ok.fits invalid.toNat_lt)
  have made := (create_empty b.raw ready id ok.sync base k).2
  unfold Finished
  refine ⟨(⟨blockId b.raw.f⟩,{ b with raw := created b.raw }),?_,?_⟩
  · rw [show k+newBlockDepth = k+blockDepth+1 from rfl,block_path,made]
    rfl
  · exact Prod.ext rfl (switched b ready ok).symm

def completion (b : SessionBuilder) (dead : Bool) : Placement :=
  if dead then afterBlock b else (block_of_word 0,b)

theorem session_exit (seed : ArithmeticSeeds) (base : Declare) (b : SessionBuilder) (ctx : Value)
    (off : Int32) (code : Int64) (kind : UInt64) (v : Value) (dead : Bool)
    (ok : Capacity b.raw ctx.id (conversions kind)) (valid : InRange v.id b.raw.f.vals.size)
    (fresh : dead = true → Aligned b.raw) :
    ∃ bound, ∀ k ≥ bound, «emit_session_exit$fuel» (k+1) b ctx off code kind v dead =
      some (completion (finishedBody b ctx off code kind v) dead) := by
  obtain ⟨a,run⟩ := all_results seed b ctx off code kind v dead ok valid
  refine ⟨a + newBlockDepth,?_⟩
  intro k h
  apply run k (by omega)
  cases dead
  · rfl
  · obtain ⟨ready,sync⟩ := body_aligned seed b ctx off code kind v ok valid (fresh rfl)
    obtain ⟨m,rfl⟩ : ∃ m, k = m+newBlockDepth := ⟨k-newBlockDepth,by omega⟩
    exact finish_block _ ready sync base m


def nativeAt (seed : ArithmeticSeeds) (base : Declare) (k : Nat) : Native :=
  ⟨insertAt seed k,oneAt seed k,conversionAt seed k,openZ (openT (openT1 (openT1 base)))⟩

theorem native_pack (seed : ArithmeticSeeds) (base : Declare) (b : SessionBuilder) (ctx : Value)
    (kind : UInt64) (v : Value) (ok : Capacity b.raw ctx.id (conversions kind))
    (valid : InRange v.id b.raw.f.vals.size) :
    ∃ bound, ∀ k ≥ bound, (nativeAt seed base k).word b kind v = packedResult b kind v := by
  unfold conversions at ok
  simp only [Native.word,nativeAt,packedResult]
  split
  next w =>
    rw [ite_eq_left w] at ok
    obtain ⟨⟨a,run⟩,_⟩ := converted seed b.raw v.id ctx.id bitcastOp ty_i64.code 0 ok valid (by decide)
    exact ⟨a,fun k h => congrArg (bindValue b) (run k h).1⟩
  next w =>
    rw [ite_eq_right w] at ok
    split
    next n =>
      rw [ite_eq_left n] at ok
      obtain ⟨⟨a,run⟩,read,cap⟩ := converted seed b.raw v.id ctx.id bitcastOp ty_i32.code 1 ok valid (by decide)
      obtain ⟨⟨d,more⟩,_⟩ := converted seed _ _ ctx.id unsignedOp ty_i64.code 0 cap read.valid (by decide)
      refine ⟨max a d,?_⟩
      intro k h
      have step := (run k (by omega)).1
      dsimp only at step
      rw [step]
      exact congrArg (bindValue b) (more k (by omega)).1
    next => exact ⟨0,fun _ _ => rfl⟩

def runExit (seed : ArithmeticSeeds) (base : Declare) (k : Nat) :=
  let c := (nativeAt seed base k).calls
  opene c.cast c.store c.lit c.ret c.fresh c.extend

def placeAt (base : Declare) (done : SessionBuilder) (dead : Bool) : Placement :=
  if dead then
    let block := openZ (openT (openT1 (openT1 base))) done.raw
    let next := Block.mk block.1
    (next,(switch_to_block { done with raw := block.2 } next).2)
  else (block_of_word 0,done)

theorem place_exact (base : Declare) (done : SessionBuilder) (dead : Bool)
    (ok : dead = true → Ready done.raw ∧ Aligned done.raw) :
    placeAt base done dead = completion done dead := by
  cases dead
  · rfl
  · obtain ⟨ready,aligned⟩ := ok rfl
    have id : (blockId done.raw.f).toNat = done.raw.f.blocks.size :=
      Transfer.narrow _ (Nat.lt_trans aligned.fits invalid.toNat_lt)
    have new := (create_empty done.raw ready id aligned.sync base 0).1
    simp only [placeAt,ite_true,new]
    exact Prod.ext rfl (switched done ready aligned)

theorem exit_exact (seed : ArithmeticSeeds) (base : Declare) (b : SessionBuilder) (ctx : Value)
    (off : Int32) (code : Int64) (kind : UInt64) (v : Value) (dead : Bool)
    (ok : Capacity b.raw ctx.id (conversions kind)) (valid : InRange v.id b.raw.f.vals.size)
    (fresh : dead = true → Aligned b.raw) :
    Stable (fun k => runExit seed base k b ctx off code kind v dead)
      (fun k => «emit_session_exit$fuel» (k+1) b ctx off code kind v dead)
      (completion (finishedBody b ctx off code kind v) dead) := by
  obtain ⟨a,fuel⟩ := session_exit seed base b ctx off code kind v dead ok valid fresh
  obtain ⟨p,pack⟩ := native_pack seed base b ctx kind v ok valid
  obtain ⟨room,x,c,_⟩ := pack_result seed b ctx kind v ok valid
  obtain ⟨_,_,_,⟨t,store⟩,⟨u,lit⟩,⟨z,ret⟩⟩ := emission _ _ _ off code room x c seed
  refine ⟨max a (max p (max t (max u z))),?_⟩
  intro k h
  refine ⟨?_,fuel k (by omega)⟩
  unfold runExit
  dsimp only
  rw [executable,Native.exit,pack k (by omega)]
  have first := (store k (by omega)).1
  have second := (lit k (by omega)).1
  have third := (ret k (by omega)).1
  dsimp only at first second third
  have last := place_exact base (finishedBody b ctx off code kind v) dead
    (fun h => body_aligned seed b ctx off code kind v ok valid (fresh h))
  rw [← last]
  simp only [nativeAt,first,second,third,placeAt,finishedBody,pipeline]

-- A violation switches directly to the status and return. It has no payload,
-- needs no context pointer, and can start with an empty SSA value table.
structure ViolationRoom (b : Builder) : Prop extends Room b 1 where
  instructions : b.f.insts.size + 2 ≤ invalid.toNat
  values : b.f.vals.size + 1 < invalid.toNat
  resultSpace : b.f.results.size + 1 < 2^32

theorem violation_room (b : Builder) (code : Int64) (ok : ViolationRoom b) :
    let c := coded b code
    Room b 0 ∧ Room c.2 #[c.1].size := by
  have first : Room b 0 := { ok.toRoom with args := by have := ok.args; omega }
  have g := typed_one b (statusRow code) ty_i64.code #[] first
  dsimp only [coded]
  refine ⟨first,g.preserves.ready,g.preserves.writable,?_,?_,?_,?_,?_⟩
  · rw [g.preserves.position,g.preserves.blocks]; exact ok.inside
  · rw [g.count]; have := ok.instructions; omega
  · rw [g.values,Array.size_push]; exact ok.values
  · rw [g.args]; simpa using ok.args
  · rw [g.results,Array.size_push]; exact ok.resultSpace

theorem violation_target (b : SessionBuilder) (target : UInt32)
    (small : b.raw.f.blocks.size < 2^64)
    (ok : ViolationRoom { b.raw with position := target }) :
    (switch_to_block b ⟨target⟩).2 = { b with raw := { b.raw with position := target } } := by
  have accepted := accepted_block b.raw target small ⟨ok.writable.position,ok.inside⟩
  have ready : Ready b.raw := ok.ready
  simp only [switch_to_block,«$block_switch_to_block_0»,«Builder::switch_to_block»,
    «$block_Builder::switch_to_block_0»,«$block_Builder::switch_to_block_2»,
    «$block_Builder::switch_to_block_3»,no_error _ ready,accepted,Bool.not_true,
    Bool.false_eq_true,ite_false]
  rfl

def violationBody (b : SessionBuilder) (target : UInt32) (code : Int64) :=
  let c := coded { b.raw with position := target } code
  saved b (returned c.2 c.1)

theorem violation_calls (n : Native) (b : SessionBuilder) (block : Block) (code : Int64) :
    openv n.calls.lit n.calls.ret b block code =
      let c := n.one (switch_to_block b block).2.raw (statusRow code) #[] ty_i64.code
      saved (switch_to_block b block).2 (n.many c.2 (row returnCat 0 0) #[c.1]) := by
  rw [violation]
  rfl

def runViolation (seed : ArithmeticSeeds) (base : Declare) (k : Nat) :=
  let c := (nativeAt seed base k).calls
  openv c.lit c.ret

theorem violation_exact (seed : ArithmeticSeeds) (base : Declare) (b : SessionBuilder)
    (target : UInt32) (code : Int64) (small : b.raw.f.blocks.size < 2^64)
    (ok : ViolationRoom { b.raw with position := target }) :
    Stable (fun k => runViolation seed base k b ⟨target⟩ code)
      (fun k => «emit_session_violation$fuel» (k+1) b ⟨target⟩ code)
      (violationBody b target code) := by
  obtain ⟨m,z⟩ := violation_room _ code ok
  obtain ⟨⟨a,lit⟩,⟨d,ret⟩⟩ := status_return seed _ code m z
  have targetEq := violation_target b target small ok
  refine ⟨max a d + wrapperDepth,?_⟩
  intro k enough
  constructor
  · unfold runViolation
    dsimp only
    rw [violation_calls,targetEq]
    simp only [nativeAt,(lit k (by omega)).1,(ret k (by omega)).1]
    rfl
  · apply (violation_path k b ⟨target⟩ code _).mpr
    rw [targetEq]
    let u := { b with raw := { b.raw with position := target } }
    refine ⟨bindValue u (coded u.raw code),?_,?_⟩
    · rw [show k = k - wrapperDepth + wrapperDepth by omega,status_path]
      simp only [u,(lit (k-wrapperDepth) (by omega)).2]
      rfl
    · rw [show k = k - wrapperDepth + wrapperDepth by omega,return_path]
      simp only [bindValue,u,(ret (k-wrapperDepth) (by omega)).2]
      rfl

end Resumption.Vesper.Session
