namespace Lookup.Vesper.InternerProof

variable {p : ParseTable}

/-- The parser remains on the core path. Empty input means the
current token is an enclosing delimiter, at every binding power. -/
def AtInput (l : L) (xs : List (Site p)) : Prop :=
  l.p.surface = false ∧ l.p.ev.size < 2^64 ∧
  match xs with
  | [] => ∀ m, (binary_step (ast_kind l) 0 m).enabled = false
  | s::_ => BoundSite s l

def ReadsOperator (s : Site p) (l : L) (op : UInt32) (r : L) : Prop :=
  ∃ u names, AstBump l s.i u ∧ SourceCall u.text u.p.t u.symmap s.i u.ast.names op names ∧
    r = { u with ast.names := names }

def emitNode (v : L) (k : UInt8) (op lhs rhs : UInt32) : UInt32 × L :=
  let row := store_expr v.ast.exprs k (espan_start v lhs) (espan_end v rhs) op lhs rhs
  (row.1,{ v with ast.exprs := row.2 })

theorem bump_unique {l u v : L} {i : UInt64} (one : AstBump l i u) (two : AstBump l i v) :
    u = v := by
  let base : Synchronizer := fun _ z => ((),z)
  exact (Prod.mk.inj (settles_unique _ (one base).2 (two base).2)).2

theorem operator_call {s : Site p} {l : L} (atSite : BoundSite s l)
    (events : l.p.ev.size < 2^64) {r : L} {op : UInt32} (read : ReadsOperator s l op r) :
    s.call l.ast.names op r.ast.names ∧ r.ast.exprs = l.ast.exprs ∧
    r.pos = s.i+1 ∧ r.last = s.offset+2 ∧ r.p = l.p := by
  obtain ⟨u,names,step,reg,rfl⟩ := read
  obtain ⟨v,other,pos,last,table,ast,text,map,_⟩ := lower_bump s l atSite events
  have eq := bump_unique step other
  subst v
  obtain ⟨index,same,_⟩ := site_index s
  rw [ast,text,map,table,atSite.source,atSite.map,atSite.table] at reg
  refine ⟨?_, ?_, pos, last, table⟩
  · simpa only [Site.call,index,same] using reg
  · change u.ast.exprs = _
    rw [ast]

theorem operator_total {s : Site p} {l : L} (atSite : BoundSite s l)
    (events : l.p.ev.size < 2^64) (old : ReadyNames (astTables l))
    (count : l.ast.names.hashes.size + 1 < 2^32) (width : l.ast.names.text.toUTF8.data.size + 2 < 2^64) :
    ∃ op r, ReadsOperator s l op r := by
  obtain ⟨u,step,_,_,table,ast,text,map,_⟩ := lower_bump s l atSite events
  obtain ⟨_,reg⟩ := old
  obtain ⟨op,names,call⟩ := (site_register s reg count width).1
  obtain ⟨index,same,_⟩ := site_index s
  refine ⟨op,_,u,names,step,?_,rfl⟩
  rw [ast,text,map,table,atSite.source,atSite.map,atSite.table]
  simpa only [Site.call,index,same,astTables] using call

theorem emit_frame {v w : L} {k : UInt8} {op lhs rhs id : UInt32}
    (write : emitNode v k op lhs rhs = (id,w)) :
    appendBinary (astTables v) k op lhs rhs = (id,astTables w) ∧
    ∀ xs : List (Site p), AtInput v xs → AtInput w xs := by
  obtain ⟨rfl,rfl⟩ := Prod.mk.inj write
  refine ⟨(ast_append _ _ _ _ _).symm, ?_⟩
  intro xs valid
  cases xs with
  | nil => exact valid
  | cons s _ =>
    obtain ⟨core,size,bound⟩ := valid
    have h : BoundSite s v := bound
    exact ⟨core,size,show BoundSite s _ from
      ⟨h.cursor,h.table,h.rank,h.sig,h.count,h.source,h.map⟩⟩

