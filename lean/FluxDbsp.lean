import Std

/-!
Handwritten exact-integer model, checked by Lean 4.35. This is not an extractor
or a proof of the Vesper implementation, bounded arithmetic, compiler or persistence.
The bilinear identity applies pointwise to join contributions; finite support,
row semantics and transactional machine execution are checked by the replays
and the live Kafka test.
-/
namespace Vesper.FluxDbsp

theorem bilinear_join_exact (a b da db : Int) :
    a * b + (da * b + a * db + da * db) = (a + da) * (b + db) := by
  simp [Int.add_mul, Int.mul_add, Int.add_assoc, Int.add_left_comm, Int.add_comm]

theorem retraction_cancels (w : Int) : w + (-w) = 0 := by omega

theorem integrate_delta (previous current : Int) :
    previous + (current - previous) = current := by omega

theorem frontier_chain_monotonic (t0 t1 t2 : Int)
    (h01 : t0 ≤ t1) (h12 : t1 ≤ t2) : t0 ≤ t2 := by omega

/-- A published bound respects every live hold, not only a chosen ticket. -/
def respects (watermark : Int) (holds : List Int) : Prop :=
  ∀ t ∈ holds, watermark ≤ t

theorem advance_preserves_live_bound (watermark old next : Int) (rest : List Int)
    (h : respects watermark (old :: rest)) (advance : old ≤ next) :
    respects watermark (next :: rest) := by
  intro t ht
  simp only [List.mem_cons] at ht
  rcases ht with rfl | ht
  · have h_old := h old (by simp)
    omega
  · exact h t (by simp [ht])

theorem retirement_preserves_live_bound (watermark old : Int) (rest : List Int)
    (h : respects watermark (old :: rest)) : respects watermark rest := by
  intro t ht
  exact h t (by simp [ht])

#print axioms bilinear_join_exact
#print axioms retraction_cancels
#print axioms integrate_delta
#print axioms frontier_chain_monotonic
#print axioms advance_preserves_live_bound
#print axioms retirement_preserves_live_bound
/-!
## Durable checkpoint, replay and partitioned execution (wave six)

A model of a deterministic incremental executor as a step function
`step : S → I → S × O`. `run` folds it over an input log and collects outputs.
A checkpoint is an encoding of the state after a prefix; restore is a partial
decoder that accepts every honest encoding (`dec (enc s) = some s`) and is
transactional: a rejected image leaves the live state unchanged. These are
statements about this model only, not about the Vesper executor, its byte
format, the content-addressed store, SimPulse or the cluster protocol.
-/

/-- Fold a deterministic step over an input log, collecting outputs. -/
def run {S I O : Type} (step : S → I → S × O) (s : S) (inputs : List I) : S × List O :=
  inputs.foldr (fun input replayTail state =>
    let (next, output) := step state input
    let (final, outputs) := replayTail next
    (final, output :: outputs)) (fun state => (state, [])) s

@[simp] theorem run_nil {S I O : Type} (step : S → I → S × O) (s : S) :
    run step s [] = (s, []) := rfl

@[simp] theorem run_cons {S I O : Type} (step : S → I → S × O) (s : S) (i : I)
    (inputs : List I) :
    run step s (i :: inputs) =
      ((run step (step s i).1 inputs).1, (step s i).2 :: (run step (step s i).1 inputs).2) := by
  simp only [run, List.foldr_cons]

theorem run_append {S I O : Type} (step : S → I → S × O) (s : S) (xs ys : List I) :
    run step s (xs ++ ys) =
      ((run step (run step s xs).1 ys).1,
       (run step s xs).2 ++ (run step (run step s xs).1 ys).2) := by
  induction xs generalizing s with
  | nil => simp
  | cons x xs ih => simp [ih]

/-- Transactional restore: a rejected image keeps the live state. -/
def restore {S C : Type} (dec : C → Option S) (image : C) (live : S) : S :=
  (dec image).getD live

theorem restore_rejected_keeps_live {S C : Type} (dec : C → Option S) (image : C) (live : S)
    (h : dec image = none) : restore dec image live = live := by
  simp [restore, h]

/-- Restoring the checkpoint taken after the first `k` inputs and replaying the
remaining inputs reaches the uninterrupted final state, and the outputs
emitted before the checkpoint followed by the replayed outputs are exactly the
uninterrupted outputs (exactly-once output across the crash). -/
theorem restore_replay_eq_uninterrupted {S I O C : Type}
    (step : S → I → S × O) (enc : S → C) (dec : C → Option S)
    (honest : ∀ s, dec (enc s) = some s) (s0 crashed : S) (xs : List I) (k : Nat) :
    let ck := enc (run step s0 (xs.take k)).1
    let resumed := run step (restore dec ck crashed) (xs.drop k)
    resumed.1 = (run step s0 xs).1 ∧
      (run step s0 (xs.take k)).2 ++ resumed.2 = (run step s0 xs).2 := by
  have h := run_append step s0 (xs.take k) (xs.drop k)
  rw [List.take_append_drop] at h
  simp only [restore, honest, Option.getD_some]
  constructor
  · rw [h]
  · rw [h]

