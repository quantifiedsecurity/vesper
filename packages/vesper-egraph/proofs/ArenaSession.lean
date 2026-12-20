namespace Resumption.Vesper.Session
open ResumeEquations

abbrev Sink := Unit × SessionBuilder
abbrev Binding := Value × SessionBuilder
abbrev Placement := Block × SessionBuilder
abbrev Cast := SessionBuilder → Ty → Value → Binding

structure Calls where
  cast : Cast
  extend : Cast
  store : SessionBuilder → UInt32 → Value → Value → Int32 → Sink
  lit : SessionBuilder → Ty → Int64 → Binding
  ret : SessionBuilder → Value → Sink
  fresh : SessionBuilder → Placement

abbrev wide : UInt64 := 1
abbrev narrow : UInt64 := 2

def rawResult {α : Type} (b : SessionBuilder) (out : α × SessionBuilder) : α × SessionBuilder :=
  (out.1, { b with raw := out.2.raw })

def pack (c : Calls) (b : SessionBuilder) (kind : UInt64) (v : Value) : Binding :=
  if kind == wide then rawResult b (c.cast b ty_i64 v)
  else if kind == narrow then
    let bits := rawResult b (c.cast b ty_i32 v)
    rawResult bits.2 (c.extend bits.2 ty_i64 bits.1)
  else (v,b)

def finish (c : Calls) (b : SessionBuilder) (dead : Bool) : Placement :=
  if dead then
    let next := rawResult b (c.fresh b)
    (next.1, (switch_to_block next.2 next.1).2)
  else (block_of_word 0, b)

def emit (c : Calls) (b : SessionBuilder) (ctx : Value) (off : Int32) (status : Int64)
    (kind : UInt64) (v : Value) (dead : Bool) : Placement :=
  let word := pack c b kind v
  let stored := rawResult word.2 (c.store word.2 mem_trusted word.1 ctx off)
  let code := rawResult stored.2 (c.lit stored.2 ty_i64 status)
  finish c (rawResult code.2 (c.ret code.2 code.1)).2 dead

theorem order (c : Calls) (b : SessionBuilder) (ctx : Value) (off : Int32) (status : Int64)
    (kind : UInt64) (v : Value) (dead : Bool) :
    opene c.cast c.store c.lit c.ret c.fresh c.extend b ctx off status kind v dead =
      emit c b ctx off status kind v dead := by
  unfold opene emit pack finish wide narrow
  cases dead <;> by_cases wh : (kind == 1) = true <;> by_cases nh : (kind == 2) = true <;>
    simp only [wh,nh,↓reduceIte, Bool.false_eq_true] <;> rfl

theorem violation (c : Calls) (b : SessionBuilder) (block : Block) (code : Int64) :
    openv c.lit c.ret b block code =
      let next := (switch_to_block b block).2
      let status := rawResult next (c.lit next ty_i64 code)
      rawResult status.2 (c.ret status.2 status.1) := by
  rfl

-- Only calls actually visited by this invocation require fuel. In particular
-- an integer return has no conversion premise, nor does a live exit allocate.
def Packed (k : Nat) (b : SessionBuilder) (kind : UInt64) (v : Value) (word : Binding) : Prop :=
  if kind == wide then «ins_bitcast$fuel» k b ty_i64 v = some word
  else if kind == narrow then
    ∃ bits, «ins_bitcast$fuel» k b ty_i32 v = some bits ∧
      «ins_uextend$fuel» k bits.2 ty_i64 bits.1 = some word
  else word = (v,b)

def Finished (k : Nat) (b : SessionBuilder) (dead : Bool) (out : Placement) : Prop :=
  if dead then ∃ next, «create_block$fuel» k b = some next ∧
    out = (next.1, (switch_to_block next.2 next.1).2)
  else out = (block_of_word 0, b)

def Trace (k : Nat) (b : SessionBuilder) (ctx : Value) (off : Int32) (status : Int64)
    (kind : UInt64) (v : Value) (dead : Bool) (out : Placement) : Prop :=
  ∃ word stored code returned,
    Packed k b kind v word ∧
    «ins_store$fuel» k word.2 mem_trusted word.1 ctx off = some stored ∧
    «ins_iconst$fuel» k stored.2 ty_i64 status = some code ∧
    «ins_return1$fuel» k code.2 code.1 = some returned ∧
    Finished k returned.2 dead out

