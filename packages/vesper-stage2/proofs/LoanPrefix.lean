namespace Vesper.CutCorrespondence
open ScopedMemory

def iterateLoan (next : LoanCursor → Option LoanCursor) : Nat → LoanCursor → LoanCursor
  | 0, cursor => cursor
  | n+1, cursor =>
    match next cursor with
    | none => cursor
    | some child => iterateLoan next n child

theorem emitted_loan_scan (path stored : Array LoanStep) (orders : Array LoanOrder) (base absent : Slot) (n : UInt64) (cursor : LoanCursor) :
    loan_scan path stored orders base absent n cursor = iterateLoan (loan_step path stored orders base absent) n.toNat cursor := by
  rw [loan_scan]
  by_cases empty : n = 0
  · subst n
    simp [iterateLoan, Id.run, pure, bind]
  have pos : 0 < n.toNat := Nat.pos_of_ne_zero fun e => empty (UInt64.toNat_inj.mp e)
  have sub : (n - 1).toNat = n.toNat - 1 := by
    rw [UInt64.toNat_sub_of_le n 1 (UInt64.le_iff_toNat_le.mpr pos)]
    rfl
  have step (other : LoanCursor) := emitted_loan_scan path stored orders base absent (n - 1) other
  rw [show n.toNat = (n - 1).toNat + 1 by omega, iterateLoan]
  cases h : loan_step path stored orders base absent cursor <;> simp [empty, h, step, Id.run, pure, bind]
termination_by n.toNat
decreasing_by omega

theorem emitted_loan_overlap (path stored : Array LoanStep) (orders : Array LoanOrder) (base absent : Slot) (depth count : Slot) :
    loan_overlap path stored orders base absent depth count = false ↔
      (iterateLoan (loan_step path stored orders base absent) (min depth.toNat count.toNat) ⟨0, descend⟩).decision = separate := by
  simp [loan_overlap, Id.run, pure, descend, separate, emitted_loan_scan]
  split <;> simp [UInt64.lt_iff_toNat_lt] at * <;> grind

def orderRows (path stored : Array LoanStep) (order : Slot → Slot → Bool) (base : Slot) :=
  path.mapIdx fun i x =>
    match stored[(base + i.toUInt64).toNat]? with
    | none => (⟨false, false⟩ : LoanOrder)
    | some y => inputs order x y

def stepFor (path stored : Array LoanStep) (order : Slot → Slot → Bool) (base absent : Slot) :=
  loan_step path stored (orderRows path stored order base) base absent

noncomputable def overlapFor (path stored : Array LoanStep) (order : Slot → Slot → Bool) (base absent : Slot) :=
  loan_overlap path stored (orderRows path stored order base) base absent

theorem missing_order (orders : Array LoanOrder) (i : Slot) (missing : orders[i.toNat]? = none) :
    order_at orders i = ⟨false, false⟩ := by
  simp [order_at, missing, Id.run, pure]

theorem emitted_loan_step (path stored : Array LoanStep) (order : Slot → Slot → Bool)
    (base absent : Slot) (cursor : LoanCursor) :
    stepFor path stored order base absent cursor =
    if cursor.decision ≠ descend ∨ base + cursor.index < base then none else
      match path[cursor.index.toNat]? with
      | none => none
      | some x =>
        match stored[(base + cursor.index).toNat]? with
        | none => none
        | some y => some ⟨cursor.index + 1, projection order x y absent⟩ := by
  cases x : path[cursor.index.toNat]? <;> cases y : stored[(base + cursor.index).toNat]? <;>
    simp [stepFor, loan_step, order_at, orderRows, Array.getElem?_mapIdx, x,
      projection, descend, Id.run, pure] <;> grind

variable {path stored : Array LoanStep} {order : Slot → Slot → Bool} {base absent : Slot}

