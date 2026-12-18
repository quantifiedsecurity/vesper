namespace Vesper.ArenaClif
open Vesper.ArenaCorrespondence

local macro "clif_recursion_budget " cmd:command : command =>
  `(command| set_option maxRecDepth 5800 in $cmd)

-- Region 0 is a distinct, writable four-word result buffer. Stack slot i
-- lives in region i+1. Every possible initial word, including the ignored
-- payload of a refused request, is universally quantified.
abbrev Memory := Nat → Nat → UInt64

inductive Val where
  | word (n : UInt64)
  | bit (b : Bool)
  | ptr (region : Nat)

structure State where
  regs : Nat → Option Val
  memory : Memory

def State.assign (s : State) (id : Nat) (value : Val) : State :=
  {s with regs := fun i => if i = id then some value else s.regs i}

def State.word (s : State) (id : Nat) : Option UInt64 := do
  let .word n ← s.regs id | none
  return n

def State.bit (s : State) (id : Nat) : Option Bool := do
  let .bit b ← s.regs id | none
  return b

def wordBytes := 8
def outputBytes := 4 * wordBytes

def regionSize (c : Code) : Nat → Option Nat
  | 0 => some outputBytes
  | i + 1 => c.sizes[i]?

def access (c : Code) (s : State) (id offset : Nat) : Option Nat := do
  let .ptr region ← s.regs id | none
  let size ← regionSize c region
  if offset % wordBytes = 0 ∧ offset + wordBytes ≤ size then some region else none

def binaryOp (x y : UInt64) : Binary → Val
  | .add => .word (x + y)
  | .sub => .word (x - y)
  | .rem => .word (x % y)
  | .eq => .bit (decide (x = y))
  | .ule => .bit (decide (x ≤ y))

abbrev Observation := UInt64 × UInt64 × UInt64 × UInt64 × UInt64

def step (c : Code) (s : State) (next : State → Option Observation) : Op → Option Observation
  | .copy d x => do next (s.assign d (← s.regs x))
  | .lit d n => next (s.assign d (.word n))
  | .binary op d x y => do
    let u ← s.word x
    let v ← s.word y
    let result := fun _ : Unit => next (s.assign d (binaryOp u v op))
    match op with
    | .rem => if v = 0 then none else result ()
    | _ => result ()
  | .equal d x n => do
    let v ← s.word x
    next (s.assign d (.bit (decide (v = n))))
  | .select d test yes no => do
    let b ← s.bit test
    let x ← s.word yes
    let y ← s.word no
    next (s.assign d (.word (if b then x else y)))
  | .addr d slot => do
    let _ ← c.sizes[slot]?
    next (s.assign d (.ptr (slot + 1)))
  | .load d ptr offset => do
    let region ← access c s ptr offset
    next (s.assign d (.word (s.memory region offset)))
  | .store src ptr offset => do
    let region ← access c s ptr offset
    let v ← s.word src
    next {s with memory := fun i j =>
      if i = region ∧ j = offset then v else s.memory i j}

def execute (c : Code) (next : State → Option Observation) : List Op → State → Option Observation
  | [], s => next s
  | op :: ops, s => step c s (execute c next ops) op

def bindArgs (s : State) : List Nat → List Val → Option State
  | [], [] => some s
  | p :: ps, v :: vs => bindArgs (s.assign p v) ps vs
  | _, _ => none

-- A missing block, malformed arguments, ill-typed instruction, invalid
-- access, trap or fuel exhaustion all fail. Jump arguments are sampled
-- from the predecessor before any destination parameter is bound.
def run (c : Code) (fuel label : Nat) (args : List Val) (s : State) : Option Observation :=
  match fuel with
  | 0 => none
  | k+1 => do
    let b ← c.blocks.lookup label
    let start ← bindArgs s b.params args
    execute c (fun t => do
      match b.finish with
      | .jump dest xs => run c k dest (← xs.mapM t.regs) t
      | .branch test yes no =>
        if ← t.bit test then run c k yes [] t else run c k no [] t
      | .trap => none
      | .ret src =>
        return (← t.word src, t.memory 0 0, t.memory 0 wordBytes,
          t.memory 0 (2*wordBytes), t.memory 0 (3*wordBytes))) b.body start

def invoke (c : Code) (m : Memory) (fuel : Nat) (p n lim al : UInt64) : Option Observation :=
  run c fuel 0 [.ptr 0,.word p,.word n,.word lim,.word al] ⟨fun _ => none,m⟩

def addr (p al rem : UInt64) : UInt64 :=
  p + (if decide (rem = 0) then 0 else al - rem)

def charged (p n a : UInt64) : Observation := (0,1,a,a+n,a+n-p)
def refused : Observation := (0,0,0,0,0)

def decision (p n lim al rem : UInt64) : Option Observation :=
  let a := addr p al rem
  if decide (al = 0) then some refused
  else if decide (p ≤ a) then
    if decide (a ≤ a + n) then
      if decide (a + n ≤ lim) then some (charged p n a)
      else some refused
    else some refused
  else some refused

def blockFuel := 11

clif_recursion_budget
theorem symbolic (m : Memory) (p n lim al : UInt64) (k : Nat) :
    invoke emitted m (k + blockFuel) p n lim al =
      if decide (al = 0) then decision p n lim al 0
      else if al = 0 then none else decision p n lim al (p % al) := by
  rfl

-- An exact return includes the status and all payload words even for
-- None. No assumption of positive alignment or successful allocation.
theorem emitted_result (m : Memory) (p n lim al : UInt64) (fuel : Nat)
    (enough : blockFuel ≤ fuel) :
    invoke emitted m fuel p n lim al = ArenaArm.expected (dispatch_arena p n lim al) := by
  obtain ⟨k,rfl⟩ := Nat.exists_eq_add_of_le enough
  rw [Nat.add_comm,symbolic]
  by_cases ha : al = 0
  · simp [ha,decision,dispatch_arena,Id.run,pure,bind,ArenaArm.expected,ArenaArm.rejected,refused]
  by_cases hz : p % al = 0 <;>
    simp [ha,hz,decision,addr,dispatch_arena,Id.run,pure,bind] <;>
    (repeat' split) <;> simp_all [ArenaArm.expected,ArenaArm.rejected,refused,charged]

def output : VesperProofs.ArenaX86.Observation → Option Observation
  | obs => match obs.status, obs.result with
    | .word status, ((_, .word tag), (_, .word a), (_, .word b), (_, .word cost)) =>
      some (status, tag, a, b, cost)
    | _, _ => none

theorem linked_words (m : Memory) (p n lim al : UInt64) (fuel : Nat)
    (enough : blockFuel ≤ fuel) (regs stack out : ArenaArm.Memory)
    (x : VesperProofs.ArenaX86.Caller) :
    let obs := invoke emitted m fuel p n lim al
    obs = ArenaArm.invoke allocator_dynamic_arm (ArenaArm.entry p n lim al regs stack out) ∧
    obs = (VesperProofs.ArenaX86.run allocator_dynamic_x86 x p n lim al).bind output := by
  dsimp only
  rw [emitted_result m p n lim al fuel enough, ArenaArm.emitted_result,
    VesperProofs.ArenaX86.emitted_result]
  cases dispatch_arena p n lim al with
  | none => exact ⟨rfl,rfl⟩
  | some ans => obtain ⟨_,_,_⟩ := ans; exact ⟨rfl,rfl⟩

theorem reply (m : Memory) (p n lim al : UInt64) (fuel : Nat) (enough : blockFuel ≤ fuel)
    (caller : Caller) :
    armReply (invoke emitted m fuel p n lim al) = callLinked p n lim al caller := by
  rw [emitted_result m p n lim al fuel enough,linked_dispatch]
  cases dispatch_arena p n lim al with
  | none => rfl
  | some ans => obtain ⟨_,_,_⟩ := ans; rfl

open HandlerGrades

-- The next request can depend on the entire previous address history.
-- A trap and an allocator refusal remain distinguishable at every call.
def schedule (s : Scope) (mem : List UInt64 → Memory) (fuel : List UInt64 → Nat)
    (h : List UInt64) (p : UInt64) : Schedule Program → Option Result
  | .done body => some (viaPrelude (arena s.limit.toNat) body (finish (arena s.limit.toNat)) p.toNat)
  | .alloc a next =>
    match armReply (invoke emitted (mem h) (fuel h) p a.bytes s.limit a.alignment) with
    | none => none
    | some none => some ⟨(.value s.limit.toNat,p.toNat),0⟩
    | some (some (address,state,work)) =>
      (schedule s mem fuel (address :: h) state (next address.toNat)).map (charge work.toNat)

theorem scheduled (s : Scope) (mem : List UInt64 → Memory) (fuel : List UInt64 → Nat)
    (enough : ∀ h, blockFuel ≤ fuel h) (callers : List UInt64 → Caller)
    (h : List UInt64) (p : UInt64) (jobs : Schedule Program) :
    schedule s mem fuel h p jobs = linkedRun s callers h p jobs := by
  induction jobs generalizing h p with
  | done => rfl
  | alloc a next ih =>
    rw [schedule,reply _ _ _ _ _ _ (enough h) (callers h),linkedRun]
    cases callLinked p a.bytes s.limit a.alignment (callers h) with
    | none => rfl
    | some ans =>
      cases ans with
      | none => rfl
      | some out =>
        obtain ⟨address,state,work⟩ := out
        simp only [ih]

theorem charged_schedule (s : Scope) (mem : List UInt64 → Memory) (fuel : List UInt64 → Nat)
    (enough : ∀ h, blockFuel ≤ fuel h) (callers : List UInt64 → Caller)
    (h : List UInt64) (p : UInt64) (jobs : Schedule Program) :
    ∃ bs last,
      (∃ body, Selected s p jobs bs last body ∧
        schedule s mem fuel h p jobs =
          some (charge (bs.map fun b => b.work.toNat).sum
            (viaPrelude (arena s.limit.toNat) body (finish (arena s.limit.toNat)) last.toNat))) ∨
      (∃ denied, FirstRefusal s p jobs bs last denied ∧
        schedule s mem fuel h p jobs =
          some ⟨(.value s.limit.toNat,last.toNat),(bs.map fun b => b.work.toNat).sum⟩) := by
  simp only [scheduled s mem fuel enough callers]
  exact linked_total s callers h p jobs

-- Shrinking all tag/payload slots to one word makes even the ignored
-- load on the zero-alignment refusal invalid.
def shortSlots : Code :=
  { emitted with sizes := emitted.sizes.map (min wordBytes) }

clif_recursion_budget
theorem invalid_payload (m : Memory) (k : Nat) (p n lim : UInt64) :
    invoke shortSlots m (k + blockFuel) p n lim 0 = none ∧
    invoke emitted m (k + blockFuel) p n lim 0 = some refused := by
  exact ⟨rfl,rfl⟩

-- Deliberately mistranslate subtraction as addition. This test reaches
-- the charge in the success continuation even when no padding is needed.
def badSub : Op → Op
  | .binary .sub d x y => .binary .add d x y
  | op => op

def wrongCharge : Code :=
  { emitted with blocks := emitted.blocks.map fun (i,b) => (i,{b with body := b.body.map badSub}) }

clif_recursion_budget
theorem charge_mutation (m : Memory) (k : Nat) :
    invoke wrongCharge m (k + blockFuel) 1 1 2 1 ≠ invoke emitted m (k + blockFuel) 1 1 2 1 := by
  change some ((0,1,1,2,3) : Observation) ≠ some ((0,1,1,2,1) : Observation)
  decide

-- The path accepting both additions, then failing the limit check,
-- needs all eleven blocks.
clif_recursion_budget
theorem sharp_fuel (m : Memory) :
    invoke emitted m (blockFuel - 1) 0 1 0 1 = none ∧
    invoke emitted m blockFuel 0 1 0 1 = some refused := by
  exact ⟨rfl,rfl⟩

end Vesper.ArenaClif
