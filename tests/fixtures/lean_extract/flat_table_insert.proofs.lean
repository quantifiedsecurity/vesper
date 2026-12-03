namespace FlatTableInsert
open Vesper

-- A hit selects the actual affine replacement routine. A miss appends to
-- the dense value array. flat_steps checks that the production driver issues
-- precisely these operations at the position decoded from the found slot
-- or the old dense length, respectively.
def install (values : Array V) (found : Option UInt64) (value : V) :
    Option V × Array V :=
  match found with
  | some entry => replace_binding values entry value
  | none => (none, values.push value)

-- Arbitrary payloads are compared by logical identity, with no Eq on V.
-- After either path the selected position reads back the input, the return
-- denotes the previous lookup, and every other dense position is unchanged.
theorem insert_readback (values : Array V) (found : Option UInt64) (value : V)
    (valid : ∀ i, found = some i → i.toNat < values.size)
    (room : values.size < UInt64.size) :
    let (previous, updated) := install values found value
    let e := (found.getD values.size.toUInt64).toNat
    updated[e]? = some value ∧ previous = found.bind (fun i => values[i.toNat]?) ∧
      ∀ j, j ≠ e → updated[j]? = values[j]? := by
  cases found with
  | none =>
    have fresh : values.size.toUInt64.toNat = values.size := Nat.mod_eq_of_lt room
    simp [install, fresh, Array.getElem?_push]
    intro j apart same
    exact (apart same).elim
  | some i =>
    have bound := valid i rfl
    simp [install, replace_binding, Id.run, pure, bound]
    intro j apart
    exact Array.getElem?_setIfInBounds_ne (Ne.symm apart)

end FlatTableInsert
