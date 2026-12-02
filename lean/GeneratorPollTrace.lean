-- An executable projection for polling a scalar generator with immutable
-- captures. Payload identities remain symbolic during control flow.
namespace Vesper.Generator.PollTrace

inductive Payload where
  | low
  | high
  deriving DecidableEq

inductive Value where
  | label (value : Int)
  | flag (value : Bool)
  | payload (value : Payload)
  | item (value : Option Payload)
  | unit

inductive Op where
  | literal (value : Value)
  | readResume
  | readFlag
  | readPayload (payload : Payload)
  | readLocal (slot : Nat)
  | writeLocal (slot value : Nat)
  | writeResume (value : Nat)
  | requireLabel (operand : Nat) (label : Int)
  | someItem (payload : Nat)

inductive Exit where
  | ret (value : Nat)
  | jump (target : Nat) (args : List Nat)
  | branch (condition yes no : Nat)
  | dispatch (value : Nat) (arms : List (Option Int × Nat))
  | unreachable

structure Block where
  params : List Nat
  code : List (Nat × Op)
  exit : Exit

abbrev Graph := List Block

private def set (values : Nat → Option Value) (dest : Nat) (value : Value) :
    Nat → Option Value := fun id => if id = dest then some value else values id

private structure Machine where
  resume : Int
  enabled : Bool
  locals : Nat → Option Value := fun _ => none
  values : Nat → Option Value := fun _ => none

private def evalOp (m : Machine) : Op → Option (Value × Machine)
  | .literal value => some (value, m)
  | .readResume => some (.label m.resume, m)
  | .readFlag => some (.flag m.enabled, m)
  | .readPayload payload => some (.payload payload, m)
  | .readLocal slot => (m.locals slot).map (fun value => (value, m))
  | .writeLocal slot operand => (m.values operand).map (fun value =>
      (.unit, { m with locals := set m.locals slot value }))
  | .writeResume operand => do
    let .label resume ← m.values operand | none
    pure (.unit, { m with resume })
  | .requireLabel operand label => do
    let .label value ← m.values operand | none
    if value = label then pure (.unit, m) else none
  | .someItem operand => do
    let .payload payload ← m.values operand | none
    pure (.item (some payload), m)

private def execute : List (Nat × Op) → Machine → Option Machine
  | [], m => some m
  | (dest, op) :: rest, m => do
    let (value, next) ← evalOp m op
    execute rest { next with values := set next.values dest value }

private def bindArgs (m : Machine) (params : List Nat) (args : List Value) : Option Machine :=
  if params.length = args.length then
    some { m with values := (params.zip args).foldl (fun values (dest, v) => set values dest v) m.values }
  else none

private def run (graph : Graph) : Nat → Nat → List Value → Machine → Option (Option Payload × Int)
  | 0, _, _, _ => none
  | fuel + 1, pc, args, m => do
    let block ← graph[pc]?
    let bound ← bindArgs m block.params args
    let next ← execute block.code bound
    match block.exit with
    | .ret operand =>
      let .item item ← next.values operand | none
      pure (item, next.resume)
    | .jump target operands =>
      let passed ← operands.mapM next.values
      run graph fuel target passed next
    | .branch operand yes no =>
      let .flag enabled ← next.values operand | none
      run graph fuel (if enabled then yes else no) [] next
    | .dispatch operand arms =>
      let .label label ← next.values operand | none
      let (_, target) ← arms.find? (fun (key, _) => key.isNone || key == some label)
      run graph fuel target [] next
    | .unreachable => none

def poll (graph : Graph) (enabled : Bool) (low high : Int64) (resume : Int) :
    Option (Option Int64 × Int) := do
  let (item, next) ← run graph graph.length 0 [] { resume, enabled }
  pure (item.map (fun | .low => low | .high => high), next)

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
