import ComaSource
import GuardSource

/-! Source-side activation for guarded postconditions in the pure Boolean
fragment. A checked implication need never take its successful branch.
Here the branch witness must satisfy the precondition and the guard after
executing the body, including lexical shadowing of the result name. -/
namespace Vesper.ComaTranslation.Activation

open Kernel.Obligation

-- Only enumerate the free inputs. A large, sparse name need not
-- force enumeration of all the indices below it.
def inputs : Code → List Nat
  | .var i => [i]
  | .invert e => inputs e
  | .andThen a b | .orElse a b => inputs a ++ inputs b
  | .branch t a b => inputs t ++ (inputs a ++ inputs b)
  | .bind i val body => inputs val ++ (inputs body).filter (fun x => x != i)

theorem inputs_determine (e : Code) (σ τ : Assignment)
    (agree : ∀ i ∈ inputs e, σ i = τ i) : e.run σ = e.run τ := by
  induction e generalizing σ τ with
  | var i => exact agree i (by simp [inputs])
  | invert e ih => rw [Code.run, Code.run, ih σ τ agree]
  | andThen a b ia ib | orElse a b ia ib =>
    rw [Code.run, Code.run, ia σ τ (fun x h => agree x (by simp [inputs, h])),
      ib σ τ (fun x h => agree x (by simp [inputs, h]))]
  | branch t a b it ia ib =>
    rw [Code.run, Code.run, it σ τ (fun x h => agree x (by simp [inputs, h])),
      ia σ τ (fun x h => agree x (by simp [inputs, h])),
      ib σ τ (fun x h => agree x (by simp [inputs, h]))]
  | bind i val body iv ib =>
    have init := iv σ τ (fun x h => agree x (by simp [inputs, h]))
    rw [Code.run, Code.run, init]
    apply ib
    intro x hx
    by_cases eq : x = i
    · simp [update, eq]
    · have prior := agree x (by simp [inputs, hx, eq])
      simp [update, Ne.symm eq, prior]

-- Build a finite search tree, returning an actual assignment rather than
-- asking the caller to prove a satisfiability premise.
def search (test : Assignment → Bool) (σ : Assignment) : List Nat → Option Assignment
  | [] => if test σ then some σ else none
  | i :: rest =>
    match search test (update σ i false) rest with
    | some witness => some witness
    | none => search test (update σ i true) rest

theorem search_sound {test : Assignment → Bool} {σ τ : Assignment} {xs : List Nat}
    (found : search test σ xs = some τ) : test τ = true := by
  induction xs generalizing σ with
  | nil =>
    simp only [search] at found
    split at found <;> try contradiction
    obtain rfl := Option.some.inj found
    assumption
  | cons x xs ih =>
    rw [search] at found
    split at found
    · rename_i witness hit
      obtain rfl := Option.some.inj found
      exact ih hit
    · exact ih found

theorem search_complete {test : Assignment → Bool} {τ : Assignment}
    (good : test τ = true) (xs : List Nat) (σ : Assignment)
    (enough : ∀ ρ : Assignment, (∀ i ∉ xs, ρ i = σ i) →
      (∀ i ∈ xs, ρ i = τ i) → test ρ = test τ) :
    (search test σ xs).isSome = true := by
  induction xs generalizing σ with
  | nil =>
    have same := enough σ (fun _ _ => rfl) (by simp)
    simp [search, same, good]
  | cons i rest ih =>
    have next : (search test (update σ i (τ i)) rest).isSome = true := by
      apply ih
      intro ρ outside inside
      apply enough ρ
      · intro j hj
        simp only [List.mem_cons, not_or] at hj
        simpa [update, Ne.symm hj.1] using outside j hj.2
      · intro j hj
        by_cases h : j ∈ rest
        · exact inside j h
        · have eq := (List.mem_cons.mp hj).resolve_right h
          subst j
          simpa [update] using outside i h
    rw [search]
    split
    · rfl
    · rename_i miss
      cases val : τ i with
      | false => simp [val, miss] at next
      | true => rwa [val] at next

def witness (e : Code) : Option Assignment :=
  search (fun σ => e.run σ) (fun _ => false) (inputs e).eraseDups

