namespace Vesper.ModalCorrespondence
open TableEquations
noncomputable section

abbrev ImplResume := UInt64 → UInt64 → UInt32 → Array ImplNode →
  Array ListRef → UInt32 → Array UInt32 → Array TypeNode → UInt32
abbrev MethodResume := UInt64 → UInt64 → UInt64 → UInt64 → ImplNode → UInt32 →
  Array ImplNode → Array ListRef → UInt32 → Array UInt32 → Array TypeNode → UInt32

def innerSteps (outer : ImplResume) : Nat → MethodResume → MethodResume
  | 0, k => k
  | n + 1, k =>
    let next := innerSteps outer n k
    let advance := «open_$block_impl_owner_4» («open_$block_impl_owner_15» outer)
    «open_$block_impl_owner_7»
      («open_$block_impl_owner_8» «open_$block_impl_owner_10»
        («open_$block_impl_owner_11» («open_$block_impl_owner_12» («open_$block_impl_owner_14» next))))
      («open_$block_impl_owner_9» advance)

def implSteps (k : MethodResume) : Nat → ImplResume → ImplResume
  | 0, rest => rest
  | n + 1, rest =>
    let next := implSteps k n rest
    let advance := «open_$block_impl_owner_4» («open_$block_impl_owner_15» next)
    let methods : MethodResume := fun j bound => innerSteps next (bound.toNat + 1) k j bound
    «open_$block_impl_owner_1»
      («open_$block_impl_owner_2» («open_$block_impl_owner_5» methods)
        («open_$block_impl_owner_6» advance))
      «open_$block_impl_owner_3»

def innerEdge : Nat := 5
def innerExit : Nat := 4
def innerCost (n : Nat) := innerEdge * n + innerExit

