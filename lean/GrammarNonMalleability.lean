-- Vesper Grammar (§30.4 and §2.2). Canonical encodings and prediction
-- uniqueness for context-free grammar alternatives.
--
-- What is proved, and about which model:
-- * `canonical_roundtrip_implies_non_malleable`: generic proof over `ByteArray`
--   that whenever `serialize (parse b) = b` for all accepted encodings, two
--   distinct byte encodings cannot parse to the same message.
-- * `canonical_leb128_2byte_rejects_overlong`: proves any canonical 2-byte
--   varint with minimal non-zero final byte decodes to at least `128`.
-- * `decodeCanonicalLeb` / `encodeCanonicalLeb`: executable canonical unsigned
--   LEB128 codec rejecting overlong zero-padded continuations, proven injective
--   (`canonical_leb128_injective`) across arbitrary-length encodings.
-- * `LL.verified_trace` proves uniqueness of leftmost production choices
--   after stable FIRST and FOLLOW passes with disjoint prediction sets.
--   The theorem does not identify a hand-written parser with the grammar.
--
-- No `sorry`, no `admit`, and no custom axioms are used.

namespace Vesper.GrammarNonMalleability

/-- §30.4 Strong Non-Malleability from Serializer-After-Parser Identity. -/
theorem canonical_roundtrip_implies_non_malleable
    {Msg : Type}
    (parse : ByteArray → Option Msg)
    (serialize : Msg → ByteArray)
    (h_ser_parse : ∀ b v, parse b = some v → serialize v = b)
    (b1 b2 : ByteArray) (v : Msg)
    (hp1 : parse b1 = some v) (hp2 : parse b2 = some v) :
    b1 = b2 := by
  have h1 : serialize v = b1 := h_ser_parse b1 v hp1
  have h2 : serialize v = b2 := h_ser_parse b2 v hp2
  rw [← h1, ← h2]

/-- §30.4 Canonical 2-Byte Varint Lower-Bound Guard: values `< 128` must use 1 byte. -/
theorem canonical_leb128_2byte_rejects_overlong
    (b0 b1 : Nat)
    (_h_cont : 128 ≤ b0) (_h_b0_u8 : b0 < 256)
    (_h_last : b1 < 128)
    (h_minimal : b1 ≠ 0) :
    let decoded := (b0 - 128) + b1 * 128
    decoded ≥ 128 := by
  omega

def stepDecode (b : Nat) : Option Nat → Option Nat
  | some hi =>
      if 128 ≤ b ∧ b < 256 ∧ hi ≠ 0 then some ((b - 128) + 128 * hi) else none
  | none => none

/-- Executable canonical unsigned LEB128 decoder matching `crates/vesper-grammar`. -/
private def decodeByte (b : Nat) : Option (Option Nat) → Option (Option Nat)
  | none => some (if b < 128 then some b else none)
  | some decoded => some (stepDecode b decoded)

def decodeCanonicalLeb (bytes : List Nat) : Option Nat :=
  (bytes.foldr decodeByte none).join

@[simp] theorem decodeCanonicalLeb_nil : decodeCanonicalLeb [] = none := rfl

@[simp] theorem decodeCanonicalLeb_singleton (b : Nat) :
    decodeCanonicalLeb [b] = (if b < 128 then some b else none) := rfl

@[simp] theorem decodeCanonicalLeb_cons_cons (b next : Nat) (rest : List Nat) :
    decodeCanonicalLeb (b :: next :: rest) =
      stepDecode b (decodeCanonicalLeb (next :: rest)) := by
  simp only [decodeCanonicalLeb, List.foldr_cons]
  cases rest.foldr decodeByte none <;> rfl

private def encodeCanonicalLebWithFuel (fuel : Nat) : Nat → List Nat :=
  Nat.rec (fun n => [n])
    (fun _ encode n => if n < 128 then [n] else (n % 128 + 128) :: encode (n / 128))
    fuel

private theorem encodeCanonicalLebWithFuel_succ (fuel n : Nat) :
    encodeCanonicalLebWithFuel (fuel + 1) n =
      if n < 128 then [n]
      else (n % 128 + 128) :: encodeCanonicalLebWithFuel fuel (n / 128) := rfl

/-- Executable canonical unsigned LEB128 encoder. -/
def encodeCanonicalLeb (n : Nat) : List Nat :=
  encodeCanonicalLebWithFuel (n.log2 + 1) n

private theorem tail_fits_fuel {n fuel : Nat} (h : n < 2 ^ (fuel + 1)) :
    n / 128 < 2 ^ fuel := by
  rw [Nat.pow_succ] at h
  exact (Nat.div_lt_iff_lt_mul (by decide)).2 (by omega)

private theorem encodeCanonicalLebWithFuel_eq (fuel other n : Nat)
    (hFuel : n < 2 ^ fuel) (hOther : n < 2 ^ other) :
    encodeCanonicalLebWithFuel fuel n = encodeCanonicalLebWithFuel other n := by
  induction fuel generalizing n other with
  | zero =>
      have hn : n = 0 := by omega
      subst n
      cases other <;> rfl
  | succ fuel ih =>
      cases other with
      | zero =>
          have hn : n = 0 := by omega
          subst n
          rfl
      | succ other =>
          simp only [encodeCanonicalLebWithFuel_succ]
          split
          · rfl
          · rw [ih other (n / 128) (tail_fits_fuel hFuel) (tail_fits_fuel hOther)]

