namespace Lookup.Vesper.InternerProof
open LookupEquations

def slotWords := 2

theorem slot_word (a : Array UInt64) (i : UInt64) : u64_at a i = a[i.toNat]?.getD 0 := by
  simp only [u64_at, «$block_u64_at_0», Id.run, pure]
  cases a[i.toNat]? <;> rfl

theorem pair_offsets (i : UInt64) :
    (slotOffset i).toNat = i.toNat % 2^63 * slotWords ∧
    (inc (slotOffset i)).toNat = (slotOffset i).toNat + 1 := by
  have offset : (slotOffset i).toNat = i.toNat % 2^63 * slotWords := by
    change (i <<< 1).toNat = _
    rw [UInt64.toNat_shiftLeft, Nat.shiftLeft_eq]
    exact Nat.mul_mod_mul_right 2 i.toNat (2^63)
  refine ⟨offset, ?_⟩
  rw [show inc (slotOffset i) = slotOffset i + 1 by rfl, UInt64.toNat_add,
    show (1 : UInt64).toNat = 1 by rfl]
  unfold slotWords at offset
  exact Nat.mod_eq_of_lt (by omega)

def writePair (t : Tokens) (i tag w : UInt64) : Tokens :=
  let j := slotOffset i
  { t with slots := (t.slots.setIfInBounds j.toNat tag).setIfInBounds (inc j).toNat w }

theorem write_size (t : Tokens) (i tag w : UInt64) :
    (writePair t i tag w).slots.size = t.slots.size := by
  simp only [writePair, Array.size_setIfInBounds]

theorem pair_read (t : Tokens) (i j tag w : UInt64) (size : ∃ n, t.slots.size = n*slotWords) :
    let u := writePair t i tag w
    if (slotOffset i).toNat = (slotOffset j).toNat ∧ (slotOffset j).toNat < t.slots.size
    then slotTag u j = tag ∧ slotPrefix u j = w
    else slotTag u j = slotTag t j ∧ slotPrefix u j = slotPrefix t j := by
  obtain ⟨n, len⟩ := size
  obtain ⟨x, xx⟩ := pair_offsets i
  obtain ⟨y, yy⟩ := pair_offsets j
  unfold slotWords at x y len
  simp only [slotTag, slotPrefix, writePair, slot_word, Array.getElem?_setIfInBounds,
    Array.size_setIfInBounds, xx, yy, ite_eq_right (by omega : (slotOffset i).toNat+1 ≠ (slotOffset j).toNat),
    ite_eq_right (by omega : (slotOffset i).toNat ≠ (slotOffset j).toNat+1)]
  by_cases eq : (slotOffset i).toNat = (slotOffset j).toNat
  · rw [eq]
    by_cases lt : (slotOffset j).toNat < t.slots.size
    · simp only [lt, show (slotOffset j).toNat+1 < t.slots.size by omega,
        ite_true, Option.getD_some, and_self]
    · simp only [lt, show ¬(slotOffset j).toNat+1 < t.slots.size by omega,
        ite_true, ite_false, and_false, Array.getElem?_eq_none (Nat.le_of_not_lt lt),
        Array.getElem?_eq_none (by omega : t.slots.size ≤ (slotOffset j).toNat + 1), and_self]
  · simp only [eq, Nat.add_right_cancel_iff, false_and, ite_false, and_self]

theorem write_context (t : Tokens) (i tag w : UInt64) (size : ∃ n, t.slots.size = n*slotWords)
    (slots : SlotContexts t) (ctx : SlotContext tag w) : SlotContexts (writePair t i tag w) := by
  intro j occupied
  have pair := pair_read t i j tag w size
  dsimp only at pair
  split at pair
  · rw [pair.1, pair.2]
    exact ctx
  · rw [pair.1, pair.2]
    exact slots j (pair.1 ▸ occupied)

/-- Count occupied logical slots in the first n pairs of the emitted word array. -/
def slotUse (t : Tokens) : Nat → Nat
  | 0 => 0
  | n+1 => slotUse t n + if slotTag t n.toUInt64 = 0 then 0 else 1

theorem find_vacancy (t : Tokens) (n : Nat) (spare : slotUse t n < n) :
    ∃ i, i.toNat < n ∧ slotTag t i = 0 := by
  induction n with
  | zero => omega
  | succ n ih =>
    by_cases free : slotTag t n.toUInt64 = 0
    · have le : n.toUInt64.toNat ≤ n := Nat.mod_le _ _
      exact ⟨n.toUInt64, by omega, free⟩
    rw [slotUse, ite_eq_right free] at spare
    obtain ⟨i, lt, eq⟩ := ih (by omega)
    exact ⟨i, by omega, eq⟩

theorem offset_inside (n : Nat) (small : n < 2^63) :
    (slotOffset n.toUInt64).toNat = n*slotWords := by
  rw [(pair_offsets _).1, show n.toUInt64.toNat = n by exact Nat.mod_eq_of_lt (by omega),
    Nat.mod_eq_of_lt small]

theorem use_bound (t : Tokens) (i tag w : UInt64) (size : ∃ n, t.slots.size = n*slotWords)
    (n : Nat) (small : n ≤ 2^63) :
    slotUse (writePair t i tag w) n ≤ slotUse t n + if i.toNat % 2^63 < n then 1 else 0 := by
  induction n with
  | zero => simp [slotUse]
  | succ n ih =>
    have lt : n < 2^63 := by omega
    have bound := ih (by omega)
    have pair := pair_read t i n.toUInt64 tag w size
    dsimp only at pair
    rw [offset_inside n lt, (pair_offsets i).1] at pair
    unfold slotWords at pair
    rw [slotUse, slotUse]
    split at pair
    · split at bound <;> grind
    · rw [pair.1]
      split at bound <;> grind

def SlotLayout (t : Tokens) (bits : Nat) : Prop :=
  bits < 63 ∧ t.slots.size = 2^bits * slotWords ∧ SlotContexts t

