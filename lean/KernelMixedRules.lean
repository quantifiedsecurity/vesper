import CertificateTheory
import KernelMixedWire

namespace Vesper.Kernel.Mixed
open CertificateTheory

-- Supply exactly the declarations in the external ground query. Ground
-- function symbols in this family have no datatype constructor properties.
def theory (q : Query) : CertificateTheory.Query where
  node i := q.nodes[i]?.map fun n => ⟨false, n.symbol, n.children⟩
  atom i := match q.atoms[i]? with
    | some a => match atomKind a.kind with
      | some .equality => .eq a.left a.right
      | some .integer => .le (Row.normalize ⟨a.coefficients, a.bound⟩)
      | _ => .prop
    | none => .prop
  integerColumn i := q.termColumns[i]?.join

def unpack (w : Nat) : Literal := (w / 2 - 1, w % 2 == 0)
def pack (l : Literal) : Nat := 2 * (l.1 + 1) + (if l.2 then 0 else 1)

theorem unpack_pack (l : Literal) : unpack (pack l) = l := by
  rcases l with ⟨i,p⟩
  cases p <;> simp [pack, unpack] <;> omega

private structure Fact (q : CertificateTheory.Query) (c : List Literal) where
  a : Nat
  b : Nat
  proof : EqProof q c a b

private def Fact.oriented (f : Fact q c) (a b : Nat) : Option (PLift (EqProof q c a b)) :=
  if ha : f.a = a then
    if hb : f.b = b then some ⟨ha ▸ hb ▸ f.proof⟩ else none
  else none

private def earlier (fs : Array (Fact q c)) (a b : Nat) : Option (PLift (EqProof q c a b)) := do
  if h : a = b then return ⟨h ▸ EqProof.refl _⟩
  for f in fs do
    if let some p := f.oriented a b then return p
    if let some p := f.oriented b a then return ⟨p.down.symm⟩
  none

private theorem allArgs {q c} {as bs : List Nat} (n : as.length = bs.length)
    (proofs : ∀ p ∈ as.zip bs, EqProof q c p.1 p.2) :
    ∀ i (ha : i < as.length) (hb : i < bs.length), EqProof q c as[i] bs[i] := by
  intro i ha hb
  have mem := List.getElem_mem (l := as.zip bs) (n := i) (by simpa [n] using hb)
  simpa [List.getElem_zip] using proofs _ mem

private def collectArgs (fs : Array (Fact q c)) :
    (pairs : List (Nat × Nat)) → Option (PLift (∀ p ∈ pairs, EqProof q c p.1 p.2))
  | [] => some ⟨by simp⟩
  | p :: ps => do
    let head ← earlier fs p.1 p.2
    let tail ← collectArgs fs ps
    return ⟨by
      intro k hk
      rcases List.mem_cons.mp hk with rfl | h
      · exact head.down
      · exact tail.down k h⟩

private inductive EqualityStep where
  | refl | assumption | symm | trans | congr

private def equalityStep : Nat → Option EqualityStep
  | 0 => some .refl
  | 1 => some .assumption
  | 2 => some .symm
  | 3 => some .trans
  | 4 => some .congr
  | _ => none

private def step (q : CertificateTheory.Query) (c : List Literal)
    (fs : Array (Fact q c)) (rule a b x y : Nat) : Option (PLift (EqProof q c a b)) := do
  match ← equalityStep rule with
  | .refl =>
    if h : a = b then return ⟨h ▸ EqProof.refl _⟩ else none
  | .assumption =>
    let premise ← (c.filter fun l => !l.2)[x]?
    if h : q.atom premise.1 = .eq a b ∧ (premise.1,false) ∈ c then
      return ⟨.assumeAtom h.1 h.2⟩ else none
  | .symm =>
    let f ← fs[x]?
    let p ← f.oriented b a
    return ⟨p.down.symm⟩
  | .trans =>
    let f ← fs[x]?
    let g ← fs[y]?
    let p ← f.oriented a f.b
    let r ← g.oriented f.b b
    return ⟨p.down.trans r.down⟩
  | .congr =>
    match ha : q.node a, hb : q.node b with
    | some ⟨ka,sa,as⟩, some ⟨kb,sb,bs⟩ =>
      if h : ka = kb ∧ sa = sb ∧ as.length = bs.length then
        let p ← collectArgs fs (as.zip bs)
        return ⟨.congr ha (h.1 ▸ h.2.1 ▸ hb) h.2.2 (allArgs h.2.2 p.down)⟩
      else none
    | _, _ => none

private def equalityRule (q : CertificateTheory.Query) (l : EqualityLemma) :
    Option (PLift (CheckedRule q (l.clause.map unpack))) := do
  let c := l.clause.map unpack
  let n := l.rules.size
  guard ([l.left.size, l.right.size, l.refA.size, l.refB.size].all (· == n))
  let mut fs := #[]
  for i in [:n] do
    let a ← l.left[i]?
    let b ← l.right[i]?
    let p ← step q c fs (← l.rules[i]?) a b (← l.refA[i]?) (← l.refB[i]?)
    fs := fs.push ⟨a,b,p.down⟩
  let last ← fs.back?
  let [goal] := c.filter (·.2) | none
  if h : q.atom goal.1 = .eq last.a last.b ∧ (goal.1,true) ∈ c then
    return ⟨.equality h.1 h.2 last.proof⟩ else none

private def integerRule (q : CertificateTheory.Query) (l : IntegerLemma) :
    Option (PLift (CheckedRule q (l.clause.map unpack))) := do
  let c := l.clause.map unpack
  let rows := c.filterMap (selectedRow q)
  guard (rows.length == c.length)
  if h : checkInteger rows l.weights l.divisors then
    return ⟨.integer (fun _ hr => List.mem_filterMap.mp hr) h⟩ else none

structure Addition (q : CertificateTheory.Query) where
  clause : List Literal
  justified : CheckedRule q clause

def orderedRules (q : CertificateTheory.Query) (e : Evidence) : Option (List (Addition q)) :=
  e.order.mapM fun (kind, i) => do
    match ← atomKind kind with
    | .equality =>
      let l ← e.equalities[i]?
      let p ← equalityRule q l
      return ⟨l.clause.map unpack, p.down⟩
    | .integer =>
      let l ← e.integers[i]?
      let p ← integerRule q l
      return ⟨l.clause.map unpack, p.down⟩
    | _ => none

def linkRules (q : CertificateTheory.Query) (l : Mixed.Link) : Option (List (Addition q)) := do
  let .eq a b := q.atom l.equality | none
  let x ← q.integerColumn a
  let y ← q.integerColumn b
  if h : q.atom l.equality = .eq a b ∧ q.integerColumn a = some x ∧ q.integerColumn b = some y ∧
         q.atom l.forward = .le (difference x y) ∧ q.atom l.reverse = .le (difference y x) then
    let link : CertificateTheory.Link q l.equality l.forward l.reverse :=
      ⟨a,b,x,y,h.1,h.2.1,h.2.2.1,h.2.2.2.1,h.2.2.2.2⟩
    return [⟨_, .forward link⟩, ⟨_, .reverse link⟩, ⟨_, .join link⟩]
  else none

end Vesper.Kernel.Mixed
