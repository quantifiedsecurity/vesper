namespace Vesper.ArenaArm.Flat

open VesperProofs.ArenaX86.Flat (Words offset exact_offset nested addressLimit stackAlignment)

def resultBytes := resultWords * wordBytes
def protectedStart : Nat := 18
def linkRegister : Nat := 30

-- Both accessible ranges are disjoint from code. The caller supplies a
-- valid return link and access to aligned words in these two ranges.
structure Placement where
  base : UInt64
  dest : UInt64
  stackFits : base.toNat + frameBytes < addressLimit
  outFits : dest.toNat + resultBytes ≤ addressLimit
  alignedStack : base.toNat % stackAlignment = 0
  alignedDest : dest.toNat % wordBytes = 0
  disjoint : base.toNat + frameBytes ≤ dest.toNat ∨ dest.toNat + resultBytes ≤ base.toNat

def cell (base : UInt64) (i : Nat) := offset base (i*wordBytes)

def Outside (p : Placement) (a : UInt64) :=
  (a.toNat < p.base.toNat ∨ p.base.toNat + frameBytes ≤ a.toNat) ∧
  (a.toNat < p.dest.toNat ∨ p.dest.toNat + resultBytes ≤ a.toNat)

theorem frame_cell (p : Placement) {i : Nat} (hi : i < frameBytes / wordBytes) :
    (cell p.base i).toNat = p.base.toNat + i*wordBytes ∧
    (cell p.base i).toNat % wordBytes = 0 ∧ i*wordBytes < frameBytes := by
  have fits := p.stackFits
  have aligned := p.alignedStack
  unfold stackAlignment at aligned
  have small : i*wordBytes < frameBytes := by unfold frameBytes wordBytes at *; omega
  rw [cell,exact_offset _ _ (by omega)]
  unfold wordBytes at *
  omega

theorem result_cell (p : Placement) {i : Nat} (hi : i < resultWords) :
    (cell p.dest i).toNat = p.dest.toNat + i*wordBytes ∧
    (cell p.dest i).toNat % wordBytes = 0 ∧ i*wordBytes < resultBytes := by
  have fits := p.outFits
  have aligned := p.alignedDest
  have small : i*wordBytes < resultBytes := by unfold resultBytes wordBytes; omega
  rw [cell,exact_offset _ _ (by omega)]
  unfold wordBytes at *
  omega

theorem separate (p : Placement) {i j : Nat} (hi : i < frameBytes / wordBytes) (hj : j < resultWords) :
    cell p.base i ≠ cell p.dest j := by
  have ⟨x,_,y⟩ := frame_cell p hi
  have ⟨z,_,t⟩ := result_cell p hj
  have := p.disjoint
  intro bad
  have := congrArg UInt64.toNat bad
  omega

theorem add_cell (a : UInt64) (n i : Nat) (h : n % wordBytes = 0) :
    cell (offset a n) i = cell a (n / wordBytes + i) := by
  unfold cell
  rw [nested]
  congr 1
  unfold wordBytes at *
  omega

structure Cpu where
  reg : Memory
  mem : Words
  left : UInt64
  right : UInt64

def Cpu.set (c : Cpu) (d : Nat) (v : UInt64) : Cpu := {c with reg := put c.reg d v}
def Cpu.read (c : Cpu) (d : Nat) : UInt64 := if d = zr then 0 else c.reg d
def Cpu.store (c : Cpu) (a v : UInt64) : Cpu :=
  {c with mem := fun i => if i = a then v else c.mem i}

def raw (p : Placement) : Value → UInt64
  | .stack n => offset p.base n
  | .result => p.dest
  | .word v => v

