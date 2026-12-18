namespace Lookup.Vesper.InternerProof

def visible (t : Tokens) (i : Nat) : Bool := !trivia_kind (token_kind t i.toUInt64)

def beforePos (t : Tokens) (n : Nat) := (List.range n).filter (visible t)

/-- This list uses the raw kind column, independent of the two index arrays. -/
def upcoming (t : Tokens) (pos : UInt64) :=
  (List.range' pos.toNat (t.kind.size - pos.toNat)).filter (visible t)

theorem visible_split (t : Tokens) (pos : UInt64) (within : pos.toNat ≤ t.kind.size) :
    beforePos t t.kind.size = beforePos t pos.toNat ++ upcoming t pos := by
  have split : List.range t.kind.size =
      List.range pos.toNat ++ List.range' pos.toNat (t.kind.size - pos.toNat) := by
    have join := List.range'_append (s := 0) (step := 1) (m := pos.toNat) (n := t.kind.size - pos.toNat)
    simpa only [List.range_eq_range', Nat.one_mul, Nat.zero_add, Nat.add_sub_of_le within] using join.symm
  unfold beforePos upcoming
  rw [split, List.filter_append]

theorem visible_count (t : Tokens) (n : Nat) :
    (beforePos t n).length = significantBefore t n := by
  induction n with
  | zero => rfl
  | succ n ih =>
    unfold beforePos at *
    cases tag : trivia_kind (token_kind t n.toUInt64) <;>
      simp [List.range_succ, List.filter_append, visible, tag, significantBefore, ih]

theorem visible_rows {p : P} {t : Tokens} (initial : Initial p t) (n : Nat) :
    (indexed p n).sig.toList = (beforePos t n).map (fun i => narrow i.toUInt64) := by
  induction n with
  | zero =>
    rw [indexed, Array.size_eq_zero_iff.mp initial.sig]
    rfl
  | succ n ih =>
    rw [indexed, indexOne, tk_exact, (ranked_rows initial n).tokens]
    unfold beforePos at *
    cases tag : trivia_kind (token_kind t n.toUInt64) <;>
      simp [List.range_succ, List.filter_append, visible, tag, rankPush, ih]

def atOffset (t : Tokens) (pos off : UInt64) : UInt64 :=
  ((upcoming t pos)[off.toNat]?.map Nat.toUInt64).getD (t.kind.size.toUInt64 - 1)

theorem rank_at {p : P} {t : Tokens} (initial : Initial p t)
    (size : t.kind.size < 2^32) (pos : UInt64) (within : pos.toNat ≤ t.kind.size) :
    w32 (indexResult p).rank pos = (significantBefore t pos.toNat).toUInt64 := by
  have len : p.ntok.toNat = t.kind.size := by
    rw [initial.bound]
    exact Nat.mod_eq_of_lt (by omega)
  have rows := ranked_rows initial p.ntok.toNat
  have rank : (indexResult p).rank[pos.toNat]? = some (narrow (significantBefore t pos.toNat).toUInt64) := by
    change ((indexed p p.ntok.toNat).rank.push _)[pos.toNat]? = _
    rw [Array.getElem?_push, rows.rank]
    split
    · rename_i h
      rw [rows.sig, h]
    · exact rows.earlier _ (by omega)
  rw [(at_exact ..).2, rank]
  have le := sig_bound t pos.toNat
  exact narrow_back _ (by change (significantBefore t pos.toNat) % 2^64 < _; omega)

theorem lookahead_exact {p : P} {t : Tokens} (initial : Initial p t)
    (size : t.kind.size < 2^32) (pos off : UInt64) (within : pos.toNat ≤ t.kind.size)
    (small : off.toNat < 2^32) :
    let view := { indexResult p with pos := pos }
    idx view off = atOffset t pos off ∧
      nth view off = token_kind t (atOffset t pos off) ∧
      tword view (idx view off) = token_word t (atOffset t pos off) := by
  intro view
  have len : p.ntok.toNat = t.kind.size := by
    rw [initial.bound]
    exact Nat.mod_eq_of_lt (by omega)
  have rows := ranked_rows initial p.ntok.toNat
  let i := significantBefore t pos.toNat
  let j := i + off.toNat
  have count : i ≤ pos.toNat := sig_bound _ _
  have plus : (add i.toUInt64 off).toNat = j := by
    change (i % 2^64 + off.toNat) % 2^64 = _
    rw [Nat.mod_eq_of_lt (show i < 2^64 by omega), Nat.mod_eq_of_lt (by omega)]
  have sigSize : view.sig.size = i + (upcoming t pos).length := by
    change (indexed p p.ntok.toNat).sig.size = _
    rw [rows.sig, len, ← visible_count, visible_split t pos within, List.length_append, visible_count]
  have sigSmall : view.sig.size ≤ t.kind.size := by
    change (indexed p p.ntok.toNat).sig.size ≤ _
    rw [rows.sig, len]
    exact sig_bound ..
  have sigNat : view.sig.size.toUInt64.toNat = view.sig.size := Nat.mod_eq_of_lt (by omega)
  have rank : w32 view.rank pos = i.toUInt64 := rank_at initial size pos within
  have jumped : idx view off = atOffset t pos off := by
    change token_index view pos off = _
    simp only [token_index, «$block_token_index_0», rank, decide_eq_true_eq]
    split
    · rename_i isLt
      rw [UInt64.lt_iff_toNat_lt, plus, sigNat] at isLt
      let raw := (upcoming t pos)[off.toNat]'(by unfold j at isLt; omega)
      have seen : (upcoming t pos)[off.toNat]? = some raw := List.getElem?_eq_getElem _
      have valid := (List.mem_filter.mp (List.mem_of_getElem? seen)).1
      obtain ⟨q, lt, eq⟩ := List.mem_range'.mp valid
      have located : view.sig.toList[j]? = some (narrow raw.toUInt64) := by
        change (indexed p p.ntok.toNat).sig.toList[j]? = _
        rw [visible_rows initial, len, visible_split t pos within, List.getElem?_map,
          List.getElem?_append_right (by rw [visible_count]; exact Nat.le_add_right _ _),
          visible_count, show j - significantBefore t pos.toNat = off.toNat from Nat.add_sub_cancel_left _ _, seen]
        rfl
      change w32 view.sig (add i.toUInt64 off) = _
      rw [(at_exact ..).2, plus, ← Array.getElem?_toList, located]
      simp only [atOffset, seen, Option.map_some, Option.getD_some]
      apply narrow_back
      change raw % 2^64 < _
      omega
    · rename_i out
      rw [UInt64.lt_iff_toNat_lt, plus, sigNat] at out
      have absent : (upcoming t pos)[off.toNat]? = none :=
        List.getElem?_eq_none_iff.mpr (by unfold j at out; omega)
      change (indexed p p.ntok.toNat).ntok - 1 = _
      rw [rows.count]
      simp [atOffset, absent]
  have tokens : view.t = t := rows.tokens
  refine ⟨jumped, ?_, ?_⟩
  · change tk view (idx view off) = _
    rw [jumped, tk_exact, tokens]
  · change token_word view.t (idx view off) = _
    rw [jumped, tokens]

open LookupEquations

def tokenWordShift : UInt32 := 24
def storedWord (t : Tokens) (i : UInt64) : UInt8 :=
  (t.sym[i.toNat]?.getD 0 >>> tokenWordShift).toUInt8

theorem token_bits (t : Tokens) (i : UInt64) : token_word t i = storedWord t i := by
  simp only [token_word, «$block_token_word_0», (at_exact ..).1, Id.run, pure]
  let value := t.sym[i.toNat]?.getD 0 >>> tokenWordShift
  change UInt8.ofInt (Int.ofNat value.toNat) = value.toUInt8
  apply UInt8.toNat_inj.mp
  rw [UInt8.ofInt, UInt8.toNat_ofNat', Int.ofNat_eq_natCast]
  rw [Int.toNat_emod (Int.natCast_nonneg _) (by decide)]
  simp

def firstArg : UInt64 := 1
def secondArg : UInt64 := firstArg + 1
def thirdArg : UInt64 := secondArg + 1

def operand (t : Tokens) (pos off : UInt64) := token_kind t (atOffset t pos off)
def argumentWord (t : Tokens) (pos off : UInt64) := storedWord t (atOffset t pos off)

def bracketStart (t : Tokens) (pos : UInt64) : Bool :=
  generic_arguments (operand t pos firstArg) (operand t pos secondArg) (operand t pos thirdArg)
    (argumentWord t pos firstArg) (argumentWord t pos thirdArg)

def ArgumentsAt (t : Tokens) (pos : UInt64) : Prop :=
  let first := operand t pos firstArg
  let second := operand t pos secondArg
  let third := operand t pos thirdArg
  let word := argumentWord t pos firstArg
  let tail := argumentWord t pos thirdArg
  if first = k_lower then
    second = k_colon ∨ (word = w_super ∧ second = k_colon_colon) ∨
    (word = w_dyn ∧ (second = k_upper ∨ second = k_at ∨
      ((second = k_lower ∨ second = k_self_kw) ∧ third = k_colon_colon))) ∨
    ((is_primitive_word word = true ∨ word = w_wire_type) ∧
      ¬(is_float_kind_word word = true ∧ second = k_colon_colon ∧ third = k_lower ∧ tail = w_from_bits))
  else
    first = k_upper ∨ first = k_l_bracket ∨ first = k_fn ∨ first = k_at ∨
    (first = k_eff ∧ (second = k_lower ∨ second = k_l_bracket)) ∨
    ((first = k_copy ∨ first = k_affine ∨ first = k_linear) ∧ second = k_fn) ∨
    (first = k_self_kw ∧ second = k_colon_colon)

theorem arguments_at (t : Tokens) (pos : UInt64) :
    bracketStart t pos = true ↔ ArgumentsAt t pos := by
  unfold bracketStart ArgumentsAt
  generalize operand t pos firstArg = first
  generalize operand t pos secondArg = second
  generalize operand t pos thirdArg = third
  generalize argumentWord t pos firstArg = word
  generalize argumentWord t pos thirdArg = tail
  by_cases head : first = k_lower
  · simp [generic_arguments, head, dyn_trait_start, is_argument_word, Id.run, pure]
    grind
  · simp [generic_arguments, head, is_mode_kind, Id.run, pure]
    grind

theorem bracket_lookahead {p : P} {t : Tokens} (initial : Initial p t)
    (size : t.kind.size < 2^32) (pos : UInt64) (within : pos.toNat ≤ t.kind.size) :
    generic_call { indexResult p with pos := pos } = bracketStart t pos := by
  let view := { indexResult p with pos := pos }
  obtain ⟨_, one, x⟩ := lookahead_exact initial size pos firstArg within (by decide)
  obtain ⟨_, two, _⟩ := lookahead_exact initial size pos secondArg within (by decide)
  obtain ⟨_, three, y⟩ := lookahead_exact initial size pos thirdArg within (by decide)
  change generic_arguments (nth view firstArg) (nth view secondArg) (nth view thirdArg)
    (tword view (idx view firstArg)) (tword view (idx view thirdArg)) = _
  unfold view
  rw [one, two, three, x, y, token_bits, token_bits]
  rfl

theorem parsed_bracket (base : Indexing) (source : Array UInt8) (t : Tokens) (d : Diags)
    (syms diagnostics depth pos : UInt64) (size : t.kind.size < 2^32)
    (within : pos.toNat ≤ t.kind.size) :
    let inspect := fun p : P => generic_call { p with pos := pos }
    Settles (fun n => some (inspect (openA (openQ (indexLoop base n)) source t d syms diagnostics depth)))
      (bracketStart t pos) ∧
    Settles (fun n => («parse_tokens_new$fuel» n source t d syms diagnostics depth : Option P).map inspect)
      (bracketStart t pos) := by
  intro inspect
  obtain ⟨initial, ⟨a, emitted⟩, ⟨b, fuel⟩⟩ := parser_input base source t d syms diagnostics depth
  rw [← bracket_lookahead initial size pos within]
  exact ⟨⟨a, fun n ge => congrArg (Option.map inspect) (emitted n ge)⟩,
    ⟨b, fun n ge => congrArg (Option.map inspect) (fuel n ge)⟩⟩

/-- Both generated forms compute the independent raw-column predicate at large enough fuel. -/
theorem argument_decision (base : Indexing) (source : Array UInt8) (t : Tokens) (d : Diags)
    (syms diagnostics depth pos : UInt64) (size : t.kind.size < 2^32)
    (within : pos.toNat ≤ t.kind.size) :
    let inspect := fun p : P => generic_call { p with pos := pos }
    ∃ bound, ∀ n ≥ bound,
      let answer := inspect (openA (openQ (indexLoop base n)) source t d syms diagnostics depth)
      («parse_tokens_new$fuel» n source t d syms diagnostics depth : Option P).map inspect =
        some answer ∧
      (answer = true ↔ ArgumentsAt t pos) := by
  intro inspect
  obtain ⟨⟨a, code⟩, ⟨b, fuel⟩⟩ := parsed_bracket base source t d syms diagnostics depth pos size within
  refine ⟨max a b, fun n ge => ?_⟩
  have expected : inspect (openA (openQ (indexLoop base n)) source t d syms diagnostics depth) =
      bracketStart t pos := Option.some.inj (code n (by omega))
  dsimp only
  rw [expected]
  exact ⟨fuel n (by omega), arguments_at t pos⟩

end Lookup.Vesper.InternerProof
