import GrammarNonMalleability
import Std

/-! Check finite FIRST, FOLLOW and decision rows independently of the
number or order of fixed-point sweeps. The certificate may overapproximate
FIRST or FOLLOW, but no required prediction may be absent or ambiguous. -/

namespace Vesper.GrammarNonMalleability.LL
namespace Certificate

variable {T N : Type} [DecidableEq T] [Hashable T]

abbrev Words (T : Type) := List (List T)
abbrev Facts (T N : Type) := N → Words T

def denotes (facts : Facts T N) : Table T N := fun name word => word ∈ facts name

def concat (k : Nat) (left right : Words T) : Words T :=
  (Std.HashSet.ofList (left.flatMap fun u =>
    if k ≤ u.length then [u] else right.map fun v => (u ++ v).take k)).toList

theorem concat_iff (k : Nat) (left right : Words T) (word : List T) :
    word ∈ concat k left right ↔ concatSets k (· ∈ left) (· ∈ right) word := by
  simp only [concat, Std.HashSet.mem_toList, Std.HashSet.mem_ofList, List.contains_iff_mem, List.mem_flatMap,
    concatSets]
  apply exists_congr
  intro u
  by_cases long : k ≤ u.length
  · simp [long, Nat.not_lt.mpr long]
  · simp [long, Nat.lt_of_not_ge long, eq_comm]

def symbols (facts : Facts T N) : Symbol T N → Words T
  | .terminal t => [[t]]
  | .ref name => facts name

def body (k : Nat) (facts : Facts T N) (rhs : List (Symbol T N)) : Words T :=
  rhs.foldl (fun acc sym => concat k acc (symbols facts sym)) [[]]

theorem body_iff (k : Nat) (facts : Facts T N) (rhs : List (Symbol T N)) (word : List T) :
    word ∈ body k facts rhs ↔ firstSeq k (denotes facts) rhs word := by
  have fold (xs : List (Symbol T N)) (acc : Words T) :
      word ∈ xs.foldl (fun cur sym => concat k cur (symbols facts sym)) acc ↔
      firstFold k (denotes facts) (· ∈ acc) xs word := by
    induction xs generalizing acc with
    | nil => rfl
    | cons sym rest ih =>
      rw [List.foldl_cons, ih]
      have same : (fun w => w ∈ concat k acc (symbols facts sym)) =
          concatSets k (· ∈ acc) (symbolSet (denotes facts) sym) := by
        funext w
        apply propext
        rw [concat_iff]
        cases sym <;> simp [symbols, symbolSet] <;> rfl
      rw [same]
      rfl
  unfold body firstSeq
  rw [fold]
  simp
  rfl

def includes (big small : Words T) : Bool :=
  let set := Std.HashSet.ofList big
  small.all fun word => set.contains word

theorem included {big small : Words T} (ok : includes big small) {word : List T}
    (member : word ∈ small) : word ∈ big := by
  simpa [Std.HashSet.contains_iff_mem, Std.HashSet.mem_ofList] using
    List.all_eq_true.mp ok word member

def predictions (k : Nat) (f h : Facts T N) (name : N) (rhs : List (Symbol T N)) : Words T :=
  concat k (body k f rhs) (h name)

theorem predictions_iff (k : Nat) (f h : Facts T N) (name : N) (rhs : List (Symbol T N))
    (word : List T) :
    word ∈ predictions k f h name rhs ↔ predict k (denotes f) (denotes h) name rhs word := by
  simp only [predictions, concat_iff, predict, concatSets, body_iff, denotes]

-- Check the suffix after *each* reference, including adjacent repetitions.
def occurrences (k : Nat) (f h : Facts T N) (parent : N) : List (Symbol T N) → Bool
  | [] => true
  | .terminal _ :: rest => occurrences k f h parent rest
  | .ref name :: rest =>
      includes (h name) (predictions k f h parent rest) && occurrences k f h parent rest

theorem occurrence_checked {k : Nat} {f h : Facts T N} {parent name : N}
    {before after : List (Symbol T N)} {word : List T}
    (ok : occurrences k f h parent (before ++ .ref name :: after))
    (mem : predict k (denotes f) (denotes h) parent after word) : word ∈ h name := by
  induction before with
  | nil =>
    exact included (Bool.and_eq_true_iff.mp ok).1 ((predictions_iff ..).mpr mem)
  | cons sym rest ih =>
    cases sym with
    | terminal => exact ih ok
    | ref => exact ih (Bool.and_eq_true_iff.mp ok).2

variable [DecidableEq N]
variable {k : Nat} {start : N} {eof : T} {rows : List (Row T N)}
  {f h : Facts T N} {pick : Selector T N}

def validRule (k : Nat) (f h : Facts T N) (pick : Selector T N) (name : N)
    (i : Nat) (rhs : List (Symbol T N)) : Bool :=
  includes (f name) (body k f rhs) &&
  occurrences k f h name rhs &&
  (predictions k f h name rhs).all fun word => pick name word == some i

def check (start : N) (eof : T) (rows : List (Row T N)) (k : Nat) (f h : Facts T N)
    (pick : Selector T N) : Bool :=
  (h start).contains [eof] &&
  (rows.map Prod.fst).eraseDups.all fun name =>
    let rules := (fromRows start eof rows).rules name
    (List.range rules.length).all fun i =>
      match rules[i]? with
      | some rhs => validRule k f h pick name i rhs
      | none => false

theorem rule_checked (ok : check start eof rows k f h pick)
    {name : N} {i : Nat} {rhs : List (Symbol T N)}
    (rule : ((fromRows start eof rows).rules name)[i]? = some rhs) :
    validRule k f h pick name i rhs := by
  obtain ⟨⟨lhs, xs⟩, member, selected⟩ := List.mem_filterMap.mp (List.mem_of_getElem? rule)
  simp at selected
  obtain ⟨rfl, rfl⟩ := selected
  have nameMem := List.mem_map_of_mem (f := Prod.fst) member
  have inRange := List.mem_range.mpr (List.getElem?_eq_some_iff.mp rule).choose
  have choices := List.all_eq_true.mp (Bool.and_eq_true_iff.mp ok).2 lhs
    (List.mem_eraseDups.mpr nameMem)
  have selected := List.all_eq_true.mp choices i inRange
  simp only [rule] at selected
  exact selected

theorem closed (ok : check start eof rows k f h pick) :
    Closed (fromRows start eof rows) k (denotes f) (denotes h) := by
  constructor
  · intro name i rhs word rule mem
    have pass := rule_checked ok rule
    simp only [validRule, Bool.and_eq_true] at pass
    exact included pass.1.1 ((body_iff ..).mpr mem)
  · exact List.contains_iff_mem.mp (Bool.and_eq_true_iff.mp ok).1
  · intro parent i before name after word rule mem
    have pass := rule_checked ok rule
    simp only [validRule, Bool.and_eq_true] at pass
    exact occurrence_checked pass.1.2 mem

theorem selected (ok : check start eof rows k f h pick)
    {name : N} {i : Nat} {rhs : List (Symbol T N)} {word : List T}
    (rule : ((fromRows start eof rows).rules name)[i]? = some rhs)
    (mem : predict k (denotes f) (denotes h) name rhs word) :
    pick name word = some i := by
  have pass := rule_checked ok rule
  simp only [validRule, Bool.and_eq_true] at pass
  exact eq_of_beq (List.all_eq_true.mp pass.2 word ((predictions_iff ..).mpr mem))

theorem disjoint (ok : check start eof rows k f h pick) :
    NoConflicts (fromRows start eof rows) k (denotes f) (denotes h) := by
  intro name i j left right word lt li rj l r
  exact (Nat.ne_of_lt lt) (Option.some.inj ((selected ok li l).symm.trans (selected ok rj r)))

theorem complete (ok : check start eof rows k f h pick) :
    CompleteTable (fromRows start eof rows) k (denotes f) (denotes h) pick :=
  fun {_ i rhs _} rule mem => ⟨i, rhs, selected ok rule mem, rule, mem⟩

theorem checked_parser (ok : check start eof rows k f h pick)
    (fuel : Nat) (input : List T) (trace : List Nat) :
    parseTrace (fromRows start eof rows) k pick fuel [.ref start] input = some trace ↔
      Derives (fromRows start eof rows) [.ref start] input trace ∧
        input.length + trace.length ≤ fuel :=
  parse_exact (closed ok) (disjoint ok) (complete ok) fuel input trace

section DecisionTable

