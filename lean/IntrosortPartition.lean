import SortRunComposition

namespace Vesper.IntrosortPartition

variable {α : Type} (le : α → α → Prop)

def exchange (a b k : Nat) : Nat :=
  if k = a then b else if k = b then a else k

theorem exchange_left (a b : Nat) : exchange a b a = b := by simp [exchange]

theorem exchange_right (a b : Nat) : exchange a b b = a := by
  by_cases h : b = a <;> simp [exchange, h]

theorem exchange_involutive (a b k : Nat) : exchange a b (exchange a b k) = k := by
  by_cases ha : k = a
  · subst k
    rw [exchange_left, exchange_right]
  by_cases hb : k = b
  · subst k
    rw [exchange_right, exchange_left]
  simp [exchange, ha, hb]

-- A view permutation preserves the origin of each payload, including
-- distinct payloads that compare equal. Index renaming frames the slice.
def Permutes (lo hi : Nat) (before after : Nat → α) : Prop :=
  ∃ p : Nat → Nat, Function.Injective p ∧
    (∀ k, lo ≤ k → k < hi → lo ≤ p k ∧ p k < hi) ∧
    (∀ k, k < lo ∨ hi ≤ k → p k = k) ∧
    (∀ k, after k = before (p k))

theorem exchange_permutes (before : Nat → α) {lo hi a b : Nat}
    (ha : lo ≤ a ∧ a < hi) (hb : lo ≤ b ∧ b < hi) :
    Permutes lo hi before (before ∘ exchange a b) := by
  refine ⟨exchange a b, ?_, ?_, ?_, fun _ => rfl⟩
  · intro i j h
    simpa only [exchange_involutive] using congrArg (exchange a b) h
  · intro k hk hk'
    unfold exchange
    split
    · exact hb
    split
    · exact ha
    · exact ⟨hk, hk'⟩
  · intro k h
    have ka : k ≠ a := by omega
    have kb : k ≠ b := by omega
    simp [exchange, ka, kb]

theorem Permutes.trans {lo hi : Nat} {a b c : Nat → α}
    (ab : Permutes lo hi a b) (bc : Permutes lo hi b c) : Permutes lo hi a c := by
  rcases ab with ⟨p, hp, pb, pf, hv⟩
  rcases bc with ⟨q, hq, qb, qf, hw⟩
  refine ⟨p ∘ q, fun _ _ h => hq (hp h), ?_, ?_, ?_⟩
  · intro k l r
    exact pb _ (qb k l r).1 (qb k l r).2
  · intro k h
    change p (q k) = k
    rw [qf k h, pf k h]
  · intro k
    rw [hw, hv]
    rfl

theorem Permutes.widen {lo hi first last : Nat} {a b : Nat → α}
    (h : Permutes first last a b) (l : lo ≤ first) (r : last ≤ hi) :
    Permutes lo hi a b := by
  rcases h with ⟨p, injective, inside, outside, observe⟩
  refine ⟨p, injective, ?_, ?_, observe⟩
  · intro i il ir
    by_cases h : first ≤ i ∧ i < last
    · have := inside i h.1 h.2
      omega
    · rw [outside i (by omega)]
      exact ⟨il, ir⟩
  · intro i h
    exact outside i (by omega)

theorem Permutes.frame {lo hi : Nat} {a b : Nat → α}
    (h : Permutes lo hi a b) (i : Nat) (outside : i < lo ∨ hi ≤ i) :
    b i = a i := by
  obtain ⟨p, _, _, fixed, payload⟩ := h
  rw [payload, fixed i outside]

-- Each left advance skips a strictly smaller value. At the last element
-- the bound stops the scan before its read.
inductive LeftScan (view : Nat → α) (pivot : α) (last : Nat) : Nat → Nat → Prop
  | bound : last = i + 1 → LeftScan view pivot last i (i + 1)
  | stop : i + 1 < last → le pivot (view (i + 1)) → LeftScan view pivot last i (i + 1)
  | next : i + 1 < last → le (view (i + 1)) pivot →
      LeftScan view pivot last (i + 1) k → LeftScan view pivot last i k

-- Each right advance skips a strictly greater value. The pivot stays at
-- lo throughout all scans and provides the lower bound.
inductive RightScan (view : Nat → α) (pivot : α) (lo : Nat) : Nat → Nat → Prop
  | stop : lo ≤ j → le (view j) pivot → RightScan view pivot lo (j + 1) j
  | next : lo < j → le pivot (view j) →
      RightScan view pivot lo j k → RightScan view pivot lo (j + 1) k

theorem left_facts {view : Nat → α} {pivot : α} {last i a : Nat}
    (scan : LeftScan le view pivot last i a) :
    i < a ∧ a ≤ last ∧ (a < last → le pivot (view a)) ∧
    ∀ k, i < k → k < a → le (view k) pivot := by
  induction scan with
  | bound h => exact ⟨by omega, by omega, by omega, fun k hk hka => by omega⟩
  | stop h hv => exact ⟨by omega, by omega, fun _ => hv, fun k hk hka => by omega⟩
  | @next i a h hv _ ih =>
    refine ⟨by omega, ih.2.1, ih.2.2.1, ?_⟩
    intro k hk hka
    by_cases eq : k = i + 1
    · simpa [eq] using hv
    · exact ih.2.2.2 k (by omega) hka

