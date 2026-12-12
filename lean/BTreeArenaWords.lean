import Std

namespace Vesper.BTreeArenaWords

-- new_leaf and new_internal append a whole row to their parallel arenas.
-- Allocated sequence lengths are representable words on normal return.
-- An ID is the pre-append count, in the namespace of its own arena.
def keysPerRow : Nat := 16
def childrenPerRow : Nat := keysPerRow + 1
def noNode : UInt64 := 0 - 1

/-- A bounded `try_set` updates the addressed element and keeps the length. -/
def trySetView (old : List α) (slot : Nat) (value : α) : List α :=
  if slot < old.length then old.set slot value else old

/-- The two stores in a leaf entry have separate lengths and preserve all
observations at other slots. -/
theorem write_leaf_entry_observations (keys : List K) (ids : List UInt64)
    (slot : Nat) (key : K) (id : UInt64) (keyBound : slot < keys.length)
    (idBound : slot < ids.length) (probe : Nat) :
    let nextKeys := trySetView keys slot key
    let nextIds := trySetView ids slot id
    nextKeys.length = keys.length ∧ nextIds.length = ids.length ∧
    nextKeys[probe]? = (if probe = slot then some key else keys[probe]?) ∧
    nextIds[probe]? = (if probe = slot then some id else ids[probe]?) := by
  by_cases same : probe = slot
  · subst probe
    simp [trySetView, keyBound, idBound]
  · simp [trySetView, keyBound, idBound, List.getElem?_set_ne (Ne.symm same), same]

/-- The model copies the highest remaining source element before proceeding
to the lower part of the range, as the production leaf shift does. -/
def copyBackward (source destination : Nat) (fallback : K) (count : Nat) : Array K → Array K :=
  Nat.rec id (fun offset rest arena =>
    rest (arena.setIfInBounds (destination + offset) (arena[source + offset]?.getD fallback))) count

theorem copyBackward_size (arena : Array K) (source destination count : Nat) (fallback : K) :
    (copyBackward source destination fallback count arena).size = arena.size := by
  induction count generalizing arena with
  | zero => rfl
  | succ n ih =>
    change (copyBackward source destination fallback n
      (arena.setIfInBounds (destination + n) (arena[source + n]?.getD fallback))).size = arena.size
    simp [ih]

theorem copyBackward_snapshot (arena : Array K) (source destination count : Nat) (fallback : K)
    (direction : source ≤ destination) (within : destination + count ≤ arena.size)
    (probe : Nat) :
    (copyBackward source destination fallback count arena)[probe]? =
      if destination ≤ probe ∧ probe < destination + count then
        some (arena[source + (probe - destination)]?.getD fallback)
      else arena[probe]? := by
  induction count generalizing arena with
  | zero =>
    change arena[probe]? = _
    have outside : ¬(destination ≤ probe ∧ probe < destination + 0) := by omega
    rw [ite_eq_right outside]
  | succ n ih =>
    let changed := arena.setIfInBounds (destination + n) (arena[source + n]?.getD fallback)
    change (copyBackward source destination fallback n changed)[probe]? = _
    have shorter : destination + n ≤ changed.size := by
      simp only [changed, Array.size_setIfInBounds]
      omega
    rw [ih changed shorter]
    by_cases lower : destination ≤ probe ∧ probe < destination + n
    · have inside : destination ≤ probe ∧ probe < destination + (n + 1) := by omega
      have untouched : destination + n ≠ source + (probe - destination) := by omega
      rw [ite_eq_left lower, ite_eq_left inside]
      simp only [changed, Array.getElem?_setIfInBounds_ne untouched]
    · by_cases highest : probe = destination + n
      · have inside : destination ≤ probe ∧ probe < destination + (n + 1) := by omega
        have index : probe - destination = n := by omega
        have bound : destination + n < arena.size := by omega
        rw [ite_eq_right lower, ite_eq_left inside, index, highest]
        exact Array.getElem?_setIfInBounds_self_of_lt bound
      · have outside : ¬(destination ≤ probe ∧ probe < destination + (n + 1)) := by omega
        rw [ite_eq_right lower, ite_eq_right outside]
        exact Array.getElem?_setIfInBounds_ne (Ne.symm highest)

theorem allocated_offset (rows width : Nat) (row slot : UInt64)
    (allocated : row.toNat < rows) (within : slot.toNat < width)
    (fits : rows * width < UInt64.size) :
    (row * width.toUInt64 + slot).toNat = row.toNat * width + slot.toNat ∧
    (row * width.toUInt64 + slot).toNat < rows * width := by
  have stop := Nat.mul_le_mul_right width (Nat.succ_le_of_lt allocated)
  rw [Nat.succ_mul] at stop
  have enough := Nat.mul_le_mul_right width (show 1 ≤ rows by omega)
  simp at enough
  have hw : width < UInt64.size := by omega
  have index : row.toNat * width + slot.toNat < rows * width := by omega
  have natural : width.toUInt64.toNat = width := Nat.mod_eq_of_lt hw
  rw [UInt64.toNat_add, UInt64.toNat_mul, natural, Nat.mod_eq_of_lt
    (show row.toNat * width < 2 ^ 64 by change row.toNat * width < UInt64.size; omega),
    Nat.mod_eq_of_lt (Nat.lt_trans index fits)]
  exact ⟨rfl, index⟩

