namespace Vesper.ArenaCorrespondence

/-- The memo mask and growth test come from egraph_new and
memo_insert. The proof below checks these sizes on the emitted CFG. -/
def memoSize : Nat := 64
def memoLimit : Nat := memoSize / 2 - 1

/-- 1024 layers suffice for the search body, including a full cycle
of collision probes and replay of all nine pending nodes. -/
def searchDepth : Nat := 1024

structure GraphKey where
  op : UInt32
  data : Int64
  left : UInt32
  right : UInt32

def GraphKey.hash (key : GraphKey) := mix key.op key.data key.left key.right

def noNode : UInt32 := 4294967295

def slotIndex (s : UInt32) : UInt64 := UInt64.ofInt (Int.ofNat (s-1).toNat)

noncomputable def slotFuel (n : Nat) (g : EGraph) (k : GraphKey) (pos : UInt64) :
    Option (UInt64 × UInt32) :=
  «$block_EGraph::slot_of_1$fuel» n pos k.left k.right k.data k.hash k.op g

variable (g : EGraph) (k : GraphKey) (pos : UInt64)

theorem slot_empty (n : Nat) (empty : u32_at g.slots pos = 0) :
    slotFuel (n+2) g k pos = some (pos, noNode) := by
  simp only [slotFuel, «$block_EGraph::slot_of_1$fuel», empty]
  rfl

theorem slot_step (n : Nat) (s : UInt32) (occupied : u32_at g.slots pos = s) (nz : s ≠ 0)
    (different : u32_at g.memo_op (slotIndex s) ≠ k.op) :
    slotFuel (n+13) g k pos = slotFuel n g k ((pos+1) &&& g.slot_mask) := by
  unfold slotFuel
  rw [«$block_EGraph::slot_of_1$fuel»]
  simp only [occupied, beq_iff_eq, nz, ↓reduceIte,
    «$block_EGraph::slot_of_4$fuel», «$block_EGraph::slot_of_5$fuel»]
  split
  · simp only [«$block_EGraph::slot_of_7$fuel», «$block_EGraph::slot_of_9$fuel»]
    unfold slotIndex at different
    simp only [beq_iff_eq, different, ↓reduceIte]
    rfl
  · rfl

def StoredKey (s : UInt32) : Prop :=
  u64_at g.memo_hash (slotIndex s) = k.hash ∧
  u32_at g.memo_op (slotIndex s) = k.op ∧
  i64_at g.memo_data (slotIndex s) = k.data ∧
  u32_at g.memo_child0 (slotIndex s) = k.left ∧
  u32_at g.memo_child1 (slotIndex s) = k.right

theorem slot_hit (n : Nat) (s : UInt32) (occupied : u32_at g.slots pos = s) (nz : s ≠ 0)
    (matchesKey : StoredKey g k s) :
    slotFuel (n+12) g k pos = some (pos, s-1) := by
  obtain ⟨hash, op, data, left, right⟩ := matchesKey
  unfold slotIndex at *
  simp only [slotFuel, occupied, beq_iff_eq, nz, ↓reduceIte, hash, op, data, left, right,
    «$block_EGraph::slot_of_1$fuel», «$block_EGraph::slot_of_4$fuel»,
    «$block_EGraph::slot_of_5$fuel», «$block_EGraph::slot_of_7$fuel»,
    «$block_EGraph::slot_of_9$fuel», «$block_EGraph::slot_of_10$fuel»,
    «$block_EGraph::slot_of_12$fuel», «$block_EGraph::slot_of_13$fuel»,
    «$block_EGraph::slot_of_15$fuel», «$block_EGraph::slot_of_16$fuel»,
    «$block_EGraph::slot_of_18$fuel», «$block_EGraph::slot_of_19$fuel»]
  have eq (v : UInt32) : UInt32.ofInt (Int.ofNat (UInt64.ofInt (Int.ofNat v.toNat)).toNat) = v := by
    change UInt32.ofInt (Int.ofNat (UInt64.ofInt (↑v.toNat)).toNat) = v
    rw [index_widen]
    rw [← UInt32.toNat_inj, UInt32.ofInt, UInt32.toNat_ofNat',
      Int.toNat_emod (x := Int.ofNat v.toNat) (Int.natCast_nonneg _) (by decide)]
    change v.toNat % 2^32 % 2^32 = _
    rw [Nat.mod_mod, Nat.mod_eq_of_lt (show v.toNat < 2^32 from v.toBitVec.isLt)]
  rw [eq]
  rfl

open _root_.Lookup.Vesper.InternerProof

theorem slot_read (slots : Array UInt32) (i : UInt64) (x : UInt32)
    (read : slots[i.toNat]? = some x) : u32_at slots i = x := by
  simp [u32_at, Id.run, pure, read, unwrap_exact]

