namespace Vesper.ModalCorrespondence.GraphRun
noncomputable section

theorem graph_word (graph : Array UInt64) (i : UInt64) :
    u64_at graph i = graph[i.toNat]?.getD 0 := by
  simp [u64_at, Id.run, pure]
  cases graph[i.toNat]? <;> rfl

theorem region_class (name : String) :
    region_handle_name name = true ↔
      name ∈ regionHandles := by
  simp [regionHandles, region_handle_name, region_storage_name, Id.run, pure]
  grind

theorem scalar_class (name : String) :
    is_scalar_text name = true ↔
      name ∈ scalarTypes := by
  simp [scalarTypes, is_scalar_text, Id.run, pure]
  grind

variable (adts : Array AdtNode) (aliases : Array TypeAliasNode) (missing capsule : UInt32)
  (spell : UInt32 → String) (graph : Array UInt64) (key : UInt32)

/- A graph without the appended tables is scanned. A graph with them is read, and
the answer is the scan's when the nominal table holds the first rows. -/
theorem nominal_value
    (tables : indexed adts aliases graph = true → NameIndex.FirstRow adts aliases graph key) :
    Vesper.nominal adts aliases missing capsule spell graph key =
      if key = missing then layout.external
      else if key = capsule then layout.owned
      else match emittedIndex (nominal_row adts aliases key) with
        | some i => graph[i]?.getD 0
        | none => builtin (spell key) := by
  obtain ⟨i, hit, row⟩ : ∃ i hit, nominal_row adts aliases key = (i, hit) := ⟨_, _, rfl⟩
  by_cases absent : key = missing
  · simp [Vesper.nominal, absent, Id.run, pure]
    rfl
  by_cases owned : key = capsule
  · simp [Vesper.nominal, owned, Id.run, pure]
    rfl
  have selected : (if indexed adts aliases graph then
      (table_row adts aliases graph 1 key,
        table_row adts aliases graph 1 key != NameIndex.noRow)
      else nominal_row adts aliases key).2 = hit ∧
      (hit = true → (if indexed adts aliases graph then
        (table_row adts aliases graph 1 key,
          table_row adts aliases graph 1 key != NameIndex.noRow)
        else nominal_row adts aliases key).1 = i) := by
    cases built : indexed adts aliases graph with
    | false => simp [row]
    | true =>
      have held := tables built
      have read := held.read
      have live := held.live
      rw [row] at read live
      cases hit with
      | false => simp [read]
      | true => simp [read, live rfl]
  cases built : indexed adts aliases graph <;> cases hit <;>
    simp [built, row] at selected <;>
    simp [Vesper.nominal, absent, owned, built, selected, Id.run, pure, row,
      emittedIndex, apply_name, graph_word, builtin, pinnedHandles, region_class, scalar_class]
  repeat' first | rfl | split
  all_goals grind

variable (u : Module) (names : Symbols u.declarations)
  (g : Table (u.adts.length + u.aliases.length))

structure NominalTables where
  adts : Array AdtNode
  aliases : Array TypeAliasNode
  graph : Array UInt64

variable (r : NominalTables)

structure Matches : Prop where
  fits : r.adts.size + r.aliases.size < 2 ^ 64
  ac : r.adts.size = u.adts.length
  bc : r.aliases.size = u.aliases.length
  an : ∀ i : Fin r.adts.size, names.spell r.adts[i].name = (u.adts.get (i.cast ac)).name
  bn : ∀ i : Fin r.aliases.size, names.spell r.aliases[i].name = (u.aliases.get (i.cast bc)).name
  values : ∀ i : Fin (u.adts.length + u.aliases.length), r.graph[i.val]? = some (g i)
  lookup : ∀ key, indexed r.adts r.aliases r.graph = true →
    NameIndex.FirstRow r.adts r.aliases r.graph key

/- The graph `check_modal` hands to the lookups is the one `index_names` leaves:
one word per declaration, then the tables. It satisfies `Matches` whenever the
word-per-declaration graph does, so the `lookup` field holds of what runs. -/
theorem indexed_matches (h : Matches u names g r) (declared function_names : Array UInt32)
    (lists : Array ListRef) (pool spelled_names : Array UInt32) (variants : Array VariantNode)
    (missing : UInt32) (count : UInt64)
    (size : r.graph.size = r.adts.size + r.aliases.size)
    (ids : r.adts.size ≤ 2^32) (others : r.aliases.size ≤ 2^32)
    (fits : r.graph.size + 3*count.toNat < 2^64)
    (adtNamed : ∀ a ∈ r.adts, NameIndex.nameWord a.name < count)
    (aliasNamed : ∀ a ∈ r.aliases, NameIndex.nameWord a.name < count) :
    ∃ out cost, (∀ fuel, «index_names$fuel» (m := Option) (fuel + cost) r.adts r.aliases variants lists
        pool missing count declared function_names spelled_names r.graph = some ((), out)) ∧
      Matches u names g { r with graph := out } := by
  obtain ⟨out, cost, run, kept, first⟩ := NameIndex.index_first_row r.adts r.aliases declared
    function_names lists pool spelled_names variants missing count r.graph size ids others fits
    adtNamed aliasNamed
  refine ⟨out, cost, run, h.fits, h.ac, h.bc, h.an, h.bn, fun i => ?_, fun key _ => first key⟩
  have inside : i.val < r.graph.size := by
    have := i.isLt
    rw [size, h.ac, h.bc]
    exact this
  exact (kept _ inside).trans (h.values i)

