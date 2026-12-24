namespace Lookup.Vesper.InternerProof
open LookupEquations

abbrev MemberLoop := UInt64 → UInt64 → UInt64 → Bool → Tokens → Bool

def memberLoop (base : MemberLoop) : Nat → MemberLoop
  | 0 => base
  | n+1 => openX1 (memberLoop base n)

def memberNext (k : UInt8) (depth : UInt64) (closed : Bool) (next : UInt64 → Bool → Bool) : Bool :=
  if trivia_kind k then next depth closed
  else if closed then k == k_colon_colon
  else if k == k_l_bracket then next (depth + 1) false
  else if k == k_r_bracket then next (depth - 1) (depth - 1 == 0)
  else if k == k_eof then false
  else next depth false

theorem member_kind (t : Tokens) (i : UInt64) : token_kind t i = t.kind[i.toNat]?.getD k_eof := by
  change «Option::unwrap_or» t.kind[i.toNat]? k_eof = _
  cases t.kind[i.toNat]? <;> rfl

theorem member_open (step : MemberLoop) (i stop depth : UInt64) (closed : Bool) (t : Tokens)
    (lt : i < stop) :
    openX1 step i stop depth closed t =
      memberNext (token_kind t i) depth closed (fun d c => step (i+1) stop d c t) := by
  simp only [openX1, lt, decide_true, ite_true, Id.run, pure, member_kind]
  cases t.kind[i.toNat]? <;> cases closed <;> rfl

/-- The longest control-flow path back to the loop header is the ordinary-token branch. -/
def memberCost := 16

theorem member_fuel (next : UInt64 → Bool → Bool) (i stop depth : UInt64) (closed : Bool)
    (t : Tokens) (n : Nat) (lt : i < stop)
    (later : ∀ m ≥ n, ∀ d c, «$block_bracket_member_at_1$fuel» (m := Option)
      m (i+1) stop d c t = some (next d c)) :
    «$block_bracket_member_at_1$fuel» (m := Option) (n+memberCost) i stop depth closed t =
      some (memberNext (token_kind t i) depth closed next) := by
  unfold memberCost
  rw [«$block_bracket_member_at_1$fuel»]
  simp only [
    «$block_bracket_member_at_2$fuel», «$block_bracket_member_at_3$fuel»,
    «$block_bracket_member_at_4$fuel», «$block_bracket_member_at_5$fuel»,
    «$block_bracket_member_at_6$fuel», «$block_bracket_member_at_7$fuel»,
    «$block_bracket_member_at_8$fuel», «$block_bracket_member_at_9$fuel»,
    «$block_bracket_member_at_11$fuel», «$block_bracket_member_at_12$fuel»,
    «$block_bracket_member_at_13$fuel», «$block_bracket_member_at_15$fuel»,
    «$block_bracket_member_at_16$fuel», «$block_bracket_member_at_17$fuel»,
    «$block_bracket_member_at_18$fuel», «$block_bracket_member_at_19$fuel»,
    «$block_bracket_member_at_20$fuel», «$block_bracket_member_at_21$fuel»,
    «$block_bracket_member_at_22$fuel», «$block_bracket_member_at_23$fuel»,
    «$block_bracket_member_at_25$fuel», «$block_bracket_member_at_26$fuel»,
    lt, decide_true, ite_true, pure, member_kind]
  cases t.kind[i.toNat]? <;> cases closed <;> simp (disch := omega) only
    [later, Option.getD_some, Option.getD_none, memberNext, Bool.false_eq_true, ite_false, ite_true]
  all_goals simp only [apply_ite Option.some] <;> rfl

