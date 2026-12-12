-- Appended to the checked Lean extraction of the production declarations.
namespace ParserAttachment
open Vesper

abbrev Cells := Int64 → Int64
abbrev Memory := StateT Cells Option

local instance : Effect_SyntaxMemory Memory where
  read i := fun cells => some (cells i, cells)
  write i v := fun cells => some ((), fun j => if j = i then v else cells j)

local instance {E : Type} : Effect_Fail E Memory where
  raise _ := fun _ => none

local instance : VesperDiverge Memory where
  diverge := fun _ => none

def ownerCell (i : Nat) : Int64 :=
  syntax_token_base + Int64.ofNat i * syntax_token_cells + syntax_parent_field

private theorem attach_step (first last fuel : Nat) (cells : Cells)
    (step : first < last) (bound : last ≤ 65537) (owner : 0 ≤ cells 4) :
    («syntax_attach$fuel» (m := Memory) (fuel + 1) (Int64.ofNat first) (Int64.ofNat last)) cells =
    («syntax_attach$fuel» (m := Memory) fuel (Int64.ofNat (first + 1)) (Int64.ofNat last))
      (fun j => if j = ownerCell first then cells 4 else cells j) := by
  have firstVal := Int64.toInt_ofNat_of_lt (n := first) (by omega)
  have lastVal := Int64.toInt_ofNat_of_lt (n := last) (by omega)
  have productVal := Int64.toInt_ofNat_of_lt (n := first * 4) (by omega)
  have baseVal := Int64.toInt_ofNat_of_lt (n := 16 + first * 4) (by omega)
  have addrVal := Int64.toInt_ofNat_of_lt (n := 16 + first * 4 + 3) (by omega)
  have active : Int64.ofNat first < Int64.ofNat last :=
    Int64.lt_iff_toInt_lt.mpr (by omega)
  simp only [Int64.ofNat_add, Int64.ofNat_mul] at productVal baseVal addrVal
  change (Int64.ofNat first * 4).toInt = ((first * 4 : Nat) : Int) at productVal
  change (16 + Int64.ofNat first * 4).toInt = ((16 + first * 4 : Nat) : Int) at baseVal
  change (16 + Int64.ofNat first * 4 + 3).toInt = ((16 + first * 4 + 3 : Nat) : Int) at addrVal
  have hb : syntax_token_base = 16 := rfl
  have hw : syntax_token_cells = 4 := rfl
  have hp : syntax_parent_field = 3 := rfl
  have ho : syntax_open_node_cell = 4 := rfl
  have hm : syntax_buffer_cells = 1048576 := rfl
  have mulOk : inI64 ((Int64.ofNat first).toInt * (4 : Int64).toInt) = true := by
    change decide (_ ≤ _ * (4 : Int) ∧ _ * 4 ≤ _) = true
    rw [firstVal]; exact decide_eq_true (by omega)
  have baseOk : inI64 ((16 : Int64).toInt + (Int64.ofNat first * 4).toInt) = true := by
    change decide (_ ≤ (16 : Int) + _ ∧ 16 + _ ≤ _) = true
    rw [productVal]; exact decide_eq_true (by omega)
  have addrOk : inI64 ((16 + Int64.ofNat first * 4).toInt + (3 : Int64).toInt) = true := by
    change decide (_ ≤ _ + (3 : Int) ∧ _ + 3 ≤ _) = true
    rw [baseVal]; exact decide_eq_true (by omega)
  have incOk : inI64 ((Int64.ofNat first).toInt + (1 : Int64).toInt) = true := by
    change decide (_ ≤ _ + (1 : Int) ∧ _ + 1 ≤ _) = true
    rw [firstVal]; exact decide_eq_true (by omega)
  have lo : ¬ (16 + Int64.ofNat first * 4 + 3 < 0) := by
    rw [Int64.lt_iff_toInt_lt]; change ¬ _ < (0 : Int); omega
  have hi : ¬ (16 + Int64.ofNat first * 4 + 3 ≥ 1048576) := by
    change ¬ (1048576 : Int64) ≤ (16 + Int64.ofNat first * 4 + 3); rw [Int64.le_iff_toInt_le]; change ¬ (1048576 : Int) ≤ _; omega
  simp only [«syntax_attach$fuel», decide_eq_true active, ite_true, hb, hw, hp, ho, hm,
    syntax_cell, syntax_put, pure_bind, bind_pure_comp, bind_pure,
    mulOk, baseOk, addrOk, incOk, Bool.not_true, Bool.false_eq_true, ite_false,
    decide_eq_false lo, decide_eq_false hi]
  have nonneg : ¬ cells 4 < 0 := Int64.not_lt.mpr owner
  simp (config := { decide := true }) [StateT.bind, Bind.bind, Effect_SyntaxMemory.read,
    Effect_SyntaxMemory.write, nonneg, ownerCell, hb, hw, hp, Int64.ofNat_add]