theorem right_facts {view : Nat → α} {pivot : α} {lo j b : Nat}
    (scan : RightScan le view pivot lo j b) :
    lo ≤ b ∧ b < j ∧ le (view b) pivot ∧
    ∀ k, b < k → k < j → le pivot (view k) := by
  induction scan with
  | stop h hv => exact ⟨h, by omega, hv, fun k hbk hkj => by omega⟩
  | @next j b h hv _ ih =>
    refine ⟨ih.1, by omega, ih.2.2.1, ?_⟩
    intro k hbk hkj
    by_cases eq : k = j
    · simpa [eq] using hv
    · exact ih.2.2.2 k hbk (by omega)

private theorem left_stops {view : Nat → α} {pivot : α} {last i : Nat}
    (total : ∀ a b, le a b ∨ le b a) (h : i < last) :
    ∃ a, LeftScan le view pivot last i a := by
  classical
  by_cases z : i + 1 = last
  · exact ⟨i + 1, .bound z.symm⟩
  by_cases stop : le pivot (view (i + 1))
  · exact ⟨i + 1, .stop (by omega) stop⟩
  · obtain ⟨a, run⟩ := left_stops total (i := i + 1) (last := last) (view := view) (pivot := pivot) (by omega)
    exact ⟨a, .next (by omega) ((total (view (i + 1)) pivot).resolve_right stop) run⟩
termination_by last - i

private theorem right_stops {view : Nat → α} {pivot : α} {lo j : Nat}
    (total : ∀ a b, le a b ∨ le b a) (atPivot : le (view lo) pivot) (h : lo < j) :
    ∃ b, RightScan le view pivot lo j b := by
  classical
  cases j with
  | zero => omega
  | succ k =>
    by_cases stop : le (view k) pivot
    · exact ⟨k, .stop (by omega) stop⟩
    have low : lo < k := by
      by_cases z : k = lo
      · exact False.elim (stop (by simpa [z] using atPivot))
      · omega
    obtain ⟨b, run⟩ := right_stops total atPivot low
    exact ⟨b, .next low ((total (view k) pivot).resolve_left stop) run⟩
termination_by j

inductive Returns (lo hi : Nat) (pivot : α) :
    (Nat → α) → Nat → Nat → (Nat → α) → Nat → Prop
  | stop : LeftScan le view pivot (hi - 1) i a → RightScan le view pivot lo j b →
      b ≤ a → Returns lo hi pivot view i j (view ∘ exchange lo b) b
  | next : LeftScan le view pivot (hi - 1) i a → RightScan le view pivot lo j b →
      a < b → Returns lo hi pivot (view ∘ exchange a b) a b out p →
      Returns lo hi pivot view i j out p

theorem partition_terminates {lo hi i j : Nat} {pivot : α} {view : Nat → α}
    (total : ∀ a b, le a b ∨ le b a)
    (atPivot : le (view lo) pivot)
    (low : lo ≤ i) (cursor : i < hi - 1) (right : lo < j) (high : j ≤ hi) :
    ∃ out p, Returns le lo hi pivot view i j out p := by
  obtain ⟨a, leftScan⟩ := left_stops le total (view := view) (pivot := pivot) cursor
  obtain ⟨b, rightScan⟩ := right_stops le total atPivot right
  have leftFacts := left_facts le leftScan
  have rightFacts := right_facts le rightScan
  by_cases isCrossed : b ≤ a
  · exact ⟨view ∘ exchange lo b, b, .stop leftScan rightScan isCrossed⟩
  have samePivot : exchange a b lo = lo := by
    have alo : lo ≠ a := by omega
    have blo : lo ≠ b := by omega
    simp [exchange, alo, blo]
  obtain ⟨out, p, run⟩ := partition_terminates total
    (view := view ∘ exchange a b) (lo := lo) (hi := hi) (i := a) (j := b)
    (by simpa [samePivot] using atPivot) (by omega) (by omega) (by omega) (by omega)
  exact ⟨out, p, .next leftScan rightScan (by omega) run⟩
termination_by j

