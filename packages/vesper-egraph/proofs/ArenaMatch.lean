namespace Vesper.ArenaCorrespondence

variable (a : Ast) (text : Array UInt8) (k : MatchKinds) (rows : Array TypeRow)
  (syn : ArenaSyntax) (keys : ArenaTags) (id : UInt32)

def astEntry := span_item a.lists.items a.pool k.absent

def astSign (op : UInt32) := fun d =>
  arena_signature (span_size a.lists.items) (astEntry a k) (operation_at a.fns.items)
    (parameter_at a.params.items) (ast_u64 a text k.named) d op

theorem ast_signature_exact (op : UInt32) (d : ArenaDecl) :
    ast_signature a text k d op = astSign a text k op d := by
  simp [ast_signature, astSign, arena_signature, astEntry, Id.run, pure]

theorem ast_declaration_exact (effect op : UInt32) (i : UInt64) (found : Bool) :
    ast_declaration a text k effect op i found =
    arena_declaration (astSign a text k op) effect found (declaration_at a.effect_decls.items i) := by
  cases h : declaration_at a.effect_decls.items i <;>
    simp [ast_declaration, arena_declaration, h, ast_signature_exact, Id.run, pure]

theorem ast_scan_exact (effect op : UInt32) (i remaining : UInt64) (found : Bool) :
    ast_scan a text k effect op i remaining found =
    arena_scan (fun j b => arena_declaration (astSign a text k op) effect b
      (declaration_at a.effect_decls.items j)) i remaining found := by
  generalize hn : remaining.toNat = n
  induction n generalizing remaining i found with
  | zero =>
    have zero := UInt64.toNat_inj.mp (show remaining.toNat = (0 : UInt64).toNat from hn)
    subst remaining
    rw [ast_scan, arena_scan]
    simp [Id.run, pure, bind]
  | succ n ih =>
    have nz : remaining ≠ 0 := by intro e; simp [e] at hn
    have dec : (remaining - 1).toNat = n := by
      rw [UInt64.toNat_sub_of_le]
      · simp [hn]
      · simp [UInt64.le_iff_toNat_le, hn]
    rw [ast_scan, arena_scan]
    cases h : ast_declaration a text k effect op i found <;>
      simp [Id.run, pure, bind, nz, ← ast_declaration_exact, h, ih _ _ _ dec]

theorem ast_handler_exact :
    ast_handler a keys.handle keys.bind syn.absent id =
    arena_handler (node_at a.exprs.items) (pattern_kind a.pats.items)
      (effect_at a.effect_nodes.items) (span_size a.lists.items)
      keys.handle keys.bind syn.absent id := by
  simp [ast_handler, arena_handler, Id.run, pure]

theorem ast_call_exact :
    ast_call a k rows syn id =
    arena_call (node_at a.exprs.items) (span_size a.lists.items) (astEntry a k)
      (ast_argument a k.absent) (type_code rows) syn id := rfl

theorem ast_sites_exact (bindKind : UInt8) (source : ArenaClause) :
    ast_sites a k bindKind source =
    arena_sites (node_at a.exprs.items) (span_size a.lists.items)
      (ast_binding a bindKind k.absent) (ast_argument a k.absent) source := rfl

theorem ast_read_exact (sites : ArenaSites) :
    ast_read a sites = read_arena_clause (node_at a.exprs.items) sites := rfl

theorem ast_limit_exact (bindKind : UInt8) (source : ArenaClause) :
    ast_limit a text k rows syn bindKind source =
    clause_limit (node_at a.exprs.items) (span_size a.lists.items)
      (ast_binding a bindKind k.absent) (ast_argument a k.absent)
      (ast_word a text rows syn k) source := by
  simp [ast_limit, clause_limit, ast_sites_exact, ast_read_exact, Id.run, pure]

theorem ast_allocator_exact (effect op : UInt32) :
    ast_scan a text k effect op 0 («Arena::len» a.effect_decls) false =
    arena_declarations (declaration_at a.effect_decls.items)
      (astSign a text k op) effect («Arena::len» a.effect_decls) := by
  rw [ast_scan_exact]
  rfl

