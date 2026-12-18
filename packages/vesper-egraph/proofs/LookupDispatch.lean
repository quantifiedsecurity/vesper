namespace Lookup.Vesper.InternerProof
open LookupEquations

def bom (b : Array UInt8) : UInt64 :=
  if b.size.toUInt64 ≥ 3 ∧ packed b 0 8 &&& 0xffffff = 0xbfbbef then 3 else 0

theorem header_exact (base : Reader) (b : Array UInt8) :
    Settles (fun k => some (openB (openW (openR (readLoop base k))) b)) (bom b) ∧
    Settles (fun k => «shebang_offset$fuel» k b) (bom b) := by
  obtain ⟨⟨a, actual⟩, ⟨f, fuel⟩⟩ := read_eight base b 0 (by decide)
  refine ⟨⟨a, ?_⟩, ⟨f+6, ?_⟩⟩
  · intro k ge
    have load := Option.some.inj (actual k ge)
    by_cases enough : b.size.toUInt64 ≥ 3
    · simp only [openB, load, bom, enough, true_and]
      simp only [Id.run, pure, beq_iff_eq]
      rfl
    · simp only [openB, bom, enough, false_and]
      rfl
  · intro k ge
    obtain ⟨n, rfl⟩ : ∃ n, k = n+6 := ⟨k-6, by omega⟩
    have load := fuel (n+3) (by omega)
    dsimp only at load
    simp only [«shebang_offset$fuel», «$block_shebang_offset_0$fuel»]
    by_cases enough : b.size.toUInt64 ≥ 3
    · by_cases mark : packed b 0 8 &&& 0xffffff = 0xbfbbef <;>
        simp [enough, «$block_shebang_offset_1$fuel», load, «$block_shebang_offset_3$fuel»,
          «$block_shebang_offset_4$fuel», «$block_shebang_offset_5$fuel», «$block_shebang_offset_6$fuel», bom, mark]
    · simp [enough, «$block_shebang_offset_2$fuel», «$block_shebang_offset_3$fuel»,
        «$block_shebang_offset_5$fuel», «$block_shebang_offset_6$fuel», bom]

theorem not_header (x : UInt64) (lead : byte_of x 0 = 43 ∨ byte_of x 0 = 60) :
    x &&& 0xffffff ≠ 0xbfbbef ∧ x &&& 0xffff ≠ 0x2123 := by
  have key : x &&& 255 = 43 ∨ x &&& 255 = 60 := by
    rcases lead with h | h
    · exact .inl (UInt64.toNat_inj.mp ((head_mask x).trans (by rw [h]; rfl)))
    · exact .inr (UInt64.toNat_inj.mp ((head_mask x).trans (by rw [h]; rfl)))
  constructor
  · intro h
    have eq := congrArg (fun z : UInt64 => z &&& 255) h
    rw [UInt64.and_assoc, show (0xffffff : UInt64) &&& 255 = 255 by decide] at eq
    rcases key with low | low <;> rw [low] at eq <;> contradiction
  · intro h
    have eq := congrArg (fun z : UInt64 => z &&& 255) h
    rw [UInt64.and_assoc, show (0xffff : UInt64) &&& 255 = 255 by decide] at eq
    rcases key with low | low <;> rw [low] at eq <;> contradiction

def punctuationRoute : UInt8 := 6

theorem route_operators (b : Array UInt8) (p : UInt64)
    (lead : byte_of (packed b p.toNat 8) 0 = 43 ∨ byte_of (packed b p.toNat 8) 0 = 60)
    (punct : field (byte_info (packed b p.toNat 8)) 0 = 7) :
    let x := packed b p.toNat 8
    scan_route p x (byte_info x) (bom b) = punctuationRoute := by
  intro x
  have noHeader := (not_header x lead).2
  have noBom : p = 0 → bom b = 0 := by
    intro zero
    subst p
    exact ite_eq_right (fun h => (not_header _ lead).1 h.2)
  change UInt8.ofInt ((byte_info x).toNat : Int) = 7 at punct
  change byte_of x 0 = 43 ∨ byte_of x 0 = 60 at lead
  rcases lead with e | e <;> by_cases atZero : p = 0
  all_goals
    simp [scan_route, e, noHeader, punct, Id.run, pure, atZero, noBom, punctuationRoute]

