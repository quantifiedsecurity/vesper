namespace Lookup.Vesper.InternerProof
open LookupEquations Vesper.GrammarNonMalleability.LL Vesper.GrammarNonMalleability.LL.Certificate

theorem upper_other (cmp : WordCompare) (b : Array UInt8) (p n w : UInt64) :
    ¬is_cast_target_word (openUpper cmp b p n w) false := by
  simp only [openUpper, Id.run, pure]
  split
  · change ¬is_cast_target_word (upper_word_of w) false
    simp only [upper_word_of, «$block_upper_word_of_0», Id.run, pure]
    split <;> decide
  · split
    · split <;> decide
    · decide

theorem fresh_any_context (cmp : WordCompare) (b : Array UInt8)
    (p id h n w : UInt64) (kind : UInt8) (fits : id.toNat < 2^32)
    (agree : is_cast_target_word (lower_word_of w) false → kind = k_lower) :
    SlotContext (freshTag id h n (symCode cmp b p n w kind)) w := by
  by_cases standard : kind = k_lower
  · subst kind
    exact fresh_context cmp b p id h n w fits
  rw [SlotContext, fresh_code _ _ _ _ fits]
  refine iff_of_false ?_ (fun hit => standard (agree hit.2))
  simp only [symCode, beq_iff_eq, standard, ite_false]
  split
  · exact upper_other cmp b p n w
  · decide

theorem read_head (b : Array UInt8) (p word : UInt64) (other pair : UInt8 × UInt64)
    (read : readIR b p other = some (word,pair)) : word = packed b p.toNat 8 := by
  simp only [readIR, sourceIR] at read
  repeat' first | contradiction | exact (Prod.mk.inj (Option.some.inj read)).1.symm | split at read

theorem target_route (b : Array UInt8) (p n : UInt64)
    (target : String) (member : target ∈ Casts.targets)
    (matchWord : targetWord target = prefix_word (packed b p.toNat 8) n) : ordinaryAt b p := by
  obtain ⟨live, beginAt⟩ := target_lead _ member
  have nz := (short_lane _ (targets_short target member) 0 (by decide)).mpr live
  have same := congrArg (fun x => octet x 0) matchWord
  rw [masked_lane _ _ _ (by decide)] at same
  split at same
  · rw [targetWord, packed_lane _ _ _ _ (by decide) (by decide),
      packed_lane _ _ _ _ (by decide) (by decide), ite_eq_left (by decide), Nat.zero_add] at same
    exact beginAt b p (UInt8.toNat_inj.mp same.symm)
  · exact False.elim (nz same)

theorem prefix_forces (b : Array UInt8) (p word : UInt64) (other pair : UInt8 × UInt64)
    (profile : UInt8) (size : b.size < 2^32)
    (read : readIR b p (identifierSource b p other) = some (word,pair))
    (target : is_cast_target_word (lower_word_of (prefix_word word (pair.2-p))) false) :
    profile_kind pair.1 profile word = k_lower := by
  have head := read_head _ _ _ _ _ read
  subst word
  obtain ⟨t, mem, eq⟩ := target_sound _ target
  have hit := target_route b p _ t mem eq
  let table := fun byte : UInt8 => byte_info byte.toUInt64
  rw [← identifier_source table _ _ _ size, ordinary_scan _ _ _ _ size hit] at read
  have pairEq := (Prod.mk.inj (Option.some.inj read)).2.symm
  rw [pairEq, lower_call] at target ⊢
  exact (profile_lower ..).mpr (keyword_guard _ _ target)

/-- A 32-bit name count requires at most one extra bit for the half-full policy. -/
def maxSlotBits : Nat := 32 + 1

def Managed (t : Tokens) (count : Nat) : Prop :=
  t.sym_start.size ≤ count ∧ ∃ bits, bits ≤ maxSlotBits ∧ SlotReady t bits

theorem managed_id {t : Tokens} {count : Nat} (managed : Managed t count)
    (bound : count+1 < 2^32) : (freshID t).toNat < 2^32 := by
  have stored := managed.1
  change (t.sym_start.size.toUInt64 + 1).toNat < _
  rw [UInt64.toNat_add, show t.sym_start.size.toUInt64.toNat = t.sym_start.size by
    exact Nat.mod_eq_of_lt (by omega), UInt64.toNat_one, Nat.mod_eq_of_lt (by omega)]
  omega

