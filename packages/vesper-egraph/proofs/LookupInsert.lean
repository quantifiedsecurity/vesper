namespace Lookup.Vesper.InternerProof
open LookupEquations

def Plan (t : Interner) (q : Bytes) (h i : UInt64) : Prop :=
  HashOf q h ∧ ∀ init, Scan init t q h (visit t.mask h 0) i

def FirstVacant (t : Interner) (h i : UInt64) : Prop :=
  ∃ k, Occupied t.slots t.mask h k ∧ visit t.mask h k = i

theorem locate (t : Interner) (q : Bytes) (active : Active t) (small : q.size+8 < 2^64) :
    ∃ h i v, Plan t q h i ∧ t.slots[i.toNat]? = some v ∧
      (v = 0 → FirstVacant t h i ∧ ∀ id, ¬Named t q id) ∧ (v ≠ 0 → Named t q (v-1)) := by
  let base := _root_.Vesper.ArenaCorrespondence.emptyBase
  obtain ⟨h, hash, _⟩ := hash_total base q small
  obtain ⟨k, _, occ, empty⟩ := indexed_available active.stable (free_slot active) h
  let p := visit t.mask h
  have seek : ∀ j, j ≤ k → ∃ i v, t.slots[i.toNat]? = some v ∧
      (v = 0 → i = p k) ∧ (v ≠ 0 → Named t q (v-1)) ∧
      ∀ init, Scan init t q h (p j) i := by
    intro j le
    induction gap : k-j generalizing j with
    | zero =>
      rw [show j = k by omega]
      exact ⟨p k, 0, empty, fun _ => rfl, fun nz => (nz rfl).elim,
        fun init => probe_empty init t q h _ empty⟩
    | succ n ih =>
      obtain ⟨v, read, nz⟩ := occ j (by omega)
      by_cases hit : Hit t q h v
      · refine ⟨p j, v, read, fun z => (nz z).elim, fun _ => hit_named hit, ?_⟩
        intro init
        rcases probe_item init t q h (p j) active.consistent.1 small v read nz with ok | no
        · exact ok.2
        · exact (no.1 hit).elim
      · obtain ⟨i, w, found, zero, nonzero, run⟩ := ih (j+1) (by omega) (by omega)
        refine ⟨i, w, found, zero, nonzero, ?_⟩
        intro init
        rcases probe_item init t q h (p j) active.consistent.1 small v read nz with ok | no
        · exact (hit ok.1).elim
        · exact no.2 _ (run init)
  obtain ⟨i, v, read, zero, nz, run⟩ := seek 0 (Nat.zero_le k)
  refine ⟨h, i, v, ⟨hash, run⟩, read, ?_, nz⟩
  intro eq
  refine ⟨⟨k, occ, (zero eq).symm⟩, ?_⟩
  intro id prior
  subst v
  have miss := lookup_finish base t q h i 0 hash (run base) read small
  have present := lookup_complete t q id active.consistent small prior base
  have bad := settles_unique _ miss.1 present.1
  contradiction

theorem planned (t : Interner) (s : String) (h i : UInt64) (init : Base)
    (plan : Plan t s.toUTF8.data h i) (small : s.toUTF8.data.size+8 < 2^64) :
    Settles (fun n => «hash_str$fuel» n s) h ∧
    Settles (fun n => «Interner::probe$fuel» n t s.toUTF8.data h) i ∧
    Settles (fun n => some (openK (hashing init n) s)) h ∧
    Settles (fun n => some (probing init n t s.toUTF8.data h)) i := by
  obtain ⟨h', hash, actual⟩ := hash_total init _ small
  have eq := settles_unique _ plan.1 hash
  subst h'
  obtain ⟨b, cont⟩ := hash
  obtain ⟨⟨d, tail⟩, exec⟩ := plan.2 init
  refine ⟨⟨b+1, ?_⟩, ⟨d+2, ?_⟩, actual, exec⟩
  · intro n ge
    cases n with
    | zero => omega
    | succ n =>
      have read := cont n (by omega)
      dsimp only at read
      simp only [«hash_str$fuel», read]
      rfl
  · intro n ge
    obtain ⟨m, lower, rfl⟩ := show ∃ m, d ≤ m ∧ n = m+2 from ⟨n-2, by omega, by omega⟩
    exact tail m lower

