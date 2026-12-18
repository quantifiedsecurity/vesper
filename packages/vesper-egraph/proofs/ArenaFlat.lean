namespace VesperProofs.ArenaX86.Flat

-- A single memory of aligned 64-bit words indexed by byte address.
-- Signed and unsigned instruction encodings were checked by decode_linked.
-- The caller grants access to these ranges. Code is separate and read-only.
abbrev Words := UInt64 → UInt64
def stackAlignment : Nat := 16
def addressLimit : Nat := UInt64.size
def stackBytes := frameBytes + wordBytes

structure Placement where
  base : UInt64
  dest : UInt64
  stackFits : base.toNat + stackBytes < addressLimit
  outFits : dest.toNat + resultBytes ≤ addressLimit
  alignedStack : base.toNat % stackAlignment = 0
  alignedDest : dest.toNat % wordBytes = 0
  disjoint : base.toNat + stackBytes ≤ dest.toNat ∨ dest.toNat + resultBytes ≤ base.toNat

def offset (a : UInt64) (i : Nat) : UInt64 := a + i.toUInt64

theorem exact_offset (a : UInt64) (i : Nat) (fits : a.toNat + i < addressLimit) :
    (offset a i).toNat = a.toNat + i := by
  have small : i < UInt64.size := by unfold addressLimit at fits; omega
  rw [offset,UInt64.toNat_add]
  change (a.toNat + i % UInt64.size) % addressLimit = _
  rw [Nat.mod_eq_of_lt small,Nat.mod_eq_of_lt fits]

def Placement.ret (p : Placement) := offset p.base frameBytes

theorem stack_offset (p : Placement) (i : Nat) (hi : i ≤ stackBytes) :
    (offset p.base i).toNat = p.base.toNat + i := by
  exact exact_offset _ _ (by have := p.stackFits; omega)

theorem out_offset (p : Placement) (i : Nat) (hi : i < resultBytes) :
    (offset p.dest i).toNat = p.dest.toNat + i := by
  exact exact_offset _ _ (by have := p.outFits; omega)

theorem aligned (p : Placement) :
    p.ret.toNat % stackAlignment = wordBytes ∧
    (offset p.ret wordBytes).toNat = p.base.toNat + stackBytes ∧
    (offset p.ret wordBytes).toNat % stackAlignment = 0 := by
  have base := p.alignedStack
  have r : p.ret.toNat = p.base.toNat + frameBytes := stack_offset p _ (by unfold stackBytes; omega)
  have add : (offset p.ret wordBytes).toNat = p.ret.toNat + wordBytes := by
    apply exact_offset
    rw [r,Nat.add_assoc]
    exact p.stackFits
  rw [add,r]
  unfold stackAlignment at *
  unfold stackBytes frameBytes wordBytes
  omega

theorem fits_info {i n : Nat} (h : Machine.fits i n = true) :
    i % wordBytes = 0 ∧ i + wordBytes ≤ n := by
  simpa [Machine.fits] using h

theorem stack_info (p : Placement) {i : Nat} (h : Machine.fits i frameBytes = true) :
    (offset p.base i).toNat = p.base.toNat + i ∧
    (offset p.base i).toNat % wordBytes = 0 ∧ i < frameBytes := by
  obtain ⟨lo,hi⟩ := fits_info h
  have hbase := p.alignedStack
  rw [stack_offset p i (by unfold stackBytes; omega)]
  unfold stackAlignment at hbase
  unfold wordBytes at *
  omega

theorem out_info (p : Placement) {i : Nat} (h : Machine.fits i resultBytes = true) :
    (offset p.dest i).toNat = p.dest.toNat + i ∧
    (offset p.dest i).toNat % wordBytes = 0 ∧ i < resultBytes := by
  obtain ⟨lo,hi⟩ := fits_info h
  have hbase := p.alignedDest
  unfold wordBytes at *
  rw [out_offset p i (by omega)]
  omega

theorem separate (p : Placement) {i j : Nat} (hi : Machine.fits i frameBytes = true)
    (hj : Machine.fits j resultBytes = true) : offset p.base i ≠ offset p.dest j := by
  have := p.disjoint
  have ⟨a,_,b⟩ := stack_info p hi
  have ⟨c,_,d⟩ := out_info p hj
  unfold stackBytes at *
  intro eq
  have := congrArg UInt64.toNat eq
  omega

