namespace Lookup.Vesper.InternerProof
open LookupEquations

abbrev Indexing := UInt64 → UInt64 → P → Unit × P
abbrev Skipping := P → Unit × P

def indexLoop (base : Indexing) : Nat → Indexing
  | 0 => base
  | n+1 => openQ1 (indexLoop base n)

def skipLoop (base : Skipping) : Nat → Skipping
  | 0 => base
  | n+1 => openV1 (skipLoop base n)

def rankPush (p : P) : P := { p with rank := p.rank.push (narrow p.sig.size.toUInt64) }

def indexOne (p : P) (i : UInt64) : P :=
  if trivia_kind (tk p i) then rankPush p
  else { rankPush p with sig := p.sig.push (narrow i) }

def indexed (p : P) : Nat → P
  | 0 => p
  | n+1 => indexOne (indexed p n) n.toUInt64

theorem tk_exact (p : P) (i : UInt64) : tk p i = token_kind p.t i := by
  simp only [tk, «$block_tk_0», Id.run]
  change _ = «Option::unwrap_or» p.t.kind[i.toNat]? k_eof
  cases p.t.kind[i.toNat]? <;> rfl

theorem index_step (base : Indexing) (n : Nat) (p : P) (i bound : UInt64) (lt : i < bound) :
    indexLoop base (n+1) i bound p = indexLoop base n (i+1) bound (indexOne p i) ∧
    «$block_index_tokens_1$fuel» (m := Option) (n+5) i bound p =
      «$block_index_tokens_1$fuel» n (i+1) bound (indexOne p i) := by
  cases tag : trivia_kind (tk p i)
  all_goals
    have same : tk (rankPush p) i = tk p i := rfl
    have shift : tk { p with rank := p.rank.push (narrow p.sig.size.toUInt64) } i = tk p i := same
    simp only [indexLoop, openQ1, indexOne, rankPush, «$block_index_tokens_1$fuel»,
      «$block_index_tokens_2$fuel», «$block_index_tokens_4$fuel», «$block_index_tokens_5$fuel»,
      «$block_index_tokens_6$fuel», «$block_index_tokens_7$fuel», lt, shift, tag,
      decide_true, ite_true]
    exact ⟨rfl, rfl⟩

theorem index_rows (base : Indexing) (p : P) (i bound : UInt64) (le : i ≤ bound) :
    let state := indexed p i.toNat
    let result := ((), rankPush (indexed p bound.toNat))
    Settles (fun n => some (indexLoop base n i bound state)) result ∧
    Settles (fun n => «$block_index_tokens_1$fuel» n i bound state) result := by
  induction gap : bound.toNat - i.toNat generalizing i with
  | zero =>
    have eq : bound = i := UInt64.toNat_inj.mp (by rw [UInt64.le_iff_toNat_le] at le; omega)
    subst bound
    refine ⟨⟨1, ?_⟩, ⟨2, ?_⟩⟩
    · intro k ge
      obtain ⟨n, rfl⟩ : ∃ n, k = n+1 := ⟨k-1, by omega⟩
      dsimp only
      rw [indexLoop]
      simp only [openQ1, UInt64.lt_irrefl, decide_false]
      rfl
    · intro k ge
      obtain ⟨n, rfl⟩ : ∃ n, k = n+2 := ⟨k-2, by omega⟩
      simp only [«$block_index_tokens_1$fuel», «$block_index_tokens_3$fuel»,
        UInt64.lt_irrefl, decide_false]
      rfl
  | succ j ih =>
    have lt : i < bound := UInt64.lt_iff_toNat_lt.mpr (by omega)
    have cap := bound.toNat_lt
    have add : (i+1).toNat = i.toNat+1 := by
      rw [UInt64.toNat_add, UInt64.toNat_one, Nat.mod_eq_of_lt (by omega)]
    obtain ⟨⟨a, actual⟩, ⟨f, fuel⟩⟩ := ih (i+1) (UInt64.le_iff_toNat_le.mpr (by omega)) (by omega)
    have next : indexed p (i+1).toNat = indexOne (indexed p i.toNat) i := by
      rw [add, indexed, show i.toNat.toUInt64 = i from UInt64.ofNat_toNat]
    refine ⟨⟨a+1, ?_⟩, ⟨f+5, ?_⟩⟩
    · intro k ge
      obtain ⟨n, rfl⟩ : ∃ n, k = n+1 := ⟨k-1, by omega⟩
      dsimp only
      rw [(index_step base n _ _ _ lt).1, ← next]
      exact actual _ (by omega)
    · intro k ge
      obtain ⟨n, rfl⟩ : ∃ n, k = n+5 := ⟨k-5, by omega⟩
      dsimp only
      rw [(index_step base n _ _ _ lt).2, ← next]
      exact fuel _ (by omega)

