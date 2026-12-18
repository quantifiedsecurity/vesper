namespace Vesper.ArenaCorrespondence
open _root_.Lookup.Vesper.InternerProof

def storedNames (t : Lookup.Vesper.Interner) : Interner :=
  ⟨t.text, t.starts, t.hashes, t.slots, t.mask⟩

theorem active_ready (t : Lookup.Vesper.Interner) (valid : Active t) :
    ReadyLookup (storedNames t) := by
  have count := valid.count
  have width := valid.width
  exact ⟨valid.consistent, valid.stable, free_slot valid,
    by change t.hashes.size < 2^64; omega, by change t.starts.size < 2^64; omega⟩

theorem built_operator_ids (names : List String) (count : names.length < 2^32)
    (width : (names.map fun s => s.toUTF8.data.size).sum + 8 < 2^64)
    (cmp : "<=" ∈ names) (sum : "+%" ∈ names) :
    ∃ t u le add, NewInterner t ∧ Added t names u ∧ ReadyLookup (storedNames u) ∧
      OperatorIds (storedNames u) (some (le, add)) ∧
      arena_operators u.starts u.text.toUTF8.data («Interner::len» (storedNames u)) le add = true := by
  obtain ⟨t, start, active, zero, empty⟩ := new_exact
  obtain ⟨u, steps⟩ := added_total t names active (by omega)
    (by rw [empty]; change 0 + _ + 8 < 2^64; omega)
  obtain ⟨valid, _, find⟩ := added_exact active steps
  obtain ⟨le, left⟩ := find _ cmp
  obtain ⟨add, right⟩ := find _ sum
  have ready := active_ready u valid
  have pair : OperatorIds (storedNames u) (some (le, add)) :=
    paired_lookup _ (some ⟨le⟩) (some ⟨add⟩)
      (lookup_complete _ _ _ valid.consistent (by decide) left)
      (lookup_complete _ _ _ valid.consistent (by decide) right)
  exact ⟨t, u, le, add, start, steps, ready, pair, (operator_ids_exact _ ready _ _).mp pair⟩

theorem built_selected_ids (tree : Ast) (k : MatchKinds) (rows : Array TypeRow)
    (syn : ArenaSyntax) (tags : ArenaTags) (id : UInt32) (r : ArenaRequest)
    (n : UInt64) (t : Lookup.Vesper.Interner) (names : List String)
    (initialized : Initializes n t) (built : Added t names (lookupTable tree.names))
    (selected : interner_request tree k rows syn tags id = some r) :
    OperatorIds tree.names (some (tags.le, tags.add)) := by
  obtain ⟨blank, run, valid⟩ := initialize_exact n
  have eq : t = blank := settles_unique _ initialized.1 run.1
  subst blank
  have ready : ReadyLookup tree.names := active_ready _ (added_exact valid built).1
  exact selected_operator_ids _ _ _ _ _ _ _ ready selected

end Vesper.ArenaCorrespondence

namespace Vesper.ArenaCorrespondence
open _root_.Lookup.Vesper.InternerProof

/-- The index returned by lookup, computed solely from the insertion order. -/
def registeredId (history : List String) (s : String) : Option Lookup.Vesper.Symbol :=
  if s ∈ history then some ⟨(history.eraseDups.idxOf s).toUInt32⟩ else none

theorem registered_lookup (t : Lookup.Vesper.Interner) (history : List String)
    (reg : Registered t history) (s : String) (bound : s.toUTF8.data.size + 8 < 2^64)
    (answer : Option Lookup.Vesper.Symbol) :
    Lookup t s.toUTF8.data answer ↔ answer = registeredId history s := by
  have computed : Lookup t s.toUTF8.data (registeredId history s) := by
    unfold registeredId
    split
    · next present =>
      have rank := List.idxOf_lt_length_iff.mpr (List.mem_eraseDups.mpr present)
      rw [← reg.2.1] at rank
      have width := reg.1.width
      exact lookup_complete _ _ _ reg.1.consistent bound
        ((registered_rank reg s _).mpr ⟨present, Nat.mod_eq_of_lt (by omega)⟩)
    · next absent =>
      exact lookup_missing t s.toUTF8.data reg.1.consistent.1 reg.1.stable
        (free_slot reg.1) bound (fun id h => absent ((registered_rank reg s id).mp h).1)
  exact ⟨fun hit => settles_unique _ (hit emptyBase).1 (computed emptyBase).1, fun eq => eq.symm ▸ computed⟩

