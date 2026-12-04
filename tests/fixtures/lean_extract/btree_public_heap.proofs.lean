import BTreeHeapHelpers
import BTreeArenaContract
import BTreeArenaWords

namespace Vesper.BTreePublicHeap
open BTreeArenaContract BTreeArenaValidity
open BTreeArenaReach (Tree)

private abbrev width := BTreeArenaWords.keysPerRow
private abbrev emptyFuel := width + 3

structure Heap (K V : Type) where
  keys : Array K
  ids : Array UInt64
  counts : Array UInt64
  next : Array UInt64
  prev : Array UInt64
  vals : Array V
  vkeys : Array K
  root : UInt64
  height : UInt64
  size : UInt64

def decodeRow (s : Heap K V) (leaf : Nat) : List (K × Nat) :=
  (BTreeRows.rows s.keys s.ids s.counts leaf).filterMap fun (key, slot) => do
    let k ← key
    let i ← slot
    return (k, i.toNat)

def link (words : Array UInt64) (leaf : Nat) : Option Nat := do
  let id ← words[leaf]?
  if id = none_id then none else some id.toNat

def snapshot (s : Heap K V) : Snapshot K V :=
  ⟨⟨decodeRow s, link s.next, link s.prev⟩, s.vals, s.vkeys, s.size.toNat⟩

def state (s : Heap K V) (tree : Option Tree) (kids : BTreeArenaReach.Arena)
    (seps : Nat → List K) (internalRows : Nat) : ArenaState K V :=
  ⟨snapshot s, kids, seps, tree, s.height.toNat, s.counts.size, internalRows⟩

-- Only padded arenas satisfying these length equations represent physical leaves.
structure Padded (s : Heap K V) : Prop where
  keys : s.keys.size = s.counts.size * width
  ids : s.ids.size = s.keys.size
  next : s.next.size = s.counts.size
  prev : s.prev.size = s.counts.size
  bounded : ∀ r : Nat, (s.counts[r]?.getD (0 : UInt64)).toNat ≤ width

noncomputable def emptyRun (fuel : Nat) (s : Heap K V) (key : K) (value : V) : Option (Option V × Heap K V) := do
  let (ret, keys, ids, counts, next, prev, vals, vkeys, root, height, size) ←
    «empty_branch$fuel» (m := Option) fuel s.keys s.ids s.counts s.next s.prev
      s.vals s.vkeys s.root s.height s.size key value
  return (ret, ⟨keys, ids, counts, next, prev, vals, vkeys, root, height, size⟩)

private def extended (s : Heap K V) (key : K) (value : V) : Heap K V :=
  let base := s.keys.size
  { keys := (s.keys ++ Array.replicate width key).setIfInBounds base key
    ids := (s.ids ++ Array.replicate width none_id).setIfInBounds base 0
    counts := (s.counts.push 0).setIfInBounds s.counts.size 1
    next := s.next.push none_id
    prev := s.prev.push none_id
    vals := s.vals.push value
    vkeys := s.vkeys.push key
    root := s.counts.size.toUInt64
    height := 0
    size := 1 }

private theorem fresh_link (a : Array UInt64) (r : Nat) :
    link (a.push none_id) r = if r = a.size then none else link a r := by
  by_cases h : r = a.size
  · subst r; simp [link]
  · simp [link, Array.getElem?_push, h]

private theorem insert_empty_row (s : Heap K V) (key : K) (value : V) (shape : Padded s)
    (room : (s.counts.size + 1) * width < UInt64.size) (leaf : UInt64) (leafWord : leaf.toNat = s.counts.size) : «insert_leaf_row$fuel» (m := Option) (width+2)
      (s.keys ++ Array.replicate width key) (s.ids ++ Array.replicate width none_id) (s.counts.push 0)
      leaf 0 key 0 = some ((), (extended s key value).keys, (extended s key value).ids,
        (extended s key value).counts) := by
  have base : (leaf * 16).toNat = s.keys.size := by
    rw [UInt64.toNat_mul, leafWord, shape.keys]
    have bound : s.counts.size * width < UInt64.size := by unfold width BTreeArenaWords.keysPerRow at *; omega
    exact Nat.mod_eq_of_lt bound
  have zero : «at» (s.counts.push 0) leaf 0 = 0 := by simp [«at», Id.run, pure, bind, leafWord]
  simp [width, BTreeArenaWords.keysPerRow, «insert_leaf_row$fuel», zero,
      «insert_leaf_entries$fuel», «copy_leaf_entries$fuel», «copy_leaf_range$fuel», write_leaf_entry,
      base, leafWord, extended, Id.run, pure, bind]

