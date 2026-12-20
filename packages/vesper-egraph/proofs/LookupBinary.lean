namespace Lookup.Vesper.InternerProof
open LookupEquations

abbrev Answer := UInt32 × L
abbrev PrefixFn := L → UInt32 → Answer
abbrev LiteralFn := Ast → UInt32 → Lit
abbrev PrimaryFn := L → Answer
abbrev SugarFn := P → UInt64 → UInt64 × UInt64
abbrev PlaceFn := P → UInt64 → UInt64 → Bool
abbrev TextFn := L → UInt64 → UInt64 → Answer
abbrev FallbackFn := L → UInt32 → UInt32 → UInt64 → UInt64 → Bool → Answer
abbrev UpdateFn := L → UInt32 → UInt32 → UInt8 → Answer
abbrev AssignFn := L → UInt32 → UInt32 → UInt32 → UInt64 → UInt64 → Answer
abbrev NoteFn := L → UInt32 → Unit × L
abbrev CastFn := L → UInt8 → UInt32 → Answer
abbrev WideLiteralFn := L → UInt8 → Bool → UInt64 → UInt64 → Answer

structure Imports where
  negate : PrefixFn
  literal : LiteralFn
  primary : PrimaryFn
  sugar : SugarFn
  place : PlaceFn
  text : TextFn
  expr : PrimaryFn
  fallback : FallbackFn
  update : UpdateFn
  assign : AssignFn
  note : NoteFn
  cast : CastFn
  wide : WideLiteralFn

theorem forwarding (e : Imports) :
    invoke_negate e.negate = e.negate ∧ invoke_lit_at e.literal = e.literal ∧
    invoke_postfix e.primary = e.primary ∧ invoke_sugar_operator_at e.sugar = e.sugar ∧
    invoke_wrapping_place_at e.place = e.place ∧ invoke_intern_text e.text = e.text ∧
    invoke_expr e.expr = e.expr ∧ invoke_option_fallback e.fallback = e.fallback ∧
    invoke_wrapping_update e.update = e.update ∧ invoke_assignment e.assign = e.assign ∧
    invoke_cast_operand e.cast = e.cast ∧ invoke_lit_wide e.wide = e.wide := by
  repeat' first | constructor | rfl

abbrev Entry := L → UInt8 → PrefixFn → LiteralFn → PrimaryFn → SugarFn → PlaceFn → TextFn →
  PrimaryFn → FallbackFn → UpdateFn → AssignFn → NoteFn → CastFn → WideLiteralFn → Answer

abbrev Body (α : Type) := AssignFn → CastFn → PrimaryFn → TextFn → L → LiteralFn → WideLiteralFn → UInt8 → PrefixFn →
  NoteFn → FallbackFn → PrimaryFn → SugarFn → PlaceFn → UpdateFn → α

abbrev BinaryLoop := UInt32 → Body Answer

abbrev SurfaceLoop := UInt32 → UInt64 → UInt8 → BinaryStep → UInt64 → UInt64 → Bool → UInt64 → Body Answer

structure Calls where
  entry : Entry
  body : BinaryLoop
  surface : SurfaceLoop
  sync : Synchronizer

def unroll (b : Calls) : Calls :=
  let bump := openZ (openY b.sync)
  let tail := openM55 b.entry b.body
  ⟨openM b.entry b.body bump,
   openM37 b.body tail b.surface bump,
   openM56 tail b.surface bump,
   openY1 b.sync⟩

def binaryRun (b : Calls) : Nat → Calls
  | 0 => b
  | n+1 => unroll (binaryRun b n)

def enter (e : Imports) (b : Calls) (l : L) (m : UInt8) : Answer :=
  b.entry l m e.negate e.literal e.primary e.sugar e.place e.text e.expr e.fallback
    e.update e.assign e.note e.cast e.wide

def iterate (e : Imports) (b : Calls) (l : L) (m : UInt8) (lhs : UInt32) : Answer :=
  b.body lhs e.assign e.cast e.expr e.text l e.literal e.wide m e.negate e.note e.fallback
    e.primary e.sugar e.place e.update

