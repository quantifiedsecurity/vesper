namespace Vesper

-- These are the extracted predicates used by recovery and the watchdog.
-- The observation comes from /proc. Matching PID alone is insufficient.
theorem owner_gone_exact (ticks : UInt64) (state : ProcessState) :
    owner_gone ticks state = true ↔
      state = .AnvilProcessMissing ∨
        ∃ now, state = .AnvilProcessLive now ∧ now ≠ ticks := by
  cases state <;> simp [owner_gone]

theorem reap_candidate_exact (matchingScope identity targeted sameOwner gone : Bool) :
    reap_candidate matchingScope identity targeted sameOwner gone = true ↔
      matchingScope = true ∧ identity = true ∧ (targeted = false ∨ sameOwner = true) ∧ gone = true := by
  cases matchingScope <;> cases identity <;> cases targeted <;> cases sameOwner <;> cases gone <;> decide

namespace Leases

-- A row represents a validated container ID or locked workspace. The latter
-- takes its final observation after acquiring the lock and rechecking identity.
structure Row where
  matchingScope : Bool
  identity : Bool
  sameOwner : Bool
  ticks : UInt64
  observed : ProcessState

def eligible (targeted : Bool) (row : Row) : Bool :=
  reap_candidate row.matchingScope row.identity targeted row.sameOwner
    (owner_gone row.ticks row.observed)

def sweep (targeted : Bool) (removed : Row → Bool) (rows : List Row) : List Row :=
  rows.filter fun row => !(eligible targeted row && removed row)

-- In particular, failed host calls retain their obligation. This equivalence
-- covers every row of a sweep, including rows after a failed removal.
theorem sweep_exact (targeted : Bool) (removed : Row → Bool) (rows : List Row) (row : Row) :
    row ∈ sweep targeted removed rows ↔ row ∈ rows ∧
      ¬ (row.matchingScope = true ∧ row.identity = true ∧
         (targeted = false ∨ row.sameOwner = true) ∧
         (row.observed = .AnvilProcessMissing ∨
            ∃ now, row.observed = .AnvilProcessLive now ∧ now ≠ row.ticks) ∧
         removed row = true) := by
  have flip (b : Bool) : (!b) = true ↔ ¬ b = true := by cases b <;> decide
  rw [sweep, List.mem_filter, flip, Bool.and_eq_true]
  simp only [eligible, reap_candidate_exact, owner_gone_exact, and_assoc]

theorem sweep_preserves_live_or_unknown (targeted : Bool) (removed : Row → Bool)
    (rows : List Row) (row : Row) (member : row ∈ rows)
    (protectedOwner : row.observed = .AnvilProcessLive row.ticks ∨
      row.observed = .AnvilProcessUnknown) : row ∈ sweep targeted removed rows := by
  rw [sweep_exact]
  rcases protectedOwner with h | h <;> simp [member, h]

theorem sweep_reaps_all_abandoned (targeted : Bool) (removed : Row → Bool) (rows : List Row)
    (abandoned : ∀ row ∈ rows, eligible targeted row = true)
    (host : ∀ row ∈ rows, removed row = true) : sweep targeted removed rows = [] := by
  apply List.eq_nil_iff_forall_not_mem.mpr
  intro row member
  obtain ⟨seen, kept⟩ := List.mem_filter.mp member
  simp [abandoned row seen, host row seen] at kept

-- Each acquired lease is consumed in reverse acquisition order. A timeout,
-- failed test or raised I/O error unwinds the same stack as a passing test.
-- Keep failed releases explicitly, rather than identifying a call with success.
def unwind {Id : Type} (passed : Bool) (released : Id → Bool) (stack : List Id) : List Id :=
  stack.foldr (fun id pending =>
    match finish_lease passed (released id) with
    | .CleanupRequired => id :: pending
    | .PassedAndReaped | .FailedAndReaped => pending) []

theorem unwind_exact {Id : Type} (passed : Bool) (released : Id → Bool) (stack : List Id) :
    unwind passed released stack = stack.filter (fun id => !(released id)) := by
  induction stack with
  | nil => rfl
  | cons id rest ih =>
    unfold unwind at ih ⊢
    rw [List.foldr_cons, ih]
    cases passed <;> cases h : released id <;> simp [h, finish_lease]

