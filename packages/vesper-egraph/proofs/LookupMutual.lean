namespace Lookup.Vesper.InternerProof
open LookupEquations

theorem dispatch_same (r : ExpressionCalls) {a b : BinaryBody} {report : ReportLimit}
    {u v : P → UInt64 × P} {f g : P → UInt64 → Ex × P}
    (one : DispatchLinks (attachExpr r u f) a report)
    (two : DispatchLinks (attachExpr r v g) b report)
    (p : P) (room : CoreRoom p) (agree : Deeper p a.run b.run) :
    emitExpr (attachExpr r u f) p = emitExpr (attachExpr r v g) p := by
  let q := openedExpr p
  have same : u = v := by
    funext x
    exact settles_unique _ (one.1 x) (two.1 x)
  subst v
  have binary : f q 0 = g q 0 := by
    refine wrapper_same (one.2 q 0).1 (two.2 q 0).1 ?_
    intro fit
    exact agree (bodyState q) (body_deeper fit) room 0
  rw [expression_dispatch, expression_dispatch]
  dsimp only [exprFirst, exprRegion, exprCycle, exprJump, exprTail, attachExpr]
  rw [show f (openedExpr p) 0 = g (openedExpr p) 0 from binary]

structure LinkedImports (r : InfixInputs) (post : InnerPostfix) (forms : ExpressionCalls) : Prop where
  error : ErrorHandler r.report r.error
  suffixes : PostfixRoom post
  postIndex : ∀ p flag entry t, SavedIndex p entry t → SavedIndex (post p flag).2 entry t
  variants : VariantFrames forms

structure ExpressionLayer (r : InfixInputs) (forms : ExpressionCalls) (body : BinaryBody) where
  bump : P → UInt64 × P
  binary : P → UInt64 → Ex × P
  calls : DispatchLinks (attachExpr forms bump binary) body r.report
  frame : ExprVariant (emitExpr (attachExpr forms bump binary))

variable {r : InfixInputs} {post : InnerPostfix} {forms : ExpressionCalls}
variable {labels : LabelPass} {skip : Skipping} {base : Shifter}

def configured {body : BinaryBody} (layer : ExpressionLayer r forms body) : InfixInputs :=
  {r with expr := emitExpr (attachExpr forms layer.bump layer.binary)}

theorem configure_frame (imports : LinkedImports r post forms)
    {body : BinaryBody} (layer : ExpressionLayer r forms body) :
    BinaryImports (configured layer) post :=
  ⟨imports.error, fun p => (layer.frame p).1, imports.suffixes,
    fun p => (layer.frame p).2, imports.postIndex⟩

def LinkedStep (labels : LabelPass) (skip : Skipping) (base : Shifter) (r : InfixInputs)
    (post : InnerPostfix) (forms : ExpressionCalls) (input output : BinaryBody) :=
  ∃ layer : ExpressionLayer r forms input,
    Implements labels skip base (configured layer) post input output

theorem linked_next (labels : LabelPass) (skip : Skipping) (base : Shifter)
    (imports : LinkedImports r post forms) (input : BinaryBody) :
    ∃ out, LinkedStep labels skip base r post forms input out := by
  obtain ⟨bump, binary, actual, preserved⟩ :=
    linked_expression labels skip forms input r.report imports.variants
  let layer : ExpressionLayer r forms input := ⟨bump, binary, actual, preserved⟩
  obtain ⟨out, step⟩ := next_body labels skip base (configure_frame imports layer) input
  exact ⟨out, layer, step⟩

