namespace Vesper.ModalCorrespondence.Dispatch
noncomputable section

def inPass : UInt8 := 0
abbrev Visitor (S : Type) := S → UInt32 → Bool → UInt8 → Value × S

variable {S : Type} (read : ReadExpr) (project : ExprNode → Option Value)
  (fallback : ExprNode → UInt32) (method : UInt32 → UInt32 → UInt32)
  (associated : UInt32 → UInt32) (step : Visitor S) (absent : UInt32) (s : S) (e : ExprNode) (ghost sealed : Bool)

/-- A receiver consumes one parameter only on a successful method search.
An unsealed miss visits the callee precisely once, retaining its flow. A
plain name that is not itself callable is looked up as an associated path. -/
def finish (id : UInt32) : (UInt32 × UInt64 × Value) × S :=
  if id = absent then
    if sealed then ((absent, (0 : UInt64), plain absent 0), s)
    else
      let (value, next) := step s e.a ghost inPass
      ((if value.callable = absent ∧ (read e.a).kind = exprNameTag then associated (read e.a).a
        else value.callable, (0 : UInt64), value), next)
  else ((id, 1, plain absent 0), s)

def candidate (target : ExprNode) : UInt32 :=
  if target.kind = exprFieldTag then
    let x := read target.a
    match project x with
    | none => absent
    | some v => method (if v.name = absent then fallback x else v.name) target.b
  else absent

theorem resolve_exact :
    Vesper.resolve read project fallback method associated step absent s e ghost sealed =
      finish read associated step absent s e ghost sealed
        (candidate read project fallback method absent (read e.a)) := by
  by_cases tag : (read e.a).kind = exprFieldTag
  · unfold exprFieldTag at tag
    cases loc : project (read (read e.a).a) with
    | none => cases sealed <;> simp [Vesper.resolve, candidate, finish, exprFieldTag, exprNameTag, inPass,
        Id.run, pure, tag, loc]
    | some value =>
      by_cases known : value.name = absent
      · by_cases hit : method (fallback (read (read e.a).a)) (read e.a).b = absent <;>
          cases sealed <;> simp [Vesper.resolve, candidate, finish, exprFieldTag, exprNameTag, inPass,
            Id.run, pure, tag, loc, known, hit]
      · by_cases hit : method value.name (read e.a).b = absent <;>
          cases sealed <;> simp [Vesper.resolve, candidate, finish, exprFieldTag, exprNameTag, inPass,
            Id.run, pure, tag, loc, known, hit]
  · unfold exprFieldTag at tag
    cases sealed <;> simp [Vesper.resolve, candidate, finish, exprFieldTag, exprNameTag, inPass,
      Id.run, pure, tag]
    by_cases missed : (step s e.a ghost 0).1.callable = absent <;>
      by_cases plain : (read e.a).kind = 2 <;> simp [missed, plain]

def capsuleCall (target : ExprNode) (sealName openName : UInt32) : Bool :=
  decide (target.kind = exprNameTag ∧ target.a ≠ absent ∧ (target.a = sealName ∨ target.a = openName))

theorem call_exact (sealName openName : UInt32) :
    dispatch_call read project fallback method associated step absent s sealName openName e ghost =
      Vesper.resolve read project fallback method associated step absent s e ghost
        (capsuleCall absent (read e.a) sealName openName) := by
  by_cases tag : (read e.a).kind = exprNameTag
  · unfold exprNameTag at tag
    by_cases empty : (read e.a).a = absent
    · simp [dispatch_call, capsuleCall, exprNameTag, Id.run, pure, tag, empty]
    by_cases first : (read e.a).a = sealName
    · simp [dispatch_call, capsuleCall, exprNameTag, Id.run, pure, tag, empty, ← first]
    simp [dispatch_call, capsuleCall, exprNameTag, Id.run, pure, tag, empty, first]
    rw [show ((read e.a).a == openName) = decide ((read e.a).a = openName) by
      apply Bool.eq_iff_iff.mpr
      simp]
  · unfold exprNameTag at tag
    simp [dispatch_call, capsuleCall, exprNameTag, Id.run, pure, tag]

theorem named_call (sealName openName : UInt32) (tag : (read e.a).kind = exprNameTag) :
    dispatch_call read project fallback method associated step absent s sealName openName e ghost =
      if (read e.a).a ≠ absent ∧ ((read e.a).a = sealName ∨ (read e.a).a = openName) then
        ((absent, (0 : UInt64), plain absent 0), s)
      else
        let (value, next) := step s e.a ghost inPass
        ((if value.callable = absent then associated (read e.a).a else value.callable,
          (0 : UInt64), value), next) := by
  rw [call_exact, resolve_exact]
  simp [candidate, capsuleCall, tag, exprNameTag, exprFieldTag, finish]

variable (adts : Array AdtNode) (variants : Array VariantNode) (fields : Array FieldNode)
  (lists : Array ListRef) (pool : Array UInt32) (impls : Array ImplNode) (types : Array TypeNode)
  (functions : Array FnNode)