structure Rel (p : Placement) (initial : Words) (s : State) (c : Cpu) : Prop where
  reg : ∀ i, c.reg i = raw p (s.reg i)
  stack : ∀ i, i < frameBytes / wordBytes → c.mem (cell p.base i) = s.frame i
  out : ∀ i, i < resultWords → c.mem (cell p.dest i) = s.out i
  outside : ∀ a, Outside p a → c.mem a = initial a
  left : c.left = s.left
  right : c.right = s.right

variable {p : Placement} {initial : Words} {s : State} {c : Cpu}

theorem Rel.set (h : Rel p initial s c) (d : Nat) (v : Value) :
    Rel p initial (s.set d v) (c.set d (raw p v)) := by
  refine ⟨?_,h.stack,h.out,h.outside,h.left,h.right⟩
  intro j
  simp only [State.set,Cpu.set,put]
  split <;> simp [h.reg]

theorem Rel.data (h : Rel p initial s c) (d : Nat) (v : UInt64) :
    Rel p initial (s.data d v) (c.set d v) := h.set _ (.word v)

theorem Rel.compare (h : Rel p initial s c) (x y : UInt64) :
    Rel p initial {s with left := x,right := y} {c with left := x,right := y} :=
  ⟨h.reg,h.stack,h.out,h.outside,rfl,rfl⟩

theorem Rel.read (h : Rel p initial s c) {n : Nat} (ok : s.scalar n = true) :
    c.read n = s.read n := by
  simp only [Cpu.read,State.read,h.reg,State.scalar] at *
  by_cases z : n = zr
  · simp [z]
  cases eq : s.reg n <;> simp [z,eq] at ok <;> rfl

theorem Rel.store_stack (h : Rel p initial s c) (i : Nat) (hi : i < frameBytes / wordBytes) (v : UInt64) :
    Rel p initial {s with frame := put s.frame i v} (c.store (cell p.base i) v) := by
  obtain ⟨offsetEq,_,small⟩ := frame_cell p hi
  refine ⟨h.reg,?_,?_,?_,h.left,h.right⟩
  · intro j hj
    simp only [Cpu.store,put]
    by_cases eq : j = i
    · subst j
      simp
    · have ne : cell p.base j ≠ cell p.base i := by
        intro e
        have := congrArg UInt64.toNat e
        have := (frame_cell p hj).1
        unfold wordBytes at *
        omega
      simp [eq,ne,h.stack j hj]
  · intro j hj
    simp [Cpu.store,Ne.symm (separate p hi hj),h.out j hj]
  · intro addr ha
    have ne : addr ≠ cell p.base i := by
      intro eq
      subst addr
      obtain ⟨other,_⟩ := ha
      omega
    simp [Cpu.store,ne,h.outside addr ha]

theorem Rel.store_out (h : Rel p initial s c) (i : Nat) (hi : i < resultWords) (v : UInt64) :
    Rel p initial {s with out := put s.out i v} (c.store (cell p.dest i) v) := by
  obtain ⟨offsetEq,_,small⟩ := result_cell p hi
  refine ⟨h.reg,?_,?_,?_,h.left,h.right⟩
  · intro j hj
    simp [Cpu.store,separate p hj hi,h.stack j hj]
  · intro j hj
    simp only [Cpu.store,put]
    by_cases eq : j = i
    · subst j
      simp
    · have ne : cell p.dest j ≠ cell p.dest i := by
        intro e
        have := congrArg UInt64.toNat e
        have := (result_cell p hj).1
        unfold wordBytes at *
        omega
      simp [eq,ne,h.out j hj]
  · intro addr ha
    have ne : addr ≠ cell p.dest i := by
      intro eq
      subst addr
      obtain ⟨_,other⟩ := ha
      omega
    simp [Cpu.store,ne,h.outside addr ha]

