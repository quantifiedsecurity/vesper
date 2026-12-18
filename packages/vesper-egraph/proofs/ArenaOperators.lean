namespace Vesper.ArenaCorrespondence

theorem pair_exact (offsets : Array UInt64) (text : Array UInt8) (count : UInt64)
    (id : UInt32) (a b : UInt8) :
    arena_pair offsets text count id a b = true ↔ Spells offsets text count id #[a,b] := by
  let start := (symbolPos offsets id.toNat).toNat
  by_cases h : SpanAt offsets text count id 2
  · have bound : start + 2 ≤ text.size.toUInt64.toNat := h.2.2.1 ▸ h.2.2.2
    have len : start + 2 ≤ text.size := Nat.le_trans bound (Nat.mod_le _ _)
    have max := Nat.lt_of_le_of_lt bound text.size.toUInt64.toBitVec.isLt
    have next : (start + 1) % 2^64 = start + 1 := Nat.mod_eq_of_lt (by omega)
    have pair : text.extract start (start + 2) =
        #[text[start]?.getD 0, text[start+1]?.getD 0] := by
      apply Array.ext
      · rw [Array.size_extract_of_le len]
        simp
      intro i hi hj
      have two : i = 0 ∨ i = 1 := by simp at hj; omega
      rcases two with rfl | rfl <;>
        simp [Array.getElem?_eq_getElem (show start < text.size by omega),
          Array.getElem?_eq_getElem (show start + 1 < text.size by omega)]
    dsimp only [start] at next pair
    simp [arena_pair, Id.run, pure, span_exact, Spells, unwrap_exact, h, pair, next]
    grind
  · simp [arena_pair, Id.run, pure, span_exact, Spells, h]

theorem operators_exact (offsets : Array UInt64) (text : Array UInt8)
    (count : UInt64) (le add : UInt32) :
    arena_operators offsets text count le add = true ↔
      Spells offsets text count le "<=".toUTF8.data ∧
      Spells offsets text count add "+%".toUTF8.data := by
  simp [arena_operators, Id.run, pure]
  split
  · rename_i h
    rw [pair_exact]
    exact ⟨fun op => ⟨(pair_exact ..).mp h, op⟩, fun both => both.2⟩
  · rename_i h
    exact ⟨fun e => by contradiction, fun both => False.elim (h ((pair_exact ..).mpr both.1))⟩

theorem clause_operators (offsets : Array UInt64) (text : Array UInt8)
    (count : UInt64) (node : NodeAt) (s : ArenaSites)
    (names : arena_operators offsets text count s.le s.add = true)
    (ok : (read_arena_clause node s).accepted = true) :
    Spells offsets text count (node s.test).a "<=".toUTF8.data ∧
    Spells offsets text count (node (node s.test).b).a "+%".toUTF8.data ∧
    Spells offsets text count (node s.update).a "+%".toUTF8.data := by
  obtain ⟨le, add⟩ := (operators_exact ..).mp names
  have matched := ((reader_exact ..).mp ok).2.1
  simp only [Matches, treePattern] at matched
  grind


