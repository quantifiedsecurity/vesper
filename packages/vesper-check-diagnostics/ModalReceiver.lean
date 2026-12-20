namespace Vesper.ModalCorrespondence
open TableEquations
noncomputable section

abbrev ReadExpr := UInt32 → ExprNode
abbrev ProjectField := Value → UInt32 → Value
abbrev PlaceResume := ReadExpr → ProjectField → Array Local → ExprNode → Option Value
abbrev OwnerResume := ReadExpr → (UInt32 → UInt32) → (UInt32 → UInt32 → UInt32) →
  (UInt32 → UInt32) → UInt32 → UInt32 → UInt32 → ExprNode → UInt32

def exprNameTag : UInt8 := 2
def exprFieldTag : UInt8 := 7

/-- A finite receiver path, with the outermost field at the head. -/
inductive ReceiverPath (read : ReadExpr) : ExprNode → List UInt32 → ExprNode → Prop where
  | stop {x} : x.kind ≠ exprFieldTag → ReceiverPath read x [] x
  | field {x keys root} : x.kind = exprFieldTag → ReceiverPath read (read x.a) keys root →
      ReceiverPath read x (x.b :: keys) root

def placeSteps : Nat → PlaceResume → PlaceResume
  | 0, k => k
  | n + 1, k =>
    let next := placeSteps n k
    let miss := «open_$block_place_10» «open_$block_place_3»
    «open_place» («open_$block_place_0»
      («open_$block_place_1» «open_$block_place_5»
        («open_$block_place_6» («open_$block_place_4» «open_$block_place_3»)))
      («open_$block_place_2» («open_$block_place_8» next «open_$block_place_12»
        («open_$block_place_13» («open_$block_place_11» miss))) («open_$block_place_9» miss)))

def ownerSteps : Nat → OwnerResume → OwnerResume
  | 0, k => k
  | n + 1, k =>
    let next := ownerSteps n k
    let miss := «open_$block_self_owner_13» «open_$block_self_owner_10»
    let lookup := «open_$block_self_owner_11» «open_$block_self_owner_14»
      («open_$block_self_owner_15» («open_$block_self_owner_16» miss))
    let field := «open_$block_self_owner_8» next lookup («open_$block_self_owner_12» miss)
    let branch := «open_$block_self_owner_3» «open_$block_self_owner_4»
      («open_$block_self_owner_5» («open_$block_self_owner_6» field
        («open_$block_self_owner_9» «open_$block_self_owner_10»)))
    «open_self_owner» («open_$block_self_owner_0»
      («open_$block_self_owner_1» branch) («open_$block_self_owner_2» branch))

-- The longest terminal branch and the number of CFG calls before
-- the recursive edge determine sufficient fuel at any field depth.
def placeEdgeCost : Nat := 4
def placeTerminalCost : Nat := 6
def ownerEdgeCost : Nat := 7
def ownerTerminalCost : Nat := 8

def placeFuel (depth : Nat) := placeEdgeCost * depth + placeTerminalCost
def ownerFuel (depth : Nat) := ownerEdgeCost * depth + ownerTerminalCost

def receiverPlace (project : ProjectField) (rows : Array Local)
    (keys : List UInt32) (root : ExprNode) : Option Value :=
  let base := if root.kind == exprNameTag then
    (rows[(local_row rows root.a).toNat]?).map Local.value else none
  keys.foldr (fun key acc => acc.map (project · key)) base

def receiverOwner (lookup : UInt32 → UInt32) (field : UInt32 → UInt32 → UInt32)
    (typeName : UInt32 → UInt32) (selfName absent caller : UInt32)
    (keys : List UInt32) (root : ExprNode) : UInt32 :=
  let base := if root.kind == exprNameTag && root.a == selfName then lookup caller else absent
  keys.foldr (fun key acc =>
    if acc == absent || field acc key == absent then absent else typeName (field acc key)) base

variable (read : ReadExpr) {x root : ExprNode} {keys : List UInt32}