def indexResult (p : P) := rankPush (indexed p p.ntok.toNat)

theorem index_exact (base : Indexing) (p : P) :
    Settles (fun n => some (openQ (indexLoop base n) p)) ((), indexResult p) ∧
    Settles (fun n => «index_tokens$fuel» n p) ((), indexResult p) := by
  obtain ⟨actual, ⟨f, fuel⟩⟩ := index_rows base p 0 p.ntok (UInt64.le_iff_toNat_le.mpr (Nat.zero_le _))
  refine ⟨actual, ⟨f+2, ?_⟩⟩
  intro n bound
  obtain ⟨k, rfl⟩ : ∃ k, n = k+2 := ⟨n-2, by omega⟩
  exact fuel k (by omega)

def parseInput (source : Array UInt8) (t : Tokens) (d : Diags) (syms diagnostics depth : UInt64) : P :=
  openA (fun p => ((), p)) source t d syms diagnostics depth

structure Initial (p : P) (t : Tokens) : Prop where
  tokens : p.t = t
  bound : p.ntok = t.kind.size.toUInt64
  rank : p.rank.size = 0
  sig : p.sig.size = 0
  pos : p.pos = 0

theorem parser_input (base : Indexing) (source : Array UInt8) (t : Tokens) (d : Diags)
    (syms diagnostics depth : UInt64) :
    let p := parseInput source t d syms diagnostics depth
    Initial p t ∧
    Settles (fun n => some (openA (openQ (indexLoop base n)) source t d syms diagnostics depth))
      (indexResult p) ∧
    Settles (fun n => «parse_tokens_new$fuel» n source t d syms diagnostics depth)
      (indexResult p) := by
  intro p
  obtain ⟨⟨a, actual⟩, ⟨f, fuel⟩⟩ := index_exact base p
  refine ⟨⟨rfl, rfl, rfl, rfl, rfl⟩, ⟨a, ?_⟩, ⟨f+2, ?_⟩⟩
  · intro n h
    exact congrArg (Option.map Prod.snd) (actual n h)
  · intro n h
    obtain ⟨k, rfl⟩ : ∃ k, n = k+2 := ⟨n-2, by omega⟩
    change (do
      let (_, q) ← «index_tokens$fuel» k p
      pure q : Option P) = _
    have eq := fuel k (by omega)
    dsimp only at eq
    rw [eq]
    rfl

def significantBefore (t : Tokens) : Nat → Nat
  | 0 => 0
  | n+1 => if trivia_kind (token_kind t n.toUInt64) then significantBefore t n
           else significantBefore t n + 1

theorem sig_bound (t : Tokens) (n : Nat) : significantBefore t n ≤ n := by
  induction n with
  | zero => exact Nat.le_refl _
  | succ n ih =>
    rw [significantBefore]
    split <;> omega

