namespace Lookup.Vesper.InternerProof
open LookupEquations

abbrev Positions := UInt64 → UInt64 → L → Unit × L

def positionLoop (base : Positions) : Nat → Positions
  | 0 => base
  | n+1 => openo1 (positionLoop base n)

def positionInit (l : L) : L :=
  let n := l.p.ntok.toNat
  { l with evpos := l.evpos.extract 0 n ++ Array.replicate (n - l.evpos.size) 0 }

def positionWrite (l : L) (i : UInt64) : L :=
  let v := u32_at l.p.ev i
  if v < nodeEvent then { l with evpos := l.evpos.setIfInBounds (w v).toNat (n32 i) }
  else l

def positioned (l : L) : Nat → L
  | 0 => positionInit l
  | n+1 => positionWrite (positioned l n) n.toUInt64

/-- Five control-flow edges separate consecutive event-position loop headers. -/
def positionCost := 5

theorem position_step (base : Positions) (n : Nat) (l : L) (i stop : UInt64) (lt : i < stop) :
    positionLoop base (n+1) i stop l = positionLoop base n (i+1) stop (positionWrite l i) ∧
    «$block_index_events_1$fuel» (m := Option) (n+positionCost) i stop l =
      «$block_index_events_1$fuel» n (i+1) stop (positionWrite l i) := by
  unfold positionCost
  by_cases branch : u32_at l.p.ev i < nodeEvent <;> unfold nodeEvent at branch
  all_goals simp only [positionLoop, openo1, positionWrite, nodeEvent, «$block_index_events_1$fuel»,
    «$block_index_events_2$fuel», «$block_index_events_4$fuel», «$block_index_events_5$fuel»,
    «$block_index_events_6$fuel», «$block_index_events_7$fuel», lt, decide_true, ite_true,
    decide_eq_true_eq, branch, ite_false]
  all_goals exact ⟨rfl, True.intro⟩

theorem position_rows (base : Positions) (l : L) (i stop : UInt64) (le : i ≤ stop) :
    let p := positioned l i.toNat
    let answer := ((), positioned l stop.toNat)
    Settles (fun n => some (positionLoop base n i stop p)) answer ∧
    Settles (fun n => «$block_index_events_1$fuel» n i stop p) answer := by
  induction h : stop.toNat - i.toNat generalizing i with
  | zero =>
    have same : i = stop := UInt64.toNat_inj.mp (by rw [UInt64.le_iff_toNat_le] at le; omega)
    subst i
    refine ⟨⟨1, fun n ge => ?_⟩, ⟨2, fun n ge => ?_⟩⟩
    · obtain ⟨n, rfl⟩ : ∃ m, n = m+1 := ⟨n-1, by omega⟩
      simp only [positionLoop, openo1, UInt64.lt_irrefl, decide_false, Bool.false_eq_true, ite_false]
      rfl
    · obtain ⟨n, rfl⟩ : ∃ m, n = m+2 := ⟨n-2, by omega⟩
      simp only [«$block_index_events_1$fuel», «$block_index_events_3$fuel»,
        UInt64.lt_irrefl, decide_false, Bool.false_eq_true, ite_false]
      rfl
  | succ count ih =>
    have lt := UInt64.lt_iff_toNat_lt.mpr (show i.toNat < stop.toNat by omega)
    have cap := stop.toNat_lt
    have inc : (i+1).toNat = i.toNat+1 := by
      rw [UInt64.toNat_add, UInt64.toNat_one, Nat.mod_eq_of_lt (by omega)]
    obtain ⟨⟨a,code⟩,⟨b,fuel⟩⟩ := ih (i+1) (UInt64.le_iff_toNat_le.mpr (by omega)) (by omega)
    have step : positioned l (i+1).toNat = positionWrite (positioned l i.toNat) i := by
      rw [inc, positioned, show i.toNat.toUInt64 = i from UInt64.ofNat_toNat]
    refine ⟨⟨a+1, fun n ge => ?_⟩, ⟨b+positionCost, fun n ge => ?_⟩⟩
    · obtain ⟨n, rfl⟩ : ∃ m, n = m+1 := ⟨n-1, by omega⟩
      dsimp only
      rw [(position_step base n _ _ _ lt).1, ← step]
      exact code n (by omega)
    · obtain ⟨n, rfl⟩ : ∃ m, n = m+positionCost := ⟨n-positionCost, by omega⟩
      dsimp only
      rw [(position_step base n _ _ _ lt).2, ← step]
      exact fuel n (by omega)

