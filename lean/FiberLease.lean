import Std
import Lean.Elab.BuiltinTerm

/- Core-only substitutes for the two Mathlib tactics the machine-model proofs use:
   `split_ifs` splits every `if` in the goal; `set x := e` introduces a local
   definition `x := e` that `simp [x]` can unfold. -/
macro "split_ifs" : tactic => `(tactic| repeat' split)
macro "set " x:ident " := " e:term : tactic => `(tactic| let $x := $e)

/- A single worker-local stack lease. The driver owns it while a read
   is outstanding. A request identity includes its park generation.
   A cancellation acknowledgement is distinct from a physical completion.
   Each transition consumes the old state, including the cleanup state. -/
/- The proofs below read the Vesper source they describe. Reify only the input
   bytes between two markers, without comment lines: decoding a long string
   literal inside the kernel exceeds the native auditor's memory budget. All
   tokenization, parsing and evaluation still run in the kernel. -/
open Lean Elab in
elab "ves_bytes " path:str start:str stop:str : term => do
  let .lit (.strVal text) ← Term.elabTerm (← `(include_str $path)) none
    | throwError "expected a Vesper source literal"
  let [_, rest] := text.splitOn start.getString
    | throwError s!"start marker must appear once in {path.getString}: {start.getString}"
  let body :: _ :: _ := rest.splitOn stop.getString
    | throwError s!"stop marker not found after {start.getString}"
  let slice := start.getString ++ body ++ stop.getString
  let code := "\n".intercalate <| (slice.splitOn "\n").filter fun line =>
    !line.trimAsciiStart.startsWith "//"
  Meta.mkListLit (mkConst ``UInt8) (code.toUTF8.data.toList.map toExpr)

namespace Vesper.FiberLease

structure Lease where
  worker : Nat
  base : Nat
  fiber : Nat
  deriving DecidableEq

inductive Phase where
  | running | yielded | reading | exited
  deriving DecidableEq

structure State (α : Type) where
  lease : Lease
  generation : Nat
  phase : Phase
  cancelled : Bool
  published : α
  draft : α

inductive Event (α : Type) where
  | write (value : α)
  | parkYield | submit | cancel | acknowledge
  | resumeYield (generation : Nat)
  | complete (generation : Nat)
  | commit | unwind

variable {α : Type} {valid : α → Prop} {s t : State α} {e : Event α}

-- Only the publication edge requires the draft invariant. A draft may
-- temporarily break it while parked, including during cleanup I/O.
inductive Step (valid : α → Prop) (s : State α) : Event α → State α → Prop where
  | write (h : s.phase = .running) (v : α) :
      Step valid s (.write v) { s with draft := v }
  | parkYield (h : s.phase = .running) :
      Step valid s .parkYield { s with phase := .yielded, generation := s.generation + 1 }
  | submit (h : s.phase = .running) :
      Step valid s .submit { s with phase := .reading, generation := s.generation + 1 }
  | cancel (h : s.phase ≠ .exited) :
      Step valid s .cancel { s with cancelled := true }
  | acknowledge (h : s.phase = .reading) (c : s.cancelled = true) :
      Step valid s .acknowledge s
  | resumeYield (h : s.phase = .yielded) :
      Step valid s (.resumeYield s.generation) { s with phase := .running }
  | complete (h : s.phase = .reading) :
      Step valid s (.complete s.generation) { s with phase := .running }
  | commit (h : s.phase = .running) (c : s.cancelled = false) (v : valid s.draft) :
      Step valid s .commit { s with published := s.draft, phase := .exited }
  | unwind (h : s.phase = .running) :
      Step valid s .unwind { s with draft := s.published, phase := .exited }

inductive Run (valid : α → Prop) : State α → List (Event α) → State α → Prop where
  | nil {s : State α} : Run valid s [] s
  | cons {s t u : State α} {e : Event α} {es : List (Event α)} :
      Step valid s e u → Run valid u es t → Run valid s (e :: es) t

variable {es : List (Event α)}

theorem stable_lease (run : Run valid s es t) :
    t.lease = s.lease ∧ s.generation ≤ t.generation := by
  induction run with
  | nil => exact ⟨rfl, Nat.le_refl _⟩
  | cons step _ ih =>
    refine ⟨ih.1.trans ?_, Nat.le_trans ?_ ih.2⟩ <;> cases step <;> simp

theorem publication_safe (run : Run valid s es t) (initial : valid s.published) :
    valid t.published := by
  induction run with
  | nil => exact initial
  | cons step _ ih => apply ih; cases step <;> assumption

theorem cancellation_preserves_publication (run : Run valid s es t)
    (cancel : s.cancelled = true) :
    t.cancelled = true ∧ t.published = s.published := by
  induction run with
  | nil => exact ⟨cancel, rfl⟩
  | cons step _ ih => cases step <;> simp_all

theorem reading_requires_completion (run : Run valid s es t)
    (park : s.phase = .reading) (done : t.phase = .exited) :
    Event.complete s.generation ∈ es := by
  induction run with
  | nil => simp_all
  | cons step _ ih => cases step <;> simp_all

theorem no_resume_after_exit (run : Run valid s es t) (done : s.phase = .exited) :
    es = [] ∧ t = s := by
  cases run with
  | nil => exact ⟨rfl, rfl⟩
  | cons step _ => cases step <;> simp_all

-- Each accepted terminal completion removes exactly its own ticket.
-- The list represents indices whose terminal slot is still empty.
structure Barrier where
  epoch : Nat
  pending : List Nat

def terminal (b : Barrier) (epoch index : Nat) : Barrier :=
  if epoch = b.epoch then { b with pending := b.pending.erase index } else b

theorem stale_completion (b : Barrier) (epoch index : Nat) (old : epoch ≠ b.epoch) :
    terminal b epoch index = b := by simp [terminal, old]

theorem repeated_completion (b : Barrier) (index : Nat) (unique : b.pending.Nodup) :
    let next := terminal b b.epoch index
    terminal next b.epoch index = next := by
  simp [terminal]
  exact unique.not_mem_erase

def drain (b : Barrier) : List (Nat × Nat) → Barrier
  | [] => b
  | (epoch, index) :: rest => drain (terminal b epoch index) rest

theorem barrier_exact (b : Barrier) (unique : b.pending.Nodup)
    (events : List (Nat × Nat)) (index : Nat) :
    index ∈ (drain b events).pending ↔
    index ∈ b.pending ∧ (b.epoch, index) ∉ events := by
  induction events generalizing b with
  | nil => simp [drain]
  | cons event events ih =>
    obtain ⟨epoch, ticket⟩ := event
    have fresh : (terminal b epoch ticket).pending.Nodup := by
      unfold terminal
      split
      · exact unique.erase _
      · exact unique
    rw [drain, ih _ fresh]
    by_cases current : epoch = b.epoch
    · subst epoch
      simp [terminal, unique.mem_erase_iff]
      grind
    · simp [terminal, current, Ne.symm current]

theorem barrier_ready (b : Barrier) (unique : b.pending.Nodup)
    (events : List (Nat × Nat)) :
    (drain b events).pending = [] ↔ ∀ i ∈ b.pending, (b.epoch, i) ∈ events := by
  simp only [List.eq_nil_iff_forall_not_mem, barrier_exact b unique]
  simp

-- The shard represents the pending set by a table of terminal results
-- and a separate remaining count. Only the admitted prefix is live.
structure Tickets where
  epoch : Nat
  count : Nat
  slot : Nat → Option UInt64
  remaining : Nat

def Tickets.fresh (epoch count : Nat) : Tickets :=
  ⟨epoch, count, fun _ => none, count⟩

def Tickets.completeAt (t : Tickets) (epoch index : Nat) (result : UInt64) : Tickets :=
  if epoch = t.epoch ∧ index < t.count ∧ t.slot index = none then
    { t with remaining := t.remaining - 1,
             slot := fun i => if i = index then some result else t.slot i }
  else t

structure Represents (t : Tickets) (b : Barrier) : Prop where
  generation : t.epoch = b.epoch
  unique : b.pending.Nodup
  counter : t.remaining = b.pending.length
  empty : ∀ i, i ∈ b.pending ↔ i < t.count ∧ t.slot i = none

theorem complete_at (t : Tickets) (b : Barrier) (h : Represents t b)
    (e i : Nat) (result : UInt64) :
    Represents (t.completeAt e i result) (terminal b e i) ∧
    ((e = t.epoch ∧ i < t.count ∧ t.slot i = none) → 0 < t.remaining) := by
  by_cases current : e = b.epoch
  · subst e
    by_cases pending : i ∈ b.pending
    · have ok := (h.empty i).mp pending
      have decr := List.length_erase_of_mem pending
      have pos := List.length_pos_of_mem pending
      simp only [Tickets.completeAt, h.generation, ok.1, ok.2, terminal, and_self, ite_true]
      refine ⟨⟨rfl, h.unique.erase _, ?_, ?_⟩, ?_⟩
      · simp [h.counter, decr]
      · intro j
        by_cases same : j = i
        · subst j
          simp [h.unique.not_mem_erase]
        · simp [h.unique.mem_erase_iff, same, h.empty]
      · simp [h.counter, pos]
    · have absent := mt (h.empty i).mpr pending
      simp [Tickets.completeAt, terminal, h.generation, absent, List.erase_of_not_mem pending, h]
  · simp [Tickets.completeAt, terminal, h.generation, current, h]

def Tickets.deliver (t : Tickets) : List ((Nat × Nat) × UInt64) → Tickets
  | [] => t
  | ((e, i), value) :: rest => (t.completeAt e i value).deliver rest

theorem batch_barrier (epoch n : Nat) (events : List ((Nat × Nat) × UInt64)) :
    ((Tickets.fresh epoch n).deliver events).remaining = 0 ↔
      ∀ i, i < n → (epoch, i) ∈ events.map Prod.fst := by
  have run (t : Tickets) (b : Barrier) (h : Represents t b) :
      Represents (t.deliver events) (drain b (events.map Prod.fst)) := by
    induction events generalizing t b with
    | nil => exact h
    | cons event rest ih =>
      obtain ⟨⟨e, i⟩, v⟩ := event
      exact ih _ _ (complete_at t b h e i v).1
  let b : Barrier := ⟨epoch, List.range n⟩
  have initial : Represents (Tickets.fresh epoch n) b :=
    ⟨rfl, List.nodup_range, by simp [Tickets.fresh, b], by simp [Tickets.fresh, b]⟩
  rw [(run _ _ initial).counter, List.length_eq_zero_iff, barrier_ready b initial.unique]
  simp [b]

end Vesper.FiberLease

namespace Vesper.FiberLease.Worker

/-! The pool's three decisions. Read all three bodies, rejecting unsupported
syntax, including extra code after a result. The interpreted fragment operates
on booleans, unsigned comparisons, a guarded subtraction, and optional terminal
results. -/

def source : List UInt8 :=
  ves_bytes "../packages/vesper-pulse-native/src/escrow.ves"
    "pub fn remaining_after(" "/// `a * b`"

inductive Test where
  | current | admitted | vacant | finished | uncancelled | empty
  | occupied | cancelled | outstanding
  deriving DecidableEq

def parseTest : List String → Option Test
  | ["current", "==", "issued"] => some .current
  | ["index", "<", "count"] => some .admitted
  | ["!occupied"] => some .vacant
  | ["occupied"] => some .occupied
  | ["completed"] => some .finished
  | ["!cancelled"] => some .uncancelled
  | ["cancelled"] => some .cancelled
  | ["remaining", "==", "0"] => some .empty
  | ["remaining", "!=", "0"] => some .outstanding
  | _ => none

structure Policy where
  terminal : List Test
  decrement : Nat
  claim : List Test
  poll : List Test
  defaultResult : UInt64
  deriving DecidableEq

-- The grammar consists entirely of ASCII tokens. Scan the original bytes
-- so kernel replay need not decode the whole file through String.toList.
def tokens (src : List UInt8) : List String :=
  let chars := src.map fun byte => Char.ofNat byte.toNat
  (chars.splitOnP Char.isWhitespace).filterMap
    fun word => if word.isEmpty then none else some (String.ofList word)

def conjunction (words : List String) : Option (List Test) :=
  (words.splitOn "&&").mapM parseTest

noncomputable def parse (src : List UInt8) : Option Policy := do
  let [[], terminal, claim, poll] := (tokens src).splitOn "pub" | none
  let [signature, "if" :: condition, ["if", "remaining", "==", "0"],
       ["Option::None", "}", "else"], ["Option::Some(remaining", "-%", amount, "}", "}", "else"],
       ["Option::None", "}", "}"]] := terminal.splitOn "{" | none
  guard <| signature == ["fn", "remaining_after(", "current:", "u64,", "issued:", "u64,",
    "index:", "u64,", "count:", "u64,", "occupied:", "bool,", "remaining:", "u64,", ")", "->",
    "Option[u64]"]
  let terminal ← conjunction condition
  let decrement ← match amount with
    | "1)" => some 1
    | "2)" => some 2
    | _ => none
  let [["fn", "can_claim(completed:", "bool,", "cancelled:", "bool,", "remaining:", "u64)",
        "->", "bool"], body] := claim.splitOn "{" | none
  let [expression, []] := body.splitOn "}" | none
  let claim ← conjunction expression
  let [["fn", "poll_argument(remaining:", "u64,", "first:", "Option[u64])", "->", "Option[u64]"],
       "if" :: barrier, ["match", "first"],
       ["Option::Some(value)", "=>", "Option::Some(value),", "Option::None", "=>", fallback,
        "}", "}", "else"],
       ["Option::None", "}", "}"]] := poll.splitOn "{" | none
  let poll ← conjunction barrier
  let defaultResult ← match fallback with
    | "Option::Some(0)," => some 0
    | "Option::Some(1)," => some 1
    | _ => none
  return ⟨terminal, decrement, claim, poll, defaultResult⟩

def guards : Policy :=
  ⟨[.current, .admitted, .vacant], 1, [.finished, .uncancelled, .empty], [.empty], 0⟩

theorem decoded : parse source = some guards := by decide +kernel

structure Inputs where
  current : Nat := 0
  issued : Nat := 0
  index : Nat := 0
  count : Nat := 0
  occupied : Bool := false
  completed : Bool := false
  cancelled : Bool := false
  remaining : Nat

def Test.eval (a : Inputs) : Test → Bool
  | .current => a.current == a.issued
  | .admitted => a.index < a.count
  | .vacant => !a.occupied
  | .occupied => a.occupied
  | .finished => a.completed
  | .uncancelled => !a.cancelled
  | .cancelled => a.cancelled
  | .empty => a.remaining == 0
  | .outstanding => a.remaining != 0

def Policy.remainingAfter (p : Policy) (t : Tickets) (issued index : Nat) : Option Nat :=
  let args : Inputs := {
    current := t.epoch, issued, index, count := t.count,
    occupied := (t.slot index).isSome, remaining := t.remaining
  }
  if p.terminal.all (Test.eval args) && p.decrement ≤ t.remaining then
    some (t.remaining - p.decrement)
  else none

def Policy.canClaim (p : Policy) (completed cancelled : Bool) (remaining : Nat) : Bool :=
  p.claim.all (Test.eval { completed, cancelled, remaining })

def Policy.pollArgument (p : Policy) (t : Tickets) : Option UInt64 :=
  if p.poll.all (Test.eval { remaining := t.remaining }) then
    some ((t.slot 0).getD p.defaultResult)
  else none

theorem claim_exact (completed cancelled : Bool) (remaining : Nat) :
    guards.canClaim completed cancelled remaining = true ↔
    completed = true ∧ cancelled = false ∧ remaining = 0 := by
  simp [Policy.canClaim, guards, Test.eval]

theorem poll_exact (t : Tickets) :
    guards.pollArgument t =
      if t.remaining = 0 then some ((t.slot 0).getD 0) else none := by
  simp [Policy.pollArgument, guards, Test.eval]

abbrev Completion := (Nat × Nat) × UInt64

def complete (p : Policy) (t : Tickets) (e : Completion) : Tickets :=
  match p.remainingAfter t e.1.1 e.1.2 with
  | none => t
  | some remaining =>
    {t with remaining, slot := fun i => if i = e.1.2 then some e.2 else t.slot i}

theorem completion_exact {t : Tickets} {b : Barrier} (rep : Represents t b) (e : Completion) :
    complete guards t e = t.completeAt e.1.1 e.1.2 e.2 := by
  obtain ⟨⟨epoch, index⟩, result⟩ := e
  have pos := (complete_at t b rep epoch index result).2
  simp [complete, Policy.remainingAfter, guards, Test.eval, Tickets.completeAt]
  split <;> split <;> simp_all <;> grind

inductive Owner where
  | task | retained | ring | free
  deriving DecidableEq

structure Cell where
  tickets : Tickets
  owner : Owner
  cancelled : Bool

def fresh (epoch n : Nat) : Cell := ⟨.fresh epoch n, .task, false⟩

/-- A cancellation edge records delivery once. An acknowledgement alone
does not deliver an I/O terminal. Poll outcomes may suspend repeatedly. -/
inductive Input where
  | terminal (cqe : Completion)
  | cancel | acknowledge | fault | recover | drop
  | exit (completed : Bool)
  | poll (ready : Bool)

inductive Action where
  | wait | retain | recover | claim | detach
  | invoke (argument : UInt64) (ready : Bool)
  deriving DecidableEq

def action (p : Policy) (s : Cell) : Input → Action
  | .fault => if s.owner = .task then .retain else .wait
  | .recover => if s.owner = .retained then .recover else .wait
  | .drop => if s.owner = .task then .detach else .wait
  | .exit completed =>
    if s.owner ≠ .task then .wait
    else if p.canClaim completed s.cancelled s.tickets.remaining then .claim
    else .detach
  | .poll ready =>
    if s.owner ≠ .ring then .wait else
    match p.pollArgument s.tickets with
    | none => .wait
    | some arg => .invoke arg ready
  | _ => .wait

def after (owner : Owner) : Action → Owner
  | .wait => owner
  | .retain => .retained
  | .recover => .task
  | .claim => .free
  | .detach => .ring
  | .invoke _ ready => if ready then .free else .ring

def advance (p : Policy) (s : Cell) (e : Input) : Cell where
  owner := after s.owner (action p s e)
  tickets := match e with
    | .terminal cqe => complete p s.tickets cqe
    | _ => s.tickets
  cancelled := match e with
    | .cancel => true
    | _ => s.cancelled

def run (p : Policy) (s : Cell) (events : List Input) : Cell :=
  events.foldl (advance p) s

def completions (events : List Input) : List Completion :=
  events.filterMap (fun e => match e with
    | .terminal cqe => some cqe
    | _ => none)

theorem ticket_history {s : Cell} {b : Barrier} (rep : Represents s.tickets b)
    (events : List Input) :
    (run guards s events).tickets = s.tickets.deliver (completions events) := by
  induction events generalizing s b with
  | nil => rfl
  | cons event events ih =>
    change (run guards (advance guards s event) events).tickets = _
    cases event with
    | terminal cqe =>
      have one : (advance guards s (.terminal cqe)).tickets =
          s.tickets.completeAt cqe.1.1 cqe.1.2 cqe.2 := completion_exact rep cqe
      have next := (complete_at s.tickets b rep cqe.1.1 cqe.1.2 cqe.2).1
      rw [ih (one.symm ▸ next), one]
      rfl
    | _ => exact ih (s := advance guards s _) rep

def actions (p : Policy) (s : Cell) : List Input → List Action
  | [] => []
  | e :: rest => action p s e :: actions p (advance p s e) rest

def attached : Owner → Nat
  | .task | .retained => 1
  | _ => 0

def queued : Owner → Nat
  | .ring => 1
  | _ => 0

def claimed : Action → Bool
  | .claim => true
  | _ => false

def detached : Action → Bool
  | .detach => true
  | _ => false

def reaped : Action → Bool
  | .invoke _ true => true
  | _ => false

private theorem one_event (p : Policy) (s : Cell) (e : Input) :
    let act := action p s e
    let next := (advance p s e).owner
    attached s.owner = attached next + (claimed act).toNat + (detached act).toNat ∧
    queued s.owner + (detached act).toNat = queued next + (reaped act).toNat := by
  cases owner : s.owner <;> cases e <;>
    simp [advance, action, owner, after, claimed, detached, reaped, attached, queued]
  · rename_i completed
    cases p.canClaim completed s.cancelled s.tickets.remaining <;> exact ⟨rfl, rfl⟩
  · rename_i ready
    cases p.pollArgument s.tickets <;> cases ready <;> exact ⟨rfl, rfl⟩

/-- The runtime may retain and recover a faulting task multiple times.
Every normal claim or detach consumes one attached lease. Each detach
must be accounted for by a queued entry or one successful cleanup. -/
theorem accounting (p : Policy) (s : Cell) (events : List Input) :
    let trace := actions p s events
    let last := (run p s events).owner
    attached s.owner = attached last + trace.countP claimed + trace.countP detached ∧
    queued s.owner + trace.countP detached = queued last + trace.countP reaped := by
  induction events generalizing s with
  | nil => simp [actions, run]
  | cons e es ih =>
    have one := one_event p s e
    have rest := ih (advance p s e)
    simp only [run, List.foldl_cons, actions, List.countP_cons] at *
    have bit (flag : Bool) : flag.toNat = if flag then 1 else 0 := by cases flag <;> rfl
    simp only [bit] at one
    omega

theorem fresh_rep (epoch n : Nat) :
    Represents (fresh epoch n).tickets ⟨epoch, List.range n⟩ :=
  ⟨rfl, List.nodup_range, by simp [fresh, Tickets.fresh], by simp [fresh, Tickets.fresh]⟩

def AllTerminal (epoch n : Nat) (events : List Input) : Prop :=
  ∀ i, i < n → (epoch, i) ∈ (completions events).map Prod.fst

theorem ready_iff (epoch n : Nat) (events : List Input) :
    (run guards (fresh epoch n) events).tickets.remaining = 0 ↔ AllTerminal epoch n events := by
  rw [ticket_history (fresh_rep epoch n)]
  exact batch_barrier ..

def firstResult (epoch : Nat) : List Completion → Option UInt64
  | [] => none
  | ((generation, i), result) :: rest =>
    if generation = epoch ∧ i = 0 then some result else firstResult epoch rest

theorem first_slot (t : Tickets) (events : List Completion) :
    (t.deliver events).slot 0 =
    if t.count = 0 ∨ (t.slot 0).isSome then t.slot 0 else firstResult t.epoch events := by
  induction events generalizing t with
  | nil => cases h : t.slot 0 <;> simp [Tickets.deliver, firstResult, h]
  | cons e rest ih =>
    obtain ⟨⟨epoch, i⟩, result⟩ := e
    rw [Tickets.deliver, ih, firstResult]
    by_cases zero : i = 0
    · subst i
      cases h : t.slot 0 <;> simp [Tickets.completeAt, h]
      by_cases current : epoch = t.epoch <;> cases n : t.count <;> simp [current, n, h]
    · unfold Tickets.completeAt
      split <;> simp [zero, Ne.symm zero]

def callbackArg (epoch n : Nat) (events : List Input) : UInt64 :=
  if n = 0 then 0 else (firstResult epoch (completions events)).getD 0

theorem poll_history (epoch n : Nat) (events : List Input)
    (waiting : (run guards (fresh epoch n) events).owner = .ring) (ready : Bool) :
    let s := run guards (fresh epoch n) events
    (AllTerminal epoch n events →
      action guards s (.poll ready) = .invoke (callbackArg epoch n events) ready) ∧
    (¬ AllTerminal epoch n events → action guards s (.poll ready) = .wait) ∧
    ((advance guards s (.poll ready)).owner = .free ↔
      AllTerminal epoch n events ∧ ready = true) := by
  have barrier := ready_iff epoch n events
  have arg : ((run guards (fresh epoch n) events).tickets.slot 0).getD 0 =
      callbackArg epoch n events := by
    rw [ticket_history (fresh_rep epoch n), first_slot]
    by_cases zero : n = 0 <;> simp [callbackArg, fresh, Tickets.fresh, zero]
  by_cases all : AllTerminal epoch n events
  · have empty := barrier.mpr all
    simp [action, advance, after, waiting, poll_exact, empty, arg, all]
  · have outstanding := mt barrier.mp all
    simp [action, advance, after, waiting, poll_exact, outstanding, all]

theorem exit_history (epoch n : Nat) (events : List Input)
    (live : (run guards (fresh epoch n) events).owner = .task) (completed : Bool) :
    let s := run guards (fresh epoch n) events
    (action guards s (.exit completed) = .claim ↔
      completed = true ∧ s.cancelled = false ∧ AllTerminal epoch n events) ∧
    (action guards s (.exit completed) = .detach ↔
      completed = false ∨ s.cancelled = true ∨ ¬ AllTerminal epoch n events) := by
  simp [action, live, claim_exact, ready_iff]
  grind

theorem cancellation_history (s : Cell) (events : List Input) (p : Policy) :
    (run p s events).cancelled = true ↔ s.cancelled = true ∨ Input.cancel ∈ events := by
  induction events generalizing s with
  | nil => simp [run]
  | cons e es ih =>
    change (run p (advance p s e) es).cancelled = true ↔ _
    rw [ih]
    cases e <;> simp [advance]

theorem release_once (p : Policy) (epoch n : Nat) (es : List Input) :
    let trace := actions p (fresh epoch n) es
    let last := (run p (fresh epoch n) es).owner
    trace.countP detached ≤ 1 ∧ trace.countP claimed + trace.countP reaped ≤ 1 ∧
    (last = .free ↔ trace.countP claimed + trace.countP reaped = 1) ∧
    (last = .ring ↔ trace.countP detached = 1 ∧ trace.countP reaped = 0) := by
  have h := accounting p (fresh epoch n) es
  change 1 = _ ∧ 0 + _ = _ at h
  dsimp only
  generalize List.countP claimed (actions p (fresh epoch n) es) = claims at h ⊢
  generalize List.countP detached (actions p (fresh epoch n) es) = transfers at h ⊢
  generalize List.countP reaped (actions p (fresh epoch n) es) = cleanups at h ⊢
  cases terminal : (run p (fresh epoch n) es).owner <;>
    simp [terminal, attached, queued] at h ⊢ <;> omega

theorem pending_cleanup (p : Policy) (s : Cell) (waiting : s.owner = .ring) :
    advance p s (.poll false) = s := by
  obtain ⟨tickets, owner, cancelled⟩ := s
  change owner = .ring at waiting
  subst owner
  cases ready : p.pollArgument tickets <;> simp [advance, action, ready, after]

/-- Read and interpret the production source. The observables quantify
over all finite traces, including repeated recovery, cancellation,
duplicate or delayed terminal reports and arbitrary reaper retries. -/
theorem worker_policy (epoch n : Nat) (events : List Input) :
    ∃ p, parse source = some p ∧
      let s := run p (fresh epoch n) events
      let trace := actions p (fresh epoch n) events
      (s.tickets.remaining = 0 ↔ AllTerminal epoch n events) ∧
      (s.cancelled = true ↔ Input.cancel ∈ events) ∧
      trace.countP detached ≤ 1 ∧ trace.countP claimed + trace.countP reaped ≤ 1 ∧
      (s.owner = .free ↔ trace.countP claimed + trace.countP reaped = 1) ∧
      (s.owner = .ring ↔ trace.countP detached = 1 ∧ trace.countP reaped = 0) ∧
      (s.owner = .task → ∀ completed,
        (action p s (.exit completed) = .claim ↔
          completed = true ∧ s.cancelled = false ∧ AllTerminal epoch n events) ∧
        (action p s (.exit completed) = .detach ↔
          completed = false ∨ s.cancelled = true ∨ ¬ AllTerminal epoch n events)) ∧
      (s.owner = .ring → advance p s (.poll false) = s ∧ ∀ ready,
        (AllTerminal epoch n events →
          action p s (.poll ready) = .invoke (callbackArg epoch n events) ready) ∧
        (¬ AllTerminal epoch n events → action p s (.poll ready) = .wait) ∧
        ((advance p s (.poll ready)).owner = .free ↔
          AllTerminal epoch n events ∧ ready = true)) := by
  obtain ⟨detach, release, free, ring⟩ := release_once guards epoch n events
  refine ⟨guards, decoded, ready_iff epoch n events, ?_, detach, release, free, ring,
    exit_history epoch n events, fun h => ⟨pending_cleanup _ _ h, poll_history epoch n events h⟩⟩
  simpa [fresh] using cancellation_history (fresh epoch n) events guards

theorem release_requires_zero (s : Cell) (e : Input)
    (safe : s.owner = .free → s.tickets.remaining = 0)
    (released : (advance guards s e).owner = .free) :
    (advance guards s e).tickets.remaining = 0 := by
  cases owner : s.owner <;> cases e <;>
    simp [advance, action, owner, after, poll_exact, claim_exact] at released ⊢
  all_goals first
    | exact safe owner
    | simp [complete, Policy.remainingAfter, guards, Test.eval, safe owner]
    | grind

theorem no_early_release (epoch n : Nat) (events : List Input)
    (free : (run guards (fresh epoch n) events).owner = .free) :
    AllTerminal epoch n events := by
  have preserves (events : List Input) (s : Cell) (safe : s.owner = .free → s.tickets.remaining = 0) :
      (run guards s events).owner = .free → (run guards s events).tickets.remaining = 0 := by
    induction events generalizing s with
    | nil => exact safe
    | cons e es ih => exact ih _ (release_requires_zero s e safe)
  exact (ready_iff epoch n events).mp (preserves events _ (by simp [fresh]) free)

/-- A history starts at one admission, indexed by the slot generation.
Interleaving tasks amounts to projecting the events to each lease. -/
structure History where
  epoch : Nat
  count : Nat
  events : List Input

def History.last (p : Policy) (h : History) : Cell :=
  run p (fresh h.epoch h.count) h.events

def History.trace (p : Policy) (h : History) : List Action :=
  actions p (fresh h.epoch h.count) h.events

def totals (histories : List History) (f : History → Nat) : Nat :=
  (histories.map f).sum

/-- Count both outcomes of transfer to the reaper. In particular a
pending callback has not consumed a second lease or returned one. -/
theorem ledger (p : Policy) (histories : List History) :
    let attachedCount := totals histories (fun h => attached (h.last p).owner)
    let queuedCount := totals histories (fun h => queued (h.last p).owner)
    let claims := totals histories (fun h => (h.trace p).countP claimed)
    let transfers := totals histories (fun h => (h.trace p).countP detached)
    let completed := totals histories (fun h => (h.trace p).countP reaped)
    histories.length = attachedCount + claims + transfers ∧
    transfers = queuedCount + completed ∧
    histories.length = attachedCount + queuedCount + claims + completed := by
  induction histories with
  | nil => simp [totals]
  | cons h hs ih =>
    have step := accounting p (fresh h.epoch h.count) h.events
    change 1 = _ ∧ 0 + _ = _ at step
    simp only [History.trace, History.last, totals, List.map_cons, List.sum_cons,
      List.length_cons] at ih ⊢
    omega

/-- A successful drain, with no attached tasks (including retained tasks)
or pending reapers, discharges *each* admission exactly once and has a
matching terminal for every ticket. -/
theorem drain_complete (p : Policy) (production : parse source = some p)
    (histories : List History)
    (noTasks : totals histories (fun h => attached (h.last p).owner) = 0)
    (noReapers : totals histories (fun h => queued (h.last p).owner) = 0) :
    histories.length = totals histories (fun h => (h.trace p).countP claimed) +
      totals histories (fun h => (h.trace p).countP reaped) ∧
    ∀ h ∈ histories,
      (h.trace p).countP claimed + (h.trace p).countP reaped = 1 ∧
      AllTerminal h.epoch h.count h.events := by
  have hp := Option.some.inj (production.symm.trans decoded)
  subst p
  constructor
  · simpa [noTasks, noReapers] using (ledger guards histories).2.2
  · intro h member
    have each (hs : List History) (f : History → Nat) (empty : totals hs f = 0)
        (mem : h ∈ hs) : f h = 0 := by
      induction hs with
      | nil => cases mem
      | cons x xs ih =>
        simp [totals] at empty
        rcases List.mem_cons.mp mem with eq | rest
        · exact eq ▸ empty.1
        · exact ih empty.2 rest
    have a := each _ _ noTasks member
    have q := each _ _ noReapers member
    have free : (h.last guards).owner = .free := by
      cases final : (h.last guards).owner <;> simp [final, attached, queued] at a q ⊢
    exact ⟨(release_once guards h.epoch h.count h.events).2.2.1.mp free,
      no_early_release _ _ _ free⟩

/-- The slab is reused. Reservation clears only the live prefix and the
first result slot, even when the prefix is empty. Hide the unused suffix
without assuming the other slots are zeroed. -/
def view (t : Tickets) : Tickets :=
  { t with slot := fun i => if i < max t.count 1 then t.slot i else none }

theorem reuse (epoch n : Nat) (previous : Nat → Option UInt64) :
    view ⟨epoch, n, (fun i => if i < max n 1 then none else previous i), n⟩ =
    Tickets.fresh epoch n := by
  simp [view, Tickets.fresh]
  funext i
  by_cases h : i < max n 1 <;> simp [h]

theorem suffix_hidden (p : Policy) (production : parse source = some p)
    (t : Tickets) (e : Completion) :
    view (complete p t e) = complete p (view t) e ∧
    p.pollArgument (view t) = p.pollArgument t := by
  have hp := Option.some.inj (production.symm.trans decoded)
  subst p
  have first : 0 < max t.count 1 := by omega
  constructor
  · by_cases live : e.1.2 < t.count
    · have inView : e.1.2 < max t.count 1 := by omega
      have same : guards.remainingAfter (view t) e.1.1 e.1.2 =
          guards.remainingAfter t e.1.1 e.1.2 := by
        simp [Policy.remainingAfter, view, inView, guards, Test.eval]
        grind
      unfold complete
      rw [same]
      split
      · rfl
      · simp [view]
        funext i
        by_cases eq : i = e.1.2 <;> simp [eq, inView]
    · simp [complete, Policy.remainingAfter, guards, Test.eval, view, live]
  · simp [poll_exact, view, first]

/- What an exit does with a lease. Interpret only the lease and cancellation
effects: whether a task takes a cancellation, what it hands the pool when it
exits, and what the pool does with that. A matching state has an admitted task
with a live escrow lease and a worker, as required by the recording branch. -/
def taskSource : List UInt8 :=
  ves_bytes "../packages/vesper-pulse-native/src/runtime.ves"
    "fn takes_cancel(" "/// Whether an event may resume"
  ++ [(10 : UInt8)] ++ ves_bytes "../packages/vesper-pulse-native/src/runtime.ves"
    "let cancel = takes_cancel(" "owner.cancel = point;"
  ++ [(10 : UInt8)] ++ ves_bytes "../packages/vesper-pulse-native/src/runtime.ves"
    "if ended.bound {" "if exit_completes("

def finishSource : List UInt8 :=
  ves_bytes "../packages/vesper-pulse-native/src/escrow.ves"
    "pub fn escrow_finish(" "/// How many cells are detached."

structure Cleanup where
  either : Bool
  fresh : Bool
  delivered : Bool
  equal : Bool
  yes : Action
  no : Action
  deriving DecidableEq

def polarity (positive negative token : String) : Option Bool :=
  if positive == token then some true else if negative == token then some false else none

def transfer : List String → Option Action
  | ["pool.free.push(lease.cell);"] => some .claim
  | ["ring_push(inout", "pool,", "lease.cell);"] => some .detach
  | _ => none

noncomputable def parseTask (task : List UInt8) : Option (Bool × Bool × Bool × Bool) := do
  let "fn" :: "takes_cancel(requested:" :: "bool," :: "scoped:" :: "bool," :: "taken:" ::
      "bool)" :: "->" :: "bool" :: "{" :: "(requested" :: join :: "scoped)" :: "&&" :: first ::
      "}" :: "let" :: "cancel" :: "=" :: "takes_cancel(" :: "event.cancelled," :: "owner.bound" ::
      "&&" :: "rt.cancelled," :: "owner.cancel" :: takenCmp :: "CANCEL_NONE," :: ");" :: "if" ::
      "cancel" :: "{" :: "owner.cancel" :: "=" :: "point;" :: record := tokens task | none
  let "if" :: "ended.bound" :: "{" :: "match" :: "take_held(inout" :: "rt," :: "task)" :: "{" ::
      "Option::Some(entry)" :: "=>" :: "escrow_finish(" :: "inout" :: "rt.pool," :: "sink" ::
      "entry.lease," :: "status" :: doneCmp :: "EXIT_COMPLETE," :: "ended.cancel" :: sentCmp ::
      "CANCEL_NONE," :: rest := record | none
  guard <| rest == ["),", "Option::None", "=>", "{}", "}", "rt.records.push(TaskRecord", "{",
    "fiber_id:", "ended.fiber_id,", "status,", "result,", "cancelled:", "ended.cancel,", "parks,",
    "});", "}", "if", "exit_completes("]
  -- A task refuses a second cancellation when `taken` is negated and the
  -- caller passes whether one was taken.
  let negated ← polarity "!taken" "taken" first
  let recorded ← polarity "!=" "==" takenCmp
  return (← polarity "||" "&&" join, negated == recorded, ← polarity "!=" "==" sentCmp,
          ← polarity "==" "!=" doneCmp)

noncomputable def parseFinish (finish : List UInt8) : Option (Action × Action) := do
  let [signature, owner, claim, accept, reject] := (tokens finish).splitOn "{" | none
  guard <| signature == ["pub", "fn", "escrow_finish(inout", "pool:", "EscrowPool,", "sink",
    "lease:", "Lease,", "completed:", "bool,", "cancelled:", "bool)", "eff",
    "[Fail[RuntimeError]]"]
  guard <| owner == ["if", "lease.pool", "!=", "pool.id"]
  guard <| claim == ["Fail::raise(RuntimeError::IndexOutOfBounds);", "}", "if",
    "can_claim(completed,", "cancelled,", "lease_remaining(in", "pool,", "in", "lease))"]
  let [yes, "}", "else"] := accept | none
  let [first, second, third, "}", "}"] := reject | none
  return (← transfer [yes], ← transfer [first, second, third])

noncomputable def parseCleanup (task finish : List UInt8) : Option Cleanup := do
  let (either, first, sent, equal) ← parseTask task
  let (yes, no) ← parseFinish finish
  return ⟨either, first, sent, equal, yes, no⟩

def cleanup : Cleanup := ⟨true, true, true, true, .claim, .detach⟩

theorem task_decoded : parseTask taskSource = some (true, true, true, true) := by decide +kernel

theorem finish_decoded : parseFinish finishSource = some (.claim, .detach) := by decide +kernel

theorem cleanup_decoded : parseCleanup taskSource finishSource = some cleanup := by
  rw [parseCleanup, task_decoded, finish_decoded]
  rfl

inductive CancelPoint where
  | beforeStart | afterYield | duringIo
  deriving DecidableEq

inductive Operation where
  | yieldOp | readOp
  deriving DecidableEq

structure Dispatch where
  initial : Bool
  wrapped : Bool
  yieldRejectsDifferent : Bool
  yieldTag : Operation
  readRejectsDifferent : Bool
  readTag : Operation
  before : CancelPoint
  after : CancelPoint
  during : CancelPoint
  deriving DecidableEq

def opTag : String → Option Operation
  | "OP_YIELD" => some .yieldOp
  | "OP_READ" => some .readOp
  | _ => none

def pointTag : String → Option CancelPoint
  | "CANCEL_BEFORE_START);" => some .beforeStart
  | "CANCEL_AFTER_YIELD);" => some .afterYield
  | "CANCEL_DURING_IO)" => some .duringIo
  | _ => none

-- The rules, the flag a start is queued with, and the flag a cancel sets on a
-- queued event.
def dispatchSource : List UInt8 :=
  ves_bytes "../packages/vesper-pulse-native/src/runtime.ves"
    "fn resume_point(" "/// Resume one queued task"
  ++ [(10 : UInt8)] ++ ves_bytes "../packages/vesper-pulse-native/src/runtime.ves"
    "rt.ready.push(Event { task, kind: EVENT_START," "len: 0 });"
  ++ [(10 : UInt8)] ++ ves_bytes "../packages/vesper-pulse-native/src/runtime.ves"
    "wrapped.cancelled = " ";"

noncomputable def parseDispatch (src : List UInt8) : Option Dispatch := do
  let "fn" :: "resume_point(created:" :: "bool," :: "kind:" :: "u64," :: "op:" :: "u64)" ::
      "->" :: "(u64," :: "u64)" :: "{" :: "if" :: "created" :: "{" :: "if" :: "kind" :: "!=" ::
      "EVENT_START" :: "{" :: "return" :: "(FAULT_BEFORE_START," :: "CANCEL_NONE);" :: "}" ::
      "return" :: "(FAULT_NONE," :: before :: "}" :: "if" :: "kind" :: "==" :: "EVENT_START" ::
      "{" :: "return" :: "(FAULT_STARTED_TWICE," :: "CANCEL_NONE);" :: "}" :: "if" :: "kind" ::
      "==" :: "EVENT_YIELD" :: "{" :: "if" :: "op" :: yieldCmp :: yieldOp :: "{" :: "return" ::
      "(FAULT_YIELD_TO_READ," :: "CANCEL_NONE);" :: "}" :: "return" :: "(FAULT_NONE," ::
      after :: "}" :: "if" :: "op" :: readCmp :: readOp :: "{" :: "return" ::
      "(FAULT_IO_TO_YIELD," :: "CANCEL_NONE);" :: "}" :: "(FAULT_NONE," :: during :: "}" ::
      queued := tokens src | none
  let ["rt.ready.push(Event", "{", "task,", "kind:", "EVENT_START,", "cancelled:", initial,
       "errno:", "0,", "start:", "0,", "len:", "0", "});", "wrapped.cancelled", "=",
       active] := queued | none
  return ⟨← polarity "true," "false," initial, ← polarity "true;" "false;" active,
    ← polarity "!=" "==" yieldCmp, ← opTag yieldOp, ← polarity "!=" "==" readCmp,
    ← opTag readOp, ← pointTag before, ← pointTag after, ← pointTag during⟩

def dispatch : Dispatch :=
  ⟨false, true, true, .yieldOp, true, .readOp, .beforeStart, .afterYield, .duringIo⟩

theorem dispatch_decoded : parseDispatch dispatchSource = some dispatch := by decide +kernel

-- Neither a truncated import nor a statement appended after the
-- validated body can be admitted by the production decoder.
theorem dispatch_strict :
    parseDispatch dispatchSource.tail = none ∧
    parseDispatch (dispatchSource ++ "return;".toUTF8.data.toList) = none := by
  decide +kernel

structure Attempt where
  requested : Bool
  scope : Bool
  point : CancelPoint

def Attempt.active (a : Attempt) : Bool := a.requested || a.scope

def Cleanup.takeCancel (c : Cleanup) (a : Attempt) (prev : Option CancelPoint) : Bool :=
  (if c.either then a.requested || a.scope else a.requested && a.scope) &&
  (if c.fresh then prev.isNone else prev.isSome)

def deliveries (c : Cleanup) (prev : Option CancelPoint) : List Attempt → List CancelPoint
  | [] => []
  | a :: rest =>
    if c.takeCancel a prev then a.point :: deliveries c (some a.point) rest
    else deliveries c prev rest

theorem no_redelivery (atPoint : CancelPoint) (attempts : List Attempt) :
    deliveries cleanup (some atPoint) attempts = [] := by
  induction attempts with
  | nil => rfl
  | cons a rest ih => rw [deliveries, ite_eq_right (by simp [Cleanup.takeCancel, cleanup]), ih]

theorem delivery_once (attempts : List Attempt) :
    deliveries cleanup none attempts = ((attempts.find? Attempt.active).map Attempt.point).toList := by
  induction attempts with
  | nil => rfl
  | cons a rest ih =>
    rw [deliveries, List.find?_cons]
    rw [show cleanup.takeCancel a none = a.active by simp [Cleanup.takeCancel, cleanup, Attempt.active]]
    cases a.active
    · simp [ih]
    · simp [no_redelivery]

def Cleanup.recordExit (c : Cleanup) (p : Policy) (complete status : UInt64) (sent : Bool)
    (remaining : Nat) : Action :=
  let completed := if c.equal then status == complete else status != complete
  let cancelled := if c.delivered then sent else !sent
  if p.canClaim completed cancelled remaining then c.yes else c.no

theorem method_exit (complete status : UInt64) (s : Cell) (live : s.owner = .task) :
    cleanup.recordExit guards complete status s.cancelled s.tickets.remaining =
    action guards s (.exit (status == complete)) := by
  simp [Cleanup.recordExit, cleanup, action, live]

inductive Notice where
  | resume (a : Attempt)
  | terminal (cqe : Completion)
  | acknowledge | fault | recover

def attempts (ns : List Notice) : List Attempt :=
  ns.filterMap fun n => match n with | .resume a => some a | _ => none

def project (c : Cleanup) (prev : Option CancelPoint) : List Notice → List Input
  | [] => []
  | .terminal e :: rest => .terminal e :: project c prev rest
  | .acknowledge :: rest => .acknowledge :: project c prev rest
  | .fault :: rest => .fault :: project c prev rest
  | .recover :: rest => .recover :: project c prev rest
  | .resume a :: rest =>
    if c.takeCancel a prev then .cancel :: project c (some a.point) rest else project c prev rest

theorem projection (c : Cleanup) (prev : Option CancelPoint) (ns : List Notice) :
    Input.cancel ∈ project c prev ns ↔ deliveries c prev (attempts ns) ≠ [] := by
  induction ns generalizing prev with
  | nil => simp [project, attempts, deliveries]
  | cons n rest ih =>
    cases n with
    | resume a =>
      change Input.cancel ∈ project c prev (.resume a :: rest) ↔
        deliveries c prev (a :: attempts rest) ≠ []
      rw [project, deliveries]
      split <;> simp [ih]
    | _ => simp [project, ih, attempts]

theorem delivery_history (epoch n : Nat) (ns : List Notice) :
    (run guards (fresh epoch n) (project cleanup none ns)).cancelled = true ↔
      (attempts ns).any Attempt.active = true := by
  rw [cancellation_history, projection, delivery_once]
  simp [fresh, List.find?_eq_none]

def terminals (ns : List Notice) : List Completion :=
  ns.filterMap fun n => match n with | .terminal e => some e | _ => none

theorem project_terminals (c : Cleanup) (prev : Option CancelPoint) (ns : List Notice) :
    completions (project c prev ns) = terminals ns := by
  induction ns generalizing prev with
  | nil => rfl
  | cons n rest ih =>
    cases n with
    | resume a =>
      rw [project]
      split
      · exact ih (some a.point)
      · exact ih prev
    | terminal e => exact congrArg (List.cons e) (ih prev)
    | _ => exact ih prev

def drainedBatch (epoch n : Nat) (ns : List Notice) : Prop :=
  ∀ i, i < n → (epoch, i) ∈ (terminals ns).map Prod.fst

/-- The numeric ABI constant is a parameter. The proof holds for every
value of COMPLETE and every return register, including unknown statuses.
A notice of a resume represents a validated event with the owner returned,
so a cancellation acknowledgement cannot trigger delivery. -/
theorem cleanup_history (epoch n : Nat) (ns : List Notice) (complete status : UInt64)
    (live : (run guards (fresh epoch n) (project cleanup none ns)).owner = .task) :
    ∃ c p, parseCleanup taskSource finishSource = some c ∧ parse source = some p ∧
      let events := project c none ns
      let s := run p (fresh epoch n) events
      let effect := c.recordExit p complete status s.cancelled s.tickets.remaining
      deliveries c none (attempts ns) =
        (((attempts ns).find? Attempt.active).map Attempt.point).toList ∧
      effect = action p s (.exit (status == complete)) ∧
      (effect = .claim ↔ status = complete ∧
        (attempts ns).any Attempt.active = false ∧ drainedBatch epoch n ns) ∧
      (effect = .detach ↔ status ≠ complete ∨
        (attempts ns).any Attempt.active = true ∨ ¬ drainedBatch epoch n ns) := by
  refine ⟨cleanup, guards, cleanup_decoded, decoded, delivery_once _, method_exit _ _ _ live, ?_⟩
  rw [method_exit complete status _ live]
  have sent := delivery_history epoch n ns
  have eqSent := Bool.eq_iff_iff.mpr sent
  have h := exit_history epoch n _ live (status == complete)
  simpa [AllTerminal, project_terminals, drainedBatch, eqSent] using h

-- The payload ranges over the scheduler's entire completion, including its
-- owners. A fresh task has no pending opcode. A parked task has a u32 opcode.
inductive Wake (α : Type) where
  | start | yielded | io (completion : α) | cancelled (interrupted : Wake α)

def Wake.inner : Wake α → Wake α
  | .cancelled w => w.inner
  | w => w

def Wake.wrapped : Wake α → Bool
  | .cancelled _ => true
  | _ => false

def Dispatch.strip (d : Dispatch) (sent : Bool) : Wake α → Bool × Wake α
  | .cancelled w => d.strip d.wrapped w
  | w => (sent, w)

theorem interrupted (w : Wake α) (sent : Bool) :
    dispatch.strip sent w = (sent || w.wrapped, w.inner) := by
  induction w generalizing sent with
  | cancelled w ih =>
    rw [Dispatch.strip, ih]
    simp [dispatch, Wake.wrapped, Wake.inner]
  | _ => simp [Dispatch.strip, Wake.inner, Wake.wrapped]

def Dispatch.route (d : Dispatch) (tags : Operation → UInt32) :
    Option UInt32 → Wake α → Option CancelPoint
  | none, .start => some d.before
  | some op, .yielded =>
    if (op != tags d.yieldTag) == d.yieldRejectsDifferent then none else some d.after
  | some op, .io _ =>
    if (op != tags d.readTag) == d.readRejectsDifferent then none else some d.during
  | _, _ => none

def Dispatch.validate (d : Dispatch) (tags : Operation → UInt32)
    (op : Option UInt32) (event : Wake α) (scope : Bool) : Option Attempt :=
  let (requested, w) := d.strip d.initial event
  (d.route tags op w).map fun point => ⟨requested, scope, point⟩

def Expected (tags : Operation → UInt32) (op : Option UInt32) (w : Wake α)
    (point : CancelPoint) : Prop :=
  match point with
  | .beforeStart => op = none ∧ w = .start
  | .afterYield => op = some (tags .yieldOp) ∧ w = .yielded
  | .duringIo => op = some (tags .readOp) ∧ ∃ data, w = .io data

theorem validates_exactly (tags : Operation → UInt32) (op : Option UInt32) (event : Wake α)
    (scope : Bool) (a : Attempt) :
    dispatch.validate tags op event scope = some a ↔
      a.requested = event.wrapped ∧ a.scope = scope ∧ Expected tags op event.inner a.point := by
  obtain ⟨requested, localScope, point⟩ := a
  rw [Dispatch.validate, interrupted]
  generalize event.inner = w
  cases point <;> cases op <;> cases w <;>
    simp [Dispatch.route, dispatch, Expected] <;> grind

inductive Arrival (α : Type) where
  | resume (op : Option UInt32) (event : Wake α) (scope : Bool)
  | terminal (done : Completion)
  | acknowledge | fault | recover

def Arrival.notice (d : Dispatch) (tags : Operation → UInt32) : Arrival α → Notice
  | .resume op event scope =>
    match d.validate tags op event scope with
    | some a => .resume a
    | none => .fault
  | .terminal done => .terminal done
  | .acknowledge => .acknowledge
  | .fault => .fault
  | .recover => .recover

def Arrival.eligible (tags : Operation → UInt32) : Arrival α → Attempt → Prop
  | .resume op event scope, a =>
    a.requested = event.wrapped ∧ a.scope = scope ∧ Expected tags op event.inner a.point
  | _, _ => False

theorem fault_iff (tags : Operation → UInt32) (op : Option UInt32) (event : Wake α)
    (scope : Bool) :
    Arrival.notice dispatch tags (.resume op event scope) = .fault ↔
      ¬ ∃ point, Expected tags op event.inner point := by
  have accepted : (∃ a, dispatch.validate tags op event scope = some a) ↔
      ∃ point, Expected tags op event.inner point := by
    simp only [validates_exactly]
    exact ⟨fun ⟨a, _, _, good⟩ => ⟨a.point, good⟩,
      fun ⟨p, good⟩ => ⟨⟨event.wrapped, scope, p⟩, rfl, rfl, good⟩⟩
  rw [← accepted]
  cases h : dispatch.validate tags op event scope <;> simp [Arrival.notice, h]

theorem validated_attempts (tags : Operation → UInt32) (history : List (Arrival α)) (a : Attempt) :
    a ∈ attempts (history.map (Arrival.notice dispatch tags)) ↔
      ∃ e ∈ history, e.eligible tags a := by
  simp only [attempts, List.mem_filterMap, List.mem_map]
  constructor
  · rintro ⟨_, ⟨e, member, rfl⟩, found⟩
    refine ⟨e, member, ?_⟩
    cases e <;> simp [Arrival.notice, Arrival.eligible] at *
    rename_i op event scope
    cases h : dispatch.validate tags op event scope <;> simp [h] at found
    subst a
    exact (validates_exactly _ _ _ _ _).mp h
  · rintro ⟨e, member, valid⟩
    refine ⟨_, ⟨e, member, rfl⟩, ?_⟩
    cases e <;> simp [Arrival.notice, Arrival.eligible] at *
    rw [(validates_exactly _ _ _ _ _).mpr valid]

theorem validated_history (tags : Operation → UInt32) (history : List (Arrival α))
    (epoch n : Nat) (complete status : UInt64)
    (live : (run guards (fresh epoch n)
      (project cleanup none (history.map (Arrival.notice dispatch tags)))).owner = .task) :
    ∃ d c p, parseDispatch dispatchSource = some d ∧ parseCleanup taskSource finishSource = some c ∧
      parse source = some p ∧
      let ns := history.map (Arrival.notice d tags)
      let s := run p (fresh epoch n) (project c none ns)
      deliveries c none (attempts ns) = (((attempts ns).find? Attempt.active).map Attempt.point).toList ∧
      (c.recordExit p complete status s.cancelled s.tickets.remaining = .claim ↔
        status = complete ∧ (¬ ∃ e ∈ history, ∃ a, e.eligible tags a ∧ a.active = true) ∧
          drainedBatch epoch n ns) := by
  let ns := history.map (Arrival.notice dispatch tags)
  obtain ⟨c, p, dc, dp, once, _, claim, _⟩ := cleanup_history epoch n ns complete status live
  refine ⟨dispatch, c, p, dispatch_decoded, dc, dp, once, ?_⟩
  have fired : (attempts ns).any Attempt.active = true ↔
      ∃ e ∈ history, ∃ a, e.eligible tags a ∧ a.active = true := by
    rw [List.any_eq_true]
    simp only [ns, validated_attempts]
    grind
  rw [claim, ← fired]
  simp [ns]

end Vesper.FiberLease.Worker

section M3CByteHelpers

private def splitTokens (src : List UInt8) : List String :=
  let chars := src.map fun byte => Char.ofNat byte.toNat
  (chars.splitOnP Char.isWhitespace).filterMap
    fun word => if word.isEmpty then none else some (String.ofList word)

private def containsSublist [BEq α] (haystack needle : List α) : Bool :=
  match needle with
  | [] => true
  | _ =>
    let rec go : List α → Bool
      | [] => false
      | x :: xs =>
        if (x :: xs).take needle.length == needle then true else go xs
    go haystack

namespace Vesper.FiberLease.IocpGuard

/-! The Windows driver's stale-completion guard, read from
    `packages/vesper-pulse/src-windows/iocp_packet.ves`, and the sites of
    `iocp_driver.ves` that use it: the check in `complete`, the key of each
    posted packet and the key a handle is bound with. -/

def packetSource : List UInt8 :=
  ves_bytes "../packages/vesper-pulse/src-windows/iocp_packet.ves"
    "pub const KEY_KERNEL" "key == iocp_posted_key(id)"

def completeSource : List UInt8 :=
  ves_bytes "../packages/vesper-pulse/src-windows/iocp_driver.ves"
    "fn complete(" "if r.state == STATE_SOCKET {"

def postSource : List UInt8 :=
  ves_bytes "../packages/vesper-pulse/src-windows/iocp_driver.ves" "fn post(" "if rc == 0"

def offloadSource : List UInt8 :=
  ves_bytes "../packages/vesper-pulse/src-windows/iocp_driver.ves"
    "fn offload(inout" "Result::Ok(index)"

def workerSource : List UInt8 :=
  ves_bytes "../packages/vesper-pulse/src-windows/iocp_driver.ves"
    "fn offload_entry(" "fn idle_offloader("

def bindSource : List UInt8 :=
  ves_bytes "../packages/vesper-pulse/src-windows/iocp_driver.ves"
    "fn bind_locked(" "fn release_binding("

structure GuardSpec where
  keyKernel : UInt64
  postedShift : UInt64
  kernelWaits : Bool
  postedWaits : Bool
  dropsUnmatched : Bool
  postsIdKey : Bool
  bindsKernelKey : Bool
  deriving DecidableEq

def parseGuard (packet complete post offload worker bind : List String) : Option GuardSpec := do
  let keyKernel ←
    if containsSublist packet ["pub", "const", "KEY_KERNEL:", "u64", "=", "1;"] then some 1
    else none
  let postedShift ←
    if containsSublist packet ["const", "KEY_POSTED_SHIFT:", "u32", "=", "1;"] then some 1
    else if containsSublist packet ["const", "KEY_POSTED_SHIFT:", "u32", "=", "0;"] then some 0
    else none
  guard (containsSublist packet ["fn", "iocp_posted_key(id:", "u64)", "->", "u64", "{",
    "id", "<<", "KEY_POSTED_SHIFT", "}"])
  let kernelWaits := containsSublist packet ["if", "expects_kernel", "{",
    "key", "==", "KEY_KERNEL", "&&", "!still_pending", "}"]
  let postedWaits := containsSublist packet ["else", "{", "key", "==", "iocp_posted_key(id)"]
  let dropsUnmatched :=
    containsSublist complete ["let", "i", "=", "index_of_block(in", "d,", "block);"] &&
    containsSublist complete ["let", "expects_kernel", "=", "r.state", "==", "STATE_KERNEL", "||",
      "r.state", "==", "STATE_SOCKET;"] &&
    containsSublist complete ["let", "still_pending", "=", "r.state", "==", "STATE_KERNEL", "&&",
      "read_word(r.block)", "==", "STATUS_PENDING;"] &&
    containsSublist complete ["if", "!iocp_packet_matches(key,", "expects_kernel,", "r.id.bits,",
      "still_pending)", "{", "return", "0;", "}"]
  let postsIdKey :=
    containsSublist post ["let", "key", "=", "iocp_posted_key(id.bits);"] &&
    containsSublist offload ["write_word(o.job", "+%", "JOB_KEY,", "iocp_posted_key(r.id.bits));"] &&
    containsSublist worker ["let", "key", "=", "read_word(job", "+%", "JOB_KEY);", "let", "_", "=",
      "PulseSys::PostQueuedCompletionStatus(port,", "0,", "key,", "overlapped);"]
  let bindsKernelKey := containsSublist bind
    ["PulseSys::CreateIoCompletionPort(file,", "d.port,", "KEY_KERNEL,", "0);"]
  return ⟨keyKernel, postedShift, kernelWaits, postedWaits, dropsUnmatched, postsIdKey,
    bindsKernelKey⟩

def expectedGuard : GuardSpec := ⟨1, 1, true, true, true, true, true⟩

def parseDriver (packet : List String) : Option GuardSpec :=
  parseGuard packet (splitTokens completeSource) (splitTokens postSource)
    (splitTokens offloadSource) (splitTokens workerSource) (splitTokens bindSource)

theorem iocp_guard_decoded : parseDriver (splitTokens packetSource) = some expectedGuard := by
  decide +kernel

-- Mutation controls: a kernel packet accepted while its operation is pending,
-- and a posted key that equals the kernel's for request zero.
theorem iocp_guard_mutation_rejected :
    parseDriver ((splitTokens packetSource).replace "!still_pending" "still_pending") ≠
      some expectedGuard := by
  decide +kernel

theorem iocp_guard_shift_rejected :
    parseDriver ((splitTokens packetSource).map fun word => if word == "1;" then "0;" else word) ≠
      some expectedGuard := by
  decide +kernel

def keyKernel : UInt64 := expectedGuard.keyKernel

-- The ids whose posted keys are distinct.
def maxRequestId : Nat := 2 ^ 63 - 1

def postedKey (id : UInt64) : UInt64 := id <<< expectedGuard.postedShift

def packetMatches (key : UInt64) (expectsKernel : Bool) (id : UInt64) (stillPending : Bool) :
    Bool :=
  if expectsKernel then key == keyKernel && !stillPending else key == postedKey id

theorem iocp_posted_key_toNat (id : UInt64) : (postedKey id).toNat = id.toNat * 2 % 2 ^ 64 := by
  simp [postedKey, expectedGuard, UInt64.toNat_shiftLeft, Nat.shiftLeft_eq]

theorem iocp_key_kind_disjoint (id : UInt64) : postedKey id ≠ keyKernel := by
  intro h
  have same := congrArg UInt64.toNat h
  have one : keyKernel.toNat = 1 := by decide
  rw [iocp_posted_key_toNat, one] at same
  omega

theorem iocp_posted_key_injective (a b : UInt64)
    (ha : a.toNat ≤ maxRequestId) (hb : b.toNat ≤ maxRequestId) :
    postedKey a = postedKey b → a = b := by
  intro h
  have same := congrArg UInt64.toNat h
  rw [iocp_posted_key_toNat, iocp_posted_key_toNat] at same
  unfold maxRequestId at ha hb
  exact UInt64.toNat_inj.mp (by omega)

theorem iocp_valid_packet_iff (key : UInt64) (expectsKernel : Bool) (id : UInt64)
    (stillPending : Bool) :
    packetMatches key expectsKernel id stillPending = true ↔
      (if expectsKernel then key = keyKernel ∧ stillPending = false else key = postedKey id) := by
  cases expectsKernel <;> simp [packetMatches]

-- A packet posted for an older request never completes the request that now
-- has its block.
theorem iocp_stale_completion_rejected (oldId newId : UInt64) (expectsKernel stillPending : Bool)
    (hNe : oldId ≠ newId) (hOld : oldId.toNat ≤ maxRequestId) (hNew : newId.toNat ≤ maxRequestId) :
    packetMatches (postedKey oldId) expectsKernel newId stillPending = false := by
  cases expectsKernel
  · simp only [packetMatches, Bool.false_eq_true, ↓reduceIte, beq_eq_false_iff_ne]
    exact fun same => hNe (iocp_posted_key_injective oldId newId hOld hNew same)
  · have other : (postedKey oldId == keyKernel) = false :=
      beq_eq_false_iff_ne.mpr (iocp_key_kind_disjoint oldId)
    simp [packetMatches, other]

-- A kernel packet never completes a request whose operation is still in flight.
theorem iocp_pending_kernel_packet_rejected (id : UInt64) :
    packetMatches keyKernel true id true = false := by
  simp [packetMatches]

structure LiveSlot where
  ovAddr : Nat
  id : UInt64
  expectsKernel : Bool
  stillPending : Bool
  deriving DecidableEq

-- What `complete` does with a packet at a block: the request it completes and
-- the requests left, or `none` when the packet is dropped.
def processPacket (table : List LiveSlot) (ovAddr : Nat) (key : UInt64) :
    Option (UInt64 × List LiveSlot) :=
  match table.find? (fun s => s.ovAddr == ovAddr) with
  | none => none
  | some entry =>
    if packetMatches key entry.expectsKernel entry.id entry.stillPending then
      some (entry.id, table.filter (fun s => s.ovAddr != ovAddr))
    else
      none

-- Windows also queues a kernel packet for a read that fails at once with
-- `ERROR_MORE_DATA`, a result the driver posts itself. This assumes, without
-- proving it, the port's order: the kernel queues its packet during the
-- `ReadFile` call, before the driver posts, so it is dequeued while the request
-- it was issued for is still the one at the block.
theorem iocp_early_kernel_packet_dropped (table : List LiveSlot) (ovAddr : Nat) (id : UInt64)
    (stillPending : Bool)
    (hEntry : table.find? (fun s => s.ovAddr == ovAddr) =
      some ⟨ovAddr, id, false, stillPending⟩) :
    processPacket table ovAddr keyKernel = none := by
  have other : (keyKernel == postedKey id) = false :=
    beq_eq_false_iff_ne.mpr (iocp_key_kind_disjoint id).symm
  simp [processPacket, hEntry, packetMatches, other]

theorem iocp_reused_slot_preserves_live_entry (table : List LiveSlot)
    (ovAddr : Nat) (oldId newId : UInt64) (expectsKernel stillPending : Bool)
    (hEntry : table.find? (fun s => s.ovAddr == ovAddr) =
      some ⟨ovAddr, newId, expectsKernel, stillPending⟩)
    (hNe : oldId ≠ newId) (hOld : oldId.toNat ≤ maxRequestId) (hNew : newId.toNat ≤ maxRequestId) :
    processPacket table ovAddr (postedKey oldId) = none := by
  simp [processPacket, hEntry,
    iocp_stale_completion_rejected oldId newId expectsKernel stillPending hNe hOld hNew]

end Vesper.FiberLease.IocpGuard

namespace Vesper.FiberLease.SchedulerBridge

/-! Scheduler arrival and ownership-preservation bridge decoded directly from
    the runtime's `runtime.ves`. -/

def schedulerSource : List UInt8 :=
  ves_bytes "../packages/vesper-pulse-native/src/runtime.ves"
    "fn add_task(" "/// Schedule a created fiber with the file"
  ++ [(10 : UInt8)] ++ ves_bytes "../packages/vesper-pulse-native/src/runtime.ves"
    "fn exited(" "/// Act on what a start"
  ++ [(10 : UInt8)] ++ ves_bytes "../packages/vesper-pulse-native/src/runtime.ves"
    "fn step[" "/// Answer a read's completion."
  ++ [(10 : UInt8)] ++ ves_bytes "../packages/vesper-pulse-native/src/runtime.ves"
    "fn enqueue(" "/// Run one compensation step"
  ++ [(10 : UInt8)] ++ ves_bytes "../packages/vesper-pulse-native/src/runtime.ves"
    "pub fn runtime_cancel[" "/// Poll the driver, resume"
  ++ [(10 : UInt8)] ++ ves_bytes "../packages/vesper-pulse-native/src/runtime.ves"
    "pub fn runtime_tick[" "pub fn runtime_is_cancelled("

structure SchedulerSpec where
  spawnCallsQueue : Bool
  cancelCancelsReadyAndDriver : Bool
  enqueuePushesIo : Bool
  pollErrorEnqueuesCompleted : Bool
  yieldReenqueues : Bool
  submitErrReenqueuesIo : Bool
  completeRecords : Bool
  failedRecords : Bool
  deriving DecidableEq

def parseScheduler (src : List UInt8) : Option SchedulerSpec := do
  let t := splitTokens src
  let spawnCallsQueue :=
    containsSublist t
      ["rt.ready.push(Event", "{", "task,", "kind:", "EVENT_START,", "cancelled:", "false,",
        "errno:", "0,", "start:", "0,", "len:", "0", "});"]
  let cancelCancelsReadyAndDriver :=
    containsSublist t
      ["for", "i", "in", "rt.ready_head..rt.ready.len()", "{", "match", "rt.ready.try_get(i)", "{",
        "Option::Some(queued)", "=>", "{", "let", "mut", "wrapped", "=", "queued;",
        "wrapped.cancelled", "=", "true;", "let", "_", "=", "rt.ready.try_set(i,", "wrapped);",
        "}"] &&
    containsSublist t
      ["let", "errno", "=", "driver.cancel_all();"]
  let enqueuePushesIo :=
    containsSublist t
      ["rt.ready.push(Event", "{", "task:", "item.task,", "kind:", "EVENT_IO,", "cancelled:",
        "false,", "errno:", "item.errno,", "start,", "len:", "item.len,", "});"]
  let pollErrorEnqueuesCompleted :=
    containsSublist t
      ["let", "errno", "=", "driver.poll(block,", "inout", "done);", "enqueue(inout", "rt,", "in",
        "done);", "let", "mut", "ran", "=", "false;", "if", "errno", "==", "0", "{", "match",
        "pop_ready(inout", "rt)", "{", "Option::Some(event)", "=>", "{", "resume_task(inout",
        "rt,", "inout", "driver,", "event);"] &&
    containsSublist t
      ["if", "errno", "!=", "0", "{", "Result::Err(errno)", "}"]
  let yieldReenqueues :=
    containsSublist t
      ["if", "op", "==", "OP_YIELD", "{", "rt.ready.push(Event", "{", "task,", "kind:",
        "EVENT_YIELD,", "cancelled:", "false,", "errno:", "0,", "start:", "0,", "len:", "0,",
        "});", "return;", "}"]
  let submitErrReenqueuesIo :=
    containsSublist t
      ["if", "refused", "!=", "0", "{", "rt.ready.push(Event", "{", "task,", "kind:", "EVENT_IO,",
        "cancelled:", "false,", "errno:", "refused,", "start:", "0,", "len:", "0,", "});", "}"]
  let completeRecords :=
    containsSublist t
      ["if", "exit_completes(status,", "ended.typed_failures)", "{", "keep_completion(inout",
        "rt,", "fiber,", "status,", "result);"]
  let failedRecords :=
    containsSublist t
      ["}", "else", "if", "status", "==", "EXIT_FAILED", "{", "record_failure(inout", "rt,",
        "ended.fiber_id,", "FAILURE_EXIT,", "result,", "false);"]
  return ⟨spawnCallsQueue, cancelCancelsReadyAndDriver, enqueuePushesIo,
          pollErrorEnqueuesCompleted, yieldReenqueues, submitErrReenqueuesIo,
          completeRecords, failedRecords⟩

def expectedScheduler : SchedulerSpec :=
  ⟨true, true, true, true, true, true, true, true⟩

theorem scheduler_decoded : parseScheduler schedulerSource = some expectedScheduler := by
  decide +kernel

theorem scheduler_mutation_rejected :
    parseScheduler ("fn add_task() {}".toUTF8.data.toList) ≠
      some expectedScheduler := by
  decide +kernel

structure TaskOwner where
  fiberId : Nat
  scopeId : Nat
  pendingOp : Option UInt32
  deriving DecidableEq

inductive SchedEvent where
  | start
  | yielded
  | io (fileId bufId : Nat) (ok : Bool)
  deriving DecidableEq

structure IoReq where
  task : TaskOwner
  fileId : Nat
  bufId : Nat
  deriving DecidableEq

structure FinishedIo where
  req : IoReq
  ok : Bool
  deriving DecidableEq

inductive StepOut where
  | complete (fiberId : Nat)
  | failed (fiberId : Nat)
  | yield (next : TaskOwner)
  | io (req : IoReq)
  deriving DecidableEq

structure SchedState where
  ready : List (TaskOwner × SchedEvent)
  inFlight : List IoReq
  completed : List Nat
  failures : List Nat
  deriving DecidableEq

def enqueueFinished (ready : List (TaskOwner × SchedEvent)) (done : List FinishedIo) :
    List (TaskOwner × SchedEvent) :=
  ready ++ done.map fun f => (f.req.task, .io f.req.fileId f.req.bufId f.ok)

def schedTick (st : SchedState) (pollOk : Bool) (harvested : List FinishedIo)
    (resumeFn : TaskOwner → SchedEvent → StepOut) (submitOk : Bool) : SchedState :=
  let ready1 := enqueueFinished st.ready harvested
  if !pollOk then
    { st with ready := ready1 }
  else
    match ready1 with
    | [] => { st with ready := [] }
    | (task, ev) :: rest =>
      match resumeFn task ev with
      | .complete out => { st with ready := rest, completed := st.completed ++ [out] }
      | .failed err => { st with ready := rest, failures := st.failures ++ [err] }
      | .yield next => { st with ready := rest ++ [(next, .yielded)] }
      | .io req =>
        if submitOk then
          { st with ready := rest, inFlight := st.inFlight ++ [req] }
        else
          { st with ready := enqueueFinished rest [⟨req, false⟩] }

def InStep (tags : FiberLease.Worker.Operation → UInt32) (item : TaskOwner × SchedEvent) : Prop :=
  match item.2 with
  | .start => item.1.pendingOp = none
  | .yielded => item.1.pendingOp = some (tags .yieldOp)
  | .io _ _ _ => item.1.pendingOp = some (tags .readOp)

def StepRespectsOp (tags : FiberLease.Worker.Operation → UInt32)
    (resumeFn : TaskOwner → SchedEvent → StepOut) : Prop :=
  ∀ task ev,
    match resumeFn task ev with
    | .yield next => next.fiberId = task.fiberId ∧ next.scopeId = task.scopeId ∧
        next.pendingOp = some (tags .yieldOp)
    | .io req => req.task.fiberId = task.fiberId ∧ req.task.scopeId = task.scopeId ∧
        req.task.pendingOp = some (tags .readOp)
    | .complete _ | .failed _ => True

def toWake : SchedEvent → FiberLease.Worker.Wake (Nat × Nat × Bool)
  | .start => .start
  | .yielded => .yielded
  | .io f b ok => .io (f, b, ok)

theorem scheduler_tick_preserves_owners (st : SchedState) (pollOk : Bool)
    (harvested : List FinishedIo) (resumeFn : TaskOwner → SchedEvent → StepOut) (submitOk : Bool) :
    let st' := schedTick st pollOk harvested resumeFn submitOk
    (pollOk = false →
      st'.ready = enqueueFinished st.ready harvested ∧ st'.inFlight = st.inFlight) ∧
    (pollOk = true →
      ∀ task ev rest, enqueueFinished st.ready harvested = (task, ev) :: rest →
        match resumeFn task ev with
        | .yield next => st'.ready = rest ++ [(next, .yielded)] ∧ st'.inFlight = st.inFlight
        | .io req =>
          (submitOk = true → st'.ready = rest ∧ st'.inFlight = st.inFlight ++ [req]) ∧
          (submitOk = false → st'.ready = rest ++ [(req.task, .io req.fileId req.bufId false)] ∧
            st'.inFlight = st.inFlight)
        | .complete out => st'.ready = rest ∧ st'.completed = st.completed ++ [out]
        | .failed err => st'.ready = rest ∧ st'.failures = st.failures ++ [err]) := by
  refine ⟨?_, ?_⟩
  · intro hFalse
    simp [schedTick, hFalse]
  · intro hTrue task ev rest hHead
    simp only [schedTick, hTrue, Bool.not_true, Bool.false_eq_true, ↓reduceIte, hHead]
    cases hStep : resumeFn task ev with
    | complete out => simp
    | failed err => simp
    | yield next => simp
    | io req =>
      cases submitOk <;> simp [enqueueFinished]

theorem scheduler_arrival_supplies_pending_scope_owner
    (tags : FiberLease.Worker.Operation → UInt32)
    (st : SchedState) (pollOk : Bool) (harvested : List FinishedIo)
    (resumeFn : TaskOwner → SchedEvent → StepOut) (submitOk : Bool)
    (hReady : ∀ x ∈ st.ready, InStep tags x)
    (hHarv : ∀ f ∈ harvested, f.req.task.pendingOp = some (tags .readOp))
    (hStep : StepRespectsOp tags resumeFn) :
    let st' := schedTick st pollOk harvested resumeFn submitOk
    (∀ x ∈ st'.ready, InStep tags x) ∧
    (∀ x ∈ st'.ready, ∃ point, FiberLease.Worker.Expected tags x.1.pendingOp (toWake x.2) point) := by
  have hEnq : ∀ x ∈ enqueueFinished st.ready harvested, InStep tags x := by
    intro x hx
    simp only [enqueueFinished, List.mem_append, List.mem_map] at hx
    rcases hx with hx | ⟨f, hf, rfl⟩
    · exact hReady x hx
    · exact hHarv f hf
  have hPres : ∀ x ∈ (schedTick st pollOk harvested resumeFn submitOk).ready, InStep tags x := by
    intro x hx
    unfold schedTick at hx
    cases pollOk
    · simp only [Bool.not_false, ↓reduceIte] at hx
      exact hEnq x hx
    · simp only [Bool.not_true, Bool.false_eq_true, ↓reduceIte] at hx
      cases hList : enqueueFinished st.ready harvested with
      | nil => simp [hList] at hx
      | cons head tail =>
        obtain ⟨task, ev⟩ := head
        rw [hList] at hx
        have hTail : ∀ y ∈ tail, InStep tags y := fun y hy => hEnq y (by rw [hList]; exact List.mem_cons_of_mem _ hy)
        dsimp only at hx
        have hRes := hStep task ev
        cases hR : resumeFn task ev <;> rw [hR] at hx hRes
        · exact hTail x hx
        · exact hTail x hx
        · simp only [List.mem_append, List.mem_singleton] at hx
          rcases hx with hx | rfl
          · exact hTail x hx
          · exact hRes.2.2
        · rename_i req
          cases submitOk
          · simp only [Bool.false_eq_true, ↓reduceIte, enqueueFinished, List.map,
                       List.mem_append, List.mem_singleton] at hx
            rcases hx with hx | rfl
            · exact hTail x hx
            · exact hRes.2.2
          · simp only [↓reduceIte] at hx
            exact hTail x hx
  refine ⟨hPres, ?_⟩
  intro x hx
  have hIn := hPres x hx
  cases hEv : x.2 with
  | start =>
    rw [InStep, hEv] at hIn
    exact ⟨.beforeStart, hIn, rfl⟩
  | yielded =>
    rw [InStep, hEv] at hIn
    exact ⟨.afterYield, hIn, rfl⟩
  | io f b ok =>
    rw [InStep, hEv] at hIn
    exact ⟨.duringIo, hIn, ⟨(f, b, ok), rfl⟩⟩

end Vesper.FiberLease.SchedulerBridge

namespace Vesper.FiberLease.EscrowRuntime

/-! Escrow pool cell disjointness (`escrow.ves`) and runtime cancellation /
    drain completeness (`runtime.ves`). -/

def escrowPoolSource : List UInt8 :=
  ves_bytes "../packages/vesper-pulse-native/src/escrow.ves"
    "fn stride_of(" "/// Admit a worker's pool"
  ++ [(10 : UInt8)] ++ ves_bytes "../packages/vesper-pulse-native/src/escrow.ves"
    "fn payload_start(" "fn payload_write("
  ++ [(10 : UInt8)] ++ ves_bytes "../packages/vesper-pulse-native/src/escrow.ves"
    "pub fn escrow_claim(" "fn ring_push("
  ++ [(10 : UInt8)] ++ ves_bytes "../packages/vesper-pulse-native/src/escrow.ves"
    "pub fn escrow_detach(" "/// A fiber's return."
  ++ [(10 : UInt8)] ++ ves_bytes "../packages/vesper-pulse-native/src/escrow.ves"
    "pub fn escrow_reap_done(" "pub fn escrow_reap_cell("

def nativeRuntimeSource : List UInt8 :=
  ves_bytes "../packages/vesper-pulse-native/src/runtime.ves"
    "pub fn runtime_cancel[" "/// [`runtime_cancel`] then [`runtime_drain`]."

structure EscrowPoolSpec where
  rejectsZeroOrOverLimit : Bool
  computesCacheStride : Bool
  computesLineCount : Bool
  computesFirstLine : Bool
  checksOwnerOnClaim : Bool
  checksOwnerOnDetach : Bool
  rotatesPendingInFinishPoll : Bool
  deriving DecidableEq

def parseEscrowPool (src : List UInt8) : Option EscrowPoolSpec := do
  let t := splitTokens src
  let rejectsZeroOrOverLimit :=
    containsSublist t ["if", "bytes", "==", "0", "||", "fibers", "==", "0", "||", "max_tickets",
      "==", "0", "{", "return", "Option::None;"] &&
    containsSublist t ["if", "payload", ">", "limit", "{", "return", "Option::None;"]
  let computesCacheStride :=
    containsSublist t ["Option::Some((bytes", "+%", "(CACHE_LINE_BYTES", "-%", "1))", "/",
      "CACHE_LINE_BYTES", "*%", "CACHE_LINE_BYTES)"]
  let computesLineCount :=
    containsSublist t ["match", "product(stride,", "fibers)", "{", "Option::Some(total)", "=>",
      "Option::Some((stride,", "total)),"]
  let computesFirstLine :=
    containsSublist t ["->", "u64", "{", "cell", "*%", "pool.stride", "}"]
  let checksOwnerOnClaim :=
    containsSublist t ["sink", "lease:", "Lease)", "->", "Option[Lease]", "eff",
      "[Fail[RuntimeError]]", "{", "if", "lease.pool", "!=", "pool.id", "{",
      "Fail::raise(RuntimeError::IndexOutOfBounds);"]
  let checksOwnerOnDetach :=
    containsSublist t ["pub", "fn", "escrow_detach(inout", "pool.{id,", "ring,",
      "ring_head,", "ring_len}:", "EscrowPool,", "sink", "lease:", "Lease)", "eff",
      "[Fail[RuntimeError]]", "{", "if", "lease.pool", "!=", "pool.id", "{",
      "Fail::raise(RuntimeError::IndexOutOfBounds);", "}", "ring_push(inout", "pool,",
      "lease.cell);", "}"]
  let rotatesPendingInFinishPoll :=
    containsSublist t ["if", "done", "{", "pool.free.push(reap.cell);", "}", "else", "{",
      "ring_push(inout", "pool,", "reap.cell);", "}"]
  return ⟨rejectsZeroOrOverLimit, computesCacheStride, computesLineCount,
          computesFirstLine, checksOwnerOnClaim, checksOwnerOnDetach,
          rotatesPendingInFinishPoll⟩

def expectedEscrowPool : EscrowPoolSpec :=
  ⟨true, true, true, true, true, true, true⟩

theorem escrow_pool_decoded : parseEscrowPool escrowPoolSource = some expectedEscrowPool := by
  decide +kernel

theorem escrow_pool_mutation_rejected :
    parseEscrowPool ("fn slab_shape() { let stride = bytes; }".toUTF8.data.toList) ≠
      some expectedEscrowPool := by
  decide +kernel

structure NativeRuntimeSpec where
  reattachesEscrowOnTakeRetained : Bool
  cancelSetsScopeCancelled : Bool
  cancelGuardsDriverCancelOnce : Bool
  drainLoopsUntilIdleAndReapersZero : Bool
  drainRejectsDropped : Bool
  drainRejectsRetained : Bool
  drainRejectsLive : Bool
  deriving DecidableEq

def parseNativeRuntime (src : List UInt8) : Option NativeRuntimeSpec := do
  let t := splitTokens src
  let reattachesEscrowOnTakeRetained :=
    containsSublist t ["if", "owner.leased", "{", "owner.bound", "=", "true;",
      "set_task(inout", "rt,", "task,", "owner);", "}"]
  let cancelSetsScopeCancelled :=
    containsSublist t ["rt.cancelled", "=", "true;", "if", "rt.driver_cancelled", "{",
      "return", "0;", "}"]
  let cancelGuardsDriverCancelOnce :=
    containsSublist t ["let", "errno", "=", "driver.cancel_all();", "if", "errno", "==", "0",
      "{", "rt.driver_cancelled", "=", "true;", "}"]
  let drainLoopsUntilIdleAndReapersZero :=
    containsSublist t ["loop", "{", "if", "ready_is_empty(in", "rt)", "&&", "driver.pending()",
      "==", "0", "&&", "runtime_pending_reapers(in", "rt)", "==", "0", "{", "break;", "}"]
  let drainRejectsDropped :=
    containsSublist t ["if", "!rt.dropped.is_empty()", "{", "let", "mut", "lost", "=",
      "ChunkSeq::new[u64]();", "lost.extend(in", "rt.dropped.as_slice());", "return",
      "incomplete(INCOMPLETE_LOST,", "0,", "sink", "lost);", "}"]
  let drainRejectsRetained :=
    containsSublist t ["if", "!rt.retained.is_empty()", "{"] &&
    containsSublist t ["return", "incomplete(INCOMPLETE_RETAINED,", "0,", "sink", "held);", "}"]
  let drainRejectsLive :=
    containsSublist t ["if", "!live.is_empty()", "{", "return",
      "incomplete(INCOMPLETE_STALLED,", "0,", "sink", "live);", "}"]
  return ⟨reattachesEscrowOnTakeRetained, cancelSetsScopeCancelled,
          cancelGuardsDriverCancelOnce, drainLoopsUntilIdleAndReapersZero,
          drainRejectsDropped, drainRejectsRetained, drainRejectsLive⟩

def expectedNativeRuntime : NativeRuntimeSpec :=
  ⟨true, true, true, true, true, true, true⟩

theorem native_runtime_decoded :
    parseNativeRuntime nativeRuntimeSource = some expectedNativeRuntime := by
  decide +kernel

theorem native_runtime_mutation_rejected :
    parseNativeRuntime ("pub fn runtime_cancel() { driver.cancel_all(); }".toUTF8.data.toList) ≠
      some expectedNativeRuntime := by
  decide +kernel

def cacheLineBytes : Nat := 64

def cellStride (bytes : Nat) : Nat :=
  ((bytes + cacheLineBytes - 1) / cacheLineBytes) * cacheLineBytes

def cellFirstLine (bytes index : Nat) : Nat :=
  index * (cellStride bytes / cacheLineBytes)

def slabLineCount (bytes fibers : Nat) : Nat :=
  (cellStride bytes * fibers) / cacheLineBytes

theorem escrow_cells_disjoint (bytes fibers : Nat) (hBytes : 0 < bytes) :
    let stride := cellStride bytes
    cacheLineBytes ∣ stride ∧
    bytes ≤ stride ∧
    (∀ i, i < fibers →
      cellFirstLine bytes i * cacheLineBytes + bytes ≤ slabLineCount bytes fibers * cacheLineBytes) ∧
    (∀ i j, i < fibers → j < fibers → i ≠ j →
      cellFirstLine bytes i * cacheLineBytes + bytes ≤ cellFirstLine bytes j * cacheLineBytes ∨
      cellFirstLine bytes j * cacheLineBytes + bytes ≤ cellFirstLine bytes i * cacheLineBytes) := by
  have hMod : (bytes + cacheLineBytes - 1) % cacheLineBytes < cacheLineBytes :=
    Nat.mod_lt _ (by decide)
  have hDiv : (bytes + cacheLineBytes - 1) / cacheLineBytes * cacheLineBytes +
      (bytes + cacheLineBytes - 1) % cacheLineBytes = bytes + cacheLineBytes - 1 := by
    have hc := Nat.mul_comm cacheLineBytes ((bytes + cacheLineBytes - 1) / cacheLineBytes)
    have := Nat.div_add_mod (bytes + cacheLineBytes - 1) cacheLineBytes
    omega
  have hGe : bytes ≤ cellStride bytes := by
    unfold cellStride cacheLineBytes at *; omega
  have hDvd : cacheLineBytes ∣ cellStride bytes := by
    unfold cellStride; exact Nat.dvd_mul_left cacheLineBytes _
  have hStrideDiv : cellStride bytes / cacheLineBytes * cacheLineBytes = cellStride bytes :=
    Nat.div_mul_cancel hDvd
  have hFirstByte : ∀ k, cellFirstLine bytes k * cacheLineBytes = k * cellStride bytes := by
    intro k
    unfold cellFirstLine
    rw [Nat.mul_assoc, hStrideDiv]
  have hSlabDvd : cacheLineBytes ∣ cellStride bytes * fibers := Nat.dvd_mul_right_of_dvd hDvd fibers
  have hSlabByte : slabLineCount bytes fibers * cacheLineBytes = cellStride bytes * fibers := by
    unfold slabLineCount
    exact Nat.div_mul_cancel hSlabDvd
  refine ⟨hDvd, hGe, ?_, ?_⟩
  · intro i hi
    rw [hFirstByte i, hSlabByte]
    have hStep : (i + 1) * cellStride bytes ≤ fibers * cellStride bytes :=
      Nat.mul_le_mul_right _ hi
    rw [Nat.add_mul, Nat.one_mul] at hStep
    rw [Nat.mul_comm (cellStride bytes) fibers]
    omega
  · intro i j _ _ hNe
    rw [hFirstByte i, hFirstByte j]
    rcases Nat.lt_or_gt_of_ne hNe with hLt | hGt
    · left
      have hStep : (i + 1) * cellStride bytes ≤ j * cellStride bytes :=
        Nat.mul_le_mul_right _ hLt
      rw [Nat.add_mul, Nat.one_mul] at hStep
      omega
    · right
      have hStep : (j + 1) * cellStride bytes ≤ i * cellStride bytes :=
        Nat.mul_le_mul_right _ hGt
      rw [Nat.add_mul, Nat.one_mul] at hStep
      omega

structure CancelState where
  scopeCancelled : Bool
  driverCancelled : Bool
  driverCancels : Nat
  deriving DecidableEq

def runtimeCancelStep (s : CancelState) (driverOk : Bool) : CancelState × Bool :=
  let s1 := { s with scopeCancelled := true }
  if !s1.driverCancelled then
    if driverOk then
      ({ s1 with driverCancelled := true, driverCancels := s1.driverCancels + 1 }, true)
    else
      (s1, false)
  else
    (s1, true)

def runtimeCancelN (n : Nat) (s : CancelState) : CancelState :=
  match n with
  | 0 => s
  | k + 1 => runtimeCancelN k (runtimeCancelStep s true).1

theorem runtime_cancel_idempotent (s : CancelState) (n : Nat) (hn : 0 < n) :
    let out := runtimeCancelN n s
    out.scopeCancelled = true ∧
    out.driverCancelled = true ∧
    out.driverCancels = s.driverCancels + (if s.driverCancelled then 0 else 1) := by
  have hAfter : ∀ k (t : CancelState), t.scopeCancelled = true → t.driverCancelled = true →
      runtimeCancelN k t = t := by
    intro k
    induction k with
    | zero => intro t _ _; rfl
    | succ k ih =>
      intro t hSc hDr
      simp only [runtimeCancelN, runtimeCancelStep, hDr, Bool.not_true, Bool.false_eq_true, ↓reduceIte]
      have hEq : ({ scopeCancelled := true, driverCancelled := true, driverCancels := t.driverCancels } : CancelState) = t := by
        cases t; simp at hSc hDr; simp [hSc, hDr]
      rw [hEq]
      exact ih t hSc hDr
  cases n with
  | zero => omega
  | succ k =>
    simp only [runtimeCancelN, runtimeCancelStep]
    cases hDr : s.driverCancelled
    · simp only [Bool.not_false, ↓reduceIte]
      rw [hAfter k _ rfl rfl]
      simp
    · simp only [Bool.not_true, Bool.false_eq_true, ↓reduceIte]
      rw [hAfter k { scopeCancelled := true, driverCancelled := true, driverCancels := s.driverCancels } rfl rfl]
      simp

structure DrainSnapshot where
  schedulerIdle : Bool
  pendingReapers : Nat
  dropped : List Nat
  retained : List Nat
  live : List Nat
  deriving DecidableEq

def drainAccepts (snap : DrainSnapshot) : Bool :=
  snap.schedulerIdle && (snap.pendingReapers == 0) &&
    snap.dropped.isEmpty && snap.retained.isEmpty && snap.live.isEmpty

end Vesper.FiberLease.EscrowRuntime

end M3CByteHelpers

namespace Vesper.FiberLease.EdgeCorrespondence

/-- Lexical task exit edges covered by scheduler arrival accounting. -/
inductive EdgeKind where
  | normalReturn
  | failAbort
  | cancelAbort
  deriving DecidableEq

/-- A scheduler arrival tagged with its pending I/O operation ID, enclosing
lexical scope ID, monotonic lease epoch, and linear owner disposition. -/
structure EdgeArrival where
  edge : EdgeKind
  opId : Nat
  scopeId : Nat
  epoch : Nat
  ownerTransferred : Bool
  terminal : Bool
  deriving DecidableEq

def matchesExpected (expectedOp expectedScope expectedEpoch : Nat) (a : EdgeArrival) : Bool :=
  decide (a.opId = expectedOp) && decide (a.scopeId = expectedScope) &&
    decide (a.epoch = expectedEpoch) && a.ownerTransferred && a.terminal

/-- Single-delivery admission over a batch of arrivals: accepts only the first
matching terminal arrival and rejects stale epochs, wrong ops/scopes, or duplicates. -/
def admitFirst (expectedOp expectedScope expectedEpoch : Nat) :
    List EdgeArrival → Option EdgeArrival
  | [] => none
  | a :: rest =>
      if matchesExpected expectedOp expectedScope expectedEpoch a then some a
      else admitFirst expectedOp expectedScope expectedEpoch rest

theorem edge_arrival_sound (expectedOp expectedScope expectedEpoch : Nat)
    (arrivals : List EdgeArrival) (chosen : EdgeArrival)
    (h : admitFirst expectedOp expectedScope expectedEpoch arrivals = some chosen) :
    chosen ∈ arrivals ∧
    chosen.opId = expectedOp ∧
    chosen.scopeId = expectedScope ∧
    chosen.epoch = expectedEpoch ∧
    chosen.ownerTransferred = true ∧
    chosen.terminal = true := by
  induction arrivals with
  | nil => simp [admitFirst] at h
  | cons a rest ih =>
      simp only [admitFirst] at h
      split at h
      · rename_i hm
        injection h with eq
        subst eq
        simp only [matchesExpected, Bool.and_eq_true, decide_eq_true_eq] at hm
        exact ⟨List.mem_cons_self, hm.1.1.1.1, hm.1.1.1.2, hm.1.1.2, hm.1.2, hm.2⟩
      · obtain ⟨hMem, hOp, hSc, hEp, hOwner, hTerm⟩ := ih h
        exact ⟨List.mem_cons_of_mem a hMem, hOp, hSc, hEp, hOwner, hTerm⟩

theorem stale_or_wrong_scope_rejected (expectedOp expectedScope expectedEpoch : Nat)
    (arrivals : List EdgeArrival)
    (hNone : ∀ a ∈ arrivals,
      a.opId ≠ expectedOp ∨ a.scopeId ≠ expectedScope ∨ a.epoch ≠ expectedEpoch ∨
        a.ownerTransferred = false ∨ a.terminal = false) :
    admitFirst expectedOp expectedScope expectedEpoch arrivals = none := by
  induction arrivals with
  | nil => rfl
  | cons a rest ih =>
      have ha := hNone a List.mem_cons_self
      have hNotMatch : matchesExpected expectedOp expectedScope expectedEpoch a = false := by
        simp only [matchesExpected, Bool.and_eq_false_iff, decide_eq_false_iff_not]
        rcases ha with hOp | hSc | hEp | hOwner | hTerm
        · exact Or.inl (Or.inl (Or.inl (Or.inl hOp)))
        · exact Or.inl (Or.inl (Or.inl (Or.inr hSc)))
        · exact Or.inl (Or.inl (Or.inr hEp))
        · exact Or.inl (Or.inr hOwner)
        · exact Or.inr hTerm
      simp only [admitFirst, hNotMatch, Bool.false_eq_true, ↓reduceIte]
      exact ih (fun b hb => hNone b (List.mem_cons_of_mem a hb))

/-- No exit edge is dropped: a batch holding a matching arrival, on any of the
three edges, admits a matching arrival. -/
theorem exit_edges_complete (opId scopeId epoch : Nat) (arrivals : List EdgeArrival)
    (a : EdgeArrival) (mem : a ∈ arrivals)
    (hMatch : matchesExpected opId scopeId epoch a = true) :
    ∃ chosen, admitFirst opId scopeId epoch arrivals = some chosen ∧
      matchesExpected opId scopeId epoch chosen = true := by
  induction arrivals with
  | nil => cases mem
  | cons b rest ih =>
      cases hb : matchesExpected opId scopeId epoch b with
      | true => exact ⟨b, by simp [admitFirst, hb], hb⟩
      | false =>
          rcases List.mem_cons.mp mem with rfl | tail
          · rw [hMatch] at hb
            cases hb
          · simpa [admitFirst, hb] using ih tail

end Vesper.FiberLease.EdgeCorrespondence
