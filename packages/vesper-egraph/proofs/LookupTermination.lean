namespace Lookup.Vesper.InternerProof
open LookupEquations

/-- Room for the largest height increment (the checked-write desugaring and
the outer expression) in the actual UInt32 height field. -/
def CoreRoom (p : P) :=
  p.surface = false ∧ p.max_depth.toNat + checkedHeight.toNat + 1 < UInt32.size

structure PreservesRoom (r : InfixInputs) : Prop where
  error : ∀ p msg, CoreRoom p → CoreRoom (r.error p msg).2
  expr : ∀ p, CoreRoom p → CoreRoom (r.expr p).2
  binary : ∀ p min pipe, CoreRoom p → CoreRoom (r.recursive p min pipe).2

theorem room_halt {p q : P} {kind bound : UInt64} {report : ReportLimit}
    (proof : Exhausted p kind bound report q) (room : CoreRoom p) : CoreRoom q := by
  unfold Exhausted at proof
  split at proof
  · rw [proof]; exact room
  · obtain ⟨u, _, path⟩ := proof
    rw [drain_frame path]
    exact room

theorem room_skip {p q : P} {i : UInt64} (path : ToOperator i p q)
    (room : CoreRoom p) : CoreRoom (afterBump q) := by
  induction path with
  | here =>
    unfold afterBump
    split <;> exact room
  | next _ _ rest ih => exact ih room

theorem room_wrapper {p : P} {out : Ex × P} {key : ExprEntry} {report : ReportLimit}
    (room : CoreRoom p) (body : CoreRoom (restoreDepth p (innerExpr key (bodyState p))))
    (result : WrapperResult p key report out) : CoreRoom out.2 := by
  unfold WrapperResult at result
  split at result
  · rw [result]; exact room
  split at result
  · obtain ⟨q, halt, rfl⟩ := result
    exact room_halt halt room
  dsimp only at result
  split at result
  · rw [result]; exact body
  split at result
  · obtain ⟨q, halt, rfl⟩ := result
    exact room_halt halt body
  rw [result]
  exact body

theorem room_operand {r : InfixInputs} (calls : PreservesRoom r) (step : BinaryStep)
    {p : P} {out : Ex × P} (room : CoreRoom p)
    (result : WrapperResult p (rhsEntry r step) r.report out) : CoreRoom out.2 := by
  have body : CoreRoom (restoreDepth p (innerExpr (rhsEntry r step) (bodyState p))) := by
    unfold rhsEntry
    split
    · exact calls.expr (bodyState p) room
    · exact calls.binary (bodyState p) _ _ room
  exact room_wrapper room body result

def HeightGrows (lhs : Ex) (out : Ex × P) :=
  CoreRoom out.2 ∧ (out.2.halted = false → lhs.h.toNat < out.1.h.toNat)

theorem room_record {p q : P} {report : ReportLimit} {lhs e : Ex} (room : CoreRoom p)
    (halt : Exhausted p depthKind p.max_depth report q)
    (growth : p.halted = false → lhs.h.toNat < e.h.toNat) :
    HeightGrows lhs (recordedDepth p q e) := by
  unfold recordedDepth
  split
  next stopped =>
    refine ⟨room, fun h => ?_⟩
    exact absurd h (by simp [stopped])
  split
  · refine ⟨room_halt halt room, fun h => ?_⟩
    exact absurd h (by simp [(halt_depth halt).2])
  exact ⟨room, growth⟩

theorem height_max (a b : UInt32) : (hmax a b).toNat = max a.toNat b.toNat := by
  simp only [hmax, «$block_hmax_0», «$block_hmax_1», «$block_hmax_2», «$block_hmax_3»,
    Id.run, pure, decide_eq_true_eq, gt_iff_lt, UInt32.lt_iff_toNat_lt]
  split <;> omega

theorem widened_nat (x : UInt32) : (widened x).toNat = x.toNat := by
  exact widen_nat x

theorem result_grows (lhs rhs : Ex) (right opt simple : Bool) (k : UInt8)
    (low : lhs.h.toNat + checkedHeight.toNat + 1 < UInt32.size)
    (high : rhs.h.toNat + checkedHeight.toNat + 1 < UInt32.size) :
    lhs.h.toNat < (leftResult lhs rhs right opt simple k).h.toNat := by
  have size : UInt32.size = 2^32 := by rfl
  have room : 1 ≤ checkedHeight.toNat := by decide
  rw [(result_fields lhs rhs right opt simple k).2.2.2.1, UInt32.toNat_add, height_max]
  simp only [UInt32.toNat_one]
  have fits : (operandHeight (checkedWrite right k lhs) simple lhs rhs).toNat + 1 < UInt32.size := by
    unfold operandHeight
    split
    · rw [UInt32.toNat_add, Nat.mod_eq_of_lt (by omega)]
      omega
    split
    · rw [UInt32.toNat_add, height_max, UInt32.toNat_one]
      rw [Nat.mod_eq_of_lt (by omega)]
      omega
    omega
  rw [Nat.mod_eq_of_lt (by omega)]
  omega

