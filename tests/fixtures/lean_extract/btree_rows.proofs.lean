namespace BTreeRows
open Vesper

-- Every write proceeds from the high end. Thus a source cell to be read
-- later remains intact even when the leaf is shifted one slot to the right.
theorem copy_range (count source destination : Nat) (arena : Array T) (fallback : T)
    (forward : source ≤ destination) (allocated : destination + count ≤ arena.size)
    (fits : destination + count < UInt64.size) :
    ∃ out, «copy_leaf_range$fuel» (m := Option) (count + 1) arena source.toUInt64
      destination.toUInt64 count.toUInt64 fallback = some ((), out) ∧
      out.size = arena.size ∧ ∀ j : Nat, out[j]? =
        if destination ≤ j ∧ j < destination + count then arena[source + (j - destination)]?
        else arena[j]? := by
  induction count generalizing arena with
  | zero =>
    refine ⟨arena, rfl, rfl, ?_⟩
    intro j
    split <;> first | omega | rfl
  | succ n ih =>
    have room : destination + n < arena.size := by omega
    have readRoom : source + n < arena.size := by omega
    have represent : n + 1 < UInt64.size := by omega
    have nz : (n + 1).toUInt64 ≠ 0 := by
      intro h
      have hn := congrArg UInt64.toNat h
      change (n + 1) % UInt64.size = 0 at hn
      rw [Nat.mod_eq_of_lt represent] at hn
      omega
    have previous : (n + 1).toUInt64 - 1 = n.toUInt64 := by
      change UInt64.ofNat (n + 1) - 1 = _
      rw [UInt64.ofNat_add]
      exact UInt64.add_sub_cancel ..
    have writeIx : (destination.toUInt64 + n.toUInt64).toNat = destination + n := by
      rw [← UInt64.ofNat_add]
      apply Nat.mod_eq_of_lt
      change _ < UInt64.size
      omega
    have readIx : (source.toUInt64 + n.toUInt64).toNat = source + n := by
      rw [← UInt64.ofNat_add]
      apply Nat.mod_eq_of_lt
      change _ < UInt64.size
      omega
    let item := arena[source + n]
    let next := arena.setIfInBounds (destination + n) item
    have sizeNext : next.size = arena.size := by simp [next]
    obtain ⟨out, run, sizeOut, result⟩ := ih next (by omega) (by omega)
    refine ⟨out, ?_, sizeOut.trans sizeNext, ?_⟩
    · unfold «copy_leaf_range$fuel»
      simp only [bne_iff_ne.mpr nz, ↓reduceIte, previous, writeIx]
      have read : «at» arena (source.toUInt64 + n.toUInt64) fallback = item := by
        simp [«at», Id.run, bind, pure, readIx, item, Array.getElem?_eq_getElem readRoom]
      rw [read]
      simp only [show arena.setIfInBounds (destination + n) item = next from rfl, run]
      rfl
    · intro j
      rw [result]
      by_cases oldPart : destination ≤ j ∧ j < destination + n
      · have now : destination ≤ j ∧ j < destination + (n + 1) := by omega
        have distinct : destination + n ≠ source + (j - destination) := by omega
        simp [oldPart, now, next, Array.getElem?_setIfInBounds_ne distinct]
      · by_cases last : j = destination + n
        · subst j
          have now : destination ≤ destination + n ∧ destination + n < destination + (n + 1) := by omega
          simp [now, next, Array.getElem?_setIfInBounds_self_of_lt room, item,
            Array.getElem?_eq_getElem readRoom]
        · have outside : ¬(destination ≤ j ∧ j < destination + (n + 1)) := by omega
          simp [oldPart, outside, next, Array.getElem?_setIfInBounds_ne (Ne.symm last)]

