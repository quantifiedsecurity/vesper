namespace Lookup.Vesper.InternerProof
open LookupEquations Vesper.GrammarNonMalleability.LL.Certificate

def castKind : Casts.Op → UInt8
  | .wrap => k_cast_wrap
  | .checked => k_cast_check
  | .saturating => k_cast_saturating

def asciiA : UInt8 := 97
def asciiS : UInt8 := 115
def asciiPercent : UInt8 := 37
def asciiPipe : UInt8 := 124
def lowerRoute : UInt8 := 3
def castWidth : UInt64 := 3

def castBytes (a s c : UInt8) : Option Casts.Op :=
  if a = asciiA ∧ s = asciiS then
    if c = asciiPipe then some .saturating
    else if c = asciiPercent then some .wrap
    else if c = asciiQuestion then some .checked
    else none
  else none

def castChoice (op : Option Casts.Op) (p : UInt64) (v : UInt8 × UInt64) :=
  match op with
  | none => v
  | some k => (castKind k, p + castWidth)

theorem cast_factor (line : UInt64 → UInt64) (b : Array UInt8) (p : UInt64)
    (v : UInt8 × UInt64) (x h : UInt64) :
    let op := castBytes (byte_of x 0) (byte_of x 1) (byte_of x 2)
    castIR line b p v x h =
      shebangIR line b p (if scan_route p x (byte_info x) h = lowerRoute then
        castChoice op p v else v) x h := by
  dsimp only [castIR, shebangIR, lowerRoute]
  generalize scan_route p x (byte_info x) h = route
  simp only [beq_iff_eq]
  by_cases hit : route = 3
  · subst route
    generalize byte_of x 0 = a
    generalize byte_of x 1 = s
    generalize byte_of x 2 = c
    by_cases aa : a = 97
    · by_cases ss : s = 115
      · by_cases sat : c = 124
        · subst a s c; rfl
        by_cases wrap : c = 37
        · subst a s c; rfl
        by_cases check : c = 63
        · subst a s c; rfl
        simp [aa, ss, sat, wrap, check, castChoice, castBytes, asciiA, asciiS, asciiPercent,
          asciiQuestion, asciiPipe]
      · simp [aa, ss, castChoice, castBytes, asciiA, asciiS]
    · simp [aa, castChoice, castBytes, asciiA]
  · simp [hit]

def castAt (b : Array UInt8) (p : UInt64) :=
  castBytes (b[p.toNat]?.getD 0) (b[p.toNat+1]?.getD 0) (b[p.toNat+2]?.getD 0)

theorem cast_letters (a s c : UInt8) (op : Casts.Op) :
    castBytes a s c = some op ↔
      (Casts.spelling op).toUTF8.data = #[a,s,c] := by
  let last : Casts.Op → UInt8 := fun k =>
    match k with
    | .wrap => asciiPercent
    | .checked => asciiQuestion
    | .saturating => asciiPipe
  have spelling : (Casts.spelling op).toUTF8.data = #[asciiA, asciiS, last op] := by
    cases op <;> rfl
  rw [spelling]
  change castBytes a s c = some op ↔ Array.mk [asciiA, asciiS, last op] = Array.mk [a,s,c]
  cases op <;> simp [castBytes, last, asciiA, asciiS, asciiPipe, asciiQuestion, asciiPercent]
  all_goals grind

theorem cast_lead (a s c : UInt8) (op : Casts.Op) (hit : castBytes a s c = some op) :
    a = asciiA ∧ s = asciiS ∧ c ≠ 0 := by
  unfold castBytes at hit
  split at hit
  · rename_i head
    refine ⟨head.1, head.2, ?_⟩
    intro stop
    subst c
    contradiction
  · contradiction

