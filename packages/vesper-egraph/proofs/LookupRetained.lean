namespace Lookup.Vesper.InternerProof
open LookupEquations Vesper.GrammarNonMalleability.LL Vesper.GrammarNonMalleability.LL.Certificate

variable {entry : P} {t : Tokens}

theorem saved_halt {p q : P} {kind limit : UInt64} {report : ReportLimit}
    (halt : Exhausted p kind limit report q) (saved : SavedIndex p entry t) :
    SavedIndex q entry t := by
  unfold Exhausted at halt
  split at halt
  · rw [halt]; exact saved
  · obtain ⟨u, _, path⟩ := halt
    rw [drain_frame path]
    exact ⟨saved.entry, saved.tokens, saved.count, saved.ranks, saved.rows⟩

theorem saved_bump {p q : P} {i : UInt64} (path : ToOperator i p q)
    (saved : SavedIndex p entry t) : SavedIndex (afterBump q) entry t := by
  have h := saved_transition saved path
  unfold afterBump
  split
  · exact ⟨h.entry, h.tokens, h.count, h.ranks, h.rows⟩
  · exact h

theorem saved_error {p : P} {r : InfixInputs} (labels : LabelPass) (skip : Skipping)
    (handler : ErrorHandler r.report r.error) (msg : String)
    (saved : SavedIndex p entry t) : SavedIndex (r.error p msg).2 entry t := by
  obtain ⟨q, halt, eq⟩ := error_bound labels skip handler p msg
  rw [eq]
  unfold errorResult
  split
  · exact saved
  split
  · exact saved_halt halt saved
  · exact ⟨saved.entry, saved.tokens, saved.count, saved.ranks, saved.rows⟩

theorem saved_record {p q : P} {report : ReportLimit} (e : Ex)
    (halt : Exhausted p depthKind p.max_depth report q) (saved : SavedIndex p entry t) :
    SavedIndex (recordedDepth p q e).2 entry t := by
  unfold recordedDepth
  split
  · exact saved
  split
  · exact saved_halt halt saved
  · exact saved

theorem saved_enter {p q : P} {report : ReportLimit}
    (halt : Exhausted p depthKind p.max_depth report q) (saved : SavedIndex p entry t) :
    SavedIndex (enteredDepth p q).2 entry t := by
  unfold enteredDepth
  split
  · exact saved
  split
  · exact saved_halt halt saved
  · exact ⟨saved.entry, saved.tokens, saved.count, saved.ranks, saved.rows⟩

theorem saved_wrap {p : P} {out : Ex × P} {key : ExprEntry} {report : ReportLimit}
    (saved : SavedIndex p entry t)
    (body : SavedIndex (bodyState p) entry t →
      SavedIndex (innerExpr key (bodyState p)).2 entry t)
    (result : WrapperResult p key report out) : SavedIndex out.2 entry t := by
  unfold WrapperResult at result
  split at result
  · rw [result]; exact saved
  split at result
  · obtain ⟨q, halt, rfl⟩ := result
    exact saved_halt halt saved
  have done := body ⟨saved.entry, saved.tokens, saved.count, saved.ranks, saved.rows⟩
  have back : SavedIndex (restoreDepth p (innerExpr key (bodyState p))) entry t :=
    ⟨done.entry, done.tokens, done.count, done.ranks, done.rows⟩
  dsimp only at result
  split at result
  · rw [result]; exact back
  split at result
  · obtain ⟨q, halt, rfl⟩ := result
    exact saved_halt halt back
  rw [result]
  exact back

structure IndexCalls (entry : P) (t : Tokens) (r : InfixInputs) : Prop where
  error : ErrorHandler r.report r.error
  expression : ∀ p, SavedIndex p entry t → SavedIndex (r.expr p).2 entry t
  binary : ∀ p min pipe, SavedIndex p entry t → SavedIndex (r.recursive p min pipe).2 entry t