theorem partition {lo hi i j p : Nat} {pivot : α} {view out : Nat → α}
    (run : Returns le lo hi pivot view i j out p)
    (low : lo ≤ i) (high : j ≤ hi) (atPivot : view lo = pivot)
    (before : ∀ k, lo < k → k ≤ i → le (view k) pivot)
    (after : ∀ k, j ≤ k → k < hi → le pivot (view k)) :
    lo ≤ p ∧ p < hi ∧ out p = pivot ∧ Permutes lo hi view out ∧
    (∀ k, lo ≤ k → k < p → le (out k) pivot) ∧
    (∀ k, p < k → k < hi → le pivot (out k)) := by
  induction run with
  | @stop view i a j b left right crosses =>
    obtain ⟨ia, aHi, _, l⟩ := left_facts le left
    obtain ⟨bLo, bj, bp, r⟩ := right_facts le right
    have bHi : b < hi := by omega
    refine ⟨bLo, bHi, ?_, exchange_permutes view (⟨by omega, by omega⟩) ⟨bLo, bHi⟩, ?_, ?_⟩
    · simpa only [Function.comp_apply, exchange_right] using atPivot
    · intro k kl kb
      change le (view (exchange lo b k)) pivot
      have hkb : k ≠ b := by omega
      by_cases e : k = lo
      · simpa [e, exchange_left] using bp
      simp only [exchange, e, hkb, ite_false]
      by_cases ki : k ≤ i
      · exact before k (by omega) ki
      · exact l k (by omega) (by omega)
    · intro k kb kh
      have e : exchange lo b k = k := by
        have e₁ : k ≠ lo := by omega
        have e₂ : k ≠ b := by omega
        simp [exchange, e₁, e₂]
      change le pivot (view (exchange lo b k))
      rw [e]
      by_cases kj : j ≤ k
      · exact after k kj kh
      · exact r k kb (by omega)
  | @next view i a j b out p left right ordered _ ih =>
    obtain ⟨ia, aHi, ap, l⟩ := left_facts le left
    obtain ⟨bLo, bj, bp, r⟩ := right_facts le right
    have alo : lo < a := by omega
    have bh : b < hi := by omega
    have unchanged : ∀ k, k ≠ a → k ≠ b → exchange a b k = k := by
      intro k e₁ e₂
      simp [exchange, e₁, e₂]
    obtain ⟨pLo, pHi, pAt, perm, hleft, hright⟩ :=
      ih (by omega) (by omega) (by
        simpa [unchanged lo (by omega) (by omega)] using atPivot) (by
        intro k klo ka
        change le (view (exchange a b k)) pivot
        by_cases e : k = a
        · simpa [e, exchange_left] using bp
        rw [unchanged k e (by omega)]
        by_cases ki : k ≤ i
        · exact before k klo ki
        · exact l k (by omega) (by omega)) (by
        intro k bk kh
        change le pivot (view (exchange a b k))
        by_cases e : k = b
        · simpa [e, exchange_right] using ap (by omega)
        rw [unchanged k (by omega) e]
        by_cases kj : j ≤ k
        · exact after k kj kh
        · exact r k (by omega) (by omega))
    exact ⟨pLo, pHi, pAt, (exchange_permutes view ⟨by omega, by omega⟩ ⟨bLo, bh⟩).trans perm,
      hleft, hright⟩

def Ordered (lo hi : Nat) (view : Nat → α) : Prop :=
  ∀ i j, lo ≤ i → i < j → j < hi → le (view i) (view j)

private theorem ordered_join {lo hi p : Nat} {out : Nat → α}
    (trans : ∀ a b c, le a b → le b c → le a c)
    (below : ∀ i, lo ≤ i → i < p → le (out i) (out p))
    (above : ∀ j, p < j → j < hi → le (out p) (out j))
    (leftOrder : Ordered le lo p out) (rightOrder : Ordered le (p + 1) hi out) :
    Ordered le lo hi out := by
  intro i j il ij jh
  by_cases jp : j < p
  · exact leftOrder i j il ij jp
  by_cases pi : p < i
  · exact rightOrder i j (by omega) ij jh
  by_cases je : j = p
  · subst j
    exact below i il ij
  by_cases ie : i = p
  · subst i
    exact above j ij jh
  exact trans _ _ _ (below i il (by omega)) (above j (by omega) jh)

private theorem frame_order {lo hi first last : Nat} {before out : Nat → α}
    (h : Permutes first last before out) (ordered : Ordered le lo hi before)
    (outside : ∀ k, lo ≤ k → k < hi → k < first ∨ last ≤ k) :
    Ordered le lo hi out := by
  intro i j l ij r
  rw [h.frame i (outside i l (by omega)), h.frame j (outside j (by omega) r)]
  exact ordered i j l ij r

-- Sorting one side cannot invalidate the pivot bounds established by the
-- partition, because it renames only positions from that side.
theorem join {lo hi p : Nat} {before leftDone out : Nat → α}
    (trans : ∀ a b c, le a b → le b c → le a c)
    (pLo : lo ≤ p) (pHi : p < hi)
    (lower : ∀ i, lo ≤ i → i < p → le (before i) (before p))
    (upper : ∀ j, p < j → j < hi → le (before p) (before j))
    (leftPerm : Permutes lo p before leftDone)
    (leftOrder : Ordered le lo p leftDone)
    (rightPerm : Permutes (p + 1) hi leftDone out)
    (rightOrder : Ordered le (p + 1) hi out) :
    Ordered le lo hi out ∧ Permutes lo hi before out := by
  have mid := (rightPerm.frame p (Or.inl (by omega))).trans
    (leftPerm.frame p (Or.inr (Nat.le_refl _)))
  have below : ∀ i, lo ≤ i → i < p → le (out i) (out p) := by
    intro i il ip
    have same := rightPerm.frame i (Or.inl (by omega))
    obtain ⟨map, _, inside, _, payload⟩ := leftPerm
    rw [mid, same, payload]
    exact lower _ (inside i il ip).1 (inside i il ip).2
  have above : ∀ j, p < j → j < hi → le (out p) (out j) := by
    intro j jp jh
    obtain ⟨map, _, inside, _, payload⟩ := rightPerm
    have range := inside j (by omega) jh
    rw [mid, payload, leftPerm.frame (map j) (Or.inr (by omega))]
    exact upper _ (by omega) range.2
  exact ⟨ordered_join le trans below above (frame_order le rightPerm leftOrder (by
      intro k _ h; exact Or.inl (by omega))) rightOrder,
    (leftPerm.widen (Nat.le_refl _) (by omega)).trans (rightPerm.widen (by omega) (Nat.le_refl _))⟩

