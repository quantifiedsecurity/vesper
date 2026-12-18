namespace Vesper.ArenaCorrespondence
open TableEquations

structure Pass where
  tag : UInt8
  k : MatchKinds
  propose : ArenaRequest → Option ArenaBump
  syn : ArenaSyntax
  keys : ArenaTags
  rows : Array TypeRow

variable (p : Pass) (a : Ast) (i z : UInt64) (c : Bool)

def Pass.read (p : Pass) (a : Ast) := bodyRows a p.tag p.syn.absent

noncomputable def Pass.step (p : Pass) (a : Ast) (body : UInt32) :=
  attempt_body a p.k p.rows p.syn p.keys body p.propose

theorem attempt_exact (body : UInt32) :
    p.step a body =
    match tail_at a.exprs.items a.lists.items p.syn body with
    | none => (false, a)
    | some id => match interner_request a p.k p.rows p.syn p.keys id with
      | none => (false, a)
      | some r => match p.propose r with
        | none => (false, a)
        | some b => publish_body a p.k p.rows p.syn p.keys body b := by
  cases h : tail_at a.exprs.items a.lists.items p.syn body with
  | none => simp [Pass.step, attempt_body, Id.run, pure, h]
  | some id =>
    cases hr : interner_request a p.k p.rows p.syn p.keys id with
    | none => simp [Pass.step, attempt_body, Id.run, pure, h, hr]
    | some r =>
      cases hp : p.propose r <;> simp [Pass.step, attempt_body, Id.run, pure, h, hr, hp]

abbrev ResumePass := Bool → UInt64 → UInt64 → Ast → UInt8 → MatchKinds →
    (ArenaRequest → Option ArenaBump) → ArenaSyntax → ArenaTags → Array TypeRow → Bool × Ast

abbrev ScanPass := ModuleRows → UInt64 → UInt64 → BodyAnswer

noncomputable def openIteration (scan : ScanPass) (k : ResumePass) :=
  let latch := «open_$block_rewrite_module_9» k
  let commit := «open_$block_rewrite_module_7» latch
  let skip := «open_$block_rewrite_module_8» latch
  let hit := «open_$block_rewrite_module_4» («open_$block_rewrite_module_3» commit skip)
  let done := «open_$block_rewrite_module_5» «open_$block_rewrite_module_2»
  «open_$block_rewrite_module_1» done hit (fun order items fns effects spans tag absent first last =>
    scan ⟨order, items, fns, effects, spans, tag, absent⟩ first last)
    c z i a p.tag p.k p.propose p.syn p.keys p.rows

theorem iteration_exact (scan : ScanPass) (k : ResumePass) :
    openIteration p a i z c scan k =
      match (scan (p.read a) i z).2 with
      | none => (c, a)
      | some id =>
        let r := p.step a id
        k (r.1 || c) z (scan (p.read a) i z).1 r.2 p.tag p.k p.propose p.syn p.keys p.rows := by
  unfold openIteration
  cases read : scan (p.read a) i z with
  | mk j opt =>
    unfold Pass.read bodyRows at read
    cases opt with
    | none => simp [«open_$block_rewrite_module_1», read, Id.run, pure,
        «open_$block_rewrite_module_5», «open_$block_rewrite_module_2»]
    | some id =>
      simp only [«open_$block_rewrite_module_1», read, «open_$block_rewrite_module_4»,
        «open_$block_rewrite_module_3», «open_$block_rewrite_module_7»,
        «open_$block_rewrite_module_8», «open_$block_rewrite_module_9», Id.run, pure, Pass.step]
      split <;> simp_all

theorem attempt_frame (body : UInt32) : p.read (p.step a body).2 = p.read a := by
  rw [attempt_exact]
  split
  · rfl
  · split
    · rfl
    · split
      · rfl
      · exact (publish_frame a p.k p.rows p.syn p.keys body _ p.tag p.syn.absent).2.1

noncomputable def passFuel (n : Nat) : Option (Bool × Ast) :=
  «$block_rewrite_module_1$fuel» n c z i a p.tag p.k p.propose p.syn p.keys p.rows

theorem pass_next (n : Nat) :
    passFuel p a i z c (n + 1) =
      (bodyFuel n (.entry (p.read a) i z)).bind fun result =>
        match result.2 with
        | none => «$block_rewrite_module_5$fuel» n c a
        | some b => «$block_rewrite_module_4$fuel» n c result.1 b z a
            p.tag p.k p.propose p.syn p.keys p.rows := by
  unfold passFuel
  rw [«$block_rewrite_module_1$fuel»]
  refine congrArg (Option.bind (bodyFuel n (.entry (p.read a) i z))) ?_
  funext result
  obtain ⟨_, _ | _⟩ := result <;> rfl

