namespace Vesper.ArenaCorrespondence

variable {E L : Type}

def indexWord (i : Nat) : UInt32 := UInt32.ofInt i.toUInt64.toNat

theorem indexWord_exact (i : Nat) (fits : i < 2^32) : (indexWord i).toNat = i := by
  simp [indexWord, UInt32.ofInt]
  omega

theorem space_exact (n l : UInt64) (absent : UInt32) :
    arena_space n l absent = true ↔
      n.toNat + 5 ≤ absent.toNat ∧ l.toNat + 2 ≤ absent.toNat := by
  have bound := absent.toNat_lt
  have wide : (UInt64.ofInt (↑absent.toNat)).toNat = absent.toNat := by
    simp [UInt64.ofInt]
    omega
  simp [arena_space, Id.run, pure, UInt64.le_iff_toNat_le, wide]
  repeat' split
  all_goals simp_all [UInt64.toNat_sub]
  all_goals omega

def payloadNode (operand suffix : ArenaNode) (k : Nat) : ArenaNode :=
  { operand with a := indexWord k, start := suffix.start, «end» := suffix.start }

theorem append_word_exact (nodes : Array E) (literals : Array L)
    (expr : ArenaNode → E) (lit : ArenaLiteral → L) (suffix operand : ArenaNode)
    (kind : UInt8) (bits : UInt64) :
    arena_append_word nodes literals expr lit suffix operand kind bits =
      (indexWord (nodes.size + 1),
       (nodes.push (expr (payloadNode operand suffix literals.size))).push
         (expr {suffix with b := indexWord nodes.size}),
       literals.push (lit ⟨kind, false, bits, 0⟩)) := by
  simp [arena_append_word, Id.run, pure, payloadNode, indexWord]

theorem append_block_exact (nodes : Array E) (expr : ArenaNode → E)
    (block : ArenaNode) (answer : UInt32) :
    arena_append_block nodes expr block answer =
      (indexWord nodes.size, nodes.push (expr {block with b := answer})) := by
  rfl

theorem commit_exact (nodes : Array E) (expr : ArenaNode → E) (h : ArenaNode)
    (id cursor body : UInt32) (r : ArenaRequest) (b : ArenaBump) (address state : UInt64) :
    arena_commit nodes expr h id cursor body r b address state =
      if r.handler = id.toUInt64 ∧ r.token = h.b.toUInt64 ∧
        check_arena_install r b address state = true ∧ id.toNat < nodes.size then
        (true, nodes.setIfInBounds id.toNat (expr { h with c := cursor, d := body }))
      else (false, nodes) := by
  have wide (i : UInt32) : UInt64.ofInt (↑i.toNat) = i.toUInt64 := by
    have := i.toNat_lt
    simp [UInt64.ofInt, ← UInt64.toNat_inj]
    omega
  simp [arena_commit, Id.run, pure, wide]
  repeat' split
  all_goals simp_all [Array.setIfInBounds]
  all_goals grind

theorem staged_exact (nodes : Array E) (literals : Array L) (expr : ArenaNode → E)
    (lit : ArenaLiteral → L) (suffix operand block call : ArenaNode)
    (integer : UInt8) (b : ArenaBump) :
    let n := nodes.size
    let k := literals.size
    let atCall := {suffix with start := call.start, «end» := call.end}
    arena_stage nodes literals expr lit suffix operand block call integer b =
      ((indexWord (n+1), indexWord (n+4)),
       nodes ++ #[expr (payloadNode operand suffix k), expr {suffix with b := indexWord n},
         expr (payloadNode operand atCall (k+1)), expr {atCall with b := indexWord (n+2)},
         expr {block with b := indexWord (n+3)}],
       literals ++ #[lit ⟨integer, false, b.next, 0⟩, lit ⟨integer, false, b.address, 0⟩]) := by
  simp only [arena_stage, «$block_arena_stage_0», Id.run, pure, append_word_exact, append_block_exact, Array.size_push]
  simp only [Array.push_eq_append, Array.append_assoc]
  rfl

theorem commit_frame (nodes : Array E) (expr : ArenaNode → E) (h : ArenaNode)
    (id cursor body : UInt32) (r : ArenaRequest) (b : ArenaBump) (address state : UInt64)
    (accepted : (arena_commit nodes expr h id cursor body r b address state).1 = true) :
    let result := (arena_commit nodes expr h id cursor body r b address state).2
    result.size = nodes.size ∧
      result[id.toNat]? = some (expr {h with c := cursor, d := body}) ∧
      (∀ j, j ≠ id.toNat → result[j]? = nodes[j]?) ∧
      check_arena_install r b address state = true := by
  rw [commit_exact] at accepted ⊢
  split at accepted
  · rename_i valid
    rw [ite_eq_left valid]
    simp only [Array.setIfInBounds, valid.2.2.2, dite_true]
    refine ⟨by simp, ?_, ?_, valid.2.2.1⟩
    · simp [valid.2.2.2]
    · intro j ne
      simp [Ne.symm ne]
  · contradiction

