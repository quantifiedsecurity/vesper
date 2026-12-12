import IntrosortPartition

/-! One normal execution of the generic partitioner, including the cached
scan values and actual partial slice reads and writes. The source exporter
instantiates Scan/Ops from type-checked HIR. -/
namespace Vesper.SortPartitionSource
open IntrosortPartition

def successor (i : Nat) := (UInt64.ofNat i + 1).toNat
def predecessor (j : Nat) := (UInt64.ofNat j - 1).toNat

private theorem successor_in_range {i n : Nat} (hi : i + 1 < n) (word : n ≤ UInt64.size) :
    successor i = i + 1 := by
  have iFit : i < 2 ^ 64 := Nat.lt_of_lt_of_le (by omega : i < n) word
  have nextFit : i + 1 < 2 ^ 64 := Nat.lt_of_lt_of_le hi word
  simp only [successor, UInt64.toNat_add, UInt64.toNat_ofNat', UInt64.toNat_one, Nat.mod_eq_of_lt iFit, Nat.mod_eq_of_lt nextFit]
theorem predecessor_in_range {j : Nat} (pos : 0 < j) (word : j < UInt64.size) :
    predecessor j = j - 1 := by
  have one : (1 : UInt64) ≤ UInt64.ofNat j := by
    rw [UInt64.le_iff_toNat_le]; simpa [UInt64.toNat_ofNat', Nat.mod_eq_of_lt word] using (show 1 ≤ j by omega)
  simp [predecessor, UInt64.toNat_sub_of_le _ _ one, UInt64.toNat_ofNat', Nat.mod_eq_of_lt word]

def read (n : Nat) (view : Nat → α) (i : Nat) : Option α := if i < n then some (view i) else none
def write (n : Nat) (view : Nat → α) (i : Nat) (value : α) : Nat → α :=
  fun k => if i < n ∧ k = i then value else view k

inductive Scan (α : Type) where
  | stop (i : Nat) (value : α)
  | more (i : Nat) (value : α)

def leftStep (less : α → α → Bool) (get : Nat → Option α) (pivot : α) (last i : Nat) (cached : α) :=
  let next := successor i
  if next ≥ last then Scan.stop next cached
  else
    let x := (get next).getD pivot
    if !less x pivot then .stop next x else .more next x

def rightStep (less : α → α → Bool) (get : Nat → Option α) (pivot : α) (j : Nat) (_cached : α) :=
  let next := predecessor j
  let x := (get next).getD pivot
  if !less pivot x then Scan.stop next x else .more next x

inductive ScanRun (step : Nat → α → Scan α) : Nat → α → Nat → α → Prop
  | stop : step i v = .stop j x → ScanRun step i v j x
  | more : step i v = .more j x → ScanRun step j x k out → ScanRun step i v k out

def lt (cmp : α → α → Ordering) (a b : α) := decide (cmp a b = .lt)

private theorem left_scan (cmp : α → α → Ordering) (laws : SortRunComposition.Lawful cmp)
    {n last i a : Nat} {view : Nat → α} {pivot cached x : α}
    (run : ScanRun (leftStep (lt cmp) (read n view) pivot last) i cached a x)
    (active : i < last) (bound : last < n) (word : n ≤ UInt64.size) :
    LeftScan (fun u v => cmp u v ≠ .gt) view pivot last i a ∧ (a < last → x = view a) := by
  induction run with
  | @stop i v j x eq =>
    have next := successor_in_range (i := i) (by omega : i + 1 < n) word
    simp only [leftStep, next] at eq
    split at eq
    · cases eq
      exact ⟨.bound (by omega), fun _ => by omega⟩
    · simp only [read, ite_eq_left (by omega : i + 1 < n), Option.getD_some] at eq
      split at eq
      · rename_i stopped
        cases eq
        have h : cmp (view (i + 1)) pivot ≠ .lt := by simpa [lt] using stopped
        exact ⟨.stop (by omega) (fun contra => h ((laws.reverse _ _).mpr contra)), fun _ => rfl⟩
      · contradiction
  | @more i v j x k out eq _ ih =>
    simp only [leftStep, successor_in_range (i := i) (by omega : i + 1 < n) word] at eq
    split at eq
    · contradiction
    · simp only [read, ite_eq_left (by omega : i + 1 < n), Option.getD_some] at eq
      split at eq
      · contradiction
      · rename_i moving
        cases eq
        obtain ⟨tail, value⟩ := ih (by omega)
        have strict : cmp (view (i + 1)) pivot = .lt := by simpa [lt] using moving
        exact ⟨.next (by omega) (by simp [strict]) tail, value⟩

private theorem right_scan (cmp : α → α → Ordering) (laws : SortRunComposition.Lawful cmp)
    {n lo j b : Nat} {view : Nat → α} {pivot cached x : α}
    (run : ScanRun (rightStep (lt cmp) (read n view) pivot) j cached b x)
    (atPivot : view lo = pivot) (active : lo < j) (bound : j ≤ n) (word : n < UInt64.size) :
    RightScan (fun u v => cmp u v ≠ .gt) view pivot lo j b ∧ x = view b := by
  induction run with
  | @stop j cached b x eq =>
    obtain ⟨k, rfl⟩ := Nat.exists_eq_succ_of_ne_zero (show j ≠ 0 by omega)
    simp only [rightStep, predecessor_in_range (by omega) (by omega : k.succ < UInt64.size),
      Nat.add_one_sub_one, read, ite_eq_left (by omega : k < n), Option.getD_some] at eq
    split at eq
    · rename_i stopped
      injection eq with posEq valEq
      subst b x
      have h : cmp pivot (view k) ≠ .lt := by simpa [lt] using stopped
      exact ⟨.stop (by omega) (fun contra => h ((laws.reverse _ _).mpr contra)), rfl⟩
    · contradiction
  | @more j cached b x endPos out eq _ ih =>
    obtain ⟨k, rfl⟩ := Nat.exists_eq_succ_of_ne_zero (show j ≠ 0 by omega)
    simp only [rightStep, predecessor_in_range (by omega) (by omega : k.succ < UInt64.size),
      Nat.add_one_sub_one, read, ite_eq_left (by omega : k < n), Option.getD_some] at eq
    split at eq
    · contradiction
    · rename_i moving
      injection eq with posEq valEq
      subst b x
      have strict : cmp pivot (view k) = .lt := by simpa [lt] using moving
      have ne : lo ≠ k := by
        intro h
        subst k
        simp [atPivot, laws.refl] at strict
      obtain ⟨tail, value⟩ := ih (by omega) (by omega)
      exact ⟨.next (by omega) (by simp [strict]) tail, value⟩

inductive Commit (α : Type) where
  | done (view : Nat → α) (pivotSlot : Nat)
  | more (view : Nat → α)

def commit (n : Nat) (view : Nat → α) (lo a b : Nat) (pivot x y : α) : Commit α :=
  if a ≥ b then .done (write n (write n view lo y) b pivot) b
  else .more (write n (write n view a y) b x)

-- The three compiled blocks take their mutable registers and view explicitly.
structure Ops (α : Type) where
  left : (Nat → Option α) → α → Nat → Nat → α → Scan α
  right : (Nat → Option α) → α → Nat → α → Scan α
  update : Nat → (Nat → α) → Nat → Nat → Nat → α → α → α → Commit α

def reference (cmp : α → α → Ordering) : Ops α :=
  ⟨leftStep (lt cmp), rightStep (lt cmp), commit⟩

inductive Returns (ops : Ops α) (n lo last : Nat) (pivot : α) :
    (Nat → α) → Nat → Nat → α → α → (Nat → α) → Nat → Prop
  | done : ScanRun (ops.left (read n view) pivot last) i xi a x →
      ScanRun (ops.right (read n view) pivot) j xj b y →
      ops.update n view lo a b pivot x y = .done out p →
      Returns ops n lo last pivot view i j xi xj out p
  | more : ScanRun (ops.left (read n view) pivot last) i xi a x →
      ScanRun (ops.right (read n view) pivot) j xj b y →
      ops.update n view lo a b pivot x y = .more next →
      Returns ops n lo last pivot next a b x y out p →
      Returns ops n lo last pivot view i j xi xj out p

private theorem write_pair {n a b : Nat} (view : Nat → α) (ha : a < n) (hb : b < n) :
    write n (write n view a (view b)) b (view a) = view ∘ exchange a b := by
  funext k
  by_cases ka : k = a <;> by_cases kb : k = b <;> simp_all [write, exchange]

theorem partition_refines {cmp : α → α → Ordering} (laws : SortRunComposition.Lawful cmp)
    {n lo hi i j p : Nat} {pivot xi xj : α} {view out : Nat → α}
    (run : Returns (reference cmp) n lo (hi - 1) pivot view i j xi xj out p)
    (atPivot : view lo = pivot) (low : lo ≤ i) (active : i < hi - 1)
    (rightActive : lo < j) (high : j ≤ hi) (fits : hi ≤ n) (word : n < UInt64.size) :
    IntrosortPartition.Returns (fun x y => cmp x y ≠ .gt) lo hi pivot view i j out p := by
  induction run with
  | @done view i xi a x j xj b y out p left right writes =>
    obtain ⟨ls, _⟩ := left_scan cmp laws left active (by omega) (by omega)
    obtain ⟨rs, yval⟩ := right_scan cmp laws right atPivot rightActive (by omega) word
    obtain ⟨_, blo, _, _⟩ := left_facts _ ls
    obtain ⟨_, bj, _, _⟩ := right_facts _ rs
    simp only [reference, commit] at writes
    split at writes
    · rename_i crosses
      injection writes with eqView eqPos
      subst out p y
      rw [← atPivot, write_pair view (by omega) (by omega)] at *
      exact .stop ls rs crosses
    · contradiction
  | @more view i xi a x j xj b y next out p left right writes _ ih =>
    obtain ⟨ls, xval⟩ := left_scan cmp laws left active (by omega) (by omega)
    obtain ⟨rs, yval⟩ := right_scan cmp laws right atPivot rightActive (by omega) word
    obtain ⟨ia, _, _, _⟩ := left_facts _ ls
    obtain ⟨_, bj, _, _⟩ := right_facts _ rs
    simp only [reference, commit] at writes
    split at writes
    · contradiction
    · rename_i moves
      injection writes with eqView
      have beforeLast : a < hi - 1 := by omega
      have := xval beforeLast
      subst next x y
      rw [write_pair view (by omega) (by omega)] at ih
      have alo : lo ≠ a := by omega
      have blo : lo ≠ b := by omega
      exact .next ls rs (by omega) (ih (by simpa [Function.comp_def, exchange, alo, blo] using atPivot)
        (by omega) beforeLast (by omega) (by omega))

-- Median selection calls swap_at only on the first, middle and last cells.
-- This trace allows every comparison outcome, including comparator ties.
inductive Preparation (n lo hi : Nat) : (Nat → α) → (Nat → α) → Prop
  | ready : Preparation n lo hi v v
  | swap : lo ≤ a → a < hi → lo ≤ b → b < hi →
      Preparation n lo hi (write n (write n v a (v b)) b (v a)) final →
      Preparation n lo hi v final

private theorem Preparation.permutes {n lo hi : Nat} {v final : Nat → α}
    (run : Preparation n lo hi v final) (bound : hi ≤ n) : Permutes lo hi v final := by
  induction run with
  | ready => exact Heap.Permutes.refl _ _ _
  | swap al ah bl bh _ tail =>
    rw [write_pair _ (by omega) (by omega)] at tail
    exact (exchange_permutes _ ⟨al, ah⟩ ⟨bl, bh⟩).trans tail

-- The inductive branches describe normal evaluations of the public quick
-- driver. Preparation consists only of the actual slice writes. Partition
-- runs the extracted nested loops with their cached payloads.
inductive QuickRun (cmp : α → α → Ordering) (ops : Ops α) (n : Nat) :
    Nat → Nat → (Nat → α) → (Nat → α) → Prop
  | insertion : InsertionReturn cmp lo hi view out → QuickRun cmp ops n lo hi view out
  | heap : HeapReturn (fun a b => cmp a b ≠ .gt) lo hi view out → QuickRun cmp ops n lo hi view out
  | left : lo + 1 < hi → hi ≤ n → Preparation n lo hi view prepared →
      Returns ops n lo (predecessor hi) (prepared lo) prepared lo hi (prepared lo) (prepared lo) split p →
      QuickRun cmp ops n lo p split first → QuickRun cmp ops n (p+1) hi first out →
      QuickRun cmp ops n lo hi view out
  | right : lo + 1 < hi → hi ≤ n → Preparation n lo hi view prepared →
      Returns ops n lo (predecessor hi) (prepared lo) prepared lo hi (prepared lo) (prepared lo) split p →
      QuickRun cmp ops n (p+1) hi split first → QuickRun cmp ops n lo p first out →
      QuickRun cmp ops n lo hi view out

def insertionThreshold : Nat := 16

/-- The source subtracts the leading-zero count at 32 bits, then widens. -/
def depthLimitWord (n : BitVec 64) : BitVec 64 :=
  (((64 : BitVec 32) - n.clz.setWidth 32).setWidth 64) * 2

private theorem leadingZeroCountBound (n : BitVec 64) : n.clz.toNat ≤ 64 := by
  exact BitVec.le_def.mp (BitVec.clz_le (x := n))

theorem depthLimitWord_value (n : BitVec 64) :
    (depthLimitWord n).toNat = if n = 0#64 then 0 else 2 * (n.toNat.log2 + 1) := by
  have zeros := leadingZeroCountBound n
  have narrow : (n.clz.setWidth 32).toNat = n.clz.toNat := by
    rw [BitVec.toNat_setWidth, Nat.mod_eq_of_lt (by omega)]
  have room : n.clz.setWidth 32 ≤ (64 : BitVec 32) := by
    apply BitVec.le_def.mpr
    rw [narrow]
    exact zeros
  unfold depthLimitWord
  rw [BitVec.toNat_mul, BitVec.toNat_setWidth_of_le (by decide), BitVec.toNat_sub_of_le room,
    narrow]
  change ((64 - n.clz.toNat) * 2) % (2 ^ 64) = _
  rw [Nat.mod_eq_of_lt (by omega)]
  by_cases empty : n = 0#64
  · simp [empty]
  · have length_positive : n.clz.toNat < 64 := by
      apply Nat.lt_of_le_of_ne zeros
      intro eq
      exact empty (BitVec.clz_eq_iff_eq_zero.mp (BitVec.eq_of_toNat_eq eq))
    have bits : n.toNat.log2 = 64 - 1 - n.clz.toNat := by
      apply (Nat.log2_eq_iff (fun h => empty (BitVec.eq_of_toNat_eq h))).mpr
      have lower := BitVec.two_pow_sub_clz_le_toNat_of_ne_zero (by decide) empty
      have upper := BitVec.toNat_lt_two_pow_sub_clz (x := n)
      rw [show 64 - 1 - n.clz.toNat + 1 = 64 - n.clz.toNat by omega]
      exact ⟨lower, upper⟩
    simp [empty, bits]
    omega

/-- The quick driver tests the short range first, then the depth budget. A
partition spends one unit and passes the same remainder to both subranges. -/
inductive BudgetedQuickRun (cmp : α → α → Ordering) (ops : Ops α) (n : Nat) :
    Nat → Nat → Nat → (Nat → α) → (Nat → α) → Prop
  | insertion : hi - lo ≤ insertionThreshold → InsertionReturn cmp lo hi view out →
      BudgetedQuickRun cmp ops n limit lo hi view out
  | heap : insertionThreshold < hi - lo →
      HeapReturn (fun a b => cmp a b ≠ .gt) lo hi view out →
      BudgetedQuickRun cmp ops n 0 lo hi view out
  | left : insertionThreshold < hi - lo → hi ≤ n → Preparation n lo hi view prepared →
      Returns ops n lo (predecessor hi) (prepared lo) prepared lo hi (prepared lo) (prepared lo) split p →
      p - lo < hi - (p + 1) →
      BudgetedQuickRun cmp ops n remaining lo p split first →
      BudgetedQuickRun cmp ops n remaining (p + 1) hi first out →
      BudgetedQuickRun cmp ops n (remaining + 1) lo hi view out
  | right : insertionThreshold < hi - lo → hi ≤ n → Preparation n lo hi view prepared →
      Returns ops n lo (predecessor hi) (prepared lo) prepared lo hi (prepared lo) (prepared lo) split p →
      hi - (p + 1) ≤ p - lo →
      BudgetedQuickRun cmp ops n remaining (p + 1) hi split first →
      BudgetedQuickRun cmp ops n remaining lo p first out →
      BudgetedQuickRun cmp ops n (remaining + 1) lo hi view out

theorem BudgetedQuickRun.forgetBudget
    (run : BudgetedQuickRun cmp ops n limit lo hi view out) : QuickRun cmp ops n lo hi view out := by
  induction run with
  | insertion _ result => exact .insertion result
  | heap _ result => exact .heap result
  | left large fits prepare partition _ _ _ small largeRest =>
    unfold insertionThreshold at large
    exact .left (by omega) fits prepare partition small largeRest
  | right large fits prepare partition _ _ _ small largeRest =>
    unfold insertionThreshold at large
    exact .right (by omega) fits prepare partition small largeRest

theorem quick_refines {cmp : α → α → Ordering} (laws : SortRunComposition.Lawful cmp)
    {n lo hi : Nat} {view out : Nat → α} (word : n < UInt64.size)
    (run : QuickRun cmp (reference cmp) n lo hi view out) :
    QuickReturns (fun a b => cmp a b ≠ .gt) (InsertionReturn cmp)
      (HeapReturn (fun a b => cmp a b ≠ .gt)) lo hi view out := by
  induction run with
  | insertion h => exact .short h
  | heap h => exact .exhausted h
  | left active fits prep partition _ _ left right =>
    rw [predecessor_in_range (by omega) (by omega)] at partition
    exact .leftFirst (prep.permutes fits) rfl
      (partition_refines laws partition rfl (Nat.le_refl _) (by omega) (by omega) (Nat.le_refl _) fits word)
      left right
  | right active fits prep partition _ _ right left =>
    rw [predecessor_in_range (by omega) (by omega)] at partition
    exact .rightFirst (prep.permutes fits) rfl
      (partition_refines laws partition rfl (Nat.le_refl _) (by omega) (by omega) (Nat.le_refl _) fits word)
      right left


/- The child selected in sift is the left one unless the right exists
and is strictly greater. Both the strict comparison for promotion and the
failed comparison for stopping must work for distinct equivalent payloads. -/
def largerChild (cmp : α → α → Ordering) (n root : Nat) (view : Nat → α) : Nat :=
  let left := 2 * root + 1
  let right := left + 1
  if right < n ∧ cmp (view left) (view right) = .lt then right else left

theorem largerChild_max {cmp : α → α → Ordering} (laws : SortRunComposition.Lawful cmp)
    {n root : Nat} (view : Nat → α) (inside : root < n / 2) :
    Heap.Child n root (largerChild cmp n root view) ∧
    ∀ c, Heap.Child n root c → cmp (view c) (view (largerChild cmp n root view)) ≠ .gt := by
  unfold largerChild
  dsimp
  split
  · rename_i h
    refine ⟨⟨h.1, Or.inr rfl⟩, ?_⟩
    rintro c ⟨_, rfl | rfl⟩
    · simp [h.2]
    · simp [laws.refl]
  · rename_i h
    refine ⟨⟨by omega, Or.inl rfl⟩, ?_⟩
    rintro c ⟨bound, rfl | rfl⟩
    · simp [laws.refl]
    · exact fun bad => h ⟨bound, (laws.reverse _ _).mpr bad⟩

-- A normal sift iteration tests only the chosen child at the root.
-- A terminal step on a leaf makes no read at all.
inductive SiftSteps (cmp : α → α → Ordering) (n : Nat) :
    Nat → (Nat → α) → (Nat → α) → Prop
  | leaf : n / 2 ≤ r → SiftSteps cmp n r v v
  | stop : r < n / 2 → cmp (v r) (v (largerChild cmp n r v)) ≠ .lt → SiftSteps cmp n r v v
  | swap : r < n / 2 → c = largerChild cmp n r v → cmp (v r) (v c) = .lt →
      SiftSteps cmp n c (v ∘ exchange r c) out → SiftSteps cmp n r v out

theorem sift_refines {cmp : α → α → Ordering} (laws : SortRunComposition.Lawful cmp)
    (steps : SiftSteps cmp n r v out) :
    Heap.SiftRun (fun a b => cmp a b ≠ .gt) n r v out := by
  induction steps with
  | leaf terminal =>
    apply Heap.SiftRun.stop
    rintro c ⟨bound, eq | eq⟩ <;> omega
  | @stop r v inside done =>
    apply Heap.SiftRun.stop
    intro c edge
    exact laws.trans _ _ _ ((largerChild_max laws v inside).2 c edge)
      (fun bad => done ((laws.reverse _ _).mpr bad))
  | @swap r c v out inside chosen promote _ ih =>
    subst c
    obtain ⟨edge, largest⟩ := largerChild_max laws v inside
    exact .next edge (by simp [promote]) largest ih

-- The three conditional median exchanges do not need to establish an
-- ordering invariant. The scan has an explicit last-index bound and the
-- prepared low element is the right scan's pivot sentinel.
def maybeSwap (n a b : Nat) (enabled : Bool) (v : Nat → α) :=
  if enabled then write n (write n v a (v b)) b (v a) else v

theorem median_preparation {n lo hi : Nat} (v : Nat → α) (large : lo + 1 < hi)
    (first second third : Bool) :
    let mid := lo + (hi - lo) / 2
    let last := hi - 1
    let v₁ := maybeSwap n lo mid first v
    let v₂ := maybeSwap n mid last second v₁
    let v₃ := maybeSwap n lo mid (second && third) v₂
    Preparation n lo hi v (write n (write n v₃ lo (v₃ mid)) mid (v₃ lo)) := by
  dsimp only
  have step {a b : Nat} (al : lo ≤ a) (ah : a < hi) (bl : lo ≤ b) (bh : b < hi)
      (flag : Bool) (before after : Nat → α)
      (tail : Preparation n lo hi (maybeSwap n a b flag before) after) :
      Preparation n lo hi before after := by
    cases flag
    · exact tail
    · exact .swap al ah bl bh tail
  apply step (a := lo) (b := lo + (hi - lo) / 2) (by omega) (by omega) (by omega) (by omega) first
  apply step (a := lo + (hi - lo) / 2) (b := hi - 1) (by omega) (by omega) (by omega) (by omega) second
  apply step (a := lo) (b := lo + (hi - lo) / 2) (by omega) (by omega) (by omega) (by omega) (second && third)
  exact .swap (a := lo) (b := lo + (hi - lo) / 2) (by omega) (by omega) (by omega) (by omega) .ready

/- Source-level insertion reads a held element x and its predecessor y.
The two finite obligations below are evaluated at arbitrary branch and
payload observations. The latter can distinguish even equal-key entries.
They suffice for *all* lengths, via insertion_frame and insertion_run. -/
def shiftDecision (onLess otherwiseLess negateBreak less : Bool) : Bool :=
  let result := if less then onLess else otherwiseLess
  if negateBreak then result else !result

def shiftPayload (moveOld placeHeld shift held old : Bool) : Bool × Bool :=
  let saved := if placeHeld then held else old
  if shift then (saved, if moveOld then old else held) else (old, saved)

theorem shift_observations {onLess otherwiseLess negateBreak moveOld placeHeld : Bool}
    (decisions : ∀ less, shiftDecision onLess otherwiseLess negateBreak less = less)
    (payloads : ∀ shift held old, shiftPayload moveOld placeHeld shift held old =
      (if shift then (held, old) else (old, held))) :
    onLess = negateBreak ∧ otherwiseLess = !negateBreak ∧ moveOld = true ∧ placeHeld = true := by
  have lt := decisions true
  have ge := decisions false
  have moved := payloads true false true
  have placed := payloads false false true
  cases negateBreak <;> simp_all [shiftPayload, shiftDecision]

-- A copy decision seen through all Boolean probes determines the entire payload.
theorem observation_ext {x y : α} (observed : ∀ probe : α → Bool, probe x = probe y) : x = y := by
  classical
  simpa using observed (fun z => decide (z = y))

-- If a preceding shift changed the cell at the hole, use that arbitrary
-- cell in the frame lemma. The held element must still be inserted.
theorem shift_step {cmp : α → α → Ordering} {onLess otherwiseLess moveOld placeHeld : Bool}
    (decisions : ∀ less, shiftDecision onLess otherwiseLess true less = less)
    (payloads : ∀ shift held old, shiftPayload moveOld placeHeld shift held old =
      (if shift then (held, old) else (old, held)))
    (x y hole : α) (pre rest post : List α) :
    let dst := pre ++ (y :: rest).reverse ++ hole :: post
    let j := pre.length + rest.length + 1
    (if shiftDecision onLess otherwiseLess true (decide (cmp x y = .lt)) then
      SortRunComposition.insertInto cmp x (dst.set j (if moveOld then y else x)) (j - 1) rest
    else dst.set j (if placeHeld then x else hole)) =
      pre ++ SortRunComposition.shiftInsert cmp x (y :: rest) ++ post := by
  obtain ⟨rfl, rfl, rfl, rfl⟩ := shift_observations decisions payloads
  by_cases h : cmp x y = .lt <;>
    simpa [SortRunComposition.insertInto, shiftDecision, h, Nat.add_assoc] using
      SortRunComposition.insertion_frame cmp x hole (y :: rest) pre post

-- The decision receipt compares the selected observations, without
-- constraining either payload. Instantiating them with false and true
-- recovers both truth-table entries and the public entry guard.
theorem decision_receipt {cutoff : Nat} {onLess otherwiseLess : Bool} (bound : 2 ≤ cutoff)
    (checked : ∀ less earlier later : Bool,
      (if less then (if onLess && decide (cutoff = 2) then later else earlier)
       else (if otherwiseLess && decide (cutoff = 2) then later else earlier)) =
        (if less then later else earlier)) :
    (∀ n, cutoff ≤ n ↔ 2 ≤ n) ∧
    ∀ less, shiftDecision onLess otherwiseLess true less = less := by
  have lt := checked true false true
  have ge := checked false false true
  by_cases h : cutoff = 2
  · cases onLess <;> cases otherwiseLess <;> simp_all [shiftDecision]
  · have : 2 < cutoff := by omega
    simp [h] at lt

open SortRunComposition

-- The insertion loop executes on the entire buffer, reading predecessors
-- from the current buffer rather than a separately assumed sorted prefix.
def moveHole (cmp : α → α → Ordering) (x : α) (lo : Nat) (dst : List α) (j : Nat) : List α :=
  if lo < j then
    let y := dst[j-1]?.getD x
    if cmp x y = .lt then moveHole cmp x lo (dst.set j y) (j-1) else dst.set j x
  else dst.set j x
termination_by j
decreasing_by omega

theorem moveHole_frame (cmp : α → α → Ordering) (x hole : α) (pre rev post : List α) :
    moveHole cmp x pre.length (pre ++ rev.reverse ++ hole :: post) (pre.length + rev.length) =
      pre ++ shiftInsert cmp x rev ++ post := by
  induction rev generalizing post hole with
  | nil => simp [moveHole, shiftInsert]
  | cons y rest ih =>
    rw [moveHole, ite_eq_left (by simp)]
    have read : (pre ++ (y :: rest).reverse ++ hole :: post)[pre.length + (y :: rest).length - 1]? = some y := by
      simp [List.append_assoc]
    rw [read]
    by_cases h : cmp x y = .lt
    · simpa [shiftInsert, h, List.append_assoc, ← List.length_append] using ih y (y :: post)
    · simp [shiftInsert, h, List.append_assoc]

def insertionSteps (cmp : α → α → Ordering) (lo : Nat) (dst : List α) (i : Nat) : Nat → List α
  | 0 => dst
  | count + 1 =>
    let next := match dst[i]? with
      | none => dst
      | some x => moveHole cmp x lo dst i
    insertionSteps cmp lo next (i+1) count

private theorem insertionSteps_frame (cmp : α → α → Ordering) (pre acc rest post : List α) :
    insertionSteps cmp pre.length (pre ++ acc ++ rest ++ post) (pre.length + acc.length) rest.length =
      pre ++ rest.foldl (fun buf x => shiftInsert cmp x buf.reverse) acc ++ post := by
  induction rest generalizing acc with
  | nil => simp [insertionSteps]
  | cons x rest ih =>
    have read : (pre ++ acc ++ x :: rest ++ post)[pre.length + acc.length]? = some x := by
      simp [List.append_assoc]
    have step := moveHole_frame cmp x x pre acc.reverse (rest ++ post)
    simp only [List.reverse_reverse, List.length_reverse] at step
    have size : (shiftInsert cmp x acc.reverse).length = acc.length + 1 := by
      have len := congrArg List.length step
      have intact : ∀ (dst : List α) (j : Nat), (moveHole cmp x pre.length dst j).length = dst.length := by
        intro dst j
        induction j generalizing dst with
        | zero => simp [moveHole]
        | succ j ih =>
          rw [moveHole]
          split
          · dsimp; split <;> simp [ih]
          · simp
      rw [intact] at len
      simp at len
      omega
    rw [List.length_cons, insertionSteps, read]
    simpa only [List.foldl_cons, List.append_assoc, List.cons_append, size, Nat.add_assoc,
      show moveHole cmp x pre.length (pre ++ (acc ++ x :: (rest ++ post))) (pre.length + acc.length) =
        pre ++ (shiftInsert cmp x acc.reverse ++ (rest ++ post)) by simpa [List.append_assoc] using step] using ih (shiftInsert cmp x acc.reverse)

theorem insertion_slice (cmp : α → α → Ordering) (pre xs post : List α) :
    insertionSteps cmp pre.length (pre ++ xs ++ post) (pre.length + 1) (xs.length - 1) =
      pre ++ insertRun cmp xs ++ post := by
  cases xs with
  | nil => simp [insertionSteps, insertRun]
  | cons x xs =>
    simpa [insertRun, shiftInsert, List.append_assoc] using insertionSteps_frame cmp pre [x] xs post

-- A recursive call can select an empty suffix [n,n). If n is the
-- largest word, wrapping_add(n,1) starts at zero. Every such iteration
-- writes back its own element because lo < j is false.
theorem insertion_empty_wrap (cmp : α → α → Ordering) (dst : List α)
    {i count lo : Nat} (empty : i + count ≤ lo) :
    insertionSteps cmp lo dst i count = dst := by
  induction count generalizing i with
  | zero => rfl
  | succ k ih =>
    rw [insertionSteps]
    cases read : dst[i]? with
    | none => exact ih (by omega)
    | some x =>
      obtain ⟨bound, value⟩ := List.getElem?_eq_some_iff.mp read
      have back : moveHole cmp x lo dst i = dst := by
        rw [moveHole, ite_eq_right (by omega), ← value]
        simp
      simp only [back]
      exact ih (by omega)

theorem insertion_words (cmp : α → α → Ordering) (pre xs post : List α)
    (fits : pre.length + xs.length < UInt64.size) :
    let i := successor pre.length
    insertionSteps cmp pre.length (pre ++ xs ++ post) i (pre.length + xs.length - i) =
      pre ++ insertRun cmp xs ++ post := by
  by_cases empty : xs = []
  · subst xs
    dsimp
    by_cases bounded : successor pre.length ≤ pre.length
    · rw [insertion_empty_wrap cmp _ (by omega)]
      simp [insertRun]
    · simp [Nat.sub_eq_zero_of_le (Nat.le_of_not_ge bounded), insertionSteps, insertRun]
  · have size : 0 < xs.length := List.length_pos_iff.mpr empty
    have full : pre.length + 1 < UInt64.size := by omega
    have start := successor_in_range full (Nat.le_refl _)
    simp only [start]
    rw [show pre.length + xs.length - (pre.length + 1) = xs.length - 1 by omega]
    exact insertion_slice cmp pre xs post

-- The helper contracts include both failed reads. No order laws are
-- needed merely to reflect the comparator tag or exchange two payloads.
theorem guarded_less (cmp : α → α → Ordering) (n i j : Nat) (v : Nat → α) :
    (match read n v i, read n v j with
      | some a, some b => lt cmp a b
      | _, _ => false) =
    decide (i < n ∧ j < n ∧ cmp (v i) (v j) = .lt) := by
  by_cases hi : i < n <;> by_cases hj : j < n <;> simp [read, hi, hj, lt]

def guardedSwap (n i j : Nat) (v : Nat → α) : Nat → α :=
  match read n v i, read n v j with
  | some a, some b => write n (write n v i b) j a
  | _, _ => v

theorem guarded_exchange (n i j : Nat) (v : Nat → α) :
    let out := guardedSwap n i j v
    (i < n → j < n → read n out i = read n v j ∧ read n out j = read n v i) ∧
    ∀ k, n ≤ i ∨ n ≤ j ∨ (k ≠ i ∧ k ≠ j) → out k = v k := by
  dsimp only
  constructor
  · intro hi hj
    simp [guardedSwap, read, hi, hj, write_pair v hi hj, exchange_left, exchange_right]
  · intro k frame
    by_cases hi : i < n <;> by_cases hj : j < n
    · have outside : k ≠ i ∧ k ≠ j := by omega
      simp [guardedSwap, read, hi, hj, write_pair v hi hj, exchange, outside.1, outside.2]
    all_goals simp [guardedSwap, read, hi, hj]

-- Boundary cases depend on the loop's actual machine-word entry test.
-- In particular, do not replace a wrapped range width by Nat subtraction
-- until the endpoint order has been established.
theorem helper_entry_tests (n run lo hi : UInt64) :
    (n ≤ run → ¬ (if run < n then run else n) < n) ∧
    (n ≤ 1 → (n >>> 1) = 0 ∧ n < 2 ∧ ¬ (1 : UInt64) < n) ∧
    (lo < hi → hi - lo = 1 → lo + 1 = hi ∧ hi - lo ≤ 16) := by
  refine ⟨fun h => ?_, fun h => ?_, fun h diff => ?_⟩
  · simp only [UInt64.le_iff_toNat_le, UInt64.lt_iff_toNat_lt] at *
    split <;> omega
  · rw [UInt64.le_iff_toNat_le, UInt64.toNat_one] at h
    have cases : n = 0 ∨ n = 1 := by
      simp only [← UInt64.toNat_inj, UInt64.toNat_zero, UInt64.toNat_one]
      omega
    rcases cases with rfl | rfl <;> decide
  · rw [diff]
    constructor
    · have d := congrArg UInt64.toNat diff
      rw [UInt64.lt_iff_toNat_lt] at h
      have le : lo ≤ hi := UInt64.le_iff_toNat_le.mpr (by omega)
      rw [UInt64.toNat_sub_of_le _ _ le, UInt64.toNat_one] at d
      apply UInt64.toNat_inj.mp
      have bound := UInt64.toNat_lt hi
      rw [UInt64.toNat_add, UInt64.toNat_one, Nat.mod_eq_of_lt (by omega)]
      omega
    · decide

theorem pivot_readback (n j : Nat) (v : Nat → α) (pivot : α) (h : j < n) :
    read n (write n v j pivot) j = some pivot := by
  simp [read, write, h]

theorem median_frame (n a b c k : Nat) (v : Nat → α) (ab bc again : Bool)
    (ka : k ≠ a) (kb : k ≠ b) (kc : k ≠ c) :
    let first := if ab then guardedSwap n a b v else v
    let second := if bc then guardedSwap n b c first else first
    let final := if bc && again then guardedSwap n a b second else second
    final k = v k := by
  have left (w : Nat → α) := (guarded_exchange n a b w).2 k (Or.inr (Or.inr ⟨ka, kb⟩))
  have right (w : Nat → α) := (guarded_exchange n b c w).2 k (Or.inr (Or.inr ⟨kb, kc⟩))
  cases ab <;> cases bc <;> cases again <;> simp [left, right]

-- The range rule of all in is_sorted short-circuits exactly when an
-- adjacent pair fails. It never reads beyond the slice or subtracts from
-- zero. No transitivity or reflexivity is needed for this local test.
def adjacentTest (cmp : α → α → Ordering) (n : Nat) (view : Nat → α) (i : Nat) : Bool :=
  match read n view i, read n view (predecessor i) with
  | some a, some b => lt cmp a b
  | _, _ => false

def sortedScan (cmp : α → α → Ordering) (n : Nat) (view : Nat → α) (negated : Bool) : Bool :=
  (List.range' 1 (n - 1)).all fun i =>
    let less := adjacentTest cmp n view i
    if negated then !less else less

def AdjacentObservations (negated : Bool) : Prop :=
  ∀ less rest yes no : Bool,
    let suffix := if rest then yes else no
    (if negated then (if less then no else suffix) else (if less then suffix else no)) =
      (if rest then (if less then no else yes) else no)

theorem adjacent_observations (negated : Bool) : AdjacentObservations negated ↔ negated = true := by
  constructor
  · intro obs
    have pair := obs false true true false
    cases negated <;> simp_all
  · rintro rfl less rest yes no
    cases less <;> cases rest <;> rfl

theorem sorted_scan {negated : Bool} (checked : AdjacentObservations negated)
    (cmp : α → α → Ordering) (n : Nat) (view : Nat → α) (fit : n < UInt64.size) :
    sortedScan cmp n view negated = true ↔
      ∀ i, 0 < i → i < n → cmp (view i) (view (i - 1)) ≠ .lt := by
  have polarity := (adjacent_observations negated).mp checked
  subst negated
  have step (i : Nat) (pos : 0 < i) (bound : i < n) :
      adjacentTest cmp n view i = false ↔ cmp (view i) (view (i - 1)) ≠ .lt := by
    simp [adjacentTest, predecessor_in_range pos (by omega : i < UInt64.size), read, bound,
      show i - 1 < n by omega, lt]
  simp only [sortedScan, List.all_eq_true, List.mem_range'_1, ite_true, Bool.not_eq_true']
  constructor
  · intro h i pos bound
    apply (step i pos bound).mp
    apply h
    omega
  · intro h i range
    exact (step i (by omega) (by omega)).mpr (h i (by omega) (by omega))

theorem sorted_singleton_or_empty (cmp : α → α → Ordering) (view : Nat → α) (n : Nat)
    (small : n ≤ 1) : sortedScan cmp n view true = true := by
  simp [sortedScan, Nat.sub_eq_zero_of_le small]

theorem sorted_polarity_mutant :
    let equal := fun (_ _ : Nat) => Ordering.eq
    let pair := fun (_ : Nat) => 0
    sortedScan equal 2 pair true = true ∧ sortedScan equal 2 pair false = false := by decide

-- Encode the full backing slice, including the cells outside the edited
-- range, using the actual word width in the helper contracts.
def FramedOrigins (n lo hi : Nat) (before after : Nat → α) : Prop :=
  ∃ q : List UInt64, q.length = n ∧ q.Nodup ∧
    ∀ i (h : i < q.length), q[i].toNat < n ∧ after i = before q[i].toNat ∧
      (i < lo ∨ hi ≤ i → q[i].toNat = i)

theorem framed_origins {n lo hi : Nat} {before after : Nat → α}
    (word : n < UInt64.size) (fits : hi ≤ n) (perm : Permutes lo hi before after) :
    FramedOrigins n lo hi before after := by
  obtain ⟨p, inj, inside, frame, payload⟩ := perm
  have bound (i : Nat) (h : i < n) : p i < n := by
    by_cases within : lo ≤ i ∧ i < hi
    · exact Nat.lt_of_lt_of_le (inside i within.1 within.2).2 fits
    · rw [frame i (by omega)]
      exact h
  have fitsWord (i : Nat) (h : i < n) : (UInt64.ofNat (p i)).toNat = p i := by
    exact UInt64.toNat_ofNat_of_lt' (Nat.lt_trans (bound i h) word)
  refine ⟨List.ofFn (fun i : Fin n => UInt64.ofNat (p i.val)), by simp, ?_, ?_⟩
  · rw [List.nodup_iff_pairwise_ne, List.pairwise_iff_getElem]
    intro i j hi hj less eq
    have eqNat := congrArg UInt64.toNat eq
    simp only [List.getElem_ofFn, fitsWord i (by simpa using hi), fitsWord j (by simpa using hj)] at eqNat
    exact Nat.ne_of_lt less (inj eqNat)
  · intro i h
    have ok : i < n := by simpa using h
    simp only [List.getElem_ofFn, fitsWord i ok]
    exact ⟨bound i ok, payload i, frame i⟩

theorem quick_range_contract {cmp : α → α → Ordering} (laws : SortRunComposition.Lawful cmp)
    {n lo hi limit : Nat} {view out : Nat → α} (word : n < UInt64.size) (fits : hi ≤ n)
    (run : BudgetedQuickRun cmp (reference cmp) n limit lo hi view out) :
    Ordered (fun a b => cmp a b ≠ .gt) lo hi out ∧ FramedOrigins n lo hi view out := by
  obtain ⟨ordered, perm⟩ := range_contract cmp laws (quick_refines laws word run.forgetBudget)
  exact ⟨ordered, framed_origins word fits perm⟩

theorem partition_contract {cmp : α → α → Ordering} (laws : SortRunComposition.Lawful cmp)
    {n lo hi p : Nat} {pivot : α} {view out : Nat → α} (word : n < UInt64.size)
    (width : lo + 1 < hi) (fits : hi ≤ n) (atPivot : view lo = pivot)
    (run : Returns (reference cmp) n lo (predecessor hi) pivot view lo hi pivot pivot out p) :
    lo ≤ p ∧ p < hi ∧ out p = pivot ∧ FramedOrigins n lo hi view out ∧
    (∀ i, lo ≤ i → i < p → cmp (out i) pivot ≠ .gt) ∧
    (∀ i, p < i → i < hi → cmp pivot (out i) ≠ .gt) := by
  rw [predecessor_in_range (by omega) (by omega)] at run
  have result := partition_refines laws run atPivot (Nat.le_refl _) (by omega)
    (by omega) (Nat.le_refl _) fits word
  obtain ⟨left, right, value, perm, small, large⟩ := IntrosortPartition.partition _ result
    (Nat.le_refl _) (Nat.le_refl _) atPivot (fun _ _ _ => by omega) (fun _ _ _ => by omega)
  exact ⟨left, right, value, framed_origins word fits perm, small, large⟩

-- Sift and median3 only edit via swap_at. Even out-of-range cursors
-- and inconsistent comparison results preserve all original payloads.
def swapTrace (n : Nat) (v : Nat → α) (steps : List (Nat × Nat)) :=
  steps.foldl (fun s pair => guardedSwap n pair.1 pair.2 s) v

theorem swap_trace_permutation (n : Nat) (v : Nat → α) (steps : List (Nat × Nat)) :
    Permutes 0 n v (swapTrace n v steps) := by
  induction steps generalizing v with
  | nil => exact Heap.Permutes.refl _ _ _
  | cons pair steps ih =>
    obtain ⟨i, j⟩ := pair
    apply Permutes.trans _ (ih (guardedSwap n i j v))
    by_cases hi : i < n <;> by_cases hj : j < n
    · simp only [guardedSwap, read, ite_eq_left hi, ite_eq_left hj, write_pair v hi hj]
      exact exchange_permutes v ⟨Nat.zero_le _, hi⟩ ⟨Nat.zero_le _, hj⟩
    all_goals simpa [guardedSwap, read, hi, hj] using Heap.Permutes.refl 0 n v

theorem swap_trace_origins {α : Type} (n : Nat) (v : Nat → α) (steps : List (Nat × Nat))
    (word : n < UInt64.size) : FramedOrigins n 0 n v (swapTrace n v steps) :=
  framed_origins word (Nat.le_refl _) (swap_trace_permutation n v steps)

end Vesper.SortPartitionSource