theorem witness_exact (e : Code) :
    (witness e).isSome = true ↔ ∃ σ, e.run σ = true := by
  constructor
  · intro found
    obtain ⟨τ, hit⟩ := Option.isSome_iff_exists.mp found
    exact ⟨τ, search_sound hit⟩
  · rintro ⟨σ, h⟩
    refine search_complete (test := fun ρ => e.run ρ) h _ _ ?_
    intro ρ _ agree
    exact inputs_determine e ρ σ (fun i hv => agree i (by simpa using hv))

structure Program where
  pre : Code
  body : Code
  result : Nat

structure Clause where
  guard : Code
  post : Code

-- The guard and postcondition observe the same completed execution.
-- The result name may shadow a free input to the body or precondition.
def Program.output (p : Program) (σ : Assignment) :=
  update σ p.result (p.body.run σ)

def Active (p : Program) (c : Clause) (σ : Assignment) : Prop :=
  p.pre.run σ = true ∧ c.guard.run (p.output σ) = true

def Program.enable (p : Program) (c : Clause) : Code :=
  .andThen p.pre (.bind p.result p.body c.guard)

theorem enable_exact (p : Program) (c : Clause) (σ : Assignment) :
    (p.enable c).run σ = true ↔ Active p c σ := by
  cases h : p.pre.run σ <;> simp [Program.enable, Code.run, h, Active, Program.output]

-- The antecedent of the postcondition remains inside the correctness
-- query, separately from the source precondition used by the prover.
def Program.obligation (p : Program) (c : Clause) : Formula :=
  .given p.pre.formula
    (.given (Code.bind p.result p.body c.guard).formula
      (Code.bind p.result p.body c.post).formula)

theorem obligation_exact (p : Program) (c : Clause) (σ : Assignment) :
    (p.obligation c).run σ = true ↔ (Active p c σ → c.post.run (p.output σ) = true) := by
  simp only [Program.obligation, Formula.run_given, Code.formula_run, Code.run,
    Program.output, Active, and_imp]

def live (p : Program) (clauses : List Clause) : Bool :=
  !clauses.isEmpty && clauses.all (fun c => (witness (p.enable c)).isSome)

theorem live_exact (p : Program) (cs : List Clause) :
    live p cs = true ↔ cs ≠ [] ∧ ∀ c ∈ cs, ∃ σ, Active p c σ := by
  simp [live, List.all_eq_true, witness_exact, enable_exact]

-- Do not accept an empty contract or let one active clause provide a
-- witness for an inactive sibling. The structural validation still checks
-- the complete list of caller-derived obligations against the stream.
def check (p : Program) (cs : List Clause) (manifest receipt : ByteArray)
    (label : Nat → Nat := id) : Bool :=
  live p cs && checkDerived manifest receipt (cs.map p.obligation) label

theorem checked {p cs manifest receipt label} (ok : check p cs manifest receipt label = true) :
    cs ≠ [] ∧ ∀ c ∈ cs,
      (∀ σ, Active p c σ → c.post.run (p.output σ) = true) ∧
      (∃ σ, witness (p.enable c) = some σ ∧ Active p c σ ∧ c.post.run (p.output σ) = true) := by
  obtain ⟨liveAll, verified⟩ := Bool.and_eq_true_iff.mp ok
  refine ⟨((live_exact p cs).mp liveAll).1, ?_⟩
  intro c hc
  have sound (σ : Assignment) : Active p c σ → c.post.run (p.output σ) = true :=
    (obligation_exact p c σ).mp
      (checkDerived_sound verified _ (List.mem_map_of_mem hc) σ)
  have found := List.all_eq_true.mp (Bool.and_eq_true_iff.mp liveAll).2 c hc
  obtain ⟨σ, hw⟩ := Option.isSome_iff_exists.mp found
  have hit : Active p c σ := (enable_exact p c σ).mp (search_sound hw)
  exact ⟨sound, σ, hw, hit, sound σ hit⟩

-- A dead guard cannot be repaired by changing the receipt, relabeling
-- the atoms, or appending further claims.
theorem dead_rejected {p cs c} (hc : c ∈ cs) (dead : ∀ σ, ¬Active p c σ)
    (manifest receipt : ByteArray) (label : Nat → Nat) :
    check p cs manifest receipt label = false := by
  apply Bool.eq_false_iff.mpr
  intro ok
  obtain ⟨σ, _, active, _⟩ := ((checked ok).2 c hc).2
  exact dead σ active

