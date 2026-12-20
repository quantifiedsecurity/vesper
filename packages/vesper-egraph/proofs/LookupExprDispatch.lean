namespace Lookup.Vesper.InternerProof
open LookupEquations

structure ExpressionCalls where
  handle_starts : P → Bool
  handle_expr : InnerExpr
  scoped_model_starts : P → Bool
  scoped_item_name : Skipping
  block : InnerExpr
  region : InnerExpr
  «match_expr» : InnerExpr
  if_expr : InnerExpr
  loop_expr : InnerExpr
  core_while : P → Bool
  while_expr : InnerExpr
  for_header : P → UInt64 → Bool
  for_expr : InnerExpr
  jump_expr : P → Bool → Ex × P
  at_yield : P → Bool
  yield_expr : InnerExpr
  closure : InnerExpr
  at_sugar_phrase : P → Bool
  sugar_phrase : P → UInt32 → Ex × P
  bump : P → UInt64 × P
  binary : P → UInt64 → Ex × P

def openedExpr (p : P) := (start_node p expressionKind).2

def finishedExpr (out : Ex × P) := (out.1, (finish_node out.2).2)

def sugarExprKind : UInt32 := 210

def exprTail (r : ExpressionCalls) (p : P) (k : UInt8) :=
  if r.at_yield p then r.yield_expr p
  else if k == k_return then r.jump_expr p true
  else if k == k_pipe || k == k_or then r.closure p
  else if p.surface && r.at_sugar_phrase p then r.sugar_phrase p sugarExprKind
  else r.binary p 0

theorem expr_tail (r : ExpressionCalls) (p : P) (k : UInt8) :
    «$block_parse_expr_inner_62» k r.at_sugar_phrase r.at_yield r.binary r.closure r.jump_expr p
      r.sugar_phrase r.yield_expr =
      finishedExpr (exprTail r p k) := by
  simp only [exprTail, invoke_at_yield, «$block_invoke_at_yield_0», invoke_at_sugar_phrase,
    «$block_invoke_at_sugar_phrase_0», «$block_parse_expr_inner_62», «$block_parse_expr_inner_63»,
    «$block_parse_expr_inner_64», «$block_parse_expr_inner_65», «$block_parse_expr_inner_66»,
    «$block_parse_expr_inner_67», «$block_parse_expr_inner_68», «$block_parse_expr_inner_69»,
    «$block_parse_expr_inner_70», «$block_parse_expr_inner_71», «$block_parse_expr_inner_72»,
    «$block_parse_expr_inner_73», «$block_parse_expr_inner_74», «$block_parse_expr_inner_75»,
    «$block_parse_expr_inner_76», «$block_parse_expr_inner_77», «$block_parse_expr_inner_78»,
    «$block_parse_expr_inner_79», «$block_parse_expr_inner_80», «$block_parse_expr_inner_81», Id.run, pure]
  split
  · rfl
  split
  · rfl
  cases isPipe : (k == k_pipe) <;> cases isSurface : p.surface <;> simp only [Bool.false_eq_true,
    ite_false, ite_true, Bool.true_or, Bool.false_or, Bool.true_and, Bool.false_and]
  all_goals repeat' first | rfl | split
  all_goals simp_all only [ite_true] <;> rfl

def exprJump (r : ExpressionCalls) (p : P) (k w : UInt8) (cur : UInt64) :=
  let free := !bound p (tsym p cur)
  if w == w_break && free then r.jump_expr p false
  else if w == w_continue && free && jump_end (nth p 1) then
    let q := (r.bump p).2
    (parse_ex x_continue (parse_cur_start p) (last_end q) 0, q)
  else exprTail r p k