-- A split moves both components of each occupied binding to the right row.
-- Bounds prove the fallback values cannot affect the copied range.
theorem copy_entries (count source destination : Nat) (keys : Array K) (ids : Array UInt64)
    (key : K) (id : UInt64) (forward : source ≤ destination)
    (aligned : ids.size = keys.size) (allocated : destination + count ≤ keys.size)
    (fits : destination + count < UInt64.size) :
    ∃ ks vs, «copy_leaf_entries$fuel» (m := Option) (count + 2) keys ids source.toUInt64
      destination.toUInt64 count.toUInt64 key id = some ((), ks, vs) ∧
      ks.size = keys.size ∧ vs.size = ids.size ∧ ∀ j : Nat,
        (ks[j]?, vs[j]?) =
          if destination ≤ j ∧ j < destination + count then
            (keys[source + (j - destination)]?, ids[source + (j - destination)]?)
          else (keys[j]?, ids[j]?) := by
  obtain ⟨ks, kRun, kSize, kRead⟩ := copy_range count source destination keys key forward allocated fits
  obtain ⟨vs, vRun, vSize, vRead⟩ := copy_range count source destination ids id forward
    (by omega) fits
  refine ⟨ks, vs, ?_, kSize, vSize, ?_⟩
  · simp [«copy_leaf_entries$fuel», kRun, vRun, bind, pure, Option.bind]
  · intro j
    rw [kRead, vRead]
    split <;> rfl

-- Insert in a padded leaf row. At the insertion slot the fresh binding is
-- observed; every following occupied entry shifts by one, and no cell in
-- any other row changes. This includes insertion after the last entry.
theorem insert_entries (count slot : Nat) (keys : Array K) (ids : Array UInt64)
    (key : K) (id : UInt64) (aligned : ids.size = keys.size)
    (allocated : slot + 1 + count ≤ keys.size) (fits : slot + 1 + count < UInt64.size) :
    ∃ ks vs, «insert_leaf_entries$fuel» (m := Option) (count + 3) keys ids slot.toUInt64
      count.toUInt64 key id = some ((), ks, vs) ∧ ks.size = keys.size ∧ vs.size = ids.size ∧
      ∀ j : Nat, (ks[j]?, vs[j]?) =
        if j = slot then (some key, some id)
        else if slot < j ∧ j ≤ slot + count then (keys[j-1]?, ids[j-1]?)
        else (keys[j]?, ids[j]?) := by
  obtain ⟨ks, vs, move, kSize, vSize, kRead⟩ :=
    copy_entries count slot (slot + 1) keys ids key id (by omega) aligned allocated fits
  have index : slot.toUInt64.toNat = slot := Nat.mod_eq_of_lt (by change slot < UInt64.size; omega)
  have dest : slot.toUInt64 + 1 = (slot + 1).toUInt64 := (UInt64.ofNat_add slot 1).symm
  have kBound : slot < ks.size := by omega
  have vBound : slot < vs.size := by omega
  refine ⟨ks.setIfInBounds slot key, vs.setIfInBounds slot id, ?_, by simp [kSize],
      by simp [vSize], ?_⟩
  · change («copy_leaf_entries$fuel» (m := Option) (count + 2) keys ids slot.toUInt64
        (slot.toUInt64 + 1) count.toUInt64 key id >>= fun s =>
          some (write_leaf_entry s.2.1 s.2.2 slot.toUInt64 key id)) = _
    rw [dest, move]
    change some ((), ks.setIfInBounds slot.toUInt64.toNat key, vs.setIfInBounds slot.toUInt64.toNat id) = _
    rw [index]
  · intro j
    by_cases hit : j = slot
    · subst j
      simp [Array.getElem?_setIfInBounds_self_of_lt kBound, Array.getElem?_setIfInBounds_self_of_lt vBound]
    · simp only [Array.getElem?_setIfInBounds_ne (Ne.symm hit), kRead, hit, ↓reduceIte]
      by_cases shifted : slot < j ∧ j ≤ slot + count
      · have region : slot + 1 ≤ j ∧ j < slot + 1 + count := by omega
        have same : slot + (j - (slot + 1)) = j-1 := by omega
        simp [shifted, region, same]
      · have outside : ¬(slot + 1 ≤ j ∧ j < slot + 1 + count) := by omega
        simp [outside, shifted]


private abbrev width := 16
private abbrev halfWidth := 8

private theorem wordIndex (n : Nat) (h : n < UInt64.size) : n.toUInt64.toNat = n :=
  Nat.mod_eq_of_lt h