/-- Any number of crashes, each recovering from the same committed checkpoint
(whatever the live state was), still ends in the uninterrupted state. -/
theorem repeated_recovery_eq_uninterrupted {S I O C : Type}
    (step : S → I → S × O) (enc : S → C) (dec : C → Option S)
    (honest : ∀ s, dec (enc s) = some s) (s0 : S) (xs : List I) (k : Nat)
    (crashes : List S) :
    let ck := enc (run step s0 (xs.take k)).1
    let recovered := crashes.foldl (fun _ crashed => restore dec ck crashed) (restore dec ck s0)
    (run step recovered (xs.drop k)).1 = (run step s0 xs).1 := by
  have h := run_append step s0 (xs.take k) (xs.drop k)
  rw [List.take_append_drop] at h
  have fold : ∀ (l : List S),
      l.foldl (fun _ crashed => restore dec (enc (run step s0 (xs.take k)).1) crashed)
        (run step s0 (xs.take k)).1 = (run step s0 (xs.take k)).1 := by
    intro l
    induction l with
    | nil => rfl
    | cons c cs ih => simpa [List.foldl, restore, honest] using ih
  simp only [restore, honest, Option.getD_some] at fold ⊢
  rw [fold, h]

/-- Z-sets as finitely supported functions are modelled as total functions;
`zsum` adds a list of worker-local Z-sets pointwise. -/
def zsum {α : Type} (parts : List (α → Int)) (a : α) : Int :=
  parts.foldr (fun part total => part a + total) 0

@[simp] theorem zsum_nil {α : Type} (a : α) : zsum [] a = 0 := rfl

@[simp] theorem zsum_cons {α : Type} (f : α → Int) (fs : List (α → Int)) (a : α) :
    zsum (f :: fs) a = f a + zsum fs a := rfl

/-- A linear (additive, zero-preserving) operator commutes with the sum of
worker partitions: summing worker outputs equals the single-worker output. -/
theorem linear_distributes_over_partitions {α β : Type}
    (L : (α → Int) → β → Int)
    (additive : ∀ f g, L (fun a => f a + g a) = fun b => L f b + L g b)
    (zero : L (fun _ => 0) = fun _ => 0) (parts : List (α → Int)) :
    L (zsum parts) = zsum (parts.map L) := by
  induction parts with
  | nil => exact zero
  | cons f fs ih =>
    show L (fun a => f a + zsum fs a) = fun b => L f b + zsum (fs.map L) b
    rw [additive, ih]

/-- Co-partitioned join, pointwise on one key: if every row with key `k`
lives on exactly one worker `w` of a duplicate-free worker list, the sum of
per-worker join contributions for `k` equals the join of the summed inputs. -/
theorem copartitioned_join_key {W : Type} [DecidableEq W] (ws : List W) (nodup : ws.Nodup)
    (w : W) (hw : w ∈ ws) (a b : W → Int)
    (onlyA : ∀ v, v ≠ w → a v = 0) (onlyB : ∀ v, v ≠ w → b v = 0) :
    ws.foldr (fun v acc => a v * b v + acc) 0 =
      (ws.foldr (fun v acc => a v + acc) 0) * (ws.foldr (fun v acc => b v + acc) 0) := by
  have single : ∀ (f : W → Int), (∀ v, v ≠ w → f v = 0) →
      ws.foldr (fun v acc => f v + acc) 0 = f w := by
    intro f hf
    have key : ∀ (l : List W), l.Nodup →
        l.foldr (fun v acc => f v + acc) 0 = if w ∈ l then f w else 0 := by
      intro l hl
      induction l with
      | nil => simp
      | cons x xs ih =>
        have hx : x ∉ xs := (List.nodup_cons.mp hl).1
        have ih := ih (List.nodup_cons.mp hl).2
        simp only [List.foldr, ih, List.mem_cons]
        by_cases hxw : x = w
        · subst hxw; simp [hx]
        · have : f x = 0 := hf x hxw
          by_cases hw : w ∈ xs
          · simp [this, hw]
          · simp [this, hw, Ne.symm hxw]
    rw [key ws nodup]
    simp [hw]
  rw [single a onlyA, single b onlyB, single (fun v => a v * b v)]
  intro v hv
  simp [onlyA v hv]

