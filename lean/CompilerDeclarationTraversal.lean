/- The successful scan performed by c_next_decl and c_{validate_adts,functions}
   in packages/vesper-compiler/src/check_driver.ves. The type D carries whole
   declarations, so membership in the validation trace requires the original
   declaration, not just another declaration of the same name.

   The typed-source checks in tests/fixtures/self_host/validator_steps.rs
   (at the rust-compiler-final tag)
   compare each recursive step to the equations below. The checker input
   is a fixed byte provider which returns EOF outside its source bounds.
-/
import Init.Data.List.Lex

namespace Vesper.CompilerDeclarationTraversal

noncomputable section

abbrev Name := List Nat

-- c_{less,equal}_bytes on a shared immutable source. A span (start, end)
-- with start ≤ end has remaining length end - start; advancing both indices
-- consumes one byte of each span on every recursive call.
noncomputable def span (read : Nat → Nat) (start : Nat) : Nat → Name
  | 0 => []
  | n+1 => read start :: span read (start+1) n

noncomputable def lessBytes (read : Nat → Nat) (a b : Nat) : Nat → Nat → Bool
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

noncomputable def equalBytes (read : Nat → Nat) (a b : Nat) : Nat → Bool
  | 0 => true
  | n+1 => read a == read b && equalBytes read (a+1) (b+1) n

theorem equal_bytes_eq (read : Nat → Nat) (a b n : Nat) :
    equalBytes read a b n = true ↔ span read a n = span read b n := by
  induction n generalizing a b with
  | zero => simp [equalBytes, span]
  | succ n ih => simp [equalBytes, span, ih]

namespace BoundedOffsets

/- Shift signed word offsets by the word's negative lower bound, so that
   they range from zero to maxIndex. Comparisons and differences agree
   before and after this shift. The source is immutable. Its byte values
   (including EOF) also admit an order-preserving embedding into Nat.

   The scanner normally supplies ordinary half-open spans. Even if an end
   precedes its start, a *normal return* of the two byte comparators still
   agrees with a single total order. For such a span, append a distinguished
   marker and its end after the remaining bytes through maxIndex. The source
   procedure cannot read past maxIndex on a normal path. This completion
   lets us use the ordering theorem without assuming well-formed spans. -/
def key (read : Nat → Nat) (maxIndex a e : Nat) : Name :=
  let cells := fun i => read i + 1
  if a ≤ e then span cells a (e - a)
  else span cells a (maxIndex + 1 - a) ++ [0, e]

private theorem span_length (read : Nat → Nat) (a n : Nat) :
    (span read a n).length = n := by
  induction n generalizing a with
  | zero => rfl
  | succ n ih => simp [span, ih]

private theorem no_marker (read : Nat → Nat) (a n : Nat) :
    0 ∉ span (fun i => read i + 1) a n := by
  induction n generalizing a with
  | zero => simp [span]
  | succ n ih => simp [span, ih]

private theorem key_step {read : Nat → Nat} {a e m : Nat} (hm : a ≤ m) (h : a ≠ e) :
    key read m a e = (read a + 1) :: key read m (a+1) e := by
  by_cases valid : a ≤ e
  · have next : a+1 ≤ e := by omega
    have step : e - a = (e - (a+1)) + 1 := by omega
    simp [key, valid, next, step, span]
  · have next : ¬a+1 ≤ e := by omega
    have step : m+1-a = (m+1-(a+1)) + 1 := by omega
    simp [key, valid, next, step, span]

private theorem empty_key (read : Nat → Nat) (m a : Nat) :
    key read m a a = [] := by simp [key, span]

theorem same_lengths {read : Nat → Nat} {a ae b be m : Nat} (ha : a ≤ m) (hb : b ≤ m)
    (same : key read m a ae = key read m b be) :
    (ae : Int) - a = (be : Int) - b := by
  by_cases va : a ≤ ae <;> by_cases vb : b ≤ be
  · have lengths := congrArg List.length same
    simp [key, va, vb, span_length] at lengths
    omega
  · have mark : 0 ∈ key read m b be := by simp [key, vb]
    rw [← same] at mark
    simp [key, va, no_marker] at mark
  · have mark : 0 ∈ key read m a ae := by simp [key, va]
    rw [same] at mark
    simp [key, vb, no_marker] at mark
  · have lengths := congrArg List.length same
    simp [key, va, vb, span_length] at lengths
    have starts : a = b := by omega
    subst b
    simp [key, va, vb] at same
    omega

def fitsSigned (maxIndex : Nat) (n : Int) : Prop :=
  -((maxIndex / 2 : Nat) : Int) - 1 ≤ n ∧ n ≤ (maxIndex / 2 : Nat)

-- Normal-return equations of c_equal_bytes(a,b,n). A checked addition
-- returning at a successor requires the offset to have been below maxIndex.
inductive EqualReturns (read : Nat → Nat) (maxIndex : Nat) : Nat → Nat → Int → Bool → Prop where
  | empty : EqualReturns read maxIndex a b 0 true
  | mismatch : n ≠ 0 → read a ≠ read b → EqualReturns read maxIndex a b n false
  | next : n ≠ 0 → read a = read b → a < maxIndex → b < maxIndex → fitsSigned maxIndex (n-1) →
      EqualReturns read maxIndex (a+1) (b+1) (n-1) result → EqualReturns read maxIndex a b n result

theorem equal_refines {read : Nat → Nat} {m a b ae be : Nat} {n : Int} {result : Bool}
    (run : EqualReturns read m a b n result) (ha : a ≤ m) (hb : b ≤ m)
    (left : (ae : Int) - a = n) (right : (be : Int) - b = n) :
    result = true ↔ key read m a ae = key read m b be := by
  induction run generalizing ae be with
  | empty =>
    have la : ae = _ := Int.ofNat_inj.mp (Int.sub_eq_zero.mp left)
    have rb : be = _ := Int.ofNat_inj.mp (Int.sub_eq_zero.mp right)
    simp [la, rb, empty_key]
  | mismatch nz diff =>
    rw [key_step ha (by omega), key_step hb (by omega)]
    simp [diff]
  | next nz same ltA ltB _ _ ih =>
    rw [key_step ha (by omega), key_step hb (by omega)]
    simpa [same] using ih (by omega) (by omega) (by omega) (by omega)

