/-!
# Verified direct codegen: the instruction-selection table (§42.1 pillar 3b)

This file models three things and proves one theorem family about them.

* `Lir`: the slot IR of `src/verified_codegen/machine.rs`, the scalar subset
  of checked Place IR after every value is flattened into 64-bit frame words.
  Its semantics `lirStep` is mathematical: values are integers and checked
  arithmetic follows `vesper.arith.checked/1` (compute the exact result, abort
  `overflow` when it leaves the kind's range; `/` and `%` by zero abort
  `divZero` first).
* `M`: the abstract target instruction subset the Rust emitter encodes to
  x86-64 and AArch64. Its semantics `Mach.step` works on machine words (an
  integer in `[0, 2^64)`) with hardware-style flags: signed overflow is "the
  operands have the same sign and the result's sign differs", unsigned
  overflow is the carry or borrow, a checked multiply compares the full
  product with its low word, and division faults on a zero divisor (and, for
  the signed form, on `MIN / -1`).
* `select`: the instruction-selection table, row by row the same function as
  `select` in `machine.rs`. `listing` prints it in the format of
  `table_listing()`, and `tests/verified_codegen_lean.rs` checks that the two
  print the same text.

The theorem `select_simulates` is a forward simulation for every data row of
the table: if each frame word of the machine holds the two's-complement
encoding of the slot IR value (`Rel`) and the row's operands are in range of
their kind, then running the selected machine instructions either reaches a
state that is again related to the slot IR state after the row, or aborts with
the same failure as the slot IR. `select_branch` shows the branch row tests the
same condition. The heap rows (milestone 8: `loadPtr`, `storePtr`, region
payloads at a pointer slot plus an offset) are data rows of the same theorem;
the heap is unbounded here, and its physical bound is enforced by the
allocator rows lowering emits, not proved.

What is *not* proved: anything about the Rust code (the emitter, the Place IR
lowering, the byte encodings of `M`, the ELF/Mach-O containers), the control
rows (labels, jumps, calls, prologue and epilogue), or that the Place IR
lowering produces well-typed slot IR. Those are covered by differential tests
against the evaluator and Cranelift, not by this file. The theorems are about
these models only.
-/

set_option backward.split false

namespace Vesper.VerifiedCodegen

/-! ## Words -/

/-- `2^64`. -/
def W : Int := 18446744073709551616
/-- `2^63`. -/
def H : Int := 9223372036854775808

/-- The two's-complement encoding of an integer as a machine word. -/
def enc (v : Int) : Int := v % W
/-- A machine word read as a signed integer. -/
def toS (x : Int) : Int := if x < H then x else x - W

theorem enc_lt (v : Int) : 0 ≤ enc v ∧ enc v < W := by
  unfold enc W; omega

/-! ## Kinds and the slot IR -/

inductive Kind | u8 | u32 | u64 | i64 | bool
  deriving DecidableEq, Repr

def Kind.lo : Kind → Int
  | .i64 => -H
  | _ => 0
def Kind.hi : Kind → Int
  | .u8 => 255
  | .u32 => 4294967295
  | .u64 => 18446744073709551615
  | .i64 => 9223372036854775807
  | .bool => 1

/-- Whether a value lies in its kind's range. -/
def fits (k : Kind) (v : Int) : Bool := decide (k.lo ≤ v ∧ v ≤ k.hi)
def InRange (k : Kind) (v : Int) : Prop := k.lo ≤ v ∧ v ≤ k.hi

inductive ArithOp | add | sub | mul | div | rem
  deriving DecidableEq, Repr
inductive WrapOp | add | sub | mul
  deriving DecidableEq, Repr
inductive BitOp | and | or | xor
  deriving DecidableEq, Repr
inductive FloatOp | add | sub | mul | div
  deriving DecidableEq, Repr
inductive Cond | eq | ne | lt | le | gt | ge
  deriving DecidableEq, Repr
inductive Failure | overflow | divZero | unreachable | fault | region
  deriving DecidableEq, Repr

/-- A word read can preserve the abstract value or give the machine word
one of its two full-width integer interpretations. -/
inductive WordRead | raw | unsigned | signed
  deriving DecidableEq, Repr

def WordRead.value : WordRead → Int → Int
  | .raw, v => v
  | .unsigned, v => enc v
  | .signed, v => toS (enc v)

def WordRead.kind : WordRead → Option Kind
  | .raw => none
  | .unsigned => some .u64
  | .signed => some .i64

theorem WordRead.inRange (mode : WordRead) (v : Int) (k : Kind)
    (h : mode.kind = some k) : InRange k (mode.value v) := by
  have bounds := enc_lt v
  cases mode <;> simp [WordRead.kind] at h
  · subst k
    exact ⟨bounds.1, Int.le_sub_one_of_lt bounds.2⟩
  · subst k
    simp only [WordRead.value, InRange, Kind.lo, Kind.hi, toS]
    unfold W H at *
    split <;> omega

/-- A frame word: a local slot, the outgoing call area, the incoming area;
or a word of the program heap (region payloads), by word index. -/
inductive Loc | slot (n : Nat) | out (n : Nat) | inn (n : Nat) | heap (n : Nat)
  deriving DecidableEq, Repr

inductive Lir
  | const (d : Nat) (v : Int)
  | move (d a : Nat)
  | arith (op : ArithOp) (k : Kind) (d a b : Nat)
  | wrapping (op : WrapOp) (k : Kind) (d a b : Nat)
  -- `&`, `|`, `^` on the operands' two's-complement words.
  | bitwise (op : BitOp) (k : Kind) (d a b : Nat)
  | neg (k : Kind) (d a : Nat)
  | not (d a : Nat)
  | compare (c : Cond) (k : Kind) (d a b : Nat)
  | farith (op : FloatOp) (d a b : Nat)
  | fneg (d a : Nat)
  | fcompare (c : Cond) (d a b : Nat)
  | storeOut (i src : Nat)
  | loadOut (d i : Nat)
  | readOut (d i : Nat) (mode : WordRead)
  | loadIn (d i : Nat)
  | storeIn (i src : Nat)
  | branchZero (c target : Nat)
  | jump (l : Nat)
  | label (l : Nat)
  | call (l : Nat)
  | enter (words : Nat)
  | ret
  | trap (f : Failure)
  -- Milestone 8 (regions): a heap word at a pointer slot plus an offset.
  | loadPtr (d p off : Nat) (mode : WordRead)
  | storePtr (p off src : Nat)
  -- Milestone 7 (abort-only `Fail[E]`): from here on in emission order,
  -- `overflow` aborts go to label `ovf` and `divZero` aborts to `div0`
  -- (`CodegenFailScope.lean`). A no-op on the data state.
  | scope (ovf div0 : Nat)

inductive Res (α : Type) | ok (a : α) | abort (f : Failure)

def Res.bind {α β : Type} : Res α → (α → Res β) → Res β
  | .ok a, f => f a
  | .abort e, _ => .abort e

@[simp] theorem Res.bind_ok {α β : Type} (a : α) (f : α → Res β) : (Res.ok a).bind f = f a := rfl
@[simp] theorem Res.bind_abort {α β : Type} (e : Failure) (f : α → Res β) :
    (Res.abort e : Res α).bind f = .abort e := rfl
@[simp] theorem Res.bind_ite {α β : Type} (c : Prop) [Decidable c] (x y : Res α) (f : α → Res β) :
    (if c then x else y).bind f = if c then x.bind f else y.bind f := by
  split <;> rfl

abbrev Store := Loc → Int

def upd (s : Store) (l : Loc) (v : Int) : Store := fun l' => if l' = l then v else s l'

def cond (c : Cond) (x y : Int) : Bool :=
  match c with
  | .eq => decide (x = y)
  | .ne => decide (x ≠ y)
  | .lt => decide (x < y)
  | .le => decide (x ≤ y)
  | .gt => decide (x > y)
  | .ge => decide (x ≥ y)

/-- The number of bits of an integer kind. -/
def Kind.modulus : Kind → Int
  | .u8 => 256
  | .u32 => 4294967296
  | _ => 18446744073709551616

/-- `wrapping_*` (`IntegerKind::wrapping`): the exact result reduced into the
kind's range modulo `2^bits`. -/
def wrapInto (k : Kind) (r : Int) : Int :=
  match k with
  | .i64 => toS (r % W)
  | _ => r % k.modulus

/-- Bitwise operations on machine words (as natural numbers below `2^64`). -/
def bitOp : BitOp → Nat → Nat → Nat
  | .and, x, y => x &&& y
  | .or, x, y => x ||| y
  | .xor, x, y => x ^^^ y

/-- `&`, `|`, `^` on two values of kind `k`: the operation on their
two's-complement words, read back signed for `i64`. For in-range unsigned
operands the word is the value itself, so this is the operation on the
naturals; the result of in-range operands is again in range. -/
def bitwise (op : BitOp) (k : Kind) (x y : Int) : Int :=
  let r := Int.ofNat (bitOp op (enc x).toNat (enc y).toNat)
  match k with
  | .i64 => toS r
  | _ => r

def checkedArith (op : ArithOp) (k : Kind) (x y : Int) : Res Int :=
  match op with
  | .add => if fits k (x + y) then .ok (x + y) else .abort .overflow
  | .sub => if fits k (x - y) then .ok (x - y) else .abort .overflow
  | .mul => if fits k (x * y) then .ok (x * y) else .abort .overflow
  | .div => if y = 0 then .abort .divZero
            else if fits k (x.tdiv y) then .ok (x.tdiv y) else .abort .overflow
  -- `%` never overflows (`i64::MIN % -1` is 0): only the divisor is checked.
  | .rem => if y = 0 then .abort .divZero else .ok (x.tmod y)

def wrapOp (op : WrapOp) (x y : Int) : Int :=
  match op with
  | .add => x + y
  | .sub => x - y
  | .mul => x * y

/-! ### binary64

`f64` values are stored as their bit pattern. Both levels use Lean's `Float`
(IEEE-754 binary64, round to nearest, ties to even) on the same bit patterns,
so the selection proof below is relative to that one shared semantics: it
shows the table passes the right operands to the right operation, not that a
target instruction implements IEEE-754 (that is the hardware's contract, and
the encodings are tested by execution). NaN payloads are not modelled
meaningfully: targets may return different NaN bit patterns. -/

def fbits (x : Int) : Float := Float.ofBits (UInt64.ofNat (enc x).toNat)
def fword (f : Float) : Int := Int.ofNat f.toBits.toNat

def fop : FloatOp → Float → Float → Float
  | .add, x, y => x + y
  | .sub, x, y => x - y
  | .mul, x, y => x * y
  | .div, x, y => x / y

/-- Ordered comparisons (false on NaN); `ne` is the negation of `eq`. -/
def fcond (c : Cond) (x y : Float) : Bool :=
  match c with
  | .eq => x == y
  | .ne => !(x == y)
  | .lt => decide (x < y)
  | .le => decide (x ≤ y)
  | .gt => decide (y < x)
  | .ge => decide (y ≤ x)

