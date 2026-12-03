import BTreeComposition

namespace Vesper.BTreeArenaBindings

open BTreeDescent BTreeComposition

variable {K V : Type} (cmp : K → K → Ordering)

-- A row is one allocated key/ID pair visited by the leaf cursor. Values
-- themselves are kept solely in the dense arena, including affine values.
structure DenseValid (rows : List (K × Nat)) (vals : Array V) (vkeys : Array K) : Prop where
  size : vkeys.size = vals.size
  ids : (rows.map Prod.snd).Perm (List.range vals.size)
  keyAt : ∀ k i, (k, i) ∈ rows → ∃ stored, vkeys[i]? = some stored ∧ cmp stored k = .eq

noncomputable def idAt (rows : List (K × Nat)) (q : K) : Option Nat :=
  (rows.find? fun row => cmp row.1 q == .eq).map Prod.snd

noncomputable def binding (rows : List (K × Nat)) (vals : Array V) (q : K) : Option V :=
  (idAt cmp rows q).bind fun i => vals[i]?

private theorem equiv (laws : Laws cmp) (a b : K) :
    cmp a b = .eq ↔ cmp a b ≠ .gt ∧ cmp b a ≠ .gt := by
  have rev := laws.reverse a b
  cases ab : cmp a b <;> cases ba : cmp b a <;> simp_all

private theorem eq_symm (laws : Laws cmp) {a b : K} (same : cmp a b = .eq) : cmp b a = .eq :=
  (equiv cmp laws b a).mpr (And.symm ((equiv cmp laws a b).mp same))

private theorem eq_trans (laws : Laws cmp) {a b c : K}
    (ab : cmp a b = .eq) (bc : cmp b c = .eq) : cmp a c = .eq := by
  obtain ⟨ab, ba⟩ := (equiv cmp laws a b).mp ab
  obtain ⟨bc, cb⟩ := (equiv cmp laws b c).mp bc
  exact (equiv cmp laws a c).mpr ⟨laws.trans a b c ab bc, laws.trans c b a cb ba⟩

private theorem bound {rows : List (K × Nat)} {vals : Array V} {vkeys : Array K}
    (valid : DenseValid cmp rows vals vkeys) {k : K} {i : Nat} (mem : (k,i) ∈ rows) : i < vals.size :=
  List.mem_range.mp (valid.ids.mem_iff.mp (List.mem_map.mpr ⟨(k,i), mem, rfl⟩))

private theorem hit_origin {rows : List (K × Nat)} {q : K} {i : Nat} (hit : idAt cmp rows q = some i) :
    ∃ k, (k, i) ∈ rows ∧ cmp k q = .eq := by
  unfold idAt at hit
  cases found : rows.find? (fun row => cmp row.1 q == .eq) with
  | none => simp [found] at hit
  | some row =>
    obtain ⟨k, j⟩ := row
    simp [found] at hit
    subst j
    exact ⟨k, List.mem_of_find?_eq_some found, by simpa using List.find?_some found⟩

private theorem id_of_member (laws : Laws cmp) (rows : List (K × Nat)) {k q : K} {i : Nat}
    (ordered : Ordered cmp rows) (mem : (k,i) ∈ rows) (same : cmp k q = .eq) :
    idAt cmp rows q = some i := by
  induction rows with
  | nil => simp at mem
  | cons row rest ih =>
    obtain ⟨x, j⟩ := row
    rcases List.mem_cons.mp mem with eq | tail
    · cases eq
      simp [idAt, same]
    · have less := (List.pairwise_cons.mp ordered).1 (k,i) tail
      have diff : cmp x q ≠ .eq := by
        intro xq
        have h := eq_trans cmp laws xq (eq_symm cmp laws same)
        change cmp x k = .lt at less
        simp_all
      simpa [idAt, List.find?_cons, diff] using ih (List.pairwise_cons.mp ordered).2 tail

private theorem same_id {rows : List (K × Nat)} {vals : Array V} {vkeys : Array K}
    (laws : Laws cmp) (valid : DenseValid cmp rows vals vkeys) {a b : K} {i : Nat}
    (ha : idAt cmp rows a = some i) (hb : idAt cmp rows b = some i) : cmp a b = .eq := by
  obtain ⟨x, hx, xa⟩ := hit_origin cmp ha
  obtain ⟨y, hy, yb⟩ := hit_origin cmp hb
  obtain ⟨u, hu, ux⟩ := valid.keyAt x i hx
  obtain ⟨v, hv, vy⟩ := valid.keyAt y i hy
  have equal : u = v := Option.some.inj (hu.symm.trans hv)
  subst v
  exact eq_trans cmp laws (eq_symm cmp laws (eq_trans cmp laws ux xa)) (eq_trans cmp laws vy yb)