theorem fresh_managed (cmp : WordCompare) (base : MoveBase) (t : Tokens) (bits count : Nat)
    (b : Array UInt8) (p stop w h pos : UInt64) (kind : UInt8)
    (ready : SlotReady t bits) (small : bits ≤ maxSlotBits)
    (rows : t.sym_start.size ≤ count) (bound : count+1 < 2^32)
    (agree : is_cast_target_word (lower_word_of w) false → kind = k_lower) :
    Managed (openFresh (openLower cmp) (openUpper cmp) (slotGrow base (slotBudget bits) (2^bits+1))
      t b p stop kind w h (slotOffset pos)).2 (count+1) := by
  have fit := managed_id (t := t) (count := count) ⟨rows, bits, small, ready⟩ bound
  have width : bits+1 < 63 := by unfold maxSlotBits at small; omega
  let tag := freshTag (freshID t) h (stop-p) (symCode cmp b p (stop-p) w kind)
  let a := freshTable t p stop h (slotOffset pos) tag w
  have context : SlotContext tag w := fresh_any_context _ _ _ _ _ _ _ _ fit agree
  obtain ⟨u, post, _, starts, _, write, _⟩ := fresh_ready t bits p stop h pos tag w ready width context
  have same := write base (slotBudget bits) (2^bits+1) (Nat.le_refl _) (Nat.lt_succ_self _)
  rw [fresh_any]
  change Managed (if fullSlots a then _ else a) _
  rw [same]
  have size := congrArg Array.size starts
  rw [Array.size_push] at size
  refine ⟨by omega, ?_⟩
  rcases post with valid | grew
  · exact ⟨bits, small, valid⟩
  by_cases room : bits+1 ≤ maxSlotBits
  · exact ⟨bits+1, room, grew⟩
  have maxed : bits = maxSlotBits := by omega
  subst bits
  have layout : SlotLayout a maxSlotBits :=
    (pair_update _ pos _ _ _ (staged_layout t _ p stop h ready).1 context).1
  have length : a.sym_start.size = t.sym_start.size+1 := by
    change (t.sym_start.push (narrow p)).size = _
    rw [Array.size_push]
  have space : a.sym_start.size*2 ≤ 2^maxSlotBits := by unfold maxSlotBits; omega
  have idle : ¬fullSlots a :=
    mt (load_threshold a _ layout width (by omega)).mp (Nat.not_lt.mpr space)
  rw [ite_eq_right idle] at same
  have wrong := grew.1.2.1
  rw [← same, layout.2.1] at wrong
  exact False.elim (absurd wrong (by decide))

theorem live_managed (calls : SymbolCalls) (base : MoveBase) (t : Tokens) (count : Nat)
    (b : Array UInt8) (p stop w : UInt64) (kind : UInt8)
    (managed : Managed t count) (bound : count+1 < 2^32)
    (agree : is_cast_target_word (lower_word_of w) false → kind = k_lower) :
    Managed (liveIntern calls base t b p stop kind w).2 (count+1) := by
  obtain ⟨rows, bits, small, ready⟩ := managed
  have enough : t.slots.size / slotWords ≤ 2^bits := by
    rw [ready.1.2.1, Nat.mul_div_cancel _ (by decide)]
    exact Nat.le_refl _
  rw [liveIntern, table_bits _ _ ready, stableIntern]
  apply symbol_preserves _ t bits b p stop w kind ready _ enough (fun u => Managed u (count+1))
  · exact ⟨by omega, bits, small, ready⟩
  intro h pos
  exact fresh_managed calls.cmp base t bits count b p stop w h pos kind ready small rows bound agree

theorem managed_frame {t : Tokens} {count : Nat} (managed : Managed t count)
    (u : Tokens) (slots : u.slots = t.slots) (size : u.sym_start.size = t.sym_start.size) :
    Managed u count := by
  obtain ⟨rows, bits, small, ready⟩ := managed
  exact ⟨size ▸ rows, bits, small, same_slots t u bits ready slots size⟩

theorem managed_symbol (reader : SymbolReader) (calls : SymbolCalls) (base : MoveBase)
    (t : Tokens) (count : Nat) (b : Array UInt8) (p stop word : UInt64) (kind : UInt8)
    (managed : Managed t count) (bound : count+1 < 2^32)
    (agree : is_cast_target_word (lower_word_of (prefix_word word (stop-p))) false →
      kind = k_lower) :
    Managed (symbolIR reader (liveIntern calls base) t b p stop word kind).2 (count+1) := by
  rw [symbol_call]
  dsimp only
  split
  · rename_i raw
    simp only [escapedName, Bool.and_eq_true, beq_iff_eq] at raw
    have lower : kind = k_lower := raw.1.1.1
    exact live_managed _ _ _ _ _ _ _ _ _ managed bound (fun _ => lower)
  · exact live_managed _ _ _ _ _ _ _ _ _ managed bound agree