noncomputable def entryFuel (e : Imports) (n : Nat) (l : L) (m : UInt8) : Option Answer :=
  «binary$fuel» n l m e.negate e.literal e.primary e.sugar e.place e.text e.expr e.fallback
    e.update e.assign e.note e.cast e.wide

noncomputable def loopFuel (e : Imports) (n : Nat) (l : L) (m : UInt8) (lhs : UInt32) : Option Answer :=
  «$block_binary_58$fuel» n lhs e.assign e.cast e.expr e.text l e.literal e.wide m e.negate e.note e.fallback
    e.primary e.sugar e.place e.update

def Unprefixed (l : L) :=
  ast_kind l ≠ k_minus ∧ ast_kind l ≠ k_bang ∧ ast_kind l ≠ k_tilde ∧ ast_kind l ≠ k_star

theorem unroll_sync (b : Calls) (n : Nat) : (binaryRun b n).sync = syncLoop b.sync n := by
  induction n with
  | zero => rfl
  | succ n ih => exact congrArg openY1 ih

set_option maxHeartbeats 2000000 in
theorem plain_entry (e : Imports) (b : Calls) (n : Nat) (l : L) (m : UInt8)
    (plain : Unprefixed l) (id : UInt32) (u : L) (read : e.primary l = (id,u)) :
    enter e (unroll b) l m = iterate e b u m id ∧
    entryFuel e (n+10) l m = loopFuel e n u m id := by
  obtain ⟨a,c,d,f⟩ := plain
  have invoke : invoke_postfix e.primary l = (id,u) := by rw [(forwarding e).2.2.1,read]
  constructor
  · dsimp only [enter, unroll, openM]
    rw [beq_eq_false_iff_ne.mpr a, beq_eq_false_iff_ne.mpr c,
      beq_eq_false_iff_ne.mpr d, beq_eq_false_iff_ne.mpr f, invoke]
    rfl
  · dsimp only [entryFuel, «binary$fuel», «$block_binary_0$fuel», «$block_binary_2$fuel»,
      «$block_binary_3$fuel», «$block_binary_5$fuel», «$block_binary_6$fuel»,
      «$block_binary_8$fuel», «$block_binary_9$fuel», «$block_binary_11$fuel»,
      «$block_binary_12$fuel»]
    rw [beq_eq_false_iff_ne.mpr a, beq_eq_false_iff_ne.mpr c,
      beq_eq_false_iff_ne.mpr d, beq_eq_false_iff_ne.mpr f, invoke]
    rfl

theorem iteration_end (e : Imports) (b : Calls) (n : Nat) (l : L) (m : UInt8) (lhs : UInt32)
    (core : l.p.surface = false) (done : (binary_step (ast_kind l) 0 m).enabled = false) :
    iterate e (unroll b) l m lhs = (lhs,l) ∧
    loopFuel e (n+5) l m lhs = some (lhs,l) := by
  constructor
  · simp only [iterate, unroll, openM37, core, done]
    rfl
  · simp only [loopFuel, «$block_binary_58$fuel», «$block_binary_61$fuel», «$block_binary_62$fuel»,
      «$block_binary_63$fuel», «$block_binary_59$fuel», core, done]
    rfl


