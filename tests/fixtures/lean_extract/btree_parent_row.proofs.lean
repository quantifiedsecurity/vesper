namespace BTreeParentRow
open Vesper

-- Express a physical row as the key and child at each source address. Reading
-- with the same fallback also specifies the helper on a short source arena.
private def rowKeys (keys : Array K) (base : UInt64) (sep : K) (i : Nat) :=
  Vesper.«at» keys (base + i.toUInt64) sep
private def rowKids (kids : Array UInt64) (base child : UInt64) (i : Nat) :=
  Vesper.«at» kids (base + i.toUInt64) child

-- Fold the actual extracted worker over the columns visited by insert_parent.
def fill (ks : Array K) (cs : Array UInt64) (kb cb count slot : UInt64) (sep : K)
    (child : UInt64) (columns : List Nat) (out : Array K × Array UInt64) :=
  columns.foldl (fun acc i => (append_parent_entries acc.1 acc.2 ks cs kb cb
    i.toUInt64 count slot sep child).2) out

private theorem fill_columns (ks : Array K) (cs : Array UInt64) (kb cb count slot : UInt64)
    (sep : K) (child : UInt64) (columns : List Nat) (out : Array K × Array UInt64)
    (fits : ∀ i ∈ columns, i < UInt64.size) :
    let next := fill ks cs kb cb count slot sep child columns out
    next.1.toList = out.1.toList ++ columns.flatMap (fun i =>
      (if i = slot.toNat then [sep] else []) ++
      (if i < count.toNat then [rowKeys ks kb sep i] else [])) ∧
    next.2.toList = out.2.toList ++ columns.flatMap (fun i =>
      rowKids cs cb child i :: (if i = slot.toNat then [child] else [])) := by
  induction columns generalizing out with
  | nil => simp [fill]
  | cons i rest ih =>
    have index : i.toUInt64.toNat = i := Nat.mod_eq_of_lt
      (by simpa [UInt64.size] using fits i (List.mem_cons_self ..))
    have equal : i.toUInt64 = slot ↔ i = slot.toNat := by rw [← UInt64.toNat_inj, index]
    have less : i.toUInt64 < count ↔ i < count.toNat := by rw [UInt64.lt_iff_toNat_lt, index]
    let acc := (append_parent_entries out.1 out.2 ks cs kb cb i.toUInt64 count slot sep child).2
    obtain ⟨kstep, cstep⟩ := ih acc (fun j mem => fits j (List.mem_cons_of_mem _ mem))
    change (fill ks cs kb cb count slot sep child rest acc).1.toList = _ ∧
        (fill ks cs kb cb count slot sep child rest acc).2.toList = _
    rw [kstep, cstep]
    by_cases same : i.toUInt64 = slot <;> by_cases inside : i.toUInt64 < count <;>
      simp [acc, append_parent_entries, Id.run, pure, rowKeys, rowKids, same, inside,
        ← equal, ← less, List.append_assoc] <;>
        rw [← same] <;> simp [inside, List.append_assoc]

private theorem flatMap_on (xs : List α) (f g : α → List β)
    (agree : ∀ x ∈ xs, f x = g x) : xs.flatMap f = xs.flatMap g :=
  congrArg List.flatten (List.map_congr_left agree)