def containsMethod (lists : Array ListRef) (pool : Array UInt32)
    (row : ImplNode) (missing id : UInt32) (start count : Nat) :=
  (List.range' start count).any fun j => list_at lists pool missing row.methods j.toUInt64 == id

variable (impls : Array ImplNode) (types : Array TypeNode) (lists : Array ListRef)
  (pool : Array UInt32) (missing id : UInt32)

theorem method_membership (outer : ImplResume) (cut : MethodResume) (extra : Nat)
    (i endIdx : UInt64) (row : ImplNode) (j bound : UInt64) (n : Nat)
    (range : j.toNat + n = bound.toNat) :
    let hit := containsMethod lists pool row missing id j.toNat n
    let ty := type_name types missing row.ty
    innerSteps outer (n + 1) cut j bound i endIdx row id impls lists missing pool types =
      (if hit then ty else outer (i + 1) endIdx id impls lists missing pool types) ∧
    «$block_impl_owner_7$fuel» (m := Option) (extra + innerCost n)
        j bound i endIdx row id impls lists missing pool types =
      (if hit then some ty else «$block_impl_owner_1$fuel» (m := Option)
         extra (i + 1) endIdx id impls lists missing pool types) := by
  induction n generalizing j with
  | zero =>
    have eq : j = bound := UInt64.toNat_inj.mp range
    subst j
    simp [innerSteps, innerCost, innerExit, containsMethod, Id.run, pure, «open_$block_impl_owner_7»,
        «$block_impl_owner_7$fuel», «open_$block_impl_owner_9», «$block_impl_owner_9$fuel»,
        «open_$block_impl_owner_4», «$block_impl_owner_4$fuel», «open_$block_impl_owner_15»,
        «$block_impl_owner_15$fuel»]
  | succ n ih =>
    have lt : j < bound := UInt64.lt_iff_toNat_lt.mpr (by omega)
    have next : (j + 1).toNat = j.toNat + 1 := by
      rw [UInt64.toNat_add]
      exact Nat.mod_eq_of_lt (by change j.toNat + 1 < 2 ^ 64; have := bound.toNat_lt; omega)
    have tail := ih (j + 1) (by omega)
    have cost : extra + innerCost (n + 1) = extra + innerCost n + innerEdge := by
      unfold innerCost; rw [Nat.mul_add, Nat.mul_one]; omega
    have test : containsMethod lists pool row missing id j.toNat (n + 1) =
        (list_at lists pool missing row.methods j == id ||
          containsMethod lists pool row missing id (j + 1).toNat n) := by
      simp [containsMethod, List.range'_succ, next]
    rw [test, cost, innerSteps, innerEdge]
    by_cases found : list_at lists pool missing row.methods j = id <;>
      simp [Id.run, pure, lt, found, «open_$block_impl_owner_7», «$block_impl_owner_7$fuel»,
        «open_$block_impl_owner_8», «$block_impl_owner_8$fuel», «open_$block_impl_owner_10»,
        «$block_impl_owner_10$fuel», «open_$block_impl_owner_11», «$block_impl_owner_11$fuel»,
        «open_$block_impl_owner_12», «$block_impl_owner_12$fuel», «open_$block_impl_owner_14»,
        «$block_impl_owner_14$fuel», tail.1, tail.2]
def ownerCandidate (r : Option ImplNode) : Option UInt32 := do
  let row ← r
  guard (containsMethod lists pool row missing id 0 (list_len lists row.methods).toNat)
  return type_name types missing row.ty

def enclosingOwner (start count : Nat) : UInt32 :=
  ((List.range' start count).findSome? fun i =>
    ownerCandidate types lists pool missing id impls[i]?).getD missing

def implEnter : Nat := 3
def implExit : Nat := 2

def enclosingCost : Nat → Nat → Nat
  | _, 0 => implExit
  | i, n + 1 =>
    let length := (impls[i]?.map fun item => (list_len lists item.methods).toNat).getD 0
    enclosingCost (i + 1) n + innerCost length + implEnter

theorem enclosing_loop (cut : MethodResume) (rest : ImplResume) (extra : Nat)
    (i bound : UInt64) (n : Nat)
    (range : i.toNat + n = bound.toNat) (width : bound.toNat = impls.size) :
    let answer := enclosingOwner impls types lists pool missing id i.toNat n
    implSteps cut (n + 1) rest i bound id impls lists missing pool types = answer ∧
    «$block_impl_owner_1$fuel» (m := Option) (extra + enclosingCost impls lists i.toNat n)
        i bound id impls lists missing pool types = some answer := by
  induction n generalizing i with
  | zero =>
    have eq : i = bound := UInt64.toNat_inj.mp range
    subst i
    simp [implSteps, enclosingCost, implExit, enclosingOwner, Id.run, pure,
      «open_$block_impl_owner_1», «$block_impl_owner_1$fuel»,
      «open_$block_impl_owner_3», «$block_impl_owner_3$fuel»]
  | succ n ih =>
    have lt : i < bound := UInt64.lt_iff_toNat_lt.mpr (by omega)
    have next : (i + 1).toNat = i.toNat + 1 := by
      rw [UInt64.toNat_add]
      exact Nat.mod_eq_of_lt (by change i.toNat + 1 < 2 ^ 64; have := bound.toNat_lt; omega)
    let item := impls[i.toNat]'(by omega)
    have row : impls[i.toNat]? = some item := Array.getElem?_eq_getElem (by omega)
    have tail := ih (i + 1) (by omega)
    let size := list_len lists item.methods
    have inner := method_membership impls types lists pool missing id (implSteps cut (n + 1) rest)
      cut (extra + enclosingCost impls lists (i + 1).toNat n) i bound item 0 size size.toNat (by simp)
    have cost : extra + enclosingCost impls lists i.toNat (n + 1) =
        extra + enclosingCost impls lists (i + 1).toNat n + innerCost size.toNat + implEnter := by
      rw [enclosingCost, row]
      simp [size, next, Nat.add_assoc]
    have lookup : enclosingOwner impls types lists pool missing id i.toNat (n + 1) =
        (if containsMethod lists pool item missing id 0 size.toNat then type_name types missing item.ty
         else enclosingOwner impls types lists pool missing id (i + 1).toNat n) := by
      by_cases hit : containsMethod lists pool item missing id 0 (list_len lists item.methods).toNat <;>
        simp [enclosingOwner, List.range'_succ, row, ownerCandidate, size, next, hit, guard]
    rw [lookup, cost, implSteps, implEnter]
    simp [-UInt64.toNat_add, Id.run, pure, lt, row, «open_$block_impl_owner_1», «$block_impl_owner_1$fuel»,
      «open_$block_impl_owner_2», «$block_impl_owner_2$fuel»,
      «open_$block_impl_owner_5», «$block_impl_owner_5$fuel»]
    exact ⟨by rw [inner.1, tail.1]; rfl, by rw [inner.2, tail.2, UInt64.toNat_zero]; split <;> rfl⟩

def implOwnerExec (cut : MethodResume) (rest : ImplResume) :=
  «open_impl_owner» («open_$block_impl_owner_0» (implSteps cut (impls.size + 1) rest))
    impls types lists pool missing id

def implStartCost : Nat := 2

theorem impl_owner_exact (cut : MethodResume) (rest : ImplResume) (extra : Nat)
    (fits : impls.size < 2 ^ 64) :
    let result := enclosingOwner impls types lists pool missing id 0 impls.size
    implOwnerExec impls types lists pool missing id cut rest = result ∧
    «impl_owner$fuel» (m := Option) (extra + enclosingCost impls lists 0 impls.size + implStartCost)
      impls types lists pool missing id = some result := by
  have width : impls.size.toUInt64.toNat = impls.size := Nat.mod_eq_of_lt fits
  have start := enclosing_loop impls types lists pool missing id cut rest extra
    0 impls.size.toUInt64 impls.size (by simp [width]) width
  simpa [implOwnerExec, «open_impl_owner», «open_$block_impl_owner_0», implStartCost,
    «impl_owner$fuel», «$block_impl_owner_0$fuel», Id.run, pure] using start

private theorem arena_width (id : UInt32) : (UInt64.ofInt ↑id.toNat).toNat = id.toNat := by
  have small := id.toNat_lt
  simp [UInt64.ofInt]
  omega

theorem method_list_length (index : UInt32) :
    (list_len lists index).toNat =
      ((lists[index.toNat]?).map fun row => row.len.toNat).getD 0 := by
  simp [list_len, Id.run, pure, arena_width]
  cases lists[index.toNat]? <;> simp [arena_width]

theorem method_list_entry (index : UInt32) (j : UInt64) (within : j < list_len lists index) :
    list_at lists pool missing index j =
      ((lists[index.toNat]?).bind fun row => pool[row.first.toNat + j.toNat]?).getD missing := by
  rw [UInt64.lt_iff_toNat_lt, method_list_length] at within
  simp [list_at, Id.run, pure, arena_width]
  cases h : lists[index.toNat]? with
  | none => rfl
  | some span =>
    simp [h] at within
    have fit : span.first.toNat + j.toNat < 2 ^ 64 := by
      have := span.first.toNat_lt
      have := span.len.toNat_lt
      omega
    simp [Nat.mod_eq_of_lt fit]
    cases pool[span.first.toNat + j.toNat]? <;> rfl

theorem impl_type_name (index : UInt32) :
    type_name types missing index =
      match types[index.toNat]? with
      | none => missing
      | some ty => if ty.kind == namedTag then ty.a else missing := by
  simp [type_name, Id.run, pure, arena_width, namedTag]
  cases types[index.toNat]? <;> rfl

def declaresMethod (row : ImplNode) : Bool :=
  match lists[row.methods.toNat]? with
  | none => false
  | some span => (List.range' 0 span.len.toNat).any fun j =>
      (pool[span.first.toNat + j]?).getD missing == id

theorem method_membership_exact (row : ImplNode) :
    containsMethod lists pool row missing id 0 (list_len lists row.methods).toNat =
      declaresMethod lists pool missing id row := by
  unfold containsMethod declaresMethod
  rw [method_list_length]
  cases h : lists[row.methods.toNat]? with
  | none => rfl
  | some span =>
    simp only [Option.map_some, Option.getD_some]
    apply Bool.eq_iff_iff.mpr
    simp only [List.any_eq_true]
    have same (j : Nat) (member : j ∈ List.range' 0 span.len.toNat) :
        list_at lists pool missing row.methods j.toUInt64 =
          (pool[span.first.toNat + j]?).getD missing := by
      have inside : j < span.len.toNat := by simpa using member
      have wide : j.toUInt64.toNat = j := Nat.mod_eq_of_lt (by
        change j < 2 ^ 64; have := span.len.toNat_lt; omega)
      rw [method_list_entry, h, wide]
      · rfl
      · rw [UInt64.lt_iff_toNat_lt, method_list_length, h, wide]; exact inside
    constructor
    · rintro ⟨j, hj, test⟩
      rw [same j hj] at test
      exact ⟨j, hj, test⟩
    · rintro ⟨j, hj, test⟩
      exact ⟨j, hj, by rw [same j hj]; exact test⟩

def declaringType (row : ImplNode) :=
  match types[row.ty.toNat]? with
  | none => missing
  | some ty => if ty.kind == namedTag then ty.a else missing

def firstOwner :=
  ((List.range' 0 impls.size).findSome? fun i => do
    let row ← impls[i]?
    guard (declaresMethod lists pool missing id row)
    return declaringType types missing row).getD missing

theorem owner_of_method (cut : MethodResume) (rest : ImplResume) (extra : Nat)
    (fits : impls.size < 2 ^ 64) :
    let owner := firstOwner impls types lists pool missing id
    implOwnerExec impls types lists pool missing id cut rest = owner ∧
    «impl_owner$fuel» (m := Option) (extra + enclosingCost impls lists 0 impls.size + implStartCost)
      impls types lists pool missing id = some owner := by
  simpa only [enclosingOwner, ownerCandidate, method_membership_exact, impl_type_name,
    firstOwner, declaringType] using impl_owner_exact impls types lists pool missing id cut rest extra fits

/-- The self-name fallback is the first implementation listing this caller.
A projected field still uses the caller-supplied field and type reads. -/
theorem enclosing_receiver (cut : MethodResume) (rest : ImplResume) (extra : Nat)
    (fits : impls.size < 2 ^ 64) (read : ReadExpr) {x root : ExprNode} {keys : List UInt32}
    (path : ReceiverPath read x keys root) (field : UInt32 → UInt32 → UInt32)
    (typeName : UInt32 → UInt32) (selfName caller : UInt32) (k : OwnerResume) :
    let lookup := fun fid => implOwnerExec impls types lists pool missing fid cut rest
    let expected := receiverOwner (firstOwner impls types lists pool missing)
      field typeName selfName missing caller keys root
    ownerSteps (keys.length + 1 + extra) k read lookup field typeName selfName missing caller x = expected ∧
    «self_owner$fuel» (m := Option) (ownerFuel keys.length + extra)
      read lookup field typeName selfName missing caller x = some expected := by
  have same : (fun fid => implOwnerExec impls types lists pool missing fid cut rest) =
      firstOwner impls types lists pool missing := by
    funext fid
    exact (owner_of_method impls types lists pool missing fid cut rest extra fits).1
  dsimp only
  rw [same]
  exact owner_path read path _ field typeName selfName missing caller k extra

end
end Vesper.ModalCorrespondence