theorem expr_jump (r : ExpressionCalls) (p : P) (k w : UInt8) (cur : UInt64) :
    «$block_parse_expr_inner_47» k w cur r.at_sugar_phrase r.at_yield r.binary r.bump r.closure
      r.jump_expr p r.sugar_phrase r.yield_expr =
      finishedExpr (exprJump r p k w cur) := by
  simp only [exprJump, «$block_parse_expr_inner_47», «$block_parse_expr_inner_48»,
    «$block_parse_expr_inner_49», «$block_parse_expr_inner_50», «$block_parse_expr_inner_51»,
    «$block_parse_expr_inner_52», «$block_parse_expr_inner_53», «$block_parse_expr_inner_54»,
    «$block_parse_expr_inner_55», «$block_parse_expr_inner_56», «$block_parse_expr_inner_57»,
    «$block_parse_expr_inner_58», «$block_parse_expr_inner_59», «$block_parse_expr_inner_60»,
    «$block_parse_expr_inner_61», expr_tail, Id.run, pure]
  cases hb : (w == w_break) <;> cases hc : (w == w_continue) <;>
    cases free : (!bound p (tsym p cur)) <;>
    simp only [Bool.false_eq_true, ite_false, ite_true, Bool.false_and, Bool.true_and]
  all_goals repeat' first | rfl | split

def exprCycle (r : ExpressionCalls) (p : P) (k w : UInt8) (cur : UInt64) :=
  if w == w_loop && nth p 1 == k_l_brace then r.loop_expr p
  else if w == w_while && r.core_while p then r.while_expr p
  else if w == w_for && r.for_header p cur then r.for_expr p
  else exprJump r p k w cur

theorem expr_cycle (r : ExpressionCalls) (p : P) (k w : UInt8) (cur : UInt64) :
    «$block_parse_expr_inner_29» k w cur r.at_sugar_phrase r.at_yield r.binary r.bump r.closure
      r.core_while r.for_expr r.for_header r.jump_expr r.loop_expr p r.sugar_phrase r.while_expr
      r.yield_expr =
      finishedExpr (exprCycle r p k w cur) := by
  simp only [exprCycle, «$block_parse_expr_inner_29», «$block_parse_expr_inner_30»,
    «$block_parse_expr_inner_31», «$block_parse_expr_inner_32», «$block_parse_expr_inner_33»,
    «$block_parse_expr_inner_34», «$block_parse_expr_inner_35», «$block_parse_expr_inner_36»,
    «$block_parse_expr_inner_37», «$block_parse_expr_inner_38», «$block_parse_expr_inner_39»,
    «$block_parse_expr_inner_40», «$block_parse_expr_inner_41», «$block_parse_expr_inner_42»,
    «$block_parse_expr_inner_43», «$block_parse_expr_inner_44», «$block_parse_expr_inner_45»,
    «$block_parse_expr_inner_46», expr_jump, invoke_core_while, «$block_invoke_core_while_0»,
    invoke_for_header, «$block_invoke_for_header_0», Id.run, pure]
  cases loop : (w == w_loop) <;> cases iter : (w == w_while) <;> cases each : (w == w_for) <;>
    simp only [Bool.false_eq_true, ite_false, ite_true, Bool.false_and, Bool.true_and]
  all_goals repeat' first | rfl | split
  all_goals simp_all only [ite_true] <;> rfl

def exprRegion (r : ExpressionCalls) (p : P) (k w : UInt8) (cur : UInt64) :=
  if w == w_region && nth p 1 == k_lower && (nth p 2 == k_l_brace || nth p 2 == k_l_paren) then
    r.region p
  else if k == k_match then r.«match_expr» p
  else if k == k_if then r.if_expr p
  else exprCycle r p k w cur

