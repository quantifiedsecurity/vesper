namespace VesperProofs.FirstFrame.Reservation.Startup

-- Decode the non-Windows constructor and the path from start to the switch.
-- Preserve the actual field choices, so exchanging the two SP fields
-- has observable semantics even though both are represented by u64.
inductive Pointer where
  | saved | scheduler
  deriving DecidableEq

structure Program where
  init : Pointer
  destination : Pointer
  source : Pointer
  back : Pointer
  deriving DecidableEq

def read (blocks : List (List String)) : Option Program := do
  let [["fn", "next_generation(generation:", "u64)", "->", "Option<u64>", "{",
    "generation.checked_add(1)", "}"], make, launch, finish] := blocks | none
  let "pub" :: "unsafe" :: "fn" :: "new(" :: "entry:" :: "EntryFn," :: "arg:" :: "u64," ::
    "evidence:" :: "Rc<EvidenceVector>," :: "code:" :: "Rc<dyn" :: "Any>," :: "config:" ::
    "FiberConfig," :: ")" :: "->" :: "io::Result<Self>" :: "{" :: "let" :: "fiber_id" :: "=" ::
    "allocate_fiber_id(&NEXT_FIBER)?;" :: "let" :: "stack" :: "=" ::
    "stack_slab::Lease::new(config.stack_size," :: "config.fixed_stack_base)?;" :: "let" ::
    "data" :: "=" :: "DataFrame::new(config.data_bytes);" :: "let" :: "context" :: "=" ::
    "FiberContext" :: "{" :: "magic:" :: "CONTEXT_MAGIC," :: "abi_version:" ::
    "ABI_VERSION," :: "state:" :: "FiberState::Created" :: "as" :: "u32," :: "flags:" ::
    "FLAG_STACK_PINNED" :: "|" :: "FLAG_FP_ENV_SAVED," :: "generation:" :: "0," ::
    "fiber_id," :: "saved_sp:" :: "0," :: "scheduler_sp:" :: "0," :: "evidence:" ::
    "evidence.header()," :: "data_base:" :: "data.base()," :: "data_len:" :: "data.len()" ::
    "as" :: "u64," :: "park:" :: "ParkRequest::default()," :: "resume:" ::
    "ResumeSignal::default()," :: "entry:" :: "entry" :: "as" :: "*const" :: "()" :: "as" ::
    "u64," :: "entry_arg:" :: "arg," :: "exit_status:" :: "0," :: "result:" :: "0," ::
    "stack_base:" :: "stack.base()" :: "as" :: "u64," :: "stack_len:" :: "stack.len()" ::
    "as" :: "u64," :: "};" :: "let" :: "ctx_in_stack" :: "=" ::
    "stack.context_slot().is_some();" :: "let" :: "ctx" :: "=" :: "match" ::
    "stack.context_slot()" :: "{" :: "Some(slot)" :: "=>" :: "{" :: "let" :: "slot" :: "=" ::
    "slot.cast::<FiberContext>();" :: "unsafe" :: "{" :: "slot.write(context)" :: "};" ::
    "NonNull::new(slot).unwrap()" :: "}" :: "None" :: "=>" ::
    "NonNull::new(Box::into_raw(Box::new(context))).unwrap()," :: "};" ::
    "#[cfg(not(windows))]" :: "let" :: "sp" :: "=" :: "unsafe" :: "{" ::
    "initial_stack(stack.top()" :: "as" :: "u64," :: "ctx.as_ptr()," :: "fiber_main)" ::
    "};" :: "#[cfg(windows)]" :: "let" :: "sp" :: "=" :: "unsafe" :: "{" :: "initial_stack(" ::
    "stack.top()" :: "as" :: "u64," :: "ctx.as_ptr()," :: "fiber_main," ::
    "stack.teb_limits()," :: ")" :: "};" :: "unsafe" :: "{" :: init :: "=" :: "sp" :: "};" ::
    "Ok(Self" :: "{" :: "ctx," :: "stack," :: "data," :: "evidence," :: "code," :: "parks:" ::
    "0," :: "cancel_on_drop:" :: "true," :: "ctx_in_stack," :: "capture_scheduler:" ::
    "false," :: "scheduler_image:" :: "None," :: "})" :: "}" :: [] := make | none
  let "pub" :: "fn" :: "start(mut" :: "self)" :: "->" :: "Outcome" :: "{" ::
    "debug_assert_eq!(self.state()," :: "FiberState::Created);" :: "self.run(None);" ::
    "Box::new(self).into_outcome()" :: "}" :: "fn" :: "run(&mut" :: "self," :: "signal:" ::
    "Option<ResumeSignal>)" :: "{" :: "let" :: "c" :: "=" :: "self.ctx.as_ptr();" :: "let" ::
    "capture" :: "=" :: "crate::unwind::capture::begin(self.capture_scheduler," ::
    "self.stack.top()" :: "as" :: "u64);" :: "unsafe" :: "{" :: "let" :: "mut" :: "signal" ::
    "=" :: "signal.unwrap_or_default();" :: "signal.data_base" :: "=" :: "self.data.base();" ::
    "(*c).resume" :: "=" :: "signal;" :: "(*c).data_base" :: "=" :: "self.data.base();" ::
    "(*c).data_len" :: "=" :: "self.data.len()" :: "as" :: "u64;" :: "(*c).state" :: "=" ::
    "FiberState::Running" :: "as" :: "u32;" :: "(*c).generation" :: "=" ::
    "next_generation((*c).generation)" :: ".expect(\"created" :: "or" :: "parked" ::
    "generation" :: "must" :: "have" :: "a" :: "successor\");" :: "vesper_fiber_switch(" ::
    "&raw" :: "mut" :: dst :: src :: "&raw" :: "const" :: "(*c).resume" :: "as" :: "u64," ::
    ");" :: "}" :: [] := launch | none
  let "unsafe" :: "extern" :: "\"C\"" :: "fn" :: "fiber_main(ctx:" :: "*mut" ::
    "FiberContext," :: "_arg:" :: "u64)" :: "->" :: "!" :: "{" :: "unsafe" :: "{" :: "let" ::
    "entry:" :: "EntryFn" :: "=" :: "std::mem::transmute::<u64," ::
    "EntryFn>((*ctx).entry);" :: "let" :: "status" :: "=" :: "entry(ctx," ::
    "(*ctx).entry_arg);" :: "(*ctx).exit_status" :: "=" :: "status;" :: "(*ctx).state" ::
    "=" :: "FiberState::Exited" :: "as" :: "u32;" :: "let" :: "mut" :: "discarded" :: "=" ::
    "0u64;" :: "vesper_fiber_switch(&mut" :: "discarded," :: back :: "0);" :: "}" ::
    "std::process::abort()" :: "}" :: [] := finish | none
  let i ← match init with
    | "(*ctx.as_ptr()).saved_sp" => some Pointer.saved
    | "(*ctx.as_ptr()).scheduler_sp" => some Pointer.scheduler
    | _ => none
  let d ← match dst with
    | "(*c).scheduler_sp," => some Pointer.scheduler
    | "(*c).saved_sp," => some Pointer.saved
    | _ => none
  let s ← match src with
    | "(*c).scheduler_sp," => some Pointer.scheduler
    | "(*c).saved_sp," => some Pointer.saved
    | _ => none
  let b ← match back with
    | "(*ctx).scheduler_sp," => some Pointer.scheduler
    | "(*ctx).saved_sp," => some Pointer.saved
    | _ => none
  return ⟨i,d,s,b⟩

