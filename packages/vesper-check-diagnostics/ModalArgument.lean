namespace Vesper.ModalCorrespondence.Argument
noncomputable section

variable (q : QueryTables) (args : Array ArgNode) (parameters : Array ParamNode)
  (target e : ExprNode) (receiver : UInt64) (params : UInt32) (paired : Bool) (i : UInt64)

def missingArg (missing : UInt32) : ArgNode := ⟨0, false, missing, 0⟩
def missingParam (missing : UInt32) : ParamNode := ⟨missing, 0, 0, 0, missing, 0, 0⟩

private theorem wide (id : UInt32) : (UInt64.ofInt ↑id.toNat).toNat = id.toNat := by
  have small := id.toNat_lt
  simp [UInt64.ofInt]
  omega

theorem argument_read (missing id : UInt32) :
    argument args missing id = args[id.toNat]?.getD (missingArg missing) := by
  simp [argument, Id.run, pure, wide]
  cases args[id.toNat]? <;> rfl

theorem parameter_read (missing id : UInt32) :
    param_node parameters missing id = parameters[id.toNat]?.getD (missingParam missing) := by
  simp [param_node, Id.run, pure, wide]
  cases parameters[id.toNat]? <;> rfl

def actual :=
  if i < receiver then
    { args[q.missing.toNat]?.getD (missingArg q.missing) with expr := target.a }
  else
    args[(q.arena.word e.c (i - receiver)).toNat]?.getD (missingArg q.missing)

def formal (words : UInt64) :=
  let pos := parameter_word i paired pairWords.toUInt64
  let slot := if pos < words then q.arena.word params pos else q.missing
  if paired then
    { parameters[q.missing.toNat]?.getD (missingParam q.missing) with
      pass := (q.arena.word params (pos - 1)).toUInt8
      ty := slot }
  else parameters[slot.toNat]?.getD (missingParam q.missing)

theorem bind_exact (words : UInt64) :
    bind_argument q.lists q.pool q.missing args parameters target e receiver params words paired i =
      (decide (i < receiver), actual q args target e receiver i, formal q parameters params paired i words) := by
  have narrow (id : UInt32) : UInt8.ofInt ↑id.toNat = id.toUInt8 := by
    rw [← UInt8.toNat_inj]
    simp [UInt8.ofInt]
    omega
  cases paired <;> by_cases selfArg : i < receiver <;>
    simp [bind_argument, Id.run, pure, actual, formal, pairWords, selfArg, argument_read,
      parameter_read, query_word, narrow]
  all_goals split <;> rfl

theorem span_length {id : UInt32} {span : Span} (row : q.arena.lists id = some span) :
    (list_len q.lists id).toNat = span.len.toNat := by
  rw [method_list_length]
  simp [QueryTables.arena] at row
  obtain ⟨s, r, eq⟩ := row
  rw [r, ← eq]
  rfl

variable (store : Store) (aligned : q.arena = store.arena)
include aligned

theorem supplied_argument {ids : List UInt32} (present : Listed store e.c ids)
    (single : receiver ≤ 1) (j : Nat) (inRange : j < ids.length) :
    actual q args target e receiver (receiver + j.toUInt64) =
      args[ids[j].toNat]?.getD (missingArg q.missing) := by
  obtain ⟨⟨span,_,count⟩,read⟩ := list_from_reads store present
  have limit := span.len.toNat_lt
  have width : j.toUInt64.toNat = j := Nat.mod_eq_of_lt (by omega)
  have room : ¬ receiver + j.toUInt64 < receiver := by
    rw [UInt64.le_iff_toNat_le, UInt64.toNat_one] at single
    rw [UInt64.lt_iff_toNat_lt, UInt64.toNat_add, width]
    omega
  unfold actual
  rw [ite_eq_right room, UInt64.add_comm, UInt64.add_sub_cancel, aligned, read j inRange]

theorem declaration_slot {ids : List UInt32} (present : Listed store params ids)
    (j : Nat) (inRange : j < ids.length) :
    formal q parameters params false j.toUInt64 (list_len q.lists params) =
      parameters[ids[j].toNat]?.getD (missingParam q.missing) := by
  obtain ⟨⟨span,row,count⟩,read⟩ := list_from_reads store present
  rw [← aligned] at row
  have bound : j.toUInt64 < list_len q.lists params := by
    have small := span.len.toNat_lt
    rw [UInt64.lt_iff_toNat_lt, span_length q row]
    exact Nat.lt_of_le_of_lt (Nat.mod_le j _) (by omega)
  change parameters[(if j.toUInt64 < list_len q.lists params then q.arena.word params j.toUInt64
    else q.missing).toNat]?.getD (missingParam q.missing) = _
  rw [ite_eq_left bound, aligned, read j inRange]

