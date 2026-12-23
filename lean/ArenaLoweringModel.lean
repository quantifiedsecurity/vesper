import Std

/-!
# Arena Lowering Model: Recursive SSA Misses, Sealing, Frame Liveness, and Dynamic Requests

A model of three lowering invariants. It is not extracted from the native
backend.

1. Fuel-bounded SSA predecessor resolution and common-value phi collapse.
2. 16-byte stack-base derivation from an entry reservation, and spill bounds.
3. Cursor, charge and alignment accounting for allocation requests whose size
   and alignment depend on earlier addresses.
-/

namespace Vesper.ArenaLoweringModel

def frameAlignmentBytes : Nat := 16
def wordAlignmentBytes : Nat := 8

/-! ## 1. Recursive SSA Predecessor Resolution -/

structure SsaBlock where
  sealed : Bool
  preds : List Nat
  defs : List (Nat × Nat)
  params : List (Nat × Nat)
  deriving DecidableEq, Repr

def lookupVar (entries : List (Nat × Nat)) (var : Nat) : Option Nat :=
  (entries.find? (fun p => p.1 == var)).map Prod.snd

/-- Common predecessor collapse: if every non-self value equals `v`, collapse to `v`. -/
def collapseCommon (selfParam : Nat) (vals : List Nat) : Option Nat :=
  let others := vals.filter (· != selfParam)
  match others with
  | [] => some 0
  | v :: rest => if rest.all (· == v) then some v else none

/-- Fuel-bounded recursive SSA resolver across sealed and unsealed blocks. -/
def resolveRec (cfg : Nat → SsaBlock) (selfSentinel : Nat) : Nat → Nat → Nat → Option Nat
  | 0, _, _ => none
  | fuel + 1, blk, var =>
      let b := cfg blk
      match lookupVar b.defs var with
      | some val => some val
      | none =>
          if !b.sealed then
            lookupVar b.params var
          else
            match b.preds.mapM (fun p => resolveRec cfg selfSentinel fuel p var) with
            | none => none
            | some predVals =>
                match collapseCommon selfSentinel predVals with
                | some common => some common
                | none => lookupVar b.params var

private theorem mapM_some_mono (f g : Nat → Option Nat)
    (le : ∀ x v, f x = some v → g x = some v) :
    ∀ (xs vs : List Nat), xs.mapM f = some vs → xs.mapM g = some vs := by
  intro xs
  induction xs with
  | nil => intro vs h; simpa using h
  | cons x rest ih =>
    intro vs h
    cases hx : f x with
    | none => simp [List.mapM_cons, hx] at h
    | some v =>
      cases hr : rest.mapM f with
      | none => simp [List.mapM_cons, hx, hr] at h
      | some tail =>
        simp [List.mapM_cons, hx, hr] at h
        subst h
        simp [List.mapM_cons, le x v hx, ih tail hr]

/-- More fuel never changes a resolved value. -/
theorem resolveRec_fuel_mono (cfg : Nat → SsaBlock) (sentinel : Nat) :
    ∀ (fuel blk var val : Nat), resolveRec cfg sentinel fuel blk var = some val →
      resolveRec cfg sentinel (fuel + 1) blk var = some val := by
  intro fuel
  induction fuel with
  | zero => intro blk var val h; simp [resolveRec] at h
  | succ n ih =>
    intro blk var val h
    rw [resolveRec] at h ⊢
    split at h
    · exact h
    · split at h
      · rename_i unsealed
        rw [if_pos unsealed]
        exact h
      · rename_i isSealed
        rw [if_neg isSealed]
        split at h
        · simp at h
        · rename_i vals hvals
          rw [mapM_some_mono _ (fun p => resolveRec cfg sentinel (n + 1) p var)
            (fun p v hp => ih p var v hp) _ _ hvals]
          exact h

