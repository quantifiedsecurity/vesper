namespace Lookup.Vesper.InternerProof
open LookupEquations

inductive ScopeTrail where
  | rows
  | vals

def trail : ScopeTrail → P → Array UInt32
  | .rows, p => p.rows_trail
  | .vals, p => p.vals_trail

def popTrail (s : ScopeTrail) (p : P) :=
  let a := trail s p
  let last := a.size.toUInt64 - 1
  let symbol := u32_at a last
  let rest := a.extract 0 last.toNat
  match s with
  | .rows => { p with rows := (bump_count p.rows symbol false).2, rows_trail := rest }
  | .vals => { p with vals := (bump_count p.vals symbol false).2, vals_trail := rest }

abbrev RestoreFn := UInt64 → P → Unit × P

def restoreLoop (s : ScopeTrail) (base : RestoreFn) : Nat → RestoreFn
  | 0 => base
  | n+1 => match s with
    | .rows => opens1 (restoreLoop .rows base n)
    | .vals => openv1 (restoreLoop .vals base n)

noncomputable def restoreFuel : ScopeTrail → Nat → UInt64 → P → Option (Unit × P)
  | .rows => «$block_rows_restore_1$fuel»
  | .vals => «$block_vals_restore_1$fuel»

/-- One guard and the return, or a guard, branch and update. -/
def restoreStop := 2
def restoreStep := 3

theorem restore_done (s : ScopeTrail) (base : RestoreFn) (mark : UInt64) (p : P)
    (stop : (trail s p).size.toUInt64 ≤ mark) (n : Nat) :
    restoreLoop s base (n+1) mark p = ((),p) ∧
    restoreFuel s (n+restoreStop) mark p = some ((),p) := by
  cases s <;> simp only [trail] at stop
  · simp only [restoreLoop, opens1, restoreFuel, restoreStop, «$block_rows_restore_1$fuel»,
      «$block_rows_restore_3$fuel», stop, decide_true]
    exact ⟨rfl,rfl⟩
  · simp only [restoreLoop, openv1, restoreFuel, restoreStop, «$block_vals_restore_1$fuel»,
      «$block_vals_restore_3$fuel», stop, decide_true]
    exact ⟨rfl,rfl⟩

theorem restore_one (s : ScopeTrail) (base : RestoreFn) (mark : UInt64) (p : P)
    (more : ¬ (trail s p).size.toUInt64 ≤ mark) (n : Nat) :
    restoreLoop s base (n+1) mark p = restoreLoop s base n mark (popTrail s p) ∧
    restoreFuel s (n+restoreStep) mark p = restoreFuel s n mark (popTrail s p) := by
  cases s <;> simp only [trail] at more
  · simp only [restoreLoop, opens1, restoreFuel, restoreStep, «$block_rows_restore_1$fuel»,
      «$block_rows_restore_4$fuel», «$block_rows_restore_5$fuel», more, decide_false]
    exact ⟨rfl,rfl⟩
  · simp only [restoreLoop, openv1, restoreFuel, restoreStep, «$block_vals_restore_1$fuel»,
      «$block_vals_restore_4$fuel», «$block_vals_restore_5$fuel», more, decide_false]
    exact ⟨rfl,rfl⟩

def restored (s : ScopeTrail) (p : P) (mark : UInt64) (counts : Array UInt32) :=
  let kept := (trail s p).extract 0 mark.toNat
  match s with
  | .rows => { p with rows := counts, rows_trail := kept }
  | .vals => { p with vals := counts, vals_trail := kept }

def scopeCounts : ScopeTrail → P → Array UInt32
  | .rows, p => p.rows
  | .vals, p => p.vals

theorem restore_prefix (s : ScopeTrail) (p : P) (mark : UInt64)
    (done : (trail s p).size ≤ mark.toNat) :
    restored s p mark (scopeCounts s p) = p := by
  have all : (trail s p).extract 0 mark.toNat = trail s p := Array.extract_eq_self_of_le done
  unfold restored
  rw [all]
  cases s <;> rfl