theorem place_path (path : ReceiverPath read x keys root) (project : ProjectField)
    (rows : Array Local) (k : PlaceResume) (extra : Nat) :
    let result := receiverPlace project rows keys root
    placeSteps (keys.length + 1 + extra) k read project rows x = result ∧
    «place$fuel» (m := Option) (placeFuel keys.length + extra) read project rows x = some result := by
  induction path with
  | @stop x done =>
    simp only [List.length_nil, placeFuel, Nat.mul_zero, Nat.zero_add, Nat.add_comm 1 extra,
      Nat.add_comm placeTerminalCost extra]
    unfold placeTerminalCost
    unfold exprFieldTag at done
    by_cases test : x.kind = exprNameTag <;> unfold exprNameTag at test <;>
      simp [placeSteps, receiverPlace, exprNameTag, «open_$block_place_5», «$block_place_5$fuel»,
        «open_$block_place_3», «$block_place_3$fuel», «open_$block_place_4», «$block_place_4$fuel»,
        «open_$block_place_6», «$block_place_6$fuel», «open_$block_place_1», «$block_place_1$fuel»,
        «open_$block_place_10», «$block_place_10$fuel», «open_$block_place_11»,
        «open_$block_place_13», «open_$block_place_9», «$block_place_9$fuel», «open_$block_place_0»,
        «$block_place_0$fuel», «open_$block_place_2», «$block_place_2$fuel», «open_place»,
        «place$fuel», Id.run, pure, test, done]
    cases rows[(local_row rows x.a).toNat]? <;> simp
  | @field x keys root field path ih =>
    have step : placeFuel (keys.length + 1) + extra = placeFuel keys.length + extra + placeEdgeCost := by
      unfold placeFuel; rw [Nat.mul_add, Nat.mul_one]; omega
    simp only [List.length_cons, step, show keys.length + 1 + 1 + extra =
      keys.length + 1 + extra + 1 by omega]
    unfold placeEdgeCost
    rw [placeSteps, «place$fuel»]
    unfold exprFieldTag at field
    simp [«open_$block_place_3», «$block_place_3$fuel», «open_$block_place_12», «$block_place_12$fuel»,
        «open_$block_place_10», «$block_place_10$fuel», «open_$block_place_11»,
        «$block_place_11$fuel», «open_$block_place_13», «$block_place_13$fuel»,
        «open_$block_place_0», «$block_place_0$fuel», «open_$block_place_2», «$block_place_2$fuel»,
        «open_$block_place_8», «$block_place_8$fuel», «open_place», apply_expr_at,
        apply_project_field, Id.run, pure, field, ih.1, ih.2]
    rw [show placeFuel keys.length + extra = (placeEdgeCost * keys.length + extra) + placeTerminalCost by
      unfold placeFuel; omega]
    unfold placeTerminalCost
    have eq : receiverPlace project rows (x.b :: keys) root =
        (receiverPlace project rows keys root).map (project · x.b) := by rfl
    rw [eq]
    cases receiverPlace project rows keys root <;> simp

theorem owner_path (path : ReceiverPath read x keys root) (lookup : UInt32 → UInt32)
    (field : UInt32 → UInt32 → UInt32) (typeName : UInt32 → UInt32)
    (selfName absent caller : UInt32) (k : OwnerResume) (extra : Nat) :
    let result := receiverOwner lookup field typeName selfName absent caller keys root
    ownerSteps (keys.length + 1 + extra) k read lookup field typeName selfName absent caller x = result ∧
    «self_owner$fuel» (m := Option) (ownerFuel keys.length + extra)
      read lookup field typeName selfName absent caller x = some result := by
  induction path with
  | @stop x done =>
    simp only [List.length_nil, ownerFuel, Nat.mul_zero, Nat.zero_add, Nat.add_comm 1 extra,
      Nat.add_comm ownerTerminalCost extra]
    unfold ownerTerminalCost
    unfold exprFieldTag at done
    by_cases test : x.kind = exprNameTag <;> unfold exprNameTag at test <;>
      by_cases selfRoot : x.a = selfName <;>
      simp [ownerSteps, receiverOwner, exprNameTag, «open_$block_self_owner_4»,
        «$block_self_owner_4$fuel», «open_$block_self_owner_10», «$block_self_owner_10$fuel»,
        «open_$block_self_owner_9», «$block_self_owner_9$fuel», «open_$block_self_owner_0»,
        «$block_self_owner_0$fuel», «open_$block_self_owner_1», «$block_self_owner_1$fuel»,
        «open_$block_self_owner_2», «$block_self_owner_2$fuel», «open_$block_self_owner_3»,
        «$block_self_owner_3$fuel», «open_$block_self_owner_5», «$block_self_owner_5$fuel»,
        «open_$block_self_owner_6», «$block_self_owner_6$fuel», «open_self_owner», «self_owner$fuel»,
        apply_symbol, Id.run, pure, test, selfRoot, done]
  | @field x keys root hit path ih =>
    have step : ownerFuel (keys.length + 1) + extra = ownerFuel keys.length + extra + ownerEdgeCost := by
      unfold ownerFuel; rw [Nat.mul_add, Nat.mul_one]; omega
    simp only [List.length_cons, step, show keys.length + 1 + 1 + extra =
      keys.length + 1 + extra + 1 by omega]
    unfold ownerEdgeCost
    rw [ownerSteps, «self_owner$fuel»]
    unfold exprFieldTag at hit
    simp [«open_$block_self_owner_14», «$block_self_owner_14$fuel», «open_$block_self_owner_10»,
        «$block_self_owner_10$fuel», «open_$block_self_owner_13», «$block_self_owner_13$fuel»,
        «open_$block_self_owner_16», «$block_self_owner_16$fuel», «open_$block_self_owner_15»,
        «$block_self_owner_15$fuel», «open_$block_self_owner_11», «$block_self_owner_11$fuel»,
        «open_$block_self_owner_12», «$block_self_owner_12$fuel», «open_$block_self_owner_0»,
        «$block_self_owner_0$fuel», «open_$block_self_owner_2», «$block_self_owner_2$fuel»,
        «open_$block_self_owner_3», «$block_self_owner_3$fuel», «open_$block_self_owner_5»,
        «$block_self_owner_5$fuel», «open_$block_self_owner_6», «$block_self_owner_6$fuel»,
        «open_$block_self_owner_8», «$block_self_owner_8$fuel», «open_self_owner», apply_expr_at,
        apply_symbol, apply_field_type, Id.run, pure, hit, ih.1, ih.2]
    rw [show ownerFuel keys.length + extra = (ownerEdgeCost * keys.length + extra) + ownerTerminalCost by
      unfold ownerFuel; omega]
    unfold ownerTerminalCost
    simp [receiverOwner]
    grind
