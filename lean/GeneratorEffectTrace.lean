namespace Vesper.Generator.EffectTrace

-- The effect signature may use a different result type for every request.
-- A yielded value is distinct from the state retained by the generator.
inductive Poll (Request : Type) (Answer : Request → Type) (Item State : Type) where
  | finished
  | yielded (value : Item) (rest : State)
  | perform (request : Request) (resume : Answer request → Poll Request Answer Item State)

def Poll.run {Frame : Type} [Monad m] (publishIdle : m Unit) (handle : (q : Req) → m (Ans q))
    (idle : Frame) (encode : State → Frame) :
    Poll Req Ans Item State → m (Option Item × Frame)
  | .finished => pure (none, idle)
  | .yielded item rest => pure (some item, encode rest)
  | .perform q k => do
    publishIdle
    let result ← handle q
    (k result).run publishIdle handle idle encode

-- When a child finishes, delegation begins the parent's remaining work in
-- this poll. A child suspension returns its item and saves the child state.
def Poll.delegate (saveChild : Child → Parent) (after : Poll Req Ans Item Parent) :
    Poll Req Ans Item Child → Poll Req Ans Item Parent
  | .finished => after
  | .yielded item rest => .yielded item (saveChild rest)
  | .perform q k => .perform q (fun result => Poll.delegate saveChild after (k result))

theorem run_delegate {Frame : Type} [Monad m] [LawfulMonad m]
    (publish : m Unit) (handle : (q : Req) → m (Ans q))
    (save : Child → Parent) (after : Poll Req Ans Item Parent)
    (idle : Frame) (encode : Parent → Frame) (child : Poll Req Ans Item Child) :
    Poll.run (Ans := Ans) publish handle idle encode (Poll.delegate save after child) = (do
      let result ← Poll.run (Ans := Ans) publish handle (none : Option Child) some child
      match result with
      | (some item, some rest) => pure (some item, encode (save rest))
      | _ => Poll.run (Ans := Ans) publish handle idle encode after) := by
  induction child with
  | finished => simp [Poll.delegate, Poll.run]
  | yielded => simp [Poll.delegate, Poll.run]
  | perform q k ih => simp [Poll.delegate, Poll.run, bind_assoc, ih]

def polls [Monad m] (step : State → m (Item × State)) : Nat → State → m (List Item × State)
  | 0, state => pure ([], state)
  | n + 1, state => do
    let (item, next) ← step state
    let (rest, final) ← polls step n next
    pure (item :: rest, final)

theorem polls_correspond {Source Frame Item : Type} {m : Type → Type} [Monad m] [LawfulMonad m] (encode : Source → Frame)
    (source : Source → m (Item × Source)) (compiled : Frame → m (Item × Frame))
    (step : ∀ s, compiled (encode s) = (do
      let (item, next) ← source s
      pure (item, encode next)))
    (n : Nat) (s : Source) :
    polls compiled n (encode s) = (do
      let (items, final) ← polls source n s
      pure (items, encode final)) := by
  induction n generalizing s with
  | zero => simp [polls]
  | succ n ih => simp [polls, step, ih]

end Vesper.Generator.EffectTrace
