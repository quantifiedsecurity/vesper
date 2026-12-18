import Std

/- The ground reduction used in source_proof.ves, interpreted under one
   valuation of the circuit wires. An argument tuple includes its sorts.
   The result domain may include multiple sorts, with the symbol selecting
   a signature. A fresh circuit result is constrained only on live paths. -/
namespace Vesper.GroundCalls

structure Call (Arg Result : Type) where
  symbol : Nat
  args : Arg
  result : Result
  reached : Bool

variable {A R : Type}

def Agrees (a b : Call A R) : Prop :=
  a.reached = true → b.reached = true → a.symbol = b.symbol →
    a.args = b.args → a.result = b.result

def Represents (calls : List (Call A R)) (f : Nat → A → R) : Prop :=
  ∀ c ∈ calls, c.reached = true → f c.symbol c.args = c.result

theorem congruence (calls : List (Call A R)) (f : Nat → A → R)
    (model : Represents calls f) : calls.Pairwise Agrees := by
  induction calls with
  | nil => exact .nil
  | cons c rest ih =>
    constructor
    · intro d hd hc hr same eq
      rw [← model c (by simp) hc, ← model d (by simp [hd]) hr, same, eq]
    · apply ih
      intro d hd
      exact model d (by simp [hd])

-- Build a total witness even when a branch is never reached. Only reachable
-- applications override the arbitrary default.
theorem extend (calls : List (Call A R)) (fallback : R)
    (consistent : calls.Pairwise Agrees) : ∃ f, Represents calls f := by
  classical
  induction calls with
  | nil => exact ⟨fun _ _ => fallback, by simp [Represents]⟩
  | cons c rest ih =>
    obtain ⟨agree, tail⟩ := List.pairwise_cons.mp consistent
    obtain ⟨f, hf⟩ := ih tail
    refine ⟨fun sym xs =>
      if c.reached = true ∧ c.symbol = sym ∧ c.args = xs then c.result else f sym xs, ?_⟩
    intro d hd live
    rcases List.mem_cons.mp hd with rfl | mem
    · simp [live]
    · dsimp only
      split
      · next h => exact agree d mem h.1 live h.2.1 h.2.2
      · exact hf d mem live

theorem reduction_exact (calls : List (Call A R)) (fallback : R) :
    calls.Pairwise Agrees ↔ ∃ f, Represents calls f :=
  ⟨extend calls fallback, fun ⟨f, h⟩ => congruence calls f h⟩

end Vesper.GroundCalls

/- Invariant elimination in source_proof.ves. State includes the frozen
   function inputs. A backedge includes the guard's side effects and one
   body execution. The obligations below specify the interface to the
   encoder and solver, whose implementation is not extracted here. -/
namespace Vesper.LoopQualifiers

variable {S Q B : Type}

structure Loop (S Q : Type) where
  entry : S → Prop
  back : S → S → Prop
  holds : Q → S → Prop

def Models (L : Loop S Q) (qs : List Q) (s : S) : Prop :=
  ∀ q ∈ qs, L.holds q s

-- None denotes initiation. Each preservation pass uses just its current
-- conjunction, including when it has become empty.
def Valid (L : Loop S Q) : Option (List Q) → Q → Prop
  | none, q => ∀ s, L.entry s → L.holds q s
  | some qs, q => ∀ s t, Models L qs s → L.back s t → L.holds q t

def InductiveFamily (L : Loop S Q) (qs : List Q) : Prop :=
  ∀ q ∈ qs, Valid L none q ∧ Valid L (some qs) q

-- B carries any changing solver or resource state. A false answer removes
-- one occurrence. An unavailable answer aborts the entire pass.
abbrev Query (Q B : Type) := Option (List Q) → Q → B → Option (Bool × B)

def Sound (L : Loop S Q) (ask : Query Q B) : Prop :=
  ∀ phase q b b', ask phase q b = some (true, b') → Valid L phase q

def Complete (L : Loop S Q) (ask : Query Q B) : Prop :=
  ∀ phase q b b', ask phase q b = some (false, b') → ¬Valid L phase q

def Total (ask : Query Q B) : Prop :=
  ∀ phase q b, ∃ response, ask phase q b = some response

