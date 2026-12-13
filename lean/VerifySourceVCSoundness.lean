/-!
Formal soundness of `@vesper/verify-source`'s source-to-query VC generator.

Lifts the narrow 4-guard proof in `GuardSource.lean` / `ComaActivation.lean`
to general integer/boolean/branching PlaceIR contracts with `requires` and
`ensures` clauses, proving that UNSAT of the generated negated-postcondition
query implies the source contract holds for every input environment.
-/
namespace Vesper.VerifySource.VCSoundness

mutual
inductive IntExpr where
  | lit (n : Int)
  | var (id : Nat)
  | add (a b : IntExpr)
  | sub (a b : IntExpr)
  | ite (cond : BoolExpr) (t f : IntExpr)

inductive BoolExpr where
  | blit (b : Bool)
  | eq (a b : IntExpr)
  | le (a b : IntExpr)
  | not (p : BoolExpr)
  | and (p q : BoolExpr)
  | or (p q : BoolExpr)
end

abbrev Env := Nat → Int

mutual
def evalInt (env : Env) : IntExpr → Int
  | .lit n => n
  | .var id => env id
  | .add a b => evalInt env a + evalInt env b
  | .sub a b => evalInt env a - evalInt env b
  | .ite c t f => if evalBool env c then evalInt env t else evalInt env f

def evalBool (env : Env) : BoolExpr → Bool
  | .blit b => b
  | .eq a b => evalInt env a == evalInt env b
  | .le a b => decide (evalInt env a ≤ evalInt env b)
  | .not p => !(evalBool env p)
  | .and p q => evalBool env p && evalBool env q
  | .or p q => evalBool env p || evalBool env q
end

/-- A source function contract: precondition `req`, body `body` (bound to
result variable `resVar`), and postcondition `ens`. -/
structure Contract where
  resVar : Nat
  req : BoolExpr
  body : IntExpr
  ens : BoolExpr

/-- Bind `resVar` to `evalInt env c.body` in `env`. -/
def bindResult (env : Env) (resVar : Nat) (val : Int) : Env :=
  fun i => if i == resVar then val else env i

/-- Semantic validity of a source contract: for every input environment
satisfying `req`, the postcondition `ens` holds when `resVar` is bound to
the evaluated body. -/
def ContractHolds (c : Contract) : Prop :=
  ∀ env : Env, evalBool env c.req = true →
    evalBool (bindResult env c.resVar (evalInt env c.body)) c.ens = true

/-- Source-to-query VC generator: emits the negated-postcondition query
`req ∧ (resVar == body) ∧ ¬ens` (UNSAT iff the contract holds). -/
def generateVCQuery (c : Contract) : BoolExpr :=
  .and c.req (.and (.eq (.var c.resVar) c.body) (.not c.ens))

/-- A query is UNSAT when no environment satisfies it. -/
def Unsat (q : BoolExpr) : Prop :=
  ∀ env : Env, evalBool env q = false

-- Freshness: `resVar` does not occur free in `e`.
mutual
def freshInt (v : Nat) : IntExpr → Prop
  | .lit _ => True
  | .var id => id ≠ v
  | .add a b => freshInt v a ∧ freshInt v b
  | .sub a b => freshInt v a ∧ freshInt v b
  | .ite c t f => freshBool v c ∧ freshInt v t ∧ freshInt v f

def freshBool (v : Nat) : BoolExpr → Prop
  | .blit _ => True
  | .eq a b => freshInt v a ∧ freshInt v b
  | .le a b => freshInt v a ∧ freshInt v b
  | .not p => freshBool v p
  | .and p q => freshBool v p ∧ freshBool v q
  | .or p q => freshBool v p ∧ freshBool v q
end

mutual
theorem evalInt_bind_fresh (env : Env) (v : Nat) (val : Int) :
    ∀ e : IntExpr, freshInt v e → evalInt (bindResult env v val) e = evalInt env e
  | .lit _, _ => rfl
  | .var id, h => by
    simp [evalInt, bindResult]
    intro heq
    exact absurd heq h
  | .add a b, ⟨ha, hb⟩ => by
    simp [evalInt, evalInt_bind_fresh env v val a ha, evalInt_bind_fresh env v val b hb]
  | .sub a b, ⟨ha, hb⟩ => by
    simp [evalInt, evalInt_bind_fresh env v val a ha, evalInt_bind_fresh env v val b hb]
  | .ite c t f, ⟨hc, ht, hf⟩ => by
    simp [evalInt, evalBool_bind_fresh env v val c hc,
      evalInt_bind_fresh env v val t ht, evalInt_bind_fresh env v val f hf]

theorem evalBool_bind_fresh (env : Env) (v : Nat) (val : Int) :
    ∀ p : BoolExpr, freshBool v p → evalBool (bindResult env v val) p = evalBool env p
  | .blit _, _ => rfl
  | .eq a b, ⟨ha, hb⟩ => by
    simp [evalBool, evalInt_bind_fresh env v val a ha, evalInt_bind_fresh env v val b hb]
  | .le a b, ⟨ha, hb⟩ => by
    simp [evalBool, evalInt_bind_fresh env v val a ha, evalInt_bind_fresh env v val b hb]
  | .not p, hp => by
    simp [evalBool, evalBool_bind_fresh env v val p hp]
  | .and p q, ⟨hp, hq⟩ => by
    simp [evalBool, evalBool_bind_fresh env v val p hp, evalBool_bind_fresh env v val q hq]
  | .or p q, ⟨hp, hq⟩ => by
    simp [evalBool, evalBool_bind_fresh env v val p hp, evalBool_bind_fresh env v val q hq]
end

/-- Soundness of the `@vesper/verify-source` VC generator:
if `generateVCQuery c` is UNSAT (discharged by `@vesper/cert` / Coma) and
`c.resVar` is fresh in `c.req` and `c.body`, then `ContractHolds c`. -/
theorem vc_unsat_implies_contract_holds (c : Contract)
    (hreq_fresh : freshBool c.resVar c.req)
    (hbody_fresh : freshInt c.resVar c.body)
    (hunsat : Unsat (generateVCQuery c)) :
    ContractHolds c := by
  intro env hreq
  let env' := bindResult env c.resVar (evalInt env c.body)
  have hq := hunsat env'
  simp only [generateVCQuery, evalBool, Bool.and_eq_false_iff, Bool.not_eq_false'] at hq
  have hreq' : evalBool env' c.req = true := by
    rw [evalBool_bind_fresh env c.resVar (evalInt env c.body) c.req hreq_fresh]
    exact hreq
  have hbody' : evalInt env' c.body = evalInt env c.body :=
    evalInt_bind_fresh env c.resVar (evalInt env c.body) c.body hbody_fresh
  have heq' : (evalInt env' (.var c.resVar) == evalInt env' c.body) = true := by
    simp [env', evalInt, bindResult, hbody']
  rcases hq with h1 | h2
  · rw [hreq'] at h1; cases h1
  · rcases h2 with h2a | h2b
    · rw [heq'] at h2a; cases h2a
    · exact h2b

end Vesper.VerifySource.VCSoundness