theorem operator_profile (word after : String) (kind profile : UInt8) (x : UInt64)
    (operator : ArithmeticToken word after kind) :
    profile_kind kind profile x = kind ∧ kind ≠ k_error := by
  have distinct : kind ≠ k_error := by
    rcases operator with ⟨_, rfl⟩ | ⟨_, rfl, _⟩ <;> decide
  exact ⟨by simp [profile_kind, distinct, Id.run, pure], distinct⟩

def tagNone (prior : Tokens) (classify : Bool) : Tokens :=
  if classify then { prior with sym := prior.sym.push 0 } else prior

theorem symbol_write (prior : Tokens) (kind : UInt8) (p : UInt64) (classify : Bool) :
    push_scanned prior kind p classify =
      (classify && named_kind kind,
        (push_token (tagNone prior (classify && !named_kind kind)) kind p).2) := by
  cases classify
  · rfl
  · cases tag : named_kind kind <;> simp [push_scanned, tag, Id.run, pure, tagNone] <;> rfl

def completePair (prior : Tokens) (kind next : UInt8) (p q : UInt64) (classify : Bool) : Tokens :=
  (push_scanned (push_scanned prior kind p classify).2 next q classify).2

theorem pair_writes (prior : Tokens) (kind next : UInt8) (p q : UInt64)
    (classify : Bool) (notNamed : named_kind kind = false) :
    let cells := tagNone (tagNone prior classify) (classify && !named_kind next)
    (push_scanned prior kind p classify).1 = false ∧
    completePair prior kind next p q classify = (push_token (push_token cells kind p).2 next q).2 := by
  intro cells
  rw [completePair, symbol_write, symbol_write, notNamed]
  cases classify <;> cases tag : named_kind next <;> simp [cells, tag] <;> rfl

theorem dispatch_pair (prior : Tokens) (kind next : UInt8) (p q : UInt64) (classify : Bool)
    (notNamed : named_kind kind = false) (map : Array UInt32)
    (aligned : prior.kind.size = prior.start.size)
    (tags : classify = true → prior.sym.size = prior.kind.size)
    (noTags : classify = false → prior.sym.size = 0)
    (fit : prior.start.size + 2 < 2^64) (lo : p.toNat < 2^32) (hi : q.toNat < 2^32) :
    let current := token_count prior
    let two := completePair prior kind next p q classify
    token_kind two current = kind ∧
    token_name two map current = TokenName.TokenSourceRange p q := by
  intro current two
  let cells := tagNone (tagNone prior classify) (classify && !named_kind next)
  have sizes : cells.kind = prior.kind ∧ cells.start = prior.start := by
    cases classify <;> cases tag : named_kind next <;> simp [cells, tagNone, tag]
  have same : current = token_count cells := by
    change prior.kind.size.toUInt64 = cells.kind.size.toUInt64
    rw [sizes.1]
  have idx : (token_count cells).toNat = prior.kind.size := by
    change cells.kind.size.toUInt64.toNat = _
    rw [sizes.1]
    exact Nat.mod_eq_of_lt (by omega)
  obtain ⟨read, lookup⟩ := pushed_span cells map kind next p q
    (by rw [sizes.1, sizes.2, aligned]) (by rw [sizes.2]; exact fit) lo hi
  have pair : two = (push_token (push_token cells kind p).2 next q).2 :=
    (pair_writes prior kind next p q classify notNamed).2
  rw [same, pair]
  refine ⟨read, lookup ?_⟩
  change cells.sym[(token_count cells).toNat]?.getD 0 = 0
  rw [idx]
  cases classify with
  | false =>
    change prior.sym[prior.kind.size]?.getD 0 = 0
    rw [Array.getElem?_eq_none (by have := noTags rfl; omega)]
    rfl
  | true =>
    have exactSize := tags rfl
    cases tag : named_kind next <;>
      simp [cells, tagNone, tag, ← exactSize, Array.getElem?_push]

def scannedPair (prior : Tokens) (p x : UInt64) (next profile : UInt8) (classify : Bool) : Tokens :=
  let result := punctuation p x (byte_info x)
  completePair prior (profile_kind result.1 profile x) next p result.2 classify

