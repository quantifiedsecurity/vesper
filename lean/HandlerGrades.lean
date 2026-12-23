import EffectPlaces

/-!
Additive grading for a finite, one-shot, stateful handler fragment. Operation
clauses may stop or resume once, with work before/after the continuation.
The operational evaluator is connected to the repository's HandlerCPS encoding.
The bound counts continuation work once; clause overhead excludes that work.
This does not infer source budgets, prove machine costs, or grade linear state.
-/
namespace Vesper.HandlerGrades
open Vesper.EffectPlaces

structure Cost (α : Type) where
  value : α
  work : Nat

instance : Monad Cost where
  pure value := ⟨value, 0⟩
  bind first next :=
    let second := next first.value
    ⟨second.value, first.work + second.work⟩

def charge (work : Nat) (result : Cost α) : Cost α := ⟨result.value, work + result.work⟩

inductive Outcome where
  | value (result : Nat)
  | aborted
  deriving DecidableEq

abbrev Result := Cost (Outcome × Nat)

inductive Clause where
  | stop (result state work : Nat)
  | resume (argument state before after : Nat)

structure Handler where
  operation : Nat → Nat → Clause
  returnWork : Nat → Nat → Nat

inductive Program where
  | ret (value : Nat)
  | spend (work : Nat) (next : Program)
  | request (argument : Nat) (next : Nat → Program)
  | abort

def finish (handler : Handler) (value state : Nat) : Result :=
  ⟨(.value value, state), handler.returnWork value state⟩

-- An outer abort bypasses code after the resumption, including its cost.
def resumed (before after : Nat) (result : Result) : Result :=
  charge before (match result.value.1 with
    | .aborted => result
    | .value _ => charge after result)

def run (handler : Handler) : Program → Nat → Result
  | .ret value, state => finish handler value state
  | .spend work next, state => charge work (run handler next state)
  | .request argument next, state =>
      match handler.operation argument state with
      | .stop value state work => (⟨(.value value, state), work⟩ : Result)
      | .resume value state before after => resumed before after (run handler (next value) state)
  | .abort, state => ⟨(.aborted, state), 0⟩

def emit (work : Nat) : HandlerCPS Nat (Outcome × Nat) Cost Unit :=
  fun continuation state => charge work (continuation () state)

def operation (handler : Handler) (argument : Nat) : HandlerCPS Nat (Outcome × Nat) Cost Nat :=
  fun continuation state => match handler.operation argument state with
    | .stop value state work => (⟨(.value value, state), work⟩ : Result)
    | .resume value state before after => resumed before after (continuation value state)

def extract (handler : Handler) : Program → HandlerCPS Nat (Outcome × Nat) Cost Nat
  | .ret value => pure value
  | .spend work next => emit work >>= fun _ => extract handler next
  | .request argument next => operation handler argument >>= fun value => extract handler (next value)
  | .abort => fun _ state => ⟨(.aborted, state), 0⟩

theorem evaluator_matches_cps (handler : Handler) (program : Program) :
    ∀ state, run handler program state = extract handler program (finish handler) state := by
  induction program with
  | ret value => intro state; rfl
  | abort => intro state; rfl
  | spend work next ih =>
      intro state
      change charge work (run handler next state) = charge work (extract handler next (finish handler) state)
      rw [ih]
  | request argument next ih =>
      intro state
      cases action : handler.operation argument state with
      | stop value state' work => simp [run, extract, Bind.bind, operation, action]
      | resume value state' before after =>
          simp [run, extract, Bind.bind, operation, action, ih]


-- The base budget accounts for explicit body work. Every possible operation
-- result has the same upper bound; recursion needs a separate bounded derivation.
inductive Budget : Program → Nat → Nat → Prop where
  | ret (value) : Budget (.ret value) 0 0
  | abort : Budget .abort 0 0
  | spend : Budget next baseWork operations → Budget (.spend work next) (work + baseWork) operations
  | request : (∀ value, Budget (next value) baseWork operations) →
      Budget (.request argument next) baseWork (operations + 1)

