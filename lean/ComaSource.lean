import ComaTranslation
import KernelReceiptMain

namespace Vesper.ComaTranslation
open Kernel Kernel.Obligation

-- Obligation lists are supplied by the caller from source. The manifest
-- cannot provide the expected formulas, their labels or the pin set.
def covers (qs : List Stream.Expected) (label : Nat → Nat) (f : Formula) : Bool :=
  qs.any fun r => match r.claim with
    | .goal q _ _ => validates label f q
    | _ => false

theorem covers_sound {qs : List Stream.Expected} {label : Nat → Nat} {f : Formula}
    (covered : covers qs label f = true)
    (good : ∀ r ∈ qs, r.claim.Valid) (σ : Assignment) :
    f.run σ = true := by
  obtain ⟨r, mem, ok⟩ := List.any_eq_true.mp covered
  have valid := good r mem
  cases h : r.claim <;> rw [h] at valid ok <;> try contradiction
  exact validates_sound ok valid σ

-- Keep the production checkBytes size limits, parser, no-pins policy
-- and verification logic. The additional check is purely restrictive.
def checkDerived (manifest receipt : ByteArray) (fs : List Formula)
    (label : Nat → Nat := id) : Bool :=
  Kernel.CLI.checkBytes manifest receipt ByteArray.empty &&
    match String.fromUTF8? manifest with
    | none => false
    | some text => match Kernel.CLI.parseManifest text with
      | .error _ => false
      | .ok source => fs.all (covers source.obligations label)

theorem checkDerived_sound {manifest receipt : ByteArray} {fs : List Formula}
    {label : Nat → Nat} (ok : checkDerived manifest receipt fs label = true) :
    ∀ f ∈ fs, ∀ σ, f.run σ = true := by
  obtain ⟨checked, covered⟩ := Bool.and_eq_true_iff.mp ok
  obtain ⟨text, m, decoded, parsed, _, good⟩ := Kernel.CLI.checkBytes_sound checked
  simp only [decoded, parsed, List.all_eq_true] at covered
  intro f mem
  exact covers_sound (covered _ mem) good

-- A pure expression fragment, with a lexical binder and short-circuit
-- conditionals. A let reads its initializer using the old environment.
inductive Code where
  | var (i : Nat)
  | invert (arg : Code)
  | andThen (a b : Code)
  | orElse (a b : Code)
  | branch (test yes no : Code)
  | bind (i : Nat) (value body : Code)

def update (env : Nat → α) (name : Nat) (val : α) (i : Nat) : α :=
  if name = i then val else env i

namespace Code
def run : Code → Assignment → Bool
  | .var i, σ => σ i
  | .invert e, σ => !(e.run σ)
  | .andThen a b, σ => if a.run σ then b.run σ else false
  | .orElse a b, σ => if a.run σ then true else b.run σ
  | .branch c t f, σ => if c.run σ then t.run σ else f.run σ
  | .bind i a b, σ => b.run (update σ i (a.run σ))

def lower : Code → (Nat → Formula) → Formula
  | .var i, env => env i
  | .invert e, env => .neg (e.lower env)
  | .andThen a b, env => .both (a.lower env) (b.lower env)
  | .orElse a b, env => .either (a.lower env) (b.lower env)
  | .branch c t f, env => .choose (c.lower env) (t.lower env) (f.lower env)
  | .bind i a b, env => b.lower (update env i (a.lower env))

theorem lower_sound (e : Code) (env : Nat → Formula) (σ : Assignment) :
    (e.lower env).run σ = e.run (fun x => (env x).run σ) := by
  induction e generalizing env with
  | var => rfl
  | invert a ih => simp only [lower, run, Formula.run, ih]
  | andThen a b ia ib =>
    simp only [lower, run, Formula.both, Formula.run, Operator.run, ia, ib]
    cases a.run (fun x => (env x).run σ) <;> simp
  | orElse a b ia ib =>
    simp only [lower, run, Formula.either, Formula.run, Operator.run, ia, ib]
    cases a.run (fun x => (env x).run σ) <;> simp
  | branch c t f ic it' iff' =>
    simp only [lower, run, Formula.run_choose, ic, it', iff']
  | bind i a b ia ib =>
    rw [lower, ib, run]
    congr 1
    funext j
    by_cases eq : i = j <;> simp [update, eq, ia]

def formula (e : Code) := e.lower .input

theorem formula_run (e : Code) (σ : Assignment) : e.formula.run σ = e.run σ :=
  lower_sound e .input σ
end Code

-- The public theorem speaks about executions of the two independently
-- specified expressions. Neither an evaluator equality premise nor a
-- semantic claim about the manifest appears in its hypotheses.
def contract (pre actual expected : Code) : Formula :=
  .given pre.formula (.same actual.formula expected.formula)

theorem checked_contract {pre actual expected : Code} {manifest receipt : ByteArray}
    {fs : List Formula} {label : Nat → Nat}
    (ok : checkDerived manifest receipt fs label = true)
    (required : contract pre actual expected ∈ fs) (σ : Assignment)
    (enabled : pre.run σ = true) : actual.run σ = expected.run σ := by
  have valid := checkDerived_sound ok _ required σ
  rw [contract, Formula.run_given, Formula.run_same, Code.formula_run,
    Code.formula_run, Code.formula_run] at valid
  exact valid enabled

end Vesper.ComaTranslation
