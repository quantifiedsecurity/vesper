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

end BTreeRows