theorem cast_route (b : Array UInt8) (p : UInt64) (op : Casts.Op) (hit : castAt b p = some op) :
    let x := packed b p.toNat 8
    scan_route p x (byte_info x) (bom b) = lowerRoute ∧ p.toNat + 3 ≤ b.size := by
  intro x
  unfold castAt at hit
  obtain ⟨a, _, last⟩ := cast_lead _ _ _ _ hit
  have first : byte_of x 0 = 97 := (fixed_byte b p.toNat 0 (by decide)).trans a
  have head : x &&& 255 = 97 := UInt64.toNat_inj.mp ((head_mask x).trans (by rw [first]; rfl))
  have noHeader : x &&& 0xffff ≠ 0x2123 := by
    intro header
    have eq := congrArg (fun z : UInt64 => z &&& 255) header
    rw [UInt64.and_assoc, show (0xffff : UInt64) &&& 255 = 255 by decide, head] at eq
    contradiction
  have lower : UInt8.ofInt ((byte_info x).toNat : Int) = 3 := by
    rw [read_mask, head]; rfl
  constructor
  · by_cases zero : p = 0
    · have noBom : bom b = 0 := by
        subst p
        apply ite_eq_right
        intro mark
        have eq := congrArg (fun z : UInt64 => z &&& 255) mark.2
        rw [UInt64.and_assoc, show (0xffffff : UInt64) &&& 255 = 255 by decide] at eq
        exact absurd (head.symm.trans eq) (by decide)
      simp [scan_route, zero, noBom, first, noHeader, lower, lowerRoute, Id.run, pure]
    · simp [scan_route, zero, first, noHeader, lower, lowerRoute, Id.run, pure]
  · apply Classical.byContradiction
    intro small
    rw [Array.getElem?_eq_none (by omega)] at last
    exact last rfl

def castSource (b : Array UInt8) (p : UInt64) (v : UInt8 × UInt64) :=
  castChoice (castAt b p) p (shebangChoice b p v)

def castScan : Recognizer := fun b => castIR (lineEnd b) b

theorem cast_source (b : Array UInt8) (p : UInt64) (v : UInt8 × UInt64)
    (fits : b.size < 2^32) :
    castScan b p v (packed b p.toNat 8) (bom b) =
      readIR b p (castSource b p v) := by
  unfold castScan
  rw [cast_factor]
  have code :
      castBytes (byte_of (packed b p.toNat 8) 0) (byte_of (packed b p.toNat 8) 1)
        (byte_of (packed b p.toNat 8) 2) = castAt b p := by
    rw [fixed_byte _ _ _ (by decide), fixed_byte _ _ _ (by decide), fixed_byte _ _ _ (by decide)]
    rfl
  rw [code, shebang_source _ _ _ fits]
  unfold castSource
  cases eq : castAt b p with
  | none => simp [castChoice]
  | some op =>
    have route := (cast_route b p op eq).1
    unfold castAt at eq
    obtain ⟨lead, _, _⟩ := cast_lead _ _ _ _ eq
    have noHeader : ¬ShebangAt b p := by
      intro hit
      exact absurd (lead.symm.trans hit.2.1) (by decide)
    have noMark : ¬(p = 0 ∧ utf8Mark b) := by
      rintro ⟨rfl, mark⟩
      change b[0]?.getD 0 = asciiA at lead
      rw [mark.1] at lead
      contradiction
    simp [route, castChoice, shebangChoice, noHeader, sourceChoice, noMark, lead, asciiA,
      asciiQuestion, asciiBang]

theorem cast_scan (b : Array UInt8) (p : UInt64) (v : UInt8 × UInt64) (op : Casts.Op)
    (fits : b.size < 2^32) (hit : castAt b p = some op) :
    let x := packed b p.toNat 8
    castScan b p v x (bom b) = some (x, castKind op, p + castWidth) ∧
    (p + castWidth).toNat = p.toNat + 3 ∧ p.toNat + 3 ≤ b.size ∧
    (Casts.spelling op).toUTF8.data =
      #[b[p.toNat]?.getD 0, b[p.toNat+1]?.getD 0, b[p.toNat+2]?.getD 0] := by
  intro x
  obtain ⟨route, room⟩ := cast_route b p op hit
  have width : b.size.toUInt64.toNat = b.size := Nat.mod_eq_of_lt (by omega)
  have live : ¬ p ≥ b.size.toUInt64 := by rw [ge_iff_le, UInt64.le_iff_toNat_le, width]; omega
  refine ⟨?_, ?_, room, (cast_letters _ _ _ op).mp hit⟩
  · rw [cast_source _ _ _ fits]
    simp only [readIR, sourceIR, route, live, castSource, hit, castChoice]
    rfl
  · rw [UInt64.toNat_add, Nat.mod_eq_of_lt (by change p.toNat + 3 < 2^64; omega)]
    rfl