theorem join_reverse {lo hi p : Nat} {before rightDone out : Nat → α}
    (trans : ∀ a b c, le a b → le b c → le a c)
    (pLo : lo ≤ p) (pHi : p < hi)
    (lower : ∀ i, lo ≤ i → i < p → le (before i) (before p))
    (upper : ∀ j, p < j → j < hi → le (before p) (before j))
    (rightPerm : Permutes (p + 1) hi before rightDone)
    (rightOrder : Ordered le (p + 1) hi rightDone)
    (leftPerm : Permutes lo p rightDone out)
    (leftOrder : Ordered le lo p out) :
    Ordered le lo hi out ∧ Permutes lo hi before out := by
  have mid := (leftPerm.frame p (Or.inr (Nat.le_refl _))).trans
    (rightPerm.frame p (Or.inl (by omega)))
  have below : ∀ i, lo ≤ i → i < p → le (out i) (out p) := by
    intro i il ip
    obtain ⟨map, _, inside, _, payload⟩ := leftPerm
    have range := inside i il ip
    rw [mid, payload, rightPerm.frame (map i) (Or.inl (by omega))]
    exact lower _ range.1 range.2
  have above : ∀ j, p < j → j < hi → le (out p) (out j) := by
    intro j jp jh
    have same := leftPerm.frame j (Or.inr (by omega))
    obtain ⟨map, _, inside, _, payload⟩ := rightPerm
    have range := inside j (by omega) jh
    rw [mid, same, payload]
    exact upper _ (by omega) range.2
  exact ⟨ordered_join le trans below above leftOrder (frame_order le leftPerm rightOrder (by
      intro k l _; exact Or.inr (by omega))),
    (rightPerm.widen (by omega) (Nat.le_refl _)).trans (leftPerm.widen (Nat.le_refl _) (by omega))⟩

-- The short-range insertion and exhausted-depth heap cases are abstract
-- actions. The recursive path runs median selection followed by a pivot
-- exchange and partition. Smaller-side recursion merely selects an order
-- for administering the two framed subrange operations.
inductive QuickReturns
    (insertion heap : Nat → Nat → (Nat → α) → (Nat → α) → Prop) :
    Nat → Nat → (Nat → α) → (Nat → α) → Prop
  | short : insertion lo hi view out → QuickReturns insertion heap lo hi view out
  | exhausted : heap lo hi view out → QuickReturns insertion heap lo hi view out
  | leftFirst : Permutes lo hi view prepared → prepared lo = pivot →
      Returns le lo hi pivot prepared lo hi split p →
      QuickReturns insertion heap lo p split leftDone →
      QuickReturns insertion heap (p + 1) hi leftDone out →
      QuickReturns insertion heap lo hi view out
  | rightFirst : Permutes lo hi view prepared → prepared lo = pivot →
      Returns le lo hi pivot prepared lo hi split p →
      QuickReturns insertion heap (p + 1) hi split rightDone →
      QuickReturns insertion heap lo p rightDone out →
      QuickReturns insertion heap lo hi view out

theorem quick_correct {insertion heap : Nat → Nat → (Nat → α) → (Nat → α) → Prop}
    (trans : ∀ a b c, le a b → le b c → le a c)
    (insertionCorrect : ∀ lo hi a b, insertion lo hi a b →
      Ordered le lo hi b ∧ Permutes lo hi a b)
    (heapCorrect : ∀ lo hi a b, heap lo hi a b →
      Ordered le lo hi b ∧ Permutes lo hi a b)
    {lo hi view out} (run : QuickReturns le insertion heap lo hi view out) :
    Ordered le lo hi out ∧ Permutes lo hi view out := by
  induction run with
  | short h => exact insertionCorrect _ _ _ _ h
  | exhausted h => exact heapCorrect _ _ _ _ h
  | leftFirst prepare head scan _ _ left right =>
    obtain ⟨l, h, pivot, part, lower, upper⟩ :=
      partition le scan (Nat.le_refl _) (Nat.le_refl _) head (by omega) (by omega)
    rw [← pivot] at lower upper
    obtain ⟨ordered, perm⟩ := join le trans l h lower upper left.2 left.1 right.2 right.1
    exact ⟨ordered, prepare.trans (part.trans perm)⟩
  | rightFirst prepare head scan _ _ right left =>
    obtain ⟨l, h, pivot, part, lower, upper⟩ :=
      partition le scan (Nat.le_refl _) (Nat.le_refl _) head (by omega) (by omega)
    rw [← pivot] at lower upper
    obtain ⟨ordered, perm⟩ := join_reverse le trans l h lower upper right.2 right.1 left.2 left.1
    exact ⟨ordered, prepare.trans (part.trans perm)⟩

