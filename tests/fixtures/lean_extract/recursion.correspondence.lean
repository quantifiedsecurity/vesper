import ExtractorSoundness
import VesperExtracted.Recursion
import VesperExtracted.RecursionInput

namespace VesperProofs.Recursion

open Vesper.Generator.OwnedIR

private def sourceDrain (fuel : Nat) (n : UInt64) : Option Result :=
  invoke sourceProgram fuel "drain_state" [.word n]

private def output (n : UInt64) : Result := ⟨.word n, [.word n], []⟩

private def resume (result : Result) : Option Result :=
  match result.outputs with
  | [value] => some ⟨result.value, [value], result.calls⟩
  | _ => none

private theorem assign_word (a b : UInt64) :
    put [("n", .word a)] ("n", []) (.word b) = some [("n", .word b)] := rfl

private theorem subtract_one (n : UInt64) :
    WordWidth.apply .bits64 (.wrap .sub) n 1 = n - 1 := rfl

private theorem source_step (fuel : Nat) (n : UInt64) :
    sourceDrain (fuel + 3) n =
      if n = 0 then some (output 0)
      else (sourceDrain (fuel + 1) (n - 1)).bind resume := by
  by_cases zero : n = 0
  · subst n
    rfl
  · rw [ite_eq_right zero]
    conv =>
      lhs
      simp [sourceDrain, invoke, invokeWith, invokeWithSemantics, sourceProgram, Option.bind, guard]
      rw [run_succ]
      simp [runStep, evalSourceBlock, blockStep, field, List.lookup, Option.bind, guard, zero]
      rw [run_succ]
      simp [runStep, evalSourceBlock, blockStep, field, List.lookup, Option.bind, guard, assign_word,
        subtract_one, show (Access.inoutArg == Access.inoutArg) = true from rfl] <;> rfl
    conv =>
      lhs
      pattern run _ _ _ _ (fuel + 1) _ 0 _
      change sourceDrain (fuel + 1) (n - 1)
    generalize sourceDrain (fuel + 1) (n - 1) = child
    cases child with
    | none => rfl
    | some result =>
      rcases result with ⟨value, outputs, calls⟩
      rcases outputs with _ | ⟨updated, _ | ⟨extra, rest⟩⟩
      · rfl
      · rfl
      · rfl

private theorem source_small (fuel : Nat) (n : UInt64) (small : fuel < 3) :
    sourceDrain fuel n = none := by
  have casesFuel : fuel = 0 ∨ fuel = 1 ∨ fuel = 2 := by omega
  rcases casesFuel with rfl | rfl | rfl
  · rfl
  all_goals
    by_cases zero : n = 0
    · subst n
      rfl
    · simp [sourceDrain, invoke, invokeWith, invokeWithSemantics, sourceProgram,
        run_succ, runStep, evalSourceBlock, blockStep, field, List.lookup, Option.bind, guard,
        returnValues, assign_word, subtract_one, zero,
        show (Access.inoutArg == Access.inoutArg) = true from rfl] <;> rfl

/-- The branch and recursive call lower the next call's fuel by two.
The base case needs fuel three for its branch, jump and return. -/
private theorem source_fuel_exact (fuel : Nat) (n : UInt64) :
    sourceDrain fuel n = if 2 * n.toNat + 3 ≤ fuel then some (output 0) else none := by
  induction fuel using Nat.strongRecOn generalizing n with
  | ind fuel ih =>
    by_cases small : fuel < 3
    · rw [source_small fuel n small, ite_eq_right]
      omega
    · obtain ⟨remaining, rfl⟩ : ∃ remaining, fuel = remaining + 3 :=
        ⟨fuel - 3, by omega⟩
      rw [source_step]
      by_cases zero : n = 0
      · subst n
        simp
      · rw [ite_eq_right zero, ih (remaining + 1) (by omega)]
        have nonzero : n.toNat ≠ 0 := fun h => zero (UInt64.toNat_inj.mp h)
        have threshold : 2 * (n - 1).toNat + 3 ≤ remaining + 1 ↔
            2 * n.toNat + 3 ≤ remaining + 3 := by
          rw [countdown_sub n zero]
          omega
        simp only [threshold]
        split <;> rfl

private theorem measured_zero (n : UInt64) : drainMeasured n = 0 := by
  induction n using drainMeasured.induct <;> rw [drainMeasured] <;> simp_all

private def returnedTuple (result : Result) : Option (UInt64 × UInt64) :=
  match result.value, result.outputs with
  | .word answer, [.word counter] => some (answer, counter)
  | _, _ => none

theorem source_completes_iff (fuel : Nat) (n : UInt64) :
    (invoke sourceProgram fuel "drain_state" [.word n]).isSome ↔
      2 * n.toNat + 3 ≤ fuel := by
  change (sourceDrain fuel n).isSome ↔ _
  rw [source_fuel_exact]
  split <;> simp_all

/-- One extracted recursion step accounts for two PlaceIR steps, with one
additional step for the PlaceIR return continuation. -/
theorem source_matches_extracted (fuel : Nat) (n : UInt64) :
    (invoke sourceProgram (2 * fuel + 1) "drain_state" [.word n]).bind returnedTuple =
      Vesper.«drain_state$fuel» (m := Option) fuel n := by
  change (sourceDrain (2 * fuel + 1) n).bind returnedTuple = _
  rw [source_fuel_exact, drain_state_fuel_exact, measured_zero]
  have threshold : 2 * n.toNat + 3 ≤ 2 * fuel + 1 ↔ n.toNat < fuel := by omega
  simp only [threshold]
  split <;> rfl

