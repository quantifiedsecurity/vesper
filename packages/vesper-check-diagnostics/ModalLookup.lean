namespace Vesper.ModalCorrespondence

/-- The extracted scan never tests an index outside the supplied window.
Its sentinel is the position immediately after the window. -/
theorem first_match_exact (hit : UInt64 → Bool) (i n : UInt64)
    (fits : i.toNat + n.toNat < 2 ^ 64) :
    (first_match hit i n).toNat =
      ((List.range' i.toNat n.toNat).find? fun j => hit j.toUInt64).getD (i.toNat + n.toNat) := by
  rw [first_match]
  by_cases empty : n = 0
  · subst n; simp [Id.run, pure, bind]
  have pos : 0 < n.toNat := Nat.pos_of_ne_zero fun e => empty (UInt64.toNat_inj.mp e)
  have sub : (n - 1).toNat = n.toNat - 1 := by
    rw [UInt64.toNat_sub_of_le n 1 (UInt64.le_iff_toNat_le.mpr pos)]
    rfl
  have step : (i + 1).toNat = i.toNat + 1 := by
    rw [UInt64.toNat_add]
    exact Nat.mod_eq_of_lt (by change i.toNat + 1 < 2 ^ 64; omega)
  have rest := first_match_exact hit (i + 1) (n - 1) (by omega)
  rw [sub, step, show i.toNat + 1 + (n.toNat - 1) = i.toNat + n.toNat by omega] at rest
  have range : List.range' i.toNat n.toNat =
      i.toNat :: List.range' (i.toNat + 1) (n.toNat - 1) :=
    List.range'_eq_cons_iff.mpr ⟨rfl, pos, rfl⟩
  cases found : hit i <;> simp [Id.run, pure, bind, empty, range, found, rest]
termination_by n.toNat
decreasing_by omega

variable {A B : Type}

theorem row_matches_exact (rows : Array A) (name : A → UInt32) (key : UInt32)
    (i : UInt64) :
    row_matches rows name i key = true ↔ ∃ row, rows[i.toNat]? = some row ∧ name row = key := by
  simp [row_matches, Id.run, pure]
  cases rows[i.toNat]? <;> simp

def matching (rows : Array A) (name : A → UInt32) (key : UInt32) :=
  (List.finRange rows.size).find? fun i => name rows[i] == key

theorem row_scan (rows : Array A) (name : A → UInt32) (key : UInt32)
    (size : rows.size < 2 ^ 64) :
    (first_match (fun i => row_matches rows name i key) 0 rows.size.toUInt64).toNat =
      ((matching rows name key).map Fin.val).getD rows.size := by
  have fit : rows.size.toUInt64.toNat = rows.size := Nat.mod_eq_of_lt size
  rw [first_match_exact _ _ _ (by simpa only [fit, UInt64.toNat_zero, Nat.zero_add] using size),
    fit, UInt64.toNat_zero, Nat.zero_add]
  have indices : List.range' 0 rows.size = (List.finRange rows.size).map Fin.val := by
    apply List.ext_getElem
    · simp
    · intro i _ _
      simp
  rw [indices, List.find?_map]
  have same : (fun j : Nat => row_matches rows name j.toUInt64 key) ∘ Fin.val =
      (fun i : Fin rows.size => name rows[i] == key) := by
    funext i
    have exact : i.val.toUInt64.toNat = i.val := Nat.mod_eq_of_lt (Nat.lt_trans i.isLt size)
    apply Bool.eq_iff_iff.mpr
    rw [Function.comp_apply, row_matches_exact, exact]
    simp
  rw [same, matching]

/-- The two closures passed to declaration_index by modal_graph.nominal. -/
def declarationLookup (adts : Array A) (aliases : Array B) (adt : A → UInt32)
    (aliasName : B → UInt32) (key : UInt32) :=
  declaration_index (fun i => row_matches adts adt i key)
    (fun i => row_matches aliases aliasName i key) adts.size.toUInt64 aliases.size.toUInt64

theorem emitted_lookup (adts : Array A) (aliases : Array B)
    (adt : A → UInt32) (aliasName : B → UInt32) (key : UInt32) :
    declarationLookup adts aliases adt aliasName key =
      let i := first_match (fun j => row_matches adts adt j key) 0 adts.size.toUInt64
      let j := first_match (fun j => row_matches aliases aliasName j key) 0 aliases.size.toUInt64
      if i != adts.size.toUInt64 then (i, true)
      else (adts.size.toUInt64 + j, j != aliases.size.toUInt64) := by
  rfl

def emittedIndex (result : UInt64 × Bool) : Option Nat :=
  if result.2 then some result.1.toNat else none

/-- Any number of duplicate declarations is allowed. The first nominal
declaration shadows all aliases, regardless of their input positions. -/
theorem lookup_exact (adts : Array A) (aliases : Array B)
    (adt : A → UInt32) (aliasName : B → UInt32) (key : UInt32)
    (fits : adts.size + aliases.size < 2 ^ 64) :
    emittedIndex (declarationLookup adts aliases adt aliasName key) =
      ((matching adts adt key).map Fin.val).orElse fun _ =>
        (matching aliases aliasName key).map (fun i => adts.size + i.val) := by
  have a := row_scan adts adt key (by omega)
  have b := row_scan aliases aliasName key (by omega)
  have al : adts.size.toUInt64.toNat = adts.size := Nat.mod_eq_of_lt (by omega)
  have bl : aliases.size.toUInt64.toNat = aliases.size := Nat.mod_eq_of_lt (by omega)
  rw [emitted_lookup]
  generalize first_match (fun j => row_matches adts adt j key) 0 adts.size.toUInt64 = x at *
  generalize first_match (fun j => row_matches aliases aliasName j key) 0 aliases.size.toUInt64 = y at *
  cases h : matching adts adt key with
  | some i =>
    rw [h] at a
    have hit : x ≠ adts.size.toUInt64 := fun e =>
      Nat.ne_of_lt i.isLt (a.symm.trans ((congrArg UInt64.toNat e).trans al))
    simp [emittedIndex, hit, a]
  | none =>
    rw [h] at a
    have miss : x = adts.size.toUInt64 := UInt64.toNat_inj.mp (a.trans al.symm)
    cases k : matching aliases aliasName key with
    | none =>
      rw [k] at b
      have absent : y = aliases.size.toUInt64 := UInt64.toNat_inj.mp (b.trans bl.symm)
      simp [miss, absent, emittedIndex]
    | some i =>
      rw [k] at b
      have hit : y ≠ aliases.size.toUInt64 := fun e =>
        Nat.ne_of_lt i.isLt (b.symm.trans ((congrArg UInt64.toNat e).trans bl))
      have small : adts.size + i.val < 2^64 := by omega
      simp [miss, hit, emittedIndex, UInt64.toNat_add, al, b, Nat.mod_eq_of_lt small]

/- The AST interner stores symbol i in the UTF-8 byte interval
starts[i]..starts[i+1]. Only allocated symbols require unique spellings.
No total, injective decoding on arbitrary unallocated UInt32s is needed. -/
structure TextTable where
  bytes : ByteArray
  starts : Array UInt64

def TextTable.spell (t : TextTable) (key : UInt32) : Option String := do
  let lo ← t.starts[key.toNat]?
  let hi ← t.starts[key.toNat + 1]?
  guard (lo ≤ hi && hi.toNat ≤ t.bytes.size)
  String.fromUTF8? (t.bytes.extract lo.toNat hi.toNat)

def TextTable.unique (t : TextTable) : Prop :=
  ∀ i j s, t.spell i = some s → t.spell j = some s → i = j

theorem matching_spelling {t : TextTable} (valid : t.unique)
    {key : UInt32} {name : String} (query : t.spell key = some name)
    (rows : Array A) (column : A → UInt32)
    {n : Nat} (names : Fin n → String) (count : rows.size = n)
    (fields : ∀ i : Fin rows.size, t.spell (column rows[i]) = some (names (i.cast count))) :
    (matching rows column key).map Fin.val =
      ((List.finRange n).find? fun i => names i == name).map Fin.val := by
  subst n
  have same : (fun i : Fin rows.size => column rows[i] == key) = fun i => names i == name := by
    funext i
    apply Bool.eq_iff_iff.mpr
    rw [beq_iff_eq, beq_iff_eq]
    constructor
    · intro e
      exact Option.some.inj ((fields i).symm.trans (e ▸ query : t.spell (column rows[i]) = some name))
    · intro e
      exact valid _ _ _ (fields i) (by simpa [e] using query)
  rw [matching, same]

theorem module_indices (u : Module) :
    adtIndices u.declarations ++ aliasIndices u.declarations =
      (List.finRange u.adts.length).map (Fin.castAdd u.aliases.length) ++
      (List.finRange u.aliases.length).map (Fin.natAdd u.adts.length) := by
  unfold adtIndices aliasIndices
  have split (m n : Nat) :
      List.finRange (m + n) = (List.finRange m).map (Fin.castAdd n) ++
        (List.finRange n).map (Fin.natAdd m) := by
    apply List.ext_getElem
    · simp
    · intro i hi hj
      by_cases left : i < m
      · rw [List.getElem_append_left (by simpa using left)]
        simp
      · rw [List.getElem_append_right (by simpa using Nat.le_of_not_lt left)]
        simp [Fin.ext_iff]
        omega
  rw [split]
  have keep {α : Type} (xs : List α) : xs.filter (fun _ => true) = xs := by
    induction xs <;> simp_all
  have skip {α : Type} (xs : List α) : xs.filter (fun _ => false) = [] := by
    induction xs <;> simp_all
  simp [List.filter_map, Function.comp_def, Declaration.isAlias, Module.declarations, keep, skip]

def Input.position {n : Nat} : Input n → Option Nat
  | .literal _ => none
  | .ref i => some i.val

theorem nominal_position (u : Module) (name : String) (ordinary : name ≠ "Capsule") :
    (nominal u.declarations name).position =
      (((List.finRange u.adts.length).find? fun i => (u.adts.get i).name == name).map Fin.val).orElse
        fun _ => ((List.finRange u.aliases.length).find? fun i => (u.aliases.get i).name == name).map
          (fun i => u.adts.length + i.val) := by
  simp [nominal, ordinary, module_indices, List.find?_append, List.find?_map, Function.comp_def,
    Module.declarations]
  cases (List.finRange u.adts.length).find? (fun i => (u.adts.get i).name == name) <;>
    cases (List.finRange u.aliases.length).find? (fun i => (u.aliases.get i).name == name) <;> rfl

/-- Exact correspondence of the extracted production lookup with the
source graph's declaration ordinals. Includes misses, shadowing by
aggregates and the entire alias offset, without assuming unique rows. -/
theorem lookup_nominal (u : Module) {t : TextTable} (valid : t.unique)
    {key : UInt32} {name : String} (query : t.spell key = some name)
    (ordinary : name ≠ "Capsule")
    (adts : Array A) (aliases : Array B) (adt : A → UInt32) (aliasName : B → UInt32)
    (fits : adts.size + aliases.size < 2 ^ 64)
    (ac : adts.size = u.adts.length) (bc : aliases.size = u.aliases.length)
    (an : ∀ i : Fin adts.size, t.spell (adt adts[i]) = some (u.adts.get (i.cast ac)).name)
    (bn : ∀ i : Fin aliases.size, t.spell (aliasName aliases[i]) =
      some (u.aliases.get (i.cast bc)).name) :
    emittedIndex (declarationLookup adts aliases adt aliasName key) =
      (nominal u.declarations name).position := by
  rw [lookup_exact _ _ _ _ _ fits, nominal_position _ _ ordinary,
    matching_spelling valid query adts adt (fun i => (u.adts.get i).name) ac an]
  have aliasesEq :=
    matching_spelling valid query aliases aliasName (fun i => (u.aliases.get i).name) bc bn
  have shifted := congrArg (Option.map (u.adts.length + ·)) aliasesEq
  simp only [Option.map_map, Function.comp_def] at shifted
  simp only [ac, shifted]

variable {I F : Type}

/-- The projection supplied to free_function by function_row. -/
def functionLookup (order : Array UInt32) (items : Array I) (functions : Array F)
    (kind : I → UInt8) (node : I → UInt32) (name : F → UInt32) (key absent : UInt32) :=
  free_function (fun i => function_entry order items functions kind node name i key absent)
    order.size.toUInt64 absent

theorem emitted_free_function (order : Array UInt32) (items : Array I) (functions : Array F)
    (kind : I → UInt8) (node : I → UInt32) (name : F → UInt32) (key absent : UInt32) :
    functionLookup order items functions kind node name key absent =
      let probe := fun i => function_entry order items functions kind node name i key absent
      probe (first_match (fun i => probe i != absent) 0 order.size.toUInt64) := by rfl

/-- The parser's top-level function item tag. -/
def functionItem : UInt8 := 2

def topEntry (order : Array UInt32) (items : Array I) (functions : Array F)
    (kind : I → UInt8) (node : I → UInt32) (name : F → UInt32) (key : UInt32)
    (i : Nat) : Option UInt32 := do
  let id ← order[i]?
  let item ← items[id.toNat]?
  guard (kind item == functionItem)
  let f ← functions[(node item).toNat]?
  guard (name f == key)
  return node item

theorem function_entry_exact (order : Array UInt32) (items : Array I) (functions : Array F)
    (kind : I → UInt8) (node : I → UInt32) (name : F → UInt32) (key absent : UInt32)
    (i : UInt64) :
    function_entry order items functions kind node name i key absent =
      (topEntry order items functions kind node name key i.toNat).getD absent := by
  simp [function_entry, row_matches, topEntry, Id.run, functionItem, pure, guard]
  have wide (id : UInt32) : (UInt64.ofInt ↑id.toNat).toNat = id.toNat := by
    have small := id.toNat_lt
    simp [UInt64.ofInt]
    omega
  simp only [wide]
  cases order[i.toNat]? with
  | none => rfl
  | some id =>
    simp
    cases items[id.toNat]? with
    | none => rfl
    | some item =>
      by_cases k : kind item = functionItem <;> unfold functionItem at k
      · simp [k]
        cases functions[(node item).toNat]? <;> simp
        split <;> simp_all [failure]
      · simp [k, failure]

theorem top_entry_iff (order : Array UInt32) (items : Array I) (functions : Array F)
    (kind : I → UInt8) (node : I → UInt32) (name : F → UInt32) (key result : UInt32) (i : Nat) :
    topEntry order items functions kind node name key i = some result ↔
      ∃ id item f, order[i]? = some id ∧ items[id.toNat]? = some item ∧
        kind item = functionItem ∧ result = node item ∧
        functions[result.toNat]? = some f ∧ name f = key := by
  simp [topEntry, Option.bind_eq_some_iff, guard, pure, failure]
  grind

private theorem first_bounded (n : Nat) (small : n < 2 ^ 64) (probe : UInt64 → Bool)
    (test : Nat → Bool) (exact : ∀ i, i < n → probe i.toUInt64 = test i) :
    (first_match probe 0 n.toUInt64).toNat = ((List.range' 0 n).find? test).getD n := by
  have fit : n.toUInt64.toNat = n := Nat.mod_eq_of_lt small
  rw [first_match_exact _ _ _ (by simpa only [fit, UInt64.toNat_zero, Nat.zero_add] using small),
    fit, UInt64.toNat_zero, Nat.zero_add]
  congr 1
  have pointwise (xs : List Nat) (within : ∀ i ∈ xs, i < n) :
      (xs.find? fun i => probe i.toUInt64) = xs.find? test := by
    induction xs with
    | nil => rfl
    | cons x xs ih =>
      simp only [List.find?_cons, exact x (within _ (by simp)), ih (by grind)]
  apply pointwise
  intro i h
  simpa using h

/-- The extracted scan only resolves a function listed as a top-level
item. The ordinal is the *first* matching item position, independently
of the order in which functions and methods were placed in the arena.
Missing or malformed rows cannot supply a spurious function id. -/
theorem free_function_exact (order : Array UInt32) (items : Array I) (functions : Array F)
    (kind : I → UInt8) (node : I → UInt32) (name : F → UInt32) (key absent : UInt32)
    (small : order.size < 2 ^ 64) (sentinel : functions.size ≤ absent.toNat) :
    functionLookup order items functions kind node name key absent =
      let entry := topEntry order items functions kind node name key
      (((List.range' 0 order.size).find? fun i => (entry i).isSome).bind entry).getD absent := by
  let entry := topEntry order items functions kind node name key
  let probe := fun i => function_entry order items functions kind node name i key absent
  have hit (i : Nat) (hi : i < order.size) :
      (probe i.toUInt64 != absent) = (entry i).isSome := by
    have exact : i.toUInt64.toNat = i := Nat.mod_eq_of_lt (Nat.lt_trans hi small)
    simp only [probe, function_entry_exact, exact, entry]
    cases e : topEntry order items functions kind node name key i with
    | none => simp
    | some found =>
      obtain ⟨_, _, _, _, _, _, _, row, _⟩ := (top_entry_iff _ _ _ _ _ _ _ _ _).mp e
      obtain ⟨lt, _⟩ := Array.getElem?_eq_some_iff.mp row
      have diff : found ≠ absent := by rintro rfl; omega
      simp [diff]
  have ordinal := first_bounded _ small (fun i => probe i != absent)
    (fun i => (entry i).isSome) hit
  rw [emitted_free_function]
  change probe _ =
    (((List.range' 0 order.size).find? fun i => (entry i).isSome).bind entry).getD absent
  unfold probe
  rw [function_entry_exact, ordinal]
  cases (List.range' 0 order.size).find? fun i => (entry i).isSome with
  | none => simp [topEntry]
  | some i => rfl

/-- The lookup is used after lexical lookup has excluded a local binding.
For any first matching item, read the actual selected function row and
compare its parameter and result types with an arbitrary expected contract. -/
theorem free_signature (order : Array UInt32) (items : Array I) (functions : Array F)
    (kind : I → UInt8) (node : I → UInt32) (name params result : F → UInt32)
    (r : SignatureArena) (key base : UInt32)
    (small : order.size < 2 ^ 64) (sentinel : functions.size ≤ r.absent.toNat)
    (stored : ∀ id : UInt32, ∀ f, functions[id.toNat]? = some f →
      r.fnParams id = params f ∧ r.fnResult id = result f)
    {index : UInt32}
    (hit : let entry := topEntry order items functions kind node name key
           ((List.range' 0 order.size).find? fun i => (entry i).isSome).bind entry = some index)
    {n k : Nat} (ds : Declarations n) (ok : accepted ds k) (expected : PackedSignature) :
    let selected := functionLookup order items functions kind node name key r.absent
    let value : Callable := ⟨r.absent, selected, base, 0⟩
    ∃ f, functions[index.toNat]? = some f ∧ name f = key ∧
      (let provided : PackedSignature := ⟨params f, result f, 0, false⟩
       r.selected value = some provided ∧
       (r.compare ds (sourceRun ds k) provided expected ↔
          r.count provided = r.count expected ∧
          (r.ty provided.result).erased = (r.ty expected.result).erased ∧
          (∀ a, actualOrigin ds (r.ty provided.result) provided.inferred a →
            actualOrigin ds (r.ty expected.result) expected.inferred a) ∧
          ∀ i < r.count expected,
            (r.parameter provided i).erased = (r.parameter expected i).erased ∧
            ∀ a, typeOrigin ds [] (r.parameter expected i) (restriction a) →
              typeOrigin ds [] (r.parameter provided i) (restriction a))) := by
  dsimp only at hit ⊢
  rw [free_function_exact _ _ _ _ _ _ _ _ small sentinel]
  dsimp only
  rw [hit]
  obtain ⟨i, _, entry⟩ := Option.bind_eq_some_iff.mp hit
  obtain ⟨_, _, f, _, _, _, _, row, keyEq⟩ := (top_entry_iff _ _ _ _ _ _ _ _ _).mp entry
  obtain ⟨paramEq, resultEq⟩ := stored _ _ row
  obtain ⟨lt, _⟩ := Array.getElem?_eq_some_iff.mp row
  have present : index ≠ r.absent := by intro h; rw [h] at lt; omega
  refine ⟨f, row, keyEq, ?_, packed_signature r ds ok _ _⟩
  simp [signature_selection, SignatureArena.lookup, present, paramEq, resultEq]

/-- The parser rows themselves are included in the same extraction.
The equalities below test the actual array reads and field selection
without specifying an arbitrary getter for either declaration kind. -/
theorem adt_hit_exact (rows : Array AdtNode) (i : UInt64) (key : UInt32) :
    adt_hit rows i key = row_matches rows AdtNode.name i key := by
  simp [adt_hit, row_matches, Id.run, pure]
  cases rows[i.toNat]? <;> rfl

theorem alias_hit_exact (rows : Array TypeAliasNode) (i : UInt64) (key : UInt32) :
    alias_hit rows i key = row_matches rows TypeAliasNode.name i key := by
  simp [alias_hit, row_matches, Id.run, pure]
  cases rows[i.toNat]? <;> rfl

theorem item_entry_exact (order : Array UInt32) (items : Array ItemNode)
    (functions : Array FnNode) (i : UInt64) (key absent : UInt32) :
    top_level_entry order items functions i key absent =
      function_entry order items functions ItemNode.kind ItemNode.node FnNode.name i key absent := by
  simp [top_level_entry, function_entry, row_matches, Id.run, pure]
  cases order[i.toNat]? with
  | none => rfl
  | some id =>
    cases e : items[(UInt64.ofInt id.toNat).toNat]? with
    | none => simp [e]
    | some item =>
      cases row : functions[(UInt64.ofInt item.node.toNat).toNat]? <;> simp [e, row]

theorem local_hit_project (rows : Array Local) (i : UInt64) (key : UInt32) :
    local_hit rows i key = row_matches rows Local.name i key := by
  simp [local_hit, row_matches, Id.run, pure]
  cases rows[i.toNat]? <;> rfl

/-- Match a direct bounded table scan to the specified forward search. -/
theorem direct_table_scan (step : UInt64 → TableCursor → TableCursor) (hit : UInt64 → Bool)
    (zero : ∀ i, step 0 ⟨i⟩ = ⟨i⟩)
    (next : ∀ n i, n ≠ 0 → step n ⟨i⟩ =
      if hit i then ⟨i⟩ else step (n - 1) ⟨i + 1⟩)
    (n i : UInt64) :
    (step n ⟨i⟩).position = first_match hit i n := by
  rw [first_match]
  by_cases empty : n = 0
  · subst n; simp [zero, Id.run, pure, bind]
  have pos : 0 < n.toNat := Nat.pos_of_ne_zero fun h => empty (UInt64.toNat_inj.mp h)
  have sub : (n - 1).toNat = n.toNat - 1 :=
    UInt64.toNat_sub_of_le n 1 (UInt64.le_iff_toNat_le.mpr pos)
  have rest := direct_table_scan step hit zero next (n - 1) (i + 1)
  rw [next _ _ empty]
  cases test : hit i <;> simp [Id.run, pure, bind, empty, test, rest]
termination_by n.toNat
decreasing_by omega

theorem adt_scan_exact (rows : Array AdtNode) (key : UInt32)
    (n i : UInt64) :
    (adt_scan rows key n ⟨i⟩).position =
      first_match (fun i => adt_hit rows i key) i n := by
  apply direct_table_scan
  · intro k; rw [adt_scan]; simp [Id.run, pure, bind]
  · intro count pos ne
    rw [adt_scan]
    cases h : (fun i => adt_hit rows i key) pos <;>
      simp [adt_probe, Id.run, pure, bind, ne, h]

theorem alias_scan_exact (rows : Array TypeAliasNode) (key : UInt32)
    (n i : UInt64) :
    (alias_scan rows key n ⟨i⟩).position =
      first_match (fun i => alias_hit rows i key) i n := by
  apply direct_table_scan
  · intro k; rw [alias_scan]; simp [Id.run, pure, bind]
  · intro count pos ne
    rw [alias_scan]
    cases h : (fun i => alias_hit rows i key) pos <;>
      simp [alias_probe, Id.run, pure, bind, ne, h]

theorem item_scan_exact (order : Array UInt32) (items : Array ItemNode) (functions : Array FnNode) (key absent : UInt32)
    (n i : UInt64) :
    (item_scan order items functions key absent n ⟨i⟩).position =
      first_match (fun i => top_level_entry order items functions i key absent != absent) i n := by
  apply direct_table_scan
  · intro k; rw [item_scan]; simp [Id.run, pure, bind]
  · intro count pos ne
    rw [item_scan]
    cases h : (fun i => top_level_entry order items functions i key absent != absent) pos <;>
      simp [item_probe, Id.run, pure, bind, ne, h]

theorem nominal_row_exact (adts : Array AdtNode) (aliases : Array TypeAliasNode) (key : UInt32) :
    nominal_row adts aliases key =
      declaration_index (fun i => adt_hit adts i key) (fun i => alias_hit aliases i key)
        adts.size.toUInt64 aliases.size.toUInt64 := by
  simp [nominal_row, declaration_index, Id.run, pure, adt_scan_exact, alias_scan_exact]

theorem function_row_exact (order : Array UInt32) (items : Array ItemNode)
    (functions : Array FnNode) (key absent : UInt32) :
    function_row order items functions key absent =
      free_function (fun i => top_level_entry order items functions i key absent)
        order.size.toUInt64 absent := by
  simp [function_row, free_function, Id.run, pure, item_scan_exact]
  rfl

theorem typed_nominal (u : Module) {t : TextTable} (valid : t.unique)
    {key : UInt32} {name : String} (query : t.spell key = some name)
    (ordinary : name ≠ "Capsule")
    (adts : Array AdtNode) (aliases : Array TypeAliasNode)
    (fits : adts.size + aliases.size < 2 ^ 64)
    (ac : adts.size = u.adts.length) (bc : aliases.size = u.aliases.length)
    (an : ∀ i : Fin adts.size, t.spell adts[i].name = some (u.adts.get (i.cast ac)).name)
    (bn : ∀ i : Fin aliases.size, t.spell aliases[i].name = some (u.aliases.get (i.cast bc)).name) :
    emittedIndex (nominal_row adts aliases key) =
      (nominal u.declarations name).position := by
  rw [nominal_row_exact]
  simp only [adt_hit_exact, alias_hit_exact]
  exact lookup_nominal u valid query ordinary adts aliases AdtNode.name TypeAliasNode.name
    fits ac bc an bn

private theorem getter_index (id : UInt32) : (UInt64.ofInt ↑id.toNat).toNat = id.toNat := by
  have small := id.toNat_lt
  simp [UInt64.ofInt]
  omega

theorem function_signature_exact (rows : Array FnNode) (id absent : UInt32) :
    function_signature rows id absent =
      ((rows[id.toNat]?).map (fun f => (f.params, f.result))).getD (absent, absent) := by
  simp [function_signature, Id.run, pure, getter_index]
  cases rows[id.toNat]? <;> rfl

theorem signature_argument_exact (rows : Array ParamNode) (id absent : UInt32) :
    signature_argument rows id absent =
      ((rows[id.toNat]?).map ParamNode.ty).getD absent := by
  simp [signature_argument, Id.run, pure, getter_index]
  cases rows[id.toNat]? <;> rfl

def storedArena (r : SignatureArena) (functions : Array FnNode) (params : Array ParamNode) :
    SignatureArena :=
  { r with
    fnParams := fun id => (function_signature functions id r.absent).1
    fnResult := fun id => (function_signature functions id r.absent).2
    paramType := fun id => signature_argument params id r.absent }

theorem stored_argument (r : SignatureArena) (functions : Array FnNode) (params : Array ParamNode)
    (f : FnNode) (i : Nat)
    (within : i < r.count ⟨f.params, f.result, 0, false⟩) :
    let arena := storedArena r functions params
    let first := ((r.lists f.params).getD ⟨0, 0⟩).first.toNat
    let index := r.pool (first + i)
    arena.argument ⟨f.params, f.result, 0, false⟩ i =
      r.ty ((params[index.toNat]?).map ParamNode.ty |>.getD r.absent) := by
  dsimp only
  rw [parameter_decode (storedArena r functions params) _ _ within]
  simp [storedArena, SignatureArena.parameter, signature_argument_exact]

theorem typed_signature (order : Array UInt32) (items : Array ItemNode)
    (functions : Array FnNode) (params : Array ParamNode)
    (r : SignatureArena) (key base : UInt32)
    (small : order.size < 2 ^ 64) (sentinel : functions.size ≤ r.absent.toNat)
    {index : UInt32}
    (hit : let entry := topEntry order items functions ItemNode.kind ItemNode.node FnNode.name key
           ((List.range' 0 order.size).find? fun i => (entry i).isSome).bind entry = some index)
    {n k : Nat} (ds : Declarations n) (ok : accepted ds k) (expected : PackedSignature) :
    let arena := storedArena r functions params
    let selected := function_row order items functions key r.absent
    let value : Callable := ⟨r.absent, selected, base, 0⟩
    ∃ f, functions[index.toNat]? = some f ∧ f.name = key ∧
      (let provided : PackedSignature := ⟨f.params, f.result, 0, false⟩
       arena.selected value = some provided ∧
       (arena.compare ds (sourceRun ds k) provided expected ↔
          arena.count provided = arena.count expected ∧
          (arena.ty provided.result).erased = (arena.ty expected.result).erased ∧
          (∀ a, actualOrigin ds (arena.ty provided.result) provided.inferred a →
            actualOrigin ds (arena.ty expected.result) expected.inferred a) ∧
          ∀ i < arena.count expected,
            (arena.parameter provided i).erased = (arena.parameter expected i).erased ∧
            ∀ a, typeOrigin ds [] (arena.parameter expected i) (restriction a) →
              typeOrigin ds [] (arena.parameter provided i) (restriction a))) := by
  rw [function_row_exact]
  simp only [item_entry_exact]
  apply free_signature order items functions ItemNode.kind ItemNode.node FnNode.name FnNode.params
    FnNode.result (storedArena r functions params) key base small sentinel _ hit ds ok expected
  intro id f row
  simp [storedArena, function_signature_exact, row]

theorem emitted_last (hit : UInt64 → Bool) (n : UInt64) :
    last_match hit n =
      let distance := first_match (fun i => hit (n - 1 - i)) 0 n
      if distance == n then n else n - 1 - distance := by rfl

private theorem reverse_index (n i : UInt64) (within : i.toNat < n.toNat) :
    (n - 1 - i).toNat = n.toNat - 1 - i.toNat := by
  have sub : (n - 1).toNat = n.toNat - 1 :=
    UInt64.toNat_sub_of_le n 1 (UInt64.le_iff_toNat_le.mpr (by change 1 ≤ n.toNat; omega))
  rw [UInt64.toNat_sub_of_le (n - 1) i (UInt64.le_iff_toNat_le.mpr (by omega)), sub]

theorem last_match_exact (hit : UInt64 → Bool) (n : UInt64) :
    let index := last_match hit n
    (index = n ∧ ∀ i : UInt64, i.toNat < n.toNat → hit i = false) ∨
    (index.toNat < n.toNat ∧ hit index = true ∧
      ∀ i : UInt64, index.toNat < i.toNat → i.toNat < n.toNat → hit i = false) := by
  let scan := fun i : UInt64 => hit (n - 1 - i)
  have spec := first_match_exact scan 0 n (by simpa using n.toNat_lt)
  simp only [UInt64.toNat_zero, Nat.zero_add] at spec
  rw [emitted_last]
  change (let d := first_match scan 0 n
          let index := if d == n then n else n - 1 - d
          (index = n ∧ ∀ i : UInt64, i.toNat < n.toNat → hit i = false) ∨
          (index.toNat < n.toNat ∧ hit index = true ∧
            ∀ i : UInt64, index.toNat < i.toNat → i.toNat < n.toNat → hit i = false))
  generalize first_match scan 0 n = d at *
  have reflect (i : UInt64) (hi : i.toNat < n.toNat) :
      scan (n.toNat - 1 - i.toNat).toUInt64 = hit i := by
    have fit : (n.toNat - 1 - i.toNat).toUInt64.toNat = n.toNat - 1 - i.toNat :=
      Nat.mod_eq_of_lt (by have := n.toNat_lt; omega)
    unfold scan
    congr 1
    apply UInt64.toNat_inj.mp
    rw [reverse_index _ _ (by omega)]
    omega
  cases found : (List.range' 0 n.toNat).find? (fun i => scan i.toUInt64) with
  | none =>
    rw [found] at spec
    have miss : d = n := UInt64.toNat_inj.mp spec
    left
    refine ⟨by simp [miss], fun i hi => ?_⟩
    rw [← reflect i hi]
    exact Bool.eq_false_iff.mpr (List.find?_eq_none.mp found _ (by simp; omega))
  | some j =>
    rw [found] at spec
    obtain ⟨test, k, bound, value, earlier⟩ := List.find?_eq_some_iff_getElem.mp found
    simp at bound value earlier
    have dval : d.toNat = j := spec
    have within : d.toNat < n.toNat := by omega
    have diff : d ≠ n := by rintro rfl; omega
    right
    simp only [beq_iff_eq, diff, ite_false, reverse_index n d within]
    refine ⟨by omega, ?_, fun i later valid => ?_⟩
    · simpa [scan, ← dval] using test
    · rw [← reflect i valid]
      exact earlier _ (by omega)

theorem local_scan_cursor (rows : Array Local) (key : UInt32) (n : UInt64) :
    let bound := (local_scan rows key n ⟨n⟩).position
    (bound = 0 ∧ ∀ i : UInt64, i.toNat < n.toNat → local_hit rows i key = false) ∨
    (bound ≠ 0 ∧ (bound - 1).toNat < n.toNat ∧ local_hit rows (bound - 1) key = true ∧
      ∀ i : UInt64, (bound - 1).toNat < i.toNat → i.toNat < n.toNat →
        local_hit rows i key = false) := by
  rw [local_scan]
  by_cases zero : n = 0
  · subst n
    simp [Id.run, pure, bind]
  have pos : 0 < n.toNat := Nat.pos_of_ne_zero fun h => zero (UInt64.toNat_inj.mp h)
  have sub : (n - 1).toNat = n.toNat - 1 :=
    UInt64.toNat_sub_of_le n 1 (UInt64.le_iff_toNat_le.mpr pos)
  cases hit : local_hit rows (n - 1) key
  · have extend (i : UInt64) (valid : i.toNat < n.toNat) :
        i.toNat < (n - 1).toNat ∨ local_hit rows i key = false := by
      by_cases atLast : i.toNat = (n - 1).toNat
      · right
        exact (UInt64.toNat_inj.mp atLast).symm ▸ hit
      · left; omega
    simp [local_probe, hit, Id.run, pure, bind, zero]
    rcases local_scan_cursor rows key (n - 1) with ⟨empty, all⟩ | ⟨nonempty, inside, chosen, later⟩
    · exact .inl ⟨empty, fun i valid => (extend i valid).elim (all i) id⟩
    · exact .inr ⟨nonempty, by omega, chosen,
        fun i high valid => (extend i valid).elim (later i high) id⟩
  · simp [local_probe, hit, Id.run, pure, bind, zero]
    exact ⟨by omega, fun _ _ _ => by omega⟩
termination_by n.toNat
decreasing_by omega

theorem local_row_spec (rows : Array Local) (key : UInt32) :
    let n := rows.size.toUInt64
    let index := local_row rows key
    (index = n ∧ ∀ i : UInt64, i.toNat < n.toNat → local_hit rows i key = false) ∨
    (index.toNat < n.toNat ∧ local_hit rows index key = true ∧
      ∀ i : UInt64, index.toNat < i.toNat → i.toNat < n.toNat → local_hit rows i key = false) := by
  rcases local_scan_cursor rows key rows.size.toUInt64 with ⟨miss, no⟩ | ⟨there, hit⟩
  · left
    exact ⟨by simp [local_row, Id.run, pure, miss], no⟩
  · right
    simpa [local_row, Id.run, pure, there] using hit

theorem local_row_exact (rows : Array Local) (key : UInt32) :
    local_row rows key = last_match (fun i => local_hit rows i key) rows.size.toUInt64 := by
  rcases local_row_spec rows key with ⟨empty, absent⟩ | ⟨inside, chosen, later⟩ <;>
    rcases last_match_exact (fun i => local_hit rows i key) rows.size.toUInt64 with
      ⟨miss, no⟩ | ⟨hit, found, last⟩
  · exact empty.trans miss.symm
  · exact False.elim (Bool.false_ne_true ((absent _ hit).symm.trans found))
  · exact False.elim (Bool.false_ne_true ((no _ inside).symm.trans chosen))
  · apply UInt64.toNat_inj.mp
    apply Nat.le_antisymm
    · exact Nat.le_of_not_gt fun h => Bool.false_ne_true ((last _ h inside).symm.trans chosen)
    · exact Nat.le_of_not_gt fun h => Bool.false_ne_true ((later _ h hit).symm.trans found)

def lexicalIndex (rows : Array Local) (key : UInt32) : UInt64 :=
  local_row rows key

theorem local_hit_exact (rows : Array Local) (i : UInt64) (key : UInt32) (inside : i.toNat < rows.size) :
    local_hit rows i key = true ↔ rows[i.toNat].name = key := by
  rw [local_hit_project]
  rw [row_matches_exact, Array.getElem?_eq_getElem inside]
  simp

/-- A missing result means *no* local binds this name. A hit selects
the innermost binding, including when earlier bindings share the key. -/
theorem innermost (rows : Array Local) (key : UInt32) (small : rows.size < 2 ^ 64) :
    let index := lexicalIndex rows key
    (index.toNat = rows.size ∧ ∀ i : Fin rows.size, rows[i].name ≠ key) ∨
    (∃ h : index.toNat < rows.size, rows[index.toNat].name = key ∧
      ∀ i : Fin rows.size, index.toNat < i.val → rows[i].name ≠ key) := by
  have n : rows.size.toUInt64.toNat = rows.size := Nat.mod_eq_of_lt small
  have lift (i : Fin rows.size) : i.val.toUInt64.toNat = i.val :=
    Nat.mod_eq_of_lt (Nat.lt_trans i.isLt small)
  have found (i : Fin rows.size) :
      local_hit rows i.val.toUInt64 key = true ↔ rows[i].name = key := by
    rw [local_hit_exact _ _ _ (by rw [lift]; exact i.isLt)]
    simp [lift]
  have spec := last_match_exact (fun i => local_hit rows i key) rows.size.toUInt64
  dsimp only [lexicalIndex]
  rw [local_row_exact]
  rcases spec with ⟨miss, all⟩ | ⟨within, chosen, later⟩
  · left
    refine ⟨by rw [miss, n], fun i eq => ?_⟩
    have no := all i.val.toUInt64 (by rw [lift, n]; exact i.isLt)
    exact Bool.false_ne_true (no.symm.trans ((found i).mpr eq))
  · right
    rw [n] at within
    refine ⟨within, (local_hit_exact _ _ _ within).mp chosen, fun i hi eq => ?_⟩
    have no := later i.val.toUInt64 (by rw [lift]; exact hi) (by rw [lift, n]; exact i.isLt)
    exact Bool.false_ne_true (no.symm.trans ((found i).mpr eq))

theorem may_resolve_free (rows : Array Local) (key : UInt32) (small : rows.size < 2 ^ 64) :
    lexicalIndex rows key = rows.size.toUInt64 ↔ ∀ i : Fin rows.size, rows[i].name ≠ key := by
  rw [← UInt64.toNat_inj, show rows.size.toUInt64.toNat = rows.size from Nat.mod_eq_of_lt small]
  rcases innermost rows key small with ⟨miss, all⟩ | ⟨within, chosen, _⟩
  · exact iff_of_true miss all
  · exact iff_of_false (Nat.ne_of_lt within) (fun h => h ⟨_, within⟩ chosen)

end Vesper.ModalCorrespondence