abbrev Operand (p : ParseTable) := Site p → L → UInt32 → L → Prop

def Ordinary (step : BinaryStep) :=
  step.right_expr = false ∧ step.cast = false ∧ step.option_operator = false ∧
  step.wrapping = false ∧ step.assignment = false

/-- A successful execution of the core binary loop. Initial operands
come from the parameter parser. Operator tests, consumption, registration,
recursive entry, and storage use the emitted lowering operations. -/
inductive Lowered (atom : Operand p) :
    UInt8 → List (Site p) → L → UInt32 → List (Site p) → L → UInt32 → Prop
  | stop {m xs l lhs} (disabled : (binary_step (ast_kind l) 0 m).enabled = false) :
      Lowered atom m xs l lhs xs l lhs
  | take {m : UInt8} {s : Site p} {xs ys zs : List (Site p)}
      {l r u v w z : L} {lhs op first rhs parent final : UInt32}
      (enabled : (binary_step (ast_kind l) 0 m).enabled = true)
      (ordinary : Ordinary (binary_step (ast_kind l) 0 m))
      (count : l.ast.names.hashes.size + 1 < 2^32)
      (width : l.ast.names.text.toUTF8.data.size + 2 < 2^64)
      (read : ReadsOperator s l op r) (operand : atom s r first u)
      (path : Lowered atom (binary_step (ast_kind l) 0 m).next_min xs u first ys v rhs)
      (capacity : v.ast.exprs.items.size < 4294967295)
      (built : emitNode v (binary_step (ast_kind l) 0 m).node_kind op lhs rhs = (parent,w))
      (tail : Lowered atom m ys w parent zs z final) :
      Lowered atom m (s::xs) l lhs zs z final

/-- The contract required of a successful primary operand. It can
change the lowering state, including the interner and arenas, provided
it retains earlier rows, returns a live child and finds the next site. -/
def OperandSound (atom : Operand p) (all : List (Site p)) :=
  ∀ s xs, (s::xs).IsSuffix all → ∀ (l : L) op r id u, AtInput l (s::xs) →
    ReadsOperator s l op r → atom s r id u →
      Grows (astTables r) (astTables u) ∧ id.toNat < (astTables u).size ∧ AtInput u xs

theorem run_sound {atom : Operand p} {all xs ys : List (Site p)}
    {l u : L} {lhs last : UInt32} {m : UInt8}
    (steps : Lowered atom m xs l lhs ys u last)
    (operands : OperandSound atom all) (within : xs.IsSuffix all) (start : AtInput l xs) :
    Iterations p m xs (astTables l) lhs ys (astTables u) last ∧
    ys.IsSuffix xs ∧ AtInput u ys ∧ Stops m ys := by
  induction steps with
  | @stop m xs l lhs disabled =>
    have stopped : Stops m xs := by
      cases xs with
      | nil => trivial
      | cons s xs =>
        rw [(lower_site s l start.2.2 m).2.2] at disabled
        exact disabled
    exact ⟨.finish stopped,⟨[],rfl⟩,start,stopped⟩
  | @take m s xs ys zs l r u v w z lhs op first rhs parent final
      enabled ordinary count width read operand path capacity built tail recur loop =>
    have choice := (lower_site s l start.2.2 m).2.2
    rw [choice] at enabled built recur
    obtain ⟨call,keep,_⟩ := operator_call start.2.2 start.2.1 read
    obtain ⟨frame,live,next⟩ := operands s xs within l op r first u start read operand
    have same : astTables r = {astTables l with names := r.ast.names} := by
      unfold astTables
      rw [keep]
    rw [same] at frame
    have sub : xs.IsSuffix (s::xs) := ⟨[s],rfl⟩
    obtain ⟨right,rest,after,_⟩ := recur (sub.trans within) next
    obtain ⟨write,preserve⟩ := emit_frame (p := p) built
    obtain ⟨continuation,endRest,finish,done⟩ := loop (rest.trans (sub.trans within)) (preserve ys after)
    exact ⟨.more enabled count width call frame live right capacity write continuation,
      endRest.trans (rest.trans sub),finish,done⟩

