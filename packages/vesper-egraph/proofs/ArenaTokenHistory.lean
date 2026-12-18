namespace Vesper.ArenaCorrespondence
open _root_.Lookup.Vesper.InternerProof

/-- One uncached token in a longer registration history fixes the
identifier of every later query for those same bytes. -/
theorem token_lookup {capacity : UInt64} {initial t u v : Lookup.Vesper.Interner}
    {prior later : List String} {id : UInt32} {tokens : Lookup.Vesper.Tokens}
    {map : Array UInt32} {i : UInt64} (before word after : String)
    (start : Initializes capacity initial) (first : Added initial prior t)
    (call : SourceCall (before ++ word ++ after) tokens map i t id u)
    (location : Lookup.Vesper.token_name tokens map i =
      Lookup.Vesper.TokenName.TokenSourceRange before.toUTF8.data.size.toUInt64
        (before.toUTF8.data.size + word.toUTF8.data.size).toUInt64)
    (representable : before.toUTF8.data.size + word.toUTF8.data.size + 8 < 2^64)
    (count : t.hashes.size + 1 < 2^32)
    (width : t.text.toUTF8.data.size + word.toUTF8.data.size < 2^64)
    (last : Added u later v) :
    Added initial (prior ++ word :: later) v ∧
    Lookup v word.toUTF8.data (some ⟨id⟩) ∧
    id.toNat = (prior ++ word :: later).eraseDups.idxOf word := by
  have reg : Registered t prior := by simpa using registered_history (initialized_empty start) first
  obtain ⟨one, named⟩ :=
    call_history reg call before word after rfl location representable count width
  have all : Added initial (prior ++ word :: later) v :=
    added_append first (added_append one last)
  have full : Registered v (prior ++ word :: later) := by
    simpa using registered_history (initialized_empty start) all
  have saved := (added_exact (added_exact reg.1 one).1 last).2.1 _ _ named
  exact ⟨all, lookup_complete _ _ _ full.1.consistent (by omega) saved,
    ((registered_rank full _ _).mp saved).2⟩

/-- A registered comparison token followed by the constant folder's
operator table suffices for the module lookup. Intermediate and later
intern calls can include repetitions or force table growth. -/
theorem token_and_fold {capacity : UInt64} {initial t u v w z : Lookup.Vesper.Interner}
    {prior between later : List String} {le : UInt32} {tokens : Lookup.Vesper.Tokens}
    {map : Array UInt32} {i : UInt64} {ops : SymbolRows} (before after : String)
    (start : Initializes capacity initial) (first : Added initial prior t)
    (call : SourceCall (before ++ "<=" ++ after) tokens map i t le u)
    (location : Lookup.Vesper.token_name tokens map i =
      Lookup.Vesper.TokenName.TokenSourceRange before.toUTF8.data.size.toUInt64
        (before.toUTF8.data.size + "<=".toUTF8.data.size).toUInt64)
    (representable : before.toUTF8.data.size + "<=".toUTF8.data.size + 8 < 2^64)
    (count : t.hashes.size + 1 < 2^32)
    (width : t.text.toUTF8.data.size + "<=".toUTF8.data.size < 2^64)
    (middle : Added u between v)
    (space : v.hashes.size + foldNames.length < 2^32)
    (bytes : v.text.toUTF8.data.size + (foldNames.map fun s => s.toUTF8.data.size).sum + 8 < 2^64)
    (fold : Folded v ops w) (last : Added w later z) :
    Added initial (((prior ++ "<=" :: between) ++ foldNames) ++ later) z ∧
    ∃ add, ops[wrapIndex]? = some add ∧ OperatorIds (storedNames z) (some (le, add)) := by
  obtain ⟨early, _, _⟩ :=
    token_lookup before "<=" after start first call location representable count width middle
  obtain ⟨all, _, tied⟩ := folded_operators start early space bytes fold last
  have reg := registered_history (initialized_empty start) early
  obtain ⟨steps, add, idx, present⟩ := folded_history reg space bytes fold
  have keep := (added_exact (added_exact reg.1 steps).1 last).2.1 _ _ present
  have final := registered_history (initialized_empty start) all
  have hit := lookup_complete z "+%".toUTF8.data add final.1.consistent (by decide) keep
  have left := (token_lookup before "<=" after start first call location representable count width
    (added_append middle (added_append steps last))).2.1
  have pair : OperatorIds (storedNames z) (some (le, add)) :=
    paired_lookup (storedNames z) (some ⟨le⟩) (some ⟨add⟩) left hit
  exact ⟨all, add, tied le add pair, pair⟩