-- Arithmetic uses register 31 as zero. Address forms use it as SP.
-- The checked symbol only moves general registers.
def Cpu.step (c : Cpu) : Op → Cpu
  | .frame => c.set sp (c.reg sp - frameBytes.toUInt64)
  | .imm d k => c.set d (UInt64.ofNat k)
  | .mov d n => c.set d (c.reg n)
  | .cmpi n k => {c with left := c.read n,right := UInt64.ofNat k}
  | .cmp n m => {c with left := c.read n,right := c.read m}
  | .cset d => c.set d (if c.left = c.right then 1 else 0)
  | .csel d n m => c.set d (if c.left = c.right then c.read m else c.read n)
  | .udiv d n m => c.set d (c.read n / c.read m)
  | .msub d n m a => c.set d (c.read a - c.read n * c.read m)
  | .sub d n m => c.set d (c.read n - c.read m)
  | .add d n m => c.set d (c.read n + c.read m)
  | .addr d n k => c.set d (offset (c.reg n) k)
  | .str d n k => c.store (cell (c.reg n) k) (c.read d)
  | .ldr d n k => c.set d (c.mem (cell (c.reg n) k))
  | _ => c

def branch (c : Cpu) (pc : Nat) : Op → Nat
  | .b t => t
  | .bne t => if c.left = c.right then pc+1 else t
  | .bhi t => if c.left ≤ c.right then pc+1 else t
  | .cbnz n t => if c.read n = 0 then pc+1 else t
  | _ => pc+1

def execute (code : List Op) : Nat → Nat → Cpu → Option Cpu
  | 0, _, _ => none
  | fuel + 1, pc, cpu =>
    match code[pc]? with
    | none | some .udf => none
    | some .ret => some cpu
    | some op => execute code fuel (branch cpu pc op) (cpu.step op)

def writes (d : Nat) : Bool := decide (d < protectedStart) || d == sp

def allowed : Op → Bool
  | .imm d _ | .mov d _ | .cset d | .csel d _ _ | .udiv d _ _
  | .msub d _ _ _ | .sub d _ _ | .add d _ _ | .addr d _ _ | .ldr d _ _ => writes d
  | _ => true

theorem clobbered_link (code : List Op) (v : Nat) (bad : Op.imm linkRegister v ∈ code) :
    code.all allowed = false := by
  cases ok : code.all allowed with
  | false => rfl
  | true => exact (List.all_eq_true.mp ok _ bad).symm

theorem body_allowed : body.all allowed = true := by decide

theorem set_intact (c : Cpu) (i d : Nat) (lo : protectedStart ≤ i) (hi : i ≤ linkRegister)
    (ok : writes d = true) (v : UInt64) : (c.set d v).reg i = c.reg i := by
  simp only [writes,Bool.or_eq_true,decide_eq_true_eq,beq_iff_eq] at ok
  have ne : i ≠ d := by unfold linkRegister sp at *; omega
  exact ite_eq_right ne

theorem intact (c : Cpu) (i : Nat) (lo : protectedStart ≤ i) (hi : i ≤ linkRegister)
    (op : Op) (ok : allowed op = true) : (c.step op).reg i = c.reg i := by
  cases op with
  | frame => exact set_intact c i sp lo hi rfl _
  | _ => first | rfl | exact set_intact c i _ lo hi ok _

theorem preserved (code : List Op) (valid : code.all allowed = true) (fuel pc : Nat)
    (cpu r : Cpu) (done : execute code fuel pc cpu = some r)
    (i : Nat) (lo : protectedStart ≤ i) (hi : i ≤ linkRegister) : r.reg i = cpu.reg i := by
  induction fuel generalizing pc cpu with
  | zero => contradiction
  | succ n ih =>
    rw [execute] at done
    split at done <;> try contradiction
    · exact congrArg (fun s : Cpu => s.reg i) (Option.some.inj done).symm
    · rename_i op _ _ atPc
      have mem := List.mem_of_getElem? atPc
      have ok := List.all_eq_true.mp valid op mem
      exact (ih _ _ done).trans (intact cpu i lo hi op ok)