/-- One data row of the slot IR. Control rows do not change the store. -/
def lirStep (r : Lir) (s : Store) : Res Store :=
  match r with
  | .const d v => .ok (upd s (.slot d) v)
  | .move d a => .ok (upd s (.slot d) (s (.slot a)))
  | .arith op k d a b =>
      (checkedArith op k (s (.slot a)) (s (.slot b))).bind fun v => .ok (upd s (.slot d) v)
  | .wrapping op k d a b =>
      .ok (upd s (.slot d) (wrapInto k (wrapOp op (s (.slot a)) (s (.slot b)))))
  | .bitwise op k d a b =>
      .ok (upd s (.slot d) (bitwise op k (s (.slot a)) (s (.slot b))))
  | .neg k d a =>
      if fits k (-(s (.slot a))) then .ok (upd s (.slot d) (-(s (.slot a))))
      else .abort .overflow
  | .not d a => .ok (upd s (.slot d) (1 - s (.slot a)))
  | .compare c _ d a b =>
      .ok (upd s (.slot d) (if cond c (s (.slot a)) (s (.slot b)) then 1 else 0))
  | .farith op d a b =>
      .ok (upd s (.slot d) (fword (fop op (fbits (s (.slot a))) (fbits (s (.slot b))))))
  | .fneg d a => .ok (upd s (.slot d) (fword (-(fbits (s (.slot a))))))
  | .fcompare c d a b =>
      .ok (upd s (.slot d) (if fcond c (fbits (s (.slot a))) (fbits (s (.slot b))) then 1 else 0))
  | .storeOut i src => .ok (upd s (.out i) (s (.slot src)))
  | .loadOut d i => .ok (upd s (.slot d) (s (.out i)))
  | .readOut d i mode => .ok (upd s (.slot d) (mode.value (s (.out i))))
  | .loadIn d i => .ok (upd s (.slot d) (s (.inn i)))
  | .storeIn i src => .ok (upd s (.inn i) (s (.slot src)))
  | .trap f => .abort f
  -- A pointer is the word index its slot holds (as a machine word).
  | .loadPtr d p off mode =>
      let value := s (.heap ((enc (s (.slot p))).toNat + off))
      .ok (upd s (.slot d) (mode.value value))
  | .storePtr p off src => .ok (upd s (.heap ((enc (s (.slot p))).toNat + off)) (s (.slot src)))
  | _ => .ok s

/-! ## The abstract target instruction subset -/

inductive Reg | r0 | r1 | r2
  deriving DecidableEq, Repr
inductive Sign | s | u
  deriving DecidableEq, Repr

inductive M
  | ld (r : Reg) (l : Loc)
  | st (l : Loc) (r : Reg)
  | imm (r : Reg) (w : Int)
  | addchk (sg : Sign)
  | subchk (sg : Sign)
  | mulchk (sg : Sign)
  | wrap (op : WrapOp)
  | andr2
  | bit (op : BitOp)
  | trapgtu
  | trapzero
  | trapdivovf
  | div (sg : Sign)
  | rem (sg : Sign)
  | negchk (sg : Sign)
  | xorone
  | cmp (c : Cond) (sg : Sign)
  | fop (op : FloatOp)
  | fneg
  | fcmp (c : Cond)
  | label (l : Nat)
  | jmp (l : Nat)
  | bz (l : Nat)
  | call (l : Nat)
  | enter (words : Nat)
  | leave
  | trap (f : Failure)
  -- `r0 := heap[r1 + off]` and `heap[r1 + off] := r0`.
  | ldh (off : Nat)
  | sth (off : Nat)
  -- Milestone 7: emits no code; sets the trap labels (see `Lir.scope`).
  | scope (ovf div0 : Nat)

structure Mach where
  mem : Loc → Int
  reg : Reg → Int