theorem stored_step (fits : stored.size < 2 ^ 64) (i : Slot) :
    stepFor path stored order base absent ⟨i, descend⟩ =
    match path.toList[i.toNat]?, stored.toList[base.toNat + i.toNat]? with
    | some x, some y => some ⟨i + 1, projection order x y absent⟩
    | _, _ => none := by
  have x := base.toNat_lt
  have y := i.toNat_lt
  rw [emitted_loan_step]
  by_cases overflow : base.toNat + i.toNat ≥ 2 ^ 64
  · have wrapped : base + i < base := by
      rw [UInt64.lt_iff_toNat_lt, UInt64.toNat_add]
      omega
    have miss : stored[base.toNat + i.toNat]? = none := by
      rw [Array.getElem?_eq_none_iff]
      omega
    cases path.toList[i.toNat]? <;> simp [wrapped, miss]
  · have exact : (base + i).toNat = base.toNat + i.toNat := by
      rw [UInt64.toNat_add, Nat.mod_eq_of_lt (by omega)]
    have ok : ¬base + i < base := by rw [UInt64.lt_iff_toNat_lt, exact]; omega
    simp [ok, exact]
    cases path[i.toNat]? <;> cases stored[base.toNat + i.toNat]? <;> rfl

theorem scan_decided {cursor : LoanCursor} (n : Nat) (done : cursor.decision ≠ descend) :
    iterateLoan (stepFor path stored order base absent) n cursor = cursor := by
  cases n <;> simp [iterateLoan, emitted_loan_step, done]

theorem project_codes (order : Slot → Slot → Bool) (absent : Slot) (x y : LoanStep) :
    projection order x y absent = descend ∨ projection order x y absent = separate ∨
      projection order x y absent = overlap := by
  rw [emitted_projection]
  grind

private theorem drop_found {rows : List LoanStep} {i : Nat} {row : LoanStep}
    (found : rows[i]? = some row) : rows.drop i = row :: rows.drop (i+1) := by
  obtain ⟨fits, same⟩ := List.getElem?_eq_some_iff.mp found
  rw [List.drop_eq_getElem_cons fits, same]

theorem prefix_scan (fits : stored.size < 2 ^ 64) (i : Slot) (n : Nat)
    (safe : i.toNat + n < 2 ^ 64) :
    (iterateLoan (stepFor path stored order base absent) n ⟨i, descend⟩).decision = separate ↔
    apart order absent ((path.toList.drop i.toNat).take n)
      ((stored.toList.drop (base.toNat + i.toNat)).take n) := by
  induction n generalizing i with
  | zero => simp [iterateLoan, apart, descend, separate]
  | succ n ih =>
    rw [iterateLoan, stored_step fits]
    cases x : path.toList[i.toNat]? with
    | none =>
      rw [List.drop_eq_nil_of_le (List.getElem?_eq_none_iff.mp x)]
      simp [apart, descend, separate]
    | some left =>
      rw [drop_found x]
      cases y : stored.toList[base.toNat + i.toNat]? with
      | none =>
        rw [List.drop_eq_nil_of_le (List.getElem?_eq_none_iff.mp y)]
        simp [apart, descend, separate]
      | some right =>
        rw [drop_found y]
        simp only [List.take_succ_cons, apart]
        by_cases more : projection order left right absent = descend
        · have inc : (i + 1).toNat = i.toNat + 1 := by
            rw [UInt64.toNat_add, Nat.mod_eq_of_lt]
            · rfl
            · change i.toNat + 1 < 2 ^ 64
              omega
          rw [more, ih (i+1) (by omega), inc, ← Nat.add_assoc]
          simp
        · rw [scan_decided n more]
          have possible := project_codes order absent left right
          simp only [more, ite_false]
          have diff : separate ≠ overlap := by decide
          grind

theorem prefix_limit (xs ys : List LoanStep) (n : Nat)
    (full : xs.length ≤ n ∨ ys.length ≤ n) :
    apart order absent (xs.take n) (ys.take n) ↔ apart order absent xs ys := by
  induction n generalizing xs ys with
  | zero =>
    cases xs <;> cases ys <;> simp_all [apart]
  | succ n ih =>
    cases xs <;> cases ys <;> simp [apart]
    rename_i x xs y ys
    split
    · exact ih xs ys (by simpa using full)
    · rfl

