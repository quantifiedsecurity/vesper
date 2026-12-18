namespace Lookup.Vesper.InternerProof
open LookupEquations

def drainLoop (base : Skipping) : Nat → Skipping
  | 0 => base
  | n+1 => opend1 (drainLoop base n)

/-- On the emitted graph the two tests and their join take four blocks to
    stop, and five through the back edge on a successful token write. -/
def drainStop := 4
def drainStep := 5

theorem drain_done (base : Skipping) (p : P) (n : Nat)
    (stop : p.pos ≥ p.ntok ∨ token_kind p.t p.pos = k_eof) :
    drainLoop base (n+1) p = ((),p) ∧
    «$block_drain_events_1$fuel» (m := Option) (n+drainStop) p = some ((),p) := by
  unfold drainStop
  by_cases last : p.pos ≥ p.ntok
  · simp only [drainLoop, opend1, «$block_drain_events_1$fuel», «$block_drain_events_3$fuel»,
      «$block_drain_events_5$fuel», «$block_drain_events_6$fuel», last, decide_true]
    exact ⟨rfl,rfl⟩
  · have eof : tk p p.pos = k_eof := by rw [tk_exact, stop.resolve_left last]
    simp only [drainLoop, opend1, «$block_drain_events_1$fuel», «$block_drain_events_4$fuel»,
      «$block_drain_events_5$fuel», «$block_drain_events_6$fuel», last, decide_false, eof, beq_self_eq_true]
    exact ⟨rfl,rfl⟩

theorem drain_one (base : Skipping) (p : P) (n : Nat)
    (live : ¬ p.pos ≥ p.ntok) (raw : token_kind p.t p.pos ≠ k_eof) :
    drainLoop base (n+1) p = drainLoop base n (advance p) ∧
    «$block_drain_events_1$fuel» (m := Option) (n+drainStep) p =
      «$block_drain_events_1$fuel» n (advance p) := by
  unfold drainStep
  have keep : (tk p p.pos == k_eof) = false := by simp [tk_exact, raw]
  simp only [drainLoop, opend1, «$block_drain_events_1$fuel», «$block_drain_events_4$fuel»,
    «$block_drain_events_5$fuel», «$block_drain_events_7$fuel», «$block_drain_events_8$fuel»,
    live, decide_false, keep]
  exact ⟨rfl,rfl⟩

inductive Drains : P → P → Prop
  | done (p : P) (stop : p.pos ≥ p.ntok ∨ token_kind p.t p.pos = k_eof) : Drains p p
  | next {p q : P} (lt : p.pos < p.ntok) (raw : token_kind p.t p.pos ≠ k_eof)
      (rest : Drains (advance p) q) : Drains p q

theorem next_pos (p : P) (lt : p.pos < p.ntok) :
    (advance p).pos.toNat = p.pos.toNat+1 := by
  rw [UInt64.lt_iff_toNat_lt] at lt
  have := p.ntok.toNat_lt
  change (p.pos+1).toNat = _
  rw [UInt64.toNat_add, UInt64.toNat_one, Nat.mod_eq_of_lt (by omega)]

theorem drain_reaches (p : P) : ∃ q, Drains p q := by
  induction gap : p.ntok.toNat - p.pos.toNat generalizing p with
  | zero =>
    exact ⟨p,.done p (.inl (UInt64.le_iff_toNat_le.mpr (by omega)))⟩
  | succ n ih =>
    by_cases eof : token_kind p.t p.pos = k_eof
    · exact ⟨p,.done p (.inr eof)⟩
    have lt : p.pos < p.ntok := UInt64.lt_iff_toNat_lt.mpr (by omega)
    obtain ⟨q,path⟩ := ih (advance p) (by rw [next_pos p lt]; change p.ntok.toNat - _ = n; omega)
    exact ⟨q,.next lt eof path⟩

theorem drain_bounds {p q : P} (path : Drains p q) :
    p.pos.toNat ≤ q.pos.toNat ∧ q.pos.toNat ≤ max p.pos.toNat p.ntok.toNat ∧
    (q.pos ≥ p.ntok ∨ token_kind p.t q.pos = k_eof) ∧
    (∀ j : UInt64, p.pos.toNat ≤ j.toNat → j.toNat < q.pos.toNat → token_kind p.t j ≠ k_eof) := by
  induction path with
  | done p stop => exact ⟨Nat.le_refl _, Nat.le_max_left .., stop, fun j a b => by omega⟩
  | @next p q lt raw _ ih =>
    obtain ⟨start, finish, stop, valid⟩ := ih
    have pos := next_pos p lt
    rw [UInt64.lt_iff_toNat_lt] at lt
    change q.pos.toNat ≤ max (advance p).pos.toNat p.ntok.toNat at finish
    refine ⟨by omega, by omega, stop, ?_⟩
    intro j le before
    by_cases first : p.pos = j
    · subst j; exact raw
    · exact valid j (by have := mt UInt64.toNat_inj.mp first; omega) before