def setReg (m : Mach) (r : Reg) (v : Int) : Mach :=
  { m with reg := fun r' => if r' = r then v else m.reg r' }

/-- Is the word's sign bit set? -/
def neg? (x : Int) : Bool := decide (H ≤ x)

/-- Bitwise `x & (2^n - 1)` on words, i.e. `x mod 2^n`
(`Nat.and_two_pow_sub_one_eq_mod`); the only masks the table uses. -/
def andMask (x mask : Int) : Int :=
  if mask = 255 then x % 256
  else if mask = 4294967295 then x % 4294967296
  else Int.ofNat (x.toNat &&& mask.toNat)

/-- One machine instruction on the data state. Control instructions are
outside this straight-line model and leave it unchanged. -/
def Mach.step (i : M) (m : Mach) : Res Mach :=
  let a := m.reg .r0
  let b := m.reg .r1
  let c := m.reg .r2
  match i with
  | .ld r l => .ok (setReg m r (m.mem l))
  | .st l r => .ok { m with mem := upd m.mem l (m.reg r) }
  | .imm r w => .ok (setReg m r w)
  | .addchk .s =>
      let r := (a + b) % W
      if neg? a = neg? b ∧ neg? r ≠ neg? a then .abort .overflow else .ok (setReg m .r0 r)
  | .addchk .u => if a + b ≥ W then .abort .overflow else .ok (setReg m .r0 ((a + b) % W))
  | .subchk .s =>
      let r := (a - b) % W
      if neg? a ≠ neg? b ∧ neg? r ≠ neg? a then .abort .overflow else .ok (setReg m .r0 r)
  | .subchk .u => if a < b then .abort .overflow else .ok (setReg m .r0 ((a - b) % W))
  | .mulchk .s =>
      let p := toS a * toS b
      if toS (p % W) ≠ p then .abort .overflow
      else .ok (setReg (setReg m .r0 (p % W)) .r2 ((p / W) % W))
  | .mulchk .u =>
      let p := a * b
      if p / W ≠ 0 then .abort .overflow else .ok (setReg (setReg m .r0 (p % W)) .r2 0)
  | .wrap op => .ok (setReg m .r0 (wrapOp op a b % W))
  | .andr2 => .ok (setReg m .r0 (andMask a c))
  | .bit op => .ok (setReg m .r0 (Int.ofNat (bitOp op a.toNat b.toNat)))
  | .trapgtu => if a > c then .abort .overflow else .ok m
  | .trapzero => if b = 0 then .abort .divZero else .ok m
  | .trapdivovf =>
      if a = H ∧ b = W - 1 then .abort .overflow else .ok (setReg m .r2 H)
  | .div .s =>
      if b = 0 ∨ (a = H ∧ b = W - 1) then .abort .fault
      else .ok (setReg (setReg m .r0 (enc ((toS a).tdiv (toS b)))) .r2
        (enc ((toS a).tmod (toS b))))
  | .div .u =>
      if b = 0 then .abort .fault else .ok (setReg (setReg m .r0 (a / b)) .r2 (a % b))
  | .rem .s =>
      if b = 0 then .abort .fault
      else if toS b = -1 then .ok (setReg m .r0 0)
      else .ok (setReg (setReg m .r0 (enc ((toS a).tmod (toS b)))) .r2
        (enc ((toS a).tdiv (toS b))))
  | .rem .u =>
      if b = 0 then .abort .fault else .ok (setReg (setReg m .r0 (a % b)) .r2 (a / b))
  | .negchk .s => if a = H then .abort .overflow else .ok (setReg m .r0 ((W - a) % W))
  | .negchk .u => if a ≠ 0 then .abort .overflow else .ok (setReg m .r0 0)
  | .xorone => .ok (setReg m .r0 (if a % 2 = 0 then a + 1 else a - 1))
  | .cmp c .s => .ok (setReg m .r0 (if cond c (toS a) (toS b) then 1 else 0))
  | .cmp c .u => .ok (setReg m .r0 (if cond c a b then 1 else 0))
  | .fop op => .ok (setReg m .r0 (fword (fop op (fbits a) (fbits b))))
  | .fneg => .ok (setReg m .r0 (fword (-(fbits a))))
  | .fcmp c => .ok (setReg m .r0 (if fcond c (fbits a) (fbits b) then 1 else 0))
  | .trap f => .abort f
  | .ldh off => .ok (setReg m .r0 (m.mem (.heap (b.toNat + off))))
  | .sth off => .ok { m with mem := upd m.mem (.heap (b.toNat + off)) a }
  | _ => .ok m

noncomputable def run : List M → Mach → Res Mach
  | [], m => .ok m
  | i :: is, m => (Mach.step i m).bind (run is)

/-- Reloading the same register immediately after storing it to a frame
slot leaves the machine in the state reached by the store alone. -/
theorem adjacent_slot_reload (m : Mach) (r : Reg) (s : Nat) :
    run [.st (.slot s) r, .ld r (.slot s)] m = run [.st (.slot s) r] m := by
  change Res.ok (setReg { m with mem := upd m.mem (.slot s) (m.reg r) } r
      (upd m.mem (.slot s) (m.reg r) (.slot s))) =
    Res.ok { m with mem := upd m.mem (.slot s) (m.reg r) }
  congr 1
  have hmem : upd m.mem (.slot s) (m.reg r) (.slot s) = m.reg r := by
    simp only [upd, ite_true]
  rw [hmem]
  cases m with
  | mk mem reg =>
    simp only [setReg, Mach.mk.injEq, true_and]
    funext q
    by_cases hq : q = r
    · subst hq; simp only [ite_true]
    · simp only [hq, ite_false]

/-- The reload eliminated by both native emitters. Only a preceding
committed frame-slot store to the same slot from the same register qualifies. -/
def dropsSlotReload : Option M → M → Bool
  | some (.st (.slot dst) stored), .ld loaded (.slot src) =>
    decide (src = dst ∧ loaded = stored)
  | _, _ => false

/-- Scan selected operations, returning the last emitted operation along
with the retained operations. Skipped reloads leave the previous operation
in place, including at a row boundary. -/
def scanSlotReloads (previous : Option M) (ops : List M) : Option M × List M :=
  ops.foldr (fun op rest prior =>
    if dropsSlotReload prior op then rest prior
    else
      let result := rest (some op)
      (result.1, op :: result.2)) (fun prior => (prior, [])) previous

def compactSlotReloadsFrom (previous : Option M) (ops : List M) : List M :=
  (scanSlotReloads previous ops).2

theorem scanSlotReloads_append (previous : Option M) (left right : List M) :
    scanSlotReloads previous (left ++ right) =
      let first := scanSlotReloads previous left
      let second := scanSlotReloads first.1 right
      (second.1, first.2 ++ second.2) := by
  induction left generalizing previous with
  | nil => rfl
  | cons op rest ih =>
    by_cases skip : dropsSlotReload previous op = true
    · simpa only [List.cons_append, scanSlotReloads, List.foldr_cons, skip, ite_true] using ih previous
    · simpa only [List.cons_append, scanSlotReloads, List.foldr_cons, skip, Bool.false_eq_true, ite_false] using
        congrArg (fun result : Option M × List M => (result.1, op :: result.2)) (ih (some op))

def compactSlotReloads (ops : List M) : List M :=
  compactSlotReloadsFrom none ops

/-- If the last emitted operation was a slot store, the slot and its register agree. -/
def PreviousSlotStoreAgrees (previous : Option M) (m : Mach) : Prop :=
  ∀ slot reg, previous = some (.st (.slot slot) reg) → m.mem (.slot slot) = m.reg reg

theorem previousSlotStoreAgrees_of_step (step : Mach.step op m = .ok next) :
    PreviousSlotStoreAgrees (some op) next := by
  intro slot reg prior
  simp only [Option.some.injEq] at prior
  subst op
  simp only [Mach.step, Res.ok.injEq] at step
  subst next
  simp [upd]

theorem droppedSlotReload_preserves (skip : dropsSlotReload previous op = true)
    (agrees : PreviousSlotStoreAgrees previous m) : Mach.step op m = .ok m := by
  unfold dropsSlotReload at skip
  split at skip
  · rename_i dst stored loaded src
    obtain ⟨rfl, rfl⟩ := of_decide_eq_true skip
    have value := agrees _ _ rfl
    simp [Mach.step, value, setReg]
    cases m
    congr
    funext reg
    split <;> simp_all
  · contradiction

theorem compactSlotReloadsFrom_sound (ops : List M) (previous : Option M) (m : Mach)
    (agrees : PreviousSlotStoreAgrees previous m) :
    run (compactSlotReloadsFrom previous ops) m = run ops m := by
  induction ops generalizing previous m with
  | nil => rfl
  | cons op rest ih =>
    cases skip : dropsSlotReload previous op with
    | true =>
      simp only [compactSlotReloadsFrom, scanSlotReloads, List.foldr_cons, skip, ite_true, run,
        droppedSlotReload_preserves skip agrees, Res.bind_ok]
      exact ih previous m agrees
    | false =>
      simp only [compactSlotReloadsFrom, scanSlotReloads, List.foldr_cons, skip, Bool.false_eq_true, ite_false, run]
      cases step : Mach.step op m with
      | abort _ => rfl
      | ok next =>
        exact ih (some op) next (previousSlotStoreAgrees_of_step step)

theorem compactSlotReloadsFrom_mem (member : op ∈ compactSlotReloadsFrom previous ops) :
    op ∈ ops := by
  induction ops generalizing previous with
  | nil => contradiction
  | cons head rest ih =>
    by_cases skip : dropsSlotReload previous head = true
    · simp only [compactSlotReloadsFrom, scanSlotReloads, List.foldr_cons, skip, ite_true] at member
      exact List.mem_cons_of_mem head (ih member)
    · simp only [compactSlotReloadsFrom, scanSlotReloads, List.foldr_cons, skip, Bool.false_eq_true, ite_false, List.mem_cons] at member
      exact member.elim (fun same => List.mem_cons.mpr (Or.inl same))
        (fun tail => List.mem_cons_of_mem head (ih tail))

/-- A successful compacted chunk supplies the store agreement needed by
its next chunk. A skipped reload preserves the existing agreement. -/
theorem scanSlotReloads_success (agrees : PreviousSlotStoreAgrees previous m)
    (success : run ops m = .ok updated) :
    PreviousSlotStoreAgrees (scanSlotReloads previous ops).1 updated := by
  induction ops generalizing previous m with
  | nil =>
    have same : m = updated := Res.ok.inj success
    exact same ▸ agrees
  | cons op rest ih =>
    by_cases skip : dropsSlotReload previous op = true
    · have tail : run rest m = .ok updated := by
        simpa only [run, droppedSlotReload_preserves skip agrees, Res.bind_ok] using success
      simpa only [scanSlotReloads, List.foldr_cons, skip, ite_true] using ih agrees tail
    · cases step : Mach.step op m with
      | abort f => simp [run, step, Res.bind] at success
      | ok next =>
        have tail : run rest next = .ok updated := by
          simpa only [run, step, Res.bind_ok] using success
        simpa only [scanSlotReloads, List.foldr_cons, skip, Bool.false_eq_true, ite_false] using
          ih (previousSlotStoreAgrees_of_step step) tail

/-- A dropped operation is one of the ordinary frame-slot load forms. -/
theorem droppedSlotReload_is_load (skip : dropsSlotReload previous op = true) :
    ∃ r n, op = .ld r (.slot n) := by
  unfold dropsSlotReload at skip
  split at skip
  · exact ⟨_, _, rfl⟩
  · contradiction

/-- Removing these loads preserves successful states and the exact abort
result of any straight-line sequence in the abstract data machine. -/
theorem compactSlotReloads_sound (ops : List M) (m : Mach) :
    run (compactSlotReloads ops) m = run ops m :=
  compactSlotReloadsFrom_sound ops none m (by intro _ _ impossible; contradiction)

/-! ## The instruction-selection table -/

def Kind.sign : Kind → Sign
  | .i64 => .s
  | _ => .u
def Kind.mask : Kind → Option Int
  | .u8 => some 255
  | .u32 => some 4294967295
  | _ => none

def binary (a b : Nat) (body : List M) (d : Nat) : List M :=
  ([.ld .r0 (.slot a), .ld .r1 (.slot b)] : List M) ++ body ++ [.st (.slot d) .r0]

def rangeCheck (k : Kind) (i : M) : List M :=
  match k.mask with
  | some mask => [i, .imm .r2 mask, .trapgtu]
  | none => [i]

/-- `select` in `src/verified_codegen/machine.rs`, row by row. -/
def select : Lir → List M
  | .const d v => [.imm .r0 (enc v), .st (.slot d) .r0]
  | .move d a => [.ld .r0 (.slot a), .st (.slot d) .r0]
  | .arith op k d a b =>
      let body := match op with
        | .add => rangeCheck k (.addchk k.sign)
        | .sub => [.subchk k.sign]
        | .mul => rangeCheck k (.mulchk k.sign)
        | .div => if k = .i64 then [.trapzero, .trapdivovf, .div k.sign]
                  else [.trapzero, .div k.sign]
        | .rem => [.trapzero, .rem k.sign]
      binary a b body d
  | .wrapping op k d a b =>
      let body := match k.mask with
        | some mask => [.wrap op, .imm .r2 mask, .andr2]
        | none => [.wrap op]
      binary a b body d
  | .bitwise op _ d a b => binary a b [.bit op] d
  | .neg k d a => [.ld .r0 (.slot a), .negchk k.sign, .st (.slot d) .r0]
  | .not d a => [.ld .r0 (.slot a), .xorone, .st (.slot d) .r0]
  | .compare c k d a b => binary a b [.cmp c k.sign] d
  | .farith op d a b => binary a b [.fop op] d
  | .fneg d a => [.ld .r0 (.slot a), .fneg, .st (.slot d) .r0]
  | .fcompare c d a b => binary a b [.fcmp c] d
  | .storeOut i src => [.ld .r0 (.slot src), .st (.out i) .r0]
  | .loadOut d i | .readOut d i _ => [.ld .r0 (.out i), .st (.slot d) .r0]
  | .loadIn d i => [.ld .r0 (.inn i), .st (.slot d) .r0]
  | .storeIn i src => [.ld .r0 (.slot src), .st (.inn i) .r0]
  | .branchZero c t => [.ld .r0 (.slot c), .bz t]
  | .jump l => [.jmp l]
  | .label l => [.label l]
  | .call l => [.call l]
  | .enter n => [.enter n]
  | .ret => [.leave]
  | .trap f => [.trap f]
  | .loadPtr d p off _ => [.ld .r1 (.slot p), .ldh off, .st (.slot d) .r0]
  | .storePtr p off src => [.ld .r1 (.slot p), .ld .r0 (.slot src), .sth off]
  | .scope o d => [.scope o d]

/-- Keep one compacted instruction chunk per source row, including empty
rows. The compiler's labels and scope markers still break reload adjacency. -/
def compactSelectedRowsFrom (previous : Option M) (rows : List Lir) : List (List M) :=
  rows.foldr (fun row rest prior =>
    let selected := scanSlotReloads prior (select row)
    selected.2 :: rest selected.1) (fun _ => []) previous

def compactSelectedRows (rows : List Lir) : List (List M) :=
  compactSelectedRowsFrom none rows

theorem compactSelectedRows_length (rows : List Lir) (previous : Option M) :
    (compactSelectedRowsFrom previous rows).length = rows.length := by
  induction rows generalizing previous with
  | nil => rfl
  | cons row rest ih =>
    change ((scanSlotReloads previous (select row)).2 ::
      compactSelectedRowsFrom (scanSlotReloads previous (select row)).1 rest).length = _
    simp [ih]

theorem compactSelectedRows_flatten (rows : List Lir) (previous : Option M) :
    (compactSelectedRowsFrom previous rows).flatten = compactSlotReloadsFrom previous (rows.flatMap select) := by
  induction rows generalizing previous with
  | nil => rfl
  | cons row rest ih =>
    change (scanSlotReloads previous (select row)).2 ++
      (compactSelectedRowsFrom (scanSlotReloads previous (select row)).1 rest).flatten =
        (scanSlotReloads previous (select row ++ rest.flatMap select)).2
    rw [ih, scanSlotReloads_append]
    rfl

theorem compactSelectedRows_sound (rows : List Lir) (m : Mach) :
    run (compactSelectedRows rows).flatten m = run (rows.flatMap select) m := by
  rw [compactSelectedRows, compactSelectedRows_flatten]
  exact compactSlotReloads_sound _ m

theorem compactSelectedRows_lookup (lookup : rows[pc]? = some row) (previous : Option M) :
    (compactSelectedRowsFrom previous rows)[pc]? =
      some (compactSlotReloadsFrom (scanSlotReloads previous ((rows.take pc).flatMap select)).1
        (select row)) := by
  induction rows generalizing pc previous with
  | nil => cases pc <;> contradiction
  | cons first rest ih =>
    cases pc with
    | zero =>
      have same : first = row := Option.some.inj lookup
      subst first
      rfl
    | succ pc =>
      have restLookup : rest[pc]? = some row := lookup
      change (compactSelectedRowsFrom (scanSlotReloads previous (select first)).1 rest)[pc]? = _
      rw [ih restLookup]
      simp only [List.take_succ_cons, List.flatMap_cons, scanSlotReloads_append]

/-! ## The simulation relation and the theorem -/

/-- Every frame word holds the encoding of the slot IR value. Registers are
scratch: no value lives in a register between rows. -/
def Rel (s : Store) (m : Mach) : Prop := ∀ l, m.mem l = enc (s l)

def Sim : Res Store → Res Mach → Prop
  | .ok s, .ok m => Rel s m
  | .abort f, .abort g => f = g
  | _, _ => False

/-- The operand typing a row relies on (the checker's guarantee, not proved
here): integer operands lie in their kind's range, booleans are 0 or 1. -/
def Typed : Lir → Store → Prop
  | .arith _ k _ a b, s => k ≠ .bool ∧ InRange k (s (.slot a)) ∧ InRange k (s (.slot b))
  | .wrapping _ k _ a b, s => k ≠ .bool ∧ InRange k (s (.slot a)) ∧ InRange k (s (.slot b))
  | .bitwise _ k _ a b, s => k ≠ .bool ∧ InRange k (s (.slot a)) ∧ InRange k (s (.slot b))
  | .neg k _ a, s => k ≠ .bool ∧ InRange k (s (.slot a))
  | .not _ a, s => InRange .bool (s (.slot a))
  | .compare _ k _ a b, s => InRange k (s (.slot a)) ∧ InRange k (s (.slot b))
  | _, _ => True

/-- Rows whose effect is on data (everything except labels, jumps, calls,
prologue, epilogue and the branch, which `select_branch` covers). -/
def DataRow : Lir → Prop
  | .branchZero .. | .jump _ | .label _ | .call _ | .enter _ | .ret => False
  | _ => True

/-! ### Word lemmas -/

theorem toS_enc (k : Kind) (v : Int) (h : InRange k v) (hk : k ≠ .bool) :
    (k.sign = .s → toS (enc v) = v) ∧ (k.sign = .u → enc v = v) := by
  cases k <;> simp only [InRange, Kind.lo, Kind.hi] at h <;>
    simp_all [Kind.sign, toS, enc, W, H] <;> first | omega | (split <;> omega)

theorem enc_upd (s : Store) (m : Mach) (h : Rel s m) (l : Loc) (v w : Int)
    (hw : w = enc v) : Rel (upd s l v) { m with mem := upd m.mem l w } := by
  intro l'
  by_cases hl : l' = l <;> simp [upd, hl, hw, h l']

theorem enc_idem (v : Int) : enc (enc v) = enc v := by
  unfold enc W; omega

theorem WordRead.enc_value (mode : WordRead) (v : Int) :
    enc (mode.value v) = enc v := by
  cases mode with
  | raw => rfl
  | unsigned => exact enc_idem v
  | signed =>
    simp only [WordRead.value, toS]
    split
    · exact enc_idem v
    · unfold enc W
      omega

/-- A product overflows the signed range iff its low word, read signed,
differs from it. -/
theorem toS_mod_eq (p : Int) : toS (p % W) = p ↔ InRange .i64 p := by
  simp only [toS, InRange, Kind.lo, Kind.hi, W, H]; split <;> omega

theorem tdiv_fits_i64 (x y : Int) (hx : InRange .i64 x) (hy : y ≠ 0) :
    InRange .i64 (x.tdiv y) ↔ ¬ (x = -H ∧ y = -1) := by
  simp only [InRange, Kind.lo, Kind.hi, H] at *
  constructor
  · intro h ⟨h1, h2⟩
    subst h1; subst h2
    have : Int.tdiv (-9223372036854775808) (-1) = 9223372036854775808 := by decide
    omega
  · intro hn
    have hle := Int.natAbs_tdiv_le_natAbs x y
    by_cases hxa : x.natAbs < 9223372036854775808
    · omega
    · have hxm : x = -9223372036854775808 := by omega
      by_cases hy1 : y = 1
      · subst hy1; simp [Int.tdiv_one]; omega
      · have hyn : y ≠ -1 := fun h => hn ⟨hxm, h⟩
        have hq := Int.natAbs_tdiv x y
        have hb : 1 < y.natAbs := by omega
        have hlt := @Nat.div_lt_self x.natAbs y.natAbs (by omega) hb
        have : (x.tdiv y).natAbs < 9223372036854775808 := by
          rw [hq]; show x.natAbs / y.natAbs < _; omega
        omega

