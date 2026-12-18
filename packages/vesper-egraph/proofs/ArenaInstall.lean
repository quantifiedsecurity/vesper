namespace Vesper.ArenaCorrespondence

variable (ns : Array ExprNode) (vs : Array Lit) (rows : Array TypeRow) (lists : Array ListRef)
  (tags : ArenaSyntax) (offsets : Array UInt64) (text : Array UInt8)
  (count : UInt64) (id : UInt32) (unary integer : UInt8)

theorem stored_word_eq :
    stored_word ns vs rows tags offsets text count id unary integer =
      arena_checked_word (node_at ns) (value_at vs) (type_code rows) tags
        offsets text count id unary integer := by
  rfl

def listLength (ls : Array ListRef) (i : UInt32) : UInt64 :=
  span_size ls i

theorem tail_at_exact :
    let block := node_at ns id
    tail_at ns lists tags id =
      if block.kind = tags.block_kind ∧ listLength lists block.a = 0 ∧
        block.d = tags.absent ∧ block.b ≠ tags.absent then some block.b else none := by
  simp [tail_at, Id.run, pure, listLength]
  grind

theorem stage_result_exact (body : UInt32) :
    let word := fun i => stored_word ns vs rows tags offsets text count i unary integer
    stage_result ns vs rows lists tags offsets text count id body unary integer =
      (tail_at ns lists tags body).bind fun i =>
        (word i).bind fun address => (word id).map fun state => (address, state) := by
  simp [stage_result, Id.run, pure]
  split <;> simp_all
  all_goals split <;> simp_all
  all_goals split <;> simp_all

variable (r : ArenaRequest) (b : ArenaBump)

theorem install_exactly :
    let h := node_at ns id
    let ((state, body), es, lits) := stage ns vs h tags.integer_kind b
    let observed := stage_result es lits rows lists tags offsets text count state body unary integer
    let attempt := match observed with
      | some (address, cursor) => commit es h id state body r b address cursor
      | none => (false, es)
    install ns vs rows lists tags offsets text count id unary integer r b =
      if arena_space ns.size.toUInt64 vs.size.toUInt64 tags.absent then
        if attempt.1 then (true, attempt.2, lits) else
          (false, (arena_rollback attempt.2 lits ns.size.toUInt64 vs.size.toUInt64).2)
      else (false, ns, vs) := by
  simp [install, Id.run, pure]
  split <;> simp_all
  all_goals split <;> simp_all
  all_goals split <;> simp_all

theorem install_atomic (n : ns.size < 2^64) (v : vs.size < 2^64)
    (reject : (install ns vs rows lists tags offsets text count id unary integer r b).1 = false) :
    install ns vs rows lists tags offsets text count id unary integer r b = (false, ns, vs) := by
  let h := node_at ns id
  let st := stage ns vs h tags.integer_kind b
  have undo : arena_rollback st.2.1 st.2.2 ns.size.toUInt64 vs.size.toUInt64 = ((), ns, vs) := by
    unfold st
    rw [stage_exact]
    exact rollback_staged _ _ _ _ _ _ _ _ _ _ n v
  rw [install_exactly] at reject ⊢
  dsimp only at reject ⊢
  split
  · rename_i enough
    rw [ite_eq_left enough] at reject
    split
    · rename_i accepted
      rw [ite_eq_left accepted] at reject
      contradiction
    · rename_i failed
      cases result : stage_result st.2.1 st.2.2 rows lists tags offsets text count
        st.1.1 st.1.2 unary integer with
      | none =>
        erw [result]
        exact congrArg (fun x => (false, x.2)) undo
      | some pair =>
        obtain ⟨addr, state⟩ := pair
        erw [result] at failed ⊢
        have denied : (arena_commit st.2.1 expression h id st.1.1 st.1.2 r b addr state).1 = false :=
          Bool.eq_false_iff.mpr failed
        have same := commit_rejected _ _ _ _ _ _ _ _ _ _ denied
        change (false, (arena_rollback
          (arena_commit st.2.1 expression h id st.1.1 st.1.2 r b addr state).2
          st.2.2 ns.size.toUInt64 vs.size.toUInt64).2) = _
        rw [same, undo]
  · rfl


theorem result_ok (body : UInt32) (address state : UInt64)
    (block : let x := node_at ns body
      x.kind = tags.block_kind ∧ listLength lists x.a = 0 ∧
      x.d = tags.absent ∧ x.b ≠ tags.absent)
    (addr : arena_checked_word (node_at ns) (value_at vs) (type_code rows) tags
      offsets text count (node_at ns body).b unary integer = some address)
    (cursor : arena_checked_word (node_at ns) (value_at vs) (type_code rows) tags
      offsets text count id unary integer = some state) :
    stage_result ns vs rows lists tags offsets text count id body unary integer = some (address, state) := by
  rw [stage_result_exact, tail_at_exact, ite_eq_left block]
  simp [stored_word_eq, addr, cursor]

