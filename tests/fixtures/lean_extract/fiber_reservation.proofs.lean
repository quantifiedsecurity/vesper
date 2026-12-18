namespace VesperProofs.FirstFrame.Reservation

structure Plan where
  total : Nat
  header : Nat
  deriving DecidableEq

def pages (size page : Nat) := (size + page - 1) / page

-- Rust usize operations on the two Linux 64-bit targets. The quotient
-- here denotes div_ceil, whose intermediate sum is mathematical.
def layout (size page : Nat) (fixed : Bool) : Option Plan := do
  guard (context_bytes ≤ page ∧ page % context_alignment = 0)
  let n := pages size page
  guard (stack_min_pages ≤ n)
  let usable := n * page
  guard (usable < UInt64.size)
  let header := if fixed then page else 0
  guard (usable + page < UInt64.size)
  guard (usable + page + header < UInt64.size)
  return ⟨usable + page + header,header⟩

def extract (src : List (List String)) : Option (Nat → Nat → Bool → Option Plan) := do
  let [bounds, extent, slot] := src | none
  guard (bounds == ["fn", "usable_len(size:", "usize,", "page:", "usize)", "->", "io::Result<usize>", "{",
    "if", "page", "<", "size_of::<FiberContext>()", "||",
    "!page.is_multiple_of(align_of::<FiberContext>())", "{", "return",
    "Err(io::Error::other(\"page", "incompatible", "with", "fiber", "context\"));", "}", "let",
    "pages", "=", "size.div_ceil(page);", "if", "pages", "<", "MIN_STACK_PAGES", "{", "return",
    "Err(io::Error::other(\"fiber", "stack", "must", "be", "at", "least", "four", "pages\"));",
    "}", "pages", ".checked_mul(page)", ".ok_or_else(||", "io::Error::other(\"stack", "size",
    "overflow\"))", "}", "fn", "layout(size:", "usize,", "fixed:", "bool)", "->",
    "io::Result<(usize,", "usize)>", "{", "let", "page", "=", "page_size();", "let", "usable",
    "=", "usable_len(size,", "page)?;", "let", "header", "=", "if", "fixed", "{", "page", "}",
    "else", "{", "0", "};", "let", "mapping_len", "=", "usable", ".checked_add(page)",
    ".and_then(|n|", "n.checked_add(header))", ".ok_or_else(||", "io::Error::other(\"stack",
    "mapping", "size", "overflow\"))?;", "Ok((mapping_len,", "header))", "}"])
  guard (extent == ["pub", "fn", "base(&self)", "->", "usize", "{", "self.mapping", "as", "usize", "+",
    "self.header_len", "+", "self.guard_len", "}", "pub", "fn", "top(&self)", "->", "usize",
    "{", "self.mapping", "as", "usize", "+", "self.mapping_len", "}", "pub", "fn",
    "len(&self)", "->", "usize", "{", "self.mapping_len", "-", "self.guard_len", "-",
    "self.header_len", "}"])
  guard (slot == ["pub", "fn", "context_slot(&self)", "->", "Option<*mut", "u8>", "{", "(self.header_len",
    "!=", "0).then_some(self.mapping)", "}"])
  return layout

theorem decoded : extract stack_source = some layout := by
  rfl

theorem changed_rounding :
    (extract (stack_source.map (·.erase "size.div_ceil(page);"))).isNone := by decide +kernel

theorem exact_layout (size page : Nat) (fixed : Bool) (p : Plan) :
    layout size page fixed = some p ↔
      context_bytes ≤ page ∧ page % context_alignment = 0 ∧
      stack_min_pages ≤ pages size page ∧
      p.header = (if fixed then page else 0) ∧
      p.total = pages size page * page + page + p.header ∧ p.total < UInt64.size := by
  cases p
  simp only [layout,Option.bind_eq_bind,Option.bind_eq_some_iff]
  simp [guard]
  grind

theorem rounded (size page : Nat) (pos : 0 < page) :
    size ≤ pages size page * page ∧ pages size page * page < size + page := by
  have h := Nat.div_add_mod (size + page - 1) page
  have m := Nat.mod_lt (size + page - 1) pos
  unfold pages
  rw [Nat.mul_comm]
  omega

