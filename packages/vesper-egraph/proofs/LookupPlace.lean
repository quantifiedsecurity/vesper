namespace Lookup.Vesper.InternerProof
open LookupEquations

abbrev PlaceCheck := Bool → UInt8 → UInt64 → P → UInt64 → Bool

def placeLoop (seed : PlaceCheck) : Nat → PlaceCheck
  | 0 => seed
  | n+1 => openPlace1 (placeLoop seed n)

def placeName (k : UInt8) :=
  k == k_lower || k == k_self_kw || contextual_name k

/-- Significant tokens in backwards scan order. The byte boundary
only applies after trivia has been discarded. -/
def placeRows (p : P) (start : UInt64) : Nat → List UInt8
  | 0 => []
  | n+1 =>
    let i := n.toUInt64
    let k := tk p i
    if trivia_kind k then placeRows p start n
    else if parse_tstart p i < start then []
    else k :: placeRows p start n

def placeScan : Bool → UInt8 → List UInt8 → Bool
  | member, last, [] => !member && placeName last
  | true, _, k :: tail => placeName k && placeScan false k tail
  | false, last, k :: tail => k == k_dot && last != k_self_kw && placeScan true last tail

inductive PlacePath : List UInt8 → Prop where
  | root {k : UInt8} : placeName k = true → PlacePath [k]
  | field {k : UInt8} {tail : List UInt8} :
    placeName k = true → k ≠ k_self_kw → PlacePath tail → PlacePath (k :: k_dot :: tail)

theorem place_language (last : UInt8) : ∀ rows, placeScan true last rows = true ↔ PlacePath rows
  | [] => by
    constructor
    · simp [placeScan]
    · intro h; cases h
  | [k] => by
    simp only [placeScan, Bool.not_false, Bool.true_and, Bool.and_self]
    constructor
    · exact PlacePath.root
    · intro h; cases h; assumption
  | k :: dot :: tail => by
    rw [placeScan, placeScan]
    simp only [Bool.and_eq_true, beq_iff_eq, bne_iff_ne, place_language k tail]
    constructor
    · rintro ⟨ok, ⟨rfl, field⟩, rest⟩
      exact .field ok field rest
    · intro h
      cases h with
      | field ok valid rest => exact ⟨ok, ⟨rfl, valid⟩, rest⟩

def placeResult : PlaceRead := fun p op start =>
  placeScan true k_eof (placeRows p start op.toNat)

def placeStep (next : Bool → UInt8 → Bool) (member : Bool) (last : UInt8)
    (i : UInt64) (p : P) (start : UInt64) :=
  let done := !member && placeName last
  let k := tk p (i-1)
  if i > 0 then
    if trivia_kind k then next member last
    else if parse_tstart p (i-1) < start then done
    else if member then placeName k && next false k
    else k == k_dot && last != k_self_kw && next true last
  else done

theorem place_open (next : PlaceCheck) (member : Bool) (last : UInt8)
    (i : UInt64) (p : P) (start : UInt64) :
    openPlace1 next member last i p start =
      placeStep (fun m k => next m k (i-1) p start) member last i p start := by
  simp only [placeStep, openPlace1, Id.run, pure, decide_eq_true_eq]
  cases member <;> simp only [placeName, Bool.false_eq_true, ite_true, ite_false,
    Bool.not_false, Bool.not_true, Bool.true_and, Bool.false_and]
  all_goals
    repeat' split
    all_goals simp_all

/-- Maximum number of generated blocks before the next iteration, attained
while the member check accepts a name. -/
def placeScanCost := 15