theorem restore_suffix (s : ScopeTrail) (p : P) (mark : UInt64) (counts : Array UInt32)
    (width : (trail s p).size < 2^64) (more : mark.toNat < (trail s p).size) :
    (trail s (popTrail s p)).size + 1 = (trail s p).size ∧
    restored s (popTrail s p) mark counts = restored s p mark counts := by
  have last : ((trail s p).size.toUInt64 - 1).toNat = (trail s p).size - 1 := by
    have cast : (trail s p).size.toUInt64.toNat = (trail s p).size := by
      rw [Nat.toUInt64, UInt64.toNat_ofNat', Nat.mod_eq_of_lt width]
    rw [UInt64.toNat_sub_of_le _ 1 (UInt64.le_iff_toNat_le.mpr (by rw [cast, UInt64.toNat_one]; omega)),
      UInt64.toNat_one, cast]
  have cut : trail s (popTrail s p) = (trail s p).extract 0 ((trail s p).size - 1) := by
    rw [←last]
    cases s <;> rfl
  constructor
  · rw [cut, Array.size_extract]
    omega
  · unfold restored
    rw [cut, Array.extract_extract, Nat.zero_add, Nat.zero_add, Nat.min_eq_left (by omega)]
    cases s <;> rfl

theorem restore_all (s : ScopeTrail) (base : RestoreFn) (p : P) (mark : UInt64)
    (width : (trail s p).size < 2^64) :
    ∃ counts, let q := restored s p mark counts
              Settles (fun n => some (restoreLoop s base n mark p)) ((),q) ∧
              Settles (fun n => restoreFuel s n mark p) ((),q) := by
  induction gap : (trail s p).size - mark.toNat generalizing p with
  | zero =>
    have stop : (trail s p).size.toUInt64 ≤ mark := by
      rw [UInt64.le_iff_toNat_le, Nat.toUInt64, UInt64.toNat_ofNat', Nat.mod_eq_of_lt width]
      omega
    refine ⟨scopeCounts s p,?_⟩
    dsimp only
    rw [restore_prefix s p mark (by omega)]
    refine ⟨⟨1,fun n ge => ?_⟩,⟨restoreStop,fun n ge => ?_⟩⟩
    · obtain ⟨k,rfl⟩ : ∃ k, n = k+1 := ⟨n-1,by omega⟩
      exact congrArg some (restore_done s base mark p stop k).1
    · obtain ⟨k,rfl⟩ : ∃ k, n = k+restoreStop := ⟨n-restoreStop,by omega⟩
      exact (restore_done s base mark p stop k).2
  | succ m ih =>
    have more : ¬(trail s p).size.toUInt64 ≤ mark := by
      rw [UInt64.le_iff_toNat_le, Nat.toUInt64, UInt64.toNat_ofNat', Nat.mod_eq_of_lt width]
      omega
    have pop := restore_suffix s p mark (scopeCounts s p) width (by omega) |>.1
    obtain ⟨counts,⟨a,actual⟩,⟨b,fuel⟩⟩ := ih (popTrail s p) (by omega) (by omega)
    refine ⟨counts,?_⟩
    dsimp only
    rw [← (restore_suffix s p mark counts width (by omega)).2]
    refine ⟨⟨a+1,fun n ge => ?_⟩,⟨b+restoreStep,fun n ge => ?_⟩⟩
    · obtain ⟨k,rfl⟩ : ∃ k, n = k+1 := ⟨n-1,by omega⟩
      dsimp only
      rw [(restore_one s base mark p more k).1]
      exact actual _ (by omega)
    · obtain ⟨k,rfl⟩ : ∃ k, n = k+restoreStep := ⟨n-restoreStep,by omega⟩
      dsimp only
      rw [(restore_one s base mark p more k).2]
      exact fuel _ (by omega)

abbrev Names := UInt64 → UInt64 → UInt8 → UInt64 → Bool → Bool → P → Unit × P
abbrev TestHead := UInt64 → UInt64 → UInt8 → UInt64 → UInt64 → UInt8 → UInt64 → Bool → Bool → P → Bool → Unit × P
abbrev TestState := UInt64 → UInt64 → UInt8 → UInt64 → UInt8 → UInt64 → Bool → Bool → P → Bool → Unit × P
abbrev DeclHead := UInt64 → UInt64 → UInt8 → UInt64 → UInt8 → UInt64 → Bool → Bool → P → Unit × P
abbrev DeclState := UInt64 → UInt64 → UInt64 → UInt8 → UInt64 → Bool → Bool → P → Bool → Unit × P
abbrev WordState := UInt64 → UInt64 → UInt64 → UInt8 → UInt64 → Bool → UInt8 → Bool → P → Bool → Unit × P

/-- Each short-circuit test and its branch take two edges to reach the join. -/
def namesTest := 2

section NameGuards

variable (j z : UInt64) (prev : UInt8) (row i : UInt64) (k : UInt8)
    (depth : UInt64) (skip : Bool) (word : UInt8) (tests : Bool) (p : P) (flag : Bool)

theorem names_top (next : TestHead) (n : Nat) :
    openi2 next j z prev depth skip tests p =
      next j z prev j (w32 p.sig j) (tk p (w32 p.sig j)) depth skip tests p (!tests && depth == 0) ∧
    «$block_item_names_2$fuel» (m := Option) (n+namesTest) j z prev depth skip tests p =
      «$block_item_names_6$fuel» n j z prev j (w32 p.sig j) (tk p (w32 p.sig j)) depth skip tests p (!tests && depth == 0) := by
  cases tests <;>
    simp only [namesTest, openi2, «$block_item_names_2$fuel»,
      «$block_item_names_4$fuel», «$block_item_names_5$fuel»] <;>
    exact ⟨rfl,rfl⟩

theorem names_lower (next : TestHead) (n : Nat) :
    openi6 next j z prev row i k depth skip tests p flag =
      next j z prev row i k depth skip tests p (flag && k == k_lower) ∧
    «$block_item_names_6$fuel» (m := Option) (n+namesTest) j z prev row i k depth skip tests p flag =
      «$block_item_names_9$fuel» n j z prev row i k depth skip tests p (flag && k == k_lower) := by
  cases flag <;>
    simp only [namesTest, openi6, «$block_item_names_6$fuel»,
      «$block_item_names_7$fuel», «$block_item_names_8$fuel»] <;>
    exact ⟨rfl,rfl⟩

theorem names_test (next : TestHead) (n : Nat) :
    openi9 next j z prev row i k depth skip tests p flag =
      next j z prev row i k depth skip tests p (flag && tword p i == w_test) ∧
    «$block_item_names_9$fuel» (m := Option) (n+namesTest) j z prev row i k depth skip tests p flag =
      «$block_item_names_12$fuel» n j z prev row i k depth skip tests p (flag && tword p i == w_test) := by
  cases flag <;>
    simp only [namesTest, openi9, «$block_item_names_9$fuel»,
      «$block_item_names_10$fuel», «$block_item_names_11$fuel»] <;>
    exact ⟨rfl,rfl⟩

theorem names_next (next : TestHead) (n : Nat) :
    openi12 next j z prev row i k depth skip tests p flag =
      next j z prev row i k depth skip tests p (flag && decide (inc row < p.sig.size.toUInt64)) ∧
    «$block_item_names_12$fuel» (m := Option) (n+namesTest) j z prev row i k depth skip tests p flag =
      «$block_item_names_15$fuel» n j z prev row i k depth skip tests p (flag && decide (inc row < p.sig.size.toUInt64)) := by
  cases flag <;>
    simp only [namesTest, openi12, «$block_item_names_12$fuel»,
      «$block_item_names_13$fuel», «$block_item_names_14$fuel»] <;>
    exact ⟨rfl,rfl⟩

theorem names_brace (next : TestState) (n : Nat) :
    openi15 next j z prev row i k depth skip tests p flag =
      next j z prev i k depth skip tests p (flag && tk p (w32 p.sig (inc row)) == k_l_brace) ∧
    «$block_item_names_15$fuel» (m := Option) (n+namesTest) j z prev row i k depth skip tests p flag =
      «$block_item_names_18$fuel» n j z prev i k depth skip tests p (flag && tk p (w32 p.sig (inc row)) == k_l_brace) := by
  cases flag <;>
    simp only [namesTest, openi15, «$block_item_names_15$fuel»,
      «$block_item_names_16$fuel», «$block_item_names_17$fuel»] <;>
    exact ⟨rfl,rfl⟩

theorem names_skip (next : DeclHead) (n : Nat) :
    openi18 next j z prev i k depth skip tests p flag =
      next j z prev i k depth (flag || skip) tests p ∧
    «$block_item_names_18$fuel» (m := Option) (n+namesTest) j z prev i k depth skip tests p flag =
      «$block_item_names_21$fuel» n j z prev i k depth (flag || skip) tests p := by
  cases flag <;>
    simp only [namesTest, openi18, «$block_item_names_18$fuel»,
      «$block_item_names_19$fuel», «$block_item_names_20$fuel»] <;>
    exact ⟨rfl,rfl⟩

theorem names_function (next : DeclState) (n : Nat) :
    openi21 next j z prev i k depth skip tests p =
      next j z i k depth skip tests p (!skip && prev == k_fn) ∧
    «$block_item_names_21$fuel» (m := Option) (n+namesTest) j z prev i k depth skip tests p =
      «$block_item_names_24$fuel» n j z i k depth skip tests p (!skip && prev == k_fn) := by
  cases skip <;>
    simp only [namesTest, openi21, «$block_item_names_21$fuel»,
      «$block_item_names_22$fuel», «$block_item_names_23$fuel»] <;>
    exact ⟨rfl,rfl⟩

theorem names_name (next : DeclState) (n : Nat) :
    openi24 next j z i k depth skip tests p flag =
      next j z i k depth skip tests p (flag && k == k_lower) ∧
    «$block_item_names_24$fuel» (m := Option) (n+namesTest) j z i k depth skip tests p flag =
      «$block_item_names_27$fuel» n j z i k depth skip tests p (flag && k == k_lower) := by
  cases flag <;>
    simp only [namesTest, openi24, «$block_item_names_24$fuel»,
      «$block_item_names_25$fuel», «$block_item_names_26$fuel»] <;>
    exact ⟨rfl,rfl⟩

theorem names_control (next : WordState) (n : Nat) :
    openi28 next j z i k depth skip tests p =
      next j z i k depth skip (tword p i) tests p (tword p i == w_break || tword p i == w_continue) ∧
    «$block_item_names_28$fuel» (m := Option) (n+namesTest) j z i k depth skip tests p =
      «$block_item_names_33$fuel» n j z i k depth skip (tword p i) tests p (tword p i == w_break || tword p i == w_continue) := by
  cases tag : (tword p i == w_break) <;>
    simp only [namesTest, openi28, «$block_item_names_28$fuel»,
      «$block_item_names_31$fuel», «$block_item_names_32$fuel», tag] <;>
    exact ⟨rfl,rfl⟩

theorem names_for (next : WordState) (n : Nat) :
    openi33 next j z i k depth skip word tests p flag =
      next j z i k depth skip word tests p (flag || word == w_for) ∧
    «$block_item_names_33$fuel» (m := Option) (n+namesTest) j z i k depth skip word tests p flag =
      «$block_item_names_36$fuel» n j z i k depth skip word tests p (flag || word == w_for) := by
  cases flag <;>
    simp only [namesTest, openi33, «$block_item_names_33$fuel»,
      «$block_item_names_34$fuel», «$block_item_names_35$fuel»] <;>
    exact ⟨rfl,rfl⟩

theorem names_loop (next : DeclState) (n : Nat) :
    openi36 next j z i k depth skip word tests p flag =
      next j z i k depth skip tests p (flag || word == w_loop) ∧
    «$block_item_names_36$fuel» (m := Option) (n+namesTest) j z i k depth skip word tests p flag =
      «$block_item_names_39$fuel» n j z i k depth skip tests p (flag || word == w_loop) := by
  cases flag <;>
    simp only [namesTest, openi36, «$block_item_names_36$fuel»,
      «$block_item_names_37$fuel», «$block_item_names_38$fuel»] <;>
    exact ⟨rfl,rfl⟩

end NameGuards

def ReachesNames (code : Unit × P) (proof : Nat → Option (Unit × P)) (q : P) :=
  code = ((),q) ∧ Settles proof ((),q)

theorem relay_names (cost : Nat) {a b : Unit × P} {f g : Nat → Option (Unit × P)} {q : P}
    (step : ∀ n, a = b ∧ f (n+cost) = g n)
    (afterwards : ReachesNames b g q) : ReachesNames a f q := by
  obtain ⟨code, k, fuel⟩ := afterwards
  refine ⟨(step 0).1.trans code,k+cost,fun n ge => ?_⟩
  obtain ⟨m,rfl⟩ : ∃ m, n = m+cost := ⟨n-cost,by omega⟩
  rw [(step m).2]
  exact fuel _ (by omega)

def testBlock (p : P) (j i : UInt64) (k : UInt8) (depth : UInt64) (tests : Bool) :=
  !tests && depth == 0 && k == k_lower && tword p i == w_test &&
    decide (inc j < p.sig.size.toUInt64) && tk p (w32 p.sig (inc j)) == k_l_brace

def headBlock (next : DeclState) : Names :=
  openi2 (openi6 (openi9 (openi12 (openi15 (openi18 (openi21 (openi24 next)))))))

theorem names_head (next : DeclState) (j z : UInt64) (prev : UInt8)
    (depth : UInt64) (skip tests : Bool) (p q : P) :
    let i := w32 p.sig j
    let k := tk p i
    let keep := testBlock p j i k depth tests || skip
    let accept := !keep && prev == k_fn && k == k_lower
    ReachesNames (next j z i k depth keep tests p accept)
      (fun n => «$block_item_names_27$fuel» n j z i k depth keep tests p accept) q →
    ReachesNames (headBlock next j z prev depth skip tests p)
      (fun n => «$block_item_names_2$fuel» n j z prev depth skip tests p) q := by
  intro i k keep accept after
  unfold headBlock
  apply relay_names namesTest
  · intro n; apply names_top
  apply relay_names namesTest
  · intro n; apply names_lower
  apply relay_names namesTest
  · intro n; apply names_test
  apply relay_names namesTest
  · intro n; apply names_next
  apply relay_names namesTest
  · intro n; apply names_brace
  apply relay_names namesTest
  · intro n; apply names_skip
  apply relay_names namesTest
  · intro n; apply names_function
  apply relay_names namesTest
  · intro n; apply names_name
  exact after

def isControlWord (w : UInt8) :=
  w == w_break || w == w_continue || w == w_for || w == w_loop

def declareControl (p : P) (i : UInt64) (useName : Bool) :=
  if useName && !bound p (tsym p i) then (val_insert p (tsym p i)).2 else p

def controlBlock (next : Names) : DeclState :=
  openi27 (openi28 (openi33 (openi36 (openi39 next)))) next

/-- Branch costs include the final join. -/
def skipDecl := 2
def skipWord := 3
def checkBound := 5

theorem names_insert (next : Names) (j z i : UInt64) (k : UInt8)
    (depth : UInt64) (skip tests : Bool) (p q : P) (flag : Bool) :
    let v := declareControl p i flag
    ReachesNames (next j z k depth skip tests v)
      (fun n => «$block_item_names_30$fuel» n j z k depth skip tests v) q →
    ReachesNames (openi39 next j z i k depth skip tests p flag)
      (fun n => «$block_item_names_39$fuel» n j z i k depth skip tests p flag) q := by
  intro v after
  cases flag with
  | false =>
    refine relay_names skipWord ?_ after
    intro n
    simp only [openi39, skipWord, «$block_item_names_39$fuel», «$block_item_names_41$fuel»,
      «$block_item_names_42$fuel»]
    exact ⟨rfl,rfl⟩
  | true =>
    refine relay_names checkBound ?_ after
    intro n
    cases tag : bound p (tsym p i) <;> cases symbol : tsym p i != 0 <;>
      simp only [v, declareControl, openi39, val_insert, «$block_val_insert_0», symbol, checkBound, «$block_item_names_39$fuel»,
        «$block_item_names_40$fuel», «$block_item_names_43$fuel», «$block_item_names_44$fuel»,
        «$block_item_names_45$fuel», «$block_item_names_42$fuel», tag] <;>
      exact ⟨rfl,rfl⟩

theorem names_control_word (next : Names) (j z i : UInt64) (k : UInt8)
    (depth : UInt64) (skip tests : Bool) (p q : P) (flag : Bool) :
    let v := declareControl p i (flag && isControlWord (tword p i))
    ReachesNames (next j z k depth skip tests v)
      (fun n => «$block_item_names_30$fuel» n j z k depth skip tests v) q →
    ReachesNames (controlBlock next j z i k depth skip tests p flag)
      (fun n => «$block_item_names_27$fuel» n j z i k depth skip tests p flag) q := by
  intro v after
  unfold controlBlock
  cases flag with
  | false =>
    refine relay_names skipDecl ?_ after
    intro n
    simp only [openi27, skipDecl, «$block_item_names_27$fuel», «$block_item_names_29$fuel»]
    exact ⟨rfl,rfl⟩
  | true =>
    refine relay_names 1 (b := openi28 (openi33 (openi36 (openi39 next))) j z i k depth skip tests p)
      (g := fun n => «$block_item_names_28$fuel» n j z i k depth skip tests p) ?_ ?_
    · intro n
      simp only [openi27, «$block_item_names_27$fuel»]
      exact ⟨rfl,rfl⟩
    apply relay_names namesTest
    · intro n; apply names_control
    apply relay_names namesTest
    · intro n; apply names_for
    apply relay_names namesTest
    · intro n; apply names_loop
    apply names_insert
    exact after

def leaveDepth (depth : UInt64) := if depth > 0 then depth-1 else depth

def braceDepth (k : UInt8) (depth : UInt64) :=
  if k == k_l_brace then inc depth else if k == k_r_brace then leaveDepth depth else depth

def braceSkip (k : UInt8) (depth : UInt64) (skip : Bool) :=
  if k == k_l_brace then skip
  else if k == k_r_brace && leaveDepth depth == 0 then false else skip

def braceBlock (next : Names) : Names :=
  let advanceRow := openi48 next
  openi30 advanceRow (openi47 advanceRow)

def namesBody (next : Names) : Names :=
  openi1 (headBlock (controlBlock (braceBlock next)))

/-- Length of the opening, non-delimiter and closing branches through
    the join before updating the previous token and the cursor. -/
def openBraceCost := 2
def otherKindCost := 4
def closeBraceCost := 8
def namesAdvance := 2

theorem names_braces (next : Names) (j z : UInt64) (k : UInt8)
    (depth : UInt64) (skip tests : Bool) (p q : P) :
    let d := braceDepth k depth
    let s := braceSkip k depth skip
    ReachesNames (next (j+1) z k d s tests p)
      (fun n => «$block_item_names_1$fuel» n (j+1) z k d s tests p) q →
    ReachesNames (braceBlock next j z k depth skip tests p)
      (fun n => «$block_item_names_30$fuel» n j z k depth skip tests p) q := by
  intro d s after
  have join : ReachesNames (openi48 next j z k d s tests p)
      (fun n => «$block_item_names_48$fuel» n j z k d s tests p) q := by
    refine relay_names namesAdvance ?_ after
    intro n
    simp only [openi48, namesAdvance, «$block_item_names_48$fuel», «$block_item_names_58$fuel»]
    exact ⟨rfl,True.intro⟩
  by_cases left : (k == k_l_brace) = true
  · refine relay_names openBraceCost ?_ join
    intro n
    simp only [braceBlock, openi30, openBraceCost, «$block_item_names_30$fuel»,
      «$block_item_names_46$fuel», d, s, braceDepth, braceSkip, left]
    exact ⟨rfl,rfl⟩
  have notOpen : (k == k_l_brace) = false := by
    cases h : k == k_l_brace
    · rfl
    · exact False.elim (left h)
  cases right : k == k_r_brace with
  | false =>
    refine relay_names otherKindCost ?_ join
    intro n
    simp only [braceBlock, openi30, openi47, otherKindCost, «$block_item_names_30$fuel»,
      «$block_item_names_47$fuel», «$block_item_names_50$fuel», «$block_item_names_51$fuel»,
      d, s, braceDepth, braceSkip, notOpen, right]
    exact ⟨rfl,rfl⟩
  | true =>
    refine relay_names closeBraceCost ?_ join
    intro n
    by_cases pos : depth > 0
    all_goals
      simp only [braceBlock, openi30, openi47, closeBraceCost, «$block_item_names_30$fuel»,
        «$block_item_names_47$fuel», «$block_item_names_49$fuel», «$block_item_names_52$fuel»,
        «$block_item_names_53$fuel», «$block_item_names_54$fuel», «$block_item_names_55$fuel»,
        «$block_item_names_56$fuel», «$block_item_names_57$fuel», «$block_item_names_51$fuel»,
        d, s, braceDepth, braceSkip, leaveDepth, notOpen, right, pos, decide_true, decide_false,
        Bool.true_and, ite_true, Bool.false_eq_true, ite_false]
    · cases eq : (depth-1 == 0) <;> exact ⟨rfl,rfl⟩
    · cases eq : (depth == 0) <;> exact ⟨rfl,rfl⟩

structure NamesState where
  prev : UInt8
  depth : UInt64
  skip : Bool
  parser : P

def scanName (j : UInt64) (tests : Bool) (s : NamesState) : NamesState :=
  let p := s.parser
  let i := w32 p.sig j
  let k := tk p i
  let skip := testBlock p j i k s.depth tests || s.skip
  let named := !skip && s.prev == k_fn && k == k_lower
  ⟨k, braceDepth k s.depth, braceSkip k s.depth skip,
    declareControl p i (named && isControlWord (tword p i))⟩

def scanNames : Nat → UInt64 → Bool → NamesState → P
  | 0, _, _, s => s.parser
  | n+1, j, tests, s => scanNames n (j+1) tests (scanName j tests s)

def nameLoop (base : Names) : Nat → Names
  | 0 => base
  | n+1 => namesBody (nameLoop base n)

def namesAt (body : Names) (j z : UInt64) (tests : Bool) (s : NamesState) :=
  body j z s.prev s.depth s.skip tests s.parser

noncomputable def namesFuel (j z : UInt64) (tests : Bool) (s : NamesState) (n : Nat) :
    Option (Unit × P) := «$block_item_names_1$fuel» n j z s.prev s.depth s.skip tests s.parser

theorem names_step (next : Names) (j z : UInt64) (tests : Bool) (s : NamesState) (q : P)
    (lt : j < z) :
    let t := scanName j tests s
    ReachesNames (namesAt next (j+1) z tests t) (namesFuel (j+1) z tests t) q →
    ReachesNames (namesAt (namesBody next) j z tests s) (namesFuel j z tests s) q := by
  intro t after
  refine relay_names 1
    (b := headBlock (controlBlock (braceBlock next)) j z s.prev s.depth s.skip tests s.parser)
    (g := fun n => «$block_item_names_2$fuel» n j z s.prev s.depth s.skip tests s.parser) ?_ ?_
  · intro n
    simp only [namesAt, namesBody, openi1, namesFuel, «$block_item_names_1$fuel», lt, decide_true]
    exact ⟨rfl,rfl⟩
  apply names_head
  apply names_control_word
  apply names_braces
  exact after

def namesStop := 2

theorem names_all (base : Names) (j z : UInt64) (tests : Bool) (s : NamesState) :
    let p := scanNames (z.toNat - j.toNat) j tests s
    ∃ a, ∀ m ≥ a, ReachesNames (namesAt (nameLoop base m) j z tests s) (namesFuel j z tests s) p := by
  induction gap : z.toNat - j.toNat generalizing j s with
  | zero =>
    have last : ¬j < z := by rw [UInt64.lt_iff_toNat_lt]; omega
    refine ⟨1,fun m ge => ?_⟩
    obtain ⟨m,rfl⟩ : ∃ k, m = k+1 := ⟨m-1,by omega⟩
    constructor
    · simp only [namesAt, nameLoop, namesBody, openi1, last, decide_false]
      rfl
    · refine ⟨namesStop,fun n ge => ?_⟩
      obtain ⟨k,rfl⟩ : ∃ k, n = k+namesStop := ⟨n-namesStop,by omega⟩
      simp only [namesFuel, namesStop, «$block_item_names_1$fuel», «$block_item_names_3$fuel»,
        last, decide_false]
      rfl
  | succ n ih =>
    have lt : j < z := UInt64.lt_iff_toNat_lt.mpr (by omega)
    have cap := z.toNat_lt
    have step : (j+1).toNat = j.toNat+1 := by
      rw [UInt64.toNat_add, UInt64.toNat_one, Nat.mod_eq_of_lt (by omega)]
    obtain ⟨a,after⟩ := ih (j+1) (scanName j tests s) (by omega)
    refine ⟨a+1,fun m ge => ?_⟩
    obtain ⟨k,rfl⟩ : ∃ k, m = k+1 := ⟨m-1,by omega⟩
    exact names_step (nameLoop base k) j z tests s _ lt (after k (by omega))

def missingToken : UInt8 := 255

def contextualNames (p : P) (tests : Bool) :=
  scanNames p.sig.size.toUInt64.toNat 0 tests ⟨missingToken,0,false,p⟩

def NameFrame (p q : P) := q = { p with vals := q.vals, vals_trail := q.vals_trail }

theorem name_frame (p : P) (i : UInt64) (flag : Bool) :
    NameFrame p (declareControl p i flag) := by
  unfold declareControl
  split
  · cases h : tsym p i != 0 <;>
      simp only [val_insert, «$block_val_insert_0», h] <;> rfl
  · rfl

theorem scan_frame (n : Nat) (j : UInt64) (tests : Bool) (s : NamesState) :
    NameFrame s.parser (scanNames n j tests s) := by
  induction n generalizing j s with
  | zero => rfl
  | succ n ih =>
    let t := scanName j tests s
    have entry : NameFrame s.parser t.parser := name_frame _ _ _
    have exit := ih (j+1) t
    change NameFrame s.parser (scanNames n (j+1) tests t)
    unfold NameFrame at entry exit ⊢
    let q := scanNames n (j+1) tests t
    exact exit.trans (congrArg (fun p : P => { p with vals := q.vals, vals_trail := q.vals_trail }) entry)

/-- The wrapper and preheader precede the index guard. -/
def editorEntryCost := 2

theorem item_names_exact (base : Names) (p : P) (tests : Bool) :
    let q := contextualNames p tests
    NameFrame p q ∧
    Settles (fun n => some (openi (nameLoop base n) p tests)) ((),q) ∧
    Settles (fun n => «item_names$fuel» n p tests) ((),q) := by
  intro q
  let s : NamesState := ⟨missingToken,0,false,p⟩
  obtain ⟨a,walk⟩ := names_all base 0 p.sig.size.toUInt64 tests s
  obtain ⟨b,fuel⟩ := (walk a (Nat.le_refl _)).2
  refine ⟨scan_frame _ 0 tests s,⟨a,fun n ge => ?_⟩,⟨b+editorEntryCost,fun n ge => ?_⟩⟩
  · exact congrArg some (walk n ge).1
  · obtain ⟨k,rfl⟩ : ∃ k, n = k+editorEntryCost := ⟨n-editorEntryCost,by omega⟩
    exact fuel k (by omega)

theorem contextual_exact (base : Names) (p : P) :
    let q := contextualNames p false
    NameFrame p q ∧
    Settles (fun n => some (openc (openi (nameLoop base n)) p)) ((),q) ∧
    Settles (fun n => «contextual_item_names$fuel» n p) ((),q) := by
  intro q
  obtain ⟨frame,⟨a,code⟩,⟨b,fuel⟩⟩ := item_names_exact base p false
  refine ⟨frame,⟨a,fun n ge => ?_⟩,⟨b+1,fun n ge => ?_⟩⟩
  · have ready := Option.some.inj (code n ge)
    simp only [openc,ready]
    rfl
  · obtain ⟨k,rfl⟩ : ∃ k, n = k+1 := ⟨n-1,by omega⟩
    simp only [«contextual_item_names$fuel»,fuel k (by omega)]
    rfl

def restoreEntry (s : ScopeTrail) (base : RestoreFn) (n : Nat) :=
  match s with
  | .rows => opens (restoreLoop .rows base n)
  | .vals => openv (restoreLoop .vals base n)

noncomputable def restoreCompanion : ScopeTrail → Nat → P → UInt64 → Option (Unit × P)
  | .rows => «rows_restore$fuel»
  | .vals => «vals_restore$fuel»

theorem restore_exact (s : ScopeTrail) (base : RestoreFn) (p : P) (mark : UInt64)
    (fits : (trail s p).size < 2^64) :
    ∃ counts, let q := restored s p mark counts
              Settles (fun n => some (restoreEntry s base n p mark)) ((),q) ∧
              Settles (fun n => restoreCompanion s n p mark) ((),q) := by
  obtain ⟨counts,code,⟨b,fuel⟩⟩ := restore_all s base p mark fits
  refine ⟨counts,?_,⟨b+editorEntryCost,fun n ge => ?_⟩⟩
  · cases s <;> exact code
  · obtain ⟨k,rfl⟩ : ∃ k, n = k+editorEntryCost := ⟨n-editorEntryCost,by omega⟩
    have ok := fuel k (by omega)
    cases s <;> exact ok

def resetInput (p : P) (t : Tokens) : P :=
  { p with ntok := t.kind.size.toUInt64, t := t, d := diags_new, sig := #[], rank := #[],
           pos := 0, ev := #[], no_struct := false }

def rowFields (p q : P) : P :=
  { p with rows := q.rows, rows_trail := q.rows_trail }

def valFields (p q : P) : P :=
  { p with vals := q.vals, vals_trail := q.vals_trail }

def resetFields (p : P) : P :=
  { p with binds := #[], pending := #[], depth := 0, leaves := 1, halted := false, editor := true,
           site_exhausted := false, halt_kind := 0, sites := #[], hdr := #[], hdr_syms := #[] }

structure EditorLoops where
  rows : RestoreFn
  vals : RestoreFn
  index : Indexing
  names : Names

def runEditor (base : EditorLoops) (n : Nat) :=
  opene (restoreEntry .rows base.rows n) (restoreEntry .vals base.vals n)
    (openQ (indexLoop base.index n)) (openc (openi (nameLoop base.names n)))

def freshInput (p : P) (t : Tokens) (rows vals : Array UInt32) :=
  resetFields (restored .vals (restored .rows (resetInput p t) 0 rows) 0 vals)

def freshParser (p : P) (t : Tokens) (rows vals : Array UInt32) :=
  contextualNames (indexResult (freshInput p t rows vals)) false

theorem editor_exact (base : EditorLoops) (p : P) (t : Tokens)
    (rowWidth : p.rows_trail.size < 2^64) (valWidth : p.vals_trail.size < 2^64) :
    ∃ rows vals, let q := freshParser p t rows vals
                 Settles (fun n => some (runEditor base n p t)) ((),q) ∧
                 Settles (fun n => «editor_reset$fuel» n p t) ((),q) := by
  let initial := resetInput p t
  obtain ⟨rows,⟨a,doRows⟩,⟨b,proofRows⟩⟩ := restore_exact .rows base.rows initial 0 rowWidth
  let r := restored .rows initial 0 rows
  obtain ⟨vals,⟨c,doVals⟩,⟨d,proofVals⟩⟩ := restore_exact .vals base.vals r 0 valWidth
  let v := restored .vals r 0 vals
  let ready := resetFields v
  obtain ⟨⟨e,doIndex⟩,⟨f,proofIndex⟩⟩ := index_exact base.index ready
  let indexedState := indexResult ready
  obtain ⟨_,⟨g,doNames⟩,⟨h,proofNames⟩⟩ := contextual_exact base.names indexedState
  refine ⟨rows,vals,⟨a+c+e+g,fun n ge => ?_⟩,⟨b+d+f+h+1,fun n ge => ?_⟩⟩
  · have first := Option.some.inj (doRows n (by omega))
    have second := Option.some.inj (doVals n (by omega))
    have third := Option.some.inj (doIndex n (by omega))
    let restoredRows := rowFields initial (restoreEntry .rows base.rows n initial 0).2
    change some (openc (openi (nameLoop base.names n))
      (openQ (indexLoop base.index n) (resetFields (valFields restoredRows
        (restoreEntry .vals base.vals n restoredRows 0).2))).2) = _
    have rowState : restoredRows = r := by unfold restoredRows; rw [first]; rfl
    rw [rowState, second]
    change some (openc (openi (nameLoop base.names n))
      (openQ (indexLoop base.index n) ready).2) = _
    rw [third]
    exact doNames n (by omega)
  · obtain ⟨n,rfl⟩ : ∃ m, n = m+1 := ⟨n-1,by omega⟩
    have first : «rows_restore$fuel» (m := Option) n initial 0 = some ((),r) := proofRows n (by omega)
    have second : «vals_restore$fuel» (m := Option) n r 0 = some ((),v) := proofVals n (by omega)
    have third : «index_tokens$fuel» (m := Option) n ready = some ((),indexedState) :=
      proofIndex n (by omega)
    have last : «contextual_item_names$fuel» (m := Option) n indexedState =
        some ((),contextualNames indexedState false) := proofNames n (by omega)
    change (do
      let one ← «rows_restore$fuel» n initial 0
      let rows := rowFields initial one.2
      let two ← «vals_restore$fuel» n rows 0
      let three ← «index_tokens$fuel» n (resetFields (valFields rows two.2))
      let answer ← «contextual_item_names$fuel» (m := Option) n three.2
      pure ((),answer.2)) = _
    rw [first]
    change (do
      let two ← «vals_restore$fuel» n r 0
      let three ← «index_tokens$fuel» n (resetFields (valFields r two.2))
      let answer ← «contextual_item_names$fuel» (m := Option) n three.2
      pure ((),answer.2)) = _
    rw [second]
    change (do
      let three ← «index_tokens$fuel» n ready
      let answer ← «contextual_item_names$fuel» (m := Option) n three.2
      pure ((),answer.2)) = _
    rw [third]
    change (do
      let answer ← «contextual_item_names$fuel» (m := Option) n indexedState
      pure ((),answer.2)) = _
    rw [last]
    rfl

theorem indexed_editor (p : P) (n : Nat) :
    (indexed p n).editor = p.editor ∧ (indexed p n).d = p.d ∧
    (indexed p n).halted = p.halted ∧ (indexed p n).rows_trail = p.rows_trail := by
  induction n with
  | zero => exact ⟨rfl,rfl,rfl,rfl⟩
  | succ n ih =>
    rw [indexed, indexOne]
    split <;> exact ih

theorem diagnostics_empty :
    diags_new = ⟨#[],#[],#[],#[],#[],#[],#[]⟩ := rfl

theorem editor_parser (base : EditorLoops) (p : P) (t : Tokens)
    (rowWidth : p.rows_trail.size < 2^64) (valWidth : p.vals_trail.size < 2^64)
    (size : t.kind.size < 2^32) :
    ∃ q : P, Settles (fun n => some (runEditor base n p t)) ((),q) ∧
      Settles (fun n => «editor_reset$fuel» n p t) ((),q) ∧
      q.editor = true ∧ q.halted = false ∧ q.d = ⟨#[],#[],#[],#[],#[],#[],#[]⟩ ∧ q.rows_trail = #[] ∧
      q.t = t ∧ q.ntok = t.kind.size.toUInt64 ∧ q.ev = #[] ∧ q.pos = 0 ∧ InOrder q ∧
      ∀ pos off : UInt64, pos.toNat ≤ t.kind.size → off.toNat < 2^32 →
        let view := { q with pos := pos }
        idx view off = atOffset t pos off ∧
          nth view off = token_kind t (atOffset t pos off) ∧
          tword view (idx view off) = token_word t (atOffset t pos off) := by
  obtain ⟨rows,vals,code,fuel⟩ := editor_exact base p t rowWidth valWidth
  let start := freshInput p t rows vals
  have initial : Initial start t := ⟨rfl,rfl,rfl,rfl,rfl⟩
  have ranked := ranked_rows initial start.ntok.toNat
  have state := indexed_editor start start.ntok.toNat
  have frame := indexed_frame start start.ntok.toNat
  have items : NameFrame (indexResult start) (freshParser p t rows vals) :=
    (contextual_exact base.names (indexResult start)).1
  refine ⟨freshParser p t rows vals,code,fuel,?_⟩
  unfold NameFrame at items
  rw [items]
  have clean : (indexed start start.ntok.toNat).rows_trail = #[] := by
    rw [state.2.2.2]
    change p.rows_trail.extract 0 0 = #[]
    simp
  refine ⟨state.1,state.2.2.1,state.2.1.trans diagnostics_empty,clean,ranked.tokens,ranked.count,frame.1,frame.2,?_,?_⟩
  · change tokenEvents (indexed start start.ntok.toNat).ev.toList =
      List.range (indexed start start.ntok.toNat).pos.toNat
    rw [frame.1,frame.2]
    rfl
  · intro pos off within small
    exact lookahead_exact initial size pos off within small

end Lookup.Vesper.InternerProof
