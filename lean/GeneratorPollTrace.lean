-- An executable projection for polling scalar generators with immutable
-- captures and a single saved scalar slot.
namespace Vesper.Generator.PollTrace

inductive Payload where
  | low
  | high
  deriving DecidableEq

inductive Scalar where
  | literal (value : Int)
  | captured (payload : Payload)
  | initialSaved
  | wrappingAdd (left right : Scalar)
  deriving DecidableEq

structure Inputs where
  low : Int64
  high : Int64
  saved : Option Int64

def Scalar.eval (inputs : Inputs) : Scalar → Option Int64
  | .literal value => some (Int64.ofInt value)
  | .captured .low => some inputs.low
  | .captured .high => some inputs.high
  | .initialSaved => inputs.saved
  | .wrappingAdd left right => do
    let a ← left.eval inputs
    let b ← right.eval inputs
    pure (a + b)

inductive Value where
  | label (value : Int)
  | flag (value : Bool)
  | comparison (left right : Scalar)
  | payload (value : Scalar)
  | item (value : Option Scalar)
  | savedTuple (value : Option Scalar)
  | unit

inductive Op where
  | literal (value : Value)
  | readResume
  | readFlag
  | readPayload (payload : Payload)
  | readSaved
  | readLocal (slot : Nat)
  | writeLocal (slot value : Nat)
  | writeResume (value : Nat)
  | writeSaved (value : Nat)
  | requireLabel (operand : Nat) (label : Int)
  | someItem (payload : Nat)
  | wrapSaved (operand : Nat)
  | restoreSaved (slot operand : Nat)
  | wrappingAdd (left right : Nat)
  | signedLess (left right : Nat)

inductive Guard where
  | any
  | label (expected : Int)
  | hasSaved

inductive Exit where
  | ret (value : Nat)
  | jump (target : Nat) (args : List Nat)
  | branch (condition yes no : Nat)
  | dispatch (value : Nat) (arms : List (Guard × Nat))
  | unreachable

structure Block where
  params : List Nat
  code : List (Nat × Op)
  exit : Exit

abbrev Graph := List Block

private def set (values : Nat → Option Value) (dest : Nat) (value : Value) :
    Nat → Option Value := fun id => if id = dest then some value else values id

structure Frame where
  resume : Int
  saved : Option Int64 := none

structure ScalarFrame where
  resume : Int
  saved : Option Scalar
  deriving DecidableEq

private structure Machine where
  frame : ScalarFrame
  enabled : Bool
  locals : Nat → Option Value := fun _ => none
  values : Nat → Option Value := fun _ => none

private def scalar : Value → Option Scalar
  | .payload value => some value
  | .label value => some (.literal value)
  | _ => none

private def matchesGuard : Guard → Value → Bool
  | .any, _ => true
  | .label expected, .label value => expected == value
  | .hasSaved, .savedTuple payload => payload.isSome
  | _, _ => false

private def evalOp (m : Machine) : Op → Option (Value × Machine)
  | .literal value => some (value, m)
  | .readResume => some (.label m.frame.resume, m)
  | .readFlag => some (.flag m.enabled, m)
  | .readPayload payload => some (.payload (.captured payload), m)
  | .readSaved => some (.item m.frame.saved, m)
  | .readLocal slot => (m.locals slot).map (fun value => (value, m))
  | .writeLocal slot operand => (m.values operand).map (fun value =>
      (.unit, { m with locals := set m.locals slot value }))
  | .writeResume operand => do
    let .label resume ← m.values operand | none
    pure (.unit, { m with frame := { m.frame with resume } })
  | .writeSaved operand => do
    let .item saved ← m.values operand | none
    pure (.unit, { m with frame := { m.frame with saved } })
  | .requireLabel operand label => do
    let .label value ← m.values operand | none
    if value = label then pure (.unit, m) else none
  | .someItem operand => do
    let payload ← (m.values operand).bind scalar
    pure (.item (some payload), m)
  | .wrapSaved operand => do
    let .item saved ← m.values operand | none
    pure (.savedTuple saved, m)
  | .restoreSaved slot operand => do
    let .savedTuple (some payload) ← m.values operand | none
    pure (.unit, { m with locals := set m.locals slot (.payload payload) })
  | .wrappingAdd left right => do
    let a ← (m.values left).bind scalar
    let b ← (m.values right).bind scalar
    pure (.payload (.wrappingAdd a b), m)
  | .signedLess left right => do
    let a ← (m.values left).bind scalar
    let b ← (m.values right).bind scalar
    pure (.comparison a b, m)