namespace Heap

def Child (n parent child : Nat) : Prop :=
  child < n ∧ (child = 2 * parent + 1 ∨ child = 2 * parent + 2)

theorem child_words (root n : UInt64) (interior : root.toNat < n.toNat / 2) :
    (root * 2 + 1).toNat = 2 * root.toNat + 1 ∧
    (root * 2 + 1 + 1).toNat = 2 * root.toNat + 2 ∧ 2 * root.toNat + 1 < n.toNat := by
  have word := n.toNat_lt
  simp only [UInt64.toNat_add, UInt64.toNat_mul, UInt64.toNat_ofNat, Nat.reducePow, Nat.reduceMod]
  simp (disch := omega) only [Nat.mod_eq_of_lt]
  omega

theorem offset_word (lo hi offset : UInt64) (inRange : offset.toNat < hi.toNat - lo.toNat) :
    (lo + offset).toNat = lo.toNat + offset.toNat ∧ (lo + offset).toNat < hi.toNat := by
  have inBound : lo.toNat + offset.toNat < hi.toNat := by omega
  rw [UInt64.toNat_add, Nat.mod_eq_of_lt (Nat.lt_trans inBound hi.toNat_lt)]
  exact ⟨rfl, inBound⟩

def OrderedFrom (floor n : Nat) (view : Nat → α) : Prop :=
  ∀ p c, floor ≤ p → Child n p c → le (view c) (view p)

-- The only possibly unordered edges leave root. The extra bound ensures
-- that promoting either of root's children cannot break its incoming edge.
def Defect (floor n root : Nat) (view : Nat → α) : Prop :=
  (∀ p c, floor ≤ p → p ≠ root → Child n p c → le (view c) (view p)) ∧
  (∀ p c, floor ≤ p → Child n p root → Child n root c → le (view c) (view p))

theorem initial_defect {floor n : Nat} {view : Nat → α}
    (h : OrderedFrom le (floor + 1) n view) : Defect le floor n floor view := by
  refine ⟨fun p c pf ne edge => h p c (by omega) edge, ?_⟩
  intro p c pf parent _
  rcases parent.2 with h | h <;> omega

theorem stop {floor n root : Nat} {view : Nat → α}
    (fault : Defect le floor n root view)
    (ordered : ∀ c, Child n root c → le (view c) (view root)) :
    OrderedFrom le floor n view := by
  intro p c pf edge
  by_cases h : p = root
  · subst p
    exact ordered c edge
  · exact fault.1 p c pf h edge

theorem promote {floor n root child : Nat} {view : Nat → α}
    (floorBound : floor ≤ root) (edge : Child n root child)
    (fault : Defect le floor n root view)
    (movesUp : le (view root) (view child))
    (greatest : ∀ c, Child n root c → le (view c) (view child)) :
    Defect le floor n child (view ∘ exchange root child) := by
  have rc : root < child := by rcases edge.2 with h | h <;> omega
  have untouched : ∀ i, i ≠ root → i ≠ child → exchange root child i = i := by
    intro i nr nc
    simp [exchange, nr, nc]
  have unique : ∀ p, Child n p child → p = root := by
    intro p ep
    rcases ep.2 with h | h <;> rcases edge.2 with h' | h' <;> omega
  refine ⟨?_, ?_⟩
  · intro p c pf pNe e
    change le (view (exchange root child c)) (view (exchange root child p))
    by_cases pIsRoot : p = root
    · subst p
      rw [exchange_left]
      by_cases cIsChild : c = child
      · subst c
        simpa only [exchange_right] using movesUp
      have cNeRoot : c ≠ root := by rcases e.2 with h | h <;> omega
      rw [untouched c cNeRoot cIsChild]
      exact greatest c e
    by_cases cIsRoot : c = root
    · subst c
      rw [exchange_left, untouched p pIsRoot pNe]
      exact fault.2 p child pf e edge
    have cNeChild : c ≠ child := by
      intro h
      subst c
      exact pIsRoot (unique p e)
    rw [untouched p pIsRoot pNe, untouched c cIsRoot cNeChild]
    exact fault.1 p c pf pIsRoot e
  · intro p c _ e below
    have pr := unique p e
    subst p
    have cLarge : child < c := by rcases below.2 with h | h <;> omega
    change le (view (exchange root child c)) (view (exchange root child root))
    rw [untouched c (by omega) (by omega), exchange_left]
    exact fault.1 child c (by omega) (by omega) below

inductive SiftRun (n : Nat) : Nat → (Nat → α) → (Nat → α) → Prop
  | stop : (∀ c, Child n root c → le (view c) (view root)) → SiftRun n root view view
  | next : Child n root child → le (view root) (view child) →
      (∀ c, Child n root c → le (view c) (view child)) →
      SiftRun n child (view ∘ exchange root child) out → SiftRun n root view out

theorem Permutes.refl (lo hi : Nat) (view : Nat → α) : Permutes lo hi view view :=
  ⟨id, fun _ _ h => h, fun _ l r => ⟨l, r⟩, fun _ _ => rfl, fun _ => rfl⟩

