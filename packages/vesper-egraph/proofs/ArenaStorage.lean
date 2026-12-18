namespace Vesper.ArenaCorrespondence

theorem projected_exact (e : ExprNode) :
    projected e = ⟨e.kind, e.a, e.b, e.c, e.d, e.e, e.start, e.end⟩ := rfl

theorem expression_exact (n : ArenaNode) : projected (expression n) = n := by
  rw [projected_exact]
  rfl

theorem expression_roundtrip (e : ExprNode) : expression (projected e) = e := rfl

def unpack (l : Lit) : ArenaLiteral := ⟨l.kind, l.neg, l.bits, l.hi⟩

theorem literal_exact (l : ArenaLiteral) : unpack (literal l) = l := rfl

theorem node_projection (nodes : Array ExprNode) :
    node_at nodes = arena_row nodes projected := by
  funext id
  cases h : nodes[id.toNat]? <;> simp [node_at, arena_row, Id.run, pure, index_widen, h]

theorem value_projection (values : Array Lit) :
    value_at values = arena_value values unpack := by
  funext id
  cases h : values[id.toNat]? <;> simp [value_at, arena_value, Id.run, pure, index_widen, h, unpack]

theorem node_at_exact (nodes : Array ExprNode) (id : UInt32) :
    node_at nodes id = (nodes[id.toNat]?.map projected).getD ⟨0, 0, 0, 0, 0, 0, 0, 0⟩ :=
  by rw [node_projection, row_exact]

theorem value_at_exact (values : Array Lit) (id : UInt32) :
    value_at values id = (values[id.toNat]?.map unpack).getD ⟨0, false, 0, 0⟩ :=
  by rw [value_projection, value_exact]

theorem stage_exact (nodes : Array ExprNode) (values : Array Lit) (h : ArenaNode)
    (tag : UInt8) (b : ArenaBump) :
    let block := node_at nodes h.d
    let suffix := node_at nodes h.c
    stage nodes values h tag b = arena_stage nodes values expression literal suffix
      (node_at nodes suffix.b) block (node_at nodes block.b) tag b := rfl

theorem commit_typed (nodes : Array ExprNode) (h : ArenaNode)
    (id cursor body : UInt32) (r : ArenaRequest) (b : ArenaBump) (address state : UInt64)
    (accepted : (commit nodes h id cursor body r b address state).1 = true) :
    let result := (commit nodes h id cursor body r b address state).2
    node_at result id = {h with c := cursor, d := body} ∧
    (∀ j, j ≠ id → node_at result j = node_at nodes j) ∧
    check_arena_install r b address state = true := by
  have frame := commit_frame nodes expression h id cursor body r b address state accepted
  change node_at (arena_commit nodes expression h id cursor body r b address state).2 id = _ ∧ _
  refine ⟨?_, ?_, frame.2.2.2⟩
  · rw [node_at_exact, frame.2.1]
    exact expression_exact _
  · intro j ne
    have diff : j.toNat ≠ id.toNat := fun eq => ne (UInt32.toNat_inj.mp eq)
    rw [node_at_exact, node_at_exact]
    exact congrArg (fun x : Option ExprNode => (x.map projected).getD ⟨0, 0, 0, 0, 0, 0, 0, 0⟩) (frame.2.2.1 _ diff)

theorem typed_word (nodes : Array ExprNode) (values : Array Lit)
    (ty : TypeAt) (tags : ArenaSyntax) (offsets : Array UInt64) (text : Array UInt8)
    (count : UInt64) (id : UInt32) (unary litTag : UInt8) (word : UInt64)
    (opTag : unary ≠ 0) (exprTag : litTag ≠ 0) (integer : tags.integer_kind ≠ 0) :
    arena_checked_word (node_at nodes) (value_at values) ty tags
      offsets text count id unary litTag = some word ↔
    StoredWord nodes projected values unpack ty tags offsets text count id unary litTag word :=
  by
    rw [node_projection, value_projection]
    exact stored_word_exact nodes projected values unpack ty tags offsets text count id unary litTag
      word opTag exprTag integer

theorem fresh_node (nodes more : Array ExprNode) (n : ArenaNode) (i : Nat)
    (bound : nodes.size + i < 2^32) (row : more[i]? = some (expression n)) :
    node_at (nodes ++ more) (indexWord (nodes.size + i)) = n := by
  rw [node_at_exact, indexWord_exact _ bound, Array.getElem?_append_right (by omega),
    Nat.add_sub_cancel_left, row]
  exact expression_exact _

theorem fresh_literal (values more : Array Lit) (v : ArenaLiteral) (i : Nat)
    (bound : values.size + i < 2^32) (row : more[i]? = some (literal v)) :
    value_at (values ++ more) (indexWord (values.size + i)) = v := by
  rw [value_at_exact, indexWord_exact _ bound, Array.getElem?_append_right (by omega),
    Nat.add_sub_cancel_left, row]
  exact literal_exact _