theorem positions_exact (base : Positions) (l : L) (width : l.p.ev.size < 2^64) :
    let result := ((), positioned l l.p.ev.size)
    Settles (fun n => some (openo (positionLoop base n) l)) result ∧
    Settles (fun n => «index_events$fuel» n l) result := by
  have init := position_rows base l 0 l.p.ev.size.toUInt64 (UInt64.le_iff_toNat_le.mpr (Nat.zero_le _))
  rw [show l.p.ev.size.toUInt64.toNat = l.p.ev.size from Nat.mod_eq_of_lt width] at init
  obtain ⟨code, ⟨a, fuel⟩⟩ := init
  refine ⟨code, ⟨a+2, fun n ge => ?_⟩⟩
  obtain ⟨n,rfl⟩ : ∃ m, n = m+2 := ⟨n-2, by omega⟩
  simp only [«index_events$fuel», «$block_index_events_0$fuel»]
  exact fuel n (by omega)

theorem position_frame (l : L) (n : Nat) :
    (positioned l n).p = l.p ∧ (positioned l n).pos = l.pos ∧
      (positioned l n).evpos.size = l.p.ntok.toNat := by
  induction n with
  | zero =>
    simp only [positioned, positionInit, Array.size_append, Array.size_extract, Array.size_replicate]
    exact ⟨True.intro, True.intro, by omega⟩
  | succ n ih =>
    rw [positioned, positionWrite]
    split
    · simp only [Array.size_setIfInBounds]
      exact ih
    · exact ih

theorem position_hit (l : L) (token : UInt32) (valid : token.toNat < l.p.ntok.toNat)
    (raw : token < nodeEvent) (n e : Nat) (width : n ≤ l.p.ev.size) (small : n < 2^64)
    (hit : l.p.ev[e]? = some token) (beforeEnd : e < n)
    (last : ∀ j, e < j → j < n → l.p.ev[j]? ≠ some token) :
    (positioned l n).evpos[token.toNat]? = some (n32 e.toUInt64) := by
  induction n with
  | zero => omega
  | succ n ih =>
    have frame := position_frame l n
    let v := l.p.ev[n]'(by omega)
    have row : l.p.ev[n]? = some v := Array.getElem?_eq_getElem _
    have read : u32_at (positioned l n).p.ev n.toUInt64 = v := by
      rw [frame.1, (at_exact ..).1, show n.toUInt64.toNat = n from Nat.mod_eq_of_lt (by omega), row]
      rfl
    rw [positioned, positionWrite, read]
    by_cases current : e = n
    · subst e
      have same := Option.some.inj (row.symm.trans hit)
      rw [same, ite_eq_left raw, wide_exact, Array.getElem?_setIfInBounds]
      simp [frame.2.2, valid]
    · have prior := ih (by omega) (by omega) (by omega) (fun j a b => last j a (by omega))
      have other : token.toNat ≠ v.toNat := by
        intro eq
        apply last n (by omega) (by omega)
        exact row.trans (congrArg some (UInt32.toNat_inj.mp eq).symm)
      split
      · rw [wide_exact, Array.getElem?_setIfInBounds]
        simp [Ne.symm other, prior]
      · exact prior

abbrev Ahead := UInt64 → L → Bool

def aheadLoop (base : Ahead) : Nat → Ahead
  | 0 => base
  | n+1 => openO1 (aheadLoop base n)

def endMarker : UInt32 := 4294967295
def expressionKind : UInt32 := 202

theorem marker_words (p : P) (kind : UInt32) :
    start_node p kind = ((), { p with ev := p.ev.push (nodeEvent + kind) }) ∧
    finish_node p = ((), { p with ev := p.ev.push endMarker }) := ⟨rfl,rfl⟩

def eventChoice (t : Tokens) (v : UInt32) (tail : Bool) : Bool :=
  if v == endMarker then false
  else if v ≥ nodeEvent then v == nodeEvent + expressionKind
  else if !trivia_kind (token_kind t (w v)) then token_kind t (w v) == k_dot_dot
  else tail