theorem paired_slot (ps : List (UInt8 × UInt32)) (present : Listed store params (pairRows ps))
    (j : Nat) (inRange : j < ps.length) :
    let entry := formal q parameters params true j.toUInt64 (list_len q.lists params)
    (entry.pass, entry.ty) = ps[j] := by
  obtain ⟨⟨span,row,count⟩,read⟩ := lowering_parameters store ps present
  rw [← aligned] at row
  have valid : j < span.count true := by
    exact (signature_count span true).symm.trans count ▸ inRange
  let pos := parameter_word j.toUInt64 true pairWords.toUInt64
  have bound : pos < list_len q.lists params := by
    rw [UInt64.lt_iff_toNat_lt, span_length q row]
    exact (parameter_offset span true j valid).2.1
  obtain ⟨pass,ty⟩ := read j inRange
  change store.arena.word params (pos - 1) = _ at pass
  change store.arena.word params pos = _ at ty
  change ((q.arena.word params (pos-1)).toUInt8,
    if pos < list_len q.lists params then q.arena.word params pos else q.missing) = _
  rw [ite_eq_left bound, aligned, pass, ty]
  simp

omit aligned

def unary : UInt8 := 10
variable {S : Type} (read : ReadExpr) (marks : UInt32 → UInt64) (marker missing : UInt32)
  (reject : S → GateReason → ExprNode → Unit × S) (step : Dispatch.Visitor S)
  (s : S) (ghost selfArg : Bool) (arg : ArgNode) (p : ParamNode)

def markedArg := (read arg.expr).kind == unary && (read arg.expr).a == marker
def erasedParam := marks p.ty &&& layout.erased != 0
def argumentPass := if p.ty = missing then arg.pass else p.pass

theorem marker_exact : marked read arg.expr marker = markedArg read marker arg := by
  simp [marked, markedArg, unary, Id.run, pure]
  grind

theorem erased_exact : erased marks p.ty = erasedParam marks p := by
  simp [erased, Id.run, pure]
  rfl

def argumentFlow :=
  let proof := markedArg read marker arg
  let hidden := erasedParam marks p
  if !ghost && !(selfArg && hidden) && proof != hidden then
    (reject s .GhostLeak (read arg.expr)).2
  else s

theorem visit_exact :
    let pass := argumentPass missing arg p
    let flow := argumentFlow read marks marker reject s ghost selfArg arg p
    let result := step flow arg.expr (ghost || markedArg read marker arg) pass
    visit_argument read marks marker missing reject step s ghost selfArg arg p =
      ((pass, result.1), result.2) := by
  simp [visit_argument, Id.run, pure, argumentFlow, argumentPass, marker_exact, erased_exact, proof_argument]
  grind

theorem receiver_slot (words : UInt64) (valid : args[q.missing.toNat]? = none) :
    let selected := bind_argument q.lists q.pool q.missing args parameters target e 1 params words paired 0
    selected.1 = true ∧ selected.2.1 = { missingArg q.missing with expr := target.a } := by
  rw [bind_exact]
  simp [actual, valid]

theorem paired_visit (store : Store) (aligned : q.arena = store.arena)
    (ps : List (UInt8 × UInt32)) (present : Listed store params (pairRows ps))
    (j : Nat) (inRange : j < ps.length) (typed : ps[j].2 ≠ q.missing) :
    let bound := bind_argument q.lists q.pool q.missing args parameters target e receiver params
      (list_len q.lists params) true j.toUInt64
    let arg := bound.2.1
    let p := bound.2.2
    let flow := argumentFlow read marks marker reject s ghost bound.1 arg p
    let result := step flow arg.expr (ghost || markedArg read marker arg) ps[j].1
    p.ty = ps[j].2 ∧
      visit_argument read marks marker q.missing reject step s ghost bound.1 arg p =
        ((ps[j].1, result.1), result.2) := by
  rw [bind_exact]
  dsimp only
  have both := paired_slot q parameters params store aligned ps present j inRange
  have pass := congrArg Prod.fst both
  have ty := congrArg Prod.snd both
  dsimp only at pass ty
  refine ⟨ty,?_⟩
  rw [visit_exact]
  simp only [argumentPass, ty, typed, ite_false, pass]

end
end Vesper.ModalCorrespondence.Argument