/-- A collapsed phi stands for every incoming value other than itself. -/
theorem collapseCommon_sound (selfParam v : Nat) (vals : List Nat)
    (h : collapseCommon selfParam vals = some v) :
    ∀ x ∈ vals, x ≠ selfParam → x = v := by
  intro x mem ne
  have other : x ∈ vals.filter (· != selfParam) :=
    List.mem_filter.mpr ⟨mem, bne_iff_ne.mpr ne⟩
  unfold collapseCommon at h
  dsimp only at h
  split at h
  · rename_i empty
    rw [empty] at other
    cases other
  · rename_i first rest eq
    split at h
    · rename_i same
      cases h
      rw [eq] at other
      rcases List.mem_cons.mp other with rfl | tail
      · rfl
      · exact beq_iff_eq.mp (List.all_eq_true.mp same x tail)
    · cases h

/-! ## 2. Initial Entry Reservation, Liveness Scope, and Linked Stack Base -/

inductive NativeArch where
  | x86_64
  | aarch64
  deriving DecidableEq, Repr

structure LinkedFrame where
  arch : NativeArch
  stackTop : Nat
  initialReservation : Nat
  spillBytes : Nat
  topAligned : stackTop % frameAlignmentBytes = 0
  totalAligned : (initialReservation + spillBytes) % frameAlignmentBytes = 0
  fits : initialReservation + spillBytes ≤ stackTop

def LinkedFrame.stackBase (f : LinkedFrame) : Nat :=
  f.stackTop - (f.initialReservation + f.spillBytes)

def LinkedFrame.spillAddr (f : LinkedFrame) (slotOffset : Nat) : Nat :=
  f.stackBase + f.initialReservation + slotOffset

theorem entry_reservation_establishes_stack_base (f : LinkedFrame) :
    f.stackBase ≤ f.stackTop ∧
    f.stackTop - f.stackBase = f.initialReservation + f.spillBytes ∧
    f.stackBase % frameAlignmentBytes = 0 := by
  have hfit := f.fits
  have htop := f.topAligned
  have htot := f.totalAligned
  unfold LinkedFrame.stackBase frameAlignmentBytes at *
  refine ⟨by omega, by omega, ?_⟩
  omega

inductive LiveHome where
  | reg (regId : Nat)
  | spill (slotOffset : Nat)
  deriving DecidableEq, Repr

structure ScopeInvariant (f : LinkedFrame) (homes : List (Nat × LiveHome)) : Prop where
  inBounds : ∀ v off, (v, LiveHome.spill off) ∈ homes →
    off + wordAlignmentBytes ≤ f.spillBytes ∧ off % wordAlignmentBytes = 0
  disjointSpills : ∀ v1 v2 o1 o2,
    (v1, LiveHome.spill o1) ∈ homes →
    (v2, LiveHome.spill o2) ∈ homes →
    v1 ≠ v2 →
    o1 + wordAlignmentBytes ≤ o2 ∨ o2 + wordAlignmentBytes ≤ o1

theorem liveness_scope_spill_within_linked_frame (f : LinkedFrame)
    (homes : List (Nat × LiveHome)) (hInv : ScopeInvariant f homes)
    {v off : Nat} (hMem : (v, LiveHome.spill off) ∈ homes) :
    f.stackBase ≤ f.spillAddr off ∧
    f.spillAddr off + wordAlignmentBytes ≤ f.stackTop := by
  obtain ⟨hBound, _⟩ := hInv.inBounds v off hMem
  have hfit := f.fits
  unfold LinkedFrame.spillAddr LinkedFrame.stackBase wordAlignmentBytes at *
  omega

/-! ## 3. Static and Dynamic Request Lowering Across Allocator and Builder Paths -/

structure ArenaState where
  cursor : Nat
  limit : Nat
  charged : Nat
  deriving DecidableEq, Repr

def alignUp (addr align : Nat) : Nat :=
  let rem := addr % align
  if rem = 0 then addr else addr + (align - rem)

theorem alignUp_ge_and_aligned (addr align : Nat) (hPos : 0 < align) :
    addr ≤ alignUp addr align ∧ (alignUp addr align) % align = 0 := by
  unfold alignUp
  dsimp only
  split
  · rename_i hZero
    exact ⟨Nat.le_refl addr, hZero⟩
  · rename_i hNonzero
    have hLt : addr % align < align := Nat.mod_lt addr hPos
    refine ⟨by omega, ?_⟩
    have hDivMod : align * (addr / align) + addr % align = addr := Nat.div_add_mod addr align
    have hSum : addr + (align - addr % align) = align * (addr / align + 1) := by
      rw [Nat.mul_add, Nat.mul_one]
      omega
    rw [hSum, Nat.mul_mod_right]