-- This declaration consumes the actual leaf id, in-row position, and stored
-- count. The bounds describe a valid padded row with space for one binding.
theorem insert_row (leaf pos n : Nat) (keys : Array K) (ids counts : Array UInt64)
    (key : K) (id : UInt64) (aligned : ids.size = keys.size)
    (stored : counts[leaf]? = some n.toUInt64) (validPos : pos ≤ n) (space : n < width)
    (allocated : (leaf + 1) * width ≤ keys.size) (fits : (leaf + 1) * width < UInt64.size) :
    ∃ ks vs, «insert_leaf_row$fuel» (m := Option) (n - pos + 4) keys ids counts
        leaf.toUInt64 pos.toUInt64 key id =
      some ((), ks, vs, counts.setIfInBounds leaf (n + 1).toUInt64) ∧
      ks.size = keys.size ∧ vs.size = ids.size ∧ ∀ j : Nat, (ks[j]?, vs[j]?) =
        if j = leaf * width + pos then (some key, some id)
        else if leaf * width + pos < j ∧ j ≤ leaf * width + n then (keys[j-1]?, ids[j-1]?)
        else (keys[j]?, ids[j]?) := by
  let slot := leaf * width + pos
  have endIx : slot + 1 + (n - pos) = leaf * width + n + 1 := by dsimp [slot]; omega
  obtain ⟨ks, vs, call, sizes, idSizes, read⟩ :=
    insert_entries (n - pos) slot keys ids key id aligned (by rw [endIx]; unfold width at *; omega)
      (by rw [endIx]; unfold width at *; omega)
  have leafWord := wordIndex leaf (by unfold width at fits; omega)
  have nWord := wordIndex n (by unfold width at fits space; omega)
  have pWord := wordIndex pos (by unfold width at fits space; omega)
  have atCount : «at» counts leaf.toUInt64 0 = n.toUInt64 := by
    simp [«at», Id.run, bind, pure, leafWord, stored]
  have slotWord : leaf.toUInt64 * 16 + pos.toUInt64 = slot.toUInt64 := by
    change UInt64.ofNat leaf * UInt64.ofNat width + UInt64.ofNat pos = UInt64.ofNat (leaf * width + pos)
    rw [UInt64.ofNat_add, UInt64.ofNat_mul]
  have difference : n.toUInt64 - pos.toUInt64 = (n - pos).toUInt64 := (UInt64.ofNat_sub validPos).symm
  refine ⟨ks, vs, ?_, sizes, idSizes, ?_⟩
  · simp only [«insert_leaf_row$fuel», atCount, decide_eq_true_eq, slotWord, leafWord]
    have successor : n.toUInt64 + 1 = (n+1).toUInt64 := (UInt64.ofNat_add ..).symm
    by_cases lt : pos.toUInt64 < n.toUInt64
    · simp only [lt, ↓reduceIte, pure_bind, difference, call, successor]
      rfl
    · have same : pos = n := by
        rw [UInt64.lt_iff_toNat_lt, pWord, nWord] at lt
        omega
      have noShift : (n-pos).toUInt64 = 0 := by simp [same]
      rw [noShift] at call
      simp only [lt, ↓reduceIte, pure_bind, call, successor]
      rfl
  · have last : slot + (n - pos) = leaf * width + n := by dsimp [slot]; omega
    simpa only [last] using read

-- Read the same occupied key and value-ID coordinates used by the cursor.
-- Optional cells retain failed reads, so a missing slot cannot silently
-- disappear from the observed row during the correspondence proof.
def occupied (keys : Array K) (ids : Array UInt64) (leaf count : Nat) :=
  (List.range count).map fun i => (keys[leaf * width + i]?, ids[leaf * width + i]?)