theorem pass_done (n : Nat) :
    «$block_rewrite_module_5$fuel» (m := Option) n c a =
      if 2 ≤ n then some (c, a) else none := by
  match n with
  | 0 | 1 | _ + 2 => rfl

theorem pass_apply (j : UInt64) (b : UInt32) (n : Nat) :
    «$block_rewrite_module_4$fuel» (m := Option) (n + 1) c j b z a
        p.tag p.k p.propose p.syn p.keys p.rows =
      «$block_rewrite_module_3$fuel» n c j z a p.tag p.k p.propose p.syn p.keys p.rows b := by
  rw [«$block_rewrite_module_4$fuel»]

theorem pass_latch (n : Nat) :
    «$block_rewrite_module_9$fuel» (m := Option) (n + 1) z i a
        p.tag p.k p.propose p.syn p.keys p.rows c =
      passFuel p a i z c n := by
  rw [«$block_rewrite_module_9$fuel»]
  rfl

theorem pass_hit (j : UInt64) (b : UInt32) (n : Nat) :
    «$block_rewrite_module_4$fuel» (m := Option) n c j b z a
      p.tag p.k p.propose p.syn p.keys p.rows =
      if 4 ≤ n then passFuel p (p.step a b).2 j z ((p.step a b).1 || c) (n - 4) else none := by
  match n with
  | 0 | 1 => simp [«$block_rewrite_module_4$fuel», «$block_rewrite_module_3$fuel»] <;> rfl
  | 2 | 3 | _ + 4 =>
    simp only [pass_apply p a z c j b, «$block_rewrite_module_3$fuel», Pass.step]
    cases attempt_body a p.k p.rows p.syn p.keys b p.propose with
    | mk installed after =>
      cases installed <;>
        simp only [«$block_rewrite_module_7$fuel», «$block_rewrite_module_8$fuel»,
          pass_latch, Bool.false_eq_true, ↓reduceIte] <;> rfl

theorem scan_result {r : ModuleRows} {start limit : UInt64} {cost : Nat} {result : BodyAnswer}
    (scan : BlockRun bodyBlock (.entry r start limit) cost result) (n : Nat) :
    bodyFuel n (.entry r start limit) = if cost ≤ n then some result else none := by
  split
  · exact (body_run_iff ..).mpr ⟨cost, by assumption, scan⟩
  · rename_i short
    cases h : bodyFuel n (.entry r start limit) with
    | none => rfl
    | some answer =>
      obtain ⟨m, le, run⟩ := (body_run_iff ..).mp h
      have alt (v : BodyAnswer) : ∃ w, v ≠ w := by
        obtain ⟨j, _ | id⟩ := v
        · exact ⟨(j, some 0), by simp⟩
        · exact ⟨(j, none), by simp⟩
      exact (short ((block_run_unique alt scan run).1 ▸ le)).elim

noncomputable def drive (p : Pass) : List (UInt64 × UInt32) → Ast → Bool → Bool × Ast
  | [], a, c => (c, a)
  | (_, b) :: xs, a, c =>
    let r := p.step a b
    drive p xs r.2 (r.1 || c)

theorem pass_budget {r : ModuleRows} {start limit : UInt64} {xs : List (UInt64 × UInt32)}
    (trace : BodyTrace r limit start xs) :
    ∃ need : Nat, ∀ a c, p.read a = r → ∀ n,
      passFuel p a start limit c n =
        if need ≤ n then some (drive p xs a c) else none := by
  induction trace with
  | @done i next cost scan =>
    refine ⟨max cost 2 + 1, ?_⟩
    intro a c stable n
    cases n with
    | zero => rw [ite_eq_right (by omega)]; rfl
    | succ n =>
      rw [pass_next, stable, scan_result scan]
      by_cases enough : cost ≤ n
      · simp [enough, pass_done, drive]
        repeat' split
        all_goals first | rfl | omega
      · rw [ite_eq_right enough, ite_eq_right (by omega)]
        rfl
  | @hit i next cost b xs scan tail ih =>
    obtain ⟨need, ih⟩ := ih
    refine ⟨max cost (need + 4) + 1, ?_⟩
    intro a c stable n
    cases n with
    | zero => rw [ite_eq_right (by omega)]; rfl
    | succ n =>
      rw [pass_next, stable, scan_result scan]
      by_cases enough : cost ≤ n
      · rw [ite_eq_left enough]
        simp only [Option.bind_some, pass_hit, drive]
        rw [ih _ _ ((attempt_frame ..).trans stable)]
        repeat' split
        all_goals first | rfl | omega
      · rw [ite_eq_right enough, ite_eq_right (by omega)]
        rfl

