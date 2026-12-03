namespace BTreeInternalRows
open Vesper

-- The source is the immutable scratch row populated by append_parent_row.
theorem copy_buffer (extra count source destination : Nat) (arena buffer : Array T) (fallback : T)
    (available : source + count ≤ buffer.size) (sourceFits : source + count < UInt64.size) (allocated : destination + count ≤ arena.size)
    (fits : destination + count < UInt64.size) :
    ∃ out, «copy_parent_range$fuel» (m := Option) (extra + count + 1) arena buffer source.toUInt64
      destination.toUInt64 count.toUInt64 fallback = some ((), out) ∧
      out.size = arena.size ∧ ∀ j : Nat, out[j]? =
        if destination ≤ j ∧ j < destination + count then buffer[source + (j - destination)]?
        else arena[j]? := by
  induction count generalizing arena with
  | zero =>
    refine ⟨arena, rfl, rfl, ?_⟩
    intro j
    split <;> first | omega | rfl
  | succ n ih =>
    have room : destination + n < arena.size := by omega
    have readRoom : source + n < buffer.size := by omega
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
    let item := buffer[source + n]
    let next := arena.setIfInBounds (destination + n) item
    have sizeNext : next.size = arena.size := by simp [next]
    obtain ⟨out, run, sizeOut, result⟩ := ih next (by omega) (by omega) (by omega) (by omega)
    refine ⟨out, ?_, sizeOut.trans sizeNext, ?_⟩
    · unfold «copy_parent_range$fuel»
      simp only [bne_iff_ne.mpr nz, ↓reduceIte, previous, writeIx]
      have read : «at» buffer (source.toUInt64 + n.toUInt64) fallback = item := by
        simp [«at», Id.run, bind, pure, readIx, item, Array.getElem?_eq_getElem readRoom]
      rw [read]
      simp only [show arena.setIfInBounds (destination + n) item = next from rfl, ← Nat.add_assoc, run]
      rfl
    · intro j
      rw [result]
      by_cases oldPart : destination ≤ j ∧ j < destination + n
      · have now : destination ≤ j ∧ j < destination + (n + 1) := by omega
        simp [oldPart, now]
      · by_cases last : j = destination + n
        · subst j
          have now : destination ≤ destination + n ∧ destination + n < destination + (n + 1) := by omega
          simp [now, next, Array.getElem?_setIfInBounds_self_of_lt room, item,
            Array.getElem?_eq_getElem readRoom]
        · have outside : ¬(destination ≤ j ∧ j < destination + (n + 1)) := by omega
          simp [oldPart, outside, next, Array.getElem?_setIfInBounds_ne (Ne.symm last)]


private abbrev keyWidth := 16
private abbrev childWidth := 17

-- Interpret the written row at every physical offset. A full-capacity write
-- fills the extra rightmost child without touching either neighboring node.
theorem write_row (node start count : Nat) (keys : Array K) (kids counts : Array UInt64)
    (bufferK : Array K) (bufferC : Array UInt64) (kfill : K) (cfill : UInt64)
    (rowFits : count ≤ keyWidth) (keySpace : (node+1)*keyWidth ≤ keys.size)
    (childSpace : (node+1)*childWidth ≤ kids.size) (validNode : node < counts.size)
    (keySource : start+count ≤ bufferK.size) (childSource : start+count+1 ≤ bufferC.size)
    (sourceWords : start+count+1 < UInt64.size) (rowWords : (node+1)*childWidth < UInt64.size) :
    ∃ ks cs, «write_internal_row$fuel» (m := Option) (count + 3) keys kids counts bufferK
        bufferC node.toUInt64 start.toUInt64 count.toUInt64 kfill cfill =
      some ((), ks, cs, counts.setIfInBounds node count.toUInt64) ∧
      ks.size = keys.size ∧ cs.size = kids.size ∧
      (∀ j : Nat, ks[j]? = if node*keyWidth ≤ j ∧ j < node*keyWidth + count
        then bufferK[start + (j - node*keyWidth)]? else keys[j]?) ∧
      (∀ j : Nat, cs[j]? = if node*childWidth ≤ j ∧ j < node*childWidth + (count+1)
        then bufferC[start + (j - node*childWidth)]? else kids[j]?) ∧
      (counts.setIfInBounds node count.toUInt64)[node]? = some count.toUInt64 := by
  obtain ⟨ks, kRead, kSize, keyMap⟩ := copy_buffer 1 count start (node*keyWidth) keys bufferK kfill
    keySource (by omega) (by unfold keyWidth at *; omega)
    (by unfold keyWidth childWidth at *; omega)
  obtain ⟨cs, cRead, cSize, childMap⟩ := copy_buffer 0 (count+1) start (node*childWidth) kids bufferC cfill
    (by omega) (by omega) (by unfold keyWidth childWidth at *; omega)
    (by unfold keyWidth childWidth at *; omega)
  have keyBase : node.toUInt64 * 16 = (node*keyWidth).toUInt64 := (UInt64.ofNat_mul ..).symm
  have childBase : node.toUInt64 * 17 = (node*childWidth).toUInt64 := (UInt64.ofNat_mul ..).symm
  have childCount : count.toUInt64 + 1 = (count+1).toUInt64 := (UInt64.ofNat_add ..).symm
  have id : node.toUInt64.toNat = node := Nat.mod_eq_of_lt (by change node < UInt64.size; unfold childWidth at rowWords; omega)
  have kFuel : 1+count+1 = count+2 := by omega
  have cFuel : 0+(count+1)+1 = count+2 := by omega
  rw [kFuel] at kRead
  rw [cFuel] at cRead
  refine ⟨ks, cs, ?_, kSize, cSize, keyMap, childMap, Array.getElem?_setIfInBounds_self_of_lt validNode⟩
  change («copy_parent_range$fuel» (m := Option) (count+2) keys bufferK start.toUInt64
    (node.toUInt64*16) count.toUInt64 kfill >>= fun k =>
      «copy_parent_range$fuel» (m := Option) (count+2) kids bufferC start.toUInt64
        (node.toUInt64*17) (count.toUInt64+1) cfill >>= fun c =>
          some ((), k.2, c.2, counts.setIfInBounds node.toUInt64.toNat count.toUInt64)) = _
  rw [keyBase, childBase, childCount, kRead, cRead, id]
  rfl

end BTreeInternalRows
