namespace Resumption.Vesper.Scalar
open ResumeEquations Transfer Temporaries

abbrev spillAlignShift : UInt32 := 3
abbrev spillWordBytes : UInt32 := 8
abbrev spillWideBytes : UInt32 := 16

def spillWidth (ty : Ty) :=
  if ty.code == ty_i128.code then spillWideBytes else spillWordBytes

def savedSlot (b : SessionBuilder) (size shift : UInt32) :=
  let old := b.raw.f
  (Slot.mk (n32 old.slots.size.toUInt64),
    { b with raw := { b.raw with f := { old with slots := old.slots.push ⟨size,shift⟩ } } })

theorem slot_create (b : SessionBuilder) (size shift : UInt32) :
    create_stack_slot b size shift =
      if «Builder::ok» b.raw then savedSlot b size shift else (⟨invalid⟩, b) := by
  cases ready : «Builder::ok» b.raw <;>
    simp only [create_stack_slot,«$block_create_stack_slot_0»,«Builder::stack_slot»,
      «$block_Builder::stack_slot_0»,ready] <;> rfl

theorem spill_allocation (b : SessionBuilder) (ty : Ty) (ok : «Builder::ok» b.raw = true)
    (space : b.raw.f.slots.size < invalid.toNat) :
    let (slot,out) := create_stack_slot b (spillWidth ty) spillAlignShift
    slot.id ≠ invalid ∧ slot.id.toNat = b.raw.f.slots.size ∧
      out.raw.f.slots[slot.id.toNat]? = some ⟨spillWidth ty,spillAlignShift⟩ ∧
      out.raw.f.slots.size = b.raw.f.slots.size + 1 ∧
      (∀ j, j < b.raw.f.slots.size → out.raw.f.slots[j]? = b.raw.f.slots[j]?) ∧
      (spillWidth ty).toNat % (2 ^ spillAlignShift.toNat) = 0 := by
  have fits := narrow b.raw.f.slots.size (Nat.lt_trans space invalid.toNat_lt)
  rw [slot_create,ok,ite_eq_left rfl]
  dsimp only [savedSlot]
  rw [fits,Array.getElem?_push_size,Array.size_push]
  refine ⟨fun equal => ?_,rfl,rfl,rfl,?_,?_⟩
  · rw [equal] at fits
    exact (Nat.ne_of_lt space) fits.symm
  · intro j hj
    rw [Array.getElem?_push_lt hj,Array.getElem?_eq_getElem hj]
  · unfold spillWidth
    split <;> decide

abbrev SpillRead := SessionBuilder → Var → Value × SessionBuilder
abbrev SpillAddress := SessionBuilder → Ty → Slot → Int32 → Value × SessionBuilder
abbrev SpillLoop := UInt32 → Value → UInt32 → Value → SessionBuilder → UInt64 → Body → SpillResult

def planSlot (b : SessionBuilder) (x : Value) :=
  let ty := value_type b x
  let typed := commitRaw b ty.2
  let bytes := spillWidth ty.1
  let out := create_stack_slot typed bytes spillAlignShift
  (bytes,out.1,commitRaw typed out.2)

def startSpill (read : SpillRead) (address : SpillAddress) (loop : SpillLoop)
    (body : Body) (b : SessionBuilder) (ptr : Ty) (key : UInt64) :=
  let source := read b (var_at body.locals key)
  let plan := planSlot (commitRaw b source.2) source.1
  let addr := address plan.2.2 ptr plan.2.1 0
  loop plan.1 addr.1 0 source.1 (commitRaw plan.2.2 addr.2) key body

theorem spill_start (read : SpillRead) (address : SpillAddress) (loop : SpillLoop)
    (body : Body) (b : SessionBuilder) (ptr : Ty) (key : UInt64) :
    openSpill read address loop body b ptr key = startSpill read address loop body b ptr key := by
  unfold openSpill startSpill planSlot spillWidth commitRaw
  dsimp only
  split
  · rename_i wide
    erw [ite_eq_left wide]
    rfl
  · rename_i narrowValue
    erw [ite_eq_right narrowValue]
    rfl

noncomputable def allocateFuel (k : Nat) (body : Body) (ptr : Ty) (key : UInt64)
    (b : SessionBuilder) (x : Value) : Option SpillResult :=
  let plan := planSlot b x
  («ins_stack_addr$fuel» (m := Option) k plan.2.2 ptr plan.2.1 0).bind fun addr =>
    «$block_Body::spill_4$fuel» k plan.1 addr.1 0 x (commitRaw plan.2.2 addr.2) key body

theorem slot_report (k : Nat) (body : Body) (b : SessionBuilder) (ptr : Ty) (key : UInt64)
    (x : Value) :
    let ty := value_type b x
    «$block_Body::spill_3$fuel» (m := Option) (k+1) x ptr (commitRaw b ty.2) key body
      (spillWidth ty.1) = allocateFuel k body ptr key b x := by
  intro ty
  rw [«$block_Body::spill_3$fuel»]
  rfl

theorem spill_start_report (k : Nat) (body : Body) (b : SessionBuilder) (ptr : Ty) (key : UInt64) :
    «Body::spill$fuel» (m := Option) (k+4) body b ptr key =
      («use_var$fuel» (m := Option) (k+2) b (var_at body.locals key)).bind fun source =>
        allocateFuel k body ptr key (commitRaw b source.2) source.1 := by
  rw [«Body::spill$fuel»,«$block_Body::spill_0$fuel»]
  dsimp only
  cases «use_var$fuel» (m := Option) (k+2) b (var_at body.locals key) with
  | none => rfl
  | some source =>
    obtain ⟨x,state⟩ := source
    simp only [Option.bind_eq_bind,Option.bind_some]
    rw [← slot_report]
    unfold spillWidth commitRaw
    split
    · rename_i wide
      erw [«$block_Body::spill_1$fuel»,ite_eq_left wide]
    · rename_i narrowValue
      erw [«$block_Body::spill_2$fuel»,ite_eq_right narrowValue]

end Resumption.Vesper.Scalar
