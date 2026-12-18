namespace Lookup.Vesper.InternerProof
open LookupEquations Vesper.GrammarNonMalleability.LL Vesper.GrammarNonMalleability.LL.Certificate

def KindPrefix (a b : Tokens) : Prop :=
  a.kind.size ≤ b.kind.size ∧ ∀ i : UInt64, i.toNat < a.kind.size →
    token_kind b i = token_kind a i

theorem kind_prefix {t u : Tokens} {k : UInt8} {p : UInt64} {c : Bool}
    (row : Appended t u k p c) : KindPrefix t u := by
  refine ⟨by rw [row.kinds, Array.size_push]; omega, ?_⟩
  intro i lt
  rw [member_kind, member_kind, row.kinds, Array.getElem?_push, ite_eq_right (by omega)]

theorem kind_trans {t u v : Tokens} (tu : KindPrefix t u) (uv : KindPrefix u v) :
    KindPrefix t v := by
  exact ⟨Nat.le_trans tu.1 uv.1, fun i lt =>
    (uv.2 i (Nat.lt_of_lt_of_le lt tu.1)).trans (tu.2 i lt)⟩

theorem kind_suffix {b : Array UInt8} {profile : UInt8} {c : Bool} {tokens errors : UInt64}
    {t result : Tokens} {pos : UInt64} (trace : Successful b profile c tokens errors t pos result) :
    KindPrefix t result := by
  induction trace with
  | eof t _ _ _ => exact kind_prefix (cursor_eof b t c)
  | step t pos _ x pair _ tag u _ _ _ write _ ih =>
    have row := cursor_frame t pos (profile_kind pair.1 profile x) c tag
    rw [((cursor_guards ..).mp write).2.2.1] at row
    exact kind_trans (kind_prefix row) ih

theorem earlier_index {t u : Tokens} {pos i : UInt64} (kept : KindPrefix t u)
    (hit : AtOperator t pos i) : AtOperator u pos i := by
  obtain ⟨le, inside, trivia, significant⟩ := hit
  refine ⟨le, Nat.lt_of_lt_of_le inside kept.1, ?_, by rw [kept.2 i inside, significant]⟩
  intro j start before
  rw [kept.2, trivia j start before]
  rw [show j.toUInt64.toNat = j by exact Nat.mod_eq_of_lt (by have := i.toNat_lt; omega)]
  omega

theorem bumped_lookup {i : UInt64} {v u : P} (path : ToOperator i v u) :
    (advance u).t = v.t ∧ idx (advance u) 0 = token_index v (i+1) 0 := by
  induction path with
  | here eq => exact ⟨rfl, by rw [← eq]; rfl⟩
  | next _ _ _ ih => exact ih

/-- A live parser retains the index produced for these tokens. Its cursor,
    events, locals, depth and diagnostics may have changed. -/
structure SavedIndex (v initial : P) (t : Tokens) : Prop where
  entry : Initial initial t
  tokens : v.t = t
  count : v.ntok = t.kind.size.toUInt64
  ranks : v.rank = (indexResult initial).rank
  rows : v.sig = (indexResult initial).sig

theorem saved_lookup {v initial : P} {t : Tokens} (saved : SavedIndex v initial t)
    (size : t.kind.size < 2^32) (pos i : UInt64) (atRow : AtOperator t pos i) :
    token_index v pos 0 = i := by
  let view := { indexResult initial with pos := pos }
  obtain ⟨read, _, _, count, _⟩ := significant_index saved.entry size pos i atRow
  have same : v.ntok = view.ntok := saved.count.trans count.symm
  have ranks : v.rank = view.rank := saved.ranks
  have rows : v.sig = view.sig := saved.rows
  change token_index view pos 0 = i at read
  rw [← read]
  simp only [token_index, «$block_token_index_0», «$block_token_index_1»,
    «$block_token_index_2», same, ranks, rows, Id.run, pure]

def Bumped (base : Skipping) (v : P) (i : UInt64) (q : P) : Prop :=
  Settles (fun n => some (openU (openV (skipLoop base n)) v)) (i,q) ∧
  Settles (fun n => «bump$fuel» n v) (i,q)