theorem tdiv_fits_u (k : Kind) (x y : Int) (hk : k.sign = .u) (hb : k ≠ .bool)
    (hx : InRange k x) (hy : InRange k y) : InRange k (x.tdiv y) := by
  have hle := Int.natAbs_tdiv_le_natAbs x y
  cases k <;> simp only [InRange, Kind.lo, Kind.hi, Kind.sign] at * <;>
    first
    | contradiction
    | (have hn := Int.tdiv_nonneg (a := x) (b := y) (by omega) (by omega); omega)

theorem tdiv_nonneg_eq {x : Int} (y : Int) (h : 0 ≤ x) : x.tdiv y = x / y := by
  simp [Int.tdiv_eq_ediv, h]
theorem tmod_nonneg_eq {x : Int} (y : Int) (h : 0 ≤ x) : x.tmod y = x % y := by
  simp [Int.tmod_eq_emod, h]

theorem tmod_neg_one (x : Int) : x.tmod (-1) = 0 := by simp [Int.tmod_eq_emod]

theorem toS_mod_i64 (x : Int) (h : -9223372036854775808 ≤ x ∧ x ≤ 9223372036854775807) :
    toS (x % 18446744073709551616) = x := by
  simp only [toS, H, W]; split <;> omega

theorem fword_enc (f : Float) : fword f = enc (fword f) := by
  have := f.toBits.toNat_lt
  simp only [fword, enc, W, Int.ofNat_eq_natCast]; omega

theorem fbits_enc (x : Int) : fbits (enc x) = fbits x := by
  simp only [fbits, enc_idem]

theorem bitOp_lt (n : Nat) (op : BitOp) (x y : Nat) (hx : x < 2 ^ n) (hy : y < 2 ^ n) :
    bitOp op x y < 2 ^ n := by
  cases op
  · exact Nat.and_lt_two_pow x hy
  · exact Nat.or_lt_two_pow hx hy
  · exact Nat.xor_lt_two_pow hx hy

theorem enc_toNat_lt (v : Int) : (enc v).toNat < 2 ^ 64 := by
  unfold enc W; omega

/-- A bitwise result is the encoding of the slot IR value. -/
theorem enc_bitwise (k : Kind) (n : Nat) (h : n < 2 ^ 64) :
    enc (match k with | .i64 => toS (Int.ofNat n) | _ => Int.ofNat n) = Int.ofNat n := by
  cases k <;> simp only [enc, toS, W, H, Int.ofNat_eq_natCast] <;>
    first | omega | (by_cases hn : (n : Int) < 9223372036854775808 <;> simp [hn] <;> omega)

/-! ### Row theorems -/

section Rows
variable (s : Store) (m : Mach) (hR : Rel s m)
include hR

theorem sim_const (d : Nat) (v : Int) :
    Sim (lirStep (.const d v) s) (run (select (.const d v)) m) := by
  simp only [lirStep, select, run, Mach.step, setReg, Sim]
  exact enc_upd s _ hR _ _ _ (by simp)

theorem sim_move (d a : Nat) :
    Sim (lirStep (.move d a) s) (run (select (.move d a)) m) := by
  simp only [lirStep, select, run, Mach.step, setReg, Sim]
  exact enc_upd s _ hR _ _ _ (by simp [hR (.slot a)])

theorem sim_storeOut (i a : Nat) :
    Sim (lirStep (.storeOut i a) s) (run (select (.storeOut i a)) m) := by
  simp only [lirStep, select, run, Mach.step, setReg, Sim]
  exact enc_upd s _ hR _ _ _ (by simp [hR (.slot a)])

theorem sim_loadOut (d i : Nat) :
    Sim (lirStep (.loadOut d i) s) (run (select (.loadOut d i)) m) := by
  simp only [lirStep, select, run, Mach.step, setReg, Sim]
  exact enc_upd s _ hR _ _ _ (by simp [hR (.out i)])

theorem sim_loadIn (d i : Nat) :
    Sim (lirStep (.loadIn d i) s) (run (select (.loadIn d i)) m) := by
  simp only [lirStep, select, run, Mach.step, setReg, Sim]
  exact enc_upd s _ hR _ _ _ (by simp [hR (.inn i)])

theorem sim_storeIn (i a : Nat) :
    Sim (lirStep (.storeIn i a) s) (run (select (.storeIn i a)) m) := by
  simp only [lirStep, select, run, Mach.step, setReg, Sim]
  exact enc_upd s _ hR _ _ _ (by simp [hR (.slot a)])

theorem sim_scope (o d : Nat) :
    Sim (lirStep (.scope o d) s) (run (select (.scope o d)) m) := by
  simp only [lirStep, select, run, Mach.step, Sim, Res.bind]
  exact hR

omit hR in
theorem sim_trap (f : Failure) :
    Sim (lirStep (.trap f) s) (run (select (.trap f)) m) := by
  simp [lirStep, select, run, Mach.step, Sim]

theorem sim_loadPtr (d p off : Nat) (mode : WordRead) :
    Sim (lirStep (.loadPtr d p off mode) s) (run (select (.loadPtr d p off mode)) m) := by
  simp only [lirStep, select, run, Mach.step, setReg, Sim]
  exact enc_upd s _ hR _ _ _ (by simp [hR (.slot p), hR (.heap _), WordRead.enc_value])

theorem rel_st (l : Loc) (v w : Int) (r : Reg → Int) (hw : w = enc v) :
    Rel (upd s l v) { mem := upd m.mem l w, reg := r } := by
  intro l'
  by_cases hl : l' = l <;> simp [upd, hl, hw, hR l']

theorem sim_storePtr (p off src : Nat) :
    Sim (lirStep (.storePtr p off src) s) (run (select (.storePtr p off src)) m) := by
  simp only [lirStep, select, run, Mach.step, setReg, Sim]
  simp only [Res.bind_ok, ite_true]
  rw [hR (.slot p)]
  exact rel_st s m hR _ _ _ _ (hR (.slot src))

omit hR in
private theorem fits_true {k : Kind} {v : Int} (h : k.lo ≤ v ∧ v ≤ k.hi) : fits k v = true :=
  decide_eq_true h

omit hR in
private theorem fits_false {k : Kind} {v : Int} (h : ¬(k.lo ≤ v ∧ v ≤ k.hi)) : fits k v = false :=
  decide_eq_false h

omit hR in
private theorem reg_ne_01 : (Reg.r0 = Reg.r1) = False := by decide
omit hR in
private theorem reg_ne_02 : (Reg.r0 = Reg.r2) = False := by decide
omit hR in
private theorem reg_ne_10 : (Reg.r1 = Reg.r0) = False := by decide
omit hR in
private theorem reg_ne_12 : (Reg.r1 = Reg.r2) = False := by decide
omit hR in
private theorem reg_ne_20 : (Reg.r2 = Reg.r0) = False := by decide

private theorem sim_maskTail_u (k : Kind) (d : Nat) (v : Int) (r : Reg → Int)
    (hm : k = .u8 ∨ k = .u32 ∨ k = .u64) (hnn : 0 ≤ v) (hW : v < 18446744073709551616)
    (hr0 : r .r0 = v) :
    Sim ((if fits k v = true then Res.ok v else Res.abort .overflow).bind fun w => Res.ok (upd s (.slot d) w))
      (run ((match k.mask with | some mask => [.imm .r2 mask, .trapgtu] | none => []) ++ [.st (.slot d) .r0])
        { mem := m.mem, reg := r }) := by
  rcases hm with rfl | rfl | rfl
  · simp only [Kind.mask, run, List.cons_append, List.nil_append, Mach.step, setReg,
      Res.bind_ok, hr0, reg_ne_02, ite_false, ite_true]
    by_cases hv : v ≤ 255
    · have hf : fits .u8 v = true := fits_true (by simp only [Kind.lo, Kind.hi]; omega)
      have hng : ¬(v > 255) := by omega
      simp only [hf, hng, ite_true, ite_false, Res.bind_ok, reg_ne_02, hr0, Sim]
      exact rel_st s m hR (.slot d) v v _ (by simp only [enc, W]; omega)
    · have hf : fits .u8 v = false := fits_false (by simp only [Kind.lo, Kind.hi]; omega)
      have hgt : v > 255 := by omega
      simp only [hf, hgt, ite_true, ite_false, Bool.false_eq_true, Res.bind_abort, Sim]
  · simp only [Kind.mask, run, List.cons_append, List.nil_append, Mach.step, setReg,
      Res.bind_ok, hr0, reg_ne_02, ite_false, ite_true]
    by_cases hv : v ≤ 4294967295
    · have hf : fits .u32 v = true := fits_true (by simp only [Kind.lo, Kind.hi]; omega)
      have hng : ¬(v > 4294967295) := by omega
      simp only [hf, hng, ite_true, ite_false, Res.bind_ok, reg_ne_02, hr0, Sim]
      exact rel_st s m hR (.slot d) v v _ (by simp only [enc, W]; omega)
    · have hf : fits .u32 v = false := fits_false (by simp only [Kind.lo, Kind.hi]; omega)
      have hgt : v > 4294967295 := by omega
      simp only [hf, hgt, ite_true, ite_false, Bool.false_eq_true, Res.bind_abort, Sim]
  · simp only [Kind.mask, List.nil_append, run, Mach.step, Res.bind_ok, hr0, Sim]
    have hf : fits .u64 v = true := fits_true (by simp only [Kind.lo, Kind.hi]; omega)
    simp only [hf, ite_true]
    exact rel_st s m hR (.slot d) v v _ (by simp only [enc, W]; omega)

private theorem sim_add_u (k : Kind) (d a b : Nat)
    (hm : k = .u8 ∨ k = .u32 ∨ k = .u64) (ha : InRange k (s (.slot a))) (hb : InRange k (s (.slot b))) :
    Sim (lirStep (.arith .add k d a b) s) (run (select (.arith .add k d a b)) m) := by
  have hma := hR (.slot a); have hmb := hR (.slot b)
  have ⟨hx0, hxW, hy0, hyW⟩ : 0 ≤ s (.slot a) ∧ s (.slot a) < 18446744073709551616 ∧
      0 ≤ s (.slot b) ∧ s (.slot b) < 18446744073709551616 := by
    rcases hm with rfl | rfl | rfl <;> (simp only [InRange, Kind.lo, Kind.hi] at ha hb; omega)
  have hks : k.sign = .u := by rcases hm with rfl | rfl | rfl <;> rfl
  have hx_mod : s (.slot a) % 18446744073709551616 = s (.slot a) := by omega
  have hy_mod : s (.slot b) % 18446744073709551616 = s (.slot b) := by omega
  have hrc : rangeCheck k (.addchk .u) = .addchk .u :: (match k.mask with | some mask => [.imm .r2 mask, .trapgtu] | none => []) := by
    cases k <;> rfl
  simp only [lirStep, checkedArith, select, binary, hks, hrc, run, List.cons_append, List.nil_append,
    Mach.step, setReg, Res.bind_ok, hma, hmb, enc, W, hx_mod, hy_mod, reduceCtorEq, ite_false, ite_true]
  by_cases hovf : s (.slot a) + s (.slot b) ≥ 18446744073709551616
  · have hf : fits k (s (.slot a) + s (.slot b)) = false :=
      fits_false (by rcases hm with rfl | rfl | rfl <;> (simp only [Kind.lo, Kind.hi]; omega))
    simp only [hovf, hf, ite_true, ite_false, Bool.false_eq_true, Res.bind_abort, Sim]
  · simp only [hovf, ite_false, Res.bind_ok]
    have hsm : (s (.slot a) + s (.slot b)) % 18446744073709551616 = s (.slot a) + s (.slot b) := by omega
    rw [hsm]
    exact sim_maskTail_u s m hR k d (s (.slot a) + s (.slot b)) _ hm (by omega) (by omega) rfl

