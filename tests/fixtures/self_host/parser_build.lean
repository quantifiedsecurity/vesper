-- The refinement task appends this theorem to the production memory
-- extraction and the ParserEof, ParserOwnership and ParserBuild proofs.
namespace ParserAttachment
open Vesper
open ParserDriverExecution

-- Start the handler at its freshly allocated sparse directory. Both reads
-- and writes in each continuation use the production HIR dispatch.
theorem syntax_run_handler (code : Program ParserSource.Addr α) :
    (code.run ParserSource.handler (ParserSparse.cleared ParserSource.storeDepth)).map
      (fun (v, lastPage) => (v, ParserSource.handler.read lastPage)) =
    code.run flat (fun _ => 0) := by
  have rd (p : ParserSparse.Page ParserSource.storeDepth) (i j : ParserSource.Addr) (v : Int64) :
      ParserSource.handler.read (ParserSource.handler.write p i v) j =
        if j = i then v else ParserSource.handler.read p j := by
    simpa only [ParserSource.handler, Fin.ext_iff] using
      ParserSparse.syntax_run_store p i.val j.val v i.isLt j.isLt
  have fresh : ParserSource.handler.read (ParserSparse.cleared ParserSource.storeDepth) = fun _ => 0 :=
    funext fun i => ParserSparse.cleared_zero _ i.val
  simpa only [fresh] using handler_refines rd code (ParserSparse.cleared ParserSource.storeDepth)

theorem discarded_write_counterexample (i : ParserSource.Addr) :
    let code : Program ParserSource.Addr Int64 := .write i 1 (.read i .ret)
    let start := ParserSparse.cleared ParserSource.storeDepth
    (code.run ParserSource.handler start).map Prod.fst = some 1 ∧
      (code.run ParserSource.wrongWrite start).map Prod.fst = some 0 := by
  dsimp only [Program.run, ParserSource.handler, ParserSource.wrongWrite, Option.map_some]
  simp only [ParserSparse.syntax_run_store _ i.val i.val _ i.isLt i.isLt, ite_true]
  trivial

theorem early_return_counterexample {e : Nat → Bool} {p : Point} (active : e p.cursor.index = false)
    (calls : Op → Point → Option Point) :
    loop ParserSource.earlyReturn e calls 1 p = some p ∧ e p.cursor.index = false := by
  simp [loop, ParserSource.earlyReturn, active]

def tokenRow (cells : Cells) (i : Nat) : ParserEof.Token :=
  ⟨(cells (tokenCell i 0)).toInt,
   (cells (tokenCell i syntax_start_field.toInt.toNat)).toInt,
   (cells (tokenCell i syntax_end_field.toInt.toNat)).toInt⟩