def HandlerBound (handler : Handler) (clauseWork returnWork : Nat) : Prop :=
  (∀ argument state, match handler.operation argument state with
    | .stop _ _ work => work ≤ clauseWork
    | .resume _ _ before after => before + after ≤ clauseWork) ∧
  (∀ value state, handler.returnWork value state ≤ returnWork)

theorem resumed_work_bound (before after : Nat) (result : Result) :
    (resumed before after result).work ≤ before + result.work + after := by
  cases outcome : result.value.1 <;> simp [resumed, outcome, charge] <;> omega

theorem handler_budget_sound (budget : Budget program baseWork operations)
    (bound : HandlerBound handler clauseWork returnWork) :
    ∀ state, (run handler program state).work ≤ baseWork + operations * clauseWork + returnWork := by
  induction budget with
  | ret value => intro state; simpa [run, finish] using bound.2 value state
  | abort => intro state; simp [run]
  | spend budget ih =>
      intro state
      have next := ih state
      simp only [run, charge]
      omega
  | @request next baseWork operations argument budget ih =>
      intro state
      have clause := bound.1 argument state
      cases action : handler.operation argument state with
      | stop value state' work =>
          simp only [action] at clause
          simp only [run, action, Nat.add_mul, Nat.one_mul]
          omega
      | resume value state' before after =>
          simp only [action] at clause
          have continuation := ih value state'
          have resumedBound := resumed_work_bound before after (run handler (next value) state')
          simp only [run, action, Nat.add_mul, Nat.one_mul]
          omega

theorem extracted_handler_budget (budget : Budget program baseWork operations)
    (bound : HandlerBound handler clauseWork returnWork) (state : Nat) :
    (extract handler program (finish handler) state).work ≤ baseWork + operations * clauseWork + returnWork := by
  rw [← evaluator_matches_cps]
  exact handler_budget_sound budget bound state

def allocatingHandler : Handler :=
  ⟨fun argument state => .resume argument (state + 1) 64 16, fun _ _ => 5⟩

def twoRequests : Program := .request 0 (fun _ => .request 1 Program.ret)

theorem two_requests_budget : Budget twoRequests 0 2 :=
  .request (fun _ => .request (fun value => .ret value))

theorem allocating_handler_bound : HandlerBound allocatingHandler 80 5 := by
  constructor <;> intros <;> simp [allocatingHandler]

theorem deep_handler_has_positive_clause_budget :
    (run allocatingHandler twoRequests 0).work = 165 ∧
      (run allocatingHandler twoRequests 0).value = (.value 1, 2) := by decide

theorem outer_abort_skips_post_resumption_work :
    (run allocatingHandler (.request 0 (fun _ => .abort)) 0).work = 64 := by decide

theorem stopping_clause_skips_continuation :
    (run ⟨fun _ state => .stop 7 state 3, fun _ _ => 5⟩
      (.request 0 (fun _ => .spend 100 (.ret 9))) 0).work = 3 := by decide

-- A tail-resuming arena handler returns the old cursor. At exhaustion
-- its stop clause leaves the cursor unchanged and skips the continuation.
def arena (capacity : Nat) : Handler :=
  ⟨fun bytes cursor =>
    if cursor + bytes ≤ capacity then .resume cursor (cursor + bytes) bytes 0
    else .stop capacity cursor 0, fun _ _ => 0⟩

-- A grade must cover every possible returned offset. No alignment or
-- address conversion is implicit in the byte charge.
inductive FitsGrade : Program → Nat → Prop where
  | ret (v) : FitsGrade (.ret v) 0
  | abort : FitsGrade .abort 0
  | spend : FitsGrade next g → FitsGrade (.spend work next) g
  | request : (∀ offset, FitsGrade (next offset) g) →
      FitsGrade (.request bytes next) (bytes + g)

-- A direct cursor update without dispatch, a bounds test or a
-- post-resumption frame. Explicit work remains observable on abort.
def fused : Program → Nat → Result
  | .ret v, cursor => ⟨(.value v, cursor), 0⟩
  | .abort, cursor => ⟨(.aborted, cursor), 0⟩
  | .spend work next, cursor => charge work (fused next cursor)
  | .request bytes next, cursor => charge bytes (fused (next cursor) (cursor + bytes))

theorem fuse_arena (grade : FitsGrade program g) (room : cursor + g ≤ capacity) :
    extract (arena capacity) program (finish (arena capacity)) cursor = fused program cursor := by
  rw [← evaluator_matches_cps]
  induction grade generalizing cursor with
  | ret => rfl
  | abort => rfl
  | spend _ ih => rw [run, fused, ih room]
  | @request next g bytes _ ih =>
    have fits : cursor + bytes ≤ capacity := by omega
    have rest : cursor + bytes + g ≤ capacity := by omega
    have action : (arena capacity).operation bytes cursor =
        .resume cursor (cursor + bytes) bytes 0 := by simp [arena, fits]
    simp only [run, action, fused, ih cursor rest]
    cases h : fused (next cursor) (cursor + bytes) with
    | mk pair work =>
      rcases pair with ⟨outcome, state⟩
      cases outcome <;> simp [resumed, charge]

theorem unguarded_fusion_changes_result :
    run (arena 0) (.request 1 (fun _ => .abort)) 0 ≠
      fused (.request 1 (fun _ => .abort)) 0 := by
  intro eq
  have impossible := congrArg (fun r : Result => r.value.1) eq
  contradiction

-- Linear handler state paired with additive resource grading: every step threads
-- the unique linear capability mass without drop or duplication.
structure LinearState where
  tokens : Nat
  cursor : Nat
  deriving DecidableEq

inductive LinearClause where
  | stop (result : Nat) (nextState : LinearState) (work : Nat)
  | resume (argument : Nat) (nextState : LinearState) (before after : Nat)

structure LinearHandler where
  operation : Nat → LinearState → LinearClause
  returnWork : Nat → LinearState → Nat

def Conserving (handler : LinearHandler) : Prop :=
  ∀ argument state, match handler.operation argument state with
    | .stop _ nextState _ => nextState.tokens = state.tokens
    | .resume _ nextState _ _ => nextState.tokens = state.tokens

def finishLinear (handler : LinearHandler) (value : Nat) (state : LinearState) :
    Cost (Outcome × LinearState) :=
  ⟨(.value value, state), handler.returnWork value state⟩

def resumedLinear (before after : Nat) (result : Cost (Outcome × LinearState)) :
    Cost (Outcome × LinearState) :=
  charge before (match result.value.1 with
    | .aborted => result
    | .value _ => charge after result)

def runLinear (handler : LinearHandler) : Program → LinearState → Cost (Outcome × LinearState)
  | .ret value, state => finishLinear handler value state
  | .spend work next, state => charge work (runLinear handler next state)
  | .request argument next, state =>
      match handler.operation argument state with
      | .stop value nextState work => ⟨(.value value, nextState), work⟩
      | .resume value nextState before after =>
          resumedLinear before after (runLinear handler (next value) nextState)
  | .abort, state => ⟨(.aborted, state), 0⟩

def LinearHandlerBound (handler : LinearHandler) (clauseWork returnWork : Nat) : Prop :=
  (∀ argument state, match handler.operation argument state with
    | .stop _ _ work => work ≤ clauseWork
    | .resume _ _ before after => before + after ≤ clauseWork) ∧
  (∀ value state, handler.returnWork value state ≤ returnWork)

theorem linear_handler_conserves_tokens (handler : LinearHandler) (conserves : Conserving handler)
    (program : Program) :
    ∀ state, (runLinear handler program state).value.2.tokens = state.tokens := by
  induction program with
  | ret value => intro state; rfl
  | abort => intro state; rfl
  | spend work next ih =>
      intro state
      simpa [runLinear, charge] using ih state
  | request argument next ih =>
      intro state
      have hstep := conserves argument state
      cases action : handler.operation argument state with
      | stop value nextState work =>
          simp only [action] at hstep
          simpa [runLinear, action] using hstep
      | resume value nextState before after =>
          simp only [action] at hstep
          have hcont := ih value nextState
          cases houtcome : (runLinear handler (next value) nextState).value.1 <;>
            simp [runLinear, action, resumedLinear, houtcome, charge, hcont, hstep]

theorem resumed_linear_work_bound (before after : Nat)
    (result : Cost (Outcome × LinearState)) :
    (resumedLinear before after result).work ≤ before + result.work + after := by
  cases outcome : result.value.1 <;> simp [resumedLinear, outcome, charge] <;> omega

theorem linear_handler_budget_sound (budget : Budget program baseWork operations)
    (bound : LinearHandlerBound handler clauseWork returnWork) :
    ∀ state, (runLinear handler program state).work ≤
      baseWork + operations * clauseWork + returnWork := by
  induction budget with
  | ret value => intro state; simpa [runLinear, finishLinear] using bound.2 value state
  | abort => intro state; simp [runLinear]
  | spend budget ih =>
      intro state
      have next := ih state
      simp only [runLinear, charge]
      omega
  | @request next baseWork operations argument budget ih =>
      intro state
      have clause := bound.1 argument state
      cases action : handler.operation argument state with
      | stop value nextState work =>
          simp only [action] at clause
          simp only [runLinear, action, Nat.add_mul, Nat.one_mul]
          omega
      | resume value nextState before after =>
          simp only [action] at clause
          have continuation := ih value nextState
          have resumedBound :=
            resumed_linear_work_bound before after (runLinear handler (next value) nextState)
          simp only [runLinear, action, Nat.add_mul, Nat.one_mul]
          omega

end Vesper.HandlerGrades

#print axioms Vesper.HandlerGrades.fuse_arena
#print axioms Vesper.HandlerGrades.unguarded_fusion_changes_result

#print axioms Vesper.HandlerGrades.evaluator_matches_cps
#print axioms Vesper.HandlerGrades.resumed_work_bound
#print axioms Vesper.HandlerGrades.handler_budget_sound
#print axioms Vesper.HandlerGrades.extracted_handler_budget
#print axioms Vesper.HandlerGrades.two_requests_budget
#print axioms Vesper.HandlerGrades.allocating_handler_bound
#print axioms Vesper.HandlerGrades.deep_handler_has_positive_clause_budget
#print axioms Vesper.HandlerGrades.outer_abort_skips_post_resumption_work
#print axioms Vesper.HandlerGrades.stopping_clause_skips_continuation

/-!
Generalised additive grading with arbitrary handler/body captures,
general/multiword/linear handler state, and scheduler cancellation.
-/
namespace Vesper.HandlerGrades.General
open Vesper.EffectPlaces
open Vesper.HandlerGrades

inductive GenOutcome (Val : Type) where
  | value (result : Val)
  | aborted
  | cancelled (reason : Nat)
  deriving DecidableEq

abbrev GenResult (Val State : Type) := Cost (GenOutcome Val × State)

inductive GenClause (State Val Res : Type) where
  | stop (result : Val) (state : State) (work : Nat)
  | resume (argument : Res) (state : State) (before after cancelWork : Nat)
      (onCancel : State → State)
  | cancel (reason : Nat) (state : State) (work : Nat)

structure GenHandler (HEnv State Val Arg Res : Type) where
  operation : HEnv → Arg → State → GenClause State Val Res
  returnWork : HEnv → Val → State → Nat
  returnState : HEnv → Val → State → State

inductive GenProgram (Env Val Arg Res : Type) where
  | ret (value : Env → Val)
  | spend (work : Nat) (next : GenProgram Env Val Arg Res)
  | withCapture (transform : Env → Env) (next : GenProgram Env Val Arg Res)
  | request (argument : Env → Arg) (next : Res → GenProgram Env Val Arg Res)
  | abort
  | cancel (reason : Nat)

def genFinish (handler : GenHandler HEnv State Val Arg Res) (hEnv : HEnv)
    (value : Val) (state : State) : GenResult Val State :=
  ⟨(.value value, handler.returnState hEnv value state),
    handler.returnWork hEnv value state⟩

def genResumed (before after cancelWork : Nat) (onCancel : State → State)
    (result : GenResult Val State) : GenResult Val State :=
  match result.value.1 with
  | .value v => ⟨(.value v, result.value.2), before + (after + result.work)⟩
  | .aborted => ⟨(.aborted, result.value.2), before + result.work⟩
  | .cancelled reason =>
      ⟨(.cancelled reason, onCancel result.value.2), before + (cancelWork + result.work)⟩

def genRun (handler : GenHandler HEnv State Val Arg Res) (hEnv : HEnv) :
    Env → GenProgram Env Val Arg Res → State → GenResult Val State
  | env, .ret value, state => genFinish handler hEnv (value env) state
  | env, .spend work next, state => charge work (genRun handler hEnv env next state)
  | env, .withCapture transform next, state => genRun handler hEnv (transform env) next state
  | env, .request argument next, state =>
      match handler.operation hEnv (argument env) state with
      | .stop value state' work => ⟨(.value value, state'), work⟩
      | .resume arg state' before after cancelWork onCancel =>
          genResumed before after cancelWork onCancel (genRun handler hEnv env (next arg) state')
      | .cancel reason state' work => ⟨(.cancelled reason, state'), work⟩
  | _, .abort, state => ⟨(.aborted, state), 0⟩
  | _, .cancel reason, state => ⟨(.cancelled reason, state), 0⟩

