namespace Lookup.Vesper.InternerProof
open LookupEquations

/-- Block counts from the probe head to the insertion, long comparison,
    and the two collision backedges, respectively. -/
def probeInsertCost : Nat := 2
def probeCompareCost : Nat := 7
def probeUnequalCost : Nat := 9
def probeCheckedCost : Nat := 11

noncomputable def probeFuel (t : Tokens) (b : Array UInt8) (p stop w h key mask i : UInt64)
    (kind : UInt8) (depth : Nat) :=
  «$block_intern_4$fuel» (m := Option) depth h key mask i (stop-p) b stop kind p t w

theorem probe_fresh_step (t : Tokens) (b : Array UInt8) (p stop w h key mask i : UInt64)
    (kind : UInt8) (n : Nat) (empty : slotTag t i = 0) :
    probeFuel t b p stop w h key mask i kind (n+probeInsertCost) =
      («intern_new$fuel» (m := Option) n t b p stop kind w h (slotOffset i)).map (freshFields t) := by
  rw [probeFuel, probeInsertCost, «$block_intern_4$fuel»]
  unfold slotTag slotOffset at empty
  simp only [empty, beq_self_eq_true, ite_true, «$block_intern_6$fuel»]
  unfold slotOffset
  cases «intern_new$fuel» (m := Option) n t b p stop kind w h (shl i 1) <;> rfl

theorem probe_miss (t : Tokens) (b : Array UInt8) (p stop w h key mask i : UInt64)
    (kind : UInt8) (n : Nat) (used : slotTag t i ≠ 0)
    (unmatched : ¬(tagKey (slotTag t i) = key ∧ slotPrefix t i = w)) :
    probeFuel t b p stop w h key mask i kind (n+probeUnequalCost) =
      probeFuel t b p stop w h key mask ((i+1) &&& mask) kind n := by
  rw [probeFuel, probeUnequalCost, «$block_intern_4$fuel»]
  unfold slotPrefix tagKey slotTag slotOffset at unmatched
  unfold slotTag slotOffset at used
  simp only [beq_iff_eq, used, ite_false, «$block_intern_7$fuel», «$block_intern_8$fuel»,
    show UInt64.ofInt (Int.ofNat (UInt32.toNat 40) % 64) = keyShift.toUInt64 by decide]
  split
  · rename_i eq
    have miss := fun h => unmatched ⟨eq,h⟩
    simp only [«$block_intern_10$fuel», beq_iff_eq, ite_eq_right miss, «$block_intern_12$fuel»]
    rfl
  · rfl

def probeSlack := probeCheckedCost - probeCompareCost

theorem probe_compare (t : Tokens) (b : Array UInt8) (p stop w h key mask i : UInt64)
    (kind : UInt8) (n : Nat) (used : slotTag t i ≠ 0)
    (matched : tagKey (slotTag t i) = key ∧ slotPrefix t i = w) :
    probeFuel t b p stop w h key mask i kind (n+probeCheckedCost) = (do
      let same ← if stop-p ≤ scanWidth then some true
        else «same_symbol$fuel» (m := Option) (n+probeSlack) t b (slotTag t i) p (stop-p)
      if same then some (slotTag t i, t)
      else probeFuel t b p stop w h key mask ((i+1) &&& mask) kind n) := by
  rw [probeFuel, probeCheckedCost, «$block_intern_4$fuel»]
  unfold slotPrefix tagKey slotTag slotOffset at matched
  unfold slotTag slotOffset at used
  simp only [beq_iff_eq, used, ite_false, «$block_intern_7$fuel», «$block_intern_8$fuel»,
    show UInt64.ofInt (Int.ofNat (UInt32.toNat 40) % 64) = keyShift.toUInt64 by decide,
    matched.1, ite_true, «$block_intern_10$fuel», «$block_intern_12$fuel», matched.2,
    «$block_intern_13$fuel», decide_eq_true_eq]
  by_cases short : stop-p ≤ scanWidth
  · rw [ite_eq_left (show stop-p ≤ 8 from short), ite_eq_left short]
    rfl
  · rw [ite_eq_right (show ¬stop-p ≤ 8 from short), ite_eq_right short]
    simp only [«$block_intern_17$fuel», slotTag, slotOffset]
    change (do
      let same ← «same_symbol$fuel» (m := Option) (n+probeSlack) t b (u64_at t.slots (shl i 1)) p (stop-p)
      «$block_intern_18$fuel» (n+probeSlack) h key mask i (stop-p) (u64_at t.slots (shl i 1))
        b stop kind p t w same) = _
    cases «same_symbol$fuel» (m := Option) (n+probeSlack) t b (u64_at t.slots (shl i 1)) p (stop-p) with
    | none => rfl
    | some bit => cases bit <;> rfl

