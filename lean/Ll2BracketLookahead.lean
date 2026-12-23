/- Token model of parse_bracket_type and bracket_type_at. Input starts after
   the opening bracket, with trivia removed. A candidate records the first
   decisive token, including the end of the outer group. -/
namespace Vesper.BracketLookahead

inductive Token where
  | left | right | semi | asWord | pathHead | other | eof
  deriving DecidableEq

inductive Kind where
  | shape | array | projection
  deriving DecidableEq

structure State where
  depth : Nat := 1
  subject : Bool := false
  afterAs : Bool := false

-- The contextual word "as" is also a lowercase path head.
def step (s : State) (t : Token) : Kind ⊕ State :=
  if s.afterAs && (t == .pathHead || t == .asWord) then .inl .projection
  else if t == .semi && s.depth == 1 then .inl .array
  else if t == .eof || (t == .right && s.depth == 1) then .inl .shape
  else
    let depth := match t with
      | .left => s.depth + 1
      | .right => s.depth - 1
      | _ => s.depth
    .inr ⟨depth, s.subject || s.depth == 1, s.depth == 1 && s.subject && t == .asWord⟩

def classify (s : State) : List Token → Kind
  | [] => .shape
  | t :: ts => match step s t with
    | .inl k => k
    | .inr next => classify next ts

-- A witness consumes only the prefix up to the decision. This allows a
-- proof about two witnesses that need not inspect the same length prefix.
inductive Candidate : State → List Token → Kind → Nat → Prop where
  | exhausted : Candidate s [] .shape 0
  | stop : step s t = .inl k → Candidate s (t :: ts) k 1
  | more : step s t = .inr next → Candidate next ts k n → Candidate s (t :: ts) k (n+1)

theorem candidate_correct (h : Candidate s ts k n) :
    classify s ts = k ∧ n ≤ ts.length := by
  induction h with
  | exhausted => exact ⟨rfl, Nat.le_refl _⟩
  | stop e => simp [classify, e]
  | more e _ ih => simp [classify, e, ih]

theorem bracket_classifier_disjoint (a : Candidate s ts k n) (b : Candidate s ts j m) :
    k = j :=
  (candidate_correct a).1.symm.trans (candidate_correct b).1

theorem scan_bounded (s : State) (ts : List Token) :
    ∃ n ≤ ts.length, Candidate s ts (classify s ts) n := by
  induction ts generalizing s with
  | nil => exact ⟨0, Nat.le_refl _, .exhausted⟩
  | cons t ts ih =>
    cases e : step s t with
    | inl k =>
      simp only [classify, e]
      exact ⟨1, Nat.succ_le_succ (Nat.zero_le _), .stop e⟩
    | inr next =>
      obtain ⟨n, bound, witness⟩ := ih next
      simp only [classify, e]
      exact ⟨n + 1, Nat.succ_le_succ bound, .more e witness⟩

example : classify {} [.left, .pathHead, .semi, .other, .right, .asWord, .pathHead] =
    .projection := by decide
example : classify {} [.left, .pathHead, .asWord, .pathHead, .right, .semi] =
    .array := by decide
example : classify {} [.pathHead, .other, .pathHead, .right, .semi] = .shape := by decide

end Vesper.BracketLookahead

#print axioms Vesper.BracketLookahead.candidate_correct
#print axioms Vesper.BracketLookahead.bracket_classifier_disjoint
#print axioms Vesper.BracketLookahead.scan_bounded