theorem registered_method (t : Lookup.Vesper.Interner) {history : List String}
    (reg : Lookup.Vesper.InternerProof.Registered t history) (owner key : UInt32)
    (receiver name : String) (target : history.eraseDups[owner.toNat]? = some receiver)
    (query : history.eraseDups[key.toNat]? = some name)
    (missing : history.eraseDups[absent.toNat]? = none) (fits : impls.size < 2 ^ 64) :
    method_row impls types lists pool functions owner key absent =
      firstUsable (spelledImpl impls types lists pool functions (GraphRun.checkerText t)
        receiver name absent) absent 0 impls.size := by
  exact method_row_exact impls types lists pool functions (GraphRun.text_unique t reg)
    ((GraphRun.text_registered t owner reg).trans target) ((GraphRun.text_registered t key reg).trans query)
    absent ((GraphRun.text_registered t absent reg).trans missing) fits

theorem registered_call (sealName openName : UInt32)
    (t : Lookup.Vesper.Interner) {history : List String}
    (reg : Lookup.Vesper.InternerProof.Registered t history)
    (x : ExprNode) (tag : (read e.a).kind = exprFieldTag) (base : read (read e.a).a = x)
    (v : Value) (place : project x = some v)
    (receiver name : String)
    (target : history.eraseDups[(if v.name = absent then fallback x else v.name).toNat]? = some receiver)
    (query : history.eraseDups[(read e.a).b.toNat]? = some name)
    (missing : history.eraseDups[absent.toNat]? = none) (fits : impls.size < 2 ^ 64) :
    let lookup := fun o key => method_row impls types lists pool functions o key absent
    let id := firstUsable (spelledImpl impls types lists pool functions (GraphRun.checkerText t)
      receiver name absent) absent 0 impls.size
    dispatch_call read project fallback lookup associated step absent s sealName openName e ghost =
      finish read associated step absent s e ghost false id := by
  dsimp only
  rw [call_exact, resolve_exact]
  have found := registered_method absent lists pool impls types functions t reg _ _ receiver name
    target query missing fits
  simp [candidate, tag, base, place, found, capsuleCall, exprFieldTag, exprNameTag]

theorem path_dispatch (sealName openName : UInt32) (exprs : Array ExprNode) (locals : Array Local) (rows : Array GenericNode)
    (typed : UInt32 → Value) (annotation : UInt32 → UInt64)
    (base : UInt32 → UInt32) (mentions : UInt32 → UInt32 → Bool) (facts : UInt32 → UInt64)
    (cut : ValueFieldResume) (variant : ValueVariantResume) (adt : ValueAdtResume)
    (projectCut : ProjectionResume) (binderCut : BinderResume) (p : PlaceResume)
    (fieldCut : FieldResume) (variantCut : VariantResume) (adtCut : AdtResume)
    (methodCut : MethodResume) (implCut : ImplResume) (k : OwnerResume)
    (extra : Nat) (fitAdt : adts.size < 2 ^ 64) (fitImpl : impls.size < 2 ^ 64)
    (selfName caller : UInt32) {root : ExprNode} {keys : List UInt32}
    (tag : (exprRead exprs e.a).kind = exprFieldTag)
    (path : ReceiverPath (exprRead exprs) (exprRead exprs (exprRead exprs e.a).a) keys root) :
    let target := exprRead exprs e.a
    let depth := keys.length + 1 + extra
    let lookup := fun fid => implOwnerExec impls types lists pool absent fid methodCut implCut
    let field := fun o f =>
      fieldTypeExec adts variants fields lists pool absent o f fieldCut variantCut adtCut
    let fallback := ownerSteps depth k (receiver_expr exprs) lookup field
      (type_name types absent) selfName absent caller
    let read := fun o f =>
      fieldValueExec adts variants fields lists pool absent o f typed annotation cut variant adt
    let project := fun v f =>
      projectionExec absent rows types lists pool base mentions typed facts v read
        (fun o => binderExec adts absent o binderCut) f projectCut
    let place := placeSteps depth p (receiver_expr exprs) project locals
    let method := fun o key => method_row impls types lists pool functions o key absent
    let expected := receiverOwner (firstOwner impls types lists pool absent)
      (fun o f => fieldDeclaration adts variants fields lists pool absent o f 0 adts.size)
      (type_name types absent) selfName absent caller keys root
    let actual := fun v f =>
      projectedValue absent rows types lists pool base mentions typed facts v
        (fun o f => valueFieldDeclaration adts variants fields lists pool absent o f typed annotation 0 adts.size)
        (fun o => binderList adts absent o 0 adts.size) f
    let chosen := match receiverPlace actual locals keys root with
      | none => absent
      | some v => method (if v.name = absent then expected else v.name) target.b
    dispatch_call (receiver_expr exprs) place fallback method associated step absent s sealName openName
        e ghost =
      finish (receiver_expr exprs) associated step absent s e ghost false chosen := by
  have loc := (initialized_place adts variants fields lists pool absent typed annotation rows types
    base mentions facts exprs locals cut variant adt projectCut binderCut p extra fitAdt path).1
  have owner := (self_projection adts variants fields lists pool absent impls types exprs
    fieldCut variantCut adtCut methodCut implCut k extra fitAdt fitImpl path selfName caller).1
  dsimp only
  rw [call_exact, resolve_exact]
  unfold candidate
  have read_eq (i : UInt32) : receiver_expr exprs i = exprRead exprs i := receiver_expr_exact exprs i
  rw [read_eq e.a, show capsuleCall absent (exprRead exprs e.a) sealName openName = false by
    simp [capsuleCall, tag, exprFieldTag, exprNameTag], ite_eq_left tag, read_eq (exprRead exprs e.a).a]
  dsimp only
  rw [loc, owner]

end
end Vesper.ModalCorrespondence.Dispatch
