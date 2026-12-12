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

private noncomputable def scalarEq (left right : Scalar) : Decidable (left = right) := by
  cases left <;> cases right
  case literal.literal l r => exact decidable_of_iff (l = r) (by simp)
  case captured.captured l r => exact decidable_of_iff (l = r) (by simp)
  case initialSaved.initialSaved => exact isTrue rfl
  case wrappingAdd.wrappingAdd l₁ r₁ l₂ r₂ =>
    letI := scalarEq l₁ l₂
    letI := scalarEq r₁ r₂
    exact decidable_of_iff (l₁ = l₂ ∧ r₁ = r₂) (by simp)
  all_goals exact isFalse (by intro h; cases h)
termination_by structural left

noncomputable instance : DecidableEq Scalar := scalarEq

structure Inputs where
  low : Int64
  high : Int64
  saved : Option Int64

noncomputable def Scalar.eval (inputs : Inputs) : Scalar → Option Int64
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
  | assignLocal (slot value : Nat)
  | loopHeader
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
  | .writeLocal slot operand | .assignLocal slot operand => (m.values operand).map (fun value =>
      (.unit, { m with locals := set m.locals slot value }))
  | .loopHeader => some (.unit, m)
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

private def execute (code : List (Nat × Op)) (initial : Machine) : Option Machine :=
  code.foldlM (fun m (dest, op) => do
    let (value, next) ← evalOp m op
    pure { next with values := set next.values dest value }) initial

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

private def PollResult.finishedAt (fused : Int) : PollResult → Bool
  | .returned none ⟨resume, none⟩ => resume == fused
  | _ => false

private theorem PollResult.finishedAt_eq_true (fused : Int) (result : PollResult) :
    result.finishedAt fused = true ↔ result = .returned none ⟨fused, none⟩ := by
  cases result with
  | returned item frame =>
    cases frame with
    | mk resume saved => cases item <;> cases saved <;> simp [finishedAt]
  | unavailable | compare => simp [finishedAt]

noncomputable def PollResult.observe (inputs : Inputs) : PollResult → Option (Option Int64 × Frame)
  | .unavailable => none
  | .returned item frame => do
    let item ← item.mapM (Scalar.eval inputs)
    let saved ← frame.saved.mapM (Scalar.eval inputs)
    pure (item, ⟨frame.resume, saved⟩)
  | .compare left right yes no => do
    let a ← left.eval inputs
    let b ← right.eval inputs
    if decide (a < b) then yes.observe inputs else no.observe inputs

private def runLayer (graph : Graph)
    (recur : Nat → List Value → Machine → PollResult)
    (pc : Nat) (args : List Value) (m : Machine) : PollResult :=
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
      | some passed => recur target passed next
      | none => .unavailable
    | .branch operand yes no =>
      match next.values operand with
      | some (.flag enabled) => recur (if enabled then yes else no) [] next
      | some (.comparison left right) =>
        .compare left right (recur yes [] next) (recur no [] next)
      | _ => .unavailable
    | .dispatch operand arms =>
      let selected : Option (Guard × Nat) := do
        let value ← next.values operand
        arms.find? (fun (guard, _) => matchesGuard guard value)
      match selected with
      | some (_, target) => recur target [] next
      | none => .unavailable
    | .unreachable => .unavailable

private def run (graph : Graph) (fuel : Nat) : Nat → List Value → Machine → PollResult :=
  Nat.rec (motive := fun _ => Nat → List Value → Machine → PollResult)
    (fun _ _ _ => .unavailable) (fun _ recur => runLayer graph recur) fuel

def pollTree (graph : Graph) (enabled : Bool) (resume : Int) (hasSaved : Bool) : PollResult :=
  let saved := if hasSaved then some Scalar.initialSaved else none
  run graph graph.length 0 [] { frame := ⟨resume, saved⟩, enabled }

noncomputable def pollFrame (graph : Graph) (enabled : Bool) (low high : Int64) (frame : Frame) :
    Option (Option Int64 × Frame) :=
  (pollTree graph enabled frame.resume frame.saved.isSome).observe ⟨low, high, frame.saved⟩

