import KernelTheoryRefutation
import CertificateTheory
import KernelReceiptFrame
import Lean.Data.Json.FromToJson.Basic

/- Independent replay of vesper-cert/datatype_receipt. Each successful merge
   carries an EqProof in the *external* query, so success of the Vesper
   checker is never a premise of the replay theorem. -/
namespace Vesper.Kernel.Datatype
open CertificateTheory

private def maxTerms := 128
private def maxFields := 1024
private def maxAtoms := 256
private def maxLemmas := 256

structure NodeInput where
  symbol : Nat
  sort : Nat
  constructor : Bool
  children : List Nat
deriving Lean.FromJson

structure Equality where
  left : Nat
  right : Nat
deriving Lean.FromJson

structure Query where
  clauses : List (List Nat)
  nodes : Array NodeInput
  atoms : Array Equality
deriving Lean.FromJson

def fromJson (j : Lean.Json) : Except String Query := Lean.fromJson? j

def theory (q : Query) : CertificateTheory.Query where
  node i := q.nodes[i]?.map fun n => ⟨n.constructor,n.symbol,n.children⟩
  atom i := match q.atoms[i]? with
    | some a => .eq a.left a.right
    | none => .prop
  integerColumn _ := none

private def shape (q : Query) : Bool := Id.run do
  unless 0 < q.nodes.size && q.nodes.size ≤ maxTerms && q.atoms.size ≤ maxAtoms do return false
  let mut fields := 0
  for i in [:q.nodes.size] do
    let some n := q.nodes[i]? | return false
    fields := fields + n.children.length
    unless fields ≤ maxFields && n.children.all (· < i) do return false
    for j in [:i] do
      let some m := q.nodes[j]? | return false
      if m.symbol == n.symbol then
        unless m.sort == n.sort && m.constructor == n.constructor &&
            m.children.map (fun k => q.nodes[k]?.map (·.sort)) ==
            n.children.map (fun k => q.nodes[k]?.map (·.sort)) do return false
  for atom in q.atoms do
    let some a := q.nodes[atom.left]? | return false
    let some b := q.nodes[atom.right]? | return false
    unless a.sort == b.sort do return false
  return true

private structure Rep (q : CertificateTheory.Query) (c : List Literal) (i : Nat) where
  id : Nat
  proof : EqProof q c i id

private abbrev Classes q c := (i : Nat) → Rep q c i

private def equal (db : Classes q c) (a b : Nat) : Option (PLift (EqProof q c a b)) :=
  let l := db a
  let r := db b
  if h : l.id = r.id then some ⟨l.proof.trans (h ▸ r.proof.symm)⟩ else none

private def join (db : Classes q c) (a b : Nat) (p : EqProof q c a b) : Classes q c :=
  let l := db a
  let r := db b
  fun i =>
    let old := db i
    if h : old.id = r.id then
      ⟨l.id, old.proof.trans (h ▸ r.proof.symm.trans (p.symm.trans l.proof))⟩
    else old

private def seed (q : CertificateTheory.Query) (c : List Literal) : Option (Classes q c) := do
  let mut db : Classes q c := fun i => ⟨i,.refl i⟩
  for l in c do
    if !l.2 then
      match he : q.atom l.1 with
      | .eq a b =>
        if mem : (l.1,false) ∈ c then db := join db a b (.assumeAtom he mem) else failure
      | _ => failure
  return db

-- Array positions are checked rather than defaulted. In particular one missing
-- constructor argument cannot be witnessed by the default term zero.
private def congruentArgs (db : Classes q c) (xs ys : List Nat) :
    Option (PLift (∀ i (hx : i < xs.length) (hy : i < ys.length), EqProof q c xs[i] ys[i])) := do
  if ok : ∀ i : Fin xs.length, (ys[i.val]?.map (fun y => (db y).id)) = some (db xs[i.val]).id then
    return ⟨by
      intro i hx hy
      have e := ok ⟨i,hx⟩
      simp only [List.getElem?_eq_getElem hy, Option.map_some, Option.some.injEq] at e
      exact (db xs[i]).proof.trans (e ▸ (db ys[i]).proof.symm)⟩
  else none

private inductive Step
  | cong (a b : Nat)
  | project (a b field : Nat)

