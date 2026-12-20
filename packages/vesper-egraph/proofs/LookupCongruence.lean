namespace Lookup.Vesper.InternerProof
open LookupEquations

theorem cleared_unique {last : UInt64} {d q r : Diags} (one : Cleared last d q)
    (two : Cleared last d r) : q = r := by
  induction one with
  | stop d done =>
    cases two with
    | stop => rfl
    | step _ _ _ pop _ => rw [done] at pop; contradiction
  | step d u out pop rest ih =>
    cases two with
    | stop _ done => rw [done] at pop; contradiction
    | step _ _ _ next more =>
      obtain rfl := Option.some.inj (pop.symm.trans next)
      exact ih more

theorem drains_unique {p q r : P} (one : Drains p q) (two : Drains p r) : q = r := by
  induction one with
  | done p stop =>
    cases two with
    | done => rfl
    | next lt raw _ => exact False.elim (stop.elim (UInt64.not_le.mpr lt) raw)
  | next lt raw _ ih =>
    cases two with
    | done _ stop => exact False.elim (stop.elim (UInt64.not_le.mpr lt) raw)
    | next _ _ more => exact ih more

theorem halt_unique {p q r : P} {kind limit : UInt64} {report : ReportLimit}
    (one : Exhausted p kind limit report q) (two : Exhausted p kind limit report r) :
    q = r := by
  unfold Exhausted at one two
  split at one
  next live => rw [ite_eq_left live] at two; exact one.trans two.symm
  next live =>
    rw [ite_eq_right live] at two
    obtain ⟨d, h, tail⟩ := one
    obtain ⟨e, k, more⟩ := two
    have same : d = e := by
      unfold RetainedDiagnostics at h k
      split at h
      next full =>
        rw [ite_eq_left full] at k
        exact cleared_unique h k
      next full =>
        rw [ite_eq_right full] at k
        exact h.trans k.symm
    subst e
    exact drains_unique tail more

theorem wrapper_same {p : P} {a b : ExprEntry} {report : ReportLimit} {x y : Ex × P}
    (one : WrapperResult p a report x) (two : WrapperResult p b report y)
    (agree : p.depth < p.max_depth → innerExpr a (bodyState p) = innerExpr b (bodyState p)) :
    x = y := by
  unfold WrapperResult at one two
  split at one
  next halted => rw [ite_eq_left halted] at two; exact one.trans two.symm
  next live =>
    rw [ite_eq_right live] at two
    split at one
    next full =>
      rw [ite_eq_left full] at two
      obtain ⟨q, h, rfl⟩ := one
      obtain ⟨r, k, rfl⟩ := two
      rw [halt_unique h k]
    next fit =>
      rw [ite_eq_right fit] at two
      rw [agree (UInt64.not_le.mp fit)] at one
      dsimp only at one two
      split at one
      next stop => rw [ite_eq_left stop] at two; exact one.trans two.symm
      next go =>
        rw [ite_eq_right go] at two
        split at one
        next tall =>
          rw [ite_eq_left tall] at two
          obtain ⟨q, h, rfl⟩ := one
          obtain ⟨r, k, rfl⟩ := two
          rw [halt_unique h k]
        next fits => rw [ite_eq_right fits] at two; exact one.trans two.symm

def Deeper (p : P) (a b : InnerBinary) :=
  ∀ u : P, p.depth < u.depth → CoreRoom u → ∀ floor : UInt8,
    a u floor.toUInt64 false = b u floor.toUInt64 false

theorem body_deeper {p : P} (fit : p.depth < p.max_depth) : p.depth < (bodyState p).depth := by
  rw [UInt64.lt_iff_toNat_lt] at fit ⊢
  change p.depth.toNat < (p.depth+1).toNat
  rw [UInt64.toNat_add, UInt64.toNat_one, Nat.mod_eq_of_lt (by have := p.max_depth.toNat_lt; omega)]
  omega

theorem bump_depth {p u : P} {i : UInt64} (path : ToOperator i p u) :
    (afterBump u).depth = p.depth := by
  induction path with
  | here => unfold afterBump; split <;> rfl
  | next _ _ _ ih => exact ih

theorem error_depth {r : InfixInputs} (labels : LabelPass) (skip : Skipping)
    (handler : ErrorHandler r.report r.error) (p : P) (msg : String) :
    (r.error p msg).2.depth = p.depth := by
  obtain ⟨q, stopped, same⟩ := error_bound labels skip handler p msg
  rw [same]
  unfold errorResult
  split
  · rfl
  split
  · exact (halt_depth stopped).1
  · rfl

