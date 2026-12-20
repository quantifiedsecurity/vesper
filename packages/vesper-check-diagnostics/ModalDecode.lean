namespace Vesper.ModalCorrespondence
open TableEquations
noncomputable section

structure QueryTables where
  types : Array TypeNode
  lists : Array ListRef
  pool : Array UInt32
  lits : Array Lit
  missing : UInt32
  modes : UInt32
  ghost : UInt32
  measure : UInt32
  ghostDecl : UInt32

variable (q : QueryTables)

def QueryTables.arena (q : QueryTables) : Arena where
  lists i := q.lists[i.toNat]?.map fun s => ⟨s.first, s.len⟩
  pool i := q.pool[i]?.getD q.missing
  absent := q.missing
  kind t := (receiver_type q.types t).kind
  a t := (receiver_type q.types t).a
  b t := (receiver_type q.types t).b
  literal i := (q.lits[i.toNat]?.map Lit.bits).getD 0
  named := namedTag
  modes := q.modes
  ghost := q.ghost
  measure := q.measure
  ghostDecl := q.ghostDecl

theorem query_word (i : UInt32) (offset : UInt64) :
    list_at q.lists q.pool q.missing i offset = q.arena.word i offset := by
  simp [list_at, Id.run, pure, QueryTables.arena, Arena.word, arena_width]
  cases h : q.lists[i.toNat]? with
  | none => rfl
  | some s =>
    simp
    split <;> simp_all

theorem query_mask (t : UInt32) :
    mask q.types q.lits t = q.arena.literal (q.arena.a t) := by
  simp [mask, lit_at, Id.run, pure, QueryTables.arena, arena_width]
  cases q.lits[(receiver_type q.types t).a.toNat]? <;> rfl

theorem query_wrapper (t : UInt32) :
    wrapper q.modes q.ghost q.measure (receiver_type q.types t).kind (receiver_type q.types t).a =
      q.arena.wrapper t := by
  rfl

abbrev BaseResume := Array TypeNode → Array ListRef → Array UInt32 →
  UInt32 → UInt32 → UInt32 → UInt32 → UInt32 → UInt32
abbrev MarkResume := Array TypeNode → Array ListRef → Array UInt32 →
  UInt32 → UInt32 → UInt32 → UInt32 → Array Lit → UInt32 → UInt64

def baseSteps : Nat → BaseResume → BaseResume
  | 0, k => k
  | n + 1, k =>
    «open_base_type» («open_$block_base_type_0»
      («open_$block_base_type_2» «open_$block_base_type_1»)
      («open_$block_base_type_3» (baseSteps n k) «open_$block_base_type_1»))

def markSteps : Nat → MarkResume → MarkResume
  | 0, k => k
  | n + 1, k =>
    let more := markSteps n k
    «open_annotation» («open_$block_annotation_0»
      («open_$block_annotation_2» «open_$block_annotation_1»)
      («open_$block_annotation_3» more «open_$block_annotation_1»)
      («open_$block_annotation_4» more «open_$block_annotation_1»))

def baseRun (n : Nat) (k : BaseResume) :=
  baseSteps n k q.types q.lists q.pool q.missing q.modes q.ghost q.measure

def markRun (n : Nat) (k : MarkResume) :=
  markSteps n k q.types q.lists q.pool q.missing q.modes q.ghost q.measure q.lits

def baseFuelled (n : Nat) :=
  «base_type$fuel» (m := Option) n q.types q.lists q.pool q.missing q.modes q.ghost q.measure

def markFuelled (n : Nat) :=
  «annotation$fuel» (m := Option) n q.types q.lists q.pool q.missing q.modes q.ghost q.measure q.lits

theorem base_step (n : Nat) (k : BaseResume) (t : UInt32) :
    (baseRun q (n + 1) k t, baseFuelled q (n + 1) t) =
      match q.arena.wrapper t with
      | .Plain => (t, some t)
      | _ =>
        let child := q.arena.word (q.arena.b t) 0
        (baseRun q n k child, baseFuelled q n child) := by
  have read : q.arena.b t = (receiver_type q.types t).b := rfl
  cases h : q.arena.wrapper t <;>
    simp [baseRun, baseFuelled, baseSteps, «base_type$fuel», «open_base_type»,
      «open_$block_base_type_0», «open_$block_base_type_1», «open_$block_base_type_2»,
      «open_$block_base_type_3», Id.run, pure, query_wrapper, query_word, read, h]

def markCost : Nat := 3

private theorem query_map (x : Option UInt64) (f : UInt64 → UInt64) :
    x.bind (fun y => some (f y)) = x.map f := by cases x <;> rfl

theorem mark_step (n fuel : Nat) (k : MarkResume) (t : UInt32) :
    (markRun q (n + 1) k t, markFuelled q (fuel + 1 + markCost) t) =
      let child := q.arena.word (q.arena.b t) 0
      let value := markRun q n k child
      let answer := markFuelled q (fuel + 1) child
      match q.arena.wrapper t with
      | .Plain => (0, some 0)
      | .Modes =>
        let bits := q.arena.value (q.arena.b t) 1
        (bits ||| value, answer.map (bits ||| ·))
      | .Ghost => (value ||| layout.erased, answer.map (· ||| layout.erased)) := by
  have read : q.arena.b t = (receiver_type q.types t).b := rfl
  cases h : q.arena.wrapper t <;>
    simp [markCost, markRun, markFuelled, markSteps, «annotation$fuel», «open_annotation»,
      «open_$block_annotation_0», «open_$block_annotation_1», «open_$block_annotation_2»,
      «open_$block_annotation_3», «open_$block_annotation_4», «$block_annotation_0$fuel»,
      «$block_annotation_1$fuel», «$block_annotation_2$fuel», «$block_annotation_3$fuel»,
      «$block_annotation_4$fuel», Id.run, pure, query_wrapper, query_word, query_mask,
      Arena.value, read, h, query_map] <;> exact ⟨rfl, rfl⟩