theorem rebuilt_slots {size : Nat} {mask : UInt64} {hashes : Array UInt64} {slots : Array UInt32}
    (built : Rebuilt size mask hashes slots) (fit : hashes.size < 2^32) :
    ∀ (j : Nat) (s : UInt32), slots[j]? = some s → s ≠ 0 → (s-1).toNat < hashes.size := by
  induction built with
  | empty =>
    intro j s get nz
    simp [Array.getElem?_replicate] at get
    exact (nz get.2.symm).elim
  | place built h steps occupied empty ih =>
    simp only [Array.size_push] at fit ⊢
    intro j s get nz
    rw [Array.getElem?_setIfInBounds] at get
    split at get
    · split at get
      · obtain rfl := Option.some.inj get
        simp
        omega
      · contradiction
    · exact Nat.lt_succ_of_lt (ih (by omega) j s get nz)

def GraphIndex : Prop :=
  WellIndexed g.slots g.slot_mask g.memo_hash ∧
  g.slots.size = memoSize ∧ g.memo_hash.size < g.slots.size ∧
  (∀ (j : Nat) (s : UInt32), g.slots[j]? = some s → s ≠ 0 → (s-1).toNat < g.memo_hash.size) ∧
  ∀ i : UInt32, i.toNat < g.memo_hash.size → u32_at g.memo_op (slotIndex (i+1)) = i

theorem slot_distinct (valid : GraphIndex g) (j : Nat) (s : UInt32)
    (get : g.slots[j]? = some s) (nz : s ≠ 0) :
    u32_at g.memo_op (slotIndex s) = s-1 := by
  have eq := valid.2.2.2.2 (s-1) (valid.2.2.2.1 j s get nz)
  simpa using eq

theorem slot_scan {depth : Nat} (valid : GraphIndex g)
    (prior : Occupied g.slots g.slot_mask k.hash depth)
    (fresh : ∀ j, j < depth → g.slots[(visit g.slot_mask k.hash j).toNat]? ≠ some (k.op+1))
    (n : Nat) :
    slotFuel (n+13*depth) g k (k.hash &&& g.slot_mask) =
      slotFuel n g k (visit g.slot_mask k.hash depth) := by
  induction depth generalizing n with
  | zero => rfl
  | succ depth ih =>
    have former : Occupied g.slots g.slot_mask k.hash depth :=
      fun j lt => prior j (by omega)
    rw [Nat.mul_succ, ← Nat.add_assoc, Nat.add_right_comm,
      ih former (fun j lt => fresh j (by omega))]
    obtain ⟨s, get, nz⟩ := prior _ (Nat.lt_succ_self depth)
    refine slot_step g k _ n s (slot_read _ _ s get) nz ?_
    rw [slot_distinct g valid _ s get nz]
    intro same
    apply fresh _ (Nat.lt_succ_self depth)
    rw [get, ← same]
    simp

/-- A full cycle has 64 slots. Every collision consumes 13 CFG
transitions and the two entry blocks precede the first probe. -/
def probeBudget := 2 + 13 * memoSize

noncomputable def graphProbe (g : EGraph) (k : GraphKey) (n : Nat) : Option (UInt64 × UInt32) :=
  «EGraph::slot_of$fuel» n g k.hash k.op k.data k.left k.right

theorem slot_arrive {depth : Nat} (valid : GraphIndex g)
    (prior : Occupied g.slots g.slot_mask k.hash depth)
    (fresh : ∀ j, j < depth → g.slots[(visit g.slot_mask k.hash j).toNat]? ≠ some (k.op+1))
    (n : Nat) (enough : probeBudget ≤ n) (short : depth < memoSize) :
    ∃ left, 12 ≤ left ∧ graphProbe g k n =
      slotFuel left g k (visit g.slot_mask k.hash depth) := by
  unfold probeBudget memoSize at enough
  unfold memoSize at short
  let left := n - 2 - 13 * depth
  have eq : n = left + 13 * depth + 2 := by unfold left; omega
  refine ⟨left, by unfold left; omega, ?_⟩
  rw [eq, ← slot_scan g k valid prior fresh left]
  rfl