theorem encodeCanonicalLeb_eq (n : Nat) :
    encodeCanonicalLeb n =
      if n < 128 then [n] else (n % 128 + 128) :: encodeCanonicalLeb (n / 128) := by
  change encodeCanonicalLebWithFuel (n.log2 + 1) n = _
  rw [encodeCanonicalLebWithFuel_succ]
  split
  · rfl
  · exact congrArg ((n % 128 + 128) :: ·)
      (encodeCanonicalLebWithFuel_eq _ _ _ (tail_fits_fuel Nat.lt_log2_self) Nat.lt_log2_self)

theorem stepDecode_eq_some {b : Nat} {r : Option Nat} {v : Nat}
    (h : stepDecode b r = some v) :
    ∃ hi, r = some hi ∧ 128 ≤ b ∧ b < 256 ∧ hi ≠ 0 ∧ v = (b - 128) + 128 * hi := by
  cases r with
  | none => simp [stepDecode] at h
  | some hi =>
      simp only [stepDecode] at h
      split at h
      · rename_i hc
        injection h with hv
        exact ⟨hi, rfl, hc.1, hc.2.1, hc.2.2, hv.symm⟩
      · contradiction

theorem decodeCanonicalLeb_ge_128 {b0 b1 : Nat} {rest : List Nat} {v : Nat}
    (h : decodeCanonicalLeb (b0 :: b1 :: rest) = some v) : 128 ≤ v := by
  obtain ⟨hi, _, _, _, hne, hv⟩ := stepDecode_eq_some
    (decodeCanonicalLeb_cons_cons b0 b1 rest ▸ h)
  have h1 : 1 ≤ hi := Nat.pos_of_ne_zero hne
  have h2 : 128 ≤ 128 * hi := by
    calc
      128 = 128 * 1 := by omega
      _ ≤ 128 * hi := Nat.mul_le_mul_left 128 h1
  omega

/-- Any two accepted canonical LEB128 byte lists decoding to the same value are identical. -/
theorem canonical_leb128_injective :
    ∀ (b1 b2 : List Nat) (v : Nat),
      decodeCanonicalLeb b1 = some v →
      decodeCanonicalLeb b2 = some v →
      b1 = b2
  | [], _, _, h1, _ => by simp at h1
  | _, [], _, _, h2 => by simp at h2
  | [x], [y], v, h1, h2 => by
      simp only [decodeCanonicalLeb_singleton] at h1 h2
      by_cases hx_lt : x < 128
      · rw [ite_eq_left hx_lt] at h1
        by_cases hy_lt : y < 128
        · rw [ite_eq_left hy_lt] at h2
          injection h1 with hx
          injection h2 with hy
          subst hx; subst hy; rfl
        · rw [ite_eq_right hy_lt] at h2
          contradiction
      · rw [ite_eq_right hx_lt] at h1
        contradiction
  | [x], y0 :: y1 :: ys, v, h1, h2 => by
      have hy := decodeCanonicalLeb_ge_128 h2
      simp only [decodeCanonicalLeb_singleton] at h1
      by_cases hx_lt : x < 128
      · rw [ite_eq_left hx_lt] at h1
        injection h1 with hx
        omega
      · rw [ite_eq_right hx_lt] at h1
        contradiction
  | x0 :: x1 :: xs, [y], v, h1, h2 => by
      have hx := decodeCanonicalLeb_ge_128 h1
      simp only [decodeCanonicalLeb_singleton] at h2
      by_cases hy_lt : y < 128
      · rw [ite_eq_left hy_lt] at h2
        injection h2 with hy
        omega
      · rw [ite_eq_right hy_lt] at h2
        contradiction
  | x0 :: x1 :: xs, y0 :: y1 :: ys, v, h1, h2 => by
      simp only [decodeCanonicalLeb_cons_cons] at h1 h2
      obtain ⟨hx_hi, hdec1, hx_lo, hx_u8, _, hv1⟩ := stepDecode_eq_some h1
      obtain ⟨hy_hi, hdec2, hy_lo, hy_u8, _, hv2⟩ := stepDecode_eq_some h2
      have hpair : x0 = y0 ∧ hx_hi = hy_hi := by omega
      have hdec2' : decodeCanonicalLeb (y1 :: ys) = some hx_hi := by
        rw [hpair.2]
        exact hdec2
      have htail := canonical_leb128_injective (x1 :: xs) (y1 :: ys) hx_hi hdec1 hdec2'
      rw [hpair.1, htail]

/-- Boundary non-malleability vector checks discharged by simplification. -/
theorem canonical_leb128_boundary_vectors :
    decodeCanonicalLeb [] = none ∧
    decodeCanonicalLeb [0x80] = none ∧
    decodeCanonicalLeb [0x80, 0x00] = none ∧
    decodeCanonicalLeb [0xff, 0x00] = none ∧
    decodeCanonicalLeb [0x81, 0x80, 0x00] = none ∧
    decodeCanonicalLeb (encodeCanonicalLeb 0) = some 0 ∧
    decodeCanonicalLeb (encodeCanonicalLeb 127) = some 127 ∧
    decodeCanonicalLeb (encodeCanonicalLeb 128) = some 128 ∧
    decodeCanonicalLeb (encodeCanonicalLeb 16384) = some 16384 := by
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩ <;>
    simp [encodeCanonicalLeb_eq, stepDecode]

