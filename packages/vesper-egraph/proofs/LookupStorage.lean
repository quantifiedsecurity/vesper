namespace Lookup.Vesper.InternerProof

abbrev Expressions := Arena ExprNode

theorem allocate_exact {α : Type} (a : Arena α) (x : α) :
    «Arena::alloc» a x =
      if a.items.size.toUInt64 ≥ 4294967295 then (⟨4294967295⟩, a)
      else (⟨n32 a.items.size.toUInt64⟩, ⟨a.items.push x⟩) := by
  simp only [«Arena::alloc», «$block_Arena::alloc_0», at_capacity, «$block_at_capacity_0», Id.run, pure, decide_eq_true_eq]
  split <;> rfl

theorem read_expr_exact (a : Expressions) (i : UInt32) :
    read_expr a i = a.items[i.toNat]?.getD ⟨0,0,0,0,0,0,0,0⟩ := by
  simp only [read_expr, «$block_read_expr_0», «Arena::get_or», «$block_Arena::get_or_0»,
    idx_from_raw, «$block_idx_from_raw_0», Id.run]
  have same : (UInt64.ofInt (Int.ofNat i.toNat)).toNat = i.toNat := wide_exact _
  simp only [pure, same]
  cases a.items[i.toNat]? <;> rfl

theorem narrow_wide (x : UInt32) : n32 (w x) = x := by
  have cast : w (n32 (w x)) = w x := narrow_back _ (by rw [wide_exact]; exact x.toNat_lt)
  apply UInt32.toNat_inj.mp
  rw [← wide_exact, cast, wide_exact]

def makeNode (k : UInt8) (s e x l r : UInt32) : ExprNode :=
  ⟨k,s,e,x,l,r,4294967295,4294967295⟩

theorem store_expr_exact (a : Expressions) (k : UInt8) (s e : UInt64) (x l r : UInt32)
    (width : a.items.size < 2^64) :
    store_expr a k s e x l r =
      if a.items.size ≥ 4294967295 then (4294967295, a)
      else (a.items.size.toUInt32, ⟨a.items.push (makeNode k (n32 s) (n32 e) x l r)⟩) := by
  have sz : a.items.size.toUInt64.toNat = a.items.size := Nat.mod_eq_of_lt width
  change (let (i, t) := «Arena::alloc» a (makeNode k (n32 s) (n32 e) x l r); («Idx::raw» i, t)) = _
  rw [allocate_exact]
  have guard : a.items.size.toUInt64 ≥ 4294967295 ↔ a.items.size ≥ 4294967295 := by
    rw [ge_iff_le, UInt64.le_iff_toNat_le, sz]
    rfl
  by_cases lt : a.items.size ≥ 4294967295
  · rw [ite_eq_left (guard.mpr lt), ite_eq_left lt]
    rfl
  · rw [ite_eq_right (mt guard.mp lt), ite_eq_right lt]
    have cast : n32 a.items.size.toUInt64 = a.items.size.toUInt32 := by
      have bound : a.items.size < 2^32 := by omega
      have eq : w (n32 a.items.size.toUInt64) = a.items.size.toUInt64 := narrow_back _ (by omega)
      apply UInt32.toNat_inj.mp
      rw [← wide_exact, eq, sz]
      exact (Nat.mod_eq_of_lt bound).symm
    rw [cast]
    rfl

structure ParseTable where
  source : String
  table : Tokens
  classify : Bool
  profile : UInt8
  limit : UInt64
  diagnostics : UInt64
  diags : Diags
  syms : UInt64
  depth : UInt64
  map : Array UInt32
  pass : Complete source.toUTF8.data profile classify limit diagnostics table
  fits : source.toUTF8.data.size < 2^32
  ceiling : limit.toNat + 1 < 2^32

/-- A source occurrence at the next significant row. The token kind,
operator identifier and parse decision are computed, not premises. -/
structure Site (p : ParseTable) where
  before : String
  word : String
  after : String
  code : UInt8
  pos : UInt64
  i : UInt64
  offset : UInt64
  text : p.source = before ++ word ++ after
  arithmetic : ArithmeticToken word after code
  start : offset.toNat = before.toUTF8.data.size
  atRow : token_start p.table i = offset
  live : i.toNat + 1 < p.table.kind.size
  le : pos.toNat ≤ i.toNat
  gap : ∀ j, pos.toNat ≤ j → j < i.toNat → trivia_kind (token_kind p.table j.toUInt64) = true

