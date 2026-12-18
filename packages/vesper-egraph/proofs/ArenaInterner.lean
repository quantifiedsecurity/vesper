namespace Vesper.ArenaCorrespondence

variable (a : Ast) (k : MatchKinds) (rows : Array TypeRow) (syn : ArenaSyntax)
    (keys : ArenaTags) (id : UInt32)

theorem interner_request_exact :
    interner_request a k rows syn keys id =
      ast_request a a.names.text.toUTF8.data k rows syn keys id := rfl

theorem interner_install_exact (r : ArenaRequest) (b : ArenaBump) :
    interner_install a k rows syn id r b =
      let result := install a.exprs.items a.lits.items rows a.lists.items syn a.names.starts
        a.names.text.toUTF8.data («Interner::len» a.names) id k.unary k.integer r b
      (result.1, {a with exprs := ⟨result.2.1⟩, lits := ⟨result.2.2⟩}) := rfl

theorem interner_install_frame (r : ArenaRequest) (b : ArenaBump) (tag : UInt8) (absent : UInt32) :
    let after := (interner_install a k rows syn id r b).2
    after.names = a.names ∧ bodyRows after tag absent = bodyRows a tag absent ∧
      after.m_items.size = a.m_items.size := by
  rw [interner_install_exact]
  exact ⟨rfl, (ast_body_frame a tag absent _ _).2.2⟩

/-- The UTF-8 slice is delimited by two real offsets. In particular,
a missing offset cannot justify a spelling via a default value. -/
def DecodedName (names : Interner) (symbol : UInt32) (word : String) : Prop :=
  symbol.toNat < names.hashes.size ∧
  ∃ start stop : UInt64,
    names.starts[symbol.toNat]? = some start ∧
    names.starts[symbol.toNat + 1]? = some stop ∧
    stop.toNat = start.toNat + word.utf8ByteSize ∧
    stop.toNat ≤ names.text.utf8ByteSize ∧
    String.fromUTF8? ⟨names.text.toUTF8.data.extract start.toNat stop.toNat⟩ = some word

theorem interner_spelling (names : Interner) (symbol : UInt32) (word : String)
    (spelled : Spells names.starts names.text.toUTF8.data («Interner::len» names)
      symbol word.toUTF8.data) :
    DecodedName names symbol word := by
  obtain ⟨⟨index, bound, dist, size⟩, bytes⟩ := spelled
  have round (n : Nat) : n.toUInt64.toNat ≤ n := by
    change n % 2^64 ≤ n
    exact Nat.mod_le _ _
  have offset := Nat.lt_of_lt_of_le bound (round _)
  have start : symbol.toNat < names.starts.size := by omega
  change symbol.toNat < names.hashes.size.toUInt64.toNat at index
  refine ⟨Nat.lt_of_lt_of_le index (round _), symbolPos names.starts symbol.toNat,
    symbolPos names.starts (symbol.toNat + 1), ?_, ?_, dist,
    Nat.le_trans size (round _), ?_⟩
  · simp [symbolPos, Array.getElem?_eq_getElem start]
  · simp [symbolPos, Array.getElem?_eq_getElem offset]
  · rw [dist, bytes]
    change String.fromUTF8? word.toUTF8 = some word
    simp [String.fromUTF8?]
    exact ⟨word.isValidUTF8, rfl⟩

/-- The hash lookup may propose arbitrary IDs. Successful selection
certifies the decoded text at all three operator sites of this clause. -/
theorem interner_operators (r : ArenaRequest)
    (selected : interner_request a k rows syn keys id = some r) :
    ∃ e call op sites, ast_handler a keys.handle keys.bind syn.absent id = some e ∧
      ast_call a k rows syn id = (call, true) ∧
      a.clauses.items[call.operation.toNat]? = some op ∧
      ast_sites a k keys.bind (sourceRow syn keys e call op) = (sites, true) ∧
      DecodedName a.names (node_at a.exprs.items sites.test).a "<=" ∧
      DecodedName a.names (node_at a.exprs.items (node_at a.exprs.items sites.test).b).a "+%" ∧
      DecodedName a.names (node_at a.exprs.items sites.update).a "+%" := by
  rw [interner_request_exact, ast_request_exact] at selected
  obtain ⟨names, e, call, op, _, _, _, handler, chosen, row, _, _, bound, _, _⟩ :=
    (select_exact ..).mp selected
  obtain ⟨sites, limit, shape, accepted, _⟩ := (clause_limit_exact ..).mp bound
  have same := ((sites_exact ..).mp (congrArg Prod.snd shape)).2
  rw [shape] at same
  have le : sites.le = keys.le := congrArg ArenaSites.le same
  have add : sites.add = keys.add := congrArg ArenaSites.add same
  rw [← le, ← add] at names
  obtain ⟨test, guard, update⟩ :=
    clause_operators _ _ _ _ sites names (congrArg ArenaRead.accepted accepted)
  refine ⟨e, call, op, sites, ?_, ?_, row, ?_, interner_spelling _ _ _ test,
    interner_spelling _ _ _ guard, interner_spelling _ _ _ update⟩
  · rw [ast_handler_exact]
    exact handler
  · rw [ast_call_exact]
    exact chosen
  · rw [ast_sites_exact]
    exact shape

theorem reject_interner_operator (bad : ¬ DecodedName a.names keys.le "<=" ∨
    ¬ DecodedName a.names keys.add "+%") :
    interner_request a k rows syn keys id = none := by
  cases selected : interner_request a k rows syn keys id with
  | none => rfl
  | some r =>
    rw [interner_request_exact, ast_request_exact] at selected
    obtain ⟨le, add⟩ := (operators_exact ..).mp ((select_exact ..).mp selected).1
    rcases bad with wrong | wrong
    · exact (wrong (interner_spelling _ _ _ le)).elim
    · exact (wrong (interner_spelling _ _ _ add)).elim

end Vesper.ArenaCorrespondence