/-- At a cursor reached by the lexer, resolve the loaded word, route, profile
adjustment, and two successful token writes. The first identifier is the one
registered from those source bytes. -/
theorem lexer_registration {t : Interner} {history : List String} (reg : Registered t history)
    (base : Reader) (prior : Tokens) (map : Array UInt32) (kind next profile : UInt8) (classify : Bool)
    (aligned : prior.kind.size = prior.start.size)
    (tags : classify = true → prior.sym.size = prior.kind.size)
    (noTags : classify = false → prior.sym.size = 0)
    (fit : prior.start.size + 2 < 2^64)
    (before word after : String) (p : UInt64)
    (start : p.toNat = before.toUTF8.data.size)
    (operator : ArithmeticToken word after kind)
    (position : p.toNat + 2 < 2^32)
    (count : t.hashes.size + 1 < 2^32)
    (width : t.text.toUTF8.data.size + 2 < 2^64) :
    let b := (before ++ word ++ after).toUTF8.data
    let x := packed b p.toNat 8
    let two := scannedPair prior p x next profile classify
    let row := token_count prior
    Settles (fun k => some (openB (openW (openR (readLoop base k))) b)) (bom b) ∧
    Settles (fun k => «shebang_offset$fuel» k b) (bom b) ∧
    Settles (fun k => some (openW (openR (readLoop base k)) b p 8)) x ∧
    Settles (fun k => «word_at$fuel» k b p 8) x ∧
    scan_route p x (byte_info x) (bom b) = punctuationRoute ∧
    profile_kind kind profile x = kind ∧ kind ≠ k_error ∧
    (push_scanned prior kind p classify).1 = false ∧ token_kind two row = kind ∧
    token_name two map row = TokenName.TokenSourceRange p (p+2) ∧
    (∀ (address first last : UInt64) (read : UInt64 → UInt8),
      SourceMemory (before ++ word ++ after) address read →
      let view := sliceResult (before ++ word ++ after) address p (p+2) read first last
      view.1 = 0 ∧ view.2.1.toNat = word.utf8ByteSize ∧ view.2.2.1 = 0 ∧
        SourceMemory word view.2.2.2 read) ∧
    ∃ id u, SourceCall (before ++ word ++ after) two map row t id u ∧
      Added t [word] u ∧ Registered u (history ++ [word]) ∧ Named u word.toUTF8.data id := by
  intro b x two row
  have read := packed_window (before ++ word ++ after) p
  have lead : byte_of x 0 = 43 ∨ byte_of x 0 = 60 := by
    rcases operator with ⟨rfl, _⟩ | ⟨rfl, _⟩
    · exact .inr (le_bytes before after p _ start read).1
    · exact .inl (add_bytes before after p _ start read).1
  obtain ⟨classTag, named, length, scan⟩ :=
    arithmetic_scan before word after p x kind start read operator
  have stop : (p + 2).toNat = p.toNat + 2 := by
    rw [UInt64.toNat_add]
    exact Nat.mod_eq_of_lt (show p.toNat + 2 < 2^64 by omega)
  obtain ⟨head, header⟩ := header_exact base b
  obtain ⟨load, fuel⟩ := read_eight base b p (by omega)
  obtain ⟨same, noError⟩ := operator_profile word after kind profile x operator
  refine ⟨head, header, load, fuel, route_operators b p lead classTag, same, noError,
    (pair_writes prior kind next p (p+2) classify named).1, ?_⟩
  have pair : two = completePair prior kind next p (p+2) classify := by
    unfold two scannedPair
    rw [scan]
    simp only [same]
  rw [pair]
  obtain ⟨code, location⟩ :=
    dispatch_pair prior kind next p (p+2) classify named map aligned tags noTags fit
      (by omega) (by omega)
  have small : word.toUTF8.data.size + 8 < 2^64 := by omega
  obtain ⟨id, u, put, _, present, _⟩ := intern_exact t word reg.1 count small (by omega)
  have slice := slice_exact before word after p (p+2) start (by omega)
  exact ⟨code, location, fun _ first last _ mem => memory_view mem p (p+2) first last slice,
    id, u, ⟨p, p+2, word, location, slice, register_text_exact put⟩,
    .step count small (by omega) put (.done _), (registered_step reg count small (by omega) put).1,
    present⟩

end Lookup.Vesper.InternerProof