def start (mapping page : Nat) (p : Plan) := mapping + p.header + page
def top (mapping : Nat) (p : Plan) := mapping + p.total

theorem bounds (size page mapping : Nat) (fixed : Bool) (p : Plan)
    (ok : layout size page fixed = some p)
    (aligned : page ∣ mapping) :
    start mapping page p + size ≤ top mapping p ∧
    top mapping p < start mapping page p + size + page ∧
    start mapping page p + context_bytes ≤ top mapping p ∧
    FiberSwitch.stackAlign ∣ top mapping p ∧
    context_alignment ∣ mapping := by
  obtain ⟨large, mult, count, header, total, _⟩ := (exact_layout _ _ _ _).mp ok
  have pos : 0 < page := Nat.lt_of_lt_of_le (by decide : 0 < context_bytes) large
  have round := rounded size page pos
  have room : page ≤ pages size page * page :=
    Nat.le_mul_of_pos_left page (Nat.lt_of_lt_of_le (by decide : 0 < stack_min_pages) count)
  have full := Nat.dvd_of_mod_eq_zero mult
  have hdr : page ∣ p.header := by rw [header]; split <;> simp
  have fits : page ∣ top mapping p := by
    rw [top,total]
    exact Nat.dvd_add aligned (Nat.dvd_add (Nat.dvd_add (Nat.dvd_mul_left _ _) (Nat.dvd_refl _)) hdr)
  refine ⟨?_,?_,?_,Nat.dvd_trans (by decide : FiberSwitch.stackAlign ∣ context_alignment)
    (Nat.dvd_trans full fits),Nat.dvd_trans full aligned⟩
  all_goals unfold start top; omega

-- The OS owns the address-space and access guarantees. A fixed context
-- occupies the first page. A boxed context is a separate live allocation.
structure Allocation where
  size : Nat
  page : Nat
  mapping : Nat
  fixed : Bool
  plan : Plan
  context : Nat
  allocated : layout size page fixed = some plan
  pageAligned : page ∣ mapping
  mapped : top mapping plan < UInt64.size
  origin : if fixed then context = mapping else
    context_alignment ∣ context ∧ context + context_bytes < UInt64.size ∧
    (context + context_bytes ≤ mapping ∨ top mapping plan ≤ context)

def Allocation.low (a : Allocation) := start a.mapping a.page a.plan
def Allocation.high (a : Allocation) := top a.mapping a.plan
def Allocation.slot (a : Allocation) := a.context + scheduler_offset
def Allocation.signal (a : Allocation) := a.context + resume_offset

theorem separated (a : Allocation) :
    context_alignment ∣ a.context ∧ a.context + context_bytes < UInt64.size ∧
    (a.context + context_bytes ≤ a.low ∨ a.high ≤ a.context) := by
  have src := a.origin
  have fits : a.high < UInt64.size := a.mapped
  have bound := bounds _ _ _ _ _ a.allocated a.pageAligned
  obtain ⟨large, _, _, header, _⟩ := (exact_layout _ _ _ _).mp a.allocated
  unfold Allocation.low Allocation.high at *
  unfold start at *
  split at src
  · rw [src]
    exact ⟨bound.2.2.2.2,by omega,Or.inl (by omega)⟩
  · exact ⟨src.1,src.2.1,by omega⟩