abbrev RowVisit := UInt64 × UInt32

noncomputable def continuePass (xs : List RowVisit) : ResumePass :=
  fun c _ _ a tag k propose syn keys rows => drive ⟨tag, k, propose, syn, keys, rows⟩ xs a c

theorem executable_iteration {r : ModuleRows} {start limit : UInt64} {xs : List RowVisit}
    (trace : BodyTrace r limit start xs) :
    ∀ a c, p.read a = r → ∀ (scan : ScanPass) (cost : Nat),
      BlockRun bodyBlock (.entry r start limit) cost (scan r start limit) →
      openIteration p a start limit c scan (continuePass xs.tail) = drive p xs a c := by
  intro a c stable scan cost run
  have alt (v : BodyAnswer) : ∃ w, v ≠ w := by
    obtain ⟨j, _ | id⟩ := v
    · exact ⟨(j, some 0), by simp⟩
    · exact ⟨(j, none), by simp⟩
  rw [iteration_exact, stable]
  cases trace with
  | done s =>
    rw [(block_run_unique alt run s).2]
    rfl
  | hit s _ =>
    rw [(block_run_unique alt run s).2]
    rfl

theorem module_entry (k : ResumePass) :
    «open_rewrite_module» («open_$block_rewrite_module_0» k)
      a p.k p.rows p.syn p.keys p.tag p.propose =
    k false a.m_items.size.toUInt64 0 a p.tag p.k p.propose p.syn p.keys p.rows := rfl

theorem module_exact (fit : a.m_items.size < 2^64) :
    ∃ xs need, BodyTrace (p.read a) a.m_items.size.toUInt64 0 xs ∧
      xs.Pairwise (fun x y => x.1 < y.1) ∧
      (∀ j b, (j, b) ∈ xs ↔ Eligible (p.read a) j b) ∧
      ∀ n, «rewrite_module$fuel» (m := Option) n a p.k p.rows p.syn p.keys p.tag p.propose =
        if need ≤ n then some (drive p xs a false) else none := by
  obtain ⟨xs, trace, order, all⟩ := ast_body_trace a p.tag p.syn.absent fit
  obtain ⟨cost, fuel⟩ := pass_budget p trace
  refine ⟨xs, cost + 2, trace, order, all, ?_⟩
  intro n
  match n with
  | 0 | 1 => rw [ite_eq_right (by omega)]; rfl
  | n + 2 =>
    simp only [Nat.add_le_add_iff_right]
    exact fuel a false rfl n

/-- Running the open control-flow equations on a finite scan visits the
same rows as the fuel companion, including unsuccessful attempts. -/
inductive Executed (p : Pass) (z : UInt64) :
    UInt64 → List RowVisit → Ast → Bool → Bool × Ast → Prop where
  | stop {i next : UInt64} {a : Ast} {c : Bool} {cost : Nat}
      (run : BlockRun bodyBlock (.entry (p.read a) i z) cost (next, none))
      (exit : ∀ scan k, scan (p.read a) i z = (next, none) →
        openIteration p a i z c scan k = (c, a)) :
      Executed p z i [] a c (c, a)
  | more {i next : UInt64} {a : Ast} {c : Bool} {b : UInt32} {cost : Nat}
      {xs : List RowVisit} {answer : Bool × Ast}
      (run : BlockRun bodyBlock (.entry (p.read a) i z) cost (next, some b))
      (advance : ∀ scan k, scan (p.read a) i z = (next, some b) →
        openIteration p a i z c scan k =
          k ((p.step a b).1 || c) z next (p.step a b).2 p.tag p.k p.propose p.syn p.keys p.rows)
      (rest : Executed p z next xs (p.step a b).2 ((p.step a b).1 || c) answer) :
      Executed p z i ((next - 1, b) :: xs) a c answer

theorem trace_execution {r : ModuleRows} {start limit : UInt64} {xs : List RowVisit}
    (trace : BodyTrace r limit start xs) :
    ∀ a c, p.read a = r → Executed p limit start xs a c (drive p xs a c) := by
  induction trace with
  | done run =>
    intro a c eq
    subst r
    apply Executed.stop run
    intro scan k h
    rw [iteration_exact, h]
  | hit run _ ih =>
    intro a c eq
    subst r
    refine .more run ?_ (ih _ _ (attempt_frame ..))
    intro scan k h
    rw [iteration_exact, h]