theorem saved_first {p q : P} {pipe : Bool} {r : InfixInputs} {post : InnerPostfix}
    {lhs : Ex} (labels : LabelPass) (skip : Skipping) (calls : IndexCalls entry t r)
    (suffixes : ∀ u flag, SavedIndex u entry t → SavedIndex (post u flag).2 entry t)
    (saved : SavedIndex p entry t) (first : FirstOperand p pipe r post lhs q) :
    SavedIndex q entry t := by
  unfold FirstOperand at first
  split at first
  · obtain ⟨cursor, value, body, walk, _, _, result, rfl, _⟩ := first
    have read := saved_bump walk saved
    have deferred : SavedIndex (deferOperand (afterBump cursor) (kind p)) entry t := by
      unfold deferOperand
      split <;> exact ⟨read.entry, read.tokens, read.count, read.ranks, read.rows⟩
    have kept := saved_wrap (key := .binary unaryPower false r.recursive) deferred
      (calls.binary _ _ _) result
    have restored : SavedIndex (restoreOperand (afterBump cursor) body (kind p)) entry t := by
      unfold restoreOperand
      split <;> exact ⟨kept.entry, kept.tokens, kept.count, kept.ranks, kept.rows⟩
    unfold unaryState afterWide
    repeat' first | split | exact restored | exact saved_error labels skip calls.error _ restored
  · exact saved_wrap (key := .postfix pipe post) saved (suffixes _ pipe) first

theorem saved_after_cast {p : P} {r : InfixInputs} {k : UInt8} {lhs : Ex} {out : Ex × P}
    (labels : LabelPass) (skip : Skipping) (handler : ErrorHandler r.report r.error)
    (saved : SavedIndex p entry t) (path : CastPath p lhs r k out) :
    SavedIndex out.2 entry t := by
  obtain ⟨first, second, stopped, one, _, two, _, _, _, halt, rfl⟩ := path
  let q := afterBump first
  have read := saved_bump one saved
  have target : SavedIndex (targetParser r q (castTarget q k)) entry t := by
    unfold targetParser
    split
    · exact read
    · exact saved_error labels skip handler castMessage read
  apply saved_record _ halt
  unfold castAfter targetResult
  dsimp only
  split
  · exact saved_bump two target
  · exact target

theorem saved_after_rhs {p : P} {r : InfixInputs} {k : UInt8} {lhs : Ex} {out : Ex × P}
    {step : BinaryStep} (labels : LabelPass) (skip : Skipping) (calls : IndexCalls entry t r)
    (saved : SavedIndex p entry t) (path : OrdinaryPath p lhs r k step out) :
    SavedIndex out.2 entry t := by
  obtain ⟨cursor, rhs, q, stopped, walk, _, _, result, _, halt, rfl⟩ := path
  have place : SavedIndex (checkedPlace p r lhs 0 k).2 entry t := by
    unfold checkedPlace
    split
    · split
      · exact saved
      · exact saved_error labels skip calls.error wrappingMessage saved
    · exact saved
  apply saved_record _ halt
  refine saved_wrap (saved_bump walk place) ?_ result
  unfold rhsEntry
  split
  · exact calls.expression _
  · exact calls.binary _ _ _

def actionState : LoopAction → P
  | .done x | .again x => x.2

theorem saved_step {p : P} {r : InfixInputs} {floor : UInt8} {lhs : Ex} {a : LoopAction}
    (labels : LabelPass) (skip : Skipping) (calls : IndexCalls entry t r)
    (saved : SavedIndex p entry t) (step : Iteration p lhs r floor a) :
    SavedIndex (actionState a) entry t := by
  obtain ⟨q, cast, rhs, halt, left, right, rfl⟩ := step
  have entered := saved_enter halt saved
  unfold continueStep
  split
  · exact saved
  split
  · exact saved_halt halt saved
  split
  · exact entered
  split
  · exact saved_after_cast labels skip calls.error entered left
  · exact saved_after_rhs labels skip calls entered right

