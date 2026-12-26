import CodegenRv64Encoding

/-!
# RV64 semantics of the emitted sequences

`CodegenRv64Encoding.lean` proves that the RV64 encoder writes the words the
ISA's formats assign to each `Rv64.Inst`. This file gives those instructions a
meaning and proves that the sequence `Rv64.emit` lays out for every data
instruction of the abstract machine implements `Mach.step` of
`VerifiedCodegen.lean`, which until now rested on QEMU runs only.

The model is a small RV64IM core with the D-extension moves and operations
the emitter uses:

* `St`: 32 integer registers (`x0` reads as zero), 32 FP registers holding
  bit patterns, memory as a map from byte addresses to doublewords, and a
  pc relative to the code's load address `base`.
* `exec`: one instruction. Results are taken modulo `2^64`; `ld`/`sd` need an
  8-aligned address; `div`/`rem` follow the ISA's divide-by-zero results;
  `ecall` has no meaning here. FP arithmetic and comparisons use Lean's
  IEEE-754 `Float`, as `Mach.step` does.
* `Steps`: the reflexive-transitive closure of fetch and execute.

`Corr fr k m s` relates an RV64 state to an abstract machine: `a0`/`a1` hold
`r0`/`r1` (and `a2` holds `r2` when the flag `k` says so), `sp` and `s0`
frame the slots, every valid frame word holds the abstract memory, and every
register and memory word is a 64-bit word. `RSim` says that the code reaches
its end in a related state when `Mach.step` succeeds, and reaches the
failure's trap label when it aborts. The
`.fault` abort of a zero divisor, which `trapzero` rules out before every
divide, carries no obligation.

* `emit_sim`: every data instruction (one lemma per instruction, `sim_*`).
* `run_sim`: straight-line sequences, composed with `steps_seq`.
* `row_sim`: every data row of the selection table, joined to
  `select_simulates`.
* `sim_bz`, `sim_jmp`: the branch and the jump reach their label.