variable [Hashable N]

abbrev Decisions (T N : Type) [DecidableEq T] [DecidableEq N] [Hashable T] [Hashable N] :=
  Std.HashMap N (Std.HashMap (List T) Nat)

def choose (table : Decisions T N) : Selector T N := fun name word => do
  let row ← table[name]?
  row[word]?

-- A total scan in the other direction rejects additional decisions even
-- if they could never participate in a successful trace.
def exactKeys (g : Grammar T N) (k : Nat) (f h : Facts T N) (table : Decisions T N) : Bool :=
  table.toList.all fun (name, entries) =>
    let sets := ((g.rules name).map fun rhs =>
      Std.HashSet.ofList (predictions k f h name rhs)).toArray
    entries.toList.all fun (word, i) =>
      match sets[i]? with
      | none => false
      | some keys => keys.contains word

def certify (start : N) (eof : T) (rows : List (Row T N)) (k : Nat) (f h : Facts T N)
    (table : Decisions T N) : Bool :=
  check start eof rows k f h (choose table) &&
  exactKeys (fromRows start eof rows) k f h table

theorem decision_iff {table : Decisions T N} (ok : certify start eof rows k f h table)
    (name : N) (word : List T) (i : Nat) :
    choose table name word = some i ↔
      ∃ rhs, ((fromRows start eof rows).rules name)[i]? = some rhs ∧
        predict k (denotes f) (denotes h) name rhs word := by
  obtain ⟨covered, exact⟩ := Bool.and_eq_true_iff.mp ok
  refine ⟨?_, fun ⟨_, rule, mem⟩ => selected covered rule mem⟩
  intro hit
  cases outer : table[name]? with
  | none => simp [choose, outer] at hit
  | some entries =>
    have inner : entries[word]? = some i := by simpa [choose, outer] using hit
    have listed := List.all_eq_true.mp exact (name, entries)
      (Std.HashMap.mem_toList_iff_getElem?_eq_some.mpr outer)
    have atKey := List.all_eq_true.mp listed (word, i)
      (Std.HashMap.mem_toList_iff_getElem?_eq_some.mpr inner)
    simp only [List.getElem?_toArray, List.getElem?_map] at atKey
    cases rule : ((fromRows start eof rows).rules name)[i]? with
    | none => simp [rule] at atKey
    | some rhs =>
      refine ⟨rhs, rfl, (predictions_iff ..).mp ?_⟩
      simpa [rule, Std.HashSet.contains_iff_mem, Std.HashSet.mem_ofList] using atKey

end DecisionTable

-- The fixed-size lookahead buffer in Predictions::parse_trace starts filled
-- with EOF. Only one sentinel survives the final slice, even on empty input.
def lookahead (k : Nat) (eof : T) (tokens : List T) : List T :=
  let n := min tokens.length k
  (tokens.take n ++ List.replicate (k - n) eof).take (min (n + 1) k)

omit [DecidableEq T] [Hashable T] in
theorem prefix_eq (k : Nat) (eof : T) (tokens : List T) :
    lookahead k eof tokens = (tokens ++ [eof]).take k := by
  simp only [lookahead]
  by_cases enough : k ≤ tokens.length
  · simp [Nat.min_eq_right enough, Nat.min_eq_right (Nat.le_succ k),
      List.take_append_of_le_length enough, List.take_take]
  · have short : tokens.length < k := Nat.lt_of_not_ge enough
    have le : tokens.length + 1 ≤ k := short
    rw [Nat.min_eq_left (Nat.le_of_lt short), Nat.min_eq_left le]
    rw [List.take_length, List.take_append, List.take_of_length_le (by omega)]
    rw [show tokens.length + 1 - tokens.length = 1 by omega,
      List.take_replicate, Nat.min_eq_left (by omega : 1 ≤ k - tokens.length)]
    simp [List.take_of_length_le, le]

inductive TraceError where
  | exhausted
  | rejected
  deriving DecidableEq, Repr

-- Keep the stack in push order and the trace in output order. Empty
-- productions pop a symbol and append an index, consuming one unit.
def execute (g : Grammar T N) (k : Nat) (pick : Selector T N) :
    Nat → Array (Symbol T N) → List T → Array Nat → Except TraceError (Array Nat)
  | fuel, stack, input, trace =>
    match stack.back? with
    | none => if input.isEmpty then .ok trace else .error .rejected
    | some sym =>
      match fuel with
      | 0 => .error .exhausted
      | n + 1 =>
        match sym with
        | .terminal t =>
          match input with
          | [] => .error .rejected
          | a :: rest =>
            if t = a then execute g k pick n stack.pop rest trace else .error .rejected
        | .ref name =>
          match pick name (lookahead k g.eof input) with
          | none => .error .rejected
          | some i =>
            match (g.rules name)[i]? with
            | none => .error .rejected
            | some rhs =>
              execute g k pick n (stack.pop ++ rhs.reverse.toArray) input (trace.push i)

omit [DecidableEq N] [Hashable T] in
theorem execute_eq (g : Grammar T N) (k : Nat) (pick : Selector T N)
    (fuel : Nat) (stack : List (Symbol T N)) (input : List T) (trace : Array Nat) :
    (execute g k pick fuel stack.reverse.toArray input trace).toOption =
      (parseTrace g k pick fuel stack input).map (fun taken => trace ++ taken.toArray) := by
  induction fuel generalizing stack input trace with
  | zero =>
    cases stack <;> cases input <;> simp [execute, parseTrace] <;> rfl
  | succ n ih =>
    cases stack with
    | nil => cases input <;> simp [execute, parseTrace] <;> rfl
    | cons head tail =>
      rw [execute, List.reverse_cons, ← List.append_toArray,
        Array.append_singleton, Array.back?_push, Array.pop_push]
      cases head with
      | terminal t =>
        cases input with
        | nil => simp [parseTrace] <;> rfl
        | cons a rest =>
          by_cases hit : t = a
          · simp [hit, parseTrace, ih]
          · simp [hit, parseTrace] <;> rfl
      | ref name =>
        simp only [prefix_eq, parseTrace]
        cases choice : pick name ((input ++ [g.eof]).take k) with
        | none => rfl
        | some i =>
          cases rule : (g.rules name)[i]? with
          | none => simp [rule] <;> rfl
          | some rhs =>
            have next := ih (rhs ++ tail) input (trace.push i)
            rw [List.reverse_append, ← List.append_toArray] at next
            simp only [next, Option.bind_eq_bind, Option.bind_some, rule]
            cases parseTrace g k pick n (rhs ++ tail) input <;> simp