-- Token owner cells are disjoint from the metadata containing the open node.
private theorem owner_not_header (i : Nat) (bound : i < 65537) : (4 : Int64) ≠ ownerCell i := by
  intro eq
  have value := congrArg Int64.toInt eq
  have address := Int64.toInt_ofNat_of_lt (n := 16 + i * 4 + 3) (by omega)
  simp only [Int64.ofNat_add, Int64.ofNat_mul] at address
  change (16 + Int64.ofNat i * 4 + 3).toInt = ((16 + i * 4 + 3 : Nat) : Int) at address
  change (4 : Int) = (16 + Int64.ofNat i * 4 + 3).toInt at value
  omega

noncomputable def attached (first count : Nat) (cells : Cells) : Cells := by
  classical
  exact fun j => if ∃ i, first ≤ i ∧ i < first + count ∧ j = ownerCell i
    then cells syntax_open_node_cell else cells j

-- All addresses in the owner column of the half-open range receive the
-- open node; every other address retains its old value. The fuel companion
-- executes exactly once per token plus the terminating call.
theorem attach_range (first count : Nat) (cells : Cells)
    (bound : first + count ≤ syntax_token_budget.toInt.toNat) (owner : 0 ≤ cells syntax_open_node_cell) :
    («syntax_attach$fuel» (m := Memory) (count+1) (Int64.ofNat first) (Int64.ofNat (first+count))) cells =
    some ((), attached first count cells) := by
  classical
  change first + count ≤ 65537 at bound
  change 0 ≤ cells 4 at owner
  have openNode : syntax_open_node_cell = 4 := rfl
  induction count generalizing first cells with
  | zero =>
    have noRange (j : Int64) : ¬ ∃ i, first ≤ i ∧ i < first + 0 ∧ j = ownerCell i := by
      rintro ⟨i, lo, hi, _⟩; omega
    have empty : attached first 0 cells = cells := by
      funext j
      simp only [attached, noRange j, ite_false]
    simp [«syntax_attach$fuel», empty, Int64.lt_irrefl]
    rfl
  | succ n ih =>
    let next : Cells := fun j => if j = ownerCell first then cells 4 else cells j
    have header : next 4 = cells 4 := ite_eq_right (owner_not_header first (by omega))
    have more := ih (first+1) next (by omega) (by simpa [header] using owner)
    have stop : first + (n+1) = (first+1) + n := by omega
    rw [attach_step first (first + (n+1)) (n+1) cells (by omega) bound owner, stop, more]
    congr 2
    funext j
    by_cases head : j = ownerCell first
    · have yes : ∃ i, first ≤ i ∧ i < first + (n+1) ∧ j = ownerCell i :=
        ⟨first, by omega, by omega, head⟩
      simp only [attached, ite_eq_left yes, openNode, header]
      split <;> simp [next, head]
    · have same : (∃ i, first+1 ≤ i ∧ i < (first+1)+n ∧ j = ownerCell i) ↔
                    (∃ i, first ≤ i ∧ i < first+(n+1) ∧ j = ownerCell i) := by
        constructor
        · rintro ⟨i,a,b,c⟩; exact ⟨i,by omega,by omega,c⟩
        · rintro ⟨i,a,b,c⟩
          have ne : i ≠ first := by rintro rfl; exact head c
          exact ⟨i,by omega,by omega,c⟩
      simp only [attached, same, openNode, header, next, ite_eq_right head]



