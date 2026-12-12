import FlatTableMutation

namespace Vesper.FlatTableGrowth

open FlatTableDenseEdits hiding decodeSlot tombstoneWord position lookup
open FlatTableIndex FlatTableSourceIndex FlatTableSlotOf FlatTableMutation

variable {K V : Type} {eq : K → K → Bool} {hash : K → UInt64}

-- The two xor folds around each odd multiplication are reversible.
-- Shift composition is proved on bit vectors before it reaches a full
-- word, since a single UInt64 shift by 66 would instead wrap its count.
def mixDistance : UInt64 := 33
def firstFactor : UInt64 := 18397679294719823053
def secondFactor : UInt64 := 14181476777654086739
def firstInverse : UInt64 := 5725274745694666757
def secondInverse : UInt64 := 11291846944257947611

def xorFold (h : UInt64) := h ^^^ (h >>> mixDistance)
def flatMix (h : UInt64) := xorFold (xorFold (xorFold h * firstFactor) * secondFactor)
def undoFlatMix (h : UInt64) := xorFold (xorFold (xorFold h * secondInverse) * firstInverse)

theorem xorFold_twice (h : UInt64) : xorFold (xorFold h) = h := by
  have dropped : (h >>> mixDistance) >>> mixDistance = 0 := by
    apply UInt64.toBitVec_inj.mp
    change (h.toBitVec >>> (33 : Nat)) >>> (33 : Nat) = 0#64
    apply BitVec.eq_of_toNat_eq
    simp only [BitVec.toNat_ushiftRight, BitVec.toNat_ofNat, Nat.zero_mod,
      Nat.shiftRight_eq_div_pow, Nat.div_div_eq_div_mul]
    apply Nat.div_eq_of_lt
    exact Nat.lt_of_lt_of_le h.toBitVec.isLt (by decide)
  simp [xorFold, UInt64.shiftRight_xor, dropped, UInt64.xor_assoc]

theorem unmix_mix (h : UInt64) : undoFlatMix (flatMix h) = h := by
  have first : firstFactor * firstInverse = 1 := by decide
  have second : secondFactor * secondInverse = 1 := by decide
  simp only [flatMix, undoFlatMix, xorFold_twice, UInt64.mul_assoc, first, second, UInt64.mul_one]

theorem mix_unmix (h : UInt64) : flatMix (undoFlatMix h) = h := by
  have first : firstInverse * firstFactor = 1 := by decide
  have second : secondInverse * secondFactor = 1 := by decide
  simp only [flatMix, undoFlatMix, xorFold_twice, UInt64.mul_assoc, first, second, UInt64.mul_one]

theorem mix_eq_iff (a b : UInt64) : flatMix a = flatMix b ↔ a = b := by
  constructor
  · intro e
    simpa only [unmix_mix] using congrArg undoFlatMix e
  · exact congrArg flatMix

theorem mix_zero_iff (h : UInt64) : flatMix h = 0 ↔ h = 0 := by
  simpa only [show flatMix 0 = 0 by decide] using mix_eq_iff h 0

-- Both branches of place are observable: a tombstone consumes one tomb
-- and an empty slot leaves the count alone.
noncomputable def placeWord (slots : Array UInt64) (h : UInt64) (entry : Nat) := do
  let p ← slotOfWord (words slots) tombstoneWord (walk slots.size h)
  pure (slots.setIfInBounds p (UInt64.ofNat (entry + 1)), words slots p == tombstoneWord)

noncomputable def rebuildWords (capacity : Nat) (hashes : Array UInt64) :
    Nat → Option (Array UInt64)
  | 0 => some (Array.replicate capacity 0)
  | n + 1 => do
    let slots ← rebuildWords capacity hashes n
    let (updated, _) ← placeWord slots (words hashes n) n
    pure updated

private def Encoded {C : Type} (slots : Array UInt64) (s : Slots C) :=
  (∀ a, words slots a = encodeSlot (s a)) ∧
  ∀ a k i, s a = .occupied k i → i + 1 < UInt64.size - 1

