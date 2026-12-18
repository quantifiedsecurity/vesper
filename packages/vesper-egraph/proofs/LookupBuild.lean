namespace Lookup.Vesper.InternerProof
open LookupEquations

abbrev Seed := UInt64 → UInt64 → UInt64

def capacities (init : Seed) : Nat → Seed
  | 0 => init
  | k+1 => openC1 (capacities init k)

def InitialCap (n cap final : UInt64) : Prop :=
  Settles (fun k => «$block_initial_slot_capacity_1$fuel» k cap n) final ∧
  ∀ init, Settles (fun k => some (capacities init k cap n)) final

theorem capacity_run (n cap : UInt64) (bits : Nat)
    (len : cap.toNat = 2^bits) (bound : bits ≤ 31) :
    ∃ final, InitialCap n cap final ∧ ∃ e, e ≤ 31 ∧ final.toNat = 2^e := by
  by_cases first : cap ≥ n*2
  · refine ⟨cap, ⟨⟨5, ?_⟩, ?_⟩, bits, bound, len⟩
    · intro k ge
      obtain ⟨x, rfl⟩ := show ∃ x, k = x+5 from ⟨k-5, by omega⟩
      simp only [«$block_initial_slot_capacity_1$fuel», decide_eq_true first, ↓reduceIte]
      rfl
    · intro init
      refine ⟨1, ?_⟩
      intro k ge
      cases k with
      | zero => omega
      | succ k =>
        simp only [capacities, openC1, decide_eq_true first, ↓reduceIte]
        rfl
  by_cases second : cap ≥ 2147483648
  · refine ⟨cap, ⟨⟨5, ?_⟩, ?_⟩, bits, bound, len⟩
    · intro k ge
      obtain ⟨x, rfl⟩ := show ∃ x, k = x+5 from ⟨k-5, by omega⟩
      simp only [«$block_initial_slot_capacity_1$fuel», decide_eq_false first, Bool.false_eq_true,
        ↓reduceIte, «$block_initial_slot_capacity_4$fuel», decide_eq_true second]
      rfl
    · intro init
      refine ⟨1, ?_⟩
      intro k ge
      cases k with
      | zero => omega
      | succ k =>
        simp only [capacities, openC1, decide_eq_false first, Bool.false_eq_true, ↓reduceIte,
          decide_eq_true second]
        rfl
  have lt : cap.toNat < 2^31 := by
    have := mt UInt64.le_iff_toNat_le.mpr second
    rw [show (2147483648 : UInt64).toNat = 2^31 by rfl] at this
    omega
  have step : bits+1 ≤ 31 := by
    by_cases eq : bits = 31
    · subst bits; omega
    · omega
  have dbl : (cap*2).toNat = 2^(bits+1) := by
    rw [UInt64.toNat_mul, show (2 : UInt64).toNat = 2 by rfl, Nat.mod_eq_of_lt (by omega),
      Nat.pow_succ, len]
  obtain ⟨final, ⟨⟨b, tail⟩, exec⟩, spec⟩ := capacity_run n (cap*2) (bits+1) dbl step
  refine ⟨final, ⟨⟨b+5, ?_⟩, ?_⟩, spec⟩
  · intro k ge
    obtain ⟨m, lower, rfl⟩ := show ∃ m, b ≤ m ∧ k = m+5 from ⟨k-5, by omega, by omega⟩
    simp only [«$block_initial_slot_capacity_1$fuel», decide_eq_false first, Bool.false_eq_true,
      ↓reduceIte, «$block_initial_slot_capacity_4$fuel», decide_eq_false second]
    exact tail m lower
  · intro init
    obtain ⟨d, cont⟩ := exec init
    refine ⟨d+1, ?_⟩
    intro k ge
    cases k with
    | zero => omega
    | succ k =>
      simp only [capacities, openC1, decide_eq_false first, Bool.false_eq_true, ↓reduceIte,
        decide_eq_false second]
      exact cont k (by omega)
termination_by 31 - bits
decreasing_by omega

def blank (cap : UInt64) : Interner :=
  ⟨"", #[0], #[], Array.replicate cap.toNat 0, cap - 1⟩

theorem blank_active (cap : UInt64) (e : Nat) (bound : e ≤ 31) (len : cap.toNat = 2^e) :
    Active (blank cap) := by
  have never (q : Bytes) (id : UInt32) : ¬Named (blank cap) q id := by
    simp [Named, blank]
  have fit : Fits (blank cap) := by
    refine ⟨by change (0 : Nat) < 2 ^ 64; decide, fun i h => ?_⟩
    simp [blank] at h
  have low : (1 : UInt64) ≤ cap := UInt64.le_iff_toNat_le.mpr (by rw [len]; exact Nat.two_pow_pos _)
  have size : Capacity (Array.replicate cap.toNat 0) (cap-1) :=
    ⟨e, by omega, by rw [Array.size_replicate, len], by
      rw [Array.size_replicate, UInt64.toNat_sub_of_le _ _ low]; rfl⟩
  exact ⟨⟨fit, empty_indexed _ _, fun q id h => (never q id h).elim,
      fun q i _ h _ => (never q i h).elim⟩,
    ⟨size, empty_indexed _ _, by simp [blank]⟩, by simp [blank], by simp [blank], rfl, rfl⟩