theorem slot_fresh (valid : GraphIndex g) (newOp : k.op.toNat = g.memo_hash.size) :
    ∃ depth, Occupied g.slots g.slot_mask k.hash depth ∧
      g.slots[(visit g.slot_mask k.hash depth).toNat]? = some 0 ∧
      ∀ n ≥ probeBudget, graphProbe g k n = some (visit g.slot_mask k.hash depth, noNode) := by
  obtain ⟨depth, short, prior, empty⟩ := indexed_available valid.1 valid.2.2.1 k.hash
  rw [valid.2.1] at short
  refine ⟨depth, prior, empty, ?_⟩
  intro n enough
  have fresh : ∀ j, j < depth → g.slots[(visit g.slot_mask k.hash j).toNat]? ≠ some (k.op+1) := by
    intro j earlier get
    obtain ⟨s, seen, nz⟩ := prior j earlier
    rw [get] at seen
    obtain rfl := Option.some.inj seen
    have lt := valid.2.2.2.1 _ _ get nz
    simp [newOp] at lt
  obtain ⟨left, room, arrived⟩ := slot_arrive g k valid prior fresh n enough short
  rw [arrived, show left = (left-2) + 2 by omega]
  exact slot_empty g k _ _ (slot_read _ _ _ empty)

theorem slot_existing (valid : GraphIndex g)
    (indexed : g.memo_hash[k.op.toNat]? = some k.hash)
    (stored : StoredKey g k (k.op+1)) :
    ∃ pos, ∀ n ≥ probeBudget, graphProbe g k n = some (pos, k.op) := by
  obtain ⟨endpoint, path, target, nz⟩ := index_has_target valid.1.2.1 indexed
  obtain ⟨stop, short, _, empty⟩ := indexed_available valid.1 valid.2.2.1 k.hash
  rw [valid.2.1] at short
  have bounded : endpoint ≤ stop := by
    apply Nat.le_of_not_gt
    intro bad
    obtain ⟨s, get, h⟩ := path stop (by omega)
    exact h (Option.some.inj (get.symm.trans empty))
  have earliest (i : Nat) (hit : g.slots[(visit g.slot_mask k.hash i).toNat]? = some (k.op+1)) :
      ∃ d, d ≤ i ∧ g.slots[(visit g.slot_mask k.hash d).toNat]? = some (k.op+1) ∧
        ∀ j, j < d → g.slots[(visit g.slot_mask k.hash j).toNat]? ≠ some (k.op+1) := by
    induction i using Nat.strongRecOn with
    | ind i ih =>
      by_cases old : ∃ j, j < i ∧ g.slots[(visit g.slot_mask k.hash j).toNat]? = some (k.op+1)
      · obtain ⟨j, smaller, seen⟩ := old
        obtain ⟨d, le, found⟩ := ih j smaller seen
        exact ⟨d, by omega, found⟩
      exact ⟨i, Nat.le_refl i, hit, fun j lt eq => old ⟨j,lt,eq⟩⟩
  obtain ⟨depth, le, found, fresh⟩ := earliest endpoint target
  refine ⟨visit g.slot_mask k.hash depth, ?_⟩
  intro n enough
  have prior : Occupied g.slots g.slot_mask k.hash depth := fun j lt => path j (by omega)
  obtain ⟨left, room, arrived⟩ := slot_arrive g k valid prior fresh n enough (by omega)
  rw [arrived, show left = left-12 + 12 by omega, slot_hit g k _ _ _ (slot_read _ _ _ found) nz stored]
  simp

def memoMask : UInt64 := 63

def MemoBuilt : Prop := Rebuilt memoSize memoMask g.memo_hash g.slots

def DenseMemo : Prop :=
  g.slot_mask = memoMask ∧ g.memo_hash.size < memoSize ∧
    g.memo_op = (Array.range g.memo_hash.size).map Nat.toUInt32

theorem graph_index (built : MemoBuilt g) (dense : DenseMemo g) : GraphIndex g := by
  obtain ⟨mask, room, ops⟩ := dense
  have cap : Capacity (Array.replicate memoSize 0) memoMask := ⟨6, by decide, rfl, rfl⟩
  have fit : g.memo_hash.size < 2^32 := Nat.lt_trans room (by decide)
  obtain ⟨size, stable⟩ := reindexed cap fit built
  refine ⟨mask.symm ▸ stable, size, by rw [size]; exact room, rebuilt_slots built fit, ?_⟩
  intro i lt
  apply slot_read
  have eq : (slotIndex (i+1)).toNat = i.toNat := by
    unfold slotIndex
    rw [show i+1-1 = i by simp]
    exact index_widen i
  rw [ops, eq, Array.getElem?_map, Array.getElem?_range]
  simp [lt]

theorem memo_miss (n : Nat) (enough : n ≥ probeBudget+2) (built : MemoBuilt g)
    (dense : DenseMemo g) (fresh : k.op.toNat = g.memo_hash.size) :
    «EGraph::memo_get$fuel» (m := Option) n g k.op k.data k.left k.right = some noNode := by
  obtain ⟨depth, _, _, run⟩ := slot_fresh g k (graph_index g built dense) fresh
  obtain ⟨m, rfl⟩ : ∃ m, n = m+4 := ⟨n-4, by unfold probeBudget memoSize at enough; omega⟩
  have probe := run (m+2) (by omega)
  unfold graphProbe GraphKey.hash at probe
  simp only [«EGraph::memo_get$fuel», «$block_EGraph::memo_get_0$fuel», probe]
  rfl

