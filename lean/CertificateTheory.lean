import Std

/-! Semantic replay of the theory rules used by source verification receipts.
Indices in decoded rows, clauses, and term tables refer to the supplied query.
The arithmetic checker uses mathematical integers throughout. Its executable
list operations use standard-library folds and zips for artifact replay. -/
namespace Vesper.CertificateTheory

structure Row where
  coeffs : List Int
  bound : Int
deriving Repr, DecidableEq

abbrev Point := Nat → Int

def dot (coeffs : List Int) : Point → Int :=
  coeffs.foldr (fun a tail x => a * x 0 + tail (fun i => x (i+1))) (fun _ => 0)

@[simp] theorem dot_nil (x : Point) : dot [] x = 0 := rfl

@[simp] theorem dot_cons (a : Int) (coeffs : List Int) (x : Point) :
    dot (a :: coeffs) x = a * x 0 + dot coeffs (fun i => x (i+1)) := rfl

def Row.Holds (r : Row) (x : Point) := dot r.coeffs x ≤ r.bound

private def addCoeffs (as bs : List Int) : List Int :=
  List.zipWithAll (fun a b => a.getD 0 + b.getD 0) as bs

private theorem dot_add (as bs : List Int) (x : Point) :
    dot (addCoeffs as bs) x = dot as x + dot bs x := by
  induction as generalizing bs x with
  | nil => simp [addCoeffs]
  | cons a as ih =>
    cases bs with
    | nil => simp [addCoeffs]
    | cons b bs =>
      have smaller := ih bs (fun i => x (i+1))
      unfold addCoeffs at smaller
      simp [addCoeffs, Int.add_mul]
      omega

private theorem dot_scale (w : Int) (as : List Int) (x : Point) :
    dot (as.map (w * ·)) x = w * dot as x := by
  induction as generalizing x with
  | nil => simp
  | cons a as ih => simp [ih, Int.mul_add, Int.mul_assoc]

private def reduce (r : Row) (d : Int) : Option Row :=
  if d > 0 && r.coeffs.all (fun a => a % d == 0) then
    some ⟨r.coeffs.map (· / d), r.bound / d⟩
  else none

private theorem reduce_sound {r s : Row} {d : Int} (h : reduce r d = some s)
    {x : Point} (hr : r.Holds x) : s.Holds x := by
  unfold reduce at h
  split at h <;> simp_all
  rename_i hd
  rcases hd with ⟨hd, divis⟩
  subst s
  apply Int.le_ediv_of_mul_le hd
  rw [Int.mul_comm, ← dot_scale]
  simpa [Row.Holds, List.map_map, Function.comp_def, List.map_congr_left
    (f := fun a => d * (a / d)) (g := id) (l := r.coeffs)
    (fun a ha => Int.mul_ediv_cancel_of_emod_eq_zero (divis a ha))] using hr

-- Each accepted row contributes exactly w times a sound, optionally rounded
-- inequality. Mismatched lists, a nonpositive divisor or a negative weight reject.
private def combineRow (r : Row) (next : List Int → List Int → Option Row) :
    List Int → List Int → Option Row
  | w::ws, d::ds => do
    if w < 0 then return ← none
    let reduced ← reduce r d
    let tail ← next ws ds
    return ⟨addCoeffs (reduced.coeffs.map (w * ·)) tail.coeffs, w * reduced.bound + tail.bound⟩
  | _, _ => none

private def combine (rows : List Row) : List Int → List Int → Option Row :=
  rows.foldr combineRow (fun ws ds => match ws, ds with
    | [], [] => some ⟨[], 0⟩
    | _, _ => none)

private theorem combine_cons (r : Row) (rs : List Row) :
    combine (r :: rs) = combineRow r (combine rs) := rfl

private theorem combine_sound {rs : List Row} {ws ds : List Int} {s : Row} {x : Point}
    (h : combine rs ws ds = some s) (holds : ∀ r ∈ rs, r.Holds x) : s.Holds x := by
  induction rs generalizing ws ds s with
  | nil =>
    cases ws <;> cases ds <;> simp [combine] at h; subst s; exact Int.le_refl 0
  | cons r rs ih =>
    cases ws with
    | nil => simp [combine_cons, combineRow] at h
    | cons w ws =>
      cases ds with
      | nil => simp [combine_cons, combineRow] at h
      | cons d ds =>
        by_cases hw : 0 ≤ w
        · cases hr : reduce r d with
          | none => simp [combine_cons, combineRow, show ¬ w < 0 by omega, hr] at h
          | some rr =>
            cases ht : combine rs ws ds with
            | none => simp [combine_cons, combineRow, show ¬ w < 0 by omega, hr, ht] at h
            | some tail =>
              simp [combine_cons, combineRow, show ¬ w < 0 by omega, hr, ht] at h
              subst s
              exact (show dot (addCoeffs (rr.coeffs.map (w * ·)) tail.coeffs) x ≤ _ from by
                rw [dot_add, dot_scale]
                exact Int.add_le_add (Int.mul_le_mul_of_nonneg_left (reduce_sound hr (holds r (by simp))) hw)
                  (ih ht (fun a ha => holds a (by simp [ha]))))
        · simp [combine_cons, combineRow, show w < 0 by omega] at h