theorem layout_room (t : Tokens) (bits : Nat) (layout : SlotLayout t bits)
    (vacant : slotUse t (2^bits) < 2^bits) : SlotRoom t := by
  obtain ⟨small, size, _⟩ := layout
  have bound := Nat.pow_le_pow_right (n := 2) (by decide) (show bits ≤ 62 by omega)
  unfold slotWords at size
  exact ⟨bits, by omega, by omega, find_vacancy _ _ vacant⟩

def SlotUpdate (t u : Tokens) (bits : Nat) : Prop :=
  SlotLayout u bits ∧ slotUse u (2^bits) ≤ slotUse t (2^bits) + 1 ∧
    u = { t with slots := u.slots }

theorem pair_update (t : Tokens) (i tag w : UInt64) (bits : Nat) (layout : SlotLayout t bits)
    (ctx : SlotContext tag w) : SlotUpdate t (writePair t i tag w) bits := by
  obtain ⟨small, size, slots⟩ := layout
  have paired := Exists.intro (p := fun n => t.slots.size = n*slotWords) _ size
  have bound := use_bound t i tag w paired (2^bits)
    (Nat.pow_le_pow_right (by decide) (by omega))
  refine ⟨⟨small, (write_size _ _ _ _).trans size, write_context _ _ _ _ paired slots ctx⟩,
    ?_, rfl⟩
  split at bound <;> omega

abbrev SlotPass := UInt64 → UInt64 → Tokens → UInt64 → UInt64 → Unit × Tokens

def slotLoop (base : SlotPass) : Nat → SlotPass
  | 0 => base
  | n+1 => openSlot1 (slotLoop base n)

def collisionCost := 3

theorem slot_step (base : SlotPass) (n : Nat) (i mask : UInt64) (t : Tokens) (tag w : UInt64) :
    slotLoop base (n+1) i mask t tag w =
      (if slotTag t i = 0 then ((), writePair t i tag w)
       else slotLoop base n ((i+1) &&& mask) mask t tag w) ∧
    «$block_slot_insert_1$fuel» (m := Option) (n+collisionCost) i mask t tag w =
      (if slotTag t i = 0 then some ((), writePair t i tag w)
       else «$block_slot_insert_1$fuel» n ((i+1) &&& mask) mask t tag w) := by
  rw [slotLoop]
  simp only [openSlot1, slotTag, slotOffset, collisionCost, «$block_slot_insert_1$fuel»,
    «$block_slot_insert_3$fuel», «$block_slot_insert_4$fuel», «$block_slot_insert_5$fuel»,
    Id.run, pure, beq_iff_eq]
  by_cases h : u64_at t.slots (shl i 1) = 0 <;> simp only [h, ite_true, ite_false] <;>
    exact ⟨rfl,rfl⟩

/-- All continuations and sufficient fuel depths choose the same empty slot. -/
def SlotResolved (t : Tokens) (i tag w : UInt64) (budget : Nat) : Prop :=
  ∃ j, slotTag t j = 0 ∧ ∀ n m, budget ≤ n → budget * collisionCost ≤ m →
    (∀ base, slotLoop base n i (slotMask t) t tag w = ((), writePair t j tag w)) ∧
    «$block_slot_insert_1$fuel» (m := Option) m i (slotMask t) t tag w =
      some ((), writePair t j tag w)

theorem slot_continue (t : Tokens) (tag w i : UInt64) (budget : Nat)
    (step : slotTag t i ≠ 0 → SlotResolved t ((i+1) &&& slotMask t) tag w budget) :
    SlotResolved t i tag w (budget+1) := by
  have peel (n m : Nat) (hn : budget+1 ≤ n) (hm : (budget+1)*collisionCost ≤ m) :
      ∃ a b, n = a+1 ∧ m = b+collisionCost ∧ budget ≤ a ∧ budget*collisionCost ≤ b := by
    refine ⟨n-1,m-collisionCost,?_,?_,?_,?_⟩ <;> unfold collisionCost at * <;> omega
  by_cases free : slotTag t i = 0
  · refine ⟨i,free,?_⟩
    intro n m hn hm
    obtain ⟨a,b,rfl,rfl,_,_⟩ := peel n m hn hm
    constructor
    · intro base
      rw [(slot_step base a i _ t tag w).1, ite_eq_left free]
    · rw [(slot_step (fun _ _ t _ _ => ((),t)) b i _ t tag w).2, ite_eq_left free]
  obtain ⟨j, atJ, done⟩ := step free
  refine ⟨j,atJ,?_⟩
  intro n m hn hm
  obtain ⟨a,b,rfl,rfl,ha,hb⟩ := peel n m hn hm
  constructor
  · intro base
    rw [(slot_step base a i _ t tag w).1, ite_eq_right free, (done a b ha hb).1 base]
  · rw [(slot_step (fun _ _ t _ _ => ((),t)) b i _ t tag w).2, ite_eq_right free, (done a b ha hb).2]

theorem slot_resolves (t : Tokens) (tag w i : UInt64) (room : SlotRoom t) :
    SlotResolved t i tag w (t.slots.size/slotWords+1) := by
  apply slot_continue
  intro _
  obtain ⟨k, lt, endAt⟩ := symbol_free t room (i+1)
  suffices loop : ∀ n j, j ≤ k → k < j+n →
      SlotResolved t (visit (slotMask t) (i+1) j) tag w n from
    loop _ 0 (Nat.zero_le k) (by unfold slotWords; omega)
  intro n
  induction n with
  | zero => intro j a b; omega
  | succ n ih =>
    intro j a b
    apply slot_continue
    intro full
    have neq : j ≠ k := by
      intro eq
      subst j
      exact full endAt
    exact ih (j+1) (by omega) (by omega)

def slotEntryCost := 2

def slotWrite (base : SlotPass) (n : Nat) := openSlot (slotLoop base n)

