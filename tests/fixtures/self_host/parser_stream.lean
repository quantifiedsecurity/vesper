-- The normal returns of syntax_lex_steps. The typed-source check establishes
-- the split rule and the leaf transition, including the write of kind to the
-- record at the old count. No property of the input or lexer is assumed.
namespace ParserStream
open Vesper

structure Stream where
  count : Nat
  lastKind : Option Int64
  done_ : Bool

def limit := max_tokens.toInt.toNat

inductive Run : Nat → Stream → Stream → Prop where
  | idle : k = 0 ∨ s.done_ = true → Run k s s
  | emit : s.done_ = false → (kind = eof_kind ∨ s.count < limit) →
      Run 1 s ⟨s.count + 1, some kind, kind == eof_kind⟩
  | split : 1 < k → s.done_ = false → Run (k / 2) s m → Run (k - k / 2) m t → Run k s t

def valid (s : Stream) :=
  if s.done_ then 0 < s.count ∧ s.count ≤ limit + 1 ∧ s.lastKind = some eof_kind
  else s.count ≤ limit

theorem law {k s t} (run : Run k s t) (initial : valid s) :
    valid t ∧ (t.done_ = false → s.done_ = false ∧ t.count = s.count + k) := by
  induction run with
  | idle base =>
    refine ⟨initial, fun open_ => ⟨open_, ?_⟩⟩
    rcases base with rfl | done_
    · omega
    · simp [open_] at done_
  | @emit kind s active allowed =>
    simp [valid, active] at initial
    rcases allowed with he | space
    · subst_vars; simp [valid, initial, Nat.succ_le_succ]
    · by_cases h : kind = eof_kind
      · subst_vars; simp [valid, Nat.succ_le_succ, initial]
      · simp [valid, h, active, Nat.succ_le_of_lt space]
  | @split k s m t _ _ _ _ left right =>
    obtain ⟨middle, a⟩ := left initial
    obtain ⟨final, b⟩ := right middle
    refine ⟨final, fun active => ?_⟩
    obtain ⟨mActive, mt⟩ := b active
    obtain ⟨sActive, sm⟩ := a mActive
    exact ⟨sActive, by omega⟩

theorem lexed_count_and_eof_kind {t : Stream}
    (run : Run syntax_token_budget.toInt.toNat ⟨0, none, false⟩ t) :
    0 < t.count ∧ t.count ≤ syntax_token_budget.toInt.toNat ∧ t.lastKind = some eof_kind := by
  have budget : syntax_token_budget.toInt.toNat = limit + 1 := by decide
  obtain ⟨shape, progress⟩ := law run (by simp [valid])
  cases h : t.done_ with
  | true => simpa [valid, h, budget] using shape
  | false =>
    have exactCount := (progress h).2
    simp [valid, h] at shape
    rw [budget] at exactCount
    simp at exactCount
    omega

end ParserStream