def genEmit (work : Nat) : HandlerCPS State (GenOutcome Val × State) Cost Unit :=
  fun continuation state => charge work (continuation () state)

def genOperation (handler : GenHandler HEnv State Val Arg Res) (hEnv : HEnv) (argument : Arg) :
    HandlerCPS State (GenOutcome Val × State) Cost Res :=
  fun continuation state =>
    match handler.operation hEnv argument state with
    | .stop value state' work => ⟨(.value value, state'), work⟩
    | .resume arg state' before after cancelWork onCancel =>
        genResumed before after cancelWork onCancel (continuation arg state')
    | .cancel reason state' work => ⟨(.cancelled reason, state'), work⟩

def genExtract (handler : GenHandler HEnv State Val Arg Res) (hEnv : HEnv) :
    Env → GenProgram Env Val Arg Res → HandlerCPS State (GenOutcome Val × State) Cost Val
  | env, .ret value => pure (value env)
  | env, .spend work next => genEmit work >>= fun _ => genExtract handler hEnv env next
  | env, .withCapture transform next => genExtract handler hEnv (transform env) next
  | env, .request argument next =>
      genOperation handler hEnv (argument env) >>= fun res => genExtract handler hEnv env (next res)
  | _, .abort => fun _ state => ⟨(.aborted, state), 0⟩
  | _, .cancel reason => fun _ state => ⟨(.cancelled reason, state), 0⟩