theorem Rel.execute (h : Rel p initial s c) (code : List Op) (fuel pc : Nat)
    (obs : Return) (done : run code fuel pc s = some obs) :
    ∃ u t, u.finish = some obs ∧ Rel p initial u t ∧ execute code fuel pc c = some t := by
  induction fuel generalizing s c pc with
  | zero => contradiction
  | succ k ih =>
    rw [run] at done
    rw [execute]
    cases atPc : code[pc]? with
    | none => rw [atPc] at done; contradiction
    | some op =>
      rw [atPc] at done
      cases op <;> simp only [Cpu.step,branch] at done ⊢
      case udf => contradiction
      case ret => exact ⟨s,c,done,h,rfl⟩
      case frame =>
        split at done <;> try contradiction
        rename_i i eq
        split at done <;> try contradiction
        rename_i start
        rw [h.reg,eq,start,raw,offset,UInt64.add_sub_cancel]
        simpa [raw,offset] using ih (h.set sp (.stack 0)) _ done
      case imm => exact ih (h.data _ _) _ done
      case mov => rw [h.reg]; exact ih (h.set _ _) _ done
      case cmpi =>
        split at done <;> try contradiction
        rename_i ok
        rw [h.read ok]
        exact ih (h.compare _ _) _ done
      case cmp =>
        split at done <;> try contradiction
        rename_i ok
        simp only [Bool.and_eq_true] at ok
        rw [h.read ok.1,h.read ok.2]
        exact ih (h.compare _ _) _ done
      case b => exact ih h _ done
      case bne =>
        rw [h.left,h.right]
        split at done <;> rename_i cond <;> simp only [cond] <;> exact ih h _ done
      case bhi =>
        rw [h.left,h.right]
        split at done <;> rename_i cond <;> simp only [cond] <;> exact ih h _ done
      case cbnz =>
        split at done <;> try contradiction
        rename_i ok
        rw [h.read ok]
        split at done <;> rename_i cond <;> simp only [cond] <;> exact ih h _ done
      case cset => rw [h.left,h.right]; exact ih (h.data _ _) _ done
      case csel =>
        split at done <;> try contradiction
        rename_i ok
        simp only [Bool.and_eq_true] at ok
        rw [h.left,h.right,h.read ok.1,h.read ok.2]
        exact ih (h.data _ _) _ done
      case msub =>
        split at done <;> try contradiction
        rename_i ok
        rw [h.read ok]
        split at done <;> try contradiction
        rename_i both
        simp only [Bool.and_eq_true] at both
        rw [h.read both.1,h.read both.2]
        exact ih (h.data _ _) _ done
      case addr =>
        split at done <;> try contradiction
        rename_i i eq
        rw [h.reg,eq,raw,nested]
        exact ih (h.set _ (.stack _)) _ done
      case str =>
        split at done <;> try contradiction
        rename_i ok
        rw [h.read ok,h.reg]
        split at done <;> try contradiction
        · rename_i i eq
          split at done <;> try contradiction
          rename_i fit
          rw [eq,raw,add_cell _ _ _ fit.1]
          exact ih (h.store_stack _ fit.2 _) _ done
        · rename_i eq
          split at done <;> try contradiction
          rename_i fit
          rw [eq,raw]
          exact ih (h.store_out _ fit _) _ done
      case ldr =>
        split at done <;> try contradiction
        rename_i i eq
        split at done <;> try contradiction
        rename_i fit
        rw [h.reg,eq,raw,add_cell _ _ _ fit.1,h.stack _ fit.2]
        exact ih (h.data _ _) _ done
      all_goals
        split at done <;> try contradiction
        rename_i ok
        simp only [Bool.and_eq_true] at ok
        rw [h.read ok.1,h.read ok.2]
        exact ih (h.data _ _) _ done

def stackPointer (p : Placement) := offset p.base frameBytes