theorem registered_operators {n : UInt64} {t u : Lookup.Vesper.Interner} {history : List String}
    (init : Initializes n t) (added : Added t history u) (answer : Option (UInt32 × UInt32)) :
    OperatorIds (storedNames u) answer ↔
      answer = if "<=" ∈ history ∧ "+%" ∈ history then
        some ((history.eraseDups.idxOf "<=").toUInt32, (history.eraseDups.idxOf "+%").toUInt32)
      else none := by
  have reg : Registered u history := by
    simpa using registered_history (initialized_empty init) added
  have less := (registered_lookup u history reg "<=" (by decide) _).mpr rfl
  have add := (registered_lookup u history reg "+%" (by decide) _).mpr rfl
  have run := paired_lookup (storedNames u) _ _ less add
  have result : OperatorIds (storedNames u)
      (if "<=" ∈ history ∧ "+%" ∈ history then
        some ((history.eraseDups.idxOf "<=").toUInt32, (history.eraseDups.idxOf "+%").toUInt32)
      else none) := by
    by_cases cmp : "<=" ∈ history <;> by_cases sum : "+%" ∈ history <;>
      simpa [registeredId, cmp, sum, pairedIds] using run
  exact ⟨fun hit => settles_unique _ (hit emptyBase).1 (result emptyBase).1,
    fun eq => eq.symm ▸ result⟩

theorem missing_registration {n : UInt64} {t u : Lookup.Vesper.Interner} {history : List String}
    (init : Initializes n t) (added : Added t history u) :
    OperatorIds (storedNames u) none ↔ "<=" ∉ history ∨ "+%" ∉ history := by
  rw [registered_operators init added]
  by_cases cmp : "<=" ∈ history <;> by_cases sum : "+%" ∈ history <;> simp [cmp, sum]

theorem selected_registration (tree : Ast) (k : MatchKinds) (rows : Array TypeRow)
    (syn : ArenaSyntax) (tags : ArenaTags) (id : UInt32) (r : ArenaRequest)
    (n : UInt64) (t : Lookup.Vesper.Interner) (history : List String)
    (init : Initializes n t) (added : Added t history (lookupTable tree.names))
    (selected : interner_request tree k rows syn tags id = some r) :
    "<=" ∈ history ∧ "+%" ∈ history ∧
    tags.le.toNat = history.eraseDups.idxOf "<=" ∧
    tags.add.toNat = history.eraseDups.idxOf "+%" := by
  have ids := built_selected_ids tree k rows syn tags id r n t history init added selected
  have result := (registered_operators init added (some (tags.le, tags.add))).mp ids
  split at result
  · next present =>
    obtain ⟨a, b⟩ := Prod.mk.inj (Option.some.inj result)
    have reg : Registered (lookupTable tree.names) history := by
      simpa using registered_history (initialized_empty init) added
    have width := reg.1.width
    rw [reg.2.1] at width
    refine ⟨present.1, present.2, ?_, ?_⟩
    · have rank := List.idxOf_lt_length_iff.mpr (List.mem_eraseDups.mpr present.1)
      rw [a]
      exact Nat.mod_eq_of_lt (by omega)
    · have rank := List.idxOf_lt_length_iff.mpr (List.mem_eraseDups.mpr present.2)
      rw [b]
      exact Nat.mod_eq_of_lt (by omega)
  · contradiction

end Vesper.ArenaCorrespondence

namespace Vesper.ArenaCorrespondence
open _root_.Lookup.Vesper.InternerProof

/-- When the AST constant folder has run, wrapping addition has an
identifier even if its spelling never appeared in the earlier history.
Comparison must have been registered by another call. -/
theorem folded_operators {capacity : UInt64} {initial t u v : Lookup.Vesper.Interner}
    {prior later : List String} {ids : SymbolRows}
    (start : Initializes capacity initial) (first : Added initial prior t)
    (count : t.hashes.size + foldNames.length < 2^32)
    (width : t.text.toUTF8.data.size + (foldNames.map fun s => s.toUTF8.data.size).sum + 8 < 2^64)
    (run : Folded t ids u) (last : Added u later v) :
    Added initial ((prior ++ foldNames) ++ later) v ∧
    (OperatorIds (storedNames v) none ↔ "<=" ∉ prior ++ later) ∧
    ∀ le add, OperatorIds (storedNames v) (some (le, add)) → ids[wrapIndex]? = some add := by
  have reg : Registered t prior := by simpa using registered_history (initialized_empty start) first
  obtain ⟨middle, i, entry, present⟩ := folded_history reg count width run
  have complete := added_append (added_append first middle) last
  refine ⟨complete, ?_, ?_⟩
  · rw [missing_registration start complete]
    simp [fold_members.1, fold_members.2]
  intro le add found
  have valid := registered_history reg middle
  obtain ⟨active, keep, _⟩ := added_exact valid.1 last
  have ready := active_ready v active
  have spelling := (operator_lookup_iff _ ready le add).mp
    ((operator_ids_exact _ ready le add).mp found)
  have actual := lookup_complete _ _ _ active.consistent (by decide) (keep _ _ present)
  have eq := Option.some.inj (settles_unique _ (actual emptyBase).1 (spelling.2 emptyBase).1)
  exact entry.trans (congrArg some (congrArg Lookup.Vesper.Symbol.id eq))

end Vesper.ArenaCorrespondence
