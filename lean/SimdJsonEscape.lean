/-
Stage 1 escape detection of design §20.3: the branchless odd-backslash-run
kernel satisfies the bit-serial recurrence of the scalar reference, for every
64-bit backslash mask and both carry-in values.

`computeEscapedMask` transliterates `escaped_mask` in
`packages/vesper-serde/src/helpers.ves` (the simdjson kernel). The reference
`compute_escaped_mask_64` of the Rust crate at the tag `rust-compiler-final` is the unique mask `e` with
  e[0] = carry_in,  e[i+1] = bs[i] && !e[i],  carry_out = bs[63] && !e[63]
(byte i+1 is escaped iff byte i is an unescaped backslash), so proving that
recurrence for the kernel's output proves the two equal.

These are theorems about the Lean definitions only, not about the compiled
Rust code, whose agreement is tested separately (tests/simd_stage1.rs).
-/
import Std.Tactic.BVDecide

namespace SimdJsonEscape

def evenBits : BitVec 64 := 0x5555555555555555#64

/-- Branchless kernel: `(escaped, carry_out)` for backslash mask `bs` and a
carry-in `prev` that is `0` or `1` (byte 0 escaped). -/
def computeEscapedMask (bs prev : BitVec 64) : BitVec 64 × Bool :=
  let b := bs &&& ~~~prev
  let follows := (b <<< 1) ||| prev
  let oddStarts := b &&& ~~~evenBits &&& ~~~follows
  let sum := oddStarts + b
  ((evenBits ^^^ (sum <<< 1)) &&& follows, BitVec.ult sum oddStarts)

private def starts (b f : BitVec 64) := b &&& ~~~evenBits &&& ~~~f

-- An odd run can start only at a byte without a preceding backslash.
private theorem carry_bit (b f : BitVec 64)
    (follows : ∀ i, i < 63 → f.getLsbD (i+1) = b.getLsbD i)
    (i : Nat) (hi : i < 64) :
    BitVec.carry (i+1) (starts b f) b false =
      (b.getLsbD i && !(starts b f + b).getLsbD i) := by
  have run : BitVec.carry i (starts b f) b false = true → f.getLsbD i = true := by
    cases i with
    | zero => simp
    | succ j =>
      rw [follows j (by omega), BitVec.carry_succ]
      simp only [starts, BitVec.getLsbD_and]
      cases b.getLsbD j <;> simp [Bool.atLeastTwo]
  rw [BitVec.carry_succ, BitVec.getLsbD_add hi]
  generalize BitVec.carry i (starts b f) b false = c at *
  simp only [starts, BitVec.getLsbD_and, BitVec.getLsbD_not, decide_eq_true hi, Bool.true_and]
  generalize f.getLsbD i = followed at *
  cases followed <;> cases c <;> cases b.getLsbD i <;> cases evenBits.getLsbD i <;>
    first | rfl | contradiction | simp at run

private theorem parity : ∀ i : Fin 63,
    evenBits.getLsbD (i.val + 1) = !evenBits.getLsbD i.val := by decide +kernel