variable {p : ParseTable}

def Site.view (s : Site p) : P :=
  { indexResult (parseInput p.source.toUTF8.data p.table p.diags p.syms p.diagnostics p.depth) with
    pos := s.pos }

def Site.choice (s : Site p) (m : UInt8) := binary_step (kind s.view) 0 m

def Site.call (s : Site p) (t : Interner) (id : UInt32) (u : Interner) :=
  SourceCall p.source s.view.t p.map (token_index s.view s.pos 0) t id u

theorem site_choice (s : Site p) (m : UInt8) :
    s.choice m = leftBinary (level s.code) m := by
  have fits := p.fits
  rw [s.text] at fits
  have op := operator_at _ _ _ _ _ s.start s.arithmetic fits
  rw [← s.text] at op
  have code := (completed_row op p.pass p.map s.i s.live s.atRow).1
  have witness : ArithmeticToken s.word s.after (token_kind p.table s.i) := by
    rw [code]
    exact s.arithmetic
  obtain ⟨aligned, empty, _⟩ := entered p.source.toUTF8.data p.classify
  have bound := (cursor_pass op p.pass aligned (by omega) (fun _ h _ => False.elim (by omega))).2.1
  have initial := (parser_input (fun _ _ q => ((),q)) p.source.toUTF8.data p.table p.diags
    p.syms p.diagnostics p.depth).1
  have hit : AtOperator p.table s.pos s.i :=
    ⟨s.le, by have := s.live; omega, s.gap, (parser_operator _ _ _ m witness).1⟩
  have choice := (indexed_dispatch initial (by have := p.ceiling; omega) hit s.word s.after m witness).2.2.2.2.1
  rw [code] at choice
  exact choice

theorem site_register (s : Site p) {t : Interner} {prior : List String} (reg : Registered t prior)
    (count : t.hashes.size + 1 < 2^32) (width : t.text.toUTF8.data.size + 2 < 2^64) :
    (∃ id u, s.call t id u) ∧
    ∀ id u, s.call t id u → Added t [s.word] u ∧ Named u s.word.toUTF8.data id := by
  have fits := p.fits
  have run := p.pass
  rw [s.text] at fits run
  obtain ⟨_, _, _, _, _, _, _, location, _, id, u, call, _⟩ := completed_dispatch reg
    s.before s.word s.after s.offset s.code s.start s.arithmetic fits run p.ceiling p.map
    s.pos s.i s.live s.atRow s.le s.gap count width p.diags p.syms p.depth 0
  rw [← s.text] at location call
  refine ⟨⟨id,u,call⟩, ?_⟩
  intro j v actual
  have size : s.word.toUTF8.data.size = 2 := by
    rcases s.arithmetic with ⟨word,_⟩ | ⟨word,_⟩ <;> rw [word] <;> rfl
  have before : s.before.toUTF8.data.size < 2^32 := by
    change (s.before ++ s.word ++ s.after).utf8ByteSize < 2^32 at fits
    rw [String.utf8ByteSize_append, String.utf8ByteSize_append] at fits
    change s.before.utf8ByteSize < 2^32
    omega
  apply call_history reg actual s.before s.word s.after s.text _ (by omega) count (by omega)
  rw [size, ← s.start, Nat.toUInt64, UInt64.ofNat_add, UInt64.ofNat_toNat]
  exact location

structure Tables where
  exprs : Expressions
  names : Interner

def Tables.size (t : Tables) := t.exprs.items.size
def Tables.node (t : Tables) (i : UInt32) := read_expr t.exprs i

/-- The frame needed from other lowering branches. They may add arbitrary
rows and symbols, but must preserve earlier expression rows. -/
structure Grows (t u : Tables) : Prop where
  size : t.size ≤ u.size
  earlier : ∀ i : UInt32, i.toNat < t.size → u.node i = t.node i
  interner : ∃ words, Added t.names words u.names