theorem slot_inserted (t : Tokens) (tag w h : UInt64) (bits : Nat)
    (layout : SlotLayout t bits) (vacant : slotUse t (2^bits) < 2^bits)
    (ctx : SlotContext tag w) :
    let budget := t.slots.size/slotWords+1
    ∃ u, SlotUpdate t u bits ∧ (∀ base n, budget ≤ n → slotWrite base n t h tag w = ((),u)) ∧
      ∀ m, budget * collisionCost ≤ m →
        «slot_insert$fuel» (m := Option) (m+slotEntryCost) t h tag w = some ((),u) := by
  intro budget
  obtain ⟨j, _, run⟩ := slot_resolves t tag w (slotHome t h) (layout_room _ _ layout vacant)
  refine ⟨_, pair_update t j tag w bits layout ctx, ?_, ?_⟩
  · intro base n hn
    exact (run n _ hn (Nat.le_refl _)).1 base
  · intro m hm
    exact (run _ m (Nat.le_refl _) hm).2

abbrev MovePass := UInt64 → UInt64 → Array UInt64 → Tokens → Unit × Tokens

structure MoveBase where
  slot : SlotPass
  move : MovePass

def moveLoop (base : MoveBase) (n : Nat) : Nat → MovePass
  | 0 => base.move
  | k+1 => openGrow1 (slotWrite base.slot n) (moveLoop base n k)

def savedHash (t : Tokens) (tag : UInt64) :=
  u64_at t.sym_hash (widened (narrow tag) - 1)

def moveCost := 5
def moveCall := 1

theorem move_done (base : MoveBase) (n k m : Nat) (j old : UInt64)
    (a : Array UInt64) (t : Tokens) (stop : j ≥ old) :
    moveLoop base n (k+1) j old a t = ((),t) ∧
    «$block_slots_grow_1$fuel» (m := Option) (m+moveCost) j old a t = some ((),t) := by
  rw [moveLoop]
  simp only [openGrow1, moveCost, «$block_slots_grow_1$fuel», «$block_slots_grow_3$fuel»,
    «$block_slots_grow_2$fuel», Id.run, pure, stop, decide_true, ite_true]
  exact ⟨trivial,trivial⟩

theorem move_empty (base : MoveBase) (n k m : Nat) (j old : UInt64)
    (a : Array UInt64) (t : Tokens) (go : ¬j ≥ old) (free : u64_at a j = 0) :
    moveLoop base n (k+1) j old a t = moveLoop base n k (j+2) old a t ∧
    «$block_slots_grow_1$fuel» (m := Option) (m+moveCost) j old a t =
      «$block_slots_grow_1$fuel» m (j+2) old a t := by
  rw [moveLoop]
  simp only [openGrow1, moveCost, «$block_slots_grow_1$fuel», «$block_slots_grow_4$fuel»,
    «$block_slots_grow_5$fuel», «$block_slots_grow_8$fuel», «$block_slots_grow_9$fuel»,
    Id.run, pure, go, decide_false, Bool.false_eq_true, ite_false, free, bne_self_eq_false]
  exact ⟨rfl,rfl⟩

theorem move_used (base : MoveBase) (n k m : Nat) (j old : UInt64)
    (a : Array UInt64) (t u : Tokens) (go : ¬j ≥ old) (occupied : u64_at a j ≠ 0)
    (frame : u = {t with slots := u.slots})
    (insert : slotWrite base.slot n t (savedHash t (u64_at a j)) (u64_at a j) (u64_at a (inc j)) = ((),u))
    (fuel : «slot_insert$fuel» (m := Option) (m+moveCall) t (savedHash t (u64_at a j))
      (u64_at a j) (u64_at a (inc j)) = some ((),u)) :
    moveLoop base n (k+1) j old a t = moveLoop base n k (j+2) old a u ∧
    «$block_slots_grow_1$fuel» (m := Option) (m+moveCost) j old a t =
      «$block_slots_grow_1$fuel» m (j+2) old a u := by
  rw [moveLoop]
  simp only [openGrow1, moveCost, «$block_slots_grow_1$fuel», «$block_slots_grow_4$fuel»,
    «$block_slots_grow_5$fuel», «$block_slots_grow_7$fuel», «$block_slots_grow_9$fuel»,
    Id.run, pure, go, decide_false, Bool.false_eq_true, ite_false, bne_iff_ne, ite_eq_left occupied]
  change moveLoop base n k (j+2) old a
    (slotFields t (slotWrite base.slot n t (savedHash t (u64_at a j)) (u64_at a j) (u64_at a (inc j))).2) = _ ∧
    («slot_insert$fuel» (m := Option) (m+moveCall) t (savedHash t (u64_at a j))
      (u64_at a j) (u64_at a (inc j)) >>= fun pair =>
       «$block_slots_grow_1$fuel» m (j+2) old a (slotFields t pair.2)) = _
  rw [insert, fuel]
  have saved : slotFields t u = u := by rw [frame]; rfl
  simp only [Bind.bind, Option.bind, saved]
  exact ⟨True.intro, True.intro⟩

def slotBudget (bits : Nat) := 2^(bits+1)+1

def moveBudget (bits remaining : Nat) :=
  (remaining+1)*moveCost + slotBudget bits * collisionCost + slotEntryCost

/-- A partial rebuild can only change the slot array. The occupancy bound counts
nonzero tags encountered so far, including all collisions during insertion. -/
def Moved (t u : Tokens) (bits index : Nat) : Prop :=
  SlotLayout u (bits+1) ∧ slotUse u (2^(bits+1)) ≤ index ∧ u = { t with slots := u.slots }

def moveAt (base : MoveBase) (n k : Nat) (src t : Tokens) (i : Nat) :=
  moveLoop base n k (slotOffset i.toUInt64) src.slots.size.toUInt64 src.slots t

noncomputable def moveFuel (m : Nat) (src t : Tokens) (i : Nat) :=
  «$block_slots_grow_1$fuel» (m := Option) m (slotOffset i.toUInt64) src.slots.size.toUInt64 src.slots t

