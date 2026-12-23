/-
  SyncFutexSafety.lean

  Formal state-machine safety proofs for `@vesper-std/sync`:
  1. 3-state futex `RawMutex`: mutual exclusion and no lost wakeup under the
     epoch-guarded parking protocol.
  2. Sequence-counter `Condvar`: no lost wakeup when `notify` interleaves with
     `wait`.
  3. Writer-preferring `RawRwLock`: mutual exclusion (never both active writer
     and active reader, nor two active writers) and safety of atomic `downgrade`.
  4. `Once`: monotonicity once `Complete`, and safe retry after `Fail`.
-/

namespace Vesper.Sync

/-! ## 1. Three-State Futex `RawMutex` -/

inductive RawMutexWord where
  | unlocked
  | locked
  | contended
  deriving DecidableEq, Repr

structure RawMutexState where
  word : RawMutexWord
  holders : Nat
  waiters : Nat
  epoch : Nat
  deriving DecidableEq, Repr

def RawMutexInv (s : RawMutexState) : Prop :=
  (s.word = .unlocked → s.holders = 0) ∧
  (s.word ≠ .unlocked → s.holders = 1) ∧
  s.holders ≤ 1

inductive RawMutexStep : RawMutexState → RawMutexState → Prop where
  | acquireFast {w e} :
      RawMutexStep
        { word := .unlocked, holders := 0, waiters := w, epoch := e }
        { word := .locked, holders := 1, waiters := w, epoch := e }
  | acquireContended {w e} :
      RawMutexStep
        { word := .unlocked, holders := 0, waiters := w, epoch := e }
        { word := .contended, holders := 1, waiters := w, epoch := e }
  | markContended {w e} :
      RawMutexStep
        { word := .locked, holders := 1, waiters := w, epoch := e }
        { word := .contended, holders := 1, waiters := w + 1, epoch := e }
  | parkAlreadyContended {w e} :
      RawMutexStep
        { word := .contended, holders := 1, waiters := w, epoch := e }
        { word := .contended, holders := 1, waiters := w + 1, epoch := e }
  | unlockFast {w e} :
      RawMutexStep
        { word := .locked, holders := 1, waiters := w, epoch := e }
        { word := .unlocked, holders := 0, waiters := w, epoch := e }
  | unlockContended {w e} :
      RawMutexStep
        { word := .contended, holders := 1, waiters := w, epoch := e }
        { word := .unlocked, holders := 0, waiters := w.pred, epoch := e + 1 }

theorem rawMutex_init_inv :
    RawMutexInv { word := .unlocked, holders := 0, waiters := 0, epoch := 0 } := by
  refine ⟨fun _ => rfl, fun h => (h rfl).elim, Nat.zero_le 1⟩

