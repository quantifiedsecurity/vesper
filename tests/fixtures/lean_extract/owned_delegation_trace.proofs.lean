namespace Vesper.Generator.OwnedIR

private abbrev parent := "_generator_frame_delegated"
private abbrev child := "_generator_frame_tickets"

-- The source yields its freshly constructed tickets, transfers the captured
-- ticket, and finishes. The parent delegates without adding yields.
private inductive Progress where
  | initial (last : UInt64)
  | suspended (emitted : Fin freshTickets.length) (last : UInt64)
  | spent
  | idle

private def ticket (n : UInt64) := Value.data "Ticket" [("amount", .word n)]
private def frame (name state : String) (args : List Value) : Value :=
  let continuation := "_generator_continuation_" ++ name
  let tag := continuation ++ "::" ++ continuation ++ "_" ++ state
  let payloads := args.zipIdx.map (fun (v,i) => (toString i,v))
  .data name [("$generator_state",.data tag payloads)]

private def encode : Progress → Value
  | .initial n => frame parent "Step_3" [ticket n]
  | .suspended i n => frame parent "Step_2"
      [frame child ("Step_" ++ toString (freshTickets.length - i.val)) [ticket n]]
  | .spent => frame parent "Step_2" [frame child "Step_0" []]
  | .idle => frame parent "Done" []

private def offer (index : Nat) (n : UInt64) : Option UInt64 × Progress :=
  if h : index < freshTickets.length then
    (some freshTickets[index], .suspended ⟨index,h⟩ n)
  else (some n, .spent)

private def source : Progress → Option UInt64 × Progress
  | .initial n => offer 0 n
  | .suspended i n => offer (i.val + 1) n
  | .spent | .idle => (none, .idle)

private def item : Option UInt64 → Value
  | none => .data "Option::None" []
  | some n => .data "Option::Some" [("0", ticket n)]

-- Fuel bounds internal jumps and calls for one poll, independently of its
-- input, how many times the frame has been polled, or the requested trace.
private def pollBudget : Nat := 32

private def watchWitness (caller callee : String) :=
  caller == parent ++ "::next" && callee == child ++ "::$generator_exhaust"

private def witnesses : Progress → List (List Value)
  | .spent => [[frame child "Done" []]]
  | _ => []

set_option maxRecDepth 65536
set_option maxHeartbeats 4000000

private theorem constructor_agrees (n : UInt64) :
    invoke ownedProgram pollBudget "delegated" [ticket n] =
      some ⟨encode (.initial n), [], []⟩ := by rfl

private theorem next_agrees (p : Progress) :
    invoke ownedProgram pollBudget (parent ++ "::next") [encode p] watchWitness =
      some ⟨item (source p).1, [encode (source p).2], witnesses p⟩ := by
  cases p with
  | initial | spent | idle => rfl
  | suspended i n =>
    revert i
    repeat' first | exact fun i => Fin.elim0 i | apply Fin.cases <;> first | rfl | skip

private def compiled (f : Value) : Option ((Value × List (List Value)) × Value) := do
  let r ← invoke ownedProgram pollBudget (parent ++ "::next") [f] watchWitness
  let [rest] := r.outputs | none
  return ((r.value, r.calls), rest)

private def observe (p : Progress) :
    Option ((Value × List (List Value)) × Progress) :=
  some ((item (source p).1, witnesses p), (source p).2)

-- Compare every prefix, including prefixes ending while the child still
-- owns the captured ticket and all repeated polls after exhaustion.
private theorem trace_agrees (count : Nat) (capture : UInt64) :
    EffectTrace.polls compiled count (encode (.initial capture)) = (do
      let (items, rest) ← EffectTrace.polls observe count (.initial capture)
      pure (items, encode rest)) := by
  apply EffectTrace.polls_correspond encode observe compiled
  intro p
  simp [compiled, observe, next_agrees]

private def pending : Progress → List UInt64
  | .initial n => freshTickets ++ [n]
  | .suspended i n => freshTickets.drop (i.val + 1) ++ [n]
  | .spent | .idle => []

private theorem source_residual (p : Progress) :
    (source p).1 = (pending p).head? ∧ pending (source p).2 = (pending p).tail := by
  cases p with
  | initial | spent | idle => exact ⟨rfl,rfl⟩
  | suspended i n =>
    revert i
    repeat' first | exact fun i => Fin.elim0 i | apply Fin.cases <;> first | exact ⟨rfl,rfl⟩ | skip

private def sourceItems : Nat → List UInt64 → List Value
  | 0, _ => []
  | n+1, xs => item xs.head? :: sourceItems n xs.tail

private def compiledItems (program : Program) : Nat → Value → Option (List Value)
  | 0, _ => some []
  | n+1, f => do
    let r ← invoke program pollBudget (parent ++ "::next") [f] watchWitness
    let [rest] := r.outputs | none
    return r.value :: (← compiledItems program n rest)

private theorem compiled_residual (count : Nat) (p : Progress) :
    compiledItems ownedProgram count (encode p) = some (sourceItems count (pending p)) := by
  induction count generalizing p with
  | zero => rfl
  | succ n ih => simp [compiledItems, next_agrees, ih, sourceItems,
                       (source_residual p).1, (source_residual p).2]

private theorem raw_trace_corresponds (count : Nat) (capture : UInt64) :
    (rawCompiled.toOption.bind fun program => do
      let initial ← invoke program pollBudget "delegated" [ticket capture]
      compiledItems program count initial.value) =
    (rawSourceYields.toOption.map fun literals => sourceItems count (literals ++ [capture])) := by
  rw [programChecked, sourceChecked]
  change (invoke ownedProgram pollBudget "delegated" [ticket capture]).bind
    (fun initial => compiledItems ownedProgram count initial.value) = _
  rw [constructor_agrees]
  exact compiled_residual count (.initial capture)

-- Erasing the parent's child-exhaust call leaves the yielded items
-- unchanged. The witness observation still distinguishes that lowering.
private def skipWitness : Program := ownedProgram.map fun (name, f) =>
  (name, { f with blocks := f.blocks.map fun b => { b with code := b.code.map fun (dst, op) =>
    match op with
    | .call callee _ => (dst, if watchWitness name callee then .unit else op)
    | _ => (dst, op) } })

private theorem lost_witness_is_observable :
    (invoke skipWitness pollBudget (parent ++ "::next") [encode .spent] watchWitness).map Result.calls =
      some [] ∧ witnesses .spent ≠ [] := by
  exact ⟨rfl, by intro h; cases h⟩

end Vesper.Generator.OwnedIR