theorem indexed_pair {v initial : P} {t : Tokens} (saved : SavedIndex v initial t)
    (size : t.kind.size < 2^32) (i j : UInt64)
    (op : AtOperator t v.pos i) (live : token_kind t i ≠ k_eof)
    (next : AtOperator t (i+1) j) (skip : Skipping) :
    idx v 0 = i ∧ kind v = token_kind t i ∧
      ∃ q, Bumped skip v i q ∧ q.t = t ∧ idx q 0 = j ∧ kind q = token_kind t j := by
  have selected : idx v 0 = i := saved_lookup saved size _ _ op
  have current : AtOperator v.t v.pos i := saved.tokens.symm ▸ op
  have length : v.ntok.toNat = v.t.kind.size := by
    rw [saved.count, saved.tokens]
    exact Nat.mod_eq_of_lt (by omega)
  obtain ⟨u, path⟩ := to_operator v i current
  obtain ⟨ts, lookup⟩ := bumped_lookup path
  rw [saved.tokens] at ts
  rw [saved_lookup saved size _ _ next] at lookup
  refine ⟨selected, ?_, advance u, trace_bump skip length current
    (by rw [saved.tokens]; exact live) path, ts, lookup, ?_⟩
  · change tk v (idx v 0) = _
    rw [selected, tk_exact, saved.tokens]
  · change tk (advance u) (idx (advance u) 0) = _
    rw [lookup, tk_exact, ts]

theorem accepted_row (r : LexerRun) (t u : Tokens) (p d word stop : UInt64)
    (write : attempt r t p d word (k_lower, stop) = Sum.inr ((u, stop), d)) :
    Appended t u k_lower p r.classify := by
  have valid : k_lower ≠ k_error := by decide
  have plain : profile_kind k_lower r.profile word = k_lower := by
    simp [profile_kind, valid, Id.run, pure]
  have row := cursor_frame t p k_lower r.classify (r.symbol t p word (k_lower, stop))
  simp only [attempt_exact, plain, beq_iff_eq, valid, ite_false] at write
  split at write
  · contradiction
  · rw [show committed t p k_lower r.classify (r.symbol t p word (k_lower, stop)) = u from
      congrArg Prod.fst (congrArg Prod.fst (Sum.inr.inj write))] at row
    exact row

def UntilEnd (t : Tokens) (i : UInt64) : Prop :=
  ∀ j, i.toNat ≤ j → j < t.kind.size → trivia_kind (token_kind t j.toUInt64) = true

theorem appended_index {t u result : Tokens} {i p : UInt64} {c : Bool}
    (room : result.kind.size < 2^32) (live : i.toNat < t.kind.size)
    (gap : UntilEnd t (i+1)) (row : Appended t u k_lower p c)
    (rest : KindPrefix u result) :
    KindPrefix t result ∧ AtOperator result (i+1) t.kind.size.toUInt64 ∧
      token_kind result t.kind.size.toUInt64 = k_lower ∧
      t.kind.size.toUInt64.toNat = t.kind.size := by
  have earlier := kind_trans (kind_prefix row) rest
  have width : u.kind.size = t.kind.size + 1 := by rw [row.kinds, Array.size_push]
  have fits := rest.1
  have hit : t.kind.size.toUInt64.toNat = t.kind.size := Nat.mod_eq_of_lt (by omega)
  have last : token_kind result t.kind.size.toUInt64 = k_lower := by
    rw [rest.2 _ (by omega), member_kind, hit, row.kinds, Array.getElem?_push_size]
    rfl
  refine ⟨earlier, ⟨?_, by omega, ?_, by rw [last]; decide⟩, last, hit⟩
  · rw [UInt64.toNat_add, UInt64.toNat_one, Nat.mod_eq_of_lt (by omega)]
    omega
  intro j start before
  rw [earlier.2, gap j start (by omega)]
  rw [show j.toUInt64.toNat = j by exact Nat.mod_eq_of_lt (by omega)]
  omega

theorem grammar_kind (table : UInt8 → UInt64) (b : Array UInt8) (p : UInt64)
    (other pair : UInt8 × UInt64) (fits : b.size < 2^32) (word : UInt64)
    (scan : identifierScan table b p other (packed b p.toNat 8) (bom b) = some (word, pair))
    (target : String) (span : NameSpan b p (identifierEnd b p) target)
    (member : target ∈ Casts.targets) : pair.1 = k_lower := by
  have hit := target_start _ _ _ _ span member
  rw [ordinary_scan _ _ _ _ fits hit, lower_call] at scan
  dsimp only at scan
  rw [target_prefix _ _ _ _ span, keyword_target _ member] at scan
  exact congrArg Prod.fst (Prod.mk.inj (Option.some.inj scan)).2.symm