theorem move_index (src : Tokens) (bits i : Nat) (layout : SlotLayout src bits)
    (small : bits+1 < 63) (inside : i ≤ 2^bits) :
    (slotOffset i.toUInt64 ≥ src.slots.size.toUInt64 ↔ i = 2^bits) ∧
    slotOffset i.toUInt64 + 2 = slotOffset (i+1).toUInt64 := by
  have bound := Nat.pow_le_pow_right (n := 2) (by decide) (show bits ≤ 61 by omega)
  have a := offset_inside i (by omega)
  have b := offset_inside (i+1) (by omega)
  have size := layout.2.1
  unfold slotWords at a b size
  constructor
  · rw [ge_iff_le, UInt64.le_iff_toNat_le, a,
      show src.slots.size.toUInt64.toNat = src.slots.size by exact Nat.mod_eq_of_lt (by omega)]
    omega
  · apply UInt64.toNat_inj.mp
    rw [UInt64.toNat_add, a, b, show (2 : UInt64).toNat = 2 by rfl, Nat.mod_eq_of_lt (by omega)]
    omega

theorem use_capacity (t : Tokens) (n : Nat) : slotUse t n ≤ n := by
  induction n with
  | zero => exact Nat.le_refl _
  | succ n ih => rw [slotUse]; split <;> omega

theorem move_one (src t : Tokens) (bits i : Nat) (layout : SlotLayout src bits)
    (small : bits+1 < 63) (inside : i < 2^bits)
    (ready : SlotLayout t (bits+1)) (used : slotUse t (2^(bits+1)) ≤ slotUse src i) :
    ∃ u, Moved t u bits (slotUse src (i+1)) ∧ ∀ (base : MoveBase) n k m, slotBudget bits ≤ n →
      slotBudget bits * collisionCost + slotEntryCost ≤ m →
      moveAt base n (k+1) src t i = moveAt base n k src u (i+1) ∧
      moveFuel (m+moveCost) src t i = moveFuel m src u (i+1) := by
  obtain ⟨stop, next⟩ := move_index _ _ _ layout small (Nat.le_of_lt inside)
  have go := mt stop.mp (Nat.ne_of_lt inside)
  by_cases free : slotTag src i.toUInt64 = 0
  · refine ⟨t, ⟨ready, by rw [slotUse, ite_eq_left free]; exact used, rfl⟩, ?_⟩
    intro base n k m hn hm
    have step := move_empty base n k m _ _ src.slots t go free
    rw [next] at step
    exact step
  have vacant : slotUse t (2^(bits+1)) < 2^(bits+1) := by
    have := use_capacity src i
    rw [Nat.pow_succ] at *
    omega
  have size : t.slots.size/slotWords+1 = slotBudget bits := by
    rw [ready.2.1, Nat.mul_div_cancel _ (by decide)]
    rfl
  obtain ⟨u, post, run, fuel⟩ := slot_inserted t _ _ (savedHash t (slotTag src i.toUInt64))
    _ ready vacant (layout.2.2 _ free)
  rw [size] at run fuel
  refine ⟨u, ⟨post.1, Nat.le_trans post.2.1 (by rw [slotUse, ite_eq_right free]; omega), post.2.2⟩, ?_⟩
  intro base n k m hn hm
  have enough : slotBudget bits * collisionCost ≤ m+moveCall-slotEntryCost := by omega
  have out := fuel _ enough
  rw [Nat.sub_add_cancel (by omega)] at out
  have step := move_used base n k m _ _ src.slots t u go free post.2.2 (run base.slot n hn) out
  rw [next] at step
  exact step

theorem move_all (src : Tokens) (bits : Nat) (layout : SlotLayout src bits)
    (small : bits+1 < 63) (remaining i : Nat) (index : i+remaining = 2^bits)
    (t : Tokens) (ready : SlotLayout t (bits+1)) (used : slotUse t (2^(bits+1)) ≤ slotUse src i) :
    ∃ u, Moved t u bits (slotUse src (2^bits)) ∧ ∀ (base : MoveBase) n k m,
      slotBudget bits ≤ n → remaining < k → moveBudget bits remaining ≤ m →
      moveAt base n k src t i = ((),u) ∧ moveFuel m src t i = some ((),u) := by
  induction remaining generalizing i t with
  | zero =>
    have stop := (move_index src bits i layout small (by omega)).1.mpr (by omega)
    refine ⟨t, ⟨ready, by rw [show i = 2^bits by omega] at used; exact used, rfl⟩, ?_⟩
    intro base n k m hn hk hm
    have fuel : moveCost ≤ m := by unfold moveBudget at hm; omega
    have result := move_done base n (k-1) (m-moveCost) _ _ src.slots t stop
    rw [Nat.sub_add_cancel hk, Nat.sub_add_cancel fuel] at result
    exact result
  | succ rem ih =>
    obtain ⟨u, update, run⟩ := move_one _ _ _ _ layout small (by omega : i < 2^bits) ready used
    obtain ⟨v, final, rest⟩ := ih (i+1) (by omega) u update.1 update.2.1
    refine ⟨v, ⟨final.1, final.2.1, ?_⟩, ?_⟩
    · exact final.2.2.trans (congrArg (fun x : Tokens => { x with slots := v.slots }) update.2.2)
    intro base n k m hn hk hm
    have lower : moveBudget bits rem ≤ m-moveCost := by
      unfold moveBudget moveCost at *
      omega
    have fuel : slotBudget bits * collisionCost + slotEntryCost ≤ m-moveCost := by
      unfold moveBudget at lower
      omega
    have step := run base n (k-1) (m-moveCost) hn fuel
    have stepCost : moveCost ≤ m := by
      unfold moveBudget moveCost at hm
      unfold moveCost
      omega
    rw [Nat.sub_add_cancel (by omega : 1 ≤ k), Nat.sub_add_cancel stepCost] at step
    rw [step.1, step.2]
    exact rest base n _ _ hn (by omega) lower

def emptyGrowth (src : Tokens) : Tokens :=
  { src with slots := Array.replicate (src.slots.size * slotWords) 0, slot_shift := src.slot_shift-1 }

def slotGrow (base : MoveBase) (n k : Nat) := openGrow (moveLoop base n k)