def Outside (p : Placement) (a : UInt64) :=
  (a.toNat < p.base.toNat ∨ p.base.toNat + frameBytes ≤ a.toNat) ∧
  (a.toNat < p.dest.toNat ∨ p.dest.toNat + resultBytes ≤ a.toNat)

theorem ret_outside (p : Placement) : Outside p p.ret := by
  have := p.disjoint
  unfold Outside Placement.ret
  rw [stack_offset p _ (by unfold stackBytes; omega)]
  unfold stackBytes wordBytes at *
  omega

-- Unlike the provenance-aware decoder, these instructions manipulate
-- only 64-bit operands. Spilled output pointers are ordinary words.
structure Cpu where
  regs : Reg → UInt64
  mem : Words
  flags : Option Flags := none
  valid : Bool := true

def Cpu.write (s : Cpu) (r : Reg) (v : UInt64) : Cpu :=
  {s with regs := fun k => if k == r then v else s.regs k}

def Cpu.alu (s : Cpu) (r : Reg) (v : UInt64) : Cpu :=
  {s.write r v with flags := none}

def Cpu.store (s : Cpu) (a v : UInt64) : Cpu :=
  {s with mem := fun j => if j = a then v else s.mem j}

def Cpu.compare (s : Cpu) (x y : UInt64) : Cpu :=
  {s with flags := some ⟨x == y,decide (x ≤ y)⟩}

def Cpu.setcc (s : Cpu) (r : Reg) (test : Flags → Bool) : Cpu :=
  match s.flags with
  | some f => s.write r (if test f then 1 else 0)
  | none => {s with valid := false}

def Cpu.step (s : Cpu) : Op → Cpu
  | .subRsp => s.alu .sp (s.regs .sp - frameBytes.toUInt64)
  | .addRsp => s.alu .sp (offset (s.regs .sp) frameBytes)
  | .mov d r => s.write d (s.regs r)
  | .load d b i => s.write d (s.mem (offset (s.regs b) i))
  | .store b i r => s.store (offset (s.regs b) i) (s.regs r)
  | .lea d i => s.write d (offset (s.regs .sp) i)
  | .clear d => s.alu d 0
  | .test r => s.compare (s.regs r) 0
  | .cmp r t => s.compare (s.regs r) (s.regs t)
  | .setEq d => s.setcc d Flags.zero
  | .setBE d => s.setcc d Flags.belowEq
  | .add d r => s.alu d (s.regs d + s.regs r)
  | .sub d r => s.alu d (s.regs d - s.regs r)
  | .divRCX =>
    let lo := s.regs .ax
    let v := s.regs .cx
    { (s.write .ax (lo / v)).write .dx (lo % v) with
      flags := none, valid := s.valid && s.regs .dx == 0 && v != 0 }
  | .cmoveR8RDX =>
    match s.flags with
    | some f => s.write .r8 (if f.zero then s.regs .dx else s.regs .r8)
    | none => {s with valid := false}
  | .cmpRCXOne => s.compare (s.regs .cx) someTag
  | .setEBXOne => s.write .bx someTag
  | .storeSome => s.store (offset (s.regs .sp) someSlot) someTag

def value (p : Placement) : Value → UInt64
  | .frame i => offset p.base i
  | .out b => b
  | .word x => x

def safe (p : Placement) : Value → Prop
  | .out b => b = p.dest
  | _ => True

structure Rel (p : Placement) (initial : Words) (m : Machine) (s : Cpu) : Prop where
  valid : s.valid = true
  flags : s.flags = m.flags
  reg : ∀ r, s.regs r = value p (m.regs r)
  ptr : ∀ r, safe p (m.regs r)
  stack : ∀ i, Machine.fits i frameBytes = true →
    s.mem (offset p.base i) = value p (m.stack i) ∧ safe p (m.stack i)
  result : ∀ i, Machine.fits i resultBytes = true →
    (m.output i).1 = offset p.dest i ∧ s.mem (offset p.dest i) = value p (m.output i).2
  outside : ∀ a, Outside p a → s.mem a = initial a