theorem stack_aligned (p : Placement) :
    (stackPointer p).toNat = p.base.toNat + frameBytes ∧
    (stackPointer p).toNat % stackAlignment = 0 := by
  have := p.alignedStack
  rw [stackPointer,exact_offset _ _ p.stackFits]
  unfold stackAlignment frameBytes at *
  omega

def enter (p : Placement) (regs : Memory) (mem : Words) (a n l k : UInt64) : Cpu :=
  ⟨fun i => if i = sp then stackPointer p else match i with
    | 0 => p.dest
    | 1 => a
    | 2 => n
    | 3 => l
    | 4 => k
    | r => regs r,
   mem,0,0⟩

theorem entry_rel (p : Placement) (regs : Memory) (mem : Words) (a n l k : UInt64) :
    Rel p mem (entry a n l k regs (mem ∘ cell p.base) (mem ∘ cell p.dest)) (enter p regs mem a n l k) := by
  refine ⟨?_,fun _ _ => rfl,fun _ _ => rfl,fun _ _ => rfl,rfl,rfl⟩
  intro i
  simp only [entry,enter]
  split
  · rfl
  split <;> try rfl
  split <;> first | contradiction | rfl

def returned (words : List UInt32) (cpu : Cpu) : Option (UInt64 × Cpu) := do
  if body.mapIdx encode = words.map UInt32.toNat then
    let t ← execute body body.length 0 cpu
    return (t.reg linkRegister,t)
  else none

def readResult (p : Placement) (cpu : Cpu) : Return :=
  (cpu.reg 0,cpu.mem (cell p.dest 0),cpu.mem (cell p.dest 1),
    cpu.mem (cell p.dest 2),cpu.mem (cell p.dest 3))

theorem Rel.finish (h : Rel p initial s c) (obs : Return) (done : s.finish = some obs) :
    c.reg sp = stackPointer p ∧ readResult p c = obs := by
  unfold State.finish at done
  split at done <;> try contradiction
  rename_i i v frame status
  split at done <;> try contradiction
  rename_i restored
  rw [h.reg,frame,restored]
  refine ⟨rfl,?_⟩
  rw [readResult,h.reg,status,h.out 0 (by decide),h.out 1 (by decide),
    h.out 2 (by decide),h.out 3 (by decide)]
  exact Option.some.inj done

def Saved (before after : Memory) : Prop :=
  ∀ i, protectedStart ≤ i → i ≤ linkRegister → after i = before i

theorem enter_saved (p : Placement) (regs : Memory) (mem : Words) (a n l k : UInt64) :
    Saved regs (enter p regs mem a n l k).reg := by
  intro i lo hi
  have ne : i ≠ sp := by unfold sp linkRegister at *; omega
  simp only [enter,ne,ite_false]
  split <;> unfold protectedStart at lo <;> first | rfl | omega

structure Contract (p : Placement) (regs : Memory) (mem : Words) (ans : Return) (cpu : Cpu) : Prop where
  restored : cpu.reg sp = stackPointer p
  saved : Saved regs cpu.reg
  result : readResult p cpu = ans
  untouched : ∀ a, Outside p a → cpu.mem a = mem a

theorem flat_execution (p : Placement) (regs : Memory) (mem : Words)
    (a n l k : UInt64) (obs : Return) (answer : expected (dispatch_arena a n l k) = some obs) :
    ∃ cpu, returned allocator_dynamic_arm (enter p regs mem a n l k) = some (regs linkRegister,cpu) ∧
      Contract p regs mem obs cpu := by
  have typed := (emitted_result a n l k regs (mem ∘ cell p.base) (mem ∘ cell p.dest)).trans answer
  rw [invoke,ite_eq_left encoded] at typed
  obtain ⟨u,cpu,done,h,exec⟩ := (entry_rel p regs mem a n l k).execute _ _ _ _ typed
  obtain ⟨restored,result⟩ := h.finish obs done
  have saved : Saved regs cpu.reg := fun i lo hi =>
    (preserved body body_allowed _ _ _ _ exec i lo hi).trans (enter_saved p regs mem a n l k i lo hi)
  refine ⟨cpu,?_,restored,saved,result,h.outside⟩
  simp [returned,encoded,exec,saved linkRegister (by decide) (Nat.le_refl _)]