noncomputable def poll (graph : Graph) (enabled : Bool) (low high : Int64) (resume : Int) :
    Option (Option Int64 × Int) := do
  let (item, next) ← pollFrame graph enabled low high ⟨resume, none⟩
  pure (item, next.resume)

def trace (step : State → Option (Item × State)) (count : Nat) :
    State → Option (List Item × State) :=
  Nat.rec (motive := fun _ => State → Option (List Item × State))
    (fun state => some ([], state))
    (fun _ recur state => do
      let (item, next) ← step state
      let (rest, final) ← recur next
      pure (item :: rest, final)) count

def sourceTrace (step : Source → Item × Source) (count : Nat) : Source → List Item × Source :=
  Nat.rec (motive := fun _ => Source → List Item × Source)
    (fun state => ([], state))
    (fun _ recur state =>
      let (item, next) := step state
      let (rest, final) := recur next
      (item :: rest, final)) count

private theorem trace_succ (step : State → Option (Item × State)) (count : Nat) (state : State) :
    trace step (count + 1) state = (do
      let (item, next) ← step state
      let (rest, final) ← trace step count next
      pure (item :: rest, final)) := rfl

theorem trace_correspondence (encode : Source → State)
    (compiled : State → Option (Item × State)) (source : Source → Item × Source)
    (single : ∀ state, compiled (encode state) = some ((source state).1, encode (source state).2))
    (count : Nat) (state : Source) :
    trace compiled count (encode state) =
      some ((sourceTrace source count state).1, encode (sourceTrace source count state).2) := by
  induction count generalizing state with
  | zero => rfl
  | succ n ih =>
    rw [trace_succ, single]
    change (trace compiled n (encode (source state).2)).bind
      (fun result => some ((source state).1 :: result.1, result.2)) = _
    rw [ih]
    rfl

-- Surface terms for finite, affine generators over two immutable scalar
-- captures and one Boolean. The source interpreter has no frame labels.
inductive YieldExpr where
  | literal (value : Int)
  | low
  | high
  | wrappingAdd (left right : YieldExpr)

-- These source interpretations are reduced by the kernel in trace witnesses.
noncomputable def YieldExpr.eval (low high : Int64) : YieldExpr → Int64
  | .literal value => Int64.ofInt value
  | .low => low
  | .high => high
  | .wrappingAdd l r => l.eval low high + r.eval low high

noncomputable def YieldExpr.symbolic : YieldExpr → Scalar
  | .literal value => .literal value
  | .low => .captured .low
  | .high => .captured .high
  | .wrappingAdd l r => .wrappingAdd l.symbolic r.symbolic

private theorem eval_symbolic (e : YieldExpr) (low high : Int64) :
    e.symbolic.eval ⟨low, high, none⟩ = some (e.eval low high) := by
  induction e <;> simp_all [YieldExpr.symbolic, YieldExpr.eval, Scalar.eval]

inductive YieldBody where
  | done
  | emit (value : YieldExpr)
  | seq (first rest : YieldBody)
  | branch (yes no : YieldBody)

-- The source-side list is reduced by the kernel in correspondence witnesses.
noncomputable def YieldBody.items (enabled : Bool) : YieldBody → List YieldExpr
  | .done => []
  | .emit value => [value]
  | .seq first rest => first.items enabled ++ rest.items enabled
  | .branch yes no => if enabled then yes.items enabled else no.items enabled

-- Follow the emitted continuations, checking both the payload expression
-- and absence of spills. After the last item require an absorbing empty poll.
noncomputable def validatesYields (graph : Graph) (enabled : Bool) (fused : Int) :
    List YieldExpr → Int → Bool :=
  let finish (resume : Int) :=
    (pollTree graph enabled resume false).finishedAt fused &&
      (pollTree graph enabled fused false).finishedAt fused
  List.foldr (fun value remaining resume =>
    match pollTree graph enabled resume false with
    | .returned (some actual) ⟨next, none⟩ =>
      actual == value.symbolic && remaining next
    | _ => false) finish