theorem settles_shift {α : Type} {f : Nat → Option α} {v : α} (cost : Nat)
    (run : Settles (fun n => f (n+cost)) v) : Settles f v := by
  obtain ⟨bound, all⟩ := run
  refine ⟨bound+cost, ?_⟩
  intro n ge
  obtain ⟨m, rfl⟩ : ∃ m, n = m+cost := ⟨n-cost, by omega⟩
  exact all m (by omega)

theorem probe_settles (r : SymbolCalls) (t : Tokens) (b : Array UInt8) (p stop w h key home : UInt64)
    (kind : UInt8) (room : SlotRoom t) (fuel : Nat) (enough : t.slots.size/slotWords ≤ fuel)
    (insert : ∀ i, Settles (fun n =>
        «intern_new$fuel» (m := Option) n t b p stop kind w h (slotOffset i))
      (openFresh (openLower r.cmp) (openUpper r.cmp) r.grow t b p stop kind w h (slotOffset i)))
    (compare : ∀ tag, ¬stop-p ≤ scanWidth →
      Settles (fun n => «same_symbol$fuel» (m := Option) n t b tag p (stop-p))
        (r.same t b tag p (stop-p))) :
    Settles (probeFuel t b p stop w h key (slotMask t) home kind)
      (symbolProbe r (fuel+1) h key (slotMask t) home (stop-p) b stop kind p t w) := by
  let mask := slotMask t
  let post (m : Nat) (i : UInt64) := Settles (probeFuel t b p stop w h key mask i kind)
    (symbolProbe r m h key mask i (stop-p) b stop kind p t w)
  apply probe_walk t room fuel enough home post
  intro m i again
  have step := symbol_step r m t b p stop h w key mask i (stop-p) kind
  unfold post
  by_cases empty : slotTag t i = 0
  · rw [step.1 empty]
    apply settles_shift probeInsertCost
    simp only [probe_fresh_step _ _ _ _ _ _ _ _ _ _ _ empty]
    obtain ⟨budget, ok⟩ := insert i
    refine ⟨budget, fun n hn => ?_⟩
    dsimp only at ok ⊢
    rw [ok n hn]
    exact congrArg some (fresh_fields r.cmp r.grow t b p stop w h (slotOffset i) kind)
  by_cases matched : tagKey (slotTag t i) = key ∧ slotPrefix t i = w
  · apply settles_shift probeCheckedCost
    simp only [probe_compare _ _ _ _ _ _ _ _ _ _ _ empty matched]
    by_cases short : stop-p ≤ scanWidth
    · rw [step.2.1 empty ⟨matched.1, matched.2, Or.inl short⟩]
      exact ⟨0, fun n _ => by simp [short]⟩
    obtain ⟨a, read⟩ := compare (slotTag t i) short
    by_cases equal : r.same t b (slotTag t i) p (stop-p)
    · rw [step.2.1 empty ⟨matched.1, matched.2, Or.inr equal⟩]
      refine ⟨a, fun n ge => ?_⟩
      simp [short, read (n+probeSlack) (by omega), equal]
    have miss : ¬SlotMatch r t b key i p (stop-p) w :=
      fun hit => equal (hit.2.2.resolve_left short)
    rw [step.2.2 empty miss]
    obtain ⟨k, next⟩ := again empty
    refine ⟨max a k, fun n ge => ?_⟩
    simp [short, read (n+probeSlack) (by omega), equal]
    exact next n (by omega)
  apply settles_shift probeUnequalCost
  have miss : ¬SlotMatch r t b key i p (stop-p) w := fun hit => matched ⟨hit.1, hit.2.1⟩
  rw [step.2.2 empty miss]
  simp only [probe_miss _ _ _ _ _ _ _ _ _ _ _ empty matched]
  exact again empty

