import Init.Data.BitVec.Lemmas
import Init.Data.List.Nat.TakeDrop

/-! The indexed singleton view used by the source verifier's total-read rule. -/
namespace Vesper.SingletonSliceRead

/-- An index below a word-sized length has a representable successor. -/
theorem successor_toNat (index length : BitVec 64) (inside : index < length) :
    (index + 1).toNat = index.toNat + 1 := by
  have below : index.toNat < length.toNat := inside
  have lengthFits := length.isLt
  apply BitVec.toNat_add_of_lt
  change index.toNat + 1 < 2 ^ 64
  omega

/-- The guarded loop returns the one element in its view, or the fallback
when the guard fails. -/
def read (values : List α) (index : Nat) (fallback : α) : α :=
  if index < values.length then ((values.drop index).take 1).head?.getD fallback else fallback

theorem read_eq_getD (values : List α) (index : Nat) (fallback : α) :
    read values index fallback = values[index]?.getD fallback := by
  by_cases inside : index < values.length
  · simp [read, inside, List.take_one]
  · simp [read, inside]

theorem word_view_eq_getD (values : List α) (index : BitVec 64) (fallback : α)
    (lengthFits : values.length < 2 ^ 64) :
    (if index < BitVec.ofNat 64 values.length then
      ((values.drop index.toNat).take ((index + 1).toNat - index.toNat)).head?.getD fallback
    else fallback) = values[index.toNat]?.getD fallback := by
  have lengthWord : (BitVec.ofNat 64 values.length).toNat = values.length := by
    simp [Nat.mod_eq_of_lt lengthFits]
  rw [← read_eq_getD values index.toNat fallback]
  by_cases inside : index < BitVec.ofNat 64 values.length
  · have bound : index.toNat < values.length := by
      simpa only [BitVec.lt_def, lengthWord] using inside
    rw [successor_toNat _ _ inside]
    simp [inside, bound, read]
  · have bound : ¬index.toNat < values.length := by
      simpa only [BitVec.lt_def, lengthWord] using inside
    simp [inside, bound, read]

theorem zero_for_element_mutation : read [7] 0 0 ≠ (0 : Nat) := by decide

/-- Matching the checked lookup gives the guarded indexed result used in the
contract for a complete record read. -/
theorem checked_word_lookup_eq_guard (rows : List α) (index : BitVec 64) (fallback : α)
    (lengthFits : rows.length < 2 ^ 64) :
    (match rows[index.toNat]? with
      | some row => row
      | none => fallback) =
    (if index < BitVec.ofNat 64 rows.length then rows[index.toNat]?.getD fallback else fallback) := by
  have lengthWord : (BitVec.ofNat 64 rows.length).toNat = rows.length := by
    simp [Nat.mod_eq_of_lt lengthFits]
  by_cases inside : index < BitVec.ofNat 64 rows.length
  · rw [ite_eq_left inside]
    cases rows[index.toNat]? <;> rfl
  · have outside : ¬index.toNat < rows.length := by
      simpa only [BitVec.lt_def, lengthWord] using inside
    simp [inside, List.getElem?_eq_none (Nat.le_of_not_gt outside)]

/-- Projecting a row inside the singleton loop gives the same result as
projecting the source lookup. An unsigned widening preserves its index. -/
theorem projected_word_view_eq_getD (rows : List α) (index : BitVec 32)
    (project : α → β) (fallback : β) (fits : rows.length < 2 ^ 64) :
    let wideIndex := index.setWidth 64
    (if wideIndex < BitVec.ofNat 64 rows.length then
      let view := (rows.drop wideIndex.toNat).take ((wideIndex + 1).toNat - wideIndex.toNat)
      (view.head?.map project).getD fallback
    else fallback) = (rows[index.toNat]?.map project).getD fallback := by
  have sameIndex : (index.setWidth 64).toNat = index.toNat := BitVec.toNat_setWidth_of_le (by decide)
  simpa [← List.map_drop, ← List.map_take, List.head?_map, sameIndex] using
    word_view_eq_getD (rows.map project) (index.setWidth 64) fallback (by simpa using fits)

/-- Reading the field in the view agrees with first taking the whole row,
including when the whole-row lookup supplies its default row. -/
theorem projected_word_view_eq_project_row (rows : List α) (index : BitVec 32)
    (project : α → β) (defaultRow : α) (fits : rows.length < 2 ^ 64) :
    let wideIndex := index.setWidth 64
    (if wideIndex < BitVec.ofNat 64 rows.length then
      let view := (rows.drop wideIndex.toNat).take ((wideIndex + 1).toNat - wideIndex.toNat)
      (view.head?.map project).getD (project defaultRow)
    else project defaultRow) = project (rows[index.toNat]?.getD defaultRow) := by
  refine (projected_word_view_eq_getD rows index project (project defaultRow) fits).trans ?_
  cases rows[index.toNat]? <;> rfl