-- Closing the module changes only its end offset and the open-node
-- header. In particular this last write cannot change a token owner.
theorem close_module_frame (cells : Cells) (last : Int64)
    (openModule : cells syntax_open_node_cell = 1)
    (noParent : cells (syntax_node_base + syntax_parent_field) = 0)
    (validEnd : 0 ≤ last) :
    syntax_close (m := Memory) last cells = some ((), fun j =>
      if j = syntax_open_node_cell then 0
      else if j = syntax_node_base + syntax_end_field then last else cells j) := by
  have valueOK := Int64.not_lt.mpr validEnd
  have headRead : syntax_cell (m := Memory) syntax_open_node_cell cells = some (1, cells) := by
    change some (cells syntax_open_node_cell, cells) = _
    rw [openModule]
  simp only [syntax_close, Bind.bind, StateT.bind]
  rw [headRead]
  dsimp
  have writeEnd : syntax_put (m := Memory) (syntax_node_base + syntax_end_field) last cells =
      some ((), fun j => if j = syntax_node_base + syntax_end_field then last else cells j) := by
    simp (config := { decide := true }) [syntax_put, Effect_SyntaxMemory.write, valueOK,
      StateT.bind, Bind.bind]
    rfl
  change (syntax_put (m := Memory) (syntax_node_base + syntax_end_field) last cells).bind _ = _
  rw [writeEnd]
  dsimp
  change (syntax_put (m := Memory) syntax_open_node_cell (cells (syntax_node_base + syntax_parent_field)) _).bind _ = _
  rw [noParent]
  rfl

def tokenCell (i field : Nat) : Int64 :=
  syntax_token_base + Int64.ofNat i * syntax_token_cells + Int64.ofNat field

private theorem token_address {i field : Nat} (row : i < syntax_token_budget.toInt.toNat)
    (column : field < syntax_token_cells.toInt.toNat) :
    (tokenCell i field).toInt = 16 + (i : Int) * 4 + field := by
  change i < 65537 at row
  change field < 4 at column
  have val := Int64.toInt_ofNat_of_lt (n := 16 + i * 4 + field) (by omega)
  simp only [Int64.ofNat_add, Int64.ofNat_mul] at val
  exact_mod_cast val

private theorem owner_address {i : Nat} (hi : i < syntax_token_budget.toInt.toNat) :
    (ownerCell i).toInt = 16 + (i : Int) * 4 + 3 :=
  token_address (field := syntax_parent_field.toInt.toNat) hi (by decide)

def storedToken (cells : Cells) (i : Nat) : Tok :=
  ⟨cells (tokenCell i 0), cells (tokenCell i syntax_start_field.toInt.toNat),
    cells (tokenCell i syntax_end_field.toInt.toNat)⟩

private theorem observed_cell (addr : Int64) (lo : 0 ≤ addr.toInt)
    (hi : addr.toInt < syntax_buffer_cells.toInt) :
    syntax_cell (m := Memory) addr = fun cells => some (cells addr, cells) := by
  have nonnegative : ¬ addr < 0 := Int64.not_lt.mpr (Int64.le_iff_toInt_le.mpr lo)
  have inside : ¬ addr ≥ syntax_buffer_cells := Int64.not_le.mpr (Int64.lt_iff_toInt_lt.mpr hi)
  simp only [syntax_cell, decide_eq_false nonnegative, decide_eq_false inside, Bool.or_self,
    Bool.false_eq_true, ite_false, bind_pure]
  rfl