private theorem validatesYields_cons (graph : Graph) (enabled : Bool) (fused : Int)
    (value : YieldExpr) (rest : List YieldExpr) (resume : Int) :
    validatesYields graph enabled fused (value :: rest) resume =
      (match pollTree graph enabled resume false with
       | .returned (some actual) ⟨next, none⟩ =>
         actual == value.symbolic && validatesYields graph enabled fused rest next
       | _ => false) := rfl

noncomputable def sourceYieldTrace (low high : Int64) (count : Nat) :
    List YieldExpr → List (Option Int64) :=
  Nat.rec (motive := fun _ => List YieldExpr → List (Option Int64))
    (fun _ => [])
    (fun _ recur values => match values with
      | [] => none :: recur []
      | x :: xs => some (x.eval low high) :: recur xs) count

private theorem sourceYieldTrace_nil_succ (low high : Int64) (n : Nat) :
    sourceYieldTrace low high (n + 1) [] = none :: sourceYieldTrace low high n [] := rfl

private theorem sourceYieldTrace_cons_succ (low high : Int64) (n : Nat) (x : YieldExpr)
    (xs : List YieldExpr) :
    sourceYieldTrace low high (n + 1) (x :: xs) =
      some (x.eval low high) :: sourceYieldTrace low high n xs := rfl

private theorem validated_trace (g : Graph) (enabled : Bool) (fused : Int)
    (low high : Int64) (count : Nat) (xs : List YieldExpr) (resume : Int)
    (valid : validatesYields g enabled fused xs resume = true) :
    (trace (poll g enabled low high) count resume).map Prod.fst =
      some (sourceYieldTrace low high count xs) := by
  induction count generalizing xs resume with
  | zero => rfl
  | succ n ih =>
    cases xs with
    | nil =>
      simp only [validatesYields, List.foldr_nil, Bool.and_eq_true, PollResult.finishedAt_eq_true] at valid
      have step : poll g enabled low high resume = some (none, fused) := by
        simp [poll, pollFrame, valid.1, PollResult.observe]
      have again : validatesYields g enabled fused [] fused = true := by
        simp [validatesYields, PollResult.finishedAt_eq_true, valid.2]
      have tail := ih [] fused again
      cases h : trace (poll g enabled low high) n fused with
      | none => simp [h] at tail
      | some p => simpa [trace_succ, step, h, sourceYieldTrace_nil_succ] using (show
          p.1 = sourceYieldTrace low high n [] from by simpa [h] using tail)
    | cons x xs =>
      simp only [validatesYields_cons] at valid
      split at valid <;> try contradiction
      rename_i actual next tree
      simp only [Bool.and_eq_true, beq_iff_eq] at valid
      have step : poll g enabled low high resume = some (some (x.eval low high), next) := by
        simp [poll, pollFrame, tree, valid.1, PollResult.observe, eval_symbolic]
      have tail := ih xs next valid.2
      cases h : trace (poll g enabled low high) n next with
      | none => simp [h] at tail
      | some p => simpa [trace_succ, step, h, sourceYieldTrace_cons_succ] using (show
          p.1 = sourceYieldTrace low high n xs from by simpa [h] using tail)

-- For any source in this fragment and any projected lowering that passes
-- the decidable checks, every poll (including all polls after completion)
-- agrees for all captured machine integers and both branches.
theorem finite_generator_correspondence (body : YieldBody) (g : Graph) (entry fused : Int)
    (yes : validatesYields g true fused (body.items true) entry = true)
    (no : validatesYields g false fused (body.items false) entry = true)
    (enabled : Bool) (low high : Int64) (count : Nat) :
    (trace (poll g enabled low high) count entry).map Prod.fst =
      some (sourceYieldTrace low high count (body.items enabled)) := by
  cases enabled
  · exact validated_trace g false fused low high count _ entry no
  · exact validated_trace g true fused low high count _ entry yes

