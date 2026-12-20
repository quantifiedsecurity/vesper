namespace Vesper.ModalCorrespondence
open TableEquations
noncomputable section

abbrev ValueTables := Array AdtNode → UInt32 → Array FieldNode → Array ListRef →
  UInt32 → UInt32 → Array UInt32 → (UInt32 → UInt64) → (UInt32 → Value) → Array VariantNode → Value
abbrev ValueAdtResume := UInt64 → UInt64 → ValueTables
abbrev ValueVariantResume := UInt64 → UInt64 → UInt64 → UInt64 → AdtNode → ValueTables
abbrev ValueFieldResume := UInt64 → UInt64 → UInt64 → UInt64 → UInt64 → UInt64 →
  AdtNode → VariantNode → ValueTables

def valueFieldSteps (variant : ValueVariantResume) : Nat → ValueFieldResume → ValueFieldResume
  | 0, cut => cut
  | n + 1, cut =>
    let more := valueFieldSteps variant n cut
    «open_$block_field_value_10»
      («open_$block_field_value_11» «open_$block_field_value_13»
        («open_$block_field_value_14» («open_$block_field_value_15» («open_$block_field_value_17» more))))
      («open_$block_field_value_12» («open_$block_field_value_18» variant))

def valueVariantSteps (cut : ValueFieldResume) (adt : ValueAdtResume)
  : Nat → ValueVariantResume → ValueVariantResume
  | 0, k => k
  | n + 1, k =>
    let more := valueVariantSteps cut adt n k
    let fields : ValueFieldResume := fun j v i a l b => valueFieldSteps more (b.toNat + 1) cut j v i a l b
    «open_$block_field_value_7» («open_$block_field_value_8» fields)
      («open_$block_field_value_9» («open_$block_field_value_6» («open_$block_field_value_19» adt)))

def valueAdtSteps (cut : ValueFieldResume) (k : ValueVariantResume) : Nat → ValueAdtResume → ValueAdtResume
  | 0, rest => rest
  | n + 1, rest =>
    let more := valueAdtSteps cut k n rest
    let variants : ValueVariantResume := fun j bound => valueVariantSteps cut more (bound.toNat + 1) k j bound
    «open_$block_field_value_1»
      («open_$block_field_value_2» («open_$block_field_value_4» variants)
        («open_$block_field_value_5» («open_$block_field_value_6» («open_$block_field_value_19» more))))
      «open_$block_field_value_3»

variable (adts : Array AdtNode) (variants : Array VariantNode) (fields : Array FieldNode)
  (lists : Array ListRef) (pool : Array UInt32) (missing owner key : UInt32)

  (typed : UInt32 → Value) (annotation : UInt32 → UInt64)

def initialField (ty : UInt32) :=
  { typed ty with bits := (typed ty).bits ||| annotation ty }

def absentField : Value :=
  ⟨missing, missing, missing, missing, layout.external, missing, layout.pinned ||| layout.owned⟩