def payload (es : Array ExprNode) (vs : Array Lit) (id : UInt32) : ArenaLiteral :=
  value_at vs (node_at es (node_at es id).b).a

theorem stage_reads (nodes : Array ExprNode) (values : Array Lit) (h : ArenaNode)
    (tag : UInt8) (b : ArenaBump)
    (n : nodes.size + 5 ≤ 2^32) (k : values.size + 2 ≤ 2^32) :
    let ((state, body), es, vs) := stage nodes values h tag b
    payload es vs state = ⟨tag, false, b.next, 0⟩ ∧
    payload es vs (node_at es body).b = ⟨tag, false, b.address, 0⟩ := by
  rw [stage_exact]
  dsimp only
  rw [staged_exact]
  dsimp only [payload]
  constructor
  · rw [fresh_node _ _ _ 1 (by omega) (by rfl)]
    dsimp only
    erw [fresh_node nodes _ _ 0 (by omega) (by rfl)]
    exact fresh_literal _ _ _ 0 (by omega) rfl
  · rw [fresh_node _ _ _ 4 (by omega) (by rfl)]
    dsimp only
    rw [fresh_node _ _ _ 3 (by omega) (by rfl)]
    dsimp only
    rw [fresh_node _ _ _ 2 (by omega) (by rfl)]
    exact fresh_literal _ _ _ 1 (by omega) rfl

theorem stage_checked (nodes : Array ExprNode) (values : Array Lit) (h : ArenaNode)
    (b : ArenaBump) (ty : TypeAt) (tags : ArenaSyntax)
    (offsets : Array UInt64) (text : Array UInt8) (count : UInt64)
    (unary litTag : UInt8) (cursor : UInt64)
    (n : nodes.size + 5 ≤ 2^32) (k : values.size + 2 ≤ 2^32)
    (read : arena_checked_word (node_at nodes) (value_at values) ty tags
      offsets text count h.c unary litTag = some cursor)
    (callTyped : let call := node_at nodes (node_at nodes h.d).b
                 ty call.start call.end = tags.word_type) :
    let ((state, body), es, vs) := stage nodes values h tags.integer_kind b
    let word := fun id => arena_checked_word (node_at es) (value_at vs) ty tags
      offsets text count id unary litTag
    word state = some b.next ∧ word (node_at es body).b = some b.address := by
  obtain ⟨⟨op, value, _, spelling⟩, typed⟩ := (checked_word_exact ..).mp read
  have bits := stage_reads nodes values h tags.integer_kind b n k
  rw [stage_exact] at bits ⊢
  dsimp only at bits ⊢
  rw [staged_exact] at bits ⊢
  dsimp only at bits ⊢
  constructor
  · apply (checked_word_exact ..).mpr
    constructor
    · unfold HasSuffix
      dsimp only
      rw [fresh_node _ _ _ 1 (by omega) (by rfl)]
      dsimp only
      erw [fresh_node nodes _ _ 0 (by omega) (by rfl)]
      exact ⟨op, value, rfl, spelling⟩
    · unfold WordAt
      dsimp only
      unfold payload at bits
      rw [bits.1, fresh_node _ _ _ 1 (by omega) (by rfl)]
      exact ⟨typed.1, rfl, rfl, rfl, rfl⟩
  · apply (checked_word_exact ..).mpr
    constructor
    · unfold HasSuffix
      dsimp only
      rw [fresh_node _ _ _ 4 (by omega) (by rfl)]
      dsimp only
      rw [fresh_node _ _ _ 3 (by omega) (by rfl)]
      dsimp only
      rw [fresh_node _ _ _ 2 (by omega) (by rfl)]
      exact ⟨op, value, rfl, spelling⟩
    · unfold WordAt
      dsimp only
      unfold payload at bits
      rw [bits.2, fresh_node _ _ _ 4 (by omega) (by rfl)]
      dsimp only
      rw [fresh_node _ _ _ 3 (by omega) (by rfl)]
      exact ⟨callTyped, rfl, rfl, rfl, rfl⟩

theorem stage_tail (nodes : Array ExprNode) (values : Array Lit) (h : ArenaNode)
    (tag : UInt8) (b : ArenaBump) (absent : UInt32) (n : nodes.size + 5 ≤ absent.toNat) :
    let block := node_at nodes h.d
    let ((_, body), es, _) := stage nodes values h tag b
    let finalBlock := node_at es body
    finalBlock = {block with b := indexWord (nodes.size + 3)} ∧ finalBlock.b ≠ absent := by
  have lim := absent.toNat_lt
  rw [stage_exact]
  dsimp only
  rw [staged_exact]
  dsimp only
  rw [fresh_node _ _ _ 4 (by omega) (by rfl)]
  refine ⟨rfl, ?_⟩
  dsimp only
  intro eq
  have bad := indexWord_exact (nodes.size + 3) (by omega)
  rw [eq] at bad
  omega

