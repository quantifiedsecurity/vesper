import ExtractorSoundness

/-! Input binding for checked extraction. The quoted integer JSON tree is
    the artifact boundary. Its decoding is checked by kernel reduction.
    An invalid tree produces a decoding error distinct from the absence of
    an execution result. Parsing the original JSON text remains external. -/
namespace Vesper.ExtractorSoundness
open Vesper.Generator Vesper.Generator.OwnedIR

def invokeInput (tree : Intake.J) (names : List String) (fuel : Nat)
    (name : String) (args : List Value) (watch : String → String → Bool := fun _ _ => false) :
    Except String (Option Result) :=
  (decodeProgram ticketPatternDepth names tree).map fun program => invoke program fuel name args watch

theorem invocation_checked {tree : Intake.J} {names : List String} {program : Program}
    (decoded : decodeProgram ticketPatternDepth names tree = .ok program)
    (fuel : Nat) (name : String) (args : List Value) (watch : String → String → Bool) :
    invokeInput tree names fuel name args watch =
      .ok (invokeEmitted program fuel name args watch) := by
  rw [invokeInput, decoded, invocation_correspondence]
  rfl

theorem invocation_checked_iff {tree : Intake.J} {names : List String} {program : Program}
    (decoded : decodeProgram ticketPatternDepth names tree = .ok program)
    (fuel : Nat) (name : String) (args : List Value) (watch : String → String → Bool)
    (outcome : Option Result) :
    invokeInput tree names fuel name args watch = .ok outcome ↔
      invokeEmitted program fuel name args watch = outcome := by
  rw [invocation_checked decoded, Except.ok.injEq]

theorem wrong_program_rejected {tree : Intake.J} {names : List String} {program : Program}
    (decoded : decodeProgram ticketPatternDepth names tree = .ok program)
    {proposed : Program} (wrong : proposed ≠ program) :
    decodeProgram ticketPatternDepth names tree ≠ .ok proposed := by
  rw [decoded]
  exact fun h => wrong (Except.ok.inj h.symm)

theorem missing_functions_rejected (name : String) (fuel : Nat) (args : List Value) :
    invokeInput (.object []) [name] fuel name args = .error "missing field functions" := rfl

#print axioms invocation_checked_iff
#print axioms wrong_program_rejected
#print axioms missing_functions_rejected

end Vesper.ExtractorSoundness