/-- Both generated bumps reach the same target row even with trivia before
    or after the cast. No target index or contextual word is assumed. -/
theorem cast_context (g : Grammar String String) (decisions : Decisions String String)
    (checked : Casts.checks g decisions) (op : Casts.Op)
    (r : LexerRun) (reader : SymbolReader) (calls : SymbolCalls) (base : MoveBase)
    (t : Tokens) (p d : UInt64) (classify : r.classify = true)
    (columns : Columns t r.classify) (space : t.kind.size.toUInt64 < r.maxTok)
    (target : String) (size : r.src.size < 2^32)
    (spelling : NameSpan r.src p (identifierEnd r.src p) target)
    (bits : Nat) (ready : SlotReady t bits)
    (small : bits+1 < 63) (fits : (freshID t).toNat < 2^32)
    (table : UInt8 → UInt64) (other pair : UInt8 × UInt64) (word : UInt64)
    (scan : identifierScan table r.src p other (packed r.src p.toNat 8) (bom r.src) =
      some (word, pair))
    (u : Tokens) (write : attempt (symbolsRun r reader (liveIntern calls base)) t p d word pair =
      Sum.inr ((u, pair.2), d))
    (result : Tokens) (rest : Successful r.src r.profile r.classify r.maxTok r.maxDiag u pair.2 result)
    (room : result.kind.size < 2^32) (v initial : P) (saved : SavedIndex v initial result)
    (i : UInt64) (atCast : AtOperator t v.pos i) (kindAt : token_kind t i = castKind op)
    (gap : UntilEnd t (i+1)) (skip : Skipping) :
    ordinaryAt r.src p ∧ pair.1 = k_lower ∧
      (∃ q, Bumped skip v i q ∧ castTarget q (kind v)) ↔ target ∈ Casts.targets := by
  have branch (isName : pair.1 = k_lower) (hit : ordinaryAt r.src p) :
      (∃ q, Bumped skip v i q ∧ castTarget q (kind v)) ↔
        target ∈ Casts.targets := by
    have row : Appended t u k_lower p r.classify := by
      have rewrite : pair = (k_lower, pair.2) := by rw [← isName]
      have w := write
      conv at w => lhs; rw [rewrite]
      exact accepted_row (symbolsRun r reader (liveIntern calls base)) t u p d word pair.2 w
    obtain ⟨kept, next, _, len⟩ := appended_index room atCast.2.1 gap row (kind_suffix rest)
    have cast := (kept.2 i atCast.2.1).trans kindAt
    have notEof : token_kind result i ≠ k_eof := by rw [cast]; cases op <;> decide
    obtain ⟨_, here, q, bump, after, index, _⟩ := indexed_pair saved room i _
      (earlier_index kept atCast) notEof next skip
    have current := here.trans cast
    have atSlot : (idx q 0).toNat = t.sym.size := by
      rw [index, len, columns.symbols, classify]
      rfl
    have linked := scanned_target g decisions checked op r reader calls base t p d classify
      space target size spelling bits ready small fits table other pair word scan u write q
      (by rw [after]; exact rest) atSlot
    constructor
    · rintro ⟨q', actual, valid⟩
      have eq := settles_unique _ bump.2 actual.2
      obtain rfl := (Prod.mk.inj eq).2
      rw [current, cast_trace g decisions checked op] at valid
      exact linked.mp ⟨hit, isName, valid⟩
    · intro accepted
      refine ⟨q, bump, ?_⟩
      rw [current, cast_trace g decisions checked op]
      exact (linked.mpr accepted).2.2
  constructor
  · exact fun h => (branch h.2.1 h.1).mp h.2.2
  · intro member
    have name := grammar_kind _ _ _ _ _ size _ scan _ spelling member
    have hit := target_start _ _ _ _ spelling member
    exact ⟨hit, name, (branch name hit).mpr member⟩

end Lookup.Vesper.InternerProof