theorem checked_execution (ok : check start eof rows k f h pick)
    (fuel : Nat) (input : List T) (trace : List Nat) :
    (execute (fromRows start eof rows) k pick fuel #[.ref start] input #[]).toOption =
      some trace.toArray ↔
    Derives (fromRows start eof rows) [.ref start] input trace ∧
      input.length + trace.length ≤ fuel := by
  rw [← checked_parser ok]
  have eq := execute_eq (fromRows start eof rows) k pick fuel [.ref start] input #[]
  simp only [List.reverse_singleton, Array.empty_append] at eq
  rw [eq]
  cases parseTrace (fromRows start eof rows) k pick fuel [.ref start] input <;> simp

theorem certified_execution [Hashable N] {table : Decisions T N}
    (ok : certify start eof rows k f h table)
    (fuel : Nat) (input : List T) (trace : List Nat) :
    (execute (fromRows start eof rows) k (choose table) fuel #[.ref start] input #[]).toOption =
      some trace.toArray ↔
    Derives (fromRows start eof rows) [.ref start] input trace ∧
      input.length + trace.length ≤ fuel :=
  checked_execution (Bool.and_eq_true_iff.mp ok).1 fuel input trace

end Certificate
end Vesper.GrammarNonMalleability.LL

namespace Vesper.GrammarNonMalleability.LL.Certificate

variable {T N : Type} [DecidableEq T]

theorem execute_extend (g : Grammar T N) (k : Nat) (pick : Selector T N) (fuel more : Nat)
    (stack : Array (Symbol T N)) (input : List T) (trace : Array Nat)
    (done : execute g k pick fuel stack input trace ≠ .error .exhausted) :
    execute g k pick (fuel + more) stack input trace = execute g k pick fuel stack input trace := by
  induction fuel generalizing stack input trace with
  | zero =>
    rw [execute] at done
    rw [execute]
    conv => rhs; rw [execute]
    cases hstack : stack.back? <;> simp_all
  | succ n ih =>
    rw [execute] at done
    rw [Nat.succ_add, execute]
    conv => rhs; rw [execute]
    cases hs : stack.back? with
    | none => rfl
    | some sym =>
      simp only [hs] at done
      cases sym with
      | terminal t =>
        cases input with
        | nil => rfl
        | cons a rest =>
          by_cases hit : t = a
          · simp only [hit, ↓reduceIte] at done ⊢
            exact ih _ _ _ done
          · simp [hit]
      | ref name =>
        simp only at done ⊢
        cases choice : pick name (lookahead k g.eof input) with
        | none => rfl
        | some i =>
          simp only [choice] at done
          simp only
          cases rule : (g.rules name)[i]? with
          | none => rfl
          | some rhs =>
            simp only [rule] at done
            exact ih _ _ _ done

variable [Hashable T] [DecidableEq N] [Hashable N]
variable {start : N} {eof : T} {rows : List (Row T N)} {k : Nat}
variable {f h : Facts T N} {table : Decisions T N}

theorem short_derivation (ok : certify start eof rows k f h table)
    {fuel : Nat} {input : List T} {trace : List Nat}
    (d : Derives (fromRows start eof rows) [.ref start] input trace)
    (short : fuel < input.length + trace.length) :
    execute (fromRows start eof rows) k (choose table) fuel #[.ref start] input #[] = .error .exhausted := by
  apply Classical.byContradiction
  intro done
  let more := input.length + trace.length
  have result := (certified_execution ok (fuel + more) input trace).mpr ⟨d, by unfold more; omega⟩
  rw [execute_extend _ _ _ _ _ _ _ _ done] at result
  exact (Nat.not_le.mpr short) ((certified_execution ok fuel input trace).mp result).2

theorem rejection_sound (ok : certify start eof rows k f h table)
    {fuel : Nat} {input : List T}
    (bad : execute (fromRows start eof rows) k (choose table) fuel #[.ref start] input #[] =
      .error .rejected) : ∀ trace, ¬ Derives (fromRows start eof rows) [.ref start] input trace := by
  intro trace d
  by_cases short : fuel < input.length + trace.length
  · rw [short_derivation ok d short] at bad
    simp at bad
  have good := (certified_execution ok fuel input trace).mpr ⟨d, by omega⟩
  rw [bad] at good
  contradiction

theorem execute_trace_unique (ok : certify start eof rows k f h table)
    {fuel₁ fuel₂ : Nat} {input : List T} {t₁ t₂ : Array Nat}
    (h₁ : execute (fromRows start eof rows) k (choose table) fuel₁ #[.ref start] input #[] = .ok t₁)
    (h₂ : execute (fromRows start eof rows) k (choose table) fuel₂ #[.ref start] input #[] = .ok t₂) :
    t₁ = t₂ := by
  have c₁ := (certified_execution ok fuel₁ input t₁.toList).mp (by simp [h₁, Except.toOption])
  have c₂ := (certified_execution ok fuel₂ input t₂.toList).mp (by simp [h₂, Except.toOption])
  have chk := (Bool.and_eq_true_iff.mp ok).1
  have eq := trace_unique (closed chk) (disjoint chk) c₁.1 c₂.1
  simpa using congrArg List.toArray eq

theorem execute_outcome_complete (ok : certify start eof rows k f h table)
    (fuel : Nat) (input : List T) :
    (∃ trace, execute (fromRows start eof rows) k (choose table) fuel #[.ref start] input #[] = .ok trace ∧
      Derives (fromRows start eof rows) [.ref start] input trace.toList ∧
      input.length + trace.size ≤ fuel) ∨
    execute (fromRows start eof rows) k (choose table) fuel #[.ref start] input #[] = .error .exhausted ∨
    (execute (fromRows start eof rows) k (choose table) fuel #[.ref start] input #[] = .error .rejected ∧
      ∀ trace, ¬ Derives (fromRows start eof rows) [.ref start] input trace) := by
  cases res : execute (fromRows start eof rows) k (choose table) fuel #[.ref start] input #[] with
  | ok trace =>
    have c := (certified_execution ok fuel input trace.toList).mp (by simp [res, Except.toOption])
    exact Or.inl ⟨trace, rfl, c.1, by simpa using c.2⟩
  | error e =>
    cases e with
    | exhausted => exact Or.inr (Or.inl rfl)
    | rejected => exact Or.inr (Or.inr ⟨rfl, rejection_sound ok res⟩)

end Vesper.GrammarNonMalleability.LL.Certificate

/-! Tab-separated Rust grammar certificates. A terminal and a reference
can share a spelling. Successful empty traces, exhaustion and rejection
are separate cases. Records retain their order and all row indices. -/

namespace Vesper.GrammarNonMalleability.LL.Certificate.Wire

@[match_pattern] def headerTag : String := "grammar"
@[match_pattern] def ruleTag : String := "rule"
@[match_pattern] def firstTag : String := "first"
@[match_pattern] def followTag : String := "follow"
@[match_pattern] def pickTag : String := "pick"
@[match_pattern] def traceTag : String := "trace"
@[match_pattern] def exhaustedTag : String := "exhausted"
@[match_pattern] def rejectedTag : String := "rejected"
def separator : Char := '\t'
def indexSeparator : Char := ','
def terminalTag : Char := 't'
def referenceTag : Char := 'n'

def symbol : String → Option (Symbol String String)
  | text => match text.toList with
    | ch :: value =>
      if ch = terminalTag then some (.terminal (String.ofList value))
      else if ch = referenceTag then some (.ref (String.ofList value))
      else none
    | [] => none

def encodeSymbol : Symbol String String → String
  | .terminal text => String.ofList (terminalTag :: text.toList)
  | .ref text => String.ofList (referenceTag :: text.toList)

theorem symbols_roundtrip (xs : List (Symbol String String)) :
    (xs.map encodeSymbol).mapM symbol = some xs := by
  induction xs with
  | nil => rfl
  | cons x xs ih => cases x <;> simp [encodeSymbol, symbol, List.mapM_cons, ih, terminalTag, referenceTag] <;> decide

def outcome : Except TraceError (Array Nat) → String
  | .error .exhausted => exhaustedTag
  | .error .rejected => rejectedTag
  | .ok trace => String.intercalate (String.singleton indexSeparator) (trace.toList.map toString)

def readIndices (s : String) := ((s.split indexSeparator).toList.map (·.copy)).mapM String.toNat?

def readOutcome (s : String) : Option (Except TraceError (Array Nat)) :=
  if s = "" then some (.ok #[])
  else match readIndices s with
  | some indices => some (.ok indices.toArray)
  | none => match s with
    | exhaustedTag => some (.error .exhausted)
    | rejectedTag => some (.error .rejected)
    | _ => none

theorem indices_roundtrip (xs : List Nat) (nonempty : xs ≠ []) :
    readIndices (String.intercalate (String.singleton indexSeparator) (xs.map toString)) = some xs := by
  have good : ∀ s ∈ xs.map toString, indexSeparator ∉ s.toList := by
    intro s mem comma
    obtain ⟨i, _, rfl⟩ := List.mem_map.mp mem
    rw [Nat.toString_eq_repr] at comma
    have digit := (String.isNat_iff.mp (Nat.isNat_repr i)).2.1 _ comma
    exact (by decide : ¬(indexSeparator.isDigit = true ∨ indexSeparator = '_')) digit
  rw [readIndices, String.toList_split_intercalate good, ite_eq_right (by simpa using nonempty)]
  clear good nonempty
  induction xs with
  | nil => rfl
  | cons x xs ih => simp [List.mapM_cons, ih, Nat.toString_eq_repr]

theorem outcome_roundtrip (x : Except TraceError (Array Nat)) :
    readOutcome (outcome x) = some x := by
  cases x with
  | error e =>
    cases e <;> unfold readOutcome readIndices <;> rw [String.toList_split_char] <;> cbv
  | ok xs =>
    by_cases empty : xs.toList = []
    · have : xs = #[] := by simpa using congrArg List.toArray empty
      rw [this]
      rfl
    have parsed : readIndices (outcome (.ok xs)) = some xs.toList := indices_roundtrip _ empty
    have nonempty : outcome (.ok xs) ≠ "" := by
      intro eq
      rw [eq, show readIndices "" = none by rw [readIndices, String.toList_split_char]; cbv] at parsed
      contradiction
    unfold readOutcome
    rw [ite_eq_right nonempty, parsed]

inductive Record where
  | header (depth : Nat) (start eof : String)
  | rule (name : String) (rhs : List (Symbol String String))
  | first (name : String) (word : List String)
  | follow (name : String) (word : List String)
  | pick (name : String) (index : Nat) (word : List String)
  | trace (fuel : Nat) (expected : Except TraceError (Array Nat)) (tokens : List String)

def fields : Record → List String
  | .header depth start eof => [headerTag, toString depth, start, eof]
  | .rule name rhs => ruleTag :: name :: rhs.map encodeSymbol
  | .first name word => firstTag :: name :: word
  | .follow name word => followTag :: name :: word
  | .pick name index word => pickTag :: name :: toString index :: word
  | .trace fuel expected tokens => traceTag :: toString fuel :: outcome expected :: tokens

def decode : List String → Option Record
  | [headerTag, depth, start, eof] => depth.toNat?.map (fun n => .header n start eof)
  | ruleTag :: name :: cols => (cols.mapM symbol).map (.rule name)
  | firstTag :: name :: word => some (.first name word)
  | followTag :: name :: word => some (.follow name word)
  | pickTag :: name :: index :: word => index.toNat?.map (fun n => .pick name n word)
  | traceTag :: fuel :: expected :: tokens => do
    return .trace (← fuel.toNat?) (← readOutcome expected) tokens
  | _ => none

theorem fields_roundtrip (r : Record) : decode (fields r) = some r := by
  cases r <;> simp only [fields, decode, symbols_roundtrip, Nat.toString_eq_repr, Nat.toNat?_repr, Option.map_some,
    outcome_roundtrip, Option.bind_eq_bind, Option.bind_some,
    headerTag, ruleTag, firstTag, followTag, pickTag, traceTag] <;> rfl

def splitFields (s : String) := (s.split separator).toList.map (·.copy)
def encode (r : Record) := String.intercalate (String.singleton separator) (fields r)

theorem record_exact (r : Record) (valid : ∀ s ∈ fields r, separator ∉ s.toList) :
    decode (splitFields (encode r)) = some r := by
  have nonempty : fields r ≠ [] := by cases r <;> simp [fields]
  rw [splitFields, encode, String.toList_split_intercalate valid, ite_eq_right nonempty, fields_roundtrip]

def newline : Char := '\n'
def carriage : Char := '\r'

def valid (r : Record) : Bool :=
  (fields r).all (fun s => !s.toList.contains separator) &&
    !(encode r).toList.contains newline && !(encode r).toList.contains carriage

def readRecord (s : String) : Option Record := do
  let r ← decode (splitFields s)
  if valid r && encode r == s then some r else none

theorem read_iff (s : String) (r : Record) :
    readRecord s = some r ↔ valid r ∧ encode r = s := by
  constructor
  · unfold readRecord
    simp only [Option.bind_eq_bind, Option.bind_eq_some_iff]
    rintro ⟨x, _, ok⟩
    split at ok
    · rename_i h
      obtain rfl := Option.some.inj ok
      simpa using h
    · contradiction
  · rintro ⟨ok, rfl⟩
    have clean : ∀ s ∈ fields r, separator ∉ s.toList := by
      unfold valid at ok
      simpa using (Bool.and_eq_true_iff.mp (Bool.and_eq_true_iff.mp ok).1).1
    simp [readRecord, record_exact r clean, ok]

def render (rs : List Record) :=
  String.intercalate (String.singleton newline) (rs.map encode ++ [""])

def readRecords (s : String) : Option (List Record) := do
  let lines := (s.split newline).toList.map (·.copy)
  let rs ← lines.dropLast.mapM readRecord
  if render rs == s then some rs else none

theorem rows_iff (rs : List Record) (lines : List String) :
    lines.mapM readRecord = some rs ↔ (∀ r ∈ rs, valid r) ∧ rs.map encode = lines := by
  induction lines generalizing rs with
  | nil =>
    cases rs <;> simp
  | cons hd tl ih =>
    simp only [List.mapM_cons, Option.bind_eq_bind, Option.bind_eq_some_iff, read_iff, ih, Option.pure_def,
      Option.some.injEq]
    cases rs <;> simp <;> grind

theorem file_exact (s : String) (rs : List Record) :
    readRecords s = some rs ↔ (∀ r ∈ rs, valid r) ∧ render rs = s := by
  constructor
  · unfold readRecords
    simp only [Option.bind_eq_bind, Option.bind_eq_some_iff, rows_iff]
    rintro ⟨x, ⟨ok, _⟩, accepted⟩
    split at accepted
    · rename_i h
      obtain rfl := Option.some.inj accepted
      exact ⟨ok, beq_iff_eq.mp h⟩
    · contradiction
  · rintro ⟨ok, rfl⟩
    have clean : ∀ s ∈ rs.map encode ++ [""], newline ∉ s.toList := by
      simp only [List.mem_append, List.mem_map, List.mem_singleton]
      rintro s (⟨r, mem, rfl⟩ | rfl)
      · have h := ok r mem
        unfold valid at h
        simpa using (Bool.and_eq_true_iff.mp (Bool.and_eq_true_iff.mp h).1).2
      · simp
    have read := (rows_iff rs (rs.map encode)).mpr ⟨ok, rfl⟩
    unfold readRecords render
    rw [String.toList_split_intercalate clean]
    simp [read]

theorem same_outcome (a b : Except TraceError (Array Nat)) : outcome a = outcome b ↔ a = b := by
  constructor
  · intro eq
    exact Option.some.inj ((outcome_roundtrip a).symm.trans ((congrArg readOutcome eq).trans (outcome_roundtrip b)))
  · exact congrArg outcome

abbrev Index := Std.HashMap String (Words String)
abbrev Case := Nat × Except TraceError (Array Nat) × List String

structure Data where
  rows : Array (Row String String) := #[]
  first : Index := {}
  follow : Index := {}
  decisions : Decisions String String := {}
  count : Nat := 0
  cases : Array Case := #[]

def put (table : Decisions String String) (name : String) (word : List String) (i : Nat) :=
  table.alter name fun previous => some ((previous.getD {}).insert word i)

def add (d : Data) : Record → Option Data
  | .header .. => none
  | .rule name rhs => some { d with rows := d.rows.push (name, rhs) }
  | .first name word => some { d with first := d.first.insert name (word :: d.first.getD name []) }
  | .follow name word => some { d with follow := d.follow.insert name (word :: d.follow.getD name []) }
  | .pick name i word =>
    if (choose d.decisions name word).isSome then none
    else some { d with decisions := put d.decisions name word i, count := d.count + 1 }
  | .trace fuel expected tokens => some { d with cases := d.cases.push (fuel, expected, tokens) }

def load : List Record → Data → Option Data
  | [], d => some d
  | x :: xs, d => match add d x with
    | none => none
    | some next => load xs next

theorem put_eq (table : Decisions String String) (n : String) (w : List String) (i : Nat)
    (name : String) (word : List String) :
    choose (put table n w i) name word =
      if n = name ∧ w = word then some i else choose table name word := by
  by_cases label : n = name
  · subst name
    by_cases key : w = word
    · subst word
      simp [choose, put]
    · cases h : table[n]? <;> simp [choose, put, key, h, Std.HashMap.getElem?_insert]
  · simp [choose, put, label, Std.HashMap.getElem?_alter]

theorem add_choice {d e : Data} {r : Record} (ok : add d r = some e) (name : String)
    (word : List String) (i : Nat) :
    choose e.decisions name word = some i ↔
      r = .pick name i word ∨ choose d.decisions name word = some i := by
  cases r with
  | header => contradiction
  | pick n j w =>
    simp only [add] at ok
    split at ok
    · contradiction
    · rename_i free
      obtain rfl := Option.some.inj ok
      simp only [put_eq, Record.pick.injEq]
      split
      · rename_i same
        obtain ⟨rfl, rfl⟩ := same
        simp at free
        simp [free]
      · grind
  | _ =>
    simp only [add, Option.some.injEq] at ok
    subst e
    simp

def asRule : Record → Option (Row String String)
  | .rule n rhs => some (n, rhs)
  | _ => none

def asCase : Record → Option Case
  | .trace fuel expected tokens => some (fuel, expected, tokens)
  | _ => none

def facts (index : Index) : Facts String String := fun name => index.getD name []

theorem add_rows {d e : Data} {r : Record} (ok : add d r = some e) :
    e.rows.toList = d.rows.toList ++ (asRule r).toList ∧
    e.cases.toList = d.cases.toList ++ (asCase r).toList := by
  cases r <;> simp only [add] at ok
  all_goals try split at ok
  all_goals first | contradiction | obtain rfl := Option.some.inj ok; simp [asRule, asCase]

theorem add_facts {d e : Data} {r : Record} (ok : add d r = some e) (n : String)
    (w : List String) :
    (w ∈ facts e.first n ↔ r = .first n w ∨ w ∈ facts d.first n) ∧
    (w ∈ facts e.follow n ↔ r = .follow n w ∨ w ∈ facts d.follow n) := by
  have inserted (index : Index) (name : String) (word : List String) :
      w ∈ facts (index.insert name (word :: index.getD name [])) n ↔
        name = n ∧ word = w ∨ w ∈ facts index n := by
    by_cases same : name = n
    · subst name
      simp [facts, eq_comm]
    · simp [facts, same, Std.HashMap.getD_eq_getD_getElem?, Std.HashMap.getElem?_insert]
  cases r <;> simp only [add] at ok
  all_goals try split at ok
  all_goals first | contradiction | obtain rfl := Option.some.inj ok; simp [inserted]

theorem loaded {d e : Data} {rs : List Record} (ok : load rs d = some e) :
    e.rows.toList = d.rows.toList ++ rs.filterMap asRule ∧
    e.cases.toList = d.cases.toList ++ rs.filterMap asCase ∧
    ∀ n w,
      (w ∈ facts e.first n ↔ .first n w ∈ rs ∨ w ∈ facts d.first n) ∧
      (w ∈ facts e.follow n ↔ .follow n w ∈ rs ∨ w ∈ facts d.follow n) ∧
      ∀ i, choose e.decisions n w = some i ↔ .pick n i w ∈ rs ∨ choose d.decisions n w = some i := by
  induction rs generalizing d with
  | nil =>
    simp only [load, Option.some.injEq] at ok
    subst e
    simp
  | cons r rs ih =>
    cases step : add d r with
    | none => simp [load, step] at ok
    | some next =>
      simp only [load, step] at ok
      obtain ⟨rows, casesEq, table⟩ := ih ok
      obtain ⟨first, second⟩ := add_rows step
      refine ⟨?_, ?_, ?_⟩
      · cases choice : asRule r <;> simp [rows, first, choice]
      · cases choice : asCase r <;> simp [casesEq, second, choice]
      intro n w
      obtain ⟨a, b, c⟩ := table n w
      obtain ⟨i, j⟩ := add_facts step n w
      simp only [a, b, i, j, c, add_choice step, List.mem_cons]
      grind

def replayCase (start eof : String) (k : Nat) (d : Data) (test : Case) : Bool :=
  let g := fromRows start eof d.rows.toList
  let result := execute g k (choose d.decisions) test.1 #[.ref start] test.2.2 #[]
  outcome result == outcome test.2.1

def validates (start eof : String) (k : Nat) (d : Data) : Bool :=
  certify start eof d.rows.toList k (facts d.first) (facts d.follow) d.decisions &&
    d.cases.all (replayCase start eof k d)

/-- The same fields parsed by the replay command give the checker its
rules in production order. Decision entries denote exactly the predicted
words. The trace property covers every input and budget, including words
absent from the differential test rows. -/
theorem accepted {text start eof : String} {k : Nat} {body : List Record} {d : Data}
    (read : readRecords text = some (.header k start eof :: body))
    (ok : load body {} = some d) (checked : validates start eof k d) :
    let g := fromRows start eof (body.filterMap asRule)
    render (.header k start eof :: body) = text ∧
    d.rows.toList = body.filterMap asRule ∧
    (∀ n w,
      (w ∈ facts d.first n ↔ .first n w ∈ body) ∧
      (w ∈ facts d.follow n ↔ .follow n w ∈ body) ∧
      ∀ i, .pick n i w ∈ body ↔ ∃ rhs, (g.rules n)[i]? = some rhs ∧
        predict k (denotes (facts d.first)) (denotes (facts d.follow)) n rhs w) ∧
    (∀ fuel expected input, .trace fuel expected input ∈ body →
      execute g k (choose d.decisions) fuel #[.ref start] input #[] = expected) ∧
    (∀ fuel input trace,
      (execute g k (choose d.decisions) fuel #[.ref start] input #[]).toOption = some trace.toArray ↔
        Derives g [.ref start] input trace ∧ input.length + trace.length ≤ fuel) := by
  intro g
  obtain ⟨rows, casesEq, table⟩ := loaded ok
  change d.rows.toList = [] ++ body.filterMap asRule at rows
  rw [List.nil_append] at rows
  obtain ⟨cert, tests⟩ := Bool.and_eq_true_iff.mp checked
  refine ⟨((file_exact ..).mp read).2, rows, ?_, ?_, ?_⟩
  · intro n w
    obtain ⟨a, b, choices⟩ := table n w
    refine ⟨?_, ?_, ?_⟩
    · simpa [facts] using a
    · simpa [facts] using b
    intro i
    have choice : choose d.decisions n w = some i ↔ .pick n i w ∈ body := by
      simpa [choose] using choices i
    unfold g
    rw [← rows, ← choice, decision_iff cert]
  · intro fuel expected input mem
    have hit : (fuel, expected, input) ∈ d.cases := by
      rw [← Array.mem_toList_iff, casesEq]
      exact List.mem_append_right _ (List.mem_filterMap.mpr ⟨_, mem, rfl⟩)
    obtain ⟨index, lt, eq⟩ := Array.mem_iff_getElem.mp hit
    have tested := Array.all_eq_true.mp tests index lt
    rw [eq] at tested
    have same := beq_iff_eq.mp tested
    unfold g
    rw [← rows]
    exact (same_outcome ..).mp same
  · unfold g
    rw [← rows]
    exact certified_execution cert

end Vesper.GrammarNonMalleability.LL.Certificate.Wire

namespace Vesper.GrammarNonMalleability.LL.Certificate.Casts

inductive Op where
  | wrap
  | checked
  | saturating

def operations : List Op := [.wrap, .checked, .saturating]
def tail := "CastTail"
def intKind := "IntKind"
def width : Nat := 2

def spelling : Op → String
  | .wrap => "as%"
  | .checked => "as?"
  | .saturating => "as|"

/-- Indices count the widening alternative at the start of CastTail. -/
def index : Op → Nat
  | .wrap => 1
  | .checked => 2
  | .saturating => 3

def targets := ["u8", "u16", "u32", "u64", "u128", "usize",
  "i8", "i16", "i32", "i64", "i128", "isize"]

def production (op : Op) : List (Symbol String String) :=
  [.terminal (spelling op), .ref intKind, .ref tail]

def accepts (table : Decisions String String) (op : Op) : Bool :=
  match table[tail]? with
  | none => false
  | some row =>
    targets.all (fun t => row[[spelling op, t]]? == some (index op)) &&
    row.toList.all fun (word, _) =>
      match word with
      | [head, t] => head != spelling op || targets.contains t
      | _ => true

def checks (g : Grammar String String) (table : Decisions String String) : Bool :=
  operations.all fun op =>
    ((g.rules tail)[index op]?).map (List.map Wire.encodeSymbol) ==
      some ((production op).map Wire.encodeSymbol) && accepts table op

theorem cast_choices (g : Grammar String String) (table : Decisions String String)
    (ok : checks g table) (op : Op) (target : String) :
    (g.rules tail)[index op]? = some (production op) ∧
    choose table tail [spelling op, target] =
      if target ∈ targets then some (index op) else none := by
  have listed : op ∈ operations := by cases op <;> simp [operations]
  obtain ⟨rows, choices⟩ := Bool.and_eq_true_iff.mp (List.all_eq_true.mp ok op listed)
  constructor
  · cases eq : (g.rules tail)[index op]? with
    | none => simp [eq] at rows
    | some body =>
      have same : body.map Wire.encodeSymbol = (production op).map Wire.encodeSymbol := by
        simpa [eq] using rows
      have back := congrArg (fun xs => xs.mapM Wire.symbol) same
      simpa only [Wire.symbols_roundtrip] using back
  · cases outer : table[tail]? with
    | none => simp [accepts, outer] at choices
    | some row =>
      simp only [accepts, outer, Bool.and_eq_true] at choices
      simp only [choose, outer, Option.bind_some, Option.bind_eq_bind]
      by_cases valid : target ∈ targets
      · simpa [valid] using List.all_eq_true.mp choices.1 target valid
      · rw [ite_eq_right valid]
        cases inner : row[[spelling op, target]]? with
        | none => rfl
        | some i =>
          have mem := List.all_eq_true.mp choices.2 ([spelling op, target], i)
            (Std.HashMap.mem_toList_iff_getElem?_eq_some.mpr inner)
          simp [valid] at mem

theorem cast_prediction (start eof : String) (rows : List (Row String String))
    (f h : Facts String String) (table : Decisions String String)
    (certified : certify start eof rows width f h table)
    (ok : checks (fromRows start eof rows) table) (op : Op) (target : String) (i : Nat) :
    (∃ rhs, ((fromRows start eof rows).rules tail)[i]? = some rhs ∧
      predict width (denotes f) (denotes h) tail rhs [spelling op, target]) ↔
    target ∈ targets ∧ i = index op := by
  rw [← decision_iff certified, (cast_choices _ table ok op target).2]
  by_cases mem : target ∈ targets <;> simp [mem, eq_comm]

theorem cast_execution (g : Grammar String String) (table : Decisions String String)
    (ok : checks g table) (op : Op) (target : String) (rest : List String)
    (stack : Array (Symbol String String)) (trace : Array Nat) (n : Nat) :
    let input := spelling op :: target :: rest
    execute g width (choose table) (n + 1) (stack.push (.ref tail)) input trace =
      if target ∈ targets then
        execute g width (choose table) n (stack ++ (production op).reverse.toArray)
          input (trace.push (index op))
      else .error .rejected := by
  intro input
  obtain ⟨rhs, selected⟩ := cast_choices g table ok op target
  have look : lookahead width g.eof input = [spelling op, target] := by
    rw [prefix_eq]; rfl
  rw [execute]
  simp only [Array.back?_push, look, selected]
  by_cases included : target ∈ targets <;> simp [included, rhs]

end Vesper.GrammarNonMalleability.LL.Certificate.Casts

namespace Vesper.GrammarNonMalleability.LL.Certificate.PassModes

inductive Mode where
  | inMode
  | inoutMode
  | outMode
  | sinkMode
  | escrowMode
  deriving DecidableEq

def modes : List Mode := [.inMode, .inoutMode, .outMode, .sinkMode, .escrowMode]
def nonterminal : String := "PassMode"
def sampleFollow : String := "LowerIdent"
def width : Nat := 2

def spelling : Mode → String
  | .inMode => "in"
  | .inoutMode => "inout"
  | .outMode => "out"
  | .sinkMode => "sink"
  | .escrowMode => "escrow"

def index : Mode → Nat
  | .inMode => 0
  | .inoutMode => 1
  | .outMode => 2
  | .sinkMode => 3
  | .escrowMode => 4

def spellings : List String := modes.map spelling

def production (m : Mode) : List (Symbol String String) :=
  [.terminal (spelling m)]

def accepts (table : Decisions String String) (m : Mode) : Bool :=
  match table[nonterminal]? with
  | none => false
  | some row =>
    row[[spelling m, sampleFollow]]? == some (index m) &&
    row.toList.all fun (word, i) =>
      match word with
      | [head, _] => (head != spelling m || i == index m) && spellings.contains head
      | _ => false

def checks (g : Grammar String String) (table : Decisions String String) : Bool :=
  modes.all fun m =>
    ((g.rules nonterminal)[index m]?).map (List.map Wire.encodeSymbol) ==
      some ((production m).map Wire.encodeSymbol) && accepts table m

theorem mode_choices (g : Grammar String String) (table : Decisions String String)
    (ok : checks g table) (m : Mode) (next : String) :
    (g.rules nonterminal)[index m]? = some (production m) ∧
    choose table nonterminal [spelling m, sampleFollow] = some (index m) ∧
    (∀ i, choose table nonterminal [spelling m, next] = some i → i = index m) ∧
    (∀ head, head ∉ spellings → choose table nonterminal [head, next] = none) := by
  have listed : m ∈ modes := by cases m <;> simp [modes]
  obtain ⟨rows, choices⟩ := Bool.and_eq_true_iff.mp (List.all_eq_true.mp ok m listed)
  refine ⟨?_, ?_, ?_, ?_⟩
  · cases eq : (g.rules nonterminal)[index m]? with
    | none => simp [eq] at rows
    | some body =>
      have same : body.map Wire.encodeSymbol = (production m).map Wire.encodeSymbol := by
        simpa [eq] using rows
      have back := congrArg (fun xs => xs.mapM Wire.symbol) same
      simpa only [Wire.symbols_roundtrip] using back
  · cases outer : table[nonterminal]? with
    | none => simp [accepts, outer] at choices
    | some row =>
      simp only [accepts, outer, Bool.and_eq_true] at choices
      simpa [choose, outer] using choices.1
  · intro i hit
    cases outer : table[nonterminal]? with
    | none => simp [choose, outer] at hit
    | some row =>
      simp only [accepts, outer, Bool.and_eq_true] at choices
      have inner : row[[spelling m, next]]? = some i := by simpa [choose, outer] using hit
      have mem := List.all_eq_true.mp choices.2 ([spelling m, next], i)
        (Std.HashMap.mem_toList_iff_getElem?_eq_some.mpr inner)
      simp at mem
      exact mem.1
  · intro head notMode
    cases outer : table[nonterminal]? with
    | none => simp [choose, outer]
    | some row =>
      simp only [accepts, outer, Bool.and_eq_true] at choices
      simp only [choose, outer, Option.bind_some, Option.bind_eq_bind]
      cases inner : row[[head, next]]? with
      | none => rfl
      | some i =>
        have mem := List.all_eq_true.mp choices.2 ([head, next], i)
          (Std.HashMap.mem_toList_iff_getElem?_eq_some.mpr inner)
        simp [notMode] at mem

theorem mode_prediction (start eof : String) (rows : List (Row String String))
    (f h : Facts String String) (table : Decisions String String)
    (certified : certify start eof rows width f h table)
    (ok : checks (fromRows start eof rows) table) (m : Mode) (i : Nat) :
    (∃ rhs, ((fromRows start eof rows).rules nonterminal)[i]? = some rhs ∧
      predict width (denotes f) (denotes h) nonterminal rhs [spelling m, sampleFollow]) ↔
    i = index m := by
  rw [← decision_iff certified, (mode_choices _ table ok m sampleFollow).2.1]
  simp [eq_comm]

theorem mode_execution (g : Grammar String String) (table : Decisions String String)
    (ok : checks g table) (m : Mode) (next : String) (rest : List String)
    (stack : Array (Symbol String String)) (trace : Array Nat) (n : Nat)
    (pred : choose table nonterminal [spelling m, next] = some (index m)) :
    let input := spelling m :: next :: rest
    execute g width (choose table) (n + 1) (stack.push (.ref nonterminal)) input trace =
      execute g width (choose table) n (stack ++ (production m).reverse.toArray)
        input (trace.push (index m)) := by
  intro input
  have rhs := (mode_choices g table ok m next).1
  have look : lookahead width g.eof input = [spelling m, next] := by
    rw [prefix_eq]; rfl
  rw [execute]
  simp only [Array.back?_push, Array.pop_push, look, pred, rhs]

end Vesper.GrammarNonMalleability.LL.Certificate.PassModes

namespace Vesper.GrammarNonMalleability.LL.Certificate.Brackets

def nonterminal : String := "BracketPostfixTail"
def width : Nat := 2
def checkedIndex : Nat := 0
def effIndex : Nat := 1
def atIndex : Nat := 2
def primIndex : Nat := 3
def checkedStarters : List String := ["IntLit", "LowerIdent"]
def argDelims : List String := [",", "]"]
def wireNames : List String := ["u16le", "u32le", "u64le", "u16be", "u32be", "u64be"]
def floatNames : List String := ["f32", "f64"]

def checkedProduction : List (Symbol String String) :=
  [.terminal "?", .ref "Expr", .terminal "]"]

def primProduction : List (Symbol String String) :=
  [.ref "PrimType", .ref "GenericCallTail"]

def acceptsRow (table : Decisions String String) : Bool :=
  match table[nonterminal]? with
  | none => false
  | some row =>
    checkedStarters.all (fun next => row[["?", next]]? == some checkedIndex) &&
    wireNames.all (fun w => argDelims.all fun d => row[[w, d]]? == some primIndex) &&
    floatNames.all (fun fl => argDelims.all fun d => row[[fl, d]]? == some primIndex) &&
    row.toList.all fun (word, i) =>
      match word with
      | [head, _] =>
        if head == "?" then i == checkedIndex
        else !wireNames.contains head || i == primIndex
      | _ => true

def checks (g : Grammar String String) (table : Decisions String String) : Bool :=
  ((g.rules nonterminal)[checkedIndex]?).map (List.map Wire.encodeSymbol) ==
    some (checkedProduction.map Wire.encodeSymbol) &&
  ((g.rules nonterminal)[primIndex]?).map (List.map Wire.encodeSymbol) ==
    some (primProduction.map Wire.encodeSymbol) &&
  acceptsRow table

private theorem rule_eq_of_encoded {g : Grammar String String} {idx : Nat}
    {expected : List (Symbol String String)}
    (h : (((g.rules nonterminal)[idx]?).map (List.map Wire.encodeSymbol) ==
      some (expected.map Wire.encodeSymbol)) = true) :
    (g.rules nonterminal)[idx]? = some expected := by
  cases eq : (g.rules nonterminal)[idx]? with
  | none => simp [eq] at h
  | some body =>
    have same : body.map Wire.encodeSymbol = expected.map Wire.encodeSymbol := by
      simpa [eq] using h
    have back := congrArg (fun xs => xs.mapM Wire.symbol) same
    simpa only [Wire.symbols_roundtrip] using back

theorem checked_index_choice (g : Grammar String String) (table : Decisions String String)
    (ok : checks g table) :
    (g.rules nonterminal)[checkedIndex]? = some checkedProduction ∧
    (∀ next, next ∈ checkedStarters → choose table nonterminal ["?", next] = some checkedIndex) ∧
    (∀ next i, choose table nonterminal ["?", next] = some i → i = checkedIndex) := by
  simp only [checks, Bool.and_eq_true] at ok
  refine ⟨rule_eq_of_encoded ok.1.1, ?_, ?_⟩
  · intro next hmem
    cases outer : table[nonterminal]? with
    | none => simp [acceptsRow, outer] at ok
    | some row =>
      simp only [acceptsRow, outer, Bool.and_eq_true] at ok
      simpa [choose, outer] using List.all_eq_true.mp ok.2.1.1.1 next hmem
  · intro next i hit
    cases outer : table[nonterminal]? with
    | none => simp [choose, outer] at hit
    | some row =>
      simp only [acceptsRow, outer, Bool.and_eq_true] at ok
      have inner : row[["?", next]]? = some i := by simpa [choose, outer] using hit
      have mem := List.all_eq_true.mp ok.2.2 (["?", next], i)
        (Std.HashMap.mem_toList_iff_getElem?_eq_some.mpr inner)
      simpa using mem

theorem wire_choices (g : Grammar String String) (table : Decisions String String)
    (ok : checks g table) :
    (g.rules nonterminal)[primIndex]? = some primProduction ∧
    (∀ w, w ∈ wireNames → ∀ d, d ∈ argDelims → choose table nonterminal [w, d] = some primIndex) ∧
    (∀ w next i, w ∈ wireNames → choose table nonterminal [w, next] = some i → i = primIndex) := by
  simp only [checks, Bool.and_eq_true] at ok
  refine ⟨rule_eq_of_encoded ok.1.2, ?_, ?_⟩
  · intro w hw d hd
    cases outer : table[nonterminal]? with
    | none => simp [acceptsRow, outer] at ok
    | some row =>
      simp only [acceptsRow, outer, Bool.and_eq_true] at ok
      have hrow := List.all_eq_true.mp ok.2.1.1.2 w hw
      simpa [choose, outer] using List.all_eq_true.mp hrow d hd
  · intro w next i hw hit
    cases outer : table[nonterminal]? with
    | none => simp [choose, outer] at hit
    | some row =>
      simp only [acceptsRow, outer, Bool.and_eq_true] at ok
      have inner : row[[w, next]]? = some i := by simpa [choose, outer] using hit
      have mem := List.all_eq_true.mp ok.2.2 ([w, next], i)
        (Std.HashMap.mem_toList_iff_getElem?_eq_some.mpr inner)
      have hne : w ≠ "?" := by
        intro heq
        subst heq
        simp [wireNames] at hw
      simp [hne, hw] at mem
      exact mem

theorem float_choices (g : Grammar String String) (table : Decisions String String)
    (ok : checks g table) :
    (g.rules nonterminal)[primIndex]? = some primProduction ∧
    (∀ fl, fl ∈ floatNames → ∀ d, d ∈ argDelims → choose table nonterminal [fl, d] = some primIndex) := by
  simp only [checks, Bool.and_eq_true] at ok
  refine ⟨rule_eq_of_encoded ok.1.2, ?_⟩
  intro fl hfl d hd
  cases outer : table[nonterminal]? with
  | none => simp [acceptsRow, outer] at ok
  | some row =>
    simp only [acceptsRow, outer, Bool.and_eq_true] at ok
    have hrow := List.all_eq_true.mp ok.2.1.2 fl hfl
    simpa [choose, outer] using List.all_eq_true.mp hrow d hd

theorem bracket_execution (g : Grammar String String) (table : Decisions String String)
    (ok : checks g table) (head next : String) (rest : List String)
    (stack : Array (Symbol String String)) (trace : Array Nat) (n : Nat) :
    let input := head :: next :: rest
    (head = "?" → next ∈ checkedStarters →
      execute g width (choose table) (n + 1) (stack.push (.ref nonterminal)) input trace =
        execute g width (choose table) n (stack ++ checkedProduction.reverse.toArray)
          input (trace.push checkedIndex)) ∧
    ((head ∈ wireNames ∨ head ∈ floatNames) → next ∈ argDelims →
      execute g width (choose table) (n + 1) (stack.push (.ref nonterminal)) input trace =
        execute g width (choose table) n (stack ++ primProduction.reverse.toArray)
          input (trace.push primIndex)) := by
  intro input
  have look : lookahead width g.eof input = [head, next] := by
    rw [prefix_eq]; rfl
  constructor
  · rintro rfl hnext
    obtain ⟨rhs, picked, _⟩ := checked_index_choice g table ok
    rw [execute]
    simp only [Array.back?_push, Array.pop_push, look, picked next hnext, rhs]
  · intro hhead hdelim
    have rhs : (g.rules nonterminal)[primIndex]? = some primProduction :=
      (wire_choices g table ok).1
    have sel : choose table nonterminal [head, next] = some primIndex := by
      rcases hhead with hw | hfl
      · exact (wire_choices g table ok).2.1 head hw next hdelim
      · exact (float_choices g table ok).2 head hfl next hdelim
    rw [execute]
    simp only [Array.back?_push, Array.pop_push, look, sel, rhs]

end Vesper.GrammarNonMalleability.LL.Certificate.Brackets

namespace Vesper.GrammarNonMalleability.LL.Certificate.Contextual

variable {Raw T N : Type} [DecidableEq T] [Hashable T] [DecidableEq N] [Hashable N]
variable {start : N} {eof : T} {rows : List (Row T N)} {k : Nat}
variable {f h : Facts T N} {table : Decisions T N}

/-- Deterministic contextual classification: tokens flagged by `isContextual`
are mapped to their keyword terminal only when the local lookahead predicate
`keywordPred` holds, and otherwise to the shared identifier terminal `asIdent`. -/
def classify (isContextual : Raw → Bool) (keywordPred : Raw → List Raw → Bool)
    (asKeyword : Raw → T) (asIdent : T) (asPlain : Raw → T) : List Raw → List T
  | [] => []
  | r :: rest =>
    (if isContextual r then
      if keywordPred r rest then asKeyword r else asIdent
     else asPlain r) ::
      classify isContextual keywordPred asKeyword asIdent asPlain rest

theorem contextual_unique_trace (ok : certify start eof rows k f h table)
    (mapRaw : List Raw → List T) {r₁ r₂ : List Raw} {fuel₁ fuel₂ : Nat} {t₁ t₂ : Array Nat}
    (same : mapRaw r₁ = mapRaw r₂)
    (h₁ : execute (fromRows start eof rows) k (choose table) fuel₁ #[.ref start] (mapRaw r₁) #[] = .ok t₁)
    (h₂ : execute (fromRows start eof rows) k (choose table) fuel₂ #[.ref start] (mapRaw r₂) #[] = .ok t₂) :
    t₁ = t₂ := by
  rw [same] at h₁
  exact execute_trace_unique ok h₁ h₂

theorem contextual_disjoint_keywords (ok : certify start eof rows k f h table)
    (isContextual : Raw → Bool) (keywordPred : Raw → List Raw → Bool)
    (asKeyword : Raw → T) (asIdent : T) (asPlain : Raw → T)
    {r₁ r₂ : Raw} {rest : List Raw}
    (c₁ : isContextual r₁ = true) (c₂ : isContextual r₂ = true)
    (nk₁ : keywordPred r₁ rest = false) (nk₂ : keywordPred r₂ rest = false) :
    let mapRaw := classify isContextual keywordPred asKeyword asIdent asPlain
    mapRaw (r₁ :: rest) = mapRaw (r₂ :: rest) ∧
    (∀ fuel₁ fuel₂ t₁ t₂,
      execute (fromRows start eof rows) k (choose table) fuel₁ #[.ref start] (mapRaw (r₁ :: rest)) #[] = .ok t₁ →
      execute (fromRows start eof rows) k (choose table) fuel₂ #[.ref start] (mapRaw (r₂ :: rest)) #[] = .ok t₂ →
      t₁ = t₂) ∧
    ∀ trace, Derives (fromRows start eof rows) [.ref start] (mapRaw (r₁ :: rest)) trace ↔
      Derives (fromRows start eof rows) [.ref start] (mapRaw (r₂ :: rest)) trace := by
  intro mapRaw
  have eq : mapRaw (r₁ :: rest) = mapRaw (r₂ :: rest) := by
    simp [mapRaw, classify, c₁, c₂, nk₁, nk₂]
  refine ⟨eq, fun _ _ _ _ h₁ h₂ => contextual_unique_trace ok mapRaw eq h₁ h₂, fun trace => by rw [eq]⟩

end Vesper.GrammarNonMalleability.LL.Certificate.Contextual

namespace Vesper.GrammarNonMalleability.LL.Certificate.Recovery

/-- Panic-mode synchronization: drop tokens until reaching an anchor token or EOF. -/
def syncTo {T : Type} [DecidableEq T] (anchors : List T) : List T → List T
  | [] => []
  | tok :: rest => if tok ∈ anchors then tok :: rest else syncTo anchors rest

theorem syncTo_length_le {T : Type} [DecidableEq T] (anchors : List T) (input : List T) :
    (syncTo anchors input).length ≤ input.length := by
  induction input with
  | nil => simp [syncTo]
  | cons tok rest ih =>
    unfold syncTo
    split
    · exact Nat.le_refl _
    · exact Nat.le_trans ih (Nat.le_succ _)

theorem syncTo_head_anchor {T : Type} [DecidableEq T] (anchors : List T)
    {input : List T} {tok : T} {rest : List T}
    (h : syncTo anchors input = tok :: rest) : tok ∈ anchors := by
  induction input with
  | nil => simp [syncTo] at h
  | cons head tail ih =>
    unfold syncTo at h
    split at h
    · rename_i mem
      obtain ⟨rfl, rfl⟩ := List.cons.inj h
      exact mem
    · exact ih h

structure Result where
  outcome : Except TraceError (Array Nat)
  sites : Nat
  deriving Repr

def recoverLoop {T N : Type} [DecidableEq T]
    (g : Grammar T N) (k : Nat) (pick : Selector T N)
    (anchors : List T) (fuel : Nat) :
    Nat → List T → Nat → Result
  | 0, input, sites =>
    { outcome := execute g k pick fuel #[.ref g.start] input #[], sites := sites }
  | step + 1, input, sites =>
    match execute g k pick fuel #[.ref g.start] input #[] with
    | .ok trace => { outcome := .ok trace, sites := sites }
    | .error .exhausted => { outcome := .error .exhausted, sites := sites }
    | .error .rejected =>
      match input with
      | [] => { outcome := .error .rejected, sites := sites + 1 }
      | _ :: rest =>
        recoverLoop g k pick anchors fuel step (syncTo anchors rest) (sites + 1)

def recoverExecute {T N : Type} [DecidableEq T]
    (g : Grammar T N) (k : Nat) (pick : Selector T N)
    (anchors : List T) (fuel : Nat) (input : List T) : Result :=
  recoverLoop g k pick anchors fuel (input.length + 1) input 0

theorem recovery_preserves_valid {T N : Type} [DecidableEq T] [Hashable T] [DecidableEq N] [Hashable N]
    {start : N} {eof : T} {rows : List (Row T N)} {k : Nat}
    {f h : Facts T N} {table : Decisions T N}
    (ok : certify start eof rows k f h table)
    (anchors : List T) {fuel : Nat} {input : List T} {trace : List Nat}
    (d : Derives (fromRows start eof rows) [.ref start] input trace)
    (bound : input.length + trace.length ≤ fuel) :
    recoverExecute (fromRows start eof rows) k (choose table) anchors fuel input =
      { outcome := .ok trace.toArray, sites := 0 } := by
  have good := (certified_execution ok fuel input trace).mpr ⟨d, bound⟩
  cases exec : execute (fromRows start eof rows) k (choose table) fuel #[.ref start] input #[] with
  | error e => simp [exec, Except.toOption] at good
  | ok out =>
    have eq : out = trace.toArray := by simpa [exec, Except.toOption] using good
    subst eq
    unfold recoverExecute recoverLoop
    have hstart : (fromRows start eof rows).start = start := rfl
    rw [hstart, exec]

private theorem recoverLoop_terminates_aux {T N : Type} [DecidableEq T]
    (g : Grammar T N) (k : Nat) (pick : Selector T N)
    (anchors : List T) (fuel : Nat) :
    ∀ (n : Nat) (input : List T) (sites extra : Nat),
      input.length ≤ n →
      (recoverLoop g k pick anchors fuel (n + 1) input sites).sites ≤ sites + input.length + 1 ∧
      recoverLoop g k pick anchors fuel (n + 1 + extra) input sites =
        recoverLoop g k pick anchors fuel (n + 1) input sites := by
  intro n
  induction n with
  | zero =>
    intro input sites extra hlen
    have hempty : input = [] := List.eq_nil_of_length_eq_zero (Nat.le_zero.mp hlen)
    subst hempty
    rw [show 0 + 1 + extra = extra + 1 by omega]
    unfold recoverLoop
    cases hex : execute g k pick fuel #[.ref g.start] [] #[] with
    | ok trace => exact ⟨by dsimp; omega, rfl⟩
    | error e =>
      cases e with
      | exhausted => exact ⟨by dsimp; omega, rfl⟩
      | rejected => exact ⟨by dsimp; omega, rfl⟩
  | succ m ih =>
    intro input sites extra hlen
    rw [show m + 1 + 1 + extra = (m + 1 + extra) + 1 by omega]
    unfold recoverLoop
    cases hex : execute g k pick fuel #[.ref g.start] input #[] with
    | ok trace =>
      exact ⟨by dsimp; omega, rfl⟩
    | error e =>
      cases e with
      | exhausted =>
        exact ⟨by dsimp; omega, rfl⟩
      | rejected =>
        cases input with
        | nil =>
          exact ⟨by dsimp; omega, rfl⟩
        | cons tok rest =>
          have hsync : (syncTo anchors rest).length ≤ m := by
            have h1 := syncTo_length_le anchors rest
            simp only [List.length_cons] at hlen
            omega
          obtain ⟨hbound, hstab⟩ := ih (syncTo anchors rest) (sites + 1) extra hsync
          refine ⟨?_, hstab⟩
          have h1 := syncTo_length_le anchors rest
          simp only [List.length_cons]
          omega

theorem recovery_terminates {T N : Type} [DecidableEq T]
    (g : Grammar T N) (k : Nat) (pick : Selector T N)
    (anchors : List T) (fuel : Nat) (input : List T) :
    (recoverExecute g k pick anchors fuel input).sites ≤ input.length + 1 ∧
    ∀ extra, recoverLoop g k pick anchors fuel (input.length + 1 + extra) input 0 =
      recoverExecute g k pick anchors fuel input := by
  refine ⟨?_, ?_⟩
  · have h := (recoverLoop_terminates_aux g k pick anchors fuel input.length input 0 0 (Nat.le_refl _)).1
    simpa [recoverExecute] using h
  · intro extra
    exact (recoverLoop_terminates_aux g k pick anchors fuel input.length input 0 extra (Nat.le_refl _)).2

end Vesper.GrammarNonMalleability.LL.Certificate.Recovery