private theorem ins_bitcast_frame (k : Nat) (b : SessionBuilder) (t : Ty) (v : Value) (out : Binding)
    (run : «ins_bitcast$fuel» k b t v = some out) :
    { b with raw := out.2.raw } = out.2 := by
  cases k <;> simp only [«ins_bitcast$fuel», Option.bind_eq_bind, Option.bind_eq_some_iff,
    Option.pure_def, Option.some.injEq] at run
  · cases run
  obtain ⟨r, _, rfl⟩ := run
  rfl

private theorem ins_uextend_frame (k : Nat) (b : SessionBuilder) (t : Ty) (v : Value) (out : Binding)
    (run : «ins_uextend$fuel» k b t v = some out) :
    { b with raw := out.2.raw } = out.2 := by
  cases k <;> simp only [«ins_uextend$fuel», Option.bind_eq_bind, Option.bind_eq_some_iff,
    Option.pure_def, Option.some.injEq] at run
  · cases run
  obtain ⟨r, _, rfl⟩ := run
  rfl

theorem ins_iconst_frame (k : Nat) (b : SessionBuilder) (t : Ty) (x : Int64) (out : Binding)
    (run : «ins_iconst$fuel» k b t x = some out) :
    { b with raw := out.2.raw } = out.2 := by
  cases k <;> simp only [«ins_iconst$fuel», Option.bind_eq_bind, Option.bind_eq_some_iff,
    Option.pure_def, Option.some.injEq] at run
  · cases run
  obtain ⟨r, _, rfl⟩ := run
  rfl

private theorem ins_store_frame (k : Nat) (b : SessionBuilder) (flags : UInt32) (x y : Value) (off : Int32) (out : Sink)
    (run : «ins_store$fuel» k b flags x y off = some out) :
    { b with raw := out.2.raw } = out.2 := by
  cases k <;> simp only [«ins_store$fuel», Option.bind_eq_bind, Option.bind_eq_some_iff,
    Option.pure_def, Option.some.injEq] at run
  · cases run
  obtain ⟨r, _, rfl⟩ := run
  rfl

private theorem ins_return1_frame (k : Nat) (b : SessionBuilder) (v : Value) (out : Sink)
    (run : «ins_return1$fuel» k b v = some out) :
    { b with raw := out.2.raw } = out.2 := by
  cases k <;> simp only [«ins_return1$fuel», Option.bind_eq_bind, Option.bind_eq_some_iff,
    Option.pure_def, Option.some.injEq] at run
  · cases run
  obtain ⟨r, _, rfl⟩ := run
  rfl

private theorem create_block_frame (k : Nat) (b : SessionBuilder) (out : Placement)
    (run : «create_block$fuel» k b = some out) :
    { b with raw := out.2.raw } = out.2 := by
  cases k <;> simp only [«create_block$fuel», Option.bind_eq_bind, Option.bind_eq_some_iff,
    Option.pure_def, Option.some.injEq] at run
  · cases run
  obtain ⟨r, _, rfl⟩ := run
  rfl

