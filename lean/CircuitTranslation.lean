import Std
import WordOverflow

/-!
Verified circuit translation soundness for Sundance (`packages/vesper-sundance/src/`
`bitvec.ves`, `word_proof.ves`, and `terms.ves`).

Connects AIG wire constructions (`lit = 2 * var + pol`, LSB-first word vectors)
to `BitVec w` arithmetic/comparisons, `Vesper.WordOverflow`, term definedness,
short-circuit Boolean connectives, `ite`, and `prove_under_within` UNSAT soundness.
-/
namespace Vesper.CircuitTranslation

/-- An And-Inverter Graph (AIG) with `inputs` primary input variables (`1..inputs`)
    and `gates` AND-gates (`inputs + 1 .. inputs + gates.size`).
    Literal encoding: `lit = 2 * var + pol`, where `pol = 0` is positive and `pol = 1` is negated. -/
structure AIG where
  inputs : Nat
  gates : Array (Nat × Nat)

private theorem toInt_cast {m n : Nat} (h : m = n) (x : BitVec m) :
    (x.cast h).toInt = x.toInt := by
  subst h; rfl

private theorem msb_cast {m n : Nat} (h : m = n) (x : BitVec m) :
    (x.cast h).msb = x.msb := by
  subst h; rfl

def litVar (l : Nat) : Nat := l / 2
def litPol (l : Nat) : Bool := l % 2 == 1
def mkLit (v : Nat) (neg : Bool) : Nat := 2 * v + neg.toNat
def negate (l : Nat) : Nat := if l % 2 = 0 then l + 1 else l - 1

def ValidLit (g : AIG) (l : Nat) : Prop :=
  1 ≤ l / 2 ∧ l / 2 ≤ g.inputs + g.gates.size

def ValidWord (g : AIG) (ws : List Nat) : Prop :=
  ∀ l ∈ ws, ValidLit g l

def WellFormed (g : AIG) : Prop :=
  ∀ (i : Nat) (h : i < g.gates.size),
    1 ≤ (g.gates[i]).1 / 2 ∧ (g.gates[i]).1 / 2 < g.inputs + 1 + i ∧
    1 ≤ (g.gates[i]).2 / 2 ∧ (g.gates[i]).2 / 2 < g.inputs + 1 + i