private theorem sim_arith_add (k : Kind) (d a b : Nat) (ht : Typed (.arith .add k d a b) s) :
    Sim (lirStep (.arith .add k d a b) s) (run (select (.arith .add k d a b)) m) := by
  obtain ⟨hk, ha, hb⟩ := ht
  cases k with
  | bool => contradiction
  | u8 => exact sim_add_u s m hR .u8 d a b (.inl rfl) ha hb
  | u32 => exact sim_add_u s m hR .u32 d a b (.inr (.inl rfl)) ha hb
  | u64 => exact sim_add_u s m hR .u64 d a b (.inr (.inr rfl)) ha hb
  | i64 =>
    have hma := hR (.slot a); have hmb := hR (.slot b)
    simp only [InRange, Kind.lo, Kind.hi, H] at ha hb
    simp only [lirStep, checkedArith, select, binary, rangeCheck, Kind.mask, Kind.sign, run,
      List.cons_append, List.nil_append, Mach.step, setReg, Res.bind_ok,
      hma, hmb, neg?, enc, W, H, reduceCtorEq, ite_false, ite_true]
    generalize s (.slot a) = x at *
    generalize s (.slot b) = y at *
    have hsum : (x % 18446744073709551616 + y % 18446744073709551616) % 18446744073709551616 =
        (x + y) % 18446744073709551616 := by omega
    rw [hsum]
    by_cases hfit : -9223372036854775808 ≤ x + y ∧ x + y ≤ 9223372036854775807
    · have hf : fits .i64 (x + y) = true := fits_true (by simp only [Kind.lo, Kind.hi, H]; exact hfit)
      have hno : ¬((decide (9223372036854775808 ≤ x % 18446744073709551616) =
            decide (9223372036854775808 ≤ y % 18446744073709551616)) ∧
          decide (9223372036854775808 ≤ (x + y) % 18446744073709551616) ≠
            decide (9223372036854775808 ≤ x % 18446744073709551616)) := by
        intro ⟨h1, h2⟩
        simp only [ne_eq, decide_eq_decide] at h1 h2
        omega
      simp only [hf, ite_true, Res.bind_ok]
      rw [ite_eq_right hno]
      simp only [Res.bind_ok, ite_true, Sim]
      exact rel_st s m hR (.slot d) (x + y) _ _ (by simp only [enc, W])
    · have hf : fits .i64 (x + y) = false := fits_false (by simp only [Kind.lo, Kind.hi, H]; exact hfit)
      have hyes : (decide (9223372036854775808 ≤ x % 18446744073709551616) =
            decide (9223372036854775808 ≤ y % 18446744073709551616)) ∧
          decide (9223372036854775808 ≤ (x + y) % 18446744073709551616) ≠
            decide (9223372036854775808 ≤ x % 18446744073709551616) := by
        constructor <;> (simp only [ne_eq, decide_eq_decide]; omega)
      simp only [hf, Bool.false_eq_true, ite_false, Res.bind_abort]
      rw [ite_eq_left hyes]
      simp only [Res.bind_abort, Sim]

private theorem sim_sub_u (k : Kind) (d a b : Nat)
    (hm : k = .u8 ∨ k = .u32 ∨ k = .u64) (ha : InRange k (s (.slot a))) (hb : InRange k (s (.slot b))) :
    Sim (lirStep (.arith .sub k d a b) s) (run (select (.arith .sub k d a b)) m) := by
  have hma := hR (.slot a); have hmb := hR (.slot b)
  have ⟨hx0, hxW, hy0, hyW⟩ : 0 ≤ s (.slot a) ∧ s (.slot a) < 18446744073709551616 ∧
      0 ≤ s (.slot b) ∧ s (.slot b) < 18446744073709551616 := by
    rcases hm with rfl | rfl | rfl <;> (simp only [InRange, Kind.lo, Kind.hi] at ha hb; omega)
  have hks : k.sign = .u := by rcases hm with rfl | rfl | rfl <;> rfl
  have hx_mod : s (.slot a) % 18446744073709551616 = s (.slot a) := by omega
  have hy_mod : s (.slot b) % 18446744073709551616 = s (.slot b) := by omega
  simp only [lirStep, checkedArith, select, binary, hks, run, List.cons_append, List.nil_append,
    Mach.step, setReg, Res.bind_ok, hma, hmb, enc, W, hx_mod, hy_mod, reduceCtorEq, ite_false, ite_true]
  by_cases hlt : s (.slot a) < s (.slot b)
  · have hf : fits k (s (.slot a) - s (.slot b)) = false :=
      fits_false (by rcases hm with rfl | rfl | rfl <;> (simp only [Kind.lo, Kind.hi]; omega))
    simp only [hlt, hf, ite_true, ite_false, Bool.false_eq_true, Res.bind_abort, Sim]
  · have hf : fits k (s (.slot a) - s (.slot b)) = true :=
      fits_true (by rcases hm with rfl | rfl | rfl <;> (simp only [InRange, Kind.lo, Kind.hi] at ha hb ⊢; omega))
    simp only [hlt, hf, ite_false, ite_true, Res.bind_ok, Sim]
    exact rel_st s m hR (.slot d) (s (.slot a) - s (.slot b)) _ _ (by simp only [enc, W])

private theorem sim_arith_sub (k : Kind) (d a b : Nat) (ht : Typed (.arith .sub k d a b) s) :
    Sim (lirStep (.arith .sub k d a b) s) (run (select (.arith .sub k d a b)) m) := by
  obtain ⟨hk, ha, hb⟩ := ht
  cases k with
  | bool => contradiction
  | u8 => exact sim_sub_u s m hR .u8 d a b (.inl rfl) ha hb
  | u32 => exact sim_sub_u s m hR .u32 d a b (.inr (.inl rfl)) ha hb
  | u64 => exact sim_sub_u s m hR .u64 d a b (.inr (.inr rfl)) ha hb
  | i64 =>
    have hma := hR (.slot a); have hmb := hR (.slot b)
    simp only [InRange, Kind.lo, Kind.hi, H] at ha hb
    simp only [lirStep, checkedArith, select, binary, Kind.sign, run,
      List.cons_append, List.nil_append, Mach.step, setReg, Res.bind_ok,
      hma, hmb, neg?, enc, W, H, reduceCtorEq, ite_false, ite_true]
    generalize s (.slot a) = x at *
    generalize s (.slot b) = y at *
    have hdiff : (x % 18446744073709551616 - y % 18446744073709551616) % 18446744073709551616 =
        (x - y) % 18446744073709551616 := by omega
    rw [hdiff]
    by_cases hfit : -9223372036854775808 ≤ x - y ∧ x - y ≤ 9223372036854775807
    · have hf : fits .i64 (x - y) = true := fits_true (by simp only [Kind.lo, Kind.hi, H]; exact hfit)
      have hno : ¬((decide (9223372036854775808 ≤ x % 18446744073709551616) ≠
            decide (9223372036854775808 ≤ y % 18446744073709551616)) ∧
          decide (9223372036854775808 ≤ (x - y) % 18446744073709551616) ≠
            decide (9223372036854775808 ≤ x % 18446744073709551616)) := by
        intro ⟨h1, h2⟩
        simp only [ne_eq, decide_eq_decide] at h1 h2
        omega
      simp only [hf, ite_true, Res.bind_ok]
      rw [ite_eq_right hno]
      simp only [Res.bind_ok, ite_true, Sim]
      exact rel_st s m hR (.slot d) (x - y) _ _ (by simp only [enc, W])
    · have hf : fits .i64 (x - y) = false := fits_false (by simp only [Kind.lo, Kind.hi, H]; exact hfit)
      have hyes : (decide (9223372036854775808 ≤ x % 18446744073709551616) ≠
            decide (9223372036854775808 ≤ y % 18446744073709551616)) ∧
          decide (9223372036854775808 ≤ (x - y) % 18446744073709551616) ≠
            decide (9223372036854775808 ≤ x % 18446744073709551616) := by
        constructor <;> (simp only [ne_eq, decide_eq_decide]; omega)
      simp only [hf, Bool.false_eq_true, ite_false, Res.bind_abort]
      rw [ite_eq_left hyes]
      simp only [Res.bind_abort, Sim]

private theorem sim_mul_u (k : Kind) (d a b : Nat)
    (hm : k = .u8 ∨ k = .u32 ∨ k = .u64) (ha : InRange k (s (.slot a))) (hb : InRange k (s (.slot b))) :
    Sim (lirStep (.arith .mul k d a b) s) (run (select (.arith .mul k d a b)) m) := by
  have hma := hR (.slot a); have hmb := hR (.slot b)
  have ⟨hx0, hxW, hy0, hyW⟩ : 0 ≤ s (.slot a) ∧ s (.slot a) < 18446744073709551616 ∧
      0 ≤ s (.slot b) ∧ s (.slot b) < 18446744073709551616 := by
    rcases hm with rfl | rfl | rfl <;> (simp only [InRange, Kind.lo, Kind.hi] at ha hb; omega)
  have hks : k.sign = .u := by rcases hm with rfl | rfl | rfl <;> rfl
  have hx_mod : s (.slot a) % 18446744073709551616 = s (.slot a) := by omega
  have hy_mod : s (.slot b) % 18446744073709551616 = s (.slot b) := by omega
  have hrc : rangeCheck k (.mulchk .u) = .mulchk .u :: (match k.mask with | some mask => [.imm .r2 mask, .trapgtu] | none => []) := by
    cases k <;> rfl
  simp only [lirStep, checkedArith, select, binary, hks, hrc, run, List.cons_append, List.nil_append,
    Mach.step, setReg, Res.bind_ok, hma, hmb, enc, W, hx_mod, hy_mod, reduceCtorEq, ite_false, ite_true]
  have hp0 : 0 ≤ s (.slot a) * s (.slot b) := Int.mul_nonneg hx0 hy0
  generalize s (.slot a) * s (.slot b) = p at hp0 ⊢
  by_cases hovf : p / 18446744073709551616 ≠ 0
  · have hf : fits k p = false :=
      fits_false (by rcases hm with rfl | rfl | rfl <;> (simp only [Kind.lo, Kind.hi]; omega))
    rw [ite_eq_left hovf, show (if fits k p = true then Res.ok p else Res.abort .overflow) = Res.abort .overflow by simp [hf]]
    simp only [Res.bind_abort, Sim]
  · rw [ite_eq_right hovf]
    simp only [Res.bind_ok]
    have hpm : p % 18446744073709551616 = p := by omega
    rw [hpm]
    exact sim_maskTail_u s m hR k d p _ hm hp0 (by omega) rfl