-- Every arena slot occurs exactly once. Reading that row by any equivalent
-- key recovers its ID, and equal IDs imply comparator-equivalent queries.
theorem dense_bijection (laws : Laws cmp) (rows : List (K × Nat)) (vals : Array V) (vkeys : Array K)
    (valid : DenseValid cmp rows vals vkeys) (ordered : Ordered cmp rows) :
    rows.length = vals.size ∧ (rows.map Prod.snd).Nodup ∧
      (∀ i < vals.size, ∃ k, (k,i) ∈ rows ∧ idAt cmp rows k = some i) ∧
      (∀ k q i, (k,i) ∈ rows → cmp k q = .eq → idAt cmp rows q = some i) ∧
      ∀ a b i, idAt cmp rows a = some i → idAt cmp rows b = some i → cmp a b = .eq := by
  refine ⟨by simpa using valid.ids.length_eq, valid.ids.nodup_iff.mpr List.nodup_range, ?_,
    fun _ _ _ mem same => id_of_member cmp laws rows ordered mem same,
    fun _ _ _ ha hb => same_id cmp laws valid ha hb⟩
  intro i hi
  obtain ⟨⟨k, j⟩, mem, rfl⟩ := List.mem_map.mp (valid.ids.mem_iff.mpr (List.mem_range.mpr hi))
  exact ⟨k, mem, id_of_member cmp laws rows ordered mem (laws.refl _)⟩

theorem replace_binding (laws : Laws cmp) (rows : List (K × Nat)) (vals : Array V) (vkeys : Array K)
    (valid : DenseValid cmp rows vals vkeys) (ordered : Ordered cmp rows)
    (stored k : K) (i : Nat) (v : V) (member : (stored,i) ∈ rows) (same : cmp stored k = .eq) :
    let updated := vals.setIfInBounds i v
    DenseValid cmp rows updated vkeys ∧ vals[i]? = binding cmp rows vals k ∧
    ∀ q, binding cmp rows updated q = if cmp k q = .eq then some v else binding cmp rows vals q := by
  have hi := bound cmp valid member
  have old := id_of_member cmp laws rows ordered member same
  refine ⟨⟨by simp [valid.size], by simpa using valid.ids, valid.keyAt⟩, by simp [binding, old], ?_⟩
  intro q
  by_cases hit : cmp k q = .eq
  · have loc := id_of_member cmp laws rows ordered member (eq_trans cmp laws same hit)
    simp [binding, loc, hit, Array.getElem?_setIfInBounds_self_of_lt hi]
  · cases loc : idAt cmp rows q with
    | none => simp [binding, hit, loc]
    | some j =>
      have diff : i ≠ j := by rintro rfl; exact hit (same_id cmp laws valid old loc)
      simp [binding, hit, loc, Array.getElem?_setIfInBounds_ne diff]