theorem grows_trans {t u v : Tables} (a : Grows t u) (b : Grows u v) : Grows t v := by
  obtain ⟨xs, hx⟩ := a.interner
  obtain ⟨ys, hy⟩ := b.interner
  refine ⟨Nat.le_trans a.size b.size, ?_, _, added_append hx hy⟩
  exact fun i h => (b.earlier i (Nat.lt_of_lt_of_le h a.size)).trans (a.earlier i h)

def ReadyNames (t : Tables) := ∃ words, Registered t.names words

theorem grows_registered {t u : Tables} (old : ReadyNames t) (frame : Grows t u) :
    ReadyNames u ∧ ∀ q id, Named t.names q id → Named u.names q id := by
  obtain ⟨prior, reg⟩ := old
  obtain ⟨more, calls⟩ := frame.interner
  exact ⟨⟨prior ++ more, registered_history reg calls⟩, (added_exact reg.1 calls).2.1⟩

def appendBinary (t : Tables) (k : UInt8) (op lhs rhs : UInt32) : UInt32 × Tables :=
  let result := store_expr t.exprs k (w (t.node lhs).start) (w (t.node rhs).end) op lhs rhs
  (result.1, ⟨result.2,t.names⟩)

theorem append_binary_exact (t : Tables) (k : UInt8) (op lhs rhs : UInt32)
    (available : t.size < 4294967295) :
    let (id, u) := appendBinary t k op lhs rhs
    Grows t u ∧ u.names = t.names ∧ id.toNat = t.size ∧ u.size = t.size + 1 ∧
    u.node id = makeNode k (t.node lhs).start (t.node rhs).end op lhs rhs := by
  unfold appendBinary
  have capacity : t.exprs.items.size < 4294967295 := available
  rw [store_expr_exact _ _ _ _ _ _ _ (by omega), ite_eq_right (by omega), narrow_wide, narrow_wide]
  have cast : t.exprs.items.size.toUInt32.toNat = t.exprs.items.size := Nat.mod_eq_of_lt (by omega)
  simp only [Tables.node, Tables.size, Array.size_push]
  refine ⟨⟨by simp [Tables.size], ?_, ⟨[], .done _⟩⟩, trivial, cast, trivial, ?_⟩
  · intro i h
    simp only [Tables.size] at h
    simp only [Tables.node, read_expr_exact, Array.getElem?_push, ite_eq_right (Nat.ne_of_lt h)]
  · rw [read_expr_exact, cast, Array.getElem?_push, ite_eq_left rfl]
    rfl

theorem append_binary_full (t : Tables) (k : UInt8) (op lhs rhs : UInt32)
    (full : 4294967295 ≤ t.size) (width : t.size < 2^64) :
    appendBinary t k op lhs rhs = (4294967295,t) := by
  unfold appendBinary
  rw [store_expr_exact _ _ _ _ _ _ _ width, ite_eq_left (show t.exprs.items.size ≥ 4294967295 from full)]

inductive Parsed (p : ParseTable) where
  | atom (id : UInt32)
  | branch (left : Parsed p) (op : Site p) (right : Parsed p)

def Parsed.order : Parsed p → List (Site p)
  | .atom _ => []
  | .branch l s r => l.order ++ s :: r.order

def Parsed.power : Parsed p → Nat
  | .atom _ => 256
  | .branch _ s _ => (level s.code).toNat

/-- Weak inequality on the left and strict inequality on the right
express left associativity, in particular for repeated operators. -/
def Parsed.grouped : Parsed p → Prop
  | .atom _ => True
  | .branch l s r => l.grouped ∧ r.grouped ∧
    (level s.code).toNat ≤ l.power ∧ (level s.code).toNat < r.power

inductive Stored (t : Tables) : Parsed p → UInt32 → Prop
  | atom {id : UInt32} (live : id.toNat < t.size) : Stored t (.atom id) id
  | branch {id l r : UInt32} {x y : Parsed p} {s : Site p} (op : UInt32)
      (live : id.toNat < t.size) (left : l.toNat < id.toNat) (right : r.toNat < id.toNat)
      (name : Named t.names s.word.toUTF8.data op)
      (row : t.node id = makeNode 11 (t.node l).start (t.node r).end op l r)
      (first : Stored t x l) (second : Stored t y r) : Stored t (.branch x s y) id

