namespace Vesper.ModalCorrespondence

def sharedBits (x y : UInt64) :=
  ((x ||| y) &&& ~~~layout.owned) ||| (x &&& y &&& layout.owned)

theorem emitted_generic_result (prior v : Value) (input output direct selected : Bool) :
    generic_result prior v input output direct selected layout =
      if input && output then
        let base := if direct then v else prior
        let joined := if direct && selected then
            { base with bits := sharedBits prior.bits v.bits,
                        payload_bits := sharedBits prior.payload_bits v.payload_bits }
          else { base with bits := base.bits ||| ((prior.bits ||| v.bits) &&& axisMask) }
        (joined, selected || direct)
      else (prior, selected) := by
  cases input <;> cases output <;> cases direct <;> cases selected <;> rfl

theorem shared_bits (x y : UInt64) (b : Bit) :
    has (sharedBits x y) b = true ↔
      if has layout.owned b then has x b = true ∧ has y b = true
      else has x b = true ∨ has y b = true := by
  by_cases h : has layout.owned b = true <;> simp [sharedBits, has] at * <;> simp [h]

theorem generic_result_axis (prior v : Value) (input output direct selected : Bool) (a : Axis) :
    has (generic_result prior v input output direct selected layout).1.bits (restriction a) = true ↔
      has prior.bits (restriction a) = true ∨
        input = true ∧ output = true ∧ has v.bits (restriction a) = true := by
  have marked : has axisMask (restriction a) = true := by cases a <;> decide
  have other : has layout.owned (restriction a) = false := by cases a <;> decide
  rw [emitted_generic_result]
  split
  · rename_i both
    simp only [Bool.and_eq_true] at both
    simp only [both.1, both.2, true_and]
    split
    · simp [shared_bits, other]
    · have union (x : UInt64) :
          has (x ||| ((prior.bits ||| v.bits) &&& axisMask)) (restriction a) = true ↔
            has x (restriction a) = true ∨ has prior.bits (restriction a) = true ∨
              has v.bits (restriction a) = true := by
        simp [has] at marked ⊢
        simp [marked]
      cases direct <;> simp [union] <;> grind
  · grind

/-- One position in the checker's nested argument and generic binder loops.
The restriction proof holds for either choice of the direct-return bit. -/
structure GenericStep where
  actual : Value
  input : Bool
  output : Bool
  direct : Bool

theorem preserves_result (previous joined : Value) (retain explicit : Bool)
    (expected absent : UInt32) :
    let value := generic_signature previous joined retain explicit expected absent
    value.bits = joined.bits ∧ value.payload_bits = joined.payload_bits ∧
    (if explicit then value.ty = expected ∧ value.callable = absent ∧ value.closure = absent
     else let selected := if retain then previous else joined
          value.ty = selected.ty ∧ value.callable = selected.callable ∧
            value.closure = selected.closure) := by
  cases retain <;> cases explicit <;> simp [generic_signature, Id.run, pure]

theorem contract_transitive {n k : Nat} (ds : Declarations n) (ok : accepted ds k)
    (r : SignatureArena) {p q t : PackedSignature}
    (pq : r.compare ds (sourceRun ds k) p q) (qt : r.compare ds (sourceRun ds k) q t) :
    r.compare ds (sourceRun ds k) p t := by
  rw [packed_signature _ _ ok] at pq qt ⊢
  obtain ⟨hp, ep, rp, ap⟩ := pq
  obtain ⟨hq, eq, rq, aq⟩ := qt
  refine ⟨hp.trans hq, ep.trans eq, fun a h => rq a (rp a h), fun i hi => ?_⟩
  obtain ⟨pe, pa⟩ := ap i (by omega)
  obtain ⟨qe, qa⟩ := aq i hi
  exact ⟨pe.trans qe, fun a h => pa a (qa a h)⟩

structure ResultChoice where
  retain : Bool
  explicit : Bool
  expected : UInt32
  absent : UInt32

abbrev ChooseResult := (Value × Bool) → GenericStep → ResultChoice

def applyStep (choose : ChooseResult) (current : Value × Bool) (step : GenericStep) :=
  let joined := generic_result current.1 step.actual step.input step.output step.direct current.2 layout
  let route := choose current step
  (generic_signature current.1 joined.1 route.retain route.explicit route.expected route.absent,
    joined.2)

theorem projected_axis (choose : ChooseResult) (current : Value × Bool)
    (step : GenericStep) (a : Axis) :
    has (applyStep choose current step).1.bits (restriction a) = true ↔
      has current.1.bits (restriction a) = true ∨
        step.input = true ∧ step.output = true ∧ has step.actual.bits (restriction a) = true := by
  simp only [applyStep, (preserves_result _ _ _ _ _ _).1, generic_result_axis]

variable (choose : ChooseResult)

theorem generic_steps (steps : List GenericStep) (initial : Value × Bool) (a : Axis) :
    has (steps.foldl (applyStep choose) initial).1.bits (restriction a) = true ↔
      has initial.1.bits (restriction a) = true ∨
        ∃ step ∈ steps, step.input = true ∧ step.output = true ∧
          has step.actual.bits (restriction a) = true := by
  induction steps generalizing initial with
  | nil => simp
  | cons head tail ih =>
    rw [List.foldl_cons, ih]
    simp only [projected_axis, List.mem_cons, or_and_right, exists_or,
      exists_eq_left, or_assoc]

