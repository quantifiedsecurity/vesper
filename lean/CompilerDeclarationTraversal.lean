/- The successful scan performed by c_next_decl and c_{validate_adts,functions}
   in packages/vesper-compiler/src/check_driver.ves. The type D carries whole
   declarations, so membership in the validation trace requires the original
   declaration, not just another declaration of the same name.

   The model takes the decoded source list, byte names and declaration-class
   test as inputs. The source linkage to c_decl, c_name and the completed
   validator calls remains an obligation of the native checker.
-/
import Init.Data.List.Lex

namespace Vesper.CompilerDeclarationTraversal

abbrev Name := List Nat

-- c_{less,equal}_bytes on a shared immutable source. A span (start, end)
-- with start ≤ end has remaining length end - start; advancing both indices
-- consumes one byte of each span on every recursive call.
def span (read : Nat → Nat) (start : Nat) : Nat → Name
  | 0 => []
  | n+1 => read start :: span read (start+1) n

def lessBytes (read : Nat → Nat) (a b : Nat) : Nat → Nat → Bool
  | 0, n => n != 0
  | _+1, 0 => false
  | m+1, n+1 =>
    if read a == read b then lessBytes read (a+1) (b+1) m n else decide (read a < read b)

theorem less_bytes_lex (read : Nat → Nat) (a b m n : Nat) :
    lessBytes read a b m n = true ↔ span read a m < span read b n := by
  induction m generalizing a b n with
  | zero => cases n <;> simp [lessBytes, span]
  | succ m ih =>
    cases n with
    | zero => simp [lessBytes, span]
    | succ n =>
      by_cases h : read a = read b
      · simp [lessBytes, span, h, ih]
      · simp [lessBytes, span, h, List.cons_lt_cons_iff]

def equalBytes (read : Nat → Nat) (a b : Nat) : Nat → Bool
  | 0 => true
  | n+1 => read a == read b && equalBytes read (a+1) (b+1) n

theorem equal_bytes_eq (read : Nat → Nat) (a b n : Nat) :
    equalBytes read a b n = true ↔ span read a n = span read b n := by
  induction n generalizing a b with
  | zero => simp [equalBytes, span]
  | succ n ih => simp [equalBytes, span, ih]

-- next_sig returns the first nontrivia token at or after a decoder cursor.
-- lex_at must put its input offset in each token it returns. Under that
-- condition a subsequent lookup at the returned start finds the same token.
structure Token where
  start : Nat
  stop : Nat
  trivia : Bool

inductive Significant (lex : Nat → Option Token) : Nat → Token → Prop where
  | here : lex i = some t → t.trivia = false → Significant lex i t
  | skip : lex i = some t → t.trivia = true →
      Significant lex t.stop u → Significant lex i u

theorem same_significant_at_start {lex : Nat → Option Token}
    (starts : ∀ i t, lex i = some t → t.start = i)
    {i t} (result : Significant lex i t) : Significant lex t.start t := by
  induction result with
  | here h ht => exact Significant.here (by rwa [starts _ _ h]) ht
  | skip _ _ _ ih => exact ih

variable {D : Type} (name : D → Name) (eligible : D → Bool)

def later (last : Option Name) (current : Name) : Bool :=
  match last with
  | none => true
  | some previous => decide (previous < current)

def keepBetter (old : Option D) (d : D) : Option D :=
  match old with
  | none => some d
  | some b => if name d < name b then some d else old

def scan (last : Option Name) : List D → Option D → Option D
  | [], best => best
  | d :: ds, best =>
    let next := if eligible d && later last (name d) then keepBetter name best d else best
    scan last ds next

def bounds (best : Option D) (d : D) : Prop :=
  ∃ b, best = some b ∧ name b ≤ name d

private theorem better_bounds (old : Option D) (d : D) :
    bounds name (keepBetter name old d) d := by
  cases old with
  | none => exact ⟨d, rfl, Std.le_refl _⟩
  | some b =>
    by_cases h : name d < name b
    · exact ⟨d, by simp [keepBetter, h], Std.le_refl _⟩
    · exact ⟨b, by simp [keepBetter, h], h⟩

private theorem better_retains {old : Option D} {d q : D} (h : bounds name old q) :
    bounds name (keepBetter name old d) q := by
  obtain ⟨b, rfl, hb⟩ := h
  by_cases hlt : name d < name b
  · exact ⟨d, by simp [keepBetter, hlt], Std.le_trans (Std.le_of_lt hlt) hb⟩
  · exact ⟨b, by simp [keepBetter, hlt], hb⟩

theorem scan_bounds (last : Option Name) (ds : List D) (best : Option D) (q : D)
    (h : bounds name best q ∨ (q ∈ ds ∧ eligible q ∧ later last (name q))) :
    bounds name (scan name eligible last ds best) q := by
  induction ds generalizing best with
  | nil => simpa [scan] using h
  | cons d ds ih =>
    unfold scan
    apply ih
    by_cases htest : eligible d && later last (name d)
    · simp [htest]
      rcases h with hb | ⟨hq, he, hl⟩
      · exact Or.inl (better_retains name hb)
      · rcases List.mem_cons.mp hq with rfl | tail
        · exact Or.inl (better_bounds name best q)
        · exact Or.inr ⟨tail, he, hl⟩
    · simp [htest]
      rcases h with hb | ⟨hq, he, hl⟩
      · exact Or.inl hb
      · rcases List.mem_cons.mp hq with rfl | tail
        · simp [he, hl] at htest
        · exact Or.inr ⟨tail, he, hl⟩

