import KernelLRAT
import ReceiptModel
import Lean.Data.Json

/-! Bind a word query's compressed Tseitin CNF to its original AND/inversion
graph and signed root. Dense cone variables are renamed back to source wires
before comparing every gate, the root unit and the optional known-false unit.
The optional small-support root rewrite is checked by partial evaluation. -/
namespace Vesper.Kernel.WordAIG

abbrev Lit := Nat × Bool
abbrev Gate := Lit × Lit
abbrev Assignment := Nat → Bool
abbrev Clause := List Lit

structure Query where
  inputs : Nat
  gates : Array Gate
  root : Lit
  reduced : Lit
  variables : Nat
  literals : Array UInt64
  offsets : Array UInt64
  deriving Repr

private def unpack (wire : Nat) : Lit := (wire / 2 - 1, wire % 2 == 0)
private def value (v : Assignment) (l : Lit) : Bool := v l.1 == l.2
private def neg (l : Lit) : Lit := (l.1, !l.2)
private def gate (q : Query) (i : Nat) : Gate := q.gates[i]?.getD default

/-- The receipt kernel stores a literal's polarity in its low bit. Toggling
that bit decodes to negation of the original literal. -/
theorem unpack_xor_one (wire : UInt64) :
    unpack (wire ^^^ 1).toNat = neg (unpack wire.toNat) := by
  have quotient : (wire ^^^ 1).toNat / 2 = wire.toNat / 2 := by
    rw [UInt64.toNat_xor]
    change (wire.toNat ^^^ 1) / 2 = _
    simp [Nat.xor_div_two]
  have flipped : (wire ^^^ 1).toNat % 2 = 1 ↔ wire.toNat % 2 = 0 := by
    rw [UInt64.toNat_xor]
    change (wire.toNat ^^^ 1) % 2 = 1 ↔ _
    rw [Nat.xor_mod_two_eq_one]
    omega
  have opposite : (wire ^^^ 1).toNat % 2 = 0 ↔ ¬wire.toNat % 2 = 0 := by omega
  simp only [unpack, neg, quotient, Bool.beq_eq_decide_eq, opposite, decide_not]

private def consistent (q : Query) (v : Assignment) : Prop :=
  ∀ i < q.gates.size, v (q.inputs + i) = (value v (gate q i).1 && value v (gate q i).2)

/-- Evaluate the original AIG from primary input bits alone. The total
out-of-range cases are unreachable for a well-formed query. -/
def evaluate (q : Query) (input : Assignment) (i : Nat) : Bool :=
  if i < q.inputs then input i else
    let g := gate q (i-q.inputs)
    let read := fun (l : Lit) =>
      (if _h : l.1 < i then evaluate q input l.1 else false) == l.2
    read g.1 && read g.2
termination_by i

def Valid (q : Query) (model : Bool) : Prop :=
  if model then ∃ input, value (evaluate q input) q.root = true
  else ∀ input, value (evaluate q input) q.root = false

private def maxNodes := 1048576
private def maxSupport := 8
private def valid (q : Query) : Bool :=
  q.inputs ≤ maxNodes && q.gates.size ≤ maxNodes &&
    q.root.1 < q.inputs + q.gates.size && q.reduced.1 < q.inputs + q.gates.size &&
    (List.range q.gates.size).all (fun i =>
      (gate q i).1.1 < q.inputs + i && (gate q i).2.1 < q.inputs + i)

private theorem priorGates (q : Query) (ok : valid q = true) (i : Nat) (hi : i < q.gates.size) :
    (gate q i).1.1 < q.inputs+i ∧ (gate q i).2.1 < q.inputs+i := by
  have row := List.all_eq_true.mp (Bool.and_eq_true_iff.mp ok).2 i (List.mem_range.mpr hi)
  simpa using row

private theorem evaluate_consistent (q : Query) (ok : valid q = true) (input : Assignment) :
    consistent q (evaluate q input) := by
  intro i hi
  obtain ⟨left,right⟩ := priorGates q ok i hi
  conv => lhs; rw [evaluate]
  simp [value, left, right, show ¬q.inputs+i < q.inputs by omega]