theorem saved_trace {labels : LabelPass} {skip : Skipping} {base : Shifter}
    {p : P} {r : InfixInputs} {floor : UInt8} {lhs : Ex} {out : Ex × P}
    (calls : IndexCalls entry t r) (saved : SavedIndex p entry t)
    (trace : InfixTrace labels skip base r floor p lhs out) :
    SavedIndex out.2 entry t := by
  induction trace with
  | done step _ => exact saved_step labels skip calls saved step
  | more step _ _ ih => exact ih (saved_step labels skip calls saved step)

theorem saved_binary {labels : LabelPass} {skip : Skipping} {base : Shifter}
    {p : P} {r : InfixInputs} {floor : UInt8} {pipe : Bool} {post : InnerPostfix} {out : Ex × P}
    (calls : IndexCalls entry t r)
    (suffixes : ∀ u flag, SavedIndex u entry t → SavedIndex (post u flag).2 entry t)
    (saved : SavedIndex p entry t)
    (path : CoreBinaryResult labels skip base p floor pipe r post out) :
    SavedIndex out.2 entry t := by
  obtain ⟨lhs, q, first, trace⟩ := path
  exact saved_trace calls (saved_first labels skip calls suffixes saved first) trace

theorem bump_position {v u : P} {i : UInt64} (path : ToOperator i v u) :
    (advance u).pos = i + 1 := by
  induction path with
  | here eq => rw [← eq]; rfl
  | next _ _ _ ih => exact ih

theorem selected_bump {v q : P} {i k : UInt64}
    (skip : Skipping) (saved : SavedIndex v entry t) (room : t.kind.size < 2^32)
    (atRow : AtOperator t v.pos i) (live : token_kind t i ≠ k_eof)
    (actual : Settles (fun n => «bump$fuel» n v) (k,q)) :
    k = i ∧ q.pos = i+1 ∧ SavedIndex q entry t ∧ Bumped skip v i q := by
  have current : AtOperator v.t v.pos i := saved.tokens.symm ▸ atRow
  have count : v.ntok.toNat = v.t.kind.size := by
    rw [saved.count, saved.tokens]
    exact Nat.mod_eq_of_lt (by omega)
  obtain ⟨u, path⟩ := to_operator v i current
  have run := trace_bump skip count current (by rw [saved.tokens]; exact live) path
  obtain ⟨rfl, rfl⟩ := Prod.mk.inj (settles_unique _ actual run.2)
  exact ⟨rfl, bump_position path, saved_transition saved path, run⟩

