import Init

namespace Vesper.ParserOwnership

-- Token columns are immutable after syntax_lex. The grammar gate checks
-- every construction of (token_pos, index, cur), including joins, recursive
-- calls, and old cursors recovered from locals.
structure Cursor where
  first : Nat
  index : Nat

inductive Significant (trivia : Nat → Bool) : Nat → Nat → Prop where
  | here : trivia i = false → Significant trivia i i
  | skip : trivia i = true → Significant trivia (i+1) j → Significant trivia i j

private theorem skipped {t : Nat → Bool} {i j} (s : Significant t i j) :
    i ≤ j ∧ ∀ k, i ≤ k → k < j → t k = true := by
  induction s with
  | here => exact ⟨Nat.le_refl _, by omega⟩
  | @skip i j yes _ ih =>
    refine ⟨by omega, fun k lo hi => ?_⟩
    by_cases h : k = i
    · simpa [h] using yes
    · exact ih.2 k (by omega) hi

theorem significant_bounded {t : Nat → Bool} {lo i eof : Nat} (sig : Significant t lo i)
    (inTable : lo ≤ eof) (lastToken : t eof = false) : i ≤ eof := by
  apply Classical.byContradiction
  intro beyond
  have wrong := (skipped sig).2 eof inTable (by omega)
  simp [lastToken] at wrong

structure Memory where
  owner : Nat → Nat
  diagnostics : Nat

def attach (m : Memory) (lo hi id : Nat) : Memory :=
  { m with owner := fun k => if lo ≤ k ∧ k < hi then id else m.owner k }

private def claim (m : Memory) (k : Nat) : Prop := m.diagnostics > 0 ∨ m.owner k > 1
private def certified (trivia : Nat → Bool) (m : Memory) (c : Cursor) : Prop :=
  Significant trivia c.first c.index ∧ ∀ k < c.first, trivia k = false → claim m k

private theorem old_claim (m : Memory) (lo hi id : Nat)
    (openNode : id > 1 ∨ m.diagnostics > 0) {k} (old : claim m k) :
    claim (attach m lo hi id) k := by
  unfold claim attach at *
  simp only
  split <;> omega

private theorem new_cursor {t : Nat → Bool} {m c next owner}
    (old : certified t m c) (later : Significant t (c.index+1) next)
    (openNode : owner > 1 ∨ m.diagnostics > 0) :
    certified t (attach m c.first (c.index+1) owner) ⟨c.index+1, next⟩ := by
  refine ⟨later, fun k hi significant => ?_⟩
  by_cases before : k < c.first
  · exact old_claim _ _ _ _ openNode (old.2 _ before significant)
  · have inside : c.first ≤ k ∧ k < c.index+1 := ⟨by omega, hi⟩
    simp [claim, attach, inside]
    omega

-- The ordered stack holds each syntax_open_node_cell value. Opening a node
-- saves the old cell at its fresh node record; closing reads that saved
-- value. Only count increases. Children of the module therefore have IDs
-- >= 2, even when a nested grammar call restores an earlier cursor.
structure Machine where
  memory : Memory
  cursors : List Cursor
  stack : List Nat
  count : Nat

inductive Step (trivia : Nat → Bool) (isEof : Nat → Bool) : Machine → Machine → Prop where
  | openNode : Step trivia isEof s { s with count := s.count+1, stack := (s.count+1) :: s.stack }
  | closeNode : s.stack = top :: tail → Step trivia isEof s { s with stack := tail }
  | issue : n > 0 → Step trivia isEof s { s with memory := { s.memory with diagnostics := n } }
  | advance : c ∈ s.cursors → isEof c.index = false → Significant trivia (c.index+1) next →
      s.stack = top :: tail → (tail ≠ [] ∨ s.memory.diagnostics > 0) →
      Step trivia isEof s { s with
        memory := attach s.memory c.first (c.index+1) top
        cursors := ⟨c.index+1, next⟩ :: s.cursors }

private def invariant (trivia : Nat → Bool) (s : Machine) : Prop :=
  (∀ c ∈ s.cursors, certified trivia s.memory c) ∧
  (∀ id ∈ s.stack, 0 < id ∧ id ≤ s.count) ∧ s.stack.Pairwise (· > ·)

private theorem step_preserves {t e s s'} (h : Step t e s s') (inv : invariant t s) : invariant t s' := by
  rcases inv with ⟨cs, ids, ordered⟩
  cases h with
  | openNode =>
    refine ⟨cs, ?_, List.pairwise_cons.mpr ⟨?_, ordered⟩⟩
    · intro id mem
      rcases List.mem_cons.mp mem with rfl | rest
      · simp
      · have p := ids id rest; dsimp; omega
    · intro id mem; have p := ids id mem; omega
  | closeNode eq =>
    rw [eq] at ids ordered
    exact ⟨cs, fun id h => ids id (List.mem_cons_of_mem _ h), (List.pairwise_cons.mp ordered).2⟩
  | issue positive =>
    refine ⟨fun c mem => ⟨(cs c mem).1, fun _ _ _ => Or.inl positive⟩, ids, ordered⟩
  | @advance c next top tail _ mem _ later eq guarded =>
    have allowed : top > 1 ∨ s.memory.diagnostics > 0 := by
      rcases guarded with child | err
      · cases tail with
        | nil => contradiction
        | cons parent rest =>
          rw [eq] at ids ordered
          have lt := (List.pairwise_cons.mp ordered).1 parent List.mem_cons_self
          have positive := (ids parent (List.mem_cons_of_mem _ List.mem_cons_self)).1
          exact Or.inl (by omega)
      · exact Or.inr err
    refine ⟨?_, ids, ordered⟩
    intro other found
    rcases List.mem_cons.mp found with rfl | old
    · exact new_cursor (cs _ mem) later allowed
    · exact ⟨(cs _ old).1, fun k hi sig => old_claim _ _ _ _ allowed ((cs _ old).2 k hi sig)⟩