private theorem evaluate_unique (q : Query) (ok : valid q = true) (v : Assignment)
    (model : consistent q v) (i : Nat) (hi : i < q.inputs + q.gates.size) :
    evaluate q v i = v i := by
  induction i using Nat.strongRecOn with
  | ind i ih =>
    by_cases input : i < q.inputs
    · rw [evaluate]; simp [input]
    · let j := i-q.inputs
      have e : q.inputs+j = i := by dsimp [j]; omega
      have hj : j < q.gates.size := by omega
      have row := evaluate_consistent q ok v j hj
      have org := model j hj
      rw [e] at row org
      obtain ⟨x,y⟩ := priorGates q ok j hj
      rw [e] at x y
      simp [value, ih _ x (by omega), ih _ y (by omega)] at row
      exact row.trans org.symm

/- Read wires as natural numbers before bounded conversion. In particular,
wire zero and malformed forward references cannot designate input bit one. -/
private def words (j : Lean.Json) (name : String) : Except String (Array UInt64) := do
  let ns ← j.getObjValAs? (Array Nat) name
  ns.mapM fun n => if n < UInt64.size then pure n.toUInt64 else throw "word outside u64"

def fromJson (j : Lean.Json) : Except String Query := do
  let inputs ← j.getObjValAs? Nat "inputs"
  let left ← j.getObjValAs? (Array Nat) "left"
  let right ← j.getObjValAs? (Array Nat) "right"
  let root ← j.getObjValAs? Nat "root"
  let reduced ← j.getObjValAs? Nat "reducedRoot"
  unless left.size == right.size && left.size ≤ maxNodes && root ≥ 2 && reduced ≥ 2 do
    throw "invalid AIG roots or gate arrays"
  unless left.all (· ≥ 2) && right.all (· ≥ 2) do throw "AIG wire zero"
  let q : Query := ⟨inputs, (left.zip right).map (fun (a,b) => (unpack a, unpack b)),
    unpack root, unpack reduced, ← j.getObjValAs? Nat "variables",
    ← words j "literals", ← words j "offsets"⟩
  unless valid q do throw "invalid AIG dependency or root"
  return q

private def needed (q : Query) (roots : List Lit) (skipComplements : Bool) : Std.HashSet Nat :=
  (List.range q.gates.size).reverse.foldl (init := Std.HashSet.ofList (roots.map Prod.fst))
    fun used i =>
      let (x,y) := gate q i
      if used.contains (q.inputs+i) && !(skipComplements && x == neg y) then
        (used.insert x.1).insert y.1 else used

private def kept (q : Query) : Array Nat :=
  let used := needed q [q.reduced] false
  ((List.range q.gates.size).filter fun i => used.contains (q.inputs+i)).toArray

-- Each kept entry is an original gate index. Primary inputs retain their slots.
private def rename (q : Query) (ks : Array Nat) (i : Nat) : Nat :=
  if i < q.inputs then i else q.inputs + ks[i-q.inputs]?.getD q.gates.size

private def liftClauses (f : Nat → Nat) (cs : List Clause) : List Clause :=
  cs.map (List.map fun l => (f l.1, l.2))

private def gateClauses (q : Query) (i : Nat) : List Clause :=
  let z := q.inputs + i
  let (x,y) := gate q i
  [[(z,false), x], [(z,false), y], [(z,true), neg x, neg y]]

private def extra (q : Query) (ks : Array Nat) : List Clause :=
  match ks[0]? with
  | none => []
  | some i => if (gate q i).1 == neg (gate q i).2 then [[(q.inputs+i,false)]] else []

private def expected (q : Query) (ks : Array Nat) : List Clause :=
  ks.toList.flatMap (gateClauses q) ++ [[q.reduced]] ++ extra q ks

private def bound (q : Query) (ks : Array Nat) : Bool :=
  let cs := LRAT.clauses q.literals q.offsets
  q.variables == q.inputs + ks.size &&
    cs.all (fun c => c.all (fun l => l.1 < q.variables)) &&
    decide (liftClauses (rename q ks) cs = expected q ks)

private def satisfies (v : Assignment) (cs : List Clause) : Bool :=
  cs.all fun c => c.any (value v)