theorem commit_rejected (nodes : Array E) (expr : ArenaNode → E) (h : ArenaNode)
    (id cursor body : UInt32) (r : ArenaRequest) (b : ArenaBump) (address state : UInt64)
    (rejected : (arena_commit nodes expr h id cursor body r b address state).1 = false) :
    (arena_commit nodes expr h id cursor body r b address state).2 = nodes := by
  rw [commit_exact] at rejected ⊢
  split <;> simp_all

theorem staged_indices (nodes : Array E) (literals : Array L) (expr : ArenaNode → E)
    (lit : ArenaLiteral → L) (suffix operand block call : ArenaNode)
    (integer : UInt8) (b : ArenaBump) (absent : UInt32)
    (ns : nodes.size < 2^64) (ls : literals.size < 2^64)
    (room : arena_space nodes.size.toUInt64 literals.size.toUInt64 absent = true) :
    let (ids, es, vs) := arena_stage nodes literals expr lit suffix operand block call integer b
    ids.1.toNat = nodes.size + 1 ∧ ids.2.toNat = nodes.size + 4 ∧
    es.size = nodes.size + 5 ∧ vs.size = literals.size + 2 ∧
    es.size ≤ absent.toNat ∧ vs.size ≤ absent.toNat ∧
    (∀ i, i < nodes.size → es[i]? = nodes[i]?) ∧
    (∀ i, i < literals.size → vs[i]? = literals[i]?) := by
  have bound := absent.toNat_lt
  have fits := (space_exact _ _ _).mp room
  have within (i : Nat) (hi : i < 2^64) : i.toUInt64.toNat = i := by
    simp
    omega
  rw [within _ ns, within _ ls] at fits
  rw [staged_exact]
  simp only [Array.size_append]
  exact ⟨indexWord_exact _ (by omega), indexWord_exact _ (by omega), rfl, rfl, fits.1, fits.2,
    fun _ h => Array.getElem?_append_left h, fun _ h => Array.getElem?_append_left h⟩

open HandlerGrades in
theorem committed_work (nodes : Array E) (expr : ArenaNode → E) (h : ArenaNode)
    (id cursor body : UInt32) (r : ArenaRequest) (b : ArenaBump) (address state : UInt64)
    (accepted : (arena_commit nodes expr h id cursor body r b address state).1 = true)
    (k : Nat → Program) :
    let handler := arena r.limit.toNat
    viaPrelude handler (dispatch r k) (finish handler) r.cursor.toNat =
      charge r.bytes.toNat (viaPrelude handler (k address.toNat) (finish handler) state.toNat) :=
  installed_work r b address state
    (commit_frame nodes expr h id cursor body r b address state accepted).2.2.2 k

theorem rollback_exact (nodes extra : Array E) (literals values : Array L)
    (ns : nodes.size < 2^64) (ls : literals.size < 2^64) :
    arena_rollback (nodes ++ extra) (literals ++ values) nodes.size.toUInt64 literals.size.toUInt64 =
      ((), nodes, literals) := by
  have within (i : Nat) (hi : i < 2^64) : i.toUInt64.toNat = i := by
    simp
    omega
  change ((), (nodes ++ extra).extract 0 nodes.size.toUInt64.toNat,
    (literals ++ values).extract 0 literals.size.toUInt64.toNat) = _
  rw [within _ ns, within _ ls]
  simp [Array.extract_append]

theorem rollback_staged (nodes : Array E) (literals : Array L) (expr : ArenaNode → E)
    (lit : ArenaLiteral → L) (suffix operand block call : ArenaNode)
    (integer : UInt8) (b : ArenaBump) (ns : nodes.size < 2^64) (ls : literals.size < 2^64) :
    let (_, es, vs) := arena_stage nodes literals expr lit suffix operand block call integer b
    arena_rollback es vs nodes.size.toUInt64 literals.size.toUInt64 = ((), nodes, literals) := by
  rw [staged_exact]
  exact rollback_exact _ _ _ _ ns ls

theorem rollback_rejected (nodes : Array E) (literals : Array L) (expr : ArenaNode → E)
    (lit : ArenaLiteral → L) (suffix operand block call h : ArenaNode)
    (integer : UInt8) (b : ArenaBump) (ns : nodes.size < 2^64) (ls : literals.size < 2^64)
    (id : UInt32) (r : ArenaRequest) (address state : UInt64) :
    let ((cursor, body), es, vs) := arena_stage nodes literals expr lit suffix operand block call integer b
    let result := arena_commit es expr h id cursor body r b address state
    result.1 = false →
      arena_rollback result.2 vs nodes.size.toUInt64 literals.size.toUInt64 = ((), nodes, literals) := by
  intro result
  rw [commit_rejected _ _ _ _ _ _ _ _ _ _ result]
  exact rollback_staged nodes literals expr lit suffix operand block call integer b ns ls

end Vesper.ArenaCorrespondence