theorem place_fuel (next : PlaceCheck) (member : Bool) (last : UInt8)
    (i : UInt64) (p : P) (start : UInt64) (n : Nat)
    (later : i > 0 → ∀ m ≥ n, ∀ flag k,
      «$block_parse_wrapping_place_at_1$fuel» (m := Option) m flag k (i-1) p start =
        some (next flag k (i-1) p start)) :
    «$block_parse_wrapping_place_at_1$fuel» (m := Option) (n+placeScanCost) member last i p start =
      some (openPlace1 next member last i p start) := by
  unfold placeScanCost
  rw [«$block_parse_wrapping_place_at_1$fuel»]
  by_cases positive : i > 0 <;> simp (disch := omega) only [
      «$block_parse_wrapping_place_at_2$fuel», «$block_parse_wrapping_place_at_3$fuel»,
      «$block_parse_wrapping_place_at_4$fuel», «$block_parse_wrapping_place_at_5$fuel»,
      «$block_parse_wrapping_place_at_6$fuel», «$block_parse_wrapping_place_at_7$fuel»,
      «$block_parse_wrapping_place_at_8$fuel», «$block_parse_wrapping_place_at_10$fuel»,
      «$block_parse_wrapping_place_at_11$fuel», «$block_parse_wrapping_place_at_12$fuel»,
      «$block_parse_wrapping_place_at_14$fuel», «$block_parse_wrapping_place_at_15$fuel»,
      «$block_parse_wrapping_place_at_16$fuel», «$block_parse_wrapping_place_at_17$fuel»,
      «$block_parse_wrapping_place_at_18$fuel», «$block_parse_wrapping_place_at_19$fuel»,
      «$block_parse_wrapping_place_at_20$fuel», «$block_parse_wrapping_place_at_21$fuel»,
      «$block_parse_wrapping_place_at_22$fuel», «$block_parse_wrapping_place_at_23$fuel»,
      «$block_parse_wrapping_place_at_24$fuel», «$block_parse_wrapping_place_at_25$fuel»,
      «$block_parse_wrapping_place_at_27$fuel», «$block_parse_wrapping_place_at_28$fuel»,
      «$block_parse_wrapping_place_at_29$fuel», «$block_parse_wrapping_place_at_30$fuel»,
      «$block_parse_wrapping_place_at_31$fuel», «$block_parse_wrapping_place_at_32$fuel»,
      «$block_parse_wrapping_place_at_35$fuel», «$block_parse_wrapping_place_at_36$fuel»,
      «$block_parse_wrapping_place_at_37$fuel», «$block_parse_wrapping_place_at_39$fuel»,
      «$block_parse_wrapping_place_at_40$fuel», «$block_parse_wrapping_place_at_41$fuel»,
      «$block_parse_wrapping_place_at_42$fuel», «$block_parse_wrapping_place_at_43$fuel»,
      «$block_parse_wrapping_place_at_44$fuel»,
      later, positive, decide_eq_true_eq, ite_true, ite_false, pure, openPlace1, Id.run, apply_ite Option.some]

def placeAnswer : PlaceCheck := fun m k i p start =>
  placeScan m k (placeRows p start i.toNat)

theorem place_predecessor (p : P) (start i : UInt64) (positive : i > 0) :
    i.toNat = (i-1).toNat + 1 ∧
      placeRows p start i.toNat =
        let k := tk p (i-1)
        if trivia_kind k then placeRows p start (i-1).toNat
        else if parse_tstart p (i-1) < start then []
        else k :: placeRows p start (i-1).toNat := by
  have h := UInt64.lt_iff_toNat_lt.mp positive
  have index : i.toNat = (i-1).toNat + 1 := by
    rw [UInt64.toNat_sub_of_le i 1 (UInt64.le_iff_toNat_le.mpr (by change 1 ≤ _; omega)),
      UInt64.toNat_one]
    omega
  refine ⟨index, ?_⟩
  have same : (i-1).toNat.toUInt64 = i-1 := by simp
  rw [index, placeRows, same]

theorem place_rows (next : PlaceCheck) (member : Bool) (last : UInt8)
    (i : UInt64) (p : P) (start : UInt64)
    (later : i > 0 → ∀ m k, next m k (i-1) p start = placeAnswer m k (i-1) p start) :
    openPlace1 next member last i p start = placeAnswer member last i p start := by
  rw [place_open, placeStep]
  by_cases positive : i > 0
  · rw [ite_eq_left positive]
    unfold placeAnswer
    rw [(place_predecessor p start i positive).2]
    simp only [later positive, placeAnswer]
    split
    · rfl
    split
    · rw [placeScan]
    · cases member <;> rfl
  · have zero : i.toNat = 0 := by
      rw [gt_iff_lt, UInt64.lt_iff_toNat_lt, UInt64.toNat_zero] at positive
      omega
    rw [ite_eq_right positive, placeAnswer, zero, placeRows, placeScan]

theorem place_runs (seed : PlaceCheck) (p : P) (start : UInt64) (length : Nat) :
    ∀ (i : UInt64), i.toNat = length → ∀ n ≥ placeScanCost * (length + 1), ∀ m k,
      placeLoop seed n m k i p start = placeAnswer m k i p start ∧
      «$block_parse_wrapping_place_at_1$fuel» (m := Option) n m k i p start =
        some (placeAnswer m k i p start) := by
  induction length using Nat.strongRecOn with
  | ind length ih =>
    intro i size n bound m k
    have prior := fun h => ih (i-1).toNat (by have := (place_predecessor p start i h).1; omega) (i-1) rfl
    constructor
    · obtain ⟨j, rfl⟩ : ∃ j, n = j+1 := ⟨n-1, by unfold placeScanCost at *; omega⟩
      rw [placeLoop]
      apply place_rows
      intro positive flag last
      have := (place_predecessor p start i positive).1
      exact (prior positive j (by unfold placeScanCost at *; omega) flag last).1
    · obtain ⟨j, rfl⟩ : ∃ j, n = j+placeScanCost := ⟨n-placeScanCost, by unfold placeScanCost at *; omega⟩
      rw [place_fuel placeAnswer m k i p start j, place_rows _ _ _ _ _ _ (fun _ _ _ => rfl)]
      intro positive fuel ge flag last
      have := (place_predecessor p start i positive).1
      exact (prior positive fuel (by unfold placeScanCost at *; omega) flag last).2

def placeEntryCost := 2

