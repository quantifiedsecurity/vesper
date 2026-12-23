namespace Vesper.ModalCorrespondence.GraphRun
noncomputable section
open _root_.Lookup.Vesper.InternerProof

variable (t : Lookup.Vesper.Interner) (key : UInt32)

def checkerNames : ModalInterner := ⟨t.text, t.starts, t.hashes, t.slots, t.mask⟩

def checkerText : TextTable := ⟨t.text.toUTF8, t.starts⟩

def view (a b : UInt64) : String :=
  (String.fromUTF8? (t.text.toUTF8.extract a.toNat b.toNat)).getD ""

def spelling : String := name_text (checkerNames t) key (view t)

variable {history : List String} (reg : Registered t history)
include reg

theorem spelling_at {word : String} (ok : Named t word.toUTF8.data key) :
    spelling t key = word ∧ (checkerText t).spell key = some word := by
  obtain ⟨lt, a, b, left, right, len, matches'⟩ := ok
  have wide : (UInt64.ofInt ↑key.toNat).toNat = key.toNat := by
    have small := key.toNat_lt
    simp [UInt64.ofInt]
    omega
  have index := lt
  rw [← wide] at index
  obtain ⟨_, _, first, last, ab, upper⟩ := reg.1.consistent.1.2 _ index
  rw [wide, left] at first
  rw [wide, right] at last
  cases Option.some.inj first
  cases Option.some.inj last
  have bound := reg.1.width
  have size : t.hashes.size.toUInt64.toNat = t.hashes.size := Nat.mod_eq_of_lt (by omega)
  have stop : (key.toNat + 1) % UInt64.size = key.toNat + 1 := by
    exact Nat.mod_eq_of_lt (by have small := key.toNat_lt; unfold UInt64.size; omega)
  unfold UInt64.size at stop
  have hit : ¬ UInt64.ofNat t.hashes.size ≤ UInt64.ofInt ↑key.toNat := by
    rw [UInt64.le_iff_toNat_le, wide]
    exact Nat.not_le.mpr (size.symm ▸ lt : key.toNat < t.hashes.size.toUInt64.toNat)
  have bytes : t.text.toUTF8.extract a.toNat b.toNat = word.toUTF8 := by
    apply ByteArray.ext
    rw [ByteArray.data_extract, len]
    exact (ArenaCorrespondence.bytes_match _ _ _ (by omega)).mpr matches'
  have decoded : String.fromUTF8? (t.text.toByteArray.extract a.toNat b.toNat) = some word := by
    change t.text.toByteArray.extract a.toNat b.toNat = word.toByteArray at bytes
    rw [bytes, String.fromUTF8?, dite_eq_left word.isValidUTF8]
    rfl
  constructor
  · simp [spelling, name_text, checkerNames, «ModalInterner::resolve_into», «ModalInterner::range»,
      symbol_from_id, Id.run, pure, hit, stop, wide, left, right, view, decoded, «Option::unwrap_or», «String::new», «$block_String::new_0»]
    change "" ++ word = word
    exact String.empty_append
  · have order : a ≤ b := UInt64.le_iff_toNat_le.mpr ab
    change b.toNat ≤ t.text.utf8ByteSize at upper
    simp [checkerText, TextTable.spell, left, right, order, upper, decoded]
    rfl

theorem text_registered :
    (checkerText t).spell key = history.eraseDups[key.toNat]? := by
  by_cases index : key.toNat < t.hashes.size
  · have bound := index
    rw [reg.2.1] at bound
    rw [List.getElem?_eq_getElem bound]
    exact (spelling_at t key reg ((reg.2.2 _ key).mpr (List.getElem?_eq_getElem bound))).2
  · have count := reg.1.count
    have size := reg.2.1
    have last : t.starts[key.toNat + 1]? = none := Array.getElem?_eq_none (by omega)
    rw [List.getElem?_eq_none (by omega)]
    simp [checkerText, TextTable.spell, last]