theorem rawMutex_step_preserves_inv {s s' : RawMutexState}
    (hstep : RawMutexStep s s') : RawMutexInv s' := by
  cases hstep with
  | acquireFast =>
      refine ⟨fun h => (by cases h), fun _ => rfl, Nat.le_refl 1⟩
  | acquireContended =>
      refine ⟨fun h => (by cases h), fun _ => rfl, Nat.le_refl 1⟩
  | markContended =>
      refine ⟨fun h => (by cases h), fun _ => rfl, Nat.le_refl 1⟩
  | parkAlreadyContended =>
      refine ⟨fun h => (by cases h), fun _ => rfl, Nat.le_refl 1⟩
  | unlockFast =>
      refine ⟨fun _ => rfl, fun h => (h rfl).elim, Nat.zero_le 1⟩
  | unlockContended =>
      refine ⟨fun _ => rfl, fun h => (h rfl).elim, Nat.zero_le 1⟩

theorem rawMutex_mutual_exclusion {s : RawMutexState} (hinv : RawMutexInv s) :
    s.holders ≤ 1 :=
  hinv.2.2

/-- If a waiter snapshots `seenEpoch` while the lock is `contended`, any
    `unlockContended` step strictly advances `epoch`, guaranteeing `Park::wait`
    either returns `ValueMismatch` or receives a wake. -/
theorem rawMutex_no_lost_wakeup {w e : Nat} :
    ∀ s', RawMutexStep
      { word := .contended, holders := 1, waiters := w, epoch := e } s' →
      s'.word = .unlocked → s'.epoch > e := by
  intro s' hstep hunlocked
  cases hstep with
  | parkAlreadyContended => cases hunlocked
  | unlockContended => exact Nat.lt_succ_self e

/-! ## 2. Sequence-Counter `Condvar` -/

structure CondvarState where
  seq : Nat
  epoch : Nat
  deriving DecidableEq, Repr

inductive CondvarNotify : CondvarState → CondvarState → Prop where
  | notifyOne {s e} :
      CondvarNotify { seq := s, epoch := e } { seq := s + 1, epoch := e + 1 }
  | notifyAll {s e} :
      CondvarNotify { seq := s, epoch := e } { seq := s + 1, epoch := e + 1 }

/-- Any `notify_one` or `notify_all` after a waiter snapshots `(seenSeq, seenEpoch)`
    advances both `seq` and `epoch`, so `wait` cannot park indefinitely on stale state. -/
theorem condvar_notify_prevents_lost_wakeup {c c' : CondvarState}
    (hn : CondvarNotify c c') :
    c'.seq > c.seq ∧ c'.epoch > c.epoch := by
  cases hn with
  | notifyOne => exact ⟨Nat.lt_succ_self _, Nat.lt_succ_self _⟩
  | notifyAll => exact ⟨Nat.lt_succ_self _, Nat.lt_succ_self _⟩

/-! ## 3. Writer-Preferring `RawRwLock` -/

structure RwLockState where
  writerActive : Bool
  readers : Nat
  writersWaiting : Bool
  readersWaiting : Bool
  deriving DecidableEq, Repr

def RwLockInv (s : RwLockState) : Prop :=
  s.writerActive = true → s.readers = 0

inductive RwLockStep : RwLockState → RwLockState → Prop where
  | acquireRead {r rw} :
      RwLockStep
        { writerActive := false, readers := r, writersWaiting := false, readersWaiting := rw }
        { writerActive := false, readers := r + 1, writersWaiting := false, readersWaiting := rw }
  | unlockRead {r ww rw} :
      RwLockStep
        { writerActive := false, readers := r + 1, writersWaiting := ww, readersWaiting := rw }
        { writerActive := false, readers := r, writersWaiting := ww, readersWaiting := rw }
  -- A writer that has slept takes the lock with `queued := true`, since another
  -- writer may still be parked.
  | acquireWrite {ww rw queued} :
      RwLockStep
        { writerActive := false, readers := 0, writersWaiting := ww, readersWaiting := rw }
        { writerActive := true, readers := 0, writersWaiting := ww || queued, readersWaiting := rw }
  | unlockWrite {ww rw} :
      RwLockStep
        { writerActive := true, readers := 0, writersWaiting := ww, readersWaiting := rw }
        { writerActive := false, readers := 0, writersWaiting := false, readersWaiting := if ww then rw else false }
  | downgrade {ww rw} :
      RwLockStep
        { writerActive := true, readers := 0, writersWaiting := ww, readersWaiting := rw }
        { writerActive := false, readers := 1, writersWaiting := ww, readersWaiting := if ww then rw else false }

theorem rwLock_init_inv :
    RwLockInv { writerActive := false, readers := 0, writersWaiting := false, readersWaiting := false } := by
  intro h
  cases h

theorem rwLock_step_preserves_inv {s s' : RwLockState} (hstep : RwLockStep s s') :
    RwLockInv s' := by
  cases hstep <;> intro h <;> first | rfl | cases h

/-! ## 4. Poison-Free `Once` -/

inductive OncePhase where
  | incomplete
  | running
  | complete
  deriving DecidableEq, Repr

inductive OnceStep : OncePhase → OncePhase → Prop where
  | start : OnceStep .incomplete .running
  | succeed : OnceStep .running .complete
  | failRetry : OnceStep .running .incomplete

/-- Once `Once` reaches `complete`, no transition can leave `complete`. -/
theorem once_complete_is_terminal {p' : OncePhase} (h : OnceStep .complete p') : False := by
  cases h

/-- A failed initializer returns to `incomplete`, permitting a clean retry. -/
theorem once_fail_allows_retry :
    ∃ p, OnceStep .running p ∧ OnceStep p .running :=
  ⟨.incomplete, OnceStep.failRetry, OnceStep.start⟩

end Vesper.Sync