def readsIndex (t : Tokens) : List UInt32 → Bool
  | [] => false
  | v :: vs => eventChoice t v (readsIndex t vs)

/-- The trivia branch crosses nine emitted edges before revisiting the header. -/
def aheadCost := 9

theorem ahead_step (base : Ahead) (n : Nat) (l : L) (i : UInt64) (v : UInt32)
    (hit : l.p.ev[i.toNat]? = some v) (next : Bool)
    (fuel : «$block_index_ahead_1$fuel» (m := Option) n (inc i) l = some next) :
    aheadLoop base (n+1) i l = eventChoice l.p.t v (aheadLoop base n (inc i) l) ∧
    «$block_index_ahead_1$fuel» (m := Option) (n+aheadCost) i l = some (eventChoice l.p.t v next) := by
  unfold aheadCost
  rw [«$block_index_ahead_1$fuel»]
  have distribute : some (eventChoice l.p.t v next) =
      (if v == endMarker then some false
      else if v ≥ nodeEvent then some (v == nodeEvent + expressionKind)
      else if !trivia_kind (token_kind l.p.t (w v)) then some (token_kind l.p.t (w v) == k_dot_dot)
      else some next) := by
    unfold eventChoice
    split
    · rfl
    split
    · rfl
    split <;> rfl
  rw [distribute]
  simp only [aheadLoop, openO1, hit, eventChoice, nodeEvent, endMarker, expressionKind,
    «$block_index_ahead_3$fuel», «$block_index_ahead_4$fuel», «$block_index_ahead_7$fuel»,
    «$block_index_ahead_8$fuel», «$block_index_ahead_9$fuel», «$block_index_ahead_11$fuel»,
    «$block_index_ahead_12$fuel», «$block_index_ahead_13$fuel», «$block_index_ahead_15$fuel»,
    «$block_index_ahead_16$fuel», «$block_index_ahead_17$fuel»,
    fuel, ast_token, Id.run, pure, decide_eq_true_eq]
  exact ⟨rfl, rfl⟩

theorem ahead_rows (base : Ahead) (l : L) (width : l.p.ev.size < 2^64) (i : UInt64) :
    let answer := readsIndex l.p.t (l.p.ev.toList.drop i.toNat)
    ∀ n ≥ aheadCost * (l.p.ev.size - i.toNat) + 2,
      aheadLoop base n i l = answer ∧
      «$block_index_ahead_1$fuel» (m := Option) n i l = some answer := by
  dsimp only
  induction h : l.p.ev.size - i.toNat generalizing i with
  | zero =>
    intro n ge
    obtain ⟨n,rfl⟩ : ∃ m, n = m+2 := ⟨n-2, by omega⟩
    have out : l.p.ev[i.toNat]? = none := Array.getElem?_eq_none (by omega)
    rw [List.drop_eq_nil_of_le (by rw [Array.length_toList]; omega)]
    simp only [aheadLoop, openO1, out, «$block_index_ahead_1$fuel», «$block_index_ahead_5$fuel»]
    exact ⟨rfl,rfl⟩
  | succ count ih =>
    intro n ge
    have live : i.toNat < l.p.ev.size := by omega
    have plus : (inc i).toNat = i.toNat+1 := by
      change (i+1).toNat = _
      rw [UInt64.toNat_add, UInt64.toNat_one, Nat.mod_eq_of_lt (by omega)]
    let v := l.p.ev[i.toNat]
    have hit : l.p.ev[i.toNat]? = some v := Array.getElem?_eq_getElem _
    rw [List.drop_eq_getElem_cons (by simpa using live), readsIndex, ← plus]
    specialize ih (inc i) (by omega)
    rw [Nat.mul_succ] at ge
    constructor
    · obtain ⟨n, rfl⟩ : ∃ m, n = m+1 := ⟨n-1, by omega⟩
      obtain ⟨openTail, fuelTail⟩ := ih n (by unfold aheadCost at *; omega)
      rw [(ahead_step base n l i v hit _ fuelTail).1, openTail]
      rfl
    · obtain ⟨n, rfl⟩ : ∃ m, n = m+aheadCost := ⟨n-aheadCost, by omega⟩
      exact (ahead_step base n l i v hit _ (ih n (by omega)).2).2

