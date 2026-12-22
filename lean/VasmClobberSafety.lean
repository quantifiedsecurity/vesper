-- lean/VasmClobberSafety.lean
namespace Vesper.VasmClobberSafety

/-- A register, or one slot of the frame a routine saves into. Distinct
locations do not overlap. -/
inductive Loc where
  | reg (r : Nat)
  | slot (s : Nat)
  deriving DecidableEq

/-- What a location is known to hold: the entry value of a register, the value
of a slot of the next frame, or nothing. -/
inductive Val where
  | entry (r : Nat)
  | next (s : Nat)
  | dirty
  deriving DecidableEq

abbrev State := Loc → Nat
abbrev AbsState := Loc → Val

def set {α : Type} (f : Loc → α) (l : Loc) (v : α) : Loc → α :=
  fun x => if x = l then v else f x

/-- `op` is any instruction with an ISA write set. `copy` is a register move,
save or restore. `loadNext` reads the next frame, which the routine never
writes. -/
inductive Inst where
  | op (lhsWrites isaWrites : List Loc) (step : State → State)
  | copy (dst src : Loc)
  | loadNext (dst : Loc) (s : Nat)

def exec (next : Nat → Nat) : Inst → State → State
  | .op _ _ step, σ => step σ
  | .copy dst src, σ => set σ dst (σ src)
  | .loadNext dst s, σ => set σ dst (next s)

def WellFormed : Inst → Prop
  | .op _ isa step => ∀ (σ : State) (l : Loc), l ∉ isa → step σ l = σ l
  | _ => True

def absStep : Inst → AbsState → Option AbsState
  | .op lhs isa _, a =>
      if isa.all (fun l => decide (l ∈ lhs)) then
        some (fun l => if l ∈ lhs then .dirty else a l)
      else none
  | .copy dst src, a => some (set a dst (a src))
  | .loadNext dst s, a => some (set a dst (.next s))

def execList (next : Nat → Nat) : List Inst → State → State
  | [], σ => σ
  | i :: is, σ => execList next is (exec next i σ)

def absList : List Inst → AbsState → Option AbsState
  | [], a => some a
  | i :: is, a =>
      match absStep i a with
      | some a' => absList is a'
      | none => none

def Holds (σ₀ : State) (next : Nat → Nat) (σ : State) (a : AbsState) :
    Prop :=
  (∀ l r, a l = .entry r → σ l = σ₀ (.reg r)) ∧
  (∀ l s, a l = .next s → σ l = next s)

def initAbs : AbsState
  | .reg r => .entry r
  | .slot _ => .dirty

theorem holds_init (σ₀ : State) (next : Nat → Nat) :
    Holds σ₀ next σ₀ initAbs := by
  constructor
  · intro l r h
    cases l with
    | reg q => cases h; rfl
    | slot q => cases h
  · intro l s h
    cases l <;> cases h

theorem holds_set (σ₀ : State) (next : Nat → Nat) (σ : State) (a : AbsState)
    (dst : Loc) (x : Nat) (v : Val) (h : Holds σ₀ next σ a)
    (h_entry : ∀ r, v = .entry r → x = σ₀ (.reg r))
    (h_next : ∀ s, v = .next s → x = next s) :
    Holds σ₀ next (set σ dst x) (set a dst v) := by
  constructor
  · intro l r hl
    by_cases hd : l = dst
    · simp [set, hd] at hl ⊢
      exact h_entry r hl
    · simp [set, hd] at hl ⊢
      exact h.1 l r hl
  · intro l s hl
    by_cases hd : l = dst
    · simp [set, hd] at hl ⊢
      exact h_next s hl
    · simp [set, hd] at hl ⊢
      exact h.2 l s hl

