namespace Vesper.ArenaCorrespondence

def midpoint (lo hi : UInt64) := lo + ((hi - lo) >>> (1 : UInt64))

theorem step_empty (get : Array TypeRow → UInt64 → Option TypeRow) (rows : Array TypeRow) (s e : UInt32)
    (lo hi : UInt64) (r : UInt8) (h : hi ≤ lo) :
    search_step get rows s e ⟨lo, hi, r⟩ = none := by
  simp [search_step, Id.run, pure, h]

theorem step_get (get : Array TypeRow → UInt64 → Option TypeRow) (rows : Array TypeRow) (s e : UInt32)
    (lo hi : UInt64) (r : UInt8) (h : lo < hi) :
    search_step get rows s e ⟨lo, hi, r⟩ =
      match get rows (midpoint lo hi) with
      | none => none
      | some row =>
        if row.start = s ∧ row.end = e then some ⟨midpoint lo hi, midpoint lo hi, row.code⟩
        else if row.start < s ∨ row.start = s ∧ row.end < e then some ⟨midpoint lo hi + 1, hi, 0⟩
        else some ⟨lo, midpoint lo hi, 0⟩ := by
  have hne : ¬ hi ≤ lo := by simp only [UInt64.lt_iff_toNat_lt, UInt64.le_iff_toNat_le] at *; omega
  simp [search_step, advance_span, Id.run, pure, hne, midpoint]
  cases get rows (lo + ((hi - lo) >>> (1 : UInt64))) with
  | none => rfl
  | some row =>
    by_cases hs : row.start = s
    · by_cases he : row.end = e <;> simp [hs, he]
    · simp [hs]

theorem midpoint_bounds (lo hi : UInt64) (h : lo < hi) :
    lo ≤ midpoint lo hi ∧ midpoint lo hi < hi ∧
    (midpoint lo hi).toNat - lo.toNat ≤ (hi.toNat - lo.toNat) / 2 ∧
    hi.toNat - (midpoint lo hi + 1).toNat ≤ (hi.toNat - lo.toNat) / 2 ∧
    midpoint lo hi + 1 ≤ hi ∧ midpoint lo hi < midpoint lo hi + 1 := by
  rw [UInt64.lt_iff_toNat_lt] at h
  have lt := hi.toNat_lt
  have le : lo ≤ hi := UInt64.le_iff_toNat_le.mpr (by omega)
  have m : (midpoint lo hi).toNat = lo.toNat + (hi.toNat - lo.toNat) / 2 := by
    rw [midpoint, UInt64.toNat_add, UInt64.toNat_shiftRight, UInt64.toNat_sub_of_le _ _ le,
        Nat.shiftRight_eq_div_pow, Nat.mod_eq_of_lt]
    · rfl
    · change lo.toNat + (hi.toNat - lo.toNat) / 2 < 2^64
      omega
  have i : (midpoint lo hi + 1).toNat = (midpoint lo hi).toNat + 1 := by
    rw [UInt64.toNat_add, Nat.mod_eq_of_lt]
    · rfl
    · change (midpoint lo hi).toNat + 1 < 2^64
      omega
  simp only [UInt64.lt_iff_toNat_lt, UInt64.le_iff_toNat_le]
  omega

def SpanWitness (get : UInt64 → Option TypeRow) (lo hi : UInt64)
    (s e : UInt32) (v : UInt8) : Prop :=
  ∃ i, lo ≤ i ∧ i < hi ∧ get i = some ⟨s, e, v⟩

def SpanTable (get : UInt64 → Option TypeRow) (lo hi : UInt64) : Prop :=
  (∀ i, lo ≤ i → i < hi → ∃ row, get i = some row) ∧
    ∀ i j a b, lo ≤ i → i ≤ j → j < hi → get i = some a → get j = some b →
      a.start < b.start ∨ a.start = b.start ∧ a.end ≤ b.end

theorem hit_result (get : Array TypeRow → UInt64 → Option TypeRow) (rows : Array TypeRow) (s e : UInt32)
    (mid fuel : UInt64) (code : UInt8) :
    (span_search (fun rs => search_step get rs s e) rows fuel ⟨mid, mid, code⟩).result = code := by
  rw [span_search]
  simp [Id.run, bind, pure, step_empty get rows s e mid mid code (by simp)]

private theorem restrict_table {get : UInt64 → Option TypeRow} {lo hi l u : UInt64}
    (t : SpanTable get lo hi) (hl : lo ≤ l) (hu : u ≤ hi) : SpanTable get l u := by
  constructor
  · exact fun i a b => t.1 i (UInt64.le_trans hl a) (UInt64.lt_of_lt_of_le b hu)
  · exact fun i j a b il ij ju => t.2 i j a b (UInt64.le_trans hl il) ij (UInt64.lt_of_lt_of_le ju hu)

