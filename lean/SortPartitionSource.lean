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

end Vesper.SortPartitionSource