theorem generic_order (xs ys : List GenericStep) (perm : xs.Perm ys)
    (initial : Value × Bool) (a : Axis) :
    has (xs.foldl (applyStep choose) initial).1.bits (restriction a) =
      has (ys.foldl (applyStep choose) initial).1.bits (restriction a) := by
  apply Bool.eq_iff_iff.mpr
  simp only [generic_steps, perm.mem_iff]

def binderSteps (formals : List UInt32) (ret : UInt32)
    (mentions : UInt32 → UInt32 → Bool) (root : UInt32 → UInt32) (arg : UInt32 × Value) :=
  formals.map fun key =>
    let input := mentions arg.1 key
    let output := input && mentions ret key
    GenericStep.mk arg.2 input output (output && root ret == key && root arg.1 == key)

/-- Discovery across the entire argument/binder product. An unrelated
variable, or a variable that occurs only inside a sealed type, cannot
cause the caller to inherit an axis via this rule. -/
theorem result_sources (args : List (UInt32 × Value)) (formals : List UInt32)
    (ret : UInt32) (mentions : UInt32 → UInt32 → Bool) (root : UInt32 → UInt32)
    (initial : Value) (a : Axis) :
    has ((args.flatMap (binderSteps formals ret mentions root)).foldl (applyStep choose)
        (initial, false)).1.bits (restriction a) = true ↔
      has initial.bits (restriction a) = true ∨
      ∃ arg ∈ args, ∃ key ∈ formals, mentions arg.1 key = true ∧ mentions ret key = true ∧
        has arg.2.bits (restriction a) = true := by
  rw [generic_steps]
  simp only [binderSteps, List.mem_flatMap, List.mem_map]
  grind

theorem lowered_result_sources {n : Nat} (s : Store) (ds : Declarations n) (names : Symbols ds)
    (g : Table n) (args : List (UInt32 × Value)) (formals : List UInt32)
    (ret : UInt32) (mentions : UInt32 → UInt32 → Bool) (root : UInt32 → UInt32)
    (source : UInt32 → Ty)
    (lower : ∀ id ∈ ret :: args.map Prod.fst, LowerType s names.spell id (source id))
    (checked : ∀ id ∈ ret :: args.map Prod.fst, ∀ key ∈ formals,
      mentions id key = true ↔ Occurs s.arena ds names g key id)
    (initial : Value) (a : Axis) :
    has ((args.flatMap (binderSteps formals ret mentions root)).foldl (applyStep choose)
        (initial, false)).1.bits (restriction a) = true ↔
      has initial.bits (restriction a) = true ∨
      ∃ arg ∈ args, ∃ key ∈ formals, (source arg.1).mentions (names.spell key) = true ∧
        (source ret).mentions (names.spell key) = true ∧ has arg.2.bits (restriction a) = true := by
  rw [result_sources]
  apply or_congr_right
  refine exists_congr fun arg => and_congr_right fun mem => ?_
  refine exists_congr fun key => and_congr_right fun bound => ?_
  have eq (i : UInt32) (listed : i ∈ ret :: args.map Prod.fst) :=
    (checked i listed key bound).trans (lowering_mentions s ds names g key (lower i listed))
  rw [eq ret (by simp), eq arg.1 (by simp; exact .inr ⟨arg.2, mem⟩)]

/-- Apply the production call guard to a generic result. The same
argument may contribute via more than one binder. -/
theorem generic_crossing {n : Nat} (s : Store) (ds : Declarations n) (names : Symbols ds)
    (g : Table n) (args : List (UInt32 × Value)) (formals : List UInt32)
    (ret : UInt32) (mentions : UInt32 → UInt32 → Bool) (root : UInt32 → UInt32)
    (source : UInt32 → Ty)
    (lower : ∀ id ∈ ret :: args.map Prod.fst, LowerType s names.spell id (source id))
    (checked : ∀ id ∈ ret :: args.map Prod.fst, ∀ key ∈ formals,
      mentions id key = true ↔ Occurs s.arena ds names g key id)
    (initial : Value) (required formal : UInt64) (moved exclusive : Bool) :
    let steps := args.flatMap (binderSteps formals ret mentions root)
    let carries := fun a => has initial.bits (restriction a) = true ∨
      ∃ arg ∈ args, ∃ key ∈ formals, (source arg.1).mentions (names.spell key) = true ∧
        (source ret).mentions (names.spell key) = true ∧ has arg.2.bits (restriction a) = true
    callRejected (steps.foldl (applyStep choose) (initial, false)).1.bits required formal moved exclusive = true ↔
      (moved = true ∧ carries .order ∧
        ¬ (has formal (restriction .order) = true ∨ has required (restriction .order) = true)) ∨
      (malformedUsage required = true ∨ ∃ a, has required (positive a) = true ∧
        (carries a ∨ has required (restriction a) = true)) ∨
      (exclusive = true ∧ carries .contention) := by
  simp only [emitted_guards, emitted_conflict, conflict_iff,
    lowered_result_sources choose s ds names g args formals ret mentions root source lower checked]

end Vesper.ModalCorrespondence