theorem stored_live {t : Tables} {x : Parsed p} {id : UInt32} (st : Stored t x id) :
    id.toNat < t.size := by
  cases st <;> assumption

theorem stored_grows {t u : Tables} {x : Parsed p} {id : UInt32} (st : Stored t x id)
    (old : ReadyNames t) (frame : Grows t u) : Stored u x id := by
  induction st with
  | atom live => exact .atom (Nat.lt_of_lt_of_le live frame.size)
  | branch op live left right name row _ _ ihl ihr =>
    refine .branch op (Nat.lt_of_lt_of_le live frame.size) left right
      ((grows_registered old frame).2 _ _ name) ?_ ihl ihr
    rw [frame.earlier _ live, frame.earlier _ (Nat.lt_trans left live),
      frame.earlier _ (Nat.lt_trans right live), row]

def Stops (m : UInt8) : List (Site p) → Prop
  | [] => True
  | s::_ => (s.choice m).enabled = false

def Above (x : Parsed p) : List (Site p) → Prop
  | [] => True
  | s::_ => (level s.code).toNat ≤ x.power

theorem enabled_exact (s : Site p) (m : UInt8) :
    (s.choice m).enabled = decide (m.toNat ≤ (level s.code).toNat) ∧
    (s.choice m).next_min.toNat = (level s.code).toNat + 1 ∧
    (s.choice m).node_kind = 11 ∧ (s.choice m).right_expr = false ∧
    (s.choice m).cast = false ∧ (s.choice m).option_operator = false ∧
    (s.choice m).wrapping = false ∧ (s.choice m).assignment = false := by
  rw [site_choice]
  simp only [leftBinary, UInt8.le_iff_toNat_le, true_and]
  unfold level
  split <;> decide

theorem stopped_binding (s : Site p) (m : UInt8) (x y : Parsed p) (xs : List (Site p))
    (stop : Stops (s.choice m).next_min xs) : Above (.branch x s y) xs := by
  cases xs with
  | nil => trivial
  | cons next tail =>
    simp only [Stops, (enabled_exact next _).1, (enabled_exact s _).2.1,
      decide_eq_false_iff_not] at stop
    exact (show (level next.code).toNat ≤ (level s.code).toNat from by omega)

/-- Successful ordinary iterations of the lowering loop after the first
operand. The head of the list is a witnessed token, or the list ends
at the enclosing delimiter. Other operand parsers are arbitrary
extensions. The two recursive premises are the tighter right parse
and the continuation at the original threshold respectively. -/
inductive Iterations (p : ParseTable) :
    UInt8 → List (Site p) → Tables → UInt32 → List (Site p) → Tables → UInt32 → Prop
  | finish {m xs t lhs} (stop : Stops m xs) : Iterations p m xs t lhs xs t lhs
  | more {m : UInt8} {s : Site p} {xs ys zs : List (Site p)}
      {t u v w z : Tables} {registered : Interner} {lhs op first rhs parent final : UInt32}
      (enabled : (s.choice m).enabled = true)
      (count : t.names.hashes.size + 1 < 2^32)
      (width : t.names.text.toUTF8.data.size + 2 < 2^64)
      (call : s.call t.names op registered)
      (operand : Grows { t with names := registered } u)
      (live : first.toNat < u.size)
      (recursive : Iterations p (s.choice m).next_min xs u first ys v rhs)
      (capacity : v.size < 4294967295)
      (store : appendBinary v (s.choice m).node_kind op lhs rhs = (parent,w))
      (continued : Iterations p m ys w parent zs z final) :
      Iterations p m (s::xs) t lhs zs z final