private theorem empty_steps (fuel : Nat) (s : Heap K V) (key : K) (value : V) (leaf : UInt64)
    (alloc : «allocate_leaf$fuel» (m := Option) fuel s.keys s.ids s.counts s.next s.prev key =
      some (leaf, s.keys ++ Array.replicate width key, s.ids ++ Array.replicate width none_id,
        s.counts.push 0, s.next.push none_id, s.prev.push none_id))
    (pushed : push_value s.vals s.vkeys key value = (0, s.vals.push value, s.vkeys.push key))
    (step : «insert_leaf_row$fuel» (m := Option) fuel (s.keys ++ Array.replicate width key)
      (s.ids ++ Array.replicate width none_id) (s.counts.push 0) leaf 0 key 0 =
      some ((), (extended s key value).keys, (extended s key value).ids, (extended s key value).counts))
    (leafId : leaf = s.counts.size.toUInt64) :
    emptyRun (fuel+1) s key value = some (none, extended s key value) := by
  unfold emptyRun
  rw [«empty_branch$fuel», alloc, pushed]
  simp only [bind, Option.bind, pure]
  rw [step, leafId]
  simp only [extended]

private theorem empty_writes (s : Heap K V) (key : K) (value : V) (shape : Padded s)
    (noVals : s.vals = #[]) (room : (s.counts.size + 1) * width < UInt64.size) :
    emptyRun emptyFuel s key value = some (none, extended s key value) := by
  have fits : s.counts.size < (none_id).toNat := by
    change s.counts.size < 18446744073709551615
    unfold width BTreeArenaWords.keysPerRow UInt64.size at room; omega
  obtain ⟨leaf, leafWord, _, alloc⟩ :=
    BTreeAllocation.allocate_leaf_frame s.keys s.ids s.counts s.next s.prev key fits
  have leafId : leaf = s.counts.size.toUInt64 := UInt64.toNat_inj.mp (by
    rw [leafWord]; exact (Nat.mod_eq_of_lt (Nat.lt_trans fits none_id.toNat_lt_size)).symm)
  have step := insert_empty_row s key value shape room leaf leafWord
  have pushed : push_value s.vals s.vkeys key value = (0, s.vals.push value, s.vkeys.push key) := by
    simp [push_value, noVals, Id.run, pure]
  exact empty_steps (width+2) s key value leaf alloc pushed step leafId

private theorem empty_row (s : Heap K V) (key : K) (value : V) (shape : Padded s) (r : Nat) :
    BTreeRows.rows (extended s key value).keys (extended s key value).ids (extended s key value).counts r =
      if r = s.counts.size then [(some key, some 0)] else BTreeRows.rows s.keys s.ids s.counts r := by
  have enough : s.keys.size < (s.keys ++ Array.replicate width key).size := by
    simp [width, BTreeArenaWords.keysPerRow]
  have aligned : s.keys.size < (s.ids ++ Array.replicate width none_id).size := by
    simp [shape.ids, width, BTreeArenaWords.keysPerRow]
  have valid : s.counts.size < (s.counts.push 0).size := by simp
  by_cases fresh : r = s.counts.size
  · subst r
    simp only [↓reduceIte, BTreeRows.rows, extended, Array.getElem?_setIfInBounds_self_of_lt valid,
      Option.getD_some]
    change BTreeRows.occupied _ _ s.counts.size 1 = _
    simp [BTreeRows.occupied, show s.counts.size * 16 = s.keys.size from shape.keys.symm,
      Array.getElem?_append, width, BTreeArenaWords.keysPerRow]
    exact Array.getElem?_setIfInBounds_self_of_lt aligned
  · simp only [↓reduceIte, BTreeRows.rows, extended, Array.getElem?_setIfInBounds_ne (Ne.symm fresh),
      Array.getElem?_push, fresh]
    unfold BTreeRows.occupied
    apply List.map_congr_left
    intro i inside
    have j := List.mem_range.mp inside
    have bounds := shape.bounded r
    have live : r < s.counts.size := by
      apply Classical.byContradiction
      intro absent
      have zero := Array.getElem?_eq_none (xs := s.counts) (Nat.le_of_not_lt absent)
      simp [zero] at j
    have offset : r * width + i < s.keys.size := by
      rw [shape.keys]; unfold width BTreeArenaWords.keysPerRow at *; omega
    have needle : r * 16 + i < s.keys.size := offset
    simp [Array.getElem?_append,
      needle, shape.ids]

private theorem empty_representation (s : Heap K V) (key : K) (value : V) (shape : Padded s)
    (zero : s.size = 0) :
    snapshot (extended s key value) =
      Appended (snapshot s) (emptyLeaf (snapshot s).leaves s.counts.size key) key value := by
  have rows : decodeRow (extended s key value) =
      (emptyLeaf (snapshot s).leaves s.counts.size key).row := by
    funext r
    simp only [decodeRow, empty_row s key value shape r, emptyLeaf, setRow, snapshot]
    by_cases h : r = s.counts.size <;> simp [h]
  have forward : link (extended s key value).next =
      (emptyLeaf (snapshot s).leaves s.counts.size key).forward := by
    funext r
    simp [extended, emptyLeaf, snapshot, fresh_link, shape.next]
  have backward : link (extended s key value).prev =
      (emptyLeaf (snapshot s).leaves s.counts.size key).backward := by
    funext r
    simp [extended, emptyLeaf, snapshot, fresh_link, shape.prev]
  unfold snapshot
  rw [rows, forward, backward]
  simp [Appended, extended, snapshot, zero]

private theorem extended_padded (s : Heap K V) (key : K) (value : V) (shape : Padded s) :
    Padded (extended s key value) := by
  constructor
  · simp [extended, shape.keys, Nat.add_mul]
  · simp [extended, shape.ids]
  · simp [extended, shape.next]
  · simp [extended, shape.prev]
  · intro r
    by_cases fresh : r = s.counts.size
    · subst r
      simp [extended, width, BTreeArenaWords.keysPerRow]
    · simpa [extended, Array.getElem?_setIfInBounds_ne (Ne.symm fresh), Array.getElem?_push, fresh]
        using shape.bounded r

-- The concrete call starts at the missing-root sentinel. The interpreter
-- ties the computed root to the tree used for cursor and lookup semantics.
theorem empty_public_contract {cmp : K → K → Ordering} (laws : BTreeDescent.Laws cmp)
    (s : Heap K V) (key : K) (value : V) (shape : Padded s)
    (absent : s.root = none_id) (kids : BTreeArenaReach.Arena) (seps : Nat → List K) (internalRows : Nat)
    (was : WellFormed cmp (state s none kids seps internalRows))
    (room : (s.counts.size + 1) * width < UInt64.size) :
    s.root = none_id ∧ ∃ out,
      emptyRun emptyFuel s key value = some (none, out) ∧
      Padded out ∧ out.root.toNat = s.counts.size ∧ out.root ≠ none_id ∧
      let after := state out (some (.leaf out.root.toNat)) kids seps internalRows
      WellFormed cmp after ∧ (∀ q, get cmp after q = if cmp key q = .eq then some value else none) ∧
      ∀ observed, CursorEntries after observed → BTreeComposition.Ordered cmp observed := by
  let before := state s none kids seps internalRows
  have empty : s.vals = #[] ∧ s.vkeys = #[] ∧ s.size.toNat = 0 := was
  have zero : s.size = 0 := UInt64.toNat_inj.mp empty.2.2
  have fits : s.counts.size < none_id.toNat := by
    unfold width BTreeArenaWords.keysPerRow UInt64.size at room
    change s.counts.size < 18446744073709551615
    omega
  have id : (extended s key value).root.toNat = s.counts.size :=
    Nat.mod_eq_of_lt (Nat.lt_trans fits none_id.toNat_lt_size)
  have present : (extended s key value).root ≠ none_id := by
    intro h; rw [h] at id; omega
  refine ⟨absent, _, empty_writes s key value shape empty.1 room, extended_padded s key value shape, id, present, ?_⟩
  have model : state (extended s key value) (some (.leaf (extended s key value).root.toNat))
      kids seps internalRows = freshRoot before key value := by
    simp only [state, freshRoot, before]
    rw [empty_representation s key value shape zero, id]
    simp [extended]
  rw [model]
  obtain ⟨out, ret, exec, valid, _, bindings, _, ordered⟩ := execute_insert_contract laws before key value was
  change some (freshRoot before key value, none) = some (out, ret) at exec
  cases exec
  exact ⟨valid, bindings, ordered⟩
open BTreeArenaLookup BTreeDescent

private theorem read_filter (xs : List A) (f : A → Option B)
    (defined : ∀ x ∈ xs, f x ≠ none) (i : Nat) :
    (xs.filterMap f)[i]? = xs[i]?.bind f := by
  induction xs generalizing i with
  | nil => simp
  | cons x rest ih =>
    cases head : f x with
    | none => exact False.elim (defined x (by simp) head)
    | some y =>
      cases i <;> simp [head, ih (fun v mem => defined v (by simp [mem]))]

private def pairAt (s : Heap K V) (r i : Nat) : Option (K × Nat) := do
  let key ← s.keys[r * width + i]?
  let slot ← s.ids[r * width + i]?
  return (key, slot.toNat)

private theorem offset_inside (s : Heap K V) (shape : Padded s) (r i : Nat)
    (used : i < (s.counts[r]?.getD (0 : UInt64)).toNat) :
    r < s.counts.size ∧ i < width ∧ r * width + i < s.keys.size := by
  have live : r < s.counts.size := by
    apply Classical.byContradiction
    intro absent
    simp [Array.getElem?_eq_none (xs := s.counts) (Nat.le_of_not_lt absent)] at used
  have bounds : (s.counts[r]?.getD (0 : UInt64)).toNat ≤ width := shape.bounded r
  have size : s.keys.size = s.counts.size * width := shape.keys
  exact ⟨live, by omega, by rw [size]; unfold width BTreeArenaWords.keysPerRow at *; omega⟩

private theorem decoded_at (s : Heap K V) (shape : Padded s) (r pos : Nat) :
    (decodeRow s r)[pos]? = if pos < (s.counts[r]?.getD (0 : UInt64)).toNat then pairAt s r pos else none := by
  let count := (s.counts[r]?.getD (0 : UInt64)).toNat
  have row : decodeRow s r = (List.range count).filterMap (pairAt s r) := by
    simp [decodeRow, BTreeRows.rows, BTreeRows.occupied, List.filterMap_map,
      Function.comp_def, count]
    rfl
  have defined (x : Nat) (mem : x ∈ List.range count) : pairAt s r x ≠ none := by
    have used := List.mem_range.mp mem
    have ok := (offset_inside s shape r x used).2.2
    have ok' : r * width + x < s.ids.size := shape.ids ▸ ok
    simp [pairAt, Array.getElem?_eq_getElem ok, Array.getElem?_eq_getElem ok']
  rw [row, read_filter _ _ defined]
  by_cases inRange : pos < count
  · simp [inRange, count]
  · simp [inRange, count]

private theorem found_pair (cmp : K → K → Ordering) (s : Heap K V) (key : K) (tree : Tree)
    (kids : BTreeArenaReach.Arena) (seps : Nat → List K) (internalRows slot : Nat)
    : let before := state s (some tree) kids seps internalRows
      let leaf := pickedLeaf cmp before tree key
      let pos := insertSlot cmp before leaf key
      foundSlot cmp before tree key = some slot →
      ∃ k, (decodeRow s leaf)[pos]? = some (k, slot) ∧ cmp k key = .eq := by
  intro before leaf pos hit
  change (match ((decodeRow s leaf).map Prod.fst)[pos]? with
    | some k => if cmp k key = .eq then some (((decodeRow s leaf)[pos]?.map Prod.snd).getD 0) else none
    | none => none) = some slot at hit
  rw [List.getElem?_map] at hit
  cases entry : (decodeRow s leaf)[pos]? with
  | none => simp [entry] at hit
  | some item =>
    by_cases equal : cmp item.1 key = .eq
    · simp [entry, equal] at hit
      exact ⟨item.1, by simp [← hit], equal⟩
    · simp [entry, equal] at hit

def probeRun (cmp : K → K → Ordering) (s : Heap K V) (leaf pos : Nat) (key : K) (value : V) :
    (Bool × Option V) × Heap K V :=
  let (answer, vals) := found_branch s.keys s.ids s.vals leaf.toUInt64 pos.toUInt64
    (s.counts[leaf]?.getD 0) key value (fun k q => cmp k q == .eq)
  (answer, {s with vals := vals})

private theorem hit_probe (cmp : K → K → Ordering) (s : Heap K V) (key : K) (value : V)
    (shape : Padded s) (fits : s.keys.size < UInt64.size) (leaf pos slot : Nat) (stored : K)
    (candidate : (decodeRow s leaf)[pos]? = some (stored, slot)) (equal : cmp stored key = .eq) :
    probeRun cmp s leaf pos key value =
      ((true, s.vals[slot]?), {s with vals := s.vals.setIfInBounds slot value}) := by
  rw [decoded_at s shape] at candidate
  split at candidate
  next inside =>
    have limits := offset_inside s shape leaf pos inside
    have goodId : leaf * width + pos < s.ids.size := shape.ids ▸ limits.2.2
    have cell := Array.getElem?_eq_getElem limits.2.2
    have idCell := Array.getElem?_eq_getElem goodId
    simp [pairAt, cell, idCell, bind, pure] at candidate
    have posWord : pos.toUInt64.toNat = pos := Nat.mod_eq_of_lt (by
      obtain ⟨_, h, _⟩ := limits; unfold width BTreeArenaWords.keysPerRow UInt64.size at *; omega)
    have addr : (leaf.toUInt64 * 16 + pos.toUInt64).toNat = leaf * width + pos := by
      change (UInt64.ofNat leaf * UInt64.ofNat width + UInt64.ofNat pos).toNat = _
      rw [← UInt64.ofNat_mul, ← UInt64.ofNat_add]
      exact Nat.mod_eq_of_lt (Nat.lt_trans limits.2.2 fits)
    have guard : pos.toUInt64 < s.counts[leaf]?.getD 0 := by
      rw [UInt64.lt_iff_toNat_lt, posWord]; exact inside
    simp [probeRun, found_branch, Id.run, pure, bind, guard, «at», addr, cell, idCell,
      BTreeArenas.replace_entry, candidate.1, candidate.2, equal]
  next => contradiction

theorem found_public_contract {cmp : K → K → Ordering} (laws : Laws cmp)
    (s : Heap K V) (key : K) (value : V) (shape : Padded s) (fits : s.keys.size < UInt64.size)
    (tree : Tree) (kids : BTreeArenaReach.Arena) (seps : Nat → List K) (internalRows slot : Nat) :
    let before := state s (some tree) kids seps internalRows
    let leaf := pickedLeaf cmp before tree key
    let pos := insertSlot cmp before leaf key
    WellFormed cmp before → foundSlot cmp before tree key = some slot →
    ∃ ret out, probeRun cmp s leaf pos key value = ((true, ret), out) ∧ Padded out ∧
      let after := state out (some tree) kids seps internalRows
      WellFormed cmp after ∧ ret = get cmp before key ∧
      (∀ q, get cmp after q = if cmp key q = .eq then some value else get cmp before q) ∧
      ∀ observed, CursorEntries after observed → BTreeComposition.Ordered cmp observed := by
  intro before leaf pos was hit
  obtain ⟨stored, found, equal⟩ := found_pair cmp s key tree kids seps internalRows slot hit
  let out := {s with vals := s.vals.setIfInBounds slot value}
  have run : InsertReturn cmp before key value (state out (some tree) kids seps internalRows) s.vals[slot]? :=
    .found rfl hit
  obtain ⟨now, previous, edit⟩ := normal_insert_return laws was run
  refine ⟨_, out, hit_probe cmp s key value shape fits leaf pos slot stored found equal, ?_, now, previous, edit, ?_⟩
  · exact ⟨shape.keys, shape.ids, shape.next, shape.prev, shape.bounded⟩
  · let s' := state out (some tree) kids seps internalRows
    have valid : AllocatedRoot cmp s'.data kids seps s'.height tree s'.leafLimit internalRows := now
    obtain ⟨cursor, settled, _, unique⟩ := root_cursor_agrees valid.valid
    intro observed ⟨first, settles, walks⟩
    have same := BTreeArenaCursor.settle_unique settles settled
    subst first
    rw [unique observed walks]
    exact valid.valid.physical.2.reachableLeaves.ordered
private def decodeWord (v : UInt64) := if v = none_id then none else some v.toNat

private theorem read_raw_link (a : Array UInt64) (leaf : UInt64) :
    decodeWord («at» a leaf none_id) = link a leaf.toNat := by
  cases cell : a[leaf.toNat]? <;> simp [decodeWord, link, «at», Id.run, bind, pure, cell]

private theorem pushed_link (a : Array UInt64) (r : Nat) :
    link (a.push none_id) r = link a r := by
  simp only [link, Array.getElem?_push]
  by_cases h : r = a.size
  · subst r; simp
  · simp [h]

private theorem written_link (a : Array UInt64) (i r : Nat) (v : UInt64) (bound : i < a.size) :
    link (a.setIfInBounds i v) r = if r = i then decodeWord v else link a r := by
  by_cases h : r = i
  · subst r; simp [link, decodeWord, Array.getElem?_setIfInBounds_self_of_lt bound]
  · simp only [link, Array.getElem?_setIfInBounds_ne (Ne.symm h), h, ↓reduceIte]

private theorem linked (next prev : Array UInt64) (leaf right old : UInt64)
    (same : next.size = prev.size) (inLeaf : leaf.toNat < next.size)
    (allocated : right.toNat = next.size) (present : right ≠ none_id) (oldLeaf : leaf ≠ none_id)
    (read : decodeWord old = link next leaf.toNat)
    (validNext : ∀ r, link next leaf.toNat = some r → r < next.size) :
    let (_, fwd, bwd) := link_leaf_after (next.push none_id) (prev.push none_id) leaf right old
    ∀ r, link fwd r =
        (if r = leaf.toNat then some right.toNat else if r = right.toNat then link next leaf.toNat else link next r) ∧
      link bwd r =
        (if r = right.toNat then some leaf.toNat else if link next leaf.toNat = some r then some right.toNat else link prev r) := by
  rw [BTreeArenas.split_links]
  dsimp only
  intro r
  have spaceR : right.toNat < (next.push none_id).size := by simp [allocated]
  have spaceP : right.toNat < (prev.push none_id).size := by simp [allocated, same]
  have spaceL : leaf.toNat < ((next.push none_id).setIfInBounds right.toNat old).size := by simp; omega
  constructor
  · rw [written_link _ _ _ _ spaceL, written_link _ _ _ _ spaceR, pushed_link, read]
    simp [decodeWord, present]
  · by_cases last : old = none_id
    · have endLink : link next leaf.toNat = none := by rw [← read, last]; simp [decodeWord]
      simp [last, endLink, written_link _ _ _ _ spaceP, pushed_link, decodeWord, oldLeaf]
    · have live : link next leaf.toNat = some old.toNat := by rw [← read]; simp [decodeWord, last]
      have inside := validNext _ live
      have spaceN : old.toNat < ((prev.push none_id).setIfInBounds right.toNat leaf).size := by simp; omega
      simp only [last, ↓reduceIte, written_link _ _ _ _ spaceN, written_link _ _ _ _ spaceP, pushed_link,
        live, Option.some.injEq, decodeWord, present, oldLeaf]
      by_cases isRight : r = right.toNat
      · have ne : r ≠ old.toNat := by omega
        simp [isRight, Ne.symm (show old.toNat ≠ right.toNat by omega)]
      · by_cases isOld : r = old.toNat
        · simp [isOld, show old.toNat ≠ right.toNat by omega]
        · simp [isRight, isOld, Ne.symm isOld]

noncomputable def splitLinksRun (s : Heap K V) (key : K) (leaf : UInt64) :
    Option (UInt64 × Array UInt64 × Array UInt64) := do
  let (right, _, _, _, next, prev) ← «allocate_leaf$fuel» (m := Option) (width + 2)
    s.keys s.ids s.counts s.next s.prev key
  let (_, fwd, bwd) := link_leaf_after next prev leaf right («at» next leaf none_id)
  return (right, fwd, bwd)

theorem split_links_public (s : Heap K V) (key : K) (shape : Padded s) (leaf : UInt64)
    (inside : leaf.toNat < s.counts.size) (room : (s.counts.size + 1) * width < UInt64.size)
    (validNext : ∀ r, link s.next leaf.toNat = some r → r < s.counts.size) :
    ∃ right fwd bwd, splitLinksRun s key leaf = some (right, fwd, bwd) ∧
      right.toNat = s.counts.size ∧
      ∀ r, link fwd r =
          (if r = leaf.toNat then some right.toNat else if r = right.toNat then link s.next leaf.toNat else link s.next r) ∧
        link bwd r =
          (if r = right.toNat then some leaf.toNat else if link s.next leaf.toNat = some r then some right.toNat else link s.prev r) := by
  have fits : s.counts.size < none_id.toNat := by
    unfold width BTreeArenaWords.keysPerRow UInt64.size at room
    change s.counts.size < 18446744073709551615
    omega
  obtain ⟨right, number, present, alloc⟩ :=
    BTreeAllocation.allocate_leaf_frame s.keys s.ids s.counts s.next s.prev key fits
  have oldLeaf : leaf ≠ none_id := by intro eq; rw [eq] at inside; omega
  let old := «at» (s.next.push none_id) leaf none_id
  have read : decodeWord old = link s.next leaf.toNat :=
    (read_raw_link (s.next.push none_id) leaf).trans (pushed_link s.next leaf.toNat)
  let edit := link_leaf_after (s.next.push none_id) (s.prev.push none_id) leaf right old
  refine ⟨right, edit.2.1, edit.2.2, ?_, number, ?_⟩
  · unfold splitLinksRun
    change «allocate_leaf$fuel» (m := Option) (width+2) s.keys s.ids s.counts s.next s.prev key =
      some (right, s.keys ++ Array.replicate width key, s.ids ++ Array.replicate width none_id,
        s.counts.push 0, s.next.push none_id, s.prev.push none_id) at alloc
    rw [alloc]; rfl
  · exact linked s.next s.prev leaf right old (shape.next.trans shape.prev.symm)
      (shape.next ▸ inside) (number.trans shape.next.symm) present oldLeaf read
      (fun r h => shape.next ▸ validNext r h)

private theorem chain_successor {next : Nat → Option Nat} {xs : List Nat} {i j : Nat}
    (path : BTreePropagation.chain next xs) (live : i ∈ xs) (step : next i = some j) : j ∈ xs := by
  induction xs with
  | nil => contradiction
  | cons x rest ih =>
    cases List.mem_cons.mp live with
    | inl first =>
      subst i; rw [path.1] at step
      cases rest <;> simp_all
    | inr tail => exact List.mem_cons_of_mem _ (ih path.2 tail)

-- Derive the next-pointer allocation premise from the cursor chain for the
-- very leaf selected by the public descent, including an empty last leaf.
theorem selected_split_links {cmp : K → K → Ordering} (laws : BTreeDescent.Laws cmp)
    (s : Heap K V) (key : K) (shape : Padded s) (tree : BTreeArenaReach.Tree) (kids : BTreeArenaReach.Arena)
    (seps : Nat → List K) (internalRows : Nat) (room : (s.counts.size + 1) * width < UInt64.size) :
    let before := state s (some tree) kids seps internalRows
    let leaf := BTreeArenaContract.pickedLeaf cmp before tree key
    BTreeArenaContract.WellFormed cmp before → ∃ right fwd bwd,
      splitLinksRun s key leaf.toUInt64 = some (right, fwd, bwd) ∧ right.toNat = s.counts.size ∧
      ∀ r, link fwd r =
          (if r = leaf then some right.toNat else if r = right.toNat then link s.next leaf else link s.next r) ∧
        link bwd r =
          (if r = right.toNat then some leaf else if link s.next leaf = some r then some right.toNat else link s.prev r) := by
  intro before leaf was
  have ready : BTreeArenaContract.AllocatedRoot cmp before.data kids seps before.height tree
      before.leafLimit internalRows := was
  have contains : leaf ∈ BTreeArenaReach.leaves tree :=
    (BTreeArenaContract.unsplit_layout laws ready.valid.physical.1 ready.valid.layout leaf
      (key, before.data.vals.size) 0 rfl).1
  have bound (i : Nat) (mem : i ∈ BTreeArenaReach.leaves tree) : i < s.counts.size := by
    apply ready.allocation.leaf
    obtain ⟨address, live, same⟩ := List.mem_filterMap.mp mem
    cases address with
    | branch => contradiction
    | leaf => exact (Option.some.inj same) ▸ live
  have small := bound leaf contains
  have word : leaf.toUInt64.toNat = leaf := Nat.mod_eq_of_lt (by
    unfold width BTreeArenaWords.keysPerRow UInt64.size at room; omega)
  have validNext (r : Nat) (h : link s.next leaf = some r) : r < s.counts.size :=
    bound r (chain_successor (next := link s.next) ready.valid.physical.2.reachableLeaves.forward contains h)
  simpa only [word] using split_links_public s key shape leaf.toUInt64 (by rwa [word]) room
    (fun r h => validNext r (by simpa only [word] using h))

end Vesper.BTreePublicHeap
namespace Vesper.BTreeParentHeap

private abbrev keyWidth := BTreeArenaWords.keysPerRow
private abbrev childWidth := BTreeArenaWords.childrenPerRow
structure Heap (K : Type) where
  keys : Array K
  kids : Array UInt64
  counts : Array UInt64
  root : UInt64
  height : UInt64

structure Padded (s : Heap K) : Prop where
  keys : s.keys.size = s.counts.size * keyWidth
  kids : s.kids.size = s.counts.size * childWidth
  bounded : ∀ node : Nat, (s.counts[node]?.getD (0 : UInt64)).toNat ≤ keyWidth

def cells (a : Array A) (base count : Nat) :=
  (List.range count).map fun i => a[base+i]?

def row (s : Heap K) (node : Nat) : Option (List (Option K) × List (Option UInt64)) := do
  let n ← s.counts[node]?
  return (cells s.keys (node*keyWidth) n.toNat, cells s.kids (node*childWidth) (n.toNat+1))

private def raised (s : Heap K) (sep : K) (child : UInt64) : Heap K where
  keys := (s.keys ++ Array.replicate keyWidth sep).setIfInBounds s.keys.size sep
  kids := ((s.kids ++ Array.replicate childWidth none_id).setIfInBounds s.kids.size s.root).setIfInBounds (s.kids.size+1) child
  counts := (s.counts.push 0).setIfInBounds s.counts.size 1
  root := s.counts.size.toUInt64
  height := s.height + 1

noncomputable def rootRun (fuel : Nat) (s : Heap K) (sep : K) (child : UInt64) : Option (Heap K) := do
  let (_, keys, kids, counts, root, height) ← «root_branch$fuel» (m := Option) fuel s.keys s.kids s.counts
    s.root s.height sep child
  return ⟨keys, kids, counts, root, height⟩

private theorem root_steps (fuel : Nat) (s : Heap K) (sep : K) (child fresh : UInt64)
    (allocated : «allocate_internal$fuel» (m := Option) fuel s.keys s.kids s.counts sep =
      some (fresh, s.keys ++ Array.replicate keyWidth sep, s.kids ++ Array.replicate childWidth none_id,
        s.counts.push 0))
    (id : fresh.toNat = s.counts.size) (word : fresh = s.counts.size.toUInt64)
    (keyBase : (fresh*16).toNat = s.keys.size) (base : (fresh*17).toNat = s.kids.size)
    (second : (fresh*17+1).toNat = s.kids.size+1) :
    rootRun (fuel+1) s sep child = some (raised s sep child) := by
  unfold rootRun
  rw [«root_branch$fuel», allocated]
  simp only [bind, Option.bind, pure, keyBase, base, second, id]
  simp only [word, raised]

private theorem root_writes (s : Heap K) (sep : K) (child : UInt64) (well : Padded s)
    (room : (s.counts.size+1)*childWidth < UInt64.size) :
    rootRun (childWidth+3) s sep child = some (raised s sep child) := by
  have fits : s.counts.size < none_id.toNat := by
    unfold childWidth BTreeArenaWords.childrenPerRow BTreeArenaWords.keysPerRow UInt64.size at room
    change s.counts.size < 18446744073709551615; omega
  obtain ⟨fresh, id, _, alloc⟩ := BTreeAllocation.allocate_internal_frame s.keys s.kids s.counts sep fits
  have word : fresh = s.counts.size.toUInt64 := UInt64.toNat_inj.mp (by rw [id]; exact
    (Nat.mod_eq_of_lt (Nat.lt_trans fits none_id.toNat_lt_size)).symm)
  have offset (i : UInt64) (w : Nat) (mem : w ∈ [keyWidth, childWidth])
      (bi : i.toNat < w) := BTreeArenaWords.fresh_internal s.counts.size room w mem i bi
  have first := offset 0 keyWidth (by simp) (by decide)
  have left := offset 0 childWidth (by simp) (by decide)
  have right := offset 1 childWidth (by simp) (by decide)
  refine root_steps (childWidth+2) s sep child fresh alloc id word ?_ ?_ ?_
  · simp only [← word, UInt64.add_zero, UInt64.toNat_zero, Nat.add_zero, ← well.keys] at first
    exact first
  · simp only [← word, UInt64.add_zero, UInt64.toNat_zero, Nat.add_zero, ← well.kids] at left
    exact left
  · simp only [← word, UInt64.toNat_one, ← well.kids] at right
    exact right

private theorem root_padded (s : Heap K) (sep : K) (child : UInt64) (well : Padded s) :
    Padded (raised s sep child) := by
  constructor
  · simp [raised, well.keys, Nat.add_mul]
  · simp [raised, well.kids, Nat.add_mul]
  · intro r
    by_cases fresh : r = s.counts.size
    · subst r; simp [raised, keyWidth, BTreeArenaWords.keysPerRow]
    · simpa [raised, Array.getElem?_setIfInBounds_ne (Ne.symm fresh), Array.getElem?_push, fresh]
        using well.bounded r

private theorem root_rows (s : Heap K) (sep : K) (child : UInt64) (well : Padded s) (r : Nat) :
    row (raised s sep child) r = if r = s.counts.size then some ([some sep], [some s.root, some child])
      else row s r := by
  by_cases fresh : r = s.counts.size
  · subst r
    have valid : s.counts.size < (s.counts.push 0).size := by simp
    have key : s.keys.size < (s.keys ++ Array.replicate keyWidth sep).size := by
      simp [keyWidth, BTreeArenaWords.keysPerRow]
    have kid : s.kids.size < (s.kids ++ Array.replicate childWidth none_id).size := by
      simp [childWidth, BTreeArenaWords.childrenPerRow, BTreeArenaWords.keysPerRow]
    have second : s.kids.size+1 < ((s.kids ++ Array.replicate childWidth none_id).setIfInBounds s.kids.size s.root).size := by
      simp [childWidth, BTreeArenaWords.childrenPerRow, BTreeArenaWords.keysPerRow]
    simp only [↓reduceIte, row, raised, Array.getElem?_setIfInBounds_self_of_lt valid, ← well.keys, ← well.kids]
    change some (cells _ s.keys.size 1, cells _ s.kids.size 2) = _
    simp only [cells, show List.range 1 = [0] from rfl, show List.range 2 = [0,1] from rfl,
      List.map_cons, List.map_nil, Nat.add_zero, Array.getElem?_setIfInBounds_self_of_lt key,
      Array.getElem?_setIfInBounds_self_of_lt second, Array.getElem?_setIfInBounds_ne (Nat.add_one_ne_self s.kids.size),
      Array.getElem?_setIfInBounds_self_of_lt kid]
  · simp only [row, raised, fresh, ↓reduceIte, Array.getElem?_setIfInBounds_ne (Ne.symm fresh),
      Array.getElem?_push]
    simp only [bind, Option.bind, pure]
    cases occ : s.counts[r]? with
    | none => rfl
    | some n =>
      obtain ⟨live, _⟩ := Array.getElem?_eq_some_iff.mp occ
      have cap : n.toNat ≤ keyWidth := by simpa [occ] using well.bounded r
      simp only [Option.some.injEq, Prod.mk.injEq, cells]
      constructor <;> apply List.map_congr_left <;> intro i hi
      · have bound := List.mem_range.mp hi
        have ki : r * keyWidth + i < s.keys.size := by
          rw [well.keys]; unfold keyWidth BTreeArenaWords.keysPerRow at *; omega
        simp [Array.getElem?_append, ki]
      · have bound := List.mem_range.mp hi
        have ci : r * childWidth + i < s.kids.size := by
          rw [well.kids]; unfold keyWidth childWidth BTreeArenaWords.childrenPerRow BTreeArenaWords.keysPerRow at *; omega
        simp [Array.getElem?_append, ci]

theorem root_public_contract (s : Heap K) (sep : K) (child : UInt64) (well : Padded s)
    (room : (s.counts.size+1)*childWidth < UInt64.size) (heightFits : s.height.toNat+1 < UInt64.size) :
    ∃ out, rootRun (childWidth+3) s sep child = some out ∧ Padded out ∧ out.root.toNat = s.counts.size ∧
      out.height.toNat = s.height.toNat+1 ∧ out.counts.size = s.counts.size+1 ∧
      ∀ r, row out r = if r = out.root.toNat then some ([some sep], [some s.root, some child])
        else row s r := by
  have id : (raised s sep child).root.toNat = s.counts.size := Nat.mod_eq_of_lt (by
    unfold childWidth BTreeArenaWords.childrenPerRow BTreeArenaWords.keysPerRow UInt64.size at room; omega)
  refine ⟨_, root_writes s sep child well room, root_padded s sep child well, id, ?_, by simp [raised], ?_⟩
  · simp [raised, UInt64.toNat_add, Nat.mod_eq_of_lt heightFits]
  · rw [id]; exact root_rows s sep child well

end Vesper.BTreeParentHeap