end Vesper.ArenaCorrespondence

namespace Vesper.ArenaCorrespondence
open _root_.Lookup.Vesper.InternerProof

variable {p : ParseTable}

def astRow (e : Lookup.Vesper.ExprNode) : ExprNode :=
  ⟨e.kind,e.start,e.end,e.a,e.b,e.c,e.d,e.e⟩

theorem stored_ast_read (t : Tables) (id : UInt32) :
    node_at (t.exprs.items.map astRow) id = projected (astRow (t.node id)) := by
  rw [node_at_exact, Array.getElem?_map, Tables.node, read_expr_exact]
  cases t.exprs.items[id.toNat]? <;> rfl

/-- Each arithmetic node observed by the optimizer carries the identifier
returned by the interner on the same table. -/
inductive ParsedRows (nodes : Array ExprNode) (le add : UInt32) : Parsed p → UInt32 → Prop
  | atom {id : UInt32} (live : id.toNat < nodes.size) : ParsedRows nodes le add (.atom id) id
  | branch {id l r : UInt32} {x y : Parsed p} {s : Site p} (op : UInt32)
      (live : id.toNat < nodes.size) (left : l.toNat < id.toNat) (right : r.toNat < id.toNat)
      (spelling : s.word = "<=" ∧ op = le ∨ s.word = "+%" ∧ op = add)
      (row : node_at nodes id = ⟨11,op,l,r,4294967295,4294967295,(node_at nodes l).start,(node_at nodes r).end⟩)
      (first : ParsedRows nodes le add x l) (second : ParsedRows nodes le add y r) :
      ParsedRows nodes le add (.branch x s y) id

theorem stored_seen {v : Tables} {tree : Parsed p} {id : UInt32} {le add : UInt32}
    (row : Stored v tree id) (active : Active v.names)
    (cmp : Named v.names "<=".toUTF8.data le) (sum : Named v.names "+%".toUTF8.data add) :
    ParsedRows (v.exprs.items.map astRow) le add tree id := by
  induction row with
  | atom live => exact .atom (by rw [Array.size_map]; exact live)
  | @branch id l r x y s op live left right name node _ _ first second =>
    refine .branch op (by rw [Array.size_map]; exact live) left right ?_ ?_ first second
    · rcases s.arithmetic with ⟨word,_⟩ | ⟨word,_⟩
      · rw [word] at name
        exact .inl ⟨word,active.consistent.2.2.2 _ _ _ name cmp⟩
      · rw [word] at name
        exact .inr ⟨word,active.consistent.2.2.2 _ _ _ name sum⟩
    · rw [stored_ast_read, stored_ast_read, stored_ast_read, node]
      rfl

theorem parsed_operators {m : UInt8} {xs : List (Site p)} {t u v : Tables} {first last : UInt32}
    (steps : Iterations p m xs t first [] u last) (old : ReadyNames t) (live : first.toNat < t.size)
    (later : Grows u v) (cmp : "<=" ∈ xs.map Site.word) (sum : "+%" ∈ xs.map Site.word) :
    ∃ le add tree, OperatorIds (storedNames v.names) (some (le,add)) ∧
      ParsedRows (v.exprs.items.map astRow) le add tree last ∧ tree.grouped ∧ tree.order = xs := by
  obtain ⟨growth, tree, row, shape, _, order⟩ := parsed_tree steps old live
  have final := stored_grows row (grows_registered old growth).1 later
  obtain ⟨_, reg⟩ := (grows_registered old (grows_trans growth later)).1
  obtain ⟨le, lesser⟩ := stored_words final "<=" (by rw [order]; exact cmp)
  obtain ⟨add, plus⟩ := stored_words final "+%" (by rw [order]; exact sum)
  have ready := active_ready _ reg.1
  refine ⟨le,add,tree, (operator_ids_exact _ ready _ _).mpr ((operator_lookup_iff _ ready _ _).mpr ?_),
    stored_seen final reg.1 lesser plus, shape, order⟩
  exact ⟨lookup_complete _ _ _ reg.1.consistent (by decide) lesser,
    lookup_complete _ _ _ reg.1.consistent (by decide) plus⟩

end Vesper.ArenaCorrespondence