variable {p : Placement} {initial : Words} {m : Machine} {s : Cpu}

theorem Rel.write (h : Rel p initial m s) (r : Reg) (v : Value) (ok : safe p v) :
    Rel p initial (m.write r v) (s.write r (value p v)) := by
  refine ⟨h.valid,h.flags,?_,?_,h.stack,h.result,h.outside⟩
  · intro k
    simp only [Machine.write,Cpu.write]
    split <;> simp [h.reg]
  · intro k
    simp only [Machine.write]
    split
    · exact ok
    · exact h.ptr _

theorem Rel.flags_set (h : Rel p initial m s) (f : Option Flags) :
    Rel p initial {m with flags := f} {s with flags := f} :=
  ⟨h.valid,rfl,h.reg,h.ptr,h.stack,h.result,h.outside⟩

theorem Rel.alu (h : Rel p initial m s) (r : Reg) (v : Value) (ok : safe p v) :
    Rel p initial {m.write r v with flags := none} (s.alu r (value p v)) :=
  (h.write r v ok).flags_set none

theorem nested (a : UInt64) (i j : Nat) : offset (offset a i) j = offset a (i+j) := by
  simp [offset,Nat.toUInt64,UInt64.ofNat_add,UInt64.add_assoc]

theorem Rel.load (h : Rel p initial m s) (d b : Reg) (i : Nat) (ok : (m.load d b i).valid = true) :
    Rel p initial (m.load d b i) (s.step (.load d b i)) := by
  simp only [Cpu.step,h.reg,Machine.load] at *
  split at ok <;> try contradiction
  rename_i j he _
  split at ok <;> try contradiction
  rename_i fit
  rw [ite_eq_left fit,he,value,nested,(h.stack _ fit).1]
  exact h.write _ _ (h.stack _ fit).2

theorem Rel.write_stack (h : Rel p initial m s) (i : Nat) (v : Value) (sv : safe p v)
    (hi : Machine.fits i frameBytes = true) :
    Rel p initial {m with stack := fun j => if j == i then v else m.stack j}
      (s.store (offset p.base i) (value p v)) := by
  have ⟨off,_,bound⟩ := stack_info p hi
  refine ⟨h.valid,h.flags,h.reg,h.ptr,?_,?_,?_⟩
  · intro j hj
    simp only [Cpu.store]
    by_cases eq : j = i
    · subst j
      simp [sv]
    · have ne : offset p.base j ≠ offset p.base i := by
        intro he
        have := congrArg UInt64.toNat he
        have := (stack_info p hj).1
        omega
      simp only [ne,eq,beq_iff_eq,ite_false]
      exact h.stack j hj
  · intro j hj
    simp only [Cpu.store,Ne.symm (separate p hi hj),ite_false]
    exact h.result j hj
  · intro a ha
    have ne : a ≠ offset p.base i := by
      intro eq
      subst a
      obtain ⟨outside,_⟩ := ha
      omega
    simp [Cpu.store,ne,h.outside a ha]

theorem Rel.write_result (h : Rel p initial m s) (i : Nat) (v : Value)
    (hi : Machine.fits i resultBytes = true) :
    Rel p initial {m with output := fun j =>
      if j == i then (offset p.dest i,v) else m.output j}
      (s.store (offset p.dest i) (value p v)) := by
  have ⟨off,_,bound⟩ := out_info p hi
  refine ⟨h.valid,h.flags,h.reg,h.ptr,?_,?_,?_⟩
  · intro j hj
    simp only [Cpu.store,separate p hj hi,ite_false]
    exact h.stack j hj
  · intro j hj
    simp only [Cpu.store]
    by_cases eq : j = i
    · subst j
      simp
    · have ne : offset p.dest j ≠ offset p.dest i := by
        intro he
        have := congrArg UInt64.toNat he
        have := (out_info p hj).1
        omega
      simp only [ne,eq,beq_iff_eq,ite_false]
      exact h.result j hj
  · intro a ha
    have ne : a ≠ offset p.dest i := by
      intro eq
      subst a
      obtain ⟨_,outside⟩ := ha
      omega
    simp [Cpu.store,ne,h.outside a ha]

