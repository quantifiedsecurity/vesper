namespace Vesper.ArenaCorrespondence

variable {α : Type}

def symbolPos (offsets : Array UInt64) (i : Nat) : UInt64 :=
  offsets[i]?.getD 0

abbrev SpanAt (offsets : Array UInt64) (text : Array UInt8) (count : UInt64) (id : UInt32)
    (size : Nat) : Prop :=
  let i := id.toNat
  let start := symbolPos offsets i
  let stop := symbolPos offsets (i + 1)
  i < count.toNat ∧ i + 1 < offsets.size.toUInt64.toNat ∧
    stop.toNat = start.toNat + size ∧ stop.toNat ≤ text.size.toUInt64.toNat

def Spells (offsets : Array UInt64) (text : Array UInt8) (count : UInt64) (id : UInt32)
    (word : Array UInt8) : Prop :=
  let start := (symbolPos offsets id.toNat).toNat
  SpanAt offsets text count id word.size ∧
    text.extract start (start + word.size) = word

theorem unwrap_exact (x : Option α) (fallback : α) :
    «Option::unwrap_or» x fallback = x.getD fallback := by
  cases x <;> rfl

theorem index_widen (id : UInt32) :
    (UInt64.ofInt (↑id.toNat)).toNat = id.toNat := by
  have bound := id.toBitVec.isLt
  change id.toNat < 2^32 at bound
  simp [UInt64.ofInt]
  omega

theorem row_exact (rows : Array α) (project : α → ArenaNode) (id : UInt32) :
    arena_row rows project id =
      (rows[id.toNat]?.map project).getD ⟨0, 0, 0, 0, 0, 0, 0, 0⟩ := by
  simp [arena_row, Id.run, pure, index_widen]
  cases rows[id.toNat]? <;> rfl

theorem value_exact (rows : Array α) (project : α → ArenaLiteral) (id : UInt32) :
    arena_value rows project id =
      (rows[id.toNat]?.map project).getD ⟨0, false, 0, 0⟩ := by
  simp [arena_value, Id.run, pure, index_widen]
  cases rows[id.toNat]? <;> rfl

theorem span_exact (offsets : Array UInt64) (text : Array UInt8) (count : UInt64)
    (id : UInt32) (size : UInt64) :
    arena_span offsets text count id size =
      (symbolPos offsets id.toNat, decide (SpanAt offsets text count id size.toNat)) := by
  have bound := id.toBitVec.isLt
  change id.toNat < 2^32 at bound
  have next : (id.toNat + 1) % 2^64 = id.toNat + 1 := Nat.mod_eq_of_lt (by omega)
  simp [arena_span, Id.run, pure, unwrap_exact, index_widen, SpanAt, symbolPos,
    UInt64.lt_iff_toNat_lt, UInt64.le_iff_toNat_le, next]
  repeat' split
  all_goals simp_all
  · apply Bool.eq_iff_iff.mpr
    rw [beq_iff_eq, decide_eq_true_eq, ← UInt64.toNat_inj,
      UInt64.toNat_sub_of_le _ _ (UInt64.le_iff_toNat_le.mpr (by assumption))]
    omega
  all_goals omega

def tripleBytes : Nat := 3

theorem triple_exact (text : Array UInt8) (start : UInt64) (a b c : UInt8)
    (inside : start.toNat + tripleBytes ≤ text.size.toUInt64.toNat) :
    arena_triple text start a b c = true ↔
      text.extract start.toNat (start.toNat + tripleBytes) = #[a,b,c] := by
  unfold tripleBytes at inside ⊢
  have max : start.toNat + 3 < 2^64 := Nat.lt_of_le_of_lt inside text.size.toUInt64.toBitVec.isLt
  have len : start.toNat + 3 ≤ text.size := Nat.le_trans inside (Nat.mod_le _ _)
  have match3 : text.extract start.toNat (start.toNat + 3) =
      #[text[start.toNat]?.getD 0, text[start.toNat + 1]?.getD 0, text[start.toNat + 2]?.getD 0] := by
    apply Array.ext
    · rw [Array.size_extract_of_le len]
      simp
    intro i hi hj
    have three : i = 0 ∨ i = 1 ∨ i = 2 := by simp at hj; omega
    rcases three with rfl | rfl | rfl <;>
      simp [Array.getElem?_eq_getElem (show start.toNat < text.size by omega),
        Array.getElem?_eq_getElem (show start.toNat + 1 < text.size by omega),
        Array.getElem?_eq_getElem (show start.toNat + 2 < text.size by omega)]
  rw [match3]
  have next : (start.toNat + 1) % 2^64 = start.toNat + 1 := Nat.mod_eq_of_lt (by omega)
  have last : (start.toNat + 2) % 2^64 = start.toNat + 2 := Nat.mod_eq_of_lt (by omega)
  simp [arena_triple, Id.run, pure, unwrap_exact, next, last]
  grind