def QueriesAgree (t base : UInt32) (bits : UInt64) (d : Nat) : Prop :=
  ∀ extra (b : BaseResume) (a : MarkResume),
    (baseRun q (d + extra) b t, baseFuelled q (d + extra) t) = (base, some base) ∧
    (markRun q (d + extra) a t, markFuelled q ((d + extra) * markCost + 1) t) = (bits, some bits)

theorem query_decode {t base : UInt32} {bits : UInt64} (h : Decode q.arena t base bits) :
    ∃ d, QueriesAgree q t base bits d := by
  induction h with
  | plain wrap =>
    refine ⟨1, ?_⟩
    intro extra b a
    rw [Nat.one_add, Nat.succ_mul, Nat.add_right_comm _ markCost 1, base_step, mark_step, wrap]
    exact ⟨rfl, rfl⟩
  | mode wrap _ ih | ghost wrap _ ih =>
    obtain ⟨d, hyp⟩ := ih
    refine ⟨d + 1, ?_⟩
    intro extra b a
    obtain ⟨baseEq, markEq⟩ := hyp extra b a
    rw [Nat.add_right_comm d 1, Nat.succ_mul, Nat.add_right_comm _ markCost 1,
      base_step, mark_step, wrap]
    refine ⟨baseEq, ?_⟩
    simp only [Prod.mk.injEq] at markEq
    simp [markEq]

theorem base_success (n : Nat) (t base : UInt32) (ok : baseFuelled q n t = some base) :
    ∃ bits, Decode q.arena t base bits := by
  induction n generalizing t with
  | zero => simp [baseFuelled, «base_type$fuel», VesperDiverge.diverge] at ok
  | succ n ih =>
    have step := congrArg Prod.snd (base_step q n (fun _ _ _ _ _ _ _ _ => t) t)
    cases wrap : q.arena.wrapper t with
    | Plain =>
      simp [wrap, ok] at step
      subst base
      exact ⟨0, Decode.plain wrap⟩
    | Modes =>
      simp [wrap, ok] at step
      obtain ⟨bits, inner⟩ := ih _ step.symm
      exact ⟨_, Decode.mode wrap inner⟩
    | Ghost =>
      simp [wrap, ok] at step
      obtain ⟨bits, inner⟩ := ih _ step.symm
      exact ⟨_, Decode.ghost wrap inner⟩

theorem query_exact (t base : UInt32) (bits : UInt64) :
    (∃ d, QueriesAgree q t base bits d) ↔
      ∃ marks, Peels q.arena t base marks ∧ annotations marks = bits := by
  rw [← wrapper_decode]
  refine ⟨?_, query_decode q⟩
  rintro ⟨d, result⟩
  let b : BaseResume := fun _ _ _ _ _ _ _ _ => t
  let a : MarkResume := fun _ _ _ _ _ _ _ _ _ => bits
  have found := (Prod.mk.inj (result 0 b a).1).2
  obtain ⟨value, decode⟩ := base_success q _ t base found
  obtain ⟨n, expected⟩ := query_decode q decode
  have first := (Prod.mk.inj (result n b a).2).1
  have second := (Prod.mk.inj (expected d b a).2).1
  rw [Nat.add_comm n d, first] at second
  exact second.symm ▸ decode

/-- Only the selected field's annotation needs a finite decoding for this
restriction. Other queries may return arbitrary results. -/
theorem declared_restriction (adts : Array AdtNode) (variants : Array VariantNode)
    (fields : Array FieldNode) (rows : Array GenericNode)
    (typed : UInt32 → Value) (mentions : UInt32 → UInt32 → Bool) (facts : UInt32 → UInt64)
    (value : Value) (key : UInt32) (paramsFor : UInt32 → UInt32)
    (project : ProjectionResume) (cut : ValueFieldResume) (k : ValueVariantResume)
    (rest : ValueAdtResume) (fits : adts.size < 2 ^ 64)
    (axis : Axis) (t base : UInt32) (marks : List Mark)
    (found : fieldDeclaration adts variants fields q.lists q.pool q.missing value.name key 0 adts.size = t)
    (present : t ≠ q.missing) (wrapped : Peels q.arena t base marks)
    (required : has (annotations marks) (restriction axis) = true) :
    ∃ d, ∀ extra (b : BaseResume) (a : MarkResume),
      let read := fun o f => fieldValueExec adts variants fields q.lists q.pool q.missing o f
        typed (markRun q (d + extra) a) cut k rest
      has (projectionExec q.missing rows q.types q.lists q.pool (baseRun q (d + extra) b)
        mentions typed facts value read paramsFor key project).bits (restriction axis) = true := by
  obtain ⟨d, agree⟩ := (query_exact q t base (annotations marks)).mpr ⟨marks, wrapped, rfl⟩
  refine ⟨d, ?_⟩
  intro extra b a read
  apply field_projection_restriction adts variants fields q.lists q.pool q.missing key
    typed (markRun q (d + extra) a) rows q.types (baseRun q (d + extra) b)
    mentions facts value paramsFor project cut k rest fits axis
  · exact found ▸ present
  · right
    rw [found, (Prod.mk.inj (agree extra b a).2).1]
    exact required

end
end Vesper.ModalCorrespondence