theorem execution_trace {start limit : UInt64} {xs : List RowVisit} {answer : Bool × Ast}
    (run : Executed p limit start xs a c answer) :
    BodyTrace (p.read a) limit start xs ∧ answer = drive p xs a c := by
  induction run with
  | stop scan _ => exact ⟨.done scan, rfl⟩
  | more scan _ _ ih =>
    rw [attempt_frame] at ih
    exact ⟨.hit scan ih.1, ih.2⟩

theorem module_execution (fit : a.m_items.size < 2^64) :
    ∃ xs need, xs.Pairwise (fun x y : RowVisit => x.1 < y.1) ∧
      (∀ j b, (j, b) ∈ xs ↔ Eligible (p.read a) j b) ∧
      Executed p a.m_items.size.toUInt64 0 xs a false (drive p xs a false) ∧
      (∀ k, «open_rewrite_module» («open_$block_rewrite_module_0» k)
          a p.k p.rows p.syn p.keys p.tag p.propose =
          k false a.m_items.size.toUInt64 0 a p.tag p.k p.propose p.syn p.keys p.rows) ∧
      ∀ n answer, «rewrite_module$fuel» (m := Option) n a p.k p.rows p.syn p.keys p.tag p.propose =
        some answer ↔ need ≤ n ∧ Executed p a.m_items.size.toUInt64 0 xs a false answer := by
  obtain ⟨xs, need, trace, order, all, fuel⟩ := module_exact p a fit
  have run := trace_execution p trace a false rfl
  refine ⟨xs, need, order, all, run, module_entry p a, ?_⟩
  intro n answer
  rw [fuel]
  split
  · constructor
    · intro eq
      cases eq
      exact ⟨by assumption, run⟩
    · rintro ⟨_, actual⟩
      exact congrArg some (execution_trace p a false actual).2.symm
  · rename_i short
    simp only [short, false_and, reduceCtorEq]

def FitsAst (a : Ast) := a.exprs.items.size < 2^64 ∧ a.lits.items.size < 2^64

theorem attempt_result (body : UInt32) (fit : FitsAst a) :
    FitsAst (p.step a body).2 ∧
      (if (p.step a body).1 then
        ∃ b, publish_body a p.k p.rows p.syn p.keys body b = (true, (p.step a body).2)
      else (p.step a body).2 = a) := by
  rw [attempt_exact]
  have no : FitsAst a ∧ a = a := ⟨fit, rfl⟩
  split
  · exact no
  · split
    · exact no
    · split
      · exact no
      · rename_i b _
        refine ⟨publish_width a p.k p.rows p.syn p.keys body b fit.1 fit.2, ?_⟩
        cases h : publish_body a p.k p.rows p.syn p.keys body b with
        | mk flag after =>
          cases flag with
          | true => exact ⟨b, h⟩
          | false =>
            have atomic := publish_atomic a p.k p.rows p.syn p.keys body b fit.1 fit.2
              (congrArg Prod.fst h)
            exact congrArg Prod.snd (h.symm.trans atomic)

/-- Any invariant of successful publication holds throughout the actual
traversal. It need not be assumed for intermediate ASTs or for rejections. -/
theorem module_invariant (P : Ast → Prop)
    (step : ∀ before after body bump, FitsAst before → P before →
      publish_body before p.k p.rows p.syn p.keys body bump = (true, after) → P after)
    {start limit : UInt64} {xs : List RowVisit} {answer : Bool × Ast}
    (run : Executed p limit start xs a c answer)
    (initial : FitsAst a) (base : P a) :
    FitsAst answer.2 ∧ P answer.2 ∧ (answer.1 = false → answer.2 = a ∧ c = false) := by
  induction run with
  | stop => exact ⟨initial, base, fun h => ⟨rfl, h⟩⟩
  | @more i next before changed b cost xs answer scan advance rest ih =>
    obtain ⟨fit, result⟩ := attempt_result p before b initial
    have preserved : P (p.step before b).2 := by
      split at result
      · obtain ⟨bump, ok⟩ := result
        exact step _ _ b bump initial base ok
      · exact result.symm ▸ base
    obtain ⟨finalFit, finalP, unchanged⟩ := ih fit preserved
    refine ⟨finalFit, finalP, ?_⟩
    intro same
    obtain ⟨eq, flags⟩ := unchanged same
    obtain ⟨miss, start⟩ := Bool.or_eq_false_iff.mp flags
    rw [miss] at result
    exact ⟨eq.trans result, start⟩

end Vesper.ArenaCorrespondence

namespace Vesper.ArenaCorrespondence
open HandlerGrades

variable (p : Pass) (a : Ast) (c : Bool)