theorem window (a : Allocation) :
    a.low + FiberSwitch.frameBytes ≤ a.high ∧ a.low + SysV.bytes ≤ a.high ∧
    a.high % FiberSwitch.stackAlign = 0 ∧ a.high < UInt64.size ∧
    a.slot % FiberSwitch.wordBytes = 0 ∧ a.slot + FiberSwitch.wordBytes ≤ UInt64.size ∧
    (a.slot + FiberSwitch.wordBytes ≤ a.low ∨ a.high ≤ a.slot) ∧
    a.slot + FiberSwitch.wordBytes ≤ a.signal ∧ a.signal < UInt64.size := by
  obtain ⟨_,_,room,aligned,_⟩ := bounds _ _ _ _ _ a.allocated a.pageAligned
  obtain ⟨ctx,lim,apart⟩ := separated a
  have slotAlignment := Nat.dvd_add
    (Nat.dvd_trans (by decide : FiberSwitch.wordBytes ∣ context_alignment) ctx)
    (by decide : FiberSwitch.wordBytes ∣ scheduler_offset)
  have arm : FiberSwitch.frameBytes ≤ context_bytes := by decide
  have sysv : SysV.bytes ≤ context_bytes := by decide
  have noAlias : scheduler_offset + FiberSwitch.wordBytes ≤ resume_offset := by decide
  have inside : resume_offset < context_bytes := by decide
  change a.low + context_bytes ≤ a.high at room
  refine ⟨by omega,by omega,Nat.mod_eq_zero_of_dvd aligned,a.mapped,
    Nat.mod_eq_zero_of_dvd slotAlignment,?_,?_,?_,?_⟩
  all_goals simp only [Allocation.slot, Allocation.signal]
  all_goals omega

-- The running scheduler frame is disjoint from both live allocations.
def Fresh (a : Allocation) (lo hi : Nat) : Prop :=
  (hi ≤ a.mapping ∨ a.high ≤ lo) ∧ (hi ≤ a.context ∨ a.context + context_bytes ≤ lo)

theorem split (a : Allocation) (lo hi : Nat) (fresh : Fresh a lo hi) :
    (hi ≤ a.low ∨ a.high ≤ lo) ∧
    (hi ≤ a.slot ∨ a.slot + FiberSwitch.wordBytes ≤ lo) := by
  have inside : scheduler_offset + FiberSwitch.wordBytes ≤ context_bytes := by decide
  unfold Fresh at fresh
  unfold Allocation.low start Allocation.slot
  omega

section
open FiberSwitch

theorem armPlacement (a : Allocation) (s : CPU) (slot : (s.x 0).toNat = a.slot)
    (room : frameBytes ≤ s.sp.toNat) (aligned : s.sp.toNat % stackAlign = 0)
    (fresh : Fresh a (savedSp s).toNat s.sp.toNat) :
    Arm.Placement s (UInt64.ofNat a.high) := by
  obtain ⟨enough,_,align,fits,word,within,apart,_⟩ := window a
  obtain ⟨stacks, separate⟩ := split a _ _ fresh
  have hi := UInt64.toNat_ofNat_of_lt' fits
  refine ⟨room,aligned,?_,?_,?_,?_,?_,?_,?_⟩
  all_goals simp only [hi,slot]
  all_goals omega

theorem armEntry (a : Allocation) (s : CPU) (args : Args)
    (slot : (s.x 0).toNat = a.slot) (signal : (s.x 2).toNat = a.signal)
    (context : args.context.toNat = a.context)
    (room : frameBytes ≤ s.sp.toNat) (aligned : s.sp.toNat % stackAlign = 0)
    (fresh : Fresh a (savedSp s).toNat s.sp.toNat)
    (fits : args.start.toNat + start_code.length * Arm.instructionBytes ≤ UInt64.size) :
    ∃ pack other slots out call, extract stack_source = some pack ∧
      pack a.size a.page a.fixed = some a.plan ∧
      decode initial_stack_words = some (other,slots) ∧
      execute switch_code (Arm.install s (UInt64.ofNat a.high) args slots) = some out ∧
      Arm.invoke start_code out = some call ∧ call.pc = args.entry ∧
      (call.x 0).toNat = a.context ∧ (call.x 1).toNat = a.signal ∧
      call.sp.toNat = a.high ∧ (call.x 30).toNat = args.start.toNat + Arm.returnOffset := by
  obtain ⟨other,slots,out,call,dec,ran,started,pc,ctx,arg,sp,_,ret,_⟩ :=
    Arm.enter _ _ _ (armPlacement a s slot room aligned fresh) fits
  exact ⟨layout,other,slots,out,call,decoded,a.allocated,dec,ran,started,pc,
    by rw [ctx,context],by rw [arg,signal],by rw [sp]; exact UInt64.toNat_ofNat_of_lt' a.mapped,ret⟩
end

section
open FiberSwitchX86

