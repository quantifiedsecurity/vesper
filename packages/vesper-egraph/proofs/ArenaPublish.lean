namespace Vesper.ArenaCorrespondence

variable (a : Ast) (k : MatchKinds) (rows : Array TypeRow)
  (syn : ArenaSyntax) (keys : ArenaTags) (body : UInt32) (b : ArenaBump)

theorem publish_exact :
    publish_body a k rows syn keys body b =
      match tail_at a.exprs.items a.lists.items syn body with
      | none => (false, a)
      | some id => match interner_request a k rows syn keys id with
        | none => (false, a)
        | some r => interner_install a k rows syn id r b := by
  cases h : tail_at a.exprs.items a.lists.items syn body with
  | none => simp [publish_body, Id.run, pure, h]
  | some id =>
    cases hr : interner_request a k rows syn keys id <;>
      simp [publish_body, Id.run, pure, h, hr, interner_install_exact]

theorem publish_atomic (width : a.exprs.items.size < 2^64) (lit : a.lits.items.size < 2^64)
    (reject : (publish_body a k rows syn keys body b).1 = false) :
    publish_body a k rows syn keys body b = (false, a) := by
  rw [publish_exact] at reject ⊢
  cases h : tail_at a.exprs.items a.lists.items syn body with
  | none => rfl
  | some id =>
    dsimp only
    cases hr : interner_request a k rows syn keys id with
    | none => rfl
    | some r =>
      rw [h] at reject
      dsimp only at reject
      rw [hr] at reject
      dsimp only at reject
      dsimp only
      rw [interner_install_exact] at reject ⊢
      dsimp only at reject ⊢
      rw [install_atomic _ _ _ _ _ _ _ _ _ _ _ _ _ width lit reject]

theorem publish_selected (after : Ast)
    (write : publish_body a k rows syn keys body b = (true, after)) :
    ∃ id r, tail_at a.exprs.items a.lists.items syn body = some id ∧
      interner_request a k rows syn keys id = some r ∧
      interner_install a k rows syn id r b = (true, after) := by
  rw [publish_exact] at write
  split at write
  · cases write
  · split at write
    · cases write
    · exact ⟨_, _, by assumption, by assumption, write⟩

theorem publish_frame (tag : UInt8) (absent : UInt32) :
    let after := (publish_body a k rows syn keys body b).2
    after.names = a.names ∧ bodyRows after tag absent = bodyRows a tag absent ∧
      after.m_items.size = a.m_items.size := by
  rw [publish_exact]
  split
  · exact ⟨rfl, rfl, rfl⟩
  · split
    · exact ⟨rfl, rfl, rfl⟩
    · exact interner_install_frame ..

open HandlerGrades in
theorem publish_rewrite {α : Type} (after : Ast)
    (width : a.exprs.items.size < 2^64) (handle : keys.handle ≠ 0)
    (write : publish_body a k rows syn keys body b = (true, after))
    (caller : Caller) (cont : Nat → Program)
    (env : UInt32 → UInt64) (resume : UInt64 → UInt64 → α) (exhausted other : α) :
    ∃ id r, tail_at a.exprs.items a.lists.items syn body = some id ∧
      interner_request a k rows syn keys id = some r ∧
      (let h := node_at after.exprs.items id
       stage_result after.exprs.items after.lits.items rows after.lists.items syn after.names.starts
        after.names.text.toUTF8.data («Interner::len» after.names) h.c h.d k.unary k.integer =
          some (b.address, b.next)) ∧
      callLinked r.cursor r.bytes r.limit r.alignment caller = some (some (b.address, b.next, b.work)) ∧
      b.address.toNat % r.alignment.toNat = 0 ∧ b.work.toNat = b.next.toNat - r.cursor.toNat ∧
      extract (arena r.limit.toNat) (dispatch r cont) (finish (arena r.limit.toNat)) r.cursor.toNat =
        execute r b cont ∧
      ∃ e call op sites,
        ast_handler a keys.handle keys.bind syn.absent id = some e ∧
        ast_call a k rows syn id = (call, true) ∧ a.clauses.items[call.operation.toNat]? = some op ∧
        ast_sites a k keys.bind (sourceRow syn keys e call op) = (sites, true) ∧
        sourceClause (treePattern (node_at a.exprs.items) sites) r env resume exhausted other =
          resume b.address b.next ∧ b.work = r.bytes ∧ b.handler = r.handler ∧ b.token = r.token := by
  obtain ⟨id, r, tail, selected, applied⟩ := publish_selected a k rows syn keys body b after write
  refine ⟨id, r, tail, selected, ?_⟩
  rw [interner_request_exact] at selected
  rw [interner_install_exact] at applied
  obtain ⟨accepted, rfl⟩ := Prod.mk.inj applied
  exact ast_rewrite a _ k rows syn keys id r b width handle selected accepted caller cont env
    resume exhausted other

