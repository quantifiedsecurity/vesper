namespace Lookup.Vesper.InternerProof
open LookupEquations

theorem at_exact (xs : Array UInt32) (i : UInt64) :
    u32_at xs i = xs[i.toNat]?.getD 0 ∧ w32 xs i = w (xs[i.toNat]?.getD 0) := by
  simp only [u32_at, w32, «$block_u32_at_0», «$block_w32_0», Id.run]
  cases xs[i.toNat]? <;> exact ⟨rfl, rfl⟩

theorem wide_exact (x : UInt32) : (w x).toNat = x.toNat := by
  change (UInt64.ofInt (Int.ofNat x.toNat)).toNat = _
  rw [UInt64.ofInt, UInt64.toNat_ofNat', Int.toNat_emod (x := Int.ofNat x.toNat) (Int.natCast_nonneg _) (by decide)]
  change x.toNat % 2^64 % 2^64 = _
  rw [Nat.mod_mod, Nat.mod_eq_of_lt (Nat.lt_trans x.toNat_lt (by decide))]

def identifierMask : UInt32 := 16777215

def tokenKey (tokens : Tokens) (i : UInt64) : UInt32 :=
  tokens.sym[i.toNat]?.getD 0 &&& identifierMask

theorem token_dispatch (tokens : Tokens) (map : Array UInt32) (i : UInt64) :
    token_name tokens map i =
      let key := tokenKey tokens i
      let tag := map[key.toNat]?.getD 0
      if key ≠ 0 ∧ tag ≠ 0 then TokenName.MappedTokenSymbol (tag - 1)
      else TokenName.TokenSourceRange (token_start tokens i) (token_end tokens i) := by
  have sym : token_sym tokens i = tokenKey tokens i := by
    change u32_at tokens.sym i &&& _ = _
    rw [(at_exact ..).1]
    rfl
  have zero : w (tokenKey tokens i) = 0 ↔ tokenKey tokens i = 0 := by
    rw [← UInt64.toNat_inj, wide_exact, ← UInt32.toNat_inj]
    rfl
  simp only [token_name, «$block_token_name_0», sym, Id.run, pure, bne_iff_ne, Ne,
    zero, «$block_token_name_1», (at_exact ..).1, wide_exact]
  by_cases empty : tokenKey tokens i = 0
  · simp [empty]
  by_cases missing : map[(tokenKey tokens i).toNat]?.getD 0 = 0
  · simp [empty, missing]
  · simp [empty, missing]

theorem range_exact (tokens : Tokens) (map : Array UInt32) (i : UInt64)
    (next : i.toNat + 1 < 2^64) (punct : tokens.sym[i.toNat]?.getD 0 = 0)
    (x y : UInt32) (first : tokens.start[i.toNat]? = some x)
    (last : tokens.start[i.toNat + 1]? = some y) :
    token_name tokens map i = TokenName.TokenSourceRange (w x) (w y) := by
  have k : tokenKey tokens i = 0 := by rw [tokenKey, punct]; rfl
  have start : token_start tokens i = w x := by
    change w32 tokens.start i = _
    rw [(at_exact ..).2, first]
    rfl
  have stop : token_end tokens i = w y := by
    have idx : (inc i).toNat = i.toNat + 1 := by
      change (i+1).toNat = _
      rw [UInt64.toNat_add, UInt64.toNat_one, Nat.mod_eq_of_lt next]
    simp only [token_end, «$block_token_end_0», Id.run, idx, last]
    rfl
  simp [token_dispatch, k, start, stop]

theorem pushed_span (prior : Tokens) (map : Array UInt32) (kind nextKind : UInt8) (x y : UInt64)
    (aligned : prior.kind.size = prior.start.size) (fit : prior.start.size + 2 < 2^64)
    (lo : x.toNat < 2^32) (hi : y.toNat < 2^32) :
    let i := token_count prior
    let two := (push_token (push_token prior kind x).2 nextKind y).2
    token_kind two i = kind ∧
    (two.sym[i.toNat]?.getD 0 = 0 → token_name two map i = TokenName.TokenSourceRange x y) := by
  intro i two
  have n : i.toNat = prior.start.size := by
    change prior.kind.size.toUInt64.toNat = _
    rw [aligned]
    exact Nat.mod_eq_of_lt (by omega)
  have code : two.kind[i.toNat]? = some kind := by
    change ((prior.kind.push kind).push nextKind)[i.toNat]? = _
    simp [n, ← aligned, Array.getElem?_push]
  have first : two.start[i.toNat]? = some (narrow x) := by
    change ((prior.start.push (narrow x)).push (narrow y))[i.toNat]? = _
    simp [n, Array.getElem?_push]
  have last : two.start[i.toNat + 1]? = some (narrow y) := by
    change ((prior.start.push (narrow x)).push (narrow y))[i.toNat + 1]? = _
    rw [Array.getElem?_push, Array.size_push, n, ite_eq_left rfl]
  have back (z : UInt64) (small : z.toNat < 2^32) : w (narrow z) = z := by
    rw [← UInt64.toNat_inj, wide_exact]
    change (UInt32.ofInt (Int.ofNat z.toNat)).toNat = _
    rw [UInt32.ofInt, UInt32.toNat_ofNat',
      Int.toNat_emod (x := Int.ofNat z.toNat) (Int.natCast_nonneg _) (by decide)]
    change z.toNat % 2^32 % 2^32 = _
    rw [Nat.mod_mod, Nat.mod_eq_of_lt small]
  constructor
  · change «Option::unwrap_or» two.kind[i.toNat]? k_eof = kind
    rw [code]
    rfl
  intro zero
  rw [range_exact two map i (by omega) zero _ _ first last, back x lo, back y hi]

/-- A valid source view has byte-indexed bounds. Decoding the exact
interval, including an empty one, returns precisely its UTF-8 text. -/
def SliceText (source : String) (lo hi : UInt64) (word : String) : Prop :=
  String.Pos.Raw.IsValid source ⟨lo.toNat⟩ ∧ String.Pos.Raw.IsValid source ⟨hi.toNat⟩ ∧
  lo ≤ hi ∧ hi.toNat ≤ source.toUTF8.data.size ∧
  String.fromUTF8? ⟨source.toUTF8.data.extract lo.toNat hi.toNat⟩ = some word

theorem slice_exact (before word after : String) (lo hi : UInt64)
    (start : lo.toNat = before.toUTF8.data.size)
    (stop : hi.toNat = before.toUTF8.data.size + word.toUTF8.data.size) :
    SliceText (before ++ word ++ after) lo hi word := by
  refine ⟨String.Pos.Raw.isValid_iff_exists_append.mpr ⟨before, word ++ after, String.append_assoc, ?_⟩,
    String.Pos.Raw.isValid_iff_exists_append.mpr ⟨before ++ word, after, rfl, ?_⟩,
    ?_, ?_, ?_⟩
  · rw [start]
    rfl
  · rw [stop, String.rawEndPos, String.utf8ByteSize_append]
    rfl
  · rw [UInt64.le_iff_toNat_le, start, stop]
    omega
  · rw [text_append, text_append, stop, Array.size_append, Array.size_append]
    omega
  · rw [String.append_assoc, text_append, text_append, start, stop,
      Array.extract_append_right, Array.extract_append_left, Array.extract_size]
    change String.fromUTF8? word.toByteArray = some word
    rw [String.fromUTF8?, dite_eq_left word.isValidUTF8]
    rfl

def Registers (t : Interner) (text : String) (id : UInt32) (u : Interner) : Prop :=
  ∀ b g,
    Settles (fun k => «register_text$fuel» k t text) (id, u) ∧
    Settles (fun k => some (openT (runIntern b g k) t text)) (id, u)

theorem register_text_exact {t u : Interner} {text : String} {id : UInt32}
    (run : Intern t text id u) : Registers t text id u := by
  intro b g
  obtain ⟨⟨f, fuel⟩, ⟨e, exec⟩⟩ := run b g
  refine ⟨⟨f+1, ?_⟩, ⟨e, ?_⟩⟩
  · intro k ge
    cases k with
    | zero => omega
    | succ k =>
      have call := fuel k (by omega)
      dsimp only at call
      simp only [«register_text$fuel», call]
      rfl
  · intro k ge
    have call := Option.some.inj (exec k ge)
    simp only [openT, call]
    rfl

/-- The source arm of tok_name. The lexer supplies token boundaries
and the runtime slice has to be valid at both byte offsets. -/
def SourceCall (source : String) (tokens : Tokens) (map : Array UInt32) (i : UInt64)
    (t : Interner) (id : UInt32) (u : Interner) : Prop :=
  ∃ x y word, token_name tokens map i = TokenName.TokenSourceRange x y ∧
    SliceText source x y word ∧ Registers t word id u

theorem mapped_skip (tokens : Tokens) (map : Array UInt32) (i : UInt64)
    (identifier : tokenKey tokens i ≠ 0)
    (cached : map[(tokenKey tokens i).toNat]?.getD 0 ≠ 0) :
    token_name tokens map i =
        TokenName.MappedTokenSymbol (map[(tokenKey tokens i).toNat]?.getD 0 - 1) ∧
    ∀ source t id u, ¬ SourceCall source tokens map i t id u := by
  have mapped : token_name tokens map i =
      TokenName.MappedTokenSymbol (map[(tokenKey tokens i).toNat]?.getD 0 - 1) := by
    rw [token_dispatch]
    exact ite_eq_left (And.intro identifier cached)
  refine ⟨mapped, ?_⟩
  rintro source t id u ⟨x, y, word, bad, _⟩
  rw [mapped] at bad
  contradiction

theorem source_boundaries (source : String) (tokens : Tokens) (map : Array UInt32) (i : UInt64)
    (x y : UInt64) (dispatch : token_name tokens map i = TokenName.TokenSourceRange x y)
    {t u : Interner} {id : UInt32} (call : SourceCall source tokens map i t id u) :
    String.Pos.Raw.IsValid source ⟨x.toNat⟩ ∧ String.Pos.Raw.IsValid source ⟨y.toNat⟩ ∧
    x ≤ y ∧ y.toNat ≤ source.toUTF8.data.size := by
  obtain ⟨lo, hi, word, branch, a, _⟩ := call
  rw [dispatch] at branch
  obtain ⟨rfl, rfl⟩ := TokenName.TokenSourceRange.inj branch
  exact ⟨a.1, a.2.1, a.2.2.1, a.2.2.2.1⟩

theorem source_call {t : Interner} {prior : List String} (reg : Registered t prior)
    (before word after : String) (tokens : Tokens) (map : Array UInt32) (i : UInt64)
    (next : i.toNat + 1 < 2^64) (punct : tokens.sym[i.toNat]?.getD 0 = 0)
    (x y : UInt32) (first : tokens.start[i.toNat]? = some x)
    (last : tokens.start[i.toNat + 1]? = some y)
    (start : x.toNat = before.toUTF8.data.size)
    (stop : y.toNat = before.toUTF8.data.size + word.toUTF8.data.size)
    (count : t.hashes.size + 1 < 2^32)
    (width : t.text.toUTF8.data.size + word.toUTF8.data.size < 2^64) :
    ∃ id u, SourceCall (before ++ word ++ after) tokens map i t id u ∧
      Added t [word] u ∧ Registered u (prior ++ [word]) ∧
      id.toNat = (prior ++ [word]).eraseDups.idxOf word := by
  have small : word.toUTF8.data.size + 8 < 2^64 := by
    have := y.toNat_lt
    omega
  obtain ⟨id, u, run, _⟩ := intern_exact t word reg.1 count small width
  exact ⟨id, u, ⟨_, _, word, range_exact _ _ _ next punct _ _ first last,
    slice_exact _ _ _ _ _ ((wide_exact x).trans start) ((wide_exact y).trans stop),
    register_text_exact run⟩, .step count small width run (.done _),
    registered_step reg count small width run⟩

theorem call_history {t u : Interner} {prior : List String} {id : UInt32}
    {source : String} {tokens : Tokens} {map : Array UInt32} {i : UInt64}
    (reg : Registered t prior) (run : SourceCall source tokens map i t id u)
    (before word after : String) (text : source = before ++ word ++ after)
    (location : token_name tokens map i =
      TokenName.TokenSourceRange before.toUTF8.data.size.toUInt64
        (before.toUTF8.data.size + word.toUTF8.data.size).toUInt64)
    (representable : before.toUTF8.data.size + word.toUTF8.data.size + 8 < 2^64)
    (count : t.hashes.size + 1 < 2^32)
    (width : t.text.toUTF8.data.size + word.toUTF8.data.size < 2^64) :
    Added t [word] u ∧ Named u word.toUTF8.data id := by
  obtain ⟨x, y, actual, dispatch, slice, registration⟩ := run
  rw [location] at dispatch
  obtain ⟨rfl, rfl⟩ := TokenName.TokenSourceRange.inj dispatch
  have same := (slice_exact before word after before.toUTF8.data.size.toUInt64
    (before.toUTF8.data.size + word.toUTF8.data.size).toUInt64
    (Nat.mod_eq_of_lt (by omega)) (Nat.mod_eq_of_lt (by omega))).2.2.2.2
  rw [← text] at same
  have eq : actual = word := Option.some.inj (slice.2.2.2.2.symm.trans same)
  subst actual
  have small : word.toUTF8.data.size + 8 < 2^64 := by omega
  obtain ⟨j, v, put, _, present, _⟩ := intern_exact t word reg.1 count small width
  let b := _root_.Vesper.ArenaCorrespondence.emptyBase
  let g : Growth := ⟨fun _ _ _ x => ((),x), fun _ _ _ _ x => ((),x)⟩
  have equal := settles_unique _ (registration b g).1 (register_text_exact put b g).1
  obtain ⟨rfl, rfl⟩ := Prod.mk.inj equal
  exact ⟨.step count small width put (.done _), present⟩

end Lookup.Vesper.InternerProof