#print axioms run_append
#print axioms restore_rejected_keeps_live
#print axioms restore_replay_eq_uninterrupted
#print axioms repeated_recovery_eq_uninterrupted
#print axioms linear_distributes_over_partitions
#print axioms copartitioned_join_key

/-!
## Sources, spines, rescaling and unaligned checkpoints (wave seven)

Again statements about models only: `zsum` sums worker-local or batch Z-sets
modelled as total functions; `restrict r w f` keeps the rows a routing
function `r` sends to worker `w`; `run` is the deterministic step fold above.
Nothing here is a theorem about the durable spine format, the Quarry sink, the
input log, SimPulse or the cluster protocol.
-/

theorem zsum_append {α : Type} (xs ys : List (α → Int)) (a : α) :
    zsum (xs ++ ys) a = zsum xs a + zsum ys a := by
  induction xs with
  | nil => simp [zsum]
  | cons f fs ih =>
    show f a + zsum (fs ++ ys) a = f a + zsum fs a + zsum ys a
    rw [ih, Int.add_assoc]

/-- Appending the batch `current - sum spine` makes the spine sum `current`. -/
theorem spine_append_delta {α : Type} (spine : List (α → Int)) (current : α → Int) (a : α) :
    zsum (spine ++ [fun x => current x - zsum spine x]) a = current a := by
  rw [zsum_append]
  simp only [zsum_cons, zsum_nil]
  omega

/-- Compaction: merging two adjacent batches preserves the spine sum. -/
theorem spine_merge_preserves_sum {α : Type} (pre post : List (α → Int)) (f g : α → Int)
    (a : α) :
    zsum (pre ++ f :: g :: post) a = zsum (pre ++ (fun x => f x + g x) :: post) a := by
  rw [zsum_append, zsum_append]
  simp only [zsum_cons]
  omega

/-- Rows of `f` that `r` routes to worker `w`. -/
def restrict {α W : Type} [DecidableEq W] (r : α → W) (w : W) (f : α → Int) : α → Int :=
  fun a => if r a = w then f a else 0

/-- Routing over a duplicate-free worker list that contains every target
loses and duplicates nothing: the restricted parts sum to the whole. -/
theorem restrict_parts_sum {α W : Type} [DecidableEq W] (r : α → W) (ws : List W)
    (nodup : ws.Nodup) (total : ∀ a, r a ∈ ws) (f : α → Int) (a : α) :
    zsum (ws.map fun w => restrict r w f) a = f a := by
  have key : ∀ (l : List W), l.Nodup →
      zsum (l.map fun w => restrict r w f) a = if r a ∈ l then f a else 0 := by
    intro l hl
    induction l with
    | nil => simp [zsum]
    | cons x xs ih =>
      have hx : x ∉ xs := (List.nodup_cons.mp hl).1
      have ih := ih (List.nodup_cons.mp hl).2
      show restrict r x f a + zsum (xs.map fun w => restrict r w f) a = _
      rw [ih]
      by_cases h : r a = x
      · subst h; simp [restrict, hx]
      · by_cases hm : r a ∈ xs
        · simp [restrict, h, hm]
        · simp [restrict, h, hm]
  rw [key ws nodup]
  simp [total a]

/-- Rescaling: whatever the old partition was, routing the sum of the old
parts with a new routing yields new parts with the same global sum. -/
theorem rescale_preserves_global {α W : Type} [DecidableEq W] (old : List (α → Int))
    (r : α → W) (ws : List W) (nodup : ws.Nodup) (total : ∀ a, r a ∈ ws) (a : α) :
    zsum (ws.map fun w => restrict r w (zsum old)) a = zsum old a :=
  restrict_parts_sum r ws nodup total (zsum old) a

/-- After an exchange by key, every row a worker holds routes to it. -/
theorem exchange_places_rows {α W : Type} [DecidableEq W] (r : α → W) (w : W)
    (f : α → Int) (a : α) (h : restrict r w f a ≠ 0) : r a = w := by
  by_cases hr : r a = w
  · exact hr
  · simp [restrict, hr] at h

