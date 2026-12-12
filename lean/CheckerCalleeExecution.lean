import CompilerDeclarationTraversal

namespace Vesper.CheckerCalleeExecution
noncomputable section

open CompilerDeclarationTraversal CompilerDeclarationTraversal.CheckerInput
open BoundedOffsets

-- A fuel bound witnesses the depth of a finite call tree. Overflow,
-- exhausted fuel and an aborting leaf call cannot produce a return.
private noncomputable def equalBytes (bytes : Nat → Nat) (m : Nat) (fuel a b : Nat) (n : Int) :
    Option {r // EqualReturns bytes m a b n r} :=
  match fuel with
  | 0 => none
  | f+1 =>
    if done : n = 0 then some ⟨true, done ▸ .empty⟩
    else if eq : bytes a = bytes b then
      if step : a < m ∧ b < m ∧ -((m / 2 : Nat) : Int) - 1 ≤ n-1 ∧ n-1 ≤ (m / 2 : Nat) then do
        let ⟨r, hr⟩ ← equalBytes bytes m f (a+1) (b+1) (n-1)
        return ⟨r, .next done eq step.1 step.2.1 step.2.2 hr⟩
      else none
    else some ⟨false, .mismatch done eq⟩

private noncomputable def lessBytes (bytes : Nat → Nat) (m : Nat) (fuel a ae b be : Nat) :
    Option {r // LessReturns bytes m a ae b be r} :=
  match fuel with
  | 0 => none
  | f+1 =>
    if left : a = ae then some ⟨b != be, left ▸ .leftEnd⟩
    else if right : b = be then some ⟨false, right ▸ .rightEnd left⟩
    else if eq : bytes a = bytes b then
      if step : a < m ∧ b < m then do
        let ⟨r, hr⟩ ← lessBytes bytes m f (a+1) ae (b+1) be
        return ⟨r, .next left right eq step.1 step.2 hr⟩
      else none
    else some ⟨decide (bytes a < bytes b), .compare left right eq⟩

variable (s : CheckerInput D)

private abbrev group (d : D) := match s.kind d with
  | .function => 0
  | .structureDecl | .enumeration => 1

private noncomputable def checkedName (fuel : Nat) (d q : D) :
    Option {r // NameReturns s.bytes s.maxIndex (s.nameStart d) (s.nameEnd d)
      (s.nameStart q) (s.nameEnd q) r} := by
  let x := (s.nameEnd d : Int) - s.nameStart d
  let y := (s.nameEnd q : Int) - s.nameStart q
  let lo := -((s.maxIndex / 2 : Nat) : Int) - 1
  let hi := ((s.maxIndex / 2 : Nat) : Int)
  exact if fits : (lo ≤ x ∧ x ≤ hi) ∧ (lo ≤ y ∧ y ≤ hi) then
    if eq : x = y then do
      let ⟨r, h⟩ ← equalBytes s.bytes s.maxIndex fuel (s.nameStart d) (s.nameStart q) x
      return ⟨r, .compare fits.1 rfl eq.symm h⟩
    else some ⟨false, .different fits.1 fits.2 eq⟩
  else none

private noncomputable def find (fuel : Nat) (q : D) (atIndex : Int) :
    Option {o // s.Find q atIndex o} :=
  match fuel with
  | 0 => none
  | f+1 =>
    match h : s.read atIndex with
    | none => none
    | some none => some ⟨-1, .eof h⟩
    | some (some d) => do
      if g : group s d = group s q then
        let ⟨v, hv⟩ ← checkedName s f d q
        match isTrue : v with
        | true => return ⟨s.start d, .hit h g (isTrue ▸ hv)⟩
        | false =>
          let ⟨o, ho⟩ ← find f q (s.stop d)
          return ⟨o, .miss h g (isTrue ▸ hv) ho⟩
      else
        let ⟨o, ho⟩ ← find f q (s.stop d)
        return ⟨o, .skip h g ho⟩

-- Each opaque leaf is observed only for successful completion. Its integer
-- result is discarded by the production driver. False covers failure.
structure Leaves (D : Type) where
  reserved : D → Bool
  fields : Int → Bool → D → Bool
  variants : Int → D → Bool
  function : D → Bool
  budget : Bool
  digest : Bool

private noncomputable def reserve (ok : Leaves D) (fuel : Nat) (atIndex : Int) :
    Option {ds // s.Reserve atIndex ds} :=
  match fuel with
  | 0 => none
  | f+1 =>
    match h : s.read atIndex with
    | none => none
    | some none => some ⟨[], .eof h⟩
    | some (some d) => do
      guard (ok.reserved d)
      let ⟨o, ho⟩ ← find s f d (s.stop d)
      if miss : o < 0 then
        let ⟨ds, hs⟩ ← reserve ok f (s.stop d)
        return ⟨d :: ds, .next h ho miss hs⟩
      else none

private noncomputable def checkedLess (fuel : Nat) (a b : D) :=
  lessBytes s.bytes s.maxIndex fuel (s.nameStart a) (s.nameEnd a) (s.nameStart b) (s.nameEnd b)

private noncomputable def laterAt (fuel : Nat) (last : Option D) (d : D) : Option {b // s.Later last d b} :=
  match last with
  | none => some ⟨true, .initial⟩
  | some p => do
    let ⟨b, hb⟩ ← checkedLess s fuel p d
    return ⟨b, .compare hb⟩

private noncomputable def betterAt (fuel : Nat) (best : Int) (d : D) : Option {b // s.Better best d b} :=
  if empty : best < 0 then some ⟨true, .empty empty⟩ else do
    let ⟨b, hb⟩ ← checkedLess s fuel d (s.decode best)
    return ⟨b, .compare (Int.not_lt.mp empty) hb⟩

private noncomputable def select (eligible : D → Bool) (last : Option D) (fuel : Nat) (atIndex best : Int) :
    Option {o // s.Select eligible last atIndex best o} :=
  match fuel with
  | 0 => none
  | f+1 =>
    match h : s.read atIndex with
    | none => none
    | some none => some ⟨best, .eof h⟩
    | some (some d) => do
      let ⟨later, hl⟩ ← laterAt s f last d
      let ⟨better, hb⟩ ← betterAt s f best d
      let ⟨o, ho⟩ ← select eligible last f (s.stop d)
        (if eligible d && later && better then s.start d else best)
      return ⟨o, .next h hl hb ho⟩

private noncomputable def visit (eligible process : D → Bool) (fuel : Nat) (last : Option D) :
    Option {ds // s.Visit eligible last ds} :=
  match fuel with
  | 0 => none
  | f+1 => do
    let ⟨o, ho⟩ ← select s eligible last f 0 (-1)
    if miss : o < 0 then return ⟨[], .stop ho miss⟩
    else
      let d := s.decode o
      guard (process d)
      let ⟨ds, hs⟩ ← visit eligible process f (if s.initial d then none else some d)
      return ⟨d :: ds, .next ho (Int.not_lt.mp miss) hs⟩

private noncomputable def step (ok : Leaves D) (fuel : Nat) (op : DriverCall) :
    Option {trace // s.CallReturns op trace} :=
  match op with
  | .budget => if ok.budget then some ⟨[], .budget⟩ else none
  | .limit => none
  | .digest => if ok.digest then some ⟨[], .digest⟩ else none
  | .declarations => do
    let ⟨_, hd⟩ ← reserve s ok fuel 0
    return ⟨_, .declarations hd⟩
  | .functions => do
    let ⟨_, hd⟩ ← visit s (fun d => group s d == 0) ok.function fuel none
    return ⟨_, .functions hd⟩
  | .adts => do
    let validate := fun d => if s.kind d = .structureDecl
      then ok.fields (s.afterBody d) true d else ok.variants (s.afterBody d) d
    let ⟨_, hd⟩ ← visit s (fun d => group s d == 1) validate fuel none
    return ⟨_, .adts hd⟩

private noncomputable def execute (ok : Leaves D) (fuel : Nat) (ops : List DriverCall) :
    Option {trace // s.SequenceReturns ops trace} :=
  match ops with
  | [] => some ⟨[], .done⟩
  | op :: rest => do
    let ⟨h, hh⟩ ← step s ok fuel op
    let ⟨t, ht⟩ ← execute ok fuel rest
    return ⟨h ++ t, .step hh ht⟩

noncomputable def run (ok : Leaves D) (fuel : Nat) (body : Driver) (over : Bool) :
    Option (Int × List (Completion D)) := do
  let trace ← execute s ok fuel (if over then body.oversized else body.ordinary)
  return (body.result, trace.val)

theorem run_returns (ok : Leaves D) {fuel body over result trace}
    (h : run s ok fuel body over = some (result, trace)) :
    Driver.Returns s body over result trace := by
  unfold run at h
  cases eq : execute s ok fuel (if over then body.oversized else body.ordinary) with
  | none => simp [eq] at h
  | some out =>
    simp [eq] at h
    exact ⟨h.2 ▸ out.property, h.1.symm⟩

theorem contract_of_run (fields : CheckerInput (Int × D)) (p : Decoder D)
    (ok : Leaves (Int × D)) {fuel body over result trace}
    (lowered : body = checkedDriver)
    (h : run (sourceInput fields p) ok fuel body over = some (result, trace)) :
    (sourceInput fields p).Contract result trace :=
  source_driver_contract fields p lowered (run_returns _ ok h)

-- checker_status.ves follows the transitive closure of tail calls. The
-- discarded initializers and argument computations may abort. In a normal
-- execution they have completed, so the remaining choices can be arbitrary.
namespace Status

inductive Exit where
  | literal (status : Int)
  | abort
  | forward (target : Nat)
  | branch (yes no : Exit)

def ClosedAt (expected : Int) (included : Nat → Prop) : Exit → Prop
  | .literal status => status = expected
  | .abort => True
  | .forward target => included target
  | .branch yes no => ClosedAt expected included yes ∧ ClosedAt expected included no

abbrev Closed := ClosedAt 0

inductive Returns (program : Nat → Exit) : Exit → Int → Prop where
  | literal : Returns program (.literal status) status
  | forward : Returns program (program target) status → Returns program (.forward target) status
  | yes : Returns program yes status → Returns program (.branch yes no) status
  | no : Returns program no status → Returns program (.branch yes no) status

private theorem normal_value {program : Nat → Exit} {included : Nat → Prop} {expected : Int}
    (checked : ∀ i, included i → ClosedAt expected included (program i))
    {body status} (run : Returns program body status) (closed : ClosedAt expected included body) :
    status = expected := by
  induction run with
  | literal => exact closed
  | forward _ ih => exact ih (checked _ closed)
  | yes _ ih => exact ih (And.left closed)
  | no _ ih => exact ih (And.right closed)

theorem normal_status {program : Nat → Exit} {included : Nat → Prop}
    (checked : ∀ i, included i → Closed included (program i))
    {body status} (run : Returns program body status) (closed : Closed included body) :
    status = 0 := normal_value checked run closed

-- For CExpr results, project the place field at each exit. Direct
-- constructors and c_result both store the supplied place unchanged.
theorem normal_place {program : Nat → Exit} {included : Nat → Prop}
    (checked : ∀ i, included i → ClosedAt (-1) included (program i))
    {body place} (run : Returns program body place) (closed : ClosedAt (-1) included body) :
    place = -1 := normal_value checked run closed

end Status

-- The test and value may perform failing observations. A short-circuited
-- disjunction does not require the second test to return. The alternative
-- body is unconstrained, including the result of any recursive call in it.
namespace Boundary

def observe (first second : Option Bool) : Option Bool := do
  if ← first then return true else second

def select (first second : Option Bool) (hit miss : Option D) : Option D := do
  if ← observe first second then hit else miss

theorem normal_boundary {first second : Option Bool} {hit miss : Option D} {result : D}
    (run : select first second hit miss = some result) :
    ∃ guard, observe first second = some guard ∧ (guard = true → hit = some result) := by
  unfold select at run
  cases eq : observe first second with
  | none => simp [eq] at run
  | some b =>
    refine ⟨b, rfl, ?_⟩
    rintro rfl
    simpa [eq] using run

theorem optional_cursor {first : Option Bool} {next : Option Int} {start result : Int}
    (run : select first (some false) next (some start) = some result) :
    result = start ∨ next = some result := by
  obtain ⟨guard, eq, hit⟩ := normal_boundary run
  cases guard
  · left
    simpa [select, eq, eq_comm] using run
  · exact Or.inr (hit rfl)

end Boundary


-- Offsets zero, one and two describe one struct, one enum and one function.
-- Letters repeat across namespaces; a repetition within the ADT namespace
-- aborts while reserving names. The validator for a failed visit never
-- completes, so it cannot appear in a normally returning trace.
private noncomputable def sample (duplicate : Bool) : CheckerInput Nat where
  read i := if 0 ≤ i ∧ i < 3 then some (some i.toNat) else some none
  start d := d
  stop d := d + 1
  decode := Int.toNat
  kind d := if d = 0 then .structureDecl else if d = 1 then .enumeration else .function
  afterBody d := d
  initial _ := false
  bytes i := if duplicate then 0 else i % 2
  maxIndex := 7
  nameStart d := ⟨d % 3, by omega⟩
  nameEnd d := ⟨d % 3 + 1, by omega⟩

private noncomputable def completed : Leaves Nat :=
  ⟨fun _ => true, fun _ _ _ => true, fun _ _ => true, fun _ => true, true, true⟩

example : (run (sample false) completed 16 checkedDriver false).isSome = true := by decide
example : (run (sample true) completed 16 checkedDriver false).isSome = false := by decide
example : (run (sample false) {completed with function := fun _ => false}
  16 checkedDriver false).isSome = false := by decide

end
end Vesper.CheckerCalleeExecution