theorem Rel.store (h : Rel p initial m s) (b : Reg) (i : Nat) (v : Value) (sv : safe p v)
    (ok : (m.store b i v).valid = true) :
    Rel p initial (m.store b i v) (s.store (offset (s.regs b) i) (value p v)) := by
  simp only [h.reg,Machine.store] at *
  split at ok <;> try contradiction
  · rename_i j he _
    split at ok <;> try contradiction
    rename_i fit
    rw [ite_eq_left fit,he,value,nested]
    exact h.write_stack _ _ sv fit
  · rename_i base he
    split at ok <;> try contradiction
    rename_i fit
    have dest := h.ptr b
    rw [he,safe] at dest
    rw [ite_eq_left fit,he,value,dest]
    exact h.write_result _ _ fit

theorem valid_before (op : Op) (ok : (m.step op).valid = true) : m.valid = true := by
  cases op <;> simp only [Machine.step,Machine.adjust,Machine.write,Machine.compare,
    Machine.load,Machine.store,Machine.arith,Machine.setcc,Machine.divide,Machine.fault] at ok
  all_goals
    repeat' split at ok
    all_goals first | exact ok | contradiction | simp only [Bool.and_eq_true] at ok; exact ok.1.1

theorem advance_step (m : Machine) (op : Op) : m.advance op = m.step op := by cases m; rfl

theorem Rel.compare (h : Rel p initial m s) (x y : Value) (ok : (m.compare x y).valid = true) :
    Rel p initial (m.compare x y) (s.compare (value p x) (value p y)) := by
  cases x <;> cases y <;> try contradiction
  exact h.flags_set _

theorem Rel.setcc (h : Rel p initial m s) (r : Reg) (test : Flags → Bool)
    (ok : (m.setcc r test).valid = true) :
    Rel p initial (m.setcc r test) (s.setcc r test) := by
  simp only [Machine.setcc,Cpu.setcc,h.flags] at *
  split at ok <;> try contradiction
  rename_i f hf
  rw [hf]
  exact h.write r (.word (if test f then 1 else 0)) trivial

theorem Rel.arith (h : Rel p initial m s) (d r : Reg) (op : UInt64 → UInt64 → UInt64)
    (ok : (m.arith d r op).valid = true) :
    Rel p initial (m.arith d r op) (s.alu d (op (s.regs d) (s.regs r))) := by
  simp only [Machine.arith,h.reg] at *
  split at ok <;> try contradiction
  rename_i a b hd hr
  rw [hd,hr]
  exact h.alu _ _ trivial

theorem Rel.divide (h : Rel p initial m s) (ok : m.divide.valid = true) :
    Rel p initial m.divide (s.step .divRCX) := by
  simp only [Machine.divide,Cpu.step,h.reg] at *
  split at ok <;> try contradiction
  rename_i hi lo v hd ha hc
  simp only [Bool.and_eq_true] at ok
  rw [hd,ha,hc]
  simp only [value,h.valid,ok.1.2,ok.2,Bool.and_self]
  have rel := ((h.write .ax (.word (lo / v)) trivial).write .dx (.word (lo % v)) trivial).flags_set none
  exact ⟨rfl,rel.flags,rel.reg,rel.ptr,rel.stack,rel.result,rel.outside⟩