private theorem column_splice (n s : Nat) (bound : s ≤ n) (key : Nat → K) (kid : Nat → C)
    (sep : K) (child : C) :
    (List.range (n + 1)).flatMap (fun i => (if i = s then [sep] else []) ++
        (if i < n then [key i] else [])) =
      (List.range s).map key ++ sep :: (List.range' s (n-s)).map key ∧
    (List.range (n + 1)).flatMap (fun i => kid i :: (if i = s then [child] else [])) =
      (List.range (s + 1)).map kid ++ child :: (List.range' (s+1) (n-s)).map kid := by
  let before := List.range s
  let after := List.range' (s+1) (n-s)
  let old (i : Nat) : List K := if i < n then [key i] else []
  let kcol (i : Nat) := (if i = s then [sep] else []) ++ old i
  let ccol (i : Nat) := kid i :: (if i = s then [child] else [])
  have split : List.range (n+1) = before ++ s :: after := by
    have add := List.range'_append_1 (s := 0) (m := s) (n := n-s+1)
    simpa [before, after, List.range_eq_range', List.range'_succ, show s + (n-s+1) = n+1 by omega] using add.symm
  have preK : before.flatMap kcol = before.map key := by
    rw [List.map_eq_flatMap]; apply flatMap_on; intro i mem
    have lt := List.mem_range.mp mem
    simp [kcol, old, Nat.ne_of_lt lt, Nat.lt_of_lt_of_le lt bound]
  have postK : after.flatMap kcol = after.flatMap old := by
    apply flatMap_on; intro i mem
    have lt := (List.mem_range'_1.mp mem).1
    simp [kcol, show i ≠ s by omega]
  have tail : old s ++ after.flatMap old = (List.range' s (n-s)).map key := by
    change (s :: after).flatMap old = _
    rw [show s :: after = List.range' s (n-s+1) by simp [List.range'_succ, after],
      List.range'_1_concat, List.flatMap_append]
    have same : (List.range' s (n-s)).flatMap old = (List.range' s (n-s)).map key := by
      rw [List.map_eq_flatMap]; apply flatMap_on; intro i mem
      have lt := (List.mem_range'_1.mp mem).2
      simp [old, show i < n by omega]
    simp [same, old, show s + (n-s) = n by omega]
  have kids (xs : List Nat) (abs : s ∉ xs) : xs.flatMap ccol = xs.map kid := by
    rw [List.map_eq_flatMap]; apply flatMap_on; intro i mem
    simp [ccol, show i ≠ s from fun eq => abs (eq ▸ mem)]
  have preC := kids before (by simp [before])
  have postC := kids after (by intro h; have lo := (List.mem_range'_1.mp h).1; omega)
  change (List.range (n+1)).flatMap kcol = _ ∧ (List.range (n+1)).flatMap ccol = _
  rw [split, List.flatMap_append, List.flatMap_cons, preK, postK,
      List.flatMap_append, List.flatMap_cons, preC, postC]
  simp [kcol, ccol, before, List.range_succ, List.append_assoc, tail, after]

-- Every parent of count separators gets exactly one new separator before
-- the old key at slot and one child after its old child at that slot.
theorem splice_row (ks : Array K) (cs : Array UInt64) (kb cb count slot : UInt64)
    (sep : K) (child : UInt64) (within : slot ≤ count) :
    let indices := List.range (count.toNat + 1)
    let next := fill ks cs kb cb count slot sep child indices (#[], #[])
    let key := rowKeys ks kb sep
    let kid := rowKids cs cb child
    next.1.toList = ((List.range slot.toNat).map key) ++ sep ::
      ((List.range' slot.toNat (count.toNat - slot.toNat)).map key) ∧
    next.2.toList = ((List.range (slot.toNat + 1)).map kid) ++ child ::
      ((List.range' (slot.toNat + 1) (count.toNat - slot.toNat)).map kid) := by
  have bound := UInt64.le_iff_toNat_le.mp within
  have valid (i : Nat) (h : i ∈ List.range (count.toNat + 1)) : i < UInt64.size :=
    Nat.lt_of_le_of_lt (Nat.le_of_lt_succ (List.mem_range.mp h)) count.toNat_lt
  obtain ⟨keys, kids⟩ := fill_columns ks cs kb cb count slot sep child _ (#[], #[]) valid
  simp only [List.nil_append] at keys kids
  dsimp only
  rw [keys, kids]
  exact column_splice _ _ bound _ _ _ _
end BTreeParentRow
namespace BTreeParentTraversal
open Vesper

-- A row of n separators occupies exactly n+1 child columns. The final
-- column is visited before the worker returns, including on an empty row.
theorem visit_columns (ks : Array K) (cs : Array UInt64) (kb cb count slot : UInt64)
    (sep : K) (child : UInt64) (remaining : Nat) (i : UInt64)
    (out : Array K × Array UInt64) (span : i.toNat + remaining = count.toNat) :
    «append_parent_row$fuel» (m := Option) (remaining + 1) out.1 out.2 ks cs kb cb i count slot sep child =
      some ((), (List.range' i.toNat (remaining + 1)).foldl (fun acc j =>
        (append_parent_entries acc.1 acc.2 ks cs kb cb j.toUInt64 count slot sep child).2) out) := by
  induction remaining generalizing i out with
  | zero =>
    have last : i = count := UInt64.toNat_inj.mp (by simpa using span)
    subst i
    simp [«append_parent_row$fuel», List.range'_succ, pure]
  | succ remaining ih =>
    have inside : i < count := UInt64.lt_iff_toNat_lt.mpr (by omega)
    have next : (i + 1).toNat = i.toNat + 1 := by
      rw [UInt64.toNat_add, Nat.mod_eq_of_lt]
      · rfl
      · have := count.toNat_lt; change i.toNat + 1 < 2^64; omega
    let acc := (append_parent_entries out.1 out.2 ks cs kb cb i count slot sep child).2
    have step := ih (i+1) acc (by rw [next]; omega)
    rw [next] at step
    dsimp [acc] at step
    rw [«append_parent_row$fuel»]
    simp [inside, step]
    rw [List.range'_succ (s := i.toNat) (n := remaining + 1)]
    simp
end BTreeParentTraversal

namespace BTreeParentRow
open Vesper

-- The actual recursive row builder terminates in count+1 visits and returns
-- the spliced arrays in source order. Its first invocation starts at zero.
theorem physical_splice (ks : Array K) (cs : Array UInt64) (kb cb count slot : UInt64)
    (sep : K) (child : UInt64) (within : slot ≤ count) :
    ∃ keys kids, «append_parent_row$fuel» (m := Option) (count.toNat + 1)
      #[] #[] ks cs kb cb 0 count slot sep child = some ((), keys, kids) ∧
      keys.toList = (List.range slot.toNat).map (rowKeys ks kb sep) ++ sep ::
        (List.range' slot.toNat (count.toNat - slot.toNat)).map (rowKeys ks kb sep) ∧
      kids.toList = (List.range (slot.toNat+1)).map (rowKids cs cb child) ++ child ::
        (List.range' (slot.toNat+1) (count.toNat - slot.toNat)).map (rowKids cs cb child) := by
  let out := fill ks cs kb cb count slot sep child (List.range (count.toNat+1)) (#[], #[])
  refine ⟨out.1, out.2, ?_, splice_row ks cs kb cb count slot sep child within⟩
  simpa [out, fill, List.range_eq_range'] using BTreeParentTraversal.visit_columns
    ks cs kb cb count slot sep child count.toNat 0 (#[], #[]) (by simp)

end BTreeParentRow