theorem first_depth {p q : P} {pipe : Bool} {r : InfixInputs} {post : InnerPostfix} {x : Ex}
    (labels : LabelPass) (skip : Skipping) (handler : ErrorHandler r.report r.error)
    (first : FirstOperand p pipe r post x q) : q.depth = p.depth := by
  unfold FirstOperand at first
  split at first
  · obtain ⟨cursor, _, body, path, _, _, result, rfl, _⟩ := first
    have deferred : (deferOperand (afterBump cursor) (kind p)).depth = p.depth := by
      unfold deferOperand
      split <;> exact bump_depth path
    have depth : (restoreOperand (afterBump cursor) body (kind p)).depth = p.depth := by
      unfold restoreOperand
      split <;> exact (wrapper_depth result).1.trans deferred
    unfold unaryState afterWide
    repeat' first | split | exact depth | exact (error_depth labels skip handler _ _).trans depth
  · exact (wrapper_depth first).1

theorem first_same {p q u : P} {pipe : Bool} {r : InfixInputs} {post : InnerPostfix}
    {x y : Ex} {a b : InnerBinary} {ea eb : InnerExpr} (room : CoreRoom p) (agree : Deeper p a b)
    (one : FirstOperand p pipe {r with recursive := a, expr := ea} post x q)
    (two : FirstOperand p pipe {r with recursive := b, expr := eb} post y u) :
    (x,q) = (y,u) := by
  unfold FirstOperand at one two
  split at one
  next unary =>
    rw [ite_eq_left unary] at two
    obtain ⟨i, v, body, path, _, read, result, rfl, rfl⟩ := one
    obtain ⟨j, w, body', _, _, scan, other, rfl, rfl⟩ := two
    have bump := (Prod.mk.inj (settles_unique _ read scan)).2
    rw [← bump] at other ⊢
    have same := wrapper_same result other fun fit => by
      have ready : CoreRoom (deferOperand (afterBump i) (kind p)) := by
        unfold deferOperand
        split <;> exact room_skip path room
      refine agree (bodyState (deferOperand (afterBump i) (kind p))) ?_ ready unaryPower.toUInt8
      have depth : (deferOperand (afterBump i) (kind p)).depth = p.depth := by
        unfold deferOperand
        split <;> exact bump_depth path
      rw [← depth]
      exact body_deeper fit
    obtain ⟨rfl, rfl⟩ := Prod.mk.inj same
    rfl
  next plain =>
    rw [ite_eq_right plain] at two
    exact wrapper_same one two (fun _ => rfl)

theorem record_depth {p q : P} {report : ReportLimit} (e : Ex)
    (halt : Exhausted p depthKind p.max_depth report q) : (recordedDepth p q e).2.depth = p.depth := by
  unfold recordedDepth
  split
  · rfl
  split
  · exact (halt_depth halt).1
  · rfl

theorem cast_depth {p : P} {lhs : Ex} {r : InfixInputs} {k : UInt8} {out : Ex × P}
    (labels : LabelPass) (skip : Skipping) (handler : ErrorHandler r.report r.error)
    (path : CastPath p lhs r k out) : out.2.depth = p.depth := by
  obtain ⟨first, second, stopped, one, _, two, _, _, _, halt, rfl⟩ := path
  let q := afterBump first
  have target : (targetParser r q (castTarget q k)).depth = p.depth := by
    unfold targetParser
    split
    · exact bump_depth one
    · exact (error_depth labels skip handler q castMessage).trans (bump_depth one)
  apply (record_depth _ halt).trans
  unfold castAfter targetResult
  dsimp only
  split
  · exact (bump_depth two).trans target
  · exact target

theorem cast_same {p : P} {lhs : Ex} {r : InfixInputs} {k : UInt8} {x y : Ex × P}
    {a b : InnerBinary} {ea eb : InnerExpr}
    (one : CastPath p lhs {r with recursive := a, expr := ea} k x)
    (two : CastPath p lhs {r with recursive := b, expr := eb} k y) : x = y := by
  obtain ⟨i, j, q, _, _, _, _, read, next, stop, rfl⟩ := one
  obtain ⟨u, v, z, _, _, _, _, scan, later, halt, rfl⟩ := two
  have same := (Prod.mk.inj (settles_unique _ read scan)).2
  rw [← same] at later
  have second := (Prod.mk.inj (settles_unique _ next later)).2
  unfold castAfter at halt stop ⊢
  rw [← same, ← second] at halt ⊢
  rw [halt_unique stop halt]
  rfl

theorem place_depth {p : P} {r : InfixInputs} (labels : LabelPass) (skip : Skipping)
    (handler : ErrorHandler r.report r.error) (lhs : Ex) (k : UInt8) :
    (checkedPlace p r lhs 0 k).2.depth = p.depth := by
  unfold checkedPlace
  split
  · split
    · rfl
    · exact error_depth labels skip handler p wrappingMessage
  · rfl