theorem commit_ready (nodes : Array ExprNode) (h : ArenaNode)
    (id state body : UInt32) (r : ArenaRequest) (b : ArenaBump)
    (present : id.toNat < nodes.size)
    (handler : r.handler = id.toUInt64) (token : r.token = h.b.toUInt64)
    (byte : r.alignment = 1) (ok : check_arena_bump r b = true) :
    (commit nodes h id state body r b b.address b.next).1 = true := by
  have accepted := (install_exact r b b.address b.next).mpr
    ⟨byte, (check_exact r b).mp ok, rfl, rfl⟩
  change (arena_commit nodes expression h id state body r b b.address b.next).1 = true
  rw [commit_exact, ite_eq_left ⟨handler, token, accepted, present⟩]

open HandlerGrades in
theorem typed_install (nodes : Array ExprNode) (values : Array Lit)
    (len : LengthAt) (entry argument : EntryAt) (ty : TypeAt) (tags : ArenaSyntax)
    (offsets : Array UInt64) (text : Array UInt8) (count : UInt64)
    (id : UInt32) (unary litTag : UInt8) (cursor limit bytes : UInt64) (b : ArenaBump)
    (k : Nat → Program)
    (n : nodes.size + 5 ≤ tags.absent.toNat) (l : values.size + 2 ≤ tags.absent.toNat)
    (present : id.toNat < nodes.size)
    (call : (arena_call (node_at nodes) len entry argument ty tags id).2 = true)
    (read : arena_checked_word (node_at nodes) (value_at values) ty tags offsets text count
      (node_at nodes id).c unary litTag = some cursor) :
    let selected := (arena_call (node_at nodes) len entry argument ty tags id).1
    let r := arena_request id selected cursor limit bytes
    let h := node_at nodes id
    let ((state, body), es, vs) := stage nodes values h tags.integer_kind b
    let word := fun i => arena_checked_word (node_at es) (value_at vs) ty tags
      offsets text count i unary litTag
    let block := node_at es body
    let result := commit es h id state body r b b.address b.next
    let handler := arena r.limit.toNat
    check_arena_bump r b = true →
      block.kind = tags.block_kind ∧ len block.a = 0 ∧ block.d = tags.absent ∧
      block.b ≠ tags.absent ∧ word block.b = some b.address ∧ word state = some b.next ∧
      result.1 = true ∧ node_at result.2 id = {h with c := state, d := body} ∧
      (∀ j, j ≠ id → node_at result.2 j = node_at es j) ∧
      viaPrelude handler (dispatch r k) (finish handler) r.cursor.toNat =
        charge r.bytes.toNat (viaPrelude handler (k b.address.toNat) (finish handler) b.next.toNat) := by
  dsimp only
  intro ok
  obtain ⟨shape, selected⟩ := (call_exact ..).mp call
  obtain ⟨_, blockKind, empty, noTail, _, _, _, _, _, _, callTy, _⟩ := shape
  have lim := tags.absent.toNat_lt
  have words := stage_checked nodes values (node_at nodes id) b ty tags offsets text count
    unary litTag cursor (by omega) (by omega) read callTy
  have tail := stage_tail nodes values (node_at nodes id) tags.integer_kind b tags.absent n
  have grows (h : ArenaNode) :
      nodes.size ≤ (stage nodes values h tags.integer_kind b).2.1.size := by
    rw [stage_exact]
    rw [staged_exact]
    simp
  refine ⟨?_, ?_, ?_, tail.2, words.2, words.1, ?_⟩
  · exact (congrArg ArenaNode.kind tail.1).trans blockKind
  · exact (congrArg (fun x : ArenaNode => len x.a) tail.1).trans empty
  · exact (congrArg ArenaNode.d tail.1).trans noTail
  · have ready := commit_ready (stage nodes values (node_at nodes id) tags.integer_kind b).2.1
      (node_at nodes id) id
      (stage nodes values (node_at nodes id) tags.integer_kind b).1.1
      (stage nodes values (node_at nodes id) tags.integer_kind b).1.2 _ b
      (Nat.lt_of_lt_of_le present (grows (node_at nodes id))) (by rw [request_exact])
      (by rw [request_exact, selected]; rfl) (by rw [request_exact]) ok
    have changed := commit_typed _ _ _ _ _ _ _ _ _ ready
    exact ⟨ready, changed.1, changed.2.1, installed_work _ _ _ _ changed.2.2 k⟩

end Vesper.ArenaCorrespondence