private theorem eval_lift (v : Assignment) (f : Nat → Nat) (cs : List Clause) :
    satisfies v (liftClauses f cs) = satisfies (v ∘ f) cs := by
  simp [satisfies, liftClauses, value, List.all_map, List.any_map, Function.comp_def]
  rfl

private theorem neg_value (v : Assignment) (l : Lit) : value v (neg l) = !value v l := by
  rcases l with ⟨i,pol⟩; cases pol <;> cases h : v i <;> simp [value, neg, h]

private theorem gate_sat (q : Query) (v : Assignment) (i : Nat) (hi : i < q.gates.size)
    (ok : consistent q v) : satisfies v (gateClauses q i) = true := by
  have z := ok i hi
  simp only [satisfies, gateClauses, List.all_cons, List.all_nil, List.any_cons,
    List.any_nil, Bool.or_false, Bool.and_true, neg_value]
  have zp : value v (q.inputs+i,true) = v (q.inputs+i) := by simp [value]
  have zn : value v (q.inputs+i,false) = !v (q.inputs+i) := by simp [value]
  rw [zp, zn, z]
  cases value v (gate q i).1 <;> cases value v (gate q i).2 <;> rfl

private theorem kept_index {q : Query} {i : Nat} (hi : i ∈ (kept q).toList) : i < q.gates.size := by
  simp [kept] at hi
  exact hi.1

private theorem expected_sat (q : Query) (v : Assignment) (ok : consistent q v)
    (root : value v q.reduced = true) : satisfies v (expected q (kept q)) = true := by
  have gates : satisfies v ((kept q).toList.flatMap (gateClauses q)) = true := by
    apply List.all_eq_true.mpr
    intro c member
    obtain ⟨i, hi, hc⟩ := List.mem_flatMap.mp member
    exact List.all_eq_true.mp (gate_sat q v i (kept_index hi) ok) c hc
  have also : satisfies v (extra q (kept q)) = true := by
    unfold extra
    split
    · rfl
    next i entry =>
      split
      next complement =>
        have hi := Array.mem_of_getElem? entry
        have row := ok i (kept_index (by simpa using hi))
        rw [eq_of_beq complement, neg_value] at row
        cases h : value v (gate q i).2 <;> simp_all [satisfies, value]
      · rfl
  simpa [expected, satisfies, List.all_append, gates, root] using
    (show satisfies v ((kept q).toList.flatMap (gateClauses q)) = true ∧
      satisfies v (extra q (kept q)) = true from ⟨gates,also⟩)

private abbrev Partial := Nat → Option Bool
private abbrev Table := Array (Option Bool)
private def agrees (q : Query) (v : Assignment) (table : Table) : Prop :=
  ∀ i b, table[i]?.join = some b → v (q.inputs+i) = b
private def extendsInput (v : Assignment) (fixed : Partial) : Prop :=
  ∀ i b, fixed i = some b → v i = b

private def readWire (q : Query) (fixed : Partial) (t : Table) (l : Lit) : Option Bool :=
  (if l.1 < q.inputs then fixed l.1 else t[l.1-q.inputs]?.join).map fun b => b == l.2

private theorem read_sound (q : Query) (v : Assignment) (fixed : Partial) (t : Table)
    (ha : extendsInput v fixed) (ht : agrees q v t) (l : Lit) (b : Bool)
    (h : readWire q fixed t l = some b) : value v l = b := by
  unfold readWire at h
  split at h
  · obtain ⟨x, hx, rfl⟩ := Option.map_eq_some_iff.mp h
    simp [value, ha _ _ hx]
  next big =>
    obtain ⟨x, hx, rfl⟩ := Option.map_eq_some_iff.mp h
    have p := ht _ _ hx
    rw [Nat.add_sub_of_le (by omega : q.inputs ≤ l.1)] at p
    simp [value, p]

private def andInfo (x y : Option Bool) : Option Bool :=
  if x == some false || y == some false then some false else
  if x == some true && y == some true then some true else none