-- Read the actual record through the extracted checked address calculations
-- and all three effectful loads. A misplaced column invalidates this equality.
theorem syntax_tok_readback (cells : Cells) (i : Nat) (row : i < syntax_token_budget.toInt.toNat) :
    syntax_tok (m := Memory) (Int64.ofNat i) cells = some (storedToken cells i, cells) := by
  have val := token_address (field := 0) row (by decide)
  have start := token_address (field := syntax_start_field.toInt.toNat) row (by decide)
  have stop := token_address (field := syntax_end_field.toInt.toNat) row (by decide)
  let base := syntax_token_base + Int64.ofNat i * syntax_token_cells
  change (base + 0).toInt = 16 + (i : Int) * 4 + 0 at val
  rw [Int64.add_zero, Int.add_zero] at val
  change base.toInt = 16 + (i : Int) * 4 at val
  change (base + syntax_start_field).toInt = 16 + (i : Int) * 4 + 1 at start
  change (base + syntax_end_field).toInt = 16 + (i : Int) * 4 + 2 at stop
  change i < 65537 at row
  have size : syntax_buffer_cells.toInt = 1048576 := rfl
  have kindRead := observed_cell base (by omega) (by omega)
  have startRead := observed_cell (base + syntax_start_field) (by omega) (by omega)
  have stopRead := observed_cell (base + syntax_end_field) (by omega) (by omega)
  have index := Int64.toInt_ofNat_of_lt (n := i) (by omega)
  have product := Int64.toInt_ofNat_of_lt (n := i * 4) (by omega)
  rw [Int64.ofNat_mul] at product
  change (Int64.ofNat i * syntax_token_cells).toInt = ((i * 4 : Nat) : Int) at product
  have mulOk : inI64 ((Int64.ofNat i).toInt * syntax_token_cells.toInt) = true := by
    change decide (_ ≤ _ * (4 : Int) ∧ _ * 4 ≤ _) = true
    exact decide_eq_true (by omega)
  have baseOk : inI64 (syntax_token_base.toInt + (Int64.ofNat i * syntax_token_cells).toInt) = true := by
    change decide (_ ≤ (16 : Int) + _ ∧ 16 + _ ≤ _) = true
    exact decide_eq_true (by omega)
  have startOk : inI64 (base.toInt + syntax_start_field.toInt) = true := by
    change decide (_ ≤ _ + (1 : Int) ∧ _ + 1 ≤ _) = true
    exact decide_eq_true (by omega)
  have stopOk : inI64 (base.toInt + syntax_end_field.toInt) = true := by
    change decide (_ ≤ _ + (2 : Int) ∧ _ + 2 ≤ _) = true
    exact decide_eq_true (by omega)
  dsimp only [base] at kindRead startRead stopRead startOk stopOk
  simp only [syntax_tok, mulOk, baseOk, startOk, stopOk, Bool.not_true, Bool.false_eq_true,
    ite_false, pure_bind, kindRead, startRead, stopRead, storedToken, tokenCell, show Int64.ofNat 0 = 0 from rfl,
    Int64.add_zero]
  rfl

-- The three source postconditions, including actual state-preserving reads.
-- Indices and the count subtraction here have the source's signed word type.
def observedContract (cells : Cells) (length : Int64) : Prop :=
  ∃ count : Int64, syntax_cell (m := Memory) syntax_token_count_cell cells = some (count, cells) ∧
    0 < count ∧ inI64 (count.toInt - 1) = true ∧
    (∃ last, syntax_tok (m := Memory) (count - 1) cells = some (last, cells) ∧
      last.kind = eof_kind ∧ last.start = length) ∧
    ∀ i : Int64, 0 ≤ i → i < count - 1 →
      ∃ t, syntax_tok (m := Memory) i cells = some (t, cells) ∧
        (is_trivia t.kind = false →
          ∃ owner, syntax_cell (m := Memory)
            (syntax_token_base + i * syntax_token_cells + syntax_parent_field) cells =
              some (owner, cells) ∧ 1 < owner)