-- Negating a consequent is a discriminating negative control only if its
-- guard fires. The mutant need not reuse the original stream or labels.
def Clause.flip (c : Clause) : Clause := { c with post := .invert c.post }

theorem rejects_flip {p cs manifest receipt label}
    (ok : check p cs manifest receipt label = true) {c} (hc : c ∈ cs)
    {mutant : List Clause} (changed : c.flip ∈ mutant)
    (otherManifest otherReceipt : ByteArray) (otherLabel : Nat → Nat) :
    checkDerived otherManifest otherReceipt (mutant.map p.obligation) otherLabel = false := by
  obtain ⟨σ, _, active, holds⟩ := ((checked ok).2 c hc).2
  apply Bool.eq_false_iff.mpr
  intro replayed
  have flipped := (obligation_exact p c.flip σ).mp
    (checkDerived_sound replayed _ (List.mem_map_of_mem changed) σ) active
  simp [Clause.flip, Code.run, holds] at flipped

-- A successful output witness need not distinguish the predicates on
-- which that success was meant to depend. Compute a pair changing only
-- one input and keeping both preconditions true.
def toggle (i : Nat) (σ : Assignment) : Assignment := update σ i (!σ i)

def flipInput (i : Nat) (e : Code) : Code := .bind i (.invert (.var i)) e

theorem run_flip (i : Nat) (e : Code) (σ : Assignment) :
    (flipInput i e).run σ = e.run (toggle i σ) := rfl

theorem toggle_exact (i : Nat) (σ τ : Assignment) :
    τ = toggle i σ ↔ τ i ≠ σ i ∧ ∀ j, j ≠ i → τ j = σ j := by
  constructor
  · rintro rfl
    constructor
    · cases h : σ i <;> simp [toggle, update, h]
    · intro j ne
      simp [toggle, update, Ne.symm ne]
  · rintro ⟨different, same⟩
    funext j
    by_cases eq : j = i
    · subst j
      cases h : σ i <;> cases k : τ i <;> simp_all [toggle, update]
    · simp [toggle, update, Ne.symm eq, same j eq]

def distinguishes (p : Program) (i : Nat) : Code :=
  let other := flipInput i p.body
  .andThen p.pre (.andThen (flipInput i p.pre) (.branch p.body (.invert other) other))

def Independent (p : Program) (i : Nat) (σ τ : Assignment) : Prop :=
  σ i ≠ τ i ∧ (∀ j, j ≠ i → σ j = τ j) ∧ p.pre.run σ = true ∧ p.pre.run τ = true ∧
    p.body.run σ ≠ p.body.run τ

theorem distinguishes_exact (p : Program) (i : Nat) (σ : Assignment) :
    (distinguishes p i).run σ = true ↔ Independent p i σ (toggle i σ) := by
  have ⟨diff, same⟩ := (toggle_exact i σ (toggle i σ)).mp rfl
  have reverse : ∀ j, j ≠ i → σ j = toggle i σ j := fun j ne => (same j ne).symm
  unfold distinguishes Independent
  change (if p.pre.run σ then
            if p.pre.run (toggle i σ) then
              if p.body.run σ then !p.body.run (toggle i σ) else p.body.run (toggle i σ)
            else false
          else false) = true ↔ _
  cases p.pre.run σ <;> cases p.pre.run (toggle i σ) <;>
    cases p.body.run σ <;> cases p.body.run (toggle i σ) <;> simp
  all_goals exact ⟨Ne.symm diff, reverse⟩

def pair? (p : Program) (i : Nat) : Option (Assignment × Assignment) :=
  (witness (distinguishes p i)).map fun σ => (σ, toggle i σ)

theorem pair_sound {p i σ τ} (found : pair? p i = some (σ, τ)) : Independent p i σ τ := by
  obtain ⟨ρ, live, eq⟩ := Option.map_eq_some_iff.mp found
  cases eq
  exact (distinguishes_exact _ _ _).mp (search_sound live)

theorem pair_exact (p : Program) (i : Nat) :
    (pair? p i).isSome = true ↔ ∃ σ τ, Independent p i σ τ := by
  constructor
  · intro hit
    obtain ⟨⟨σ, τ⟩, found⟩ := Option.isSome_iff_exists.mp hit
    exact ⟨σ, τ, pair_sound found⟩
  · rintro ⟨σ, τ, h⟩
    have eq := (toggle_exact i σ τ).mpr ⟨Ne.symm h.1, fun j ne => (h.2.1 j ne).symm⟩
    subst τ
    rw [pair?, Option.isSome_map, witness_exact]
    exact ⟨σ, (distinguishes_exact _ _ _).mpr h⟩