/-- Unaligned checkpoint: a snapshot after `k` inputs plus the channel state
(inputs `k` up to `b`) replays to the state after `b` inputs, and the
replayed outputs are exactly the ones between the snapshot and the barrier. -/
theorem channel_replay_reaches_barrier {S I O : Type} (step : S → I → S × O) (s0 : S)
    (xs : List I) (k b : Nat) (hk : k ≤ b) :
    run step (run step s0 (xs.take k)).1 ((xs.take b).drop k) =
      ((run step s0 (xs.take b)).1,
        (run step s0 (xs.take b)).2.drop (run step s0 (xs.take k)).2.length) := by
  have split : xs.take b = xs.take k ++ (xs.take b).drop k := by
    have : xs.take k = (xs.take b).take k := by
      rw [List.take_take, Nat.min_eq_left hk]
    rw [this, List.take_append_drop]
  have h := run_append step s0 (xs.take k) ((xs.take b).drop k)
  rw [← split] at h
  rw [h]
  simp

#print axioms zsum_append
#print axioms spine_append_delta
#print axioms spine_merge_preserves_sum
#print axioms restrict_parts_sum
#print axioms rescale_preserves_global
#print axioms exchange_places_rows
#print axioms channel_replay_reaches_barrier

/-!
## Live rescaling and the Kafka output fence (wave eight)

Models only: `restrict` and `zsum` as above, lists of records as lists. These
are not theorems about the migration messages, SimPulse, the Kafka client or a
broker.
-/

