open Vesper.Generator.PollTrace

private theorem source_threshold_zero : sourceThreshold = 0 := by decide

private inductive CountdownState where
  | start
  | afterYield (current : Int64)
  | finished (current : Int64)

private def currentAt (start : Int64) : CountdownState → Option Int64
  | .start => some start
  | .afterYield previous => some (previous + sourceStride)
  | .finished _ => none

private def pollValue (current : Int64) : Option Int64 × CountdownState :=
  if sourceThreshold < current then (some current, .afterYield current) else (none, .finished current)

private def countdownPoll (start : Int64) (state : CountdownState) : Option Int64 × CountdownState :=
  match currentAt start state with
  | none => (none, state)
  | some current => pollValue current

private def freshCountdown : Frame := ⟨countdownEntry, none⟩

private def encodeCountdown : CountdownState → Frame
  | .start => freshCountdown
  | .afterYield current => ⟨countdownResume, some current⟩
  | .finished current => ⟨fusedLabel, some current⟩

private def countdownTree (current : Scalar) : PollResult :=
  .compare (.literal sourceThreshold.toInt) current
    (.returned (some current) ⟨countdownResume, some current⟩)
    (.returned none ⟨fusedLabel, some current⟩)

private theorem compiled_first_tree :
    pollTree emittedCountdown false countdownEntry false = countdownTree (.captured .low) := rfl

theorem compiled_countdown_first_poll (start : Int64) :
    pollFrame emittedCountdown false start 0 freshCountdown =
      if decide (0 < start) then some (some start, ⟨countdownResume, some start⟩)
      else some (none, ⟨fusedLabel, some start⟩) := by
  change (pollTree emittedCountdown false countdownEntry false).observe ⟨start, 0, none⟩ = _
  rw [compiled_first_tree]
  rfl

private theorem compiled_resumed_tree :
    pollTree emittedCountdown false countdownResume true =
      countdownTree (.wrappingAdd .initialSaved (.literal sourceStride.toInt)) := rfl

private theorem observe_countdown_tree (inputs : Inputs) (current : Scalar) (value : Int64)
    (evaluated : current.eval inputs = some value) :
    (countdownTree current).observe inputs =
      if decide (0 < value) then some (some value, ⟨countdownResume, some value⟩)
      else some (none, ⟨fusedLabel, some value⟩) := by
  have zero : (Scalar.literal 0).eval inputs = some 0 := rfl
  change (PollResult.compare (.literal 0) current _ _).observe inputs = _
  simp only [PollResult.observe, zero, evaluated, Option.mapM_some, Option.mapM_none]
  rfl

private theorem observe_poll_value (value : Int64) :
    (if decide (0 < value) then some (some value, ⟨countdownResume, some value⟩)
      else some (none, ⟨fusedLabel, some value⟩)) =
    some ((pollValue value).1, encodeCountdown (pollValue value).2) := by
  by_cases positive : 0 < value <;> simp [pollValue, source_threshold_zero, encodeCountdown, positive]

private theorem countdown_poll_agrees (start : Int64) (state : CountdownState) :
    pollFrame emittedCountdown false start 0 (encodeCountdown state) =
      some ((countdownPoll start state).1, encodeCountdown (countdownPoll start state).2) := by
  cases state with
  | start =>
    change pollFrame emittedCountdown false start 0 freshCountdown = _
    rw [compiled_countdown_first_poll]
    exact observe_poll_value start
  | afterYield previous =>
    change (pollTree emittedCountdown false countdownResume true).observe ⟨start, 0, some previous⟩ = _
    rw [compiled_resumed_tree]
    have decremented : (Scalar.wrappingAdd .initialSaved (.literal sourceStride.toInt)).eval
        ⟨start, 0, some previous⟩ = some (previous + sourceStride) := by
      change some (previous + Int64.ofInt sourceStride.toInt) = _
      rw [Int64.ofInt_toInt]
    rw [observe_countdown_tree _ _ _ decremented]
    exact observe_poll_value (previous + sourceStride)
  | finished _ => rfl

theorem compiled_countdown_trace (start : Int64) (count : Nat) :
    trace (pollFrame emittedCountdown false start 0) count freshCountdown =
      some ((sourceTrace (countdownPoll start) count .start).1,
        encodeCountdown (sourceTrace (countdownPoll start) count .start).2) :=
  trace_correspondence encodeCountdown (pollFrame emittedCountdown false start 0) (countdownPoll start)
    (countdown_poll_agrees start) count .start

theorem compiled_countdown_terminal_resume (start : Int64) :
    pollFrame emittedCountdown false start 0 ⟨countdownResume, some 1⟩ =
      some (none, ⟨fusedLabel, some 0⟩) := rfl