theorem observe_rows (cells : Cells) (length : Int64)
    (positive : 0 < (cells syntax_token_count_cell).toInt)
    (capacity : (cells syntax_token_count_cell).toInt.toNat ≤ syntax_token_budget.toInt.toNat)
    (rows : let last := (cells syntax_token_count_cell).toInt.toNat - 1
            (storedToken cells last).kind = eof_kind ∧ (storedToken cells last).start = length ∧
            ∀ i < last, is_trivia (storedToken cells i).kind = false → 1 < (cells (ownerCell i)).toInt) :
    observedContract cells length := by
  let count := cells syntax_token_count_cell
  let last := count.toInt.toNat - 1
  change 0 < count.toInt at positive
  change count.toInt.toNat ≤ 65537 at capacity
  have lastRow : last < syntax_token_budget.toInt.toNat := by
    change count.toInt.toNat - 1 < 65537
    omega
  have sub : (count - 1).toInt = count.toInt - 1 := by
    rw [Int64.toInt_sub]
    exact Int.bmod_eq_of_le (by change -9223372036854775808 ≤ count.toInt - 1; omega)
      (by change count.toInt - 1 < 9223372036854775808; omega)
  have lastWord : count - 1 = Int64.ofNat last := by
    apply Int64.toInt_inj.mp
    rw [sub, Int64.toInt_ofNat_of_lt (by change count.toInt.toNat - 1 < 9223372036854775808; omega)]
    dsimp only [last]
    omega
  refine ⟨count, ?_, Int64.lt_iff_toInt_lt.mpr positive, decide_eq_true (by omega), ?_, ?_⟩
  · rw [observed_cell _ (by decide) (by decide)]
  · rw [lastWord]
    exact ⟨_, syntax_tok_readback cells last lastRow, rows.1, rows.2.1⟩
  intro i lo hi
  have low : 0 ≤ i.toInt := Int64.le_iff_toInt_le.mp lo
  have high := Int64.lt_iff_toInt_lt.mp hi
  let n := i.toInt.toNat
  have earlier : n < last := by dsimp only [n, last]; omega
  have inside := Nat.lt_trans earlier lastRow
  have index : i = Int64.ofNat n := by
    apply Int64.toInt_inj.mp
    rw [Int64.toInt_ofNat_of_lt (by dsimp only [n]; omega)]
    exact (Int.toNat_of_nonneg low).symm
  rw [index]
  refine ⟨_, syntax_tok_readback cells n inside, fun significant => ?_⟩
  have addr := owner_address inside
  have bound : n < 65537 := inside
  have read := observed_cell (ownerCell n) (by omega) (by change _ < 1048576; omega)
  exact ⟨_, congrFun read cells, Int64.lt_iff_toInt_lt.mpr (rows.2.2 n earlier significant)⟩

-- This is the exact successful poststate of the final attachment followed
-- by syntax_close in parse_build. A change to either write is visible here.
noncomputable def finish (first count : Nat) (cells : Cells) (last : Int64) : Option (Unit × Cells) := do
  let (_, mid) ← «syntax_attach$fuel» (m := Memory) (count+1)
    (Int64.ofNat first) (Int64.ofNat (first+count)) cells
  syntax_close (m := Memory) last mid