/-- Upper bounds for the work of parsing a single operand, exclusive
of its preceding operator and the pending binary write. -/
structure Cost where
  rows : Nat
  names : Nat
  bytes : Nat

def totalCost (cost : Site p → Cost) : List (Site p) → Cost
  | [] => ⟨0,0,0⟩
  | s::xs =>
    let tail := totalCost cost xs
    ⟨(cost s).rows + 1 + tail.rows, (cost s).names + 1 + tail.names,
      (cost s).bytes + 2 + tail.bytes⟩

structure SpaceFor (t : Tables) (q : Cost) (pending : Nat) : Prop where
  rows : t.size + q.rows + pending ≤ 4294967295
  names : t.names.hashes.size + q.names < 2^32
  bytes : t.names.text.toUTF8.data.size + q.bytes < 2^64

structure Spent (t u : Tables) (q : Cost) : Prop where
  rows : u.size ≤ t.size + q.rows
  names : u.names.hashes.size ≤ t.names.hashes.size + q.names
  bytes : u.names.text.toUTF8.data.size ≤ t.names.text.toUTF8.data.size + q.bytes

def OperandProgress (atom : Operand p) (cost : Site p → Cost) (all : List (Site p)) :=
  ∀ s xs, (s::xs).IsSuffix all → ∀ (l : L) op r, AtInput l (s::xs) →
    ReadsOperator s l op r → ReadyNames (astTables r) → SpaceFor (astTables r) (cost s) 0 →
    ∃ id u, atom s r id u ∧ Spent (astTables r) (astTables u) (cost s)

theorem single_cost {t u : Interner} {s : String} (active : Active t) (run : Added t [s] u) :
    u.hashes.size ≤ t.hashes.size + 1 ∧
    u.text.toUTF8.data.size ≤ t.text.toUTF8.data.size + s.toUTF8.data.size := by
  cases run with
  | step count small width actual tail =>
    cases tail
    obtain ⟨id, v, generated, _, _, symbols, bytes, _⟩ := intern_exact t s active count small width
    let b := _root_.Vesper.ArenaCorrespondence.emptyBase
    let g : Growth := ⟨fun _ _ _ x => ((),x), fun _ _ _ _ x => ((),x)⟩
    have same := (Prod.mk.inj (settles_unique _ (actual b g).1 (generated b g).1)).2
    rw [same]
    exact ⟨symbols,bytes⟩

theorem operator_cost {s : Site p} {l r : L} {op : UInt32} (atSite : BoundSite s l)
    (events : l.p.ev.size < 2^64) (old : ReadyNames (astTables l))
    (count : l.ast.names.hashes.size + 1 < 2^32) (width : l.ast.names.text.toUTF8.data.size + 2 < 2^64)
    (read : ReadsOperator s l op r) :
    ReadyNames (astTables r) ∧ Spent (astTables l) (astTables r) ⟨0,1,2⟩ := by
  obtain ⟨prior,reg⟩ := old
  obtain ⟨call, unchanged,_⟩ := operator_call atSite events read
  have added := ((site_register s reg count width).2 _ _ call).1
  obtain ⟨names,text⟩ := single_cost reg.1 added
  have bytes : s.word.toUTF8.data.size = 2 := by
    rcases s.arithmetic with ⟨word,_⟩ | ⟨word,_⟩ <;> rw [word] <;> rfl
  rw [bytes] at text
  exact ⟨⟨_,registered_history reg added⟩, by simp [Tables.size,astTables,unchanged], names,text⟩

