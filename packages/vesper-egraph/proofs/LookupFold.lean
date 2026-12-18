namespace Lookup.Vesper.InternerProof
open LookupEquations

abbrev SymbolRows := Array UInt32
abbrev Register := UInt64 → UInt64 → SymbolRows → Interner → SymbolRows × Interner

def unfoldFold (base : Base) (growth : Growth) (zero : Register) : Nat → Register
  | 0 => zero
  | d + 1 => openD1 (unfoldFold base growth zero d) (runIntern base growth d)

def FoldLoop (i limit : UInt64) (rows : SymbolRows) (t : Interner)
    (result : SymbolRows) (u : Interner) : Prop :=
  ∀ b g z,
    Settles (fun k => «$block_fold_operators_1$fuel» k i limit rows t) (result, u) ∧
    Settles (fun k => some (unfoldFold b g z k i limit rows t)) (result, u)

theorem fold_stop (i : UInt64) (rows : SymbolRows) (t : Interner) :
    FoldLoop i i rows t rows t := by
  intro b g z
  refine ⟨⟨2, ?_⟩, ⟨1, ?_⟩⟩
  · intro k ge
    obtain ⟨x, rfl⟩ := show ∃ x, k = x+2 from ⟨k-2, by omega⟩
    simp only [«$block_fold_operators_1$fuel», UInt64.lt_irrefl, decide_false, Bool.false_eq_true,
      ↓reduceIte]
    rfl
  · intro k ge
    cases k with
    | zero => omega
    | succ k =>
      simp only [unfoldFold, openD1, UInt64.lt_irrefl, decide_false, Bool.false_eq_true,
        ↓reduceIte]
      rfl

theorem fold_next {i limit : UInt64} {rows result : SymbolRows} {t u v : Interner} {id : UInt32}
    (lt : i < limit) (put : Intern t (fold_operator_spelling i) id u)
    (tail : FoldLoop (i+1) limit (rows.push id) u result v) :
    FoldLoop i limit rows t result v := by
  intro b g z
  obtain ⟨⟨a, add⟩, ⟨c, step⟩⟩ := put b g
  obtain ⟨⟨d, next⟩, ⟨e, resume⟩⟩ := tail b g z
  refine ⟨⟨a+d+3, ?_⟩, ⟨c+e+1, ?_⟩⟩
  · intro k ge
    obtain ⟨x, bound, rfl⟩ := show ∃ x, a+d ≤ x ∧ k = x+3 from ⟨k-3, by omega, by omega⟩
    have call := add (x+1) (by omega)
    dsimp only at call
    simp only [«$block_fold_operators_1$fuel», decide_eq_true lt, ↓reduceIte,
      «$block_fold_operators_2$fuel», call, Option.bind_eq_bind, Option.bind,
      «$block_fold_operators_4$fuel»]
    exact next x (by omega)
  · intro k ge
    cases k with
    | zero => omega
    | succ k =>
      have call := Option.some.inj (step k (by omega))
      simp only [unfoldFold, openD1, decide_eq_true lt, ↓reduceIte, call]
      exact resume k (by omega)

def spellings (i : UInt64) : Nat → List String
  | 0 => []
  | n+1 => fold_operator_spelling i :: spellings (i+1) n

def foldCount : UInt64 := 24

def foldNames := spellings 0 foldCount.toNat

theorem fold_members : "+%" ∈ foldNames ∧ "<=" ∉ foldNames := by decide

def denseId (history : List String) (s : String) : UInt32 :=
  (history.eraseDups.idxOf s).toUInt32

theorem fold_run {t u : Interner} {history : List String} (active : Active t)
    (final : Registered u history) (rows : SymbolRows) (i limit : UInt64) (n : Nat)
    (stop : i.toNat + n = limit.toNat) (added : Added t (spellings i n) u) :
    ∃ result, FoldLoop i limit rows t result u ∧
      result.toList = rows.toList ++ (spellings i n).map (denseId history) := by
  induction n generalizing t rows i with
  | zero =>
    have h : i = limit := UInt64.toNat_inj.mp stop
    subst limit
    simp only [spellings] at added
    cases added
    exact ⟨rows, fold_stop _ _ _, by simp [spellings]⟩
  | succ n ih =>
    simp only [spellings] at added
    cases added with
    | @step _ next _ _ id _ count query width run tail =>
      have lt : i < limit := by
        rw [UInt64.lt_iff_toNat_lt, ← stop]
        exact Nat.lt_add_of_pos_right (Nat.succ_pos _)
      have inc : (i+1).toNat + n = limit.toNat := by
        have h := UInt64.lt_iff_toNat_lt.mp lt
        rw [UInt64.toNat_add, UInt64.toNat_one,
          Nat.mod_eq_of_lt (Nat.lt_of_le_of_lt h (UInt64.toNat_lt _)), Nat.succ_add]
        exact stop
      obtain ⟨j, w, result, valid, present, _⟩ := intern_exact t _ active count query width
      let b := _root_.Vesper.ArenaCorrespondence.emptyBase
      let g : Growth := ⟨fun _ _ _ x => ((),x), fun _ _ _ _ x => ((),x)⟩
      have equal := settles_unique _ (run b g).1 (result b g).1
      have same : next = w := (Prod.mk.inj equal).2
      have ident : id = j := congrArg Symbol.id (Prod.mk.inj equal).1
      subst w j
      have keep := (added_exact valid tail).2.1 _ _ present
      have rank := ((registered_rank final _ _).mp keep).2
      have code : denseId history (fold_operator_spelling i) = id := by
        unfold denseId
        rw [← rank]
        simp
      obtain ⟨answer, rest, list⟩ :=
        ih valid (rows.push id) (i+1) inc tail
      exact ⟨answer, fold_next lt run rest, by simp [list, spellings, code]⟩

