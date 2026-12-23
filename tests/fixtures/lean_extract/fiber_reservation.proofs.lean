namespace VesperProofs.FirstFrame.Reservation

/-! The reservation a fiber's stack takes, read from `stack_plan` and
`reserve_stack` of @vesper/fiber-abi and from `guard_bytes`, `reserve` and the
two helpers that pair a call's answer with its error code, `address_outcome` and
`int_outcome`, of @vesper/fiber-stack on Linux and macOS. From low to high it
holds the context's page, a guard page and the stack; the context is at the
start of the mapping. -/

structure Plan where
  total : Nat
  len : Nat
  deriving DecidableEq

def pages (size page : Nat) := (size + page - 1) / page

-- The `u64` arithmetic of the source is exact under its guards, which
-- `masked_rounds` and `exact_layout` show.
def layout (size page : Nat) : Option Plan := do
  guard (context_bytes ≤ page ∧ page ≤ max_bytes ∧ page &&& (page - 1) = 0)
  let bytes := if size = 0 then default_stack_bytes else size
  guard (bytes ≤ max_bytes)
  let len := pages bytes page * page
  guard (stack_min_pages * page ≤ len)
  return ⟨page + page + len, len⟩

def extract (src : List (List String)) : Option (Nat → Nat → Option Plan) := do
  let [plan, reserveStack, guardBytes, reserve, addressOutcome, intOutcome] := src | none
  guard (plan ==
    ["fn", "stack_plan(stack_bytes:", "u64,", "page:", "u64)", "->", "Result[Stack,", "u64]",
     "{", "if", "page", "<", "CONTEXT_BYTES", "||", "page", ">", "MAX_BYTES", "||", "(page", "&",
     "(page", "-%", "1))", "!=", "0", "{", "return", "Result::Err(ERROR_TOO_BIG);", "}", "let",
     "bytes", "=", "if", "stack_bytes", "==", "0", "{", "DEFAULT_STACK_BYTES", "}", "else", "{",
     "stack_bytes", "};", "if", "bytes", ">", "MAX_BYTES", "{", "return",
     "Result::Err(ERROR_TOO_BIG);", "}", "let", "len", "=", "(bytes", "+%", "page", "-%", "1)",
     "&", "(0", "-%", "page);", "if", "len", "<", "MIN_STACK_PAGES", "*%", "page", "{", "return",
     "Result::Err(ERROR_STACK_TOO_SMALL);", "}", "Result::Ok(Stack", "{", "map:", "0,",
     "map_len:", "page", "+%", "guard_bytes(page)", "+%", "len,", "base:", "0,", "len", "})"])
  guard (reserveStack ==
    ["fn", "reserve_stack(plan:", "Stack,", "at:", "u64,", "page:", "u64)", "->",
     "Result[Stack,", "u64]", "eff", "[Ffi[FiberSys]]", "{", "let", "(map,", "outcome)", "=",
     "reserve(at,", "plan.map_len,", "page,", "plan.len);", "if", "outcome", "!=", "RESERVED",
     "{", "let", "error", "=", "if", "outcome", "==", "ADDRESS_IN_USE", "{", "ERROR_BASE_IN_USE",
     "}", "else", "{", "ERROR_OUT_OF_MEMORY", "};", "return", "Result::Err(error);", "}", "let",
     "base", "=", "map", "+%", "plan.map_len", "-%", "plan.len;", "Result::Ok(Stack", "{",
     "map,", "map_len:", "plan.map_len,", "base,", "len:", "plan.len", "})"])
  guard (guardBytes ==
    ["pub", "fn", "guard_bytes(page:", "u64)", "->", "u64", "{", "page"])
  guard (reserve ==
    ["pub", "fn", "reserve(at:", "u64,", "map_len:", "u64,", "page:", "u64,", "len:", "u64)",
     "->", "(u64,", "u64)", "eff", "[Ffi[FiberSys]]", "{", "let", "exact", "=", "if", "at", "==",
     "0", "{", "0i32", "}", "else", "{", "MAP_EXACT_FLAG", "};", "let", "(map,", "errno)", "=",
     "address_outcome(mmap(", "at,", "map_len,", "PROT_NONE,", "MAP_STACK_FLAGS", "|", "exact,",
     "NO_FD,", "0,", "));", "if", "map", "==", "MAP_FAILED", "{", "let", "failure", "=", "if",
     "widen_u64(errno)", "==", "EEXIST", "{", "ADDRESS_IN_USE", "}", "else", "{", "NO_MEMORY",
     "};", "return", "(0,", "failure);", "}", "if", "at", "!=", "0", "&&", "map", "!=", "at", "{",
     "release(map,", "map_len);", "return", "(0,", "ADDRESS_IN_USE);", "}", "let",
     "(context_page,", "_)", "=", "int_outcome(mprotect(map,", "page,", "PROT_READ_WRITE));",
     "let", "(usable,", "_)", "=", "int_outcome(mprotect(map", "+%", "map_len", "-%", "len,",
     "len,", "PROT_READ_WRITE));", "if", "context_page", "!=", "0", "||", "usable", "!=", "0",
     "{", "release(map,", "map_len);", "return", "(0,", "NO_MEMORY);", "}", "(map,", "RESERVED)"])
  guard (addressOutcome ==
    ["fn", "address_outcome(outcome:", "Result[u64,", "OsError])", "->", "(u64,", "u32)", "{",
     "match", "outcome", "{", "Result::Ok(value)", "=>", "(value,", "0),", "Result::Err(failure)",
     "=>", "(MAP_FAILED,", "wrapping_u32(widen_i64(failure.code))),", "}"])
  guard (intOutcome ==
    ["fn", "int_outcome(outcome:", "Result[i32,", "OsError])", "->", "(i32,", "u32)", "{",
     "match", "outcome", "{", "Result::Ok(value)", "=>", "(value,", "0),", "Result::Err(failure)",
     "=>", "(-1,", "wrapping_u32(widen_i64(failure.code))),", "}"])
  return layout

