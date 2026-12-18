namespace Lookup.Vesper.InternerProof
open LookupEquations

def slotWordShift : UInt64 := 32
def contextualMask : UInt64 := 255

def slotCode (tag : UInt64) : UInt8 := (tag >>> slotWordShift).toUInt8

def rowTag (raw : Bool) (tag : UInt64) :=
  let code := if raw then 0 else shl ((tag >>> slotWordShift) &&& contextualMask) tokenWordShift
  narrow ((tag &&& identifierMask.toUInt64) ||| code)

theorem tag_number (x : UInt64) : (narrow x).toNat = x.toNat % 2^32 := by
  change (UInt32.ofInt (Int.ofNat x.toNat)).toNat = _
  rw [UInt32.ofInt, UInt32.toNat_ofNat',
    Int.toNat_emod (x := Int.ofNat x.toNat) (Int.natCast_nonneg _) (by decide)]
  exact Nat.mod_mod ..

theorem row_tag (raw : Bool) (tag : UInt64) :
    (rowTag raw tag >>> tokenWordShift).toUInt8 = (if raw then 0 else slotCode tag) ∧
    rowTag raw tag &&& identifierMask = narrow (tag &&& identifierMask.toUInt64) := by
  have shift (x : UInt64) : shl x tokenWordShift = x <<< 24 := rfl
  have mask : identifierMask.toUInt64.toNat = 2^24-1 := by decide
  have code : contextualMask.toNat = 2^8-1 := by decide
  have sym : identifierMask.toNat = 2^24-1 := by decide
  constructor
  · apply UInt8.toNat_inj.mp
    cases raw <;> simp only [rowTag, Bool.false_eq_true, ite_true, ite_false, shift, UInt32.toNat_toUInt8, UInt64.toNat_toUInt8,
      UInt32.toNat_shiftRight, tag_number, UInt64.toNat_or, UInt64.toNat_and, mask, code,
      UInt64.toNat_shiftLeft, Nat.and_two_pow_sub_one_eq_mod, slotCode]
    all_goals
      apply Nat.eq_of_testBit_eq
      intro i
      by_cases lo : i < 8 <;>
        simp only [Nat.testBit_mod_two_pow, Nat.testBit_shiftLeft, Nat.testBit_shiftRight, Nat.testBit_or]
      all_goals simp [lo, tokenWordShift] <;> grind
  · apply UInt32.toNat_inj.mp
    cases raw <;> simp only [rowTag, Bool.false_eq_true, ite_true, ite_false, shift,
      UInt32.toNat_and, tag_number, UInt64.toNat_or, UInt64.toNat_and, mask, code, sym,
      UInt64.toNat_shiftLeft, Nat.and_two_pow_sub_one_eq_mod]
    all_goals
      apply Nat.eq_of_testBit_eq
      intro i
      by_cases lo : i < 24 <;>
        simp only [Nat.testBit_mod_two_pow, Nat.testBit_shiftLeft, Nat.testBit_or]
      all_goals simp [lo] <;> grind

theorem lanes_ext (x y : UInt64) (same : ∀ i < 8, octet x i = octet y i) : x = y := by
  apply UInt64.toNat_inj.mp
  apply Nat.eq_of_testBit_eq
  intro i
  by_cases width : i < 64
  · have h := congrArg (fun z : Nat => z.testBit (i%8)) (same (i/8) (by omega))
    have eq : i/8*8 + i%8 = i := by omega
    simpa only [octet, Nat.testBit_mod_two_pow, Nat.testBit_shiftRight, eq,
      decide_eq_true (show i%8 < 8 by omega), Bool.true_and] using h
  · have outside (z : UInt64) : z.toNat.testBit i = false := by
      have h := Nat.testBit_mod_two_pow z.toNat 64 i
      rw [Nat.mod_eq_of_lt z.toNat_lt, decide_eq_false width] at h
      exact h
    rw [outside, outside]