-- Supply one divisor per row; unrounded Farkas proofs use an all-ones vector.
def checkInteger (rows : List Row) (weights divisors : List Int) : Bool :=
  match combine rows weights divisors with
  | some s => s.coeffs.all (· == 0) && s.bound < 0
  | none => false

private theorem dot_zero {as : List Int} (h : ∀ a ∈ as, a = 0) (x : Point) : dot as x = 0 := by
  induction as generalizing x with
  | nil => rfl
  | cons a as ih => simp [h a (by simp), ih (fun v hv => h v (by simp [hv]))]

/-- The source verifier may omit an intersection containing opposite rows
with a strictly negative combined bound. -/
theorem opposite_rows_inconsistent (a b : Row) (x : Point)
    (cancel : ∀ c ∈ addCoeffs a.coeffs b.coeffs, c = 0)
    (negative : a.bound + b.bound < 0) :
    ¬ (a.Holds x ∧ b.Holds x) := by
  intro ⟨ha, hb⟩
  unfold Row.Holds at ha hb
  have sum := dot_add a.coeffs b.coeffs x
  rw [dot_zero cancel x] at sum
  omega

theorem checkInteger_sound {rs ws ds} (h : checkInteger rs ws ds = true) (x : Point) :
    ¬ ∀ r ∈ rs, r.Holds x := by
  intro holds
  unfold checkInteger at h
  split at h <;> simp_all
  rename_i s hc
  have hs := combine_sound hc holds
  unfold Row.Holds at hs
  rw [dot_zero h.1] at hs
  omega

def unitCoeffs (column : Nat) (sign : Int) := List.replicate column 0 ++ [sign]

private theorem dot_unit (column : Nat) (sign : Int) (x : Point) :
    dot (unitCoeffs column sign) x = sign * x column := by
  induction column generalizing x with
  | zero => simp [unitCoeffs]
  | succ n ih =>
    simpa [unitCoeffs, List.replicate_succ] using ih (fun i => x (i + 1))

def checkSplit (rows : List Row) (column : Nat) (floor : Int) (left right : List Int) : Bool :=
  let divisors := List.replicate (rows.length + 1) (1 : Int)
  checkInteger (rows ++ [⟨unitCoeffs column 1, floor⟩]) left divisors &&
  checkInteger (rows ++ [⟨unitCoeffs column (-1), -1-floor⟩]) right divisors

theorem checkSplit_sound {rows column floor left right} (h : checkSplit rows column floor left right = true)
    (x : Point) : ¬ ∀ r ∈ rows, r.Holds x := by
  simp only [checkSplit, Bool.and_eq_true] at h
  intro holds
  by_cases hx : x column ≤ floor
  · apply checkInteger_sound h.1 x
    intro r hr; simp only [List.mem_append, List.mem_singleton] at hr
    rcases hr with hr | rfl
    · exact holds r hr
    · simpa [Row.Holds, dot_unit] using hx
  · apply checkInteger_sound h.2 x
    intro r hr; simp only [List.mem_append, List.mem_singleton] at hr
    rcases hr with hr | rfl
    · exact holds r hr
    · simp [Row.Holds, dot_unit]; omega


abbrev Literal := Nat × Bool

structure Node where
  constructor : Bool
  symbol : Nat
  children : List Nat
deriving Repr, DecidableEq

inductive Atom where
  | eq (left right : Nat)
  | le (row : Row)
  | prop
deriving Repr, DecidableEq

structure Query where
  node : Nat → Option Node
  atom : Nat → Atom
  integerColumn : Nat → Option Nat

inductive Value where
  | integer (n : Int)
  | data (symbol : Nat) (children : List Value)