theorem linear_lease_leaves_zero_running_orphans {Id : Type} (passed : Bool)
    (released : Id → Bool) (stack : List Id) :
    unwind passed released stack = [] ↔ ∀ id ∈ stack, released id = true := by
  rw [unwind_exact, List.eq_nil_iff_forall_not_mem]
  simp

theorem retry_after_abort {Id : Type} (first retry : Id → Bool) (stack : List Id)
    (eventual : ∀ id ∈ stack, first id = true ∨ retry id = true) :
    unwind false retry (unwind false first stack) = [] := by
  rw [linear_lease_leaves_zero_running_orphans, unwind_exact]
  intro id h
  obtain ⟨member, pending⟩ := List.mem_filter.mp h
  exact (eventual id member).resolve_left (by simpa using pending)

theorem successful_verdict_requires_reap (passed released : Bool) :
    finish_lease passed released = .PassedAndReaped ↔ passed = true ∧ released = true := by
  cases passed <;> cases released <;> simp [finish_lease]

-- with_services consumes a lease after the inner invocation returns. The
-- status passed to the outer release includes every inner cleanup error.
-- The stack may be just the prefix acquired before a launch failed.
structure Return (Id : Type) where
  passed : Bool
  calls : List Id
  pending : List Id

def releaseFrame {Id : Type} (ack : Id → Bool) (id : Id) (inner : Return Id) : Return Id :=
  let calls := inner.calls ++ [id]
  match finish_lease inner.passed (ack id) with
  | .PassedAndReaped => ⟨true, calls, inner.pending⟩
  | .FailedAndReaped => ⟨false, calls, inner.pending⟩
  | .CleanupRequired => ⟨false, calls, id :: inner.pending⟩

theorem release_order_and_verdict {Id : Type} (passed : Bool)
    (ack : Id → Bool) (stack : List Id) :
    stack.foldr (releaseFrame ack) ⟨passed, [], []⟩ =
      ⟨passed && stack.all ack, stack.reverse, unwind passed ack stack⟩ := by
  rw [unwind_exact]
  induction stack with
  | nil => simp
  | cons id rest ih =>
    rw [List.foldr_cons, ih, List.reverse_cons, List.all_cons, List.filter_cons]
    cases passed <;> cases h : ack id <;> cases k : rest.all ack <;>
      simp [releaseFrame, finish_lease, h, k]

theorem no_unreleased_success {Id : Type} (passed : Bool)
    (ack : Id → Bool) (stack : List Id) :
    (stack.foldr (releaseFrame ack) ⟨passed, [], []⟩).passed = true ↔
      passed = true ∧ unwind passed ack stack = [] := by
  rw [release_order_and_verdict, linear_lease_leaves_zero_running_orphans]
  simp

-- A crash can interrupt a sweep, and different leases may succeed on
-- different attempts. Each subsequent pass visits only pending leases.
def retries {Id : Type} (attempts : List (Id → Bool)) (stack : List Id) : List Id :=
  attempts.foldl (fun pending ack => unwind false ack pending) stack

theorem pending_after_retries {Id : Type} (attempts : List (Id → Bool))
    (stack : List Id) (id : Id) :
    id ∈ retries attempts stack ↔ id ∈ stack ∧ ∀ ack ∈ attempts, ack id = false := by
  induction attempts generalizing stack with
  | nil => simp [retries]
  | cons ack attempts ih =>
    change id ∈ retries attempts (unwind false ack stack) ↔ _
    rw [ih, unwind_exact]
    simp [and_assoc]

theorem eventual_reaping {Id : Type} (attempts : List (Id → Bool)) (stack : List Id)
    (eventual : ∀ id ∈ stack, ∃ ack ∈ attempts, ack id = true) :
    retries attempts stack = [] := by
  apply List.eq_nil_iff_forall_not_mem.mpr
  intro id pending
  obtain ⟨seen, never⟩ := (pending_after_retries attempts stack id).mp pending
  obtain ⟨ack, tried, success⟩ := eventual id seen
  exact Bool.noConfusion ((never ack tried).symm.trans success)

end Leases
end Vesper