theorem sift {floor n root : Nat} {view out : Nat → α}
    (run : SiftRun le n root view out)
    (rootFloor : floor ≤ root) (rootBound : root < n) (bad : Defect le floor n root view) :
    OrderedFrom le floor n out ∧ Permutes 0 n view out := by
  induction run with
  | stop h => exact ⟨stop le bad h, Permutes.refl _ _ _⟩
  | @next root child view out edge movesUp greatest _ ih =>
    have higher : root < child := by rcases edge.2 with h | h <;> omega
    obtain ⟨heap, perm⟩ := ih (by omega) edge.1 (promote le rootFloor edge bad movesUp greatest)
    exact ⟨heap, (exchange_permutes _ ⟨Nat.zero_le _, rootBound⟩ ⟨Nat.zero_le _, edge.1⟩).trans perm⟩

inductive BuildRun (n : Nat) : Nat → (Nat → α) → (Nat → α) → Prop
  | done : BuildRun n 0 view view
  | next : SiftRun le n i view next → BuildRun n i next out → BuildRun n (i + 1) view out

theorem build {n i : Nat} {view out : Nat → α} (run : BuildRun le n i view out)
    (bound : i ≤ n) (heap : OrderedFrom le i n view) :
    OrderedFrom le 0 n out ∧ Permutes 0 n view out := by
  induction run with
  | done => exact ⟨heap, Permutes.refl _ _ _⟩
  | next sifted _ ih =>
    obtain ⟨fixed, writes⟩ := sift le sifted (Nat.le_refl _) (by omega) (initial_defect le heap)
    obtain ⟨ordered, perm⟩ := ih (by omega) fixed
    exact ⟨ordered, writes.trans perm⟩

theorem initial_heap (n : Nat) (view : Nat → α) : OrderedFrom le (n / 2) n view := by
  intro p c lower edge
  rcases edge.2 with h | h <;> have := edge.1 <;> omega

private theorem root_max {n j : Nat} {view : Nat → α} (h : j < n)
    (refl : ∀ a, le a a) (trans : ∀ a b c, le a b → le b c → le a c)
    (heap : OrderedFrom le 0 n view) : le (view j) (view 0) := by
  by_cases eq : j = 0
  · simpa [eq] using refl (view 0)
  let p := (j - 1) / 2
  have edge : Child n p j := ⟨h, by omega⟩
  have smaller : p < j := by omega
  exact trans _ _ _ (heap p j (Nat.zero_le _) edge) (root_max (by omega) refl trans heap)
termination_by j

inductive DrainRun : Nat → (Nat → α) → (Nat → α) → Prop
  | done : n < 2 → DrainRun n view view
  | next : 0 < last → SiftRun le last 0 (view ∘ exchange 0 last) repaired →
      DrainRun last repaired out → DrainRun (last + 1) view out

theorem drain {n hi : Nat} {view out : Nat → α} (run : DrainRun le n view out)
    (refl : ∀ a, le a a) (trans : ∀ a b c, le a b → le b c → le a c)
    (endBound : n ≤ hi) (heap : OrderedFrom le 0 n view)
    (tail : Ordered le n hi view)
    (below : ∀ i j, i < n → n ≤ j → j < hi → le (view i) (view j)) :
    Ordered le 0 hi out ∧ Permutes 0 hi view out := by
  induction run with
  | @done n view small =>
    exact ⟨fun i j _ ij jh =>
      if hp : i < n then below i j hp (by omega) jh else tail i j (by omega) ij jh,
      Permutes.refl _ _ _⟩
  | @next last view repaired out positive sifted _ ih =>
    let moved := view ∘ exchange 0 last
    have movedHeap : OrderedFrom le 1 last moved := by
      intro p c floor edge
      have order := heap p c (Nat.zero_le _) ⟨by have := edge.1; omega, edge.2⟩
      have cLarge : p < c := by rcases edge.2 with h | h <;> omega
      have pNZ : p ≠ 0 := by omega
      have cNZ : c ≠ 0 := by omega
      have pLast : p ≠ last := by have := edge.1; omega
      have cLast : c ≠ last := by have := edge.1; omega
      simpa [moved, exchange, pNZ, cNZ, pLast, cLast] using order
    obtain ⟨repairedHeap, perm⟩ := sift le sifted (Nat.zero_le _) positive (initial_defect le movedHeap)
    have repairedTail : Ordered le last hi repaired := by
      intro i j il ij jr
      rw [perm.frame i (Or.inr il), perm.frame j (Or.inr (by omega))]
      change le (view (exchange 0 last i)) (view (exchange 0 last j))
      have jNZ : j ≠ 0 := by omega
      have jLast : j ≠ last := by omega
      by_cases ilast : i = last
      · subst i
        rw [exchange_right]
        exact (by simpa [exchange, jNZ, jLast] using below 0 j (by omega) (by omega) jr)
      · have iNZ : i ≠ 0 := by omega
        simpa [exchange, iNZ, ilast, jNZ, jLast] using tail i j (by omega) ij jr
    have newBelow : ∀ i j, i < last → last ≤ j → j < hi → le (repaired i) (repaired j) := by
      intro i j il jl jr
      have same := perm.frame j (Or.inr jl)
      obtain ⟨p, _, inside, _, payload⟩ := perm
      have k := inside i (Nat.zero_le _) il
      have kj : exchange 0 last (p i) < last + 1 := by
        unfold exchange
        split <;> (try split) <;> omega
      rw [same, payload i]
      change le (view (exchange 0 last (p i))) (view (exchange 0 last j))
      by_cases eq : j = last
      · subst j
        rw [exchange_right]
        exact root_max le kj refl trans heap
      · have nz : j ≠ 0 := by omega
        simpa [exchange, nz, eq] using below _ j kj (by omega) jr
    obtain ⟨ordered, tailPerm⟩ := ih (by omega) repairedHeap repairedTail newBelow
    have movedPerm := (exchange_permutes view (a := 0) (b := last) (lo := 0) (hi := hi)
      ⟨Nat.zero_le _, by omega⟩ ⟨Nat.zero_le _, by omega⟩)
    exact ⟨ordered, movedPerm.trans ((perm.widen (Nat.le_refl _) (by omega)).trans tailPerm)⟩