def retain (ask : Query Q B) (phase : Option (List Q)) : List Q → B → Option (List Q × B)
  | [], b => some ([], b)
  | q :: qs, b => do
    let (ok, b') ← ask phase q b
    let (kept, final) ← retain ask phase qs b'
    return (if ok then q :: kept else kept, final)

structure Filtered (L : Loop S Q) (ask : Query Q B) (phase : Option (List Q))
    (input kept : List Q) : Prop where
  sub : kept.Sublist input
  confirmed : Sound L ask → ∀ q ∈ kept, Valid L phase q
  retained : Complete L ask → ∀ q ∈ input, Valid L phase q → q ∈ kept

theorem retain_spec (L : Loop S Q) (ask : Query Q B) (phase : Option (List Q))
    {qs kept : List Q} {b final : B} (run : retain ask phase qs b = some (kept, final)) :
    Filtered L ask phase qs kept := by
  induction qs generalizing b kept with
  | nil =>
    simp [retain] at run
    obtain ⟨rfl, rfl⟩ := run
    exact ⟨.slnil, by simp, by simp⟩
  | cons q qs ih =>
    cases response : ask phase q b with
    | none => simp [retain, response] at run
    | some pair =>
      obtain ⟨ok, b'⟩ := pair
      cases next : retain ask phase qs b' with
      | none => simp [retain, response, next] at run
      | some pair =>
        obtain ⟨tail, b''⟩ := pair
        cases ok <;> simp [retain, response, next] at run
        · obtain ⟨rfl, rfl⟩ := run
          have h := ih next
          refine ⟨h.sub.cons q, h.confirmed, ?_⟩
          intro complete x mem valid
          rcases List.mem_cons.mp mem with rfl | old
          · exact False.elim (complete _ _ _ _ response valid)
          · exact h.retained complete x old valid
        · obtain ⟨rfl, rfl⟩ := run
          have h := ih next
          refine ⟨h.sub.cons_cons q, ?_, ?_⟩
          · intro sound x mem
            rcases List.mem_cons.mp mem with rfl | old
            · exact sound _ _ _ _ response
            · exact h.confirmed sound x old
          · intro complete x mem valid
            rcases List.mem_cons.mp mem with rfl | old
            · exact List.mem_cons_self
            · exact List.mem_cons_of_mem _ (h.retained complete x old valid)

-- The comparison is of lengths as in while_value. Filtering a list cannot
-- permute or substitute survivors, even when candidates repeat.
def rounds (ask : Query Q B) : Nat → List Q → B → Option (List Q × B)
  | 0, _, _ => none
  | fuel + 1, current, b => do
    let (kept, b') ← retain ask (some current) current b
    if kept.length = current.length then return (current, b')
    else rounds ask fuel kept b'

def infer (ask : Query Q B) (seed : List Q) (b : B) : Option (List Q × B) := do
  let (current, b') ← retain ask none seed b
  rounds ask (current.length + 1) current b'

theorem retain_total (ask : Query Q B) (total : Total ask) (phase : Option (List Q))
    (qs : List Q) (b : B) : ∃ kept final, retain ask phase qs b = some (kept, final) := by
  induction qs generalizing b with
  | nil => exact ⟨[], b, rfl⟩
  | cons q qs ih =>
    obtain ⟨⟨ok, b'⟩, response⟩ := total phase q b
    obtain ⟨kept, final, next⟩ := ih b'
    exact ⟨if ok then q :: kept else kept, final, by simp [retain, response, next]⟩

-- Every non-final pass removes at least one occurrence. One final pass
-- checks stability, even for an empty initial conjunction.
theorem rounds_terminate (L : Loop S Q) (ask : Query Q B) (total : Total ask)
    {fuel : Nat} (current : List Q) (b : B) (enough : current.length < fuel) :
    ∃ kept final, rounds ask fuel current b = some (kept, final) := by
  induction fuel generalizing current b with
  | zero => omega
  | succ fuel ih =>
    obtain ⟨kept, b', run⟩ := retain_total ask total (some current) current b
    by_cases stable : kept.length = current.length
    · exact ⟨current, b', by simp [rounds, run, stable]⟩
    · have le := (retain_spec L ask _ run).sub.length_le
      simpa [rounds, run, stable] using ih kept b' (by omega)

theorem infer_terminates (L : Loop S Q) (ask : Query Q B) (total : Total ask)
    (seed : List Q) (b : B) : ∃ kept final, infer ask seed b = some (kept, final) := by
  obtain ⟨current, b', initial⟩ := retain_total ask total none seed b
  simpa [infer, initial] using rounds_terminate L ask total current b' (Nat.lt_succ_self _)

-- Every inductive competitor contained in the current family still holds
-- under its stronger conjunction. The next round must use the weaker
-- surviving conjunction to check all backedges again.
theorem competitor_survives {L : Loop S Q} {ask : Query Q B} (complete : Complete L ask)
    {current kept rival : List Q} (pass : Filtered L ask (some current) current kept)
    (subset : rival ⊆ current) (inv : InductiveFamily L rival) : rival ⊆ kept := by
  intro q member
  apply pass.retained complete q (subset member)
  intro s t facts edge
  exact (inv q member).2 s t (fun x hx => facts x (subset hx)) edge

structure Candidates (L : Loop S Q) (ask : Query Q B) (seed kept : List Q) : Prop where
  sub : kept.Sublist seed
  entry : Sound L ask → ∀ q ∈ kept, Valid L none q
  greatest : Complete L ask → ∀ rival ⊆ seed, InductiveFamily L rival → rival ⊆ kept

structure Solution (L : Loop S Q) (ask : Query Q B) (seed kept : List Q) : Prop
    extends Candidates L ask seed kept where
  invariant : Sound L ask → InductiveFamily L kept

theorem rounds_spec (L : Loop S Q) (ask : Query Q B)
    {seed current kept : List Q} {fuel : Nat} {b final : B}
    (initial : Candidates L ask seed current)
    (run : rounds ask fuel current b = some (kept, final)) : Solution L ask seed kept := by
  induction fuel generalizing current b with
  | zero => simp [rounds] at run
  | succ fuel ih =>
    cases answer : retain ask (some current) current b with
    | none => simp [rounds, answer] at run
    | some pair =>
      obtain ⟨next, b'⟩ := pair
      have pass := retain_spec L ask _ answer
      by_cases stable : next.length = current.length
      · have eq := pass.sub.eq_of_length stable
        subst next
        simp [rounds, answer] at run
        obtain ⟨rfl, rfl⟩ := run
        exact ⟨initial, fun sound q mem =>
          ⟨initial.entry sound q mem, pass.confirmed sound q mem⟩⟩
      · simp [rounds, answer, stable] at run
        apply ih _ run
        refine ⟨pass.sub.trans initial.sub, ?_, ?_⟩
        · intro sound q mem
          exact initial.entry sound q (pass.sub.subset mem)
        · intro complete rival subset inv
          exact competitor_survives complete pass (initial.greatest complete rival subset inv) inv

theorem infer_spec (L : Loop S Q) (ask : Query Q B) {seed kept : List Q} {b final : B}
    (run : infer ask seed b = some (kept, final)) : Solution L ask seed kept := by
  cases answer : retain ask none seed b with
  | none => simp [infer, answer] at run
  | some pair =>
    obtain ⟨current, b'⟩ := pair
    have initial := retain_spec L ask _ answer
    simp [infer, answer] at run
    apply rounds_spec L ask _ run
    refine ⟨initial.sub, initial.confirmed, ?_⟩
    intro complete rival subset inv q member
    exact initial.retained complete q (subset member) (inv q member).1

theorem greatest_inductive_subset {L : Loop S Q} {ask : Query Q B}
    (sound : Sound L ask) (complete : Complete L ask) (total : Total ask)
    (seed : List Q) (b : B) :
    ∃ kept final, infer ask seed b = some (kept, final) ∧ kept.Sublist seed ∧
      InductiveFamily L kept ∧
      ∀ rival ⊆ seed, InductiveFamily L rival → rival ⊆ kept := by
  obtain ⟨kept, final, run⟩ := infer_terminates L ask total seed b
  have spec := infer_spec L ask run
  exact ⟨kept, final, run, spec.sub, spec.invariant sound, spec.greatest complete⟩

-- Encode unbounded finite prefixes, including entry without any iterations.
inductive Reaches (L : Loop S Q) : S → Prop
  | initial {s} : L.entry s → Reaches L s
  | step {s t} : Reaches L s → L.back s t → Reaches L t

-- No completeness or totality premise. An unanswered query propagates
-- none, and a conservative rejection may discard useful information.
theorem trace_sound {L : Loop S Q} {ask : Query Q B} (sound : Sound L ask)
    {seed kept : List Q} {b final : B} (run : infer ask seed b = some (kept, final))
    {s : S} (reach : Reaches L s) : Models L kept s := by
  have inv := (infer_spec L ask run).invariant sound
  induction reach with
  | initial start => exact fun q mem => (inv q mem).1 _ start
  | step _ edge ih => exact fun q mem => (inv q mem).2 _ _ ih edge

theorem infinite_trace {L : Loop S Q} {ask : Query Q B} (sound : Sound L ask)
    {seed kept : List Q} {b final : B} (run : infer ask seed b = some (kept, final))
    (path : Nat → S) (start : L.entry (path 0))
    (edges : ∀ i, L.back (path i) (path (i + 1))) (n : Nat) : Models L kept (path n) := by
  apply trace_sound sound run
  induction n with
  | zero => exact .initial start
  | succ i ih => exact .step ih (edges i)

-- Exit relates a header to the state *after* running a false guard. The
-- source guard may itself write locals, so those states need not coincide.
theorem exit_sound {T : Type} {L : Loop S Q} {ask : Query Q B} (sound : Sound L ask)
    {seed kept : List Q} {b final : B} (run : infer ask seed b = some (kept, final))
    (exit : S → T → Prop) (post : T → Prop)
    (checked : ∀ s t, Models L kept s → exit s t → post t)
    {s : S} {t : T} (reach : Reaches L s) (leaves : exit s t) : post t :=
  checked s t (trace_sound sound run reach) leaves

-- prove_order scans the words from the highest bit, querying every first
-- difference and finally the remaining equal prefix. Interpret each input
-- bit as a Boolean function of the valuation.
abbrev BitPair (S : Type) := (S → Bool) × (S → Bool)

def different (p : BitPair S) (s : S) : Bool :=
  (!p.1 s && p.2 s) || (p.1 s && !p.2 s)

theorem different_iff (p : BitPair S) (s : S) : different p s = true ↔ p.1 s ≠ p.2 s := by
  unfold different
  cases p.1 s <;> cases p.2 s <;> decide

abbrev Check (S B : Type) := (S → Prop) → B → Option (Bool × B)

def proveOrder (check : Check S B) : List (BitPair S) → (S → Prop) → B → Option (Bool × B)
  | [], live, b => check live b
  | p :: ps, live, b => do
    let (ok, b') ← check (fun s => live s ∧ different p s = true) b
    if ok then proveOrder check ps (fun s => live s ∧ different p s = false) b'
    else return (false, b')

-- Each branch is checked under precisely its reach mask. Failure or fuel
-- exhaustion in an unexamined suffix cannot justify a positive response.
theorem prove_order_sound {check : Check S B} {goal : S → Prop}
    (sound : ∀ live b b', check live b = some (true, b') → ∀ s, live s → goal s)
    (bits : List (BitPair S)) {live : S → Prop} {b final : B}
    (run : proveOrder check bits live b = some (true, final)) : ∀ s, live s → goal s := by
  induction bits generalizing b live with
  | nil => exact sound _ _ _ run
  | cons p ps ih =>
    cases ans : check (fun s => live s ∧ different p s = true) b with
    | none => simp [proveOrder, ans] at run
    | some pair =>
      obtain ⟨ok, b'⟩ := pair
      cases ok <;> simp [proveOrder, ans] at run
      intro s hs
      cases h : different p s with
      | false => exact ih run s ⟨hs, h⟩
      | true => exact sound _ _ _ ans s ⟨hs, h⟩

theorem prove_order_complete {check : Check S B} {goal : S → Prop}
    (complete : ∀ live b b', check live b = some (false, b') → ¬∀ s, live s → goal s)
    (bits : List (BitPair S)) {live : S → Prop} {b final : B}
    (run : proveOrder check bits live b = some (false, final)) : ¬∀ s, live s → goal s := by
  induction bits generalizing b live final with
  | nil => exact complete _ _ _ run
  | cons p ps ih =>
    cases ans : check (fun s => live s ∧ different p s = true) b with
    | none => simp [proveOrder, ans] at run
    | some pair =>
      obtain ⟨ok, b'⟩ := pair
      cases ok <;> simp [proveOrder, ans] at run
      · exact fun all => complete _ _ _ ans (fun s hs => all s hs.1)
      · exact fun all => ih run (fun s hs => all s hs.1)

theorem prove_order_total {check : Check S B}
    (total : ∀ live b, ∃ response, check live b = some response)
    (bits : List (BitPair S)) (live : S → Prop) (b : B) :
    ∃ response, proveOrder check bits live b = some response := by
  induction bits generalizing live b with
  | nil => exact total live b
  | cons p ps ih =>
    obtain ⟨⟨ok, b'⟩, ans⟩ := total (fun s => live s ∧ different p s = true) b
    cases ok with
    | false => exact ⟨(false, b'), by simp [proveOrder, ans]⟩
    | true => simpa [proveOrder, ans] using ih (fun s => live s ∧ different p s = false) b'

-- An encoding interprets wires on valuations V. It may use an empty list
-- of bits for a direct query. State projection is at the end of the edge.
variable {V : Type}

structure Encoding (S Q V B : Type) where
  live : Option (List Q) → V → Prop
  state : Option (List Q) → V → S
  goal : Option (List Q) → Q → V → Prop
  bits : Option (List Q) → Q → List (BitPair V)
  check : Option (List Q) → Q → Check V B

def EndState (L : Loop S Q) : Option (List Q) → S → Prop
  | none, t => L.entry t
  | some current, t => ∃ s, Models L current s ∧ L.back s t

theorem valid_iff (L : Loop S Q) (phase : Option (List Q)) (q : Q) :
    Valid L phase q ↔ ∀ t, EndState L phase t → L.holds q t := by
  cases phase with
  | none => exact Iff.rfl
  | some current =>
    constructor
    · rintro h t ⟨s, facts, edge⟩
      exact h s t facts edge
    · exact fun h s t facts edge => h t ⟨s, facts, edge⟩

def Encoding.ask (E : Encoding S Q V B) : Query Q B :=
  fun phase q => proveOrder (E.check phase q) (E.bits phase q) (E.live phase)

-- Soundness allows overapproximated reachability. It needs a valuation
-- for every semantic edge, including those opened by removing a qualifier.
structure Covers (L : Loop S Q) (E : Encoding S Q V B) : Prop where
  witness : ∀ phase t, EndState L phase t → ∃ v, E.live phase v ∧ E.state phase v = t
  interprets : ∀ phase q v, E.live phase v → E.goal phase q v → L.holds q (E.state phase v)
  replay : ∀ phase q mask b b', E.check phase q mask b = some (true, b') →
    ∀ v, mask v → E.goal phase q v

-- Maximality additionally excludes spurious reachable valuations and
-- false negative solver responses.
structure Precise (L : Loop S Q) (E : Encoding S Q V B) : Prop where
  represented : ∀ phase v, E.live phase v → EndState L phase (E.state phase v)
  reflects : ∀ phase q v, E.live phase v → L.holds q (E.state phase v) → E.goal phase q v
  refutes : ∀ phase q mask b b', E.check phase q mask b = some (false, b') →
    ¬∀ v, mask v → E.goal phase q v

theorem encoding_sound {L : Loop S Q} {E : Encoding S Q V B} (h : Covers L E) :
    Sound L E.ask := by
  intro phase q b b' result
  apply (valid_iff L phase q).mpr
  intro t reached
  obtain ⟨v, live, rfl⟩ := h.witness phase t reached
  exact h.interprets phase q v live
    (prove_order_sound (h.replay phase q) (E.bits phase q) result v live)

theorem encoding_complete {L : Loop S Q} {E : Encoding S Q V B} (h : Precise L E) :
    Complete L E.ask := by
  intro phase q b b' result valid
  apply prove_order_complete (h.refutes phase q) (E.bits phase q) result
  intro v live
  exact h.reflects phase q v live ((valid_iff L phase q).mp valid _ (h.represented phase v live))

theorem encoded_trace_sound {L : Loop S Q} {E : Encoding S Q V B}
    (cover : Covers L E) {seed kept : List Q} {b final : B}
    (run : infer E.ask seed b = some (kept, final)) {s : S} (reach : Reaches L s) :
    Models L kept s :=
  trace_sound (encoding_sound cover) run reach

theorem encoded_greatest {L : Loop S Q} {E : Encoding S Q V B}
    (cover : Covers L E) (precise : Precise L E)
    (total : ∀ phase q mask b, ∃ response, E.check phase q mask b = some response)
    (seed : List Q) (b : B) :
    ∃ kept final, infer E.ask seed b = some (kept, final) ∧ kept.Sublist seed ∧
      InductiveFamily L kept ∧
      ∀ rival ⊆ seed, InductiveFamily L rival → rival ⊆ kept := by
  apply greatest_inductive_subset (encoding_sound cover) (encoding_complete precise) _ seed b
  intro phase q budget
  exact prove_order_total (total phase q) (E.bits phase q) (E.live phase) budget

end Vesper.LoopQualifiers