-- The lexer count and grammar owner/stack projections refer to the concrete
-- cells at the return of parse_items. The conclusion observes those cells
-- after running the extracted syntax_attach and syntax_close.
theorem parse_build_poststate (cells output : Cells) (length : Int64) {scan recover eof error lex}
    (sourceEnd : scan length.toInt = some ⟨eof, length.toInt, length.toInt⟩)
    (bounds : ∀ i t, scan i = some t → 0 ≤ i → i ≤ length.toInt →
      t.stop ≤ length.toInt ∧ (t.kind = eof → t.start = length.toInt))
    (recovery : ∀ i j, recover i j → i < length.toInt → j ≤ length.toInt)
    (different : error ≠ eof) (validEnd : 0 ≤ length)
    (lexed : ParserBuild.Lex (tokenRow cells) max_tokens.toInt.toNat scan recover eof error
      syntax_token_budget.toInt.toNat ParserBuild.initial lex)
    (countHeader : (cells syntax_token_count_cell).toInt = lex.count)
    (trivia : Int → Bool) (eofSignificant : trivia eof = false)
    {owners diagnostics first machine cursor}
    (sig : ParserOwnership.Significant (fun i => trivia ((tokenRow cells i).kind)) 0 first)
    (calls : Calls (fun i => trivia ((tokenRow cells i).kind)) (ParserBuild.isEof (tokenRow cells) eof))
    {fuel returnedPos}
    (grammar : loop ParserSource.items (ParserBuild.isEof (tokenRow cells) eof) calls.call fuel
      ⟨⟨⟨owners, diagnostics⟩, [⟨0, first⟩], [1], 1⟩, ⟨0, first⟩, 0⟩ = some ⟨machine, cursor, returnedPos⟩)
    (stackHeader : (cells syntax_open_node_cell).toInt = (machine.stack.headD 0 : Nat))
    (rootParent : cells (syntax_node_base + syntax_parent_field) = 0)
    (ownerColumn : ∀ i < lex.count, (cells (ownerCell i)).toInt = (machine.memory.owner i : Nat))
    {code scale offset : Nat} {digest : Int}
    (success : ParserBuild.returnValue machine.memory.diagnostics code scale offset digest ≥ 0)
    (returned : finish cursor.first (lex.count-1-cursor.first) cells length = some ((), output)) :
    0 < (output syntax_token_count_cell).toInt ∧
    let endIndex := (output syntax_token_count_cell).toInt.toNat - 1
    (tokenRow output endIndex).kind = eof ∧ (tokenRow output endIndex).start = length.toInt ∧
    ∀ i < endIndex, trivia (tokenRow output i).kind = false → 1 < (output (ownerCell i)).toInt := by
  have budget : max_tokens.toInt.toNat + 1 = syntax_token_budget.toInt.toNat := by decide
  rw [← budget] at lexed
  have traced := items_of_execution calls (by decide : ParserSource.items = checked) (by simp) grammar
  dsimp only at traced
  obtain ⟨root, startBound, capacity, nonempty, lastKind, lastStart, nontrivia⟩ :=
    ParserBuild.normal_parse_build sourceEnd bounds recovery different (Int64.le_iff_toInt_le.mp validEnd)
      lexed trivia eofSignificant sig traced success
  rw [budget] at capacity
  have rootOpen : cells syntax_open_node_cell = 1 := by
    apply Int64.toInt_inj.mp
    simpa [root] using stackHeader
  have rangeEnd : cursor.first + (lex.count-1-cursor.first) = lex.count-1 := by omega
  obtain ⟨header, columns⟩ := parse_build_token_frame _ _ cells output length
    (by omega) rootOpen rootParent validEnd returned
  rw [rangeEnd] at columns
  have tokenFrame (i : Nat) (hi : i < lex.count) : tokenRow output i = tokenRow cells i := by
    have inside := Nat.lt_of_lt_of_le hi capacity
    have data (f : Nat) (valid : f < syntax_token_cells.toInt.toNat)
        (notOwner : f ≠ syntax_parent_field.toInt.toNat) :
        output (tokenCell i f) = cells (tokenCell i f) := by
      have absent : ¬ (cursor.first ≤ i ∧ i < lex.count-1 ∧ f = syntax_parent_field.toInt.toNat) := fun h => notOwner h.2.2
      simpa only [ite_eq_right absent] using columns i f inside valid
    simp only [tokenRow, data 0 (by decide) (by decide),
      data syntax_start_field.toInt.toNat (by decide) (by decide),
      data syntax_end_field.toInt.toNat (by decide) (by decide)]
  rw [header, countHeader]
  simp only [Int.toNat_natCast]
  refine ⟨by exact_mod_cast nonempty, ?_⟩
  have lastIn : lex.count-1 < lex.count := by omega
  rw [tokenFrame _ lastIn]
  refine ⟨lastKind, lastStart, ?_⟩
  intro i hi significant
  have inTable : i < lex.count := by omega
  rw [tokenFrame i inTable] at significant
  have claimed := nontrivia i hi significant
  have earlier : ¬ cursor.first ≤ i := by
    intro after
    simp [after, hi] at claimed
  have physical := columns i syntax_parent_field.toInt.toNat
    (Nat.lt_of_lt_of_le inTable capacity) (by decide)
  change output (ownerCell i) = _ at physical
  simp only [earlier, false_and, ite_false] at physical
  change output (ownerCell i) = cells (ownerCell i) at physical
  rw [physical, ownerColumn i inTable]
  simp [earlier] at claimed
  exact_mod_cast claimed

end ParserAttachment