private theorem widen_witness {get : UInt64 → Option TypeRow} {lo hi l u : UInt64}
    {s e : UInt32} {v : UInt8} (hl : lo ≤ l) (hu : u ≤ hi)
    (w : SpanWitness get l u s e v) : SpanWitness get lo hi s e v := by
  obtain ⟨i, il, iu, h⟩ := w
  exact ⟨i, UInt64.le_trans hl il, UInt64.lt_of_lt_of_le iu hu, h⟩

private theorem right_witness {get : UInt64 → Option TypeRow} {lo hi m : UInt64}
    {s e : UInt32} {v : UInt8} {row : TypeRow} (t : SpanTable get lo hi)
    (hm : m < hi) (g : get m = some row) (lt : row.start < s ∨ row.start = s ∧ row.end < e)
    (w : SpanWitness get lo hi s e v) : SpanWitness get (m + 1) hi s e v := by
  obtain ⟨i, il, iu, h⟩ := w
  refine ⟨i, ?_, iu, h⟩
  have mi : ¬ i ≤ m := by
    intro bad
    have order := t.2 i m _ _ il bad hm h g
    simp only [UInt32.lt_iff_toNat_lt, UInt32.le_iff_toNat_le, ← UInt32.toNat_inj] at lt order
    omega
  simp only [UInt64.le_iff_toNat_le, UInt64.toNat_add, UInt64.toNat_one] at mi ⊢
  exact Nat.le_trans (Nat.mod_le _ _) (by omega)

private theorem left_witness {get : UInt64 → Option TypeRow} {lo hi m : UInt64}
    {s e : UInt32} {v : UInt8} {row : TypeRow} (t : SpanTable get lo hi)
    (hm : lo ≤ m) (g : get m = some row) (ne : ¬ (row.start = s ∧ row.end = e))
    (ge : ¬ (row.start < s ∨ row.start = s ∧ row.end < e))
    (w : SpanWitness get lo hi s e v) : SpanWitness get lo m s e v := by
  obtain ⟨i, il, iu, h⟩ := w
  refine ⟨i, il, ?_, h⟩
  by_cases bad : m ≤ i
  · have order := t.2 m i _ _ hm bad iu g h
    simp only [UInt32.lt_iff_toNat_lt, UInt32.le_iff_toNat_le, ← UInt32.toNat_inj] at ne ge order
    omega
  · simp only [UInt64.lt_iff_toNat_lt, UInt64.le_iff_toNat_le] at bad ⊢
    omega

def SpanAnswer (get : UInt64 → Option TypeRow) (lo hi : UInt64)
    (s e : UInt32) (v : UInt8) : Prop :=
  SpanWitness get lo hi s e v ∨
    (v = 0 ∧ (SpanTable get lo hi → ∀ z, ¬ SpanWitness get lo hi s e z))

private theorem full_answer {get : UInt64 → Option TypeRow} {lo hi l u : UInt64}
    {s e : UInt32} {v : UInt8} (hl : lo ≤ l) (hu : u ≤ hi)
    (keep : SpanTable get lo hi → ∀ z, SpanWitness get lo hi s e z → SpanWitness get l u s e z)
    (sub : SpanAnswer get l u s e v) : SpanAnswer get lo hi s e v := by
  rcases sub with w | ⟨zero, missing⟩
  · exact Or.inl (widen_witness hl hu w)
  · exact Or.inr ⟨zero, fun t z w => missing (restrict_table t hl hu) z (keep t z w)⟩

/-- The direct binary lookup equations, without a step budget or an
accumulator. A missing midpoint ends the search immediately. -/
def binaryLookup (get : UInt64 → Option TypeRow) (s e : UInt32) (lo hi : UInt64) : UInt8 :=
  if _empty : hi ≤ lo then 0
  else
    let mid := midpoint lo hi
    match get mid with
    | none => 0
    | some row =>
      if row.start = s ∧ row.end = e then row.code
      else if row.start < s ∨ row.start = s ∧ row.end < e then binaryLookup get s e (mid + 1) hi
      else binaryLookup get s e lo mid
termination_by hi.toNat - lo.toNat
decreasing_by
  all_goals
    have positive : lo < hi := by
      simp only [UInt64.le_iff_toNat_le, UInt64.lt_iff_toNat_lt] at _empty ⊢
      omega
    obtain ⟨_, _, left, right, _, _⟩ := midpoint_bounds lo hi positive
    have lt := UInt64.lt_iff_toNat_lt.mp positive
    omega

