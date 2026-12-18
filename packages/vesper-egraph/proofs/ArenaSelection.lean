namespace Vesper.ArenaCorrespondence

variable (node : NodeAt) (pat : UInt32 → UInt8) (lookup : UInt32 → Option ArenaEffect)
    (len : LengthAt) (entry binding argument : EntryAt) (ty : TypeAt)
    (word : UInt32 → Option UInt64) (allocator : UInt32 → UInt32 → Bool)
    (offsets : Array UInt64) (text : Array UInt8) (count : UInt64)
    (clauses : Array ClauseNode) (tags : ArenaSyntax) (keys : ArenaTags) (id : UInt32)

theorem clause_limit_exact (c : ArenaClause) (limit : UInt64) :
    clause_limit node len binding argument word c = some limit ↔
      ∃ sites index, arena_sites node len binding argument c = (sites, true) ∧
      read_arena_clause node sites = ⟨true, index⟩ ∧ word index = some limit := by
  cases hs : arena_sites node len binding argument c with
  | mk sites valid =>
    cases hr : read_arena_clause node sites with
    | mk accepted index =>
      cases valid <;> cases accepted <;> simp [clause_limit, Id.run, pure, hs, hr]

def sourceRow (tags : ArenaSyntax) (keys : ArenaTags) (e : ArenaEffect) (call : ArenaCall)
    (op : ClauseNode) : ArenaClause :=
  ⟨e.label, call.field, op.name, op.pats, op.body, keys.le, keys.add, tags.absent,
    keys.branch, tags.block_kind, tags.call_kind, keys.binary, keys.name⟩

theorem select_exact (r : ArenaRequest) :
    select_request node pat lookup len entry binding argument ty word allocator offsets text count
        clauses tags keys id = some r ↔
    arena_operators offsets text count keys.le keys.add = true ∧
    ∃ e call op first limit bytes,
      arena_handler node pat lookup len keys.handle keys.bind tags.absent id = some e ∧
      arena_call node len entry argument ty tags id = (call, true) ∧
      clauses[call.operation.toNat]? = some op ∧ allocator e.name op.name = true ∧
      word call.cursor = some first ∧
      clause_limit node len binding argument word (sourceRow tags keys e call op) = some limit ∧
      word call.amount = some bytes ∧ arena_request id call first limit bytes = r := by
  cases hh : arena_handler node pat lookup len keys.handle keys.bind tags.absent id with
  | none => simp [select_request, Id.run, pure, hh]
  | some e =>
    rcases hc : arena_call node len entry argument ty tags id with ⟨call, valid⟩
    cases valid
    · simp [select_request, Id.run, pure, hh, hc]
    cases ho : clauses[call.operation.toNat]? with
    | none => simp [select_request, Id.run, pure, hh, hc, clause_at_exact, ho]
    | some op =>
      cases hf : word call.cursor with
      | none => simp [select_request, Id.run, pure, hh, hc, clause_at_exact, ho, hf]
      | some first =>
        cases hl : clause_limit node len binding argument word (sourceRow tags keys e call op) <;>
          cases hb : word call.amount <;>
          simp [sourceRow] at hl <;>
          simp [select_request, Id.run, pure, hh, hc, clause_at_exact, ho, hf, sourceRow, hl, hb] <;>
          grind

open HandlerGrades in
theorem selected_install
    (ns : Array ExprNode) (vs : Array Lit) (rows : Array TypeRow) (lists : Array ListRef)
    (unary integer : UInt8) (r : ArenaRequest) (b : ArenaBump)
    (ops : Array UInt32) (data : Array Int64) (left right : Array UInt32)
    (n : ns.size + 5 ≤ tags.absent.toNat) (l : vs.size + 2 ≤ tags.absent.toNat)
    (present : id.toNat < ns.size)
    (selected : select_request (node_at ns) pat lookup (span_size lists) entry binding argument
      (type_code rows) (fun i => stored_word ns vs rows tags offsets text count i unary integer)
      allocator offsets text count clauses tags keys id = some r)
    (decoded : decode_arena r ops data left right = some b) (caller : Caller) (k : Nat → Program) :
    let handler := arena r.limit.toNat
    let result := install ns vs rows lists tags offsets text count id unary integer r b
    result.1 = true ∧
    callLinked r.cursor r.bytes r.limit r.alignment caller = some (some (b.address, b.next, b.work)) ∧
    b.address.toNat % r.alignment.toNat = 0 ∧ b.work.toNat = b.next.toNat - r.cursor.toNat ∧
    viaPrelude handler (dispatch r k) (finish handler) r.cursor.toNat =
      charge r.bytes.toNat (viaPrelude handler (k b.address.toNat) (finish handler) b.next.toNat) := by
  obtain ⟨_, e, call, op, first, limit, bytes, _, chosen, _, _, read, _, _, eq⟩ :=
    (select_exact ..).mp selected
  change arena_call _ (listLength lists) _ _ _ _ _ = (call, true) at chosen
  have valid := congrArg Prod.snd chosen
  have roots := ((call_exact ..).mp valid).2
  rw [chosen] at roots
  change call = _ at roots
  rw [roots] at read
  exact decoded_install ns vs rows lists tags offsets text count id unary integer r b
    ops data left right entry argument first limit bytes k caller n l present valid
    read (by rw [chosen]; exact eq.symm) decoded