theorem same_rank (t : Tokens) (start last : Nat) (le : start ≤ last)
    (gap : ∀ i, start ≤ i → i < last → trivia_kind (token_kind t i.toUInt64) = true) :
    significantBefore t last = significantBefore t start := by
  induction last with
  | zero => rw [show start = 0 by omega]
  | succ n ih =>
    by_cases here : start = n+1
    · rw [here]
    · rw [significantBefore, ite_eq_left (gap _ (by omega) (by omega))]
      exact ih (by omega) (fun i h k => gap i h (by omega))

structure Ranked (p : P) (t : Tokens) (n : Nat) : Prop where
  tokens : p.t = t
  rank : p.rank.size = n
  sig : p.sig.size = significantBefore t n
  count : p.ntok = t.kind.size.toUInt64
  earlier : ∀ j, j < n → p.rank[j]? = some (narrow (significantBefore t j).toUInt64)
  present : ∀ j, j < n → trivia_kind (token_kind t j.toUInt64) = false →
    p.sig[significantBefore t j]? = some (narrow j.toUInt64)

theorem ranked_rows {p : P} {t : Tokens} (initial : Initial p t) (n : Nat) :
    Ranked (indexed p n) t n := by
  induction n with
  | zero =>
    exact ⟨initial.tokens, initial.rank, initial.sig, initial.bound,
      fun _ h => False.elim (by omega), fun _ h => False.elim (by omega)⟩
  | succ n ih =>
    let state := indexed p n
    have sig (j : Nat) (lt : j < n) (plain : trivia_kind (token_kind t j.toUInt64) = false) :
        significantBefore t j < state.sig.size := by
      exact (Array.getElem?_eq_some_iff.mp (ih.present j lt plain)).choose
    have ranks (j : Nat) (lt : j < n+1) :
        (rankPush state).rank[j]? = some (narrow (significantBefore t j).toUInt64) := by
      change ((indexed p n).rank.push _)[j]? = _
      rw [Array.getElem?_push, ih.rank]
      split <;> rename_i eq
      · unfold state
        rw [eq, ih.sig]
      · exact ih.earlier j (by omega)
    rw [indexed, indexOne, tk_exact, ih.tokens]
    cases current : trivia_kind (token_kind t n.toUInt64)
    · refine ⟨ih.tokens, ?_, ?_, ih.count, ranks, ?_⟩
      · exact (Array.size_push ..).trans (congrArg Nat.succ ih.rank)
      · simp [rankPush, significantBefore, current, ih.sig]
      intro j lt visible
      change ((indexed p n).sig.push (narrow n.toUInt64))[significantBefore t j]? = _
      rw [Array.getElem?_push]
      by_cases same : j = n
      · rw [same, ite_eq_left ih.sig.symm]
      rw [ite_eq_right (Nat.ne_of_lt (sig j (by omega) visible))]
      exact ih.present j (by omega) visible
    · refine ⟨ih.tokens, ?_, ?_, ih.count, ranks, ?_⟩
      · exact (Array.size_push ..).trans (congrArg Nat.succ ih.rank)
      · simp [rankPush, significantBefore, current, ih.sig]
      intro j lt visible
      have ne : j ≠ n := by intro eq; rw [eq, current] at visible; contradiction
      exact ih.present j (by omega) visible

def AtOperator (t : Tokens) (pos i : UInt64) : Prop :=
  pos.toNat ≤ i.toNat ∧ i.toNat < t.kind.size ∧
  (∀ j, pos.toNat ≤ j → j < i.toNat → trivia_kind (token_kind t j.toUInt64) = true) ∧
  trivia_kind (token_kind t i) = false