theorem space_split {t r : Tables} {s : Site p} {xs : List (Site p)}
    {cost : Site p → Cost} {pending : Nat}
    (room : SpaceFor t (totalCost cost (s::xs)) pending) (op : Spent t r ⟨0,1,2⟩) :
    SpaceFor r (cost s) 0 ∧
    ∀ u, Spent r u (cost s) → SpaceFor u (totalCost cost xs) (pending+1) := by
  obtain ⟨a,b,c⟩ := room
  obtain ⟨ra,rb,rc⟩ := op
  simp only [totalCost] at a b c
  dsimp only at ra rb rc
  refine ⟨⟨by omega,by omega,by omega⟩, ?_⟩
  rintro u ⟨ua,ub,uc⟩
  exact ⟨by omega,by omega,by omega⟩

theorem space_emit {v : L} {q : Cost} {pending : Nat}
    (room : SpaceFor (astTables v) q (pending+1)) (k : UInt8) (op lhs rhs : UInt32) :
    let next := emitNode v k op lhs rhs
    v.ast.exprs.items.size < 4294967295 ∧ next.1.toNat < (astTables next.2).size ∧
    (astTables next.2).names = (astTables v).names ∧ SpaceFor (astTables next.2) q pending := by
  have cap : (astTables v).size < 4294967295 := by have := room.rows; omega
  have grew := append_binary_exact (astTables v) k op lhs rhs cap
  rw [← ast_append] at grew
  obtain ⟨_,names,id,size,_⟩ := grew
  intro next
  change next.1.toNat = _ at id
  change (astTables next.2).size = _ at size
  change (astTables next.2).names = _ at names
  have rows := room.rows
  refine ⟨cap,by omega,names,by omega,?_,?_⟩
  · rw [names]
    exact room.names
  · rw [names]
    exact room.bytes

/-- At most one recursive call plus a continuation per consumed
operator. Both receive a strictly shorter suffix. Pending right operands
reserve their parent rows, so successful deeper calls cannot exhaust
the enclosing allocation. -/
theorem run_progress {atom : Operand p} {all : List (Site p)} {cost : Site p → Cost}
    (operands : OperandSound atom all) (available : OperandProgress atom cost all)
    (n : Nat) (xs : List (Site p)) (within : xs.IsSuffix all) (limit : xs.length ≤ n)
    (l : L) (lhs : UInt32) (m : UInt8) (pending : Nat)
    (start : AtInput l xs) (old : ReadyNames (astTables l))
    (room : SpaceFor (astTables l) (totalCost cost xs) pending) :
    ∃ ys u last, Lowered atom m xs l lhs ys u last ∧
      ReadyNames (astTables u) ∧ SpaceFor (astTables u) (totalCost cost ys) pending := by
  induction n generalizing xs l lhs m pending with
  | zero =>
    have eq := List.eq_nil_of_length_eq_zero (Nat.eq_zero_of_le_zero limit)
    subst xs
    have endInput : ∀ power, (binary_step (ast_kind l) 0 power).enabled = false := start.2.2
    exact ⟨[],l,lhs,.stop (endInput m),old,room⟩
  | succ n ih =>
    cases xs with
    | nil =>
      have endInput : ∀ power, (binary_step (ast_kind l) 0 power).enabled = false := start.2.2
      exact ⟨[],l,lhs,.stop (endInput m),old,room⟩
    | cons s xs =>
      have branch := (lower_site s l start.2.2 m).2.2
      cases enabled : (binary_step (ast_kind l) 0 m).enabled with
      | false => exact ⟨_,_,_,.stop enabled,old,room⟩
      | true =>
        have count : l.ast.names.hashes.size + 1 < 2^32 := by
          have enough := room.names
          simp only [totalCost, astTables] at enough
          omega
        have width : l.ast.names.text.toUTF8.data.size + 2 < 2^64 := by
          have enough := room.bytes
          simp only [totalCost, astTables] at enough
          omega
        obtain ⟨op,r,read⟩ := operator_total start.2.2 start.2.1 old count width
        obtain ⟨reg,used⟩ := operator_cost start.2.2 start.2.1 old count width read
        obtain ⟨firstRoom,tailRoom⟩ := space_split room used
        obtain ⟨first,u,parsed,charge⟩ := available s xs within l op r start read reg firstRoom
        obtain ⟨growth,_,next⟩ := operands s xs within l op r first u start read parsed
        have suffix : xs.IsSuffix all := (show xs.IsSuffix (s::xs) from ⟨[s],rfl⟩).trans within
        have short : xs.length ≤ n := Nat.le_of_succ_le_succ limit
        let step := binary_step (ast_kind l) 0 m
        have ordinary : Ordinary step := by
          rw [show step = s.choice m from branch]
          exact (enabled_exact s m).2.2.2
        obtain ⟨ys,v,rhs,right,rightNames,before⟩ := ih xs suffix short u first step.next_min (pending+1)
          next (grows_registered reg growth).1 (tailRoom _ charge)
        obtain ⟨_,rest,after,_⟩ := run_sound right operands suffix next
        let built := emitNode v step.node_kind op lhs rhs
        obtain ⟨capacity,_,names,free⟩ := space_emit before step.node_kind op lhs rhs
        have namesReady : ReadyNames (astTables built.2) := by
          change (astTables built.2).names = _ at names
          unfold ReadyNames
          rw [names]
          exact rightNames
        have write : emitNode v step.node_kind op lhs rhs = (built.1,built.2) := rfl
        have aligned := (emit_frame write).2 ys after
        obtain ⟨zs,z,final,tail,ready,space⟩ := ih ys (rest.trans suffix)
          (Nat.le_trans rest.length_le short) built.2 built.1 m pending aligned namesReady free
        exact ⟨zs,z,final,.take enabled ordinary count width read parsed right capacity write tail,ready,space⟩

