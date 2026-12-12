import Init.Data.List.Basic

/-! Boolean observations of borrowed sequence lengths in record fields. -/
namespace Vesper.CollectionFieldLength

variable {ι : Type} {Element : ι → Type}

theorem observation_iff {α : Type} [DecidableEq α] (actual expected : α) :
    (∀ observe : α → Bool, observe actual = observe expected) ↔ actual = expected := by
  constructor
  · intro same
    have equality := same fun value => decide (value = expected)
    simpa using equality
  · intro same observe
    rw [same]

def read (fields : (field : ι) → List (Element field)) (field : ι) : Nat :=
  (fields field).length

theorem read_same_field (fields : (field : ι) → List (Element field)) (field : ι)
    (observe : Nat → Bool) : observe (read fields field) = observe (fields field).length := rfl

theorem zero_mutation [DecidableEq ι] (field : ι) (item : Element field) :
    ∃ fields : (other : ι) → List (Element other),
      ∃ observe : Nat → Bool, observe 0 ≠ observe (read fields field) := by
  let fields (other : ι) : List (Element other) :=
    if same : other = field then [same.symm ▸ item] else []
  refine ⟨fields, fun count => decide (count = 0), ?_⟩
  simp [read, fields]

end Vesper.CollectionFieldLength

#print axioms Vesper.CollectionFieldLength.observation_iff
#print axioms Vesper.CollectionFieldLength.read_same_field
#print axioms Vesper.CollectionFieldLength.zero_mutation