theorem heapsort {n : Nat} {view heapView out : Nat → α}
    (refl : ∀ a, le a a) (trans : ∀ a b c, le a b → le b c → le a c)
    (built : BuildRun le n (n / 2) view heapView) (drained : DrainRun le n heapView out) :
    Ordered le 0 n out ∧ Permutes 0 n view out := by
  obtain ⟨h, p⟩ := build le built (by omega) (initial_heap le n view)
  obtain ⟨ordered, perm⟩ := drain le drained refl trans (Nat.le_refl _) h (by
    intro i j il ij jh; omega) (by intro i j il jl jh; omega)
  exact ⟨ordered, p.trans perm⟩

theorem range {lo hi : Nat} {view out : Nat → α}
    (ordered : Ordered le 0 (hi - lo) (fun i => out (lo + i)))
    (perm : Permutes 0 (hi - lo) (fun i => view (lo + i)) (fun i => out (lo + i)))
    (frame : ∀ k, k < lo ∨ hi ≤ k → out k = view k) :
    Ordered le lo hi out ∧ Permutes lo hi view out := by
  obtain ⟨p, injective, inside, _, payload⟩ := perm
  let lift := fun k => if lo ≤ k ∧ k < hi then lo + p (k - lo) else k
  have hInside : ∀ k, lo ≤ k → k < hi → lo ≤ lift k ∧ lift k < hi := by
    intro k kl kr
    have b := (inside (k - lo) (Nat.zero_le _) (by omega)).2
    simpa [lift, kl, kr] using (show lo ≤ lo + p (k - lo) ∧ lo + p (k - lo) < hi by omega)
  have hOutside : ∀ k, k < lo ∨ hi ≤ k → lift k = k := by
    intro k h
    have neg : ¬ (lo ≤ k ∧ k < hi) := by omega
    simp [lift, neg]
  refine ⟨?_, lift, ?_, hInside, hOutside, ?_⟩
  · intro i j il ij jr
    have ai : lo + (i - lo) = i := by omega
    have aj : lo + (j - lo) = j := by omega
    simpa only [ai, aj] using ordered (i - lo) (j - lo) (Nat.zero_le _) (by omega) (by omega)
  · intro i j eq
    by_cases ilr : lo ≤ i ∧ i < hi <;> by_cases jlr : lo ≤ j ∧ j < hi
    · have h := injective (by simpa [lift, ilr, jlr] using eq)
      omega
    · have hr := hInside i ilr.1 ilr.2
      rw [hOutside j (by omega)] at eq
      omega
    · have hr := hInside j jlr.1 jlr.2
      rw [hOutside i (by omega)] at eq
      omega
    · simpa [lift, ilr, jlr] using eq
  · intro k
    by_cases h : lo ≤ k ∧ k < hi
    · have addr : lo + (k - lo) = k := by omega
      simpa [lift, h, addr] using payload (k - lo)
    · rw [hOutside k (by omega)]
      exact frame k (by omega)

end Heap

-- A slice view is only read on [lo, hi). Tracking the unchanged frame
-- lets both recursive orders compose their edits on one backing buffer.
private def readRange (lo hi : Nat) (view : Nat → α) : List α :=
  List.ofFn (fun i : Fin (hi - lo) => view (lo + i.val))

def InsertionReturn (cmp : α → α → Ordering) (lo hi : Nat) (before after : Nat → α) : Prop :=
  readRange lo hi after = SortRunComposition.insertRun cmp (readRange lo hi before) ∧
  ∀ k, k < lo ∨ hi ≤ k → after k = before k