theorem install_growth (ns : Array ExprNode) (vs : Array Lit) (lists : Array ListRef)
    (offsets : Array UInt64) (text : Array UInt8) (count : UInt64)
    (id : UInt32) (unary integer : UInt8) (r : ArenaRequest)
    (ok : (install ns vs rows lists syn offsets text count id unary integer r b).1 = true) :
    let out := install ns vs rows lists syn offsets text count id unary integer r b
    arena_space ns.size.toUInt64 vs.size.toUInt64 syn.absent = true ∧
      out.2.1.size = ns.size + 5 ∧ out.2.2.size = vs.size + 2 := by
  let h := node_at ns id
  let st := stage ns vs h syn.integer_kind b
  have sizes : st.2.1.size = ns.size + 5 ∧ st.2.2.size = vs.size + 2 := by
    unfold st
    rw [stage_exact, staged_exact]
    simp
  rw [install_exactly] at ok ⊢
  dsimp only at ok ⊢
  split
  · rename_i room
    rw [ite_eq_left room] at ok
    split
    · rename_i success
      refine ⟨room, ?_, sizes.2⟩
      cases result : stage_result st.2.1 st.2.2 rows lists syn offsets text count
          st.1.1 st.1.2 unary integer with
      | none =>
        erw [result] at success
        contradiction
      | some pair =>
        obtain ⟨addr, state⟩ := pair
        erw [result] at success ⊢
        exact (commit_frame st.2.1 expression h id st.1.1 st.1.2 r b addr state success).1.trans sizes.1
    · rename_i fail
      rw [ite_eq_right fail] at ok
      contradiction
  · rename_i noRoom
    rw [ite_eq_right noRoom] at ok
    contradiction

theorem publish_width (width : a.exprs.items.size < 2^64) (lit : a.lits.items.size < 2^64) :
    let after := (publish_body a k rows syn keys body b).2
    after.exprs.items.size < 2^64 ∧ after.lits.items.size < 2^64 := by
  cases write : publish_body a k rows syn keys body b with
  | mk changed after =>
    cases changed with
    | false =>
      have reject := publish_atomic a k rows syn keys body b width lit (congrArg Prod.fst write)
      rw [reject] at write
      cases write
      exact ⟨width, lit⟩
    | true =>
      obtain ⟨id, r, _, _, applied⟩ := publish_selected a k rows syn keys body b after write
      rw [interner_install_exact] at applied
      obtain ⟨accepted, rfl⟩ := Prod.mk.inj applied
      obtain ⟨room, nodes, values⟩ := install_growth rows syn b _ _ _ _ _ _ _ _ _ _ accepted
      obtain ⟨n, v⟩ := (space_exact ..).mp room
      change a.exprs.items.size % 2^64 + 5 ≤ syn.absent.toNat at n
      change a.lits.items.size % 2^64 + 2 ≤ syn.absent.toNat at v
      rw [Nat.mod_eq_of_lt width] at n
      rw [Nat.mod_eq_of_lt lit] at v
      have bound : syn.absent.toNat < 2^64 := by
        have := syn.absent.toNat_lt
        omega
      exact ⟨Nat.lt_of_le_of_lt (Nat.le_trans (Nat.le_of_eq nodes) n) bound, Nat.lt_of_le_of_lt (Nat.le_trans (Nat.le_of_eq values) v) bound⟩

end Vesper.ArenaCorrespondence