theorem trace_iff (k : Nat) (b : SessionBuilder) (ctx : Value) (off : Int32) (status : Int64)
    (kind : UInt64) (v : Value) (dead : Bool) (out : Placement) :
    «emit_session_exit$fuel» (k+1) b ctx off status kind v dead = some out ↔
    Trace k b ctx off status kind v dead out := by
  rw [«emit_session_exit$fuel»]
  unfold Trace Packed Finished wide narrow
  cases dead <;> by_cases wh : (kind == 1) = true <;> by_cases nh : (kind == 2) = true <;>
    simp only [switch_to_block, «$block_switch_to_block_0», Id.run, wh, nh, ↓reduceIte, Bool.false_eq_true, Option.bind_eq_bind, Option.bind_eq_some_iff,
      Option.pure_def, Option.some.injEq, exists_eq_left', and_assoc, ← exists_and_left, ← exists_and_right]
  all_goals try simp only [pure]
  all_goals grind [→ ins_bitcast_frame, → ins_uextend_frame, → ins_iconst_frame,
    → ins_store_frame, → ins_return1_frame, → create_block_frame]

abbrev bitcastOp : UInt32 := 4
abbrev unsignedOp : UInt32 := 1
abbrev storeOp : UInt32 := 1
abbrev storeCat : UInt32 := 14
abbrev returnCat : UInt32 := 38
abbrev constantCat : UInt32 := 1

def bindValue (b : SessionBuilder) (r : UInt32 × Builder) : Binding :=
  (⟨r.1⟩,{ b with raw := r.2 })

def saved (b : SessionBuilder) (r : UInt32 × Builder) : Sink :=
  ((),{ b with raw := r.2 })

def storeRow (off : Int32) (flags : UInt32 := mem_trusted) :=
  { row storeCat storeOp 0 with flags := flags, offset := UInt64.ofInt (Int64.ofInt off.toInt).toInt }

def statusRow (code : Int64) :=
  { row constantCat 0 ty_i64.code with imm := UInt64.ofInt code.toInt }

-- Number of calls to descend from the API to the raw instruction builder.
abbrev storeDepth : Nat := 7
abbrev wrapperDepth : Nat := 2

theorem store_path (k : Nat) (b : SessionBuilder) (v ctx : Value) (off : Int32) (flags : UInt32 := mem_trusted) :
    «ins_store$fuel» (m := Option) (k+storeDepth) b flags v ctx off =
      (do let r ← «Builder::none$fuel» k b.raw (storeRow off flags) #[v.id,ctx.id]
          pure (saved b r)) := by
  simp only [Nat.add_succ, Nat.add_zero,
    «ins_store$fuel», «Builder::store$fuel», «$block_Builder::store_0$fuel»,
    «$block_Builder::store_2$fuel», «$block_Builder::store_3$fuel», «$block_Builder::store_5$fuel», «$block_Builder::store_6$fuel»]
  rw [ite_eq_right (by decide),ite_eq_right (by decide)]
  simp only [bind_assoc, pure_bind]
  rfl

theorem return_path (k : Nat) (b : SessionBuilder) (v : Value) :
    «ins_return1$fuel» (m := Option) (k+wrapperDepth) b v =
      (do let r ← «Builder::none$fuel» k b.raw (row returnCat 0 0) #[v.id]
          pure (saved b r)) := by
  simp only [«ins_return1$fuel», «Builder::return_$fuel», bind_assoc, pure_bind]
  rfl

theorem status_path (k : Nat) (b : SessionBuilder) (code : Int64) :
    «ins_iconst$fuel» (m := Option) (k+wrapperDepth) b ty_i64 code =
      (do let r ← «Builder::one$fuel» k b.raw (statusRow code) #[] ty_i64.code
          pure (bindValue b r)) := by
  simp only [«ins_iconst$fuel», «Builder::iconst$fuel», bind_assoc, pure_bind]
  rfl

theorem cast_path (k : Nat) (b : SessionBuilder) (t : Ty) (v : Value) :
    «ins_bitcast$fuel» (m := Option) (k+wrapperDepth) b t v =
      (do let r ← «Builder::convert$fuel» k b.raw bitcastOp t.code v.id
          pure (bindValue b r)) := by
  simp only [«ins_bitcast$fuel», «ins_convert$fuel», bind_assoc, pure_bind]
  rfl

theorem extend_path (k : Nat) (b : SessionBuilder) (t : Ty) (v : Value) :
    «ins_uextend$fuel» (m := Option) (k+wrapperDepth) b t v =
      (do let r ← «Builder::convert$fuel» k b.raw unsignedOp t.code v.id
          pure (bindValue b r)) := by
  simp only [«ins_uextend$fuel», «ins_convert$fuel», bind_assoc, pure_bind]
  rfl

theorem violation_path (k : Nat) (b : SessionBuilder) (block : Block) (code : Int64) (out : Sink) :
    «emit_session_violation$fuel» (k+1) b block code = some out ↔
    ∃ status, «ins_iconst$fuel» k (switch_to_block b block).2 ty_i64 code = some status ∧
      «ins_return1$fuel» k status.2 status.1 = some out := by
  rw [«emit_session_violation$fuel»]
  simp only [Option.bind_eq_bind, Option.bind_eq_some_iff, Option.pure_def, Option.some.injEq]
  simp only [switch_to_block, «$block_switch_to_block_0», Id.run, pure]
  grind [→ ins_iconst_frame, → ins_return1_frame]

theorem block_path (k : Nat) (b : SessionBuilder) :
    «create_block$fuel» (m := Option) (k+1) b =
      (do let r ← «Builder::create_block$fuel» k b.raw
          pure (Block.mk r.1,{ b with raw := r.2 })) := rfl

-- The API result is an SSA identifier, not the exit status. Recover the
-- three raw calls and their precise arguments even when the builder
-- records an error. No validity or allocation assumptions are needed.
def Raw (depth : Nat) (word : Binding) (ctx : Value) (off : Int32) (status : Int64)
    (dead : Bool) (out : Placement) : Prop :=
  ∃ stored code returned,
    «Builder::none$fuel» (depth - storeDepth) word.2.raw (storeRow off) #[word.1.id,ctx.id] =
      some stored ∧
    «Builder::one$fuel» (depth - wrapperDepth) stored.2 (statusRow status) #[] ty_i64.code =
      some code ∧
    «Builder::none$fuel» (depth - wrapperDepth) code.2 (row returnCat 0 0) #[code.1] =
      some returned ∧
    Finished depth { word.2 with raw := returned.2 } dead out

theorem raw_exit (depth : Nat) (b : SessionBuilder) (ctx : Value) (off : Int32) (status : Int64)
    (kind : UInt64) (v : Value) (dead : Bool) (out : Placement) (enough : storeDepth ≤ depth) :
    «emit_session_exit$fuel» (depth+1) b ctx off status kind v dead = some out ↔
      ∃ word, Packed depth b kind v word ∧ Raw depth word ctx off status dead out := by
  have small : wrapperDepth ≤ depth := Nat.le_trans (by decide : wrapperDepth ≤ storeDepth) enough
  have st := store_path (depth - storeDepth)
  have lt := status_path (depth - wrapperDepth)
  have rt := return_path (depth - wrapperDepth)
  rw [Nat.sub_add_cancel enough] at st
  rw [Nat.sub_add_cancel small] at lt rt
  rw [trace_iff]
  unfold Trace Raw
  simp only [st,lt,rt,Option.bind_eq_bind,Option.bind_eq_some_iff,Option.pure_def,Option.some.injEq,
    ← exists_and_left,← exists_and_right,and_assoc]
  grind [saved, bindValue]

abbrev Many := Builder → InstData → Array UInt32 → UInt32 × Builder
abbrev One := Builder → InstData → Array UInt32 → UInt32 → UInt32 × Builder
abbrev Convert := Builder → UInt32 → UInt32 → UInt32 → UInt32 × Builder

structure Native where
  many : Many
  one : One
  convert : Convert
  create : Builder → UInt32 × Builder

def Native.calls (n : Native) : Calls :=
  ⟨openb (opend n.convert), openx (opend n.convert), opens (openw n.many),
   openi (openc n.one), openr (openu n.many), opena n.create⟩

def Native.word (n : Native) (b : SessionBuilder) (kind : UInt64) (v : Value) : Binding :=
  if kind == wide then bindValue b (n.convert b.raw bitcastOp ty_i64.code v.id)
  else if kind == narrow then
    let bits := n.convert b.raw bitcastOp ty_i32.code v.id
    bindValue b (n.convert bits.2 unsignedOp ty_i64.code bits.1)
  else (v,b)

theorem shapes (n : Native) (b : SessionBuilder) (kind : UInt64) (v : Value) :
    pack n.calls b kind v = n.word b kind v := by
  unfold pack Native.word
  split
  · rfl
  split <;> rfl

def Native.exit (n : Native) (b : SessionBuilder) (ctx : Value) (off : Int32) (code : Int64)
    (kind : UInt64) (v : Value) (dead : Bool) : Placement :=
  let word := n.word b kind v
  let stored := n.many word.2.raw (storeRow off) #[word.1.id,ctx.id]
  let status := n.one stored.2 (statusRow code) #[] ty_i64.code
  let out := n.many status.2 (row returnCat 0 0) #[status.1]
  let done := { word.2 with raw := out.2 }
  if dead then
    let block := n.create out.2
    let next := Block.mk block.1
    (next,(switch_to_block { done with raw := block.2 } next).2)
  else (block_of_word 0,done)

theorem executable (n : Native) (b : SessionBuilder) (ctx : Value) (off : Int32) (code : Int64)
    (kind : UInt64) (v : Value) (dead : Bool) :
    opene n.calls.cast n.calls.store n.calls.lit n.calls.ret n.calls.fresh n.calls.extend
      b ctx off code kind v dead = n.exit b ctx off code kind v dead := by
  rw [order]
  unfold emit
  rw [shapes]
  cases dead <;> rfl

theorem fuel_shapes (k : Nat) (b : SessionBuilder) (kind : UInt64) (v : Value) (word : Binding) :
    Packed (k+wrapperDepth) b kind v word ↔
    if kind == wide then ∃ r, «Builder::convert$fuel» k b.raw bitcastOp ty_i64.code v.id = some r ∧
      bindValue b r = word
    else if kind == narrow then ∃ bits r,
      «Builder::convert$fuel» k b.raw bitcastOp ty_i32.code v.id = some bits ∧
      «Builder::convert$fuel» k bits.2 unsignedOp ty_i64.code bits.1 = some r ∧
      bindValue b r = word
    else word = (v,b) := by
  unfold Packed
  simp only [cast_path, extend_path, Option.bind_eq_bind, Option.bind_eq_some_iff,
    Option.pure_def, Option.some.injEq]
  split
  · rfl
  split
  · grind [bindValue]
  · rfl

abbrev Push := Func → Array UInt32 → UInt32 × Func
abbrev Valid := Builder → Array UInt32 → Bool × Builder
abbrev checkDepth : Nat := 3
abbrev noneDepth : Nat := 6

def attach (d : InstData) (a : Array UInt32) (base : UInt32) :=
  { d with a0 := base, an := n32 a.size.toUInt64 }

def noResults (push : Push) (build : Many) (check : Valid)
    (b : Builder) (d : InstData) (args : Array UInt32) : UInt32 × Builder :=
  if !«Builder::ok» b then (invalid,b) else
  let valid := check b args
  let next := { b with f := valid.2.f, error := valid.2.error }
  if !valid.1 then (invalid,next) else
  let added := push next.f args
  build { next with f := { next.f with args := added.2.args } } (attach d args added.1) #[]

theorem arguments (push : Push) (build : Many) (check : Valid)
    (b : Builder) (d : InstData) (args : Array UInt32) :
    openn push build check b d args = noResults push build check b d args := by
  by_cases hb : (!«Builder::ok» b) = true <;>
    by_cases ha : (!(check b args).1) = true <;>
    simp only [openn,noResults,hb,ha,↓reduceIte] <;> rfl

theorem rejected (b : Builder) (d : InstData) (args : Array UInt32)
    (bad : «Builder::ok» b = false) (k : Nat) :
    «Builder::none$fuel» (k+noneDepth) b d args = some (invalid,b) := by
  simp only [«Builder::none$fuel»,«$block_Builder::none_0$fuel»,
    bad,Bool.not_false,↓reduceIte,«$block_Builder::none_1$fuel»,«$block_Builder::none_3$fuel»,
    «$block_Builder::none_4$fuel»]
  rfl

theorem accepted (b next : Builder) (d : InstData) (args : Array UInt32)
    (ready : «Builder::ok» b = true) (k : Nat)
    (check : «Builder::valid_all$fuel» (k+checkDepth) b args = some (true,next)) :
    «Builder::none$fuel» (m := Option) (k+noneDepth) b d args =
      (do let added ← «Func::push_args$fuel» k next.f args
          «Builder::build$fuel» k { b with f := { next.f with args := added.2.args }, error := next.error } (attach d args added.1) #[]) := by
  change «Builder::valid_all$fuel» k.succ.succ.succ b args = some (true,next) at check
  simp only [Nat.add_succ,Nat.add_zero,«Builder::none$fuel»,«$block_Builder::none_0$fuel»,
    ready,Bool.not_true,Bool.false_eq_true,↓reduceIte,«$block_Builder::none_2$fuel»,
    check,Option.bind_eq_bind,Option.bind_some,«$block_Builder::none_3$fuel»,
    «$block_Builder::none_5$fuel»,«$block_Builder::none_6$fuel»]
  congr 1
  funext x
  exact (show ∀ t : Option (UInt32 × Builder), t.bind (fun r => some (r.1,r.2)) = t from by
    intro t; cases t <;> rfl) _

end Resumption.Vesper.Session