/-- In-band migration: a new worker that sums the parts every old worker
sends it (each old worker's rows the new routing gives it) holds exactly
the new routing's share of the global state. -/
theorem migration_assembles_owner {α W : Type} [DecidableEq W] (r : α → W) (j : W)
    (old : List (α → Int)) (a : α) :
    zsum (old.map (restrict r j)) a = restrict r j (zsum old) a := by
  induction old with
  | nil => simp [zsum, restrict]
  | cons f fs ih =>
    show restrict r j f a + zsum (fs.map (restrict r j)) a = restrict r j (zsum (f :: fs)) a
    rw [ih]
    by_cases h : r a = j
    · simp [restrict, h, zsum]
    · simp [restrict, h]

/-- Live rescaling loses and duplicates nothing: the states the new workers
assemble from migrated parts sum to the old global state. -/
theorem migration_preserves_global {α W : Type} [DecidableEq W] (old : List (α → Int))
    (r : α → W) (ws : List W) (nodup : ws.Nodup) (total : ∀ a, r a ∈ ws) (a : α) :
    zsum (ws.map fun j => zsum (old.map (restrict r j))) a = zsum old a := by
  have : (ws.map fun j => zsum (old.map (restrict r j))) =
      ws.map fun j => restrict r j (zsum old) := by
    apply List.map_congr_left
    intro j _
    funext x
    exact migration_assembles_owner r j old x
  rw [this]
  exact restrict_parts_sum r ws nodup total (zsum old) a

/-- Output fence: if a partition holds any prefix of the committed record
sequence (a crash or an ambiguous produce left it there), publishing the
records after that prefix makes the partition exactly the sequence. -/
theorem fenced_publish_exactly_once {R : Type} (committed : List R) (n : Nat) :
    committed.take n ++ committed.drop (committed.take n).length = committed := by
  by_cases h : n ≤ committed.length
  · rw [List.length_take, Nat.min_eq_left h, List.take_append_drop]
  · have : committed.length ≤ n := by omega
    rw [List.take_of_length_le this, List.drop_length, List.append_nil]

#print axioms migration_assembles_owner
#print axioms migration_preserves_global
#print axioms fenced_publish_exactly_once
/-!
## Per-bin migration and Kafka transactions (wave nine)

Models only: a routing is a function from rows (or their bins) to workers,
states are `α → Int`, a Kafka partition is a list of transactions with a
commit flag, and a `read_committed` reader sees the records of committed
transactions in log order. These are not theorems about the Vesper code,
the Kafka wire protocol or a broker.
-/

/-- A worker none of whose bins change owner in a step holds the same rows
under both routings, so its checkpoint at the barrier is reused unchanged. -/
theorem untouched_worker_keeps_state {α W : Type} [DecidableEq W] (old new : α → W) (w : W)
    (same : ∀ a, old a = w ↔ new a = w) (f : α → Int) :
    restrict old w f = restrict new w f := by
  funext a
  by_cases h : old a = w
  · have h' : new a = w := (same a).mp h
    simp [restrict, h, h']
  · have h' : ¬ new a = w := fun e => h ((same a).mpr e)
    simp [restrict, h, h']

/-- A per-bin step: the new owner `j` keeps its own rows that stay and adds
the rows every old owner sends it, which is exactly its share of the
global state under the new routing. -/
theorem bin_step_assembles_owner {α W : Type} [DecidableEq W] (old new : α → W) (j : W)
    (ws : List W) (nodup : ws.Nodup) (total : ∀ a, old a ∈ ws) (f : α → Int) (a : α) :
    zsum (ws.map fun i => restrict new j (restrict old i f)) a = restrict new j f a := by
  have h := migration_assembles_owner new j (ws.map fun i => restrict old i f) a
  rw [List.map_map] at h
  have hs : zsum (ws.map fun i => restrict old i f) = f := by
    funext x
    exact restrict_parts_sum old ws nodup total f x
  rw [hs] at h
  exact h

/-- One migration step under routing `r`: new owner `j` sums what every
old worker `i` sends it (`i`'s rows that `r` gives `j`). -/
def reroute {α W : Type} [DecidableEq W] (ws : List W) (r : α → W) (parts : W → α → Int) :
    W → α → Int :=
  fun j => zsum (ws.map fun i => restrict r j (parts i))

/-- A sequence of steps, applied in order (gradual migration). -/
def migrate {α W : Type} [DecidableEq W] (ws : List W) (steps : List (α → W))
    (parts : W → α → Int) : W → α → Int :=
  steps.foldl (fun current route => reroute ws route current) parts

/-- Gradual migration loses and duplicates nothing: after any number of
steps, each re-routing the previous step's parts, the parts still sum to
the original global state. -/
theorem gradual_steps_preserve_global {α W : Type} [DecidableEq W] (ws : List W)
    (nodup : ws.Nodup) (steps : List (α → W)) (total : ∀ r ∈ steps, ∀ a, r a ∈ ws)
    (parts : W → α → Int) (a : α) :
    zsum (ws.map (migrate ws steps parts)) a = zsum (ws.map parts) a := by
  induction steps generalizing parts with
  | nil => rfl
  | cons r rs ih =>
    show zsum (ws.map (migrate ws rs (reroute ws r parts))) a = _
    rw [ih (fun r' h => total r' (List.mem_cons_of_mem r h))]
    have step : ws.map (reroute ws r parts) = ws.map fun j => restrict r j (zsum (ws.map parts)) := by
      apply List.map_congr_left
      intro j _
      funext x
      have h := migration_assembles_owner r j (ws.map parts) x
      rw [List.map_map] at h
      exact h
    rw [step]
    exact restrict_parts_sum r ws nodup (total r (List.mem_cons_self ..)) _ a

/-- What a `read_committed` reader sees: committed transactions' records. -/
def visible {R : Type} (log : List (Bool × List R)) : List R :=
  (log.filter (·.1)).flatMap (·.2)

theorem visible_append {R : Type} (xs ys : List (Bool × List R)) :
    visible (xs ++ ys) = visible xs ++ visible ys := by
  simp [visible, List.filter_append, List.flatMap_append]

/-- An aborted transaction (a fenced zombie's, or one a restart aborts)
adds nothing a `read_committed` reader sees. -/
theorem aborted_is_invisible {R : Type} (log : List (Bool × List R)) (rs : List R) :
    visible (log ++ [(false, rs)]) = visible log := by
  rw [visible_append]
  simp [visible]

/-- Transactional exactly-once: the sink commits epoch `k`'s records and its
progress (`k + 1`) in one transaction. A restart reads the committed
progress `n`, aborts whatever the dead incarnation left open, and resumes at
epoch `n`; the reader then sees every epoch's records once, in order. -/
theorem transactional_resume_exactly_once {R : Type} (epochs : List (List R)) (n : Nat)
    (zombies : List (List R)) :
    visible ((epochs.take n).map (true, ·) ++ zombies.map (false, ·) ++
      (epochs.drop n).map (true, ·)) = epochs.flatten := by
  have hz : visible (zombies.map (fun z => (false, z))) = [] := by
    induction zombies with
    | nil => rfl
    | cons z zs ih =>
      have : (z :: zs).map (fun z => (false, z)) = [(false, z)] ++ zs.map (fun z => (false, z)) :=
        rfl
      rw [this, visible_append, ih]
      rfl
  have hc : ∀ (l : List (List R)), visible (l.map (fun e => (true, e))) = l.flatten := by
    intro l
    induction l with
    | nil => rfl
    | cons e es ih =>
      have : (e :: es).map (fun e => (true, e)) = [(true, e)] ++ es.map (fun e => (true, e)) :=
        rfl
      rw [this, visible_append, ih]
      simp [visible]
  rw [visible_append, visible_append, hz, hc, hc, List.append_nil, ← List.flatten_append,
    List.take_append_drop]

#print axioms untouched_worker_keeps_state
#print axioms bin_step_assembles_owner
#print axioms gradual_steps_preserve_global
#print axioms visible_append
#print axioms aborted_is_invisible
#print axioms transactional_resume_exactly_once
end Vesper.FluxDbsp