theorem selected_source {α : Type} (lit : LiteralAt)
    (operation : UInt32 → Option ArenaOp) (param : UInt32 → Option UInt32)
    (isWord : UInt32 → Bool) (get : UInt64 → Option ArenaDecl) (declCount : UInt64)
    (unary integer : UInt8) (r : ArenaRequest) (b : ArenaBump)
    (selected : select_request node pat lookup len entry binding argument ty
      (fun i => arena_checked_word node lit ty tags offsets text count i unary integer)
      (fun effect name => arena_declarations get
        (fun d => arena_signature len entry operation param isWord d name) effect declCount)
      offsets text count clauses tags keys id = some r)
    (valid : check_arena_bump r b = true)
    (env : UInt32 → UInt64) (resume : UInt64 → UInt64 → α) (exhausted other : α) :
    ∃ e call op sites, Handles node pat lookup len keys.handle keys.bind tags.absent id e ∧
      arena_call node len entry argument ty tags id = (call, true) ∧
      clauses[call.operation.toNat]? = some op ∧
      arena_sites node len binding argument (sourceRow tags keys e call op) = (sites, true) ∧
      (∃ xs d ys, declarationRows get 0 declCount.toNat = xs ++ some d :: ys ∧ d.name = e.name ∧
        Signature len entry operation param isWord d op.name ∧ ∀ row ∈ xs ++ ys, Other e.name row) ∧
      (node (node sites.field).a).a = e.label ∧
      Spells offsets text count (node sites.test).a "<=".toUTF8.data ∧
      Spells offsets text count (node (node sites.test).b).a "+%".toUTF8.data ∧
      Spells offsets text count (node sites.update).a "+%".toUTF8.data ∧
      sourceClause (treePattern node sites) r env resume exhausted other = resume b.address b.next ∧
      b.work = r.bytes ∧ b.handler = r.handler ∧ b.token = r.token := by
  obtain ⟨names, e, call, op, first, limit, bytes, found, chosen, row, localOp, read, bound, size, eq⟩ :=
    (select_exact ..).mp selected
  obtain ⟨sites, index, shape, accepted, capacity⟩ := (clause_limit_exact ..).mp bound
  subst r
  have installed := (install_exact (arena_request id call first limit bytes) b b.address b.next).mpr
    ⟨rfl, (check_exact ..).mp valid, rfl, rfl⟩
  have step := checked_install node len entry binding argument ty lit tags
    (fun _ _ => sourceRow tags keys e call op) id call sites index first limit bytes b.address
    b.next b offsets text count pat lookup operation param isWord get declCount e keys.handle
    keys.bind unary integer found chosen localOp rfl names shape accepted read capacity size
    installed env resume exhausted other
  obtain ⟨handles, unique, label, le, add, update, _, _, _, result⟩ := step
  exact ⟨e, call, op, sites, handles, chosen, row, shape, unique, label, le, add, update, result⟩

theorem successful_install
    (ns : Array ExprNode) (vs : Array Lit) (rows : Array TypeRow) (lists : Array ListRef)
    (unary integer : UInt8) (r : ArenaRequest) (b : ArenaBump)
    (accepted : (install ns vs rows lists tags offsets text count id unary integer r b).1 = true) :
    let h := node_at ns id
    let st := stage ns vs h tags.integer_kind b
    let result := install ns vs rows lists tags offsets text count id unary integer r b
    check_arena_bump r b = true ∧ r.alignment = 1 ∧
      result.2.2 = st.2.2 ∧
      node_at result.2.1 id = {h with c := st.1.1, d := st.1.2} ∧
      (∀ j, j ≠ id → node_at result.2.1 j = node_at st.2.1 j) ∧
      stage_result st.2.1 st.2.2 rows lists tags offsets text count
        st.1.1 st.1.2 unary integer = some (b.address, b.next) := by
  let h := node_at ns id
  let st := stage ns vs h tags.integer_kind b
  rw [install_exactly] at accepted ⊢
  dsimp only at accepted ⊢
  split
  · rename_i room
    rw [ite_eq_left room] at accepted
    split
    · rename_i success
      rw [ite_eq_left success] at accepted
      cases result : stage_result st.2.1 st.2.2 rows lists tags offsets text count
        st.1.1 st.1.2 unary integer with
      | none =>
        erw [result] at success
        contradiction
      | some pair =>
        obtain ⟨addr, state⟩ := pair
        erw [result] at success ⊢
        have ok : (commit st.2.1 h id st.1.1 st.1.2 r b addr state).1 = true := success
        obtain ⟨changed, frame, done⟩ := commit_typed _ _ _ _ _ _ _ _ _ ok
        obtain ⟨alignment, valid, address, cursor⟩ := (install_exact ..).mp done
        subst addr state
        exact ⟨(check_exact ..).mpr valid, alignment, rfl, changed, frame, rfl⟩
    · rename_i failed
      rw [ite_eq_right failed] at accepted
      contradiction
  · rename_i full
    rw [ite_eq_right full] at accepted
    contradiction