-- A model interprets each *query* node and atom. Constructors denote free
-- finite values; arbitrary function symbols have a congruent interpretation.
structure Model (q : Query) where
  val : Nat → Value
  fnValue : Nat → List Value → Value
  point : Point
  bits : Nat → Bool
  interpret : ∀ {t n}, q.node t = some n → val t =
    (if n.constructor then Value.data else fnValue) n.symbol (n.children.map val)
  shared : ∀ {i col}, q.integerColumn i = some col → val i = .integer (point col)

noncomputable def assignment {q : Query} (m : Model q) (i : Nat) : Bool := by
  classical
  exact match q.atom i with
  | .eq a b => decide (m.val a = m.val b)
  | .le r => decide (dot r.coeffs m.point ≤ r.bound)
  | .prop => m.bits i

abbrev ClauseHolds {q : Query} (m : Model q) (c : List Literal) :=
  ∃ l ∈ c, assignment m l.1 = l.2

-- A receipt can cite only negative equality literals in the clause it is
-- establishing. Congruence and projection name the actual argument tables.
inductive EqProof (q : Query) (c : List Literal) : Nat → Nat → Prop
  | refl (a) : EqProof q c a a
  | assumeAtom {a b i} (atom : q.atom i = .eq a b) (source : (i,false) ∈ c) : EqProof q c a b
  | symm {a b} : EqProof q c a b → EqProof q c b a
  | trans {a b d} : EqProof q c a b → EqProof q c b d → EqProof q c a d
  | congr {a b k sym ls rs} (lhs : q.node a = some ⟨k,sym,ls⟩)
      (rhs : q.node b = some ⟨k,sym,rs⟩) (len : ls.length = rs.length)
      (args : ∀ i (hl : i < ls.length) (hr : i < rs.length), EqProof q c ls[i] rs[i]) : EqProof q c a b
  | project {a b sym ls rs x y} {i : Nat} (lhs : q.node a = some ⟨true,sym,ls⟩)
      (rhs : q.node b = some ⟨true,sym,rs⟩) (ix : ls[i]? = some x) (iy : rs[i]? = some y) :
      EqProof q c a b → EqProof q c x y

theorem EqProof.sound {q c a b} (p : EqProof q c a b) (m : Model q) (h : ¬ ClauseHolds m c) :
    m.val a = m.val b := by
  classical
  induction p with
  | refl => rfl
  | assumeAtom atom source =>
    apply Classical.byContradiction; intro ne
    exact h ⟨_,source,by simp [assignment, atom, ne]⟩
  | symm _ ih => exact ih.symm
  | trans _ _ ih₁ ih₂ => exact ih₁.trans ih₂
  | congr lhs rhs len args ih =>
    rw [m.interpret lhs, m.interpret rhs]
    apply congrArg
    apply List.ext_getElem (by simpa using len)
    intro i h₁ h₂; simpa using ih i (by simpa using h₁) (by simpa using h₂)
  | @project _ _ _ _ _ _ _ i lhs rhs ix iy _ ih =>
    rw [m.interpret lhs, m.interpret rhs] at ih
    simp only [ite_true, Value.data.injEq, true_and] at ih
    have he := congrArg (fun (xs : List Value) => xs[i]?) ih
    simpa [ix,iy] using he

-- Cycles through free constructor fields contradict strict decrease in size.
inductive Descends (q : Query) (c : List Literal) : Nat → Nat → Prop
  | child {p s cs x y} (node : q.node p = some ⟨true,s,cs⟩) (member : x ∈ cs)
      (same : EqProof q c x y) : Descends q c p y
  | trans {a b d} : Descends q c a b → Descends q c b d → Descends q c a d

theorem Descends.sound {q c a b} (p : Descends q c a b) (m : Model q) (h : ¬ ClauseHolds m c) :
    sizeOf (m.val b) < sizeOf (m.val a) := by
  induction p with
  | child node member same =>
    rw [← same.sound m h, m.interpret node]
    simp only [ite_true]
    have lt := List.sizeOf_lt_of_mem (List.mem_map_of_mem (f := m.val) member)
    simp [Value.data.sizeOf_spec]; omega
  | trans _ _ ih₁ ih₂ => exact Nat.lt_trans ih₂ ih₁

def complement (r : Row) : Row := ⟨r.coeffs.map ((-1 : Int) * ·), -1-r.bound⟩

theorem complement_holds (r : Row) (x : Point) : (complement r).Holds x ↔ ¬ r.Holds x := by
  simp only [complement, Row.Holds, dot_scale]; omega

def selectedRow (q : Query) (l : Literal) : Option Row :=
  match q.atom l.1 with
  | .le r => some (if l.2 then complement r else r)
  | _ => none

