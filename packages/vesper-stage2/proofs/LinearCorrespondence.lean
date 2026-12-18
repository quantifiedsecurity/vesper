import LinearExtracted
import MetatheoryUnified

/-!
Stage 2 calls the functions in linear_transfer.ves from linear.ves.
This module uses their freshly emitted definitions. The arena operations
and traversal of already resolved record paths are from FieldMoves.
The type and name lookups, translation from surface syntax to these
paths, and machine code generation remain outside this correspondence.
-/

namespace Vesper.LinearCorrespondence

open Vesper.MetatheoryUnified.FieldMoves
open Vesper.Metatheory.Polymorphism (Ty)
open Vesper.UnifiedTypeTheory (ModeVec UsageMode)

def selected (f : Field) : Bool :=
  tracked_field (UInt8.ofNat (modality f)) (f.modal.ty.kind == .linear)

theorem tracked_exact (f : Field) : selected f = tracked f := by
  cases e : f.explicitFloor <;> cases h : f.modal.floor.usage <;>
    simp [tracked, selected, modality, e, h, UsageMode.rank, tracked_field]

theorem debt_exact (arena : Arena) (i : UInt64) :
    state_debt i (((arena[i.toNat - firstSplit]?).map Part.debt).getD true) =
      cachedOwed arena i.toNat := by
  simp [state_debt, cachedOwed, firstSplit, live, UInt64.lt_iff_toNat_lt]
  by_cases h : i.toNat < 3
  · simp [h, Id.run, pure]
    apply Bool.eq_iff_iff.mpr
    simp [← UInt64.toNat_inj]
  · simp [h]

theorem whole_exact (i : UInt64) (moving : Bool) :
    use_whole i moving =
      if i.toNat = unknown then (i, false)
      else if i.toNat = live then (if moving then 1 else 0, false)
      else (2, true) := by
  simp [use_whole, unknown, live]
  simp only [← UInt64.toNat_inj]
  cases moving <;> simp <;> grind

theorem exit_exact (old now : UInt64) :
    incompatible_exit old now = true ↔ old.toNat ≠ unknown ∧ old.toNat ≠ now.toNat := by
  simp [incompatible_exit, unknown]
  split <;> simp_all [Id.run, pure, ← UInt64.toNat_inj]

def joined (a b : UInt64) (stream tracked : Bool) : Option (Option Nat) :=
  let (out, bad) := join_states a b stream true tracked
  if bad then none else some (some out.toNat)

theorem join_exact (a b : UInt64) (stream tracked : Bool) :
    joined a b stream tracked = merge (some a.toNat) (some b.toNat) := by
  simp [joined, join_states, merge, unknown]
  by_cases eq : a = b <;> by_cases ua : a = 2 <;> by_cases ub : b = 2 <;>
    simp_all [Id.run, pure, ← UInt64.toNat_inj]

/-- Stage 2 visits the fields in reverse declaration order. The call to
tracked_field is applied after type argument substitution. -/
def rebuildParts (which index : Nat) (descend : Field → Arena → Nat → Arena × Nat)
    (arena : Arena) : List Field → Arena × Nat
  | [] => (arena, moved)
  | f :: fs =>
    let rest := rebuildParts which index descend arena fs
    if !selected f then rest else
    if rest.2 = unknown then rest else
    let child := fieldIndex rest.1 f.name index
    if f.name = which then
      let next := descend f rest.1 child
      if next.2 = unknown then next else prependPart next.1 f.name next.2 rest.2
    else prependPart rest.1 f.name child rest.2

def move (world : Ty → List Field) (ty : Ty) (arena : Arena) (index : Nat) :
    List Nat → Arena × Nat
  | [] => (arena, moved)
  | key :: path =>
    let fields := world ty
    let out := rebuildParts key index (fun f a i => move world f.modal.ty a i path) arena fields
    if fields.any (fun f => selected f && f.name == key) then out else (out.1, unknown)

theorem move_exact (world : Ty → List Field) (ty : Ty) (arena : Arena)
    (index : Nat) (path : List Nat) :
    move world ty arena index path = moveIndex world ty arena index path := by
  have reassemble (key index : Nat) (descend : Field → Arena → Nat → Arena × Nat)
      (a : Arena) (fields : List Field) :
      rebuildParts key index descend a fields = rebuildIndex key index descend a fields := by
    induction fields with
    | nil => rfl
    | cons f fs ih => simp only [rebuildParts, tracked_exact, ih, rebuildIndex]
  induction path generalizing ty arena index with
  | nil => rfl
  | cons key path ih => simp only [move, moveIndex, tracked_exact, reassemble, ih]

def combine (stream tracked : Bool) : Option UInt64 → Option UInt64 → Option (Option Nat)
  | none, r => some (r.map UInt64.toNat)
  | l, none => some (l.map UInt64.toNat)
  | some l, some r => joined l r stream tracked