theorem masked_lane (x n : UInt64) (i : Nat) (inside : i < 8) :
    octet (prefix_word x n) i = if i < n.toNat then octet x i else 0 := by
  simp only [prefix_word, «$block_prefix_word_0», Id.run, pure]
  by_cases long : n ≥ 8
  · have room : i < n.toNat := by
      have lo : 8 ≤ n.toNat := UInt64.le_iff_toNat_le.mp long
      omega
    simp [long, room, Id.run, pure]
  have small : n.toNat < 8 := by
    rw [ge_iff_le, UInt64.le_iff_toNat_le] at long
    exact Nat.lt_of_not_ge long
  have table : ∀ j : Fin 8, (shl 1 (narrow (shl j.val.toUInt64 3)) - 1).toNat =
      2^(j.val*8) - 1 := by decide
  have mask := table ⟨n.toNat, small⟩
  dsimp only at mask
  rw [show n.toNat.toUInt64 = n from UInt64.ofNat_toNat] at mask
  simp [long, Id.run, pure]
  unfold octet
  rw [UInt64.toNat_and, mask, Nat.and_two_pow_sub_one_eq_mod]
  apply Nat.eq_of_testBit_eq
  intro j
  by_cases keep : i < n.toNat
  · rw [ite_eq_left keep]
    simp only [Nat.testBit_mod_two_pow, Nat.testBit_shiftRight]
    by_cases ok : j < 8
    · simp [ok, show i*8+j < n.toNat*8 by omega]
    · simp [ok]
  · rw [ite_eq_right keep]
    simp only [Nat.testBit_mod_two_pow, Nat.testBit_shiftRight]
    simp [show ¬i*8+j < n.toNat*8 by omega]

def NameSpan (b : Array UInt8) (p stop : UInt64) (target : String) : Prop :=
  stop.toNat = p.toNat + target.toUTF8.data.size ∧
    ∀ i < target.toUTF8.data.size, b[p.toNat+i]? = target.toUTF8.data[i]?

theorem target_prefix (b : Array UInt8) (p stop : UInt64) (target : String)
    (spelling : NameSpan b p stop target) :
    prefix_word (packed b p.toNat 8) (stop-p) = targetWord target := by
  have width := spelling.1
  have len : (stop-p).toNat = target.toUTF8.data.size := by
    rw [UInt64.toNat_sub_of_le _ _ (UInt64.le_iff_toNat_le.mpr (by omega))]
    omega
  apply lanes_ext
  intro i small
  rw [masked_lane _ _ i small, len, targetWord, packed_lane _ _ _ _ small (by decide),
    packed_lane _ _ _ _ small (by decide), Nat.zero_add]
  by_cases inside : i < target.toUTF8.data.size
  · simp only [small, inside, ite_true, spelling.2 i inside]
  · rw [ite_eq_right inside, ite_eq_left small, Array.getElem?_eq_none (Nat.le_of_not_gt inside)]
    rfl

abbrev SymbolReader := Array UInt8 → UInt64 → UInt64 → UInt64
abbrev SymbolIntern := Tokens → Array UInt8 → UInt64 → UInt64 → UInt8 → UInt64 → UInt64 × Tokens

def escapedWidth : UInt64 := 2
def asciiRaw : UInt8 := 114

def escapedName (kind : UInt8) (pos stop word : UInt64) : Bool :=
  kind == k_lower && byte_of word 0 == asciiRaw && byte_of word 1 == asciiHash &&
    decide (stop > pos + escapedWidth)

def plainTag (intern : SymbolIntern) (t : Tokens) (b : Array UInt8)
    (pos stop word : UInt64) (kind : UInt8) :=
  intern t b pos stop kind (prefix_word word (stop-pos))

def escapedTag (reader : SymbolReader) (intern : SymbolIntern) (t : Tokens) (b : Array UInt8)
    (pos stop : UInt64) (kind : UInt8) :=
  let start := pos + escapedWidth
  intern t b start stop kind (reader b start (stop-start))