private theorem selected_sound {q c l r} {m : Model q} (mem : l ∈ c)
    (sel : selectedRow q l = some r) (h : ¬ ClauseHolds m c) : r.Holds m.point := by
  classical
  have ne : assignment m l.1 ≠ l.2 := fun eq => h ⟨l,mem,eq⟩
  rcases l with ⟨i,sign⟩
  unfold selectedRow at sel
  split at sel <;> simp_all
  rename_i b row
  cases sign <;> simp_all [assignment] <;> subst r
  · exact ne
  · exact (complement_holds b m.point).2 (by simpa [Row.Holds] using ne)

private def trim (coeffs : List Int) : List Int :=
  coeffs.foldr (fun a tail => match tail with
    | [] => if a == 0 then [] else [a]
    | b :: ys => a :: b :: ys) []

private theorem trim_cons (a : Int) (xs : List Int) :
    trim (a :: xs) = (match trim xs with
      | [] => if a == 0 then [] else [a]
      | b :: ys => a :: b :: ys) := rfl

private theorem dot_trim (xs : List Int) (x : Point) : dot (trim xs) x = dot xs x := by
  induction xs generalizing x with
  | nil => rfl
  | cons a xs ih =>
    have e := ih (fun i => x (i + 1))
    cases ht : trim xs with
    | nil =>
      rw [ht] at e
      change 0 = _ at e
      by_cases ha : a = 0 <;> simp [trim_cons, ht, ha, ← e]
    | cons b ys => simp_all [trim_cons]

def Row.normalize (r : Row) : Row := ⟨trim r.coeffs, r.bound⟩

theorem holds_normalize (r : Row) (x : Point) : r.normalize.Holds x ↔ r.Holds x := by
  simp [Row.normalize, Row.Holds, dot_trim]

def difference (a b : Nat) : Row :=
  Row.normalize ⟨addCoeffs (unitCoeffs a 1) (unitCoeffs b (-1)), 0⟩

theorem difference_holds (a b : Nat) (x : Point) : (difference a b).Holds x ↔ x a ≤ x b := by
  simp only [difference, holds_normalize]; simp [Row.Holds, dot_add, dot_unit]; omega

structure Link (q : Query) (eq forward reverse : Nat) where
  a : Nat
  b : Nat
  x : Nat
  y : Nat
  eqAtom : q.atom eq = .eq a b
  xColumn : q.integerColumn a = some x
  yColumn : q.integerColumn b = some y
  forwardAtom : q.atom forward = .le (difference x y)
  reverseAtom : q.atom reverse = .le (difference y x)

inductive CheckedRule (q : Query) : List Literal → Prop
  | equality {c a b i} (atom : q.atom i = .eq a b) (goal : (i,true) ∈ c)
      (proof : EqProof q c a b) : CheckedRule q c
  | distinct {c a b s t xs ys} (lhs : q.node a = some ⟨true,s,xs⟩)
      (rhs : q.node b = some ⟨true,t,ys⟩) (different : s ≠ t) (proof : EqProof q c a b) : CheckedRule q c
  | cycle {c a} (proof : Descends q c a a) : CheckedRule q c
  | integer {c rows ws ds} (sources : ∀ r ∈ rows, ∃ l ∈ c, selectedRow q l = some r)
      (checked : checkInteger rows ws ds = true) : CheckedRule q c
  | forward {e f r} : Link q e f r → CheckedRule q [(e,false),(f,true)]
  | reverse {e f r} : Link q e f r → CheckedRule q [(e,false),(r,true)]
  | join {e f r} : Link q e f r → CheckedRule q [(e,true),(f,false),(r,false)]

theorem checkedRule_sound {q c} (r : CheckedRule q c) (m : Model q) : ClauseHolds m c := by
  classical
  apply Classical.byContradiction; intro h
  cases r with
  | equality atom goal proof => exact h ⟨_,goal,by simp [assignment,atom,proof.sound m h]⟩
  | distinct lhs rhs different proof =>
    have same := proof.sound m h
    rw [m.interpret lhs, m.interpret rhs] at same
    simp_all
  | cycle proof => exact Nat.lt_irrefl _ (proof.sound m h)
  | integer sources checked =>
    apply checkInteger_sound checked m.point
    intro r hr
    obtain ⟨l,mem,sel⟩ := sources r hr
    exact selected_sound mem sel h
  | forward link | reverse link | join link =>
    apply h
    simp [ClauseHolds, assignment, link.eqAtom, link.forwardAtom, link.reverseAtom,
      m.shared link.xColumn, m.shared link.yColumn, difference, Row.normalize, dot_trim, dot_add, dot_unit]
    omega

end Vesper.CertificateTheory