theorem root_progress {atom : Operand p} {xs : List (Site p)} {cost : Site p → Cost}
    (operands : OperandSound atom xs) (available : OperandProgress atom cost xs)
    (l : L) (lhs : UInt32) (start : AtInput l xs) (old : ReadyNames (astTables l))
    (room : SpaceFor (astTables l) (totalCost cost xs) 0) :
    ∃ u last, Lowered atom 0 xs l lhs [] u last := by
  obtain ⟨ys,u,last,run,_⟩ := run_progress operands available xs.length xs ⟨[],rfl⟩
    (Nat.le_refl _) l lhs 0 0 start old room
  have stop := (run_sound run operands ⟨[],rfl⟩ start).2.2.2
  cases ys with
  | nil => exact ⟨u,last,run⟩
  | cons s ys =>
    simp only [Stops, (enabled_exact s 0).1, UInt8.toNat_zero, Nat.zero_le, decide_true] at stop
    contradiction

theorem call_unique {source : String} {t : Tokens} {map : Array UInt32}
    {i : UInt64} {names x y : Interner} {a b : UInt32}
    (one : SourceCall source t map i names a x) (two : SourceCall source t map i names b y) :
    a = b ∧ x = y := by
  obtain ⟨lo,hi,s,first,slice,reg⟩ := one
  obtain ⟨left,right,r,second,other,again⟩ := two
  obtain ⟨rfl,rfl⟩ := TokenName.TokenSourceRange.inj (first.symm.trans second)
  have eq : s = r := Option.some.inj (slice.2.2.2.2.symm.trans other.2.2.2.2)
  subst r
  let init := _root_.Vesper.ArenaCorrespondence.emptyBase
  let g : Growth := ⟨fun _ _ _ w => ((),w), fun _ _ _ _ w => ((),w)⟩
  exact Prod.mk.inj (settles_unique _ (reg init g).1 (again init g).1)

theorem reads_unique {s : Site p} {l r v : L} {i j : UInt32}
    (one : ReadsOperator s l i r) (two : ReadsOperator s l j v) :
    i = j ∧ r = v := by
  obtain ⟨u,names,first,registered,rfl⟩ := one
  obtain ⟨w,other,second,again,rfl⟩ := two
  have eq := bump_unique first second
  subst w
  obtain ⟨rfl,rfl⟩ := call_unique registered again
  exact ⟨rfl,rfl⟩

def DeterministicOperand (atom : Operand p) :=
  ∀ s r i u j v, atom s r i u → atom s r j v → i = j ∧ u = v