/-!
The LL(k) conflict test in `crates/vesper-oracles/tests/ll2_grammar.rs`.
Alternatives have indices within each left-hand side, even if two right-hand
sides coincide. The hypotheses below are local table closure at convergence
and an empty conflict report. Neither mentions any complete derivation.
-/
namespace LL

variable {T N : Type}

inductive Symbol (T N : Type) where
  | terminal (token : T)
  | ref (name : N)

structure Grammar (T N : Type) where
  start : N
  eof : T
  rules : N → List (List (Symbol T N))

abbrev Language (T : Type) := List T → Prop
abbrev Table (T N : Type) := N → Language T

-- `concat_sets` keeps a full prefix even if the second set is empty.
def concatSets (k : Nat) (left right : Language T) : Language T :=
  fun word => ∃ u, left u ∧
    ((k ≤ u.length ∧ word = u) ∨
      (u.length < k ∧ ∃ v, right v ∧ word = (u ++ v).take k))

def singleton (word : List T) : Language T := fun v => v = word

def symbolSet (first : Table T N) : Symbol T N → Language T
  | .terminal token => singleton [token]
  | .ref name => first name

-- The Rust loop may stop when the accumulator is empty. The existential
-- on the left of concatSets makes that state absorbing for every symbol.
def firstFold (k : Nat) (first : Table T N) (acc : Language T)
    (rhs : List (Symbol T N)) : Language T :=
  rhs.foldl (fun current sym => concatSets k current (symbolSet first sym)) acc

def firstSeq (k : Nat) (first : Table T N) (rhs : List (Symbol T N)) : Language T :=
  firstFold k first (singleton []) rhs

def predict (k : Nat) (first follow : Table T N) (name : N)
    (rhs : List (Symbol T N)) : Language T :=
  concatSets k (firstSeq k first rhs) (follow name)

variable {g : Grammar T N} {k : Nat} {first follow : Table T N}

structure Closed (g : Grammar T N) (k : Nat) (first follow : Table T N) : Prop where
  production : ∀ {name : N} {i : Nat} {rhs word}, (g.rules name)[i]? = some rhs →
    firstSeq k first rhs word → first name word
  eof : follow g.start [g.eof]
  occurrence : ∀ {parent : N} {i : Nat} {before : List (Symbol T N)} {name after word},
    (g.rules parent)[i]? = some (before ++ .ref name :: after) →
    concatSets k (firstSeq k first after) (follow parent) word → follow name word

def NoConflicts (g : Grammar T N) (k : Nat) (first follow : Table T N) : Prop :=
  ∀ {name : N} {i j : Nat} {left right word}, i < j →
    (g.rules name)[i]? = some left → (g.rules name)[j]? = some right →
    predict k first follow name left word → predict k first follow name right word → False

-- `Derives g rhs tokens choices` records the indices of the productions
-- used in leftmost order. An empty right-hand side consumes no tokens.
inductive Derives (g : Grammar T N) : List (Symbol T N) → List T → List Nat → Prop where
  | nil : Derives g [] [] []
  | terminal (rest : Derives g tail tokens choices) :
      Derives g (.terminal t :: tail) (t :: tokens) choices
  | expand (rule : (g.rules name)[i]? = some rhs)
      (body : Derives g rhs left inner) (rest : Derives g tail right outer) :
      Derives g (.ref name :: tail) (left ++ right) (i :: (inner ++ outer))

-- The right context of an occurrence comes from the remainder of its
-- parent's production followed by the parent's own context.
inductive Context (g : Grammar T N) : N → List T → Prop where
  | root : Context g g.start [g.eof]
  | nested {i : Nat} {before : List (Symbol T N)} (parentContext : Context g parent suffix)
      (rule : (g.rules parent)[i]? = some (before ++ .ref name :: after))
      (right : Derives g after tokens choices) :
      Context g name (tokens ++ suffix)

-- A singleton terminal and the EOF seed are stored untruncated, even
-- when k = 0. In the right operand only their prefix can be observed.
def Covers (k : Nat) (set : Language T) (word : List T) : Prop :=
  ∃ v, set v ∧ v.take k = word.take k

theorem concat_prefix {left right : Language T} {u v : List T}
    (hu : left (u.take k)) (hv : Covers k right v) :
    concatSets k left right ((u ++ v).take k) := by
  refine ⟨u.take k, hu, ?_⟩
  by_cases full : k ≤ u.length
  · exact Or.inl ⟨by simp [full], List.take_append_of_le_length full⟩
  obtain ⟨w, member, same⟩ := hv
  refine Or.inr ⟨by simp; omega, w, member, ?_⟩
  rw [List.take_of_length_le (show u.length ≤ k by omega), List.take_append, List.take_append]
  have shorter := congrArg (List.take (k - u.length)) same
  simp only [List.take_take, Nat.min_eq_left (Nat.sub_le k u.length)] at shorter
  rw [shorter]

