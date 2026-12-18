import BracketExtracted

namespace Vesper.BracketCorrespondence

theorem pass_markers (kind : UInt8) :
    pass_marker kind = true ↔
      kind = k_in ∨ kind = k_inout ∨ kind = k_sink ∨ kind = k_out ∨ kind = k_escrow := by
  simp [pass_marker, Id.run, pure]
  grind

def packed (text : String) : UInt64 :=
  text.toUTF8.data.foldr (fun byte rest => rest * 256 + byte.toUInt64) 0

def wireNames : List String := ["u16le", "u32le", "u64le", "u16be", "u32be", "u64be"]

theorem wire_spellings (w : UInt64) :
    wire_spelling w = true ↔ ∃ name ∈ wireNames, packed name = w := by
  have words : wireNames.map packed =
      [435607187829, 435606926197, 435607058037, 435439415669, 435439154037, 435439285877] := by
    decide
  rw [← List.mem_map, words]
  simp [wire_spelling, Id.run, pure]
  grind

theorem wire_tag (name : String) (mem : name ∈ wireNames) :
    lower_word_of (packed name) = w_wire_type := by
  have yes := (wire_spellings _).mpr ⟨name, mem, rfl⟩
  simp only [lower_word_of, «$block_lower_word_of_0», yes, ↓reduceIte, Id.run, pure]

theorem argument_word (word : UInt8) :
    is_argument_word word = true ↔
      is_primitive_word word = true ∨ word = w_wire_type := by
  simp [is_argument_word, Id.run, pure]
  grind

theorem dynamic_head (second third : UInt8) :
    dyn_trait_start second third = true ↔
      second = k_upper ∨ second = k_at ∨
        (second = k_lower ∨ second = k_self_kw) ∧ third = k_colon_colon := by
  simp [dyn_trait_start, Id.run, pure]
  grind

def FloatConstructor (word second third tail : UInt8) : Prop :=
  is_float_kind_word word = true ∧ second = k_colon_colon ∧
    third = k_lower ∧ tail = w_from_bits

theorem lower_head (second third word tail : UInt8) :
    generic_arguments k_lower second third word tail = true ↔
      second = k_colon ∨
      (word = w_super ∧ second = k_colon_colon) ∨
      (word = w_dyn ∧ dyn_trait_start second third = true) ∨
      (is_argument_word word = true ∧ ¬ FloatConstructor word second third tail) := by
  simp [generic_arguments, FloatConstructor, Id.run, pure]
  grind

theorem other_head (first second third word tail : UInt8) (other : first ≠ k_lower) :
    generic_arguments first second third word tail = true ↔
      first = k_upper ∨ first = k_l_bracket ∨ first = k_fn ∨ first = k_at ∨
      (first = k_eff ∧ (second = k_lower ∨ second = k_l_bracket)) ∨
      ((first = k_copy ∨ first = k_affine ∨ first = k_linear) ∧ second = k_fn) ∨
      (first = k_self_kw ∧ second = k_colon_colon) := by
  simp [generic_arguments, is_mode_kind, other, Id.run, pure]
  grind

theorem wire_argument (name : String) (mem : name ∈ wireNames) (second third tail : UInt8) :
    generic_arguments k_lower second third (lower_word_of (packed name)) tail = true := by
  rw [wire_tag name mem, lower_head]
  exact Or.inr (Or.inr (Or.inr ⟨(argument_word _).mpr (Or.inr rfl),
    fun constructor => (by decide : is_float_kind_word w_wire_type ≠ true) constructor.1⟩))

theorem float_index (word : UInt8) (floating : is_float_kind_word word = true) :
    generic_arguments k_lower k_colon_colon k_lower word w_from_bits = false := by
  have notDyn : word ≠ w_dyn := by
    intro same
    rw [same] at floating
    exact (by decide : is_float_kind_word w_dyn ≠ true) floating
  have notSuper : word ≠ w_super := by
    intro same
    rw [same] at floating
    exact (by decide : is_float_kind_word w_super ≠ true) floating
  apply Bool.eq_false_iff.mpr
  rw [Ne, lower_head]
  simp [FloatConstructor, floating, notDyn, notSuper,
    show k_colon_colon ≠ k_colon from by decide]

theorem float_argument (word second third tail : UInt8) (floating : is_float_kind_word word = true)
    (plain : second ≠ k_colon_colon) :
    generic_arguments k_lower second third word tail = true := by
  rw [lower_head]
  refine Or.inr (Or.inr (Or.inr ⟨(argument_word _).mpr (Or.inl ?_), fun c => plain c.2.1⟩))
  simp [is_float_kind_word, Id.run, pure] at floating
  simp [is_primitive_word, Id.run, pure]
  grind

theorem dynamic_path (second third tail : UInt8)
    (root : second = k_lower ∨ second = k_self_kw) :
    generic_arguments k_lower second third w_dyn tail = true ↔ third = k_colon_colon := by
  rw [lower_head, dynamic_head]
  rcases root with rfl | rfl <;> simp [show w_dyn ≠ w_super from by decide,
    show is_argument_word w_dyn = false from by decide, k_lower, k_upper, k_self_kw, k_colon, k_at]

end Vesper.BracketCorrespondence