theorem grow_entry (base : MoveBase) (n k m : Nat) (src : Tokens)
    (fits : src.slots.size * slotWords < 2^64) :
    slotGrow base n k src = moveAt base n k src (emptyGrowth src) 0 ∧
    «slots_grow$fuel» (m := Option) (m+slotEntryCost) src = moveFuel m src (emptyGrowth src) 0 := by
  have len : (shl src.slots.size.toUInt64 1).toNat = src.slots.size * slotWords := by
    have limit : src.slots.size < 2^63 := by unfold slotWords at fits; omega
    exact offset_inside _ limit
  have empty (xs : Array UInt64) : Array.append #[] xs = xs := Array.empty_append
  simp only [slotGrow, openGrow, moveAt, emptyGrowth, slotEntryCost, «slots_grow$fuel»,
    «$block_slots_grow_0$fuel», Id.run, pure, len, Array.emptyWithCapacity_eq, Array.size_empty,
    Nat.sub_zero, Array.extract_empty, empty, moveFuel]
  exact ⟨rfl,rfl⟩

theorem zero_slots (t : Tokens) (bits : Nat) (small : bits < 63)
    (clear : t.slots = Array.replicate (2^bits * slotWords) 0) :
    SlotLayout t bits ∧ slotUse t (2^bits) = 0 := by
  have empty (i : UInt64) : slotTag t i = 0 := by
    simp only [slotTag, slot_word, clear, Array.getElem?_replicate]
    split <;> rfl
  refine ⟨⟨small, ?_, fun i occupied => False.elim (occupied (empty i))⟩, ?_⟩
  · rw [clear, Array.size_replicate]
  · suffices unused : ∀ n, slotUse t n = 0 from unused _
    intro n
    induction n with
    | zero => rfl
    | succ n ih => rw [slotUse, ih, empty, ite_eq_left rfl, Nat.zero_add]

theorem empty_slots_valid (src : Tokens) (bits : Nat) (layout : SlotLayout src bits)
    (small : bits+1 < 63) :
    SlotLayout (emptyGrowth src) (bits+1) ∧ slotUse (emptyGrowth src) (2^(bits+1)) = 0 := by
  apply zero_slots _ _ small
  simp only [emptyGrowth, layout.2.1, Nat.pow_succ, slotWords]

theorem slots_grown (src : Tokens) (bits : Nat) (layout : SlotLayout src bits)
    (small : bits+1 < 63) :
    ∃ u, Moved (emptyGrowth src) u bits (slotUse src (2^bits)) ∧ SlotRoom u ∧
      (∀ base n k, slotBudget bits ≤ n → 2^bits < k → slotGrow base n k src = ((),u)) ∧
      ∀ m, moveBudget bits (2^bits) ≤ m →
        «slots_grow$fuel» (m := Option) (m+slotEntryCost) src = some ((),u) := by
  have fit : src.slots.size * slotWords < 2^64 := by
    have bound := Nat.pow_le_pow_right (n := 2) (by decide) (show bits ≤ 61 by omega)
    rw [layout.2.1]
    unfold slotWords
    omega
  obtain ⟨ready, used⟩ := empty_slots_valid src bits layout small
  obtain ⟨u, moved, finish⟩ := move_all src bits layout small (2^bits) 0 (by omega)
    (emptyGrowth src) ready (Nat.le_of_eq used)
  have room : slotUse u (2^(bits+1)) < 2^(bits+1) := by
    have := Nat.le_trans moved.2.1 (use_capacity src _)
    rw [Nat.pow_succ] at *
    have := Nat.two_pow_pos bits
    omega
  refine ⟨u, moved, layout_room _ _ moved.1 room, ?_, ?_⟩
  · intro base n k hn hk
    rw [(grow_entry base n k 0 src fit).1]
    exact (finish base n k _ hn hk (Nat.le_refl _)).1
  · intro m hm
    let base : MoveBase := ⟨fun _ _ t _ _ => ((),t),fun _ _ _ t => ((),t)⟩
    rw [(grow_entry base (slotBudget bits) (2^bits+1) m src fit).2]
    exact (finish base _ (2^bits+1) m (Nat.le_refl _) (by omega) hm).2

/-- The insertion threshold keeps at least half the slots free between tokens. -/
def SlotReady (t : Tokens) (bits : Nat) : Prop :=
  SlotLayout t bits ∧ slotUse t (2^bits) ≤ t.sym_start.size ∧ t.sym_start.size*2 ≤ 2^bits

theorem ready_room (t : Tokens) (bits : Nat) (ready : SlotReady t bits) : SlotRoom t := by
  obtain ⟨layout, bound, space⟩ := ready
  have := Nat.two_pow_pos bits
  exact layout_room _ _ layout (by omega)

def staged (t : Tokens) (p stop h : UInt64) :=
  { t with sym_start := t.sym_start.push (narrow p), sym_end := t.sym_end.push (narrow stop),
           sym_hash := t.sym_hash.push h }

theorem staged_layout (t : Tokens) (bits : Nat) (p stop h : UInt64) (ready : SlotReady t bits) :
    SlotLayout (staged t p stop h) bits ∧
    slotUse (staged t p stop h) (2^bits) ≤ t.sym_start.size := by
  refine ⟨⟨ready.1.1, ready.1.2.1, ?_⟩, ?_⟩
  · intro i
    exact ready.1.2.2 i
  · suffices same : ∀ n, slotUse (staged t p stop h) n = slotUse t n from (same _).symm ▸ ready.2.1
    intro n
    induction n with
    | zero => rfl
    | succ n ih => rw [slotUse, slotUse, ih]; rfl

