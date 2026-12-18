namespace Vesper.ArenaCorrespondence
open TableEquations

noncomputable def boundPass (p : Pass) (n : Nat) : Pass :=
  { p with propose := fun r => («production_proposal$fuel» (m := Option) n .Search r).join }

variable (p : Pass) (a : Ast)

noncomputable def boundAttempt (body : UInt32) (n : Nat) : Option (Bool × Ast) :=
  «bound_attempt_body$fuel» n a p.k p.rows p.syn p.keys body .Search

theorem bound_attempt (body : UInt32) (n : Nat) (result : Bool × Ast) :
    boundAttempt p a body n = some result →
      (boundPass p (n-6)).step a body = result := by
  rw [attempt_exact]
  simp only [boundPass, boundAttempt]
  cases tail : tail_at a.exprs.items a.lists.items p.syn body with
  | none =>
    match n with
    | 0 | 1 | 2 | _ + 3 =>
      simp [«bound_attempt_body$fuel», «$block_bound_attempt_body_0$fuel»,
        «$block_bound_attempt_body_2$fuel», tail]
  | some id =>
    cases request : interner_request a p.k p.rows p.syn p.keys id with
    | none =>
      match n with
      | 0 | 1 | 2 | 3 | 4 | _ + 5 =>
        simp [«bound_attempt_body$fuel», «$block_bound_attempt_body_0$fuel»,
          «$block_bound_attempt_body_3$fuel», «$block_bound_attempt_body_1$fuel»,
          «$block_bound_attempt_body_6$fuel», tail, request]
    | some r =>
      match n with
      | 0 | 1 | 2 | 3 | 4 | 5 =>
        simp [«bound_attempt_body$fuel», «$block_bound_attempt_body_0$fuel»,
          «$block_bound_attempt_body_3$fuel», «$block_bound_attempt_body_1$fuel»,
          «$block_bound_attempt_body_7$fuel», «$block_bound_attempt_body_5$fuel», tail, request]
      | n + 6 =>
        simp only [«bound_attempt_body$fuel», «$block_bound_attempt_body_0$fuel»,
          «$block_bound_attempt_body_3$fuel», «$block_bound_attempt_body_1$fuel»,
          «$block_bound_attempt_body_7$fuel», «$block_bound_attempt_body_5$fuel», tail, request,
          Nat.add_sub_cancel]
        cases «production_proposal$fuel» (m := Option) n .Search r with
        | none => simp
        | some choice =>
          match choice, n with
          | none, 0 | some _, 0 | none, 1 | some _, 1 | none, _ + 2 | some _, _ + 2 =>
            simp [«$block_bound_attempt_body_10$fuel», «$block_bound_attempt_body_11$fuel»,
              «$block_bound_attempt_body_9$fuel», Option.join]

theorem bound_choice (n : Nat) (r : ArenaRequest) (b : ArenaBump)
    (found : (boundPass p n).propose r = some b) :
    ∃ depth plan, n = depth + 9 ∧
      «production_proposal$fuel» (m := Option) n .Search r = some (some b) ∧
      graphSearch (depth+2) r (arena_candidate r) = some (some plan) ∧ readPlan r plan = some b := by
  have produced : «production_proposal$fuel» (m := Option) n .Search r = some (some b) := by
    simp only [boundPass] at found
    cases h : «production_proposal$fuel» (m := Option) n .Search r <;> simp_all [Option.join]
  match n with
  | 0 => contradiction
  | n+1 =>
    rw [solver_dispatch] at produced
    match n with
    | 0 | 1 | 2 | 3 =>
      simp only [«production_fuse$fuel», «$block_production_fuse_0$fuel»] at produced
      cases h : checked_candidate r <;>
        simp [h, «$block_production_fuse_3$fuel», «$block_production_fuse_2$fuel», «$block_production_fuse_1$fuel»] at produced
    | n+4 =>
      rw [solver_binding] at produced
      cases h : checked_candidate r with
      | none => simp [h] at produced
      | some candidate =>
        simp only [h] at produced
        match n with
        | 0 | 1 | 2 | 3 =>
          change Option.none = some (some b) at produced
          contradiction
        | depth + 4 =>
          have chosen := (bound_proposal (depth+4) r b).mpr (show
              «production_proposal$fuel» (m := Option) (depth+9) .Search r = some (some b) by
                rw [solver_dispatch (depth+8), solver_binding (depth+4), h]
                exact produced)
          obtain ⟨_, _, plan, search, decoded⟩ :=
            (proposal_accepted r (emittedSearch (depth+4)) b).mp chosen
          exact ⟨depth, plan, rfl, (bound_proposal (depth+4) r b).mp chosen,
            (emitted_result depth _ _ _).mp search, decoded⟩