theorem fresh_edges (ns : Array ExprNode) (vs : Array Lit) (h : ArenaNode)
    (tag : UInt8) (b : ArenaBump) (room : ns.size + 5 ≤ 2^32) :
    let st := stage ns vs h tag b
    let es := st.2.1
    let cursor := st.1.1
    let body := st.1.2
    let answer := (node_at es body).b
    cursor.toNat = ns.size + 1 ∧ body.toNat = ns.size + 4 ∧
    (node_at es cursor).b.toNat = ns.size ∧ answer.toNat = ns.size + 3 ∧
    (node_at es answer).b.toNat = ns.size + 2 := by
  rw [stage_exact]
  dsimp only
  rw [staged_exact]
  dsimp only
  rw [fresh_node _ _ _ 1 (by omega) (by rfl), fresh_node _ _ _ 4 (by omega) (by rfl)]
  dsimp only
  rw [fresh_node _ _ _ 3 (by omega) (by rfl)]
  dsimp only
  simp only [indexWord_exact _ (by omega : ns.size + 1 < 2^32),
    indexWord_exact _ (by omega : ns.size + 4 < 2^32),
    indexWord_exact _ (by omega : ns.size + 3 < 2^32),
    indexWord_exact _ (by omega : ns.size + 2 < 2^32),
    indexWord_exact _ (by omega : ns.size < 2^32), and_self]

theorem word_frame (ns after : Array ExprNode) (vs : Array Lit) (rows : Array TypeRow)
    (unary integer : UInt8) (i : UInt32)
    (frame : ∀ j, j ≠ id → node_at after j = node_at ns j)
    (root : i ≠ id) (child : (node_at ns i).b ≠ id) :
    stored_word after vs rows tags offsets text count i unary integer =
      stored_word ns vs rows tags offsets text count i unary integer := by
  simp [stored_word, Id.run, pure, frame i root, frame _ child]

theorem published_reads
    (ns : Array ExprNode) (vs : Array Lit) (rows : Array TypeRow) (lists : Array ListRef)
    (unary integer : UInt8) (r : ArenaRequest) (b : ArenaBump)
    (room : ns.size + 5 ≤ 2^32) (present : id.toNat < ns.size)
    (accepted : (install ns vs rows lists tags offsets text count id unary integer r b).1 = true) :
    let result := install ns vs rows lists tags offsets text count id unary integer r b
    let h := node_at result.2.1 id
    stage_result result.2.1 result.2.2 rows lists tags offsets text count h.c h.d unary integer =
      some (b.address, b.next) := by
  let st := stage ns vs (node_at ns id) tags.integer_kind b
  let es := st.2.1
  let cursor := st.1.1
  let body := st.1.2
  let answer := (node_at es body).b
  obtain ⟨_, _, lits, changed, frame, observed⟩ := successful_install offsets text count tags id ns vs rows lists unary integer r b accepted
  obtain ⟨c, d, v, a, w⟩ := fresh_edges ns vs (node_at ns id) tags.integer_kind b room
  change cursor.toNat = ns.size + 1 at c
  change body.toNat = ns.size + 4 at d
  change (node_at es cursor).b.toNat = ns.size at v
  change answer.toNat = ns.size + 3 at a
  change (node_at es answer).b.toNat = ns.size + 2 at w
  have near : cursor ≠ id := by intro e; rw [← e] at present; omega
  have far : body ≠ id := by intro e; rw [← e] at present; omega
  have next : (node_at es cursor).b ≠ id := by intro e; rw [← e] at present; omega
  have endWord : answer ≠ id := by intro e; rw [← e] at present; omega
  have operand : (node_at es answer).b ≠ id := by intro e; rw [← e] at present; omega
  dsimp only
  rw [changed, lits]
  dsimp only
  rw [stage_result_exact]
  rw [stage_result_exact] at observed
  rw [tail_at_exact] at observed ⊢
  rw [frame _ far]
  split at observed
  · rename_i shape
    rw [ite_eq_left shape]
    simp only [Option.bind_some] at observed ⊢
    rw [word_frame _ _ _ _ _ _ _ _ _ _ _ _ frame endWord operand,
        word_frame _ _ _ _ _ _ _ _ _ _ _ _ frame near next]
    exact observed
  · contradiction