theorem expr_region (r : ExpressionCalls) (p : P) (k w : UInt8) (cur : UInt64) :
    «$block_parse_expr_inner_11» k w cur r.at_sugar_phrase r.at_yield r.binary r.bump r.closure
      r.core_while r.for_expr r.for_header r.if_expr r.jump_expr r.loop_expr r.«match_expr» p r.region
      r.sugar_phrase r.while_expr r.yield_expr =
      finishedExpr (exprRegion r p k w cur) := by
  simp only [exprRegion, «$block_parse_expr_inner_11», «$block_parse_expr_inner_12»,
    «$block_parse_expr_inner_13», «$block_parse_expr_inner_14», «$block_parse_expr_inner_15»,
    «$block_parse_expr_inner_16», «$block_parse_expr_inner_17», «$block_parse_expr_inner_18»,
    «$block_parse_expr_inner_19», «$block_parse_expr_inner_20», «$block_parse_expr_inner_21»,
    «$block_parse_expr_inner_22», «$block_parse_expr_inner_23», «$block_parse_expr_inner_24»,
    «$block_parse_expr_inner_25», «$block_parse_expr_inner_26», «$block_parse_expr_inner_27»,
    «$block_parse_expr_inner_28», expr_cycle, Id.run, pure]
  cases hit : (w == w_region) <;> cases lower : (nth p 1 == k_lower) <;>
    cases brace : (nth p 2 == k_l_brace) <;>
    simp only [Bool.false_eq_true, ite_false, ite_true, Bool.false_and, Bool.true_and,
      Bool.true_or, Bool.false_or]
  all_goals repeat' first | rfl | split

def exprFirst (r : ExpressionCalls) (p : P) (k w : UInt8) (cur : UInt64) :=
  if k == k_handle && r.handle_starts p then
    let out := r.handle_expr {p with in_generator := false}
    (out.1, {out.2 with in_generator := p.in_generator})
  else if r.scoped_model_starts p then
    let q := (r.bump (r.bump p).2).2
    let out := r.block (r.scoped_item_name q).2
    ({out.1 with start := narrow (parse_cur_start p)}, out.2)
  else exprRegion r p k w cur

theorem expr_first (r : ExpressionCalls) (p : P) (k w : UInt8) (cur : UInt64) :
    «$block_parse_expr_inner_3» k cur r.at_sugar_phrase r.at_yield r.binary r.block r.bump r.closure
      r.core_while r.for_expr r.for_header r.handle_expr r.handle_starts r.if_expr r.jump_expr r.loop_expr
      r.«match_expr» p r.region r.scoped_item_name r.scoped_model_starts r.sugar_phrase r.while_expr
      r.yield_expr w =
      finishedExpr (exprFirst r p k w cur) := by
  simp only [exprFirst, «$block_parse_expr_inner_3», «$block_parse_expr_inner_4»,
    «$block_parse_expr_inner_5», «$block_parse_expr_inner_6», «$block_parse_expr_inner_7»,
    «$block_parse_expr_inner_8», «$block_parse_expr_inner_10», expr_region, invoke_handle_starts,
    «$block_invoke_handle_starts_0», invoke_scoped_model_starts, «$block_invoke_scoped_model_starts_0»,
      Id.run, pure]
  cases handler : (k == k_handle) <;>
    simp only [Bool.false_eq_true, ite_false, ite_true, Bool.false_and, Bool.true_and]
  all_goals repeat' first | rfl | split
  all_goals simp_all only [ite_true] <;> rfl

def emitExpr (r : ExpressionCalls) (p : P) :=
  parse_expr_inner p r.handle_starts r.handle_expr r.scoped_model_starts r.scoped_item_name r.block
    r.region r.«match_expr» r.if_expr r.loop_expr r.core_while r.while_expr r.for_header r.for_expr
    r.jump_expr r.at_yield r.yield_expr r.closure r.at_sugar_phrase r.sugar_phrase r.bump r.binary

theorem expression_dispatch (r : ExpressionCalls) (p : P) :
    let q := openedExpr p
    let cur := idx q 0
    let k := tk q cur
    let w := if k == k_lower then tword q cur else 0
    emitExpr r p = finishedExpr (exprFirst r q k w cur) := by
  simp only [emitExpr, parse_expr_inner, «$block_parse_expr_inner_0», «$block_parse_expr_inner_1»,
    «$block_parse_expr_inner_2», openedExpr, expressionKind, start_node, «$block_start_node_0»,
    expr_first, Id.run, pure]
  split <;> simp_all only [ite_true, Bool.false_eq_true, ite_false]

