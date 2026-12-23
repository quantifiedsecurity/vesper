namespace Vesper.ModalCorrespondence.Access
noncomputable section

def limited := modeWord "affine" ||| modeWord "linear"

private theorem lifoMask : layout.lifo = 256 := rfl
private theorem contendedMask : layout.contended = 64 := rfl
private theorem ghostMask : layout.owned ||| layout.lifo ||| limited = 2310 := rfl

abbrev Guard := ReadState → UInt64 → Bool
abbrev Consume := ReadState → UInt64 → ExprNode → UInt8 → Unit × ReadState

variable (active : Guard) (consume : Consume) (missing : UInt32)
  (s : ReadState) (id : UInt64) (e : ExprNode) (ghost : Bool) (pass : UInt8)
  (row : Local) (bits : UInt64)

def report (reason : GateReason) := { s with error := Crossing.record s.error reason e }

def value :=
  let cleaned := row.value.bits ^^^ (row.value.bits &&& limited)
  { row.value with bits := if row.borrowed then cleaned ||| layout.external else cleaned }

def result := (value row, (consume s id e pass).2)

theorem read_value :
    «$block_local_read_63» row consume e id pass s = result consume s id e pass row := by
  simp [Id.run, pure, result, value]
  cases row.borrowed <;> rfl

theorem order_error (bad : Bool) :
    «$block_local_read_54» row consume e id pass s bad =
      result consume (if bad then report s e .Lifo else s) id e pass row := by
  cases bad <;> simp [Id.run, pure, Crossing.first_error, -«$block_local_read_63», read_value, report]

def popState :=
  if bits &&& layout.lifo = 0 ∨ pass = Dispatch.inPass then s
  else if row.borrowed ∨ pass ≠ Crossing.sinkPass then report s e .Lifo
  else
    let next := { s with stack := s.stack.pop }
    if s.stack.back? = some id then next else report next e .Lifo

theorem pop_exact :
    «$block_local_read_48» row bits consume e id pass s =
      result consume (popState s id e pass row bits) id e pass row := by
  simp [Id.run, pure, -«$block_local_read_54», order_error, popState, Dispatch.inPass, Crossing.sinkPass, lifoMask]
  grind

def protect :=
  if bits &&& layout.lifo ≠ 0 ∧ !row.borrowed ∧ !active s id then report s e .Lifo else s

def guarded :=
  let current := protect active s id e row bits
  result consume (popState current id e pass row bits) id e pass row

theorem guarded_exact :
    «$block_local_read_39» row bits active consume e id pass s =
      guarded active consume s id e pass row bits := by
  simp [Id.run, pure, -«$block_local_read_48», pop_exact, Crossing.first_error, report, guarded, protect, lifoMask]
  grind

def contention :=
  if bits &&& layout.contended ≠ 0 ∧ pass = Crossing.inoutPass then report s e .ModeMismatch else s

theorem contention_exact :
    «$block_local_read_27» row bits active consume e id pass s =
      guarded active consume (contention s e pass bits) id e pass row bits := by
  simp [Id.run, pure, -«$block_local_read_39», guarded_exact, Crossing.first_error, contention,
    Crossing.inoutPass, report, contendedMask]
  grind

def capture :=
  if id < s.capture_from then
    let next := {s with captures := s.captures ||| bits}
    if bits &&& layout.lifo ≠ 0 ∧ !row.borrowed then report next e .Lifo else next
  else s

def acquired :=
  let current := capture s id e row bits
  guarded active consume (contention current e pass bits) id e pass row bits

theorem capture_exact :
    «$block_local_read_24» row bits active consume e id pass s =
      acquired active consume s id e pass row bits := by
  simp [Id.run, pure, -«$block_local_read_27», contention_exact, Crossing.first_error, acquired, capture, report, lifoMask]
  grind

def ghostEffect :=
  if ghost && !row.ghost && (s.closed_ghost || pass == Crossing.inoutPass ||
      (pass == Crossing.sinkPass && bits &&& (layout.owned ||| layout.lifo ||| limited) != 0))
  then report s e .GhostEffect else s