theorem absStep_sound (i : Inst) (h_wf : WellFormed i) (σ₀ : State)
    (next : Nat → Nat) (σ : State) (a a' : AbsState)
    (h_inv : Holds σ₀ next σ a) (h_step : absStep i a = some a') :
    Holds σ₀ next (exec next i σ) a' := by
  cases i with
  | op lhs isa step =>
      simp only [absStep] at h_step
      split at h_step
      · next h_cov =>
          cases h_step
          have keep : ∀ l, l ∉ lhs → step σ l = σ l := by
            intro l hl
            apply h_wf
            intro h_isa
            exact hl (of_decide_eq_true (List.all_eq_true.mp h_cov l h_isa))
          constructor
          · intro l r h
            by_cases hl : l ∈ lhs
            · simp [hl] at h
            · simp [hl] at h
              simp only [exec]
              rw [keep l hl]
              exact h_inv.1 l r h
          · intro l s h
            by_cases hl : l ∈ lhs
            · simp [hl] at h
            · simp [hl] at h
              simp only [exec]
              rw [keep l hl]
              exact h_inv.2 l s h
      · cases h_step
  | copy dst src =>
      cases h_step
      exact holds_set σ₀ next σ a dst (σ src) (a src) h_inv
        (fun r h => h_inv.1 src r h) (fun s h => h_inv.2 src s h)
  | loadNext dst s =>
      cases h_step
      exact holds_set σ₀ next σ a dst (next s) (.next s) h_inv
        (fun r h => by cases h) (fun t h => by cases h; rfl)

theorem absList_sound (σ₀ : State) (next : Nat → Nat) :
    ∀ (is : List Inst), (∀ i ∈ is, WellFormed i) →
      ∀ (σ : State) (a a' : AbsState), Holds σ₀ next σ a →
        absList is a = some a' → Holds σ₀ next (execList next is σ) a'
  | [], _, _, _, _, h_inv, h_run => by
      cases h_run
      exact h_inv
  | i :: is, h_wf, σ, a, a', h_inv, h_run => by
      simp only [absList] at h_run
      cases h_one : absStep i a with
      | none => simp [h_one] at h_run
      | some mid =>
          simp [h_one] at h_run
          have h_mid := absStep_sound i (h_wf i List.mem_cons_self) σ₀ next
            σ a mid h_inv h_one
          exact absList_sound σ₀ next is
            (fun j hj => h_wf j (List.mem_cons_of_mem i hj))
            (exec next i σ) mid a' h_mid h_run

/-- A basic block with the facts the checker assumes on entry to it. -/
structure Block where
  assume : List (Loc × Val)
  body : List Inst
  succs : List Nat

def known : List (Loc × Val) → AbsState
  | [], _ => .dirty
  | (l, v) :: rest, x => if x = l then v else known rest x

def establishes (a : AbsState) (facts : List (Loc × Val)) : Bool :=
  facts.all (fun f => decide (a f.1 = f.2))

theorem establishes_sound (a : AbsState) :
    ∀ (facts : List (Loc × Val)), establishes a facts = true →
      ∀ x, known facts x ≠ .dirty → a x = known facts x
  | [], _, _, h => absurd rfl h
  | (l, v) :: rest, h_all, x, h => by
      simp only [establishes, List.all_cons, Bool.and_eq_true] at h_all
      by_cases hx : x = l
      · simp [known, hx]
        exact of_decide_eq_true h_all.1
      · simp [known, hx] at h ⊢
        exact establishes_sound a rest h_all.2 x h

theorem holds_known (σ₀ : State) (next : Nat → Nat) (σ : State) (a : AbsState)
    (facts : List (Loc × Val)) (h_inv : Holds σ₀ next σ a)
    (h : establishes a facts = true) : Holds σ₀ next σ (known facts) := by
  constructor
  · intro l r hl
    have same := establishes_sound a facts h l (by rw [hl]; intro c; cases c)
    exact h_inv.1 l r (same.trans hl)
  · intro l s hl
    have same := establishes_sound a facts h l (by rw [hl]; intro c; cases c)
    exact h_inv.2 l s (same.trans hl)

/-- A block without successors is a routine exit. -/
def checkBlock (g : List Block) (exitOk : AbsState → Bool) (b : Block) : Bool :=
  match absList b.body (known b.assume) with
  | none => false
  | some out =>
      if b.succs.isEmpty then exitOk out
      else b.succs.all (fun j =>
        match g[j]? with
        | some c => establishes out c.assume
        | none => false)

/-- Block 0 is the entry. -/
def checkRoutine (g : List Block) (exitOk : AbsState → Bool) : Bool :=
  (match g[0]? with
   | some b => establishes initAbs b.assume
   | none => false) && g.all (checkBlock g exitOk)

def BlocksWellFormed (g : List Block) : Prop :=
  ∀ b ∈ g, ∀ i ∈ b.body, WellFormed i

/-- Every finite path from block `i` to an exit, taking any successor. -/
inductive Runs (next : Nat → Nat) (g : List Block) :
    Nat → State → State → Prop where
  | exit {i : Nat} {b : Block} {σ : State} :
      g[i]? = some b → b.succs = [] →
      Runs next g i σ (execList next b.body σ)
  | jump {i j : Nat} {b : Block} {σ τ : State} :
      g[i]? = some b → j ∈ b.succs →
      Runs next g j (execList next b.body σ) τ →
      Runs next g i σ τ

theorem runs_sound (σ₀ : State) (next : Nat → Nat) (g : List Block)
    (exitOk : AbsState → Bool) (h_wf : BlocksWellFormed g)
    (h_check : ∀ b ∈ g, checkBlock g exitOk b = true)
    {i : Nat} {σ τ : State} (h_run : Runs next g i σ τ) :
    ∀ b, g[i]? = some b → Holds σ₀ next σ (known b.assume) →
      ∃ out, exitOk out = true ∧ Holds σ₀ next τ out := by
  induction h_run with
  | exit h_at h_end =>
      intro b h_b h_inv
      rw [h_at] at h_b
      cases h_b
      have h_mem := List.mem_of_getElem? h_at
      have h_block := h_check _ h_mem
      simp only [checkBlock] at h_block
      split at h_block
      · cases h_block
      · next out h_out =>
          simp [h_end] at h_block
          exact ⟨out, h_block, absList_sound σ₀ next _ (h_wf _ h_mem) _ _ _ h_inv h_out⟩
  | jump h_at h_succ _ ih =>
      intro b h_b h_inv
      rw [h_at] at h_b
      cases h_b
      have h_mem := List.mem_of_getElem? h_at
      have h_block := h_check _ h_mem
      simp only [checkBlock] at h_block
      split at h_block
      · cases h_block
      · next out h_out =>
          have h_end := absList_sound σ₀ next _ (h_wf _ h_mem) _ _ _ h_inv h_out
          split at h_block
          · next h_empty =>
              rw [List.isEmpty_iff.mp h_empty] at h_succ
              cases h_succ
          · have h_edge := List.all_eq_true.mp h_block _ h_succ
            split at h_edge
            · next c h_c =>
                exact ih c h_c (holds_known σ₀ next _ out c.assume h_end h_edge)
            · cases h_edge

theorem routine_sound (next : Nat → Nat) (g : List Block) (exitOk : AbsState → Bool)
    (h_wf : BlocksWellFormed g) (h_check : checkRoutine g exitOk = true)
    (σ₀ τ : State) (h_run : Runs next g 0 σ₀ τ) :
    ∃ out, exitOk out = true ∧ Holds σ₀ next τ out := by
  simp only [checkRoutine, Bool.and_eq_true] at h_check
  obtain ⟨h_first, h_all⟩ := h_check
  split at h_first
  · next b h_b =>
      exact runs_sound σ₀ next g exitOk h_wf (List.all_eq_true.mp h_all) h_run b h_b
        (holds_known σ₀ next σ₀ initAbs b.assume (holds_init σ₀ next) h_first)
  · cases h_first

/-- Exit condition of a routine that returns to its caller. -/
def returnExit (regs preserves allowed : List Nat) (a : AbsState) : Bool :=
  preserves.all (fun r => decide (a (.reg r) = .entry r)) &&
  regs.all (fun r => decide (a (.reg r) = .entry r) || decide (r ∈ allowed))

/-- Exit condition of a context switch. `save` pairs each preserved register
with its frame slot. -/
def switchExit (regs : List Nat) (save : List (Nat × Nat)) (allowed : List Nat)
    (a : AbsState) : Bool :=
  save.all (fun p =>
    decide (a (.slot p.2) = .entry p.1) && decide (a (.reg p.1) = .next p.2)) &&
  regs.all (fun r =>
    decide (a (.reg r) = .entry r) || decide (r ∈ allowed) ||
    decide (r ∈ save.map Prod.fst))

theorem vasm_preserves_callee_and_pinned_regs
    (next : Nat → Nat) (g : List Block) (regs preserves allowed : List Nat)
    (h_wf : BlocksWellFormed g)
    (h_check : checkRoutine g (returnExit regs preserves allowed) = true)
    (σ₀ τ : State) (h_run : Runs next g 0 σ₀ τ)
    (r : Nat) (h_pres : r ∈ preserves) :
    τ (.reg r) = σ₀ (.reg r) := by
  obtain ⟨out, h_exit, h_holds⟩ := routine_sound next g _ h_wf h_check σ₀ τ h_run
  simp only [returnExit, Bool.and_eq_true] at h_exit
  exact h_holds.1 _ _ (of_decide_eq_true (List.all_eq_true.mp h_exit.1 r h_pres))

theorem vasm_clobbers_confined_to_declared
    (next : Nat → Nat) (g : List Block) (regs preserves allowed : List Nat)
    (h_wf : BlocksWellFormed g)
    (h_check : checkRoutine g (returnExit regs preserves allowed) = true)
    (σ₀ τ : State) (h_run : Runs next g 0 σ₀ τ)
    (r : Nat) (h_reg : r ∈ regs) (h_mut : τ (.reg r) ≠ σ₀ (.reg r)) :
    r ∈ allowed := by
  obtain ⟨out, h_exit, h_holds⟩ := routine_sound next g _ h_wf h_check σ₀ τ h_run
  simp only [returnExit, Bool.and_eq_true] at h_exit
  have h_or := List.all_eq_true.mp h_exit.2 r h_reg
  simp only [Bool.or_eq_true, decide_eq_true_eq] at h_or
  cases h_or with
  | inl h_same => exact absurd (h_holds.1 _ _ h_same) h_mut
  | inr h_allowed => exact h_allowed

theorem vasm_switch_saves_and_restores
    (next : Nat → Nat) (g : List Block) (regs : List Nat) (save : List (Nat × Nat))
    (allowed : List Nat) (h_wf : BlocksWellFormed g)
    (h_check : checkRoutine g (switchExit regs save allowed) = true)
    (σ₀ τ : State) (h_run : Runs next g 0 σ₀ τ)
    (r s : Nat) (h_saved : (r, s) ∈ save) :
    τ (.slot s) = σ₀ (.reg r) ∧ τ (.reg r) = next s := by
  obtain ⟨out, h_exit, h_holds⟩ := routine_sound next g _ h_wf h_check σ₀ τ h_run
  simp only [switchExit, Bool.and_eq_true] at h_exit
  have h_pair := List.all_eq_true.mp h_exit.1 (r, s) h_saved
  simp only [Bool.and_eq_true, decide_eq_true_eq] at h_pair
  exact ⟨h_holds.1 _ _ h_pair.1, h_holds.2 _ _ h_pair.2⟩

theorem vasm_switch_clobbers_confined
    (next : Nat → Nat) (g : List Block) (regs : List Nat) (save : List (Nat × Nat))
    (allowed : List Nat) (h_wf : BlocksWellFormed g)
    (h_check : checkRoutine g (switchExit regs save allowed) = true)
    (σ₀ τ : State) (h_run : Runs next g 0 σ₀ τ)
    (r : Nat) (h_reg : r ∈ regs) (h_unsaved : r ∉ save.map Prod.fst)
    (h_mut : τ (.reg r) ≠ σ₀ (.reg r)) :
    r ∈ allowed := by
  obtain ⟨out, h_exit, h_holds⟩ := routine_sound next g _ h_wf h_check σ₀ τ h_run
  simp only [switchExit, Bool.and_eq_true] at h_exit
  have h_or := List.all_eq_true.mp h_exit.2 r h_reg
  simp only [Bool.or_eq_true, decide_eq_true_eq] at h_or
  rcases h_or with (h_same | h_allowed) | h_save
  · exact absurd (h_holds.1 _ _ h_same) h_mut
  · exact h_allowed
  · exact absurd h_save h_unsaved

/-- Switching away and later switching back to the saved frame restores every
preserved register. -/
theorem vasm_switch_round_trip
    (g : List Block) (regs : List Nat) (save : List (Nat × Nat)) (allowed : List Nat)
    (h_wf : BlocksWellFormed g)
    (h_check : checkRoutine g (switchExit regs save allowed) = true)
    (next : Nat → Nat) (σ₀ τ₀ σ₁ τ₁ : State)
    (h_away : Runs next g 0 σ₀ τ₀)
    (h_back : Runs (fun s => τ₀ (.slot s)) g 0 σ₁ τ₁)
    (r s : Nat) (h_saved : (r, s) ∈ save) :
    τ₁ (.reg r) = σ₀ (.reg r) := by
  have away := vasm_switch_saves_and_restores next g regs save allowed h_wf h_check
    σ₀ τ₀ h_away r s h_saved
  have back := vasm_switch_saves_and_restores _ g regs save allowed h_wf h_check
    σ₁ τ₁ h_back r s h_saved
  exact back.2.trans away.1

/-! Register 3 is preserved in each example. Each graph carries the facts
the checker assumes at each block. -/

def kept : List (Loc × Val) := [(.reg 3, .entry 3)]

def saved : List (Loc × Val) := [(.slot 0, .entry 3)]

/-- Save, overwrite, then restore on one arm; `other` is the second arm. -/
def twoArms (other : List Inst) : List Block :=
  [⟨kept, [.copy (.slot 0) (.reg 3), .op [.reg 3] [.reg 3] id], [1, 2]⟩,
   ⟨saved, [.copy (.reg 3) (.slot 0)], []⟩,
   ⟨saved, other, []⟩]

theorem restore_on_both_arms_accepted :
    checkRoutine (twoArms [.copy (.reg 3) (.slot 0)])
      (returnExit [3] [3] []) = true := by decide

theorem missing_restore_on_one_arm_rejected :
    checkRoutine (twoArms []) (returnExit [3] [3] []) = false := by decide

def undeclaredWrite : List Block :=
  [⟨kept, [.op [] [.reg 3] id], []⟩]

theorem unlisted_isa_write_rejected :
    checkRoutine undeclaredWrite (returnExit [3] [] [3]) = false := by decide

def switchOne : List Block :=
  [⟨kept, [.copy (.slot 0) (.reg 3), .loadNext (.reg 3) 0], []⟩]

theorem switch_accepted :
    checkRoutine switchOne (switchExit [3] [(3, 0)] []) = true := by decide

theorem switch_fails_return_rule :
    checkRoutine switchOne (returnExit [3] [3] []) = false := by decide

end Vesper.VasmClobberSafety