theorem fresh_any_fuel (cmp : WordCompare) (t : Tokens) (b : Array UInt8)
    (p stop w h j : UInt64) (kind : UInt8) (fuel : Nat)
    (lower : «lower_word$fuel» (m := Option) fuel b p (stop-p) w =
      some (openLower cmp b p (stop-p) w))
    (upper : «upper_word$fuel» (m := Option) fuel b p (stop-p) w =
      some (openUpper cmp b p (stop-p) w)) :
    let tag := freshTag (freshID t) h (stop-p) (symCode cmp b p (stop-p) w kind)
    let table := freshTable t p stop h j tag w
    «intern_new$fuel» (m := Option) (fuel+1) t b p stop kind w h j =
      if fullSlots table then (do
        let result ← «slots_grow$fuel» fuel table
        pure (tag, growthFields table result.2))
      else some (tag, table) := by
  cases a : (kind == k_lower) <;> cases z : (kind == k_upper) <;>
    simp only [symCode, «intern_new$fuel», a, z, Bool.false_eq_true,
      ite_false, ite_true, lower, upper, Option.bind_eq_bind, Option.bind_some, pure, decide_eq_true_eq] <;> rfl

theorem insertion_settles (cmp : WordCompare) (base : MoveBase) (t : Tokens) (bits : Nat)
    (b : Array UInt8) (p stop w h i : UInt64) (kind : UInt8)
    (ready : SlotReady t bits) (small : bits+1 < 63) (fits : (freshID t).toNat < 2^32)
    (agree : is_cast_target_word (lower_word_of w) false → kind = k_lower)
    (lower : Settles (fun n => «lower_word$fuel» (m := Option) n b p (stop-p) w)
      (openLower cmp b p (stop-p) w))
    (upper : Settles (fun n => «upper_word$fuel» (m := Option) n b p (stop-p) w)
      (openUpper cmp b p (stop-p) w)) :
    Settles (fun n => «intern_new$fuel» (m := Option) n t b p stop kind w h (slotOffset i))
      (openFresh (openLower cmp) (openUpper cmp) (slotGrow base (slotBudget bits) (2^bits+1))
        t b p stop kind w h (slotOffset i)) := by
  obtain ⟨a, read⟩ := lower
  obtain ⟨c, above⟩ := upper
  have context := fresh_any_context cmp b p (freshID t) h (stop-p) w kind fits agree
  obtain ⟨u, _, _, _, frame, write, growth⟩ := fresh_ready t bits p stop h i _ w ready small context
  have openResult := write base (slotBudget bits) (2^bits+1) (Nat.le_refl _) (Nat.lt_succ_self _)
  rw [fresh_any]
  apply settles_shift (slotEntryCost+1)
  refine ⟨max (max a c) (moveBudget bits (2^bits)), fun m ge => ?_⟩
  dsimp only
  rw [← Nat.add_assoc, fresh_any_fuel cmp _ _ _ _ _ _ _ _ _ (read _ (by omega)) (above _ (by omega)), openResult]
  have finished := growth m (by omega)
  split at finished
  · rename_i full
    rw [ite_eq_left full, finished]
    exact congrArg (fun v => some (_,v)) frame
  · rename_i free
    rw [ite_eq_right free]
    rw [← (Prod.mk.inj (Option.some.inj finished)).2]

def probeEntryCost := 4
def hashSlack := 1

theorem probe_entry (r : SymbolCalls) (t : Tokens) (b : Array UInt8)
    (p stop w : UInt64) (kind : UInt8) (n : Nat)
    (hash : ¬stop-p ≤ scanWidth → «ident_hash$fuel» (m := Option) (n+hashSlack) b p stop w =
      some (r.hash b p stop w)) :
    let h := symbolHash r b p stop w
    «intern$fuel» (m := Option) (n+probeEntryCost) t b p stop kind w =
      probeFuel t b p stop w h (tag_key h (stop-p)) (slotMask t) (slotHome t h) kind n := by
  simp only [probeEntryCost, «intern$fuel», «$block_intern_0$fuel», symbolHash, decide_eq_true_eq]
  split
  · rfl
  · rename_i long
    have fetched := hash long
    unfold hashSlack at fetched
    simp only [«$block_intern_2$fuel», fetched, Option.bind_eq_bind, Option.bind_some]
    rfl

