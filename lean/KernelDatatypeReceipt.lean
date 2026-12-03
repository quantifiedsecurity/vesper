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

end Vesper.Kernel.Datatype