theorem decoded : extract stack_source = some layout := by
  rfl

theorem changed_rounding :
    (extract (stack_source.map (·.erase "(0"))).isNone := by decide +kernel

theorem exact_layout (size page : Nat) (p : Plan) :
    layout size page = some p ↔
      context_bytes ≤ page ∧ page ≤ max_bytes ∧ page &&& (page - 1) = 0 ∧
      (if size = 0 then default_stack_bytes else size) ≤ max_bytes ∧
      stack_min_pages * page ≤ pages (if size = 0 then default_stack_bytes else size) page * page ∧
      p.len = pages (if size = 0 then default_stack_bytes else size) page * page ∧
      p.total = page + page + p.len := by
  cases p
  simp only [layout, Option.bind_eq_bind, Option.bind_eq_some_iff]
  simp [guard]
  grind

-- A page that passes the guard is a power of two, at least a context long.
theorem page_power (page : Nat) (large : context_bytes ≤ page)
    (mask : page &&& (page - 1) = 0) : ∃ k, page = 2 ^ k ∧ 8 ≤ k := by
  have nonzero : page ≠ 0 := Nat.ne_of_gt (Nat.lt_of_lt_of_le (by decide : 0 < context_bytes) large)
  obtain ⟨k, rfl⟩ := (Nat.and_sub_one_eq_zero_iff_isPowerOfTwo nonzero).mp mask
  refine ⟨k, rfl, ?_⟩
  have small : ¬ k < 8 := by
    intro lt
    have : 2 ^ k ≤ 2 ^ 7 := Nat.pow_le_pow_right (by decide) (by omega)
    have : context_bytes ≤ 2 ^ 7 := Nat.le_trans large this
    exact absurd this (by decide)
  omega

theorem and_high_mask (x k : Nat) (small : x < 2 ^ 64) (le : k ≤ 64) :
    x &&& (2 ^ 64 - 2 ^ k) = x / 2 ^ k * 2 ^ k := by
  have shape : 2 ^ 64 - 2 ^ k = (2 ^ (64 - k) - 1) * 2 ^ k := by
    rw [Nat.sub_mul, Nat.one_mul, ← Nat.pow_add, Nat.sub_add_cancel le]
  apply Nat.eq_of_testBit_eq
  intro i
  rw [shape, Nat.testBit_and, Nat.testBit_mul_two_pow, Nat.testBit_mul_two_pow,
    Nat.testBit_two_pow_sub_one, Nat.testBit_div_two_pow]
  by_cases low : k ≤ i
  · have back : i - k + k = i := Nat.sub_add_cancel low
    by_cases high : i < 64
    · have : i - k < 64 - k := by omega
      simp [low, this, back]
    · have zero : x.testBit i = false :=
        Nat.testBit_lt_two_pow (Nat.lt_of_lt_of_le small (Nat.pow_le_pow_right (by decide) (by omega)))
      simp [low, back, zero]
  · simp [low]