theorem cast_grows {p : P} {lhs : Ex} {r : InfixInputs} {k : UInt8} {out : Ex × P}
    (calls : PreservesRoom r) (room : CoreRoom p)
    (low : lhs.h.toNat + checkedHeight.toNat + 1 < UInt32.size)
    (path : CastPath p lhs r k out) : HeightGrows lhs out := by
  obtain ⟨first, second, halted, one, _, two, _, _, _, halt, rfl⟩ := path
  let q := afterBump first
  let valid := castTarget q k
  have target : CoreRoom (targetParser r q valid) := by
    unfold targetParser
    split
    · exact room_skip one room
    · exact calls.error q castMessage (room_skip one room)
  have after : CoreRoom (castAfter r k first second) := by
    unfold castAfter targetResult
    dsimp only
    split
    · exact room_skip two target
    · exact target
  apply room_record after halt
  intro _
  change lhs.h.toNat < (lhs.h+1).toNat
  have size : UInt32.size = 2^32 := by rfl
  rw [UInt32.toNat_add, UInt32.toNat_one, Nat.mod_eq_of_lt (by omega)]
  omega

theorem combine_grows {p : P} {lhs : Ex} {r : InfixInputs} {k : UInt8}
    {step : BinaryStep} {out : Ex × P}
    (calls : PreservesRoom r) (room : CoreRoom p)
    (low : lhs.h.toNat + checkedHeight.toNat + 1 < UInt32.size)
    (path : OrdinaryPath p lhs r k step out) : HeightGrows lhs out := by
  obtain ⟨cursor, rhs, q, halted, path, _, _, result, _, halt, rfl⟩ := path
  have place : CoreRoom (checkedPlace p r lhs 0 k).2 := by
    unfold checkedPlace
    split
    · split
      · exact room
      · exact calls.error p wrappingMessage room
    · exact room
  have ready : CoreRoom q := room_operand calls step (room_skip path place) result
  apply room_record ready halt
  intro live
  have limit : widened rhs.h ≤ q.max_depth := by
    obtain ⟨_, _, bounded, eq⟩ := (wrapper_depth result).2 live
    have h := congrArg (fun out : Ex × P => widened out.1.h ≤ out.2.max_depth) eq
    exact h.mpr bounded
  rw [UInt64.le_iff_toNat_le, widened_nat] at limit
  apply result_grows _ _ _ _ _ _ low
  have := ready.2
  omega

def heightRank (p : P) (lhs : Ex) :=
  if p.halted then 0 else UInt32.size - lhs.h.toNat

theorem iteration_progress {p : P} {lhs : Ex} {r : InfixInputs} {floor : UInt8} {out : Ex × P}
    (calls : PreservesRoom r) (room : CoreRoom p)
    (next : Iteration p lhs r floor (.again out)) :
    CoreRoom out.2 ∧ heightRank out.2 out.1 < heightRank p lhs := by
  obtain ⟨halted, cast, ordinary, halt, castPath, ordinaryPath, branch⟩ := next
  unfold continueStep at branch
  split at branch
  · contradiction
  split at branch
  · contradiction
  next short =>
    have low : lhs.h.toNat + checkedHeight.toNat + 1 < UInt32.size := by
      rw [ge_iff_le, UInt64.le_iff_toNat_le, widened_nat] at short
      have := room.2
      omega
    split at branch
    · contradiction
    next admitted =>
      have live : p.halted = false := by
        cases h : p.halted
        · rfl
        · simp [enteredDepth, h] at admitted
      have entered : CoreRoom (enteredDepth p halted).2 := by
        unfold enteredDepth
        split
        · exact room
        split
        · exact room_halt halt room
        · exact room
      have grew : HeightGrows lhs out := by
        split at branch
        · rw [LoopAction.again.inj branch]
          exact cast_grows calls entered low castPath
        · rw [LoopAction.again.inj branch]
          exact combine_grows calls entered low ordinaryPath
      refine ⟨grew.1,?_⟩
      unfold heightRank
      rw [live]
      cases h : out.2.halted
      · have := grew.2 h
        simp only [Bool.false_eq_true, ↓reduceIte]
        omega
      · simp only [Bool.false_eq_true, ↓reduceIte]
        omega

inductive InfixTrace (labels : LabelPass) (skip : Skipping) (base : Shifter)
    (r : InfixInputs) (floor : UInt8) : P → Ex → Ex × P → Prop
  | done {p lhs out} (step : Iteration p lhs r floor (.done out))
      (run : RunsIteration labels skip base p lhs r floor (.done out)) :
      InfixTrace labels skip base r floor p lhs out
  | more {p lhs next out} (step : Iteration p lhs r floor (.again next))
      (run : RunsIteration labels skip base p lhs r floor (.again next))
      (tail : InfixTrace labels skip base r floor next.2 next.1 out) :
      InfixTrace labels skip base r floor p lhs out