def appendMemo (slots : Array UInt32) : EGraph :=
  { g with
    memo_op := g.memo_op.push k.op
    memo_data := g.memo_data.push k.data
    memo_child0 := g.memo_child0.push k.left
    memo_child1 := g.memo_child1.push k.right
    memo_id := g.memo_id.push k.op
    memo_hash := g.memo_hash.push k.hash
    slots := slots }

theorem memo_append (built : MemoBuilt g) (dense : DenseMemo g) (fresh : k.op.toNat = g.memo_hash.size)
    (ids : g.memo_id.size = g.memo_hash.size) (space : g.memo_hash.size < memoLimit) :
    ∃ slots, MemoBuilt (appendMemo g k slots) ∧
      ∀ n ≥ probeBudget+2, «EGraph::memo_insert$fuel» (m := Option) n g k.op k.data k.left k.right k.op =
        some (noNode, appendMemo g k slots) := by
  unfold memoLimit memoSize at space
  obtain ⟨depth, path, empty, run⟩ := slot_fresh g k (graph_index g built dense) fresh
  rw [dense.1] at path empty
  refine ⟨_, Rebuilt.place built k.hash depth path empty, ?_⟩
  intro n enough
  obtain ⟨m, rfl⟩ : ∃ m, n = m+6 := ⟨n-6, by unfold probeBudget memoSize at enough; omega⟩
  have probe := run (m+4) (by omega)
  unfold graphProbe GraphKey.hash at probe
  have small : (g.memo_id.size.toUInt64 + 1)*2 ≤ g.slot_mask := by
    rw [dense.1, ids]
    simp [UInt64.le_iff_toNat_le, UInt64.toNat_mul, UInt64.toNat_add, memoMask]
    omega
  have entry : UInt32.ofInt (Int.ofNat (g.memo_id.size.toUInt64+1).toNat) =
      g.memo_hash.size.toUInt32 + 1 := by
    rw [ids, ← UInt32.toNat_inj, UInt32.ofInt, UInt32.toNat_ofNat',
      Int.toNat_emod (x := Int.ofNat _) (Int.natCast_nonneg _) (by decide)]
    simp [UInt64.toNat_add]
    omega
  simp only [«EGraph::memo_insert$fuel», «$block_EGraph::memo_insert_0$fuel», probe,
    Option.bind_eq_bind, Option.bind_some, noNode, bne_self_eq_false, Bool.false_eq_true, ↓reduceIte,
    «$block_EGraph::memo_insert_2$fuel», «$block_EGraph::memo_insert_3$fuel», entry]
  rw [ite_eq_right (by simp; omega), show visit g.slot_mask (mix k.op k.data k.left k.right) depth =
      visit memoMask k.hash depth by rw [dense.1]; rfl]
  rfl

theorem memo_replay (n : Nat) (enough : n ≥ probeBudget+2)
    (built : MemoBuilt g) (dense : DenseMemo g) (valid : k.op ≠ noNode)
    (indexed : g.memo_hash[k.op.toNat]? = some k.hash)
    (stored : StoredKey g k (k.op+1)) (id : g.memo_id[k.op.toNat]? = some k.op) :
    «EGraph::memo_insert$fuel» (m := Option) n g k.op k.data k.left k.right k.op = some (k.op, g) := by
  obtain ⟨pos, run⟩ := slot_existing g k (graph_index g built dense) indexed stored
  obtain ⟨m, rfl⟩ : ∃ m, n = m+3 := ⟨n-3, by unfold probeBudget memoSize at enough; omega⟩
  have probe := run (m+1) (by omega)
  unfold graphProbe GraphKey.hash at probe
  unfold noNode at valid
  simp only [«EGraph::memo_insert$fuel», «$block_EGraph::memo_insert_0$fuel», probe,
    Option.bind_eq_bind, Option.bind_some, bne_iff_ne,
    «$block_EGraph::memo_insert_1$fuel»]
  let index := UInt64.ofInt (Int.ofNat k.op.toNat)
  have atId : g.memo_id[index.toNat]? = some k.op := by
    rw [show index.toNat = k.op.toNat from index_widen k.op]
    exact id
  rw [ite_eq_left valid, slot_read _ index _ atId]
  have back : g.memo_id.setIfInBounds index.toNat k.op = g.memo_id := by
    obtain ⟨inside, value⟩ := Array.getElem?_eq_some_iff.mp atId
    rw [← value, Array.setIfInBounds, dite_eq_left inside, Array.set_getElem_self]
  rw [back]
  rfl

end Vesper.ArenaCorrespondence
