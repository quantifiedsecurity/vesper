namespace Vesper.ArenaCorrespondence
open _root_.Lookup.Vesper.InternerProof

def emptyBase : Base :=
  ⟨fun _ _ _ _ _ => false, fun _ _ _ _ _ => false,
    fun _ _ _ _ => 0, fun _ _ _ _ => 0, fun _ _ _ _ => 0⟩

/-- Both generated modules use the same five Interner fields. -/
def lookupTable (t : Interner) : Lookup.Vesper.Interner :=
  ⟨t.text, t.starts, t.hashes, t.slots, t.mask⟩

theorem bytes_match (t q : Array UInt8) (i : Nat) (bound : i + q.size ≤ t.size) :
    t.extract i (i + q.size) = q ↔ MatchFrom t q i 0 := by
  constructor
  · intro eq j _ lt
    have byte := congrArg (fun b : Array UInt8 => b[j]?) eq
    rw [Array.getElem?_extract, Nat.min_eq_left bound, Nat.add_sub_cancel_left, ite_eq_left lt] at byte
    exact byte
  · intro bytes
    apply Array.ext
    · rw [Array.size_extract_of_le bound]
      simp
    intro j left right
    have byte := bytes j (Nat.zero_le _) right
    have get := Array.getElem?_eq_getElem (xs := t.extract i (i+q.size)) left
    rw [Array.getElem?_extract] at get
    rw [Nat.min_eq_left bound, Nat.add_sub_cancel_left, ite_eq_left right, byte,
      Array.getElem?_eq_getElem right] at get
    exact Option.some.inj get.symm

end Vesper.ArenaCorrespondence