theorem significant_index {p : P} {t : Tokens} (initial : Initial p t)
    (size : t.kind.size < 2^32) (pos i : UInt64) (atOp : AtOperator t pos i) :
    let view := { indexResult p with pos := pos }
    token_index view pos 0 = i ∧ idx view 0 = i ∧
      view.t = t ∧ view.ntok = t.kind.size.toUInt64 ∧ kind view = token_kind t i := by
  intro view
  have len : p.ntok.toNat = t.kind.size := by
    rw [initial.bound]
    exact Nat.mod_eq_of_lt (by omega)
  have rows := ranked_rows initial p.ntok.toNat
  obtain ⟨le, bound, gap, plain⟩ := atOp
  have lookup := rows.present i.toNat (by omega) (by simpa using plain)
  have rank : view.rank[pos.toNat]? = some (narrow (significantBefore t i.toNat).toUInt64) := by
    change ((indexed p p.ntok.toNat).rank.push _)[pos.toNat]? = _
    rw [Array.getElem?_push, rows.rank, ite_eq_right (by omega), same_rank _ _ _ le gap]
    exact rows.earlier _ (by omega)
  let j := significantBefore t i.toNat
  have indexLt : j < view.sig.size := (Array.getElem?_eq_some_iff.mp lookup).choose
  have boundSig : view.sig.size ≤ t.kind.size := by
    change (indexed p p.ntok.toNat).sig.size ≤ _
    rw [rows.sig, len]
    exact sig_bound ..
  have jNat : j.toUInt64.toNat = j := Nat.mod_eq_of_lt (by omega)
  have sigNat : view.sig.size.toUInt64.toNat = view.sig.size := Nat.mod_eq_of_lt (by omega)
  have when : j.toUInt64 < view.sig.size.toUInt64 := UInt64.lt_iff_toNat_lt.mpr (by omega)
  have hit : w32 view.sig j.toUInt64 = i := by
    rw [(at_exact ..).2, jNat]
    change w ((indexed p p.ntok.toNat).sig[significantBefore t i.toNat]?.getD 0) = i
    rw [lookup, show i.toNat.toUInt64 = i from UInt64.ofNat_toNat]
    exact narrow_back i (by omega)
  have atPos : w32 view.rank pos = j.toUInt64 := by
    rw [(at_exact ..).2, rank]
    exact narrow_back j.toUInt64 (by omega)
  have jumped : token_index view pos 0 = i := by
    have plus : add j.toUInt64 0 = j.toUInt64 := UInt64.add_zero _
    simp only [token_index, «$block_token_index_0», atPos, plus, when,
      decide_true, ite_true, «$block_token_index_1», hit]
    rfl
  have extracted : view.t = t := rows.tokens
  have selected : idx view 0 = i := jumped
  refine ⟨jumped, selected, extracted, rows.count, ?_⟩
  change tk view (idx view 0) = _
  rw [selected, tk_exact, extracted]

def advance (p : P) : P := { p with ev := p.ev.push (narrow p.pos), pos := inc p.pos }

theorem skip_row (base : Skipping) (p : P) (n : Nat) (inRange : p.pos < p.ntok)
    (skip : trivia_kind (tk p p.pos) = true) :
    skipLoop base (n+1) p = skipLoop base n (advance p) ∧
    «$block_trivia_1$fuel» (m := Option) (n+5) p = «$block_trivia_1$fuel» n (advance p) := by
  have live : ¬p.pos ≥ p.ntok := by
    change ¬p.ntok ≤ p.pos
    rw [UInt64.le_iff_toNat_le]
    rw [UInt64.lt_iff_toNat_lt] at inRange
    omega
  simp only [skipLoop, openV1, «$block_trivia_1$fuel», «$block_trivia_4$fuel»,
    «$block_trivia_5$fuel», «$block_trivia_7$fuel», «$block_trivia_8$fuel»,
    live, decide_false, skip]
  exact ⟨rfl, rfl⟩