theorem Rel.step (h : Rel p initial m s) (op : Op) (ok : (m.step op).valid = true) :
    Rel p initial (m.step op) (s.step op) := by
  cases op with
  | subRsp =>
    simp only [Machine.step,Machine.adjust,Cpu.step,h.reg] at *
    split at ok <;> try contradiction
    rename_i i eq
    split at ok <;> try contradiction
    rename_i hi
    rw [ite_eq_left hi,eq,beq_iff_eq.mp hi,value,offset,UInt64.add_sub_cancel]
    simpa [value,offset] using h.alu .sp (.frame 0) trivial
  | addRsp =>
    simp only [Machine.step,Machine.adjust,Cpu.step,h.reg] at *
    split at ok <;> try contradiction
    rename_i i eq
    split at ok <;> try contradiction
    rename_i hi
    rw [ite_eq_left hi,eq,beq_iff_eq.mp hi,value,nested,Nat.zero_add]
    exact h.alu _ _ trivial
  | mov d r => rw [Cpu.step,h.reg]; exact h.write d _ (h.ptr r)
  | load d b i => exact h.load d b i ok
  | store b i r => rw [Cpu.step,h.reg r]; exact h.store _ _ _ (h.ptr r) ok
  | lea d i =>
    simp only [Machine.step,Cpu.step,h.reg] at *
    split at ok <;> try contradiction
    rename_i j eq
    rw [eq,value,nested]
    exact h.write _ _ trivial
  | clear d => exact h.alu d (.word 0) trivial
  | test r => rw [Cpu.step,h.reg]; exact h.compare _ (.word 0) ok
  | cmp r t => simp only [Cpu.step,h.reg]; exact h.compare _ _ ok
  | setEq d => exact h.setcc d Flags.zero ok
  | setBE d => exact h.setcc d Flags.belowEq ok
  | add d r => exact h.arith d r (· + ·) ok
  | sub d r => exact h.arith d r (· - ·) ok
  | divRCX => exact h.divide ok
  | cmoveR8RDX =>
    simp only [Machine.step,Cpu.step,h.reg,h.flags] at *
    split at ok <;> try contradiction
    rename_i f x y hf hd hr
    rw [hf,hd,hr]
    exact h.write _ _ trivial
  | cmpRCXOne => rw [Cpu.step,h.reg]; exact h.compare _ (.word someTag) ok
  | setEBXOne => exact h.write .bx (.word someTag) trivial
  | storeSome => exact h.store _ _ (.word someTag) trivial ok

theorem valid_block (ops : List Op) (ok : (ops.foldl Machine.advance m).valid = true) :
    m.valid = true := by
  induction ops generalizing m with
  | nil => exact ok
  | cons op rest ih =>
    simp only [List.foldl_cons,advance_step] at ok
    exact valid_before op (ih ok)

theorem Rel.block (h : Rel p initial m s) (ops : List Op)
    (ok : (ops.foldl Machine.advance m).valid = true) :
    Rel p initial (ops.foldl Machine.advance m) (ops.foldl Cpu.step s) := by
  induction ops generalizing m s with
  | nil => exact h
  | cons op rest ih =>
    simp only [List.foldl_cons,advance_step] at ok ⊢
    exact ih (h.step op (valid_block rest ok)) ok

abbrev Image := Label → List Op × Exit

-- The final pop is performed separately so the simulation can relate
-- the two states immediately before RET.
def beforeRet (program : Image) : Nat → Label → Cpu → Option Cpu
  | 0, _, _ => none
  | fuel + 1, l, cpu =>
    let (ops, edge) := program l
    let s := ops.foldl Cpu.step cpu
    let go := fun next => beforeRet program fuel next s
    let branch := fun (test : Flags → Bool) yes no =>
      match s.flags with
      | some f => if test f then go yes else go no
      | none => none
    match edge with
    | .je y n => branch Flags.zero y n
    | .jne y n => branch Flags.zero n y
    | .ja y n => branch Flags.belowEq n y
    | .jmp y | .fall y => go y
    | .ret => some s
    | .ud2 => none

theorem ret_valid {c : Caller} {obs : Observation} (done : returned c m = some obs) : m.valid = true := by
  unfold returned at done
  split at done <;> try contradiction
  split at done <;> try contradiction
  rename_i ok
  simp only [Bool.and_eq_true] at ok
  exact ok.2

theorem valid_entry (c : Caller) (program : Image) (fuel : Nat) (label : Label)
    (obs : Observation) (done : execute c program fuel label m = some obs) :
    ((program label).1.foldl Machine.advance m).valid = true := by
  induction fuel generalizing label m with
  | zero => contradiction
  | succ n ih =>
    rw [execute] at done
    dsimp only at done
    have next {l : Label} {x : Machine} (hx : execute c program n l x = some obs) :=
      valid_block _ (ih l hx)
    split at done <;> try contradiction
    all_goals first | exact ret_valid done | exact next done | skip
    all_goals split at done <;> try contradiction
    all_goals split at done <;> exact next done