theorem scan_origin (last : Option Name) (ds : List D) (best : Option D) (q : D)
    (h : scan name eligible last ds best = some q) :
    best = some q ∨ (q ∈ ds ∧ eligible q ∧ later last (name q)) := by
  induction ds generalizing best with
  | nil => exact Or.inl h
  | cons d ds ih =>
    unfold scan at h
    rcases ih _ h with step | ⟨tail, he, hl⟩
    · by_cases htest : eligible d && later last (name d)
      · simp [htest] at step
        have hs : best = some q ∨ d = q := by
          cases best with
          | none => simp [keepBetter] at step; exact Or.inr step
          | some b =>
            by_cases hb : name d < name b
            · simp [keepBetter, hb] at step; exact Or.inr step
            · simpa [keepBetter, hb] using Or.inl (b := d = q) step
        rcases hs with hb | rfl
        · exact Or.inl hb
        · exact Or.inr ⟨List.mem_cons_self, by simpa using htest⟩
      · exact Or.inl (by simpa [htest] using step)
    · exact Or.inr ⟨List.mem_cons_of_mem _ tail, he, hl⟩

-- Induction over finite successful returns; failed validators provide no trace.
inductive Returned (ds : List D) : Option Name → List D → Prop where
  | stop : scan name eligible last ds none = none → Returned ds last []
  | visit : scan name eligible last ds none = some d →
      Returned ds (some (name d)) tail → Returned ds last (d :: tail)

theorem every_eligible_visited {ds trace : List D} {last : Option Name}
    (unique : ∀ a ∈ ds, ∀ b ∈ ds, eligible a → eligible b → name a = name b → a = b)
    (returned : Returned name eligible ds last trace) :
    ∀ q ∈ ds, eligible q → later last (name q) → q ∈ trace := by
  induction returned with
  | stop empty =>
    intro q hq he hl
    have h := scan_bounds name eligible _ ds none q (Or.inr ⟨hq, he, hl⟩)
    simp [empty, bounds] at h
  | @visit last d tail chosen _ ih =>
    intro q hq he hl
    have horigin := scan_origin name eligible last ds none d chosen
    simp at horigin
    obtain ⟨b, hb, hle⟩ := scan_bounds name eligible last ds none q (Or.inr ⟨hq, he, hl⟩)
    rw [chosen] at hb
    cases Option.some.inj hb
    by_cases hlt : name d < name q
    · exact List.mem_cons_of_mem _ (ih q hq he (by simp [later, hlt]))
    · have equal : name d = name q := Std.le_antisymm hle hlt
      have same := unique d horigin.1 q hq horigin.2.1 he equal
      subst q
      exact List.mem_cons_self

-- c_validate_decls calls c_reserved_decl on the head, then uses c_find on
-- the remainder. Structs and enums use the same namespace in that lookup.
variable (group : D → Nat)

def findDuplicate (d : D) : List D → Option D
  | [] => none
  | q :: ds => if group d = group q ∧ name d = name q then some q else findDuplicate d ds

theorem absent_iff (d : D) (ds : List D) :
    findDuplicate name group d ds = none ↔
      ∀ q ∈ ds, group d = group q → name d ≠ name q := by
  induction ds with
  | nil => simp [findDuplicate]
  | cons q ds ih =>
    by_cases same : group d = group q ∧ name d = name q
    · simp [findDuplicate, same]
    · simp [findDuplicate, same, ih]
      exact fun _ hg hn => same ⟨hg, hn⟩

inductive Reserved : List D → List D → Prop where
  | eof : Reserved [] []
  | visit : findDuplicate name group d ds = none →
      Reserved ds tail → Reserved (d :: ds) (d :: tail)

theorem reservation_trace {ds trace : List D} (h : Reserved name group ds trace) :
    ds = trace := by
  induction h with
  | eof => rfl
  | visit _ _ ih => simp [ih]

theorem unique_names {ds trace : List D} (h : Reserved name group ds trace) :
    ∀ a ∈ ds, ∀ b ∈ ds, group a = group b → name a = name b → a = b := by
  induction h with
  | eof => simp
  | @visit d ds tail noDup _ ih =>
    intro a ha b hb hg hn
    have absent := (absent_iff name group d ds).mp noDup
    rcases List.mem_cons.mp ha with rfl | haTail
    · rcases List.mem_cons.mp hb with rfl | hbTail
      · rfl
      · exact False.elim (absent b hbTail hg hn)
    · rcases List.mem_cons.mp hb with rfl | hbTail
      · exact False.elim (absent a haTail hg.symm hn.symm)
      · exact ih a haTail b hbTail hg hn

-- Instantiate once with the ADT namespace and once with the function
-- namespace. Starting from none represents the EOF sentinel for "last".
theorem validator_coverage {ds reserved visits : List D} {target : Nat}
    (decls : Reserved name group ds reserved)
    (validated : Returned name (fun d => group d == target) ds none visits) :
    ∀ d ∈ ds, group d = target → d ∈ reserved ∧ d ∈ visits := by
  intro d hd kind
  have unique := unique_names name group decls
  have visited := every_eligible_visited name (fun x => group x == target)
    (fun a ha b hb ea eb => unique a ha b hb ((beq_iff_eq.mp ea).trans (beq_iff_eq.mp eb).symm))
    validated d hd (by simp [kind]) rfl
  exact ⟨reservation_trace name group decls ▸ hd, visited⟩

end Vesper.CompilerDeclarationTraversal