theorem trace_exists (labels : LabelPass) (skip : Skipping) (base : Shifter)
    (p : P) (lhs : Ex) (r : InfixInputs) (floor : UInt8)
    (calls : PreservesRoom r) (room : CoreRoom p) :
    ∃ out, InfixTrace labels skip base r floor p lhs out := by
  induction rank : heightRank p lhs using Nat.strongRecOn generalizing p lhs with
  | ind n ih =>
    obtain ⟨action, step, run⟩ := core_step labels skip base p lhs r floor room.1
    cases action with
    | done out => exact ⟨out,.done step run⟩
    | again next =>
      obtain ⟨ready, lt⟩ := iteration_progress calls room step
      rw [rank] at lt
      obtain ⟨out, tail⟩ := ih _ lt next.2 next.1 ready rfl
      exact ⟨out,.more step run tail⟩

structure LoopLayer where
  depth : Nat
  entry : Nat
  step : BinaryStep

def replayLoop (labels : LabelPass) (skip : Skipping) (base : Shifter) (seed : InfixLoop) :
    List LoopLayer → InfixLoop
  | [] => seed
  | layer::tail => loopStep labels skip base layer.depth layer.entry layer.step
      (replayLoop labels skip base seed tail)

def InfixRuns (labels : LabelPass) (skip : Skipping) (base : Shifter)
    (p : P) (lhs : Ex) (r : InfixInputs) (floor : UInt8) (out : Ex × P) : Prop :=
  let min := floor.toUInt64
  ∃ (bound : Nat) (plan : Nat → List LoopLayer),
    ∀ n ≥ bound, ∀ (seed : InfixLoop) (cp : UInt64),
      replayLoop labels skip base seed (plan n) lhs cp
        r.recursive r.consume r.error r.expr r.report min p r.op r.place = out ∧
      «$block_parse_binary_inner_37$fuel» (m := Option) n lhs cp
        r.recursive r.consume r.error r.expr r.report min p r.op r.place = some out

theorem trace_replay {labels : LabelPass} {skip : Skipping} {base : Shifter}
    {p : P} {lhs : Ex} {r : InfixInputs} {floor : UInt8} {out : Ex × P}
    (trace : InfixTrace labels skip base r floor p lhs out) :
    InfixRuns labels skip base p lhs r floor out := by
  induction trace with
  | @done p lhs out _ run =>
    obtain ⟨budget, cost, entry, _, exec⟩ := run
    refine ⟨budget+cost, fun n => [⟨n-cost, entry (n-cost), binary_step (kind p) 0 floor⟩],?_⟩
    intro n enough seed cp
    obtain ⟨i, rfl⟩ : ∃ i, n = i+cost := ⟨n-cost, by omega⟩
    simp only [Nat.add_sub_cancel]
    exact exec i (by omega) seed cp
  | @more p lhs next out _ run _ ih =>
    obtain ⟨budget, cost, entry, _, exec⟩ := run
    obtain ⟨limit, plan, tail⟩ := ih
    refine ⟨max budget limit+cost, fun n =>
      ⟨n-cost, entry (n-cost), binary_step (kind p) 0 floor⟩ :: plan (n-cost),?_⟩
    intro n enough seed cp
    obtain ⟨i, rfl⟩ : ∃ i, n = i+cost := ⟨n-cost, by omega⟩
    have first := exec i (by omega) (replayLoop labels skip base seed (plan i)) cp
    have last := tail i (by omega) seed cp
    simp only [Nat.add_sub_cancel]
    exact ⟨first.1.trans last.1, first.2.trans last.2⟩

theorem trace_unique {labels : LabelPass} {skip : Skipping} {base : Shifter}
    {p : P} {lhs : Ex} {r : InfixInputs} {floor : UInt8} {one two : Ex × P}
    (first : InfixTrace labels skip base r floor p lhs one)
    (second : InfixTrace labels skip base r floor p lhs two) :
    one = two := by
  obtain ⟨a, _, left⟩ := trace_replay first
  obtain ⟨b, _, right⟩ := trace_replay second
  let seed : InfixLoop := fun e _ _ _ _ _ _ _ q _ _ => (e, q)
  exact Option.some.inj ((left (max a b) (by omega) seed 0).2.symm.trans
    (right (max a b) (by omega) seed 0).2)

/-- A single result of the core infix loop, independent of checkpoint, base case and
all sufficiently large fuel values. The imported bodies must preserve the core profile
and leave space in the height word for the checked-write desugaring. -/
theorem loop_total (labels : LabelPass) (skip : Skipping) (base : Shifter)
    (p : P) (lhs : Ex) (r : InfixInputs) (floor : UInt8)
    (calls : PreservesRoom r) (room : CoreRoom p) :
    ∃ out, InfixTrace labels skip base r floor p lhs out ∧
      InfixRuns labels skip base p lhs r floor out ∧
      ∀ other, InfixTrace labels skip base r floor p lhs other → other = out := by
  obtain ⟨out, path⟩ := trace_exists labels skip base p lhs r floor calls room
  exact ⟨out, path, trace_replay path, fun _ other => trace_unique other path⟩

end Lookup.Vesper.InternerProof