theorem load_threshold (t : Tokens) (bits : Nat) (layout : SlotLayout t bits)
    (small : bits+1 < 63) (used : t.sym_start.size*2 ≤ 2^bits+2) :
    fullSlots t ↔ 2^bits < t.sym_start.size * 2 := by
  have cap := Nat.pow_le_pow_right (n := 2) (by decide) (show bits ≤ 61 by omega)
  have size := layout.2.1
  unfold slotWords at size
  have shift : shl t.sym_start.size.toUInt64 loadShift = t.sym_start.size.toUInt64 <<< 2 := rfl
  rw [fullSlots, shift, gt_iff_lt, UInt64.lt_iff_toNat_lt, UInt64.toNat_shiftLeft,
    show t.sym_start.size.toUInt64.toNat = t.sym_start.size by exact Nat.mod_eq_of_lt (by omega),
    show t.slots.size.toUInt64.toNat = t.slots.size by exact Nat.mod_eq_of_lt (by omega),
    Nat.shiftLeft_eq]
  change t.slots.size < t.sym_start.size * 4 % 2^64 ↔ _
  omega

theorem fresh_ready (t : Tokens) (bits : Nat) (p stop h i tag w : UInt64)
    (ready : SlotReady t bits) (small : bits+1 < 63)
    (context : SlotContext tag w) :
    let a := freshTable t p stop h (slotOffset i) tag w
    ∃ u, (SlotReady u bits ∨ SlotReady u (bits+1)) ∧ SlotRoom u ∧
      u.sym_start = t.sym_start.push (narrow p) ∧
      growthFields a u = u ∧
      (∀ base n k, slotBudget bits ≤ n → 2^bits < k →
        (if fullSlots a then growthFields a (slotGrow base n k a).2 else a) = u) ∧
      ∀ m, moveBudget bits (2^bits) ≤ m →
        (if fullSlots a then «slots_grow$fuel» (m := Option) (m+slotEntryCost) a
          else some ((),a)) = some ((),u) := by
  intro a
  obtain ⟨layout, used⟩ := staged_layout _ _ p stop h ready
  obtain ⟨after, count, _⟩ := pair_update _ i _ _ bits layout context
  have saved : a.sym_start = t.sym_start.push (narrow p) := rfl
  have total : a.sym_start.size = t.sym_start.size+1 := by rw [saved, Array.size_push]
  have bound : slotUse a (2^bits) ≤ a.sym_start.size :=
    Nat.le_trans count (by omega)
  have space := ready.2.2
  have test := load_threshold a bits after small (by omega)
  by_cases full : fullSlots a
  · obtain ⟨u, post, room, run, fuel⟩ := slots_grown a bits after small
    have copied : u.sym_start = a.sym_start := by
      rw [post.2.2]
      rfl
    have lower : slotUse u (2^(bits+1)) ≤ u.sym_start.size := by
      rw [copied]
      exact Nat.le_trans post.2.1 bound
    have frame : growthFields a u = u := by
      rw [post.2.2]
      rfl
    refine ⟨u, Or.inr ⟨post.1, lower, ?_⟩, room, copied.trans saved, frame, ?_, ?_⟩
    · have := Nat.two_pow_pos bits
      rw [copied, Nat.pow_succ]
      omega
    · intro base n k hn hk
      rw [ite_eq_left full, run base n k hn hk]
      exact frame
    · intro m hm
      rw [ite_eq_left full, fuel m hm]
  · have post : SlotReady a bits := ⟨after, bound, Nat.le_of_not_gt (mt test.mpr full)⟩
    exact ⟨a, Or.inl post, ready_room a bits post, saved, rfl, fun _ _ _ _ _ => ite_eq_right full,
      fun _ _ => ite_eq_right full⟩

theorem fresh_stable (cmp : WordCompare) (t : Tokens) (bits : Nat) (b : Array UInt8)
    (p stop h i w : UInt64) (ready : SlotReady t bits) (small : bits+1 < 63)
    (fits : (freshID t).toNat < 2^32) :
    let code := openLower cmp b p (stop-p) w
    let tag := freshTag (freshID t) h (stop-p) code
    ∃ u, (SlotReady u bits ∨ SlotReady u (bits+1)) ∧ SlotRoom u ∧
      u.sym_start = t.sym_start.push (narrow p) ∧
      (∀ base n k, slotBudget bits ≤ n → 2^bits < k →
        openFresh (openLower cmp) (openUpper cmp) (slotGrow base n k) t b p stop k_lower w h (slotOffset i) = (tag,u)) ∧
      ∀ m, moveBudget bits (2^bits) ≤ m →
        «lower_word$fuel» (m := Option) (m+slotEntryCost) b p (stop-p) w = some code →
        «intern_new$fuel» (m := Option) (m+slotEntryCost+1) t b p stop k_lower w h (slotOffset i) =
          some (tag,u) := by
  intro code tag
  obtain ⟨u, layout, room, starts, frame, run, fuel⟩ :=
    fresh_ready t bits p stop h i tag w ready small (fresh_context cmp b p _ _ _ _ fits)
  refine ⟨u, layout, room, starts, ?_, ?_⟩
  · intro base n k hn hk
    rw [fresh_call, run base n k hn hk]
  · intro m hm lower
    rw [fresh_fuel _ _ _ _ _ _ _ _ _ lower]
    have result := fuel m hm
    by_cases full : fullSlots (freshTable t p stop h (slotOffset i) tag w)
    · rw [ite_eq_left full] at result
      rw [ite_eq_left full, result]
      exact congrArg (fun v => some (tag,v)) frame
    · rw [ite_eq_right full] at result
      rw [ite_eq_right full]
      exact congrArg (fun value : Option (Unit × Tokens) => value.map (fun pair => (tag,pair.2))) result

def SlotSuccessor (t u : Tokens) (bits : Nat) : Prop :=
  (SlotReady u bits ∨ SlotReady u (bits+1)) ∧ SlotRoom u ∧
    t.sym_start.size ≤ u.sym_start.size ∧ u.sym_start.size ≤ t.sym_start.size+1

def withGrowth (r : SymbolCalls) (base : MoveBase) (n k : Nat) : SymbolCalls :=
  { r with grow := slotGrow base n k }