def ExprFrame (p q : P) :=
  (CoreRoom p → CoreRoom q) ∧ ∀ entry t, SavedIndex p entry t → SavedIndex q entry t

theorem frame_chain {p q v : P} (first : ExprFrame p q) (next : ExprFrame q v) :
    ExprFrame p v :=
  ⟨fun room => next.1 (first.1 room),
   fun entry t saved => next.2 entry t (first.2 entry t saved)⟩

theorem frame_fields {p q : P}
    (surface : q.surface = p.surface) (limit : q.max_depth = p.max_depth)
    (tokens : q.t = p.t) (count : q.ntok = p.ntok) (ranks : q.rank = p.rank) (rows : q.sig = p.sig) :
    ExprFrame p q := by
  constructor
  · simp only [CoreRoom, surface, limit, imp_self]
  · intro entry t saved
    exact ⟨saved.entry, tokens.trans saved.tokens, count.trans saved.count,
      ranks.trans saved.ranks, rows.trans saved.rows⟩

abbrev ExprVariant (f : InnerExpr) := ∀ p, ExprFrame p (f p).2

structure VariantFrames (r : ExpressionCalls) : Prop where
  handle : ExprVariant r.handle_expr
  item : ∀ p, ExprFrame p (r.scoped_item_name p).2
  block : ExprVariant r.block
  region : ExprVariant r.region
  matching : ExprVariant r.«match_expr»
  branch : ExprVariant r.if_expr
  loop : ExprVariant r.loop_expr
  test : ExprVariant r.while_expr
  iter : ExprVariant r.for_expr
  jump : ∀ p flag, ExprFrame p (r.jump_expr p flag).2
  yield : ExprVariant r.yield_expr
  closure : ExprVariant r.closure
  sugar : ∀ p, ExprFrame p (r.sugar_phrase p sugarExprKind).2

structure DispatchFrames (r : ExpressionCalls) : Prop extends VariantFrames r where
  bump : ∀ p, ExprFrame p (r.bump p).2
  binary : ∀ p, ExprFrame p (r.binary p 0).2

theorem tail_frame {r : ExpressionCalls} (ok : DispatchFrames r) (p : P) (k : UInt8) :
    ExprFrame p (exprTail r p k).2 := by
  unfold exprTail
  split
  · exact ok.yield p
  split
  · exact ok.jump p true
  split
  · exact ok.closure p
  split
  · exact ok.sugar p
  · exact ok.binary p

theorem jump_frame {r : ExpressionCalls} (ok : DispatchFrames r) (p : P) (k w : UInt8)
    (cur : UInt64) : ExprFrame p (exprJump r p k w cur).2 := by
  unfold exprJump
  dsimp only
  split
  · exact ok.jump p false
  split
  · exact ok.bump p
  · exact tail_frame ok p k

theorem region_frame {r : ExpressionCalls} (ok : DispatchFrames r) (p : P) (k w : UInt8)
    (cur : UInt64) : ExprFrame p (exprRegion r p k w cur).2 := by
  unfold exprRegion
  split
  · exact ok.region p
  split
  · exact ok.matching p
  split
  · exact ok.branch p
  unfold exprCycle
  split
  · exact ok.loop p
  split
  · exact ok.test p
  split
  · exact ok.iter p
  · exact jump_frame ok p k w cur