-- Relate the source helper's actual mutated arrays to the list splice used
-- by the public insertion theorem, including both endpoints of the shift.
theorem insert_row_splice (leaf pos n : Nat) (keys : Array K) (ids counts : Array UInt64)
    (key : K) (id : UInt64) (aligned : ids.size = keys.size)
    (stored : counts[leaf]? = some n.toUInt64) (validPos : pos ≤ n) (space : n < width)
    (allocated : (leaf + 1) * width ≤ keys.size) (fits : (leaf + 1) * width < UInt64.size) :
    ∃ ks vs, «insert_leaf_row$fuel» (m := Option) (n - pos + 4) keys ids counts
        leaf.toUInt64 pos.toUInt64 key id =
      some ((), ks, vs, counts.setIfInBounds leaf (n + 1).toUInt64) ∧
      occupied ks vs leaf (n+1) = (occupied keys ids leaf n).take pos ++
        (some key, some id) :: (occupied keys ids leaf n).drop pos := by
  obtain ⟨ks, vs, call, _, _, reads⟩ :=
    insert_row leaf pos n keys ids counts key id aligned stored validPos space allocated fits
  refine ⟨ks, vs, call, List.ext_getElem ?_ ?_⟩
  · simp [occupied]; omega
  · intro i left right
    have len : i < n+1 := by simpa [occupied] using left
    have takeLen : ((occupied keys ids leaf n).take pos).length = pos := by
      simp [occupied, Nat.min_eq_left validPos]
    have cell : (occupied ks vs leaf (n+1))[i] = (ks[leaf * width + i]?, vs[leaf * width + i]?) := by
      simp [occupied]
    rw [cell, reads]
    by_cases below : i < pos
    · rw [List.getElem_append_left (by simpa only [takeLen] using below)]
      simp [occupied, Nat.ne_of_lt below, Nat.not_lt_of_ge (Nat.le_of_lt below)]
    · rw [List.getElem_append_right (by simpa only [takeLen] using Nat.le_of_not_lt below)]
      by_cases atSlot : i = pos
      · subst i
        simp [takeLen]
      · have later : pos < i := by omega
        have index : i - ((occupied keys ids leaf n).take pos).length =
            (i - pos - 1) + 1 := by omega
        simp only [index, List.getElem_cons_succ, List.getElem_drop]
        simp [occupied, atSlot, later, show i ≤ n by omega, show leaf * width + i - 1 = leaf * width + (pos + (i - pos - 1)) by omega]

-- Keeping the occupied count in the view is important: a stale count
-- would expose padding or hide the last binding even with correct cells.
def rows (keys : Array K) (ids counts : Array UInt64) (leaf : Nat) :=
  occupied keys ids leaf (counts[leaf]?.getD 0).toNat

theorem insert_arena_splice (leaf pos n : Nat) (keys : Array K) (ids counts : Array UInt64)
    (key : K) (id : UInt64) (aligned : ids.size = keys.size)
    (stored : counts[leaf]? = some n.toUInt64) (validPos : pos ≤ n) (space : n < width)
    (bounded : ∀ (r : Nat), (counts[r]?.getD (0 : UInt64)).toNat ≤ width)
    (allocated : (leaf + 1) * width ≤ keys.size) (fits : (leaf + 1) * width < UInt64.size) :
    ∃ ks vs cs, «insert_leaf_row$fuel» (m := Option) (n - pos + 4) keys ids counts
        leaf.toUInt64 pos.toUInt64 key id = some ((), ks, vs, cs) ∧
      ∀ r, rows ks vs cs r = if r = leaf then (rows keys ids counts leaf).take pos ++
        (some key, some id) :: (rows keys ids counts leaf).drop pos else rows keys ids counts r := by
  obtain ⟨ks, vs, call, _, _, reads⟩ :=
    insert_row leaf pos n keys ids counts key id aligned stored validPos space allocated fits
  obtain ⟨ks', vs', otherCall, splice⟩ :=
    insert_row_splice leaf pos n keys ids counts key id aligned stored validPos space allocated fits
  rw [call] at otherCall
  cases otherCall
  refine ⟨_, _, _, call, ?_⟩
  have countFits : (n+1).toUInt64.toNat = n+1 := wordIndex _ (by unfold width at space; unfold UInt64.size; omega)
  have oldFits : n.toUInt64.toNat = n := wordIndex _ (by unfold width at space; unfold UInt64.size; omega)
  intro r
  by_cases same : r = leaf
  · subst r
    obtain ⟨within, _⟩ := Array.getElem?_eq_some_iff.mp stored
    simpa only [↓reduceIte, rows, Array.getElem?_setIfInBounds_self_of_lt within, stored, Option.getD_some, countFits, oldFits] using splice
  · simp only [same, ↓reduceIte, rows, Array.getElem?_setIfInBounds_ne (Ne.symm same)]
    unfold occupied
    apply List.map_congr_left
    intro i inside
    have index := List.mem_range.mp inside
    have cap := bounded r
    have outside : r * width + i < leaf * width ∨ leaf * width + n < r * width + i := by
      unfold width at *; omega
    simpa [show r * width + i ≠ leaf * width + pos by omega,
      show ¬ (leaf * width + pos < r * width + i ∧ r * width + i ≤ leaf * width + n) by omega]
      using reads (r * width + i)

