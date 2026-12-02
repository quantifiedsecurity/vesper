open Vesper.Generator.PollTrace

private inductive TallyState where
  | start
  | afterYield (current : Int64)

private def tallyPoll (start : Int64) : TallyState → Option Int64 × TallyState
  | .start => (some start, .afterYield start)
  | .afterYield current =>
    let next := current + 1
    (some next, .afterYield next)

private def freshTally : Frame := ⟨tallyEntry, none⟩

private def tallyResume : Int :=
  ((pollFrame emittedTally false 0 0 freshTally).map (fun result => result.2.resume)).getD tallyEntry

private def encodeTally : TallyState → Frame
  | .start => freshTally
  | .afterYield current => ⟨tallyResume, some current⟩

private theorem tally_poll_agrees (start : Int64) (state : TallyState) :
    pollFrame emittedTally false start 0 (encodeTally state) =
      some ((tallyPoll start state).1, encodeTally (tallyPoll start state).2) := by
  cases state <;> rfl

theorem compiled_mutable_scalar_trace (start : Int64) (count : Nat) :
    trace (pollFrame emittedTally false start 0) count freshTally =
      some ((sourceTrace (tallyPoll start) count .start).1,
        encodeTally (sourceTrace (tallyPoll start) count .start).2) :=
  trace_correspondence encodeTally (pollFrame emittedTally false start 0) (tallyPoll start)
    (tally_poll_agrees start) count .start

private def signedMaximum : Int64 := 9223372036854775807
private def signedMinimum : Int64 := -9223372036854775808

example : (trace (pollFrame emittedTally false signedMaximum 0) 2 freshTally).map Prod.fst =
    some [some signedMaximum, some signedMinimum] := by decide

-- Only the operand of the actual wrapping addition changed. The next poll
-- observes the wrong saved scalar and publishes it under the same label.
example : trace (pollFrame wrongStride false 0 0) 2 freshTally =
    some ([some 0, some 2], ⟨tallyResume, some 2⟩) := rfl

example : (trace (pollFrame wrongStride false 0 0) 2 freshTally).map Prod.fst ≠
    some (sourceTrace (tallyPoll 0) 2 .start).1 := by decide