theorem cast_observed (r : LexerRun) (base : Reader) (p : UInt64) (v : UInt8 × UInt64)
    (fits : r.src.size < 2^32) :
    let choice := readIR r.src p (castSource r.src p v)
    Settles (fun n => recognizerRead castScan r base n p v) choice ∧
    Settles (fun n => recognizerFuel castScan r n p v) choice := by
  dsimp only
  rw [← cast_source _ _ _ fits]
  exact recognizer_observed castScan r base p v
    (fun _ _ stop => by simp [castScan, castIR, stop]) fits

def castRun (r : LexerRun) : LexerRun :=
  { r with other := fun t p => castSource r.src p (r.other t p) }

theorem cast_table (r : LexerRun) (base : Reader) (d : UInt64) (fits : r.src.size < 2^32) :
    let entry := initIR r.src r.classify
    ∃ out bound, (∀ n ≥ bound, ∀ depth > r.maxTok.toNat,
      lexTable (castRun r) d depth = some out ∧
      lexRows r (recognizerRead castScan r base n) depth entry.1 entry.2 d = some out ∧
      lexRows r (recognizerFuel castScan r n) depth entry.1 entry.2 d = some out) ∧
      Columns out r.classify ∧ out.kind.size ≤ r.maxTok.toNat + 1 ∧
      (out.limited = false ↔ Complete r.src r.profile r.classify r.maxTok r.maxDiag out) := by
  intro entry
  obtain ⟨out,run,cols,size,_,ok⟩ := lex_table_total (castRun r) d fits
  have agree := fun t p => cast_observed r base p (r.other t p) fits
  have eq := run (r.maxTok.toNat + 1) (Nat.lt_succ_self _)
  obtain ⟨a,exec⟩ := transport_rows r (castRun r).other (recognizerRead castScan r base)
    (fun t p => (agree t p).1) _ _ _ _ out eq
  obtain ⟨b,fuel⟩ := transport_rows r (castRun r).other (recognizerFuel castScan r)
    (fun t p => (agree t p).2) _ _ _ _ out eq
  exact ⟨out, max a b, fun n hn m hm =>
    ⟨run m hm, exec n (by omega) m hm, fuel n (by omega) m hm⟩, cols, size, ok⟩

def targetWord (t : String) := packed t.toUTF8.data 0 8

theorem target_complete (target : String) (valid : target ∈ Casts.targets) :
    is_cast_target_word (lower_word_of (targetWord target)) false := by
  have all : Casts.targets.all (fun t => is_cast_target_word (lower_word_of (targetWord t)) false) := by
    decide
  exact List.all_eq_true.mp all _ valid

theorem target_sound (x : UInt64) (valid : is_cast_target_word (lower_word_of x) false) :
    ∃ t ∈ Casts.targets, targetWord t = x := by
  have present : Casts.targets.any (fun t => targetWord t == x) := by
    simp only [lower_word_of, «$block_lower_word_of_0», Id.run, pure] at valid
    split at valid
    · contradiction
    · simp only [«$block_lower_word_of_2», «$block_lower_word_of_3», Id.run, pure] at valid
      split at valid <;> first | contradiction | rfl
  simpa only [List.any_eq_true, beq_iff_eq] using present

def nibbles := 16

theorem target_codes (k : UInt8) (valid : is_cast_target_word k false) :
    ∃ t ∈ Casts.targets, lower_word_of (targetWord t) = k := by
  have hit : Casts.targets.any (fun t => lower_word_of (targetWord t) == k) := by
    have cover : (List.range nibbles).all (fun hi => (List.range nibbles).all (fun lo =>
        let w := (hi * nibbles + lo).toUInt8
        !is_cast_target_word w false ||
          Casts.targets.any (fun t => lower_word_of (targetWord t) == w))) := by decide
    have size : k.toNat < 256 := k.toNat_lt
    have upper := List.all_eq_true.mp cover (k.toNat / nibbles)
      (List.mem_range.mpr (by unfold nibbles; omega))
    have atCode := List.all_eq_true.mp upper (k.toNat % nibbles)
      (List.mem_range.mpr (by unfold nibbles; omega))
    have split : k.toNat / nibbles * nibbles + k.toNat % nibbles = k.toNat := by
      rw [Nat.mul_comm, Nat.div_add_mod]
    simpa [split, valid] using atCode
  simpa only [List.any_eq_true, beq_iff_eq] using hit