theorem span_binary_equation (get : Array TypeRow → UInt64 → Option TypeRow) (rows : Array TypeRow) (s e : UInt32)
    (lo hi fuel : UInt64) (bound : hi.toNat - lo.toNat < 2 ^ fuel.toNat) :
    (span_search (fun rs => search_step get rs s e) rows fuel ⟨lo, hi, 0⟩).result = binaryLookup (get rows) s e lo hi := by
  generalize hn : fuel.toNat = n at *
  induction n generalizing lo hi fuel with
  | zero =>
    simp only [Nat.pow_zero] at bound
    have empty : hi ≤ lo := UInt64.le_iff_toNat_le.mpr (by omega)
    rw [span_search, binaryLookup]
    simp [Id.run, bind, pure, step_empty get rows s e lo hi 0 empty, empty]
  | succ n ih =>
    rw [span_search, binaryLookup]
    by_cases empty : hi ≤ lo
    · simp [Id.run, bind, pure, step_empty get rows s e lo hi 0 empty, empty]
    have positive : lo < hi := by
      simp only [UInt64.le_iff_toNat_le, UInt64.lt_iff_toNat_lt] at empty ⊢
      omega
    have nz : fuel ≠ 0 := by
      intro eq
      simp [eq] at hn
    have dec : (fuel - 1).toNat = n := by
      rw [UInt64.toNat_sub_of_le]
      · simp [hn]
      · simp [UInt64.le_iff_toNat_le, hn]
    rw [Nat.pow_succ] at bound
    have small : (hi.toNat - lo.toNat) / 2 < 2 ^ n := by omega
    obtain ⟨_, _, left, right, _, _⟩ := midpoint_bounds lo hi positive
    cases g : get rows (midpoint lo hi) with
    | none => simp [Id.run, pure, bind, nz, empty, step_get get rows s e lo hi 0 positive, g]
    | some row =>
      by_cases hit : row.start = s ∧ row.end = e
      · simp [Id.run, pure, bind, nz, step_get get rows s e lo hi 0 positive, empty, g, hit, hit_result]
      by_cases earlier : row.start < s ∨ row.start = s ∧ row.end < e
      · simp [Id.run, pure, bind, nz, step_get get rows s e lo hi 0 positive, empty, g, hit, earlier]
        exact ih _ hi (fuel - 1) dec (Nat.lt_of_le_of_lt right small)
      · simp [Id.run, pure, bind, nz, step_get get rows s e lo hi 0 positive, empty, g, hit, earlier]
        exact ih lo _ (fuel - 1) dec (Nat.lt_of_le_of_lt left small)

/-- Even an unsorted, sparse or conflicting table follows the same
midpoint selection and stopping rule. -/
theorem binary_lookup_exact (get : Array TypeRow → UInt64 → Option TypeRow) (rows : Array TypeRow) (count : UInt64) (s e : UInt32) :
    span_code get rows count s e = binaryLookup (get rows) s e 0 count := by
  exact span_binary_equation get rows s e 0 count 64 (by simpa using count.toBitVec.isLt)

private theorem binary_answer (get : UInt64 → Option TypeRow) (s e : UInt32) (lo hi : UInt64) :
    SpanAnswer get lo hi s e (binaryLookup get s e lo hi) := by
  have nonempty : ∀ a b : UInt64, ¬ b ≤ a → a < b := by
    simp only [UInt64.le_iff_toNat_le, UInt64.lt_iff_toNat_lt]
    omega
  fun_induction binaryLookup get s e lo hi
  case case1 lo hi empty =>
    refine Or.inr ⟨rfl, fun _ _ w => ?_⟩
    obtain ⟨i, il, iu, _⟩ := w
    simp only [UInt64.le_iff_toNat_le, UInt64.lt_iff_toNat_lt] at empty il iu
    omega
  case case2 lo hi h mid g =>
    obtain ⟨lm, mh, _⟩ := midpoint_bounds lo hi (nonempty lo hi h)
    refine Or.inr ⟨rfl, fun t => ?_⟩
    obtain ⟨row, impossible⟩ := t.1 mid lm mh
    simp [g] at impossible
  case case3 lo hi h mid row g hit =>
    obtain ⟨lm, mh, _⟩ := midpoint_bounds lo hi (nonempty lo hi h)
    exact Or.inl ⟨mid, lm, mh, by rw [g, ← hit.1, ← hit.2]⟩
  case case4 lo hi h mid row g ne earlier ih =>
    obtain ⟨lm, mh, _, _, _, mn⟩ := midpoint_bounds lo hi (nonempty lo hi h)
    exact full_answer (UInt64.le_trans lm (UInt64.le_of_lt mn)) (by simp)
      (fun t _ => right_witness t mh g earlier) ih
  case case5 lo hi h mid row g ne later ih =>
    obtain ⟨lm, mh, _⟩ := midpoint_bounds lo hi (nonempty lo hi h)
    exact full_answer (by simp) (UInt64.le_of_lt mh)
      (fun t _ => left_witness t lm g ne later) ih

