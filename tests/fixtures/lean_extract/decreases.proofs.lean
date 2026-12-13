namespace VesperProofs.Decreases
open Vesper

theorem advance_spec (remaining acc : UInt64) :
    advance remaining acc = acc + remaining := by
  induction remaining, acc using advance.induct with
  | case1 n a ih =>
    rw [advance]
    by_cases h : n = 0
    · simp [h]
    · simp [h] at ih
      simp [h, ih, UInt64.add_assoc]
      rw [UInt64.add_comm 1, UInt64.sub_add_cancel]

theorem measure_position (acc remaining : UInt64) :
    advance_last acc remaining = advance remaining acc := by
  induction acc, remaining using advance_last.induct with
  | case1 a n ih =>
    rw [advance_last, advance]
    by_cases h : n = 0
    · simp [h]
    · simp [h] at ih
      simp [h, ih]

theorem main_value : Vesper.main = 42 := by
  simp [Vesper.main, advance_spec]

end VesperProofs.Decreases
