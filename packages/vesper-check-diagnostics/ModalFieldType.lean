namespace Vesper.ModalCorrespondence
open TableEquations
noncomputable section

abbrev FieldTables := Array AdtNode → UInt32 → Array FieldNode → Array ListRef →
  UInt32 → UInt32 → Array UInt32 → Array VariantNode → UInt32
abbrev AdtResume := UInt64 → UInt64 → FieldTables
abbrev VariantResume := UInt64 → UInt64 → UInt64 → UInt64 → AdtNode → FieldTables
abbrev FieldResume := UInt64 → UInt64 → UInt64 → UInt64 → UInt64 → UInt64 →
  AdtNode → VariantNode → FieldTables

def fieldSteps (variant : VariantResume) : Nat → FieldResume → FieldResume
  | 0, cut => cut
  | n + 1, cut =>
    let more := fieldSteps variant n cut
    «open_$block_field_type_10»
      («open_$block_field_type_11» «open_$block_field_type_13»
        («open_$block_field_type_14» («open_$block_field_type_15» («open_$block_field_type_17» more))))
      («open_$block_field_type_12» («open_$block_field_type_18» variant))

def variantSteps (cut : FieldResume) (adt : AdtResume) : Nat → VariantResume → VariantResume
  | 0, k => k
  | n + 1, k =>
    let more := variantSteps cut adt n k
    let fields : FieldResume := fun j v i a l b => fieldSteps more (b.toNat + 1) cut j v i a l b
    «open_$block_field_type_7» («open_$block_field_type_8» fields)
      («open_$block_field_type_9» («open_$block_field_type_6» («open_$block_field_type_19» adt)))

def adtSteps (cut : FieldResume) (k : VariantResume) : Nat → AdtResume → AdtResume
  | 0, rest => rest
  | n + 1, rest =>
    let more := adtSteps cut k n rest
    let variants : VariantResume := fun j bound => variantSteps cut more (bound.toNat + 1) k j bound
    «open_$block_field_type_1»
      («open_$block_field_type_2» («open_$block_field_type_4» variants)
        («open_$block_field_type_5» («open_$block_field_type_6» («open_$block_field_type_19» more))))
      «open_$block_field_type_3»

def fieldBack : Nat := 5
def fieldExit : Nat := 3
def fieldCost (n : Nat) := fieldBack * n + fieldExit

variable (adts : Array AdtNode) (variants : Array VariantNode) (fields : Array FieldNode)
  (lists : Array ListRef) (pool : Array UInt32) (missing owner key : UInt32)