theorem symbol_call (reader : SymbolReader) (intern : SymbolIntern) (t : Tokens) (b : Array UInt8)
    (pos stop word : UInt64) (kind : UInt8) :
    let raw := escapedName kind pos stop word
    let out := if raw then escapedTag reader intern t b pos stop kind
      else plainTag intern t b pos stop word kind
    symbolIR reader intern t b pos stop word kind = (rowTag raw out.1, out.2) := by
  have raw : (if (if (if (kind == k_lower) then byte_of word 0 == 114 else false)
      then byte_of word 1 == 35 else false) then stop > add pos 2 else false = true) ↔
      escapedName kind pos stop word := by
    simp [escapedName, asciiRaw, asciiHash, escapedWidth, add, Id.run, pure]
  unfold symbolIR
  simp only [raw]
  cases eq : escapedName kind pos stop word <;> rfl

theorem stored_tag (t post : Tokens) (raw : Bool) (tag : UInt64)
    (i : UInt64) (whereTag : i.toNat = t.sym.size) :
    let u := storeSymbol t (rowTag raw tag, post)
    token_word u i = (if raw then 0 else slotCode tag) ∧
    token_sym u i = narrow (tag &&& identifierMask.toUInt64) := by
  intro u
  rw [token_bits]
  have cell : u.sym[i.toNat]? = some (rowTag raw tag) := by
    change (t.sym.push (rowTag raw tag))[i.toNat]? = _
    rw [whereTag, Array.getElem?_push_size]
  constructor
  · rw [storedWord, cell]
    exact (row_tag raw tag).1
  · change u32_at u.sym i &&& identifierMask = _
    rw [(at_exact ..).1, cell]
    exact (row_tag raw tag).2

theorem plain_spelling (reader : SymbolReader) (intern : SymbolIntern) (t : Tokens)
    (b : Array UInt8) (pos stop : UInt64) (kind : UInt8) (target : String)
    (spelling : NameSpan b pos stop target)
    (plain : escapedName kind pos stop (packed b pos.toNat 8) = false) :
    let tag := intern t b pos stop kind (targetWord target)
    symbolIR reader intern t b pos stop (packed b pos.toNat 8) kind =
      (rowTag false tag.1, tag.2) := by
  simp only [symbol_call, plain, Bool.false_eq_true, ite_false, plainTag, target_prefix _ _ _ _ spelling]

theorem symbol_tword (reader : SymbolReader) (intern : SymbolIntern) (t : Tokens)
    (b : Array UInt8) (pos stop word : UInt64) (kind : UInt8) (p : P)
    (atSlot : (idx p 0).toNat = t.sym.size)
    (rows : p.t = storeSymbol t (symbolIR reader intern t b pos stop word kind)) :
    let raw := escapedName kind pos stop word
    let tag := if raw then escapedTag reader intern t b pos stop kind
      else plainTag intern t b pos stop word kind
    tword p (idx p 0) = (if raw then 0 else slotCode tag.1) ∧
    token_sym p.t (idx p 0) = narrow (tag.1 &&& identifierMask.toUInt64) := by
  intro raw tag
  change token_word p.t (idx p 0) = _ ∧ _
  rw [rows, symbol_call]
  exact stored_tag t tag.2 raw tag.1 _ atSlot

def symbolsRun (r : LexerRun) (reader : SymbolReader) (intern : SymbolIntern) : LexerRun :=
  { r with symbol := fun t p x v =>
      let k := profile_kind v.1 r.profile x
      let pushed := (push_scanned t k p r.classify).2
      symbolIR reader intern pushed r.src p v.2 x k }