-- The split writes exactly the upper half of the old occupied leaf into the
-- new sibling, leaving its old contents intact and installing both counts.
theorem split_rows (leaf right : Nat) (keys : Array K) (ids counts : Array UInt64)
    (fallback : K) (aligned : ids.size = keys.size) (afterLeaf : leaf < right)
    (rowAllocated : right < counts.size) (allocated : (right+1)*width ≤ keys.size)
    (fits : (right+1)*width < UInt64.size) :
    ∃ ks vs, «split_leaf_rows$fuel» (m := Option) (halfWidth + 3) keys ids counts
        leaf.toUInt64 right.toUInt64 fallback =
      some ((), ks, vs, (counts.setIfInBounds leaf halfWidth.toUInt64).setIfInBounds right halfWidth.toUInt64) ∧
      ks.size = keys.size ∧ vs.size = ids.size ∧ ∀ j : Nat, (ks[j]?, vs[j]?) =
        if right * width ≤ j ∧ j < right * width + halfWidth then
          (keys[leaf * width + halfWidth + (j - right * width)]?,
            ids[leaf * width + halfWidth + (j - right * width)]?)
        else (keys[j]?, ids[j]?) := by
  obtain ⟨ks, vs, call, sizeK, sizeV, read⟩ :=
    copy_entries halfWidth (leaf*width+halfWidth) (right*width) keys ids fallback none_id
      (by unfold width halfWidth; omega) aligned (by unfold width halfWidth at *; omega)
      (by unfold width halfWidth at *; omega)
  have source : leaf.toUInt64 * 16 + 8 = (leaf*width+halfWidth).toUInt64 := by
    change UInt64.ofNat leaf * UInt64.ofNat width + UInt64.ofNat halfWidth = UInt64.ofNat _
    rw [UInt64.ofNat_add, UInt64.ofNat_mul]
  have dest : right.toUInt64 * 16 = (right*width).toUInt64 := (UInt64.ofNat_mul ..).symm
  have leafWord := wordIndex leaf (by unfold width at fits; omega)
  have rightWord := wordIndex right (by unfold width at fits; omega)
  refine ⟨ks, vs, ?_, sizeK, sizeV, read⟩
  change («copy_leaf_entries$fuel» (m := Option) (halfWidth+2) keys ids (leaf.toUInt64 * 16 + 8)
      (right.toUInt64 * 16) halfWidth.toUInt64 fallback none_id >>= fun s => some ((), s.2.1, s.2.2,
        (counts.setIfInBounds leaf.toUInt64.toNat halfWidth.toUInt64).setIfInBounds right.toUInt64.toNat halfWidth.toUInt64)) = _
  rw [source, dest, call, leafWord, rightWord]
  rfl