def scanOffset (l : L) : UInt64 := inc (w (u32_at l.evpos (ast_idx l 0)))

theorem ahead_exact (base : Ahead) (l : L) (width : l.p.ev.size < 2^64) :
    let answer := readsIndex l.p.t (l.p.ev.toList.drop (scanOffset l).toNat)
    Settles (fun n => some (openO (aheadLoop base n) l)) answer ∧
    Settles (fun n => «index_ahead$fuel» n l) answer := by
  let cut := aheadCost * (l.p.ev.size - (scanOffset l).toNat) + 2
  have rows := ahead_rows base l width (scanOffset l)
  refine ⟨⟨cut, fun n ge => congrArg some (rows n ge).1⟩, ⟨cut+2, fun n ge => ?_⟩⟩
  obtain ⟨n, rfl⟩ : ∃ m, n = m+2 := ⟨n-2, by omega⟩
  simp only [«index_ahead$fuel», «$block_index_ahead_0$fuel»]
  exact (rows n (show cut ≤ n by omega)).2

theorem positioned_offset (l : L) (token : UInt32) (valid : token.toNat < l.p.ntok.toNat)
    (raw : token < nodeEvent) (current : ast_idx l 0 = w token)
    (e : Nat) (small : e < 2^32) (width : l.p.ev.size < 2^64)
    (hit : l.p.ev[e]? = some token)
    (last : ∀ j, e < j → j < l.p.ev.size → l.p.ev[j]? ≠ some token) :
    (scanOffset (positioned l l.p.ev.size)).toNat = e+1 := by
  have stored := position_hit l token valid raw _ e (Nat.le_refl _) width hit
    (Array.getElem?_eq_some_iff.mp hit).choose last
  have frame := position_frame l l.p.ev.size
  have index : ast_idx (positioned l l.p.ev.size) 0 = w token := by
    change token_index (positioned l l.p.ev.size).p (positioned l l.p.ev.size).pos 0 = _
    rw [frame.1, frame.2.1]
    exact current
  have cast : e.toUInt64.toNat = e := Nat.mod_eq_of_lt (by omega)
  have back : w (n32 e.toUInt64) = e.toUInt64 := narrow_back _ (by omega)
  rw [scanOffset, index, (at_exact ..).1, wide_exact, stored, Option.getD_some, back]
  change (e.toUInt64 + 1).toNat = _
  rw [UInt64.toNat_add, UInt64.toNat_one, cast, Nat.mod_eq_of_lt (by omega)]

theorem indexed_ahead (write : Positions) (read : Ahead) (l : L) (token : UInt32)
    (valid : token.toNat < l.p.ntok.toNat) (raw : token < nodeEvent)
    (current : ast_idx l 0 = w token) (e : Nat) (small : e < 2^32) (width : l.p.ev.size < 2^64)
    (hit : l.p.ev[e]? = some token)
    (last : ∀ j, e < j → j < l.p.ev.size → l.p.ev[j]? ≠ some token) :
    let result := readsIndex l.p.t (l.p.ev.toList.drop (e+1))
    Settles (fun n =>
      let (_, q) := openo (positionLoop write n) l
      some (openO (aheadLoop read n) q)) result ∧
    Settles (fun n => do
      let (_, q) ← «index_events$fuel» n l
      «index_ahead$fuel» n q) result := by
  have frame := position_frame l l.p.ev.size
  have offset := positioned_offset l token valid raw current e small width hit last
  obtain ⟨⟨a, code⟩, ⟨b, fuel⟩⟩ := positions_exact write l width
  have scan := ahead_exact read (positioned l l.p.ev.size) (by rw [frame.1]; exact width)
  dsimp only at scan
  rw [frame.1, offset] at scan
  obtain ⟨⟨c, emitted⟩, ⟨d, companion⟩⟩ := scan
  refine ⟨⟨max a c, fun n ge => ?_⟩, ⟨max b d, fun n ge => ?_⟩⟩
  · dsimp only
    rw [Option.some.inj (code n (by omega))]
    exact emitted n (by omega)
  · dsimp only
    have table := fuel n (by omega)
    dsimp only at table
    rw [table]
    exact companion n (by omega)