theorem ast_request_exact :
    ast_request a text k rows syn keys id =
    select_request (node_at a.exprs.items) (pattern_kind a.pats.items)
      (effect_at a.effect_nodes.items) (span_size a.lists.items) (astEntry a k)
      (ast_binding a keys.bind k.absent) (ast_argument a k.absent) (type_code rows)
      (ast_word a text rows syn k)
      (fun effect op => arena_declarations (declaration_at a.effect_decls.items)
        (astSign a text k op) effect («Arena::len» a.effect_decls))
      a.names.starts text («Interner::len» a.names) a.clauses.items syn keys id := by
  simp [ast_request, select_request, ast_handler_exact, ast_call_exact, ast_limit_exact,
    ast_allocator_exact, Id.run, pure]

open HandlerGrades in
theorem ast_rewrite {α : Type} (r : ArenaRequest) (b : ArenaBump)
    (width : a.exprs.items.size < 2^64) (handle : keys.handle ≠ 0)
    (selected : ast_request a text k rows syn keys id = some r)
    (accepted : (install a.exprs.items a.lits.items rows a.lists.items syn a.names.starts text
      («Interner::len» a.names) id k.unary k.integer r b).1 = true)
    (caller : Caller) (cont : Nat → Program)
    (env : UInt32 → UInt64) (resume : UInt64 → UInt64 → α) (exhausted other : α) :
    let result := install a.exprs.items a.lits.items rows a.lists.items syn a.names.starts text
      («Interner::len» a.names) id k.unary k.integer r b
    let h := node_at result.2.1 id
    stage_result result.2.1 result.2.2 rows a.lists.items syn a.names.starts text
      («Interner::len» a.names) h.c h.d k.unary k.integer = some (b.address, b.next) ∧
    callLinked r.cursor r.bytes r.limit r.alignment caller = some (some (b.address, b.next, b.work)) ∧
    b.address.toNat % r.alignment.toNat = 0 ∧ b.work.toNat = b.next.toNat - r.cursor.toNat ∧
    extract (arena r.limit.toNat) (dispatch r cont) (finish (arena r.limit.toNat)) r.cursor.toNat =
      execute r b cont ∧
    ∃ e call op sites,
      ast_handler a keys.handle keys.bind syn.absent id = some e ∧
      ast_call a k rows syn id = (call, true) ∧ a.clauses.items[call.operation.toNat]? = some op ∧
      ast_sites a k keys.bind (sourceRow syn keys e call op) = (sites, true) ∧
      sourceClause (treePattern (node_at a.exprs.items) sites) r env resume exhausted other = resume b.address b.next ∧
      b.work = r.bytes ∧ b.handler = r.handler ∧ b.token = r.token := by
  rw [ast_request_exact] at selected
  have result := emitted_rewrite (pattern_kind a.pats.items) (effect_at a.effect_nodes.items)
    (astEntry a k) (ast_binding a keys.bind k.absent) (ast_argument a k.absent) a.names.starts text
    («Interner::len» a.names) a.clauses.items syn keys id a.exprs.items a.lits.items rows a.lists.items
    (operation_at a.fns.items) (parameter_at a.params.items) (ast_u64 a text k.named)
    (declaration_at a.effect_decls.items) («Arena::len» a.effect_decls) k.unary k.integer
    r b width handle selected accepted caller cont env resume exhausted other
  obtain ⟨reads, linked, alignment, work, run, e, call, op, sites, handler, chosen, row, shape, rest⟩ := result
  refine ⟨reads, linked, alignment, work, run, e, call, op, sites, ?_, ?_, row, ?_, rest⟩
  · rw [ast_handler_exact]
    exact (handler_exact ..).mpr handler
  · rw [ast_call_exact]
    exact chosen
  · rw [ast_sites_exact]
    exact shape

end Vesper.ArenaCorrespondence