-- The model splits one occupied row into consecutive siblings. Read their
-- actual counts after the copy and check every allocated row against that cut.
theorem split_arena_rows (leaf right : Nat) (keys : Array K) (ids counts : Array UInt64)
    (fallback : K) (aligned : ids.size = keys.size) (afterLeaf : leaf < right)
    (full : counts[leaf]? = some width.toUInt64) (rowAllocated : right < counts.size)
    (bounded : ∀ (r : Nat), (counts[r]?.getD (0 : UInt64)).toNat ≤ width)
    (allocated : (right+1)*width ≤ keys.size) (fits : (right+1)*width < UInt64.size) :
    ∃ ks vs cs, «split_leaf_rows$fuel» (m := Option) (halfWidth + 3) keys ids counts
        leaf.toUInt64 right.toUInt64 fallback = some ((), ks, vs, cs) ∧
      ∀ r, rows ks vs cs r =
        if r = leaf then (rows keys ids counts leaf).take halfWidth
        else if r = right then (rows keys ids counts leaf).drop halfWidth else rows keys ids counts r := by
  obtain ⟨ks, vs, call, _, _, reads⟩ := split_rows leaf right keys ids counts fallback aligned afterLeaf
    rowAllocated allocated fits
  refine ⟨ks, vs, _, call, ?_⟩
  let cs := (counts.setIfInBounds leaf halfWidth.toUInt64).setIfInBounds right halfWidth.toUInt64
  have target : leaf < counts.size := by omega
  have oldCount : (counts[leaf]?.getD (0 : UInt64)).toNat = width := by rw [full]; rfl
  have lcount : (cs[leaf]?.getD (0 : UInt64)).toNat = halfWidth := by
    dsimp only [cs]
    rw [Array.getElem?_setIfInBounds_ne (Nat.ne_of_gt afterLeaf), Array.getElem?_setIfInBounds_self_of_lt target]
    rfl
  have rcount : (cs[right]?.getD (0 : UInt64)).toNat = halfWidth := by
    simp [cs, rowAllocated, halfWidth]
  intro r
  change rows ks vs cs r = _
  by_cases left : r = leaf
  · subst r; simp only [↓reduceIte, rows, oldCount, lcount]
    apply List.ext_getElem
    · simp [occupied, halfWidth, width]
    · intro i hi _
      have inHalf : i < halfWidth := by simpa [occupied] using hi
      have before : leaf * width + i < right * width := by unfold width halfWidth at *; omega
      simpa [occupied, Nat.not_le_of_lt before] using reads (leaf * width + i)
  · by_cases sibling : r = right
    · subst r; simp only [left, ↓reduceIte, rows, oldCount, rcount]
      apply List.ext_getElem
      · simp [occupied, halfWidth, width]
      · intro i hi _
        have inHalf : i < halfWidth := by simpa [occupied] using hi
        simpa [occupied, inHalf, Nat.add_assoc] using reads (right * width + i)
    · have same : cs[r]? = counts[r]? := by
        simp [cs, Array.getElem?_setIfInBounds_ne (Ne.symm sibling),
          Array.getElem?_setIfInBounds_ne (Ne.symm left)]
      simp only [left, sibling, ↓reduceIte, rows, same, occupied]
      apply List.map_congr_left
      intro i hi
      have index := List.mem_range.mp hi
      have cap := bounded r
      have outside : ¬(right * width ≤ r * width + i ∧ r * width + i < right * width + halfWidth) := by
        unfold width halfWidth at *; omega
      simpa only [outside, ↓reduceIte] using reads (r * width + i)

