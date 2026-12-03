namespace Vesper.OwnedEffectProof

-- Exceptions run outside the state used for inout writeback, so the caller
-- can observe and repoll the frame left behind by a non-resuming handler.
private abbrev Handler (E : Type) := ExceptT E (StateM Frame)

private def handled (measure check : UInt64 → Except E UInt64)
    (frame : Frame) : Except E (Option Ticket × Frame) × Frame :=
  letI : Effect_Measure (Handler E) := ⟨fun n => ExceptT.mk (pure (measure n))⟩
  letI : Effect_Check (Handler E) := ⟨fun n => ExceptT.mk (pure (check n))⟩
  ((«_generator_frame_observed::next» frame (fun f => set f) : Handler E _).run).run frame

theorem abort_measure (check : UInt64 → Except E UInt64) (error : E) (t : Ticket) :
    handled (fun _ => .error error) check (observed t) = (.error error, encode .idle) := rfl

theorem abort_check (measured : UInt64) (error : E) (t : Ticket) :
    handled (fun _ => .ok measured) (fun _ => .error error) (observed t) =
      (.error error, encode .idle) := rfl

theorem repoll_after_abort (measure check : UInt64 → Except E UInt64) :
    handled measure check (encode .idle) = (.ok (none, encode .idle), encode .idle) := rfl

end Vesper.OwnedEffectProof