private def nextBit (q : Query) (i : Nat) (fixed : Partial) (t : Table) : Option Bool :=
  let (x,y) := gate q i
  if x == neg y then some false else andInfo (readWire q fixed t x) (readWire q fixed t y)

private theorem bit_sound (q : Query) (v : Assignment) (fixed : Partial) (t : Table)
    (ok : consistent q v) (ha : extendsInput v fixed) (ht : agrees q v t)
    (i : Nat) (hi : i < q.gates.size) (b : Bool) (h : nextBit q i fixed t = some b) :
    v (q.inputs+i) = b := by
  rw [ok i hi]
  dsimp only [nextBit] at h
  split at h
  next same =>
    rw [eq_of_beq same, neg_value]
    simp_all
  · let x := (gate q i).1
    let y := (gate q i).2
    change andInfo (readWire q fixed t x) (readWire q fixed t y) = some b at h
    change (value v x && value v y) = b
    unfold andInfo at h
    split at h
    next no =>
      obtain rfl := Option.some.inj h
      rcases Bool.or_eq_true_iff.mp no with hx | hy
      · simp [read_sound q v fixed t ha ht x false (eq_of_beq hx)]
      · simp [read_sound q v fixed t ha ht y false (eq_of_beq hy)]
    · split at h
      next yes =>
        obtain rfl := Option.some.inj h
        obtain ⟨hx,hy⟩ := Bool.and_eq_true_iff.mp yes
        simp [read_sound q v fixed t ha ht x true (eq_of_beq hx),
          read_sound q v fixed t ha ht y true (eq_of_beq hy)]
      · contradiction

private def table (q : Query) (fixed : Partial) : Table :=
  (List.range q.gates.size).foldl (init := Array.replicate q.gates.size none) fun t i =>
    t.setIfInBounds i (nextBit q i fixed t)

private theorem table_sound (q : Query) (v : Assignment) (fixed : Partial)
    (ok : consistent q v) (ha : extendsInput v fixed) : agrees q v (table q fixed) := by
  apply List.foldlRecOn (motive := agrees q v)
  · intro i b h
    simp [Array.getElem?_replicate] at h
    split at h <;> contradiction
  · intro t ht i mem j b hj
    by_cases hi : j = i
    · subst j
      simp [Array.getElem?_setIfInBounds] at hj
      split at hj
      next => exact bit_sound q v fixed t ok ha ht i (List.mem_range.mp mem) b hj
      next => contradiction
    · apply ht
      simpa [Array.getElem?_setIfInBounds, hi, Ne.symm hi] using hj

private def sameWhenFixed (q : Query) (fixed : Partial) : Bool :=
  let t := table q fixed
  match readWire q fixed t q.root, readWire q fixed t q.reduced with
  | some x, some y => x == y
  | _, _ => false

private theorem same_sound (q : Query) (v : Assignment) (fixed : Partial)
    (ok : consistent q v) (ha : extendsInput v fixed) (h : sameWhenFixed q fixed = true) :
    value v q.root = value v q.reduced := by
  have ht := table_sound q v fixed ok ha
  dsimp only [sameWhenFixed] at h
  split at h
  next x y hx hy =>
    exact (read_sound _ _ _ _ ha ht _ _ hx).trans
      ((eq_of_beq h).trans (read_sound _ _ _ _ ha ht _ _ hy).symm)
  · contradiction

private def fixBit (fixed : Partial) (i : Nat) (b : Bool) : Partial :=
  fun j => if j == i then some b else fixed j

private def allInputs (q : Query) (fixed : Partial) : List Nat → Bool
  | [] => sameWhenFixed q fixed
  | i :: rest => allInputs q (fixBit fixed i false) rest &&
                 allInputs q (fixBit fixed i true) rest

private theorem allInputs_sound (q : Query) (v : Assignment) (ok : consistent q v)
    (fixed : Partial) (ha : extendsInput v fixed) (ids : List Nat)
    (h : allInputs q fixed ids = true) : value v q.root = value v q.reduced := by
  induction ids generalizing fixed with
  | nil => exact same_sound q v fixed ok ha h
  | cons i ids ih =>
    have current : extendsInput v (fixBit fixed i (v i)) := by
      intro j b found
      by_cases hj : j = i
      · subst j; simpa [fixBit] using found
      · exact ha _ _ (by simpa [fixBit, hj] using found)
    apply ih _ current
    cases hv : v i
    · exact (Bool.and_eq_true_iff.mp h).1
    · exact (Bool.and_eq_true_iff.mp h).2

