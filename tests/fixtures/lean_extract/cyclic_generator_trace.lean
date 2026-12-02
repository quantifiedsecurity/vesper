open Vesper.Generator.PollTrace

private inductive SourceState where
  | start
  | afterLow
  | afterHigh
  | finished

-- The source checks its immutable flag at the top of each iteration and
-- suspends after each yield. Completion is absorbing.
private def sourcePoll (enabled : Bool) (low high : Int64) :
    SourceState → Option Int64 × SourceState
  | .start | .afterHigh => if enabled then (some low, .afterLow) else (none, .finished)
  | .afterLow => (some high, .afterHigh)
  | .finished => (none, .finished)

-- Read the active labels from the actual first and second compiled polls.
-- The proofs below check the resulting relation at every source state.
private def afterLowLabel : Int :=
  ((poll emitted true 0 1 initialLabel).map Prod.snd).getD fusedLabel

private def afterHighLabel : Int :=
  ((poll emitted true 0 1 afterLowLabel).map Prod.snd).getD fusedLabel

private def encode : SourceState → Int
  | .start => initialLabel
  | .afterLow => afterLowLabel
  | .afterHigh => afterHighLabel
  | .finished => fusedLabel

private theorem poll_agrees (enabled : Bool) (low high : Int64) (state : SourceState) :
    poll emitted enabled low high (encode state) =
      some ((sourcePoll enabled low high state).1, encode (sourcePoll enabled low high state).2) := by
  cases state <;> cases enabled <;> rfl

theorem compiled_cyclic_generator_trace (enabled : Bool) (low high : Int64) (count : Nat) :
    trace (poll emitted enabled low high) count initialLabel =
      some ((sourceTrace (sourcePoll enabled low high) count .start).1,
        encode (sourceTrace (sourcePoll enabled low high) count .start).2) :=
  trace_correspondence encode (poll emitted enabled low high) (sourcePoll enabled low high)
    (poll_agrees enabled low high) count .start

-- A valid but wrong label repeats the first item. This control distinguishes
-- data and trace correspondence from the earlier phase certificate.
example : (trace (poll wrongResume true 0 1) 2 initialLabel).map Prod.fst =
    some [some 0, some 0] := rfl

example : (trace (poll wrongResume true 0 1) 2 initialLabel).map Prod.fst ≠
    some (sourceTrace (sourcePoll true 0 1) 2 .start).1 := by decide

-- Changing capture reads reverses the observations while preserving the
-- resume state after the same two polls.
example : trace (poll swappedPayloads true 0 1) 2 initialLabel =
    some ([some 1, some 0], afterHighLabel) := rfl

example : (trace (poll swappedPayloads true 0 1) 2 initialLabel).map Prod.fst ≠
    some (sourceTrace (sourcePoll true 0 1) 2 .start).1 := by decide
