/- The two switch symbols and their instruction semantics come from the
   preceding StateExports helpers. Rows describe the register and offset
   cases of Cursor::dwarf after decoding the CFI. Row production and
   agreement with the generated call sites are separate obligations. -/
namespace VesperProofs.EvidenceUnwind

open Vesper.HandlerEvidence

-- Registers use the order in RegisterFrame.general. A spill address is
-- absolute. Stack words live above the switch call, never in the saved
-- return slot, the publication cell or a partial word at the stack top.
abbrev View := Location → Option UInt64

def readable (sp top cell addr : Nat) : Bool :=
  decide (sp ≤ addr ∧ addr + wordSize ≤ top ∧ top < UInt64.size ∧
    (addr + wordSize ≤ cell ∨ cell + wordSize ≤ addr)) && addr % wordSize == 0

def view (sp top cell : Nat) (regs : List UInt64) (mem : Nat → UInt64) : View
  | .reg i => regs[i]?
  | .spill addr => if readable sp top cell addr then some (mem addr) else none

inductive Rule where
  | same
  | register (source : Nat)
  | offset (belowCfa : Nat)

structure Row where
  cfa : Nat
  rule : Nat → Rule

def source (sp : Nat) (r : Row) : Location → Option Location
  | .spill a => some (.spill a)
  | .reg i =>
    match r.rule i with
    | .same => some (.reg i)
    | .register other => some (.reg other)
    | .offset n =>
      if wordSize ≤ n ∧ sp + n ≤ r.cfa then some (.spill (r.cfa - n)) else none

-- Walk frames innermost first, computing the caller's bank from the
-- callee's bank in parallel. Reject non-increasing or out-of-stack CFAs.
def unwind (top sp : Nat) (bank : View) : List Row → View
  | [] => bank
  | r :: rs =>
    if sp < r.cfa ∧ r.cfa ≤ top then
      unwind top r.cfa (fun l => (source sp r l).bind bank) rs
    else fun _ => none

-- Independently trace one requested location in reverse, from the caller
-- to the physical register or stack word at the park.
def trace (top sp : Nat) : List Row → Location → Option Location
  | [], l => some l
  | r :: rs, l =>
    if sp < r.cfa ∧ r.cfa ≤ top then (trace top r.cfa rs l).bind (source sp r)
    else none

theorem trace_exact (top sp : Nat) (bank : View) (rows : List Row) (l : Location) :
    unwind top sp bank rows l = (trace top sp rows l).bind bank := by
  induction rows generalizing bank sp with
  | nil => rfl
  | cons r rs ih =>
    rw [unwind, trace]
    split
    · rw [ih, Option.bind_assoc]
    · rfl

theorem spills_separate (sp top cell : Nat) (regs : List UInt64) (mem : Nat → UInt64)
    (a b : Nat) (x y : UInt64)
    (first : view sp top cell regs mem (.spill a) = some x)
    (second : view sp top cell regs mem (.spill b) = some y) (distinct : x ≠ y) :
    a + wordSize ≤ b ∨ b + wordSize ≤ a := by
  have different : a ≠ b := by
    intro eq
    subst a
    exact distinct (Option.some.inj (first.symm.trans second))
  simp [view, readable, wordSize] at first second ⊢
  omega

-- The allocation premise is about the machine *before* parking. A depth
-- calculation selects the source slot. Its actual live location is checked
-- against the unwind route, with no assumed identity in the parked image.
structure Allocation (env : List Slot) (q : Query) (bank : View)
    (top sp : Nat) (rows : List Row) (destination : Location) where
  depthIndex : Nat
  physical : Location
  resolved : depth q (env.map Slot.site) = some depthIndex
  live : ∀ slot, env.reverse[depthIndex]? = some slot →
    slot.identity < UInt64.size ∧ bank physical = some (UInt64.ofNat slot.identity)
  route : trace top sp rows destination = some physical

def selected (env : List Slot) (q : Query) (answer : Option UInt64) : Prop :=
  ∃ slot, dispatch q env = some slot ∧ answer.map UInt64.toNat = some slot.identity

