-- The compiler emits these private state constructors and the next method
-- from linear_generator.ves. Decode each concrete state into the model.
private def decodeTickets
    (frame : Vesper.«_generator_frame_tickets») :
    Vesper.Generator.Continuation (Option Vesper.Ticket) :=
  match frame.«$generator_state» with
  | .«_generator_continuation__generator_frame_tickets_Step_0» => .active 0 none
  | .«_generator_continuation__generator_frame_tickets_Step_1» ticket => .active 1 (some ticket)
  | .«_generator_continuation__generator_frame_tickets_Step_2» ticket => .active 2 (some ticket)
  | .«_generator_continuation__generator_frame_tickets_Done» => .idle

private def ticketStep : Nat → Option Vesper.Ticket →
    Vesper.Generator.Step (Option Vesper.Ticket) Vesper.Ticket Empty
  | 2, some ticket => .yielded ⟨20⟩ 1 (some ticket)
  | 1, some ticket => .yielded ticket 0 none
  | _, _ => .finished

-- Check the actual extracted body for all frame constructors, including
-- both completion states and arbitrary data in the active payloads.
example (frame : Vesper.«_generator_frame_tickets») :
    let (item, updated) := Vesper.«_generator_frame_tickets::next» frame
    (Except.ok item, decodeTickets updated) =
      Vesper.Generator.nextContinuation ticketStep (decodeTickets frame) := by
  cases frame with
  | mk state => cases state <;> rfl

example : Vesper.«_generator_frame_tickets::$generator_exhaust»
    ⟨.«_generator_continuation__generator_frame_tickets_Done»⟩ = () := rfl