theorem rhs_depth {p : P} {r : InfixInputs} {lhs : Ex} {k : UInt8} {step : BinaryStep} {out : Ex × P}
    (labels : LabelPass) (skip : Skipping) (handler : ErrorHandler r.report r.error)
    (path : OrdinaryPath p lhs r k step out) : out.2.depth = p.depth := by
  obtain ⟨cursor, rhs, q, stopped, walk, _, _, _, ready, halt, rfl⟩ := path
  exact (record_depth _ halt).trans
    (ready.trans ((bump_depth walk).trans (place_depth labels skip handler lhs k)))

def DeeperExpr (p : P) (a b : InnerExpr) :=
  ∀ u : P, p.depth < u.depth → CoreRoom u → a u = b u

theorem expr_mono {p q : P} {a b : InnerExpr} (agree : DeeperExpr p a b)
    (increased : p.depth ≤ q.depth) : DeeperExpr q a b := by
  intro u live
  exact agree u (UInt64.lt_of_le_of_lt increased live)

theorem rhs_same {p : P} {r : InfixInputs} {lhs : Ex} {k : UInt8} {step : BinaryStep} {x y : Ex × P}
    {a b : InnerBinary} {ea eb : InnerExpr}
    (labels : LabelPass) (skip : Skipping) (handler : ErrorHandler r.report r.error)
    (room : CoreRoom p) (agree : Deeper p a b) (expr : DeeperExpr p ea eb)
    (one : OrdinaryPath p lhs {r with recursive := a, expr := ea} k step x)
    (two : OrdinaryPath p lhs {r with recursive := b, expr := eb} k step y) : x = y := by
  obtain ⟨i, left, u, q, path, _, read, first, _, stop, rfl⟩ := one
  obtain ⟨j, right, v, z, _, _, scan, other, _, halt, rfl⟩ := two
  have same := (Prod.mk.inj (settles_unique _ read scan)).2
  rw [← same] at other
  have equal := wrapper_same first other fun fit => by
    have place : CoreRoom (checkedPlace p r lhs 0 k).2 := by
      unfold checkedPlace
      split
      · split
        · exact room
        · obtain ⟨z, h, eq⟩ := error_bound labels skip handler p wrappingMessage
          rw [eq]
          exact error_room _ h room
      · exact room
    have depth := (bump_depth path).trans (place_depth (p := p) labels skip handler lhs k)
    have live : p.depth < (bodyState (afterBump i)).depth := by
      rw [← depth]
      exact body_deeper fit
    unfold rhsEntry
    split
    · exact expr (bodyState (afterBump i)) live (room_skip path place)
    · exact agree (bodyState (afterBump i)) live (room_skip path place) step.next_min
  obtain ⟨rfl, rfl⟩ := Prod.mk.inj equal
  rw [halt_unique stop halt]
  rfl

theorem deeper_mono {p q : P} {a b : InnerBinary} (agree : Deeper p a b)
    (increased : p.depth ≤ q.depth) : Deeper q a b := by
  intro u live
  exact agree u (UInt64.lt_of_le_of_lt increased live)

theorem gate_depth {p q : P} {report : ReportLimit}
    (stopped : Exhausted p depthKind p.max_depth report q) :
    p.depth ≤ (enteredDepth p q).2.depth := by
  unfold enteredDepth
  split
  · exact UInt64.le_refl _
  split
  · exact UInt64.le_of_eq (halt_depth stopped).1.symm
  next fit => exact UInt64.le_of_lt (body_deeper (UInt64.not_le.mp fit))

theorem step_depth {p : P} {lhs : Ex} {r : InfixInputs} {floor : UInt8} {out : Ex × P}
    (labels : LabelPass) (skip : Skipping) (handler : ErrorHandler r.report r.error)
    (step : Iteration p lhs r floor (.again out)) : p.depth ≤ out.2.depth := by
  obtain ⟨q, left, right, halt, cast, rhs, branch⟩ := step
  have depth := gate_depth halt
  unfold continueStep at branch
  split at branch
  · contradiction
  split at branch
  · contradiction
  split at branch
  · contradiction
  split at branch
  · rw [LoopAction.again.inj branch, cast_depth labels skip handler cast]
    exact depth
  · rw [LoopAction.again.inj branch, rhs_depth labels skip handler rhs]
    exact depth