-- Check a productive period, retaining its end PC so the caller can certify
-- both a cold entry and the back edge without assigning source-level labels.
private noncomputable def scanYield (g : Graph) (pc : Int) (x : YieldExpr) : Option Int := do
  let .returned (some actual) ⟨next, none⟩ := pollTree g true pc false | none
  if actual != x.symbolic then none else some next

noncomputable def scanPeriod (g : Graph) (yields : List YieldExpr) (pc : Int) : Option Int :=
  yields.foldlM (scanYield g) pc

private theorem scan_cons (g : Graph) (x : YieldExpr) (xs : List YieldExpr) (pc stop : Int)
    (ok : scanPeriod g (x :: xs) pc = some stop) :
    ∃ next, (∀ low high, poll g true low high pc = some (some (x.eval low high), next)) ∧
      scanPeriod g xs next = some stop := by
  simp only [scanPeriod, List.foldlM_cons, scanYield] at ok
  split at ok <;> try contradiction
  rename_i actual next tree
  by_cases h : actual = x.symbolic
  · exact ⟨next, fun low high => by
        simp [poll, pollFrame, tree, h, PollResult.observe, eval_symbolic],
      by simpa [h, scanPeriod] using ok⟩
  · simp [h] at ok

noncomputable def periodTrace (low high : Int64) (first : YieldExpr) (rest : List YieldExpr) (count : Nat) :
    List YieldExpr → List (Option Int64) :=
  Nat.rec (motive := fun _ => List YieldExpr → List (Option Int64))
    (fun _ => [])
    (fun _ recur suffix => match suffix with
      | [] => some (first.eval low high) :: recur rest
      | x :: xs => some (x.eval low high) :: recur xs) count

theorem periodic_generator_correspondence (g : Graph) (first : YieldExpr)
    (rest : List YieldExpr) (loopPc : Int)
    (cycle : scanPeriod g (first :: rest) loopPc = some loopPc)
    (low high : Int64) (count : Nat) (suffix : List YieldExpr) (pc : Int)
    (valid : scanPeriod g suffix pc = some loopPc) :
    (trace (poll g true low high) count pc).map Prod.fst =
      some (periodTrace low high first rest count suffix) := by
  induction count generalizing suffix pc with
  | zero => rfl
  | succ n ih =>
    have step {x : YieldExpr} {xs : List YieldExpr}
        (ok : scanPeriod g (x :: xs) pc = some loopPc) :
        (trace (poll g true low high) (n + 1) pc).map Prod.fst =
          some (some (x.eval low high) :: periodTrace low high first rest n xs) := by
      obtain ⟨next, obs, following⟩ := scan_cons g x xs pc loopPc ok
      have tail := ih xs next following
      cases h : trace (poll g true low high) n next with
      | none => simp [h] at tail
      | some p => simpa [trace_succ, obs, h] using (show
          p.1 = periodTrace low high first rest n xs from by simpa [h] using tail)
    cases suffix with
    | nil =>
      have eq : pc = loopPc := by simpa [scanPeriod] using valid
      exact step (eq ▸ cycle)
    | cons x xs => exact step valid

noncomputable def whileTrace (enabled : Bool) (period : List YieldExpr) (low high : Int64) (count : Nat) :
    List (Option Int64) :=
  if enabled then
    match period with
    | [] => []
    | first :: rest => periodTrace low high first rest count period
  else sourceYieldTrace low high count []

theorem while_generator_correspondence (g : Graph) (period : List YieldExpr)
    (entry loopPc fused : Int) (productive : period ≠ [])
    (firstCycle : scanPeriod g period entry = some loopPc)
    (nextCycle : scanPeriod g period loopPc = some loopPc)
    (stopped : validatesYields g false fused [] entry = true)
    (enabled : Bool) (low high : Int64) (count : Nat) :
    (trace (poll g enabled low high) count entry).map Prod.fst =
      some (whileTrace enabled period low high count) := by
  cases enabled with
  | false => exact validated_trace g false fused low high count [] entry stopped
  | true =>
    cases period with
    | nil => contradiction
    | cons x xs =>
      exact periodic_generator_correspondence g x xs loopPc nextCycle low high count _ entry firstCycle

end Vesper.Generator.PollTrace