theorem flat_result (p : Placement) (regs : Memory) (mem : Words) (a n l k : UInt64) :
    ∃ cpu obs, returned allocator_dynamic_arm (enter p regs mem a n l k) = some (regs linkRegister,cpu) ∧
      Contract p regs mem obs cpu ∧ expected (dispatch_arena a n l k) = some obs := by
  have ex : ∃ obs, expected (dispatch_arena a n l k) = some obs := by
    rcases dispatch_arena a n l k with _ | ⟨_,_,_⟩ <;> exact ⟨_,rfl⟩
  obtain ⟨obs,answer⟩ := ex
  obtain ⟨cpu,done,h⟩ := flat_execution p regs mem a n l k obs answer
  exact ⟨cpu,obs,done,h,answer⟩

theorem live_return (p : Placement) (regs : Memory) (mem : Words) (a n l k : UInt64)
    (clif : ArenaClif.Memory) (fuel : Nat) (enough : ArenaClif.blockFuel ≤ fuel) :
    ∃ cpu, returned allocator_dynamic_arm (enter p regs mem a n l k) = some (regs linkRegister,cpu) ∧
      cpu.reg sp = stackPointer p ∧ Saved regs cpu.reg ∧
      (∀ addr, Outside p addr → cpu.mem addr = mem addr) ∧
      ArenaClif.invoke ArenaClif.emitted clif fuel a n l k = some (readResult p cpu) := by
  obtain ⟨cpu,obs,done,h,ok⟩ := flat_result p regs mem a n l k
  refine ⟨cpu,done,h.restored,h.saved,h.untouched,?_⟩
  rw [h.result,ArenaClif.emitted_result _ _ _ _ _ _ enough,ok]

theorem changed_code (words : List UInt32) (h : words ≠ allocator_dynamic_arm) (cpu : Cpu) :
    returned words cpu = none := by
  unfold returned
  split
  · rename_i eq
    have equal := congrArg (List.map UInt32.ofNat) (encoded.symm.trans eq)
    simp [List.map_map,Function.comp_def] at equal
    exact False.elim (h equal.symm)
  · rfl

open Vesper.ArenaCorrespondence HandlerGrades

theorem invoke_result (p : Placement) (regs : Memory) (mem : Words) (a n l k : UInt64) :
    ∃ cpu, returned allocator_dynamic_arm (enter p regs mem a n l k) = some (regs linkRegister,cpu) ∧
      Saved regs cpu.reg ∧ (∀ addr, Outside p addr → cpu.mem addr = mem addr) ∧
      armReply (some (readResult p cpu)) = some (dispatch_arena a n l k) := by
  obtain ⟨cpu,obs,done,h,answer⟩ := flat_result p regs mem a n l k
  refine ⟨cpu,done,h.saved,h.untouched,?_⟩
  rw [h.result,← answer]
  rcases dispatch_arena a n l k with _ | ⟨_,_,_⟩ <;> rfl

-- Reuse the caller's frame and memory on subsequent allocations.
def calls (p : Placement) (scope : Scope) (regs : Memory) (mem : Words) (cursor : UInt64) :
    Schedule Program → Option (Result × Memory × Words)
  | .done body =>
    let h := arena scope.limit.toNat
    some (viaPrelude h body (finish h) cursor.toNat,regs,mem)
  | .alloc a next => do
    let (pc,cpu) ← returned allocator_dynamic_arm (enter p regs mem cursor a.bytes scope.limit a.alignment)
    if pc ≠ regs linkRegister then none else
    let reply ← armReply (some (readResult p cpu))
    match reply with
    | none => some (⟨(.value scope.limit.toNat,cursor.toNat),0⟩,cpu.reg,cpu.mem)
    | some (addr,state,work) =>
      let (v,rs,ws) ← calls p scope cpu.reg cpu.mem state (next addr.toNat)
      return (charge work.toNat v,rs,ws)