/-- A trace records exactly the snapshots that the checker can represent.
Indices are UInt64 values. The equation in take records the result of
interning in the parts arena without assuming that truncation is injective.
Dead arms have no snapshot, including when both arms stop. -/
inductive Checks (world : Ty → List Field) (ty : Ty) :
    Flow → Arena → UInt64 → Arena → Option UInt64 → Prop where
  | stay {a i} : Checks world ty .stay a i a (some i)
  | stop {a i} : Checks world ty .stop a i a none
  | take {a b i j key rest} :
    pathIndex a i.toNat (key :: rest) = live →
    move world ty a i.toNat (key :: rest) = (b, j.toNat) →
    j.toNat ≠ unknown →
    Checks world ty (.take key rest) a i b (some j)
  | seq {x y a b c i j k} :
    Checks world ty x a i b (some j) → Checks world ty y b j c k →
    Checks world ty (.seq x y) a i c k
  | seqStop {x y a b i} :
    Checks world ty x a i b none → Checks world ty (.seq x y) a i b none
  | branch {x y a b c i l r k stream tracked} :
    Checks world ty x a i b l → Checks world ty y b i c r →
    combine stream tracked l r = some (k.map UInt64.toNat) →
    Checks world ty (.branch x y) a i c k

variable {world : Ty → List Field} {ty : Ty} {flow : Flow} {a b : Arena}
    {i last : UInt64} {k : Option UInt64} {name : Nat} {rest : List Nat}