/-- Refine a chained lookup and projection to its original
whole-row definition. An absent instruction has count zero, so it can
never authorize a read from the second table. -/
theorem chained_word_view_eq_lookup (rows : List α) (values : List γ)
    (index : BitVec 32) (key : BitVec 64) (base count : α → BitVec 64)
    (project : γ → β) (defaultRow : α) (fallback : β) (defaultCount : count defaultRow = 0)
    (rowsFit : rows.length < 2 ^ 64) (valuesFit : values.length < 2 ^ 64) :
    let wideIndex := index.setWidth 64
    let select := fun row : α =>
      let offset := base row + key
      if key < count row then
        if offset < BitVec.ofNat 64 values.length then
          let view := (values.drop offset.toNat).take ((offset + 1).toNat - offset.toNat)
          (view.head?.map project).getD fallback
        else fallback
      else fallback
    (if wideIndex < BitVec.ofNat 64 rows.length then
      let view := (rows.drop wideIndex.toNat).take ((wideIndex + 1).toNat - wideIndex.toNat)
      (view.head?.map select).getD fallback
    else fallback) =
      let row := rows[index.toNat]?.getD defaultRow
      if key < count row then
        (values[(base row + key).toNat]?.map project).getD fallback
      else fallback := by
  let select := fun row : α =>
    let offset := base row + key
    if key < count row then
      if offset < BitVec.ofNat 64 values.length then
        let view := (values.drop offset.toNat).take ((offset + 1).toNat - offset.toNat)
        (view.head?.map project).getD fallback
      else fallback
    else fallback
  have defaultValue : select defaultRow = fallback := by
    simp [select, defaultCount]
  have outer := projected_word_view_eq_project_row rows index select defaultRow rowsFit
  rw [defaultValue] at outer
  refine outer.trans ?_
  simp only [select]
  split
  · have mappedFit : (values.map project).length < 2 ^ 64 := by simpa using valuesFit
    simpa only [List.length_map, ← List.map_drop, ← List.map_take, List.head?_map,
      List.getElem?_map] using
      word_view_eq_getD (values.map project) (base (rows[index.toNat]?.getD defaultRow) + key)
        fallback mappedFit
  · rfl

/-- The stride check uses cancellation modulo 2^64, including positions
where both additions wrap. -/
theorem cursor_stride (start actual declared : BitVec 64) :
    start + actual = start + declared ↔ actual = declared :=
  BitVec.add_right_inj start

/-- Successful operations on one sequence field in a basic block. The
index of a point store may be outside the list, in which case it is a no-op.
Other instructions frame this field. -/
inductive EditBlock {α : Type} : List α → Nat → List α → Prop where
  | empty (xs) : EditBlock xs 0 xs
  | push {xs n ys} (step : EditBlock xs n ys) (x : α) : EditBlock xs (n + 1) (ys ++ [x])
  | store {xs n ys} (step : EditBlock xs n ys) (i : Nat) (x : α) :
      EditBlock xs n (ys.set i x)

theorem EditBlock.length_eq {xs ys : List α} {n : Nat} (h : EditBlock xs n ys) :
    ys.length = xs.length + n := by
  induction h with
  | empty => rfl
  | push _ _ ih => simp [ih, Nat.add_assoc]
  | store _ _ _ ih => simpa using ih

/-- Edges carry a source block's push count. Return edges go to a common
exit, so early returns and ordinary returns use the same invariant. -/
inductive EditPath {α : Type} (edge : Nat → Nat → Nat → Prop) :
    Nat → List α → Nat → List α → Prop where
  | done (v xs) : EditPath edge v xs v xs
  | next {u v w n xs ys zs} (e : edge u n v) (step : EditBlock xs n ys)
      (tail : EditPath edge v ys w zs) : EditPath edge u xs w zs

/-- If all incoming counts at every join agree, any finite path through
the graph has the predicted change. This permits repeated loop visits. -/
theorem edit_path_count {edge : Nat → Nat → Nat → Prop} (count : Nat → Nat)
    (consistent : ∀ u n v, edge u n v → count v = count u + n)
    {u v : Nat} {xs ys : List α} (path : EditPath edge u xs v ys) :
    ys.length + count u = xs.length + count v := by
  induction path with
  | done => rfl
  | next e step _ ih =>
    have := consistent _ _ _ e
    have := step.length_eq
    omega

/-- A lower bound from the initial block survives an arbitrary number of
later appends and point stores, even if their counts vary across paths. -/
theorem edit_prefix_bound {edge : Nat → Nat → Nat → Prop} {u v n : Nat}
    {xs ys zs : List α} (first : EditBlock xs n ys) (tail : EditPath edge u ys v zs) :
    xs.length + n ≤ zs.length := by
  rw [← first.length_eq]
  clear first
  induction tail with
  | done => exact Nat.le_refl _
  | next _ step _ ih => exact Nat.le_trans (by rw [step.length_eq]; omega) ih

/-- After clearing both outputs the length difference is zero. Every
paired block preserves that invariant without requiring equal elements. -/
theorem paired_lengths {xs xs' : List α} {ys ys' : List β} {n : Nat}
    (left : EditBlock xs n xs') (right : EditBlock ys n ys')
    (same : xs.length = ys.length) : xs'.length = ys'.length := by
  rw [left.length_eq, right.length_eq, same]

end Vesper.SingletonSliceRead

#print axioms Vesper.SingletonSliceRead.successor_toNat
#print axioms Vesper.SingletonSliceRead.read_eq_getD
#print axioms Vesper.SingletonSliceRead.word_view_eq_getD
#print axioms Vesper.SingletonSliceRead.zero_for_element_mutation
#print axioms Vesper.SingletonSliceRead.checked_word_lookup_eq_guard
#print axioms Vesper.SingletonSliceRead.projected_word_view_eq_getD
#print axioms Vesper.SingletonSliceRead.projected_word_view_eq_project_row
#print axioms Vesper.SingletonSliceRead.chained_word_view_eq_lookup
#print axioms Vesper.SingletonSliceRead.cursor_stride
#print axioms Vesper.SingletonSliceRead.EditBlock.length_eq
#print axioms Vesper.SingletonSliceRead.edit_path_count
#print axioms Vesper.SingletonSliceRead.edit_prefix_bound
#print axioms Vesper.SingletonSliceRead.paired_lengths
