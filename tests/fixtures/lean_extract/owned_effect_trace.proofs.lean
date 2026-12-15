namespace Vesper.OwnedEffectProof
open Generator.EffectTrace
open Generator.Source

set_option maxRecDepth 10000
set_option maxHeartbeats 4000000

-- Stage 2 keeps a generator's state as a continuation enum: `Step_2` holds the
-- owned ticket of an unstarted generator, `Step_0` is the frame that has
-- yielded, and `Done` the frame that has finished or whose poll is running.
-- Only the unstarted frame holds a value, so the other states carry none.
inductive State where
  | start (ticket : Ticket)
  | spent
  | idle

inductive Request where
  | measure (value : UInt64)
  | check (value : UInt64)

abbrev Frame := «_generator_frame_observed»

def encode : State → Frame
  | .start ticket => observed ticket
  | .spent => ⟨«_generator_continuation__generator_frame_observed».«_generator_continuation__generator_frame_observed_Step_0»⟩
  | .idle => ⟨«_generator_continuation__generator_frame_observed».«_generator_continuation__generator_frame_observed_Done»⟩

-- The frame an effect sees (and an aborting handler leaves behind): the poll
-- has taken the ticket and marked the frame done.
def idleFrame : Frame := encode .idle

private abbrev Action := Poll Request (fun _ => UInt64) Ticket State

private def evalExpr (env : List UInt64) (k : UInt64 → Action) : TicketExpr → Action
  | .variable i => match env[i]? with | some value => k value | none => .finished
  | .call op arg => evalExpr env (fun n => .perform
      (match op with | .measure => .measure n | .check => .check n) k) arg
  | .branch i literal yes no =>
    match env[i]? with
    | some value => if value == UInt64.ofNat literal then evalExpr env k yes else evalExpr env k no
    | none => .finished

private def evalBody (env : List UInt64) : TicketBody → Action
  | .transfer expr => evalExpr env (fun n => .yielded ⟨n⟩ .spent) expr
  | .bind value rest => evalExpr env (fun n => evalBody (n :: env) rest) value

-- Quotation supplies candidates. Both their relationship to the original
-- literal and acceptance of the quoted body are checked by the kernel.
open Lean in
private def sourceLiteral : Elab.Term.TermElabM String := do
  let .defnInfo info ← getConstInfo ``ownedInput | throwError "expected a source definition"
  let .lit (.strVal raw) := info.value | throwError "expected a source literal"
  return raw

open Lean in
private def quoteExpr : TicketExpr → Expr
  | .variable i => mkApp (mkConst ``TicketExpr.variable) (mkNatLit i)
  | .call op arg => mkApp2 (mkConst ``TicketExpr.call)
      (mkConst (match op with | .measure => ``TicketOp.measure | .check => ``TicketOp.check))
      (quoteExpr arg)
  | .branch i literal yes no => mkApp4 (mkConst ``TicketExpr.branch) (mkNatLit i)
      (mkNatLit literal) (quoteExpr yes) (quoteExpr no)

open Lean in
private def quoteBody : TicketBody → Expr
  | .bind value rest => mkApp2 (mkConst ``TicketBody.bind) (quoteExpr value) (quoteBody rest)
  | .transfer value => mkApp (mkConst ``TicketBody.transfer) (quoteExpr value)

open Lean in
elab "ownedChars%" : term => return toExpr (← sourceLiteral).toList

open Lean in
elab "ownedTokens%" : term => do
  return toExpr (← ofExcept (tokenize (← sourceLiteral)))

open Lean in
elab "ownedBody%" : term => do
  let body ← ofExcept (parseTicket (← sourceLiteral))
  return quoteBody body

private def sourceChars : List Char := ownedChars%
private def sourceTokens : List String := ownedTokens%
private def program : TicketBody := ownedBody%

private def exprInScope (size : Nat) : TicketExpr → Bool
  | .variable i => i < size
  | .call _ arg => exprInScope size arg
  | .branch i _ yes no => (i < size) && exprInScope size yes && exprInScope size no

private def bodyInScope : Nat → TicketBody → Bool
  | size, .bind value rest => exprInScope size value && bodyInScope (size + 1) rest
  | size, .transfer value => exprInScope size value

private theorem scope_checked : bodyInScope 1 program = true := by decide

theorem source_checked : parseTicket ownedInput = .ok program := by
  have raw : ownedInput = String.ofList sourceChars := rfl
  have lexed : tokenizeChars sourceChars = .ok sourceTokens := rfl
  rw [raw, parseTicket_ofList, parseTicketChars, lexed]
  rfl

def source : Ticket → Poll Request (fun _ => UInt64) Ticket State
  | ⟨value⟩ => evalBody [value] program

def respond [Monad m] [Effect_Measure m] [Effect_Check m] : Request → m UInt64
  | .measure n => Effect_Measure.read n
  | .check n => Effect_Check.validate n

def sourceStep [Monad m] [Effect_Measure m] [Effect_Check m]
    (sync : Frame → m Unit) : State → m (Option Ticket × State)
  | .start ticket => (source ticket).run (sync idleFrame) respond .idle id
  | .spent | .idle => pure (none, .idle)