private theorem follows_succ (b prev : BitVec 64) (hp : prev = 0#64 ∨ prev = 1#64) : ∀ j, j < 63 → ((b <<< 1) ||| prev).getLsbD (j+1) = b.getLsbD j := by
  intro j hj
  have h : j+1 < 64 := by omega
  rw [BitVec.getLsbD_or, BitVec.getLsbD_shiftLeft]
  rcases hp with hp | hp <;> rw [hp] <;> simp [h]

-- The carry from the preceding byte determines whether a run continues.
private theorem step (bs prev : BitVec 64) (hp : prev = 0#64 ∨ prev = 1#64)
    (i : Nat) (hi : i < 64) :
    let b := bs &&& ~~~prev
    let f := (b <<< 1) ||| prev
    let sum := starts b f + b
    (bs.getLsbD i && !(computeEscapedMask bs prev).1.getLsbD i) =
      (b.getLsbD i && (!evenBits.getLsbD i ^^ sum.getLsbD i)) := by
  intro b f sum
  have follows := follows_succ b prev hp
  have shift : prev.getLsbD i = false → f.getLsbD i = true →
      (sum <<< 1).getLsbD i = !BitVec.carry i (starts b f) b false := by
    intro p v
    cases i with
    | zero => simp [f] at v p; simp [p] at v
    | succ j =>
      rw [follows j (by omega)] at v
      rw [BitVec.getLsbD_shiftLeft, carry_bit b f follows j (by omega), v]
      simp [hi, sum]
  change (bs.getLsbD i && !((evenBits ^^^ (sum <<< 1)) &&& f).getLsbD i) = _
  have hsum : sum.getLsbD i =
      ((b.getLsbD i && !evenBits.getLsbD i && !f.getLsbD i) ^^
        (b.getLsbD i ^^ BitVec.carry i (starts b f) b false)) := by
    rw [show sum = starts b f + b from rfl, BitVec.getLsbD_add hi]
    simp only [starts, BitVec.getLsbD_and, BitVec.getLsbD_not, decide_eq_true hi, Bool.true_and]
  rw [BitVec.getLsbD_and, BitVec.getLsbD_xor, hsum]
  have hb : b.getLsbD i = (bs.getLsbD i && !prev.getLsbD i) := by
    simp only [b, BitVec.getLsbD_and, BitVec.getLsbD_not, decide_eq_true hi, Bool.true_and]
  have prior : prev.getLsbD i = true →
      (evenBits.getLsbD i = true ∧ (sum <<< 1).getLsbD i = false ∧ f.getLsbD i = true) := by
    intro p
    have i0 : i = 0 := by rcases hp with h | h <;> simp [h] at p <;> exact p
    subst i
    simp [evenBits, f, p]
  have carry : BitVec.carry i (starts b f) b false = true → f.getLsbD i = true := by
    cases i with
    | zero => simp
    | succ j =>
      rw [carry_bit b f follows j (by omega), follows j (by omega)]
      simp; exact fun h _ => h
  rw [hb]
  generalize bs.getLsbD i = x, prev.getLsbD i = p, evenBits.getLsbD i = e,
    (sum <<< 1).getLsbD i = s, f.getLsbD i = g, BitVec.carry i (starts b f) b false = c at *
  cases p <;> cases g <;> cases c <;> simp_all <;> cases x <;> cases e <;> rfl

theorem escaped_first (bs prev : BitVec 64) (hp : prev = 0#64 ∨ prev = 1#64) :
    (computeEscapedMask bs prev).1.getLsbD 0 = prev.getLsbD 0 := by
  unfold computeEscapedMask
  dsimp only
  rw [BitVec.getLsbD_and, BitVec.getLsbD_xor, BitVec.getLsbD_shiftLeft,
    BitVec.getLsbD_or, BitVec.getLsbD_shiftLeft]
  rcases hp with rfl | rfl <;> simp [evenBits]

theorem escaped_succ (bs prev : BitVec 64) (hp : prev = 0#64 ∨ prev = 1#64)
    (i : Nat) (hi : i < 63) :
    (computeEscapedMask bs prev).1.getLsbD (i+1) =
      (bs.getLsbD i && !(computeEscapedMask bs prev).1.getLsbD i) := by
  rw [step bs prev hp i (by omega)]
  have h : i+1 < 64 := by omega
  have he : evenBits.getLsbD (i+1) = !evenBits.getLsbD i := parity ⟨i, hi⟩
  have hp' : prev.getLsbD (i+1) = false := by rcases hp with rfl | rfl <;> simp
  unfold computeEscapedMask
  dsimp only
  rw [BitVec.getLsbD_and, BitVec.getLsbD_or, hp', BitVec.getLsbD_xor, he,
    BitVec.getLsbD_shiftLeft, BitVec.getLsbD_shiftLeft]
  simp [h, starts, Bool.and_comm]

private theorem overflow (x y : BitVec 64) :
    BitVec.ult (x+y) x = BitVec.carry 64 x y false := by
  have hx := x.isLt
  have hy := y.isLt
  simp only [BitVec.ult, BitVec.toNat_add, BitVec.carry, Nat.mod_eq_of_lt hx,
    Nat.mod_eq_of_lt hy, Bool.toNat_false, Nat.add_zero]
  apply decide_eq_decide.mpr
  omega

theorem carry_out (bs prev : BitVec 64) (hp : prev = 0#64 ∨ prev = 1#64) :
    (computeEscapedMask bs prev).2 =
      (bs.getLsbD 63 && !(computeEscapedMask bs prev).1.getLsbD 63) := by
  rw [step bs prev hp 63 (by decide)]
  let b := bs &&& ~~~prev
  let f := (b <<< 1) ||| prev
  have follows := follows_succ b prev hp
  change BitVec.ult (starts b f + b) (starts b f) = _
  rw [overflow, carry_bit b f follows 63 (by decide)]
  rw [show evenBits.getLsbD 63 = false by decide]
  simp [b, f]

/-- The kernel's output satisfies the scalar reference's defining recurrence. -/
theorem odd_backslash_simd_eq_scalar (bs prev : BitVec 64) (hp : prev = 0#64 ∨ prev = 1#64) :
    (computeEscapedMask bs prev).1.getLsbD 0 = prev.getLsbD 0 ∧
      (∀ i, i < 63 →
        (computeEscapedMask bs prev).1.getLsbD (i + 1) =
          (bs.getLsbD i && !(computeEscapedMask bs prev).1.getLsbD i)) ∧
      (computeEscapedMask bs prev).2 =
        (bs.getLsbD 63 && !(computeEscapedMask bs prev).1.getLsbD 63) :=
  ⟨escaped_first bs prev hp, escaped_succ bs prev hp, carry_out bs prev hp⟩

end SimdJsonEscape