theorem iteration_tree {m : UInt8} {xs ys : List (Site p)}
    {t u : Tables} {first last : UInt32} (steps : Iterations p m xs t first ys u last)
    (old : ReadyNames t) {x : Parsed p} (stored : Stored t x first)
    (grouped : x.grouped) (min : m.toNat ≤ x.power) (above : Above x xs) :
    Grows t u ∧ Stops m ys ∧ ∃ y : Parsed p, Stored u y last ∧
      y.grouped ∧ m.toNat ≤ y.power ∧ x.order ++ xs = y.order ++ ys := by
  induction steps generalizing x with
  | finish stop =>
    exact ⟨⟨Nat.le_refl _, fun _ _ => rfl, ⟨[], .done _⟩⟩, stop, x, stored, grouped, min, rfl⟩
  | @more m s xs ys zs t u v w z registered lhs op first rhs parent final
      enabled count width call operand live recursive capacity store continued recur loop =>
    obtain ⟨prior, reg⟩ := old
    obtain ⟨added, named⟩ := (site_register s reg count width).2 op registered call
    have start : Grows t { t with names := registered } :=
      ⟨Nat.le_refl _, fun _ _ => rfl, ⟨_, added⟩⟩
    have old : ReadyNames t := ⟨prior,reg⟩
    have middle := grows_trans start operand
    have floor (q : UInt8) : q.toNat ≤ (Parsed.atom (p := p) first).power :=
      Nat.le_of_lt q.toNat_lt
    have atom : Above (Parsed.atom first) xs := by
      cases xs with
      | nil => trivial
      | cons next _ => exact floor (level next.code)
    obtain ⟨after, stopped, y, right, valid, tighter, order⟩ :=
      recur (grows_registered old middle).1 (.atom live) trivial (floor _) atom
    have grow := grows_trans middle after
    have left := stored_grows stored old grow
    have entry := grows_registered old grow
    have exactOp := (grows_registered (grows_registered old start).1 (grows_trans operand after)).2 _ _ named
    obtain ⟨on, threshold, tag, _⟩ := enabled_exact s m
    rw [on, decide_eq_true_eq] at enabled
    rw [threshold] at tighter
    rw [tag] at store
    have fresh := append_binary_exact v 11 op lhs rhs capacity
    rw [store] at fresh
    obtain ⟨frame, names, index, size, node⟩ := fresh
    have parentRow : Stored w (.branch x s y) parent := by
      have l := stored_live left
      have r := stored_live right
      refine .branch op (by omega) (by omega) (by omega) ?_ ?_
        (stored_grows left entry.1 frame) (stored_grows right entry.1 frame)
      · rw [names]
        exact exactOp
      · rw [node, frame.earlier _ l, frame.earlier _ r]
    obtain ⟨endFrame, stop, tree, kept, good, bound, suffix⟩ :=
      loop (grows_registered entry.1 frame).1 parentRow ⟨grouped,valid,above,tighter⟩
        enabled (stopped_binding s m x y ys stopped)
    refine ⟨grows_trans (grows_trans grow frame) endFrame, stop, tree, kept, good, bound, ?_⟩
    simp only [Parsed.order, List.nil_append, List.append_assoc, List.cons_append] at order suffix
    rw [← suffix, order]

theorem parsed_tree {m : UInt8} {xs : List (Site p)} {t u : Tables} {first last : UInt32}
    (steps : Iterations p m xs t first [] u last) (old : ReadyNames t) (live : first.toNat < t.size) :
    Grows t u ∧ ∃ tree : Parsed p, Stored u tree last ∧ tree.grouped ∧
      m.toNat ≤ tree.power ∧ tree.order = xs := by
  have floor (q : UInt8) : q.toNat ≤ (Parsed.atom (p := p) first).power :=
    Nat.le_of_lt q.toNat_lt
  have above : Above (Parsed.atom first) xs := by
    cases xs with
    | nil => trivial
    | cons next _ => exact floor (level next.code)
  obtain ⟨frame, _, tree, row, shape, bound, order⟩ :=
    iteration_tree steps old (.atom live) trivial (floor _) above
  exact ⟨frame, tree, row, shape, bound, by simpa [Parsed.order] using order.symm⟩

theorem stored_words {t : Tables} {tree : Parsed p} {id : UInt32}
    (row : Stored t tree id) (word : String) (present : word ∈ tree.order.map Site.word) :
    ∃ op, Named t.names word.toUTF8.data op := by
  induction row with
  | atom => simp [Parsed.order] at present
  | branch op _ _ _ name _ _ _ left right =>
    simp only [Parsed.order, List.map_append, List.map_cons, List.mem_append, List.mem_cons] at present
    rcases present with inLeft | same | inRight
    · exact left inLeft
    · rw [same]
      exact ⟨op,name⟩
    · exact right inRight

end Lookup.Vesper.InternerProof