theorem gen_evaluator_matches_cps (handler : GenHandler HEnv State Val Arg Res)
    (hEnv : HEnv) (program : GenProgram Env Val Arg Res) :
    ∀ env state,
      genRun handler hEnv env program state =
        genExtract handler hEnv env program (genFinish handler hEnv) state := by
  induction program with
  | ret value => intro env state; rfl
  | abort => intro env state; rfl
  | cancel reason => intro env state; rfl
  | spend work next ih =>
      intro env state
      change charge work (genRun handler hEnv env next state) =
        charge work (genExtract handler hEnv env next (genFinish handler hEnv) state)
      rw [ih]
  | withCapture transform next ih =>
      intro env state
      exact ih (transform env) state
  | request argument next ih =>
      intro env state
      cases action : handler.operation hEnv (argument env) state with
      | stop value state' work =>
          simp [genRun, genExtract, Bind.bind, genOperation, action]
      | resume arg state' before after cancelWork onCancel =>
          simp [genRun, genExtract, Bind.bind, genOperation, action, ih]
      | cancel reason state' work =>
          simp [genRun, genExtract, Bind.bind, genOperation, action]

inductive GenBudget : GenProgram Env Val Arg Res → Nat → Nat → Prop where
  | ret (value) : GenBudget (.ret value) 0 0
  | abort : GenBudget .abort 0 0
  | cancel (reason) : GenBudget (.cancel reason) 0 0
  | spend : GenBudget next baseWork operations →
      GenBudget (.spend work next) (work + baseWork) operations
  | withCapture : GenBudget next baseWork operations →
      GenBudget (.withCapture transform next) baseWork operations
  | request : (∀ res, GenBudget (next res) baseWork operations) →
      GenBudget (.request argument next) baseWork (operations + 1)