theorem skip_rows (base : Skipping) (p : P) (i : UInt64)
    (le : p.pos.toNat ≤ i.toNat) (lt : i < p.ntok)
    (gap : ∀ j, p.pos.toNat ≤ j → j < i.toNat → trivia_kind (token_kind p.t j.toUInt64) = true)
    (visible : trivia_kind (token_kind p.t i) = false) :
    ∃ u, u.t = p.t ∧ u.pos = i ∧
      Settles (fun n => some (skipLoop base n p)) ((),u) ∧
      Settles (fun n => «$block_trivia_1$fuel» n p) ((),u) := by
  induction width : i.toNat - p.pos.toNat generalizing p with
  | zero =>
    have eq : p.pos = i := UInt64.toNat_inj.mp (by omega)
    have live : ¬p.pos ≥ p.ntok := by
      change ¬p.ntok ≤ p.pos
      rw [UInt64.le_iff_toNat_le, eq]
      rw [UInt64.lt_iff_toNat_lt] at lt
      omega
    have plain : trivia_kind (tk p p.pos) = false := by rw [eq, tk_exact, visible]
    refine ⟨p, rfl, eq, ⟨1, ?_⟩, ⟨4, ?_⟩⟩
    · intro n ge
      obtain ⟨k, rfl⟩ : ∃ k, n = k+1 := ⟨n-1, by omega⟩
      simp only [skipLoop, openV1, live, decide_false, plain]
      rfl
    · intro n ge
      obtain ⟨k, rfl⟩ : ∃ k, n = k+4 := ⟨n-4, by omega⟩
      simp only [«$block_trivia_1$fuel», «$block_trivia_4$fuel», «$block_trivia_5$fuel»,
        «$block_trivia_6$fuel», live, decide_false, plain]
      rfl
  | succ j ih =>
    have cap := i.toNat_lt
    have active : p.pos < p.ntok := UInt64.lt_iff_toNat_lt.mpr (by
      have := UInt64.lt_iff_toNat_lt.mp lt
      omega)
    have next : (advance p).pos.toNat = p.pos.toNat+1 := by
      change (p.pos + 1).toNat = _
      rw [UInt64.toNat_add, UInt64.toNat_one, Nat.mod_eq_of_lt (by omega)]
    have blank : trivia_kind (tk p p.pos) = true := by
      rw [tk_exact]
      simpa using gap p.pos.toNat (Nat.le_refl _) (by omega)
    obtain ⟨u, same, done, ⟨a, actual⟩, ⟨f, fuel⟩⟩ :=
      ih (advance p) (by omega) lt (fun k h e => gap k (by omega) e) visible (by omega)
    refine ⟨u, same, done, ⟨a+1, ?_⟩, ⟨f+5, ?_⟩⟩
    · intro n ge
      obtain ⟨k, rfl⟩ : ∃ k, n = k+1 := ⟨n-1, by omega⟩
      dsimp only
      rw [(skip_row base p k active blank).1]
      exact actual _ (by omega)
    · intro n ge
      obtain ⟨k, rfl⟩ : ∃ k, n = k+5 := ⟨n-5, by omega⟩
      dsimp only
      rw [(skip_row base p k active blank).2]
      exact fuel _ (by omega)

theorem bump_index (base : Skipping) (p : P) (i : UInt64)
    (count : p.ntok.toNat = p.t.kind.size) (op : AtOperator p.t p.pos i)
    (more : token_kind p.t i ≠ k_eof) :
    ∃ u, u.t = p.t ∧ u.pos = i+1 ∧
      Settles (fun n => some (openU (openV (skipLoop base n)) p)) (i,u) ∧
      Settles (fun n => «bump$fuel» n p) (i,u) := by
  obtain ⟨le, bound, gap, visible⟩ := op
  obtain ⟨u, same, pos, ⟨a, actual⟩, ⟨f, fuel⟩⟩ :=
    skip_rows base p i le (UInt64.lt_iff_toNat_lt.mpr (by omega)) gap visible
  have admitted : (tk u u.pos != k_eof) = true := by
    rw [bne_iff_ne, tk_exact, same, pos]
    exact more
  refine ⟨advance u, same, ?_, ⟨a, ?_⟩, ⟨f+3, ?_⟩⟩
  · change u.pos + 1 = _
    rw [pos]
  · intro n ge
    have ready : openV (skipLoop base n) p = ((),u) := Option.some.inj (actual n ge)
    simp only [openU, ready, admitted, ite_true]
    rw [← pos]
    rfl
  · intro n ge
    obtain ⟨k, rfl⟩ : ∃ k, n = k+3 := ⟨n-3, by omega⟩
    have ready : «trivia$fuel» (k+2) p = some ((),u) := fuel k (by omega)
    simp only [«bump$fuel», ready]
    rw [← pos]
    simp [bne_iff_ne.mp admitted, advance]