theorem equal_symmetric {read : Nat → Nat} {m a b n result}
    (run : EqualReturns read m a b n result) : EqualReturns read m b a n result := by
  induction run with
  | empty => exact .empty
  | mismatch nz ne => exact .mismatch nz (Ne.symm ne)
  | next nz eq a b count _ ih => exact .next nz eq.symm b a count ih

-- Both checked length subtractions precede the optional byte comparison.
-- Reversing a completed call preserves the normal result, including when
-- the byte recursion would not have terminated on some other argument.
inductive NameReturns (read : Nat → Nat) (m : Nat) : Nat → Nat → Nat → Nat → Bool → Prop where
  | different {a ae b be : Nat} : fitsSigned m ((ae : Int) - a) → fitsSigned m ((be : Int) - b) →
      (ae : Int) - a ≠ (be : Int) - b → NameReturns read m a ae b be false
  | compare {a ae b be : Nat} : fitsSigned m n → (ae : Int) - a = n → (be : Int) - b = n →
      EqualReturns read m a b n r → NameReturns read m a ae b be r

theorem name_symmetric {read : Nat → Nat} {m a ae b be r}
    (run : NameReturns read m a ae b be r) : NameReturns read m b be a ae r := by
  cases run with
  | different left right ne => exact .different right left (Ne.symm ne)
  | compare fits left right bytes => exact .compare fits right left (equal_symmetric bytes)

theorem name_refines {read : Nat → Nat} {m a ae b be r} (ha : a ≤ m) (hb : b ≤ m)
    (run : NameReturns read m a ae b be r) : r = true ↔ key read m a ae = key read m b be := by
  cases run with
  | different _ _ ne =>
    simp
    exact fun same => ne (same_lengths ha hb same)
  | compare _ left right bytes => exact equal_refines bytes ha hb left right

inductive LessReturns (read : Nat → Nat) (maxIndex : Nat) : Nat → Nat → Nat → Nat → Bool → Prop where
  | leftEnd : LessReturns read maxIndex ae ae b be (b != be)
  | rightEnd : a ≠ ae → LessReturns read maxIndex a ae be be false
  | compare : a ≠ ae → b ≠ be → read a ≠ read b →
      LessReturns read maxIndex a ae b be (decide (read a < read b))
  | next : a ≠ ae → b ≠ be → read a = read b → a < maxIndex → b < maxIndex →
      LessReturns read maxIndex (a+1) ae (b+1) be result → LessReturns read maxIndex a ae b be result

theorem less_refines {read : Nat → Nat} {m a ae b be : Nat} {result : Bool}
    (run : LessReturns read m a ae b be result) (ha : a ≤ m) (hb : b ≤ m) :
    result = true ↔ key read m a ae < key read m b be := by
  induction run with
  | @leftEnd ae b be =>
    by_cases doneB : b = be
    · simp [doneB, empty_key]
    · rw [empty_key, key_step hb doneB]
      simp [doneB]
  | rightEnd left =>
    rw [key_step ha left, empty_key]
    simp
  | compare left right diff =>
    rw [key_step ha left, key_step hb right]
    simp [List.cons_lt_cons_iff, diff]
  | next left right same ltA ltB _ ih =>
    rw [key_step ha left, key_step hb right]
    simpa [same] using ih (by omega) (by omega)

end BoundedOffsets

-- next_sig returns the first nontrivia token at or after a decoder cursor.
-- lex_at must put its input offset in each token it returns. Under that
-- condition a subsequent lookup at the returned start finds the same token.
structure Token where
  kind : Int
  start : Nat
  stop : Nat
  trivia : Bool
  eof : Bool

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

-- Coordinates use the order-preserving signed-word shift described above.
-- An in-bounds origin cannot collide with the negative miss sentinel.
theorem non_eof_inside {lex : Nat → Option Token} {inside : Nat → Prop}
    (starts : ∀ i t, lex i = some t → t.start = i)
    (outside : ∀ i t, ¬inside i → lex i = some t → t.eof = true)
    {i t} (result : Significant lex i t) (live : t.eof = false) : inside t.start := by
  induction result with
  | here h _ =>
    rw [starts _ _ h]
    apply Classical.byContradiction
    intro miss
    simp [outside _ _ miss h] at live
  | skip _ _ _ ih => exact ih live

variable {D : Type} (name : D → Name) (eligible : D → Bool)

def later (last : Option Name) (current : Name) : Bool :=
  match last with
  | none => true
  | some previous => decide (previous < current)

def keepBetter (old : Option D) (d : D) : Option D :=
  match old with
  | none => some d
  | some b => if name d < name b then some d else old

noncomputable def scan (last : Option Name) : List D → Option D → Option D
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
inductive Returned (initialName : D → Bool) (ds : List D) : Option Name → List D → Prop where
  | stop : scan name eligible last ds none = none → Returned initialName ds last []
  | visit : scan name eligible last ds none = some d →
      Returned initialName ds (if initialName d then none else some (name d)) tail →
      Returned initialName ds last (d :: tail)

theorem every_eligible_visited {ds trace : List D} {last : Option Name}
    {initialName : D → Bool}
    (unique : ∀ a ∈ ds, ∀ b ∈ ds, eligible a → eligible b → name a = name b → a = b)
    (returned : Returned name eligible initialName ds last trace) :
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
    · exact List.mem_cons_of_mem _ (ih q hq he (by cases initialName d <;> simp [later, hlt]))
    · have equal : name d = name q := Std.le_antisymm hle hlt
      have same := unique d horigin.1 q hq horigin.2.1 he equal
      subst q
      exact List.mem_cons_self

-- c_validate_decls calls c_reserved_decl on the head, then uses c_find on
-- the remainder. Structs and enums use the same namespace in that lookup.
variable (group : D → Nat)