theorem linked_same {labels' : LabelPass} {skip' : Skipping} {base' : Shifter}
    {a b x y : BinaryBody} (imports : LinkedImports r post forms)
    (left : LinkedStep labels skip base r post forms a x)
    (right : LinkedStep labels' skip' base' r post forms b y)
    (p : P) (floor : UInt8) (pipe : Bool) (room : CoreRoom p) (agree : Deeper p a.run b.run) :
    x.run p floor.toUInt64 pipe = y.run p floor.toUInt64 pipe := by
  obtain ⟨l, first⟩ := left
  obtain ⟨h, second⟩ := right
  have bounded := (imported_frame labels skip (configure_frame imports l) a).1
  have expr : DeeperExpr p (configured l).expr (configured h).expr := by
    intro q live valid
    exact dispatch_same forms l.calls h.calls q valid (deeper_mono agree (UInt64.le_of_lt live))
  exact binary_pair_same (r := r) (ea := (configured l).expr) (eb := (configured h).expr)
    imports.error bounded room agree expr imports.suffixes
    (first p floor pipe room).1 (second p floor pipe room).1

def JointLayers (labels : LabelPass) (skip : Skipping) (base : Shifter)
    (r : InfixInputs) (post : InnerPostfix) (forms : ExpressionCalls) (f : Nat → BinaryBody) :=
  ∀ n, LinkedStep labels skip base r post forms (f n) (f (n+1))

theorem joint_layers {labels' : LabelPass} {skip' : Skipping} {base' : Shifter}
    {f g : Nat → BinaryBody}
    (imports : LinkedImports r post forms)
    (left : JointLayers labels skip base r post forms f)
    (right : JointLayers labels' skip' base' r post forms g)
    (p : P) (floor : UInt8) (pipe : Bool) (a b : Nat) (room : CoreRoom p)
    (first : depthRoom p ≤ a) (second : depthRoom p ≤ b) :
    (f a).run p floor.toUInt64 pipe = (g b).run p floor.toUInt64 pipe := by
  induction a generalizing b p floor pipe with
  | zero => have := depth_room p; omega
  | succ a ih =>
    cases b with
    | zero => have := depth_room p; omega
    | succ b =>
      refine linked_same imports (left a) (right b) p floor pipe room ?_
      intro q live valid min
      have lt := depth_decreases live
      exact ih q min false b valid (by omega) (by omega)

theorem joint_close {f : Nat → BinaryBody}
    (imports : LinkedImports r post forms) (chain : JointLayers labels skip base r post forms f) :
    LinkedStep labels skip base r post forms (diagonalBody f) (diagonalBody f) := by
  obtain ⟨out, layer, actual⟩ := linked_next labels skip base imports (diagonalBody f)
  refine ⟨layer, ?_⟩
  intro p floor pipe
  dsimp only
  intro room
  obtain ⟨n, eq⟩ : ∃ n, depthRoom p = n+1 := ⟨depthRoom p - 1, by have := depth_room p; omega⟩
  have same : (diagonalBody f).run p floor.toUInt64 pipe = out.run p floor.toUInt64 pipe := by
    change (f (depthRoom p)).run p floor.toUInt64 pipe = _
    rw [eq]
    refine linked_same (labels' := labels) (skip' := skip) (base' := base) (b := diagonalBody f)
      imports (chain n) ⟨layer, actual⟩ p floor pipe room ?_
    intro q live valid min
    have lt := depth_decreases live
    exact joint_layers imports chain chain q min false n (depthRoom q) valid (by omega) (by omega)
  rw [same]
  exact actual p floor pipe room

theorem joint_parser (labels : LabelPass) (skip : Skipping) (base : Shifter)
    (imports : LinkedImports r post forms) :
    ∃ body, LinkedStep labels skip base r post forms body body := by
  let seed : BinaryBody :=
    ⟨fun p _ _ => (placeholder p, p), fun _ _ _ room => room, fun _ _ _ _ _ saved => saved⟩
  let step := linked_next labels skip base imports
  let f : Nat → BinaryBody := Nat.rec seed fun _ body => (step body).choose
  have chain : JointLayers labels skip base r post forms f := fun n => (step (f n)).choose_spec
  exact ⟨diagonalBody f, joint_close imports chain⟩

theorem joint_unique {labels' : LabelPass} {skip' : Skipping} {base' : Shifter}
    {a b : BinaryBody} {l : ExpressionLayer r forms a} {h : ExpressionLayer r forms b}
    (imports : LinkedImports r post forms)
    (one : Implements labels skip base (configured l) post a a)
    (two : Implements labels' skip' base' (configured h) post b b)
    (p : P) (room : CoreRoom p) :
    (configured l).expr p = (configured h).expr p ∧
      ∀ (floor : UInt8) pipe, a.run p floor.toUInt64 pipe = b.run p floor.toUInt64 pipe := by
  have first : JointLayers labels skip base r post forms (fun _ => a) := fun _ => ⟨l, one⟩
  have second : JointLayers labels' skip' base' r post forms (fun _ => b) := fun _ => ⟨h, two⟩
  have same (u : P) (valid : CoreRoom u) (floor : UInt8) (pipe : Bool) :=
    joint_layers imports first second u floor pipe (depthRoom u) (depthRoom u) valid
      (Nat.le_refl _) (Nat.le_refl _)
  exact ⟨dispatch_same forms l.calls h.calls p room fun q _ valid min => same q valid min false,
    same p room⟩

/-- The binary call on the default expression path and the expression call
    on an assignment RHS now refer to each other. The bodies of the other
    expression variants and postfix expressions remain explicit imports. -/
theorem joint_execution (labels : LabelPass) (skip : Skipping) (base : Shifter)
    (imports : LinkedImports r post forms) :
    ∃ (body : BinaryBody) (layer : ExpressionLayer r forms body),
      let actual := configured layer
      (∀ entry t, IndexCalls entry t (installed actual body)) ∧
      Implements labels skip base actual post body body ∧
      DispatchLinks (attachExpr forms layer.bump layer.binary) body r.report ∧
      ∀ p : P, CoreRoom p →
        ∃ out, WrapperResult p (.expr actual.expr) r.report out ∧
          Settles (fun n => «parse_expr$fuel» n p actual.expr r.report) out ∧
          CoreRoom out.2 ∧ (∀ entry t, SavedIndex p entry t → SavedIndex out.2 entry t) ∧
          ∀ (floor : UInt8) (pipe : Bool),
            let inner := body.run p floor.toUInt64 pipe
            CoreBinaryRuns labels skip base p floor pipe (installed actual body) post inner ∧
            CoreRoom inner.2 ∧ ∀ entry t, SavedIndex p entry t → SavedIndex inner.2 entry t := by
  obtain ⟨body, layer, fixed⟩ := joint_parser labels skip base imports
  have frames := (imported_frame labels skip (configure_frame imports layer) body).2
  refine ⟨body, layer, frames, fixed, layer.calls, ?_⟩
  intro p room
  let key := ExprEntry.expr (configured layer).expr
  obtain ⟨out, run, result⟩ := wrapper_total labels skip p key r.report
  have preserved := layer.frame (bodyState p)
  refine ⟨out, result, run.2, room_wrapper (key := key) room (preserved.1 room) result, ?_, ?_⟩
  · intro entry t saved
    exact saved_wrap (key := key) saved (preserved.2 entry t) result
  intro floor pipe
  exact ⟨(fixed p floor pipe room).2, body.room p _ _ room, body.saved p _ _⟩

end Lookup.Vesper.InternerProof