theorem intern_settles (r : SymbolCalls) (base : MoveBase) (t : Tokens) (bits : Nat)
    (b : Array UInt8) (p stop w : UInt64) (kind : UInt8)
    (ready : SlotReady t bits) (small : bits+1 < 63) (fits : (freshID t).toNat < 2^32)
    (agree : is_cast_target_word (lower_word_of w) false → kind = k_lower)
    (lower : Settles (fun n => «lower_word$fuel» (m := Option) n b p (stop-p) w)
      (openLower r.cmp b p (stop-p) w))
    (upper : Settles (fun n => «upper_word$fuel» (m := Option) n b p (stop-p) w)
      (openUpper r.cmp b p (stop-p) w))
    (compare : ∀ tag, ¬stop-p ≤ scanWidth →
      Settles (fun n => «same_symbol$fuel» (m := Option) n t b tag p (stop-p))
        (r.same t b tag p (stop-p)))
    (hash : ¬stop-p ≤ scanWidth → Settles
      (fun n => «ident_hash$fuel» (m := Option) n b p stop w) (r.hash b p stop w)) :
    Settles (fun n => «intern$fuel» (m := Option) n t b p stop kind w)
      (liveIntern r base t b p stop kind w) := by
  let calls := withGrowth r base (slotBudget bits) (2^bits+1)
  let h := symbolHash calls b p stop w
  have enough : t.slots.size/slotWords ≤ 2^bits := by
    rw [ready.1.2.1, Nat.mul_div_cancel _ (by decide)]
    exact Nat.le_refl _
  obtain ⟨a, search⟩ := probe_settles calls t b p stop w h (tag_key h (stop-p))
    (slotHome t h) kind (ready_room t bits ready) _ enough
    (fun i => insertion_settles r.cmp base t bits b p stop w h i kind ready small fits agree lower upper)
    compare
  rw [liveIntern, table_bits _ _ ready, stableIntern, symbol_probe]
  apply settles_shift probeEntryCost
  by_cases long : ¬stop-p ≤ scanWidth
  · obtain ⟨k, run⟩ := hash long
    refine ⟨max a k, fun n ge => ?_⟩
    exact (probe_entry calls t b p stop w kind n (fun _ => run _ (by omega))).trans
      (search _ (by omega))
  refine ⟨a, fun n ge => ?_⟩
  exact (probe_entry calls t b p stop w kind n (fun h => False.elim (long h))).trans
    (search _ ge)

theorem short_intern (r : SymbolCalls) (base : MoveBase) (t : Tokens) (bits : Nat)
    (b : Array UInt8) (p stop w : UInt64) (kind : UInt8)
    (ready : SlotReady t bits) (small : bits+1 < 63) (fits : (freshID t).toNat < 2^32)
    (agree : is_cast_target_word (lower_word_of w) false → kind = k_lower)
    (short : stop-p ≤ scanWidth) :
    Settles (fun n => «intern$fuel» (m := Option) n t b p stop kind w)
      (liveIntern r base t b p stop kind w) := by
  apply intern_settles r base t bits b p stop w kind ready small fits agree _ _
    (fun _ long => False.elim (long short)) (fun long => False.elim (long short))
  · apply settles_shift 1
    refine ⟨0, fun n _ => ?_⟩
    obtain ⟨actual, fuel⟩ := lower_short r.cmp b p (stop-p) w n short
    rw [actual]
    exact fuel
  · apply settles_shift 1
    refine ⟨0, fun n _ => ?_⟩
    have small : stop-p ≤ 8 := short
    simp only [openUpper, «upper_word$fuel», Id.run, pure, decide_eq_true small, ite_true]
    rfl

end Lookup.Vesper.InternerProof