theorem lower_write (r : LexerRun) (reader : SymbolReader) (intern : SymbolIntern)
    (t : Tokens) (p stop d word : UInt64) (classify : r.classify = true)
    (space : t.kind.size.toUInt64 < r.maxTok) :
    let u := (push_token t k_lower p).2
    let tag := symbolIR reader intern u r.src p stop word k_lower
    attempt (symbolsRun r reader intern) t p d word (k_lower, stop) =
      Sum.inr ((storeSymbol u tag, stop), d) := by
  have valid : k_lower ≠ k_error := by decide
  have named : named_kind k_lower = true := by decide
  have lower : profile_kind k_lower r.profile word = k_lower := by
    simp [profile_kind, valid, Id.run, pure]
  have room : ¬t.kind.size.toUInt64 ≥ r.maxTok := UInt64.not_le.mpr space
  simp [attempt_exact, symbolsRun, classify, room, lower, valid, committed, symbol_write, named, tagNone]

theorem symbol_preserved {t u : Tokens} {k : UInt8} {p : UInt64} {c : Bool}
    (row : Appended t u k p c) (i : Nat) (live : i < t.sym.size) :
    i < u.sym.size ∧ u.sym[i]? = t.sym[i]? := by
  obtain ⟨tag, _, append⟩ := row.tags
  rw [append]
  cases c
  · exact ⟨live, rfl⟩
  · simp [Array.getElem?_push, show i ≠ t.sym.size by omega]
    omega

theorem symbol_suffix {b : Array UInt8} {profile : UInt8} {c : Bool} {tokens errors : UInt64}
    {t result : Tokens} {pos : UInt64} (trace : Successful b profile c tokens errors t pos result)
    (i : Nat) (live : i < t.sym.size) :
    i < result.sym.size ∧ result.sym[i]? = t.sym[i]? := by
  induction trace with
  | eof t _ _ _ => exact symbol_preserved (cursor_eof b t c) i live
  | step t pos _ x pair _ tag u _ _ _ write _ ih =>
    have row := cursor_frame t pos (profile_kind pair.1 profile x) c tag
    rw [((cursor_guards ..).mp write).2.2.1] at row
    obtain ⟨seen, eq⟩ := symbol_preserved row i live
    obtain ⟨present, next⟩ := ih seen
    exact ⟨present, next.trans eq⟩

theorem lower_read (r : LexerRun) (reader : SymbolReader) (intern : SymbolIntern)
    (t : Tokens) (p stop d : UInt64) (classify : r.classify = true)
    (space : t.kind.size.toUInt64 < r.maxTok) (target : String)
    (spelling : NameSpan r.src p stop target)
    (plain : escapedName k_lower p stop (packed r.src p.toNat 8) = false)
    (u : Tokens) (write : attempt (symbolsRun r reader intern) t p d (packed r.src p.toNat 8)
      (k_lower, stop) = Sum.inr ((u, stop), d))
    (q : P) (rest : Successful r.src r.profile r.classify r.maxTok r.maxDiag u stop q.t)
    (atSlot : (idx q 0).toNat = t.sym.size) :
    let tag := intern (push_token t k_lower p).2 r.src p stop k_lower (targetWord target)
    tword q (idx q 0) = slotCode tag.1 ∧
      token_sym q.t (idx q 0) = narrow (tag.1 &&& identifierMask.toUInt64) := by
  rw [lower_write r reader intern t p stop d _ classify space] at write
  have store := (Prod.mk.inj (Sum.inr.inj write)).1
  have eq := (Prod.mk.inj store).1
  have current : (idx q 0).toNat = (push_token t k_lower p).2.sym.size := by
    simpa [push_token, Id.run, pure] using atSlot
  rw [← eq, plain_spelling reader intern _ _ _ _ _ _ spelling plain] at rest
  let tag := intern (push_token t k_lower p).2 r.src p stop k_lower (targetWord target)
  have old := stored_tag (push_token t k_lower p).2 tag.2 false tag.1 (idx q 0) current
  have live : (idx q 0).toNat < (storeSymbol (push_token t k_lower p).2
      (rowTag false tag.1, tag.2)).sym.size := by
    simp [storeSymbol, current]
  have cell := (symbol_suffix rest _ live).2
  change token_word q.t (idx q 0) = _ ∧ u32_at q.t.sym (idx q 0) &&& identifierMask = _
  rw [token_bits, storedWord, (at_exact ..).1, cell]
  dsimp only at old
  rw [token_bits, storedWord] at old
  exact ⟨old.1, by simpa only [token_sym, «$block_token_sym_0», Id.run, pure, (at_exact ..).1, identifierMask, tag] using old.2⟩

