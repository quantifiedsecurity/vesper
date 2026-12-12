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

-- Project the lexer onto the three columns that survive grammar writes.
-- The leaf corresponds to the checked syntax_lex_step transition. Failure
-- of a write, arithmetic operation or diagnostic has no normal successor.
structure ScanState where
  lexer : ParserBuild.Lexer
  rows : Nat → ParserEof.Token

def storeToken (s : ScanState) (t : ParserEof.Token) : Option ScanState :=
  if 0 ≤ t.stop ∧ (t.kind = eof_kind.toInt ∨ s.lexer.count < max_tokens.toInt.toNat) then
    some ⟨ParserBuild.emit s.lexer t eof_kind.toInt,
      fun i => if i = s.lexer.count then t else s.rows i⟩
  else none

noncomputable def scanSteps (remaining : Nat → Nat) (scan : Int → Option ParserEof.Token)
    (recover : Int → Int) : Nat → Nat → ScanState → Option ScanState
  | 0, _, _ => none
  | fuel+1, k, s =>
    if k = 0 ∨ s.lexer.scanState.done_ = true then some s
    else if k = 1 then
      let pos := s.lexer.scanState.pos
      storeToken s ((scan pos).getD ⟨error_kind.toInt, pos, recover pos⟩)
    else do
      let mid ← scanSteps remaining scan recover fuel (k / 2) s
      scanSteps remaining scan recover fuel (remaining k) mid

def matchesRows (row : Nat → ParserEof.Token) (s : ScanState) : Prop :=
  ∀ i < s.lexer.count, row i = s.rows i

-- Trace reconstruction runs backwards across each split. The second
-- subtree preserves every previously emitted row, so its input supplies
-- the row correspondence needed for the first subtree.
theorem scanner_trace {row scan recover fuel k s t}
    (run : scanSteps ParserSource.remaining scan recover fuel k s = some t)
    (written : matchesRows row t) :
    ParserBuild.Lex row max_tokens.toInt.toNat scan (fun i j => recover i = j)
      eof_kind.toInt error_kind.toInt k s.lexer t.lexer ∧ matchesRows row s := by
  induction fuel generalizing k s t with
  | zero => simp [scanSteps] at run
  | succ fuel ih =>
    rw [scanSteps] at run
    split at run
    · rename_i idle
      cases run
      exact ⟨.idle idle, written⟩
    rename_i active
    have live : s.lexer.scanState.done_ = false := Bool.eq_false_iff.mpr (fun h => active (.inr h))
    split at run
    · rename_i one
      subst k
      let pos := s.lexer.scanState.pos
      let tok := (scan pos).getD ⟨error_kind.toInt, pos, recover pos⟩
      change storeToken s tok = some t at run
      unfold storeToken at run
      split at run
      · rename_i valid
        cases run
        have record : row s.lexer.count = tok := by
          simpa using written s.lexer.count (Nat.lt_succ_self _)
        refine ⟨?_, fun i inside => ?_⟩
        · cases read : scan pos with
          | some token =>
            have value : tok = token := by simp [tok, read]
            rw [← record]
            exact .token live (by rw [record, value]; exact read) (record.symm ▸ valid.1)
              (record.symm ▸ valid.2)
          | none =>
            have value : tok = ⟨error_kind.toInt, pos, recover pos⟩ := by simp [tok, read]
            have ne : tok.kind ≠ eof_kind.toInt := by
              rw [value]
              exact (by decide : error_kind.toInt ≠ eof_kind.toInt)
            rw [← record]
            exact ParserBuild.Lex.recovered (recover := fun i j => recover i = j) live read
              (finish := recover pos) rfl (record.trans value)
              (by simpa [value] using valid.1) (valid.2.resolve_left ne)
        · simpa [Nat.ne_of_lt inside] using written i (Nat.lt_succ_of_lt inside)
      · contradiction
    rename_i many
    cases first : scanSteps ParserSource.remaining scan recover fuel (k / 2) s with
    | none => simp [first] at run
    | some mid =>
      simp only [first] at run
      have nonzero : k ≠ 0 := fun h => active (.inl h)
      obtain ⟨right, middle⟩ := ih run written
      obtain ⟨left, before⟩ := ih first middle
      exact ⟨.split (by omega) live left right, before⟩

-- A three-leaf scan ending at byte two loses its EOF when the second
-- subtree is given floor(k / 2) instead of the remaining budget.
theorem scanner_split_counterexample :
    let scan := fun i : Int =>
      some (if i = 2 then ParserEof.Token.mk eof_kind.toInt i i
        else ParserEof.Token.mk whitespace_kind.toInt i (i + 1))
    let start : ScanState := ⟨ParserBuild.initial, fun _ => ⟨0, 0, 0⟩⟩
    let done_ := fun split =>
      (scanSteps split scan id 3 3 start).map (fun s => s.lexer.scanState.done_)
    done_ ParserSource.remaining = some true ∧ done_ ParserSource.shortRemaining = some false := by
  decide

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
    (output syntax_token_count_cell).toInt.toNat ≤ syntax_token_budget.toInt.toNat ∧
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
  refine ⟨by exact_mod_cast nonempty, capacity, ?_⟩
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