def GenHandlerBound (handler : GenHandler HEnv State Val Arg Res)
    (hEnv : HEnv) (clauseWork returnWork : Nat) : Prop :=
  (∀ argument state, match handler.operation hEnv argument state with
    | .stop _ _ work => work ≤ clauseWork
    | .resume _ _ before after cancelWork _ =>
        before + max after cancelWork ≤ clauseWork
    | .cancel _ _ work => work ≤ clauseWork) ∧
  (∀ value state, handler.returnWork hEnv value state ≤ returnWork)

theorem gen_resumed_work_bound (before after cancelWork : Nat)
    (onCancel : State → State) (result : GenResult Val State) :
    (genResumed before after cancelWork onCancel result).work ≤
      before + result.work + max after cancelWork := by
  cases outcome : result.value.1 <;> simp [genResumed, outcome] <;> omega

theorem gen_handler_budget_sound
    (budget : GenBudget program baseWork operations)
    (bound : GenHandlerBound handler hEnv clauseWork returnWork) :
    ∀ env state,
      (genRun handler hEnv env program state).work ≤
        baseWork + operations * clauseWork + returnWork := by
  induction budget with
  | ret value =>
      intro env state
      simpa [genRun, genFinish] using bound.2 (value env) state
  | abort =>
      intro env state
      simp [genRun]
  | cancel reason =>
      intro env state
      simp [genRun]
  | spend _ ih =>
      intro env state
      have next := ih env state
      simp only [genRun, charge]
      omega
  | withCapture _ ih =>
      intro env state
      exact ih _ state
  | @request next baseWork operations argument _ ih =>
      intro env state
      have clause := bound.1 (argument env) state
      cases action : handler.operation hEnv (argument env) state with
      | stop value state' work =>
          simp only [action] at clause
          simp only [genRun, action, Nat.add_mul, Nat.one_mul]
          omega
      | resume arg state' before after cancelWork onCancel =>
          simp only [action] at clause
          have continuation := ih arg env state'
          have resumedBound :=
            gen_resumed_work_bound before after cancelWork onCancel
              (genRun handler hEnv env (next arg) state')
          simp only [genRun, action, Nat.add_mul, Nat.one_mul]
          omega
      | cancel reason state' work =>
          simp only [action] at clause
          simp only [genRun, action, Nat.add_mul, Nat.one_mul]
          omega

theorem gen_extracted_handler_budget
    {HEnv Env State Val Arg Res : Type}
    {handler : GenHandler HEnv State Val Arg Res} {hEnv : HEnv}
    {program : GenProgram Env Val Arg Res} {baseWork operations clauseWork returnWork : Nat}
    (budget : GenBudget program baseWork operations)
    (bound : GenHandlerBound handler hEnv clauseWork returnWork)
    (env : Env) (state : State) :
    (genExtract handler hEnv env program (genFinish handler hEnv) state).work ≤
      baseWork + operations * clauseWork + returnWork := by
  rw [← gen_evaluator_matches_cps]
  exact gen_handler_budget_sound budget bound env state

theorem gen_cancellation_skips_post_resumption
    (handler : GenHandler HEnv State Val Arg Res) (hEnv : HEnv) (env : Env)
    (argument : Env → Arg) (next : Res → GenProgram Env Val Arg Res) (state : State)
    (arg : Res) (state' innerState : State) (before after cancelWork reason : Nat)
    (onCancel : State → State)
    (hOp : handler.operation hEnv (argument env) state =
      .resume arg state' before after cancelWork onCancel)
    (hInner : (genRun handler hEnv env (next arg) state').value =
      (.cancelled reason, innerState)) :
    genRun handler hEnv env (.request argument next) state =
      ⟨(.cancelled reason, onCancel innerState),
        before + (cancelWork + (genRun handler hEnv env (next arg) state').work)⟩ := by
  simp only [genRun, hOp, genResumed, hInner]

def LinearHandlerInvariant (handler : GenHandler HEnv State Val Arg Res)
    (hEnv : HEnv) (inv : State → Prop) : Prop :=
  (∀ value state, inv state → inv (handler.returnState hEnv value state)) ∧
  (∀ argument state, inv state →
    match handler.operation hEnv argument state with
    | .stop _ state' _ => inv state'
    | .resume _ state' _ _ _ onCancel =>
        inv state' ∧ ∀ s, inv s → inv (onCancel s)
    | .cancel _ state' _ => inv state')

theorem gen_linear_state_preserved
    (handler : GenHandler HEnv State Val Arg Res) (hEnv : HEnv)
    (inv : State → Prop) (hInv : LinearHandlerInvariant handler hEnv inv)
    (program : GenProgram Env Val Arg Res) :
    ∀ env state, inv state → inv (genRun handler hEnv env program state).value.2 := by
  induction program with
  | ret value =>
      intro env state hs
      exact hInv.1 (value env) state hs
  | abort =>
      intro env state hs
      exact hs
  | cancel reason =>
      intro env state hs
      exact hs
  | spend work next ih =>
      intro env state hs
      exact ih env state hs
  | withCapture transform next ih =>
      intro env state hs
      exact ih (transform env) state hs
  | request argument next ih =>
      intro env state hs
      have hStep := hInv.2 (argument env) state hs
      cases action : handler.operation hEnv (argument env) state with
      | stop value state' work =>
          simp only [action] at hStep
          simp only [genRun, action]
          exact hStep
      | resume arg state' before after cancelWork onCancel =>
          simp only [action] at hStep
          have hCont := ih arg env state' hStep.1
          simp only [genRun, action]
          cases hOut : (genRun handler hEnv env (next arg) state').value.1 with
          | value v =>
              simp only [genResumed, hOut]
              exact hCont
          | aborted =>
              simp only [genResumed, hOut]
              exact hCont
          | cancelled reason =>
              simp only [genResumed, hOut]
              exact hStep.2 _ hCont
      | cancel reason state' work =>
          simp only [action] at hStep
          simp only [genRun, action]
          exact hStep

def multiwordHandler (update : HEnv → Arg → List UInt64 → List UInt64)
    (before after cancelWork returnWork : Nat) :
    GenHandler HEnv (List UInt64) Val Arg UInt64 where
  operation hEnv arg words :=
    let nextWords := update hEnv arg words
    .resume (nextWords.headD 0) nextWords before after cancelWork id
  returnWork _ _ _ := returnWork
  returnState _ _ words := words

theorem multiword_state_threaded
    {HEnv Env Val Arg : Type}
    (update : HEnv → Arg → List UInt64 → List UInt64)
    (hLen : ∀ hEnv arg words, (update hEnv arg words).length = words.length)
    (before after cancelWork returnWork : Nat)
    (hEnv : HEnv) (program : GenProgram Env Val Arg UInt64)
    (env : Env) (words : List UInt64) :
    (genRun (multiwordHandler (Val := Val) update before after cancelWork returnWork)
      hEnv env program words).value.2.length = words.length := by
  have hInv : LinearHandlerInvariant
      (multiwordHandler (Val := Val) update before after cancelWork returnWork) hEnv
      (fun w => w.length = words.length) := by
    refine ⟨fun _ _ hw => hw, fun arg w hw => ?_⟩
    simp only [multiwordHandler]
    exact ⟨(hLen hEnv arg w).trans hw, fun _ hs => hs⟩
  exact gen_linear_state_preserved
    (multiwordHandler (Val := Val) update before after cancelWork returnWork)
    hEnv (fun w => w.length = words.length) hInv program env words rfl

def embedOutcome : Outcome → GenOutcome Nat
  | .value v => .value v
  | .aborted => .aborted

def embedResult (r : Result) : GenResult Nat Nat :=
  ⟨(embedOutcome r.value.1, r.value.2), r.work⟩

def embedHandler (handler : Handler) : GenHandler Unit Nat Nat Nat Nat where
  operation _ arg state :=
    match handler.operation arg state with
    | .stop v s w => .stop v s w
    | .resume a s before after => .resume a s before after 0 id
  returnWork _ v s := handler.returnWork v s
  returnState _ _ s := s

def embedProgram : Program → GenProgram Unit Nat Nat Nat
  | .ret v => .ret (fun _ => v)
  | .spend w next => .spend w (embedProgram next)
  | .request arg next => .request (fun _ => arg) (fun r => embedProgram (next r))
  | .abort => .abort

theorem original_embeds_in_general (handler : Handler) (program : Program) :
    ∀ state,
      embedResult (run handler program state) =
        genRun (embedHandler handler) () () (embedProgram program) state := by
  induction program with
  | ret value =>
      intro state
      rfl
  | abort =>
      intro state
      rfl
  | spend work next ih =>
      intro state
      simp only [run, embedProgram, genRun, embedResult, charge]
      have h := ih state
      simp only [embedResult] at h
      cases hRun : run handler next state with
      | mk val w =>
          simp only [hRun] at h
          rw [← h]
  | request argument next ih =>
      intro state
      simp only [run, embedProgram, genRun]
      cases action : handler.operation argument state with
      | stop value state' work =>
          simp [embedHandler, action, embedResult, embedOutcome]
      | resume arg state' before after =>
          have hOp : (embedHandler handler).operation () argument state =
              .resume arg state' before after 0 id := by
            simp [embedHandler, action]
          rw [hOp]
          dsimp only []
          have h := ih arg state'
          cases hRun : run handler (next arg) state' with
          | mk pair w =>
              rcases pair with ⟨outcome, st⟩
              simp only [hRun, embedResult] at h
              rw [← h]
              cases outcome <;> rfl

/-- CPS execution preserves any linear/mutable handler state invariant across
arbitrary captures, resumptions, aborts, and scheduler cancellation. -/
theorem gen_cps_preserves_state_invariant
    (handler : GenHandler HEnv State Val Arg Res) (hEnv : HEnv)
    (inv : State → Prop) (hInv : LinearHandlerInvariant handler hEnv inv)
    (program : GenProgram Env Val Arg Res) (env : Env) (state : State) (hs : inv state) :
    inv (genExtract handler hEnv env program (genFinish handler hEnv) state).value.2 := by
  rw [← gen_evaluator_matches_cps]
  exact gen_linear_state_preserved handler hEnv inv hInv program env state hs

/-- When a program terminates via scheduler cancellation inside a resumed handler,
the CPS translation produces the exact same cancelled outcome, post-cancellation
state, and charged work as the direct evaluator. -/
theorem gen_cancel_frame_matches_cps
    (handler : GenHandler HEnv State Val Arg Res) (hEnv : HEnv) (env : Env)
    (argument : Env → Arg) (next : Res → GenProgram Env Val Arg Res) (state : State)
    (arg : Res) (state' innerState : State) (before after cancelWork reason : Nat)
    (onCancel : State → State)
    (hOp : handler.operation hEnv (argument env) state =
      .resume arg state' before after cancelWork onCancel)
    (hInner : (genRun handler hEnv env (next arg) state').value =
      (.cancelled reason, innerState)) :
    genExtract handler hEnv env (.request argument next) (genFinish handler hEnv) state =
      ⟨(.cancelled reason, onCancel innerState),
        before + (cancelWork + (genRun handler hEnv env (next arg) state').work)⟩ := by
  rw [← gen_evaluator_matches_cps]
  exact gen_cancellation_skips_post_resumption handler hEnv env argument next state
    arg state' innerState before after cancelWork reason onCancel hOp hInner

end Vesper.HandlerGrades.General

#print axioms Vesper.HandlerGrades.General.gen_evaluator_matches_cps
#print axioms Vesper.HandlerGrades.General.gen_resumed_work_bound
#print axioms Vesper.HandlerGrades.General.gen_handler_budget_sound
#print axioms Vesper.HandlerGrades.General.gen_extracted_handler_budget
#print axioms Vesper.HandlerGrades.General.gen_cancellation_skips_post_resumption
#print axioms Vesper.HandlerGrades.General.gen_linear_state_preserved
#print axioms Vesper.HandlerGrades.General.multiword_state_threaded
#print axioms Vesper.HandlerGrades.General.original_embeds_in_general

#print axioms Vesper.HandlerGrades.linear_handler_conserves_tokens
#print axioms Vesper.HandlerGrades.resumed_linear_work_bound
#print axioms Vesper.HandlerGrades.linear_handler_budget_sound
#print axioms Vesper.HandlerGrades.General.gen_cps_preserves_state_invariant
#print axioms Vesper.HandlerGrades.General.gen_cancel_frame_matches_cps
