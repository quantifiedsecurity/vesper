-- Closed-world delegation (§8.6). A tag selects both the concrete cursor
-- type and its pure polling method. The payload is replaced after each poll,
-- including one that signals exhaustion.
namespace Vesper.Generator.Delegation

variable {count : Nat} {Item : Type} {Cursor : Fin count → Type}

abbrev Object (Cursor : Fin count → Type) := (tag : Fin count) × Cursor tag

def dispatch (poll : (tag : Fin count) → Cursor tag → Option Item × Cursor tag)
    (object : Object Cursor) : Option Item × Object Cursor :=
  match object with
  | ⟨tag, cursor⟩ =>
    let (item, updated) := poll tag cursor
    (item, ⟨tag, updated⟩)

-- A bounded consumer can stop at a yield and resume later. Stop at the
-- first None, returning the cursor that must be written back to the caller.
def consume {State : Type} (next : State → Option Item × State) :
    Nat → State → List Item × State
  | 0, state => ([], state)
  | fuel + 1, state =>
    match next state with
    | (none, updated) => ([], updated)
    | (some item, updated) =>
      let (rest, final) := consume next fuel updated
      (item :: rest, final)

theorem delegation_preserves_trace_and_cursor
    (poll : (tag : Fin count) → Cursor tag → Option Item × Cursor tag)
    (tag : Fin count) (fuel : Nat) (cursor : Cursor tag) :
    consume (dispatch poll) fuel ⟨tag, cursor⟩ =
      let result := consume (poll tag) fuel cursor
      (result.1, ⟨tag, result.2⟩) := by
  induction fuel generalizing cursor with
  | zero => rfl
  | succ fuel ih =>
    obtain ⟨item, updated, h⟩ : ∃ item updated, poll tag cursor = (item, updated) :=
      ⟨_, _, rfl⟩
    cases item <;> simp [consume, dispatch, h, ih updated]

theorem exhausted_delegate_stays_exhausted
    (poll : (tag : Fin count) → Cursor tag → Option Item × Cursor tag)
    (tag : Fin count) (cursor : Cursor tag)
    (done : poll tag cursor = (none, cursor)) (fuel : Nat) :
    consume (dispatch poll) fuel ⟨tag, cursor⟩ = ([], ⟨tag, cursor⟩) := by
  cases fuel <;> simp [consume, dispatch, done]

end Vesper.Generator.Delegation

#print axioms Vesper.Generator.Delegation.delegation_preserves_trace_and_cursor
#print axioms Vesper.Generator.Delegation.exhausted_delegate_stays_exhausted