theorem cast_path_grammar (g : Grammar String String) (decisions : Decisions String String)
    (checked : Casts.checks g decisions) (op : Casts.Op)
    (r : LexerRun) (seed : NameSeeds)
    (classify : r.classify = true) (size : r.src.size < 2^32)
    (initial : UInt64) (fuel : Nat) (enough : r.maxTok.toNat < fuel)
    (result : Tokens) (ok : result.limited = false) (room : result.kind.size < 2^32)
    (run : lexTable (emittedLexer r seed) initial fuel =
      some result)
    (v entry : P) (saved : SavedIndex v entry result) (skip : Skipping) (i j : UInt64)
    (start : v.pos.toNat ≤ i.toNat) (order : i.toNat < j.toNat)
    (inside : j.toNat + 1 < result.kind.size)
    (leading : TriviaBetween result v.pos i) (gap : TriviaBetween result (i+1) j)
    (hit : castAt r.src (token_start result i) = some op)
    (target : String) (spelling : NameSpan r.src (token_start result j)
      (identifierEnd r.src (token_start result j)) target)
    {callbacks : InfixInputs} {lhs : Ex} {out : Ex × P}
    (path : CastPath v lhs callbacks (kind v) out) :
    let p := token_start result j
    ∃ q, Bumped skip v i q ∧ SavedIndex q entry result ∧ q.pos = i+1 ∧
      (castTarget q (kind v) ↔ CastDecision g decisions op q) ∧
      (ordinaryAt r.src p ∧ token_kind result j = k_lower ∧
        castTarget q (kind v) ↔ target ∈ Casts.targets) ∧
      (target ∈ Casts.targets → ∃ u stopped,
        Bumped skip q j u ∧ SavedIndex u entry result ∧ u.pos = j+1 ∧
        Exhausted u depthKind u.max_depth callbacks.report stopped ∧
        out = recordedDepth u stopped (castValue lhs u)) := by
  intro p
  obtain ⟨code, _, operator, accepted⟩ :=
    emitted_cast_context g decisions checked op r seed classify size initial fuel enough result
      ok room run v entry saved skip i j start order inside leading gap hit target spelling
  obtain ⟨first, second, stopped, _, _, _, _, one, two, halt, same⟩ := path
  let q := afterBump first
  have cast : AtOperator result v.pos i :=
    ⟨start, by omega, leading, by rw [code]; cases op <;> decide⟩
  obtain ⟨_, pos, kept, read⟩ := selected_bump skip saved room cast
    (by rw [code]; cases op <;> decide) one
  have valid : ordinaryAt r.src p ∧ token_kind result j = k_lower ∧
      castTarget q (kind v) ↔ target ∈ Casts.targets := by
    constructor
    · rintro ⟨plain, lower, valid⟩
      exact accepted.mp ⟨plain, lower, ordinary_symbol r seed classify size initial fuel enough
        result ok room run j inside plain, q, read, valid⟩
    · intro member
      obtain ⟨plain, lower, _, u, actual, good⟩ := accepted.mpr member
      have eq := (Prod.mk.inj (settles_unique _ actual.2 one)).2
      rw [eq] at good
      exact ⟨plain, lower, good⟩
  refine ⟨q, read, kept, pos, by rw [operator, cast_trace g decisions checked op], valid, ?_⟩
  intro member
  obtain ⟨_, low, good⟩ := valid.mpr member
  have here : AtOperator result q.pos j := by
    rw [show q.pos = i+1 from pos]
    refine ⟨?_, by omega, gap, by rw [low]; decide⟩
    rw [UInt64.toNat_add, UInt64.toNat_one, Nat.mod_eq_of_lt (by omega)]
    omega
  unfold castAfter targetResult targetParser at halt same
  unfold targetParser at two
  simp only [q, good, ite_true, Bool.true_or] at two halt same
  obtain ⟨_, next, fresh, later⟩ := selected_bump skip kept room here
    (by rw [low]; decide) two
  exact ⟨afterBump second, stopped, later, fresh, next, halt, same⟩

theorem cast_branch {p : P} {r : InfixInputs} {lhs : Ex} {out : Ex × P}
    {floor : UInt8} {op : Casts.Op}
    (step : Iteration p lhs r floor (.again out)) (operator : kind p = castKind op) :
    CastPath (bodyState p) lhs r (kind (bodyState p)) out := by
  obtain ⟨halted, cast, rhs, _, path, _, branch⟩ := step
  have coerce : (binary_step (kind p) 0 floor).cast = true := by
    rw [(binary_core _ _).2.2.1, operator, (cast_flags op).1]
  unfold continueStep at branch
  split at branch
  · contradiction
  split at branch
  · contradiction
  split at branch
  · contradiction
  next allowed =>
    rw [LoopAction.again.inj branch]
    unfold enteredDepth at path allowed
    split at allowed
    · contradiction
    next live =>
      rw [ite_eq_right live] at path
      split at allowed
      · contradiction
      next depth =>
        rw [ite_eq_right depth] at path
        exact path

/-- The prefix starts at the actual first operand and can only extend by
    a generated call that returns to the loop. -/