theorem iteration_take (e : Imports) (b : Calls) (n : Nat) (l : L) (m : UInt8) (lhs : UInt32)
    (core : l.p.surface = false)
    (enabled : (binary_step (ast_kind l) 0 m).enabled = true)
    (ordinary : Ordinary (binary_step (ast_kind l) 0 m))
    (tag : (binary_step (ast_kind l) 0 m).node_kind = 11)
    (i : UInt64) (u : L) (op : UInt32) (r : L) (rhs : UInt32) (v : L) (parent : UInt32) (w : L)
    (bump : openZ (openY b.sync) l = (i,u))
    (fuelBump : «ast_bump$fuel» (n+9) l = some (i,u))
    (token : tok_name u i e.text = (op,r))
    (inner : enter e b r (binary_step (ast_kind l) 0 m).next_min = (rhs,v))
    (fuelInner : entryFuel e (n+7) r (binary_step (ast_kind l) 0 m).next_min = some (rhs,v))
    (built : emitNode v (binary_step (ast_kind l) 0 m).node_kind op lhs rhs = (parent,w)) :
    iterate e (unroll b) l m lhs = iterate e b w m parent ∧
    loopFuel e (n+19) l m lhs = loopFuel e n w m parent := by
  obtain ⟨right,cast,option,wrap,assign⟩ := ordinary
  unfold enter at inner
  unfold entryFuel at fuelInner
  have write : mk v (binary_step (ast_kind l) 0 m).node_kind (espan_start v lhs) (espan_end v rhs)
      op lhs rhs e.note = (parent,w) := by
    rw [tag] at built ⊢
    exact built
  constructor
  · simp only [iterate, unroll, openM37, openM55, core, enabled, cast, wrap, bump, token, right,
      inner, option, assign, write]
    rfl
  · simp only [loopFuel, «$block_binary_58$fuel», «$block_binary_61$fuel», «$block_binary_62$fuel»,
      «$block_binary_64$fuel», «$block_binary_65$fuel», «$block_binary_68$fuel»,
      «$block_binary_69$fuel», «$block_binary_72$fuel», «$block_binary_73$fuel»,
      «$block_binary_75$fuel», «$block_binary_76$fuel», «$block_binary_84$fuel»,
      «$block_binary_85$fuel», «$block_binary_87$fuel», «$block_binary_90$fuel»,
      «$block_binary_93$fuel», «$block_binary_94$fuel», «$block_binary_91$fuel»,
      «$block_binary_88$fuel», core, enabled, cast, wrap, fuelBump, bind, Option.bind, token, right, fuelInner,
      option, assign, write]
    rfl

/-- Interpret the source slice call by running the generated registration
with an independent depth. On a witnessed token neither the invalid
slice branch nor the out-of-fuel branch survives at the limit. -/
def registerSlice (run : Interner → String → Option (UInt32 × Interner)) : TextFn :=
  fun l a b =>
    match String.fromUTF8? ⟨l.text.toUTF8.data.extract a.toNat b.toNat⟩ with
    | some word =>
      match run l.ast.names word with
      | some (id,t) => (id,{l with ast.names := t})
      | none => (0,l)
    | none => (0,l)

def openSlice (b : Base) (g : Growth) (n : Nat) :=
  registerSlice fun t s => some (openT (runIntern b g n) t s)

noncomputable def fuelSlice (n : Nat) := registerSlice («register_text$fuel» n)

def ReadsSource (reg : Nat → TextFn) :=
  ∀ (l : L) i id names, SourceCall l.text l.p.t l.symmap i l.ast.names id names →
    Settles (fun k => some (tok_name l i (reg k))) (id,{l with ast.names := names})

theorem source_read (b : Base) (g : Growth) : ReadsSource (openSlice b g) ∧ ReadsSource fuelSlice := by
  constructor
  · intro l i id names read
    obtain ⟨x,y,s,loc,slice,reg⟩ := read
    obtain ⟨n,ready⟩ := (reg b g).2
    refine ⟨n, ?_⟩
    intro k ge
    have got := Option.some.inj (ready k ge)
    simp only [tok_name, «$block_tok_name_0», loc, «$block_tok_name_3», openSlice, registerSlice,
      slice.2.2.2.2, got]
    rfl
  · intro l i id names read
    obtain ⟨x,y,s,loc,slice,reg⟩ := read
    obtain ⟨n,ready⟩ := (reg b g).1
    refine ⟨n, ?_⟩
    intro k ge
    have got := ready k ge
    dsimp only at got
    simp only [tok_name, «$block_tok_name_0», loc, «$block_tok_name_3», fuelSlice, registerSlice,
      slice.2.2.2.2, got]
    rfl