Assumptions, stated as hypotheses: `FNegFlips` (`Float` negation flips the
sign bit, which `Float` cannot prove in the kernel), `Frame.Ok` (the frame
lies in the address space and is 8-aligned, and the heap at `HEAP_BASE`
fits and is apart from the frame), `Fits` (loads and stores name valid frame
words, immediates are words), and `HeapIdx`/`HeapOk`/`RowHeap` (every
`ldh`/`sth` index lies in the heap; `Mach`'s heap is unbounded, so the bound
is the allocator's obligation). The heap words are valid locations of the
frame, so `Corr` relates them like the slots. `call`, `enter` and `leave` are
not covered.
-/

namespace Vesper.VerifiedCodegen.Rv64.Sem

-- The `rv` tactics pass one lemma list to every step; not every step uses all of it.
set_option linter.unusedSimpArgs false
set_option linter.unnecessarySimpa false

/-! ## RV64 state -/

structure St where
  x : Nat → Int
  f : Nat → Int
  mem : Int → Int
  pc : Int

def rx (s : St) (r : Nat) : Int := if r = 0 then 0 else s.x r
def wx (s : St) (r : Nat) (v : Int) : St := { s with x := fun r' => if r' = r then v % W else s.x r' }
def wf (s : St) (r : Nat) (v : Int) : St := { s with f := fun r' => if r' = r then v % W else s.f r' }
def setPc (s : St) (p : Int) : St := { s with pc := p }
def next (s : St) : St := setPc s (s.pc + 4)
def wmem (s : St) (a v : Int) : St := { s with mem := fun a' => if a' = a then v else s.mem a' }

@[simp] theorem wx_pc (s : St) (r : Nat) (v : Int) : (wx s r v).pc = s.pc := rfl
@[simp] theorem wx_mem (s : St) (r : Nat) (v : Int) : (wx s r v).mem = s.mem := rfl
@[simp] theorem wx_f (s : St) (r : Nat) (v : Int) : (wx s r v).f = s.f := rfl
@[simp] theorem wf_pc (s : St) (r : Nat) (v : Int) : (wf s r v).pc = s.pc := rfl
@[simp] theorem wf_mem (s : St) (r : Nat) (v : Int) : (wf s r v).mem = s.mem := rfl
@[simp] theorem wf_f (s : St) (r r' : Nat) (v : Int) :
    (wf s r v).f r' = if r' = r then v % W else s.f r' := rfl
@[simp] theorem rx_wf (s : St) (r r' : Nat) (v : Int) : rx (wf s r v) r' = rx s r' := rfl
@[simp] theorem setPc_pc (s : St) (p : Int) : (setPc s p).pc = p := rfl
@[simp] theorem setPc_mem (s : St) (p : Int) : (setPc s p).mem = s.mem := rfl
@[simp] theorem setPc_f (s : St) (p : Int) : (setPc s p).f = s.f := rfl
@[simp] theorem rx_setPc (s : St) (p : Int) (r : Nat) : rx (setPc s p) r = rx s r := rfl
@[simp] theorem wmem_pc (s : St) (a v : Int) : (wmem s a v).pc = s.pc := rfl
@[simp] theorem wmem_f (s : St) (a v : Int) : (wmem s a v).f = s.f := rfl
@[simp] theorem wmem_mem (s : St) (a v a' : Int) :
    (wmem s a v).mem a' = if a' = a then v else s.mem a' := rfl
@[simp] theorem rx_wmem (s : St) (a v : Int) (r : Nat) : rx (wmem s a v) r = rx s r := rfl
@[simp] theorem rx_wx (s : St) (r r' : Nat) (v : Int) :
    rx (wx s r v) r' = if r' = 0 then 0 else if r' = r then v % W else rx s r' := by
  simp only [rx, wx]; split <;> rfl
@[simp] theorem next_pc (s : St) : (next s).pc = s.pc + 4 := rfl
@[simp] theorem next_mem (s : St) : (next s).mem = s.mem := rfl
@[simp] theorem next_f (s : St) : (next s).f = s.f := rfl
@[simp] theorem rx_next (s : St) (r : Nat) : rx (next s) r = rx s r := rfl
@[simp] theorem pc_add_sub (a b : Int) : a + (b - a) = b := by omega
@[simp] theorem rx_zero (s : St) : rx s 0 = 0 := rfl

def band (a b : Int) : Int := Int.ofNat (a.toNat &&& b.toNat)
def bor (a b : Int) : Int := Int.ofNat (a.toNat ||| b.toNat)
def bxor (a b : Int) : Int := Int.ofNat (a.toNat ^^^ b.toNat)

def rop (op : ROp) (a b : Int) : Int :=
  match op with
  | .add => a + b
  | .sub => a - b
  | .slt => if toS a < toS b then 1 else 0
  | .sltu => if a < b then 1 else 0
  | .and => band a b
  | .or => bor a b
  | .xor => bxor a b
  | .mul => a * b
  | .mulh => toS a * toS b / W
  | .mulhu => a * b / W
  | .div => if b = 0 then -1 else (toS a).tdiv (toS b)
  | .divu => if b = 0 then -1 else a / b
  | .rem => if b = 0 then a else (toS a).tmod (toS b)
  | .remu => if b = 0 then a else a % b

def iop (op : IOp) (a imm : Int) : Int :=
  match op with
  | .addi => a + imm
  | .sltiu => if a < enc imm then 1 else 0
  | .xori => bxor a (enc imm)
  | .ori => bor a (enc imm)

def bcond (op : BOp) (a b : Int) : Bool :=
  match op with
  | .beq => decide (a = b)
  | .bne => decide (a ≠ b)
  | .bltu => decide (a < b)
  | .bgeu => decide (b ≤ a)

def signFlip (x : Int) : Int := if x < H then x + H else x - H

def exec (base : Int) : Inst → St → Option St
  | .r op rd r1 r2, s => some (next (wx s rd (rop op (rx s r1) (rx s r2))))
  | .i op rd r1 imm, s => some (next (wx s rd (iop op (rx s r1) imm)))
  | .slli rd r1 sh, s => some (next (wx s rd (rx s r1 * 2 ^ sh)))
  | .srai rd r1 sh, s => some (next (wx s rd (toS (rx s r1) / 2 ^ sh)))
  | .ld rd r1 imm, s =>
    if enc (rx s r1 + imm) % 8 = 0 then some (next (wx s rd (s.mem (enc (rx s r1 + imm)))))
    else none
  | .sd r2 r1 imm, s =>
    if enc (rx s r1 + imm) % 8 = 0 then some (next (wmem s (enc (rx s r1 + imm)) (rx s r2)))
    else none
  | .branch op r1 r2 off, s =>
    some (setPc s (if bcond op (rx s r1) (rx s r2) then s.pc + off else s.pc + 4))
  | .jal rd off, s => some (setPc (wx s rd (base + s.pc + 4)) (s.pc + off))
  | .jalr rd r1 imm, s =>
    some (setPc (wx s rd (base + s.pc + 4))
      (enc (rx s r1 + imm) - enc (rx s r1 + imm) % 2 - base))
  | .auipc rd imm, s => some (next (wx s rd (base + s.pc + imm * 4096)))
  | .ecall, _ => none
  | .fp .faddD rd r1 r2, s => some (next (wf s rd (fword (fbits (s.f r1) + fbits (s.f r2)))))
  | .fp .fsubD rd r1 r2, s => some (next (wf s rd (fword (fbits (s.f r1) - fbits (s.f r2)))))
  | .fp .fmulD rd r1 r2, s => some (next (wf s rd (fword (fbits (s.f r1) * fbits (s.f r2)))))
  | .fp .fdivD rd r1 r2, s => some (next (wf s rd (fword (fbits (s.f r1) / fbits (s.f r2)))))
  | .fp .fsgnjnD rd r1 r2, s =>
    some (next (wf s rd (s.f r1 % W % H + (if s.f r2 % W < H then H else 0))))
  | .fp .feqD rd r1 r2, s =>
    some (next (wx s rd (if fbits (s.f r1) == fbits (s.f r2) then 1 else 0)))
  | .fp .fltD rd r1 r2, s =>
    some (next (wx s rd (if decide (fbits (s.f r1) < fbits (s.f r2)) then 1 else 0)))
  | .fp .fleD rd r1 r2, s =>
    some (next (wx s rd (if decide (fbits (s.f r1) ≤ fbits (s.f r2)) then 1 else 0)))
  | .fmvDX rd r1, s => some (next (wf s rd (rx s r1)))
  | .fmvXD rd r1, s => some (next (wx s rd (s.f r1)))

def fetch (code : List Inst) (pc : Int) : Option Inst :=
  if 0 ≤ pc ∧ pc % 4 = 0 then code[(pc / 4).toNat]? else none

inductive Steps (base : Int) (code : List Inst) : St → St → Prop
  | refl (s : St) : Steps base code s s
  | step (s s' s'' : St) (i : Inst) : fetch code s.pc = some i → exec base i s = some s' →
      Steps base code s' s'' → Steps base code s s''

/-- Fetch and decode the 32-bit word at a text-relative byte address. -/
def fetchEncoded (words : List Nat) (pc : Int) : Option Inst :=
  if 0 ≤ pc ∧ pc % 4 = 0 then words[(pc / 4).toNat]?.bind decode else none

/-- Instruction traces fetched from the encoded text. -/
inductive EncodedSteps (base : Int) (words : List Nat) : St → St → Prop
  | refl (s : St) : EncodedSteps base words s s
  | step (s s' s'' : St) (i : Inst) : fetchEncoded words s.pc = some i → exec base i s = some s' →
      EncodedSteps base words s' s'' → EncodedSteps base words s s''

theorem fetchEncoded_encode (code : List Inst) (pc : Int)
    (formed : ∀ i ∈ code, i.Wf) : fetchEncoded (code.map encode) pc = fetch code pc := by
  unfold fetchEncoded fetch
  split
  · rw [List.getElem?_map]
    cases found : code[(pc / 4).toNat]? with
    | none => rfl
    | some instruction =>
      exact (decode_encode instruction (formed instruction (List.mem_of_getElem? found))).2
  · rfl

/-- Well-formed text has the same traces before encoding and after decoding. -/
theorem encodedSteps_encode_iff (formed : ∀ i ∈ code, i.Wf) :
    EncodedSteps base (code.map encode) initial final ↔ Steps base code initial final := by
  constructor
  · intro run
    induction run with
    | refl => exact .refl _
    | step _ _ _ instruction fetched executed _ ih =>
      exact .step _ _ _ instruction ((fetchEncoded_encode code _ formed).symm ▸ fetched) executed ih
  · intro run
    induction run with
    | refl => exact .refl _
    | step _ _ _ instruction fetched executed _ ih =>
      exact .step _ _ _ instruction (fetchEncoded_encode code _ formed ▸ fetched) executed ih

/-- Decode the first four bytes as a little-endian instruction word. -/
def readWordLE : List Nat → Option Nat
  | a :: b :: c :: d :: _ =>
    if a < 256 ∧ b < 256 ∧ c < 256 ∧ d < 256 then
      some (a + 256 * b + 256 ^ 2 * c + 256 ^ 3 * d)
    else none
  | _ => none

private theorem readWordLE_bytes (w : Nat) (bound : w < 2 ^ 32) (tail : List Nat) :
    readWordLE (bytes w ++ tail) = some w := by
  have top : w / 2 ^ 24 < 256 := by omega
  simp only [bytes, List.cons_append, List.nil_append, readWordLE, Nat.mod_lt _ (by decide : 0 < 256),
    top, and_self, ite_true, Option.some.injEq]
  change w % 256 + 256 * (w / 256 % 256) + 65536 * (w / 65536 % 256) +
    16777216 * (w / 16777216) = w
  omega

private theorem readWordLE_drop (words : List Nat) (n : Nat)
    (bounded : ∀ word ∈ words, word < 2 ^ 32) :
    readWordLE ((words.flatMap bytes).drop (4 * n)) = words[n]? := by
  induction words generalizing n with
  | nil => cases n <;> rfl
  | cons word rest ih =>
    cases n with
    | zero => exact readWordLE_bytes word (bounded word (by simp)) _
    | succ n =>
      rw [show 4 * (n + 1) = 4 * n + 4 by omega]
      change readWordLE (((bytes word).drop 4 ++ rest.flatMap bytes).drop (4 * n)) = rest[n]?
      exact ih n (fun w member => bounded w (List.mem_cons_of_mem word member))

/-- Fetch four bytes at an aligned text-relative byte address and decode
them as one RV64 instruction. Short and unaligned fetches fail. -/
def fetchBytes (text : List Nat) (pc : Int) : Option Inst :=
  if 0 ≤ pc ∧ pc % 4 = 0 then (readWordLE (text.drop pc.toNat)).bind decode else none

theorem fetchBytes_words (words : List Nat) (pc : Int)
    (bounded : ∀ word ∈ words, word < 2 ^ 32) :
    fetchBytes (words.flatMap bytes) pc = fetchEncoded words pc := by
  unfold fetchBytes fetchEncoded
  split
  · rename_i aligned
    have offset : pc.toNat = 4 * (pc / 4).toNat := by omega
    rw [offset, readWordLE_drop words _ bounded]
  · rfl

/-- Instruction traces fetched directly from the little-endian byte stream. -/
inductive ByteSteps (base : Int) (text : List Nat) : St → St → Prop
  | refl (s : St) : ByteSteps base text s s
  | step (s s' s'' : St) (i : Inst) : fetchBytes text s.pc = some i → exec base i s = some s' →
      ByteSteps base text s' s'' → ByteSteps base text s s''

/-- Serializing bounded words preserves and reflects every decoded trace. -/
theorem byteSteps_words_iff (bounded : ∀ word ∈ words, word < 2 ^ 32) :
    ByteSteps base (words.flatMap bytes) initial final ↔ EncodedSteps base words initial final := by
  constructor
  · intro run
    induction run with
    | refl => exact .refl _
    | step _ _ _ instruction fetched executed _ ih =>
      exact .step _ _ _ instruction ((fetchBytes_words words _ bounded).symm ▸ fetched) executed ih
  · intro run
    induction run with
    | refl => exact .refl _
    | step _ _ _ instruction fetched executed _ ih =>
      exact .step _ _ _ instruction (fetchBytes_words words _ bounded ▸ fetched) executed ih

/-! ## Layout with label addresses -/

def atL (lab : Nat → Int) (k : Nat) : Item → Inst
  | .ins i => i
  | .jump rd l => .jal rd (lab l - 4 * k)
  | .farHi rd l => .auipc rd (hiOf (lab l - 4 * k))
  | .farLo rd l => .jalr rd rd (loOf (lab l - 4 * k + 4))

def placeL (lab : Nat → Int) (k : Nat) (items : List Item) : List Inst :=
  items.foldr (fun it rest atWord => atL lab atWord it :: rest (atWord + 1)) (fun _ => []) k

@[simp] theorem placeL_nil (lab : Nat → Int) (k : Nat) : placeL lab k [] = [] := rfl

@[simp] theorem placeL_cons (lab : Nat → Int) (k : Nat) (it : Item) (items : List Item) :
    placeL lab k (it :: items) = atL lab k it :: placeL lab (k + 1) items := rfl

def code (lab : Nat → Int) (items : List Item) : List Inst := placeL lab 0 items

@[simp] theorem wx_x (s : St) (r r' : Nat) (v : Int) :
    (wx s r v).x r' = if r' = r then v % W else s.x r' := rfl
@[simp] theorem wf_x (s : St) (r : Nat) (v : Int) : (wf s r v).x = s.x := rfl
@[simp] theorem setPc_x (s : St) (p : Int) : (setPc s p).x = s.x := rfl
@[simp] theorem next_x (s : St) : (next s).x = s.x := rfl
@[simp] theorem wmem_x (s : St) (a v : Int) : (wmem s a v).x = s.x := rfl
@[simp] theorem setReg_reg (m : Mach) (r r' : Reg) (v : Int) :
    (setReg m r v).reg r' = if r' = r then v else m.reg r' := rfl
@[simp] theorem setReg_mem (m : Mach) (r : Reg) (v : Int) : (setReg m r v).mem = m.mem := rfl

theorem mod_word (v : Int) (h : 0 ≤ v ∧ v < 18446744073709551616) : v % W = v := by
  unfold W; omega

theorem bor_step (v c : Int) (hv : 0 ≤ v ∧ v < 9007199254740992) (hc : 0 ≤ c ∧ c < 2048) :
    bor (v * 2048) (enc c) % W = v * 2048 + c := by
  have h2 : enc c = c := by unfold enc W; omega
  rw [h2, bor]
  have e1 : (v * 2048).toNat = 2 ^ 11 * v.toNat := by omega
  have e2 := Nat.two_pow_add_eq_or_of_lt (i := 11) (b := c.toNat) (by omega) v.toNat
  rw [e1, ← e2, Int.ofNat_eq_natCast]
  unfold W; omega

/-! ## Steps lemmas -/

theorem Steps.trans {base : Int} {c : List Inst} {s1 s2 s3 : St} (h : Steps base c s1 s2)
    (h' : Steps base c s2 s3) : Steps base c s1 s3 := by
  induction h with
  | refl => exact h'
  | step _ _ _ i hf he _ ih => exact .step _ _ _ i hf he (ih h')

theorem fetch_append {c : List Inst} (d : List Inst) {pc : Int} {i : Inst} (h : fetch c pc = some i) :
    fetch (c ++ d) pc = some i := by
  unfold fetch at *
  split at h
  · rw [ite_eq_left (by assumption)]
    exact List.getElem?_append_left (List.getElem?_eq_some_iff.mp h).1 ▸ h
  · simp at h

theorem Steps.append {base : Int} {c : List Inst} (d : List Inst) {s s' : St}
    (h : Steps base c s s') : Steps base (c ++ d) s s' := by
  induction h with
  | refl => exact .refl _
  | step _ _ _ i hf he _ ih => exact .step _ _ _ i (fetch_append d hf) he ih

theorem fetch_shift (p : List Inst) {c : List Inst} {pc : Int} {i : Inst} (h : fetch c pc = some i) :
    fetch (p ++ c) (pc + 4 * p.length) = some i := by
  unfold fetch at *
  split at h
  · rename_i hc
    rw [ite_eq_left (by omega)]
    have : ((pc + 4 * p.length) / 4).toNat = p.length + (pc / 4).toNat := by omega
    rw [this, List.getElem?_append_right (by omega)]
    simpa using h
  · simp at h

theorem exec_shift (base o : Int) (i : Inst) (s s' : St) (h : exec (base + o) i s = some s') :
    exec base i (setPc s (s.pc + o)) = some (setPc s' (s'.pc + o)) := by
  obtain ⟨x, f, mem, pc⟩ := s
  cases i with
  | ld rd r1 imm | sd rd r1 imm =>
    simp only [exec, rx_setPc] at h ⊢
    split at h
    · rename_i ha; simp only [ha, ite_true, Option.some.injEq] at h ⊢; subst h
      simp only [next, setPc, wx, wmem, St.mk.injEq, true_and, and_true]; omega
    · simp at h
  | ecall => simp [exec] at h
  | fp op rd r1 r2 =>
    cases op <;> (simp only [exec, Option.some.injEq] at h ⊢; subst h; simp [next, setPc, wf, wx, rx]; first | omega | exact ⟨rfl, by omega⟩)
  | branch op r1 r2 off =>
    simp only [exec, Option.some.injEq] at h ⊢; subst h
    simp only [setPc, St.mk.injEq, true_and]
    have e : ∀ p, rx ⟨x, f, mem, p⟩ = rx ⟨x, f, mem, pc⟩ := fun _ => rfl
    simp only [e (pc + o)]; split <;> omega
  | jal rd off =>
    simp only [exec, Option.some.injEq] at h ⊢; subst h
    simp only [setPc, wx, St.mk.injEq]
    refine ⟨?_, trivial, trivial, by omega⟩
    funext r'; split <;> (try rfl); congr 1; omega
  | jalr rd r1 imm =>
    simp only [exec, Option.some.injEq] at h ⊢; subst h
    simp only [rx_setPc]; simp only [setPc, wx, St.mk.injEq]
    refine ⟨?_, trivial, trivial, by omega⟩
    funext r'; split <;> (try rfl); congr 1; omega
  | auipc rd imm =>
    simp only [exec, Option.some.injEq] at h ⊢; subst h
    simp only [next, setPc, wx, St.mk.injEq]
    refine ⟨?_, trivial, trivial, by omega⟩
    funext r'; split <;> (try rfl); congr 1; omega
  | _ =>
    simp only [exec, Option.some.injEq] at h ⊢; subst h
    simp [next, setPc, wx, wf, rx]; omega

theorem Steps.shift {base : Int} (p : List Inst) {c : List Inst} {s s' : St}
    (h : Steps (base + 4 * p.length) c s s') :
    Steps base (p ++ c) (setPc s (s.pc + 4 * p.length)) (setPc s' (s'.pc + 4 * p.length)) := by
  induction h with
  | refl => exact .refl _
  | step s1 s2 _ i hf he _ ih =>
    exact .step _ _ _ i (by simpa using fetch_shift p hf) (exec_shift _ _ i s1 s2 he) ih

theorem setPc_self (s : St) : setPc s s.pc = s := rfl
theorem setPc_setPc (s : St) (p q : Int) : setPc (setPc s p) q = setPc s q := rfl

/-! ## Layout lemmas -/

theorem placeL_length (lab : Nat → Int) : ∀ (k : Nat) (xs : List Item),
    (placeL lab k xs).length = xs.length
  | _, [] => rfl
  | k, _ :: rest => by simp [placeL_cons, placeL_length lab (k + 1) rest]

theorem placeL_append (lab : Nat → Int) : ∀ (k : Nat) (xs ys : List Item),
    placeL lab k (xs ++ ys) = placeL lab k xs ++ placeL lab (k + xs.length) ys
  | _, [], _ => rfl
  | k, x :: rest, ys => by
    simp only [List.cons_append, placeL_nil, placeL_cons, placeL_append lab (k + 1) rest ys, List.length_cons,
      List.cons_append, show k + 1 + rest.length = k + (rest.length + 1) by omega]

/-- Label addresses seen from `n` instructions further on. -/
def shiftLab (lab : Nat → Int) (n : Nat) : Nat → Int := fun l => lab l - 4 * n

theorem placeL_shift (lab : Nat → Int) (n : Nat) : ∀ (j : Nat) (ys : List Item),
    placeL lab (n + j) ys = placeL (shiftLab lab n) j ys
  | _, [] => rfl
  | j, y :: rest => by
    simp only [placeL_cons]
    rw [show n + j + 1 = n + (j + 1) by omega, placeL_shift lab n (j + 1) rest]
    congr 1
    cases y <;> simp only [atL, shiftLab]
    all_goals first | (congr 1; omega) | (congr 2; omega)

theorem code_append (lab : Nat → Int) (xs ys : List Item) :
    code lab (xs ++ ys) = code lab xs ++ code (shiftLab lab xs.length) ys := by
  simp only [code, placeL_append, Nat.zero_add]
  have := placeL_shift lab xs.length 0 ys
  rw [Nat.add_zero] at this
  rw [this]

theorem code_length (lab : Nat → Int) (xs : List Item) : (code lab xs).length = xs.length :=
  placeL_length lab 0 xs

/-- Run the first part to its end, then the second part from its start. -/
theorem steps_seq {base : Int} {lab : Nat → Int} {xs ys : List Item} {s s1 s2 : St}
    (h1 : Steps base (code lab xs) s s1) (hp : s1.pc = 4 * xs.length)
    (h2 : Steps (base + 4 * xs.length) (code (shiftLab lab xs.length) ys) (setPc s1 0) s2) :
    Steps base (code lab (xs ++ ys)) s (setPc s2 (s2.pc + 4 * xs.length)) := by
  rw [code_append]
  have h2' := Steps.shift (code lab xs) (by rw [code_length]; exact h2)
  rw [code_length] at h2'
  have e : setPc s1 ((setPc s1 0).pc + 4 * (xs.length : Int)) = s1 := by
    rw [setPc_pc, Int.zero_add, ← hp]; rfl
  rw [setPc_setPc, e] at h2'
  exact (h1.append _).trans h2'

/-! ## The frame and the simulation relation -/

def Word (v : Int) : Prop := 0 ≤ v ∧ v < W

theorem word_mod (v : Int) : Word (v % W) := by unfold Word W; omega

private theorem exec_preserves_words (state nextState : St)
    (registers : ∀ r, Word (state.x r)) (memory : ∀ a, Word (state.mem a))
    (executed : exec base instruction state = some nextState) :
    (∀ r, Word (nextState.x r)) ∧ (∀ a, Word (nextState.mem a)) := by
  have register (r : Nat) (v pc : Int) :
      (∀ reg, Word ((setPc (wx state r v) pc).x reg)) ∧
      (∀ a, Word ((setPc (wx state r v) pc).mem a)) := by
    refine ⟨fun reg => ?_, memory⟩
    simp only [setPc_x, wx_x]
    split
    · exact word_mod _
    · exact registers _
  cases instruction with
  | sd value reg offset =>
    simp only [exec] at executed
    split at executed
    · cases executed
      refine ⟨registers, fun a => ?_⟩
      simp only [next_mem, wmem_mem]
      split
      · unfold rx
        split
        · exact ⟨by decide, by decide⟩
        · exact registers _
      · exact memory _
    · contradiction
  | ld dest reg offset =>
    simp only [exec] at executed
    split at executed
    · cases executed
      exact register _ _ _
    · contradiction
  | fp op dest left right =>
    cases op <;> simp only [exec, Option.some.injEq] at executed <;> subst nextState
    all_goals first | exact register _ _ _ | exact ⟨registers, memory⟩
  | ecall => contradiction
  | _ =>
    simp only [exec, Option.some.injEq] at executed
    subst nextState
    first | exact register _ _ _ | exact ⟨registers, memory⟩

/-- A fetch-and-execute trace preserves the machine word domain. -/
theorem Steps.preserves_words {text : List Inst} (run : Steps base text initial final)
    (registers : ∀ r, Word (initial.x r)) (memory : ∀ a, Word (initial.mem a)) :
    (∀ r, Word (final.x r)) ∧ (∀ a, Word (final.mem a)) := by
  induction run with
  | refl => exact ⟨registers, memory⟩
  | step state nextState final instruction _ executed _ ih =>
    obtain ⟨nextRegisters, nextMemory⟩ := exec_preserves_words state nextState registers memory executed
    exact ih nextRegisters nextMemory

structure Frame where
  sp : Int
  out : Nat
  words : Nat
  inWords : Nat
  /-- Words of the program heap at `HEAP_BASE` (`Rv64.heapAt`). -/
  heapWords : Nat

structure Frame.Ok (fr : Frame) : Prop where
  nonneg : 0 ≤ fr.sp
  aligned : fr.sp % 8 = 0
  out_le : fr.out ≤ fr.words
  fits : fr.sp + 8 * fr.words + 16 + 8 * fr.inWords ≤ W
  heap_fits : 268435456 + 8 * fr.heapWords ≤ W
  apart : fr.sp + 8 * fr.words + 16 + 8 * fr.inWords ≤ 268435456 ∨
    268435456 + 8 * fr.heapWords ≤ fr.sp

def Frame.addr (fr : Frame) : Loc → Int
  | .slot n | .out n => fr.sp + 8 * n
  | .inn n => fr.sp + 8 * fr.words + 16 + 8 * n
  -- `HEAP_BASE = 2^28`, word-indexed.
  | .heap n => 268435456 + 8 * n

def Frame.Valid (fr : Frame) : Loc → Prop
  | .slot n => fr.out ≤ n ∧ n < fr.words
  | .out n => n < fr.out
  | .inn n => n < fr.inWords
  | .heap n => n < fr.heapWords

/-- Machine writes to modeled locations cannot reach either saved word. -/
theorem Frame.addr_ne_header (fr : Frame) (ok : fr.Ok) (valid : fr.Valid loc) :
    fr.addr loc ≠ fr.sp + 8 * fr.words ∧ fr.addr loc ≠ fr.sp + 8 * fr.words + 8 := by
  have bounds := ok.out_le
  have apart := ok.apart
  cases loc <;> simp only [Frame.addr, Frame.Valid] at valid ⊢ <;> omega

/-- Body instructions may update ordinary registers and modeled memory.
The resolved address of a store must name a valid location in the frame or heap. -/
def FrameBodyInstruction (fr : Frame) (state : St) : Inst → Prop
  | .r _ dest _ _ | .i _ dest _ _ | .slli dest _ _ | .srai dest _ _
  | .ld dest _ _ | .jal dest _ | .jalr dest _ _ | .auipc dest _ | .fmvXD dest _ =>
      dest ≠ sp ∧ dest ≠ s0
  | .fp .feqD dest _ _ | .fp .fltD dest _ _ | .fp .fleD dest _ _ =>
      dest ≠ sp ∧ dest ≠ s0
  | .sd _ reg offset => ∃ loc, fr.Valid loc ∧ enc (rx state reg + offset) = fr.addr loc
  | _ => True

/-- The stack and frame pointers and both saved header words agree. -/
def SameFrameHeader (fr : Frame) (initial final : St) : Prop :=
  let header := fr.sp + 8 * fr.words
  rx final sp = rx initial sp ∧ rx final s0 = rx initial s0 ∧
    final.mem header = initial.mem header ∧ final.mem (header + 8) = initial.mem (header + 8)

theorem SameFrameHeader.trans (first : SameFrameHeader fr initial middle)
    (second : SameFrameHeader fr middle final) : SameFrameHeader fr initial final :=
  ⟨second.1.trans first.1, second.2.1.trans first.2.1,
    second.2.2.1.trans first.2.2.1, second.2.2.2.trans first.2.2.2⟩

/-- The frame header agrees and memory outside the valid locations is unchanged. -/
structure FramePreserved (fr : Frame) (initial final : St) : Prop where
  header : SameFrameHeader fr initial final
  outside : ∀ address, (∀ loc, fr.Valid loc → address ≠ fr.addr loc) →
    final.mem address = initial.mem address

theorem FramePreserved.trans (first : FramePreserved fr initial middle)
    (second : FramePreserved fr middle final) : FramePreserved fr initial final :=
  ⟨first.header.trans second.header,
    fun address separate => (second.outside address separate).trans (first.outside address separate)⟩

/-- An active frame can call into the stack below its pointer. Its saved
header and addresses above the pointer outside its modeled locations agree. -/
structure ActiveFramePreserved (fr : Frame) (initial final : St) : Prop where
  header : SameFrameHeader fr initial final
  outside : ∀ address, fr.sp ≤ address →
    (∀ loc, fr.Valid loc → address ≠ fr.addr loc) → final.mem address = initial.mem address

theorem ActiveFramePreserved.trans (first : ActiveFramePreserved fr initial middle)
    (second : ActiveFramePreserved fr middle final) : ActiveFramePreserved fr initial final :=
  ⟨first.header.trans second.header,
    fun address lower separate =>
      (second.outside address lower separate).trans (first.outside address lower separate)⟩

theorem FramePreserved.active (h : FramePreserved fr initial final) :
    ActiveFramePreserved fr initial final :=
  ⟨h.header, fun address _ separate => h.outside address separate⟩

theorem frame_header_exec (ok : fr.Ok) (allowed : FrameBodyInstruction fr state instruction)
    (executed : exec base instruction state = some nextState) : FramePreserved fr state nextState := by
  have register (destination : Nat) (value pc : Int) (separate : destination ≠ sp ∧ destination ≠ s0) :
      FramePreserved fr state (setPc (wx state destination value) pc) := by
    refine ⟨?_, fun _ _ => rfl⟩
    have stack := Ne.symm separate.1
    have frame := Ne.symm separate.2
    simp only [SameFrameHeader, rx_setPc, rx_wx, setPc_mem, wx_mem,
      show sp ≠ 0 by decide, show s0 ≠ 0 by decide, stack, frame, reduceIte, and_self]
  cases instruction with
  | sd value reg offset =>
    obtain ⟨loc, valid, address⟩ := allowed
    have separate := fr.addr_ne_header ok valid
    simp only [exec, address] at executed
    split at executed
    · cases executed
      refine ⟨?_, ?_⟩
      · simp [SameFrameHeader, Ne.symm separate.1, Ne.symm separate.2]
      · intro a outside
        simp [outside loc valid]
    · contradiction
  | ld dest reg offset =>
    simp only [exec] at executed
    split at executed
    · cases executed
      exact register _ _ _ allowed
    · contradiction
  | fp op dest left right =>
    cases op <;> simp only [exec, Option.some.injEq] at executed <;> subst nextState
    all_goals first | exact register _ _ _ allowed | exact ⟨⟨rfl, rfl, rfl, rfl⟩, fun _ _ => rfl⟩
  | ecall => contradiction
  | _ =>
    simp only [exec, Option.some.injEq] at executed
    subst nextState
    first | exact register _ _ _ allowed | exact ⟨⟨rfl, rfl, rfl, rfl⟩, fun _ _ => rfl⟩

theorem checked_body_keeps_frame_header {code : List Inst} (ok : fr.Ok)
    (run : Steps base code initial final)
    (checked : ∀ current instruction next, Steps base code initial current →
      fetch code current.pc = some instruction → exec base instruction current = some next →
      Steps base code next final → FrameBodyInstruction fr current instruction) :
    FramePreserved fr initial final := by
  have along : ∀ current last, Steps base code current last → Steps base code initial current →
      Steps base code last final → FramePreserved fr current last := by
    intro current last segment
    induction segment with
    | refl => intro _ _; exact ⟨⟨rfl, rfl, rfl, rfl⟩, fun _ _ => rfl⟩
    | step current next last instruction fetched executed tail ih =>
      intro reached rest
      have allowed := checked current instruction next reached fetched executed (tail.trans rest)
      have first := frame_header_exec ok allowed executed
      exact first.trans (ih (reached.trans (.step _ _ _ instruction fetched executed (.refl _))) rest)
  exact along initial final run (.refl _) (.refl _)

/-- Locations `ld`/`st` reach through the frame registers. -/
def FrameLoc : Loc → Prop
  | .heap _ => False
  | _ => True

structure Corr (fr : Frame) (k : Bool) (m : Mach) (s : St) : Prop where
  words : ∀ r, Word (s.x r)
  mwords : ∀ a, Word (s.mem a)
  sp : rx s 2 = fr.sp
  s0 : rx s 8 = fr.sp + 8 * fr.words
  frame : ∀ l, fr.Valid l → s.mem (fr.addr l) = m.mem l
  r0 : rx s 10 = m.reg .r0
  r1 : rx s 11 = m.reg .r1
  r2 : k = true → rx s 12 = m.reg .r2

theorem Corr.setPc {fr : Frame} {k : Bool} {m : Mach} {s : St} (h : Corr fr k m s) (p : Int) :
    Corr fr k m (setPc s p) := ⟨h.words, h.mwords, h.sp, h.s0, h.frame, h.r0, h.r1, h.r2⟩

theorem Corr.word {fr : Frame} {k : Bool} {m : Mach} {s : St} (h : Corr fr k m s) (r : Nat) :
    Word (rx s r) := by
  unfold rx; split
  · unfold Word W; omega
  · exact h.words r

def Lands (base : Int) (c : List Inst) (s : St) (P : St → Prop) : Prop :=
  ∃ s', Steps base c s s' ∧ P s'

theorem lands_done {base : Int} {c : List Inst} {s : St} {P : St → Prop} (h : P s) :
    Lands base c s P := ⟨s, .refl _, h⟩

/-- Execute the instruction at index `k` (where the pc is). -/
theorem lands_step {base : Int} {c : List Inst} {s : St} {P : St → Prop} (k : Nat) {i : Inst}
    {s' : St} (hpc : s.pc = 4 * k) (hk : c[k]? = some i) (he : exec base i s = some s')
    (h : Lands base c s' P) : Lands base c s P := by
  obtain ⟨s'', hs, hp⟩ := h
  refine ⟨s'', .step _ _ _ i ?_ he hs, hp⟩
  unfold fetch; rw [ite_eq_left (by omega)]
  rw [show (s.pc / 4).toNat = k by omega]; exact hk

/-- The outcome of the RV64 code `c` for an outcome of the abstract machine. -/
def RSim (fr : Frame) (base : Int) (lab : Nat → Int) (k : Bool) (c : List Inst) (s : St) :
    Res Mach → Prop
  | .ok m' => Lands base c s fun s' => s'.pc = 4 * c.length ∧ Corr fr k m' s'
  | .abort f => f ≠ .fault → Lands base c s fun s' => s'.pc = lab (trapLabel f)

def flag : M → Bool → Bool
  | .imm .r2 _, _ | .ld .r2 _, _ | .mulchk _, _ | .trapdivovf, _ => true
  | .div _, _ | .rem _, _ => false
  | _, k => k

def needs2 : M → Bool
  | .andr2 | .trapgtu | .st _ .r2 => true
  | _ => false

def Fits (fr : Frame) : M → Prop
  | .ld _ l | .st l _ => fr.Valid l ∧ FrameLoc l
  | .imm _ w => Word w
  | _ => True

/-- The instructions `emit_sim` covers. Control instructions have their own
lemmas. -/
def DataM : M → Prop
  | .label _ | .jmp _ | .bz _ | .call _ | .enter _ | .leave => False
  | _ => True

/-- The heap index of `ldh`/`sth` lies in the heap (the bound the allocator
rows establish; `Mach`'s heap is unbounded). -/
def HeapIdx (fr : Frame) : M → Mach → Prop
  | .ldh off, m | .sth off, m => (m.reg .r1).toNat + off < fr.heapWords
  | _, _ => True

def FNegFlips : Prop := ∀ x, Word x → fword (-(fbits x)) = signFlip x

/-! ## Instruction proofs -/

theorem ite01_mod (p : Prop) [Decidable p] :
    (if p then (1 : Int) else 0) % 18446744073709551616 = if p then 1 else 0 := by
  split <;> decide

theorem ite01_eq (p q : Prop) [Decidable p] [Decidable q] :
    ((if p then (1 : Int) else 0) = if q then 1 else 0) ↔ (p ↔ q) := by
  by_cases hp : p <;> by_cases hq : q <;> simp [hp, hq]

theorem ite01_eq_one (p : Prop) [Decidable p] : ((if p then (1 : Int) else 0) = 1) ↔ p := by
  by_cases hp : p <;> simp [hp]

theorem ite01_eq_zero (p : Prop) [Decidable p] : ((if p then (1 : Int) else 0) = 0) ↔ ¬p := by
  by_cases hp : p <;> simp [hp]

theorem neg_eq_iff (a b : Int) :
    neg? a = neg? b ↔ (9223372036854775808 ≤ a ↔ 9223372036854775808 ≤ b) := by
  unfold neg? H
  by_cases h1 : 9223372036854775808 ≤ a <;> by_cases h2 : 9223372036854775808 ≤ b <;> simp [h1, h2]

theorem toS_word (x : Int) (h : 0 ≤ x ∧ x < 18446744073709551616) :
    toS x = x - 18446744073709551616 * (x / 9223372036854775808) := by
  unfold toS H W; split <;> omega

theorem toS_emod (a : Int) (_h : 0 ≤ a ∧ a < W) : toS a % W = a % W := by
  unfold toS; split
  · rfl
  · unfold W at *; omega

theorem mul_mod_toS (a b : Int) (ha : 0 ≤ a ∧ a < W) (hb : 0 ≤ b ∧ b < W) :
    a * b % W = toS a * toS b % W := by
  rw [Int.mul_emod a, Int.mul_emod (toS a), toS_emod a ha, toS_emod b hb]

theorem toS_bound (a : Int) (h : 0 ≤ a ∧ a < W) : (toS a).natAbs ≤ 9223372036854775808 := by
  unfold toS W H at *; split <;> omega

theorem mulS_bound (a b : Int) (ha : 0 ≤ a ∧ a < W) (hb : 0 ≤ b ∧ b < W) :
    -85070591730234615865843651857942052864 ≤ toS a * toS b ∧
      toS a * toS b ≤ 85070591730234615865843651857942052864 := by
  have h1 := toS_bound a ha
  have h2 := toS_bound b hb
  have h3 : (toS a * toS b).natAbs ≤ 85070591730234615865843651857942052864 := by
    rw [Int.natAbs_mul]
    exact Nat.le_trans (Nat.mul_le_mul h1 h2) (by decide)
  omega

theorem mulU_bound (a b : Int) (ha : 0 ≤ a ∧ a < W) (hb : 0 ≤ b ∧ b < W) :
    0 ≤ a * b ∧ a * b ≤ 340282366920938463426481119284349108225 := by
  unfold W at *
  refine ⟨Int.mul_nonneg ha.1 hb.1, ?_⟩
  have := Int.mul_le_mul (a := a) (b := b) (c := 18446744073709551615) (d := 18446744073709551615)
    (by omega) (by omega) hb.1 (by omega)
  omega

theorem xor_one (a : Nat) : a ^^^ 1 = if a % 2 = 0 then a + 1 else a - 1 := by
  apply Nat.eq_of_testBit_eq; intro i
  rw [Nat.testBit_xor]
  cases i with
  | zero =>
    simp only [Nat.testBit_zero]; split
    · have : (a + 1) % 2 = 1 := by omega
      simp [*]
    · have : (a - 1) % 2 = 0 := by omega
      have : a % 2 = 1 := by omega
      simp [*]
  | succ j =>
    simp only [Nat.testBit_succ]
    have h1 : (1 / 2 : Nat).testBit j = false := by simp
    rw [h1, Bool.xor_false]; congr 1; split <;> omega

theorem bxor_one (a : Int) (h : 0 ≤ a ∧ a < 18446744073709551616) :
    bxor a (enc 1) % 18446744073709551616 = if a % 2 = 0 then a + 1 else a - 1 := by
  have e : enc 1 = 1 := by decide
  have ht : (a.toNat : Int) = a := Int.toNat_of_nonneg h.1
  unfold bxor; rw [e]
  simp only [Int.toNat_one, xor_one, Int.ofNat_eq_natCast]
  split <;> split <;> omega

/-- The `OP` instruction of a bitwise operation. -/
def bitR : BitOp → ROp
  | .and => .and
  | .or => .or
  | .xor => .xor

theorem bit_mod (op : BitOp) (a b : Int) (ha : 0 ≤ a ∧ a < 18446744073709551616)
    (hb : 0 ≤ b ∧ b < 18446744073709551616) :
    rop (bitR op) a b % 18446744073709551616 = Int.ofNat (bitOp op a.toNat b.toNat) := by
  have := bitOp_lt 64 op a.toNat b.toNat (by omega) (by omega)
  cases op <;> simp only [bitR, rop, band, bor, bxor, bitOp, Int.ofNat_eq_natCast] at this ⊢ <;>
    omega

theorem band_mod (a c : Int) (h : 0 ≤ a ∧ a < 18446744073709551616) :
    band a c % 18446744073709551616 = andMask a c := by
  have ht : (a.toNat : Int) = a := Int.toNat_of_nonneg h.1
  have hle : a.toNat &&& c.toNat ≤ a.toNat := Nat.and_le_left
  have hm : band a c % 18446744073709551616 = band a c := by
    unfold band; simp only [Int.ofNat_eq_natCast]; omega
  rw [hm]; unfold band andMask
  simp only [Int.ofNat_eq_natCast]
  split
  · subst c
    have := Nat.and_two_pow_sub_one_eq_mod a.toNat 8
    rw [show (255 : Int).toNat = 2 ^ 8 - 1 by decide, this]; omega
  · split
    · subst c
      have := Nat.and_two_pow_sub_one_eq_mod a.toNat 32
      rw [show (4294967295 : Int).toNat = 2 ^ 32 - 1 by decide, this]; omega
    · rfl

theorem ite_bool_not (b : Bool) :
    (if b = false then (1 : Int) else 0) = if b = true then 0 else 1 := by
  cases b <;> rfl

theorem fword_mod (f : Float) : fword f % 18446744073709551616 = fword f := by
  have := f.toBits.toNat_lt
  unfold fword; simp only [Int.ofNat_eq_natCast]; omega

theorem fbits_mod (a : Int) : fbits (a % 18446744073709551616) = fbits a := by
  unfold fbits enc W; rw [Int.emod_emod_of_dvd _ (by decide)]

theorem bxor_ite (p : Prop) [Decidable p] :
    bxor (if p then 1 else 0) (enc 1) = if p then 0 else 1 := by
  split <;> decide

/-! ## Immediates: `li` in six chunks -/

theorem wx_eq (s : St) (r : Nat) (a b : Int) (h : a % W = b % W) : wx s r a = wx s r b := by
  simp only [wx, h]

theorem lands_congr {base : Int} {c : List Inst} {s s' : St} {P : St → Prop} (e : s = s')
    (h : Lands base c s' P) : Lands base c s P := e ▸ h

theorem chunk_lands {base : Int} {c : List Inst} {s : St} {P : St → Prop} (k rd : Nat)
    (hrd : rd ≠ 0) (v cc : Int) (hv : 0 ≤ v ∧ v < 9007199254740992) (hcc : 0 ≤ cc ∧ cc < 2048)
    (hpc : s.pc = 4 * k) (e1 : c[k]? = some (.slli rd rd 11))
    (e2 : c[k + 1]? = some (.i .ori rd rd cc)) (hr : rx s rd = v)
    (h : Lands base c (setPc (wx s rd (v * 2048 + cc)) (s.pc + 8)) P) : Lands base c s P := by
  refine lands_step k hpc e1 rfl ?_
  refine lands_step (k + 1) (by simp only [next_pc, wx_pc]; omega) e2 rfl ?_
  have hv1 : rx (next (wx s rd (rx s rd * 2 ^ 11))) rd = v * 2048 := by
    simp only [rx_next, rx_wx, hrd, hr, reduceIte, W]; omega
  have hb := bor_step v cc hv hcc
  simp only [iop, hv1]
  have e : next (wx (next (wx s rd (rx s rd * 2 ^ 11))) rd (bor (v * 2048) (enc cc))) =
      setPc (wx s rd (v * 2048 + cc)) (s.pc + 8) := by
    simp only [next, setPc, wx, St.mk.injEq, and_true, true_and]
    refine ⟨?_, by omega⟩
    funext r'; split
    · rw [hb]; unfold W; omega
    · rfl
  rw [e]; exact h

theorem imm_lands {base : Int} {lab : Nat → Int} {rest : List Item} {s : St} {P : St → Prop}
    (rd n : Nat) (hrd : rd ≠ 0) (hn : n < 18446744073709551616) (hp : s.pc = 0)
    (h : Lands base (code lab (imm rd n ++ rest)) (setPc (wx s rd n) 44) P) :
    Lands base (code lab (imm rd n ++ rest)) s P := by
  refine lands_step 0 (by omega) rfl rfl ?_
  refine chunk_lands 1 rd hrd (n / 2 ^ 55 : Nat) (n / 2 ^ 44 % 2048 : Nat) (by omega) (by omega)
    (by simp only [next_pc, wx_pc, hp]; omega) rfl rfl
    (by simp only [rx_next, rx_wx, hrd, reduceIte, iop, zero, rx_zero, W]; omega) ?_
  refine chunk_lands 3 rd hrd (n / 2 ^ 44 : Nat) (n / 2 ^ 33 % 2048 : Nat) (by omega) (by omega)
    (by simp only [setPc_pc, next_pc, wx_pc, hp]; omega) rfl rfl
    (by simp only [rx_setPc, rx_wx, hrd, reduceIte, W]; omega) ?_
  refine chunk_lands 5 rd hrd (n / 2 ^ 33 : Nat) (n / 2 ^ 22 % 2048 : Nat) (by omega) (by omega)
    (by simp only [setPc_pc, next_pc, wx_pc, hp]; omega) rfl rfl
    (by simp only [rx_setPc, rx_wx, hrd, reduceIte, W]; omega) ?_
  refine chunk_lands 7 rd hrd (n / 2 ^ 22 : Nat) (n / 2 ^ 11 % 2048 : Nat) (by omega) (by omega)
    (by simp only [setPc_pc, next_pc, wx_pc, hp]; omega) rfl rfl
    (by simp only [rx_setPc, rx_wx, hrd, reduceIte, W]; omega) ?_
  refine chunk_lands 9 rd hrd (n / 2 ^ 11 : Nat) (n % 2048 : Nat) (by omega) (by omega)
    (by simp only [setPc_pc, next_pc, wx_pc, hp]; omega) rfl rfl
    (by simp only [rx_setPc, rx_wx, hrd, reduceIte, W]; omega) ?_
  refine lands_congr ?_ h
  simp only [next, setPc, wx, St.mk.injEq, and_true, true_and]
  refine ⟨?_, by omega⟩
  funext r'
  repeat' split
  all_goals first | rfl | (unfold W; omega)

/-- `imm_lands` for an immediate at index `j` of any code `c`. -/
theorem imm_lands_at {base : Int} {c rest : List Inst} {s : St} {P : St → Prop}
    (j rd n : Nat) (hrd : rd ≠ 0) (hn : n < 18446744073709551616) (hp : s.pc = 4 * j)
    (hd : c.drop j = code (fun _ => 0) (imm rd n) ++ rest)
    (h : Lands base c (setPc (wx s rd n) (s.pc + 44)) P) : Lands base c s P := by
  have g : ∀ i, c[j + i]? = (code (fun _ => 0) (imm rd n) ++ rest)[i]? := fun i => by
    rw [← hd, List.getElem?_drop]
  refine lands_step j (by omega) ((g 0).trans rfl) rfl ?_
  refine chunk_lands (j + 1) rd hrd (n / 2 ^ 55 : Nat) (n / 2 ^ 44 % 2048 : Nat) (by omega)
    (by omega) (by simp only [next_pc, wx_pc, hp]; omega) ((g 1).trans rfl) ((g 2).trans rfl)
    (by simp only [rx_next, rx_wx, hrd, reduceIte, iop, zero, rx_zero, W]; omega) ?_
  refine chunk_lands (j + 3) rd hrd (n / 2 ^ 44 : Nat) (n / 2 ^ 33 % 2048 : Nat) (by omega)
    (by omega) (by simp only [setPc_pc, next_pc, wx_pc, hp]; omega) ((g 3).trans rfl)
    ((g 4).trans rfl) (by simp only [rx_setPc, rx_wx, hrd, reduceIte, W]; omega) ?_
  refine chunk_lands (j + 5) rd hrd (n / 2 ^ 33 : Nat) (n / 2 ^ 22 % 2048 : Nat) (by omega)
    (by omega) (by simp only [setPc_pc, next_pc, wx_pc, hp]; omega) ((g 5).trans rfl)
    ((g 6).trans rfl) (by simp only [rx_setPc, rx_wx, hrd, reduceIte, W]; omega) ?_
  refine chunk_lands (j + 7) rd hrd (n / 2 ^ 22 : Nat) (n / 2 ^ 11 % 2048 : Nat) (by omega)
    (by omega) (by simp only [setPc_pc, next_pc, wx_pc, hp]; omega) ((g 7).trans rfl)
    ((g 8).trans rfl) (by simp only [rx_setPc, rx_wx, hrd, reduceIte, W]; omega) ?_
  refine chunk_lands (j + 9) rd hrd (n / 2 ^ 11 : Nat) (n % 2048 : Nat) (by omega) (by omega)
    (by simp only [setPc_pc, next_pc, wx_pc, hp]; omega) ((g 9).trans rfl) ((g 10).trans rfl)
    (by simp only [rx_setPc, rx_wx, hrd, reduceIte, W]; omega) ?_
  refine lands_congr ?_ h
  simp only [next, setPc, wx, St.mk.injEq, and_true, true_and]
  refine ⟨?_, by omega⟩
  funext r'
  repeat' split
  all_goals first | rfl | (unfold W; omega)

theorem exec_ld (base : Int) (s : St) (rd r1 : Nat) (imm A : Int) (hA : enc (rx s r1 + imm) = A)
    (h8 : A % 8 = 0) : exec base (.ld rd r1 imm) s = some (next (wx s rd (s.mem A))) := by
  simp only [exec, hA, h8, reduceIte]

theorem exec_sd (base : Int) (s : St) (r2 r1 : Nat) (imm A : Int) (hA : enc (rx s r1 + imm) = A)
    (h8 : A % 8 = 0) : exec base (.sd r2 r1 imm) s = some (next (wmem s A (rx s r2))) := by
  simp only [exec, hA, h8, reduceIte]

theorem addr_inj {fr : Frame} {l l' : Loc} (hok : fr.Ok) (hv : fr.Valid l)
    (hv' : fr.Valid l') (h : fr.addr l' = fr.addr l) : l' = l := by
  have := hok.out_le; have := hok.apart; have := hok.nonneg
  cases l <;> cases l' <;> simp only [Frame.Valid, Frame.addr] at hv hv' h <;>
    first | (congr 1; omega) | omega

theorem upd_frame {fr : Frame} {l : Loc} {A : Int} (hok : fr.Ok) (hv : fr.Valid l)
    (hA : A = fr.addr l)
    (v : Int) (mm : Store) (l' : Loc) (hl' : fr.Valid l') :
    (if fr.addr l' = A then v else mm l') = upd mm l v l' := by
  unfold upd; subst hA
  by_cases e : l' = l
  · subst e; simp
  · rw [ite_eq_right (fun h => e (addr_inj hok hv hl' h)), ite_eq_right e]

private theorem rx_word {s : St} (h : ∀ r, Word (s.x r)) (r : Nat) : Word (rx s r) := by
  unfold rx; split
  · unfold Word W; omega
  · exact h r

private theorem wx_words {s : St} {r : Nat} {v : Int} (h : ∀ r', Word (s.x r')) :
    ∀ r', Word ((wx s r v).x r') := fun r' => by
  simp only [wx]; split
  · exact word_mod v
  · exact h r'

private theorem wf_words {s : St} {r : Nat} {v : Int} (h : ∀ r', Word (s.x r')) :
    ∀ r', Word ((wf s r v).x r') := h

private theorem setPc_words {s : St} {p : Int} (h : ∀ r', Word (s.x r')) :
    ∀ r', Word ((setPc s p).x r') := h

private theorem next_words {s : St} (h : ∀ r', Word (s.x r')) :
    ∀ r', Word ((next s).x r') := h

private theorem wmem_words {s : St} {a v : Int} (h : ∀ r', Word (s.x r')) :
    ∀ r', Word ((wmem s a v).x r') := h

private theorem wx_mwords {s : St} {r : Nat} {v : Int} (h : ∀ a, Word (s.mem a)) :
    ∀ a, Word ((wx s r v).mem a) := h

private theorem wf_mwords {s : St} {r : Nat} {v : Int} (h : ∀ a, Word (s.mem a)) :
    ∀ a, Word ((wf s r v).mem a) := h

private theorem setPc_mwords {s : St} {p : Int} (h : ∀ a, Word (s.mem a)) :
    ∀ a, Word ((setPc s p).mem a) := h

private theorem next_mwords {s : St} (h : ∀ a, Word (s.mem a)) :
    ∀ a, Word ((next s).mem a) := h

private theorem wmem_mwords {s : St} {a v : Int} (h : ∀ a', Word (s.mem a')) (hv : Word v) :
    ∀ a', Word ((wmem s a v).mem a') := fun a' => by
  simp only [wmem_mem]; split
  · exact hv
  · exact h a'

private theorem regX_props (r : Reg) :
    regX r ≠ 0 ∧ regX r ≠ sp ∧ regX r ≠ s0 ∧ regX r ≠ t0 ∧ regX r ≠ t1 ∧ regX r ≠ zero := by
  cases r <;> decide

private theorem regX_eq_a0 (r : Reg) : (a0 = regX r) ↔ r = .r0 := by cases r <;> decide
private theorem regX_eq_a1 (r : Reg) : (a1 = regX r) ↔ r = .r1 := by cases r <;> decide
private theorem regX_eq_a2 (r : Reg) : (a2 = regX r) ↔ r = .r2 := by cases r <;> decide

section Instr
set_option linter.unusedSectionVars false
variable (fr : Frame) (base : Int) (lab : Nat → Int) (k : Bool) (m : Mach) (s : St)
  (hc : Corr fr k m s) (hp : s.pc = 0)
include hc hp

/-- The simplifier set for pc equations and register reads of a symbolic run. -/
macro "rv_simp" "[" hs:Lean.Parser.Tactic.simpLemma,* "]" : tactic => `(tactic|
  simp only [next_pc, setPc_pc, wx_pc, wf_pc, wmem_pc, bcond, rx_wx, rx_next, rx_setPc, rx_wf,
    rx_wmem, rx_zero, rop, iop, Nat.reduceEqDiff, reduceIte, ite_true, ite_false, pc_add_sub,
    decide_eq_true_eq, decide_not, Bool.not_eq_true', Nat.reduceAdd, Int.natCast_add,
    Int.cast_ofNat_Int, Int.natCast_one, Int.reduceMul, Int.reduceAdd, List.length_cons,
    List.length_nil, setReg_reg, setReg_mem, wx_mem, next_mem, setPc_mem, wf_mem, wmem_mem,
    reduceCtorEq, decide_false, decide_true, Bool.false_eq_true, Bool.true_eq_false, eq_self_iff_true,
    Int.reducePow, Nat.reducePow, decide_eq_false_iff_not, ite01_mod, W, H, $hs,*])

/-- Rewrite word readings into linear arithmetic over literals (at the
given locations): `neg?` and `toS` of words become divisions by `2^63`. -/
macro "rv_norm" loc:(Lean.Parser.Tactic.location)? : tactic => `(tactic| (
  try simp only [neg_eq_iff, ne_eq, ite01_mod, ite01_eq, ite01_eq_one, ite01_eq_zero] $[$loc]?
  try simp only [neg?] $[$loc]?
  try simp only [W, H, enc] $[$loc]?
  try simp (disch := omega) only [toS_word] $[$loc]?
  try simp only [decide_eq_decide, decide_eq_true_eq, ne_eq] $[$loc]?))

/-- Close an arithmetic goal over words. -/
macro "rv_arith" : tactic => `(tactic| (
  rv_norm at *
  repeat' split
  all_goals rv_norm at *
  all_goals omega))

/-- Fast pc-only simplifier for symbolic runs. -/
macro "rv_pc" "[" hs:Lean.Parser.Tactic.simpLemma,* "]" : tactic => `(tactic|
  (first
    | (simp only [next_pc, setPc_pc, wx_pc, wf_pc, wmem_pc, $hs,*]; omega)
    | (rv_simp [$hs,*] <;> first | omega | rv_arith)))

/-- Advance over the instruction at index `k`. -/
macro "rv" k:num "[" hs:Lean.Parser.Tactic.simpLemma,* "]" : tactic => `(tactic|
  refine lands_step $k (by rv_pc [$hs,*]) rfl rfl ?_)

macro "rv_unfold" : tactic => `(tactic|
  simp only [emit, branchTo, code, placeL_nil, placeL_cons, atL, ovf, intMin, Rv64.lt, Rv64.addi, fopOf,
    List.cons_append, List.nil_append, a0, a1, a2, t0, t1, zero, Sign.s, reduceIte])

/-- Linearly discharge `∀ r, Word (s'.x r)` without splitting `if` trees. -/
macro "rv_words" hc:ident : tactic => `(tactic|
  (repeat' first
    | exact ($hc).words
    | refine wx_words ?_
    | refine wf_words ?_
    | refine setPc_words ?_
    | refine next_words ?_
    | refine wmem_words ?_))

/-- Linearly discharge `∀ a, Word (s'.mem a)` without splitting `if` trees. -/
macro "rv_mwords" hc:ident : tactic => `(tactic|
  (repeat' first
    | exact ($hc).mwords
    | refine wx_mwords ?_
    | refine wf_mwords ?_
    | refine setPc_mwords ?_
    | refine next_mwords ?_
    | refine wmem_mwords ?_ (rx_word (by rv_words $hc) _)))

/-- The relation at the end of a fall-through run. -/
macro "rv_corr" hc:ident "[" hs:Lean.Parser.Tactic.simpLemma,* "]" : tactic => `(tactic| (
  refine ⟨?_, ?_, ?_, ?_, fun l hl => ?_, ?_, ?_, ?_⟩
  · first
      | (rv_words $hc)
      | (intro r; simp only [wx_x, next_x, setPc_x, wf_x, wmem_x]; repeat' split; all_goals first | exact word_mod _ | exact ($hc).words r)
  · first
      | (rv_mwords $hc)
      | (intro a; simp only [wx_mem, next_mem, setPc_mem, wf_mem, wmem_mem]; repeat' split; all_goals try simp only [rx_wx, rx_next, rx_setPc, rx_wf, rx_wmem, Nat.reduceEqDiff, reduceIte, a0, a1, a2, t0, t1, regX]; all_goals first | exact ($hc).mwords a | exact ($hc).word _)
  · rv_simp [($hc).sp, $hs,*]
  · rv_simp [($hc).s0, $hs,*]
  · rv_simp [($hc).frame l hl, hl, $hs,*]
  all_goals try (rv_simp [($hc).r0, ($hc).r1, $hs,*] <;> first | omega | rfl | rv_arith)
  all_goals try (intro hk; rv_simp [$hs,*]; first | exact ($hc).r2 (by simpa [flag] using hk) | omega | rfl | rv_arith)
  all_goals intro hk; simp [flag] at hk))

macro "rv_fin" hc:ident "[" hs:Lean.Parser.Tactic.simpLemma,* "]" : tactic => `(tactic| (
  refine lands_done ⟨by rv_pc [$hs,*], ?_⟩
  rv_corr $hc [$hs,*]))

/-- Finish at a state whose pc is the given target. -/
macro "rv_end" "[" hs:Lean.Parser.Tactic.simpLemma,* "]" : tactic => `(tactic|
  exact lands_done (by rv_pc [$hs,*]))

/-- Advance over a load or store at index `k` whose address is `A`. -/
macro "rvm" k:num ex:ident A:term:max "[" hs:Lean.Parser.Tactic.simpLemma,* "]" : tactic => `(tactic|
  refine lands_step $k (by rv_pc [$hs,*]) rfl
    ($ex _ _ _ _ _ $A (by rv_simp [$hs,*] <;> rv_norm <;> omega) (by omega)) ?_)

theorem sim_addchk_u :
    RSim fr base lab (flag (.addchk .u) k) (code lab (emit (.addchk .u))) s
      (Mach.step (.addchk .u) m) := by
  have ha := hc.word 10; have hb := hc.word 11; have hc2 := hc.word 12
  have h0 := hc.r0; have h1 := hc.r1
  rw [h0] at ha; rw [h1] at hb
  unfold Word W at ha hb hc2
  simp only [Mach.step]
  by_cases h : m.reg .r0 + m.reg .r1 ≥ W
  · rw [ite_eq_left h]; intro _
    rv_unfold
    rv 0 [hp, h0, h1, h]
    rv 1 [hp, h0, h1, h]
    rv 2 [hp, h0, h1, h]
    rv_end [hp, h0, h1, h]
  · rw [ite_eq_right h]
    rv_unfold
    rv 0 [hp, h0, h1, h]
    rv 1 [hp, h0, h1, h]
    rv_fin hc [hp, h0, h1, h]

theorem sim_addchk_s :
    RSim fr base lab (flag (.addchk .s) k) (code lab (emit (.addchk .s))) s
      (Mach.step (.addchk .s) m) := by
  have ha := hc.word 10; have hb := hc.word 11; have hc2 := hc.word 12
  have h0 := hc.r0; have h1 := hc.r1
  rw [h0] at ha; rw [h1] at hb
  unfold Word W at ha hb hc2
  simp only [Mach.step]
  by_cases h : neg? (m.reg .r0) = neg? (m.reg .r1) ∧
      neg? ((m.reg .r0 + m.reg .r1) % W) ≠ neg? (m.reg .r0)
  · rw [ite_eq_left h]; intro _
    rv_norm at h
    rv_unfold
    rv 0 [hp, h0, h1, h]
    rv 1 [hp, h0, h1, h]
    rv 2 [hp, h0, h1, h]
    rv 3 [hp, h0, h1, h]
    rv 4 [hp, h0, h1, h]
    rv 5 [hp, h0, h1, h]
    rv_end [hp, h0, h1, h]
  · rw [ite_eq_right h]
    rv_norm at h
    rv_unfold
    rv 0 [hp, h0, h1, h]
    rv 1 [hp, h0, h1, h]
    rv 2 [hp, h0, h1, h]
    rv 3 [hp, h0, h1, h]
    rv 4 [hp, h0, h1, h]
    rv_fin hc [hp, h0, h1, h]

theorem sim_subchk_u :
    RSim fr base lab (flag (.subchk .u) k) (code lab (emit (.subchk .u))) s
      (Mach.step (.subchk .u) m) := by
  have ha := hc.word 10; have hb := hc.word 11; have hc2 := hc.word 12
  have h0 := hc.r0; have h1 := hc.r1
  rw [h0] at ha; rw [h1] at hb
  unfold Word W at ha hb hc2
  simp only [Mach.step]
  by_cases h : m.reg .r0 < m.reg .r1
  · rw [ite_eq_left h]; intro _
    rv_unfold
    rv 0 [hp, h0, h1, h]
    rv 1 [hp, h0, h1, h]
    rv_end [hp, h0, h1, h]
  · rw [ite_eq_right h]
    rv_unfold
    rv 0 [hp, h0, h1, h]
    rv 2 [hp, h0, h1, h]
    rv_fin hc [hp, h0, h1, h]

theorem sim_subchk_s :
    RSim fr base lab (flag (.subchk .s) k) (code lab (emit (.subchk .s))) s
      (Mach.step (.subchk .s) m) := by
  have ha := hc.word 10; have hb := hc.word 11; have hc2 := hc.word 12
  have h0 := hc.r0; have h1 := hc.r1
  rw [h0] at ha; rw [h1] at hb
  unfold Word W at ha hb hc2
  simp only [Mach.step]
  by_cases h : neg? (m.reg .r0) ≠ neg? (m.reg .r1) ∧
      neg? ((m.reg .r0 - m.reg .r1) % W) ≠ neg? (m.reg .r0)
  · rw [ite_eq_left h]; intro _
    rv_norm at h
    rv_unfold
    rv 0 [hp, h0, h1, h]
    rv 1 [hp, h0, h1, h]
    rv 2 [hp, h0, h1, h]
    rv 3 [hp, h0, h1, h]
    rv 4 [hp, h0, h1, h]
    rv 5 [hp, h0, h1, h]
    rv_end [hp, h0, h1, h]
  · rw [ite_eq_right h]
    rv_norm at h
    rv_unfold
    rv 0 [hp, h0, h1, h]
    rv 1 [hp, h0, h1, h]
    rv 2 [hp, h0, h1, h]
    rv 3 [hp, h0, h1, h]
    rv 4 [hp, h0, h1, h]
    rv_fin hc [hp, h0, h1, h]

theorem sim_wrap (op : WrapOp) :
    RSim fr base lab (flag (.wrap op) k) (code lab (emit (.wrap op))) s
      (Mach.step (.wrap op) m) := by
  have ha := hc.word 10; have hb := hc.word 11; have hc2 := hc.word 12
  have h0 := hc.r0; have h1 := hc.r1
  rw [h0] at ha; rw [h1] at hb
  unfold Word W at ha hb hc2
  simp only [Mach.step]
  cases op <;>
  · rv_unfold
    rv 0 [hp, h0, h1]
    rv_fin hc [hp, h0, h1, wrapOp]

theorem sim_trapgtu (h2 : k = true) :
    RSim fr base lab (flag .trapgtu k) (code lab (emit .trapgtu)) s (Mach.step .trapgtu m) := by
  have ha := hc.word 10; have hb := hc.word 11; have hc2 := hc.word 12
  have h0 := hc.r0; have h1 := hc.r1
  rw [h0] at ha; rw [h1] at hb
  unfold Word W at ha hb hc2
  simp only [Mach.step]
  have e2 := hc.r2 h2
  rw [e2] at hc2
  by_cases h : m.reg .r0 > m.reg .r2
  · rw [ite_eq_left h]; intro _
    rv_unfold
    rv 0 [hp, h0, h1, e2]
    rv 1 [hp, h0, h1, h]
    rv_end [hp, h0, h1, h]
  · rw [ite_eq_right h]
    rv_unfold
    rv 0 [hp, h0, h1, e2]
    rv_fin hc [hp, h0, h1, e2]

theorem sim_trapzero :
    RSim fr base lab (flag .trapzero k) (code lab (emit .trapzero)) s (Mach.step .trapzero m) := by
  have ha := hc.word 10; have hb := hc.word 11; have hc2 := hc.word 12
  have h0 := hc.r0; have h1 := hc.r1
  rw [h0] at ha; rw [h1] at hb
  unfold Word W at ha hb hc2
  simp only [Mach.step]
  by_cases h : m.reg .r1 = 0
  · rw [ite_eq_left h]; intro _
    rv_unfold
    rv 0 [hp, h0, h1, h]
    rv 1 [hp, h0, h1, h]
    rv_end [hp, h0, h1, h]
  · rw [ite_eq_right h]
    rv_unfold
    rv 0 [hp, h0, h1, h]
    rv_fin hc [hp, h0, h1, h]

theorem sim_trapdivovf :
    RSim fr base lab (flag .trapdivovf k) (code lab (emit .trapdivovf)) s
      (Mach.step .trapdivovf m) := by
  have ha := hc.word 10; have hb := hc.word 11; have hc2 := hc.word 12
  have h0 := hc.r0; have h1 := hc.r1
  rw [h0] at ha; rw [h1] at hb
  unfold Word W at ha hb hc2
  simp only [Mach.step]
  by_cases h : m.reg .r0 = H ∧ m.reg .r1 = W - 1
  · rw [ite_eq_left h]; intro _
    rv_unfold
    rv 0 [hp, h0, h1, h]
    rv 1 [hp, h0, h1, h]
    rv 2 [hp, h0, h1, h]
    rv 3 [hp, h0, h1, h]
    rv 4 [hp, h0, h1, h]
    rv 5 [hp, h0, h1, h]
    rv_end [hp, h0, h1, h]
  · rw [ite_eq_right h]
    rv_unfold
    by_cases ha' : m.reg .r0 = H
    · rv 0 [hp, h0, h1, h]
      rv 1 [hp, h0, h1, h]
      rv 2 [hp, h0, h1, h]
      rv 3 [hp, h0, h1, h]
      rv 4 [hp, h0, h1, h]
      rv_fin hc [hp, h0, h1, h]
    · rv 0 [hp, h0, h1, h]
      rv 1 [hp, h0, h1, h]
      rv 2 [hp, h0, h1, h]
      rv_fin hc [hp, h0, h1, h]

theorem sim_negchk_s :
    RSim fr base lab (flag (.negchk .s) k) (code lab (emit (.negchk .s))) s
      (Mach.step (.negchk .s) m) := by
  have ha := hc.word 10; have hb := hc.word 11; have hc2 := hc.word 12
  have h0 := hc.r0; have h1 := hc.r1
  rw [h0] at ha; rw [h1] at hb
  unfold Word W at ha hb hc2
  simp only [Mach.step]
  by_cases h : m.reg .r0 = H
  · rw [ite_eq_left h]; intro _
    rv_unfold
    rv 0 [hp, h0, h1, h]
    rv 1 [hp, h0, h1, h]
    rv 2 [hp, h0, h1, h]
    rv 3 [hp, h0, h1, h]
    rv_end [hp, h0, h1, h]
  · rw [ite_eq_right h]
    rv_unfold
    rv 0 [hp, h0, h1, h]
    rv 1 [hp, h0, h1, h]
    rv 2 [hp, h0, h1, h]
    rv 4 [hp, h0, h1, h]
    rv_fin hc [hp, h0, h1, h]

theorem sim_negchk_u :
    RSim fr base lab (flag (.negchk .u) k) (code lab (emit (.negchk .u))) s
      (Mach.step (.negchk .u) m) := by
  have ha := hc.word 10; have hb := hc.word 11; have hc2 := hc.word 12
  have h0 := hc.r0; have h1 := hc.r1
  rw [h0] at ha; rw [h1] at hb
  unfold Word W at ha hb hc2
  simp only [Mach.step]
  by_cases h : m.reg .r0 ≠ 0
  · rw [ite_eq_left h]; intro _
    rv_unfold
    rv 0 [hp, h0, h1, h]
    rv 1 [hp, h0, h1, h]
    rv_end [hp, h0, h1, h]
  · rw [ite_eq_right h]
    have h' : m.reg .r0 = 0 := by omega
    rv_unfold
    rv 0 [hp, h0, h1, h]
    rv_fin hc [hp, h0, h']

theorem sim_trap (f : Failure) :
    RSim fr base lab (flag (.trap f) k) (code lab (emit (.trap f))) s (Mach.step (.trap f) m) := by
  simp only [Mach.step]
  intro _
  rv_unfold
  rv 0 [hp]
  rv_end [hp]
theorem sim_mulchk_s :
    RSim fr base lab (flag (.mulchk .s) k) (code lab (emit (.mulchk .s))) s
      (Mach.step (.mulchk .s) m) := by
  have ha := hc.word 10; have hb := hc.word 11; have hc2 := hc.word 12
  have h0 := hc.r0; have h1 := hc.r1
  rw [h0] at ha; rw [h1] at hb
  unfold Word at ha hb hc2
  have hm := mul_mod_toS _ _ ha hb
  have hB := mulS_bound _ _ ha hb
  obtain ⟨P, hP⟩ : ∃ P, toS (m.reg .r0) * toS (m.reg .r1) = P := ⟨_, rfl⟩
  rw [hP] at hm hB
  unfold W at ha hb hc2 hm
  simp only [Mach.step]
  rw [hP]
  by_cases h : toS (P % W) ≠ P
  · rw [ite_eq_left h]; intro _
    rv_unfold
    rv 0 [hp, h0, h1, hP, hm]
    rv 1 [hp, h0, h1, hP, hm]
    rv 2 [hp, h0, h1, hP, hm]
    rv 3 [hp, h0, h1, hP, hm]
    rv 4 [hp, h0, h1, hP, hm]
    rv_end [hp, h0, h1, hP, hm]
  · rw [ite_eq_right h]
    rv_unfold
    rv 0 [hp, h0, h1, hP, hm]
    rv 1 [hp, h0, h1, hP, hm]
    rv 2 [hp, h0, h1, hP, hm]
    rv 3 [hp, h0, h1, hP, hm]
    rv_fin hc [hp, h0, h1, hP, hm]

theorem sim_mulchk_u :
    RSim fr base lab (flag (.mulchk .u) k) (code lab (emit (.mulchk .u))) s
      (Mach.step (.mulchk .u) m) := by
  have ha := hc.word 10; have hb := hc.word 11; have hc2 := hc.word 12
  have h0 := hc.r0; have h1 := hc.r1
  rw [h0] at ha; rw [h1] at hb
  unfold Word at ha hb hc2
  have hB := mulU_bound _ _ ha hb
  obtain ⟨P, hP⟩ : ∃ P, m.reg .r0 * m.reg .r1 = P := ⟨_, rfl⟩
  rw [hP] at hB
  unfold W at ha hb hc2
  simp only [Mach.step]
  rw [hP]
  by_cases h : P / W ≠ 0
  · rw [ite_eq_left h]; intro _
    rv_unfold
    rv 0 [hp, h0, h1, hP]
    rv 1 [hp, h0, h1, hP]
    rv 2 [hp, h0, h1, hP]
    rv 3 [hp, h0, h1, hP]
    rv_end [hp, h0, h1, hP]
  · rw [ite_eq_right h]
    rv_unfold
    rv 0 [hp, h0, h1, hP]
    rv 1 [hp, h0, h1, hP]
    rv 2 [hp, h0, h1, hP]
    rv_fin hc [hp, h0, h1, hP]
theorem sim_div_s :
    RSim fr base lab (flag (.div .s) k) (code lab (emit (.div .s))) s (Mach.step (.div .s) m) := by
  have ha := hc.word 10; have hb := hc.word 11; have hc2 := hc.word 12
  have h0 := hc.r0; have h1 := hc.r1
  rw [h0] at ha; rw [h1] at hb
  unfold Word W at ha hb hc2
  simp only [Mach.step]
  by_cases h : m.reg .r1 = 0 ∨ (m.reg .r0 = H ∧ m.reg .r1 = W - 1)
  · rw [ite_eq_left h]; intro hf; exact absurd rfl hf
  · rw [ite_eq_right h]
    have hb0 : m.reg .r1 ≠ 0 := fun e => h (Or.inl e)
    rv_unfold
    rv 0 [hp, h0, h1, hb0]
    rv_fin hc [hp, h0, h1, hb0, enc]

theorem sim_div_u :
    RSim fr base lab (flag (.div .u) k) (code lab (emit (.div .u))) s (Mach.step (.div .u) m) := by
  have ha := hc.word 10; have hb := hc.word 11; have hc2 := hc.word 12
  have h0 := hc.r0; have h1 := hc.r1
  rw [h0] at ha; rw [h1] at hb
  unfold Word W at ha hb hc2
  simp only [Mach.step]
  by_cases h : m.reg .r1 = 0
  · rw [ite_eq_left h]; intro hf; exact absurd rfl hf
  · rw [ite_eq_right h]
    have hq : m.reg .r0 / m.reg .r1 % 18446744073709551616 = m.reg .r0 / m.reg .r1 := by
      have := Int.ediv_nonneg ha.1 hb.1
      have := Int.ediv_le_self (m.reg .r1) ha.1
      omega
    rv_unfold
    rv 0 [hp, h0, h1, h]
    rv_fin hc [hp, h0, h1, h, hq]

theorem sim_rem_s :
    RSim fr base lab (flag (.rem .s) k) (code lab (emit (.rem .s))) s (Mach.step (.rem .s) m) := by
  have ha := hc.word 10; have hb := hc.word 11; have hc2 := hc.word 12
  have h0 := hc.r0; have h1 := hc.r1
  rw [h0] at ha; rw [h1] at hb
  unfold Word W at ha hb hc2
  simp only [Mach.step]
  by_cases h : m.reg .r1 = 0
  · rw [ite_eq_left h]; intro hf; exact absurd rfl hf
  · rw [ite_eq_right h]
    by_cases hm : toS (m.reg .r1) = -1
    · rw [ite_eq_left hm]
      have ht : (toS (m.reg .r0)).tmod (toS (m.reg .r1)) = 0 := by rw [hm, Int.tmod_neg]; exact Int.tmod_one _
      rv_unfold
      rv 0 [hp, h0, h1, h]
      rv_fin hc [hp, h0, h1, h, ht]
    · rw [ite_eq_right hm]
      rv_unfold
      rv 0 [hp, h0, h1, h]
      rv_fin hc [hp, h0, h1, h, enc]

theorem sim_rem_u :
    RSim fr base lab (flag (.rem .u) k) (code lab (emit (.rem .u))) s (Mach.step (.rem .u) m) := by
  have ha := hc.word 10; have hb := hc.word 11; have hc2 := hc.word 12
  have h0 := hc.r0; have h1 := hc.r1
  rw [h0] at ha; rw [h1] at hb
  unfold Word W at ha hb hc2
  simp only [Mach.step]
  by_cases h : m.reg .r1 = 0
  · rw [ite_eq_left h]; intro hf; exact absurd rfl hf
  · rw [ite_eq_right h]
    have hq : m.reg .r0 % m.reg .r1 % 18446744073709551616 = m.reg .r0 % m.reg .r1 := by
      have := Int.emod_nonneg (m.reg .r0) h
      have := Int.emod_lt_of_pos (m.reg .r0) (show 0 < m.reg .r1 by omega)
      omega
    rv_unfold
    rv 0 [hp, h0, h1, h]
    rv_fin hc [hp, h0, h1, h, hq]
theorem sim_xorone :
    RSim fr base lab (flag .xorone k) (code lab (emit .xorone)) s (Mach.step .xorone m) := by
  have ha := hc.word 10; have hb := hc.word 11; have hc2 := hc.word 12
  have h0 := hc.r0; have h1 := hc.r1
  rw [h0] at ha; rw [h1] at hb
  unfold Word W at ha hb hc2
  simp only [Mach.step]
  have hx := bxor_one _ ha
  rv_unfold
  rv 0 [hp, h0, h1]
  rv_fin hc [hp, h0, h1, hx]

theorem sim_bit (op : BitOp) :
    RSim fr base lab (flag (.bit op) k) (code lab (emit (.bit op))) s
      (Mach.step (.bit op) m) := by
  have ha := hc.word 10; have hb := hc.word 11; have hc2 := hc.word 12
  have h0 := hc.r0; have h1 := hc.r1
  rw [h0] at ha; rw [h1] at hb
  unfold Word W at ha hb hc2
  simp only [Mach.step]
  have hx := bit_mod op _ _ ha hb
  cases op <;> simp only [bitR, rop] at hx <;>
  · rv_unfold
    rv 0 [hp, h0, h1]
    rv_fin hc [hp, h0, h1, hx]

theorem sim_andr2 (h2 : k = true) :
    RSim fr base lab (flag .andr2 k) (code lab (emit .andr2)) s (Mach.step .andr2 m) := by
  have ha := hc.word 10; have hb := hc.word 11; have hc2 := hc.word 12
  have h0 := hc.r0; have h1 := hc.r1
  rw [h0] at ha; rw [h1] at hb
  unfold Word W at ha hb hc2
  simp only [Mach.step]
  have e2 := hc.r2 h2
  have hx := band_mod (m.reg .r0) (m.reg .r2) ha
  rv_unfold
  rv 0 [hp, h0, h1, e2]
  rv_fin hc [hp, h0, h1, e2, hx]

theorem sim_cmp (c : Cond) (sg : Sign) :
    RSim fr base lab (flag (.cmp c sg) k) (code lab (emit (.cmp c sg))) s
      (Mach.step (.cmp c sg) m) := by
  have ha := hc.word 10; have hb := hc.word 11; have hc2 := hc.word 12
  have h0 := hc.r0; have h1 := hc.r1
  rw [h0] at ha; rw [h1] at hb
  unfold Word W at ha hb hc2
  simp only [Mach.step]
  cases c with
  | eq | ne =>
    cases sg <;> rv_unfold <;>
    · rv 0 [hp, h0, h1]; rv 1 [hp, h0, h1]; rv_fin hc [hp, h0, h1, cond, bxor_ite]
  | le | ge =>
    cases sg <;> rv_unfold <;>
    · rv 0 [hp, h0, h1]; rv 1 [hp, h0, h1]; rv_fin hc [hp, h0, h1, cond, bxor_ite]
  | lt | gt =>
    cases sg <;> rv_unfold <;>
    · rv 0 [hp, h0, h1]; rv_fin hc [hp, h0, h1, cond]

theorem sim_fop (op : FloatOp) :
    RSim fr base lab (flag (.fop op) k) (code lab (emit (.fop op))) s (Mach.step (.fop op) m) := by
  have ha := hc.word 10; have hb := hc.word 11; have hc2 := hc.word 12
  have h0 := hc.r0; have h1 := hc.r1
  rw [h0] at ha; rw [h1] at hb
  unfold Word W at ha hb hc2
  simp only [Mach.step]
  have e0 : m.reg .r0 % 18446744073709551616 = m.reg .r0 := by omega
  have e1 : m.reg .r1 % 18446744073709551616 = m.reg .r1 := by omega
  cases op <;> rv_unfold <;>
  · rv 0 [hp, h0, h1, wf_f, next_f, wx_f, setPc_f, fbits_mod, fword_mod]
    rv 1 [hp, h0, h1, wf_f, next_f, wx_f, setPc_f, fbits_mod, fword_mod]
    rv 2 [hp, h0, h1, wf_f, next_f, wx_f, setPc_f, fbits_mod, fword_mod]
    rv 3 [hp, h0, h1, wf_f, next_f, wx_f, setPc_f, fbits_mod, fword_mod]
    rv_fin hc [hp, h0, h1, wf_f, next_f, wx_f, setPc_f, fbits_mod, fword_mod, e0, e1, Vesper.VerifiedCodegen.fop]

theorem sim_fneg (hn : FNegFlips) :
    RSim fr base lab (flag .fneg k) (code lab (emit .fneg)) s (Mach.step .fneg m) := by
  have ha := hc.word 10; have hb := hc.word 11; have hc2 := hc.word 12
  have h0 := hc.r0; have h1 := hc.r1
  rw [h0] at ha; rw [h1] at hb
  unfold Word W at ha hb hc2
  simp only [Mach.step]
  have e0 : m.reg .r0 % 18446744073709551616 = m.reg .r0 := by omega
  have hf := hn _ ha
  rw [hf]
  rv_unfold
  rv 0 [hp, h0, h1, wf_f, next_f, wx_f, setPc_f, fbits_mod, fword_mod]
  rv 1 [hp, h0, h1, wf_f, next_f, wx_f, setPc_f, fbits_mod, fword_mod]
  rv 2 [hp, h0, h1, wf_f, next_f, wx_f, setPc_f, fbits_mod, fword_mod]
  rv_fin hc [hp, h0, h1, wf_f, next_f, wx_f, setPc_f, fbits_mod, fword_mod, e0, signFlip]

theorem sim_fcmp (c : Cond) :
    RSim fr base lab (flag (.fcmp c) k) (code lab (emit (.fcmp c))) s (Mach.step (.fcmp c) m) := by
  have ha := hc.word 10; have hb := hc.word 11; have hc2 := hc.word 12
  have h0 := hc.r0; have h1 := hc.r1
  rw [h0] at ha; rw [h1] at hb
  unfold Word W at ha hb hc2
  simp only [Mach.step]
  have e0 : m.reg .r0 % 18446744073709551616 = m.reg .r0 := by omega
  have e1 : m.reg .r1 % 18446744073709551616 = m.reg .r1 := by omega
  cases c with
  | ne =>
    rv_unfold
    rv 0 [hp, h0, h1, wf_f, next_f, wx_f, setPc_f, fbits_mod, fword_mod]
    rv 1 [hp, h0, h1, wf_f, next_f, wx_f, setPc_f, fbits_mod, fword_mod]
    rv 2 [hp, h0, h1, wf_f, next_f, wx_f, setPc_f, fbits_mod, fword_mod]
    rv 3 [hp, h0, h1, wf_f, next_f, wx_f, setPc_f, fbits_mod, fword_mod]
    rv_fin hc [hp, h0, h1, wf_f, next_f, wx_f, setPc_f, fbits_mod, fword_mod, e0, e1, fcond, bxor_ite, ite_bool_not]
  | eq | lt | le | gt | ge =>
    rv_unfold
    rv 0 [hp, h0, h1, wf_f, next_f, wx_f, setPc_f, fbits_mod, fword_mod]
    rv 1 [hp, h0, h1, wf_f, next_f, wx_f, setPc_f, fbits_mod, fword_mod]
    rv 2 [hp, h0, h1, wf_f, next_f, wx_f, setPc_f, fbits_mod, fword_mod]
    rv_fin hc [hp, h0, h1, wf_f, next_f, wx_f, setPc_f, fbits_mod, fword_mod, e0, e1, fcond]

theorem sim_imm (r : Reg) (w : Int) (hw : Word w) :
    RSim fr base lab (flag (.imm r w) k) (code lab (emit (.imm r w))) s (Mach.step (.imm r w) m) := by
  have hn : (((w % 2 ^ 64).toNat : Nat) : Int) = w := by unfold Word W at hw; omega
  simp only [Mach.step, RSim]
  have hw' : w % 18446744073709551616 = w := by unfold Word W at hw; omega
  have hs0 : signedImm (w % 2 ^ 64).toNat % 18446744073709551616 = w := by
    unfold signedImm
    rw [hn]
    split <;> omega
  have hs : signedImm w.toNat % 18446744073709551616 = w := by
    simpa only [Int.reducePow, hw'] using hs0
  by_cases hf : Imm12 (signedImm (w % 2 ^ 64).toNat)
  · simp only [emit, literal, hf, ite_true]
    cases r <;> rv_unfold <;>
      (rv 0 [hp, regX, a0, a1, a2];
       rv_fin hc [hp, hs, hw', Int.zero_add, next_x, wx_x, regX, a0, a1, a2])
  simp only [emit, literal, hf, ite_false]
  refine imm_lands (regX r) _ (by cases r <;> decide) (by omega) hp ?_
  rw [hn]
  cases r <;>
  · refine lands_done ⟨by simp only [setPc_pc, code, imm, placeL_nil, placeL_cons, List.length_cons, List.length_nil, List.append_nil]; rfl, ?_⟩
    rv_corr hc [hp, hw', regX, a0, a1, a2]

private theorem sim_ld_core (r : Reg) (l : Loc) (breg off : Nat) (A : Int)
    (hframe : frame l = (breg, off)) (hbr_ne_t0 : breg ≠ t0) (hbr_ne_0 : breg ≠ 0)
    (hA : enc (rx s breg + (off : Int)) = A) (hA8 : A % 8 = 0)
    (hoff_fit : off < 18446744073709551616)
    (hfr : s.mem A = m.mem l) (hmw : Word (m.mem l)) :
    Lands base (code lab (ldst true (regX r) l)) s fun s' =>
      s'.pc = 4 * (code lab (ldst true (regX r) l)).length ∧
      Corr fr (flag (.ld r l) k) (setReg m r (m.mem l)) s' := by
  have ⟨hr0, hrsp, hrs0, hrt0, _, _⟩ := regX_props r
  unfold Word W at hmw
  by_cases hb : 2048 ≤ off
  · simp only [ldst, hframe, hb, reduceIte, ite_true]
    refine imm_lands t0 off (by decide) hoff_fit hp ?_
    refine lands_step 11 (by simp only [setPc_pc, hp]; omega) rfl rfl ?_
    have haddr : enc (rx (next (wx (setPc (wx s t0 off) 44) t0 (rop .add (rx (setPc (wx s t0 off) 44) t0) (rx (setPc (wx s t0 off) 44) breg)))) t0 + 0) = A := by
      have hbt : breg ≠ 5 := hbr_ne_t0
      simp only [rx_next, rx_wx, rx_setPc, rop, t0, hbt, hbr_ne_0,
        Nat.reduceEqDiff, reduceIte, Int.add_zero]
      have ho : (off : Int) % W = off := by unfold W; omega
      rw [ho, Int.add_comm]; unfold enc at hA ⊢; unfold W at hA ⊢; omega
    refine lands_step 12 (by simp only [next_pc, wx_pc, setPc_pc, hp]; omega) rfl
      (exec_ld _ _ _ _ _ A haddr hA8) ?_
    refine lands_done ⟨by simp only [next_pc, wx_pc, setPc_pc, hp, code, imm, memOp, placeL_nil, placeL_cons, List.length_cons, List.length_nil, List.cons_append, List.nil_append]; rfl, ?_⟩
    have hm_eq : s.mem A = m.mem l := hfr
    have hmw_mod : m.mem l % W = m.mem l := by unfold W; omega
    simp only [sp] at hrsp; simp only [s0] at hrs0
    refine ⟨?_, ?_, ?_, ?_, fun l' hl' => ?_, ?_, ?_, ?_⟩
    · rv_words hc
    · rv_mwords hc
    · simp only [rx_next, rx_wx, rx_setPc, t0, hrsp.symm, Nat.reduceEqDiff, reduceIte, hc.sp]
    · simp only [rx_next, rx_wx, rx_setPc, t0, hrs0.symm, Nat.reduceEqDiff, reduceIte, hc.s0]
    · simp only [next_mem, wx_mem, setPc_mem, setReg_mem, hc.frame l' hl']
    · simp only [rx_next, rx_wx, rx_setPc, next_mem, wx_mem, setPc_mem, hm_eq, hmw_mod,
        a0, t0, Nat.reduceEqDiff, reduceIte, setReg_reg]
      cases r <;> simp [regX, a0, a1, a2, hc.r0]
    · simp only [rx_next, rx_wx, rx_setPc, next_mem, wx_mem, setPc_mem, hm_eq, hmw_mod,
        a1, t0, Nat.reduceEqDiff, reduceIte, setReg_reg]
      cases r <;> simp [regX, a0, a1, a2, hc.r1]
    · intro hk
      simp only [rx_next, rx_wx, rx_setPc, next_mem, wx_mem, setPc_mem, hm_eq, hmw_mod,
        a2, t0, Nat.reduceEqDiff, reduceIte, setReg_reg]
      cases r with
      | r2 => simp [regX, a2]
      | r0 | r1 => simp only [flag] at hk; simp [regX, a0, a1, a2, hc.r2 hk]
  · simp only [ldst, hframe, hb, reduceIte, ite_false, memOp]
    refine lands_step 0 (by simp only [hp]; omega) rfl (exec_ld _ _ _ _ _ A hA hA8) ?_
    refine lands_done ⟨by simp only [next_pc, wx_pc, hp, code, placeL_nil, placeL_cons, List.length_cons, List.length_nil]; rfl, ?_⟩
    have hmw_mod : m.mem l % W = m.mem l := by unfold W; omega
    simp only [sp] at hrsp; simp only [s0] at hrs0
    refine ⟨?_, ?_, ?_, ?_, fun l' hl' => ?_, ?_, ?_, ?_⟩
    · rv_words hc
    · rv_mwords hc
    · simp only [rx_next, rx_wx, hrsp.symm, Nat.reduceEqDiff, reduceIte, hc.sp]
    · simp only [rx_next, rx_wx, hrs0.symm, Nat.reduceEqDiff, reduceIte, hc.s0]
    · simp only [next_mem, wx_mem, setReg_mem, hc.frame l' hl']
    · simp only [rx_next, rx_wx, hfr, hmw_mod, a0, Nat.reduceEqDiff, reduceIte, setReg_reg]
      cases r <;> simp [regX, a0, a1, a2, hc.r0]
    · simp only [rx_next, rx_wx, hfr, hmw_mod, a1, Nat.reduceEqDiff, reduceIte, setReg_reg]
      cases r <;> simp [regX, a0, a1, a2, hc.r1]
    · intro hk
      simp only [rx_next, rx_wx, hfr, hmw_mod, a2, Nat.reduceEqDiff, reduceIte, setReg_reg]
      cases r with
      | r2 => simp [regX, a2]
      | r0 | r1 => simp only [flag] at hk; simp [regX, a0, a1, a2, hc.r2 hk]

theorem sim_ld (r : Reg) (l : Loc) (hok : fr.Ok) (hv : fr.Valid l) (hfl : FrameLoc l) :
    RSim fr base lab (flag (.ld r l) k) (code lab (emit (.ld r l))) s (Mach.step (.ld r l) m) := by
  have hfr := hc.frame l hv
  have hmw := hc.mwords (fr.addr l)
  have hsp := hc.sp; have hs0 := hc.s0
  have ⟨hn, ha8, hle, hfit, _, _⟩ := hok
  unfold W at hfit
  simp only [Mach.step, RSim, emit]
  rw [hfr] at hmw
  rcases l with n | n | n | n
  · simp only [Frame.Valid, Frame.addr] at hv hfr
    exact sim_ld_core fr base lab k m s hc hp r (.slot n) sp (n * 8) (fr.sp + 8 * n) rfl
      (by decide) (by decide) (by simp only [sp, hsp, enc, W]; omega) (by omega)
      (by omega) hfr hmw
  · simp only [Frame.Valid, Frame.addr] at hv hfr
    exact sim_ld_core fr base lab k m s hc hp r (.out n) sp (n * 8) (fr.sp + 8 * n) rfl
      (by decide) (by decide) (by simp only [sp, hsp, enc, W]; omega) (by omega)
      (by omega) hfr hmw
  · simp only [Frame.Valid, Frame.addr] at hv hfr
    exact sim_ld_core fr base lab k m s hc hp r (.inn n) s0 (16 + n * 8) (fr.sp + 8 * fr.words + 16 + 8 * n) rfl
      (by decide) (by decide) (by simp only [s0, hs0, enc, W]; omega) (by omega)
      (by omega) hfr hmw
  · exact hfl.elim

private theorem sim_st_keeps_header_core (l : Loc) (r : Reg) (breg off : Nat) (A : Int)
    (hok : fr.Ok) (hv : fr.Valid l) (hframe : frame l = (breg, off))
    (hbr_ne_t0 : breg ≠ t0) (hbr_ne_0 : breg ≠ 0)
    (hA_eq : A = fr.addr l)
    (hA : enc (rx s breg + (off : Int)) = A) (hA8 : A % 8 = 0)
    (hoff_fit : off < 18446744073709551616)
    (hrv : rx s (regX r) = m.reg r) :
    Lands base (code lab (ldst false (regX r) l)) s fun final =>
      final.pc = 4 * (code lab (ldst false (regX r) l)).length ∧
      Corr fr k {m with mem := upd m.mem l (m.reg r)} final ∧
      FramePreserved fr s final := by
  have disjoint := fr.addr_ne_header hok hv
  rw [← hA_eq] at disjoint
  have ⟨_, _, _, hrt0, _, _⟩ := regX_props r
  by_cases hb : 2048 ≤ off
  · simp only [ldst, hframe, hb, reduceIte, ite_true]
    refine imm_lands t0 off (by decide) hoff_fit hp ?_
    refine lands_step 11 (by simp only [setPc_pc, hp]; omega) rfl rfl ?_
    have haddr : enc (rx (next (wx (setPc (wx s t0 off) 44) t0 (rop .add (rx (setPc (wx s t0 off) 44) t0) (rx (setPc (wx s t0 off) 44) breg)))) t0 + 0) = A := by
      have hbt : breg ≠ 5 := hbr_ne_t0
      simp only [rx_next, rx_wx, rx_setPc, rop, t0, hbt, hbr_ne_0,
        Nat.reduceEqDiff, reduceIte, Int.add_zero]
      have ho : (off : Int) % W = off := by unfold W; omega
      rw [ho, Int.add_comm]; unfold enc at hA ⊢; unfold W at hA ⊢; omega
    refine lands_step 12 (by simp only [next_pc, wx_pc, setPc_pc, hp]; omega) rfl
      (exec_sd _ _ _ _ _ A haddr hA8) ?_
    have hval : rx (next (wx (setPc (wx s t0 off) 44) t0 (rop .add (rx (setPc (wx s t0 off) 44) t0) (rx (setPc (wx s t0 off) 44) breg)))) (regX r) = m.reg r := by
      simp only [rx_next, rx_wx, rx_setPc, (regX_props r).1, hrt0, reduceIte, hrv]
    refine lands_done ⟨by simp only [next_pc, wmem_pc, wx_pc, setPc_pc, hp, code, imm, memOp, placeL_nil, placeL_cons, List.length_cons, List.length_nil, List.cons_append, List.nil_append]; rfl, ?_, ?_⟩
    · refine ⟨?_, ?_, ?_, ?_, fun l' hl' => ?_, ?_, ?_, ?_⟩
      · rv_words hc
      · rv_mwords hc
      · simp only [rx_next, rx_wmem, rx_wx, rx_setPc, sp, t0, Nat.reduceEqDiff, reduceIte]; exact hc.sp
      · simp only [rx_next, rx_wmem, rx_wx, rx_setPc, s0, t0, Nat.reduceEqDiff, reduceIte]; exact hc.s0
      · simp only [next_mem, wmem_mem, wx_mem, setPc_mem, hval, hc.frame l' hl']
        exact upd_frame hok hv hA_eq (m.reg r) m.mem l' hl'
      · simp only [rx_next, rx_wmem, rx_wx, rx_setPc, a0, t0, Nat.reduceEqDiff, reduceIte]; exact hc.r0
      · simp only [rx_next, rx_wmem, rx_wx, rx_setPc, a1, t0, Nat.reduceEqDiff, reduceIte]; exact hc.r1
      · intro hk; simp only [rx_next, rx_wmem, rx_wx, rx_setPc, a2, t0, Nat.reduceEqDiff, reduceIte]; exact hc.r2 hk
    · refine ⟨?_, ?_⟩
      · simp only [SameFrameHeader, rx_next, rx_wmem, rx_wx, rx_setPc, next_mem, wmem_mem, wx_mem, setPc_mem,
          show sp ≠ 0 by decide, show sp ≠ t0 by decide, show s0 ≠ 0 by decide, show s0 ≠ t0 by decide,
          Ne.symm disjoint.1, Ne.symm disjoint.2, reduceIte, and_self]
      · intro address outside
        have different : address ≠ A := hA_eq ▸ outside l hv
        simp only [next_mem, wmem_mem, wx_mem, setPc_mem, different, reduceIte]
  · simp only [ldst, hframe, hb, reduceIte, ite_false, memOp]
    refine lands_step 0 (by simp only [hp]; omega) rfl (exec_sd _ _ _ _ _ A hA hA8) ?_
    refine lands_done ⟨by simp only [next_pc, wmem_pc, hp, code, placeL_nil, placeL_cons, List.length_cons, List.length_nil]; rfl, ?_, ?_⟩
    · refine ⟨?_, ?_, ?_, ?_, fun l' hl' => ?_, ?_, ?_, ?_⟩
      · rv_words hc
      · rv_mwords hc
      · simp only [rx_next, rx_wmem, hc.sp]
      · simp only [rx_next, rx_wmem, hc.s0]
      · simp only [next_mem, wmem_mem, hrv, hc.frame l' hl']
        exact upd_frame hok hv hA_eq (m.reg r) m.mem l' hl'
      · simp only [rx_next, rx_wmem, hc.r0]
      · simp only [rx_next, rx_wmem, hc.r1]
      · intro hk; simp only [rx_next, rx_wmem, hc.r2 hk]
    · refine ⟨?_, ?_⟩
      · simp only [SameFrameHeader, rx_next, rx_wmem, next_mem, wmem_mem,
          Ne.symm disjoint.1, Ne.symm disjoint.2, reduceIte, and_self]
      · intro address outside
        have different : address ≠ A := hA_eq ▸ outside l hv
        simp only [next_mem, wmem_mem, different, reduceIte]

/-- The emitted frame store preserves the saved header for either offset encoding. -/
theorem sim_st_keeps_header (l : Loc) (r : Reg) (hok : fr.Ok) (hv : fr.Valid l)
    (hfl : FrameLoc l) (hrv : rx s (regX r) = m.reg r) :
    Lands base (code lab (emit (.st l r))) s fun final =>
      final.pc = 4 * (code lab (emit (.st l r))).length ∧
      Corr fr k {m with mem := upd m.mem l (m.reg r)} final ∧
      FramePreserved fr s final := by
  have hsp := hc.sp; have hs0 := hc.s0
  have ⟨hn, ha8, hle, hfit, _, _⟩ := hok
  unfold W at hfit
  simp only [emit]
  rcases l with n | n | n | n
  · simp only [Frame.Valid] at hv
    exact sim_st_keeps_header_core fr base lab k m s hc hp (.slot n) r sp (n * 8) (fr.sp + 8 * n)
      hok hv rfl (by decide) (by decide) rfl (by simp only [sp, hsp, enc, W]; omega) (by omega)
      (by omega) hrv
  · simp only [Frame.Valid] at hv
    exact sim_st_keeps_header_core fr base lab k m s hc hp (.out n) r sp (n * 8) (fr.sp + 8 * n)
      hok hv rfl (by decide) (by decide) rfl (by simp only [sp, hsp, enc, W]; omega) (by omega)
      (by omega) hrv
  · simp only [Frame.Valid] at hv
    exact sim_st_keeps_header_core fr base lab k m s hc hp (.inn n) r s0 (16 + n * 8) (fr.sp + 8 * fr.words + 16 + 8 * n)
      hok hv rfl (by decide) (by decide) rfl (by simp only [s0, hs0, enc, W]; omega) (by omega)
      (by omega) hrv
  · exact hfl.elim

theorem sim_st (l : Loc) (r : Reg) (hok : fr.Ok) (hv : fr.Valid l) (hfl : FrameLoc l) (hrv : rx s (regX r) = m.reg r) :
    RSim fr base lab (flag (.st l r) k) (code lab (emit (.st l r))) s (Mach.step (.st l r) m) := by
  obtain ⟨final, run, next, related, _⟩ :=
    sim_st_keeps_header fr base lab k m s hc hp l r hok hv hfl hrv
  exact ⟨final, run, next, related⟩

/-- A trap scope emits no code and leaves the machine unchanged. -/
theorem sim_scope (o d : Nat) :
    RSim fr base lab (flag (.scope o d) k) (code lab (emit (.scope o d))) s
      (Mach.step (.scope o d) m) := by
  simp only [Mach.step, RSim, emit, flag]
  exact lands_done ⟨by simp only [code, placeL_nil, placeL_cons, List.length_nil, hp]; rfl, hc⟩

private theorem heapAt_prefix_lands {c : List Inst} {P : St → Prop}
    (h0 : c[0]? = some (.i .addi t0 zero 1))
    (h1 : c[1]? = some (.slli t0 t0 28))
    (h2 : c[2]? = some (.slli t1 a1 3))
    (h3 : c[3]? = some (.r .add t0 t0 t1))
    (rest : let s' := next (wx (next (wx (next (wx (next (wx s t0 (iop .addi (rx s zero) 1))) t0 (rx (next (wx s t0 (iop .addi (rx s zero) 1))) t0 * 2 ^ 28))) t1 (rx (next (wx (next (wx s t0 (iop .addi (rx s zero) 1))) t0 (rx (next (wx s t0 (iop .addi (rx s zero) 1))) t0 * 2 ^ 28))) a1 * 2 ^ 3))) t0 (rop .add (rx (next (wx (next (wx (next (wx s t0 (iop .addi (rx s zero) 1))) t0 (rx (next (wx s t0 (iop .addi (rx s zero) 1))) t0 * 2 ^ 28))) t1 (rx (next (wx (next (wx s t0 (iop .addi (rx s zero) 1))) t0 (rx (next (wx s t0 (iop .addi (rx s zero) 1))) t0 * 2 ^ 28))) a1 * 2 ^ 3))) t0) (rx (next (wx (next (wx (next (wx s t0 (iop .addi (rx s zero) 1))) t0 (rx (next (wx s t0 (iop .addi (rx s zero) 1))) t0 * 2 ^ 28))) t1 (rx (next (wx (next (wx s t0 (iop .addi (rx s zero) 1))) t0 (rx (next (wx s t0 (iop .addi (rx s zero) 1))) t0 * 2 ^ 28))) a1 * 2 ^ 3))) t1)))
      Lands base c s' P) :
    Lands base c s P := by
  refine lands_step 0 (by simp only [hp]; omega) h0 rfl ?_
  refine lands_step 1 (by simp only [next_pc, wx_pc, hp]; omega) h1 rfl ?_
  refine lands_step 2 (by simp only [next_pc, wx_pc, hp]; omega) h2 rfl ?_
  exact lands_step 3 (by simp only [next_pc, wx_pc, hp]; omega) h3 rfl rest

theorem sim_ldh (off : Nat) (hok : fr.Ok) (hh : HeapIdx fr (.ldh off) m) :
    RSim fr base lab (flag (.ldh off) k) (code lab (emit (.ldh off))) s
      (Mach.step (.ldh off) m) := by
  simp only [HeapIdx] at hh
  have hfr := hc.frame (.heap ((m.reg .r1).toNat + off)) hh
  have hmw := hc.mwords (fr.addr (.heap ((m.reg .r1).toNat + off)))
  have hsp := hc.sp; have hs0 := hc.s0
  have h0 := hc.r0; have h1 := hc.r1
  have ha1 := hc.word 11
  rw [h1] at ha1; unfold Word W at ha1
  have hbn : (((m.reg .r1).toNat : Nat) : Int) = m.reg .r1 := Int.toNat_of_nonneg ha1.1
  have hhf := hok.heap_fits; unfold W at hhf
  simp only [Frame.addr, Int.natCast_add, hbn] at hfr hmw
  rw [hfr] at hmw; unfold Word W at hmw
  simp only [Mach.step, RSim]
  by_cases hb : 2048 ≤ off * 8
  · simp only [emit, heapAt, heapDisp, hb, reduceIte, ite_true, memOp, List.append_assoc,
      List.cons_append, List.nil_append]
    refine heapAt_prefix_lands fr base k m s hc hp rfl rfl rfl rfl ?_
    refine imm_lands_at 4 t1 (off * 8) (by decide) (by omega)
      (by simp only [next_pc, wx_pc, hp]; omega) (rest := [.r .add t0 t0 t1, .ld a0 t0 0]) rfl ?_
    rv 15 [hp, hsp, hs0, h0, h1, ha1, hbn, regX, a0, a1, a2, t0, t1, sp, s0, zero, Rv64.addi]
    rvm 16 exec_ld (268435456 + 8 * (m.reg .r1 + (off : Int))) [hp, hsp, hs0, h0, h1, ha1, hbn, regX, a0, a1, a2, t0, t1, sp, s0, zero, Rv64.addi]
    refine lands_done ⟨by simp only [next_pc, wx_pc, setPc_pc, hp, code, imm, placeL_nil, placeL_cons, List.length_cons, List.length_nil, List.cons_append, List.nil_append]; rfl, ?_⟩
    rv_corr hc [hp, hsp, hs0, h0, h1, ha1, hbn, regX, a0, a1, a2, t0, t1, sp, s0, zero, Rv64.addi, hfr]
  · simp only [emit, heapAt, heapDisp, hb, reduceIte, ite_false, memOp, List.append_nil,
      List.cons_append, List.nil_append]
    refine heapAt_prefix_lands fr base k m s hc hp rfl rfl rfl rfl ?_
    rvm 4 exec_ld (268435456 + 8 * (m.reg .r1 + (off : Int))) [hp, hsp, hs0, h0, h1, ha1, hbn, regX, a0, a1, a2, t0, t1, sp, s0, zero, Rv64.addi]
    refine lands_done ⟨by simp only [next_pc, wx_pc, hp, code, placeL_nil, placeL_cons, List.length_cons, List.length_nil]; rfl, ?_⟩
    rv_corr hc [hp, hsp, hs0, h0, h1, ha1, hbn, regX, a0, a1, a2, t0, t1, sp, s0, zero, Rv64.addi, hfr]

/-- The emitted heap store preserves the saved header at every admitted heap index. -/
theorem sim_sth_keeps_header (off : Nat) (hok : fr.Ok) (hh : HeapIdx fr (.sth off) m) :
    Lands base (code lab (emit (.sth off))) s fun final =>
      final.pc = 4 * (code lab (emit (.sth off))).length ∧
      Corr fr k {m with mem := upd m.mem (.heap ((m.reg .r1).toNat + off)) (m.reg .r0)} final ∧
      FramePreserved fr s final := by
  simp only [HeapIdx] at hh
  have hfr := hc.frame (.heap ((m.reg .r1).toNat + off)) hh
  have hmw := hc.mwords (fr.addr (.heap ((m.reg .r1).toNat + off)))
  have hsp := hc.sp; have hs0 := hc.s0
  have h0 := hc.r0; have h1 := hc.r1
  have ha1 := hc.word 11
  rw [h1] at ha1; unfold Word W at ha1
  have hbn : (((m.reg .r1).toNat : Nat) : Int) = m.reg .r1 := Int.toNat_of_nonneg ha1.1
  have disjoint := fr.addr_ne_header hok (loc := .heap ((m.reg .r1).toNat + off)) hh
  simp only [Frame.addr, Int.natCast_add, hbn] at disjoint
  have hhf := hok.heap_fits; unfold W at hhf
  simp only [Frame.addr, Int.natCast_add, hbn] at hfr hmw
  rw [hfr] at hmw; unfold Word W at hmw
  by_cases hb : 2048 ≤ off * 8
  · simp only [emit, heapAt, heapDisp, hb, reduceIte, ite_true, memOp, List.append_assoc,
      List.cons_append, List.nil_append]
    refine heapAt_prefix_lands fr base k m s hc hp rfl rfl rfl rfl ?_
    refine imm_lands_at 4 t1 (off * 8) (by decide) (by omega)
      (by simp only [next_pc, wx_pc, hp]; omega) (rest := [.r .add t0 t0 t1, .sd a0 t0 0]) rfl ?_
    rv 15 [hp, hsp, hs0, h0, h1, ha1, hbn, regX, a0, a1, a2, t0, t1, sp, s0, zero, Rv64.addi]
    rvm 16 exec_sd (268435456 + 8 * (m.reg .r1 + (off : Int))) [hp, hsp, hs0, h0, h1, ha1, hbn, regX, a0, a1, a2, t0, t1, sp, s0, zero, Rv64.addi]
    refine lands_done ⟨by simp only [next_pc, wmem_pc, wx_pc, setPc_pc, hp, code, imm, placeL_nil, placeL_cons, List.length_cons, List.length_nil, List.cons_append, List.nil_append]; rfl, ?_, ?_⟩
    · rv_corr hc [hp, hsp, hs0, h0, h1, ha1, hbn, regX, a0, a1, a2, t0, t1, sp, s0, zero, Rv64.addi, upd_frame (l := .heap ((m.reg .r1).toNat + off)) hok hh (A := (268435456 + 8 * (m.reg .r1 + (off : Int)))) (by simp only [Frame.addr, Int.natCast_add, hbn])]
    · refine ⟨?_, ?_⟩
      · rv_simp [SameFrameHeader, hp, hsp, hs0, h0, h1, ha1, hbn, regX, a0, a1, a2, t0, t1, sp, s0, zero, Rv64.addi, Ne.symm disjoint.1, Ne.symm disjoint.2, and_self, true_and]
      · intro address outside
        have different := outside (.heap ((m.reg .r1).toNat + off)) hh
        simp only [Frame.addr, Int.natCast_add, hbn] at different
        rv_simp [hp, hsp, hs0, h0, h1, ha1, hbn, regX, a0, a1, a2, t0, t1, sp, s0, zero, Rv64.addi, different]
  · simp only [emit, heapAt, heapDisp, hb, reduceIte, ite_false, memOp, List.append_nil,
      List.cons_append, List.nil_append]
    refine heapAt_prefix_lands fr base k m s hc hp rfl rfl rfl rfl ?_
    rvm 4 exec_sd (268435456 + 8 * (m.reg .r1 + (off : Int))) [hp, hsp, hs0, h0, h1, ha1, hbn, regX, a0, a1, a2, t0, t1, sp, s0, zero, Rv64.addi]
    refine lands_done ⟨by simp only [next_pc, wmem_pc, wx_pc, hp, code, placeL_nil, placeL_cons, List.length_cons, List.length_nil]; rfl, ?_, ?_⟩
    · rv_corr hc [hp, hsp, hs0, h0, h1, ha1, hbn, regX, a0, a1, a2, t0, t1, sp, s0, zero, Rv64.addi, upd_frame (l := .heap ((m.reg .r1).toNat + off)) hok hh (A := (268435456 + 8 * (m.reg .r1 + (off : Int)))) (by simp only [Frame.addr, Int.natCast_add, hbn])]
    · refine ⟨?_, ?_⟩
      · rv_simp [SameFrameHeader, hp, hsp, hs0, h0, h1, ha1, hbn, regX, a0, a1, a2, t0, t1, sp, s0, zero, Rv64.addi, Ne.symm disjoint.1, Ne.symm disjoint.2, and_self, true_and]
      · intro address outside
        have different := outside (.heap ((m.reg .r1).toNat + off)) hh
        simp only [Frame.addr, Int.natCast_add, hbn] at different
        rv_simp [hp, hsp, hs0, h0, h1, ha1, hbn, regX, a0, a1, a2, t0, t1, sp, s0, zero, Rv64.addi, different]

theorem sim_sth (off : Nat) (hok : fr.Ok) (hh : HeapIdx fr (.sth off) m) :
    RSim fr base lab (flag (.sth off) k) (code lab (emit (.sth off))) s
      (Mach.step (.sth off) m) := by
  obtain ⟨final, run, next, related, _⟩ :=
    sim_sth_keeps_header fr base lab k m s hc hp off hok hh
  exact ⟨final, run, next, related⟩

/-- Every data instruction's emitted RV64 sequence implements `Mach.step`. -/
theorem emit_sim (i : M) (hok : fr.Ok) (hn : FNegFlips) (hd : DataM i) (hf : Fits fr i)
    (hh : HeapIdx fr i m)
    (h2 : needs2 i = true → k = true) :
    RSim fr base lab (flag i k) (code lab (emit i)) s (Mach.step i m) := by
  cases i with
  | ld r l => exact sim_ld _ _ _ _ _ _ hc hp r l hok hf.1 hf.2
  | st l r =>
    refine sim_st _ _ _ _ _ _ hc hp l r hok hf.1 hf.2 ?_
    cases r
    · exact hc.r0
    · exact hc.r1
    · exact hc.r2 (h2 rfl)
  | imm r w => exact sim_imm _ _ _ _ _ _ hc hp r w hf
  | addchk sg => cases sg; exact sim_addchk_s _ _ _ _ _ _ hc hp; exact sim_addchk_u _ _ _ _ _ _ hc hp
  | subchk sg => cases sg; exact sim_subchk_s _ _ _ _ _ _ hc hp; exact sim_subchk_u _ _ _ _ _ _ hc hp
  | mulchk sg => cases sg; exact sim_mulchk_s _ _ _ _ _ _ hc hp; exact sim_mulchk_u _ _ _ _ _ _ hc hp
  | wrap op => exact sim_wrap _ _ _ _ _ _ hc hp op
  | andr2 => exact sim_andr2 _ _ _ _ _ _ hc hp (h2 rfl)
  | bit op => exact sim_bit _ _ _ _ _ _ hc hp op
  | trapgtu => exact sim_trapgtu _ _ _ _ _ _ hc hp (h2 rfl)
  | trapzero => exact sim_trapzero _ _ _ _ _ _ hc hp
  | trapdivovf => exact sim_trapdivovf _ _ _ _ _ _ hc hp
  | div sg => cases sg; exact sim_div_s _ _ _ _ _ _ hc hp; exact sim_div_u _ _ _ _ _ _ hc hp
  | rem sg => cases sg; exact sim_rem_s _ _ _ _ _ _ hc hp; exact sim_rem_u _ _ _ _ _ _ hc hp
  | negchk sg => cases sg; exact sim_negchk_s _ _ _ _ _ _ hc hp; exact sim_negchk_u _ _ _ _ _ _ hc hp
  | xorone => exact sim_xorone _ _ _ _ _ _ hc hp
  | cmp c sg => exact sim_cmp _ _ _ _ _ _ hc hp c sg
  | fop op => exact sim_fop _ _ _ _ _ _ hc hp op
  | fneg => exact sim_fneg _ _ _ _ _ _ hc hp hn
  | fcmp c => exact sim_fcmp _ _ _ _ _ _ hc hp c
  | trap f => exact sim_trap _ _ _ _ _ _ hc hp f
  | scope o d => exact sim_scope _ _ _ _ _ _ hc hp o d
  | ldh off => exact sim_ldh _ _ _ _ _ _ hc hp off hok hh
  | sth off => exact sim_sth _ _ _ _ _ _ hc hp off hok hh
  | label | jmp | bz | call | enter | leave => exact hd.elim

/-- `bz l` jumps to label `l` exactly when `r0` is zero, and otherwise falls
through with the state unchanged. -/
theorem sim_bz (l : Nat) :
    Lands base (code lab (emit (.bz l))) s fun s' =>
      (if m.reg .r0 = 0 then s'.pc = lab l else s'.pc = 8) ∧ Corr fr k m s' := by
  have h0 := hc.r0
  rv_unfold
  by_cases h : m.reg .r0 = 0
  · rv 0 [hp, h0, h]
    rv 1 [hp, h0, h]
    refine lands_done ⟨by rv_simp [hp, h0, h], ?_⟩
    rv_corr hc [hp, h0, h]
  · rv 0 [hp, h0, h]
    refine lands_done ⟨by rv_simp [hp, h0, h], ?_⟩
    rv_corr hc [hp, h0, h]

/-- `jmp l` jumps to label `l` with the state unchanged. -/
theorem sim_jmp (l : Nat) :
    Lands base (code lab (emit (.jmp l))) s fun s' => s'.pc = lab l ∧ Corr fr k m s' := by
  rv_unfold
  rv 0 [hp]
  refine lands_done ⟨by rv_simp [hp], ?_⟩
  rv_corr hc [hp]

end Instr

private theorem placeL_frame_body {fr : Frame} {items : List Item}
    (checked : ∀ item ∈ items, ∀ lab index state, FrameBodyInstruction fr state (atL lab index item)) :
    ∀ lab index instruction, instruction ∈ placeL lab index items →
      ∀ state, FrameBodyInstruction fr state instruction := by
  induction items with
  | nil => simp [placeL]
  | cons item rest ih =>
    intro lab index instruction found state
    simp only [placeL_cons, List.mem_cons] at found
    rcases found with rfl | found
    · exact checked item (by simp) lab index state
    · exact ih (fun t ht => checked t (List.mem_cons_of_mem item ht)) lab (index + 1) instruction found state

private theorem imm_frame_body {fr : Frame} (rd w : Nat) (hsp : rd ≠ sp) (hs0 : rd ≠ s0) :
    ∀ item ∈ imm rd w, ∀ lab index state, FrameBodyInstruction fr state (atL lab index item) := by
  intro item hit lab index state
  simp only [imm, List.mem_cons, List.not_mem_nil, or_false] at hit
  rcases hit with rfl | rfl | rfl | rfl | rfl | rfl | rfl | rfl | rfl | rfl | rfl <;>
    exact ⟨hsp, hs0⟩

private theorem heapAt_frame_body {fr : Frame} (off : Nat) :
    ∀ item ∈ heapAt off, ∀ lab index state, FrameBodyInstruction fr state (atL lab index item) := by
  intro item hit lab index state
  simp only [heapAt, List.mem_append, List.mem_cons, List.not_mem_nil, or_false] at hit
  rcases hit with (rfl | rfl | rfl | rfl) | hit
  · exact ⟨by decide, by decide⟩
  · exact ⟨by decide, by decide⟩
  · exact ⟨by decide, by decide⟩
  · exact ⟨by decide, by decide⟩
  · by_cases wide : 2048 ≤ off * 8
    · simp only [wide, reduceIte, ite_true, List.mem_append, List.mem_cons, List.not_mem_nil, or_false] at hit
      rcases hit with hit | rfl
      · exact imm_frame_body t1 (off * 8) (by decide) (by decide) item hit lab index state
      · exact ⟨by decide, by decide⟩
    · simp only [wide, reduceIte, ite_false, List.not_mem_nil] at hit

private theorem emitted_nonstore_frame_body (operation : M) (data : DataM operation)
    (noFrameStore : ∀ l r, operation ≠ .st l r)
    (noHeapStore : ∀ off, operation ≠ .sth off) :
    ∀ item ∈ emit operation, ∀ lab index state, FrameBodyInstruction fr state (atL lab index item) := by
  have register (r : Reg) : regX r ≠ sp ∧ regX r ≠ s0 := by cases r <;> decide
  have ha0 : a0 ≠ sp ∧ a0 ≠ s0 := by decide
  have ht0 : t0 ≠ sp ∧ t0 ≠ s0 := by decide
  intro item hit lab index state
  cases operation with
  | st l r => exact (noFrameStore l r rfl).elim
  | sth off => exact (noHeapStore off rfl).elim
  | label | jmp | bz | call | enter | leave => exact data.elim
  | ld r l =>
    simp only [emit, ldst] at hit
    by_cases hb : 2048 ≤ (frame l).2
    · simp only [hb, reduceIte, ite_true, List.mem_append, List.mem_cons, List.not_mem_nil, or_false] at hit
      rcases hit with hit | rfl | rfl
      · exact imm_frame_body t0 (frame l).2 ht0.1 ht0.2 item hit lab index state
      · exact ht0
      · exact register r
    · simp only [hb, reduceIte, ite_false, List.mem_cons, List.not_mem_nil, or_false] at hit
      subst hit; exact register r
  | imm r value =>
    simp only [emit, literal] at hit
    by_cases h12 : Imm12 (signedImm (value % 2 ^ 64).toNat)
    · simp only [h12, reduceIte, ite_true, List.mem_cons, List.not_mem_nil, or_false] at hit
      subst hit; exact register r
    · simp only [h12, reduceIte, ite_false] at hit
      exact imm_frame_body (regX r) _ (register r).1 (register r).2 item hit lab index state
  | ldh off =>
    simp only [emit, List.mem_append, List.mem_cons, List.not_mem_nil, or_false] at hit
    rcases hit with hit | rfl
    · exact heapAt_frame_body off item hit lab index state
    · exact ha0
  | addchk sign | subchk sign | mulchk sign | div sign | rem sign | negchk sign =>
    cases sign <;>
    · simp only [emit, branchTo, intMin, Rv64.addi, List.cons_append, List.nil_append,
        List.mem_cons, List.not_mem_nil, or_false] at hit
      rcases hit with rfl | rfl | rfl | rfl | rfl | rfl | rfl <;>
        first | exact ha0 | exact ht0 | exact ⟨by decide, by decide⟩ | trivial
  | wrap op | bit op =>
    cases op <;>
    · simp only [emit, List.mem_cons, List.not_mem_nil, or_false] at hit
      subst hit; exact ha0
  | cmp op sign =>
    cases op <;>
    · simp only [emit, Rv64.lt, List.mem_cons, List.not_mem_nil, or_false] at hit
      rcases hit with rfl | rfl <;> first | exact ha0 | exact ht0
  | fcmp op =>
    cases op <;>
    · simp only [emit, List.cons_append, List.nil_append, List.mem_cons, List.not_mem_nil, or_false] at hit
      rcases hit with rfl | rfl | rfl | rfl <;> first | exact ha0 | trivial
  | fop op =>
    cases op <;>
    · simp only [emit, fopOf, List.mem_cons, List.not_mem_nil, or_false] at hit
      rcases hit with rfl | rfl | rfl | rfl <;> first | exact ha0 | trivial
  | andr2 | xorone | trapgtu | trapzero | trapdivovf | fneg | trap _ | scope _ _ =>
    simp only [emit, branchTo, intMin, Rv64.addi, List.cons_append, List.nil_append,
      List.mem_cons, List.not_mem_nil, or_false] at hit
    repeat' rcases hit with rfl | hit
    all_goals first | exact ha0 | exact ht0 | exact ⟨by decide, by decide⟩ | trivial | contradiction

/-- A non-store data operation preserves both frame registers and all memory,
even when its emitted trace takes a trap branch. -/
theorem nonstore_steps_preserve_memory (i : M) (data : DataM i)
    (noFrameStore : ∀ l r, i ≠ .st l r) (noHeapStore : ∀ off, i ≠ .sth off)
    (run : Steps base (code lab (emit i)) initial final) :
    rx final sp = rx initial sp ∧ rx final s0 = rx initial s0 ∧ final.mem = initial.mem := by
  let empty : Frame := ⟨0, 0, 0, 0, 0⟩
  have emptyOk : empty.Ok := by
    exact ⟨by decide, by decide, by decide, by decide, by decide, Or.inl (by decide)⟩
  have safe := emitted_nonstore_frame_body (fr := empty) i data noFrameStore noHeapStore
  have preserved := checked_body_keeps_frame_header emptyOk run (by
    intro current instruction nextState _ fetched _ _
    apply placeL_frame_body safe lab 0 instruction _ current
    unfold fetch at fetched
    split at fetched
    · exact List.mem_of_getElem? fetched
    · contradiction)
  exact ⟨preserved.header.1, preserved.header.2.1, funext fun address =>
    preserved.outside address (by intro loc valid; cases loc <;> simp [empty, Frame.Valid] at valid)⟩

/-- A successful emitted data operation preserves the complete frame header.
The store cases use the layout and heap-bound premises of the simulation. -/
theorem emit_sim_keeps_header (fr : Frame) (base : Int) (lab : Nat → Int) (k : Bool)
    (m : Mach) (s : St) (hc : Corr fr k m s) (hp : s.pc = 0)
    (i : M) (hok : fr.Ok) (hn : FNegFlips)
    (hd : DataM i) (hf : Fits fr i) (hh : HeapIdx fr i m) (h2 : needs2 i = true → k = true)
    (success : Mach.step i m = .ok updated) :
    Lands base (code lab (emit i)) s fun final =>
      final.pc = 4 * (code lab (emit i)).length ∧ Corr fr (flag i k) updated final ∧
      FramePreserved fr s final := by
  by_cases frameStore : ∃ l r, i = .st l r
  · obtain ⟨l, r, rfl⟩ := frameStore
    have value : rx s (regX r) = m.reg r := by
      cases r
      · exact hc.r0
      · exact hc.r1
      · exact hc.r2 (h2 rfl)
    cases success
    exact sim_st_keeps_header fr base lab k m s hc hp l r hok hf.1 hf.2 value
  by_cases heapStore : ∃ off, i = .sth off
  · obtain ⟨off, rfl⟩ := heapStore
    cases success
    exact sim_sth_keeps_header fr base lab k m s hc hp off hok hh
  have sim := emit_sim fr base lab k m s hc hp i hok hn hd hf hh h2
  rw [success] at sim
  obtain ⟨final, run, next, related⟩ := sim
  have checked := emitted_nonstore_frame_body (fr := fr) i hd
    (fun l r eq => frameStore ⟨l, r, eq⟩) (fun off eq => heapStore ⟨off, eq⟩)
  refine ⟨final, run, next, related, checked_body_keeps_frame_header hok run ?_⟩
  intro current instruction nextState _ fetched _ _
  apply placeL_frame_body checked lab 0 instruction _ current
  unfold fetch at fetched
  split at fetched
  · exact List.mem_of_getElem? fetched
  · contradiction

/-! ## Instruction sequences and rows -/

/-- Whether `a2` holds `m.reg .r2` after a sequence. -/
def flagL (is : List M) (k : Bool) : Bool :=
  is.foldl (fun valid i => flag i valid) k

@[simp] theorem flagL_nil (k : Bool) : flagL [] k = k := rfl

@[simp] theorem flagL_cons (i : M) (is : List M) (k : Bool) :
    flagL (i :: is) k = flagL is (flag i k) := rfl

/-- Every instruction that reads `r2` finds it related. -/
def R2Ok (k : Bool) (is : List M) : Prop :=
  is.foldr (fun i rest valid => (needs2 i = true → valid = true) ∧ rest (flag i valid))
    (fun _ => True) k

@[simp] theorem R2Ok_nil (k : Bool) : R2Ok k [] = True := rfl

@[simp] theorem R2Ok_cons (k : Bool) (i : M) (is : List M) :
    R2Ok k (i :: is) = ((needs2 i = true → k = true) ∧ R2Ok (flag i k) is) := rfl

/-- Every heap access along the run is in bounds. -/
def HeapOk (fr : Frame) (is : List M) (m : Mach) : Prop :=
  is.foldr
    (fun i rest state => HeapIdx fr i state ∧ ∀ next, Mach.step i state = .ok next → rest next)
    (fun _ => True) m

/-- A straight-line run of data instructions: the concatenated RV64 code
reaches its end in a related state, or a trap label when the machine aborts. -/
theorem run_sim (fr : Frame) (hok : fr.Ok) (hn : FNegFlips) :
    ∀ (is : List M) (base : Int) (lab : Nat → Int) (k : Bool) (m : Mach) (s : St),
      (∀ i ∈ is, DataM i ∧ Fits fr i) → R2Ok k is → HeapOk fr is m → Corr fr k m s →
      s.pc = 0 →
      RSim fr base lab (flagL is k) (code lab (is.flatMap emit)) s (run is m)
  | [], base, lab, k, m, s, _, _, _, hc, hp => by
    simp only [run, RSim, List.flatMap_nil, flagL_nil]
    exact lands_done ⟨by simp only [code, placeL_nil, placeL_cons, List.length_nil, hp]; rfl, hc⟩
  | i :: is, base, lab, k, m, s, hd, hr, hh, hc, hp => by
    have hi := emit_sim fr base lab k m s hc hp i hok hn (hd i (List.mem_cons_self ..)).1
      (hd i (List.mem_cons_self ..)).2 hh.1 hr.1
    have hd' : ∀ j ∈ is, DataM j ∧ Fits fr j := fun j hj => hd j (List.mem_cons_of_mem _ hj)
    simp only [run, List.flatMap_cons, flagL_cons]
    revert hi
    have hh2 := hh.2
    revert hh2
    cases Mach.step i m with
    | abort f =>
      intro _
      intro hi
      simp only [Res.bind, RSim] at hi ⊢
      intro hf
      obtain ⟨s', hs, hpc⟩ := hi hf
      refine ⟨s', ?_, hpc⟩
      rw [code_append]; exact hs.append _
    | ok m' =>
      intro hh2 hi
      obtain ⟨s1, hs1, hpc1, hc1⟩ := hi
      rw [code_length] at hpc1
      simp only [Res.bind_ok]
      have ih := run_sim fr hok hn is (base + 4 * (emit i).length) (shiftLab lab (emit i).length)
        (flag i k) m' (setPc s1 0) hd' hr.2 (hh2 m' rfl) (hc1.setPc 0) rfl
      revert ih
      cases run is m' with
      | ok m'' =>
        intro ih
        obtain ⟨s2, hs2, hpc2, hc2⟩ := ih
        refine ⟨_, steps_seq hs1 hpc1 hs2, ?_, hc2.setPc _⟩
        rw [code_length] at hpc2 ⊢
        simp only [setPc_pc, hpc2, List.length_append]; omega
      | abort f =>
        intro ih hf
        obtain ⟨s2, hs2, hpc2⟩ := ih hf
        refine ⟨_, steps_seq hs1 hpc1 hs2, ?_⟩
        simp only [setPc_pc, hpc2, shiftLab]; omega

/-- Successful straight-line data sequences preserve the frame header while
implementing the entire abstract run. -/
theorem run_sim_keeps_header (fr : Frame) (hok : fr.Ok) (hn : FNegFlips) :
    ∀ (is : List M) (base : Int) (lab : Nat → Int) (k : Bool) (m updated : Mach) (s : St),
      (∀ i ∈ is, DataM i ∧ Fits fr i) → R2Ok k is → HeapOk fr is m → Corr fr k m s →
      s.pc = 0 → run is m = .ok updated →
      Lands base (code lab (is.flatMap emit)) s fun final =>
        final.pc = 4 * (code lab (is.flatMap emit)).length ∧ Corr fr (flagL is k) updated final ∧
        FramePreserved fr s final
  | [], _, _, _, _, _, _, _, _, _, hc, hp, success => by
    cases success
    exact lands_done ⟨by simpa [code_length] using hp, hc, ⟨rfl, rfl, rfl, rfl⟩, fun _ _ => rfl⟩
  | i :: is, base, lab, k, m, updated, s, hd, hr, hh, hc, hp, success => by
    cases step : Mach.step i m with
    | abort reason => simp [run, step, Res.bind] at success
    | ok middle =>
      obtain ⟨s1, hs1, hpc1, hc1, header1⟩ :=
        emit_sim_keeps_header fr base lab k m s hc hp i hok hn (hd i (by simp)).1
          (hd i (by simp)).2 hh.1 hr.1 step
      rw [code_length] at hpc1
      have hd' : ∀ j ∈ is, DataM j ∧ Fits fr j := fun j hj => hd j (List.mem_cons_of_mem _ hj)
      have suffix : run is middle = .ok updated := by simpa [run, step, Res.bind] using success
      obtain ⟨s2, hs2, hpc2, hc2, header2⟩ :=
        run_sim_keeps_header fr hok hn is (base + 4 * (emit i).length) (shiftLab lab (emit i).length)
          (flag i k) middle updated (setPc s1 0) hd' hr.2 (hh.2 middle step) (hc1.setPc 0) rfl suffix
      refine ⟨_, steps_seq hs1 hpc1 hs2, ?_, hc2.setPc _, ?_⟩
      · rw [code_length] at hpc2 ⊢
        simp only [setPc_pc, hpc2, List.flatMap_cons, List.length_append]
        omega
      · exact ⟨header1.header.trans header2.header,
          fun address outside => (header2.outside address outside).trans (header1.outside address outside)⟩

private theorem binary_data {a b d : Nat} {body : List M} (hb : ∀ i ∈ body, DataM i) :
    ∀ i ∈ binary a b body d, DataM i := by
  intro i hi
  simp only [binary, List.mem_append, List.mem_cons, List.not_mem_nil, or_false] at hi
  rcases hi with ((rfl | rfl) | hi) | rfl
  · trivial
  · trivial
  · exact hb i hi
  · trivial

private theorem rangeCheck_data (k : Kind) {i : M} (hi : DataM i) :
    ∀ j ∈ rangeCheck k i, DataM j := by
  intro j hj
  unfold rangeCheck at hj
  split at hj <;> simp only [List.mem_cons, List.not_mem_nil, or_false] at hj
  · rcases hj with rfl | rfl | rfl <;> first | exact hi | trivial
  · subst hj; exact hi

theorem select_data (r : Lir) (hd : DataRow r) : ∀ i ∈ select r, DataM i := by
  cases r with
  | arith op k d a b =>
    refine binary_data ?_
    cases op with
    | add => exact rangeCheck_data k trivial
    | sub => simp only [List.mem_singleton, forall_eq, DataM]
    | mul => exact rangeCheck_data k trivial
    | div =>
      by_cases hk : k = .i64
      · simp only [hk, ite_true]
        intro j hj; simp only [List.mem_cons, List.not_mem_nil, or_false] at hj
        rcases hj with rfl | rfl | rfl <;> trivial
      · simp only [hk, ite_false]
        intro j hj; simp only [List.mem_cons, List.not_mem_nil, or_false] at hj
        rcases hj with rfl | rfl <;> trivial
    | rem =>
      intro j hj; simp only [List.mem_cons, List.not_mem_nil, or_false] at hj
      rcases hj with rfl | rfl <;> trivial
  | wrapping op k d a b =>
    refine binary_data ?_
    cases k.mask with
    | none =>
      intro j hj; simp only [List.mem_singleton] at hj; subst hj; trivial
    | some mask =>
      intro j hj; simp only [List.mem_cons, List.not_mem_nil, or_false] at hj
      rcases hj with rfl | rfl | rfl <;> trivial
  | bitwise op k d a b | compare c k d a b | farith op d a b | fcompare c d a b =>
    exact binary_data (by intro j hj; simp only [List.mem_singleton] at hj; subst hj; trivial)
  | const | move | neg | not | fneg | storeOut | loadOut | readOut | loadIn | storeIn
  | trap | loadPtr | storePtr | scope =>
    intro j hj; simp only [select, List.mem_cons, List.not_mem_nil, or_false] at hj
    rcases hj with rfl | rfl | rfl <;> trivial
  | branchZero | jump | label | call | enter | ret => exact hd.elim

private theorem binary_r2 {a b d : Nat} {body : List M} (hb : R2Ok false body) :
    R2Ok false (binary a b body d) := by
  simp only [binary, List.cons_append, List.nil_append, R2Ok_cons, needs2, flag,
    Bool.false_eq_true, false_implies, true_and]
  have rapp : ∀ (xs ys : List M) (k : Bool), R2Ok k xs → (∀ k', R2Ok k' ys) → R2Ok k (xs ++ ys) := by
    intro xs ys
    induction xs with
    | nil => intro k _ hy; exact hy k
    | cons x rest ih => intro k hx hy; exact ⟨hx.1, ih _ hx.2 hy⟩
  exact rapp body [.st (.slot d) .r0] false hb (fun _ => ⟨fun h => Bool.noConfusion h, trivial⟩)

private theorem rangeCheck_r2 (k : Kind) {i : M} (hn : needs2 i = false) :
    R2Ok false (rangeCheck k i) := by
  unfold rangeCheck
  cases k.mask with
  | none =>
    simp only [R2Ok_cons, R2Ok_nil, hn, Bool.false_eq_true, false_implies, and_self]
  | some mask =>
    simp only [R2Ok_cons, R2Ok_nil, hn, Bool.false_eq_true, false_implies, true_and, and_true,
      and_self]
    simp only [needs2, flag, Bool.false_eq_true, false_implies, imp_self, true_and, and_true,
      and_self]

theorem select_r2 (r : Lir) : R2Ok false (select r) := by
  cases r with
  | arith op k d a b =>
    refine binary_r2 ?_
    cases op with
    | add => exact rangeCheck_r2 k rfl
    | sub => simp only [R2Ok_cons, R2Ok_nil, needs2, Bool.false_eq_true, false_implies, and_self]
    | mul => exact rangeCheck_r2 k rfl
    | div =>
      by_cases hk : k = .i64 <;>
        simp only [hk, ite_true, ite_false, R2Ok_cons, R2Ok_nil, needs2, flag,
          Bool.false_eq_true, false_implies, imp_self, and_self]
    | rem => simp only [R2Ok_cons, R2Ok_nil, needs2, flag, Bool.false_eq_true, false_implies, and_self]
  | wrapping op k d a b =>
    refine binary_r2 ?_
    cases k.mask <;> simp only [R2Ok_cons, R2Ok_nil, needs2, flag, Bool.false_eq_true, false_implies, imp_self, and_self]
  | bitwise op k d a b | compare c k d a b | farith op d a b | fcompare c d a b =>
    exact binary_r2 (by simp only [R2Ok_cons, R2Ok_nil, needs2, Bool.false_eq_true, false_implies, and_self])
  | const | move | neg | not | fneg | storeOut | loadOut | readOut | loadIn | storeIn
  | branchZero | jump | label | call | enter | ret | trap | loadPtr | storePtr | scope =>
    simp only [select, R2Ok_cons, R2Ok_nil, needs2, flag, Bool.false_eq_true, false_implies, and_self]

/-- The heap rows' word index lies in the heap. -/
def RowHeap (fr : Frame) : Lir → Store → Prop
  | .loadPtr _ p off _, st | .storePtr p off _, st => (enc (st (.slot p))).toNat + off < fr.heapWords
  | _, _ => True

theorem heapOk_free (fr : Frame) :
    ∀ (is : List M) (m : Mach), (∀ i ∈ is, ∀ m, HeapIdx fr i m) → HeapOk fr is m
  | [], _, _ => trivial
  | i :: is, m, h => ⟨h i (List.mem_cons_self ..) m, fun m' _ =>
      heapOk_free fr is m' fun j hj => h j (List.mem_cons_of_mem _ hj)⟩

/-- Instructions that do not touch the heap. -/
def NoHeapM : M → Prop
  | .ldh _ | .sth _ => False
  | _ => True

theorem heapIdx_of {fr : Frame} {i : M} {m : Mach} (h : NoHeapM i) : HeapIdx fr i m := by
  cases i <;> simp only [NoHeapM, HeapIdx] at h ⊢ <;> trivial

def IsHeapRow : Lir → Prop
  | .loadPtr .. | .storePtr .. => True
  | _ => False

private theorem binary_noheap {a b d : Nat} {body : List M} (hb : ∀ i ∈ body, NoHeapM i) :
    ∀ i ∈ binary a b body d, NoHeapM i := by
  intro i hi
  simp only [binary, List.mem_append, List.mem_cons, List.not_mem_nil, or_false] at hi
  rcases hi with ((rfl | rfl) | hi) | rfl
  · trivial
  · trivial
  · exact hb i hi
  · trivial

private theorem rangeCheck_noheap (k : Kind) {i : M} (hi : NoHeapM i) :
    ∀ j ∈ rangeCheck k i, NoHeapM j := by
  intro j hj
  unfold rangeCheck at hj
  split at hj <;> simp only [List.mem_cons, List.not_mem_nil, or_false] at hj
  · rcases hj with rfl | rfl | rfl <;> first | exact hi | trivial
  · subst hj; exact hi

theorem select_noheap (r : Lir) (h : ¬ IsHeapRow r) : ∀ i ∈ select r, NoHeapM i := by
  cases r with
  | loadPtr | storePtr => exact (h trivial).elim
  | arith op k d a b =>
    refine binary_noheap ?_
    cases op with
    | add => exact rangeCheck_noheap k trivial
    | sub => simp only [List.mem_singleton, forall_eq, NoHeapM]
    | mul => exact rangeCheck_noheap k trivial
    | div =>
      by_cases hk : k = .i64
      · simp only [hk, ite_true]
        intro j hj; simp only [List.mem_cons, List.not_mem_nil, or_false] at hj
        rcases hj with rfl | rfl | rfl <;> trivial
      · simp only [hk, ite_false]
        intro j hj; simp only [List.mem_cons, List.not_mem_nil, or_false] at hj
        rcases hj with rfl | rfl <;> trivial
    | rem =>
      intro j hj; simp only [List.mem_cons, List.not_mem_nil, or_false] at hj
      rcases hj with rfl | rfl <;> trivial
  | wrapping op k d a b =>
    refine binary_noheap ?_
    cases k.mask with
    | none =>
      intro j hj; simp only [List.mem_singleton] at hj; subst hj; trivial
    | some mask =>
      intro j hj; simp only [List.mem_cons, List.not_mem_nil, or_false] at hj
      rcases hj with rfl | rfl | rfl <;> trivial
  | bitwise op k d a b | compare c k d a b | farith op d a b | fcompare c d a b =>
    exact binary_noheap (by intro j hj; simp only [List.mem_singleton] at hj; subst hj; trivial)
  | const | move | neg | not | fneg | storeOut | loadOut | readOut | loadIn | storeIn
  | branchZero | jump | label | call | enter | ret | trap | scope =>
    intro j hj; simp only [select, List.mem_cons, List.not_mem_nil, or_false] at hj
    rcases hj with rfl | rfl | rfl <;> trivial

theorem select_heapOk (fr : Frame) (r : Lir) (st : Store) (m : Mach) (hR : Rel st m)
    (h : RowHeap fr r st) : HeapOk fr (select r) m := by
  cases r with
  | loadPtr d p off mode =>
    simp only [RowHeap] at h
    refine ⟨trivial, fun m' e => ⟨?_, fun _ _ => ⟨trivial, fun _ _ => trivial⟩⟩⟩
    simp only [Mach.step, Res.ok.injEq] at e
    subst e
    simp only [HeapIdx, setReg_reg, hR (.slot p)]; exact h
  | storePtr p off src =>
    simp only [RowHeap] at h
    refine ⟨trivial, fun m' e => ⟨trivial, fun m'' e' => ⟨?_, fun _ _ => trivial⟩⟩⟩
    simp only [Mach.step, Res.ok.injEq] at e e'
    subst e e'
    simp only [HeapIdx, setReg_reg, reduceCtorEq, reduceIte, hR (.slot p)]; exact h
  | _ =>
    exact heapOk_free fr _ m fun i hi _ =>
      heapIdx_of (select_noheap _ (by simp only [IsHeapRow, not_false_eq_true]) i hi)

private theorem select_no_r2_load (row : Lir) (loc : Loc) : M.ld .r2 loc ∉ select row := by
  cases row <;> simp [select, binary, rangeCheck]
  · rename_i op kind _ _ _
    cases op <;> cases kind <;> simp [Kind.mask]
  · rename_i op kind _ _ _
    cases op <;> cases kind <;> simp [Kind.mask]

private theorem compactSlotReloads_r2
    (safe : R2Ok k ops) (noR2Load : ∀ loc, M.ld .r2 loc ∉ ops) :
    R2Ok k (compactSlotReloadsFrom previous ops) := by
  induction ops generalizing previous k with
  | nil => trivial
  | cons op rest ih =>
    have tail : ∀ loc, M.ld .r2 loc ∉ rest :=
      fun loc member => noR2Load loc (List.mem_cons_of_mem op member)
    by_cases skip : dropsSlotReload previous op = true
    · have unchanged : flag op k = k := by
        obtain ⟨r, n, rfl⟩ := droppedSlotReload_is_load skip
        cases r <;> simp only [flag]
        exact (noR2Load _ (List.mem_cons_self ..)).elim
      simp only [compactSlotReloadsFrom, scanSlotReloads, List.foldr_cons, skip, ite_true]
      exact ih (unchanged ▸ safe.2) tail
    · simp only [compactSlotReloadsFrom, scanSlotReloads, List.foldr_cons, skip, Bool.false_eq_true, ite_false, R2Ok_cons]
      exact ⟨safe.1, ih safe.2 tail⟩

private theorem compactSlotReloads_heap
    (agrees : PreviousSlotStoreAgrees previous m) (safe : HeapOk fr ops m) :
    HeapOk fr (compactSlotReloadsFrom previous ops) m := by
  induction ops generalizing previous m with
  | nil => trivial
  | cons op rest ih =>
    by_cases skip : dropsSlotReload previous op = true
    · simp only [compactSlotReloadsFrom, scanSlotReloads, List.foldr_cons, skip, ite_true]
      exact ih agrees (safe.2 _ (droppedSlotReload_preserves skip agrees))
    · simp only [compactSlotReloadsFrom, scanSlotReloads, List.foldr_cons, skip, Bool.false_eq_true, ite_false]
      exact ⟨safe.1, fun next step =>
        ih (previousSlotStoreAgrees_of_step step) (safe.2 next step)⟩

/-- The retained row keeps the original data, register, and heap safety
conditions under its incoming store agreement. -/
theorem compacted_row_requirements (r : Lir) (st : Store) (m : Mach) (fr : Frame)
    (previous : Option M) (hR : Rel st m) (hd : DataRow r)
    (hfit : ∀ i ∈ select r, Fits fr i) (hh : RowHeap fr r st)
    (agrees : PreviousSlotStoreAgrees previous m) :
    let ops := compactSlotReloadsFrom previous (select r)
    (∀ i ∈ ops, DataM i ∧ Fits fr i) ∧ R2Ok false ops ∧ HeapOk fr ops m :=
  ⟨fun i hi => let original := compactSlotReloadsFrom_mem hi
      ⟨select_data r hd i original, hfit i original⟩,
    compactSlotReloads_r2 (select_r2 r) (select_no_r2_load r),
    compactSlotReloads_heap agrees (select_heapOk fr r st m hR hh)⟩

/-- A compacted successful row realizes the source result and supplies the
last-store agreement for the next row. -/
theorem compacted_row_sim_keeps_header (r : Lir) (st updated : Store) (m : Mach) (s : St)
    (fr : Frame) (base : Int) (lab : Nat → Int) (previous : Option M)
    (hok : fr.Ok) (hn : FNegFlips) (hR : Rel st m) (hd : DataRow r) (ht : Typed r st)
    (hfit : ∀ i ∈ select r, Fits fr i) (hh : RowHeap fr r st)
    (hc : Corr fr false m s) (hp : s.pc = 0) (agrees : PreviousSlotStoreAgrees previous m)
    (success : lirStep r st = .ok updated) :
    let selected := scanSlotReloads previous (select r)
    ∃ after, Rel updated after ∧ PreviousSlotStoreAgrees selected.1 after ∧
      Lands base (code lab (selected.2.flatMap emit)) s fun final =>
        final.pc = 4 * (code lab (selected.2.flatMap emit)).length ∧
        Corr fr (flagL selected.2 false) after final ∧ FramePreserved fr s final := by
  have related := select_simulates r st m hR hd ht
  rw [success] at related
  cases done : run (select r) m with
  | abort reason => rw [done] at related; exact related.elim
  | ok after =>
    rw [done] at related
    have compactDone : run (compactSlotReloadsFrom previous (select r)) m = .ok after :=
      (compactSlotReloadsFrom_sound _ _ _ agrees).trans done
    refine ⟨after, related, scanSlotReloads_success agrees done, ?_⟩
    have requirements := compacted_row_requirements r st m fr previous hR hd hfit hh agrees
    exact run_sim_keeps_header fr hok hn (compactSlotReloadsFrom previous (select r)) base lab false
      m after s requirements.1 requirements.2.1 requirements.2.2 hc hp compactDone

/-- A data row of the slot IR: the abstract machine simulates the row
(`select_simulates`), and the RV64 code emitted for the row's instructions
simulates the abstract machine. -/
theorem row_sim (r : Lir) (st : Store) (m : Mach) (s : St) (fr : Frame) (base : Int)
    (lab : Nat → Int) (hok : fr.Ok) (hn : FNegFlips) (hR : Rel st m) (hd : DataRow r)
    (ht : Typed r st) (hfit : ∀ i ∈ select r, Fits fr i) (hh : RowHeap fr r st)
    (hc : Corr fr false m s) (hp : s.pc = 0) :
    Sim (lirStep r st) (run (select r) m) ∧
      RSim fr base lab (flagL (select r) false) (code lab ((select r).flatMap emit)) s
        (run (select r) m) :=
  ⟨select_simulates r st m hR hd ht,
   run_sim fr hok hn (select r) base lab false m s
     (fun i hi => ⟨select_data r hd i hi, hfit i hi⟩) (select_r2 r)
     (select_heapOk fr r st m hR hh) hc hp⟩

/-- The emitted instructions of a successful slot-IR data row preserve
the frame header while realizing the row's abstract result. -/
theorem row_sim_keeps_header (r : Lir) (st updated : Store) (m : Mach) (s : St)
    (fr : Frame) (base : Int) (lab : Nat → Int) (hok : fr.Ok) (hn : FNegFlips)
    (hR : Rel st m) (hd : DataRow r) (ht : Typed r st)
    (hfit : ∀ i ∈ select r, Fits fr i) (hh : RowHeap fr r st)
    (hc : Corr fr false m s) (hp : s.pc = 0)
    (success : lirStep r st = .ok updated) :
    ∃ after, Rel updated after ∧
      Lands base (code lab ((select r).flatMap emit)) s fun final =>
        final.pc = 4 * (code lab ((select r).flatMap emit)).length ∧
        Corr fr (flagL (select r) false) after final ∧ FramePreserved fr s final := by
  have related := select_simulates r st m hR hd ht
  rw [success] at related
  cases done : run (select r) m with
  | abort reason => rw [done] at related; exact related.elim
  | ok after =>
    rw [done] at related
    exact ⟨after, related, run_sim_keeps_header fr hok hn (select r) base lab false m after s
      (fun i hi => ⟨select_data r hd i hi, hfit i hi⟩) (select_r2 r)
      (select_heapOk fr r st m hR hh) hc hp done⟩

end Vesper.VerifiedCodegen.Rv64.Sem

#print axioms Vesper.VerifiedCodegen.Rv64.Sem.wx_pc
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.wx_mem
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.wx_f
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.wf_pc
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.wf_mem
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.wf_f
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.rx_wf
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.setPc_pc
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.setPc_mem
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.setPc_f
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.rx_setPc
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.wmem_pc
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.wmem_f
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.wmem_mem
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.rx_wmem
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.rx_wx
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.next_pc
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.next_mem
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.next_f
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.rx_next
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.pc_add_sub
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.rx_zero
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.wx_x
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.wf_x
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.setPc_x
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.next_x
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.wmem_x
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.setReg_reg
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.setReg_mem
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.mod_word
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.bor_step
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.Steps.trans
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.fetch_append
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.Steps.append
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.fetch_shift
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.exec_shift
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.Steps.shift
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.setPc_self
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.setPc_setPc
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.placeL_length
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.placeL_append
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.placeL_shift
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.code_append
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.code_length
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.steps_seq
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.word_mod
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.Corr.setPc
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.Corr.word
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.lands_done
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.lands_step
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.ite01_mod
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.ite01_eq
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.ite01_eq_one
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.ite01_eq_zero
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.neg_eq_iff
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.toS_word
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.toS_emod
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.mul_mod_toS
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.toS_bound
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.mulS_bound
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.mulU_bound
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.xor_one
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.bxor_one
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.band_mod
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.bit_mod
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.sim_bit
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.ite_bool_not
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.fword_mod
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.fbits_mod
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.bxor_ite
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.wx_eq
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.lands_congr
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.chunk_lands
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.imm_lands
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.exec_ld
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.exec_sd
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.addr_inj
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.upd_frame
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.sim_addchk_u
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.sim_addchk_s
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.sim_subchk_u
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.sim_subchk_s
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.sim_wrap
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.sim_trapgtu
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.sim_trapzero
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.sim_trapdivovf
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.sim_negchk_s
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.sim_negchk_u
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.sim_trap
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.sim_mulchk_s
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.sim_mulchk_u
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.sim_div_s
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.sim_div_u
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.sim_rem_s
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.sim_rem_u
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.sim_xorone
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.sim_andr2
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.sim_cmp
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.sim_fop
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.sim_fneg
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.sim_fcmp
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.sim_imm
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.sim_st_keeps_header
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.sim_sth_keeps_header
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.sim_ld
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.sim_st
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.sim_scope
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.emit_sim
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.sim_bz
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.sim_jmp
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.imm_lands_at
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.sim_ldh
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.sim_sth
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.run_sim
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.select_data
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.select_r2
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.heapOk_free
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.heapIdx_of
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.select_noheap
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.select_heapOk
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.row_sim
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.row_sim_keeps_header
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.compacted_row_sim_keeps_header
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.fetchEncoded_encode
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.encodedSteps_encode_iff
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.fetchBytes_words
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.byteSteps_words_iff
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.placeL_nil
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.placeL_cons
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.Steps.preserves_words
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.Frame.addr_ne_header
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.SameFrameHeader.trans
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.FramePreserved.trans
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.ActiveFramePreserved.trans
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.FramePreserved.active
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.frame_header_exec
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.checked_body_keeps_frame_header
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.nonstore_steps_preserve_memory
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.emit_sim_keeps_header
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.flagL_nil
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.flagL_cons
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.R2Ok_nil
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.R2Ok_cons
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.run_sim_keeps_header
#print axioms Vesper.VerifiedCodegen.Rv64.Sem.compacted_row_requirements