inductive LoopPrefix (labels : LabelPass) (skip : Skipping) (base : Shifter)
    (r : InfixInputs) (post : InnerPostfix) (pipe : Bool) (floor : UInt8) (start : P) :
    P → Ex → Prop
  | first {q x} (path : FirstOperand start pipe r post x q) :
      LoopPrefix labels skip base r post pipe floor start q x
  | next {p x pair} (prior : LoopPrefix labels skip base r post pipe floor start p x)
      (step : Iteration p x r floor (.again pair))
      (runs : RunsIteration labels skip base p x r floor (.again pair)) :
      LoopPrefix labels skip base r post pipe floor start pair.2 pair.1

theorem saved_prefix {labels : LabelPass} {skip : Skipping} {base : Shifter}
    {p v : P} {r : InfixInputs} {floor : UInt8} {pipe : Bool} {post : InnerPostfix} {x : Ex}
    (calls : IndexCalls entry t r)
    (suffixes : ∀ u flag, SavedIndex u entry t → SavedIndex (post u flag).2 entry t)
    (saved : SavedIndex p entry t)
    (path : LoopPrefix labels skip base r post pipe floor p v x) :
    SavedIndex v entry t := by
  induction path with
  | first operand => exact saved_first labels skip calls suffixes saved operand
  | next _ step _ ih => exact saved_step labels skip calls ih step

/-- Prefixes rooted at a generated parser initializer. Re-entering an
    operand changes depth. A returned operand may be followed by another
    bump, report, gate or complete expression. -/
inductive ParserPrefix (labels : LabelPass) (skip : Skipping) (base : Shifter)
    (r : InfixInputs) (post : InnerPostfix) (entry : P) : P → Prop
  | start : ParserPrefix labels skip base r post entry (indexResult entry)
  | gate {p q} (prior : ParserPrefix labels skip base r post entry p)
      (limit : Exhausted p depthKind p.max_depth r.report q) :
      ParserPrefix labels skip base r post entry (enteredDepth p q).2
  | bump {p q i} (prior : ParserPrefix labels skip base r post entry p)
      (path : ToOperator i p q)
      (run : Settles (fun n => «bump$fuel» n p) (i,afterBump q)) :
      ParserPrefix labels skip base r post entry (afterBump q)
  | error {p} (prior : ParserPrefix labels skip base r post entry p) (msg : String) :
      ParserPrefix labels skip base r post entry (r.error p msg).2
  | inner {p floor pipe out} (prior : ParserPrefix labels skip base r post entry p)
      (path : CoreBinaryResult labels skip base p floor pipe r post out)
      (run : CoreBinaryRuns labels skip base p floor pipe r post out) :
      ParserPrefix labels skip base r post entry out.2
  | operand {p stop floor pipe body halted}
      (prior : ParserPrefix labels skip base r post entry p)
      (enter : Exhausted p depthKind p.max_depth r.report stop)
      (path : CoreBinaryResult labels skip base (enteredDepth p stop).2 floor pipe r post body)
      (finish : Exhausted (restoreDepth p body) depthKind (restoreDepth p body).max_depth
        r.report halted) :
      ParserPrefix labels skip base r post entry
        (binaryReturn p (enteredDepth p stop) body halted).2

theorem saved_parser {labels : LabelPass} {skip : Skipping} {base : Shifter}
    {r : InfixInputs} {post : InnerPostfix} {v : P}
    (calls : IndexCalls entry t r)
    (suffixes : ∀ u flag, SavedIndex u entry t → SavedIndex (post u flag).2 entry t)
    (first : SavedIndex (indexResult entry) entry t)
    (path : ParserPrefix labels skip base r post entry v) : SavedIndex v entry t := by
  induction path with
  | start => exact first
  | gate _ limit ih => exact saved_enter limit ih
  | bump _ walk _ ih => exact saved_bump walk ih
  | error _ msg ih => exact saved_error labels skip calls.error msg ih
  | inner _ path _ ih => exact saved_binary calls suffixes ih path
  | operand _ gate path finish ih =>
    have ready := saved_enter gate ih
    unfold binaryReturn
    split
    · exact ready
    have back := saved_binary calls suffixes ready path
    exact saved_record _ finish ⟨back.entry, back.tokens, back.count, back.ranks, back.rows⟩