namespace Production
open GuardSource

-- Preserve the positional meaning of the three declaration parameters.
def position : Slot → Nat
  | .first => 0
  | .second => 1
  | .third => 2

def triple (a b c : Bool) : Assignment
  | 0 => a
  | 1 => b
  | 2 => c
  | _ => false

def atInputs (σ : Assignment) (f : Bool → Bool → Bool → α) : α :=
  f (σ (position .first)) (σ (position .second)) (σ (position .third))

-- The Code grammar has no Boolean literal. Encode one without assuming
-- a distinguished true input, which would invalidate the search rule.
def constant (v : Bool) : Code :=
  let x := Code.var (position .first)
  if v then .orElse x (.invert x) else .andThen x (.invert x)

theorem constant_run (v : Bool) (σ : Assignment) : (constant v).run σ = v := by
  cases v <;> cases h : σ (position .first) <;> simp [constant, Code.run, h]

def lower : Expr → Code
  | .argument slot => .var (position slot)
  | .literal v => constant v
  | .group x => lower x
  | .neg x => .invert (lower x)
  | .both x y => .andThen (lower x) (lower y)
  | .either x y => .orElse (lower x) (lower y)

theorem lower_exact (e : Expr) (σ : Assignment) :
    (lower e).run σ = atInputs σ (fun a b c => e.run a b c) := by
  unfold atInputs
  induction e with
  | argument slot => cases slot <;> rfl
  | literal v => exact constant_run v σ
  | group x ih => exact ih
  | neg x ih => simp only [lower, Code.run, ih, Expr.run]
  | both x y ix iy | either x y ix iy => simp only [lower, Code.run, ix, iy, Expr.run]

def program (d : Declaration) : Program :=
  ⟨constant true, .branch (lower d.condition) (lower d.yes) (lower d.no), position .third + 1⟩

theorem program_exact (d : Declaration) (σ : Assignment) :
    (program d).body.run σ = atInputs σ d.result := by
  simp only [program, Code.run, lower_exact, atInputs, Declaration.result]

private def sample (r : Rule) (s : Slot) : Assignment :=
  match r with
  | .projection => triple true true true
  | .addition => triple false true true
  | .terminal =>
    match s with
    | .third => triple true true true
    | _ => triple true false false
  | .occurrence =>
    match s with
    | .third => triple false false false
    | _ => triple false true true

private theorem sample_changes (r : Rule) (s : Slot) :
    atInputs (sample r s) r.meaning ≠ atInputs (toggle (position s) (sample r s)) r.meaning := by
  cases r <;> cases s <;> decide +kernel

theorem pairs_found {r : Rule} {source manifest receipt : ByteArray} {d : Declaration}
    (ok : checkFor r source manifest receipt = true) (parsed : sourceDecl source = some d)
    (s : Slot) : (pair? (program d) (position s)).isSome = true := by
  have meaning (σ : Assignment) : (program d).body.run σ = atInputs σ r.meaning := by
    rw [program_exact]
    unfold atInputs
    simpa only [execute, parsed, Option.any_some] using
      checkFor_sound ok (σ (position .first)) (σ (position .second)) (σ (position .third))
  let σ := sample r s
  let i := position s
  have ⟨diff, same⟩ := (toggle_exact i σ (toggle i σ)).mp rfl
  refine (pair_exact _ _).mpr ⟨σ, toggle i σ, Ne.symm diff, fun j h => (same j h).symm,
    constant_run true _, constant_run true _, ?_⟩
  rw [meaning, meaning]
  exact sample_changes r s

-- Compare the source and both graph projections on a witness, at the
-- canonical extension that sets all auxiliary input atoms to false.
def extension (σ : Assignment) : Assignment := atInputs σ triple

def Agrees (source : ByteArray) (d : Declaration) (q : Goal) (l : Links)
    (σ : Assignment) : Prop :=
  let read := evaluate q (extension σ)
  let observed := (program d).body.run σ
  read l.pre = true ∧ read l.reach = true ∧ read l.result = observed ∧
    read l.post = observed ∧ atInputs σ (execute source) = observed