theorem fresh_row (oldCount width : Nat) (positive : 0 < width)
    (fits : (oldCount + 1) * width < UInt64.size) :
    let fresh := oldCount.toUInt64
    fresh ≠ noNode ∧ fresh.toNat = oldCount ∧
    (∀ previous : UInt64, previous.toNat < oldCount → previous ≠ fresh) ∧
    ∀ slot : UInt64, slot.toNat < width →
      (fresh * width.toUInt64 + slot).toNat = oldCount * width + slot.toNat ∧
      oldCount * width ≤ (fresh * width.toUInt64 + slot).toNat ∧
      (fresh * width.toUInt64 + slot).toNat < (oldCount + 1) * width := by
  have room := Nat.mul_le_mul_left (oldCount + 1) positive
  simp at room
  have cast : oldCount.toUInt64.toNat = oldCount := Nat.mod_eq_of_lt (show oldCount < UInt64.size by omega)
  refine ⟨?_, cast, ?_, ?_⟩
  · intro eq
    rw [eq] at cast
    change UInt64.size - 1 = oldCount at cast
    omega
  · intro previous before eq
    rw [eq, cast] at before
    omega
  · intro slot within
    have offset := allocated_offset (oldCount + 1) width oldCount.toUInt64 slot
      (by rw [cast]; omega) within fits
    rw [cast] at offset
    exact ⟨offset.1, by rw [offset.1]; omega, offset.2⟩

-- One complete leaf or internal allocation suffices for both its key
-- and its child offsets. The latter has one more slot than the keys.
theorem fresh_internal (rows : Nat) (fits : (rows + 1) * childrenPerRow < UInt64.size) :
    ∀ width ∈ [keysPerRow, childrenPerRow], ∀ slot : UInt64, slot.toNat < width →
      (rows.toUInt64 * width.toUInt64 + slot).toNat = rows * width + slot.toNat := by
  intro width member slot within
  simp only [List.mem_cons, List.not_mem_nil, or_false] at member
  have bound : width ≤ childrenPerRow := by rcases member with rfl | rfl <;> decide
  have positive : 0 < width := by rcases member with rfl | rfl <;> decide
  exact ((fresh_row rows width positive
    (Nat.lt_of_le_of_lt (Nat.mul_le_mul_left _ bound) fits)).2.2.2 slot within).1

-- Updating a flattened arena cell frames every other allocated row and
-- slot, even when the stored value happens to equal a neighboring value.
-- The length equation includes the reserved padding of the last row.
theorem write_allocated_cell (cells : Array E) (rows width : Nat)
    (row slot other offset : UInt64) (value : E)
    (shape : cells.size = rows * width) (fits : cells.size < UInt64.size)
    (allocated : row.toNat < rows) (within : slot.toNat < width)
    (allocatedOther : other.toNat < rows) (withinOther : offset.toNat < width) :
    let addr := fun r s : UInt64 => (r * width.toUInt64 + s).toNat
    (cells.setIfInBounds (addr row slot) value)[addr other offset]? =
      if other = row ∧ offset = slot then some value else cells[addr other offset]? := by
  dsimp only
  have limit : rows * width < UInt64.size := shape ▸ fits
  obtain ⟨r, bound⟩ := allocated_offset rows width row slot allocated within limit
  obtain ⟨q, _⟩ := allocated_offset rows width other offset allocatedOther withinOther limit
  rw [r, q]
  rw [r] at bound
  have inside : row.toNat * width + slot.toNat < cells.size := shape ▸ bound
  by_cases equal : other = row ∧ offset = slot
  · obtain ⟨rfl, rfl⟩ := equal
    simp [Array.getElem?_setIfInBounds_self_of_lt inside]
  · have distinct : row.toNat * width + slot.toNat ≠ other.toNat * width + offset.toNat := by
      intro alias
      have positive : 0 < width := by omega
      have divs := congrArg (· / width) alias
      change (row.toNat * width + slot.toNat) / width = (other.toNat * width + offset.toNat) / width at divs
      rw [Nat.mul_comm row.toNat width, Nat.mul_comm other.toNat width] at divs
      simp [Nat.mul_add_div positive, Nat.div_eq_of_lt within, Nat.div_eq_of_lt withinOther] at divs
      apply equal
      exact ⟨UInt64.toNat_inj.mp divs.symm, UInt64.toNat_inj.mp (by rw [divs] at alias; omega)⟩
    simp [equal, Array.getElem?_setIfInBounds_ne distinct]

-- An allocator appends a complete padding row before any occupied cell is
-- copied into it. Readback holds even when old cells contain the fill value.
theorem append_padding (cells : Array E) (rows width : Nat) (fill : E)
    (shape : cells.size = rows * width) :
    let out := cells ++ Array.replicate width fill
    out.size = (rows + 1) * width ∧
    (∀ i < cells.size, out[i]? = cells[i]?) ∧
    ∀ j < width, out[rows * width + j]? = some fill := by
  simp only [Array.size_append, Array.size_replicate, Nat.add_mul, Nat.one_mul]
  refine ⟨by rw [shape], ?_, ?_⟩
  · intro i inside
    simp [Array.getElem?_append, inside]
  · intro j inside
    simp [shape, inside]

end Vesper.BTreeArenaWords
