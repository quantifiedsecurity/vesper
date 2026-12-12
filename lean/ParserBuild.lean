import ParserEof
import ParserOwnership

namespace Vesper.ParserBuild

open ParserEof (Token State)

/-- Complementing a negative parser digest preserves its previous word value. -/
theorem digest_complement_eq_subtract (hash : BitVec 64) :
    hash ^^^ (-1#64) = (-1#64) - hash := by
  rw [BitVec.neg_one_eq_allOnes, BitVec.xor_allOnes, BitVec.not_eq_neg_add,
    ← BitVec.neg_one_eq_allOnes]
  simp only [BitVec.sub_eq_add_neg]
  exact BitVec.add_comm _ _

/-- The normalized digest remains outside the negative diagnostic range. -/
theorem normalized_digest_nonnegative (hash : BitVec 64) :
    0 ≤ (if hash.toInt < 0 then hash ^^^ (-1#64) else hash).toInt := by
  split
  · rename_i negative
    rw [BitVec.neg_one_eq_allOnes, BitVec.xor_allOnes]
    apply BitVec.toInt_nonneg_of_msb_false
    have sign : hash.msb = true := by
      cases isSet : hash.msb
      · have nonnegative := BitVec.toInt_nonneg_of_msb_false isSet
        omega
      · rfl
    simp [BitVec.msb_not, sign]
  · omega

-- A normal syntax_lex_steps execution writes one row per live leaf.
-- Later grammar operations preserve these columns. The row address is
-- always the old count, both for ordinary and recovered tokens.
structure Lexer where
  scanState : State
  count : Nat

def emit (s : Lexer) (t : Token) (eof : Int) : Lexer :=
  ⟨⟨t.stop, some t, t.kind == eof⟩, s.count + 1⟩

inductive Lex (row : Nat → Token) (limit : Nat)
    (scan : Int → Option Token) (recover : Int → Int → Prop) (eof error : Int) :
    Nat → Lexer → Lexer → Prop where
  | idle : k = 0 ∨ s.scanState.done_ = true → Lex row limit scan recover eof error k s s
  | token : s.scanState.done_ = false → scan s.scanState.pos = some (row s.count) →
      0 ≤ (row s.count).stop → ((row s.count).kind = eof ∨ s.count < limit) →
      Lex row limit scan recover eof error 1 s (emit s (row s.count) eof)
  | recovered : s.scanState.done_ = false → scan s.scanState.pos = none →
      recover s.scanState.pos finish → row s.count = ⟨error, s.scanState.pos, finish⟩ →
      0 ≤ finish → s.count < limit →
      Lex row limit scan recover eof error 1 s (emit s (row s.count) eof)
  | split : 1 < k → s.scanState.done_ = false →
      Lex row limit scan recover eof error (k / 2) s m →
      Lex row limit scan recover eof error (k - k / 2) m t →
      Lex row limit scan recover eof error k s t

private theorem scanner_steps {row limit scan recover eof error k s t}
    (run : Lex row limit scan recover eof error k s t) :
    ParserEof.Steps scan recover eof error k s.scanState t.scanState := by
  induction run with
  | idle h => exact .idle h
  | token live scanned valid _ => exact .emit live scanned valid
  | recovered live failed recovered rowEq valid _ =>
    simp only [emit, rowEq]
    exact .recover live failed recovered valid
  | split size live _ _ left right => exact .split size live left right

def isEof (row : Nat → Token) (eof : Int) (i : Nat) := (row i).kind == eof

private structure Written (row : Nat → Token) (eof : Int) (limit : Nat) (s : Lexer) : Prop where
  rows : ParserOwnership.Emitted (isEof row eof) s.count s.scanState.done_
  addressable : s.count ≤ limit + 1
  capacity : s.scanState.done_ = false → s.count ≤ limit
  last : s.scanState.done_ = true → ∃ i, s.count = i+1 ∧
    s.scanState.last = some (row i) ∧ (row i).kind = eof

private theorem append_row {row eof limit s} (w : Written row eof limit s)
    (live : s.scanState.done_ = false) (room : (row s.count).kind = eof ∨ s.count < limit) :
    Written row eof limit (emit s (row s.count) eof) := by
  have rows := w.rows
  rw [live] at rows
  refine ⟨.token rows, Nat.succ_le_succ (w.capacity live), ?_, ?_⟩
  · simp only [emit, beq_eq_false_iff_ne]
    intro ne
    exact Nat.succ_le_of_lt (room.resolve_left ne)
  · simp only [emit, beq_iff_eq]
    exact fun endKind => ⟨_, rfl, rfl, endKind⟩

private theorem write_rows {row limit scan recover eof error k s t}
    (run : Lex row limit scan recover eof error k s t) (w : Written row eof limit s) :
    Written row eof limit t ∧ (t.scanState.done_ = false →
      s.scanState.done_ = false ∧ t.count = s.count + k) := by
  induction run with
  | idle h =>
    refine ⟨w, fun live => ⟨live, ?_⟩⟩
    rcases h with rfl | done_
    · simp
    · simp [live] at done_
  | token live _ _ room => exact ⟨append_row w live room, fun _ => ⟨live, rfl⟩⟩
  | recovered live _ _ _ _ room => exact ⟨append_row w live (Or.inr room), fun _ => ⟨live, rfl⟩⟩
  | split _ _ _ _ left right =>
    obtain ⟨mid, a⟩ := left w
    obtain ⟨final, b⟩ := right mid
    refine ⟨final, fun live => ?_⟩
    obtain ⟨mLive, rightCount⟩ := b live
    obtain ⟨sLive, leftCount⟩ := a mLive
    exact ⟨sLive, by omega⟩

def initial : Lexer := ⟨⟨0, none, false⟩, 0⟩

open ParserOwnership (Cursor Machine Run)

-- parse_items returns its cursor at EOF. Both other branches recurse,
-- including the diagnosed bump when an item consumed no input.
inductive Items (trivia eof : Nat → Bool) : Machine → Cursor → Machine → Cursor → Prop where
  | stop : c ∈ s.cursors → eof c.index = true → Items trivia eof s c s c
  | item : eof c.index = false → Run trivia eof s u → u.stack = s.stack →
      Items trivia eof u next t out → Items trivia eof s c t out

private theorem run_append {t e s u v} (left : Run t e s u) (right : Run t e u v) :
    Run t e s v := by
  induction left with
  | done => exact right
  | next step _ ih => exact .next step (ih right)

private theorem items_return {t e s c u out} (r : Items t e s c u out) :
    Run t e s u ∧ out ∈ u.cursors ∧ e out.index = true ∧ u.stack = s.stack := by
  induction r with
  | stop member atEnd => exact ⟨.done, member, atEnd, rfl⟩
  | item _ iteration balanced _ ih =>
    obtain ⟨tail, member, atEnd, stack⟩ := ih
    exact ⟨run_append iteration tail, member, atEnd, stack.trans balanced⟩

-- syntax_put permits only nonnegative stored words. On normal returns
-- checked arithmetic agrees with the integer expression in encode.
def returnValue (diagnostics code scale offset : Nat) (digest : Int) : Int :=
  if diagnostics > 0 then -1 - (↑(code * scale + offset) : Int) else digest

-- The grammar and lexer use the same token table, even on recovery.
-- The propositions below are the scanner VCs and grammar transitions
-- checked by the source refinement runner.
theorem normal_parse_build {row limit scan recover eof error len final}
    (boundary : scan len = some ⟨eof, len, len⟩)
    (bounds : ∀ i t, scan i = some t → 0 ≤ i → i ≤ len →
      t.stop ≤ len ∧ (t.kind = eof → t.start = len))
    (recovery : ∀ i j, recover i j → i < len → j ≤ len)
    (different : error ≠ eof) (nonnegative : 0 ≤ len)
    (lexed : Lex row limit scan recover eof error (limit + 1) initial final)
    (isTrivia : Int → Bool) (eofSignificant : isTrivia eof = false)
    {owners diagnostics first machine cursor}
    (sig : ParserOwnership.Significant (fun i => isTrivia (row i).kind) 0 first)
    (grammar : Items (fun i => isTrivia (row i).kind) (isEof row eof)
      ⟨⟨owners, diagnostics⟩, [⟨0, first⟩], [1], 1⟩ ⟨0, first⟩ machine cursor)
    {code scale offset : Nat} {digest : Int}
    (success : returnValue machine.memory.diagnostics code scale offset digest ≥ 0) :
    machine.stack = [1] ∧ cursor.first < final.count ∧ final.count ≤ limit+1 ∧ 0 < final.count ∧
    (row (final.count-1)).kind = eof ∧ (row (final.count-1)).start = len ∧
    ∀ k < final.count-1, isTrivia (row k).kind = false →
      (if cursor.first ≤ k ∧ k < final.count-1 then 1 else machine.memory.owner k) > 1 := by
  have start : Written row eof limit initial :=
    ⟨.empty, Nat.zero_le _, fun _ => Nat.zero_le _, by simp [initial]⟩
  obtain ⟨written, progress⟩ := write_rows lexed start
  have done_ : final.scanState.done_ = true := by
    cases h : final.scanState.done_ with
    | true => rfl
    | false =>
      have full := (progress h).2
      have space := written.capacity h
      simp only [initial, Nat.zero_add] at full
      omega
  obtain ⟨last, count, lastRow, lastKind⟩ := written.last done_
  have eofOffset := ParserEof.parser_eof_offset boundary bounds recovery different nonnegative
    (scanner_steps lexed) lastRow lastKind
  have rows := written.rows
  rw [done_, count] at rows
  have lastMarker : isEof row eof last = true := by simp [isEof, lastKind]
  obtain ⟨body, returnedCursor, atEof, restoredRoot⟩ := items_return grammar
  have accepted : machine.memory.diagnostics = 0 := by
    apply Nat.eq_zero_of_not_pos
    intro hasDiagnostics
    simp only [returnValue, ite_eq_left hasDiagnostics] at success
    have nonneg := Int.natCast_nonneg (code * scale + offset)
    omega
  have ownership := ParserOwnership.accepted_nontrivia_owners _ _ _ rows lastMarker
    (by simpa [lastKind] using eofSignificant) sig (.next .openNode body)
    returnedCursor atEof accepted
  have before := ParserOwnership.cursor_start_bounded lastMarker
    (by simpa [lastKind] using eofSignificant) sig (.next .openNode body) returnedCursor
  refine ⟨restoredRoot, by omega, written.addressable, ?_⟩
  simpa [count, lastKind, eofOffset, ParserOwnership.attach] using ownership

end Vesper.ParserBuild