/-- Starting from the parser initializer, preserve the index through the first
    operand and each repeated infix call. The depth gate, selected bump and
    consumed target below come from the generated iteration. -/
theorem loop_cast (g : Grammar String String) (decisions : Decisions String String)
    (checked : Casts.checks g decisions) (op : Casts.Op)
    (r : LexerRun) (seed : NameSeeds)
    (classify : r.classify = true) (size : r.src.size < 2^32)
    (initial : UInt64) (fuel : Nat) (enough : r.maxTok.toNat < fuel)
    (result : Tokens) (ok : result.limited = false) (room : result.kind.size < 2^32)
    (run : lexTable (emittedLexer r seed) initial fuel =
      some result)
    (v : P) (skip : Skipping) (i j : UInt64)
    (start : v.pos.toNat ≤ i.toNat) (order : i.toNat < j.toNat)
    (inside : j.toNat + 1 < result.kind.size)
    (leading : TriviaBetween result v.pos i) (gap : TriviaBetween result (i+1) j)
    (hit : castAt r.src (token_start result i) = some op)
    (target : String) (spelling : NameSpan r.src (token_start result j)
      (identifierEnd r.src (token_start result j)) target)
    (index : Indexing) (d : Diags) (syms diagnostics depth : UInt64)
    {labels : LabelPass} {base : Shifter} {callbacks : InfixInputs}
    {post : InnerPostfix} {floor : UInt8} {pipe : Bool} {lhs : Ex} {out : Ex × P}
    (calls : IndexCalls (parseInput r.src result d syms diagnostics depth) result callbacks)
    (suffixes : ∀ u flag, SavedIndex u (parseInput r.src result d syms diagnostics depth) result →
      SavedIndex (post u flag).2 (parseInput r.src result d syms diagnostics depth) result)
    {u : P} (origin : ParserPrefix labels skip base callbacks post
      (parseInput r.src result d syms diagnostics depth) u)
    (prior : LoopPrefix labels skip base callbacks post pipe floor u v lhs)
    (step : Iteration v lhs callbacks floor (.again out)) :
    let entry := parseInput r.src result d syms diagnostics depth
    let p := token_start result j
    ∃ q, Bumped skip (bodyState v) i q ∧ SavedIndex q entry result ∧ q.pos = i+1 ∧
      (castTarget q (kind v) ↔ CastDecision g decisions op q) ∧
      (ordinaryAt r.src p ∧ token_kind result j = k_lower ∧
        castTarget q (kind v) ↔ target ∈ Casts.targets) ∧
      (target ∈ Casts.targets → ∃ u stopped,
        Bumped skip q j u ∧ SavedIndex u entry result ∧ u.pos = j+1 ∧
        Exhausted u depthKind u.max_depth callbacks.report stopped ∧
        out = recordedDepth u stopped (castValue lhs u)) := by
  intro entry p
  have first := (saved_entry index r.src result d syms diagnostics depth).1
  have saved := saved_prefix calls suffixes (saved_parser calls suffixes first origin) prior
  have operator := (emitted_cast_context g decisions checked op r seed classify size initial
    fuel enough result ok room run v entry saved skip i j start order inside leading gap hit
    target spelling).2.2.1
  have entered : SavedIndex (bodyState v) entry result :=
    ⟨saved.entry, saved.tokens, saved.count, saved.ranks, saved.rows⟩
  exact cast_path_grammar g decisions checked op r seed classify size initial fuel enough result
    ok room run (bodyState v) entry entered skip i j start order inside leading gap hit target
    spelling (cast_branch step operator)

end Lookup.Vesper.InternerProof