theorem lexical_unwind {env : List Slot} {q : Query} {bank : View}
    {top sp : Nat} {rows : List Row} {destination : Location}
    (a : Allocation env q bank top sp rows destination) :
    selected env q (unwind top sp bank rows destination) := by
  have bound := depth_in_bounds _ _ _ a.resolved
  rw [List.length_map] at bound
  have fits : a.depthIndex < env.reverse.length := by simpa
  let slot := env.reverse[a.depthIndex]
  have present : env.reverse[a.depthIndex]? = some slot := List.getElem?_eq_getElem fits
  obtain ⟨small, held⟩ := a.live slot present
  refine ⟨slot, ?_, ?_⟩
  · rw [← lexical_load, load, a.resolved, Option.bind_some]
    exact present
  · rw [trace_exact, a.route, Option.bind_some, held, Option.map_some,
        UInt64.toNat_ofNat_of_lt' small]

namespace Arm

open FiberSwitch

-- X19 through X29. The link register and floating-point slots are not
-- general-purpose evidence locations.
def registerCount := 11

def running (s : CPU) (top : Nat) : View :=
  view s.sp.toNat top (s.x 0).toNat ((registers s).take registerCount)
    (fun p => s.mem (UInt64.ofNat p))

noncomputable def parked (s out : CPU) (top : Nat) : View :=
  let base := out.mem (s.x 0)
  view (base.toNat + frameBytes) top (s.x 0).toNat
    ((readWords out.mem base 0 frameWords).take registerCount)
    (fun p => out.mem (UInt64.ofNat p))

theorem image (s : CPU) (valid : Valid s) (top : Nat) :
    ∃ out, execute switch_code s = some out ∧ parked s out top = running s top := by
  obtain ⟨out, ran, _, _, _, _, _, _, _, _, _, ptr, sp, _, saved, outside⟩ :=
    switch_refines s valid
  refine ⟨out, ran, ?_⟩
  simp only [parked, running, ptr, sp, saved]
  funext l
  cases l with
  | reg => rfl
  | spill p =>
    simp only [view]
    split
    · rename_i hp
      simp only [readable, Bool.and_eq_true, wordSize] at hp
      have bounds := of_decide_eq_true hp.1
      have address : (UInt64.ofNat p).toNat = p := UInt64.toNat_ofNat_of_lt' (by omega)
      rw [outside _ (by intro eq; rw [eq] at address; omega)
        (Or.inr (by rw [address]; unfold frameWords wordBytes; unfold frameBytes at sp; omega))]
    · rfl

theorem lexical_park (s : CPU) (valid : Valid s) (top : Nat)
    (env : List Slot) (q : Query) (rows : List Row) (dst : Location)
    (a : Allocation env q (running s top) top s.sp.toNat rows dst) :
    ∃ out, execute switch_code s = some out ∧
      selected env q (unwind top s.sp.toNat (parked s out top) rows dst) := by
  obtain ⟨out, ran, eq⟩ := image s valid top
  exact ⟨out, ran, eq.symm ▸ lexical_unwind a⟩

end Arm

namespace SysV

open FiberSwitchX86

def general (r : Preserved) : List UInt64 := [r.r15, r.r14, r.r13, r.r12, r.rbx, r.rbp]

def running (s : Machine) (top : Nat) : View :=
  view (s.rsp + wordBytes) top s.rdi (general s.saved) (fun p => (s.mem p).word)

def parked (s out : Machine) (top : Nat) : View :=
  let base := (out.mem s.rdi).word.toNat
  view (base + frameBytes) top s.rdi (general (readFrame out.mem base))
    (fun p => (out.mem p).word)

theorem image (p : Platform) (s : Machine) (base : Nat) (valid : Valid p s base) (top : Nat) :
    ∃ out, execute switch_x86_code s = some out ∧ parked s out top = running s top := by
  obtain ⟨out, ran, _, _, _, _, _, _, _, _, ptr, saved, _, _, _, _, _, outside⟩ :=
    switch_correct p s base valid
  refine ⟨out, ran, ?_⟩
  have sp : base + frameBytes = s.rsp + wordBytes := by rw [valid.entry]; rfl
  simp only [parked, running, ptr, sp, saved]
  funext l
  cases l with
  | reg => rfl
  | spill addr =>
    simp only [view]
    split
    · rename_i hp
      simp only [readable, Bool.and_eq_true, decide_eq_true_eq, wordSize, wordBytes,
        valid.entry] at hp
      rw [outside _ (Or.inr (by omega)) (by omega)]
    · rfl

theorem lexical_park (p : Platform) (s : Machine) (base : Nat)
    (valid : Valid p s base) (top : Nat) (env : List Slot) (q : Query)
    (rows : List Row) (dst : Location)
    (a : Allocation env q (running s top) top (s.rsp + wordBytes) rows dst) :
    ∃ out, execute switch_x86_code s = some out ∧
      selected env q (unwind top (s.rsp + wordBytes) (parked s out top) rows dst) := by
  obtain ⟨out, ran, eq⟩ := image p s base valid top
  exact ⟨out, ran, eq.symm ▸ lexical_unwind a⟩

end SysV

end VesperProofs.EvidenceUnwind