private theorem first_acc (closed : Closed g k first follow)
    {rhs : List (Symbol T N)} {word : List T} {trace : List Nat}
    (derivation : Derives g rhs word trace) (acc : Language T) (prior : List T)
    (member : acc (prior.take k)) : firstFold k first acc rhs ((prior ++ word).take k) := by
  induction derivation generalizing acc prior with
  | nil => simpa [firstFold] using member
  | @terminal tail tokens choices t rest ih =>
    have step := concat_prefix (right := symbolSet first (.terminal t)) (v := [t])
      member ⟨[t], rfl, rfl⟩
    simpa only [firstFold, List.foldl_cons, List.append_assoc, List.singleton_append] using
      ih _ _ step
  | @expand name i rhs left inner tail right outer rule body rest ihBody ihRest =>
    have inside : firstSeq k first rhs (left.take k) := by
      simpa [firstSeq] using ihBody (singleton []) [] (by simp [singleton])
    have step := concat_prefix (right := symbolSet first (.ref name)) (v := left)
      member ⟨left.take k, closed.production rule inside, by rw [List.take_take, Nat.min_self]⟩
    simpa only [firstFold, List.foldl_cons, List.append_assoc] using ihRest _ _ step

theorem first_sound (closed : Closed g k first follow)
    {rhs : List (Symbol T N)} {word : List T} {trace : List Nat}
    (derivation : Derives g rhs word trace) : firstSeq k first rhs (word.take k) := by
  simpa [firstSeq] using first_acc closed derivation (singleton []) [] (by simp [singleton])

theorem follow_sound (closed : Closed g k first follow)
    {name : N} {suffix : List T} (context : Context g name suffix) :
    Covers k (follow name) suffix := by
  induction context with
  | root => exact ⟨_, closed.eof, rfl⟩
  | nested _ rule right ih =>
    have member := closed.occurrence rule (concat_prefix (first_sound closed right) ih)
    exact ⟨_, member, by rw [List.take_take, Nat.min_self]⟩

theorem predict_sound (closed : Closed g k first follow)
    {name : N} {suffix word : List T} {rhs : List (Symbol T N)} {trace : List Nat}
    (context : Context g name suffix) (body : Derives g rhs word trace) :
    predict k first follow name rhs ((word ++ suffix).take k) :=
  concat_prefix (first_sound closed body) (follow_sound closed context)

theorem prediction_unique (closed : Closed g k first follow)
    (disjoint : NoConflicts g k first follow)
    {name : N} {i j : Nat} {lhs rhs : List (Symbol T N)}
    {left right afterLeft afterRight : List T} {xs ys : List Nat}
    (rule₁ : (g.rules name)[i]? = some lhs) (rule₂ : (g.rules name)[j]? = some rhs)
    (context₁ : Context g name afterLeft) (context₂ : Context g name afterRight)
    (body₁ : Derives g lhs left xs) (body₂ : Derives g rhs right ys)
    (same : (left ++ afterLeft).take k = (right ++ afterRight).take k) : i = j := by
  have predicted := predict_sound closed context₁ body₁
  rw [same] at predicted
  have other := predict_sound closed context₂ body₂
  rcases Nat.lt_trichotomy i j with before | eq | after
  · exact (disjoint before rule₁ rule₂ predicted other).elim
  · exact eq
  · exact (disjoint after rule₂ rule₁ other predicted).elim

-- Maintain the surrounding right contexts while descending into a
-- production or advancing over a symbol. This is a syntactic invariant:
-- it mentions neither the lookahead tables nor the computed predictions.
private def Available (g : Grammar T N) (rhs : List (Symbol T N)) (suffix : List T) : Prop :=
  ∀ {before : List (Symbol T N)} {name after tokens choices},
    rhs = before ++ .ref name :: after → Derives g after tokens choices →
    Context g name (tokens ++ suffix)

private theorem available_start (g : Grammar T N) :
    Available g [.ref g.start] [g.eof] := by
  intro before name after tokens choices eq right
  cases before with
  | nil =>
    simp at eq
    obtain ⟨rfl, rfl⟩ := eq
    cases right
    exact .root
  | cons sym rest =>
    simp at eq

private theorem available_rhs {name : N} {i : Nat} {rhs : List (Symbol T N)}
    {suffix : List T} (rule : (g.rules name)[i]? = some rhs)
    (context : Context g name suffix) : Available g rhs suffix := by
  intro before child after tokens choices eq right
  subst rhs
  exact .nested context rule right

private theorem available_tail {sym : Symbol T N} {tail : List (Symbol T N)} {suffix : List T}
    (available : Available g (sym :: tail) suffix) : Available g tail suffix := by
  intro before name after tokens choices eq right
  subst tail
  exact available (before := sym :: before) rfl right

