-- Appended to the production extraction of SyntaxSlots, syntax_slot and
-- the directory sizes. Region.box supplies a fresh, non-aliasing cell on
-- a normal return. The tag's typed-source check, parser_sparse.rs, checks every
-- allocation, branch, read, write and resumption against these recurrences.
namespace ParserSparse
open Vesper

abbrev Digit := Fin 16

def slots (f : Digit → α) : SyntaxSlots α :=
  ⟨f 0, f 1, f 2, f 3, f 4, f 5, f 6, f 7, f 8, f 9, f 10, f 11, f 12, f 13, f 14, f 15⟩

theorem slot_selected (f : Digit → α) (i : Digit) :
    syntax_slot (slots f) (Int64.ofNat i.val) = f i := by
  obtain ⟨i, hi⟩ := i
  have all : i = 0 ∨ i = 1 ∨ i = 2 ∨ i = 3 ∨ i = 4 ∨ i = 5 ∨ i = 6 ∨ i = 7 ∨
      i = 8 ∨ i = 9 ∨ i = 10 ∨ i = 11 ∨ i = 12 ∨ i = 13 ∨ i = 14 ∨ i = 15 := by omega
  rcases all with h|h|h|h|h|h|h|h|h|h|h|h|h|h|h|h <;> subst i <;> rfl

def width (level : Nat) : Nat := 16 ^ (level + 1)

theorem source_widths :
    syntax_level_1_slot_cells.toInt.toNat = width 0 ∧
    syntax_level_2_slot_cells.toInt.toNat = width 1 ∧
    syntax_level_3_slot_cells.toInt.toNat = width 2 ∧
    syntax_level_4_slot_cells.toInt.toNat = width 3 ∧
    syntax_buffer_cells.toInt.toNat = width 4 := by decide

noncomputable def Page : Nat → Type
  | 0 => Digit → Int64
  | n+1 => Digit → Option (Page n)

noncomputable def cleared : (n : Nat) → Page n
  | 0 => fun _ => 0
  | _+1 => fun _ => none

-- The next digit is the slot selected by the actual quotient. After the
-- first descent, the incoming index is the preceding level's remainder.
def digit (i : Nat) : Digit := ⟨i % 16, Nat.mod_lt _ (by decide)⟩

noncomputable def read : (n : Nat) → Page n → Nat → Int64
  | 0, page, i => page (digit i)
  | n+1, page, i =>
    match page (digit (i / width n)) with
    | none => 0
    | some child => read n child (i % width n)

def update (f : Digit → α) (k : Digit) (v : α) : Digit → α := fun j => if j = k then v else f j

noncomputable def write : (n : Nat) → Page n → Nat → Int64 → Page n
  | 0, page, i, v => update page (digit i) v
  | n+1, page, i, v =>
    let k := digit (i / width n)
    let child := (page k).getD (cleared n)
    update page k (some (write n child (i % width n) v))

theorem cleared_zero (n i : Nat) : read n (cleared n) i = 0 := by
  cases n <;> simp [read, cleared]

private theorem width_pos (n : Nat) : 0 < width n := Nat.pow_pos (by decide)

private theorem quotient_fits {n i : Nat} (inside : i < width (n+1)) : i / width n < 16 := by
  apply (Nat.div_lt_iff_lt_mul (width_pos n)).mpr
  simpa [width, Nat.pow_succ, Nat.mul_comm, Nat.mul_assoc, Nat.mul_left_comm] using inside

private theorem digit_eq {i j : Nat} (hi : i < 16) (hj : j < 16) :
    digit i = digit j ↔ i = j := by
  simp [digit, Fin.mk.injEq, Nat.mod_eq_of_lt hi, Nat.mod_eq_of_lt hj]

theorem read_after_write (n : Nat) (page : Page n) (i j : Nat) (v : Int64)
    (hi : i < width n) (hj : j < width n) :
    read n (write n page i v) j = if j = i then v else read n page j := by
  induction n generalizing i j with
  | zero =>
    simp [read, write, update, digit_eq hj hi]
  | succ n ih =>
    simp only [read, write, update]
    by_cases same : j / width n = i / width n
    · have eqDigit := (digit_eq (quotient_fits hj) (quotient_fits hi)).mpr same
      simp only [eqDigit, ite_true]
      rw [ih _ _ _ (Nat.mod_lt _ (width_pos n)) (Nat.mod_lt _ (width_pos n))]
      have eqRemainder : j % width n = i % width n ↔ j = i := by
        constructor
        · intro eq
          have a := Nat.div_add_mod j (width n)
          have b := Nat.div_add_mod i (width n)
          rw [same, eq] at a
          omega
        · rintro rfl; rfl
      simp only [eqRemainder]
      cases page (digit (i / width n)) <;> simp [cleared_zero]
    · have diff : digit (j / width n) ≠ digit (i / width n) :=
        fun eq => same ((digit_eq (quotient_fits hj) (quotient_fits hi)).mp eq)
      have ne : j ≠ i := fun e => same (congrArg (· / width n) e)
      simp [diff, ne]

theorem syntax_run_store (page : Page 4) (i j : Nat) (v : Int64)
    (hi : i < syntax_buffer_cells.toInt.toNat) (hj : j < syntax_buffer_cells.toInt.toNat) :
    read 4 (write 4 page i v) j = if j = i then v else read 4 page j :=
  read_after_write 4 page i j v hi hj

-- The native receipt uses one Boolean for equality at each selected slot.
-- The final conjunction stands for equality of the two in-bounds addresses.
def samePath : Nat → Nat → Nat → Bool
  | 0, i, j => digit j == digit i
  | n+1, i, j =>
    samePath n (i % width n) (j % width n) &&
      (digit (j / width n) == digit (i / width n))

theorem samePath_iff (n i j : Nat) (hi : i < width n) (hj : j < width n) :
    samePath n i j = true ↔ j = i := by
  induction n generalizing i j with
  | zero =>
    simp only [samePath, beq_iff_eq]
    exact digit_eq hj hi
  | succ n ih =>
    simp only [samePath, Bool.and_eq_true, beq_iff_eq,
      digit_eq (quotient_fits hj) (quotient_fits hi),
      ih _ _ (Nat.mod_lt _ (width_pos n)) (Nat.mod_lt _ (width_pos n))]
    constructor
    · rintro ⟨rem, quot⟩
      have a := Nat.div_add_mod j (width n)
      have b := Nat.div_add_mod i (width n)
      rw [rem, quot] at a
      omega
    · rintro rfl
      exact ⟨rfl, rfl⟩

theorem frame_observation (page : Page 4) (i j : Nat) (v : Int64)
    (hi : i < syntax_buffer_cells.toInt.toNat) (hj : j < syntax_buffer_cells.toInt.toNat)
    (observe : Int64 → Bool) :
    observe (read 4 (write 4 page i v) j) =
      if samePath 4 i j then observe v else observe (read 4 page j) := by
  simp only [syntax_run_store page i j v hi hj, samePath_iff 4 i j hi hj]
  split <;> rfl

end ParserSparse