theorem field_value_loop (variant : ValueVariantResume) (cut : ValueFieldResume) (extra : Nat)
    (j vBound i aBound : UInt64) (a : AdtNode) (v : VariantNode) (l bound : UInt64) (n : Nat)
    (range : l.toNat + n = bound.toNat) :
    let hit := declaredField fields lists pool missing key v l.toNat n
    valueFieldSteps variant (n + 1) cut j vBound i aBound l bound a v
        adts key fields lists missing owner pool annotation typed variants =
      (hit.map (initialField typed annotation)).getD (variant (j + 1) vBound i aBound a
        adts key fields lists missing owner pool annotation typed variants) ∧
    «$block_field_value_10$fuel» (m := Option) (extra + fieldCost n) j vBound i aBound l bound a v
        adts key fields lists missing owner pool annotation typed variants =
      (hit.map (initialField typed annotation)).orElse (fun _ => «$block_field_value_7$fuel» (m := Option) extra
        (j + 1) vBound i aBound a adts key fields lists missing owner pool annotation typed variants) := by
  induction n generalizing l with
  | zero =>
    have eq : l = bound := UInt64.toNat_inj.mp range
    subst l
    simp [valueFieldSteps, fieldCost, fieldExit, declaredField, Id.run, pure, «open_$block_field_value_10»,
      «$block_field_value_10$fuel», «open_$block_field_value_12», «$block_field_value_12$fuel»,
      «open_$block_field_value_18», «$block_field_value_18$fuel»]
  | succ n ih =>
    have lt : l < bound := UInt64.lt_iff_toNat_lt.mpr (by omega)
    have next := cursor_step l bound lt
    have tail := ih (l + 1) (by omega)
    have cost : extra + fieldCost (n + 1) = extra + fieldCost n + fieldBack := by
      unfold fieldCost; rw [Nat.mul_add, Nat.mul_one]; omega
    let row := field_node fields missing (list_at lists pool missing v.fields l)
    have lookup : declaredField fields lists pool missing key v l.toNat (n + 1) =
        (if row.name == key then some row.ty
          else declaredField fields lists pool missing key v (l + 1).toNat n) := by
      by_cases hit : row.name = key <;> unfold row at hit <;>
        simp [declaredField, List.range'_succ, next, row, hit]
    rw [lookup, cost, valueFieldSteps, fieldBack]
    by_cases found : row.name = key <;>
      simp only [row] at found ⊢ <;>
      simp [-UInt64.toNat_add, Id.run, pure, lt, found, initialField, apply_bits, apply_type,
        «open_$block_field_value_10», «$block_field_value_10$fuel», «open_$block_field_value_11»,
        «$block_field_value_11$fuel», «open_$block_field_value_13», «$block_field_value_13$fuel»,
        «open_$block_field_value_14», «$block_field_value_14$fuel», «open_$block_field_value_15»,
        «$block_field_value_15$fuel», «open_$block_field_value_17», «$block_field_value_17$fuel», tail.1,
        tail.2]
theorem variant_value_loop (adt : ValueAdtResume) (cut : ValueFieldResume) (k : ValueVariantResume)
    (extra : Nat) (i aBound : UInt64) (a : AdtNode) (j bound : UInt64)
    (n : Nat) (range : j.toNat + n = bound.toNat) :
    let hit := variantField variants fields lists pool missing key a j.toNat n
    valueVariantSteps cut adt (n + 1) k j bound i aBound a
      adts key fields lists missing owner pool annotation typed variants =
      (hit.map (initialField typed annotation)).getD (adt (i + 1) aBound
        adts key fields lists missing owner pool annotation typed variants) ∧
    «$block_field_value_7$fuel» (m := Option)
        (extra + variantCost variants lists pool missing a j.toNat n)
        j bound i aBound a adts key fields lists missing owner pool annotation typed variants =
      (hit.map (initialField typed annotation)).orElse (fun _ => «$block_field_value_1$fuel» (m := Option)
        extra (i + 1) aBound adts key fields lists missing owner pool annotation typed variants) := by
  induction n generalizing j with
  | zero =>
    have eq : j = bound := UInt64.toNat_inj.mp range
    subst j
    simp [valueVariantSteps, variantCost, variantExit, variantField, Id.run, pure,
      «open_$block_field_value_7», «$block_field_value_7$fuel», «open_$block_field_value_9»,
      «$block_field_value_9$fuel», «open_$block_field_value_6», «$block_field_value_6$fuel»,
      «open_$block_field_value_19», «$block_field_value_19$fuel»]
  | succ n ih =>
    have lt : j < bound := UInt64.lt_iff_toNat_lt.mpr (by omega)
    have next := cursor_step j bound lt
    have tail := ih (j + 1) (by omega)
    let v := variantAt variants lists pool missing a j
    let size := list_len lists v.fields
    let budget := extra + variantCost variants lists pool missing a (j + 1).toNat n
    have inner := field_value_loop adts variants fields lists pool missing owner key typed annotation
      (valueVariantSteps cut adt (n + 1) k) cut budget j bound i aBound a v 0 size size.toNat (by simp)
    have cost : extra + variantCost variants lists pool missing a j.toNat (n + 1) =
        budget + fieldCost size.toNat + variantEnter := by
      rw [variantCost]
      simp [budget, size, v, next, Nat.add_assoc]
    have lookup : variantField variants fields lists pool missing key a j.toNat (n + 1) =
        (declaredField fields lists pool missing key v 0 size.toNat).orElse fun _ =>
          variantField variants fields lists pool missing key a (j + 1).toNat n := by
      simp [variantField, List.range'_succ, List.findSome?_cons, Option.or, v, size, next]
      cases declaredField fields lists pool missing key (variantAt variants lists pool missing a j) 0
        (list_len lists (variantAt variants lists pool missing a j).fields).toNat <;> rfl
    rw [lookup, cost, valueVariantSteps, variantEnter]
    simp [-UInt64.toNat_add, Id.run, pure, lt, «open_$block_field_value_7», «$block_field_value_7$fuel»,
      «open_$block_field_value_8», «$block_field_value_8$fuel»]
    rw [show variant_node variants missing (list_at lists pool missing a.variants j) = v from rfl]
    rw [inner.1, inner.2, tail.1, UInt64.toNat_zero]
    unfold budget
    rw [tail.2]
    cases declaredField fields lists pool missing key v 0 size.toNat <;> simp

def valueFieldDeclaration (start n : Nat) :=
  ((List.range' start n).findSome? fun index =>
    let a := adt_node adts missing index.toUInt64
    if a.name == owner then
      variantField variants fields lists pool missing key a 0 (list_len lists a.variants).toNat
    else none).map (initialField typed annotation) |>.getD (absentField missing)

theorem adt_value_loop (cut : ValueFieldResume) (k : ValueVariantResume) (rest : ValueAdtResume)
    (extra : Nat) (i bound : UInt64) (n : Nat) (range : i.toNat + n = bound.toNat) :
    let result := valueFieldDeclaration adts variants fields lists pool missing
      owner key typed annotation i.toNat n
    valueAdtSteps cut k (n + 1) rest i bound
      adts key fields lists missing owner pool annotation typed variants = result ∧
    «$block_field_value_1$fuel» (m := Option)
        (extra + adtCost adts variants lists pool missing owner i.toNat n)
        i bound adts key fields lists missing owner pool annotation typed variants = some result := by
  induction n generalizing i with
  | zero =>
    have eq : i = bound := UInt64.toNat_inj.mp range
    subst i
    simp [valueAdtSteps, adtCost, adtExit, valueFieldDeclaration, Id.run, pure, plain, absentField, layout,
      «open_$block_field_value_1», «$block_field_value_1$fuel», «open_$block_field_value_3»,
      «$block_field_value_3$fuel»]
    decide
  | succ n ih =>
    have lt : i < bound := UInt64.lt_iff_toNat_lt.mpr (by omega)
    have next := cursor_step i bound lt
    have tail := ih (i + 1) (by omega)
    let a := adt_node adts missing i
    let size := list_len lists a.variants
    let budget := extra + adtCost adts variants lists pool missing owner (i + 1).toNat n
    by_cases matchOwner : a.name = owner
    · have middle := variant_value_loop adts variants fields lists pool missing owner key typed annotation
        (valueAdtSteps cut k (n + 1) rest) cut k budget i bound a 0 size size.toNat (by simp)
      have cost : extra + adtCost adts variants lists pool missing owner i.toNat (n + 1) =
          budget + variantCost variants lists pool missing a 0 size.toNat + adtEnter := by
        rw [adtCost]
        simp [budget, next, ← show a = adt_node adts missing i from rfl, matchOwner, size, Nat.add_assoc]
      have lookup : valueFieldDeclaration adts variants fields lists pool missing
        owner key typed annotation i.toNat (n + 1) =
          ((variantField variants fields lists pool missing key a 0 size.toNat).map (initialField typed annotation)).getD
            (valueFieldDeclaration adts variants fields lists pool missing
              owner key typed annotation (i + 1).toNat n) := by
        simp [-List.map_findSome?, valueFieldDeclaration, List.range'_succ, List.findSome?_cons, next, size,
          ← show a = adt_node adts missing i from rfl, matchOwner]
        cases variantField variants fields lists pool missing key a 0 (list_len lists a.variants).toNat <;> rfl
      rw [lookup, cost, valueAdtSteps, adtEnter]
      simp [-UInt64.toNat_add, Id.run, pure, lt, ← show a = adt_node adts missing i from rfl,
        matchOwner, «open_$block_field_value_1», «$block_field_value_1$fuel», «open_$block_field_value_2»,
          «$block_field_value_2$fuel», «open_$block_field_value_4», «$block_field_value_4$fuel»]
      simp only [UInt64.toNat_zero] at middle
      rw [middle.1, middle.2, tail.1]
      unfold budget
      rw [tail.2]
      cases variantField variants fields lists pool missing key a 0 size.toNat <;> simp
    · have cost : extra + adtCost adts variants lists pool missing owner i.toNat (n + 1) =
          budget + adtSkip := by
        rw [adtCost]
        simp [budget, next, ← show a = adt_node adts missing i from rfl, matchOwner, Nat.add_assoc]
      have lookup : valueFieldDeclaration adts variants fields lists pool missing
        owner key typed annotation i.toNat (n + 1) =
          valueFieldDeclaration adts variants fields lists pool missing
            owner key typed annotation (i + 1).toNat n := by
        simp [valueFieldDeclaration, List.range'_succ, next,
          ← show a = adt_node adts missing i from rfl, matchOwner]
      rw [lookup, cost, valueAdtSteps, adtSkip]
      simpa [-UInt64.toNat_add, Id.run, pure, lt, ← show a = adt_node adts missing i from rfl,
        matchOwner, «open_$block_field_value_1», «$block_field_value_1$fuel», «open_$block_field_value_2»,
          «$block_field_value_2$fuel», «open_$block_field_value_5», «$block_field_value_5$fuel»,
          «open_$block_field_value_6», «$block_field_value_6$fuel», «open_$block_field_value_19»,
          «$block_field_value_19$fuel», budget] using tail

def fieldValueExec (cut : ValueFieldResume) (k : ValueVariantResume) (rest : ValueAdtResume) :=
  «open_field_value» («open_$block_field_value_0» (valueAdtSteps cut k (adts.size + 1) rest))
    adts variants fields lists pool missing typed annotation owner key

theorem field_value_exact (cut : ValueFieldResume) (k : ValueVariantResume) (rest : ValueAdtResume)
    (extra : Nat) (fits : adts.size < 2 ^ 64) :
    let answer := valueFieldDeclaration adts variants fields lists pool missing
      owner key typed annotation 0 adts.size
    fieldValueExec adts variants fields lists pool missing owner key typed annotation cut k rest = answer ∧
    «field_value$fuel» (m := Option)
        (extra + adtCost adts variants lists pool missing owner 0 adts.size + fieldEntryCost)
        adts variants fields lists pool missing typed annotation owner key = some answer := by
  have width : adts.size.toUInt64.toNat = adts.size := Nat.mod_eq_of_lt fits
  have start := adt_value_loop adts variants fields lists pool missing owner key typed annotation cut k rest extra
    0 adts.size.toUInt64 adts.size (by simp [width])
  simpa [fieldValueExec, «open_field_value», «open_$block_field_value_0», fieldEntryCost,
    «field_value$fuel», «$block_field_value_0$fuel», Id.run, pure] using start

/-- Both scans select the same first row. A present row can itself contain
the absent type marker, so its initialization is distinct from a miss. -/
theorem field_initialization (cut : ValueFieldResume) (k : ValueVariantResume)
    (rest : ValueAdtResume) (extra : Nat) (fits : adts.size < 2 ^ 64) :
    let ty := fieldDeclaration adts variants fields lists pool missing owner key 0 adts.size
    let v := fieldValueExec adts variants fields lists pool missing owner key typed annotation cut k rest
    v = initialField typed annotation ty ∨ (ty = missing ∧ v = absentField missing) := by
  dsimp only
  rw [(field_value_exact adts variants fields lists pool missing owner key typed annotation
    cut k rest extra fits).1]
  unfold fieldDeclaration valueFieldDeclaration
  cases (List.range' 0 adts.size).findSome? fun index =>
    let a := adt_node adts missing index.toUInt64
    if a.name == owner then
      variantField variants fields lists pool missing key a 0 (list_len lists a.variants).toNat
    else none
  · exact Or.inr ⟨rfl, rfl⟩
  · exact Or.inl rfl

theorem field_projection_restriction (rows : Array GenericNode) (types : Array TypeNode)
    (base : UInt32 → UInt32) (mentions : UInt32 → UInt32 → Bool) (facts : UInt32 → UInt64)
    (value : Value) (paramsFor : UInt32 → UInt32) (project : ProjectionResume)
    (cut : ValueFieldResume) (k : ValueVariantResume) (rest : ValueAdtResume)
    (fits : adts.size < 2 ^ 64) (a : Axis) :
    let ty := fieldDeclaration adts variants fields lists pool missing value.name key 0 adts.size
    let read := fun o f => fieldValueExec adts variants fields lists pool missing o f typed annotation cut k rest
    ty ≠ missing →
    (has (typed ty).bits (restriction a) = true ∨ has (annotation ty) (restriction a) = true) →
    has (projectionExec missing rows types lists pool base mentions typed facts
      value read paramsFor key project).bits (restriction a) = true := by
  intro ty read present required
  apply projection_restriction
  have init := field_initialization adts variants fields lists pool missing value.name key
    typed annotation cut k rest 0 fits
  dsimp only at init
  unfold read
  rw [init.resolve_right (fun miss => present miss.1)]
  simpa [initialField, has, ty] using required

theorem initialized_place (rows : Array GenericNode) (types : Array TypeNode)
    (base : UInt32 → UInt32) (mentions : UInt32 → UInt32 → Bool) (facts : UInt32 → UInt64)
    (exprs : Array ExprNode) (locals : Array Local)
    (cut : ValueFieldResume) (variant : ValueVariantResume) (adt : ValueAdtResume)
    (projectCut : ProjectionResume) (binderCut : BinderResume) (k : PlaceResume)
    (extra : Nat) (fits : adts.size < 2 ^ 64) {x root : ExprNode} {keys : List UInt32}
    (path : ReceiverPath (exprRead exprs) x keys root) :
    let read := fun o f =>
      fieldValueExec adts variants fields lists pool missing o f typed annotation cut variant adt
    let project := fun v f =>
      projectionExec missing rows types lists pool base mentions typed facts v read
        (fun o => binderExec adts missing o binderCut) f projectCut
    let actual := fun v f =>
      projectedValue missing rows types lists pool base mentions typed facts v
        (fun o f => valueFieldDeclaration adts variants fields lists pool missing o f typed annotation 0 adts.size)
        (fun o => binderList adts missing o 0 adts.size) f
    let result := receiverPlace actual locals keys root
    placeSteps (keys.length + 1 + extra) k (receiver_expr exprs) project locals x = result ∧
    «place$fuel» (m := Option) (placeFuel keys.length + extra)
      (receiver_expr exprs) project locals x = some result := by
  have init (o f : UInt32) := (field_value_exact adts variants fields lists pool missing
    o f typed annotation cut variant adt extra fits).1
  dsimp only
  rw [funext (fun o => funext (init o))]
  exact place_projection adts missing rows types lists pool base mentions typed facts _
    exprs locals projectCut binderCut k extra fits path

end
end Vesper.ModalCorrespondence