theorem effect_exact :
    «$block_local_read_6» row bits active consume e ghost id pass s =
      acquired active consume (ghostEffect s e ghost pass row bits) id e pass row bits := by
  simp [Id.run, pure, -«$block_local_read_24», capture_exact, Crossing.first_error, ghostEffect, report,
    Crossing.inoutPass, Crossing.sinkPass, ghostMask]
  grind

/- Runtime code that reads a ghost value is rejected, except in a `test` block
function with ghost code, which may read it. -/
def access :=
  let first := if !ghost && row.ghost && !s.ghost_reads then report s e .GhostLeak else s
  let current := ghostEffect first e ghost pass row row.value.bits
  acquired active consume current id e pass row row.value.bits

theorem access_exact :
    «$block_local_read_2» row active consume e ghost id pass s =
      access active consume s id e ghost pass row := by
  simp [Id.run, pure, runtime_leak, leak, -«$block_local_read_6», effect_exact, Crossing.first_error, access, report]
  grind

theorem read_exact :
    local_read active consume missing s id e ghost pass =
      match s.locals[id.toNat]? with
      | none => (plain missing 0, s)
      | some localRow => access active consume s id e ghost pass localRow := by
  simp [local_read, Id.run, pure, -«$block_local_read_2», access_exact]
  cases s.locals[id.toNat]? <;> rfl

theorem returned_value (found : s.locals[id.toNat]? = some row) :
    (local_read active consume missing s id e ghost pass).1 = value row := by
  rw [read_exact, found]
  rfl

def obligation (v : Value) : Obligation :=
  ⟨s.locals.size.toUInt64, v.bits &&& modeWord "linear" != 0, false⟩

def install (name : UInt32) (v : Value) (borrowed : Bool) : ReadState :=
  let stack := if !borrowed && (v.bits &&& layout.lifo != 0) then s.stack.push s.locals.size.toUInt64 else s.stack
  let usage := if !borrowed && (v.bits &&& limited != 0) then s.usage.push (obligation s v) else s.usage
  { s with stack, usage, locals := s.locals.push ⟨name, v, ghost, borrowed, missing⟩ }

theorem bind_exact (name : UInt32) (v : Value) (borrowed : Bool) :
    local_bind s missing name v ghost borrowed =
      ((), install missing s ghost name v borrowed) := by
  have linearMask : modeWord "linear" = 4 := rfl
  have limitMask : limited = 6 := rfl
  simp [local_bind, acquire, Id.run, pure, push_local_exact, install, obligation, lifoMask, linearMask, limitMask]
  grind

theorem bound_read (name : UInt32) (v : Value) (borrowed context : Bool)
    (small : s.locals.size + 1 < 2 ^ 64)
    (order : Array UInt32) (items : Array ItemNode) (functions : Array FnNode) :
    let next := (local_bind s missing name v ghost borrowed).2
    let selected := name_target next.locals order items functions name missing
    selected = (s.locals.size.toUInt64, missing) ∧
      local_read active consume missing next selected.1 e context pass =
        access active consume next s.locals.size.toUInt64 e context pass ⟨name, v, ghost, borrowed, missing⟩ := by
  have hit := (binding_shadows s.locals name missing v ghost borrowed missing missing small order items functions).2
  have fit : s.locals.size < 2 ^ 64 := by omega
  rw [binding_installed s.locals name missing v ghost borrowed missing fit] at hit
  rw [bind_exact]
  dsimp only
  refine ⟨hit,?_⟩
  have same : (install missing s ghost name v borrowed).locals =
      s.locals.push ⟨name,v,ghost,borrowed,missing⟩ := rfl
  rw [same, hit, read_exact, same]
  simp [show s.locals.size.toUInt64.toNat = s.locals.size from Nat.mod_eq_of_lt fit]

theorem restriction_read (found : s.locals[id.toNat]? = some row) (a : Axis) :
    has (local_read active consume missing s id e ghost pass).1.bits (restriction a) =
      has row.value.bits (restriction a) := by
  rw [returned_value active consume missing s id e ghost pass row found]
  have clean : has limited (restriction a) = false := by cases a <;> decide
  have ext : has layout.external (restriction a) = false := by cases a <;> decide
  simp [has] at clean ext
  cases h : row.borrowed <;> simp [value, h, has, clean, ext]

end
end Vesper.ModalCorrespondence.Access