private def rootBound (q : Query) : Bool :=
  if q.root == q.reduced then true else
  let used := needed q [q.root, q.reduced] true
  let support := used.toList.filter (· < q.inputs)
  support.length ≤ maxSupport && allInputs q (fun _ => none) support

private theorem rootBound_sound (q : Query) (v : Assignment) (ok : consistent q v)
    (h : rootBound q = true) : value v q.root = value v q.reduced := by
  unfold rootBound at h
  split at h
  next eq => rw [eq_of_beq eq]
  next =>
    apply allInputs_sound q v ok (fun _ => none) _ _ (Bool.and_eq_true_iff.mp h).2
    intro i b hb; contradiction

private def modelInput (bytes : ByteArray) (i : Nat) : Bool := bytes[i]? == some 1

private def modelTable (q : Query) (bytes : ByteArray) : Table :=
  table q (fun i => some (modelInput bytes i))

/-- Takes the wire table as an argument so that it is computed once. The
compiler turns a definition that returns a closure into one more parameter,
so a table built inside the body would be rebuilt on every wire read. -/
private def tableAssignment (q : Query) (bytes : ByteArray) (computed : Table) : Assignment :=
  fun i => if i < q.inputs then modelInput bytes i else computed[i-q.inputs]?.join == some true

private def consistentCheck (q : Query) (v : Assignment) : Bool :=
  (List.range q.gates.size).all fun i =>
    v (q.inputs+i) == (value v (gate q i).1 && value v (gate q i).2)

private theorem consistentCheck_sound {q : Query} {v : Assignment} (h : consistentCheck q v) :
    consistent q v := fun i hi => eq_of_beq <| List.all_eq_true.mp h i (List.mem_range.mpr hi)

/-- A model must satisfy both the encoded clauses and the original graph
under its concrete primary inputs. A refutation must discharge the exact
encoding, whose satisfaction by every original root model is proved below. -/
def check (q : Query) (model : Bool) (bytes : ByteArray) : Bool :=
  valid q && bound q (kept q) && rootBound q &&
    if model then
      let v := tableAssignment q bytes (modelTable q bytes)
      Vesper.ReceiptModel.acceptModel q.variables (q.literals.toList.map UInt64.toNat)
        (q.offsets.toList.map UInt64.toNat) (bytes.data.toList.map UInt8.toNat) &&
      consistentCheck q v && value v q.root
    else LRAT.accepts q.literals q.offsets bytes

theorem check_sound {q : Query} {model : Bool} {p : ByteArray} (h : check q model p = true) :
    Valid q model := by
  cases model with
  | true =>
    simp only [check, ite_true, Bool.and_eq_true] at h
    let v := tableAssignment q p (modelTable q p)
    have good := h.1.1.1
    have rootLt : q.root.1 < q.inputs+q.gates.size := by
      simp only [valid, Bool.and_eq_true, decide_eq_true_eq] at good
      exact good.1.1.2
    refine ⟨v, ?_⟩
    unfold value
    rw [evaluate_unique q good v (consistentCheck_sound h.2.1.2) _ rootLt]
    exact h.2.2
  | false =>
    simp only [check, Bool.false_eq_true, ite_false, Bool.and_eq_true] at h
    intro input
    let v := evaluate q input
    have ok : consistent q v := evaluate_consistent q h.1.1.1 input
    apply Bool.eq_false_iff.mpr
    intro root
    have reduced := (rootBound_sound q v ok h.1.2).symm.trans root
    have no := LRAT.accepts_sound h.2 (v ∘ rename q (kept q))
    have mapped := of_decide_eq_true (Bool.and_eq_true_iff.mp h.1.1.2).2
    have sat := expected_sat q v ok reduced
    rw [← mapped, eval_lift] at sat
    exact Bool.noConfusion (sat.symm.trans no)

end Vesper.Kernel.WordAIG