theorem managed_row (r : LexerRun) (reader : SymbolReader) (calls : SymbolCalls) (base : MoveBase)
    (t : Tokens) (p word : UInt64) (pair : UInt8 × UInt64)
    (size : r.src.size < 2^32) (read : readIR r.src p (identifierSource r.src p (r.other t p)) =
      some (word,pair))
    (managed : Managed t t.kind.size) (bound : t.kind.size+1 < 2^32) :
    let k := profile_kind pair.1 r.profile word
    let tag := (symbolsRun r reader (liveIntern calls base)).symbol t p word pair
    Managed (committed t p k r.classify tag) (t.kind.size+1) := by
  intro k tag
  let written := (push_scanned t k p r.classify).2
  have saved : Managed written t.kind.size := by
    apply managed_frame managed
    all_goals
      unfold written
      rw [symbol_write]
      cases r.classify <;> cases named_kind k <;> rfl
  rw [committed]
  split
  · have post : Managed tag.2 (t.kind.size+1) :=
      managed_symbol reader calls base written _ r.src p pair.2 word k saved bound
        (prefix_forces _ _ _ _ _ _ size read)
    exact managed_frame post _ rfl rfl
  · exact ⟨Nat.le_succ_of_le saved.1, saved.2⟩

theorem prefix_managed (r : LexerRun) (reader : SymbolReader) (calls : SymbolCalls) (base : MoveBase)
    (classify : r.classify = true) (size : r.src.size < 2^32)
    (t : Tokens) (initial p d : UInt64)
    (prior : Arrives (identifierRun (symbolsRun r reader (liveIntern calls base)))
      (initIR r.src r.classify).1 0 initial t p d)
    (room : t.kind.size < 2^32) : Managed t t.kind.size := by
  induction prior with
  | here =>
    rw [classify]
    change Managed (tokens_new r.src.size.toUInt64) _
    have bits : initialBits r.src.size.toUInt64 ≤ maxSlotBits := by
      unfold initialBits
      split <;> decide
    have ready := (initial_slots r.src.size.toUInt64).1
    refine ⟨?_, _, bits, ready⟩
    simp only [initIR, ite_true, tokens_new, «$block_tokens_new_0»]
    split <;> rename_i h
    · rw [h]
      exact Nat.le_refl _
    · rw [Bool.eq_false_iff.mpr h]
      exact Nat.le_refl _
  | @step t u p d word q e pair _ read write ih =>
    let lexer := identifierRun (symbolsRun r reader (liveIntern calls base))
    have stored := attempt_write lexer t p d word pair u q e write
    have same := ((cursor_guards ..).mp stored).2.2.1
    have row := cursor_frame t p (profile_kind pair.1 r.profile word) r.classify
      (lexer.symbol t p word pair)
    change committed t p (profile_kind pair.1 r.profile word) r.classify
      (lexer.symbol t p word pair) = u at same
    rw [same] at row
    have length : u.kind.size = t.kind.size + 1 := by rw [row.kinds, Array.size_push]
    rw [length] at room ⊢
    rw [← same]
    exact managed_row r reader calls base t p word pair size read (ih (by omega)) room

/-- The classified table itself supplies the interner invariant at every
    target. No assumption about the kind of any unrelated row is needed. -/
theorem classified_cast (g : Grammar String String) (decisions : Decisions String String)
    (checked : Casts.checks g decisions) (op : Casts.Op)
    (r : LexerRun) (reader : SymbolReader) (calls : SymbolCalls) (base : MoveBase)
    (classify : r.classify = true) (size : r.src.size < 2^32)
    (initial : UInt64) (fuel : Nat) (enough : r.maxTok.toNat < fuel)
    (result : Tokens) (ok : result.limited = false) (room : result.kind.size < 2^32)
    (run : lexTable (identifierRun (symbolsRun r reader (liveIntern calls base))) initial fuel =
      some result)
    (v entry : P) (saved : SavedIndex v entry result) (skip : Skipping) (i j : UInt64)
    (start : v.pos.toNat ≤ i.toNat) (order : i.toNat < j.toNat)
    (inside : j.toNat + 1 < result.kind.size)
    (leading : TriviaBetween result v.pos i) (gap : TriviaBetween result (i+1) j)
    (hit : castAt r.src (token_start result i) = some op)
    (target : String) (spelling : NameSpan r.src (token_start result j)
      (identifierEnd r.src (token_start result j)) target) :
    let p := token_start result j
    token_kind result i = castKind op ∧ idx v 0 = i ∧ kind v = castKind op ∧
    (ordinaryAt r.src p ∧ token_kind result j = k_lower ∧
      (∃ q, Bumped skip v i q ∧ castTarget q (kind v)) ↔ target ∈ Casts.targets) := by
  obtain ⟨code, index, kindAt, t, d, reach, last, use⟩ :=
    table_cast g decisions checked op r reader calls base classify size initial fuel enough result ok
      room run v entry saved skip i j start order inside leading gap hit target spelling
  have bound : t.kind.size+1 < 2^32 := by omega
  have managed := prefix_managed r reader calls base classify size t initial _ d reach (by omega)
  obtain ⟨bits, small, ready⟩ := managed.2
  exact ⟨code, index, kindAt, use bits ready (by unfold maxSlotBits at small; omega)
    (managed_id managed bound)⟩

end Lookup.Vesper.InternerProof