theorem registered_range (i : Nat) (valid : i < t.hashes.size) :
    ∃ a b word, t.starts[i]? = some a ∧ t.starts[i+1]? = some b ∧
      history.eraseDups[i]? = some word ∧ a.toNat ≤ b.toNat ∧ b.toNat ≤ t.text.utf8ByteSize ∧
      String.fromUTF8? (t.text.toByteArray.extract a.toNat b.toNat) = some word := by
  have width := reg.1.width
  have wide : i.toUInt64.toNat = i := Nat.mod_eq_of_lt (by omega)
  have num : i.toUInt32.toNat = i := Nat.mod_eq_of_lt (by omega)
  obtain ⟨a,b,left,right,ab,upper⟩ := reg.1.consistent.1.2 i.toUInt64 (by rwa [wide])
  rw [wide] at left right
  have bound := valid
  rw [reg.2.1] at bound
  refine ⟨a,b,_,left,right,List.getElem?_eq_getElem bound,ab,upper,?_⟩
  have decoded := text_registered t i.toUInt32 reg
  have order := UInt64.le_iff_toNat_le.mpr ab
  change b.toNat ≤ t.text.utf8ByteSize at upper
  simp [checkerText, TextTable.spell, num, left, right, order, upper, bound] at decoded
  exact decoded

theorem start_valid (i : Nat) (valid : i ≤ t.hashes.size)
    (a : UInt64) (left : t.starts[i]? = some a) :
    String.Pos.Raw.IsValid t.text ⟨a.toNat⟩ := by
  induction diff : t.hashes.size - i generalizing i a with
  | zero =>
    rw [show i = t.hashes.size by omega, reg.1.last] at left
    cases Option.some.inj left
    have small := reg.1.consistent.1.1
    rw [show t.text.toUTF8.data.size.toUInt64.toNat = t.text.toUTF8.data.size from Nat.mod_eq_of_lt small]
    change t.text.rawEndPos.IsValid t.text
    simp
  | succ n ih =>
    obtain ⟨a',b,word,start,right,_,order,upper,decoded⟩ := registered_range t reg i (by omega)
    rw [left] at start
    cases Option.some.inj start
    have utf8 : (t.text.toByteArray.extract a.toNat b.toNat).IsValidUTF8 := by
      unfold String.fromUTF8? at decoded
      split at decoded
      · assumption
      · contradiction
    rcases (String.Pos.Raw.isValidUTF8_extract_iff (s := t.text) ⟨a.toNat⟩ ⟨b.toNat⟩ order upper).mp utf8 with eq | pair
    · rw [eq]
      exact ih (i+1) (by omega) b right (by omega)
    exact pair.1

theorem spelling_view {base : UInt64} {read : UInt64 → UInt8}
    (mem : SourceMemory t.text base read) (first last : UInt64)
    (valid : key.toNat < t.hashes.size) :
    ∃ a b, t.starts[key.toNat]? = some a ∧ t.starts[key.toNat+1]? = some b ∧
      view t a b = spelling t key ∧
      let result := sliceResult t.text base a b read first last
      result.1 = 0 ∧ result.2.1.toNat = (spelling t key).utf8ByteSize ∧ result.2.2.1 = 0 ∧
        SourceMemory (spelling t key) result.2.2.2 read := by
  obtain ⟨a,b,word,left,right,found,order,upper,decoded⟩ := registered_range t reg key.toNat valid
  have ok := (reg.2.2 word key).mpr found
  rw [(spelling_at t key reg ok).1]
  refine ⟨a,b,left,right,?_,memory_view mem a b first last ?_⟩
  · simp [view, decoded]
  refine ⟨start_valid t reg _ (Nat.le_of_lt valid) a left, start_valid t reg _ valid b right,
    UInt64.le_iff_toNat_le.mpr order, upper, ?_⟩
  rw [← ByteArray.data_extract]
  exact decoded

theorem intern_spelling {u : Lookup.Vesper.Interner} {word : String}
    (count : t.hashes.size + 1 < 2^32) (query : word.toUTF8.data.size + 8 < 2^64)
    (width : t.text.toUTF8.data.size + word.toUTF8.data.size < 2^64)
    (run : Intern t word key u) : spelling u key = word := by
  obtain ⟨updated, rank⟩ := registered_step reg count query width run
  exact (spelling_at u key updated ((registered_rank updated word key).mpr ⟨by simp, rank⟩)).1

theorem text_unique : (checkerText t).unique := by
  intro i j word left right
  rw [text_registered t i reg] at left
  rw [text_registered t j reg] at right
  have a := ((registered_rank reg word i).mp ((reg.2.2 _ _).mpr left)).2
  have b := ((registered_rank reg word j).mp ((reg.2.2 _ _).mpr right)).2
  exact UInt32.toNat_inj.mp (a.trans b.symm)