theorem key_length (h n : UInt64) :
    (tag_key h n &&& contextualMask).toNat = min n.toNat contextualMask.toNat := by
  have low (x y : UInt64) (small : x ≤ contextualMask) :
      ((x ||| shl y 8) &&& contextualMask).toNat = x.toNat := by
    have size : x.toNat < 2^8 := Nat.lt_succ_of_le (UInt64.le_iff_toNat_le.mp small)
    rw [UInt64.toNat_and, show contextualMask.toNat = 2^8-1 by decide,
      Nat.and_two_pow_sub_one_eq_mod, UInt64.toNat_or, Nat.or_mod_two_pow, Nat.mod_eq_of_lt size]
    have shift : shl y 8 = y <<< 8 := rfl
    rw [shift, UInt64.toNat_shiftLeft]
    change x.toNat ||| (y.toNat <<< 8 % 2^64) % 2^8 = x.toNat
    rw [Nat.mod_mod_of_dvd _ (by decide), Nat.shiftLeft_eq, Nat.mul_mod_left, Nat.or_zero]
  by_cases high : n > contextualMask
  · rw [Nat.min_eq_right (Nat.le_of_lt (UInt64.lt_iff_toNat_lt.mp high))]
    unfold contextualMask at high
    simp only [tag_key, «$block_tag_key_0», Id.run, pure, high, decide_true, ite_true]
    exact low contextualMask _ (by decide)
  · have small : n ≤ contextualMask := UInt64.not_lt.mp high
    rw [Nat.min_eq_left (UInt64.le_iff_toNat_le.mp small)]
    unfold contextualMask at high
    simp only [tag_key, «$block_tag_key_0», Id.run, pure, high, decide_false, Bool.false_eq_true, ite_false]
    exact low n _ small

theorem key_matches {h h' n n' : UInt64} (short : n.toNat ≤ 8)
    (same : tag_key h n = tag_key h' n') : n' = n := by
  have key := key_length h n
  rw [same, key_length, show contextualMask.toNat = 255 by decide] at key
  exact UInt64.toNat_inj.mp (by omega)

open Vesper.GrammarNonMalleability.LL Vesper.GrammarNonMalleability.LL.Certificate

theorem target_read (g : Grammar String String) (decisions : Decisions String String)
    (checked : Casts.checks g decisions) (op : Casts.Op)
    (r : LexerRun) (reader : SymbolReader) (intern : SymbolIntern)
    (t : Tokens) (p stop d : UInt64) (classify : r.classify = true)
    (space : t.kind.size.toUInt64 < r.maxTok) (target : String)
    (spelling : NameSpan r.src p stop target)
    (plain : escapedName k_lower p stop (packed r.src p.toNat 8) = false)
    (u : Tokens) (write : attempt (symbolsRun r reader intern) t p d (packed r.src p.toNat 8)
      (k_lower, stop) = Sum.inr ((u, stop), d))
    (q : P) (rest : Successful r.src r.profile r.classify r.maxTok r.maxDiag u stop q.t)
    (atSlot : (idx q 0).toNat = t.sym.size) :
    let tag := intern (push_token t k_lower p).2 r.src p stop k_lower (targetWord target)
    is_cast_target_word (slotCode tag.1) false ↔ CastDecision g decisions op q := by
  intro tag
  have read := (lower_read r reader intern t p stop d classify space target spelling plain
    u write q rest atSlot).1
  rw [← cast_trace g decisions checked op q, castTarget, (cast_flags op).2.2.1, read]

end Lookup.Vesper.InternerProof