-- The callback exposes the actual frame seen by an effect that aborts
-- or snapshots the running generator, including the second operation.
theorem compiled_step {m : Type → Type} [Monad m] [LawfulMonad m]
    [Effect_Measure m] [Effect_Check m] (sync : Frame → m Unit) (s : State) :
    «_generator_frame_observed::next» (encode s) sync = (do
      let (item, rest) ← sourceStep sync s
      pure (item, encode rest)) := by
  cases s <;> simp only [sourceStep, source]
  case start =>
    simp [«_generator_frame_observed::next», observed, encode, idleFrame, program, evalBody, evalExpr]
    first
    | (simp [Poll.run, respond]; done)
    | (split <;> first
        | (exfalso; simp_all +decide; done)
        | simp [Poll.run, respond]
        | split <;> simp [Poll.run, respond])
  all_goals
    simp [«_generator_frame_observed::next», encode]
    repeat' first | rfl | (exfalso; simp_all +decide; done) | split

theorem compiled_trace {m : Type → Type} [Monad m] [LawfulMonad m]
    [Effect_Measure m] [Effect_Check m] (sync : Frame → m Unit) (count : Nat) (ticket : Ticket) :
    polls (fun f => «_generator_frame_observed::next» f sync) count (observed ticket) = (do
      let (items, rest) ← polls (sourceStep sync) count (.start ticket)
      pure (items, encode rest)) :=
  polls_correspond encode (sourceStep sync) _ (compiled_step sync) count (.start ticket)

-- Account for the single owned ticket on every response path, including
-- effects whose dictionary resumes with different answers on different runs.
private def live : State → Nat
  | .start _ => 1
  | .spent | .idle => 0

private def accounted (before : Nat) : Action → Prop
  | .finished => before = 0
  | .yielded _ next => 1 + live next = before
  | .perform _ resume => ∀ reply, accounted before (resume reply)

private theorem expr_accounted (expr : TicketExpr) (env : List UInt64) (k : UInt64 → Action)
    (scope : exprInScope env.length expr) (h : ∀ n, accounted 1 (k n)) :
    accounted 1 (evalExpr env k expr) := by
  induction expr generalizing k with
  | «variable» i =>
    have bound : i < env.length := of_decide_eq_true scope
    simpa [evalExpr, List.getElem?_eq_getElem bound] using h env[i]
  | call op arg ih => exact ih _ scope (fun _ => h)
  | branch i literal yes no yesIH noIH =>
    simp only [exprInScope, Bool.and_eq_true, decide_eq_true_eq] at scope
    simp only [evalExpr, List.getElem?_eq_getElem scope.1.1]
    split
    · exact yesIH _ scope.1.2 h
    · exact noIH _ scope.2 h

private theorem body_accounted (body : TicketBody) (env : List UInt64) :
    bodyInScope env.length body → accounted 1 (evalBody env body) := by
  induction body generalizing env with
  | transfer value => exact fun scope => expr_accounted value env _ scope (fun _ => rfl)
  | bind value rest ih =>
    intro scope
    simp only [bodyInScope, Bool.and_eq_true] at scope
    obtain ⟨valueScope, restScope⟩ := scope
    exact expr_accounted value env _ valueScope (fun n => ih (n :: env) restScope)

private theorem run_accounted {m : Type → Type} [Monad m] [LawfulMonad m]
    (publish : m Unit) (handle : Request → m UInt64) (action : Action) (before : Nat)
    (h : accounted before action) :
    (do let (item, rest) ← action.run publish handle .idle id
        pure (item.toList.length + live rest) : m Nat) =
    (do let _ ← action.run publish handle .idle id; pure before) := by
  induction action with
  | finished =>
    change before = 0 at h
    simp [Poll.run, live, h]
  | yielded item next => simpa [Poll.run, accounted] using congrArg (pure (f := m)) h
  | perform q k ih =>
    simp only [Poll.run, bind_assoc]
    exact congrArg (publish >>= ·) (funext fun _ =>
      congrArg (handle q >>= ·) (funext fun v => ih v (h v)))

private def frameLive (frame : Frame) : Nat :=
  match frame.«$generator_state» with
  | .«_generator_continuation__generator_frame_observed_Step_2» _ => 1
  | _ => 0

private theorem frameLive_encode (s : State) : frameLive (encode s) = live s := by
  cases s <;> rfl

-- On every returning poll the caller's item and the retained frame together
-- account for the ticket that existed on entry. Both sides perform the poll,
-- so the equation also preserves a handler's aborts and observable effects.
theorem compiled_ticket_accounting {m : Type → Type} [Monad m] [LawfulMonad m]
    [Effect_Measure m] [Effect_Check m] (sync : Frame → m Unit) (s : State) :
    (do let (item, frame) ← «_generator_frame_observed::next» (encode s) sync
        pure (item.toList.length + frameLive frame) : m Nat) =
    (do let _ ← «_generator_frame_observed::next» (encode s) sync; pure (live s)) := by
  simp only [compiled_step, bind_assoc, pure_bind, frameLive_encode]
  cases s with
  | start t =>
    simp only [sourceStep]
    apply run_accounted
    exact body_accounted _ _ scope_checked
  | spent | idle => simp [sourceStep, live]

end Vesper.OwnedEffectProof