theorem capsule_lookup (missing : UInt32) :
    ∃ found, _root_.Lookup.Vesper.InternerProof.Lookup t "Capsule".toUTF8.data found ∧
      (key ≠ missing → (key = (found.map Lookup.Vesper.Symbol.id).getD missing ↔
        (checkerText t).spell key = some "Capsule")) := by
  by_cases present : ∃ id, Named t "Capsule".toUTF8.data id
  · obtain ⟨id, named⟩ := present
    have hit := (spelling_at t id reg named).2
    refine ⟨some ⟨id⟩, lookup_complete _ _ _ reg.1.consistent (by decide) named, fun _ => ?_⟩
    exact ⟨fun eq => by rw [show key = id from eq, hit], fun eq => text_unique t reg _ _ _ eq hit⟩
  · have absent : ∀ id, ¬ Named t "Capsule".toUTF8.data id := fun i h => present ⟨i,h⟩
    refine ⟨none, lookup_missing _ _ reg.1.consistent.1 reg.1.stable (free_slot reg.1)
      (by decide) absent, fun live => ?_⟩
    rw [text_registered t key reg, ← reg.2.2]
    exact iff_of_false live (absent key)

theorem declaration_read (missing : UInt32) (u : Module)
    (g : Table (u.adts.length + u.aliases.length)) (r : NominalTables)
    (fits : r.adts.size + r.aliases.size < 2 ^ 64)
    (ac : r.adts.size = u.adts.length) (bc : r.aliases.size = u.aliases.length)
    (an : ∀ i : Fin r.adts.size, history.eraseDups[r.adts[i].name.toNat]? = some (u.adts.get (i.cast ac)).name)
    (bn : ∀ i : Fin r.aliases.size, history.eraseDups[r.aliases[i].name.toNat]? = some (u.aliases.get (i.cast bc)).name)
    (values : ∀ i : Fin (u.adts.length + u.aliases.length), r.graph[i.val]? = some (g i))
    (tables : indexed r.adts r.aliases r.graph = true → NameIndex.FirstRow r.adts r.aliases r.graph key)
    (name : String) (present : key ≠ missing → history.eraseDups[key.toNat]? = some name) :
    ∃ found, _root_.Lookup.Vesper.InternerProof.Lookup t "Capsule".toUTF8.data found ∧
      Vesper.nominal r.adts r.aliases missing ((found.map Lookup.Vesper.Symbol.id).getD missing)
        (spelling t) r.graph key =
        if key = missing then layout.external else (nominal u.declarations name).read g := by
  obtain ⟨found, lookup, cap⟩ := capsule_lookup t key reg missing
  refine ⟨found,lookup,?_⟩
  rw [nominal_value _ _ _ _ _ _ _ tables]
  by_cases absent : key = missing
  · simp [absent]
  obtain ⟨spelled, query⟩ := spelling_at t key reg ((reg.2.2 _ _).mpr (present absent))
  simp only [absent, ite_false, cap absent, query, Option.some.injEq, spelled]
  by_cases sealed : name = "Capsule"
  · simp [sealed, nominal, Input.read]
  have hit := lookup_nominal u (text_unique t reg) query sealed r.adts r.aliases
    AdtNode.name TypeAliasNode.name fits ac bc
    (fun i => (text_registered t _ reg).trans (an i)) (fun i => (text_registered t _ reg).trans (bn i))
  rw [ite_eq_right sealed, nominal_row_exact]
  simp only [adt_hit_exact, alias_hit_exact]
  change (match emittedIndex (declarationLookup r.adts r.aliases AdtNode.name TypeAliasNode.name key) with
    | some i => r.graph[i]?.getD 0
    | none => builtin name) = _
  rw [hit]
  unfold nominal
  simp only [beq_iff_eq, sealed, ite_false]
  cases (adtIndices u.declarations ++ aliasIndices u.declarations).find?
      (fun i => (u.declarations i).name == name) with
  | none => rfl
  | some i => simp [Input.position, Input.read, values]

theorem graph_registered (missing : UInt32) (u : Module) (names : Symbols u.declarations)
    (g : Table (u.adts.length + u.aliases.length)) (r : NominalTables)
    (h : Matches u names g r)
    (present : key ≠ missing → history.eraseDups[key.toNat]? = some (names.spell key)) :
    Vesper.nominal r.adts r.aliases missing names.capsule (spelling t) r.graph key =
      if key == missing then layout.external else (names.scan key).read g := by
  rw [← graph_read missing key u names g r h, nominal_value _ _ _ _ _ _ _ (h.lookup key),
    nominal_value _ _ _ _ _ _ _ (h.lookup key)]
  by_cases absent : key = missing
  · simp [absent]
  rw [(spelling_at t key reg ((reg.2.2 _ _).mpr (present absent))).1]

end
end Vesper.ModalCorrespondence.GraphRun