structure Caller (a : Allocation) (p : Platform) (s : Machine) (base : Nat) (args : Args) : Prop where
  slot : s.rdi = a.slot
  signal : s.rdx.toNat = a.signal
  context : args.context.toNat = a.context
  entry : s.rsp = base + retOffset
  aligned : base % stackAlign = 0
  oldFits : base + frameBytes < addressLimit
  fresh : Fresh a base (base + frameBytes)
  writeStack : ∀ k, base ≤ k → k < base + retOffset → p.writable k
  writeContext : ∀ k, a.context ≤ k → k < a.context + context_bytes → p.writable k
  stack : ∀ k, a.low ≤ k → k < a.high → p.readable k ∧ p.writable k
  sourceReturn : p.executable (s.mem s.rsp).word
  start : p.executable args.start
  sourceFP : p.legalFP s.saved.mxcsr s.saved.control
  defaultFP : p.legalFP (splitWord args.fp).low (splitWord args.fp).middle

theorem sysvPlacement (a : Allocation) (p : Platform) (s : Machine) (base : Nat) (args : Args)
    (h : Caller a p s base args) : SysV.Placement p s base a.high args := by
  obtain ⟨_,enough,align,fits,word,within,apart,_⟩ := window a
  obtain ⟨stacks, separate⟩ := split a _ _ h.fresh
  have inside : scheduler_offset + wordBytes ≤ context_bytes := by decide
  change a.slot + wordBytes ≤ addressLimit at within
  change a.slot + wordBytes ≤ a.low ∨ a.high ≤ a.slot at apart
  change base + frameBytes ≤ a.slot ∨ a.slot + wordBytes ≤ base at separate
  refine ⟨h.entry,h.aligned,by rw [h.slot]; exact word,h.oldFits,by rw [h.slot]; exact within,
    by omega,fits,align,?_,?_,?_,h.writeStack,?_,?_,h.sourceReturn,h.start,h.sourceFP,h.defaultFP⟩
  · unfold disjoint
    omega
  · rw [h.slot]
    exact separate
  · rw [h.slot]
    unfold disjoint
    omega
  · rw [h.slot]
    unfold Allocation.slot
    intro k lo hi
    exact h.writeContext k (by omega) (by omega)
  · intro k lo hi
    exact (h.stack k (by omega) hi).1

theorem sysvEntry (a : Allocation) (p : Platform) (s : Machine) (base : Nat) (args : Args)
    (h : Caller a p s base args) (entry : p.executable args.entry)
    (fits : args.start.toNat + start_x86_code.length ≤ addressLimit) :
    ∃ pack slots other out call, extract stack_source = some pack ∧
      pack a.size a.page a.fixed = some a.plan ∧
      decode initial_stack_words = some (slots,other) ∧
      execute switch_x86_code (SysV.install s a.high args slots) = some out ∧
      SysV.invoke start_x86_code out = some call ∧ call.target = args.entry ∧
      call.context.toNat = a.context ∧ call.argument.toNat = a.signal ∧
      a.low ≤ call.sp ∧ (call.sp + wordBytes) % stackAlign = 0 ∧
      (call.memory call.sp).word.toNat = args.start.toNat + SysV.returnOffset := by
  have enough := (window a).2.1
  obtain ⟨slots,other,out,call,dec,ran,started,target,_,ctx,arg,sp,aligned,_,ret,_⟩ :=
    SysV.enter _ _ _ _ _ (sysvPlacement a p s base args h)
      (fun k lo hi => (h.stack k (by omega) hi).2) entry fits
  refine ⟨layout,slots,other,out,call,decoded,a.allocated,dec,ran,started,target,
    by rw [ctx,h.context],by rw [arg,h.signal],?_,aligned,ret⟩
  obtain ⟨slots',other',out',dec',ran',_,after,_⟩ :=
    SysV.launch _ _ _ _ _ (sysvPlacement a p s base args h)
  rw [dec] at dec'
  cases dec'
  rw [ran] at ran'
  cases ran'
  rw [SysV.size_eq] at enough
  have : wordBytes ≤ frameBytes := by decide
  omega
end

end VesperProofs.FirstFrame.Reservation