def memberRows (t : Tokens) (i : UInt64) (n : Nat) :=
  (List.range' i.toNat n).map (fun j => token_kind t j.toUInt64)

def memberScan : List UInt8 → UInt64 → Bool → Bool
  | [], _, _ => false
  | k :: ks, d, c => memberNext k d c (memberScan ks)

theorem member_runs (base : MemberLoop) (t : Tokens) (stop : UInt64) (length : Nat)
    (i : UInt64) (remaining : stop.toNat - i.toNat = length) :
    ∀ depth closed, ∀ n ≥ memberCost * (length + 1),
      memberLoop base n i stop depth closed t = memberScan (memberRows t i length) depth closed ∧
      «$block_bracket_member_at_1$fuel» (m := Option) n i stop depth closed t =
        some (memberScan (memberRows t i length) depth closed) := by
  induction length generalizing i with
  | zero =>
    intro d c n hn
    have out : ¬ i < stop := by rw [UInt64.lt_iff_toNat_lt]; omega
    obtain ⟨n, rfl⟩ : ∃ m, n = m+2 := ⟨n-2, by unfold memberCost at hn; omega⟩
    rw [memberLoop, «$block_bracket_member_at_1$fuel»]
    simp only [openX1, out, decide_false, Bool.false_eq_true, ite_false, «$block_bracket_member_at_3$fuel»]
    exact ⟨rfl, rfl⟩
  | succ count ih =>
    intro d c n hn
    have lt : i < stop := UInt64.lt_iff_toNat_lt.mpr (by omega)
    have cap := stop.toNat_lt
    have inc : (i+1).toNat = i.toNat + 1 := by
      rw [UInt64.toNat_add, UInt64.toNat_one, Nat.mod_eq_of_lt (by omega)]
    have rows : memberRows t i (count+1) = token_kind t i :: memberRows t (i+1) count := by
      simp [memberRows, List.range'_succ, inc]
    rw [rows, memberScan]
    specialize ih (i+1) (by omega)
    rw [Nat.mul_succ] at hn
    constructor
    · obtain ⟨n, rfl⟩ : ∃ m, n = m+1 := ⟨n-1, by unfold memberCost at hn; omega⟩
      rw [memberLoop, member_open _ _ _ _ _ _ lt]
      have step : (fun d c => memberLoop base n (i+1) stop d c t) =
          memberScan (memberRows t (i+1) count) :=
        funext fun d => funext fun c => (ih d c n (by unfold memberCost at *; omega)).1
      rw [step]
    · obtain ⟨n, rfl⟩ : ∃ m, n = m+memberCost := ⟨n-memberCost, by omega⟩
      exact member_fuel _ _ _ _ _ _ _ lt fun m ge d c => (ih d c m (by omega)).2

def memberResult (t : Tokens) (i stop : UInt64) : Bool :=
  memberScan (memberRows t i (stop.toNat - i.toNat)) 0 false

theorem member_exact (base : MemberLoop) (t : Tokens) (i stop : UInt64) :
    Settles (fun n => some (openX (memberLoop base n) t i stop)) (memberResult t i stop) ∧
    Settles (fun n => «bracket_member_at$fuel» n t i stop) (memberResult t i stop) := by
  let cut := memberCost * (stop.toNat - i.toNat + 1)
  have runs := member_runs base t stop _ i rfl 0 false
  refine ⟨⟨cut, fun n hn => congrArg some (runs n hn).1⟩, ⟨cut+2, ?_⟩⟩
  intro n hn
  obtain ⟨n, rfl⟩ : ∃ m, n = m+2 := ⟨n-2, by omega⟩
  simp only [«bracket_member_at$fuel», «$block_bracket_member_at_0$fuel»]
  exact (runs n (show cut ≤ n by omega)).2

def significantKinds (ks : List UInt8) : List UInt8 :=
  ks.filter fun k => !trivia_kind k

theorem member_trivia (ks : List UInt8) (d : UInt64) (closed : Bool) :
    memberScan ks d closed = memberScan (significantKinds ks) d closed := by
  induction ks generalizing d closed with
  | nil => rfl
  | cons k ks ih =>
    have tails : memberScan ks = memberScan (significantKinds ks) :=
      funext fun d => funext fun c => ih d c
    cases tag : trivia_kind k <;>
      simp only [significantKinds, List.filter_cons, tag, Bool.not_false, Bool.not_true,
        Bool.false_eq_true, ite_false, ite_true, memberScan, memberNext, tails]

/-- Count unmatched brackets in unbounded arithmetic. At zero, inspect only
    the next significant kind. The first opening bracket is already consumed. -/
def memberAfter : List UInt8 → Nat → Bool
  | [], _ => false
  | k :: ks, depth =>
    if depth = 0 then k == k_colon_colon
    else if k = k_l_bracket then memberAfter ks (depth + 1)
    else if k = k_r_bracket then memberAfter ks (depth - 1)
    else if k = k_eof then false
    else memberAfter ks depth

theorem member_depth (ks : List UInt8) (sig : ∀ k ∈ ks, trivia_kind k = false)
    (depth : Nat) (small : depth + ks.length < 2^64) :
    memberScan ks depth.toUInt64 (depth == 0) = memberAfter ks depth := by
  induction ks generalizing depth with
  | nil => rfl
  | cons k ks ih =>
    have tag := sig k (by simp)
    specialize ih (fun x hx => sig x (List.mem_cons_of_mem _ hx))
    rw [List.length_cons] at small
    cases depth with
    | zero => simp [memberScan, memberNext, tag, memberAfter]
    | succ d =>
      have plus (n : Nat) : (n+1).toUInt64 = n.toUInt64 + 1 := UInt64.ofNat_add n 1
      have nz (n : Nat) : (n+1 == 0) = false := by simp
      have zero : (d.toUInt64 == 0) = (d == 0) := by
        apply Bool.eq_iff_iff.mpr
        simp only [beq_iff_eq, ← UInt64.toNat_inj, UInt64.toNat_zero]
        rw [show d.toUInt64.toNat = d from Nat.mod_eq_of_lt (by omega)]
      simp only [memberScan, memberNext, memberAfter, tag, Bool.false_eq_true, ite_false,
        beq_iff_eq, Nat.succ_ne_zero, plus, UInt64.add_sub_cancel, zero, Nat.add_sub_cancel]
      split
      · simpa only [plus, nz] using ih (d+1+1) (by omega)
      split
      · exact ih d (by omega)
      split
      · rfl
      simpa only [plus, nz] using ih (d+1) (by omega)

theorem member_natural (t : Tokens) (i stop : UInt64) (ks : List UInt8)
    (opening : significantKinds (memberRows t i (stop.toNat - i.toNat)) = k_l_bracket :: ks) :
    memberResult t i stop = memberAfter ks 1 := by
  have bound : 1 + ks.length < 2^64 := by
    have cap := stop.toNat_lt
    have len := List.length_filter_le (fun k => !trivia_kind k)
      (memberRows t i (stop.toNat - i.toNat))
    change (significantKinds _).length ≤ _ at len
    rw [opening, List.length_cons] at len
    simp only [memberRows, List.length_map, List.length_range'] at len
    omega
  have sig : ∀ k ∈ ks, trivia_kind k = false := by
    intro k hk
    have found : k ∈ significantKinds (memberRows t i (stop.toNat - i.toNat)) := by
      rw [opening]
      exact List.mem_cons_of_mem _ hk
    simpa using (List.mem_filter.mp found).2
  unfold memberResult
  rw [member_trivia, opening]
  exact member_depth ks sig 1 bound

def memberHead (p : P) (head : UInt8) : Bool :=
  head == x_name && p.pos != 0 && tk p (p.pos - 1) == k_upper

def memberDecision (p : P) (head : UInt8) (associated generic : Bool) : Bool × Bool :=
  let typed := memberHead p head && associated
  (typed || generic, typed)

theorem member_call (scan : Tokens → UInt64 → UInt64 → Bool) (generic : P → Bool) (p : P)
    (head : UInt8) :
    openE scan generic p head =
      memberDecision p head (scan p.t (idx p 0) p.ntok) (generic p) := by
  cases name : head == x_name <;> cases start : p.pos != 0 <;>
    cases upper : tk p (p.pos-1) == k_upper <;>
    simp only [openE, memberDecision, memberHead, name, start, upper,
      Bool.false_eq_true, ite_false, ite_true, Id.run, pure]
  all_goals cases scan p.t (idx p 0) p.ntok <;> cases generic p <;> rfl

theorem member_call_exact (base : MemberLoop) (tuple : TupleLoop) (p : P) (head : UInt8) :
    let result := memberDecision p head (memberResult p.t (idx p 0) p.ntok) (genericResult p)
    Settles (fun n => some (openE (openX (memberLoop base n))
      (opengc (opentt (tupleLoop tuple n))) p head)) result ∧
    Settles (fun n => «bracket_call$fuel» n p head) result := by
  obtain ⟨⟨a, code⟩, ⟨b, fuel⟩⟩ := member_exact base p.t (idx p 0) p.ntok
  obtain ⟨⟨c, call⟩, ⟨f, generic⟩⟩ := generic_exact tuple p
  refine ⟨⟨max a c, fun n hn => ?_⟩, ⟨max b f + 1, fun n hn => ?_⟩⟩
  · dsimp only
    rw [member_call, Option.some.inj (code n (by omega)), Option.some.inj (call n (by omega))]
  · obtain ⟨n, rfl⟩ : ∃ m, n = m+1 := ⟨n-1, by omega⟩
    dsimp only
    rw [«bracket_call$fuel»]
    have decision := fuel n (by omega)
    have called := generic n (by omega)
    dsimp only at decision called
    unfold memberDecision memberHead
    rw [decision, called]
    cases head == x_name && p.pos != 0 && tk p (p.pos-1) == k_upper <;>
      cases memberResult p.t (idx p 0) p.ntok <;> cases genericResult p <;> rfl

def rawMember (t : Tokens) (pos : UInt64) (head : UInt8) : Bool :=
  head == x_name && pos != 0 && token_kind t (pos - 1) == k_upper &&
    memberResult t (atOffset t pos 0) t.kind.size.toUInt64

def rawCall (t : Tokens) (pos : UInt64) (head : UInt8) : Bool × Bool :=
  let typed := rawMember t pos head
  (typed || bracketStart t pos, typed)

def afterOpening (t : Tokens) (i stop : UInt64) : List UInt8 :=
  significantKinds (memberRows t (i+1) (stop.toNat - (i.toNat+1)))

theorem member_opening (t : Tokens) (i stop : UInt64) (lt : i < stop)
    (tag : token_kind t i = k_l_bracket) :
    memberResult t i stop = memberAfter (afterOpening t i stop) 1 := by
  have cap := stop.toNat_lt
  rw [UInt64.lt_iff_toNat_lt] at lt
  have inc : (i+1).toNat = i.toNat + 1 := by
    rw [UInt64.toNat_add, UInt64.toNat_one, Nat.mod_eq_of_lt (by omega)]
  have step : stop.toNat - i.toNat = (stop.toNat - (i.toNat + 1)) + 1 := by omega
  apply member_natural
  rw [step]
  simp [memberRows, List.range'_succ, inc, tag, afterOpening, significantKinds,
    show trivia_kind k_l_bracket = false from by decide]

theorem raw_decision (t : Tokens) (pos : UInt64) (head : UInt8) (size : t.kind.size < 2^32)
    (lt : atOffset t pos 0 < t.kind.size.toUInt64)
    (tag : token_kind t (atOffset t pos 0) = k_l_bracket) :
    let ks := afterOpening t (atOffset t pos 0) t.kind.size.toUInt64
    let typed := head = x_name ∧ pos ≠ 0 ∧ token_kind t (pos - 1) = k_upper ∧ memberAfter ks 1 = true
    ((rawCall t pos head).1 = true ↔ typed ∨ ArgumentsAt t pos) ∧
    ((rawCall t pos head).2 = true ↔ typed) := by
  simp only [rawCall, rawMember, member_opening _ _ _ lt tag, Bool.or_eq_true,
    Bool.and_eq_true, beq_iff_eq, bne_iff_ne, arguments_at _ _ size, and_assoc, and_self]

theorem indexed_call {p : P} {t : Tokens} (initial : Initial p t)
    (size : t.kind.size < 2^32) (pos : UInt64) (within : pos.toNat ≤ t.kind.size) (head : UInt8) :
    let view := { indexResult p with pos := pos }
    memberDecision view head (memberResult view.t (idx view 0) view.ntok) (genericResult view) =
      rawCall t pos head := by
  intro view
  have rows := ranked_rows initial p.ntok.toNat
  have tokens : view.t = t := rows.tokens
  have bound : view.ntok = t.kind.size.toUInt64 := rows.count
  have read : idx view 0 = atOffset t pos 0 := (lookahead_exact initial size pos 0 within (by decide)).1
  have call : genericResult view = bracketStart t pos := bracket_lookahead initial size pos within
  simp only [memberDecision, memberHead, rawCall, rawMember, tk_exact, tokens, bound, read, call]
  rfl

theorem parsed_call (index : Indexing) (scan : MemberLoop) (tuple : TupleLoop) (source : Array UInt8) (t : Tokens)
    (d : Diags) (syms diagnostics depth pos : UInt64) (head : UInt8) (size : t.kind.size < 2^32)
    (within : pos.toNat ≤ t.kind.size) :
    Settles (fun n =>
      let p := openA (openQ (indexLoop index n)) source t d syms diagnostics depth
      some (openE (openX (memberLoop scan n)) (opengc (opentt (tupleLoop tuple n)))
        { p with pos := pos } head)) (rawCall t pos head) ∧
    Settles (fun n => do
      let p ← «parse_tokens_new$fuel» n source t d syms diagnostics depth
      «bracket_call$fuel» n { p with pos := pos } head) (rawCall t pos head) := by
  obtain ⟨initial, ⟨a, code⟩, ⟨b, fuel⟩⟩ := parser_input index source t d syms diagnostics depth
  let view := { indexResult (parseInput source t d syms diagnostics depth) with pos := pos }
  obtain ⟨⟨c, call⟩, ⟨f, companion⟩⟩ := member_call_exact scan tuple view head
  rw [← indexed_call initial size pos within head]
  refine ⟨⟨max a c, fun n ge => ?_⟩, ⟨max b f, fun n ge => ?_⟩⟩
  · dsimp only
    rw [Option.some.inj (code n (by omega))]
    exact call n (by omega)
  · dsimp only
    have ready := fuel n (by omega)
    dsimp only at ready
    rw [ready]
    exact companion n (by omega)

end Lookup.Vesper.InternerProof
