open Vesper.Generator.PollTrace

private inductive CountdownState where
  | start
  | afterYield (current : Int64)
  | finished (current : Int64)

private def currentAt (start : Int64) : CountdownState → Option Int64
  | .start => some start
  | .afterYield previous => some (previous + -1)
  | .finished _ => none

private def countdownPoll (start : Int64) (state : CountdownState) : Option Int64 × CountdownState :=
  match currentAt start state with
  | none => (none, state)
  | some current =>
    if 0 < current then (some current, .afterYield current) else (none, .finished current)

private def freshCountdown : Frame := ⟨countdownEntry, none⟩

theorem compiled_countdown_first_poll (start : Int64) :
    pollFrame emittedCountdown false start 0 freshCountdown =
      if decide (0 < start) then some (some start, ⟨countdownResume, some start⟩)
      else some (none, ⟨fusedLabel, some start⟩) := rfl

theorem compiled_countdown_terminal_resume (start : Int64) :
    pollFrame emittedCountdown false start 0 ⟨countdownResume, some 1⟩ =
      some (none, ⟨fusedLabel, some 0⟩) := rfl

private def countdownItems : Nat → List (Option Int64)
  | 0 => [none]
  | n + 1 => some (Int64.ofInt (n + 1 : Nat)) :: countdownItems n

private theorem exact_countdown (start : Int64) (n : Nat) (state : CountdownState) (current : Int64)
    (atCurrent : currentAt start state = some current) (value : current.toInt = n) :
    sourceTrace (countdownPoll start) (n + 1) state = (countdownItems n, .finished 0) := by
  induction n generalizing state current with
  | zero =>
    have isZero : current = 0 := Int64.toInt.inj (by simpa [Int64.toInt_zero] using value)
    subst current
    simp [sourceTrace, countdownItems, countdownPoll, atCurrent]
  | succ n ih =>
    have positive : 0 < current := by
      rw [Int64.lt_iff_toInt_lt, Int64.toInt_zero, value]
      omega
    have atLeastOne : (1 : Int64) ≤ current := by
      rw [Int64.le_iff_toInt_le, Int64.toInt_one, value]
      omega
    have decrement : (current + (-1 : Int64)).toInt = n := by
      rw [← Int64.sub_eq_add_neg, Int64.toInt_sub_of_le _ _ (by decide) atLeastOne,
        Int64.toInt_one, value]
      omega
    have represented : current = Int64.ofInt ((n + 1 : Nat) : Int) := by
      rw [← value, Int64.ofInt_toInt]
    have rest := ih (.afterYield current) (current + -1) rfl decrement
    rw [sourceTrace]
    simp only [countdownPoll, atCurrent, ite_eq_left positive, countdownItems]
    change (some current :: (sourceTrace (countdownPoll start) (n + 1) (.afterYield current)).1,
      (sourceTrace (countdownPoll start) (n + 1) (.afterYield current)).2) = _
    rw [rest]
    simp [represented]

-- The source count is exact for every representable nonnegative start.
theorem source_countdown_terminates (start : Int64) (n : Nat) (value : start.toInt = n) :
    sourceTrace (countdownPoll start) (n + 1) .start = (countdownItems n, .finished 0) :=
  exact_countdown start n .start start rfl value

theorem compiled_countdown_stays_fused (start saved : Int64) (count : Nat) :
    trace (pollFrame emittedCountdown false start 0) count ⟨fusedLabel, some saved⟩ =
      some (List.replicate count none, ⟨fusedLabel, some saved⟩) := by
  induction count with
  | zero => rfl
  | succ n ih =>
    change (trace (pollFrame emittedCountdown false start 0) n ⟨fusedLabel, some saved⟩).bind
      (fun result => some (none :: result.1, result.2)) = _
    rw [ih]
    rfl

private theorem trace_append (step : State → Option (Item × State))
    (before after : Nat) (state : State) :
    trace step (after + before) state = (do
      let (front, mid) ← trace step before state
      let (back, final) ← trace step after mid
      pure (front ++ back, final)) := by
  induction before generalizing state with
  | zero =>
    cases evaluated : trace step after state with
    | none => simp [trace, evaluated]
    | some result => cases result <;> simp [trace, evaluated]
  | succ n ih =>
    cases performed : step state with
    | none => simp [trace, performed]
    | some result =>
      obtain ⟨item, next⟩ := result
      simp only [trace, performed]
      change (trace step (after + n) next).bind (fun r => some (item :: r.1, r.2)) = _
      rw [ih]
      cases front : trace step n next with
      | none => simp [front]
      | some result =>
        obtain ⟨_, mid⟩ := result
        cases evaluated : trace step after mid <;> simp [front, evaluated]

-- Replay all three source yields and the completion poll from compiled IR.
private theorem compiled_countdown_three :
    trace (pollFrame emittedCountdown false 3 0) 4 freshCountdown =
    some ((sourceTrace (countdownPoll 3) 4 .start).1, ⟨fusedLabel, some 0⟩) := rfl

theorem compiled_countdown_three_then_fused (extra : Nat) :
    trace (pollFrame emittedCountdown false 3 0) (extra + 4) freshCountdown =
      some ([some 3, some 2, some 1, none] ++ List.replicate extra none, ⟨fusedLabel, some 0⟩) := by
  rw [trace_append, compiled_countdown_three]
  change (trace (pollFrame emittedCountdown false 3 0) extra ⟨fusedLabel, some 0⟩).bind
    (fun result => some ([some 3, some 2, some 1, none] ++ result.1, result.2)) = _
  rw [compiled_countdown_stays_fused]
  rfl

example : trace (pollFrame emittedCountdown false (-2) 0) 2 freshCountdown =
    some ([none, none], ⟨fusedLabel, some (-2)⟩) := rfl

-- Reversing the actual comparison operands completes a positive counter
-- immediately, even though all publication and spill stores are unchanged.
example : pollFrame reversedGuard false 3 0 freshCountdown =
    some (none, ⟨fusedLabel, some 3⟩) := rfl

example : (pollFrame reversedGuard false 3 0 freshCountdown).map Prod.fst ≠
    some (countdownPoll 3 .start).1 := by decide