-- Masking with the negated page rounds up to whole pages.
theorem masked_rounds (bytes page : UInt64) (p : Plan)
    (ok : layout bytes.toNat page.toNat = some p) (nonzero : bytes ≠ 0) :
    ((bytes + page - 1) &&& (0 - page)).toNat = p.len := by
  obtain ⟨large, bound, mask, within, _, len, _⟩ := (exact_layout _ _ _).mp ok
  have given : bytes.toNat ≠ 0 := fun h => nonzero (UInt64.toNat_inj.mp h)
  rw [ite_eq_right given] at within len
  obtain ⟨k, power, atLeast⟩ := page_power _ large mask
  have top : max_bytes = 2 ^ 48 := by decide
  rw [top] at within bound
  have pos : 0 < page.toNat := Nat.lt_of_lt_of_le (by decide : 0 < context_bytes) large
  have sum : (bytes + page - 1).toNat = bytes.toNat + page.toNat - 1 := by
    have add : (bytes + page).toNat = bytes.toNat + page.toNat := by
      rw [UInt64.toNat_add, Nat.mod_eq_of_lt (by omega)]
    rw [UInt64.toNat_sub_of_le, add]
    · rfl
    · rw [UInt64.le_iff_toNat_le, add]
      exact Nat.le_trans pos (Nat.le_add_left _ _)
  have negated : (0 - page).toNat = 2 ^ 64 - 2 ^ k := by
    rw [UInt64.toNat_sub, ← power]
    change (2 ^ 64 - page.toNat + 0) % 2 ^ 64 = 2 ^ 64 - page.toNat
    rw [Nat.add_zero, Nat.mod_eq_of_lt (by omega)]
  have small : k ≤ 64 := by
    have : 2 ^ k ≤ 2 ^ 64 := by rw [← power]; omega
    exact (Nat.pow_le_pow_iff_right (by decide)).mp this
  rw [UInt64.toNat_and, sum, negated, and_high_mask _ _ (by omega) small, len, pages, power]

theorem rounded (size page : Nat) (pos : 0 < page) :
    size ≤ pages size page * page ∧ pages size page * page < size + page := by
  have h := Nat.div_add_mod (size + page - 1) page
  have m := Nat.mod_lt (size + page - 1) pos
  unfold pages
  rw [Nat.mul_comm]
  omega

def top (mapping : Nat) (p : Plan) := mapping + p.total
def start (mapping : Nat) (p : Plan) := top mapping p - p.len
def stackBytes (size : Nat) := if size = 0 then default_stack_bytes else size

-- A cache line, which a page starts on.
def context_alignment : Nat := 64

theorem line_of_page (page : Nat) (large : context_bytes ≤ page)
    (mask : page &&& (page - 1) = 0) : context_alignment ∣ page := by
  obtain ⟨k, rfl, atLeast⟩ := page_power page large mask
  exact Nat.pow_dvd_pow 2 (by omega : 6 ≤ k)

theorem bounds (size page mapping : Nat) (p : Plan)
    (ok : layout size page = some p)
    (aligned : page ∣ mapping) :
    start mapping p + stackBytes size ≤ top mapping p ∧
    top mapping p < start mapping p + stackBytes size + page ∧
    start mapping p + context_bytes ≤ top mapping p ∧
    FiberSwitch.stackAlign ∣ top mapping p ∧
    context_alignment ∣ mapping ∧
    mapping + page + page = start mapping p := by
  obtain ⟨large, _, mask, _, count, len, total⟩ := (exact_layout _ _ _).mp ok
  have pos : 0 < page := Nat.lt_of_lt_of_le (by decide : 0 < context_bytes) large
  have round := rounded (stackBytes size) page pos
  have room : page ≤ stack_min_pages * page :=
    Nat.le_mul_of_pos_left page (by decide : 0 < stack_min_pages)
  have line := line_of_page page large mask
  change _ ≤ pages (stackBytes size) page * page at count
  change p.len = pages (stackBytes size) page * page at len
  have fits : page ∣ top mapping p := by
    rw [top, total, len]
    exact Nat.dvd_add aligned (Nat.dvd_add (Nat.dvd_add (Nat.dvd_refl _) (Nat.dvd_refl _))
      (Nat.dvd_mul_left _ _))
  refine ⟨?_,?_,?_,Nat.dvd_trans (by decide : FiberSwitch.stackAlign ∣ context_alignment)
    (Nat.dvd_trans line fits),Nat.dvd_trans line aligned,?_⟩
  all_goals unfold start top; omega

-- The OS owns the address-space and access guarantees. The context is at
-- the start of the mapping.
structure Allocation where
  size : Nat
  page : Nat
  mapping : Nat
  plan : Plan
  allocated : layout size page = some plan
  pageAligned : page ∣ mapping
  mapped : top mapping plan < UInt64.size

def Allocation.context (a : Allocation) := a.mapping
def Allocation.low (a : Allocation) := start a.mapping a.plan
def Allocation.high (a : Allocation) := top a.mapping a.plan
def Allocation.slot (a : Allocation) := a.context + scheduler_offset
def Allocation.signal (a : Allocation) := a.context + resume_offset