-- Even where an expansion ends is forced. We compare the input including
-- the caller's suffix, without assuming either derivation consumed the same
-- number of tokens, so the induction also covers nullable alternatives.
private theorem unique_prefix (closed : Closed g k first follow)
    (disjoint : NoConflicts g k first follow)
    {rhs : List (Symbol T N)} {left right afterLeft afterRight : List T}
    {xs ys : List Nat} (leftDerivation : Derives g rhs left xs)
    (rightDerivation : Derives g rhs right ys)
    (available₁ : Available g rhs afterLeft) (available₂ : Available g rhs afterRight)
    (input : left ++ afterLeft = right ++ afterRight) :
    left = right ∧ xs = ys ∧ afterLeft = afterRight := by
  induction leftDerivation generalizing right ys afterLeft afterRight with
  | nil =>
    cases rightDerivation
    exact ⟨rfl, rfl, input⟩
  | terminal rest ih =>
    cases rightDerivation with
    | terminal rest₂ =>
      have same := (List.cons.inj input).2
      obtain ⟨eq, trace, suffix⟩ :=
        ih rest₂ (available_tail available₁) (available_tail available₂) same
      exact ⟨by rw [eq], trace, suffix⟩
  | @expand name i body left₁ xs₁ tail right₁ ys₁ rule inside rest ihInside ihRest =>
    cases rightDerivation with
    | @expand _ j other left₂ xs₂ _ right₂ ys₂ rule₂ inside₂ rest₂ =>
      have context₁ := available₁ (before := []) rfl rest
      have context₂ := available₂ (before := []) rfl rest₂
      rw [List.append_assoc, List.append_assoc] at input
      have choice := prediction_unique closed disjoint rule rule₂ context₁ context₂
        inside inside₂ (congrArg (List.take k) input)
      subst j
      have same := Option.some.inj (rule.symm.trans rule₂)
      subst other
      obtain ⟨bodyEq, innerEq, suffix⟩ := ihInside inside₂
        (available_rhs rule context₁) (available_rhs rule context₂) input
      obtain ⟨restEq, outerEq, endEq⟩ := ihRest rest₂
        (available_tail available₁) (available_tail available₂) suffix
      exact ⟨by rw [bodyEq, restEq], by rw [innerEq, outerEq], endEq⟩

theorem trace_unique (closed : Closed g k first follow)
    (disjoint : NoConflicts g k first follow) {tokens : List T} {xs ys : List Nat}
    (left : Derives g [.ref g.start] tokens xs)
    (right : Derives g [.ref g.start] tokens ys) : xs = ys :=
  (unique_prefix closed disjoint left right (available_start g) (available_start g) rfl).2.1

-- The final passes over the flat production list. Grouping by the left
-- side preserves input order and duplicate alternatives exactly as by_lhs.
abbrev Row (T N : Type) := N × List (Symbol T N)

def fromRows [DecidableEq N] (start : N) (eof : T) (rows : List (Row T N)) : Grammar T N :=
  ⟨start, eof, fun name =>
    rows.filterMap (fun row => if row.1 = name then some row.2 else none)⟩

def firstInsert (k : Nat) (table : Table T N) (row : Row T N) : Table T N :=
  fun name word => table name word ∨
    name = row.1 ∧ firstSeq k table row.2 word

-- lhs_follow is snapshotted once per production in Grammar::analyze.
-- Taking the union over all occurrences includes every suffix, including
-- an empty suffix and repeated occurrences of the same nonterminal.
def followInsert (k : Nat) (first table : Table T N) (row : Row T N) : Table T N :=
  fun name word => table name word ∨ ∃ before after,
    row.2 = before ++ .ref name :: after ∧
    concatSets k (firstSeq k first after) (table row.1) word

def passes (insert : Table T N → Row T N → Table T N) (rows : List (Row T N))
    (seed : Table T N) : Nat → Table T N
  | 0 => seed
  | n + 1 => rows.foldl insert (passes insert rows seed n)

def firstAfter (k : Nat) (rows : List (Row T N)) : Nat → Table T N :=
  passes (firstInsert k) rows (fun _ _ => False)

def followAfter (k : Nat) (rows : List (Row T N)) (start : N) (eof : T)
    (first : Table T N) : Nat → Table T N :=
  passes (followInsert k first) rows (fun name word => name = start ∧ word = [eof])

private theorem retained {insert : Table T N → Row T N → Table T N}
    (grows : ∀ table row name word, table name word → insert table row name word)
    (rows : List (Row T N)) (table : Table T N) {name : N} {word : List T}
    (member : table name word) : rows.foldl insert table name word := by
  induction rows generalizing table with
  | nil => exact member
  | cons row rows ih => exact ih _ (grows table row _ _ member)

-- All insertions are inflationary. If a whole pass leaves the table
-- unchanged, no earlier insertion can have been undone later in the pass.
private theorem row_fixed {insert : Table T N → Row T N → Table T N}
    (grows : ∀ table row name word, table name word → insert table row name word)
    {rows : List (Row T N)} {table : Table T N} (fixed : rows.foldl insert table = table)
    {row : Row T N} (member : row ∈ rows) : insert table row = table := by
  induction rows with
  | nil => contradiction
  | cons head rows ih =>
    rw [List.foldl_cons] at fixed
    have unchanged : insert table head = table := by
      funext name word
      apply propext
      exact ⟨fun added => fixed ▸ retained grows rows _ added, grows table head name word⟩
    rcases List.mem_cons.mp member with rfl | tail
    · exact unchanged
    · rw [unchanged] at fixed
      exact ih fixed tail