theorem Rel.execute (h : Rel p initial m s) (c : Caller) (program : Image) (fuel : Nat)
    (label : Label) (obs : Observation) (done : execute c program fuel label m = some obs) :
    ∃ u t, returned c u = some obs ∧ Rel p initial u t ∧ beforeRet program fuel label s = some t := by
  induction fuel generalizing label m s with
  | zero => contradiction
  | succ n ih =>
    have next := h.block (program label).1 (valid_entry _ _ _ _ _ done)
    rw [execute] at done
    rw [beforeRet]
    dsimp only at done ⊢
    rw [next.flags]
    split at done <;> try contradiction
    all_goals rename_i edge; rw [edge]
    all_goals first | exact ⟨_,_,done,next,rfl⟩ | exact ih next _ done | skip
    all_goals split at done <;> try contradiction
    all_goals rename_i flag; rw [flag]
    all_goals split at done
    all_goals rename_i branch; simp only [branch]; exact ih next _ done

abbrev Registers := Reg → UInt64

def caller (p : Placement) (regs : Registers) (mem : Words) : Caller where
  regs := regs
  scratch := fun i => mem (offset p.base i)
  output := fun i => mem (offset p.dest i)
  rsp := p.ret
  returnPC := mem p.ret
  destination := p.dest

def enter (p : Placement) (regs : Registers) (mem : Words) (a n l k : UInt64) : Cpu where
  regs := fun
    | .di => p.dest
    | .si => a
    | .dx => n
    | .cx => l
    | .r8 => k
    | .sp => p.ret
    | r => regs r
  mem := mem

theorem entry (p : Placement) (regs : Registers) (mem : Words) (a n l k : UInt64) :
    Rel p mem (ArenaX86.initial (caller p regs mem) a n l k) (enter p regs mem a n l k) := by
  refine ⟨rfl,rfl,?_,?_,fun _ _ => ⟨rfl,trivial⟩,fun _ _ => ⟨rfl,rfl⟩,fun _ _ => rfl⟩
  · intro r; cases r <;> rfl
  · intro r; cases r <;> first | rfl | trivial

structure Returned where
  pc : UInt64
  cpu : Cpu

def pop (s : Cpu) : Returned :=
  ⟨s.mem (s.regs .sp),s.write .sp (offset (s.regs .sp) wordBytes)⟩

def run (bytes : List UInt8) (s : Cpu) : Option Returned := do
  let program ← decode bytes
  let t ← beforeRet program layout.length .entry s
  if t.valid then some (pop t) else none

def payload (ans : Vesper.ArenaCorrespondence.Reply) : UInt64 × UInt64 × UInt64 × UInt64 :=
  match ans with
  | none => (noneTag,0,0,0)
  | some (a,b,cost) => (someTag,a,b,cost)

def readWords (p : Placement) (mem : Words) :=
  (mem (offset p.dest 0),mem (offset p.dest wordBytes),
   mem (offset p.dest (2*wordBytes)),mem (offset p.dest (3*wordBytes)))

def preserved (regs : Registers) :=
  (regs .bx,regs .bp,regs .r12,regs .r13,regs .r14,regs .r15)

structure Contract (p : Placement) (regs : Registers) (mem : Words)
    (ans : Vesper.ArenaCorrespondence.Reply) (r : Returned) : Prop where
  pc : r.pc = mem p.ret
  rsp : r.cpu.regs .sp = offset p.ret wordBytes
  saved : preserved r.cpu.regs = preserved regs
  status : r.cpu.regs .ax = 0
  result : readWords p r.cpu.mem = payload ans
  untouched : ∀ a, Outside p a → r.cpu.mem a = mem a

