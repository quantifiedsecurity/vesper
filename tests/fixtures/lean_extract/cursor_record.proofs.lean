namespace VesperProofs.CursorRecord

theorem emitted_tok (kind start finish : Int64) :
    Vesper.tok kind start finish = { kind := kind, start := start, «end» := finish } := rfl

theorem swapped_token_bounds_witness :
    (Vesper.tok 0 0 1).start ≠ (Vesper.tok 0 1 0).start := by decide

/-- The emitted reader returns the kind of the current token. -/
theorem emitted_kind (cursor : Vesper.P) : Vesper.kind cursor = cursor.cur.kind := rfl

theorem kind_observation (cursor : Vesper.P) (observe : Int64 → Bool) :
    observe (Vesper.kind cursor) = observe cursor.cur.kind := by
  rw [emitted_kind]

/-- A cursor can have different values in its kind and start fields. -/
theorem wrong_field_witness : ∃ cursor : Vesper.P, Vesper.kind cursor ≠ cursor.cur.start := by
  refine ⟨⟨0, ⟨1, 0, 0⟩, 0, false, false, false, 0⟩, ?_⟩
  decide

/-- The emitted movement test compares the positions independently of operand order. -/
theorem emitted_ate (before after : Vesper.P) :
    Vesper.ate before after = (before.pos != after.pos) := by
  change (after.pos != before.pos) = _
  exact bne_comm

theorem position_equality_mutation (cursor : Vesper.P) :
    Vesper.ate cursor cursor ≠ (cursor.pos == cursor.pos) := by
  simp [emitted_ate]

/-- The emitted token test uses the pure kind selector and leaves the effects unused. -/
theorem emitted_at [Monad m] [Vesper.Effect_Fail Vesper.Diag m]
    [Vesper.Effect_Fail Vesper.ArithOverflow m] (cursor : Vesper.P) (expected : Int64) :
    Vesper.at (m := m) cursor expected = pure (cursor.cur.kind == expected) := rfl

/-- The emitted end-aware reader accepts the expected token or the EOF tag. -/
theorem emitted_at_end (cursor : Vesper.P) (expected : Int64) :
    Vesper.at_end cursor expected =
      ((cursor.cur.kind == expected) || (cursor.cur.kind == 70)) := by
  change (if cursor.cur.kind == expected then true else cursor.cur.kind == 70) = _
  cases (cursor.cur.kind == expected) <;> rfl

/-- The extracted cursor classifier recognizes exactly the ten lexer tags. -/
theorem emitted_at_literal (kind : Int64) :
    Vesper.at_literal kind =
      ((kind == 5) || (kind == 6) || (kind == 7) || (kind == 30) || (kind == 31) ||
        (kind == 99) || (kind == 100) || (kind == 103) || (kind == 101) || (kind == 102)) := by
  have runOr (p : Prop) [Decidable p] (rest : Id Bool) :
      (if p then pure true else rest).run = (decide p || rest.run) := by
    by_cases holds : p <;> simp [holds]
  have eqTag (tag : Int64) : decide (kind = tag) = (kind == tag) := by
    apply Bool.eq_iff_iff.mpr
    simp
  simp [Vesper.at_literal, Bool.or_assoc, runOr, eqTag, Vesper.float_kind, Vesper.int_kind,
    Vesper.string_kind, Vesper.true_kind, Vesper.false_kind, Vesper.character_kind,
    Vesper.byte_kind, Vesper.byte_string_kind, Vesper.suffixed_integer_kind, Vesper.suffixed_float_kind]

/-- Explicit mutable and sink tokens select their pass modes, with an ordinary
input pass as the default for every other token kind. -/
theorem emitted_c_pass (kind : Int64) :
    Vesper.c_pass kind = if kind = 20 then 1 else if kind = 21 then 2 else 0 := by
  by_cases inoutTag : kind = 20 <;> by_cases sinkTag : kind = 21 <;>
    simp [Vesper.c_pass, Vesper.inout_kind, Vesper.sink_kind, Vesper.c_inout_pass,
      Vesper.c_sink_pass, Vesper.c_in_pass, inoutTag, sinkTag]

/-- The lower-name tag and all seven Stage 1 primitive type names are exact. -/
theorem emitted_primitive (kind word : Int64) :
    Vesper.primitive kind word =
      ((kind == 4) && ((word == 0x7538) || (word == 0x753332) || (word == 0x753634) ||
        (word == 0x693634) || (word == 0x663332) || (word == 0x663634) || (word == 0x626f6f6c))) := by
  have runOr (p : Prop) [Decidable p] (rest : Id Bool) :
      (if p then pure true else rest).run = (decide p || rest.run) := by
    by_cases holds : p <;> simp [holds]
  have eqTag (value tag : Int64) : decide (value = tag) = (value == tag) := by
    apply Bool.eq_iff_iff.mpr
    simp
  by_cases lower : kind = 4 <;>
    simp [Vesper.primitive, Vesper.lower_kind, Vesper.u8_word, Vesper.u32_word, Vesper.u64_word,
      Vesper.i64_word, Vesper.f32_word, Vesper.f64_word, Vesper.bool_word, lower, runOr, eqTag,
      Bool.or_assoc]

end VesperProofs.CursorRecord