theorem probe_walk (t : Tokens) (room : SlotRoom t) (fuel : Nat)
    (enough : t.slots.size/slotWords ≤ fuel) (home : UInt64) (post : Nat → UInt64 → Prop)
    (step : ∀ m pos, (slotTag t pos ≠ 0 → post m ((pos+1) &&& slotMask t)) →
      post (m+1) pos) : post (fuel+1) home := by
  apply step fuel home
  intro _
  obtain ⟨last, inside, free⟩ := symbol_free t room (home+1)
  suffices walk : ∀ i m, i ≤ last → last < i+m →
      post m (visit (slotMask t) (home+1) i) from
    walk 0 fuel (by omega) (by unfold slotWords at enough; omega)
  intro i m
  induction m generalizing i with
  | zero => intro a b; omega
  | succ m ih =>
    intro a b
    apply step
    intro occupied
    have ne : i ≠ last := by
      intro eq
      subst i
      exact occupied free
    exact ih (i+1) (by omega) (by omega)

theorem symbol_preserves (r : SymbolCalls) (t : Tokens) (bits : Nat)
    (b : Array UInt8) (p stop w : UInt64) (kind : UInt8)
    (ready : SlotReady t bits) (fuel : Nat) (enough : t.slots.size/slotWords ≤ fuel)
    (post : Tokens → Prop) (reuse : post t)
    (fresh : ∀ h pos, post (openFresh (openLower r.cmp) (openUpper r.cmp) r.grow t b p stop kind w h (slotOffset pos)).2) :
    post (symbolIntern r (fuel+1) t b p stop kind w).2 := by
  let h := symbolHash r b p stop w
  let key := tag_key h (stop-p)
  let mask := slotMask t
  let home := slotHome t h
  let result := fun m pos =>
    (symbolProbe r m h key mask pos (stop-p) b stop kind p t w).2
  have step (m : Nat) (pos : UInt64)
      (again : slotTag t pos ≠ 0 → post (result m ((pos+1) &&& mask))) :
      post (result (m+1) pos) := by
    have split := symbol_step r m t b p stop h w key mask pos (stop-p) kind
    unfold result
    by_cases empty : slotTag t pos = 0
    · rw [split.1 empty]
      exact fresh h pos
    by_cases hit : SlotMatch r t b key pos p (stop-p) w
    · rw [split.2.1 empty hit]
      exact reuse
    rw [split.2.2 empty hit]
    exact again empty
  rw [symbol_probe]
  exact probe_walk t (ready_room _ _ ready) fuel enough home (fun m i => post (result m i)) step

theorem symbol_stable (r : SymbolCalls) (base : MoveBase) (t : Tokens) (bits : Nat)
    (b : Array UInt8) (p stop w : UInt64)
    (ready : SlotReady t bits) (small : bits+1 < 63) (fits : (freshID t).toNat < 2^32)
    (n k fuel : Nat) (hn : slotBudget bits ≤ n) (hk : 2^bits < k)
    (enough : t.slots.size/slotWords ≤ fuel) :
    SlotSuccessor t (symbolIntern (withGrowth r base n k) (fuel+1) t b p stop k_lower w).2 bits := by
  apply symbol_preserves _ t bits b p stop w k_lower ready fuel enough
    (fun u => SlotSuccessor t u bits)
  · exact ⟨Or.inl ready, ready_room _ _ ready, Nat.le_refl _, Nat.le_succ _⟩
  intro h pos
  obtain ⟨u, post, room, starts, write, _⟩ := fresh_stable r.cmp t bits b p stop h pos w ready small fits
  change SlotSuccessor t
    (openFresh (openLower r.cmp) (openUpper r.cmp) (slotGrow base n k) t b p stop k_lower w h (slotOffset pos)).2 bits
  rw [write base n k hn hk]
  change SlotSuccessor t u bits
  have size := congrArg Array.size starts
  rw [Array.size_push] at size
  exact ⟨post, room, by omega, by omega⟩

def fragmentThreshold : UInt64 := 1024
def fragmentBits : Nat := 5
def sourceBits : Nat := 8

def initialBits (len : UInt64) := if len < fragmentThreshold then fragmentBits else sourceBits

theorem initial_slots (len : UInt64) :
    SlotReady (tokens_new len) (initialBits len) ∧ SlotRoom (tokens_new len) := by
  have bits : initialBits len < 63 := by
    unfold initialBits
    split <;> decide
  have start : (tokens_new len).slots = Array.replicate (2^(initialBits len)*slotWords) 0 ∧
      (tokens_new len).sym_start.size = 0 := by
    have empty (xs : Array UInt64) : Array.append #[] xs = xs := Array.empty_append
    simp only [initialBits, fragmentThreshold, tokens_new, «$block_tokens_new_0», «$block_tokens_new_1»,
      «$block_tokens_new_2», «$block_tokens_new_3», «$block_tokens_new_4», «$block_tokens_new_5»,
      «$block_tokens_new_6», Id.run, pure, decide_eq_true_eq, Array.emptyWithCapacity_eq,
      Array.size_empty, Array.extract_empty, empty, Nat.sub_zero]
    by_cases short : len < fragmentThreshold <;> unfold fragmentThreshold at short <;>
      simp only [short, ite_true, ite_false] <;> exact ⟨rfl,rfl⟩
  obtain ⟨layout, used⟩ := zero_slots _ _ bits start.1
  have ready : SlotReady (tokens_new len) (initialBits len) :=
    ⟨layout, by omega, by rw [start.2, Nat.zero_mul]; exact Nat.zero_le _⟩
  exact ⟨ready, ready_room _ _ ready⟩

theorem same_slots (t u : Tokens) (bits : Nat) (ready : SlotReady t bits)
    (slots : u.slots = t.slots) (size : u.sym_start.size = t.sym_start.size) :
    SlotReady u bits := by
  have agree (i : UInt64) : slotTag u i = slotTag t i := by rw [slotTag,slotTag,slots]
  have use (n : Nat) : slotUse u n = slotUse t n := by
    induction n with
    | zero => rfl
    | succ n ih => rw [slotUse, slotUse, ih, agree]
  refine ⟨⟨ready.1.1, by rw [slots, ready.1.2.1], ?_⟩, ?_, ?_⟩
  · intro i
    rw [agree, slotPrefix, slots]
    exact ready.1.2.2 i
  · rw [use, size]
    exact ready.2.1
  · rw [size]
    exact ready.2.2