theorem parse_build_final_writes (first count : Nat) (cells : Cells) (last : Int64)
    (bound : first + count ≤ syntax_token_budget.toInt.toNat)
    (openModule : cells syntax_open_node_cell = 1)
    (noParent : cells (syntax_node_base + syntax_parent_field) = 0) (validEnd : 0 ≤ last) :
    finish first count cells last =
    some ((), fun j => if j = syntax_open_node_cell then 0
      else if j = syntax_node_base + syntax_end_field then last
      else attached first count cells j) := by
  rw [finish, attach_range first count cells bound (by rw [openModule]; decide)]
  change syntax_close (m := Memory) last (attached first count cells) = _
  apply close_module_frame _ _ _ _ validEnd
  · have miss : ¬ ∃ i, first ≤ i ∧ i < first + count ∧ syntax_open_node_cell = ownerCell i := by
      rintro ⟨i, _, hi, eq⟩
      exact owner_not_header i (Nat.lt_of_lt_of_le hi bound) eq
    simpa only [attached, ite_eq_right miss] using openModule
  · have miss : ¬ ∃ i, first ≤ i ∧ i < first + count ∧
          syntax_node_base + syntax_parent_field = ownerCell i := by
      rintro ⟨i, _, hi, eq⟩
      have upper := Nat.lt_of_lt_of_le hi bound
      have address := owner_address upper
      have high := congrArg Int64.toInt eq
      change (270003 : Int) = _ at high
      change i < 65537 at upper
      omega
    simpa only [attached, ite_eq_right miss] using noParent

-- The abstract trailing-attachment observation used by normal_parse_build
-- is the physical owner column. The count and all three token data columns
-- retain their contents, including in the final EOF row.
theorem parse_build_token_frame (first count : Nat) (cells final : Cells) (last : Int64)
    (bound : first + count ≤ syntax_token_budget.toInt.toNat)
    (openModule : cells syntax_open_node_cell = 1)
    (noParent : cells (syntax_node_base + syntax_parent_field) = 0) (validEnd : 0 ≤ last)
    (returned : finish first count cells last = some ((), final)) :
    final syntax_token_count_cell = cells syntax_token_count_cell ∧
    ∀ i field, i < syntax_token_budget.toInt.toNat → field < syntax_token_cells.toInt.toNat →
      final (tokenCell i field) =
        if first ≤ i ∧ i < first+count ∧ field = syntax_parent_field.toInt.toNat
        then 1 else cells (tokenCell i field) := by
  rw [parse_build_final_writes first count cells last bound openModule noParent validEnd] at returned
  have replacement := congrArg Prod.snd (Option.some.inj returned)
  dsimp only at replacement
  rw [← replacement]
  constructor
  · have misses : ¬ ∃ i, first ≤ i ∧ i < first+count ∧ syntax_token_count_cell = ownerCell i := by
      rintro ⟨i, _, hi, atCount⟩
      have address := owner_address (Nat.lt_of_lt_of_le hi bound)
      have equal := congrArg Int64.toInt atCount
      change (0 : Int) = _ at equal
      omega
    simp (config := { decide := true }) [attached, misses]
  · intro i field row column
    have loc := token_address row column
    have rowLimit : i < 65537 := row
    have colLimit : field < 4 := column
    have header : tokenCell i field ≠ syntax_open_node_cell := by
      intro eq
      have atHeader := congrArg Int64.toInt eq
      change _ = (4 : Int) at atHeader
      omega
    have nodeEnd : tokenCell i field ≠ syntax_node_base + syntax_end_field := by
      intro eq
      have atEnd := congrArg Int64.toInt eq
      change _ = (270002 : Int) at atEnd
      omega
    have same : (∃ k, first ≤ k ∧ k < first+count ∧ tokenCell i field = ownerCell k) ↔
        first ≤ i ∧ i < first+count ∧ field = syntax_parent_field.toInt.toNat := by
      constructor
      · rintro ⟨k, lo, hi, equal⟩
        have location := owner_address (Nat.lt_of_lt_of_le hi bound)
        have matchCell := congrArg Int64.toInt equal
        change first ≤ i ∧ i < first+count ∧ field = 3
        omega
      · rintro ⟨lo, hi, rfl⟩
        exact ⟨i, lo, hi, rfl⟩
    simp [attached, header, nodeEnd, same, openModule]

end ParserAttachment