theorem checks_exact (ok : Checks world ty flow a i b k) :
    run world ty flow a i.toNat = some (b, k.map UInt64.toNat) := by
  induction ok with
  | stay | stop => rfl
  | take ready step known =>
    rw [move_exact] at step
    simp [run, project, ready, step, known]
  | seq _ _ ix iy => simp [run, ix, iy]
  | seqStop _ ix => simp [run, ix]
  | @branch _ _ _ _ _ _ l r k stream tracked _ _ join ix iy =>
    have joined' : merge (l.map UInt64.toNat) (r.map UInt64.toNat) =
        some (k.map UInt64.toNat) := by
      cases l <;> cases r <;> simpa [combine, join_exact, merge] using join
    simp [run, ix, iy, joined']

def owes (arena : Arena) (i : UInt64) : Bool :=
  state_debt i (((arena[i.toNat - firstSplit]?).map Part.debt).getD true)

theorem projected_rejected (declared : ModeVec)
    (route : LinearPath world ty (name :: rest)) (apart : avoids (name :: rest) flow)
    (valid : Valid a) (ok : Checks world ty flow a 0 b (some last)) :
    (MetatheoryUnified.aggregateMode declared [(world ty).map Field.modal]).usage = .linear ∧
    owes b last = true := by
  have rejected := projected_floor_cannot_exit declared route apart valid (checks_exact ok)
  simpa [checkLive, owes, debt_exact] using rejected

/-- The recorded value starts at Unknown (no exceptional edge observed).
After the first known state the checker may stop at a diagnostic, but a
later caught failure cannot silently replace that state. -/
def collect (saved : UInt64) : List UInt64 → Option UInt64
  | [] => some saved
  | current :: more =>
    if incompatible_exit saved current then none else collect current more

def caught (saved : UInt64) (normal : Option UInt64) : Option UInt64 :=
  match normal with
  | none => some saved
  | some current => if incompatible_exit saved current then none else some current

theorem known_failures (events : List UInt64) (known : i.toNat ≠ unknown) :
    collect i events = some last ↔ last = i ∧ ∀ x ∈ events, x = i := by
  induction events generalizing i with
  | nil => simp [collect, eq_comm]
  | cons x xs ih =>
    by_cases eq : x = i
    · subst x
      simp [collect, exit_exact, ih known]
    · have diff : i.toNat ≠ x.toNat := fun h => eq (UInt64.toNat_inj.mp h.symm)
      simp [collect, exit_exact, known, diff, eq]

theorem observed_failure {saved : UInt64} {events : List UInt64} (seen : i ∈ events)
    (known : i.toNat ≠ unknown) (ok : collect saved events = some last) : last = i := by
  induction events generalizing saved with
  | nil => cases seen
  | cons x xs ih =>
    rw [collect] at ok
    split at ok
    · contradiction
    · rcases List.mem_cons.mp seen with rfl | later
      · exact ((known_failures xs known).mp ok).1
      · exact ih later ok

/-- A caught failure sees the state *after* all argument moves. Once a
known state is seen, an accepted path out of the handler (whether from
normal control or only from a failure clause) has that state. -/
theorem failure_accounting (events : List UInt64) (normal : Option UInt64)
    (seen : i ∈ events) (known : i.toNat ≠ unknown)
    (ok : (collect 2 events >>= fun saved => caught saved normal) = some last) :
    last = i ∧ ∀ current, normal = some current → current = i := by
  obtain ⟨saved, recorded, finished⟩ := Option.bind_eq_some_iff.mp ok
  have same := observed_failure seen known recorded
  subst saved
  cases normal with
  | none => simp [caught] at finished; simp [finished]
  | some current =>
    rw [caught] at finished
    split at finished
    · contradiction
    next accepted =>
      simp [exit_exact, known] at accepted
      have eq := UInt64.toNat_inj.mp accepted
      simp [eq] at finished ⊢
      exact finished.symm

/-- Catching a failure may skip subsequent moves. An untouched sibling
at *any* known exceptional edge forces debt at an accepted join, even
if checking later paths interns more records in the shared arena. -/
theorem projected_failure_rejected (declared : ModeVec)
    (route : LinearPath world ty (name :: rest)) (apart : avoids (name :: rest) flow)
    (valid : Valid a) (observed : Checks world ty flow a 0 b (some i))
    (events : List UInt64) (normal : Option UInt64) (seen : i ∈ events)
    (ok : (collect 2 events >>= fun saved => caught saved normal) = some last) :
    (MetatheoryUnified.aggregateMode declared [(world ty).map Field.modal]).usage = .linear ∧
    ∀ finalArena, Extends b finalArena → owes finalArena last = true := by
  have debt := projected_rejected declared route apart valid observed
  have known : i.toNat ≠ unknown := by
    intro h
    have contradiction := debt.2
    rw [owes, debt_exact, h] at contradiction
    contradiction
  refine ⟨debt.1, ?_⟩
  intro finalArena extendsArena
  have start : Obligation a live (name :: rest) := ⟨.live, .live, owedAt_live _⟩
  have untouched := (run_retains route apart valid start (checks_exact observed)).2.2 i.toNat rfl
  rw [(failure_accounting events normal seen known ok).1, owes, debt_exact]
  exact (untouched.extend extendsArena).debt.1

def liveWord : UInt64 := UInt64.ofNat live
def movedWord : UInt64 := UInt64.ofNat moved

/-- For a tracked owned binding, false borrows and true consumes. The
first reuse fault ends the successful prefix. -/
def uses (i : UInt64) : List Bool → Option UInt64
  | [] => some i
  | moving :: more =>
    let (next, fault) := use_whole i moving
    if fault then none else uses next more

theorem split_reused {key : Nat} {child tail : State}
    (r : Represents a i.toNat (.split key child tail)) (moving : Bool) :
    (use_whole i moving).2 = true := by
  have big : firstSplit ≤ i.toNat := by
    generalize i.toNat = index at *
    cases r
    omega
  have a : i.toNat ≠ unknown := by unfold firstSplit at big; unfold unknown; omega
  have b : i.toNat ≠ live := by unfold firstSplit at big; unfold live; omega
  simp [whole_exact, a, b]

theorem uses_moved (events : List Bool) :
    uses movedWord events = if events = [] then some movedWord else none := by
  cases events with
  | nil => rfl
  | cons next more =>
    simp [uses, whole_exact, movedWord, moved, unknown, live]

theorem uses_exact (events : List Bool) :
    uses liveWord events = some i ↔
      (i = liveWord ∧ ∀ x ∈ events, x = false) ∨
      (i = movedWord ∧ ∃ borrows, events = List.replicate borrows false ++ [true]) := by
  induction events with
  | nil =>
    rw [uses]
    simp
    exact eq_comm
  | cons next more ih =>
    cases next
    · have one : uses liveWord (false :: more) = uses liveWord more := rfl
      rw [one, ih]
      have steps : (∃ n, false :: more = List.replicate n false ++ [true]) ↔
          (∃ n, more = List.replicate n false ++ [true]) := by
        constructor
        · rintro ⟨_ | n, same⟩
          · simp at same
          · exact ⟨n, by simpa [List.replicate_succ] using same⟩
        · rintro ⟨n, rfl⟩
          exact ⟨n + 1, by simp [List.replicate_succ]⟩
      simp [steps]
    · have one : uses liveWord (true :: more) = uses movedWord more := rfl
      rw [one, uses_moved]
      have steps : (∃ n, true :: more = List.replicate n false ++ [true]) ↔ more = [] := by
        constructor
        · rintro ⟨_ | n, same⟩
          · simpa using same
          · simp [List.replicate_succ] at same
        · rintro rfl
          exact ⟨0, rfl⟩
      simp [steps]
      rw [and_comm, eq_comm (a := movedWord)]

/-- Exact exhaustion for an arbitrary sequence of whole uses between
binding and scope exit. Neither a missing consume nor any subsequent
access can discharge the linear binding. -/
theorem whole_exhaustion (events : List Bool) :
    (∃ i, uses liveWord events = some i ∧ owes a i = false) ↔
      ∃ n, events = List.replicate n false ++ [true] := by
  have liveDebt : owes a liveWord = true := rfl
  have movedDebt : owes a movedWord = false := rfl
  constructor
  · rintro ⟨i, valid, discharged⟩
    rcases (uses_exact events).mp valid with ⟨rfl, _⟩ | ⟨_, moved⟩
    · rw [liveDebt] at discharged
      contradiction
    · exact moved
  · intro moved
    exact ⟨movedWord, (uses_exact events).mpr (.inr ⟨rfl, moved⟩), movedDebt⟩

end Vesper.LinearCorrespondence