open HandlerGrades in
theorem install_dispatch (entry argument : EntryAt)
    (cursor limit bytes : UInt64) (k : Nat → Program)
    (n : ns.size + 5 ≤ tags.absent.toNat) (l : vs.size + 2 ≤ tags.absent.toNat)
    (present : id.toNat < ns.size)
    (call : (arena_call (node_at ns) (listLength lists) entry argument (type_code rows) tags id).2 = true)
    (read : stored_word ns vs rows tags offsets text count (node_at ns id).c unary integer = some cursor)
    (request : r = arena_request id
      (arena_call (node_at ns) (listLength lists) entry argument (type_code rows) tags id).1
        cursor limit bytes)
    (ok : check_arena_bump r b = true) :
    let ((state, body), es, lits) := stage ns vs (node_at ns id) tags.integer_kind b
    let result := install ns vs rows lists tags offsets text count id unary integer r b
    let handler := arena r.limit.toNat
    result.1 = true ∧ result.2.2 = lits ∧
    node_at result.2.1 id = {node_at ns id with c := state, d := body} ∧
    (∀ j, j ≠ id → node_at result.2.1 j = node_at es j) ∧
    viaPrelude handler (dispatch r k) (finish handler) r.cursor.toNat =
      charge r.bytes.toNat (viaPrelude handler (k b.address.toNat) (finish handler) b.next.toNat) := by
  have cap := tags.absent.toNat_lt
  have room : arena_space ns.size.toUInt64 vs.size.toUInt64 tags.absent = true := by
    apply (space_exact ..).mpr
    simp
    omega
  rw [stored_word_eq] at read
  subst r
  have step := typed_install ns vs (listLength lists) entry argument (type_code rows) tags
    offsets text count id unary integer cursor limit bytes b k n l present call read ok
  dsimp only at step
  obtain ⟨kind, empty, tail, has, addr, state, accepted, changed, frame, work⟩ := step
  rw [install_exactly]
  dsimp only
  have result := result_ok _ _ _ _ _ _ _ _ _ _ _ _ _ _ ⟨kind, empty, tail, has⟩ addr state
  rw [ite_eq_left room, result]
  dsimp only
  rw [ite_eq_left accepted]
  exact ⟨rfl, rfl, changed, frame, work⟩


open HandlerGrades in
theorem decoded_install (ops : Array UInt32) (data : Array Int64) (left right : Array UInt32)
    (entry argument : EntryAt) (cursor limit bytes : UInt64) (k : Nat → Program) (caller : Caller)
    (n : ns.size + 5 ≤ tags.absent.toNat) (l : vs.size + 2 ≤ tags.absent.toNat)
    (present : id.toNat < ns.size)
    (call : (arena_call (node_at ns) (listLength lists) entry argument (type_code rows) tags id).2 = true)
    (read : stored_word ns vs rows tags offsets text count (node_at ns id).c unary integer = some cursor)
    (request : r = arena_request id
      (arena_call (node_at ns) (listLength lists) entry argument (type_code rows) tags id).1
        cursor limit bytes)
    (decoded : decode_arena r ops data left right = some b) :
    let handler := arena r.limit.toNat
    let result := install ns vs rows lists tags offsets text count id unary integer r b
    result.1 = true ∧
    callLinked r.cursor r.bytes r.limit r.alignment caller = some (some (b.address, b.next, b.work)) ∧
    b.address.toNat % r.alignment.toNat = 0 ∧ b.work.toNat = b.next.toNat - r.cursor.toNat ∧
    viaPrelude handler (dispatch r k) (finish handler) r.cursor.toNat =
      charge r.bytes.toNat (viaPrelude handler (k b.address.toNat) (finish handler) b.next.toNat) := by
  obtain ⟨_, _, _, _, _, valid⟩ := plan_present _ _ _ _ _ _ decoded
  have changed := install_dispatch ns vs rows lists tags offsets text count id unary integer r b
    entry argument cursor limit bytes k n l present call read request ((check_exact ..).mpr valid)
  obtain ⟨reply, aligned, work, _⟩ := decoded_linked _ _ _ _ _ _ decoded caller k
  exact ⟨changed.1, reply, aligned, work, changed.2.2.2.2⟩

end Vesper.ArenaCorrespondence