noncomputable def boundLoop (i z : UInt64) (c : Bool) (n : Nat) : Option (Bool × Ast) :=
  «$block_bound_rewrite_module_1$fuel» n c z i a p.tag p.k .Search p.syn p.keys p.rows

theorem bound_next (i z : UInt64) (c : Bool) (n : Nat) :
    boundLoop p a i z c (n+1) =
      (bodyFuel n (.entry (p.read a) i z)).bind fun result =>
        match result.2 with
        | none => «$block_bound_rewrite_module_5$fuel» n c a
        | some b => «$block_bound_rewrite_module_4$fuel» n c result.1 b z a
            p.tag p.k .Search p.syn p.keys p.rows := by
  unfold boundLoop
  rw [«$block_bound_rewrite_module_1$fuel»]
  refine congrArg (Option.bind (bodyFuel n (.entry (p.read a) i z))) ?_
  funext result
  obtain ⟨_, _ | _⟩ := result <;> rfl

theorem bound_visit (j z : UInt64) (body : UInt32) (c : Bool) (n : Nat) :
    «$block_bound_rewrite_module_4$fuel» (m := Option) n c j body z a
        p.tag p.k .Search p.syn p.keys p.rows =
      if 4 ≤ n then
        (boundAttempt p a body (n-2)).bind fun out =>
          boundLoop p out.2 j z (out.1 || c) (n-4)
      else none := by
  match n with
  | 0 | 1 | 2 | 3 =>
    simp [«$block_bound_rewrite_module_4$fuel», «$block_bound_rewrite_module_3$fuel»,
      «bound_attempt_body$fuel», «$block_bound_attempt_body_0$fuel»] <;> rfl
  | n + 4 =>
    simp only [«$block_bound_rewrite_module_4$fuel», «$block_bound_rewrite_module_3$fuel»,
      Nat.le_add_left, ↓reduceIte, boundAttempt]
    refine congrArg (Option.bind («bound_attempt_body$fuel» (m := Option) (n+2)
      a p.k p.rows p.syn p.keys body .Search)) ?_
    funext result
    obtain ⟨_ | _, _⟩ := result <;>
      simp only [«$block_bound_rewrite_module_7$fuel», «$block_bound_rewrite_module_8$fuel»,
        «$block_bound_rewrite_module_9$fuel», Bool.false_eq_true, ↓reduceIte] <;> rfl

/-- The scan uses five calls per loop edge, and the attempt receives the
fuel left after the scan, dispatch and body blocks. Each call to search
therefore receives its own depth. -/
inductive BoundRun (p : Pass) : Nat → List RowVisit → Ast → Bool → Bool × Ast → Prop where
  | done {n a c} : BoundRun p n [] a c (c, a)
  | visit {n j b a c xs result}
      (attempt : boundAttempt p a b (n-3) = some ((boundPass p (n-9)).step a b))
      (rest : BoundRun p (n-5) xs ((boundPass p (n-9)).step a b).2
        (((boundPass p (n-9)).step a b).1 || c) result) :
      BoundRun p n ((j,b) :: xs) a c result

theorem bound_trace {r : ModuleRows} {start limit : UInt64} {xs : List RowVisit}
    (trace : BodyTrace r limit start xs) :
    ∀ a c, p.read a = r → ∀ n result,
      boundLoop p a start limit c n = some result → BoundRun p n xs a c result := by
  induction trace with
  | done scan =>
    intro a c stable n result run
    cases n with
    | zero => contradiction
    | succ n =>
      rw [bound_next, stable, scan_result scan] at run
      split at run
      · simp only [Option.bind_some] at run
        match n with
        | 0 | 1 => contradiction
        | n+2 =>
          change some (c,a) = some result at run
          rw [← Option.some.inj run]
          exact .done
      · contradiction
  | @hit i next cost b xs scan tail ih =>
    intro a c stable n result run
    cases n with
    | zero => contradiction
    | succ n =>
      rw [bound_next, stable, scan_result scan] at run
      split at run
      · simp only [Option.bind_some, bound_visit] at run
        split at run
        · cases h : boundAttempt p a b (n-2) with
          | none => simp [h] at run
          | some pair =>
            have eq := bound_attempt p a b (n-2) pair h
            rw [← eq] at h
            rw [h, Option.bind_some] at run
            refine .visit h (ih _ _ ?_ _ _ run)
            exact (attempt_frame (boundPass p (n-2-6)) a b).trans stable
        · contradiction
      · contradiction

noncomputable def driveAt (p : Pass) : Nat → List RowVisit → Ast → Bool → Bool × Ast
  | _, [], a, c => (c, a)
  | n, (_, b) :: xs, a, c =>
    let out := (boundPass p (n-9)).step a b
    driveAt p (n-5) xs out.2 (out.1 || c)