private theorem sim_arith_mul (k : Kind) (d a b : Nat) (ht : Typed (.arith .mul k d a b) s) :
    Sim (lirStep (.arith .mul k d a b) s) (run (select (.arith .mul k d a b)) m) := by
  obtain ⟨hk, ha, hb⟩ := ht
  cases k with
  | bool => contradiction
  | u8 => exact sim_mul_u s m hR .u8 d a b (.inl rfl) ha hb
  | u32 => exact sim_mul_u s m hR .u32 d a b (.inr (.inl rfl)) ha hb
  | u64 => exact sim_mul_u s m hR .u64 d a b (.inr (.inr rfl)) ha hb
  | i64 =>
    have hma := hR (.slot a); have hmb := hR (.slot b)
    simp only [InRange, Kind.lo, Kind.hi, H] at ha hb
    simp only [lirStep, checkedArith, select, binary, rangeCheck, Kind.mask, Kind.sign, run,
      List.cons_append, List.nil_append, Mach.step, setReg, Res.bind_ok,
      hma, hmb, enc, W, reduceCtorEq, ite_false, ite_true]
    generalize s (.slot a) = x at *
    generalize s (.slot b) = y at *
    rw [toS_mod_i64 x ha, toS_mod_i64 y hb]
    generalize x * y = p at *
    by_cases hfit : -9223372036854775808 ≤ p ∧ p ≤ 9223372036854775807
    · have hf : fits .i64 p = true := fits_true (by simp only [Kind.lo, Kind.hi, H]; exact hfit)
      have hts : ¬(toS (p % 18446744073709551616) ≠ p) := by
        intro hne; exact hne ((toS_mod_eq p).2 (by simp only [InRange, Kind.lo, Kind.hi, H]; exact hfit))
      simp only [hf, ite_true, Res.bind_ok]
      rw [ite_eq_right hts]
      simp only [Res.bind_ok, reg_ne_02, ite_false, ite_true, Sim]
      exact rel_st s m hR (.slot d) p _ _ (by simp only [enc, W])
    · have hf : fits .i64 p = false := fits_false (by simp only [Kind.lo, Kind.hi, H]; exact hfit)
      have hts : toS (p % 18446744073709551616) ≠ p := by
        intro heq; exact hfit (by simpa only [InRange, Kind.lo, Kind.hi, H] using (toS_mod_eq p).1 heq)
      simp only [hf, Bool.false_eq_true, ite_false, Res.bind_abort]
      rw [ite_eq_left hts]
      simp only [Res.bind_abort, Sim]

private theorem sim_div_u (k : Kind) (d a b : Nat)
    (hm : k = .u8 ∨ k = .u32 ∨ k = .u64) (ha : InRange k (s (.slot a))) (hb : InRange k (s (.slot b))) :
    Sim (lirStep (.arith .div k d a b) s) (run (select (.arith .div k d a b)) m) := by
  have hma := hR (.slot a); have hmb := hR (.slot b)
  have hks : k.sign = .u := by rcases hm with rfl | rfl | rfl <;> rfl
  have hkb : k ≠ .bool := by rcases hm with rfl | rfl | rfl <;> decide
  have hki : k ≠ .i64 := by rcases hm with rfl | rfl | rfl <;> decide
  have hdu := tdiv_fits_u k (s (.slot a)) (s (.slot b)) hks hkb ha hb
  have ⟨hx0, hxW, hy0, hyW⟩ : 0 ≤ s (.slot a) ∧ s (.slot a) < 18446744073709551616 ∧
      0 ≤ s (.slot b) ∧ s (.slot b) < 18446744073709551616 := by
    rcases hm with rfl | rfl | rfl <;> (simp only [InRange, Kind.lo, Kind.hi] at ha hb; omega)
  have hx_mod : s (.slot a) % 18446744073709551616 = s (.slot a) := by omega
  have hy_mod : s (.slot b) % 18446744073709551616 = s (.slot b) := by omega
  simp only [lirStep, checkedArith, select, binary, hks, hki, run, List.cons_append, List.nil_append,
    Mach.step, setReg, Res.bind_ok, hma, hmb, enc, W, hx_mod, hy_mod, reduceCtorEq, ite_false]
  by_cases hbz : s (.slot b) = 0
  · simp only [hbz, ite_true, Res.bind_abort, Sim]
  · simp only [Res.bind_ite, hbz, ite_false, Res.bind_ok, reg_ne_01, reg_ne_10, reg_ne_02,
      ite_true, tdiv_nonneg_eq _ hx0]
    rw [tdiv_nonneg_eq _ hx0] at hdu
    have hf : fits k (s (.slot a) / s (.slot b)) = true := fits_true hdu
    simp only [hf, ite_true, Sim]
    have hq_mod : (s (.slot a) / s (.slot b)) % 18446744073709551616 = s (.slot a) / s (.slot b) := by
      rcases hm with rfl | rfl | rfl <;> (simp only [InRange, Kind.lo, Kind.hi] at hdu; omega)
    exact rel_st s m hR (.slot d) (s (.slot a) / s (.slot b)) _ _ (by simp only [enc, W, hq_mod])

private theorem sim_arith_div (k : Kind) (d a b : Nat) (ht : Typed (.arith .div k d a b) s) :
    Sim (lirStep (.arith .div k d a b) s) (run (select (.arith .div k d a b)) m) := by
  obtain ⟨hk, ha, hb⟩ := ht
  cases k with
  | bool => contradiction
  | u8 => exact sim_div_u s m hR .u8 d a b (.inl rfl) ha hb
  | u32 => exact sim_div_u s m hR .u32 d a b (.inr (.inl rfl)) ha hb
  | u64 => exact sim_div_u s m hR .u64 d a b (.inr (.inr rfl)) ha hb
  | i64 =>
    have hma := hR (.slot a); have hmb := hR (.slot b)
    have hdiv := tdiv_fits_i64 (s (.slot a)) (s (.slot b)) ha
    simp only [InRange, Kind.lo, Kind.hi, H] at ha hb hdiv
    simp only [lirStep, checkedArith, select, binary, Kind.sign, run, List.cons_append,
      List.nil_append, Mach.step, setReg, Res.bind_ok, hma, hmb, enc, W, H,
      Int.reduceSub, ite_true]
    generalize s (.slot a) = x at *
    generalize s (.slot b) = y at *
    by_cases hy0 : y = 0
    · simp only [hy0, Int.zero_emod, ite_true, Res.bind_abort, Sim]
    · have hyWn0 : y % 18446744073709551616 ≠ 0 := by omega
      simp only [Res.bind_ite, hy0, hyWn0, ite_false, Res.bind_ok,
        reg_ne_01, reg_ne_10, reg_ne_12, reg_ne_02, ite_true]
      by_cases hovf : x = -9223372036854775808 ∧ y = -1
      · obtain ⟨rfl, rfl⟩ := hovf
        simp only [show (-9223372036854775808 : Int).tdiv (-1) = 9223372036854775808 by decide,
          show fits .i64 9223372036854775808 = false by decide,
          show (-9223372036854775808 : Int) % 18446744073709551616 = 9223372036854775808 by decide,
          show (-1 : Int) % 18446744073709551616 = 18446744073709551615 by decide,
          and_self, ite_true, ite_false, Bool.false_eq_true, Res.bind_abort, Sim]
      · have hfit := (hdiv hy0).2 hovf
        have hf : fits .i64 (x.tdiv y) = true := fits_true (by simp only [Kind.lo, Kind.hi, H]; exact hfit)
        have hnot : ¬(x % 18446744073709551616 = 9223372036854775808 ∧
            y % 18446744073709551616 = 18446744073709551615) := by omega
        simp only [hf, hnot, ite_true, ite_false, false_or,
          toS_mod_i64 x ha, toS_mod_i64 y hb, Sim]
        exact rel_st s m hR (.slot d) (x.tdiv y) _ _ rfl

private theorem sim_rem_u (k : Kind) (d a b : Nat)
    (hm : k = .u8 ∨ k = .u32 ∨ k = .u64) (ha : InRange k (s (.slot a))) (hb : InRange k (s (.slot b))) :
    Sim (lirStep (.arith .rem k d a b) s) (run (select (.arith .rem k d a b)) m) := by
  have hma := hR (.slot a); have hmb := hR (.slot b)
  have hks : k.sign = .u := by rcases hm with rfl | rfl | rfl <;> rfl
  have ⟨hx0, hxW, hy0, hyW⟩ : 0 ≤ s (.slot a) ∧ s (.slot a) < 18446744073709551616 ∧
      0 ≤ s (.slot b) ∧ s (.slot b) < 18446744073709551616 := by
    rcases hm with rfl | rfl | rfl <;> (simp only [InRange, Kind.lo, Kind.hi] at ha hb; omega)
  have hx_mod : s (.slot a) % 18446744073709551616 = s (.slot a) := by omega
  have hy_mod : s (.slot b) % 18446744073709551616 = s (.slot b) := by omega
  simp only [lirStep, checkedArith, select, binary, hks, run, List.cons_append, List.nil_append,
    Mach.step, setReg, Res.bind_ok, hma, hmb, enc, W, hx_mod, hy_mod, reduceCtorEq, ite_false]
  by_cases hbz : s (.slot b) = 0
  · simp only [hbz, ite_true, Res.bind_abort, Sim]
  · simp only [Res.bind_ite, hbz, ite_false, Res.bind_ok, reg_ne_01, reg_ne_10, reg_ne_02,
      ite_true, tmod_nonneg_eq _ hx0, Sim]
    have hrm : s (.slot a) % s (.slot b) % 18446744073709551616 = s (.slot a) % s (.slot b) := by
      have h1 : 0 ≤ s (.slot a) % s (.slot b) := Int.emod_nonneg (s (.slot a)) hbz
      have h2 : s (.slot a) % s (.slot b) < s (.slot b) := Int.emod_lt_of_pos (s (.slot a)) (by omega)
      omega
    exact rel_st s m hR (.slot d) (s (.slot a) % s (.slot b)) _ _ (by simp only [enc, W, hrm])

private theorem sim_arith_rem (k : Kind) (d a b : Nat) (ht : Typed (.arith .rem k d a b) s) :
    Sim (lirStep (.arith .rem k d a b) s) (run (select (.arith .rem k d a b)) m) := by
  obtain ⟨hk, ha, hb⟩ := ht
  cases k with
  | bool => contradiction
  | u8 => exact sim_rem_u s m hR .u8 d a b (.inl rfl) ha hb
  | u32 => exact sim_rem_u s m hR .u32 d a b (.inr (.inl rfl)) ha hb
  | u64 => exact sim_rem_u s m hR .u64 d a b (.inr (.inr rfl)) ha hb
  | i64 =>
    have hma := hR (.slot a); have hmb := hR (.slot b)
    simp only [InRange, Kind.lo, Kind.hi, H] at ha hb
    simp only [lirStep, checkedArith, select, binary, Kind.sign, run, List.cons_append,
      List.nil_append, Mach.step, setReg, Res.bind_ok, hma, hmb, enc, W, reduceCtorEq, ite_false]
    generalize s (.slot a) = x at *
    generalize s (.slot b) = y at *
    by_cases hy0 : y = 0
    · simp only [hy0, Int.zero_emod, ite_true, Res.bind_abort, Sim]
    · have hyWn0 : y % 18446744073709551616 ≠ 0 := by omega
      simp only [Res.bind_ite, hy0, hyWn0, ite_false, Res.bind_ok,
        reg_ne_01, reg_ne_10, reg_ne_02, ite_true, toS_mod_i64 x ha, toS_mod_i64 y hb, Sim]
      by_cases hym : y = -1
      · subst hym
        simp only [ite_true, tmod_neg_one x]
        exact rel_st s m hR (.slot d) 0 _ _ (by simp only [enc, W]; rfl)
      · simp only [hym, ite_false]
        exact rel_st s m hR (.slot d) (x.tmod y) _ _ rfl

theorem sim_arith (op : ArithOp) (k : Kind) (d a b : Nat) (ht : Typed (.arith op k d a b) s) :
    Sim (lirStep (.arith op k d a b) s) (run (select (.arith op k d a b)) m) := by
  cases op with
  | add => exact sim_arith_add s m hR k d a b ht
  | sub => exact sim_arith_sub s m hR k d a b ht
  | mul => exact sim_arith_mul s m hR k d a b ht
  | div => exact sim_arith_div s m hR k d a b ht
  | rem => exact sim_arith_rem s m hR k d a b ht