-- Run the two source row operations in driver order. Link writes between
-- them target separate forward/backward arrays. The position at the split
-- belongs to the left row, exactly as in the production branch.
theorem insert_split_leaf_rows (leaf right pos : Nat) (keys : Array K) (ids counts : Array UInt64)
    (key : K) (id : UInt64) (aligned : ids.size = keys.size) (afterLeaf : leaf < right)
    (full : counts[leaf]? = some width.toUInt64) (rowAllocated : right < counts.size)
    (validPos : pos ≤ width) (bounded : ∀ (r : Nat), (counts[r]?.getD (0 : UInt64)).toNat ≤ width)
    (allocated : (right+1)*width ≤ keys.size) (fits : (right+1)*width < UInt64.size) :
    let dest := if pos ≤ halfWidth then leaf else right
    let within := if pos ≤ halfWidth then pos else pos - halfWidth
    let split := fun r => if r = leaf then (rows keys ids counts leaf).take halfWidth else
      if r = right then (rows keys ids counts leaf).drop halfWidth else rows keys ids counts r
    ∃ ks vs cs,
      (do let (_, sk, sv, sc) ← «split_leaf_rows$fuel» (m := Option) (halfWidth+3)
            keys ids counts leaf.toUInt64 right.toUInt64 key
          «insert_leaf_row$fuel» (m := Option) (halfWidth-within+4) sk sv sc
            (if pos.toUInt64 ≤ halfWidth.toUInt64 then leaf.toUInt64 else right.toUInt64)
            (if pos.toUInt64 ≤ halfWidth.toUInt64 then pos.toUInt64 else pos.toUInt64 - halfWidth.toUInt64)
            key id) = some ((), ks, vs, cs) ∧
      ∀ r, rows ks vs cs r = if r = dest then (split r).take within ++
        (some key, some id) :: (split r).drop within else split r := by
  let dest := if pos ≤ halfWidth then leaf else right
  let within := if pos ≤ halfWidth then pos else pos - halfWidth
  obtain ⟨sk, sv, call, sizeK, sizeV, _⟩ :=
    split_rows leaf right keys ids counts key aligned afterLeaf rowAllocated allocated fits
  obtain ⟨_, _, _, also, cut⟩ :=
    split_arena_rows leaf right keys ids counts key aligned afterLeaf full rowAllocated bounded allocated fits
  rw [call] at also
  cases also
  let sc := (counts.setIfInBounds leaf halfWidth.toUInt64).setIfInBounds right halfWidth.toUInt64
  have both : leaf < counts.size := Nat.lt_trans afterLeaf rowAllocated
  have readLeft : sc[leaf]? = some halfWidth.toUInt64 := by
    dsimp only [sc]
    rw [Array.getElem?_setIfInBounds_ne (Nat.ne_of_gt afterLeaf), Array.getElem?_setIfInBounds_self_of_lt both]
  have readRight : sc[right]? = some halfWidth.toUInt64 := by
    dsimp only [sc]
    rw [Array.getElem?_setIfInBounds_self_of_lt (by simpa using rowAllocated)]
  have bound : ∀ (r : Nat), (sc[r]?.getD (0 : UInt64)).toNat ≤ width := by
    intro r
    by_cases a : r = leaf
    · subst r; rw [readLeft]; decide
    by_cases b : r = right
    · subst r; rw [readRight]; decide
    simp only [sc, Array.getElem?_setIfInBounds_ne (Ne.symm b), Array.getElem?_setIfInBounds_ne (Ne.symm a)]
    exact bounded r
  have stored : sc[dest]? = some halfWidth.toUInt64 := by
    dsimp [dest]; split <;> assumption
  have offset : within ≤ halfWidth := by dsimp [within]; split <;> unfold width halfWidth at * <;> omega
  have limit : (dest+1)*width ≤ (right+1)*width := by dsimp [dest]; split <;> unfold width at * <;> omega
  obtain ⟨ks, vs, cs, update, view⟩ :=
    insert_arena_splice dest within halfWidth sk sv sc key id (by rw [sizeV, sizeK, aligned])
      stored offset (by decide) bound (sizeK ▸ Nat.le_trans limit allocated) (Nat.lt_of_le_of_lt limit fits)
  refine ⟨ks, vs, cs, ?_, ?_⟩
  · rw [call]
    change «insert_leaf_row$fuel» (m := Option) (halfWidth - within + 4) sk sv sc
      (if pos.toUInt64 ≤ halfWidth.toUInt64 then leaf.toUInt64 else right.toUInt64)
      (if pos.toUInt64 ≤ halfWidth.toUInt64 then pos.toUInt64 else pos.toUInt64 - halfWidth.toUInt64)
      key id = some ((), ks, vs, cs)
    have pword := wordIndex pos (by unfold width at validPos; unfold UInt64.size; omega)
    have guard : pos.toUInt64 ≤ halfWidth.toUInt64 ↔ pos ≤ halfWidth := by
      rw [UInt64.le_iff_toNat_le, pword]; rfl
    by_cases atLeft : pos ≤ halfWidth
    · simpa only [guard, atLeft, ↓reduceIte, dest, within] using update
    · have subtract := UInt64.ofNat_sub (a := pos) (b := halfWidth) (Nat.le_of_lt (Nat.lt_of_not_le atLeft))
      simpa only [guard, atLeft, ↓reduceIte, dest, within, ← subtract] using update
  · intro r
    dsimp only [sc] at view
    rw [view, cut, cut]
    by_cases atDest : r = dest
    · subst r; rfl
    · change (if r = dest then _ else _) = (if r = dest then _ else _)
      rw [ite_eq_right atDest, ite_eq_right atDest]

end BTreeRows