private theorem firstVacant {C : Type} (slots : Array UInt64) (s : Slots C)
    (encoded : Encoded slots s) (xs : List Nat) :
    slotOfWord (words slots) tombstoneWord xs = firstFree s xs := by
  induction xs with
  | nil => rfl
  | cons a xs ih =>
    rw [slotOfWord, firstFree, encoded.1, ih]
    cases cell : s a with
    | empty => simp [encodeSlot]
    | tombstone => simp [encodeSlot]
    | occupied k i =>
      have bound := encoded.2 a k i cell
      have word := UInt64.toNat_ofNat_of_lt' (show i + 1 < UInt64.size by omega)
      have nonzero : UInt64.ofNat (i+1) ≠ 0 := by
        intro h; rw [h, UInt64.toNat_zero] at word; omega
      have nonTomb : UInt64.ofNat (i+1) ≠ tombstoneWord := by
        intro h
        rw [h, tombstoneWord, UInt64.toNat_ofNat_of_lt' (by decide : UInt64.size - 1 < UInt64.size)] at word
        omega
      change (if UInt64.ofNat (i+1) = tombstoneWord ∨ UInt64.ofNat (i+1) = 0 then _ else _) = _
      simp only [nonTomb, nonzero, or_self, ite_false]

private theorem firstFree_mem {C : Type} (s : Slots C) (xs : List Nat) (p : Nat)
    (h : firstFree s xs = some p) : p ∈ xs := by
  induction xs with
  | nil => simp [firstFree] at h
  | cons a xs ih =>
    cases cell : s a <;> simp [firstFree, cell] at h <;> simp_all

private theorem placed (laws : LawfulKeys eq hash) (slots : Array UInt64) (s : Slots (KeyClass laws))
    (encoded : Encoded slots s) (q : KeyClass laws) (i p : Nat)
    (width : i + 1 < UInt64.size - 1) (positive : 0 < slots.size)
    (free : firstFree s (rawPath laws slots.size q) = some p) :
    ∃ out, placeWord slots (FlatTableSlotOf.classHash laws q) i = some (out, dead (s p)) ∧
      out.size = slots.size ∧ Encoded out (store s p (.occupied q i)) := by
  have inside := (path_covers laws _ positive q p).mp (firstFree_mem s _ p free)
  have ran := (firstVacant slots s encoded _).trans free
  let updated := slots.setIfInBounds p (UInt64.ofNat (i + 1))
  refine ⟨updated, ?_, by simp [updated], ?_, ?_⟩
  · unfold placeWord
    change slotOfWord (words slots) tombstoneWord (walk slots.size (FlatTableSlotOf.classHash laws q)) = some p at ran
    rw [ran]
    change some (updated, words slots p == tombstoneWord) = some (updated, dead (s p))
    simp only [Option.some.injEq, Prod.mk.injEq, true_and]
    rw [encoded.1]
    cases hs : s p with
    | empty =>
      have nonzero : tombstoneWord ≠ 0 := by decide
      exact beq_eq_false_iff_ne.mpr (Ne.symm nonzero)
    | tombstone => exact beq_self_eq_true _
    | occupied k j =>
      have bound := encoded.2 p k j hs
      have h : UInt64.ofNat (j + 1) ≠ tombstoneWord := by
        intro h
        have val := UInt64.toNat_ofNat_of_lt' (show j + 1 < UInt64.size by omega)
        rw [h, tombstoneWord, UInt64.toNat_ofNat_of_lt' (by decide : UInt64.size - 1 < UInt64.size)] at val
        omega
      exact beq_eq_false_iff_ne.mpr h
  · intro a
    by_cases same : a = p
    · subst a
      simp [updated, words, Array.getElem?_setIfInBounds_self_of_lt inside, store, encodeSlot]
    · rw [encode_store]
      simpa [updated, words, same, Array.getElem?_setIfInBounds_ne (Ne.symm same)] using encoded.1 a
  · intro a k j hs
    by_cases same : a = p
    · simp [store, same] at hs
      exact hs.2 ▸ width
    · exact encoded.2 a k j (by simpa [store, same] using hs)

private theorem rebuild_snoc {C : Type} (path : Paths C) (s : Slots C) (entries : List (C × Nat))
    (q : C) (i : Nat) :
    rebuildSlots path s (entries ++ [(q, i)]) =
      (rebuildSlots path s entries).bind fun mid =>
        (firstFree mid (path q)).map fun p => store mid p (.occupied q i) := by
  induction entries generalizing s with
  | nil => cases run : firstFree s (path q) <;> simp [rebuildSlots, run]
  | cons entry rest ih =>
    obtain ⟨k, j⟩ := entry
    simp [rebuildSlots, ih, Option.bind_assoc]

private theorem noRebuiltTombs {C : Type} (path : Paths C) (start built : Slots C)
    (entries : List (C × Nat)) (clean : ∀ a, start a ≠ .tombstone)
    (run : rebuildSlots path start entries = some built) : ∀ a, built a ≠ .tombstone := by
  induction entries generalizing start with
  | nil => simp [rebuildSlots] at run; simpa [← run] using clean
  | cons entry rest ih =>
    obtain ⟨x, i⟩ := entry
    simp only [rebuildSlots, Option.bind_eq_some_iff] at run
    obtain ⟨p, _, after⟩ := run
    apply ih _ _ after
    intro a
    by_cases same : a = p <;> simp [store, same, clean]

private theorem rebuilt (laws : LawfulKeys eq hash) (t : Table K V) (valid : Valid laws t)
    (capacity : Nat) (positive : 0 < capacity) (count : Nat) (inside : count ≤ t.keys.size)
    (width : t.keys.size + 1 < UInt64.size - 1)
    (s : Slots (KeyClass laws))
    (run : rebuildSlots (rawPath laws capacity) (fun _ => .empty)
      (denseRows (rawKey laws (rows t.keys)) count) = some s) :
    ∃ out, rebuildWords capacity t.hashes count = some out ∧ out.size = capacity ∧ Encoded out s := by
  induction count generalizing s with
  | zero =>
    simp [denseRows, rebuildSlots] at run
    subst s
    refine ⟨_, rfl, by simp, ?_, by simp⟩
    intro a
    by_cases inRange : a < capacity <;> simp [words, encodeSlot, inRange]
  | succ n ih =>
    obtain ⟨k, key, cached, _⟩ := valid.raw.dense n (by omega)
    simp only [denseRows, rawKey, key, Option.map_some, Option.toList_some,
      List.map_cons, List.map_nil] at run
    rw [rebuild_snoc] at run
    cases midRan : rebuildSlots (rawPath laws capacity) (fun _ => .empty)
        (denseRows (rawKey laws (rows t.keys)) n) with
    | none => simp [midRan] at run
    | some mid =>
      obtain ⟨arr, result, size, encoding⟩ := ih (by omega) mid midRan
      have freeExists : ∃ p, firstFree mid (rawPath laws capacity (keyClass laws k)) = some p ∧
          store mid p (.occupied (keyClass laws k) n) = s := by
        simpa only [midRan, Option.bind_some, Option.map_eq_some_iff] using run
      obtain ⟨p, free, rfl⟩ := freeExists
      obtain ⟨out, put, outSize, encoded⟩ := placed laws arr mid encoding (keyClass laws k) n p
        (by omega) (by omega) (by simpa [size] using free)
      have h : words t.hashes n = FlatTableSlotOf.classHash laws (keyClass laws k) := by
        change ((rows t.hashes n).getD 0) = hash k
        rw [cached]; rfl
      exact ⟨out, by simp [rebuildWords, result, h, put], outSize.trans size, encoded⟩

-- Constants of the extracted rebuild_capacity and its checked word limit.
def loadParts := 8
def occupiedParts := 7
def growthFactor := 2
def maxLoadCapacity : Nat := 2 ^ 60

def targetCapacity (capacity size tombs : Nat) :=
  if (size + tombs + 1) * loadParts > capacity * occupiedParts then
    if (size + 1) * growthFactor > capacity then capacity * growthFactor else capacity
  else 0

private theorem capacityDecision (capacity size tombs : Nat) (room : size + tombs < capacity)
    (power : capacity.isPowerOfTwo) (limit : capacity ≤ maxLoadCapacity) :
    let target := targetCapacity capacity size tombs
    (target = 0 → size + tombs + 1 < capacity) ∧
    (target ≠ 0 → size + 1 < target ∧ target.isPowerOfTwo ∧ target < UInt64.size) := by
  have max : capacity ≤ 1152921504606846976 := limit
  unfold targetCapacity loadParts occupiedParts growthFactor
  split <;> (try split) <;> simp_all [Nat.isPowerOfTwo_mul_two_of_isPowerOfTwo,
    show UInt64.size = 18446744073709551616 from rfl] <;> omega

noncomputable def prepare (t : Table K V) (target : Nat) :
    Option (Array UInt64 × UInt64 × UInt64) :=
  if target = 0 then some (t.slots, t.tombs, t.mask) else
    (rebuildWords target t.hashes t.keys.size).map fun xs => (xs, 0, UInt64.ofNat target - 1)

noncomputable def insertWith (capacityFor : Nat → Nat → Nat → Nat)
    (laws : LawfulKeys eq hash) (t : Table K V) (k : K) (v : V) :
    Option (Table K V × Option V) := do
  match position laws t k with
  | some i =>
    return ({ t with vals := t.vals.setIfInBounds i v }, t.vals[i]?)
  | none =>
    let target := capacityFor (t.mask+1).toNat t.keys.size t.tombs.toNat
    let (slots, tombs, mask) ← prepare t target
    let (out, consumed) ← placeWord slots (hash k) t.keys.size
    return (⟨t.keys.push k, t.vals.push v, t.hashes.push (hash k), out, mask,
      if consumed then tombs - 1 else tombs⟩, none)

noncomputable abbrev insert := @insertWith K V eq hash targetCapacity

private theorem appendRows (xs : Array α) (x : α) :
    rows (xs.push x) = appendRow (rows xs) xs.size x := by
  funext i
  by_cases same : i = xs.size <;> simp [rows, appendRow, Array.getElem?_push, same]

theorem insert_contract (laws : LawfulKeys eq hash) (t : Table K V) (k : K) (v : V)
    (valid : Valid laws t) (limit : t.slots.size ≤ maxLoadCapacity) :
    ∃ next result, insert laws t k v = some (next, result) ∧ Valid laws next ∧
      lookup laws next k = some v ∧ result = lookup laws t k := by
  have room := space_before_insert valid.raw
  have max : t.slots.size ≤ 1152921504606846976 := limit
  have capFits : t.slots.size < UInt64.size - 1 := by change _ < 18446744073709551615; omega
  have sizeFits : t.keys.size + 1 < UInt64.size - 1 := by omega
  have pos : 0 < t.slots.size := by omega
  have mask : (t.mask + 1).toNat = t.slots.size := by
    rw [valid.mask, UInt64.sub_add_cancel, UInt64.toNat_ofNat_of_lt' valid.representable]
  let target := targetCapacity t.slots.size t.keys.size t.tombs.toNat
  have policy := capacityDecision _ _ _ room valid.power limit
  have model := source_insert_contract valid.raw capFits t.vals valid.values k v target
    policy.1 (fun nonzero => (policy.2 nonzero).1)
  cases found : position laws t k with
  | some i =>
    unfold position at found
    simp only [found] at model
    let next := { t with vals := t.vals.setIfInBounds i v }
    refine ⟨next, t.vals[i]?, by simp [insert, insertWith, position, found, next], ?_, ?_, by simp [lookup, position, found, rows]⟩
    · exact { valid with values := by simpa [next] using valid.values }
    · change (rawPosition laws _ _ _ _ k).bind _ = some v
      rw [found]
      exact model.2.1
  | none =>
    unfold position at found
    simp only [found] at model
    obtain ⟨mid, n, tomb, p, ready, free, index, binding, previous⟩ := model
    have prepared : ∃ (arr : Array UInt64) (tombs mask : UInt64), prepare t target = some (arr, tombs, mask) ∧
        arr.size = n ∧ tombs.toNat = tomb ∧ mask = UInt64.ofNat n - 1 ∧
        n.isPowerOfTwo ∧ n < UInt64.size ∧ 0 < n ∧ Encoded arr mid := by
      by_cases keep : target = 0
      · simp only [preInsert, keep, ite_true, Option.some.injEq, Prod.mk.injEq] at ready
        obtain ⟨rfl, rfl, rfl⟩ := ready
        refine ⟨_, _, _, by simp [prepare, keep], rfl, rfl, valid.mask, valid.power,
          valid.representable, pos, fun a => (encode_checked_slots valid.raw a).symm, ?_⟩
        intro a q j cell
        have h := ((source_index_refines valid.raw).decoded a q j cell).1
        omega
      · have ⟨spare, pow, fit⟩ := policy.2 keep
        simp only [preInsert, keep, ite_false, Option.map_eq_some_iff] at ready
        obtain ⟨built, run, state⟩ := ready
        simp only [Prod.mk.injEq] at state
        obtain ⟨rfl, rfl, rfl⟩ := state
        obtain ⟨arr, done_, width, encoding⟩ := rebuilt laws t valid target (by omega)
          t.keys.size (by omega) sizeFits built run
        exact ⟨_, 0, _, by simp [prepare, keep, done_], width, rfl, rfl, pow, fit, by omega, encoding⟩
    obtain ⟨arr, tombs, maskWord, prepared, width, tombCount, maskEq, power, nFits, nPos, encoding⟩ := prepared
    obtain ⟨out, put, outSize, encoded⟩ := placed laws arr mid encoding (keyClass laws k) t.keys.size p
      sizeFits (by omega) (by simpa [width] using free)
    let consumed := dead (mid p)
    let count := if consumed then tombs - 1 else tombs
    let next : Table K V := ⟨t.keys.push k, t.vals.push v, t.hashes.push (hash k), out, maskWord, count⟩
    have placedWord : placeWord arr (hash k) t.keys.size = some (out, consumed) := put
    have slotSize : out.size = n := outSize.trans width
    have written := funext encoded.1
    have countEq : count.toNat = if consumed then tomb - 1 else tomb := by
      cases deadCell : consumed with
      | false => simp [count, deadCell, tombCount]
      | true =>
        have deadReal : mid p = .tombstone := by
          cases h : mid p <;> simp_all [consumed, dead]
        have tombPositive : 0 < tomb := by
          by_cases keep : target = 0
          · simp only [preInsert, keep, ite_true, Option.some.injEq, Prod.mk.injEq] at ready
            obtain ⟨rfl, rfl, rfl⟩ := ready
            have w := encode_checked_slots valid.raw p
            change decodeSlot laws (rows t.keys) (words t.slots p) = .tombstone at deadReal
            rw [deadReal] at w
            have inRange : p < t.slots.size :=
              (path_covers laws _ pos (keyClass laws k) p).mp (firstFree_mem _ _ p free)
            rw [← valid.raw.tombstones]
            exact List.countP_pos_iff.mpr ⟨p, List.mem_range.mpr inRange, by simp [← w, encodeSlot]⟩
          · -- A freshly rebuilt index contains only empty and occupied slots.
            simp only [preInsert, keep, ite_false, Option.map_eq_some_iff] at ready
            obtain ⟨built, run, state⟩ := ready
            have fresh := noRebuiltTombs _ _ _ _ (by simp) run
            simp only [Prod.mk.injEq] at state
            rw [state.1] at fresh
            exact False.elim (fresh p deadReal)
        have atLeast : 1 ≤ tombs := UInt64.le_iff_toNat_le.mpr (by change 1 ≤ tombs.toNat; omega)
        simp [count, deadCell, UInt64.toNat_sub_of_le _ _ atLeast, tombCount]
    have ak := appendRows t.keys k
    have ah := appendRows t.hashes (hash k)
    rw [valid.hashes] at ah
    refine ⟨next, none, ?_, ?_, ?_, by simp [lookup, position, found]⟩
    · simp only [insert, insertWith, position, found, mask]
      rw [prepared]
      change (do let (out_, dead_) ← placeWord arr (hash k) t.keys.size
                 pure (_, _)) = _
      rw [placedWord]
      rfl
    · refine ⟨slotSize ▸ nFits, slotSize ▸ power, slotSize ▸ maskEq,
        by simp [next, valid.values], by simp [next, valid.hashes], ?_⟩
      simpa only [next, written, ak, ah, slotSize, countEq, Array.size_push, valid.values] using index
    · unfold lookup position
      change (rawPosition laws (words out) (rows (t.keys.push k)) (rows (t.hashes.push (hash k))) out.size k).bind
        (fun j => (t.vals.push v)[j]?) = some v
      rw [written, ak, ah, slotSize]
      exact binding

-- Native observation rule for the public drivers. A failed payload lookup
-- implies a failed *key* lookup only because every reachable position
-- indexes a payload. This implication is needed for !contains_key.
theorem presence (laws : LawfulKeys eq hash) (t : Table K V) (k : K)
    (valid : Valid laws t) :
    (lookup laws t k).isSome = (position laws t k).isSome := by
  unfold lookup position rawPosition
  cases found : rawFind laws (words t.slots) (rows t.keys) (rows t.hashes) t.slots.size k with
  | none => rfl
  | some p =>
    obtain ⟨_, cell⟩ := raw_slot_refines laws (rows t.keys) (words t.slots)
      (fun j => (rows t.hashes j).getD 0) k _ p found
    have fits : denseIndex (words t.slots p) < t.vals.size := by
      rw [valid.values]
      exact ((source_index_refines valid.raw).decoded _ _ _ cell).1
    simp [rows, fits]

-- The propositional checker observes an arbitrary predicate on snapshots.
-- Equality for every observation is complete even without an Eq instance.
theorem observations_iff (x y : Option V) :
    (∀ observe : Option V → Bool, observe x = observe y) ↔ x = y := by
  classical
  constructor
  · intro h
    simpa using h (fun z => decide (x = z))
  · intro h observe
    exact congrArg observe h

-- The source permits skipping either side of an edit and discarding the
-- return. A receipt must still justify *each* requested observation. The
-- proper public drivers choose both edits and preserve the previous value.
structure Action where
  changesHit : Bool
  returnsHit : Bool
  appends : Bool

noncomputable def editAction (laws : LawfulKeys eq hash)
    (t : Table K V) (k : K) (incoming : Option V) :=
  match incoming with
  | some v => insert laws t k v
  | none => remove laws t k

noncomputable def runAction (a : Action) (laws : LawfulKeys eq hash)
    (t : Table K V) (k : K) (incoming : Option V) : Option (Table K V × Option V) :=
  if (if (position laws t k).isSome then a.changesHit else a.appends && incoming.isSome) then
    (editAction laws t k incoming).map fun pair => (pair.1, if a.returnsHit then pair.2 else none)
  else some (t, none)

theorem action_observations (a : Action) (laws : LawfulKeys eq hash)
    (t : Table K V) (k : K) (incoming : Option V) (valid : Valid laws t)
    (bound : incoming.isSome → t.slots.size ≤ maxLoadCapacity)
    (returns : a.returnsHit → a.changesHit) :
    let hit := (position laws t k).isSome
    ∃ next result, runAction a laws t k incoming = some (next, result) ∧ Valid laws next ∧
      (∀ observe : Option V → Bool,
        observe result = (if hit && a.returnsHit then observe (lookup laws t k) else observe none) ∧
        observe (lookup laws next k) =
          (if hit then (if a.changesHit then observe incoming else observe (lookup laws t k))
           else if a.appends then observe incoming else observe none)) ∧
      (incoming = none → ∀ q, eq q k = false → lookup laws next q = lookup laws t q) := by
  have miss : (position laws t k).isSome = false → lookup laws t k = none := by
    rw [← presence laws t k valid]
    cases lookup laws t k <;> simp
  have step : ∃ next result,
      editAction laws t k incoming = some (next, result) ∧
      Valid laws next ∧ lookup laws next k = incoming ∧ result = lookup laws t k ∧
      (incoming = none → ∀ q, eq q k = false → lookup laws next q = lookup laws t q) := by
    cases incoming with
    | none =>
      obtain ⟨next, result, ran, kept, absent, old, other⟩ := remove_contract laws t k valid
      exact ⟨next, result, ran, kept, by simp [lookup, absent], old, fun _ => other⟩
    | some v =>
      obtain ⟨next, result, ran, kept, read, old⟩ := insert_contract laws t k v valid (bound rfl)
      exact ⟨next, result, ran, kept, read, old, by simp⟩
  obtain ⟨next, result, ran, kept, read, old, other⟩ := step
  dsimp only
  unfold runAction
  by_cases edit : (if (position laws t k).isSome then a.changesHit else a.appends && incoming.isSome) = true
  · rw [ite_eq_left edit, ran]
    refine ⟨next, if a.returnsHit then result else none, rfl, kept, ?_, other⟩
    intro observe
    rw [read, old]
    grind
  · rw [ite_eq_right edit]
    refine ⟨t, none, rfl, valid, ?_, fun _ _ _ => rfl⟩
    intro observe
    cases incoming <;> grind

theorem insert_action (laws : LawfulKeys eq hash) (t : Table K V) (k : K) (v : V) :
    runAction ⟨true, true, true⟩ laws t k (some v) = insert laws t k v := by
  simp [runAction, editAction]

theorem remove_action (laws : LawfulKeys eq hash) (t : Table K V) (k : K) :
    runAction ⟨true, true, false⟩ laws t k none = remove laws t k := by
  cases found : rawFind laws (words t.slots) (rows t.keys) (rows t.hashes) t.slots.size k with
  | none => simp [runAction, position, rawPosition, found, remove, removeWith]
  | some _ => simp [runAction, position, rawPosition, found, editAction]

-- No validity, capacity or termination hypothesis is needed for a
-- normal-return bound. The masked home and every later masked index
-- satisfy the same bound even after unsigned increment wraps.
def probeIndex (hashWord mask : UInt64) : Nat → UInt64
  | 0 => hashWord &&& mask
  | n + 1 => (probeIndex hashWord mask n + 1) &&& mask

theorem probe_index_bound (hashWord mask : UInt64) (n : Nat) :
    probeIndex hashWord mask n ≤ mask := by
  apply UInt64.le_iff_toNat_le.mpr
  cases n <;> simp only [probeIndex, UInt64.toNat_and] <;> exact Nat.and_le_right

-- Unlike dense_edits, the length projections do not require a valid
-- hole or a last index equal to the tail. A failed update is a no-op.
theorem dense_lengths (xs : Array V) (hole last : Nat) :
    (editRows xs hole last).size = xs.size - 1 ∧
    (editValues xs hole last).size = xs.size - 1 := by
  constructor
  · unfold editRows
    split
    · simp
    · split <;> simp
  · unfold editValues
    split
    · simp
    · split <;> simp

theorem keys_into_length (out keys : Array K) :
    UInt64.ofNat (out ++ keys).size = UInt64.ofNat out.size + UInt64.ofNat keys.size := by
  rw [Array.size_append, UInt64.ofNat_add]

theorem missing_entry (keys : Array K) (vals : Array V) (i : Nat)
    (outside : keys.size ≤ i ∨ vals.size ≤ i) :
    (keys[i]?.bind fun k => vals[i]?.map fun v => (k, v)) = none := by
  rcases outside with h | h
  · simp [Array.getElem?_eq_none h]
  · cases keys[i]? <;> simp [Array.getElem?_eq_none h]

theorem entry_exact (keys : Array K) (vals : Array V) (i : Nat) :
    (keys[i]?.bind fun k => vals[i]?.map fun v => (k, v)) =
      if h : i < keys.size ∧ i < vals.size then some (keys[i]'h.1, vals[i]'h.2) else none := by
  split
  · rename_i h
    simp [h.1, h.2]
  · exact missing_entry keys vals i (by omega)

-- A normal callback result is always wrapped in some, including when R
-- itself is optional. Only the pre-call lookup determines the outer tag.
theorem callback_tag (vals : Array V) (i : Nat) (f : V → R) :
    vals[i]?.map f = none ↔ vals.size ≤ i := by
  by_cases h : i < vals.size
  · simp [h, Nat.not_le_of_gt h]
  · have outside := Nat.le_of_not_gt h
    simp [outside]

end Vesper.FlatTableGrowth
