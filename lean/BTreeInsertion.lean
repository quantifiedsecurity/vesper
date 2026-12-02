/- Sequence obligations of CacheBTree.insert and insert_parent in btree_edit.ves.
   Entries may include both keys and value-slot identifiers. This model starts
   from the contents of the occupied rows. Showing that the flat arena reads
   and writes implement these list operations is a separate obligation. -/
import Std

namespace Vesper.BTreeInsertion

def splice (xs : List α) (pos : Nat) (entry : α) : List α :=
  xs.take pos ++ entry :: xs.drop pos

-- A full leaf is split into two rows before insertion. The boundary itself
-- belongs to the left branch, exactly as in the pos <= 8 case of insert.
def insertSplit (left right : List α) (pos : Nat) (entry : α) : List α :=
  if pos ≤ left.length then splice left pos entry ++ right
  else left ++ splice right (pos - left.length) entry

theorem leaf_split_preserves_bindings (left right : List α) (pos : Nat) (entry : α) :
    insertSplit left right pos entry = splice (left ++ right) pos entry := by
  by_cases h : pos ≤ left.length
  · simp [insertSplit, h, splice, List.take_append_of_le_length h,
      List.drop_append_of_le_length h, List.append_assoc]
  · have g : left.length ≤ pos := by omega
    simp [insertSplit, h, splice, List.take_append, List.drop_append,
      List.take_of_length_le g, List.drop_of_length_le g, List.append_assoc]

-- At the first non-less position, a new key goes strictly between the prefix
-- and the suffix. The value slot travels with its key in the entry type.
theorem ordered_insert {lt : α → α → Prop} (pre post : List α) (entry : α)
    (ordered : (pre ++ post).Pairwise lt)
    (before : ∀ x ∈ pre, lt x entry) (after : ∀ x ∈ post, lt entry x) :
    (pre ++ entry :: post).Pairwise lt := by
  obtain ⟨p, q, cross⟩ := List.pairwise_append.mp ordered
  refine List.pairwise_append.mpr ⟨p, List.pairwise_cons.mpr ⟨after, q⟩, ?_⟩
  intro a ha b hb
  rcases List.mem_cons.mp hb with rfl | hb
  · exact before a ha
  · exact cross a ha b hb

-- leaf_pos scans while the candidate compares Less. In the fresh-binding
-- branch every existing key compares strictly on one side of the new key.
def leafPos (lt : α → α → Prop) [DecidableRel lt] (key : α) : List α → Nat
  | [] => 0
  | a :: rest => if lt a key then leafPos lt key rest + 1 else 0

theorem leaf_pos_partitions (lt : α → α → Prop) [DecidableRel lt]
    (trans : ∀ a b c, lt a b → lt b c → lt a c) (key : α) (xs : List α)
    (ordered : xs.Pairwise lt) (fresh : ∀ x ∈ xs, lt x key ∨ lt key x) :
    (∀ x ∈ xs.take (leafPos lt key xs), lt x key) ∧
    (∀ x ∈ xs.drop (leafPos lt key xs), lt key x) := by
  induction xs with
  | nil => simp
  | cons a rest ih =>
    obtain ⟨first, tail⟩ := List.pairwise_cons.mp ordered
    by_cases h : lt a key
    · obtain ⟨before, after⟩ := ih tail (fun x hx => fresh x (List.mem_cons_of_mem _ hx))
      simpa [leafPos, h] using And.intro (And.intro h before) after
    · have ka : lt key a := (fresh a (by simp)).resolve_left h
      simpa [leafPos, h] using
        And.intro ka (fun x hx => trans key a x ka (first x hx))

theorem split_at_leaf_pos_stays_ordered (lt : α → α → Prop) [DecidableRel lt]
    (trans : ∀ a b c, lt a b → lt b c → lt a c) (left right : List α) (key : α)
    (ordered : (left ++ right).Pairwise lt)
    (fresh : ∀ x ∈ left ++ right, lt x key ∨ lt key x) :
    (insertSplit left right (leafPos lt key (left ++ right)) key).Pairwise lt := by
  obtain ⟨before, after⟩ := leaf_pos_partitions lt trans key _ ordered fresh
  rw [leaf_split_preserves_bindings, splice]
  exact ordered_insert _ _ _ (by simpa using ordered) before after

-- These hypotheses are the three quantified K laws on CacheBTree.insert.
-- Strict comparison is transitive even when different representatives compare
-- Equal. Only the fresh-binding branch needs to exclude those representatives.
structure OrderLaws (cmp : K → K → Ordering) : Prop where
  refl : ∀ a, cmp a a = .eq
  reverse : ∀ a b, cmp a b = .lt ↔ cmp b a = .gt
  trans : ∀ a b c, cmp a b ≠ .gt → cmp b c ≠ .gt → cmp a c ≠ .gt

theorem fresh_binding_stays_ordered (cmp : K → K → Ordering) (laws : OrderLaws cmp)
    (left right : List K) (key : K)
    (ordered : (left ++ right).Pairwise (fun a b => cmp a b = .lt))
    (fresh : ∀ x ∈ left ++ right, cmp x key ≠ .eq) :
    (insertSplit left right (leafPos (fun a b => cmp a b = .lt) key (left ++ right))
      key).Pairwise (fun a b => cmp a b = .lt) := by
  apply split_at_leaf_pos_stays_ordered _ _ _ _ _ ordered
  · intro x hx
    cases h : cmp x key with
    | lt => exact Or.inl rfl
    | eq => exact False.elim (fresh x hx h)
    | gt => exact Or.inr ((laws.reverse key x).mpr h)
  · intro a b c ab bc
    have cb := (laws.reverse b c).mp bc
    apply Classical.byContradiction
    intro n
    have ca : cmp c a ≠ .gt := fun ca => n ((laws.reverse a c).mpr ca)
    exact laws.trans c a b ca (by simp [ab]) cb

-- Splitting an internal row with a promoted separator leaves every separator
-- and every child exactly once and in its original order. The left row has
-- one more child than keys and the promoted separator has no owned child.
theorem internal_split_preserves_rows (keys : List K) (children : List C)
    (pivot : Nat) (inside : pivot < keys.length) :
    keys.take pivot ++ keys[pivot] :: keys.drop (pivot + 1) = keys ∧
    children.take (pivot + 1) ++ children.drop (pivot + 1) = children := by
  constructor
  · rw [List.getElem_cons_drop inside, List.take_append_drop]
  · exact List.take_append_drop _ _

end Vesper.BTreeInsertion
