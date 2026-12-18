namespace Vesper.ModalCorrespondence

theorem escrow_scan (rows : Array EscrowView) (key : UInt32) (n : UInt64) :
    let bound := (scan_views rows key n ⟨n⟩).remaining
    (bound = 0 ∧ ∀ i : UInt64, i.toNat < n.toNat → view_matches rows i key = false) ∨
    (bound ≠ 0 ∧ (bound - 1).toNat < n.toNat ∧ view_matches rows (bound - 1) key = true ∧
      ∀ i : UInt64, (bound - 1).toNat < i.toNat → i.toNat < n.toNat →
        view_matches rows i key = false) := by
  rw [scan_views]
  by_cases zero : n = 0
  · subst n
    simp [Id.run, pure, bind]
  have pos : 0 < n.toNat := Nat.pos_of_ne_zero fun h => zero (UInt64.toNat_inj.mp h)
  have sub : (n - 1).toNat = n.toNat - 1 :=
    UInt64.toNat_sub_of_le n 1 (UInt64.le_iff_toNat_le.mpr pos)
  cases hit : view_matches rows (n - 1) key
  · have extend (i : UInt64) (valid : i.toNat < n.toNat) :
        i.toNat < (n - 1).toNat ∨ view_matches rows i key = false := by
      by_cases atLast : i.toNat = (n - 1).toNat
      · right
        exact (UInt64.toNat_inj.mp atLast).symm ▸ hit
      · left; omega
    simp [step_view, hit, Id.run, pure, bind, zero]
    rcases escrow_scan rows key (n - 1) with ⟨empty, all⟩ | ⟨nonempty, inside, chosen, later⟩
    · exact .inl ⟨empty, fun i valid => (extend i valid).elim (all i) id⟩
    · exact .inr ⟨nonempty, by omega, chosen,
        fun i high valid => (extend i valid).elim (later i high) id⟩
  · simp [step_view, hit, Id.run, pure, bind, zero]
    exact ⟨by omega, fun _ _ _ => by omega⟩
termination_by n.toNat
decreasing_by omega

theorem escrow_loop (rows : Array EscrowView) (key : UInt32) :
    let n := rows.size.toUInt64
    let index := view_index rows key
    (index = n ∧ ∀ i : UInt64, i.toNat < n.toNat → view_matches rows i key = false) ∨
    (index.toNat < n.toNat ∧ view_matches rows index key = true ∧
      ∀ i : UInt64, index.toNat < i.toNat → i.toNat < n.toNat → view_matches rows i key = false) := by
  rcases escrow_scan rows key rows.size.toUInt64 with ⟨miss, no⟩ | ⟨there, hit⟩
  · left
    exact ⟨by simp [view_index, Id.run, pure, miss], no⟩
  · right
    simpa [view_index, Id.run, pure, there] using hit

def escrow_lookup (rows : Array EscrowView) (key missing : UInt32) : UInt32 :=
  view_source rows (view_index rows key) missing

theorem escrow_receiver (callee base : UInt32) :
    call_place true callee base = base ∧ call_place false callee base = callee := by
  constructor <;> rfl

theorem escrow_match_exact (rows : Array EscrowView) (key : UInt32)
    (i : UInt64) (inside : i.toNat < rows.size) :
    view_matches rows i key = true ↔ rows[i.toNat].name = key := by
  simp [view_matches, Id.run, pure, Array.getElem?_eq_getElem inside]

/-- The last lexical binding decides the alias, including a non-view shadow. -/
theorem escrow_lookup_exact (rows : Array EscrowView) (key missing : UInt32) (small : rows.size < 2 ^ 64) :
    (escrow_lookup rows key missing = missing ∧ ∀ i : Fin rows.size, rows[i].name ≠ key) ∨
    ∃ i : Fin rows.size, escrow_lookup rows key missing = rows[i].source ∧ rows[i].name = key ∧
      ∀ j : Fin rows.size, i.val < j.val → rows[j].name ≠ key := by
  have n : rows.size.toUInt64.toNat = rows.size := Nat.mod_eq_of_lt small
  have lift (i : Fin rows.size) : i.val.toUInt64.toNat = i.val :=
    Nat.mod_eq_of_lt (Nat.lt_trans i.isLt small)
  have found (i : Fin rows.size) :
      view_matches rows i.val.toUInt64 key = true ↔ rows[i].name = key := by
    rw [escrow_match_exact _ _ _ (by rw [lift]; exact i.isLt)]
    simp [lift]
  have spec := escrow_loop rows key
  unfold escrow_lookup
  rcases spec with ⟨miss, all⟩ | ⟨within, chosen, later⟩
  · left
    refine ⟨?_, fun i eq => ?_⟩
    · rw [miss]
      simp [view_source, Id.run, pure, n]
    · have no := all i.val.toUInt64 (by rw [lift, n]; exact i.isLt)
      exact Bool.false_ne_true (no.symm.trans ((found i).mpr eq))
  · right
    rw [n] at within
    refine ⟨⟨_, within⟩, ?_, (escrow_match_exact _ _ _ within).mp chosen, fun i hi eq => ?_⟩
    · simp [view_source, Id.run, pure, Array.getElem?_eq_getElem within]
    · have no := later i.val.toUInt64 (by rw [lift]; exact hi) (by rw [lift, n]; exact i.isLt)
      exact Bool.false_ne_true (no.symm.trans ((found i).mpr eq))