private def countdownItems : Nat → List (Option Int64)
  | 0 => [none]
  | n + 1 => some (Int64.ofInt (n + 1 : Nat)) :: countdownItems n

-- Expose one poll while keeping the rest of the trace folded for induction.
private theorem countdown_step (start : Int64) (n : Nat) (state : CountdownState) :
    sourceTrace (countdownPoll start) (n + 1) state =
      let poll := countdownPoll start state
      let rest := sourceTrace (countdownPoll start) n poll.2
      (poll.1 :: rest.1, rest.2) := rfl

private theorem exact_countdown (start : Int64) (n : Nat) (state : CountdownState) (current : Int64)
    (atCurrent : currentAt start state = some current) (value : current.toInt = n) :
    sourceTrace (countdownPoll start) (n + 1) state = (countdownItems n, .finished 0) := by
  induction n generalizing state current with
  | zero =>
    have isZero : current = 0 := Int64.toInt.inj (by simpa [Int64.toInt_zero] using value)
    subst current
    simp [sourceTrace, countdownItems, countdownPoll, pollValue, source_threshold_zero, atCurrent]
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
    have emit : countdownPoll start state = (some current, .afterYield current) := by
      simp only [countdownPoll, atCurrent, pollValue, source_threshold_zero, ite_eq_left positive]
    rw [countdown_step, emit]
    simp only [rest, countdownItems]
    rw [represented]

-- The source count is exact for every representable nonnegative start.
theorem source_countdown_terminates (start : Int64) (n : Nat) (value : start.toInt = n) :
    sourceTrace (countdownPoll start) (n + 1) .start = (countdownItems n, .finished 0) :=
  exact_countdown start n .start start rfl value

theorem compiled_countdown_terminates (start : Int64) (n : Nat) (value : start.toInt = n) :
    trace (pollFrame emittedCountdown false start 0) (n + 1) freshCountdown =
      some (countdownItems n, ⟨fusedLabel, some 0⟩) := by
  rw [compiled_countdown_trace, source_countdown_terminates start n value]
  rfl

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

theorem compiled_countdown_nonpositive (start : Int64) (notPositive : ¬ 0 < start)
    (extra : Nat) :
    trace (pollFrame emittedCountdown false start 0) (extra + 1) freshCountdown =
      some (List.replicate (extra + 1) none, ⟨fusedLabel, some start⟩) := by
  have inactive : ¬ decide (0 < start) = true := by
    simpa only [decide_eq_true_eq] using notPositive
  rw [trace_succ, compiled_countdown_first_poll, ite_eq_right inactive]
  change (trace (pollFrame emittedCountdown false start 0) extra ⟨fusedLabel, some start⟩).bind
    (fun result => some (none :: result.1, result.2)) = _
  rw [compiled_countdown_stays_fused]
  rfl

private theorem trace_append (step : State → Option (Item × State))
    (before after : Nat) (state : State) :
    trace step (after + before) state = (do
      let (front, mid) ← trace step before state
      let (back, final) ← trace step after mid
      pure (front ++ back, final)) := by
  induction before generalizing state with
  | zero =>
    change trace step after state = (trace step after state).bind (fun result => some result)
    cases trace step after state <;> rfl
  | succ n ih =>
    change trace step ((after + n) + 1) state = _
    rw [trace_succ, trace_succ step n]
    cases performed : step state with
    | none => rfl
    | some result =>
      obtain ⟨item, next⟩ := result
      change (trace step (after + n) next).bind (fun r => some (item :: r.1, r.2)) = _
      rw [ih]
      cases front : trace step n next with
      | none => simp [front]
      | some result =>
        obtain ⟨_, mid⟩ := result
        cases evaluated : trace step after mid <;> simp [front, evaluated]

-- Replay all three source yields and the completion poll from compiled IR.
example :
    trace (pollFrame emittedCountdown false 3 0) 4 freshCountdown =
    some ((sourceTrace (countdownPoll 3) 4 .start).1, ⟨fusedLabel, some 0⟩) := rfl

theorem compiled_countdown_then_fused (start : Int64) (n extra : Nat) (value : start.toInt = n) :
    trace (pollFrame emittedCountdown false start 0) (extra + (n + 1)) freshCountdown =
      some (countdownItems n ++ List.replicate extra none, ⟨fusedLabel, some 0⟩) := by
  rw [trace_append, compiled_countdown_terminates start n value]
  change (trace (pollFrame emittedCountdown false start 0) extra ⟨fusedLabel, some 0⟩).bind
    (fun result => some (countdownItems n ++ result.1, result.2)) = _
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