-- The same roots, lexical instance and three source literals must justify
-- both the selected branch and the address and state installed in the AST.
theorem checked_install {α : Type} (node : NodeAt) (len : LengthAt)
    (entry binding argument : EntryAt) (ty : TypeAt) (lit : LiteralAt)
    (tags : ArenaSyntax) (op : UInt32 → UInt32 → ArenaClause)
    (id : UInt32) (call : ArenaCall) (sites : ArenaSites) (limitId : UInt32)
    (cursor limit bytes address state : UInt64) (b : ArenaBump)
    (offsets : Array UInt64) (text : Array UInt8) (count : UInt64)
    (pat : UInt32 → UInt8) (lookup : UInt32 → Option ArenaEffect)
    (operation : UInt32 → Option ArenaOp) (param : UInt32 → Option UInt32)
    (word : UInt32 → Bool) (get : UInt64 → Option ArenaDecl) (declCount : UInt64) (e : ArenaEffect)
    (handler binder unary literal : UInt8)
    (found : arena_handler node pat lookup len handler binder tags.absent id = some e)
    (chosen : arena_call node len entry argument ty tags id = (call, true))
    (selected : arena_declarations get (fun d => arena_signature len entry operation param word d
        (op call.operation call.field).name) e.name declCount = true)
    (label : (op call.operation call.field).label = e.label)
    (names : arena_operators offsets text count (op call.operation call.field).le
        (op call.operation call.field).add = true)
    (shape : arena_sites node len binding argument (op call.operation call.field) = (sites, true))
    (accepted : read_arena_clause node sites = ⟨true, limitId⟩)
    (initial : arena_checked_word node lit ty tags offsets text count call.cursor unary literal =
      some cursor)
    (capacity : arena_checked_word node lit ty tags offsets text count limitId unary literal =
      some limit)
    (payload : arena_checked_word node lit ty tags offsets text count call.amount unary literal =
      some bytes)
    (installed : check_arena_install (arena_request id call cursor limit bytes) b address state = true)
    (env : UInt32 → UInt64) (resume : UInt64 → UInt64 → α) (exhausted other : α) :
    let c := op call.operation call.field
    let r := arena_request id call cursor limit bytes
    Handles node pat lookup len handler binder tags.absent id e ∧
    (∃ xs d ys, declarationRows get 0 declCount.toNat = xs ++ some d :: ys ∧ d.name = e.name ∧
      Signature len entry operation param word d c.name ∧
      ∀ row ∈ xs ++ ys, Other e.name row) ∧
    (node (node sites.field).a).a = e.label ∧
    Spells offsets text count (node sites.test).a "<=".toUTF8.data ∧
    Spells offsets text count (node (node sites.test).b).a "+%".toUTF8.data ∧
    Spells offsets text count (node sites.update).a "+%".toUTF8.data ∧
    HasSuffix node offsets text count call.cursor unary literal ∧
    HasSuffix node offsets text count limitId unary literal ∧
    HasSuffix node offsets text count call.amount unary literal ∧
    sourceClause (treePattern node sites) r env resume exhausted other = resume address state ∧
    b.work = bytes ∧ b.handler = r.handler ∧ b.token = r.token := by
  obtain ⟨matched, unique⟩ := resolved_handler node pat lookup len entry operation param word
    handler binder tags.absent id _ e get declCount found selected
  obtain ⟨first, cap, size, suffix, bound, amount⟩ :=
    checked_words (call := call) initial capacity payload
  have result := installed_request node len entry binding argument ty lit tags op id call sites
    limitId cursor limit bytes address state b chosen shape accepted first cap size installed
    env resume exhausted other
  have roots := (call_exact node len entry argument ty tags id).mp (by rw [chosen])
  rw [chosen] at roots
  change _ ∧ call = callRoots _ _ _ _ at roots
  have tail := (sites_exact node len binding argument (op call.operation call.field)).mp
    (by rw [shape])
  rw [shape] at tail
  change _ ∧ sites = clauseRoots _ _ _ _ at tail
  have read := congrArg ArenaRead.accepted accepted
  have valid := ((reader_exact node sites).mp read).2.1
  have receiver : (node (node sites.field).a).a = e.label := by
    have eq : sites.label = (node (node sites.field).a).a := valid.1
    rw [← eq, tail.2]
    exact label
  have symbols := clause_operators offsets text count node sites (by rw [tail.2]; exact names) read
  refine ⟨matched, unique, receiver, symbols.1, symbols.2.1, symbols.2.2,
    suffix, bound, amount, ?_⟩
  dsimp only at result
  rw [← roots.2, ← tail.2] at result
  rw [request_exact, roots.2]
  exact result.2.2.2.2.2

end Vesper.ArenaCorrespondence