noncomputable def findDuplicate (d : D) : List D → Option D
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
theorem validator_coverage {ds reserved visits : List D} {target : Nat} {initialName : D → Bool}
    (decls : Reserved name group ds reserved)
    (validated : Returned name (fun d => group d == target) initialName ds none visits) :
    ∀ d ∈ ds, group d = target → d ∈ reserved ∧ d ∈ visits := by
  intro d hd kind
  have unique := unique_names name group decls
  have visited := every_eligible_visited name (fun x => group x == target)
    (fun a ha b hb ea eb => unique a ha b hb ((beq_iff_eq.mp ea).trans (beq_iff_eq.mp eb).symm))
    validated d hd (by simp [kind]) rfl
  exact ⟨reservation_trace name group decls ▸ hd, visited⟩

-- c_find and c_next_decl store signed offsets, while findDuplicate and
-- scan return whole declarations. A successful reservation pass defines
-- the list by reading at zero, then at each predecessor's end, until EOF.
-- Deterministic reads force every completed rescan to see the same suffix.
inductive Decoded (read : Int → Option (Option D)) (stop : D → Int) : Int → List D → Prop where
  | eof : read i = some none → Decoded read stop i []
  | next : read i = some (some d) → Decoded read stop (stop d) ds → Decoded read stop i (d :: ds)

theorem decoded_unique {read : Int → Option (Option D)} {stop : D → Int} {i ds}
    (first : Decoded read stop i ds) {again} (second : Decoded read stop i again) : ds = again := by
  induction first generalizing again with
  | eof eof =>
    cases second with
    | eof => rfl
    | next hit _ => simp_all
  | next hit _ ih =>
    cases second with
    | eof eof => simp_all
    | next another tail =>
      have same := Option.some.inj (Option.some.inj (hit.symm.trans another))
      cases same
      simp [ih tail]

def saved (start : D → Int) : Option D → Int
  | none => -1
  | some d => start d

noncomputable def lookupOffset (start : D → Int) (q : D) : List D → Int
  | [] => -1
  | d :: ds =>
    if group d = group q ∧ name d = name q then start d else lookupOffset start q ds

theorem lookup_offset {start : D → Int} (q : D) (ds : List D) :
    lookupOffset name group start q ds = saved start (findDuplicate name group q ds) := by
  induction ds with
  | nil => rfl
  | cons d ds ih =>
    simp only [lookupOffset, findDuplicate]
    by_cases same : group q = group d ∧ name q = name d
    · simp [same, saved]
    · have reverse : ¬(group d = group q ∧ name d = name q) := fun h => same ⟨h.1.symm, h.2.symm⟩
      simp [same, reverse, ih]

theorem lookup_miss {start : D → Int} (q : D) (ds : List D)
    (nonnegative : ∀ d ∈ ds, 0 ≤ start d) :
    lookupOffset name group start q ds < 0 ↔ findDuplicate name group q ds = none := by
  induction ds with
  | nil => simp [lookupOffset, findDuplicate]
  | cons d ds ih =>
    have dLive := nonnegative d List.mem_cons_self
    have tail := ih (fun x h => nonnegative x (List.mem_cons_of_mem _ h))
    by_cases same : group q = group d ∧ name q = name d
    · have reverse := And.intro same.1.symm same.2.symm
      simp only [lookupOffset, findDuplicate, ite_eq_left same, ite_eq_left reverse]
      simp [Int.not_lt.mpr dLive]
    · have reverse : ¬(group d = group q ∧ name d = name q) := fun h => same ⟨h.1.symm, h.2.symm⟩
      simp [lookupOffset, findDuplicate, same, reverse, tail]

noncomputable def selectOffset (start : D → Int) (decode : Int → D) (last : Option Name) :
    List D → Int → Int
  | [], best => best
  | d :: ds, best =>
    let better := best < 0 ∨ name d < name (decode best)
    let take := eligible d && later last (name d) && decide better
    selectOffset start decode last ds (if take then start d else best)

theorem selected_offset (start : D → Int) (decode : Int → D) (last : Option Name)
    (ds : List D) (initial : Option D)
    (source : ∀ d ∈ ds, 0 ≤ start d ∧ decode (start d) = d)
    (carried : ∀ d ∈ initial, 0 ≤ start d ∧ decode (start d) = d) :
    selectOffset name eligible start decode last ds (saved start initial) =
      saved start (scan name eligible last ds initial) := by
  induction ds generalizing initial with
  | nil => rfl
  | cons d ds ih =>
    have current := source d List.mem_cons_self
    have tail := fun x hx => source x (List.mem_cons_of_mem _ hx)
    have replace : ∀ x ∈ some d, 0 ≤ start x ∧ decode (start x) = x := by simpa using current
    simp only [selectOffset, scan]
    by_cases qualifies : eligible d && later last (name d)
    · cases initial with
      | none => simpa [qualifies, saved, keepBetter] using ih (some d) tail replace
      | some b =>
        have prev : 0 ≤ start b ∧ decode (start b) = b := by simpa using carried
        have live : ¬ start b < 0 := Int.not_lt.mpr prev.1
        by_cases better : name d < name b
        · simpa [qualifies, saved, keepBetter, live, prev.2, better] using ih (some d) tail replace
        · simpa [qualifies, saved, keepBetter, live, prev.2, better] using ih (some b) tail carried
    · simpa [qualifies] using ih initial tail carried

-- Normal execution rules for the typed IR. The head reservation/visit is
-- recorded only after that invocation returns; an error cannot construct a
-- recursive trace. The next declaration keeps its signed offset until the
-- visitor has checked the negative sentinel and decoded the saved offset.
inductive LookupRun (compared : D → D → Bool → Prop) (start : D → Int) (q : D) :
    List D → Int → Prop where
  | eof : LookupRun compared start q [] (-1)
  | skip : group d ≠ group q → LookupRun compared start q ds o → LookupRun compared start q (d :: ds) o
  | hit : group d = group q → compared d q true → LookupRun compared start q (d :: ds) (start d)
  | miss : group d = group q → compared d q false → LookupRun compared start q ds o →
      LookupRun compared start q (d :: ds) o

theorem lookup_returns {compared : D → D → Bool → Prop} {q ds o} {start : D → Int}
    (agrees : ∀ x y r, compared x y r → (r = true ↔ name x = name y))
    (run : LookupRun group compared start q ds o) : lookupOffset name group start q ds = o := by
  induction run with
  | eof => rfl
  | skip diff _ ih => simp [lookupOffset, diff, ih]
  | hit same test => simp [lookupOffset, same, (agrees _ _ _ test).mp rfl]
  | miss same test _ ih =>
    have diff : name _ ≠ name _ := fun eq => Bool.noConfusion ((agrees _ _ _ test).mpr eq)
    simp [lookupOffset, same, diff, ih]