theorem first_frame {r : ExpressionCalls} (ok : DispatchFrames r) (p : P) (k w : UInt8)
    (cur : UInt64) : ExprFrame p (exprFirst r p k w cur).2 := by
  unfold exprFirst
  split
  · let q := { p with in_generator := false }
    have begin : ExprFrame p q := frame_fields rfl rfl rfl rfl rfl rfl
    exact frame_chain (frame_chain begin (ok.handle q)) (frame_fields rfl rfl rfl rfl rfl rfl)
  split
  · exact frame_chain (ok.bump p) (frame_chain (ok.bump _)
      (frame_chain (ok.item _) (ok.block _)))
  · exact region_frame ok p k w cur

theorem dispatch_frame {r : ExpressionCalls} (ok : DispatchFrames r) : ExprVariant (emitExpr r) := by
  intro p
  rw [expression_dispatch]
  have initial : ExprFrame p (openedExpr p) := frame_fields rfl rfl rfl rfl rfl rfl
  exact frame_chain (frame_chain initial (first_frame ok _ _ _ _))
    (frame_fields rfl rfl rfl rfl rfl rfl)

def DispatchLinks (r : ExpressionCalls) (body : BinaryBody) (report : ReportLimit) :=
  (∀ p, Settles (fun n => «bump$fuel» n p) (r.bump p)) ∧
    ∀ p min, WrapperResult p (.binary min false body.run) report (r.binary p min) ∧
      Settles (fun n => «parse_binary$fuel» n p min body.run report) (r.binary p min)

def attachExpr (r : ExpressionCalls) (bump : P → UInt64 × P)
    (binary : P → UInt64 → Ex × P) := {r with bump, binary}

theorem dispatch_links (labels : LabelPass) (skip : Skipping) (r : ExpressionCalls)
    (body : BinaryBody) (report : ReportLimit) :
    ∃ bump binary, DispatchLinks (attachExpr r bump binary) body report := by
  let cursor := fun p => (bump_ready skip p).choose
  let advance := fun p => ((cursor p).pos, afterBump (cursor p))
  let invoke := fun p min => (binary_entry labels skip p min body.run report).choose
  refine ⟨advance, invoke, ?_, ?_⟩
  · intro p
    exact (bump_ready skip p).choose_spec.2.2.2.2.2
  intro p min
  have live := (binary_entry labels skip p min body.run report).choose_spec
  exact ⟨live.1, live.2.2.1⟩

theorem linked_frames {r : ExpressionCalls} {body : BinaryBody} {report : ReportLimit}
    (skip : Skipping) (variants : VariantFrames r) (links : DispatchLinks r body report) :
    DispatchFrames r := by
  refine ⟨variants, ?_, ?_⟩
  · intro p
    obtain ⟨cursor, path, _, _, _, _, actual⟩ := bump_ready skip p
    rw [settles_unique _ (links.1 p) actual]
    exact ⟨room_skip path, fun _ _ saved => saved_bump path saved⟩
  intro p
  have result := (links.2 p 0).1
  refine ⟨fun room => room_wrapper (key := .binary 0 false body.run)
    room (body.room (bodyState p) 0 false room) result, ?_⟩
  intro entry t saved
  exact saved_wrap (key := .binary 0 false body.run) saved (body.saved (bodyState p) 0 false entry t) result

theorem linked_expression (labels : LabelPass) (skip : Skipping) (r : ExpressionCalls)
    (body : BinaryBody) (report : ReportLimit) (variants : VariantFrames r) :
    ∃ bump binary, let calls := attachExpr r bump binary
      DispatchLinks calls body report ∧ ExprVariant (emitExpr calls) := by
  obtain ⟨bump, binary, links⟩ := dispatch_links labels skip r body report
  refine ⟨bump, binary, links, ?_⟩
  have retained : VariantFrames (attachExpr r bump binary) :=
    ⟨variants.handle, variants.item, variants.block, variants.region, variants.matching,
      variants.branch, variants.loop, variants.test, variants.iter, variants.jump, variants.yield,
      variants.closure, variants.sugar⟩
  exact dispatch_frame (linked_frames skip retained links)

end Lookup.Vesper.InternerProof