theorem insertion_return_correct (cmp : α → α → Ordering)
    (laws : SortRunComposition.Lawful cmp) {lo hi : Nat} {before after : Nat → α}
    (step : InsertionReturn cmp lo hi before after) :
    Ordered (fun a b => cmp a b ≠ .gt) lo hi after ∧ Permutes lo hi before after := by
  obtain ⟨result, frame⟩ := step
  have spec := SortRunComposition.stable_contract cmp laws
    (SortRunComposition.insert_run_spec cmp laws (readRange lo hi before))
  rw [← result] at spec
  obtain ⟨sorted, p, plen, _, distinct, payload, _⟩ := spec
  simp only [readRange, List.length_ofFn] at plen
  let index (i : Nat) := if h : i < p.length then p[i] else i
  have bounds (i : Nat) (h : i < hi - lo) : index i < hi - lo := by
    have hp : i < p.length := by omega
    simpa [index, hp, readRange] using (payload i hp).choose
  apply Heap.range _ _ _ frame
  · intro i j _ less bound
    simpa [readRange] using sorted i j (by simp [readRange]; omega)
      (by simpa [readRange] using bound) less
  · refine ⟨index, ?_, fun i _ h => ⟨Nat.zero_le _, bounds i h⟩, ?_, ?_⟩
    · intro i j eq
      by_cases a : i < p.length <;> by_cases b : j < p.length
      · exact distinct.getElem_inj.mp (by simpa [index, a, b] using eq)
      · have := bounds i (by omega)
        rw [show index j = j by simp [index, b]] at eq
        omega
      · have := bounds j (by omega)
        rw [show index i = i by simp [index, a]] at eq
        omega
      · simpa [index, a, b] using eq
    · intro k outside
      simp [index, show ¬ k < p.length by omega]
    · intro i
      by_cases h : i < p.length
      · obtain ⟨_, v⟩ := payload i h
        simpa [readRange, index, h] using v
      · simpa [index, h] using frame (lo + i) (Or.inr (by omega))

-- The heap branch now consumes its two concrete loop traces. It cannot
-- assume the sortedness or permutation postcondition as a callback.
def HeapReturn (lo hi : Nat) (before after : Nat → α) : Prop :=
  let n := hi - lo
  (∃ built, Heap.BuildRun le n (n / 2) (fun i => before (lo + i)) built ∧
    Heap.DrainRun le n built (fun i => after (lo + i))) ∧
  ∀ k, k < lo ∨ hi ≤ k → after k = before k

-- The public body's n < 2 return leaves s unchanged. The other branch
-- invokes quick over exactly [0,n) with the concrete fallback actions.
inductive SortReturn (cmp : α → α → Ordering) : Nat → (Nat → α) → (Nat → α) → Prop
  | trivial : n < 2 → SortReturn cmp n view view
  | quick : 2 ≤ n → QuickReturns (fun a b => cmp a b ≠ .gt)
      (InsertionReturn cmp) (HeapReturn (fun a b => cmp a b ≠ .gt)) 0 n view out →
      SortReturn cmp n view out

theorem heap_return_correct (cmp : α → α → Ordering) (laws : SortRunComposition.Lawful cmp)
    {lo hi : Nat} {before after : Nat → α}
    (run : HeapReturn (fun a b => cmp a b ≠ .gt) lo hi before after) :
    Ordered (fun a b => cmp a b ≠ .gt) lo hi after ∧ Permutes lo hi before after := by
  obtain ⟨⟨heap, built, drain⟩, frame⟩ := run
  obtain ⟨sorted, perm⟩ := Heap.heapsort _ (fun a => by simp [laws.refl a]) laws.trans built drain
  exact Heap.range _ sorted perm frame

theorem range_contract (cmp : α → α → Ordering) (laws : SortRunComposition.Lawful cmp)
    {lo hi : Nat} {before after : Nat → α}
    (run : QuickReturns (fun a b => cmp a b ≠ .gt)
      (InsertionReturn cmp) (HeapReturn (fun a b => cmp a b ≠ .gt)) lo hi before after) :
    Ordered (fun a b => cmp a b ≠ .gt) lo hi after ∧ Permutes lo hi before after := by
  exact quick_correct _ laws.trans (fun _ _ _ _ => insertion_return_correct cmp laws)
    (fun _ _ _ _ => heap_return_correct cmp laws) run

theorem sort_contract (cmp : α → α → Ordering) (laws : SortRunComposition.Lawful cmp)
    {n : Nat} {before after : Nat → α} (run : SortReturn cmp n before after) :
    Ordered (fun a b => cmp a b ≠ .gt) 0 n after ∧
    ∃ p : List Nat, p.length = n ∧ p.Nodup ∧
      ∀ i (h : i < p.length), p[i] < n ∧ after i = before p[i] := by
  have correct : Ordered (fun a b => cmp a b ≠ .gt) 0 n after ∧ Permutes 0 n before after := by
    cases run with
    | trivial short => exact ⟨fun i j _ ij hj => by omega, Heap.Permutes.refl _ _ _⟩
    | quick _ q => exact range_contract cmp laws q
  obtain ⟨sorted, map, injective, inside, _, payload⟩ := correct
  refine ⟨sorted, List.ofFn (fun i : Fin n => map i.val), by simp, ?_, ?_⟩
  · rw [List.nodup_iff_pairwise_ne, List.pairwise_iff_getElem]
    intro i j hi hj less eq
    exact Nat.ne_of_lt less (injective (by simpa using eq))
  · intro i h
    simpa using And.intro (inside i (Nat.zero_le _) (by simpa using h)).2 (payload i)

end Vesper.IntrosortPartition