def gateHit (overlaps : UInt32 → Bool) (place source missing : UInt32) :=
  escrow_overlap (overlaps place) (source != missing && overlaps source) source missing

theorem escrow_overlap_exact (overlaps : UInt32 → Bool) (place source missing : UInt32) :
    gateHit overlaps place source missing = true ↔
      overlaps place = true ∨ (source ≠ missing ∧ overlaps source = true) := by
  by_cases direct : overlaps place = true <;>
    by_cases alias : source = missing <;>
      simp [gateHit, escrow_overlap, Id.run, pure, direct, alias]

theorem escrow_disjoint_access (rows : Array EscrowView) (key missing callee base : UInt32)
    (overlaps : UInt32 → Bool) (small : rows.size < 2 ^ 64)
    (accepted : gateHit overlaps (call_place true callee base)
      (escrow_lookup rows key missing) missing = false) :
    overlaps base = false ∧
      ∀ i : Fin rows.size, rows[i].name = key →
        (∀ j : Fin rows.size, i.val < j.val → rows[j].name ≠ key) →
        rows[i].source ≠ missing → overlaps rows[i].source = false := by
  rw [(escrow_receiver callee base).1] at accepted
  have excluded := mt (escrow_overlap_exact overlaps base (escrow_lookup rows key missing) missing).mpr
    (by simp [accepted])
  constructor
  · exact Bool.eq_false_iff.mpr fun h => excluded (.inl h)
  intro i keyEq latest bound
  rcases escrow_lookup_exact rows key missing small with ⟨_, absent⟩ | ⟨j, source, keyEq', latest'⟩
  · exact False.elim (absent i keyEq)
  have eq : i = j := by
    rcases Nat.lt_trichotomy i.val j.val with earlier | same | later
    · exact False.elim (latest j earlier keyEq')
    · exact Fin.ext same
    · exact False.elim (latest' i later keyEq)
  subst j
  rw [source] at excluded
  exact Bool.eq_false_iff.mpr fun h => excluded (.inr ⟨bound, h⟩)

theorem escrow_interval_overlap (lo hi start stop : UInt64) (l : lo < hi) (r : start < stop) :
    ranges_overlap lo hi start stop = true ↔
      ∃ byte : UInt64, lo ≤ byte ∧ byte < hi ∧ start ≤ byte ∧ byte < stop := by
  have exact : ranges_overlap lo hi start stop = true ↔ lo < stop ∧ start < hi := by
    by_cases h : lo < stop <;> simp [ranges_overlap, Id.run, pure, h]
  rw [exact]
  simp only [UInt64.le_iff_toNat_le, UInt64.lt_iff_toNat_lt] at *
  constructor
  · rintro ⟨x, y⟩
    by_cases h : lo.toNat ≤ start.toNat
    · exact ⟨start, h, y, Nat.le_refl _, r⟩
    · exact ⟨lo, Nat.le_refl _, l, by omega, x⟩
  · rintro ⟨byte, _, _, _, _⟩
    omega

def armHit (arms : Array ViewOrigin) (i : UInt64) (source : UInt32) (direct : UInt32 → Bool) : Bool :=
  match arms[i.toNat]? with
  | some row => matching_origin row source (direct row.place)
  | none => false

theorem escrow_origin_exact (arms : Array ViewOrigin) (i : UInt64)
    (inside : i.toNat < arms.size) (result : UInt32) (overlaps : UInt32 → Bool) :
    armHit arms i result overlaps = true ↔
      arms[i.toNat].result = result ∧ overlaps arms[i.toNat].place = true := by
  by_cases same : arms[i.toNat].result = result <;>
    simp [armHit, matching_origin, Id.run, pure, Array.getElem?_eq_getElem inside, same]

def branchOverlap (arms : Array ViewOrigin) (direct : UInt32 → Bool) (source : UInt32) : Bool :=
  direct source ||
    last_match (fun i => armHit arms i source direct) arms.size.toUInt64 != arms.size.toUInt64

theorem escrow_branch_exact (arms : Array ViewOrigin) (direct : UInt32 → Bool) (source : UInt32)
    (small : arms.size < 2 ^ 64) :
    branchOverlap arms direct source = false ↔ direct source = false ∧
      ∀ j : Fin arms.size, arms[j].result = source → direct arms[j].place = false := by
  have fit : arms.size.toUInt64.toNat = arms.size := Nat.mod_eq_of_lt small
  have scan := last_match_exact (fun i => armHit arms i source direct) arms.size.toUInt64
  unfold branchOverlap
  rcases scan with ⟨miss, no⟩ | ⟨hit, chosen, _⟩
  · simp only [miss, bne_self_eq_false, Bool.or_false]
    refine ⟨fun hd => ⟨hd, fun j hj => ?_⟩, And.left⟩
    have lift : j.val.toUInt64.toNat = j.val := Nat.mod_eq_of_lt (Nat.lt_trans j.isLt small)
    have bound : j.val.toUInt64.toNat < arms.size := by rw [lift]; exact j.isLt
    have negative := no j.val.toUInt64 (fit.symm ▸ bound)
    have exact := escrow_origin_exact arms _ bound source direct
    simp only [negative, Bool.false_eq_true, false_iff, lift] at exact
    exact Bool.eq_false_iff.mpr fun h => exact ⟨hj, h⟩
  · rw [fit] at hit
    obtain ⟨value, found⟩ := (escrow_origin_exact _ _ hit _ _).mp chosen
    have shorter : last_match (fun i => armHit arms i source direct) arms.size.toUInt64 ≠
        arms.size.toUInt64 := fun h => Nat.ne_of_lt hit (by rw [h, fit])
    apply iff_of_false
    · simp [shorter]
    · intro absent
      exact Bool.false_ne_true ((absent.2 ⟨_, hit⟩ value).symm.trans found)

theorem escrow_all_origins (rows : Array EscrowView) (arms : Array ViewOrigin)
    (key missing callee base : UInt32) (direct : UInt32 → Bool)
    (small : rows.size < 2 ^ 64) (fits : arms.size < 2 ^ 64)
    (accepted : gateHit (branchOverlap arms direct) (call_place true callee base)
      (escrow_lookup rows key missing) missing = false) :
    ∀ i : Fin rows.size, rows[i].name = key →
      (∀ j : Fin rows.size, i.val < j.val → rows[j].name ≠ key) →
      rows[i].source ≠ missing →
      ∀ j : Fin arms.size, arms[j].result = rows[i].source → direct arms[j].place = false := by
  intro i name latest real
  have safe := (escrow_disjoint_access rows key missing callee base _ small accepted).2 i name latest real
  exact ((escrow_branch_exact arms direct _ fits).mp safe).2

/-- Replacing precisely the latest lexical row preserves its priority,
including when several outer bindings use the same identifier. -/
theorem escrow_rebind (rows : Array EscrowView) (i : Fin rows.size)
    (key source missing : UInt32) (small : rows.size < 2 ^ 64)
    (binds : rows[i].name = key)
    (latest : ∀ j : Fin rows.size, i.val < j.val → rows[j].name ≠ key) :
    escrow_lookup (rows.set i.val ⟨rows[i].name, source⟩) key missing = source := by
  let next := rows.set i.val ⟨rows[i].name, source⟩
  have same : next.size = rows.size := by simp [next]
  let selected : Fin next.size := ⟨i.val, by rw [same]; exact i.isLt⟩
  have row : next[selected] = ⟨key, source⟩ := by
    simp [next, selected]
    exact binds
  rcases escrow_lookup_exact next key missing (by rw [same]; exact small) with
    ⟨_, absent⟩ | ⟨j, chosen, name, last⟩
  · exact False.elim (absent selected (by rw [row]))
  rcases Nat.lt_trichotomy j.val i.val with prior | equal | later
  · exact False.elim (last selected prior (by rw [row]))
  · have h : j = selected := Fin.ext equal
    rw [h, row] at chosen
    exact chosen
  · have bound : j.val < rows.size := by rw [← same]; exact j.isLt
    have differs : i.val ≠ j.val := Nat.ne_of_lt later
    have unchanged : next[j] = rows[j.val] := by
      simp [next, Array.getElem_set, differs]
    rw [unchanged] at name
    exact False.elim (latest ⟨_, bound⟩ later name)

theorem escrow_range_guard (lo hi : UInt64) (start stop : Option UInt64) :
    possible_overlap lo hi start stop = true ↔
      start.getD lo < stop.getD hi ∧ ranges_overlap lo hi (start.getD lo) (stop.getD hi) = true := by
  cases start <;> cases stop <;>
    simp [possible_overlap, «Option::unwrap_or», Id.run, pure] <;> split
  all_goals
    rename_i h
    first
    | have yes := of_decide_eq_true h
      exact ⟨fun r => ⟨yes, r⟩, And.right⟩
    | have no := of_decide_eq_false (Bool.eq_false_iff.mpr h)
      exact iff_of_false Bool.false_ne_true (fun r => no r.1)

/-- Literal endpoints constrain their corresponding edge. Unknown edges
may be chosen independently. Rejection is exact for this information. -/
theorem escrow_dynamic_bounds (lo hi : UInt64) (valid : lo < hi) (start stop : Option UInt64) :
    possible_overlap lo hi start stop = true ↔
      ∃ first last byte : UInt64, (start = none ∨ start = some first) ∧
        (stop = none ∨ stop = some last) ∧
        lo ≤ byte ∧ byte < hi ∧ first ≤ byte ∧ byte < last := by
  rw [escrow_range_guard]
  constructor
  · rintro ⟨within, hit⟩
    obtain ⟨byte, bounds⟩ := (escrow_interval_overlap lo hi _ _ valid within).mp hit
    exact ⟨_, _, byte, by cases start <;> simp, by cases stop <;> simp, bounds⟩
  · rintro ⟨first, last, byte, beginEq, endEq, low, high, left, right⟩
    have l : start.getD lo ≤ byte := by
      rcases beginEq with h | h
      · simpa [h] using low
      · simpa [h] using left
    have r : byte < stop.getD hi := by
      rcases endEq with h | h
      · simpa [h] using high
      · simpa [h] using right
    have valid' : start.getD lo < stop.getD hi := by
      simp only [UInt64.le_iff_toNat_le, UInt64.lt_iff_toNat_lt] at l r ⊢
      omega
    exact ⟨valid', (escrow_interval_overlap _ _ _ _ valid valid').mpr ⟨byte, low, high, l, r⟩⟩

theorem reap_pair_exact (x y : ReapCapture) (missing : UInt32) (overlap : Bool) :
    reap_conflict x y missing overlap = true ↔
      (x.exclusive = true ∨ y.exclusive = true) ∧
      (x.name = y.name ∨ x.owner = y.owner ∧
        (x.place = missing ∨ y.place = missing ∨ overlap = true)) := by
  simp [reap_conflict, Id.run, pure]
  repeat' split
  all_goals simp_all

theorem reap_range_guard (lower upper start stop : Option UInt64) :
    reap_ranges lower upper start stop = true ↔
      lower.getD 0 < upper.getD 18446744073709551615 ∧
      possible_overlap (lower.getD 0) (upper.getD 18446744073709551615) start stop = true := by
  cases lower <;> cases upper <;>
    simp [reap_ranges, «Option::unwrap_or», Id.run, pure]
  all_goals split <;> rename_i h
  all_goals
    first
    | have yes := of_decide_eq_true h
      exact ⟨fun r => ⟨yes, r⟩, And.right⟩
    | have no := of_decide_eq_false (Bool.eq_false_iff.mpr h)
      exact iff_of_false Bool.false_ne_true (fun r => no r.1)

/-- Exact existential overlap even when neither slice has a literal endpoint. -/
theorem reap_dynamic_bounds (lower upper start stop : Option UInt64) :
    reap_ranges lower upper start stop = true ↔
      ∃ lo hi first last byte : UInt64, (lower = none ∨ lower = some lo) ∧
        (upper = none ∨ upper = some hi) ∧ (start = none ∨ start = some first) ∧
        (stop = none ∨ stop = some last) ∧
        lo ≤ byte ∧ byte < hi ∧ first ≤ byte ∧ byte < last := by
  rw [reap_range_guard]
  constructor
  · rintro ⟨nonempty, hit⟩
    obtain ⟨first, last, byte, a, b, witness⟩ :=
      (escrow_dynamic_bounds _ _ nonempty start stop).mp hit
    exact ⟨_, _, first, last, byte, by cases lower <;> simp, by cases upper <;> simp, a, b, witness⟩
  · rintro ⟨lo, hi, first, last, byte, startLo, endHi, left, right, l, h, within⟩
    have low : lower.getD 0 ≤ byte := by
      rcases startLo with eq | eq
      · simp [eq, UInt64.le_iff_toNat_le]
      · simpa [eq] using l
    have high : byte < upper.getD 18446744073709551615 := by
      rcases endHi with eq | eq
      · rw [eq]
        change byte < (18446744073709551615 : UInt64)
        rw [UInt64.lt_iff_toNat_lt] at h ⊢
        have top := hi.toNat_lt
        change byte.toNat < 18446744073709551615
        omega
      · simpa [eq] using h
    have nonempty : lower.getD 0 < upper.getD 18446744073709551615 := by
      rw [UInt64.lt_iff_toNat_lt] at high ⊢
      rw [UInt64.le_iff_toNat_le] at low
      omega
    exact ⟨nonempty, (escrow_dynamic_bounds _ _ nonempty _ _).mpr
      ⟨first, last, byte, left, right, low, high, within⟩⟩

theorem reap_separation (x y : ReapCapture) (missing : UInt32) (overlap : Bool)
    (exclusive : x.exclusive = true ∨ y.exclusive = true)
    (accepted : reap_conflict x y missing overlap = false) :
    x.name ≠ y.name ∧ (x.owner = y.owner →
      x.place ≠ missing ∧ y.place ≠ missing ∧ overlap = false) := by
  have no : ¬ reap_conflict x y missing overlap = true := by simp [accepted]
  rw [reap_pair_exact] at no
  refine ⟨fun same => no ⟨exclusive, .inl same⟩, ?_⟩
  intro owner
  exact ⟨fun whole => no ⟨exclusive, .inr ⟨owner, .inl whole⟩⟩,
    fun whole => no ⟨exclusive, .inr ⟨owner, .inr (.inl whole)⟩⟩,
    Bool.eq_false_iff.mpr fun hit => no ⟨exclusive, .inr ⟨owner, .inr (.inr hit)⟩⟩⟩

/-- Distinct names do not authorize the same byte of a frozen owner. -/
theorem reap_disjoint (x y : ReapCapture) (missing : UInt32)
    (lower upper start stop : Option UInt64) (same : x.owner = y.owner)
    (exclusive : x.exclusive = true ∨ y.exclusive = true)
    (accepted : reap_conflict x y missing (reap_ranges lower upper start stop) = false)
    (lo hi first last byte : UInt64) (a : lower = none ∨ lower = some lo)
    (b : upper = none ∨ upper = some hi) (c : start = none ∨ start = some first)
    (d : stop = none ∨ stop = some last) (hit : lo ≤ byte ∧ byte < hi) :
    ¬ (first ≤ byte ∧ byte < last) := by
  intro other
  have safe := ((reap_separation _ _ _ _ exclusive accepted).2 same).2.2
  have both := (reap_dynamic_bounds lower upper start stop).mpr
    ⟨lo, hi, first, last, byte, a, b, c, d, hit.1, hit.2, other⟩
  exact Bool.false_ne_true (safe.symm.trans both)

theorem parent_exact (base offset : Option UInt64) (value : UInt64) :
    parent_bound base offset = some value ↔
      ∃ b n, base = some b ∧ offset = some n ∧ value.toNat = b.toNat + n.toNat := by
  cases base <;> cases offset <;> simp [parent_bound, Id.run, pure]
  rename_i b n
  have start := b.toNat_lt_size
  have addend := n.toNat_lt_size
  have result := value.toNat_lt_size
  unfold UInt64.size at start addend result
  split <;> simp [← UInt64.toNat_inj, UInt64.toNat_add, UInt64.lt_iff_toNat_lt] at * <;> omega

def parentChain (x : Option UInt64) : List (Option UInt64) → Option UInt64
  | [] => x
  | base :: bases => parentChain (parent_bound base x) bases

theorem chain_exact (bases : List (Option UInt64)) (x : Option UInt64) (value : UInt64) :
    parentChain x bases = some value ↔
      ∃ start, ∃ offsets : List UInt64, x = some start ∧ bases = offsets.map some ∧
        value.toNat = start.toNat + (offsets.map UInt64.toNat).sum := by
  induction bases generalizing x with
  | nil => simp [parentChain, UInt64.toNat_inj]
  | cons base bases ih =>
    rw [parentChain, ih]
    constructor
    · rintro ⟨v, rest, h, rfl, total⟩
      obtain ⟨b, n, rfl, rfl, eq⟩ := (parent_exact _ _ _).mp h
      exact ⟨n, b :: rest, rfl, rfl, by simp; omega⟩
    · rintro ⟨n, offsets, rfl, eq, total⟩
      cases offsets with
      | nil => contradiction
      | cons b rest =>
        simp at eq total
        obtain ⟨rfl, rfl⟩ := eq
        have limit := value.toNat_lt_size
        unfold UInt64.size at limit
        refine ⟨b + n, rest, (parent_exact _ _ _).mpr ⟨b, n, rfl, rfl, ?_⟩, rfl, ?_⟩ <;>
          rw [UInt64.toNat_add, Nat.mod_eq_of_lt (by omega)] <;> omega

/-- A dynamic endpoint may denote any value. The caller supplies the
concrete bases of the successive parent slices, innermost first. -/
def BoundAllows (reported : Option UInt64) (actual : UInt64) : Prop :=
  reported = none ∨ reported = some actual

inductive BasesAllow : List (Option UInt64) → List UInt64 → Prop where
  | nil : BasesAllow [] []
  | cons : BoundAllows x y → BasesAllow xs ys → BasesAllow (x :: xs) (y :: ys)

theorem chain_allows (bases : List (Option UInt64)) (actual : List UInt64)
    (consistent : BasesAllow bases actual)
    (x : Option UInt64) (start value : UInt64) (input : BoundAllows x start)
    (sum : value.toNat = start.toNat + (actual.map UInt64.toNat).sum) :
    BoundAllows (parentChain x bases) value := by
  cases result : parentChain x bases with
  | none => exact .inl rfl
  | some computed =>
    obtain ⟨first, offsets, rfl, rfl, total⟩ := (chain_exact _ _ _).mp result
    have exactBases : ∀ (xs ys : List UInt64), BasesAllow (xs.map some) ys → xs = ys := by
      intro xs
      induction xs with
      | nil => intro ys h; cases h; rfl
      | cons b rest ih =>
        intro ys h
        cases h with
        | cons heads tails =>
          simp [BoundAllows] at heads
          rw [heads, ih _ tails]
    have same := exactBases _ _ consistent
    simp [BoundAllows] at input
    rw [same, input] at total
    exact .inr (congrArg some (UInt64.toNat_inj.mp (total.trans sum.symm)))

theorem nested_reap_disjoint (x y : ReapCapture) (missing : UInt32)
    (left right : List (Option UInt64)) (xs ys : List UInt64)
    (lower upper start stop : Option UInt64) (same : x.owner = y.owner)
    (exclusive : x.exclusive = true ∨ y.exclusive = true)
    (accepted : reap_conflict x y missing
      (reap_ranges (parentChain lower left) (parentChain upper left)
        (parentChain start right) (parentChain stop right)) = false)
    (l : BasesAllow left xs) (r : BasesAllow right ys)
    (a b c d lo hi first last byte : UInt64)
    (al : BoundAllows lower a) (ah : BoundAllows upper b)
    (bl : BoundAllows start c) (bh : BoundAllows stop d)
    (sl : lo.toNat = a.toNat + (xs.map UInt64.toNat).sum)
    (sh : hi.toNat = b.toNat + (xs.map UInt64.toNat).sum)
    (tl : first.toNat = c.toNat + (ys.map UInt64.toNat).sum)
    (th : last.toNat = d.toNat + (ys.map UInt64.toNat).sum)
    (hit : lo ≤ byte ∧ byte < hi) : ¬ (first ≤ byte ∧ byte < last) :=
  reap_disjoint x y missing _ _ _ _ same exclusive accepted lo hi first last byte
    (chain_allows _ _ l _ _ _ al sl) (chain_allows _ _ l _ _ _ ah sh)
    (chain_allows _ _ r _ _ _ bl tl) (chain_allows _ _ r _ _ _ bh th) hit

end Vesper.ModalCorrespondence