private theorem row_member [DecidableEq N] {start name : N} {eof : T}
    {rows : List (Row T N)} {i : Nat} {rhs : List (Symbol T N)}
    (rule : ((fromRows start eof rows).rules name)[i]? = some rhs) :
    (name, rhs) ∈ rows := by
  obtain ⟨⟨lhs, body⟩, mem, selected⟩ := List.mem_filterMap.mp (List.mem_of_getElem? rule)
  simp at selected
  obtain ⟨rfl, rfl⟩ := selected
  exact mem

theorem sweep_closed [DecidableEq N] (start : N) (eof : T) (rows : List (Row T N))
    (k firstPasses followPasses : Nat)
    (stableFirst : firstAfter k rows (firstPasses + 1) = firstAfter k rows firstPasses)
    (stableFollow : followAfter k rows start eof (firstAfter k rows firstPasses)
      (followPasses + 1) = followAfter k rows start eof (firstAfter k rows firstPasses) followPasses) :
    Closed (fromRows start eof rows) k (firstAfter k rows firstPasses)
      (followAfter k rows start eof (firstAfter k rows firstPasses) followPasses) := by
  let f := firstAfter k rows firstPasses
  let h := followAfter k rows start eof f followPasses
  change rows.foldl (firstInsert k) f = f at stableFirst
  change rows.foldl (followInsert k f) h = h at stableFollow
  constructor
  · intro name i rhs word rule member
    have unchanged := row_fixed (fun _ _ _ _ => Or.inl) stableFirst (row_member rule)
    have added : firstInsert k f (name, rhs) name word := Or.inr ⟨rfl, member⟩
    exact Eq.mp (congrFun (congrFun unchanged name) word) added
  · change followAfter k rows start eof f followPasses start [eof]
    clear stableFollow h
    induction followPasses with
    | zero => exact ⟨rfl, rfl⟩
    | succ n ih =>
      exact retained (insert := followInsert k f) (fun _ _ _ _ => Or.inl) rows _ ih
  · intro parent i before name after word rule member
    have unchanged := row_fixed (fun _ _ _ _ => Or.inl) stableFollow (row_member rule)
    have added : followInsert k f h (parent, before ++ .ref name :: after) name word :=
      Or.inr ⟨before, after, rfl, member⟩
    exact Eq.mp (congrFun (congrFun unchanged name) word) added

theorem verified_trace [DecidableEq N] (start : N) (eof : T) (rows : List (Row T N))
    (k firstPasses followPasses : Nat)
    (stableFirst : firstAfter k rows (firstPasses + 1) = firstAfter k rows firstPasses)
    (stableFollow : followAfter k rows start eof (firstAfter k rows firstPasses)
      (followPasses + 1) = followAfter k rows start eof (firstAfter k rows firstPasses) followPasses)
    (disjoint : NoConflicts (fromRows start eof rows) k (firstAfter k rows firstPasses)
      (followAfter k rows start eof (firstAfter k rows firstPasses) followPasses))
    {tokens : List T} {xs ys : List Nat}
    (left : Derives (fromRows start eof rows) [.ref start] tokens xs)
    (right : Derives (fromRows start eof rows) [.ref start] tokens ys) : xs = ys :=
  trace_unique (sweep_closed start eof rows k firstPasses followPasses stableFirst stableFollow)
    disjoint left right

-- The stack is written with its top at the left. The Rust implementation
-- pushes a reversed RHS. Fuel counts terminals and expansions, including
-- empty expansions. EOF extends lookahead without extending the input.
abbrev Selector (T N : Type) := N → List T → Option Nat

def parseTrace [DecidableEq T] (g : Grammar T N) (k : Nat) (pick : Selector T N) :
    Nat → List (Symbol T N) → List T → Option (List Nat)
  | _, [], [] => some []
  | _, [], _ :: _ => none
  | 0, _ :: _, _ => none
  | _ + 1, .terminal _ :: _, [] => none
  | n + 1, .terminal t :: tail, a :: rest =>
      if t = a then parseTrace g k pick n tail rest else none
  | n + 1, .ref name :: tail, tokens => do
      let i ← pick name ((tokens ++ [g.eof]).take k)
      let rhs ← (g.rules name)[i]?
      let trace ← parseTrace g k pick n (rhs ++ tail) tokens
      return i :: trace

private theorem split_trace {all front back : List (Symbol T N)} {input : List T} {trace : List Nat}
    (d : Derives g all input trace) (eq : all = front ++ back) :
    ∃ left right xs ys, Derives g front left xs ∧ Derives g back right ys ∧
      input = left ++ right ∧ trace = xs ++ ys := by
  induction d generalizing front back with
  | nil =>
    simp at eq
    obtain ⟨rfl, rfl⟩ := eq
    exact ⟨[], [], [], [], .nil, .nil, rfl, rfl⟩
  | terminal rest ih =>
    cases front with
    | nil =>
      simp only [List.nil_append] at eq
      subst back
      exact ⟨[], _, [], _, .nil, .terminal rest, rfl, rfl⟩
    | cons s more =>
      simp only [List.cons_append, List.cons.injEq] at eq
      obtain ⟨rfl, eq⟩ := eq
      obtain ⟨l, r, x, y, dl, dr, rfl, rfl⟩ := ih eq
      exact ⟨_, _, _, _, .terminal dl, dr, rfl, rfl⟩
  | expand rule body rest _ ih =>
    cases front with
    | nil =>
      simp only [List.nil_append] at eq
      subst back
      exact ⟨[], _, [], _, .nil, .expand rule body rest, rfl, rfl⟩
    | cons s more =>
      simp only [List.cons_append, List.cons.injEq] at eq
      obtain ⟨rfl, eq⟩ := eq
      obtain ⟨l, r, x, y, dl, dr, rfl, rfl⟩ := ih eq
      exact ⟨_, _, _, _, .expand rule body dl, dr, by simp, by simp⟩

