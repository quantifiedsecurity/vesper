namespace Lookup
namespace Vesper.InternerProof
open LookupEquations

private theorem hash_tail (init : Base) (q : Array UInt8) (n h i : UInt64) :
    ∃ hash, Settles (fun fuel => «$block_hash_bytes_10$fuel» fuel n h i q) hash ∧
      Settles (fun k => some (hashTail init k n h i q)) hash := by
  by_cases stop : n ≤ i
  · let x := (h ^^^ (h >>> (32 : UInt64))) * 13787848793156543929
    refine ⟨x ^^^ (x >>> (29 : UInt64)), ⟨3, ?_⟩, ⟨1, ?_⟩⟩
    case refine_2 =>
      intro k ge
      cases k with
      | zero => omega
      | succ k =>
        simp only [hashTail, openH10, show decide (i ≥ n) = true from decide_eq_true stop, ↓reduceIte]
        rfl
    intro k ge
    obtain ⟨m, rfl⟩ := show ∃ m, k = m+3 from ⟨k-3, by omega⟩
    simp only [«$block_hash_bytes_10$fuel», show decide (i ≥ n) = true from decide_eq_true stop,
      ↓reduceIte]
    rfl
  have lt := mt UInt64.le_iff_toNat_le.mpr stop
  have inc : (i+1).toNat = i.toNat+1 := by
    have := n.toNat_lt
    rw [UInt64.toNat_add, show (1 : UInt64).toNat = 1 by rfl, Nat.mod_eq_of_lt (by omega)]
  let byte := q[i.toNat]?.getD 0
  let next := (h ^^^ UInt64.ofInt byte.toNat) * 1099511628211
  obtain ⟨hash, ⟨bound, tail⟩, ⟨d, cont⟩⟩ := hash_tail init q n next (i+1)
  refine ⟨hash, ⟨bound+5, ?_⟩, ⟨d+1, ?_⟩⟩
  case refine_2 =>
    intro k ge
    cases k with
    | zero => omega
    | succ k =>
      simp only [hashTail, openH10, show decide (i ≥ n) = false from decide_eq_false stop,
        Bool.false_eq_true, ↓reduceIte]
      specialize cont k (by omega)
      unfold next byte at cont
      cases seen : q[i.toNat]? <;> rw [seen] at cont <;> exact cont
  intro k ge
  obtain ⟨m, lower, rfl⟩ := show ∃ m, bound ≤ m ∧ k = m + 5 from ⟨k-5, by omega, by omega⟩
  simp only [«$block_hash_bytes_10$fuel», show decide (i ≥ n) = false from decide_eq_false stop,
    Bool.false_eq_true, ↓reduceIte, «$block_hash_bytes_13$fuel», «$block_hash_bytes_14$fuel»]
  specialize tail m lower
  unfold next byte at tail
  cases seen : q[i.toNat]? <;> rw [seen] at tail <;> exact tail
termination_by n.toNat - i.toNat
decreasing_by omega