theorem u64_name_exact (offsets : Array UInt64) (text : Array UInt8) (count : UInt64)
    (id : UInt32) :
    arena_u64_name offsets text count id = true ↔ Spells offsets text count id "u64".toUTF8.data := by
  simp [arena_u64_name, Id.run, pure, span_exact, Spells]
  rw [show "u64".utf8ByteSize = tripleBytes from rfl]
  unfold SpanAt
  split
  · rename_i valid
    rw [triple_exact _ _ _ _ _ (by simpa [tripleBytes, valid.2.2.1] using valid.2.2.2)]
    exact ⟨fun h => ⟨valid, h⟩, fun h => h.2⟩
  · rename_i invalid
    exact ⟨fun h => by contradiction, fun h => False.elim (invalid h.1)⟩

def HasSuffix (node : UInt32 → ArenaNode) (offsets : Array UInt64) (text : Array UInt8)
    (count : UInt64) (id : UInt32) (unary literal : UInt8) : Prop :=
  let suffix := node id
  let operand := node suffix.b
  suffix.kind = unary ∧ operand.kind = literal ∧ operand.start = operand.end ∧
    Spells offsets text count suffix.a "widen_u64".toUTF8.data

def widenPrefixBytes : Nat := 6
def markerBytes : Nat := 9

theorem marker_exact (text : Array UInt8) (start : UInt64)
    (inside : start.toNat + markerBytes ≤ text.size.toUInt64.toNat) :
    (arena_triple text start ('w'.toNat.toUInt8) ('i'.toNat.toUInt8) ('d'.toNat.toUInt8) = true ∧
     arena_triple text (start + tripleBytes.toUInt64) ('e'.toNat.toUInt8) ('n'.toNat.toUInt8) ('_'.toNat.toUInt8) = true ∧
     arena_triple text (start + widenPrefixBytes.toUInt64) ('u'.toNat.toUInt8) ('6'.toNat.toUInt8) ('4'.toNat.toUInt8) = true) ↔
    text.extract start.toNat (start.toNat + markerBytes) = "widen_u64".toByteArray.data := by
  have pair : tripleBytes + tripleBytes = widenPrefixBytes := rfl
  have full : widenPrefixBytes + tripleBytes = markerBytes := rfl
  have max : start.toNat + markerBytes < 2^64 := Nat.lt_of_le_of_lt inside text.size.toUInt64.toBitVec.isLt
  have mid : (start + tripleBytes.toUInt64).toNat = start.toNat + tripleBytes := by
    rw [UInt64.toNat_add]; exact Nat.mod_eq_of_lt (by change start.toNat + tripleBytes < 2^64; omega)
  have last : (start + widenPrefixBytes.toUInt64).toNat = start.toNat + widenPrefixBytes := by
    rw [UInt64.toNat_add]; exact Nat.mod_eq_of_lt (by change start.toNat + widenPrefixBytes < 2^64; omega)
  rw [triple_exact _ _ _ _ _ (by omega), triple_exact _ _ _ _ _ (by omega),
    triple_exact _ _ _ _ _ (by omega), mid, last]
  constructor
  · rintro ⟨first, second, third⟩
    have appended := congr (congrArg (fun x y => x ++ y) (congr
      (congrArg (fun x y => x ++ y) first) second)) third
    rw [Nat.add_assoc, pair, Nat.add_assoc, full,
      Array.extract_append_extract, Nat.min_eq_left (by omega), Nat.max_eq_right (by omega),
      Array.extract_append_extract, Nat.min_eq_left (by omega), Nat.max_eq_right (by omega)] at appended
    exact appended
  · intro eq
    have first := congrArg (fun x => x.extract 0 tripleBytes) eq
    have second := congrArg (fun x => x.extract tripleBytes widenPrefixBytes) eq
    have third := congrArg (fun x => x.extract widenPrefixBytes markerBytes) eq
    simp only [Array.extract_extract, Nat.add_zero, Nat.min_eq_left (show start.toNat + tripleBytes ≤ start.toNat + markerBytes by omega),
      Nat.min_eq_left (show start.toNat + widenPrefixBytes ≤ start.toNat + markerBytes by omega), Nat.min_self] at first second third
    exact ⟨first, second, third⟩

theorem suffix_exact (node : UInt32 → ArenaNode) (offsets : Array UInt64) (text : Array UInt8)
    (count : UInt64) (id : UInt32) (unary literal : UInt8) :
    arena_suffix node offsets text count id unary literal = true ↔
      HasSuffix node offsets text count id unary literal := by
  simp [arena_suffix, arena_marker, Id.run, pure, span_exact, HasSuffix, Spells]
  rw [show "widen_u64".utf8ByteSize = markerBytes from rfl]
  have branch (p : Prop) [Decidable p] (b : Bool) : (if p then b else false) = true ↔
      p ∧ b = true := by by_cases h : p <;> simp [h]
  simp only [branch]
  constructor
  · rintro ⟨op, value, span, valid, result⟩
    have inside := valid.2.2.2
    rw [valid.2.2.1] at inside
    exact ⟨op, value, span, valid, (marker_exact _ _ inside).mp result⟩
  · rintro ⟨op, value, span, valid, result⟩
    have inside := valid.2.2.2
    rw [valid.2.2.1] at inside
    exact ⟨op, value, span, valid, (marker_exact _ _ inside).mpr result⟩