private def applyStep (db : Classes q c) : Step → Option (Classes q c)
  | .cong a b => do
    match hl : q.node a, hr : q.node b with
    | some ⟨ka,sa,xs⟩, some ⟨kb,sb,ys⟩ =>
      guard ((db a).id != (db b).id)
      if h : ka = kb ∧ sa = sb ∧ xs.length = ys.length then
        let args ← congruentArgs db xs ys
        return join db a b (.congr hl (h.1 ▸ h.2.1 ▸ hr) h.2.2 args.down)
      else none
    | _, _ => none
  | .project a b i => do
    match hl : q.node a, hr : q.node b with
    | some ⟨true,sa,xs⟩, some ⟨true,sb,ys⟩ =>
      if h : sa = sb then
        let p ← equal db a b
        match hx : xs[i]?, hy : ys[i]? with
        | some x, some y =>
          guard ((db x).id != (db y).id)
          return join db x y (.project hl (h ▸ hr) hx hy p.down)
        | _, _ => none
      else none
    | _, _ => none

private abbrev Edge := Nat × Nat
private def stepDown (db : Classes q c) (edge : Edge) (next : Nat) :
    Option (PLift (Descends q c edge.1 next)) := do
  match hn : q.node edge.1 with
  | some ⟨true,_s,xs⟩ =>
    match hx : xs[edge.2]? with
    | some x =>
      let p ← equal db x next
      return ⟨.child hn (List.mem_of_getElem? hx) p.down⟩
    | none => none
  | _ => none

private def pathDown (db : Classes q c) (target : Nat) (first : Edge) :
    List Edge → Option (PLift (Descends q c first.1 target))
  | [] => stepDown db first target
  | e::rest => do
    let h ← stepDown db first e.1
    let t ← pathDown db target e rest
    return ⟨.trans h.down t.down⟩

private inductive Clash
  | distinct (a b : Nat)
  | neg (atom : Nat)
  | cycle (path : List Edge)

private def checkClash (db : Classes q c) : Clash → Option (PLift (CheckedRule q c))
  | .distinct a b => do
    match hl : q.node a, hr : q.node b with
    | some ⟨true,s,_xs⟩, some ⟨true,t,_ys⟩ =>
      if h : s ≠ t then return ⟨.distinct hl hr h (← equal db a b).down⟩ else none
    | _, _ => none
  | .neg i => do
    match ha : q.atom i with
    | .eq a b =>
      if h : (i,true) ∈ c then return ⟨.equality ha h (← equal db a b).down⟩ else none
    | _ => none
  | .cycle (e::es) => do return ⟨.cycle (← pathDown db e.1 e es).down⟩
  | .cycle [] => none

private abbrev Reader := StateT Nat Option
private def word (bytes : ByteArray) : Reader Nat := do
  let pos ← get
  let n ← liftM (Frame.readWord bytes pos)
  set (pos + Frame.wordBytes)
  return n

private def readStep (b : ByteArray) : Reader Step := do
  match ← word b with
  | 0 => return .cong (← word b) (← word b)
  | 1 => return .project (← word b) (← word b) (← word b)
  | _ => failure

private def readClash (b : ByteArray) (terms : Nat) : Reader Clash := do
  match ← word b with
  | 0 => return .distinct (← word b) (← word b)
  | 1 => return .neg (← word b)
  | 2 =>
    let n ← word b
    guard (0 < n && n ≤ terms)
    let mut path := []
    for _ in [:n] do path := (← word b, ← word b)::path
    return .cycle path.reverse
  | _ => failure

private structure Addition (q : CertificateTheory.Query) where
  clause : List Literal
  proof : CheckedRule q clause

private def readLemma (q : Query) (b : ByteArray) : Reader (Addition (theory q)) := do
  let mut bits := []
  for i in [:q.atoms.size] do
    let pos ← get
    let bit ← liftM b[pos]?
    set (pos+1)
    guard (bit ≤ 1)
    bits := (i,bit == 0)::bits
  let c := bits.reverse
  let mut db ← liftM (seed (theory q) c)
  let n ← word b
  guard (n < q.nodes.size)
  for _ in [:n] do db ← liftM (applyStep db (← readStep b))
  let clash ← readClash b q.nodes.size
  let p ← liftM (checkClash db clash)
  return ⟨c,p.down⟩