theorem bound_drive {n xs c result} (run : BoundRun p n xs a c result) :
    driveAt p n xs a c = result := by
  induction run with
  | done => rfl
  | visit _ _ ih => exact ih

theorem bound_frame (n : Nat) (xs : List RowVisit) (c : Bool) (fit : FitsAst a) :
    FitsAst (driveAt p n xs a c).2 ∧ (driveAt p n xs a c).2.names = a.names := by
  induction xs generalizing n a c with
  | nil => exact ⟨fit, rfl⟩
  | cons visit rest ih =>
    have frame := drive_names a (boundPass p (n-9)) [visit] c fit
    obtain ⟨fits, names⟩ := ih _ (n-5) (((boundPass p (n-9)).step a visit.2).1 || c)
      (attempt_result (boundPass p (n-9)) a visit.2 fit).1
    exact ⟨fits, names.trans frame⟩

theorem bound_at {n xs c result} (run : BoundRun p n xs a c result) :
    ∀ pre post j body, xs = pre ++ (j,body) :: post →
      let before := driveAt p n pre a c
      let left := n - 5 * pre.length
      boundAttempt p before.2 body (left-3) = some ((boundPass p (left-9)).step before.2 body) := by
  induction run with
  | done =>
    intro pre post j body split
    simp at split
  | @visit n k b a c xs result attempt rest ih =>
    intro pre post j body split
    cases pre with
    | nil =>
      simp at split
      rw [← split.1.2]
      exact attempt
    | cons hd tl =>
      simp only [List.cons_append, List.cons.injEq] at split
      rw [← split.1]
      simp only [List.length_cons, Nat.mul_succ, driveAt]
      rw [Nat.add_comm (_ * _) 5, ← Nat.sub_sub]
      exact ih tl post j body split.2

variable (codes : Array UInt64) (lookup : OperatorLookup)

theorem bound_entry (n : Nat) :
    «bound_specialize_tail_arenas$fuel» (m := Option) (n+2) a codes lookup =
      (do
        let t ← «checked_type_rows$fuel» (m := Option) n codes
        if t.1 && «Arena::len» a.effect_decls != 0 then
          let out ← «bound_specialize_operators$fuel» (m := Option) n a t.2 (lookup a.names) .Search
          pure ((out.1, t.2), out.2)
        else pure ((false, t.2), a)) := by
  simp only [«bound_specialize_tail_arenas$fuel», «bound_specialize_checked$fuel»]
  cases «checked_type_rows$fuel» (m := Option) n codes with
  | none => rfl
  | some t =>
    rcases t with ⟨ok, rows⟩
    simp only [Option.bind_eq_bind, Option.bind]
    by_cases guard : (ok && «Arena::len» a.effect_decls != 0) = true
    · simp only [guard, ↓reduceIte]
      cases «bound_specialize_operators$fuel» (m := Option) n a rows (lookup a.names) .Search <;> rfl
    · simp only [guard]
      rfl

theorem bound_changed (size : codes.size < 2^64) (n : Nat) (rows : Array TypeRow) (after : Ast)
    (run : «bound_specialize_tail_arenas$fuel» (m := Option) (n+2) a codes lookup =
        some ((true, rows), after)) :
    (codes.size + 4 ≤ n ∧ Prefix codes rows ∧ codes.size = rows.size * 3) ∧
    «Arena::len» a.effect_decls ≠ 0 ∧
    «bound_specialize_operators$fuel» (m := Option) n a rows (lookup a.names) .Search =
      some (true, after) := by
  rw [bound_entry] at run
  rw [← checked_rows_iff codes size]
  simp only [Option.bind_eq_bind, Option.bind_eq_some_iff] at run
  obtain ⟨⟨valid, table⟩, read, hit⟩ := run
  split at hit
  · rename_i guard
    simp at guard
    rw [Option.bind_eq_some_iff] at hit
    obtain ⟨⟨changed, result⟩, applied, eq⟩ := hit
    simp at eq
    obtain ⟨⟨rfl, rfl⟩, rfl⟩ := eq
    exact ⟨guard.1 ▸ read, guard.2, applied⟩
  · simp at hit

noncomputable def selectedPass (rows : Array TypeRow) (le add : UInt32) (n : Nat) : Pass :=
  operatorPass rows (fun r => («production_proposal$fuel» (m := Option) (n-9) .Search r).join) le add