/-- An allocation request whose size and alignment may depend on all prior addresses. -/
structure DynamicReq where
  computeSize : List Nat → Nat
  computeAlign : List Nat → Nat

def stepAlloc (st : ArenaState) (size align : Nat) : Option (Nat × ArenaState) :=
  if align = 0 then none
  else
    let aligned := alignUp st.cursor align
    let next := aligned + size
    if next ≤ st.limit then
      some (aligned, ⟨next, st.limit, st.charged + (next - st.cursor)⟩)
    else
      none

theorem stepAlloc_preserves_charge_and_alignment (st : ArenaState) (size align addr : Nat)
    (st' : ArenaState) (hStep : stepAlloc st size align = some (addr, st')) :
    0 < align ∧
    addr % align = 0 ∧
    st.cursor ≤ addr ∧
    addr + size = st'.cursor ∧
    st'.cursor ≤ st.limit ∧
    st'.limit = st.limit ∧
    st'.charged - st.charged = st'.cursor - st.cursor ∧
    st.charged ≤ st'.charged := by
  unfold stepAlloc at hStep
  split at hStep
  · simp at hStep
  · rename_i hNeZero
    dsimp only at hStep
    split at hStep
    · rename_i hFits
      injection hStep with hPair
      cases hPair
      have hPos : 0 < align := Nat.pos_of_ne_zero hNeZero
      obtain ⟨hGe, hMod⟩ := alignUp_ge_and_aligned st.cursor align hPos
      dsimp only
      refine ⟨hPos, hMod, hGe, rfl, hFits, rfl, ?_, ?_⟩ <;> omega
    · simp at hStep

def lowerRequests (reqs : List DynamicReq) (prior : List Nat)
    (st : ArenaState) : Option (List Nat × ArenaState) :=
  match reqs with
  | [] => some (prior, st)
  | r :: rest =>
      match stepAlloc st (r.computeSize prior) (r.computeAlign prior) with
      | none => none
      | some (addr, st') => lowerRequests rest (prior ++ [addr]) st'

/-- Over any sequence of address-dependent requests the cursor only advances,
stays within the limit, and the charge equals the bytes consumed. -/
theorem dynamic_lowering_accounts_charges (reqs : List DynamicReq) (prior out : List Nat)
    (init final : ArenaState)
    (hFit : init.cursor ≤ init.limit)
    (hRun : lowerRequests reqs prior init = some (out, final)) :
    init.cursor ≤ final.cursor ∧ final.cursor ≤ init.limit ∧ final.limit = init.limit ∧
      final.charged = init.charged + (final.cursor - init.cursor) := by
  induction reqs generalizing prior init with
  | nil =>
      simp [lowerRequests] at hRun
      obtain ⟨_, rfl⟩ := hRun
      exact ⟨Nat.le_refl _, hFit, rfl, by omega⟩
  | cons r rest ih =>
      simp only [lowerRequests] at hRun
      cases hStep : stepAlloc init (r.computeSize prior) (r.computeAlign prior) with
      | none => simp [hStep] at hRun
      | some pair =>
          rw [hStep] at hRun
          obtain ⟨_, _, hGe, hNext, hLim, hEqLim, hDiff, hChLe⟩ :=
            stepAlloc_preserves_charge_and_alignment init (r.computeSize prior)
              (r.computeAlign prior) pair.1 pair.2 hStep
          have hPairFit : pair.2.cursor ≤ pair.2.limit := by omega
          obtain ⟨hTailCur, hTailLim, hTailEqLim, hTailCh⟩ :=
            ih (prior ++ [pair.1]) pair.2 hPairFit hRun
          exact ⟨by omega, by omega, by omega, by omega⟩

end Vesper.ArenaLoweringModel