variable [DecidableEq T] {pick : Selector T N}

-- Even an incorrect table cannot manufacture a successful derivation.
theorem parse_sound {fuel : Nat} {stack : List (Symbol T N)} {input : List T} {trace : List Nat}
    (ok : parseTrace g k pick fuel stack input = some trace) :
    Derives g stack input trace ∧ input.length + trace.length ≤ fuel := by
  induction fuel generalizing stack input trace with
  | zero =>
    cases stack <;> cases input <;> simp [parseTrace] at ok
    subst trace
    exact ⟨.nil, Nat.le_refl _⟩
  | succ n ih =>
    cases stack with
    | nil =>
      cases input <;> simp [parseTrace] at ok
      subst trace
      exact ⟨.nil, Nat.zero_le _⟩
    | cons sym tail =>
      cases sym with
      | terminal t =>
        cases input with
        | nil => simp [parseTrace] at ok
        | cons a rest =>
          rw [parseTrace] at ok
          split at ok
          · subst a
            obtain ⟨d, bound⟩ := ih ok
            exact ⟨.terminal d, by simp only [List.length_cons]; omega⟩
          · contradiction
      | ref name =>
        simp only [parseTrace, Option.bind_eq_some_iff, bind, Option.pure_def, Option.some.injEq] at ok
        obtain ⟨i, _, rhs, rule, result, run, rfl⟩ := ok
        obtain ⟨d, bound⟩ := ih run
        obtain ⟨_, _, _, _, body, rest, rfl, rfl⟩ := split_trace d rfl
        exact ⟨.expand rule body rest, by simp only [List.length_cons]; omega⟩

-- A table may return any predicting alternative, but must return one
-- whenever a prediction exists. Conflict freedom forces its local index.
def CompleteTable (g : Grammar T N) (k : Nat) (first follow : Table T N)
    (pick : Selector T N) : Prop :=
  ∀ {name} {i : Nat} {rhs word}, (g.rules name)[i]? = some rhs → predict k first follow name rhs word →
    ∃ j : Nat, ∃ body, pick name word = some j ∧ (g.rules name)[j]? = some body ∧
      predict k first follow name body word