theorem separated (a : Allocation) :
    context_alignment ∣ a.context ∧ a.context + context_bytes < UInt64.size ∧
    (a.context + context_bytes ≤ a.low ∨ a.high ≤ a.context) := by
  have fits : a.high < UInt64.size := a.mapped
  have bound := bounds _ _ _ _ a.allocated a.pageAligned
  obtain ⟨large, _⟩ := (exact_layout _ _ _).mp a.allocated
  unfold Allocation.low Allocation.high Allocation.context at *
  refine ⟨bound.2.2.2.2.1, by omega, Or.inl (by omega)⟩

theorem window (a : Allocation) :
    a.low + FiberSwitch.frameBytes ≤ a.high ∧ a.low + SysV.bytes ≤ a.high ∧
    a.high % FiberSwitch.stackAlign = 0 ∧ a.high < UInt64.size ∧
    a.slot % FiberSwitch.wordBytes = 0 ∧ a.slot + FiberSwitch.wordBytes ≤ UInt64.size ∧
    (a.slot + FiberSwitch.wordBytes ≤ a.low ∨ a.high ≤ a.slot) ∧
    a.slot + FiberSwitch.wordBytes ≤ a.signal ∧ a.signal < UInt64.size := by
  obtain ⟨_,_,room,aligned,_,_⟩ := bounds _ _ _ _ a.allocated a.pageAligned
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

-- The running scheduler frame is disjoint from both live areas.
def Fresh (a : Allocation) (lo hi : Nat) : Prop :=
  (hi ≤ a.mapping ∨ a.high ≤ lo) ∧ (hi ≤ a.context ∨ a.context + context_bytes ≤ lo)

theorem split (a : Allocation) (lo hi : Nat) (fresh : Fresh a lo hi) :
    (hi ≤ a.low ∨ a.high ≤ lo) ∧
    (hi ≤ a.slot ∨ a.slot + FiberSwitch.wordBytes ≤ lo) := by
  have inside : scheduler_offset + FiberSwitch.wordBytes ≤ context_bytes := by decide
  have below : a.mapping ≤ a.low := by
    have := (bounds _ _ _ _ a.allocated a.pageAligned).2.2.2.2.2
    unfold Allocation.low
    omega
  unfold Fresh at fresh
  unfold Allocation.slot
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
    ∃ pack slots out call, extract stack_source = some pack ∧
      pack a.size a.page = some a.plan ∧
      decodeArm first_frame_code = some (slots,start_code) ∧
      execute switch_code (Arm.install s (UInt64.ofNat a.high) args slots) = some out ∧
      Arm.invoke start_code out = some call ∧ call.pc = args.entry ∧
      (call.x 0).toNat = a.context ∧ (call.x 1).toNat = a.signal ∧
      call.sp.toNat = a.high ∧ (call.x 30).toNat = args.start.toNat + Arm.returnOffset := by
  obtain ⟨slots,out,call,dec,ran,started,pc,ctx,arg,sp,_,ret,_⟩ :=
    Arm.enter _ _ _ (armPlacement a s slot room aligned fresh) fits
  exact ⟨layout,slots,out,call,decoded,a.allocated,dec,ran,started,pc,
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
  defaultFP : p.legalFP (splitWord fpWord).low (splitWord fpWord).middle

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
    ∃ pack slots out call, extract stack_source = some pack ∧
      pack a.size a.page = some a.plan ∧
      decodeSysv first_frame_x86_code = some (slots,start_x86_code) ∧
      execute switch_x86_code (SysV.install s a.high args slots) = some out ∧
      SysV.invoke start_x86_code out = some call ∧ call.target = args.entry ∧
      call.context.toNat = a.context ∧ call.argument.toNat = a.signal ∧
      a.low ≤ call.sp ∧ (call.sp + wordBytes) % stackAlign = 0 ∧
      (call.memory call.sp).word.toNat = args.start.toNat + SysV.returnOffset := by
  have enough := (window a).2.1
  obtain ⟨slots,out,call,dec,ran,started,target,_,ctx,arg,sp,aligned,_,ret,_⟩ :=
    SysV.enter _ _ _ _ _ (sysvPlacement a p s base args h)
      (fun k lo hi => (h.stack k (by omega) hi).2) entry fits
  refine ⟨layout,slots,out,call,decoded,a.allocated,dec,ran,started,target,
    by rw [ctx,h.context],by rw [arg,h.signal],?_,aligned,ret⟩
  obtain ⟨slots',out',dec',ran',_,after,_⟩ :=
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