theorem drive_prefix (xs ys : List RowVisit) (fits : FitsAst a) :
    FitsAst (drive p xs a c).2 ∧
    drive p (xs ++ ys) a c = drive p ys (drive p xs a c).2 (drive p xs a c).1 := by
  induction xs generalizing a c with
  | nil => exact ⟨fits, rfl⟩
  | cons x xs ih =>
    exact ih _ _ (attempt_result p a x.2 fits).1

def LinkedAttempt (body : UInt32) (caller : Caller) (cont : Nat → Program) : Prop :=
    ∃ id r b, tail_at a.exprs.items a.lists.items p.syn body = some id ∧
      interner_request a p.k p.rows p.syn p.keys id = some r ∧ p.propose r = some b ∧
      (let after := (p.step a body).2
       let h := node_at after.exprs.items id
       stage_result after.exprs.items after.lits.items p.rows after.lists.items p.syn after.names.starts
         after.names.text.toUTF8.data («Interner::len» after.names) h.c h.d p.k.unary p.k.integer =
           some (b.address, b.next)) ∧
      callLinked r.cursor r.bytes r.limit r.alignment caller =
        some (some (b.address, b.next, b.work)) ∧
      b.address.toNat % r.alignment.toNat = 0 ∧ b.work.toNat = b.next.toNat - r.cursor.toNat ∧
      extract (arena r.limit.toNat) (dispatch r cont) (finish (arena r.limit.toNat))
        r.cursor.toNat = execute r b cont ∧
      b.work = r.bytes ∧ b.handler = r.handler ∧ b.token = r.token

theorem attempt_linked (body : UInt32) (fits : FitsAst a) (tag : p.keys.handle ≠ 0)
    (caller : Caller) (cont : Nat → Program) (hit : (p.step a body).1 = true) :
    LinkedAttempt p a body caller cont := by
  unfold LinkedAttempt
  rw [attempt_exact] at hit
  split at hit
  · contradiction
  · rename_i id tail
    split at hit
    · contradiction
    · rename_i r request
      split at hit
      · contradiction
      · rename_i b chosen
        have step : p.step a body = publish_body a p.k p.rows p.syn p.keys body b := by
          rw [attempt_exact, tail]
          simp only [request, chosen]
        have write : publish_body a p.k p.rows p.syn p.keys body b = (true, (p.step a body).2) :=
          Prod.ext hit (by rw [step])
        have h := publish_rewrite a p.k p.rows p.syn p.keys body b _ fits.1 tag write caller cont
            (fun _ => 0) (fun _ _ => ()) () ()
        obtain ⟨j, q, tj, sel, reads, reply, align, work, run,
          _, _, _, _, _, _, _, _, _, charge, handler, token⟩ := h
        rw [tail] at tj
        cases tj
        rw [request] at sel
        cases sel
        exact ⟨id, r, b, tail, request, chosen, reads, reply, align, work, run, charge, handler, token⟩

/-- The prefix selects the current AST, including every earlier successful
publication. The suffix starts from the precise state verified here. -/
theorem module_linked (fit : a.m_items.size < 2^64) (fits : FitsAst a)
    (tag : p.keys.handle ≠ 0) :
    ∃ xs need, xs.Pairwise (fun x y : RowVisit => x.1 < y.1) ∧
      (∀ j b, (j, b) ∈ xs ↔ Eligible (p.read a) j b) ∧
      ∀ n answer, «rewrite_module$fuel» (m := Option) n a p.k p.rows p.syn p.keys p.tag p.propose =
        some answer →
        need ≤ n ∧ Executed p a.m_items.size.toUInt64 0 xs a false answer ∧
        ∀ pre post j body, xs = pre ++ (j, body) :: post →
          let before := drive p pre a false
          let event := p.step before.2 body
          answer = drive p post event.2 (event.1 || before.1) ∧
          (event.1 = false → event.2 = before.2) ∧
          (event.1 = true → ∀ caller cont, LinkedAttempt p before.2 body caller cont) := by
  obtain ⟨xs, cost, order, all, _, _, runs⟩ := module_execution p a fit
  refine ⟨xs, cost, order, all, ?_⟩
  intro n answer ok
  obtain ⟨enough, run⟩ := (runs n answer).mp ok
  refine ⟨enough, run, ?_⟩
  intro pre post j body split
  obtain ⟨width, frame⟩ := drive_prefix p a false pre ((j, body) :: post) fits
  have eq := (execution_trace p a false run).2
  rw [split, frame] at eq
  refine ⟨eq, ?_, fun hit caller cont => attempt_linked p _ body width tag caller cont hit⟩
  intro miss
  have result := (attempt_result p _ body width).2
  rw [miss] at result
  exact result

end Vesper.ArenaCorrespondence