theorem run_unique {atom : Operand p} {xs ys zs : List (Site p)}
    {l u v : L} {lhs a b : UInt32} {m : UInt8}
    (determined : DeterministicOperand atom)
    (one : Lowered atom m xs l lhs ys u a) (two : Lowered atom m xs l lhs zs v b) :
    ys = zs ∧ u = v ∧ a = b := by
  induction one generalizing zs v b with
  | stop disabled =>
    cases two with
    | stop => exact ⟨rfl,rfl,rfl⟩
    | take enabled => rw [disabled] at enabled; contradiction
  | take enabled _ _ _ read operand _ _ write _ inner tail =>
    cases two with
    | stop disabled => rw [disabled] at enabled; contradiction
    | take _ _ _ _ read' operand' next _ write' rest =>
      obtain ⟨rfl,rfl⟩ := reads_unique read read'
      obtain ⟨rfl,rfl⟩ := determined _ _ _ _ _ _ operand operand'
      obtain ⟨rfl,rfl,rfl⟩ := inner next
      obtain ⟨rfl,rfl⟩ := Prod.mk.inj (write.symm.trans write')
      exact tail rest

end Lookup.Vesper.InternerProof

namespace Vesper.ArenaCorrespondence
open _root_.Lookup.Vesper.InternerProof

theorem lowered_operators {p : ParseTable} {atom : Operand p}
    {xs : List (Site p)} {l u : Lookup.Vesper.L} {lhs last : UInt32} {m : UInt8}
    (operands : OperandSound atom xs) (start : AtInput l xs) (old : ReadyNames (astTables l))
    (live : lhs.toNat < l.ast.exprs.items.size) (run : Lowered atom m xs l lhs [] u last)
    {later : Tables} (frame : Grows (astTables u) later)
    (cmp : "<=" ∈ xs.map Site.word) (sum : "+%" ∈ xs.map Site.word) :
    ∃ le add tree, OperatorIds (storedNames later.names) (some (le,add)) ∧
      ParsedRows (later.exprs.items.map astRow) le add tree last ∧ tree.grouped ∧ tree.order = xs :=
  parsed_operators (run_sound run operands ⟨[],rfl⟩ start).1 old live frame cmp sum

theorem lowering_total {p : ParseTable} {atom : Operand p} {xs : List (Site p)} {cost : Site p → Cost}
    (operands : OperandSound atom xs) (available : OperandProgress atom cost xs)
    (determined : DeterministicOperand atom)
    (l : Lookup.Vesper.L) (lhs : UInt32) (start : AtInput l xs) (old : ReadyNames (astTables l))
    (room : SpaceFor (astTables l) (totalCost cost xs) 0) (live : lhs.toNat < l.ast.exprs.items.size) :
    ∃ u last, Lowered atom 0 xs l lhs [] u last ∧
      (∀ rest v id, Lowered atom 0 xs l lhs rest v id → rest = [] ∧ v = u ∧ id = last) ∧
      (∃ tree : Parsed p, Stored (astTables u) tree last ∧ tree.grouped ∧ tree.order = xs) ∧
      ∀ later, Grows (astTables u) later → "<=" ∈ xs.map Site.word → "+%" ∈ xs.map Site.word →
        ∃ le add tree, OperatorIds (storedNames later.names) (some (le,add)) ∧
          ParsedRows (later.exprs.items.map astRow) le add tree last ∧ tree.grouped ∧ tree.order = xs := by
  obtain ⟨u,last,run⟩ := root_progress operands available l lhs start old room
  obtain ⟨_,tree,row,shape,_,order⟩ := parsed_tree (run_sound run operands ⟨[],rfl⟩ start).1 old live
  exact ⟨u,last,run,fun _ _ _ other => run_unique determined other run,⟨tree,row,shape,order⟩,
    fun _ frame cmp sum => lowered_operators operands start old live run frame cmp sum⟩

end Vesper.ArenaCorrespondence
