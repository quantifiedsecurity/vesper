namespace Vesper

theorem test_table_names_are_exact (name : String) :
    is_test_table_name name = true ↔
      name = "dev-dependencies" ∨ name = "test-sandbox" ∨
      name = "test-containers" ∨ name = "test-artifacts" := by
  simp [is_test_table_name]
  split <;> simp_all

end Vesper
