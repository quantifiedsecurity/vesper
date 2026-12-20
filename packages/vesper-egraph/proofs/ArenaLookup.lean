namespace Vesper.ArenaCorrespondence
open _root_.Lookup.Vesper.InternerProof

/-- Both generated modules use the same five Interner fields. -/
def lookupTable (t : Interner) : Lookup.Vesper.Interner :=
  ⟨t.text, t.starts, t.hashes, t.slots, t.mask⟩

theorem lookup_named (t : Interner) (fit : Fits (lookupTable t))
    (count : t.hashes.size < 2^64) (offsets : t.starts.size < 2^64)
    (q : Array UInt8) (id : UInt32) :
    Named (lookupTable t) q id ↔
      Spells t.starts t.text.toUTF8.data («Interner::len» t) id q := by
  have symbol : («Interner::len» t).toNat = t.hashes.size := Nat.mod_eq_of_lt count
  have off : t.starts.size.toUInt64.toNat = t.starts.size := Nat.mod_eq_of_lt offsets
  have text : t.text.toUTF8.data.size.toUInt64.toNat = t.text.toUTF8.data.size :=
    Nat.mod_eq_of_lt fit.1
  unfold Spells SpanAt
  simp only [symbol, off, text]
  by_cases inRange : id.toNat < t.hashes.size
  · obtain ⟨a, b, sa, sb, _, limit⟩ := fit.2 (widen id) (by rw [widen_nat]; exact inRange)
    rw [widen_nat] at sa sb
    change t.starts[id.toNat]? = some a at sa
    change t.starts[id.toNat+1]? = some b at sb
    change b.toNat ≤ t.text.toUTF8.data.size at limit
    have lt := (Array.getElem?_eq_some_iff.mp sb).1
    simp only [Named, Spelled, lookupTable, symbolPos, sa, sb, limit, lt, inRange,
      Option.some.injEq, true_and, and_true, Option.getD_some]
    constructor
    · rintro ⟨_, _, rfl, rfl, len, bytes⟩
      exact ⟨len, (bytes_match _ _ _ (by omega)).mpr bytes⟩
    · rintro ⟨len, bytes⟩
      exact ⟨a, b, rfl, rfl, len, (bytes_match _ _ _ (by omega)).mp bytes⟩
  · simp [Named, lookupTable, inRange]

/-- The index has room, each stored spelling has a unique ID and its
recorded hash agrees with hash_bytes, and the offset table fits UInt64. -/
def ReadyLookup (t : Interner) : Prop :=
  Consistent (lookupTable t) ∧ WellIndexed t.slots t.mask t.hashes ∧
  t.hashes.size < t.slots.size ∧ t.hashes.size < 2^64 ∧ t.starts.size < 2^64

theorem lookup_id_iff (t : Interner) (ready : ReadyLookup t) (q : Array UInt8)
    (small : q.size + 8 < 2^64) (id : UInt32) :
    Lookup (lookupTable t) q (some ⟨id⟩) ↔
      Spells t.starts t.text.toUTF8.data («Interner::len» t) id q := by
  obtain ⟨coherent, indexed, room, count, off⟩ := ready
  rw [← lookup_named t coherent.1 count off]
  constructor
  · intro hit
    by_cases present : ∃ sym, Named (lookupTable t) q sym
    · obtain ⟨sym, named⟩ := present
      have other := lookup_complete _ _ _ coherent small named
      have same := Option.some.inj (settles_unique _ (hit emptyBase).1 (other emptyBase).1)
      rw [show id = sym from congrArg Lookup.Vesper.Symbol.id same]
      exact named
    · have none := lookup_missing (lookupTable t) q coherent.1 indexed room small
        (fun sym h => present ⟨sym,h⟩)
      have bad := settles_unique _ (hit emptyBase).1 (none emptyBase).1
      contradiction
  · exact lookup_complete _ _ _ coherent small

theorem operator_lookup_iff (t : Interner) (ready : ReadyLookup t) (le add : UInt32) :
    arena_operators t.starts t.text.toUTF8.data («Interner::len» t) le add = true ↔
      Lookup (lookupTable t) "<=".toUTF8.data (some ⟨le⟩) ∧
      Lookup (lookupTable t) "+%".toUTF8.data (some ⟨add⟩) := by
  rw [operators_exact, lookup_id_iff _ ready _ (by decide), lookup_id_iff _ ready _ (by decide)]

theorem selected_lookup_ids (tree : Ast) (k : MatchKinds) (rows : Array TypeRow)
    (syn : ArenaSyntax) (tags : ArenaTags) (id : UInt32) (r : ArenaRequest)
    (ready : ReadyLookup tree.names)
    (selected : interner_request tree k rows syn tags id = some r) :
    Lookup (lookupTable tree.names) "<=".toUTF8.data (some ⟨tags.le⟩) ∧
    Lookup (lookupTable tree.names) "+%".toUTF8.data (some ⟨tags.add⟩) := by
  rw [interner_request_exact, ast_request_exact] at selected
  exact (operator_lookup_iff _ ready _ _).mp ((select_exact ..).mp selected).1

def OperatorIds (t : Interner) (ids : Option (UInt32 × UInt32)) : Prop :=
  ∀ init : Base,
    Settles (fun n => _root_.Lookup.Vesper.«arena_operator_ids$fuel» n (lookupTable t)) ids ∧
    Settles (fun n => some (_root_.Lookup.Vesper.LookupEquations.openI (lookup init n)
      (lookupTable t))) ids