theorem agrees_on {source d q l}
    (parsed : sourceDecl source = some d) (aligned : Alignment d q l)
    (valid : d.contract) (σ : Assignment) : Agrees source d q l σ := by
  obtain ⟨pre, reach, body, post⟩ := aligned.inputs
    (σ (position .first)) (σ (position .second)) (σ (position .third))
  unfold Agrees
  dsimp only
  rw [program_exact]
  refine ⟨pre, reach, body, ?_, ?_⟩
  · unfold atInputs
    rw [valid]
    exact post
  · simp [atInputs, execute, parsed]

-- No declaration, graph, witnesses, or label map supplied by the user.
-- Every formal parameter independently changes both the returned bit
-- and the requested postcondition, with both paths reachable.
theorem checked_independence {source manifest receipt : ByteArray}
    (ok : checkProduction source manifest receipt = true) :
    ∃ d r l, sourceDecl source = some d ∧ requests manifest = some r ∧
      Kernel.Stream.check r.stream receipt = true ∧ l.shape r.graph ∧
      ∀ s : Slot, ∃ σ τ,
        pair? (program d) (position s) = some (σ, τ) ∧
        Independent (program d) (position s) σ τ ∧
        Agrees source d r.graph l σ ∧ Agrees source d r.graph l τ ∧
        evaluate r.graph (extension σ) l.result ≠ evaluate r.graph (extension τ) l.result ∧
        evaluate r.graph (extension σ) l.post ≠ evaluate r.graph (extension τ) l.post := by
  obtain ⟨rule, checkedRule⟩ := checkProduction_sound ok
  obtain ⟨text, d, r, utf8, decoded, _, _, asked, stream, matched, valid⟩ :=
    checkBytes_sound (Bool.and_eq_true_iff.mp checkedRule).1
  have parsed : sourceDecl source = some d := by simp [sourceDecl, utf8, decoded]
  obtain ⟨l, aligned⟩ := corresponds_total matched
  refine ⟨d, r, l, parsed, asked, stream, aligned.shape, ?_⟩
  intro s
  obtain ⟨⟨σ, τ⟩, hit⟩ := Option.isSome_iff_exists.mp (pairs_found checkedRule parsed s)
  have independent := pair_sound hit
  have first := agrees_on parsed aligned valid σ
  have second := agrees_on parsed aligned valid τ
  refine ⟨σ, τ, hit, independent, first, second, ?_, ?_⟩
  · rw [first.2.2.1, second.2.2.1]
    exact independent.2.2.2.2
  · rw [first.2.2.2.1, second.2.2.2.1]
    exact independent.2.2.2.2

end Production

namespace Regression

-- With precondition p, compute p && q, shadowing the old p. The
-- postcondition requires q on success. Its negated DAG has ten clauses.
-- RUP adds clause 11 (empty) using hints 10, 8, 4, 5, 2.
private def conjunction : Program := ⟨.var 0, .andThen (.var 0) (.var 1), 0⟩
private def success : Clause := ⟨.var 0, .var 1⟩
private def failure : Clause := ⟨.invert (.var 0), .invert (.var 1)⟩