private theorem sim_wrapping_u (op : WrapOp) (k : Kind) (d a b : Nat)
    (hm : k = .u8 ∨ k = .u32 ∨ k = .u64)
    (ha : InRange k (s (.slot a))) (hb : InRange k (s (.slot b))) :
    Sim (lirStep (.wrapping op k d a b) s) (run (select (.wrapping op k d a b)) m) := by
  have hma := hR (.slot a); have hmb := hR (.slot b)
  have ⟨hx0, hxW, hy0, hyW⟩ : 0 ≤ s (.slot a) ∧ s (.slot a) < 18446744073709551616 ∧
      0 ≤ s (.slot b) ∧ s (.slot b) < 18446744073709551616 := by
    rcases hm with rfl | rfl | rfl <;> (simp only [InRange, Kind.lo, Kind.hi] at ha hb; omega)
  have hx_mod : s (.slot a) % 18446744073709551616 = s (.slot a) := by omega
  have hy_mod : s (.slot b) % 18446744073709551616 = s (.slot b) := by omega
  rcases hm with rfl | rfl | rfl <;> cases op <;>
  · simp only [lirStep, select, binary, Kind.mask, run, List.cons_append, List.nil_append,
      Mach.step, setReg, Res.bind_ok, hma, hmb, enc, W, wrapInto, wrapOp, andMask, Kind.modulus,
      hx_mod, hy_mod, reduceCtorEq, ite_false, ite_true, Sim]
    exact rel_st s m hR _ _ _ _ (by simp only [enc, W]; omega)

theorem sim_wrapping (op : WrapOp) (k : Kind) (d a b : Nat)
    (ht : Typed (.wrapping op k d a b) s) :
    Sim (lirStep (.wrapping op k d a b) s) (run (select (.wrapping op k d a b)) m) := by
  obtain ⟨hk, ha, hb⟩ := ht
  cases k with
  | bool => contradiction
  | u8 => exact sim_wrapping_u s m hR op .u8 d a b (.inl rfl) ha hb
  | u32 => exact sim_wrapping_u s m hR op .u32 d a b (.inr (.inl rfl)) ha hb
  | u64 => exact sim_wrapping_u s m hR op .u64 d a b (.inr (.inr rfl)) ha hb
  | i64 =>
    have hma := hR (.slot a); have hmb := hR (.slot b)
    cases op with
    | add =>
      simp only [lirStep, select, binary, Kind.mask, run, List.cons_append, List.nil_append,
        Mach.step, setReg, Res.bind_ok, hma, hmb, enc, W, H, wrapInto, wrapOp, toS,
        reduceCtorEq, ite_false, ite_true, Sim]
      generalize s (.slot a) = x
      generalize s (.slot b) = y
      exact rel_st s m hR _ _ _ _ (by simp only [enc, W]; split <;> omega)
    | sub =>
      simp only [lirStep, select, binary, Kind.mask, run, List.cons_append, List.nil_append,
        Mach.step, setReg, Res.bind_ok, hma, hmb, enc, W, H, wrapInto, wrapOp, toS,
        reduceCtorEq, ite_false, ite_true, Sim]
      generalize s (.slot a) = x
      generalize s (.slot b) = y
      exact rel_st s m hR _ _ _ _ (by simp only [enc, W]; split <;> omega)
    | mul =>
      simp only [lirStep, select, binary, Kind.mask, run, List.cons_append, List.nil_append,
        Mach.step, setReg, Res.bind_ok, hma, hmb, enc, W, H, wrapInto, wrapOp, toS,
        reduceCtorEq, ite_false, ite_true, Sim]
      generalize s (.slot a) = x
      generalize s (.slot b) = y
      exact rel_st s m hR _ _ _ _ (by
        have hmul : (x % 18446744073709551616) * (y % 18446744073709551616) % 18446744073709551616 =
            (x * y) % 18446744073709551616 := (Int.mul_emod x y _).symm
        rw [hmul]; simp only [enc, W]; split <;> omega)

theorem sim_bitwise (op : BitOp) (k : Kind) (d a b : Nat) :
    Sim (lirStep (.bitwise op k d a b) s) (run (select (.bitwise op k d a b)) m) := by
  simp only [lirStep, select, binary, run, List.cons_append, List.nil_append,
    Mach.step, Res.bind, setReg, hR (.slot a), hR (.slot b), Sim]
  have hn := bitOp_lt 64 op _ _ (enc_toNat_lt (s (.slot a))) (enc_toNat_lt (s (.slot b)))
  exact rel_st s m hR _ _ _ _ (enc_bitwise k _ hn).symm

private theorem sim_neg_u (k : Kind) (d a : Nat)
    (hm : k = .u8 ∨ k = .u32 ∨ k = .u64) (ha : InRange k (s (.slot a))) :
    Sim (lirStep (.neg k d a) s) (run (select (.neg k d a)) m) := by
  have hma := hR (.slot a)
  have hks : k.sign = .u := by rcases hm with rfl | rfl | rfl <;> rfl
  have ⟨hx0, hxW⟩ : 0 ≤ s (.slot a) ∧ s (.slot a) < 18446744073709551616 := by
    rcases hm with rfl | rfl | rfl <;> (simp only [InRange, Kind.lo, Kind.hi] at ha; omega)
  have hx_mod : s (.slot a) % 18446744073709551616 = s (.slot a) := by omega
  simp only [lirStep, select, run, Res.bind_ok, Mach.step, setReg, hma, enc, W,
    hks, hx_mod, ite_true]
  by_cases hx0_eq : s (.slot a) = 0
  · have hf : fits k (-s (.slot a)) = true :=
      fits_true (by rcases hm with rfl | rfl | rfl <;> (simp only [Kind.lo, Kind.hi]; omega))
    simp only [hx0_eq, Int.neg_zero] at hf ⊢
    simp only [hf, ite_true, ne_eq, not_true_eq_false, ite_false, Res.bind_ok, Sim]
    exact rel_st s m hR (.slot d) 0 0 _ (by simp only [enc, W]; rfl)
  · have hf : fits k (-s (.slot a)) = false :=
      fits_false (by rcases hm with rfl | rfl | rfl <;> (simp only [Kind.lo, Kind.hi]; omega))
    simp only [hf, Bool.false_eq_true, ite_false]
    rw [ite_eq_left hx0_eq]
    simp only [Res.bind_abort, Sim]

theorem sim_neg (k : Kind) (d a : Nat) (ht : Typed (.neg k d a) s) :
    Sim (lirStep (.neg k d a) s) (run (select (.neg k d a)) m) := by
  obtain ⟨hk, ha⟩ := ht
  cases k with
  | bool => contradiction
  | u8 => exact sim_neg_u s m hR .u8 d a (.inl rfl) ha
  | u32 => exact sim_neg_u s m hR .u32 d a (.inr (.inl rfl)) ha
  | u64 => exact sim_neg_u s m hR .u64 d a (.inr (.inr rfl)) ha
  | i64 =>
    have hma := hR (.slot a)
    simp only [InRange, Kind.lo, Kind.hi, H] at ha
    simp only [lirStep, select, run, Res.bind_ok, Mach.step, setReg, hma, enc, W, H,
      Kind.sign, ite_true]
    generalize s (.slot a) = x at *
    by_cases hmin : x = -9223372036854775808
    · subst hmin
      simp only [show (-(-9223372036854775808 : Int)) = 9223372036854775808 by decide,
        show fits .i64 9223372036854775808 = false by decide,
        show (-9223372036854775808 : Int) % 18446744073709551616 = 9223372036854775808 by decide,
        ite_true, ite_false, Bool.false_eq_true, Res.bind_abort, Sim]
    · have hf : fits .i64 (-x) = true := fits_true (by simp only [Kind.lo, Kind.hi, H]; omega)
      have hne : x % 18446744073709551616 ≠ 9223372036854775808 := by omega
      simp only [hf, hne, ite_true, ite_false, Res.bind_ok, Sim]
      exact rel_st s m hR _ _ _ _ (by simp only [enc, W]; omega)

theorem sim_not (d a : Nat) (ht : Typed (.not d a) s) :
    Sim (lirStep (.not d a) s) (run (select (.not d a)) m) := by
  have hma := hR (.slot a)
  simp only [Typed, InRange, Kind.lo, Kind.hi] at ht
  simp only [lirStep, select, run, Res.bind_ok, Mach.step, setReg, hma, enc, W, ite_true, Sim]
  generalize s (.slot a) = x at *
  split <;> exact rel_st s m hR _ _ _ _ (by simp only [enc, W]; omega)

theorem sim_compare (c : Cond) (k : Kind) (d a b : Nat) (ht : Typed (.compare c k d a b) s) :
    Sim (lirStep (.compare c k d a b) s) (run (select (.compare c k d a b)) m) := by
  obtain ⟨ha, hb⟩ := ht
  have hma := hR (.slot a); have hmb := hR (.slot b)
  cases k with
  | i64 =>
    simp only [InRange, Kind.lo, Kind.hi, H] at ha hb
    simp only [lirStep, select, binary, run, List.cons_append, List.nil_append,
      Mach.step, setReg, Res.bind_ok, hma, hmb, enc, W, Kind.sign,
      reduceCtorEq, ite_false, ite_true, Sim]
    rw [toS_mod_i64 _ ha, toS_mod_i64 _ hb]
    exact rel_st s m hR _ _ _ _ (by simp only [enc, W]; split <;> omega)
  | bool | u8 | u32 | u64 =>
    simp only [InRange, Kind.lo, Kind.hi] at ha hb
    have hxW : s (.slot a) % 18446744073709551616 = s (.slot a) := by omega
    have hyW : s (.slot b) % 18446744073709551616 = s (.slot b) := by omega
    simp only [lirStep, select, binary, run, List.cons_append, List.nil_append,
      Mach.step, setReg, Res.bind_ok, hma, hmb, enc, W, Kind.sign, hxW, hyW,
      reduceCtorEq, ite_false, ite_true, Sim]
    exact rel_st s m hR _ _ _ _ (by simp only [enc, W]; split <;> omega)

theorem sim_farith (op : FloatOp) (d a b : Nat) :
    Sim (lirStep (.farith op d a b) s) (run (select (.farith op d a b)) m) := by
  simp only [lirStep, select, binary, run, List.cons_append, List.nil_append]
  simp [Mach.step, setReg, hR (.slot a), hR (.slot b), fbits_enc, Sim]
  exact rel_st s m hR _ _ _ _ (fword_enc _)

theorem sim_fneg (d a : Nat) :
    Sim (lirStep (.fneg d a) s) (run (select (.fneg d a)) m) := by
  simp only [lirStep, select, run]
  simp [Mach.step, setReg, hR (.slot a), fbits_enc, Sim]
  exact rel_st s m hR _ _ _ _ (fword_enc _)

theorem sim_fcompare (c : Cond) (d a b : Nat) :
    Sim (lirStep (.fcompare c d a b) s) (run (select (.fcompare c d a b)) m) := by
  simp only [lirStep, select, binary, run, List.cons_append, List.nil_append]
  simp [Mach.step, setReg, hR (.slot a), hR (.slot b), fbits_enc, Sim]
  exact rel_st s m hR _ _ _ _ (by simp only [enc, W]; split <;> omega)

end Rows

/-! ### The table -/

/-- Forward simulation for every data row of the instruction-selection
table: related states stay related, and failures agree. -/
theorem select_simulates (r : Lir) (s : Store) (m : Mach) (hR : Rel s m) (hd : DataRow r)
    (ht : Typed r s) : Sim (lirStep r s) (run (select r) m) := by
  cases r with
  | const d v => exact sim_const s m hR d v
  | move d a => exact sim_move s m hR d a
  | arith op k d a b => exact sim_arith s m hR op k d a b ht
  | wrapping op k d a b => exact sim_wrapping s m hR op k d a b ht
  | bitwise op k d a b => exact sim_bitwise s m hR op k d a b
  | neg k d a => exact sim_neg s m hR k d a ht
  | not d a => exact sim_not s m hR d a ht
  | compare c k d a b => exact sim_compare s m hR c k d a b ht
  | farith op d a b => exact sim_farith s m hR op d a b
  | fneg d a => exact sim_fneg s m hR d a
  | fcompare c d a b => exact sim_fcompare s m hR c d a b
  | storeOut i a => exact sim_storeOut s m hR i a
  | loadOut d i => exact sim_loadOut s m hR d i
  | readOut d i mode =>
    simp only [lirStep, select, run, Mach.step, setReg, Sim]
    exact enc_upd s _ hR _ _ _ (by simp [hR (.out i), WordRead.enc_value])
  | loadIn d i => exact sim_loadIn s m hR d i
  | storeIn i a => exact sim_storeIn s m hR i a
  | trap f => exact sim_trap s m f
  | loadPtr d p off mode => exact sim_loadPtr s m hR d p off mode
  | storePtr p off src => exact sim_storePtr s m hR p off src
  | scope o d => exact sim_scope s m hR o d
  | branchZero => simp [DataRow] at hd
  | jump => simp [DataRow] at hd
  | label => simp [DataRow] at hd
  | call => simp [DataRow] at hd
  | enter => simp [DataRow] at hd
  | ret => simp [DataRow] at hd