open HandlerGrades in
theorem emitted_rewrite {α : Type}
    (ns : Array ExprNode) (vs : Array Lit) (rows : Array TypeRow) (lists : Array ListRef)
    (operation : UInt32 → Option ArenaOp) (param : UInt32 → Option UInt32)
    (isWord : UInt32 → Bool) (get : UInt64 → Option ArenaDecl) (declCount : UInt64)
    (unary integer : UInt8) (r : ArenaRequest) (b : ArenaBump)
    (width : ns.size < 2^64) (handle : keys.handle ≠ 0)
    (selected : select_request (node_at ns) pat lookup (span_size lists) entry binding argument
      (type_code rows) (fun i => stored_word ns vs rows tags offsets text count i unary integer)
      (fun effect name => arena_declarations get
        (fun d => arena_signature (span_size lists) entry operation param isWord d name) effect declCount)
      offsets text count clauses tags keys id = some r)
    (accepted : (install ns vs rows lists tags offsets text count id unary integer r b).1 = true)
    (caller : Caller) (k : Nat → Program)
    (env : UInt32 → UInt64) (resume : UInt64 → UInt64 → α) (exhausted other : α) :
    let result := install ns vs rows lists tags offsets text count id unary integer r b
    let h := node_at result.2.1 id
    stage_result result.2.1 result.2.2 rows lists tags offsets text count h.c h.d unary integer =
        some (b.address, b.next) ∧
    callLinked r.cursor r.bytes r.limit r.alignment caller = some (some (b.address, b.next, b.work)) ∧
    b.address.toNat % r.alignment.toNat = 0 ∧ b.work.toNat = b.next.toNat - r.cursor.toNat ∧
    extract (arena r.limit.toNat) (dispatch r k) (finish (arena r.limit.toNat)) r.cursor.toNat =
      execute r b k ∧
    ∃ e call op sites, Handles (node_at ns) pat lookup (span_size lists) keys.handle keys.bind tags.absent id e ∧
      arena_call (node_at ns) (span_size lists) entry argument (type_code rows) tags id = (call, true) ∧
      clauses[call.operation.toNat]? = some op ∧
      arena_sites (node_at ns) (span_size lists) binding argument (sourceRow tags keys e call op) =
        (sites, true) ∧
      sourceClause (treePattern (node_at ns) sites) r env resume exhausted other = resume b.address b.next ∧
      b.work = r.bytes ∧ b.handler = r.handler ∧ b.token = r.token := by
  have ok := (successful_install offsets text count tags id ns vs rows lists unary integer r b accepted).1
  have selected' := selected_source (node_at ns) pat lookup (span_size lists) entry binding argument
    (type_code rows) offsets text count clauses tags keys id (value_at vs) operation param isWord
    get declCount unary integer r b selected ok env resume exhausted other
  obtain ⟨e, call, op, sites, found, chosen, row, shape, _, _, _, _, _, source⟩ := selected'
  have present : id.toNat < ns.size := by
    apply Classical.byContradiction
    intro absent
    have kind := found.1
    rw [node_at_exact, Array.getElem?_eq_none (by omega)] at kind
    exact handle kind.symm
  have room : ns.size + 5 ≤ 2^32 := by
    have limit := tags.absent.toNat_lt
    rw [install_exactly] at accepted
    dsimp only at accepted
    by_cases space : arena_space ns.size.toUInt64 vs.size.toUInt64 tags.absent = true
    · have enough := ((space_exact ..).mp space).1
      change ns.size % 2^64 + 5 ≤ tags.absent.toNat at enough
      rw [Nat.mod_eq_of_lt width] at enough
      omega
    · rw [ite_eq_right space] at accepted
      contradiction
  obtain ⟨answer, alignment, cost⟩ := dispatched_bump r b ok
  rw [linked_dispatch, answer]
  exact ⟨published_reads offsets text count tags id ns vs rows lists unary integer r b room present accepted,
    rfl, alignment, cost, emitted_fusion r b ok k, e, call, op, sites, found, chosen, row, shape, source⟩

end Vesper.ArenaCorrespondence