theorem stored_overlap (fits : stored.size < 2 ^ 64) (depth count : Slot)
    (exact : path.size = depth.toNat) :
    overlapFor path stored order base absent depth count = false ↔
      apart order absent path.toList ((stored.toList.drop base.toNat).take count.toNat) := by
  have safe : (0 : UInt64).toNat + min depth.toNat count.toNat < 2 ^ 64 := by
    have := depth.toNat_lt
    simp
    omega
  unfold overlapFor
  rw [emitted_loan_overlap]
  change (iterateLoan (stepFor path stored order base absent) _ _).decision = separate ↔ _
  rw [prefix_scan fits _ _ safe]
  have bound : path.toList.length ≤ min depth.toNat count.toNat ∨
      ((stored.toList.drop base.toNat).take count.toNat).length ≤ min depth.toNat count.toNat := by
    simp [exact]
    omega
  have h := prefix_limit (order := order) (absent := absent) _ _ _ bound
  simpa [List.take_take, Nat.min_assoc, Nat.min_comm, Nat.min_left_comm] using h

theorem missing_row (cursor : LoanCursor)
    (bad : base.toNat + cursor.index.toNat ≥ 2 ^ 64 ∨
      cursor.index.toNat ≥ path.size ∨ base.toNat + cursor.index.toNat ≥ stored.size) :
    stepFor path stored order base absent cursor = none := by
  rw [emitted_loan_step]
  split
  · rfl
  · rename_i good
    have x := base.toNat_lt
    have y := cursor.index.toNat_lt
    have lower := (not_or.mp good).2
    rw [UInt64.lt_iff_toNat_lt, UInt64.toNat_add] at lower
    have fits : base.toNat + cursor.index.toNat < 2 ^ 64 := by omega
    rw [UInt64.toNat_add, Nat.mod_eq_of_lt fits]
    rcases bad with wrapped | short | past
    · omega
    · simp [Array.getElem?_eq_none_iff.mpr short]
    · cases path[cursor.index.toNat]? <;> simp [Array.getElem?_eq_none_iff.mpr past]

theorem empty_prefix (path stored : Array LoanStep) (orders : Array LoanOrder) (base absent : Slot) (depth count : Slot)
    (empty : depth = 0 ∨ count = 0) : loan_overlap path stored orders base absent depth count = true := by
  rw [← Bool.not_eq_false, emitted_loan_overlap]
  rcases empty with rfl | rfl <;> simp [iterateLoan, descend, separate]

theorem packed_overlap {xs ys pre post : List LoanStep}
    (fits : stored.size < 2 ^ 64) {depth count : Slot}
    (left : path.toList = xs.foldl pushProjection [])
    (right : stored.toList = (pre ++ ys.foldl pushProjection []) ++ post)
    (stepCount : depth.toNat = path.size)
    (start : base.toNat = pre.length)
    (length : count.toNat = (ys.foldl pushProjection []).length) :
    overlapFor path stored order base absent depth count = false ↔
      apart order absent (xs.foldl pushProjection []) (ys.foldl pushProjection []) := by
  rw [stored_overlap fits _ _ stepCount.symm, left, right, start, length, List.append_assoc]
  simp

theorem stored_serializable {xs ys pre post : List LoanStep}
    {written : Slot → Bool} {env : Env} {facts : List Edge} {slots width : Nat}
    {layout : Layout} {origin : BitVec width} {depth count : Slot}
    (checkedRun : Walk written env facts) (limits : Bounded slots facts)
    (fits : stored.size < 2 ^ 64)
    (left : path.toList = xs.foldl pushProjection [])
    (right : stored.toList = (pre ++ ys.foldl pushProjection []) ++ post)
    (stepCount : depth.toNat = path.size)
    (start : base.toNat = pre.length)
    (length : count.toNat = (ys.foldl pushProjection []).length)
    (allowed : overlapFor path stored (endpointOrder slots facts) base absent depth count = false)
    {first second : List Op} {s t : State}
    (x : ∀ op ∈ first, Granted origin layout env absent xs op)
    (y : ∀ op ∈ second, Granted origin layout env absent ys op)
    (trace : Schedule first second s t) :
    t = ScopedMemory.run false second (ScopedMemory.run true first s) :=
  projected_serializable checkedRun limits
    ((packed_overlap fits left right stepCount start length).mp allowed) x y trace

end Vesper.CutCorrespondence