theorem lookup_total (t : Interner) (ready : ReadyLookup t) (q : Array UInt8)
    (small : q.size + 8 < 2^64) :
    ∃ answer, Lookup (lookupTable t) q answer := by
  obtain ⟨coherent, indexed, room, _, _⟩ := ready
  by_cases present : ∃ sym, Named (lookupTable t) q sym
  · obtain ⟨sym, named⟩ := present
    exact ⟨_, lookup_complete _ _ _ coherent small named⟩
  · exact ⟨_, lookup_missing _ _ coherent.1 indexed room small (fun sym h => present ⟨sym,h⟩)⟩

def pairedIds (le add : Option Lookup.Vesper.Symbol) : Option (UInt32 × UInt32) :=
  match le, add with
  | some l, some a => some (l.id, a.id)
  | _, _ => none

theorem paired_lookup (t : Interner) (le add : Option Lookup.Vesper.Symbol)
    (first : Lookup (lookupTable t) "<=".toUTF8.data le)
    (second : Lookup (lookupTable t) "+%".toUTF8.data add) :
    OperatorIds t (pairedIds le add) := by
  intro init
  obtain ⟨⟨a, af⟩, ⟨b, ab⟩⟩ := first init
  obtain ⟨⟨c, cf⟩, ⟨d, cd⟩⟩ := second init
  refine ⟨⟨a+c+1, ?_⟩, ⟨b+d, ?_⟩⟩
  · intro n ge
    cases n with
    | zero => omega
    | succ n =>
      have ha := af n (by omega)
      have hc := cf n (by omega)
      dsimp only at ha hc
      cases le <;> cases add <;>
        simp only [_root_.Lookup.Vesper.«arena_operator_ids$fuel», ha, hc, pairedIds] <;> rfl
  · intro n ge
    have hb := Option.some.inj (ab n (by omega))
    have hd := Option.some.inj (cd n (by omega))
    cases le <;> cases add <;>
      simp only [_root_.Lookup.Vesper.LookupEquations.openI, hb, hd, pairedIds] <;> rfl

theorem operator_ids_total (t : Interner) (ready : ReadyLookup t) :
    ∃ ids, OperatorIds t ids := by
  obtain ⟨le, first⟩ := lookup_total t ready "<=".toUTF8.data (by decide)
  obtain ⟨add, second⟩ := lookup_total t ready "+%".toUTF8.data (by decide)
  exact ⟨_, paired_lookup t le add first second⟩

theorem operator_ids_exact (t : Interner) (ready : ReadyLookup t) (le add : UInt32) :
    OperatorIds t (some (le, add)) ↔
    arena_operators t.starts t.text.toUTF8.data («Interner::len» t) le add = true := by
  rw [operator_lookup_iff t ready]
  constructor
  · intro result
    obtain ⟨l, first⟩ := lookup_total t ready "<=".toUTF8.data (by decide)
    obtain ⟨a, second⟩ := lookup_total t ready "+%".toUTF8.data (by decide)
    have equal := settles_unique _ (result emptyBase).1 (paired_lookup t l a first second emptyBase).1
    cases l with
    | none => contradiction
    | some l =>
      cases a with
      | none => contradiction
      | some a =>
        have eq : (le, add) = (l.id, a.id) := Option.some.inj equal
        rw [(Prod.mk.inj eq).1, (Prod.mk.inj eq).2]
        exact ⟨first, second⟩
  · exact fun ⟨first,second⟩ => paired_lookup t (some ⟨le⟩) (some ⟨add⟩) first second

theorem selected_operator_ids (tree : Ast) (k : MatchKinds) (rows : Array TypeRow)
    (syn : ArenaSyntax) (tags : ArenaTags) (id : UInt32) (r : ArenaRequest)
    (ready : ReadyLookup tree.names)
    (selected : interner_request tree k rows syn tags id = some r) :
    OperatorIds tree.names (some (tags.le, tags.add)) := by
  obtain ⟨first, second⟩ := selected_lookup_ids _ _ _ _ _ _ _ ready selected
  exact paired_lookup _ _ _ first second

theorem operator_ids_missing (t : Interner) (ready : ReadyLookup t) :
    OperatorIds t none ↔ ∀ le add,
      arena_operators t.starts t.text.toUTF8.data («Interner::len» t) le add = false := by
  constructor
  · intro miss le add
    apply Bool.eq_false_iff.mpr
    intro bad
    have found := (operator_ids_exact t ready le add).mpr bad
    have eq := settles_unique _ (miss emptyBase).1 (found emptyBase).1
    contradiction
  · intro noneMatch
    obtain ⟨answer, run⟩ := operator_ids_total t ready
    cases answer with
    | none => exact run
    | some pair =>
      obtain ⟨le, add⟩ := pair
      have found := (operator_ids_exact t ready le add).mp run
      rw [noneMatch] at found
      contradiction

/-- Rebuilding the slot array discharges the indexing precondition without
assuming anything about the placement of colliding hashes. -/
theorem rebuilt_operator_ids (t : Interner) (size : Nat)
    (cap : Capacity (Array.replicate size 0) t.mask) (fit : t.hashes.size < 2^32)
    (room : t.hashes.size < size) (offsets : t.starts.size < 2^64)
    (built : Rebuilt size t.mask t.hashes t.slots)
    (ranges : Fits (lookupTable t))
    (hashes : ∀ q id, Named (lookupTable t) q id →
      ∃ h, t.hashes[id.toNat]? = some h ∧ HashOf q h)
    (distinct : ∀ q i j, Named (lookupTable t) q i → Named (lookupTable t) q j → i = j) :
    ReadyLookup t ∧ ∃ ids, OperatorIds t ids := by
  obtain ⟨length, stable⟩ := reindexed cap fit built
  have ready : ReadyLookup t := ⟨⟨ranges, stable.2.1, hashes, distinct⟩,
    stable, by omega, by omega, offsets⟩
  exact ⟨ready, operator_ids_total t ready⟩

end Vesper.ArenaCorrespondence