theorem flat_sequence (p : Placement) (scope : Scope) (regs : Memory) (mem : Words)
    (cursor : UInt64) (jobs : Schedule Program) :
    ∃ rs ws, calls p scope regs mem cursor jobs = some (runDynamic scope cursor jobs,rs,ws) ∧
      Saved regs rs ∧ ∀ a, Outside p a → ws a = mem a := by
  induction jobs generalizing regs mem cursor with
  | done body => exact ⟨regs,mem,rfl,fun _ _ _ => rfl,fun _ _ => rfl⟩
  | alloc a next ih =>
    obtain ⟨cpu,done,save,outside,reply⟩ := invoke_result p regs mem cursor a.bytes scope.limit a.alignment
    simp only [calls,done,Option.bind_eq_bind,Option.bind_some,reply,ne_eq,not_true_eq_false,
      ite_false,runDynamic]
    cases dispatch_arena cursor a.bytes scope.limit a.alignment with
    | none => exact ⟨_,_,rfl,save,outside⟩
    | some out =>
      obtain ⟨addr,state,work⟩ := out
      obtain ⟨rs,ws,steps,saved,untouched⟩ := ih addr.toNat cpu.reg cpu.mem state
      refine ⟨rs,ws,?_,fun i lo hi => (saved i lo hi).trans (save i lo hi),
        fun x h => (untouched x h).trans (outside x h)⟩
      simp [steps]

theorem both_total (scope : Scope) (cursor : UInt64) (jobs : Schedule Program)
    (p : Placement) (regs : Memory) (mem : Words)
    (x : VesperProofs.ArenaX86.Flat.Placement) (xr : VesperProofs.ArenaX86.Flat.Registers) (xm : Words) :
    ∃ rs ws xs ys bs last value,
      calls p scope regs mem cursor jobs = some (value,rs,ws) ∧
      VesperProofs.ArenaX86.Flat.calls x scope xr xm cursor jobs = some (value,xs,ys) ∧
      Saved regs rs ∧ VesperProofs.ArenaX86.Flat.preserved xs = VesperProofs.ArenaX86.Flat.preserved xr ∧
      (∀ a, Outside p a → ws a = mem a) ∧ (∀ a, VesperProofs.ArenaX86.Flat.Outside x a → ys a = xm a) ∧
      ((∃ body, Selected scope cursor jobs bs last body ∧
          value = charge (bs.map fun b => b.work.toNat).sum
            (viaPrelude (arena scope.limit.toNat) body (finish (arena scope.limit.toNat)) last.toNat)) ∨
       (∃ denied, FirstRefusal scope cursor jobs bs last denied ∧
          value = ⟨(.value scope.limit.toNat,last.toNat),(bs.map fun b => b.work.toNat).sum⟩)) := by
  obtain ⟨rs,ws,steps,saved,outside⟩ := flat_sequence p scope regs mem cursor jobs
  obtain ⟨xs,ys,xsteps,xsaved,xoutside⟩ :=
    VesperProofs.ArenaX86.Flat.flat_sequence x scope xr xm cursor jobs
  let callers : List UInt64 → Caller := fun _ => .arm regs (mem ∘ cell p.base) (mem ∘ cell p.dest)
  obtain ⟨bs,last,outcome⟩ := linked_total scope callers [] cursor jobs
  refine ⟨rs,ws,xs,ys,bs,last,_,steps,xsteps,saved,xsaved,outside,xoutside,?_⟩
  simpa only [linked_run,Option.some.injEq] using outcome

end Vesper.ArenaArm.Flat