def EntryResult (e : Imports) (b : Calls) (reg : Nat → TextFn) (l : L) (m : UInt8)
    (id : UInt32) (u : L) :=
  ∃ q : Nat, ∀ t n f, t ≥ q → n ≥ q → f ≥ q →
    enter {e with text := reg t} (binaryRun b n) l m = (id,u) ∧
    entryFuel {e with text := reg t} f l m = some (id,u)

def LoopResult (e : Imports) (b : Calls) (reg : Nat → TextFn) (l : L) (m : UInt8)
    (lhs id : UInt32) (u : L) :=
  ∃ q : Nat, ∀ t n f, t ≥ q → n ≥ q → f ≥ q →
    iterate {e with text := reg t} (binaryRun b n) l m lhs = (id,u) ∧
    loopFuel {e with text := reg t} f l m lhs = some (id,u)

theorem start_loop {e : Imports} {b : Calls} {reg : Nat → TextFn} {l u v : L} {m : UInt8}
    {first last : UInt32} (plain : Unprefixed l) (read : e.primary l = (first,u))
    (loop : LoopResult e b reg u m first last v) : EntryResult e b reg l m last v := by
  obtain ⟨q,ready⟩ := loop
  refine ⟨q+10, ?_⟩
  intro t n f ht hn hf
  obtain ⟨k,rfl⟩ : ∃ k, n = k+1 := ⟨n-1,by omega⟩
  obtain ⟨j,rfl⟩ : ∃ j, f = j+10 := ⟨f-10,by omega⟩
  obtain ⟨a,c⟩ := plain_entry {e with text := reg t} (binaryRun b k) j l m plain first u read
  obtain ⟨d,h⟩ := ready t k j (by omega) (by omega) (by omega)
  exact ⟨a.trans d, c.trans h⟩

variable {p : ParseTable}

def PrimaryOperand (e : Imports) : Operand p :=
  fun _ l id u => Unprefixed l ∧ e.primary l = (id,u)

theorem primary_unique (e : Imports) : DeterministicOperand (p := p) (PrimaryOperand e) := by
  intro _ _ _ _ _ _ one two
  exact Prod.mk.inj (one.2.symm.trans two.2)

/-- A record of one call site includes only the actual state pair,
its live child and its successor cursor in this expression. There is
no obligation on a call on a different state. -/
def RecordedOperand (e : Imports) (all : List (Site p)) : Operand p :=
  fun s l id u => PrimaryOperand e s l id u ∧
    Grows (astTables l) (astTables u) ∧ id.toNat < (astTables u).size ∧
    ∀ rest, (s::rest).IsSuffix all → AtInput u rest

theorem recorded_sound (e : Imports) (all : List (Site p)) :
    OperandSound (RecordedOperand e all) all := by
  intro s xs within _ _ _ _ _ _ _ witness
  exact ⟨witness.2.1,witness.2.2.1,witness.2.2.2 xs within⟩