theorem span_code_exact (get : Array TypeRow → UInt64 → Option TypeRow) (rows : Array TypeRow) (count : UInt64) (s e : UInt32) :
    SpanAnswer (get rows) 0 count s e (span_code get rows count s e) := by
  rw [binary_lookup_exact]
  exact binary_answer (get rows) s e 0 count

def spanReader (rows : Array TypeRow) (i : UInt64) : Option TypeRow :=
  rows[i.toNat]?

theorem stored_span_step_exact (rows : Array TypeRow) (s e : UInt32) (window : SearchInterval) :
    stored_span_step rows s e window = search_step spanReader rows s e window := by
  rfl

theorem stored_span_search_exact (rows : Array TypeRow) (s e : UInt32)
    (fuel : UInt64) (window : SearchInterval) :
    stored_span_search rows s e fuel window =
      span_search (fun rs => search_step spanReader rs s e) rows fuel window := by
  rw [stored_span_search, span_search]
  by_cases done : fuel = 0
  · simp [Id.run, bind, pure, done]
  have pos : 0 < fuel.toNat := Nat.pos_of_ne_zero fun eq => done (UInt64.toNat_inj.mp eq)
  have dec : (fuel - 1).toNat = fuel.toNat - 1 := by
    rw [UInt64.toNat_sub_of_le fuel 1 (UInt64.le_iff_toNat_le.mpr pos)]
    rfl
  have ih (next : SearchInterval) := stored_span_search_exact rows s e (fuel - 1) next
  cases h : search_step spanReader rows s e window <;>
    simp [Id.run, bind, pure, done, stored_span_step_exact, h, ih]
termination_by fuel.toNat
decreasing_by omega

theorem type_code_reader (rows : Array TypeRow) (s e : UInt32) :
    type_code rows s e = span_code spanReader rows rows.size.toUInt64 s e := by
  simp [type_code, span_code, Id.run, pure, stored_span_search_exact]
  rfl

theorem type_code_binary (rows : Array TypeRow) (s e : UInt32) :
    type_code rows s e = binaryLookup (spanReader rows) s e 0 rows.size.toUInt64 :=
  (type_code_reader rows s e).trans (binary_lookup_exact ..)

def SpanRows (rows : Array TypeRow) (s e : UInt32) (v : UInt8) : Prop :=
  ∃ i : Nat, rows[i]? = some ⟨s, e, v⟩

def SortedSpans (rows : Array TypeRow) : Prop :=
  ∀ (i j : Nat) a b, i ≤ j → rows[i]? = some a → rows[j]? = some b →
    a.start < b.start ∨ a.start = b.start ∧ a.end ≤ b.end

theorem span_entry_exact (rows : Array TypeRow) (s e : UInt32) (v : UInt8)
    (size : rows.size < 2^64) :
    SpanWitness (spanReader rows) 0 rows.size.toUInt64 s e v ↔ SpanRows rows s e v := by
  constructor
  · rintro ⟨i, _, _, g⟩
    exact ⟨i.toNat, g⟩
  · rintro ⟨i, h⟩
    have inside := Array.getElem?_eq_some_iff.mp h
    have small : i < 2^64 := Nat.lt_trans inside.1 size
    refine ⟨i.toUInt64, by simp, ?_, ?_⟩
    · simp [UInt64.lt_iff_toNat_lt, Nat.mod_eq_of_lt small, Nat.mod_eq_of_lt size, inside.1]
    · simp [spanReader, Nat.mod_eq_of_lt small, h]

private theorem array_table (rows : Array TypeRow) (sorted : SortedSpans rows) :
    SpanTable (spanReader rows) 0 rows.size.toUInt64 := by
  constructor
  · intro i _ lt
    have inside : i.toNat < rows.size :=
      Nat.lt_of_lt_of_le (UInt64.lt_iff_toNat_lt.mp lt) (by simp [Nat.mod_le])
    let row := rows[i.toNat]
    exact ⟨row, Array.getElem?_eq_getElem inside⟩
  · intro i j a b _ ij _ ga gb
    exact sorted i.toNat j.toNat a b (UInt64.le_iff_toNat_le.mp ij) ga gb

