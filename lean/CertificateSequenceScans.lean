import Init

/-! Sequence semantics of the structural scan rules in generic_slice_read.
The rules check a complete, read-only loop with an early mismatch return.
The recursive calls below consume precisely the remaining positions.
Offsets are interpreted by their unsigned natural values. -/
namespace Vesper.CertificateSequenceScans

/-- A row representing x_left - x_right contributes zero in a column
shared by both terms. Interpret the four unsigned comparisons in the
source contract as the difference of the two unit-row coefficients. -/
def differenceCoefficient (column left right : Nat) : Int :=
  if left = right then 0
  else if column = left then 1
  else if column = right then -1
  else 0

theorem differenceCoefficient_eq (column left right : Nat) :
    differenceCoefficient column left right =
      (if column = left then 1 else 0) - (if column = right then 1 else 0) := by
  by_cases same : left = right
  · simp [differenceCoefficient, same]
  · by_cases l : column = left
    · subst column
      simp [differenceCoefficient, same]
    · by_cases r : column = right <;> simp [differenceCoefficient, same, Ne.symm same, l, r]

def comparePairs [DecidableEq α] : List α → List α → Bool
  | [], [] => true
  | x :: xs, y :: ys => if x = y then comparePairs xs ys else false
  | _, _ => false

def same [DecidableEq α] (xs ys : List α) : Bool :=
  if xs.length ≠ ys.length then false else comparePairs xs ys

theorem same_iff [DecidableEq α] (xs ys : List α) : same xs ys = true ↔ xs = ys := by
  have scan : comparePairs xs ys = true ↔ xs = ys := by
    induction xs generalizing ys with
    | nil => cases ys <;> simp [comparePairs]
    | cons x xs ih =>
      cases ys with
      | nil => simp [comparePairs]
      | cons y ys => by_cases h : x = y <;> simp [comparePairs, h, ih]
  unfold same
  split
  · rename_i h
    exact iff_of_false (by decide) (fun e => h (congrArg List.length e))
  · exact scan

def adjacent (xs : List Nat) : Prop :=
  ∀ (i : Nat) (hi : i + 1 < xs.length), xs[i]'(by omega) ≤ xs[i + 1]

theorem adjacent_cons (x y : Nat) (xs : List Nat) :
    adjacent (x :: y :: xs) ↔ x ≤ y ∧ adjacent (y :: xs) := by
  constructor
  · intro h
    exact ⟨h 0 (by simp), fun i hi => h (i + 1) (Nat.succ_lt_succ hi)⟩
  · rintro ⟨h, tail⟩ i hi
    cases i with
    | zero => exact h
    | succ i => exact tail i (Nat.lt_of_succ_lt_succ hi)

def scanOffsets (limit previous : Nat) : List Nat → Bool
  | [] => decide (previous = limit)
  | current :: rest =>
    if current < previous then false else scanOffsets limit current rest

theorem scanOffsets_iff (limit previous : Nat) (xs : List Nat) :
    scanOffsets limit previous xs = true ↔
      adjacent (previous :: xs) ∧ (previous :: xs).getLast? = some limit := by
  induction xs generalizing previous with
  | nil => simp [scanOffsets, adjacent]
  | cons current rest ih =>
    rw [scanOffsets, adjacent_cons]
    by_cases h : current < previous
    · simp [h, Nat.not_le.mpr h]
    · simp [h, Nat.le_of_not_lt h, ih]

def validOffsets (xs : List Nat) (limit : Nat) : Bool :=
  if xs.head?.getD 1 ≠ 0 then false else scanOffsets limit 0 xs

theorem validOffsets_iff (xs : List Nat) (limit : Nat) :
    validOffsets xs limit = true ↔
      xs.head? = some 0 ∧ adjacent xs ∧ xs.getLast? = some limit := by
  cases xs with
  | nil => simp [validOffsets]
  | cons first rest =>
    by_cases h : first = 0
    · simp [validOffsets, h, scanOffsets_iff, adjacent_cons]
    · simp [validOffsets, h]

/-- Replay checks the upper bound at every iteration. Once the last offset
matches the input size, the remaining proof steps may still reject it. -/
def replayScan (limit previous : Nat) (suffix : Bool) : List Nat → Bool
  | [] => if previous ≠ limit then false else suffix
  | current :: rest =>
    if current < previous ∨ limit < current then false
    else replayScan limit current suffix rest