theorem missed_comparisons {compared : D → D → Bool → Prop} {q ds o} {start : D → Int}
    (run : LookupRun group compared start q ds o) (miss : o < 0) (live : ∀ d ∈ ds, 0 ≤ start d) :
    ∀ x ∈ ds, group x = group q → compared x q false := by
  induction run with
  | eof => simp
  | hit _ _ => have h := live _ List.mem_cons_self; omega
  | skip different _ ih =>
    intro x hx same
    rcases List.mem_cons.mp hx with rfl | tail
    · exact False.elim (different same)
    · exact ih miss (fun y h => live y (List.mem_cons_of_mem _ h)) x tail same
  | miss _ test _ ih =>
    intro x hx same
    rcases List.mem_cons.mp hx with rfl | tail
    · exact test
    · exact ih miss (fun y h => live y (List.mem_cons_of_mem _ h)) x tail same

inductive ReservationRun (compared : D → D → Bool → Prop) (start : D → Int) : List D → List D → Prop where
  | eof : ReservationRun compared start [] []
  | visit : LookupRun group compared start d ds o → o < 0 → ReservationRun compared start ds rest →
      ReservationRun compared start (d :: ds) (d :: rest)

theorem reservation_refines {start : D → Int} {ds trace} {compared : D → D → Bool → Prop}
    (agrees : ∀ x y r, compared x y r → (r = true ↔ name x = name y))
    (run : ReservationRun group compared start ds trace) (live : ∀ d ∈ ds, 0 ≤ start d) :
    Reserved name group ds trace := by
  induction run with
  | eof => exact .eof
  | visit lookup miss _ ih =>
    have tail := fun d hd => live d (List.mem_cons_of_mem _ hd)
    rw [← lookup_returns name group agrees lookup] at miss
    exact .visit ((lookup_miss name group _ _ tail).mp miss) (ih tail)

theorem reservation_compared {start : D → Int} {ds trace} {compared : D → D → Bool → Prop}
    (flip : ∀ x y, compared x y false → compared y x false)
    (run : ReservationRun group compared start ds trace) (live : ∀ d ∈ ds, 0 ≤ start d) :
    ∀ x ∈ ds, ∀ y ∈ ds, start x ≠ start y → group x = group y → compared x y false := by
  induction run with
  | eof => simp
  | visit lookup miss _ ih =>
    intro x hx y hy apart same
    have tail := fun d hd => live d (List.mem_cons_of_mem _ hd)
    have comparisons := missed_comparisons group lookup miss tail
    rcases List.mem_cons.mp hx with rfl | tx <;> rcases List.mem_cons.mp hy with rfl | ty
    · exact False.elim (apart rfl)
    · exact flip _ _ (comparisons _ ty same.symm)
    · exact comparisons _ tx same
    · exact ih tail x tx y ty apart same

inductive VisitorRun (start : D → Int) (decode : Int → D) (initial : D → Bool) (ds : List D) :
    Option Name → List D → Prop where
  | stop : selectOffset name eligible start decode last ds (-1) < 0 →
      VisitorRun start decode initial ds last []
  | visit : selectOffset name eligible start decode last ds (-1) = o → 0 ≤ o →
      VisitorRun start decode initial ds (if initial (decode o) then none else some (name (decode o))) rest →
      VisitorRun start decode initial ds last (decode o :: rest)

theorem visitor_refines {start : D → Int} {decode : Int → D} {initial : D → Bool} {ds last trace}
    (run : VisitorRun name eligible start decode initial ds last trace)
    (source : ∀ d ∈ ds, 0 ≤ start d ∧ decode (start d) = d) :
    Returned name eligible initial ds last trace := by
  have selected := fun previous => selected_offset name eligible start decode previous ds none source (by simp)
  have inSource := fun previous d success =>
    (scan_origin name eligible previous ds none d success).resolve_left (by simp)
  induction run with
  | @stop previous miss =>
    apply Returned.stop
    rw [show (-1 : Int) = saved start none from rfl, selected] at miss
    cases h : scan name eligible previous ds none with
    | none => rfl
    | some d =>
      have live := (source d (inSource previous d h).1).1
      simp [h, saved, Int.not_lt.mpr live] at miss
  | @visit previous o rest offset live _ ih =>
    rw [show (-1 : Int) = saved start none from rfl, selected] at offset
    cases h : scan name eligible previous ds none with
    | none => simp [h, saved] at offset; omega
    | some d =>
      have canonical := (source d (inSource previous d h).1).2
      simp [h, saved] at offset
      subst o
      rw [canonical] at ih ⊢
      exact .visit h ih

inductive DeclKind where
  | function | structureDecl | enumeration
  deriving DecidableEq

private def namespaceId : DeclKind → Nat
  | .function => 0
  | .structureDecl | .enumeration => 1

-- Invocation arguments correspond to validation() in the tag's validator_steps.rs.
-- Field and variant events retain the declaration and the result of the
-- actual c_next(d.body) observation; only the field validator takes true.
inductive Validation (D : Type) where
  | reserved (d : D) | function (d : D)
  | fields (offset : Int) (requireNames : Bool) (d : D)
  | variants (offset : Int) (d : D)

private def adtEvent (kind : D → DeclKind) (afterBody : D → Int) (d : D) : Validation D :=
  if kind d = .structureDecl then .fields (afterBody d) true d else .variants (afterBody d) d

