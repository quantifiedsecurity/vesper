namespace Vesper.ArenaCorrespondence

theorem term_exact (ops : Array UInt32) (data : Array Int64) (left right : Array UInt32)
    (i : UInt64) :
    arena_term ops data left right i =
      ⟨ops[i.toNat]?.getD 0, UInt64.ofInt (data[i.toNat]?.getD 0).toInt,
       (left[i.toNat]?.getD 0).toUInt64, (right[i.toNat]?.getD 0).toUInt64⟩ := by
  have wide (x : UInt32) : UInt64.ofInt (↑x.toNat) = x.toUInt64 :=
    UInt64.toNat_inj.mp (by rw [index_widen]; simp)
  simp [arena_term, Id.run, pure, unwrap_exact, wide]

namespace PlanOpcode
def capability : UInt32 := 0
def state : UInt32 := 1
def work : UInt32 := 6
def address : UInt32 := 7
def bump : UInt32 := 8
end PlanOpcode

def PlanMatches (get : UInt64 → ArenaTerm) (root : UInt64) (b : ArenaBump) : Prop :=
  let res := get root
  let state := get res.left
  let addr := get res.right
  let cap := get state.left
  let cost := get addr.left
  res.op = PlanOpcode.bump ∧ res.left < root ∧ res.right < root ∧
  state.op = PlanOpcode.state ∧ addr.op = PlanOpcode.address ∧ state.left < res.left ∧ addr.left < res.right ∧
  cap.op = PlanOpcode.capability ∧ cost.op = PlanOpcode.work ∧
  b = ⟨cap.value, state.value, addr.value, res.value, cost.value⟩

theorem decode_exact (r : ArenaRequest) (ops : Array UInt32)
    (data : Array Int64) (left right : Array UInt32) (b : ArenaBump) :
    let n := ops.size.toUInt64
    decode_arena r ops data left right = some b ↔
    n ≠ 0 ∧ data.size.toUInt64 = n ∧ left.size.toUInt64 = n ∧ right.size.toUInt64 = n ∧
    PlanMatches (arena_term ops data left right) (n - 1) b ∧ Valid r b := by
  rw [← check_exact]
  simp [decode_arena, PlanMatches, Id.run, pure, PlanOpcode.bump, PlanOpcode.state,
    PlanOpcode.address, PlanOpcode.capability, PlanOpcode.work]
  grind

def storedBits (x : Int64) : UInt64 := UInt64.ofInt x.toInt

theorem signed_bits (x : Int64) : storedBits x = x.toUInt64 := by
  unfold storedBits
  have bits : BitVec.ofInt 64 x.toBitVec.toInt = x.toBitVec := BitVec.ofInt_toInt
  apply UInt64.toNat_inj.mp
  have eq : (x.toInt % 2^64).toNat = x.toUInt64.toNat := by
    have := congrArg BitVec.toNat bits
    rw [BitVec.toNat_ofInt] at this
    exact this
  change (x.toInt % 2^64).toNat % 2^64 = _
  rw [eq, Nat.mod_eq_of_lt x.toUInt64.toNat_lt]

def RowPresent (ops : Array UInt32) (data : Array Int64) (left right : Array UInt32)
    (i : UInt64) : Prop :=
  ∃ op v a b, ops[i.toNat]? = some op ∧ data[i.toNat]? = some v ∧
    left[i.toNat]? = some a ∧ right[i.toNat]? = some b ∧
    arena_term ops data left right i = ⟨op, v.toUInt64, a.toUInt64, b.toUInt64⟩

theorem row_present (ops : Array UInt32) (data : Array Int64) (left right : Array UInt32)
    (i : UInt64) (atOp : i < ops.size.toUInt64) (atValue : i < data.size.toUInt64)
    (atLeft : i < left.size.toUInt64) (atRight : i < right.size.toUInt64) :
    RowPresent ops data left right i := by
  have inside (n : Nat) (h : i < n.toUInt64) : i.toNat < n :=
    Nat.lt_of_lt_of_le (UInt64.lt_iff_toNat_lt.mp h) (by simp; exact Nat.mod_le _ _)
  refine ⟨ops[i.toNat]'(inside _ atOp), data[i.toNat]'(inside _ atValue),
    left[i.toNat]'(inside _ atLeft), right[i.toNat]'(inside _ atRight),
    Array.getElem?_eq_getElem _, Array.getElem?_eq_getElem _, Array.getElem?_eq_getElem _,
    Array.getElem?_eq_getElem _, ?_⟩
  rw [term_exact]
  simp only [Array.getElem?_eq_getElem (inside _ atOp), Array.getElem?_eq_getElem (inside _ atValue),
    Array.getElem?_eq_getElem (inside _ atLeft), Array.getElem?_eq_getElem (inside _ atRight),
    Option.getD_some]
  exact congrArg (fun w => ArenaTerm.mk _ w _ _) (signed_bits _)


theorem plan_present (r : ArenaRequest) (ops : Array UInt32)
    (data : Array Int64) (left right : Array UInt32) (b : ArenaBump)
    (ok : decode_arena r ops data left right = some b) :
    let get := arena_term ops data left right
    let row := RowPresent ops data left right
    let root := ops.size.toUInt64 - 1
    let res := get root
    row root ∧ row res.left ∧ row res.right ∧
    row (get res.left).left ∧ row (get res.right).left ∧ Valid r b := by
  obtain ⟨nz, d, a, c, shape, valid⟩ := (decode_exact ..).mp ok
  have inside (i : UInt64) (h : i < ops.size.toUInt64) :
      RowPresent ops data left right i :=
    row_present _ _ _ _ _ h (d.symm ▸ h) (a.symm ▸ h) (c.symm ▸ h)
  have endLt : ops.size.toUInt64 - 1 < ops.size.toUInt64 := by
    have pos : ops.size.toUInt64.toNat ≠ 0 := fun h => nz (UInt64.toNat_inj.mp h)
    have lim := ops.size.toUInt64.toNat_lt
    rw [UInt64.lt_iff_toNat_lt, UInt64.toNat_sub]
    simp only [UInt64.reduceToNat]
    omega
  obtain ⟨_, l, r', _, _, ll, rl, _⟩ := shape
  exact ⟨inside _ endLt, inside _ (UInt64.lt_trans l endLt), inside _ (UInt64.lt_trans r' endLt),
    inside _ (UInt64.lt_trans ll (UInt64.lt_trans l endLt)), inside _ (UInt64.lt_trans rl (UInt64.lt_trans r' endLt)), valid⟩


open HandlerGrades in
theorem decoded_linked (r : ArenaRequest) (ops : Array UInt32)
    (data : Array Int64) (left right : Array UInt32) (b : ArenaBump)
    (ok : decode_arena r ops data left right = some b)
    (caller : Caller) (k : Nat → Program) :
    callLinked r.cursor r.bytes r.limit r.alignment caller =
      some (some (b.address, b.next, b.work)) ∧
    b.address.toNat % r.alignment.toNat = 0 ∧
    b.work.toNat = b.next.toNat - r.cursor.toNat ∧
    extract (arena r.limit.toNat) (dispatch r k) (finish (arena r.limit.toNat)) r.cursor.toNat =
      execute r b k := by
  obtain ⟨_, _, _, _, _, valid⟩ := plan_present _ _ _ _ _ _ ok
  have checked := (check_exact r b).mpr valid
  obtain ⟨answer, alignment, cost⟩ := dispatched_bump r b checked
  rw [linked_dispatch, answer]
  exact ⟨rfl, alignment, cost, emitted_fusion r b checked k⟩

end Vesper.ArenaCorrespondence