def visibleEvent (t : Tokens) (v : UInt32) : Bool :=
  decide (v ≥ nodeEvent) || !trivia_kind (token_kind t (w v))

def IndexEvent (t : Tokens) (v : UInt32) : Prop :=
  v = nodeEvent + expressionKind ∨
  (v < nodeEvent ∧ token_kind t (w v) = k_dot_dot)

theorem event_choice (t : Tokens) (v : UInt32) (tail : Bool) :
    eventChoice t v tail = true ↔
      if visibleEvent t v then IndexEvent t v else tail = true := by
  by_cases done : v = endMarker
  · subst v
    simp [eventChoice, visibleEvent, IndexEvent, show endMarker ≥ nodeEvent from by decide,
      show ¬ endMarker < nodeEvent from by decide, show endMarker ≠ nodeEvent + expressionKind from by decide]
  by_cases node : v ≥ nodeEvent
  · have large : ¬v < nodeEvent := by
      change nodeEvent ≤ v at node
      rw [UInt32.le_iff_toNat_le] at node
      rw [UInt32.lt_iff_toNat_lt]
      omega
    simp [eventChoice, visibleEvent, IndexEvent, node, large, done]
  have small : v < nodeEvent := UInt32.lt_iff_toNat_lt.mpr (by
    change ¬nodeEvent ≤ v at node
    rw [UInt32.le_iff_toNat_le] at node
    omega)
  have other : v ≠ nodeEvent + expressionKind := fun eq =>
    (by decide : ¬nodeEvent + expressionKind < nodeEvent) (eq ▸ small)
  cases kind : trivia_kind (token_kind t (w v)) <;>
    simp [eventChoice, visibleEvent, IndexEvent, kind, done, node, other, small]

theorem reads_index_iff (t : Tokens) (vs : List UInt32) :
    readsIndex t vs = true ↔
      ∃ v, vs.find? (visibleEvent t) = some v ∧ IndexEvent t v := by
  induction vs with
  | nil => simp [readsIndex]
  | cons v vs ih =>
    rw [readsIndex, event_choice, List.find?_cons]
    cases tag : visibleEvent t v <;> simp [ih]

theorem marker_choice (p : P) (kind : UInt32) (rest : List UInt32)
    (small : kind.toNat < 2^31 - 1) :
    let marker := start_node p kind
    readsIndex p.t (marker.2.ev.toList.drop p.ev.size ++ rest) = (kind == expressionKind) ∧
    readsIndex p.t ((finish_node p).2.ev.toList.drop p.ev.size ++ rest) = false := by
  have base : nodeEvent.toNat = 2^31 := by decide
  have sum : (nodeEvent + kind).toNat = nodeEvent.toNat + kind.toNat := by
    rw [UInt32.toNat_add, Nat.mod_eq_of_lt (by omega)]
  have large : nodeEvent + kind ≥ nodeEvent := UInt32.le_iff_toNat_le.mpr (by omega)
  have live : nodeEvent + kind ≠ endMarker := by
    intro done
    rw [done] at sum
    have stop : endMarker.toNat = 2^32 - 1 := by decide
    omega
  simp [(marker_words p kind).1, (marker_words p kind).2, readsIndex, eventChoice, live, large]
  apply Bool.eq_iff_iff.mpr
  rw [beq_iff_eq, beq_iff_eq]
  constructor
  · intro eq
    rw [UInt32.add_comm nodeEvent kind, UInt32.add_comm nodeEvent expressionKind] at eq
    have same := congrArg (fun n => n - nodeEvent) eq
    simpa only [UInt32.add_sub_cancel] using same
  · exact congrArg (nodeEvent + ·)