def level (k : UInt8) : UInt8 := if k == k_le then 10 else 20

def leftBinary (power min : UInt8) : BinaryStep :=
  ⟨decide (min ≤ power), false, false, false, false, false, power+1, 11⟩

theorem parser_operator (word after : String) (k min : UInt8)
    (op : ArithmeticToken word after k) :
    trivia_kind k = false ∧ k ≠ k_eof ∧
    (precedence k <<< 1).toNat = (level k).toNat ∧
    binary_step k 0 min = leftBinary (level k) min := by
  rcases op with ⟨_, rfl⟩ | ⟨_, rfl, _⟩
  all_goals exact ⟨rfl, by decide, rfl, rfl⟩

theorem update_distinct (min : UInt8) :
    (binary_step k_wrap_add_eq 0 min).wrapping = true ∧
    (binary_step k_wrap_add_eq 0 min).right_expr = true ∧
    (binary_step k_wrap_add_eq 0 min).node_kind ≠ 11 := by
  exact ⟨rfl, rfl, by change (12 : UInt8) ≠ 11; decide⟩

theorem indexed_dispatch {t : Tokens} {p : P} {pos i : UInt64}
    (initial : Initial p t) (size : t.kind.size < 2^32) (op : AtOperator t pos i)
    (word after : String) (min : UInt8) (operator : ArithmeticToken word after (token_kind t i)) :
    let view := { indexResult p with pos := pos }
    token_index view pos 0 = i ∧ idx view 0 = i ∧ view.t = t ∧
    (precedence (kind view) <<< 1).toNat = (level (token_kind t i)).toNat ∧
    binary_step (kind view) 0 min = leftBinary (level (token_kind t i)) min ∧
    ∀ skip : Skipping, ∃ q, q.t = t ∧ q.pos = i+1 ∧
      Settles (fun n => some (openU (openV (skipLoop skip n)) view)) (i,q) ∧
      Settles (fun n => «bump$fuel» n view) (i,q) := by
  intro view
  obtain ⟨front, lower, same, bound, code⟩ := significant_index initial size pos i op
  obtain ⟨_, more, depth, node⟩ := parser_operator _ _ _ min operator
  refine ⟨front, lower, same, ?_, ?_, ?_⟩
  · rw [code]
    exact depth
  · rw [code]
    exact node
  intro skip
  have scope : view.ntok.toNat = view.t.kind.size := by
    rw [bound, same]
    exact Nat.mod_eq_of_lt (by omega)
  obtain ⟨q, sameQ, step, actual, fuel⟩ :=
    bump_index skip view i scope (by rw [same]; exact op) (by rw [same]; exact more)
  exact ⟨q, sameQ.trans same, step, actual, fuel⟩