/-- Follow the actual recursive call and the continuation back-edge
independently. All three depths (registration, executable, proof) can
increase independently beyond a shared bound for each finite parse. -/
theorem loop_agrees {e : Imports} (b : Calls) {reg : Nat → TextFn} (source : ReadsSource reg)
    {all xs ys : List (Site p)} {l u : L} {lhs last : UInt32} {m : UInt8}
    {atom : Operand p} (calls : ∀ s t i w, atom s t i w → PrimaryOperand e s t i w)
    (steps : Lowered atom m xs l lhs ys u last)
    (operands : OperandSound atom all) (within : xs.IsSuffix all) (start : AtInput l xs) :
    LoopResult e b reg l m lhs last u := by
  induction steps with
  | @stop m xs l lhs disabled =>
    refine ⟨5, ?_⟩
    intro t n f _ hn hf
    obtain ⟨k,rfl⟩ : ∃ k, n = k+1 := ⟨n-1,by omega⟩
    obtain ⟨j,rfl⟩ : ∃ j, f = j+5 := ⟨f-5,by omega⟩
    exact iteration_end {e with text := reg t} (binaryRun b k) j l m lhs start.1 disabled
  | @take m s xs ys zs l r u v w z lhs op first rhs parent final
      enabled ordinary count width read operand path capacity built tail recur loop =>
    have tag : (binary_step (ast_kind l) 0 m).node_kind = 11 := by
      rw [(lower_site s l start.2.2 m).2.2]
      exact (enabled_exact s m).2.2.1
    obtain ⟨_,_,next⟩ := operands s xs within l op r first u start read operand
    have sub : xs.IsSuffix (s::xs) := ⟨[s],rfl⟩
    have suffix := sub.trans within
    obtain ⟨_,rest,after,_⟩ := run_sound path operands suffix next
    obtain ⟨plain,primary⟩ := calls _ _ _ _ operand
    obtain ⟨q,inner⟩ := start_loop plain primary (recur suffix next)
    obtain ⟨a,again⟩ := loop (rest.trans suffix) ((emit_frame built).2 ys after)
    obtain ⟨state,names,bump,call,eq⟩ := read
    obtain ⟨⟨h,exec⟩,⟨d,fuel⟩⟩ := bump b.sync
    obtain ⟨c,word⟩ := source state s.i op names call
    refine ⟨q+a+h+d+c+19, ?_⟩
    intro t n f ht hn hf
    obtain ⟨k,rfl⟩ : ∃ k, n = k+1 := ⟨n-1,by omega⟩
    obtain ⟨j,rfl⟩ : ∃ j, f = j+19 := ⟨f-19,by omega⟩
    have step : openZ (openY (binaryRun b k).sync) l = (s.i,state) := by
      rw [unroll_sync]
      exact Option.some.inj (exec k (by omega))
    have token : tok_name state s.i (reg t) = (op,r) := by
      rw [eq]
      exact Option.some.inj (word t (by omega))
    obtain ⟨i1,i2⟩ := inner t k (j+7) (by omega) (by omega) (by omega)
    obtain ⟨a1,a2⟩ := again t k j (by omega) (by omega) (by omega)
    obtain ⟨left,right⟩ := iteration_take {e with text := reg t} (binaryRun b k) j l m lhs start.1
      enabled ordinary tag s.i state op r rhs v parent w step (fuel _ (by omega)) token i1 i2 built
    exact ⟨left.trans a1, right.trans a2⟩

/-- Run the executable with executable dependencies and the proof with
fuel dependencies, with no fixed size bound on the operator stream. -/
def BinaryResult (e : Imports) (l : L) (m : UInt8) (id : UInt32) (u : L) :=
  ∀ (b : Calls) (base : Base) (g : Growth),
    Settles (fun n => some (enter {e with text := openSlice base g n} (binaryRun b n) l m)) (id,u) ∧
    Settles (fun n => entryFuel {e with text := fuelSlice n} n l m) (id,u)

theorem binary_exact {e : Imports} {all xs ys : List (Site p)} {l r u : L}
    {lhs last : UInt32} {m : UInt8} (plain : Unprefixed l) (read : e.primary l = (lhs,r))
    {atom : Operand p} (calls : ∀ s t i w, atom s t i w → PrimaryOperand e s t i w)
    (steps : Lowered atom m xs r lhs ys u last)
    (operands : OperandSound atom all) (within : xs.IsSuffix all) (start : AtInput r xs) :
    BinaryResult e l m last u := by
  intro b base g
  obtain ⟨exec,fuel⟩ := source_read base g
  obtain ⟨f,run⟩ := start_loop plain read (loop_agrees b exec calls steps operands within start)
  obtain ⟨q,proof⟩ := start_loop plain read (loop_agrees b fuel calls steps operands within start)
  exact ⟨⟨f,fun n ge => congrArg some (run n n n ge ge ge).1⟩,
    ⟨q,fun n ge => (proof n n n ge ge ge).2⟩⟩