theorem checked_declarations (kind : D → DeclKind) (afterBody start : D → Int)
    {ds seen r a f : List D} {initialName : D → Bool}
    {decode : Int → D} {read : Int → Option (Option D)} {stop : D → Int}
    {compared : D → D → Bool → Prop}
    (source : Decoded read stop 0 ds) (observed : Decoded read stop 0 seen)
    (canonical : ∀ d ∈ ds, 0 ≤ start d ∧ decode (start d) = d)
    (agrees : ∀ x y r, compared x y r → (r = true ↔ name x = name y))
    (symmetric : ∀ x y, compared x y false → compared y x false)
    (reservation : ReservationRun (fun d => namespaceId (kind d)) compared start ds r)
    (adtRun : VisitorRun name (fun d => namespaceId (kind d) == 1) start decode initialName ds none a)
    (fnRun : VisitorRun name (fun d => namespaceId (kind d) == 0) start decode initialName ds none f) :
    let events := r.map Validation.reserved ++ a.map (adtEvent kind afterBody) ++ f.map Validation.function
    (∀ d ∈ seen, .reserved d ∈ events ∧
      (kind d = .function → .function d ∈ events) ∧
      (kind d = .structureDecl → .fields (afterBody d) true d ∈ events) ∧
      (kind d = .enumeration → .variants (afterBody d) d ∈ events)) ∧
    (∀ x ∈ seen, ∀ y ∈ seen, start x ≠ start y →
      (kind x = kind y ∨ (kind x ≠ .function ∧ kind y ≠ .function)) → compared x y false) := by
  dsimp only
  cases decoded_unique source observed
  have live := fun d hd => (canonical d hd).1
  have reserved := reservation_refines name _ agrees reservation live
  have adts := visitor_refines name _ adtRun canonical
  have functions := visitor_refines name _ fnRun canonical
  constructor
  · intro d hd
    have hr : d ∈ r := reservation_trace name _ reserved ▸ hd
    have ha := validator_coverage name _ reserved adts d hd
    have hf := validator_coverage name _ reserved functions d hd
    refine ⟨by simp [hr], ?_, ?_, ?_⟩
    · intro k
      have mem := (hf (by simp [k, namespaceId])).2
      simp [mem]
    · intro k
      have mem := (ha (by simp [k, namespaceId])).2
      have event := List.mem_map_of_mem (f := adtEvent kind afterBody) mem
      simpa [adtEvent, k] using event
    · intro k
      have mem := (ha (by simp [k, namespaceId])).2
      have event := List.mem_map_of_mem (f := adtEvent kind afterBody) mem
      simpa [adtEvent, k] using event
  · intro x hx y hy different shared
    have groupEq : namespaceId (kind x) = namespaceId (kind y) := by
      rcases shared with e | ⟨a, b⟩
      · rw [e]
      · cases kx : kind x <;> cases ky : kind y <;> simp_all [namespaceId]
    exact reservation_compared _ symmetric reservation live x hx y hy different groupEq

/- These judgments take an input cursor, as the package does. In particular
   a visitor has no declaration list and each of its c_next_decl calls starts
   a fresh scan at zero. read is the partial result of inspecting the first
   significant token and, unless it is EOF, decoding that declaration. -/
structure CheckerInput (D : Type) where
  read : Int → Option (Option D)
  start : D → Int
  stop : D → Int
  decode : Int → D
  kind : D → DeclKind
  afterBody : D → Int
  initial : D → Bool
  bytes : Nat → Nat
  maxIndex : Nat
  nameStart : D → Fin (maxIndex + 1)
  nameEnd : D → Fin (maxIndex + 1)

namespace CheckerInput

variable (s : CheckerInput D)

private def key (d : D) := BoundedOffsets.key s.bytes s.maxIndex (s.nameStart d) (s.nameEnd d)
private def same (x y : D) := BoundedOffsets.NameReturns s.bytes s.maxIndex
  (s.nameStart x) (s.nameEnd x) (s.nameStart y) (s.nameEnd y)
private def ltRun (x y : D) := BoundedOffsets.LessReturns s.bytes s.maxIndex
  (s.nameStart x) (s.nameEnd x) (s.nameStart y) (s.nameEnd y)
private def ns (d : D) := namespaceId (s.kind d)

inductive Find (q : D) : Int → Int → Prop where
  | eof : s.read i = some none → Find q i (-1)
  | skip : s.read i = some (some d) → s.ns d ≠ s.ns q → Find q (s.stop d) o → Find q i o
  | hit : s.read i = some (some d) → s.ns d = s.ns q → s.same d q true → Find q i (s.start d)
  | miss : s.read i = some (some d) → s.ns d = s.ns q → s.same d q false →
      Find q (s.stop d) o → Find q i o

private theorem find_on {q i o ds} (f : s.Find q i o) (src : Decoded s.read s.stop i ds) :
    LookupRun s.ns s.same s.start q ds o := by
  induction f generalizing ds with
  | eof h => cases src <;> first | exact .eof | simp_all
  | skip h g _ ih =>
    cases src with
    | eof => simp_all
    | next h' tail => cases Option.some.inj (Option.some.inj (h'.symm.trans h)); exact .skip g (ih tail)
  | hit h g c =>
    cases src with
    | eof => simp_all
    | next h' _ => cases Option.some.inj (Option.some.inj (h'.symm.trans h)); exact .hit g c
  | miss h g c _ ih =>
    cases src with
    | eof => simp_all
    | next h' tail => cases Option.some.inj (Option.some.inj (h'.symm.trans h)); exact .miss g c (ih tail)

inductive Reserve : Int → List D → Prop where
  | eof : s.read i = some none → Reserve i []
  | next : s.read i = some (some d) → s.Find d (s.stop d) o → o < 0 →
      Reserve (s.stop d) rest → Reserve i (d :: rest)

private theorem reservation_on {i events} (run : s.Reserve i events) :
    Decoded s.read s.stop i events ∧ ReservationRun s.ns s.same s.start events events := by
  induction run with
  | eof h => exact ⟨.eof h, .eof⟩
  | next h lookup miss _ ih => exact ⟨.next h ih.1, .visit (s.find_on lookup ih.1) miss ih.2⟩

-- Comparisons return booleans independently of the mathematical key order.
-- The two short-circuit cases have no completed comparator call.
inductive Later : Option D → D → Bool → Prop where
  | initial : Later none d true
  | compare : s.ltRun prev d b → Later (some prev) d b

inductive Better : Int → D → Bool → Prop where
  | empty : best < 0 → Better best d true
  | compare : 0 ≤ best → s.ltRun d (s.decode best) b → Better best d b