def interning (b : Base) (g : Growth) (k : Nat) :=
  openJH (probing b k) (openG (growth g k).outer)

def runIntern (b : Base) (g : Growth) (k : Nat) :=
  openJ (openK (hashing b k)) (interning b g k)

def Intern (t : Interner) (s : String) (id : UInt32) (u : Interner) : Prop :=
  ∀ b g,
    Settles (fun n => «Interner::intern$fuel» n t s) (⟨id⟩, u) ∧
    Settles (fun n => some (runIntern b g n t s)) (⟨id⟩, u)

theorem intern_hit (t : Interner) (s : String) (h i : UInt64) (v : UInt32)
    (plan : Plan t s.toUTF8.data h i) (small : s.toUTF8.data.size+8 < 2^64)
    (get : t.slots[i.toNat]? = some v) (nz : v ≠ 0) :
    Intern t s (v-1) t := by
  intro b g
  obtain ⟨⟨n, hf⟩, ⟨m, pf⟩, ⟨a, he⟩, ⟨c, pe⟩⟩ := planned t s h i b plan small
  refine ⟨⟨n+m+2, ?_⟩, ⟨a+c, ?_⟩⟩
  · intro k ge
    obtain ⟨k, rfl⟩ : ∃ j, k = j+2 := ⟨k-2, by omega⟩
    have hash := hf (k+1) (by omega)
    have probe := pf k (by omega)
    dsimp only at hash probe
    simp only [«Interner::intern$fuel», «Interner::intern_hashed$fuel», hash, probe, get,
      unwrap_some, bind, pure, Option.bind, show (v != 0) = true by simp [nz], ↓reduceIte]
  · intro k ge
    have hash := Option.some.inj (he k (by omega))
    have probe := Option.some.inj (pe k (by omega))
    simp only [runIntern, interning, openJ, openJH, hash, probe, get, unwrap_some,
      show (v != 0) = true by simp [nz], ↓reduceIte]
    rfl

def candidate (t : Interner) (s : String) (h i : UInt64) : Interner :=
  writeRows t s h (t.slots.setIfInBounds i.toNat (t.hashes.size.toUInt32 + 1)) t.mask

def resizeNeeded (t : Interner) : Prop :=
  t.hashes.size.toUInt64 * 2 > t.slots.size.toUInt64

def Completed (temp u : Interner) : Prop :=
  (resizeNeeded temp ∧ Grow temp u) ∨ (¬resizeNeeded temp ∧ u = temp)

theorem finished (t u : Interner) (g : Growth) (complete : Completed t u) :
    ∃ k : Nat, ∀ n ≥ k,
      (if decide (t.hashes.size.toUInt64 * 2 > t.slots.size.toUInt64) then
        «Interner::grow$fuel» n t else some ((), t)) = some ((), u) ∧
      (if decide (t.hashes.size.toUInt64 * 2 > t.slots.size.toUInt64) then
        openG (growth g n).outer t else ((), t)) = ((), u) := by
  rcases complete with ⟨test, resized⟩ | ⟨test, rfl⟩
  · unfold resizeNeeded at test
    obtain ⟨⟨a, fa⟩, ⟨b, fb⟩⟩ := resized g
    refine ⟨a+b, ?_⟩
    intro n ge
    rw [decide_eq_true test]
    exact ⟨fa _ (by omega), Option.some.inj (fb _ (by omega))⟩
  · unfold resizeNeeded at test
    exact ⟨0, fun _ _ => by simp only [decide_eq_false test, Bool.false_eq_true, ↓reduceIte, and_self]⟩