theorem checked_word_exact (node : NodeAt) (lit : LiteralAt) (ty : TypeAt) (tags : ArenaSyntax)
    (offsets : Array UInt64) (text : Array UInt8) (count : UInt64) (id : UInt32)
    (unary literal : UInt8) (word : UInt64) :
    arena_checked_word node lit ty tags offsets text count id unary literal = some word ↔
      HasSuffix node offsets text count id unary literal ∧ WordAt node lit ty tags id word := by
  rw [← word_exact, ← suffix_exact]
  simp [arena_checked_word, Id.run, pure]
  cases arena_word node lit ty tags id <;> grind

theorem checked_word_read {node : NodeAt} {lit : LiteralAt} {ty : TypeAt} {tags : ArenaSyntax}
    {offsets : Array UInt64} {text : Array UInt8} {count : UInt64} {id : UInt32}
    {unary literal : UInt8} {word : UInt64}
    (read : arena_checked_word node lit ty tags offsets text count id unary literal = some word) :
    arena_word node lit ty tags id = (word, true) :=
  (word_exact ..).mpr ((checked_word_exact ..).mp read).2

variable {Expr Lit : Type}

def StoredWord (rows : Array Expr) (project : Expr → ArenaNode)
    (values : Array Lit) (decode : Lit → ArenaLiteral)
    (ty : TypeAt) (tags : ArenaSyntax) (offsets : Array UInt64) (text : Array UInt8)
    (count : UInt64) (id : UInt32) (unary literal : UInt8) (word : UInt64) : Prop :=
  ∃ operator operand value,
    rows[id.toNat]? = some operator ∧ rows[(project operator).b.toNat]? = some operand ∧
    values[(project operand).a.toNat]? = some value ∧
    (project operator).kind = unary ∧ (project operand).kind = literal ∧
    (project operand).start = (project operand).end ∧
    Spells offsets text count (project operator).a "widen_u64".toUTF8.data ∧
    ty (project operator).start (project operator).end = tags.word_type ∧
    (decode value).kind = tags.integer_kind ∧ (decode value).neg = false ∧
    (decode value).hi = 0 ∧ (decode value).bits = word

/-- The actual expression and literal arrays supply the three indices.
Neither a missing row nor the sentinel row returned for it is a witness. -/
theorem stored_word_exact (rows : Array Expr) (project : Expr → ArenaNode)
    (values : Array Lit) (decode : Lit → ArenaLiteral)
    (ty : TypeAt) (tags : ArenaSyntax) (offsets : Array UInt64) (text : Array UInt8)
    (count : UInt64) (id : UInt32) (unary literal : UInt8) (word : UInt64)
    (opTag : unary ≠ 0) (exprTag : literal ≠ 0) (litTag : tags.integer_kind ≠ 0) :
    arena_checked_word (arena_row rows project) (arena_value values decode) ty tags
      offsets text count id unary literal = some word ↔
    StoredWord rows project values decode ty tags offsets text count id unary literal word := by
  rw [checked_word_exact]
  constructor
  · intro found
    unfold HasSuffix WordAt at found
    cases first : rows[id.toNat]? with
    | none => simp [row_exact, first, Ne.symm opTag] at found
    | some operator =>
      cases second : rows[(project operator).b.toNat]? with
      | none => simp [row_exact, first, second, Ne.symm exprTag] at found
      | some operand =>
        cases third : values[(project operand).a.toNat]? with
        | none => simp [row_exact, value_exact, first, second, third, Ne.symm litTag] at found
        | some value =>
          refine ⟨operator, operand, value, first, second, third, ?_⟩
          simpa [row_exact, value_exact, first, second, third, and_assoc] using found
  · rintro ⟨operator, operand, value, first, second, third, facts⟩
    simpa [HasSuffix, WordAt, row_exact, value_exact, first, second, third, and_assoc] using facts

theorem checked_words {node : NodeAt} {lit : LiteralAt} {ty : TypeAt} {tags : ArenaSyntax}
    {offsets : Array UInt64} {text : Array UInt8} {count : UInt64}
    {call : ArenaCall} {limitId : UInt32} {unary literal : UInt8}
    {cursor limit bytes : UInt64}
    (initial : arena_checked_word node lit ty tags offsets text count call.cursor unary literal =
      some cursor)
    (capacity : arena_checked_word node lit ty tags offsets text count limitId unary literal =
      some limit)
    (payload : arena_checked_word node lit ty tags offsets text count call.amount unary literal =
      some bytes) :
    arena_word node lit ty tags call.cursor = (cursor, true) ∧
    arena_word node lit ty tags limitId = (limit, true) ∧
    arena_word node lit ty tags call.amount = (bytes, true) ∧
    HasSuffix node offsets text count call.cursor unary literal ∧
    HasSuffix node offsets text count limitId unary literal ∧
    HasSuffix node offsets text count call.amount unary literal :=
  ⟨checked_word_read initial, checked_word_read capacity, checked_word_read payload,
    ((checked_word_exact ..).mp initial).1, ((checked_word_exact ..).mp capacity).1,
    ((checked_word_exact ..).mp payload).1⟩

end Vesper.ArenaCorrespondence
