namespace Vesper

theorem test_table_names_are_exact (name : String) :
    is_test_table_name name = true ↔
      name = "dev-dependencies" ∨ name = "test-sandbox" ∨
      name = "test-containers" ∨ name = "test-artifacts" := by
  simp [is_test_table_name]
  split <;> simp_all

theorem omitted_fields_are_exact (root table : Bool) (name : String) :
    omit_unknown_field root table name = true ↔
      root = true ∧ table = true ∧ (name = "dev-dependencies" ∨ name = "test-sandbox" ∨
      name = "test-containers" ∨ name = "test-artifacts") := by
  cases root <;> cases table <;> simp [omit_unknown_field, test_table_names_are_exact]

-- A skipped entry preserves the entire decoder state, including output and errors.
-- The suffix can contain any production fields and can use any decoding transition.
theorem omitted_entry_preserves_fold {Entry State : Type} (root table : Entry → Bool)
    (name : Entry → String) (decode : State → Entry → State) (initial : State)
    (before after : List Entry) (entry : Entry)
    (skip : omit_unknown_field (root entry) (table entry) (name entry) = true) :
    let step := fun state item =>
      if omit_unknown_field (root item) (table item) (name item) then state else decode state item
    (before ++ entry :: after).foldl step initial = (before ++ after).foldl step initial := by
  simp [List.foldl_append, skip]

end Vesper