private def execute : List (Nat × Op) → Machine → Option Machine
  | [], m => some m
  | (dest, op) :: rest, m => do
    let (value, next) ← evalOp m op
    execute rest { next with values := set next.values dest value }

private def bindArgs (m : Machine) (params : List Nat) (args : List Value) : Option Machine :=
  if params.length = args.length then
    some { m with values := (params.zip args).foldl (fun values (dest, v) => set values dest v) m.values }
  else none

-- Keep scalar tests as a tree until control flow is reduced. The resulting
-- branches are then interpreted with signed machine comparison.
inductive PollResult where
  | unavailable
  | returned (item : Option Scalar) (frame : ScalarFrame)
  | compare (left right : Scalar) (yes no : PollResult)
  deriving DecidableEq

def PollResult.observe (inputs : Inputs) : PollResult → Option (Option Int64 × Frame)
  | .unavailable => none
  | .returned item frame => do
    let item ← item.mapM (Scalar.eval inputs)
    let saved ← frame.saved.mapM (Scalar.eval inputs)
    pure (item, ⟨frame.resume, saved⟩)
  | .compare left right yes no => do
    let a ← left.eval inputs
    let b ← right.eval inputs
    if decide (a < b) then yes.observe inputs else no.observe inputs

private def run (graph : Graph) : Nat → Nat → List Value → Machine → PollResult
  | 0, _, _, _ => .unavailable
  | fuel + 1, pc, args, m =>
    let executed : Option (Exit × Machine) := do
      let block ← graph[pc]?
      let bound ← bindArgs m block.params args
      let next ← execute block.code bound
      pure (block.exit, next)
    match executed with
    | none => .unavailable
    | some (exit, next) =>
      match exit with
      | .ret operand =>
        match next.values operand with
        | some (.item item) => .returned item next.frame
        | _ => .unavailable
      | .jump target operands =>
        match operands.mapM next.values with
        | some passed => run graph fuel target passed next
        | none => .unavailable
      | .branch operand yes no =>
        match next.values operand with
        | some (.flag enabled) => run graph fuel (if enabled then yes else no) [] next
        | some (.comparison left right) =>
          .compare left right (run graph fuel yes [] next) (run graph fuel no [] next)
        | _ => .unavailable
      | .dispatch operand arms =>
        let selected : Option (Guard × Nat) := do
          let value ← next.values operand
          arms.find? (fun (guard, _) => matchesGuard guard value)
        match selected with
        | some (_, target) => run graph fuel target [] next
        | none => .unavailable
      | .unreachable => .unavailable

def pollTree (graph : Graph) (enabled : Bool) (resume : Int) (hasSaved : Bool) : PollResult :=
  let saved := if hasSaved then some Scalar.initialSaved else none
  run graph graph.length 0 [] { frame := ⟨resume, saved⟩, enabled }

def pollFrame (graph : Graph) (enabled : Bool) (low high : Int64) (frame : Frame) :
    Option (Option Int64 × Frame) :=
  (pollTree graph enabled frame.resume frame.saved.isSome).observe ⟨low, high, frame.saved⟩

def poll (graph : Graph) (enabled : Bool) (low high : Int64) (resume : Int) :
    Option (Option Int64 × Int) := do
  let (item, next) ← pollFrame graph enabled low high ⟨resume, none⟩
  pure (item, next.resume)

def trace (step : State → Option (Item × State)) : Nat → State → Option (List Item × State)
  | 0, state => some ([], state)
  | count + 1, state => do
    let (item, next) ← step state
    let (rest, final) ← trace step count next
    pure (item :: rest, final)

def sourceTrace (step : Source → Item × Source) : Nat → Source → List Item × Source
  | 0, state => ([], state)
  | count + 1, state =>
    let (item, next) := step state
    let (rest, final) := sourceTrace step count next
    (item :: rest, final)

theorem trace_correspondence (encode : Source → State)
    (compiled : State → Option (Item × State)) (source : Source → Item × Source)
    (single : ∀ state, compiled (encode state) = some ((source state).1, encode (source state).2))
    (count : Nat) (state : Source) :
    trace compiled count (encode state) =
      some ((sourceTrace source count state).1, encode (sourceTrace source count state).2) := by
  induction count generalizing state with
  | zero => rfl
  | succ n ih =>
    rw [trace, single]
    change (trace compiled n (encode (source state).2)).bind
      (fun result => some ((source state).1 :: result.1, result.2)) = _
    rw [ih]
    rfl

end Vesper.Generator.PollTrace