/-- The branch row loads the condition and branches when it is zero, which
for a related state is exactly when the slot IR boolean is `false`. -/
theorem select_branch (c t : Nat) (s : Store) (m : Mach) (hR : Rel s m)
    (hb : InRange .bool (s (.slot c))) :
    select (.branchZero c t) = [.ld .r0 (.slot c), .bz t] ∧
      ∃ m', Mach.step (.ld .r0 (.slot c)) m = .ok m' ∧ Rel s m' ∧
        (m'.reg .r0 = 0 ↔ s (.slot c) = 0) := by
  refine ⟨rfl, setReg m .r0 (m.mem (.slot c)), rfl, fun l => hR l, ?_⟩
  simp only [InRange, Kind.lo, Kind.hi] at hb
  simp [setReg, hR (.slot c), enc, W]
  omega

/-- Control rows select exactly one control instruction. -/
theorem select_control (l n : Nat) (f : Failure) :
    select (.jump l) = [.jmp l] ∧ select (.label l) = [.label l] ∧
      select (.call l) = [.call l] ∧ select (.enter n) = [.enter n] ∧
      select .ret = [.leave] ∧ select (.trap f) = [.trap f] :=
  ⟨rfl, rfl, rfl, rfl, rfl, rfl⟩

/-! ## The printed table (compared with `table_listing()` by the tests) -/

def Kind.render : Kind → String
  | .u8 => "u8" | .u32 => "u32" | .u64 => "u64" | .i64 => "i64" | .bool => "bool"
def ArithOp.render : ArithOp → String
  | .add => "add" | .sub => "sub" | .mul => "mul" | .div => "div" | .rem => "rem"
def WrapOp.render : WrapOp → String
  | .add => "add" | .sub => "sub" | .mul => "mul"
def BitOp.render : BitOp → String
  | .and => "and" | .or => "or" | .xor => "xor"
def FloatOp.render : FloatOp → String
  | .add => "add" | .sub => "sub" | .mul => "mul" | .div => "div"
def Cond.render : Cond → String
  | .eq => "eq" | .ne => "ne" | .lt => "lt" | .le => "le" | .gt => "gt" | .ge => "ge"
def Sign.render : Sign → String
  | .s => "s" | .u => "u"
def Reg.render : Reg → String
  | .r0 => "r0" | .r1 => "r1" | .r2 => "r2"
def Loc.render : Loc → String
  | .slot n => s!"s{n}" | .out n => s!"o{n}" | .inn n => s!"i{n}" | .heap n => s!"h{n}"
def Failure.render : Failure → String
  | .overflow => "ovf" | .divZero => "div0" | .unreachable => "unreachable" | .fault => "fault"
  | .region => "region"

def M.render : M → String
  | .ld r l => s!"ld {r.render} {l.render}"
  | .st l r => s!"st {l.render} {r.render}"
  | .imm r w => s!"li {r.render} {w}"
  | .addchk sg => s!"addchk {sg.render}"
  | .subchk sg => s!"subchk {sg.render}"
  | .mulchk sg => s!"mulchk {sg.render}"
  | .wrap op => s!"wrap {op.render}"
  | .andr2 => "andr2"
  | .bit op => s!"bit {op.render}"
  | .trapgtu => "trapgtu"
  | .trapzero => "trapzero"
  | .trapdivovf => "trapdivovf"
  | .div sg => s!"div {sg.render}"
  | .rem sg => s!"rem {sg.render}"
  | .negchk sg => s!"negchk {sg.render}"
  | .xorone => "xorone"
  | .cmp c sg => s!"cmp {c.render} {sg.render}"
  | .fop op => s!"fop {op.render}"
  | .fneg => "fneg"
  | .fcmp c => s!"fcmp {c.render}"
  | .label l => s!"label L{l}"
  | .jmp l => s!"jmp L{l}"
  | .bz l => s!"bz L{l}"
  | .call l => s!"call L{l}"
  | .enter n => s!"enter {n}"
  | .leave => "leave"
  | .trap f => s!"trap {f.render}"
  | .ldh n => s!"ldh {n}"
  | .sth n => s!"sth {n}"
  | .scope o d => s!"scope L{o} L{d}"

def integerKinds : List Kind := [.u8, .u32, .u64, .i64]

/-- Every row kind at fixed slots (`d = 0`, `a = 1`, `b = 2`), in the order of
`table_rows()` in `machine.rs`. -/
def tableRows : List (String × Lir) :=
  List.flatten ([
    [("const", Lir.const 0 7), ("move", Lir.move 0 1)],
    ([ArithOp.add, .sub, .mul, .div, .rem].flatMap fun op => integerKinds.map fun k =>
      (s!"arith {op.render} {k.render}", Lir.arith op k 0 1 2)),
    ([WrapOp.add, .sub, .mul].flatMap fun op => integerKinds.map fun k =>
      (s!"wrapping {op.render} {k.render}", Lir.wrapping op k 0 1 2)),
    ([BitOp.and, .or, .xor].flatMap fun op => integerKinds.map fun k =>
      (s!"bitwise {op.render} {k.render}", Lir.bitwise op k 0 1 2)),
    (integerKinds.map fun k => (s!"neg {k.render}", Lir.neg k 0 1)),
    [("not", Lir.not 0 1)],
    ([Cond.eq, .ne, .lt, .le, .gt, .ge].flatMap fun c =>
      [Kind.u8, .u32, .u64, .i64, .bool].map fun k =>
        (s!"compare {c.render} {k.render}", Lir.compare c k 0 1 2)),
    ([FloatOp.add, .sub, .mul, .div].map fun op =>
      (s!"farith {op.render}", Lir.farith op 0 1 2)),
    [("fneg", Lir.fneg 0 1)],
    ([Cond.eq, .ne, .lt, .le, .gt, .ge].map fun c =>
      (s!"fcompare {c.render}", Lir.fcompare c 0 1 2)),
    [("storeout", Lir.storeOut 3 1), ("loadout", Lir.loadOut 0 3), ("loadin", Lir.loadIn 0 3),
     ("storein", Lir.storeIn 3 1), ("branchzero", Lir.branchZero 1 9), ("jump", Lir.jump 9),
     ("label", Lir.label 9), ("call", Lir.call 9), ("enter", Lir.enter 4), ("return", Lir.ret),
     ("trap ovf", Lir.trap .overflow), ("trap div0", Lir.trap .divZero),
     ("trap unreachable", Lir.trap .unreachable)],
    -- Milestone 8 (regions).
    [("loadptr", Lir.loadPtr 0 1 3 .raw), ("storeptr", Lir.storePtr 1 3 2),
     ("trap region", Lir.trap .region)],
    -- Milestone 7 (abort-only `Fail[E]`)
    [("scope", Lir.scope 9 10)]
  ] : List (List (String × Lir)))

def listing : String :=
  String.join (tableRows.map fun (name, r) =>
    name ++ ": " ++ "; ".intercalate ((select r).map M.render) ++ "\n")

#eval IO.print ("BEGIN TABLE\n" ++ listing ++ "END TABLE\n")

#print axioms Vesper.VerifiedCodegen.enc_lt
#print axioms Vesper.VerifiedCodegen.toS_enc
#print axioms Vesper.VerifiedCodegen.enc_upd
#print axioms Vesper.VerifiedCodegen.enc_idem
#print axioms Vesper.VerifiedCodegen.toS_mod_eq
#print axioms Vesper.VerifiedCodegen.tdiv_fits_i64
#print axioms Vesper.VerifiedCodegen.tdiv_fits_u
#print axioms Vesper.VerifiedCodegen.tdiv_nonneg_eq
#print axioms Vesper.VerifiedCodegen.tmod_nonneg_eq
#print axioms Vesper.VerifiedCodegen.tmod_neg_one
#print axioms Vesper.VerifiedCodegen.toS_mod_i64
#print axioms Vesper.VerifiedCodegen.sim_const
#print axioms Vesper.VerifiedCodegen.sim_move
#print axioms Vesper.VerifiedCodegen.sim_storeOut
#print axioms Vesper.VerifiedCodegen.sim_loadOut
#print axioms Vesper.VerifiedCodegen.sim_loadIn
#print axioms Vesper.VerifiedCodegen.sim_storeIn
#print axioms Vesper.VerifiedCodegen.sim_trap
#print axioms Vesper.VerifiedCodegen.sim_loadPtr
#print axioms Vesper.VerifiedCodegen.sim_storePtr
#print axioms Vesper.VerifiedCodegen.sim_scope
#print axioms Vesper.VerifiedCodegen.rel_st
#print axioms Vesper.VerifiedCodegen.sim_arith
#print axioms Vesper.VerifiedCodegen.sim_wrapping
#print axioms Vesper.VerifiedCodegen.sim_bitwise
#print axioms Vesper.VerifiedCodegen.bitOp_lt
#print axioms Vesper.VerifiedCodegen.enc_toNat_lt
#print axioms Vesper.VerifiedCodegen.enc_bitwise
#print axioms Vesper.VerifiedCodegen.sim_neg
#print axioms Vesper.VerifiedCodegen.sim_not
#print axioms Vesper.VerifiedCodegen.sim_compare
#print axioms Vesper.VerifiedCodegen.fword_enc
#print axioms Vesper.VerifiedCodegen.fbits_enc
#print axioms Vesper.VerifiedCodegen.sim_farith
#print axioms Vesper.VerifiedCodegen.sim_fneg
#print axioms Vesper.VerifiedCodegen.sim_fcompare
#print axioms Vesper.VerifiedCodegen.select_simulates
#print axioms Vesper.VerifiedCodegen.select_branch
#print axioms Vesper.VerifiedCodegen.select_control
#print axioms Vesper.VerifiedCodegen.adjacent_slot_reload
#print axioms Vesper.VerifiedCodegen.Res.bind_ok
#print axioms Vesper.VerifiedCodegen.Res.bind_abort
#print axioms Vesper.VerifiedCodegen.Res.bind_ite

end Vesper.VerifiedCodegen
#print axioms Vesper.VerifiedCodegen.compactSlotReloads_sound
#print axioms Vesper.VerifiedCodegen.compactSelectedRows_sound
#print axioms Vesper.VerifiedCodegen.WordRead.inRange
#print axioms Vesper.VerifiedCodegen.scanSlotReloads_append
#print axioms Vesper.VerifiedCodegen.previousSlotStoreAgrees_of_step
#print axioms Vesper.VerifiedCodegen.droppedSlotReload_preserves
#print axioms Vesper.VerifiedCodegen.compactSlotReloadsFrom_sound
#print axioms Vesper.VerifiedCodegen.compactSlotReloadsFrom_mem
#print axioms Vesper.VerifiedCodegen.scanSlotReloads_success
#print axioms Vesper.VerifiedCodegen.droppedSlotReload_is_load
#print axioms Vesper.VerifiedCodegen.compactSelectedRows_length
#print axioms Vesper.VerifiedCodegen.compactSelectedRows_flatten
#print axioms Vesper.VerifiedCodegen.compactSelectedRows_lookup
#print axioms Vesper.VerifiedCodegen.WordRead.enc_value