theorem span_rows_exact (rows : Array TypeRow) (s e : UInt32) (size : rows.size < 2^64) :
    let result := type_code rows s e
    SpanRows rows s e result ∨ (result = 0 ∧ (SortedSpans rows → ∀ z, ¬ SpanRows rows s e z)) := by
  rw [type_code_reader]
  rcases span_code_exact spanReader rows rows.size.toUInt64 s e with w | ⟨zero, missing⟩
  · exact Or.inl ((span_entry_exact rows s e _ size).mp w)
  · exact Or.inr ⟨zero, fun sorted z h =>
      missing (array_table rows sorted) z ((span_entry_exact rows s e z size).mpr h)⟩

/-- A nonzero lookup always comes from a matching array element. This
direction needs no ordering, density or uniqueness assumption. -/
theorem stored_type_sound (rows : Array TypeRow) (s e : UInt32)
    (v : UInt8) (nonzero : v ≠ 0) (h : type_code rows s e = v) : SpanRows rows s e v := by
  have answer := span_code_exact spanReader rows rows.size.toUInt64 s e
  rw [← type_code_reader, h] at answer
  rcases answer with ⟨i, _, _, g⟩ | ⟨zero, _⟩
  · exact ⟨i.toNat, g⟩
  · exact (nonzero zero).elim

/-- Repeated spans are permitted when they agree on the code. -/
theorem stored_type_exact (rows : Array TypeRow)
    (s e : UInt32) (v : UInt8) (nonzero : v ≠ 0) (size : rows.size < 2^64)
    (sorted : SortedSpans rows)
    (consistent : ∀ a b, SpanRows rows s e a → SpanRows rows s e b → a = b) :
    type_code rows s e = v ↔
      SpanRows rows s e v := by
  refine ⟨stored_type_sound rows s e v nonzero, fun w => ?_⟩
  rcases span_rows_exact rows s e size with seen | ⟨_, missing⟩
  · exact consistent _ _ seen w
  · exact (missing sorted v w).elim

/-- A successful word operand lookup uses an actual matching type row
even if the type table is not sorted. -/
theorem stored_word_type (rows : Array TypeRow)
    (node : NodeAt) (lit : LiteralAt) (tags : ArenaSyntax)
    (offsets : Array UInt64) (text : Array UInt8) (count : UInt64) (id : UInt32)
    (unary literal : UInt8) (word : UInt64) (nonzero : tags.word_type ≠ 0)
    (read : arena_checked_word node lit
        (type_code rows) tags
        offsets text count id unary literal = some word) :
    SpanRows rows (node id).start (node id).end tags.word_type := by
  exact stored_type_sound rows _ _ _ nonzero ((checked_word_exact ..).mp read).2.1

/-- The concrete typed operand, down to the selected expression,
literal, and checker table entries. A hit certifies its own source
span without a sortedness assumption. -/
theorem typed_operand (nodes : Array ExprNode) (values : Array Lit) (rows : Array TypeRow)
    (tags : ArenaSyntax) (offsets : Array UInt64) (text : Array UInt8)
    (count : UInt64) (id : UInt32) (unary litTag : UInt8) (word : UInt64)
    (opTag : unary ≠ 0) (exprTag : litTag ≠ 0) (integer : tags.integer_kind ≠ 0)
    (wordTag : tags.word_type ≠ 0)
    (read : arena_checked_word (node_at nodes) (value_at values) (type_code rows) tags
      offsets text count id unary litTag = some word) :
    ∃ operator operand,
      nodes[id.toNat]? = some operator ∧ nodes[operator.b.toNat]? = some operand ∧
      values[operand.a.toNat]? = some ⟨tags.integer_kind, false, word, 0⟩ ∧
      operator.kind = unary ∧ operand.kind = litTag ∧ operand.start = operand.end ∧
      Spells offsets text count operator.a "widen_u64".toUTF8.data ∧
      SpanRows rows operator.start operator.end tags.word_type := by
  obtain ⟨operator, operand, value, first, second, third, op, expr, width, spelling,
    typed, kind, sign, high, bits⟩ :=
    (typed_word nodes values (type_code rows) tags offsets text count id unary litTag word
      opTag exprTag integer).mp read
  refine ⟨operator, operand, first, second, ?_, op, expr, width, spelling,
    stored_type_sound rows _ _ _ wordTag typed⟩
  change values[operand.a.toNat]? = some value at third
  rw [third]
  cases value
  simp [unpack] at kind sign high bits
  simp [kind, sign, bits, high]

end Vesper.ArenaCorrespondence