def GeneratedPlace (read : PlaceRead) :=
  ∀ (seed : PlaceCheck) (p : P) (op start : UInt64),
    Settles (fun n => some (openPlace (placeLoop seed n) p op start)) (read p op start) ∧
    Settles (fun n => «parse_wrapping_place_at$fuel» n p op start) (read p op start)

theorem place_exact : GeneratedPlace placeResult := by
  intro seed p op start
  let bound := placeScanCost * (op.toNat + 1)
  have runs := place_runs seed p start op.toNat op rfl
  refine ⟨⟨bound, fun n h => congrArg some (runs n h true k_eof).1⟩, ⟨bound + placeEntryCost, ?_⟩⟩
  intro n h
  obtain ⟨m, rfl⟩ : ∃ m, n = m + placeEntryCost := ⟨n - placeEntryCost, by omega⟩
  exact (runs m (by omega) true k_eof).2

theorem place_recognized (seed : PlaceCheck) (p : P) (op start : UInt64) {read : PlaceRead}
    (actual : GeneratedPlace read) :
    read p op start = true ↔ PlacePath (placeRows p start op.toNat) := by
  rw [settles_unique _ (actual seed p op start).2 (place_exact seed p op start).2]
  exact place_language k_eof _

theorem place_table (p q : P) (same : p.t = q.t) (start : UInt64) (n : Nat) :
    placeRows p start n = placeRows q start n := by
  induction n with
  | zero => rfl
  | succ n ih =>
    simp only [placeRows, tk_exact, parse_tstart, «$block_parse_tstart_0», same, ih]

theorem place_decision (p : P) (r : InfixInputs) (lhs : Ex) (k : UInt8)
    (actual : GeneratedPlace r.place) :
    let rows := placeRows p (widened lhs.start) (idx p 0).toNat
    let checked := checkedPlace p r lhs 0 k
    (checked.1 = true ↔ wrapping_update_kind k = true ∧ PlacePath rows) ∧
    (wrapping_update_kind k = true → ¬PlacePath rows →
      checked = (false, (r.error p wrappingMessage).2)) := by
  have iff := place_recognized placeAnswer p (idx p 0) (widened lhs.start) actual
  simp only [checkedPlace, wrappingTest, beq_self_eq_true, Bool.true_and, ← iff]
  cases wrapping_update_kind k <;> cases r.place p (idx p 0) (widened lhs.start) <;> simp

/-- The two readers agree even when the event buffers and unrelated
parser state differ. Only token columns, indexing, and the left boundary
are shared. -/
theorem lower_place (p : P) (l : L) (r : InfixInputs) (lhs : Ex) (left : UInt32) (min : UInt8)
    (actual : GeneratedPlace r.place)
    (cursor : l.pos = p.pos) (table : l.p.t = p.t) (rank : l.p.rank = p.rank)
    (sig : l.p.sig = p.sig) (count : l.p.ntok = p.ntok)
    (span : espan_start l left = widened lhs.start) :
    (checkedPlace p r lhs 0 (kind p)).1 =
      ((binary_step (ast_kind l) 0 min).wrapping &&
        invoke_wrapping_place_at r.place l.p (ast_idx l 0) (espan_start l left)) := by
  have index : ast_idx l 0 = idx p 0 := by
    change token_index l.p l.pos 0 = token_index p p.pos 0
    simp only [token_index, «$block_token_index_0», «$block_token_index_1», «$block_token_index_2»,
      cursor, rank, sig, count]
  have token : ast_kind l = kind p := by
    change ast_tk l (ast_idx l 0) = tk p (idx p 0)
    rw [index, ast_token, tk_exact, table]
  have flag := (binary_core (kind p) min).2.2.2.2.2.1
  rw [token, flag, index, span, Bool.eq_iff_iff, (place_decision p r lhs _ actual).1]
  change _ ↔ (wrappingTest 0 (kind p) && r.place l.p (idx p 0) (widened lhs.start)) = true
  rw [Bool.and_eq_true, place_recognized placeAnswer _ _ _ actual, place_table l.p p table]
  simp only [wrappingTest, beq_self_eq_true, Bool.true_and]

theorem binary_places (labels : LabelPass) (skip : Skipping) (base : Shifter)
    (p : P) (floor : UInt8) (pipe : Bool) (r : InfixInputs) (post : InnerPostfix)
    (expr : ∀ p, CoreRoom p → CoreRoom (r.expr p).2)
    (binary : ∀ p min pipe, CoreRoom p → CoreRoom (r.recursive p min pipe).2)
    (suffixes : PostfixRoom post) (room : CoreRoom p) :
    GeneratedPlace placeResult ∧ LimitRenderer limitHandler ∧
      ∃ handler, ErrorHandler limitHandler handler ∧
        let actual := { r with place := placeResult, error := handler, report := limitHandler }
        ∃ out, CoreBinaryResult labels skip base p floor pipe actual post out ∧ CoreRoom out.2 ∧
          CoreBinaryRuns labels skip base p floor pipe actual post out := by
  exact ⟨place_exact, binary_diagnostics labels skip base p floor pipe
    { r with place := placeResult } post expr binary suffixes room⟩

end Lookup.Vesper.InternerProof