theorem stored_slots (t u : Tokens) (tag : UInt32) (bits : Nat)
    (post : SlotSuccessor t u bits) :
    SlotSuccessor t (storeSymbol t (tag,u)) bits := by
  obtain ⟨ready, _, lo, hi⟩ := post
  rcases ready with h | h
  · have after := same_slots _ (storeSymbol t (tag,u)) _ h rfl rfl
    exact ⟨Or.inl after, ready_room _ _ after, lo, hi⟩
  · have after := same_slots _ (storeSymbol t (tag,u)) _ h rfl rfl
    exact ⟨Or.inr after, ready_room _ _ after, lo, hi⟩

def stableIntern (r : SymbolCalls) (base : MoveBase) (bits : Nat) :=
  symbolIntern (withGrowth r base (slotBudget bits) (2^bits+1)) (2^bits+1)

theorem lower_stable (r : LexerRun) (reader : SymbolReader) (calls : SymbolCalls)
    (base : MoveBase) (t u : Tokens) (bits : Nat) (p stop d word : UInt64)
    (classify : r.classify = true) (space : t.kind.size.toUInt64 < r.maxTok)
    (ready : SlotReady t bits) (small : bits+1 < 63) (fits : (freshID t).toNat < 2^32)
    (write : attempt (symbolsRun r reader (stableIntern calls base bits)) t p d word
      (k_lower, stop) = Sum.inr ((u, stop), d)) :
    SlotSuccessor t u bits := by
  let a := (push_token t k_lower p).2
  have post (s w : UInt64) :
      SlotSuccessor t (stableIntern calls base bits a r.src s stop k_lower w).2 bits := by
    have enough : a.slots.size / slotWords ≤ 2^bits := by
      change t.slots.size / slotWords ≤ _
      rw [ready.1.2.1, Nat.mul_div_cancel _ (by decide)]
      exact Nat.le_refl _
    have start := same_slots t a _ ready rfl rfl
    exact symbol_stable calls base a bits _ _ _ _ start small fits _ _ _ (Nat.le_refl _)
      (Nat.lt_succ_self _) enough
  rw [lower_write _ _ _ _ _ _ _ _ classify space, symbol_call] at write
  have eq := congrArg Prod.fst (congrArg Prod.fst (Sum.inr.inj write))
  dsimp only at eq
  rw [← eq]
  split
  · exact stored_slots _ _ _ _ (post _ _)
  · exact stored_slots _ _ _ _ (post _ _)

def tableBits (t : Tokens) := (t.slots.size/slotWords).log2

/-- Instantiate probe and growth depths from the current table, including after resizing. -/
def liveIntern (r : SymbolCalls) (base : MoveBase) : SymbolIntern :=
  fun t => stableIntern r base (tableBits t) t

theorem table_bits (t : Tokens) (bits : Nat) (ready : SlotReady t bits) : tableBits t = bits := by
  rw [tableBits, ready.1.2.1, Nat.mul_div_cancel _ (by decide), Nat.log2_two_pow]

theorem live_row (r : LexerRun) (reader : SymbolReader) (calls : SymbolCalls)
    (base : MoveBase) (t u : Tokens) (bits : Nat) (p stop d word : UInt64)
    (classify : r.classify = true) (space : t.kind.size.toUInt64 < r.maxTok)
    (ready : SlotReady t bits)
    (write : attempt (symbolsRun r reader (liveIntern calls base)) t p d word
      (k_lower, stop) = Sum.inr ((u, stop), d)) :
    attempt (symbolsRun r reader (stableIntern calls base bits)) t p d word
      (k_lower, stop) = Sum.inr ((u, stop), d) := by
  have sz : tableBits (push_token t k_lower p).2 = bits := table_bits t bits ready
  rw [lower_write _ _ _ _ _ _ _ _ classify space, symbol_call] at write ⊢
  simp only [escapedTag, plainTag, liveIntern, sz] at write
  exact write

open Vesper.GrammarNonMalleability.LL Vesper.GrammarNonMalleability.LL.Certificate

theorem stable_target (g : Grammar String String) (decisions : Decisions String String)
    (checked : Casts.checks g decisions) (op : Casts.Op)
    (r : LexerRun) (reader : SymbolReader) (calls : SymbolCalls) (base : MoveBase)
    (t : Tokens) (p stop d : UInt64) (classify : r.classify = true)
    (space : t.kind.size.toUInt64 < r.maxTok) (target : String)
    (spelling : NameSpan r.src p stop target)
    (plain : escapedName k_lower p stop (packed r.src p.toNat 8) = false)
    (valid : NoZeroPrefix target) (bits : Nat) (ready : SlotReady t bits)
    (small : bits+1 < 63) (fits : (freshID t).toNat < 2^32)
    (u : Tokens) (write : attempt (symbolsRun r reader (liveIntern calls base)) t p d
      (packed r.src p.toNat 8) (k_lower, stop) = Sum.inr ((u, stop), d))
    (q : P) (rest : Successful r.src r.profile r.classify r.maxTok r.maxDiag u stop q.t)
    (atSlot : (idx q 0).toNat = t.sym.size) :
    SlotSuccessor t u bits ∧ (CastDecision g decisions op q ↔ target ∈ Casts.targets) := by
  have row := live_row _ _ _ _ _ _ _ _ _ _ _ classify space ready write
  refine ⟨lower_stable _ _ _ _ _ _ _ _ _ _ _ classify space ready small fits row, ?_⟩
  have enough : t.slots.size/2 ≤ 2^bits := by
    rw [ready.1.2.1]
    exact Nat.le_of_eq (Nat.mul_div_cancel _ (by decide))
  exact source_target g decisions checked op r reader
    (withGrowth calls base (slotBudget bits) (2^bits+1)) (2^bits) t p stop d classify space
    target spelling plain valid fits ready.1.2.2 (ready_room t bits ready) enough u row q rest atSlot

end Lookup.Vesper.InternerProof