theorem fresh_binding (laws : Laws cmp) (pre post : List (K × Nat)) (vals : Array V) (vkeys : Array K)
    (k : K) (v : V) (valid : DenseValid cmp (pre ++ post) vals vkeys)
    (fresh : ∀ row ∈ pre ++ post, cmp row.1 k ≠ .eq) :
    let rows := pre ++ (k, vals.size) :: post
    DenseValid cmp rows (vals.push v) (vkeys.push k) ∧
    none = binding cmp (pre ++ post) vals k ∧
    ∀ q, binding cmp rows (vals.push v) q =
      if cmp k q = .eq then some v else binding cmp (pre ++ post) vals q := by
  have absent (q : K) (same : cmp k q = .eq) (row : K × Nat) (mem : row ∈ pre ++ post) :
      cmp row.1 q ≠ .eq := fun eq => fresh row mem (eq_trans cmp laws eq (eq_symm cmp laws same))
  have oldNone : idAt cmp (pre ++ post) k = none := by
    have miss : (pre ++ post).find? (fun row => cmp row.1 k == .eq) = none :=
      List.find?_eq_none.mpr (fun row h => by simpa using fresh row h)
    simp only [idAt, miss, Option.map_none]
  have lookup (q : K) : idAt cmp (pre ++ (k, vals.size) :: post) q =
      if cmp k q = .eq then some vals.size else idAt cmp (pre ++ post) q := by
    by_cases same : cmp k q = .eq
    · have miss : pre.find? (fun row => cmp row.1 q == .eq) = none :=
        List.find?_eq_none.mpr (fun row h => by simpa using absent q same row (List.mem_append_left _ h))
      simp [idAt, same, miss]
    · simp [idAt, same]
  have keepKey (x : K) (i : Nat) (mem : (x,i) ∈ pre ++ post) :
      ∃ stored, (vkeys.push k)[i]? = some stored ∧ cmp stored x = .eq := by
    obtain ⟨stored, old, same⟩ := valid.keyAt x i mem
    have lt : i < vkeys.size := by rw [valid.size]; exact bound cmp valid mem
    exact ⟨stored, by simpa [Array.getElem?_push, Nat.ne_of_lt lt] using old, same⟩
  refine ⟨⟨by simp [valid.size], ?_, ?_⟩, by simp [binding, oldNone], ?_⟩
  · rw [List.map_append, List.map_cons, Array.size_push, List.range_succ]
    apply List.perm_middle.trans
    have p := valid.ids.cons vals.size
    rw [List.map_append] at p
    exact p.trans (List.perm_append_comm (l₁ := [vals.size]) (l₂ := List.range vals.size))
  · intro x i mem
    rcases List.mem_append.mp mem with before | incl
    · exact keepKey x i (List.mem_append_left _ before)
    · rcases List.mem_cons.mp incl with e | after
      · cases e
        exact ⟨k, by simp [← valid.size], laws.refl _⟩
      · exact keepKey x i (List.mem_append_right _ after)
  · intro q
    by_cases same : cmp k q = .eq
    · simp [binding, lookup, same]
    · cases hit : idAt cmp (pre ++ post) q with
      | none => simp [binding, lookup, same, hit]
      | some i =>
        obtain ⟨x, member, _⟩ := hit_origin cmp hit
        simp [binding, lookup, same, hit, Array.getElem?_push_lt (bound cmp valid member)]

theorem empty_binding (laws : Laws cmp) (k : K) (v : V) :
    DenseValid cmp [(k, 0)] #[v] #[k] ∧
    none = binding cmp [] (#[] : Array V) k ∧
    ∀ q, binding cmp [(k,0)] #[v] q = if cmp k q = .eq then some v else none := by
  have empty : DenseValid cmp [] (#[] : Array V) (#[] : Array K) :=
    ⟨rfl, by simp, by simp⟩
  simpa [binding, idAt] using fresh_binding cmp laws [] [] #[] #[] k v empty (by simp)

-- The shifts and split propagation in BTreeComposition return this same
-- indexed splice, surrounded by the rows of the untouched subtrees.
theorem indexed_leaf_binding (laws : Laws cmp) (above row below : List (K × Nat))
    (pos : Nat) (vals : Array V) (vkeys : Array K) (k : K) (v : V)
    (valid : DenseValid cmp (above ++ row ++ below) vals vkeys)
    (fresh : ∀ e ∈ above ++ row ++ below, cmp e.1 k ≠ .eq) :
    let next := above ++ BTreeInsertion.splice row pos (k, vals.size) ++ below
    DenseValid cmp next (vals.push v) (vkeys.push k) ∧
    none = binding cmp (above ++ row ++ below) vals k ∧
    ∀ q, binding cmp next (vals.push v) q =
      if cmp k q = .eq then some v else binding cmp (above ++ row ++ below) vals q := by
  let pre := above ++ row.take pos
  let post := row.drop pos ++ below
  have oldRows : pre ++ post = above ++ row ++ below := by
    simp only [pre, post, List.append_assoc]
    rw [← List.append_assoc (row.take pos), List.take_append_drop]
  have newRows : pre ++ (k, vals.size) :: post =
      above ++ BTreeInsertion.splice row pos (k, vals.size) ++ below := by
    simp [pre, post, BTreeInsertion.splice, List.append_assoc]
  have edit := fresh_binding cmp laws pre post vals vkeys k v (oldRows ▸ valid)
    (by simpa only [oldRows] using fresh)
  simpa only [oldRows, newRows] using edit

end Vesper.BTreeArenaBindings
