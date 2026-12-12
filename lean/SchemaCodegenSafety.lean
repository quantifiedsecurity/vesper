/-! Operational models for Chapter 11. The authority check takes the effect
rows of generated declarations as input. The wire model concerns field numbers
inside one Protobuf message lineage. -/
namespace Vesper.SchemaCodegenSafety

abbrev EffectId := Nat
abbrev TagNum := Nat

structure CodegenStepSpec where
  emitsEffects : List EffectId
  declEffects : List (List EffectId)

def mount (pkgCeiling handWritten : List EffectId) (step : CodegenStepSpec) :
    Option (List EffectId) :=
  let generated := step.declEffects.flatten
  if handWritten.all pkgCeiling.contains &&
      generated.all (fun effect => step.emitsEffects.contains effect && pkgCeiling.contains effect)
  then some (handWritten ++ generated)
  else none

theorem codegen_authority_non_amplification
    (pkgCeiling handWritten : List EffectId) (step : CodegenStepSpec)
    (mounted : List EffectId) (accepted : mount pkgCeiling handWritten step = some mounted) :
    (∀ effect ∈ mounted, effect ∈ pkgCeiling) ∧
    (∀ effect ∈ step.declEffects.flatten, effect ∈ step.emitsEffects) := by
  dsimp only [mount] at accepted
  split at accepted <;> try contradiction
  rename_i admitted
  injection accepted with result
  subst mounted
  simp only [Bool.and_eq_true, List.all_eq_true, List.contains_iff_mem] at admitted
  refine ⟨?_, fun effect h => (admitted.2 effect h).1⟩
  intro effect h
  rcases List.mem_append.mp h with hand | generated
  · exact admitted.1 effect hand
  · exact (admitted.2 effect generated).2

structure DescriptorHistory where
  activeTags : List TagNum
  reservedTags : List TagNum

def tagLimit : TagNum := 2 ^ 29
def internalTagFirst : TagNum := 19000
def internalTagLast : TagNum := 19999

def allocateTag (hist : DescriptorHistory) (tag : TagNum) : Option DescriptorHistory :=
  if 0 < tag ∧ tag < tagLimit ∧ (tag < internalTagFirst ∨ internalTagLast < tag) ∧
      tag ∉ hist.activeTags ∧ tag ∉ hist.reservedTags then
    some { hist with activeTags := tag :: hist.activeTags }
  else none

def retireTag (hist : DescriptorHistory) (tag : TagNum) : Option DescriptorHistory :=
  if tag ∈ hist.activeTags then
    some ⟨hist.activeTags.filter (· != tag), tag :: hist.reservedTags⟩
  else none

def WireDisjoint (hist : DescriptorHistory) : Prop :=
  ∀ tag ∈ hist.activeTags, tag ∉ hist.reservedTags

theorem reserved_tag_wire_disjointness (hist next : DescriptorHistory) (newTag : TagNum)
    (disjoint : WireDisjoint hist) (accepted : allocateTag hist newTag = some next) :
    WireDisjoint next ∧ ∀ retired ∈ hist.reservedTags, newTag ≠ retired := by
  unfold allocateTag at accepted
  split at accepted <;> try contradiction
  rename_i fresh
  injection accepted with result
  subst next
  refine ⟨?_, ?_⟩
  · intro tag h
    rcases List.mem_cons.mp h with rfl | old
    · exact fresh.2.2.2.2
    · exact disjoint tag old
  · intro retired h equal
    subst retired
    exact fresh.2.2.2.2 h

theorem retire_preserves_wire_disjointness (hist next : DescriptorHistory) (tag : TagNum)
    (disjoint : WireDisjoint hist) (accepted : retireTag hist tag = some next) :
    WireDisjoint next := by
  unfold retireTag at accepted
  split at accepted <;> try contradiction
  injection accepted with result
  subst next
  intro active h reserved
  have kept := List.mem_filter.mp h
  rcases List.mem_cons.mp reserved with equal | old
  · subst active
    simp at kept
  · exact disjoint active kept.1 old

inductive Revision : DescriptorHistory → DescriptorHistory → Prop where
  | allocate (h : allocateTag hist tag = some next) : Revision hist next
  | retire (h : retireTag hist tag = some next) : Revision hist next

inductive Revisions : DescriptorHistory → DescriptorHistory → Prop where
  | refl : Revisions hist hist
  | step : Revisions hist current → Revision current next → Revisions hist next

theorem revisions_preserve_reservations {hist next : DescriptorHistory}
    (disjoint : WireDisjoint hist) (steps : Revisions hist next) :
    WireDisjoint next ∧ ∀ tag ∈ hist.reservedTags, tag ∈ next.reservedTags := by
  induction steps with
  | refl => exact ⟨disjoint, fun _ h => h⟩
  | @step current next _ revision ih =>
      cases revision with
      | allocate h =>
          refine ⟨(reserved_tag_wire_disjointness _ _ _ ih.1 h).1, ?_⟩
          unfold allocateTag at h
          split at h <;> try contradiction
          injection h with result
          subst next
          exact ih.2
      | retire h =>
          refine ⟨retire_preserves_wire_disjointness _ _ _ ih.1 h, ?_⟩
          unfold retireTag at h
          split at h <;> try contradiction
          injection h with result
          subst next
          exact fun tag old => List.mem_cons_of_mem _ (ih.2 tag old)

private def original : DescriptorHistory := ⟨[1, 3], [2]⟩
private def retired : DescriptorHistory := ⟨[1], [3, 2]⟩

theorem model_admits_generated_declarations_and_fresh_tags :
    mount [1, 2] [1] ⟨[2], [[2]]⟩ = some [1, 2] ∧
    WireDisjoint original ∧ retireTag original 3 = some retired ∧
    allocateTag retired 4 = some ⟨[4, 1], [3, 2]⟩ := by
  refine ⟨rfl, ?_, rfl, rfl⟩
  intro tag h
  simp [original] at h ⊢
  rcases h with rfl | rfl <;> decide

theorem undeclared_effects_are_rejected :
    mount [1, 2] [1] ⟨[1], [[2]]⟩ = none ∧
    mount [1] [1] ⟨[2], [[2]]⟩ = none := ⟨rfl, rfl⟩

theorem retired_and_invalid_tags_are_rejected :
    allocateTag retired 3 = none ∧
    allocateTag retired internalTagFirst = none ∧
    allocateTag retired tagLimit = none := ⟨rfl, rfl, rfl⟩

end Vesper.SchemaCodegenSafety