theorem bound_select (n : Nat) (rows : Array TypeRow) (le add : UInt32) :
    let p := selectedPass rows le add n
    «bound_specialize_operators$fuel» (m := Option) (n+6) a rows (some (le, add)) .Search =
      boundLoop p a 0 a.m_items.size.toUInt64 false n ∧
    «bound_specialize_operators$fuel» (m := Option) (n+6) a rows none .Search = some (false, a) := by
  intro p
  constructor
  · change ((boundLoop p a 0 a.m_items.size.toUInt64 false n).bind fun out =>
      some (out.1, out.2)) = _
    cases boundLoop p a 0 a.m_items.size.toUInt64 false n <;> rfl
  · rfl

open _root_.Lookup.Vesper.InternerProof

/-- No search argument is supplied to this traversal. Its emitted
first-order call computes the proposal at each visit, with the actual
fuel available there, including visits after previous writes. -/
theorem bound_history {capacity : UInt64} {initial : Lookup.Vesper.Interner}
    {history : List String} (start : Initializes capacity initial)
    (added : Added initial history (lookupTable a.names)) (base : Base)
    (size : codes.size < 2^64) (fit : a.m_items.size < 2^64) (width : FitsAst a) :
    ∃ limit, ∀ d ≥ limit, ∀ n rows after,
      «bound_specialize_tail_arenas$fuel» (m := Option) (n+8) a codes (lookupFrom base d) =
        some ((true, rows), after) →
      Prefix codes rows ∧ codes.size = rows.size * 3 ∧
      "<=" ∈ history ∧ "+%" ∈ history ∧
      let le := (history.eraseDups.idxOf "<=").toUInt32
      let add := (history.eraseDups.idxOf "+%").toUInt32
      let p := selectedPass rows le add n
      ∃ xs, xs.Pairwise (fun x y : RowVisit => x.1 < y.1) ∧
        (∀ j b, (j, b) ∈ xs ↔ Eligible (p.read a) j b) ∧
        BoundRun p n xs a false (true, after) ∧
        driveAt p n xs a false = (true, after) ∧ after.names = a.names ∧
        ∀ pre post j body, xs = pre ++ (j, body) :: post →
          let before := (driveAt p n pre a false).2
          let left := n - 5 * pre.length
          let visit := boundPass p (left-9)
          before.names = a.names ∧
          _root_.Lookup.Vesper.«arena_operator_ids$fuel» d (lookupTable before.names) =
            some (some (le, add)) ∧
          boundAttempt p before body (left-3) = some (visit.step before body) ∧
          ((visit.step before body).1 = true → ∀ caller cont,
            LinkedAttempt visit before body caller cont ∧
            ∃ id r b depth plan, tail_at before.exprs.items before.lists.items p.syn body = some id ∧
              interner_request before p.k rows p.syn p.keys id = some r ∧
              left-9 = depth+9 ∧
              «production_proposal$fuel» (m := Option) (left-9) .Search r = some (some b) ∧
              graphSearch (depth+2) r (arena_candidate r) = some (some plan) ∧
              readPlan r plan = some b) := by
  obtain ⟨limit, ids⟩ := history_lookup a start added base
  refine ⟨limit, ?_⟩
  intro d ge n rows after changed
  obtain ⟨⟨_, pref, len⟩, _, selected⟩ :=
    bound_changed a codes (lookupFrom base d) size (n+6) rows after changed
  obtain ⟨fuel, pair⟩ := ids d ge
  rw [pair] at selected
  unfold historyIds at selected fuel
  split at selected
  · rename_i both
    refine ⟨pref, len, both.1, both.2, ?_⟩
    intro le add p
    rw [(bound_select a n rows le add).1] at selected
    obtain ⟨xs, scan, order, all⟩ := ast_body_trace a p.tag p.syn.absent fit
    have trace := bound_trace p scan a false rfl n _ selected
    have output := bound_drive p a trace
    refine ⟨xs, order, all, trace, output, ?_, ?_⟩
    · have frame := (bound_frame p a n xs false width).2
      rw [output] at frame
      exact frame
    intro pre post j body split before left visit
    obtain ⟨fits, same⟩ := bound_frame p a n pre false width
    refine ⟨same, ?_, bound_at p a trace pre post j body split, ?_⟩
    · rw [ite_eq_left both] at fuel
      rw [show before.names = a.names from same]
      exact fuel
    intro hit caller cont
    have linked := attempt_linked visit before body fits (by change (16 : UInt8) ≠ 0; decide) caller cont hit
    refine ⟨linked, ?_⟩
    obtain ⟨id, r, b, tail, request, chosen, _⟩ := linked
    obtain ⟨depth, plan, budget, proposal, result, decoded⟩ := bound_choice p (left-9) r b chosen
    exact ⟨id, r, b, depth, plan, tail, request, budget, proposal, result, decoded⟩
  · rw [(bound_select a n rows 0 0).2] at selected
    simp at selected

end Vesper.ArenaCorrespondence