theorem step_same {p : P} {r : InfixInputs} {lhs : Ex} {floor : UInt8} {x y : LoopAction}
    {a b : InnerBinary} {ea eb : InnerExpr}
    (labels : LabelPass) (skip : Skipping) (handler : ErrorHandler r.report r.error)
    (room : CoreRoom p) (agree : Deeper p a b) (expr : DeeperExpr p ea eb)
    (one : Iteration p lhs {r with recursive := a, expr := ea} floor x)
    (two : Iteration p lhs {r with recursive := b, expr := eb} floor y) : x = y := by
  obtain ⟨q, c, u, halt, cast, rhs, rfl⟩ := one
  obtain ⟨z, d, v, stop, coerce, next, rfl⟩ := two
  obtain rfl := halt_unique halt stop
  have entered : CoreRoom (enteredDepth p q).2 := by
    unfold enteredDepth
    split
    · exact room
    split
    · exact room_halt halt room
    · exact room
  rw [cast_same cast coerce, rhs_same labels skip handler entered (deeper_mono agree (gate_depth halt))
    (expr_mono expr (gate_depth halt)) rhs next]

theorem trace_same {labels labels' : LabelPass} {skip skip' : Skipping} {base base' : Shifter}
    {p : P} {r : InfixInputs} {lhs : Ex} {floor : UInt8} {x y : Ex × P} {a b : InnerBinary} {ea eb : InnerExpr}
    (handler : ErrorHandler r.report r.error) (calls : PreservesRoom {r with recursive := a, expr := ea})
    (room : CoreRoom p) (agree : Deeper p a b) (expr : DeeperExpr p ea eb)
    (one : InfixTrace labels skip base {r with recursive := a, expr := ea} floor p lhs x)
    (two : InfixTrace labels' skip' base' {r with recursive := b, expr := eb} floor p lhs y) : x = y := by
  induction one with
  | done step _ =>
    cases two with
    | done other _ => exact LoopAction.done.inj (step_same labels skip handler room agree expr step other)
    | more other _ _ => cases step_same labels skip handler room agree expr step other
  | more step _ _ ih =>
    cases two with
    | done other _ => cases step_same labels skip handler room agree expr step other
    | more other _ rest =>
      obtain rfl := LoopAction.again.inj (step_same labels skip handler room agree expr step other)
      have inc := step_depth (r := {r with recursive := a, expr := ea}) labels skip handler step
      exact ih (iteration_progress calls room step).1
        (deeper_mono agree inc) (expr_mono expr inc) rest

/-- All binary callbacks on a live path start at a strictly greater parser
    depth. Every other invocation in the auxiliary paths is immaterial to
    the emitted return value. -/
theorem binary_pair_same {labels labels' : LabelPass} {skip skip' : Skipping} {base base' : Shifter}
    {p : P} {r : InfixInputs} {pipe : Bool} {post : InnerPostfix} {floor : UInt8}
    {x y : Ex × P} {a b : InnerBinary} {ea eb : InnerExpr}
    (handler : ErrorHandler r.report r.error) (calls : PreservesRoom {r with recursive := a, expr := ea})
    (room : CoreRoom p) (agree : Deeper p a b) (expr : DeeperExpr p ea eb)
    (suffixes : PostfixRoom post)
    (one : CoreBinaryResult labels skip base p floor pipe {r with recursive := a, expr := ea} post x)
    (two : CoreBinaryResult labels' skip' base' p floor pipe {r with recursive := b, expr := eb} post y) :
    x = y := by
  obtain ⟨lhs, q, start, trace⟩ := one
  obtain ⟨rhs, u, first, path⟩ := two
  obtain ⟨rfl, rfl⟩ := Prod.mk.inj (first_same room agree start first)
  exact trace_same handler calls (prefix_room calls suffixes room start)
    (deeper_mono agree (UInt64.le_of_eq (first_depth (r := {r with recursive := a, expr := ea}) labels skip handler start).symm))
    (expr_mono expr (UInt64.le_of_eq (first_depth (r := {r with recursive := a, expr := ea}) labels skip handler start).symm)) trace path


theorem binary_same {labels labels' : LabelPass} {skip skip' : Skipping} {base base' : Shifter}
    {p : P} {r : InfixInputs} {pipe : Bool} {post : InnerPostfix} {floor : UInt8}
    {x y : Ex × P} {a b : InnerBinary}
    (handler : ErrorHandler r.report r.error) (calls : PreservesRoom {r with recursive := a})
    (room : CoreRoom p) (agree : Deeper p a b)
    (suffixes : PostfixRoom post)
    (one : CoreBinaryResult labels skip base p floor pipe {r with recursive := a} post x)
    (two : CoreBinaryResult labels' skip' base' p floor pipe {r with recursive := b} post y) :
    x = y :=
  binary_pair_same (r := r) (ea := r.expr) (eb := r.expr) handler calls room agree
    (fun _ _ _ => rfl) suffixes one two

end Lookup.Vesper.InternerProof
