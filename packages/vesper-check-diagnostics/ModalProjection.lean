namespace Vesper.ModalCorrespondence
open TableEquations
noncomputable section

abbrev BinderResume := UInt64 → UInt64 → Array AdtNode → UInt32 → UInt32 → UInt32
def genericSearch : Nat → BinderResume → BinderResume
  | 0, k => k
  | n + 1, k =>
    let more := genericSearch n k
    «open_$block_adt_generics_1» («open_$block_adt_generics_2» «open_$block_adt_generics_4»
      («open_$block_adt_generics_5» («open_$block_adt_generics_6» («open_$block_adt_generics_8» more))))
      «open_$block_adt_generics_3»

def binderBack : Nat := 5
def binderExit : Nat := 2
def binderEntry : Nat := 2
def binderCost (n : Nat) := binderBack * n + binderExit

variable (adts : Array AdtNode) (missing name : UInt32)

def binderList (start count : Nat) :=
  ((List.range' start count).findSome? fun j =>
    let row := adt_node adts missing j.toUInt64
    if row.name == name then some row.generics else none).getD 0

theorem binder_loop (k : BinderResume) (extra : Nat) (i bound : UInt64) (n : Nat)
    (range : i.toNat + n = bound.toNat) :
    let out := binderList adts missing name i.toNat n
    genericSearch (n + 1) k i bound adts missing name = out ∧
    «$block_adt_generics_1$fuel» (m := Option)
      (extra + binderCost n) i bound adts missing name = some out := by
  induction n generalizing i with
  | zero =>
    have eq : i = bound := UInt64.toNat_inj.mp range
    subst i
    simp [binderList, genericSearch, binderCost, binderExit, Id.run, pure, «open_$block_adt_generics_1»,
      «$block_adt_generics_1$fuel», «open_$block_adt_generics_3», «$block_adt_generics_3$fuel»]
  | succ n ih =>
    have lt : i < bound := UInt64.lt_iff_toNat_lt.mpr (by omega)
    have next := cursor_step i bound lt
    have tail := ih (i + 1) (by omega)
    have cost : extra + binderCost (n + 1) = extra + binderCost n + binderBack := by
      unfold binderCost; rw [Nat.mul_add, Nat.mul_one]; omega
    have lookup : binderList adts missing name i.toNat (n + 1) =
        (let row := adt_node adts missing i
         if row.name == name then row.generics else binderList adts missing name (i + 1).toNat n) := by
      by_cases hit : (adt_node adts missing i).name = name <;>
        simp [binderList, List.range'_succ, next, hit]
    rw [lookup, cost, genericSearch, binderBack]
    by_cases hit : (adt_node adts missing i).name = name <;>
      simp [-UInt64.toNat_add, Id.run, pure, hit, lt, «open_$block_adt_generics_1»,
        «$block_adt_generics_1$fuel», «open_$block_adt_generics_2», «$block_adt_generics_2$fuel»,
        «open_$block_adt_generics_4», «$block_adt_generics_4$fuel», «open_$block_adt_generics_5»,
        «$block_adt_generics_5$fuel», «open_$block_adt_generics_6», «$block_adt_generics_6$fuel»,
        «open_$block_adt_generics_8», «$block_adt_generics_8$fuel», «adt_name_at»,
        «$block_adt_name_at_0», «adt_generics_at», «$block_adt_generics_at_0», tail.1, tail.2]

def binderExec (k : BinderResume) :=
  «open_adt_generics» («open_$block_adt_generics_0» (genericSearch (adts.size + 1) k))
    adts missing name

theorem binders_exact (k : BinderResume) (extra : Nat) (fits : adts.size < 2 ^ 64) :
    let out := binderList adts missing name 0 adts.size
    binderExec adts missing name k = out ∧
    «adt_generics$fuel» (m := Option)
      (extra + binderCost adts.size + binderEntry) adts missing name = some out := by
  have width : adts.size.toUInt64.toNat = adts.size := Nat.mod_eq_of_lt fits
  have start := binder_loop adts missing name k extra 0 adts.size.toUInt64 adts.size (by simp [width])
  simpa [binderExec, «open_adt_generics», «adt_generics$fuel», binderEntry,
    «open_$block_adt_generics_0», «$block_adt_generics_0$fuel», Id.run, pure] using start

abbrev ProjectionResume := UInt64 → UInt64 → TypeNode → Value → UInt32 →
  (UInt32 → UInt32) → (UInt32 → UInt64) → Array ListRef → (UInt32 → UInt32 → Bool) →
  UInt32 → Value → Array UInt32 → Array GenericNode → (UInt32 → Value) → Array TypeNode → Value

def projectionSteps : Nat → ProjectionResume → ProjectionResume
  | 0, k => k
  | n + 1, k =>
    let more := projectionSteps n k
    let step := «open_$block_project_field_9» («open_$block_project_field_13» more)
    let join := «open_$block_project_field_12» step
    let replace := «open_$block_project_field_7» («open_$block_project_field_10» join)
      («open_$block_project_field_11» join)
    let branch := «open_$block_project_field_6» replace («open_$block_project_field_8» step)
    «open_$block_project_field_1»
      («open_$block_project_field_2» («open_$block_project_field_4» branch)
        («open_$block_project_field_5» branch))
      («open_$block_project_field_3» («open_$block_project_field_14» «open_$block_project_field_16»)
        («open_$block_project_field_15» «open_$block_project_field_16»))

variable (rows : Array GenericNode) (types : Array TypeNode) (lists : Array ListRef)
  (pool : Array UInt32) (base : UInt32 → UInt32) (mentions : UInt32 → UInt32 → Bool)
  (typed : UInt32 → Value) (facts : UInt32 → UInt64) (owner : Value)

theorem generic_name_exact (params : UInt32) (i : UInt64) :
    generic_name rows lists pool missing params i =
      ((rows[(list_at lists pool missing params i).toNat]?).map GenericNode.name).getD missing := by
  simp [generic_name, Id.run, pure, arena_width]
  cases rows[(list_at lists pool missing params i).toNat]? <;> rfl

theorem receiver_type_exact (index : UInt32) :
    receiver_type types index = (types[index.toNat]?).getD ⟨0, 0, 0, 0, 0⟩ := by
  simp [receiver_type, Id.run, pure, arena_width]
  cases types[index.toNat]? <;> rfl

def projectionFinal (v : Value) :=
  if v.bits &&& layout.owned != 0 then
    { v with bits := v.bits ||| (owner.bits &&& (layout.contended ||| layout.external)) }
  else v

def projectBinding (ty : TypeNode) (params : UInt32) (v : Value) (i : Nat) :=
  let param := generic_name rows lists pool missing params i.toUInt64
  let actual := list_at lists pool missing ty.b i.toUInt64
  if actual != missing && mentions v.ty param then
    if type_name types missing (base v.ty) == param then
      let result := typed actual
      { result with bits := result.bits ||| (v.bits &&& axisMask) }
    else { v with bits := v.bits ||| (facts actual &&& axisMask) }
  else v

def projectLoop (ty : TypeNode) (params : UInt32) (v : Value) (start count : Nat) :=
  projectionFinal owner ((List.range' start count).foldl
    (projectBinding missing rows types lists pool base mentions typed facts ty params) v)

def projectSkipCredit : Nat := 2
def projectBack : Nat := 9
def projectExit : Nat := 4
def projectCost (n : Nat) := projectBack * n + projectExit

theorem project_loop (k : ProjectionResume) (extra : Nat) (ty : TypeNode) (params : UInt32)
    (v : Value) (i bound : UInt64) (n : Nat) (range : i.toNat + n = bound.toNat) :
    let result := projectLoop missing rows types lists pool base mentions typed facts owner
      ty params v i.toNat n
    projectionSteps (n + 1) k i bound ty v params base facts lists mentions missing owner
        pool rows typed types = result ∧
    «$block_project_field_1$fuel» (m := Option) (extra + projectCost n)
        i bound ty v params base facts lists mentions missing owner pool rows typed types =
      some result := by
  induction n generalizing i v extra with
  | zero =>
    have eq : i = bound := UInt64.toNat_inj.mp range
    subst i
    simp [projectLoop, projectCost, projectExit, projectionSteps, projectionFinal,
      Id.run, pure, «open_$block_project_field_1», «$block_project_field_1$fuel»,
        «open_$block_project_field_3», «$block_project_field_3$fuel», «open_$block_project_field_14»,
        «$block_project_field_14$fuel», «open_$block_project_field_15», «$block_project_field_15$fuel»,
        «open_$block_project_field_16», «$block_project_field_16$fuel»]
    simp only [apply_ite (f := some)]
    exact ⟨rfl, rfl⟩
  | succ n ih =>
    have lt : i < bound := UInt64.lt_iff_toNat_lt.mpr (by omega)
    have next := cursor_step i bound lt
    have cost : extra + projectCost (n + 1) = extra + projectCost n + projectBack := by
      unfold projectCost; rw [Nat.mul_add, Nat.mul_one]; omega
    have lookup : projectLoop missing rows types lists pool base mentions typed facts owner
        ty params v i.toNat (n + 1) =
      projectLoop missing rows types lists pool base mentions typed facts owner ty params
        (projectBinding missing rows types lists pool base mentions typed facts ty params v i.toNat)
        (i + 1).toNat n := by
      simp [projectLoop, List.range'_succ, next]
    rw [lookup, cost, projectionSteps, projectBack, «$block_project_field_1$fuel»]
    simp [-UInt64.toNat_add, lt, projectBinding, apply_mentions, apply_type, apply_symbol,
      apply_bits, Id.run, pure, «open_$block_project_field_1», «open_$block_project_field_2»,
        «$block_project_field_2$fuel», «open_$block_project_field_4», «$block_project_field_4$fuel»,
        «open_$block_project_field_5», «$block_project_field_5$fuel», «open_$block_project_field_6»,
        «$block_project_field_6$fuel», «open_$block_project_field_7», «$block_project_field_7$fuel»,
        «open_$block_project_field_8», «$block_project_field_8$fuel», «open_$block_project_field_9»,
        «$block_project_field_9$fuel», «open_$block_project_field_10», «$block_project_field_10$fuel»,
        «open_$block_project_field_11», «$block_project_field_11$fuel», «open_$block_project_field_12»,
        «$block_project_field_12$fuel», «open_$block_project_field_13», «$block_project_field_13$fuel»]
    have skip := ih (extra + projectSkipCredit) v (i + 1) (by omega)
    rw [Nat.add_right_comm extra projectSkipCredit (projectCost n)] at skip
    by_cases supplied : list_at lists pool missing ty.b i = missing
    · simp [-UInt64.toNat_add, supplied]
      exact skip
    by_cases relevant : mentions v.ty (generic_name rows lists pool missing params i)
    · by_cases direct : type_name types missing (base v.ty) = generic_name rows lists pool missing params i <;>
        simp [-UInt64.toNat_add, supplied, relevant, direct] <;>
        exact ih extra _ (i + 1) (by omega)
    · simp [-UInt64.toNat_add, supplied, relevant]
      exact skip

variable (readField : UInt32 → UInt32 → Value) (paramsFor : UInt32 → UInt32) (key : UInt32)

def projectionEntry : Nat := 2

def projectionExec (k : ProjectionResume) :=
  let count := (list_len lists (paramsFor owner.name)).toNat
  «open_project_field» («open_$block_project_field_0» (projectionSteps (count + 1) k))
    rows types lists pool missing readField paramsFor base mentions typed facts owner key

def projectedValue :=
  let params := paramsFor owner.name
  projectLoop missing rows types lists pool base mentions typed facts owner
    (receiver_type types (base owner.ty)) params (readField owner.name key)
    0 (list_len lists params).toNat

theorem project_field_exact (k : ProjectionResume) (extra : Nat) :
    let count := (list_len lists (paramsFor owner.name)).toNat
    let result := projectedValue missing rows types lists pool base mentions typed facts owner readField paramsFor key
    projectionExec missing rows types lists pool base mentions typed facts owner readField paramsFor key k = result ∧
    «project_field$fuel» (m := Option) (extra + projectCost count + projectionEntry)
      rows types lists pool missing readField paramsFor base mentions typed facts owner key = some result := by
  let params := paramsFor owner.name
  let bound := list_len lists params
  have start := project_loop missing rows types lists pool base mentions typed facts owner k extra
    (receiver_type types (base owner.ty)) params (readField owner.name key) 0 bound bound.toNat (by simp)
  simpa [projectionExec, projectedValue, «open_project_field», «project_field$fuel», projectionEntry,
    «open_$block_project_field_0», «$block_project_field_0$fuel», apply_symbol, apply_field, Id.run, pure,
      params, bound] using start

theorem binding_restriction (ty : TypeNode) (params : UInt32) (v : Value)
    (i : Nat) (a : Axis) (required : has v.bits (restriction a) = true) :
    has (projectBinding missing rows types lists pool base mentions typed facts ty params v i).bits
      (restriction a) = true := by
  unfold projectBinding
  dsimp only
  split
  · split
    · exact (emitted_merge _ v.bits axisMask _).mpr (Or.inr ⟨required, by cases a <;> decide⟩)
    · exact (emitted_merge v.bits _ axisMask _).mpr (Or.inl required)
  · exact required

/-- No argument in the substitution list can erase a declared restriction. -/
theorem projection_restriction (k : ProjectionResume) (a : Axis)
    (required : has (readField owner.name key).bits (restriction a) = true) :
    has (projectionExec missing rows types lists pool base mentions typed facts
      owner readField paramsFor key k).bits (restriction a) = true := by
  rw [(project_field_exact missing rows types lists pool base mentions typed facts
    owner readField paramsFor key k 0).1]
  unfold projectedValue projectLoop
  have keep (ty : TypeNode) (params : UInt32) (is : List Nat) (v : Value)
      (held : has v.bits (restriction a) = true) :
      has (is.foldl (projectBinding missing rows types lists pool base mentions typed facts ty params)
        v).bits (restriction a) = true := by
    induction is generalizing v with
    | nil => exact held
    | cons i is ih =>
      exact ih _ (binding_restriction missing rows types lists pool base mentions typed facts ty params v i a held)
  dsimp only
  unfold projectionFinal
  split
  · exact (emitted_merge _ owner.bits (layout.contended ||| layout.external) _).mpr
      (Or.inl (keep _ _ _ _ required))
  · exact keep _ _ _ _ required

/-- An owned projected value inherits contention and external storage from
its owner. A value without the owned flag returns unchanged. -/
theorem projection_bits (v : Value) (b : Bit) :
    has (projectionFinal owner v).bits b = true ↔
      has v.bits b = true ∨
      (v.bits &&& layout.owned ≠ 0 ∧ has owner.bits b = true ∧
        has (layout.contended ||| layout.external) b = true) := by
  unfold projectionFinal
  by_cases owned : v.bits &&& layout.owned = 0
  · simp [owned]
  · simp [owned, has]

theorem place_projection (exprs : Array ExprNode) (locals : Array Local)
    (projectCut : ProjectionResume) (binderCut : BinderResume) (k : PlaceResume)
    (extra : Nat) (fits : adts.size < 2 ^ 64) {x root : ExprNode} {keys : List UInt32}
    (path : ReceiverPath (exprRead exprs) x keys root) :
    let project := fun v f =>
      projectionExec missing rows types lists pool base mentions typed facts v readField
        (fun o => binderExec adts missing o binderCut) f projectCut
    let actual := fun v f =>
      projectedValue missing rows types lists pool base mentions typed facts v readField
        (fun o => binderList adts missing o 0 adts.size) f
    let result := receiverPlace actual locals keys root
    placeSteps (keys.length + 1 + extra) k (receiver_expr exprs) project locals x = result ∧
    «place$fuel» (m := Option) (placeFuel keys.length + extra)
      (receiver_expr exprs) project locals x = some result := by
  have read : receiver_expr exprs = exprRead exprs := funext (receiver_expr_exact exprs)
  have binders : (fun o => binderExec adts missing o binderCut) =
      (fun o => binderList adts missing o 0 adts.size) := by
    funext o
    exact (binders_exact adts missing o binderCut extra fits).1
  have same (v : Value) (f : UInt32) :=
    (project_field_exact missing rows types lists pool base mentions typed facts v readField
      (fun o => binderList adts missing o 0 adts.size) f projectCut extra).1
  dsimp only
  rw [read, binders, funext (fun v => funext (same v))]
  exact place_path (exprRead exprs) path _ locals k extra

end
end Vesper.ModalCorrespondence