private theorem lt_result {a b r} (h : s.ltRun a b r) : r = decide (s.key a < s.key b) := by
  have eq := BoundedOffsets.less_refines h (Nat.le_of_lt_succ (s.nameStart a).isLt)
    (Nat.le_of_lt_succ (s.nameStart b).isLt)
  change r = decide (_ < _)
  cases r
  · exact (decide_eq_false (fun h => Bool.noConfusion (eq.mpr h))).symm
  · exact (decide_eq_true (eq.mp rfl)).symm

private theorem later_result {prev d b} (h : s.Later prev d b) :
    b = later (prev.map s.key) (s.key d) := by
  cases h with
  | initial => rfl
  | compare cmp => exact s.lt_result cmp

private theorem better_result {best d b} (h : s.Better best d b) :
    b = decide (best < 0 ∨ s.key d < s.key (s.decode best)) := by
  cases h with
  | empty neg => simp [neg]
  | compare live cmp => simpa [Int.not_lt.mpr live] using s.lt_result cmp

inductive Select (eligible : D → Bool) (last : Option D) : Int → Int → Int → Prop where
  | eof : s.read i = some none → Select eligible last i best best
  | next : s.read i = some (some d) → s.Later last d isLater → s.Better best d better →
      Select eligible last (s.stop d) (if eligible d && isLater && better then s.start d else best) o →
      Select eligible last i best o