theorem replayScan_success (limit previous : Nat) (suffix : Bool) (xs : List Nat)
    (accepted : replayScan limit previous suffix xs = true) :
    scanOffsets limit previous xs = true ∧ suffix = true := by
  induction xs generalizing previous with
  | nil =>
    simp only [replayScan] at accepted
    split at accepted
    · contradiction
    · rename_i equal
      have same : previous = limit := by omega
      exact ⟨by simp [scanOffsets, same], accepted⟩
  | cons current rest ih =>
    rw [replayScan] at accepted
    split at accepted
    · contradiction
    · rename_i bounds
      rw [scanOffsets, ite_eq_right (fun h => bounds (.inl h))]
      exact ih current accepted

/-- The direct and delegated theory checkers differ in what they validate
before entering the scan. Either way, acceptance fixes both boundaries
and every adjacent pair in the original, unextended offset sequence. -/
theorem replayOffsets_success (xs : List Nat) (limit : Nat) (prior suffix : Bool)
    (accepted : (prior &&
      (if xs.length = 0 ∨ xs.head?.getD 1 ≠ 0 then false
       else replayScan limit 0 suffix xs)) = true) :
    0 < xs.length ∧ xs.head? = some 0 ∧ adjacent xs ∧ xs.getLast? = some limit := by
  have checked : (if xs.length = 0 ∨ xs.head?.getD 1 ≠ 0 then false
      else replayScan limit 0 suffix xs) = true := by
    cases prior <;> simp_all
  split at checked
  · contradiction
  · rename_i guard
    have nonempty : xs.length ≠ 0 := fun h => guard (.inl h)
    refine ⟨Nat.pos_of_ne_zero nonempty, (validOffsets_iff xs limit).mp ?_⟩
    rw [validOffsets, ite_eq_right (fun h => guard (.inr h))]
    exact (replayScan_success limit 0 suffix xs checked).1

/-- The final clause-ID guard only needs a candidate index. Even when the
input is unsorted and the search misses an entry, it cannot return a false
match. The fallback zero is immaterial because the successful arm is bounded. -/
def guardedIndex (ids : List Nat) (target candidate : Nat) : Nat :=
  if candidate < ids.length ∧ ids[candidate]?.getD 0 = target then candidate else ids.length

theorem guardedIndex_safe (ids : List Nat) (target candidate : Nat) :
    let result := guardedIndex ids target candidate
    result = ids.length ∨ (result < ids.length ∧ ids[result]? = some target) := by
  unfold guardedIndex
  split
  · rename_i h
    have hit := List.getElem?_eq_getElem h.1
    have eq := h.2
    rw [hit] at eq
    exact .inr ⟨h.1, hit.trans (congrArg some eq)⟩
  · exact .inl rfl

/-- An initial rejection is independent of all later validator logic. The
receipt observes the selected result through an arbitrary Boolean predicate.
Choosing the identity observation gives the contract on accepted inputs. -/
theorem rejectionObservation_iff (guard result : Bool) :
    (∀ observe : Bool → Bool, guard = true → observe result = true → observe false = true) ↔
      (result = true → guard = false) := by
  constructor
  · intro observations accepted
    cases h : guard with
    | false => rfl
    | true => exact Bool.noConfusion (observations id h accepted)
  · intro contract observe rejected observed
    cases h : result with
    | false => rwa [h] at observed
    | true => exact Bool.noConfusion (rejected.symm.trans (contract h))

theorem acceptanceGuard (guard suffix : Bool) :
    (if guard then false else suffix) = true → guard = false := by
  apply (rejectionObservation_iff _ _).mp
  intro observe rejected
  simp [rejected]

end Vesper.CertificateSequenceScans

#print axioms Vesper.CertificateSequenceScans.differenceCoefficient_eq
#print axioms Vesper.CertificateSequenceScans.same_iff
#print axioms Vesper.CertificateSequenceScans.validOffsets_iff
#print axioms Vesper.CertificateSequenceScans.replayOffsets_success
#print axioms Vesper.CertificateSequenceScans.guardedIndex_safe
#print axioms Vesper.CertificateSequenceScans.acceptanceGuard