private theorem hash_blocks (init : Base) (q : Array UInt8) (h i : UInt64) (small : q.size + 8 < 2^64)
    (pos : i.toNat ≤ q.size) :
    ∃ hash, Settles (fun fuel => «$block_hash_bytes_1$fuel» fuel q.size.toUInt64 h i q) hash ∧
      Settles (fun k => some (hashMain init k q.size.toUInt64 h i q)) hash := by
  have len : q.size.toUInt64.toNat = q.size := Nat.mod_eq_of_lt (by omega)
  have inc : (i+8).toNat = i.toNat+8 := by
    rw [UInt64.toNat_add, show (8 : UInt64).toNat = 8 by rfl, Nat.mod_eq_of_lt (by omega)]
  by_cases stop : q.size.toUInt64 < i+8
  · obtain ⟨hash, ⟨bound, tail⟩, ⟨d, cont⟩⟩ := hash_tail init q q.size.toUInt64 h i
    refine ⟨hash, ⟨bound+3, ?_⟩, ⟨d+1, ?_⟩⟩
    case refine_2 =>
      intro k ge
      cases k with
      | zero => omega
      | succ k =>
        simp only [hashMain, openH1, show decide (i + 8 > q.size.toUInt64) = true from
          decide_eq_true stop, ↓reduceIte]
        exact cont k (by omega)
    intro k ge
    obtain ⟨m, lower, rfl⟩ := show ∃ m, bound ≤ m ∧ k = m + 3 from ⟨k-3, by omega, by omega⟩
    simp only [«$block_hash_bytes_1$fuel»,
      show decide (i + 8 > q.size.toUInt64) = true from decide_eq_true stop, ↓reduceIte]
    exact tail m lower
  have lt := mt UInt64.lt_iff_toNat_lt.mpr stop
  have right : i.toNat + 8 ≤ q.size := by omega
  let next := (h ^^^ word q i.toNat) * 1099511628211
  obtain ⟨hash, ⟨bound, tail⟩, ⟨d, cont⟩⟩ := hash_blocks init q next (i+8) small (by omega)
  refine ⟨hash, ⟨bound+5, ?_⟩, ⟨d+1, ?_⟩⟩
  case refine_2 =>
    intro k ge
    cases k with
    | zero => omega
    | succ k =>
      simp only [hashMain, openH1, show decide (i + 8 > q.size.toUInt64) = false from
        decide_eq_false stop, Bool.false_eq_true, ↓reduceIte, decide_eq_true right]
      exact cont k (by omega)
  intro k ge
  obtain ⟨m, lower, rfl⟩ := show ∃ m, bound ≤ m ∧ k = m + 5 from ⟨k-5, by omega, by omega⟩
  simp only [«$block_hash_bytes_1$fuel»,
    show decide (i + 8 > q.size.toUInt64) = false from decide_eq_false stop,
    Bool.false_eq_true, ↓reduceIte, «$block_hash_bytes_4$fuel», «$block_hash_bytes_5$fuel»,
    decide_eq_true right]
  exact tail m lower
termination_by q.size - i.toNat
decreasing_by omega

def HashOf (q : Array UInt8) (h : UInt64) : Prop :=
  Settles (fun n => «hash_bytes$fuel» n q) h

theorem hash_total (init : Base) (q : Array UInt8) (small : q.size + 8 < 2^64) :
    ∃ h, HashOf q h ∧ Settles (fun n => some (hashing init n q)) h := by
  obtain ⟨hash, ⟨n, tail⟩, exec⟩ := hash_blocks init q 14695981039346656037 0 small (by simp)
  refine ⟨hash, ⟨n+2, ?_⟩, exec⟩
  intro k ge
  obtain ⟨m, lower, rfl⟩ := show ∃ m, n ≤ m ∧ k = m + 2 from ⟨k-2, by omega, by omega⟩
  exact tail m lower

def widen (i : UInt32) : UInt64 := UInt64.ofInt i.toNat

theorem widen_nat (i : UInt32) : (widen i).toNat = i.toNat := by
  have := i.toNat_lt
  simp [widen, UInt64.ofInt]
  omega

def Hit (t : Interner) (q : Array UInt8) (h : UInt64) (v : UInt32) : Prop :=
  t.hashes[(v - 1).toNat]? = some h ∧ Spelled t q (v - 1).toNat

noncomputable def scan (t : Interner) (q : Array UInt8) (h i : UInt64) (n : Nat) : Option UInt64 :=
  «$block_Interner::probe_1$fuel» n i h q t

def Scan (init : Base) (t : Interner) (q : Array UInt8) (h i j : UInt64) : Prop :=
  Settles (scan t q h i) j ∧ Settles (fun n => some (probeLoop init n i h q t)) j

theorem probe_empty (init : Base) (t : Interner) (q : Array UInt8) (h i : UInt64)
    (empty : t.slots[i.toNat]? = some 0) :
    Scan init t q h i i := by
  refine ⟨⟨5, ?_⟩, ⟨1, ?_⟩⟩
  case refine_2 =>
    intro n ge
    cases n with
    | zero => omega
    | succ n =>
      simp only [probeLoop, openP1, empty]
      rfl
  intro n ge
  obtain ⟨m, rfl⟩ := show ∃ m, n = m + 5 from ⟨n-5, by omega⟩
  simp only [scan, «$block_Interner::probe_1$fuel», empty]
  rfl