private theorem completed_frame {t u : Interner} (complete : Completed t u) :
    u.text = t.text ∧ u.starts = t.starts := by
  rcases complete with ⟨_, resized⟩ | ⟨_, rfl⟩
  · let init : Growth := ⟨fun _ _ _ x => ((), x), fun _ _ _ _ x => ((), x)⟩
    let keeps := fun (x y : Interner) => y.text = x.text ∧ y.starts = x.starts
    have frame (n : Nat) :
        (∀ m j mask x, keeps x ((growth init n).outer m j mask x).2) ∧
        (∀ m j i mask x, keeps x ((growth init n).inner m j i mask x).2) := by
      induction n with
      | zero => exact ⟨fun _ _ _ _ => ⟨rfl, rfl⟩, fun _ _ _ _ _ => ⟨rfl, rfl⟩⟩
      | succ n ih =>
        constructor
        · intro m j mask x
          simp only [growth, openG1, Id.run, pure]
          split
          · exact ⟨rfl, rfl⟩
          · exact ih.2 _ _ _ _ _
        · intro m j i mask x
          simp only [growth, openG7, Id.run, pure]
          split
          · exact ih.1 _ _ _ _
          · exact ih.2 _ _ _ _ _
    obtain ⟨bound, done⟩ := (resized init).2
    have result := congrArg Prod.snd (Option.some.inj (done bound (Nat.le_refl _)))
    dsimp only at result
    rw [← result]
    simp only [openG, Id.run, pure]
    exact (frame bound).1 _ _ _ _
  · exact ⟨rfl, rfl⟩

theorem intern_new (t : Interner) (s : String) (h i : UInt64) (u : Interner)
    (plan : Plan t s.toUTF8.data h i) (small : s.toUTF8.data.size+8 < 2^64)
    (get : t.slots[i.toNat]? = some 0) (fit : t.hashes.size < 2^32)
    (complete : Completed (candidate t s h i) u) :
    Intern t s t.hashes.size.toUInt32 u := by
  have code : UInt32.ofInt (Int.ofNat t.hashes.size.toUInt64.toNat) = t.hashes.size.toUInt32 := by
    have count : t.hashes.size.toUInt64.toNat = t.hashes.size := Nat.mod_eq_of_lt (by omega)
    rw [count]
    apply UInt32.toNat_inj.mp
    simp [UInt32.ofInt]
    omega
  intro b g
  obtain ⟨⟨n, hf⟩, ⟨m, pf⟩, ⟨a, he⟩, ⟨c, pe⟩⟩ := planned t s h i b plan small
  have frame := completed_frame complete
  have text : u.text = t.text.append s := frame.1
  have starts : u.starts = t.starts.push (t.text.append s).utf8ByteSize.toUInt64 := frame.2
  obtain ⟨d, done⟩ := finished _ _ g complete
  let temp := candidate t s h i
  refine ⟨⟨n+m+d+2, ?_⟩, ⟨a+c+d, ?_⟩⟩
  · intro k ge
    obtain ⟨k, rfl⟩ : ∃ j, k = j+2 := ⟨k-2, by omega⟩
    · have hash := hf (k+1) (by omega)
      have probe := pf k (by omega)
      dsimp only at hash probe
      have grow := (done k (by omega)).1
      simp only [«Interner::intern$fuel», «Interner::intern_hashed$fuel», hash, probe, get,
        unwrap_some, bind, pure, Option.bind, bne_self_eq_false, Bool.false_eq_true, ↓reduceIte, code]
      split at grow
      · rename_i test
        erw [ite_eq_left test, grow, ← starts, ← text]
      · rename_i test
        have eq : u = temp := (congrArg Prod.snd (Option.some.inj grow)).symm
        erw [ite_eq_right test, eq]
        rfl
  · intro k ge
    have hash := Option.some.inj (he k (by omega))
    have probe := Option.some.inj (pe k (by omega))
    have grow := (done k (by omega)).2
    simp only [runIntern, interning, openJ, openJH, hash, probe, get, unwrap_some, bne_self_eq_false,
      Bool.false_eq_true, ↓reduceIte, code]
    split at grow
    · rename_i test
      erw [ite_eq_left test, grow, ← starts, ← text]
      rfl
    · rename_i test
      have eq : u = temp := (congrArg Prod.snd grow).symm
      erw [ite_eq_right test, eq]
      rfl

theorem expand_iff (t : Interner) (fit : t.hashes.size < 2^32) (capacity : Capacity t.slots t.mask) :
    resizeNeeded t ↔ t.slots.size < t.hashes.size * 2 := by
  obtain ⟨bits, bound, len, _⟩ := capacity
  have width : t.slots.size ≤ 2^63 := by rw [len]; exact Nat.pow_le_pow_right (by decide) bound
  have count : t.hashes.size.toUInt64.toNat = t.hashes.size := Nat.mod_eq_of_lt (by omega)
  have size : t.slots.size.toUInt64.toNat = t.slots.size := Nat.mod_eq_of_lt (by omega)
  unfold resizeNeeded
  exact UInt64.lt_iff_toNat_lt.trans (by
    rw [size, UInt64.toNat_mul, count, show (2 : UInt64).toNat = 2 by rfl, Nat.mod_eq_of_lt (by omega)])

