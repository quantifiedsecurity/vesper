namespace Vesper.ModalCorrespondence.Access
open TableEquations
noncomputable section

abbrev GuardResume := UInt64 → UInt64 → UInt64 → ReadState → Bool

def guardSteps : Nat → GuardResume → GuardResume
  | 0, k => k
  | n+1, k =>
    let next := guardSteps n k
    «open_$block_active_guard_1»
      («open_$block_active_guard_2» «open_$block_active_guard_4»
        («open_$block_active_guard_5» («open_$block_active_guard_6» («open_$block_active_guard_8» next))))
      «open_$block_active_guard_3»

def guardEdge : Nat := 5
def guardExit : Nat := 2
def guardCost (n : Nat) := guardEdge * n + guardExit

variable (s : ReadState) (id : UInt64) (e : ExprNode) (pass : UInt8)

def containsGuard (start count : Nat) :=
  (List.range' start count).any fun j => u64_at s.stack j.toUInt64 == id

theorem guard_loop (k : GuardResume) (extra : Nat) (i bound : UInt64) (n : Nat)
    (range : i.toNat + n = bound.toNat) :
    let found := containsGuard s id i.toNat n
    guardSteps (n+1) k i bound id s = found ∧
      «$block_active_guard_1$fuel» (m := Option) (extra + guardCost n) i bound id s = some found := by
  induction n generalizing i with
  | zero =>
    have eq : i = bound := UInt64.toNat_inj.mp range
    subst i
    simp [guardSteps, guardCost, guardExit, containsGuard, Id.run, pure, «open_$block_active_guard_1»,
      «open_$block_active_guard_3», «$block_active_guard_1$fuel», «$block_active_guard_3$fuel»]
  | succ n ih =>
    have lt : i < bound := UInt64.lt_iff_toNat_lt.mpr (by omega)
    have next : (i + 1).toNat = i.toNat + 1 := by
      rw [UInt64.toNat_add]
      exact Nat.mod_eq_of_lt (by change i.toNat + 1 < 2^64; have := bound.toNat_lt; omega)
    have tail := ih (i+1) (by omega)
    have cost : extra + guardCost (n+1) = extra + guardCost n + guardEdge := by
      unfold guardCost; rw [Nat.mul_add, Nat.mul_one]; omega
    have test : containsGuard s id i.toNat (n+1) =
        (u64_at s.stack i == id || containsGuard s id (i+1).toNat n) := by
      simp [containsGuard, List.range'_succ, next]
    rw [test, cost, guardSteps, guardEdge]
    by_cases hit : u64_at s.stack i = id <;>
      simp [Id.run, pure, lt, hit, «open_$block_active_guard_1», «$block_active_guard_1$fuel»,
        «open_$block_active_guard_2», «$block_active_guard_2$fuel», «open_$block_active_guard_4», «$block_active_guard_4$fuel»,
        «open_$block_active_guard_5», «$block_active_guard_5$fuel», «open_$block_active_guard_6»,
        «$block_active_guard_6$fuel», «open_$block_active_guard_8», «$block_active_guard_8$fuel»,
        tail.1, tail.2]

def enterCost : Nat := 2

def guardExec (k : GuardResume) : Guard := fun s id =>
  «open_active_guard» («open_$block_active_guard_0» (guardSteps (s.stack.size+1) k)) s id

theorem guard_exact (k : GuardResume) (extra : Nat) (fits : s.stack.size < 2^64) :
    let found := containsGuard s id 0 s.stack.size
    guardExec k s id = found ∧
      «active_guard$fuel» (m := Option) (extra + guardCost s.stack.size + enterCost) s id = some found := by
  have size : s.stack.size.toUInt64.toNat = s.stack.size := Nat.mod_eq_of_lt fits
  have root := guard_loop s id k extra 0 s.stack.size.toUInt64 s.stack.size (by simp [size])
  simpa [guardExec, «open_active_guard», «open_$block_active_guard_0», «active_guard$fuel», «$block_active_guard_0$fuel»,
    enterCost, Id.run, pure] using root

theorem guard_membership (k : GuardResume) (fits : s.stack.size < 2^64) :
    guardExec k s id = true ↔ id ∈ s.stack := by
  rw [(guard_exact s id k 0 fits).1]
  simp only [containsGuard, List.any_eq_true, List.mem_range', beq_iff_eq]
  constructor
  · rintro ⟨j,⟨_,bound⟩,hit⟩
    have inside : j < s.stack.size := by omega
    have index : j.toUInt64.toNat = j := Nat.mod_eq_of_lt (by omega)
    rw [GraphRun.graph_word, index, Array.getElem?_eq_getElem inside] at hit
    exact Array.mem_iff_getElem.mpr ⟨j,inside,hit⟩
  · intro member
    obtain ⟨j,inside,hit⟩ := Array.mem_iff_getElem.mp member
    have index : j.toUInt64.toNat = j := Nat.mod_eq_of_lt (by omega)
    refine ⟨j,?_,?_⟩
    · simp [inside]
    rw [GraphRun.graph_word, index, Array.getElem?_eq_getElem inside]
    exact hit

def consumeHit :=
  let done := «open_$block_consume_24» «open_$block_consume_21»
  let test := «open_$block_consume_12» («open_$block_consume_19» «open_$block_consume_21»)
    («open_$block_consume_20» («open_$block_consume_22» done) («open_$block_consume_23» done))
  let outside := «open_$block_consume_15» test
  let floor := «open_$block_consume_18» outside
  «open_$block_consume_7» («open_$block_consume_10» test)
    («open_$block_consume_11»
      («open_$block_consume_13» («open_$block_consume_16» floor) («open_$block_consume_17» floor))
      («open_$block_consume_14» outside))

def consumeResult (i : UInt64) (entry : Obligation) : Unit × ReadState :=
  if entry.moved || (pass == Crossing.sinkPass && (id < s.capture_from || id < s.loop_floor)) then
    ((), report s e .Reused)
  else if pass == Crossing.sinkPass then
    ((), {s with usage := s.usage.setIfInBounds i.toNat {entry with moved := true}})
  else ((), s)

def hitCost : Nat := 11

theorem consume_hit (i : UInt64) (entry : Obligation) (extra : Nat) :
    consumeHit i entry e id pass s = consumeResult s id e pass i entry ∧
    «$block_consume_7$fuel» (m := Option) (extra + hitCost) i entry e id pass s =
      some (consumeResult s id e pass i entry) := by
  simp [consumeHit, consumeResult, hitCost, Crossing.sinkPass, report, Crossing.first_error, Id.run, pure,
    «open_$block_consume_7», «open_$block_consume_10», «open_$block_consume_11», «open_$block_consume_12»,
    «open_$block_consume_13», «open_$block_consume_14», «open_$block_consume_15», «open_$block_consume_16»,
    «open_$block_consume_17», «open_$block_consume_18», «open_$block_consume_19», «open_$block_consume_20»,
    «open_$block_consume_21», «open_$block_consume_22», «open_$block_consume_23», «open_$block_consume_24»,
    «$block_consume_7$fuel», «$block_consume_10$fuel», «$block_consume_11$fuel», «$block_consume_12$fuel»,
    «$block_consume_13$fuel», «$block_consume_14$fuel», «$block_consume_15$fuel», «$block_consume_16$fuel»,
    «$block_consume_17$fuel», «$block_consume_18$fuel», «$block_consume_19$fuel», «$block_consume_20$fuel»,
    «$block_consume_21$fuel», «$block_consume_22$fuel», «$block_consume_23$fuel», «$block_consume_24$fuel»]
  grind

abbrev ConsumeResume := UInt64 → UInt64 → ExprNode → UInt64 → UInt8 → ReadState → Unit × ReadState

def consumeSteps : Nat → ConsumeResume → ConsumeResume
  | 0,k => k
  | n+1,k =>
    let next := «open_$block_consume_4» («open_$block_consume_26» (consumeSteps n k))
    let item := «open_$block_consume_5» consumeHit («open_$block_consume_8» («open_$block_consume_9» next))
    «open_$block_consume_1» («open_$block_consume_2» item («open_$block_consume_6» next)) «open_$block_consume_3»

def firstUse (start count : Nat) :=
  ((List.range' start count).findSome? fun i => do
    let entry ← s.usage[i]?
    guard (entry.id == id)
    return consumeResult s id e pass i.toUInt64 entry).getD ((),s)

def useEdge : Nat := 7
def usePrefix : Nat := 3
def useExit : Nat := hitCost + usePrefix - useEdge
def useCost (n : Nat) := useEdge * n + useExit

theorem use_loop (k : ConsumeResume) (extra : Nat) (i bound : UInt64) (n : Nat)
    (range : i.toNat + n = bound.toNat) (size : bound.toNat = s.usage.size) :
    let expected := firstUse s id e pass i.toNat n
    consumeSteps (n+1) k i bound e id pass s = expected ∧
      «$block_consume_1$fuel» (m := Option) (extra + useCost n) i bound e id pass s = some expected := by
  induction n generalizing i with
  | zero =>
    have eq : i = bound := UInt64.toNat_inj.mp range
    subst i
    simp [consumeSteps, useCost, useExit, hitCost, usePrefix, useEdge, firstUse, Id.run, pure, «open_$block_consume_1»,
      «open_$block_consume_3», «$block_consume_1$fuel», «$block_consume_3$fuel»]
  | succ n ih =>
    have lt : i < bound := UInt64.lt_iff_toNat_lt.mpr (by omega)
    have next : (i+1).toNat = i.toNat + 1 := by
      rw [UInt64.toNat_add]
      exact Nat.mod_eq_of_lt (by change i.toNat + 1 < 2^64; have := bound.toNat_lt; omega)
    have tail := ih (i+1) (by omega)
    have cost : extra + useCost (n+1) = extra + useCost n + useEdge := by
      unfold useCost; rw [Nat.mul_add, Nat.mul_one]; omega
    have eq := Array.getElem?_eq_getElem (xs := s.usage) (i := i.toNat) (by omega)
    generalize s.usage[i.toNat] = row at eq
    have test : firstUse s id e pass i.toNat (n+1) =
        if row.id = id then consumeResult s id e pass i row else firstUse s id e pass (i+1).toNat n := by
      by_cases hit : row.id = id <;> simp [firstUse, List.range'_succ, List.findSome?, eq, next, hit] <;> rfl
    rw [test, cost, consumeSteps, useEdge]
    have found := consume_hit s id e pass i row (extra + useEdge*n)
    by_cases hit : row.id = id <;>
      simp [Id.run, pure, lt, hit, eq,
        «open_$block_consume_1», «$block_consume_1$fuel»,
        «open_$block_consume_2», «$block_consume_2$fuel», «open_$block_consume_5», «$block_consume_5$fuel»,
        «open_$block_consume_8», «$block_consume_8$fuel», «open_$block_consume_9», «$block_consume_9$fuel»,
        «open_$block_consume_4», «$block_consume_4$fuel», «open_$block_consume_26», «$block_consume_26$fuel»,
        tail.1, tail.2, found.1]
    exact found.2

def consumeExec (k : ConsumeResume) : Consume := fun s id e pass =>
  «open_consume» («open_$block_consume_0» (consumeSteps (s.usage.size+1) k)) s id e pass

theorem consume_exact (k : ConsumeResume) (extra : Nat) (fits : s.usage.size < 2^64) :
    let expected := firstUse s id e pass 0 s.usage.size
    consumeExec k s id e pass = expected ∧
      «consume$fuel» (m := Option) (extra + useCost s.usage.size + enterCost) s id e pass = some expected := by
  have size : s.usage.size.toUInt64.toNat = s.usage.size := Nat.mod_eq_of_lt fits
  have root := use_loop s id e pass k extra 0 s.usage.size.toUInt64 s.usage.size (by simp [size]) size
  simpa [consumeExec, «open_consume», «open_$block_consume_0», «consume$fuel», «$block_consume_0$fuel»,
    enterCost, Id.run, pure] using root

def holds : Guard := fun current key => current.stack.contains key
def spend : Consume := fun current key site p => firstUse current key site p 0 current.usage.size

def Sized (current : ReadState) := current.stack.size < 2^64 ∧ current.usage.size < 2^64

private theorem guarded_read (k : GuardResume) (rest : ConsumeResume)
    (h : Sized s) (row : Local) (bits : UInt64) :
    guarded (guardExec k) (consumeExec rest) s id e pass row bits =
      guarded holds spend s id e pass row bits := by
  have same : guardExec k s id = holds s id := by
    apply Bool.eq_iff_iff.mpr
    rw [guard_membership s id k h.1]
    simp [holds]
  have stack : protect (guardExec k) s id e row bits = protect holds s id e row bits := by
    simp only [protect, same]
  have after : Sized (protect holds s id e row bits) := by
    unfold protect
    split <;> exact h
  have limit : (popState (protect holds s id e row bits) id e pass row bits).usage.size < 2^64 := by
    unfold popState
    repeat' split
    all_goals exact after.2
  unfold guarded result spend
  dsimp only
  rw [stack, (consume_exact _ id e pass rest 0 limit).1]

private theorem acquired_read (k : GuardResume) (rest : ConsumeResume)
    (h : Sized s) (row : Local) (bits : UInt64) :
    acquired (guardExec k) (consumeExec rest) s id e pass row bits =
      acquired holds spend s id e pass row bits := by
  have captured : Sized (capture s id e row bits) := by
    unfold capture
    repeat' split
    all_goals exact h
  have bound : Sized (contention (capture s id e row bits) e pass bits) := by
    unfold contention
    split <;> exact captured
  exact guarded_read _ id e pass k rest bound row bits

theorem local_access (k : GuardResume) (rest : ConsumeResume) (missing : UInt32)
    (ghost : Bool) (h : Sized s) :
    local_read (guardExec k) (consumeExec rest) missing s id e ghost pass =
      match s.locals[id.toNat]? with
      | none => (plain missing 0, s)
      | some row => access holds spend s id e ghost pass row := by
  rw [read_exact]
  cases found : s.locals[id.toNat]? with
  | none => rfl
  | some row =>
    let initial := if !ghost && row.ghost && !s.ghost_reads then report s e .GhostLeak else s
    have started : Sized initial := by unfold initial; split <;> exact h
    have bound : Sized (ghostEffect initial e ghost pass row row.value.bits) := by
      unfold ghostEffect
      split <;> exact started
    exact acquired_read _ id e pass k rest bound row row.value.bits

end
end Vesper.ModalCorrespondence.Access