/-- From any cursor separated from the operator by trivia, both tables
and the event-producing bump select the witnessed token. At every minimum
binding power, the ordinary (non-surface) decision agrees with the two
precedences, and the accepted right operand has a tighter threshold. -/
theorem completed_dispatch {t : Interner} {history : List String} (reg : Registered t history)
    (before word after : String) (p : UInt64) (k : UInt8)
    (start : p.toNat = before.toUTF8.data.size)
    (operator : ArithmeticToken word after k)
    (fits : (before ++ word ++ after).toUTF8.data.size < 2^32)
    {result : Tokens} {c : Bool} {profile : UInt8} {tokens diagnostics : UInt64}
    (run : Complete (before ++ word ++ after).toUTF8.data profile c tokens diagnostics result)
    (ceiling : tokens.toNat + 1 < 2^32)
    (map : Array UInt32) (pos i : UInt64) (index : i.toNat + 1 < result.kind.size)
    (offset : token_start result i = p)
    (le : pos.toNat ≤ i.toNat)
    (gap : ∀ j, pos.toNat ≤ j → j < i.toNat → trivia_kind (token_kind result j.toUInt64) = true)
    (count : t.hashes.size + 1 < 2^32)
    (width : t.text.toUTF8.data.size + 2 < 2^64)
    (d : Diags) (syms depth : UInt64) (min : UInt8) :
    let b := (before ++ word ++ after).toUTF8.data
    let entry := parseInput b result d syms diagnostics depth
    let view := { indexResult entry with pos := pos }
    Visits b profile c tokens diagnostics i.toNat p (initIR b c).1 0 result ∧
    (∀ base : Indexing,
      Settles (fun n => some (openA (openQ (indexLoop base n)) b result d syms diagnostics depth))
        (indexResult entry) ∧
      Settles (fun n => «parse_tokens_new$fuel» n b result d syms diagnostics depth) (indexResult entry)) ∧
    token_index view pos 0 = i ∧ idx view 0 = i ∧
    (precedence (kind view) <<< 1).toNat = (level k).toNat ∧
    binary_step (kind view) 0 min = leftBinary (level k) min ∧
    (∀ skip : Skipping, ∃ q, q.t = result ∧ q.pos = i+1 ∧
      Settles (fun n => some (openU (openV (skipLoop skip n)) view)) (i,q) ∧
      Settles (fun n => «bump$fuel» n view) (i,q)) ∧
    token_name view.t map (token_index view pos 0) = TokenName.TokenSourceRange p (p+2) ∧
    (∀ (address first last : UInt64) (read : UInt64 → UInt8),
      SourceMemory (before ++ word ++ after) address read →
      let bytes := sliceResult (before ++ word ++ after) address p (p+2) read first last
      bytes.1 = 0 ∧ bytes.2.1.toNat = word.utf8ByteSize ∧ bytes.2.2.1 = 0 ∧
        SourceMemory word bytes.2.2.2 read) ∧
    ∃ id u, SourceCall (before ++ word ++ after) view.t map (token_index view pos 0) t id u ∧
      Added t [word] u ∧ Registered u (history ++ [word]) ∧ Named u word.toUTF8.data id := by
  intro b entry view
  obtain ⟨visited, code, location, memory, added⟩ :=
    completed_registration reg before word after p k start operator fits run map i index offset count width
  obtain ⟨aligned, empty, _⟩ := entered (before ++ word ++ after).toUTF8.data c
  have bound := (cursor_pass (operator_at _ _ _ _ _ start operator fits) run aligned
    (by omega) (fun _ h _ => False.elim (by omega))).2.1
  let base : Indexing := fun _ _ q => ((),q)
  have initial : Initial entry result := (parser_input base b result d syms diagnostics depth).1
  have witness : ArithmeticToken word after (token_kind result i) := by rw [code]; exact operator
  have hit : AtOperator result pos i :=
    ⟨le, by omega, gap, (parser_operator _ _ _ min witness).1⟩
  obtain ⟨first, second, same, power, choice, bump⟩ :=
    indexed_dispatch initial (by omega) hit word after min witness
  rw [code] at power choice
  refine ⟨visited, fun r => (parser_input r b result d syms diagnostics depth).2, first, second,
    power, choice, bump, ?_, memory, ?_⟩
  · rw [first, same]
    exact location
  · rw [first, same]
    exact added

end Lookup.Vesper.InternerProof