inductive Run (trivia isEof : Nat → Bool) : Machine → Machine → Prop where
  | done : Run trivia isEof s s
  | next : Step trivia isEof s u → Run trivia isEof u v → Run trivia isEof s v

private theorem run_preserves {t e s u} (run : Run t e s u) (inv : invariant t s) : invariant t u := by
  induction run with
  | done => exact inv
  | next step _ ih => exact ih (step_preserves step inv)

private theorem bounded_cursors {t e s u eof} (run : Run t e s u) (last : e eof = true)
    (nontrivia : t eof = false) (bounds : ∀ c ∈ s.cursors, c.index ≤ eof) :
    ∀ c ∈ u.cursors, c.index ≤ eof := by
  induction run with
  | done => exact bounds
  | next step _ ih =>
    apply ih
    cases step with
    | openNode | closeNode | issue => exact bounds
    | advance mem live significant _ _ =>
      intro x hx
      rcases List.mem_cons.mp hx with rfl | old
      · have bound := bounds _ mem
        apply significant_bounded significant _ nontrivia
        have ne := mt (congrArg e) (show e _ ≠ e eof by rw [live,last]; decide)
        omega
      · exact bounds _ old

theorem cursor_start_bounded {t e owners diags first out c eof}
    (last : e eof = true) (nontrivia : t eof = false) (initial : Significant t 0 first)
    (grammar : Run t e ⟨⟨owners, diags⟩, [⟨0, first⟩], [], 0⟩ out)
    (returnedCursor : c ∈ out.cursors) : c.first ≤ eof := by
  have inv : invariant t ⟨⟨owners, diags⟩, [⟨0, first⟩], [], 0⟩ :=
    ⟨by simpa [certified] using initial, by simp, by simp⟩
  have sig := ((run_preserves grammar inv).1 c returnedCursor).1
  have index := bounded_cursors grammar last nontrivia
    (by simpa using significant_bounded initial (Nat.zero_le eof) nontrivia) c returnedCursor
  exact Nat.le_trans (skipped sig).1 index

-- A nonnegative parse_build return took the no-diagnostics branch. Its
-- last attachment, done under the module root, covers trailing trivia only.
-- A no-progress recovery bump is allowed under the root after syntax_issue.
-- Each lexer leaf writes the old count and increments it. Once an EOF has
-- been emitted all subsequent leaves are idle, including in a split budget.
inductive Emitted (isEof : Nat → Bool) : Nat → Bool → Prop where
  | empty : Emitted isEof 0 false
  | token : Emitted isEof n false → Emitted isEof (n+1) (isEof n)

private theorem earlier_tokens {e n done} (written : Emitted e n done) :
    ∀ k < n, e k = true → done = true ∧ k+1 = n := by
  induction written with
  | empty => omega
  | @token n _ ih =>
    intro k bound marker
    by_cases eq : k = n
    · simpa [eq] using marker
    · have impossible := (ih k (by omega) marker).1
      contradiction

theorem accepted_nontrivia_owners (t isEof : Nat → Bool) (owners : Nat → Nat) {diags first eof out c}
    (lexed : Emitted isEof (eof+1) true) (last : isEof eof = true) (lastToken : t eof = false)
    (initial : Significant t 0 first)
    (grammar : Run t isEof ⟨⟨owners, diags⟩, [⟨0, first⟩], [], 0⟩ out)
    (returnedCursor : c ∈ out.cursors) (eofKind : isEof c.index = true)
    (accepted : out.memory.diagnostics = 0) :
    ∀ k < eof, t k = false → (attach out.memory c.first eof 1).owner k > 1 := by
  have inv : invariant t ⟨⟨owners, diags⟩, [⟨0, first⟩], [], 0⟩ :=
    ⟨by simpa [certified] using initial, by simp, by simp⟩
  have bound := bounded_cursors grammar last lastToken
    (by simpa using significant_bounded initial (Nat.zero_le eof) lastToken) c returnedCursor
  have eofReturn : c.index = eof := by
    apply Classical.byContradiction
    intro apart
    have rightmost := (earlier_tokens lexed c.index (by omega) eofKind).2
    omega
  have cert := (run_preserves grammar inv).1 c returnedCursor
  intro k hi nontrivia
  have before : k < c.first := by
    apply Classical.byContradiction
    intro nlt
    have ht := (skipped cert.1).2 k (Nat.le_of_not_gt nlt) (eofReturn ▸ hi)
    simp [nontrivia] at ht
  have h := cert.2 k before nontrivia
  simpa [claim, attach, Nat.not_le_of_gt before, accepted] using h

end Vesper.ParserOwnership