theorem model_matches_extracted (fuel : Nat) (n : UInt64) :
    (Vesper.ExtractorSoundness.invokeEmitted sourceProgram (2 * fuel + 1) "drain_state"
      [.word n]).bind returnedTuple = Vesper.«drain_state$fuel» (m := Option) fuel n := by
  rw [Vesper.ExtractorSoundness.invocation_correspondence]
  exact source_matches_extracted fuel n

open Vesper.ExtractorSoundness.MeasuredCalls (runFuel runFuel_succ)

/-- The non-tail recursive length function consumes its list and resumes
the caller with the result of the recursive call. -/
noncomputable def listRank : Vesper.List → Nat :=
  Vesper.List.rec (motive := fun _ => Nat) 0 (fun _ _ depth => depth + 1)

private noncomputable def listWord : Vesper.List → Value :=
  Vesper.List.rec (motive := fun _ => Value) (.data "List::Nil" [])
    (fun head _ tail => .data "List::Cons" [("head", .word head), ("tail", tail)])

private noncomputable def listBody : Vesper.ExtractorSoundness.MeasuredCalls.ProgramBody listRank UInt64
  | .Nil => .done 0
  | .Cons _ tail => .call tail (Nat.lt_succ_self _) (fun len => .done (1 + len))

theorem list_fuel_model (fuel : Nat) (xs : Vesper.List) :
    Vesper.«length$fuel» (m := Option) fuel xs = runFuel listBody fuel xs := by
  induction fuel generalizing xs with
  | zero => rfl
  | succ fuel ih =>
    cases xs with
    | Nil => rfl
    | Cons head tail =>
      rw [Vesper.«length$fuel», runFuel_succ]
      change ((Vesper.«length$fuel» (m := Option) fuel tail).bind (fun n => some (1 + n))) =
        (runFuel listBody fuel tail).bind (fun n => some (1 + n))
      rw [ih]

private def lengthResult (len : UInt64) : Result := ⟨.word len, [], []⟩

private def lengthFn : Function :=
  (sourceProgram.lookup "length").getD ⟨"", [], []⟩

private theorem length_call_block : lengthFn.blocks[3]? = some
    ⟨[], [(6, .bind (.data "List::Cons" [("head", .bind "$slot4_head"), ("tail", .bind "$slot5_tail")]) 0),
          (7, .word 1), (8, .read .sink ("$slot5_tail", [])),
          (9, .call "length" [⟨.sink, 8, some ("$slot5_tail", [])⟩]),
          (10, .arithmetic .bits64 (.wrap .add) 7 9)], .jump 1 [10]⟩ := rfl

private theorem bind_list (fuel : Nat) (head : UInt64) (tail : Vesper.List) :
    bindPat (fuel + 2)
      (.data "List::Cons" [("head", .bind "$slot4_head"), ("tail", .bind "$slot5_tail")])
      (listWord (.Cons head tail)) =
    some [("$slot4_head", .word head), ("$slot5_tail", listWord tail)] := rfl

theorem list_source_matches_extracted (fuel : Nat) (xs : Vesper.List) :
    invoke sourceProgram (2 * fuel + 1) "length" [listWord xs] =
      (Vesper.«length$fuel» (m := Option) fuel xs).map lengthResult := by
  induction fuel generalizing xs with
  | zero => cases xs <;> rfl
  | succ fuel ih =>
    rw [show 2 * (fuel + 1) + 1 = (2 * fuel + 1) + 2 by omega]
    cases xs with
    | Nil => rfl
    | Cons head tail =>
      rw [Vesper.«length$fuel»]
      change run evalSourceBlock returnValues sourceProgram (fun _ _ => false)
        (2 * fuel + 2) lengthFn 3 ⟨[], [(0, listWord (.Cons head tail))], []⟩ = _
      rw [run_succ]
      have fn : sourceProgram.lookup "length" = some lengthFn := rfl
      have params : lengthFn.params = [("l", .sink)] := rfl
      simp [runStep, length_call_block, evalSourceBlock, blockStep, bind_list, List.lookup_cons, guard, field,
        fn, params, show ("$slot5_tail" == "$slot4_head") = false from rfl,
        show (Access.sink == Access.sink) = true from rfl, Option.bind]
      have child := ih tail
      change run evalSourceBlock returnValues sourceProgram (fun _ _ => false)
        (2 * fuel + 1) lengthFn 0 ⟨[("l", listWord tail)], [], []⟩ = _ at child
      rw [child]
      cases Vesper.«length$fuel» (m := Option) fuel tail <;> rfl

theorem list_source_agrees_with_measure (fuel : Nat) (xs : Vesper.List)
    (enough : listRank xs < fuel) :
    invoke sourceProgram (2 * fuel + 1) "length" [listWord xs] =
      (Vesper.ExtractorSoundness.MeasuredCalls.run listBody xs).map lengthResult := by
  rw [list_source_matches_extracted, list_fuel_model,
    Vesper.ExtractorSoundness.MeasuredCalls.runFuel_agrees listBody fuel xs enough]

theorem list_tree_matches_extracted (fuel : Nat) (xs : Vesper.List) :
    Vesper.ExtractorSoundness.invokeInput sourceTree sourceNames (2 * fuel + 1)
      "length" [listWord xs] =
      .ok ((Vesper.«length$fuel» (m := Option) fuel xs).map lengthResult) := by
  rw [Vesper.ExtractorSoundness.invocation_checked (Validation.input_decoded sourceProgram_validated),
    Vesper.ExtractorSoundness.invocation_correspondence, list_source_matches_extracted]

end VesperProofs.Recursion