private theorem parse_prefix (closed : Closed g k first follow)
    (disjoint : NoConflicts g k first follow) (table : CompleteTable g k first follow pick)
    {rhs tail : List (Symbol T N)} {tokens suffix : List T} {trace outer : List Nat} {fuel : Nat}
    (d : Derives g rhs tokens trace) (available : Available g rhs (suffix ++ [g.eof]))
    (done : parseTrace g k pick fuel tail suffix = some outer) :
    parseTrace g k pick (tokens.length + trace.length + fuel) (rhs ++ tail) (tokens ++ suffix) =
      some (trace ++ outer) := by
  induction d generalizing tail suffix outer fuel with
  | nil => simpa using done
  | @terminal rest input choices t deriv ih =>
    rw [List.length_cons, Nat.succ_add, Nat.succ_add, List.cons_append, List.cons_append,
        parseTrace, ite_eq_left rfl]
    exact ih (available_tail available) done
  | @expand name i body left xs rest right ys rule inside last ihBody ihRest =>
    have context := available (before := []) rfl last
    have pred := predict_sound closed context inside
    obtain ⟨j, other, picked, alt, pred'⟩ := table rule pred
    have same : i = j := by
      rcases Nat.lt_trichotomy i j with lt | eq | gt
      · exact (disjoint lt rule alt pred pred').elim
      · exact eq
      · exact (disjoint gt alt rule pred' pred).elim
    subst j
    have suffixRun := ihRest (available_tail available) done
    have avail : Available g body (right ++ (suffix ++ [g.eof])) := available_rhs rule context
    rw [← List.append_assoc] at avail
    have bodyRun := ihBody avail suffixRun
    rw [List.length_cons, Nat.add_succ, Nat.succ_add, List.cons_append, parseTrace]
    simp only [List.append_assoc, picked, rule, Option.bind_some, bind, Option.pure_def,
      List.length_append, List.cons_append]
    rw [show left.length + right.length + (xs.length + ys.length) + fuel =
      left.length + xs.length + (right.length + ys.length + fuel) by omega, bodyRun]
    rfl

theorem parse_exact (closed : Closed g k first follow)
    (disjoint : NoConflicts g k first follow) (table : CompleteTable g k first follow pick)
    (fuel : Nat) (input : List T) (trace : List Nat) :
    parseTrace g k pick fuel [.ref g.start] input = some trace ↔
      Derives g [.ref g.start] input trace ∧ input.length + trace.length ≤ fuel := by
  refine ⟨parse_sound, ?_⟩
  rintro ⟨d, bound⟩
  let extra := fuel - (input.length + trace.length)
  have done : parseTrace g k pick extra [] [] = some [] := by simp [parseTrace]
  have result := parse_prefix closed disjoint table d (available_start g) done
  simpa only [List.append_nil, show input.length + trace.length + extra = fuel by
    unfold extra; omega] using result

-- Replay concrete finite rows. The representation condition concerns
-- membership only, so neither the map order nor a tie-break is assumed.
abbrev Entries (T N : Type) := N → List (List T × Nat)

def lookup (entries : Entries T N) : Selector T N := fun name word =>
  ((entries name).find? fun pair => decide (pair.1 = word)).map Prod.snd

def Represents (g : Grammar T N) (k : Nat) (first follow : Table T N)
    (entries : Entries T N) : Prop :=
  ∀ name word (i : Nat), (word, i) ∈ entries name ↔
    ∃ rhs, (g.rules name)[i]? = some rhs ∧ predict k first follow name rhs word

theorem lookup_complete {entries : Entries T N} (rep : Represents g k first follow entries) :
    CompleteTable g k first follow (lookup entries) := by
  intro name i rhs word rule pred
  have mem := (rep name word i).mpr ⟨rhs, rule, pred⟩
  unfold lookup
  cases found : (entries name).find? (fun pair => decide (pair.1 = word)) with
  | none => exact (List.find?_eq_none.mp found _ mem (by simp)).elim
  | some pair =>
    obtain ⟨key, j⟩ := pair
    have hit := List.find?_some found
    have same : key = word := of_decide_eq_true hit
    subst key
    obtain ⟨body, alt, predicted⟩ := (rep name word j).mp (List.mem_of_find?_eq_some found)
    exact ⟨j, body, rfl, alt, predicted⟩

theorem verified_parser [DecidableEq N] (start : N) (eof : T) (rows : List (Row T N))
    (k firstPasses followPasses : Nat) (entries : Entries T N)
    (stableFirst : firstAfter k rows (firstPasses + 1) = firstAfter k rows firstPasses)
    (stableFollow : followAfter k rows start eof (firstAfter k rows firstPasses)
      (followPasses + 1) = followAfter k rows start eof (firstAfter k rows firstPasses) followPasses)
    (disjoint : NoConflicts (fromRows start eof rows) k (firstAfter k rows firstPasses)
      (followAfter k rows start eof (firstAfter k rows firstPasses) followPasses))
    (rep : Represents (fromRows start eof rows) k (firstAfter k rows firstPasses)
      (followAfter k rows start eof (firstAfter k rows firstPasses) followPasses) entries)
    (fuel : Nat) (input : List T) (trace : List Nat) :
    parseTrace (fromRows start eof rows) k (lookup entries) fuel [.ref start] input = some trace ↔
      Derives (fromRows start eof rows) [.ref start] input trace ∧
        input.length + trace.length ≤ fuel :=
  parse_exact (sweep_closed start eof rows k firstPasses followPasses stableFirst stableFollow)
    disjoint (lookup_complete rep) fuel input trace

#print axioms verified_parser
#print axioms parse_sound
#print axioms parse_exact
#print axioms sweep_closed
#print axioms verified_trace
#print axioms concat_prefix
#print axioms first_sound
#print axioms follow_sound
#print axioms predict_sound
#print axioms prediction_unique
#print axioms trace_unique

end LL

namespace Classification

inductive IntWidth where
  | i8 | i16 | i32 | i64 | i128
  | u8 | u16 | u32 | u64 | u128
  deriving DecidableEq, Repr

def IntWidth.bits : IntWidth → Nat
  | .i8 | .u8 => 8
  | .i16 | .u16 => 16
  | .i32 | .u32 => 32
  | .i64 | .u64 => 64
  | .i128 | .u128 => 128

def IntWidth.isSigned : IntWidth → Bool
  | .i8 | .i16 | .i32 | .i64 | .i128 => true
  | .u8 | .u16 | .u32 | .u64 | .u128 => false

/-- The range rule for a negated literal: signed widths admit magnitudes up to
and including `2 ^ (b - 1)`, unsigned widths only zero. -/
def fitsNegatedLiteral (w : IntWidth) (magnitude : Nat) : Bool :=
  if w.isSigned then
    decide (magnitude ≤ 2 ^ (w.bits - 1))
  else
    decide (magnitude = 0)

def inRange (w : IntWidth) (val : Int) : Prop :=
  if w.isSigned then
    -((2 ^ (w.bits - 1) : Nat) : Int) ≤ val ∧ val < ((2 ^ (w.bits - 1) : Nat) : Int)
  else
    0 ≤ val ∧ val < ((2 ^ w.bits : Nat) : Int)

theorem negated_int_classification_iff (w : IntWidth) (magnitude : Nat) :
    fitsNegatedLiteral w magnitude = true ↔ inRange w (-(magnitude : Int)) := by
  have hHalf : 0 < 2 ^ (w.bits - 1) := Nat.two_pow_pos (w.bits - 1)
  have hFull : 0 < 2 ^ w.bits := Nat.two_pow_pos w.bits
  cases hs : w.isSigned <;>
    simp only [fitsNegatedLiteral, inRange, hs, Bool.false_eq_true, ↓reduceIte,
      decide_eq_true_eq] <;> omega

end Classification

end Vesper.GrammarNonMalleability