def actual : Program := ⟨.saved,.scheduler,.saved,.scheduler⟩

theorem read_actual : read startup_source = some actual := by decide +kernel

def Pointer.offset : Pointer → Nat
  | .saved => saved_offset
  | .scheduler => scheduler_offset

structure Registers where
  dst : Nat
  src : Nat
  arg : Nat
  deriving DecidableEq

-- Both slots start at zero. Creation writes the result of initial_stack;
-- the first switch saves the caller SP through the destination pointer.
def Program.first (p : Program) (a : Allocation) (sp : Nat) : Registers :=
  ⟨a.context + p.destination.offset, if p.source = p.init then sp else 0, a.signal⟩

def Program.returnTo (p : Program) (sp old : Nat) : Nat :=
  if p.back = p.destination then old else if p.back = p.init then sp else 0

theorem first_switch (p : Program) (h : read startup_source = some p)
    (a : Allocation) (sp old : Nat) :
    p.first a sp = ⟨a.slot,sp,a.signal⟩ ∧ p.returnTo sp old = old ∧
    a.context + p.init.offset + FiberSwitch.wordBytes ≤ a.slot ∧
    a.slot + FiberSwitch.wordBytes ≤ a.signal ∧ a.signal < UInt64.size := by
  rw [read_actual] at h
  cases h
  obtain ⟨_,_,_,_,_,_,_,sep,bound⟩ := window a
  refine ⟨rfl,rfl,?_,sep,bound⟩
  change a.context + saved_offset + FiberSwitch.wordBytes ≤ a.context + scheduler_offset
  rw [Nat.add_assoc]
  exact Nat.add_le_add_left (by decide) _

theorem wrong_restore (a : Allocation) (sp : Nat) (live : 0 < sp) :
    ({actual with source := .scheduler} : Program).first a sp ≠ actual.first a sp := by
  intro eq
  have := congrArg Registers.src eq
  change 0 = sp at this
  omega

theorem wrong_return (sp old : Nat) (apart : sp ≠ old) :
    ({actual with back := .saved} : Program).returnTo sp old ≠ old := apart

structure Symbols where
  main : UInt64
  start : UInt64
  fp : UInt64

def frame (a : Allocation) (z : Symbols) : Args :=
  ⟨z.main, UInt64.ofNat a.context, z.start, z.fp⟩