theorem Rel.contract (h : Rel p initial m s) (regs : Registers) (ans : Vesper.ArenaCorrespondence.Reply)
    (done : returned (caller p regs initial) m = some (expected (caller p regs initial) ans)) :
    Contract p regs initial ans (pop s) := by
  unfold returned at done
  split at done <;> try contradiction
  rename_i i frame
  split at done <;> try contradiction
  rename_i ok
  simp only [Bool.and_eq_true,beq_iff_eq] at ok
  rw [ok.1] at frame
  have rsp : s.regs .sp = p.ret := by rw [h.reg,frame]; rfl
  have eq := Option.some.inj done
  have saved := congrArg Observation.saved eq
  have status := congrArg Observation.status eq
  have payloads := congrArg Observation.result eq
  refine ⟨?_,?_,?_,?_,?_,h.outside⟩
  · exact (congrArg s.mem rsp).trans (h.outside p.ret (ret_outside p))
  · change offset (s.regs .sp) wordBytes = _
    rw [rsp]
  · change preserved s.regs = _
    simp only [expected,caller,Prod.mk.injEq] at saved
    obtain ⟨a,b,c,d,e,f⟩ := saved
    simp only [preserved,h.reg,a,b,c,d,e,f,value]
  · change s.regs .ax = _
    change m.regs .ax = .word 0 at status
    rw [h.reg,status]; rfl
  · change readWords p s.mem = _
    rw [readWords,(h.result 0 rfl).2,(h.result wordBytes rfl).2,
      (h.result (2*wordBytes) rfl).2,(h.result (3*wordBytes) rfl).2]
    rcases ans with _ | ⟨addr,cursor,work⟩ <;>
      simp only [expected,Prod.mk.injEq] at payloads <;>
      rcases payloads with ⟨a,b,c,d⟩ <;> rw [a,b,c,d] <;> rfl

theorem flat_result (p : Placement) (regs : Registers) (mem : Words) (a n l k : UInt64) :
    ∃ r, run allocator_dynamic_x86 (enter p regs mem a n l k) = some r ∧
      Contract p regs mem (Vesper.dispatch_arena a n l k) r := by
  have done := emitted_result (caller p regs mem) a n l k
  rw [ArenaX86.run,decode_linked,Option.bind_some] at done
  obtain ⟨u,t,finish,h,steps⟩ := (entry p regs mem a n l k).execute _ _ _ _ _ done
  refine ⟨pop t,?_,h.contract regs _ finish⟩
  simp [run,decode_linked,steps,h.valid]

theorem live_return (p : Placement) (regs : Registers) (mem : Words) (a n l k : UInt64)
    (clif : Vesper.ArenaClif.Memory) (fuel : Nat) (enough : Vesper.ArenaClif.blockFuel ≤ fuel) :
    ∃ r, run allocator_dynamic_x86 (enter p regs mem a n l k) = some r ∧
      r.pc = mem p.ret ∧ r.cpu.regs .sp = offset p.ret wordBytes ∧
      preserved r.cpu.regs = preserved regs ∧
      (∀ addr, Outside p addr → r.cpu.mem addr = mem addr) ∧
      Vesper.ArenaClif.invoke Vesper.ArenaClif.emitted clif fuel a n l k =
        some (r.cpu.regs .ax, readWords p r.cpu.mem) := by
  obtain ⟨r,done,ok⟩ := flat_result p regs mem a n l k
  refine ⟨r,done,ok.pc,ok.rsp,ok.saved,ok.untouched,?_⟩
  rw [ok.status,ok.result,Vesper.ArenaClif.emitted_result _ _ _ _ _ _ enough]
  rcases Vesper.dispatch_arena a n l k with _ | ⟨_,_,_⟩ <;> rfl

theorem changed_code (bytes : List UInt8) (h : bytes ≠ allocator_dynamic_x86) (s : Cpu) :
    run bytes s = none := by
  simp [run,reject_mutation bytes h]

-- Deliberately violate the disjointness precondition. A result whose
-- first word overlaps the saved PC changes the address popped by RET.
def exampleLayout : Placement := ⟨0x1000,0x2000,by decide,by decide,by decide,by decide,by decide⟩

def overlapping (regs : Registers) (mem : Words) :=
  (enter exampleLayout regs mem 0 1 1 1).write .di exampleLayout.ret

def examplePc : UInt64 := 0x4000

