import Std
import GroundCalls
import CircuitTranslation

/-!
General qualifier inference soundness for Sundance (`packages/vesper-sundance/src/refine.ves`)
and `bind_index_equalities` (`packages/vesper-check-diagnostics/src/source_proof.ves`).

Formalizes:
1. The 9-shape qualifier language (`SHAPE_LE_CONST` .. `SHAPE_FLAG_CLEAR`).
2. The bounded Houdini alive-vector inference engine (`Limits`, `Verdict`, `InferenceState`,
   `admits_only_valid`, `truncated_gives_up`, `inference_terminates_bounded`,
   `converged_inductive_sound`, `converged_greatest_when_exact`) connecting directly to
   `Vesper.LoopQualifiers.{InductiveFamily, Models, Valid, Reaches}`.
3. Index-equality substitution soundness (`subst_eq_sound`).
4. QF_UFBV Ackermann congruence pipeline soundness (`ackermann_check_sound`) connecting
   `Vesper.GroundCalls.congruence` and `Vesper.CircuitTranslation.proveUnder_unsat_sound`.
-/
namespace Vesper.QualifierInference

open Vesper.LoopQualifiers
open Vesper.CircuitTranslation

/-! ### 1. The 9-Shape Qualifier Language (`refine.ves:409-539`) -/

inductive QualShape where
  | leConst
  | geConst
  | eqConst
  | leVar
  | ltVar
  | eqVar
  | neVar
  | flagSet
  | flagClear
  deriving DecidableEq, Repr

structure Candidate where
  shape : QualShape
  left : Nat
  right : Nat
  deriving DecidableEq, Repr

structure CandidateSet where
  items : List Candidate
  truncated : Bool

structure Limits where
  maxQualifiers : Nat
  maxRounds : Nat

def addCandidate (cs : CandidateSet) (c : Candidate) (limits : Limits) : CandidateSet :=
  if cs.items.length ≥ limits.maxQualifiers then
    { cs with truncated := true }
  else
    { cs with items := cs.items ++ [c] }

/-- Scalar state for evaluating the 9 qualifier shapes: word-valued variables of width `w`
    and Boolean flag variables. -/
structure ScalarState (w : Nat) where
  words : Nat → BitVec w
  flags : Nat → Bool

/-- Exact semantics of the 9 qualifier shapes on an unsigned `w`-bit scalar state. -/
def evalCandidate {w : Nat} (s : ScalarState w) (c : Candidate) : Prop :=
  match c.shape with
  | .leConst => (s.words c.left).toNat ≤ (BitVec.ofNat w c.right).toNat
  | .geConst => (BitVec.ofNat w c.right).toNat ≤ (s.words c.left).toNat
  | .eqConst => s.words c.left = BitVec.ofNat w c.right
  | .leVar => (s.words c.left).toNat ≤ (s.words c.right).toNat
  | .ltVar => (s.words c.left).toNat < (s.words c.right).toNat
  | .eqVar => s.words c.left = s.words c.right
  | .neVar => s.words c.left ≠ s.words c.right
  | .flagSet => s.flags c.left = true
  | .flagClear => s.flags c.left = false

/-- Circuit instantiation of a variable-relation/flag candidate over AIG wires. -/
def instantiateCircuit (g : AIG) (wordWires : Nat → List Nat) (flagWires : Nat → Nat)
    (c : Candidate) : Option (AIG × Nat) :=
  match c.shape with
  | .leVar =>
    let (g1, lt) := unsignedLessWord g (wordWires c.right) (wordWires c.left)
    some (g1, negate lt)
  | .ltVar =>
    some (unsignedLessWord g (wordWires c.left) (wordWires c.right))
  | .eqVar =>
    some (equalWord g (wordWires c.left) (wordWires c.right))
  | .neVar =>
    let (g1, eq) := equalWord g (wordWires c.left) (wordWires c.right)
    some (g1, negate eq)
  | .flagSet =>
    some (g, flagWires c.left)
  | .flagClear =>
    some (g, negate (flagWires c.left))
  | .leConst | .geConst | .eqConst => none