private def readEvidence (q : Query) (b : ByteArray) : Reader (List (Addition (theory q)) × ByteArray) := do
  guard (b.size ≤ Frame.maxBytes && shape q)
  let n ← word b
  guard (n ≤ maxLemmas)
  let mut additions := []
  for _ in [:n] do additions := (← readLemma q b)::additions
  return (additions.reverse, b.extract (← get) b.size)


def Valid (q : Query) : Prop :=
  ∀ m : Model (theory q), ¬ ∀ c ∈ q.clauses, ∃ w ∈ c, assignment m (w/2-1) != (w%2 == 1)

def check (q : Query) (p : ByteArray) : Bool :=
  match (readEvidence q p).run' 0 with
  | none => false
  | some (derived, proof) =>
    LRAT.acceptsClauses (q.clauses ++ (derived.map (·.clause)).map TheoryRefutation.wireClause) proof

theorem check_sound {q p} (h : check q p = true) : Valid q := by
  unfold check at h
  split at h <;> try contradiction
  apply TheoryRefutation.theory_refutation h
  intro c hc
  obtain ⟨step,_,rfl⟩ := List.mem_map.mp hc
  exact step.proof

-- Witnesses use indices into a finite, topologically ordered table of ground
-- constructors. Unique constructor/argument tuples make index equality
-- structural equality, including for shared and recursively typed subterms.
structure Signature where
  symbol : Nat
  sort : Nat
  fields : List Nat
deriving Lean.FromJson

structure GroundNode where
  symbol : Nat
  children : List Nat
deriving DecidableEq

structure Witness where
  ground : Array GroundNode
  values : Array Nat

private def maxGroundNodes := 256

private def readWitness (q : Query) (b : ByteArray) : Reader Witness := do
  let count ← word b
  guard (count ≤ maxGroundNodes && q.nodes.size ≤ maxTerms)
  let mut ground := #[]
  let mut fields := 0
  for _ in [:count] do
    let symbol ← word b
    let arity ← word b
    fields := fields + arity
    guard (fields ≤ maxFields)
    let mut children := #[]
    for _ in [:arity] do children := children.push (← word b)
    ground := ground.push ⟨symbol, children.toList⟩
  let mut values := #[]
  for _ in [:q.nodes.size] do values := values.push (← word b)
  guard ((← get) == b.size)
  return ⟨ground, values⟩

private def signature (decls : List Signature) (k : Nat) :=
  decls.find? (fun d => d.symbol == k)

private def sortOf (decls : List Signature) (w : Witness) (i : Nat) : Option Nat := do
  return (← signature decls (← w.ground[i]?).symbol).sort

private def wellTypedGround (decls : List Signature) (w : Witness) (i : Fin w.ground.size) : Bool :=
  let n := w.ground[i]
  match signature decls n.symbol with
  | none => false
  | some d => n.children.all (· < i.val) &&
      n.children.map (sortOf decls w) == d.fields.map some

private def interprets (q : Query) (decls : List Signature) (w : Witness) (i : Fin q.nodes.size) : Bool :=
  let n := q.nodes[i]
  match w.values[i.val]? with
  | none => false
  | some v => sortOf decls w v == some n.sort &&
    if n.constructor then w.ground[v]? == some ⟨n.symbol, n.children.map (fun j => w.values[j]?.getD w.ground.size)⟩
    else n.children.isEmpty && (List.finRange q.nodes.size).all fun j =>
      q.nodes[j].symbol != n.symbol || w.values[i.val]? == w.values[j.val]?

private def holdsLiteral (q : Query) (w : Witness) (lit : Nat) : Bool := Id.run do
  if lit < 2 then return false
  let some a := q.atoms[lit / 2 - 1]? | return false
  let some x := w.values[a.left]? | return false
  let some y := w.values[a.right]? | return false
  return (x == y) != (lit % 2 == 1)

/-- A finite assignment inhabits the independently supplied source sorts and
satisfies all the caller's premise clauses. The declaration table, the term
graph and the clauses are all outside the witness. -/
def InhabitedQuery (q : Query) (decls : List Signature) : Prop :=
  ∃ w : Witness, w.values.size = q.nodes.size ∧ w.ground.toList.Nodup ∧
    (∀ i, wellTypedGround decls w i = true) ∧ (∀ i, interprets q decls w i = true) ∧
    ∀ c ∈ q.clauses, ∃ l ∈ c, holdsLiteral q w l = true