local macro "overwritten_pc_depth " cmd:command : command =>
  `(command| set_option maxRecDepth 8192 in $cmd)

overwritten_pc_depth
theorem overwritten_pc :
    let result := run allocator_dynamic_x86 (overlapping (fun _ => 0) (fun _ => examplePc))
    result.map Returned.pc = some someTag ∧ result.map Returned.pc ≠ some examplePc := by
  dsimp only [run,decode_linked]
  decide

open Vesper Vesper.ArenaCorrespondence HandlerGrades

-- The caller reuses the same frame and continuation address at each
-- call. Registers and memory, including scratch contents, are threaded
-- from the actual return. The final program is interpreted only after
-- the last successful request.
def calls (p : Placement) (scope : Scope) (regs : Registers) (mem : Words) (cursor : UInt64) :
    Schedule Program → Option (Result × Registers × Words)
  | .done body =>
    let h := arena scope.limit.toNat
    some (viaPrelude h body (finish h) cursor.toNat,regs,mem)
  | .alloc a next => do
    let r ← run allocator_dynamic_x86 (enter p regs mem cursor a.bytes scope.limit a.alignment)
    if r.pc ≠ mem p.ret then none else
    let reply ← armReply (some (r.cpu.regs .ax,readWords p r.cpu.mem))
    match reply with
    | none => some (⟨(.value scope.limit.toNat,cursor.toNat),0⟩,r.cpu.regs,r.cpu.mem)
    | some (addr,state,work) =>
      let (v,rs,ws) ← calls p scope r.cpu.regs r.cpu.mem state (next addr.toNat)
      return (charge work.toNat v,rs,ws)

theorem flat_sequence (p : Placement) (scope : Scope) (regs : Registers) (mem : Words)
    (cursor : UInt64) (jobs : Schedule Program) :
    ∃ rs ws, calls p scope regs mem cursor jobs = some (runDynamic scope cursor jobs,rs,ws) ∧
      preserved rs = preserved regs ∧ ∀ a, Outside p a → ws a = mem a := by
  induction jobs generalizing regs mem cursor with
  | done body => exact ⟨regs,mem,rfl,rfl,fun _ _ => rfl⟩
  | alloc a next ih =>
    obtain ⟨r,done,ok⟩ := flat_result p regs mem cursor a.bytes scope.limit a.alignment
    simp only [calls,done,Option.bind_eq_bind,Option.bind_some,ok.pc,ne_eq,not_true_eq_false,
      ite_false,ok.status,ok.result,runDynamic]
    cases dispatch_arena cursor a.bytes scope.limit a.alignment with
    | none => exact ⟨_,_,rfl,ok.saved,ok.untouched⟩
    | some out =>
      obtain ⟨addr,state,work⟩ := out
      obtain ⟨rs,ws,steps,saved,untouched⟩ := ih addr.toNat r.cpu.regs r.cpu.mem state
      refine ⟨rs,ws,?_,saved.trans ok.saved,fun x h => (untouched x h).trans (ok.untouched x h)⟩
      simp [payload,armReply,decodeReply,someTag,steps]

theorem flat_total (p : Placement) (scope : Scope) (regs : Registers) (mem : Words)
    (cursor : UInt64) (jobs : Schedule Program) :
    ∃ rs ws bs last value,
      calls p scope regs mem cursor jobs = some (value,rs,ws) ∧
      preserved rs = preserved regs ∧ (∀ a, Outside p a → ws a = mem a) ∧
      ((∃ body, Selected scope cursor jobs bs last body ∧
          value = charge (bs.map fun b => b.work.toNat).sum
            (viaPrelude (arena scope.limit.toNat) body (finish (arena scope.limit.toNat)) last.toNat)) ∨
       (∃ denied, FirstRefusal scope cursor jobs bs last denied ∧
          value = ⟨(.value scope.limit.toNat,last.toNat),(bs.map fun b => b.work.toNat).sum⟩)) := by
  obtain ⟨rs,ws,steps,saved,outside⟩ := flat_sequence p scope regs mem cursor jobs
  let callers : List UInt64 → ArenaCorrespondence.Caller := fun _ => .x86 (caller p regs mem)
  obtain ⟨bs,last,outcome⟩ := linked_total scope callers [] cursor jobs
  refine ⟨rs,ws,bs,last,_,steps,saved,outside,?_⟩
  simpa only [linked_run,Option.some.injEq] using outcome

end VesperProofs.ArenaX86.Flat