/-- `g'` extends `g` by appending gates without altering `inputs` or existing gates. -/
structure Extends (g g' : AIG) : Prop where
  inputs_eq : g'.inputs = g.inputs
  size_le : g.gates.size ≤ g'.gates.size
  gates_eq : ∀ (i : Nat) (h : i < g.gates.size),
    g'.gates[i]'(Nat.lt_of_lt_of_le h size_le) = g.gates[i]

theorem Extends.refl (g : AIG) : Extends g g :=
  ⟨rfl, Nat.le_refl _, fun _ _ => rfl⟩

theorem Extends.trans {g1 g2 g3 : AIG} (h12 : Extends g1 g2) (h23 : Extends g2 g3) :
    Extends g1 g3 where
  inputs_eq := h23.inputs_eq.trans h12.inputs_eq
  size_le := Nat.le_trans h12.size_le h23.size_le
  gates_eq i hi := by
    rw [h23.gates_eq i (Nat.lt_of_lt_of_le hi h12.size_le), h12.gates_eq i hi]

theorem ValidLit.mono {g g' : AIG} (he : Extends g g') {l : Nat} (hv : ValidLit g l) :
    ValidLit g' l := by
  exact ⟨hv.1, by rw [he.inputs_eq]; exact Nat.le_trans hv.2 (Nat.add_le_add_left he.size_le _)⟩

theorem ValidWord.mono {g g' : AIG} (he : Extends g g') {ws : List Nat} (hv : ValidWord g ws) :
    ValidWord g' ws :=
  fun l hl => (hv l hl).mono he

/-- Total evaluation of variable `v` in AIG `g` under primary-input valuation `env`. -/
def evalVar (g : AIG) (env : Nat → Bool) (v : Nat) : Bool :=
  if v = 0 then false
  else if v ≤ g.inputs then env v
  else
    let idx := v - (g.inputs + 1)
    if h : idx < g.gates.size then
      let (l, r) := g.gates[idx]
      if _hl : l / 2 < v ∧ r / 2 < v then
        let vl := evalVar g env (l / 2) != (l % 2 == 1)
        let vr := evalVar g env (r / 2) != (r % 2 == 1)
        vl && vr
      else false
    else false
termination_by v
decreasing_by
  all_goals omega

def evalLit (g : AIG) (env : Nat → Bool) (l : Nat) : Bool :=
  evalVar g env (l / 2) != (l % 2 == 1)

/-- LSB-first evaluation of a list of AIG literals as a `BitVec ws.length`. -/
def evalWord (g : AIG) (env : Nat → Bool) : (ws : List Nat) → BitVec ws.length
  | [] => 0#0
  | b :: bs => (evalWord g env bs).concat (evalLit g env b)

theorem negate_valid {g : AIG} {l : Nat} (h : ValidLit g l) : ValidLit g (negate l) := by
  unfold ValidLit negate at *
  split <;> omega

theorem negate_eval (g : AIG) (env : Nat → Bool) (l : Nat) :
    evalLit g env (negate l) = !evalLit g env l := by
  unfold evalLit negate
  split
  · next h =>
    have hdiv : (l + 1) / 2 = l / 2 := by omega
    have hmod : (l + 1) % 2 = 1 := by omega
    rw [hdiv, hmod, h]
    simp
  · next h =>
    have hdiv : (l - 1) / 2 = l / 2 := by omega
    have hmod : (l - 1) % 2 = 0 := by omega
    have hl1 : l % 2 = 1 := by omega
    rw [hdiv, hmod, hl1]
    simp

theorem evalVar_extends {g g' : AIG} (he : Extends g g') (hwf : WellFormed g)
    (env : Nat → Bool) (v : Nat) (hv : v ≤ g.inputs + g.gates.size) :
    evalVar g' env v = evalVar g env v := by
  unfold evalVar
  by_cases hv0 : v = 0
  · simp [hv0]
  · simp only [hv0, ↓reduceIte]
    by_cases hin : v ≤ g.inputs
    · have hin' : v ≤ g'.inputs := by rw [he.inputs_eq]; exact hin
      simp [hin, hin']
    · have hin' : ¬ v ≤ g'.inputs := by rw [he.inputs_eq]; exact hin
      simp only [hin, hin', ↓reduceIte]
      have hidx : v - (g.inputs + 1) < g.gates.size := by omega
      have hidx' : v - (g'.inputs + 1) < g'.gates.size := by
        rw [he.inputs_eq]; exact Nat.lt_of_lt_of_le hidx he.size_le
      simp only [hidx, hidx', ↓reduceDIte]
      have hgate : g'.gates[v - (g'.inputs + 1)]'hidx' = g.gates[v - (g.inputs + 1)]'hidx := by
        have := he.gates_eq (v - (g.inputs + 1)) hidx
        simpa [he.inputs_eq] using this
      rw [hgate]
      have hwf_v := hwf (v - (g.inputs + 1)) hidx
      have hlt1 : (g.gates[v - (g.inputs + 1)]'hidx).1 / 2 < v := by omega
      have hlt2 : (g.gates[v - (g.inputs + 1)]'hidx).2 / 2 < v := by omega
      simp only [hlt1, hlt2, and_self, ↓reduceDIte]
      rw [evalVar_extends he hwf env _ (by omega),
          evalVar_extends he hwf env _ (by omega)]
termination_by v

theorem evalLit_extends {g g' : AIG} (he : Extends g g') (hwf : WellFormed g)
    (env : Nat → Bool) {l : Nat} (hv : ValidLit g l) :
    evalLit g' env l = evalLit g env l := by
  unfold evalLit
  rw [evalVar_extends he hwf env (l / 2) hv.2]

theorem evalWord_extends {g g' : AIG} (he : Extends g g') (hwf : WellFormed g)
    (env : Nat → Bool) {ws : List Nat} (hv : ValidWord g ws) :
    evalWord g' env ws = evalWord g env ws := by
  induction ws with
  | nil => rfl
  | cons b bs ih =>
    simp only [evalWord]
    rw [evalLit_extends he hwf env (hv b (by simp)),
        ih (fun l hl => hv l (by simp [hl]))]

/-! ### Primitive AIG Gate Builders -/

def andGate (g : AIG) (a b : Nat) : AIG × Nat :=
  let v := g.inputs + 1 + g.gates.size
  ({ g with gates := g.gates.push (a, b) }, mkLit v false)

theorem andGate_extends (g : AIG) (a b : Nat) : Extends g (andGate g a b).1 where
  inputs_eq := rfl
  size_le := by simp [andGate]
  gates_eq i hi := by simp [andGate, Array.getElem_push_lt hi]

theorem andGate_wf {g : AIG} (hwf : WellFormed g) {a b : Nat}
    (ha : ValidLit g a) (hb : ValidLit g b) : WellFormed (andGate g a b).1 := by
  intro i hi
  simp only [andGate, Array.size_push] at hi ⊢
  by_cases hlt : i < g.gates.size
  · simp only [Array.getElem_push_lt hlt]
    exact hwf i hlt
  · have hi_eq : i = g.gates.size := by omega
    subst hi_eq
    simp only [Array.getElem_push_eq]
    have ha1 := ha.1; have ha2 := ha.2
    have hb1 := hb.1; have hb2 := hb.2
    exact ⟨ha1, by omega, hb1, by omega⟩

theorem andGate_valid (g : AIG) (a b : Nat) :
    ValidLit (andGate g a b).1 (andGate g a b).2 := by
  simp only [andGate, ValidLit, mkLit, Bool.toNat_false, Array.size_push]
  omega

theorem andGate_eval {g : AIG} (hwf : WellFormed g) (env : Nat → Bool)
    {a b : Nat} (ha : ValidLit g a) (hb : ValidLit g b) :
    evalLit (andGate g a b).1 env (andGate g a b).2 = (evalLit g env a && evalLit g env b) := by
  have he := andGate_extends g a b
  simp only [andGate, evalLit, mkLit, Bool.toNat_false]
  have hdiv : (2 * (g.inputs + 1 + g.gates.size) + 0) / 2 = g.inputs + 1 + g.gates.size := by omega
  have hmod : (2 * (g.inputs + 1 + g.gates.size) + 0) % 2 = 0 := by omega
  rw [hdiv, hmod]
  simp only [show (0 == 1) = false by rfl, Bool.bne_false]
  rw [evalVar]
  have hv0 : ¬ (g.inputs + 1 + g.gates.size = 0) := by omega
  have hvin : ¬ (g.inputs + 1 + g.gates.size ≤ g.inputs) := by omega
  have hidx_eq : g.inputs + 1 + g.gates.size - (g.inputs + 1) = g.gates.size := by omega
  have hidx_lt : g.inputs + 1 + g.gates.size - (g.inputs + 1) < (g.gates.push (a, b)).size := by
    simp [hidx_eq]
  simp only [hv0, hvin, ↓reduceIte, hidx_lt, ↓reduceDIte]
  have hget : (g.gates.push (a, b))[g.inputs + 1 + g.gates.size - (g.inputs + 1)]'hidx_lt = (a, b) := by
    simp [hidx_eq]
  rw [hget]
  have ha2 := ha.2; have hb2 := hb.2
  have hlt_ab : a / 2 < g.inputs + 1 + g.gates.size ∧ b / 2 < g.inputs + 1 + g.gates.size :=
    ⟨by omega, by omega⟩
  simp only [hlt_ab, ↓reduceDIte]
  have ha' := evalVar_extends he hwf env (a / 2) ha.2
  have hb' := evalVar_extends he hwf env (b / 2) hb.2
  simp only [andGate] at ha' hb'
  rw [ha', hb']
  simp

def orGate (g : AIG) (a b : Nat) : AIG × Nat :=
  let (g1, w) := andGate g (negate a) (negate b)
  (g1, negate w)

theorem orGate_extends (g : AIG) (a b : Nat) : Extends g (orGate g a b).1 :=
  andGate_extends g (negate a) (negate b)

theorem orGate_wf {g : AIG} (hwf : WellFormed g) {a b : Nat}
    (ha : ValidLit g a) (hb : ValidLit g b) : WellFormed (orGate g a b).1 :=
  andGate_wf hwf (negate_valid ha) (negate_valid hb)

theorem orGate_valid (g : AIG) (a b : Nat) :
    ValidLit (orGate g a b).1 (orGate g a b).2 :=
  negate_valid (andGate_valid g (negate a) (negate b))

theorem orGate_eval {g : AIG} (hwf : WellFormed g) (env : Nat → Bool)
    {a b : Nat} (ha : ValidLit g a) (hb : ValidLit g b) :
    evalLit (orGate g a b).1 env (orGate g a b).2 = (evalLit g env a || evalLit g env b) := by
  simp only [orGate]
  rw [negate_eval, andGate_eval hwf env (negate_valid ha) (negate_valid hb),
      negate_eval, negate_eval]
  cases evalLit g env a <;> cases evalLit g env b <;> rfl

def xorGate (g : AIG) (a b : Nat) : AIG × Nat :=
  let (g1, both) := andGate g a b
  let (g2, neither) := andGate g1 (negate a) (negate b)
  andGate g2 (negate both) (negate neither)

theorem xorGate_extends (g : AIG) (a b : Nat) : Extends g (xorGate g a b).1 := by
  unfold xorGate
  exact (andGate_extends g a b).trans
    ((andGate_extends (andGate g a b).1 (negate a) (negate b)).trans
      (andGate_extends _ _ _))

theorem xorGate_wf {g : AIG} (hwf : WellFormed g) {a b : Nat}
    (ha : ValidLit g a) (hb : ValidLit g b) : WellFormed (xorGate g a b).1 := by
  unfold xorGate
  have h1 := andGate_wf hwf ha hb
  have he1 := andGate_extends g a b
  have h2 := andGate_wf h1 (negate_valid (ha.mono he1)) (negate_valid (hb.mono he1))
  have he2 := andGate_extends (andGate g a b).1 (negate a) (negate b)
  exact andGate_wf h2 (negate_valid ((andGate_valid g a b).mono he2)) (negate_valid (andGate_valid _ _ _))

theorem xorGate_valid (g : AIG) (a b : Nat) :
    ValidLit (xorGate g a b).1 (xorGate g a b).2 :=
  andGate_valid _ _ _

theorem xorGate_eval {g : AIG} (hwf : WellFormed g) (env : Nat → Bool)
    {a b : Nat} (ha : ValidLit g a) (hb : ValidLit g b) :
    evalLit (xorGate g a b).1 env (xorGate g a b).2 = (evalLit g env a ^^ evalLit g env b) := by
  unfold xorGate
  have hwf1 := andGate_wf hwf ha hb
  have he1 := andGate_extends g a b
  have hv1 := andGate_valid g a b
  have hwf2 := andGate_wf hwf1 (negate_valid (ha.mono he1)) (negate_valid (hb.mono he1))
  have he2 := andGate_extends (andGate g a b).1 (negate a) (negate b)
  have hv2 := andGate_valid (andGate g a b).1 (negate a) (negate b)
  rw [andGate_eval hwf2 env (negate_valid (hv1.mono he2)) (negate_valid hv2),
      negate_eval, negate_eval,
      evalLit_extends he2 hwf1 env hv1,
      andGate_eval hwf env ha hb,
      andGate_eval hwf1 env (negate_valid (ha.mono he1)) (negate_valid (hb.mono he1)),
      negate_eval, negate_eval,
      evalLit_extends he1 hwf env ha, evalLit_extends he1 hwf env hb]
  cases evalLit g env a <;> cases evalLit g env b <;> rfl

def sameGate (g : AIG) (a b : Nat) : AIG × Nat :=
  let (g1, w) := xorGate g a b
  (g1, negate w)

theorem sameGate_extends (g : AIG) (a b : Nat) : Extends g (sameGate g a b).1 :=
  xorGate_extends g a b

theorem sameGate_wf {g : AIG} (hwf : WellFormed g) {a b : Nat}
    (ha : ValidLit g a) (hb : ValidLit g b) : WellFormed (sameGate g a b).1 :=
  xorGate_wf hwf ha hb

theorem sameGate_valid (g : AIG) (a b : Nat) :
    ValidLit (sameGate g a b).1 (sameGate g a b).2 :=
  negate_valid (xorGate_valid g a b)

theorem sameGate_eval {g : AIG} (hwf : WellFormed g) (env : Nat → Bool)
    {a b : Nat} (ha : ValidLit g a) (hb : ValidLit g b) :
    evalLit (sameGate g a b).1 env (sameGate g a b).2 = (evalLit g env a == evalLit g env b) := by
  simp only [sameGate]
  rw [negate_eval, xorGate_eval hwf env ha hb]
  cases evalLit g env a <;> cases evalLit g env b <;> rfl

def impliesGate (g : AIG) (a b : Nat) : AIG × Nat :=
  orGate g (negate a) b

theorem impliesGate_extends (g : AIG) (a b : Nat) : Extends g (impliesGate g a b).1 :=
  orGate_extends g (negate a) b

theorem impliesGate_wf {g : AIG} (hwf : WellFormed g) {a b : Nat}
    (ha : ValidLit g a) (hb : ValidLit g b) : WellFormed (impliesGate g a b).1 :=
  orGate_wf hwf (negate_valid ha) hb

theorem impliesGate_valid (g : AIG) (a b : Nat) :
    ValidLit (impliesGate g a b).1 (impliesGate g a b).2 :=
  orGate_valid g (negate a) b

theorem impliesGate_eval {g : AIG} (hwf : WellFormed g) (env : Nat → Bool)
    {a b : Nat} (ha : ValidLit g a) (hb : ValidLit g b) :
    evalLit (impliesGate g a b).1 env (impliesGate g a b).2 =
      ((!evalLit g env a) || evalLit g env b) := by
  simp only [impliesGate]
  rw [orGate_eval hwf env (negate_valid ha) hb, negate_eval]

/-- Constant `false` literal constructed as `x1 ∧ ¬x1` when `g.inputs ≥ 1`. -/
def falsityGate (g : AIG) : AIG × Nat :=
  andGate g (mkLit 1 false) (mkLit 1 true)

def truthGate (g : AIG) : AIG × Nat :=
  let (g1, f) := falsityGate g
  (g1, negate f)

theorem falsity_eval {g : AIG} (hwf : WellFormed g) (hin : 1 ≤ g.inputs) (env : Nat → Bool) :
    evalLit (falsityGate g).1 env (falsityGate g).2 = false := by
  have hv0 : ValidLit g (mkLit 1 false) := by simp [ValidLit, mkLit]; omega
  have hv1 : ValidLit g (mkLit 1 true) := by simp [ValidLit, mkLit]; omega
  unfold falsityGate
  rw [andGate_eval hwf env hv0 hv1]
  have hneg : mkLit 1 true = negate (mkLit 1 false) := rfl
  rw [hneg, negate_eval]
  cases evalLit g env (mkLit 1 false) <;> rfl

theorem truth_eval {g : AIG} (hwf : WellFormed g) (hin : 1 ≤ g.inputs) (env : Nat → Bool) :
    evalLit (truthGate g).1 env (truthGate g).2 = true := by
  unfold truthGate
  rw [negate_eval, falsity_eval hwf hin env]
  rfl

/-! ### Word Circuit Builders (mirroring `bitvec.ves` and `terms.ves`) -/

/-- `select_word` (`bitvec.ves:104`): bitwise mux under selector `c`. -/
def selectWord (g : AIG) (c : Nat) : List Nat → List Nat → AIG × List Nat
  | [], _ => (g, [])
  | _, [] => (g, [])
  | y :: ys, n :: ns =>
    let (g1, sel) := andGate g c y
    let (g2, oth) := andGate g1 (negate c) n
    let (g3, bit) := orGate g2 sel oth
    let (g4, rest) := selectWord g3 c ys ns
    (g4, bit :: rest)

theorem selectWord_spec {g : AIG} (hwf : WellFormed g) {c : Nat} (hc : ValidLit g c)
    {ys ns : List Nat} (hlen : ys.length = ns.length)
    (hys : ValidWord g ys) (hns : ValidWord g ns) :
    let r := selectWord g c ys ns
    Extends g r.1 ∧ WellFormed r.1 ∧ ValidWord r.1 r.2 ∧ r.2.length = ys.length ∧
    ∀ env, (evalWord r.1 env r.2).toNat =
      if evalLit g env c then (evalWord g env ys).toNat else (evalWord g env ns).toNat := by
  induction ys generalizing g ns with
  | nil =>
    cases ns with
    | nil =>
      refine ⟨Extends.refl g, hwf, by simp [selectWord, ValidWord], rfl, fun env => ?_⟩
      cases evalLit g env c <;> rfl
    | cons _ _ => simp at hlen
  | cons y ys ih =>
    cases ns with
    | nil => simp at hlen
    | cons n ns =>
      have hlen' : ys.length = ns.length := by simpa using hlen
      have hy : ValidLit g y := hys y (by simp)
      have hn : ValidLit g n := hns n (by simp)
      have hys' : ValidWord g ys := fun l hl => hys l (by simp [hl])
      have hns' : ValidWord g ns := fun l hl => hns l (by simp [hl])
      cases hr1 : andGate g c y with
      | mk g1 sel =>
        have he1 : Extends g g1 := by have := andGate_extends g c y; rw [hr1] at this; exact this
        have hwf1 : WellFormed g1 := by have := andGate_wf hwf hc hy; rw [hr1] at this; exact this
        have hv1 : ValidLit g1 sel := by have := andGate_valid g c y; rw [hr1] at this; exact this
        cases hr2 : andGate g1 (negate c) n with
        | mk g2 oth =>
          have he2 : Extends g1 g2 := by have := andGate_extends g1 (negate c) n; rw [hr2] at this; exact this
          have hwf2 : WellFormed g2 := by have := andGate_wf hwf1 (negate_valid (hc.mono he1)) (hn.mono he1); rw [hr2] at this; exact this
          have hv2 : ValidLit g2 oth := by have := andGate_valid g1 (negate c) n; rw [hr2] at this; exact this
          cases hr3 : orGate g2 sel oth with
          | mk g3 bit =>
            have he3 : Extends g2 g3 := by have := orGate_extends g2 sel oth; rw [hr3] at this; exact this
            have hwf3 : WellFormed g3 := by have := orGate_wf hwf2 (hv1.mono he2) hv2; rw [hr3] at this; exact this
            have hv3 : ValidLit g3 bit := by have := orGate_valid g2 sel oth; rw [hr3] at this; exact this
            have he13 : Extends g g3 := he1.trans (he2.trans he3)
            have hrec := ih hwf3 (hc.mono he13) hlen' (hys'.mono he13) (hns'.mono he13)
            obtain ⟨he4, hwf4, hv4, hlen4, heval4⟩ := hrec
            refine ⟨?_, ?_, ?_, ?_, ?_⟩
            · simp only [selectWord, hr1, hr2, hr3]; exact he13.trans he4
            · simp only [selectWord, hr1, hr2, hr3]; exact hwf4
            · intro l hl
              simp only [selectWord, hr1, hr2, hr3] at hl ⊢
              rcases List.mem_cons.mp hl with rfl | hmem
              · exact hv3.mono he4
              · exact hv4 l hmem
            · simp only [selectWord, hr1, hr2, hr3, List.length_cons, hlen4]
            · intro env
              have hsw : selectWord g c (y :: ys) (n :: ns) =
                  ((selectWord g3 c ys ns).1, bit :: (selectWord g3 c ys ns).2) := by
                simp only [selectWord, hr1, hr2, hr3]
              rw [hsw]
              simp only [evalWord, BitVec.toNat_concat]
              have hbit : evalLit (selectWord g3 c ys ns).1 env bit =
                  if evalLit g env c then evalLit g env y else evalLit g env n := by
                rw [evalLit_extends he4 hwf3 env hv3]
                have ho := orGate_eval hwf2 env (hv1.mono he2) hv2; rw [hr3] at ho
                have ha1 := andGate_eval hwf env hc hy; rw [hr1] at ha1
                have ha2 := andGate_eval hwf1 env (negate_valid (hc.mono he1)) (hn.mono he1); rw [hr2] at ha2
                rw [ho, evalLit_extends he2 hwf1 env hv1, ha1, ha2,
                    negate_eval, evalLit_extends he1 hwf env hc, evalLit_extends he1 hwf env hn]
                cases evalLit g env c <;> cases evalLit g env y <;> cases evalLit g env n <;> rfl
              have hrest := heval4 env
              rw [evalLit_extends he13 hwf env hc,
                  evalWord_extends he13 hwf env hys',
                  evalWord_extends he13 hwf env hns'] at hrest
              rw [hbit, hrest]
              cases evalLit g env c <;> simp

theorem selectWord_eval {g : AIG} (hwf : WellFormed g) {c : Nat} (hc : ValidLit g c)
    {ys ns : List Nat} (hlen : ys.length = ns.length)
    (hys : ValidWord g ys) (hns : ValidWord g ns) (env : Nat → Bool) :
    (evalWord (selectWord g c ys ns).1 env (selectWord g c ys ns).2).toNat =
      if evalLit g env c then (evalWord g env ys).toNat else (evalWord g env ns).toNat :=
  (selectWord_spec hwf hc hlen hys hns).2.2.2.2 env

/-- Bitwise complement (`terms.ves:182`). -/
def complementWord (ws : List Nat) : List Nat := ws.map negate

theorem complementWord_eval (g : AIG) (env : Nat → Bool) (ws : List Nat) :
    (evalWord g env (complementWord ws)).toNat = (~~~(evalWord g env ws)).toNat := by
  induction ws with
  | nil =>
    show (evalWord g env []).toNat = (~~~(evalWord g env [])).toNat
    simp [evalWord]
  | cons b bs ih =>
    show ((evalWord g env (complementWord bs)).concat (evalLit g env (negate b))).toNat =
      (~~~((evalWord g env bs).concat (evalLit g env b))).toNat
    have hnot : ~~~((evalWord g env bs).concat (evalLit g env b)) =
        (~~~(evalWord g env bs)).concat (!evalLit g env b) := by
      apply BitVec.eq_of_getLsbD_eq
      intro i
      cases i with
      | zero => simp
      | succ k => simp
    rw [hnot, BitVec.toNat_concat, BitVec.toNat_concat, negate_eval, ih]

inductive BitwiseOp
  | bitAnd
  | bitOr
  | bitXor

/-- `bitwise` (`bitvec.ves:288`): bitwise AND / OR / XOR on equal-length words. -/
def bitwiseWord (op : BitwiseOp) (g : AIG) : List Nat → List Nat → AIG × List Nat
  | [], _ => (g, [])
  | _, [] => (g, [])
  | a :: as, b :: bs =>
    let (g1, bit) := match op with
      | .bitAnd => andGate g a b
      | .bitOr => orGate g a b
      | .bitXor => xorGate g a b
    let (g2, rest) := bitwiseWord op g1 as bs
    (g2, bit :: rest)

theorem bitwise_spec (op : BitwiseOp) {g : AIG} (hwf : WellFormed g)
    {as bs : List Nat} (hlen : as.length = bs.length)
    (has : ValidWord g as) (hbs : ValidWord g bs) :
    let r := bitwiseWord op g as bs
    Extends g r.1 ∧ WellFormed r.1 ∧ ValidWord r.1 r.2 ∧ r.2.length = as.length ∧
    ∀ env, (evalWord r.1 env r.2).toNat =
      match op with
      | .bitAnd => (evalWord g env as &&& (evalWord g env bs).cast hlen.symm).toNat
      | .bitOr => (evalWord g env as ||| (evalWord g env bs).cast hlen.symm).toNat
      | .bitXor => (evalWord g env as ^^^ (evalWord g env bs).cast hlen.symm).toNat := by
  induction as generalizing g bs with
  | nil =>
    cases bs with
    | nil =>
      refine ⟨Extends.refl g, hwf, by simp [bitwiseWord, ValidWord], rfl, fun env => ?_⟩
      cases op <;> simp [bitwiseWord, evalWord]
    | cons _ _ => simp at hlen
  | cons a as ih =>
    cases bs with
    | nil => simp at hlen
    | cons b bs =>
      have hlen' : as.length = bs.length := by simpa using hlen
      have ha : ValidLit g a := has a (by simp)
      have hb : ValidLit g b := hbs b (by simp)
      have has' : ValidWord g as := fun l hl => has l (by simp [hl])
      have hbs' : ValidWord g bs := fun l hl => hbs l (by simp [hl])
      have hstep : ∃ (g1 : AIG) (bit : Nat),
          (match op with | .bitAnd => andGate g a b | .bitOr => orGate g a b | .bitXor => xorGate g a b) = (g1, bit) ∧
          Extends g g1 ∧ WellFormed g1 ∧ ValidLit g1 bit ∧
          ∀ env, evalLit g1 env bit =
            match op with
            | .bitAnd => evalLit g env a && evalLit g env b
            | .bitOr => evalLit g env a || evalLit g env b
            | .bitXor => evalLit g env a ^^ evalLit g env b := by
        cases op with
        | bitAnd => exact ⟨_, _, rfl, andGate_extends g a b, andGate_wf hwf ha hb, andGate_valid g a b, fun env => andGate_eval hwf env ha hb⟩
        | bitOr => exact ⟨_, _, rfl, orGate_extends g a b, orGate_wf hwf ha hb, orGate_valid g a b, fun env => orGate_eval hwf env ha hb⟩
        | bitXor => exact ⟨_, _, rfl, xorGate_extends g a b, xorGate_wf hwf ha hb, xorGate_valid g a b, fun env => xorGate_eval hwf env ha hb⟩
      obtain ⟨g1, bit, hpair, he1, hwf1, hv1, hev1⟩ := hstep
      have hrec := ih hwf1 hlen' (has'.mono he1) (hbs'.mono he1)
      obtain ⟨he2, hwf2, hv2, hlen2, hev2⟩ := hrec
      have hbw : bitwiseWord op g (a :: as) (b :: bs) =
          ((bitwiseWord op g1 as bs).1, bit :: (bitwiseWord op g1 as bs).2) := by
        cases op <;> simp only [bitwiseWord] at hpair <;> simp only [bitwiseWord, hpair]
      rw [hbw]
      refine ⟨he1.trans he2, hwf2, ?_, by simp [hlen2], ?_⟩
      · intro l hl
        rcases List.mem_cons.mp hl with rfl | hmem
        · exact hv1.mono he2
        · exact hv2 l hmem
      · intro env
        simp only [evalWord, BitVec.toNat_concat]
        rw [evalLit_extends he2 hwf1 env hv1, hev1 env]
        have hrest := hev2 env
        rw [evalWord_extends he1 hwf env has', evalWord_extends he1 hwf env hbs'] at hrest
        cases op with
        | bitAnd =>
          have hcat : (evalWord g env as).concat (evalLit g env a) &&&
              ((evalWord g env bs).concat (evalLit g env b)).cast hlen.symm =
              ((evalWord g env as) &&& (evalWord g env bs).cast hlen'.symm).concat
                (evalLit g env a && evalLit g env b) := by
            apply BitVec.eq_of_getLsbD_eq; intro i; cases i <;> simp
          rw [hcat, BitVec.toNat_concat, hrest]
        | bitOr =>
          have hcat : (evalWord g env as).concat (evalLit g env a) |||
              ((evalWord g env bs).concat (evalLit g env b)).cast hlen.symm =
              ((evalWord g env as) ||| (evalWord g env bs).cast hlen'.symm).concat
                (evalLit g env a || evalLit g env b) := by
            apply BitVec.eq_of_getLsbD_eq; intro i; cases i <;> simp
          rw [hcat, BitVec.toNat_concat, hrest]
        | bitXor =>
          have hcat : (evalWord g env as).concat (evalLit g env a) ^^^
              ((evalWord g env bs).concat (evalLit g env b)).cast hlen.symm =
              ((evalWord g env as) ^^^ (evalWord g env bs).cast hlen'.symm).concat
                (evalLit g env a ^^ evalLit g env b) := by
            apply BitVec.eq_of_getLsbD_eq; intro i; cases i <;> simp
          rw [hcat, BitVec.toNat_concat, hrest]

theorem bitwise_eval (op : BitwiseOp) {g : AIG} (hwf : WellFormed g)
    {as bs : List Nat} (hlen : as.length = bs.length)
    (has : ValidWord g as) (hbs : ValidWord g bs) (env : Nat → Bool) :
    (evalWord (bitwiseWord op g as bs).1 env (bitwiseWord op g as bs).2).toNat =
      match op with
      | .bitAnd => (evalWord g env as &&& (evalWord g env bs).cast hlen.symm).toNat
      | .bitOr => (evalWord g env as ||| (evalWord g env bs).cast hlen.symm).toNat
      | .bitXor => (evalWord g env as ^^^ (evalWord g env bs).cast hlen.symm).toNat :=
  (bitwise_spec op hwf hlen has hbs).2.2.2.2 env

/-- Ripple-carry adder with incoming carry literal `cin` (`bitvec.ves:140-164`). -/
def addCarry (g : AIG) (cin : Nat) : List Nat → List Nat → AIG × List Nat
  | [], _ => (g, [])
  | _, [] => (g, [])
  | a :: as, b :: bs =>
    let (g1, partialSum) := xorGate g a b
    let (g2, sumBit) := xorGate g1 partialSum cin
    let (g3, both) := andGate g2 a b
    let (g4, prop) := andGate g3 partialSum cin
    let (g5, cout) := orGate g4 both prop
    let (g6, rest) := addCarry g5 cout as bs
    (g6, sumBit :: rest)

theorem addCarry_spec {g : AIG} (hwf : WellFormed g) {cin : Nat} (hcin : ValidLit g cin)
    {as bs : List Nat} (hlen : as.length = bs.length)
    (has : ValidWord g as) (hbs : ValidWord g bs) :
    let r := addCarry g cin as bs
    Extends g r.1 ∧ WellFormed r.1 ∧ ValidWord r.1 r.2 ∧ r.2.length = as.length ∧
    ∀ env, (evalWord r.1 env r.2).toNat =
      ((evalWord g env as).toNat + (evalWord g env bs).toNat + (evalLit g env cin).toNat) %
        2 ^ as.length := by
  induction as generalizing g cin bs with
  | nil =>
    cases bs with
    | nil =>
      refine ⟨Extends.refl g, hwf, by simp [addCarry, ValidWord], rfl, fun env => ?_⟩
      simp [addCarry, evalWord, Nat.mod_one]
    | cons _ _ => simp at hlen
  | cons a as ih =>
    cases bs with
    | nil => simp at hlen
    | cons b bs =>
      have hlen' : as.length = bs.length := by simpa using hlen
      have ha : ValidLit g a := has a (by simp)
      have hb : ValidLit g b := hbs b (by simp)
      have has' : ValidWord g as := fun l hl => has l (by simp [hl])
      have hbs' : ValidWord g bs := fun l hl => hbs l (by simp [hl])
      cases hr1 : xorGate g a b with
      | mk g1 partialSum =>
        have he1 : Extends g g1 := by have := xorGate_extends g a b; rw [hr1] at this; exact this
        have hwf1 : WellFormed g1 := by have := xorGate_wf hwf ha hb; rw [hr1] at this; exact this
        have hv1 : ValidLit g1 partialSum := by have := xorGate_valid g a b; rw [hr1] at this; exact this
        cases hr2 : xorGate g1 partialSum cin with
        | mk g2 sumBit =>
          have he2 : Extends g1 g2 := by have := xorGate_extends g1 partialSum cin; rw [hr2] at this; exact this
          have hwf2 : WellFormed g2 := by have := xorGate_wf hwf1 hv1 (hcin.mono he1); rw [hr2] at this; exact this
          have hv2 : ValidLit g2 sumBit := by have := xorGate_valid g1 partialSum cin; rw [hr2] at this; exact this
          have he12 := he1.trans he2
          cases hr3 : andGate g2 a b with
          | mk g3 both =>
            have he3 : Extends g2 g3 := by have := andGate_extends g2 a b; rw [hr3] at this; exact this
            have hwf3 : WellFormed g3 := by have := andGate_wf hwf2 (ha.mono he12) (hb.mono he12); rw [hr3] at this; exact this
            have hv3 : ValidLit g3 both := by have := andGate_valid g2 a b; rw [hr3] at this; exact this
            have he23 := he2.trans he3
            have he13 := he12.trans he3
            cases hr4 : andGate g3 partialSum cin with
            | mk g4 prop =>
              have he4 : Extends g3 g4 := by have := andGate_extends g3 partialSum cin; rw [hr4] at this; exact this
              have hwf4 : WellFormed g4 := by have := andGate_wf hwf3 (hv1.mono he23) (hcin.mono he13); rw [hr4] at this; exact this
              have hv4 : ValidLit g4 prop := by have := andGate_valid g3 partialSum cin; rw [hr4] at this; exact this
              cases hr5 : orGate g4 both prop with
              | mk g5 cout =>
                have he5 : Extends g4 g5 := by have := orGate_extends g4 both prop; rw [hr5] at this; exact this
                have hwf5 : WellFormed g5 := by have := orGate_wf hwf4 (hv3.mono he4) hv4; rw [hr5] at this; exact this
                have hv5 : ValidLit g5 cout := by have := orGate_valid g4 both prop; rw [hr5] at this; exact this
                have he15 : Extends g g5 := he13.trans (he4.trans he5)
                have he25 : Extends g2 g5 := he3.trans (he4.trans he5)
                have hrec := ih hwf5 hv5 hlen' (has'.mono he15) (hbs'.mono he15)
                obtain ⟨he6, hwf6, hv6, hlen6, hev6⟩ := hrec
                have hstep : addCarry g cin (a :: as) (b :: bs) =
                    ((addCarry g5 cout as bs).1, sumBit :: (addCarry g5 cout as bs).2) := by
                  simp [addCarry, hr1, hr2, hr3, hr4, hr5]
                rw [hstep]
                refine ⟨he15.trans he6, hwf6, ?_, by simp [hlen6], ?_⟩
                · intro l hl
                  rcases List.mem_cons.mp hl with rfl | hmem
                  · exact (hv2.mono he25).mono he6
                  · exact hv6 l hmem
                · intro env
                  simp only [evalWord, BitVec.toNat_concat]
                  have hev_x1 := xorGate_eval hwf env ha hb; rw [hr1] at hev_x1
                  have hev_x2 := xorGate_eval hwf1 env hv1 (hcin.mono he1); rw [hr2] at hev_x2
                  have hev_a3 := andGate_eval hwf2 env (ha.mono he12) (hb.mono he12); rw [hr3] at hev_a3
                  have hev_a4 := andGate_eval hwf3 env (hv1.mono he23) (hcin.mono he13); rw [hr4] at hev_a4
                  have hev_o5 := orGate_eval hwf4 env (hv3.mono he4) hv4; rw [hr5] at hev_o5
                  have hsum : evalLit (addCarry g5 cout as bs).1 env sumBit =
                      ((evalLit g env a ^^ evalLit g env b) ^^ evalLit g env cin) := by
                    rw [evalLit_extends he6 hwf5 env (hv2.mono he25),
                        evalLit_extends he25 hwf2 env hv2,
                        hev_x2, hev_x1, evalLit_extends he1 hwf env hcin]
                  have hcout : evalLit g5 env cout =
                      ((evalLit g env a && evalLit g env b) ||
                        ((evalLit g env a ^^ evalLit g env b) && evalLit g env cin)) := by
                    rw [hev_o5, evalLit_extends he4 hwf3 env hv3,
                        hev_a3, evalLit_extends he12 hwf env ha, evalLit_extends he12 hwf env hb,
                        hev_a4, evalLit_extends he23 hwf1 env hv1, hev_x1,
                        evalLit_extends he13 hwf env hcin]
                  have hrest := hev6 env
                  rw [evalWord_extends he15 hwf env has',
                      evalWord_extends he15 hwf env hbs',
                      hcout] at hrest
                  rw [hsum, hrest]
                  have hbit : ∀ x y z : Bool,
                      x.toNat + y.toNat + z.toNat =
                        2 * ((x && y) || ((x ^^ y) && z)).toNat + ((x ^^ y) ^^ z).toNat := by
                    decide
                  have hpow : 2 ^ (as.length + 1) = 2 * 2 ^ as.length := by
                    simp [Nat.pow_succ, Nat.mul_comm]
                  rw [List.length_cons, hpow]
                  have hb0 := hbit (evalLit g env a) (evalLit g env b) (evalLit g env cin)
                  have hmod : ∀ (A B : Nat) (s : Bool),
                      (A % B) * 2 + s.toNat = (2 * A + s.toNat) % (2 * B) := by
                    intro A B s
                    rcases Nat.eq_zero_or_pos B with rfl | hB
                    · simp only [Nat.mul_zero, Nat.mod_zero]
                      omega
                    · have hr := Nat.mod_lt A hB
                      have hs := Bool.toNat_le s
                      have hq := Nat.div_add_mod A B
                      have h3 : (2 * B) * (A / B) = 2 * (B * (A / B)) := Nat.mul_assoc 2 B _
                      have h2 : 2 * A + s.toNat = (2 * (A % B) + s.toNat) + (2 * B) * (A / B) := by
                        rw [h3]
                        omega
                      have hlt : 2 * (A % B) + s.toNat < 2 * B := by omega
                      rw [h2, Nat.add_mul_mod_self_left, Nat.mod_eq_of_lt hlt]
                      omega
                  rw [hmod]
                  congr 1
                  omega

def addWrapping (g : AIG) (as bs : List Nat) : AIG × List Nat :=
  let (g1, zero) := falsityGate g
  addCarry g1 zero as bs

theorem addWrapping_eval {g : AIG} (hwf : WellFormed g) (hin : 1 ≤ g.inputs)
    {as bs : List Nat} (hlen : as.length = bs.length)
    (has : ValidWord g as) (hbs : ValidWord g bs) (env : Nat → Bool) :
    (evalWord (addWrapping g as bs).1 env (addWrapping g as bs).2).toNat =
      (evalWord g env as + (evalWord g env bs).cast hlen.symm).toNat := by
  unfold addWrapping
  have hwf1 : WellFormed (falsityGate g).1 :=
    andGate_wf hwf (by simp [ValidLit, mkLit]; omega) (by simp [ValidLit, mkLit]; omega)
  have he1 : Extends g (falsityGate g).1 := andGate_extends _ _ _
  have hv1 : ValidLit (falsityGate g).1 (falsityGate g).2 := andGate_valid _ _ _
  have hspec := addCarry_spec hwf1 hv1 hlen (has.mono he1) (hbs.mono he1)
  have hev := hspec.2.2.2.2 env
  rw [evalWord_extends he1 hwf env has, evalWord_extends he1 hwf env hbs,
      falsity_eval hwf hin env] at hev
  simpa [BitVec.toNat_add] using hev

def subWrapping (g : AIG) (as bs : List Nat) : AIG × List Nat :=
  let (g1, one) := truthGate g
  addCarry g1 one as (complementWord bs)

theorem subWrapping_eval {g : AIG} (hwf : WellFormed g) (hin : 1 ≤ g.inputs)
    {as bs : List Nat} (hlen : as.length = bs.length)
    (has : ValidWord g as) (hbs : ValidWord g bs) (env : Nat → Bool) :
    (evalWord (subWrapping g as bs).1 env (subWrapping g as bs).2).toNat =
      (evalWord g env as - (evalWord g env bs).cast hlen.symm).toNat := by
  unfold subWrapping
  have hwf1 : WellFormed (truthGate g).1 :=
    andGate_wf hwf (by simp [ValidLit, mkLit]; omega) (by simp [ValidLit, mkLit]; omega)
  have he1 : Extends g (truthGate g).1 := andGate_extends _ _ _
  have hv1 : ValidLit (truthGate g).1 (truthGate g).2 := negate_valid (andGate_valid _ _ _)
  have hbs_comp : ValidWord (truthGate g).1 (complementWord bs) := by
    intro l hl
    simp only [complementWord, List.mem_map] at hl
    obtain ⟨b, hb, rfl⟩ := hl
    exact negate_valid ((hbs b hb).mono he1)
  have hlen_c : as.length = (complementWord bs).length := by simp [complementWord, hlen]
  have hspec := addCarry_spec hwf1 hv1 hlen_c (has.mono he1) hbs_comp
  have hev := hspec.2.2.2.2 env
  rw [evalWord_extends he1 hwf env has, complementWord_eval,
      evalWord_extends he1 hwf env hbs, truth_eval hwf hin env] at hev
  rw [hev]
  have hnot : (~~~(evalWord g env bs)).toNat = 2 ^ bs.length - 1 - (evalWord g env bs).toNat := by
    rw [BitVec.toNat_not]
  have hpow_eq : 2 ^ bs.length = 2 ^ as.length := by rw [hlen]
  rw [hnot, hpow_eq]
  have hsub : (evalWord g env as - (evalWord g env bs).cast hlen.symm).toNat =
      ((evalWord g env as).toNat + (2 ^ as.length - (evalWord g env bs).toNat)) % 2 ^ as.length := by
    rw [BitVec.toNat_sub]
    simp [BitVec.toNat_cast, Nat.add_comm]
  rw [hsub]
  have hlt_b : (evalWord g env bs).toNat < 2 ^ as.length := by
    rw [hlen]; exact (evalWord g env bs).isLt
  have hpos : 1 ≤ 2 ^ as.length := Nat.pow_pos (by omega)
  congr 1
  simp only [Bool.toNat_true]
  omega

/-- Word equality (`bitvec.ves:234`): `¬ ⋁_i (a_i ⊕ b_i)`. -/
def anyDiff (g : AIG) (acc : Nat) : List Nat → List Nat → AIG × Nat
  | [], _ => (g, acc)
  | _, [] => (g, acc)
  | a :: as, b :: bs =>
    let (g1, diff) := xorGate g a b
    let (g2, acc') := orGate g1 acc diff
    anyDiff g2 acc' as bs

theorem anyDiff_spec {g : AIG} (hwf : WellFormed g) {acc : Nat} (hacc : ValidLit g acc)
    {as bs : List Nat} (hlen : as.length = bs.length)
    (has : ValidWord g as) (hbs : ValidWord g bs) :
    let r := anyDiff g acc as bs
    Extends g r.1 ∧ WellFormed r.1 ∧ ValidLit r.1 r.2 ∧
    ∀ env, evalLit r.1 env r.2 =
      (evalLit g env acc || decide ((evalWord g env as).toNat ≠ (evalWord g env bs).toNat)) := by
  induction as generalizing g acc bs with
  | nil =>
    cases bs with
    | nil =>
      refine ⟨Extends.refl g, hwf, hacc, fun env => ?_⟩
      simp [anyDiff, evalWord]
    | cons _ _ => simp at hlen
  | cons a as ih =>
    cases bs with
    | nil => simp at hlen
    | cons b bs =>
      have hlen' : as.length = bs.length := by simpa using hlen
      have ha := has a (by simp)
      have hb := hbs b (by simp)
      have has' : ValidWord g as := fun l hl => has l (by simp [hl])
      have hbs' : ValidWord g bs := fun l hl => hbs l (by simp [hl])
      let r1 := xorGate g a b
      have he1 := xorGate_extends g a b
      have hwf1 := xorGate_wf hwf ha hb
      have hv1 := xorGate_valid g a b
      let r2 := orGate r1.1 acc r1.2
      have he2 := orGate_extends r1.1 acc r1.2
      have hwf2 := orGate_wf hwf1 (hacc.mono he1) hv1
      have hv2 := orGate_valid r1.1 acc r1.2
      have he12 := he1.trans he2
      have hrec := ih hwf2 hv2 hlen' (has'.mono he12) (hbs'.mono he12)
      obtain ⟨he3, hwf3, hv3, hev3⟩ := hrec
      refine ⟨he12.trans he3, hwf3, hv3, fun env => ?_⟩
      simp only [anyDiff]
      rw [hev3 env, evalWord_extends he12 hwf env has', evalWord_extends he12 hwf env hbs']
      have hacc' : evalLit r2.1 env r2.2 =
          (evalLit g env acc || (evalLit g env a ^^ evalLit g env b)) := by
        simp only [r2, r1]
        rw [orGate_eval hwf1 env (hacc.mono he1) hv1,
            evalLit_extends he1 hwf env hacc,
            xorGate_eval hwf env ha hb]
      rw [hacc']
      simp only [evalWord, BitVec.toNat_concat]
      cases h1 : evalLit g env acc <;> cases h2 : evalLit g env a <;> cases h3 : evalLit g env b <;>
        by_cases heq : (evalWord g env as).toNat = (evalWord g env bs).toNat <;>
        simp [heq] <;> omega

def equalWord (g : AIG) (as bs : List Nat) : AIG × Nat :=
  let (g1, f) := falsityGate g
  let (g2, diff) := anyDiff g1 f as bs
  (g2, negate diff)

theorem equal_eval {g : AIG} (hwf : WellFormed g) (hin : 1 ≤ g.inputs)
    {as bs : List Nat} (hlen : as.length = bs.length)
    (has : ValidWord g as) (hbs : ValidWord g bs) (env : Nat → Bool) :
    evalLit (equalWord g as bs).1 env (equalWord g as bs).2 =
      decide (evalWord g env as = (evalWord g env bs).cast hlen.symm) := by
  unfold equalWord
  have hwf1 : WellFormed (falsityGate g).1 :=
    andGate_wf hwf (by simp [ValidLit, mkLit]; omega) (by simp [ValidLit, mkLit]; omega)
  have he1 : Extends g (falsityGate g).1 := andGate_extends _ _ _
  have hv1 : ValidLit (falsityGate g).1 (falsityGate g).2 := andGate_valid _ _ _
  have hspec := anyDiff_spec hwf1 hv1 hlen (has.mono he1) (hbs.mono he1)
  rw [negate_eval, hspec.2.2.2 env, falsity_eval hwf hin env,
      evalWord_extends he1 hwf env has, evalWord_extends he1 hwf env hbs]
  simp only [Bool.false_or]
  by_cases h : evalWord g env as = (evalWord g env bs).cast hlen.symm
  · have hn : (evalWord g env as).toNat = (evalWord g env bs).toNat := by
      have := congrArg BitVec.toNat h
      simpa [BitVec.toNat_cast] using this
    simp [h, hn]
  · have hn : (evalWord g env as).toNat ≠ (evalWord g env bs).toNat := by
      intro heq
      apply h
      apply BitVec.eq_of_toNat_eq
      simpa [BitVec.toNat_cast] using heq
    simp [h, hn]

/-- Unsigned less-than (`bitvec.ves:248`), LSB-to-MSB scan. -/
def unsignedLessAux (g : AIG) (acc : Nat) : List Nat → List Nat → AIG × Nat
  | [], _ => (g, acc)
  | _, [] => (g, acc)
  | a :: as, b :: bs =>
    let (g1, uneq) := xorGate g a b
    let (g2, lower) := andGate g1 (negate a) b
    let (g3, tied) := andGate g2 (negate uneq) acc
    let (g4, acc') := orGate g3 lower tied
    unsignedLessAux g4 acc' as bs

theorem unsignedLessAux_spec {g : AIG} (hwf : WellFormed g) {acc : Nat} (hacc : ValidLit g acc)
    {as bs : List Nat} (hlen : as.length = bs.length)
    (has : ValidWord g as) (hbs : ValidWord g bs) :
    let r := unsignedLessAux g acc as bs
    Extends g r.1 ∧ WellFormed r.1 ∧ ValidLit r.1 r.2 ∧
    ∀ env, evalLit r.1 env r.2 =
      decide ((evalWord g env as).toNat < (evalWord g env bs).toNat ∨
        ((evalWord g env as).toNat = (evalWord g env bs).toNat ∧ evalLit g env acc = true)) := by
  induction as generalizing g acc bs with
  | nil =>
    cases bs with
    | nil =>
      refine ⟨Extends.refl g, hwf, hacc, fun env => ?_⟩
      cases h : evalLit g env acc <;> simp [unsignedLessAux, evalWord, h]
    | cons _ _ => simp at hlen
  | cons a as ih =>
    cases bs with
    | nil => simp at hlen
    | cons b bs =>
      have hlen' : as.length = bs.length := by simpa using hlen
      have ha := has a (by simp)
      have hb := hbs b (by simp)
      have has' : ValidWord g as := fun l hl => has l (by simp [hl])
      have hbs' : ValidWord g bs := fun l hl => hbs l (by simp [hl])
      let r1 := xorGate g a b
      have he1 := xorGate_extends g a b
      have hwf1 := xorGate_wf hwf ha hb
      have hv1 := xorGate_valid g a b
      let r2 := andGate r1.1 (negate a) b
      have he2 := andGate_extends r1.1 (negate a) b
      have hwf2 := andGate_wf hwf1 (negate_valid (ha.mono he1)) (hb.mono he1)
      have hv2 := andGate_valid r1.1 (negate a) b
      let r3 := andGate r2.1 (negate r1.2) acc
      have he12 := he1.trans he2
      have he3 := andGate_extends r2.1 (negate r1.2) acc
      have hwf3 := andGate_wf hwf2 (negate_valid (hv1.mono he2)) (hacc.mono he12)
      have hv3 := andGate_valid r2.1 (negate r1.2) acc
      let r4 := orGate r3.1 r2.2 r3.2
      have he4 := orGate_extends r3.1 r2.2 r3.2
      have hwf4 := orGate_wf hwf3 (hv2.mono he3) hv3
      have hv4 := orGate_valid r3.1 r2.2 r3.2
      have he14 := he12.trans (he3.trans he4)
      have hrec := ih hwf4 hv4 hlen' (has'.mono he14) (hbs'.mono he14)
      obtain ⟨he5, hwf5, hv5, hev5⟩ := hrec
      refine ⟨he14.trans he5, hwf5, hv5, fun env => ?_⟩
      simp only [unsignedLessAux]
      rw [hev5 env, evalWord_extends he14 hwf env has', evalWord_extends he14 hwf env hbs']
      have hacc' : evalLit r4.1 env r4.2 =
          ((!evalLit g env a && evalLit g env b) ||
            (!(evalLit g env a ^^ evalLit g env b) && evalLit g env acc)) := by
        simp only [r4, r3, r2, r1]
        rw [orGate_eval hwf3 env (hv2.mono he3) hv3,
            evalLit_extends he3 hwf2 env hv2,
            andGate_eval hwf1 env (negate_valid (ha.mono he1)) (hb.mono he1),
            negate_eval, evalLit_extends he1 hwf env ha, evalLit_extends he1 hwf env hb,
            andGate_eval hwf2 env (negate_valid (hv1.mono he2)) (hacc.mono he12),
            negate_eval, evalLit_extends he2 hwf1 env hv1,
            xorGate_eval hwf env ha hb,
            evalLit_extends he12 hwf env hacc]
      rw [hacc']
      simp only [evalWord, BitVec.toNat_concat]
      apply Bool.eq_iff_iff.mpr
      simp only [decide_eq_true_eq]
      cases evalLit g env a <;> cases evalLit g env b <;> cases evalLit g env acc <;>
        simp <;> omega

def unsignedLessWord (g : AIG) (as bs : List Nat) : AIG × Nat :=
  let (g1, f) := falsityGate g
  unsignedLessAux g1 f as bs

theorem unsignedLess_eval {g : AIG} (hwf : WellFormed g) (hin : 1 ≤ g.inputs)
    {as bs : List Nat} (hlen : as.length = bs.length)
    (has : ValidWord g as) (hbs : ValidWord g bs) (env : Nat → Bool) :
    evalLit (unsignedLessWord g as bs).1 env (unsignedLessWord g as bs).2 =
      decide (evalWord g env as < (evalWord g env bs).cast hlen.symm) := by
  unfold unsignedLessWord
  have hwf1 : WellFormed (falsityGate g).1 :=
    andGate_wf hwf (by simp [ValidLit, mkLit]; omega) (by simp [ValidLit, mkLit]; omega)
  have he1 : Extends g (falsityGate g).1 := andGate_extends _ _ _
  have hv1 : ValidLit (falsityGate g).1 (falsityGate g).2 := andGate_valid _ _ _
  have hspec := unsignedLessAux_spec hwf1 hv1 hlen (has.mono he1) (hbs.mono he1)
  rw [hspec.2.2.2 env, falsity_eval hwf hin env,
      evalWord_extends he1 hwf env has, evalWord_extends he1 hwf env hbs]
  simp [BitVec.lt_def, BitVec.toNat_cast]

/-- Flip the most-significant (last) bit of a nonempty LSB-first word (`bitvec.ves:270`). -/
def flipSignBit : List Nat → List Nat
  | [] => []
  | [b] => [negate b]
  | b :: bs => b :: flipSignBit bs

theorem flipSignBit_length (ws : List Nat) : (flipSignBit ws).length = ws.length := by
  induction ws with
  | nil => rfl
  | cons b bs ih =>
    cases bs with
    | nil => rfl
    | cons b2 bs2 => simp [flipSignBit, ih]

theorem flipSignBit_valid {g : AIG} {ws : List Nat} (hv : ValidWord g ws) :
    ValidWord g (flipSignBit ws) := by
  induction ws with
  | nil => exact hv
  | cons b bs ih =>
    cases bs with
    | nil =>
      intro l hl
      simp only [flipSignBit, List.mem_singleton] at hl
      subst hl
      exact negate_valid (hv b (by simp))
    | cons b2 bs2 =>
      intro l hl
      simp only [flipSignBit, List.mem_cons] at hl
      rcases hl with rfl | hmem
      · exact hv l (by simp)
      · exact ih (fun x hx => hv x (by simp [hx])) l hmem

theorem flipSignBit_toNat (g : AIG) (env : Nat → Bool) {ws : List Nat} (hne : ws ≠ []) :
    (evalWord g env (flipSignBit ws)).toNat =
      ((evalWord g env ws).toInt + (2 ^ (ws.length - 1) : Nat)).toNat := by
  induction ws with
  | nil => contradiction
  | cons b bs ih =>
    cases bs with
    | nil =>
      simp only [flipSignBit, evalWord, List.length_singleton, Nat.sub_self, Nat.pow_zero]
      rw [negate_eval]
      cases evalLit g env b <;> decide
    | cons b2 bs2 =>
      have hne' : b2 :: bs2 ≠ [] := by simp
      have hrec := ih hne'
      simp only [flipSignBit, evalWord, BitVec.toNat_concat]
      rw [hrec]
      have hlen : (b :: b2 :: bs2).length - 1 = (b2 :: bs2).length := by simp
      rw [hlen]
      have hpow_eq : 2 ^ (b2 :: bs2).length = 2 * 2 ^ ((b2 :: bs2).length - 1) := by
        simp [Nat.pow_succ, Nat.mul_comm]
      have htoInt : (((evalWord g env bs2).concat (evalLit g env b2)).concat (evalLit g env b)).toInt =
          2 * (evalWord g env (b2 :: bs2)).toInt + (evalLit g env b).toNat := by
        rw [BitVec.toInt_eq_toNat_cond, BitVec.toInt_eq_toNat_cond]
        simp only [evalWord, BitVec.toNat_concat, List.length_cons]
        have hpos : 0 < 2 ^ (b2 :: bs2).length := Nat.pow_pos (by omega)
        have hlt := (evalWord g env (b2 :: bs2)).isLt
        simp only [evalWord, BitVec.toNat_concat, List.length_cons] at hlt hpos
        have hb_le : (evalLit g env b).toNat ≤ 1 := by cases evalLit g env b <;> decide
        split <;> split <;> omega
      rw [htoInt]
      have hle := BitVec.le_toInt (evalWord g env (b2 :: bs2))
      have hle' : -((2 ^ ((b2 :: bs2).length - 1) : Nat) : Int) ≤ (evalWord g env (b2 :: bs2)).toInt := by
        simpa using hle
      have hb_nn : 0 ≤ ((evalLit g env b).toNat : Int) := by omega
      omega

def signedLessWord (g : AIG) (as bs : List Nat) : AIG × Nat :=
  unsignedLessWord g (flipSignBit as) (flipSignBit bs)

theorem signedLess_eval {g : AIG} (hwf : WellFormed g) (hin : 1 ≤ g.inputs)
    {as bs : List Nat} (hne : as ≠ []) (hlen : as.length = bs.length)
    (has : ValidWord g as) (hbs : ValidWord g bs) (env : Nat → Bool) :
    evalLit (signedLessWord g as bs).1 env (signedLessWord g as bs).2 =
      BitVec.slt (evalWord g env as) ((evalWord g env bs).cast hlen.symm) := by
  have hne_b : bs ≠ [] := by
    intro h; subst h; simp at hlen; exact hne hlen
  have hlen_f : (flipSignBit as).length = (flipSignBit bs).length := by
    rw [flipSignBit_length, flipSignBit_length, hlen]
  unfold signedLessWord
  rw [unsignedLess_eval hwf hin hlen_f (flipSignBit_valid has) (flipSignBit_valid hbs) env]
  simp only [BitVec.slt, BitVec.lt_def, BitVec.toNat_cast, toInt_cast]
  rw [flipSignBit_toNat g env hne, flipSignBit_toNat g env hne_b]
  have hpow : 2 ^ (as.length - 1) = 2 ^ (bs.length - 1) := by rw [hlen]
  rw [hpow]
  have ha := BitVec.le_toInt (evalWord g env as)
  have hb := BitVec.le_toInt (evalWord g env bs)
  have ha' : -((2 ^ (bs.length - 1) : Nat) : Int) ≤ (evalWord g env as).toInt := by
    rw [← hpow]; simpa using ha
  have hb' : -((2 ^ (bs.length - 1) : Nat) : Int) ≤ (evalWord g env bs).toInt := by
    simpa using hb
  apply Bool.eq_iff_iff.mpr
  simp only [decide_eq_true_eq]
  omega

/-- Zero/sign extend an LSB-first word by appending `extra` copies of `fill` (`terms.ves:190`). -/
def extendWord (ws : List Nat) (fill : Nat) (extra : Nat) : List Nat :=
  ws ++ List.replicate extra fill

theorem extendWord_length (ws : List Nat) (fill extra : Nat) :
    (extendWord ws fill extra).length = ws.length + extra := by
  simp [extendWord]

theorem evalWord_append (g : AIG) (env : Nat → Bool) (lo hi : List Nat) :
    (evalWord g env (lo ++ hi)).toNat =
      (evalWord g env hi).toNat * 2 ^ lo.length + (evalWord g env lo).toNat := by
  induction lo with
  | nil => simp [evalWord]
  | cons b bs ih =>
    simp only [List.cons_append, evalWord, BitVec.toNat_concat, List.length_cons, ih]
    have hpow : 2 ^ (bs.length + 1) = 2 ^ bs.length * 2 := Nat.pow_succ _ _
    rw [hpow, ← Nat.mul_assoc]
    omega

theorem evalWord_replicate_false (g : AIG) (env : Nat → Bool) {f : Nat}
    (hf : evalLit g env f = false) (k : Nat) :
    (evalWord g env (List.replicate k f)).toNat = 0 := by
  induction k with
  | zero => simp [evalWord]
  | succ k ih =>
    simp [List.replicate_succ, evalWord, BitVec.toNat_concat, hf, ih]

theorem evalWord_replicate_true (g : AIG) (env : Nat → Bool) {t : Nat}
    (ht : evalLit g env t = true) (k : Nat) :
    (evalWord g env (List.replicate k t)).toNat = 2 ^ k - 1 := by
  induction k with
  | zero => simp [evalWord]
  | succ k ih =>
    simp only [List.replicate_succ, evalWord, BitVec.toNat_concat, ht, Bool.toNat_true, ih]
    have hpos : 1 ≤ 2 ^ k := Nat.pow_pos (by omega)
    have hpow : 2 ^ (k + 1) = 2 ^ k * 2 := Nat.pow_succ _ _
    omega

theorem msb_eq_last_eval (g : AIG) (env : Nat → Bool) {ws : List Nat} (hne : ws ≠ []) :
    (evalWord g env ws).msb = evalLit g env (ws.getLast hne) := by
  induction ws with
  | nil => contradiction
  | cons b bs ih =>
    cases bs with
    | nil =>
      simp only [evalWord, List.getLast_singleton]
      rw [BitVec.msb_eq_getLsbD_last]
      simp
    | cons b2 bs2 =>
      simp only [evalWord, List.getLast_cons (by simp : b2 :: bs2 ≠ [])]
      rw [BitVec.msb_eq_getLsbD_last, ← ih (by simp), BitVec.msb_eq_getLsbD_last]
      simp [evalWord]

theorem zeroExtend_eval (g : AIG) (env : Nat → Bool) (ws : List Nat)
    {f : Nat} (hf : evalLit g env f = false) (extra : Nat) :
    (evalWord g env (extendWord ws f extra)).toNat =
      ((evalWord g env ws).zeroExtend (ws.length + extra)).toNat := by
  unfold extendWord
  rw [evalWord_append, evalWord_replicate_false g env hf extra, Nat.zero_mul, Nat.zero_add]
  simp [BitVec.zeroExtend, BitVec.toNat_setWidth_of_le (Nat.le_add_right ws.length extra)]

theorem signExtend_eval (g : AIG) (env : Nat → Bool) {ws : List Nat} (hne : ws ≠ []) (extra : Nat) :
    (evalWord g env (extendWord ws (ws.getLast hne) extra)).toInt =
      ((evalWord g env ws).signExtend (ws.length + extra)).toInt := by
  rw [BitVec.toInt_signExtend_of_le (Nat.le_add_right ws.length extra)]
  have hmsb := msb_eq_last_eval g env hne
  have hlen : (extendWord ws (ws.getLast hne) extra).length = ws.length + extra :=
    extendWord_length ws _ extra
  have hpos : 0 < ws.length := by cases ws with | nil => contradiction | cons _ _ => simp
  rw [BitVec.toInt_eq_toNat_cond, BitVec.toInt_eq_toNat_cond]
  unfold extendWord
  rw [evalWord_append]
  have hlt := (evalWord g env ws).isLt
  have hpow_add : 2 ^ (ws.length + extra) = 2 ^ extra * 2 ^ ws.length := by
    rw [Nat.pow_add, Nat.mul_comm]
  have hpow_w : 2 ^ ws.length = 2 * 2 ^ (ws.length - 1) := by
    cases h : ws.length with
    | zero => omega
    | succ k => simp [Nat.pow_succ, Nat.mul_comm]
  have hpow_ext : 2 ^ (ws.length + extra) = 2 * 2 ^ (ws.length + extra - 1) := by
    cases h : ws.length + extra with
    | zero => omega
    | succ k => simp [Nat.pow_succ, Nat.mul_comm]
  cases hsign : evalLit g env (ws.getLast hne) with
  | false =>
    rw [evalWord_replicate_false g env hsign extra, Nat.zero_mul, Nat.zero_add]
    have hmsb_f : (evalWord g env ws).msb = false := by rw [hmsb, hsign]
    have hlo : (evalWord g env ws).toNat < 2 ^ (ws.length - 1) := by
      have := BitVec.msb_eq_decide (evalWord g env ws)
      rw [hmsb_f] at this
      have hge : ¬ (2 ^ (ws.length - 1) ≤ (evalWord g env ws).toNat) := by
        intro h; simp [h] at this
      omega
    have hpow_le : 2 ^ ws.length ≤ 2 ^ (ws.length + extra) :=
      Nat.pow_le_pow_right (by omega) (Nat.le_add_right _ _)
    have hlen' : (ws ++ List.replicate extra (ws.getLast hne)).length = ws.length + extra := hlen
    rw [hlen']
    split <;> split <;> omega
  | true =>
    rw [evalWord_replicate_true g env hsign extra]
    have hmsb_t : (evalWord g env ws).msb = true := by rw [hmsb, hsign]
    have hhi : 2 ^ (ws.length - 1) ≤ (evalWord g env ws).toNat := by
      have := BitVec.msb_eq_decide (evalWord g env ws)
      rw [hmsb_t] at this
      exact of_decide_eq_true this.symm
    have hpos_e : 1 ≤ 2 ^ extra := Nat.pow_pos (by omega)
    have hmul_sub : (2 ^ extra - 1) * 2 ^ ws.length = 2 ^ (ws.length + extra) - 2 ^ ws.length := by
      rw [Nat.sub_mul, Nat.one_mul, ← hpow_add]
    rw [hmul_sub]
    have hlen' : (ws ++ List.replicate extra (ws.getLast hne)).length = ws.length + extra := hlen
    rw [hlen']
    have hpow_le : 2 ^ ws.length ≤ 2 ^ (ws.length + extra) :=
      Nat.pow_le_pow_right (by omega) (Nat.le_add_right _ _)
    split <;> split <;> omega

/-! ### Overflow Circuit → `Vesper.WordOverflow` Bridge (`terms.ves:227-357`) -/

/-- `no_overflow` for unsigned addition: `¬(result < a)` (`terms.ves:311`). -/
def noOverflowUnsignedAdd (g : AIG) (a result : List Nat) : AIG × Nat :=
  let (g1, wrapped) := unsignedLessWord g result a
  (g1, negate wrapped)

theorem noOverflow_unsigned_add_sound {g : AIG} (hwf : WellFormed g) (hin : 1 ≤ g.inputs)
    {a b res : List Nat} (hab : a.length = b.length) (har : res.length = a.length)
    (ha : ValidWord g a) (hres : ValidWord g res) (env : Nat → Bool)
    (hsum : evalWord g env res = (evalWord g env a + (evalWord g env b).cast hab.symm).cast har.symm)
    (hsafe : evalLit (noOverflowUnsignedAdd g a res).1 env (noOverflowUnsignedAdd g a res).2 = true) :
    ((evalWord g env a) + (evalWord g env b).cast hab.symm).toNat =
      (evalWord g env a).toNat + (evalWord g env b).toNat := by
  unfold noOverflowUnsignedAdd at hsafe
  rw [negate_eval, unsignedLess_eval hwf hin har hres ha env] at hsafe
  have hnotlt : ¬ (evalWord g env a + (evalWord g env b).cast hab.symm < evalWord g env a) := by
    intro hlt
    have : evalWord g env res < (evalWord g env a).cast har.symm := by
      rw [BitVec.lt_def, hsum]
      simpa [BitVec.lt_def, BitVec.toNat_cast] using hlt
    simp [this] at hsafe
  simpa [BitVec.toNat_cast] using
    Vesper.WordOverflow.unsigned_add (evalWord g env a) ((evalWord g env b).cast hab.symm) hnotlt

/-- `no_overflow` for unsigned subtraction: `¬(a < b)` (`terms.ves:314`). -/
def noOverflowUnsignedSub (g : AIG) (a b : List Nat) : AIG × Nat :=
  let (g1, wrapped) := unsignedLessWord g a b
  (g1, negate wrapped)

theorem noOverflow_unsigned_sub_sound {g : AIG} (hwf : WellFormed g) (hin : 1 ≤ g.inputs)
    {a b : List Nat} (hab : a.length = b.length)
    (ha : ValidWord g a) (hb : ValidWord g b) (env : Nat → Bool)
    (hsafe : evalLit (noOverflowUnsignedSub g a b).1 env (noOverflowUnsignedSub g a b).2 = true) :
    ((evalWord g env a) - (evalWord g env b).cast hab.symm).toNat =
      (evalWord g env a).toNat - (evalWord g env b).toNat := by
  unfold noOverflowUnsignedSub at hsafe
  rw [negate_eval, unsignedLess_eval hwf hin hab ha hb env] at hsafe
  have hnotlt : ¬ (evalWord g env a < (evalWord g env b).cast hab.symm) := by
    intro hlt; simp [hlt] at hsafe
  simpa [BitVec.toNat_cast] using
    Vesper.WordOverflow.unsigned_sub (evalWord g env a) ((evalWord g env b).cast hab.symm) hnotlt

/-- `no_overflow` for signed addition: `¬(sign_a = sign_b ∧ sign_r ≠ sign_a)` (`terms.ves:318-328`). -/
def noOverflowSignedAdd (g : AIG) (signA signB signR : Nat) : AIG × Nat :=
  let (g1, sameOperands) := sameGate g signA signB
  let (g2, sameRes) := sameGate g1 signR signA
  let (g3, ovf) := andGate g2 sameOperands (negate sameRes)
  (g3, negate ovf)

theorem noOverflow_signed_add_sound {g : AIG} (hwf : WellFormed g)
    {a b res : List Nat} (hne_a : a ≠ []) (hne_b : b ≠ []) (hne_r : res ≠ [])
    (hab : a.length = b.length) (har : res.length = a.length)
    (ha : ValidWord g a) (hb : ValidWord g b) (hres : ValidWord g res) (env : Nat → Bool)
    (hsum : evalWord g env res = (evalWord g env a + (evalWord g env b).cast hab.symm).cast har.symm)
    (hsafe : evalLit (noOverflowSignedAdd g (a.getLast hne_a) (b.getLast hne_b) (res.getLast hne_r)).1
      env (noOverflowSignedAdd g (a.getLast hne_a) (b.getLast hne_b) (res.getLast hne_r)).2 = true) :
    ((evalWord g env a) + (evalWord g env b).cast hab.symm).toInt =
      (evalWord g env a).toInt + (evalWord g env b).toInt := by
  have hsa := ha _ (List.getLast_mem hne_a)
  have hsb := hb _ (List.getLast_mem hne_b)
  have hsr := hres _ (List.getLast_mem hne_r)
  unfold noOverflowSignedAdd at hsafe
  have he1 := sameGate_extends g (a.getLast hne_a) (b.getLast hne_b)
  have hwf1 := sameGate_wf hwf hsa hsb
  have hv1 := sameGate_valid g (a.getLast hne_a) (b.getLast hne_b)
  have he2 := sameGate_extends (sameGate g (a.getLast hne_a) (b.getLast hne_b)).1 (res.getLast hne_r) (a.getLast hne_a)
  have hwf2 := sameGate_wf hwf1 (hsr.mono he1) (hsa.mono he1)
  have hv2 := sameGate_valid (sameGate g (a.getLast hne_a) (b.getLast hne_b)).1 (res.getLast hne_r) (a.getLast hne_a)
  rw [negate_eval, andGate_eval hwf2 env (hv1.mono he2) (negate_valid hv2),
      negate_eval, evalLit_extends he2 hwf1 env hv1,
      sameGate_eval hwf env hsa hsb,
      sameGate_eval hwf1 env (hsr.mono he1) (hsa.mono he1),
      evalLit_extends he1 hwf env hsr, evalLit_extends he1 hwf env hsa] at hsafe
  rw [← msb_eq_last_eval g env hne_a, ← msb_eq_last_eval g env hne_b,
      ← msb_eq_last_eval g env hne_r, hsum] at hsafe
  have hcond : ¬ ((evalWord g env a).msb = ((evalWord g env b).cast hab.symm).msb ∧
      (evalWord g env a + (evalWord g env b).cast hab.symm).msb ≠ (evalWord g env a).msb) := by
    rintro ⟨h1, h2⟩
    have h1' : (evalWord g env a).msb = (evalWord g env b).msb := by simpa [msb_cast] using h1
    have h2' : ((evalWord g env a + (evalWord g env b).cast hab.symm).cast har.symm).msb ≠
        (evalWord g env a).msb := by simpa [msb_cast] using h2
    simp [h1', h2'] at hsafe
    exact h2 (hsafe.trans h1'.symm)
  simpa [toInt_cast] using
    Vesper.WordOverflow.signed_add (evalWord g env a) ((evalWord g env b).cast hab.symm) hcond

/-- `no_overflow` for signed subtraction: `¬(sign_a ≠ sign_b ∧ sign_r ≠ sign_a)` (`terms.ves:325`). -/
def noOverflowSignedSub (g : AIG) (signA signB signR : Nat) : AIG × Nat :=
  let (g1, sameOperands) := sameGate g signA signB
  let (g2, sameRes) := sameGate g1 signR signA
  let (g3, ovf) := andGate g2 (negate sameOperands) (negate sameRes)
  (g3, negate ovf)

theorem noOverflow_signed_sub_sound {g : AIG} (hwf : WellFormed g)
    {a b res : List Nat} (hne_a : a ≠ []) (hne_b : b ≠ []) (hne_r : res ≠ [])
    (hab : a.length = b.length) (har : res.length = a.length)
    (ha : ValidWord g a) (hb : ValidWord g b) (hres : ValidWord g res) (env : Nat → Bool)
    (hdiff : evalWord g env res = (evalWord g env a - (evalWord g env b).cast hab.symm).cast har.symm)
    (hsafe : evalLit (noOverflowSignedSub g (a.getLast hne_a) (b.getLast hne_b) (res.getLast hne_r)).1
      env (noOverflowSignedSub g (a.getLast hne_a) (b.getLast hne_b) (res.getLast hne_r)).2 = true) :
    ((evalWord g env a) - (evalWord g env b).cast hab.symm).toInt =
      (evalWord g env a).toInt - (evalWord g env b).toInt := by
  have hsa := ha _ (List.getLast_mem hne_a)
  have hsb := hb _ (List.getLast_mem hne_b)
  have hsr := hres _ (List.getLast_mem hne_r)
  unfold noOverflowSignedSub at hsafe
  have he1 := sameGate_extends g (a.getLast hne_a) (b.getLast hne_b)
  have hwf1 := sameGate_wf hwf hsa hsb
  have hv1 := sameGate_valid g (a.getLast hne_a) (b.getLast hne_b)
  have he2 := sameGate_extends (sameGate g (a.getLast hne_a) (b.getLast hne_b)).1 (res.getLast hne_r) (a.getLast hne_a)
  have hwf2 := sameGate_wf hwf1 (hsr.mono he1) (hsa.mono he1)
  have hv2 := sameGate_valid (sameGate g (a.getLast hne_a) (b.getLast hne_b)).1 (res.getLast hne_r) (a.getLast hne_a)
  rw [negate_eval, andGate_eval hwf2 env (negate_valid (hv1.mono he2)) (negate_valid hv2),
      negate_eval, negate_eval, evalLit_extends he2 hwf1 env hv1,
      sameGate_eval hwf env hsa hsb,
      sameGate_eval hwf1 env (hsr.mono he1) (hsa.mono he1),
      evalLit_extends he1 hwf env hsr, evalLit_extends he1 hwf env hsa] at hsafe
  rw [← msb_eq_last_eval g env hne_a, ← msb_eq_last_eval g env hne_b,
      ← msb_eq_last_eval g env hne_r, hdiff] at hsafe
  have hcond : ¬ ((evalWord g env a).msb ≠ ((evalWord g env b).cast hab.symm).msb ∧
      (evalWord g env a - (evalWord g env b).cast hab.symm).msb ≠ (evalWord g env a).msb) := by
    rintro ⟨h1, h2⟩
    have h1' : (evalWord g env a).msb ≠ (evalWord g env b).msb := by simpa [msb_cast] using h1
    have h2' : ((evalWord g env a - (evalWord g env b).cast hab.symm).cast har.symm).msb ≠
        (evalWord g env a).msb := by simpa [msb_cast] using h2
    simp [h1', h2'] at hsafe
    exact h2 hsafe
  simpa [toInt_cast] using
    Vesper.WordOverflow.signed_sub (evalWord g env a) ((evalWord g env b).cast hab.symm) hcond

/-- `no_product_overflow` widened unsigned check (`terms.ves:338-346`). -/
theorem noOverflow_unsigned_mul_wide_sound {g : AIG} (hwf : WellFormed g) (hin : 1 ≤ g.inputs)
    {a b prod wideProd : List Nat} {f : Nat}
    (hab : a.length = b.length) (hap : prod.length = a.length)
    (hwlen : wideProd.length = a.length + a.length)
    (hwp : ValidWord g wideProd) (hp : ValidWord g prod) (hfv : ValidLit g f)
    (env : Nat → Bool) (hff : evalLit g env f = false)
    (hprod : evalWord g env prod = (evalWord g env a * (evalWord g env b).cast hab.symm).cast hap.symm)
    (hwide : (evalWord g env wideProd).toNat =
      ((evalWord g env a).zeroExtend (a.length * 2) *
       ((evalWord g env b).cast hab.symm).zeroExtend (a.length * 2)).toNat)
    (hsafe : evalLit (equalWord g wideProd (extendWord prod f a.length)).1 env
      (equalWord g wideProd (extendWord prod f a.length)).2 = true) :
    ((evalWord g env a) * (evalWord g env b).cast hab.symm).toNat =
      (evalWord g env a).toNat * (evalWord g env b).toNat := by
  have hext_len : wideProd.length = (extendWord prod f a.length).length := by
    rw [hwlen, extendWord_length, hap]
  have hext_v : ValidWord g (extendWord prod f a.length) := by
    intro l hl
    simp only [extendWord, List.mem_append, List.mem_replicate] at hl
    rcases hl with hm | ⟨_, rfl⟩
    · exact hp l hm
    · exact hfv
  rw [equal_eval hwf hin hext_len hwp hext_v env] at hsafe
  have heq : (evalWord g env wideProd).toNat = (evalWord g env (extendWord prod f a.length)).toNat := by
    have := congrArg BitVec.toNat (of_decide_eq_true hsafe)
    simpa [BitVec.toNat_cast] using this
  rw [zeroExtend_eval g env prod hff a.length, hprod, hwide] at heq
  have hsafe_bv : (evalWord g env a).zeroExtend (a.length * 2) *
      ((evalWord g env b).cast hab.symm).zeroExtend (a.length * 2) =
      (evalWord g env a * (evalWord g env b).cast hab.symm).zeroExtend (a.length * 2) := by
    apply BitVec.eq_of_toNat_eq
    rw [heq]
    simp only [BitVec.zeroExtend, BitVec.toNat_setWidth_of_le (show a.length ≤ a.length * 2 by omega),
      BitVec.toNat_setWidth_of_le (show prod.length ≤ prod.length + a.length by omega),
      BitVec.toNat_cast]
  simpa [BitVec.toNat_cast] using
    Vesper.WordOverflow.unsigned_product (evalWord g env a) ((evalWord g env b).cast hab.symm) hsafe_bv

/-- `no_product_overflow` widened signed check (`terms.ves:338-346`). -/
theorem noOverflow_signed_mul_wide_sound {g : AIG} (hwf : WellFormed g) (hin : 1 ≤ g.inputs)
    {a b prod wideProd : List Nat} (hne_p : prod ≠ [])
    (hab : a.length = b.length) (hap : prod.length = a.length)
    (hwlen : wideProd.length = a.length + a.length)
    (hwp : ValidWord g wideProd) (hp : ValidWord g prod) (env : Nat → Bool)
    (hprod : evalWord g env prod = (evalWord g env a * (evalWord g env b).cast hab.symm).cast hap.symm)
    (hwide : (evalWord g env wideProd).toInt =
      ((evalWord g env a).signExtend (a.length * 2) *
       ((evalWord g env b).cast hab.symm).signExtend (a.length * 2)).toInt)
    (hsafe : evalLit (equalWord g wideProd (extendWord prod (prod.getLast hne_p) a.length)).1 env
      (equalWord g wideProd (extendWord prod (prod.getLast hne_p) a.length)).2 = true) :
    ((evalWord g env a) * (evalWord g env b).cast hab.symm).toInt =
      (evalWord g env a).toInt * (evalWord g env b).toInt := by
  have hext_len : wideProd.length = (extendWord prod (prod.getLast hne_p) a.length).length := by
    rw [hwlen, extendWord_length, hap]
  have hext_v : ValidWord g (extendWord prod (prod.getLast hne_p) a.length) := by
    intro l hl
    simp only [extendWord, List.mem_append, List.mem_replicate] at hl
    rcases hl with hm | ⟨_, rfl⟩
    · exact hp l hm
    · exact hp _ (List.getLast_mem hne_p)
  rw [equal_eval hwf hin hext_len hwp hext_v env] at hsafe
  have heq : (evalWord g env wideProd).toInt =
      (evalWord g env (extendWord prod (prod.getLast hne_p) a.length)).toInt := by
    have := congrArg BitVec.toInt (of_decide_eq_true hsafe)
    simpa [toInt_cast] using this
  rw [signExtend_eval g env hne_p a.length, hprod, hwide] at heq
  have hsafe_bv : (evalWord g env a).signExtend (a.length * 2) *
      ((evalWord g env b).cast hab.symm).signExtend (a.length * 2) =
      (evalWord g env a * (evalWord g env b).cast hab.symm).signExtend (a.length * 2) := by
    apply BitVec.eq_of_toInt_eq
    rw [heq]
    simp only [BitVec.toInt_signExtend_of_le (show a.length ≤ a.length * 2 by omega),
      BitVec.toInt_signExtend_of_le (show prod.length ≤ prod.length + a.length by omega),
      toInt_cast]
  simpa [toInt_cast] using
    Vesper.WordOverflow.signed_product (evalWord g env a) ((evalWord g env b).cast hab.symm) hsafe_bv

/-- `no_product_overflow` quotient recovery check for wide unsigned words (`terms.ves:351-356`). -/
def noOverflowUnsignedMulQuot (g : AIG) (isZeroA recoversB : Nat) : AIG × Nat :=
  let (g1, wrapped) := andGate g (negate isZeroA) (negate recoversB)
  (g1, negate wrapped)

theorem noOverflow_unsigned_mul_quot_sound {g : AIG} (hwf : WellFormed g)
    {a b : List Nat} (hab : a.length = b.length)
    {isZeroA recoversB : Nat} (hz : ValidLit g isZeroA) (hr : ValidLit g recoversB)
    (env : Nat → Bool)
    (hzero : evalLit g env isZeroA = decide (evalWord g env a = 0))
    (hrec : evalWord g env a ≠ 0 →
      evalLit g env recoversB =
        decide ((evalWord g env a * (evalWord g env b).cast hab.symm) / evalWord g env a =
          (evalWord g env b).cast hab.symm))
    (hsafe : evalLit (noOverflowUnsignedMulQuot g isZeroA recoversB).1 env
      (noOverflowUnsignedMulQuot g isZeroA recoversB).2 = true) :
    ((evalWord g env a) * (evalWord g env b).cast hab.symm).toNat =
      (evalWord g env a).toNat * (evalWord g env b).toNat := by
  unfold noOverflowUnsignedMulQuot at hsafe
  rw [negate_eval, andGate_eval hwf env (negate_valid hz) (negate_valid hr),
      negate_eval, negate_eval] at hsafe
  have hcond : evalWord g env a = 0 ∨
      (evalWord g env a * (evalWord g env b).cast hab.symm) / evalWord g env a =
        (evalWord g env b).cast hab.symm := by
    by_cases h0 : evalWord g env a = 0
    · exact Or.inl h0
    · right
      rw [hzero, hrec h0] at hsafe
      simp only [h0, decide_false, Bool.not_false, Bool.true_and, Bool.not_not] at hsafe
      exact of_decide_eq_true hsafe
  simpa [BitVec.toNat_cast] using
    Vesper.WordOverflow.unsigned_quotient (evalWord g env a) ((evalWord g env b).cast hab.symm) hcond

/-- `division` definedness wire (`terms.ves:268-295`): ensures `y ≠ 0` and (for signed division)
    `¬(x = intMin ∧ y = -1)`, connecting directly to `WordOverflow.signed_div_safe`. -/
def divisionDefined (g : AIG) (aDef bDef isZeroB isMinA isMinusOneB : Nat) (signedDiv : Bool) :
    AIG × Nat :=
  let (g1, d1) := andGate g aDef bDef
  let (g2, d2) := andGate g1 d1 (negate isZeroB)
  if signedDiv then
    let (g3, ovf) := andGate g2 isMinA isMinusOneB
    andGate g3 d2 (negate ovf)
  else
    (g2, d2)

theorem division_defined_sound {g : AIG} (hwf : WellFormed g)
    {a b : List Nat} (hne : a ≠ []) (hab : a.length = b.length)
    {aDef bDef isZeroB isMinA isMinusOneB : Nat}
    (had : ValidLit g aDef) (hbd : ValidLit g bDef)
    (hz : ValidLit g isZeroB) (hmin : ValidLit g isMinA) (hm1 : ValidLit g isMinusOneB)
    (env : Nat → Bool)
    (hzero : evalLit g env isZeroB = decide ((evalWord g env b).cast hab.symm = 0))
    (hmin_eq : evalLit g env isMinA = decide (evalWord g env a = BitVec.intMin a.length))
    (hm1_eq : evalLit g env isMinusOneB = decide ((evalWord g env b).cast hab.symm = -1#(a.length)))
    (hdef : evalLit (divisionDefined g aDef bDef isZeroB isMinA isMinusOneB true).1 env
      (divisionDefined g aDef bDef isZeroB isMinA isMinusOneB true).2 = true) :
    evalLit g env aDef = true ∧ evalLit g env bDef = true ∧
    (evalWord g env b).cast hab.symm ≠ 0 ∧
    (BitVec.sdiv (evalWord g env a) ((evalWord g env b).cast hab.symm)).toInt =
      (evalWord g env a).toInt.tdiv (evalWord g env b).toInt := by
  unfold divisionDefined at hdef
  simp only [↓reduceIte] at hdef
  let r1 := andGate g aDef bDef
  have he1 := andGate_extends g aDef bDef
  have hwf1 := andGate_wf hwf had hbd
  have hv1 := andGate_valid g aDef bDef
  let r2 := andGate r1.1 r1.2 (negate isZeroB)
  have he2 := andGate_extends r1.1 r1.2 (negate isZeroB)
  have hwf2 := andGate_wf hwf1 hv1 (negate_valid (hz.mono he1))
  have hv2 := andGate_valid r1.1 r1.2 (negate isZeroB)
  have he12 := he1.trans he2
  let r3 := andGate r2.1 isMinA isMinusOneB
  have he3 := andGate_extends r2.1 isMinA isMinusOneB
  have hwf3 := andGate_wf hwf2 (hmin.mono he12) (hm1.mono he12)
  have hv3 := andGate_valid r2.1 isMinA isMinusOneB
  rw [andGate_eval hwf3 env (hv2.mono he3) (negate_valid hv3),
      negate_eval, evalLit_extends he3 hwf2 env hv2,
      andGate_eval hwf1 env hv1 (negate_valid (hz.mono he1)),
      negate_eval, evalLit_extends he1 hwf env hz,
      andGate_eval hwf env had hbd,
      andGate_eval hwf2 env (hmin.mono he12) (hm1.mono he12),
      evalLit_extends he12 hwf env hmin, evalLit_extends he12 hwf env hm1] at hdef
  simp only [Bool.and_eq_true, Bool.not_eq_true'] at hdef
  obtain ⟨⟨⟨hda, hdb⟩, hnz⟩, hnovf⟩ := hdef
  have hby : (evalWord g env b).cast hab.symm ≠ 0 := by
    intro h0; rw [hzero, h0] at hnz; simp at hnz
  have hns : ¬ (evalWord g env a = BitVec.intMin a.length ∧
      (evalWord g env b).cast hab.symm = -1#(a.length)) := by
    rintro ⟨h1, h2⟩; rw [hmin_eq, hm1_eq, h1, h2] at hnovf; simp at hnovf
  refine ⟨hda, hdb, hby, ?_⟩
  have hpos : 0 < a.length := by cases a with | nil => contradiction | cons _ _ => simp
  simpa [toInt_cast] using
    Vesper.WordOverflow.signed_div_safe (evalWord g env a) ((evalWord g env b).cast hab.symm)
      hpos hby hns

/-- `negate` definedness (`terms.ves:227`): `0 - x` signed-sub non-overflow gives `x ≠ intMin`
    and `(-x).toInt = -x.toInt`. -/
theorem negate_defined_sound {g : AIG} (hwf : WellFormed g)
    {x : List Nat} (hne : x ≠ [])
    {xDef isMinX : Nat} (hxd : ValidLit g xDef) (hmin : ValidLit g isMinX)
    (env : Nat → Bool)
    (hmin_eq : evalLit g env isMinX = decide (evalWord g env x = BitVec.intMin x.length))
    (hdef : evalLit (andGate g xDef (negate isMinX)).1 env
      (andGate g xDef (negate isMinX)).2 = true) :
    evalLit g env xDef = true ∧
    (-evalWord g env x).toInt = -(evalWord g env x).toInt := by
  rw [andGate_eval hwf env hxd (negate_valid hmin), negate_eval] at hdef
  simp only [Bool.and_eq_true, Bool.not_eq_true'] at hdef
  obtain ⟨hdx, hnm⟩ := hdef
  have hne_min : evalWord g env x ≠ BitVec.intMin x.length := by
    intro h; rw [hmin_eq, h] at hnm; simp at hnm
  have hpos : 0 < x.length := by cases x with | nil => contradiction | cons _ _ => simp
  exact ⟨hdx, Vesper.WordOverflow.signed_neg (evalWord g env x) hpos hne_min⟩

/-! ### Term Definedness, Short-Circuiting & `prove_under_within` Soundness -/

structure CircuitTerm (w : Nat) where
  bits : List Nat
  defined : Nat
  len_eq : bits.length = w

def CircuitTerm.valid (g : AIG) {w : Nat} (t : CircuitTerm w) : Prop :=
  ValidWord g t.bits ∧ ValidLit g t.defined

def CircuitTerm.boolBit (t : CircuitTerm 1) : Nat :=
  t.bits.head (by have := t.len_eq; intro h; simp [h] at this)

def shortCircuitAnd (g : AIG) (a b : CircuitTerm 1) : AIG × CircuitTerm 1 :=
  let x := a.boolBit
  let y := b.boolBit
  let (g1, guarded) := impliesGate g x b.defined
  let (g2, defLit) := andGate g1 a.defined guarded
  let (g3, valLit) := andGate g2 x y
  (g3, ⟨[valLit], defLit, rfl⟩)

theorem shortCircuit_and_eval {g : AIG} (hwf : WellFormed g)
    (a b : CircuitTerm 1) (ha : a.valid g) (hb : b.valid g) (env : Nat → Bool) :
    let r := shortCircuitAnd g a b
    evalLit r.1 env r.2.defined =
      (evalLit g env a.defined && ((!evalLit g env a.boolBit) || evalLit g env b.defined)) ∧
    evalLit r.1 env r.2.boolBit =
      (evalLit g env a.boolBit && evalLit g env b.boolBit) := by
  have hx : ValidLit g a.boolBit := ha.1 _ (List.head_mem _)
  have hy : ValidLit g b.boolBit := hb.1 _ (List.head_mem _)
  let r1 := impliesGate g a.boolBit b.defined
  have he1 := impliesGate_extends g a.boolBit b.defined
  have hwf1 := impliesGate_wf hwf hx hb.2
  have hv1 := impliesGate_valid g a.boolBit b.defined
  let r2 := andGate r1.1 a.defined r1.2
  have he2 := andGate_extends r1.1 a.defined r1.2
  have hwf2 := andGate_wf hwf1 (ha.2.mono he1) hv1
  have hv2 := andGate_valid r1.1 a.defined r1.2
  have he12 := he1.trans he2
  have he3 := andGate_extends r2.1 a.boolBit b.boolBit
  constructor
  · simp only [shortCircuitAnd]
    rw [evalLit_extends he3 hwf2 env hv2]
    simp only [r2, r1]
    rw [andGate_eval hwf1 env (ha.2.mono he1) hv1,
        evalLit_extends he1 hwf env ha.2,
        impliesGate_eval hwf env hx hb.2]
  · simp only [shortCircuitAnd]
    change evalLit (andGate r2.1 a.boolBit b.boolBit).1 env (andGate r2.1 a.boolBit b.boolBit).2 = _
    rw [andGate_eval hwf2 env (hx.mono he12) (hy.mono he12),
        evalLit_extends he12 hwf env hx, evalLit_extends he12 hwf env hy]

def shortCircuitOr (g : AIG) (a b : CircuitTerm 1) : AIG × CircuitTerm 1 :=
  let x := a.boolBit
  let y := b.boolBit
  let (g1, guarded) := impliesGate g (negate x) b.defined
  let (g2, defLit) := andGate g1 a.defined guarded
  let (g3, valLit) := orGate g2 x y
  (g3, ⟨[valLit], defLit, rfl⟩)

theorem shortCircuit_or_eval {g : AIG} (hwf : WellFormed g)
    (a b : CircuitTerm 1) (ha : a.valid g) (hb : b.valid g) (env : Nat → Bool) :
    let r := shortCircuitOr g a b
    evalLit r.1 env r.2.defined =
      (evalLit g env a.defined && (evalLit g env a.boolBit || evalLit g env b.defined)) ∧
    evalLit r.1 env r.2.boolBit =
      (evalLit g env a.boolBit || evalLit g env b.boolBit) := by
  have hx : ValidLit g a.boolBit := ha.1 _ (List.head_mem _)
  have hy : ValidLit g b.boolBit := hb.1 _ (List.head_mem _)
  let r1 := impliesGate g (negate a.boolBit) b.defined
  have he1 := impliesGate_extends g (negate a.boolBit) b.defined
  have hwf1 := impliesGate_wf hwf (negate_valid hx) hb.2
  have hv1 := impliesGate_valid g (negate a.boolBit) b.defined
  let r2 := andGate r1.1 a.defined r1.2
  have he2 := andGate_extends r1.1 a.defined r1.2
  have hwf2 := andGate_wf hwf1 (ha.2.mono he1) hv1
  have hv2 := andGate_valid r1.1 a.defined r1.2
  have he12 := he1.trans he2
  have he3 := orGate_extends r2.1 a.boolBit b.boolBit
  constructor
  · simp only [shortCircuitOr]
    rw [evalLit_extends he3 hwf2 env hv2]
    simp only [r2, r1]
    rw [andGate_eval hwf1 env (ha.2.mono he1) hv1,
        evalLit_extends he1 hwf env ha.2,
        impliesGate_eval hwf env (negate_valid hx) hb.2,
        negate_eval, Bool.not_not]
  · simp only [shortCircuitOr]
    change evalLit (orGate r2.1 a.boolBit b.boolBit).1 env (orGate r2.1 a.boolBit b.boolBit).2 = _
    rw [orGate_eval hwf2 env (hx.mono he12) (hy.mono he12),
        evalLit_extends he12 hwf env hx, evalLit_extends he12 hwf env hy]

theorem selectWord_length (g : AIG) (c : Nat) (ys ns : List Nat) (h : ys.length = ns.length) :
    (selectWord g c ys ns).2.length = ys.length := by
  induction ys generalizing g ns with
  | nil => cases ns <;> simp [selectWord] at h ⊢
  | cons y ys ih =>
    cases ns with
    | nil => simp at h
    | cons n ns => simp [selectWord, ih _ ns (by simpa using h)]

/-- `ite` on equal-width `CircuitTerm w` (`terms.ves:441-450`). -/
def iteTerm {w : Nat} (g : AIG) (guard : Nat) (yes no : CircuitTerm w) : AIG × CircuitTerm w :=
  let r1 := selectWord g guard yes.bits no.bits
  let (g2, fromYes) := andGate r1.1 guard yes.defined
  let (g3, fromNo) := andGate g2 (negate guard) no.defined
  let (g4, chosen) := orGate g3 fromYes fromNo
  (g4, ⟨r1.2, chosen, (selectWord_length g guard yes.bits no.bits (yes.len_eq.trans no.len_eq.symm)).trans yes.len_eq⟩)

theorem ite_term_eval {w : Nat} {g : AIG} (hwf : WellFormed g)
    {guard : Nat} (hg : ValidLit g guard)
    (yes no : CircuitTerm w) (hy : yes.valid g) (hn : no.valid g) (env : Nat → Bool) :
    let r := iteTerm g guard yes no
    evalLit r.1 env r.2.defined =
      (if evalLit g env guard then evalLit g env yes.defined else evalLit g env no.defined) ∧
    (evalWord r.1 env r.2.bits).toNat =
      if evalLit g env guard then (evalWord g env yes.bits).toNat else (evalWord g env no.bits).toNat := by
  have hlen : yes.bits.length = no.bits.length := yes.len_eq.trans no.len_eq.symm
  have hsel := selectWord_spec hwf hg hlen hy.1 hn.1
  obtain ⟨he1, hwf1, hv1, _, hev1⟩ := hsel
  let r1 := selectWord g guard yes.bits no.bits
  let r2 := andGate r1.1 guard yes.defined
  have he2 := andGate_extends r1.1 guard yes.defined
  have hwf2 := andGate_wf hwf1 (hg.mono he1) (hy.2.mono he1)
  have hv2 := andGate_valid r1.1 guard yes.defined
  let r3 := andGate r2.1 (negate guard) no.defined
  have he12 := he1.trans he2
  have he3 := andGate_extends r2.1 (negate guard) no.defined
  have hwf3 := andGate_wf hwf2 (negate_valid (hg.mono he12)) (hn.2.mono he12)
  have hv3 := andGate_valid r2.1 (negate guard) no.defined
  have he4 := orGate_extends r3.1 r2.2 r3.2
  have he24 := he2.trans (he3.trans he4)
  constructor
  · simp only [iteTerm]
    rw [orGate_eval hwf3 env (hv2.mono he3) hv3,
        evalLit_extends he3 hwf2 env hv2,
        andGate_eval hwf1 env (hg.mono he1) (hy.2.mono he1),
        evalLit_extends he1 hwf env hg, evalLit_extends he1 hwf env hy.2,
        andGate_eval hwf2 env (negate_valid (hg.mono he12)) (hn.2.mono he12),
        negate_eval, evalLit_extends he12 hwf env hg, evalLit_extends he12 hwf env hn.2]
    cases evalLit g env guard <;> cases evalLit g env yes.defined <;> cases evalLit g env no.defined <;> rfl
  · simp only [iteTerm]
    rw [evalWord_extends he24 hwf1 env hv1]
    exact hev1 env

/-- An AIG literal `l` is UNSAT iff no primary-input valuation makes it evaluate to `true`. -/
def AIGUnsat (g : AIG) (l : Nat) : Prop :=
  ∀ env : Nat → Bool, evalLit g env l = false

/-- Counterexample literal constructed by `prove_under_within` (`terms.ves:453, 560-610`):
    `assumed ∧ ¬(reach → (goal.defined ∧ goal.val))`. -/
def proveUnderCounterexample (g : AIG) (assumed reach : Nat) (goal : CircuitTerm 1) : AIG × Nat :=
  let (g1, goalHolds) := andGate g goal.defined goal.boolBit
  let (g2, guarded) := impliesGate g1 reach goalHolds
  andGate g2 assumed (negate guarded)

theorem proveUnder_unsat_sound {g : AIG} (hwf : WellFormed g)
    {assumed reach : Nat} (ha : ValidLit g assumed) (hr : ValidLit g reach)
    (goal : CircuitTerm 1) (hg : goal.valid g)
    (hunsat : AIGUnsat (proveUnderCounterexample g assumed reach goal).1
      (proveUnderCounterexample g assumed reach goal).2) :
    ∀ env, evalLit g env assumed = true → evalLit g env reach = true →
      evalLit g env goal.defined = true ∧ evalLit g env goal.boolBit = true := by
  intro env hA hR
  have hv_val : ValidLit g goal.boolBit := hg.1 _ (List.head_mem _)
  have hc := hunsat env
  unfold proveUnderCounterexample at hc
  let r1 := andGate g goal.defined goal.boolBit
  have he1 := andGate_extends g goal.defined goal.boolBit
  have hwf1 := andGate_wf hwf hg.2 hv_val
  have hv1 := andGate_valid g goal.defined goal.boolBit
  have he2 := impliesGate_extends r1.1 reach r1.2
  have hwf2 := impliesGate_wf hwf1 (hr.mono he1) hv1
  have hv2 := impliesGate_valid r1.1 reach r1.2
  have he12 := he1.trans he2
  rw [andGate_eval hwf2 env (ha.mono he12) (negate_valid hv2),
      negate_eval, evalLit_extends he12 hwf env ha,
      impliesGate_eval hwf1 env (hr.mono he1) hv1,
      evalLit_extends he1 hwf env hr,
      andGate_eval hwf env hg.2 hv_val, hA, hR] at hc
  cases hd : evalLit g env goal.defined <;> cases hv : evalLit g env goal.boolBit <;>
    simp [hd, hv] at hc ⊢

end Vesper.CircuitTranslation