theorem cast_flags (op : Casts.Op) :
    castFlag (castKind op) = true ∧ optionFlag (castKind op) = false ∧
    (castKind op == k_cast_widen) = false ∧ named_kind (castKind op) = false ∧
    trivia_kind (castKind op) = false ∧ castKind op ≠ k_error := by
  cases op <;> decide

theorem cast_dispatch (next : Infix53) (n : Nat) (cp min : UInt64)
    (lhs : Ex) (r : InfixInputs) (p : P) (op : Casts.Op)
    (core : p.surface = false) (present : kind p = castKind op) :
  let k := castKind op
  let done := belowPower castPower min
  infixDispatch next cp lhs r.recursive r.consume r.error r.expr r.report min p r.op r.place =
    (if done then (lhs,p) else next false true castPower cp lhs 0 0 k
      r.recursive r.consume r.error r.expr r.report min p r.op r.place) ∧
  «$block_parse_binary_inner_25$fuel» (m := Option) (n+dispatchCost 0 true done) cp lhs
    r.recursive r.consume r.error r.expr r.report min p r.op r.place =
    (if done then some (lhs,p) else «$block_parse_binary_inner_53$fuel» n false true castPower cp lhs 0 0 k
      r.recursive r.consume r.error r.expr r.report min p r.op r.place) := by
  have act := infix_dispatch next n cp min lhs r p
  obtain ⟨cast, opt, _⟩ := cast_flags op
  simp only [core_operator p r.op core, present, opt, cast] at act
  exact act

open Vesper.GrammarNonMalleability.LL

def CastDecision (g : Grammar String String) (table : Decisions String String)
    (op : Casts.Op) (q : P) : Prop :=
  ∃ target, lower_word_of (targetWord target) = tword q (idx q 0) ∧
    choose table Casts.tail [Casts.spelling op, target] = some (Casts.index op) ∧
    ∀ (rest : List String) (stack : Array (Vesper.GrammarNonMalleability.LL.Symbol String String)) (trace : Array Nat) (n : Nat),
    let input := Casts.spelling op :: target :: rest
    execute g Casts.width (choose table) (n + 1) (stack.push (.ref Casts.tail)) input trace =
      execute g Casts.width (choose table) n (stack ++ (Casts.production op).reverse.toArray)
        input (trace.push (Casts.index op))

theorem cast_word (g : Grammar String String) (table : Decisions String String)
    (ok : Casts.checks g table) (op : Casts.Op) (x : UInt64) :
    is_cast_target_word (lower_word_of x) (castKind op == k_cast_widen) ↔
      ∃ target, targetWord target = x ∧
        choose table Casts.tail [Casts.spelling op, target] = some (Casts.index op) := by
  rw [(cast_flags op).2.2.1]
  constructor
  · intro valid
    obtain ⟨t, mem, eq⟩ := target_sound x valid
    exact ⟨t, eq, by simp [(Casts.cast_choices _ _ ok op t).2, mem]⟩
  · rintro ⟨t, rfl, choice⟩
    apply target_complete
    rw [(Casts.cast_choices _ _ ok op t).2] at choice
    split at choice
    · assumption
    · contradiction

theorem cast_trace (g : Grammar String String) (table : Decisions String String)
    (ok : Casts.checks g table) (op : Casts.Op) (q : P) :
    castTarget q (castKind op) ↔ CastDecision g table op q := by
  rw [CastDecision, castTarget, (cast_flags op).2.2.1]
  constructor
  · intro valid
    obtain ⟨target, mem, eq⟩ := target_codes _ valid
    refine ⟨target, eq, ?_, ?_⟩
    · simp [(Casts.cast_choices _ _ ok op target).2, mem]
    · intro rest stack trace n
      simpa [mem] using Casts.cast_execution _ _ ok op target rest stack trace n
  · rintro ⟨target, eq, choice, _⟩
    rw [← eq]
    apply target_complete
    rw [(Casts.cast_choices _ _ ok op target).2] at choice
    split at choice
    · assumption
    · contradiction