private theorem graph_matching {A : Type} (input : Array A) (column : A → UInt32)
    {n : Nat} (read : Fin n → String) (count : input.size = n)
    (fields : ∀ i : Fin input.size, names.spell (column input[i]) = read (i.cast count)) :
    (matching input column key).map Fin.val =
      ((List.finRange n).find? fun i => read i == names.spell key).map Fin.val := by
  subst n
  have same : (fun i : Fin input.size => column input[i] == key) =
      fun i => read i == names.spell key := by
    funext i
    apply Bool.eq_iff_iff.mpr
    have sameName : names.spell (column input[i]) = read i := fields i
    rw [beq_iff_eq, beq_iff_eq, ← sameName, names.intern]
  rw [matching, same]

theorem graph_position (h : Matches u names g r) (ordinary : names.spell key ≠ "Capsule") :
    emittedIndex (nominal_row r.adts r.aliases key) =
      (nominal u.declarations (names.spell key)).position := by
  rw [nominal_row_exact]
  simp only [adt_hit_exact, alias_hit_exact]
  change emittedIndex (declarationLookup r.adts r.aliases AdtNode.name TypeAliasNode.name key) = _
  rw [lookup_exact _ _ _ _ _ h.fits, nominal_position _ _ ordinary,
    graph_matching key u names r.adts AdtNode.name (fun i => (u.adts.get i).name) h.ac h.an]
  have later := graph_matching key u names r.aliases TypeAliasNode.name
    (fun i => (u.aliases.get i).name) h.bc h.bn
  have shifted := congrArg (Option.map (u.adts.length + ·)) later
  simp only [Option.map_map, Function.comp_def] at shifted
  simp only [h.ac, shifted]

theorem graph_read (h : Matches u names g r) :
    Vesper.nominal r.adts r.aliases missing names.capsule names.spell r.graph key =
      if key == missing then layout.external else (names.scan key).read g := by
  rw [nominal_value _ _ _ _ _ _ _ (h.lookup key), nominal_scan]
  by_cases absent : key = missing
  · simp [absent]
  by_cases sealed : key = names.capsule
  · simp [sealed, names.sealed, nominal, Input.read]
  have ordinary : names.spell key ≠ "Capsule" := by
    rw [← names.sealed, Ne, names.intern]
    exact sealed
  rw [graph_position key u names g r h ordinary]
  simp only [absent, sealed, beq_iff_eq, ite_false]
  unfold nominal
  simp only [beq_iff_eq, ordinary, ite_false]
  cases (adtIndices u.declarations ++ aliasIndices u.declarations).find?
      (fun i => (u.declarations i).name == names.spell key) with
  | none => rfl
  | some i => simp [Input.position, Input.read, h.values]

def supplied (q : QueryTables) (rows : Array GenericNode) (aliases params : UInt32) : Inputs :=
  ⟨q, rows, aliases, params, names.capsule,
    Vesper.nominal r.adts r.aliases q.missing names.capsule names.spell r.graph⟩

theorem supplied_exact (h : Matches u names g r) (q : QueryTables)
    (rows : Array GenericNode) (aliases params : UInt32) :
    supplied u names r q rows aliases params =
      configured u.declarations names g q rows aliases params := by
  have same := funext (fun i => graph_read q.missing i u names g r h)
  unfold supplied configured
  rw [same]

theorem nominal_origins (a : TypeArrays) (s : Store) (lits : Array Lit)
    (encoded : a.encodes s) (literal : s.literals = lits.toList.map Lit.bits)
    (rows : Array GenericNode) (aliases params : UInt32) {id : UInt32} {t : Ty}
    (lower : LowerType s names.spell id t) {rounds : Nat} (ok : accepted u.declarations rounds)
    (h : Matches u names (sourceRun u.declarations rounds) r) (bit : Bit) (ordinary : bit ≠ invalid) :
    let env := supplied u names r (queryRows a s lits) rows aliases params
    (∃ bits, Stable (execute env id) bits ∧ has bits bit = true) ↔
      typeOrigin u.declarations ((binderNames env).map names.spell) t bit := by
  rw [supplied_exact u names _ r h]
  exact field_origins u.declarations names a s lits encoded literal rows aliases params lower ok bit ordinary

end
end Vesper.ModalCorrespondence.GraphRun