def leaves (p : P) (last : UInt64) :=
  p.ev.toList ++ (List.range' p.pos.toNat (last.toNat - p.pos.toNat)).map Nat.toUInt32

theorem drain_frame {p q : P} (path : Drains p q) :
    q = { p with pos := q.pos, ev := (leaves p q.pos).toArray } := by
  induction path with
  | done p => simp [leaves]
  | @next p q lt _ rest ih =>
    have inc := next_pos p lt
    have start := (drain_bounds rest).1
    have step : q.pos.toNat - p.pos.toNat = (q.pos.toNat - (advance p).pos.toNat)+1 := by omega
    have equal : leaves (advance p) q.pos = leaves p q.pos := by
      unfold leaves
      rw [step, List.range'_succ, inc]
      simp only [advance, Array.toList_push, List.map_cons, List.append_assoc, List.singleton_append]
      have same : narrow p.pos = p.pos.toNat.toUInt32 := by
        rw [← UInt32.toNat_inj]
        change (UInt32.ofInt (Int.ofNat p.pos.toNat)).toNat = _
        rw [UInt32.ofInt, UInt32.toNat_ofNat',
          Int.toNat_emod (x := Int.ofNat p.pos.toNat) (Int.natCast_nonneg _) (by decide)]
        change p.pos.toNat % 2^32 % 2^32 = p.pos.toNat % 2^32
        rw [Nat.mod_mod]
      rw [same]
    rw [equal] at ih
    exact ih

theorem drain_order {p q : P} (path : Drains p q)
    (order : InOrder p) (fits : p.ntok.toNat ≤ 2^31) : InOrder q := by
  induction path with
  | done => exact order
  | next lt _ _ ih =>
    rw [UInt64.lt_iff_toNat_lt] at lt
    exact ih (advance_order _ order (by omega)) fits

theorem drain_cost (base : Skipping) {p q : P} (path : Drains p q) (n : Nat) :
    let length := q.pos.toNat - p.pos.toNat
    drainLoop base (n+length+1) p = ((),q) ∧
    «$block_drain_events_1$fuel» (m := Option) (n+drainStop + length * drainStep) p = some ((),q) := by
  induction path with
  | done p stop => simpa using drain_done base p n stop
  | @next p q lt raw rest ih =>
    have inc := next_pos p lt
    have start := (drain_bounds rest).1
    have step : q.pos.toNat - p.pos.toNat = (q.pos.toNat - (advance p).pos.toNat)+1 := by omega
    have live : ¬ p.pos ≥ p.ntok := by
      rw [UInt64.lt_iff_toNat_lt] at lt
      change ¬ p.ntok ≤ p.pos
      rw [UInt64.le_iff_toNat_le]
      omega
    dsimp only
    rw [step, Nat.succ_mul, ← Nat.add_assoc, ← Nat.add_assoc,
        (drain_one base p _ live raw).1, (drain_one base p _ live raw).2]
    exact ih

/-- The public wrapper and entry block each consume one further unit. -/
def drainEntry := 2

theorem drain_exact (base : Skipping) (p : P) :
    ∃ q, Drains p q ∧
      Settles (fun n => some (opend (drainLoop base n) p)) ((),q) ∧
      Settles (fun n => «drain_events$fuel» n p) ((),q) := by
  obtain ⟨q,path⟩ := drain_reaches p
  let length := q.pos.toNat - p.pos.toNat
  refine ⟨q,path,⟨length+1,?_⟩,⟨drainStop+length*drainStep+drainEntry,?_⟩⟩
  · intro n ge
    obtain ⟨m,rfl⟩ : ∃ m, n = m+length+1 := ⟨n-(length+1),by omega⟩
    exact congrArg some (drain_cost base path m).1
  · intro n ge
    obtain ⟨m,rfl⟩ : ∃ m, n = m+drainStop+length*drainStep+drainEntry :=
      ⟨n-(drainStop+length*drainStep+drainEntry),by omega⟩
    exact (drain_cost base path m).2

/-- A sentinel at the final row excludes premature stops, including at
    the initial cursor. The general scan itself needs no sentinel. -/
theorem drain_last {p q : P} (path : Drains p q) (last : UInt64)
    (start : p.pos.toNat ≤ last.toNat)
    (endRow : p.ntok.toNat = last.toNat+1) (eof : token_kind p.t last = k_eof)
    (earlier : ∀ j : UInt64, j.toNat < last.toNat → token_kind p.t j ≠ k_eof) :
    q.pos = last := by
  obtain ⟨_,_,stop,before⟩ := drain_bounds path
  have upper : ¬ last.toNat < q.pos.toNat := fun h => before last start h eof
  apply UInt64.toNat_inj.mp
  rcases stop with past | final
  · rw [show q.pos ≥ p.ntok ↔ p.ntok.toNat ≤ q.pos.toNat from UInt64.le_iff_toNat_le] at past
    omega
  · have lower : ¬ q.pos.toNat < last.toNat := fun h => earlier q.pos h final
    omega

def FlatOutput (base : Skipping) (started : P) (kind : UInt32) : Prop :=
  ∃ q, Drains started q ∧
      Settles (fun n => some (opend (drainLoop base n) started)) ((),q) ∧
      Settles (fun n => «drain_events$fuel» n started) ((),q) ∧
      InOrder (finish_node q).2 ∧
      (finish_node q).2.ev.toList =
        (nodeEvent + kind) :: ((List.range q.pos.toNat).map Nat.toUInt32 ++ [endMarker])

/-- The flat module path in the core and surface profiles. Marker kind
    and profile fields are arbitrary. -/
theorem flat_module (base : Skipping) (p : P) (kind : UInt32)
    (small : kind.toNat < 2^31-1) (fits : p.ntok.toNat ≤ 2^31)
    (initial : p.pos = 0) (empty : p.ev = #[]) :
    let started := (start_node p kind).2
    FlatOutput base started kind := by
  intro started
  obtain ⟨q,path,code,fuel⟩ := drain_exact base started
  have order : InOrder p := by rw [InOrder, initial, empty]; rfl
  have ordered := drain_order path (emitted_order p kind small order).1 fits
  refine ⟨q,path,code,fuel,(emitted_order q kind small ordered).2,?_⟩
  have events : q.ev.toList = leaves started q.pos := by
    have eq := congrArg (fun u => u.ev.toList) (drain_frame path)
    simpa only [List.toList_toArray] using eq
  rw [(marker_words q kind).2]
  simp only [Array.toList_push, events, leaves, started, (marker_words p kind).1, initial, empty]
  simp [List.range_eq_range']

theorem limited_parser (index : Indexing) (base : Skipping)
    (source : Array UInt8) (t : Tokens) (d : Diags) (syms diagnostics depth : UInt64)
    (kind : UInt32) (small : kind.toNat < 2^31-1) (size : t.kind.size ≤ 2^31)
    (surface template : Bool) :
    let p := indexResult (parseInput source t d syms diagnostics depth)
    let profile := { p with surface := surface, template_scopes := template }
    let started := (start_node profile kind).2
    Settles (fun n => some (openA (openQ (indexLoop index n)) source t d syms diagnostics depth)) p ∧
    Settles (fun n => «parse_tokens_new$fuel» n source t d syms diagnostics depth) p ∧
    started.t = t ∧ started.ntok = t.kind.size.toUInt64 ∧
    FlatOutput base started kind := by
  intro p profile started
  obtain ⟨initial,code,fuel⟩ := parser_input index source t d syms diagnostics depth
  let entry := parseInput source t d syms diagnostics depth
  have rows := ranked_rows initial entry.ntok.toNat
  have frame := indexed_frame entry entry.ntok.toNat
  refine ⟨code,fuel,rows.tokens,rows.count,flat_module base profile kind small ?_ frame.2 frame.1⟩
  change (indexed entry entry.ntok.toNat).ntok.toNat ≤ _
  rw [rows.count, Nat.toUInt64, UInt64.toNat_ofNat', Nat.mod_eq_of_lt (by omega)]
  exact size

/-- The trivia and recovery scanners share the same five-edge loop with
    a four-edge stop. The token predicate is different. -/
theorem trivia_done (base : Skipping) (p : P) (n : Nat)
    (stop : p.pos ≥ p.ntok ∨ trivia_kind (token_kind p.t p.pos) = false) :
    skipLoop base (n+1) p = ((),p) ∧
    «$block_trivia_1$fuel» (m := Option) (n+drainStop) p = some ((),p) := by
  unfold drainStop
  by_cases last : p.pos ≥ p.ntok
  · simp only [skipLoop, openV1, «$block_trivia_1$fuel», «$block_trivia_3$fuel»,
      «$block_trivia_5$fuel», «$block_trivia_6$fuel», last, decide_true]
    exact ⟨rfl,rfl⟩
  · have plain : trivia_kind (tk p p.pos) = false := by rw [tk_exact, stop.resolve_left last]
    simp only [skipLoop, openV1, «$block_trivia_1$fuel», «$block_trivia_4$fuel»,
      «$block_trivia_5$fuel», «$block_trivia_6$fuel», last, decide_false, plain]
    exact ⟨rfl,rfl⟩

def TriviaWalk (base : Skipping) (p : P) : Prop :=
    ∃ q : P, ToOperator q.pos p q ∧ q.t = p.t ∧ q.ntok = p.ntok ∧
      p.pos.toNat ≤ q.pos.toNat ∧ q.pos.toNat ≤ max p.pos.toNat p.ntok.toNat ∧
      (q.pos ≥ p.ntok ∨ trivia_kind (token_kind q.t q.pos) = false) ∧
      Settles (fun n => some (skipLoop base n p)) ((),q) ∧
      Settles (fun n => «$block_trivia_1$fuel» n p) ((),q)

theorem trivia_terminal (base : Skipping) (p : P)
    (stop : p.pos ≥ p.ntok ∨ trivia_kind (token_kind p.t p.pos) = false) :
    TriviaWalk base p := by
  refine ⟨p,.here rfl,rfl,rfl,Nat.le_refl _,Nat.le_max_left ..,stop,
      ⟨1,fun n ge => ?_⟩,⟨drainStop,fun n ge => ?_⟩⟩
  · obtain ⟨m,rfl⟩ : ∃ m, n = m+1 := ⟨n-1,by omega⟩
    exact congrArg some (trivia_done base p m stop).1
  · obtain ⟨m,rfl⟩ : ∃ m, n = m+drainStop := ⟨n-drainStop,by omega⟩
    exact (trivia_done base p m stop).2

theorem trivia_walk (base : Skipping) (p : P) :
    TriviaWalk base p := by
  induction gap : p.ntok.toNat - p.pos.toNat generalizing p with
  | zero =>
    have stop : p.pos ≥ p.ntok ∨ trivia_kind (token_kind p.t p.pos) = false :=
      .inl (UInt64.le_iff_toNat_le.mpr (by omega))
    exact trivia_terminal base p stop
  | succ n ih =>
    by_cases stop : p.pos ≥ p.ntok ∨ trivia_kind (token_kind p.t p.pos) = false
    · exact trivia_terminal base p stop
    have live : p.pos < p.ntok := by
      have neq : ¬p.ntok ≤ p.pos := fun h => stop (.inl h)
      rw [UInt64.le_iff_toNat_le] at neq
      exact UInt64.lt_iff_toNat_lt.mpr (by omega)
    have lt := UInt64.lt_iff_toNat_lt.mp live
    have blank : trivia_kind (token_kind p.t p.pos) = true := by
      cases tag : trivia_kind (token_kind p.t p.pos)
      · exact False.elim (stop (.inr tag))
      · rfl
    have step := next_pos p live
    obtain ⟨q,path,same,total,lo,hi,done,⟨a,actual⟩,⟨b,fuel⟩⟩ :=
      ih (advance p) (by rw [step]; change p.ntok.toNat - _ = n; omega)
    change q.pos.toNat ≤ max (advance p).pos.toNat p.ntok.toNat at hi
    have skip : trivia_kind (tk p p.pos) = true := by rw [tk_exact, blank]
    refine ⟨q,.next (by omega) blank path,same,total,by omega,by omega,done,
      ⟨a+1,fun k ge => ?_⟩,⟨b+drainStep,fun k ge => ?_⟩⟩
    · obtain ⟨m,rfl⟩ : ∃ m, k = m+1 := ⟨k-1,by omega⟩
      dsimp only
      rw [(skip_row base p m live skip).1]
      exact actual _ (by omega)
    · obtain ⟨m,rfl⟩ : ∃ m, k = m+drainStep := ⟨k-drainStep,by omega⟩
      dsimp only [drainStep]
      rw [(skip_row base p m live skip).2]
      exact fuel _ (by omega)

theorem trivia_total (base : Skipping) (p : P) (order : InOrder p)
    (fits : p.ntok.toNat ≤ 2^31) (start : p.pos.toNat ≤ p.ntok.toNat) :
    ∃ q : P, ToOperator q.pos p q ∧ q.t = p.t ∧ q.ntok = p.ntok ∧ InOrder q ∧
      p.pos.toNat ≤ q.pos.toNat ∧ q.pos.toNat ≤ p.ntok.toNat ∧
      (q.pos = p.ntok ∨ trivia_kind (token_kind q.t q.pos) = false) ∧
      Settles (fun n => some (openV (skipLoop base n) p)) ((),q) ∧
      Settles (fun n => «trivia$fuel» n p) ((),q) := by
  obtain ⟨q,path,same,count,lo,hi,stop,actual,⟨f,fuel⟩⟩ := trivia_walk base p
  have ordered : InOrder q := by
    suffices ∀ i : UInt64, ∀ v u : P, ToOperator i v u → InOrder v → i.toNat ≤ 2^31 → InOrder u from
      this q.pos p q path order (by omega)
    intro i v u walk seen limit
    induction walk with
    | here => exact seen
    | next _ _ _ ih => exact ih (advance_order _ seen (by omega))
  refine ⟨q,path,same,count,ordered,lo,by omega,?_,actual,⟨f+drainEntry,?_⟩⟩
  · rcases stop with past | visible
    · have lt := UInt64.le_iff_toNat_le.mp past
      exact .inl (UInt64.toNat_inj.mp (by omega))
    · exact .inr visible
  · intro n ge
    obtain ⟨k,rfl⟩ : ∃ k, n = k+drainEntry := ⟨n-drainEntry,by omega⟩
    exact fuel k (by omega)

def afterBump (q : P) := if token_kind q.t q.pos = k_eof then q else advance q

/-- Three blocks suffice on either half of the EOF test after scanning the trivia. -/
def bumpEntry := 3

theorem bump_after (base : Skipping) (p q : P)
    (code : Settles (fun n => some (openV (skipLoop base n) p)) ((),q))
    (fuel : Settles (fun n => «trivia$fuel» n p) ((),q)) :
    Settles (fun n => some (openU (openV (skipLoop base n)) p)) (q.pos,afterBump q) ∧
    Settles (fun n => «bump$fuel» n p) (q.pos,afterBump q) := by
  obtain ⟨a,actual⟩ := code
  obtain ⟨b,proof⟩ := fuel
  refine ⟨⟨a,fun n ge => ?_⟩,⟨b+bumpEntry,fun n ge => ?_⟩⟩
  · have ready : openV (skipLoop base n) p = ((),q) := Option.some.inj (actual n ge)
    by_cases eof : token_kind q.t q.pos = k_eof
    all_goals simp [openU, ready, tk_exact, afterBump, eof, advance]
  · obtain ⟨k,rfl⟩ : ∃ k, n = k+bumpEntry := ⟨n-bumpEntry,by omega⟩
    have ready := proof (k+drainEntry) (by omega)
    unfold drainEntry at ready
    unfold bumpEntry
    by_cases eof : token_kind q.t q.pos = k_eof
    all_goals simp [«bump$fuel», ready, tk_exact, afterBump, eof, advance]

/-- No precondition that there is another significant token or even a
    sentinel. A missing row reads as EOF, so bump never writes it. -/
theorem bump_total (base : Skipping) (p : P) (order : InOrder p)
    (count : p.ntok.toNat = p.t.kind.size)
    (fits : p.ntok.toNat ≤ 2^31) (start : p.pos.toNat ≤ p.ntok.toNat) :
    ∃ q : P, ToOperator q.pos p q ∧ q.t = p.t ∧ q.ntok = p.ntok ∧
      (q.pos = p.ntok ∨ trivia_kind (token_kind p.t q.pos) = false) ∧
      InOrder (afterBump q) ∧
      p.pos.toNat ≤ q.pos.toNat ∧ (afterBump q).pos.toNat ≤ p.ntok.toNat ∧
      Settles (fun n => some (openU (openV (skipLoop base n)) p)) (q.pos,afterBump q) ∧
      Settles (fun n => «bump$fuel» n p) (q.pos,afterBump q) := by
  obtain ⟨q,path,same,total,ordered,lo,hi,stop,code,fuel⟩ := trivia_total base p order fits start
  rw [same] at stop
  have progress : InOrder (afterBump q) ∧ (afterBump q).pos.toNat ≤ p.ntok.toNat := by
    unfold afterBump
    split
    · exact ⟨ordered,hi⟩
    · next live =>
      have lt : q.pos.toNat < p.ntok.toNat := by
        apply Decidable.byContradiction
        intro beyond
        apply live
        rw [member_kind, same, Array.getElem?_eq_none (by omega)]
        rfl
      have active : q.pos < q.ntok := UInt64.lt_iff_toNat_lt.mpr (by rw [total]; exact lt)
      exact ⟨advance_order q ordered (by omega),by rw [next_pos q active]; omega⟩
  exact ⟨q,path,same,total,stop,progress.1,lo,progress.2,bump_after base p q code fuel⟩

end Lookup.Vesper.InternerProof