private def manifest : ByteArray :=
  (r#"{"schema":"vesper-kernel-obligations/1","obligations":[{"kind":"goal","# ++
   r#""key":"0000000000000000000000000000000000000000000000000000000000000000","# ++
   r#""tags":[0,0,2,4,4],"a":[0,0,0,2,0],"b":[0,0,1,1,3],"root":4,"declared":[],"# ++
   r#""literals":[7,2,7,4,6,3,5,8,6,8,5,9,7,4,10,2,10,9,11,3,8,11],"# ++
   r#""offsets":[0,2,4,7,9,11,14,16,18,21,22]}]}"#).toUTF8

private def payload : ByteArray := ⟨#[97,22,0,20,16,8,10,4,0]⟩
private def receipt : ByteArray :=
  ⟨Array.replicate Kernel.Frame.digestBytes 0 ++ #[2,9,0,0,0,0,0,0,0] ++ payload.data⟩

-- These exercise the actual JSON decoder, frame reader and RUP verifier.
#guard check conjunction [success] manifest receipt
#guard !check conjunction [success.flip] manifest receipt
#guard !check conjunction [success, failure] manifest receipt
#guard !check conjunction [success] manifest (receipt.push 0)
#guard !check conjunction [success] manifest receipt (fun _ => 0)

example : live conjunction [success, failure] = true := by decide +kernel
example : (pair? conjunction 1).isSome = true := by decide +kernel
-- The precondition rules out changing p independently.
example : (pair? conjunction 0).isSome = false := by decide +kernel

private def never : Program := ⟨.var 0, .andThen (.var 0) (.invert (.var 0)), 0⟩

-- A satisfiable entry and a valid implication (even with the opposite
-- consequent) do not make this contract live.
example : (witness never.pre).isSome = true ∧ live never [failure] = true ∧
    live never [success, failure] = false := by decide +kernel

theorem dead_both (σ : Assignment) :
    (never.obligation success).run σ = true ∧ (never.obligation success.flip).run σ = true := by
  rw [obligation_exact, obligation_exact]
  cases h : σ 0 <;>
    simp [Active, Program.output, never, success, Clause.flip, Code.run, update, h]

private def graph : Goal := ⟨#[.atom, .atom, .conj 0 1, .implies 2 1, .implies 0 3], 4, []⟩
private def literals : Array UInt64 := #[7,2,7,4,6,3,5,8,6,8,5,9,7,4,10,2,10,9,11,3,8,11]
private def offsets : Array UInt64 := #[0,2,4,7,9,11,14,16,18,21,22]

-- The fixture has one final addition, without deletions or sparse
-- identifiers. Its one-based hints already refer to dense slots.
private def replayFixture (bytes : ByteArray) : Bool :=
  match KernelReceipt.decodeActions bytes with
  | none => false
  | some actions => Kernel.RUP.replay (negated graph).toArray actions.toList

example : Kernel.LRAT.clauses literals offsets = negated graph := by decide +kernel
example : replayFixture ⟨#[97,22,0,20,16,8,10,0]⟩ = false := by decide +kernel

-- The JSON checks above exercise the full checker. This proof reduces
-- the decoded RUP step and the source-to-DAG match in the kernel.
theorem accepted :
    (∀ σ, Active conjunction success σ → success.post.run (conjunction.output σ) = true) ∧
    (∃ σ, Active conjunction success σ ∧ success.post.run (conjunction.output σ) = true) := by
  have replay : replayFixture payload = true := by decide +kernel
  have proof : Kernel.GoalInput.Valid graph := by
    apply exact_goal graph (by decide +kernel)
    intro a
    apply Bool.eq_false_iff.mpr
    intro sat
    unfold replayFixture at replay
    split at replay <;> try contradiction
    apply Kernel.RUP.replay_sound replay a
    intro c hc
    have h : c ∈ negated graph := by simpa using hc
    simpa [Kernel.RUP.holds] using List.all_eq_true.mp sat c h
  have matchGoal : validates id (conjunction.obligation success) graph = true := by decide +kernel
  have good (σ : Assignment) := (obligation_exact conjunction success σ).mp
    (validates_sound matchGoal proof σ)
  have liveClause : live conjunction [success] = true := by decide +kernel
  obtain ⟨σ, hit⟩ := ((live_exact _ _).mp liveClause).2 success (by simp)
  exact ⟨good, σ, hit, good σ hit⟩

end Regression

/-- info: 'Vesper.ComaTranslation.Activation.checked' depends on axioms: [propext, Classical.choice, Quot.sound] -/
#guard_msgs in
#print axioms checked

/-- info: 'Vesper.ComaTranslation.Activation.rejects_flip' depends on axioms: [propext, Classical.choice, Quot.sound] -/
#guard_msgs in
#print axioms rejects_flip

/-- info: 'Vesper.ComaTranslation.Activation.live_exact' depends on axioms: [propext, Quot.sound] -/
#guard_msgs in
#print axioms live_exact

/-- info: 'Vesper.ComaTranslation.Activation.pair_exact' depends on axioms: [propext, Quot.sound] -/
#guard_msgs in
#print axioms pair_exact

/-- info: 'Vesper.ComaTranslation.Activation.Production.checked_independence' depends on axioms: [propext,
 Classical.choice,
 Quot.sound] -/
#guard_msgs in
#print axioms Production.checked_independence

/-- info: 'Vesper.ComaTranslation.Activation.Regression.accepted' depends on axioms: [propext, Classical.choice, Quot.sound] -/
#guard_msgs in
#print axioms Regression.accepted

end Vesper.ComaTranslation.Activation