theorem insert_slots (t : Interner) (s : String) (h i : UInt64)
    (active : Active t) (fit : t.hashes.size + 1 < 2^32)
    (first : FirstVacant t h i) (get : t.slots[i.toNat]? = some 0) :
    ∃ slots mask, Completed (candidate t s h i) (writeRows t s h slots mask) ∧
      WellIndexed slots mask (t.hashes.push h) ∧ (t.hashes.size+1)*2 ≤ slots.size := by
  obtain ⟨k, occ, eq⟩ := first
  subst i
  let temp := candidate t s h (visit t.mask h k)
  have stable : WellIndexed temp.slots temp.mask temp.hashes :=
    indexed_insert active.stable h k occ get fit
  have size : temp.slots.size = t.slots.size := by simp [temp, candidate, writeRows]
  have count : temp.hashes.size = t.hashes.size+1 := Array.size_push h
  have room := free_slot active
  have ok : temp.hashes.size < 2^32 := by omega
  by_cases full : resizeNeeded temp
  · have must := (expand_iff temp ok stable.1).mp full
    obtain ⟨slots, grown, len, ready⟩ :=
      grow_exact temp stable.1 ok (by omega) (by omega)
    exact ⟨slots, doubled temp - 1, Or.inl ⟨full, grown⟩, ready, by omega⟩
  · have enough := mt (expand_iff temp ok stable.1).mpr full
    exact ⟨temp.slots, temp.mask, Or.inr ⟨full, rfl⟩, stable, by omega⟩

/-- Reuse an existing symbol unchanged or append the fresh ID. Both cases
preserve all previously interned names. The bounds exclude wraparound
in the slot encoding, the next word read and the text offset table. -/
theorem intern_exact (t : Interner) (s : String) (active : Active t)
    (fit : t.hashes.size + 1 < 2^32) (small : s.toUTF8.data.size + 8 < 2^64)
    (width : t.text.toUTF8.data.size + s.toUTF8.data.size < 2^64) :
    ∃ id u, Intern t s id u ∧ Active u ∧ Named u s.toUTF8.data id ∧
      u.hashes.size ≤ t.hashes.size+1 ∧
      u.text.toUTF8.data.size ≤ t.text.toUTF8.data.size + s.toUTF8.data.size ∧
      (∀ q j, Named t q j → Named u q j) ∧
      ((u = t ∧ Named t s.toUTF8.data id) ∨
        (id.toNat = t.hashes.size ∧ ∀ q j,
          Named u q j ↔ Named t q j ∨ j = id ∧ q = s.toUTF8.data)) := by
  obtain ⟨h, i, v, plan, read, miss, hit⟩ := locate t _ active small
  by_cases zero : v = 0
  · obtain ⟨first, fresh⟩ := miss zero
    subst v
    obtain ⟨slots, mask, finished, stable, space⟩ := insert_slots t s h i active fit first read
    have valid := appended_active t s h slots mask active width fit plan.1 fresh stable space
    have code : t.hashes.size.toUInt32.toNat = t.hashes.size := Nat.mod_eq_of_lt (by omega)
    have rows := appended_rows t s h slots mask active width
    refine ⟨_, _, intern_new t s h i _ plan small read active.width finished, valid,
      (rows _ _).mpr (Or.inr ⟨code, rfl⟩), by simp [writeRows],
      by simp only [writeRows, text_append, Array.size_append, Nat.le_refl], fun q j old => (rows q j).mpr (Or.inl old),
      Or.inr ⟨code, ?_⟩⟩
    intro q j
    rw [rows, ← UInt32.toNat_inj, code]
  · exact ⟨_, t, intern_hit t s h i v plan small read zero, active, hit zero,
      Nat.le_succ _, Nat.le_add_right _ _, fun _ _ old => old, Or.inl ⟨rfl, hit zero⟩⟩

end Lookup.Vesper.InternerProof