theorem empty_slots_exact (cap : UInt64) :
    empty_slots cap = Array.replicate cap.toNat 0 := by
  have empty (xs : Array UInt32) : Array.append #[] xs = xs := Array.empty_append
  simp only [empty_slots, «$block_empty_slots_0», Array.emptyWithCapacity_eq, Array.extract_empty,
    Array.size_empty, Nat.sub_zero, empty]
  rfl

def Initializes (n : UInt64) (t : Interner) : Prop :=
  Settles (fun k => «interner_with_capacity$fuel» k n) t ∧
  ∀ init, Settles (fun k => some (openF (openC (capacities init k)) n)) t

theorem initialize_exact (n : UInt64) : ∃ t, Initializes n t ∧ Active t := by
  obtain ⟨cap, ⟨⟨b, tail⟩, exec⟩, e, bound, len⟩ := capacity_run n 16 4 rfl (by decide)
  refine ⟨blank cap, ⟨⟨b+3, ?_⟩, ?_⟩, blank_active cap e bound len⟩
  · intro k ge
    obtain ⟨m, lower, rfl⟩ := show ∃ m, b ≤ m ∧ k = m+3 from ⟨k-3, by omega, by omega⟩
    have read : («initial_slot_capacity$fuel» (m+2) n : Option UInt64) = some cap := tail m lower
    simp only [«interner_with_capacity$fuel», read, empty_slots_exact]
    rfl
  · intro init
    obtain ⟨d, cont⟩ := exec init
    refine ⟨d, ?_⟩
    intro k ge
    have read : openC (capacities init k) n = cap := Option.some.inj (cont k ge)
    simp only [openF, read, empty_slots_exact]
    rfl

def NewInterner (t : Interner) : Prop :=
  Settles (fun k => «interner_new$fuel» k) t ∧
  ∀ init, Settles (fun k => some (openN (openF (openC (capacities init k))))) t

theorem new_exact : ∃ t, NewInterner t ∧ Active t ∧ t.hashes.size = 0 ∧ t.text = "" := by
  obtain ⟨cap, ⟨⟨b, tail⟩, exec⟩, e, bound, len⟩ := capacity_run 0 16 4 rfl (by decide)
  refine ⟨blank cap, ⟨⟨b+4, ?_⟩, ?_⟩, blank_active cap e bound len, rfl, rfl⟩
  · intro k ge
    obtain ⟨m, lower, rfl⟩ := show ∃ m, b ≤ m ∧ k = m+4 from ⟨k-4, by omega, by omega⟩
    have read : («initial_slot_capacity$fuel» (m+2) 0 : Option UInt64) = some cap := tail m lower
    simp only [«interner_new$fuel», «interner_with_capacity$fuel», read, empty_slots_exact]
    rfl
  · intro init
    obtain ⟨d, cont⟩ := exec init
    refine ⟨d, ?_⟩
    intro k ge
    have read : openC (capacities init k) 0 = cap := Option.some.inj (cont k ge)
    simp only [openN, openF, read, empty_slots_exact]
    rfl

/-- A sequence of emitted intern calls in the representable range.
The identities of the inserted names and the final table are outputs. -/
inductive Added : Interner → List String → Interner → Prop where
  | done (t) : Added t [] t
  | step {t u v : Interner} {s : String} {id : UInt32} {rest : List String}
      (count : t.hashes.size + 1 < 2^32) (query : s.toUTF8.data.size + 8 < 2^64)
      (width : t.text.toUTF8.data.size + s.toUTF8.data.size < 2^64)
      (run : Intern t s id u) (tail : Added u rest v) : Added t (s::rest) v

theorem added_total (t : Interner) (names : List String) (active : Active t)
    (count : t.hashes.size + names.length < 2^32)
    (width : t.text.toUTF8.data.size + (names.map fun s => s.toUTF8.data.size).sum + 8 < 2^64) :
    ∃ u, Added t names u := by
  induction names generalizing t with
  | nil => exact ⟨_, .done t⟩
  | cons s rest ih =>
    rw [List.length_cons] at count
    simp only [List.map_cons, List.sum_cons] at width
    obtain ⟨id, u, run, ready, _, size, length, _⟩ :=
      intern_exact t s active (by omega) (by omega) (by omega)
    obtain ⟨v, tail⟩ := ih u ready (by omega) (by omega)
    exact ⟨v, .step (by omega) (by omega) (by omega) run tail⟩

theorem added_exact {t u : Interner} {names : List String}
    (active : Active t) (run : Added t names u) :
    Active u ∧ (∀ q id, Named t q id → Named u q id) ∧
      ∀ s, s ∈ names → ∃ id, Named u s.toUTF8.data id := by
  induction run with
  | done => exact ⟨active, fun _ _ h => h, by simp⟩
  | @step t u v s id rest count query width run tail ih =>
    obtain ⟨j, w, result, valid, present, _, _, preserve, _⟩ :=
      intern_exact t s active count query width
    let b := _root_.Vesper.ArenaCorrespondence.emptyBase
    let g : Growth := ⟨fun _ _ _ x => ((),x), fun _ _ _ _ x => ((),x)⟩
    have equal := settles_unique _ (run b g).1 (result b g).1
    have same : u = w := (Prod.mk.inj equal).2
    subst w
    obtain ⟨ready, keep, contains⟩ := ih valid
    refine ⟨ready, fun q x h => keep _ _ (preserve q x h), ?_⟩
    intro name belongs
    rcases List.mem_cons.mp belongs with eq | rest
    · subst name; exact ⟨_, keep _ _ present⟩
    · exact contains _ rest

end Lookup.Vesper.InternerProof
