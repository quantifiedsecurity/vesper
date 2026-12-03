import Std

namespace Vesper.ParserEof

-- scan models a normal lex_at return (some) or caught lexical failure
-- (none). The pure byte provider returns the EOF sentinel at length. The
-- first arm of lex_at returns tok(eof_kind(), i, i) there without raising.
-- An arithmetic failure has no normally completed parser step.
structure Token where
  kind : Int
  start : Int
  stop : Int

structure State where
  pos : Int
  last : Option Token
  done_ : Bool

inductive Steps (scan : Int → Option Token) (recovery : Int → Int → Prop)
    (eof error : Int) : Nat → State → State → Prop where
  | idle : k = 0 ∨ s.done_ = true → Steps scan recovery eof error k s s
  | emit : s.done_ = false → scan s.pos = some t → 0 ≤ t.stop →
      Steps scan recovery eof error 1 s ⟨t.stop, some t, t.kind == eof⟩
  | recover : s.done_ = false → scan s.pos = none → recovery s.pos finish → 0 ≤ finish →
      Steps scan recovery eof error 1 s ⟨finish, some ⟨error, s.pos, finish⟩, error == eof⟩
  | split : 1 < k → s.done_ = false →
      Steps scan recovery eof error (k / 2) s m →
      Steps scan recovery eof error (k - k / 2) m t → Steps scan recovery eof error k s t

def safe (len eof : Int) (s : State) : Prop :=
  0 ≤ s.pos ∧ s.pos ≤ len ∧ ∀ t, s.last = some t → t.kind = eof → t.start = len

theorem normal_bounds {scan : Int → Option Token} {recovery : Int → Int → Prop} {len eof error}
    (boundary : scan len = some ⟨eof, len, len⟩)
    (tokenBounds : ∀ i t, scan i = some t → 0 ≤ i → i ≤ len →
      t.stop ≤ len ∧ (t.kind = eof → t.start = len))
    (recovered : ∀ i j, recovery i j → i < len → j ≤ len)
    (different : error ≠ eof) {k s t} (run : Steps scan recovery eof error k s t)
    (initial : safe len eof s) : safe len eof t := by
  induction run with
  | idle => exact initial
  | emit _ h nonneg =>
    obtain ⟨endOK, eofOK⟩ := tokenBounds _ _ h initial.1 initial.2.1
    exact ⟨nonneg, endOK, by intro _ eq; cases eq; exact eofOK⟩
  | @recover end_ s _ failed h nonneg =>
    have inside : s.pos < len := by
      have bound := initial.2.1
      have neq : s.pos ≠ len := fun eq => by simp [eq, boundary] at failed
      omega
    exact ⟨nonneg, recovered _ _ h inside, by intro _ eq; cases eq; simp [different]⟩
  | split _ _ _ _ left right => exact right (left initial)

theorem parser_eof_offset {scan : Int → Option Token} {recovery : Int → Int → Prop} {len eof error}
    (boundary : scan len = some ⟨eof, len, len⟩)
    (tokenBounds : ∀ i t, scan i = some t → 0 ≤ i → i ≤ len →
      t.stop ≤ len ∧ (t.kind = eof → t.start = len))
    (recovered : ∀ i j, recovery i j → i < len → j ≤ len) (different : error ≠ eof)
    (nonnegative : 0 ≤ len) {k s t}
    (run : Steps scan recovery eof error k ⟨0, none, false⟩ s)
    (last : s.last = some t) (finalKind : t.kind = eof) : t.start = len := by
  have valid : safe len eof ⟨0, none, false⟩ := by simp [safe, nonnegative]
  exact (normal_bounds boundary tokenBounds recovered different run valid).2.2 _ last finalKind

end Vesper.ParserEof