private theorem select_on {eligible last i best o ds} (run : s.Select eligible last i best o)
    (src : Decoded s.read s.stop i ds) :
    selectOffset s.key eligible s.start s.decode (last.map s.key) ds best = o := by
  induction run generalizing ds with
  | eof h => cases src <;> first | rfl | simp_all
  | next h laterRun betterRun _ ih =>
    cases src with
    | eof => simp_all
    | next h' tail =>
      cases Option.some.inj (Option.some.inj (h'.symm.trans h))
      simpa only [selectOffset, s.later_result laterRun, s.better_result betterRun] using ih tail

inductive Visit (eligible : D → Bool) : Option D → List D → Prop where
  | stop : s.Select eligible last 0 (-1) o → o < 0 → Visit eligible last []
  | next : s.Select eligible last 0 (-1) o → 0 ≤ o →
      Visit eligible (if s.initial (s.decode o) then none else some (s.decode o)) rest →
      Visit eligible last (s.decode o :: rest)

private theorem visit_on {eligible last trace ds} (run : s.Visit eligible last trace)
    (src : Decoded s.read s.stop 0 ds) :
    VisitorRun s.key eligible s.start s.decode s.initial ds (last.map s.key) trace := by
  induction run with
  | stop scan neg => exact .stop (s.select_on scan src ▸ neg)
  | next scan live _ ih =>
    apply VisitorRun.visit (s.select_on scan src) live
    split at ih <;> simp_all

-- The caller's ordered completions come from its normal-path IR check.
-- Root events are appended *after* their nested validators return.
inductive Completion (D : Type) where
  | call (v : Validation D)
  | declPass | adtPass | fnPass

inductive Check : Int → List (Completion D) → Prop where
  | normal : s.Reserve 0 r → s.Visit (fun d => s.ns d == 1) none a →
      s.Visit (fun d => s.ns d == 0) none f →
      Check 0 ((r.map (fun d => .call (.reserved d))) ++ [.declPass] ++
        (a.map (fun d => .call (adtEvent s.kind s.afterBody d))) ++ [.adtPass] ++
        (f.map (fun d => .call (.function d))) ++ [.fnPass])

-- Reading a declaration at its significant token's start preserves its
-- fields. This local decoder property covers arbitrary input cursors, and
-- does not assume that the validator ever selected or visited a declaration.
def Contract (result : Int) (trace : List (Completion D)) : Prop :=
    result = 0 ∧ trace.filterMap (fun e => match e with
      | .call _ => none | e => some e) = [.declPass, .adtPass, .fnPass] ∧
    ∀ seen, Decoded s.read s.stop 0 seen →
      (∀ d ∈ seen, .call (.reserved d) ∈ trace ∧
        (s.kind d = .function → .call (.function d) ∈ trace) ∧
        (s.kind d = .structureDecl → .call (.fields (s.afterBody d) true d) ∈ trace) ∧
        (s.kind d = .enumeration → .call (.variants (s.afterBody d) d) ∈ trace)) ∧
      (∀ x ∈ seen, ∀ y ∈ seen, s.start x ≠ s.start y →
        (s.kind x = s.kind y ∨ (s.kind x ≠ .function ∧ s.kind y ≠ .function)) → s.same x y false)

private theorem check_with_origins {result trace} (run : s.Check result trace)
    (origin : ∀ i d, s.read i = some (some d) → 0 ≤ s.start d ∧ s.decode (s.start d) = d) :
    s.Contract result trace := by
  cases run with
  | normal reserve adts fns =>
    have dropCalls (ds : List D) : ds.filterMap (fun _ => (none : Option (Completion D))) = [] := by
      induction ds <;> simp_all
    refine ⟨rfl, by simp [List.filterMap_map, Function.comp_def, dropCalls], ?_⟩
    intro seen source
    obtain ⟨decoded, reservations⟩ := s.reservation_on reserve
    have allOrigins {i ds} (h : Decoded s.read s.stop i ds) :
        ∀ d ∈ ds, 0 ≤ s.start d ∧ s.decode (s.start d) = d := by
      induction h with
      | eof => simp
      | next read _ ih =>
        intro d hd
        rcases List.mem_cons.mp hd with rfl | tail
        · exact origin _ _ read
        · exact ih d tail
    have coverage := checked_declarations s.key s.kind s.afterBody s.start decoded source
      (allOrigins decoded) (fun x y _ h => BoundedOffsets.name_refines
        (Nat.le_of_lt_succ (s.nameStart x).isLt) (Nat.le_of_lt_succ (s.nameStart y).isLt) h)
      (fun _ _ h => BoundedOffsets.name_symmetric h) reservations
      (s.visit_on adts decoded) (s.visit_on fns decoded)
    refine ⟨?_, coverage.2⟩
    intro d hd
    have lift {v : Validation D} {vs : List (Validation D)} (hv : v ∈ vs) :=
      List.mem_map_of_mem (f := Completion.call) hv
    obtain ⟨hr, hf, hs, he⟩ := coverage.1 d hd
    constructor
    · simpa [List.map_append, List.map_map, Function.comp_def] using lift hr
    · refine ⟨fun k => ?_, fun k => ?_, fun k => ?_⟩
      · simpa [List.map_append, List.map_map, Function.comp_def] using lift (hf k)
      · simpa [List.map_append, List.map_map, Function.comp_def] using lift (hs k)
      · simpa [List.map_append, List.map_map, Function.comp_def] using lift (he k)

-- The source adapter exposes immutable bytes. The signed-word shift embeds
-- token coordinates in Nat and its inverse recovers the original offsets.
-- first/head is next_sig; the normal c_decl IR factors through its returned
-- token. Its partial builder retains all token fields, including kind.
structure Decoder (D : Type) where
  lex : Nat → Option Token
  head : Nat → Option Token
  build : Token → Option D
  bias : Nat
  fallback : D
  lexStart : ∀ i t, lex i = some t → t.start = i
  outside : ∀ i t, i < bias → lex i = some t → t.eof = true
  significant : ∀ i t, head i = some t ↔ Significant lex i t

private theorem significant_unique {lex : Nat → Option Token}
    (a : Significant lex i t) (b : Significant lex i u) : t = u := by
  induction a with
  | here one ordinary =>
    cases b with
    | here other _ => exact Option.some.inj (one.symm.trans other)
    | skip other trivia _ => cases Option.some.inj (one.symm.trans other); simp_all
  | skip one trivia _ ih =>
    cases b with
    | here other ordinary => cases Option.some.inj (one.symm.trans other); simp_all
    | skip other _ rest => cases Option.some.inj (one.symm.trans other); exact ih rest

-- The graph of next_sig is functional even if scanning can fail or loop.
-- Only a finite chain of trivia ending in a significant token returns.
private noncomputable def firstSignificant (lex : Nat → Option Token) (i : Nat) : Option Token := by
  classical
  exact if h : ∃ t, Significant lex i t then some h.choose else none

private theorem first_significant_iff (lex : Nat → Option Token) (i : Nat) (t : Token) :
    firstSignificant lex i = some t ↔ Significant lex i t := by
  classical
  unfold firstSignificant
  split
  next h =>
    constructor
    · intro same
      exact Option.some.inj same ▸ h.choose_spec
    · intro run
      exact congrArg some (significant_unique h.choose_spec run)
  next h =>
    constructor
    · intro bad; cases bad
    · intro run; exact False.elim (h ⟨t, run⟩)

-- lex_at builds every normal token with the current cursor as its start;
-- an out-of-bounds byte (-1) produces EOF at that cursor. The package IR
-- checks these two return shapes. Scanning and c_decl then need only the
-- possibly-failing token payload and declaration builder supplied here.
structure TokenPayload where
  kind : Int
  stop : Nat
  trivia : Bool
  eof : Bool

structure SourceScanner (D : Type) where
  bias : Nat
  eofKind : Int
  scan : Nat → Option TokenPayload
  build : Token → Option D
  fallback : D

private def SourceScanner.token (s : SourceScanner D) (i : Nat) : Option Token :=
  if i < s.bias then some ⟨s.eofKind, i, i, false, true⟩
  else (s.scan i).map (fun t => ⟨t.kind, i, t.stop, t.trivia, t.eof⟩)

noncomputable def SourceScanner.decoder (s : SourceScanner D) : Decoder D where
  lex := s.token
  head := firstSignificant s.token
  build := s.build
  bias := s.bias
  fallback := s.fallback
  lexStart := by
    intro i t h
    unfold token at h
    split at h
    · cases Option.some.inj h; rfl
    · cases hs : s.scan i with
      | none => simp [hs] at h
      | some payload => simp [hs] at h; cases h; rfl
  outside := by
    intro i t neg hit
    simp [token, neg] at hit
    cases hit
    rfl
  significant := first_significant_iff s.token

private def Decoder.inspect (p : Decoder D) (i : Int) : Option (Option D) := do
  let t ← p.head (i + p.bias).toNat
  if t.eof then return none else return some (← p.build t)

private def Decoder.declaration (p : Decoder D) (i : Int) : D :=
  ((p.inspect i).join).getD p.fallback

theorem check_normal_return (p : Decoder D) {result trace} (run : s.Check result trace)
    (readIR : s.read = p.inspect) (decodeIR : s.decode = p.declaration)
    (startIR : ∀ t d, p.build t = some d → s.start d = (t.start : Int) - p.bias) :
    s.Contract result trace := by
  apply s.check_with_origins run
  intro i d hit
  rw [readIR] at hit
  unfold Decoder.inspect at hit
  cases hh : p.head (i + p.bias).toNat with
  | none => simp [hh] at hit
  | some t =>
    cases live : t.eof with
    | true => simp [hh, live] at hit
    | false =>
      cases hb : p.build t with
      | none => simp [hh, live, hb] at hit
      | some actual =>
        simp [hh, live, hb] at hit
        subst actual
        have sig := (p.significant _ _).mp hh
        have again := (p.significant _ _).mpr (same_significant_at_start p.lexStart sig)
        have positive := non_eof_inside (inside := fun j => p.bias ≤ j) p.lexStart
          (fun j tok neg h => p.outside j tok (Nat.lt_of_not_ge neg) h) sig live
        have offset := startIR _ _ hb
        constructor
        · omega
        · simp [decodeIR, Decoder.declaration, Decoder.inspect, offset, again, hb, live]

-- Instructions for the two arms of c_check. Each step records only completed
-- validation calls. Unobserved calls may fail, in which case the sequence
-- has no normal return. The over-budget c_limit raises Fail with result Never.
inductive DriverCall where
  | budget | declarations | adts | functions | digest | limit
  deriving DecidableEq

inductive CallReturns : DriverCall → List (Completion D) → Prop where
  | budget : CallReturns .budget []
  | declarations : s.Reserve 0 ds → CallReturns .declarations
      (ds.map (fun d => .call (.reserved d)) ++ [.declPass])
  | adts : s.Visit (fun d => s.ns d == 1) none ds → CallReturns .adts
      (ds.map (fun d => .call (adtEvent s.kind s.afterBody d)) ++ [.adtPass])
  | functions : s.Visit (fun d => s.ns d == 0) none ds → CallReturns .functions
      (ds.map (fun d => .call (.function d)) ++ [.fnPass])
  | digest : CallReturns .digest []

inductive SequenceReturns : List DriverCall → List (Completion D) → Prop where
  | done : SequenceReturns [] []
  | step : s.CallReturns op h → SequenceReturns ops t → SequenceReturns (op :: ops) (h ++ t)

structure Driver where
  oversized : List DriverCall
  ordinary : List DriverCall
  result : Int
  deriving DecidableEq

def Driver.Returns (body : Driver) (overBudget : Bool) (result : Int) (trace : List (Completion D)) :=
  s.SequenceReturns (if overBudget then body.oversized else body.ordinary) trace ∧ result = body.result

def checkedDriver : Driver := ⟨[.limit], [.budget, .declarations, .adts, .functions, .digest], 0⟩

theorem driver_normal_return (p : Decoder D) {body over result trace}
    (lowered : body = checkedDriver) (run : Driver.Returns s body over result trace)
    (readIR : s.read = p.inspect) (decodeIR : s.decode = p.declaration)
    (startIR : ∀ t d, p.build t = some d → s.start d = (t.start : Int) - p.bias) :
    s.Contract result trace := by
  subst body
  obtain ⟨steps, rfl⟩ := run
  apply s.check_normal_return p _ readIR decodeIR startIR
  cases over
  · cases steps with | step budgetRun rest =>
    cases budgetRun
    cases rest with | step declarations rest =>
    cases declarations with | declarations reserve =>
    cases rest with | step adts rest =>
    cases adts with | adts visitAdts =>
    cases rest with | step functions rest =>
    cases functions with | functions visitFns =>
    cases rest with | step digestRun rest =>
    cases digestRun
    cases rest
    simpa only [checkedDriver, List.nil_append, List.append_nil, List.append_assoc] using
      (Check.normal reserve visitAdts visitFns)
  · cases steps with | step limit _ => cases limit

-- c_decl takes the declaration start from head.start before decoding the
-- remaining fields. Keep that coordinate even when replay starts in leading
-- trivia. The input's read and decode operations use this same decoder.
def Decoder.withStart (p : Decoder D) : Decoder (Int × D) where
  lex := p.lex
  head := p.head
  build t := (p.build t).map (fun d => ((t.start : Int) - p.bias, d))
  bias := p.bias
  fallback := (0, p.fallback)
  lexStart := p.lexStart
  outside := p.outside
  significant := p.significant

def sourceInput (fields : CheckerInput (Int × D)) (p : Decoder D) : CheckerInput (Int × D) :=
  {fields with read := p.withStart.inspect, start := Prod.fst, decode := p.withStart.declaration}

theorem source_driver_contract (fields : CheckerInput (Int × D)) (p : Decoder D)
    {body over result trace} (lowered : body = checkedDriver)
    (run : Driver.Returns (sourceInput fields p) body over result trace) :
    (sourceInput fields p).Contract result trace := by
  apply (sourceInput fields p).driver_normal_return p.withStart lowered run rfl rfl
  intro t d h
  cases hb : p.build t with
  | none => simp [Decoder.withStart, hb] at h
  | some a =>
    simp [Decoder.withStart, hb] at h
    cases h
    rfl

-- The native structural rule parses three calls at the initial cursors and a
-- literal result. Its first two obligations compare the literal and the three
-- completion identities. A wrong order has a witness even if a pass happens
-- to visit no declarations.
inductive ValidationPass where
  | declarations | adts | functions
  deriving DecidableEq

namespace ValidationPass

def op : ValidationPass → DriverCall
  | .declarations => .declarations
  | .adts => .adts
  | .functions => .functions

def event : ValidationPass → Completion D
  | .declarations => .declPass
  | .adts => .adtPass
  | .functions => .fnPass

def plan (a b c : ValidationPass) (value : Int) : Driver :=
  ⟨[.limit], [.budget, a.op, b.op, c.op, .digest], value⟩

def accepts (a b c : ValidationPass) (value : Int) : Bool :=
  decide (value = 0 ∧ a = .declarations ∧ b = .adts ∧ c = .functions)

theorem accepted_contract (fields : CheckerInput (Int × D)) (p : Decoder D)
    {a b c value over result trace}
    (ok : accepts a b c value = true)
    (run : Driver.Returns (sourceInput fields p) (plan a b c value) over result trace) :
    (sourceInput fields p).Contract result trace := by
  obtain ⟨rfl, rfl, rfl, rfl⟩ := of_decide_eq_true ok
  exact source_driver_contract fields p rfl run

private theorem empty_call (empty : s.read 0 = some none) (a : ValidationPass) :
    s.CallReturns a.op [a.event] := by
  cases a with
  | declarations => exact .declarations (.eof empty)
  | adts => exact .adts (.stop (.eof empty) (by decide))
  | functions => exact .functions (.stop (.eof empty) (by decide))

theorem rejected_counterexample (empty : s.read 0 = some none) {a b c value}
    (bad : accepts a b c value = false) :
    ∃ trace, Driver.Returns s (plan a b c value) false value trace ∧ ¬ s.Contract value trace := by
  refine ⟨[a.event, b.event, c.event], ⟨?_, rfl⟩, ?_⟩
  · exact .step .budget (.step (empty_call s empty a) (.step (empty_call s empty b)
      (.step (empty_call s empty c) (.step .digest .done))))
  · intro h
    obtain ⟨rfl, order, _⟩ := h
    cases a <;> cases b <;> cases c <;> simp [event, accepts] at order bad

end ValidationPass

-- Empty input still completes every top-level pass. A driver that repeats
-- ADT validation and skips function validation returns normally on it, but
-- its trace violates the public ordering clause.
theorem skipped_function_counterexample (empty : s.read 0 = some none)
    {body : Driver}
    (lowered : body = ⟨[.limit], [.budget, .declarations, .adts, .adts, .digest], 0⟩) :
    ∃ result trace, Driver.Returns s body false result trace ∧ ¬ s.Contract result trace := by
  subst body
  exact ⟨0, ValidationPass.rejected_counterexample s empty (a := .declarations)
    (b := .adts) (c := .adts) (value := 0) (by decide)⟩

end CheckerInput
end
end Vesper.CompilerDeclarationTraversal