theorem binary_unique {e : Imports} {l u v : L} {m : UInt8} {i j : UInt32}
    (one : BinaryResult e l m i u) (two : BinaryResult e l m j v) : i = j ∧ u = v := by
  let b : Calls := ⟨fun l _ _ _ _ _ _ _ _ _ _ _ _ _ _ => (0,l),
    fun _ _ _ _ _ l _ _ _ _ _ _ _ _ _ _ => (0,l),
    fun _ _ _ _ _ _ _ _ _ _ _ _ l _ _ _ _ _ _ _ _ _ _ => (0,l), fun _ l => ((),l)⟩
  let base := _root_.Vesper.ArenaCorrespondence.emptyBase
  let g : Growth := ⟨fun _ _ _ x => ((),x), fun _ _ _ _ x => ((),x)⟩
  exact Prod.mk.inj (settles_unique _ (one b base g).2 (two b base g).2)

end Lookup.Vesper.InternerProof

namespace Vesper.ArenaCorrespondence
open _root_.Lookup.Vesper.InternerProof

theorem binary_total {p : ParseTable} {e : Imports} {xs : List (Site p)} {cost : Site p → Cost}
    (operands : OperandSound (PrimaryOperand e) xs)
    (available : OperandProgress (PrimaryOperand e) cost xs)
    (l r : Lookup.Vesper.L) (lhs : UInt32) (plain : Unprefixed l) (read : e.primary l = (lhs,r))
    (start : AtInput r xs) (old : ReadyNames (astTables r))
    (room : SpaceFor (astTables r) (totalCost cost xs) 0) (live : lhs.toNat < r.ast.exprs.items.size) :
    ∃ u last, BinaryResult e l 0 last u ∧
      (∀ v id, BinaryResult e l 0 id v → v = u ∧ id = last) ∧
      (∃ tree : Parsed p, Stored (astTables u) tree last ∧ tree.grouped ∧ tree.order = xs) ∧
      ∀ later, Grows (astTables u) later → "<=" ∈ xs.map Site.word → "+%" ∈ xs.map Site.word →
        ∃ le add tree, OperatorIds (storedNames later.names) (some (le,add)) ∧
          ParsedRows (later.exprs.items.map astRow) le add tree last ∧ tree.grouped ∧ tree.order = xs := by
  obtain ⟨u,last,run,_,tree,symbols⟩ :=
    lowering_total operands available (primary_unique e) r lhs start old room live
  have actual := binary_exact plain read (fun _ _ _ _ h => h) run operands ⟨[],rfl⟩ start
  exact ⟨u,last,actual,fun _ _ other => (binary_unique other actual).symm,tree,symbols⟩

/-- Soundness for one successful parse. Local certificates for the
operand calls that occurred suffice, even if parsing may fail on
other inputs or no uniform bound for its allocation cost is known. -/
theorem binary_trace {p : ParseTable} {e : Imports} {xs : List (Site p)}
    {l r u : Lookup.Vesper.L} {lhs last : UInt32} (plain : Unprefixed l)
    (read : e.primary l = (lhs,r)) (start : AtInput r xs) (old : ReadyNames (astTables r))
    (live : lhs.toNat < r.ast.exprs.items.size)
    (run : Lowered (RecordedOperand e xs) 0 xs r lhs [] u last) :
    BinaryResult e l 0 last u ∧
    (∀ v id, BinaryResult e l 0 id v → v = u ∧ id = last) ∧
    (∃ tree : Parsed p, Stored (astTables u) tree last ∧ tree.grouped ∧ tree.order = xs) ∧
    ∀ later, Grows (astTables u) later → "<=" ∈ xs.map Site.word → "+%" ∈ xs.map Site.word →
      ∃ le add tree, OperatorIds (storedNames later.names) (some (le,add)) ∧
        ParsedRows (later.exprs.items.map astRow) le add tree last ∧ tree.grouped ∧ tree.order = xs := by
  have sound := recorded_sound e xs
  have actual := binary_exact plain read (fun _ _ _ _ h => h.1) run sound ⟨[],rfl⟩ start
  obtain ⟨_,tree,row,shape,_,order⟩ := parsed_tree (run_sound run sound ⟨[],rfl⟩ start).1 old live
  exact ⟨actual,fun _ _ other => (binary_unique other actual).symm,⟨tree,row,shape,order⟩,
    fun _ growth cmp sum => lowered_operators sound start old live run growth cmp sum⟩

end Vesper.ArenaCorrespondence