theorem select_method_exact (fallback : ExprNode → UInt32) (method : UInt32 → UInt32 → UInt32)
    (v : Value) (x target : ExprNode) (absent : UInt32) :
    select_method fallback method v x target absent =
      let id := method (if v.name == absent then fallback x else v.name) target.b
      (id, if id == absent then 0 else 1) := by
  simp [select_method, apply_field_type, apply_owner, Id.run, pure]
  grind

/-- Dispatch for a place receiver follows its inferred nominal type. An
untyped receiver tries the caller's implementation and the fields of self.
The count is zero on a miss, so the direct call cannot consume a receiver. -/
theorem receiver_method (path : ReceiverPath read x keys root) (project : ProjectField)
    (rows : Array Local) (p : PlaceResume) (k : OwnerResume) (extra : Nat)
    (lookup : UInt32 → UInt32) (field : UInt32 → UInt32 → UInt32) (typeName : UInt32 → UInt32)
    (selfName absent caller : UInt32) (target : ExprNode)
    (impls : Array ImplNode) (types : Array TypeNode) (lists : Array ListRef)
    (pool : Array UInt32) (functions : Array FnNode) (t : TextTable)
    (receiver name : String) (valid : t.unique) (missing : t.spell absent = none)
    (fits : impls.size < 2 ^ 64) (query : t.spell target.b = some name)
    (v : Value) (place : receiverPlace project rows keys root = some v)
    (owner : t.spell (if v.name == absent then
        receiverOwner lookup field typeName selfName absent caller keys root else v.name) = some receiver) :
    let depth := keys.length + 1 + extra
    let fallback := ownerSteps depth k read lookup field typeName selfName absent caller
    let method := fun o key => method_row impls types lists pool functions o key absent
    let id := firstUsable (spelledImpl impls types lists pool functions t receiver name absent)
      absent 0 impls.size
    placeSteps depth p read project rows x = some v ∧
    «place$fuel» (m := Option) (placeFuel keys.length + extra) read project rows x = some (some v) ∧
    «self_owner$fuel» (m := Option) (ownerFuel keys.length + extra)
        read lookup field typeName selfName absent caller x = some (fallback x) ∧
    select_method fallback method v x target absent = (id, if id == absent then 0 else 1) := by
  obtain ⟨loc, locFuel⟩ := place_path read path project rows p extra
  obtain ⟨base, baseFuel⟩ := owner_path read path lookup field typeName selfName absent caller k extra
  rw [place] at loc locFuel
  refine ⟨loc, locFuel, baseFuel.trans (congrArg some base.symm), ?_⟩
  rw [select_method_exact]
  simp only [base, method_row_exact impls types lists pool functions valid owner query absent missing fits]

end
end Vesper.ModalCorrespondence