theorem cast_row (b : Array UInt8) (p : UInt64) (v : UInt8 × UInt64) (op : Casts.Op)
    (fits : b.size < 2^32) (hit : castAt b p = some op) (prior : Tokens) (c : Bool)
    (columns : Columns prior c) (space : prior.kind.size + 2 < 2^32)
    (profile next : UInt8) (map : Array UInt32) :
    let x := packed b p.toNat 8
    let k := castKind op
    let q := p + castWidth
    let tag := profile_kind k profile x
    let table := completePair prior tag next p q c
    let i := token_count prior
    castScan b p v x (bom b) = some (x, k, q) ∧ tag = k ∧
      table.kind.size = prior.kind.size + 2 ∧ token_kind table i = k ∧
      token_name table map i = TokenName.TokenSourceRange p q := by
  intro x k q tag table i
  obtain ⟨read, finish, room, _⟩ := cast_scan b p v op fits hit
  obtain ⟨_, _, _, plain, _, valid⟩ := cast_flags op
  have same : tag = k := by simp [tag, k, profile_kind, valid, Id.run, pure]
  have notNamed : named_kind tag = false := same ▸ plain
  have offsets := columns.offsets
  obtain ⟨kindEq, nameEq⟩ := dispatch_pair prior tag next p q c notNamed map offsets.symm
    (fun h => by rw [columns.symbols, h]; rfl) (fun h => by rw [columns.symbols, h]; rfl)
    (by omega) (by omega) (by unfold q; omega)
  refine ⟨read, same, ?_, kindEq.trans same, nameEq⟩
  unfold table
  rw [(pair_writes prior tag next p q c notNamed).2]
  cases c <;> cases named_kind next <;> simp [tagNone, push_token, Id.run, pure]

theorem cast_index (t : Tokens) (p : P) (i : UInt64)
    (initial : Initial p t) (size : t.kind.size < 2^32) (inside : i.toNat < t.kind.size)
    (op : Casts.Op) (read : token_kind t i = castKind op) :
    let view := { indexResult p with pos := i }
    idx view 0 = i ∧ kind view = castKind op := by
  have visible : trivia_kind (token_kind t i) = false := by
    rw [read]
    exact (cast_flags op).2.2.2.2.1
  have atOp : AtOperator t i i := ⟨Nat.le_refl _, inside, fun _ _ _ => by omega, visible⟩
  obtain ⟨_, here, _, _, same⟩ := significant_index initial size i i atOp
  exact ⟨here, same.trans read⟩

/-- The emitted scanner and the indexed parser see the same operator.
For every target state the accepted contextual codes are exactly the image
of the grammar's successful second-token choices. -/
theorem cast_linked (g : Grammar String String) (decisions : Decisions String String)
    (ok : Casts.checks g decisions) (b : Array UInt8) (p : UInt64)
    (v : UInt8 × UInt64) (op : Casts.Op) (fits : b.size < 2^32)
    (hit : castAt b p = some op) (prior : Tokens) (c : Bool)
    (columns : Columns prior c) (space : prior.kind.size + 2 < 2^32)
    (profile next : UInt8) (map : Array UInt32) :
    let x := packed b p.toNat 8
    let k := castKind op
    let stop := p + castWidth
    let tokens := completePair prior (profile_kind k profile x) next p stop c
    let i := token_count prior
    castScan b p v x (bom b) = some (x, k, stop) ∧
      token_name tokens map i = TokenName.TokenSourceRange p stop ∧
      ∀ initial, Initial initial tokens →
        let view := { indexResult initial with pos := i }
        idx view 0 = i ∧ kind view = k ∧
          ∀ q, castTarget q (kind view) ↔ CastDecision g decisions op q := by
  intro x k stop tokens i
  obtain ⟨scan, _, count, code, name⟩ := cast_row b p v op fits hit prior c columns space profile next map
  refine ⟨scan, name, ?_⟩
  intro initial started view
  have size : tokens.kind.size = prior.kind.size + 2 := count
  have index : i.toNat = prior.kind.size := Nat.mod_eq_of_lt (by omega)
  obtain ⟨pos, seen⟩ := cast_index tokens initial i started (by omega) (by omega) op code
  refine ⟨pos, seen, ?_⟩
  intro q
  change kind view = castKind op at seen
  rw [seen]
  exact cast_trace _ _ ok op q

end Lookup.Vesper.InternerProof