theorem appended_ahead (write : Positions) (read : Ahead) (l : L) (token : UInt32)
    (valid : token.toNat < l.p.ntok.toNat) (raw : token < nodeEvent)
    (current : ast_idx l 0 = w token) (prior suffix : List UInt32)
    (events : l.p.ev.toList = prior ++ token :: suffix)
    (small : prior.length < 2^32) (width : l.p.ev.size < 2^64)
    (fresh : token ∉ suffix) :
    Settles (fun n =>
      let (_, q) := openo (positionLoop write n) l
      some (openO (aheadLoop read n) q)) (readsIndex l.p.t suffix) ∧
    Settles (fun n => do
      let (_, q) ← «index_events$fuel» n l
      «index_ahead$fuel» n q) (readsIndex l.p.t suffix) := by
  have hit : l.p.ev[prior.length]? = some token := by
    rw [← Array.getElem?_toList, events, List.getElem?_append_right (Nat.le_refl _), Nat.sub_self]
    rfl
  have last : ∀ j, prior.length < j → j < l.p.ev.size → l.p.ev[j]? ≠ some token := by
    intro j after _ same
    rw [← Array.getElem?_toList, events, List.getElem?_append_right (by omega),
      show j-prior.length = j-prior.length-1+1 from by omega, List.getElem?_cons_succ] at same
    exact fresh (List.mem_of_getElem? same)
  have both := indexed_ahead write read l token valid raw current _ small width hit last
  simpa [events, List.drop_append, List.drop_eq_nil_of_le (Nat.le_add_right prior.length 1)] using both

theorem trace_index {p q : P} {i : UInt64} (path : ToOperator i p q) (pos : UInt64) :
    q.t = p.t ∧ q.ntok = p.ntok ∧ q.pos = i ∧ token_index q pos 0 = token_index p pos 0 := by
  induction path with
  | here eq => exact ⟨rfl, rfl, eq, rfl⟩
  | next _ _ _ ih => exact ih

theorem bracket_stream {p : P} {t : Tokens} (initial : Initial p t)
    (size : t.kind.size < 2^31) (pos i : UInt64) (atRow : AtOperator t pos i)
    (tag : token_kind t i = k_l_bracket) (prior : Array UInt32) :
    let view := { indexResult p with pos := pos, ev := prior }
    ∃ q : P, (∀ skip : Skipping,
      Settles (fun n => some (openU (openV (skipLoop skip n)) view)) (i,q) ∧
      Settles (fun n => «bump$fuel» n view) (i,q)) ∧
    ∀ (write : Positions) (read : Ahead) (l : L) (rest : Array UInt32),
      l.p = { q with ev := q.ev ++ rest } → l.pos = pos →
      l.p.ev.size < 2^32 → narrow i ∉ rest.toList →
      Settles (fun n =>
        let (_, state) := openo (positionLoop write n) l
        some (openO (aheadLoop read n) state)) (readsIndex t rest.toList) ∧
      Settles (fun n => do
        let (_, state) ← «index_events$fuel» n l
        «index_ahead$fuel» n state) (readsIndex t rest.toList) := by
  intro view
  obtain ⟨index, _, tokens, len, _⟩ := significant_index initial (by omega) pos i atRow
  have table : view.t = t := tokens
  have count : view.ntok.toNat = t.kind.size := by
    change (indexResult p).ntok.toNat = _
    rw [len]
    exact Nat.mod_eq_of_lt (by omega)
  have hit : AtOperator view.t view.pos i := table.symm ▸ atRow
  obtain ⟨u, path⟩ := to_operator view i hit
  obtain ⟨same, bound, cursor, readAt⟩ := trace_index path pos
  have live : token_kind view.t i ≠ k_eof := by
    rw [table, tag]
    decide
  refine ⟨advance u, fun skip => trace_bump skip (by rw [table]; exact count) hit live path, ?_⟩
  intro write read l rest parser position width fresh
  have tEq : l.p.t = t := by rw [parser]; exact same.trans table
  have nEq : l.p.ntok.toNat = t.kind.size := by rw [parser]; exact (congrArg UInt64.toNat bound).trans count
  have valid := atRow.2.1
  obtain ⟨small, back⟩ := event_code i (by omega)
  have idx : ast_idx l 0 = w (narrow i) := by
    change token_index l.p l.pos 0 = _
    rw [parser, position, back]
    exact readAt.trans index
  have events : l.p.ev.toList = u.ev.toList ++ narrow i :: rest.toList := by
    rw [parser]
    simp [advance, cursor]
  have limit : u.ev.toList.length < 2^32 := by
    rw [parser] at width
    simp only [advance, Array.size_append, Array.size_push] at width
    rw [Array.length_toList]
    omega
  rw [← tEq]
  exact appended_ahead write read l (narrow i)
    (by rw [nEq, ← wide_exact, back]; exact valid) small idx _ _ events limit (by omega) fresh

end Lookup.Vesper.InternerProof