def checkWitness (q : Query) (decls : List Signature) (b : ByteArray) : Bool :=
  shape q && decls.length ≤ maxFields && (decls.map (·.symbol)).Nodup &&
  match (readWitness q b).run' 0 with
  | none => false
  | some w => w.values.size == q.nodes.size && w.ground.toList.Nodup &&
      (List.finRange w.ground.size).all (wellTypedGround decls w) &&
      (List.finRange q.nodes.size).all (interprets q decls w) &&
      q.clauses.all (fun c => c.any (holdsLiteral q w))

theorem checkWitness_sound {q ds b} (h : checkWitness q ds b = true) : InhabitedQuery q ds := by
  simp only [checkWitness, Bool.and_eq_true] at h
  have ok := h.2
  cases hd : (readWitness q b).run' 0 with
  | none => simp only [hd, Bool.false_eq_true] at ok
  | some w =>
    simp only [hd, Bool.and_eq_true, beq_iff_eq, decide_eq_true_eq, List.all_eq_true,
      List.any_eq_true, List.mem_finRange, forall_const] at ok
    exact ⟨w, ok.1.1.1.1, ok.1.1.1.2, ok.1.1.2, ok.1.2, ok.2⟩

/-- Free values built from the externally supplied signatures, with field
sorts checked in declaration order. -/
inductive HasSort (ds : List Signature) : Nat → Value → Prop where
  | constructor {d : Signature} {args : List Value} (declared : d ∈ ds)
      (arity : args.length = d.fields.length)
      (fields : ∀ i (ha : i < args.length) (hs : i < d.fields.length),
        HasSort ds d.fields[i] args[i]) :
      HasSort ds d.sort (.data d.symbol args)

-- Expand each shared ground node to a finite constructor tree. Out-of-range
-- indices and forward edges have a total default, excluded by the checks.
private noncomputable def expand (w : Witness) (i : Nat) : Value :=
  match w.ground[i]? with
  | none => .integer 0
  | some n => .data n.symbol (n.children.map fun j =>
      if _h : j < i then expand w j else .integer 0)
termination_by i

private abbrev Typed (ds : List Signature) (w : Witness) :=
  ∀ i, wellTypedGround ds w i = true

private theorem typedNode {ds w} (ok : Typed ds w) (i : Nat) (hi : i < w.ground.size) :
    ∃ d ∈ ds, signature ds w.ground[i].symbol = some d ∧
      d.symbol = w.ground[i].symbol ∧
      (∀ j ∈ w.ground[i].children, j < i) ∧
      w.ground[i].children.map (sortOf ds w) = d.fields.map some := by
  have h := ok ⟨i,hi⟩
  unfold wellTypedGround at h
  dsimp only at h
  split at h <;> try contradiction
  rename_i d sig
  unfold signature at sig
  have hs := List.find?_some sig
  refine ⟨d, List.mem_of_find?_eq_some sig, sig, eq_of_beq hs, ?_⟩
  simpa [List.all_eq_true] using h

private theorem expandNode {ds w} (ok : Typed ds w) (i : Nat) (hi : i < w.ground.size) :
    expand w i = .data w.ground[i].symbol (w.ground[i].children.map (expand w)) := by
  obtain ⟨_, _, _, _, prev, _⟩ := typedNode ok i hi
  rw [expand, Array.getElem?_eq_getElem hi]
  apply congrArg (Value.data w.ground[i].symbol)
  exact List.map_congr_left fun j hj => dite_eq_left (prev j hj)