def Folded (t : Interner) (ids : SymbolRows) (u : Interner) : Prop :=
  ∀ b g z,
    Settles (fun k => «fold_operators$fuel» k t) (ids, u) ∧
    Settles (fun k => some (openD (unfoldFold b g z k) t)) (ids, u)

theorem folding_exact {t u : Interner} {prior : List String} (reg : Registered t prior)
    (added : Added t foldNames u) :
    ∃ ids, Folded t ids u ∧
      ids.toList = foldNames.map (denseId (prior ++ foldNames)) := by
  have valid := registered_history reg added
  obtain ⟨ids, run, eq⟩ := fold_run reg.1 valid #[] 0 foldCount foldCount.toNat rfl added
  refine ⟨ids, ?_, eq⟩
  intro b g z
  obtain ⟨⟨threshold, fuel⟩, exec⟩ := run b g z
  refine ⟨⟨threshold+2, ?_⟩, exec⟩
  intro k ge
  obtain ⟨n, bound, rfl⟩ := show ∃ n, threshold ≤ n ∧ k = n+2 from ⟨k-2, by omega, by omega⟩
  exact fuel n bound

theorem fold_total {t : Interner} {prior : List String} (reg : Registered t prior)
    (count : t.hashes.size + foldNames.length < 2^32)
    (width : t.text.toUTF8.data.size + (foldNames.map fun s => s.toUTF8.data.size).sum + 8 < 2^64) :
    ∃ ids u, Folded t ids u ∧ Added t foldNames u ∧ Registered u (prior ++ foldNames) ∧
      ids.toList = foldNames.map (denseId (prior ++ foldNames)) := by
  obtain ⟨u, added⟩ := added_total t foldNames reg.1 count width
  obtain ⟨ids, run, exactIds⟩ := folding_exact reg added
  exact ⟨ids, u, run, added, registered_history reg added, exactIds⟩

end Lookup.Vesper.InternerProof

namespace Lookup.Vesper.InternerProof

def wrapIndex : Nat := 10

theorem wrap_spelling : foldNames[wrapIndex]? = some "+%" := by decide

theorem added_append {t u v : Interner} {xs ys : List String}
    (first : Added t xs u) (second : Added u ys v) : Added t (xs ++ ys) v := by
  induction first with
  | done => exact second
  | step count query width run _ ih => exact .step count query width run (ih second)

theorem folded_history {t u : Interner} {prior : List String} {ids : SymbolRows}
    (reg : Registered t prior)
    (count : t.hashes.size + foldNames.length < 2^32)
    (width : t.text.toUTF8.data.size + (foldNames.map fun s => s.toUTF8.data.size).sum + 8 < 2^64)
    (run : Folded t ids u) :
    Added t foldNames u ∧ ∃ i, ids[wrapIndex]? = some i ∧ Named u "+%".toUTF8.data i := by
  obtain ⟨rows, v, other, added, valid, order⟩ := fold_total reg count width
  let b := _root_.Vesper.ArenaCorrespondence.emptyBase
  let g : Growth := ⟨fun _ _ _ x => ((),x), fun _ _ _ _ x => ((),x)⟩
  let z : Register := fun _ _ keys names => (keys, names)
  have eq := settles_unique _ (run b g z).1 (other b g z).1
  obtain ⟨rfl, rfl⟩ := Prod.mk.inj eq
  let h := prior ++ foldNames
  have present : "+%" ∈ h := List.mem_append_right _ fold_members.1
  have bound := List.idxOf_lt_length_iff.mpr (List.mem_eraseDups.mpr present)
  have size : u.hashes.size = h.eraseDups.length := valid.2.1
  rw [← size] at bound
  refine ⟨added, denseId h "+%", ?_, (registered_rank valid _ _).mpr
    ⟨present, Nat.mod_eq_of_lt (Nat.lt_trans bound valid.1.width)⟩⟩
  rw [← Array.getElem?_toList, order, List.getElem?_map, wrap_spelling]
  rfl

end Lookup.Vesper.InternerProof
