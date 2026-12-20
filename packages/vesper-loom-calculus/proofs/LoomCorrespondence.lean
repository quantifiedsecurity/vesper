import LoomExtracted
import ReleaseContract

namespace Vesper.LoomCorrespondence

open LoomBlocks ReleaseContract

-- The live arguments at each loop header. A step runs one emitted region
-- up to the next header, or to the final return.
inductive PC where
  | entry (l : L)
  | init (i n nc : UInt64) (l : L)
  | pull (nc h : UInt64) (l : L)
  | edges (j stop nc h cb : UInt64) (l : L)
  | bits (c limit j stop pb : UInt64) (grew : Bool) (nc h cb p : UInt64) (l : L)
  | compare (l : L) (base start count : UInt64)
  | mark (i n nc base count : UInt64) (l : L) (start : UInt64)
  | collect (c nc base count : UInt64) (l : L) (start : UInt64)
  | clear (i n : UInt64) (l : L) (start : UInt64)

def execute : Nat → PC → Unit × L
  | 0, _ => default
  | f + 1, pc =>
    let init := fun i n nc l => execute f (.init i n nc l)
    let pull := fun nc h l => execute f (.pull nc h l)
    let edges := fun j stop nc h cb l => execute f (.edges j stop nc h cb l)
    let bits := fun c limit j stop pb grew nc h cb p l =>
      execute f (.bits c limit j stop pb grew nc h cb p l)
    let mark := fun i n nc base count l start => execute f (.mark i n nc base count l start)
    let collect := fun c nc base count l start => execute f (.collect c nc base count l start)
    let clear := fun i n l start => execute f (.clear i n l start)
    match pc with
    | .compare l base start count => openC mark l base start count
    | .mark i n nc base count l start => openC1 mark collect i n nc base count l start
    | .collect c nc base count l start => openC5 collect clear c nc base count l start
    | .clear i n l start => openC12 clear i n l start
    | .entry l => openW init l
    | .init i n nc l => openW1 init pull i n nc l
    | .pull nc h l => openW8 edges nc h l
    | .edges j stop nc h cb l => openW14 pull bits j stop nc h cb l
    | .bits c limit j stop pb grew nc h cb p l =>
      openW17 edges bits c limit j stop pb grew nc h cb p l

noncomputable def fuel (f : Nat) : PC → Option (Unit × L)
  | .entry l => «propagate$fuel» f l
  | .init i n nc l => «$block_propagate_1$fuel» f i n nc l
  | .pull nc h l => «$block_propagate_8$fuel» f nc h l
  | .edges j stop nc h cb l => «$block_propagate_14$fuel» f j stop nc h cb l
  | .bits c limit j stop pb grew nc h cb p l =>
    «$block_propagate_17$fuel» f c limit j stop pb grew nc h cb p l
  | .compare l base start count => «collect_excess$fuel» f l base start count
  | .mark i n nc base count l start => «$block_collect_excess_1$fuel» f i n nc base count l start
  | .collect c nc base count l start => «$block_collect_excess_5$fuel» f c nc base count l start
  | .clear i n l start => «$block_collect_excess_12$fuel» f i n l start

-- Each emitted region costs one open-block step and a path-dependent
-- number of ordinary fuel steps. Keep the two costs independent.
structure Step (a b : PC) : Prop where
  code : ∀ f, execute (f + 1) a = execute f b
  proof : ∃ cost, ∀ f, fuel (f + cost) a = fuel f b

structure Runs (a : PC) (out : L) : Prop where
  code : ∃ n, ∀ f, execute (f + n) a = ((), out)
  proof : ∃ n, ∀ f, fuel (f + n) a = some ((), out)

theorem Step.before {a b : PC} {out : L} (s : Step a b) (next : Runs b out) :
    Runs a out := by
  obtain ⟨n, code⟩ := next.code
  obtain ⟨m, proof⟩ := next.proof
  obtain ⟨k, shift⟩ := s.proof
  exact ⟨⟨n + 1, fun f => (s.code (f + n)).trans (code f)⟩,
    ⟨m + k, fun f => by rw [← Nat.add_assoc, shift, proof]⟩⟩

def enqueue (l : L) (p : UInt64) : L :=
  { l with queue := l.queue.push p, queued := (setb l.queued p true).2 }

def seed (l : L) (p : UInt64) : L :=
  if sbool l.hasn p then enqueue l p else l

def takeChild (l : L) (q : UInt64) : L :=
  { l with queued := (setb l.queued q false).2 }

def install (l : L) (pb c : UInt64) : L :=
  { l with rrow := (setb l.rrow (add pb c) true).2 }

abbrev entryCost : Nat := 2
abbrev initCost : Nat := 5
abbrev startCost : Nat := 2
abbrev popCost : Nat := 3
abbrev doneCost : Nat := 3
abbrev edgeCost : Nat := 2
abbrev backCost : Nat := 2
abbrev bitCost : Nat := 5
abbrev nextCost : Nat := 7

theorem enter (l : L) : Step (.entry l) (.init 0 l.np l.nc { l with queue := #[] }) := by
  refine ⟨fun _ => rfl, entryCost, fun f => ?_⟩
  simp only [fuel, «propagate$fuel», «$block_propagate_0$fuel»]
  rfl

theorem seed_step (i n nc : UInt64) (l : L) (go : i < n) :
    Step (.init i n nc l) (.init (i + 1) n nc (seed l i)) := by
  refine ⟨fun f => ?_, initCost, fun f => ?_⟩
  · rw [execute]
    cases hit : sbool l.hasn i <;> simp only [openW1, decide_eq_true go, hit, seed, enqueue] <;> rfl
  · simp only [fuel, «$block_propagate_1$fuel», «$block_propagate_2$fuel»,
      «$block_propagate_4$fuel», «$block_propagate_5$fuel», «$block_propagate_6$fuel»,
      «$block_propagate_7$fuel», decide_eq_true go]
    cases hit : sbool l.hasn i <;> simp only [hit, seed, enqueue] <;> rfl

theorem seeded (n nc : UInt64) (l : L) : Step (.init n n nc l) (.pull nc 0 l) := by
  refine ⟨fun f => ?_, startCost, fun f => ?_⟩
  · rw [execute]
    simp only [openW1, decide_eq_false (UInt64.lt_irrefl n)]
    rfl
  · simp only [fuel, «$block_propagate_1$fuel», «$block_propagate_3$fuel», decide_eq_false (UInt64.lt_irrefl n)]
    rfl

theorem done (nc h : UInt64) (l : L) (stop : h ≥ l.queue.size.toUInt64) :
    Runs (.pull nc h l) l := by
  refine ⟨⟨1, fun f => ?_⟩, doneCost, fun f => ?_⟩
  · rw [execute]
    simp only [openW8, decide_eq_true stop]
    rfl
  · simp only [fuel, «$block_propagate_8$fuel», «$block_propagate_10$fuel», «$block_propagate_9$fuel», decide_eq_true stop]
    rfl

theorem pop (nc h : UInt64) (l : L) (q : UInt64) (child : sw l.queue h = q)
    (go : h < l.queue.size.toUInt64) :
    Step (.pull nc h l)
      (.edges (sw l.pstart q) (sw l.pstart (inc q)) nc (inc h) (mul q nc) (takeChild l q)) := by
  have go' := decide_eq_false (UInt64.not_le.mpr go)
  refine ⟨fun f => ?_, popCost, fun f => ?_⟩
  · rw [execute]
    simp only [openW8, go', child]
    rfl
  · simp only [fuel, «$block_propagate_8$fuel», «$block_propagate_11$fuel», «$block_propagate_12$fuel», go', child]
    rfl

theorem visit (j stop nc h cb : UInt64) (l : L) (p : UInt64) (parent : sw l.plist j = p)
    (go : j < stop) :
    Step (.edges j stop nc h cb l) (.bits 0 nc j stop (mul p nc) false nc h cb p l) := by
  refine ⟨fun f => ?_, edgeCost, fun f => ?_⟩
  · rw [execute]
    simp only [openW14, decide_eq_true go, parent]
    rfl
  · simp only [fuel, «$block_propagate_14$fuel», «$block_propagate_15$fuel», decide_eq_true go, parent]
    rfl

theorem visited (stop nc h cb : UInt64) (l : L) :
    Step (.edges stop stop nc h cb l) (.pull nc h l) := by
  refine ⟨fun f => ?_, backCost, fun f => ?_⟩
  · rw [execute]
    simp only [openW14, decide_eq_false (UInt64.lt_irrefl stop)]
    rfl
  · simp only [fuel, «$block_propagate_14$fuel», «$block_propagate_16$fuel», decide_eq_false (UInt64.lt_irrefl stop)]
    rfl

def needs (l : L) (cb pb c : UInt64) : Bool :=
  missing_capability (sbool l.rrow (add cb c)) (sbool l.rrow (add pb c))

theorem bit_step (c nc j stop pb h cb p : UInt64) (l : L) (grew : Bool) (go : c < nc) :
    Step (.bits c nc j stop pb grew nc h cb p l)
      (.bits (c + 1) nc j stop pb (needs l cb pb c || grew) nc h cb p
        (if needs l cb pb c then install l pb c else l)) := by
  refine ⟨fun f => ?_, bitCost, fun f => ?_⟩
  · rw [execute]
    cases hit : needs l cb pb c <;> unfold needs at hit <;>
      simp only [openW17, decide_eq_true go, hit] <;> rfl
  · cases hit : needs l cb pb c <;> unfold needs at hit <;>
      simp only [fuel, «$block_propagate_17$fuel», «$block_propagate_18$fuel», «$block_propagate_20$fuel»,
        «$block_propagate_21$fuel», «$block_propagate_22$fuel»,
        «$block_propagate_23$fuel», decide_eq_true go, hit] <;> rfl

def schedule (l : L) (p : UInt64) (grew : Bool) : L :=
  if grew && !sbool l.queued p then enqueue l p else l

theorem next_parent (nc j stop pb h cb p : UInt64) (l : L) (grew : Bool) :
    Step (.bits nc nc j stop pb grew nc h cb p l)
      (.edges (j + 1) stop nc h cb (schedule l p grew)) := by
  refine ⟨fun f => ?_, nextCost, fun f => ?_⟩
  · rw [execute]
    cases grew <;> cases hit : sbool l.queued p <;>
      simp only [openW17, decide_eq_false (UInt64.lt_irrefl nc), hit, schedule] <;> rfl
  · cases grew <;> cases hit : sbool l.queued p <;>
      simp only [fuel, «$block_propagate_17$fuel», «$block_propagate_19$fuel», «$block_propagate_24$fuel»,
        «$block_propagate_25$fuel», «$block_propagate_26$fuel», «$block_propagate_27$fuel»,
        «$block_propagate_28$fuel», «$block_propagate_29$fuel», «$block_propagate_30$fuel»,
        decide_eq_false (UInt64.lt_irrefl nc), hit, schedule] <;> rfl

section

abbrev Network := Graph UInt64 UInt64

def active (b : L) (p : UInt64) : Prop := p < b.np ∧ sbool b.hasn p = true

def addr (b : L) (p c : UInt64) : UInt64 := add (mul p b.nc) c

def row (b l : L) (p c : UInt64) : Prop :=
  active b p ∧ c < b.nc ∧ sbool l.rrow (addr b p c) = true

def first (b : L) (q : UInt64) := sw b.pstart q
def limit (b : L) (q : UInt64) := sw b.pstart (inc q)

def range (b : L) (q j : UInt64) : Prop := first b q ≤ j ∧ j < limit b q

-- No ordering or uniqueness requirement on parents, no acyclicity
-- premise and no assumption about the length of the resulting queue.
structure Input (g : Network) (b : L) : Prop where
  capacity : b.np.toNat + b.np.toNat * b.nc.toNat < UInt64.size
  rows : b.rrow.size = b.np.toNat * b.nc.toNat
  flags : b.queued.size = b.np.toNat
  clear : ∀ p, active b p → sbool b.queued p = false
  direct : ∀ p c, g.direct p c ↔ row b b p c
  starts : ∀ q, active b q → (inc q).toNat < b.pstart.size
  ordered : ∀ q, active b q → first b q ≤ limit b q
  endBound : ∀ q, active b q → (limit b q).toNat ≤ b.plist.size
  valid : ∀ q j, active b q → range b q j → active b (sw b.plist j)
  edge : ∀ p q, g.edge p q ↔ active b q ∧ ∃ j, range b q j ∧ sw b.plist j = p

variable {g : Network} {b l : L} {p q c i n : UInt64}

theorem successor (lt : i < n) : (i + 1).toNat = i.toNat + 1 := by
  rw [UInt64.toNat_add, UInt64.toNat_one, Nat.mod_eq_of_lt]
  exact Nat.lt_of_le_of_lt (UInt64.lt_iff_toNat_lt.mp lt) (UInt64.toNat_lt n)

theorem bit_read (s : Array Bool) (x : UInt64) :
    sbool s x = s[x.toNat]?.getD false := by
  simp [sbool]
  cases s[x.toNat]? <;> rfl

theorem word_read (s : Array UInt64) (x : UInt64) :
    sw s x = s[x.toNat]?.getD 0 := by
  simp [sw]
  cases s[x.toNat]? <;> rfl

theorem set_read (s : Array Bool) (x y : UInt64) (v : Bool) (ok : x.toNat < s.size) :
    sbool (setb s x v).2 y = if x = y then v else sbool s y := by
  rw [bit_read, bit_read]
  change (s.setIfInBounds x.toNat v)[y.toNat]?.getD false = _
  simp only [Array.getElem?_setIfInBounds, ite_eq_left ok, UInt64.toNat_inj]
  split <;> rfl

theorem set_size (s : Array Bool) (x : UInt64) (v : Bool) :
    (setb s x v).2.size = s.size :=
  Array.size_setIfInBounds

theorem set_grows (s : Array Bool) (x : UInt64) (ok : x.toNat < s.size) (off : sbool s x = false) :
    (setb s x true).2.count true = s.count true + 1 := by
  rw [bit_read, Array.getElem?_eq_getElem ok] at off
  change s[x.toNat] = false at off
  change (s.setIfInBounds x.toNat true).count true = _
  simp [Array.setIfInBounds, ok, Array.count_set, off]

theorem cell_bound (ap : active b p) (ac : c < b.nc) :
    p.toNat * b.nc.toNat + c.toNat < b.np.toNat * b.nc.toNat := by
  have bound := Nat.mul_le_mul_right b.nc.toNat (Nat.succ_le_of_lt (UInt64.lt_iff_toNat_lt.mp ap.1))
  rw [Nat.succ_mul] at bound
  exact Nat.lt_of_lt_of_le (Nat.add_lt_add_left (UInt64.lt_iff_toNat_lt.mp ac) _) bound

theorem address (ok : Input g b) (ap : active b p) (ac : c < b.nc) :
    (addr b p c).toNat = p.toNat * b.nc.toNat + c.toNat := by
  have cap := ok.capacity
  unfold UInt64.size at cap
  have fit := cell_bound ap ac
  change (p * b.nc + c).toNat = _
  rw [UInt64.toNat_add, UInt64.toNat_mul, Nat.mod_eq_of_lt (show p.toNat * b.nc.toNat < 2^64 by omega),
    Nat.mod_eq_of_lt (by omega)]

theorem distinct (ok : Input g b) {r d : UInt64}
    (ap : active b p) (ac : c < b.nc) (ar : active b r) (ad : d < b.nc)
    (eq : addr b p c = addr b r d) : p = r ∧ c = d := by
  have same := congrArg UInt64.toNat eq
  rw [address ok ap ac, address ok ar ad] at same
  have sep : ∀ x y z : UInt64, x < y → z < b.nc →
      x.toNat * b.nc.toNat + z.toNat < y.toNat * b.nc.toNat := by
    intro x y z xy zc
    have bound := Nat.mul_le_mul_right b.nc.toNat
      (Nat.succ_le_of_lt (UInt64.lt_iff_toNat_lt.mp xy))
    rw [Nat.succ_mul] at bound
    exact Nat.lt_of_lt_of_le (Nat.add_lt_add_left (UInt64.lt_iff_toNat_lt.mp zc) _) bound
  rcases Nat.lt_trichotomy p.toNat r.toNat with lt | eq | gt
  · have := sep p r c (UInt64.lt_iff_toNat_lt.mpr lt) ac
    omega
  · replace eq := UInt64.toNat_inj.mp eq
    subst r
    exact ⟨rfl, UInt64.toNat_inj.mp (Nat.add_left_cancel same)⟩
  · have := sep r p d (UInt64.lt_iff_toNat_lt.mpr gt) ad
    omega

end

section

-- One row union, including the flag passed to the queue update.
structure UnionAt (b before after : L) (p q i : UInt64) (grew : Bool) : Prop where
  frame : after = { before with rrow := after.rrow }
  size : after.rrow.size = before.rrow.size
  bits : ∀ r d, row b after r d ↔ row b before r d ∨
    (r = p ∧ d < i ∧ row b before q d)
  count : before.rrow.count true ≤ after.rrow.count true
  strict : grew = true → before.rrow.count true < after.rrow.count true
  changed : ∀ r d, row b after r d → ¬row b before r d → grew = true

variable {g : Network} {b l u : L} {p q i : UInt64} {grew : Bool}

theorem union_zero (b l : L) (p q : UInt64) : UnionAt b l l p q 0 false := by
  exact ⟨rfl, rfl, fun r d => by simp, Nat.le_refl _, by simp, fun _ _ h no => (no h).elim⟩

theorem missing (l : L) (x y c : UInt64) :
    needs l x y c = true ↔ sbool l.rrow (add x c) = true ∧ sbool l.rrow (add y c) = false := by
  unfold needs
  cases sbool l.rrow (add x c) <;> cases sbool l.rrow (add y c) <;> decide

theorem update_cell (ok : Input g b) (size : u.rrow.size = b.rrow.size)
    (ap : active b p) (lt : i < b.nc) (r d : UInt64) :
    row b (install u (mul p b.nc) i) r d ↔ row b u r d ∨ r = p ∧ d = i := by
  have h : (addr b p i).toNat < u.rrow.size := by
    rw [address ok ap lt, size, ok.rows]
    exact cell_bound ap lt
  change (active b r ∧ d < b.nc ∧ sbool (setb u.rrow (addr b p i) true).2 (addr b r d) = true) ↔ _
  rw [set_read _ _ _ _ h]
  constructor
  · rintro ⟨ar, ad, hit⟩
    split at hit
    · rename_i eq
      exact Or.inr (distinct ok ar ad ap lt eq.symm)
    · exact Or.inl ⟨ar, ad, hit⟩
  · rintro (⟨ar, ad, hit⟩ | ⟨rfl, rfl⟩)
    · exact ⟨ar, ad, by split <;> simp [hit]⟩
    · exact ⟨ap, lt, by simp⟩

theorem union_step (ok : Input g b) (size : l.rrow.size = b.rrow.size)
    (ap : active b p) (aq : active b q) (lt : i < b.nc)
    (prev : UnionAt b l u p q i grew) :
    let changeBit := needs u (mul q b.nc) (mul p b.nc) i
    UnionAt b l (if changeBit then install u (mul p b.nc) i else u) p q (i + 1)
      (changeBit || grew) := by
  have bound := successor lt
  have atI : ∀ r, row b u r i ↔ row b l r i := by
    intro r
    rw [prev.bits]
    simp
  dsimp only
  by_cases hit : needs u (mul q b.nc) (mul p b.nc) i = true
  · rw [ite_eq_left hit, hit, Bool.true_or]
    obtain ⟨sourceBit, off⟩ := (missing _ _ _ _).mp hit
    have source := (atI q).mp ⟨aq, lt, sourceBit⟩
    have h : (addr b p i).toNat < u.rrow.size := by
      rw [address ok ap lt, prev.size, size, ok.rows]
      exact cell_bound ap lt
    have more : l.rrow.count true < (install u (mul p b.nc) i).rrow.count true := by
      change _ < (setb u.rrow (addr b p i) true).2.count true
      rw [set_grows _ _ h off]
      exact Nat.lt_succ_of_le prev.count
    refine ⟨?_, (set_size _ _ _).trans prev.size, ?_, Nat.le_of_lt more,
      fun _ => more, fun _ _ _ _ => rfl⟩
    · rw [prev.frame]
      rfl
    · intro r d
      rw [update_cell ok (prev.size.trans size) ap lt, prev.bits]
      have cut : d < i + 1 ↔ d < i ∨ d = i := by
        simp only [UInt64.lt_iff_toNat_lt, bound, ← UInt64.toNat_inj]
        omega
      rw [cut]
      constructor
      · rintro ((h | ⟨eq, earlier, used⟩) | ⟨eq, rfl⟩)
        · exact Or.inl h
        · exact Or.inr ⟨eq, Or.inl earlier, used⟩
        · exact Or.inr ⟨eq, Or.inr rfl, source⟩
      · rintro (h | ⟨eq, (earlier | same), used⟩)
        · exact Or.inl (Or.inl h)
        · exact Or.inl (Or.inr ⟨eq, earlier, used⟩)
        · exact Or.inr ⟨eq, same⟩
  · rw [ite_eq_right hit, Bool.eq_false_iff.mpr hit, Bool.false_or]
    refine ⟨prev.frame, prev.size, ?_, prev.count, prev.strict, prev.changed⟩
    intro r d
    constructor
    · intro h
      rcases (prev.bits _ _).mp h with h | ⟨eq, earlier, used⟩
      · exact Or.inl h
      · exact Or.inr ⟨eq, by rw [UInt64.lt_iff_toNat_lt] at earlier ⊢; omega, used⟩
    · rintro (h | ⟨rfl, earlier, used⟩)
      · exact (prev.bits _ _).mpr (Or.inl h)
      by_cases eq : d = i
      · subst d
        refine ⟨ap, lt, ?_⟩
        apply Classical.byContradiction
        intro off
        exact hit ((missing _ _ _ _).mpr ⟨((atI q).mpr used).2.2, Bool.eq_false_iff.mpr off⟩)
      · exact (prev.bits _ _).mpr (Or.inr ⟨rfl, by
          rw [UInt64.lt_iff_toNat_lt] at earlier ⊢
          rw [← UInt64.toNat_inj] at eq
          omega, used⟩)

theorem union_run (ok : Input g b) (size : l.rrow.size = b.rrow.size)
    (ap : active b p) (aq : active b q) (j stop h : UInt64)
    (left : Nat) (endAt : i.toNat + left = b.nc.toNat)
    (prev : UnionAt b l u p q i grew) :
    ∃ v flag, UnionAt b l v p q b.nc flag ∧ ∀ out,
      Runs (.edges (j + 1) stop b.nc h (mul q b.nc) (schedule v p flag)) out →
      Runs (.bits i b.nc j stop (mul p b.nc) grew b.nc h (mul q b.nc) p u) out := by
  induction left generalizing i u grew with
  | zero =>
    have eq := UInt64.toNat_inj.mp endAt
    subst i
    exact ⟨u, grew, prev, fun _ => (next_parent _ _ _ _ _ _ _ _ _).before⟩
  | succ left ih =>
    have lt : i < b.nc := UInt64.lt_iff_toNat_lt.mpr (by omega)
    have less : (i + 1).toNat + left = b.nc.toNat := by rw [successor lt]; omega
    obtain ⟨v, flag, result, run⟩ := ih less (union_step ok size ap aq lt prev)
    exact ⟨v, flag, result, fun out next =>
      (bit_step _ _ _ _ _ _ _ _ _ _ lt).before (run out next)⟩

end

section

-- Each queued flag implies a matching unprocessed entry. The converse
-- is unnecessary. This one-sided invariant tolerates duplicate work.
def pending (l : L) (h p : UInt64) : Prop :=
  ∃ k, h.toNat ≤ k ∧ l.queue[k]? = some p

def budget (b : L) := b.np.toNat + b.np.toNat * b.nc.toNat

-- Seeding and propagation can only change flags, the queue and rows.
def fixed (l : L) : L := { l with rrow := #[], queue := #[], queued := #[] }

structure Good (g : Network) (b l : L) (h : UInt64) : Prop where
  metadata : fixed l = fixed b
  rows : l.rrow.size = b.rrow.size
  flags : l.queued.size = b.queued.size
  bound : h.toNat ≤ l.queue.size
  charged : l.queue.size ≤ b.np.toNat + l.rrow.count true
  items : ∀ (k : Nat) r, l.queue[k]? = some r → active b r
  marked : ∀ r, active b r → sbool l.queued r = true → pending l h r
  direct : ∀ r d, g.direct r d → row b l r d
  sound : ∀ r d, row b l r d → Uses g r d

def Debt (g : Network) (b l : L) (h : UInt64) (unseen : UInt64 → UInt64 → Prop) : Prop :=
  ∀ r s d, g.edge r s → row b l s d → ¬row b l r d → pending l h s ∨ unseen r s

def Left (b : L) (q i r s : UInt64) : Prop :=
  s = q ∧ ∃ j, i ≤ j ∧ j < limit b q ∧ sw b.plist j = r

def quiet (_ _ : UInt64) : Prop := False

variable {g : Network} {b l u : L} {h p q i : UInt64} {flag : Bool}

theorem Good.length (inv : Good g b l h) (ok : Input g b) : l.queue.size ≤ budget b := by
  have count : l.rrow.count true ≤ l.rrow.size := Array.count_le_size
  rw [inv.rows, ok.rows] at count
  exact Nat.le_trans inv.charged (Nat.add_le_add_left count _)

theorem pending_push {l : L} (r p h : UInt64) :
    pending l h r → pending (enqueue l p) h r := by
  rintro ⟨k, after, hit⟩
  have lt := (Array.getElem?_eq_some_iff.mp hit).choose
  exact ⟨k, after, by simp [enqueue, Array.getElem?_push, Nat.ne_of_lt lt, hit]⟩

theorem fresh_push (l : L) (p h : UInt64) (bound : h.toNat ≤ l.queue.size) :
    pending (enqueue l p) h p := by
  exact ⟨l.queue.size, bound, by simp [enqueue]⟩

theorem items_push (l b : L) (p : UInt64) (ap : active b p)
    (items : ∀ (k : Nat) r, l.queue[k]? = some r → active b r) :
    ∀ (k : Nat) r, (enqueue l p).queue[k]? = some r → active b r := by
  intro k r hit
  simp only [enqueue, Array.getElem?_push] at hit
  split at hit
  · cases hit
    exact ap
  · exact items k r hit

theorem pop_good (ok : Input g b) (inv : Good g b l h)
    (hit : l.queue[h.toNat]? = some q) :
    Good g b (takeChild l q) (inc h) ∧
    ∀ r, pending l h r → pending (takeChild l q) (inc h) r ∨ r = q := by
  have lt := (Array.getElem?_eq_some_iff.mp hit).choose
  have aq := inv.items _ _ hit
  have fit : q.toNat < l.queued.size := by
    rw [inv.flags, ok.flags]
    exact UInt64.lt_iff_toNat_lt.mp aq.1
  have step : (inc h).toNat = h.toNat + 1 := by
    change (h + 1).toNat = _
    rw [UInt64.toNat_add, UInt64.toNat_one, Nat.mod_eq_of_lt]
    exact Nat.lt_of_le_of_lt (Nat.le_trans lt (inv.length ok)) ok.capacity
  have rest : ∀ r, pending l h r → pending (takeChild l q) (inc h) r ∨ r = q := by
    rintro r ⟨k, after, mem⟩
    by_cases eq : k = h.toNat
    · subst k
      exact Or.inr (Option.some.inj (mem.symm.trans hit))
    · exact Or.inl ⟨k, by omega, mem⟩
  refine ⟨⟨inv.metadata, inv.rows, (set_size _ _ _).trans inv.flags,
    by rw [step]; exact lt, inv.charged, inv.items, ?_, inv.direct, inv.sound⟩, rest⟩
  intro r ar flag
  simp only [takeChild, set_read _ _ _ _ fit] at flag
  split at flag
  · contradiction
  · rename_i ne
    exact (rest r (inv.marked r ar flag)).resolve_right (Ne.symm ne)

theorem pop_debt (ok : Input g b) (inv : Good g b l h) (debt : Debt g b l h quiet)
    (hit : l.queue[h.toNat]? = some q) :
    Debt g b (takeChild l q) (inc h) (Left b q (first b q)) := by
  intro r s d edge used missing
  have owed := (debt r s d edge used missing).resolve_right id
  rcases (pop_good ok inv hit).2 s owed with pending | eq
  · exact Or.inl pending
  · subst s
    obtain ⟨j, range, found⟩ := ((ok.edge _ _).mp edge).2
    exact Or.inr ⟨rfl, j, range.1, range.2, found⟩

theorem schedule_bits (u b : L) (p r d : UInt64) (flag : Bool) :
    row b (schedule u p flag) r d ↔ row b u r d := by
  unfold schedule
  split <;> rfl

theorem preserved (union : UnionAt b l u p q b.nc flag) (r : UInt64)
    (pen : pending l h r) : pending (schedule u p flag) h r := by
  have same : pending u h r := by rw [union.frame]; exact pen
  unfold schedule
  split
  · exact pending_push _ _ _ same
  · exact same

theorem rescheduled (inv : Good g b l h) (union : UnionAt b l u p q b.nc flag)
    (r d : UInt64) (used : row b u r d) (old : ¬row b l r d) :
    pending (schedule u p flag) h r := by
  obtain ⟨eq, _, _⟩ := ((union.bits r d).mp used).resolve_left old
  subst r
  have changed := union.changed _ _ used old
  by_cases marked : sbool u.queued p = true
  · apply preserved union
    apply inv.marked _ used.1
    rw [union.frame] at marked
    exact marked
  · rw [schedule, changed, Bool.eq_false_iff.mpr marked]
    apply fresh_push
    rw [union.frame]
    exact inv.bound

theorem propagate_good (ok : Input g b) (inv : Good g b l h) (ap : active b p)
    (edge : g.edge p q) (union : UnionAt b l u p q b.nc flag) :
    Good g b (schedule u p flag) h := by
  have unchanged : fixed u = fixed b ∧ u.queue = l.queue ∧ u.queued = l.queued := by
    rw [union.frame]
    exact ⟨inv.metadata, rfl, rfl⟩
  obtain ⟨fixedEq, queue, flags⟩ := unchanged
  have upper := inv.charged
  have direct : ∀ r d, g.direct r d → row b (schedule u p flag) r d := by
    intro r d bit
    rw [schedule_bits, union.bits]
    exact Or.inl (inv.direct _ _ bit)
  have sound : ∀ r d, row b (schedule u p flag) r d → Uses g r d := by
    intro r d bit
    rw [schedule_bits, union.bits] at bit
    rcases bit with old | ⟨rfl, _, source⟩
    · exact inv.sound _ _ old
    · exact Uses.through edge (inv.sound _ _ source)
  have marked : ∀ r, active b r → sbool (schedule u p flag).queued r = true →
      pending (schedule u p flag) h r := by
    intro r ar on
    have fit : p.toNat < u.queued.size := by
      rw [flags, inv.flags, ok.flags]
      exact UInt64.lt_iff_toNat_lt.mp ap.1
    unfold schedule at on ⊢
    split at on
    · rename_i pushed
      rw [ite_eq_left pushed]
      simp only [enqueue, set_read _ _ _ _ fit] at on
      split at on
      · rename_i eq
        subst r
        exact fresh_push _ _ _ (queue.symm ▸ inv.bound)
      · apply pending_push
        rw [flags] at on
        unfold pending
        rw [queue]
        exact inv.marked _ ar on
    · rename_i notPushed
      rw [ite_eq_right notPushed]
      rw [flags] at on
      unfold pending
      rw [queue]
      exact inv.marked _ ar on
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_, marked, direct, sound⟩
  · unfold schedule
    split <;> exact fixedEq
  · unfold schedule
    split <;> exact union.size.trans inv.rows
  · unfold schedule
    split
    · exact (set_size _ _ _).trans ((congrArg Array.size flags).trans inv.flags)
    · exact (congrArg Array.size flags).trans inv.flags
  · unfold schedule
    split
    · simp only [enqueue, Array.size_push, queue]
      exact Nat.le_succ_of_le inv.bound
    · exact queue.symm ▸ inv.bound
  · unfold schedule
    split
    · rename_i pushed
      have more := union.strict (Bool.and_eq_true _ _ |>.mp pushed).1
      simp only [enqueue, Array.size_push, queue]
      omega
    · rw [queue]
      exact Nat.le_trans upper (Nat.add_le_add_left union.count _)
  · have items : ∀ (k : Nat) r, u.queue[k]? = some r → active b r := by
      rw [queue]
      exact inv.items
    unfold schedule
    split
    · exact items_push _ _ _ ap items
    · exact items

theorem propagate_debt (inv : Good g b l h) (debt : Debt g b l h (Left b q i))
    (lt : i < limit b q) (parent : sw b.plist i = p)
    (union : UnionAt b l u p q b.nc flag) :
    Debt g b (schedule u p flag) h (Left b q (i + 1)) := by
  intro r s d edge used missing
  rw [schedule_bits] at used
  rw [schedule_bits, union.bits] at missing
  by_cases old : row b l s d
  · rcases debt r s d edge old (fun yes => missing (Or.inl yes)) with pen | ⟨rfl, j, ge, before, eq⟩
    · exact Or.inl (preserved union _ pen)
    · by_cases same : j = i
      · subst j
        exact (missing (Or.inr ⟨eq.symm.trans parent, old.2.1, old⟩)).elim
      · refine Or.inr ⟨rfl, j, ?_, before, eq⟩
        rw [UInt64.le_iff_toNat_le, successor lt]
        rw [← UInt64.toNat_inj] at same
        rw [UInt64.le_iff_toNat_le] at ge
        omega
  · exact Or.inl (rescheduled inv union _ _ used old)

theorem parent_run (ok : Input g b) (aq : active b q) (inv : Good g b l h)
    (debt : Debt g b l h (Left b q i)) (beginAt : first b q ≤ i)
    (left : Nat) (endAt : i.toNat + left = (limit b q).toNat) :
    ∃ v, Good g b v h ∧ Debt g b v h quiet ∧ ∀ out,
      Runs (.pull b.nc h v) out →
      Runs (.edges i (limit b q) b.nc h (mul q b.nc) l) out := by
  induction left generalizing l i with
  | zero =>
    have eq := UInt64.toNat_inj.mp endAt
    subst i
    refine ⟨l, inv, ?_, fun _ => (visited _ _ _ _ _).before⟩
    intro r s d e bit missing
    rcases debt r s d e bit missing with pen | ⟨_, j, ge, lt, _⟩
    · exact Or.inl pen
    · exact (UInt64.not_le.mpr lt ge).elim
  | succ left ih =>
    have lt : i < limit b q := UInt64.lt_iff_toNat_lt.mpr (by omega)
    have ap := ok.valid q i aq ⟨beginAt, lt⟩
    have edge := (ok.edge (sw b.plist i) q).mpr ⟨aq, i, ⟨beginAt, lt⟩, rfl⟩
    obtain ⟨u, flag, union, bits⟩ := union_run ok inv.rows ap aq i (limit b q) h
      b.nc.toNat (by simp) (union_zero b l _ _)
    have beginNext : first b q ≤ i + 1 := by
      rw [UInt64.le_iff_toNat_le, successor lt]
      exact Nat.le_succ_of_le (UInt64.le_iff_toNat_le.mp beginAt)
    have endNext : (i + 1).toNat + left = (limit b q).toNat := by rw [successor lt]; omega
    obtain ⟨v, good, paid, run⟩ := ih (propagate_good ok inv ap edge union)
      (propagate_debt inv debt lt rfl union) beginNext endNext
    exact ⟨v, good, paid, fun out next =>
      (visit _ _ _ _ _ _ _ (by exact congrArg (fun x => sw x.plist i) inv.metadata) lt).before (bits out (run out next))⟩

end

section

variable {g : Network} {b l : L} {h p q i : UInt64}

theorem queue_length (ok : Input g b) (inv : Good g b l h) :
    l.queue.size.toUInt64.toNat = l.queue.size := by
  exact Nat.mod_eq_of_lt (Nat.lt_of_le_of_lt (inv.length ok) ok.capacity)

def Settled (g : Network) (b l : L) (h : UInt64) : Prop :=
  ∃ v, Runs (.pull b.nc h l) v ∧ Good g b v v.queue.size.toUInt64 ∧ Closed g (row b v)

theorem exhausted (ok : Input g b) (inv : Good g b l h) (debt : Debt g b l h quiet)
    (stop : h ≥ l.queue.size.toUInt64) : Settled g b l h := by
  have size := queue_length ok inv
  have atEnd := UInt64.le_iff_toNat_le.mp stop
  rw [size] at atEnd
  have eq : h = l.queue.size.toUInt64 := by
    rw [← UInt64.toNat_inj, size]
    exact Nat.le_antisymm inv.bound atEnd
  refine ⟨l, done _ _ _ stop, eq ▸ inv, inv.direct, ?_⟩
  intro r s d e bit
  apply Classical.byContradiction
  intro missing
  obtain ⟨k, after, hit⟩ := (debt _ _ _ e bit missing).resolve_right id
  have lt := (Array.getElem?_eq_some_iff.mp hit).choose
  omega

-- Each initial package accounts for at most one queue entry. Every
-- requeue is charged to at least one new bit. Thus the head can advance
-- at most np + np * nc times even around a dependency cycle.
theorem worklist (ok : Input g b) (inv : Good g b l h) (debt : Debt g b l h quiet)
    (left : Nat) (endAt : h.toNat + left = budget b) :
    Settled g b l h := by
  induction left generalizing l h with
  | zero =>
    apply exhausted ok inv debt
    apply UInt64.le_iff_toNat_le.mpr
    rw [queue_length ok inv]
    exact Nat.le_trans (inv.length ok) (Nat.le_of_eq endAt.symm)
  | succ left ih =>
    by_cases stop : h ≥ l.queue.size.toUInt64
    · exact exhausted ok inv debt stop
    have size := queue_length ok inv
    have go := UInt64.not_le.mp stop
    have head := UInt64.lt_iff_toNat_lt.mp go
    rw [size] at head
    have atHead := Array.getElem?_eq_getElem head
    have aq := inv.items _ _ atHead
    have hit : sw l.queue h = l.queue[h.toNat] := by rw [word_read, atHead]; rfl
    obtain ⟨u, stable, paid, resume⟩ := parent_run ok aq (pop_good ok inv atHead).1
      (pop_debt ok inv debt atHead) (UInt64.le_refl _) _
      (Nat.add_sub_of_le (UInt64.le_iff_toNat_le.mp (ok.ordered _ aq)))
    have step : (inc h).toNat = h.toNat + 1 := successor go
    obtain ⟨v, run, good, closed⟩ := ih stable paid (by omega)
    refine ⟨v, (pop _ _ _ _ hit go).before ?_, good, closed⟩
    rw [show l.pstart = b.pstart from by have eq := congrArg L.pstart inv.metadata; exact eq]
    exact resume v run

structure Initial (g : Network) (b l : L) (i : UInt64) : Prop where
  good : Good g b l 0
  size : l.queue.size ≤ i.toNat
  pendingBelow : ∀ r, active b r → r < i → pending l 0 r

theorem begin_queue (ok : Input g b) : Initial g b { b with queue := #[] } 0 := by
  refine ⟨⟨rfl, rfl, rfl, Nat.le_refl _, Nat.zero_le _, ?_, ?_, ?_, ?_⟩,
    Nat.le_refl _, ?_⟩
  · simp
  · intro r ar set
    simp [ok.clear _ ar] at set
  · exact fun r d => (ok.direct r d).mp
  · exact fun r d hit => Uses.localUse ((ok.direct r d).mpr hit)
  · simp

theorem extend_queue (ok : Input g b) (init : Initial g b l i) (go : i < b.np) :
    Initial g b (seed l i) (i + 1) := by
  have inv := init.good
  have step := successor go
  have bound := init.size
  have lt := UInt64.lt_iff_toNat_lt.mp go
  have fit : i.toNat < l.queued.size := by rw [inv.flags, ok.flags]; exact lt
  have below : ∀ r, r < i + 1 → r = i ∨ r < i := by
    intro r before
    simp only [UInt64.lt_iff_toNat_lt, step] at before
    rw [← UInt64.toNat_inj, UInt64.lt_iff_toNat_lt]
    omega
  rw [seed, show l.hasn = b.hasn from by have eq := congrArg L.hasn inv.metadata; exact eq]
  split
  · rename_i included
    have ai : active b i := ⟨go, included⟩
    refine ⟨⟨inv.metadata, inv.rows, (set_size _ _ _).trans inv.flags, Nat.zero_le _, ?_,
      items_push _ _ _ ai inv.items, ?_, inv.direct, inv.sound⟩, ?_, ?_⟩
    · simp only [enqueue, Array.size_push]
      omega
    · intro r ar flag
      simp only [enqueue, set_read _ _ _ _ fit] at flag
      split at flag
      · rename_i eq
        subst r
        exact fresh_push _ _ _ (Nat.zero_le _)
      · exact pending_push _ _ _ (inv.marked _ ar flag)
    · simp only [enqueue, Array.size_push, step]
      omega
    · intro r ar before
      rcases below r before with rfl | earlier
      · exact fresh_push _ _ _ (Nat.zero_le _)
      · exact pending_push _ _ _ (init.pendingBelow r ar earlier)
  · rename_i inactive
    refine ⟨inv, by omega, ?_⟩
    intro r ar before
    rcases below r before with rfl | earlier
    · exact (inactive ar.2).elim
    · exact init.pendingBelow r ar earlier

theorem init_run (ok : Input g b) (init : Initial g b l i)
    (left : Nat) (endAt : i.toNat + left = b.np.toNat) :
    ∃ v, Runs (.init i b.np b.nc l) v ∧ Good g b v v.queue.size.toUInt64 ∧ Closed g (row b v) := by
  induction left generalizing l i with
  | zero =>
    have eq := UInt64.toNat_inj.mp endAt
    subst i
    have debt : Debt g b l 0 quiet := by
      intro r s _ e _ _
      have activeChild := ((ok.edge r s).mp e).1
      exact Or.inl (init.pendingBelow _ activeChild activeChild.1)
    obtain ⟨v, run, good, closed⟩ := worklist ok init.good debt (budget b) (by simp)
    exact ⟨v, (seeded _ _ _).before run, good, closed⟩
  | succ left ih =>
    have lt := UInt64.lt_iff_toNat_lt.mpr (show i.toNat < b.np.toNat by omega)
    obtain ⟨v, run, good, closed⟩ := ih (extend_queue ok init lt) (by rw [successor lt]; omega)
    exact ⟨v, (seed_step _ _ _ _ lt).before run, good, closed⟩

-- Both emitted paths terminate, exhaust the queue and compute precisely
-- the inductive uses. No closed-row assumption is made.
theorem emitted_closure (ok : Input g b) :
    ∃ v, Runs (.entry b) v ∧ fixed v = fixed b ∧ v.queue.size ≤ budget b ∧
      ∀ r d, row b v r d ↔ Uses g r d := by
  obtain ⟨v, run, good, closed⟩ := init_run ok (begin_queue ok) b.np.toNat (by simp)
  exact ⟨v, (enter b).before run, good.metadata, good.length ok,
    fun r d => ⟨good.sound r d, fun used => least_closed g _ closed used⟩⟩

end

section

-- The actual bit predicate is shared by propagation, package ceilings
-- and edge budgets. The latter two loops read precomputed masks.
structure Masks (g : Network) where
  node : UInt64 → UInt64 → Bool
  edge : UInt64 → UInt64 → UInt64 → Bool
  nodes : ∀ p c, node p c = true ↔ g.ceiling p c
  edges : ∀ p q c, edge p q c = true ↔ g.budget p q c

def allowed (b v : L) (p : UInt64) (mask : UInt64 → Bool) : Prop :=
  ∀ c, c < b.nc → missing_capability (sbool v.rrow (addr b p c)) (mask c) = false

def Within {g : Network} (m : Masks g) (b v : L) : Prop :=
  (∀ p, active b p → allowed b v p (m.node p)) ∧
    ∀ p q, g.edge p q → allowed b v q (m.edge p q)

theorem bit_allowed (required present : Bool) :
    missing_capability required present = false ↔ (required = true → present = true) := by
  cases required <;> cases present <;> decide

theorem allowed_iff {b : L} {p : UInt64} (ap : active b p) (v : L) (mask : UInt64 → Bool) :
    allowed b v p mask ↔ ∀ c, row b v p c → mask c = true := by
  constructor
  · intro h c bit
    exact (bit_allowed _ _).mp (h _ bit.2.1) bit.2.2
  · intro h c lt
    exact (bit_allowed _ _).mpr (fun bit => h c ⟨ap, lt, bit⟩)

theorem worklist_ceiling {g : Network} {b : L} (ok : Input g b) (m : Masks g) :
    ∃ v, (∃ n, ∀ f, execute (f + n) (.entry b) = ((), v)) ∧
      (∃ n, ∀ f, «propagate$fuel» (f + n) b = some ((), v)) ∧
      (Within m b v ↔ ∃ solution, Checked g solution) := by
  obtain ⟨v, run, _, _, exactRows⟩ := emitted_closure ok
  refine ⟨v, run.code, run.proof, ?_⟩
  rw [ceiling_exact]
  constructor
  · rintro ⟨nodes, edges⟩
    constructor
    · intro p c used
      have bit := (exactRows _ _).mpr used
      exact (m.nodes _ _).mp ((allowed_iff bit.1 _ _).mp (nodes p bit.1) c bit)
    · intro p q c e used
      have bit := (exactRows _ _).mpr used
      exact (m.edges _ _ _).mp ((allowed_iff bit.1 _ _).mp (edges p q e) c bit)
  · rintro ⟨nodes, edges⟩
    constructor
    · intro p ap
      exact (allowed_iff ap _ _).mpr (fun c bit => (m.nodes _ _).mpr (nodes p c ((exactRows _ _).mp bit)))
    · intro p q e
      have aq := ((ok.edge p q).mp e).1
      exact (allowed_iff aq _ _).mpr (fun c bit =>
        (m.edges _ _ _).mpr (edges p q c e ((exactRows _ _).mp bit)))

end

section

-- The same production scan checks a package's ceiling and a dependency's
-- effect budget. A declaration is an interval of interned capability IDs.
structure Span where
  start : UInt64
  count : UInt64

def writeMark (l : L) (start i : UInt64) (value : Bool) : L :=
  { l with marks := (setb l.marks (id_at l (add start i)) value).2 }

def emptyWork (l : L) : L := { l with work := #[] }

def appendMissing (l : L) (base c : UInt64) : L :=
  let id := sw l.clist c
  if missing_capability (sbool l.rrow (add base c)) (sbool l.marks id) then
    { l with work := l.work.push id }
  else l

abbrev maskEntryCost : Nat := 2
abbrev markCost : Nat := 3
abbrev markedCost : Nat := 2
abbrev compareCost : Nat := 5
abbrev comparedCost : Nat := 2
abbrev clearCost : Nat := 3
abbrev clearedCost : Nat := 2

theorem mask_entry (l : L) (base : UInt64) (x : Span) :
    Step (.compare l base x.start x.count) (.mark 0 x.count l.nc base x.count l x.start) := by
  refine ⟨fun _ => rfl, maskEntryCost, fun f => ?_⟩
  simp only [fuel, «collect_excess$fuel», «$block_collect_excess_0$fuel»]

theorem mark_step (l : L) (i nc base : UInt64) (x : Span) (lt : i < x.count) :
    Step (.mark i x.count nc base x.count l x.start)
      (.mark (i + 1) x.count nc base x.count (writeMark l x.start i true) x.start) := by
  refine ⟨fun f => ?_, markCost, fun f => ?_⟩
  · rw [execute]
    simp only [openC1, decide_eq_true lt]
    rfl
  · simp only [fuel, «$block_collect_excess_1$fuel», «$block_collect_excess_2$fuel», «$block_collect_excess_4$fuel», decide_eq_true lt]
    rfl

theorem mark_done (l : L) (nc base : UInt64) (x : Span) :
    Step (.mark x.count x.count nc base x.count l x.start)
      (.collect 0 nc base x.count (emptyWork l) x.start) := by
  refine ⟨fun f => ?_, markedCost, fun f => ?_⟩
  · rw [execute]
    simp only [openC1, decide_eq_false (UInt64.lt_irrefl x.count)]
    rfl
  · simp only [fuel, «$block_collect_excess_1$fuel», «$block_collect_excess_3$fuel», decide_eq_false (UInt64.lt_irrefl x.count)]
    rfl

theorem compare_step (l : L) (c nc base : UInt64) (x : Span) (lt : c < nc) :
    Step (.collect c nc base x.count l x.start)
      (.collect (c + 1) nc base x.count (appendMissing l base c) x.start) := by
  refine ⟨fun f => ?_, compareCost, fun f => ?_⟩
  · rw [execute]
    simp only [openC5, decide_eq_true lt, ite_true, appendMissing]
    split <;> rfl
  · simp only [fuel, «$block_collect_excess_5$fuel», «$block_collect_excess_6$fuel», «$block_collect_excess_8$fuel», «$block_collect_excess_9$fuel», «$block_collect_excess_10$fuel», «$block_collect_excess_11$fuel», decide_eq_true lt, ite_true, appendMissing]
    split <;> rfl

theorem compare_done (l : L) (nc base : UInt64) (x : Span) :
    Step (.collect nc nc base x.count l x.start) (.clear 0 x.count l x.start) := by
  refine ⟨fun f => ?_, comparedCost, fun f => ?_⟩
  · rw [execute]
    simp only [openC5, decide_eq_false (UInt64.lt_irrefl nc)]
    rfl
  · simp only [fuel, «$block_collect_excess_5$fuel», «$block_collect_excess_7$fuel», decide_eq_false (UInt64.lt_irrefl nc)]
    rfl

theorem clear_step (l : L) (i : UInt64) (x : Span) (lt : i < x.count) :
    Step (.clear i x.count l x.start)
      (.clear (i + 1) x.count (writeMark l x.start i false) x.start) := by
  refine ⟨fun f => ?_, clearCost, fun f => ?_⟩
  · rw [execute]
    simp only [openC12, decide_eq_true lt]
    rfl
  · simp only [fuel, «$block_collect_excess_12$fuel», «$block_collect_excess_13$fuel», «$block_collect_excess_15$fuel», decide_eq_true lt]
    rfl

theorem clear_done (l : L) (x : Span) : Runs (.clear x.count x.count l x.start) l := by
  refine ⟨⟨1, fun _ => ?_⟩, clearedCost, fun f => ?_⟩
  · rw [execute]
    simp only [openC12, decide_eq_false (UInt64.lt_irrefl x.count)]
    rfl
  · simp only [fuel, «$block_collect_excess_12$fuel», «$block_collect_excess_14$fuel», decide_eq_false (UInt64.lt_irrefl x.count)]
    rfl

end

section

def seen (b : L) (x : Span) (i d : UInt64) : Prop :=
  ∃ j, j < i ∧ b.ids[x.start.toNat + j.toNat]? = some d

def member (b : L) (x : Span) (d : UInt64) := seen b x x.count d

structure ValidSpan (b : L) (x : Span) : Prop where
  extent : x.start.toNat + x.count.toNat ≤ b.ids.size
  limit : b.ids.size ≤ UInt64.size
  targets : ∀ d, member b x d → d.toNat < b.marks.size

structure Scratch (b : L) : Prop where
  empty : ∀ d, sbool b.marks d = false
  limit : b.marks.size ≤ UInt64.size
  columns : b.clist.size = b.nc.toNat

def withMask (b : L) (m : Array Bool) (w : Array UInt64) : L :=
  { b with marks := m, work := w }

def Represents (b : L) (m : Array Bool) (set : UInt64 → Prop) : Prop :=
  m.size = b.marks.size ∧ ∀ d, sbool m d = true ↔ set d

variable {b : L} {x : Span} {m : Array Bool} {i : UInt64}

theorem span_id (valid : ValidSpan b x) (lt : i < x.count) :
    b.ids[x.start.toNat + i.toNat]? = some (id_at b (add x.start i)) := by
  have small := UInt64.lt_iff_toNat_lt.mp lt
  have inside := Nat.lt_of_lt_of_le (Nat.add_lt_add_left small x.start.toNat) valid.extent
  have bound := Nat.lt_of_lt_of_le inside valid.limit
  change _ = some (sw b.ids (x.start + i))
  rw [word_read, UInt64.toNat_add, Nat.mod_eq_of_lt bound, Array.getElem?_eq_getElem inside]
  rfl

theorem span_next (valid : ValidSpan b x) (lt : i < x.count) (d : UInt64) :
    seen b x (i + 1) d ↔ seen b x i d ∨ id_at b (add x.start i) = d := by
  have shift := successor lt
  constructor
  · rintro ⟨j, earlier, same⟩
    by_cases eq : j = i
    · subst j
      exact Or.inr (Option.some.inj ((span_id valid lt).symm.trans same))
    · rw [UInt64.lt_iff_toNat_lt] at earlier
      rw [← UInt64.toNat_inj] at eq
      exact Or.inl ⟨j, UInt64.lt_iff_toNat_lt.mpr (by omega), same⟩
  · rintro (⟨j, earlier, same⟩ | rfl)
    · rw [UInt64.lt_iff_toNat_lt] at earlier
      exact ⟨j, UInt64.lt_iff_toNat_lt.mpr (by omega), same⟩
    · exact ⟨i, UInt64.lt_iff_toNat_lt.mpr (by omega), span_id valid lt⟩

theorem span_bit (valid : ValidSpan b x) (lt : i < x.count) (size : m.size = b.marks.size) :
    (id_at b (add x.start i)).toNat < m.size := by
  rw [size]
  exact valid.targets _ ⟨i, lt, span_id valid lt⟩

def write (b : L) (x : Span) (m : Array Bool) (i : UInt64) (v : Bool) :=
  (setb m (id_at b (add x.start i)) v).2

theorem marked_bit (valid : ValidSpan b x) (lt : i < x.count)
    (rep : Represents b m (seen b x i)) :
    Represents b (write b x m i true) (seen b x (i + 1)) := by
  refine ⟨(set_size _ _ _).trans rep.1, fun d => ?_⟩
  rw [write, set_read _ _ _ _ (span_bit valid lt rep.1), span_next valid lt]
  split
  · rename_i eq
    exact ⟨fun _ => Or.inr eq, fun _ => rfl⟩
  · rename_i ne
    exact ⟨fun h => Or.inl ((rep.2 d).mp h), fun h => (rep.2 d).mpr (h.resolve_right ne)⟩

-- A repeated ID can be cleared before its last occurrence. The live
-- marks are precisely declared IDs that have not yet been visited.
def live (b : L) (x : Span) (i d : UInt64) := member b x d ∧ ¬seen b x i d

theorem cleared_bit (valid : ValidSpan b x) (lt : i < x.count)
    (rep : Represents b m (live b x i)) :
    Represents b (write b x m i false) (live b x (i + 1)) := by
  refine ⟨(set_size _ _ _).trans rep.1, fun d => ?_⟩
  rw [write, set_read _ _ _ _ (span_bit valid lt rep.1)]
  by_cases eq : id_at b (add x.start i) = d
  · simp [eq, live, span_next valid lt]
  · rw [ite_eq_right eq, rep.2]
    simp [live, span_next valid lt, eq]

theorem restored (ready : Scratch b) (rep : Represents b m (live b x x.count)) :
    m = b.marks := by
  apply Array.ext rep.1
  intro k km kb
  have index : k.toUInt64.toNat = k :=
    Nat.mod_eq_of_lt (Nat.lt_of_lt_of_le kb ready.limit)
  have off := ready.empty k.toUInt64
  have now := rep.2 k.toUInt64
  have off' : sbool m k.toUInt64 = false := Bool.eq_false_iff.mpr
    (fun h => ((now.mp h).2 (now.mp h).1).elim)
  rw [bit_read, index, Array.getElem?_eq_getElem kb] at off
  rw [bit_read, index, Array.getElem?_eq_getElem km] at off'
  exact off'.trans off.symm

end

section

variable {b : L} {x : Span} {m : Array Bool} {i : UInt64}

theorem mark_run (valid : ValidSpan b x) (base : UInt64) (rep : Represents b m (seen b x i))
    (left : Nat) (endAt : i.toNat + left = x.count.toNat) :
    ∃ flags, Represents b flags (member b x) ∧ ∀ out,
      Runs (.collect 0 b.nc base x.count (withMask b flags #[]) x.start) out →
      Runs (.mark i x.count b.nc base x.count (withMask b m b.work) x.start) out := by
  induction left generalizing i m with
  | zero =>
    have eq := UInt64.toNat_inj.mp endAt
    subst i
    exact ⟨m, rep, fun _ => (mark_done (withMask b m b.work) b.nc base x).before⟩
  | succ left ih =>
    have lt : i < x.count := UInt64.lt_iff_toNat_lt.mpr (by omega)
    obtain ⟨flags, final, run⟩ := ih (marked_bit valid lt rep) (by rw [successor lt]; omega)
    exact ⟨flags, final, fun out next => (mark_step _ _ _ _ _ lt).before (run out next)⟩

theorem clear_run (valid : ValidSpan b x) (ready : Scratch b) (w : Array UInt64)
    (rep : Represents b m (live b x i))
    (left : Nat) (endAt : i.toNat + left = x.count.toNat) :
    Runs (.clear i x.count (withMask b m w) x.start) { b with work := w } := by
  induction left generalizing i m with
  | zero =>
    have eq := UInt64.toNat_inj.mp endAt
    subst i
    rw [restored ready rep]
    exact clear_done _ _
  | succ left ih =>
    have lt : i < x.count := UInt64.lt_iff_toNat_lt.mpr (by omega)
    apply (clear_step _ _ _ lt).before
    exact ih (cleared_bit valid lt rep) (by rw [successor lt]; omega)

def denied (b : L) (base : UInt64) (x : Span) (c : UInt64) : Prop :=
  sbool b.rrow (add base c) = true ∧ ¬member b x (sw b.clist c)

-- Retain order and multiplicity as well as the empty/nonempty decision.
noncomputable def excess (b : L) (base : UInt64) (x : Span) : Nat → Array UInt64
  | 0 => #[]
  | c + 1 => by
    classical
    exact if denied b base x c.toUInt64 then (excess b base x c).push (sw b.clist c.toUInt64)
      else excess b base x c

theorem excess_next (rep : Represents b m (member b x)) (base : UInt64) (lt : i < b.nc) :
    appendMissing (withMask b m (excess b base x i.toNat)) base i =
      withMask b m (excess b base x (i + 1).toNat) := by
  have equivalence :
      missing_capability (sbool b.rrow (add base i)) (sbool m (sw b.clist i)) = true ↔
        denied b base x i := by
    rw [denied, ← rep.2]
    cases sbool b.rrow (add base i) <;> cases sbool m (sw b.clist i) <;> decide
  rw [successor lt, excess]
  have index : i.toNat.toUInt64 = i := UInt64.ofNat_toNat
  by_cases d : denied b base x i
  · have hit := equivalence.mpr d
    rw [ite_eq_left (show denied b base x i.toNat.toUInt64 by rw [index]; exact d)]
    simp only [index, appendMissing, withMask, hit]
    rfl
  · have miss := mt equivalence.mp d
    rw [ite_eq_right (show ¬denied b base x i.toNat.toUInt64 by rw [index]; exact d)]
    simp only [appendMissing, withMask, miss]
    rfl

theorem compare_run (valid : ValidSpan b x) (ready : Scratch b)
    (rep : Represents b m (member b x)) (base : UInt64)
    (left : Nat) (endAt : i.toNat + left = b.nc.toNat) :
    Runs (.collect i b.nc base x.count (withMask b m (excess b base x i.toNat)) x.start)
      { b with work := excess b base x b.nc.toNat } := by
  induction left generalizing i with
  | zero =>
    have eq := UInt64.toNat_inj.mp endAt
    subst i
    apply (compare_done _ _ _ _).before
    have initial : Represents b m (live b x 0) := by
      exact ⟨rep.1, fun d => by simp [live, seen, rep.2]⟩
    exact clear_run valid ready _ initial x.count.toNat (by simp)
  | succ left ih =>
    have lt : i < b.nc := UInt64.lt_iff_toNat_lt.mpr (by omega)
    apply (compare_step _ _ _ _ x lt).before
    rw [excess_next rep base lt]
    exact ih (by rw [successor lt]; omega)

theorem emitted_mask (valid : ValidSpan b x) (ready : Scratch b) (base : UInt64) :
    Runs (.compare b base x.start x.count) { b with work := excess b base x b.nc.toNat } := by
  have initial : Represents b b.marks (seen b x 0) := by
    exact ⟨rfl, fun d => by simp [seen, ready.empty]⟩
  obtain ⟨flags, rep, run⟩ := mark_run valid base initial x.count.toNat (by simp)
  exact (mask_entry b base x).before
    (run _ (compare_run (i := 0) valid ready rep base b.nc.toNat (by simp)))

end

section

variable {g : Network} {b v : L} {x : Span}

theorem no_excess (b : L) (base : UInt64) (x : Span) (n : Nat) (small : n ≤ b.nc.toNat) :
    excess b base x n = #[] ↔ ∀ c, c.toNat < n → ¬denied b base x c := by
  induction n with
  | zero => simp [excess]
  | succ n ih =>
    have fit : n.toUInt64.toNat = n :=
      Nat.mod_eq_of_lt (Nat.lt_of_le_of_lt (Nat.le_of_succ_le small) (UInt64.toNat_lt b.nc))
    rw [excess]
    split
    · rename_i deniedNow
      constructor
      · intro h
        have sz := congrArg Array.size h
        simp at sz
      · intro none
        exact (none n.toUInt64 (by omega) deniedNow).elim
    · rename_i allowedNow
      rw [ih (Nat.le_of_succ_le small)]
      constructor
      · intro earlier c before
        by_cases eq : c.toNat = n
        · have same := UInt64.toNat_inj.mp (eq.trans fit.symm)
          rw [same]
          exact allowedNow
        · exact earlier c (by omega)
      · exact fun all c lt => all c (Nat.lt_succ_of_lt lt)

theorem Runs.unique {a : PC} {u : L} (one : Runs a u) (two : Runs a v) : u = v := by
  obtain ⟨i, first⟩ := one.code
  obtain ⟨j, second⟩ := two.code
  have left := first j
  rw [Nat.add_comm] at left
  exact congrArg Prod.snd (left.symm.trans (second i))

def accepted (v : L) (base : UInt64) (x : Span) : Prop :=
  Runs (.compare v base x.start x.count) { v with work := #[] }

theorem mask_exact (valid : ValidSpan b x) (ready : Scratch b) (base : UInt64) :
    accepted b base x ↔ ∀ c, c < b.nc → sbool b.rrow (add base c) = true →
      member b x (sw b.clist c) := by
  have actual := emitted_mask valid ready base
  constructor
  · intro success c lt bit
    have empty : excess b base x b.nc.toNat = #[] :=
      congrArg L.work (actual.unique success)
    apply Classical.byContradiction
    exact fun missing => (no_excess _ _ _ _ (Nat.le_refl _)).mp empty c
      (UInt64.lt_iff_toNat_lt.mp lt) ⟨bit, missing⟩
  · intro permits
    have empty := (no_excess b base x _ (Nat.le_refl _)).mpr
      (fun c lt no => no.2 (permits c (UInt64.lt_iff_toNat_lt.mpr lt) no.1))
    rwa [empty] at actual

-- These are the manifest and dependency spans selected by the caller.
-- No premise supplies or assumes a correct constructed mask.
structure Spans (g : Network) (b : L) where
  node : UInt64 → Span
  edge : UInt64 → UInt64 → Span
  ceilings : ∀ p, active b p → ValidSpan b (node p)
  budgets : ∀ p q, g.edge p q → ValidSpan b (edge p q)
  package : ∀ p c, active b p → c < b.nc →
    (member b (node p) (sw b.clist c) ↔ g.ceiling p c)
  dependency : ∀ p q c, g.edge p q → c < b.nc →
    (member b (edge p q) (sw b.clist c) ↔ g.budget p q c)

def CheckedSpans (s : Spans g b) (v : L) : Prop :=
  (∀ p, active b p → accepted v (mul p v.nc) (s.node p)) ∧
    ∀ p q, g.edge p q → accepted v (mul q v.nc) (s.edge p q)

theorem checked_span (frame : fixed v = fixed b) (ready : Scratch b)
    (valid : ValidSpan b x) {p : UInt64} (ap : active b p) :
    accepted v (mul p v.nc) x ↔ ∀ c, row b v p c → member b x (sw b.clist c) := by
  have width := congrArg L.nc frame
  have ids := congrArg L.ids frame
  have columns := congrArg L.clist frame
  change v.nc = b.nc at width
  change v.ids = b.ids at ids
  change v.clist = b.clist at columns
  have marks := congrArg L.marks frame
  change v.marks = b.marks at marks
  have live : Scratch v := by
    constructor
    · rw [marks]
      exact ready.empty
    · rw [marks]
      exact ready.limit
    · rw [columns, width]
      exact ready.columns
  have fits : ValidSpan v x := by
    constructor
    · rw [ids]
      exact valid.extent
    · rw [ids]
      exact valid.limit
    · simp only [member, seen, ids, marks]
      exact valid.targets
  rw [mask_exact fits live]
  simp only [width, columns, member, seen, ids]
  exact ⟨fun h c bit => h c bit.2.1 bit.2.2, fun h c lt bit => h c ⟨ap, lt, bit⟩⟩

theorem packed_ceiling (ok : Input g b) (ready : Scratch b) (s : Spans g b) :
    ∃ v, Runs (.entry b) v ∧
      (CheckedSpans s v ↔ ∃ solution, Checked g solution) := by
  obtain ⟨v, run, frame, _, exactRows⟩ := emitted_closure ok
  refine ⟨v, run, ?_⟩
  rw [ceiling_exact]
  constructor
  · rintro ⟨nodes, edges⟩
    constructor
    · intro p c used
      have bit := (exactRows _ _).mpr used
      exact (s.package p c bit.1 bit.2.1).mp
        ((checked_span frame ready (s.ceilings p bit.1) bit.1).mp (nodes p bit.1) c bit)
    · intro p q c e used
      have bit := (exactRows _ _).mpr used
      exact (s.dependency p q c e bit.2.1).mp
        ((checked_span frame ready (s.budgets p q e) bit.1).mp (edges p q e) c bit)
  · rintro ⟨nodes, edges⟩
    constructor
    · intro p ap
      exact (checked_span frame ready (s.ceilings p ap) ap).mpr (fun c bit =>
        (s.package p c ap bit.2.1).mpr (nodes p c ((exactRows _ _).mp bit)))
    · intro p q e
      have aq := ((ok.edge p q).mp e).1
      exact (checked_span frame ready (s.budgets p q e) aq).mpr (fun c bit =>
        (s.dependency p q c e bit.2.1).mpr (edges p q c e ((exactRows _ _).mp bit)))

end

section

-- Reverse-index construction. The two calls to index_edges use the
-- same source traversal. Only the second writes the parent column.
abbrev Words := Array UInt64

def fillLoop : Nat → UInt64 → UInt64 → Words → UInt64 → Unit × Words
  | 0 => fun _ _ _ _ => default
  | f + 1 => openF1 (fillLoop f)

def fillCode (f : Nat) := openF (fillLoop f)

abbrev fillReturnCost : Nat := 2
abbrev fillPushCost : Nat := 3
abbrev fillCallCost : Nat := 2

theorem fill_loop (i n v : UInt64) (left : Nat) (sum : i.toNat + left = n.toNat) :
    ∃ k, ∀ f, k ≤ f →
      fillLoop f i n (Array.replicate i.toNat v) v = ((), Array.replicate n.toNat v) ∧
      «$block_fill_word_1$fuel» f i n (Array.replicate i.toNat v) v = some ((), Array.replicate n.toNat v) := by
  induction left generalizing i with
  | zero =>
    have eq := UInt64.toNat_inj.mp sum
    subst i
    refine ⟨fillReturnCost, fun f bound => ?_⟩
    obtain ⟨d, rfl⟩ := Nat.exists_eq_add_of_le bound
    rw [Nat.add_comm]
    constructor
    · unfold fillReturnCost
      rw [fillLoop]
      simp only [openF1, decide_eq_false (UInt64.lt_irrefl n)]
      rfl
    · simp only [«$block_fill_word_1$fuel», «$block_fill_word_3$fuel», decide_eq_false (UInt64.lt_irrefl n)]
      rfl
  | succ left ih =>
    have lt : i < n := UInt64.lt_iff_toNat_lt.mpr (by omega)
    obtain ⟨k, step⟩ := ih (i + 1) (by rw [successor lt]; omega)
    refine ⟨k + fillPushCost, fun f bound => ?_⟩
    obtain ⟨d, rfl⟩ := Nat.exists_eq_add_of_le bound
    rw [Nat.add_right_comm]
    constructor
    · have next := (step (k + d + 2) (by omega)).1
      rw [successor lt, Array.replicate_succ] at next
      unfold fillPushCost
      rw [fillLoop]
      simp only [openF1, decide_eq_true lt]
      exact next
    · have next := (step (k + d) (by omega)).2
      rw [successor lt, Array.replicate_succ] at next
      simp only [«$block_fill_word_1$fuel», «$block_fill_word_2$fuel», «$block_fill_word_4$fuel», decide_eq_true lt]
      exact next

theorem fill_run (s : Words) (n v : UInt64) :
    ∃ k, ∀ f, k ≤ f → fillCode f s n v = ((), Array.replicate n.toNat v) ∧
      «fill_word$fuel» f s n v = some ((), Array.replicate n.toNat v) := by
  obtain ⟨k, step⟩ := fill_loop 0 n v n.toNat (by simp)
  refine ⟨k + fillCallCost, fun f bound => ?_⟩
  constructor
  · exact (step f (by omega)).1
  · obtain ⟨d, rfl⟩ := Nat.exists_eq_add_of_le bound
    rw [Nat.add_right_comm]
    simp only [«fill_word$fuel», «$block_fill_word_0$fuel»]
    exact (step (k + d) (by omega)).2

inductive IndexPC where
  | build (l : L)
  | starts (i n total np : UInt64) (l : L)
  | reset (i n : UInt64) (l : L)
  | scan (l : L) (write : Bool)
  | nodes (i n : UInt64) (l : L) (write : Bool)
  | links (j size i n p base : UInt64) (l : L) (write : Bool)

def indexCode : Nat → IndexPC → Unit × L
  | 0, _ => default
  | f + 1, pc =>
    let scan := fun l w => indexCode f (.scan l w)
    let starts := fun i n total np l => indexCode f (.starts i n total np l)
    let reset := fun i n l => indexCode f (.reset i n l)
    let nodes := fun i n l w => indexCode f (.nodes i n l w)
    let links := fun j size i n p base l w => indexCode f (.links j size i n p base l w)
    match pc with
    | .build l => openR (fillCode f) scan starts l
    | .starts i n total np l => openR1 (fillCode f) starts reset i n total np l
    | .reset i n l => openR5 scan reset i n l
    | .scan l write => openI nodes l write
    | .nodes i n l write => openI1 nodes links i n l write
    | .links j size i n p base l write => openI7 nodes links j size i n p base l write

noncomputable def indexFuel (f : Nat) : IndexPC → Option (Unit × L)
  | .build l => «reverse_index$fuel» f l
  | .starts i n total np l => «$block_reverse_index_1$fuel» f i n total np l
  | .reset i n l => «$block_reverse_index_5$fuel» f i n l
  | .scan l write => «index_edges$fuel» f l write
  | .nodes i n l write => «$block_index_edges_1$fuel» f i n l write
  | .links j size i n p base l write => «$block_index_edges_7$fuel» f j size i n p base l write

def IndexRuns (a : IndexPC) (v : L) : Prop :=
  ∃ k, ∀ f, k ≤ f → indexCode f a = ((), v) ∧ indexFuel f a = some ((), v)

structure Advances (a b : IndexPC) : Prop where
  code : ∀ f, indexCode (f + 1) a = indexCode f b
  proof : ∃ cost, ∀ f, indexFuel (f + cost) a = indexFuel f b

theorem Advances.before {a b : IndexPC} {v : L} (step : Advances a b) (next : IndexRuns b v) :
    IndexRuns a v := by
  obtain ⟨k, run⟩ := next
  obtain ⟨cost, shift⟩ := step.proof
  refine ⟨k + cost + 1, fun f bound => ?_⟩
  constructor
  · obtain ⟨d, rfl⟩ := Nat.exists_eq_add_of_le bound
    rw [Nat.add_right_comm, step.code]
    exact (run _ (by omega)).1
  · obtain ⟨d, rfl⟩ := Nat.exists_eq_add_of_le (Nat.le_trans (Nat.le_succ _) bound)
    rw [Nat.add_right_comm, shift]
    exact (run _ (by omega)).2

end

section

abbrev nodeStride : UInt64 := 4

def beginEdge (l : L) (p : UInt64) := sw l.nfirst (mul p nodeStride)
def edgeCount (l : L) (p : UInt64) := sw l.nfirst (inc (mul p nodeStride))
def child (l : L) (p j : UInt64) := edge_target l (add (beginEdge l p) j)

def record (l : L) (write : Bool) (p q : UInt64) : L :=
  let cursor := sw l.pcount q
  { l with
    pcount := (setw l.pcount q (inc cursor)).2
    plist := if write then (setw l.plist cursor p).2 else l.plist }

abbrev scanCost : Nat := 2
abbrev nodeCost : Nat := 3
abbrev skipCost : Nat := 5
abbrev scannedCost : Nat := 2
abbrev linkCost : Nat := 7
abbrev absentCost : Nat := 5
abbrev linksDoneCost : Nat := 4

theorem scan_step (l : L) (w : Bool) : Advances (.scan l w) (.nodes 0 l.np l w) := by
  refine ⟨fun _ => rfl, scanCost, fun f => ?_⟩
  simp only [indexFuel, «index_edges$fuel», «$block_index_edges_0$fuel»]

theorem node_step (l : L) (w : Bool) (p n : UInt64) (lt : p < n) (hit : sbool l.hasn p = true) :
    Advances (.nodes p n l w) (.links 0 (edgeCount l p) p n p (beginEdge l p) l w) := by
  refine ⟨fun f => ?_, nodeCost, fun f => ?_⟩
  · rw [indexCode]
    simp only [openI1, decide_eq_true lt, hit]
    rfl
  · simp only [indexFuel, «$block_index_edges_1$fuel», «$block_index_edges_2$fuel», «$block_index_edges_4$fuel», decide_eq_true lt, hit]
    rfl

theorem skip_node (l : L) (w : Bool) (p n : UInt64) (lt : p < n) (miss : sbool l.hasn p = false) :
    Advances (.nodes p n l w) (.nodes (p + 1) n l w) := by
  refine ⟨fun f => ?_, skipCost, fun f => ?_⟩
  · rw [indexCode]
    simp only [openI1, decide_eq_true lt, miss]
    rfl
  · simp only [indexFuel, «$block_index_edges_1$fuel», «$block_index_edges_2$fuel», «$block_index_edges_5$fuel», «$block_index_edges_6$fuel», «$block_index_edges_17$fuel», decide_eq_true lt, miss]
    rfl

theorem scan_done (l : L) (w : Bool) (n : UInt64) : IndexRuns (.nodes n n l w) l := by
  refine ⟨scannedCost, fun f bound => ?_⟩
  obtain ⟨d, rfl⟩ := Nat.exists_eq_add_of_le bound
  rw [Nat.add_comm]
  constructor
  · unfold scannedCost
    rw [indexCode]
    simp only [openI1, decide_eq_false (UInt64.lt_irrefl n)]
    rfl
  · simp only [indexFuel, «$block_index_edges_1$fuel», «$block_index_edges_3$fuel», decide_eq_false (UInt64.lt_irrefl n)]
    rfl

theorem write_link (l : L) (w : Bool) (j count p n base q : UInt64) (lt : j < count)
    (target : edge_target l (add base j) = q) (hit : q ≠ Vesper.none) :
    Advances (.links j count p n p base l w)
      (.links (j + 1) count p n p base (record l w p q) w) := by
  refine ⟨fun f => ?_, linkCost, fun f => ?_⟩
  · rw [indexCode]
    cases w <;> simp only [openI7, decide_eq_true lt, target, bne_iff_ne.mpr hit] <;> rfl
  · cases w <;> simp only [indexFuel, «$block_index_edges_7$fuel», «$block_index_edges_8$fuel», «$block_index_edges_10$fuel», «$block_index_edges_13$fuel», «$block_index_edges_14$fuel», «$block_index_edges_15$fuel», «$block_index_edges_12$fuel», «$block_index_edges_16$fuel»,
      decide_eq_true lt, target, bne_iff_ne.mpr hit] <;> rfl

theorem skip_link (l : L) (w : Bool) (j count p n base : UInt64) (lt : j < count)
    (target : edge_target l (add base j) = Vesper.none) :
    Advances (.links j count p n p base l w) (.links (j + 1) count p n p base l w) := by
  refine ⟨fun f => ?_, absentCost, fun f => ?_⟩
  · rw [indexCode]
    simp only [openI7, decide_eq_true lt, target, bne_self_eq_false]
    rfl
  · simp only [indexFuel, «$block_index_edges_7$fuel», «$block_index_edges_8$fuel», «$block_index_edges_11$fuel», «$block_index_edges_12$fuel», «$block_index_edges_16$fuel»,
      decide_eq_true lt, target, bne_self_eq_false]
    rfl

theorem links_done (l : L) (w : Bool) (count p n base : UInt64) :
    Advances (.links count count p n p base l w) (.nodes (p + 1) n l w) := by
  refine ⟨fun f => ?_, linksDoneCost, fun f => ?_⟩
  · rw [indexCode]
    simp only [openI7, decide_eq_false (UInt64.lt_irrefl count)]
    rfl
  · simp only [indexFuel, «$block_index_edges_7$fuel», «$block_index_edges_9$fuel», «$block_index_edges_6$fuel», «$block_index_edges_17$fuel», decide_eq_false (UInt64.lt_irrefl count)]
    rfl

end

section

abbrev Visits := List (UInt64 × UInt64)

-- Strip only the reverse-index scratch. The immutable input still
-- includes every selected dependency, name, target and capability row.
def forward (l : L) : L := { l with pcount := #[], pstart := #[], plist := #[] }

def targets (b : L) (p : UInt64) : Nat → Visits
  | 0 => []
  | j + 1 =>
    let q := child b p j.toUInt64
    targets b p j ++ if q = Vesper.none then [] else [(p, q)]

def visits (b : L) : Nat → Visits
  | 0 => []
  | i + 1 =>
    let p := i.toUInt64
    visits b i ++ if sbool b.hasn p then targets b p (edgeCount b p).toNat else []

def replay (w : Bool) (l : L) (xs : Visits) : L :=
  xs.foldl (fun state edge => record state w edge.1 edge.2) l

theorem replay_append (w : Bool) (l : L) (xs ys : Visits) :
    replay w l (xs ++ ys) = replay w (replay w l xs) ys := List.foldl_append

theorem replay_preserves (w : Bool) (l : L) (xs : Visits) :
    forward (replay w l xs) = forward l := by
  induction xs generalizing l with
  | nil => rfl
  | cons e xs ih => exact ih (record l w e.1 e.2)

theorem replay_starts (w : Bool) (l : L) (xs : Visits) :
    (replay w l xs).pstart = l.pstart := by
  induction xs generalizing l with
  | nil => rfl
  | cons e xs ih => exact ih (record l w e.1 e.2)

variable {b l : L} {i p : UInt64}

theorem same_target (same : forward l = forward b) (e : UInt64) :
    edge_target l e = edge_target b e := by
  change edge_target (forward l) e = edge_target (forward b) e
  rw [same]

theorem row_scan (w : Bool) (same : forward l = forward b)
    (left : Nat) (endAt : i.toNat + left = (edgeCount b p).toNat) (out : L)
    (next : IndexRuns (.nodes (p + 1) b.np (replay w l (targets b p (edgeCount b p).toNat)) w) out) :
    IndexRuns (.links i (edgeCount b p) p b.np p (beginEdge b p)
      (replay w l (targets b p i.toNat)) w) out := by
  induction left generalizing i with
  | zero =>
    have eq := UInt64.toNat_inj.mp endAt
    subst i
    exact (links_done _ _ _ _ _ _).before next
  | succ left ih =>
    have lt := UInt64.lt_iff_toNat_lt.mpr (show i.toNat < (edgeCount b p).toNat by omega)
    have run := ih (i := i + 1) (by rw [successor lt]; omega)
    have read : edge_target (replay w l (targets b p i.toNat)) (add (beginEdge b p) i) =
        child b p i := same_target ((replay_preserves _ _ _).trans same) _
    rw [successor lt, targets, replay_append] at run
    have index : i.toNat.toUInt64 = i := UInt64.ofNat_toNat
    simp only [index] at run
    by_cases absent : child b p i = Vesper.none
    · rw [ite_eq_left absent] at run
      exact (skip_link _ _ _ _ _ _ _ lt (read.trans absent)).before run
    · rw [ite_eq_right absent] at run
      exact (write_link _ _ _ _ _ _ _ _ lt read absent).before run

theorem all_rows (w : Bool) (same : forward l = forward b) (left : Nat)
    (endAt : i.toNat + left = b.np.toNat) :
    IndexRuns (.nodes i b.np (replay w l (visits b i.toNat)) w)
      (replay w l (visits b b.np.toNat)) := by
  induction left generalizing i with
  | zero =>
    have eq := UInt64.toNat_inj.mp endAt
    subst i
    exact scan_done _ _ _
  | succ left ih =>
    have lt := UInt64.lt_iff_toNat_lt.mpr (show i.toNat < b.np.toNat by omega)
    have run := ih (i := i + 1) (by rw [successor lt]; omega)
    have input := (replay_preserves w l (visits b i.toNat)).trans same
    have index : i.toNat.toUInt64 = i := UInt64.ofNat_toNat
    rw [successor lt, visits, replay_append] at run
    simp only [index] at run
    have flag := congrArg (fun state => sbool state.hasn i) input
    change sbool (replay w l (visits b i.toNat)).hasn i = sbool b.hasn i at flag
    by_cases active : sbool b.hasn i = true
    · rw [ite_eq_left active] at run
      apply (node_step _ _ _ _ lt (flag.trans active)).before
      have beginEq := congrArg (fun state => beginEdge state i) input
      have sizeEq := congrArg (fun state => edgeCount state i) input
      change beginEdge (replay w l (visits b i.toNat)) i = beginEdge b i at beginEq
      change edgeCount (replay w l (visits b i.toNat)) i = edgeCount b i at sizeEq
      rw [beginEq, sizeEq]
      exact row_scan (i := 0) w input (edgeCount b i).toNat (by simp) _ run
    · rw [ite_eq_right active] at run
      exact (skip_node _ _ _ _ lt (flag.trans (Bool.eq_false_iff.mpr active))).before run

def edges (b : L) := visits b b.np.toNat

theorem edge_pass (w : Bool) (same : forward l = forward b) :
    IndexRuns (.scan l w) (replay w l (edges b)) := by
  apply (scan_step _ _).before
  have width := congrArg L.np same
  change l.np = b.np at width
  rw [width]
  exact all_rows (i := 0) w same b.np.toNat (by simp)

end

section

def parents (xs : Visits) (q : UInt64) : List UInt64 :=
  xs.filterMap fun e => if e.2 = q then some e.1 else Option.none

def offset (xs : Visits) (i : Nat) := (xs.filter fun e => decide (e.2.toNat < i)).length

theorem parents_append (xs ys : Visits) (q : UInt64) :
    parents (xs ++ ys) q = parents xs q ++ parents ys q := List.filterMap_append

theorem parents_mem (xs : Visits) (p q : UInt64) :
    p ∈ parents xs q ↔ (p, q) ∈ xs := by
  induction xs with
  | nil => simp [parents]
  | cons head tail ih =>
    obtain ⟨a, b⟩ := head
    unfold parents at ih ⊢
    by_cases eq : b = q
    · subst b
      simp [ih]
    · simp [eq, Ne.symm eq, ih]

theorem offset_zero (xs : Visits) : offset xs 0 = 0 := by simp [offset]

theorem offset_bound (xs : Visits) (i : Nat) : offset xs i ≤ xs.length :=
  List.length_filter_le _ _

theorem offset_mono (xs : Visits) {i j : Nat} (le : i ≤ j) : offset xs i ≤ offset xs j := by
  induction xs with
  | nil => exact Nat.le_refl _
  | cons e xs ih =>
    unfold offset at ih ⊢
    simp only [List.filter_cons, decide_eq_true_iff]
    split <;> split <;> simp_all only [List.length_cons] <;> omega

theorem offset_step (xs : Visits) (q : UInt64) :
    offset xs (q.toNat + 1) = offset xs q.toNat + (parents xs q).length := by
  induction xs with
  | nil => rfl
  | cons e xs ih =>
    unfold offset parents at ih ⊢
    simp only [List.filter_cons, decide_eq_true_iff, List.filterMap_cons]
    by_cases eq : e.2 = q
    · rw [eq]
      simp [ih, Nat.add_assoc]
    · have ne := mt UInt64.toNat_inj.mp eq
      rw [ite_eq_right eq]
      split <;> split <;> simp_all only [List.length_cons] <;> omega

theorem offset_end (xs : Visits) (n : UInt64)
    (inside : ∀ p q, (p, q) ∈ xs → q < n) : offset xs n.toNat = xs.length := by
  unfold offset
  have eq : xs.filter (fun e => decide (e.2.toNat < n.toNat)) = xs := by
    apply List.filter_eq_self.mpr
    intro e mem
    exact decide_eq_true (UInt64.lt_iff_toNat_lt.mp (inside e.1 e.2 mem))
  rw [eq]

def cursors (n : UInt64) (origin : UInt64 → Nat) (xs : Visits) (l : L) : Prop :=
  l.pcount.size = n.toNat ∧ ∀ q, q < n →
    (sw l.pcount q).toNat = origin q + (parents xs q).length

theorem setw_size (s : Words) (i v : UInt64) : (setw s i v).2.size = s.size :=
  Array.size_setIfInBounds

theorem setw_get (s : Words) (i v : UInt64) (k : Nat) (fit : i.toNat < s.size) :
    (setw s i v).2[k]? = if i.toNat = k then some v else s[k]? := by
  change (s.setIfInBounds i.toNat v)[k]? = _
  rw [Array.getElem?_setIfInBounds, ite_eq_left fit]

theorem setw_read (s : Words) (i v q : UInt64) (fit : i.toNat < s.size) :
    sw (setw s i v).2 q = if i = q then v else sw s q := by
  rw [word_read, word_read, setw_get _ _ _ _ fit]
  simp only [UInt64.toNat_inj]
  split <;> rfl

variable {l b : L} {n p q : UInt64} {xs : Visits} {base : UInt64 → Nat}

theorem increment (bounded : (sw l.pcount q).toNat + 1 < UInt64.size) :
    (inc (sw l.pcount q)).toNat = (sw l.pcount q).toNat + 1 := by
  change (sw l.pcount q + 1).toNat = _
  rw [UInt64.toNat_add, UInt64.toNat_one, Nat.mod_eq_of_lt bounded]

theorem record_cursors (cur : cursors n base xs l) (w : Bool) (p : UInt64) (inside : q < n)
    (bounded : (sw l.pcount q).toNat + 1 < UInt64.size) :
    cursors n base (xs ++ [(p, q)]) (record l w p q) := by
  refine ⟨(setw_size _ _ _).trans cur.1, fun r lt => ?_⟩
  have fit : q.toNat < l.pcount.size := by rw [cur.1]; exact UInt64.lt_iff_toNat_lt.mp inside
  simp only [record, setw_read _ _ _ _ fit, parents_append, List.length_append]
  by_cases eq : q = r
  · subst r
    rw [ite_eq_left rfl, increment bounded, cur.2 _ inside]
    simp [parents, Nat.add_assoc]
  · rw [ite_eq_right eq, cur.2 _ lt]
    simp [parents, eq]

structure Fits (b : L) : Prop where
  size : (edges b).length < UInt64.size
  nodes : ∀ p q, (p, q) ∈ edges b → active b p ∧ active b q

def zeroCounts (b : L) : L := { b with pcount := Array.replicate b.np.toNat 0 }

def counted (b : L) := replay false (zeroCounts b) (edges b)

theorem count_pass (fit : Fits b) : cursors b.np (fun _ => 0) (edges b) (counted b) := by
  have start : cursors b.np (fun _ => 0) [] (zeroCounts b) := by
    refine ⟨by simp [zeroCounts], fun q lt => ?_⟩
    simp [word_read, zeroCounts, UInt64.lt_iff_toNat_lt.mp lt, parents]
  suffices ∀ rest xs l, xs ++ rest = edges b → cursors b.np (fun _ => 0) xs l →
      cursors b.np (fun _ => 0) (edges b) (replay false l rest) from
    this (edges b) [] _ rfl start
  intro rest
  induction rest with
  | nil =>
    intro xs l split cur
    rw [List.append_nil] at split
    subst xs
    exact cur
  | cons e tail ih =>
    obtain ⟨p, q⟩ := e
    intro xs l split cur
    have inside := (fit.nodes p q (by rw [← split]; simp)).2.1
    have bound : (sw l.pcount q).toNat + 1 < UInt64.size := by
      simp only [cur.2 _ inside, Nat.zero_add]
      have size := fit.size
      rw [← split, List.length_append, List.length_cons] at size
      have less : (parents xs q).length ≤ xs.length := List.length_filterMap_le _ _
      omega
    exact ih (xs ++ [(p, q)]) _ (by simpa using split) (record_cursors cur false p inside bound)

end

section

def startNext (l : L) (total : UInt64) : L := { l with pstart := l.pstart.push total }

def allocate (l : L) (total : UInt64) : L :=
  { startNext l total with plist := Array.replicate total.toNat 0 }

def resetAt (l : L) (i : UInt64) : L :=
  { l with pcount := (setw l.pcount i (sw l.pstart i)).2 }

abbrev startsCost : Nat := 3
abbrev resetCost : Nat := 3
abbrev buildCost : Nat := 2
abbrev allocateCost : Nat := 2
abbrev writeCost : Nat := 2

theorem start_step (l : L) (i n total : UInt64) (lt : i < n) :
    Advances (.starts i n total n l)
      (.starts (i + 1) n (add total (sw l.pcount i)) n (startNext l total)) := by
  refine ⟨fun f => ?_, startsCost, fun f => ?_⟩
  · rw [indexCode]
    simp only [openR1, decide_eq_true lt]
    rfl
  · simp only [indexFuel, «$block_reverse_index_1$fuel», «$block_reverse_index_2$fuel», «$block_reverse_index_4$fuel», decide_eq_true lt]
    rfl

theorem reset_step (l : L) (i n : UInt64) (lt : i < n) :
    Advances (.reset i n l) (.reset (i + 1) n (resetAt l i)) := by
  refine ⟨fun f => ?_, resetCost, fun f => ?_⟩
  · rw [indexCode]
    simp only [openR5, decide_eq_true lt]
    rfl
  · simp only [indexFuel, «$block_reverse_index_5$fuel», «$block_reverse_index_6$fuel», «$block_reverse_index_8$fuel», decide_eq_true lt]
    rfl

variable {b l out : L} {n total : UInt64}

theorem reset_done (run : IndexRuns (.scan l true) out) (n : UInt64) :
    IndexRuns (.reset n n l) out := by
  obtain ⟨k, next⟩ := run
  refine ⟨k + writeCost, fun f bound => ?_⟩
  obtain ⟨d, rfl⟩ := Nat.exists_eq_add_of_le bound
  rw [Nat.add_right_comm]
  have code := (next (k + d + 1) (by omega)).1
  have proof := (next (k + d) (by omega)).2
  unfold writeCost
  constructor
  · rw [indexCode]
    simp only [openR5, decide_eq_false (UInt64.lt_irrefl n), code]
    rfl
  · simp only [indexFuel] at proof
    simp only [indexFuel, «$block_reverse_index_5$fuel», «$block_reverse_index_7$fuel», decide_eq_false (UInt64.lt_irrefl n), proof]
    rfl

theorem start_done (run : IndexRuns (.reset 0 n (allocate l total)) out) :
    IndexRuns (.starts n n total n l) out := by
  obtain ⟨k, next⟩ := run
  obtain ⟨j, cleared⟩ := fill_run l.plist total 0
  refine ⟨k + j + allocateCost, fun f bound => ?_⟩
  obtain ⟨d, rfl⟩ := Nat.exists_eq_add_of_le bound
  rw [Nat.add_right_comm]
  let t := k + j + d
  have code := (cleared (t + 1) (by unfold t; omega)).1
  have proof := (cleared t (by unfold t; omega)).2
  unfold t at code proof
  unfold allocateCost
  constructor
  · rw [indexCode]
    simp only [openR1, decide_eq_false (UInt64.lt_irrefl n), code]
    exact (next (t + 1) (by unfold t; omega)).1
  · simp only [indexFuel, «$block_reverse_index_1$fuel», «$block_reverse_index_3$fuel», decide_eq_false (UInt64.lt_irrefl n), proof]
    exact (next t (by unfold t; omega)).2

theorem build_start (run : IndexRuns (.starts 0 b.np 0 b.np { counted b with pstart := #[] }) out) :
    IndexRuns (.build b) out := by
  obtain ⟨k, next⟩ := run
  obtain ⟨j, cleared⟩ := fill_run b.pcount b.np 0
  obtain ⟨i, pass⟩ := edge_pass (l := zeroCounts b) (b := b) false rfl
  refine ⟨k + j + i + buildCost, fun f bound => ?_⟩
  obtain ⟨d, rfl⟩ := Nat.exists_eq_add_of_le bound
  rw [Nat.add_right_comm]
  let t := k + j + i + d
  have fill := (cleared (t + 1) (by unfold t; omega)).1
  have fillProof := (cleared t (by unfold t; omega)).2
  have scan := (pass (t + 1) (by unfold t; omega)).1
  have scanProof := (pass t (by unfold t; omega)).2
  unfold t at fill fillProof scan scanProof
  unfold buildCost
  constructor
  · rw [indexCode]
    simp only [openR, fill, zeroCounts] at scan ⊢
    rw [scan]
    exact (next (t + 1) (by unfold t; omega)).1
  · simp only [indexFuel, zeroCounts] at scanProof
    simp only [indexFuel, «reverse_index$fuel», «$block_reverse_index_0$fuel», fillProof, Option.bind_eq_bind, Option.bind_some, scanProof]
    exact (next t (by unfold t; omega)).2

end

section

abbrev origin (b : L) (q : UInt64) := offset (edges b) q.toNat

def Starts (b : L) (s : Words) : Prop :=
  ∀ k, k < s.size → s[k]? = some (offset (edges b) k).toUInt64

structure Ranges (b l : L) : Prop where
  source : forward l = forward b
  counts : l.pcount.size = b.np.toNat
  size : l.pstart.size = b.np.toNat + 1
  starts : Starts b l.pstart
  room : l.plist.size = (edges b).length

variable {b l : L} {i total : UInt64}

theorem starts_push {s : Words} (starts : Starts b s) (atEnd : total.toNat = offset (edges b) s.size) :
    Starts b (s.push total) := by
  intro k lt
  rw [Array.size_push] at lt
  rw [Array.getElem?_push]
  split
  · rename_i same
    rw [same, ← atEnd]
    exact congrArg some UInt64.ofNat_toNat.symm
  · exact starts _ (by omega)

theorem ranges_run (fit : Fits b) (same : forward l = forward b)
    (cur : cursors b.np (fun _ => 0) (edges b) l)
    (starts : Starts b l.pstart) (size : l.pstart.size = i.toNat)
    (atEnd : total.toNat = origin b i) (left : Nat) (endAt : i.toNat + left = b.np.toNat) :
    ∃ v, Ranges b v ∧ ∀ out, IndexRuns (.reset 0 b.np v) out →
      IndexRuns (.starts i b.np total b.np l) out := by
  induction left generalizing i l total with
  | zero =>
    have eq := UInt64.toNat_inj.mp endAt
    subst i
    have complete : total.toNat = (edges b).length := atEnd.trans
      (offset_end _ b.np (fun p q mem => (fit.nodes p q mem).2.1))
    refine ⟨allocate l total, ⟨same, cur.1, ?_, ?_, ?_⟩, fun _ => start_done⟩
    · simp [allocate, startNext, size]
    · exact starts_push starts (by rw [size]; exact atEnd)
    · simp [allocate, complete]
  | succ left ih =>
    have lt := UInt64.lt_iff_toNat_lt.mpr (show i.toNat < b.np.toNat by omega)
    have next : (add total (sw l.pcount i)).toNat = origin b (i + 1) := by
      have bound := Nat.lt_of_le_of_lt (offset_bound (edges b) (i.toNat + 1)) fit.size
      change (total + sw l.pcount i).toNat = _
      unfold origin at atEnd ⊢
      rw [UInt64.toNat_add, atEnd, cur.2 i lt, Nat.zero_add, successor lt, ← offset_step]
      exact Nat.mod_eq_of_lt bound
    have nextStarts := starts_push starts (total := total) (by rw [size]; exact atEnd)
    have nextSize : (l.pstart.push total).size = (i + 1).toNat := by
      rw [Array.size_push, size, successor lt]
    obtain ⟨v, ready, run⟩ := ih (l := startNext l total) same cur nextStarts nextSize next
      (by rw [successor lt]; omega)
    exact ⟨v, ready, fun out later => (start_step _ _ _ _ lt).before (run out later)⟩

theorem start_read (fit : Fits b) (layout : Ranges b l) (inRange : i ≤ b.np) :
    (sw l.pstart i).toNat = origin b i := by
  have inside : i.toNat < l.pstart.size := by
    rw [layout.size]
    exact Nat.lt_succ_of_le (UInt64.le_iff_toNat_le.mp inRange)
  rw [word_read, layout.starts _ inside]
  exact Nat.mod_eq_of_lt (Nat.lt_of_le_of_lt (offset_bound _ _) fit.size)

theorem reset_run (fit : Fits b) (layout : Ranges b l)
    (before : ∀ r, r < i → (sw l.pcount r).toNat = origin b r)
    (left : Nat) (endAt : i.toNat + left = b.np.toNat) :
    ∃ v, Ranges b v ∧ cursors b.np (origin b) [] v ∧ ∀ out, IndexRuns (.scan v true) out →
      IndexRuns (.reset i b.np l) out := by
  induction left generalizing i l with
  | zero =>
    have eq := UInt64.toNat_inj.mp endAt
    subst i
    exact ⟨l, layout, ⟨layout.counts, fun q lt => by simpa [parents] using before q lt⟩,
      fun _ run => reset_done run _⟩
  | succ left ih =>
    have lt := UInt64.lt_iff_toNat_lt.mpr (show i.toNat < b.np.toNat by omega)
    have shift := successor lt
    have room : i.toNat < l.pcount.size := by rw [layout.counts]; omega
    have next : Ranges b (resetAt l i) :=
      ⟨layout.source, (setw_size _ _ _).trans layout.counts, layout.size, layout.starts, layout.room⟩
    have extended : ∀ r, r < i + 1 → (sw (resetAt l i).pcount r).toNat = origin b r := by
      intro r earlier
      rw [resetAt, setw_read _ _ _ _ room]
      split
      · rename_i eq
        subst r
        exact start_read fit layout (UInt64.le_of_lt lt)
      · rename_i ne
        rw [← UInt64.toNat_inj] at ne
        rw [UInt64.lt_iff_toNat_lt] at earlier
        exact before _ (UInt64.lt_iff_toNat_lt.mpr (by omega))
    obtain ⟨v, good, cur, run⟩ := ih next extended (by omega)
    exact ⟨v, good, cur, fun out later => (reset_step _ _ _ lt).before (run out later)⟩

theorem index_ready (fit : Fits b) :
    ∃ v, Ranges b v ∧ cursors b.np (origin b) [] v ∧ ∀ out, IndexRuns (.scan v true) out →
      IndexRuns (.build b) out := by
  have same : forward (counted b) = forward b :=
    (replay_preserves false (zeroCounts b) (edges b)).trans rfl
  obtain ⟨l, layout, run⟩ := ranges_run (l := { counted b with pstart := #[] }) (i := 0) (total := 0)
    fit same (count_pass fit) (by simp [Starts]) rfl (by simp [origin, offset_zero]) b.np.toNat (by simp)
  obtain ⟨v, good, cur, resume⟩ := reset_run (i := 0) fit layout (by simp) b.np.toNat (by simp)
  exact ⟨v, good, cur, fun out later => build_start (run out (resume out later))⟩

end

section

-- The parent column retains duplicates and source order within each
-- target's interval. Thus membership follows without any sorting premise.
def Saved (b l : L) (xs : Visits) : Prop :=
  ∀ q k, k < (parents xs q).length → l.plist[origin b q + k]? = (parents xs q)[k]?

variable {b l : L} {xs rest : Visits} {p q : UInt64}

theorem location (b : L) (q : UInt64) (k : Nat) (lt : k < (parents (edges b) q).length) :
    origin b q + k < offset (edges b) (q.toNat + 1) := by
  rw [offset_step]
  exact Nat.add_lt_add_left lt _

theorem separate_slots (b : L) (q r : UInt64) (k j : Nat)
    (one : k < (parents (edges b) q).length) (two : j < (parents (edges b) r).length)
    (same : origin b q + k = origin b r + j) : q = r ∧ k = j := by
  rcases Nat.lt_trichotomy q.toNat r.toNat with lt | eq | gt
  · have before : origin b q + k < origin b r := Nat.lt_of_lt_of_le
      (location b q k one) (offset_mono _ lt)
    omega
  · have eq' := UInt64.toNat_inj.mp eq
    subst r
    exact ⟨rfl, Nat.add_left_cancel same⟩
  · have before : origin b r + j < origin b q := Nat.lt_of_lt_of_le
      (location b r j two) (offset_mono _ gt)
    omega

theorem saved_next (fit : Fits b) (layout : Ranges b l) (cur : cursors b.np (origin b) xs l)
    (saved : Saved b l xs) (whole : xs ++ (p, q) :: rest = edges b) :
    Ranges b (record l true p q) ∧
    cursors b.np (origin b) (xs ++ [(p, q)]) (record l true p q) ∧
    Saved b (record l true p q) (xs ++ [(p, q)]) := by
  have inside := (fit.nodes p q (by rw [← whole]; simp)).2.1
  have slot : (parents xs q).length < (parents (edges b) q).length := by
    rw [← whole, parents_append, List.length_append]
    simp [parents]
  have addr := cur.2 _ inside
  have allocated : (sw l.pcount q).toNat < (edges b).length := by
    rw [addr]
    exact Nat.lt_of_lt_of_le (location b q _ slot) (offset_bound _ _)
  have within : (sw l.pcount q).toNat < l.plist.size := by rwa [layout.room]
  have bound := Nat.lt_of_le_of_lt (Nat.succ_le_of_lt allocated) fit.size
  refine ⟨⟨layout.source, (setw_size _ _ _).trans layout.counts, layout.size, layout.starts,
    (setw_size _ _ _).trans layout.room⟩, record_cursors cur true p inside bound, ?_⟩
  intro r k lt
  have total : k < (parents (edges b) r).length := by
    have suffix : (xs ++ [(p, q)]) ++ rest = edges b := by simpa using whole
    rw [← suffix, parents_append, List.length_append]
    exact Nat.lt_of_lt_of_le lt (Nat.le_add_right _ _)
  simp only [record, ite_true, setw_get _ _ _ _ within, addr, parents_append]
  rw [parents_append, List.length_append] at lt
  by_cases earlier : k < (parents xs r).length
  · rw [List.getElem?_append_left earlier]
    have ne : origin b q + (parents xs q).length ≠ origin b r + k := by
      intro eq
      obtain ⟨rfl, equal⟩ := separate_slots b q r _ _ slot total eq
      omega
    rw [ite_eq_right ne]
    exact saved r k earlier
  · by_cases eq : q = r
    · subst r
      have one : parents [(p, q)] q = [p] := by simp [parents]
      rw [one, List.length_singleton] at lt
      have equal : k = (parents xs q).length := by omega
      rw [equal, one, List.getElem?_append_right (Nat.le_refl _), Nat.sub_self, ite_eq_left rfl]
      rfl
    · have empty : parents [(p, q)] r = [] := by simp [parents, eq]
      rw [empty, List.length_nil, Nat.add_zero] at lt
      exact (earlier lt).elim

theorem stored (fit : Fits b) (layout : Ranges b l)
    (cur : cursors b.np (origin b) xs l) (saved : Saved b l xs) (whole : xs ++ rest = edges b) :
    Ranges b (replay true l rest) ∧ Saved b (replay true l rest) (edges b) := by
  induction rest generalizing l xs with
  | nil =>
    rw [List.append_nil] at whole
    subst xs
    exact ⟨layout, saved⟩
  | cons e tail ih =>
    obtain ⟨p, q⟩ := e
    obtain ⟨next, cursor, inserted⟩ := saved_next fit layout cur saved whole
    exact ih next cursor inserted (by simpa using whole)

theorem emitted_index (fit : Fits b) :
    ∃ l, IndexRuns (.build b) l ∧ Ranges b l ∧ Saved b l (edges b) := by
  obtain ⟨v, layout, cur, run⟩ := index_ready fit
  exact ⟨replay true v (edges b), run _ (edge_pass _ layout.source),
    stored (rest := edges b) fit layout cur (by simp [Saved, parents]) rfl⟩

end

section

variable {b l : L} {p q : UInt64}

theorem ranges_bounds (fit : Fits b) (layout : Ranges b l) (aq : active b q) :
    (first l q).toNat = origin b q ∧
    (limit l q).toNat = origin b q + (parents (edges b) q).length := by
  have step : (inc q).toNat = q.toNat + 1 := successor aq.1
  have next : inc q ≤ b.np := by
    rw [UInt64.le_iff_toNat_le, step]
    exact UInt64.lt_iff_toNat_lt.mp aq.1
  refine ⟨start_read fit layout (UInt64.le_of_lt aq.1), ?_⟩
  unfold limit
  rw [start_read fit layout next, origin, step, offset_step]

theorem ranges_mem (fit : Fits b) (layout : Ranges b l) (saved : Saved b l (edges b))
    (aq : active b q) :
    (∃ j, range l q j ∧ sw l.plist j = p) ↔ (p, q) ∈ edges b := by
  obtain ⟨lo, hi⟩ := ranges_bounds fit layout aq
  rw [← parents_mem, List.mem_iff_getElem?]
  constructor
  · rintro ⟨j, ⟨lower, upper⟩, eq⟩
    rw [UInt64.le_iff_toNat_le, lo] at lower
    rw [UInt64.lt_iff_toNat_lt, hi] at upper
    let k := j.toNat - origin b q
    have less : k < (parents (edges b) q).length := by unfold k; omega
    refine ⟨k, ?_⟩
    have value := saved q k less
    rw [show origin b q + k = j.toNat by unfold k; omega] at value
    rw [word_read, value, List.getElem?_eq_getElem less] at eq
    rw [List.getElem?_eq_getElem less]
    exact congrArg some eq
  · rintro ⟨k, hit⟩
    have less := (List.getElem?_eq_some_iff.mp hit).choose
    have fitWord : origin b q + k < UInt64.size :=
      Nat.lt_of_lt_of_le (location b q k less)
        (Nat.le_trans (offset_bound _ _) (Nat.le_of_lt fit.size))
    let j := (origin b q + k).toUInt64
    have pos : j.toNat = origin b q + k := Nat.mod_eq_of_lt fitWord
    refine ⟨j, ⟨?_, ?_⟩, ?_⟩
    · rw [UInt64.le_iff_toNat_le, lo, pos]
      omega
    · rw [UInt64.lt_iff_toNat_lt, hi, pos]
      omega
    · rw [word_read, pos, saved q k less, hit]
      rfl

theorem same_active (layout : Ranges b l) : active l q ↔ active b q := by
  change active (forward l) q ↔ active (forward b) q
  rw [layout.source]

theorem same_row (layout : Ranges b l) (p c : UInt64) : row l l p c ↔ row b b p c := by
  change row (forward l) (forward l) p c ↔ row (forward b) (forward b) p c
  rw [layout.source]

structure Packed (g : Network) (b : L) : Prop where
  capacity : budget b < UInt64.size
  rows : b.rrow.size = b.np.toNat * b.nc.toNat
  flags : b.queued.size = b.np.toNat
  clear : ∀ p, active b p → sbool b.queued p = false
  direct : ∀ p c, g.direct p c ↔ row b b p c
  edgesFit : Fits b
  edge : ∀ p q, g.edge p q ↔ (p, q) ∈ edges b

theorem indexed_input {g : Network} (packed : Packed g b) (layout : Ranges b l)
    (saved : Saved b l (edges b)) : Input g l := by
  have fits := packed.edgesFit
  have np := congrArg L.np layout.source
  have nc := congrArg L.nc layout.source
  have rowEq := congrArg L.rrow layout.source
  have flags := congrArg L.queued layout.source
  change l.np = b.np at np
  change l.nc = b.nc at nc
  change l.rrow = b.rrow at rowEq
  change l.queued = b.queued at flags
  constructor
  · rw [np, nc]; exact packed.capacity
  · rw [np, nc, rowEq]; exact packed.rows
  · rw [np, flags]; exact packed.flags
  · intro p ap
    rw [flags]
    exact packed.clear p ((same_active layout).mp ap)
  · exact fun p c => (packed.direct p c).trans (same_row layout p c).symm
  · intro q aq
    have activeQ := (same_active layout).mp aq
    change (q + 1).toNat < _
    rw [successor activeQ.1, layout.size]
    exact Nat.succ_lt_succ (UInt64.lt_iff_toNat_lt.mp activeQ.1)
  · intro q aq
    obtain ⟨lo, hi⟩ := ranges_bounds fits layout ((same_active layout).mp aq)
    rw [UInt64.le_iff_toNat_le, lo, hi]
    exact Nat.le_add_right _ _
  · intro q aq
    have hi := (ranges_bounds fits layout ((same_active layout).mp aq)).2
    rw [hi, layout.room, origin, ← offset_step]
    exact offset_bound _ _
  · intro q j aq range
    have found := (ranges_mem (p := sw l.plist j) fits layout saved ((same_active layout).mp aq)).mp
      ⟨j, range, rfl⟩
    exact (same_active layout).mpr (fits.nodes _ _ found).1
  · intro p q
    rw [packed.edge, same_active layout]
    constructor
    · intro mem
      have activeQ := (fits.nodes _ _ mem).2
      exact ⟨activeQ, (ranges_mem fits layout saved activeQ).mpr mem⟩
    · rintro ⟨activeQ, found⟩
      exact (ranges_mem fits layout saved activeQ).mp found

end

section

variable {b l : L} {p q j : UInt64}

theorem targets_mem (b : L) (p r q : UInt64) (n : Nat) (small : n ≤ (edgeCount b p).toNat) :
    (r, q) ∈ targets b p n ↔
      r = p ∧ ∃ j : UInt64, j.toNat < n ∧ child b p j = q ∧ q ≠ Vesper.none := by
  induction n with
  | zero => simp [targets]
  | succ n ih =>
    have fitting : n.toUInt64.toNat = n :=
      Nat.mod_eq_of_lt (Nat.lt_of_lt_of_le (Nat.lt_of_succ_le small)
        (Nat.le_of_lt (UInt64.toNat_lt _)))
    rw [targets, List.mem_append, ih (Nat.le_of_succ_le small)]
    constructor
    · rintro (⟨eq, j, lt, hit, live⟩ | last)
      · exact ⟨eq, j, Nat.lt_succ_of_lt lt, hit, live⟩
      · split at last
        · contradiction
        · rename_i ne
          cases List.mem_singleton.mp last
          exact ⟨rfl, n.toUInt64, by omega, rfl, ne⟩
    · rintro ⟨rfl, j, lt, hit, live⟩
      by_cases eq : j.toNat = n
      · have same := UInt64.toNat_inj.mp (eq.trans fitting.symm)
        subst j
        exact Or.inr (by simp [hit, live])
      · exact Or.inl ⟨rfl, j, by omega, hit, live⟩

theorem visits_mem (b : L) (p q : UInt64) (n : Nat) (small : n ≤ b.np.toNat) :
    (p, q) ∈ visits b n ↔ p.toNat < n ∧ sbool b.hasn p = true ∧
      ∃ j, j < edgeCount b p ∧ child b p j = q ∧ q ≠ Vesper.none := by
  induction n with
  | zero => simp [visits]
  | succ n ih =>
    have fitting : n.toUInt64.toNat = n :=
      Nat.mod_eq_of_lt (Nat.lt_of_lt_of_le (Nat.lt_of_succ_le small)
        (Nat.le_of_lt (UInt64.toNat_lt _)))
    rw [visits, List.mem_append, ih (Nat.le_of_succ_le small)]
    constructor
    · rintro (⟨lt, prev⟩ | last)
      · exact ⟨Nat.lt_succ_of_lt lt, prev⟩
      · split at last
        · rename_i active
          obtain ⟨rfl, j, lower, hit, live⟩ := (targets_mem _ _ _ _ _ (Nat.le_refl _)).mp last
          exact ⟨by omega, active, j, UInt64.lt_iff_toNat_lt.mpr lower, hit, live⟩
        · contradiction
    · rintro ⟨lt, active, j, lower, hit, live⟩
      by_cases eq : p.toNat = n
      · have same := UInt64.toNat_inj.mp (eq.trans fitting.symm)
        subst p
        right
        rw [ite_eq_left active]
        exact (targets_mem _ _ _ _ _ (Nat.le_refl _)).mpr
          ⟨rfl, j, UInt64.lt_iff_toNat_lt.mp lower, hit, live⟩
      · exact Or.inl ⟨by omega, active, j, lower, hit, live⟩

theorem edges_mem (b : L) (p q : UInt64) :
    (p, q) ∈ edges b ↔ active b p ∧ ∃ j, j < edgeCount b p ∧ child b p j = q ∧ q ≠ Vesper.none := by
  rw [edges, visits_mem _ _ _ _ (Nat.le_refl _), active, UInt64.lt_iff_toNat_lt, and_assoc]

theorem resolve_child (b : L) (e : UInt64) :
    let t := sw b.pof (dep b (sw b.ea e)).name
    edge_target b e = if t ≠ Vesper.none ∧ sbool b.hasn t = true then t else Vesper.none := by
  simp only [edge_target, «$block_edge_target_0», «$block_edge_target_1», «$block_edge_target_2»,
    «$block_edge_target_3», «$block_edge_target_4», «$block_edge_target_6», bne_iff_ne]
  split <;> split <;> simp_all

theorem active_child (size : b.hasn.size = b.np.toNat) (hit : child b p j = q)
    (found : q ≠ Vesper.none) : active b q := by
  rw [child, resolve_child] at hit
  split at hit
  · rename_i valid
    rw [← hit]
    refine ⟨?_, valid.2⟩
    apply UInt64.lt_iff_toNat_lt.mpr
    rw [← size]
    have present := valid.2
    rw [bit_read] at present
    apply Classical.byContradiction
    intro missing
    rw [Array.getElem?_eq_none (Nat.le_of_not_gt missing)] at present
    contradiction
  · exact (found hit.symm).elim

end

section

-- Raw forward table interpretation. Each node stores a dependency run
-- followed by a native-edge run, which is irrelevant to this closure.
def dependencyStart (b : L) (p : UInt64) : UInt64 :=
  b.nfirst[p.toNat * nodeStride.toNat]?.getD 0

def degree (b : L) (p : UInt64) : UInt64 :=
  b.nfirst[p.toNat * nodeStride.toNat + 1]?.getD 0

def Slot (b : L) (p j : UInt64) (d : Dep) : Prop :=
  ∃ k : UInt64, b.ea[(dependencyStart b p).toNat + j.toNat]? = some k ∧ b.deps[k.toNat]? = some d

def outgoing (b : L) (p q : UInt64) : Prop :=
  active b p ∧ active b q ∧ ∃ j d, j < degree b p ∧ Slot b p j d ∧ b.pof[d.name.toNat]? = some q

def slots (b : L) : Nat → Nat
  | 0 => 0
  | n + 1 => slots b n + if sbool b.hasn n.toUInt64 then (degree b n.toUInt64).toNat else 0

structure Table (b : L) : Prop where
  flags : b.hasn.size = b.np.toNat
  layout : b.nfirst.size = b.np.toNat * nodeStride.toNat
  words : b.nfirst.size < UInt64.size
  runs : slots b b.np.toNat ≤ b.ea.size
  extent : b.ea.size < UInt64.size
  links : ∀ p j, active b p → j < degree b p → ∃ d, Slot b p j d ∧ d.name.toNat < b.pof.size

variable {b : L} {p q j : UInt64}

theorem span_fields (table : Table b) (ap : active b p) :
    beginEdge b p = dependencyStart b p ∧ edgeCount b p = degree b p := by
  have last := Nat.mul_le_mul_right nodeStride.toNat (Nat.succ_le_of_lt (UInt64.lt_iff_toNat_lt.mp ap.1))
  rw [Nat.succ_mul, ← table.layout] at last
  have width : nodeStride.toNat = 4 := rfl
  have words := table.words
  have first : (mul p nodeStride).toNat = p.toNat * nodeStride.toNat := by
    change (p * nodeStride).toNat = _
    rw [UInt64.toNat_mul]
    exact Nat.mod_eq_of_lt (show p.toNat * nodeStride.toNat < UInt64.size by omega)
  have second : (inc (mul p nodeStride)).toNat = p.toNat * nodeStride.toNat + 1 := by
    change (mul p nodeStride + 1).toNat = _
    rw [UInt64.toNat_add, UInt64.toNat_one, first]
    exact Nat.mod_eq_of_lt (show p.toNat * nodeStride.toNat + 1 < UInt64.size by omega)
  simp only [beginEdge, edgeCount, word_read, first, second, dependencyStart, degree, and_self]

theorem slot_read (table : Table b) (ap : active b p) {d : Dep} (slot : Slot b p j d) :
    dep b (sw b.ea (add (beginEdge b p) j)) = d := by
  obtain ⟨k, read, item⟩ := slot
  have fit := Nat.lt_trans (Array.getElem?_eq_some_iff.mp read).choose table.extent
  rw [(span_fields table ap).1, word_read]
  have exactIndex : (add (dependencyStart b p) j).toNat =
      (dependencyStart b p).toNat + j.toNat := by
    change (dependencyStart b p + j).toNat = _
    rw [UInt64.toNat_add, Nat.mod_eq_of_lt fit]
  rw [exactIndex, read]
  change dep b k = d
  simp [dep, item]

theorem actual_edges (table : Table b) (p q : UInt64) :
    (p, q) ∈ edges b ↔ outgoing b p q := by
  rw [edges_mem]
  constructor
  · rintro ⟨ap, j, lt, hit, found⟩
    have aq := active_child table.flags hit found
    rw [(span_fields table ap).2] at lt
    obtain ⟨d, slot, bound⟩ := table.links p j ap lt
    refine ⟨ap, aq, j, d, lt, slot, ?_⟩
    rw [child, resolve_child, slot_read table ap slot] at hit
    split at hit
    · rw [word_read, Array.getElem?_eq_getElem bound] at hit
      rw [Array.getElem?_eq_getElem bound]
      exact congrArg some hit
    · exact (found hit.symm).elim
  · rintro ⟨ap, aq, j, d, lt, slot, lookup⟩
    have found : q ≠ Vesper.none := by
      intro eq
      have less := UInt64.lt_iff_toNat_lt.mp aq.1
      rw [eq] at less
      have top : Vesper.none.toNat + 1 = UInt64.size := rfl
      have bound := UInt64.toNat_lt b.np
      unfold UInt64.size at top
      omega
    refine ⟨ap, j, by rwa [(span_fields table ap).2], ?_, found⟩
    rw [child, resolve_child, slot_read table ap slot]
    have read : sw b.pof d.name = q := by rw [word_read, lookup]; rfl
    simp [read, found, aq.2]

theorem targets_size (b : L) (p : UInt64) (n : Nat) : (targets b p n).length ≤ n := by
  induction n with
  | zero => exact Nat.le_refl _
  | succ n ih =>
    rw [targets, List.length_append]
    split <;> simp <;> omega

theorem visit_size (table : Table b) (n : Nat) (bound : n ≤ b.np.toNat) :
    (visits b n).length ≤ slots b n := by
  induction n with
  | zero => exact Nat.le_refl _
  | succ n ih =>
    have earlier := ih (Nat.le_of_succ_le bound)
    have fit : n.toUInt64.toNat = n :=
      Nat.mod_eq_of_lt (Nat.lt_trans bound (UInt64.toNat_lt b.np))
    rw [visits, List.length_append, slots]
    apply Nat.add_le_add earlier
    split
    · rename_i hit
      have ap : active b n.toUInt64 :=
        ⟨UInt64.lt_iff_toNat_lt.mpr (by omega), hit⟩
      rw [(span_fields table ap).2]
      exact targets_size _ _ _
    · exact Nat.le_refl _

theorem table_fits (table : Table b) : Fits b := by
  refine ⟨Nat.lt_of_le_of_lt (visit_size table _ (Nat.le_refl _))
    (Nat.lt_of_le_of_lt table.runs table.extent), ?_⟩
  intro p q mem
  obtain ⟨ap, aq, _⟩ := (actual_edges table p q).mp mem
  exact ⟨ap, aq⟩

end

section

-- The forward graph supplies the active node spans and dependency
-- records. Derive every premise about reverse offsets and parent lists.
structure ForwardInput (g : Network) (b : L) : Prop where
  table : Table b
  capacity : budget b < UInt64.size
  rows : b.rrow.size = b.np.toNat * b.nc.toNat
  flags : b.queued.size = b.np.toNat
  clear : ∀ p, active b p → sbool b.queued p = false
  direct : ∀ p c, g.direct p c ↔ row b b p c
  edge : ∀ p q, g.edge p q ↔ outgoing b p q

variable {g : Network} {b l : L}

theorem forward_input (input : ForwardInput g b) :
    ∃ l, IndexRuns (.build b) l ∧ Ranges b l ∧ Input g l := by
  have fits := table_fits input.table
  obtain ⟨v, run, layout, saved⟩ := emitted_index fits
  have packed : Packed g b :=
    ⟨input.capacity, input.rows, input.flags, input.clear, input.direct, fits,
      fun p q => (input.edge p q).trans (actual_edges input.table p q).symm⟩
  exact ⟨v, run, layout, indexed_input packed layout saved⟩

theorem scratch_index (layout : Ranges b l) (ready : Scratch b) : Scratch l := by
  have marks := congrArg L.marks layout.source
  have columns := congrArg L.clist layout.source
  have nc := congrArg L.nc layout.source
  change l.marks = b.marks at marks
  change l.clist = b.clist at columns
  change l.nc = b.nc at nc
  constructor
  · rw [marks]; exact ready.empty
  · rw [marks]; exact ready.limit
  · rw [columns, nc]; exact ready.columns

theorem span_index (layout : Ranges b l) {x : Span} (valid : ValidSpan b x) : ValidSpan l x := by
  have marks := congrArg L.marks layout.source
  have ids := congrArg L.ids layout.source
  change l.marks = b.marks at marks
  change l.ids = b.ids at ids
  constructor
  · rw [ids]; exact valid.extent
  · rw [ids]; exact valid.limit
  · simp only [member, seen, ids, marks]
    exact valid.targets

def Spans.indexed (s : Spans g b) (layout : Ranges b l) : Spans g l where
  node := s.node
  edge := s.edge
  ceilings := fun p ap => span_index layout (s.ceilings p ((same_active layout).mp ap))
  budgets := fun p q e => span_index layout (s.budgets p q e)
  package := by
    intro p c ap lt
    change member (forward l) _ (sw (forward l).clist c) ↔ _
    change c < (forward l).nc at lt
    rw [layout.source] at lt ⊢
    exact s.package _ _ ((same_active layout).mp ap) lt
  dependency := by
    intro p q c e lt
    change member (forward l) _ (sw (forward l).clist c) ↔ _
    change c < (forward l).nc at lt
    rw [layout.source] at lt ⊢
    exact s.dependency _ _ _ e lt

theorem indexed_ceiling (input : ForwardInput g b) (ready : Scratch b) (s : Spans g b) :
    ∃ l v, IndexRuns (.build b) l ∧ Runs (.entry l) v ∧
      (∀ p c, row b v p c ↔ Uses g p c) ∧
      (CheckedSpans s v ↔ ∃ solution, Checked g solution) := by
  obtain ⟨l, index, layout, valid⟩ := forward_input input
  obtain ⟨v, run, checked⟩ := packed_ceiling valid (scratch_index layout ready) (s.indexed layout)
  obtain ⟨u, other, _, _, rows⟩ := emitted_closure valid
  have same := other.unique run
  subst u
  refine ⟨l, v, index, run, ?_, ?_⟩
  · intro p c
    change row (forward b) v p c ↔ _
    rw [← layout.source]
    exact rows p c
  · unfold CheckedSpans at checked ⊢
    simp only [same_active layout] at checked
    exact checked

end

section

-- Selection ends at the diagnostic boundary. Keep the full projected
-- state so callers can distinguish a skipped scan from an empty report.
def collector (f : Nat) (v : L) (base start count : UInt64) :=
  execute f (.compare v base start count)

def NodeRun (v : L) (p : UInt64) (out : L) : Prop :=
  (∃ k, ∀ f, openN (collector (f + k)) v p = ((), out)) ∧
  ∃ k, ∀ f, «check_node$fuel» (f + k) v p = some ((), out)

def EdgeRun (v : L) (name e : UInt64) (out : L) : Prop :=
  (∃ k, ∀ f, openE (collector (f + k)) v name e = ((), out)) ∧
  ∃ k, ∀ f, «check_edge$fuel» (f + k) v name e = some ((), out)

def ceilingSpan (m : Man) : Span := ⟨m.ceil_at, m.ceil_n⟩
def budgetSpan (d : Dep) : Span := ⟨d.eff_at, d.eff_n⟩

abbrev skipMaskCost : Nat := 3
abbrev callMaskCost : Nat := 4

variable {b v out : L} {p q e : UInt64} {m : Man} {d : Dep}

theorem inactive_node (skip : sbool v.hasn p = false) : NodeRun v p v := by
  refine ⟨⟨0, fun _ => ?_⟩, skipMaskCost, fun f => ?_⟩
  · simp only [openN, skip]
    rfl
  · simp only [«check_node$fuel», «$block_check_node_0$fuel», «$block_check_node_1$fuel», skip]
    rfl

theorem inactive_edge (name : UInt64) (skip : edge_target v e = Vesper.none) :
    EdgeRun v name e v := by
  refine ⟨⟨0, fun _ => ?_⟩, skipMaskCost, fun f => ?_⟩
  · simp only [openE, skip, beq_self_eq_true]
    rfl
  · simp only [«check_edge$fuel», «$block_check_edge_0$fuel», «$block_check_edge_1$fuel»,
      skip, beq_self_eq_true]
    rfl

theorem node_call (ap : active v p) (read : man v (sw v.psel p) = m)
    (run : Runs (.compare v (mul p v.nc) m.ceil_at m.ceil_n) out) :
    NodeRun v p out := by
  obtain ⟨a, code⟩ := run.code
  obtain ⟨b, proof⟩ := run.proof
  refine ⟨⟨a, fun f => ?_⟩, b + callMaskCost, fun f => ?_⟩
  · simp only [openN, ap.2, read, collector, code]
    rfl
  · simp only [fuel] at proof
    rw [← Nat.add_assoc]
    simp only [«check_node$fuel», «$block_check_node_0$fuel», «$block_check_node_2$fuel»,
      «$block_check_node_3$fuel», ap.2, read, proof]
    rfl

theorem edge_call (name : UInt64) (target : edge_target v e = q) (live : q ≠ Vesper.none)
    (read : dep v (sw v.ea e) = d)
    (run : Runs (.compare v (mul q v.nc) d.eff_at d.eff_n) out) :
    EdgeRun v name e out := by
  obtain ⟨a, code⟩ := run.code
  obtain ⟨b, proof⟩ := run.proof
  refine ⟨⟨a, fun f => ?_⟩, b + callMaskCost, fun f => ?_⟩
  · simp only [openE, target, beq_eq_false_iff_ne.mpr live, read, collector, code]
    rfl
  · simp only [fuel] at proof
    rw [← Nat.add_assoc]
    simp only [«check_edge$fuel», «$block_check_edge_0$fuel», «$block_check_edge_2$fuel»,
      «$block_check_edge_3$fuel», target, beq_eq_false_iff_ne.mpr live, read, proof]
    rfl

theorem NodeRun.unique {u : L} (first : NodeRun v p u) (second : NodeRun v p out) : u = out := by
  obtain ⟨i, run⟩ := first.1
  obtain ⟨j, other⟩ := second.1
  have lhs := run j
  rw [Nat.add_comm] at lhs
  exact congrArg Prod.snd (lhs.symm.trans (other i))

theorem EdgeRun.unique {name : UInt64} {u : L} (first : EdgeRun v name e u)
    (second : EdgeRun v name e out) : u = out := by
  obtain ⟨i, run⟩ := first.1
  obtain ⟨j, other⟩ := second.1
  have lhs := run j
  rw [Nat.add_comm] at lhs
  exact congrArg Prod.snd (lhs.symm.trans (other i))

end

section

-- Resolution of a name may be missing, or may select a package that
-- is not active. Only live occurrences carry a budget obligation.
def Selected (b : L) (p : UInt64) (m : Man) : Prop :=
  ∃ i : UInt64, b.psel[p.toNat]? = some i ∧ b.mans[i.toNat]? = some m

def Link (b : L) (p q j : UInt64) (d : Dep) : Prop :=
  active b p ∧ active b q ∧ j < degree b p ∧ Slot b p j d ∧ b.pof[d.name.toNat]? = some q

def declarationGraph (b : L) : Network where
  edge := outgoing b
  direct := row b b
  ceiling := fun p c => ∀ m, Selected b p m → member b (ceilingSpan m) (sw b.clist c)
  budget := fun p q c => ∀ j d, Link b p q j d → member b (budgetSpan d) (sw b.clist c)

structure Declarations (b : L) : Prop where
  table : Table b
  capacity : budget b < UInt64.size
  rows : b.rrow.size = b.np.toNat * b.nc.toNat
  flags : b.queued.size = b.np.toNat
  clear : ∀ p, active b p → sbool b.queued p = false
  scratch : Scratch b
  packages : ∀ p, active b p → ∃ m, Selected b p m
  ceilings : ∀ p m, active b p → Selected b p m → ValidSpan b (ceilingSpan m)
  budgets : ∀ p q j d, Link b p q j d → ValidSpan b (budgetSpan d)

def dataView (b : L) := fixed (forward b)

variable {b v l : L} {p q j : UInt64} {m : Man} {d : Dep}

theorem declaration_input (ok : Declarations b) : ForwardInput (declarationGraph b) b :=
  ⟨ok.table, ok.capacity, ok.rows, ok.flags, ok.clear, fun _ _ => Iff.rfl, fun _ _ => Iff.rfl⟩

theorem view_eq (layout : Ranges b l) (frame : fixed v = fixed l) :
    dataView v = dataView b := by
  change forward (fixed v) = fixed (forward b)
  rw [frame]
  exact congrArg fixed layout.source

theorem manifest_read (view : dataView v = dataView b) (selected : Selected b p m) :
    man v (sw v.psel p) = m := by
  change man (dataView v) (sw (dataView v).psel p) = m
  rw [view]
  obtain ⟨i, read, selected⟩ := selected
  change man b (sw b.psel p) = m
  rw [word_read, read]
  change man b i = m
  simp [man, selected]

theorem live_name (aq : active b q) : q ≠ Vesper.none := by
  intro eq
  have less := UInt64.lt_iff_toNat_lt.mp aq.1
  rw [eq] at less
  have top : Vesper.none.toNat + 1 = UInt64.size := rfl
  have bound := UInt64.toNat_lt b.np
  unfold UInt64.size at top
  omega

def addressOf (b : L) (p j : UInt64) := add (beginEdge b p) j

theorem selected_dependency (table : Table b) (view : dataView v = dataView b)
    (link : Link b p q j d) :
    dep v (sw v.ea (addressOf v p j)) = d ∧ edge_target v (addressOf v p j) = q := by
  change dep (dataView v) (sw (dataView v).ea (addressOf (dataView v) p j)) = d ∧
    edge_target (dataView v) (addressOf (dataView v) p j) = q
  rw [view]
  change dep b (sw b.ea (addressOf b p j)) = d ∧ edge_target b (addressOf b p j) = q
  have record := slot_read table link.1 link.2.2.2.1
  have name : sw b.pof d.name = q := by rw [word_read, link.2.2.2.2]; rfl
  refine ⟨record, ?_⟩
  rw [resolve_child, addressOf, record, name]
  simp [live_name link.2.1, link.2.1.2]

theorem live_link (table : Table b) (view : dataView v = dataView b)
    (ap : active b p) (lt : j < edgeCount v p)
    (hit : edge_target v (addressOf v p j) ≠ Vesper.none) :
    ∃ q d, Link b p q j d := by
  change j < edgeCount (dataView v) p at lt
  change edge_target (dataView v) (addressOf (dataView v) p j) ≠ Vesper.none at hit
  rw [view] at lt hit
  change j < edgeCount b p at lt
  change child b p j ≠ Vesper.none at hit
  have aq := active_child (p := p) (j := j) table.flags rfl hit
  rw [(span_fields table ap).2] at lt
  obtain ⟨d, slot, bound⟩ := table.links p j ap lt
  refine ⟨_, d, ap, aq, lt, slot, ?_⟩
  rw [child, resolve_child, slot_read table ap slot] at hit ⊢
  split
  · rw [word_read, Array.getElem?_eq_getElem bound]
    rfl
  · rename_i fail
    rw [ite_eq_right fail] at hit
    contradiction

end

section

variable {b v : L} {p q j : UInt64} {m : Man} {d : Dep}

theorem view_span (view : dataView v = dataView b) {x : Span}
    (valid : ValidSpan b x) : ValidSpan v x := by
  have marks := congrArg L.marks view
  have ids := congrArg L.ids view
  change v.marks = b.marks at marks
  change v.ids = b.ids at ids
  constructor
  · rw [ids]; exact valid.extent
  · rw [ids]; exact valid.limit
  · simp only [member, seen, ids, marks]
    exact valid.targets

theorem view_scratch (view : dataView v = dataView b) (ready : Scratch b) : Scratch v := by
  have marks := congrArg L.marks view
  have columns := congrArg L.clist view
  have nc := congrArg L.nc view
  change v.marks = b.marks at marks
  change v.clist = b.clist at columns
  change v.nc = b.nc at nc
  constructor
  · rw [marks]; exact ready.empty
  · rw [marks]; exact ready.limit
  · rw [columns, nc]; exact ready.columns

theorem view_active (view : dataView v = dataView b) : active v p ↔ active b p := by
  change active (dataView v) p ↔ active (dataView b) p
  rw [view]

theorem view_accept (view : dataView v = dataView b) (ready : Scratch b)
    {x : Span} (valid : ValidSpan b x) (ap : active b p) :
    accepted v (mul p v.nc) x ↔ ∀ c, row b v p c → member b x (sw b.clist c) := by
  have width := congrArg L.nc view
  have ids := congrArg L.ids view
  have columns := congrArg L.clist view
  change v.nc = b.nc at width
  change v.ids = b.ids at ids
  change v.clist = b.clist at columns
  rw [mask_exact (view_span view valid) (view_scratch view ready)]
  simp only [width, columns, member, seen, ids]
  exact ⟨fun h c bit => h c bit.2.1 bit.2.2, fun h c lt bit => h c ⟨ap, lt, bit⟩⟩

theorem selected_ceiling (ok : Declarations b) (view : dataView v = dataView b)
    (ap : active b p) (selected : Selected b p m) :
    NodeRun v p { v with work := #[] } ↔
      ∀ c, row b v p c → member b (ceilingSpan m) (sw b.clist c) := by
  have valid := ok.ceilings _ _ ap selected
  have scan := emitted_mask (view_span view valid) (view_scratch view ok.scratch) (mul p v.nc)
  have present := (view_active view).mpr ap
  have read := manifest_read view selected
  rw [← view_accept view ok.scratch valid ap]
  constructor
  · intro success
    have same := (node_call present read scan).unique success
    rwa [same] at scan
  · exact node_call present read

theorem selected_budget (ok : Declarations b) (view : dataView v = dataView b)
    (link : Link b p q j d) (name : UInt64) :
    EdgeRun v name (addressOf v p j) { v with work := #[] } ↔
      ∀ c, row b v q c → member b (budgetSpan d) (sw b.clist c) := by
  have valid := ok.budgets _ _ _ _ link
  have scan := emitted_mask (view_span view valid) (view_scratch view ok.scratch) (mul q v.nc)
  obtain ⟨read, target⟩ := selected_dependency ok.table view link
  rw [← view_accept view ok.scratch valid link.2.1]
  constructor
  · intro success
    have same := (edge_call name target (live_name link.2.1) read scan).unique success
    rwa [same] at scan
  · exact edge_call name target (live_name link.2.1) read

-- Quantify over the actual slots, not just distinct package pairs.
-- Different declarations for the same endpoints must all accept.
def Decisions (v : L) : Prop :=
  ∀ p, active v p →
    NodeRun v p { v with work := #[] } ∧
    ∀ j, j < edgeCount v p → edge_target v (addressOf v p j) ≠ Vesper.none →
      EdgeRun v (man v (sw v.psel p)).name (addressOf v p j) { v with work := #[] }

theorem decisions_iff (ok : Declarations b) (view : dataView v = dataView b)
    (rows : ∀ p c, row b v p c ↔ Uses (declarationGraph b) p c) :
    Decisions v ↔ ∃ solution, Checked (declarationGraph b) solution := by
  rw [ceiling_exact]
  constructor
  · intro all
    constructor
    · intro p c used m selected
      have bit := (rows p c).mpr used
      have pass := (all p ((view_active view).mpr bit.1)).1
      exact (selected_ceiling ok view bit.1 selected).mp pass c bit
    · intro p q c _ used j d link
      obtain ⟨_, target⟩ := selected_dependency ok.table view link
      have lt : j < edgeCount v p := by
        change j < edgeCount (dataView v) p
        rw [view]
        change j < edgeCount b p
        rw [(span_fields ok.table link.1).2]
        exact link.2.2.1
      have found : edge_target v (addressOf v p j) ≠ Vesper.none := by
        rw [target]
        exact live_name link.2.1
      have pass := (all p ((view_active view).mpr link.1)).2 j lt found
      exact (selected_budget ok view link _).mp pass c ((rows q c).mpr used)
  · rintro ⟨nodes, edges⟩ p present
    have ap := (view_active view).mp present
    obtain ⟨m, selected⟩ := ok.packages p ap
    constructor
    · exact (selected_ceiling ok view ap selected).mpr
        (fun c bit => nodes p c ((rows p c).mp bit) m selected)
    · intro j lt found
      obtain ⟨q, d, link⟩ := live_link ok.table view ap lt found
      have edge : outgoing b p q := ⟨ap, link.2.1, j, d, link.2.2⟩
      exact (selected_budget ok view link _).mpr
        (fun c bit => edges p q c edge ((rows q c).mp bit) j d link)

theorem table_decision (ok : Declarations b) :
    ∃ l v, IndexRuns (.build b) l ∧ Runs (.entry l) v ∧
      (∀ p c, row b v p c ↔ Uses (declarationGraph b) p c) ∧
      (Decisions v ↔ ∃ solution, Checked (declarationGraph b) solution) := by
  obtain ⟨l, index, layout, valid⟩ := forward_input (declaration_input ok)
  obtain ⟨v, run, frame, _, rows⟩ := emitted_closure valid
  have exactRows : ∀ p c, row b v p c ↔ Uses (declarationGraph b) p c := by
    intro p c
    change row (forward b) v p c ↔ _
    rw [← layout.source]
    exact rows p c
  exact ⟨l, v, index, run, exactRows, decisions_iff ok (view_eq layout frame) exactRows⟩

end

section


-- Simultaneous convergence of a region and its generated companion.
-- The two thresholds need not agree.
structure Both {α : Type} (run : Nat → α) (check : Nat → Option α) (value : α) : Prop where
  code : ∃ k, ∀ f, run (f + k) = value
  proof : ∃ k, ∀ f, check (f + k) = some value

def rangeLoop : Nat → UInt64 → UInt64 → L → UInt64 → Unit × L
  | 0 => fun _ _ _ _ => default
  | f + 1 => openG1 (rangeLoop f)

def putLoop : Nat → UInt64 → UInt64 → L → String → Unit × L
  | 0 => fun _ _ _ _ => default
  | f + 1 => openP1 (putLoop f)

def writeRange (f : Nat) := openG (rangeLoop f)
def writeId (f : Nat) := openD (writeRange f)
def writeText (f : Nat) := openP (putLoop f)

abbrev rangeCost : Nat := 3
abbrev putCost : Nat := 5
abbrev bytesEndCost : Nat := 2
abbrev bytesEntryCost : Nat := 2

theorem range_loop (i n : UInt64) (b : L) (off : UInt64) :
    ∃ pool : Array UInt8, b.pool.toList <+: pool.toList ∧ Both (fun f => rangeLoop f i n b off)
      (fun f => «$block_put_range_1$fuel» f i n b off) ((), { b with pool }) := by
  by_cases lt : i < n
  · let more := { b with pool := b.pool.push (gb b (add off i)) }
    have pushed : b.pool.toList <+: more.pool.toList := by
      simp [more]
    obtain ⟨pool, kept, ⟨k, run⟩, j, check⟩ := range_loop (i + 1) n more off
    refine ⟨pool, pushed.trans kept, ⟨k + 1, fun f => ?_⟩, j + rangeCost, fun f => ?_⟩
    · rw [← Nat.add_assoc, rangeLoop]
      simp only [openG1, decide_eq_true lt]
      exact run f
    · rw [← Nat.add_assoc]
      simp only [«$block_put_range_1$fuel», «$block_put_range_2$fuel»,
        «$block_put_range_4$fuel», decide_eq_true lt]
      exact check f
  · refine ⟨b.pool, by simp, ⟨1, fun f => ?_⟩, bytesEndCost, fun f => ?_⟩
    · rw [rangeLoop]
      simp only [openG1, decide_eq_false lt]
      rfl
    · simp only [«$block_put_range_1$fuel», «$block_put_range_3$fuel», decide_eq_false lt]
      rfl
termination_by n.toNat - i.toNat
decreasing_by
  rw [successor lt]
  have : i.toNat < n.toNat := lt
  omega

theorem put_loop (i n : UInt64) (b : L) (s : String) :
    ∃ pool : Array UInt8, b.pool.toList <+: pool.toList ∧ Both (fun f => putLoop f i n b s)
      (fun f => «$block_put_1$fuel» f i n b s) ((), { b with pool }) := by
  by_cases lt : i < n
  · let more := match s.toUTF8.data[i.toNat]? with
      | some byte => { b with pool := b.pool.push byte }
      | .none => b
    have pushed : b.pool.toList <+: more.pool.toList := by
      cases read : s.toUTF8.data[i.toNat]? <;> simp only [more, read] <;> simp
    obtain ⟨pool, kept, ⟨k, run⟩, j, check⟩ := put_loop (i + 1) n more s
    refine ⟨pool, pushed.trans kept, ⟨k + 1, fun f => ?_⟩, j + putCost, fun f => ?_⟩
    · rw [← Nat.add_assoc, putLoop]
      cases read : s.toUTF8.data[i.toNat]? <;>
        simp only [openP1, decide_eq_true lt, more, read] at * <;> exact run f
    · rw [← Nat.add_assoc]
      cases read : s.toUTF8.data[i.toNat]? <;>
        simp only [«$block_put_1$fuel», «$block_put_2$fuel», «$block_put_5$fuel»,
          «$block_put_6$fuel», «$block_put_4$fuel», «$block_put_7$fuel»,
          decide_eq_true lt, more, read] at * <;> exact check f
  · refine ⟨b.pool, by simp, ⟨1, fun f => ?_⟩, bytesEndCost, fun f => ?_⟩
    · rw [putLoop]
      simp only [openP1, decide_eq_false lt]
      rfl
    · simp only [«$block_put_1$fuel», «$block_put_3$fuel», decide_eq_false lt]
      rfl
termination_by n.toNat - i.toNat
decreasing_by
  rw [successor lt]
  have : i.toNat < n.toNat := lt
  omega

theorem write_text (b : L) (s : String) :
    ∃ pool : Array UInt8, b.pool.toList <+: pool.toList ∧ Both (fun f => writeText f b s)
      (fun f => «put$fuel» f b s) ((), { b with pool }) := by
  obtain ⟨pool, kept, code, j, check⟩ := put_loop 0 s.utf8ByteSize.toUInt64 b s
  refine ⟨pool, kept, code, j + bytesEntryCost, fun f => ?_⟩
  rw [← Nat.add_assoc]
  simp only [«put$fuel», «$block_put_0$fuel»]
  exact check f

theorem write_id (b : L) (id : UInt64) :
    ∃ pool : Array UInt8, b.pool.toList <+: pool.toList ∧ Both (fun f => writeId f b id)
      (fun f => «put_id$fuel» f b id) ((), { b with pool }) := by
  obtain ⟨pool, kept, ⟨k, run⟩, j, check⟩ := range_loop 0 (slen b id) b (soff b id)
  refine ⟨pool, kept, ⟨k, fun f => ?_⟩, j + (bytesEntryCost + 1), fun f => ?_⟩
  · simp only [writeId, openD, writeRange, openG]
    rw [run f]
    rfl
  · rw [← Nat.add_assoc]
    simp only [«put_id$fuel», «put_range$fuel», «$block_put_range_0$fuel»]
    rw [check f]
    rfl

theorem Both.bound {α : Type} {run : Nat → α} {check : Nat → Option α} {value : α}
    (both : Both run check value) :
    ∃ k, (∀ f, k ≤ f → run f = value) ∧ (∀ f, k ≤ f → check f = some value) := by
  obtain ⟨⟨i, code⟩, j, proof⟩ := both
  refine ⟨i + j, ?_, ?_⟩
  · intro f valid
    have result := code (f - i)
    rwa [Nat.sub_add_cancel (by omega)] at result
  · intro f valid
    have result := proof (f - j)
    rwa [Nat.sub_add_cancel (by omega)] at result

end

section


def reportLoop : Nat → UInt64 → UInt64 → UInt64 → L → UInt64 → UInt64 → UInt64 → Unit × L
  | 0 => fun _ _ _ _ _ _ _ => default
  | f + 1 => openX5 (writeId f) (writeText f) (reportLoop f)

def report (f : Nat) := openX (writeText f) (reportLoop f)
def warning (f : Nat) := openH (writeText f)

abbrev reportCost : Nat := 5
abbrev reportDoneCost : Nat := 3
abbrev reportEntryCost : Nat := 4
abbrev reportSkipCost : Nat := 3

def diagnostic (code pkg so sl mo ml : UInt64) : Diag :=
  ⟨0, code, pkg, Vesper.none, so, sl, mo, ml⟩

theorem report_loop (mo i code : UInt64) (b : L) (pkg sl so : UInt64) :
    ∃ (pool : Array UInt8) (ml : UInt64), b.pool.toList <+: pool.toList ∧ Both (fun f => reportLoop f mo i code b pkg sl so)
      (fun f => «$block_emit_excess_5$fuel» f mo i code b pkg sl so)
      ((), { b with pool, diags := b.diags.push (diagnostic code pkg so sl mo ml) }) := by
  by_cases stop : i ≥ b.work.size.toUInt64
  · refine ⟨b.pool, since b mo, by simp, ⟨1, fun f => ?_⟩, reportDoneCost, fun f => ?_⟩
    · rw [reportLoop]
      simp only [openX5, decide_eq_true stop]
      rfl
    · simp only [«$block_emit_excess_5$fuel», «$block_emit_excess_7$fuel»,
        «$block_emit_excess_6$fuel», decide_eq_true stop]
      rfl
  · obtain ⟨sep, separator, text⟩ := write_text b ", "
    let before := { b with pool := if i > 0 then sep else b.pool }
    obtain ⟨bytes, part, ident⟩ := write_id before (sw b.work i)
    obtain ⟨pool, ml, tail, rest⟩ :=
      report_loop mo (inc i) code { b with pool := bytes } pkg sl so
    obtain ⟨x, rx, cx⟩ := text.bound
    obtain ⟨y, ry, cy⟩ := ident.bound
    obtain ⟨z, rz, cz⟩ := rest.bound
    let k := x + y + z
    have keep : b.pool.toList <+: before.pool.toList := by
      by_cases pos : i > 0
      · simpa [before, pos] using separator
      · simp [before, pos]
    refine ⟨pool, ml, (keep.trans part).trans tail, ⟨k + 1, fun f => ?_⟩, k + reportCost, fun f => ?_⟩
    · have r := rx (f + k) (by unfold k; omega)
      have t := ry (f + k) (by unfold k; omega)
      have u := rz (f + k) (by unfold k; omega)
      rw [← Nat.add_assoc, reportLoop]
      by_cases pos : i > 0 <;>
        simp only [before, pos, ↓reduceIte] at t <;>
        simp only [openX5, decide_eq_false stop, pos, decide_true, decide_false, r, t] <;>
        exact u
    · have r := cx (f + k + 1) (by unfold k; omega)
      have t := cy (f + k) (by unfold k; omega)
      have u := cz (f + k) (by unfold k; omega)
      rw [← Nat.add_assoc]
      by_cases pos : i > 0 <;>
        simp only [before, pos, ↓reduceIte] at t <;>
        simp only [«$block_emit_excess_5$fuel», «$block_emit_excess_8$fuel»,
          «$block_emit_excess_9$fuel», «$block_emit_excess_11$fuel», «$block_emit_excess_12$fuel»,
          «$block_emit_excess_13$fuel», decide_eq_false stop, pos, decide_true, decide_false,
          r, t, Bind.bind, Option.bind] <;>
        exact u
termination_by b.work.size.toUInt64.toNat - i.toNat
decreasing_by
  have lt : i < b.work.size.toUInt64 := Nat.lt_of_not_ge (b := i.toNat) (a := b.work.size.toUInt64.toNat) stop
  change b.work.size.toUInt64.toNat - (i + 1).toNat < _
  rw [successor lt]
  have : i.toNat < b.work.size.toUInt64.toNat := lt
  omega

theorem empty_report (b : L) (code pkg so sl : UInt64) (start : String)
    (empty : b.work.size.toUInt64 = 0) :
    Both (fun f => report f b code pkg so sl start)
      (fun f => «emit_excess$fuel» f b code pkg so sl start) ((), b) := by
  refine ⟨⟨0, fun f => ?_⟩, reportSkipCost, fun f => ?_⟩
  · simp only [report, openX, empty]
    rfl
  · simp only [«emit_excess$fuel», «$block_emit_excess_0$fuel»,
      «$block_emit_excess_1$fuel», empty]
    rfl

theorem nonempty_report (b : L) (code pkg so sl : UInt64) (start : String)
    (full : b.work.size.toUInt64 ≠ 0) :
    ∃ (pool : Array UInt8) (ml : UInt64), b.pool.toList <+: pool.toList ∧ Both (fun f => report f b code pkg so sl start)
      (fun f => «emit_excess$fuel» f b code pkg so sl start)
      ((), { b with pool, diags := b.diags.push (diagnostic code pkg so sl (mark b) ml) }) := by
  obtain ⟨p, keep, text⟩ := write_text b start
  obtain ⟨pool, ml, tail, rest⟩ := report_loop (mark b) 0 code { b with pool := p } pkg sl so
  obtain ⟨x, rx, cx⟩ := text.bound
  obtain ⟨y, ry, cy⟩ := rest.bound
  let k := x + y
  refine ⟨pool, ml, keep.trans tail, ⟨k, fun f => ?_⟩, k + reportEntryCost, fun f => ?_⟩
  · have r := rx (f + k) (by unfold k; omega)
    simp only [report, openX, beq_eq_false_iff_ne.mpr full, r]
    exact ry (f + k) (by unfold k; omega)
  · have r := cx (f + k) (by unfold k; omega)
    rw [← Nat.add_assoc]
    simp only [«emit_excess$fuel», «$block_emit_excess_0$fuel»,
      «$block_emit_excess_2$fuel», «$block_emit_excess_3$fuel»,
      beq_eq_false_iff_ne.mpr full, r, Bind.bind, Option.bind]
    exact cy (f + k) (by unfold k; omega)

theorem warning_report (b : L) (code pkg : UInt64) (subject message : String) :
    ∃ (pool : Array UInt8) (sl mo ml : UInt64), b.pool.toList <+: pool.toList ∧ Both (fun f => warning f b code pkg subject message)
      (fun f => «emit_lit$fuel» f b code pkg subject message)
      ((), { b with pool, diags := b.diags.push (diagnostic code pkg (mark b) sl mo ml) }) := by
  obtain ⟨p, keep, sub⟩ := write_text b subject
  let withSubject := { b with pool := p }
  obtain ⟨pool, tail, body⟩ := write_text withSubject message
  obtain ⟨x, rx, cx⟩ := sub.bound
  obtain ⟨y, ry, cy⟩ := body.bound
  let k := x + y
  refine ⟨pool, since withSubject (mark b), mark withSubject,
    since { b with pool } (mark withSubject), keep.trans tail, ⟨k, fun f => ?_⟩, k + 1, fun f => ?_⟩
  · have r := rx (f + k) (by unfold k; omega)
    have t := ry (f + k) (by unfold k; omega)
    unfold withSubject at t
    simp only [warning, openH, r, t]
    rfl
  · have r := cx (f + k) (by unfold k; omega)
    have t := cy (f + k) (by unfold k; omega)
    rw [← Nat.add_assoc]
    unfold withSubject at t
    simp only [«emit_lit$fuel», r, t, Bind.bind, Option.bind]
    rfl

end

section


def literalLoop : Nat → UInt64 → UInt64 → L → UInt64 → String → Bool
  | 0 => fun _ _ _ _ _ => false
  | f + 1 => openL5 (literalLoop f)

def literal (f : Nat) := openL (literalLoop f)

def foreignLoop : Nat → UInt64 → UInt64 → UInt64 → UInt64 → L → Bool
  | 0 => fun _ _ _ _ _ => false
  | f + 1 => openB1 (literal f) (foreignLoop f)

def foreignHead (f : Nat) := openB (foreignLoop f)

abbrev literalCost : Nat := 7
abbrev literalEntryCost : Nat := 4
abbrev literalEndCost : Nat := 2
abbrev foreignCost : Nat := 5
abbrev foreignNoCutCost : Nat := 4
abbrev foreignDoneCost : Nat := 6
abbrev foreignEntryCost : Nat := 2
abbrev leftBracket : UInt8 := 91
abbrev unsafeName := "UnsafeFfi"
abbrev ffiName := "Ffi"

theorem literal_loop (i n : UInt64) (b : L) (off : UInt64) (s : String) :
    ∃ result, Both (fun f => literalLoop f i n b off s)
      (fun f => «$block_is_lit_5$fuel» f i n b off s) result := by
  by_cases lt : i < n
  · obtain ⟨value, ⟨k, run⟩, j, check⟩ := literal_loop (i + 1) n b off s
    let byte := s.toUTF8.data[i.toNat]?.getD 0
    refine ⟨if gb b (add off i) != byte then false else value,
      ⟨k + 1, fun f => ?_⟩, j + literalCost, fun f => ?_⟩
    · rw [← Nat.add_assoc, literalLoop]
      cases read : s.toUTF8.data[i.toNat]? <;>
        simp only [openL5, byte, read, Option.getD, decide_eq_true lt, ↓reduceIte, run] <;>
        split <;> rfl
    · rw [← Nat.add_assoc]
      cases read : s.toUTF8.data[i.toNat]? <;>
        simp only [«$block_is_lit_5$fuel», «$block_is_lit_6$fuel», «$block_is_lit_9$fuel»,
          «$block_is_lit_10$fuel», «$block_is_lit_8$fuel», «$block_is_lit_11$fuel»,
          «$block_is_lit_12$fuel», «$block_is_lit_13$fuel», «$block_is_lit_15$fuel»,
          byte, read, Option.getD, decide_eq_true lt, ↓reduceIte, check] <;> split <;> rfl
  · refine ⟨true, ⟨1, fun f => ?_⟩, literalEndCost, fun f => ?_⟩
    · rw [literalLoop]
      simp only [openL5, decide_eq_false lt]
      rfl
    · simp only [«$block_is_lit_5$fuel», «$block_is_lit_7$fuel», decide_eq_false lt]
      rfl
termination_by n.toNat - i.toNat
decreasing_by
  rw [successor lt]
  have : i.toNat < n.toNat := lt
  omega

theorem literal_call (b : L) (off n : UInt64) (s : String) :
    ∃ result, Both (fun f => literal f b off n s)
      (fun f => «is_lit$fuel» f b off n s) result := by
  obtain ⟨value, ⟨k, run⟩, j, check⟩ := literal_loop 0 n b off s
  refine ⟨if n != s.utf8ByteSize.toUInt64 then false else value,
    ⟨k, fun f => ?_⟩, j + literalEntryCost, fun f => ?_⟩
  · simp only [literal, openL, run]
    split <;> rfl
  · rw [← Nat.add_assoc]
    simp only [«is_lit$fuel», «$block_is_lit_0$fuel», «$block_is_lit_1$fuel»,
      «$block_is_lit_2$fuel», «$block_is_lit_3$fuel», check]
    split <;> rfl

theorem foreign_loop (i n h off : UInt64) (b : L) :
    ∃ result, Both (fun f => foreignLoop f i n h off b)
      (fun f => «$block_foreign_1$fuel» f i n h off b) result := by
  by_cases lt : i < n
  · by_cases cut : (gb b (add off i) == leftBracket) = true
    · obtain ⟨a, first⟩ := literal_call b off i unsafeName
      obtain ⟨d, second⟩ := literal_call b off i ffiName
      obtain ⟨x, rx, cx⟩ := first.bound
      obtain ⟨y, ry, cy⟩ := second.bound
      let k := x + y
      refine ⟨a || d, ⟨k + 1, fun f => ?_⟩, k + foreignDoneCost, fun f => ?_⟩
      · have r := rx (f + k) (by unfold k; omega)
        have t := ry (f + k) (by unfold k; omega)
        rw [← Nat.add_assoc, foreignLoop]
        simp only [openB1, leftBracket, unsafeName, ffiName, decide_eq_true lt, cut, r, t] at *
        cases a <;> rfl
      · have r := cx (f + k + 2) (by unfold k; omega)
        have t := cy (f + k + 1) (by unfold k; omega)
        rw [← Nat.add_assoc]
        unfold leftBracket at cut
        unfold unsafeName at r
        unfold ffiName at t
        simp only [«$block_foreign_1$fuel», «$block_foreign_2$fuel», «$block_foreign_4$fuel»,
          «$block_foreign_3$fuel», «$block_foreign_9$fuel», «$block_foreign_10$fuel»,
          «$block_foreign_11$fuel», decide_eq_true lt, cut, r, t, Bind.bind, Option.bind]
        cases a <;> rfl
    · obtain ⟨v, ⟨k, run⟩, j, check⟩ := foreign_loop (i + 1) n h off b
      unfold leftBracket at cut
      refine ⟨v, ⟨k + 1, fun f => ?_⟩, j + foreignCost, fun f => ?_⟩
      · rw [← Nat.add_assoc, foreignLoop]
        simp only [openB1, decide_eq_true lt, cut]
        exact run f
      · rw [← Nat.add_assoc]
        simp only [«$block_foreign_1$fuel», «$block_foreign_2$fuel», «$block_foreign_5$fuel»,
          «$block_foreign_6$fuel», «$block_foreign_8$fuel», decide_eq_true lt, cut]
        exact check f
  · obtain ⟨a, first⟩ := literal_call b off h unsafeName
    obtain ⟨d, second⟩ := literal_call b off h ffiName
    obtain ⟨x, rx, cx⟩ := first.bound
    obtain ⟨y, ry, cy⟩ := second.bound
    let k := x + y
    refine ⟨a || d, ⟨k + 1, fun f => ?_⟩, k + foreignNoCutCost, fun f => ?_⟩
    · have r := rx (f + k) (by unfold k; omega)
      have t := ry (f + k) (by unfold k; omega)
      rw [← Nat.add_assoc, foreignLoop]
      unfold unsafeName at r
      unfold ffiName at t
      simp only [openB1, decide_eq_false lt, r, t]
      cases a <;> rfl
    · have r := cx (f + k + 2) (by unfold k; omega)
      have t := cy (f + k + 1) (by unfold k; omega)
      rw [← Nat.add_assoc]
      unfold unsafeName at r
      unfold ffiName at t
      simp only [«$block_foreign_1$fuel», «$block_foreign_3$fuel», «$block_foreign_9$fuel»,
        «$block_foreign_10$fuel», «$block_foreign_11$fuel», decide_eq_false lt, r, t,
        Bind.bind, Option.bind]
      cases a <;> rfl
termination_by n.toNat - i.toNat
decreasing_by
  rw [successor lt]
  have : i.toNat < n.toNat := lt
  omega

theorem foreign_call (b : L) (id : UInt64) :
    ∃ result, Both (fun f => foreignHead f b id) (fun f => «foreign$fuel» f b id) result := by
  obtain ⟨v, code, j, check⟩ := foreign_loop 0 (slen b id) (slen b id) (soff b id) b
  refine ⟨v, code, j + foreignEntryCost, fun f => ?_⟩
  rw [← Nat.add_assoc]
  simp only [«foreign$fuel», «$block_foreign_0$fuel»]
  exact check f

end

section


-- A literal comparator reads the byte at every offset up to the given bound.
def literalByte (s : String) (j : UInt64) := s.toUTF8.data[j.toNat]?.getD 0

def sameBytes (l : L) (off i n : UInt64) (s : String) :=
  ∀ j : UInt64, i.toNat ≤ j.toNat → j.toNat < n.toNat →
    gb l (add off j) = literalByte s j

theorem same_bytes_next (l : L) (off i n : UInt64) (s : String) (lt : i < n) :
    sameBytes l off i n s ↔
      gb l (add off i) = literalByte s i ∧ sameBytes l off (i + 1) n s := by
  have step := successor lt
  constructor
  · intro h
    exact ⟨h i (by omega) lt, fun j bound => h j (by omega)⟩
  · rintro ⟨head, tail⟩ j first last
    by_cases eq : j = i
    · rwa [eq]
    · have : j.toNat ≠ i.toNat := fun h => eq (UInt64.toNat_inj.mp h)
      exact tail j (by omega) last

theorem literal_loop_exact (l : L) (off i n : UInt64) (s : String) (v : Bool)
    (runs : ∃ k, ∀ f, literalLoop (f + k) i n l off s = v) :
    v = true ↔ sameBytes l off i n s := by
  obtain ⟨k, run⟩ := runs
  by_cases lt : i < n
  · obtain ⟨w, tail⟩ := literal_loop (i + 1) n l off s
    have valid := literal_loop_exact l off (i + 1) n s w tail.code
    obtain ⟨j, r⟩ := tail.code
    have step : v = if gb l (add off i) != literalByte s i then false else w := by
      rw [← run (j + 1), Nat.add_right_comm, literalLoop, Nat.add_comm j k]
      cases read : s.toUTF8.data[i.toNat]? <;>
        simp only [openL5, decide_eq_true lt, literalByte, read, Option.getD, ↓reduceIte, r] <;>
        split <;> rfl
    rw [step, same_bytes_next l off i n s lt]
    by_cases eq : gb l (add off i) = literalByte s i
    · simp [eq, valid]
    · simp [eq]
  · have stop : v = true := by
      rw [← run 1, Nat.add_comm, literalLoop]
      simp only [openL5, decide_eq_false lt]
      rfl
    have before : ¬ i.toNat < n.toNat := lt
    exact ⟨fun _ _ _ _ => by omega, fun _ => stop⟩
termination_by n.toNat - i.toNat
decreasing_by
  rw [successor lt]
  have : i.toNat < n.toNat := lt
  omega

def readsLiteral (l : L) (off n : UInt64) (s : String) :=
  n.toNat = s.utf8ByteSize ∧ sameBytes l off 0 n s

theorem literal_exact (l : L) (off n : UInt64) (s : String) (fit : s.utf8ByteSize < UInt64.size)
    (v : Bool) (runs : ∃ k, ∀ f, literal (f + k) l off n s = v) :
    v = true ↔ readsLiteral l off n s := by
  obtain ⟨w, loop⟩ := literal_loop 0 n l off s
  have valid := literal_loop_exact l off 0 n s w loop.code
  obtain ⟨k, run⟩ := runs
  obtain ⟨j, r⟩ := loop.code
  have step : v = if n != s.utf8ByteSize.toUInt64 then false else w := by
    rw [← run j, Nat.add_comm]
    simp only [literal, openL, r]
    split <;> rfl
  have size : s.utf8ByteSize.toUInt64.toNat = s.utf8ByteSize := Nat.mod_eq_of_lt fit
  have eq : n = s.utf8ByteSize.toUInt64 ↔ n.toNat = s.utf8ByteSize := by
    rw [← UInt64.toNat_inj, size]
  rw [step]
  by_cases h : n = s.utf8ByteSize.toUInt64
  · simp [readsLiteral, h, size, valid]
  · simp [readsLiteral, h, mt eq.mpr h]

end

section


structure FirstBracket (l : L) (off i n h : UInt64) : Prop where
  start : i.toNat ≤ h.toNat
  stop : h.toNat ≤ n.toNat
  prior : ∀ j : UInt64, i.toNat ≤ j.toNat → j.toNat < h.toNat →
    gb l (add off j) ≠ leftBracket
  endAt : h = n ∨ gb l (add off h) = leftBracket

def foreignLiteral (l : L) (off h : UInt64) :=
  readsLiteral l off h unsafeName ∨ readsLiteral l off h ffiName

theorem compare_head (l : L) (off h : UInt64) (a d : Bool)
    (one : ∃ k, ∀ f, literal (f + k) l off h unsafeName = a)
    (two : ∃ k, ∀ f, literal (f + k) l off h ffiName = d) :
    (a || d) = true ↔ foreignLiteral l off h := by
  rw [Bool.or_eq_true, literal_exact l off h unsafeName (by decide) a one,
    literal_exact l off h ffiName (by decide) d two]
  rfl

theorem foreign_loop_exact (l : L) (off i n : UInt64) (v : Bool) (inside : i.toNat ≤ n.toNat)
    (runs : ∃ k, ∀ f, foreignLoop (f + k) i n n off l = v) :
    ∃ h, FirstBracket l off i n h ∧ (v = true ↔ foreignLiteral l off h) := by
  obtain ⟨k, run⟩ := runs
  by_cases lt : i < n
  · have before : i.toNat < n.toNat := lt
    by_cases cut : (gb l (add off i) == leftBracket) = true
    · obtain ⟨a, first⟩ := literal_call l off i unsafeName
      obtain ⟨d, second⟩ := literal_call l off i ffiName
      have spec := compare_head l off i a d first.code second.code
      obtain ⟨x, rx, _⟩ := first.bound
      obtain ⟨y, ry, _⟩ := second.bound
      refine ⟨i, ⟨Nat.le_refl _, inside, fun _ _ _ => by omega, .inr (beq_iff_eq.mp cut)⟩, ?_⟩
      have r := rx (x + y + k) (by omega)
      have t := ry (x + y + k) (by omega)
      rw [← run (x + y + 1), Nat.add_right_comm, foreignLoop]
      unfold leftBracket at cut
      unfold unsafeName at r
      unfold ffiName at t
      simp only [openB1, decide_eq_true lt, cut, r, t]
      cases a <;> exact spec
    · have step := successor lt
      have next : ∃ j, ∀ f, foreignLoop (f + j) (i + 1) n n off l = v := by
        refine ⟨k, fun f => ?_⟩
        specialize run (f + 1)
        rw [Nat.add_right_comm, foreignLoop] at run
        unfold leftBracket at cut
        simp only [openB1, decide_eq_true lt, cut] at run
        exact run
      obtain ⟨h, head, spec⟩ := foreign_loop_exact l off (i + 1) n v (by omega) next
      refine ⟨h, ⟨Nat.le_trans (by omega) head.start, head.stop, ?_, head.endAt⟩, spec⟩
      intro j lo hi
      by_cases eq : i = j
      · rw [← eq]
        exact fun same => cut (beq_iff_eq.mpr same)
      · have : i.toNat ≠ j.toNat := fun h => eq (UInt64.toNat_inj.mp h)
        exact head.prior j (by omega) hi
  · have endAt : n.toNat ≤ i.toNat := Nat.le_of_not_lt lt
    obtain ⟨a, first⟩ := literal_call l off n unsafeName
    obtain ⟨d, second⟩ := literal_call l off n ffiName
    have spec := compare_head l off n a d first.code second.code
    obtain ⟨x, rx, _⟩ := first.bound
    obtain ⟨y, ry, _⟩ := second.bound
    refine ⟨n, ⟨inside, Nat.le_refl _, fun _ _ _ => by omega, .inl rfl⟩, ?_⟩
    have r := rx (x + y + k) (by omega)
    have t := ry (x + y + k) (by omega)
    rw [← run (x + y + 1), Nat.add_right_comm, foreignLoop]
    unfold unsafeName at r
    unfold ffiName at t
    simp only [openB1, decide_eq_false lt, r, t]
    cases a <;> exact spec
termination_by n.toNat - i.toNat
decreasing_by omega

end

section


-- Use the actual byte interval in the pool. The generated fallback byte
-- for out-of-range reads is unreachable on a representable interval.
structure InPool (l : L) (off n : UInt64) : Prop where
  inside : off.toNat + n.toNat ≤ l.pool.size
  fit : off.toNat + n.toNat ≤ UInt64.size

def spelling (l : L) (off n : UInt64) := (l.pool.toList.drop off.toNat).take n.toNat

theorem spelling_length (l : L) (off n : UInt64) (ok : InPool l off n) :
    (spelling l off n).length = n.toNat := by
  have := ok.inside
  simp only [spelling, List.length_take, List.length_drop, Array.length_toList]
  omega

theorem spelling_byte (l : L) (off n : UInt64) (ok : InPool l off n) (j : UInt64)
    (read : j.toNat < (spelling l off n).length) :
    (spelling l off n)[j.toNat] = gb l (add off j) := by
  have valid := ok.inside
  have fit := ok.fit
  have lt : j.toNat < n.toNat := by rwa [← spelling_length l off n ok]
  have addEq : (add off j).toNat = off.toNat + j.toNat := by
    change (off + j).toNat = _
    rw [UInt64.toNat_add]
    change (off.toNat + j.toNat) % UInt64.size = _
    exact Nat.mod_eq_of_lt (by omega)
  have h : (add off j).toNat < l.pool.size := by omega
  simp only [spelling, List.getElem_take, List.getElem_drop]
  simp only [gb, «$block_gb_0», Array.getElem?_eq_getElem h, «$block_gb_2»,
    «$block_gb_1», Array.getElem_toList]
  simp only [addEq]
  rfl

theorem literal_bytes (l : L) (off n h : UInt64) (ok : InPool l off n)
    (le : h.toNat ≤ n.toNat) (s : String) :
    readsLiteral l off h s ↔
      (spelling l off n).take h.toNat = s.toUTF8.data.toList := by
  have len : ((spelling l off n).take h.toNat).length = h.toNat := by
    rw [List.length_take, spelling_length l off n ok, Nat.min_eq_left le]
  have size : s.toUTF8.data.toList.length = s.utf8ByteSize := by simp
  have point : ∀ j : UInt64, j.toNat < h.toNat → j.toNat < s.utf8ByteSize →
      (((spelling l off n).take h.toNat)[j.toNat]? = s.toUTF8.data.toList[j.toNat]? ↔
        gb l (add off j) = literalByte s j) := by
    intro j inHead inText
    have bound : j.toNat < s.toUTF8.data.size := by simpa using inText
    rw [List.getElem?_eq_getElem (by omega), List.getElem_take, spelling_byte l off n ok j]
    simp only [literalByte, Array.getElem?_toList, Array.getElem?_eq_getElem bound,
      Option.some.injEq, Option.getD]
  constructor
  · rintro ⟨width, same⟩
    apply List.ext_getElem (by omega)
    intro i lhs rhs
    let j := i.toUInt64
    have hj : j.toNat = i := Nat.mod_eq_of_lt (Nat.lt_trans (by omega) (UInt64.toNat_lt h))
    have eq := (point j (by omega) (by omega)).mpr (same j (by simp) (by omega))
    rw [hj, List.getElem?_eq_getElem lhs, List.getElem?_eq_getElem rhs] at eq
    exact Option.some.inj eq
  · intro eq
    have width : h.toNat = s.utf8ByteSize := by rw [← len, eq, size]
    exact ⟨width, fun j _ live => (point j live (by omega)).mp (by rw [eq])⟩

end

section


def beforeBracket (xs : List UInt8) := xs.takeWhile (fun b => b != leftBracket)

theorem first_bracket (l : L) (off n h : UInt64) (ok : InPool l off n)
    (cut : FirstBracket l off 0 n h) :
    beforeBracket (spelling l off n) = (spelling l off n).take h.toNat := by
  have size := spelling_length l off n ok
  have fit := cut.stop
  have before : ∀ b ∈ (spelling l off n).take h.toNat, (b != leftBracket) = true := by
    intro b mem
    obtain ⟨k, hk, eq⟩ := List.getElem_of_mem mem
    have small : k < h.toNat := by rw [List.length_take] at hk; omega
    let j := k.toUInt64
    have hj : j.toNat = k := Nat.mod_eq_of_lt (Nat.lt_trans small (UInt64.toNat_lt h))
    have read := spelling_byte l off n ok j (by omega)
    simp only [hj] at read
    rw [List.getElem_take, read] at eq
    rw [← eq]
    simpa using cut.prior j (by simp) (by omega)
  have stop : beforeBracket ((spelling l off n).drop h.toNat) = [] := by
    by_cases last : h = n
    · rw [last, List.drop_eq_nil_of_le (by omega)]
      rfl
    · have : h.toNat ≠ n.toNat := fun e => last (UInt64.toNat_inj.mp e)
      rw [beforeBracket, List.drop_eq_getElem_cons (by omega), spelling_byte l off n ok h,
        cut.endAt.resolve_left last]
      exact List.takeWhile_cons_of_neg (by simp)
  have eq := List.takeWhile_append_of_pos (p := fun b => b != leftBracket)
    (l₂ := (spelling l off n).drop h.toNat) before
  unfold beforeBracket at *
  rw [List.take_append_drop, stop, List.append_nil] at eq
  exact eq

def foreignName (xs : List UInt8) :=
  beforeBracket xs = unsafeName.toUTF8.data.toList ∨
  beforeBracket xs = ffiName.toUTF8.data.toList

theorem foreign_exact (l : L) (id : UInt64) (ok : InPool l (soff l id) (slen l id)) :
    ∃ v, Both (fun f => foreignHead f l id) (fun f => «foreign$fuel» f l id) v ∧
      (v = true ↔ foreignName (spelling l (soff l id) (slen l id))) := by
  obtain ⟨v, both⟩ := foreign_call l id
  obtain ⟨h, cut, spec⟩ :=
    foreign_loop_exact l (soff l id) 0 (slen l id) v (by simp) both.code
  refine ⟨v, both, ?_⟩
  rw [spec, foreignLiteral, foreignName, first_bracket l _ _ h ok cut,
    literal_bytes l _ _ h ok cut.stop, literal_bytes l _ _ h ok cut.stop]

end

section


abbrev packageEscape : UInt64 := 13
abbrev edgeEscape : UInt64 := 14
abbrev unsafeWarning : UInt64 := 15

def noEscalation (added : List Diag) : Prop :=
  ∀ d ∈ added, d.code ≠ packageEscape ∧ d.code ≠ edgeEscape

def stable (v : L) := { v with pool := #[], work := #[], diags := #[] }

structure Observed (v l : L) (pass : Prop) : Prop where
  frame : stable l = stable v
  pool : v.pool.toList <+: l.pool.toList
  result : ∃ added, l.diags.toList = v.diags.toList ++ added ∧ (noEscalation added ↔ pass)

variable {v l o : L} {a b : Prop}

theorem unchanged (v : L) : Observed v v True :=
  ⟨rfl, by simp, [], by simp [noEscalation]⟩

theorem Observed.iff (seen : Observed v l a) (eq : a ↔ b) : Observed v l b :=
  (propext eq) ▸ seen

theorem Observed.thenRun (first : Observed v l a) (last : Observed l o b) :
    Observed v o (a ∧ b) := by
  obtain ⟨xs, fst, result⟩ := first.result
  obtain ⟨ys, snd, tail⟩ := last.result
  refine ⟨last.frame.trans first.frame, first.pool.trans last.pool,
    xs ++ ys, by rw [snd, fst, List.append_assoc], ?_⟩
  rw [← result, ← tail]
  simp only [noEscalation, List.mem_append, or_imp, forall_and]
  exact ⟨fun h => ⟨⟨h.1.1, h.2.1⟩, h.1.2, h.2.2⟩,
    fun h => ⟨⟨h.1.1, h.2.1⟩, h.1.2, h.2.2⟩⟩


def warningNames (l : L) :=
  (l.diags.toList.filter (fun d => d.code == unsafeWarning)).map Diag.pkg

theorem warning_push (l : L) (d : Diag) :
    warningNames { l with diags := l.diags.push d } =
      warningNames l ++ if d.code == unsafeWarning then [d.pkg] else [] := by
  simp only [warningNames, Array.toList_push, List.filter_append, List.map_append]
  cases eq : d.code == unsafeWarning <;> simp [eq]

def validColumns (l : L) (i n : UInt64) :=
  ∀ j : UInt64, i.toNat ≤ j.toNat → j.toNat < n.toNat →
    InPool l (soff l (sw l.clist j)) (slen l (sw l.clist j))

def requested (l : L) (base j : UInt64) :=
  sbool l.rrow (add base j) = true ∧
    foreignName (spelling l (soff l (sw l.clist j)) (slen l (sw l.clist j)))

def found (l : L) (base i n : UInt64) :=
  ∃ j : UInt64, i.toNat ≤ j.toNat ∧ j.toNat < n.toNat ∧ requested l base j

def foreignDecision (l out : L) (name base i n : UInt64) :=
  validColumns l i n →
    (found l base i n → warningNames out = warningNames l ++ [name]) ∧
    (¬ found l base i n → warningNames out = warningNames l)

theorem foreign_test (l : L) (base i : UInt64) (v : Bool)
    (test : Both (fun f => foreignHead f l (sw l.clist i))
      (fun f => «foreign$fuel» f l (sw l.clist i)) v)
    (ok : InPool l (soff l (sw l.clist i)) (slen l (sw l.clist i))) :
    (sbool l.rrow (add base i) && v) = true ↔ requested l base i := by
  obtain ⟨w, both, spec⟩ := foreign_exact l _ ok
  obtain ⟨k, r⟩ := test.code
  obtain ⟨j, t⟩ := both.code
  have eq : v = w := by rw [← r j, Nat.add_comm, t]
  rw [eq, Bool.and_eq_true, spec]
  rfl

theorem foreign_skipped (l out : L) (name base i n : UInt64) (lt : i < n)
    (skip : InPool l (soff l (sw l.clist i)) (slen l (sw l.clist i)) → ¬ requested l base i)
    (tail : foreignDecision l out name base (i + 1) n) :
    foreignDecision l out name base i n := by
  intro valid
  have step := successor lt
  have miss := skip (valid i (by omega) lt)
  have eq : found l base i n ↔ found l base (i + 1) n := by
    constructor
    · rintro ⟨j, lo, hi, yes⟩
      have ne : i.toNat ≠ j.toNat := by
        intro h
        rw [UInt64.toNat_inj.mp h] at miss
        exact miss yes
      exact ⟨j, by omega, hi, yes⟩
    · rintro ⟨j, lo, hi, yes⟩
      exact ⟨j, by omega, hi, yes⟩
  rw [eq]
  exact tail fun j lo => valid j (by omega)

theorem report_result (v : L) (code pkg so sl : UInt64) (start : String)
    (esc : code = packageEscape ∨ code = edgeEscape) (fits : v.work.size < UInt64.size) :
    ∃ out, Observed v out (v.work = #[]) ∧ warningNames out = warningNames v ∧
      Both (fun f => report f v code pkg so sl start)
        (fun f => «emit_excess$fuel» f v code pkg so sl start) ((), out) := by
  by_cases empty : v.work.size.toUInt64 = 0
  · have eq := congrArg UInt64.toNat empty
    have size : v.work.size = 0 := (Nat.mod_eq_of_lt fits).symm.trans eq
    exact ⟨v, (unchanged v).iff (by simp [Array.size_eq_zero_iff.mp size]), rfl,
      empty_report v code pkg so sl start empty⟩
  · obtain ⟨pool, ml, keep, both⟩ := nonempty_report v code pkg so sl start empty
    refine ⟨_, ?_, ?_, both⟩
    · refine ⟨rfl, keep, [diagnostic code pkg so sl (mark v) ml], by simp, ?_⟩
      have ne : v.work ≠ #[] := by intro e; apply empty; rw [e]; rfl
      rcases esc with rfl | rfl <;> simp [noEscalation, diagnostic, ne]
    · change warningNames { v with diags := v.diags.push (diagnostic code pkg so sl (mark v) ml) } = _
      rw [warning_push]
      rcases esc with rfl | rfl <;> simp [diagnostic, packageEscape, edgeEscape, unsafeWarning]

theorem warning_result (v : L) (pkg : UInt64) (subject message : String) :
    ∃ out, Observed v out True ∧ warningNames out = warningNames v ++ [pkg] ∧
      Both (fun f => warning f v unsafeWarning pkg subject message)
        (fun f => «emit_lit$fuel» f v unsafeWarning pkg subject message) ((), out) := by
  obtain ⟨pool, sl, mo, ml, keep, both⟩ := warning_report v unsafeWarning pkg subject message
  refine ⟨_, ?_, ?_, both⟩
  · refine ⟨rfl, keep, [diagnostic unsafeWarning pkg (mark v) sl mo ml], by simp, ?_⟩
    simp [noEscalation, diagnostic]
    decide
  · let d := diagnostic unsafeWarning pkg (mark v) sl mo ml
    change warningNames { v with diags := v.diags.push d } = _
    rw [warning_push]
    rfl

theorem report_size (v : L) (base : UInt64) (x : Span) (n : Nat) :
    (excess v base x n).size ≤ n := by
  induction n with
  | zero => simp [excess]
  | succ n ih =>
    rw [excess]
    split
    · rw [Array.size_push]; omega
    · omega

def passes (v : L) (base : UInt64) (x : Span) : Prop :=
  excess v base x v.nc.toNat = #[]

theorem scan_result (same : stable l = stable v) {x : Span}
    (ready : Scratch v) (valid : ValidSpan v x) (base : UInt64) :
    ∃ ids : Array UInt64, ids.size < UInt64.size ∧ (ids = #[] ↔ passes v base x) ∧
      Both (fun f => collector f l base x.start x.count)
        (fun f => «collect_excess$fuel» f l base x.start x.count) ((), { l with work := ids }) := by
  have temp : Scratch (stable v) := ⟨ready.empty, ready.limit, ready.columns⟩
  have span : ValidSpan (stable v) x := ⟨valid.extent, valid.limit, valid.targets⟩
  rw [← same] at temp span
  have ok : Scratch l := ⟨temp.empty, temp.limit, temp.columns⟩
  have fit : ValidSpan l x := ⟨span.extent, span.limit, span.targets⟩
  have result := emitted_mask fit ok base
  refine ⟨_, Nat.lt_of_le_of_lt (report_size l base x _) (UInt64.toNat_lt l.nc), ?_,
    result.code, result.proof⟩
  rw [passes, no_excess _ _ _ _ (Nat.le_refl _), no_excess _ _ _ _ (Nat.le_refl _)]
  change (∀ c, c.toNat < (stable l).nc.toNat → ¬denied (stable l) base x c) ↔
    ∀ c, c.toNat < (stable v).nc.toNat → ¬denied (stable v) base x c
  rw [same]

end

section


def runEdge (f : Nat) := openA (collector f) (report f)

def edgeLoop : Nat → UInt64 → UInt64 → UInt64 → UInt64 → L → Unit × L
  | 0 => fun _ _ _ _ _ => default
  | f + 1 => openT19 (runEdge f) (edgeLoop f)

def ffiLoop : Nat → UInt64 → UInt64 → UInt64 → UInt64 → L → UInt64 → Unit × L
  | 0 => fun _ _ _ _ _ _ => default
  | f + 1 => openT8 (foreignHead f) (warning f) (ffiLoop f) (edgeLoop f)

def runNode (f : Nat) := openT (collector f) (writeText f) (report f) (ffiLoop f) (edgeLoop f)

def nodeLoop : Nat → UInt64 → UInt64 → L → Unit × L
  | 0 => fun _ _ _ => default
  | f + 1 => openS1 (runNode f) (nodeLoop f)

def runChecks (f : Nat) := openS (nodeLoop f)

def edgePass (v : L) (name p j : UInt64) : Prop :=
  edge_target v (addressOf v p j) ≠ Vesper.none →
    EdgeRun v name (addressOf v p j) { v with work := #[] }

abbrev edgeMessage := "dependency exceeds edge capability ceiling: "

variable {b v l : L} {p j : UInt64}

theorem live_report (ok : Declarations b) (view : dataView v = dataView b)
    (same : stable l = stable v) (name : UInt64) (ap : active v p) (lt : j < edgeCount v p)
    (live : edge_target v (addressOf v p j) ≠ Vesper.none) :
    ∃ out, Observed l out (edgePass v name p j) ∧ warningNames out = warningNames l ∧
      Both (fun f => runEdge f l name (addressOf v p j))
        (fun f => «run_edge$fuel» f l name (addressOf v p j)) ((), out) := by
  obtain ⟨q, d, link⟩ := live_link ok.table view ((view_active view).mp ap) lt live
  obtain ⟨read, target⟩ := selected_dependency ok.table view link
  have valid := view_span view (ok.budgets _ _ _ _ link)
  have scratch := view_scratch view ok.scratch
  have pass : passes v (mul q v.nc) (budgetSpan d) ↔ edgePass v name p j := by
    have actual := edge_call name target (live_name link.2.1) read
      (emitted_mask valid scratch (mul q v.nc))
    constructor
    · intro empty _
      unfold passes at empty
      rw [empty] at actual
      exact actual
    · exact fun yes => congrArg L.work (actual.unique (yes live))
  obtain ⟨ids, fits, empty, collect⟩ := scan_result same scratch valid (mul q v.nc)
  let scan := { l with work := ids }
  obtain ⟨out, seen, sameNames, send⟩ := report_result scan edgeEscape name (soff scan d.name)
    (slen scan d.name) edgeMessage (Or.inr rfl) fits
  obtain ⟨x, rx, cx⟩ := collect.bound
  obtain ⟨y, ry, cy⟩ := send.bound
  let k := x + y
  have tgt : edge_target l (addressOf v p j) = q := by
    change edge_target (stable l) _ = q
    rw [same]; exact target
  have depEq : dep l (sw l.ea (addressOf v p j)) = d := by
    change dep (stable l) (sw (stable l).ea _) = d
    rw [same]; exact read
  have nc : l.nc = v.nc := congrArg (a₁ := stable l) (a₂ := stable v) L.nc same
  have original : Observed l scan True := ⟨rfl, by simp [scan], [], by simp [scan, noEscalation]⟩
  refine ⟨out, (original.thenRun seen).iff (by rw [true_and]; exact empty.trans pass), sameNames,
    ⟨k, fun f => ?_⟩, k + callMaskCost, fun f => ?_⟩
  · have r := rx (f + k) (by unfold k; omega)
    have t := ry (f + k) (by unfold k; omega)
    simp only [scan, edgeEscape, edgeMessage, budgetSpan] at r t
    rw [← nc] at r
    simp only [runEdge, openA, tgt, beq_eq_false_iff_ne.mpr (live_name link.2.1),
      depEq, r, t]
    rfl
  · have r := cx (f + k) (by unfold k; omega)
    have t := cy (f + k) (by unfold k; omega)
    simp only [scan, edgeEscape, edgeMessage, budgetSpan] at r t
    rw [← nc] at r
    rw [← Nat.add_assoc]
    simp only [«run_edge$fuel», «$block_run_edge_0$fuel», «$block_run_edge_2$fuel»,
      «$block_run_edge_3$fuel», tgt, beq_eq_false_iff_ne.mpr (live_name link.2.1),
      depEq, r, t, Bind.bind, Option.bind]
    rfl

theorem edge_report (ok : Declarations b) (view : dataView v = dataView b)
    (same : stable l = stable v) (name : UInt64) (ap : active v p) (lt : j < edgeCount v p) :
    ∃ out, Observed l out (edgePass v name p j) ∧ warningNames out = warningNames l ∧
      Both (fun f => runEdge f l name (addressOf v p j))
        (fun f => «run_edge$fuel» f l name (addressOf v p j)) ((), out) := by
  by_cases skip : edge_target v (addressOf v p j) = Vesper.none
  · have tgt : edge_target l (addressOf v p j) = Vesper.none := by
      change edge_target (stable l) _ = _
      rw [same]; exact skip
    refine ⟨l, (unchanged l).iff (by simp [edgePass, skip]), rfl, ⟨0, fun f => ?_⟩,
      skipMaskCost, fun f => ?_⟩
    · simp only [runEdge, openA, tgt, beq_self_eq_true]
      rfl
    · simp only [«run_edge$fuel», «$block_run_edge_0$fuel», «$block_run_edge_1$fuel»,
        tgt, beq_self_eq_true]
      rfl
  · exact live_report ok view same name ap lt skip

def remaining (test : UInt64 → Prop) (i n : UInt64) :=
  ∀ j, i ≤ j → j < n → test j

theorem remaining_step {i n : UInt64} (test : UInt64 → Prop) (lt : i < n) :
    test i ∧ remaining test (i + 1) n ↔ remaining test i n := by
  have step := successor lt
  unfold remaining
  simp only [UInt64.le_iff_toNat_le, UInt64.lt_iff_toNat_lt] at *
  constructor
  · rintro ⟨now, next⟩ j le small
    by_cases eq : i = j
    · rwa [← eq]
    · have : i.toNat ≠ j.toNat := fun e => eq (UInt64.toNat_inj.mp e)
      exact next j (by omega) small
  · exact fun all => ⟨all i (Nat.le_refl _) lt, fun j le => all j (by omega)⟩

theorem remaining_done {i n : UInt64} (test : UInt64 → Prop) (done : ¬ i < n) :
    True ↔ remaining test i n := by
  refine ⟨fun _ => ?_, fun _ => trivial⟩
  intro j le small
  exact False.elim (done (UInt64.lt_of_le_of_lt le small))

abbrev loopBodyCost : Nat := 3
abbrev loopExitCost : Nat := 2

theorem edge_reports {l : L} (ok : Declarations b) (view : dataView v = dataView b)
    (same : stable l = stable v) (name : UInt64) (ap : active v p) (i : UInt64) :
    ∃ out, Observed l out (remaining (edgePass v name p) i (edgeCount v p)) ∧
      warningNames out = warningNames l ∧
      Both (fun f => edgeLoop f i (edgeCount v p) (beginEdge v p) name l)
        (fun f => «$block_run_node_19$fuel» f i (edgeCount v p) (beginEdge v p) name l)
        ((), out) := by
  by_cases lt : i < edgeCount v p
  · obtain ⟨mid, first, one, edge⟩ := edge_report ok view same name ap lt
    obtain ⟨out, last, two, rest⟩ := edge_reports ok view (first.frame.trans same) name ap (i + 1)
    obtain ⟨x, rx, cx⟩ := edge.bound
    obtain ⟨y, ry, cy⟩ := rest.bound
    let k := x + y
    refine ⟨out, (first.thenRun last).iff (remaining_step _ lt), two.trans one,
      ⟨k + 1, fun f => ?_⟩,
      k + loopBodyCost, fun f => ?_⟩
    · have r := rx (f + k) (by unfold k; omega)
      unfold addressOf at r
      rw [← Nat.add_assoc, edgeLoop]
      simp only [openT19, decide_eq_true lt, r]
      exact ry (f + k) (by unfold k; omega)
    · have r := cx (f + k + 1) (by unfold k; omega)
      unfold addressOf at r
      rw [← Nat.add_assoc]
      simp only [«$block_run_node_19$fuel», «$block_run_node_20$fuel»,
        «$block_run_node_22$fuel», decide_eq_true lt, r, Bind.bind, Option.bind]
      exact cy (f + k) (by unfold k; omega)
  · refine ⟨l, (unchanged l).iff (remaining_done _ lt), rfl, ⟨1, fun f => ?_⟩,
      loopExitCost, fun f => ?_⟩
    · rw [edgeLoop]
      simp only [openT19, decide_eq_false lt]
      rfl
    · simp only [«$block_run_node_19$fuel», «$block_run_node_21$fuel», decide_eq_false lt]
      rfl
termination_by (edgeCount v p).toNat - i.toNat
decreasing_by
  rw [successor lt]
  have : i.toNat < (edgeCount v p).toNat := lt
  omega

end

section


abbrev ffiSubject := "package.forbid_unsafe_ffi"
abbrev ffiMessage := "reachable package requires foreign authority"
abbrev ffiCost : Nat := 7
abbrev foreignTail : Nat := 4
abbrev warningTail : Nat := 2
abbrev ffiEndCost : Nat := 3

def edgePolicy (v : L) (name p : UInt64) :=
  remaining (edgePass v name p) 0 (edgeCount v p)

variable {b v l : L} {p : UInt64}

theorem edge_bounds (same : stable l = stable v) (p : UInt64) :
    edgeCount l p = edgeCount v p ∧ beginEdge l p = beginEdge v p := by
  change edgeCount (stable l) p = edgeCount (stable v) p ∧
    beginEdge (stable l) p = beginEdge (stable v) p
  rw [same]
  exact ⟨rfl, rfl⟩

theorem ffi_reports (ok : Declarations b) (view : dataView v = dataView b)
    (same : stable l = stable v) (name base : UInt64) (ap : active v p) (i n : UInt64) :
    ∃ out, Observed l out (edgePolicy v name p) ∧ foreignDecision l out name base i n ∧
      Both (fun f => ffiLoop f i n name base l p)
        (fun f => «$block_run_node_8$fuel» f i n name base l p) ((), out) := by
  by_cases lt : i < n
  · obtain ⟨value, test⟩ := foreign_call l (sw l.clist i)
    obtain ⟨x, rx, cx⟩ := test.bound
    by_cases hit : (sbool l.rrow (add base i) && value) = true
    · obtain ⟨bit, yes⟩ := Bool.and_eq_true_iff.mp hit
      subst value
      obtain ⟨mid, first, issued, warn⟩ := warning_result l name ffiSubject ffiMessage
      obtain ⟨out, last, kept, rest⟩ := edge_reports ok view (first.frame.trans same) name ap 0
      obtain ⟨count, start⟩ := edge_bounds (first.frame.trans same) p
      obtain ⟨y, ry, cy⟩ := warn.bound
      obtain ⟨z, rz, cz⟩ := rest.bound
      simp only [edgeCount, beginEdge, nodeStride] at count start
      let k := x + y + z
      refine ⟨out, (first.thenRun last).iff (by rw [true_and]; rfl), ?_,
        ⟨k + 1, fun f => ?_⟩, k + ffiCost, fun f => ?_⟩
      · intro valid
        have now : requested l base i :=
          (foreign_test l base i true test (valid i (by omega) lt)).mp hit
        exact ⟨fun _ => kept.trans issued, fun none => False.elim (none ⟨i, by omega, lt, now⟩)⟩
      · have r := rx (f + k) (by unfold k; omega)
        have t := ry (f + k) (by unfold k; omega)
        unfold unsafeWarning ffiSubject ffiMessage at t
        rw [← Nat.add_assoc, ffiLoop]
        simp only [openT8, decide_eq_true lt, bit, r, t, count, start]
        exact rz (f + k) (by unfold k; omega)
      · have r := cx (f + k + foreignTail) (by unfold k; omega)
        have t := cy (f + k + warningTail) (by unfold k; omega)
        unfold unsafeWarning ffiSubject ffiMessage at t
        rw [← Nat.add_assoc]
        simp only [«$block_run_node_8$fuel», «$block_run_node_9$fuel»,
          «$block_run_node_11$fuel», «$block_run_node_13$fuel», «$block_run_node_14$fuel»,
          «$block_run_node_10$fuel», «$block_run_node_7$fuel», decide_eq_true lt,
          bit, r, t, count, start, Bind.bind, Option.bind]
        exact cz (f + k) (by unfold k; omega)
    · obtain ⟨out, last, tail, rest⟩ := ffi_reports ok view same name base ap (i + 1) n
      obtain ⟨y, ry, cy⟩ := rest.bound
      let k := x + y
      refine ⟨out, last, foreign_skipped l out name base i n lt ?_ tail,
        ⟨k + 1, fun f => ?_⟩, k + ffiCost, fun f => ?_⟩
      · exact fun valid => mt (foreign_test l base i value test valid).mpr hit
      · have r := rx (f + k) (by unfold k; omega)
        have t := ry (f + k) (by unfold k; omega)
        rw [← Nat.add_assoc, ffiLoop]
        cases bit : sbool l.rrow (add base i) <;> cases value <;>
          simp only [bit, Bool.and_false, Bool.false_and, not_true_eq_false,
            Bool.and_self] at hit <;> try contradiction
        all_goals
          simp only [openT8, decide_eq_true lt, bit, r]
          exact t
      · have r := cx (f + k + foreignTail) (by unfold k; omega)
        have t := cy (f + k) (by unfold k; omega)
        rw [← Nat.add_assoc]
        cases bit : sbool l.rrow (add base i) <;> cases value <;>
          simp only [bit, Bool.and_false, Bool.false_and, not_true_eq_false,
            Bool.and_self] at hit <;> try contradiction
        all_goals
          simp only [«$block_run_node_8$fuel», «$block_run_node_9$fuel»,
            «$block_run_node_11$fuel», «$block_run_node_12$fuel», «$block_run_node_13$fuel»,
            «$block_run_node_15$fuel», «$block_run_node_16$fuel», «$block_run_node_18$fuel»,
            decide_eq_true lt, bit, r, Bind.bind, Option.bind]
          exact t
  · obtain ⟨out, last, kept, rest⟩ := edge_reports ok view same name ap 0
    obtain ⟨count, start⟩ := edge_bounds same p
    simp only [edgeCount, beginEdge, nodeStride] at count start
    obtain ⟨⟨k, run⟩, j, check⟩ := rest
    refine ⟨out, last, ?_, ⟨k + 1, fun f => ?_⟩, j + ffiEndCost, fun f => ?_⟩
    · intro _
      have endAt : n.toNat ≤ i.toNat := Nat.le_of_not_lt lt
      exact ⟨fun ⟨_, _, _, _⟩ => by omega, fun _ => kept⟩
    · rw [← Nat.add_assoc, ffiLoop]
      simp only [openT8, decide_eq_false lt, count, start]
      exact run f
    · rw [← Nat.add_assoc]
      simp only [«$block_run_node_8$fuel», «$block_run_node_10$fuel»,
        «$block_run_node_7$fuel», decide_eq_false lt, count, start]
      exact check f
termination_by n.toNat - i.toNat
decreasing_by
  rw [successor lt]
  have : i.toNat < n.toNat := lt
  omega

end

section


theorem spelling_stable {v l : L} {off n : UInt64}
    (pool : v.pool.toList <+: l.pool.toList) (ok : InPool v off n) :
    InPool l off n ∧ spelling l off n = spelling v off n := by
  have fit : off.toNat + n.toNat ≤ v.pool.toList.length := by
    simpa using ok.inside
  have size := pool.length_le
  refine ⟨⟨?_, ok.fit⟩, ?_⟩
  · simpa using Nat.le_trans fit size
  · obtain ⟨rest, eq⟩ := pool
    unfold spelling
    rw [← eq, List.drop_append_of_le_length (by omega)]
    rw [List.take_append_of_le_length (by rw [List.length_drop]; omega)]

def namedCapability (l : L) (j : UInt64) :=
  foreignName (spelling l (soff l (sw l.clist j)) (slen l (sw l.clist j)))

def namedColumns (v : L) := validColumns v 0 v.nc

theorem column_names {v l : L} (same : stable l = stable v)
    (pool : v.pool.toList <+: l.pool.toList) (names : namedColumns v) (base : UInt64) :
    validColumns l 0 v.nc ∧ (found l base 0 v.nc ↔ found v base 0 v.nc) := by
  have ids : l.clist = v.clist := congrArg (a₁ := stable l) (a₂ := stable v) L.clist same
  have starts : l.roff = v.roff := congrArg (a₁ := stable l) (a₂ := stable v) L.roff same
  have lens : l.rlen = v.rlen := congrArg (a₁ := stable l) (a₂ := stable v) L.rlen same
  have slots : l.rrow = v.rrow := congrArg (a₁ := stable l) (a₂ := stable v) L.rrow same
  constructor
  · intro j lo hi
    change InPool l (sw l.roff (sw l.clist j)) (sw l.rlen (sw l.clist j))
    rw [ids, starts, lens]
    exact (spelling_stable pool (names j lo hi)).1
  · unfold found
    apply exists_congr
    intro j
    refine and_congr_right fun lo => and_congr_right fun hi => ?_
    change (sbool l.rrow (add base j) = true ∧ foreignName (spelling l
      (sw l.roff (sw l.clist j)) (sw l.rlen (sw l.clist j)))) ↔ _
    rw [ids, starts, lens, slots]
    exact and_congr Iff.rfl (iff_of_eq (congrArg foreignName (spelling_stable pool (names j lo hi)).2))

end

section


def warns (v : L) (p name : UInt64) :=
  active v p ∧ (man v (sw v.psel p)).name = name ∧
    (man v (sw v.psel p)).forbid = true ∧ found v (mul p v.nc) 0 v.nc

def listsWarnings (v l out : L) (policy : UInt64 → Prop) :=
  namedColumns v → v.pool.toList <+: l.pool.toList →
    ∃ ns, warningNames out = warningNames l ++ ns ∧ ∀ name, name ∈ ns ↔ policy name

theorem package_names {v l mid out : L} {p : UInt64} {m : Man}
    (ap : active v p) (read : man v (sw v.psel p) = m)
    (same : stable mid = stable v) (pool : l.pool.toList <+: mid.pool.toList)
    (prior : warningNames mid = warningNames l)
    (after : if m.forbid then foreignDecision mid out m.name (mul p v.nc) 0 v.nc
      else warningNames out = warningNames mid) : listsWarnings v l out (warns v p) := by
  intro names keep
  obtain ⟨valid, eq⟩ := column_names same (keep.trans pool) names (mul p v.nc)
  cases flag : m.forbid
  · simp only [flag, Bool.false_eq_true, ↓reduceIte] at after
    exact ⟨[], by simp [after, prior], by simp [warns, read, flag]⟩
  · simp only [flag, ↓reduceIte] at after
    obtain ⟨hit, miss⟩ := after valid
    by_cases foundNow : found v (mul p v.nc) 0 v.nc
    · refine ⟨[m.name], ?_, ?_⟩
      · rw [hit (eq.mpr foundNow), prior]
      · intro name
        simp [warns, read, flag, ap, foundNow, eq_comm]
    · refine ⟨[], ?_, ?_⟩
      · rw [miss (mt eq.mp foundNow), prior, List.append_nil]
      · simp [warns, read, foundNow]

def warningRange (v : L) (i name : UInt64) :=
  ∃ p : UInt64, i.toNat ≤ p.toNat ∧ warns v p name

theorem combine_names {v l mid out : L} {i : UInt64} (lt : i < v.np)
    (pool : l.pool.toList <+: mid.pool.toList)
    (now : listsWarnings v l mid (warns v i))
    (next : listsWarnings v mid out (warningRange v (i + 1))) :
    listsWarnings v l out (warningRange v i) := by
  intro names keep
  obtain ⟨xs, first, one⟩ := now names keep
  obtain ⟨ys, second, two⟩ := next names (keep.trans pool)
  refine ⟨xs ++ ys, by rw [second, first, List.append_assoc], ?_⟩
  intro name
  rw [List.mem_append, one, two]
  have step := successor lt
  constructor
  · rintro (a | ⟨p, later, w⟩)
    · exact ⟨i, Nat.le_refl _, a⟩
    · exact ⟨p, by omega, w⟩
  · rintro ⟨p, lo, w⟩
    by_cases eq : i = p
    · exact .inl (eq ▸ w)
    · have : i.toNat ≠ p.toNat := fun h => eq (UInt64.toNat_inj.mp h)
      exact .inr ⟨p, by omega, w⟩

end

section


def afterNode (f : Nat) (l : L) (p name nc : UInt64) (forbid : Bool) :=
  if forbid then ffiLoop f 0 nc name (mul p nc) l p
  else edgeLoop f 0 (edgeCount l p) (beginEdge l p) name l

noncomputable def afterFuel (f : Nat) (l : L) (p name nc : UInt64) (forbid : Bool) :
    Option (Unit × L) :=
  if forbid then «$block_run_node_5$fuel» f nc name (mul p nc) l p
  else «$block_run_node_6$fuel» f name l p

abbrev skipFfiCost : Nat := 2
abbrev packageSubject := "package.capability_ceiling"
abbrev packageMessage := "required capabilities exceed package ceiling: "

def nodePass (v : L) (p : UInt64) : Prop :=
  active v p → NodeRun v p { v with work := #[] } ∧
    edgePolicy v (man v (sw v.psel p)).name p

variable {b v l : L} {p : UInt64}

theorem after_report (ok : Declarations b) (view : dataView v = dataView b)
    (same : stable l = stable v) (ap : active v p) (name nc : UInt64) (forbid : Bool) :
    ∃ out, Observed l out (edgePolicy v name p) ∧
      (if forbid then foreignDecision l out name (mul p nc) 0 nc else warningNames out = warningNames l) ∧
      Both (fun f => afterNode f l p name nc forbid)
        (fun f => afterFuel f l p name nc forbid) ((), out) := by
  cases forbid
  · obtain ⟨out, seen, kept, ⟨k, run⟩, j, check⟩ := edge_reports ok view same name ap 0
    obtain ⟨count, start⟩ := edge_bounds same p
    refine ⟨out, seen, kept, ⟨k, fun f => ?_⟩, j + skipFfiCost, fun f => ?_⟩
    · simp only [afterNode, count, start]
      exact run f
    · rw [← Nat.add_assoc]
      simp only [edgeCount, beginEdge, nodeStride] at count start
      simp only [afterFuel, «$block_run_node_6$fuel», «$block_run_node_7$fuel», count, start]
      exact check f
  · obtain ⟨out, seen, issued, run, j, check⟩ := ffi_reports ok view same name (mul p nc) ap 0 nc
    refine ⟨out, seen, issued, run, j + 1, fun f => ?_⟩
    rw [← Nat.add_assoc]
    simp only [afterFuel, «$block_run_node_5$fuel»]
    exact check f

theorem active_report (ok : Declarations b) (view : dataView v = dataView b)
    (same : stable l = stable v) (ap : active v p) :
    ∃ out, Observed l out (nodePass v p) ∧ listsWarnings v l out (warns v p) ∧
      Both (fun f => runNode f l p) (fun f => «run_node$fuel» f l p) ((), out) := by
  have live := (view_active view).mp ap
  obtain ⟨m, selected⟩ := ok.packages p live
  have read := manifest_read view selected
  have valid := view_span view (ok.ceilings _ _ live selected)
  have ready := view_scratch view ok.scratch
  have pass : passes v (mul p v.nc) (ceilingSpan m) ↔ NodeRun v p { v with work := #[] } := by
    have actual := node_call ap read (emitted_mask valid ready (mul p v.nc))
    constructor
    · intro empty
      unfold passes at empty
      rwa [empty] at actual
    · exact fun yes => congrArg L.work (actual.unique yes)
  obtain ⟨ids, fits, empty, collect⟩ := scan_result same ready valid (mul p v.nc)
  let scan := { l with work := ids }
  obtain ⟨pool, grows, text⟩ := write_text scan packageSubject
  let title := { scan with pool }
  obtain ⟨mid, first, prior, send⟩ := report_result title packageEscape m.name (mark scan)
    (since title (mark scan)) packageMessage (Or.inl rfl) fits
  have original : Observed l title True :=
    ⟨rfl, grows, [], by simp [title, scan, noEscalation]⟩
  obtain ⟨out, last, after, rest⟩ := after_report ok view (first.frame.trans same) ap m.name l.nc m.forbid
  obtain ⟨x, rx, cx⟩ := collect.bound
  obtain ⟨y, ry, cy⟩ := text.bound
  obtain ⟨z, rz, cz⟩ := send.bound
  obtain ⟨w, rwCode, cw⟩ := rest.bound
  let k := x + y + z + w
  have nc : l.nc = v.nc := congrArg (a₁ := stable l) (a₂ := stable v) L.nc same
  have act : sbool l.hasn p = true := by
    change sbool (stable l).hasn p = true
    rw [same]; exact ap.2
  have manEq : man l (sw l.psel p) = m := by
    change man (stable l) (sw (stable l).psel p) = m
    rw [same]; exact read
  refine ⟨out, ((original.thenRun first).thenRun last).iff ?_, ?_, ⟨k, fun f => ?_⟩,
    k + callMaskCost, fun f => ?_⟩
  · simp only [true_and, nodePass, ap, true_implies, read]
    exact and_congr (empty.trans pass) Iff.rfl
  · rw [nc] at after
    exact package_names ap read (first.frame.trans same) (original.pool.trans first.pool) prior after
  · have r := rx (f + k) (by unfold k; omega)
    have t := ry (f + k) (by unfold k; omega)
    have u := rz (f + k) (by unfold k; omega)
    have tail := rwCode (f + k) (by unfold k; omega)
    simp only [← nc, title, scan, ceilingSpan, packageSubject, packageMessage, packageEscape] at r t u
    cases flag : m.forbid <;>
      simp only [afterNode, flag, runNode, openT, act, manEq, r, t, u] at tail ⊢ <;> exact tail
  · have r := cx (f + k) (by unfold k; omega)
    have t := cy (f + k) (by unfold k; omega)
    have u := cz (f + k) (by unfold k; omega)
    have tail := cw (f + k) (by unfold k; omega)
    simp only [← nc, title, scan, ceilingSpan, packageSubject, packageMessage, packageEscape] at r t u
    rw [← Nat.add_assoc]
    cases flag : m.forbid <;>
      simp only [afterFuel, flag, «run_node$fuel», «$block_run_node_0$fuel»,
        «$block_run_node_2$fuel», «$block_run_node_3$fuel», act, manEq, r, t, u,
        Bind.bind, Option.bind] at tail ⊢ <;> exact tail

end

section


def warnsFor (b : L) (name : UInt64) :=
  ∃ p m c, active b p ∧ Selected b p m ∧ m.forbid = true ∧ m.name = name ∧
    Uses (declarationGraph b) p c ∧ namedCapability b c

def warnedPackages (ds : List Diag) :=
  (ds.filter (fun d => d.code == unsafeWarning)).map Diag.pkg

def warningCoverage (b : L) (added : List Diag) :=
  namedColumns b → ∀ name, name ∈ warnedPackages added ↔ warnsFor b name

theorem warning_iff {b v : L} (ok : Declarations b) (view : dataView v = dataView b)
    (rows : ∀ p c, row b v p c ↔ Uses (declarationGraph b) p c) (name : UInt64) :
    warningRange v 0 name ↔ warnsFor b name := by
  have named : ∀ c, namedCapability v c = namedCapability b c := by
    intro c
    change namedCapability (dataView v) c = namedCapability (dataView b) c
    rw [view]
  have nc : v.nc = b.nc := congrArg (a₁ := dataView v) (a₂ := dataView b) L.nc view
  constructor
  · rintro ⟨p, _, ap, label, flag, c, _, hi, bit, foreign⟩
    have activeB := (view_active view).mp ap
    obtain ⟨m, selected⟩ := ok.packages p activeB
    have read := manifest_read view selected
    rw [read] at label flag
    rw [nc] at hi bit
    refine ⟨p, m, c, activeB, selected, flag, label, (rows p c).mp ⟨activeB, hi, bit⟩, ?_⟩
    rw [← named c]
    exact foreign
  · rintro ⟨p, m, c, ap, selected, flag, label, used, foreign⟩
    have read := manifest_read view selected
    obtain ⟨_, hi, bit⟩ := (rows p c).mpr used
    refine ⟨p, by simp, (view_active view).mpr ap, read ▸ label, read ▸ flag,
      c, by simp, ?_, ?_, ?_⟩
    · rwa [nc]
    · rw [nc]
      exact bit
    · rw [← named c] at foreign
      exact foreign

theorem warning_coverage {b v out : L} {added : List Diag}
    (ok : Declarations b) (view : dataView v = dataView b)
    (rows : ∀ p c, row b v p c ↔ Uses (declarationGraph b) p c)
    (seen : listsWarnings v v out (warningRange v 0))
    (diag : out.diags.toList = v.diags.toList ++ added) : warningCoverage b added := by
  intro valid name
  have names : namedColumns v := by
    intro j lo hi
    have nc : v.nc = b.nc := congrArg (a₁ := dataView v) (a₂ := dataView b) L.nc view
    rw [nc] at hi
    obtain ⟨inside, fit⟩ := valid j lo hi
    have ids : v.clist = b.clist := congrArg (a₁ := dataView v) (a₂ := dataView b) L.clist view
    have start : ∀ id, soff v id = soff b id := by
      intro id
      change soff (dataView v) id = soff (dataView b) id
      rw [view]
    have len : ∀ id, slen v id = slen b id := by
      intro id
      change slen (dataView v) id = slen (dataView b) id
      rw [view]
    have pool : v.pool = b.pool := congrArg (a₁ := dataView v) (a₂ := dataView b) L.pool view
    rw [ids, start, len]
    exact ⟨by rwa [pool], fit⟩
  obtain ⟨ns, eq, policy⟩ := seen names (by simp)
  simp only [warningNames, diag, List.filter_append, List.map_append, List.append_cancel_left_eq] at eq
  rw [← warning_iff ok view rows, ← policy]
  exact iff_of_eq (congrArg (fun xs => name ∈ xs) eq)

end

section


variable {b v l : L} {p : UInt64}

theorem node_report (ok : Declarations b) (view : dataView v = dataView b)
    (same : stable l = stable v) (lt : p < v.np) :
    ∃ out, Observed l out (nodePass v p) ∧ listsWarnings v l out (warns v p) ∧
      Both (fun f => runNode f l p) (fun f => «run_node$fuel» f l p) ((), out) := by
  cases live : sbool v.hasn p
  · have inactive : sbool l.hasn p = false := by
      change sbool (stable l).hasn p = false
      rw [same]; exact live
    refine ⟨l, (unchanged l).iff (by simp [nodePass, active, live]), ?_, ⟨0, fun f => ?_⟩,
      skipMaskCost, fun f => ?_⟩
    · exact fun _ _ => ⟨[], by simp, by simp [warns, active, live]⟩
    · simp only [runNode, openT, inactive]
      rfl
    · simp only [«run_node$fuel», «$block_run_node_0$fuel», «$block_run_node_1$fuel», inactive]
      rfl
  · exact active_report ok view same ⟨lt, live⟩

theorem node_reports {l : L} (ok : Declarations b) (view : dataView v = dataView b)
    (same : stable l = stable v) (i : UInt64) :
    ∃ out, Observed l out (remaining (nodePass v) i v.np) ∧
      listsWarnings v l out (warningRange v i) ∧
      Both (fun f => nodeLoop f i v.np l)
        (fun f => «$block_final_checks_1$fuel» f i v.np l) ((), out) := by
  by_cases lt : i < v.np
  · obtain ⟨mid, first, one, node⟩ := node_report ok view same lt
    obtain ⟨out, last, two, rest⟩ := node_reports ok view (first.frame.trans same) (i + 1)
    obtain ⟨x, rx, cx⟩ := node.bound
    obtain ⟨y, ry, cy⟩ := rest.bound
    let k := x + y
    refine ⟨out, (first.thenRun last).iff (remaining_step _ lt),
      combine_names lt first.pool one two, ⟨k + 1, fun f => ?_⟩,
      k + loopBodyCost, fun f => ?_⟩
    · have r := rx (f + k) (by unfold k; omega)
      rw [← Nat.add_assoc, nodeLoop]
      simp only [openS1, decide_eq_true lt, r]
      exact ry (f + k) (by unfold k; omega)
    · have r := cx (f + k + 1) (by unfold k; omega)
      rw [← Nat.add_assoc]
      simp only [«$block_final_checks_1$fuel», «$block_final_checks_2$fuel»,
        «$block_final_checks_4$fuel», decide_eq_true lt, r, Bind.bind, Option.bind]
      exact cy (f + k) (by unfold k; omega)
  · refine ⟨l, (unchanged l).iff (remaining_done _ lt), ?_, ⟨1, fun f => ?_⟩,
      loopExitCost, fun f => ?_⟩
    · intro _ _
      refine ⟨[], by simp, fun name => ⟨by simp, ?_⟩⟩
      rintro ⟨p, lo, warn⟩
      exact False.elim (lt (UInt64.lt_of_le_of_lt lo warn.1.1))
    · rw [nodeLoop]
      simp only [openS1, decide_eq_false lt]
      rfl
    · simp only [«$block_final_checks_1$fuel», «$block_final_checks_3$fuel», decide_eq_false lt]
      rfl
termination_by v.np.toNat - i.toNat
decreasing_by
  rw [successor lt]
  have : i.toNat < v.np.toNat := lt
  omega

abbrev finalEntryCost : Nat := 2

theorem all_reports (ok : Declarations b) (view : dataView v = dataView b) :
    ∃ out, Observed v out (Decisions v) ∧ listsWarnings v v out (warningRange v 0) ∧
      Both (fun f => runChecks f v) (fun f => «final_checks$fuel» f v) ((), out) := by
  obtain ⟨out, seen, names, run, j, check⟩ := node_reports ok view (l := v) rfl 0
  refine ⟨out, seen.iff ?_, names, run, j + finalEntryCost, fun f => ?_⟩
  · constructor
    · intro all p active
      obtain ⟨node, edges⟩ := all p UInt64.zero_le active.1 active
      exact ⟨node, fun j => edges j UInt64.zero_le⟩
    · intro all p _ _ active
      obtain ⟨node, edges⟩ := all p active
      exact ⟨node, fun j _ => edges j⟩
  · rw [← Nat.add_assoc]
    simp only [«final_checks$fuel», «$block_final_checks_0$fuel»]
    exact check f

-- The list suffix is measured before finish_snapshot sorts and commits
-- diagnostics. Count capability escalations separately from the FFI policy.
theorem checked_reports (ok : Declarations b) :
    ∃ l v out added, IndexRuns (.build b) l ∧ Runs (.entry l) v ∧
      Both (fun f => runChecks f v) (fun f => «final_checks$fuel» f v) ((), out) ∧
      (∀ p c, row b out p c ↔ Uses (declarationGraph b) p c) ∧
      stable (dataView out) = stable (dataView b) ∧
      out.diags.toList = b.diags.toList ++ added ∧
      (noEscalation added ↔ ∃ solution, Checked (declarationGraph b) solution) ∧
      warningCoverage b added := by
  obtain ⟨l, index, layout, valid⟩ := forward_input (declaration_input ok)
  obtain ⟨v, run, frame, _, rows⟩ := emitted_closure valid
  have exactRows : ∀ p c, row b v p c ↔ Uses (declarationGraph b) p c := by
    intro p c
    change row (forward b) v p c ↔ _
    rw [← layout.source]
    exact rows p c
  have view := view_eq layout frame
  obtain ⟨out, state, names, final⟩ := all_reports ok view
  obtain ⟨added, diag, result⟩ := state.result
  have same : v.diags = b.diags := congrArg (a₁ := dataView v) (a₂ := dataView b) L.diags view
  have coverage := warning_coverage ok view exactRows names diag
  rw [same] at diag
  refine ⟨l, v, out, added, index, run, final, ?_, ?_, diag,
    result.trans (decisions_iff ok view exactRows), coverage⟩
  · intro p c
    change row b (stable out) p c ↔ _
    rw [state.frame]
    exact exactRows p c
  · rw [← view]
    exact congrArg dataView state.frame

end

section


def nativeLoop : Nat → UInt64 → UInt64 → UInt64 → UInt64 → UInt64 → UInt64 →
    UInt64 → UInt64 → UInt64 → UInt64 → UInt64 → L → UInt64 → Unit × L
  | 0 => fun _ _ _ _ _ _ _ _ _ _ _ _ _ => default
  | f + 1 => openU23 (nativeLoop f)

def dependencyLoop : Nat → UInt64 → UInt64 → UInt64 → UInt64 → UInt64 → UInt64 →
    UInt64 → UInt64 → UInt64 → UInt64 → UInt64 → L → UInt64 → Unit × L
  | 0 => fun _ _ _ _ _ _ _ _ _ _ _ _ _ => default
  | f + 1 => openU19 (dependencyLoop f) (nativeLoop f)

def featureLoop : Nat → UInt64 → UInt64 → UInt64 → UInt64 → UInt64 → UInt64 → L → UInt64 → Unit × L
  | 0 => fun _ _ _ _ _ _ _ _ => default
  | f + 1 => openU12 (featureLoop f) (dependencyLoop f)

def requiredLoop : Nat → UInt64 → UInt64 → UInt64 → UInt64 → L → UInt64 → Unit × L
  | 0 => fun _ _ _ _ _ _ => default
  | f + 1 => openU5 (requiredLoop f) (featureLoop f)

def storeNode (f : Nat) := openU (requiredLoop f)

abbrev nativeStride : UInt64 := 3
abbrev nativeReq : UInt64 := 2
abbrev spanNativeAt : UInt64 := 2
abbrev spanNativeCount : UInt64 := 3
abbrev copyEdgeCost : Nat := 3
abbrev finishBlockCost : Nat := 2
abbrev copyIdCost : Nat := 5

def pushNative (l : L) (start i : UInt64) : L :=
  let index := add start (mul i nativeStride)
  let name := sw l.eb index
  { l with
    usedsys := (setb l.usedsys name true).2
    gs := l.gs.push ⟨name, sw l.eb (inc index), sw l.eb (add index nativeReq)⟩ }

def pushDependency (l : L) (start i : UInt64) : L :=
  { l with ge := l.ge.push (sw l.ea (add start i)) }

def appendNode (l : L) (p ra rn fa fn ea en sa sn : UInt64) : L :=
  { l with gn := l.gn.push ⟨sw l.pname p, sw l.psel p, ra, rn, fa, fn, ea, en, sa, sn⟩ }

def storeMany (action : L → UInt64 → L) (l : L) (i : UInt64) : Nat → L
  | 0 => l
  | n + 1 => storeMany action (action l i) (i + 1) n

theorem native_copy (l : L) (i n fn en start sn ea sa ra rn fa p : UInt64)
    (remaining : Nat) (fit : i.toNat + remaining = n.toNat) :
    Both (fun f => nativeLoop f i n fn en start sn ea sa ra rn fa l p)
      (fun f => «$block_commit_node_23$fuel» f i n fn en start sn ea sa ra rn fa l p)
      ((), appendNode (storeMany (fun v => pushNative v start) l i remaining) p ra rn fa fn ea en sa sn) := by
  induction remaining generalizing i l with
  | zero =>
    have eq := UInt64.toNat_inj.mp fit
    subst i
    refine ⟨⟨1, fun f => ?_⟩, finishBlockCost, fun f => ?_⟩
    · rw [nativeLoop]
      simp only [openU23, decide_eq_false (UInt64.lt_irrefl n)]
      rfl
    · simp only [«$block_commit_node_23$fuel», «$block_commit_node_25$fuel»,
        decide_eq_false (UInt64.lt_irrefl n)]
      rfl
  | succ left ih =>
    have lt : i < n := UInt64.lt_iff_toNat_lt.mpr (by omega)
    obtain ⟨⟨k, run⟩, j, check⟩ := ih (pushNative l start i) (i + 1) (by rw [successor lt]; omega)
    refine ⟨⟨k + 1, fun f => ?_⟩, j + copyEdgeCost, fun f => ?_⟩
    · rw [← Nat.add_assoc, nativeLoop]
      simp only [openU23, decide_eq_true lt]
      exact run f
    · rw [← Nat.add_assoc]
      simp only [«$block_commit_node_23$fuel», «$block_commit_node_24$fuel»,
        «$block_commit_node_26$fuel», decide_eq_true lt]
      exact check f

def copySystems (l : L) (p ra rn fa fn ea en start sn : UInt64) :=
  let systems := storeMany (fun v => pushNative v start) l 0 sn.toNat
  appendNode systems p ra rn fa fn ea en l.gs.size.toUInt64 sn

theorem dependency_copy (l : L) (i n fn start en sys sn ea ra rn fa p : UInt64)
    (remaining : Nat) (fit : i.toNat + remaining = n.toNat) :
    Both (fun f => dependencyLoop f i n fn start en sys sn ea ra rn fa l p)
      (fun f => «$block_commit_node_19$fuel» f i n fn start en sys sn ea ra rn fa l p)
      ((), copySystems (storeMany (fun v => pushDependency v start) l i remaining)
        p ra rn fa fn ea en sys sn) := by
  induction remaining generalizing i l with
  | zero =>
    have eq := UInt64.toNat_inj.mp fit
    subst i
    obtain ⟨⟨k, run⟩, j, check⟩ :=
      native_copy l 0 sn fn en sys sn ea l.gs.size.toUInt64 ra rn fa p sn.toNat (by simp)
    refine ⟨⟨k + 1, fun f => ?_⟩, j + finishBlockCost, fun f => ?_⟩
    · rw [← Nat.add_assoc, dependencyLoop]
      simp only [openU19, decide_eq_false (UInt64.lt_irrefl n)]
      exact run f
    · rw [← Nat.add_assoc]
      simp only [«$block_commit_node_19$fuel», «$block_commit_node_21$fuel»,
        decide_eq_false (UInt64.lt_irrefl n)]
      exact check f
  | succ left ih =>
    have lt : i < n := UInt64.lt_iff_toNat_lt.mpr (by omega)
    obtain ⟨⟨k, run⟩, j, check⟩ := ih (pushDependency l start i) (i + 1) (by rw [successor lt]; omega)
    refine ⟨⟨k + 1, fun f => ?_⟩, j + copyEdgeCost, fun f => ?_⟩
    · rw [← Nat.add_assoc, dependencyLoop]
      simp only [openU19, decide_eq_true lt]
      exact run f
    · rw [← Nat.add_assoc]
      simp only [«$block_commit_node_19$fuel», «$block_commit_node_20$fuel»,
        «$block_commit_node_22$fuel», decide_eq_true lt]
      exact check f

def copyEdges (l : L) (p ra rn fa : UInt64) :=
  let atSys := sw l.nfirst (add (mul p nodeStride) spanNativeAt)
  let systems := sw l.nfirst (add (mul p nodeStride) spanNativeCount)
  let n := edgeCount l p
  let edges := storeMany (fun v => pushDependency v (beginEdge l p)) l 0 n.toNat
  copySystems edges p ra rn fa (l.gids.size.toUInt64 - fa) l.ge.size.toUInt64 n atSys systems

-- Collect the set columns in encounter order, including repeated IDs.
def picked (bits : Array Bool) (names : Words) (base i : UInt64) : Nat → List UInt64
  | 0 => []
  | n + 1 =>
    let tail := picked bits names base (i + 1) n
    if sbool bits (add base i) then sw names i :: tail else tail

def addIds (l : L) (xs : List UInt64) : L :=
  { l with gids := l.gids ++ xs.toArray }

theorem addIds_cons (l : L) (x : UInt64) (xs : List UInt64) :
    addIds l (x :: xs) = addIds { l with gids := l.gids.push x } xs := by
  unfold addIds
  simp [← Array.append_singleton, Array.append_assoc]

end

section


theorem feature_copy (l : L) (i n ra rn fa base p : UInt64)
    (remaining : Nat) (fit : i.toNat + remaining = n.toNat) :
    Both (fun f => featureLoop f i n ra rn fa base l p)
      (fun f => «$block_commit_node_12$fuel» f i n ra rn fa base l p)
      ((), copyEdges (addIds l (picked l.nrow l.flist base i remaining)) p ra rn fa) := by
  induction remaining generalizing i l with
  | zero =>
    have eq := UInt64.toNat_inj.mp fit
    subst i
    obtain ⟨⟨k, run⟩, j, check⟩ :=
      dependency_copy l 0 (edgeCount l p) (l.gids.size.toUInt64 - fa) (beginEdge l p)
        (edgeCount l p) (sw l.nfirst (add (mul p nodeStride) spanNativeAt))
        (sw l.nfirst (add (mul p nodeStride) spanNativeCount)) l.ge.size.toUInt64 ra rn fa p
        (edgeCount l p).toNat (by simp)
    refine ⟨⟨k + 1, fun f => ?_⟩, j + finishBlockCost, fun f => ?_⟩
    · rw [← Nat.add_assoc, featureLoop]
      simp only [openU12, decide_eq_false (UInt64.lt_irrefl n), picked, addIds,
       Array.append_empty]
      exact run f
    · rw [← Nat.add_assoc]
      simp only [«$block_commit_node_12$fuel», «$block_commit_node_14$fuel»,
        decide_eq_false (UInt64.lt_irrefl n), picked, addIds, Array.append_empty]
      exact check f
  | succ left ih =>
    have lt : i < n := UInt64.lt_iff_toNat_lt.mpr (by omega)
    let next := if sbool l.nrow (add base i) then { l with gids := l.gids.push (sw l.flist i) } else l
    obtain ⟨⟨k, run⟩, j, check⟩ := ih next (i + 1) (by rw [successor lt]; omega)
    refine ⟨⟨k + 1, fun f => ?_⟩, j + copyIdCost, fun f => ?_⟩
    · rw [← Nat.add_assoc, featureLoop, picked]
      cases bit : sbool l.nrow (add base i) <;>
        simp only [openU12, decide_eq_true lt, next, bit, ↓reduceIte, Bool.false_eq_true,
          addIds_cons] at run ⊢ <;> exact run f
    · rw [← Nat.add_assoc, picked]
      cases bit : sbool l.nrow (add base i) <;>
        simp only [«$block_commit_node_12$fuel», «$block_commit_node_13$fuel»,
          «$block_commit_node_15$fuel», «$block_commit_node_16$fuel»,
          «$block_commit_node_17$fuel», «$block_commit_node_18$fuel»,
          decide_eq_true lt, next, bit, ↓reduceIte, Bool.false_eq_true,
          addIds_cons] at check ⊢ <;> exact check f

def features (l : L) (p : UInt64) :=
  picked l.nrow l.flist (mul p l.nf) 0 l.nf.toNat

def copyFeatures (l : L) (p ra : UInt64) :=
  copyEdges (addIds l (features l p)) p ra (l.gids.size.toUInt64 - ra) l.gids.size.toUInt64

theorem required_copy (l : L) (i n base ra p : UInt64)
    (remaining : Nat) (fit : i.toNat + remaining = n.toNat) :
    Both (fun f => requiredLoop f i n base ra l p)
      (fun f => «$block_commit_node_5$fuel» f i n base ra l p)
      ((), copyFeatures (addIds l (picked l.rrow l.clist base i remaining)) p ra) := by
  induction remaining generalizing i l with
  | zero =>
    have eq := UInt64.toNat_inj.mp fit
    subst i
    obtain ⟨⟨k, run⟩, j, check⟩ :=
      feature_copy l 0 l.nf ra (l.gids.size.toUInt64 - ra) l.gids.size.toUInt64
        (mul p l.nf) p l.nf.toNat (by simp)
    refine ⟨⟨k + 1, fun f => ?_⟩, j + finishBlockCost, fun f => ?_⟩
    · rw [← Nat.add_assoc, requiredLoop]
      simp only [openU5, decide_eq_false (UInt64.lt_irrefl n), picked, addIds,
       Array.append_empty]
      exact run f
    · rw [← Nat.add_assoc]
      simp only [«$block_commit_node_5$fuel», «$block_commit_node_7$fuel»,
        decide_eq_false (UInt64.lt_irrefl n), picked, addIds, Array.append_empty]
      exact check f
  | succ left ih =>
    have lt : i < n := UInt64.lt_iff_toNat_lt.mpr (by omega)
    let next := if sbool l.rrow (add base i) then { l with gids := l.gids.push (sw l.clist i) } else l
    obtain ⟨⟨k, run⟩, j, check⟩ := ih next (i + 1) (by rw [successor lt]; omega)
    refine ⟨⟨k + 1, fun f => ?_⟩, j + copyIdCost, fun f => ?_⟩
    · rw [← Nat.add_assoc, requiredLoop, picked]
      cases bit : sbool l.rrow (add base i) <;>
        simp only [openU5, decide_eq_true lt, next, bit, ↓reduceIte, Bool.false_eq_true,
          addIds_cons] at run ⊢ <;> exact run f
    · rw [← Nat.add_assoc, picked]
      cases bit : sbool l.rrow (add base i) <;>
        simp only [«$block_commit_node_5$fuel», «$block_commit_node_6$fuel»,
          «$block_commit_node_8$fuel», «$block_commit_node_9$fuel»,
          «$block_commit_node_10$fuel», «$block_commit_node_11$fuel»,
          decide_eq_true lt, next, bit, ↓reduceIte, Bool.false_eq_true,
          addIds_cons] at check ⊢ <;> exact check f

def requirements (l : L) (p : UInt64) :=
  picked l.rrow l.clist (mul p l.nc) 0 l.nc.toNat

def snapshotNode (l : L) (p : UInt64) :=
  if sbool l.hasn p then copyFeatures (addIds l (requirements l p)) p l.gids.size.toUInt64
  else l

abbrev commitNodeCost : Nat := 4
abbrev skipNodeCost : Nat := 3

theorem store_node (l : L) (p : UInt64) :
    Both (fun f => storeNode f l p) (fun f => «commit_node$fuel» f l p) ((), snapshotNode l p) := by
  cases bit : sbool l.hasn p
  · refine ⟨⟨0, fun f => ?_⟩, skipNodeCost, fun f => ?_⟩
    · simp only [storeNode, openU, snapshotNode, bit]
      rfl
    · simp only [«commit_node$fuel», «$block_commit_node_0$fuel», «$block_commit_node_1$fuel»,
        snapshotNode, bit]
      rfl
  · obtain ⟨⟨k, run⟩, j, check⟩ :=
      required_copy l 0 l.nc (mul p l.nc) l.gids.size.toUInt64 p l.nc.toNat (by simp)
    refine ⟨⟨k, fun f => ?_⟩, j + commitNodeCost, fun f => ?_⟩
    · simp only [storeNode, openU, snapshotNode, bit]
      exact run f
    · rw [← Nat.add_assoc]
      simp only [«commit_node$fuel», «$block_commit_node_0$fuel», «$block_commit_node_2$fuel»,
        «$block_commit_node_3$fuel», snapshotNode, bit]
      exact check f

end

section


def systemLoop : Nat → UInt64 → UInt64 → UInt64 → UInt64 → UInt64 → UInt64 →
    UInt64 → UInt64 → UInt64 → UInt64 → UInt64 → L → UInt64 → Unit × L
  | 0 => fun _ _ _ _ _ _ _ _ _ _ _ _ _ => default
  | f + 1 => openV15 (systemLoop f)

def unusedLoop : Nat → UInt64 → UInt64 → UInt64 → UInt64 → UInt64 → UInt64 →
    UInt64 → UInt64 → UInt64 → L → UInt64 → Unit × L
  | 0 => fun _ _ _ _ _ _ _ _ _ _ _ => default
  | f + 1 => openV8 (unusedLoop f) (systemLoop f)

def rootLoop : Nat → UInt64 → UInt64 → UInt64 → UInt64 → UInt64 → UInt64 → UInt64 →
    L → UInt64 → Unit × L
  | 0 => fun _ _ _ _ _ _ _ _ _ => default
  | f + 1 => openV1 (rootLoop f) (unusedLoop f)

def storeRest (f : Nat) := openV (rootLoop f)

def commitLoop : Nat → UInt64 → UInt64 → UInt64 → UInt64 → UInt64 → L → Unit × L
  | 0 => fun _ _ _ _ _ _ => default
  | f + 1 => openJ1 (storeNode f) (storeRest f) (commitLoop f)

def runCommit (f : Nat) := openJ (commitLoop f)

def saved (l out : L) (na nn da dn : UInt64) : Prop :=
  ∃ gl ra rn ua un sa sn,
    out = { l with gl, snaps := l.snaps.push ⟨na, nn, ra, rn, ua, un, sa, sn, da, dn, dn == 0⟩ }

abbrev systemCost : Nat := 7
abbrev flagCost : Nat := 5
abbrev commitEntryCost : Nat := 2

theorem save_systems (l : L) (i n ra rn ua nn un sa sn da dn na : UInt64)
    (left : Nat) (fit : i.toNat + left = n.toNat) :
    ∃ out, saved l out na nn da dn ∧
      Both (fun f => systemLoop f i n ra rn ua nn un sa sn da dn l na)
        (fun f => «$block_commit_rest_15$fuel» f i n ra rn ua nn un sa sn da dn l na) ((), out) := by
  induction left generalizing i l sn with
  | zero =>
    have eq := UInt64.toNat_inj.mp fit
    subst i
    refine ⟨_, ⟨l.gl, ra, rn, ua, un, sa, sn, rfl⟩, ⟨1, fun f => ?_⟩, finishBlockCost, fun f => ?_⟩
    · rw [systemLoop]
      simp only [openV15, decide_eq_false (UInt64.lt_irrefl n)]
      rfl
    · simp only [«$block_commit_rest_15$fuel», «$block_commit_rest_17$fuel»,
        decide_eq_false (UInt64.lt_irrefl n)]
      rfl
  | succ left ih =>
    have lt : i < n := UInt64.lt_iff_toNat_lt.mpr (by omega)
    let used := (sw l.sysof i != Vesper.none) && sbool l.usedsys i
    let names := if used then (l.gl.push i).push (sw l.sysof i) else l.gl
    let count := if used then inc sn else sn
    obtain ⟨out, done, ⟨k, run⟩, j, check⟩ :=
      ih { l with gl := names } (i + 1) count (by rw [successor lt]; omega)
    refine ⟨out, done, ⟨k + 1, fun f => ?_⟩, j + systemCost, fun f => ?_⟩
    · rw [← Nat.add_assoc, systemLoop]
      cases present : (sw l.sysof i != Vesper.none) <;> cases bit : sbool l.usedsys i <;>
        simp only [openV15, decide_eq_true lt, names, count, used, present, bit] at run ⊢ <;>
        exact run f
    · rw [← Nat.add_assoc]
      cases present : (sw l.sysof i != Vesper.none) <;> cases bit : sbool l.usedsys i <;>
        simp only [«$block_commit_rest_15$fuel», «$block_commit_rest_16$fuel»,
          «$block_commit_rest_18$fuel», «$block_commit_rest_19$fuel», «$block_commit_rest_20$fuel»,
          «$block_commit_rest_21$fuel», «$block_commit_rest_22$fuel», «$block_commit_rest_23$fuel»,
          «$block_commit_rest_24$fuel», decide_eq_true lt, names, count, used, present, bit] at check ⊢ <;>
        exact check f

theorem save_unused (l : L) (i n ra limit rn ua nn da dn na : UInt64)
    (left : Nat) (fit : i.toNat + left = n.toNat) :
    ∃ out, saved l out na nn da dn ∧
      Both (fun f => unusedLoop f i n ra limit rn ua nn da dn l na)
        (fun f => «$block_commit_rest_8$fuel» f i n ra limit rn ua nn da dn l na) ((), out) := by
  induction left generalizing i l with
  | zero =>
    have eq := UInt64.toNat_inj.mp fit
    subst i
    obtain ⟨out, done, ⟨k, run⟩, j, check⟩ :=
      save_systems l 0 limit ra rn ua nn (l.gl.size.toUInt64 - ua) l.gl.size.toUInt64 0
        da dn na limit.toNat (by simp)
    refine ⟨out, done, ⟨k + 1, fun f => ?_⟩, j + finishBlockCost, fun f => ?_⟩
    · rw [← Nat.add_assoc, unusedLoop]
      simp only [openV8, decide_eq_false (UInt64.lt_irrefl n)]
      exact run f
    · rw [← Nat.add_assoc]
      simp only [«$block_commit_rest_8$fuel», «$block_commit_rest_10$fuel»,
        decide_eq_false (UInt64.lt_irrefl n)]
      exact check f
  | succ left ih =>
    have lt : i < n := UInt64.lt_iff_toNat_lt.mpr (by omega)
    let names := if !sbool l.reach i then l.gl.push (sw l.pname i) else l.gl
    obtain ⟨out, done, ⟨k, run⟩, j, check⟩ :=
      ih { l with gl := names } (i + 1) (by rw [successor lt]; omega)
    refine ⟨out, done, ⟨k + 1, fun f => ?_⟩, j + flagCost, fun f => ?_⟩
    · rw [← Nat.add_assoc, unusedLoop]
      cases bit : sbool l.reach i <;>
        simp only [openV8, decide_eq_true lt, names, bit] at run ⊢ <;> exact run f
    · rw [← Nat.add_assoc]
      cases bit : sbool l.reach i <;>
        simp only [«$block_commit_rest_8$fuel», «$block_commit_rest_9$fuel»,
          «$block_commit_rest_11$fuel», «$block_commit_rest_12$fuel»,
          «$block_commit_rest_13$fuel», «$block_commit_rest_14$fuel»,
          decide_eq_true lt, names, bit] at check ⊢ <;> exact check f

theorem save_root (l : L) (i n ra limit nn da dn na : UInt64)
    (left : Nat) (fit : i.toNat + left = n.toNat) :
    ∃ out, saved l out na nn da dn ∧
      Both (fun f => rootLoop f i n ra limit nn da dn l na)
        (fun f => «$block_commit_rest_1$fuel» f i n ra limit nn da dn l na) ((), out) := by
  induction left generalizing i l with
  | zero =>
    have eq := UInt64.toNat_inj.mp fit
    subst i
    obtain ⟨out, done, ⟨k, run⟩, j, check⟩ :=
      save_unused l 0 l.np ra limit (l.gl.size.toUInt64 - ra) l.gl.size.toUInt64 nn
        da dn na l.np.toNat (by simp)
    refine ⟨out, done, ⟨k + 1, fun f => ?_⟩, j + finishBlockCost, fun f => ?_⟩
    · rw [← Nat.add_assoc, rootLoop]
      simp only [openV1, decide_eq_false (UInt64.lt_irrefl n)]
      exact run f
    · rw [← Nat.add_assoc]
      simp only [«$block_commit_rest_1$fuel», «$block_commit_rest_3$fuel»,
        decide_eq_false (UInt64.lt_irrefl n)]
      exact check f
  | succ left ih =>
    have lt : i < n := UInt64.lt_iff_toNat_lt.mpr (by omega)
    let names := if sbool l.rootf i then l.gl.push i else l.gl
    obtain ⟨out, done, ⟨k, run⟩, j, check⟩ :=
      ih { l with gl := names } (i + 1) (by rw [successor lt]; omega)
    refine ⟨out, done, ⟨k + 1, fun f => ?_⟩, j + flagCost, fun f => ?_⟩
    · rw [← Nat.add_assoc, rootLoop]
      cases bit : sbool l.rootf i <;>
        simp only [openV1, decide_eq_true lt, names, bit] at run ⊢ <;> exact run f
    · rw [← Nat.add_assoc]
      cases bit : sbool l.rootf i <;>
        simp only [«$block_commit_rest_1$fuel», «$block_commit_rest_2$fuel»,
          «$block_commit_rest_4$fuel», «$block_commit_rest_5$fuel»,
          «$block_commit_rest_6$fuel», «$block_commit_rest_7$fuel»,
          decide_eq_true lt, names, bit] at check ⊢ <;> exact check f

theorem save_rest (l : L) (da dn na : UInt64) :
    ∃ out, saved l out na (l.gn.size.toUInt64 - na) da dn ∧
      Both (fun f => storeRest f l da dn na)
        (fun f => «commit_rest$fuel» f l da dn na) ((), out) := by
  obtain ⟨out, done, run, j, check⟩ :=
    save_root l 0 l.k l.gl.size.toUInt64 l.k (l.gn.size.toUInt64 - na) da dn na l.k.toNat (by simp)
  refine ⟨out, done, run, j + commitEntryCost, fun f => ?_⟩
  rw [← Nat.add_assoc]
  simp only [«commit_rest$fuel», «$block_commit_rest_0$fuel»]
  exact check f

end

section


-- commit_node and commit_rest return projected inout fields. The caller
-- keeps every other field from the input state.
def nodeFields (l v : L) : L :=
  { l with
    ge := v.ge, gids := v.gids, gn := v.gn, gs := v.gs, usedsys := v.usedsys,
    clist := v.clist, ea := v.ea, eb := v.eb, flist := v.flist, hasn := v.hasn,
    nc := v.nc, nf := v.nf, nfirst := v.nfirst, nrow := v.nrow, pname := v.pname,
    psel := v.psel, rrow := v.rrow }

def restFields (l v : L) : L :=
  { l with
    gl := v.gl, snaps := v.snaps, gn := v.gn, k := v.k, np := v.np, pname := v.pname,
    reach := v.reach, rootf := v.rootf, sysof := v.sysof, usedsys := v.usedsys }

theorem commit_step (f : Nat) (l : L) (n i na da dn : UInt64) :
    commitLoop (f + 1) n i na da dn l =
      if decide (i < n) then
        commitLoop f n (i + 1) na da dn (nodeFields l (storeNode f l i).2)
      else ((), restFields l (storeRest f l da dn na).2) := by
  rw [commitLoop]
  rfl

theorem commit_check (f : Nat) (l : L) (n i na da dn : UInt64) :
    «$block_commit_1$fuel» (m := Option) (f + finishBlockCost) n i na da dn l =
      if decide (i < n) then
        («commit_node$fuel» (m := Option) f l i).bind (fun r =>
          «$block_commit_4$fuel» f n i na da dn (nodeFields l r.2))
      else («commit_rest$fuel» (m := Option) f l da dn na).bind (fun r => some ((), restFields l r.2)) := by
  rfl

def withoutEdges (l : L) := { l with ge := #[], gs := #[], usedsys := #[] }

theorem store_frame (action : L → UInt64 → L)
    (preserves : ∀ l i, withoutEdges (action l i) = withoutEdges l)
    (l : L) (i : UInt64) (n : Nat) :
    withoutEdges (storeMany action l i n) = withoutEdges l := by
  induction n generalizing l i with
  | zero => rfl
  | succ n ih => rw [storeMany, ih, preserves]

theorem node_write (l v : L) (d : GNode) (eq : withoutEdges v = withoutEdges l) :
    nodeFields l { v with gn := v.gn.push d } = { v with gn := v.gn.push d } := by
  have result := congrArg (fun b => nodeFields b { v with gn := v.gn.push d }) eq.symm
  exact result

theorem node_fields (l : L) (p : UInt64) :
    nodeFields l (snapshotNode l p) = snapshotNode l p := by
  unfold snapshotNode
  split
  · let r := addIds l (requirements l p)
    let v := addIds r (features r p)
    let atSys := sw v.nfirst (add (mul p nodeStride) spanNativeAt)
    let systems := sw v.nfirst (add (mul p nodeStride) spanNativeCount)
    let edges := storeMany (fun w => pushDependency w (beginEdge v p)) v 0 (edgeCount v p).toNat
    let both := storeMany (fun w => pushNative w atSys) edges 0 systems.toNat
    have eq : withoutEdges both = withoutEdges v := by
      unfold both edges
      rw [store_frame (fun w => pushNative w atSys) (fun _ _ => rfl),
        store_frame (fun w => pushDependency w (beginEdge v p)) (fun _ _ => rfl)]
    have start (l : L) (ids : List UInt64) (v : L) : nodeFields (addIds l ids) v = nodeFields l v := rfl
    rw [← start l (requirements l p), ← start r (features r p)]
    unfold copyFeatures copyEdges copySystems appendNode
    exact node_write v both _ eq
  · rfl

theorem rest_fields {l out : L} {na nn da dn : UInt64}
    (done : saved l out na nn da dn) : restFields l out = out := by
  obtain ⟨_, _, _, _, _, _, _, rfl⟩ := done
  rfl

def savedRun (l out : L) (na da dn : UInt64) :=
  saved l out na (l.gn.size.toUInt64 - na) da dn

theorem save_nodes (l : L) (n i na da dn : UInt64) (left : Nat)
    (fit : i.toNat + left = n.toNat) :
    ∃ out, savedRun (storeMany snapshotNode l i left) out na da dn ∧
      Both (fun f => commitLoop f n i na da dn l)
        (fun f => «$block_commit_1$fuel» f n i na da dn l) ((), out) := by
  induction left generalizing i l with
  | zero =>
    have eq := UInt64.toNat_inj.mp fit
    subst i
    obtain ⟨out, done, ⟨k, run⟩, j, check⟩ := save_rest l da dn na
    refine ⟨out, done, ⟨k + 1, fun f => ?_⟩, j + finishBlockCost, fun f => ?_⟩
    · rw [← Nat.add_assoc, commit_step, decide_eq_false (UInt64.lt_irrefl n)]
      simp only [Bool.false_eq_true, ↓reduceIte, run, rest_fields done]
    · rw [← Nat.add_assoc, commit_check, decide_eq_false (UInt64.lt_irrefl n)]
      simp only [Bool.false_eq_true, ↓reduceIte, check, Option.bind, rest_fields done]
  | succ left ih =>
    have lt : i < n := UInt64.lt_iff_toNat_lt.mpr (by omega)
    obtain ⟨out, done, tail⟩ := ih (snapshotNode l i) (i + 1) (by rw [successor lt]; omega)
    obtain ⟨x, rx, cx⟩ := (store_node l i).bound
    obtain ⟨y, ry, cy⟩ := tail.bound
    let k := x + y
    refine ⟨out, done, ⟨k + 1, fun f => ?_⟩, k + loopBodyCost, fun f => ?_⟩
    · have r := rx (f + k) (by unfold k; omega)
      rw [← Nat.add_assoc, commit_step, decide_eq_true lt, ite_eq_left rfl, r]
      simp only [node_fields]
      exact ry (f + k) (by unfold k; omega)
    · have r := cx (f + k + 1) (by unfold k; omega)
      rw [← Nat.add_assoc, show f + k + loopBodyCost = f + k + 1 + finishBlockCost from rfl,
        commit_check, decide_eq_true lt, ite_eq_left rfl, r]
      simp only [Option.bind, node_fields, «$block_commit_4$fuel»]
      exact cy (f + k) (by unfold k; omega)

theorem save_snapshot (l : L) (da dn : UInt64) :
    ∃ out, savedRun (storeMany snapshotNode l 0 l.np.toNat) out l.gn.size.toUInt64 da dn ∧
      Both (fun f => runCommit f l da dn) (fun f => «commit$fuel» f l da dn) ((), out) := by
  obtain ⟨out, done, run, j, check⟩ := save_nodes l l.np 0 l.gn.size.toUInt64 da dn l.np.toNat (by simp)
  refine ⟨out, done, run, j + commitEntryCost, fun f => ?_⟩
  rw [← Nat.add_assoc]
  simp only [«commit$fuel», «$block_commit_0$fuel»]
  exact check f

end

section


-- Lists of columns and packages in the order used by their source loops.
def kept (present : UInt64 → Bool) (i n : Nat) :=
  (((List.range' i n).map Nat.toUInt64).filter present)

theorem kept_step (present : UInt64 → Bool) (i n : Nat) :
    kept present i (n + 1) =
      if present i.toUInt64 then i.toUInt64 :: kept present (i + 1) n else kept present (i + 1) n := by
  simp [kept, List.range'_succ, List.filter_cons]

theorem kept_member (present : UInt64 → Bool) (n c : UInt64) :
    c ∈ kept present 0 n.toNat ↔ c < n ∧ present c = true := by
  simp only [kept, List.mem_filter, List.mem_map, List.mem_range', Nat.one_mul, Nat.zero_add]
  constructor
  · rintro ⟨⟨i, ⟨j, lt, rfl⟩, rfl⟩, yes⟩
    have eq : i.toUInt64.toNat = i :=
      Nat.mod_eq_of_lt (Nat.lt_trans lt (UInt64.toNat_lt n))
    exact ⟨UInt64.lt_iff_toNat_lt.mpr (by rwa [eq]), yes⟩
  · exact fun h => ⟨⟨c.toNat, ⟨c.toNat, h.1, rfl⟩, by simp⟩, h.2⟩

theorem picked_range (bits : Array Bool) (names : Words) (base i : UInt64)
    (n : Nat) (fit : i.toNat + n < UInt64.size) :
    picked bits names base i n =
      (kept (fun c => sbool bits (add base c)) i.toNat n).map (sw names) := by
  induction n generalizing i with
  | zero => simp [picked, kept]
  | succ n ih =>
    have step : (i + 1).toNat = i.toNat + 1 := by
      rw [UInt64.toNat_add]
      exact Nat.mod_eq_of_lt (show i.toNat + 1 < UInt64.size by omega)
    rw [picked, kept_step, ih (i + 1) (by rw [step]; omega), step]
    have eq : i.toNat.toUInt64 = i := by simp
    simp only [eq]
    split <;> rfl

theorem picked_length (bits : Array Bool) (names : Words) (base i : UInt64) (n : Nat) :
    (picked bits names base i n).length ≤ n := by
  induction n generalizing i with
  | zero => simp [picked]
  | succ n ih =>
    rw [picked]
    specialize ih (i + 1)
    split
    · rw [List.length_cons]; omega
    · omega

def selectedNodes (l : L) := kept (sbool l.hasn) 0 l.np.toNat

theorem selected_nodes (l : L) (p : UInt64) : p ∈ selectedNodes l ↔ active l p :=
  kept_member _ _ _

theorem required_member (l : L) {p : UInt64} (ap : active l p) (id : UInt64) :
    id ∈ requirements l p ↔ ∃ c, row l l p c ∧ sw l.clist c = id := by
  unfold requirements
  rw [picked_range _ _ _ _ _ (by simpa using UInt64.toNat_lt l.nc), List.mem_map]
  simp only [UInt64.reduceToNat, kept_member, row, addr, ap, true_and]

theorem word_gap (i n : Nat) (fits : i + n < UInt64.size) :
    i.toUInt64.toNat = i ∧ ((i + n).toUInt64 - i.toUInt64).toNat = n := by
  have low : i.toUInt64.toNat = i := Nat.mod_eq_of_lt (show i < UInt64.size by omega)
  have high : (i + n).toUInt64.toNat = i + n := Nat.mod_eq_of_lt fits
  have le : i.toUInt64 ≤ (i + n).toUInt64 :=
    UInt64.le_iff_toNat_le.mpr (by rw [low, high]; omega)
  rw [UInt64.toNat_sub_of_le _ _ le, low, high]
  simp

end

section


def graphView (l : L) :=
  { withoutEdges l with gn := #[], gids := #[], gl := #[], diags := #[] }

theorem edge_frame (l : L) (p ra rn fa : UInt64) :
    ∃ d, graphView (copyEdges l p ra rn fa) = graphView l ∧
      (copyEdges l p ra rn fa).gn = l.gn.push d ∧
      (copyEdges l p ra rn fa).gids = l.gids ∧
      d.name = sw l.pname p ∧ d.man = sw l.psel p ∧ d.req_at = ra ∧ d.req_n = rn := by
  let atSys := sw l.nfirst (add (mul p nodeStride) spanNativeAt)
  let systems := sw l.nfirst (add (mul p nodeStride) spanNativeCount)
  let edges := storeMany (fun v => pushDependency v (beginEdge l p)) l 0 (edgeCount l p).toNat
  let both := storeMany (fun v => pushNative v atSys) edges 0 systems.toNat
  have eq : withoutEdges both = withoutEdges l := by
    unfold both edges
    rw [store_frame (fun v => pushNative v atSys) (fun _ _ => rfl),
      store_frame (fun v => pushDependency v (beginEdge l p)) (fun _ _ => rfl)]
  let d : GNode := ⟨sw both.pname p, sw both.psel p, ra, rn, fa, l.gids.size.toUInt64 - fa,
    l.ge.size.toUInt64, edgeCount l p, edges.gs.size.toUInt64, systems⟩
  refine ⟨d, ?_, ?_, ?_, ?_, ?_, rfl, rfl⟩
  · change graphView (withoutEdges both) = graphView (withoutEdges l)
    rw [eq]
  · change (withoutEdges both).gn.push d = (withoutEdges l).gn.push d
    rw [eq]
  · change (withoutEdges both).gids = (withoutEdges l).gids
    rw [eq]
  · change sw (withoutEdges both).pname p = sw (withoutEdges l).pname p
    rw [eq]
  · change sw (withoutEdges both).psel p = sw (withoutEdges l).psel p
    rw [eq]

def supplies (l : L) (ids : List UInt64) (pair : UInt64 × GNode) : Prop :=
  let p := pair.1
  let d := pair.2
  d.name = sw l.pname p ∧ d.man = sw l.psel p ∧
  ∃ before after, ids = before ++ requirements l p ++ after ∧
    d.req_at.toNat = before.length ∧ d.req_n.toNat = (requirements l p).length

theorem supplies_append {l : L} {ids : List UInt64} {pair : UInt64 × GNode}
    (stored : supplies l ids pair) (tail : List UInt64) : supplies l (ids ++ tail) pair := by
  obtain ⟨name, man, before, after, eq, start, count⟩ := stored
  exact ⟨name, man, before, after ++ tail, by rw [eq, List.append_assoc], start, count⟩

def widths (l : L) := l.nc.toNat + l.nf.toNat

theorem active_store (l : L) (p : UInt64) (live : sbool l.hasn p = true)
    (fits : l.gids.size + widths l < UInt64.size) :
    ∃ d, graphView (snapshotNode l p) = graphView l ∧
      (snapshotNode l p).gn = l.gn.push d ∧
      (snapshotNode l p).gids.toList = l.gids.toList ++ requirements l p ++ features l p ∧
      (snapshotNode l p).gids.size ≤ l.gids.size + widths l ∧
      supplies l (snapshotNode l p).gids.toList (p, d) := by
  let r := addIds l (requirements l p)
  let v := addIds r (features l p)
  have eq : snapshotNode l p =
      copyEdges v p l.gids.size.toUInt64 (r.gids.size.toUInt64 - l.gids.size.toUInt64)
        r.gids.size.toUInt64 := by
    simp only [snapshotNode, live, ↓reduceIte]
    rfl
  rw [eq]
  obtain ⟨d, frame, gn, gids, name, man, start, count⟩ :=
    edge_frame v p l.gids.size.toUInt64 (r.gids.size.toUInt64 - l.gids.size.toUInt64) r.gids.size.toUInt64
  have small : (requirements l p).length ≤ l.nc.toNat := picked_length _ _ _ _ _
  have few : (features l p).length ≤ l.nf.toNat := picked_length _ _ _ _ _
  have list : v.gids.toList = l.gids.toList ++ requirements l p ++ features l p := by
    simp [v, r, addIds]
  have size : r.gids.size = l.gids.size + (requirements l p).length := by simp [r, addIds]
  unfold widths at fits
  obtain ⟨low, high⟩ := word_gap l.gids.size (requirements l p).length (by omega)
  rw [gids]
  refine ⟨d, frame, gn, list, ?_, name, man, l.gids.toList, features l p, list, ?_, ?_⟩
  · simp only [v, r, addIds, widths, Array.size_append, List.size_toArray]
    omega
  · simpa only [start, Array.length_toList] using low
  · rw [count, size]
    exact high

end

section


def storesRows (l out : L) (i n : Nat) : Prop :=
  ∃ pairs : List (UInt64 × GNode), ∃ tail,
    out.gids.toList = l.gids.toList ++ tail ∧
    out.gn.toList = l.gn.toList ++ pairs.map Prod.snd ∧
    pairs.map Prod.fst = kept (sbool l.hasn) i n ∧
    ∀ pair ∈ pairs, supplies l out.gids.toList pair

theorem many_store (l : L) (i : UInt64) (n : Nat)
    (fit : i.toNat + n < UInt64.size)
    (space : l.gids.size + n * widths l < UInt64.size) :
    storesRows l (storeMany snapshotNode l i n) i.toNat n := by
  induction n generalizing i l with
  | zero => exact ⟨[], [], by simp [storeMany, kept]⟩
  | succ n ih =>
    have step : (i + 1).toNat = i.toNat + 1 := by
      rw [UInt64.toNat_add]
      exact Nat.mod_eq_of_lt (show i.toNat + 1 < UInt64.size by omega)
    have fits : (i + 1).toNat + n < UInt64.size := by rw [step]; omega
    have cast : i.toNat.toUInt64 = i := by simp
    rw [Nat.succ_mul] at space
    rw [storeMany]
    cases live : sbool l.hasn i
    · have skip : snapshotNode l i = l := by rw [snapshotNode, live]; rfl
      rw [skip]
      obtain ⟨pairs, tail, ids, nodes, ps, valid⟩ := ih l (i + 1) fits (by omega)
      refine ⟨pairs, tail, ids, nodes, ?_, valid⟩
      rw [kept_step, cast, live, ps, step]
      rfl
    · let v := snapshotNode l i
      obtain ⟨d, view, node, ids, small, supplied⟩ := active_store l i live (by omega)
      have width : widths v = widths l := by
        change widths (graphView v) = widths (graphView l)
        rw [show graphView v = _ from view]
      have room : v.gids.size + n * widths v < UInt64.size := by
        rw [width]
        unfold v
        omega
      obtain ⟨pairs, tail, rest, nodes, ps, valid⟩ := ih v (i + 1) fits room
      change graphView v = graphView l at view
      change v.gn = _ at node
      change v.gids.toList = _ at ids
      refine ⟨(i, d) :: pairs, requirements l i ++ features l i ++ tail, ?_, ?_, ?_, ?_⟩
      · rw [rest, ids]
        simp [List.append_assoc]
      · rw [nodes, node]
        simp [List.append_assoc]
      · have same : v.hasn = l.hasn := congrArg (a₁ := graphView v) (a₂ := graphView l) L.hasn view
        rw [List.map_cons, ps, kept_step, cast, live, step, same]
        rfl
      · intro pair mem
        rcases List.mem_cons.mp mem with eq | prior
        · subst pair
          rw [rest]
          exact supplies_append supplied tail
        · change supplies (graphView l) _ _
          rw [← view]
          exact valid pair prior

def roomForNodes (l : L) :=
  l.gids.size + l.np.toNat * widths l < UInt64.size ∧
  l.gn.size + l.np.toNat < UInt64.size

def snapshotRows (l out : L) (da dn : UInt64) : Prop :=
  ∃ s, out.snaps = l.snaps.push s ∧ s.node_at.toNat = l.gn.size ∧
    s.node_n.toNat = (selectedNodes l).length ∧ s.diag_at = da ∧ s.diag_n = dn ∧
    (s.graph = true ↔ dn = 0) ∧ storesRows l out 0 l.np.toNat

theorem saved_count (l : L) (i : UInt64) (n : Nat)
    (space : l.gids.size + n * widths l < UInt64.size) :
    (storeMany snapshotNode l i n).snaps = l.snaps := by
  induction n generalizing l i with
  | zero => rfl
  | succ n ih =>
    rw [storeMany]
    rw [Nat.succ_mul] at space
    cases live : sbool l.hasn i
    · have skip : snapshotNode l i = l := by rw [snapshotNode, live]; rfl
      rw [skip]
      exact ih l _ (by omega)
    · obtain ⟨d, view, _, _, small, _⟩ := active_store l i live (by omega)
      have width : widths (snapshotNode l i) = widths l := by
        change widths (graphView (snapshotNode l i)) = widths (graphView l)
        rw [view]
      rw [ih (snapshotNode l i) _ (by rw [width]; omega)]
      change (graphView (snapshotNode l i)).snaps = (graphView l).snaps
      rw [view]

theorem committed_rows (l : L) (space : roomForNodes l) (da dn : UInt64) :
    ∃ out, snapshotRows l out da dn ∧
      Both (fun f => runCommit f l da dn) (fun f => «commit$fuel» f l da dn) ((), out) := by
  obtain ⟨out, saved, both⟩ := save_snapshot l da dn
  obtain ⟨pairs, tail, ids, nodes, ps, valid⟩ :=
    many_store l 0 l.np.toNat (by simpa using UInt64.toNat_lt l.np) space.1
  let all := storeMany snapshotNode l 0 l.np.toNat
  have len : pairs.length = (selectedNodes l).length := by
    simpa [selectedNodes] using congrArg List.length ps
  have eq : all.gn.size = l.gn.size + (selectedNodes l).length := by
    simpa [all, len] using congrArg List.length nodes
  have small : (selectedNodes l).length ≤ l.np.toNat := by
    unfold selectedNodes kept
    exact Nat.le_trans (List.length_filter_le _ _) (by simp)
  have fits := space.2
  obtain ⟨low, high⟩ := word_gap l.gn.size (selectedNodes l).length (by omega)
  obtain ⟨gl, ra, rn, ua, un, sa, sn, rfl⟩ := saved
  let snap : Snap :=
    ⟨l.gn.size.toUInt64, all.gn.size.toUInt64 - l.gn.size.toUInt64, ra, rn, ua, un, sa, sn,
      da, dn, dn == 0⟩
  refine ⟨_, ?_, both⟩
  refine ⟨snap, ?_, low, ?_, rfl, rfl, beq_iff_eq, pairs, tail, ids, nodes, ps, valid⟩
  · exact congrArg (fun ss => ss.push snap) (saved_count l 0 l.np.toNat space.1)
  · change (all.gn.size.toUInt64 - l.gn.size.toUInt64).toNat = _
    rwa [eq]

end

section


def storedIds (out : L) (d : GNode) :=
  (out.gids.toList.drop d.req_at.toNat).take d.req_n.toNat

theorem read_stored {l out : L} {p : UInt64} {d : GNode}
    (record : supplies l out.gids.toList (p, d)) :
    storedIds out d = requirements l p := by
  obtain ⟨_, _, before, after, eq, start, count⟩ := record
  change out.gids.toList = before ++ requirements l p ++ after at eq
  change d.req_at.toNat = before.length at start
  change d.req_n.toNat = (requirements l p).length at count
  rw [storedIds, start, count, eq, List.append_assoc]
  simp

def exactSnapshot (b out : L) : Prop :=
  ∃ pairs : List (UInt64 × GNode),
    out.gn.toList = b.gn.toList ++ pairs.map Prod.snd ∧
    pairs.map Prod.fst = selectedNodes b ∧
    ∀ p d, (p, d) ∈ pairs →
      d.name = sw b.pname p ∧ d.man = sw b.psel p ∧
      ∀ id, id ∈ storedIds out d ↔ ∃ c, Uses (declarationGraph b) p c ∧ sw b.clist c = id

theorem snapshot_exact {b l out : L} {da dn : UInt64}
    (view : stable (dataView l) = stable (dataView b))
    (rows : ∀ p c, row b l p c ↔ Uses (declarationGraph b) p c)
    (copied : snapshotRows l out da dn) : exactSnapshot b out := by
  obtain ⟨_, _, _, _, _, _, _, pairs, _, _, nodes, ps, valid⟩ := copied
  have same : l.gn = b.gn := by
    change (stable (dataView l)).gn = (stable (dataView b)).gn
    rw [view]
  rw [same] at nodes
  have selected : pairs.map Prod.fst = selectedNodes l := ps
  refine ⟨pairs, nodes, ?_, ?_⟩
  · change _ = selectedNodes (stable (dataView b))
    rw [← view]; exact selected
  · intro p d mem
    have live : p ∈ selectedNodes l := by
      rw [← selected]
      exact List.mem_map.mpr ⟨(p, d), mem, rfl⟩
    have stored := valid (p, d) mem
    refine ⟨?_, ?_, ?_⟩
    · change d.name = sw (stable (dataView b)).pname p
      rw [← view]; exact stored.1
    · change d.man = sw (stable (dataView b)).psel p
      rw [← view]; exact stored.2.1
    · intro id
      rw [read_stored stored, required_member l ((selected_nodes l p).mp live)]
      simp only [← rows]
      change (∃ c, row (stable (dataView l)) l p c ∧ sw (stable (dataView l)).clist c = id) ↔
        ∃ c, row (stable (dataView b)) l p c ∧ sw (stable (dataView b)).clist c = id
      rw [view]

-- Sorting and deduplication intervene before commit. Expose that boundary
-- explicitly by quantifying over the diagnostic array and range presented to it.
theorem checked_snapshot {b : L} (ok : Declarations b) (space : roomForNodes b) :
    ∃ l v result added, IndexRuns (.build b) l ∧ Runs (.entry l) v ∧
      Both (fun f => runChecks f v) (fun f => «final_checks$fuel» f v) ((), result) ∧
      result.diags.toList = b.diags.toList ++ added ∧
      (noEscalation added ↔ ∃ solution, Checked (declarationGraph b) solution) ∧
      ∀ diags da dn, ∃ out, snapshotRows { result with diags } out da dn ∧ exactSnapshot b out ∧
        Both (fun f => runCommit f { result with diags } da dn)
          (fun f => «commit$fuel» f { result with diags } da dn) ((), out) := by
  obtain ⟨l, v, result, added, index, run, final, rows, view, diag, decision, _⟩ := checked_reports ok
  refine ⟨l, v, result, added, index, run, final, diag, decision, ?_⟩
  intro diags da dn
  have room : roomForNodes { result with diags } := by
    change roomForNodes (stable (dataView result))
    rw [view]
    exact space
  obtain ⟨out, copied, both⟩ := committed_rows _ room da dn
  exact ⟨out, copied, snapshot_exact view rows copied, both⟩

end

section


def compareLoop : Nat → UInt64 → UInt64 → UInt64 → UInt64 → UInt64 → UInt64 → L → UInt64
  | 0 => fun _ _ _ _ _ _ _ => default
  | f + 1 => openb1 (compareLoop f)

def compareBytes (f : Nat) := openb (compareLoop f)
def compareDiags (f : Nat) := opend (compareBytes f)

abbrev byteLessCost : Nat := 3
abbrev byteMoreCost : Nat := 5
abbrev byteNextCost : Nat := 7
abbrev byteStopCost : Nat := 2
abbrev compareEntryCost : Nat := 2
abbrev earlier : UInt64 := 0
abbrev sameOrder : UInt64 := 1
abbrev later : UInt64 := 2

theorem compare_loop (i n al ao bl bo : UInt64) (l : L) :
    ∃ v, Both (fun f => compareLoop f i n al ao bl bo l)
      (fun f => «$block_bytes_ord_1$fuel» f i n al ao bl bo l) v := by
  by_cases lt : i < n
  · by_cases before : gb l (add ao i) < gb l (add bo i)
    · refine ⟨earlier, ⟨1, fun f => ?_⟩, byteLessCost, fun f => ?_⟩
      · rw [compareLoop]
        simp only [openb1, decide_eq_true lt, decide_eq_true before]
        rfl
      · simp only [«$block_bytes_ord_1$fuel», «$block_bytes_ord_2$fuel», «$block_bytes_ord_4$fuel»,
          decide_eq_true lt, decide_eq_true before]
        rfl
    by_cases after : gb l (add ao i) > gb l (add bo i)
    · refine ⟨later, ⟨1, fun f => ?_⟩, byteMoreCost, fun f => ?_⟩
      · rw [compareLoop]
        simp only [openb1, decide_eq_true lt, decide_eq_false before, decide_eq_true after]
        rfl
      · simp only [«$block_bytes_ord_1$fuel», «$block_bytes_ord_2$fuel», «$block_bytes_ord_5$fuel»,
          «$block_bytes_ord_6$fuel», «$block_bytes_ord_8$fuel», decide_eq_true lt,
          decide_eq_false before, decide_eq_true after]
        rfl
    obtain ⟨v, ⟨k, run⟩, j, check⟩ := compare_loop (i + 1) n al ao bl bo l
    refine ⟨v, ⟨k + 1, fun f => ?_⟩, j + byteNextCost, fun f => ?_⟩
    · rw [← Nat.add_assoc, compareLoop]
      simp only [openb1, decide_eq_true lt, decide_eq_false before, decide_eq_false after]
      exact run f
    · rw [← Nat.add_assoc]
      simp only [«$block_bytes_ord_1$fuel», «$block_bytes_ord_2$fuel», «$block_bytes_ord_5$fuel»,
        «$block_bytes_ord_6$fuel», «$block_bytes_ord_9$fuel», «$block_bytes_ord_10$fuel»,
        «$block_bytes_ord_12$fuel», decide_eq_true lt, decide_eq_false before, decide_eq_false after]
      exact check f
  · refine ⟨ord al bl, ⟨1, fun f => ?_⟩, byteStopCost, fun f => ?_⟩
    · rw [compareLoop]
      simp only [openb1, decide_eq_false lt]
      rfl
    · simp only [«$block_bytes_ord_1$fuel», «$block_bytes_ord_3$fuel», decide_eq_false lt]
      rfl
termination_by n.toNat - i.toNat
decreasing_by
  rw [successor lt]
  have : i.toNat < n.toNat := lt
  omega

theorem compare_bytes (l : L) (ao al bo bl : UInt64) :
    ∃ v, Both (fun f => compareBytes f l ao al bo bl)
      (fun f => «bytes_ord$fuel» f l ao al bo bl) v := by
  obtain ⟨v, ⟨k, run⟩, j, check⟩ := compare_loop 0 (Vesper.min al bl) al ao bl bo l
  refine ⟨v, ⟨k, fun f => ?_⟩, j + compareEntryCost, fun f => ?_⟩
  · exact run f
  · rw [← Nat.add_assoc]
    simp only [«bytes_ord$fuel», «$block_bytes_ord_0$fuel»]
    exact check f

end

section


abbrev diagnosticCost : Nat := 8
abbrev messageCost : Nat := 2

theorem order_eq (a b : UInt64) (h : ord a b = sameOrder) : a = b := by
  simp [ord, sameOrder] at h
  split at h <;> try contradiction
  split at h <;> try contradiction
  have n : ¬ a.toNat < b.toNat := ‹¬ a < b›
  have m : ¬ b.toNat < a.toNat := ‹¬ b < a›
  exact UInt64.toNat_inj.mp (by omega)

theorem compare_diags (l : L) (s : Array Diag) (a b : UInt64) :
    ∃ v, Both (fun f => compareDiags f l s a b)
      (fun f => «diag_ord$fuel» f l s a b) v ∧
      (v = sameOrder → (diag s a).code = (diag s b).code) := by
  let x := diag s a
  let y := diag s b
  let code := ord x.code y.code
  let pkg := ord (okey x.pkg) (okey y.pkg)
  obtain ⟨src, hs⟩ := compare_bytes l x.so x.sl y.so y.sl
  obtain ⟨msg, hm⟩ := compare_bytes l x.mo x.ml y.mo y.ml
  obtain ⟨i, rs, cs⟩ := hs.bound
  obtain ⟨j, rm, cm⟩ := hm.bound
  let k := i + j
  refine ⟨if code != sameOrder then code else if pkg != sameOrder then pkg else
    if src != sameOrder then src else msg, ⟨⟨k, fun f => ?_⟩, k + diagnosticCost, fun f => ?_⟩, ?_⟩
  · have r := rs (f + k) (by unfold k; omega)
    have t := rm (f + k) (by unfold k; omega)
    simp only [x, y, code, pkg, sameOrder, compareDiags, opend, r, t] at *
    split <;> first | rfl | (split <;> first | rfl | (split <;> rfl))
  · have r := cs (f + k + messageCost) (by unfold k messageCost; omega)
    have t := cm (f + k) (by unfold k; omega)
    rw [← Nat.add_assoc]
    simp only [x, y] at r t
    simp only [«diag_ord$fuel», «$block_diag_ord_0$fuel», «$block_diag_ord_1$fuel»,
      «$block_diag_ord_2$fuel», «$block_diag_ord_3$fuel», «$block_diag_ord_5$fuel»,
      «$block_diag_ord_6$fuel», «$block_diag_ord_7$fuel», «$block_diag_ord_9$fuel»,
      «$block_diag_ord_10$fuel», «$block_diag_ord_11$fuel»,
      Bind.bind, Option.bind, x, y, sameOrder, code, pkg, r, t]
    split <;> first | rfl | (split <;> first | rfl | (split <;> rfl))
  · split
    · exact order_eq _ _
    · rename_i h
      exact fun _ => order_eq _ _ (by simpa using h)

end

section


-- The generated dispatcher contains comparators for unrelated sorts.
-- Quantify over their implementations to show the selected branch is independent.
structure OtherOrders where
  occurrence : L → UInt64 → UInt64 → UInt64
  version : L → UInt64 → UInt64 → UInt64
  upgrade : L → UInt64 → UInt64 → UInt64
  strings : L → Unit × L

abbrev diagnosticsKind : UInt64 := 3
abbrev dispatchCost : Nat := 11
abbrev dispatchReturnCost : Nat := 4

def runBefore (other : OtherOrders) (f : Nat) :=
  openc (openo other.occurrence other.version (compareDiags f) other.upgrade)

theorem dispatch (other : OtherOrders) (l : L) (a b : UInt64) :
    ∃ v, Both (fun f => runBefore other f l diagnosticsKind a b)
      (fun f => «before$fuel» f l diagnosticsKind a b) v := by
  obtain ⟨v, ⟨⟨k, r⟩, j, c⟩, _⟩ := compare_diags l l.diags a b
  refine ⟨v == earlier, ⟨k, fun f => ?_⟩, j + dispatchCost, fun f => ?_⟩
  · simp only [runBefore, openc, openo, r]
    rfl
  · have h := c (f + dispatchReturnCost)
    rw [Nat.add_right_comm] at h
    rw [← Nat.add_assoc]
    simp only [«before$fuel», «order_of$fuel», «$block_order_of_0$fuel»,
      «$block_order_of_2$fuel», «$block_order_of_5$fuel», «$block_order_of_16$fuel»,
      «$block_order_of_22$fuel», «$block_order_of_24$fuel», «$block_order_of_17$fuel»,
      «$block_order_of_6$fuel», «$block_order_of_3$fuel», h,
      Bind.bind, Option.bind]
    rfl

abbrev nativeEdgesKind : UInt64 := 6
abbrev nativeOrderCost : Nat := 17

def nativeOrder (x y : SEdge) :=
  if ord x.name y.name != sameOrder then ord x.name y.name else ord x.text y.text

theorem native_dispatch (other : OtherOrders) (l : L) (a b : UInt64) :
    Both (fun f => runBefore other f l nativeEdgesKind a b)
      (fun f => «before$fuel» f l nativeEdgesKind a b)
      (nativeOrder (sedge l.se a) (sedge l.se b) == earlier) := by
  refine ⟨⟨0, fun f => ?_⟩, nativeOrderCost, fun f => ?_⟩
  · simp only [runBefore, openc, openo, nativeOrder, sameOrder, nativeEdgesKind]
    by_cases names : (ord (sedge l.se a).name (sedge l.se b).name != sameOrder) = true
    · unfold sameOrder at names
      simp only [ite_eq_left names]
      rfl
    · unfold sameOrder at names
      simp only [ite_eq_right names]
      rfl
  · simp only [«before$fuel», «order_of$fuel», «$block_order_of_0$fuel», «$block_order_of_2$fuel»,
      «$block_order_of_5$fuel», «$block_order_of_16$fuel», «$block_order_of_23$fuel»,
      «$block_order_of_26$fuel», «$block_order_of_29$fuel», «$block_order_of_47$fuel»,
      «$block_order_of_48$fuel», «$block_order_of_49$fuel», «$block_order_of_30$fuel»,
      «$block_order_of_27$fuel», «$block_order_of_24$fuel», «$block_order_of_17$fuel»,
      «$block_order_of_6$fuel», «$block_order_of_3$fuel», Bind.bind, Option.bind, nativeOrder,
      sameOrder, nativeEdgesKind]
    by_cases names : (ord (sedge l.se a).name (sedge l.se b).name != sameOrder) = true
    · unfold sameOrder at names
      simp only [ite_eq_left names]
      rfl
    · unfold sameOrder at names
      simp only [ite_eq_right names]
      rfl

inductive SortLane where
  | diagnostics
  | native

def SortLane.kind : SortLane → UInt64
  | .diagnostics => diagnosticsKind
  | .native => nativeEdgesKind


def nativeLe (x y : SEdge) : Prop :=
  x.name.toNat < y.name.toNat ∨ x.name = y.name ∧ x.text.toNat ≤ y.text.toNat

def SortLane.order : SortLane → Array Diag → Array SEdge → UInt64 → UInt64 → Prop
  | .diagnostics, diags, _, a, b => (diag diags a).code.toNat ≤ (diag diags b).code.toNat
  | .native, _, se, a, b => nativeLe (sedge se a) (sedge se b)

def SortLane.rel (lane : SortLane) (l : L) := lane.order l.diags l.se

theorem SortLane.trans (lane : SortLane) (l : L) (a b c : UInt64)
    (ab : lane.rel l a b) (bc : lane.rel l b c) : lane.rel l a c := by
  cases lane with
  | diagnostics => exact Nat.le_trans ab bc
  | native =>
    simp only [SortLane.rel, SortLane.order, nativeLe, ← UInt64.toNat_inj] at *
    omega

theorem ord_lt {a b : UInt64} (lt : a.toNat < b.toNat) : ord a b = earlier := by
  have h : a < b := lt
  simp [ord, h, earlier]

theorem ord_gt {a b : UInt64} (gt : b.toNat < a.toNat) : ord a b = later := by
  have h : a > b := gt
  have n : ¬a < b := Nat.not_lt_of_ge (Nat.le_of_lt gt)
  simp [ord, h, n, later]

theorem native_ordered (x y : SEdge) :
    if nativeOrder x y == earlier then nativeLe x y else nativeLe y x := by
  rcases Nat.lt_trichotomy x.name.toNat y.name.toNat with lt | eq | gt
  · simp [nativeOrder, ord_lt lt, earlier, sameOrder]
    exact .inl lt
  · have name := UInt64.toNat_inj.mp eq
    have same : ord x.name y.name = sameOrder := by simp [name, ord, sameOrder]
    rcases Nat.lt_trichotomy x.text.toNat y.text.toNat with lt | eq | gt
    · simp [nativeOrder, same, ord_lt lt]
      exact .inr ⟨name, Nat.le_of_lt lt⟩
    · split
      · exact .inr ⟨name, Nat.le_of_eq eq⟩
      · exact .inr ⟨name.symm, Nat.le_of_eq eq.symm⟩
    · simp [nativeOrder, same, ord_gt gt, earlier, later]
      exact .inr ⟨name.symm, Nat.le_of_lt gt⟩
  · simp [nativeOrder, ord_gt gt, earlier, sameOrder, later]
    exact .inl gt

theorem diagnostics_ordered (o : OtherOrders) (l : L) (a b : UInt64) (f : Nat) :
    if runBefore o f l diagnosticsKind a b then SortLane.diagnostics.rel l a b
    else SortLane.diagnostics.rel l b a := by
  rcases Nat.lt_trichotomy (diag l.diags a).code.toNat (diag l.diags b).code.toNat with lt | eq | gt
  · have yes : runBefore o f l diagnosticsKind a b = true := by
      change (compareDiags f l l.diags a b == earlier) = true
      simp only [compareDiags, opend, ord_lt lt]
      rfl
    rw [ite_eq_left yes]
    exact Nat.le_of_lt lt
  · split
    · exact Nat.le_of_eq eq
    · exact Nat.le_of_eq eq.symm
  · have no : runBefore o f l diagnosticsKind a b = false := by
      change (compareDiags f l l.diags a b == earlier) = false
      simp only [compareDiags, opend, ord_gt gt]
      rfl
    simp only [no, Bool.false_eq_true, ↓reduceIte]
    exact Nat.le_of_lt gt

theorem sort_dispatch (lane : SortLane) (other : OtherOrders) (l : L) (a b : UInt64) :
    ∃ v, Both (fun f => runBefore other f l lane.kind a b)
      (fun f => «before$fuel» f l lane.kind a b) v ∧
      if v then lane.rel l a b else lane.rel l b a := by
  cases lane with
  | diagnostics =>
    obtain ⟨v, run⟩ := dispatch other l a b
    refine ⟨v, run, ?_⟩
    obtain ⟨k, exec⟩ := run.1
    have ok := diagnostics_ordered other l a b (0 + k)
    rw [exec 0] at ok
    exact ok
  | native => exact ⟨_, native_dispatch other l a b, native_ordered _ _⟩

end

section


mutual
  def passLoop (other : OtherOrders) : Nat → UInt64 → UInt64 → UInt64 → L → Unit × L
    | 0 => fun _ _ _ _ => default
    | f + 1 => opens5 (segmentLoop other f)

  def segmentLoop (other : OtherOrders) : Nat → UInt64 → UInt64 → UInt64 → UInt64 → L → Unit × L
    | 0 => fun _ _ _ _ _ => default
    | f + 1 => opens11 (passLoop other f) (mergeLoop other f)

  def mergeLoop (other : OtherOrders) :
      Nat → UInt64 → UInt64 → UInt64 → UInt64 → UInt64 → UInt64 → UInt64 → L → Unit × L
    | 0 => fun _ _ _ _ _ _ _ _ => default
    | f + 1 => opens17 (runBefore other f) (segmentLoop other f) (mergeLoop other f)
end

abbrev SortedRun (p : L → Prop) (run : Nat → Unit × L) (check : Nat → Option (Unit × L)) :=
  ∃ out, p out ∧ Both run check ((), out)

def segment (lane : SortLane) (p : L → Prop) (o : OtherOrders) (n w i : UInt64) (l : L) :=
  SortedRun p (fun f => segmentLoop o f n w i lane.kind l)
    (fun f => «$block_sort_11$fuel» f n w i lane.kind l)

def merged (lane : SortLane) (p : L → Prop) (o : OtherOrders) (n w m h a b : UInt64) (l : L) :=
  SortedRun p (fun f => mergeLoop o f n w m h a b lane.kind l)
    (fun f => «$block_sort_17$fuel» f n w m h a b lane.kind l)

def portion (s : Words) (a b : UInt64) := (s.toList.take b.toNat).drop a.toNat

theorem portion_next (s : Words) (a b : UInt64) (lt : a < b) (fit : b.toNat ≤ s.size) :
    portion s a b = sw s a :: portion s (inc a) b := by
  have step : (inc a).toNat = a.toNat + 1 := successor lt
  have before : a.toNat < b.toNat := lt
  have read : a.toNat < s.size := Nat.lt_of_lt_of_le before fit
  unfold portion
  rw [step, List.drop_eq_getElem_cons (by simp only [List.length_take, Array.length_toList]; omega),
    List.getElem_take, word_read, Array.getElem?_eq_getElem read]
  rfl

theorem portion_empty (s : Words) (a b : UInt64) (done : ¬ a < b) :
    portion s a b = [] := by
  have : ¬ a.toNat < b.toNat := done
  rw [portion, List.drop_eq_nil_of_le (by rw [List.length_take]; omega)]

theorem portion_complete (s : Words) (a b : UInt64) (le : a.toNat ≤ b.toNat) :
    s.toList.take a.toNat ++ portion s a b = s.toList.take b.toNat := by
  have h := List.take_append_drop a.toNat (s.toList.take b.toNat)
  rw [List.take_take, Nat.min_eq_left le] at h
  exact h

def mergeContents (l : L) (m h a b : UInt64) :=
  l.tmp.toList ++ (portion l.idx a m ++ portion l.idx b h)

def emitIndex (l : L) (i : UInt64) := { l with tmp := l.tmp.push (sw l.idx i) }

theorem emit_left (l : L) (m h a b : UInt64) (lt : a < m) (fit : m.toNat ≤ l.idx.size) :
    mergeContents (emitIndex l a) m h (inc a) b = mergeContents l m h a b := by
  simp only [mergeContents, emitIndex, Array.toList_push, portion_next l.idx a m lt fit,
    List.append_assoc, List.nil_append, List.cons_append]

theorem emit_right (l : L) (m h a b : UInt64) (lt : b < h) (fit : h.toNat ≤ l.idx.size) :
    (mergeContents (emitIndex l b) m h a (inc b)).Perm (mergeContents l m h a b) := by
  simp only [mergeContents, emitIndex, Array.toList_push, portion_next l.idx b h lt fit,
    List.append_assoc, List.singleton_append]
  exact List.Perm.append_left _ List.perm_middle.symm


def SortedMerge (lane : SortLane) (l : L) (m h a b : UInt64) (t : Words) : Prop :=
  ∃ tail, t.toList = l.tmp.toList ++ tail ∧
    tail.Perm (portion l.idx a m ++ portion l.idx b h) ∧ tail.Pairwise (lane.rel l)

theorem sorted_emit (lane : SortLane) (l : L) (i : UInt64) {tail left right : List UInt64}
    (perm : tail.Perm (left ++ right))
    (first : ∀ x, x ∈ left ++ right → lane.rel l (sw l.idx i) x)
    (sorted : tail.Pairwise (lane.rel l)) :
    (sw l.idx i :: tail).Pairwise (lane.rel l) := by
  exact List.pairwise_cons.mpr ⟨fun x mem => first x (perm.mem_iff.mp mem), sorted⟩

theorem first_of_two (lane : SortLane) (l : L) {x : UInt64} {xs ys : List UInt64}
    (left : (x :: xs).Pairwise (lane.rel l)) (right : ys.Pairwise (lane.rel l))
    (before : ∀ y zs, ys = y :: zs → lane.rel l x y) :
    ∀ z, z ∈ xs ++ ys → lane.rel l x z := by
  intro z mem
  rcases List.mem_append.mp mem with a | b
  · exact (List.pairwise_cons.mp left).1 _ a
  cases ys with
  | nil => contradiction
  | cons y zs =>
    have le := before y zs rfl
    rcases List.mem_cons.mp b with rfl | tail
    · exact le
    · exact lane.trans l _ _ _ le ((List.pairwise_cons.mp right).1 _ tail)

end

section


abbrev mergeCost : Nat := 7
abbrev afterCompare : Nat := 4
abbrev drainCost : Nat := 5
abbrev mergedCost : Nat := 4

theorem merge_compared (lane : SortLane) (p : L → Prop) (o : OtherOrders) (n w m h a b : UInt64) (l : L)
    (lt : a < m) (rt : b < h)
    (left : lane.rel l (sw l.idx a) (sw l.idx b) → merged lane p o n w m h (inc a) b (emitIndex l a))
    (right : lane.rel l (sw l.idx b) (sw l.idx a) → merged lane p o n w m h a (inc b) (emitIndex l b)) :
    merged lane p o n w m h a b l := by
  obtain ⟨takeB, hw, order⟩ := sort_dispatch lane o l (sw l.idx b) (sw l.idx a)
  obtain ⟨x, rx, cx⟩ := hw.bound
  cases takeB
  · obtain ⟨out, post, done⟩ := left order
    obtain ⟨y, ry, cy⟩ := done.bound
    let k := x + y
    refine ⟨out, post, ⟨k + 1, fun f => ?_⟩, k + mergeCost, fun f => ?_⟩
    · have r := rx (f + k) (by unfold k; omega)
      rw [← Nat.add_assoc, mergeLoop]
      simp only [opens17, decide_eq_true lt, decide_eq_true rt, r]
      exact ry (f + k) (by unfold k; omega)
    · have r := cx (f + k + afterCompare) (by unfold k afterCompare; omega)
      rw [← Nat.add_assoc]
      simp only [«$block_sort_17$fuel», «$block_sort_19$fuel», «$block_sort_22$fuel»,
        «$block_sort_26$fuel», «$block_sort_27$fuel», «$block_sort_24$fuel», «$block_sort_21$fuel»,
        decide_eq_true lt, decide_eq_true rt, r, Bind.bind, Option.bind]
      exact cy (f + k) (by unfold k; omega)
  · obtain ⟨out, post, done⟩ := right order
    obtain ⟨y, ry, cy⟩ := done.bound
    let k := x + y
    refine ⟨out, post, ⟨k + 1, fun f => ?_⟩, k + mergeCost, fun f => ?_⟩
    · have r := rx (f + k) (by unfold k; omega)
      rw [← Nat.add_assoc, mergeLoop]
      simp only [opens17, decide_eq_true lt, decide_eq_true rt, r]
      exact ry (f + k) (by unfold k; omega)
    · have r := cx (f + k + afterCompare) (by unfold k afterCompare; omega)
      rw [← Nat.add_assoc]
      simp only [«$block_sort_17$fuel», «$block_sort_19$fuel», «$block_sort_22$fuel»,
        «$block_sort_25$fuel», «$block_sort_27$fuel», «$block_sort_24$fuel», «$block_sort_21$fuel»,
        decide_eq_true lt, decide_eq_true rt, r, Bind.bind, Option.bind]
      exact cy (f + k) (by unfold k; omega)


theorem merge_loop (lane : SortLane) (p : L → Prop) (o : OtherOrders) (n w m h a b : UInt64) (l : L)
    (mf : m.toNat ≤ l.idx.size) (hf : h.toNat ≤ l.idx.size)
    (al : (portion l.idx a m).Pairwise (lane.rel l))
    (bl : (portion l.idx b h).Pairwise (lane.rel l))
    (next : ∀ t : Words, t.toList.Perm (mergeContents l m h a b) → SortedMerge lane l m h a b t →
      segment lane p o n w h { l with tmp := t }) :
    merged lane p o n w m h a b l := by
  have left (lt : a < m) (le : b < h → lane.rel l (sw l.idx a) (sw l.idx b)) :
      merged lane p o n w m h (inc a) b (emitIndex l a) := by
    rw [portion_next _ _ _ lt mf] at al
    have first := first_of_two lane l al bl (by
      intro y zs eq
      by_cases rt : b < h
      · rw [portion_next _ _ _ rt hf] at eq
        rw [← (List.cons.inj eq).1]
        exact le rt
      · rw [portion_empty _ _ _ rt] at eq
        contradiction)
    refine merge_loop lane p o n w m h (inc a) b (emitIndex l a) mf hf
      (List.pairwise_cons.mp al).2 bl (fun t perm sorted => ?_)
    rw [emit_left l m h a b lt mf] at perm
    refine next t perm ?_
    obtain ⟨tail, eq, order, pair⟩ := sorted
    refine ⟨sw l.idx a :: tail, ?_, ?_, sorted_emit lane l a order first pair⟩
    · simpa only [emitIndex, Array.toList_push, List.append_assoc, List.singleton_append] using eq
    · rw [portion_next _ _ _ lt mf, List.cons_append]
      exact List.Perm.cons _ order
  have right (rt : b < h) (le : a < m → lane.rel l (sw l.idx b) (sw l.idx a)) :
      merged lane p o n w m h a (inc b) (emitIndex l b) := by
    rw [portion_next _ _ _ rt hf] at bl
    have first := first_of_two lane l bl al (by
      intro y zs eq
      by_cases lt : a < m
      · rw [portion_next _ _ _ lt mf] at eq
        rw [← (List.cons.inj eq).1]
        exact le lt
      · rw [portion_empty _ _ _ lt] at eq
        contradiction)
    refine merge_loop lane p o n w m h a (inc b) (emitIndex l b) mf hf al
      (List.pairwise_cons.mp bl).2 (fun t perm sorted => ?_)
    refine next t (perm.trans (emit_right l m h a b rt hf)) ?_
    obtain ⟨tail, eq, order, pair⟩ := sorted
    refine ⟨sw l.idx b :: tail, ?_, ?_, sorted_emit lane l b (order.trans List.perm_append_comm) first pair⟩
    · simpa only [emitIndex, Array.toList_push, List.append_assoc, List.singleton_append] using eq
    · rw [portion_next _ _ _ rt hf]
      exact (List.Perm.cons _ order).trans List.perm_middle.symm
  by_cases lt : a < m
  · by_cases rt : b < h
    · exact merge_compared lane p o n w m h a b l lt rt
        (fun le => left lt fun _ => le) (fun le => right rt fun _ => le)
    obtain ⟨out, post, ⟨k, run⟩, j, check⟩ := left lt (fun h => False.elim (rt h))
    refine ⟨out, post, ⟨k + 1, fun f => ?_⟩, j + drainCost, fun f => ?_⟩
    · rw [← Nat.add_assoc, mergeLoop]
      simp only [opens17, decide_eq_true lt, decide_eq_false rt]
      exact run f
    · rw [← Nat.add_assoc]
      simp only [«$block_sort_17$fuel», «$block_sort_19$fuel», «$block_sort_23$fuel»,
        «$block_sort_24$fuel», «$block_sort_21$fuel», decide_eq_true lt, decide_eq_false rt]
      exact check f
  by_cases rt : b < h
  · obtain ⟨out, post, ⟨k, run⟩, j, check⟩ :=
      right rt (fun h => False.elim (lt h))
    refine ⟨out, post, ⟨k + 1, fun f => ?_⟩, j + drainCost, fun f => ?_⟩
    · rw [← Nat.add_assoc, mergeLoop]
      simp only [opens17, decide_eq_false lt, decide_eq_true rt]
      exact run f
    · rw [← Nat.add_assoc]
      simp only [«$block_sort_17$fuel», «$block_sort_20$fuel», «$block_sort_28$fuel»,
        «$block_sort_30$fuel», «$block_sort_21$fuel», decide_eq_false lt, decide_eq_true rt]
      exact check f
  obtain ⟨out, post, ⟨k, run⟩, j, check⟩ := next l.tmp (by
    simp only [mergeContents, portion_empty l.idx a m lt, portion_empty l.idx b h rt, List.append_nil]
    exact .refl _) (by
    refine ⟨[], by simp, ?_, by simp⟩
    simp only [portion_empty l.idx a m lt, portion_empty l.idx b h rt, List.append_nil]
    exact .refl _)
  refine ⟨out, post, ⟨k + 1, fun f => ?_⟩, j + mergedCost, fun f => ?_⟩
  · rw [← Nat.add_assoc, mergeLoop]
    simp only [opens17, decide_eq_false lt, decide_eq_false rt]
    exact run f
  · rw [← Nat.add_assoc]
    simp only [«$block_sort_17$fuel», «$block_sort_20$fuel», «$block_sort_29$fuel»,
      «$block_sort_18$fuel», decide_eq_false lt, decide_eq_false rt]
    exact check f
termination_by (m.toNat - a.toNat) + (h.toNat - b.toNat)
decreasing_by
  all_goals
    first
    | have step : (inc a).toNat = a.toNat + 1 := successor lt
      have : a.toNat < m.toNat := lt
      omega
    | have step : (inc b).toNat = b.toNat + 1 := successor rt
      have : b.toNat < h.toNat := rt
      omega

end

section


def Chunks (r : UInt64 → UInt64 → Prop) (w : Nat) (xs : List UInt64) : Prop :=
  ∀ k : Nat, ((xs.drop (k * w)).take w).Pairwise r

theorem single_chunks (r : UInt64 → UInt64 → Prop) (xs : List UInt64) : Chunks r 1 xs := by
  intro k
  rw [List.take_one]
  cases (xs.drop (k * 1)).head? <;> simp

theorem chunks_tail {r : UInt64 → UInt64 → Prop} {w : Nat} {xs : List UInt64}
    (blocks : Chunks r w xs) : Chunks r w (xs.drop w) := by
  intro k
  rw [List.drop_drop, Nat.add_comm, ← Nat.succ_mul]
  exact blocks (k + 1)

theorem chunks_cons {r : UInt64 → UInt64 → Prop} {w : Nat} {xs ys : List UInt64}
    (sorted : xs.Pairwise r) (blocks : Chunks r w ys)
    (size : xs.length = w ∨ xs.length ≤ w ∧ ys = []) : Chunks r w (xs ++ ys) := by
  intro k
  rcases size with full | ⟨partialSize, rfl⟩
  · cases k with
    | zero =>
      rw [Nat.zero_mul, List.drop_zero, List.take_left' full]
      exact sorted
    | succ k =>
      rw [Nat.succ_mul, Nat.add_comm, ← List.drop_drop, List.drop_left' full]
      exact blocks k
  · rw [List.append_nil]
    cases k with
    | zero =>
      rw [Nat.zero_mul, List.drop_zero, List.take_of_length_le partialSize]
      exact sorted
    | succ k =>
      rw [Nat.succ_mul, List.drop_eq_nil_of_le (by omega)]
      simp

theorem clipped_drop (xs : List UInt64) (n : Nat) :
    xs.drop (Min.min n xs.length) = xs.drop n := by
  by_cases small : n ≤ xs.length
  · rw [Nat.min_eq_left small]
  · have le : xs.length ≤ n := by omega
    rw [Nat.min_eq_right le, List.drop_eq_nil_of_le le, List.drop_length]

theorem clipped_portion (s : Words) (a b : UInt64) (w : Nat)
    (size : b.toNat = Min.min (a.toNat + w) s.size) :
    portion s a b = (s.toList.drop a.toNat).take w := by
  rw [portion, List.take_drop, size]
  by_cases small : a.toNat + w ≤ s.size
  · rw [Nat.min_eq_left small]
  · rw [Nat.min_eq_right (by omega), List.take_of_length_le (by simp),
      List.take_of_length_le (by rw [Array.length_toList]; omega)]

theorem double_chunks {r : UInt64 → UInt64 → Prop} {w : Nat} {s : Words} {i m h : UInt64}
    (mid : m.toNat = Min.min (i.toNat + w) s.size)
    (high : h.toNat = Min.min (i.toNat + w * 2) s.size)
    (blocks : Chunks r w (s.toList.drop i.toNat)) :
    (portion s i m).Pairwise r ∧ (portion s m h).Pairwise r ∧
    Chunks r w (s.toList.drop h.toNat) := by
  have hi : h.toNat = Min.min (m.toNat + w) s.size := by omega
  have midDrop : s.toList.drop m.toNat = (s.toList.drop i.toNat).drop w := by
    rw [List.drop_drop, mid, ← Array.length_toList, clipped_drop]
  have highDrop : s.toList.drop h.toNat = (s.toList.drop m.toNat).drop w := by
    rw [List.drop_drop, hi, ← Array.length_toList, clipped_drop]
  rw [clipped_portion _ _ _ _ mid, clipped_portion _ _ _ _ hi, highDrop, midDrop]
  refine ⟨?_, ?_, chunks_tail (chunks_tail blocks)⟩
  · simpa using blocks 0
  · simpa using chunks_tail blocks 0

end

section


abbrev mergeArity : UInt64 := 2
abbrev wordBytes : Nat := 8

-- One word of scratch space per index must be byte-addressable.
def indexFits (n : Nat) : Prop := wordBytes * n ≤ UInt64.size

def nextWidth (w : UInt64) := mul w mergeArity

theorem width_exact (w n : UInt64) (fit : indexFits n.toNat) (lt : w.toNat < n.toNat) :
    (nextWidth w).toNat = w.toNat * 2 := by
  change (w * 2).toNat = _
  rw [UInt64.toNat_mul]
  change w.toNat * 2 % UInt64.size = _
  unfold indexFits wordBytes at fit
  exact Nat.mod_eq_of_lt (by omega)

def endpoint (n i w : UInt64) := Vesper.min (add i w) n

theorem endpoint_exact (n i w : UInt64) (fit : indexFits n.toNat) (lt : i.toNat < n.toNat)
    (bound : w.toNat ≤ n.toNat * 2) :
    (endpoint n i w).toNat = Min.min (i.toNat + w.toNat) n.toNat := by
  have plus : (add i w).toNat = i.toNat + w.toNat := by
    change (i + w).toNat = _
    rw [UInt64.toNat_add]
    change (i.toNat + w.toNat) % UInt64.size = _
    unfold indexFits wordBytes at fit
    exact Nat.mod_eq_of_lt (by omega)
  simp only [endpoint, Vesper.min, «$block_min_0», «$block_min_1», «$block_min_2», «$block_min_3»]
  by_cases low : add i w < n
  · have : (add i w).toNat < n.toNat := low
    simp only [decide_eq_true low]
    exact plus.trans (Nat.min_eq_left (by omega)).symm
  · have : ¬ (add i w).toNat < n.toNat := low
    simp only [decide_eq_false low]
    change n.toNat = _
    exact (Nat.min_eq_right (by omega)).symm

def passed (lane : SortLane) (p : L → Prop) (o : OtherOrders) (n w : UInt64) (l : L) :=
  SortedRun p (fun f => passLoop o f n w lane.kind l)
    (fun f => «$block_sort_5$fuel» f n w lane.kind l)

abbrev segmentCost : Nat := 3

theorem segment_loop (lane : SortLane) (p : L → Prop) (o : OtherOrders) (n w i : UInt64) (l : L)
    (fit : indexFits n.toNat) (pos : 0 < w.toNat) (small : w.toNat < n.toNat)
    (len : n.toNat = l.idx.size) (built : l.tmp.toList.Perm (l.idx.toList.take i.toNat))
    (remaining : Chunks (lane.rel l) w.toNat (l.idx.toList.drop i.toNat))
    (prefixSorted : ∀ ys : List UInt64, ys.length = n.toNat - i.toNat →
      Chunks (lane.rel l) (nextWidth w).toNat ys →
      Chunks (lane.rel l) (nextWidth w).toNat (l.tmp.toList ++ ys))
    (next : ∀ t : Words, t.toList.Perm l.idx.toList → Chunks (lane.rel l) (nextWidth w).toNat t.toList →
      passed lane p o n (nextWidth w) { l with idx := t, tmp := l.idx }) :
    segment lane p o n w i l := by
  by_cases done : i ≥ n
  · have enough : l.idx.toList.length ≤ i.toNat := by
      rw [Array.length_toList, ← len]
      exact done
    rw [List.take_of_length_le enough] at built
    have ordered : Chunks (lane.rel l) (nextWidth w).toNat l.tmp.toList := by
      have le : n.toNat ≤ i.toNat := done
      simpa using prefixSorted [] (by simp [Nat.sub_eq_zero_of_le le]) (by intro k; simp)
    obtain ⟨out, post, ⟨k, run⟩, j, check⟩ := next l.tmp built ordered
    refine ⟨out, post, ⟨k + 1, fun f => ?_⟩, j + segmentCost, fun f => ?_⟩
    · rw [← Nat.add_assoc, segmentLoop]
      simp only [opens11, decide_eq_true done]
      exact run f
    · rw [← Nat.add_assoc]
      simp only [«$block_sort_11$fuel», «$block_sort_13$fuel», «$block_sort_12$fuel», decide_eq_true done]
      exact check f
  have lt : i.toNat < n.toNat := Nat.lt_of_not_le done
  let m := endpoint n i w
  let h := endpoint n i (nextWidth w)
  have mid : m.toNat = Min.min (i.toNat + w.toNat) n.toNat :=
    endpoint_exact n i w fit lt (by omega)
  have dbl := width_exact w n fit small
  have high : h.toNat = Min.min (i.toNat + (nextWidth w).toNat) n.toNat :=
    endpoint_exact n i (nextWidth w) fit lt (by omega)
  have advance : i.toNat < h.toNat := by omega
  obtain ⟨left, right, tail⟩ := double_chunks (m := m) (h := h)
    (by rw [← len]; exact mid) (by rw [← len, ← dbl]; exact high) remaining
  have finish : ∀ t : Words, t.toList.Perm (mergeContents l m h i m) → SortedMerge lane l m h i m t →
      segment lane p o n w h { l with tmp := t } := by
    intro t perm sorted
    have complete : t.toList.Perm (l.idx.toList.take h.toNat) := by
      unfold mergeContents at perm
      have q := perm.trans (built.append_right _)
      rw [← List.append_assoc, portion_complete l.idx i m (by omega),
        portion_complete l.idx m h (by omega)] at q
      exact q
    refine segment_loop lane p o n w h { l with tmp := t } fit pos small len complete tail ?_ next
    intro ys size blocks
    obtain ⟨chunk, eq, _, pair⟩ := sorted
    have produced := complete.length_eq
    have prev := built.length_eq
    simp only [eq, List.length_append, List.length_take, Array.length_toList, ← len] at produced
    simp only [List.length_take, Array.length_toList, ← len] at prev
    change Chunks (lane.rel l) (nextWidth w).toNat (t.toList ++ ys)
    rw [eq, List.append_assoc]
    refine prefixSorted (chunk ++ ys) (by rw [List.length_append]; omega) (chunks_cons pair blocks ?_)
    by_cases full : chunk.length = (nextWidth w).toNat
    · exact .inl full
    · exact .inr ⟨by omega, List.eq_nil_of_length_eq_zero (by omega)⟩
  obtain ⟨out, post, ⟨k, run⟩, j, check⟩ :=
    merge_loop lane p o n w m h i m l (by omega) (by omega) left right finish
  refine ⟨out, post, ⟨k + 1, fun f => ?_⟩, j + segmentCost, fun f => ?_⟩
  · rw [← Nat.add_assoc, segmentLoop]
    simp only [opens11, decide_eq_false done]
    exact run f
  · rw [← Nat.add_assoc]
    simp only [«$block_sort_11$fuel», «$block_sort_14$fuel», «$block_sort_15$fuel», decide_eq_false done]
    exact check f
termination_by n.toNat - i.toNat
decreasing_by exact Nat.sub_lt_sub_left lt advance

end

section


-- A successful allocation of the index scratch sequence has room for the
-- required count. Native Storage::bytes checks count * stride against isize::MAX.
-- Both Wasm address modes cap the packed sequence capacity at LOW32.
def allocatedIndices (count : Nat) : Prop :=
  ∃ cap : Nat, count ≤ cap ∧ (cap * wordBytes ≤ Int64.maxValue.toInt.toNat ∨
    cap ≤ (UInt32.size - 1))

theorem allocated_index_fits (count : Nat) (allocated : allocatedIndices count) :
    indexFits count := by
  obtain ⟨cap, room, limit⟩ := allocated
  unfold indexFits wordBytes
  have native : wordBytes * Int64.maxValue.toInt.toNat ≤ wordBytes * UInt64.size := by decide
  have wasm : wordBytes * (UInt32.size - 1) ≤ UInt64.size := by decide
  unfold wordBytes at native wasm limit
  omega

def scratchView (l : L) := { l with idx := #[], tmp := #[] }

def reordered (l out : L) :=
  scratchView out = scratchView l ∧ out.idx.toList.Perm l.idx.toList

abbrev passCost : Nat := 3
abbrev sortCost : Nat := 4

theorem pass_loop (lane : SortLane) (p : L → Prop) (o : OtherOrders) (n w : UInt64) (l : L)
    (fit : indexFits n.toNat) (pos : 0 < w.toNat) (len : n.toNat = l.idx.size)
    (blocks : Chunks (lane.rel l) w.toNat l.idx.toList)
    (post : ∀ out, reordered l out → out.idx.toList.Pairwise (lane.rel l) → p out) : passed lane p o n w l := by
  by_cases done : w ≥ n
  · have whole := blocks 0
    have fitWidth : l.idx.toList.length ≤ w.toNat := by rw [Array.length_toList, ← len]; exact done
    rw [Nat.zero_mul, List.drop_zero, List.take_of_length_le fitWidth] at whole
    refine ⟨l, post l ⟨rfl, .refl _⟩ whole, ⟨1, fun f => ?_⟩, passCost, fun f => ?_⟩
    · rw [passLoop]
      simp only [opens5, decide_eq_true done]
      rfl
    · simp only [«$block_sort_5$fuel», «$block_sort_7$fuel», «$block_sort_6$fuel», decide_eq_true done]
      rfl
  have lt : w.toNat < n.toNat := Nat.lt_of_not_le done
  have dbl := width_exact w n fit lt
  have next : ∀ t : Words, t.toList.Perm l.idx.toList → Chunks (lane.rel l) (nextWidth w).toNat t.toList →
      passed lane p o n (nextWidth w) { l with idx := t, tmp := l.idx } := by
    intro t perm ordered
    have size : n.toNat = t.size := by simpa [len] using perm.length_eq.symm
    exact pass_loop lane p o n (nextWidth w) { l with idx := t, tmp := l.idx } fit (by omega)
      size ordered fun out q sorted => post out ⟨q.1, q.2.trans perm⟩ sorted
  obtain ⟨out, good, ⟨k, run⟩, j, check⟩ :=
    segment_loop lane p o n w 0 { l with tmp := #[] } fit pos lt len (by simp)
      (by simpa [SortLane.rel] using blocks) (fun _ _ sorted => by simpa using sorted) next
  refine ⟨out, good, ⟨k + 1, fun f => ?_⟩, j + passCost, fun f => ?_⟩
  · rw [← Nat.add_assoc, passLoop]
    simp only [opens5, decide_eq_false done]
    exact run f
  · rw [← Nat.add_assoc]
    simp only [«$block_sort_5$fuel», «$block_sort_8$fuel», «$block_sort_9$fuel», decide_eq_false done]
    exact check f
termination_by n.toNat - w.toNat
decreasing_by exact Nat.sub_lt_sub_left lt (show w.toNat < (nextWidth w).toNat by omega)

def runSort (o : OtherOrders) (f : Nat) := opens o.strings (passLoop o f)

theorem sort_lane (lane : SortLane) (o : OtherOrders) (l : L) (fit : indexFits l.idx.size) :
    SortedRun (fun out => reordered l out ∧ out.idx.toList.Pairwise (lane.rel l)) (fun f => runSort o f l lane.kind)
      (fun f => «sort$fuel» f l lane.kind) := by
  have len : l.idx.size.toUInt64.toNat = l.idx.size := by
    change l.idx.size % UInt64.size = _
    rw [Nat.mod_eq_of_lt]
    unfold indexFits wordBytes at fit
    have : 0 < UInt64.size := by decide
    omega
  obtain ⟨out, post, ⟨k, run⟩, j, check⟩ := pass_loop lane
    (fun out => reordered l out ∧ out.idx.toList.Pairwise (lane.rel l)) o l.idx.size.toUInt64 1 l
    (by rwa [len]) (by decide) len (single_chunks _ _) fun _ perm sorted => ⟨perm, sorted⟩
  refine ⟨out, post, ⟨k, fun f => ?_⟩, j + sortCost, fun f => ?_⟩
  · cases lane <;> exact run f
  rw [← Nat.add_assoc]
  simp only [«sort$fuel», «$block_sort_0$fuel», «$block_sort_2$fuel», «$block_sort_3$fuel»]
  cases lane <;> exact check f


theorem sort_indices (o : OtherOrders) (l : L) (fit : indexFits l.idx.size) :
    SortedRun (reordered l) (fun f => runSort o f l diagnosticsKind)
      (fun f => «sort$fuel» f l diagnosticsKind) := by
  obtain ⟨out, result, run⟩ := sort_lane .diagnostics o l fit
  exact ⟨out, result.1, run⟩

end

section


def restoreLoop : Nat → UInt64 → UInt64 → L → UInt64 × L
  | 0 => fun _ _ _ => default
  | f + 1 => openg15 (restoreLoop f)

def uniqueLoop : Nat → UInt64 → UInt64 → UInt64 → UInt64 → L → UInt64 × L
  | 0 => fun _ _ _ _ _ => default
  | f + 1 => openg5 (compareDiags f) (uniqueLoop f) (restoreLoop f)

def prepareLoop (o : OtherOrders) : Nat → UInt64 → UInt64 → UInt64 → L → UInt64 × L
  | 0 => fun _ _ _ _ => default
  | f + 1 => openg1 (runSort o f) (prepareLoop o f) (uniqueLoop f)

def runDiagnostics (o : OtherOrders) (f : Nat) := openg (prepareLoop o f)

abbrev restoreCost : Nat := 3
abbrev restoredDiagsCost : Nat := 2

theorem diag_read (s : Array Diag) (i : UInt64) (ok : i.toNat < s.size) :
    diag s i = s[i.toNat] := by
  simp [diag, Array.getElem?_eq_getElem ok]

def restoredDiags (i : UInt64) (l : L) :=
  { l with diags := (l.diags.toList ++ l.dtmp.toList.drop i.toNat).toArray }

theorem restore_loop (i n : UInt64) (l : L) (len : n.toNat = l.dtmp.size) :
    Both (fun f => restoreLoop f i n l)
      (fun f => «$block_sort_diags_15$fuel» f i n l) (l.dtmp.size.toUInt64, restoredDiags i l) := by
  by_cases lt : i < n
  · let more := { l with diags := l.diags.push (diag l.dtmp i) }
    have read : i.toNat < l.dtmp.size := len ▸ (show i.toNat < n.toNat from lt)
    have same : restoredDiags i l = restoredDiags (i + 1) more := by
      simp only [restoredDiags, more, Array.toList_push, successor lt, diag_read l.dtmp i read,
        List.append_assoc, List.singleton_append]
      rw [List.drop_eq_getElem_cons (show i.toNat < l.dtmp.toList.length by simpa using read)]
      rfl
    obtain ⟨⟨k, run⟩, j, check⟩ := restore_loop (i + 1) n more len
    rw [same]
    refine ⟨⟨k + 1, fun f => ?_⟩, j + restoreCost, fun f => ?_⟩
    · rw [← Nat.add_assoc, restoreLoop]
      simp only [openg15, decide_eq_true lt]
      exact run f
    · rw [← Nat.add_assoc]
      simp only [«$block_sort_diags_15$fuel», «$block_sort_diags_16$fuel», «$block_sort_diags_18$fuel», decide_eq_true lt]
      exact check f
  · have stop : l.dtmp.toList.length ≤ i.toNat := by
      rw [Array.length_toList, ← len]
      exact Nat.le_of_not_lt lt
    have same : restoredDiags i l = l := by simp [restoredDiags, List.drop_eq_nil_of_le stop]
    rw [same]
    refine ⟨⟨1, fun f => ?_⟩, restoredDiagsCost, fun f => ?_⟩
    · rw [restoreLoop]
      simp only [openg15, decide_eq_false lt]
      rfl
    · simp only [«$block_sort_diags_15$fuel», «$block_sort_diags_17$fuel», decide_eq_false lt]
      rfl
termination_by n.toNat - i.toNat
decreasing_by
  rw [successor lt]
  have : i.toNat < n.toNat := lt
  omega

end

section


def codes (xs : List Diag) := xs.map Diag.code

def toRead (l : L) (i : UInt64) :=
  l.dtmp.toList ++ (l.idx.toList.drop i.toNat).map (diag l.diags)

def withDiag (l : L) (x : UInt64) :=
  { l with dtmp := l.dtmp.push (diag l.diags x) }

theorem codes_next (l : L) (i n : UInt64) (len : n.toNat = l.idx.size) (lt : i < n) :
    toRead l i = toRead (withDiag l (sw l.idx i)) (i + 1) := by
  have read : i.toNat < l.idx.size := len ▸ (show i.toNat < n.toNat from lt)
  simp only [toRead, withDiag, Array.toList_push, successor lt, word_read,
    Array.getElem?_eq_getElem read, List.append_assoc, List.singleton_append]
  rw [List.drop_eq_getElem_cons (show i.toNat < l.idx.toList.length by simpa using read)]
  rfl

theorem codes_skip (l : L) (i n : UInt64) (len : n.toNat = l.idx.size) (lt : i < n)
    (duplicate : (diag l.diags (sw l.idx i)).code ∈ codes l.dtmp.toList) (c : UInt64) :
    c ∈ codes (toRead l i) ↔ c ∈ codes (toRead l (i + 1)) := by
  rw [codes_next l i n len lt]
  simp only [toRead, withDiag, codes, Array.toList_push, List.map_append, List.map_cons,
    List.map_nil, List.mem_append, List.mem_singleton] at *
  exact ⟨fun h => h.elim (fun g => .inl (g.elim id fun e => e.symm ▸ duplicate)) .inr,
    fun h => h.imp_left .inl⟩

def uniqueRun (p : UInt64 → L → Prop) (i n last da : UInt64) (l : L) :=
  ∃ dn out, p dn out ∧ Both (fun f => uniqueLoop f i n last da l)
    (fun f => «$block_sort_diags_5$fuel» f i n last da l) (dn, out)

abbrev uniqueCost : Nat := 7
abbrev uniqueTailCost : Nat := 4
abbrev uniqueDoneCost : Nat := 2

end

section


theorem unique_step (p : UInt64 → L → Prop) (i n last da : UInt64) (l : L)
    (lt : i < n) (seen : last ≠ Vesper.none → (diag l.diags last).code ∈ codes l.dtmp.toList)
    (take : uniqueRun p (i + 1) n (sw l.idx i) da (withDiag l (sw l.idx i)))
    (skip : (diag l.diags (sw l.idx i)).code ∈ codes l.dtmp.toList →
      uniqueRun p (i + 1) n last da l) : uniqueRun p i n last da l := by
  by_cases first : last = Vesper.none
  · obtain ⟨dn, out, post, ⟨k, run⟩, j, check⟩ := take
    refine ⟨dn, out, post, ⟨k + 1, fun f => ?_⟩, j + uniqueCost, fun f => ?_⟩
    · rw [← Nat.add_assoc, uniqueLoop]
      simp only [openg5, decide_eq_true lt, first, bne_self_eq_false]
      exact run f
    · rw [← Nat.add_assoc]
      simp only [«$block_sort_diags_5$fuel», «$block_sort_diags_6$fuel», «$block_sort_diags_9$fuel»,
        «$block_sort_diags_10$fuel», «$block_sort_diags_11$fuel», «$block_sort_diags_13$fuel», «$block_sort_diags_14$fuel»,
        decide_eq_true lt, first, bne_self_eq_false]
      exact check f
  have live : (last != Vesper.none) = true := by simpa using first
  obtain ⟨v, both, code⟩ := compare_diags l l.diags last (sw l.idx i)
  obtain ⟨x, rx, cx⟩ := both.bound
  by_cases equal : (v == 1) = true
  · have dup : (diag l.diags (sw l.idx i)).code ∈ codes l.dtmp.toList := by
      rw [← code (by simpa using equal)]
      exact seen first
    obtain ⟨dn, out, post, h⟩ := skip dup
    obtain ⟨y, ry, cy⟩ := h.bound
    let k := x + y
    refine ⟨dn, out, post, ⟨k + 1, fun f => ?_⟩, k + uniqueCost, fun f => ?_⟩
    · have r := rx (f + k) (by unfold k; omega)
      rw [← Nat.add_assoc, uniqueLoop]
      simp only [openg5, decide_eq_true lt, live, r, equal]
      exact ry (f + k) (by unfold k; omega)
    · have r := cx (f + k + uniqueTailCost) (by unfold k uniqueTailCost; omega)
      rw [← Nat.add_assoc]
      simp only [«$block_sort_diags_5$fuel», «$block_sort_diags_6$fuel», «$block_sort_diags_8$fuel»,
        «$block_sort_diags_10$fuel», «$block_sort_diags_12$fuel», «$block_sort_diags_13$fuel», «$block_sort_diags_14$fuel»,
        decide_eq_true lt, live, r, equal, Bind.bind, Option.bind]
      exact cy (f + k) (by unfold k; omega)
  · have diff : (v == 1) = false := Bool.eq_false_iff.mpr equal
    obtain ⟨dn, out, post, h⟩ := take
    obtain ⟨y, ry, cy⟩ := h.bound
    let k := x + y
    refine ⟨dn, out, post, ⟨k + 1, fun f => ?_⟩, k + uniqueCost, fun f => ?_⟩
    · have r := rx (f + k) (by unfold k; omega)
      rw [← Nat.add_assoc, uniqueLoop]
      simp only [openg5, decide_eq_true lt, live, r, diff]
      exact ry (f + k) (by unfold k; omega)
    · have r := cx (f + k + uniqueTailCost) (by unfold k uniqueTailCost; omega)
      rw [← Nat.add_assoc]
      simp only [«$block_sort_diags_5$fuel», «$block_sort_diags_6$fuel», «$block_sort_diags_8$fuel»,
        «$block_sort_diags_10$fuel», «$block_sort_diags_11$fuel», «$block_sort_diags_13$fuel», «$block_sort_diags_14$fuel»,
        decide_eq_true lt, live, r, diff, Bind.bind, Option.bind]
      exact cy (f + k) (by unfold k; omega)

end

section


def writtenBack (l : L) (da : UInt64) := restoredDiags 0 { l with diags := l.diags.extract 0 da.toNat }

theorem unique_loop (p : UInt64 → L → Prop) (i n last da : UInt64) (l : L)
    (len : n.toNat = l.idx.size) (size : l.dtmp.size ≤ i.toNat) (inside : i.toNat ≤ n.toNat)
    (seen : last ≠ Vesper.none → (diag l.diags last).code ∈ codes l.dtmp.toList)
    (post : ∀ t : Array Diag, t.size ≤ n.toNat →
      (∀ c, c ∈ codes t.toList ↔ c ∈ codes (toRead l i)) →
      p t.size.toUInt64 (writtenBack { l with dtmp := t } da)) :
    uniqueRun p i n last da l := by
  by_cases lt : i < n
  · have before : i.toNat < n.toNat := lt
    have step := successor lt
    refine unique_step p i n last da l lt seen ?_ ?_
    · refine unique_loop p (i + 1) n (sw l.idx i) da (withDiag l (sw l.idx i)) len
        (by simp only [withDiag, Array.size_push]; omega) (by omega) ?_ ?_
      · intro _
        simp [withDiag, codes]
      · intro t bounded kept
        exact post t bounded (by rw [codes_next l i n len lt]; exact kept)
    · intro dup
      exact unique_loop p (i + 1) n last da l len (by omega) (by omega) seen fun t bounded kept =>
        post t bounded fun c => (kept c).trans (codes_skip l i n len lt dup c).symm
  have stop : l.idx.toList.length ≤ i.toNat := by
    rw [Array.length_toList, ← len]
    exact Nat.le_of_not_lt lt
  have count := Nat.le_trans size inside
  have fits : l.dtmp.size.toUInt64.toNat = l.dtmp.size := by
    exact Nat.mod_eq_of_lt (Nat.lt_of_le_of_lt count (UInt64.toNat_lt n))
  obtain ⟨⟨k, run⟩, j, check⟩ :=
    restore_loop 0 l.dtmp.size.toUInt64 { l with diags := l.diags.extract 0 da.toNat } fits
  refine ⟨_, _, post l.dtmp count (by simp [toRead, List.drop_eq_nil_of_le stop]),
    ⟨k + 1, fun f => ?_⟩, j + uniqueDoneCost, fun f => ?_⟩
  · rw [← Nat.add_assoc, uniqueLoop]
    simp only [openg5, decide_eq_false lt]
    exact run f
  · rw [← Nat.add_assoc]
    simp only [«$block_sort_diags_5$fuel», «$block_sort_diags_7$fuel», decide_eq_false lt]
    exact check f
termination_by n.toNat - i.toNat
decreasing_by all_goals omega

end

section


def positions (da i : UInt64) :=
  (List.range' da.toNat (i.toNat - da.toNat)).map Nat.toUInt64

theorem positions_read (ds : Array Diag) (da n : UInt64) (len : n.toNat = ds.size) :
    (positions da n).map (diag ds) = ds.toList.drop da.toNat := by
  apply List.ext_getElem (by simp [positions, len])
  intro j _ h
  simp only [List.length_drop, Array.length_toList] at h
  have room : da.toNat + j < ds.size := by omega
  have fit : (da.toNat + j).toUInt64.toNat = da.toNat + j :=
    Nat.mod_eq_of_lt (Nat.lt_trans room (len ▸ UInt64.toNat_lt n))
  simp only [positions, List.getElem_map, List.getElem_range', Nat.one_mul, List.getElem_drop]
  rw [diag_read _ _ (by rwa [fit])]
  simp only [fit, Array.getElem_toList]

def preparedRun (p : UInt64 → L → Prop) (o : OtherOrders) (i n da : UInt64) (l : L) :=
  ∃ dn out, p dn out ∧ Both (fun f => prepareLoop o f i n da l)
    (fun f => «$block_sort_diags_1$fuel» f i n da l) (dn, out)

abbrev prepareCost : Nat := 3
abbrev sortCallCost : Nat := 2

theorem prepare_loop (p : UInt64 → L → Prop) (o : OtherOrders) (i n da : UInt64) (l : L)
    (start : da.toNat ≤ i.toNat) (endAt : i.toNat ≤ n.toNat)
    (built : l.idx.toList = positions da i) (fit : indexFits (n.toNat - da.toNat))
    (next : ∀ t, scratchView t = scratchView l → t.idx.toList.Perm (positions da n) →
      uniqueRun p 0 t.idx.size.toUInt64 Vesper.none da { t with dtmp := #[] }) :
    preparedRun p o i n da l := by
  by_cases lt : i < n
  · have before : i.toNat < n.toNat := lt
    have step := successor lt
    let more := { l with idx := l.idx.push i }
    have pushed : more.idx.toList = positions da (i + 1) := by
      simp only [more, Array.toList_push, built, positions, step,
        show i.toNat + 1 - da.toNat = i.toNat - da.toNat + 1 by omega, List.range'_1_concat,
        List.map_append, show da.toNat + (i.toNat - da.toNat) = i.toNat by omega]
      simp
    obtain ⟨dn, out, post, ⟨k, run⟩, j, check⟩ :=
      prepare_loop p o (i + 1) n da more (by omega) (by omega) pushed fit next
    refine ⟨dn, out, post, ⟨k + 1, fun f => ?_⟩, j + prepareCost, fun f => ?_⟩
    · rw [← Nat.add_assoc, prepareLoop]
      simp only [openg1, decide_eq_true lt]
      exact run f
    · rw [← Nat.add_assoc]
      simp only [«$block_sort_diags_1$fuel», «$block_sort_diags_2$fuel», «$block_sort_diags_4$fuel», decide_eq_true lt]
      exact check f
  have endEq : i = n := UInt64.toNat_inj.mp (Nat.le_antisymm endAt (Nat.le_of_not_lt lt))
  subst i
  have size : l.idx.size = n.toNat - da.toNat := by simpa [positions] using congrArg List.length built
  obtain ⟨t, ⟨view, perm⟩, sorted⟩ := sort_indices o l (by rwa [size])
  rw [built] at perm
  obtain ⟨dn, out, post, both⟩ := next t view perm
  obtain ⟨x, rx, cx⟩ := sorted.bound
  obtain ⟨y, ry, cy⟩ := both.bound
  let k := x + y
  refine ⟨dn, out, post, ⟨k + 1, fun f => ?_⟩, k + sortCallCost, fun f => ?_⟩
  · have r := rx (f + k) (by unfold k; omega)
    rw [← Nat.add_assoc, prepareLoop]
    simp only [openg1, decide_eq_false lt, r]
    exact ry (f + k) (by unfold k; omega)
  · have r := cx (f + k) (by unfold k; omega)
    rw [← Nat.add_assoc]
    simp only [«$block_sort_diags_1$fuel», «$block_sort_diags_3$fuel», decide_eq_false lt, r, Bind.bind, Option.bind]
    exact cy (f + k) (by unfold k; omega)
termination_by n.toNat - i.toNat
decreasing_by omega

end

section


def sortView (l : L) := { scratchView l with diags := #[], dtmp := #[] }

structure Display (l : L) (da dn : UInt64) (out : L) : Prop where
  frame : sortView out = sortView l
  range : dn.toNat = out.dtmp.size
  body : out.diags.toList = l.diags.toList.take da.toNat ++ out.dtmp.toList
  coverage : ∀ c, c ∈ codes out.dtmp.toList ↔ c ∈ codes (l.diags.toList.drop da.toNat)

theorem display_unique (l : L) (da n : UInt64) (len : n.toNat = l.diags.size) (t : L)
    (view : scratchView t = scratchView l) (perm : t.idx.toList.Perm (positions da n)) :
    uniqueRun (Display l da) 0 t.idx.size.toUInt64 Vesper.none da { t with dtmp := #[] } := by
  have size : t.idx.size = n.toNat - da.toNat := by simpa [positions] using perm.length_eq
  have exactSize : t.idx.size.toUInt64.toNat = t.idx.size :=
    Nat.mod_eq_of_lt (by rw [size]; exact Nat.lt_of_le_of_lt (Nat.sub_le _ _) (UInt64.toNat_lt n))
  have same : t.diags = l.diags := by
    change (scratchView t).diags = (scratchView l).diags
    rw [view]
  refine unique_loop _ _ _ _ _ _ exactSize (by simp) (by simp) (by simp) ?_
  intro ds bound kept
  have fit : ds.size < UInt64.size := Nat.lt_of_le_of_lt bound (UInt64.toNat_lt _)
  refine ⟨?_, Nat.mod_eq_of_lt fit, ?_, ?_⟩
  · change sortView (scratchView t) = sortView (scratchView l)
    rw [view]
  · simp [writtenBack, restoredDiags, same, List.extract]
  · intro c
    change c ∈ codes ds.toList ↔ _
    rw [kept]
    simp only [toRead, UInt64.toNat_zero, List.drop_zero,
      List.nil_append, same]
    rw [← positions_read l.diags da n len]
    exact ((perm.map (diag l.diags)).map Diag.code).mem_iff

abbrev diagnosticsCost : Nat := 2

theorem sort_diagnostics (o : OtherOrders) (l : L) (da : UInt64)
    (start : da.toNat ≤ l.diags.size) (small : l.diags.size < UInt64.size)
    (allocated : allocatedIndices (l.diags.size - da.toNat)) :
    ∃ dn out, Display l da dn out ∧ Both (fun f => runDiagnostics o f l da)
      (fun f => «sort_diags$fuel» f l da) (dn, out) := by
  let n := l.diags.size.toUInt64
  have len : n.toNat = l.diags.size := Nat.mod_eq_of_lt small
  obtain ⟨dn, out, post, ⟨k, run⟩, j, check⟩ :=
    prepare_loop (Display l da) o da n da { l with idx := #[] } (by simp) (by rwa [len])
      (by simp [positions]) (by rw [len]; exact allocated_index_fits _ allocated)
      (display_unique l da n len)
  refine ⟨dn, out, post, ⟨k, fun f => run f⟩, j + diagnosticsCost, fun f => ?_⟩
  rw [← Nat.add_assoc]
  simp only [«sort_diags$fuel», «$block_sort_diags_0$fuel»]
  exact check f

end

section


theorem keep_diags (l : L) (i : UInt64) (n : Nat) :
    (storeMany snapshotNode l i n).diags = l.diags := by
  induction n generalizing l i with
  | zero => rfl
  | succ n ih =>
    rw [storeMany, ih, snapshotNode]
    split
    · unfold copyFeatures copyEdges copySystems
      simp only [appendNode]
      change (withoutEdges (storeMany _ _ _ _)).diags = _
      rw [store_frame (fun v => pushNative v _) (fun _ _ => rfl),
        store_frame (fun v => pushDependency v _) (fun _ _ => rfl)]
      rfl
    · rfl

theorem commit_saved (l out : L) (da dn : UInt64)
    (run : Both (fun f => runCommit f l da dn) (fun f => «commit$fuel» f l da dn) ((), out)) :
    savedRun (storeMany snapshotNode l 0 l.np.toNat) out l.gn.size.toUInt64 da dn := by
  obtain ⟨o, saved, both⟩ := save_snapshot l da dn
  obtain ⟨i, r⟩ := run.code
  obtain ⟨j, q⟩ := both.code
  specialize r j
  specialize q i
  rw [Nat.add_comm, q] at r
  cases r
  exact saved

theorem commit_fields (l out : L) (da dn : UInt64)
    (run : Both (fun f => runCommit f l da dn) (fun f => «commit$fuel» f l da dn) ((), out)) :
    restFields (nodeFields l out) out = out := by
  have frame (b : L) (i : UInt64) (n : Nat) :
      nodeFields (storeMany snapshotNode b i n) out = nodeFields b out := by
    induction n generalizing b i with
    | zero => rfl
    | succ n ih =>
      rw [storeMany, ih]
      have step := congrArg (fun x => nodeFields x out) (node_fields b i)
      exact step.symm
  rw [← frame l 0 l.np.toNat]
  obtain ⟨_, _, _, _, _, _, _, eq⟩ := commit_saved l out da dn run
  rw [eq]
  rfl

theorem commit_diags (l out : L) (da dn : UInt64)
    (run : Both (fun f => runCommit f l da dn) (fun f => «commit$fuel» f l da dn) ((), out)) :
    out.diags = l.diags := by
  obtain ⟨_, _, _, _, _, _, _, rfl⟩ := commit_saved l out da dn run
  exact keep_diags l 0 l.np.toNat

def runFinish (o : OtherOrders) (f : Nat) := openz (runDiagnostics o f) (runCommit f)

theorem finish_both (o : OtherOrders) (l sorted out : L) (da dn : UInt64)
    (sort : Both (fun f => runDiagnostics o f l da)
      (fun f => «sort_diags$fuel» f l da) (dn, sorted))
    (commit : Both (fun f => runCommit f sorted da dn)
      (fun f => «commit$fuel» f sorted da dn) ((), out)) :
    Both (fun f => runFinish o f l da) (fun f => «finish_snapshot$fuel» f l da) ((), out) := by
  obtain ⟨x, rx, cx⟩ := sort.bound
  obtain ⟨y, ry, cy⟩ := commit.bound
  let k := x + y
  refine ⟨⟨k, fun f => ?_⟩, k + 1, fun f => ?_⟩
  · have r := rx (f + k) (by unfold k; omega)
    have t := ry (f + k) (by unfold k; omega)
    simp only [runFinish, openz, r, t]
    exact congrArg (fun v => ((), v)) (commit_fields sorted out da dn commit)
  · have r := cx (f + k) (by unfold k; omega)
    have t := cy (f + k) (by unfold k; omega)
    rw [← Nat.add_assoc]
    simp only [«finish_snapshot$fuel», Bind.bind, Option.bind, r, t]
    exact congrArg (fun v => some ((), v)) (commit_fields sorted out da dn commit)

end

section


theorem no_codes (xs : List Diag) :
    noEscalation xs ↔ packageEscape ∉ codes xs ∧ edgeEscape ∉ codes xs := by
  constructor
  · intro safe
    constructor
    · intro bad
      obtain ⟨d, mem, eq⟩ := List.mem_map.mp bad
      exact (safe d mem).1 eq
    · intro bad
      obtain ⟨d, mem, eq⟩ := List.mem_map.mp bad
      exact (safe d mem).2 eq
  · rintro ⟨pkg, edge⟩ d mem
    exact ⟨fun eq => pkg (List.mem_map.mpr ⟨d, mem, eq⟩),
      fun eq => edge (List.mem_map.mpr ⟨d, mem, eq⟩)⟩

theorem empty_codes (xs ys : List Diag) (same : ∀ c, c ∈ codes xs ↔ c ∈ codes ys) :
    xs = [] ↔ ys = [] := by
  cases xs with
  | nil =>
    cases ys with
    | nil => simp
    | cons d ds => simpa [codes] using same d.code
  | cons d ds =>
    cases ys with
    | nil => simpa [codes] using same d.code
    | cons => simp

def shownDiags (out : L) (s : Snap) :=
  (out.diags.toList.drop s.diag_at.toNat).take s.diag_n.toNat

theorem display_result {l sorted out : L} {da dn : UInt64} (s : Snap)
    (display : Display l da dn sorted) (same : out.diags = sorted.diags)
    (start : da.toNat ≤ l.diags.size) (atEq : s.diag_at = da) (nEq : s.diag_n = dn)
    (graph : s.graph = true ↔ dn = 0) :
    out.diags.toList.take da.toNat = l.diags.toList.take da.toNat ∧
    (∀ c, c ∈ codes (shownDiags out s) ↔ c ∈ codes (l.diags.toList.drop da.toNat)) ∧
    (s.graph = true ↔ l.diags.toList.drop da.toNat = []) := by
  have count : (l.diags.toList.take da.toNat).length = da.toNat := by simp [Nat.min_eq_left start]
  have shown : shownDiags out s = sorted.dtmp.toList := by
    rw [shownDiags, atEq, nEq, same, display.body, display.range]
    rw [List.drop_append_of_le_length (by omega)]
    simp
    exact List.take_of_length_le (by simp)
  refine ⟨?_, by rw [shown]; exact display.coverage, ?_⟩
  · rw [same, display.body, List.take_append_of_le_length (by omega)]
    exact List.take_of_length_le (by omega)
  · rw [graph, ← empty_codes _ _ display.coverage, ← UInt64.toNat_inj, display.range]
    simp

end

section


theorem sorted_frame {b l sorted : L}
    (view : stable (dataView l) = stable (dataView b))
    (frame : sortView sorted = sortView l) :
    stable (dataView sorted) =
      stable (dataView { b with idx := sorted.idx, tmp := sorted.tmp, dtmp := sorted.dtmp }) := by
  let align := fun t : L => { t with idx := sorted.idx, tmp := sorted.tmp, dtmp := sorted.dtmp }
  have dropped (t : L) : align (stable (dataView (sortView t))) = align (stable (dataView t)) := by
    cases t
    rfl
  have same := congrArg (fun t => align (stable (dataView t))) frame
  rw [dropped, dropped, view] at same
  exact same

theorem sorted_snapshot {b l sorted out : L} {da dn : UInt64}
    (view : stable (dataView l) = stable (dataView b))
    (rows : ∀ p c, row b l p c ↔ Uses (declarationGraph b) p c)
    (display : Display l da dn sorted)
    (copied : snapshotRows sorted out da dn) : exactSnapshot b out := by
  let base := { b with idx := sorted.idx, tmp := sorted.tmp, dtmp := sorted.dtmp }
  have aligned : stable (dataView sorted) = stable (dataView base) :=
    sorted_frame view display.frame
  have exactRows : ∀ p c, row base sorted p c ↔ Uses (declarationGraph base) p c := by
    intro p c
    change row b (sortView sorted) p c ↔ Uses (declarationGraph b) p c
    rw [display.frame]
    exact rows p c
  exact snapshot_exact (b := base) aligned exactRows copied

-- The range can include diagnostics accumulated before the capability checks.
-- Distinguish these from the new reports and preserve them in the graph decision.
theorem checked_finish {b : L} (ok : Declarations b) (space : roomForNodes b)
    (o : OtherOrders) (da : UInt64) (start : da.toNat ≤ b.diags.size) :
    ∃ l v result added, IndexRuns (.build b) l ∧ Runs (.entry l) v ∧
      Both (fun f => runChecks f v) (fun f => «final_checks$fuel» f v) ((), result) ∧
      result.diags.toList = b.diags.toList ++ added ∧
      (noEscalation added ↔ ∃ solution, Checked (declarationGraph b) solution) ∧
      warningCoverage b added ∧
      (result.diags.size < UInt64.size → allocatedIndices (result.diags.size - da.toNat) →
        ∃ out s, Both (fun f => runFinish o f result da)
          (fun f => «finish_snapshot$fuel» f result da) ((), out) ∧ exactSnapshot b out ∧
          out.snaps = b.snaps.push s ∧ s.diag_at = da ∧
          out.diags.toList.take da.toNat = b.diags.toList.take da.toNat ∧
          (∀ c, c ∈ codes (shownDiags out s) ↔
            c ∈ codes (b.diags.toList.drop da.toNat) ∨ c ∈ codes added) ∧
          (s.graph = true ↔ b.diags.toList.drop da.toNat = [] ∧ added = []) ∧
          (noEscalation (shownDiags out s) ↔ noEscalation (b.diags.toList.drop da.toNat) ∧
            ∃ solution, Checked (declarationGraph b) solution)) := by
  obtain ⟨l, v, result, added, index, run, final, rows, view, posted, decision, names⟩ := checked_reports ok
  refine ⟨l, v, result, added, index, run, final, posted, decision, names, ?_⟩
  intro small allocated
  have beginAt : da.toNat ≤ b.diags.toList.length := by simpa using start
  have valid : da.toNat ≤ result.diags.size := by
    rw [← Array.length_toList, posted, List.length_append]
    omega
  obtain ⟨dn, sorted, display, both⟩ := sort_diagnostics o result da valid small allocated
  have room : roomForNodes sorted := by
    change roomForNodes (sortView sorted)
    rw [display.frame]
    change roomForNodes (stable (dataView result))
    rw [view]
    exact space
  obtain ⟨out, copied, commit⟩ := committed_rows sorted room da dn
  have exactRows := sorted_snapshot view rows display copied
  obtain ⟨s, snaps, _, _, atEq, nEq, graph, _⟩ := copied
  obtain ⟨kept, coverage, clean⟩ := display_result s display (commit_diags _ _ _ _ commit)
    valid atEq nEq graph
  rw [posted, List.take_append_of_le_length beginAt] at kept
  have portionEq : result.diags.toList.drop da.toNat = b.diags.toList.drop da.toNat ++ added := by
    rw [posted, List.drop_append_of_le_length beginAt]
  rw [portionEq, List.append_eq_nil_iff] at clean
  have covered : ∀ c, c ∈ codes (shownDiags out s) ↔
      c ∈ codes (b.diags.toList.drop da.toNat) ∨ c ∈ codes added := by
    intro c
    rw [coverage, portionEq, codes, List.map_append, List.mem_append]
    rfl
  refine ⟨out, s, finish_both o _ _ _ _ _ both commit, exactRows, ?_, atEq, kept, covered, clean, ?_⟩
  · have same : sorted.snaps = b.snaps := by
      change (sortView sorted).snaps = (stable (dataView b)).snaps
      rw [display.frame]
      change (stable (dataView result)).snaps = _
      rw [view]
    rw [snaps, same]
  · rw [← decision, no_codes, no_codes, no_codes, covered, covered]
    exact ⟨fun h => ⟨⟨fun x => h.1 (.inl x), fun x => h.2 (.inl x)⟩,
      ⟨fun x => h.1 (.inr x), fun x => h.2 (.inr x)⟩⟩,
      fun h => ⟨fun x => x.elim h.1.1 h.2.1, fun x => x.elim h.1.2 h.2.2⟩⟩

end

section


def runComplete (o : OtherOrders) (f : Nat) :=
  openy (fun l => indexCode f (.build l)) (fun l => execute f (.entry l))
    (runChecks f) (runFinish o f)

theorem complete_both (o : OtherOrders) (b l v result out : L) (da : UInt64)
    (idx : IndexRuns (.build b) l) (propagated : Runs (.entry l) v)
    (frame : fixed v = fixed l)
    (final : Both (fun f => runChecks f v) (fun f => «final_checks$fuel» f v) ((), result))
    (finish : Both (fun f => runFinish o f result da)
      (fun f => «finish_snapshot$fuel» f result da) ((), out)) :
    Both (fun f => runComplete o f b da) (fun f => «complete_snapshot$fuel» f b da) ((), out) := by
  have fields := congrArg (fun base : L => {base with
    queue := v.queue
    queued := v.queued
    rrow := v.rrow
    hasn := v.hasn
    nc := v.nc
    np := v.np
    plist := v.plist
    pstart := v.pstart}) frame.symm
  dsimp only [fixed] at fields
  obtain ⟨i, index⟩ := idx
  have closure : Both (fun f => execute f (.entry l))
      (fun f => «propagate$fuel» f l) ((), v) := ⟨propagated.code, propagated.proof⟩
  obtain ⟨j, rj, cj⟩ := closure.bound
  obtain ⟨x, rx, cx⟩ := final.bound
  obtain ⟨y, ry, cy⟩ := finish.bound
  let k := i + j + x + y
  refine ⟨⟨k, fun f => ?_⟩, k + 1, fun f => ?_⟩
  · have a := (index (f + k) (by unfold k; omega)).1
    have r := rj (f + k) (by unfold k; omega)
    have s := rx (f + k) (by unfold k; omega)
    have t := ry (f + k) (by unfold k; omega)
    simp only [runComplete, openy, a, r, fields, s, t]
    rfl
  · have a : «reverse_index$fuel» (m := Option) (f + k) b = some ((), l) :=
      (index (f + k) (by unfold k; omega)).2
    have r := cj (f + k) (by unfold k; omega)
    have s := cx (f + k) (by unfold k; omega)
    have t := cy (f + k) (by unfold k; omega)
    rw [← Nat.add_assoc]
    simp only [«complete_snapshot$fuel», Bind.bind, Option.bind, a, r, fields, s, t]
    rfl


-- The capacity condition is on reports produced by the preceding stages.
-- Their existence follows from checked_reports, independently of allocation.
def produced (b : L) (added : List Diag) :=
  ∃ l v result, IndexRuns (.build b) l ∧ Runs (.entry l) v ∧
    Both (fun f => runChecks f v) (fun f => «final_checks$fuel» f v) ((), result) ∧
    result.diags.toList = b.diags.toList ++ added

def reportRoom (b : L) (da : UInt64) :=
  ∀ added, produced b added →
    b.diags.size + added.length < UInt64.size ∧
    allocatedIndices (b.diags.size + added.length - da.toNat)

theorem checked_complete {b : L} (ok : Declarations b) (space : roomForNodes b)
    (o : OtherOrders) (da : UInt64) (start : da.toNat ≤ b.diags.size) (room : reportRoom b da) :
    ∃ added out s, produced b added ∧
      (noEscalation added ↔ ∃ solution, Checked (declarationGraph b) solution) ∧
      warningCoverage b added ∧
      Both (fun f => runComplete o f b da) (fun f => «complete_snapshot$fuel» f b da) ((), out) ∧
      exactSnapshot b out ∧ out.snaps = b.snaps.push s ∧ s.diag_at = da ∧
      out.diags.toList.take da.toNat = b.diags.toList.take da.toNat ∧
      (∀ c, c ∈ codes (shownDiags out s) ↔
        c ∈ codes (b.diags.toList.drop da.toNat) ∨ c ∈ codes added) ∧
      (s.graph = true ↔ b.diags.toList.drop da.toNat = [] ∧ added = []) ∧
      (noEscalation (shownDiags out s) ↔ noEscalation (b.diags.toList.drop da.toNat) ∧
        ∃ solution, Checked (declarationGraph b) solution) := by
  obtain ⟨l, v, result, added, index, run, final, posted, decision, names, finish⟩ :=
    checked_finish ok space o da start
  have reports : produced b added := ⟨l, v, result, index, run, final, posted⟩
  have len : result.diags.size = b.diags.size + added.length := by
    simpa using congrArg List.length posted
  rw [len] at finish
  obtain ⟨fit, allocated⟩ := room added reports
  obtain ⟨out, s, done, post⟩ := finish fit allocated
  obtain ⟨l', idx, _, valid⟩ := forward_input (declaration_input ok)
  have same : l' = l := by
    obtain ⟨i, first⟩ := idx
    obtain ⟨j, second⟩ := index
    exact congrArg Prod.snd (((first (i+j) (by omega)).1).symm.trans (second (i+j) (by omega)).1)
  subst l'
  obtain ⟨u, other, frame, _, _⟩ := emitted_closure valid
  rw [other.unique run] at frame
  exact ⟨added, out, s, reports, decision, names, complete_both o b l v result out da index run frame final done, post⟩

end

section


theorem warned_code (ds : List Diag) :
    unsafeWarning ∈ codes ds ↔ ∃ name, name ∈ warnedPackages ds := by
  constructor
  · intro mem
    obtain ⟨d, present, eq⟩ := List.mem_map.mp mem
    exact ⟨d.pkg, List.mem_map.mpr ⟨d, List.mem_filter.mpr ⟨present, beq_iff_eq.mpr eq⟩, rfl⟩⟩
  · rintro ⟨name, mem⟩
    obtain ⟨d, included, _⟩ := List.mem_map.mp mem
    obtain ⟨present, flag⟩ := List.mem_filter.mp included
    exact List.mem_map.mpr ⟨d, present, beq_iff_eq.mp flag⟩

theorem checked_foreign {b : L} (ok : Declarations b) (space : roomForNodes b)
    (o : OtherOrders) (da : UInt64) (start : da.toNat ≤ b.diags.size) (room : reportRoom b da)
    (names : namedColumns b) :
    ∃ added out s, produced b added ∧
      Both (fun f => runComplete o f b da) (fun f => «complete_snapshot$fuel» f b da) ((), out) ∧
      out.snaps = b.snaps.push s ∧ s.diag_at = da ∧
      (∀ name, name ∈ warnedPackages added ↔ warnsFor b name) ∧
      (unsafeWarning ∈ codes (shownDiags out s) ↔
        unsafeWarning ∈ codes (b.diags.toList.drop da.toNat) ∨ ∃ name, warnsFor b name) := by
  obtain ⟨added, out, s, reports, _, warnings, both, _, snaps, startAt, _, shown, _⟩ :=
    checked_complete ok space o da start room
  refine ⟨added, out, s, reports, both, snaps, startAt, warnings names, ?_⟩
  rw [shown, warned_code added]
  exact or_congr Iff.rfl (exists_congr (warnings names))

end

section


def clearLoop : Nat → UInt64 → UInt64 → Array Bool → Unit × Array Bool
  | 0 => fun _ _ _ => default
  | f + 1 => openf1 (clearLoop f)

def clearBits (f : Nat) := openf (clearLoop f)

theorem clear_loop (i n : UInt64) (le : i.toNat ≤ n.toNat) :
    Both (fun f => clearLoop f i n (Array.replicate i.toNat false))
      (fun f => «$block_fill_bool_1$fuel» f i n (Array.replicate i.toNat false))
      ((), Array.replicate n.toNat false) := by
  by_cases lt : i < n
  · have before : i.toNat < n.toNat := lt
    obtain ⟨⟨k, run⟩, j, check⟩ := clear_loop (i + 1) n (by rw [successor lt]; omega)
    rw [successor lt, Array.replicate_succ] at run check
    refine ⟨⟨k + 1, fun f => ?_⟩, j + fillPushCost, fun f => ?_⟩
    · rw [← Nat.add_assoc, clearLoop]
      simp only [openf1, decide_eq_true lt]
      exact run f
    · rw [← Nat.add_assoc]
      simp only [«$block_fill_bool_1$fuel», «$block_fill_bool_2$fuel»,
        «$block_fill_bool_4$fuel», decide_eq_true lt]
      exact check f
  · have eq := UInt64.toNat_inj.mp (Nat.le_antisymm le (Nat.le_of_not_lt lt))
    subst i
    refine ⟨⟨1, fun f => ?_⟩, fillReturnCost, fun f => ?_⟩
    · rw [clearLoop]
      simp only [openf1, decide_eq_false lt]
      rfl
    · simp only [«$block_fill_bool_1$fuel», «$block_fill_bool_3$fuel», decide_eq_false lt]
      rfl
termination_by n.toNat - i.toNat
decreasing_by rw [successor lt]; omega

theorem clear_bits (s : Array Bool) (n : UInt64) :
    ∃ k, ∀ f, k ≤ f → clearBits f s n = ((), Array.replicate n.toNat false) ∧
      «fill_bool$fuel» f s n = some ((), Array.replicate n.toNat false) := by
  obtain ⟨⟨k, run⟩, j, check⟩ := clear_loop 0 n (by simp)
  refine ⟨k + j + fillCallCost, fun f bound => ?_⟩
  constructor
  · have eq := run (f - k)
    rw [Nat.sub_add_cancel (by omega)] at eq
    exact eq
  · obtain ⟨d, rfl⟩ := Nat.exists_eq_add_of_le bound
    rw [Nat.add_right_comm]
    simp only [«fill_bool$fuel», «$block_fill_bool_0$fuel»]
    have eq := check (k + d)
    rw [Nat.add_right_comm] at eq
    exact eq

end

section


def initialized (l : L) (np : UInt64) :=
  { l with
    frow := Array.replicate (mul np l.nf).toNat false
    nrow := Array.replicate (mul np l.nf).toNat false
    rrow := Array.replicate (mul np l.nc).toNat false
    reach := Array.replicate np.toNat false
    hasn := Array.replicate np.toNat false
    queued := Array.replicate np.toNat false
    nfirst := Array.replicate (mul np nodeStride).toNat 0
    ea := #[]
    eb := #[]
    queue := #[] }

def runInitialize (f : Nat) := openh (clearBits f) (fillCode f)

abbrev initializeCost : Nat := 2

theorem initialize_rows (l : L) (np : UInt64) :
    Both (fun f => runInitialize f l np) (fun f => «initialize_rows$fuel» f l np)
      ((), initialized l np) := by
  obtain ⟨a, feature⟩ := clear_bits l.frow (mul np l.nf)
  obtain ⟨b, node⟩ := clear_bits l.nrow (mul np l.nf)
  obtain ⟨c, required⟩ := clear_bits l.rrow (mul np l.nc)
  obtain ⟨d, reachable⟩ := clear_bits l.reach np
  obtain ⟨e, active⟩ := clear_bits l.hasn np
  obtain ⟨g, queued⟩ := clear_bits l.queued np
  obtain ⟨h, spans⟩ := fill_run l.nfirst (mul np nodeStride) 0
  let k := a + b + c + d + e + g + h
  refine ⟨⟨k, fun f => ?_⟩, k + initializeCost, fun f => ?_⟩
  all_goals
    specialize feature (f + k) (by unfold k; omega)
    specialize node (f + k) (by unfold k; omega)
    specialize required (f + k) (by unfold k; omega)
    specialize reachable (f + k) (by unfold k; omega)
    specialize active (f + k) (by unfold k; omega)
    specialize queued (f + k) (by unfold k; omega)
    specialize spans (f + k) (by unfold k; omega)
    unfold nodeStride at spans
  · simp only [runInitialize, openh, feature.1, node.1, required.1, reachable.1, active.1,
      queued.1, spans.1]
    rfl
  · rw [← Nat.add_assoc]
    simp only [«initialize_rows$fuel», «$block_initialize_rows_0$fuel», Bind.bind, Option.bind,
      feature.2, node.2, required.2, reachable.2, active.2, queued.2, spans.2]
    rfl

end

section


def rowSpace (l : L) :=
  l.np.toNat * l.nf.toNat < UInt64.size ∧
  l.np.toNat * l.nc.toNat < UInt64.size ∧
  l.np.toNat * nodeStride.toNat < UInt64.size

def vacant (np width : UInt64) (bits : Array Bool) :=
  bits.size = np.toNat * width.toNat ∧
  ∀ p j, p < np → j < width → bits[(add (mul p width) j).toNat]? = some false

theorem cell_exact {np width p j : UInt64} (fit : np.toNat * width.toNat < UInt64.size)
    (lp : p < np) (lj : j < width) :
    (add (mul p width) j).toNat = p.toNat * width.toNat + j.toNat ∧
    p.toNat * width.toNat + j.toNat < np.toNat * width.toNat := by
  have next : p.toNat + 1 ≤ np.toNat := lp
  have stride := Nat.mul_le_mul_right width.toNat next
  rw [Nat.succ_mul] at stride
  have col : j.toNat < width.toNat := lj
  refine ⟨?_, by omega⟩
  change (p * width + j).toNat = _
  unfold UInt64.size at fit
  rw [UInt64.toNat_add, UInt64.toNat_mul,
    Nat.mod_eq_of_lt (show p.toNat * width.toNat < UInt64.size by unfold UInt64.size; omega),
    Nat.mod_eq_of_lt (by omega)]

theorem empty_matrix {np width : UInt64} (fit : np.toNat * width.toNat < UInt64.size) :
    vacant np width (Array.replicate (mul np width).toNat false) := by
  have size : (mul np width).toNat = np.toNat * width.toNat := by
    change (np * width).toNat = _
    rw [UInt64.toNat_mul]
    exact Nat.mod_eq_of_lt fit
  refine ⟨by simp [size], ?_⟩
  intro p j lp lj
  obtain ⟨address, bound⟩ := cell_exact fit lp lj
  rw [size, address]
  simp [bound]

theorem initial_rows (l : L) (fit : rowSpace l) :
    ∃ out, Both (fun f => runInitialize f l l.np)
      (fun f => «initialize_rows$fuel» f l l.np) ((), out) ∧
      out = initialized l l.np ∧ vacant l.np l.nf out.frow ∧
      vacant l.np l.nf out.nrow ∧ vacant l.np l.nc out.rrow ∧
      out.queued.size = l.np.toNat ∧
      (∀ p, p < l.np → out.queued[p.toNat]? = some false ∧
        out.reach[p.toNat]? = some false ∧ out.hasn[p.toNat]? = some false) ∧
      (∀ p j, p < l.np → j < nodeStride →
        out.nfirst[(add (mul p nodeStride) j).toNat]? = some 0) ∧
      out.ea = #[] ∧ out.eb = #[] ∧ out.queue = #[] := by
  obtain ⟨features, caps, spans⟩ := fit
  refine ⟨_, initialize_rows l l.np, rfl, empty_matrix features, empty_matrix features,
    empty_matrix caps, by simp [initialized], ?_, ?_, rfl, rfl, rfl⟩
  · intro p live
    have bound : p.toNat < l.np.toNat := live
    simp [initialized, bound]
  · intro p j lp lj
    obtain ⟨address, bound⟩ := cell_exact spans lp lj
    have size : (mul l.np nodeStride).toNat = l.np.toNat * nodeStride.toNat := by
      change (l.np * nodeStride).toNat = _
      rw [UInt64.toNat_mul]
      exact Nat.mod_eq_of_lt spans
    simp [initialized, size, address, bound]

end

section


def featureSlot (b : L) (p j : UInt64) := add (mul p b.nf) j

structure FeatureSpan (b : L) (p : UInt64) (x : Span) : Prop where
  packed : ValidSpan b x
  inside : p < b.np
  fits : b.np.toNat * b.nf.toNat < UInt64.size
  length : b.frow.size = b.np.toNat * b.nf.toNat
  mapped : ∀ d, member b x d → fx b d < b.nf ∧ sw b.flist (fx b d) = d
  inverse : ∀ j, j < b.nf → fx b (sw b.flist j) = j

def featuresWritten (b : L) (p : UInt64) (x : Span) (i : UInt64) (bits : Array Bool) :=
  bits.size = b.frow.size ∧ ∀ slot,
    sbool bits slot = true ↔ sbool b.frow slot = true ∨
      ∃ d, seen b x i d ∧ featureSlot b p (fx b d) = slot

variable {b : L} {p i : UInt64} {x : Span} {bits : Array Bool}

theorem cell_unique {np width p q c d : UInt64} (fit : np.toNat * width.toNat < UInt64.size)
    (lp : p < np) (lq : q < np) (left : c < width) (right : d < width)
    (eq : add (mul p width) c = add (mul q width) d) : p = q ∧ c = d := by
  have equal := congrArg UInt64.toNat eq
  rw [(cell_exact fit lp left).1, (cell_exact fit lq right).1] at equal
  have same : p = q := by
    apply UInt64.toNat_inj.mp
    have l : c.toNat < width.toNat := left
    have r : d.toNat < width.toNat := right
    apply Nat.le_antisymm
    · apply Nat.le_of_not_lt
      intro h
      have order := Nat.mul_le_mul_right width.toNat
        (show q.toNat + 1 ≤ p.toNat by omega)
      rw [Nat.succ_mul] at order
      omega
    · apply Nat.le_of_not_lt
      intro h
      have order := Nat.mul_le_mul_right width.toNat
        (show p.toNat + 1 ≤ q.toNat by omega)
      rw [Nat.succ_mul] at order
      omega
  rw [same] at equal
  exact ⟨same, UInt64.toNat_inj.mp (by omega)⟩

theorem feature_slot_eq (valid : FeatureSpan b p x)
    {q c d : UInt64} (inside : q < b.np) (left : c < b.nf) (right : d < b.nf)
    (eq : featureSlot b p c = featureSlot b q d) : p = q ∧ c = d :=
  cell_unique valid.fits valid.inside inside left right eq

theorem feature_cell (valid : FeatureSpan b p x) (written : featuresWritten b p x x.count bits)
    {q j : UInt64} (inside : q < b.np) (col : j < b.nf) :
    sbool bits (featureSlot b q j) = true ↔ sbool b.frow (featureSlot b q j) = true ∨
      (p = q ∧ member b x (sw b.flist j)) := by
  rw [written.2]
  refine or_congr Iff.rfl ?_
  constructor
  · rintro ⟨d, mem, slot⟩
    obtain ⟨lt, id⟩ := valid.mapped d mem
    obtain ⟨eq, same⟩ := feature_slot_eq valid inside lt col slot
    exact ⟨eq, by rw [← same, id]; exact mem⟩
  · rintro ⟨rfl, mem⟩
    exact ⟨_, mem, by rw [valid.inverse j col]⟩

end

section


def addRequest (b : L) (p : UInt64) (x : Span) (i : UInt64) (bits : Array Bool) :=
  (setb bits (featureSlot b p (fx b (id_at b (add x.start i)))) true).2

variable {b : L} {p i : UInt64} {x : Span} {bits : Array Bool}

theorem requested_next (valid : FeatureSpan b p x) (lt : i < x.count)
    (prior : featuresWritten b p x i bits) :
    featuresWritten b p x (i + 1) (addRequest b p x i bits) := by
  let id := id_at b (add x.start i)
  have mem : member b x id := ⟨i, lt, span_id valid.packed lt⟩
  have bound := cell_exact valid.fits valid.inside (valid.mapped id mem).1
  have fits : (featureSlot b p (fx b id)).toNat < bits.size := by
    rw [prior.1, valid.length, featureSlot, bound.1]
    exact bound.2
  refine ⟨(set_size _ _ _).trans prior.1, ?_⟩
  intro slot
  unfold addRequest
  rw [set_read _ _ _ _ fits]
  by_cases eq : featureSlot b p (fx b id) = slot
  · refine ⟨fun _ => .inr ⟨id, (span_next valid.packed lt id).mpr (.inr rfl), eq⟩, ?_⟩
    exact fun _ => ite_eq_left eq
  · rw [ite_eq_right eq, prior.2]
    refine or_congr Iff.rfl ?_
    constructor
    · rintro ⟨d, seen, atSlot⟩
      exact ⟨d, (span_next valid.packed lt d).mpr (.inl seen), atSlot⟩
    · rintro ⟨d, seen, atSlot⟩
      rcases (span_next valid.packed lt d).mp seen with earlier | current
      · exact ⟨d, earlier, atSlot⟩
      · subst d
        exact False.elim (eq atSlot)

def requestLoop : Nat → UInt64 → UInt64 → UInt64 → UInt64 → L → Unit × L
  | 0 => fun _ _ _ _ _ => default
  | f + 1 => openq1 (requestLoop f)

def requestCode (f : Nat) := openq (requestLoop f)
def rootCode (f : Nat) := openx (requestCode f)

abbrev requestStepCost : Nat := 3
abbrev requestEndCost : Nat := 2
abbrev requestEntryCost : Nat := 2

theorem request_loop {i : UInt64} {bits : Array Bool} (valid : FeatureSpan b p x) (le : i.toNat ≤ x.count.toNat)
    (prior : featuresWritten b p x i bits) :
    ∃ result, featuresWritten b p x x.count result ∧
      Both (fun f => requestLoop f i x.count x.start (mul p b.nf) { b with frow := bits })
        (fun f => «$block_request_features_1$fuel» f i x.count x.start (mul p b.nf)
          { b with frow := bits }) ((), { b with frow := result }) := by
  by_cases lt : i < x.count
  · have before : i.toNat < x.count.toNat := lt
    have step := successor lt
    obtain ⟨result, done, ⟨k, run⟩, j, check⟩ :=
      request_loop valid (i := i + 1) (by omega) (requested_next valid lt prior)
    refine ⟨result, done, ⟨k + 1, fun f => ?_⟩, j + requestStepCost, fun f => ?_⟩
    · rw [← Nat.add_assoc, requestLoop]
      simp only [openq1, decide_eq_true lt]
      exact run f
    · rw [← Nat.add_assoc]
      simp only [«$block_request_features_1$fuel», «$block_request_features_2$fuel»,
        «$block_request_features_4$fuel», decide_eq_true lt]
      exact check f
  · have eq := UInt64.toNat_inj.mp (Nat.le_antisymm le (Nat.le_of_not_lt lt))
    subst i
    refine ⟨bits, prior, ⟨1, fun f => ?_⟩, requestEndCost, fun f => ?_⟩
    · rw [requestLoop]
      simp only [openq1, decide_eq_false lt]
      rfl
    · simp only [«$block_request_features_1$fuel», «$block_request_features_3$fuel»,
        decide_eq_false lt]
      rfl
termination_by x.count.toNat - i.toNat
decreasing_by omega

end

section


def requestedFeatures (b : L) (p : UInt64) (x : Span) (bits : Array Bool) :=
  bits.size = b.frow.size ∧ ∀ q j, q < b.np → j < b.nf →
    (sbool bits (featureSlot b q j) = true ↔ sbool b.frow (featureSlot b q j) = true ∨
      (p = q ∧ member b x (sw b.flist j)))

variable {b : L} {p : UInt64} {x : Span}

theorem feature_request (valid : FeatureSpan b p x) :
    ∃ bits, requestedFeatures b p x bits ∧
      Both (fun f => requestCode f b (mul p b.nf) x.start x.count)
        (fun f => «request_features$fuel» f b (mul p b.nf) x.start x.count)
        ((), { b with frow := bits }) := by
  have initial : featuresWritten b p x 0 b.frow := by
    refine ⟨rfl, fun slot => ?_⟩
    simp [seen]
  obtain ⟨bits, written, ⟨k, run⟩, j, check⟩ := request_loop valid (by simp) initial
  refine ⟨bits, ⟨written.1, fun _ _ => feature_cell valid written⟩,
    ⟨k, fun f => run f⟩, j + requestEntryCost, fun f => ?_⟩
  rw [← Nat.add_assoc]
  simp only [«request_features$fuel», «$block_request_features_0$fuel»]
  exact check f

def rootSpan (r : Root) : Span := ⟨r.feat_at, r.feat_n⟩
def defaultSpan (m : Man) : Span := ⟨m.fs_at, m.fs_n⟩

theorem root_request (r : Root) (valid : FeatureSpan b p (rootSpan r)) :
    ∃ bits, requestedFeatures b p (rootSpan r) bits ∧
      Both (fun f => rootCode f b p r) (fun f => «request_root$fuel» f b p r)
        ((), { b with frow := bits, queue := b.queue.push p }) := by
  obtain ⟨bits, done, ⟨k, run⟩, j, check⟩ := feature_request valid
  refine ⟨bits, done, ⟨k, fun f => ?_⟩, j + 1, fun f => ?_⟩
  · simp only [rootSpan] at run
    simp only [rootCode, openx, run]
    rfl
  · simp only [rootSpan] at check
    rw [← Nat.add_assoc]
    simp only [«request_root$fuel», Bind.bind, Option.bind, check]
    rfl

theorem default_request (m : Man) (selected : Selected b p m)
    (valid : FeatureSpan b p (defaultSpan m)) :
    let current := man b (sw b.psel p)
    ∃ bits, requestedFeatures b p (defaultSpan m) bits ∧
      Both (fun f => requestCode f b (mul p b.nf) current.fs_at current.fs_n)
        (fun f => «request_features$fuel» f b (mul p b.nf) current.fs_at current.fs_n)
        ((), { b with frow := bits }) := by
  have read : man b (sw b.psel p) = m := manifest_read rfl selected
  dsimp only
  rw [read]
  exact feature_request valid

end

section


-- Both runs of dense assign increasing column numbers to exactly the
-- marked IDs. The other index and list survive each run.
def denseList (caps : Bool) (l : L) := if caps then l.clist else l.flist
def denseMap (caps : Bool) (l : L) := if caps then l.cmap else l.fmap

def denseView (caps : Bool) (l : L) :=
  if caps then { l with marks := #[], clist := #[], cmap := #[] }
  else { l with marks := #[], flist := #[], fmap := #[] }

def denseAdd (caps : Bool) (l : L) (id n : UInt64) :=
  let clear := (setb l.marks id false).2
  if caps then { l with marks := clear, cmap := (setw l.cmap id n).2, clist := l.clist.push id }
  else { l with marks := clear, fmap := (setw l.fmap id n).2, flist := l.flist.push id }

structure Numbered (b : L) (caps : Bool) (i n : UInt64) (l : L) : Prop where
  frame : denseView caps l = denseView caps b
  maskSize : l.marks.size = b.k.toNat
  mapSize : (denseMap caps l).size = b.k.toNat
  width : (denseList caps l).size = n.toNat
  order : (denseList caps l).toList = kept (sbool b.marks) 0 i.toNat
  inverse : ∀ (j : Nat) id, (denseList caps l)[j]? = some id → sw (denseMap caps l) id = j.toUInt64
  unused : ∀ d, ¬ (d < i ∧ sbool b.marks d = true) →
    sw (denseMap caps l) d = sw (denseMap caps b) d
  mask : ∀ d, sbool l.marks d = if d < i then false else sbool b.marks d

variable {b l : L} {i n : UInt64} {caps : Bool}

theorem numbered_member (ok : Numbered b caps i n l) {d : UInt64} :
    d ∈ (denseList caps l).toList ↔ d < i ∧ sbool b.marks d = true := by
  rw [ok.order, kept_member]

theorem numbered_size (ok : Numbered b caps i n l) : n.toNat ≤ i.toNat := by
  have bound := List.length_filter_le (sbool b.marks)
    ((List.range' 0 i.toNat).map Nat.toUInt64)
  rw [← ok.width, ← Array.length_toList, ok.order]
  simpa [kept] using bound

theorem numbered_start (empty : denseList caps b = #[]) (mask : b.marks.size = b.k.toNat)
    (space : (denseMap caps b).size = b.k.toNat) : Numbered b caps 0 0 b := by
  refine ⟨rfl, mask, space, by simp [empty], by simp [empty, kept], ?_, fun _ _ => rfl, ?_⟩
  · simp [empty]
  · simp

theorem mark_prefix (b : L) (i : UInt64) (lt : i < b.k) :
    kept (sbool b.marks) 0 (i + 1).toNat =
      kept (sbool b.marks) 0 i.toNat ++ (if sbool b.marks i then [i] else []) := by
  rw [successor lt]
  cases bit : sbool b.marks i <;> simp [kept, List.range'_1_concat, bit]

theorem numbered_skip (ok : Numbered b caps i n l) (lt : i < b.k)
    (skip : sbool l.marks i = false) : Numbered b caps (i + 1) n l := by
  have step := successor lt
  have no : sbool b.marks i = false := by simpa [ok.mask] using skip
  refine ⟨ok.frame, ok.maskSize, ok.mapSize, ok.width, ?_, ok.inverse, ?_, ?_⟩
  · rw [mark_prefix b i lt, no, ok.order]; simp
  · intro d prior
    exact ok.unused d fun marked =>
      prior ⟨UInt64.lt_iff_toNat_lt.mpr (by have : d.toNat < i.toNat := marked.1; omega), marked.2⟩
  · intro d
    rw [ok.mask]
    by_cases eq : d = i
    · subst d; simp [no]
    have ne : d.toNat ≠ i.toNat := mt UInt64.toNat_inj.mp eq
    simp only [UInt64.lt_iff_toNat_lt]
    split <;> split <;> first | rfl | omega

end

section


variable {b l : L} {i n : UInt64} {caps : Bool}

theorem numbered_add (ok : Numbered b caps i n l) (lt : i < b.k)
    (yes : sbool l.marks i = true) : Numbered b caps (i + 1) (inc n) (denseAdd caps l i n) := by
  have view : denseView caps (denseAdd caps l i n) = denseView caps l := by cases caps <;> rfl
  have ids : denseList caps (denseAdd caps l i n) = (denseList caps l).push i := by cases caps <;> rfl
  have maps : denseMap caps (denseAdd caps l i n) = (setw (denseMap caps l) i n).2 := by cases caps <;> rfl
  have mask : (denseAdd caps l i n).marks = (setb l.marks i false).2 := by cases caps <;> rfl
  have num : n < b.k := UInt64.lt_iff_toNat_lt.mpr (Nat.lt_of_le_of_lt (numbered_size ok) lt)
  have count : (inc n).toNat = n.toNat + 1 := successor num
  have old : sbool b.marks i = true := by simpa [ok.mask] using yes
  have step := successor lt
  have fit : i.toNat < (denseMap caps l).size := by rw [ok.mapSize]; exact lt
  refine ⟨view.trans ok.frame, by rw [mask, set_size, ok.maskSize], by rw [maps, setw_size, ok.mapSize],
    by rw [ids, Array.size_push, count, ok.width], ?_, ?_, ?_, ?_⟩
  · rw [ids, Array.toList_push, ok.order, mark_prefix b i lt, old]
    rfl
  · intro j id hit
    rw [ids, Array.getElem?_push] at hit
    rw [maps, setw_read _ _ _ _ fit]
    split at hit
    · rename_i h
      cases hit
      simp [h, ok.width]
    · have mem : id ∈ (denseList caps l).toList := by simpa using Array.mem_of_getElem? hit
      have before : id.toNat < i.toNat := ((numbered_member ok).mp mem).1
      have diff : i ≠ id := by intro eq; subst id; omega
      rw [ite_eq_right diff]
      exact ok.inverse j id hit
  · intro d prior
    have diff : i ≠ d := by
      intro eq
      subst d
      exact prior ⟨UInt64.lt_iff_toNat_lt.mpr (by omega), old⟩
    rw [maps, setw_read _ _ _ _ fit, ite_eq_right diff]
    exact ok.unused d fun marked =>
      prior ⟨UInt64.lt_iff_toNat_lt.mpr (by have : d.toNat < i.toNat := marked.1; omega), marked.2⟩
  · intro d
    rw [mask, set_read _ _ _ _ (by rw [ok.maskSize]; exact lt), ok.mask]
    simp only [UInt64.lt_iff_toNat_lt, step, ← UInt64.toNat_inj]
    split <;> split <;> first | rfl | omega | split <;> first | rfl | omega

end

section


def denseLoop : Nat → UInt64 → UInt64 → UInt64 → Bool → L → UInt64 × L
  | 0 => fun _ _ _ _ _ => default
  | f + 1 => openn1 (denseLoop f)

def denseCode (f : Nat) := openn (denseLoop f)

abbrev denseAddCost : Nat := 7
abbrev denseSkipCost : Nat := 5
abbrev denseEndCost : Nat := 2
abbrev denseEntryCost : Nat := 2

theorem dense_loop {b : L} {caps : Bool} {i n : UInt64} {l : L}
    (ok : Numbered b caps i n l) (le : i.toNat ≤ b.k.toNat) :
    ∃ count out, Numbered b caps b.k count out ∧
      Both (fun f => denseLoop f i b.k n caps l)
        (fun f => «$block_dense_1$fuel» f i b.k n caps l) (count, out) := by
  by_cases lt : i < b.k
  · have before : i.toNat < b.k.toNat := lt
    have step := successor lt
    cases yes : sbool l.marks i
    · obtain ⟨count, out, done, ⟨k, run⟩, j, check⟩ :=
        dense_loop (numbered_skip ok lt yes) (by omega)
      refine ⟨count, out, done, ⟨k + 1, fun f => ?_⟩, j + denseSkipCost, fun f => ?_⟩
      · rw [← Nat.add_assoc, denseLoop]
        simp only [openn1, decide_eq_true lt, yes]
        exact run f
      · rw [← Nat.add_assoc]
        simp only [«$block_dense_1$fuel», «$block_dense_2$fuel», «$block_dense_5$fuel»,
          «$block_dense_6$fuel», «$block_dense_10$fuel», decide_eq_true lt, yes]
        exact check f
    · obtain ⟨count, out, done, ⟨k, run⟩, j, check⟩ :=
        dense_loop (numbered_add ok lt yes) (by omega)
      refine ⟨count, out, done, ⟨k + 1, fun f => ?_⟩, j + denseAddCost, fun f => ?_⟩
      · rw [← Nat.add_assoc, denseLoop]
        cases caps <;> simp only [openn1, decide_eq_true lt, yes] <;> exact run f
      · rw [← Nat.add_assoc]
        cases caps
        · simp only [«$block_dense_1$fuel», «$block_dense_2$fuel», «$block_dense_4$fuel»,
            «$block_dense_8$fuel», «$block_dense_9$fuel», «$block_dense_6$fuel»,
            «$block_dense_10$fuel», decide_eq_true lt, yes]
          exact check f
        · simp only [«$block_dense_1$fuel», «$block_dense_2$fuel», «$block_dense_4$fuel»,
            «$block_dense_7$fuel», «$block_dense_9$fuel», «$block_dense_6$fuel»,
            «$block_dense_10$fuel», decide_eq_true lt, yes]
          exact check f
  · have eq := UInt64.toNat_inj.mp (Nat.le_antisymm le (Nat.le_of_not_lt lt))
    subst i
    refine ⟨n, l, ok, ⟨1, fun f => ?_⟩, denseEndCost, fun f => ?_⟩
    · rw [denseLoop]
      simp only [openn1, decide_eq_false lt]
      rfl
    · simp only [«$block_dense_1$fuel», «$block_dense_3$fuel», decide_eq_false lt]
      rfl
termination_by b.k.toNat - i.toNat
decreasing_by all_goals omega

theorem dense_indices (caps : Bool) (b : L) (empty : denseList caps b = #[])
    (mask : b.marks.size = b.k.toNat) (space : (denseMap caps b).size = b.k.toNat) :
    ∃ count out, Numbered b caps b.k count out ∧
      Both (fun f => denseCode f b caps) (fun f => «dense$fuel» f b caps) (count, out) := by
  obtain ⟨count, out, done, ⟨k, run⟩, j, check⟩ :=
    dense_loop (numbered_start empty mask space) (by simp)
  refine ⟨count, out, done, ⟨k, fun f => run f⟩, j + denseEntryCost, fun f => ?_⟩
  rw [← Nat.add_assoc]
  simp only [«dense$fuel», «$block_dense_0$fuel»]
  exact check f

end

section


variable {b l : L} {n : UInt64} {caps : Bool}

theorem numbered_target (ok : Numbered b caps b.k n l) {d : UInt64} (lt : d < b.k)
    (yes : sbool b.marks d = true) :
    sw (denseMap caps l) d < n ∧ sw (denseList caps l) (sw (denseMap caps l) d) = d := by
  obtain ⟨j, inside, eq⟩ := List.mem_iff_getElem.mp ((numbered_member ok).mpr ⟨lt, yes⟩)
  have hit : (denseList caps l)[j]? = some d :=
    Array.getElem?_eq_some_iff.mpr ⟨by simpa using inside, by simpa using eq⟩
  have small : j < n.toNat := by simpa [ok.width] using inside
  have exactIndex : j.toUInt64.toNat = j := Nat.mod_eq_of_lt (Nat.lt_trans small (UInt64.toNat_lt n))
  rw [ok.inverse j d hit, UInt64.lt_iff_toNat_lt, word_read, exactIndex, hit]
  exact ⟨small, rfl⟩

theorem numbered_inverse (ok : Numbered b caps b.k n l) (j : UInt64) (lt : j < n) :
    sw (denseMap caps l) (sw (denseList caps l) j) = j := by
  have inside : j.toNat < (denseList caps l).size := by rw [ok.width]; exact lt
  have hit : (denseList caps l)[j.toNat]? = some (sw (denseList caps l) j) := by
    rw [word_read, Array.getElem?_eq_getElem inside]
    rfl
  simpa using ok.inverse _ _ hit

theorem numbered_cleared (ok : Numbered b caps b.k n l) (d : UInt64) :
    sbool l.marks d = false := by
  by_cases lt : d < b.k
  · rw [ok.mask, ite_eq_left lt]
  · rw [bit_read, Array.getElem?_eq_none (by rw [ok.maskSize]; exact Nat.le_of_not_lt lt)]
    rfl

theorem numbered_caps (ok : Numbered b true b.k n l) : Scratch { l with nc := n } :=
  ⟨numbered_cleared (l := l) ok,
    by change l.marks.size ≤ _; rw [ok.maskSize]; exact Nat.le_of_lt (UInt64.toNat_lt b.k), ok.width⟩

theorem numbered_features (ok : Numbered b false b.k n l)
    (mask : b.marks.size = b.k.toNat) {x : Span} (packed : ValidSpan b x)
    (marked : ∀ d, member b x d → sbool b.marks d = true) {p : UInt64} (inside : p < b.np)
    (fits : b.np.toNat * n.toNat < UInt64.size) :
    FeatureSpan (initialized { l with nf := n } b.np) p x := by
  have ids : l.ids = b.ids := congrArg (a₁ := denseView false l) (a₂ := denseView false b) L.ids ok.frame
  have np : l.np = b.np := congrArg (a₁ := denseView false l) (a₂ := denseView false b) L.np ok.frame
  have targets : ∀ d, member b x d → d < b.k := fun d mem =>
    UInt64.lt_iff_toNat_lt.mpr (mask ▸ packed.targets d mem)
  refine ⟨⟨?_, ?_, ?_⟩, ?_, ?_, ?_, ?_, numbered_inverse ok⟩
  · change _ ≤ l.ids.size
    rw [ids]
    exact packed.extent
  · change l.ids.size ≤ _
    rw [ids]
    exact packed.limit
  · change ∀ d, seen l x x.count d → d.toNat < l.marks.size
    unfold seen
    rw [ids, ok.maskSize]
    exact targets
  · change p < l.np
    rwa [np]
  · change l.np.toNat * n.toNat < _
    rwa [np]
  · change (Array.replicate (b.np * n).toNat false).size = l.np.toNat * n.toNat
    rw [Array.size_replicate, UInt64.toNat_mul, np, Nat.mod_eq_of_lt fits]
  · intro d mem
    change seen l x x.count d at mem
    unfold seen at mem
    rw [ids] at mem
    exact numbered_target ok (targets d mem) (marked d mem)

end

section


-- The universe builder unions packed intervals into the existing
-- marks, including overlaps within and between successive calls.
def markRangeLoop : Nat → UInt64 → UInt64 → UInt64 → L → Unit × L
  | 0 => fun _ _ _ _ => default
  | f + 1 => openw1 (markRangeLoop f)

def rangeCode (f : Nat) := openw (markRangeLoop f)

abbrev rangeStepCost : Nat := 3
abbrev rangeEndCost : Nat := 2
abbrev rangeEntryCost : Nat := 2

variable {b : L} {x : Span} {bits : Array Bool} {i : UInt64} {P : UInt64 → Prop}

theorem range_next (valid : ValidSpan b x) (lt : i < x.count)
    (old : Represents b bits (fun d => P d ∨ seen b x i d)) :
    Represents b (write b x bits i true) (fun d => P d ∨ seen b x (i + 1) d) := by
  refine ⟨(set_size _ _ _).trans old.1, fun d => ?_⟩
  dsimp only
  rw [write, set_read _ _ _ _ (span_bit valid lt old.1), span_next valid lt]
  split
  · rename_i eq
    exact ⟨fun _ => Or.inr (Or.inr eq), fun _ => rfl⟩
  · rename_i ne
    simp only [old.2, ne, or_false]

theorem mark_range_loop {i : UInt64} {bits : Array Bool} (valid : ValidSpan b x) (le : i.toNat ≤ x.count.toNat)
    (old : Represents b bits (fun d => P d ∨ seen b x i d)) :
    ∃ out, Represents b out (fun d => P d ∨ member b x d) ∧
      Both (fun f => markRangeLoop f i x.count x.start { b with marks := bits })
        (fun f => «$block_mark_range_1$fuel» f i x.count x.start { b with marks := bits })
        ((), { b with marks := out }) := by
  by_cases lt : i < x.count
  · have before : i.toNat < x.count.toNat := lt
    have step := successor lt
    obtain ⟨out, done, ⟨k, run⟩, j, check⟩ :=
      mark_range_loop valid (i := i + 1) (by omega) (range_next valid lt old)
    refine ⟨out, done, ⟨k + 1, fun f => ?_⟩, j + rangeStepCost, fun f => ?_⟩
    · rw [← Nat.add_assoc, markRangeLoop]
      simp only [openw1, decide_eq_true lt]
      exact run f
    · rw [← Nat.add_assoc]
      simp only [«$block_mark_range_1$fuel», «$block_mark_range_2$fuel», «$block_mark_range_4$fuel»,
        decide_eq_true lt]
      exact check f
  · have eq := UInt64.toNat_inj.mp (Nat.le_antisymm le (Nat.le_of_not_lt lt))
    subst i
    refine ⟨bits, old, ⟨1, fun f => ?_⟩, rangeEndCost, fun f => ?_⟩
    · rw [markRangeLoop]
      simp only [openw1, decide_eq_false lt]
      rfl
    · simp only [«$block_mark_range_1$fuel», «$block_mark_range_3$fuel», decide_eq_false lt]
      rfl
termination_by x.count.toNat - i.toNat
decreasing_by omega

theorem range_union (valid : ValidSpan b x) (old : Represents b bits P) :
    ∃ out, Represents b out (fun d => P d ∨ member b x d) ∧
      Both (fun f => rangeCode f { b with marks := bits } x.start x.count)
        (fun f => «mark_range$fuel» f { b with marks := bits } x.start x.count)
        ((), { b with marks := out }) := by
  have start : Represents b bits (fun d => P d ∨ seen b x 0 d) :=
    ⟨old.1, fun d => by simp [seen, old.2]⟩
  obtain ⟨out, done, ⟨k, run⟩, j, check⟩ := mark_range_loop valid (by simp) start
  refine ⟨out, done, ⟨k, fun f => run f⟩, j + rangeEntryCost, fun f => ?_⟩
  rw [← Nat.add_assoc]
  simp only [«mark_range$fuel», «$block_mark_range_0$fuel»]
  exact check f

end

section


def rootMarks : Nat → UInt64 → UInt64 → L → Unit × L
  | 0 => fun _ _ _ => default
  | f + 1 => openM25 (rangeCode f) (rootMarks f) openM24

mutual
  def selectionMarks : Nat → UInt64 → UInt64 → Bool → L → Unit × L
    | 0 => fun _ _ _ _ => default
    | f + 1 => openM1 (rangeCode f) (depMarks f) (rootMarks f) openM24

  def depMarks : Nat → UInt64 → UInt64 → UInt64 → UInt64 → Man → Bool → L → Unit × L
    | 0 => fun _ _ _ _ _ _ _ => default
    | f + 1 => openM7 (rangeCode f) (depMarks f) (featMarks f)

  def featMarks : Nat → UInt64 → UInt64 → UInt64 → UInt64 → Man → Bool → L → Unit × L
    | 0 => fun _ _ _ _ _ _ _ => default
    | f + 1 => openM14 (rangeCode f) (featMarks f) (selectionMarks f)
end

def universeCode (f : Nat) := openM (selectionMarks f)

abbrev IdFamily := UInt64 → UInt64 → Prop

def gathered (R : IdFamily) (i d : UInt64) := ∃ j, j < i ∧ R j d

variable {b : L} {bits : Array Bool} {i n : UInt64} {P : UInt64 → Prop} {R : IdFamily}

theorem gathered_zero (old : Represents b bits P) (R : IdFamily) :
    Represents b bits (fun d => P d ∨ gathered R 0 d) :=
  ⟨old.1, fun d => by simp [gathered, old.2]⟩

theorem gathered_next (lt : i < n)
    (old : Represents b bits (fun d => (P d ∨ gathered R i d) ∨ R i d)) :
    Represents b bits (fun d => P d ∨ gathered R (i + 1) d) := by
  have step := successor lt
  refine ⟨old.1, fun d => ?_⟩
  rw [old.2]
  simp only [or_assoc]
  apply or_congr_right
  constructor
  · rintro (⟨j, before, hit⟩ | hit)
    · exact ⟨j, UInt64.lt_iff_toNat_lt.mpr (by have : j.toNat < i.toNat := before; omega), hit⟩
    · exact ⟨i, UInt64.lt_iff_toNat_lt.mpr (by omega), hit⟩
  · rintro ⟨j, before, hit⟩
    by_cases eq : j = i
    · exact Or.inr (eq ▸ hit)
    · have ne : j.toNat ≠ i.toNat := mt UInt64.toNat_inj.mp eq
      exact Or.inl ⟨j, UInt64.lt_iff_toNat_lt.mpr (by have : j.toNat < (i + 1).toNat := before; omega), hit⟩

def rootInterval (b : L) (i : UInt64) := rootSpan (root b (add b.root_at i))

def rootIds (b : L) : IdFamily := fun i => member b (rootInterval b i)

end

section


abbrev rootMarkCost : Nat := 3
abbrev rootRangeOffset : Nat := 1

theorem root_marks {b : L} {P : UInt64 → Prop} {bits : Array Bool} {i : UInt64}
    (valid : ∀ j, j < b.root_n → ValidSpan b (rootInterval b j)) (le : i.toNat ≤ b.root_n.toNat)
    (old : Represents b bits (fun d => P d ∨ gathered (rootIds b) i d)) :
    ∃ out, Represents b out (fun d => P d ∨ gathered (rootIds b) b.root_n d) ∧
      Both (fun f => rootMarks f i b.root_n { b with marks := bits })
        (fun f => «$block_mark_universe_25$fuel» f i b.root_n { b with marks := bits })
        ((), { b with marks := out }) := by
  by_cases lt : i < b.root_n
  · have before : i.toNat < b.root_n.toNat := lt
    have step := successor lt
    obtain ⟨mid, marked, ran⟩ := range_union (valid i lt) old
    obtain ⟨out, done, rest⟩ :=
      root_marks valid (P := P) (i := i + 1) (by omega) (gathered_next (R := rootIds b) lt marked)
    obtain ⟨a, ar, ac⟩ := ran.bound
    obtain ⟨c, cr, cc⟩ := rest.bound
    let k := a + c
    let z := { b with marks := bits }
    let r := root z (add b.root_at i)
    refine ⟨out, done, ⟨k + 1, fun f => ?_⟩, k + rootMarkCost, fun f => ?_⟩
    · have run := ar (f + k) (by unfold k; omega)
      change rangeCode (f + k) z r.feat_at r.feat_n = _ at run
      simp only [z, r] at run
      rw [← Nat.add_assoc, rootMarks]
      simp only [openM25, decide_eq_true lt, run]
      exact cr (f + k) (by unfold k; omega)
    · have check := ac (f + k + rootRangeOffset) (by unfold k; omega)
      change «mark_range$fuel» (m := Option) (f + k + rootRangeOffset) z r.feat_at r.feat_n = _ at check
      simp only [z, r, rootRangeOffset] at check
      rw [← Nat.add_assoc]
      simp only [«$block_mark_universe_25$fuel», «$block_mark_universe_26$fuel»,
        «$block_mark_universe_28$fuel», decide_eq_true lt, Bind.bind, Option.bind, check]
      exact cc (f + k) (by unfold k; omega)
  · have eq := UInt64.toNat_inj.mp (Nat.le_antisymm le (Nat.le_of_not_lt lt))
    subst i
    refine ⟨bits, old, ⟨1, fun f => ?_⟩, rootMarkCost, fun f => ?_⟩
    · rw [rootMarks]
      simp only [openM25, decide_eq_false lt]
      rfl
    · simp only [«$block_mark_universe_25$fuel», «$block_mark_universe_27$fuel»,
        «$block_mark_universe_24$fuel», decide_eq_false lt]
      rfl
termination_by b.root_n.toNat - i.toNat
decreasing_by omega

end

section


def featInterval (caps : Bool) (f : Feat) : Span :=
  if caps then ⟨f.eff_at, f.eff_n⟩ else ⟨f.sub_at, f.sub_n⟩

def featureIds (b : L) (caps : Bool) (m : Man) : IdFamily := fun j d =>
  let f := feat b (add m.feat_at j)
  (caps = false ∧ f.name = d) ∨ member b (featInterval caps f) d

def depInterval (caps : Bool) (d : Dep) : Span :=
  if caps then budgetSpan d else ⟨d.feat_at, d.feat_n⟩

def dependencyIds (b : L) (caps : Bool) (m : Man) : IdFamily := fun j =>
  member b (depInterval caps (dep b (add m.dep_at j)))

def manifestInterval (caps : Bool) (m : Man) :=
  if caps then ceilingSpan m else defaultSpan m

def manifestIds (b : L) (caps : Bool) : IdFamily := fun i d =>
  let m := man b (add b.sel_at i)
  member b (manifestInterval caps m) d ∨ gathered (dependencyIds b caps m) m.dep_n d ∨
    gathered (featureIds b caps m) m.feat_n d

structure MarkInputs (b : L) (caps : Bool) (m : Man) : Prop where
  own : ValidSpan b (manifestInterval caps m)
  dependencies : ∀ j, j < m.dep_n → ValidSpan b (depInterval caps (dep b (add m.dep_at j)))
  features : ∀ j, j < m.feat_n →
    let f := feat b (add m.feat_at j)
    ValidSpan b (featInterval caps f) ∧ (caps = false → f.name.toNat < b.marks.size)

def withFeature (caps : Bool) (bits : Array Bool) (f : Feat) :=
  if caps then bits else (setb bits f.name true).2

variable {b : L} {bits : Array Bool} {P : UInt64 → Prop} {caps : Bool} {m : Man} {j : UInt64}

theorem with_feature (f : Feat) (fits : caps = false → f.name.toNat < b.marks.size)
    (old : Represents b bits P) :
    Represents b (withFeature caps bits f) (fun d => P d ∨ (caps = false ∧ f.name = d)) := by
  cases caps
  · refine ⟨(set_size _ _ _).trans old.1, fun d => ?_⟩
    have inside : f.name.toNat < bits.size := by rw [old.1]; exact fits rfl
    simp only [withFeature, Bool.false_eq_true, ↓reduceIte, set_read _ _ _ _ inside, true_and]
    split
    · rename_i eq
      simp [eq]
    · rename_i ne
      simp [ne, old.2]
  · simpa [withFeature] using old

theorem feature_union (valid : MarkInputs b caps m) (lt : j < m.feat_n)
    (old : Represents b bits P) :
    let f := feat b (add m.feat_at j)
    let x := featInterval caps f
    let l := { b with marks := withFeature caps bits f }
    ∃ out, Represents b out (fun d => P d ∨ featureIds b caps m j d) ∧
      Both (fun k => rangeCode k l x.start x.count) (fun k => «mark_range$fuel» k l x.start x.count)
        ((), { b with marks := out }) := by
  obtain ⟨span, name⟩ := valid.features j lt
  obtain ⟨out, after, run⟩ := range_union span (with_feature _ name old)
  refine ⟨out, ⟨after.1, fun d => ?_⟩, run⟩
  simpa only [featureIds, or_assoc] using after.2 d

theorem feat_marks_read (b : L) (bits : Array Bool) (i : UInt64) :
    feat { b with marks := bits } i = feat b i := rfl

end

section


def markResult (b : L) (Q : UInt64 → Prop) (run : Nat → Unit × L) (check : Nat → Option (Unit × L)) :=
  ∃ out, Represents b out Q ∧ Both run check ((), { b with marks := out })

def selectionResult (b : L) (Q : UInt64 → Prop) (caps : Bool) (i : UInt64) (bits : Array Bool) :=
  markResult b Q (fun f => selectionMarks f i b.sel_n caps { b with marks := bits })
    (fun f => «$block_mark_universe_1$fuel» f i b.sel_n caps { b with marks := bits })

def featureResult (b : L) (Q : UInt64 → Prop) (caps : Bool) (m : Man) (i j : UInt64)
    (bits : Array Bool) :=
  markResult b Q (fun f => featMarks f i b.sel_n j m.feat_n m caps { b with marks := bits })
    (fun f => «$block_mark_universe_14$fuel» f i b.sel_n j m.feat_n m caps { b with marks := bits })

abbrev featureMarkCost : Nat := 5
abbrev featureRangeOffset : Nat := 2
abbrev featureEndCost : Nat := 3

variable {b : L} {caps : Bool} {i : UInt64} {m : Man} {P Q : UInt64 → Prop}

theorem feature_marks {bits : Array Bool} {j : UInt64}
    (valid : MarkInputs b caps m) (le : j.toNat ≤ m.feat_n.toNat)
    (old : Represents b bits (fun d => P d ∨ gathered (featureIds b caps m) j d))
    (next : ∀ z, Represents b z (fun d => P d ∨ gathered (featureIds b caps m) m.feat_n d) →
      selectionResult b Q caps (i + 1) z) :
    featureResult b Q caps m i j bits := by
  by_cases lt : j < m.feat_n
  · have before : j.toNat < m.feat_n.toNat := lt
    have step := successor lt
    obtain ⟨mid, marked, ran⟩ := feature_union valid lt old
    obtain ⟨out, done, rest⟩ :=
      feature_marks valid (j := j + 1) (by omega) (gathered_next lt marked) next
    obtain ⟨a, ar, ac⟩ := ran.bound
    obtain ⟨c, cr, cc⟩ := rest.bound
    let k := a + c
    refine ⟨out, done, ⟨k + 1, fun f => ?_⟩, k + featureMarkCost, fun f => ?_⟩
    · have run := ar (f + k) (by unfold k; omega)
      rw [← Nat.add_assoc, featMarks]
      cases caps <;> simp only [withFeature, featInterval, Bool.false_eq_true, ↓reduceIte] at run <;>
        simp only [openM14, decide_eq_true lt, feat_marks_read, run] <;>
        exact cr (f + k) (by unfold k; omega)
    · have check := ac (f + k + featureRangeOffset) (by unfold k; omega)
      rw [← Nat.add_assoc]
      cases caps
      · simp only [withFeature, featInterval, Bool.false_eq_true, ↓reduceIte, featureRangeOffset] at check
        simp only [«$block_mark_universe_14$fuel», «$block_mark_universe_15$fuel»,
          «$block_mark_universe_18$fuel», «$block_mark_universe_19$fuel», «$block_mark_universe_20$fuel»,
          decide_eq_true lt, Bind.bind, Option.bind, feat_marks_read, check]
        exact cc (f + k) (by unfold k; omega)
      · simp only [withFeature, featInterval, ↓reduceIte, featureRangeOffset] at check
        simp only [«$block_mark_universe_14$fuel», «$block_mark_universe_15$fuel»,
          «$block_mark_universe_17$fuel», «$block_mark_universe_19$fuel», «$block_mark_universe_20$fuel»,
          decide_eq_true lt, Bind.bind, Option.bind, feat_marks_read, check]
        exact cc (f + k) (by unfold k; omega)
  · have eq := UInt64.toNat_inj.mp (Nat.le_antisymm le (Nat.le_of_not_lt lt))
    subst j
    obtain ⟨out, done, ⟨k, run⟩, h, check⟩ := next bits old
    refine ⟨out, done, ⟨k + 1, fun f => ?_⟩, h + featureEndCost, fun f => ?_⟩
    · rw [← Nat.add_assoc, featMarks]
      simp only [openM14, decide_eq_false lt]
      exact run f
    · rw [← Nat.add_assoc]
      simp only [«$block_mark_universe_14$fuel», «$block_mark_universe_16$fuel»,
        «$block_mark_universe_21$fuel», decide_eq_false lt]
      exact check f
termination_by m.feat_n.toNat - j.toNat
decreasing_by omega

end

section


theorem dep_marks_read (b : L) (bits : Array Bool) (i : UInt64) :
    dep { b with marks := bits } i = dep b i := rfl

def depResult (b : L) (Q : UInt64 → Prop) (caps : Bool) (m : Man) (i j : UInt64)
    (bits : Array Bool) :=
  markResult b Q (fun f => depMarks f i j m.dep_n b.sel_n m caps { b with marks := bits })
    (fun f => «$block_mark_universe_7$fuel» f i j m.dep_n b.sel_n m caps { b with marks := bits })

abbrev depMarkCost : Nat := 5
abbrev depRangeOffset : Nat := 2
abbrev depEndCost : Nat := 2

variable {b : L} {caps : Bool} {i : UInt64} {m : Man} {P Q : UInt64 → Prop}

theorem dependency_marks {bits : Array Bool} {j : UInt64}
    (valid : MarkInputs b caps m) (le : j.toNat ≤ m.dep_n.toNat)
    (old : Represents b bits (fun d => P d ∨ gathered (dependencyIds b caps m) j d))
    (next : ∀ z, Represents b z (fun d => P d ∨ gathered (dependencyIds b caps m) m.dep_n d) →
      featureResult b Q caps m i 0 z) :
    depResult b Q caps m i j bits := by
  by_cases lt : j < m.dep_n
  · have before : j.toNat < m.dep_n.toNat := lt
    have step := successor lt
    obtain ⟨mid, marked, ran⟩ := range_union (valid.dependencies j lt) old
    obtain ⟨out, done, rest⟩ :=
      dependency_marks valid (j := j + 1) (by omega) (gathered_next (R := dependencyIds b caps m) lt marked) next
    obtain ⟨a, ar, ac⟩ := ran.bound
    obtain ⟨c, cr, cc⟩ := rest.bound
    let k := a + c
    refine ⟨out, done, ⟨k + 1, fun f => ?_⟩, k + depMarkCost, fun f => ?_⟩
    · have run := ar (f + k) (by unfold k; omega)
      rw [← Nat.add_assoc, depMarks]
      cases caps <;> simp only [depInterval, budgetSpan, Bool.false_eq_true, ↓reduceIte] at run <;>
        simp only [openM7, decide_eq_true lt, dep_marks_read, run] <;>
        exact cr (f + k) (by unfold k; omega)
    · have check := ac (f + k + depRangeOffset) (by unfold k; omega)
      rw [← Nat.add_assoc]
      cases caps
      · simp only [depInterval, Bool.false_eq_true, ↓reduceIte, depRangeOffset] at check
        simp only [«$block_mark_universe_7$fuel», «$block_mark_universe_8$fuel»,
          «$block_mark_universe_11$fuel», «$block_mark_universe_12$fuel», «$block_mark_universe_13$fuel»,
          decide_eq_true lt, Bind.bind, Option.bind, dep_marks_read, check]
        exact cc (f + k) (by unfold k; omega)
      · simp only [depInterval, budgetSpan, ↓reduceIte, depRangeOffset] at check
        simp only [«$block_mark_universe_7$fuel», «$block_mark_universe_8$fuel»,
          «$block_mark_universe_10$fuel», «$block_mark_universe_12$fuel», «$block_mark_universe_13$fuel»,
          decide_eq_true lt, Bind.bind, Option.bind, dep_marks_read, check]
        exact cc (f + k) (by unfold k; omega)
  · have eq := UInt64.toNat_inj.mp (Nat.le_antisymm le (Nat.le_of_not_lt lt))
    subst j
    obtain ⟨out, done, ⟨k, run⟩, h, check⟩ := next bits old
    refine ⟨out, done, ⟨k + 1, fun f => ?_⟩, h + depEndCost, fun f => ?_⟩
    · rw [← Nat.add_assoc, depMarks]
      simp only [openM7, decide_eq_false lt]
      exact run f
    · rw [← Nat.add_assoc]
      simp only [«$block_mark_universe_7$fuel», «$block_mark_universe_9$fuel»,
        decide_eq_false lt]
      exact check f
termination_by m.dep_n.toNat - j.toNat
decreasing_by omega

end

section


theorem man_marks_read (b : L) (bits : Array Bool) (i : UInt64) :
    man { b with marks := bits } i = man b i := rfl

abbrev manifestMarkCost : Nat := 4
abbrev manifestRangeOffset : Nat := 1

variable {b : L} {caps : Bool} {i : UInt64} {bits : Array Bool} {P Q : UInt64 → Prop}

theorem manifest_marks (lt : i < b.sel_n)
    (valid : MarkInputs b caps (man b (add b.sel_at i))) (old : Represents b bits P)
    (next : ∀ z, Represents b z (fun d => P d ∨ manifestIds b caps i d) →
      selectionResult b Q caps (i + 1) z) :
    selectionResult b Q caps i bits := by
  let m := man b (add b.sel_at i)
  obtain ⟨mid, marked, ran⟩ := range_union valid.own old
  have cont : depResult b Q caps m i 0 mid := by
    apply dependency_marks valid (by simp) (gathered_zero marked _)
    intro z depDone
    apply feature_marks valid (by simp) (gathered_zero depDone _)
    intro w featDone
    apply next w
    exact ⟨featDone.1, fun d => by simpa only [manifestIds, or_assoc] using featDone.2 d⟩
  obtain ⟨out, done, rest⟩ := cont
  obtain ⟨a, ar, ac⟩ := ran.bound
  obtain ⟨c, cr, cc⟩ := rest.bound
  let k := a + c
  refine ⟨out, done, ⟨k + 1, fun f => ?_⟩, k + manifestMarkCost, fun f => ?_⟩
  · have run := ar (f + k) (by unfold k; omega)
    rw [← Nat.add_assoc, selectionMarks]
    cases caps <;> simp only [manifestInterval, ceilingSpan, defaultSpan, Bool.false_eq_true, ↓reduceIte] at run <;>
      simp only [openM1, decide_eq_true lt, man_marks_read, run] <;>
      exact cr (f + k) (by unfold k; omega)
  · have check := ac (f + k + manifestRangeOffset) (by unfold k; omega)
    rw [← Nat.add_assoc]
    cases caps
    · simp only [manifestInterval, defaultSpan, Bool.false_eq_true, ↓reduceIte, manifestRangeOffset] at check
      simp only [«$block_mark_universe_1$fuel», «$block_mark_universe_2$fuel»,
        «$block_mark_universe_5$fuel», «$block_mark_universe_6$fuel»,
        decide_eq_true lt, Bind.bind, Option.bind, man_marks_read, check]
      exact cc (f + k) (by unfold k; omega)
    · simp only [manifestInterval, ceilingSpan, ↓reduceIte, manifestRangeOffset] at check
      simp only [«$block_mark_universe_1$fuel», «$block_mark_universe_2$fuel»,
        «$block_mark_universe_4$fuel», «$block_mark_universe_6$fuel»,
        decide_eq_true lt, Bind.bind, Option.bind, man_marks_read, check]
      exact cc (f + k) (by unfold k; omega)

end

section


structure UniverseInputs (b : L) (caps : Bool) : Prop where
  manifests : ∀ i, i < b.sel_n → MarkInputs b caps (man b (add b.sel_at i))
  roots : caps = false → ∀ i, i < b.root_n → ValidSpan b (rootInterval b i)

def universeIds (b : L) (caps : Bool) (d : UInt64) :=
  gathered (manifestIds b caps) b.sel_n d ∨ (caps = false ∧ gathered (rootIds b) b.root_n d)

abbrev selectionRootCost : Nat := 3
abbrev selectionDoneCost : Nat := 4
abbrev universeEntryCost : Nat := 2

variable {b : L} {caps : Bool}

theorem selection_end (valid : UniverseInputs b caps) {bits : Array Bool}
    (old : Represents b bits (gathered (manifestIds b caps) b.sel_n)) :
    selectionResult b (universeIds b caps) caps b.sel_n bits := by
  have done : ¬ b.sel_n < b.sel_n := by simp
  cases caps
  · obtain ⟨out, marked, ⟨k, run⟩, h, check⟩ :=
      root_marks (valid.roots rfl) (by simp) (gathered_zero old _)
    refine ⟨out, ⟨marked.1, fun d => by simpa [universeIds] using marked.2 d⟩,
      ⟨k + 1, fun f => ?_⟩, h + selectionRootCost, fun f => ?_⟩
    · rw [← Nat.add_assoc, selectionMarks]
      simp only [openM1, decide_eq_false done]
      exact run f
    · rw [← Nat.add_assoc]
      simp only [«$block_mark_universe_1$fuel», «$block_mark_universe_3$fuel»,
        «$block_mark_universe_22$fuel», decide_eq_false done]
      exact check f
  · refine ⟨bits, ⟨old.1, fun d => by simpa [universeIds] using old.2 d⟩,
      ⟨1, fun f => ?_⟩, selectionDoneCost, fun f => ?_⟩
    · rw [selectionMarks]
      simp only [openM1, decide_eq_false done]
      rfl
    · simp only [«$block_mark_universe_1$fuel», «$block_mark_universe_3$fuel»,
        «$block_mark_universe_23$fuel», «$block_mark_universe_24$fuel», decide_eq_false done]
      rfl

theorem selection_marks (valid : UniverseInputs b caps) {i : UInt64} {bits : Array Bool}
    (le : i.toNat ≤ b.sel_n.toNat)
    (old : Represents b bits (gathered (manifestIds b caps) i)) :
    selectionResult b (universeIds b caps) caps i bits := by
  by_cases lt : i < b.sel_n
  · have before : i.toNat < b.sel_n.toNat := lt
    have step := successor lt
    apply manifest_marks lt (valid.manifests i lt) old
    intro z now
    have inc : Represents b z (fun d => (False ∨ gathered (manifestIds b caps) i d) ∨ manifestIds b caps i d) :=
      ⟨now.1, fun d => by simpa using now.2 d⟩
    have next := gathered_next lt inc
    exact selection_marks valid (i := i + 1) (bits := z) (by omega)
      ⟨next.1, fun d => by simpa using next.2 d⟩
  · have eq := UInt64.toNat_inj.mp (Nat.le_antisymm le (Nat.le_of_not_lt lt))
    subst i
    exact selection_end valid old
termination_by b.sel_n.toNat - i.toNat
decreasing_by omega

theorem universe_marks (valid : UniverseInputs b caps) (clean : ∀ d, sbool b.marks d = false) :
    ∃ bits, Represents b bits (universeIds b caps) ∧
      Both (fun f => universeCode f b caps) (fun f => «mark_universe$fuel» f b caps)
        ((), { b with marks := bits }) := by
  have start : Represents b b.marks (gathered (manifestIds b caps) 0) :=
    ⟨rfl, fun d => by simp [gathered, clean]⟩
  obtain ⟨bits, marked, ⟨k, run⟩, h, check⟩ := selection_marks valid (by simp) start
  refine ⟨bits, marked, ⟨k, fun f => run f⟩, h + universeEntryCost, fun f => ?_⟩
  rw [← Nat.add_assoc]
  simp only [«mark_universe$fuel», «$block_mark_universe_0$fuel»]
  exact check f

end

section


def capped (b l : L) (n : UInt64) := { b with nc := n, cmap := l.cmap, clist := l.clist }

variable {b l : L} {n : UInt64}

theorem capped_state {bits : Array Bool} (ok : Numbered { b with marks := bits } true b.k n l)
    (size : b.marks.size = b.k.toNat) (clean : ∀ d, sbool b.marks d = false) :
    { l with nc := n } = capped b l n := by
  have same : l.marks = b.marks := by
    apply Array.ext (ok.maskSize.trans size.symm)
    intro k kl kb
    have index : k.toUInt64.toNat = k :=
      Nat.mod_eq_of_lt (Nat.lt_trans (Nat.lt_of_lt_of_eq kb size) (UInt64.toNat_lt b.k))
    have pre := clean k.toUInt64
    have post := numbered_cleared ok k.toUInt64
    rw [bit_read, index, Array.getElem?_eq_getElem kb] at pre
    rw [bit_read, index, Array.getElem?_eq_getElem kl] at post
    exact post.trans pre.symm
  have frame := congrArg (fun z => { z with nc := n, marks := l.marks, cmap := l.cmap, clist := l.clist }) ok.frame
  exact frame.trans (congrArg (fun mask => { capped b l n with marks := mask }) same)

theorem capped_span {x : Span} (valid : ValidSpan b x) (l : L) (n : UInt64) :
    ValidSpan (capped b l n) x := ⟨valid.extent, valid.limit, valid.targets⟩

theorem capped_inputs (valid : UniverseInputs b false) (l : L) (n : UInt64) :
    UniverseInputs (capped b l n) false := by
  refine ⟨fun i lt => ?_, fun off i lt => capped_span (valid.roots off i lt) l n⟩
  have h := valid.manifests i lt
  exact ⟨capped_span h.own l n, fun j lj => capped_span (h.dependencies j lj) l n,
    fun j lj => ⟨capped_span (h.features j lj).1 l n, (h.features j lj).2⟩⟩

end

section


def prepareCode (f : Nat) := openZ (universeCode f) (denseCode f) (runInitialize f)

def denseFields (b l : L) : L :=
  { b with
    clist := l.clist, cmap := l.cmap, flist := l.flist
    fmap := l.fmap, marks := l.marks, k := l.k }

theorem dense_loop_fields (caps : Bool) (b : L) (i n k : UInt64) (f : Nat)
    (fuel : k.toNat - i.toNat < f) :
    let out := (denseLoop f i k n caps b).2
    denseFields b out = out := by
  induction f generalizing b i n with
  | zero => omega
  | succ f ih =>
    rw [denseLoop]
    by_cases lt : i < k
    · have before : i.toNat < k.toNat := lt
      have next : k.toNat - (i + 1).toNat < f := by rw [successor lt]; omega
      cases yes : sbool b.marks i
      · simp only [openn1, decide_eq_true lt, yes]
        exact ih b (i + 1) n next
      · cases caps <;> simp only [openn1, decide_eq_true lt, yes]
        · exact ih (denseAdd false b i n) (i + 1) (inc n) next
        · exact ih (denseAdd true b i n) (i + 1) (inc n) next
    · simp only [openn1, decide_eq_false lt]
      rfl

theorem dense_fields {b l : L} {caps : Bool} {n : UInt64}
    (run : Both (fun f => denseCode f b caps) (fun f => «dense$fuel» f b caps) (n, l)) :
    denseFields b l = l := by
  obtain ⟨j, code⟩ := run.code
  let f := b.k.toNat + 1 + j
  have eq : denseLoop f 0 b.k 0 caps b = (n, l) := code (b.k.toNat + 1)
  have h := dense_loop_fields caps b 0 0 b.k f (by unfold f; omega)
  rw [eq] at h
  exact h

def initializedFields (b out : L) : L :=
  { b with
    ea := out.ea, eb := out.eb, frow := out.frow, hasn := out.hasn
    nfirst := out.nfirst, nrow := out.nrow, queue := out.queue, queued := out.queued
    reach := out.reach, rrow := out.rrow, nc := out.nc, nf := out.nf }

theorem prepare_step (mark : L → Bool → Unit × L) (denseFn : L → Bool → UInt64 × L)
    (initFn : L → UInt64 → Unit × L) (b : L) :
    openZ mark denseFn initFn b b.np =
      let x := (mark b true).2
      let c := denseFn x true
      let y := (mark { denseFields x c.2 with nc := c.1 } false).2
      let l := denseFn y false
      let base := { denseFields y l.2 with nf := l.1 }
      ((), initializedFields base (initFn base b.np).2) := by
  rfl

theorem prepare_check {m : Type → Type} [Monad m] [VesperDiverge m] (f : Nat) (b : L) :
    «initialize_universes$fuel» (m := m) (f + 1) b b.np = (do
      let x ← «mark_universe$fuel» f b true
      let c ← «dense$fuel» f x.2 true
      let y ← «mark_universe$fuel» f { denseFields x.2 c.2 with nc := c.1 } false
      let l ← «dense$fuel» f y.2 false
      let base := { denseFields y.2 l.2 with nf := l.1 }
      let out ← «initialize_rows$fuel» f base b.np
      pure ((), initializedFields base out.2)) := by
  rfl


theorem prepare_both (b x c y l : L) (nc nf : UInt64)
    (a : Both (fun f => universeCode f b true) (fun f => «mark_universe$fuel» f b true) ((), x))
    (d : Both (fun f => denseCode f x true) (fun f => «dense$fuel» f x true) (nc, c))
    (e : Both (fun f => universeCode f { c with nc := nc } false)
      (fun f => «mark_universe$fuel» f { c with nc := nc } false) ((), y))
    (g : Both (fun f => denseCode f y false) (fun f => «dense$fuel» f y false) (nf, l)) :
    Both (fun f => prepareCode f b b.np) (fun f => «initialize_universes$fuel» f b b.np)
      ((), initialized { l with nf := nf } b.np) := by
  obtain ⟨i, ri, ci⟩ := a.bound
  obtain ⟨j, rj, cj⟩ := d.bound
  obtain ⟨m, rm, cm⟩ := e.bound
  obtain ⟨n, rn, cn⟩ := g.bound
  obtain ⟨p, rp, cp⟩ := (initialize_rows { l with nf := nf } b.np).bound
  let k := i + j + m + n + p
  refine ⟨⟨k, fun f => ?_⟩, k + 1, fun f => ?_⟩
  · specialize ri (f + k) (by unfold k; omega)
    specialize rj (f + k) (by unfold k; omega)
    specialize rm (f + k) (by unfold k; omega)
    specialize rn (f + k) (by unfold k; omega)
    specialize rp (f + k) (by unfold k; omega)
    simp only [prepareCode, prepare_step, ri, rj, dense_fields d, rm, rn, dense_fields g, rp]
    rfl
  · specialize ci (f + k) (by unfold k; omega)
    specialize cj (f + k) (by unfold k; omega)
    specialize cm (f + k) (by unfold k; omega)
    specialize cn (f + k) (by unfold k; omega)
    specialize cp (f + k) (by unfold k; omega)
    rw [← Nat.add_assoc]
    simp only [prepare_check, ci, cj, cm, cn, cp, dense_fields d, dense_fields g, Bind.bind, Option.bind]
    rfl

end

section


structure FreshIndices (b : L) : Prop where
  clean : ∀ d, sbool b.marks d = false
  mask : b.marks.size = b.k.toNat
  caps : b.cmap.size = b.k.toNat
  features : b.fmap.size = b.k.toNat
  noCaps : b.clist = #[]
  noFeatures : b.flist = #[]

structure Prepared (b l : L) (nf : UInt64) where
  capBits : Array Bool
  featBits : Array Bool
  c : L
  nc : UInt64
  capIds : Represents b capBits (universeIds b true)
  caps : Numbered { b with marks := capBits } true b.k nc c
  featIds : Represents b featBits (universeIds b false)
  features : Numbered { capped b c nc with marks := featBits } false b.k nf l

variable {b l : L} {nf : UInt64}

theorem prepare_indices (fresh : FreshIndices b)
    (caps : UniverseInputs b true) (features : UniverseInputs b false) :
    ∃ l nf, Nonempty (Prepared b l nf) ∧
      Both (fun f => prepareCode f b b.np) (fun f => «initialize_universes$fuel» f b b.np)
        ((), initialized { l with nf := nf } b.np) := by
  obtain ⟨capBits, capIds, a⟩ := universe_marks caps fresh.clean
  obtain ⟨nc, c, numbered, d⟩ := dense_indices true { b with marks := capBits }
    fresh.noCaps (capIds.1.trans fresh.mask) fresh.caps
  have state := capped_state (b := b) numbered fresh.mask fresh.clean
  obtain ⟨featBits, featIds, e⟩ := universe_marks (capped_inputs features c nc) fresh.clean
  obtain ⟨nf, l, numberedF, g⟩ := dense_indices false { capped b c nc with marks := featBits }
    fresh.noFeatures (featIds.1.trans fresh.mask) fresh.features
  refine ⟨l, nf, ⟨⟨capBits, featBits, c, nc, capIds, numbered, featIds, numberedF⟩⟩, ?_⟩
  apply prepare_both b _ c _ l nc nf a d _ g
  rw [state]
  exact e

theorem prepared_span (h : Prepared b l nf) (size : b.marks.size = b.k.toNat)
    {x : Span} (valid : ValidSpan b x) (marked : ∀ d, member b x d → universeIds b false d)
    {p : UInt64} (inside : p < b.np) (fits : b.np.toNat * nf.toNat < UInt64.size) :
    FeatureSpan (initialized { l with nf := nf } b.np) p x := by
  let start := { capped b h.c h.nc with marks := h.featBits }
  have packed : ValidSpan start x := by
    refine ⟨valid.extent, valid.limit, fun d mem => ?_⟩
    change d.toNat < h.featBits.size
    rw [h.featIds.1]
    exact valid.targets d mem
  exact numbered_features h.features (h.featIds.1.trans size) packed
    (fun d mem => (h.featIds.2 d).mpr (marked d mem)) inside fits

theorem prepared_root (h : Prepared b l nf) (size : b.marks.size = b.k.toNat)
    (valid : UniverseInputs b false) {i : UInt64} (lt : i < b.root_n)
    {p : UInt64} (inside : p < b.np) (fits : b.np.toNat * nf.toNat < UInt64.size) :
    FeatureSpan (initialized { l with nf := nf } b.np) p (rootInterval b i) :=
  prepared_span h size (valid.roots rfl i lt)
    (fun _ mem => Or.inr ⟨rfl, i, lt, mem⟩) inside fits

theorem prepared_default (h : Prepared b l nf) (size : b.marks.size = b.k.toNat)
    (valid : UniverseInputs b false) {i : UInt64} (lt : i < b.sel_n)
    {p : UInt64} (inside : p < b.np) (fits : b.np.toNat * nf.toNat < UInt64.size) :
    FeatureSpan (initialized { l with nf := nf } b.np) p (defaultSpan (man b (add b.sel_at i))) :=
  prepared_span h size (valid.manifests i lt).own
    (fun _ mem => Or.inl ⟨i, lt, Or.inl mem⟩) inside fits

end

section


variable {b l : L} {nf : UInt64}

theorem prepared_columns (h : Prepared b l nf) (d : UInt64) :
    (d ∈ l.clist.toList ↔ d < b.k ∧ universeIds b true d) ∧
    (d ∈ l.flist.toList ↔ d < b.k ∧ universeIds b false d) := by
  have frame := congrArg L.clist h.features.frame
  change l.clist = h.c.clist at frame
  rw [frame]
  constructor
  · exact (numbered_member h.caps).trans (and_congr_right fun _ => h.capIds.2 d)
  · exact (numbered_member h.features).trans (and_congr_right fun _ => h.featIds.2 d)

theorem prepared_scratch (h : Prepared b l nf) :
    Scratch (initialized { l with nf := nf } b.np) := by
  have cols := congrArg L.clist h.features.frame
  have count := congrArg L.nc h.features.frame
  change l.clist = h.c.clist at cols
  change l.nc = h.nc at count
  refine ⟨numbered_cleared (l := l) h.features, ?_, ?_⟩
  · change l.marks.size ≤ _
    rw [h.features.maskSize]
    exact Nat.le_of_lt (UInt64.toNat_lt b.k)
  · change l.clist.size = l.nc.toNat
    rw [cols, count]
    exact h.caps.width

end

section


-- A package name participates exactly when its winner table entry is
-- present. Reuse the dense numbering invariant with this predicate.
def winnerIndex (b : L) : L :=
  { b with cmap := b.pof, clist := #[], marks := b.pof.map (fun mi => mi != Vesper.none) }

def packageView (l : L) := { l with pof := #[], pname := #[], psel := #[] }

structure PackageColumns (b : L) (i n : UInt64) (l : L) : Prop where
  frame : packageView l = packageView b
  width : b.pof.size = b.k.toNat
  winners : l.psel = l.pname.map (sw b.pof)
  columns : ∃ g, Numbered (winnerIndex b) true i n g ∧ g.cmap = l.pof ∧ g.clist = l.pname

variable {b l : L} {i n : UInt64}

theorem winner_entry (width : b.pof.size = b.k.toNat) (lt : i < b.k) :
    sbool (winnerIndex b).marks i = (sw b.pof i != Vesper.none) := by
  have inside : i.toNat < b.pof.size := by rw [width]; exact lt
  simp [winnerIndex, bit_read, word_read, Array.getElem?_map, Array.getElem?_eq_getElem inside]

theorem package_start (b : L) (width : b.pof.size = b.k.toNat) :
    PackageColumns b 0 0 { b with pname := #[], psel := #[] } := by
  refine ⟨rfl, width, by simp, winnerIndex b, numbered_start rfl ?_ width, rfl, rfl⟩
  simp [winnerIndex, width]

theorem package_entry {g : L} (ok : PackageColumns b i n l) (lt : i < b.k)
    (cols : Numbered (winnerIndex b) true i n g) (same : g.cmap = l.pof) :
    sw l.pof i = sw b.pof i ∧ sbool g.marks i = (sw l.pof i != Vesper.none) := by
  have eq : sw g.cmap i = sw b.pof i := cols.unused i (by simp)
  rw [same] at eq
  refine ⟨eq, ?_⟩
  simp [cols.mask, eq, winner_entry ok.width lt]

def addPackage (l : L) (i n : UInt64) :=
  { l with pname := l.pname.push i, psel := l.psel.push (sw l.pof i), pof := (setw l.pof i n).2 }

theorem package_skip (ok : PackageColumns b i n l) (lt : i < b.k)
    (skip : (sw l.pof i != Vesper.none) = false) : PackageColumns b (i + 1) n l := by
  obtain ⟨g, cols, same, names⟩ := ok.columns
  have off := (package_entry ok lt cols same).2.trans skip
  exact ⟨ok.frame, ok.width, ok.winners, g, numbered_skip cols lt off, same, names⟩

theorem package_add (ok : PackageColumns b i n l) (lt : i < b.k)
    (yes : (sw l.pof i != Vesper.none) = true) : PackageColumns b (i + 1) (inc n) (addPackage l i n) := by
  obtain ⟨g, cols, same, names⟩ := ok.columns
  obtain ⟨winner, bit⟩ := package_entry ok lt cols same
  refine ⟨ok.frame, ok.width, ?_, denseAdd true g i n, numbered_add cols lt (bit.trans yes), ?_, ?_⟩
  · simp [addPackage, ok.winners, winner]
  · simp [denseAdd, addPackage, same]
  · simp [denseAdd, addPackage, names]

end

section


def packageLoop : Nat → UInt64 → UInt64 → UInt64 → L → UInt64 × L
  | 0 => fun _ _ _ _ => default
  | f + 1 => openK1 (packageLoop f)

def packageCode (f : Nat) := openK (packageLoop f)

abbrev packageStepCost : Nat := 5
abbrev packageEndCost : Nat := 2
abbrev packageEntryCost : Nat := 2

theorem package_loop {b : L} {i n : UInt64} {l : L}
    (ok : PackageColumns b i n l) (le : i.toNat ≤ b.k.toNat) :
    ∃ count out, PackageColumns b b.k count out ∧
      Both (fun f => packageLoop f b.k i n l)
        (fun f => «$block_package_indices_1$fuel» f b.k i n l) (count, out) := by
  by_cases lt : i < b.k
  · have before : i.toNat < b.k.toNat := lt
    have step := successor lt
    cases yes : (sw l.pof i != Vesper.none)
    · obtain ⟨count, out, done, ⟨k, run⟩, j, check⟩ :=
        package_loop (package_skip ok lt yes) (by omega)
      refine ⟨count, out, done, ⟨k + 1, fun f => ?_⟩, j + packageStepCost, fun f => ?_⟩
      · rw [← Nat.add_assoc, packageLoop]
        simp only [openK1, decide_eq_true lt, yes]
        exact run f
      · rw [← Nat.add_assoc]
        simp only [«$block_package_indices_1$fuel», «$block_package_indices_2$fuel»,
          «$block_package_indices_5$fuel», «$block_package_indices_6$fuel»,
          «$block_package_indices_7$fuel», decide_eq_true lt, yes]
        exact check f
    · obtain ⟨count, out, done, ⟨k, run⟩, j, check⟩ :=
        package_loop (package_add ok lt yes) (by omega)
      refine ⟨count, out, done, ⟨k + 1, fun f => ?_⟩, j + packageStepCost, fun f => ?_⟩
      · rw [← Nat.add_assoc, packageLoop]
        simp only [openK1, decide_eq_true lt, yes]
        exact run f
      · rw [← Nat.add_assoc]
        simp only [«$block_package_indices_1$fuel», «$block_package_indices_2$fuel»,
          «$block_package_indices_4$fuel», «$block_package_indices_6$fuel»,
          «$block_package_indices_7$fuel», decide_eq_true lt, yes]
        exact check f
  · have eq := UInt64.toNat_inj.mp (Nat.le_antisymm le (Nat.le_of_not_lt lt))
    subst i
    refine ⟨n, l, ok, ⟨1, fun f => ?_⟩, packageEndCost, fun f => ?_⟩
    · rw [packageLoop]
      simp only [openK1, decide_eq_false lt]
      rfl
    · simp only [«$block_package_indices_1$fuel», «$block_package_indices_3$fuel», decide_eq_false lt]
      rfl
termination_by b.k.toNat - i.toNat
decreasing_by all_goals omega

theorem package_indices (b : L) (width : b.pof.size = b.k.toNat) :
    ∃ count out, PackageColumns b b.k count out ∧
      Both (fun f => packageCode f b b.k) (fun f => «package_indices$fuel» f b b.k) (count, out) := by
  obtain ⟨count, out, done, ⟨k, run⟩, j, check⟩ := package_loop (package_start b width) (by simp)
  refine ⟨count, out, done, ⟨k, fun f => run f⟩, j + packageEntryCost, fun f => ?_⟩
  rw [← Nat.add_assoc]
  simp only [«package_indices$fuel», «$block_package_indices_0$fuel»]
  exact check f

end

section


variable {b l : L} {n : UInt64}

theorem winner_names (ok : PackageColumns b b.k n l) (d : UInt64) :
    d ∈ l.pname.toList ↔ d < b.k ∧ sw b.pof d ≠ Vesper.none := by
  obtain ⟨g, cols, _, names⟩ := ok.columns
  rw [← names]
  apply (numbered_member cols).trans
  apply and_congr_right
  intro lt
  simp [winner_entry ok.width lt]

theorem package_lookup (ok : PackageColumns b b.k n l) {d : UInt64} (lt : d < b.k)
    (present : sw b.pof d ≠ Vesper.none) :
    sw l.pof d < n ∧ sw l.pname (sw l.pof d) = d := by
  obtain ⟨g, cols, same, names⟩ := ok.columns
  rw [← names, ← same]
  exact numbered_target cols lt (by simpa [winner_entry ok.width lt])

theorem package_missing (ok : PackageColumns b b.k n l) {d : UInt64} (lt : d < b.k) :
    sw l.pof d = Vesper.none ↔ sw b.pof d = Vesper.none := by
  constructor
  · intro eq
    by_cases present : sw b.pof d = Vesper.none
    · exact present
    have less := UInt64.lt_iff_toNat_lt.mp (package_lookup ok lt present).1
    rw [eq] at less
    have top : Vesper.none.toNat + 1 = UInt64.size := rfl
    have bound := UInt64.toNat_lt n
    unfold UInt64.size at top
    omega
  · intro absent
    obtain ⟨g, cols, same, _⟩ := ok.columns
    have unchanged : sw g.cmap d = sw b.pof d :=
      cols.unused d (by simp [winner_entry ok.width lt, absent])
    rwa [← same, unchanged]

theorem package_slot (ok : PackageColumns b b.k n l) {p : UInt64} (lt : p < n) :
    ∃ d, d < b.k ∧ sw b.pof d ≠ Vesper.none ∧ l.pname[p.toNat]? = some d ∧
      l.psel[p.toNat]? = some (sw b.pof d) ∧ sw l.pof d = p := by
  obtain ⟨g, cols, same, names⟩ := ok.columns
  have width : l.pname.size = n.toNat := by rw [← names]; exact cols.width
  have inside : p.toNat < l.pname.size := by rw [width]; exact lt
  have hit : l.pname[p.toNat]? = some (sw l.pname p) := by
    rw [word_read, Array.getElem?_eq_getElem inside]
    rfl
  have mem : sw l.pname p ∈ l.pname.toList := by simpa using Array.mem_of_getElem? hit
  obtain ⟨bound, present⟩ := (winner_names ok _).mp mem
  refine ⟨_, bound, present, hit, ?_, ?_⟩
  · rw [ok.winners, Array.getElem?_map, hit]
    rfl
  · rw [← same, ← names]
    exact numbered_inverse cols p lt

def ManifestWinners (b : L) := ∀ d, d < b.k → sw b.pof d ≠ Vesper.none →
  ∃ m, b.mans[(sw b.pof d).toNat]? = some m ∧ m.name = d

theorem package_selected (ok : PackageColumns b b.k n l) (wins : ManifestWinners b)
    {p : UInt64} (lt : p < n) :
    ∃ m, Selected l p m ∧ l.pname[p.toNat]? = some m.name ∧ sw l.pof m.name = p := by
  obtain ⟨d, bound, present, name, choice, lookup⟩ := package_slot ok lt
  obtain ⟨m, hit, eq⟩ := wins d bound present
  have mans := congrArg L.mans ok.frame
  change l.mans = b.mans at mans
  refine ⟨m, ⟨_, choice, by rwa [mans]⟩, by rwa [eq], by rwa [eq]⟩

end

section


def emitIdentity (f : Nat) := openidentity (writeText f)

theorem identity_report (b : L) (code pkg subject : UInt64) (msg : String) :
    ∃ (pool : Array UInt8) (ml : UInt64), b.pool.toList <+: pool.toList ∧
      Both (fun f => emitIdentity f b code pkg subject msg)
        (fun f => «emit_id$fuel» f b code pkg subject msg)
        ((), { b with pool, diags := b.diags.push (diagnostic code pkg (soff b subject) (slen b subject) (mark b) ml) }) := by
  obtain ⟨pool, kept, ⟨k, run⟩, j, check⟩ := write_text b msg
  refine ⟨pool, since { b with pool } (mark b), kept, ⟨k, fun f => ?_⟩, j + 1, fun f => ?_⟩
  · specialize run f
    simp only [emitIdentity, openidentity, run]
    rfl
  · specialize check f
    rw [← Nat.add_assoc]
    simp only [«emit_id$fuel», Bind.bind, Option.bind, check]
    rfl

abbrev duplicatePackage : UInt64 := 7
abbrev duplicateMessage := "version uniqueness requires one selection per package name"

def candidate (b : L) (j : UInt64) := sw b.work j
def candidateName (b : L) (j : UInt64) := (man b (candidate b j)).name

def winnerView (b : L) := { b with pof := #[], pool := #[], diags := #[] }
def validationView (b : L) := { b with pool := #[], diags := #[] }

structure Candidates (b : L) : Prop where
  length : b.work.size < UInt64.size
  width : b.pof.size = b.k.toNat
  empty : ∀ d, d < b.k → sw b.pof d = Vesper.none
  valid : ∀ j, j < b.work.size.toUInt64 →
    candidate b j ≠ Vesper.none ∧ b.mans[(candidate b j).toNat]? = some (man b (candidate b j)) ∧
    candidateName b j < b.k

def earlierName (b : L) (i d : UInt64) := ∃ j, j < i ∧ candidateName b j = d

def latestName (b : L) (i d mi : UInt64) :=
  ∃ j, j < i ∧ candidateName b j = d ∧ candidate b j = mi ∧
    ∀ k, k < i → candidateName b k = d → k.toNat ≤ j.toNat

structure Winners (b : L) (i : UInt64) (l : L) : Prop where
  frame : winnerView l = winnerView b
  width : l.pof.size = b.k.toNat
  present : ∀ d, d < b.k → (sw l.pof d ≠ Vesper.none ↔ earlierName b i d)
  latest : ∀ d, d < b.k → sw l.pof d ≠ Vesper.none → latestName b i d (sw l.pof d)

end

section


def recordWinner (l : L) (name mi : UInt64) :=
  { l with pof := (setw l.pof name mi).2 }

variable {b l : L} {i : UInt64}

theorem winners_start (ok : Candidates b) : Winners b 0 b := by
  refine ⟨rfl, ok.width, ?_, ?_⟩
  · intro d lt
    simp [ok.empty d lt, earlierName]
  · intro d lt live
    exact False.elim (live (ok.empty d lt))

theorem winners_after_report (current : Winners b i l) {v : L}
    (same : validationView v = validationView l) : Winners b i v := by
  have indices := congrArg L.pof same
  change v.pof = l.pof at indices
  refine ⟨?_, by rw [indices, current.width], by rw [indices]; exact current.present,
    by rw [indices]; exact current.latest⟩
  exact (congrArg winnerView same).trans current.frame

theorem candidate_read (current : Winners b i l) :
    candidate l i = candidate b i ∧ man l (candidate b i) = man b (candidate b i) := by
  have work := congrArg L.work current.frame
  have mans := congrArg L.mans current.frame
  change l.work = b.work at work
  change l.mans = b.mans at mans
  refine ⟨by simp [candidate, work], ?_⟩
  simp only [man, «$block_man_0», mans]

theorem winners_next (ok : Candidates b) (current : Winners b i l)
    (lt : i < b.work.size.toUInt64) :
    Winners b (i + 1) (recordWinner l (candidateName b i) (candidate b i)) := by
  have step := successor lt
  obtain ⟨nonempty, _, inside⟩ := ok.valid i lt
  have fit : (candidateName b i).toNat < l.pof.size := by rw [current.width]; exact inside
  refine ⟨current.frame, (setw_size _ _ _).trans current.width, ?_, ?_⟩
  · intro d bound
    simp only [recordWinner, setw_read _ _ _ _ fit]
    split
    · rename_i hit
      exact ⟨fun _ => ⟨i, UInt64.lt_iff_toNat_lt.mpr (by omega), hit⟩, fun _ => nonempty⟩
    · rename_i ne
      rw [current.present d bound]
      constructor
      · rintro ⟨j, ltj, found⟩
        exact ⟨j, UInt64.lt_iff_toNat_lt.mpr (by have : j.toNat < i.toNat := ltj; omega), found⟩
      · rintro ⟨j, ltj, found⟩
        have diff : j.toNat ≠ i.toNat := by intro eq; exact ne (UInt64.toNat_inj.mp eq ▸ found)
        exact ⟨j, UInt64.lt_iff_toNat_lt.mpr (by have : j.toNat < (i + 1).toNat := ltj; omega), found⟩
  · intro d bound
    simp only [recordWinner, setw_read _ _ _ _ fit]
    split
    · rename_i hit
      exact fun _ => ⟨i, UInt64.lt_iff_toNat_lt.mpr (by omega), hit, rfl, fun k lk _ =>
        by have : k.toNat < (i + 1).toNat := lk; omega⟩
    · rename_i ne
      intro live
      obtain ⟨j, ltj, found, eq, last⟩ := current.latest d bound live
      refine ⟨j, UInt64.lt_iff_toNat_lt.mpr (by have : j.toNat < i.toNat := ltj; omega), found, eq, ?_⟩
      intro k lk same
      have diff : k.toNat ≠ i.toNat := by intro eq; exact ne (UInt64.toNat_inj.mp eq ▸ same)
      exact last k (UInt64.lt_iff_toNat_lt.mpr (by have : k.toNat < (i + 1).toNat := lk; omega)) same

theorem selected_winners (ok : Candidates b) (done : Winners b b.work.size.toUInt64 l) :
    ManifestWinners l := by
  have k := congrArg L.k done.frame
  have mans := congrArg L.mans done.frame
  change l.k = b.k at k
  change l.mans = b.mans at mans
  intro d bound live
  rw [k] at bound
  obtain ⟨j, lt, found, hit, _⟩ := done.latest d bound live
  rw [mans, ← hit]
  exact ⟨_, (ok.valid j lt).2.1, found⟩

end

section


abbrev ManifestCode := Nat → L → UInt64 → Unit × L

def winnerLoop (validate : ManifestCode) : Nat → UInt64 → UInt64 → L → Unit × L
  | 0 => fun _ _ _ => default
  | f + 1 => openwinner1 (validate f) (emitIdentity f) (winnerLoop validate f)

def winnerCode (validate : ManifestCode) (f : Nat) := openwinner (winnerLoop validate f)

abbrev winnerStepCost : Nat := 5
abbrev winnerCheckOffset : Nat := 3
abbrev winnerReportOffset : Nat := 2
abbrev winnerEndCost : Nat := 2
abbrev winnerEntryCost : Nat := 2

def winnerResult (validate : ManifestCode) (b : L) (i : UInt64) (l : L) :=
  ∃ out, Winners b b.work.size.toUInt64 out ∧
    Both (fun f => winnerLoop validate f i b.work.size.toUInt64 l)
      (fun f => «$block_select_winners_1$fuel» f i b.work.size.toUInt64 l) ((), out)

def validationRun (validate : ManifestCode) (b : L) (mi : UInt64) (out : L) :=
  Both (fun f => validate f b mi) (fun f => «check_manifest$fuel» f b mi) ((), out)

variable {validate : ManifestCode} {b l v : L} {i : UInt64}

theorem winner_first (current : Winners b i l) (post : Winners b i v)
    (lt : i < b.work.size.toUInt64) (validation : validationRun validate l (candidate b i) v)
    (first : (sw v.pof (candidateName b i) != Vesper.none) = false)
    (next : winnerResult validate b (i + 1) (recordWinner v (candidateName b i) (candidate b i))) :
    winnerResult validate b i l := by
  obtain ⟨out, done, rest⟩ := next
  obtain ⟨a, ar, ac⟩ := Both.bound validation
  obtain ⟨c, cr, cc⟩ := rest.bound
  let k := a + c
  have index := (candidate_read current).1
  have manifest := (candidate_read post).2
  unfold candidate at index manifest ar ac
  unfold candidateName candidate at first
  refine ⟨out, done, ⟨k + 1, fun f => ?_⟩, k + winnerStepCost, fun f => ?_⟩
  · specialize ar (f + k) (by unfold k; omega)
    rw [← Nat.add_assoc, winnerLoop]
    simp only [openwinner1, decide_eq_true lt, index, ar, manifest, first]
    exact cr (f + k) (by unfold k; omega)
  · specialize ac (f + k + winnerCheckOffset) (by unfold k; omega)
    unfold winnerCheckOffset at ac
    rw [← Nat.add_assoc]
    simp only [«$block_select_winners_1$fuel», «$block_select_winners_2$fuel»,
      «$block_select_winners_5$fuel», «$block_select_winners_6$fuel», «$block_select_winners_7$fuel»,
      decide_eq_true lt, Bind.bind, Option.bind, index, ac, manifest, first]
    exact cc (f + k) (by unfold k; omega)

end

section


variable {validate : ManifestCode} {b l v : L} {i : UInt64}

theorem winner_repeat (current : Winners b i l) (post : Winners b i v)
    (lt : i < b.work.size.toUInt64) (validation : validationRun validate l (candidate b i) v)
    (again : (sw v.pof (candidateName b i) != Vesper.none) = true) {w : L}
    (report : Both (fun f => emitIdentity f v duplicatePackage (candidateName b i) (candidateName b i) duplicateMessage)
      (fun f => «emit_id$fuel» f v duplicatePackage (candidateName b i) (candidateName b i) duplicateMessage) ((), w))
    (next : winnerResult validate b (i + 1) (recordWinner w (candidateName b i) (candidate b i))) :
    winnerResult validate b i l := by
  obtain ⟨out, done, rest⟩ := next
  obtain ⟨a, ar, ac⟩ := Both.bound validation
  obtain ⟨c, cr, cc⟩ := rest.bound
  obtain ⟨d, dr, dc⟩ := report.bound
  let k := a + c + d
  have index := (candidate_read current).1
  have manifest := (candidate_read post).2
  unfold candidate at index manifest ar ac
  unfold candidateName candidate duplicatePackage duplicateMessage at dr dc
  unfold candidateName candidate at again
  refine ⟨out, done, ⟨k + 1, fun f => ?_⟩, k + winnerStepCost, fun f => ?_⟩
  · specialize ar (f + k) (by unfold k; omega)
    specialize dr (f + k) (by unfold k; omega)
    rw [← Nat.add_assoc, winnerLoop]
    simp only [openwinner1, decide_eq_true lt, index, ar, manifest, again, dr]
    exact cr (f + k) (by unfold k; omega)
  · specialize ac (f + k + winnerCheckOffset) (by unfold k; omega)
    specialize dc (f + k + winnerReportOffset) (by unfold k; omega)
    unfold winnerCheckOffset at ac
    unfold winnerReportOffset at dc
    rw [← Nat.add_assoc]
    simp only [«$block_select_winners_1$fuel», «$block_select_winners_2$fuel»,
      «$block_select_winners_4$fuel», «$block_select_winners_6$fuel», «$block_select_winners_7$fuel»,
      decide_eq_true lt, Bind.bind, Option.bind, index, ac, manifest, again, dc]
    exact cc (f + k) (by unfold k; omega)

end

section


-- The checker is allowed to append diagnostics and pool bytes. Its
-- termination, companion agreement and frame are separate obligations.
def Validates (validate : ManifestCode) (b : L) :=
  ∀ i l, i < b.work.size.toUInt64 → Winners b i l →
    ∃ v, validationView v = validationView l ∧ validationRun validate l (candidate b i) v

variable {validate : ManifestCode} {b : L}

theorem winner_loop (ok : Candidates b) (checks : Validates validate b)
    {i : UInt64} {l : L} (current : Winners b i l) (le : i.toNat ≤ b.work.size.toUInt64.toNat) :
    winnerResult validate b i l := by
  by_cases lt : i < b.work.size.toUInt64
  · have earlier : i.toNat < b.work.size.toUInt64.toNat := lt
    have step := successor lt
    obtain ⟨v, frame, validation⟩ := checks i l lt current
    have post := winners_after_report current frame
    cases prior : (sw v.pof (candidateName b i) != Vesper.none)
    · apply winner_first current post lt validation prior
      exact winner_loop ok checks (winners_next ok post lt) (by omega)
    · obtain ⟨pool, ml, _, report⟩ :=
        identity_report v duplicatePackage (candidateName b i) (candidateName b i) duplicateMessage
      apply winner_repeat current post lt validation prior report
      apply winner_loop ok checks _ (by omega)
      apply winners_next ok _ lt
      exact winners_after_report post rfl
  · have eq := UInt64.toNat_inj.mp (Nat.le_antisymm le (Nat.le_of_not_lt lt))
    subst i
    refine ⟨l, current, ⟨1, fun f => ?_⟩, winnerEndCost, fun f => ?_⟩
    · rw [winnerLoop]
      simp only [openwinner1, decide_eq_false lt]
      rfl
    · simp only [«$block_select_winners_1$fuel», «$block_select_winners_3$fuel», decide_eq_false lt]
      rfl
termination_by b.work.size.toUInt64.toNat - i.toNat
decreasing_by all_goals omega

theorem ordered_winners (ok : Candidates b) (checks : Validates validate b) :
    ∃ out, Winners b b.work.size.toUInt64 out ∧ ManifestWinners out ∧
      Both (fun f => winnerCode validate f b) (fun f => «select_winners$fuel» f b) ((), out) := by
  obtain ⟨out, done, ⟨k, run⟩, h, check⟩ := winner_loop ok checks (winners_start ok) (by simp)
  refine ⟨out, done, selected_winners ok done, ⟨k, fun f => run f⟩, h + winnerEntryCost, fun f => ?_⟩
  rw [← Nat.add_assoc]
  simp only [«select_winners$fuel», «$block_select_winners_0$fuel»]
  exact check f

end

section


theorem candidate_table (b : L) (length : b.work.size < UInt64.size)
    (space : b.mans.size < UInt64.size) (width : b.pof.size = b.k.toNat)
    (empty : ∀ d, d < b.k → sw b.pof d = Vesper.none)
    (records : ∀ mi ∈ b.work, ∃ m, b.mans[mi.toNat]? = some m ∧ m.name < b.k) :
    Candidates b := by
  refine ⟨length, width, empty, fun j lt => ?_⟩
  have inside : j.toNat < b.work.size := by
    have exactSize : b.work.size.toUInt64.toNat = b.work.size := Nat.mod_eq_of_lt length
    rw [UInt64.lt_iff_toNat_lt, exactSize] at lt
    exact lt
  have hit : b.work[j.toNat]? = some (candidate b j) := by
    rw [candidate, word_read, Array.getElem?_eq_getElem inside]
    rfl
  obtain ⟨m, read, name⟩ := records (candidate b j) (Array.mem_of_getElem? hit)
  have same : man b (candidate b j) = m := by simp [man, read]
  refine ⟨?_, by rwa [same], by rwa [candidateName, same]⟩
  intro sentinel
  obtain ⟨index, _⟩ := Array.getElem?_eq_some_iff.mp read
  rw [sentinel] at index
  have top : Vesper.none.toNat + 1 = UInt64.size := rfl
  omega

end

section


theorem ordered_packages {b : L} {validate : ManifestCode} (ok : Candidates b)
    (checks : Validates validate b) :
    ∃ v n l, Winners b b.work.size.toUInt64 v ∧ PackageColumns v b.k n l ∧
      (∀ p, p < n → ∃ m, Selected l p m ∧ l.pname[p.toNat]? = some m.name ∧ sw l.pof m.name = p) ∧
      Both (fun f => winnerCode validate f b) (fun f => «select_winners$fuel» f b) ((), v) ∧
      Both (fun f => packageCode f v b.k) (fun f => «package_indices$fuel» f v b.k) (n, l) := by
  obtain ⟨v, done, winners, run⟩ := ordered_winners ok checks
  have k := congrArg L.k done.frame
  change v.k = b.k at k
  obtain ⟨n, l, cols, numbered⟩ := package_indices v (done.width.trans (congrArg UInt64.toNat k.symm))
  refine ⟨v, n, l, done, ?_, fun _ lt => package_selected cols winners lt, run, ?_⟩
  · rwa [k] at cols
  · rwa [k] at numbered

end

section


-- Costs count extracted companion blocks along the corresponding control-flow path.
abbrev textEndCost : Nat := 2
abbrev nameRejectCost : Nat := 3
abbrev nameStepCost : Nat := 5
abbrev nameEntryCost : Nat := 4
abbrev nameEmptyCost : Nat := 3

def featureNameLoop : Nat → UInt64 → UInt64 → UInt64 → L → Bool
  | 0 => fun _ _ _ _ => default
  | f + 1 => openfeatValid5 (featureNameLoop f)

def featureNameCode (f : Nat) := openfeatValid (featureNameLoop f)

theorem featureName_loop_total (i n off : UInt64) (l : L) :
    ∃ r, Both (fun f => featureNameLoop f i n off l)
      (fun f => «$block_feature_valid_5$fuel» f i n off l) r := by
  by_cases lt : i < n
  · have before : i.toNat < n.toNat := lt
    have step := successor lt
    cases good : feature_char (gb l (add off i))
    · refine ⟨false, ⟨1, fun f => ?_⟩, nameRejectCost, fun f => ?_⟩
      · rw [featureNameLoop]
        simp only [openfeatValid5, decide_eq_true lt, good] <;> rfl
      · simp only [«$block_feature_valid_5$fuel», «$block_feature_valid_6$fuel»,
          «$block_feature_valid_8$fuel», decide_eq_true lt, good] <;> rfl
    · obtain ⟨r, ⟨k, run⟩, j, check⟩ := featureName_loop_total (i + 1) n off l
      refine ⟨r, ⟨k + 1, fun f => ?_⟩, j + nameStepCost, fun f => ?_⟩
      · rw [← Nat.add_assoc, featureNameLoop]
        simp only [openfeatValid5, decide_eq_true lt, good]
        exact run f
      · rw [← Nat.add_assoc]
        simp only [«$block_feature_valid_5$fuel», «$block_feature_valid_6$fuel»,
            «$block_feature_valid_9$fuel», «$block_feature_valid_10$fuel», «$block_feature_valid_12$fuel»,
            decide_eq_true lt, good]
        exact check f
  · refine ⟨true, ⟨1, fun f => ?_⟩, textEndCost, fun f => ?_⟩
    · rw [featureNameLoop]
      simp only [openfeatValid5, decide_eq_false lt] <;> rfl
    · simp only [«$block_feature_valid_5$fuel», «$block_feature_valid_7$fuel», decide_eq_false lt] <;> rfl
termination_by n.toNat - i.toNat
decreasing_by omega

theorem featureName_total (l : L) (x : UInt64) :
    ∃ r, Both (fun f => featureNameCode f l x) (fun f => «feature_valid$fuel» f l x) r := by
  cases empty : slen l x == 0
  · obtain ⟨r, ⟨k, run⟩, j, check⟩ := featureName_loop_total 0 (slen l x) (soff l x) l
    refine ⟨r, ⟨k, fun f => ?_⟩, j + nameEntryCost, fun f => ?_⟩
    · simp only [openfeatValid, featureNameCode, empty]
      exact run f
    · rw [← Nat.add_assoc]
      simp only [«feature_valid$fuel», «$block_feature_valid_0$fuel», «$block_feature_valid_2$fuel»,
          «$block_feature_valid_3$fuel», empty]
      exact check f
  · refine ⟨false, ⟨0, fun f => ?_⟩, nameEmptyCost, fun f => ?_⟩
    · simp only [openfeatValid, featureNameCode, empty] <;> rfl
    · simp only [«feature_valid$fuel», «$block_feature_valid_0$fuel», «$block_feature_valid_1$fuel»,
        empty] <;> rfl

def systemNameLoop : Nat → UInt64 → UInt64 → UInt64 → L → Bool
  | 0 => fun _ _ _ _ => default
  | f + 1 => opensysValid5 (systemNameLoop f)

def systemNameCode (f : Nat) := opensysValid (systemNameLoop f)

theorem systemName_loop_total (i n off : UInt64) (l : L) :
    ∃ r, Both (fun f => systemNameLoop f i n off l)
      (fun f => «$block_system_name_valid_5$fuel» f i n off l) r := by
  by_cases lt : i < n
  · have before : i.toNat < n.toNat := lt
    have step := successor lt
    cases good : system_name_char (gb l (add off i))
    · refine ⟨false, ⟨1, fun f => ?_⟩, nameRejectCost, fun f => ?_⟩
      · rw [systemNameLoop]
        simp only [opensysValid5, decide_eq_true lt, good] <;> rfl
      · simp only [«$block_system_name_valid_5$fuel», «$block_system_name_valid_6$fuel»,
          «$block_system_name_valid_8$fuel», decide_eq_true lt, good] <;> rfl
    · obtain ⟨r, ⟨k, run⟩, j, check⟩ := systemName_loop_total (i + 1) n off l
      refine ⟨r, ⟨k + 1, fun f => ?_⟩, j + nameStepCost, fun f => ?_⟩
      · rw [← Nat.add_assoc, systemNameLoop]
        simp only [opensysValid5, decide_eq_true lt, good]
        exact run f
      · rw [← Nat.add_assoc]
        simp only [«$block_system_name_valid_5$fuel», «$block_system_name_valid_6$fuel»,
            «$block_system_name_valid_9$fuel», «$block_system_name_valid_10$fuel»,
            «$block_system_name_valid_12$fuel», decide_eq_true lt, good]
        exact check f
  · refine ⟨true, ⟨1, fun f => ?_⟩, textEndCost, fun f => ?_⟩
    · rw [systemNameLoop]
      simp only [opensysValid5, decide_eq_false lt] <;> rfl
    · simp only [«$block_system_name_valid_5$fuel», «$block_system_name_valid_7$fuel»,
        decide_eq_false lt] <;> rfl
termination_by n.toNat - i.toNat
decreasing_by omega

theorem systemName_total (l : L) (x : UInt64) :
    ∃ r, Both (fun f => systemNameCode f l x) (fun f => «system_name_valid$fuel» f l x) r := by
  cases empty : slen l x == 0
  · obtain ⟨r, ⟨k, run⟩, j, check⟩ := systemName_loop_total 0 (slen l x) (soff l x) l
    refine ⟨r, ⟨k, fun f => ?_⟩, j + nameEntryCost, fun f => ?_⟩
    · simp only [opensysValid, systemNameCode, empty]
      exact run f
    · rw [← Nat.add_assoc]
      simp only [«system_name_valid$fuel», «$block_system_name_valid_0$fuel»,
          «$block_system_name_valid_2$fuel», «$block_system_name_valid_3$fuel», empty]
      exact check f
  · refine ⟨false, ⟨0, fun f => ?_⟩, nameEmptyCost, fun f => ?_⟩
    · simp only [opensysValid, systemNameCode, empty] <;> rfl
    · simp only [«system_name_valid$fuel», «$block_system_name_valid_0$fuel»,
        «$block_system_name_valid_1$fuel», empty] <;> rfl

end

section


abbrev textEntryCost : Nat := 6
abbrev textRejectCost : Nat := 5
abbrev capOpenCost : Nat := 5
abbrev capCharCost : Nat := 9
abbrev capRejectCost : Nat := 5
abbrev capEmptyArgCost : Nat := 7
abbrev capCloseCost : Nat := 11

abbrev openingByte : UInt8 := 91
abbrev closingByte : UInt8 := 93

def capTextLoop : Nat → UInt64 → UInt64 → UInt64 → UInt8 → UInt64 → L → Bool
  | 0 => fun _ _ _ _ _ _ => default
  | f + 1 => opencapValid8 (capTextLoop f)

def capTextCode (f : Nat) := opencapValid (capTextLoop f)

theorem capText_loop_total (i n depth : UInt64) (prev : UInt8) (off : UInt64) (l : L) :
    ∃ r, Both (fun f => capTextLoop f i n depth prev off l)
      (fun f => «$block_capability_valid_8$fuel» f i n depth prev off l) r := by
  by_cases lt : i < n
  · have before : i.toNat < n.toNat := lt
    have step := successor lt
    cases left : (gb l (add off i)) == openingByte <;> unfold openingByte at left
    · cases right : (gb l (add off i)) == closingByte <;> unfold closingByte at right
      · cases valid : capability_char (gb l (add off i))
        · refine ⟨false, ⟨1, fun f => ?_⟩, capRejectCost, fun f => ?_⟩
          · rw [capTextLoop]
            simp only [opencapValid8, decide_eq_true lt, left, right, valid] <;> rfl
          · simp only [«$block_capability_valid_8$fuel», «$block_capability_valid_9$fuel»,
              «$block_capability_valid_12$fuel», «$block_capability_valid_15$fuel»,
              «$block_capability_valid_25$fuel», decide_eq_true lt, left, right, valid] <;> rfl
        · obtain ⟨r, ⟨k, run⟩, j, check⟩ := capText_loop_total (i + 1) n depth (gb l (add off i)) off l
          refine ⟨r, ⟨k + 1, fun f => ?_⟩, j + capCharCost, fun f => ?_⟩
          · rw [← Nat.add_assoc, capTextLoop]
            simp only [opencapValid8, decide_eq_true lt, left, right, valid]
            exact run f
          · rw [← Nat.add_assoc]
            simp only [«$block_capability_valid_8$fuel», «$block_capability_valid_9$fuel»,
                «$block_capability_valid_12$fuel», «$block_capability_valid_15$fuel»,
                «$block_capability_valid_26$fuel», «$block_capability_valid_27$fuel»,
                «$block_capability_valid_16$fuel», «$block_capability_valid_13$fuel»,
                «$block_capability_valid_29$fuel», decide_eq_true lt, left, right, valid]
            exact check f
      · cases zero : depth == 0
        · cases empty : prev == openingByte <;> unfold openingByte at empty
          · obtain ⟨r, ⟨k, run⟩, j, check⟩ := capText_loop_total (i + 1) n (depth - 1) (gb l (add off i)) off l
            refine ⟨r, ⟨k + 1, fun f => ?_⟩, j + capCloseCost, fun f => ?_⟩
            · rw [← Nat.add_assoc, capTextLoop]
              simp only [opencapValid8, decide_eq_true lt, left, right, zero, empty]
              exact run f
            · rw [← Nat.add_assoc]
              simp only [«$block_capability_valid_8$fuel», «$block_capability_valid_9$fuel»,
                  «$block_capability_valid_12$fuel», «$block_capability_valid_14$fuel»,
                  «$block_capability_valid_18$fuel», «$block_capability_valid_19$fuel»,
                  «$block_capability_valid_22$fuel», «$block_capability_valid_23$fuel»,
                  «$block_capability_valid_16$fuel», «$block_capability_valid_13$fuel»,
                  «$block_capability_valid_29$fuel», decide_eq_true lt, left, right, zero, empty]
              exact check f
          · refine ⟨false, ⟨1, fun f => ?_⟩, capEmptyArgCost, fun f => ?_⟩
            · rw [capTextLoop]
              simp only [opencapValid8, decide_eq_true lt, left, right, zero, empty] <;> rfl
            · simp only [«$block_capability_valid_8$fuel», «$block_capability_valid_9$fuel»,
                «$block_capability_valid_12$fuel», «$block_capability_valid_14$fuel»,
                «$block_capability_valid_18$fuel», «$block_capability_valid_19$fuel»,
                «$block_capability_valid_21$fuel», decide_eq_true lt, left, right, zero, empty] <;> rfl
        · refine ⟨false, ⟨1, fun f => ?_⟩, capRejectCost, fun f => ?_⟩
          · rw [capTextLoop]
            simp only [opencapValid8, decide_eq_true lt, left, right, zero] <;> rfl
          · simp only [«$block_capability_valid_8$fuel», «$block_capability_valid_9$fuel»,
              «$block_capability_valid_12$fuel», «$block_capability_valid_14$fuel»,
              «$block_capability_valid_17$fuel», decide_eq_true lt, left, right, zero] <;> rfl
    · obtain ⟨r, ⟨k, run⟩, j, check⟩ := capText_loop_total (i + 1) n (inc depth) (gb l (add off i)) off l
      refine ⟨r, ⟨k + 1, fun f => ?_⟩, j + capOpenCost, fun f => ?_⟩
      · rw [← Nat.add_assoc, capTextLoop]
        simp only [opencapValid8, decide_eq_true lt, left]
        exact run f
      · rw [← Nat.add_assoc]
        simp only [«$block_capability_valid_8$fuel», «$block_capability_valid_9$fuel»,
            «$block_capability_valid_11$fuel», «$block_capability_valid_13$fuel»,
            «$block_capability_valid_29$fuel», decide_eq_true lt, left]
        exact check f
  · refine ⟨depth == 0, ⟨1, fun f => ?_⟩, textEndCost, fun f => ?_⟩
    · rw [capTextLoop]
      simp only [opencapValid8, decide_eq_false lt] <;> rfl
    · simp only [«$block_capability_valid_8$fuel», «$block_capability_valid_10$fuel»,
        decide_eq_false lt] <;> rfl
termination_by n.toNat - i.toNat
decreasing_by all_goals omega

theorem capText_total (l : L) (x : UInt64) :
    ∃ r, Both (fun f => capTextCode f l x) (fun f => «capability_valid$fuel» f l x) r := by
  cases empty : slen l x == 0
  · cases reject : !upper (gb l (soff l x))
    · obtain ⟨r, ⟨k, run⟩, j, check⟩ := capText_loop_total 0 (slen l x) 0 0 (soff l x) l
      refine ⟨r, ⟨k, fun f => ?_⟩, j + textEntryCost, fun f => ?_⟩
      · simp only [opencapValid, capTextCode, empty, reject]
        exact run f
      · rw [← Nat.add_assoc]
        simp only [«capability_valid$fuel», «$block_capability_valid_0$fuel»,
            «$block_capability_valid_2$fuel», «$block_capability_valid_3$fuel»,
            «$block_capability_valid_5$fuel», «$block_capability_valid_6$fuel», empty, reject]
        exact check f
    · refine ⟨false, ⟨0, fun f => ?_⟩, textRejectCost, fun f => ?_⟩
      · simp only [opencapValid, capTextCode, empty, reject] <;> rfl
      · simp only [«capability_valid$fuel», «$block_capability_valid_0$fuel»,
          «$block_capability_valid_2$fuel», «$block_capability_valid_3$fuel»,
          «$block_capability_valid_4$fuel», empty, reject] <;> rfl
  · refine ⟨false, ⟨0, fun f => ?_⟩, textRejectCost, fun f => ?_⟩
    · simp only [opencapValid, capTextCode, empty] <;> rfl
    · simp only [«capability_valid$fuel», «$block_capability_valid_0$fuel»,
        «$block_capability_valid_1$fuel», «$block_capability_valid_3$fuel»,
        «$block_capability_valid_4$fuel», empty] <;> rfl

end

section


abbrev slashByte : UInt8 := 47
abbrev pathByteCost : Nat := 7
abbrev pathSepCost : Nat := 9
abbrev pathParentCost : Nat := 6
abbrev pathBadCost : Nat := 3

def pathTextLoop : Nat → UInt64 → UInt64 → UInt64 → UInt64 → UInt64 → L → Bool
  | 0 => fun _ _ _ _ _ _ => default
  | f + 1 => openrel8 (pathTextLoop f)

def pathTextCode (f : Nat) := openrel (pathTextLoop f)

theorem pathText_loop_total (i n part off bound : UInt64) (l : L) :
    ∃ r, Both (fun f => pathTextLoop f i n part off bound l)
      (fun f => «$block_relative_8$fuel» f i n part off bound l) r := by
  by_cases lt : i < n
  · have before : i.toNat < n.toNat := lt
    have step := successor lt
    cases bad : forbidden_path_char (gb l (add off i))
    · cases sep : (gb l (add off i)) == slashByte <;> unfold slashByte at sep
      · obtain ⟨r, ⟨k, run⟩, j, check⟩ := pathText_loop_total (i + 1) n part off bound l
        refine ⟨r, ⟨k + 1, fun f => ?_⟩, j + pathByteCost, fun f => ?_⟩
        · rw [← Nat.add_assoc, pathTextLoop]
          simp only [openrel8, decide_eq_true lt, bad, sep]
          exact run f
        · rw [← Nat.add_assoc]
          simp only [«$block_relative_8$fuel», «$block_relative_9$fuel», «$block_relative_12$fuel»,
              «$block_relative_13$fuel», «$block_relative_16$fuel», «$block_relative_17$fuel»,
              «$block_relative_22$fuel», decide_eq_true lt, bad, sep]
          exact check f
      · cases parent : parent_component l off part i
        · obtain ⟨r, ⟨k, run⟩, j, check⟩ := pathText_loop_total (i + 1) n (inc i) off bound l
          refine ⟨r, ⟨k + 1, fun f => ?_⟩, j + pathSepCost, fun f => ?_⟩
          · rw [← Nat.add_assoc, pathTextLoop]
            simp only [openrel8, decide_eq_true lt, bad, sep, parent]
            exact run f
          · rw [← Nat.add_assoc]
            simp only [«$block_relative_8$fuel», «$block_relative_9$fuel», «$block_relative_12$fuel»,
                «$block_relative_13$fuel», «$block_relative_15$fuel», «$block_relative_19$fuel»,
                «$block_relative_20$fuel», «$block_relative_17$fuel», «$block_relative_22$fuel»,
                decide_eq_true lt, bad, sep, parent]
            exact check f
        · refine ⟨false, ⟨1, fun f => ?_⟩, pathParentCost, fun f => ?_⟩
          · rw [pathTextLoop]
            simp only [openrel8, decide_eq_true lt, bad, sep, parent] <;> rfl
          · simp only [«$block_relative_8$fuel», «$block_relative_9$fuel», «$block_relative_12$fuel»,
              «$block_relative_13$fuel», «$block_relative_15$fuel», «$block_relative_18$fuel»,
              decide_eq_true lt, bad, sep, parent] <;> rfl
    · refine ⟨false, ⟨1, fun f => ?_⟩, pathBadCost, fun f => ?_⟩
      · rw [pathTextLoop]
        simp only [openrel8, decide_eq_true lt, bad] <;> rfl
      · simp only [«$block_relative_8$fuel», «$block_relative_9$fuel», «$block_relative_11$fuel»,
          decide_eq_true lt, bad] <;> rfl
  · refine ⟨!parent_component l off part bound, ⟨1, fun f => ?_⟩, textEndCost, fun f => ?_⟩
    · rw [pathTextLoop]
      simp only [openrel8, decide_eq_false lt] <;> rfl
    · simp only [«$block_relative_8$fuel», «$block_relative_10$fuel», decide_eq_false lt] <;> rfl
termination_by n.toNat - i.toNat
decreasing_by all_goals omega

theorem pathText_total (l : L) (x : UInt64) :
    ∃ r, Both (fun f => pathTextCode f l x) (fun f => «relative$fuel» f l x) r := by
  cases empty : slen l x == 0
  · cases reject : gb l (soff l x) == slashByte <;> unfold slashByte at reject
    · obtain ⟨r, ⟨k, run⟩, j, check⟩ := pathText_loop_total 0 (slen l x) 0 (soff l x) (slen l x) l
      refine ⟨r, ⟨k, fun f => ?_⟩, j + textEntryCost, fun f => ?_⟩
      · simp only [openrel, pathTextCode, empty, reject]
        exact run f
      · rw [← Nat.add_assoc]
        simp only [«relative$fuel», «$block_relative_0$fuel», «$block_relative_2$fuel»,
            «$block_relative_3$fuel», «$block_relative_5$fuel», «$block_relative_6$fuel», empty, reject]
        exact check f
    · refine ⟨false, ⟨0, fun f => ?_⟩, textRejectCost, fun f => ?_⟩
      · simp only [openrel, pathTextCode, empty, reject] <;> rfl
      · simp only [«relative$fuel», «$block_relative_0$fuel», «$block_relative_2$fuel»,
          «$block_relative_3$fuel», «$block_relative_4$fuel», empty, reject] <;> rfl
  · refine ⟨false, ⟨0, fun f => ?_⟩, textRejectCost, fun f => ?_⟩
    · simp only [openrel, pathTextCode, empty] <;> rfl
    · simp only [«relative$fuel», «$block_relative_0$fuel», «$block_relative_1$fuel»,
        «$block_relative_3$fuel», «$block_relative_4$fuel», empty] <;> rfl

end

section


-- Binary search terminates for any table, independently of whether it is sorted.
abbrev searchWordBits : Int := 64
abbrev searchShift : UInt64 := UInt64.ofInt (Int.ofNat (1 : UInt32).toNat % searchWordBits)

def searchMid (lo hi : UInt64) := add lo ((hi - lo) >>> searchShift)

theorem search_bounds {lo hi : UInt64} (lt : lo < hi) :
    lo.toNat ≤ (searchMid lo hi).toNat ∧ (searchMid lo hi).toNat < hi.toNat := by
  have before : lo.toNat < hi.toNat := lt
  have bound : hi.toNat < UInt64.size := UInt64.toNat_lt hi
  have shift : searchShift = 1 := rfl
  unfold searchMid
  change lo.toNat ≤ (lo + ((hi - lo) >>> searchShift)).toNat ∧
    (lo + ((hi - lo) >>> searchShift)).toNat < hi.toNat
  rw [shift, UInt64.toNat_add, UInt64.toNat_shiftRight,
    UInt64.toNat_sub_of_le hi lo (UInt64.le_of_lt lt), Nat.shiftRight_eq_div_pow]
  change lo.toNat ≤ (lo.toNat + (hi.toNat - lo.toNat) / 2) % UInt64.size ∧
    (lo.toNat + (hi.toNat - lo.toNat) / 2) % UInt64.size < hi.toNat
  rw [Nat.mod_eq_of_lt (by omega)]
  omega

abbrev searchEndCost : Nat := 2
abbrev searchFoundCost : Nat := 4
abbrev searchStepCost : Nat := 7
abbrev searchStartCost : Nat := 2

end

section


def findDepLoop : Nat → UInt64 → UInt64 → L → Man → UInt64 → UInt64
  | 0 => fun _ _ _ _ _ => default
  | f + 1 => openfindDep1 (findDepLoop f)

def findDepCode (f : Nat) := openfindDep (findDepLoop f)

theorem findDep_loop_total (lo hi : UInt64) (l : L) (m : Man) (x : UInt64) :
    ∃ r, Both (fun f => findDepLoop f lo hi l m x)
      (fun f => «$block_find_dep_1$fuel» f lo hi l m x) r := by
  by_cases more : lo ≥ hi
  · refine ⟨Vesper.none, ⟨1, fun f => ?_⟩, searchEndCost, fun f => ?_⟩
    · rw [findDepLoop]
      simp only [openfindDep1, decide_eq_true more] <;> rfl
    · simp only [«$block_find_dep_1$fuel», «$block_find_dep_3$fuel», decide_eq_true more] <;> rfl
  · have lt : lo < hi := UInt64.lt_iff_toNat_lt.mpr (Nat.lt_of_not_ge more)
    have before : lo.toNat < hi.toNat := lt
    obtain ⟨low, high⟩ := search_bounds lt
    have step : (inc (searchMid lo hi)).toNat = (searchMid lo hi).toNat + 1 :=
      successor (UInt64.lt_iff_toNat_lt.mpr high)
    cases hit : (dep l (add m.dep_at (searchMid lo hi))).name == x <;>
      unfold searchMid searchShift searchWordBits at hit
    · cases lower : decide ((dep l (add m.dep_at (searchMid lo hi))).name < x) <;>
        unfold searchMid searchShift searchWordBits at lower
      · obtain ⟨r, ⟨k, run⟩, j, check⟩ := findDep_loop_total lo (searchMid lo hi) l m x
        refine ⟨r, ⟨k + 1, fun f => ?_⟩, j + searchStepCost, fun f => ?_⟩
        · rw [← Nat.add_assoc, findDepLoop]
          simp only [openfindDep1, decide_eq_false more, hit, lower]
          exact run f
        · rw [← Nat.add_assoc]
          simp only [«$block_find_dep_1$fuel», «$block_find_dep_4$fuel», «$block_find_dep_5$fuel»,
              «$block_find_dep_8$fuel», «$block_find_dep_9$fuel», «$block_find_dep_12$fuel»,
              «$block_find_dep_13$fuel», decide_eq_false more, hit, lower]
          exact check f
      · obtain ⟨r, ⟨k, run⟩, j, check⟩ := findDep_loop_total (inc (searchMid lo hi)) hi l m x
        refine ⟨r, ⟨k + 1, fun f => ?_⟩, j + searchStepCost, fun f => ?_⟩
        · rw [← Nat.add_assoc, findDepLoop]
          simp only [openfindDep1, decide_eq_false more, hit, lower]
          exact run f
        · rw [← Nat.add_assoc]
          simp only [«$block_find_dep_1$fuel», «$block_find_dep_4$fuel», «$block_find_dep_5$fuel»,
              «$block_find_dep_8$fuel», «$block_find_dep_9$fuel», «$block_find_dep_11$fuel»,
              «$block_find_dep_13$fuel», decide_eq_false more, hit, lower]
          exact check f
    · refine ⟨(add m.dep_at (searchMid lo hi)), ⟨1, fun f => ?_⟩, searchFoundCost, fun f => ?_⟩
      · rw [findDepLoop]
        simp only [openfindDep1, decide_eq_false more, hit] <;> rfl
      · simp only [«$block_find_dep_1$fuel», «$block_find_dep_4$fuel», «$block_find_dep_5$fuel»,
          «$block_find_dep_7$fuel», decide_eq_false more, hit] <;> rfl
termination_by hi.toNat - lo.toNat
decreasing_by all_goals omega

theorem findDep_total (l : L) (m : Man) (x : UInt64) :
    ∃ r, Both (fun f => findDepCode f l m x) (fun f => «find_dep$fuel» f l m x) r := by
  obtain ⟨r, ⟨k, run⟩, j, check⟩ := findDep_loop_total 0 m.dep_n l m x
  refine ⟨r, ⟨k, run⟩, j + searchStartCost, fun f => ?_⟩
  rw [← Nat.add_assoc]
  exact check f

def findFeatLoop : Nat → UInt64 → UInt64 → L → Man → UInt64 → UInt64
  | 0 => fun _ _ _ _ _ => default
  | f + 1 => openfindFeat1 (findFeatLoop f)

def findFeatCode (f : Nat) := openfindFeat (findFeatLoop f)

theorem findFeat_loop_total (lo hi : UInt64) (l : L) (m : Man) (x : UInt64) :
    ∃ r, Both (fun f => findFeatLoop f lo hi l m x)
      (fun f => «$block_find_feat_1$fuel» f lo hi l m x) r := by
  by_cases more : lo ≥ hi
  · refine ⟨Vesper.none, ⟨1, fun f => ?_⟩, searchEndCost, fun f => ?_⟩
    · rw [findFeatLoop]
      simp only [openfindFeat1, decide_eq_true more] <;> rfl
    · simp only [«$block_find_feat_1$fuel», «$block_find_feat_3$fuel», decide_eq_true more] <;> rfl
  · have lt : lo < hi := UInt64.lt_iff_toNat_lt.mpr (Nat.lt_of_not_ge more)
    have before : lo.toNat < hi.toNat := lt
    obtain ⟨low, high⟩ := search_bounds lt
    have step : (inc (searchMid lo hi)).toNat = (searchMid lo hi).toNat + 1 :=
      successor (UInt64.lt_iff_toNat_lt.mpr high)
    cases hit : (feat l (add m.feat_at (searchMid lo hi))).name == x <;>
      unfold searchMid searchShift searchWordBits at hit
    · cases lower : decide ((feat l (add m.feat_at (searchMid lo hi))).name < x) <;>
        unfold searchMid searchShift searchWordBits at lower
      · obtain ⟨r, ⟨k, run⟩, j, check⟩ := findFeat_loop_total lo (searchMid lo hi) l m x
        refine ⟨r, ⟨k + 1, fun f => ?_⟩, j + searchStepCost, fun f => ?_⟩
        · rw [← Nat.add_assoc, findFeatLoop]
          simp only [openfindFeat1, decide_eq_false more, hit, lower]
          exact run f
        · rw [← Nat.add_assoc]
          simp only [«$block_find_feat_1$fuel», «$block_find_feat_4$fuel», «$block_find_feat_5$fuel»,
              «$block_find_feat_8$fuel», «$block_find_feat_9$fuel», «$block_find_feat_12$fuel»,
              «$block_find_feat_13$fuel», decide_eq_false more, hit, lower]
          exact check f
      · obtain ⟨r, ⟨k, run⟩, j, check⟩ := findFeat_loop_total (inc (searchMid lo hi)) hi l m x
        refine ⟨r, ⟨k + 1, fun f => ?_⟩, j + searchStepCost, fun f => ?_⟩
        · rw [← Nat.add_assoc, findFeatLoop]
          simp only [openfindFeat1, decide_eq_false more, hit, lower]
          exact run f
        · rw [← Nat.add_assoc]
          simp only [«$block_find_feat_1$fuel», «$block_find_feat_4$fuel», «$block_find_feat_5$fuel»,
              «$block_find_feat_8$fuel», «$block_find_feat_9$fuel», «$block_find_feat_11$fuel»,
              «$block_find_feat_13$fuel», decide_eq_false more, hit, lower]
          exact check f
    · refine ⟨(add m.feat_at (searchMid lo hi)), ⟨1, fun f => ?_⟩, searchFoundCost, fun f => ?_⟩
      · rw [findFeatLoop]
        simp only [openfindFeat1, decide_eq_false more, hit] <;> rfl
      · simp only [«$block_find_feat_1$fuel», «$block_find_feat_4$fuel», «$block_find_feat_5$fuel»,
          «$block_find_feat_7$fuel», decide_eq_false more, hit] <;> rfl
termination_by hi.toNat - lo.toNat
decreasing_by all_goals omega

theorem findFeat_total (l : L) (m : Man) (x : UInt64) :
    ∃ r, Both (fun f => findFeatCode f l m x) (fun f => «find_feat$fuel» f l m x) r := by
  obtain ⟨r, ⟨k, run⟩, j, check⟩ := findFeat_loop_total 0 m.feat_n l m x
  refine ⟨r, ⟨k, run⟩, j + searchStartCost, fun f => ?_⟩
  rw [← Nat.add_assoc]
  exact check f

end

section


def emitQuoted (f : Nat) := openquoted (writeText f) (writeId f)

theorem quote_report (b : L) (code pkg so sl : UInt64) (pre : String) (x : UInt64) (post : String) :
    ∃ (pool : Array UInt8) (ml : UInt64), b.pool.toList <+: pool.toList ∧
      Both (fun f => emitQuoted f b code pkg so sl pre x post)
        (fun f => «emit_quoted$fuel» f b code pkg so sl pre x post)
        ((), { b with pool, diags := b.diags.push (diagnostic code pkg so sl (mark b) ml) }) := by
  obtain ⟨p, hp, before⟩ := write_text b pre
  obtain ⟨q, hq, middle⟩ := write_id { b with pool := p } x
  obtain ⟨pool, hr, after⟩ := write_text { b with pool := q } post
  obtain ⟨a, ar, ac⟩ := before.bound
  obtain ⟨d, dr, dc⟩ := middle.bound
  obtain ⟨e, er, ec⟩ := after.bound
  let k := a + d + e
  refine ⟨pool, since { b with pool } (mark b), hp.trans (hq.trans hr),
    ⟨k, fun f => ?_⟩, k + 1, fun f => ?_⟩
  · specialize ar (f + k) (by unfold k; omega)
    specialize dr (f + k) (by unfold k; omega)
    specialize er (f + k) (by unfold k; omega)
    simp only [emitQuoted, openquoted, ar, dr, er]
    rfl
  · specialize ac (f + k) (by unfold k; omega)
    specialize dc (f + k) (by unfold k; omega)
    specialize ec (f + k) (by unfold k; omega)
    rw [← Nat.add_assoc]
    simp only [«emit_quoted$fuel», Bind.bind, Option.bind, ac, dc, ec]
    rfl

end

section


def capLoop : Nat → UInt64 → UInt64 → UInt64 → L → UInt64 → UInt64 → UInt64 → Unit × L
  | 0 => fun _ _ _ _ _ _ _ => default
  | f + 1 => opencaps1 (capTextCode f) (emitQuoted f) (capLoop f)

def capCode (f : Nat) := opencaps (capLoop f)

abbrev invalidCapability : UInt64 := 1
abbrev invalidCapPrefix := "non-canonical capability '"
abbrev closeQuote := "'"
abbrev capStepCost : Nat := 5
abbrev capReadOffset : Nat := 3
abbrev capReportOffset : Nat := 2
abbrev capEndCost : Nat := 2
abbrev capEntryCost : Nat := 2

theorem cap_loop_total (i n pos : UInt64) (l : L) (pkg sl so : UInt64) :
    ∃ v, validationView v = validationView l ∧
      Both (fun f => capLoop f i n pos l pkg sl so)
        (fun f => «$block_check_caps_1$fuel» f i n pos l pkg sl so) ((), v) := by
  by_cases lt : i < n
  · have before : i.toNat < n.toNat := lt
    have step := successor lt
    obtain ⟨valid, decision⟩ := capText_total l (id_at l (add pos i))
    obtain ⟨a, ar, ac⟩ := decision.bound
    cases valid
    · obtain ⟨pool, ml, _, report⟩ :=
        quote_report l invalidCapability pkg so sl invalidCapPrefix (id_at l (add pos i)) closeQuote
      obtain ⟨d, dr, dc⟩ := report.bound
      unfold invalidCapability invalidCapPrefix closeQuote at dr dc
      let next := { l with pool, diags := l.diags.push (diagnostic invalidCapability pkg so sl (mark l) ml) }
      obtain ⟨v, frame, rest⟩ := cap_loop_total (i + 1) n pos next pkg sl so
      obtain ⟨e, er, ec⟩ := rest.bound
      let k := a + d + e
      refine ⟨v, frame, ⟨k + 1, fun f => ?_⟩, k + capStepCost, fun f => ?_⟩
      · specialize ar (f + k) (by unfold k; omega)
        specialize dr (f + k) (by unfold k; omega)
        rw [← Nat.add_assoc, capLoop]
        simp only [opencaps1, decide_eq_true lt, ar, dr]
        exact er (f + k) (by unfold k; omega)
      · specialize ac (f + k + capReadOffset) (by unfold k; omega)
        specialize dc (f + k + capReportOffset) (by unfold k; omega)
        unfold capReadOffset at ac
        unfold capReportOffset at dc
        rw [← Nat.add_assoc]
        simp only [«$block_check_caps_1$fuel», «$block_check_caps_2$fuel», «$block_check_caps_4$fuel»,
          «$block_check_caps_6$fuel», «$block_check_caps_7$fuel», decide_eq_true lt, ac, dc, Bind.bind, Option.bind]
        exact ec (f + k) (by unfold k; omega)
    · obtain ⟨v, frame, rest⟩ := cap_loop_total (i + 1) n pos l pkg sl so
      obtain ⟨e, er, ec⟩ := rest.bound
      let k := a + e
      refine ⟨v, frame, ⟨k + 1, fun f => ?_⟩, k + capStepCost, fun f => ?_⟩
      · specialize ar (f + k) (by unfold k; omega)
        rw [← Nat.add_assoc, capLoop]
        simp only [opencaps1, decide_eq_true lt, ar]
        exact er (f + k) (by unfold k; omega)
      · specialize ac (f + k + capReadOffset) (by unfold k; omega)
        unfold capReadOffset at ac
        rw [← Nat.add_assoc]
        simp only [«$block_check_caps_1$fuel», «$block_check_caps_2$fuel», «$block_check_caps_5$fuel»,
          «$block_check_caps_6$fuel», «$block_check_caps_7$fuel», decide_eq_true lt, ac, Bind.bind, Option.bind]
        exact ec (f + k) (by unfold k; omega)
  · refine ⟨l, rfl, ⟨1, fun f => ?_⟩, capEndCost, fun f => ?_⟩
    · rw [capLoop]
      simp only [opencaps1, decide_eq_false lt] <;> rfl
    · simp only [«$block_check_caps_1$fuel», «$block_check_caps_3$fuel», decide_eq_false lt] <;> rfl
termination_by n.toNat - i.toNat
decreasing_by all_goals omega

theorem cap_total (l : L) (pos n pkg so sl : UInt64) :
    ∃ v, validationView v = validationView l ∧
      Both (fun f => capCode f l pos n pkg so sl)
        (fun f => «check_caps$fuel» f l pos n pkg so sl) ((), v) := by
  obtain ⟨v, frame, code, j, check⟩ := cap_loop_total 0 n pos l pkg sl so
  refine ⟨v, frame, code, j + capEntryCost, fun f => ?_⟩
  rw [← Nat.add_assoc]
  exact check f

end

section


-- The feature loop's three inner traversals all return to that same loop.
-- Bind them together so a back edge consumes one unit of executable fuel.
abbrev ManifestScan := UInt64 → UInt64 → Man → UInt64 → L → Unit × L
abbrev ReferenceScan := UInt64 → UInt64 → UInt64 → UInt64 →
  Feat → UInt64 → UInt64 → Man → UInt64 → L → Unit × L

structure FeatureChecks where
  features : ManifestScan
  dependencies : ReferenceScan
  nested : ReferenceScan
  systems : ReferenceScan

def checkFeatures : Nat → FeatureChecks
  | 0 =>
    let empty : ReferenceScan := fun _ _ _ _ _ _ _ _ _ _ => default
    ⟨default, empty, empty, empty⟩
  | f + 1 =>
    let prev := checkFeatures f
    ⟨openmanifest18 (featureNameCode f) (emitIdentity f) (capCode f) prev.dependencies,
     openmanifest24 (findDepCode f) (emitQuoted f) prev.dependencies prev.nested,
     openmanifest31 (findFeatCode f) (emitQuoted f) prev.nested prev.systems,
     openmanifest38 (systemNameCode f) (emitQuoted f) prev.systems prev.features⟩

def Checked (b : L) (run : Nat → Unit × L) (proof : Nat → Option (Unit × L)) :=
  ∃ v, validationView v = validationView b ∧ Both run proof ((), v)

def checkedFeatures (i n : UInt64) (m : Man) (pkg : UInt64) (b : L) :=
  Checked b (fun f => (checkFeatures f).features i n m pkg b)
    (fun f => «$block_check_manifest_18$fuel» f i n m pkg b)

def checkedDependencies (i n j endIx : UInt64) (row : Feat) (so sl : UInt64)
    (m : Man) (pkg : UInt64) (b : L) :=
  Checked b (fun f => (checkFeatures f).dependencies i n j endIx row so sl m pkg b)
    (fun f => «$block_check_manifest_24$fuel» f i n j endIx row so sl m pkg b)

def checkedNested (i n j endIx : UInt64) (row : Feat) (so sl : UInt64)
    (m : Man) (pkg : UInt64) (b : L) :=
  Checked b (fun f => (checkFeatures f).nested i n j endIx row so sl m pkg b)
    (fun f => «$block_check_manifest_31$fuel» f i n j endIx row so sl m pkg b)

def checkedSystems (i n j endIx : UInt64) (row : Feat) (so sl : UInt64)
    (m : Man) (pkg : UInt64) (b : L) :=
  Checked b (fun f => (checkFeatures f).systems i n j endIx row so sl m pkg b)
    (fun f => «$block_check_manifest_38$fuel» f i n j endIx row so sl m pkg b)

end

section


abbrev systemBad : UInt64 := 6
abbrev systemExpected := "expected native name followed by a SemVer requirement: '"
abbrev systemStepCost : Nat := 7
abbrev systemReadOffset : Nat := 4
abbrev systemReportOffset : Nat := 2
abbrev systemExitCost : Nat := 3

theorem checked_systems (i n j endIx : UInt64) (row : Feat) (so sl : UInt64)
    (m : Man) (pkg : UInt64) (b : L) (resume : ∀ l, checkedFeatures (i + 1) n m pkg l) :
    checkedSystems i n j endIx row so sl m pkg b := by
  by_cases lt : j < endIx
  · have before : j.toNat < endIx.toNat := lt
    have step := successor lt
    cases ok : (sys b (add row.sys_at j)).ok
    · obtain ⟨pool, ml, _, report⟩ :=
        quote_report b systemBad pkg so sl systemExpected (sys b (add row.sys_at j)).raw closeQuote
      let v := { b with pool, diags := b.diags.push (diagnostic systemBad pkg so sl (mark b) ml) }
      obtain ⟨out, done, rest⟩ := checked_systems i n (j + 1) endIx row so sl m pkg v resume
      obtain ⟨d, dr, dc⟩ := report.bound
      unfold systemBad systemExpected closeQuote at dr dc
      obtain ⟨z, zr, zc⟩ := rest.bound
      let k := d + z
      refine ⟨out, done, ⟨k + 1, fun f => ?_⟩, k + systemStepCost, fun f => ?_⟩
      · specialize dr (f + k) (by unfold k; omega)
        rw [← Nat.add_assoc, checkFeatures]
        simp only [openmanifest38, decide_eq_true lt, ok, dr]
        exact zr (f + k) (by unfold k; omega)
      · specialize dc (f + k + systemReportOffset) (by unfold k; omega)
        unfold systemReportOffset at dc
        rw [← Nat.add_assoc]
        simp only [«$block_check_manifest_38$fuel», «$block_check_manifest_39$fuel»,
            «$block_check_manifest_41$fuel», «$block_check_manifest_43$fuel»,
            «$block_check_manifest_44$fuel», «$block_check_manifest_46$fuel»,
            «$block_check_manifest_47$fuel», decide_eq_true lt, ok, dc, Bind.bind, Option.bind]
        exact zc (f + k) (by unfold k; omega)
    · obtain ⟨valid, decision⟩ := systemName_total b (sys b (add row.sys_at j)).name
      cases valid
      · obtain ⟨pool, ml, _, report⟩ :=
          quote_report b systemBad pkg so sl systemExpected (sys b (add row.sys_at j)).raw closeQuote
        let v := { b with pool, diags := b.diags.push (diagnostic systemBad pkg so sl (mark b) ml) }
        obtain ⟨out, done, rest⟩ := checked_systems i n (j + 1) endIx row so sl m pkg v resume
        obtain ⟨a, ar, ac⟩ := decision.bound
        obtain ⟨d, dr, dc⟩ := report.bound
        unfold systemBad systemExpected closeQuote at dr dc
        obtain ⟨z, zr, zc⟩ := rest.bound
        let k := a + d + z
        refine ⟨out, done, ⟨k + 1, fun f => ?_⟩, k + systemStepCost, fun f => ?_⟩
        · specialize ar (f + k) (by unfold k; omega)
          specialize dr (f + k) (by unfold k; omega)
          rw [← Nat.add_assoc, checkFeatures]
          simp only [openmanifest38, decide_eq_true lt, ok, ar, dr]
          exact zr (f + k) (by unfold k; omega)
        · specialize ac (f + k + systemReadOffset) (by unfold k; omega)
          unfold systemReadOffset at ac
          specialize dc (f + k + systemReportOffset) (by unfold k; omega)
          unfold systemReportOffset at dc
          rw [← Nat.add_assoc]
          simp only [«$block_check_manifest_38$fuel», «$block_check_manifest_39$fuel»,
              «$block_check_manifest_42$fuel», «$block_check_manifest_43$fuel»,
              «$block_check_manifest_44$fuel», «$block_check_manifest_46$fuel»,
              «$block_check_manifest_47$fuel», decide_eq_true lt, ok, ac, dc, Bind.bind, Option.bind]
          exact zc (f + k) (by unfold k; omega)
      · obtain ⟨out, done, rest⟩ := checked_systems i n (j + 1) endIx row so sl m pkg b resume
        obtain ⟨a, ar, ac⟩ := decision.bound
        obtain ⟨z, zr, zc⟩ := rest.bound
        let k := a + z
        refine ⟨out, done, ⟨k + 1, fun f => ?_⟩, k + systemStepCost, fun f => ?_⟩
        · specialize ar (f + k) (by unfold k; omega)
          rw [← Nat.add_assoc, checkFeatures]
          simp only [openmanifest38, decide_eq_true lt, ok, ar]
          exact zr (f + k) (by unfold k; omega)
        · specialize ac (f + k + systemReadOffset) (by unfold k; omega)
          unfold systemReadOffset at ac
          rw [← Nat.add_assoc]
          simp only [«$block_check_manifest_38$fuel», «$block_check_manifest_39$fuel»,
              «$block_check_manifest_42$fuel», «$block_check_manifest_43$fuel»,
              «$block_check_manifest_45$fuel», «$block_check_manifest_46$fuel»,
              «$block_check_manifest_47$fuel», decide_eq_true lt, ok, ac, Bind.bind, Option.bind]
          exact zc (f + k) (by unfold k; omega)
  · obtain ⟨out, done, rest⟩ := resume b
    obtain ⟨z, zr, zc⟩ := rest.bound
    let k := z
    refine ⟨out, done, ⟨k + 1, fun f => ?_⟩, k + systemExitCost, fun f => ?_⟩
    · rw [← Nat.add_assoc, checkFeatures]
      simp only [openmanifest38, decide_eq_false lt]
      exact zr (f + k) (by unfold k; omega)
    · rw [← Nat.add_assoc]
      simp only [«$block_check_manifest_38$fuel», «$block_check_manifest_40$fuel»,
          «$block_check_manifest_48$fuel», decide_eq_false lt]
      exact zc (f + k) (by unfold k; omega)
termination_by endIx.toNat - j.toNat
decreasing_by all_goals omega

end

section


abbrev refReadOffset : Nat := 3
abbrev refReportOffset : Nat := 2
abbrev refStepCost : Nat := 5
abbrev refExitCost : Nat := 2

abbrev unknownSub : UInt64 := 4
abbrev nestedPrefix := "feature refers to unknown feature '"

theorem checked_nested (i n j endIx : UInt64) (row : Feat) (so sl : UInt64)
    (m : Man) (pkg : UInt64) (b : L) (resume : ∀ l, checkedFeatures (i + 1) n m pkg l) :
    checkedNested i n j endIx row so sl m pkg b := by
  by_cases lt : j < endIx
  · have before : j.toNat < endIx.toNat := lt
    have step := successor lt
    obtain ⟨result, decision⟩ := findFeat_total b m (id_at b (add row.sub_at j))
    cases missing : result == Vesper.none
    · obtain ⟨out, done, rest⟩ := checked_nested i n (j + 1) endIx row so sl m pkg b resume
      obtain ⟨a, ar, ac⟩ := decision.bound
      obtain ⟨z, zr, zc⟩ := rest.bound
      let k := a + z
      refine ⟨out, done, ⟨k + 1, fun f => ?_⟩, k + refStepCost, fun f => ?_⟩
      · specialize ar (f + k) (by unfold k; omega)
        rw [← Nat.add_assoc, checkFeatures]
        simp only [openmanifest31, decide_eq_true lt, ar, missing]
        exact zr (f + k) (by unfold k; omega)
      · specialize ac (f + k + refReadOffset) (by unfold k; omega)
        unfold refReadOffset at ac
        rw [← Nat.add_assoc]
        simp only [«$block_check_manifest_31$fuel», «$block_check_manifest_32$fuel»,
            «$block_check_manifest_35$fuel», «$block_check_manifest_36$fuel»,
            «$block_check_manifest_37$fuel», decide_eq_true lt, ac, missing, Bind.bind, Option.bind]
        exact zc (f + k) (by unfold k; omega)
    · obtain ⟨pool, ml, _, report⟩ :=
        quote_report b unknownSub pkg so sl nestedPrefix (id_at b (add row.sub_at j)) closeQuote
      let v := { b with pool, diags := b.diags.push (diagnostic unknownSub pkg so sl (mark b) ml) }
      obtain ⟨out, done, rest⟩ := checked_nested i n (j + 1) endIx row so sl m pkg v resume
      obtain ⟨a, ar, ac⟩ := decision.bound
      obtain ⟨d, dr, dc⟩ := report.bound
      unfold unknownSub nestedPrefix closeQuote at dr dc
      obtain ⟨z, zr, zc⟩ := rest.bound
      let k := a + d + z
      refine ⟨out, done, ⟨k + 1, fun f => ?_⟩, k + refStepCost, fun f => ?_⟩
      · specialize ar (f + k) (by unfold k; omega)
        specialize dr (f + k) (by unfold k; omega)
        rw [← Nat.add_assoc, checkFeatures]
        simp only [openmanifest31, decide_eq_true lt, ar, missing, dr]
        exact zr (f + k) (by unfold k; omega)
      · specialize ac (f + k + refReadOffset) (by unfold k; omega)
        unfold refReadOffset at ac
        specialize dc (f + k + refReportOffset) (by unfold k; omega)
        unfold refReportOffset at dc
        rw [← Nat.add_assoc]
        simp only [«$block_check_manifest_31$fuel», «$block_check_manifest_32$fuel»,
            «$block_check_manifest_34$fuel», «$block_check_manifest_36$fuel»,
            «$block_check_manifest_37$fuel», decide_eq_true lt, ac, missing, dc, Bind.bind, Option.bind]
        exact zc (f + k) (by unfold k; omega)
  · obtain ⟨out, done, rest⟩ := checked_systems i n 0 row.sys_n row so sl m pkg b resume
    obtain ⟨z, zr, zc⟩ := rest.bound
    let k := z
    refine ⟨out, done, ⟨k + 1, fun f => ?_⟩, k + refExitCost, fun f => ?_⟩
    · rw [← Nat.add_assoc, checkFeatures]
      simp only [openmanifest31, decide_eq_false lt]
      exact zr (f + k) (by unfold k; omega)
    · rw [← Nat.add_assoc]
      simp only [«$block_check_manifest_31$fuel», «$block_check_manifest_33$fuel», decide_eq_false lt]
      exact zc (f + k) (by unfold k; omega)
termination_by endIx.toNat - j.toNat
decreasing_by all_goals omega

abbrev undeclaredDep : UInt64 := 5
abbrev dependenciesPrefix := "feature refers to undeclared dependency "

theorem checked_dependencies (i n j endIx : UInt64) (row : Feat) (so sl : UInt64)
    (m : Man) (pkg : UInt64) (b : L) (resume : ∀ l, checkedFeatures (i + 1) n m pkg l) :
    checkedDependencies i n j endIx row so sl m pkg b := by
  by_cases lt : j < endIx
  · have before : j.toNat < endIx.toNat := lt
    have step := successor lt
    obtain ⟨result, decision⟩ := findDep_total b m (id_at b (add row.deps_at j))
    cases missing : result == Vesper.none
    · obtain ⟨out, done, rest⟩ := checked_dependencies i n (j + 1) endIx row so sl m pkg b resume
      obtain ⟨a, ar, ac⟩ := decision.bound
      obtain ⟨z, zr, zc⟩ := rest.bound
      let k := a + z
      refine ⟨out, done, ⟨k + 1, fun f => ?_⟩, k + refStepCost, fun f => ?_⟩
      · specialize ar (f + k) (by unfold k; omega)
        rw [← Nat.add_assoc, checkFeatures]
        simp only [openmanifest24, decide_eq_true lt, ar, missing]
        exact zr (f + k) (by unfold k; omega)
      · specialize ac (f + k + refReadOffset) (by unfold k; omega)
        unfold refReadOffset at ac
        rw [← Nat.add_assoc]
        simp only [«$block_check_manifest_24$fuel», «$block_check_manifest_25$fuel»,
            «$block_check_manifest_28$fuel», «$block_check_manifest_29$fuel»,
            «$block_check_manifest_30$fuel», decide_eq_true lt, ac, missing, Bind.bind, Option.bind]
        exact zc (f + k) (by unfold k; omega)
    · obtain ⟨pool, ml, _, report⟩ :=
        quote_report b undeclaredDep pkg so sl dependenciesPrefix (id_at b (add row.deps_at j)) ""
      let v := { b with pool, diags := b.diags.push (diagnostic undeclaredDep pkg so sl (mark b) ml) }
      obtain ⟨out, done, rest⟩ := checked_dependencies i n (j + 1) endIx row so sl m pkg v resume
      obtain ⟨a, ar, ac⟩ := decision.bound
      obtain ⟨d, dr, dc⟩ := report.bound
      unfold undeclaredDep dependenciesPrefix at dr dc
      obtain ⟨z, zr, zc⟩ := rest.bound
      let k := a + d + z
      refine ⟨out, done, ⟨k + 1, fun f => ?_⟩, k + refStepCost, fun f => ?_⟩
      · specialize ar (f + k) (by unfold k; omega)
        specialize dr (f + k) (by unfold k; omega)
        rw [← Nat.add_assoc, checkFeatures]
        simp only [openmanifest24, decide_eq_true lt, ar, missing, dr]
        exact zr (f + k) (by unfold k; omega)
      · specialize ac (f + k + refReadOffset) (by unfold k; omega)
        unfold refReadOffset at ac
        specialize dc (f + k + refReportOffset) (by unfold k; omega)
        unfold refReportOffset at dc
        rw [← Nat.add_assoc]
        simp only [«$block_check_manifest_24$fuel», «$block_check_manifest_25$fuel»,
            «$block_check_manifest_27$fuel», «$block_check_manifest_29$fuel»,
            «$block_check_manifest_30$fuel», decide_eq_true lt, ac, missing, dc, Bind.bind, Option.bind]
        exact zc (f + k) (by unfold k; omega)
  · obtain ⟨out, done, rest⟩ := checked_nested i n 0 row.sub_n row so sl m pkg b resume
    obtain ⟨z, zr, zc⟩ := rest.bound
    let k := z
    refine ⟨out, done, ⟨k + 1, fun f => ?_⟩, k + refExitCost, fun f => ?_⟩
    · rw [← Nat.add_assoc, checkFeatures]
      simp only [openmanifest24, decide_eq_false lt]
      exact zr (f + k) (by unfold k; omega)
    · rw [← Nat.add_assoc]
      simp only [«$block_check_manifest_24$fuel», «$block_check_manifest_26$fuel», decide_eq_false lt]
      exact zc (f + k) (by unfold k; omega)
termination_by endIx.toNat - j.toNat
decreasing_by all_goals omega

end

section


abbrev badFeature : UInt64 := 3
abbrev badFeatureMessage := "invalid feature name"
abbrev featureDecisionOffset : Nat := 2
abbrev featureStepCost : Nat := 4
abbrev featureExitCost : Nat := 2

theorem checked_features (i n : UInt64) (m : Man) (pkg : UInt64) (b : L) :
    checkedFeatures i n m pkg b := by
  by_cases lt : i < n
  · have before : i.toNat < n.toNat := lt
    have step := successor lt
    obtain ⟨valid, decision⟩ := featureName_total b (feat b (add m.feat_at i)).name
    cases valid
    · let row := (feat b (add m.feat_at i))
      let so := soff b row.name
      let sl := slen b row.name
      obtain ⟨pool, ml, _, report⟩ := identity_report b badFeature pkg row.name badFeatureMessage
      let v := { b with pool, diags := b.diags.push (diagnostic badFeature pkg so sl (mark b) ml) }
      obtain ⟨w, frame, scan⟩ := cap_total v row.eff_at row.eff_n pkg so sl
      obtain ⟨out, done, rest⟩ := checked_dependencies i n 0 row.deps_n row so sl m pkg w
        (fun l => checked_features (i + 1) n m pkg l)
      obtain ⟨a, ar, ac⟩ := decision.bound
      obtain ⟨d, dr, dc⟩ := report.bound
      unfold badFeature badFeatureMessage row at dr dc
      obtain ⟨e, er, ec⟩ := scan.bound
      unfold v so sl row badFeature at er ec
      obtain ⟨z, zr, zc⟩ := rest.bound
      let k := a + d + e + z
      refine ⟨out, done.trans frame, ⟨k + 1, fun f => ?_⟩, k + featureStepCost, fun f => ?_⟩
      · specialize ar (f + k) (by unfold k; omega)
        specialize dr (f + k) (by unfold k; omega)
        specialize er (f + k) (by unfold k; omega)
        rw [← Nat.add_assoc, checkFeatures]
        simp only [openmanifest18, decide_eq_true lt, ar, dr, er]
        exact zr (f + k) (by unfold k; omega)
      · specialize ac (f + k + featureDecisionOffset) (by unfold k; omega)
        unfold featureDecisionOffset at ac
        specialize dc (f + k + 1) (by unfold k; omega)
        specialize ec (f + k) (by unfold k; omega)
        rw [← Nat.add_assoc]
        simp only [«$block_check_manifest_18$fuel», «$block_check_manifest_19$fuel»,
            «$block_check_manifest_21$fuel», «$block_check_manifest_23$fuel», decide_eq_true lt, ac, dc,
            ec, Bind.bind, Option.bind]
        exact zc (f + k) (by unfold k; omega)
    · let row := (feat b (add m.feat_at i))
      let so := soff b row.name
      let sl := slen b row.name
      obtain ⟨w, frame, scan⟩ := cap_total b row.eff_at row.eff_n pkg so sl
      obtain ⟨out, done, rest⟩ := checked_dependencies i n 0 row.deps_n row so sl m pkg w
        (fun l => checked_features (i + 1) n m pkg l)
      obtain ⟨a, ar, ac⟩ := decision.bound
      obtain ⟨e, er, ec⟩ := scan.bound
      unfold so sl row at er ec
      obtain ⟨z, zr, zc⟩ := rest.bound
      let k := a + e + z
      refine ⟨out, done.trans frame, ⟨k + 1, fun f => ?_⟩, k + featureStepCost, fun f => ?_⟩
      · specialize ar (f + k) (by unfold k; omega)
        specialize er (f + k) (by unfold k; omega)
        rw [← Nat.add_assoc, checkFeatures]
        simp only [openmanifest18, decide_eq_true lt, ar, er]
        exact zr (f + k) (by unfold k; omega)
      · specialize ac (f + k + featureDecisionOffset) (by unfold k; omega)
        unfold featureDecisionOffset at ac
        specialize ec (f + k) (by unfold k; omega)
        rw [← Nat.add_assoc]
        simp only [«$block_check_manifest_18$fuel», «$block_check_manifest_19$fuel»,
            «$block_check_manifest_22$fuel», «$block_check_manifest_23$fuel», decide_eq_true lt, ac, ec,
            Bind.bind, Option.bind]
        exact zc (f + k) (by unfold k; omega)
  · refine ⟨b, rfl, ⟨1, fun f => ?_⟩, featureExitCost, fun f => ?_⟩
    · rw [checkFeatures]
      simp only [openmanifest18, decide_eq_false lt] <;> rfl
    · simp only [«$block_check_manifest_18$fuel», «$block_check_manifest_20$fuel»,
        decide_eq_false lt] <;> rfl
termination_by n.toNat - i.toNat
decreasing_by all_goals omega

end

section


def dependencyChecks : Nat → ManifestScan
  | 0 => default
  | f + 1 => openmanifest14 (capCode f) (dependencyChecks f) (checkFeatures f).features

abbrev depCheckCost : Nat := 3
abbrev depExitCost : Nat := 2

theorem checked_dep_caps (i n : UInt64) (m : Man) (pkg : UInt64) (b : L) :
    Checked b (fun f => dependencyChecks f i n m pkg b)
      (fun f => «$block_check_manifest_14$fuel» f i n m pkg b) := by
  by_cases lt : i < n
  · have before : i.toNat < n.toNat := lt
    have step := successor lt
    let row := dep b (add m.dep_at i)
    obtain ⟨v, frame, scan⟩ :=
      cap_total b row.eff_at row.eff_n pkg (soff b row.name) (slen b row.name)
    obtain ⟨out, done, rest⟩ := checked_dep_caps (i + 1) n m pkg v
    obtain ⟨a, ar, ac⟩ := scan.bound
    unfold row at ar ac
    obtain ⟨z, zr, zc⟩ := rest.bound
    let k := a + z
    refine ⟨out, done.trans frame, ⟨k + 1, fun f => ?_⟩, k + depCheckCost, fun f => ?_⟩
    · specialize ar (f + k) (by unfold k; omega)
      rw [← Nat.add_assoc, dependencyChecks]
      simp only [openmanifest14, decide_eq_true lt, ar]
      exact zr (f + k) (by unfold k; omega)
    · specialize ac (f + k + 1) (by unfold k; omega)
      rw [← Nat.add_assoc]
      simp only [«$block_check_manifest_14$fuel», «$block_check_manifest_15$fuel»,
          «$block_check_manifest_17$fuel», decide_eq_true lt, ac, Bind.bind, Option.bind]
      exact zc (f + k) (by unfold k; omega)
  · obtain ⟨out, done, rest⟩ := checked_features 0 m.feat_n m pkg b
    obtain ⟨z, zr, zc⟩ := rest.bound
    let k := z
    refine ⟨out, done, ⟨k + 1, fun f => ?_⟩, k + depExitCost, fun f => ?_⟩
    · rw [← Nat.add_assoc, dependencyChecks]
      simp only [openmanifest14, decide_eq_false lt]
      exact zr (f + k) (by unfold k; omega)
    · rw [← Nat.add_assoc]
      simp only [«$block_check_manifest_14$fuel», «$block_check_manifest_16$fuel», decide_eq_false lt]
      exact zc (f + k) (by unfold k; omega)
termination_by n.toNat - i.toNat
decreasing_by omega

end

section


def pathChecks : Nat → UInt64 → UInt64 → Man → UInt64 → UInt64 → UInt64 → L → Unit × L
  | 0 => fun _ _ _ _ _ _ _ => default
  | f + 1 => openmanifest7 (pathTextCode f) (emitQuoted f) (pathChecks f) (dependencyChecks f)

abbrev badBuild : UInt64 := 2
abbrev pathExpected := "build input path must be relative and traversal-free: '"
abbrev pathStepCost : Nat := 5
abbrev pathReadOffset : Nat := 3
abbrev pathReportOffset : Nat := 2
abbrev pathExitCost : Nat := 3

theorem checked_paths (i n : UInt64) (m : Man) (so sl pkg : UInt64) (b : L) :
    Checked b (fun f => pathChecks f i n m so sl pkg b)
      (fun f => «$block_check_manifest_7$fuel» f i n m so sl pkg b) := by
  by_cases lt : i < n
  · have before : i.toNat < n.toNat := lt
    have step := successor lt
    obtain ⟨valid, decision⟩ := pathText_total b (id_at b (add m.path_at i))
    cases valid
    · obtain ⟨pool, ml, _, report⟩ :=
        quote_report b badBuild pkg so sl pathExpected (id_at b (add m.path_at i)) closeQuote
      let v := { b with pool, diags := b.diags.push (diagnostic badBuild pkg so sl (mark b) ml) }
      obtain ⟨out, done, rest⟩ := checked_paths (i + 1) n m so sl pkg v
      obtain ⟨a, ar, ac⟩ := decision.bound
      obtain ⟨d, dr, dc⟩ := report.bound
      unfold badBuild pathExpected closeQuote at dr dc
      obtain ⟨z, zr, zc⟩ := rest.bound
      let k := a + d + z
      refine ⟨out, done, ⟨k + 1, fun f => ?_⟩, k + pathStepCost, fun f => ?_⟩
      · specialize ar (f + k) (by unfold k; omega)
        specialize dr (f + k) (by unfold k; omega)
        rw [← Nat.add_assoc, pathChecks]
        simp only [openmanifest7, decide_eq_true lt, ar, dr]
        exact zr (f + k) (by unfold k; omega)
      · specialize ac (f + k + pathReadOffset) (by unfold k; omega)
        unfold pathReadOffset at ac
        specialize dc (f + k + pathReportOffset) (by unfold k; omega)
        unfold pathReportOffset at dc
        rw [← Nat.add_assoc]
        simp only [«$block_check_manifest_7$fuel», «$block_check_manifest_8$fuel»,
            «$block_check_manifest_10$fuel», «$block_check_manifest_12$fuel»,
            «$block_check_manifest_13$fuel», decide_eq_true lt, ac, dc, Bind.bind, Option.bind]
        exact zc (f + k) (by unfold k; omega)
    · obtain ⟨out, done, rest⟩ := checked_paths (i + 1) n m so sl pkg b
      obtain ⟨a, ar, ac⟩ := decision.bound
      obtain ⟨z, zr, zc⟩ := rest.bound
      let k := a + z
      refine ⟨out, done, ⟨k + 1, fun f => ?_⟩, k + pathStepCost, fun f => ?_⟩
      · specialize ar (f + k) (by unfold k; omega)
        rw [← Nat.add_assoc, pathChecks]
        simp only [openmanifest7, decide_eq_true lt, ar]
        exact zr (f + k) (by unfold k; omega)
      · specialize ac (f + k + pathReadOffset) (by unfold k; omega)
        unfold pathReadOffset at ac
        rw [← Nat.add_assoc]
        simp only [«$block_check_manifest_7$fuel», «$block_check_manifest_8$fuel»,
            «$block_check_manifest_11$fuel», «$block_check_manifest_12$fuel»,
            «$block_check_manifest_13$fuel», decide_eq_true lt, ac, Bind.bind, Option.bind]
        exact zc (f + k) (by unfold k; omega)
  · obtain ⟨out, done, rest⟩ := checked_dep_caps 0 m.dep_n m pkg b
    obtain ⟨z, zr, zc⟩ := rest.bound
    let k := z
    refine ⟨out, done, ⟨k + 1, fun f => ?_⟩, k + pathExitCost, fun f => ?_⟩
    · rw [← Nat.add_assoc, pathChecks]
      simp only [openmanifest7, decide_eq_false lt]
      exact zr (f + k) (by unfold k; omega)
    · rw [← Nat.add_assoc]
      simp only [«$block_check_manifest_7$fuel», «$block_check_manifest_9$fuel»,
          «$block_check_manifest_3$fuel», decide_eq_false lt]
      exact zc (f + k) (by unfold k; omega)
termination_by n.toNat - i.toNat
decreasing_by all_goals omega

end

section


def manifestCode (f : Nat) :=
  openmanifest (writeText f) (capCode f) (warning f) (pathChecks f) (dependencyChecks f)

abbrev ceilingSubject := "package.capability_ceiling"
abbrev buildSubject := "build-sandbox"
abbrev networkSubject := "build-sandbox.allow_network"
abbrev networkMessage := "Loom build components have no network authority"
abbrev plainReadOffset : Nat := 2
abbrev sandboxReadOffset : Nat := 3
abbrev plainCost : Nat := 4
abbrev sandboxCost : Nat := 5

theorem manifest_total (b : L) (mi : UInt64) :
    Checked b (fun f => manifestCode f b mi) (fun f => «check_manifest$fuel» f b mi) := by
  let m := man b mi
  obtain ⟨pool, _, before⟩ := write_text b ceilingSubject
  let fresh := { b with pool }
  obtain ⟨v, frame, scan⟩ :=
    cap_total fresh m.ceil_at m.ceil_n m.name (mark b) (since fresh (mark b))
  cases sandbox : (man b mi).sandbox
  · obtain ⟨out, done, rest⟩ := checked_dep_caps 0 m.dep_n m m.name v
    obtain ⟨a, ar, ac⟩ := before.bound
    unfold ceilingSubject at ar ac
    obtain ⟨d, dr, dc⟩ := scan.bound
    unfold m fresh at dr dc
    obtain ⟨z, zr, zc⟩ := rest.bound
    let k := a + d + z
    refine ⟨out, done.trans frame, ⟨k, fun f => ?_⟩, k + plainCost, fun f => ?_⟩
    · specialize ar (f + k) (by unfold k; omega)
      specialize dr (f + k) (by unfold k; omega)
      simp only [manifestCode, openmanifest, ar, dr, sandbox]
      exact zr (f + k) (by unfold k; omega)
    · specialize ac (f + k + plainReadOffset) (by unfold k; omega)
      unfold plainReadOffset at ac
      specialize dc (f + k + plainReadOffset) (by unfold k; omega)
      unfold plainReadOffset at dc
      rw [← Nat.add_assoc]
      simp only [«check_manifest$fuel», «$block_check_manifest_0$fuel», «$block_check_manifest_2$fuel»,
          «$block_check_manifest_3$fuel», ac, dc, sandbox, Bind.bind, Option.bind]
      exact zc (f + k) (by unfold k; omega)
  · cases net : (man b mi).net
    · obtain ⟨p, _, subject⟩ := write_text v buildSubject
      let u := { v with pool := p }
      obtain ⟨out, done, rest⟩ := checked_paths 0 m.path_n m (mark v) (since u (mark v)) m.name u
      obtain ⟨a, ar, ac⟩ := before.bound
      unfold ceilingSubject at ar ac
      obtain ⟨d, dr, dc⟩ := scan.bound
      unfold m fresh at dr dc
      obtain ⟨r, rr, rc⟩ := subject.bound
      unfold buildSubject at rr rc
      obtain ⟨z, zr, zc⟩ := rest.bound
      let k := a + d + r + z
      refine ⟨out, done.trans frame, ⟨k, fun f => ?_⟩, k + sandboxCost, fun f => ?_⟩
      · specialize ar (f + k) (by unfold k; omega)
        specialize dr (f + k) (by unfold k; omega)
        specialize rr (f + k) (by unfold k; omega)
        simp only [manifestCode, openmanifest, ar, dr, sandbox, net, rr]
        exact zr (f + k) (by unfold k; omega)
      · specialize ac (f + k + sandboxReadOffset) (by unfold k; omega)
        unfold sandboxReadOffset at ac
        specialize dc (f + k + sandboxReadOffset) (by unfold k; omega)
        unfold sandboxReadOffset at dc
        specialize rc (f + k) (by unfold k; omega)
        rw [← Nat.add_assoc]
        simp only [«check_manifest$fuel», «$block_check_manifest_0$fuel», «$block_check_manifest_1$fuel»,
            «$block_check_manifest_5$fuel», «$block_check_manifest_6$fuel», ac, dc, sandbox, net, rc,
            Bind.bind, Option.bind]
        exact zc (f + k) (by unfold k; omega)
    · obtain ⟨p, sl, mo, ml, _, message⟩ :=
        warning_report v badBuild m.name networkSubject networkMessage
      let warned := { v with
        pool := p
        diags := v.diags.push (diagnostic badBuild m.name (mark v) sl mo ml) }
      obtain ⟨q, _, subject⟩ := write_text warned buildSubject
      let u := { warned with pool := q }
      obtain ⟨out, done, rest⟩ := checked_paths 0 m.path_n m (mark warned) (since u (mark warned)) m.name u
      obtain ⟨a, ar, ac⟩ := before.bound
      unfold ceilingSubject at ar ac
      obtain ⟨d, dr, dc⟩ := scan.bound
      unfold m fresh at dr dc
      obtain ⟨w, wr, wc⟩ := message.bound
      unfold badBuild networkSubject networkMessage m at wr wc
      obtain ⟨r, rr, rc⟩ := subject.bound
      unfold buildSubject warned badBuild m at rr rc
      obtain ⟨z, zr, zc⟩ := rest.bound
      let k := a + d + w + r + z
      refine ⟨out, done.trans frame, ⟨k, fun f => ?_⟩, k + sandboxCost, fun f => ?_⟩
      · specialize ar (f + k) (by unfold k; omega)
        specialize dr (f + k) (by unfold k; omega)
        specialize wr (f + k) (by unfold k; omega)
        specialize rr (f + k) (by unfold k; omega)
        simp only [manifestCode, openmanifest, ar, dr, sandbox, net, wr, rr]
        exact zr (f + k) (by unfold k; omega)
      · specialize ac (f + k + sandboxReadOffset) (by unfold k; omega)
        unfold sandboxReadOffset at ac
        specialize dc (f + k + sandboxReadOffset) (by unfold k; omega)
        unfold sandboxReadOffset at dc
        specialize wc (f + k + 1) (by unfold k; omega)
        specialize rc (f + k) (by unfold k; omega)
        rw [← Nat.add_assoc]
        simp only [«check_manifest$fuel», «$block_check_manifest_0$fuel», «$block_check_manifest_1$fuel»,
            «$block_check_manifest_4$fuel», «$block_check_manifest_6$fuel», ac, dc, sandbox, net, wc, rc,
            Bind.bind, Option.bind]
        exact zc (f + k) (by unfold k; omega)

end

section


theorem manifest_validates (b : L) : Validates manifestCode b := by
  intro i l _ _
  exact manifest_total l (candidate b i)

theorem validated_packages {b : L} (ok : Candidates b) :
    ∃ v n l, Winners b b.work.size.toUInt64 v ∧ PackageColumns v b.k n l ∧
      (∀ p, p < n → ∃ m, Selected l p m ∧ l.pname[p.toNat]? = some m.name ∧ sw l.pof m.name = p) ∧
      Both (fun f => winnerCode manifestCode f b) (fun f => «select_winners$fuel» f b) ((), v) ∧
      Both (fun f => packageCode f v b.k) (fun f => «package_indices$fuel» f v b.k) (n, l) := by
  exact ordered_packages ok (manifest_validates b)

end

section


def seedLoop : Nat → UInt64 → UInt64 → UInt64 → L → Unit × L
  | 0 => fun _ _ _ _ => default
  | f + 1 => openseed1 (seedLoop f)

def seedCode (f : Nat) := openseed (seedLoop f)

def addWork (b : L) (xs : List UInt64) := { b with work := (b.work.toList ++ xs).toArray }

abbrev seedStepCost : Nat := 5
abbrev seedExitCost : Nat := 2
abbrev seedEntryCost : Nat := 2

theorem seed_loop (i n base : UInt64) (b : L) :
    Both (fun f => seedLoop f i n base b) (fun f => «$block_seed_features_1$fuel» f i n base b)
      ((), addWork b (picked b.frow b.flist base i (n.toNat - i.toNat))) := by
  by_cases lt : i < n
  · have before : i.toNat < n.toNat := lt
    have step := successor lt
    have count : n.toNat - i.toNat = n.toNat - (i + 1).toNat + 1 := by omega
    rw [count, picked]
    cases bit : sbool b.frow (add base i)
    · obtain ⟨⟨k, run⟩, j, check⟩ := seed_loop (i + 1) n base b
      refine ⟨⟨k + 1, fun f => ?_⟩, j + seedStepCost, fun f => ?_⟩
      · rw [← Nat.add_assoc, seedLoop]
        simp only [openseed1, decide_eq_true lt, bit]
        exact run f
      · rw [← Nat.add_assoc]
        simp only [«$block_seed_features_1$fuel», «$block_seed_features_2$fuel»,
          «$block_seed_features_5$fuel», «$block_seed_features_6$fuel», «$block_seed_features_7$fuel»,
          decide_eq_true lt, bit]
        exact check f
    · let v := { b with work := b.work.push (sw b.flist i) }
      have pushed (xs : List UInt64) : addWork b (sw b.flist i :: xs) = addWork v xs := by
        simp [addWork, v]
      simp only [ite_true, pushed]
      obtain ⟨⟨k, run⟩, j, check⟩ := seed_loop (i + 1) n base v
      refine ⟨⟨k + 1, fun f => ?_⟩, j + seedStepCost, fun f => ?_⟩
      · rw [← Nat.add_assoc, seedLoop]
        simp only [openseed1, decide_eq_true lt, bit]
        exact run f
      · rw [← Nat.add_assoc]
        simp only [«$block_seed_features_1$fuel», «$block_seed_features_2$fuel»,
          «$block_seed_features_4$fuel», «$block_seed_features_6$fuel», «$block_seed_features_7$fuel»,
          decide_eq_true lt, bit]
        exact check f
  · have eq : n.toNat - i.toNat = 0 := Nat.sub_eq_zero_of_le (Nat.le_of_not_lt lt)
    simp only [eq, picked, addWork, List.append_nil, Array.toArray_toList]
    refine ⟨⟨1, fun f => ?_⟩, seedExitCost, fun f => ?_⟩
    · rw [seedLoop]
      simp only [openseed1, decide_eq_false lt] <;> rfl
    · simp only [«$block_seed_features_1$fuel», «$block_seed_features_3$fuel», decide_eq_false lt] <;> rfl
termination_by n.toNat - i.toNat
decreasing_by all_goals omega

def seededWork (b : L) (base : UInt64) :=
  { b with work := (picked b.frow b.flist base 0 b.nf.toNat).toArray }

theorem seeded_features (b : L) (base : UInt64) :
    Both (fun f => seedCode f b base) (fun f => «seed_features$fuel» f b base) ((), seededWork b base) := by
  obtain ⟨⟨k, run⟩, j, check⟩ := seed_loop 0 b.nf base { b with work := #[] }
  refine ⟨⟨k, run⟩, j + seedEntryCost, fun f => ?_⟩
  rw [← Nat.add_assoc]
  exact check f

end

section


def featureAt (b : L) (m : Man) (i : UInt64) := feat b (add m.feat_at i)

structure FeatureOrder (b : L) (m : Man) : Prop where
  valid : ∀ i, i < m.feat_n → add m.feat_at i ≠ Vesper.none
  sorted : ∀ i j, i < j → j < m.feat_n → (featureAt b m i).name < (featureAt b m j).name

def featureFound (b : L) (m : Man) (d result : UInt64) :=
  (result ≠ Vesper.none → ∃ i, i < m.feat_n ∧ (featureAt b m i).name = d ∧ add m.feat_at i = result) ∧
  ∀ i, i < m.feat_n → (featureAt b m i).name = d → add m.feat_at i = result

variable {b l : L} {m : Man} {d : UInt64}

theorem feature_order (order : FeatureOrder b m) {i j : UInt64} (li : i < m.feat_n)
    (le : (featureAt b m i).name ≤ (featureAt b m j).name) : i.toNat ≤ j.toNat := by
  apply Nat.le_of_not_lt
  intro rev
  exact Nat.not_lt_of_ge le (order.sorted j i rev li)

theorem feature_search (order : FeatureOrder b m) (same : l.feats = b.feats)
    (fuel : Nat) (lo hi : UInt64) (bound : hi.toNat ≤ m.feat_n.toNat)
    (fits : hi.toNat - lo.toNat < fuel)
    (inside : ∀ i, i < m.feat_n → (featureAt b m i).name = d → lo.toNat ≤ i.toNat ∧ i.toNat < hi.toNat) :
    featureFound b m d (findFeatLoop fuel lo hi l m d) := by
  induction fuel generalizing lo hi with
  | zero => omega
  | succ fuel ih =>
    rw [findFeatLoop]
    by_cases stop : lo ≥ hi
    · have eq : openfindFeat1 (findFeatLoop fuel) lo hi l m d = Vesper.none := by
        simp only [openfindFeat1, decide_eq_true stop] <;> rfl
      rw [eq]
      refine ⟨fun impossible => False.elim (impossible rfl), ?_⟩
      intro i lt hit
      have h := inside i lt hit
      have : hi.toNat ≤ lo.toNat := stop
      omega
    · have lt : lo < hi := UInt64.lt_iff_toNat_lt.mpr (Nat.lt_of_not_ge stop)
      obtain ⟨low, high⟩ := search_bounds lt
      let mid := searchMid lo hi
      have within : mid < m.feat_n := Nat.lt_of_lt_of_le high bound
      have step : (inc mid).toNat = mid.toNat + 1 := successor (UInt64.lt_iff_toNat_lt.mpr high)
      have table : feat l (add m.feat_at mid) = featureAt b m mid := by
        simp only [featureAt, feat, «$block_feat_0», same]
      unfold mid searchMid searchShift searchWordBits at table
      cases test : (featureAt b m mid).name == d
      · have miss : (featureAt b m mid).name ≠ d := by simpa using test
        cases lower : decide ((featureAt b m mid).name < d)
        · have notLt := of_decide_eq_false lower
          unfold mid searchMid searchShift searchWordBits at test lower
          simp only [openfindFeat1, decide_eq_false stop, table, test, lower]
          refine ih lo mid (Nat.le_of_lt within) (by unfold mid; omega) ?_
          intro i lt hit
          refine ⟨(inside i lt hit).1, Nat.lt_of_not_ge ?_⟩
          intro le
          rcases Nat.eq_or_lt_of_le le with eq | before
          · exact miss (by rw [UInt64.toNat_inj.mp eq, hit])
          · exact notLt (hit ▸ order.sorted mid i before lt)
        · have yes := of_decide_eq_true lower
          unfold mid searchMid searchShift searchWordBits at test lower
          simp only [openfindFeat1, decide_eq_false stop, table, test, lower]
          refine ih (inc mid) hi bound (by unfold mid at *; omega) ?_
          intro i lt hit
          refine ⟨?_, (inside i lt hit).2⟩
          rw [step]
          apply Nat.lt_of_not_ge
          intro le
          have wrong := feature_order order within (by rw [hit]; exact UInt64.le_of_lt yes)
          exact miss (by rw [UInt64.toNat_inj.mp (Nat.le_antisymm wrong le), hit])
      · have found := of_decide_eq_true (show decide ((featureAt b m mid).name = d) = true from test)
        unfold mid searchMid searchShift searchWordBits at test
        simp only [openfindFeat1, decide_eq_false stop, table, test]
        change featureFound b m d (add m.feat_at mid)
        refine ⟨fun _ => ⟨mid, within, found, rfl⟩, ?_⟩
        intro i lt hit
        have eq := Nat.le_antisymm
          (feature_order order lt (by rw [hit, found]; exact UInt64.le_refl _))
          (feature_order order within (by rw [hit, found]; exact UInt64.le_refl _))
        rw [UInt64.toNat_inj.mp eq]

theorem feature_lookup (order : FeatureOrder b m) (same : l.feats = b.feats) (d : UInt64) :
    ∃ result, featureFound b m d result ∧ Both (fun f => findFeatCode f l m d)
      (fun f => «find_feat$fuel» f l m d) result := by
  obtain ⟨result, proof⟩ := findFeat_total l m d
  obtain ⟨k, run⟩ := proof.code
  refine ⟨result, ?_, proof⟩
  rw [← run (m.feat_n.toNat + 1)]
  exact feature_search order same _ 0 m.feat_n (Nat.le_refl _) (by omega)
    (fun _ lt _ => ⟨Nat.zero_le _, lt⟩)

end

section


def featureSeed (b : L) (p d : UInt64) :=
  ∃ j, j < b.nf ∧ sbool b.frow (featureSlot b p j) = true ∧ sw b.flist j = d

def subFeature (b : L) (m : Man) (d e : UInt64) :=
  ∃ i, i < m.feat_n ∧ (featureAt b m i).name = d ∧ member b (featInterval false (featureAt b m i)) e

inductive FeaturePath (b : L) (p : UInt64) (m : Man) : UInt64 → Prop
  | start {d} (seed : featureSeed b p d) : FeaturePath b p m d
  | step {d e} (path : FeaturePath b p m d) (edge : subFeature b m d e) : FeaturePath b p m e

structure ExpansionInputs (b : L) (p : UInt64) (m : Man) : Prop where
  order : FeatureOrder b m
  defaults : FeatureSpan b p (defaultSpan m)
  child : ∀ i, i < m.feat_n → FeatureSpan b p (featInterval false (featureAt b m i))

def expansionView (l : L) := { validationView l with frow := #[], work := #[] }

def featureId (b : L) (d : UInt64) := fx b d < b.nf ∧ sw b.flist (fx b d) = d

structure FeatureList (b : L) (p : UInt64) (m : Man) (l : L) : Prop where
  frame : expansionView l = expansionView b
  size : l.frow.size = b.frow.size
  distinct : l.work.toList.Nodup
  valid : ∀ d, d ∈ l.work.toList → featureId b d
  start : ∀ d, featureSeed b p d → d ∈ l.work.toList
  path : ∀ d, d ∈ l.work.toList → FeaturePath b p m d
  marked : ∀ j, j < b.nf → (sbool l.frow (featureSlot b p j) = true ↔ sw b.flist j ∈ l.work.toList)
  other : ∀ q j, q < b.np → p ≠ q → j < b.nf →
    sbool l.frow (featureSlot b q j) = sbool b.frow (featureSlot b q j)

variable {b l : L} {m : Man} {p d : UInt64}

theorem feature_seeded (b : L) (p d : UInt64) :
    d ∈ (seededWork b (mul p b.nf)).work.toList ↔ featureSeed b p d := by
  simp only [seededWork, List.toList_toArray, picked_range b.frow b.flist (mul p b.nf) 0 b.nf.toNat (by
      rw [UInt64.toNat_zero, Nat.zero_add]; exact UInt64.toNat_lt b.nf),
    UInt64.toNat_zero, List.mem_map, kept_member, featureSeed, featureSlot, and_assoc]

theorem kept_distinct (present : UInt64 → Bool) (n : UInt64) :
    (kept present 0 n.toNat).Nodup := by
  apply List.Pairwise.filter
  apply List.pairwise_map.mpr
  refine List.Pairwise.imp_of_mem ?_ (List.nodup_range' 1)
  intro i j left right ne eq
  simp only [List.mem_range', Nat.one_mul, Nat.zero_add] at left right
  obtain ⟨_, li, rfl⟩ := left
  obtain ⟨_, lj, rfl⟩ := right
  have h := congrArg UInt64.toNat eq
  rw [show (Nat.toUInt64 _).toNat = _ from Nat.mod_eq_of_lt (Nat.lt_trans li (UInt64.toNat_lt n)),
      show (Nat.toUInt64 _).toNat = _ from Nat.mod_eq_of_lt (Nat.lt_trans lj (UInt64.toNat_lt n))] at h
  exact ne h

theorem feature_list_start (ok : ExpansionInputs b p m) :
    FeatureList b p m (seededWork b (mul p b.nf)) := by
  have inv := ok.defaults.inverse
  refine ⟨rfl, rfl, ?_, ?_, fun d => (feature_seeded b p d).mpr,
    fun d mem => .start ((feature_seeded b p d).mp mem), ?_, fun _ _ _ _ _ => rfl⟩
  · simp only [seededWork, List.toList_toArray, picked_range b.frow b.flist (mul p b.nf) 0 b.nf.toNat (by
      rw [UInt64.toNat_zero, Nat.zero_add]; exact UInt64.toNat_lt b.nf)]
    apply List.pairwise_map.mpr
    refine List.Pairwise.imp_of_mem ?_ (kept_distinct _ _)
    intro i j left right ne eq
    have same := congrArg (fx b) eq
    rw [inv i ((kept_member _ _ _).mp left).1, inv j ((kept_member _ _ _).mp right).1] at same
    exact ne same
  · intro d mem
    obtain ⟨j, lt, _, rfl⟩ := (feature_seeded b p d).mp mem
    unfold featureId
    rw [inv j lt]
    exact ⟨lt, rfl⟩
  · intro j lt
    rw [feature_seeded]
    refine ⟨fun hit => ⟨j, lt, hit, rfl⟩, ?_⟩
    rintro ⟨i, li, hit, eq⟩
    have same := congrArg (fx b) eq
    rw [inv i li, inv j lt] at same
    rwa [← same]

theorem feature_list_bound (list : FeatureList b p m l) : l.work.size ≤ b.nf.toNat := by
  let names := ((List.range' 0 b.nf.toNat).map Nat.toUInt64).map (sw b.flist)
  have subset : l.work.toList ⊆ names := by
    intro d mem
    obtain ⟨lt, eq⟩ := list.valid d mem
    apply List.mem_map.mpr
    refine ⟨fx b d, ?_, eq⟩
    exact List.mem_map.mpr ⟨(fx b d).toNat,
      List.mem_range'.mpr ⟨(fx b d).toNat, lt, by simp⟩, by simp⟩
  simpa [names] using list.distinct.length_le_of_subset subset

end

section


def pushFeature (b : L) (p : UInt64) (l : L) (d : UInt64) :=
  { l with
    frow := (setb l.frow (featureSlot b p (fx b d)) true).2
    work := l.work.push d }

variable {b l : L} {m : Man} {p d : UInt64}

theorem feature_marked (list : FeatureList b p m l) (id : featureId b d) :
    sbool l.frow (featureSlot b p (fx b d)) = true ↔ d ∈ l.work.toList := by
  rw [list.marked _ id.1, id.2]

theorem feature_list_push (ok : ExpansionInputs b p m) (list : FeatureList b p m l)
    (id : featureId b d) (path : FeaturePath b p m d)
    (new : sbool l.frow (featureSlot b p (fx b d)) = false) :
    FeatureList b p m (pushFeature b p l d) := by
  have fresh : d ∉ l.work.toList := by
    intro mem
    have eq := (feature_marked list id).mpr mem
    simp [new] at eq
  have valid := ok.defaults
  have fits : (featureSlot b p (fx b d)).toNat < l.frow.size := by
    obtain ⟨eq, lt⟩ := cell_exact valid.fits valid.inside id.1
    rwa [featureSlot, eq, list.size, valid.length]
  have extra (x : UInt64) : x ∈ (pushFeature b p l d).work.toList ↔ x ∈ l.work.toList ∨ x = d := by
    simp [pushFeature]
  refine ⟨list.frame, (set_size _ _ _).trans list.size, ?_, ?_, ?_, ?_, ?_, ?_⟩
  · simp only [pushFeature, Array.toList_push, List.nodup_append]
    refine ⟨list.distinct, by simp, ?_⟩
    intro x mem y one eq
    have same : y = d := by simpa using one
    exact fresh ((eq.trans same) ▸ mem)
  · intro x mem
    rcases (extra x).mp mem with old | rfl
    · exact list.valid x old
    · exact id
  · exact fun x seed => (extra x).mpr (.inl (list.start x seed))
  · intro x mem
    rcases (extra x).mp mem with old | rfl
    · exact list.path x old
    · exact path
  · intro j lt
    rw [extra]
    change sbool (setb l.frow _ true).2 _ = true ↔ _
    rw [set_read _ _ _ _ fits]
    split
    · rename_i eq
      have same := (feature_slot_eq valid valid.inside id.1 lt eq).2
      rw [← same, id.2]
      simp
    · rename_i ne
      have different : sw b.flist j ≠ d := by
        intro eq
        apply ne
        rw [← eq, valid.inverse j lt]
      simp [list.marked j lt, different]
  · intro q j inside diff lt
    change sbool (setb l.frow _ true).2 _ = _
    rw [set_read _ _ _ _ fits]
    split
    · rename_i equal
      exact False.elim (diff (feature_slot_eq valid inside id.1 lt equal).1)
    · exact list.other q j inside diff lt

theorem feature_tables (list : FeatureList b p m l) (x : UInt64) :
    id_at l x = id_at b x ∧ fx l x = fx b x ∧ feat l x = feat b x := by
  have ids : l.ids = b.ids := congrArg (a₁ := expansionView l) (a₂ := expansionView b) L.ids list.frame
  have names : l.fmap = b.fmap := congrArg (a₁ := expansionView l) (a₂ := expansionView b) L.fmap list.frame
  have rows : l.feats = b.feats := congrArg (a₁ := expansionView l) (a₂ := expansionView b) L.feats list.frame
  simp only [id_at, «$block_id_at_0», fx, «$block_fx_0», feat, «$block_feat_0», ids, names, rows,
    and_self]

end

section


def nestedLoop : Nat → UInt64 → UInt64 → UInt64 → UInt64 → L → Unit × L
  | 0 => fun _ _ _ _ _ => default
  | f + 1 => opennested1 (nestedLoop f)

def nestedCode (f : Nat) := opennested (nestedLoop f)

abbrev nestedStepCost : Nat := 5
abbrev nestedExitCost : Nat := 2
abbrev nestedEntryCost : Nat := 2

variable {b l : L} {m : Man} {p : UInt64} {x : Span}

theorem nested_loop {l : L} (ok : ExpansionInputs b p m) (list : FeatureList b p m l)
    (valid : FeatureSpan b p x) (paths : ∀ d, member b x d → FeaturePath b p m d)
    (i : UInt64) (le : i.toNat ≤ x.count.toNat)
    (seenAll : ∀ d, seen b x i d → d ∈ l.work.toList) :
    ∃ v, FeatureList b p m v ∧ l.work.toList <+: v.work.toList ∧
      (∀ d, member b x d → d ∈ v.work.toList) ∧
      Both (fun f => nestedLoop f i x.count x.start (mul p b.nf) l)
        (fun f => «$block_enqueue_nested_1$fuel» f i x.count x.start (mul p b.nf) l) ((), v) := by
  by_cases lt : i < x.count
  · have before : i.toNat < x.count.toNat := lt
    have step := successor lt
    let d := id_at b (add x.start i)
    have mem : member b x d := ⟨i, lt, span_id valid.packed lt⟩
    have mapped : featureId b d := valid.mapped d mem
    have read := (feature_tables list (add x.start i)).1
    have index := (feature_tables list d).2.1
    unfold d at index
    cases marked : sbool l.frow (featureSlot b p (fx b d))
    · have post := feature_list_push ok list mapped (paths d mem) marked
      have extendsWork : l.work.toList <+: (pushFeature b p l d).work.toList := by
        simp [pushFeature]
      have next : ∀ e, seen b x (i + 1) e → e ∈ (pushFeature b p l d).work.toList := by
        intro e hit
        rcases (span_next valid.packed lt e).mp hit with old | eq
        · exact extendsWork.subset (seenAll e old)
        · rw [← eq]
          simp [pushFeature, d]
      obtain ⟨v, done, kept, all, ⟨k, run⟩, j, check⟩ :=
        nested_loop ok post valid paths (i + 1) (by omega) next
      unfold featureSlot d at marked
      refine ⟨v, done, extendsWork.trans kept, all, ⟨k + 1, fun f => ?_⟩, j + nestedStepCost, fun f => ?_⟩
      · rw [← Nat.add_assoc, nestedLoop]
        simp only [opennested1, decide_eq_true lt, read, index, marked]
        exact run f
      · rw [← Nat.add_assoc]
        simp only [«$block_enqueue_nested_1$fuel», «$block_enqueue_nested_2$fuel»,
          «$block_enqueue_nested_4$fuel», «$block_enqueue_nested_6$fuel», «$block_enqueue_nested_7$fuel»,
          decide_eq_true lt, read, index, marked]
        exact check f
    · have next : ∀ e, seen b x (i + 1) e → e ∈ l.work.toList := by
        intro e hit
        rcases (span_next valid.packed lt e).mp hit with old | eq
        · exact seenAll e old
        · rw [← eq]
          exact (feature_marked list mapped).mp marked
      obtain ⟨v, done, kept, all, ⟨k, run⟩, j, check⟩ :=
        nested_loop ok list valid paths (i + 1) (by omega) next
      unfold featureSlot d at marked
      refine ⟨v, done, kept, all, ⟨k + 1, fun f => ?_⟩, j + nestedStepCost, fun f => ?_⟩
      · rw [← Nat.add_assoc, nestedLoop]
        simp only [opennested1, decide_eq_true lt, read, index, marked]
        exact run f
      · rw [← Nat.add_assoc]
        simp only [«$block_enqueue_nested_1$fuel», «$block_enqueue_nested_2$fuel»,
          «$block_enqueue_nested_5$fuel», «$block_enqueue_nested_6$fuel», «$block_enqueue_nested_7$fuel»,
          decide_eq_true lt, read, index, marked]
        exact check f
  · have eq := UInt64.toNat_inj.mp (Nat.le_antisymm le (Nat.le_of_not_lt lt))
    rw [eq] at seenAll
    refine ⟨l, list, List.prefix_refl _, seenAll, ⟨1, fun f => ?_⟩, nestedExitCost, fun f => ?_⟩
    · rw [nestedLoop]
      simp only [opennested1, decide_eq_false lt] <;> rfl
    · simp only [«$block_enqueue_nested_1$fuel», «$block_enqueue_nested_3$fuel», decide_eq_false lt] <;> rfl
termination_by x.count.toNat - i.toNat
decreasing_by all_goals omega

theorem nested_members (ok : ExpansionInputs b p m) (list : FeatureList b p m l)
    (valid : FeatureSpan b p x) (paths : ∀ d, member b x d → FeaturePath b p m d) :
    ∃ v, FeatureList b p m v ∧ l.work.toList <+: v.work.toList ∧
      (∀ d, member b x d → d ∈ v.work.toList) ∧
      Both (fun f => nestedCode f l (mul p b.nf) x.start x.count)
        (fun f => «enqueue_nested$fuel» f l (mul p b.nf) x.start x.count) ((), v) := by
  obtain ⟨v, done, kept, all, code, j, check⟩ :=
    nested_loop ok list valid paths 0 (Nat.zero_le _) (by simp [seen])
  refine ⟨v, done, kept, all, code, j + nestedEntryCost, fun f => ?_⟩
  rw [← Nat.add_assoc]
  exact check f

end

section


structure FeatureQueue (b : L) (p : UInt64) (m : Man) (i : UInt64) (l : L) : Prop where
  items : FeatureList b p m l
  bound : i.toNat ≤ l.work.size
  closed : ∀ j, j < i → ∀ e, subFeature b m (sw l.work j) e → e ∈ l.work.toList

variable {b l v : L} {m : Man} {p i : UInt64}

theorem feature_work_length (list : FeatureList b p m l) : l.work.size.toUInt64.toNat = l.work.size :=
  Nat.mod_eq_of_lt (Nat.lt_of_le_of_lt (feature_list_bound list) (UInt64.toNat_lt b.nf))

theorem feature_read (l : L) (i : UInt64) (lt : i.toNat < l.work.toList.length) :
    sw l.work i = l.work.toList[i.toNat] := by
  rw [word_read, Array.getElem?_eq_getElem (by simpa using lt)]
  rfl

theorem feature_advance (q : FeatureQueue b p m i l) (lt : i < l.work.size.toUInt64)
    (list : FeatureList b p m v) (kept : l.work.toList <+: v.work.toList)
    (children : ∀ e, subFeature b m (sw l.work i) e → e ∈ v.work.toList) :
    FeatureQueue b p m (inc i) v := by
  have step : (inc i).toNat = i.toNat + 1 := successor lt
  have before : i.toNat < l.work.toList.length := by
    rw [Array.length_toList, ← feature_work_length q.items]
    exact lt
  have longer := kept.length_le
  refine ⟨list, ?_, ?_⟩
  · rw [← Array.length_toList, step]
    omega
  intro j lj e edge
  have limit : j.toNat < (inc i).toNat := lj
  have prev : j.toNat < l.work.toList.length := by omega
  have eq : sw l.work j = sw v.work j := by
    rw [feature_read l j prev, feature_read v j (Nat.lt_of_lt_of_le prev longer)]
    exact kept.getElem prev
  rw [← eq] at edge
  by_cases same : j = i
  · subst j
    exact children e edge
  · rw [← UInt64.toNat_inj] at same
    exact kept.subset (q.closed j (UInt64.lt_iff_toNat_lt.mpr (by omega)) e edge)

theorem feature_complete (q : FeatureQueue b p m i l) (stop : i ≥ l.work.size.toUInt64) (d : UInt64) :
    d ∈ l.work.toList ↔ FeaturePath b p m d := by
  refine ⟨q.items.path d, ?_⟩
  intro path
  induction path with
  | start seed => exact q.items.start _ seed
  | @step d e _ edge mem =>
    obtain ⟨j, lt, eq⟩ := List.mem_iff_getElem.mp mem
    have endIx : l.work.size.toUInt64.toNat ≤ i.toNat := stop
    rw [feature_work_length q.items] at endIx
    have small : j.toUInt64.toNat = j :=
      Nat.mod_eq_of_lt (Nat.lt_trans lt (by
        rw [Array.length_toList]
        exact Nat.lt_of_le_of_lt endIx (UInt64.toNat_lt i)))
    have earlier : j.toUInt64 < i := UInt64.lt_iff_toNat_lt.mpr (by
      rw [small]; rw [Array.length_toList] at lt; omega)
    apply q.closed _ earlier e
    rw [feature_read l j.toUInt64 (by rwa [small])]
    simp only [small, eq]
    exact edge

end

section


abbrev missingFeatureMessage := "requested feature is not declared"

variable {b l : L} {m : Man} {p i fi : UInt64}

theorem feature_children (ok : ExpansionInputs b p m) (q : FeatureQueue b p m i l)
    (lt : i < l.work.size.toUInt64) (found : featureFound b m (sw l.work i) fi) (present : fi ≠ Vesper.none) :
    let f := feat l fi
    ∃ v, FeatureQueue b p m (inc i) v ∧
      Both (fun k => nestedCode k l (mul p b.nf) f.sub_at f.sub_n)
        (fun k => «enqueue_nested$fuel» k l (mul p b.nf) f.sub_at f.sub_n) ((), v) := by
  obtain ⟨j, lj, hit, rfl⟩ := found.1 present
  have picked := (feature_tables q.items (add m.feat_at j)).2.2
  have before : i.toNat < l.work.toList.length := by
    rw [Array.length_toList, ← feature_work_length q.items]
    exact lt
  have current : sw l.work i ∈ l.work.toList := by
    rw [feature_read l i before]
    exact List.getElem_mem _
  have paths : ∀ d, member b (featInterval false (featureAt b m j)) d → FeaturePath b p m d :=
    fun d mem => .step (q.items.path _ current) ⟨j, lj, hit, mem⟩
  obtain ⟨v, list, kept, all, ran⟩ := nested_members ok q.items (ok.child j lj) paths
  rw [picked]
  refine ⟨v, feature_advance q lt list kept ?_, ran⟩
  rintro e ⟨k, lk, equal, mem⟩
  unfold featureAt at mem
  rw [found.2 k lk equal] at mem
  exact all e mem

theorem feature_missing (ok : ExpansionInputs b p m) (q : FeatureQueue b p m i l)
    (lt : i < l.work.size.toUInt64) (found : featureFound b m (sw l.work i) Vesper.none) :
    ∃ v, FeatureQueue b p m (inc i) v ∧
      Both (fun k => emitIdentity k l unknownSub m.name (sw l.work i) missingFeatureMessage)
        (fun k => «emit_id$fuel» k l unknownSub m.name (sw l.work i) missingFeatureMessage) ((), v) := by
  obtain ⟨pool, ml, _, ran⟩ :=
    identity_report l unknownSub m.name (sw l.work i) missingFeatureMessage
  let d := sw l.work i
  let v := { l with
    pool := pool
    diags := l.diags.push (diagnostic unknownSub m.name (soff l d) (slen l d) (mark l) ml) }
  have list : FeatureList b p m v :=
    ⟨q.items.frame, q.items.size, q.items.distinct, q.items.valid, q.items.start,
      q.items.path, q.items.marked, q.items.other⟩
  refine ⟨v, feature_advance q lt list (List.prefix_refl _) ?_, ran⟩
  rintro e ⟨j, lj, hit, _⟩
  exact False.elim (ok.order.valid j lj (found.2 j lj hit))

end

section


def expandLoop : Nat → UInt64 → UInt64 → L → Man → Unit × L
  | 0 => fun _ _ _ _ => default
  | f + 1 => openexpand1 (findFeatCode f) (nestedCode f) (emitIdentity f) (expandLoop f)

def expandCode (f : Nat) := openexpand (requestCode f) (seedCode f) (expandLoop f)

abbrev expandStepCost : Nat := 5
abbrev expandLookupOffset : Nat := 2
abbrev expandExitCost : Nat := 3
abbrev expandEntryCost : Nat := 2

structure Expanded (b : L) (p : UInt64) (m : Man) (v : L) : Prop where
  items : FeatureList b p m v
  exactPaths : ∀ d, d ∈ v.work.toList ↔ FeaturePath b p m d

variable {b : L} {m : Man} {p : UInt64}

theorem expansion_loop (ok : ExpansionInputs b p m) {i : UInt64} {l : L}
    (q : FeatureQueue b p m i l) :
    ∃ v, Expanded b p m v ∧
      Both (fun f => expandLoop f i (mul p b.nf) l m)
        (fun f => «$block_expand_features_1$fuel» f i (mul p b.nf) l m) ((), v) := by
  by_cases stop : i ≥ l.work.size.toUInt64
  · refine ⟨l, ⟨q.items, feature_complete q stop⟩, ⟨1, fun f => ?_⟩, expandExitCost, fun f => ?_⟩
    · rw [expandLoop]
      simp only [openexpand1, decide_eq_true stop] <;> rfl
    · simp only [«$block_expand_features_1$fuel», «$block_expand_features_3$fuel»,
        «$block_expand_features_2$fuel», decide_eq_true stop] <;> rfl
  · have lt : i < l.work.size.toUInt64 := UInt64.lt_iff_toNat_lt.mpr (Nat.lt_of_not_ge stop)
    have before := UInt64.lt_iff_toNat_lt.mp lt
    rw [feature_work_length q.items] at before
    have limit := feature_list_bound q.items
    have step : (inc i).toNat = i.toNat + 1 := successor lt
    have smaller : b.nf.toNat - (inc i).toNat < b.nf.toNat - i.toNat := by omega
    have same := congrArg L.feats q.items.frame
    obtain ⟨fi, found, decision⟩ :=
      feature_lookup ok.order (l := l) same (sw l.work i)
    cases present : fi != Vesper.none
    · have miss : fi = Vesper.none := by simpa using present
      obtain ⟨v, next, report⟩ := feature_missing ok q lt (miss ▸ found)
      obtain ⟨out, done, rest⟩ := expansion_loop ok next
      obtain ⟨a, ar, ac⟩ := decision.bound
      obtain ⟨d, dr, dc⟩ := report.bound
      unfold unknownSub missingFeatureMessage at dr dc
      obtain ⟨z, zr, zc⟩ := rest.bound
      let k := a + d + z
      refine ⟨out, done, ⟨k + 1, fun f => ?_⟩, k + expandStepCost, fun f => ?_⟩
      · specialize ar (f + k) (by unfold k; omega)
        specialize dr (f + k) (by unfold k; omega)
        rw [← Nat.add_assoc, expandLoop]
        simp only [openexpand1, decide_eq_false stop, ar, present, dr]
        exact zr (f + k) (by unfold k; omega)
      · specialize ac (f + k + expandLookupOffset) (by unfold k; omega)
        unfold expandLookupOffset at ac
        specialize dc (f + k + 1) (by unfold k; omega)
        rw [← Nat.add_assoc]
        simp only [«$block_expand_features_1$fuel», «$block_expand_features_4$fuel»,
            «$block_expand_features_5$fuel», «$block_expand_features_8$fuel», «$block_expand_features_9$fuel»,
            decide_eq_false stop, ac, present, dc, Bind.bind, Option.bind]
        exact zc (f + k) (by unfold k; omega)
    · have hit : fi ≠ Vesper.none := by simpa using present
      obtain ⟨v, next, scan⟩ := feature_children ok q lt found hit
      obtain ⟨out, done, rest⟩ := expansion_loop ok next
      obtain ⟨a, ar, ac⟩ := decision.bound
      obtain ⟨d, dr, dc⟩ := scan.bound
      obtain ⟨z, zr, zc⟩ := rest.bound
      let k := a + d + z
      refine ⟨out, done, ⟨k + 1, fun f => ?_⟩, k + expandStepCost, fun f => ?_⟩
      · specialize ar (f + k) (by unfold k; omega)
        specialize dr (f + k) (by unfold k; omega)
        rw [← Nat.add_assoc, expandLoop]
        simp only [openexpand1, decide_eq_false stop, ar, present, dr]
        exact zr (f + k) (by unfold k; omega)
      · specialize ac (f + k + expandLookupOffset) (by unfold k; omega)
        unfold expandLookupOffset at ac
        specialize dc (f + k + 1) (by unfold k; omega)
        rw [← Nat.add_assoc]
        simp only [«$block_expand_features_1$fuel», «$block_expand_features_4$fuel»,
            «$block_expand_features_5$fuel», «$block_expand_features_7$fuel», «$block_expand_features_9$fuel»,
            decide_eq_false stop, ac, present, dc, Bind.bind, Option.bind]
        exact zc (f + k) (by unfold k; omega)
termination_by b.nf.toNat - i.toNat
decreasing_by all_goals exact smaller

theorem adjusted_inputs (ok : ExpansionInputs b p m) {bits : Array Bool} (size : bits.size = b.frow.size) :
    ExpansionInputs { b with frow := bits } p m := by
  have lift {x : Span} (valid : FeatureSpan b p x) : FeatureSpan { b with frow := bits } p x :=
    ⟨⟨valid.packed.extent, valid.packed.limit, valid.packed.targets⟩, valid.inside, valid.fits,
      size.trans valid.length, valid.mapped, valid.inverse⟩
  exact ⟨⟨ok.order.valid, ok.order.sorted⟩, lift ok.defaults, fun i lt => lift (ok.child i lt)⟩

theorem expanded_features (ok : ExpansionInputs b p m) :
    ∃ bits v, requestedFeatures b p (defaultSpan m) bits ∧ Expanded { b with frow := bits } p m v ∧
      Both (fun f => expandCode f b (mul p b.nf) m)
        (fun f => «expand_features$fuel» f b (mul p b.nf) m) ((), v) := by
  obtain ⟨bits, requests, initial⟩ := feature_request ok.defaults
  let x := { b with frow := bits }
  have valid := adjusted_inputs ok requests.1
  have start : FeatureQueue x p m 0 (seededWork x (mul p b.nf)) :=
    ⟨feature_list_start valid, Nat.zero_le _, by simp⟩
  obtain ⟨v, done, rest⟩ := expansion_loop valid start
  obtain ⟨d, dr, dc⟩ := initial.bound
  obtain ⟨a, ar, ac⟩ := (seeded_features x (mul p b.nf)).bound
  obtain ⟨z, zr, zc⟩ := rest.bound
  unfold defaultSpan at dr dc
  unfold x at ar ac
  let k := a + d + z
  refine ⟨bits, v, requests, done, ⟨k, fun f => ?_⟩, k + expandEntryCost, fun f => ?_⟩
  · specialize dr (f + k) (by unfold k; omega)
    specialize ar (f + k) (by unfold k; omega)
    simp only [expandCode, openexpand, dr, ar]
    exact zr (f + k) (by unfold k; omega)
  · specialize dc (f + k) (by unfold k; omega)
    specialize ac (f + k) (by unfold k; omega)
    rw [← Nat.add_assoc]
    simp only [«expand_features$fuel», «$block_expand_features_0$fuel», dc, ac, Bind.bind, Option.bind]
    exact zc (f + k) (by unfold k; omega)

end

section


inductive RequestedPath (b : L) (p : UInt64) (m : Man) : UInt64 → Prop
  | request {d} (seed : featureSeed b p d) : RequestedPath b p m d
  | defaulted {d} (mem : member b (defaultSpan m) d) : RequestedPath b p m d
  | nested {d e} (path : RequestedPath b p m d) (edge : subFeature b m d e) : RequestedPath b p m e

variable {b : L} {m : Man} {p : UInt64} {bits : Array Bool}

theorem paths_after_defaults (ok : ExpansionInputs b p m)
    (reqs : requestedFeatures b p (defaultSpan m) bits) (d : UInt64) :
    FeaturePath { b with frow := bits } p m d ↔ RequestedPath b p m d := by
  constructor
  · intro path
    induction path with
    | start seed =>
      obtain ⟨j, lt, hit, rfl⟩ := seed
      rcases (reqs.2 p j ok.defaults.inside lt).mp hit with old | ⟨_, mem⟩
      · exact .request ⟨j, lt, old, rfl⟩
      · exact .defaulted mem
    | step _ edge prior => exact .nested prior edge
  · intro path
    induction path with
    | request seed =>
      obtain ⟨j, lt, hit, rfl⟩ := seed
      exact .start ⟨j, lt, (reqs.2 p j ok.defaults.inside lt).mpr (.inl hit), rfl⟩
    | @defaulted x mem =>
      obtain ⟨lt, eq⟩ := ok.defaults.mapped x mem
      apply FeaturePath.start
      refine ⟨fx b x, lt, (reqs.2 p _ ok.defaults.inside lt).mpr (.inr ⟨rfl, ?_⟩), eq⟩
      rwa [eq]
    | nested _ edge prior => exact .step prior edge

structure FeatureClosure (b : L) (p : UInt64) (m : Man) (v : L) : Prop where
  frame : expansionView v = expansionView b
  size : v.frow.size = b.frow.size
  distinct : v.work.toList.Nodup
  bound : v.work.size ≤ b.nf.toNat
  queue : ∀ d, d ∈ v.work.toList ↔ RequestedPath b p m d
  row : ∀ j, j < b.nf → (sbool v.frow (featureSlot b p j) = true ↔ RequestedPath b p m (sw b.flist j))
  other : ∀ q j, q < b.np → p ≠ q → j < b.nf →
    sbool v.frow (featureSlot b q j) = sbool b.frow (featureSlot b q j)

theorem visit_features (ok : ExpansionInputs b p m) (selected : Selected b p m) :
    let current := man b (sw b.psel p)
    ∃ v, FeatureClosure b p m v ∧ Both (fun f => expandCode f b (mul p b.nf) current)
      (fun f => «expand_features$fuel» f b (mul p b.nf) current) ((), v) := by
  obtain ⟨bits, v, reqs, done, ran⟩ := expanded_features ok
  have table : man b (sw b.psel p) = m := manifest_read rfl selected
  dsimp only
  rw [table]
  have exactWork (d : UInt64) := (done.exactPaths d).trans (paths_after_defaults ok reqs d)
  refine ⟨v, ⟨done.items.frame, done.items.size.trans reqs.1, done.items.distinct,
    feature_list_bound (b := { b with frow := bits }) done.items, exactWork, ?_, ?_⟩, ran⟩
  · exact fun j lt => (done.items.marked _ lt).trans (exactWork _)
  · intro q j inside diff lt
    have old := done.items.other q j inside diff lt
    change sbool v.frow (featureSlot b q j) = sbool bits (featureSlot b q j) at old
    rw [old]
    have same := reqs.2 q j inside lt
    simp only [diff, false_and, or_false] at same
    exact Bool.eq_iff_iff.mpr same

end

section


theorem prepared_expansion {b l : L} {nf i p : UInt64}
    (h : Prepared b l nf) (size : b.marks.size = b.k.toNat) (valid : UniverseInputs b false)
    (lt : i < b.sel_n) (inside : p < b.np) (fits : b.np.toNat * nf.toNat < UInt64.size)
    (order : FeatureOrder b (man b (add b.sel_at i))) :
    ExpansionInputs (initialized { l with nf := nf } b.np) p (man b (add b.sel_at i)) := by
  let m := man b (add b.sel_at i)
  let v := initialized { l with nf := nf } b.np
  have rows := congrArg L.feats h.features.frame
  change v.feats = b.feats at rows
  have same (j : UInt64) : featureAt v m j = featureAt b m j := by
    simp only [featureAt, feat, «$block_feat_0», rows]
  change ExpansionInputs v p m
  refine ⟨⟨order.valid, ?_⟩, prepared_default h size valid lt inside fits, ?_⟩
  · intro a c left right
    rw [same, same]
    exact order.sorted _ _ left right
  · intro j lj
    rw [same]
    exact prepared_span h size ((valid.manifests i lt).features j lj).1
      (fun _ mem => Or.inl ⟨i, lt, Or.inr (Or.inr ⟨j, lj, Or.inr mem⟩)⟩) inside fits

end

section


def rowBit (bits : Array Bool) (width p j : UInt64) :=
  sbool bits (add (mul p width) j)

structure RowProgress (np width p : UInt64) (initial : Array Bool) (get : UInt64 → Bool)
    (i : UInt64) (bits : Array Bool) : Prop where
  size : bits.size = np.toNat * width.toNat
  atCell : ∀ q j, q < np → j < width →
    rowBit bits width q j = if p = q ∧ j < i then get j else rowBit initial width q j

variable {np width p i : UInt64} {initial bits : Array Bool} {get : UInt64 → Bool}

theorem row_start (size : bits.size = np.toNat * width.toNat) :
    RowProgress np width p bits get 0 bits := by
  exact ⟨size, by simp⟩

theorem row_step (fit : np.toNat * width.toNat < UInt64.size) (inside : p < np)
    (current : RowProgress np width p initial get i bits) (lt : i < width) :
    RowProgress np width p initial get (i + 1) (setb bits (add (mul p width) i) (get i)).2 := by
  have limit : (add (mul p width) i).toNat < bits.size := by
    rw [current.size, (cell_exact fit inside lt).1]
    exact (cell_exact fit inside lt).2
  refine ⟨(set_size _ _ _).trans current.size, ?_⟩
  intro q j lq lj
  have step := successor lt
  unfold rowBit
  rw [set_read _ _ _ _ limit]
  split
  · rename_i eq
    obtain ⟨rfl, rfl⟩ := cell_unique fit inside lq lt lj eq
    have earlier : i < i + 1 := UInt64.lt_iff_toNat_lt.mpr (by omega)
    simp [earlier]
  · rename_i diff
    have same : (p = q ∧ j < i + 1) ↔ (p = q ∧ j < i) := by
      simp only [UInt64.lt_iff_toNat_lt, step]
      constructor
      · rintro ⟨rfl, before⟩
        have ne : i.toNat ≠ j.toNat := fun eq => diff (by rw [UInt64.toNat_inj.mp eq])
        exact ⟨rfl, by omega⟩
      · rintro ⟨rfl, before⟩
        exact ⟨rfl, by omega⟩
    simp only [same]
    exact current.atCell q j lq lj

end

section


abbrev rowStepCost : Nat := 3
abbrev rowExitCost : Nat := 2
abbrev rowEntryCost : Nat := 2

variable {b : L} {p : UInt64}

def saveLoop : Nat → UInt64 → UInt64 → UInt64 → L → Unit × L
  | 0 => fun _ _ _ _ => default
  | f + 1 => opensave1 (saveLoop f)

def saveCode (f : Nat) := opensave (saveLoop f)

theorem save_loop {i : UInt64} {bits : Array Bool} (fit : b.np.toNat * b.nf.toNat < UInt64.size)
    (inside : p < b.np) (le : i.toNat ≤ b.nf.toNat)
    (current : RowProgress b.np b.nf p b.nrow (rowBit b.frow b.nf p) i bits) :
    ∃ out, RowProgress b.np b.nf p b.nrow (rowBit b.frow b.nf p) b.nf out ∧
      Both (fun f => saveLoop f i b.nf (mul p b.nf) { b with nrow := bits })
        (fun f => «$block_save_features_1$fuel» f i b.nf (mul p b.nf) { b with nrow := bits })
        ((), { b with nrow := out }) := by
  by_cases lt : i < b.nf
  · have before : i.toNat < b.nf.toNat := lt
    have step := successor lt
    obtain ⟨out, done, ⟨k, run⟩, j, check⟩ :=
      save_loop fit inside (by omega) (row_step fit inside current lt)
    refine ⟨out, done, ⟨k + 1, fun f => ?_⟩, j + rowStepCost, fun f => ?_⟩
    · rw [← Nat.add_assoc, saveLoop]
      simp only [opensave1, decide_eq_true lt]
      exact run f
    · rw [← Nat.add_assoc]
      simp only [«$block_save_features_1$fuel», «$block_save_features_2$fuel»,
        «$block_save_features_4$fuel», decide_eq_true lt]
      exact check f
  · have eq := UInt64.toNat_inj.mp (Nat.le_antisymm le (Nat.le_of_not_lt lt))
    rw [eq] at current
    refine ⟨bits, current, ⟨1, fun f => ?_⟩, rowExitCost, fun f => ?_⟩
    · rw [saveLoop]
      simp only [opensave1, decide_eq_false lt] <;> rfl
    · simp only [«$block_save_features_1$fuel», «$block_save_features_3$fuel», decide_eq_false lt] <;> rfl
termination_by b.nf.toNat - i.toNat
decreasing_by omega

theorem save_row (fit : b.np.toNat * b.nf.toNat < UInt64.size)
    (inside : p < b.np) (size : b.nrow.size = b.np.toNat * b.nf.toNat) :
    ∃ out, RowProgress b.np b.nf p b.nrow (rowBit b.frow b.nf p) b.nf out ∧
      Both (fun f => saveCode f b (mul p b.nf))
        (fun f => «save_features$fuel» f b (mul p b.nf)) ((), { b with nrow := out }) := by
  obtain ⟨out, done, code, j, check⟩ := save_loop fit inside (Nat.zero_le _) (row_start size)
  refine ⟨out, done, code, j + rowEntryCost, fun f => ?_⟩
  rw [← Nat.add_assoc]
  exact check f

def clearCapsLoop : Nat → UInt64 → UInt64 → UInt64 → L → Unit × L
  | 0 => fun _ _ _ _ => default
  | f + 1 => openclearRow1 (clearCapsLoop f)

def clearCapsCode (f : Nat) := openclearRow (clearCapsLoop f)

theorem clearCaps_loop {i : UInt64} {bits : Array Bool} (fit : b.np.toNat * b.nc.toNat < UInt64.size)
    (inside : p < b.np) (le : i.toNat ≤ b.nc.toNat)
    (current : RowProgress b.np b.nc p b.rrow (fun _ => false) i bits) :
    ∃ out, RowProgress b.np b.nc p b.rrow (fun _ => false) b.nc out ∧
      Both (fun f => clearCapsLoop f i b.nc (mul p b.nc) { b with rrow := bits })
        (fun f => «$block_clear_requirements_1$fuel» f i b.nc (mul p b.nc) { b with rrow := bits })
        ((), { b with rrow := out }) := by
  by_cases lt : i < b.nc
  · have before : i.toNat < b.nc.toNat := lt
    have step := successor lt
    obtain ⟨out, done, ⟨k, run⟩, j, check⟩ :=
      clearCaps_loop fit inside (by omega) (row_step fit inside current lt)
    refine ⟨out, done, ⟨k + 1, fun f => ?_⟩, j + rowStepCost, fun f => ?_⟩
    · rw [← Nat.add_assoc, clearCapsLoop]
      simp only [openclearRow1, decide_eq_true lt]
      exact run f
    · rw [← Nat.add_assoc]
      simp only [«$block_clear_requirements_1$fuel», «$block_clear_requirements_2$fuel»,
        «$block_clear_requirements_4$fuel», decide_eq_true lt]
      exact check f
  · have eq := UInt64.toNat_inj.mp (Nat.le_antisymm le (Nat.le_of_not_lt lt))
    rw [eq] at current
    refine ⟨bits, current, ⟨1, fun f => ?_⟩, rowExitCost, fun f => ?_⟩
    · rw [clearCapsLoop]
      simp only [openclearRow1, decide_eq_false lt] <;> rfl
    · simp only [«$block_clear_requirements_1$fuel», «$block_clear_requirements_3$fuel», decide_eq_false lt] <;> rfl
termination_by b.nc.toNat - i.toNat
decreasing_by omega

theorem clearCaps_row (fit : b.np.toNat * b.nc.toNat < UInt64.size)
    (inside : p < b.np) (size : b.rrow.size = b.np.toNat * b.nc.toNat) :
    ∃ out, RowProgress b.np b.nc p b.rrow (fun _ => false) b.nc out ∧
      Both (fun f => clearCapsCode f b (mul p b.nc))
        (fun f => «clear_requirements$fuel» f b (mul p b.nc)) ((), { b with rrow := out }) := by
  obtain ⟨out, done, code, j, check⟩ := clearCaps_loop fit inside (Nat.zero_le _) (row_start size)
  refine ⟨out, done, code, j + rowEntryCost, fun f => ?_⟩
  rw [← Nat.add_assoc]
  exact check f

end

section


structure CapabilitySpan (b : L) (p : UInt64) (x : Span) : Prop where
  packed : ValidSpan b x
  inside : p < b.np
  fits : b.np.toNat * b.nc.toNat < UInt64.size
  size : b.rrow.size = b.np.toNat * b.nc.toNat
  mapped : ∀ d, member b x d → cx b d < b.nc ∧ sw b.clist (cx b d) = d
  inverse : ∀ j, j < b.nc → cx b (sw b.clist j) = j

structure RequiredBits (b : L) (p : UInt64) (x : Span) (i : UInt64) (bits : Array Bool) : Prop where
  size : bits.size = b.rrow.size
  atCell : ∀ q j, q < b.np → j < b.nc →
    (rowBit bits b.nc q j = true ↔ rowBit b.rrow b.nc q j = true ∨ p = q ∧ seen b x i (sw b.clist j))

variable {b : L} {p i : UInt64} {x : Span} {bits : Array Bool}

theorem required_start (b : L) (p : UInt64) (x : Span) :
    RequiredBits b p x 0 b.rrow := ⟨rfl, by simp [seen]⟩

theorem required_step (valid : CapabilitySpan b p x) (current : RequiredBits b p x i bits)
    (lt : i < x.count) :
    RequiredBits b p x (i + 1)
      (setb bits (add (mul p b.nc) (cx b (id_at b (add x.start i)))) true).2 := by
  let d := id_at b (add x.start i)
  obtain ⟨col, name⟩ := valid.mapped d ⟨i, lt, span_id valid.packed lt⟩
  have limit : (add (mul p b.nc) (cx b d)).toNat < bits.size := by
    rw [current.size, valid.size, (cell_exact valid.fits valid.inside col).1]
    exact (cell_exact valid.fits valid.inside col).2
  refine ⟨(set_size _ _ _).trans current.size, ?_⟩
  intro q j inside lj
  rw [span_next valid.packed lt]
  change sbool (setb bits (add (mul p b.nc) (cx b d)) true).2 (add (mul q b.nc) j) = true ↔ _
  rw [set_read _ _ _ _ limit]
  split
  · rename_i eq
    obtain ⟨rfl, rfl⟩ := cell_unique valid.fits valid.inside inside col lj eq
    exact iff_of_true rfl (.inr ⟨rfl, .inr name.symm⟩)
  · rename_i ne
    have old := current.atCell q j inside lj
    refine old.trans ⟨?_, ?_⟩
    · rintro (yes | ⟨rfl, mem⟩)
      · exact .inl yes
      · exact .inr ⟨rfl, .inl mem⟩
    · rintro (yes | ⟨rfl, mem | same⟩)
      · exact .inl yes
      · exact .inr ⟨rfl, mem⟩
      · apply False.elim
        apply ne
        change d = _ at same
        rw [same, valid.inverse j lj]

end

section


def requireLoop : Nat → UInt64 → UInt64 → UInt64 → UInt64 → L → Unit × L
  | 0 => fun _ _ _ _ _ => default
  | f + 1 => openrequireRow1 (requireLoop f)

def requireCode (f : Nat) := openrequireRow (requireLoop f)

variable {b : L} {p : UInt64} {x : Span}

theorem require_loop {i : UInt64} {bits : Array Bool} (valid : CapabilitySpan b p x)
    (le : i.toNat ≤ x.count.toNat) (current : RequiredBits b p x i bits) :
    ∃ out, RequiredBits b p x x.count out ∧
      Both (fun f => requireLoop f i x.count x.start (mul p b.nc) { b with rrow := bits })
        (fun f => «$block_add_requirements_1$fuel» f i x.count x.start (mul p b.nc) { b with rrow := bits })
        ((), { b with rrow := out }) := by
  by_cases lt : i < x.count
  · have before : i.toNat < x.count.toNat := lt
    have step := successor lt
    obtain ⟨out, done, ⟨k, run⟩, j, check⟩ :=
      require_loop valid (by omega) (required_step valid current lt)
    refine ⟨out, done, ⟨k + 1, fun f => ?_⟩, j + rowStepCost, fun f => ?_⟩
    · rw [← Nat.add_assoc, requireLoop]
      simp only [openrequireRow1, decide_eq_true lt]
      exact run f
    · rw [← Nat.add_assoc]
      simp only [«$block_add_requirements_1$fuel», «$block_add_requirements_2$fuel»,
        «$block_add_requirements_4$fuel», decide_eq_true lt]
      exact check f
  · have eq := UInt64.toNat_inj.mp (Nat.le_antisymm le (Nat.le_of_not_lt lt))
    rw [eq] at current
    refine ⟨bits, current, ⟨1, fun f => ?_⟩, rowExitCost, fun f => ?_⟩
    · rw [requireLoop]
      simp only [openrequireRow1, decide_eq_false lt] <;> rfl
    · simp only [«$block_add_requirements_1$fuel», «$block_add_requirements_3$fuel», decide_eq_false lt] <;> rfl
termination_by x.count.toNat - i.toNat
decreasing_by omega

theorem require_row (valid : CapabilitySpan b p x) :
    ∃ out, RequiredBits b p x x.count out ∧
      Both (fun f => requireCode f b (mul p b.nc) x.start x.count)
        (fun f => «add_requirements$fuel» f b (mul p b.nc) x.start x.count) ((), { b with rrow := out }) := by
  obtain ⟨out, done, code, j, check⟩ := require_loop valid (Nat.zero_le _) (required_start _ _ _)
  refine ⟨out, done, code, j + rowEntryCost, fun f => ?_⟩
  rw [← Nat.add_assoc]
  exact check f

end

section


structure RefreshInputs (b : L) (p : UInt64) (m : Man) : Prop where
  ceiling : CapabilitySpan b p (ceilingSpan m)
  fit : b.np.toNat * b.nf.toNat < UInt64.size
  size : b.nrow.size = b.np.toNat * b.nf.toNat

structure Refreshed (b : L) (p : UInt64) (m : Man) (v : L) : Prop where
  frame : v = { b with nrow := v.nrow, rrow := v.rrow }
  features : RowProgress b.np b.nf p b.nrow (rowBit b.frow b.nf p) b.nf v.nrow
  size : v.rrow.size = b.rrow.size
  ceiling : ∀ j, j < b.nc → (rowBit v.rrow b.nc p j = true ↔ member b (ceilingSpan m) (sw b.clist j))
  other : ∀ q j, q < b.np → p ≠ q → j < b.nc → rowBit v.rrow b.nc q j = rowBit b.rrow b.nc q j

def refreshWrite (f : Nat) := openrefresh6 (saveCode f) (clearCapsCode f) (requireCode f)

variable {b : L} {p : UInt64} {m : Man}

theorem refresh_rows_written (ok : RefreshInputs b p m) :
    ∃ v, Refreshed b p m v ∧
      Both (fun f => refreshWrite f (mul p b.nf) (mul p b.nc) b m)
        (fun f => «$block_refresh_rows_6$fuel» f (mul p b.nf) (mul p b.nc) b m) (true, v) := by
  have span := ok.ceiling
  obtain ⟨n, saved, copy⟩ := save_row ok.fit span.inside ok.size
  let afterSave := { b with nrow := n }
  obtain ⟨r, cleared, reset⟩ :=
    clearCaps_row (b := afterSave) span.fits span.inside span.size
  let afterClear := { afterSave with rrow := r }
  have ready : CapabilitySpan afterClear p (ceilingSpan m) :=
    ⟨⟨span.packed.extent, span.packed.limit, span.packed.targets⟩,
      span.inside, span.fits, cleared.size, span.mapped, span.inverse⟩
  obtain ⟨out, written, addCaps⟩ := require_row ready
  obtain ⟨a, ar, ac⟩ := copy.bound
  obtain ⟨d, dr, dc⟩ := reset.bound
  obtain ⟨e, er, ec⟩ := addCaps.bound
  let k := a + d + e
  refine ⟨{ b with nrow := n, rrow := out },
    ⟨rfl, saved, written.size.trans (cleared.size.trans span.size.symm), ?_, ?_⟩,
    ⟨k, fun f => ?_⟩, k + 1, fun f => ?_⟩
  · intro j lt
    have base := cleared.atCell p j span.inside lt
    change rowBit r b.nc p j = if p = p ∧ j < b.nc then false else rowBit b.rrow b.nc p j at base
    simp only [lt, and_self, ite_true] at base
    have h := written.atCell p j span.inside lt
    change rowBit out b.nc p j = true ↔ rowBit r b.nc p j = true ∨
      p = p ∧ member b (ceilingSpan m) (sw b.clist j) at h
    simpa [base] using h
  · intro q j inside diff lt
    have base := cleared.atCell q j inside lt
    have h := written.atCell q j inside lt
    change rowBit out b.nc q j = true ↔ rowBit r b.nc q j = true ∨ _ at h
    simp only [diff, false_and, or_false] at h
    apply (Bool.eq_iff_iff.mpr h).trans
    simpa [diff] using base
  · specialize ar (f + k) (by unfold k; omega)
    specialize dr (f + k) (by unfold k; omega)
    specialize er (f + k) (by unfold k; omega)
    unfold afterClear afterSave ceilingSpan at er
    unfold afterSave at dr
    simp only [refreshWrite, openrefresh6, ar, dr, er]
    rfl
  · specialize ac (f + k) (by unfold k; omega)
    specialize dc (f + k) (by unfold k; omega)
    specialize ec (f + k) (by unfold k; omega)
    unfold afterClear afterSave ceilingSpan at ec
    unfold afterSave at dc
    rw [← Nat.add_assoc]
    simp only [«$block_refresh_rows_6$fuel», ac, dc, ec, Bind.bind, Option.bind]
    rfl

end

section


def refreshLoop : Nat → UInt64 → UInt64 → Bool → UInt64 → UInt64 → L → Man → Bool × L
  | 0 => fun _ _ _ _ _ _ _ => default
  | f + 1 => openrefresh7 (refreshLoop f) (refreshWrite f)

def refreshCode (f : Nat) := openrefresh (refreshLoop f) (refreshWrite f)

abbrev refreshStepCost : Nat := 5
abbrev refreshSkipCost : Nat := 3
abbrev refreshMismatchCost : Nat := 6
abbrev refreshEntryCost : Nat := 5

def equalFeatures (b : L) (p : UInt64) :=
  ∀ j, j < b.nf → rowBit b.frow b.nf p j = rowBit b.nrow b.nf p j

def refreshResult (b : L) (p : UInt64) (m : Man) (reused : Prop) (changed : Bool) (v : L) :=
  (changed = false ∧ reused ∧ v = b) ∨ (changed = true ∧ ¬reused ∧ Refreshed b p m v)

variable {b : L} {p : UInt64} {m : Man}

theorem refresh_compare (ok : RefreshInputs b p m) (i : UInt64)
    (same : ∀ j, j < i → rowBit b.frow b.nf p j = rowBit b.nrow b.nf p j) :
    ∃ changed v, refreshResult b p m (equalFeatures b p) changed v ∧
      Both (fun f => refreshLoop f i b.nf true (mul p b.nf) (mul p b.nc) b m)
        (fun f => «$block_refresh_rows_7$fuel» f i b.nf true (mul p b.nf) (mul p b.nc) b m)
        (changed, v) := by
  by_cases lt : i < b.nf
  · have before : i.toNat < b.nf.toNat := lt
    have step := successor lt
    cases diff : rowBit b.frow b.nf p i != rowBit b.nrow b.nf p i
    · have eq : rowBit b.frow b.nf p i = rowBit b.nrow b.nf p i := by simpa using diff
      have more : ∀ j, j < i + 1 → rowBit b.frow b.nf p j = rowBit b.nrow b.nf p j := by
        intro j lj
        by_cases h : j = i
        · rwa [h]
        · rw [← UInt64.toNat_inj] at h
          rw [UInt64.lt_iff_toNat_lt] at lj
          exact same _ (UInt64.lt_iff_toNat_lt.mpr (by omega))
      obtain ⟨changed, v, result, ⟨k, run⟩, j, check⟩ := refresh_compare ok (i + 1) more
      unfold rowBit at diff
      refine ⟨changed, v, result, ⟨k + 1, fun f => ?_⟩, j + refreshStepCost, fun f => ?_⟩
      · rw [← Nat.add_assoc, refreshLoop]
        simp only [openrefresh7, decide_eq_true lt, diff]
        exact run f
      · rw [← Nat.add_assoc]
        simp only [«$block_refresh_rows_7$fuel», «$block_refresh_rows_8$fuel», «$block_refresh_rows_11$fuel»,
          «$block_refresh_rows_12$fuel», «$block_refresh_rows_14$fuel», decide_eq_true lt, diff]
        exact check f
    · have ne : ¬equalFeatures b p := fun equal => by simp [equal i lt] at diff
      obtain ⟨v, result, ⟨k, run⟩, j, check⟩ := refresh_rows_written ok
      unfold rowBit at diff
      refine ⟨true, v, .inr ⟨rfl, ne, result⟩, ⟨k + 1, fun f => ?_⟩, j + refreshMismatchCost, fun f => ?_⟩
      · rw [← Nat.add_assoc, refreshLoop]
        simp only [openrefresh7, decide_eq_true lt, diff]
        exact run f
      · rw [← Nat.add_assoc]
        simp only [«$block_refresh_rows_7$fuel», «$block_refresh_rows_8$fuel», «$block_refresh_rows_10$fuel»,
          «$block_refresh_rows_9$fuel», «$block_refresh_rows_16$fuel», «$block_refresh_rows_17$fuel»,
          decide_eq_true lt, diff]
        exact check f
  · have equal : equalFeatures b p := fun j lj =>
      same j (Nat.lt_of_lt_of_le lj (Nat.le_of_not_lt lt))
    refine ⟨false, b, .inl ⟨rfl, equal, rfl⟩, ⟨1, fun f => ?_⟩, refreshSkipCost, fun f => ?_⟩
    · rw [refreshLoop]
      simp only [openrefresh7, decide_eq_false lt] <;> rfl
    · simp only [«$block_refresh_rows_7$fuel», «$block_refresh_rows_9$fuel», «$block_refresh_rows_15$fuel»,
        decide_eq_false lt] <;> rfl
termination_by b.nf.toNat - i.toNat
decreasing_by omega

end

section


def reusable (b : L) (p : UInt64) (first : Bool) :=
  first = false ∧ sbool b.hasn p = true ∧ equalFeatures b p

theorem refresh_rows_exact {b : L} {p : UInt64} {m : Man}
    (ok : RefreshInputs b p m) (first : Bool) :
    ∃ changed v, refreshResult b p m (reusable b p first) changed v ∧
      Both (fun f => refreshCode f b p (mul p b.nf) (mul p b.nc) first m)
        (fun f => «refresh_rows$fuel» f b p (mul p b.nf) (mul p b.nc) first m) (changed, v) := by
  cases first
  · cases prior : sbool b.hasn p
    · obtain ⟨v, result, ⟨k, run⟩, j, check⟩ := refresh_rows_written ok
      have ne : ¬reusable b p false := by simp [reusable, prior]
      refine ⟨true, v, .inr ⟨rfl, ne, result⟩, ⟨k, fun f => ?_⟩, j + refreshEntryCost, fun f => ?_⟩
      · simp only [refreshCode, openrefresh, prior]
        exact run f
      · rw [← Nat.add_assoc]
        simp only [«refresh_rows$fuel», «$block_refresh_rows_0$fuel», «$block_refresh_rows_1$fuel»,
          «$block_refresh_rows_3$fuel», «$block_refresh_rows_5$fuel», prior]
        exact check f
    · obtain ⟨changed, v, result, ⟨k, run⟩, j, check⟩ := refresh_compare ok 0 (by simp)
      refine ⟨changed, v, ?_, ⟨k, fun f => ?_⟩, j + refreshEntryCost, fun f => ?_⟩
      · simpa [reusable, prior] using result
      · simp only [refreshCode, openrefresh, prior]
        exact run f
      · rw [← Nat.add_assoc]
        simp only [«refresh_rows$fuel», «$block_refresh_rows_0$fuel», «$block_refresh_rows_1$fuel»,
          «$block_refresh_rows_3$fuel», «$block_refresh_rows_4$fuel», prior]
        exact check f
  · obtain ⟨v, result, code, j, check⟩ := refresh_rows_written ok
    have ne : ¬reusable b p true := by simp [reusable]
    refine ⟨true, v, .inr ⟨rfl, ne, result⟩, code, j + refreshEntryCost, fun f => ?_⟩
    rw [← Nat.add_assoc]
    exact check f

end

section


variable {b l : L} {nf i p : UInt64}

theorem prepared_capability (h : Prepared b l nf) (size : b.marks.size = b.k.toNat)
    {x : Span} (valid : ValidSpan b x) (marked : ∀ d, member b x d → universeIds b true d)
    (inside : p < b.np) (fits : b.np.toNat * h.nc.toNat < UInt64.size) :
    CapabilitySpan (initialized { l with nf := nf } b.np) p x := by
  have ids := congrArg L.ids h.features.frame
  have np := congrArg L.np h.features.frame
  have nc := congrArg L.nc h.features.frame
  have cols := congrArg L.clist h.features.frame
  have names := congrArg L.cmap h.features.frame
  change l.ids = b.ids at ids
  change l.np = b.np at np
  change l.nc = h.nc at nc
  change l.clist = h.c.clist at cols
  change l.cmap = h.c.cmap at names
  have targets : ∀ d, member b x d → d < b.k := fun d mem =>
    UInt64.lt_iff_toNat_lt.mpr (size ▸ valid.targets d mem)
  refine ⟨⟨?_, ?_, ?_⟩, ?_, ?_, ?_, ?_, ?_⟩
  · change _ ≤ l.ids.size
    rw [ids]
    exact valid.extent
  · change l.ids.size ≤ _
    rw [ids]
    exact valid.limit
  · change ∀ d, seen l x x.count d → d.toNat < l.marks.size
    unfold seen
    rw [ids, h.features.maskSize]
    exact targets
  · change p < l.np
    rwa [np]
  · change l.np.toNat * l.nc.toNat < _
    rwa [np, nc]
  · change (Array.replicate (b.np * l.nc).toNat false).size = l.np.toNat * l.nc.toNat
    rw [Array.size_replicate, UInt64.toNat_mul, np, nc, Nat.mod_eq_of_lt fits]
  · intro d mem
    change seen l x x.count d at mem
    unfold seen at mem
    rw [ids] at mem
    change sw l.cmap d < l.nc ∧ sw l.clist (sw l.cmap d) = d
    rw [names, nc, cols]
    exact numbered_target h.caps (targets d mem) ((h.capIds.2 d).mpr (marked d mem))
  · change ∀ j, j < l.nc → sw l.cmap (sw l.clist j) = j
    rw [names, cols, nc]
    exact numbered_inverse h.caps

theorem prepared_refresh (h : Prepared b l nf) (size : b.marks.size = b.k.toNat)
    (valid : UniverseInputs b true) (lt : i < b.sel_n) (inside : p < b.np)
    (caps : b.np.toNat * h.nc.toNat < UInt64.size) (fits : b.np.toNat * nf.toNat < UInt64.size) :
    RefreshInputs (initialized { l with nf := nf } b.np) p (man b (add b.sel_at i)) := by
  have np := congrArg L.np h.features.frame
  change l.np = b.np at np
  refine ⟨prepared_capability h size (valid.manifests i lt).own
    (fun _ mem => Or.inl ⟨i, lt, Or.inl mem⟩) inside caps, ?_, ?_⟩
  · change l.np.toNat * nf.toNat < _
    rwa [np]
  · change (Array.replicate (b.np * nf).toNat false).size = l.np.toNat * nf.toNat
    rw [Array.size_replicate, UInt64.toNat_mul, np, Nat.mod_eq_of_lt fits]

end

section


def visitReached (b : L) (p : UInt64) := { b with reach := (setb b.reach p true).2 }

variable {b v : L} {p : UInt64} {m : Man}

theorem expansion_on_reach (ok : ExpansionInputs b p m) : ExpansionInputs (visitReached b p) p m := by
  have lift {x : Span} (valid : FeatureSpan b p x) : FeatureSpan (visitReached b p) p x :=
    ⟨⟨valid.packed.extent, valid.packed.limit, valid.packed.targets⟩, valid.inside, valid.fits,
      valid.length, valid.mapped, valid.inverse⟩
  exact ⟨⟨ok.order.valid, ok.order.sorted⟩, lift ok.defaults, fun i lt => lift (ok.child i lt)⟩

theorem after_expansion (ok : RefreshInputs b p m) (closure : FeatureClosure (visitReached b p) p m v) :
    RefreshInputs v p m ∧ v.nf = b.nf ∧ v.nc = b.nc ∧ v.reach = (visitReached b p).reach := by
  have eq := congrArg (fun l : L => { l with
    pool := v.pool, diags := v.diags, frow := v.frow, work := v.work }) closure.frame
  change v = { visitReached b p with pool := v.pool, diags := v.diags, frow := v.frow, work := v.work } at eq
  rw [eq]
  have span := ok.ceiling
  exact ⟨⟨⟨⟨span.packed.extent, span.packed.limit, span.packed.targets⟩, span.inside, span.fits, span.size,
    span.mapped, span.inverse⟩, ok.fit, ok.size⟩, rfl, rfl, rfl⟩

end

section


def visitStart (f : Nat) := openvisitHead (expandCode f) (refreshCode f)

structure VisitStart (b : L) (p : UInt64) (m : Man) (changed : Bool) (out : L) : Prop where
  reached : sbool out.reach p = true
  row : ∀ j, j < b.nf →
    (rowBit out.nrow b.nf p j = true ↔ RequestedPath (visitReached b p) p m (sw b.flist j))
  stages : ∃ v, FeatureClosure (visitReached b p) p m v ∧
    refreshResult v p m (reusable v p (!sbool b.reach p)) changed out

variable {b v out : L} {p : UInt64} {m : Man} {changed : Bool}

theorem visit_start_rows (ok : RefreshInputs b p m) (size : b.reach.size = b.np.toNat)
    (closure : FeatureClosure (visitReached b p) p m v)
    (result : refreshResult v p m (reusable v p (!sbool b.reach p)) changed out) :
    VisitStart b p m changed out := by
  obtain ⟨valid, nf, _, reach⟩ := after_expansion ok closure
  have reached : sbool v.reach p = true := by
    rw [reach]
    exact (set_read b.reach p p true (by rw [size]; exact ok.ceiling.inside)).trans (by simp)
  refine ⟨?_, ?_, ⟨v, closure, result⟩⟩
  · rcases result with ⟨_, _, rfl⟩ | ⟨_, _, refreshed⟩
    · exact reached
    · rw [refreshed.frame]
      exact reached
  · intro j lt
    have lj : j < v.nf := by rwa [nf]
    have same : rowBit out.nrow v.nf p j = rowBit v.frow v.nf p j := by
      rcases result with ⟨_, eq, rfl⟩ | ⟨_, _, refreshed⟩
      · exact (eq.2.2 j lj).symm
      · rw [refreshed.features.atCell p j valid.ceiling.inside lj]
        simp [lj]
    rw [nf] at same
    rw [same]
    exact closure.row j lt

theorem visit_start (features : ExpansionInputs b p m) (ok : RefreshInputs b p m)
    (size : b.reach.size = b.np.toNat) (selected : Selected b p m) :
    let current := man b (sw b.psel p)
    ∃ changed out, VisitStart b p m changed out ∧
      Both (fun f => visitStart f b p (mul p b.nf) (mul p b.nc) current)
        (fun f => «prepare_visit$fuel» f b p (mul p b.nf) (mul p b.nc) current) (changed, out) := by
  obtain ⟨v, closure, expanded⟩ := visit_features (expansion_on_reach features) selected
  obtain ⟨valid, nf, nc, _⟩ := after_expansion ok closure
  obtain ⟨changed, out, result, refreshed⟩ := refresh_rows_exact valid (!sbool b.reach p)
  change Both (fun f => expandCode f (visitReached b p) (mul p b.nf) (man b (sw b.psel p)))
    (fun f => «expand_features$fuel» f (visitReached b p) (mul p b.nf) (man b (sw b.psel p))) ((), v)
    at expanded
  obtain ⟨a, ar, ac⟩ := expanded.bound
  obtain ⟨d, dr, dc⟩ := refreshed.bound
  have table : man b (sw b.psel p) = m := manifest_read rfl selected
  simp only [visitReached, table] at ar ac
  rw [nf, nc] at dr dc
  let k := a + d
  dsimp only
  rw [table]
  refine ⟨changed, out, visit_start_rows ok size closure result, ⟨k, fun f => ?_⟩, k + 1, fun f => ?_⟩
  · specialize ar (f + k) (by unfold k; omega)
    specialize dr (f + k) (by unfold k; omega)
    simp only [visitStart, openvisitHead, ar, dr]
    rfl
  · specialize ac (f + k) (by unfold k; omega)
    specialize dc (f + k) (by unfold k; omega)
    rw [← Nat.add_assoc]
    simp only [«prepare_visit$fuel», Bind.bind, Option.bind, ac, dc]
    rfl

end

section


def acceptedSystemName (b : L) (x : UInt64) :=
  ∃ k, ∀ f, k ≤ f → systemNameCode f b x = true

theorem system_name_frame {b l : L} (bytes : l.pool = b.pool) (starts : l.roff = b.roff)
    (lens : l.rlen = b.rlen) (f : Nat) (x : UInt64) : systemNameCode f l x = systemNameCode f b x := by
  have byte (j : UInt64) : gb l j = gb b j := by simp only [gb, «$block_gb_0», bytes]
  have off : soff l x = soff b x := by simp only [soff, «$block_soff_0», starts]
  have len : slen l x = slen b x := by simp only [slen, «$block_slen_0», lens]
  have loop : ∀ i n o, systemNameLoop f i n o l = systemNameLoop f i n o b := by
    induction f with
    | zero => intros; rfl
    | succ fuel ih =>
      intro i n o
      rw [systemNameLoop]
      simp only [opensysValid5, byte, ih]
  simp only [systemNameCode, opensysValid, off, len, loop]

theorem system_name_result {b l : L} (bytes : l.pool = b.pool) (starts : l.roff = b.roff)
    (lens : l.rlen = b.rlen) (x : UInt64) :
    ∃ r, (r = true ↔ acceptedSystemName b x) ∧
      Both (fun f => systemNameCode f l x) (fun f => «system_name_valid$fuel» f l x) r := by
  obtain ⟨r, decision⟩ := systemName_total l x
  obtain ⟨k, run, _⟩ := decision.bound
  have stable (f : Nat) (le : k ≤ f) : systemNameCode f b x = r :=
    (system_name_frame bytes starts lens f x).symm.trans (run f le)
  refine ⟨r, ⟨fun hit => ⟨k, fun f le => (stable f le).trans hit⟩, ?_⟩, decision⟩
  rintro ⟨j, valid⟩
  exact (stable (k + j) (by omega)).symm.trans (valid _ (by omega))

def nativeRequest (b : L) (s : Sys) : SEdge :=
  { name := s.name, text := (req b s.req).text, req := s.req }

def systemItem (b : L) (s : Sys) (e : SEdge) :=
  s.ok = true ∧ acceptedSystemName b s.name ∧ nativeRequest b s = e

def systemRange (b : L) (pos i : UInt64) (e : SEdge) :=
  ∃ j, j < i ∧ systemItem b (sys b (add pos j)) e

theorem exists_step {i n : UInt64} (lt : i < n) (R : UInt64 → Prop) :
    (∃ j, j < i + 1 ∧ R j) ↔ (∃ j, j < i ∧ R j) ∨ R i := by
  have step := successor lt
  constructor
  · rintro ⟨j, before, hit⟩
    by_cases eq : j = i
    · exact .inr (eq ▸ hit)
    have ne := mt UInt64.toNat_inj.mp eq
    rw [UInt64.lt_iff_toNat_lt] at before
    exact .inl ⟨j, UInt64.lt_iff_toNat_lt.mpr (by omega), hit⟩
  · rintro (⟨j, before, hit⟩ | hit)
    · rw [UInt64.lt_iff_toNat_lt] at before
      exact ⟨j, UInt64.lt_iff_toNat_lt.mpr (by omega), hit⟩
    · exact ⟨i, UInt64.lt_iff_toNat_lt.mpr (by omega), hit⟩

theorem system_range_step {i n : UInt64} (lt : i < n) (b : L) (pos : UInt64) (e : SEdge) :
    systemRange b pos (i + 1) e ↔ systemRange b pos i e ∨ systemItem b (sys b (add pos i)) e :=
  exists_step lt (fun j => systemItem b (sys b (add pos j)) e)

def effectState (b : L) (marks bits : Array Bool) (es : Array SEdge) :=
  { b with marks, rrow := bits, se := es }


end

section


def appendSysLoop : Nat → UInt64 → UInt64 → UInt64 → L → Unit × L
  | 0 => fun _ _ _ _ => default
  | f + 1 => opensystems1 (systemNameCode f) (appendSysLoop f)

def systemCode (f : Nat) := opensystems (appendSysLoop f)

abbrev appendSysStepCost : Nat := 7
abbrev appendSysReadOffset : Nat := 4
abbrev appendSysExitCost : Nat := 2
abbrev appendSysEntryCost : Nat := 2

def SystemPrefix (b : L) (initial : Array SEdge) (pos i : UInt64) (es : Array SEdge) :=
  es.size ≤ initial.size + i.toNat ∧ ∀ e, e ∈ es.toList ↔ e ∈ initial.toList ∨ systemRange b pos i e

variable {b : L} {initial es : Array SEdge} {pos i n : UInt64}

theorem system_skip (current : SystemPrefix b initial pos i es) (lt : i < n)
    (invalid : ¬((sys b (add pos i)).ok = true ∧ acceptedSystemName b (sys b (add pos i)).name)) :
    SystemPrefix b initial pos (i + 1) es := by
  refine ⟨?_, ?_⟩
  · have size := current.1
    rw [successor lt]
    omega
  intro e
  rw [system_range_step lt, current.2 e]
  simp only [systemItem, ← and_assoc, invalid, false_and, or_false]

theorem system_push (current : SystemPrefix b initial pos i es) (lt : i < n)
    (ok : (sys b (add pos i)).ok = true) (valid : acceptedSystemName b (sys b (add pos i)).name) :
    SystemPrefix b initial pos (i + 1) (es.push (nativeRequest b (sys b (add pos i)))) := by
  refine ⟨?_, ?_⟩
  · have size := current.1
    rw [Array.size_push, successor lt]
    omega
  intro e
  rw [system_range_step lt, Array.toList_push, List.mem_append, current.2 e, List.mem_singleton]
  simp only [systemItem, ok, valid, true_and, or_assoc, eq_comm]

theorem system_read (b : L) (marks bits : Array Bool) (es : Array SEdge) (j : UInt64) :
    sys (effectState b marks bits es) j = sys b j := rfl

end

section


variable {b : L} {initial : Array SEdge} {pos : UInt64}

theorem system_scan (marks bits : Array Bool) (n : UInt64) {i : UInt64} {es : Array SEdge}
    (current : SystemPrefix b initial pos i es) (le : i.toNat ≤ n.toNat) :
    ∃ result, SystemPrefix b initial pos n result ∧
      Both (fun f => appendSysLoop f i n pos (effectState b marks bits es))
        (fun f => «$block_append_systems_1$fuel» f i n pos (effectState b marks bits es))
        ((), effectState b marks bits result) := by
  by_cases lt : i < n
  · have before : i.toNat < n.toNat := lt
    have step := successor lt
    cases ok : (sys b (add pos i)).ok
    · have next := system_skip current lt (by simp [ok])
      obtain ⟨result, done, ⟨k, run⟩, j, check⟩ := system_scan marks bits n next (by omega)
      refine ⟨result, done, ⟨k + 1, fun f => ?_⟩, j + appendSysStepCost, fun f => ?_⟩
      · rw [← Nat.add_assoc, appendSysLoop]
        simp only [opensystems1, decide_eq_true lt, system_read, ok]
        exact run f
      · rw [← Nat.add_assoc]
        simp only [«$block_append_systems_1$fuel», «$block_append_systems_2$fuel»,
          «$block_append_systems_5$fuel», «$block_append_systems_6$fuel», «$block_append_systems_8$fuel»,
          «$block_append_systems_9$fuel», «$block_append_systems_10$fuel», decide_eq_true lt, system_read, ok]
        exact check f
    · obtain ⟨valid, recognized, decision⟩ := system_name_result
        (l := effectState b marks bits es) (b := b) rfl rfl rfl (sys b (add pos i)).name
      cases valid
      · have next := system_skip current lt (by simp [← recognized])
        obtain ⟨out, done, rest⟩ := system_scan marks bits n next (by omega)
        obtain ⟨a, ar, ac⟩ := decision.bound
        obtain ⟨z, zr, zc⟩ := rest.bound
        let k := a + z
        refine ⟨out, done, ⟨k + 1, fun f => ?_⟩, k + appendSysStepCost, fun f => ?_⟩
        · specialize ar (f + k) (by unfold k; omega)
          rw [← Nat.add_assoc, appendSysLoop]
          simp only [opensystems1, decide_eq_true lt, system_read, ok, ar]
          exact zr (f + k) (by unfold k; omega)
        · specialize ac (f + k + appendSysReadOffset) (by unfold k; omega)
          unfold appendSysReadOffset at ac
          rw [← Nat.add_assoc]
          simp only [«$block_append_systems_1$fuel», «$block_append_systems_2$fuel»,
              «$block_append_systems_4$fuel», «$block_append_systems_6$fuel»,
              «$block_append_systems_8$fuel», «$block_append_systems_9$fuel»,
              «$block_append_systems_10$fuel», decide_eq_true lt, system_read, ok, ac, Bind.bind,
              Option.bind]
          exact zc (f + k) (by unfold k; omega)
      · have next := system_push current lt ok (recognized.mp rfl)
        obtain ⟨out, done, rest⟩ := system_scan marks bits n next (by omega)
        obtain ⟨a, ar, ac⟩ := decision.bound
        obtain ⟨z, zr, zc⟩ := rest.bound
        let k := a + z
        refine ⟨out, done, ⟨k + 1, fun f => ?_⟩, k + appendSysStepCost, fun f => ?_⟩
        · specialize ar (f + k) (by unfold k; omega)
          rw [← Nat.add_assoc, appendSysLoop]
          simp only [opensystems1, decide_eq_true lt, system_read, ok, ar]
          exact zr (f + k) (by unfold k; omega)
        · specialize ac (f + k + appendSysReadOffset) (by unfold k; omega)
          unfold appendSysReadOffset at ac
          rw [← Nat.add_assoc]
          simp only [«$block_append_systems_1$fuel», «$block_append_systems_2$fuel»,
              «$block_append_systems_4$fuel», «$block_append_systems_6$fuel»,
              «$block_append_systems_7$fuel», «$block_append_systems_9$fuel»,
              «$block_append_systems_10$fuel», decide_eq_true lt, system_read, ok, ac, Bind.bind,
              Option.bind]
          exact zc (f + k) (by unfold k; omega)
  · have eq := UInt64.toNat_inj.mp (Nat.le_antisymm le (Nat.le_of_not_lt lt))
    rw [eq] at current
    refine ⟨es, current, ⟨1, fun f => ?_⟩, appendSysExitCost, fun f => ?_⟩
    · rw [appendSysLoop]
      simp only [opensystems1, decide_eq_false lt] <;> rfl
    · simp only [«$block_append_systems_1$fuel», «$block_append_systems_3$fuel», decide_eq_false lt] <;> rfl
termination_by n.toNat - i.toNat
decreasing_by all_goals omega

theorem system_append (b : L) (marks bits : Array Bool) (es : Array SEdge) (pos n : UInt64) :
    ∃ result, SystemPrefix b es pos n result ∧
      Both (fun f => systemCode f (effectState b marks bits es) pos n)
        (fun f => «append_systems$fuel» f (effectState b marks bits es) pos n)
        ((), effectState b marks bits result) := by
  have start : SystemPrefix b es pos 0 es := by simp [SystemPrefix, systemRange]
  obtain ⟨result, done, code, j, check⟩ := system_scan marks bits n start (Nat.zero_le _)
  refine ⟨result, done, code, j + appendSysEntryCost, fun f => ?_⟩
  rw [← Nat.add_assoc]
  exact check f

end

section


def activeFeature (b : L) (p : UInt64) (f : Feat) :=
  rowBit b.nrow b.nf p (fx b f.name) = true

def chosenBy {α : Type} (b : L) (p : UInt64) (m : Man) (R : Feat → α → Prop)
    (i : UInt64) (x : α) :=
  ∃ j, j < i ∧ activeFeature b p (featureAt b m j) ∧ R (featureAt b m j) x

theorem chosen_next {α : Type} (b : L) (p : UInt64) (m : Man) (R : Feat → α → Prop)
    {i : UInt64} (lt : i < m.feat_n) (x : α) :
    chosenBy b p m R (i + 1) x ↔ chosenBy b p m R i x ∨
      activeFeature b p (featureAt b m i) ∧ R (featureAt b m i) x :=
  exists_step lt (fun j => activeFeature b p (featureAt b m j) ∧ R (featureAt b m j) x)

def featureDeps (f : Feat) : Span := ⟨f.deps_at, f.deps_n⟩
def requestsDep (b : L) (f : Feat) := member b (featureDeps f)
def requestsCap (b : L) (f : Feat) := member b (featInterval true f)
def requestsSystem (b : L) (f : Feat) := systemRange b f.sys_at f.sys_n

structure EffectInputs (b : L) (p : UInt64) (m : Man) : Prop where
  deps : ∀ i, i < m.feat_n → ValidSpan b (featureDeps (featureAt b m i))
  caps : ∀ i, i < m.feat_n → CapabilitySpan b p (featInterval true (featureAt b m i))

def systemBudget (b : L) (m : Man) (i : UInt64) :=
  ((List.range' 0 i.toNat).map (fun j => (featureAt b m j.toUInt64).sys_n.toNat)).sum

theorem system_budget_next {i : UInt64} (b : L) (m : Man) (lt : i < m.feat_n) :
    systemBudget b m (i + 1) = systemBudget b m i + (featureAt b m i).sys_n.toNat := by
  simp [systemBudget, successor lt, List.range'_1_concat]

structure Effects (b : L) (p : UInt64) (m : Man) (i : UInt64) (v : L) : Prop where
  frame : v = { b with rrow := v.rrow, marks := v.marks, se := v.se }
  size : v.rrow.size = b.rrow.size
  deps : Represents b v.marks (fun d => sbool b.marks d = true ∨ chosenBy b p m (requestsDep b) i d)
  caps : ∀ q j, q < b.np → j < b.nc →
    (rowBit v.rrow b.nc q j = true ↔ rowBit b.rrow b.nc q j = true ∨
      p = q ∧ chosenBy b p m (requestsCap b) i (sw b.clist j))
  systems : ∀ e, e ∈ v.se.toList ↔ chosenBy b p m (requestsSystem b) i e
  budget : v.se.size ≤ systemBudget b m i

variable {b v : L} {p i : UInt64} {m : Man}

theorem effects_empty (b : L) (p : UInt64) (m : Man) :
    Effects b p m 0 { b with se := #[] } :=
  ⟨rfl, rfl, ⟨rfl, by simp [chosenBy]⟩, by simp [chosenBy], by simp [chosenBy], Nat.zero_le _⟩

theorem effects_skip (current : Effects b p m i v) (lt : i < m.feat_n)
    (off : ¬activeFeature b p (featureAt b m i)) : Effects b p m (i + 1) v := by
  refine ⟨current.frame, current.size, ⟨current.deps.1, ?_⟩, ?_, ?_, ?_⟩
  · intro d
    simp only [chosen_next b p m _ lt, off, false_and, or_false]
    exact current.deps.2 d
  · intro q j inside col
    simp only [chosen_next b p m _ lt, off, false_and, or_false]
    exact current.caps q j inside col
  · intro e
    simp only [chosen_next b p m _ lt, off, false_and, or_false]
    exact current.systems e

  · rw [system_budget_next b m lt]
    exact Nat.le_trans current.budget (Nat.le_add_right _ _)
end

section


variable {b : L} {p i : UInt64} {m : Man} {marks bits : Array Bool} {es : Array SEdge}

theorem effects_add (ok : EffectInputs b p m)
    (current : Effects b p m i (effectState b marks bits es)) (lt : i < m.feat_n)
    (on : activeFeature b p (featureAt b m i)) :
    let f := featureAt b m i
    let v := effectState b marks bits es
    ∃ marked out native,
      Effects b p m (i + 1) (effectState b marked out native) ∧
      Both (fun k => rangeCode k v f.deps_at f.deps_n)
        (fun k => «mark_range$fuel» k v f.deps_at f.deps_n) ((), effectState b marked bits es) ∧
      Both (fun k => requireCode k (effectState b marked bits es) (mul p b.nc) f.eff_at f.eff_n)
        (fun k => «add_requirements$fuel» k (effectState b marked bits es) (mul p b.nc) f.eff_at f.eff_n)
        ((), effectState b marked out es) ∧
      Both (fun k => systemCode k (effectState b marked out es) f.sys_at f.sys_n)
        (fun k => «append_systems$fuel» k (effectState b marked out es) f.sys_at f.sys_n)
        ((), effectState b marked out native) := by
  let f := featureAt b m i
  let before := { b with rrow := bits, se := es }
  have valid := ok.deps i lt
  have packed : ValidSpan before (featureDeps f) :=
    ⟨valid.extent, valid.limit, valid.targets⟩
  let previous := fun d => sbool b.marks d = true ∨ chosenBy b p m (requestsDep b) i d
  have old : Represents before marks previous := ⟨current.deps.1, current.deps.2⟩
  obtain ⟨marked, depResult, depRun⟩ := range_union packed old
  have span := ok.caps i lt
  have ready : CapabilitySpan (effectState b marked bits es) p (featInterval true f) := by
    refine ⟨⟨span.packed.extent, span.packed.limit, ?_⟩, span.inside, span.fits,
      current.size.trans span.size, span.mapped, span.inverse⟩
    intro d mem
    change d.toNat < marked.size
    rw [depResult.1]
    exact span.packed.targets d mem
  obtain ⟨out, capResult, capRun⟩ := require_row ready
  obtain ⟨native, systemResult, systemRun⟩ :=
    system_append b marked out es f.sys_at f.sys_n
  refine ⟨marked, out, native, ⟨rfl, capResult.size.trans current.size, ⟨depResult.1, ?_⟩, ?_, ?_, ?_⟩,
    depRun, capRun, systemRun⟩
  · intro d
    simp only [chosen_next b p m _ lt, on, true_and, ← or_assoc]
    exact depResult.2 d
  · intro q j inside col
    have h := capResult.atCell q j inside col
    change rowBit out b.nc q j = true ↔ rowBit bits b.nc q j = true ∨
      p = q ∧ requestsCap b f (sw b.clist j) at h
    have recd := current.caps q j inside col
    change rowBit bits b.nc q j = true ↔ _ at recd
    rw [recd] at h
    simp only [chosen_next b p m _ lt, on, true_and, and_or_left, ← or_assoc]
    exact h
  · intro e
    have h := systemResult.2 e
    have recd := current.systems e
    change e ∈ es.toList ↔ _ at recd
    rw [recd] at h
    simp only [chosen_next b p m _ lt, on, true_and]
    exact h

  · rw [system_budget_next b m lt]
    exact Nat.le_trans systemResult.1 (Nat.add_le_add_right current.budget _)
end

section


def effectsLoop : Nat → UInt64 → UInt64 → UInt64 → UInt64 → L → Man → Unit × L
  | 0 => fun _ _ _ _ _ _ => default
  | f + 1 => openeffects1 (rangeCode f) (requireCode f) (systemCode f) (effectsLoop f)

def effectsCode (f : Nat) := openeffects (effectsLoop f)

abbrev effectsStepCost : Nat := 5
abbrev effectsWriteOffset : Nat := 2
abbrev effectsExitCost : Nat := 2
abbrev effectsEntryCost : Nat := 2

variable {b : L} {m : Man} {p : UInt64}

theorem effect_activation (b : L) (marks bits : Array Bool) (es : Array SEdge) (p d : UInt64) :
    let l := effectState b marks bits es
    sbool l.nrow (add (mul p b.nf) (fx l d)) = rowBit b.nrow b.nf p (fx b d) := rfl

theorem effect_feature (b : L) (marks bits : Array Bool) (es : Array SEdge) (i : UInt64) :
    feat (effectState b marks bits es) i = feat b i := rfl

theorem effects_loop (ok : EffectInputs b p m) {i : UInt64} {marks bits : Array Bool} {es : Array SEdge}
    (le : i.toNat ≤ m.feat_n.toNat) (current : Effects b p m i (effectState b marks bits es)) :
    ∃ v, Effects b p m m.feat_n v ∧
      Both (fun f => effectsLoop f i m.feat_n (mul p b.nf) (mul p b.nc) (effectState b marks bits es) m)
        (fun f => «$block_select_effects_1$fuel» f i m.feat_n (mul p b.nf) (mul p b.nc)
          (effectState b marks bits es) m) ((), v) := by
  by_cases lt : i < m.feat_n
  · have before : i.toNat < m.feat_n.toNat := lt
    have step := successor lt
    cases active : rowBit b.nrow b.nf p (fx b (featureAt b m i).name)
    · have next := effects_skip current lt (by unfold activeFeature; simp [active])
      obtain ⟨out, done, ⟨k, run⟩, j, check⟩ := effects_loop ok (by omega) next
      unfold featureAt at active
      refine ⟨out, done, ⟨k + 1, fun f => ?_⟩, j + effectsStepCost, fun f => ?_⟩
      · rw [← Nat.add_assoc, effectsLoop]
        simp only [openeffects1, decide_eq_true lt, effect_activation, effect_feature, active]
        exact run f
      · rw [← Nat.add_assoc]
        simp only [«$block_select_effects_1$fuel», «$block_select_effects_2$fuel»,
          «$block_select_effects_5$fuel», «$block_select_effects_6$fuel», «$block_select_effects_7$fuel»,
          decide_eq_true lt, effect_activation, effect_feature, active]
        exact check f
    · obtain ⟨marked, outBits, native, next, depRun, capRun, sysRun⟩ := effects_add ok current lt active
      unfold featureAt at active
      obtain ⟨out, done, rest⟩ := effects_loop ok (by omega) next
      obtain ⟨a, ar, ac⟩ := depRun.bound
      unfold featureAt at ar ac
      obtain ⟨d, dr, dc⟩ := capRun.bound
      unfold featureAt at dr dc
      obtain ⟨g, gr, gc⟩ := sysRun.bound
      unfold featureAt at gr gc
      obtain ⟨z, zr, zc⟩ := rest.bound
      let k := a + d + g + z
      refine ⟨out, done, ⟨k + 1, fun f => ?_⟩, k + effectsStepCost, fun f => ?_⟩
      · specialize ar (f + k) (by unfold k; omega)
        specialize dr (f + k) (by unfold k; omega)
        specialize gr (f + k) (by unfold k; omega)
        rw [← Nat.add_assoc, effectsLoop]
        simp only [openeffects1, decide_eq_true lt, effect_activation, active, effect_feature, ar, dr,
            gr]
        exact zr (f + k) (by unfold k; omega)
      · specialize ac (f + k + effectsWriteOffset) (by unfold k; omega)
        unfold effectsWriteOffset at ac
        specialize dc (f + k + effectsWriteOffset) (by unfold k; omega)
        unfold effectsWriteOffset at dc
        specialize gc (f + k + effectsWriteOffset) (by unfold k; omega)
        unfold effectsWriteOffset at gc
        rw [← Nat.add_assoc]
        simp only [«$block_select_effects_1$fuel», «$block_select_effects_2$fuel»,
            «$block_select_effects_4$fuel», «$block_select_effects_6$fuel», «$block_select_effects_7$fuel»,
            decide_eq_true lt, effect_activation, active, effect_feature, ac, dc, gc, Bind.bind,
            Option.bind]
        exact zc (f + k) (by unfold k; omega)
  · have eq := UInt64.toNat_inj.mp (Nat.le_antisymm le (Nat.le_of_not_lt lt))
    rw [eq] at current
    refine ⟨_, current, ⟨1, fun f => ?_⟩, effectsExitCost, fun f => ?_⟩
    · rw [effectsLoop]
      simp only [openeffects1, decide_eq_false lt] <;> rfl
    · simp only [«$block_select_effects_1$fuel», «$block_select_effects_3$fuel», decide_eq_false lt] <;> rfl
termination_by m.feat_n.toNat - i.toNat
decreasing_by all_goals omega

theorem selected_effects (ok : EffectInputs b p m) :
    ∃ v, Effects b p m m.feat_n v ∧
      Both (fun f => effectsCode f b (mul p b.nf) (mul p b.nc) m)
        (fun f => «select_effects$fuel» f b (mul p b.nf) (mul p b.nc) m) ((), v) := by
  have start : Effects b p m 0 (effectState b b.marks b.rrow #[]) := effects_empty b p m
  obtain ⟨result, done, code, j, check⟩ := effects_loop ok (Nat.zero_le _) start
  refine ⟨result, done, code, j + effectsEntryCost, fun f => ?_⟩
  rw [← Nat.add_assoc]
  exact check f

end

section


def featureRequirements (b : L) (p : UInt64) (m : Man) (d : UInt64) :=
  member b (ceilingSpan m) d ∨
    ∃ i, i < m.feat_n ∧ RequestedPath (visitReached b p) p m (featureAt b m i).name ∧
      requestsCap b (featureAt b m i) d

variable {b l v : L} {m : Man} {p : UInt64}

theorem direct_requirements (ok : RefreshInputs b p m) (start : VisitStart b p m true l)
    (names : ∀ i, i < m.feat_n → featureId b (featureAt b m i).name)
    (steps : Effects l p m m.feat_n v) (j : UInt64) (lt : j < b.nc) :
    rowBit v.rrow b.nc p j = true ↔ featureRequirements b p m (sw b.clist j) := by
  obtain ⟨u, closure, result⟩ := start.stages
  rcases result with ⟨absurdEq, _⟩ | ⟨_, _, saved⟩
  · contradiction
  obtain ⟨valid, _, nc, _⟩ := after_expansion ok closure
  have frame := congrArg (fun x : L => { x with
    pool := u.pool, diags := u.diags, frow := u.frow, work := u.work }) closure.frame
  change u = { visitReached b p with pool := u.pool, diags := u.diags, frow := u.frow, work := u.work } at frame
  have base := saved.ceiling j (by rwa [nc])
  rw [frame] at base
  have fields := saved.frame
  rw [frame] at fields
  have current := steps.caps p j
  have row := start.row
  rw [fields] at current row
  change p < b.np → j < b.nc →
    (rowBit v.rrow b.nc p j = true ↔ rowBit l.rrow b.nc p j = true ∨
      p = p ∧ chosenBy { b with nrow := l.nrow } p m (requestsCap b) m.feat_n (sw b.clist j)) at current
  change rowBit l.rrow b.nc p j = true ↔ member b (ceilingSpan m) (sw b.clist j) at base
  rw [current ok.ceiling.inside lt, base]
  simp only [featureRequirements, true_and, chosenBy]
  apply or_congr_right
  apply exists_congr
  intro i
  apply and_congr_right
  intro li
  obtain ⟨col, mapped⟩ := names i li
  have exactRow := row _ col
  rw [mapped] at exactRow
  exact and_congr exactRow Iff.rfl

theorem selected_requirements (ok : RefreshInputs b p m) (start : VisitStart b p m true l)
    (names : ∀ i, i < m.feat_n → featureId b (featureAt b m i).name)
    (inputs : EffectInputs l p m) :
    ∃ out, Effects l p m m.feat_n out ∧
      (∀ j, j < b.nc → (rowBit out.rrow b.nc p j = true ↔ featureRequirements b p m (sw b.clist j))) ∧
      Both (fun f => effectsCode f l (mul p l.nf) (mul p l.nc) m)
        (fun f => «select_effects$fuel» f l (mul p l.nf) (mul p l.nc) m) ((), out) := by
  obtain ⟨out, steps, ran⟩ := selected_effects inputs
  exact ⟨out, steps, direct_requirements ok start names steps, ran⟩

end

section


variable {b l : L} {nf i p : UInt64}

theorem prepared_feature_names (h : Prepared b l nf) (size : b.marks.size = b.k.toNat)
    (valid : UniverseInputs b false) (lt : i < b.sel_n) :
    let v := initialized { l with nf := nf } b.np
    let m := man b (add b.sel_at i)
    ∀ j, j < m.feat_n → featureId v (featureAt v m j).name := by
  intro v m j lj
  have rows := congrArg L.feats h.features.frame
  change v.feats = b.feats at rows
  have same : featureAt v m j = featureAt b m j := by
    simp only [featureAt, feat, «$block_feat_0», rows]
  rw [same]
  have target : (featureAt b m j).name < b.k :=
    UInt64.lt_iff_toNat_lt.mpr (size ▸ ((valid.manifests i lt).features j lj).2 rfl)
  have seen : universeIds b false (featureAt b m j).name :=
    .inl ⟨i, lt, .inr (.inr ⟨j, lj, .inl ⟨rfl, rfl⟩⟩)⟩
  exact numbered_target h.features target ((h.featIds.2 _).mpr seen)

theorem prepared_effect_inputs (h : Prepared b l nf) (size : b.marks.size = b.k.toNat)
    (valid : UniverseInputs b true) (lt : i < b.sel_n) (inside : p < b.np)
    (fits : b.np.toNat * h.nc.toNat < UInt64.size)
    (deps : ∀ j, j < (man b (add b.sel_at i)).feat_n →
      ValidSpan b (featureDeps (featureAt b (man b (add b.sel_at i)) j))) :
    EffectInputs (initialized { l with nf := nf } b.np) p (man b (add b.sel_at i)) := by
  let m := man b (add b.sel_at i)
  let v := initialized { l with nf := nf } b.np
  have rows := congrArg L.feats h.features.frame
  have ids := congrArg L.ids h.features.frame
  change v.feats = b.feats at rows
  change v.ids = b.ids at ids
  have same (j : UInt64) : featureAt v m j = featureAt b m j := by
    simp only [featureAt, feat, «$block_feat_0», rows]
  change EffectInputs v p m
  constructor
  · intro j lj
    rw [same]
    have span := deps j lj
    refine ⟨?_, ?_, ?_⟩
    · rw [ids]; exact span.extent
    · rw [ids]; exact span.limit
    · intro d mem
      unfold member seen at mem
      rw [ids] at mem
      change d.toNat < l.marks.size
      rw [h.features.maskSize]
      exact size ▸ span.targets d mem
  · intro j lj
    rw [same]
    exact prepared_capability h size ((valid.manifests i lt).features j lj).1
      (fun _ mem => .inl ⟨i, lt, .inr (.inr ⟨j, lj, .inr mem⟩)⟩) inside fits

end

section


variable {b l : L} {p : UInt64} {m : Man}

theorem effects_after_refresh (inputs : EffectInputs b p m) (start : VisitStart b p m true l) :
    EffectInputs l p m ∧ l.nf = b.nf ∧ l.nc = b.nc := by
  obtain ⟨u, closure, result⟩ := start.stages
  rcases result with ⟨impossible, _⟩ | ⟨_, _, saved⟩
  · contradiction
  have frame := congrArg (fun x : L => { x with
    pool := u.pool, diags := u.diags, frow := u.frow, work := u.work }) closure.frame
  change u = { visitReached b p with pool := u.pool, diags := u.diags, frow := u.frow, work := u.work } at frame
  have width := saved.size
  have fields := saved.frame
  rw [frame] at fields width
  rw [fields]
  refine ⟨⟨?_, ?_⟩, rfl, rfl⟩
  · intro i lt
    have dep := inputs.deps i lt
    exact ⟨dep.extent, dep.limit, dep.targets⟩
  · intro i lt
    have cap := inputs.caps i lt
    exact ⟨⟨cap.packed.extent, cap.packed.limit, cap.packed.targets⟩, cap.inside, cap.fits,
      width.trans cap.size, cap.mapped, cap.inverse⟩

theorem visit_requirements (features : ExpansionInputs b p m) (ok : RefreshInputs b p m)
    (size : b.reach.size = b.np.toNat) (selected : Selected b p m)
    (names : ∀ i, i < m.feat_n → featureId b (featureAt b m i).name)
    (inputs : EffectInputs b p m) :
    let current := man b (sw b.psel p)
    ∃ changed v, VisitStart b p m changed v ∧
      Both (fun f => visitStart f b p (mul p b.nf) (mul p b.nc) current)
        (fun f => «prepare_visit$fuel» f b p (mul p b.nf) (mul p b.nc) current) (changed, v) ∧
      (changed = true → ∃ out, Effects v p m m.feat_n out ∧
        (∀ j, j < b.nc → (rowBit out.rrow b.nc p j = true ↔ featureRequirements b p m (sw b.clist j))) ∧
        Both (fun f => effectsCode f v (mul p b.nf) (mul p b.nc) current)
          (fun f => «select_effects$fuel» f v (mul p b.nf) (mul p b.nc) current) ((), out)) := by
  obtain ⟨changed, v, start, ran⟩ := visit_start features ok size selected
  refine ⟨changed, v, start, ran, ?_⟩
  intro yes
  subst changed
  obtain ⟨ready, nf, nc⟩ := effects_after_refresh inputs start
  have result := selected_requirements ok start names ready
  have table : man b (sw b.psel p) = m := manifest_read rfl selected
  rw [nf, nc] at result
  rw [table]
  exact result

end

section


def newRequest (b : L) (bits : Array Bool) :=
  ∃ slot, sbool bits slot = true ∧ sbool b.frow slot = false

structure TransferPrefix (b : L) (p : UInt64) (x : Span) (i : UInt64) (bits : Array Bool) (grew : Bool) : Prop where
  written : featuresWritten b p x i bits
  flag : grew = true ↔ newRequest b bits

variable {b : L} {p i : UInt64} {x : Span} {bits : Array Bool} {grew : Bool}

theorem transfer_start (b : L) (p : UInt64) (x : Span) : TransferPrefix b p x 0 b.frow false :=
  ⟨⟨rfl, by simp [seen]⟩, by simp [newRequest]⟩

theorem transfer_present (valid : FeatureSpan b p x) (lt : i < x.count)
    (current : TransferPrefix b p x i bits grew)
    (set : sbool bits (featureSlot b p (fx b (id_at b (add x.start i)))) = true) :
    TransferPrefix b p x (i + 1) bits grew := by
  refine ⟨⟨current.written.1, ?_⟩, current.flag⟩
  intro slot
  constructor
  · intro hit
    rcases (current.written.2 slot).mp hit with old | ⟨d, mem, eq⟩
    · exact .inl old
    · exact .inr ⟨d, (span_next valid.packed lt d).mpr (.inl mem), eq⟩
  · rintro (old | ⟨d, mem, eq⟩)
    · exact (current.written.2 slot).mpr (.inl old)
    rcases (span_next valid.packed lt d).mp mem with before | same
    · exact (current.written.2 slot).mpr (.inr ⟨d, before, eq⟩)
    · subst d
      rwa [← eq]

theorem transfer_missing (valid : FeatureSpan b p x) (lt : i < x.count)
    (current : TransferPrefix b p x i bits grew)
    (clear : sbool bits (featureSlot b p (fx b (id_at b (add x.start i)))) = false) :
    TransferPrefix b p x (i + 1) (addRequest b p x i bits) true := by
  let d := id_at b (add x.start i)
  let slot := featureSlot b p (fx b d)
  have written := requested_next valid lt current.written
  refine ⟨written, iff_of_true rfl ⟨slot, ?_, ?_⟩⟩
  · exact (written.2 slot).mpr (.inr ⟨d, (span_next valid.packed lt d).mpr (.inr rfl), rfl⟩)
  · cases old : sbool b.frow slot
    · rfl
    · have hit := (current.written.2 slot).mpr (.inl old)
      exact False.elim (Bool.noConfusion (hit.symm.trans clear))

def neededRequest (b : L) (p : UInt64) (x : Span) :=
  ∃ j, j < b.nf ∧ member b x (sw b.flist j) ∧ rowBit b.frow b.nf p j = false

theorem transfer_growth (valid : FeatureSpan b p x)
    (done : TransferPrefix b p x x.count bits grew) :
    grew = true ↔ neededRequest b p x := by
  rw [done.flag]
  constructor
  · rintro ⟨slot, hit, clear⟩
    rcases (done.written.2 slot).mp hit with old | ⟨d, mem, eq⟩
    · simp [clear] at old
    · obtain ⟨lt, mapped⟩ := valid.mapped d mem
      refine ⟨fx b d, lt, by rwa [mapped], ?_⟩
      rwa [← eq] at clear
  · rintro ⟨j, lt, mem, clear⟩
    exact ⟨featureSlot b p j, (feature_cell valid done.written valid.inside lt).mpr
      (.inr ⟨rfl, mem⟩), clear⟩


theorem prepared_transfer {l : L} {nf : UInt64} (h : Prepared b l nf)
    (size : b.marks.size = b.k.toNat) (valid : UniverseInputs b false)
    {i j : UInt64} (lt : i < b.sel_n) (lj : j < (man b (add b.sel_at i)).dep_n)
    (inside : p < b.np) (fits : b.np.toNat * nf.toNat < UInt64.size) :
    FeatureSpan (initialized { l with nf := nf } b.np) p
      (depInterval false (dep b (add (man b (add b.sel_at i)).dep_at j))) :=
  prepared_span h size ((valid.manifests i lt).dependencies j lj)
    (fun _ mem => Or.inl ⟨i, lt, Or.inr (.inl ⟨j, lj, mem⟩)⟩) inside fits
end

section


def transferLoop : Nat → UInt64 → UInt64 → UInt64 → Bool → Dep → L → UInt64 → Unit × L
  | 0 => fun _ _ _ _ _ _ _ => default
  | f + 1 => opentransfer1 (transferLoop f)

def transferCode (f : Nat) := opentransfer (transferLoop f)

def forwarded (b : L) (p : UInt64) (bits : Array Bool) (grew : Bool) :=
  { b with frow := bits, queue := if !sbool b.reach p || grew then b.queue.push p else b.queue }

abbrev transferStepCost : Nat := 5
abbrev transferEndCost : Nat := 6
abbrev transferEntryCost : Nat := 2

variable {b : L} {p : UInt64} {d : Dep}

theorem transfer_loop {i : UInt64} {bits : Array Bool} {grew : Bool}
    (valid : FeatureSpan b p (depInterval false d))
    (le : i.toNat ≤ d.feat_n.toNat)
    (current : TransferPrefix b p (depInterval false d) i bits grew) :
    ∃ out flag, TransferPrefix b p (depInterval false d) d.feat_n out flag ∧
      Both (fun f => transferLoop f i d.feat_n (mul p b.nf) grew d { b with frow := bits } p)
        (fun f => «$block_forward_features_1$fuel» f i d.feat_n (mul p b.nf) grew d
          { b with frow := bits } p) ((), forwarded b p out flag) := by
  by_cases lt : i < d.feat_n
  · have before : i.toNat < d.feat_n.toNat := lt
    have step := successor lt
    cases bit : sbool bits (add (mul p b.nf) (fx { b with frow := bits }
        (id_at { b with frow := bits } (add d.feat_at i))))
    · obtain ⟨out, flag, done, ⟨k, run⟩, j, check⟩ :=
        transfer_loop valid (i := i + 1) (by omega) (transfer_missing valid lt current bit)
      refine ⟨out, flag, done, ⟨k + 1, fun f => ?_⟩, j + transferStepCost, fun f => ?_⟩
      · rw [← Nat.add_assoc, transferLoop]
        simp only [opentransfer1, decide_eq_true lt, bit]
        exact run f
      · rw [← Nat.add_assoc]
        simp only [«$block_forward_features_1$fuel», «$block_forward_features_2$fuel»,
          «$block_forward_features_4$fuel», «$block_forward_features_6$fuel»,
          «$block_forward_features_7$fuel», decide_eq_true lt, bit]
        exact check f
    · obtain ⟨out, flag, done, ⟨k, run⟩, j, check⟩ :=
        transfer_loop valid (i := i + 1) (by omega) (transfer_present valid lt current bit)
      refine ⟨out, flag, done, ⟨k + 1, fun f => ?_⟩, j + transferStepCost, fun f => ?_⟩
      · rw [← Nat.add_assoc, transferLoop]
        simp only [opentransfer1, decide_eq_true lt, bit]
        exact run f
      · rw [← Nat.add_assoc]
        simp only [«$block_forward_features_1$fuel», «$block_forward_features_2$fuel»,
          «$block_forward_features_5$fuel», «$block_forward_features_6$fuel»,
          «$block_forward_features_7$fuel», decide_eq_true lt, bit]
        exact check f
  · have eq := UInt64.toNat_inj.mp (Nat.le_antisymm le (Nat.le_of_not_lt lt))
    subst i
    refine ⟨bits, grew, current, ⟨1, fun f => ?_⟩, transferEndCost, fun f => ?_⟩
    · cases reach : sbool b.reach p <;> cases grew <;>
        simp only [transferLoop, opentransfer1, decide_eq_false lt, forwarded, reach] <;> rfl
    · cases reach : sbool b.reach p <;> cases grew <;>
        simp only [«$block_forward_features_1$fuel», «$block_forward_features_3$fuel»,
          «$block_forward_features_8$fuel», «$block_forward_features_9$fuel»,
          «$block_forward_features_10$fuel», «$block_forward_features_11$fuel»,
          «$block_forward_features_12$fuel», «$block_forward_features_13$fuel»,
          decide_eq_false lt, forwarded, reach] <;> rfl
termination_by d.feat_n.toNat - i.toNat
decreasing_by all_goals omega
end

section


def scheduled (b : L) (p : UInt64) (x : Span) :=
  sbool b.reach p = false ∨ neededRequest b p x

def forwardedQueue (b : L) (p : UInt64) (x : Span) (q : Array UInt64) :=
  (scheduled b p x → q = b.queue.push p) ∧ (¬ scheduled b p x → q = b.queue)

variable {b : L} {p : UInt64} {d : Dep}

theorem transfer_queue {x : Span} {flag : Bool} {out : Array Bool}
    (valid : FeatureSpan b p x) (done : TransferPrefix b p x x.count out flag) :
    forwardedQueue b p x (forwarded b p out flag).queue := by
  have schedule : (!sbool b.reach p || flag) = true ↔ scheduled b p x := by
    simp [scheduled, transfer_growth valid done]
  exact ⟨fun active => ite_eq_left (schedule.mpr active), fun idle => ite_eq_right (mt schedule.mp idle)⟩

theorem transfer_features (valid : FeatureSpan b p (depInterval false d)) :
    ∃ bits queue, requestedFeatures b p (depInterval false d) bits ∧
      forwardedQueue b p (depInterval false d) queue ∧
      Both (fun f => transferCode f b p d) (fun f => «forward_features$fuel» f b p d)
        ((), { b with frow := bits, queue := queue }) := by
  obtain ⟨bits, flag, done, ⟨k, run⟩, j, check⟩ :=
    transfer_loop valid (by simp) (transfer_start b p _)
  refine ⟨bits, (forwarded b p bits flag).queue,
    ⟨done.written.1, fun _ _ => feature_cell valid done.written⟩, transfer_queue valid done,
    ⟨k, fun f => run f⟩, j + transferEntryCost, fun f => ?_⟩
  rw [← Nat.add_assoc]
  simp only [«forward_features$fuel», «$block_forward_features_0$fuel»]
  exact check f
end

section


abbrev dotByte : UInt8 := 46
abbrev zeroByte : UInt8 := 48
abbrev nineByte : UInt8 := 57

def firstBoundary (stop : UInt64 → Bool) (i n v : UInt64) :=
  i.toNat ≤ v.toNat ∧ (i.toNat ≤ n.toNat → v.toNat ≤ n.toNat) ∧ (v.toNat < n.toNat → stop v = true) ∧
    ∀ j : UInt64, i.toNat ≤ j.toNat → j.toNat < v.toNat → stop j = false

theorem boundary_more {stop : UInt64 → Bool} {i n v : UInt64}
    (lt : i < n) (go : stop i = false) (rest : firstBoundary stop (i + 1) n v) :
    firstBoundary stop i n v := by
  obtain ⟨lower, upper, atEnd, earlier⟩ := rest
  have l : i.toNat < n.toNat := lt
  have next := successor lt
  refine ⟨by omega, fun _ => upper (by omega), atEnd, fun j lo hi => ?_⟩
  by_cases eq : j = i
  · rwa [eq]
  have different : j.toNat ≠ i.toNat := fun h => eq (UInt64.toNat_inj.mp h)
  exact earlier j (by omega) hi

abbrev boundaryStepCost : Nat := 5
abbrev boundaryEndCost : Nat := 4
abbrev boundaryEntryCost : Nat := 2

def dotScan : Nat → UInt64 → UInt64 → L → UInt64
  | 0 => fun _ _ _ => default
  | f + 1 => opene1 (dotScan f)

def dotScanCode (f : Nat) := opene (dotScan f)

theorem dotScan_loop (i n : UInt64) (l : L) :
    ∃ v, firstBoundary (fun j => gb l j == dotByte) i n v ∧
      Both (fun f => dotScan f i n l) (fun f => «$block_seg_end_1$fuel» f i n l) v := by
  by_cases ge : i ≥ n
  · refine ⟨i, ⟨Nat.le_refl _, id, fun h => False.elim (Nat.not_lt_of_ge ge h), fun _ _ _ => by omega⟩,
      ⟨1, fun f => ?_⟩, boundaryEndCost, fun f => ?_⟩
    · rw [dotScan]
      simp only [opene1, decide_eq_true ge]
      rfl
    · simp only [«$block_seg_end_1$fuel», «$block_seg_end_3$fuel»,
        «$block_seg_end_5$fuel», «$block_seg_end_6$fuel», decide_eq_true ge]
      rfl
  have lt : i < n := Nat.lt_of_not_ge ge
  cases hit : (gb l i == dotByte)
  · obtain ⟨v, rest, ⟨k, run⟩, j, check⟩ := dotScan_loop (i + 1) n l
    refine ⟨v, boundary_more lt hit rest, ⟨k + 1, fun f => ?_⟩,
      j + boundaryStepCost, fun f => ?_⟩
    · rw [← Nat.add_assoc, dotScan]
      simp only [opene1, decide_eq_false ge, hit]
      exact run f
    · rw [← Nat.add_assoc]
      simp only [«$block_seg_end_1$fuel», «$block_seg_end_4$fuel»,
        «$block_seg_end_5$fuel», «$block_seg_end_7$fuel», «$block_seg_end_8$fuel»,
        decide_eq_false ge, hit]
      exact check f
  · refine ⟨i, ⟨Nat.le_refl _, id, fun _ => hit, fun _ _ _ => by omega⟩,
      ⟨1, fun f => ?_⟩, boundaryEndCost, fun f => ?_⟩
    · rw [dotScan]
      simp only [opene1, decide_eq_false ge, hit]
      rfl
    · simp only [«$block_seg_end_1$fuel», «$block_seg_end_4$fuel»,
        «$block_seg_end_5$fuel», «$block_seg_end_6$fuel», decide_eq_false ge, hit]
      rfl
termination_by n.toNat - i.toNat
decreasing_by
  rw [successor lt]
  have l : i.toNat < n.toNat := lt
  omega

theorem dotScan_total (l : L) (i n : UInt64) :
    ∃ v, firstBoundary (fun j => gb l j == dotByte) i n v ∧
      Both (fun f => dotScanCode f l i n) (fun f => «seg_end$fuel» f l i n) v := by
  obtain ⟨v, done, ⟨k, run⟩, j, check⟩ := dotScan_loop i n l
  refine ⟨v, done, ⟨k, fun f => run f⟩, j + boundaryEntryCost, fun f => ?_⟩
  rw [← Nat.add_assoc]
  simp only [«seg_end$fuel», «$block_seg_end_0$fuel»]
  exact check f

def zeroScan : Nat → UInt64 → UInt64 → L → UInt64
  | 0 => fun _ _ _ => default
  | f + 1 => openk1 (zeroScan f)

def zeroScanCode (f : Nat) := openk (zeroScan f)

theorem zeroScan_loop (i n : UInt64) (l : L) :
    ∃ v, firstBoundary (fun j => gb l j != zeroByte) i n v ∧
      Both (fun f => zeroScan f i n l) (fun f => «$block_skip_zeros_1$fuel» f i n l) v := by
  by_cases ge : i ≥ n
  · refine ⟨i, ⟨Nat.le_refl _, id, fun h => False.elim (Nat.not_lt_of_ge ge h), fun _ _ _ => by omega⟩,
      ⟨1, fun f => ?_⟩, boundaryEndCost, fun f => ?_⟩
    · rw [zeroScan]
      simp only [openk1, decide_eq_true ge]
      rfl
    · simp only [«$block_skip_zeros_1$fuel», «$block_skip_zeros_3$fuel»,
        «$block_skip_zeros_5$fuel», «$block_skip_zeros_6$fuel», decide_eq_true ge]
      rfl
  have lt : i < n := Nat.lt_of_not_ge ge
  cases hit : (gb l i != zeroByte)
  · obtain ⟨v, rest, ⟨k, run⟩, j, check⟩ := zeroScan_loop (i + 1) n l
    refine ⟨v, boundary_more lt hit rest, ⟨k + 1, fun f => ?_⟩,
      j + boundaryStepCost, fun f => ?_⟩
    · rw [← Nat.add_assoc, zeroScan]
      simp only [openk1, decide_eq_false ge, hit]
      exact run f
    · rw [← Nat.add_assoc]
      simp only [«$block_skip_zeros_1$fuel», «$block_skip_zeros_4$fuel»,
        «$block_skip_zeros_5$fuel», «$block_skip_zeros_7$fuel», «$block_skip_zeros_8$fuel»,
        decide_eq_false ge, hit]
      exact check f
  · refine ⟨i, ⟨Nat.le_refl _, id, fun _ => hit, fun _ _ _ => by omega⟩,
      ⟨1, fun f => ?_⟩, boundaryEndCost, fun f => ?_⟩
    · rw [zeroScan]
      simp only [openk1, decide_eq_false ge, hit]
      rfl
    · simp only [«$block_skip_zeros_1$fuel», «$block_skip_zeros_4$fuel»,
        «$block_skip_zeros_5$fuel», «$block_skip_zeros_6$fuel», decide_eq_false ge, hit]
      rfl
termination_by n.toNat - i.toNat
decreasing_by
  rw [successor lt]
  have l : i.toNat < n.toNat := lt
  omega

theorem zeroScan_total (l : L) (i n : UInt64) :
    ∃ v, firstBoundary (fun j => gb l j != zeroByte) i n v ∧
      Both (fun f => zeroScanCode f l i n) (fun f => «skip_zeros$fuel» f l i n) v := by
  obtain ⟨v, done, ⟨k, run⟩, j, check⟩ := zeroScan_loop i n l
  refine ⟨v, done, ⟨k, fun f => run f⟩, j + boundaryEntryCost, fun f => ?_⟩
  rw [← Nat.add_assoc]
  simp only [«skip_zeros$fuel», «$block_skip_zeros_0$fuel»]
  exact check f
end

section


def digitScan : Nat → UInt64 → UInt64 → L → UInt64 → Bool
  | 0 => fun _ _ _ _ => default
  | f + 1 => opena1 (digitScan f)

def digitScanCode (f : Nat) := opena (digitScan f)

def decimalRange (l : L) (off i n : UInt64) :=
  ∀ j : UInt64, i.toNat ≤ j.toNat → j.toNat < n.toNat →
    ¬ gb l (add off j) < zeroByte ∧ ¬ gb l (add off j) > nineByte

abbrev digitDoneCost : Nat := 2
abbrev digitFailCost : Nat := 5
abbrev digitMoreCost : Nat := 7
abbrev digitEntryCost : Nat := 2

theorem digitScan_loop (i n : UInt64) (l : L) (off : UInt64) :
    ∃ result, (result = true ↔ decimalRange l off i n) ∧
      Both (fun f => digitScan f i n l off)
        (fun f => «$block_all_digits_1$fuel» f i n l off) result := by
  by_cases lt : i < n
  · have bound : i.toNat < n.toNat := lt
    by_cases low : gb l (add off i) < zeroByte
    · refine ⟨false, iff_of_false (by decide) (fun h => (h i (Nat.le_refl _) bound).1 low),
        ⟨1, fun f => ?_⟩, digitFailCost, fun f => ?_⟩
      · rw [digitScan]
        simp only [opena1, decide_eq_true lt, decide_eq_true low]
        rfl
      · simp only [«$block_all_digits_1$fuel», «$block_all_digits_2$fuel», «$block_all_digits_4$fuel»,
          «$block_all_digits_6$fuel», «$block_all_digits_7$fuel», decide_eq_true lt, decide_eq_true low]
        rfl
    by_cases high : gb l (add off i) > nineByte
    · refine ⟨false, iff_of_false (by decide) (fun h => (h i (Nat.le_refl _) bound).2 high),
        ⟨1, fun f => ?_⟩, digitFailCost, fun f => ?_⟩
      · rw [digitScan]
        simp only [opena1, decide_eq_true lt, decide_eq_false low, decide_eq_true high]
        rfl
      · simp only [«$block_all_digits_1$fuel», «$block_all_digits_2$fuel», «$block_all_digits_5$fuel»,
          «$block_all_digits_6$fuel», «$block_all_digits_7$fuel», decide_eq_true lt, decide_eq_false low,
          decide_eq_true high]
        rfl
    obtain ⟨result, digits, ⟨k, run⟩, j, check⟩ := digitScan_loop (i + 1) n l off
    refine ⟨result, ?_, ⟨k + 1, fun f => ?_⟩, j + digitMoreCost, fun f => ?_⟩
    · rw [digits]
      have next := successor lt
      constructor
      · intro rest m lo hi
        by_cases eq : m.toNat = i.toNat
        · rw [UInt64.toNat_inj.mp eq]
          exact ⟨low, high⟩
        exact rest m (by omega) hi
      · exact fun all m lo hi => all m (by omega) hi
    · rw [← Nat.add_assoc, digitScan]
      simp only [opena1, decide_eq_true lt, decide_eq_false low, decide_eq_false high]
      exact run f
    · rw [← Nat.add_assoc]
      simp only [«$block_all_digits_1$fuel», «$block_all_digits_2$fuel», «$block_all_digits_5$fuel»,
        «$block_all_digits_6$fuel», «$block_all_digits_8$fuel», «$block_all_digits_9$fuel»,
        «$block_all_digits_11$fuel», decide_eq_true lt, decide_eq_false low, decide_eq_false high]
      exact check f
  · have bound : ¬ i.toNat < n.toNat := lt
    refine ⟨true, iff_of_true rfl (fun _ _ _ => by omega), ⟨1, fun f => ?_⟩, digitDoneCost, fun f => ?_⟩
    · rw [digitScan]
      simp only [opena1, decide_eq_false lt]
      rfl
    · simp only [«$block_all_digits_1$fuel», «$block_all_digits_3$fuel», decide_eq_false lt]
      rfl
termination_by n.toNat - i.toNat
decreasing_by
  rw [successor lt]
  omega

theorem digitScan_total (l : L) (off n : UInt64) :
    ∃ result, (result = true ↔ decimalRange l off 0 n) ∧
      Both (fun f => digitScanCode f l off n) (fun f => «all_digits$fuel» f l off n) result := by
  obtain ⟨result, done, ⟨k, run⟩, j, check⟩ := digitScan_loop 0 n l off
  refine ⟨result, done, ⟨k, fun f => run f⟩, j + digitEntryCost, fun f => ?_⟩
  rw [← Nat.add_assoc]
  simp only [«all_digits$fuel», «$block_all_digits_0$fuel»]
  exact check f
end

section


def identifierLoop : Nat → UInt64 → UInt64 → UInt64 → UInt64 → Bool → Bool → L → UInt64
  | 0 => fun _ _ _ _ _ _ _ => default
  | f + 1 =>
    let tail := openi16 (identifierLoop f)
    let order := openi13 (openi17 (zeroScanCode f) (compareBytes f) tail)
      (openi18 (compareBytes f) tail) (openi15 (compareBytes f) tail)
    openi5 (dotScanCode f) (openi9 (dotScanCode f) (digitScanCode f) order)

def identifierCode (f : Nat) := openi (identifierLoop f)
def prereleaseCode (f : Nat) := openp (identifierCode f)

def IdentifierResult (ae be pa pb : UInt64) (done build : Bool) (l : L) :=
  ∃ v, Both (fun f => identifierLoop f ae be pa pb done build l)
    (fun f => «$block_ident_ord_5$fuel» f ae be pa pb done build l) v

def NextSegment (ae be ea : UInt64) (build : Bool) (l : L) :=
  ea < ae → ∀ pb done, IdentifierResult ae be (inc ea) pb done build l

def IdentifierTail (ae be pb : UInt64) (done : Bool) (ea eb : UInt64)
    (build : Bool) (l : L) (o : UInt64) :=
  ∃ v, Both (fun f => openi16 (identifierLoop f) ae be pb done ea eb build l o)
    (fun f => «$block_ident_ord_16$fuel» f ae be pb done ea eb build l o) v

abbrev identUnequalCost : Nat := 2
abbrev identFinishedCost : Nat := 9
abbrev identNextCost : Nat := 7

theorem identifier_tail (ae be pb : UInt64) (done : Bool) (ea eb : UInt64)
    (build : Bool) (l : L) (next : NextSegment ae be ea build l) (o : UInt64) :
    IdentifierTail ae be pb done ea eb build l o := by
  by_cases diff : (o != sameOrder) = true
  · refine ⟨o, ⟨0, fun f => ?_⟩, identUnequalCost, fun f => ?_⟩
    · simp only [openi16, diff]
      rfl
    · simp only [«$block_ident_ord_16$fuel», «$block_ident_ord_35$fuel», diff]
      rfl
  have eq := Bool.eq_false_iff.mpr diff
  by_cases left : ea ≥ ae
  · refine ⟨if decide (eb ≥ be) || done then sameOrder else earlier,
      ⟨0, fun f => ?_⟩, identFinishedCost, fun f => ?_⟩
    · cases done <;> by_cases right : eb ≥ be <;>
        simp only [openi16, eq, decide_eq_true left, right] <;> rfl
    · cases done <;> by_cases right : eb ≥ be <;>
        simp only [«$block_ident_ord_16$fuel», «$block_ident_ord_36$fuel», «$block_ident_ord_37$fuel»,
          «$block_ident_ord_39$fuel», «$block_ident_ord_40$fuel», «$block_ident_ord_41$fuel»,
          «$block_ident_ord_42$fuel», «$block_ident_ord_6$fuel», «$block_ident_ord_46$fuel»,
          «$block_ident_ord_47$fuel», «$block_ident_ord_48$fuel»,
          eq, decide_eq_true left, right] <;> rfl
  have lt : ea < ae := Nat.lt_of_not_ge left
  by_cases right : eb ≥ be
  · obtain ⟨v, ⟨k, run⟩, j, check⟩ := next lt pb true
    refine ⟨v, ⟨k, fun f => ?_⟩, j + identNextCost, fun f => ?_⟩
    · simp only [openi16, eq, decide_eq_false left, decide_eq_true right]
      exact run f
    · rw [← Nat.add_assoc]
      simp only [«$block_ident_ord_16$fuel», «$block_ident_ord_36$fuel», «$block_ident_ord_37$fuel»,
        «$block_ident_ord_39$fuel», «$block_ident_ord_41$fuel», «$block_ident_ord_43$fuel»,
        «$block_ident_ord_44$fuel»,
        eq, decide_eq_false left, decide_eq_true right]
      exact check f
  · obtain ⟨v, ⟨k, run⟩, j, check⟩ := next lt (inc eb) done
    refine ⟨v, ⟨k, fun f => ?_⟩, j + identNextCost, fun f => ?_⟩
    · simp only [openi16, eq, decide_eq_false left, decide_eq_false right]
      exact run f
    · rw [← Nat.add_assoc]
      simp only [«$block_ident_ord_16$fuel», «$block_ident_ord_36$fuel», «$block_ident_ord_37$fuel»,
        «$block_ident_ord_40$fuel», «$block_ident_ord_41$fuel», «$block_ident_ord_43$fuel»,
        «$block_ident_ord_44$fuel»,
        eq, decide_eq_false left, decide_eq_false right]
      exact check f
end

section


abbrev identBuildCost : Nat := 6
abbrev identZerosBudget : Nat := 5
abbrev identBytesBudget : Nat := 4
abbrev identShortBudget : Nat := 2

theorem build_segment (ae be pa pb : UInt64) (done : Bool) (ea eb : UInt64)
    (build : Bool) (l : L) (next : NextSegment ae be ea build l) :
    ∃ v, Both (fun f => openi17 (zeroScanCode f) (compareBytes f) (openi16 (identifierLoop f))
      ae be pa pb done ea eb build l)
      (fun f => «$block_ident_ord_17$fuel» f ae be pa pb done ea eb build l) v := by
  obtain ⟨ta, _, left⟩ := zeroScan_total l pa ea
  obtain ⟨tb, _, right⟩ := zeroScan_total l pb eb
  obtain ⟨o, bytes⟩ := compare_bytes l ta (ea - ta) tb (eb - tb)
  let len := ord (ea - ta) (eb - tb)
  let result := if len != sameOrder then len else if o != sameOrder then o else ord (ea - pa) (eb - pb)
  obtain ⟨v, tail⟩ := identifier_tail ae be pb done ea eb build l next result
  obtain ⟨a, ra, ca⟩ := left.bound
  obtain ⟨b, rb, cb⟩ := right.bound
  obtain ⟨c, rc, cc⟩ := bytes.bound
  obtain ⟨d, rd, cd⟩ := tail.bound
  let k := a + b + c + d
  refine ⟨v, ⟨k, fun f => ?_⟩, k + identBuildCost, fun f => ?_⟩
  · have x := ra (f + k) (by unfold k; omega)
    have y := rb (f + k) (by unfold k; omega)
    have z := rc (f + k) (by unfold k; omega)
    have t := rd (f + k) (by unfold k; omega)
    simp only [openi17, x, y, z]
    by_cases lenEq : (len != sameOrder) = true <;> by_cases oEq : (o != sameOrder) = true <;>
      simp only [result, len, sameOrder, lenEq, oEq] at t ⊢ <;> exact t
  · have x := ca (f + k + identZerosBudget) (by unfold k; omega)
    have y := cb (f + k + identZerosBudget) (by unfold k; omega)
    have z := cc (f + k + identBytesBudget) (by unfold k; omega)
    have t := cd (f + k) (by unfold k; omega)
    have shorter := cd (f + k + identShortBudget) (by unfold k; omega)
    unfold identZerosBudget at x y
    unfold identBytesBudget at z
    rw [← Nat.add_assoc]
    simp only [«$block_ident_ord_17$fuel», «$block_ident_ord_20$fuel», «$block_ident_ord_21$fuel»,
      «$block_ident_ord_22$fuel», «$block_ident_ord_23$fuel», «$block_ident_ord_24$fuel»,
      «$block_ident_ord_25$fuel», «$block_ident_ord_19$fuel»,
      x, y, z, Bind.bind, Option.bind]
    by_cases lenEq : (len != sameOrder) = true <;> by_cases oEq : (o != sameOrder) = true <;>
      simp only [result, len, sameOrder, lenEq, oEq] at t shorter ⊢ <;>
      first | exact t | exact shorter
end

section


abbrev identNumericCost : Nat := 4
abbrev identTextCost : Nat := 5
abbrev identCompareBudget : Nat := 2

theorem numeric_segment (ae be pa pb : UInt64) (done : Bool) (ea eb : UInt64)
    (build : Bool) (l : L) (next : NextSegment ae be ea build l) :
    ∃ v, Both (fun f => openi18 (compareBytes f) (openi16 (identifierLoop f))
      ae be pa pb done ea eb build l)
      (fun f => «$block_ident_ord_18$fuel» f ae be pa pb done ea eb build l) v := by
  obtain ⟨o, bytes⟩ := compare_bytes l pa (ea - pa) pb (eb - pb)
  let len := ord (ea - pa) (eb - pb)
  obtain ⟨v, tail⟩ := identifier_tail ae be pb done ea eb build l next (if len != sameOrder then len else o)
  obtain ⟨a, ra, ca⟩ := bytes.bound
  obtain ⟨b, rb, cb⟩ := tail.bound
  let k := a + b
  refine ⟨v, ⟨k, fun f => ?_⟩, k + identNumericCost, fun f => ?_⟩
  · have x := ra (f + k) (by unfold k; omega)
    have y := rb (f + k) (by unfold k; omega)
    by_cases h : (len != sameOrder) = true <;> simp only [openi18, x, len, sameOrder, h] at y ⊢ <;> exact y
  · have x := ca (f + k + identCompareBudget) (by unfold k; omega)
    have y := cb (f + k) (by unfold k; omega)
    unfold identCompareBudget at x
    rw [← Nat.add_assoc]
    simp only [«$block_ident_ord_18$fuel», «$block_ident_ord_26$fuel», «$block_ident_ord_27$fuel»,
      «$block_ident_ord_28$fuel», «$block_ident_ord_19$fuel»,
      x, Bind.bind, Option.bind]
    by_cases h : (len != sameOrder) = true <;> simp only [len, sameOrder, h] at y ⊢ <;> exact y

theorem text_segment (ae be pa pb : UInt64) (done : Bool) (ea eb : UInt64)
    (da db build : Bool) (l : L) (next : NextSegment ae be ea build l) :
    ∃ v, Both (fun f => openi15 (compareBytes f) (openi16 (identifierLoop f))
      ae be pa pb done ea eb da db build l)
      (fun f => «$block_ident_ord_15$fuel» f ae be pa pb done ea eb da db build l) v := by
  obtain ⟨o, bytes⟩ := compare_bytes l pa (ea - pa) pb (eb - pb)
  obtain ⟨v, tail⟩ := identifier_tail ae be pb done ea eb build l next
    (if da then earlier else if db then later else o)
  obtain ⟨a, ra, ca⟩ := bytes.bound
  obtain ⟨b, rb, cb⟩ := tail.bound
  let k := a + b
  refine ⟨v, ⟨k, fun f => ?_⟩, k + identTextCost, fun f => ?_⟩
  · have x := ra (f + k) (by unfold k; omega)
    have y := rb (f + k) (by unfold k; omega)
    cases da <;> cases db <;> simp only [openi15, x] <;> exact y
  · have x := ca (f + k + identCompareBudget) (by unfold k; omega)
    have y := cb (f + k) (by unfold k; omega)
    have short := cb (f + k + identShortBudget) (by unfold k; omega)
    unfold identCompareBudget at x
    rw [← Nat.add_assoc]
    cases da <;> cases db <;>
      simp only [«$block_ident_ord_15$fuel», «$block_ident_ord_29$fuel», «$block_ident_ord_30$fuel»,
        «$block_ident_ord_31$fuel», «$block_ident_ord_32$fuel», «$block_ident_ord_33$fuel»,
        «$block_ident_ord_34$fuel»,
        x, Bind.bind, Option.bind] <;> first | exact y | exact short
end

section


def identifierBranch (f : Nat) :=
  let tail := openi16 (identifierLoop f)
  openi13 (openi17 (zeroScanCode f) (compareBytes f) tail)
    (openi18 (compareBytes f) tail) (openi15 (compareBytes f) tail)

abbrev identBranchCost : Nat := 2
abbrev identTestCost : Nat := 2

theorem identifier_branch (ae be pa pb : UInt64) (done : Bool) (ea eb : UInt64)
    (da db build : Bool) (l : L) (next : NextSegment ae be ea build l) (digits : Bool) :
    ∃ v, Both (fun f => identifierBranch f ae be pa pb done ea eb da db build l digits)
      (fun f => «$block_ident_ord_13$fuel» f ae be pa pb done ea eb da db build l digits) v := by
  cases digits
  · obtain ⟨v, ⟨k, run⟩, j, check⟩ := text_segment ae be pa pb done ea eb da db build l next
    refine ⟨v, ⟨k, fun f => run f⟩, j + 1, fun f => ?_⟩
    rw [← Nat.add_assoc]
    simp only [«$block_ident_ord_13$fuel»]
    exact check f
  cases build
  · obtain ⟨v, ⟨k, run⟩, j, check⟩ := numeric_segment ae be pa pb done ea eb false l next
    refine ⟨v, ⟨k, fun f => run f⟩, j + identBranchCost, fun f => ?_⟩
    rw [← Nat.add_assoc]
    simp only [«$block_ident_ord_13$fuel», «$block_ident_ord_14$fuel»]
    exact check f
  · obtain ⟨v, ⟨k, run⟩, j, check⟩ := build_segment ae be pa pb done ea eb true l next
    refine ⟨v, ⟨k, fun f => run f⟩, j + identBranchCost, fun f => ?_⟩
    rw [← Nat.add_assoc]
    simp only [«$block_ident_ord_13$fuel», «$block_ident_ord_14$fuel»]
    exact check f

theorem identifier_test (ae be pa pb : UInt64) (done : Bool) (ea : UInt64)
    (build : Bool) (l : L) (next : NextSegment ae be ea build l) :
    ∃ v, Both (fun f => openi9 (dotScanCode f) (digitScanCode f) (identifierBranch f)
      ae be pa pb done ea build l)
      (fun f => «$block_ident_ord_9$fuel» f ae be pa pb done ea build l) v := by
  obtain ⟨eb, _, boundary⟩ := dotScan_total l pb be
  obtain ⟨da, _, left⟩ := digitScan_total l pa (ea - pa)
  obtain ⟨db, _, right⟩ := digitScan_total l pb (eb - pb)
  obtain ⟨v, branch⟩ := identifier_branch ae be pa pb done ea eb da db build l next (da && db)
  obtain ⟨a, ra, ca⟩ := boundary.bound
  obtain ⟨b, rb, cb⟩ := left.bound
  obtain ⟨c, rc, cc⟩ := right.bound
  obtain ⟨d, rd, cd⟩ := branch.bound
  let k := a + b + c + d
  refine ⟨v, ⟨k, fun f => ?_⟩, k + identTestCost, fun f => ?_⟩
  · have x := ra (f + k) (by unfold k; omega)
    have y := rb (f + k) (by unfold k; omega)
    have z := rc (f + k) (by unfold k; omega)
    have t := rd (f + k) (by unfold k; omega)
    simp only [openi9, x, y, z]
    cases da <;> exact t
  · have x := ca (f + k + 1) (by unfold k; omega)
    have y := cb (f + k + 1) (by unfold k; omega)
    have z := cc (f + k + 1) (by unfold k; omega)
    have t := cd (f + k) (by unfold k; omega)
    rw [← Nat.add_assoc]
    simp only [«$block_ident_ord_9$fuel», «$block_ident_ord_11$fuel», «$block_ident_ord_12$fuel»,
      x, y, z, Bind.bind, Option.bind]
    cases da <;> exact t
end

section


abbrev identHeadCost : Nat := 2
abbrev identEqualCost : Nat := 3
abbrev identEntryCost : Nat := 4

theorem identifier_loop (ae be pa pb : UInt64) (done build : Bool) (l : L) :
    IdentifierResult ae be pa pb done build l := by
  obtain ⟨ea, boundary, first⟩ := dotScan_total l pa ae
  obtain ⟨a, ra, ca⟩ := first.bound
  cases done
  · have next : NextSegment ae be ea build l := by
      intro lt pos finished
      exact identifier_loop ae be (inc ea) pos finished build l
    obtain ⟨v, tail⟩ := identifier_test ae be pa pb false ea build l next
    obtain ⟨b, rb, cb⟩ := tail.bound
    let k := a + b
    refine ⟨v, ⟨k + 1, fun f => ?_⟩, k + identHeadCost, fun f => ?_⟩
    · have x := ra (f + k) (by unfold k; omega)
      have y := rb (f + k) (by unfold k; omega)
      rw [← Nat.add_assoc, identifierLoop]
      simp only [openi5, x]
      exact y
    · have x := ca (f + k + 1) (by unfold k; omega)
      have y := cb (f + k) (by unfold k; omega)
      rw [← Nat.add_assoc]
      simp only [«$block_ident_ord_5$fuel», «$block_ident_ord_8$fuel», x, Bind.bind, Option.bind]
      exact y
  · refine ⟨later, ⟨a + 1, fun f => ?_⟩, a + identHeadCost, fun f => ?_⟩
    · have x := ra (f + a) (by omega)
      rw [← Nat.add_assoc, identifierLoop]
      simp only [openi5, x]
      rfl
    · have x := ca (f + a + 1) (by omega)
      rw [← Nat.add_assoc]
      simp only [«$block_ident_ord_5$fuel», «$block_ident_ord_7$fuel», x, Bind.bind, Option.bind]
      rfl
termination_by ae.toNat - pa.toNat
decreasing_by
  have pos := boundary.1
  have limit : ea.toNat < ae.toNat := lt
  change ae.toNat - (ea + 1).toNat < _
  rw [successor lt]
  omega

theorem identifier_total (l : L) (a b : UInt64) (build : Bool) :
    ∃ v, Both (fun f => identifierCode f l a b build)
      (fun f => «ident_ord$fuel» f l a b build) v := by
  cases eq : (a == b)
  · obtain ⟨v, ⟨k, run⟩, j, check⟩ := identifier_loop (add (soff l a) (slen l a))
      (add (soff l b) (slen l b)) (soff l a) (soff l b) false build l
    refine ⟨v, ⟨k, fun f => ?_⟩, j + identEntryCost, fun f => ?_⟩
    · simp only [identifierCode, openi, eq]
      exact run f
    · rw [← Nat.add_assoc]
      simp only [«ident_ord$fuel», «$block_ident_ord_0$fuel», «$block_ident_ord_2$fuel», «$block_ident_ord_3$fuel», eq]
      exact check f
  · refine ⟨sameOrder, ⟨0, fun f => ?_⟩, identEqualCost, fun f => ?_⟩
    · simp only [identifierCode, openi, eq]
      rfl
    · simp only [«ident_ord$fuel», «$block_ident_ord_0$fuel», «$block_ident_ord_1$fuel», eq]
      rfl
end

section


abbrev prereleaseCost : Nat := 8

def prereleaseDecision (l : L) (a b identifiers : UInt64) :=
  if a == b then sameOrder else if slen l a == 0 then later else if slen l b == 0 then earlier else identifiers

theorem prerelease_order (l : L) (a b : UInt64) :
    ∃ o, Both (fun f => identifierCode f l a b false)
        (fun f => «ident_ord$fuel» f l a b false) o ∧
      Both (fun f => prereleaseCode f l a b) (fun f => «pre_ord$fuel» f l a b)
        (prereleaseDecision l a b o) := by
  obtain ⟨o, both⟩ := identifier_total l a b false
  obtain ⟨⟨k, run⟩, j, check⟩ := both
  refine ⟨o, ⟨⟨k, run⟩, j, check⟩, ⟨k, fun f => ?_⟩, j + prereleaseCost, fun f => ?_⟩
  · simp only [prereleaseCode, openp, prereleaseDecision, run f]
    cases (a == b) <;> cases (slen l a == 0) <;> cases (slen l b == 0) <;> rfl
  · rw [← Nat.add_assoc]
    simp only [«pre_ord$fuel», «$block_pre_ord_0$fuel», «$block_pre_ord_1$fuel»,
      «$block_pre_ord_2$fuel», «$block_pre_ord_3$fuel», «$block_pre_ord_5$fuel»,
      «$block_pre_ord_6$fuel», «$block_pre_ord_7$fuel», «$block_pre_ord_9$fuel»,
      «$block_pre_ord_10$fuel», «$block_pre_ord_11$fuel», prereleaseDecision, check f]
    cases (a == b) <;> cases (slen l a == 0) <;> cases (slen l b == 0) <;> rfl
end

section


abbrev rangeCompareCost : Nat := 12
abbrev caretCompareCost : Nat := 16
abbrev caretShortBudget : Nat := 2

def exactVersion (c : Cmp) (v : Ver) :=
  if v.major != c.major then false
  else if (if c.has_minor then v.minor != c.minor else false) then false
  else if (if c.has_patch then v.patch != c.patch else false) then false
  else v.pre == c.pre

def greaterVersion (c : Cmp) (v : Ver) (o : UInt64) :=
  if v.major != c.major then decide (v.major > c.major)
  else if !c.has_minor then false
  else if v.minor != c.minor then decide (v.minor > c.minor)
  else if !c.has_patch then false
  else if v.patch != c.patch then decide (v.patch > c.patch)
  else o == later

def lessVersion (c : Cmp) (v : Ver) (o : UInt64) :=
  if v.major != c.major then decide (v.major < c.major)
  else if !c.has_minor then false
  else if v.minor != c.minor then decide (v.minor < c.minor)
  else if !c.has_patch then false
  else if v.patch != c.patch then decide (v.patch < c.patch)
  else o == earlier

def tildeVersion (c : Cmp) (v : Ver) (o : UInt64) :=
  if v.major != c.major then false
  else if (if c.has_minor then v.minor != c.minor else false) then false
  else if (if c.has_patch then v.patch != c.patch else false) then decide (v.patch > c.patch)
  else o != earlier

def caretVersion (c : Cmp) (v : Ver) (o : UInt64) :=
  if v.major != c.major then false
  else if !c.has_minor then true
  else if !c.has_patch then
    if decide (c.major > 0) then decide (v.minor ≥ c.minor) else v.minor == c.minor
  else if decide (c.major > 0) then
    if v.minor != c.minor then decide (v.minor > c.minor)
    else if v.patch != c.patch then decide (v.patch > c.patch)
    else o != earlier
  else if decide (c.minor > 0) then
    if v.minor != c.minor then false
    else if v.patch != c.patch then decide (v.patch > c.patch)
    else o != earlier
  else if (if v.minor != c.minor then true else v.patch != c.patch) then false
  else o != earlier

def PreResult (l : L) (c : Cmp) (v : Ver) (o : UInt64) :=
  Both (fun f => prereleaseCode f l v.pre c.pre)
    (fun f => «pre_ord$fuel» f l v.pre c.pre) o

variable {l : L} {c : Cmp} {v : Ver} {o : UInt64}

theorem greater_version (pre : PreResult l c v o) :
    Both (fun f => opengreater (prereleaseCode f) l c v)
      (fun f => «greater$fuel» f l c v) (greaterVersion c v o) := by
  obtain ⟨⟨k, run⟩, j, check⟩ := pre
  refine ⟨⟨k, fun f => ?_⟩, j + rangeCompareCost, fun f => ?_⟩
  · simp only [opengreater, greaterVersion, run f]
    repeat' first | rfl | split
  · rw [← Nat.add_assoc]
    simp only [«greater$fuel»,
      «$block_greater_0$fuel», «$block_greater_1$fuel», «$block_greater_2$fuel»,
      «$block_greater_3$fuel», «$block_greater_5$fuel», «$block_greater_6$fuel»,
      «$block_greater_7$fuel», «$block_greater_9$fuel», «$block_greater_10$fuel»,
      «$block_greater_11$fuel», «$block_greater_13$fuel», «$block_greater_14$fuel»,
      «$block_greater_15$fuel», «$block_greater_17$fuel», «$block_greater_18$fuel»,
      «$block_greater_19$fuel»,
      greaterVersion, check f, Bind.bind, Option.bind]
    repeat' first | rfl | split

theorem less_version (pre : PreResult l c v o) :
    Both (fun f => openless (prereleaseCode f) l c v)
      (fun f => «less$fuel» f l c v) (lessVersion c v o) := by
  obtain ⟨⟨k, run⟩, j, check⟩ := pre
  refine ⟨⟨k, fun f => ?_⟩, j + rangeCompareCost, fun f => ?_⟩
  · simp only [openless, lessVersion, run f]
    repeat' first | rfl | split
  · rw [← Nat.add_assoc]
    simp only [«less$fuel»,
      «$block_less_0$fuel», «$block_less_1$fuel», «$block_less_2$fuel»,
      «$block_less_3$fuel», «$block_less_5$fuel», «$block_less_6$fuel»,
      «$block_less_7$fuel», «$block_less_9$fuel», «$block_less_10$fuel»,
      «$block_less_11$fuel», «$block_less_13$fuel», «$block_less_14$fuel»,
      «$block_less_15$fuel», «$block_less_17$fuel», «$block_less_18$fuel»,
      «$block_less_19$fuel»,
      lessVersion, check f, Bind.bind, Option.bind]
    repeat' first | rfl | split

theorem tilde_version (pre : PreResult l c v o) :
    Both (fun f => opentilde (prereleaseCode f) l c v)
      (fun f => «tilde$fuel» f l c v) (tildeVersion c v o) := by
  obtain ⟨⟨k, run⟩, j, check⟩ := pre
  refine ⟨⟨k, fun f => ?_⟩, j + rangeCompareCost, fun f => ?_⟩
  · simp only [opentilde, tildeVersion, run f]
    repeat' first | rfl | split
  · rw [← Nat.add_assoc]
    simp only [«tilde$fuel»,
      «$block_tilde_0$fuel», «$block_tilde_1$fuel», «$block_tilde_2$fuel»,
      «$block_tilde_3$fuel», «$block_tilde_5$fuel», «$block_tilde_6$fuel»,
      «$block_tilde_7$fuel», «$block_tilde_8$fuel», «$block_tilde_9$fuel»,
      «$block_tilde_10$fuel», «$block_tilde_12$fuel», «$block_tilde_13$fuel»,
      «$block_tilde_14$fuel», «$block_tilde_15$fuel», «$block_tilde_16$fuel»,
      «$block_tilde_17$fuel»,
      tildeVersion, check f, Bind.bind, Option.bind]
    repeat' first | rfl | split

theorem caret_version (pre : PreResult l c v o) :
    Both (fun f => opencaret (prereleaseCode f) l c v)
      (fun f => «caret$fuel» f l c v) (caretVersion c v o) := by
  obtain ⟨⟨k, run⟩, j, check⟩ := pre
  refine ⟨⟨k, fun f => ?_⟩, j + caretCompareCost, fun f => ?_⟩
  · simp only [opencaret, caretVersion, run f]
    repeat' first | rfl | split
  · rw [← Nat.add_assoc]
    have short := check (f + caretShortBudget)
    rw [Nat.add_right_comm] at short
    unfold caretShortBudget at short
    simp only [«caret$fuel»,
      «$block_caret_0$fuel», «$block_caret_1$fuel», «$block_caret_2$fuel»,
      «$block_caret_3$fuel», «$block_caret_5$fuel», «$block_caret_6$fuel»,
      «$block_caret_7$fuel», «$block_caret_9$fuel», «$block_caret_10$fuel»,
      «$block_caret_11$fuel», «$block_caret_12$fuel», «$block_caret_13$fuel»,
      «$block_caret_14$fuel», «$block_caret_17$fuel», «$block_caret_18$fuel»,
      «$block_caret_19$fuel», «$block_caret_20$fuel», «$block_caret_21$fuel»,
      «$block_caret_22$fuel», «$block_caret_24$fuel», «$block_caret_25$fuel»,
      «$block_caret_26$fuel», «$block_caret_28$fuel», «$block_caret_29$fuel»,
      «$block_caret_30$fuel», «$block_caret_31$fuel», «$block_caret_32$fuel»,
      «$block_caret_33$fuel», «$block_caret_35$fuel», «$block_caret_36$fuel»,
      «$block_caret_37$fuel», «$block_caret_39$fuel», «$block_caret_40$fuel»,
      «$block_caret_41$fuel», «$block_caret_42$fuel», «$block_caret_43$fuel»,
      «$block_caret_44$fuel»,
      caretVersion, check f, short, Bind.bind, Option.bind]
    repeat' first | rfl | split
end

section


abbrev exactOp : UInt64 := 0
abbrev greaterOp : UInt64 := 1
abbrev greaterEqOp : UInt64 := 2
abbrev lessOp : UInt64 := 3
abbrev lessEqOp : UInt64 := 4
abbrev tildeOp : UInt64 := 5
abbrev caretOp : UInt64 := 6
abbrev wildcardOp : UInt64 := 7

def versionDecision (c : Cmp) (v : Ver) (o : UInt64) :=
  if c.op == exactOp || c.op == wildcardOp then exactVersion c v
  else if c.op == greaterOp then greaterVersion c v o
  else if c.op == greaterEqOp then exactVersion c v || greaterVersion c v o
  else if c.op == lessOp then lessVersion c v o
  else if c.op == lessEqOp then exactVersion c v || lessVersion c v o
  else if c.op == tildeOp then tildeVersion c v o
  else if c.op == caretOp then caretVersion c v o
  else false

def comparatorCode (f : Nat) :=
  opencomparator (opengreater (prereleaseCode f)) (openless (prereleaseCode f))
    (opentilde (prereleaseCode f)) (opencaret (prereleaseCode f))

theorem exact_version (l : L) (c : Cmp) (v : Ver) : «exact» l c v = exactVersion c v := by
  simp only [«exact», exactVersion, «$block_exact_0», «$block_exact_2», «$block_exact_3»,
    «$block_exact_5», «$block_exact_6», «$block_exact_7», «$block_exact_9», «$block_exact_10»,
    «$block_exact_12», «$block_exact_13», «$block_exact_14», «$block_exact_16», «$block_exact_17»]
  repeat' first | rfl | split

theorem comparator_decision {l : L} {c : Cmp} {v : Ver} {o : UInt64} (pre : PreResult l c v o) :
    Both (fun f => comparatorCode f l c v) (fun f => «matches_impl$fuel» f l c v)
      (versionDecision c v o) := by
  obtain ⟨a, ra, ca⟩ := (greater_version pre).bound
  obtain ⟨b, rb, cb⟩ := (less_version pre).bound
  obtain ⟨d, rd, cd⟩ := (tilde_version pre).bound
  obtain ⟨e, re, ce⟩ := (caret_version pre).bound
  let k := a + b + d + e
  refine ⟨⟨k, fun f => ?_⟩, k + 1, fun f => ?_⟩
  · have gt := ra (f + k) (by unfold k; omega)
    have lt := rb (f + k) (by unfold k; omega)
    have til := rd (f + k) (by unfold k; omega)
    have car := re (f + k) (by unfold k; omega)
    simp only [comparatorCode, opencomparator, gt, lt, til, car, versionDecision, exact_version]
    cases (c.op == exactOp) <;> cases (exactVersion c v) <;> repeat' first | rfl | split
  · have gt := ca (f + k) (by unfold k; omega)
    have lt := cb (f + k) (by unfold k; omega)
    have til := cd (f + k) (by unfold k; omega)
    have car := ce (f + k) (by unfold k; omega)
    rw [← Nat.add_assoc]
    simp only [«matches_impl$fuel», gt, lt, til, car, versionDecision, exact_version, Bind.bind, Option.bind]
    cases (exactVersion c v) <;> repeat' first | rfl | split
end

section


def comparatorAccepts (l : L) (c : Cmp) (v : Ver) :=
  ∃ o, PreResult l c v o ∧ versionDecision c v o = true

theorem pre_unique {l : L} {c : Cmp} {v : Ver} {x y : UInt64}
    (hx : PreResult l c v x) (hy : PreResult l c v y) : x = y := by
  obtain ⟨a, ra, _⟩ := Both.bound hx
  obtain ⟨b, rb, _⟩ := Both.bound hy
  exact (ra (a + b) (by omega)).symm.trans (rb (a + b) (by omega))

theorem comparator_result (l : L) (c : Cmp) (v : Ver) :
    ∃ result, (result = true ↔ comparatorAccepts l c v) ∧
      Both (fun f => comparatorCode f l c v) (fun f => «matches_impl$fuel» f l c v) result := by
  obtain ⟨o, _, pre⟩ := prerelease_order l v.pre c.pre
  have good : PreResult l c v (prereleaseDecision l v.pre c.pre o) := pre
  refine ⟨_, ?_, comparator_decision good⟩
  refine ⟨fun hit => ⟨_, good, hit⟩, ?_⟩
  rintro ⟨other, eq, hit⟩
  rwa [pre_unique good eq]

def matchingPrerelease (l : L) (c : Cmp) (v : Ver) :=
  c.major = v.major ∧ c.has_minor = true ∧ c.minor = v.minor ∧ c.has_patch = true ∧
    c.patch = v.patch ∧ slen l c.pre ≠ 0

theorem pre_compatible_exact (l : L) (c : Cmp) (v : Ver) :
    pre_compatible l c v = true ↔ matchingPrerelease l c v := by
  simp [pre_compatible, matchingPrerelease, Id.run, pure]
  repeat' first | (solve | simp_all) | split
end

section


def compatibleLoop : Nat → UInt64 → UInt64 → Req → Ver → L → Bool
  | 0 => fun _ _ _ _ _ => default
  | f + 1 => openmatches13 (compatibleLoop f)

def compatibleCode (f : Nat) := openmatches3 (compatibleLoop f)

def requirementComparator (l : L) (r : Req) (i : UInt64) := cmp l (add r.at i)

def compatibleFrom (l : L) (r : Req) (v : Ver) (i : UInt64) :=
  ∃ j : UInt64, i.toNat ≤ j.toNat ∧ j.toNat < r.n.toNat ∧
    matchingPrerelease l (requirementComparator l r j) v

def allowedRelease (l : L) (r : Req) (v : Ver) :=
  slen l v.pre = 0 ∨ compatibleFrom l r v 0

abbrev compatibleStepCost : Nat := 5
abbrev compatibleHitCost : Nat := 3
abbrev compatibleDoneCost : Nat := 2
abbrev compatibleEntryCost : Nat := 3

theorem compatible_loop (i : UInt64) (r : Req) (v : Ver) (l : L) :
    ∃ result, (result = true ↔ compatibleFrom l r v i) ∧
      Both (fun f => compatibleLoop f i r.n r v l)
        (fun f => «$block_matches_13$fuel» f i r.n r v l) result := by
  by_cases lt : i < r.n
  · have before : i.toNat < r.n.toNat := lt
    have step := successor lt
    cases hit : pre_compatible l (cmp l (add r.at i)) v
    · obtain ⟨out, ok, ⟨k, run⟩, j, check⟩ := compatible_loop (i + 1) r v l
      refine ⟨out, ?_, ⟨k + 1, fun f => ?_⟩, j + compatibleStepCost, fun f => ?_⟩
      · rw [ok]
        constructor
        · rintro ⟨x, lo, hi, valid⟩
          exact ⟨x, by omega, hi, valid⟩
        · rintro ⟨x, lo, hi, valid⟩
          by_cases eq : x.toNat = i.toNat
          · have same := UInt64.toNat_inj.mp eq
            subst x
            have chosen := (pre_compatible_exact _ _ _).mpr valid
            exact False.elim (Bool.noConfusion (hit.symm.trans chosen))
          exact ⟨x, by omega, hi, valid⟩
      · rw [← Nat.add_assoc, compatibleLoop]
        simp only [openmatches13, decide_eq_true lt, hit]
        exact run f
      · rw [← Nat.add_assoc]
        simp only [«$block_matches_13$fuel», «$block_matches_14$fuel», «$block_matches_17$fuel»,
          «$block_matches_18$fuel», «$block_matches_20$fuel», decide_eq_true lt, hit]
        exact check f
    · refine ⟨true, iff_of_true rfl ⟨i, Nat.le_refl _, before, (pre_compatible_exact _ _ _).mp hit⟩,
        ⟨1, fun f => ?_⟩, compatibleHitCost, fun f => ?_⟩
      · rw [compatibleLoop]
        simp only [openmatches13, decide_eq_true lt, hit]
        rfl
      · simp only [«$block_matches_13$fuel», «$block_matches_14$fuel», «$block_matches_16$fuel»,
          decide_eq_true lt, hit]
        rfl
  · have bound : ¬ i.toNat < r.n.toNat := lt
    refine ⟨false, iff_of_false (by decide) ?_, ⟨1, fun f => ?_⟩, compatibleDoneCost, fun f => ?_⟩
    · rintro ⟨x, lo, hi, _⟩
      omega
    · rw [compatibleLoop]
      simp only [openmatches13, decide_eq_false lt]
      rfl
    · simp only [«$block_matches_13$fuel», «$block_matches_15$fuel», decide_eq_false lt]
      rfl
termination_by r.n.toNat - i.toNat
decreasing_by omega

theorem compatible_release (r : Req) (v : Ver) (l : L) :
    ∃ result, (result = true ↔ allowedRelease l r v) ∧
      Both (fun f => compatibleCode f r v l) (fun f => «$block_matches_3$fuel» f r v l) result := by
  cases empty : (slen l v.pre == 0)
  · obtain ⟨result, good, ⟨k, run⟩, j, check⟩ := compatible_loop 0 r v l
    refine ⟨result, ?_, ⟨k, fun f => ?_⟩, j + compatibleEntryCost, fun f => ?_⟩
    · have nonempty : slen l v.pre ≠ 0 := by simpa using empty
      simp [allowedRelease, nonempty, good]
    · simp only [compatibleCode, openmatches3, empty]
      exact run f
    · rw [← Nat.add_assoc]
      simp only [«$block_matches_3$fuel», «$block_matches_10$fuel», «$block_matches_11$fuel», empty]
      exact check f
  · refine ⟨true, iff_of_true rfl (.inl (by simpa using empty)), ⟨0, fun f => ?_⟩,
      compatibleEntryCost, fun f => ?_⟩
    · simp only [compatibleCode, openmatches3, empty]
      rfl
    · simp only [«$block_matches_3$fuel», «$block_matches_9$fuel», empty]
      rfl
end

section


def requirementLoop : Nat → UInt64 → UInt64 → Req → Ver → L → Bool
  | 0 => fun _ _ _ _ _ => default
  | f + 1 => openmatches1 (requirementLoop f) (comparatorCode f) (compatibleCode f)

def requirementCode (f : Nat) := openmatches (requirementLoop f)

def satisfiesFrom (l : L) (r : Req) (v : Ver) (i : UInt64) :=
  (∀ j : UInt64, i.toNat ≤ j.toNat → j.toNat < r.n.toNat →
    comparatorAccepts l (requirementComparator l r j) v) ∧ allowedRelease l r v

abbrev requirementStepCost : Nat := 5
abbrev requirementCompareBudget : Nat := 3
abbrev requirementEntryCost : Nat := 2

theorem requirement_loop (i : UInt64) (r : Req) (v : Ver) (l : L) :
    ∃ result, (result = true ↔ satisfiesFrom l r v i) ∧
      Both (fun f => requirementLoop f i r.n r v l)
        (fun f => «$block_matches_1$fuel» f i r.n r v l) result := by
  by_cases lt : i < r.n
  · have before : i.toNat < r.n.toNat := lt
    have step := successor lt
    obtain ⟨pass, decision, cmpRun⟩ := comparator_result l (cmp l (add r.at i)) v
    obtain ⟨a, ra, ca⟩ := cmpRun.bound
    cases pass
    · refine ⟨false, iff_of_false (by decide) ?_, ⟨a + 1, fun f => ?_⟩,
        a + requirementStepCost, fun f => ?_⟩
      · exact fun h => Bool.noConfusion (decision.mpr (h.1 i (Nat.le_refl _) before))
      · have x := ra (f + a) (by omega)
        rw [← Nat.add_assoc, requirementLoop]
        simp only [openmatches1, decide_eq_true lt, x]
        rfl
      · have x := ca (f + a + requirementCompareBudget) (by omega)
        unfold requirementCompareBudget at x
        rw [← Nat.add_assoc]
        simp only [«$block_matches_1$fuel», «$block_matches_2$fuel», «$block_matches_4$fuel»,
          decide_eq_true lt, x, Bind.bind, Option.bind]
        rfl
    · obtain ⟨out, yes, rest⟩ := requirement_loop (i + 1) r v l
      obtain ⟨b, rb, cb⟩ := rest.bound
      let k := a + b
      refine ⟨out, ?_, ⟨k + 1, fun f => ?_⟩, k + requirementStepCost, fun f => ?_⟩
      · rw [yes]
        constructor
        · intro h
          refine ⟨fun m lo hi => ?_, h.2⟩
          by_cases eq : m.toNat = i.toNat
          · rw [UInt64.toNat_inj.mp eq]
            exact decision.mp rfl
          exact h.1 m (by omega) hi
        · exact fun h => ⟨fun m lo hi => h.1 m (by omega) hi, h.2⟩
      · have x := ra (f + k) (by unfold k; omega)
        have y := rb (f + k) (by unfold k; omega)
        rw [← Nat.add_assoc, requirementLoop]
        simp only [openmatches1, decide_eq_true lt, x]
        exact y
      · have x := ca (f + k + requirementCompareBudget) (by unfold k; omega)
        have y := cb (f + k) (by unfold k; omega)
        unfold requirementCompareBudget at x
        rw [← Nat.add_assoc]
        simp only [«$block_matches_1$fuel», «$block_matches_2$fuel», «$block_matches_5$fuel»,
          «$block_matches_6$fuel», «$block_matches_8$fuel», decide_eq_true lt, x, Bind.bind, Option.bind]
        exact y
  · have bound : ¬ i.toNat < r.n.toNat := lt
    obtain ⟨result, good, ⟨k, run⟩, j, check⟩ := compatible_release r v l
    refine ⟨result, ?_, ⟨k + 1, fun f => ?_⟩, j + 1, fun f => ?_⟩
    · rw [good]
      exact ⟨fun h => ⟨fun _ _ _ => by omega, h⟩, fun h => h.2⟩
    · rw [← Nat.add_assoc, requirementLoop]
      simp only [openmatches1, decide_eq_false lt]
      exact run f
    · rw [← Nat.add_assoc]
      simp only [«$block_matches_1$fuel», decide_eq_false lt]
      exact check f
termination_by r.n.toNat - i.toNat
decreasing_by omega

theorem requirement_match (l : L) (ri vi : UInt64) :
    ∃ result, (result = true ↔ satisfiesFrom l (req l ri) (ver l vi) 0) ∧
      Both (fun f => requirementCode f l ri vi) (fun f => «matches$fuel» f l ri vi) result := by
  obtain ⟨result, done, ⟨k, run⟩, j, check⟩ := requirement_loop 0 (req l ri) (ver l vi) l
  refine ⟨result, done, ⟨k, fun f => run f⟩, j + requirementEntryCost, fun f => ?_⟩
  rw [← Nat.add_assoc]
  simp only [«matches$fuel», «$block_matches_0$fuel»]
  exact check f
end

section


abbrev decimalBase : UInt64 := 10

def decimalByte (x : UInt64) :=
  UInt8.ofInt (Int.ofNat (add (x % decimalBase) zeroByte.toUInt64).toNat)

def digitBytes (x : UInt64) : Nat → List UInt8
  | 0 => []
  | n + 1 => digitBytes (x / decimalBase) n ++ [decimalByte x]

def decimalWidth (x : UInt64) : Nat :=
  if x < decimalBase then 1 else decimalWidth (x / decimalBase) + 1
termination_by x.toNat
decreasing_by
  have bound : ¬ x.toNat < 10 := ‹¬ x < decimalBase›
  rw [UInt64.toNat_div]
  change x.toNat / 10 < x.toNat
  omega

def decimalText (x : UInt64) := digitBytes x (decimalWidth x)

theorem decimal_width (x : UInt64) : decimalWidth x ≤ x.toNat / decimalBase.toNat + 1 := by
  rw [decimalWidth]
  by_cases lt : x < decimalBase
  · rw [ite_eq_left lt]
    exact Nat.succ_le_succ (Nat.zero_le _)
  rw [ite_eq_right lt]
  have h := decimal_width (x / decimalBase)
  rw [UInt64.toNat_div] at h
  have n : ¬ x.toNat < 10 := lt
  have radix : decimalBase.toNat = 10 := rfl
  rw [radix] at h ⊢
  omega
termination_by x.toNat
decreasing_by
  have n : ¬ x.toNat < 10 := lt
  rw [UInt64.toNat_div]
  change x.toNat / 10 < x.toNat
  omega

def decimalStore (s : Array UInt8) (base d i x : UInt64) :=
  s.setIfInBounds (add base d - inc i).toNat (decimalByte x)

def DecimalFilled (s : Array UInt8) (base d i x : UInt64) (out : Array UInt8) :=
  ∀ (left right : List UInt8) (n : Nat), left.length = base.toNat →
    i.toNat + n = d.toNat → base.toNat + d.toNat < UInt64.size →
    s.toList = left ++ List.replicate n zeroByte ++ right →
    out.toList = left ++ digitBytes x n ++ right

theorem decimal_address {base d i : UInt64} {n : Nat} (lt : i < d)
    (rem : i.toNat + (n + 1) = d.toNat) (fit : base.toNat + d.toNat < UInt64.size) :
    (add base d - inc i).toNat = base.toNat + n := by
  have sum : (add base d).toNat = base.toNat + d.toNat := by
    change (base + d).toNat = _
    rw [UInt64.toNat_add, Nat.mod_eq_of_lt fit]
  have step : (inc i).toNat = i.toNat + 1 := successor lt
  have le : (inc i).toNat ≤ (add base d).toNat := by omega
  rw [UInt64.toNat_sub_of_le _ _ le]
  omega

theorem decimal_store {s : Array UInt8} {base d i x : UInt64}
    (lt : i < d) {left right : List UInt8} {n : Nat}
    (length : left.length = base.toNat) (rem : i.toNat + (n + 1) = d.toNat)
    (fit : base.toNat + d.toNat < UInt64.size)
    (before : s.toList = left ++ List.replicate (n + 1) zeroByte ++ right) :
    (decimalStore s base d i x).toList =
      left ++ List.replicate n zeroByte ++ (decimalByte x :: right) := by
  rw [decimalStore, Array.toList_setIfInBounds, before, decimal_address lt rem fit,
    List.replicate_succ', ← List.append_assoc, List.append_assoc
      (left ++ List.replicate n zeroByte) [zeroByte] right]
  have pos : (left ++ List.replicate n zeroByte).length = base.toNat + n := by simp [length]
  rw [List.set_append_right _ _ (Nat.le_of_eq pos), pos, Nat.sub_self]
  rfl
end

section


def fillDecimal : Nat → UInt64 → UInt64 → UInt64 → UInt64 → UInt64 → L → Unit × L
  | 0 => fun _ _ _ _ _ _ => default
  | f + 1 => opendecimal7 (fillDecimal f)

def resizeDecimal (f : Nat) := opendecimal2 (fillDecimal f)

def widthLoop : Nat → UInt64 → UInt64 → L → UInt64 → Unit × L
  | 0 => fun _ _ _ _ => default
  | f + 1 => opendecimal1 (widthLoop f) (resizeDecimal f)

def writeDecimal (f : Nat) := opendecimal (widthLoop f)

abbrev decimalStepCost : Nat := 3
abbrev decimalStopCost : Nat := 2
abbrev decimalEntryCost : Nat := 2

theorem fill_decimal (i d base x : UInt64) (l : L) :
    ∃ out, DecimalFilled l.pool base d i x out ∧
      Both (fun f => fillDecimal f i d d base x l)
        (fun f => «$block_put_u64_7$fuel» f i d d base x l) ((), { l with pool := out }) := by
  by_cases lt : i < d
  · have before : i.toNat < d.toNat := lt
    have step := successor lt
    obtain ⟨out, filled, ⟨k, run⟩, j, check⟩ := fill_decimal (i + 1) d base (x / decimalBase)
      { l with pool := decimalStore l.pool base d i x }
    refine ⟨out, ?_, ⟨k + 1, fun f => ?_⟩, j + decimalStepCost, fun f => ?_⟩
    · intro left right n length rem fit pool
      cases n with
      | zero => omega
      | succ n =>
        have result := filled left (decimalByte x :: right) n length (by omega) fit
          (decimal_store lt length rem fit pool)
        simpa [digitBytes] using result
    · rw [← Nat.add_assoc, fillDecimal]
      simp only [opendecimal7, decide_eq_true lt]
      exact run f
    · rw [← Nat.add_assoc]
      simp only [«$block_put_u64_7$fuel», «$block_put_u64_8$fuel», «$block_put_u64_10$fuel»,
        decide_eq_true lt]
      exact check f
  · have bound : ¬ i.toNat < d.toNat := lt
    refine ⟨l.pool, ?_, ⟨1, fun f => ?_⟩, decimalStopCost, fun f => ?_⟩
    · intro left right n length rem fit pool
      have eq : n = 0 := by omega
      subst n
      simpa [digitBytes] using pool
    · rw [fillDecimal]
      simp only [opendecimal7, decide_eq_false lt]
      rfl
    · simp only [«$block_put_u64_7$fuel», «$block_put_u64_9$fuel», decide_eq_false lt]
      rfl
termination_by d.toNat - i.toNat
decreasing_by omega

def resizedPool (s : Array UInt8) (d : UInt64) :=
  let stop := (add s.size.toUInt64 d).toNat
  Array.append (s.extract 0 stop) (Array.replicate (stop - s.size) zeroByte)

theorem resized_pool (s : Array UInt8) (d : UInt64) (fit : s.size + d.toNat < UInt64.size) :
    (resizedPool s d).toList = s.toList ++ List.replicate d.toNat zeroByte := by
  have left : s.size.toUInt64.toNat = s.size := UInt64.toNat_ofNat_of_lt' (by omega)
  have stop : (add s.size.toUInt64 d).toNat = s.size + d.toNat := by
    change (s.size.toUInt64 + d).toNat = _
    rw [UInt64.toNat_add, left, Nat.mod_eq_of_lt fit]
  simp [resizedPool, stop, List.take_of_length_le]
end

section


def DecimalResult (l : L) (x : UInt64) (out : Array UInt8) :=
  l.pool.size + decimalWidth x < UInt64.size → out.toList = l.pool.toList ++ decimalText x

theorem resize_decimal (d : UInt64) (l : L) (x : UInt64) (width : d.toNat = decimalWidth x) :
    ∃ out, DecimalResult l x out ∧
      Both (fun f => resizeDecimal f d l x)
        (fun f => «$block_put_u64_2$fuel» f d l x) ((), { l with pool := out }) := by
  obtain ⟨out, filled, ⟨k, run⟩, j, check⟩ := fill_decimal 0 d l.pool.size.toUInt64 x
    { l with pool := resizedPool l.pool d }
  refine ⟨out, ?_, ⟨k, fun f => run f⟩, j + 1, fun f => ?_⟩
  · intro fit
    rw [← width] at fit
    have left : l.pool.size.toUInt64.toNat = l.pool.size := UInt64.toNat_ofNat_of_lt' (by omega)
    have text := filled l.pool.toList [] d.toNat (by simp [left]) (by simp)
      (by rwa [left]) (by simpa using resized_pool l.pool d fit)
    simpa [decimalText, width] using text
  · rw [← Nat.add_assoc]
    simp only [«$block_put_u64_2$fuel»]
    exact check f

theorem width_loop (d x : UInt64) (l : L) (n : UInt64)
    (width : d.toNat + decimalWidth x = decimalWidth n + 1) :
    ∃ out, DecimalResult l n out ∧
      Both (fun f => widthLoop f d x l n)
        (fun f => «$block_put_u64_1$fuel» f d x l n) ((), { l with pool := out }) := by
  by_cases lt : x < decimalBase
  · rw [decimalWidth, ite_eq_left lt] at width
    obtain ⟨out, ok, ⟨k, run⟩, j, check⟩ := resize_decimal d l n (by omega)
    refine ⟨out, ok, ⟨k + 1, fun f => ?_⟩, j + decimalStopCost, fun f => ?_⟩
    · rw [← Nat.add_assoc, widthLoop]
      simp only [opendecimal1, decide_eq_true lt]
      exact run f
    · rw [← Nat.add_assoc]
      simp only [«$block_put_u64_1$fuel», «$block_put_u64_3$fuel», decide_eq_true lt]
      exact check f
  · rw [decimalWidth, ite_eq_right lt] at width
    have bound := decimal_width n
    have size := n.toNat_lt
    have radix : decimalBase.toNat = 10 := rfl
    rw [radix] at bound
    have step : (inc d).toNat = d.toNat + 1 := by
      change (d + 1).toNat = _
      rw [UInt64.toNat_add, UInt64.toNat_one, Nat.mod_eq_of_lt]
      omega
    obtain ⟨out, ok, ⟨k, run⟩, j, check⟩ := width_loop (inc d) (x / decimalBase) l n (by omega)
    refine ⟨out, ok, ⟨k + 1, fun f => ?_⟩, j + decimalStepCost, fun f => ?_⟩
    · rw [← Nat.add_assoc, widthLoop]
      simp only [opendecimal1, decide_eq_false lt]
      exact run f
    · rw [← Nat.add_assoc]
      simp only [«$block_put_u64_1$fuel», «$block_put_u64_4$fuel», «$block_put_u64_5$fuel»,
        decide_eq_false lt]
      exact check f
termination_by x.toNat
decreasing_by
  have bound : ¬ x.toNat < 10 := lt
  rw [UInt64.toNat_div]
  change x.toNat / 10 < x.toNat
  omega

theorem write_decimal (l : L) (x : UInt64) :
    ∃ out, DecimalResult l x out ∧ Both (fun f => writeDecimal f l x)
      (fun f => «put_u64$fuel» f l x) ((), { l with pool := out }) := by
  obtain ⟨out, ok, ⟨k, run⟩, j, check⟩ := width_loop 1 x l x (by simp [Nat.add_comm])
  refine ⟨out, ok, ⟨k, fun f => run f⟩, j + decimalEntryCost, fun f => ?_⟩
  rw [← Nat.add_assoc]
  simp only [«put_u64$fuel», «$block_put_u64_0$fuel»]
  exact check f
end

section


theorem literal_bytes_loop (s : String) (i n : UInt64) (b : L) (f : Nat)
    (size : n.toNat = s.toUTF8.data.size) (enough : n.toNat - i.toNat < f) :
    (putLoop f i n b s).2.pool.toList = b.pool.toList ++ s.toUTF8.data.toList.drop i.toNat := by
  induction f generalizing i b with
  | zero => omega
  | succ f ih =>
    rw [putLoop]
    by_cases lt : i < n
    · have bound : i.toNat < n.toNat := lt
      have read : i.toNat < s.toUTF8.data.size := by omega
      have inside : i.toNat < s.toUTF8.data.toList.length := by simpa using read
      let more := { b with pool := b.pool.push s.toUTF8.data[i.toNat] }
      have next := successor lt
      have rest := ih (i + 1) more (by omega)
      simp only [openP1, decide_eq_true lt, Array.getElem?_eq_getElem read]
      rw [List.drop_eq_getElem_cons inside]
      rw [next] at rest
      simp only [more, Array.toList_push, List.append_assoc] at rest
      exact rest
    · have outside : ¬ i.toNat < n.toNat := lt
      have cut : s.toUTF8.data.toList.length ≤ i.toNat := by rw [Array.length_toList]; omega
      simp only [openP1, decide_eq_false lt, List.drop_eq_nil_of_le cut, List.append_nil]
      rfl

theorem append_literal_bytes (b : L) (s : String) (out : Array UInt8)
    (run : Both (fun f => writeText f b s) (fun f => «put$fuel» f b s) ((), { b with pool := out }))
    (fit : s.utf8ByteSize < UInt64.size) :
    out.toList = b.pool.toList ++ s.toUTF8.data.toList := by
  obtain ⟨k, exec⟩ := run.code
  have size : s.utf8ByteSize.toUInt64.toNat = s.toUTF8.data.size := by
    rw [UInt64.toNat_ofNat_of_lt' fit]
    simp
  have result := literal_bytes_loop s 0 _ b (s.utf8ByteSize + 1 + k) size (by simp; omega)
  change (writeText _ b s).2.pool.toList = _ at result
  rw [exec] at result
  exact result
end

section


theorem source_read (src : L) (b : L) (kept : src.pool.toList <+: b.pool.toList)
    (i : UInt64) (inside : i.toNat < src.pool.toList.length) : gb b i = src.pool.toList[i.toNat] := by
  have bound : i.toNat < b.pool.size := by
    have len := kept.length_le
    rw [Array.length_toList] at inside
    simp only [Array.length_toList] at len
    omega
  rw [kept.getElem inside]
  simp only [gb, «$block_gb_0», Array.getElem?_eq_getElem bound]
  rfl

theorem source_bytes_loop (src : L) (off i n : UInt64) (b : L) (f : Nat)
    (valid : InPool src off n) (kept : src.pool.toList <+: b.pool.toList) (enough : n.toNat - i.toNat < f) :
    (rangeLoop f i n b off).2.pool.toList =
      b.pool.toList ++ (src.pool.toList.drop (off.toNat + i.toNat)).take (n.toNat - i.toNat) := by
  induction f generalizing i b with
  | zero => omega
  | succ f ih =>
    rw [rangeLoop]
    by_cases lt : i < n
    · have bound : i.toNat < n.toNat := lt
      have inside : off.toNat + i.toNat < src.pool.toList.length := by
        rw [Array.length_toList]
        exact Nat.lt_of_lt_of_le (Nat.add_lt_add_left bound _) valid.inside
      have idx : (add off i).toNat = off.toNat + i.toNat := by
        change (off + i).toNat = _
        rw [UInt64.toNat_add, Nat.mod_eq_of_lt
          (Nat.lt_of_lt_of_le (Nat.add_lt_add_left bound _) valid.2)]
      have read : gb b (add off i) = src.pool.toList[off.toNat + i.toNat] := by
        rw [source_read src b kept _ (by rwa [idx])]
        simp only [idx]
      let more := { b with pool := b.pool.push (gb b (add off i)) }
      have pushed : b.pool.toList <+: more.pool.toList := by simp [more]
      have next := successor lt
      have rest := ih (i + 1) more (kept.trans pushed) (by omega)
      have rem : n.toNat - i.toNat = n.toNat - (i + 1).toNat + 1 := by omega
      simp only [openG1, decide_eq_true lt]
      rw [List.drop_eq_getElem_cons inside, rem, List.take_succ_cons, next]
      simp only [next, more, Array.toList_push, List.append_assoc] at rest
      rw [← read, Nat.add_assoc]
      exact rest
    · have outside : ¬ i.toNat < n.toNat := lt
      simp only [openG1, decide_eq_false lt, Nat.sub_eq_zero_of_le (Nat.le_of_not_lt outside),
        List.take_zero, List.append_nil]
      rfl

theorem append_source_bytes (b : L) (id : UInt64) (out : Array UInt8)
    (run : Both (fun f => writeId f b id) (fun f => «put_id$fuel» f b id) ((), { b with pool := out }))
    (src : L) (valid : InPool src (soff b id) (slen b id)) (kept : src.pool.toList <+: b.pool.toList) :
    out.toList = b.pool.toList ++ spelling src (soff b id) (slen b id) := by
  obtain ⟨k, exec⟩ := run.code
  have result := source_bytes_loop src _ 0 _ b ((slen b id).toNat + 1 + k)
    valid kept (by simp; omega)
  change (writeId _ b id).2.pool.toList = _ at result
  rw [exec] at result
  simpa [spelling] using result
end

section


abbrev minusByte : UInt8 := 45
abbrev plusByte : UInt8 := 43

def versionCore (v : Ver) :=
  decimalText v.major ++ [dotByte] ++ decimalText v.minor ++ [dotByte] ++ decimalText v.patch

def versionPart (src l : L) (id : UInt64) (sep : UInt8) :=
  if slen l id > 0 then sep :: spelling src (soff l id) (slen l id) else []

def versionBytes (src l : L) (v : Ver) :=
  versionCore v ++ versionPart src l v.pre minusByte ++ versionPart src l v.build plusByte

def VersionResult (l : L) (v : Ver) (out : Array UInt8) :=
  ∀ src : L, src.pool.toList <+: l.pool.toList →
    InPool src (soff l v.pre) (slen l v.pre) → InPool src (soff l v.build) (slen l v.build) →
    l.pool.size + (versionCore v).length < UInt64.size →
    out.toList = l.pool.toList ++ versionBytes src l v

theorem digit_bytes_length (x : UInt64) (n : Nat) : (digitBytes x n).length = n := by
  induction n generalizing x with
  | zero => rfl
  | succ n ih => simp [digitBytes, ih]

theorem version_core (l : L) (v : Ver) {a b c : Array UInt8}
    (major : DecimalResult l v.major a)
    (minor : DecimalResult { l with pool := a.push dotByte } v.minor b)
    (patch : DecimalResult { l with pool := b.push dotByte } v.patch c)
    (fit : l.pool.size + (versionCore v).length < UInt64.size) :
    c.toList = l.pool.toList ++ versionCore v := by
  simp only [versionCore, decimalText, List.length_append, digit_bytes_length, List.length_cons,
    List.length_nil] at fit
  have ma := major (by omega)
  have lenA := congrArg List.length ma
  simp only [Array.length_toList, List.length_append, decimalText, digit_bytes_length] at lenA
  have mi := minor (by simp only [Array.size_push]; omega)
  have lenB := congrArg List.length mi
  simp only [Array.length_toList, List.length_append, decimalText, digit_bytes_length, Array.size_push] at lenB
  have pa := patch (by simp only [Array.size_push]; omega)
  simpa only [Array.toList_push, mi, ma, versionCore, List.append_assoc] using pa

def afterPart (l : L) (id : UInt64) (before after : Array UInt8) :=
  if slen l id > 0 then after else before

theorem version_part (src l : L) (id : UInt64) (sep : UInt8) (before after : Array UInt8)
    (valid : InPool src (soff l id) (slen l id)) (kept : src.pool.toList <+: before.toList)
    (run : Both (fun f => writeId f { l with pool := before.push sep } id)
      (fun f => «put_id$fuel» f { l with pool := before.push sep } id) ((), { l with pool := after })) :
    (afterPart l id before after).toList = before.toList ++ versionPart src l id sep := by
  by_cases pos : slen l id > 0
  · have pushed : before.toList <+: (before.push sep).toList := by simp
    have eq := append_source_bytes { l with pool := before.push sep } id after run src valid
      (kept.trans pushed)
    simp only [afterPart, versionPart, ite_eq_left pos]
    rw [eq, Array.toList_push, List.append_assoc]
    rfl
  · simp [afterPart, versionPart, pos]
end

section


def writeVersion (f : Nat) := openversion (writeDecimal f) (writeId f)

theorem slen_pool (l : L) (pool : Array UInt8) (i : UInt64) :
    slen { l with pool } i = slen l i := rfl

theorem write_version (l : L) (vi : UInt64) :
    ∃ out, VersionResult l (ver l vi) out ∧
      Both (fun f => writeVersion f l vi) (fun f => «put_ver$fuel» f l vi) ((), { l with pool := out }) := by
  let v := ver l vi
  obtain ⟨a, major, first⟩ := write_decimal l v.major
  obtain ⟨b, minor, second⟩ := write_decimal { l with pool := a.push dotByte } v.minor
  obtain ⟨c, patch, third⟩ := write_decimal { l with pool := b.push dotByte } v.patch
  obtain ⟨d, _, fourth⟩ := write_id { l with pool := c.push minusByte } v.pre
  let p := afterPart l v.pre c d
  obtain ⟨e, _, fifth⟩ := write_id { l with pool := p.push plusByte } v.build
  obtain ⟨i, ri, ci⟩ := first.bound
  obtain ⟨j, rj, cj⟩ := second.bound
  obtain ⟨m, rm, cm⟩ := third.bound
  obtain ⟨n, rn, cn⟩ := fourth.bound
  obtain ⟨q, rq, cq⟩ := fifth.bound
  let k := i + j + m + n + q
  refine ⟨afterPart l v.build p e, ?_, ⟨k, fun f => ?_⟩, k + 1, fun f => ?_⟩
  · intro src kept pre build fit
    have core := version_core l v major minor patch fit
    have initialBytes : l.pool.toList <+: c.toList := by simp [core]
    have left := version_part src l v.pre minusByte c d pre (kept.trans initialBytes) fourth
    have more : c.toList <+: p.toList := by simp [p, left]
    have right := version_part src l v.build plusByte p e build (kept.trans (initialBytes.trans more)) fifth
    simpa only [p, left, core, versionBytes, v, List.append_assoc] using right
  · have h1 := ri (f + k) (by unfold k; omega)
    have h2 := rj (f + k) (by unfold k; omega)
    have h3 := rm (f + k) (by unfold k; omega)
    have h4 := rn (f + k) (by unfold k; omega)
    have h5 := rq (f + k) (by unfold k; omega)
    by_cases hp : slen l v.pre > 0 <;> by_cases hb : slen l v.build > 0 <;>
      simp only [p, v, afterPart, dotByte, minusByte, plusByte] at h1 h2 h3 h4 h5 hp hb ⊢ <;>
      simp only [hp, hb, ite_true, ite_false] at h5 ⊢ <;>
      simp only [writeVersion, openversion, h1, h2, h3, h4, h5, slen_pool, decide_eq_true_eq, hp, hb, ite_true, ite_false] <;> rfl
  · have h1 := ci (f + k) (by unfold k; omega)
    have h2 := cj (f + k) (by unfold k; omega)
    have h3 := cm (f + k) (by unfold k; omega)
    have h4 := cn (f + k) (by unfold k; omega)
    have h5 := cq (f + k) (by unfold k; omega)
    rw [← Nat.add_assoc]
    by_cases hp : slen l v.pre > 0 <;> by_cases hb : slen l v.build > 0 <;>
      simp only [p, v, afterPart, dotByte, minusByte, plusByte] at h1 h2 h3 h4 h5 hp hb ⊢ <;>
      simp only [hp, hb, ite_true, ite_false] at h5 ⊢ <;>
      simp only [«put_ver$fuel», Bind.bind, Option.bind, h1, h2, h3, h4, h5, slen_pool, decide_eq_true_eq, hp, hb, ite_true, ite_false] <;> rfl
end

section


abbrev versionMismatch : UInt64 := 12
abbrev mismatchPhrase := " does not satisfy "

def mismatchBytes (l : L) (lead : String) (vi text : UInt64) :=
  lead.toUTF8.data.toList ++ versionBytes l l (ver l vi) ++ mismatchPhrase.toUTF8.data.toList ++
    spelling l (soff l text) (slen l text)

structure MismatchInput (l : L) (lead : String) (vi text : UInt64) : Prop where
  pre : InPool l (soff l (ver l vi).pre) (slen l (ver l vi).pre)
  build : InPool l (soff l (ver l vi).build) (slen l (ver l vi).build)
  requirement : InPool l (soff l text) (slen l text)
  fits : l.pool.size + (mismatchBytes l lead vi text).length < UInt64.size

def mismatchOutput (l : L) (pkg subject : UInt64) (out : Array UInt8) :=
  let ml := since { l with pool := out } (mark l)
  let report := diagnostic versionMismatch pkg (soff l subject) (slen l subject) (mark l) ml
  { l with pool := out, diags := l.diags.push report }

theorem mismatch_size {l : L} {lead : String} {vi text : UInt64} {out : Array UInt8}
    (ok : MismatchInput l lead vi text)
    (bytes : out.toList = l.pool.toList ++ mismatchBytes l lead vi text) :
    (mark l).toNat = l.pool.size ∧
      (since { l with pool := out } (mark l)).toNat = (mismatchBytes l lead vi text).length := by
  have size := congrArg List.length bytes
  simp only [Array.length_toList, List.length_append] at size
  have fit := ok.fits
  have start : l.pool.size.toUInt64.toNat = l.pool.size := UInt64.toNat_ofNat_of_lt' (by omega)
  have stop : out.size.toUInt64.toNat = out.size := UInt64.toNat_ofNat_of_lt' (by omega)
  refine ⟨start, ?_⟩
  change (out.size.toUInt64 - l.pool.size.toUInt64).toNat = _
  have le : l.pool.size.toUInt64.toNat ≤ out.size.toUInt64.toNat := by omega
  rw [UInt64.toNat_sub_of_le _ _ le, start, stop]
  omega

theorem mismatch_bytes (l : L) (lead : String) (vi text : UInt64) {a b c out : Array UInt8}
    (ok : MismatchInput l lead vi text)
    (first : Both (fun f => writeText f l lead)
      (fun f => «put$fuel» f l lead) ((), { l with pool := a }))
    (second : VersionResult { l with pool := a } (ver { l with pool := a } vi) b)
    (third : Both (fun f => writeText f { l with pool := b } mismatchPhrase)
      (fun f => «put$fuel» f { l with pool := b } mismatchPhrase) ((), { l with pool := c }))
    (fourth : Both (fun f => writeId f { l with pool := c } text)
      (fun f => «put_id$fuel» f { l with pool := c } text) ((), { l with pool := out })) :
    out.toList = l.pool.toList ++ mismatchBytes l lead vi text := by
  have fit := ok.fits
  simp only [mismatchBytes, versionBytes, List.length_append, Array.length_toList] at fit
  have one := append_literal_bytes l lead a first (by simp at fit; omega)
  have initial : l.pool.toList <+: a.toList := by simp [one]
  have len := congrArg List.length one
  simp only [Array.length_toList, List.length_append] at len
  have room : a.size + (versionCore (ver l vi)).length < UInt64.size := by omega
  have two : b.toList = a.toList ++ versionBytes l l (ver l vi) :=
    second l initial ok.pre ok.build room
  have three := append_literal_bytes { l with pool := b } mismatchPhrase c third (by decide)
  have kept : l.pool.toList <+: c.toList := by simp [three, two, one]
  have four := append_source_bytes { l with pool := c } text out fourth l ok.requirement kept
  rw [four, three, two, one]
  simp only [mismatchBytes, List.append_assoc]
  rfl
end

section


def emitMismatch (f : Nat) := openmismatch (writeText f) (writeVersion f) (writeId f)

theorem mismatch_report (l : L) (pkg subject : UInt64) (lead : String) (vi text : UInt64) :
    ∃ out, (MismatchInput l lead vi text →
        out.toList = l.pool.toList ++ mismatchBytes l lead vi text ∧
        (mark l).toNat = l.pool.size ∧
        (since { l with pool := out } (mark l)).toNat = (mismatchBytes l lead vi text).length) ∧
      Both (fun f => emitMismatch f l pkg subject lead vi text)
        (fun f => «emit_mismatch$fuel» f l pkg subject lead vi text) ((), mismatchOutput l pkg subject out) := by
  obtain ⟨a, _, first⟩ := write_text l lead
  obtain ⟨b, bytes, second⟩ := write_version { l with pool := a } vi
  obtain ⟨c, _, third⟩ := write_text { l with pool := b } mismatchPhrase
  obtain ⟨out, _, fourth⟩ := write_id { l with pool := c } text
  obtain ⟨i, ri, ci⟩ := first.bound
  obtain ⟨j, rj, cj⟩ := second.bound
  obtain ⟨m, rm, cm⟩ := third.bound
  obtain ⟨n, rn, cn⟩ := fourth.bound
  let k := i + j + m + n
  refine ⟨out, fun ok => ?_, ⟨k, fun f => ?_⟩, k + 1, fun f => ?_⟩
  · have message := mismatch_bytes l lead vi text ok first bytes third fourth
    exact ⟨message, mismatch_size ok message⟩
  · have h1 := ri (f + k) (by unfold k; omega)
    have h2 := rj (f + k) (by unfold k; omega)
    have h3 := rm (f + k) (by unfold k; omega)
    have h4 := rn (f + k) (by unfold k; omega)
    unfold mismatchPhrase at h3
    simp only [emitMismatch, openmismatch, h1, h2, h3, h4]
    rfl
  · have h1 := ci (f + k) (by unfold k; omega)
    have h2 := cj (f + k) (by unfold k; omega)
    have h3 := cm (f + k) (by unfold k; omega)
    have h4 := cn (f + k) (by unfold k; omega)
    unfold mismatchPhrase at h3
    rw [← Nat.add_assoc]
    simp only [«emit_mismatch$fuel», h1, h2, h3, h4, Bind.bind, Option.bind]
    rfl
end

section


abbrev missingDependency : UInt64 := 10
abbrev missingDependencyText := "dependency closure requires a selected package"

def depIndex (m : Man) (i : UInt64) := add m.dep_at i
def visitDependency (l : L) (m : Man) (i : UInt64) := dep l (depIndex m i)
def dependencyEnabled (l : L) (d : Dep) := d.opt = false ∨ sbool l.marks d.name = true
def dependencyTarget (l : L) (d : Dep) := sw l.pof d.name
def dependencyVersion (l : L) (d : Dep) := (man l (sw l.psel (dependencyTarget l d))).ver
def dependencyAccepts (l : L) (d : Dep) :=
  satisfiesFrom l (req l d.req) (ver l (dependencyVersion l d)) 0

def TransferReady (l : L) (d : Dep) :=
  dependencyTarget l d ≠ Vesper.none →
    FeatureSpan l (dependencyTarget l d) (depInterval false d)

def DependenciesReady (l : L) (m : Man) :=
  ∀ i, i < m.dep_n → TransferReady l (visitDependency l m i)

def recordIndex (l : L) (di : UInt64) := { l with ea := l.ea.push di }

structure DependencyFrame (l v : L) : Prop where
  fixed : v = { l with pool := v.pool, diags := v.diags, ea := v.ea, frow := v.frow, queue := v.queue }
  size : v.frow.size = l.frow.size

variable {l v w : L} {d : Dep} {m : Man}

theorem frame_ready (frame : DependencyFrame l v) (ready : DependenciesReady l m) :
    DependenciesReady v m := by
  rw [frame.fixed]
  intro i lt found
  have valid := ready i lt found
  exact ⟨⟨valid.packed.extent, valid.packed.limit, valid.packed.targets⟩,
    valid.inside, valid.fits, frame.size.trans valid.length,
    valid.mapped, valid.inverse⟩

theorem frame_follow (f : DependencyFrame l v) (g : DependencyFrame v w) : DependencyFrame l w := by
  refine ⟨?_, g.size.trans f.size⟩
  calc
    w = _ := g.fixed
    _ = _ := by rw [f.fixed]
end

section


def dispatchLoop : Nat → UInt64 → UInt64 → L → Man → UInt64 → Unit × L
  | 0 => fun _ _ _ _ _ => default
  | f + 1 =>
    let send := opendependencies15 (transferCode f) (dispatchLoop f)
    let check := opendependencies10 (requirementCode f) (emitMismatch f) send
    let dispatch := opendependencies7 check (emitIdentity f) (dispatchLoop f)
    opendependencies1 dispatch (dispatchLoop f)

def sendCode (f : Nat) := opendependencies15 (transferCode f) (dispatchLoop f)
def targetCode (f : Nat) := opendependencies10 (requirementCode f) (emitMismatch f) (sendCode f)
def dispatchCode (f : Nat) := opendependencies7 (targetCode f) (emitIdentity f) (dispatchLoop f)
def scanCode (f : Nat) := opendependencies (dispatchLoop f)

def DependencyRun (m : Man) (i : UInt64) (l out : L) :=
  Both (fun f => dispatchLoop f i m.dep_n l m m.name)
    (fun f => «$block_select_dependencies_1$fuel» f i m.dep_n l m m.name) ((), out)

inductive VersionCheck (l : L) (name : UInt64) (d : Dep) : L → Prop where
  | accepted (ok : dependencyAccepts l d) : VersionCheck l name d l
  | rejected (bad : ¬ dependencyAccepts l d) (pool : Array UInt8)
      (bytes : MismatchInput l "" (dependencyVersion l d) (req l d.req).text →
        pool.toList = l.pool.toList ++ mismatchBytes l "" (dependencyVersion l d) (req l d.req).text) :
      VersionCheck l name d (mismatchOutput l name d.name pool)

structure SentRequests (l : L) (d : Dep) (v : L) : Prop where
  frame : v = { l with frow := v.frow, queue := v.queue }
  features : requestedFeatures l (dependencyTarget l d) (depInterval false d) v.frow
  schedule : forwardedQueue l (dependencyTarget l d) (depInterval false d) v.queue
  inside : dependencyTarget l d < l.np

def SentRun (m : Man) (i : UInt64) (d : Dep) (l out : L) :=
  Both (fun f => sendCode f i m.dep_n d (dependencyTarget l d) l m m.name)
    (fun f => «$block_select_dependencies_15$fuel» f i m.dep_n d (dependencyTarget l d)
      l m m.name) ((), out)

abbrev depSendCost : Nat := 4
abbrev depSendBudget : Nat := 3

theorem send_requests (m : Man) (i : UInt64) (d : Dep) (l : L)
    (valid : FeatureSpan l (dependencyTarget l d) (depInterval false d)) :
    ∃ v, SentRequests l d v ∧ ∀ out, DependencyRun m (i + 1) v out → SentRun m i d l out := by
  obtain ⟨bits, queue, features, schedule, both⟩ := transfer_features valid
  refine ⟨{ l with frow := bits, queue }, ⟨rfl, features, schedule, valid.inside⟩, fun out rest => ?_⟩
  obtain ⟨a, ra, ca⟩ := both.bound
  obtain ⟨b, rb, cb⟩ := Both.bound rest
  let k := a + b
  refine ⟨⟨k, fun f => ?_⟩, k + depSendCost, fun f => ?_⟩
  · have x := ra (f + k) (by unfold k; omega)
    have y := rb (f + k) (by unfold k; omega)
    simp only [sendCode, opendependencies15, x]
    exact y
  · have x := ca (f + k + depSendBudget) (by unfold k; omega)
    have y := cb (f + k) (by unfold k; omega)
    unfold depSendBudget at x
    rw [← Nat.add_assoc]
    simp only [«$block_select_dependencies_15$fuel», «$block_select_dependencies_12$fuel»,
      «$block_select_dependencies_9$fuel», «$block_select_dependencies_16$fuel»,
      Bind.bind, Option.bind, x]
    exact y
end

section


def TargetRun (m : Man) (i : UInt64) (d : Dep) (l out : L) :=
  Both (fun f => targetCode f i m.dep_n d (dependencyTarget l d) l m m.name)
    (fun f => «$block_select_dependencies_10$fuel» f i m.dep_n d (dependencyTarget l d)
      l m m.name) ((), out)

abbrev targetCheckCost : Nat := 2

theorem target_requests (m : Man) (i : UInt64) (d : Dep) (l : L)
    (valid : FeatureSpan l (dependencyTarget l d) (depInterval false d)) :
    ∃ v w, VersionCheck l m.name d v ∧ SentRequests v d w ∧
      ∀ out, DependencyRun m (i + 1) w out → TargetRun m i d l out := by
  obtain ⟨pass, decision, test⟩ := requirement_match l d.req (dependencyVersion l d)
  obtain ⟨a, ra, ca⟩ := test.bound
  cases pass
  · obtain ⟨pool, bytes, report⟩ := mismatch_report l m.name d.name "" (dependencyVersion l d) (req l d.req).text
    let after := mismatchOutput l m.name d.name pool
    have bad : ¬ dependencyAccepts l d := fun h => Bool.noConfusion (decision.mpr h)
    have ready : FeatureSpan after (dependencyTarget after d) (depInterval false d) :=
      ⟨⟨valid.packed.extent, valid.packed.limit, valid.packed.targets⟩, valid.inside,
        valid.fits, valid.length, valid.mapped, valid.inverse⟩
    obtain ⟨w, sent, next⟩ := send_requests m i d after ready
    refine ⟨after, w, .rejected bad pool (fun h => (bytes h).1), sent, fun out rest => ?_⟩
    obtain ⟨b, rb, cb⟩ := report.bound
    obtain ⟨c, rc, cc⟩ := Both.bound (next out rest)
    let k := a + b + c
    refine ⟨⟨k, fun f => ?_⟩, k + targetCheckCost, fun f => ?_⟩
    · have x := ra (f + k) (by unfold k; omega)
      have y := rb (f + k) (by unfold k; omega)
      have z := rc (f + k) (by unfold k; omega)
      simp only [dependencyVersion] at x y
      simp only [targetCode, opendependencies10, x, y]
      exact z
    · have x := ca (f + k + 1) (by unfold k; omega)
      have y := cb (f + k) (by unfold k; omega)
      have z := cc (f + k) (by unfold k; omega)
      simp only [dependencyVersion] at x y
      rw [← Nat.add_assoc]
      simp only [«$block_select_dependencies_10$fuel», «$block_select_dependencies_13$fuel»,
        x, y, Bind.bind, Option.bind]
      exact z
  · obtain ⟨w, sent, next⟩ := send_requests m i d l valid
    refine ⟨l, w, .accepted (decision.mp rfl), sent, fun out rest => ?_⟩
    obtain ⟨b, rb, cb⟩ := Both.bound (next out rest)
    let k := a + b
    refine ⟨⟨k, fun f => ?_⟩, k + targetCheckCost, fun f => ?_⟩
    · have x := ra (f + k) (by unfold k; omega)
      have y := rb (f + k) (by unfold k; omega)
      unfold dependencyVersion at x
      simp only [targetCode, opendependencies10, x]
      exact y
    · have x := ca (f + k + 1) (by unfold k; omega)
      have y := cb (f + k) (by unfold k; omega)
      unfold dependencyVersion at x
      rw [← Nat.add_assoc]
      simp only [«$block_select_dependencies_10$fuel», «$block_select_dependencies_14$fuel»,
        x, Bind.bind, Option.bind]
      exact y
end

section


def missingOutput (l : L) (m : Man) (i : UInt64) (d : Dep) (pool : Array UInt8) (ml : UInt64) :=
  let report := diagnostic missingDependency m.name (soff l d.name) (slen l d.name) (mark l) ml
  { recordIndex l (depIndex m i) with pool, diags := l.diags.push report }

theorem missing_report (l : L) (m : Man) (i : UInt64) (d : Dep) :
    let b := recordIndex l (depIndex m i)
    ∃ pool : Array UInt8,
      pool.toList = l.pool.toList ++ missingDependencyText.toUTF8.data.toList ∧
      Both (fun f => emitIdentity f b missingDependency m.name d.name missingDependencyText)
        (fun f => «emit_id$fuel» f b missingDependency m.name d.name missingDependencyText)
        ((), missingOutput l m i d pool (since { l with pool } (mark l))) := by
  let b := recordIndex l (depIndex m i)
  obtain ⟨pool, _, both⟩ := write_text b missingDependencyText
  have bytes := append_literal_bytes b missingDependencyText pool both (by decide)
  obtain ⟨⟨k, run⟩, j, check⟩ := both
  refine ⟨pool, bytes, ⟨k, fun f => ?_⟩, j + 1, fun f => ?_⟩
  · specialize run f
    unfold b at run
    simp only [emitIdentity, openidentity, run]
    rfl
  · specialize check f
    unfold b at check
    rw [← Nat.add_assoc]
    simp only [«emit_id$fuel», Bind.bind, Option.bind, check]
    rfl

inductive Dispatched (l : L) (m : Man) (i : UInt64) (d : Dep) : L → Prop where
  | missing (notFound : dependencyTarget l d = Vesper.none) (pool : Array UInt8)
      (bytes : pool.toList = l.pool.toList ++ missingDependencyText.toUTF8.data.toList) :
      Dispatched l m i d (missingOutput l m i d pool (since { l with pool } (mark l)))
  | selected (found : dependencyTarget l d ≠ Vesper.none) {v w : L}
      (checked : VersionCheck (recordIndex l (depIndex m i)) m.name d v) (sent : SentRequests v d w) :
      Dispatched l m i d w

def DispatchRun (m : Man) (i : UInt64) (d : Dep) (l out : L) :=
  Both (fun f => dispatchCode f i m.dep_n (depIndex m i) d l m m.name)
    (fun f => «$block_select_dependencies_7$fuel» f i m.dep_n (depIndex m i) d l m m.name) ((), out)

abbrev missingCost : Nat := 5
abbrev missingBudget : Nat := 3

theorem dispatch_dependency (l : L) (m : Man) (i : UInt64) (d : Dep) (ready : TransferReady l d) :
    ∃ v, Dispatched l m i d v ∧ ∀ out, DependencyRun m (i + 1) v out → DispatchRun m i d l out := by
  let pushed := recordIndex l (depIndex m i)
  cases hit : (sw l.pof d.name != Vesper.none)
  · have missing : dependencyTarget l d = Vesper.none := by simpa [dependencyTarget] using hit
    obtain ⟨pool, bytes, report⟩ := missing_report l m i d
    refine ⟨_, .missing missing pool bytes, fun out rest => ?_⟩
    obtain ⟨a, ra, ca⟩ := report.bound
    obtain ⟨b, rb, cb⟩ := Both.bound rest
    let k := a + b
    refine ⟨⟨k, fun f => ?_⟩, k + missingCost, fun f => ?_⟩
    · have x := ra (f + k) (by unfold k; omega)
      have y := rb (f + k) (by unfold k; omega)
      simp only [recordIndex, missingDependency, missingDependencyText] at x
      simp only [dispatchCode, opendependencies7, hit, x]
      exact y
    · have x := ca (f + k + missingBudget) (by unfold k; omega)
      have y := cb (f + k) (by unfold k; omega)
      simp only [recordIndex, missingDependency, missingDependencyText, missingBudget] at x
      rw [← Nat.add_assoc]
      simp only [«$block_select_dependencies_7$fuel», «$block_select_dependencies_11$fuel»,
        «$block_select_dependencies_12$fuel», «$block_select_dependencies_9$fuel»,
        «$block_select_dependencies_16$fuel», hit, x, Bind.bind, Option.bind]
      exact y
  · have found : dependencyTarget l d ≠ Vesper.none := by simpa [dependencyTarget] using hit
    have valid := ready found
    have target : FeatureSpan pushed (dependencyTarget pushed d) (depInterval false d) :=
      ⟨⟨valid.packed.extent, valid.packed.limit, valid.packed.targets⟩,
        valid.inside, valid.fits, valid.length, valid.mapped, valid.inverse⟩
    obtain ⟨v, w, checked, sent, next⟩ := target_requests m i d pushed target
    refine ⟨w, .selected found checked sent, fun out rest => ?_⟩
    obtain ⟨⟨k, run⟩, j, check⟩ := next out rest
    refine ⟨⟨k, fun f => ?_⟩, j + 1, fun f => ?_⟩
    · simp only [dispatchCode, opendependencies7, hit]
      exact run f
    · rw [← Nat.add_assoc]
      simp only [«$block_select_dependencies_7$fuel», hit]
      exact check f
end

section


variable {l v w : L} {m : Man} {i : UInt64} {d : Dep}

theorem dispatched_frame (active : Dispatched l m i d v) :
    DependencyFrame l v ∧ v.ea = l.ea.push (depIndex m i) := by
  cases active with
  | missing => exact ⟨⟨rfl, rfl⟩, rfl⟩
  | selected found checked sent =>
    obtain ⟨frame, size, _, _⟩ := sent
    cases checked <;> rw [frame] <;> exact ⟨⟨rfl, size.1⟩, rfl⟩

inductive DependencySteps (m : Man) : UInt64 → L → L → Prop where
  | finish (l : L) : DependencySteps m m.dep_n l l
  | skip {i l out} (lt : i < m.dep_n) (off : ¬ dependencyEnabled l (visitDependency l m i))
      (rest : DependencySteps m (i + 1) l out) : DependencySteps m i l out
  | take {i l v out} (lt : i < m.dep_n) (on : dependencyEnabled l (visitDependency l m i))
      (step : Dispatched l m i (visitDependency l m i) v)
      (rest : DependencySteps m (i + 1) v out) : DependencySteps m i l out

abbrev dispatchSkipCost : Nat := 7
abbrev dispatchTakeCost : Nat := 4
abbrev dispatchStopCost : Nat := 2
abbrev dispatchEntryCost : Nat := 2

theorem dispatch_skip (lt : i < m.dep_n) (off : ¬ dependencyEnabled l (visitDependency l m i))
    (rest : DependencyRun m (i + 1) l w) : DependencyRun m i l w := by
  obtain ⟨⟨k, run⟩, j, check⟩ := rest
  simp [dependencyEnabled, visitDependency, depIndex] at off
  refine ⟨⟨k + 1, fun f => ?_⟩, j + dispatchSkipCost, fun f => ?_⟩
  · rw [← Nat.add_assoc, dispatchLoop]
    simp only [opendependencies1, decide_eq_true lt, off.1, off.2]
    exact run f
  · rw [← Nat.add_assoc]
    simp only [«$block_select_dependencies_1$fuel», «$block_select_dependencies_2$fuel»,
      «$block_select_dependencies_5$fuel», «$block_select_dependencies_6$fuel»,
      «$block_select_dependencies_8$fuel», «$block_select_dependencies_9$fuel»,
      «$block_select_dependencies_16$fuel», decide_eq_true lt, off.1, off.2]
    exact check f

theorem dispatch_take (lt : i < m.dep_n) (on : dependencyEnabled l (visitDependency l m i))
    (rest : DispatchRun m i (visitDependency l m i) l w) : DependencyRun m i l w := by
  obtain ⟨⟨k, run⟩, j, check⟩ := rest
  let d := dep l (add m.dep_at i)
  have marked : d.opt = true → sbool l.marks d.name = true := by
    intro optional
    rcases on with required | hit
    · exact False.elim (Bool.noConfusion (required.symm.trans optional))
    · exact hit
  refine ⟨⟨k + 1, fun f => ?_⟩, j + dispatchTakeCost, fun f => ?_⟩
  · rw [← Nat.add_assoc, dispatchLoop]
    cases opt : d.opt
    · unfold d at opt
      simp only [opendependencies1, decide_eq_true lt, opt]
      exact run f
    · have set := marked opt
      unfold d at opt set
      simp only [opendependencies1, decide_eq_true lt, opt, set]
      exact run f
  · rw [← Nat.add_assoc]
    cases opt : d.opt
    · unfold d at opt
      simp only [«$block_select_dependencies_1$fuel», «$block_select_dependencies_2$fuel»,
        «$block_select_dependencies_4$fuel», «$block_select_dependencies_6$fuel», decide_eq_true lt, opt]
      exact check f
    · have set := marked opt
      unfold d at opt set
      simp only [«$block_select_dependencies_1$fuel», «$block_select_dependencies_2$fuel»,
        «$block_select_dependencies_5$fuel», «$block_select_dependencies_6$fuel», decide_eq_true lt, opt, set]
      exact check f
end

section


theorem dispatch_loop {l : L} {m : Man} (ready : DependenciesReady l m)
    (i : UInt64) (le : i.toNat ≤ m.dep_n.toNat) :
    ∃ out, DependencySteps m i l out ∧ DependencyRun m i l out := by
  by_cases lt : i < m.dep_n
  · have before : i.toNat < m.dep_n.toNat := lt
    have next := successor lt
    by_cases on : dependencyEnabled l (visitDependency l m i)
    · obtain ⟨v, step, advance⟩ := dispatch_dependency l m i (visitDependency l m i) (ready i lt)
      obtain ⟨out, steps, done⟩ := dispatch_loop (frame_ready (dispatched_frame step).1 ready)
        (i + 1) (by omega)
      exact ⟨out, .take lt on step steps, dispatch_take lt on (advance out done)⟩
    · obtain ⟨out, steps, done⟩ := dispatch_loop ready (i + 1) (by omega)
      exact ⟨out, .skip lt on steps, dispatch_skip lt on done⟩
  · have eq := UInt64.toNat_inj.mp (Nat.le_antisymm le (Nat.le_of_not_lt lt))
    subst i
    refine ⟨l, .finish l, ⟨1, fun f => ?_⟩, dispatchStopCost, fun f => ?_⟩
    · rw [dispatchLoop]
      simp only [opendependencies1, decide_eq_false lt]
      rfl
    · simp only [«$block_select_dependencies_1$fuel», «$block_select_dependencies_3$fuel»,
        decide_eq_false lt]
      rfl
termination_by m.dep_n.toNat - i.toNat
decreasing_by all_goals omega

def liveIndices (l : L) (m : Man) (i : UInt64) : List UInt64 :=
  if i < m.dep_n then
    let d := visitDependency l m i
    let rest := liveIndices l m (i + 1)
    if !d.opt || sbool l.marks d.name then depIndex m i :: rest else rest
  else []
termination_by m.dep_n.toNat - i.toNat
decreasing_by
  have lt : i < m.dep_n := by assumption
  have before : i.toNat < m.dep_n.toNat := lt
  rw [successor lt]
  omega

variable {m : Man} {i : UInt64} {l v w : L}

theorem frame_live (f : DependencyFrame l v) (m : Man) (i : UInt64) :
    liveIndices v m i = liveIndices l m i := by
  by_cases lt : i < m.dep_n
  · have before : i.toNat < m.dep_n.toNat := lt
    have next := successor lt
    have rest := frame_live f m (i + 1)
    rw [liveIndices.eq_def v, liveIndices.eq_def l, ite_eq_left lt, ite_eq_left lt]
    simp only [rest]
    rw [f.fixed]
    rfl
  · rw [liveIndices.eq_def v, liveIndices.eq_def l, ite_eq_right lt, ite_eq_right lt]
termination_by m.dep_n.toNat - i.toNat
decreasing_by omega

theorem dispatch_indices (steps : DependencySteps m i l w) :
    DependencyFrame l w ∧ w.ea.toList = l.ea.toList ++ liveIndices l m i := by
  induction steps with
  | finish l =>
    refine ⟨⟨rfl, rfl⟩, ?_⟩
    have stop : ¬ m.dep_n < m.dep_n := Nat.lt_irrefl _
    rw [liveIndices, ite_eq_right stop, List.append_nil]
  | @skip i l out lt off rest ih =>
    refine ⟨ih.1, ?_⟩
    simp [dependencyEnabled] at off
    rw [liveIndices, ite_eq_left lt]
    simpa [off.1, off.2] using ih.2
  | @take i l v out lt on step rest ih =>
    obtain ⟨frame, push⟩ := dispatched_frame step
    refine ⟨frame_follow frame ih.1, ?_⟩
    rw [ih.2, frame_live frame, push, Array.toList_push, List.append_assoc, liveIndices.eq_def l m i,
      ite_eq_left lt]
    rcases on with required | marked
    · simp [required]
    · simp [marked]
end

section


def routedTo (l : L) (d : Dep) (p : UInt64) :=
  dependencyTarget l d ≠ Vesper.none ∧ dependencyTarget l d = p

def activeFrom (l : L) (m : Man) (i : UInt64) (P : Dep → Prop) :=
  ∃ k : UInt64, i.toNat ≤ k.toNat ∧ k.toNat < m.dep_n.toNat ∧
    dependencyEnabled l (visitDependency l m k) ∧ P (visitDependency l m k)

def targetFrom (l : L) (m : Man) (i p : UInt64) :=
  activeFrom l m i (fun d => routedTo l d p)

def requestedColumn (l : L) (d : Dep) (p j : UInt64) :=
  routedTo l d p ∧ member l (depInterval false d) (sw l.flist j)

def requestsFrom (l : L) (m : Man) (i p j : UInt64) :=
  activeFrom l m i (fun d => requestedColumn l d p j)

variable {m : Man} {i : UInt64} {l v w : L} {d : Dep}

theorem active_from_next (l : L) (P : Dep → Prop) (lt : i < m.dep_n) :
    activeFrom l m i P ↔
      (dependencyEnabled l (visitDependency l m i) ∧ P (visitDependency l m i)) ∨
        activeFrom l m (i + 1) P := by
  have step := successor lt
  constructor
  · rintro ⟨k, lo, hi, on, yes⟩
    by_cases eq : i.toNat = k.toNat
    · have same := UInt64.toNat_inj.mp eq
      subst k
      exact .inl ⟨on, yes⟩
    exact .inr ⟨k, by omega, hi, on, yes⟩
  · rintro (⟨on, yes⟩ | ⟨k, lo, hi, on, yes⟩)
    · exact ⟨i, Nat.le_refl _, lt, on, yes⟩
    · exact ⟨k, by omega, hi, on, yes⟩

theorem dispatch_row (step : Dispatched l m i d v) {p j : UInt64} (inside : p < l.np) (col : j < l.nf) :
    rowBit v.frow l.nf p j = true ↔ rowBit l.frow l.nf p j = true ∨ requestedColumn l d p j := by
  cases step with
  | missing notFound =>
    exact (or_iff_left (fun h => h.1.1 notFound)).symm
  | selected found checked sent =>
    have rule : requestedColumn l d p j ↔
        dependencyTarget l d = p ∧ member l (depInterval false d) (sw l.flist j) :=
      ⟨fun h => ⟨h.1.2, h.2⟩, fun h => ⟨⟨found, h.1⟩, h.2⟩⟩
    rw [rule]
    cases checked <;> exact sent.features.2 p j inside col

theorem dispatch_rows (steps : DependencySteps m i l w)
    {p j : UInt64} (inside : p < l.np) (col : j < l.nf) :
    rowBit w.frow l.nf p j = true ↔ rowBit l.frow l.nf p j = true ∨ requestsFrom l m i p j := by
  induction steps with
  | finish l =>
    refine (or_iff_left ?_).symm
    rintro ⟨k, lo, hi, _⟩
    omega
  | @skip i l out lt off rest ih =>
    rw [ih inside col, requestsFrom, requestsFrom, active_from_next l _ lt]
    simp only [off, false_and, false_or]
  | @take i l v out lt on step rest ih =>
    have frame := (dispatched_frame step).1
    have np : v.np = l.np := by rw [frame.fixed]
    have nf : v.nf = l.nf := by rw [frame.fixed]
    have more := ih (by rw [np]; exact inside) (by rw [nf]; exact col)
    have stable : requestsFrom v m (i + 1) p j = requestsFrom l m (i + 1) p j := by
      rw [frame.fixed]
      rfl
    rw [stable, nf] at more
    rw [more, dispatch_row step inside col, requestsFrom, requestsFrom, active_from_next l _ lt]
    simp only [on, true_and, or_assoc]
end

section


def wakeTarget (l : L) (d : Dep) (p : UInt64) :=
  routedTo l d p ∧ scheduled l p (depInterval false d)

def wakeFrom (l : L) (m : Man) (i p : UInt64) :=
  activeFrom l m i (fun d => wakeTarget l d p)

def QueueExtension (l v : L) (P : UInt64 → Prop) :=
  ∃ added, v.queue.toList = l.queue.toList ++ added ∧
    (∀ p, p ∈ added → p < l.np) ∧ (∀ p, p < l.np → (p ∈ added ↔ P p))

variable {m : Man} {i : UInt64} {l v w : L} {d : Dep}

theorem dispatch_enqueue (step : Dispatched l m i d v) :
    QueueExtension l v (wakeTarget l d) := by
  cases step with
  | missing notFound =>
    refine ⟨[], (List.append_nil _).symm, by simp, fun p _ => ?_⟩
    simp [wakeTarget, routedTo, notFound]
  | selected found checked sent =>
    have action : forwardedQueue l (dependencyTarget l d) (depInterval false d) v.queue := by
      cases checked <;> exact sent.schedule
    have inside : dependencyTarget l d < l.np := by cases checked <;> exact sent.inside
    by_cases yes : scheduled l (dependencyTarget l d) (depInterval false d)
    · refine ⟨[dependencyTarget l d], by rw [action.1 yes, Array.toList_push], ?_, fun p _ => ?_⟩
      · simpa using inside
      · rw [List.mem_singleton]
        refine ⟨fun eq => ?_, fun h => h.1.2.symm⟩
        subst p
        exact ⟨⟨found, rfl⟩, yes⟩
    · refine ⟨[], by rw [action.2 yes, List.append_nil], by simp, fun p _ => ?_⟩
      refine ⟨fun h => False.elim (List.not_mem_nil h), fun h => False.elim (yes ?_)⟩
      rw [h.1.2]
      exact h.2

theorem wake_after (step : Dispatched l m i d v) {p : UInt64} (inside : p < l.np)
    (other : Dep) :
    wakeTarget l d p ∨ wakeTarget v other p ↔ wakeTarget l d p ∨ wakeTarget l other p := by
  have frame := (dispatched_frame step).1
  have stable : wakeTarget v other p ↔ routedTo l other p ∧
      (sbool l.reach p = false ∨ ∃ j, j < l.nf ∧
        member l (depInterval false other) (sw l.flist j) ∧ rowBit v.frow l.nf p j = false) := by
    rw [frame.fixed]
    rfl
  rw [stable]
  constructor
  · rintro (yes | ⟨target, unreached | ⟨j, col, mem, clear⟩⟩)
    · exact .inl yes
    · exact .inr ⟨target, .inl unreached⟩
    refine .inr ⟨target, .inr ⟨j, col, mem, Bool.eq_false_iff.mpr (fun hit => ?_)⟩⟩
    have set := (dispatch_row step inside col).mpr (.inl hit)
    exact Bool.noConfusion (clear.symm.trans set)
  · rintro (yes | ⟨target, unreached | ⟨j, col, mem, clear⟩⟩)
    · exact .inl yes
    · exact .inr ⟨target, .inl unreached⟩
    cases now : rowBit v.frow l.nf p j
    · exact .inr ⟨target, .inr ⟨j, col, mem, now⟩⟩
    rcases (dispatch_row step inside col).mp now with old | ⟨same, request⟩
    · exact False.elim (Bool.noConfusion (clear.symm.trans old))
    exact .inl ⟨same, .inr ⟨j, col, request, clear⟩⟩
end

section


variable {m : Man} {i : UInt64} {l v w : L} {d : Dep}

theorem wake_tail (step : Dispatched l m i d v) {p : UInt64} (inside : p < l.np) :
    wakeTarget l d p ∨ wakeFrom v m (i + 1) p ↔ wakeTarget l d p ∨ wakeFrom l m (i + 1) p := by
  have stable : wakeFrom v m (i + 1) p ↔ activeFrom l m (i + 1) (fun x => wakeTarget v x p) := by
    rw [(dispatched_frame step).1.fixed]
    rfl
  rw [stable]
  constructor
  · rintro (hit | ⟨k, lo, hi, enabled, hit⟩)
    · exact .inl hit
    rcases (wake_after step inside _).mp (.inr hit) with now | later
    · exact .inl now
    exact .inr ⟨k, lo, hi, enabled, later⟩
  · rintro (hit | ⟨k, lo, hi, enabled, hit⟩)
    · exact .inl hit
    rcases (wake_after step inside _).mpr (.inr hit) with now | later
    · exact .inl now
    exact .inr ⟨k, lo, hi, enabled, later⟩

theorem dispatch_queue (steps : DependencySteps m i l w) :
    QueueExtension l w (wakeFrom l m i) := by
  induction steps with
  | finish l =>
    refine ⟨[], (List.append_nil _).symm, by simp, fun p _ => ?_⟩
    refine ⟨fun h => False.elim (List.not_mem_nil h), ?_⟩
    rintro ⟨k, lo, hi, _⟩
    omega
  | @skip i l out lt off rest ih =>
    obtain ⟨added, eq, size, iff⟩ := ih
    refine ⟨added, eq, size, fun p inside => ?_⟩
    rw [iff p inside, wakeFrom, wakeFrom, active_from_next l _ lt]
    simp only [off, false_and, false_or]
  | @take i l v out lt on step rest ih =>
    have frame := (dispatched_frame step).1
    have np : v.np = l.np := by rw [frame.fixed]
    obtain ⟨left, start, bound, first⟩ := dispatch_enqueue step
    obtain ⟨right, finish, size, more⟩ := ih
    refine ⟨left ++ right, by rw [finish, start, List.append_assoc], ?_, fun p inside => ?_⟩
    · intro p mem
      rcases List.mem_append.mp mem with h | h
      · exact bound p h
      · rw [← np]
        exact size p h
    · rw [List.mem_append, first p inside, more p (by rwa [np]), wake_tail step inside,
        wakeFrom, wakeFrom, active_from_next l _ lt]
      simp only [on, true_and]

theorem selected_dependencies (ready : DependenciesReady l m) :
    ∃ out, DependencySteps m 0 l out ∧ DependencyFrame l out ∧
      out.ea.toList = l.ea.toList ++ liveIndices l m 0 ∧
      (∀ p j, p < l.np → j < l.nf →
        (rowBit out.frow l.nf p j = true ↔ rowBit l.frow l.nf p j = true ∨ requestsFrom l m 0 p j)) ∧
      QueueExtension l out (wakeFrom l m 0) ∧
      Both (fun f => scanCode f l m.name m) (fun f => «select_dependencies$fuel» f l m.name m)
        ((), out) := by
  obtain ⟨out, steps, ⟨k, run⟩, j, check⟩ := dispatch_loop ready 0 (by simp)
  obtain ⟨frame, indices⟩ := dispatch_indices steps
  refine ⟨out, steps, frame, indices, fun _ _ => dispatch_rows steps, dispatch_queue steps,
    ⟨k, fun f => run f⟩, j + dispatchEntryCost, fun f => ?_⟩
  rw [← Nat.add_assoc]
  simp only [«select_dependencies$fuel», «$block_select_dependencies_0$fuel»]
  exact check f
end

section


def namedDependency (b : L) (p : UInt64) (m : Man) (d : Dep) :=
  d.opt = false ∨ ∃ i, i < m.feat_n ∧
    RequestedPath (visitReached b p) p m (featureAt b m i).name ∧ requestsDep b (featureAt b m i) d.name

variable {b l v w : L} {p : UInt64} {m : Man}

theorem prepared_dependencies {nf i : UInt64} (h : Prepared b l nf)
    (size : b.marks.size = b.k.toNat) (valid : UniverseInputs b false) (lt : i < b.sel_n)
    (fits : b.np.toNat * nf.toNat < UInt64.size)
    (bounds : ∀ name, sw b.pof name ≠ Vesper.none → sw b.pof name < b.np) :
    DependenciesReady (initialized { l with nf := nf } b.np) (man b (add b.sel_at i)) := by
  let m := man b (add b.sel_at i)
  let start := initialized { l with nf := nf } b.np
  have rows := congrArg L.deps h.features.frame
  have table := congrArg L.pof h.features.frame
  change start.deps = b.deps at rows
  change start.pof = b.pof at table
  change DependenciesReady start m
  intro j lj
  have same : visitDependency start m j = dep b (add m.dep_at j) := by
    simp only [visitDependency, depIndex, dep, «$block_dep_0», rows]
  unfold TransferReady dependencyTarget
  rw [same, table]
  exact fun found => prepared_transfer h size valid lt lj (bounds _ found) fits

theorem refreshed_dependencies (start : VisitStart b p m true l)
    (effects : Effects l p m m.feat_n v) (ready : DependenciesReady b m) :
    DependenciesReady v m := by
  obtain ⟨u, closure, result⟩ := start.stages
  rcases result with ⟨impossible, _⟩ | ⟨_, _, saved⟩
  · contradiction
  have frame := congrArg (fun x : L => { x with
    pool := u.pool, diags := u.diags, frow := u.frow, work := u.work }) closure.frame
  change u = { visitReached b p with pool := u.pool, diags := u.diags, frow := u.frow, work := u.work } at frame
  have fields := saved.frame
  rw [frame] at fields
  rw [effects.frame, fields]
  intro j lj found
  have span := ready j lj found
  refine ⟨⟨span.packed.extent, span.packed.limit, ?_⟩, span.inside, span.fits,
    closure.size.trans span.length, span.mapped, span.inverse⟩
  intro id mem
  have len : v.marks.size = b.marks.size := by
    rw [effects.deps.1, fields]
    rfl
  change id.toNat < v.marks.size
  rw [len]
  exact span.packed.targets id mem

theorem enabled_after_effects (start : VisitStart b p m true l)
    (names : ∀ i, i < m.feat_n → featureId b (featureAt b m i).name)
    (empty : Scratch b) (effects : Effects l p m m.feat_n v) (d : Dep) :
    dependencyEnabled v d ↔ namedDependency b p m d := by
  obtain ⟨u, closure, result⟩ := start.stages
  rcases result with ⟨impossible, _⟩ | ⟨_, _, saved⟩
  · contradiction
  have frame := congrArg (fun x : L => { x with
    pool := u.pool, diags := u.diags, frow := u.frow, work := u.work }) closure.frame
  change u = { visitReached b p with pool := u.pool, diags := u.diags, frow := u.frow, work := u.work } at frame
  have fields := saved.frame
  rw [frame] at fields
  have row := start.row
  have marked := effects.deps.2 d.name
  rw [fields] at row marked
  change sbool v.marks d.name = true ↔ sbool b.marks d.name = true ∨
    chosenBy { b with nrow := l.nrow } p m (requestsDep b) m.feat_n d.name at marked
  unfold dependencyEnabled namedDependency
  rw [marked, empty.empty]
  simp only [Bool.false_eq_true, false_or, chosenBy]
  apply or_congr_right
  apply exists_congr
  intro i
  apply and_congr_right
  intro li
  obtain ⟨col, mapped⟩ := names i li
  have exactRow := row _ col
  rw [mapped] at exactRow
  exact and_congr exactRow Iff.rfl
end

section


variable {b : L} {p : UInt64} {m : Man}

theorem visit_dependencies (features : ExpansionInputs b p m) (ok : RefreshInputs b p m)
    (size : b.reach.size = b.np.toNat) (selected : Selected b p m)
    (names : ∀ i, i < m.feat_n → featureId b (featureAt b m i).name)
    (inputs : EffectInputs b p m) (empty : Scratch b) (ready : DependenciesReady b m) :
    let current := man b (sw b.psel p)
    ∃ changed v, VisitStart b p m changed v ∧
      Both (fun f => visitStart f b p (mul p b.nf) (mul p b.nc) current)
        (fun f => «prepare_visit$fuel» f b p (mul p b.nf) (mul p b.nc) current) (changed, v) ∧
      (changed = true → ∃ l out, Effects v p m m.feat_n l ∧
        (∀ j, j < b.nc → (rowBit out.rrow b.nc p j = true ↔ featureRequirements b p m (sw b.clist j))) ∧
        (∀ d, dependencyEnabled l d ↔ namedDependency b p m d) ∧
        DependencySteps m 0 l out ∧ out.ea.toList = l.ea.toList ++ liveIndices l m 0 ∧
        QueueExtension l out (wakeFrom l m 0) ∧
        Both (fun f => effectsCode f v (mul p b.nf) (mul p b.nc) current)
          (fun f => «select_effects$fuel» f v (mul p b.nf) (mul p b.nc) current) ((), l) ∧
        Both (fun f => scanCode f l current.name current)
          (fun f => «select_dependencies$fuel» f l current.name current) ((), out)) := by
  obtain ⟨changed, v, start, ran, next⟩ := visit_requirements features ok size selected names inputs
  refine ⟨changed, v, start, ran, ?_⟩
  intro yes
  subst changed
  obtain ⟨l, effects, caps, done⟩ := next rfl
  obtain ⟨out, steps, frame, indices, _, queue, sent⟩ :=
    selected_dependencies (refreshed_dependencies start effects ready)
  refine ⟨l, out, effects, ?_, enabled_after_effects start names empty effects,
    steps, indices, queue, done, ?_⟩
  · rw [frame.fixed]
    exact caps
  · have table : man b (sw b.psel p) = m := manifest_read rfl selected
    rw [table]
    exact sent
end

section


section

def depSpan (b : L) (m : Man) (i : UInt64) := featureDeps (featureAt b m i)

def leftMarked (b : L) (m : Man) (i j d : UInt64) :=
  sbool b.marks d = true ∧
  ¬(∃ k, k < i ∧ member b (depSpan b m k) d) ∧ ¬seen b (depSpan b m i) j d

variable {b : L} {m : Man} {i j : UInt64} {mask : Array Bool}

theorem left_initial (b : L) (m : Man) : Represents b b.marks (leftMarked b m 0 0) :=
  ⟨rfl, by simp [leftMarked, seen]⟩

theorem left_clear (span : ValidSpan b (depSpan b m i)) (lt : j < (depSpan b m i).count)
    (rep : Represents b mask (leftMarked b m i j)) :
    Represents b (write b (depSpan b m i) mask j false) (leftMarked b m i (j + 1)) := by
  refine ⟨(set_size _ _ _).trans rep.1, fun d => ?_⟩
  rw [write, set_read _ _ _ _ (span_bit span lt rep.1)]
  by_cases eq : id_at b (add (depSpan b m i).start j) = d
  · simp [eq, leftMarked, span_next span lt]
  · rw [ite_eq_right eq, rep.2]
    simp [leftMarked, span_next span lt, eq]

theorem left_feature (lt : i < m.feat_n)
    (rep : Represents b mask (leftMarked b m i (depSpan b m i).count)) :
    Represents b mask (leftMarked b m (i + 1) 0) := by
  refine ⟨rep.1, fun d => ?_⟩
  rw [rep.2]
  simp only [leftMarked, exists_step lt (fun k => member b (depSpan b m k) d)]
  simp [member, seen, not_or]

structure Cleanup (b : L) (m : Man) (original : Array Bool) : Prop where
  spans : ∀ i, i < m.feat_n → ValidSpan b (depSpan b m i)
  marks : ∀ d, sbool b.marks d = true → ∃ i, i < m.feat_n ∧ member b (depSpan b m i) d
  size : b.marks.size = original.size
  limit : original.size ≤ UInt64.size
  off : ∀ d, sbool original d = false

theorem left_restored {original : Array Bool} (ready : Cleanup b m original)
    (rep : Represents b mask (leftMarked b m m.feat_n 0)) : mask = original := by
  apply Array.ext (rep.1.trans ready.size)
  intro k km kb
  have index : k.toUInt64.toNat = k :=
    Nat.mod_eq_of_lt (Nat.lt_of_lt_of_le kb ready.limit)
  have off := ready.off k.toUInt64
  have now := rep.2 k.toUInt64
  have off' : sbool mask k.toUInt64 = false := Bool.eq_false_iff.mpr
    (fun h => ((now.mp h).2.1 (ready.marks _ (now.mp h).1)).elim)
  rw [bit_read, index, Array.getElem?_eq_getElem kb] at off
  rw [bit_read, index, Array.getElem?_eq_getElem km] at off'
  exact off'.trans off.symm

end

end

section


section

abbrev NativeCode := Nat → UInt64 → UInt64 → L → UInt64 → Unit × L
abbrev ClearOuter := UInt64 → UInt64 → Man → UInt64 → UInt64 → L → UInt64 → Unit × L
abbrev ClearInner := UInt64 → UInt64 → UInt64 → UInt64 → Man → UInt64 → UInt64 → Feat → L →
  UInt64 → Unit × L

def clearCode (next : NativeCode) : Nat → ClearOuter × ClearInner
  | 0 => (fun _ _ _ _ _ _ _ => default, fun _ _ _ _ _ _ _ _ _ _ => default)
  | f + 1 =>
    let previous := clearCode next f
    (openvisit5 previous.2 (next f), openvisit8 previous.2 previous.1)

def OuterRun (next : NativeCode) (p start : UInt64) (m : Man) (i : UInt64) (l out : L) :=
  Both (fun f => (clearCode next f).1 i m.feat_n m m.name start l p)
    (fun f => «$block_visit_5$fuel» f i m.feat_n m m.name start l p) ((), out)

def InnerRun (next : NativeCode) (p start : UInt64) (m : Man) (i j : UInt64) (ft : Feat) (l out : L) :=
  Both (fun f => (clearCode next f).2 i m.feat_n j ft.deps_n m m.name start ft l p)
    (fun f => «$block_visit_8$fuel» f i m.feat_n j ft.deps_n m m.name start ft l p) ((), out)

abbrev clearInnerCost : Nat := 3
abbrev clearOuterCost : Nat := 2

theorem clear_inner {b : L} {m : Man} {i : UInt64}
    (next : NativeCode) (p start : UInt64) (lt : i < m.feat_n)
    (valid : ValidSpan b (depSpan b m i)) (j : UInt64) (le : j.toNat ≤ (depSpan b m i).count.toNat)
    (mask : Array Bool) (rep : Represents b mask (leftMarked b m i j)) :
    ∃ restored, Represents b restored (leftMarked b m (i + 1) 0) ∧
      ∀ out, OuterRun next p start m (i + 1) { b with marks := restored } out →
        InnerRun next p start m i j (featureAt b m i) { b with marks := mask } out := by
  by_cases more : j < (depSpan b m i).count
  · have before : j.toNat < (depSpan b m i).count.toNat := more
    have step := successor more
    obtain ⟨restored, ready, proceed⟩ := clear_inner next p start lt valid (j + 1)
      (by omega) _ (left_clear valid more rep)
    refine ⟨restored, ready, fun out rest => ?_⟩
    obtain ⟨⟨k, run⟩, h, check⟩ := proceed out rest
    change j < (featureAt b m i).deps_n at more
    refine ⟨⟨k + 1, fun f => ?_⟩, h + clearInnerCost, fun f => ?_⟩
    · rw [← Nat.add_assoc, clearCode]
      simp only [openvisit8, decide_eq_true more]
      exact run f
    · rw [← Nat.add_assoc]
      simp only [«$block_visit_8$fuel», «$block_visit_9$fuel», «$block_visit_11$fuel»,
        decide_eq_true more]
      exact check f
  · have eq := UInt64.toNat_inj.mp (Nat.le_antisymm le (Nat.le_of_not_lt more))
    subst j
    refine ⟨mask, left_feature lt rep, fun out rest => ?_⟩
    obtain ⟨⟨k, run⟩, h, check⟩ := rest
    refine ⟨⟨k + 1, fun f => ?_⟩, h + clearInnerCost, fun f => ?_⟩
    · rw [← Nat.add_assoc, clearCode]
      simp only [openvisit8, depSpan, featureDeps, UInt64.lt_irrefl, decide_false, Bool.false_eq_true, ↓reduceIte]
      exact run f
    · rw [← Nat.add_assoc]
      simp only [«$block_visit_8$fuel», «$block_visit_10$fuel», «$block_visit_12$fuel»,
        depSpan, featureDeps, UInt64.lt_irrefl, decide_false, Bool.false_eq_true, ↓reduceIte]
      exact check f
termination_by (depSpan b m i).count.toNat - j.toNat
decreasing_by omega

end

end

section


section

def NativeRun (next : NativeCode) (p name start : UInt64) (l out : L) :=
  Both (fun f => next f name start l p)
    (fun f => «$block_visit_7$fuel» f name start l p) ((), out)

variable {b l v w : L} {m : Man} {p : UInt64} {original : Array Bool}

theorem clear_outer (next : NativeCode) (p start : UInt64)
    (ready : Cleanup b m original) (i : UInt64) (le : i.toNat ≤ m.feat_n.toNat)
    (mask : Array Bool) (rep : Represents b mask (leftMarked b m i 0))
    (out : L) (rest : NativeRun next p m.name start { b with marks := original } out) :
    OuterRun next p start m i { b with marks := mask } out := by
  by_cases lt : i < m.feat_n
  · have before : i.toNat < m.feat_n.toNat := lt
    have step := successor lt
    obtain ⟨restored, after, proceed⟩ := clear_inner next p start lt (ready.spans i lt) 0
      (Nat.zero_le _) mask rep
    obtain ⟨⟨k, run⟩, h, check⟩ := proceed out
      (clear_outer next p start ready (i + 1) (by omega) restored after out rest)
    refine ⟨⟨k + 1, fun f => ?_⟩, h + clearOuterCost, fun f => ?_⟩
    · rw [← Nat.add_assoc, clearCode]
      simp only [openvisit5, decide_eq_true lt]
      exact run f
    · rw [← Nat.add_assoc]
      simp only [«$block_visit_5$fuel», «$block_visit_6$fuel», decide_eq_true lt]
      exact check f
  · have eq := UInt64.toNat_inj.mp (Nat.le_antisymm le (Nat.le_of_not_lt lt))
    subst i
    rw [left_restored ready rep]
    obtain ⟨⟨k, run⟩, h, check⟩ := rest
    refine ⟨⟨k + 1, fun f => ?_⟩, h + 1, fun f => ?_⟩
    · rw [← Nat.add_assoc, clearCode]
      simp only [openvisit5, decide_eq_false lt]
      exact run f
    · rw [← Nat.add_assoc]
      simp only [«$block_visit_5$fuel», decide_eq_false lt]
      exact check f
termination_by m.feat_n.toNat - i.toNat
decreasing_by omega

theorem cleanup_ready (start : VisitStart b p m true l) (inputs : EffectInputs b p m)
    (empty : Scratch b) (effects : Effects l p m m.feat_n v) (steps : DependencySteps m 0 v w) :
    Cleanup w m b.marks := by
  obtain ⟨u, closure, result⟩ := start.stages
  rcases result with ⟨impossible, _⟩ | ⟨_, _, saved⟩
  · contradiction
  have frame := congrArg (fun x : L => { x with
    pool := u.pool, diags := u.diags, frow := u.frow, work := u.work }) closure.frame
  change u = { visitReached b p with pool := u.pool, diags := u.diags, frow := u.frow, work := u.work } at frame
  have fields := saved.frame
  rw [frame] at fields
  have len : v.marks.size = b.marks.size := by
    rw [effects.deps.1, fields]
    rfl
  rw [(dispatch_indices steps).1.fixed, effects.frame, fields]
  refine ⟨?_, ?_, len, empty.limit, empty.empty⟩
  · intro i lt
    have span := inputs.deps i lt
    refine ⟨span.extent, span.limit, ?_⟩
    intro d mem
    change d.toNat < v.marks.size
    rw [len]
    exact span.targets d mem
  · intro d on
    have hit := (effects.deps.2 d).mp on
    rw [fields] at hit
    rcases hit with set | ⟨i, lt, _, dep⟩
    · exact False.elim (Bool.noConfusion ((empty.empty d).symm.trans set))
    · exact ⟨i, lt, dep⟩

end

end

section


section

def visitCode (next : NativeCode) (f : Nat) :=
  openvisit (visitStart f) (effectsCode f) (scanCode f) (clearCode next f).1

def VisitRun (next : NativeCode) (p : UInt64) (b out : L) :=
  Both (fun f => visitCode next f b p) (fun f => «visit$fuel» f b p) ((), out)

def HeadRun (b : L) (p : UInt64) (m : Man) (changed : Bool) (v : L) :=
  Both (fun f => visitStart f b p (mul p b.nf) (mul p b.nc) m)
    (fun f => «prepare_visit$fuel» f b p (mul p b.nf) (mul p b.nc) m) (changed, v)

abbrev cacheReturnCost : Nat := 3
abbrev visitPrefixCost : Nat := 4
abbrev refreshCallDistance : Nat := 2

variable {b v l w out : L} {p : UInt64} {m : Man} {next : NativeCode}

theorem visit_cached (selected : Selected b p m) (head : HeadRun b p m false v) :
    VisitRun next p b v := by
  have manifest : man b (sw b.psel p) = m := manifest_read rfl selected
  obtain ⟨⟨k, run⟩, h, check⟩ := head
  refine ⟨⟨k, fun f => ?_⟩, h + cacheReturnCost, fun f => ?_⟩
  · have x := run f
    simp only [visitCode, openvisit, manifest, x]
    rfl
  · rw [← Nat.add_assoc]
    have x := check (f + 1)
    rw [Nat.add_right_comm] at x
    simp only [«visit$fuel», «$block_visit_0$fuel», «$block_visit_1$fuel», manifest,
      x, Bind.bind, Option.bind]
    rfl

theorem visit_changed (selected : Selected b p m) (head : HeadRun b p m true v)
    (effects : Both (fun f => effectsCode f v (mul p b.nf) (mul p b.nc) m)
      (fun f => «select_effects$fuel» f v (mul p b.nf) (mul p b.nc) m) ((), l))
    (dispatch : Both (fun f => scanCode f l m.name m)
      (fun f => «select_dependencies$fuel» f l m.name m) ((), w))
    (cleanup : Cleanup w m b.marks)
    (native : NativeRun next p m.name l.ea.size.toUInt64 { w with marks := b.marks } out) :
    VisitRun next p b out := by
  have manifest : man b (sw b.psel p) = m := manifest_read rfl selected
  obtain ⟨a, ra, ca⟩ := Both.bound head
  obtain ⟨c, rc, cc⟩ := effects.bound
  obtain ⟨d, rd, cd⟩ := dispatch.bound
  have restored : OuterRun next p l.ea.size.toUInt64 m 0 w out :=
    clear_outer next p _ cleanup 0 (Nat.zero_le _) _ (left_initial _ _) out native
  obtain ⟨e, re, ce⟩ := Both.bound restored
  let k := a + c + d + e
  refine ⟨⟨k, fun f => ?_⟩, k + visitPrefixCost, fun f => ?_⟩
  · have x := ra (f + k) (by unfold k; omega)
    have y := rc (f + k) (by unfold k; omega)
    have z := rd (f + k) (by unfold k; omega)
    simp only [visitCode, openvisit, manifest, x, y, z]
    exact re (f + k) (by unfold k; omega)
  · have x := ca (f + k + refreshCallDistance) (by unfold k; omega)
    have y := cc (f + k) (by unfold k; omega)
    have z := cd (f + k) (by unfold k; omega)
    rw [← Nat.add_assoc]
    simp only [«visit$fuel», «$block_visit_0$fuel», «$block_visit_2$fuel», «$block_visit_3$fuel»,
      manifest, x, y, z, Bind.bind, Option.bind]
    exact ce (f + k) (by unfold k; omega)

end

end

section


section

structure VisitInputs (b : L) (p : UInt64) (m : Man) : Prop where
  features : ExpansionInputs b p m
  rows : RefreshInputs b p m
  reach : b.reach.size = b.np.toNat
  selected : Selected b p m
  names : ∀ i, i < m.feat_n → featureId b (featureAt b m i).name
  inputs : EffectInputs b p m
  empty : Scratch b
  ready : DependenciesReady b m

structure VisitDispatch (b : L) (p : UInt64) (m : Man) (v l w : L) : Prop where
  effects : Effects v p m m.feat_n l
  row : ∀ j, j < b.nc → (rowBit w.rrow b.nc p j = true ↔ featureRequirements b p m (sw b.clist j))
  enabled : ∀ d, dependencyEnabled l d ↔ namedDependency b p m d
  steps : DependencySteps m 0 l w
  indices : w.ea.toList = l.ea.toList ++ liveIndices l m 0
  queue : QueueExtension l w (wakeFrom l m 0)

theorem visit_prefix {b : L} {p : UInt64} {m : Man} (ok : VisitInputs b p m) :
    (∃ v, VisitStart b p m false v ∧ ∀ next, VisitRun next p b v) ∨
    (∃ v l w, VisitStart b p m true v ∧ VisitDispatch b p m v l w ∧
      ∀ next out, NativeRun next p m.name l.ea.size.toUInt64 { w with marks := b.marks } out →
        VisitRun next p b out) := by
  obtain ⟨changed, v, start, head, rest⟩ := visit_dependencies ok.features ok.rows ok.reach
    ok.selected ok.names ok.inputs ok.empty ok.ready
  have manifest : man b (sw b.psel p) = m := manifest_read rfl ok.selected
  rw [manifest] at head rest
  cases changed with
  | false => exact .inl ⟨v, start, fun _ => visit_cached ok.selected head⟩
  | true =>
    obtain ⟨l, w, effects, row, enabled, steps, indices, queue, ran, sent⟩ := rest rfl
    have ready := cleanup_ready start ok.inputs ok.empty effects steps
    exact .inr ⟨v, l, w, start, ⟨effects, row, enabled, steps, indices, queue⟩,
      fun _ _ native => visit_changed ok.selected head ran sent ready native⟩

end

end

section


section

structure NodeSpace (l : L) : Prop where
  flags : l.hasn.size = l.np.toNat
  layout : l.nfirst.size = l.np.toNat * nodeStride.toNat
  fits : l.np.toNat * nodeStride.toNat < UInt64.size

theorem initialized_nodes {l : L} (space : rowSpace l) : NodeSpace (initialized l l.np) := by
  refine ⟨Array.size_replicate, ?_, space.2.2⟩
  change (Array.replicate (l.np * nodeStride).toNat (0 : UInt64)).size = _
  rw [Array.size_replicate, UInt64.toNat_mul]
  exact Nat.mod_eq_of_lt space.2.2

def spanCell (p j : UInt64) := add (mul p nodeStride) j

theorem first_cell (p : UInt64) : spanCell p 0 = mul p nodeStride := by
  change mul p nodeStride + 0 = _
  exact UInt64.add_zero _

theorem write_cell {l : L} (space : NodeSpace l) {s : Words} (size : s.size = l.nfirst.size)
    {p q i j : UInt64} (lp : p < l.np) (lq : q < l.np) (li : i < nodeStride) (lj : j < nodeStride)
    (x : UInt64) :
    sw (setw s (spanCell p i) x).2 (spanCell q j) =
      if p = q ∧ i = j then x else sw s (spanCell q j) := by
  have inside : (spanCell p i).toNat < s.size := by
    rw [size, space.layout, spanCell, (cell_exact space.fits lp li).1]
    exact (cell_exact space.fits lp li).2
  rw [setw_read _ _ _ _ inside]
  have unique : spanCell p i = spanCell q j ↔ p = q ∧ i = j := by
    exact ⟨cell_unique space.fits lp lq li lj, fun ⟨same, col⟩ => by rw [same, col]⟩
  simp only [unique]

structure NodeSpans where
  edgeAt : UInt64
  edges : UInt64
  systemAt : UInt64
  systems : UInt64

def NodeSpans.value (s : NodeSpans) (j : UInt64) :=
  if spanNativeCount = j then s.systems else
  if spanNativeAt = j then s.systemAt else
  if 1 = j then s.edges else s.edgeAt

def saveSpans (l : L) (p : UInt64) (s : NodeSpans) :=
  let first := (setw l.nfirst (spanCell p 0) s.edgeAt).2
  let second := (setw first (spanCell p 1) s.edges).2
  let third := (setw second (spanCell p spanNativeAt) s.systemAt).2
  let fourth := (setw third (spanCell p spanNativeCount) s.systems).2
  { l with hasn := (setb l.hasn p true).2, nfirst := fourth }

theorem saved_nodes {l : L} (space : NodeSpace l) {p : UInt64} (lp : p < l.np) (s : NodeSpans) :
    NodeSpace (saveSpans l p s) ∧
    ∀ q, q < l.np →
      sbool (saveSpans l p s).hasn q = (if p = q then true else sbool l.hasn q) ∧
      ∀ j, j < nodeStride →
        sw (saveSpans l p s).nfirst (spanCell q j) =
          if p = q then s.value j else sw l.nfirst (spanCell q j) := by
  refine ⟨⟨(set_size _ _ _).trans space.flags, ?_, space.fits⟩, fun q lq => ⟨?_, ?_⟩⟩
  · simp only [saveSpans, setw_size, space.layout]
  · exact set_read _ _ _ _ (by rw [space.flags]; exact lp)
  · intro j lj
    simp only [saveSpans]
    rw [write_cell space (by simp only [setw_size]) lp lq (by decide) lj,
      write_cell space (by simp only [setw_size]) lp lq (by decide) lj,
      write_cell space (by simp only [setw_size]) lp lq (by decide) lj,
      write_cell space rfl lp lq (by decide) lj]
    by_cases eq : p = q
    · have last : j = 0 ∨ j = 1 ∨ j = spanNativeAt ∨ j = spanNativeCount := by
        change j.toNat < 4 at lj
        have two : spanNativeAt.toNat = 2 := rfl
        have three : spanNativeCount.toNat = 3 := rfl
        simp only [← UInt64.toNat_inj, UInt64.toNat_zero, UInt64.toNat_one, two, three]
        omega
      rcases last with rfl | rfl | rfl | rfl <;> simp [eq, NodeSpans.value, spanNativeAt, spanNativeCount]
    · simp [eq]

theorem visit_save (l : L) (p : UInt64) (s : NodeSpans) :
    Both (fun _ => openvisit32 s.edges s.systemAt s.systems s.edgeAt l p)
      (fun f => «$block_visit_32$fuel» f s.edges s.systemAt s.systems s.edgeAt l p)
      ((), saveSpans l p s) := by
  refine ⟨⟨0, fun _ => ?_⟩, 1, fun _ => ?_⟩ <;> simp only [saveSpans, first_cell] <;> rfl

end

end

section


section

abbrev DistinctCode :=
  Nat → UInt64 → UInt64 → UInt64 → UInt64 → UInt64 → UInt64 → UInt64 → UInt64 → L → UInt64 → Unit × L

def sortNative (o : OtherOrders) (next : DistinctCode) (f : Nat) := openvisit15 (runSort o f) (next f)

def nativeIndexLoop (o : OtherOrders) (next : DistinctCode) :
    Nat → UInt64 → UInt64 → UInt64 → UInt64 → UInt64 → L → UInt64 → Unit × L
  | 0 => fun _ _ _ _ _ _ _ => default
  | f + 1 => openvisit13 (nativeIndexLoop o next f) (sortNative o next f)

def nativeCode (o : OtherOrders) (next : DistinctCode) (f : Nat) := openvisit7 (nativeIndexLoop o next f)

def DistinctRun (next : DistinctCode) (p name start edges : UInt64) (l out : L) :=
  Both (fun f => next f 0 l.idx.size.toUInt64 edges l.eb.size.toUInt64 0 Vesper.none name start l p)
    (fun f => «$block_visit_17$fuel» f 0 l.idx.size.toUInt64 edges l.eb.size.toUInt64 0 Vesper.none
      name start l p) ((), out)

def NativeIndexRun (o : OtherOrders) (next : DistinctCode) (p name start edges i n : UInt64)
    (l out : L) :=
  Both (fun f => nativeIndexLoop o next f i n edges name start l p)
    (fun f => «$block_visit_13$fuel» f i n edges name start l p) ((), out)

structure NativeSorted (l v : L) : Prop where
  frame : scratchView v = scratchView l
  indices : v.idx.toList.Perm (positions 0 l.se.size.toUInt64)
  size : v.idx.size = l.se.size
  order : v.idx.toList.Pairwise (fun i j => nativeLe (sedge l.se i) (sedge l.se j))

variable {l : L}

abbrev nativeBuildCost : Nat := 3
abbrev nativeCallCost : Nat := 2

theorem build_native_indices (o : OtherOrders) (p name start edges : UInt64)
    (i n : UInt64) (l : L) (le : i.toNat ≤ n.toNat)
    (len : n.toNat = l.se.size) (built : l.idx.toList = positions 0 i) (fit : indexFits l.se.size) :
    ∃ v, NativeSorted l v ∧ ∀ next out, DistinctRun next p name start edges v out →
      NativeIndexRun o next p name start edges i n l out := by
  by_cases lt : i < n
  · have before : i.toNat < n.toNat := lt
    have step := successor lt
    let more := { l with idx := l.idx.push i }
    have pushed : more.idx.toList = positions 0 (i + 1) := by
      simp [more, built, positions, step, List.range'_1_concat]
    obtain ⟨v, result, run⟩ := build_native_indices o p name start edges (i + 1) n more
      (by omega) len pushed fit
    refine ⟨v, ⟨result.frame, result.indices, result.size, result.order⟩, fun next out rest => ?_⟩
    obtain ⟨⟨a, ra⟩, b, cb⟩ := run next out rest
    refine ⟨⟨a + 1, fun f => ?_⟩, b + nativeBuildCost, fun f => ?_⟩
    · rw [← Nat.add_assoc, nativeIndexLoop]
      simp only [openvisit13, decide_eq_true lt]
      exact ra f
    · rw [← Nat.add_assoc]
      simp only [«$block_visit_13$fuel», «$block_visit_14$fuel», «$block_visit_16$fuel»,
        decide_eq_true lt]
      exact cb f
  · have stop := UInt64.toNat_inj.mp (Nat.le_antisymm le (Nat.le_of_not_lt lt))
    subst i
    have size : l.idx.size = l.se.size := by
      simpa [positions, len] using congrArg List.length built
    obtain ⟨v, ⟨⟨frame, perm⟩, sorted⟩, run⟩ := sort_lane .native o l (by rwa [size])
    have count : l.se.size.toUInt64 = n := by rw [← len]; simp
    refine ⟨v, ⟨frame, by rwa [count, ← built], ?_, sorted⟩, fun next out rest => ?_⟩
    · simpa [size] using perm.length_eq
    obtain ⟨a, ra, ca⟩ := run.bound
    obtain ⟨b, rb, cb⟩ := Both.bound rest
    let k := a + b
    refine ⟨⟨k + 1, fun f => ?_⟩, k + nativeCallCost, fun f => ?_⟩
    · have x := ra (f + k) (by unfold k; omega)
      rw [← Nat.add_assoc, nativeIndexLoop]
      simp only [SortLane.kind, nativeEdgesKind] at x
      simp only [openvisit13, sortNative, openvisit15, decide_eq_false lt, x]
      exact rb (f + k) (by unfold k; omega)
    · have x := ca (f + k) (by unfold k; omega)
      rw [← Nat.add_assoc]
      simp only [SortLane.kind, nativeEdgesKind] at x
      simp only [«$block_visit_13$fuel», «$block_visit_15$fuel», decide_eq_false lt,
        x, Bind.bind, Option.bind]
      exact cb (f + k) (by unfold k; omega)
termination_by n.toNat - i.toNat
decreasing_by omega

end

end

section


section

def nativeList (l : L) := l.idx.toList.map (sedge l.se)

theorem sedge_read (s : Array SEdge) (i : UInt64) (lt : i.toNat < s.size) :
    sedge s i = s[i.toNat] := by
  simp [sedge, Array.getElem?_eq_getElem lt]

theorem native_positions (s : Array SEdge) (len : s.size < UInt64.size) :
    (positions 0 s.size.toUInt64).map (sedge s) = s.toList := by
  have bound : s.size.toUInt64.toNat = s.size := Nat.mod_eq_of_lt len
  apply List.ext_getElem (by simp [positions, bound])
  intro j _ h
  rw [Array.length_toList] at h
  have exactJ : j.toUInt64.toNat = j := Nat.mod_eq_of_lt (Nat.lt_trans h len)
  simp only [positions, List.getElem_map, List.getElem_range', Nat.one_mul, UInt64.toNat_zero, Nat.zero_add]
  rw [sedge_read _ _ (by rwa [exactJ])]
  simp only [exactJ, Array.getElem_toList]

theorem native_contents {l v : L} (ordered : NativeSorted l v) (len : l.se.size < UInt64.size) :
    (nativeList v).Perm l.se.toList ∧ (nativeList v).Pairwise nativeLe := by
  have same := congrArg L.se ordered.frame
  change v.se = l.se at same
  rw [nativeList, same]
  refine ⟨?_, List.pairwise_map.mpr ordered.order⟩
  have perm := ordered.indices.map (sedge l.se)
  rw [native_positions l.se len] at perm
  exact perm

theorem visit_native_order (o : OtherOrders) (l : L) (p name start : UInt64)
    (fit : indexFits l.se.size) :
    ∃ v, NativeSorted l v ∧ (nativeList v).Perm l.se.toList ∧ (nativeList v).Pairwise nativeLe ∧
      ∀ next out, DistinctRun next p name start (l.ea.size.toUInt64 - start) v out →
        NativeRun (nativeCode o next) p name start l out := by
  have limit : l.se.size < UInt64.size := by
    unfold indexFits wordBytes at fit
    have : 0 < UInt64.size := by decide
    omega
  have len : l.se.size.toUInt64.toNat = l.se.size := Nat.mod_eq_of_lt limit
  obtain ⟨v, result, run⟩ := build_native_indices o p name start (l.ea.size.toUInt64 - start)
    0 l.se.size.toUInt64 { l with idx := #[] } (Nat.zero_le _) len (by simp [positions]) fit
  have ordered : NativeSorted l v := ⟨result.frame, result.indices, result.size, result.order⟩
  obtain ⟨perm, pair⟩ := native_contents ordered limit
  refine ⟨v, ordered, perm, pair, fun next out rest => ?_⟩
  obtain ⟨⟨k, exec⟩, j, check⟩ := run next out rest
  refine ⟨⟨k, fun f => exec f⟩, j + 1, fun f => ?_⟩
  rw [← Nat.add_assoc]
  exact check f

end

end

section


section

def nativeKey (e : SEdge) := (e.name, e.text)

def repeatsNative (prior : Option SEdge) (e : SEdge) : Bool :=
  match prior with
  | .none => false
  | .some prev => prev.name == e.name && prev.text == e.text

def distinctNative (prior : Option SEdge) : List SEdge → List SEdge
  | [] => []
  | e :: es =>
    if repeatsNative prior e then distinctNative prior es
    else e :: distinctNative (some e) es

theorem native_sublist (prior : Option SEdge) (es : List SEdge) :
    (distinctNative prior es).Sublist es := by
  induction es generalizing prior with
  | nil => exact .slnil
  | cons x xs ih =>
    rw [distinctNative]
    split
    · exact .cons x (ih _)
    · exact .cons_cons x (ih _)

theorem native_keys (prior : Option SEdge) (es : List SEdge) (key : UInt64 × UInt64) :
    (prior.map nativeKey = some key ∨ key ∈ (distinctNative prior es).map nativeKey) ↔
      prior.map nativeKey = some key ∨ key ∈ es.map nativeKey := by
  induction es generalizing prior with
  | nil => rfl
  | cons x xs ih =>
    rw [distinctNative, List.map_cons, List.mem_cons]
    split
    · rename_i dup
      rw [ih]
      have same : prior.map nativeKey = some (nativeKey x) := by
        cases prior with
        | none => contradiction
        | some prev =>
          simp [repeatsNative] at dup
          simp [nativeKey, dup.1, dup.2]
      rw [same]
      simp [eq_comm]
    · have tail := ih (some x)
      simp only [Option.map_some, Option.some.injEq] at tail
      rw [List.map_cons, List.mem_cons, eq_comm (a := key), tail]

end

end

section


section

theorem passed_native_key {x y z : SEdge} (xy : nativeLe x y) (neq : nativeKey x ≠ nativeKey y)
    (yz : nativeLe y z) : nativeKey x ≠ nativeKey z := by
  simp only [nativeLe, nativeKey, ne_eq, Prod.mk.injEq, ← UInt64.toNat_inj] at *
  omega

theorem native_unique (prior : Option SEdge) (es : List SEdge) (sorted : es.Pairwise nativeLe)
    (lower : ∀ x, prior = some x → ∀ y, y ∈ es → nativeLe x y) :
    ((distinctNative prior es).map nativeKey).Nodup ∧
    ∀ x, prior = some x → nativeKey x ∉ (distinctNative prior es).map nativeKey := by
  induction es generalizing prior with
  | nil => simp [distinctNative]
  | cons y ys ih =>
    obtain ⟨first, tail⟩ := List.pairwise_cons.mp sorted
    rw [distinctNative]
    split
    · exact ih prior tail (fun x eq z hz => lower x eq z (List.mem_cons_of_mem _ hz))
    · rename_i fresh
      have next := ih (some y) tail (by
        intro x eq
        cases eq
        exact first)
      rw [List.map_cons, List.nodup_cons]
      refine ⟨⟨next.2 y rfl, next.1⟩, fun x eq => ?_⟩
      subst prior
      have ne : nativeKey x ≠ nativeKey y := by
        simpa [repeatsNative, nativeKey] using fresh
      intro hit
      rcases List.mem_cons.mp hit with bad | member
      · exact ne bad
      obtain ⟨z, retained, same⟩ := List.mem_map.mp member
      have after := first z ((native_sublist _ _).subset retained)
      exact passed_native_key (lower _ rfl _ (List.mem_cons_self ..)) ne after same.symm

end

end

section


section

abbrev NativeCheckCode :=
  Nat → UInt64 → UInt64 → UInt64 → UInt64 → UInt64 → UInt64 → UInt64 → L → UInt64 → Unit × L

def distinctLoop (next : NativeCheckCode) : DistinctCode
  | 0 => fun _ _ _ _ _ _ _ _ _ _ => default
  | f + 1 => openvisit17 (distinctLoop next f) (next f)

def NativeCheckRun (next : NativeCheckCode) (p name start edges base count : UInt64) (l out : L) :=
  Both (fun f => next f 0 count edges base count name start l p)
    (fun f => «$block_visit_30$fuel» f 0 count edges base count name start l p) ((), out)

def DistinctLoopRun (next : NativeCheckCode) (p name start edges base i n count last : UInt64) (l out : L) :=
  Both (fun f => distinctLoop next f i n edges base count last name start l p)
    (fun f => «$block_visit_17$fuel» f i n edges base count last name start l p) ((), out)

def previousEdge (l : L) (last : UInt64) : Option SEdge :=
  if last = Vesper.none then .none else some (sedge l.se last)

def indexedEdge (l : L) (i : UInt64) := sedge l.se (sw l.idx i)

def appendNative (l : L) (e : SEdge) :=
  { l with eb := ((l.eb.push e.name).push e.text).push e.req }

def nativeWords (es : List SEdge) :=
  es.flatMap (fun e => [e.name, e.text, e.req])

abbrev distinctLastCost : Nat := 9
abbrev distinctFirstCost : Nat := 7
abbrev distinctStopCost : Nat := 2

variable {next : NativeCheckCode} {p name start edges base i n count last : UInt64} {l out : L}

theorem distinct_skip (lt : i < n) (dup : repeatsNative (previousEdge l last) (indexedEdge l i) = true)
    (rest : DistinctLoopRun next p name start edges base (i + 1) n count last l out) :
    DistinctLoopRun next p name start edges base i n count last l out := by
  have existsLast : last ≠ Vesper.none := by
    intro missing
    simp [previousEdge, missing, repeatsNative] at dup
  simp [previousEdge, existsLast, repeatsNative, indexedEdge] at dup
  have present : (last != Vesper.none) = true := by simp [existsLast]
  obtain ⟨⟨k, run⟩, j, check⟩ := rest
  refine ⟨⟨k + 1, fun f => ?_⟩, j + distinctLastCost, fun f => ?_⟩
  · rw [← Nat.add_assoc, distinctLoop]
    simp only [openvisit17, decide_eq_true lt, present, dup.1, dup.2, beq_self_eq_true]
    exact run f
  · rw [← Nat.add_assoc]
    simp only [«$block_visit_17$fuel», «$block_visit_18$fuel», «$block_visit_20$fuel»,
      «$block_visit_23$fuel», «$block_visit_25$fuel», «$block_visit_22$fuel», «$block_visit_27$fuel»,
      «$block_visit_28$fuel», «$block_visit_29$fuel», decide_eq_true lt, present, dup.1, dup.2, beq_self_eq_true]
    exact check f

theorem distinct_take (lt : i < n) (fresh : ¬repeatsNative (previousEdge l last) (indexedEdge l i) = true)
    (rest : DistinctLoopRun next p name start edges base (i + 1) n (inc count) (sw l.idx i)
      (appendNative l (indexedEdge l i)) out) :
    DistinctLoopRun next p name start edges base i n count last l out := by
  obtain ⟨⟨k, run⟩, j, check⟩ := rest
  by_cases missing : last = Vesper.none
  · subst last
    refine ⟨⟨k + 1, fun f => ?_⟩, j + distinctFirstCost, fun f => ?_⟩
    · rw [← Nat.add_assoc, distinctLoop]
      simp only [openvisit17, decide_eq_true lt]
      exact run f
    · rw [← Nat.add_assoc]
      simp only [«$block_visit_17$fuel», «$block_visit_18$fuel», «$block_visit_21$fuel»,
        «$block_visit_22$fuel», «$block_visit_26$fuel», «$block_visit_28$fuel», «$block_visit_29$fuel»,
        decide_eq_true lt]
      exact check f
  have present : (last != Vesper.none) = true := by simp [missing]
  simp [previousEdge, missing, repeatsNative, indexedEdge] at fresh
  by_cases same : (sedge l.se last).name = (sedge l.se (sw l.idx i)).name
  · have diff : ((sedge l.se last).text == (sedge l.se (sw l.idx i)).text) = false := by
      simp [fresh same]
    refine ⟨⟨k + 1, fun f => ?_⟩, j + distinctLastCost, fun f => ?_⟩
    · rw [← Nat.add_assoc, distinctLoop]
      simp only [openvisit17, decide_eq_true lt, present, same, beq_self_eq_true, diff]
      exact run f
    · rw [← Nat.add_assoc]
      simp only [«$block_visit_17$fuel», «$block_visit_18$fuel», «$block_visit_20$fuel»,
        «$block_visit_23$fuel», «$block_visit_25$fuel», «$block_visit_22$fuel», «$block_visit_26$fuel»,
        «$block_visit_28$fuel», «$block_visit_29$fuel», decide_eq_true lt, present, same, beq_self_eq_true, diff]
      exact check f
  · have diff : ((sedge l.se last).name == (sedge l.se (sw l.idx i)).name) = false := by simp [same]
    refine ⟨⟨k + 1, fun f => ?_⟩, j + distinctLastCost, fun f => ?_⟩
    · rw [← Nat.add_assoc, distinctLoop]
      simp only [openvisit17, decide_eq_true lt, present, diff]
      exact run f
    · rw [← Nat.add_assoc]
      simp only [«$block_visit_17$fuel», «$block_visit_18$fuel», «$block_visit_20$fuel»,
        «$block_visit_24$fuel», «$block_visit_25$fuel», «$block_visit_22$fuel», «$block_visit_26$fuel»,
        «$block_visit_28$fuel», «$block_visit_29$fuel», decide_eq_true lt, present, diff]
      exact check f

end

end

section


section

def remainingNative (l : L) (i : UInt64) := (l.idx.toList.drop i.toNat).map (sedge l.se)
def selectedNative (l : L) (i last : UInt64) := distinctNative (previousEdge l last) (remainingNative l i)

def NativeIndices (l : L) (n : UInt64) :=
  n.toNat = l.idx.size ∧ ∀ i, i < n → sw l.idx i ≠ Vesper.none

theorem valid_native_indices {l v : L} (ordered : NativeSorted l v) (limit : l.se.size < UInt64.size) :
    NativeIndices v v.idx.size.toUInt64 := by
  have len : v.idx.size < UInt64.size := by rwa [ordered.size]
  have exactLen : v.idx.size.toUInt64.toNat = v.idx.size := Nat.mod_eq_of_lt len
  refine ⟨exactLen, fun i lt => ?_⟩
  have inside : i.toNat < v.idx.size := by rw [← exactLen]; exact lt
  have member : sw v.idx i ∈ v.idx.toList := by
    rw [word_read, Array.getElem?_eq_getElem inside]
    exact List.getElem_mem (l := v.idx.toList) (n := i.toNat) (by simp [inside])
  have hit := ordered.indices.mem_iff.mp member
  simp [positions, show l.se.size.toUInt64.toNat = l.se.size from Nat.mod_eq_of_lt limit] at hit
  obtain ⟨j, inBounds, eq⟩ := hit
  intro absent
  have top : Vesper.none.toNat + 1 = UInt64.size := rfl
  have bound : j.toUInt64.toNat = j := Nat.mod_eq_of_lt (Nat.lt_trans inBounds limit)
  change j.toUInt64 = sw v.idx i at eq
  rw [eq, absent] at bound
  omega

theorem remaining_native_step {l : L} {i n : UInt64} (valid : NativeIndices l n) (lt : i < n) :
    remainingNative l i = indexedEdge l i :: remainingNative l (i + 1) := by
  have fit : i.toNat < l.idx.size := by rw [← valid.1]; exact lt
  rw [remainingNative, remainingNative, successor lt,
    List.drop_eq_getElem_cons (by simp [fit]), List.map_cons, indexedEdge, word_read,
    Array.getElem?_eq_getElem fit]
  rfl

theorem selected_take {l : L} {i n last : UInt64} (valid : NativeIndices l n) (lt : i < n)
    (fresh : ¬repeatsNative (previousEdge l last) (indexedEdge l i) = true) :
    selectedNative l i last = indexedEdge l i ::
      selectedNative (appendNative l (indexedEdge l i)) (i + 1) (sw l.idx i) := by
  rw [selectedNative, remaining_native_step valid lt, distinctNative, ite_eq_right fresh, selectedNative,
    previousEdge, ite_eq_right (valid.2 i lt)]
  rfl

theorem selected_skip {l : L} {i n last : UInt64} (valid : NativeIndices l n) (lt : i < n)
    (dup : repeatsNative (previousEdge l last) (indexedEdge l i) = true) :
    selectedNative l i last = selectedNative l (i + 1) last := by
  rw [selectedNative, remaining_native_step valid lt, distinctNative, ite_eq_left dup]
  rfl

end

end

section


section

structure NativeAppend (l : L) (count : UInt64) (selected : List SEdge) (v : L) (total : UInt64) : Prop where
  frame : v = { l with eb := v.eb }
  words : v.eb.toList = l.eb.toList ++ nativeWords selected
  size : total.toNat = count.toNat + selected.length

theorem distinct_loop (p name start edges base i n count last : UInt64) (l : L)
    (valid : NativeIndices l n) (le : i.toNat ≤ n.toNat) (kept : count.toNat ≤ i.toNat) :
    ∃ v total, NativeAppend l count (selectedNative l i last) v total ∧
      ∀ next out, NativeCheckRun next p name start edges base total v out →
        DistinctLoopRun next p name start edges base i n count last l out := by
  by_cases lt : i < n
  · have before : i.toNat < n.toNat := lt
    have step := successor lt
    by_cases dup : repeatsNative (previousEdge l last) (indexedEdge l i) = true
    · obtain ⟨v, total, app, run⟩ := distinct_loop p name start edges base (i + 1) n count last l
        valid (by omega) (by omega)
      rw [selected_skip valid lt dup]
      exact ⟨v, total, app, fun next out rest => distinct_skip lt dup (run next out rest)⟩
    · have incCount : (inc count).toNat = count.toNat + 1 :=
        successor (show count < n from Nat.lt_of_le_of_lt kept before)
      obtain ⟨v, total, app, run⟩ := distinct_loop p name start edges base (i + 1) n (inc count)
        (sw l.idx i) (appendNative l (indexedEdge l i)) valid (by omega) (by omega)
      rw [selected_take valid lt dup]
      refine ⟨v, total, ⟨app.frame, ?_, ?_⟩, fun next out rest => distinct_take lt dup (run next out rest)⟩
      · rw [app.words]
        simp [appendNative, nativeWords]
      · rw [app.size, incCount, List.length_cons]
        omega
  · have stop := UInt64.toNat_inj.mp (Nat.le_antisymm le (Nat.le_of_not_lt lt))
    subst i
    have empty : selectedNative l n last = [] := by
      rw [selectedNative, remainingNative, valid.1, List.drop_eq_nil_of_le (by simp)]
      rfl
    rw [empty]
    refine ⟨l, count, ⟨rfl, by simp [nativeWords], rfl⟩, fun next out rest => ?_⟩
    obtain ⟨⟨k, run⟩, j, check⟩ := rest
    refine ⟨⟨k + 1, fun f => ?_⟩, j + distinctStopCost, fun f => ?_⟩
    · rw [← Nat.add_assoc, distinctLoop]
      simp only [openvisit17, decide_eq_false lt]
      exact run f
    · rw [← Nat.add_assoc]
      simp only [«$block_visit_17$fuel», «$block_visit_19$fuel», decide_eq_false lt]
      exact check f
termination_by n.toNat - i.toNat
decreasing_by all_goals omega

end

end

section


section

structure NativeEdges (l : L) (es : List SEdge) : Prop where
  input : ∀ e, e ∈ es → e ∈ l.se.toList
  keys : ∀ key, key ∈ es.map nativeKey ↔ key ∈ l.se.toList.map nativeKey
  unique : (es.map nativeKey).Nodup
  sorted : es.Pairwise nativeLe

theorem selected_native {l v : L} (perm : (nativeList v).Perm l.se.toList)
    (sorted : (nativeList v).Pairwise nativeLe) :
    NativeEdges l (selectedNative v 0 Vesper.none) := by
  have eq : selectedNative v 0 Vesper.none = distinctNative .none (nativeList v) := by
    simp [selectedNative, remainingNative, previousEdge, nativeList]
  rw [eq]
  have sub := native_sublist .none (nativeList v)
  refine ⟨fun e mem => perm.mem_iff.mp (sub.subset mem), fun key => ?_,
    (native_unique .none _ sorted (by simp)).1, sorted.sublist sub⟩
  rw [← (perm.map nativeKey).mem_iff]
  simpa using native_keys .none (nativeList v) key

theorem visit_native_edges (o : OtherOrders) (l : L) (p name start : UInt64)
    (allocated : allocatedIndices l.se.size) :
    ∃ v es w total, NativeSorted l v ∧ NativeEdges l es ∧ NativeAppend v 0 es w total ∧
      ∀ next out, NativeCheckRun next p name start (l.ea.size.toUInt64 - start)
        v.eb.size.toUInt64 total w out →
        NativeRun (nativeCode o (distinctLoop next)) p name start l out := by
  have fit := allocated_index_fits _ allocated
  have limit : l.se.size < UInt64.size := by
    unfold indexFits wordBytes at fit
    have : 0 < UInt64.size := by decide
    omega
  obtain ⟨v, ordered, perm, sorted, run⟩ := visit_native_order o l p name start fit
  obtain ⟨w, total, app, proceed⟩ := distinct_loop p name start (l.ea.size.toUInt64 - start)
    v.eb.size.toUInt64 0 v.idx.size.toUInt64 0 Vesper.none v
    (valid_native_indices ordered limit) (Nat.zero_le _) (Nat.zero_le _)
  exact ⟨v, _, w, total, ordered, selected_native perm sorted, app,
    fun next out rest => run (distinctLoop next) out (proceed next out rest)⟩

end

end

section


section

def systemEdgeAt (l : L) (base i : UInt64) : SEdge :=
  let index := add base (mul i nativeStride)
  ⟨sw l.eb index, sw l.eb (inc index), sw l.eb (add index nativeReq)⟩

structure PackedNative (l : L) (base i count : UInt64) (es : List SEdge) : Prop where
  remaining : i.toNat + es.length = count.toNat
  words : ∃ prefixWords : List UInt64, prefixWords.length = base.toNat + i.toNat * nativeStride.toNat ∧
    l.eb.toList = prefixWords ++ nativeWords es
  room : l.eb.size < UInt64.size

variable {l v : L} {base i count : UInt64} {e : SEdge} {es : List SEdge}

theorem native_words_len (xs : List SEdge) :
    (nativeWords xs).length = xs.length * nativeStride.toNat := by
  induction xs with
  | nil => rfl
  | cons e es ih =>
    have width : nativeStride.toNat = 3 := rfl
    simp only [nativeWords, List.flatMap_cons, List.length_append, List.length_cons,
      List.length_nil, width] at *
    omega

theorem packed_native_start (app : NativeAppend l 0 es v count)
    (space : l.eb.size + es.length * nativeStride.toNat < UInt64.size) :
    PackedNative v l.eb.size.toUInt64 0 count es := by
  unfold UInt64.size at space
  have bound : l.eb.size.toUInt64.toNat = l.eb.size := Nat.mod_eq_of_lt (by omega)
  have size := congrArg List.length app.words
  simp only [Array.length_toList, List.length_append, native_words_len] at size
  refine ⟨app.size.symm, ⟨l.eb.toList, ?_, app.words⟩, by rw [size]; exact space⟩
  simp [bound]

theorem packed_native_next (packed : PackedNative l base i count (e :: es)) (same : v.eb = l.eb) :
    PackedNative v base (i + 1) count es := by
  obtain ⟨left, ⟨words, len, eq⟩, fit⟩ := packed
  rw [List.length_cons] at left
  have lt : i.toNat < count.toNat := by omega
  have step := successor (show i < count from lt)
  refine ⟨by omega, ⟨words ++ [e.name, e.text, e.req], ?_, ?_⟩, by rwa [same]⟩
  · have width : nativeStride.toNat = 3 := rfl
    simp [len, step, width]
    omega
  · rw [same, eq]
    simp [nativeWords]

theorem packed_native_read (packed : PackedNative l base i count (e :: es)) :
    systemEdgeAt l base i = e := by
  obtain ⟨_, ⟨words, len, eq⟩, fit⟩ := packed
  unfold UInt64.size at fit
  have size := congrArg List.length eq
  have width : nativeStride.toNat = 3 := rfl
  simp only [Array.length_toList, List.length_append, native_words_len, List.length_cons, width] at size
  have product : (mul i nativeStride).toNat = i.toNat * nativeStride.toNat := by
    change (i * nativeStride).toNat = _
    rw [UInt64.toNat_mul]
    exact Nat.mod_eq_of_lt (by omega)
  let atWord := add base (mul i nativeStride)
  have pos : atWord.toNat = words.length := by
    change (base + mul i nativeStride).toNat = _
    rw [UInt64.toNat_add, product, len]
    exact Nat.mod_eq_of_lt (by omega)
  have second : (inc atWord).toNat = words.length + 1 := by
    change (atWord + 1).toNat = _
    rw [UInt64.toNat_add, pos, UInt64.toNat_one]
    exact Nat.mod_eq_of_lt (by omega)
  have third : (add atWord nativeReq).toNat = words.length + 2 := by
    change (atWord + nativeReq).toNat = _
    rw [UInt64.toNat_add, pos, show nativeReq.toNat = 2 from rfl]
    exact Nat.mod_eq_of_lt (by omega)
  have read (x : UInt64) : sw l.eb x = l.eb.toList[x.toNat]?.getD 0 := by
    rw [word_read, Array.getElem?_toList]
  change SEdge.mk (sw l.eb atWord) (sw l.eb (inc atWord)) (sw l.eb (add atWord nativeReq)) = e
  rw [read, read, read, pos, second, third, eq]
  simp [nativeWords]

end

end

section


section

abbrev missingSystem : UInt64 := 11
abbrev missingSystemText := "active feature requires a native package selection"
abbrev nativeVersionPrefix := "native version "

def systemVersion (l : L) (e : SEdge) := sw l.sysof e.name
def systemAccepts (l : L) (e : SEdge) :=
  satisfiesFrom l (req l e.req) (ver l (systemVersion l e)) 0

def absentSystem (l : L) (name : UInt64) (e : SEdge) (pool : Array UInt8) :=
  let report := diagnostic missingSystem name (soff l e.name) (slen l e.name) (mark l)
    (since { l with pool } (mark l))
  { l with pool, diags := l.diags.push report }

theorem missing_system_report (l : L) (name : UInt64) (e : SEdge) :
    ∃ pool : Array UInt8, pool.toList = l.pool.toList ++ missingSystemText.toUTF8.data.toList ∧
      Both (fun f => emitIdentity f l missingSystem name e.name missingSystemText)
        (fun f => «emit_id$fuel» f l missingSystem name e.name missingSystemText)
        ((), absentSystem l name e pool) := by
  obtain ⟨pool, _, both⟩ := write_text l missingSystemText
  have bytes := append_literal_bytes l missingSystemText pool both (by decide)
  obtain ⟨⟨k, run⟩, j, check⟩ := both
  refine ⟨pool, bytes, ⟨k, fun f => ?_⟩, j + 1, fun f => ?_⟩
  · simp only [emitIdentity, openidentity, run]
    rfl
  · rw [← Nat.add_assoc]
    simp only [«emit_id$fuel», Bind.bind, Option.bind, check]
    rfl

inductive SystemCheck (l : L) (name : UInt64) (e : SEdge) : L → Prop where
  | absent (missing : systemVersion l e = Vesper.none) (pool : Array UInt8)
      (bytes : pool.toList = l.pool.toList ++ missingSystemText.toUTF8.data.toList) :
      SystemCheck l name e (absentSystem l name e pool)
  | accepted (present : systemVersion l e ≠ Vesper.none) (ok : systemAccepts l e) :
      SystemCheck l name e l
  | mismatch (present : systemVersion l e ≠ Vesper.none) (bad : ¬ systemAccepts l e)
      (pool : Array UInt8)
      (bytes : MismatchInput l nativeVersionPrefix (systemVersion l e) e.text →
        pool.toList = l.pool.toList ++ mismatchBytes l nativeVersionPrefix (systemVersion l e) e.text) :
      SystemCheck l name e (mismatchOutput l name e.name pool)

inductive SystemChecks (name : UInt64) : List SEdge → L → L → Prop where
  | done (l : L) : SystemChecks name [] l l
  | more {l v w : L} {e : SEdge} {es : List SEdge}
      (head : SystemCheck l name e v) (tail : SystemChecks name es v w) :
      SystemChecks name (e :: es) l w

theorem system_frame {l v : L} {name : UInt64} {e : SEdge} (check : SystemCheck l name e v) :
    v = { l with pool := v.pool, diags := v.diags } := by
  cases check <;> rfl

theorem systems_frame {l v : L} {name : UInt64} {es : List SEdge} (checks : SystemChecks name es l v) :
    v = { l with pool := v.pool, diags := v.diags } := by
  induction checks with
  | done => rfl
  | more head _ ih =>
    rw [system_frame head] at ih
    exact ih

def nativeReportLoop : NativeCheckCode
  | 0 => fun _ _ _ _ _ _ _ _ _ => default
  | f + 1 => openvisit30 (requirementCode f) (emitMismatch f) (emitIdentity f) (nativeReportLoop f) openvisit32

def SystemRun (p name start edges base count i : UInt64) (l out : L) :=
  Both (fun f => nativeReportLoop f i count edges base count name start l p)
    (fun f => «$block_visit_30$fuel» f i count edges base count name start l p) ((), out)

end

end

section


section

abbrev absentSystemCost : Nat := 5
abbrev absentSystemBudget : Nat := 2
abbrev presentSystemCost : Nat := 7
abbrev systemMatchBudget : Nat := 4
abbrev systemReportBudget : Nat := 3

theorem check_system (p name start edges base count i : UInt64) (l : L) (lt : i < count) :
    ∃ v, SystemCheck l name (systemEdgeAt l base i) v ∧ ∀ out,
      SystemRun p name start edges base count (i + 1) v out →
        SystemRun p name start edges base count i l out := by
  let e := systemEdgeAt l base i
  cases hit : (systemVersion l e != Vesper.none)
  · have missing : systemVersion l e = Vesper.none := by simpa using hit
    obtain ⟨pool, bytes, report⟩ := missing_system_report l name e
    refine ⟨_, .absent missing pool bytes, fun out rest => ?_⟩
    obtain ⟨a, ra, ca⟩ := report.bound
    obtain ⟨b, rb, cb⟩ := Both.bound rest
    let k := a + b
    simp only [systemVersion, e, systemEdgeAt, nativeStride] at hit
    refine ⟨⟨k + 1, fun f => ?_⟩, k + absentSystemCost, fun f => ?_⟩
    · have x := ra (f + k) (by unfold k; omega)
      simp only [missingSystem, missingSystemText, e, systemEdgeAt, nativeStride] at x
      rw [← Nat.add_assoc, nativeReportLoop]
      simp only [openvisit30, decide_eq_true lt, hit, x]
      exact rb (f + k) (by unfold k; omega)
    · have x := ca (f + k + absentSystemBudget) (by unfold k; omega)
      simp only [missingSystem, missingSystemText, e, systemEdgeAt, nativeStride, absentSystemBudget] at x
      rw [← Nat.add_assoc]
      simp only [«$block_visit_30$fuel», «$block_visit_31$fuel», «$block_visit_34$fuel»,
        «$block_visit_35$fuel», «$block_visit_39$fuel», decide_eq_true lt, hit, x, Bind.bind, Option.bind]
      exact cb (f + k) (by unfold k; omega)
  · have present : systemVersion l e ≠ Vesper.none := by simpa using hit
    obtain ⟨pass, decision, test⟩ := requirement_match l e.req (systemVersion l e)
    obtain ⟨a, ra, ca⟩ := test.bound
    simp only [systemVersion, e, systemEdgeAt, nativeStride] at hit
    cases pass
    · obtain ⟨pool, bytes, report⟩ := mismatch_report l name e.name nativeVersionPrefix (systemVersion l e) e.text
      have bad : ¬systemAccepts l e := fun h => Bool.noConfusion (decision.mpr h)
      refine ⟨_, .mismatch present bad pool (fun ok => (bytes ok).1), fun out rest => ?_⟩
      obtain ⟨b, rb, cb⟩ := report.bound
      obtain ⟨c, rc, cc⟩ := Both.bound rest
      let k := a + b + c
      refine ⟨⟨k + 1, fun f => ?_⟩, k + presentSystemCost, fun f => ?_⟩
      · have x := ra (f + k) (by unfold k; omega)
        have y := rb (f + k) (by unfold k; omega)
        simp only [systemVersion, e, systemEdgeAt, nativeStride, nativeReq, nativeVersionPrefix] at x y
        rw [← Nat.add_assoc, nativeReportLoop]
        simp only [openvisit30, decide_eq_true lt, hit, x, y]
        exact rc (f + k) (by unfold k; omega)
      · have x := ca (f + k + systemMatchBudget) (by unfold k; omega)
        have y := cb (f + k + systemReportBudget) (by unfold k; omega)
        simp only [systemVersion, e, systemEdgeAt, nativeStride, nativeReq, nativeVersionPrefix,
          systemMatchBudget, systemReportBudget] at x y
        rw [← Nat.add_assoc]
        simp only [«$block_visit_30$fuel», «$block_visit_31$fuel», «$block_visit_33$fuel»,
          «$block_visit_36$fuel», «$block_visit_38$fuel», «$block_visit_35$fuel», «$block_visit_39$fuel»,
          decide_eq_true lt, hit, x, y, Bind.bind, Option.bind]
        exact cc (f + k) (by unfold k; omega)
    · refine ⟨l, .accepted present (decision.mp rfl), fun out rest => ?_⟩
      obtain ⟨b, rb, cb⟩ := Both.bound rest
      let k := a + b
      refine ⟨⟨k + 1, fun f => ?_⟩, k + presentSystemCost, fun f => ?_⟩
      · have x := ra (f + k) (by unfold k; omega)
        simp only [systemVersion, e, systemEdgeAt, nativeStride, nativeReq] at x
        rw [← Nat.add_assoc, nativeReportLoop]
        simp only [openvisit30, decide_eq_true lt, hit, x]
        exact rb (f + k) (by unfold k; omega)
      · have x := ca (f + k + systemMatchBudget) (by unfold k; omega)
        simp only [systemVersion, e, systemEdgeAt, nativeStride, nativeReq, systemMatchBudget] at x
        rw [← Nat.add_assoc]
        simp only [«$block_visit_30$fuel», «$block_visit_31$fuel», «$block_visit_33$fuel»,
          «$block_visit_37$fuel», «$block_visit_38$fuel», «$block_visit_35$fuel», «$block_visit_39$fuel»,
          decide_eq_true lt, hit, x, Bind.bind, Option.bind]
        exact cb (f + k) (by unfold k; omega)

end

end

section


section

theorem check_systems (p name start edges base count : UInt64) {i : UInt64} {l : L} {es : List SEdge}
    (packed : PackedNative l base i count es) :
    ∃ v, SystemChecks name es l v ∧
      SystemRun p name start edges base count i l (saveSpans v p ⟨start, edges, base, count⟩) := by
  induction es generalizing i l with
  | nil =>
    have endAt : i = count := UInt64.toNat_inj.mp packed.remaining
    subst i
    have stop : ¬count < count := Nat.lt_irrefl _
    obtain ⟨⟨k, run⟩, j, check⟩ := visit_save l p ⟨start, edges, base, count⟩
    refine ⟨l, .done _, ⟨k + 1, fun f => ?_⟩, j + 1, fun f => ?_⟩
    · rw [← Nat.add_assoc, nativeReportLoop]
      simp only [openvisit30, decide_eq_false stop]
      exact run f
    · rw [← Nat.add_assoc]
      simp only [«$block_visit_30$fuel», decide_eq_false stop]
      exact check f
  | cons e es ih =>
    have left := packed.remaining
    rw [List.length_cons] at left
    have lt : i.toNat < count.toNat := by omega
    obtain ⟨v, step, run⟩ := check_system p name start edges base count i l lt
    rw [packed_native_read packed] at step
    have same : v.eb = l.eb := by rw [system_frame step]
    obtain ⟨w, checks, done⟩ := ih (packed_native_next packed same)
    exact ⟨w, .more step checks, run _ done⟩

def nativeVisit (o : OtherOrders) := nativeCode o (distinctLoop nativeReportLoop)

def NativeSpace (l : L) :=
  allocatedIndices l.se.size ∧ l.eb.size + l.se.size * nativeStride.toNat < UInt64.size

structure NativeVisit (l : L) (p name start : UInt64) (out : L) : Prop where
  steps : ∃ v es w total t, NativeSorted l v ∧ NativeEdges l es ∧ NativeAppend v 0 es w total ∧
    SystemChecks name es w t ∧ out = saveSpans t p ⟨start, l.ea.size.toUInt64 - start, l.eb.size.toUInt64, total⟩

theorem visit_systems (o : OtherOrders) (l : L) (p name start : UInt64) (room : NativeSpace l) :
    ∃ out, NativeVisit l p name start out ∧ NativeRun (nativeVisit o) p name start l out := by
  obtain ⟨v, es, w, total, ordered, edges, app, run⟩ := visit_native_edges o l p name start room.1
  have same := congrArg L.eb ordered.frame
  change v.eb = l.eb at same
  have le : es.length ≤ l.se.size := by
    have subset : es.map nativeKey ⊆ l.se.toList.map nativeKey :=
      fun {_} mem => (edges.keys _).mp mem
    have len := edges.unique.length_le_of_subset subset
    simpa using len
  have bound : v.eb.size + es.length * nativeStride.toNat < UInt64.size := by
    rw [same]
    exact Nat.lt_of_le_of_lt (Nat.add_le_add_left (Nat.mul_le_mul_right _ le) _) room.2
  obtain ⟨t, checks, done⟩ := check_systems p name start (l.ea.size.toUInt64 - start) _ _
    (packed_native_start app bound)
  refine ⟨_, ⟨⟨v, es, w, total, t, ordered, edges, app, checks, ?_⟩⟩, run _ _ done⟩
  rw [same]

end

end

section


section

structure VisitSpace (b : L) (m : Man) : Prop where
  nodes : NodeSpace b
  edges : b.ea.size + m.dep_n.toNat < UInt64.size
  indices : allocatedIndices (systemBudget b m m.feat_n)
  native : b.eb.size + systemBudget b m m.feat_n * nativeStride.toNat < UInt64.size

theorem live_bound (l : L) (m : Man) (i : UInt64) :
    (liveIndices l m i).length ≤ m.dep_n.toNat - i.toNat := by
  by_cases lt : i < m.dep_n
  · have before : i.toNat < m.dep_n.toNat := lt
    have step := successor lt
    have tail := live_bound l m (i + 1)
    rw [liveIndices.eq_def, ite_eq_left lt]
    dsimp only
    split
    · rw [List.length_cons]
      omega
    · omega
  · rw [liveIndices.eq_def, ite_eq_right lt]
    exact Nat.zero_le _
termination_by m.dep_n.toNat - i.toNat
decreasing_by omega

variable {b v l w : L} {m : Man} {p : UInt64}

theorem started_frame (start : VisitStart b p m true v) :
    v = { visitReached b p with
      pool := v.pool, diags := v.diags, frow := v.frow, work := v.work,
      nrow := v.nrow, rrow := v.rrow } := by
  obtain ⟨u, closure, result⟩ := start.stages
  rcases result with ⟨impossible, _⟩ | ⟨_, _, saved⟩
  · contradiction
  have frame := congrArg (fun x : L => { x with
    pool := u.pool, diags := u.diags, frow := u.frow, work := u.work }) closure.frame
  change u = { visitReached b p with pool := u.pool, diags := u.diags, frow := u.frow, work := u.work } at frame
  rw [saved.frame, frame]

def clearedVisit (b w : L) := { w with marks := b.marks }

theorem visit_space (space : VisitSpace b m) (start : VisitStart b p m true v)
    (sent : VisitDispatch b p m v l w) : NativeSpace (clearedVisit b w) := by
  have bound := sent.effects.budget
  rw [started_frame start] at bound
  change l.se.size ≤ systemBudget b m m.feat_n at bound
  rw [(dispatch_indices sent.steps).1.fixed, sent.effects.frame, started_frame start]
  obtain ⟨capacity, room, limit⟩ := space.indices
  refine ⟨⟨capacity, Nat.le_trans bound room, limit⟩, ?_⟩
  exact Nat.lt_of_le_of_lt (Nat.add_le_add_left (Nat.mul_le_mul_right _ bound) _) space.native

theorem edge_length (space : VisitSpace b m) (start : VisitStart b p m true v)
    (sent : VisitDispatch b p m v l w) :
    l.ea = b.ea ∧ w.ea.size < UInt64.size ∧
    (w.ea.size.toUInt64 - l.ea.size.toUInt64).toNat = (liveIndices l m 0).length := by
  have beginEdgeEq : l.ea = b.ea := by rw [sent.effects.frame, started_frame start]; rfl
  have len := congrArg List.length sent.indices
  simp only [Array.length_toList, List.length_append] at len
  have limit := space.edges
  rw [← beginEdgeEq] at limit
  have bound := live_bound l m 0
  have fit : w.ea.size < UInt64.size := by omega
  refine ⟨beginEdgeEq, fit, ?_⟩
  have pre : l.ea.size.toUInt64.toNat = l.ea.size := Nat.mod_eq_of_lt (show l.ea.size < UInt64.size by omega)
  have post : w.ea.size.toUInt64.toNat = w.ea.size := Nat.mod_eq_of_lt fit
  rw [UInt64.toNat_sub_of_le _ _ (show l.ea.size.toUInt64 ≤ w.ea.size.toUInt64 from
    UInt64.le_iff_toNat_le.mpr (by omega)), pre, post]
  omega

end

end

section


section

structure VisitRows (b : L) (p : UInt64) (l : L) (m : Man) (es : List SEdge) (out : L) : Prop where
  flags : ∀ q, q < b.np → sbool out.hasn q = (if p = q then true else sbool b.hasn q)
  earlier : ∀ q j, q < b.np → p ≠ q → j < nodeStride →
    sw out.nfirst (spanCell q j) = sw b.nfirst (spanCell q j)
  dependencies : out.ea.toList = b.ea.toList ++ liveIndices l m 0
  position : (beginEdge out p).toNat = b.ea.size
  length : (edgeCount out p).toNat = (liveIndices l m 0).length
  systems : out.eb.toList = b.eb.toList ++ nativeWords es
  systemAt : (sw out.nfirst (spanCell p spanNativeAt)).toNat = b.eb.size
  systemCount : (sw out.nfirst (spanCell p spanNativeCount)).toNat = es.length

variable {b v l w out : L} {m : Man} {p : UInt64}

theorem installed_visit (space : VisitSpace b m) (lp : p < b.np) (start : VisitStart b p m true v)
    (sent : VisitDispatch b p m v l w)
    (finished : NativeVisit (clearedVisit b w) p m.name l.ea.size.toUInt64 out) :
    ∃ es, NativeEdges (clearedVisit b w) es ∧ VisitRows b p l m es out ∧
      NodeSpace out ∧ out.marks = b.marks ∧ out.rrow = w.rrow ∧ out.frow = w.frow ∧
      out.queue = w.queue ∧ out.reach = v.reach ∧ out.nrow = v.nrow := by
  obtain ⟨u, es, x, total, t, ordered, edges, app, checks, save⟩ := finished.steps
  have states := congrArg (fun z : L => { z with idx := u.idx, tmp := u.tmp }) ordered.frame
  change u = { clearedVisit b w with idx := u.idx, tmp := u.tmp } at states
  have final := systems_frame checks
  rw [app.frame, states] at final
  have earlier := (dispatch_indices sent.steps).1.fixed
  have data := earlier
  rw [sent.effects.frame, started_frame start] at data
  have nodes : NodeSpace t := by
    rw [final, data]
    exact ⟨space.nodes.flags, space.nodes.layout, space.nodes.fits⟩
  have np : t.np = b.np := by rw [final, data]; rfl
  let spans : NodeSpans := ⟨l.ea.size.toUInt64, w.ea.size.toUInt64 - l.ea.size.toUInt64,
    w.eb.size.toUInt64, total⟩
  obtain ⟨ready, cell⟩ := saved_nodes nodes (p := p) (by rwa [np]) spans
  obtain ⟨ea, _, count⟩ := edge_length space start sent
  have eb : w.eb = b.eb := by rw [data]; rfl
  have words : t.eb.toList = b.eb.toList ++ nativeWords es := by
    rw [systems_frame checks, app.words]
    have base : u.eb = b.eb := by rw [states, data]; rfl
    rw [base]
  have flags : t.hasn = b.hasn := by rw [final, data]; rfl
  have prev : t.nfirst = b.nfirst := by rw [final, data]; rfl
  have mark : t.marks = b.marks := by rw [final]; rfl
  have rq : t.reach = v.reach ∧ t.nrow = v.nrow := by
    rw [final, earlier, sent.effects.frame]
    exact ⟨rfl, rfl⟩
  change out = saveSpans t p spans at save
  rw [save]
  refine ⟨es, edges, ?_, ready, mark, ?_, ?_, ?_, rq⟩
  · have values := (cell p (by rwa [np])).2
    have value (j : UInt64) (lj : j < nodeStride) :
        sw (saveSpans t p spans).nfirst (spanCell p j) = spans.value j := by
      rw [values j lj, ite_eq_left rfl]
    refine ⟨fun q lq => ?_, fun q j lq ne lj => ?_, ?_, ?_, ?_, words, ?_, ?_⟩
    · rw [(cell q (by rwa [np])).1, flags]
    · rw [(cell q (by rwa [np])).2 j lj, ite_eq_right ne, prev]
    · have fixed : t.ea = w.ea := by rw [final]; rfl
      change t.ea.toList = _
      rw [fixed, sent.indices, ea]
    · rw [beginEdge, ← first_cell, value _ (by decide)]
      change l.ea.size.toUInt64.toNat = _
      rw [ea]
      exact Nat.mod_eq_of_lt (Nat.lt_of_le_of_lt (Nat.le_add_right _ _) space.edges)
    · change (sw (saveSpans t p spans).nfirst (spanCell p 1)).toNat = _
      rw [value _ (by decide)]
      exact count
    · rw [value _ (by decide)]
      change w.eb.size.toUInt64.toNat = _
      rw [eb]
      exact Nat.mod_eq_of_lt (Nat.lt_of_le_of_lt (Nat.le_add_right _ _) space.native)
    · rw [value _ (by decide)]
      change total.toNat = _
      simpa using app.size
  · rw [final]
    rfl
  · rw [final]
    rfl
  · rw [final]
    rfl

end

end

section


section

variable {b v l w : L} {m : Man} {p : UInt64} {es : List SEdge}

def nativeKeysFor (v : L) (p : UInt64) (m : Man) (es : List SEdge) :=
  ∀ key, key ∈ es.map nativeKey ↔
    ∃ e, chosenBy v p m (requestsSystem v) m.feat_n e ∧ nativeKey e = key

theorem native_keys_for (sent : VisitDispatch b p m v l w)
    (edges : NativeEdges (clearedVisit b w) es) : nativeKeysFor v p m es := by
  intro key
  rw [edges.keys, List.mem_map]
  have same : (clearedVisit b w).se = l.se := by rw [(dispatch_indices sent.steps).1.fixed]; rfl
  rw [same]
  simp only [sent.effects.systems]

inductive VisitResult (b : L) (p : UInt64) (m : Man) : L → Prop where
  | cached {v : L} (start : VisitStart b p m false v) : VisitResult b p m v
  | refreshed {v l w out : L} {es : List SEdge}
      (start : VisitStart b p m true v) (sent : VisitDispatch b p m v l w)
      (systems : NativeVisit (clearedVisit b w) p m.name l.ea.size.toUInt64 out)
      (edges : NativeEdges (clearedVisit b w) es) (keys : nativeKeysFor v p m es)
      (rows : VisitRows b p l m es out) (nodes : NodeSpace out) (scratch : out.marks = b.marks)
      (caps : out.rrow = w.rrow) (features : out.frow = w.frow) (queue : out.queue = w.queue)
      (reach : out.reach = v.reach) (saved : out.nrow = v.nrow) : VisitResult b p m out

theorem visit_complete (o : OtherOrders) (inputs : VisitInputs b p m) (room : VisitSpace b m) :
    ∃ out, VisitResult b p m out ∧
      Both (fun f => visitCode (nativeVisit o) f b p) (fun f => «visit$fuel» f b p) ((), out) := by
  rcases visit_prefix inputs with ⟨v, start, run⟩ | ⟨v, l, w, start, sent, run⟩
  · exact ⟨v, .cached start, run _⟩
  · obtain ⟨out, checked, done⟩ := visit_systems o (clearedVisit b w) p m.name l.ea.size.toUInt64
      (visit_space room start sent)
    obtain ⟨es, edges, rows, nodes, scratch, caps, feat, queue, reach, saved⟩ :=
      installed_visit room inputs.features.defaults.inside start sent checked
    exact ⟨out, .refreshed start sent checked edges (native_keys_for sent edges) rows nodes scratch
      caps feat queue reach saved, run _ out done⟩

end

end

section


section

def totalTo (f : Nat → Nat) : Nat → Nat
  | 0 => 0
  | n + 1 => totalTo f n + f n

theorem total_mono {f g : Nat → Nat} (n : Nat) (point : ∀ i, i < n → f i ≤ g i) :
    totalTo f n ≤ totalTo g n := by
  induction n with
  | zero => exact Nat.le_refl _
  | succ n ih =>
    rw [totalTo, totalTo]
    exact Nat.add_le_add (ih fun i lt => point i (by omega)) (point n (by omega))

theorem total_strict {f g : Nat → Nat} (n : Nat) (point : ∀ i, i < n → f i ≤ g i)
    (strict : ∃ i, i < n ∧ f i < g i) : totalTo f n < totalTo g n := by
  induction n with
  | zero =>
    obtain ⟨i, lt, _⟩ := strict
    omega
  | succ n ih =>
    rw [totalTo, totalTo]
    obtain ⟨i, lt, less⟩ := strict
    have before : ∀ j, j < n → f j ≤ g j := fun j h => point j (by omega)
    by_cases same : i = n
    · subst i
      have := total_mono n before
      omega
    · have := ih before ⟨i, by omega, less⟩
      have := point n (by omega)
      omega

def vacancy (v : Bool) : Nat := if v then 0 else 1

theorem vacancy_le {a b : Bool} (keep : a = true → b = true) : vacancy b ≤ vacancy a := by
  cases a <;> cases b <;> simp [vacancy] at *

def unvisitedFeatures (l : L) (p : UInt64) :=
  totalTo (fun j => vacancy (rowBit l.nrow l.nf p j.toUInt64)) l.nf.toNat

def packageDeficit (l : L) (p : UInt64) :=
  vacancy (sbool l.reach p) + unvisitedFeatures l p

def visitDeficit (l : L) := totalTo (fun i => packageDeficit l i.toUInt64) l.np.toNat

structure SavedRows (l : L) : Prop where
  flags : ∀ p, p < l.np → sbool l.hasn p = sbool l.reach p
  subset : ∀ p j, p < l.np → j < l.nf →
    rowBit l.nrow l.nf p j = true → rowBit l.frow l.nf p j = true

structure Advanced (b v : L) : Prop where
  np : v.np = b.np
  nf : v.nf = b.nf
  reach : ∀ p, p < b.np → sbool b.reach p = true → sbool v.reach p = true
  saved : ∀ p j, p < b.np → j < b.nf →
    rowBit b.nrow b.nf p j = true → rowBit v.nrow b.nf p j = true

theorem before_index {i : Nat} {n : UInt64} (lt : i < n.toNat) : i.toUInt64 < n := by
  rw [UInt64.lt_iff_toNat_lt]
  exact Nat.lt_of_le_of_lt (Nat.mod_le _ _) lt

theorem deficit_mono {b v : L} (changes : Advanced b v) {p : UInt64} (lp : p < b.np) :
    packageDeficit v p ≤ packageDeficit b p := by
  rw [packageDeficit, packageDeficit, unvisitedFeatures, unvisitedFeatures, changes.nf]
  refine Nat.add_le_add (vacancy_le (changes.reach p lp)) (total_mono _ ?_)
  exact fun j lt => vacancy_le (changes.saved _ _ lp (before_index lt))

def Grew (b v : L) (p : UInt64) :=
  (sbool b.reach p = false ∧ sbool v.reach p = true) ∨
    ∃ j, j < b.nf ∧ rowBit b.nrow b.nf p j = false ∧ rowBit v.nrow b.nf p j = true

theorem deficit_strict {b v : L} (changes : Advanced b v) {p : UInt64}
    (lp : p < b.np) (grew : Grew b v p) : visitDeficit v < visitDeficit b := by
  rw [visitDeficit, visitDeficit, changes.np]
  refine total_strict _ (fun i lt => deficit_mono changes (before_index lt)) ⟨p.toNat, lp, ?_⟩
  simp only [Nat.toUInt64, UInt64.ofNat_toNat, packageDeficit, unvisitedFeatures, changes.nf]
  have mono (j : Nat) (lt : j < b.nf.toNat) :
      vacancy (rowBit v.nrow b.nf p j.toUInt64) ≤ vacancy (rowBit b.nrow b.nf p j.toUInt64) :=
    vacancy_le (changes.saved _ _ lp (before_index lt))
  rcases grew with ⟨off, on⟩ | ⟨j, lj, off, on⟩
  · exact Nat.add_lt_add_of_lt_of_le (by simp [off, on, vacancy]) (total_mono _ mono)
  · refine Nat.add_lt_add_of_le_of_lt (vacancy_le (changes.reach p lp))
      (total_strict _ mono ⟨j.toNat, lj, ?_⟩)
    simp [off, on, vacancy]

end

end

section


section

def scheduleState (b v : L) :=
  { b with
    pool := v.pool, diags := v.diags, frow := v.frow, nrow := v.nrow,
    rrow := v.rrow, reach := v.reach, hasn := v.hasn, nfirst := v.nfirst, queue := v.queue,
    work := v.work, idx := v.idx, tmp := v.tmp, se := v.se, ea := v.ea, eb := v.eb }

structure ScheduleFixed (b v : L) : Prop where
  frame : v = scheduleState b v
  frow : v.frow.size = b.frow.size
  nrow : v.nrow.size = b.nrow.size
  rrow : v.rrow.size = b.rrow.size
  reach : v.reach.size = b.reach.size
  nodes : NodeSpace v

variable {b v l w out : L} {p : UInt64} {m : Man} {x : Span}

theorem stable_features (fixed : ScheduleFixed b v) (ok : FeatureSpan b p x) :
    FeatureSpan v p x := by
  rw [fixed.frame]
  exact ⟨⟨ok.packed.extent, ok.packed.limit, ok.packed.targets⟩, ok.inside, ok.fits,
    fixed.frow.trans ok.length, ok.mapped, ok.inverse⟩

theorem stable_caps (fixed : ScheduleFixed b v) (ok : CapabilitySpan b p x) :
    CapabilitySpan v p x := by
  rw [fixed.frame]
  exact ⟨⟨ok.packed.extent, ok.packed.limit, ok.packed.targets⟩, ok.inside, ok.fits,
    fixed.rrow.trans ok.size, ok.mapped, ok.inverse⟩

theorem stable_inputs (fixed : ScheduleFixed b v) (ok : VisitInputs b p m) : VisitInputs v p m := by
  have same (i : UInt64) : featureAt v m i = featureAt b m i := by rw [fixed.frame]; rfl
  refine ⟨⟨⟨ok.features.order.valid, ?_⟩, stable_features fixed ok.features.defaults, ?_⟩,
    ⟨stable_caps fixed ok.rows.ceiling, ?_, ?_⟩, ?_, ?_, ?_, ⟨?_, ?_⟩, ?_, ?_⟩
  · intro i j lt lj
    rw [same, same]
    exact ok.features.order.sorted _ _ lt lj
  · intro i lt
    rw [same]
    exact stable_features fixed (ok.features.child i lt)
  · rw [fixed.frame]
    exact ok.rows.fit
  · rw [fixed.nrow, fixed.frame]
    exact ok.rows.size
  · rw [fixed.reach, fixed.frame]
    exact ok.reach
  · rw [fixed.frame]
    exact ok.selected
  · intro i lt
    rw [fixed.frame]
    exact ok.names i lt
  · intro i lt
    rw [fixed.frame]
    have span := ok.inputs.deps i lt
    exact ⟨span.extent, span.limit, span.targets⟩
  · intro i lt
    rw [same]
    exact stable_caps fixed (ok.inputs.caps i lt)
  · rw [fixed.frame]
    exact ⟨ok.empty.empty, ok.empty.limit, ok.empty.columns⟩
  · intro i lt found
    rw [fixed.frame] at found ⊢
    have span := ok.ready i lt found
    exact ⟨⟨span.packed.extent, span.packed.limit, span.packed.targets⟩, span.inside, span.fits,
      fixed.frow.trans span.length, span.mapped, span.inverse⟩

theorem started_sizes (ok : VisitInputs b p m) (start : VisitStart b p m true v) :
    v.frow.size = b.frow.size ∧ v.nrow.size = b.nrow.size ∧ v.rrow.size = b.rrow.size := by
  obtain ⟨u, closure, result⟩ := start.stages
  rcases result with ⟨impossible, _⟩ | ⟨_, _, saved⟩
  · contradiction
  have frame := congrArg (fun x : L => { x with
    pool := u.pool, diags := u.diags, frow := u.frow, work := u.work }) closure.frame
  change u = { visitReached b p with pool := u.pool, diags := u.diags, frow := u.frow, work := u.work } at frame
  refine ⟨?_, ?_, ?_⟩
  · rw [saved.frame]
    exact closure.size
  · rw [saved.features.size, frame]
    exact ok.rows.size.symm
  · rw [saved.size, frame]
    rfl

theorem cached_frame (start : VisitStart b p m false v) :
    FeatureClosure (visitReached b p) p m v ∧
    v = { visitReached b p with pool := v.pool, diags := v.diags, frow := v.frow, work := v.work } ∧
    reusable v p (!sbool b.reach p) := by
  obtain ⟨u, closure, result⟩ := start.stages
  rcases result with ⟨_, eq, rfl⟩ | ⟨impossible, _⟩
  · exact ⟨closure, congrArg (fun x : L => { x with
      pool := v.pool, diags := v.diags, frow := v.frow, work := v.work }) closure.frame, eq⟩
  · contradiction

end

end

section


section

variable {b v l w out : L} {p : UInt64} {m : Man}

theorem native_frame {name start : UInt64} (done : NativeVisit b p name start out) :
    out = scheduleState b out := by
  obtain ⟨u, es, x, total, t, ordered, _, app, checks, save⟩ := done.steps
  have states := congrArg (fun z : L => { z with idx := u.idx, tmp := u.tmp }) ordered.frame
  change u = { b with idx := u.idx, tmp := u.tmp } at states
  rw [save, systems_frame checks, app.frame, states]
  rfl

theorem schedule_fixed (ok : VisitInputs b p m) (nodes : NodeSpace b) (result : VisitResult b p m out) :
    ScheduleFixed b out := by
  cases result with
  | @cached v start =>
    obtain ⟨closure, frame, _⟩ := cached_frame start
    refine ⟨?_, closure.size, ?_, ?_, ?_, ?_⟩
    · rw [frame]
      rfl
    · rw [frame]
      rfl
    · rw [frame]
      rfl
    · rw [frame]
      exact set_size _ _ _
    · rw [frame]
      exact ⟨nodes.flags, nodes.layout, nodes.fits⟩
  | @refreshed v l w out es start sent systems edges keys rows latest scratch caps features queue reach saved =>
    obtain ⟨f, n, r⟩ := started_sizes ok start
    have step := (dispatch_indices sent.steps).1
    refine ⟨?_, ?_, ?_, ?_, ?_, latest⟩
    · rw [native_frame systems]
      unfold scheduleState clearedVisit
      rw [step.fixed, sent.effects.frame, started_frame start]
      rfl
    · rw [features, step.size, sent.effects.frame]
      exact f
    · rw [saved]
      exact n
    · rw [caps, step.fixed]
      exact sent.effects.size.trans r
    · rw [reach, started_frame start]
      exact set_size _ _ _

theorem start_activated {changed : Bool} (start : VisitStart b p m changed v) :
    v.reach = (setb b.reach p true).2 := by
  cases changed
  · rw [(cached_frame start).2.1]
    rfl
  · rw [started_frame start]
    rfl

theorem start_state {changed : Bool} (start : VisitStart b p m changed v)
    (ok : VisitInputs b p m) :
    (∀ q j, q < b.np → j < b.nf → p ≠ q →
      rowBit v.nrow b.nf q j = rowBit b.nrow b.nf q j ∧
      rowBit v.frow b.nf q j = rowBit b.frow b.nf q j) ∧
    (∀ j, j < b.nf → rowBit v.nrow b.nf p j = rowBit v.frow b.nf p j) := by
  obtain ⟨u, closure, result⟩ := start.stages
  obtain ⟨valid, nf, _, _⟩ := after_expansion ok.rows closure
  have stable := congrArg L.nrow closure.frame
  change u.nrow = b.nrow at stable
  rcases result with ⟨_, same, rfl⟩ | ⟨_, _, saved⟩
  · refine ⟨fun q j lq lj ne => ⟨by rw [stable], closure.other q j lq ne lj⟩, fun j lj => ?_⟩
    have col : j < v.nf := by rwa [nf]
    rw [← nf]
    exact (same.2.2 j col).symm
  · have np := congrArg L.np closure.frame
    change u.np = b.np at np
    refine ⟨fun q j lq lj ne => ⟨?_, ?_⟩, fun j lj => ?_⟩
    · have atCell := saved.features.atCell q j (by rwa [np]) (by rwa [nf])
      rw [nf, stable, ite_eq_right (by simp [ne])] at atCell
      exact atCell
    · rw [saved.frame]
      exact closure.other q j lq ne lj
    · have atCell := saved.features.atCell p j valid.ceiling.inside (by rwa [nf])
      rw [nf, ite_eq_left ⟨rfl, lj⟩] at atCell
      rw [saved.frame]
      exact atCell

end

end

section


section

variable {b v l w out : L} {p : UInt64} {m : Man} {changed : Bool}

theorem start_update (ok : VisitInputs b p m) (start : VisitStart b p m changed v)
    (old : SavedRows b) :
    (∀ q, q < b.np → sbool v.reach q = if p = q then true else sbool b.reach q) ∧
    (∀ q j, q < b.np → j < b.nf →
      rowBit b.nrow b.nf q j = true → rowBit v.nrow b.nf q j = true) ∧
    (∀ q j, q < b.np → j < b.nf →
      rowBit v.nrow b.nf q j = true → rowBit v.frow b.nf q j = true) := by
  obtain ⟨other, here⟩ := start_state start ok
  refine ⟨fun q _ => ?_, fun q j lq lj on => ?_, fun q j lq lj on => ?_⟩
  · rw [start_activated start]
    exact set_read _ _ _ _ (by rw [ok.reach]; exact ok.features.defaults.inside)
  · by_cases same : p = q
    · subst q
      exact (start.row j lj).mpr (.request ⟨j, lj, old.subset p j lq lj on, rfl⟩)
    · rw [(other q j lq lj same).1]
      exact on
  · by_cases same : p = q
    · subst q
      rw [← here j lj]
      exact on
    · rw [(other q j lq lj same).2]
      rw [(other q j lq lj same).1] at on
      exact old.subset _ _ lq lj on

theorem changed_grows (ok : VisitInputs b p m) (start : VisitStart b p m true v)
    (old : SavedRows b) : Grew b v p := by
  by_cases first : sbool b.reach p = false
  · exact .inl ⟨first, start.reached⟩
  have reached : sbool b.reach p = true := by simpa using first
  have inside := ok.features.defaults.inside
  have present := (old.flags p inside).trans reached
  have keep := (start_update ok start old).2.1
  obtain ⟨u, closure, result⟩ := start.stages
  obtain ⟨valid, nf, _, _⟩ := after_expansion ok.rows closure
  rcases result with ⟨impossible, _⟩ | ⟨_, changeRequired, saved⟩
  · contradiction
  have flags := congrArg L.hasn closure.frame
  have stable := congrArg L.nrow closure.frame
  change u.hasn = b.hasn at flags
  change u.nrow = b.nrow at stable
  right
  apply Classical.byContradiction
  intro none
  refine changeRequired ⟨by simp [reached], by rwa [flags], fun j lt => ?_⟩
  have lj : j < b.nf := by rwa [nf] at lt
  have atCell := saved.features.atCell p j valid.ceiling.inside lt
  rw [ite_eq_left ⟨rfl, lt⟩, nf] at atCell
  rw [stable, nf, ← atCell]
  cases before : rowBit b.nrow b.nf p j
  · exact Bool.eq_false_iff.mpr (fun after => none ⟨j, lj, before, after⟩)
  · exact keep p j inside lj before

theorem dispatch_inflates (start : VisitStart b p m true v) (sent : VisitDispatch b p m v l w)
    (q j : UInt64) (lq : q < b.np) (lj : j < b.nf) (set : rowBit v.frow b.nf q j = true) :
    rowBit w.frow b.nf q j = true := by
  have np : l.np = b.np := by rw [sent.effects.frame, started_frame start]; rfl
  have nf : l.nf = b.nf := by rw [sent.effects.frame, started_frame start]; rfl
  rw [← nf, dispatch_rows sent.steps (by rwa [np]) (by rwa [nf])]
  left
  rw [nf, sent.effects.frame]
  exact set

end

end

section


section

variable {b v l w out : L} {p i : UInt64} {m : Man}

theorem dispatch_length (steps : DependencySteps m i l w) :
    w.queue.size ≤ l.queue.size + (m.dep_n.toNat - i.toNat) := by
  induction steps with
  | finish => omega
  | @skip i l out lt off rest ih =>
    have step := successor lt
    omega
  | @take i l v out lt on step rest ih =>
    have before : i.toNat < m.dep_n.toNat := lt
    have advance := successor lt
    have pushed : v.queue.size ≤ l.queue.size + 1 := by
      cases step with
      | missing => exact Nat.le_succ _
      | selected found checked sent =>
        let d := visitDependency l m i
        have queue : forwardedQueue l (dependencyTarget l d) (depInterval false d) v.queue := by
          cases checked <;> exact sent.schedule
        by_cases yes : scheduled l (dependencyTarget l d) (depInterval false d)
        · rw [queue.1 yes, Array.size_push]
          exact Nat.le_refl _
        · rw [queue.2 yes]
          omega
    omega

theorem dispatch_storage {es : List SEdge} (start : VisitStart b p m true v)
    (sent : VisitDispatch b p m v l w) (edges : NativeEdges (clearedVisit b w) es)
    (rows : VisitRows b p l m es out) (queue : out.queue = w.queue) :
    out.queue.size ≤ b.queue.size + m.dep_n.toNat ∧ out.ea.size ≤ b.ea.size + m.dep_n.toNat ∧
    out.eb.size ≤ b.eb.size + systemBudget b m m.feat_n * nativeStride.toNat ∧
    ∃ added, out.queue.toList = b.queue.toList ++ added ∧ ∀ q, q ∈ added → q < b.np := by
  have sameQ : l.queue = b.queue := by rw [sent.effects.frame, started_frame start]; rfl
  have sameP : l.np = b.np := by rw [sent.effects.frame, started_frame start]; rfl
  refine ⟨?_, ?_, ?_, ?_⟩
  · rw [queue, ← sameQ]
    simpa using dispatch_length sent.steps
  · have bound := live_bound l m 0
    have len := congrArg List.length rows.dependencies
    simp only [Array.length_toList, List.length_append] at len
    omega
  · have subset : es.map nativeKey ⊆ (clearedVisit b w).se.toList.map nativeKey :=
      fun {_} mem => (edges.keys _).mp mem
    have same : (clearedVisit b w).se = l.se := by rw [(dispatch_indices sent.steps).1.fixed]; rfl
    have bound : es.length ≤ l.se.size := by
      simpa [same] using edges.unique.length_le_of_subset subset
    have budget := sent.effects.budget
    rw [started_frame start] at budget
    change l.se.size ≤ systemBudget b m m.feat_n at budget
    have len := congrArg List.length rows.systems
    simp only [Array.length_toList, List.length_append, native_words_len] at len
    rw [len]
    exact Nat.add_le_add_left (Nat.mul_le_mul_right _ (Nat.le_trans bound budget)) _
  · obtain ⟨added, eq, valid, _⟩ := sent.queue
    rw [queue, ← sameP, ← sameQ]
    exact ⟨added, eq, valid⟩

end

end

section


section

structure VisitStep (b v : L) (m : Man) : Prop where
  fixed : ScheduleFixed b v
  saved : SavedRows v
  prefixQueue : ∃ added, v.queue.toList = b.queue.toList ++ added ∧ ∀ q, q ∈ added → q < b.np
  progress :
    (visitDeficit v = visitDeficit b ∧ v.queue = b.queue ∧ v.ea = b.ea ∧ v.eb = b.eb) ∨
    (visitDeficit v < visitDeficit b ∧ v.queue.size ≤ b.queue.size + m.dep_n.toNat ∧
      v.ea.size ≤ b.ea.size + m.dep_n.toNat ∧
      v.eb.size ≤ b.eb.size + systemBudget b m m.feat_n * nativeStride.toNat)

variable {b v out : L} {p : UInt64} {m : Man}

theorem cached_step (ok : VisitInputs b p m) (old : SavedRows b) (start : VisitStart b p m false v)
    (fixed : ScheduleFixed b v) : VisitStep b v m := by
  obtain ⟨_, frame, reused⟩ := cached_frame start
  have on : sbool b.reach p = true := by simpa using reused.1
  have np : v.np = b.np := by rw [frame]; rfl
  have nf : v.nf = b.nf := by rw [frame]; rfl
  have flags : v.hasn = b.hasn := by rw [frame]; rfl
  have nrow : v.nrow = b.nrow := by rw [frame]; rfl
  have unchanged : v.reach = b.reach := by
    rw [start_activated start]
    change b.reach.setIfInBounds p.toNat true = _
    have inside : p.toNat < b.reach.size := by rw [ok.reach]; exact ok.features.defaults.inside
    rw [bit_read, Array.getElem?_eq_getElem inside] at on
    change b.reach[p.toNat] = true at on
    rw [← on]
    simp [Array.setIfInBounds, inside]
  have queue : v.queue = b.queue := by rw [frame]; rfl
  refine ⟨fixed, ⟨?_, ?_⟩, ⟨[], by simp [queue], by simp⟩, .inl ⟨?_, queue, ?_, ?_⟩⟩
  · rw [np, flags, unchanged]
    exact old.flags
  · rw [np, nf]
    exact (start_update ok start old).2.2
  · simp only [visitDeficit, packageDeficit, unvisitedFeatures, np, nf, nrow, unchanged]
  · rw [frame]
    rfl
  · rw [frame]
    rfl

theorem visit_step (ok : VisitInputs b p m) (nodes : NodeSpace b) (old : SavedRows b)
    (result : VisitResult b p m out) : VisitStep b out m := by
  have fixed := schedule_fixed ok nodes result
  cases result with
  | cached start => exact cached_step ok old start fixed
  | @refreshed v l w out es start sent systems edges keys rows latest scratch caps features queue reach saved =>
    have np : out.np = b.np := by rw [fixed.frame]; rfl
    have nf : out.nf = b.nf := by rw [fixed.frame]; rfl
    obtain ⟨sq, sa, sb, added⟩ := dispatch_storage start sent edges rows queue
    obtain ⟨activate, keep, subset⟩ := start_update ok start old
    have advances : Advanced b out := by
      refine ⟨np, nf, fun q lq prior => ?_, ?_⟩
      · rw [reach, activate q lq, prior]
        simp
      · rw [saved]
        exact keep
    refine ⟨fixed, ⟨?_, ?_⟩, added, .inr ⟨?_, sq, sa, sb⟩⟩
    · rw [np, reach]
      intro q lq
      rw [rows.flags q lq, activate q lq, old.flags q lq]
    · rw [np, nf, saved, features]
      intro q j lq lj on
      exact dispatch_inflates start sent q j lq lj (subset q j lq lj on)
    · apply deficit_strict advances ok.features.defaults.inside
      rw [Grew, reach, saved]
      exact changed_grows ok start old

end

end

section


section

structure ScheduleInputs (l : L) (deps systems : Nat) : Prop where
  packageAt : ∀ p, p < l.np → ∃ m, VisitInputs l p m ∧ m.dep_n.toNat ≤ deps ∧
    systemBudget l m m.feat_n ≤ systems ∧ allocatedIndices (systemBudget l m m.feat_n)
  nodes : NodeSpace l
  saved : SavedRows l
  queue : ∀ p, p ∈ l.queue.toList → p < l.np
  pending : l.queue.size + visitDeficit l * deps < UInt64.size
  edgeRoom : l.ea.size + visitDeficit l * deps < UInt64.size
  nativeRoom : l.eb.size + visitDeficit l * (systems * nativeStride.toNat) < UInt64.size

theorem shrink_space {old new fuel next cost : Nat}
    (bound : old + fuel * cost < UInt64.size) (smaller : next < fuel)
    (spent : new ≤ old + cost) : new + next * cost < UInt64.size := by
  have fit := Nat.mul_le_mul_right cost (show next + 1 ≤ fuel from smaller)
  rw [Nat.succ_mul] at fit
  omega

variable {l v : L} {deps systems : Nat} {p : UInt64} {m : Man}

theorem next_schedule (ok : ScheduleInputs l deps systems) (step : VisitStep l v m)
    (d : m.dep_n.toNat ≤ deps) (s : systemBudget l m m.feat_n ≤ systems) :
    ScheduleInputs v deps systems := by
  have np : v.np = l.np := by rw [step.fixed.frame]; rfl
  refine ⟨?_, step.fixed.nodes, step.saved, ?_, ?_, ?_, ?_⟩
  · intro q lq
    rw [np] at lq
    obtain ⟨row, inputs, width, bound, space⟩ := ok.packageAt _ lq
    have same : systemBudget v row row.feat_n = systemBudget l row row.feat_n := by
      rw [step.fixed.frame]
      rfl
    refine ⟨row, stable_inputs step.fixed inputs, width, ?_, ?_⟩
    · rwa [same]
    · rwa [same]
  · intro q hit
    obtain ⟨added, eq, valid⟩ := step.prefixQueue
    rw [eq, List.mem_append] at hit
    rw [np]
    exact hit.elim (ok.queue q) (valid q)
  · rcases step.progress with ⟨same, queue, _⟩ | ⟨less, bound, _⟩
    · rw [queue, same]
      exact ok.pending
    · exact shrink_space ok.pending less (by omega)
  · rcases step.progress with ⟨same, _, ea, _⟩ | ⟨less, _, bound, _⟩
    · rw [ea, same]
      exact ok.edgeRoom
    · exact shrink_space ok.edgeRoom less (by omega)
  · rcases step.progress with ⟨same, _, _, eb⟩ | ⟨less, _, _, bound⟩
    · rw [eb, same]
      exact ok.nativeRoom
    · exact shrink_space ok.nativeRoom less
        (Nat.le_trans bound (Nat.add_le_add_left (Nat.mul_le_mul_right _ s) _))

theorem changed_decreases (ok : VisitInputs l p m) (old : SavedRows l)
    (start : VisitStart l p m true v) : visitDeficit v < visitDeficit l := by
  obtain ⟨reach, keep, _⟩ := start_update ok start old
  have frame := started_frame start
  refine deficit_strict ⟨?_, ?_, ?_, keep⟩ ok.features.defaults.inside (changed_grows ok start old)
  · rw [frame]
    rfl
  · rw [frame]
    rfl
  · intro q lq prior
    rw [reach q lq, prior]
    simp

theorem scheduled_visit (o : OtherOrders) (ok : ScheduleInputs l deps systems) (lp : p < l.np) :
    ∃ m v, VisitInputs l p m ∧ VisitResult l p m v ∧ VisitStep l v m ∧ ScheduleInputs v deps systems ∧
      VisitRun (nativeVisit o) p l v := by
  obtain ⟨row, inputs, d, s, capacity⟩ := ok.packageAt p lp
  have ready : ∃ v, VisitResult l p row v ∧ VisitRun (nativeVisit o) p l v := by
    by_cases empty : visitDeficit l = 0
    · rcases visit_prefix inputs with ⟨v, start, run⟩ | ⟨v, _, _, start, _⟩
      · exact ⟨v, .cached start, run _⟩
      · have := changed_decreases inputs ok.saved start
        omega
    · have limit : 1 ≤ visitDeficit l := by omega
      have room (cost : Nat) : cost ≤ visitDeficit l * cost := by
        simpa using Nat.mul_le_mul_right cost limit
      exact visit_complete o inputs ⟨ok.nodes,
        Nat.lt_of_le_of_lt (Nat.add_le_add_left (Nat.le_trans d (room deps)) _) ok.edgeRoom, capacity,
        Nat.lt_of_le_of_lt (Nat.add_le_add_left
          (Nat.le_trans (Nat.mul_le_mul_right _ s) (room _)) _) ok.nativeRoom⟩
  obtain ⟨v, result, run⟩ := ready
  have step := visit_step inputs ok.nodes ok.saved result
  exact ⟨row, v, inputs, result, step, next_schedule ok step d s, run⟩

end

end

section


section

def scheduleLoop (o : OtherOrders) : Nat → UInt64 → L → Unit × L
  | 0 => fun _ _ => default
  | f + 1 => openschedule1 (visitCode (nativeVisit o) f) (scheduleLoop o f)

def scheduleCode (o : OtherOrders) (f : Nat) := openschedule (scheduleLoop o f)

inductive QueueVisits : UInt64 → L → L → Prop where
  | done {i : UInt64} {l : L} (stop : i.toNat = l.queue.size) : QueueVisits i l l
  | next {i : UInt64} {l v out : L} {m : Man}
      (lt : i.toNat < l.queue.size) (advance : (inc i).toNat = i.toNat + 1)
      (inputs : VisitInputs l (sw l.queue i) m) (result : VisitResult l (sw l.queue i) m v)
      (step : VisitStep l v m) (tail : QueueVisits (inc i) v out) : QueueVisits i l out

abbrev scheduleStopCost : Nat := 3
abbrev scheduleStepCost : Nat := 3
abbrev scheduleEntryCost : Nat := 2

variable {l : L} {deps systems : Nat}

theorem queue_read {i : UInt64} (ok : ScheduleInputs l deps systems) (lt : i.toNat < l.queue.size) :
    sw l.queue i < l.np := by
  apply ok.queue
  rw [word_read, Array.getElem?_eq_getElem lt]
  exact List.getElem_mem (l := l.queue.toList) (n := i.toNat) (by simp [lt])

theorem schedule_loop (o : OtherOrders) (i : UInt64) (l : L)
    (ok : ScheduleInputs l deps systems) (le : i.toNat ≤ l.queue.size) :
    ∃ out, QueueVisits i l out ∧ ScheduleInputs out deps systems ∧
      Both (fun f => scheduleLoop o f i l) (fun f => «$block_run_visits_1$fuel» f i l) ((), out) := by
  have limit : l.queue.size < UInt64.size := Nat.lt_of_le_of_lt (Nat.le_add_right _ _) ok.pending
  have len : l.queue.size.toUInt64.toNat = l.queue.size := Nat.mod_eq_of_lt limit
  by_cases stop : i ≥ l.queue.size.toUInt64
  · have done : i.toNat = l.queue.size :=
      Nat.le_antisymm le (by rw [← len]; exact stop)
    refine ⟨l, .done done, ok, ⟨1, fun f => ?_⟩, scheduleStopCost, fun f => ?_⟩
    · rw [scheduleLoop]
      simp only [openschedule1, decide_eq_true stop]
      rfl
    · simp only [«$block_run_visits_1$fuel», «$block_run_visits_3$fuel», «$block_run_visits_2$fuel»,
        decide_eq_true stop]
      rfl
  have lt : i.toNat < l.queue.size := by rw [← len]; exact Nat.lt_of_not_le stop
  have advance : (inc i).toNat = i.toNat + 1 :=
    successor (show i < l.queue.size.toUInt64 from Nat.lt_of_not_le stop)
  obtain ⟨m, v, inputs, result, step, ready, run⟩ := scheduled_visit o ok (queue_read ok lt)
  obtain ⟨added, eq, _⟩ := step.prefixQueue
  have size := congrArg List.length eq
  simp only [Array.length_toList, List.length_append] at size
  obtain ⟨out, tail, final, rest⟩ := schedule_loop o (inc i) v ready (by omega)
  obtain ⟨a, ra, ca⟩ := Both.bound run
  obtain ⟨b, rb, cb⟩ := rest.bound
  let k := a + b
  refine ⟨out, .next lt advance inputs result step tail, final, ⟨k + 1, fun f => ?_⟩, k + scheduleStepCost, fun f => ?_⟩
  · have x := ra (f + k) (by unfold k; omega)
    rw [← Nat.add_assoc, scheduleLoop]
    simp only [openschedule1, decide_eq_false stop, x]
    exact rb (f + k) (by unfold k; omega)
  · have x := ca (f + k) (by unfold k; omega)
    rw [← Nat.add_assoc]
    simp only [«$block_run_visits_1$fuel», «$block_run_visits_4$fuel», «$block_run_visits_5$fuel»,
      decide_eq_false stop, x, Bind.bind, Option.bind]
    exact cb (f + k) (by unfold k; omega)
termination_by (visitDeficit l, l.queue.size - i.toNat)
decreasing_by
  rcases step.progress with ⟨same, queue, _⟩ | ⟨less, _⟩
  · rw [same, queue]
    exact Prod.Lex.right _ (by omega)
  · exact Prod.Lex.left _ _ less

theorem scheduled_visits (o : OtherOrders) (ok : ScheduleInputs l deps systems) :
    ∃ out, QueueVisits 0 l out ∧ ScheduleInputs out deps systems ∧
      Both (fun f => scheduleCode o f l) (fun f => «run_visits$fuel» f l) ((), out) := by
  obtain ⟨out, trace, final, ⟨k, run⟩, j, check⟩ := schedule_loop o 0 l ok (Nat.zero_le _)
  refine ⟨out, trace, final, ⟨k, fun f => run f⟩, j + scheduleEntryCost, fun f => ?_⟩
  rw [← Nat.add_assoc]
  exact check f

end

end

section


section

def FeatureSettled (l : L) (q : UInt64) := sbool l.reach q = true → equalFeatures l q
def CoveredQueue (l : L) (i : UInt64) :=
  ∀ q, q < l.np → q ∈ l.queue.toList.drop i.toNat ∨ FeatureSettled l q

variable {b v l w out : L} {p q i : UInt64} {m : Man}

theorem quiet_dispatch (sent : VisitDispatch b p m v l w)
    (inside : q < l.np) (quiet : ¬wakeFrom l m 0 q) (j : UInt64) (lj : j < l.nf) :
    rowBit w.frow l.nf q j = rowBit l.frow l.nf q j := by
  apply Bool.eq_iff_iff.mpr
  rw [dispatch_rows sent.steps inside lj]
  refine or_iff_left_of_imp ?_
  rintro ⟨k, lo, hi, enabled, route, member⟩
  cases off : rowBit l.frow l.nf q j with
  | true => rfl
  | false => exact False.elim (quiet ⟨k, lo, hi, enabled, route, .inr ⟨j, lj, member, off⟩⟩)

theorem queue_head (lt : i.toNat < l.queue.size) (advance : (inc i).toNat = i.toNat + 1) :
    l.queue.toList.drop i.toNat = sw l.queue i :: l.queue.toList.drop (inc i).toNat := by
  rw [advance, List.drop_eq_getElem_cons (by simp [lt]), word_read, Array.getElem?_eq_getElem lt]
  rfl

theorem queue_suffix (lt : i.toNat < l.queue.size) (advance : (inc i).toNat = i.toNat + 1)
    {added : List UInt64} (app : v.queue.toList = l.queue.toList ++ added) :
    v.queue.toList.drop (inc i).toNat = l.queue.toList.drop (inc i).toNat ++ added := by
  rw [app, List.drop_append_of_le_length (by rw [advance, Array.length_toList]; omega)]

theorem start_settles {changed : Bool} (ok : VisitInputs b p m) (start : VisitStart b p m changed v)
    (lq : q < b.np) (prior : p ≠ q → FeatureSettled b q)
    (hit : sbool v.reach q = true) (j : UInt64) (lj : j < b.nf) :
    rowBit v.frow b.nf q j = rowBit v.nrow b.nf q j := by
  obtain ⟨other, here⟩ := start_state start ok
  by_cases same : p = q
  · subst q
    exact (here j lj).symm
  · obtain ⟨saved, requested⟩ := other q j lq lj same
    rw [start_activated start, set_read _ _ _ _ (by rw [ok.reach]; exact ok.features.defaults.inside),
      ite_eq_right same] at hit
    rw [saved, requested]
    exact prior same hit j lj

end

end

section


section

variable {b v l w out : L} {p q i : UInt64} {m : Man}

theorem covered_next (lt : i.toNat < b.queue.size) (advance : (inc i).toNat = i.toNat + 1)
    (inputs : VisitInputs b (sw b.queue i) m)
    (result : VisitResult b (sw b.queue i) m out) (step : VisitStep b out m)
    (covered : CoveredQueue b i) : CoveredQueue out (inc i) := by
  intro q lq
  by_cases waiting : q ∈ out.queue.toList.drop (inc i).toNat
  · exact .inl waiting
  right
  have np : out.np = b.np := by rw [step.fixed.frame]; rfl
  have nf : out.nf = b.nf := by rw [step.fixed.frame]; rfl
  rw [np] at lq
  have prior : sw b.queue i ≠ q → FeatureSettled b q := by
    intro other
    rcases covered q lq with pending | done
    · rw [queue_head lt advance, List.mem_cons] at pending
      obtain ⟨added, app, _⟩ := step.prefixQueue
      rw [queue_suffix lt advance app] at waiting
      exact False.elim (waiting (List.mem_append_left _ (pending.resolve_left (Ne.symm other))))
    · exact done
  intro hit j lj
  rw [nf] at lj ⊢
  cases result with
  | cached start => exact start_settles inputs start lq prior hit j lj
  | @refreshed v l w out es start sent systems edges keys rows latest scratch caps features queue reach saved =>
    rw [reach] at hit
    rw [features, saved]
    have lqueue : l.queue = b.queue := by rw [sent.effects.frame, started_frame start]; rfl
    have lnp : l.np = b.np := by rw [sent.effects.frame, started_frame start]; rfl
    have lnf : l.nf = b.nf := by rw [sent.effects.frame, started_frame start]; rfl
    have inside : q < l.np := by rwa [lnp]
    obtain ⟨added, app, _, active⟩ := sent.queue
    rw [lqueue] at app
    rw [queue, queue_suffix lt advance app] at waiting
    have quiet : ¬ wakeFrom l m 0 q :=
      fun wake => waiting (List.mem_append_right _ ((active q inside).mpr wake))
    have same := quiet_dispatch sent inside quiet j (by rwa [lnf])
    rw [lnf] at same
    rw [same, sent.effects.frame]
    exact start_settles inputs start lq prior hit j lj

theorem queue_settled (run : QueueVisits i b out) (covered : CoveredQueue b i) :
    ∀ q, q < out.np → FeatureSettled out q := by
  induction run with
  | @done i l stop =>
    intro q lq
    rcases covered q lq with waiting | done
    · rw [List.drop_eq_nil_of_le (by rw [Array.length_toList, stop]; exact Nat.le_refl _)] at waiting
      contradiction
    · exact done
  | next lt advance inputs result step _ ih => exact ih (covered_next lt advance inputs result step covered)

theorem visit_reaches (inputs : VisitInputs b p m) (result : VisitResult b p m out) (q : UInt64) :
    sbool out.reach q = true ↔ sbool b.reach q = true ∨ q = p := by
  have frame : out.reach = (setb b.reach p true).2 := by
    cases result with
    | cached start => exact start_activated start
    | refreshed start _ _ _ _ _ _ _ _ _ _ reach _ => exact reach.trans (start_activated start)
  rw [frame, set_read _ _ _ _ (by rw [inputs.reach]; exact inputs.features.defaults.inside)]
  by_cases eq : p = q <;> simp [eq, Ne.symm]

end

end

section


section

variable {b v out : L} {i : UInt64} {deps systems : Nat}

theorem queue_extension (run : QueueVisits i b out) :
    ∃ suffix, out.queue.toList = b.queue.toList ++ suffix := by
  induction run with
  | done => exact ⟨[], by simp⟩
  | next _ _ _ _ step _ ih =>
    obtain ⟨left, prefixEq, _⟩ := step.prefixQueue
    obtain ⟨right, tailEq⟩ := ih
    exact ⟨left ++ right, by rw [tailEq, prefixEq, List.append_assoc]⟩

theorem queue_reaches (run : QueueVisits i b out) (q : UInt64) :
    sbool out.reach q = true ↔ sbool b.reach q = true ∨ q ∈ out.queue.toList.drop i.toNat := by
  induction run with
  | @done i l stop =>
    rw [List.drop_eq_nil_of_le (by rw [Array.length_toList, stop]; exact Nat.le_refl _)]
    simp
  | @next i l v out m lt advance inputs result step tail ih =>
    obtain ⟨suffix, extension⟩ := queue_extension (QueueVisits.next lt advance inputs result step tail)
    rw [ih, visit_reaches inputs result, queue_suffix lt advance extension, extension,
      List.drop_append_of_le_length (by rw [Array.length_toList]; omega),
      queue_head lt advance, List.cons_append, List.mem_cons, or_assoc]

theorem queue_cost (run : QueueVisits i b out) (ok : ScheduleInputs b deps systems) :
    out.queue.size + visitDeficit out * deps ≤ b.queue.size + visitDeficit b * deps := by
  induction run with
  | done => exact Nat.le_refl _
  | @next i l v out m lt advance inputs result step tail ih =>
    obtain ⟨row, okRow, d, s, _⟩ := ok.packageAt _ (queue_read ok lt)
    have first : man l (sw l.psel (sw l.queue i)) = m := manifest_read rfl inputs.selected
    have second : man l (sw l.psel (sw l.queue i)) = row := manifest_read rfl okRow.selected
    have same := first.symm.trans second
    rw [← same] at d s
    refine Nat.le_trans (ih (next_schedule ok step d s)) ?_
    rcases step.progress with ⟨eq, queue, _⟩ | ⟨less, len, _⟩
    · rw [eq, queue]
      exact Nat.le_refl _
    · have bound := Nat.mul_le_mul_right deps (show visitDeficit v + 1 ≤ visitDeficit l from less)
      rw [Nat.succ_mul] at bound
      omega

theorem schedule_complete (o : OtherOrders) (ok : ScheduleInputs b deps systems)
    (fresh : ∀ q, sbool b.reach q = false) :
    ∃ out, QueueVisits 0 b out ∧ ScheduleInputs out deps systems ∧
      (∀ q, sbool out.reach q = true ↔ q ∈ out.queue.toList) ∧
      (∀ q, q < out.np → sbool out.reach q = true → equalFeatures out q) ∧
      out.queue.size ≤ b.queue.size + visitDeficit b * deps ∧
      Both (fun f => scheduleCode o f b) (fun f => «run_visits$fuel» f b) ((), out) := by
  obtain ⟨out, trace, ready, ran⟩ := scheduled_visits o ok
  refine ⟨out, trace, ready, fun q => ?_, queue_settled trace ?_, ?_, ran⟩
  · simpa [fresh] using queue_reaches trace q
  · exact fun q _ => .inr (fun hit => False.elim (Bool.noConfusion ((fresh q).symm.trans hit)))
  · exact Nat.le_trans (Nat.le_add_right _ _) (queue_cost trace ok)

end

-- The cursor in a previous row need not point into the live prefix of
-- the next row. Each refresh appends a new suffix and replaces one row.
section

variable {b v l w out : L} {m : Man} {p q i j : UInt64} {es : List SEdge}

theorem stored_span (nodes : NodeSpace b) (inside : p < b.np) :
    sw b.nfirst (spanCell p 0) = dependencyStart b p ∧
    sw b.nfirst (spanCell p 1) = degree b p := by
  rw [word_read, word_read, spanCell, spanCell,
    (cell_exact nodes.fits inside (by decide : (0 : UInt64) < nodeStride)).1,
    (cell_exact nodes.fits inside (by decide : (1 : UInt64) < nodeStride)).1]
  simp only [UInt64.toNat_zero, UInt64.toNat_one, Nat.add_zero, dependencyStart, degree, and_self]

theorem kept_span (fixed : ScheduleFixed b out) (nodes : NodeSpace b)
    (rows : VisitRows b p l m es out) (inside : q < b.np) (diff : p ≠ q) :
    dependencyStart out q = dependencyStart b q ∧ degree out q = degree b q := by
  have np : out.np = b.np := by rw [fixed.frame]; rfl
  obtain ⟨a, n⟩ := stored_span fixed.nodes (p := q) (by rwa [np])
  rw [← a, ← n, rows.earlier q 0 inside diff (by decide), rows.earlier q 1 inside diff (by decide)]
  exact stored_span nodes inside

theorem installed_span (fixed : ScheduleFixed b out) (rows : VisitRows b p l m es out)
    (inside : p < b.np) :
    (dependencyStart out p).toNat = b.ea.size ∧ (degree out p).toNat = (liveIndices l m 0).length := by
  have np : out.np = b.np := by rw [fixed.frame]; rfl
  obtain ⟨a, n⟩ := stored_span fixed.nodes (p := p) (by rwa [np])
  rw [first_cell] at a
  rw [← a, ← n]
  exact ⟨rows.position, rows.length⟩

theorem slot_growth (fixed : ScheduleFixed b out) (nodes : NodeSpace b)
    (rows : VisitRows b p l m es out) (n : Nat) (bound : n ≤ b.np.toNat) :
    slots out n ≤ slots b n + if p.toNat < n then (degree out p).toNat else 0 := by
  induction n with
  | zero => simp [slots]
  | succ n ih =>
    have inside : n.toUInt64 < b.np := by
      rw [UInt64.lt_iff_toNat_lt, UInt64.toNat_ofNat_of_lt' (Nat.lt_trans bound b.np.toNat_lt)]
      exact bound
    have prev := ih (by omega)
    rw [slots, slots, rows.flags _ inside]
    by_cases same : p = n.toUInt64
    · have pos : p.toNat = n := by
        rw [same, UInt64.toNat_ofNat_of_lt' (Nat.lt_trans bound b.np.toNat_lt)]
      rw [ite_eq_right (show ¬p.toNat < n by omega), Nat.add_zero] at prev
      rw [ite_eq_left same, ite_eq_left rfl, ← same, ite_eq_left (show p.toNat < n + 1 by omega)]
      omega
    · have eq : (p.toNat < n + 1) = (p.toNat < n) := by
        have ne : p.toNat ≠ n := by
          intro h
          apply same
          rw [← h]
          exact UInt64.ofNat_toNat.symm
        apply propext
        omega
      rw [ite_eq_right same, (kept_span fixed nodes rows inside same).2]
      simp only [eq]
      omega

theorem live_source {i k : UInt64} (hit : k ∈ liveIndices l m i) :
    ∃ r, r < m.dep_n ∧ k = depIndex m r := by
  by_cases lt : i < m.dep_n
  · have before : i.toNat < m.dep_n.toNat := lt
    rw [liveIndices.eq_def, ite_eq_left lt] at hit
    dsimp only at hit
    split at hit
    · rcases List.mem_cons.mp hit with same | rest
      · exact ⟨i, lt, same⟩
      · exact live_source rest
    · exact live_source hit
  · rw [liveIndices.eq_def, ite_eq_right lt] at hit
    contradiction
termination_by m.dep_n.toNat - i.toNat
decreasing_by all_goals rw [successor lt]; omega

end

section

variable {b l v out : L} {m : Man} {p q i j : UInt64} {es : List SEdge}

-- Input spans are decoded offsets. They are checked independently of which
-- optional dependencies the scheduler eventually activates.
def DecodedEdges (b : L) :=
  ∀ p m, p < b.np → Selected b p m → ∀ i, i < m.dep_n →
    ∃ d : Dep, m.dep_at.toNat + i.toNat < UInt64.size ∧
      b.deps[m.dep_at.toNat + i.toNat]? = some d ∧
      d.name.toNat < b.pof.size ∧ ValidSpan b (budgetSpan d)

structure RetainedEdges (b : L) : Prop where
  runs : slots b b.np.toNat ≤ b.ea.size
  links : ∀ q j, active b q → j < degree b q →
    ∃ d, Slot b q j d ∧ d.name.toNat < b.pof.size ∧ ValidSpan b (budgetSpan d)

theorem decoded_next (fixed : ScheduleFixed b out) (ok : DecodedEdges b) : DecodedEdges out := by
  rw [fixed.frame]
  intro q row inside selected k lk
  obtain ⟨d, fit, item, name, span⟩ := ok q row inside selected k lk
  exact ⟨d, fit, item, name, ⟨span.extent, span.limit, span.targets⟩⟩

theorem refresh_links (fixed : ScheduleFixed b out) (nodes : NodeSpace b)
    (old : RetainedEdges b) (ok : DecodedEdges b) (inputs : VisitInputs b p m)
    (rows : VisitRows b p l m es out) (live : active out q) (index : j < degree out q) :
    ∃ d, Slot out q j d ∧ d.name.toNat < out.pof.size ∧ ValidSpan out (budgetSpan d) := by
  have np : out.np = b.np := by rw [fixed.frame]; rfl
  have inside : q < b.np := np ▸ live.1
  have data : out.deps = b.deps := by rw [fixed.frame]; rfl
  by_cases same : p = q
  · subst q
    obtain ⟨start, width⟩ := installed_span fixed rows inside
    have bound : j.toNat < (liveIndices l m 0).length := by rw [← width]; exact index
    let k := (liveIndices l m 0)[j.toNat]
    have get : out.ea[(dependencyStart out p).toNat + j.toNat]? = some k := by
      rw [start, ← Array.getElem?_toList, rows.dependencies,
        List.getElem?_append_right (by simp), Array.length_toList, Nat.add_sub_cancel_left]
      exact List.getElem?_eq_getElem bound
    obtain ⟨r, lt, eq⟩ := live_source (show k ∈ liveIndices l m 0 from List.getElem_mem bound)
    obtain ⟨d, fit, item, name, span⟩ := ok p m inside inputs.selected r lt
    have pos : k.toNat = m.dep_at.toNat + r.toNat := by
      rw [eq]
      change (m.dep_at + r).toNat = _
      rw [UInt64.toNat_add, Nat.mod_eq_of_lt fit]
    refine ⟨d, ⟨k, get, by rw [data, pos, item]⟩, ?_⟩
    rw [fixed.frame]
    exact ⟨name, ⟨span.extent, span.limit, span.targets⟩⟩
  · obtain ⟨start, width⟩ := kept_span fixed nodes rows inside same
    rw [width] at index
    have flag := live.2
    rw [rows.flags q inside, ite_eq_right same] at flag
    obtain ⟨d, ⟨k, get, item⟩, name, span⟩ := old.links q j ⟨inside, flag⟩ index
    have bound := (Array.getElem?_eq_some_iff.mp get).choose
    refine ⟨d, ⟨k, ?_, by rw [data, item]⟩, ?_⟩
    · rw [start, ← Array.getElem?_toList, rows.dependencies,
        List.getElem?_append_left (by rwa [Array.length_toList]), Array.getElem?_toList, get]
    · rw [fixed.frame]
      exact ⟨name, ⟨span.extent, span.limit, span.targets⟩⟩

theorem retained_next (fixed : ScheduleFixed b out) (nodes : NodeSpace b)
    (old : RetainedEdges b) (ok : DecodedEdges b) (inputs : VisitInputs b p m)
    (result : VisitResult b p m out) : RetainedEdges out := by
  cases result with
  | cached start =>
    obtain ⟨_, frame, _⟩ := cached_frame start
    rw [frame]
    refine ⟨?_, ?_⟩
    · have sum (n : Nat) : slots { visitReached b p with
          pool := out.pool, diags := out.diags, frow := out.frow, work := out.work } n = slots b n := by
        induction n with
        | zero => rfl
        | succ n ih => rw [slots, slots, ih]; rfl
      rw [sum]
      exact old.runs
    · intro q j live index
      obtain ⟨d, item, name, span⟩ := old.links q j live index
      exact ⟨d, item, name, ⟨span.extent, span.limit, span.targets⟩⟩
  | @refreshed _ _ _ out _ _ _ _ _ _ rows _ _ _ _ _ _ _ =>
    refine ⟨?_, fun _ _ => refresh_links fixed nodes old ok inputs rows⟩
    have inside := inputs.features.defaults.inside
    have limit := slot_growth fixed nodes rows b.np.toNat (Nat.le_refl _)
    have np : out.np = b.np := by rw [fixed.frame]; rfl
    have len := congrArg List.length rows.dependencies
    simp only [Array.length_toList, List.length_append] at len
    rw [ite_eq_left (show p.toNat < b.np.toNat from inside), (installed_span fixed rows inside).2] at limit
    rw [np, len]
    exact Nat.le_trans limit (Nat.add_le_add_right old.runs _)

end

section

variable {b out : L} {i : UInt64} {deps systems : Nat}

structure BeforeVisits (b : L) : Prop where
  decoded : DecodedEdges b
  capacity : budget b < UInt64.size
  rows : b.rrow.size = b.np.toNat * b.nc.toNat
  flags : b.queued.size = b.np.toNat
  clear : ∀ q, q < b.np → sbool b.queued q = false
  scratch : Scratch b

theorem before_next (fixed : ScheduleFixed b out) (ready : BeforeVisits b) : BeforeVisits out := by
  refine ⟨decoded_next fixed ready.decoded, ?_, ?_, ?_, ?_, ?_⟩
  · rw [fixed.frame]
    exact ready.capacity
  · rw [fixed.rrow, fixed.frame]
    exact ready.rows
  · rw [fixed.frame]
    exact ready.flags
  · rw [fixed.frame]
    exact ready.clear
  · rw [fixed.frame]
    exact ⟨ready.scratch.empty, ready.scratch.limit, ready.scratch.columns⟩

theorem retained_initial (ok : ScheduleInputs b deps systems) (fresh : ∀ q, sbool b.reach q = false) :
    RetainedEdges b := by
  have off (q : UInt64) (inside : q < b.np) : sbool b.hasn q = false :=
    (ok.saved.flags q inside).trans (fresh q)
  have noSlots (n : Nat) (bound : n ≤ b.np.toNat) : slots b n = 0 := by
    induction n with
    | zero => rfl
    | succ n ih =>
      have inside : n.toUInt64 < b.np := by
        rw [UInt64.lt_iff_toNat_lt, UInt64.toNat_ofNat_of_lt' (Nat.lt_trans bound b.np.toNat_lt)]
        exact bound
      rw [slots, ih (by omega), off n.toUInt64 inside]
      rfl
  refine ⟨by rw [noSlots _ (Nat.le_refl _)]; exact Nat.zero_le _, ?_⟩
  intro q _ live _
  exact False.elim (Bool.noConfusion ((off q live.1).symm.trans live.2))

theorem retained_queue (run : QueueVisits i b out) (ok : ScheduleInputs b deps systems)
    (ready : BeforeVisits b) (old : RetainedEdges b) : BeforeVisits out ∧ RetainedEdges out := by
  induction run with
  | done => exact ⟨ready, old⟩
  | @next i l v out m lt advance inputs result step tail ih =>
    obtain ⟨row, okRow, d, s, _⟩ := ok.packageAt _ (queue_read ok lt)
    have first : man l (sw l.psel (sw l.queue i)) = m := manifest_read rfl inputs.selected
    have second : man l (sw l.psel (sw l.queue i)) = row := manifest_read rfl okRow.selected
    rw [← first.symm.trans second] at d s
    exact ih (next_schedule ok step d s) (before_next step.fixed ready)
      (retained_next step.fixed ok.nodes old ready.decoded inputs result)

theorem retained_table (ok : ScheduleInputs b deps systems) (edges : RetainedEdges b) : Table b := by
  refine ⟨ok.nodes.flags, ok.nodes.layout, ?_, edges.runs, ?_, ?_⟩
  · rw [ok.nodes.layout]; exact ok.nodes.fits
  · exact Nat.lt_of_le_of_lt (Nat.le_add_right _ _) ok.edgeRoom
  intro p j live index
  obtain ⟨d, slot, name, _⟩ := edges.links p j live index
  exact ⟨d, slot, name⟩

theorem retained_declarations (ok : ScheduleInputs b deps systems) (ready : BeforeVisits b)
    (edges : RetainedEdges b) : Declarations b := by
  refine ⟨retained_table ok edges, ready.capacity, ready.rows, ready.flags, fun p h => ready.clear p h.1,
    ready.scratch, ?_, ?_, ?_⟩
  · intro p live
    obtain ⟨m, inputs, _⟩ := ok.packageAt p live.1
    exact ⟨m, inputs.selected⟩
  · intro p m live selected
    obtain ⟨row, inputs, _⟩ := ok.packageAt p live.1
    have first : man b (sw b.psel p) = m := manifest_read rfl selected
    have second : man b (sw b.psel p) = row := manifest_read rfl inputs.selected
    rw [first.symm.trans second]
    exact inputs.rows.ceiling.packed
  · intro p q j d link
    obtain ⟨item, ⟨idx, get, found⟩, _, span⟩ := edges.links p j link.1 link.2.2.1
    obtain ⟨k, eq, read⟩ := link.2.2.2.1
    have same := Option.some.inj (get.symm.trans eq)
    subst k
    rw [← Option.some.inj (found.symm.trans read)]
    exact span

theorem scheduled_graph (o : OtherOrders) (ok : ScheduleInputs b deps systems)
    (fresh : ∀ q, sbool b.reach q = false) (ready : BeforeVisits b) :
    ∃ out, QueueVisits 0 b out ∧ Declarations out ∧
      (∀ p q, (p,q) ∈ edges out ↔ outgoing out p q) ∧
      (∀ q, sbool out.reach q = true ↔ q ∈ out.queue.toList) ∧
      (∀ q, q < out.np → sbool out.reach q = true → equalFeatures out q) ∧
      Both (fun f => scheduleCode o f b) (fun f => «run_visits$fuel» f b) ((), out) := by
  obtain ⟨v, run, final, reaches, settled, _, code⟩ := schedule_complete o ok fresh
  obtain ⟨room, kept⟩ := retained_queue run ok ready (retained_initial ok fresh)
  have graph := retained_declarations final room kept
  exact ⟨v, run, graph, actual_edges graph.table, reaches, settled, code⟩

end

-- The two calls at the end of solve share one input state and a common
-- sufficient fuel bound. The second call sees the first call's output.
theorem scheduled_snapshot {b : L} {deps systems : Nat} (o : OtherOrders) (da : UInt64)
    (ok : ScheduleInputs b deps systems) (fresh : ∀ q, sbool b.reach q = false)
    (ready : BeforeVisits b) (space : roomForNodes b)
    (room : ∀ v, Both (fun f => scheduleCode o f b) (fun f => «run_visits$fuel» f b) ((), v) →
      da.toNat ≤ v.diags.size ∧ reportRoom v da) :
    ∃ v added out s, QueueVisits 0 b v ∧ Declarations v ∧
      (∀ p q, (p,q) ∈ edges v ↔ outgoing v p q) ∧
      (∀ q, sbool v.reach q = true ↔ q ∈ v.queue.toList) ∧
      (∀ q, q < v.np → sbool v.reach q = true → equalFeatures v q) ∧
      produced v added ∧ warningCoverage v added ∧ exactSnapshot v out ∧
      out.snaps = v.snaps.push s ∧ s.diag_at = da ∧
      (s.graph = true ↔ v.diags.toList.drop da.toNat = [] ∧ added = []) ∧
      (noEscalation (shownDiags out s) ↔ noEscalation (v.diags.toList.drop da.toNat) ∧
        ∃ solution, ReleaseContract.Checked (declarationGraph v) solution) ∧
      Both (fun f => runComplete o f (scheduleCode o f b).2 da)
        (fun f => («run_visits$fuel» (m := Option) f b).bind (fun r => «complete_snapshot$fuel» f r.2 da))
        ((), out) := by
  obtain ⟨v, trace, valid, graph, reaches, settled, visit⟩ := scheduled_graph o ok fresh ready
  have preserved {i : UInt64} {l out : L} (run : QueueVisits i l out)
      (fits : roomForNodes l) : roomForNodes out := by
    induction run with
    | done => exact fits
    | next _ _ _ _ step _ ih =>
      apply ih
      rw [step.fixed.frame]
      exact fits
  have nodes := preserved trace space
  obtain ⟨start, reportsFit⟩ := room v visit
  obtain ⟨added, out, s, reports, _, warnings, complete, snapshot, saved, offset, _, _, present, decision⟩ :=
    checked_complete valid nodes o da start reportsFit
  obtain ⟨i, ri, ci⟩ := visit.bound
  obtain ⟨j, rj, cj⟩ := complete.bound
  let k := i + j
  refine ⟨v, added, out, s, trace, valid, graph, reaches, settled, reports, warnings, snapshot,
    saved, offset, present, decision, ⟨k, fun f => ?_⟩, k, fun f => ?_⟩
  · rw [ri (f + k) (by unfold k; omega)]
    exact rj _ (by unfold k; omega)
  · rw [ci (f + k) (by unfold k; omega)]
    exact cj _ (by unfold k; omega)

end

end Vesper.LoomCorrespondence