private theorem sortedValue {ds w} (ok : Typed ds w) {i s : Nat}
    (found : sortOf ds w i = some s) : HasSort ds s (expand w i) := by
  induction i using Nat.strongRecOn generalizing s with
  | ind i ih =>
    have hi : i < w.ground.size := by
      apply Classical.byContradiction; intro h
      simp [sortOf, Array.getElem?_eq_none (Nat.le_of_not_gt h)] at found
    obtain ⟨d, mem, sig, symbol, prev, fields⟩ := typedNode ok i hi
    have sortEq : d.sort = s := by simpa [sortOf, hi, sig] using found
    have arity : w.ground[i].children.length = d.fields.length := by
      simpa using congrArg List.length fields
    rw [expandNode ok i hi, ← symbol, ← sortEq]
    refine .constructor mem (by simpa using arity) ?_
    intro k hk hs
    have hchild : k < w.ground[i].children.length := by simpa using hk
    rw [List.getElem_map]
    apply ih _ (prev _ (List.getElem_mem hchild))
    have nth := congrArg (fun l => l[k]?) fields
    simpa [List.getElem?_eq_getElem hchild, List.getElem?_eq_getElem hs] using nth

-- Unique rows imply unique trees, even with sharing. Index disequality
-- therefore suffices for negative equality literals.
private theorem expand_injective {ds w} (ok : Typed ds w) (unique : w.ground.toList.Nodup)
    {i j : Nat} (hi : i < w.ground.size) (hj : j < w.ground.size)
    (same : expand w i = expand w j) : i = j := by
  induction i using Nat.strongRecOn generalizing j with
  | ind i ih =>
    rw [expandNode ok i hi, expandNode ok j hj] at same
    obtain ⟨symbol, fields⟩ := Value.data.inj same
    obtain ⟨_, _, _, _, prev, _⟩ := typedNode ok i hi
    obtain ⟨_, _, _, _, prev', _⟩ := typedNode ok j hj
    have children : w.ground[i].children = w.ground[j].children := by
      apply List.ext_getElem (by simpa using congrArg List.length fields)
      intro k hx hy
      have sameChild := congrArg (fun l => l[k]?) fields
      exact ih _ (prev _ (List.getElem_mem hx)) (Nat.lt_trans (prev _ (List.getElem_mem hx)) hi)
        (Nat.lt_trans (prev' _ (List.getElem_mem hy)) hj)
        (by simpa [List.getElem?_eq_getElem hx, List.getElem?_eq_getElem hy] using sameChild)
    apply (unique.getElem_inj (hi := by simpa using hi) (hj := by simpa using hj)).mp
    rw [Array.getElem_toList, Array.getElem_toList]
    exact (show ∀ a b : GroundNode, a.symbol = b.symbol → a.children = b.children → a = b
      from by rintro ⟨_,_⟩ ⟨_,_⟩ rfl rfl; rfl) _ _ symbol children


private abbrev Interpreted (q : Query) (ds : List Signature) (w : Witness) :=
  ∀ i, interprets q ds w i = true

private noncomputable def index (w : Witness) (i : Nat) : Nat := w.values[i]?.getD w.ground.size

private theorem index_sorted {q ds w} (ok : Interpreted q ds w) (i : Fin q.nodes.size) :
    sortOf ds w (index w i) = some q.nodes[i].sort := by
  have h := ok i
  unfold interprets at h
  split at h <;> try contradiction
  rename_i v found
  simpa [index, found] using (Bool.and_eq_true_iff.mp h).1

private theorem index_bound {q ds w} (ok : Interpreted q ds w) (i : Fin q.nodes.size) :
    index w i < w.ground.size := by
  have h := index_sorted ok i
  apply Classical.byContradiction; intro out
  simp [sortOf, Array.getElem?_eq_none (Nat.le_of_not_gt out)] at h

-- Every uninterpreted node in a witness is nullary. Choose one occurrence
-- of each symbol and use its value for all occurrences.
private noncomputable def symbolValue (q : Query) (w : Witness) (symbol : Nat) : Value := by
  classical
  exact if h : ∃ i : Fin q.nodes.size, q.nodes[i].symbol = symbol then
    expand w (index w h.choose)
  else .integer 0

private theorem interpretNode {q ds w} (typed : Typed ds w) (ok : Interpreted q ds w)
    (i : Fin q.nodes.size) :
    expand w (index w i) =
      (if q.nodes[i].constructor then Value.data else fun s _ => symbolValue q w s)
        q.nodes[i].symbol (q.nodes[i].children.map (expand w ∘ index w)) := by
  have h := ok i
  unfold interprets at h
  split at h <;> try contradiction
  rename_i v found
  have valid := (Bool.and_eq_true_iff.mp h).2
  split at valid
  next ctor =>
    have bound := index_bound ok i
    have idx : index w i = v := by simp [index, found]
    rw [idx] at bound
    have row := eq_of_beq valid
    rw [Array.getElem?_eq_getElem bound, Option.some.injEq] at row
    rw [idx, expandNode typed _ bound, row, ite_eq_left ctor]
    simp [List.map_map, index, Function.comp_def]
  next free =>
    have witness : ∃ j : Fin q.nodes.size, q.nodes[j].symbol = q.nodes[i].symbol := ⟨i,rfl⟩
    have same := List.all_eq_true.mp (Bool.and_eq_true_iff.mp valid).2
      witness.choose (List.mem_finRange _)
    have eq : w.values[i.val]? = w.values[witness.choose.val]? := by
      rw [witness.choose_spec] at same
      simpa using same
    rw [ite_eq_right free, symbolValue, dite_eq_left witness]
    simp [index, eq]

private noncomputable def asModel {q ds w} (typed : Typed ds w) (ok : Interpreted q ds w) :
    Model (theory q) where
  val := expand w ∘ index w
  fnValue s _ := symbolValue q w s
  point _ := 0
  bits _ := false
  interpret := by
    intro i n entry
    obtain ⟨node, hn, rfl⟩ := Option.map_eq_some_iff.mp entry
    obtain ⟨hi, rfl⟩ := Array.getElem_of_getElem? hn
    exact interpretNode typed ok ⟨i, hi⟩
  shared := by intro i col h; contradiction


private theorem modelsLiteral {q ds w} (typed : Typed ds w) (ok : Interpreted q ds w)
    (unique : w.ground.toList.Nodup) (size : w.values.size = q.nodes.size)
    {lit : Nat} (holds : holdsLiteral q w lit = true) :
    assignment (asModel typed ok) (lit / 2 - 1) != (lit % 2 == 1) := by
  unfold holdsLiteral at holds
  simp only [Id.run] at holds
  split at holds <;> try contradiction
  split at holds <;> try contradiction
  rename_i a atom
  split at holds <;> try contradiction
  rename_i x hx
  split at holds <;> try contradiction
  rename_i y hy
  have l : a.left < q.nodes.size := size ▸ (Array.getElem_of_getElem? hx).choose
  have r : a.right < q.nodes.size := size ▸ (Array.getElem_of_getElem? hy).choose
  have iff : expand w (index w a.left) = expand w (index w a.right) ↔ x = y := by
    have e : index w a.left = index w a.right ↔ x = y := by simp [index, hx, hy]
    exact ⟨fun h => e.mp (expand_injective typed unique (index_bound ok ⟨_,l⟩)
      (index_bound ok ⟨_,r⟩) h), fun h => congrArg _ (e.mpr h)⟩
  change ((x == y) != (lit % 2 == 1)) = true at holds
  simpa [assignment, theory, atom, asModel, iff, Bool.beq_eq_decide_eq] using holds

/-- Turn the checked wire table into a model of the same free-constructor
theory used by refutations. Every node receives a value of its declared
sort, and each original clause holds under structural value equality. -/
theorem InhabitedQuery.model {q ds} (h : InhabitedQuery q ds) :
    ∃ m : Model (theory q),
      (∀ i : Fin q.nodes.size, HasSort ds q.nodes[i].sort (m.val i)) ∧
      ∀ c ∈ q.clauses, ∃ lit ∈ c, assignment m (lit / 2 - 1) != (lit % 2 == 1) := by
  obtain ⟨w, size, unique, typed, ok, clauses⟩ := h
  refine ⟨asModel typed ok, fun i => sortedValue typed (index_sorted ok i), ?_⟩
  intro c hc
  obtain ⟨lit, mem, holds⟩ := clauses c hc
  exact ⟨lit, mem, modelsLiteral typed ok unique size holds⟩

/-- No proof payload can refute a query with a checked ground witness. -/
theorem checkWitness_excludes_refutation {q ds b} (h : checkWitness q ds b = true)
    (proof : ByteArray) : check q proof = false := by
  obtain ⟨m, _, sat⟩ := (checkWitness_sound h).model
  exact Bool.eq_false_iff.mpr fun accepted => check_sound accepted m sat


end Vesper.Kernel.Datatype