theorem instantiateCircuit_ltVar_sound {w : Nat} {g : AIG} (hwf : WellFormed g) (hin : 1 ≤ g.inputs)
    (wordWires : Nat → List Nat) (flagWires : Nat → Nat) (i j : Nat)
    (hwi : (wordWires i).length = w) (hwj : (wordWires j).length = w)
    (hvi : ValidWord g (wordWires i)) (hvj : ValidWord g (wordWires j))
    (env : Nat → Bool) (s : ScalarState w)
    (hsi : (evalWord g env (wordWires i)).cast hwi = s.words i)
    (hsj : (evalWord g env (wordWires j)).cast hwj = s.words j) :
    ∀ g' l, instantiateCircuit g wordWires flagWires ⟨.ltVar, i, j⟩ = some (g', l) →
      (evalLit g' env l = true ↔ evalCandidate s ⟨.ltVar, i, j⟩) := by
  intro g' l hinst
  have hinst' : unsignedLessWord g (wordWires i) (wordWires j) = (g', l) := by
    simpa only [instantiateCircuit, Option.some.injEq] using hinst
  have hlen : (wordWires i).length = (wordWires j).length := hwi.trans hwj.symm
  have hev := unsignedLess_eval hwf hin hlen hvi hvj env
  rw [hinst'] at hev
  simp only at hev
  rw [hev]
  simp only [decide_eq_true_eq, BitVec.lt_def, BitVec.toNat_cast, evalCandidate]
  have h1 : (evalWord g env (wordWires i)).toNat = (s.words i).toNat := by
    have := congrArg BitVec.toNat hsi; simpa [BitVec.toNat_cast] using this
  have h2 : (evalWord g env (wordWires j)).toNat = (s.words j).toNat := by
    have := congrArg BitVec.toNat hsj; simpa [BitVec.toNat_cast] using this
  rw [h1, h2]

/-! ### 2. Bounded Houdini Alive-Vector Inference Engine (`refine.ves:541-721`) -/

inductive Verdict where
  | valid
  | invalid
  | unknown
  deriving DecidableEq, Repr

inductive InfStatus where
  | inferring
  | converged
  | gaveUp
  deriving DecidableEq, Repr

/-- `admits` (`refine.ves:102`): only `VALID` keeps a candidate; `INVALID` and `UNKNOWN`
    (including `TOO_LARGE` and `PROOF_BUDGET`) always retire it. -/
def admits : Verdict → Bool
  | .valid => true
  | .invalid => false
  | .unknown => false

theorem admits_only_valid (v : Verdict) : admits v = true ↔ v = .valid := by
  cases v <;> simp [admits]

structure InferenceState where
  alive : List Bool
  rounds : Nat
  changed : Bool
  status : InfStatus
  deriving DecidableEq, Repr

def initInference (n : Nat) (truncated : Bool) : InferenceState :=
  { alive := List.replicate n true
    rounds := 0
    changed := true
    status := if truncated then .gaveUp else .inferring }

/-- Extract the surviving candidates corresponding to `true` entries in `alive`. -/
def aliveCandidates {Q : Type} : List Q → List Bool → List Q
  | [], _ => []
  | _, [] => []
  | q :: qs, a :: as => if a then q :: aliveCandidates qs as else aliveCandidates qs as

def aliveCount : List Bool → Nat
  | [] => 0
  | true :: bs => aliveCount bs + 1
  | false :: bs => aliveCount bs

theorem aliveCandidates_sublist {Q : Type} (qs : List Q) (bs : List Bool) :
    (aliveCandidates qs bs).Sublist qs := by
  induction qs generalizing bs with
  | nil => exact .slnil
  | cons q qs ih =>
    cases bs with
    | nil => exact List.nil_sublist _
    | cons b bs =>
      cases b
      · exact (ih bs).cons q
      · exact (ih bs).cons_cons q

theorem aliveCandidates_replicate_true {Q : Type} (qs : List Q) :
    aliveCandidates qs (List.replicate qs.length true) = qs := by
  induction qs with
  | nil => rfl
  | cons q qs ih => simp [List.replicate_succ, aliveCandidates, ih]

/-- One retirement sweep (`retire_unproved_under` in `refine.ves:646`):
    returns the updated alive vector and whether any candidate was retired. -/
def retirePass {Q : Type} (oracle : Q → Verdict) :
    List Q → List Bool → List Bool × Bool
  | [], _ => ([], false)
  | _, [] => ([], false)
  | q :: qs, a :: as =>
    let (rest, chRest) := retirePass oracle qs as
    if a then
      if admits (oracle q) then
        (true :: rest, chRest)
      else
        (false :: rest, true)
    else
      (false :: rest, chRest)

theorem retirePass_length {Q : Type} (oracle : Q → Verdict) (qs : List Q) (bs : List Bool)
    (hlen : qs.length = bs.length) : (retirePass oracle qs bs).1.length = bs.length := by
  induction qs generalizing bs with
  | nil => cases bs <;> simp at hlen ⊢; rfl
  | cons q qs ih =>
    cases bs with
    | nil => simp at hlen
    | cons b bs =>
      simp only [retirePass]
      cases b
      · simp [ih bs (by simpa using hlen)]
      · cases admits (oracle q) <;> simp [ih bs (by simpa using hlen)]

theorem retirePass_aliveCount_le {Q : Type} (oracle : Q → Verdict) (qs : List Q) (bs : List Bool) :
    aliveCount (retirePass oracle qs bs).1 ≤ aliveCount bs := by
  induction qs generalizing bs with
  | nil => simp [retirePass, aliveCount]
  | cons q qs ih =>
    cases bs with
    | nil => simp [retirePass, aliveCount]
    | cons b bs =>
      have h := ih bs
      simp only [retirePass]
      cases b
      · simp [aliveCount]; exact h
      · cases admits (oracle q) <;> simp [aliveCount] <;> omega

theorem retirePass_changed_decreases {Q : Type} (oracle : Q → Verdict) (qs : List Q) (bs : List Bool)
    (hch : (retirePass oracle qs bs).2 = true) :
    aliveCount (retirePass oracle qs bs).1 < aliveCount bs := by
  induction qs generalizing bs with
  | nil => simp [retirePass] at hch
  | cons q qs ih =>
    cases bs with
    | nil => simp [retirePass] at hch
    | cons b bs =>
      have hle := retirePass_aliveCount_le oracle qs bs
      simp only [retirePass] at hch ⊢
      cases b
      · simp only [Bool.false_eq_true, ↓reduceIte] at hch ⊢
        simp only [aliveCount]
        exact ih bs hch
      · simp only [↓reduceIte] at hch ⊢
        cases ha : admits (oracle q)
        · simp only [ha, Bool.false_eq_true, ↓reduceIte, aliveCount]
          omega
        · simp only [ha, ↓reduceIte] at hch ⊢
          simp only [aliveCount]
          have := ih bs hch
          omega

theorem retirePass_unchanged_eq {Q : Type} (oracle : Q → Verdict) (qs : List Q) (bs : List Bool)
    (hlen : qs.length = bs.length) (hnc : (retirePass oracle qs bs).2 = false) :
    (retirePass oracle qs bs).1 = bs := by
  induction qs generalizing bs with
  | nil => cases bs <;> simp at hlen ⊢; rfl
  | cons q qs ih =>
    cases bs with
    | nil => simp at hlen
    | cons b bs =>
      simp only [retirePass] at hnc ⊢
      cases b
      · simp only [Bool.false_eq_true, ↓reduceIte] at hnc ⊢
        rw [ih bs (by simpa using hlen) hnc]
      · simp only [↓reduceIte] at hnc ⊢
        cases ha : admits (oracle q)
        · simp [ha] at hnc
        · simp only [ha, ↓reduceIte] at hnc ⊢
          rw [ih bs (by simpa using hlen) hnc]

theorem retirePass_sublist {Q : Type} (oracle : Q → Verdict) (qs : List Q) (bs : List Bool) :
    (aliveCandidates qs (retirePass oracle qs bs).1).Sublist (aliveCandidates qs bs) := by
  induction qs generalizing bs with
  | nil => exact .slnil
  | cons q qs ih =>
    cases bs with
    | nil => exact .slnil
    | cons b bs =>
      simp only [retirePass]
      cases b
      · simp [aliveCandidates]; exact ih bs
      · cases admits (oracle q)
        · simp [aliveCandidates]; exact (ih bs).cons q
        · simp [aliveCandidates]; exact ih bs

theorem retirePass_valid {S Q : Type} (L : Loop S Q) (phase : Option (List Q))
    (oracle : Q → Verdict) (hsound : ∀ q, oracle q = .valid → Valid L phase q)
    (qs : List Q) (bs : List Bool) :
    ∀ q ∈ aliveCandidates qs (retirePass oracle qs bs).1, Valid L phase q := by
  induction qs generalizing bs with
  | nil => simp [retirePass, aliveCandidates]
  | cons q qs ih =>
    cases bs with
    | nil => simp [retirePass, aliveCandidates]
    | cons b bs =>
      simp only [retirePass]
      cases b
      · simp only [Bool.false_eq_true, ↓reduceIte, aliveCandidates]
        exact ih bs
      · simp only [↓reduceIte]
        cases ho : oracle q with
        | valid =>
          simp only [admits, ↓reduceIte, aliveCandidates]
          intro x hx
          rcases List.mem_cons.mp hx with rfl | hmem
          · exact hsound _ ho
          · exact ih bs x hmem
        | invalid =>
          simp only [admits, Bool.false_eq_true, ↓reduceIte, aliveCandidates]
          exact ih bs
        | unknown =>
          simp only [admits, Bool.false_eq_true, ↓reduceIte, aliveCandidates]
          exact ih bs

theorem retirePass_complete {S Q : Type} (L : Loop S Q) (phase : Option (List Q))
    (oracle : Q → Verdict) (hexact : ∀ q, Valid L phase q → oracle q = .valid)
    (qs : List Q) (bs : List Bool) :
    ∀ q ∈ aliveCandidates qs bs, Valid L phase q →
      q ∈ aliveCandidates qs (retirePass oracle qs bs).1 := by
  induction qs generalizing bs with
  | nil => simp [aliveCandidates]
  | cons q qs ih =>
    cases bs with
    | nil => simp [aliveCandidates]
    | cons b bs =>
      simp only [retirePass]
      cases b
      · simp only [Bool.false_eq_true, ↓reduceIte, aliveCandidates]
        exact ih bs
      · simp only [↓reduceIte, aliveCandidates]
        intro x hx hv
        rcases List.mem_cons.mp hx with rfl | hmem
        · have ho := hexact x hv
          simp [ho, admits, aliveCandidates]
        · cases admits (oracle q)
          · simp only [Bool.false_eq_true, ↓reduceIte, aliveCandidates]
            exact ih bs x hmem hv
          · simp only [↓reduceIte, aliveCandidates]
            exact List.mem_cons_of_mem _ (ih bs x hmem hv)

/-- `conclude` (`refine.ves:715`): `VALID` iff `CONVERGED`, otherwise `UNKNOWN`. -/
def conclude (st : InferenceState) : Verdict :=
  match st.status with
  | .converged => .valid
  | .inferring => .unknown
  | .gaveUp => .unknown

/-- Execute the bounded Houdini loop (mirroring `next_round` + `retire_unproved` in `refine.ves`). -/
def runRounds {Q : Type} (oracle : Option (List Q) → Q → Verdict)
    (qs : List Q) (limits : Limits) : Nat → InferenceState → InferenceState
  | 0, st => st
  | fuel + 1, st =>
    if st.status ≠ .inferring then
      st
    else if !st.changed then
      { st with status := .converged }
    else if st.rounds ≥ limits.maxRounds then
      { st with status := .gaveUp }
    else
      let current := aliveCandidates qs st.alive
      let (alive', ch) := retirePass (oracle (some current)) qs st.alive
      runRounds oracle qs limits fuel
        { alive := alive'
          rounds := st.rounds + 1
          changed := ch
          status := .inferring }

/-- Full Houdini inference: entry retirement pass followed by bounded preservation rounds. -/
def runInference {Q : Type} (oracle : Option (List Q) → Q → Verdict)
    (cs : CandidateSet) (qs : List Q) (limits : Limits) : InferenceState :=
  let st0 := initInference qs.length cs.truncated
  if st0.status ≠ .inferring then
    st0
  else
    let (alive1, _) := retirePass (oracle none) qs st0.alive
    let st1 : InferenceState :=
      { alive := alive1, rounds := 0, changed := true, status := .inferring }
    runRounds oracle qs limits (limits.maxRounds + 2) st1

theorem truncated_gives_up {Q : Type} (oracle : Option (List Q) → Q → Verdict)
    (cs : CandidateSet) (qs : List Q) (limits : Limits) (htrunc : cs.truncated = true) :
    conclude (runInference oracle cs qs limits) ≠ .valid := by
  simp [runInference, initInference, htrunc, conclude]

theorem runRounds_rounds_le {Q : Type} (oracle : Option (List Q) → Q → Verdict)
    (qs : List Q) (limits : Limits) (fuel : Nat) (st : InferenceState)
    (hle : st.rounds ≤ limits.maxRounds) :
    (runRounds oracle qs limits fuel st).rounds ≤ limits.maxRounds := by
  induction fuel generalizing st with
  | zero => exact hle
  | succ fuel ih =>
    unfold runRounds
    split
    · exact hle
    · split
      · exact hle
      · split
        · exact hle
        · apply ih
          dsimp only
          omega

theorem runRounds_terminates_converged {Q : Type} (oracle : Option (List Q) → Q → Verdict)
    (qs : List Q) (limits : Limits) :
    ∀ (fuel : Nat) (st : InferenceState),
      st.status = .inferring →
      aliveCount st.alive + (if st.changed then 1 else 0) < fuel →
      st.rounds + aliveCount st.alive + (if st.changed then 1 else 0) ≤ limits.maxRounds →
      (runRounds oracle qs limits fuel st).status = .converged := by
  intro fuel
  induction fuel with
  | zero => intro st _ hfuel _; omega
  | succ fuel ih =>
    intro st hst hfuel hlim
    unfold runRounds
    have hinf : ¬ (st.status ≠ .inferring) := by simp [hst]
    simp only [hinf, ↓reduceIte]
    cases hch : st.changed with
    | false =>
      simp
    | true =>
      simp only [Bool.not_true, Bool.false_eq_true, ↓reduceIte]
      have hlt : ¬ (st.rounds ≥ limits.maxRounds) := by
        simp only [hch, ↓reduceIte] at hlim
        omega
      simp only [hlt, ↓reduceIte]
      cases hch2 : (retirePass (oracle (some (aliveCandidates qs st.alive))) qs st.alive).2 with
      | false =>
        apply ih _ rfl
        · have hle := retirePass_aliveCount_le (oracle (some (aliveCandidates qs st.alive))) qs st.alive
          simp only [hch, ↓reduceIte] at hfuel
          simp only [Bool.false_eq_true, ↓reduceIte]
          omega
        · have hle := retirePass_aliveCount_le (oracle (some (aliveCandidates qs st.alive))) qs st.alive
          simp only [hch, ↓reduceIte] at hlim
          simp only [Bool.false_eq_true, ↓reduceIte]
          omega
      | true =>
        have hdec := retirePass_changed_decreases (oracle (some (aliveCandidates qs st.alive))) qs st.alive hch2
        apply ih _ rfl
        · simp only [hch, ↓reduceIte] at hfuel ⊢
          omega
        · simp only [hch, ↓reduceIte] at hlim ⊢
          omega

theorem aliveCount_replicate_true (n : Nat) : aliveCount (List.replicate n true) = n := by
  induction n with
  | zero => rfl
  | succ n ih => simp [List.replicate_succ, aliveCount, ih]

theorem inference_terminates_bounded {Q : Type} (oracle : Option (List Q) → Q → Verdict)
    (cs : CandidateSet) (qs : List Q) (limits : Limits)
    (hnotrunc : cs.truncated = false) (hlim : qs.length < limits.maxRounds) :
    (runInference oracle cs qs limits).status = .converged ∧
    (runInference oracle cs qs limits).rounds ≤ limits.maxRounds := by
  unfold runInference
  simp only [initInference, hnotrunc, Bool.false_eq_true, ↓reduceIte, ne_eq, not_true_eq_false]
  have hle : aliveCount (retirePass (oracle none) qs (List.replicate qs.length true)).1 ≤ qs.length := by
    have := retirePass_aliveCount_le (oracle none) qs (List.replicate qs.length true)
    rwa [aliveCount_replicate_true] at this
  constructor
  · apply runRounds_terminates_converged oracle qs limits (limits.maxRounds + 2) _ rfl
    · simp only [↓reduceIte]; omega
    · simp only [↓reduceIte]; omega
  · exact runRounds_rounds_le oracle qs limits (limits.maxRounds + 2) _ (Nat.zero_le _)

/-- Invariant maintained across Houdini rounds:
    1. `alive.length = qs.length`
    2. Every currently alive candidate holds at loop entry (`Valid L none q`).
    3. If `changed = false`, every currently alive candidate is preserved by the backedge under
       the current alive conjunction (`Valid L (some current) q`).
    4. `status = .converged` only when `changed = false`. -/
structure RoundInv {S Q : Type} (L : Loop S Q) (qs : List Q) (st : InferenceState) : Prop where
  len : qs.length = st.alive.length
  entry : ∀ q ∈ aliveCandidates qs st.alive, Valid L none q
  stable : st.changed = false →
    ∀ q ∈ aliveCandidates qs st.alive, Valid L (some (aliveCandidates qs st.alive)) q
  conv : st.status = .converged → st.changed = false

theorem runRounds_sound {S Q : Type} (L : Loop S Q)
    (oracle : Option (List Q) → Q → Verdict)
    (hsound : ∀ phase q, oracle phase q = .valid → Valid L phase q)
    (qs : List Q) (limits : Limits) :
    ∀ (fuel : Nat) (st : InferenceState),
      RoundInv L qs st →
      (runRounds oracle qs limits fuel st).status = .converged →
      InductiveFamily L (aliveCandidates qs (runRounds oracle qs limits fuel st).alive) := by
  intro fuel
  induction fuel with
  | zero =>
    intro st hinv hconv
    simp only [runRounds] at hconv ⊢
    intro q hq
    exact ⟨hinv.entry q hq, hinv.stable (hinv.conv hconv) q hq⟩
  | succ fuel ih =>
    intro st hinv hconv
    unfold runRounds at hconv ⊢
    by_cases hinf : st.status ≠ .inferring
    · rw [if_pos hinf] at hconv ⊢
      intro q hq
      exact ⟨hinv.entry q hq, hinv.stable (hinv.conv hconv) q hq⟩
    · rw [if_neg hinf] at hconv ⊢
      by_cases hch : st.changed = false
      · have hnc : (!st.changed) = true := by simp [hch]
        rw [if_pos hnc] at hconv ⊢
        intro q hq
        exact ⟨hinv.entry q hq, hinv.stable hch q hq⟩
      · have hnc : ¬ ((!st.changed) = true) := by
          cases h : st.changed <;> simp_all
        rw [if_neg hnc] at hconv ⊢
        by_cases hlim : st.rounds ≥ limits.maxRounds
        · rw [if_pos hlim] at hconv
          simp at hconv
        · rw [if_neg hlim] at hconv ⊢
          let current := aliveCandidates qs st.alive
          let pass := retirePass (oracle (some current)) qs st.alive
          apply ih _ _ hconv
          refine ⟨?_, ?_, ?_, ?_⟩
          · exact hinv.len.trans (retirePass_length _ qs st.alive hinv.len).symm
          · intro q hq
            exact hinv.entry q ((retirePass_sublist _ qs st.alive).subset hq)
          · intro hnc q hq
            have heq := retirePass_unchanged_eq (oracle (some current)) qs st.alive hinv.len hnc
            have hval := retirePass_valid L (some current) (oracle (some current))
              (hsound (some current)) qs st.alive q hq
            simpa [current, heq] using hval
          · intro h; simp at h

/-- Main soundness theorem for bounded Houdini inference (`refine.ves:541-721`):
    Requires ONLY oracle soundness (no completeness or totality!). If `conclude` returns
    `Verdict.valid`, then the surviving alive candidates form a `LoopQualifiers.InductiveFamily`
    and hold on every reachable loop state (`LoopQualifiers.Reaches`). -/
theorem converged_inductive_sound {S Q : Type} (L : Loop S Q)
    (oracle : Option (List Q) → Q → Verdict)
    (hsound : ∀ phase q, oracle phase q = .valid → Valid L phase q)
    (cs : CandidateSet) (qs : List Q) (limits : Limits)
    (hvalid : conclude (runInference oracle cs qs limits) = .valid) :
    let kept := aliveCandidates qs (runInference oracle cs qs limits).alive
    InductiveFamily L kept ∧ ∀ s, Reaches L s → Models L kept s := by
  have hconv : (runInference oracle cs qs limits).status = .converged := by
    unfold conclude at hvalid
    cases h : (runInference oracle cs qs limits).status <;> simp [h] at hvalid
    rfl
  have hnotrunc : cs.truncated = false := by
    cases ht : cs.truncated
    · rfl
    · exact False.elim (truncated_gives_up oracle cs qs limits ht hvalid)
  have hind : InductiveFamily L (aliveCandidates qs (runInference oracle cs qs limits).alive) := by
    unfold runInference at hconv ⊢
    simp only [initInference, hnotrunc, Bool.false_eq_true, ↓reduceIte, ne_eq, not_true_eq_false] at hconv ⊢
    apply runRounds_sound L oracle hsound qs limits (limits.maxRounds + 2) _ _ hconv
    refine ⟨?_, ?_, ?_, ?_⟩
    · have hlen0 : qs.length = (List.replicate qs.length true).length := by simp
      exact hlen0.trans (retirePass_length _ qs _ hlen0).symm
    · exact retirePass_valid L none (oracle none) (hsound none) qs (List.replicate qs.length true)
    · intro h; simp at h
    · intro h; simp at h
  refine ⟨hind, fun s hreach => ?_⟩
  induction hreach with
  | initial start => exact fun q hq => (hind q hq).1 _ start
  | step _ edge ih => exact fun q hq => (hind q hq).2 _ _ ih edge

theorem runRounds_greatest {S Q : Type} (L : Loop S Q)
    (oracle : Option (List Q) → Q → Verdict)
    (hexact : ∀ phase q, Valid L phase q → oracle phase q = .valid)
    (qs : List Q) (limits : Limits) :
    ∀ (fuel : Nat) (st : InferenceState),
      (∀ rival, rival ⊆ qs → InductiveFamily L rival → rival ⊆ aliveCandidates qs st.alive) →
      ∀ rival, rival ⊆ qs → InductiveFamily L rival →
        rival ⊆ aliveCandidates qs (runRounds oracle qs limits fuel st).alive := by
  intro fuel
  induction fuel with
  | zero =>
    intro st hdom rival hsub hinv
    exact hdom rival hsub hinv
  | succ fuel ih =>
    intro st hdom rival hsub hinv
    unfold runRounds
    split
    · exact hdom rival hsub hinv
    · split
      · exact hdom rival hsub hinv
      · split
        · exact hdom rival hsub hinv
        · apply ih _ _ rival hsub hinv
          intro r hr_sub hr_inv q hq
          have hmem : q ∈ aliveCandidates qs st.alive := hdom r hr_sub hr_inv hq
          apply retirePass_complete L (some (aliveCandidates qs st.alive))
            (oracle (some (aliveCandidates qs st.alive)))
            (hexact (some (aliveCandidates qs st.alive))) qs st.alive q hmem
          intro s t hfacts hedge
          exact (hr_inv q hq).2 s t (fun x hx => hfacts x (hdom r hr_sub hr_inv hx)) hedge

/-- When the oracle is additionally exact (`Valid → Verdict.valid`, never `unknown`),
    the surviving candidate set is the greatest inductive subset of `qs`. -/
theorem converged_greatest_when_exact {S Q : Type} (L : Loop S Q)
    (oracle : Option (List Q) → Q → Verdict)
    (hsound : ∀ phase q, oracle phase q = .valid → Valid L phase q)
    (hexact : ∀ phase q, Valid L phase q → oracle phase q = .valid)
    (cs : CandidateSet) (qs : List Q) (limits : Limits)
    (hnotrunc : cs.truncated = false) (hlim : qs.length < limits.maxRounds) :
    let kept := aliveCandidates qs (runInference oracle cs qs limits).alive
    kept.Sublist qs ∧ InductiveFamily L kept ∧
    ∀ rival, rival ⊆ qs → InductiveFamily L rival → rival ⊆ kept := by
  have hterm := inference_terminates_bounded oracle cs qs limits hnotrunc hlim
  have hvalid : conclude (runInference oracle cs qs limits) = .valid := by
    simp [conclude, hterm.1]
  have hind := (converged_inductive_sound L oracle hsound cs qs limits hvalid).1
  refine ⟨aliveCandidates_sublist qs _, hind, ?_⟩
  unfold runInference
  simp only [initInference, hnotrunc, Bool.false_eq_true, ↓reduceIte, ne_eq, not_true_eq_false]
  apply runRounds_greatest L oracle hexact qs limits (limits.maxRounds + 2)
  intro rival hr_sub hr_inv q hq
  have hmem : q ∈ aliveCandidates qs (List.replicate qs.length true) := by
    rw [aliveCandidates_replicate_true]; exact hr_sub hq
  exact retirePass_complete L none (oracle none) (hexact none) qs
    (List.replicate qs.length true) q hmem (hr_inv q hq).1

/-! ### 3. Index-Equality Substitution Soundness (`bind_index_equalities` in `source_proof.ves:3047`) -/

/-- Replace variable `i` with variable `k`'s value in a scalar state. -/
def substWord {w : Nat} (s : ScalarState w) (i k : Nat) : ScalarState w :=
  { s with words := fun j => if j = i then s.words k else s.words j }

theorem substWord_eq_self {w : Nat} (s : ScalarState w) (i k : Nat)
    (heq : s.words i = s.words k) : substWord s i k = s := by
  cases s with
  | mk words flags =>
    simp only [substWord]
    congr
    funext j
    split
    · next h => subst h; exact heq.symm
    · rfl

/-- If `EQ(i, k)` is in the current alive qualifier list `current`, then any state modeling
    `current` is unchanged by substituting `k` for `i`, so `Models L current` and backedge
    validity obligations are preserved identically. -/
theorem subst_eq_sound {w : Nat} (L : Loop (ScalarState w) Candidate)
    (hholds : ∀ c s, L.holds c s ↔ evalCandidate s c)
    (current : List Candidate) (i k : Nat)
    (hmem : ⟨.eqVar, i, k⟩ ∈ current) :
    ∀ s, Models L current s →
      substWord s i k = s ∧
      (∀ t, L.back (substWord s i k) t ↔ L.back s t) := by
  intro s hmod
  have heq_cand : evalCandidate s ⟨.eqVar, i, k⟩ :=
    (hholds ⟨.eqVar, i, k⟩ s).mp (hmod ⟨.eqVar, i, k⟩ hmem)
  have hsame : substWord s i k = s := substWord_eq_self s i k heq_cand
  exact ⟨hsame, fun t => by rw [hsame]⟩

/-! ### 4. QF_UFBV Ackermann Congruence Pipeline Soundness (`refine.ves:145-405`) -/

/-- Check that every pairwise congruence between recorded ground calls holds under `env`. -/
def CongruenceHolds {A R : Type} (calls : (Nat → Bool) → List (Vesper.GroundCalls.Call A R))
    (env : Nat → Bool) : Prop :=
  (calls env).Pairwise Vesper.GroundCalls.Agrees

/-- Soundness of QF_UFBV Ackermann reduction (`refine.ves:145-405`):
    When `overflowed = false` and `congLit` faithfully encodes the pairwise congruence constraints
    of `calls` (`CongruenceHolds calls env → evalLit g env congLit = true`), if `proveUnderCounterexample`
    under `assumed ∧ congLit` is UNSAT, then for every interpretation `f` of the uninterpreted
    functions and every input valuation `env` satisfying `assumed`, `reach`, and `Represents (calls env) f`,
    the goal is both defined and true. -/
theorem ackermann_check_sound {A R : Type} {g : AIG} (hwf : WellFormed g)
    {assumed congLit reach : Nat}
    (ha : ValidLit g assumed) (hc : ValidLit g congLit) (hr : ValidLit g reach)
    (goal : CircuitTerm 1) (hg : goal.valid g)
    (calls : (Nat → Bool) → List (Vesper.GroundCalls.Call A R))
    (hcong_enc : ∀ env, CongruenceHolds calls env → evalLit g env congLit = true)
    (overflowed : Bool) (hno_ovf : overflowed = false)
    (hunsat :
      let r1 := andGate g assumed congLit
      let r2 := proveUnderCounterexample r1.1 r1.2 reach goal
      AIGUnsat r2.1 r2.2) :
    ∀ (f : Nat → A → R) (env : Nat → Bool),
      Vesper.GroundCalls.Represents (calls env) f →
      evalLit g env assumed = true →
      evalLit g env reach = true →
      evalLit g env goal.defined = true ∧ evalLit g env goal.boolBit = true := by
  intro f env hrep hA hR
  have _ := hno_ovf
  have hpair : CongruenceHolds calls env := Vesper.GroundCalls.congruence (calls env) f hrep
  have hC : evalLit g env congLit = true := hcong_enc env hpair
  let r1 := andGate g assumed congLit
  have he1 := andGate_extends g assumed congLit
  have hwf1 := andGate_wf hwf ha hc
  have hv1 := andGate_valid g assumed congLit
  have hg1 : goal.valid r1.1 := ⟨hg.1.mono he1, hg.2.mono he1⟩
  have hAC : evalLit r1.1 env r1.2 = true := by
    rw [andGate_eval hwf env ha hc, hA, hC]; rfl
  have hR1 : evalLit r1.1 env reach = true := by
    rw [evalLit_extends he1 hwf env hr]; exact hR
  have hres := proveUnder_unsat_sound hwf1 hv1 (hr.mono he1) goal hg1 hunsat env hAC hR1
  have hv_val : ValidLit g goal.boolBit := hg.1 _ (List.head_mem _)
  rw [evalLit_extends he1 hwf env hg.2, evalLit_extends he1 hwf env hv_val] at hres
  exact hres

end Vesper.QualifierInference