def sourceTrivia (kind : Int) : Bool := is_trivia (Int64.ofInt kind)

-- Use the actual diagnostic branch and read back all three postconditions
-- through syntax_cell and syntax_tok. Scanner and grammar runs are related
-- to projections of the same handler state at the return of parse_items.
theorem parse_build_contract (cells output : Cells) (length result : Int64)
    {scan recover scanFuel prior lex}
    (sourceEnd : scan length.toInt = some ⟨eof_kind.toInt, length.toInt, length.toInt⟩)
    (bounds : ∀ i t, scan i = some t → 0 ≤ i → i ≤ length.toInt →
      t.stop ≤ length.toInt ∧ (t.kind = eof_kind.toInt → t.start = length.toInt))
    (recovery : ∀ i, i < length.toInt → recover i ≤ length.toInt)
    (validEnd : 0 ≤ length)
    (scanned : scanSteps ParserSource.remaining scan recover scanFuel syntax_token_budget.toInt.toNat
      ⟨ParserBuild.initial, prior⟩ = some lex)
    (written : matchesRows (tokenRow cells) lex)
    (countHeader : (cells syntax_token_count_cell).toInt = lex.lexer.count)
    {owners diagnostics first machine cursor}
    (sig : ParserOwnership.Significant (fun i => sourceTrivia ((tokenRow cells i).kind)) 0 first)
    (calls : Calls (fun i => sourceTrivia ((tokenRow cells i).kind))
      (ParserBuild.isEof (tokenRow cells) eof_kind.toInt))
    {fuel returnedPos}
    (grammar : loop ParserSource.items (ParserBuild.isEof (tokenRow cells) eof_kind.toInt) calls.call fuel
      ⟨⟨⟨owners, diagnostics⟩, [⟨0, first⟩], [1], 1⟩, ⟨0, first⟩, 0⟩ = some ⟨machine, cursor, returnedPos⟩)
    (stackHeader : (cells syntax_open_node_cell).toInt = (machine.stack.headD 0 : Nat))
    (rootParent : cells (syntax_node_base + syntax_parent_field) = 0)
    (ownerColumn : ∀ i < lex.lexer.count, (cells (ownerCell i)).toInt = (machine.memory.owner i : Nat))
    (returned : finish cursor.first (lex.lexer.count-1-cursor.first) cells length = some ((), output))
    (diagHeader : (output syntax_diag_count_cell).toInt = (machine.memory.diagnostics : Nat))
    (validCode : 0 ≤ output syntax_legacy_code_cell)
    (validOffset : 0 ≤ output (syntax_diag_base + syntax_diag_start_field))
    (diagnostic : 0 < output syntax_diag_count_cell → encodeDiagnostic
      (output syntax_legacy_code_cell) (output (syntax_diag_base + syntax_diag_start_field)) = some result) :
    0 ≤ result → observedContract output length := by
  intro ok
  have clean : ¬ machine.memory.diagnostics > 0 := by
    intro issues
    have encoded := diagnostic (Int64.lt_iff_toInt_lt.mpr (by
      rw [diagHeader]
      change 0 < (machine.memory.diagnostics : Int)
      omega))
    exact Int64.not_lt.mpr ok (recovery_is_negative _ _ _ validCode validOffset encoded)
  have success : ParserBuild.returnValue machine.memory.diagnostics
      (output syntax_legacy_code_cell).toInt.toNat result_code_scale.toInt.toNat
      (output (syntax_diag_base + syntax_diag_start_field)).toInt.toNat result.toInt ≥ 0 := by
    rw [ParserBuild.returnValue, ite_eq_right clean]
    exact Int64.le_iff_toInt_le.mp ok
  have lexed := (scanner_trace scanned written).1
  obtain ⟨positive, capacity, kind, start, owners⟩ := parse_build_poststate
    (recover := fun i j => recover i = j) cells output length
    sourceEnd bounds (fun i j eq hi => eq ▸ recovery i hi) (by decide) validEnd lexed countHeader sourceTrivia (by decide)
    sig calls grammar stackHeader rootParent ownerColumn success returned
  apply observe_rows output length positive capacity
  refine ⟨Int64.toInt_inj.mp kind, Int64.toInt_inj.mp start, ?_⟩
  intro i hi significant
  apply owners i hi
  simpa only [sourceTrivia, tokenRow, storedToken, Int64.ofInt_toInt] using significant

end ParserAttachment