theorem probe_item (init : Base) (t : Interner) (q : Array UInt8) (h i : UInt64)
    (fits : Fits t) (small : q.size + 8 < 2^64)
    (v : UInt32) (slot : t.slots[i.toNat]? = some v) (nz : v ≠ 0) :
    (Hit t q h v ∧ Scan init t q h i i) ∨
    (¬ Hit t q h v ∧ ∀ j, Scan init t q h ((i+1) &&& t.mask) j → Scan init t q h i j) := by
  let id := widen (v-1)
  have pos : id.toNat = (v-1).toNat := widen_nat _
  have pre (n : Nat) : scan t q h i (n+4) =
      «$block_Interner::probe_8$fuel» n v i h q t := by
    simp only [scan, «$block_Interner::probe_1$fuel», slot, «$block_Interner::probe_4$fuel»,
      «$block_Interner::probe_3$fuel», beq_iff_eq, nz, ↓reduceIte]
    rfl
  have advance : ∃ d : Nat, ∀ n ≥ d,
      (Hit t q h v → probeLoop init (n+1) i h q t = i) ∧
      (¬ Hit t q h v → probeLoop init (n+1) i h q t =
        probeLoop init n ((i+1) &&& t.mask) h q t) := by
    by_cases matchesHash : t.hashes[(v-1).toNat]? = some h
    · have saved : t.hashes[id.toNat]? = some h := by rw [pos, matchesHash]
      have inc : id.toNat + 1 < 2^64 := by
        have := (v - 1).toNat_lt
        omega
      obtain ⟨ok, _, ⟨d, cont⟩, spec⟩ := spells_exact init t q id fits
        (Array.getElem?_eq_some_iff.mp saved).1 inc small
      refine ⟨d, ?_⟩
      intro n enough
      have read : spelling init n t id q = ok := Option.some.inj (cont n enough)
      have fact : ok = true ↔ Hit t q h v := by rw [spec, pos, Hit, and_iff_right matchesHash]
      simp only [probeLoop, openP1, slot, show UInt64.ofInt (Int.ofNat (v-1).toNat) = id from rfl,
        beq_iff_eq, nz, ↓reduceIte, saved, read, ← fact]
      cases ok <;> simp
    · refine ⟨0, ?_⟩
      intro n _
      refine ⟨fun hit => (matchesHash hit.1).elim, fun _ => ?_⟩
      simp only [probeLoop, openP1, slot, show UInt64.ofInt (Int.ofNat (v-1).toNat) = id from rfl,
        beq_iff_eq, nz, ↓reduceIte, pos]
      cases get : t.hashes[(v-1).toNat]? with
      | none => rfl
      | some h' =>
        have ne : h' ≠ h := fun e => matchesHash (get.trans (congrArg some e))
        simp [ne]
  obtain ⟨d, run⟩ := advance
  have decideStep : ∃ ok, (ok = true ↔ Hit t q h v) ∧ ∃ b : Nat, ∀ n ≥ b,
      scan t q h i (n + 8) =
        «$block_Interner::probe_15$fuel» n i h q t ok := by
    by_cases matchesHash : t.hashes[(v-1).toNat]? = some h
    · have saved : t.hashes[id.toNat]? = some h := by rw [pos, matchesHash]
      have inc : id.toNat + 1 < 2^64 := by
        have := (v - 1).toNat_lt
        omega
      obtain ⟨ok, ⟨b, tail⟩, _, spec⟩ := spells_exact init t q id fits
        (Array.getElem?_eq_some_iff.mp saved).1 inc small
      refine ⟨ok, ?_, b, ?_⟩
      · rw [spec, pos, Hit, and_iff_right matchesHash]
      intro n enough
      have read : («Interner::spells$fuel» n t id q : Option Bool) = some ok := tail n enough
      rw [pre (n+4)]
      simp only [«$block_Interner::probe_8$fuel», show UInt64.ofInt (Int.ofNat (v-1).toNat) = id from rfl,
        saved, «$block_Interner::probe_11$fuel», «$block_Interner::probe_10$fuel»,
        beq_self_eq_true, ↓reduceIte, «$block_Interner::probe_13$fuel», read]
      rfl
    · refine ⟨false, iff_of_false (by decide) (fun x => matchesHash x.1), 0, ?_⟩
      intro n _
      rw [pre (n+4)]
      simp only [«$block_Interner::probe_8$fuel», show UInt64.ofInt (Int.ofNat (v-1).toNat) = id from rfl, pos]
      cases get : t.hashes[(v-1).toNat]? with
      | none => rfl
      | some h' =>
        have ne : h' ≠ h := fun e => matchesHash (get.trans (congrArg some e))
        simp only [«$block_Interner::probe_11$fuel», «$block_Interner::probe_10$fuel»,
          show (h' == h) = false by simp [ne], Bool.false_eq_true, ↓reduceIte]
        rfl
  obtain ⟨ok, spec, bound, step⟩ := decideStep
  cases ok
  · refine Or.inr ⟨mt spec.mpr (by decide), ?_⟩
    rintro j ⟨⟨k, next⟩, ⟨e, cont⟩⟩
    refine ⟨⟨bound+k+11, ?_⟩, ⟨d+e+1, ?_⟩⟩
    case refine_2 =>
      intro n ge
      cases n with
      | zero => omega
      | succ n =>
        dsimp only
        rw [(run n (by omega)).2 (mt spec.mpr (by decide))]
        exact cont n (by omega)
    intro n ge
    obtain ⟨m, lower, rfl⟩ := show ∃ m, bound+k ≤ m ∧ n = m+11 from ⟨n-11, by omega, by omega⟩
    rw [step (m+3) (by omega)]
    exact next m (by omega)
  · refine Or.inl ⟨spec.mp rfl, ⟨bound+11, ?_⟩, ⟨d+1, ?_⟩⟩
    case refine_2 =>
      intro n ge
      cases n with
      | zero => omega
      | succ n => exact congrArg some ((run n (by omega)).1 (spec.mp rfl))
    intro n ge
    obtain ⟨m, lower, rfl⟩ := show ∃ m, bound ≤ m ∧ n = m+11 from ⟨n-11, by omega, by omega⟩
    rw [step (m+3) (by omega)]
    rfl

def Named (t : Interner) (q : Array UInt8) (id : UInt32) : Prop :=
  id.toNat < t.hashes.size ∧ Spelled t q id.toNat

def Consistent (t : Interner) : Prop :=
  Fits t ∧ Indexed t.slots t.mask t.hashes ∧
  (∀ q id, Named t q id → ∃ h, t.hashes[id.toNat]? = some h ∧ HashOf q h) ∧
  ∀ q i j, Named t q i → Named t q j → i = j

theorem hit_named {t : Interner} {q : Array UInt8} {h : UInt64} {v : UInt32}
    (hit : Hit t q h v) : Named t q (v-1) :=
  ⟨(Array.getElem?_eq_some_iff.mp hit.1).1, hit.2⟩

/-- Both interpretations converge to the same answer for every choice
of the functions used on unvisited edges at depth zero. -/
def Lookup (t : Interner) (q : Array UInt8) (s : Option Symbol) : Prop :=
  ∀ init : Base, Settles (fun n => «Interner::lookup_view$fuel» n t q) s ∧
    Settles (fun n => some (lookup init n t q)) s

theorem lookup_finish (init : Base) (t : Interner) (q : Array UInt8) (h j : UInt64)
    (v : UInt32) (hash : HashOf q h) (probe : Scan init t q h (visit t.mask h 0) j)
    (slot : t.slots[j.toNat]? = some v)
    (small : q.size + 8 < 2^64) :
    Settles (fun n => «Interner::lookup_view$fuel» n t q)
      (if v = 0 then none else some ⟨v-1⟩) ∧
    Settles (fun n => some (lookup init n t q))
      (if v = 0 then none else some ⟨v-1⟩) := by
  obtain ⟨h', fuel, ⟨d, get⟩⟩ := hash_total init q small
  have same : h' = h := settles_unique _ fuel hash
  subst h'
  obtain ⟨a, settled⟩ := hash
  obtain ⟨⟨b, scanned⟩, ⟨e, cont⟩⟩ := probe
  refine ⟨⟨a+b+3, ?_⟩, ⟨d+e, ?_⟩⟩
  case refine_2 =>
    intro n ge
    have ha : hashing init n q = h := Option.some.inj (get n (by omega))
    have hb : probing init n t q h = j := Option.some.inj (cont n (by omega))
    simp [lookup, openL, ha, hb, slot]
    split <;> rfl
  intro n ge
  obtain ⟨m, lower, rfl⟩ := show ∃ m, a+b ≤ m ∧ n = m+3 from ⟨n-3, by omega, by omega⟩
  have ha : («hash_bytes$fuel» (m+2) q : Option UInt64) = some h := settled _ (by omega)
  have hb : («Interner::probe$fuel» (m+2) t q h : Option UInt64) = some j := scanned _ (by omega)
  simp [«Interner::lookup_view$fuel», ha, hb, slot]
  split <;> rfl

theorem lookup_complete (t : Interner) (q : Array UInt8) (id : UInt32)
    (consistent : Consistent t) (small : q.size + 8 < 2^64) (present : Named t q id) :
    Lookup t q (some ⟨id⟩) := by
  intro init
  obtain ⟨h, read, hash⟩ := consistent.2.2.1 q id present
  obtain ⟨k, occ, slot, nz⟩ := index_has_target consistent.2.1 read
  let point := visit t.mask h
  have successful : ∀ j, j ≤ k → ∃ i, Scan init t q h (point j) i ∧
      t.slots[i.toNat]? = some (id+1) := by
    intro j le
    induction gap : k-j generalizing j with
    | zero =>
      have eq : j = k := by omega
      subst j
      have hit : Hit t q h (id+1) := by
        simp only [Hit, UInt32.add_sub_cancel]
        exact ⟨read, present.2⟩
      rcases probe_item init t q h (point k) consistent.1 small (id+1) slot nz with ok | no
      · exact ⟨_, ok.2, slot⟩
      · exact (no.1 hit).elim
    | succ n ih =>
      obtain ⟨v, get, nonzero⟩ := occ j (by omega)
      rcases probe_item init t q h (point j) consistent.1 small v get nonzero with ok | no
      · have equal := consistent.2.2.2 _ _ _ (hit_named ok.1) present
        refine ⟨_, ok.2, ?_⟩
        rw [← equal, UInt32.sub_add_cancel]
        exact get
      · obtain ⟨i, tail, done⟩ := ih (j+1) (by omega) (by omega)
        exact ⟨i, no.2 i tail, done⟩
  obtain ⟨i, scan, found⟩ := successful 0 (Nat.zero_le k)
  have result := lookup_finish init t q h i (id+1) hash scan found small
  rwa [ite_eq_right nz, UInt32.add_sub_cancel] at result

theorem lookup_missing (t : Interner) (q : Array UInt8) (fit : Fits t)
    (stable : WellIndexed t.slots t.mask t.hashes) (room : t.hashes.size < t.slots.size)
    (small : q.size + 8 < 2^64) (missing : ∀ id, ¬ Named t q id) :
    Lookup t q none := by
  intro init
  obtain ⟨h, hash, _⟩ := hash_total init q small
  obtain ⟨k, _, occupied, empty⟩ := indexed_available stable room h
  let point := visit t.mask h
  have miss : ∀ j, j ≤ k → Scan init t q h (point j) (point k) := by
    intro j le
    induction gap : k-j generalizing j with
    | zero =>
      rw [show j = k by omega]
      exact probe_empty init t q h _ empty
    | succ n ih =>
      obtain ⟨v, get, nonzero⟩ := occupied j (by omega)
      rcases probe_item init t q h (point j) fit small v get nonzero with ok | no
      · exact (missing _ (hit_named ok.1)).elim
      · exact no.2 _ (ih (j+1) (by omega) (by omega))
  exact lookup_finish init t q h (point k) 0 hash (miss 0 (Nat.zero_le k)) empty small

end Vesper.InternerProof
end Lookup