theorem addresses (a : Allocation) (z : Symbols) :
    (frame a z).context.toNat = a.context ∧ (UInt64.ofNat a.slot).toNat = a.slot ∧
    (UInt64.ofNat a.signal).toNat = a.signal := by
  obtain ⟨_,lim,_⟩ := separated a
  obtain ⟨_,_,_,_,_,_,_,sep,bound⟩ := window a
  exact ⟨UInt64.toNat_ofNat_of_lt' (by omega),UInt64.toNat_ofNat_of_lt' (by omega),
    UInt64.toNat_ofNat_of_lt' bound⟩

section
open FiberSwitch

def armArgs (s : CPU) (r : Registers) : CPU :=
  { s with x := put (put s.x 0 (UInt64.ofNat r.dst)) 2 (UInt64.ofNat r.arg) }

noncomputable def armCall (s : CPU) (a : Allocation) (z : Symbols)
    (slots : List Field) (r : Registers) : CPU :=
  let t := armArgs s r
  { t with x := put t.x 1 (UInt64.ofNat r.src)
           mem := writeWords (Arm.base (UInt64.ofNat a.high)) s.mem 0 (slots.map (frame a z).get) }

theorem armStart (a : Allocation) (s : CPU) (z : Symbols)
    (room : frameBytes ≤ s.sp.toNat) (aligned : s.sp.toNat % stackAlign = 0)
    (fresh : Fresh a (savedSp s).toNat s.sp.toNat)
    (fits : z.start.toNat + start_code.length * Arm.instructionBytes ≤ UInt64.size) :
    ∃ p other slots out call, read startup_source = some p ∧
      decode initial_stack_words = some (other,slots) ∧
      execute switch_code (armCall s a z slots (p.first a (Arm.base (UInt64.ofNat a.high)).toNat)) =
        some out ∧ Arm.invoke start_code out = some call ∧ call.pc = z.main ∧
      (call.x 0).toNat = a.context ∧ (call.x 1).toNat = a.signal ∧
      call.sp.toNat = a.high ∧ (call.x 30).toNat = z.start.toNat + Arm.returnOffset := by
  obtain ⟨ctx,slot,arg⟩ := addresses a z
  let sp := Arm.base (UInt64.ofNat a.high)
  have eq := (first_switch actual read_actual a sp.toNat (savedSp s).toNat).1
  let t := armArgs s ⟨a.slot,sp.toNat,a.signal⟩
  obtain ⟨_,other,slots,out,call,_,_,dec,ran,inv,pc,c,v,top,ret⟩ :=
    armEntry a t (frame a z) slot arg ctx room aligned fresh fits
  refine ⟨actual,other,slots,out,call,read_actual,dec,?_,inv,pc,c,v,top,ret⟩
  rw [eq]
  unfold armCall
  simp only [UInt64.ofNat_toNat]
  exact ran

end
section
open FiberSwitchX86

structure Host (a : Allocation) (p : Platform) (s : Machine) (base : Nat) (args : Args) : Prop where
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

def sysvArgs (s : Machine) (r : Registers) : Machine :=
  { s with rdi := r.dst, rsi := r.src, rdx := UInt64.ofNat r.arg }

def sysvCall (s : Machine) (a : Allocation) (z : Symbols)
    (slots : List Field) (r : Registers) : Machine :=
  { sysvArgs s r with
    mem := SysV.image s.mem (a.high - slots.length * wordBytes) (slots.map (frame a z).get) }

theorem sysvStart (a : Allocation) (p : Platform) (s : Machine) (base : Nat) (z : Symbols)
    (h : Host a p s base (frame a z)) (entry : p.executable z.main)
    (fits : z.start.toNat + start_x86_code.length ≤ addressLimit) :
    ∃ prog slots other out call, read startup_source = some prog ∧
      decode initial_stack_words = some (slots,other) ∧
      execute switch_x86_code
        (sysvCall s a z slots (prog.first a (a.high - slots.length * wordBytes))) = some out ∧
      SysV.invoke start_x86_code out = some call ∧ call.target = z.main ∧
      call.context.toNat = a.context ∧ call.argument.toNat = a.signal ∧
      a.low ≤ call.sp ∧ (call.sp + wordBytes) % stackAlign = 0 ∧
      (call.memory call.sp).word.toNat = z.start.toNat + SysV.returnOffset := by
  obtain ⟨ctx,_,arg⟩ := addresses a z
  let t := sysvArgs s ⟨a.slot,a.high - SysV.bytes,a.signal⟩
  have valid : Caller a p t base (frame a z) :=
    ⟨rfl,arg,ctx,h.entry,h.aligned,h.oldFits,h.fresh,h.writeStack,h.writeContext,h.stack,
      h.sourceReturn,h.start,h.sourceFP,h.defaultFP⟩
  obtain ⟨_,slots,other,out,call,_,_,dec,ran,inv,pc,c,v,lo,align,ret⟩ :=
    sysvEntry a p t base (frame a z) valid entry fits
  refine ⟨actual,slots,other,out,call,read_actual,dec,?_,inv,pc,c,v,lo,align,ret⟩
  rw [(first_switch actual read_actual a (a.high - slots.length * wordBytes) base).1]
  exact ran

end
end VesperProofs.FirstFrame.Reservation.Startup