def declaredField (v : VariantNode) (start n : Nat) :=
  (List.range' start n).findSome? fun idx =>
    let row := field_node fields missing (list_at lists pool missing v.fields idx.toUInt64)
    if row.name == key then some row.ty else none

private theorem cursor_step (x bound : UInt64) (lt : x < bound) :
    (x + 1).toNat = x.toNat + 1 := by
  rw [UInt64.toNat_add]
  exact Nat.mod_eq_of_lt (by
    change x.toNat + 1 < 2 ^ 64
    have h := UInt64.lt_iff_toNat_lt.mp lt
    have := bound.toNat_lt
    omega)

theorem field_loop (variant : VariantResume) (cut : FieldResume) (extra : Nat)
    (j vBound i aBound : UInt64) (a : AdtNode) (v : VariantNode) (l bound : UInt64) (n : Nat)
    (range : l.toNat + n = bound.toNat) :
    let hit := declaredField fields lists pool missing key v l.toNat n
    fieldSteps variant (n + 1) cut j vBound i aBound l bound a v
        adts key fields lists missing owner pool variants =
      hit.getD (variant (j + 1) vBound i aBound a adts key fields lists missing owner pool variants) ∧
    «$block_field_type_10$fuel» (m := Option) (extra + fieldCost n) j vBound i aBound l bound a v
        adts key fields lists missing owner pool variants =
      hit.orElse (fun _ => «$block_field_type_7$fuel» (m := Option) extra
        (j + 1) vBound i aBound a adts key fields lists missing owner pool variants) := by
  induction n generalizing l with
  | zero =>
    have eq : l = bound := UInt64.toNat_inj.mp range
    subst l
    simp [fieldSteps, fieldCost, fieldExit, declaredField, Id.run, pure, «open_$block_field_type_10»,
      «$block_field_type_10$fuel», «open_$block_field_type_12», «$block_field_type_12$fuel»,
      «open_$block_field_type_18», «$block_field_type_18$fuel»]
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
    rw [lookup, cost, fieldSteps, fieldBack]
    by_cases found : row.name = key <;>
      simp only [row] at found ⊢ <;>
      simp [-UInt64.toNat_add, Id.run, pure, lt, found, «open_$block_field_type_10»,
        «$block_field_type_10$fuel», «open_$block_field_type_11», «$block_field_type_11$fuel»,
        «open_$block_field_type_13», «$block_field_type_13$fuel», «open_$block_field_type_14»,
        «$block_field_type_14$fuel», «open_$block_field_type_15», «$block_field_type_15$fuel»,
        «open_$block_field_type_17», «$block_field_type_17$fuel», tail.1, tail.2]
def variantAt (a : AdtNode) (j : UInt64) :=
  variant_node variants missing (list_at lists pool missing a.variants j)

def variantField (a : AdtNode) (start n : Nat) :=
  (List.range' start n).findSome? fun index =>
    let v := variantAt variants lists pool missing a index.toUInt64
    declaredField fields lists pool missing key v 0 (list_len lists v.fields).toNat

def variantExit : Nat := 4
def variantEnter : Nat := 2

def variantCost (a : AdtNode) : Nat → Nat → Nat
  | _, 0 => variantExit
  | start, n + 1 =>
    let v := variantAt variants lists pool missing a start.toUInt64
    variantCost a (start + 1) n + fieldCost (list_len lists v.fields).toNat + variantEnter

theorem variant_loop (adt : AdtResume) (cut : FieldResume) (k : VariantResume)
    (extra : Nat) (i aBound : UInt64) (a : AdtNode) (j bound : UInt64)
    (n : Nat) (range : j.toNat + n = bound.toNat) :
    let hit := variantField variants fields lists pool missing key a j.toNat n
    variantSteps cut adt (n + 1) k j bound i aBound a adts key fields lists missing owner pool variants =
      hit.getD (adt (i + 1) aBound adts key fields lists missing owner pool variants) ∧
    «$block_field_type_7$fuel» (m := Option)
        (extra + variantCost variants lists pool missing a j.toNat n)
        j bound i aBound a adts key fields lists missing owner pool variants =
      hit.orElse (fun _ => «$block_field_type_1$fuel» (m := Option)
        extra (i + 1) aBound adts key fields lists missing owner pool variants) := by
  induction n generalizing j with
  | zero =>
    have eq : j = bound := UInt64.toNat_inj.mp range
    subst j
    simp [variantSteps, variantCost, variantExit, variantField, Id.run, pure, «open_$block_field_type_7»,
      «$block_field_type_7$fuel», «open_$block_field_type_9», «$block_field_type_9$fuel»,
      «open_$block_field_type_6», «$block_field_type_6$fuel», «open_$block_field_type_19»,
      «$block_field_type_19$fuel»]
  | succ n ih =>
    have lt : j < bound := UInt64.lt_iff_toNat_lt.mpr (by omega)
    have next := cursor_step j bound lt
    have tail := ih (j + 1) (by omega)
    let v := variantAt variants lists pool missing a j
    let size := list_len lists v.fields
    let budget := extra + variantCost variants lists pool missing a (j + 1).toNat n
    have inner := field_loop adts variants fields lists pool missing owner key
      (variantSteps cut adt (n + 1) k) cut budget j bound i aBound a v 0 size size.toNat (by simp)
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
    rw [lookup, cost, variantSteps, variantEnter]
    simp [-UInt64.toNat_add, Id.run, pure, lt, «open_$block_field_type_7», «$block_field_type_7$fuel»,
      «open_$block_field_type_8», «$block_field_type_8$fuel»]
    rw [show variant_node variants missing (list_at lists pool missing a.variants j) = v from rfl]
    rw [inner.1, inner.2, tail.1, UInt64.toNat_zero]
    unfold budget
    rw [tail.2]
    cases declaredField fields lists pool missing key v 0 size.toNat <;> simp

def fieldDeclaration (start n : Nat) :=
  ((List.range' start n).findSome? fun index =>
    let a := adt_node adts missing index.toUInt64
    if a.name == owner then
      variantField variants fields lists pool missing key a 0 (list_len lists a.variants).toNat
    else none).getD missing

def adtEnter : Nat := 3
def adtSkip : Nat := 5
def adtExit : Nat := 2

def adtCost : Nat → Nat → Nat
  | _, 0 => adtExit
  | start, n + 1 =>
    let a := adt_node adts missing start.toUInt64
    adtCost (start + 1) n +
      if a.name == owner then
        variantCost variants lists pool missing a 0 (list_len lists a.variants).toNat + adtEnter
      else adtSkip

theorem adt_field_loop (cut : FieldResume) (k : VariantResume) (rest : AdtResume)
    (extra : Nat) (i bound : UInt64) (n : Nat) (range : i.toNat + n = bound.toNat) :
    let result := fieldDeclaration adts variants fields lists pool missing owner key i.toNat n
    adtSteps cut k (n + 1) rest i bound adts key fields lists missing owner pool variants = result ∧
    «$block_field_type_1$fuel» (m := Option)
        (extra + adtCost adts variants lists pool missing owner i.toNat n)
        i bound adts key fields lists missing owner pool variants = some result := by
  induction n generalizing i with
  | zero =>
    have eq : i = bound := UInt64.toNat_inj.mp range
    subst i
    simp [adtSteps, adtCost, adtExit, fieldDeclaration, Id.run, pure, «open_$block_field_type_1»,
      «$block_field_type_1$fuel», «open_$block_field_type_3», «$block_field_type_3$fuel»]
  | succ n ih =>
    have lt : i < bound := UInt64.lt_iff_toNat_lt.mpr (by omega)
    have next := cursor_step i bound lt
    have tail := ih (i + 1) (by omega)
    let a := adt_node adts missing i
    let size := list_len lists a.variants
    let budget := extra + adtCost adts variants lists pool missing owner (i + 1).toNat n
    by_cases matchOwner : a.name = owner
    · have middle := variant_loop adts variants fields lists pool missing owner key
        (adtSteps cut k (n + 1) rest) cut k budget i bound a 0 size size.toNat (by simp)
      have cost : extra + adtCost adts variants lists pool missing owner i.toNat (n + 1) =
          budget + variantCost variants lists pool missing a 0 size.toNat + adtEnter := by
        rw [adtCost]
        simp [budget, next, ← show a = adt_node adts missing i from rfl, matchOwner, size, Nat.add_assoc]
      have lookup : fieldDeclaration adts variants fields lists pool missing owner key i.toNat (n + 1) =
          (variantField variants fields lists pool missing key a 0 size.toNat).getD
            (fieldDeclaration adts variants fields lists pool missing owner key (i + 1).toNat n) := by
        simp [fieldDeclaration, List.range'_succ, List.findSome?_cons, next, size,
          ← show a = adt_node adts missing i from rfl, matchOwner]
        cases variantField variants fields lists pool missing key a 0 (list_len lists a.variants).toNat <;> rfl
      rw [lookup, cost, adtSteps, adtEnter]
      simp [-UInt64.toNat_add, Id.run, pure, lt, ← show a = adt_node adts missing i from rfl,
        matchOwner, «open_$block_field_type_1», «$block_field_type_1$fuel», «open_$block_field_type_2»,
          «$block_field_type_2$fuel», «open_$block_field_type_4», «$block_field_type_4$fuel»]
      simp only [UInt64.toNat_zero] at middle
      rw [middle.1, middle.2, tail.1]
      unfold budget
      rw [tail.2]
      cases variantField variants fields lists pool missing key a 0 size.toNat <;> simp
    · have cost : extra + adtCost adts variants lists pool missing owner i.toNat (n + 1) =
          budget + adtSkip := by
        rw [adtCost]
        simp [budget, next, ← show a = adt_node adts missing i from rfl, matchOwner, Nat.add_assoc]
      have lookup : fieldDeclaration adts variants fields lists pool missing owner key i.toNat (n + 1) =
          fieldDeclaration adts variants fields lists pool missing owner key (i + 1).toNat n := by
        simp [fieldDeclaration, List.range'_succ, next,
          ← show a = adt_node adts missing i from rfl, matchOwner]
      rw [lookup, cost, adtSteps, adtSkip]
      simpa [-UInt64.toNat_add, Id.run, pure, lt, ← show a = adt_node adts missing i from rfl,
        matchOwner, «open_$block_field_type_1», «$block_field_type_1$fuel», «open_$block_field_type_2»,
          «$block_field_type_2$fuel», «open_$block_field_type_5», «$block_field_type_5$fuel»,
          «open_$block_field_type_6», «$block_field_type_6$fuel», «open_$block_field_type_19»,
          «$block_field_type_19$fuel», budget] using tail

def fieldTypeExec (cut : FieldResume) (k : VariantResume) (rest : AdtResume) :=
  «open_field_type» («open_$block_field_type_0» (adtSteps cut k (adts.size + 1) rest))
    adts variants fields lists pool missing owner key

def fieldEntryCost : Nat := 2

theorem field_type_exact (cut : FieldResume) (k : VariantResume) (rest : AdtResume)
    (extra : Nat) (fits : adts.size < 2 ^ 64) :
    let answer := fieldDeclaration adts variants fields lists pool missing owner key 0 adts.size
    fieldTypeExec adts variants fields lists pool missing owner key cut k rest = answer ∧
    «field_type$fuel» (m := Option)
        (extra + adtCost adts variants lists pool missing owner 0 adts.size + fieldEntryCost)
        adts variants fields lists pool missing owner key = some answer := by
  have width : adts.size.toUInt64.toNat = adts.size := Nat.mod_eq_of_lt fits
  have start := adt_field_loop adts variants fields lists pool missing owner key cut k rest extra
    0 adts.size.toUInt64 adts.size (by simp [width])
  simpa [fieldTypeExec, «open_field_type», «open_$block_field_type_0», fieldEntryCost,
    «field_type$fuel», «$block_field_type_0$fuel», Id.run, pure] using start

def missingExpr : ExprNode := ⟨0, 0, 0, 0, 0, 0, 0, 0⟩

theorem receiver_expr_exact (exprs : Array ExprNode) (index : UInt32) :
    receiver_expr exprs index = (exprs[index.toNat]?).getD missingExpr := by
  simp [receiver_expr, read_expr, arena_width, Id.run, pure]
  cases exprs[index.toNat]? <;> rfl

theorem receiver_variant_exact (index : UInt32) :
    variant_node variants missing index = (variants[index.toNat]?).getD ⟨missing, missing, false⟩ := by
  simp [variant_node, arena_width, Id.run, pure]
  cases variants[index.toNat]? <;> rfl

def unknownModality : UInt8 := 3

theorem receiver_field_exact (index : UInt32) :
    field_node fields missing index =
      (fields[index.toNat]?).getD ⟨missing, missing, unknownModality, 0⟩ := by
  simp [field_node, arena_width, Id.run, pure]
  cases fields[index.toNat]? <;> rfl

theorem receiver_adt_exact (index : UInt64) (fits : index.toNat < 2 ^ 32) :
    adt_node adts missing index =
      (adts[index.toNat]?).getD ⟨missing, 0, missing, missing, false, false, 0, false, 0, 0⟩ := by
  have width : (UInt32.ofInt ↑index.toNat).toNat = index.toNat := by
    simp [UInt32.ofInt]; omega
  have wide : (UInt64.ofInt ↑index.toNat).toNat = index.toNat := by
    have := index.toNat_lt
    simp [UInt64.ofInt]; omega
  simp [adt_node, wide, width, Id.run, pure]
  cases adts[index.toNat]? <;> rfl

def exprRead (exprs : Array ExprNode) (index : UInt32) :=
  (exprs[index.toNat]?).getD missingExpr

/-- Field paths of a self receiver, with every table supplied by the
projection. The implementation and field searches use arbitrary cuts. -/
theorem self_projection (impls : Array ImplNode) (types : Array TypeNode)
    (exprs : Array ExprNode) (fieldCut : FieldResume) (variantCut : VariantResume)
    (adtCut : AdtResume) (methodCut : MethodResume) (implCut : ImplResume) (k : OwnerResume)
    (extra : Nat) (fitAdt : adts.size < 2 ^ 64) (fitImpl : impls.size < 2 ^ 64)
    {x root : ExprNode} {keys : List UInt32} (path : ReceiverPath (exprRead exprs) x keys root)
    (selfName caller : UInt32) :
    let lookup := fun fid => implOwnerExec impls types lists pool missing fid methodCut implCut
    let field := fun o f =>
      fieldTypeExec adts variants fields lists pool missing o f fieldCut variantCut adtCut
    let expected := receiverOwner (firstOwner impls types lists pool missing)
      (fun o f => fieldDeclaration adts variants fields lists pool missing o f 0 adts.size)
      (type_name types missing) selfName missing caller keys root
    ownerSteps (keys.length + 1 + extra) k (receiver_expr exprs) lookup field
      (type_name types missing) selfName missing caller x = expected ∧
    «self_owner$fuel» (m := Option) (ownerFuel keys.length + extra) (receiver_expr exprs)
      lookup field (type_name types missing) selfName missing caller x = some expected := by
  have read : receiver_expr exprs = exprRead exprs := funext (receiver_expr_exact exprs)
  have typesOf : (fun o f =>
      fieldTypeExec adts variants fields lists pool missing o f fieldCut variantCut adtCut) =
      (fun o f => fieldDeclaration adts variants fields lists pool missing o f 0 adts.size) := by
    funext o f
    exact (field_type_exact adts variants fields lists pool missing o f
      fieldCut variantCut adtCut extra fitAdt).1
  dsimp only
  rw [read, typesOf]
  exact enclosing_receiver impls types lists pool missing methodCut implCut extra fitImpl
    (exprRead exprs) path _ _ selfName caller k

end
end Vesper.ModalCorrespondence
