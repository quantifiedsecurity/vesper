import Std

namespace Vesper.ScopedMemory

-- Every byte of a lowered access must lie in a granted half-open interval.
-- Worker logs record byte loads in reverse program order.
structure Loan where
  start : Nat
  stop : Nat
  mutable : Bool

inductive Op where
  | load (address : Nat)
  | store (address : Nat) (byte : UInt8)

def Op.address : Op → Nat
  | .load a | .store a _ => a

def Op.writes : Op → Bool
  | .load _ => false
  | .store _ _ => true

def Allows (l : Loan) (op : Op) : Prop :=
  l.start ≤ op.address ∧ op.address < l.stop ∧ (op.writes → l.mutable)

def Separate (l r : Loan) : Prop :=
  l.stop ≤ r.start ∨ r.stop ≤ l.start ∨ (l.mutable = false ∧ r.mutable = false)

def Independent (x y : Op) : Prop :=
  x.address ≠ y.address ∨ (x.writes = false ∧ y.writes = false)

theorem separate_bytes {l r : Loan} {x y : Op}
    (ok : Separate l r) (hx : Allows l x) (hy : Allows r y) :
    Independent x y := by
  rcases hx with ⟨lx, ux, ax⟩
  rcases hy with ⟨ly, uy, ay⟩
  rcases ok with h | h | ⟨a,b⟩
  · left; omega
  · left; omega
  · right
    simp [a, b] at ax ay
    exact ⟨ax, ay⟩

structure State where
  mem : Nat → UInt8
  left : List UInt8
  right : List UInt8

def step (left : Bool) (op : Op) (s : State) : State :=
  match op with
  | .load a =>
    if left then {s with left := s.mem a :: s.left}
    else {s with right := s.mem a :: s.right}
  | .store a b => {s with mem := fun i => if i = a then b else s.mem i}

theorem diamond (x y : Op) (s : State) (safe : Independent x y) :
    step false y (step true x s) = step true x (step false y s) := by
  cases x <;> cases y <;> simp [Independent, Op.address, Op.writes] at safe
  · rfl
  · simp [step, safe]
  · simp [step, Ne.symm safe]
  · simp [step]
    funext i
    split <;> split <;> first | rfl | grind

def Safe (xs ys : List Op) : Prop := ∀ x ∈ xs, ∀ y ∈ ys, Independent x y

theorem covered {xs ys : List Op} {ls rs : List Loan}
    (left : ∀ x ∈ xs, ∃ l ∈ ls, Allows l x)
    (right : ∀ y ∈ ys, ∃ r ∈ rs, Allows r y)
    (checks : ∀ l ∈ ls, ∀ r ∈ rs, Separate l r) : Safe xs ys := by
  intro x hx y hy
  obtain ⟨l, hl, a⟩ := left x hx
  obtain ⟨r, hr, b⟩ := right y hy
  exact separate_bytes (checks l hl r hr) a b

def run (left : Bool) (ops : List Op) (s : State) : State :=
  ops.foldl (fun st op => step left op st) s

inductive Schedule : List Op → List Op → State → State → Prop
  | done : Schedule [] [] s s
  | left : Schedule xs ys (step true x s) t → Schedule (x :: xs) ys s t
  | right : Schedule xs ys (step false y s) t → Schedule xs (y :: ys) s t

theorem commute (xs : List Op) (y : Op) (s : State)
    (ok : ∀ x ∈ xs, Independent x y) :
    run true xs (step false y s) = step false y (run true xs s) := by
  induction xs generalizing s with
  | nil => rfl
  | cons x xs ih =>
    change run true xs (step true x (step false y s)) =
      step false y (run true xs (step true x s))
    rw [← diamond x y s (ok x (by simp))]
    exact ih _ (fun z hz => ok z (by simp [hz]))

theorem serializable {xs ys : List Op} {s t : State}
    (trace : Schedule xs ys s t) (ok : Safe xs ys) :
    t = run false ys (run true xs s) := by
  induction trace with
  | done => rfl
  | left _ ih => exact ih (fun x hx => ok x (by simp [hx]))
  | @right xs ys y s t _ ih =>
    rw [ih (fun x hx z hz => ok x hx z (by simp [hz]))]
    rw [commute xs y s (fun x hx => ok x hx y (by simp))]
    rfl

-- Facts refer to binding indices, so shadowing a name cannot alter a
-- path. The interpretation below is valid for one control-flow branch.
abbrev Facts := Nat → Nat → Prop

inductive Path (facts : Facts) : Nat → Nat → Prop
  | refl (i) : Path facts i i
  | next {i j k} : Path facts i j → facts j k → Path facts i k

def Holds (facts : Facts) (value : Nat → Nat) : Prop :=
  ∀ i j, facts i j → value i ≤ value j

theorem path_order {facts : Facts} {value : Nat → Nat} (h : Holds facts value)
    {i j : Nat} (p : Path facts i j) : value i ≤ value j := by
  induction p with
  | refl => exact Nat.le_refl _
  | next _ edge ih => exact Nat.le_trans ih (h _ _ edge)

-- A join may keep any ordering established on both predecessors. It
-- cannot assume the particular comparison that selected one branch.
theorem joined_order {l r : Facts} {value : Nat → Nat}
    (incoming : Holds l value ∨ Holds r value) :
    Holds (fun i j => Path l i j ∧ Path r i j) value := by
  intro i j h
  exact incoming.elim (fun a => path_order a h.1) (fun b => path_order b h.2)

-- Intervals share an allocation base and element stride. Natural-number
-- byte arithmetic requires a separate address bound on the target.
def slice (base stride lo hi : Nat) : Loan :=
  ⟨base + lo * stride, base + hi * stride, true⟩

theorem split_access {facts : Facts} {value : Nat → Nat}
    (h : Holds facts value) {i j : Nat} (p : Path facts i j)
    (base stride lo hi : Nat) {x y : Op}
    (left : Allows (slice base stride lo (value i)) x)
    (right : Allows (slice base stride (value j) hi) y) :
    Independent x y := by
  apply separate_bytes _ left right
  exact Or.inl (Nat.add_le_add_left (Nat.mul_le_mul_right stride (path_order h p)) base)

-- The compiler may retain a consequence reached by a different path on
-- each incoming edge. Only the taken predecessor needs to hold at run time.
def Common (incoming : List Facts) : Facts :=
  fun i j => ∀ branch ∈ incoming, Path branch i j

theorem common_order {incoming : List Facts} {value : Nat → Nat}
    (entry : ∃ branch ∈ incoming, Holds branch value) : Holds (Common incoming) value := by
  obtain ⟨branch, member, holds⟩ := entry
  exact fun i j path => path_order holds (path branch member)

variable {w : Nat}

-- Each byte uses the target's actual modular multiply and adds. An
-- exclusive upper bound may be exactly 2^w because it is never accessed.
def address (base stride index byte : BitVec w) : BitVec w :=
  base + index * stride + byte

theorem address_exact (base stride index byte : BitVec w) :
    (address base stride index byte).toNat =
      base.toNat + index.toNat * stride.toNat + byte.toNat ↔
      base.toNat + index.toNat * stride.toNat + byte.toNat < 2 ^ w := by
  constructor
  · intro exactAddr
    rw [← exactAddr]
    exact BitVec.isLt _
  · intro fits
    rw [address, BitVec.toNat_add, BitVec.toNat_add, BitVec.toNat_mul,
      Nat.add_mod_mod, Nat.mod_add_mod, Nat.mod_eq_of_lt fits]

-- The index and byte are the operands of an actual access, not the
-- endpoints of a machine interval that may have wrapped.
def InSlice (base stride : BitVec w) (lo hi : Nat) (op : Op) : Prop :=
  ∃ index byte : BitVec w, lo ≤ index.toNat ∧ index.toNat < hi ∧
    byte.toNat < stride.toNat ∧ op.address = (address base stride index byte).toNat

theorem byte_covered {base stride : BitVec w} {lo hi : Nat} {op : Op}
    (fits : base.toNat + hi * stride.toNat ≤ 2 ^ w)
    (access : InSlice base stride lo hi op) :
    Allows (slice base.toNat stride.toNat lo hi) op := by
  obtain ⟨index, byte, lower, upper, offset, atByte⟩ := access
  have low := Nat.mul_le_mul_right stride.toNat lower
  have high := Nat.mul_le_mul_right stride.toNat (Nat.succ_le_of_lt upper)
  rw [Nat.succ_mul] at high
  rw [(address_exact ..).mpr (by omega)] at atByte
  simp only [Allows, slice, atByte]
  exact ⟨by omega, by omega, fun _ => trivial⟩

/-- Each offset is the lower endpoint of an enclosing slice, innermost
first. The translated endpoints are machine words, but the sums and the
allocation bound are computed over naturals before any truncation. -/
def SliceByte (base stride : BitVec w) (parents : List UInt64) (a b : UInt64) (op : Op) : Prop :=
  ∃ lo hi : UInt64,
    lo.toNat = a.toNat + (parents.map UInt64.toNat).sum ∧
    hi.toNat = b.toNat + (parents.map UInt64.toNat).sum ∧
    base.toNat + hi.toNat * stride.toNat ≤ 2 ^ w ∧
    InSlice base stride lo.toNat hi.toNat op

theorem SliceByte.apart {base stride : BitVec w} {xs ys : List UInt64}
    {a b c d : UInt64} {x y : Op}
    (left : SliceByte base stride xs a b x) (right : SliceByte base stride ys c d y)
    (disjoint : ∀ lo hi first last index : UInt64,
      lo.toNat = a.toNat + (xs.map UInt64.toNat).sum →
      hi.toNat = b.toNat + (xs.map UInt64.toNat).sum →
      first.toNat = c.toNat + (ys.map UInt64.toNat).sum →
      last.toNat = d.toNat + (ys.map UInt64.toNat).sum →
      lo ≤ index ∧ index < hi → ¬ (first ≤ index ∧ index < last)) :
    x.address ≠ y.address := by
  obtain ⟨lo, hi, sl, sh, fit, access⟩ := left
  obtain ⟨first, last, tl, th, room, other⟩ := right
  obtain ⟨lx, hx, _⟩ := byte_covered fit access
  obtain ⟨ly, hy, _⟩ := byte_covered room other
  simp only [slice] at lx hx ly hy
  intro eq
  have lower (i j : UInt64) (p : base.toNat + i.toNat * stride.toNat ≤ x.address)
      (q : x.address < base.toNat + j.toNat * stride.toNat) : i < j := by
    apply UInt64.lt_iff_toNat_lt.mpr
    apply Nat.lt_of_not_le
    intro bad
    have le := Nat.mul_le_mul_right stride.toNat bad
    omega
  rw [← eq] at ly hy
  rcases UInt64.le_total lo first with h | h
  · exact disjoint lo hi first last first sl sh tl th ⟨h, lower _ _ ly hx⟩
      ⟨UInt64.le_refl _, lower _ _ ly hy⟩
  · exact disjoint lo hi first last lo sl sh tl th ⟨UInt64.le_refl _, lower _ _ lx hx⟩
      ⟨h, lower _ _ lx hy⟩

theorem inSlice_offset {base stride : BitVec w} {lo hi : Nat} {op : Op}
    (fits : base.toNat + hi * stride.toNat ≤ 2 ^ w)
    (access : InSlice base stride lo hi op) :
    ∃ index byte : Nat, lo ≤ index ∧ index < hi ∧ byte < stride.toNat ∧
      base.toNat + (index * stride.toNat + byte) < 2 ^ w ∧
      op.address = (base + BitVec.ofNat w (index * stride.toNat + byte)).toNat := by
  obtain ⟨index, byte, lower, upper, offset, atByte⟩ := access
  have high := Nat.mul_le_mul_right stride.toNat (Nat.succ_le_of_lt upper)
  rw [Nat.succ_mul] at high
  have exact : base.toNat + (index.toNat * stride.toNat + byte.toNat) < 2 ^ w := by omega
  have atNat : (address base stride index byte).toNat =
      base.toNat + index.toNat * stride.toNat + byte.toNat :=
    (address_exact base stride index byte).mpr (by omega)
  refine ⟨index.toNat, byte.toNat, lower, upper, offset, exact, ?_⟩
  rw [atByte, atNat, BitVec.toNat_add, BitVec.toNat_ofNat,
    Nat.mod_eq_of_lt (show index.toNat * stride.toNat + byte.toNat < 2 ^ w by omega),
    Nat.mod_eq_of_lt exact]
  omega

theorem machine_serializable {base stride : BitVec w} {lo hi i j : Nat}
    {incoming : List Facts} {value : Nat → Nat} {xs ys : List Op} {s t : State}
    (entry : ∃ branch ∈ incoming, Holds branch value)
    (cuts : Common incoming i j) (upper : value j ≤ hi)
    (fits : base.toNat + hi * stride.toNat ≤ 2 ^ w)
    (left : ∀ x ∈ xs, InSlice base stride lo (value i) x)
    (right : ∀ y ∈ ys, InSlice base stride (value j) hi y)
    (trace : Schedule xs ys s t) : t = run false ys (run true xs s) := by
  have order := common_order entry i j cuts
  have indices := Nat.mul_le_mul_right stride.toNat (Nat.le_trans order upper)
  have fitsLeft : base.toNat + value i * stride.toNat ≤ 2 ^ w := by omega
  apply serializable trace
  intro x hx y hy
  exact separate_bytes
    (.inl (Nat.add_le_add_left (Nat.mul_le_mul_right stride.toNat order) base.toNat))
    (byte_covered fitsLeft (left x hx)) (byte_covered fits (right y hy))

-- A large enough stride-index product can alias distinct elements on
-- every target with at least two address bits.
theorem unbounded_alias (w : Nat) :
    ∃ i j : BitVec (w + 2), i.toNat < j.toNat ∧ address 0 2 i 0 = address 0 2 j 0 := by
  let j := BitVec.ofNat (w + 2) (2 ^ (w + 1))
  have pos : 0 < 2 ^ (w + 1) := Nat.two_pow_pos _
  have top : 2 ^ (w + 2) = 2 ^ (w + 1) * 2 := Nat.pow_succ _ _
  have exactJ : j.toNat = 2 ^ (w + 1) := Nat.mod_eq_of_lt (by omega)
  refine ⟨0, j, by simpa [exactJ] using pos, ?_⟩
  apply BitVec.eq_of_toNat_eq
  have two : (2 : BitVec (w + 2)).toNat = 2 := by
    have prev : 2 ≤ 2 ^ (w + 1) := by
      rw [Nat.pow_succ]
      have := Nat.two_pow_pos w
      omega
    change 2 % 2 ^ (w + 2) = 2
    exact Nat.mod_eq_of_lt (by omega)
  simp only [address, BitVec.toNat_add, BitVec.toNat_mul, exactJ, two]
  rw [← top]
  simp

-- A worker's next address, stored byte and control state may all depend
-- on earlier reads. Only the schedule, not the access trace, is supplied.
-- Worker identities need not be finite. Private state can include a log
-- and a program counter, and the grant sets may overlap for readers.
namespace Workers

variable {ι L : Type} [DecidableEq ι]

structure World (ι L : Type) where
  locals : ι → L
  bytes : Nat → UInt8

structure Code (ι L : Type) where
  issue : ι → L → Op
  resume : ι → L → Option UInt8 → L

abbrev Grants (ι : Type) := ι → Loan → Prop

def apart (g : Grants ι) : Prop :=
  ∀ i j, i ≠ j → ∀ l, g i l → ∀ r, g j r → Separate l r

def visible (g : Grants ι) (i : ι) (a : Nat) : Prop :=
  ∃ l, g i l ∧ Allows l (.load a)

def agrees (g : Grants ι) (i : ι) (s t : World ι L) : Prop :=
  s.locals i = t.locals i ∧ ∀ a, visible g i a → s.bytes a = t.bytes a

variable (c : Code ι L) (g : Grants ι)

def perform (i : ι) (s : World ι L) : World ι L :=
  let update := fun value j => if j = i then c.resume i (s.locals i) value else s.locals j
  match c.issue i (s.locals i) with
  | .load a => ⟨update (some (s.bytes a)), s.bytes⟩
  | .store a b => ⟨update none, fun x => if x = a then b else s.bytes x⟩

def allowed (i : ι) (s : World ι L) : Prop :=
  ∃ l, g i l ∧ Allows l (c.issue i (s.locals i))

inductive Execution : List ι → World ι L → World ι L → Prop
  | done : Execution [] s s
  | next : allowed c g i s → Execution rest (perform c i s) t → Execution (i :: rest) s t

theorem private_step {i : ι} {s t : World ι L}
    (same : agrees g i s t) (ok : allowed c g i s) :
    agrees g i (perform c i s) (perform c i t) := by
  obtain ⟨loc, mem⟩ := same
  obtain ⟨l, grant, access⟩ := ok
  unfold perform
  rw [← loc]
  cases op : c.issue i (s.locals i) with
  | load a =>
    rw [op] at access
    exact ⟨by simp [mem a ⟨l, grant, access⟩], mem⟩
  | store a b =>
    refine ⟨by simp, fun x hx => ?_⟩
    simp [mem x hx]

theorem sibling_step {i j : ι} {s t : World ι L} (sep : apart g)
    (other : i ≠ j) (same : agrees g i s t) (ok : allowed c g j s) :
    agrees g i (perform c j s) t := by
  obtain ⟨loc, mem⟩ := same
  obtain ⟨r, grant, access⟩ := ok
  unfold perform
  cases op : c.issue j (s.locals j) with
  | load a => exact ⟨by simp [other, loc], mem⟩
  | store a b =>
    refine ⟨by simp [other, loc], fun x hx => ?_⟩
    rw [op] at access
    obtain ⟨l, owned, read⟩ := hx
    have diff := separate_bytes (sep i j other l owned r grant) read access
    simp only [Independent, Op.address, Op.writes, Bool.true_eq_false, and_false, or_false] at diff
    simp [diff, mem x ⟨l, owned, read⟩]

def solo (i : ι) : Nat → World ι L → World ι L
  | 0, s => s
  | n + 1, s => solo i n (perform c i s)

-- Project a concurrent run onto one worker. No grants are required for
-- arbitrary unreachable states. The premises cover the actual accesses.
theorem projection {schedule : List ι} {s t : World ι L} (sep : apart g)
    (run : Execution c g schedule s t) (i : ι) :
    ∀ u, agrees g i s u → agrees g i t (solo c i (schedule.count i) u) := by
  induction run with
  | done => exact fun _ same => same
  | @next j s rest t ok _ ih =>
    intro u same
    by_cases h : i = j
    · subst j
      rw [List.count_cons_self, solo]
      exact ih _ (private_step c g same ok)
    · rw [List.count_cons_of_ne (Ne.symm h)]
      exact ih _ (sibling_step c g sep h same ok)

theorem untouched {schedule : List ι} {s t : World ι L} {a : Nat}
    (run : Execution c g schedule s t) (hidden : ∀ i, ¬ visible g i a) :
    t.bytes a = s.bytes a := by
  induction run with
  | done => rfl
  | @next i s rest t ok _ ih =>
    rw [ih]
    unfold perform
    cases op : c.issue i (s.locals i) with
    | load => rfl
    | store x b =>
      have diff : a ≠ x := by
        intro eq
        subst x
        obtain ⟨l, own, allow⟩ := ok
        rw [op] at allow
        exact hidden i ⟨l, own, allow.1, allow.2.1, by simp [Op.writes]⟩
      simp [diff]

-- Equality includes all private states (hence observations) and even
-- bytes outside every grant. No permutation is chosen as canonical.
theorem schedule_independent {xs ys : List ι} {s t u : World ι L}
    (sep : apart g) (a : Execution c g xs s t) (b : Execution c g ys s u)
    (counts : ∀ i, xs.count i = ys.count i) : t = u := by
  have agree : ∀ i, agrees g i t u := by
    intro i
    have same : agrees g i s s := ⟨rfl, fun _ _ => rfl⟩
    have left := projection c g sep a i s same
    have right := projection c g sep b i s same
    rw [counts] at left
    exact ⟨left.1.trans right.1.symm, fun x hx => (left.2 x hx).trans (right.2 x hx).symm⟩
  have localEq : t.locals = u.locals := funext fun i => (agree i).1
  have memoryEq : t.bytes = u.bytes := by
    funext x
    by_cases seen : ∃ i, visible g i x
    · obtain ⟨i, hx⟩ := seen
      exact (agree i).2 x hx
    · have hidden : ∀ i, ¬ visible g i x := fun i h => seen ⟨i, h⟩
      rw [untouched c g a hidden, untouched c g b hidden]
  cases t
  cases u
  congr

-- A family of sibling borrows of one strided allocation. The endpoints
-- name bindings. Predecessors need not use the same transitive path.
structure Section where
  lo : Nat
  hi : Nat
  mutable : Bool

def Region (base stride : BitVec w) (value : Nat → Nat) (l : Section) : Loan :=
  { slice base.toNat stride.toNat (value l.lo) (value l.hi) with mutable := l.mutable }

def grantsFor (base stride : BitVec w) (value : Nat → Nat)
    (sections : ι → Section → Prop) : Grants ι :=
  fun i loan => ∃ l, sections i l ∧ Region base stride value l = loan

def Accepted (incoming : List Facts) (sections : ι → Section → Prop) : Prop :=
  ∀ i j, i ≠ j → ∀ l, sections i l → ∀ r, sections j r →
    Common incoming l.hi r.lo ∨ Common incoming r.hi l.lo ∨
      (l.mutable = false ∧ r.mutable = false)

variable {base stride : BitVec w} {value : Nat → Nat} {sections : ι → Section → Prop}

omit [DecidableEq ι] in
theorem joined_separation {incoming : List Facts}
    (entry : ∃ branch ∈ incoming, Holds branch value)
    (checked : Accepted incoming sections) :
    apart (grantsFor base stride value sections) := by
  rintro i j diff _ ⟨l, hl, rfl⟩ _ ⟨r, hr, rfl⟩
  rcases checked i j diff l hl r hr with lr | rl | readers
  · exact .inl (Nat.add_le_add_left (Nat.mul_le_mul_right stride.toNat
      (common_order entry _ _ lr)) base.toNat)
  · exact .inr (.inl (Nat.add_le_add_left (Nat.mul_le_mul_right stride.toNat
      (common_order entry _ _ rl)) base.toNat))
  · exact .inr (.inr readers)

-- No access list is supplied in advance. Check the operation selected by
-- the current private state, including every byte of a multi-byte access.
def CheckedRun (base stride : BitVec w) (value : Nat → Nat)
    (sections : ι → Section → Prop) : List ι → World ι L → World ι L → Prop
  | [], s, t => s = t
  | i :: rest, s, t =>
    let op := c.issue i (s.locals i)
    (∃ l, sections i l ∧ InSlice base stride (value l.lo) (value l.hi) op ∧
      (op.writes → l.mutable)) ∧
      CheckedRun base stride value sections rest (perform c i s) t

theorem checked_execution {xs : List ι} {s t : World ι L}
    (fits : ∀ i l, sections i l → base.toNat + value l.hi * stride.toNat ≤ 2 ^ w)
    (run : CheckedRun c base stride value sections xs s t) :
    Execution c (grantsFor base stride value sections) xs s t := by
  induction xs generalizing s with
  | nil =>
    rw [CheckedRun] at run
    subst t
    exact .done
  | cons i xs ih =>
    obtain ⟨⟨l, own, access, mode⟩, tail⟩ := run
    have bound := byte_covered (fits i l own) access
    exact .next ⟨_, ⟨l, own, rfl⟩, bound.1, bound.2.1, mode⟩ (ih tail)

theorem machine_schedules {incoming : List Facts} {xs ys : List ι} {s t u : World ι L}
    (entry : ∃ branch ∈ incoming, Holds branch value)
    (checked : Accepted incoming sections)
    (fits : ∀ i l, sections i l → base.toNat + value l.hi * stride.toNat ≤ 2 ^ w)
    (a : CheckedRun c base stride value sections xs s t)
    (b : CheckedRun c base stride value sections ys s u)
    (counts : ∀ i, xs.count i = ys.count i) : t = u :=
  schedule_independent c _ (joined_separation entry checked)
    (checked_execution c fits a) (checked_execution c fits b) counts

-- A single successful access check suffices. Adjacent steps from
-- different workers can swap without changing either request, since
-- issuing a request consults only the worker's own current local state.
theorem other_local {i j : ι} (h : i ≠ j) (s : World ι L) :
    (perform c j s).locals i = s.locals i := by
  unfold perform
  cases c.issue j (s.locals j) <;> simp [h]

theorem reschedule {incoming : List Facts} {xs ys : List ι} {s t : World ι L}
    (entry : ∃ branch ∈ incoming, Holds branch value)
    (checked : Accepted incoming sections)
    (fits : ∀ i l, sections i l → base.toNat + value l.hi * stride.toNat ≤ 2 ^ w)
    (perm : xs.Perm ys)
    (run : CheckedRun c base stride value sections xs s t) :
    CheckedRun c base stride value sections ys s t := by
  induction perm generalizing s with
  | nil => exact run
  | cons i _ ih => exact ⟨run.1, ih run.2⟩
  | trans _ _ ih₁ ih₂ => exact ih₂ (ih₁ run)
  | swap i j rest =>
    by_cases eq : i = j
    · subst i; exact run
    obtain ⟨first, second, tail⟩ := run
    have original : CheckedRun c base stride value sections [j, i] s
        (perform c i (perform c j s)) := ⟨first, second, rfl⟩
    rw [other_local c eq] at second
    have swapped : CheckedRun c base stride value sections [i, j] s
        (perform c j (perform c i s)) := by
      refine ⟨second, ?_, rfl⟩
      rw [other_local c (Ne.symm eq)]
      exact first
    have same := machine_schedules c entry checked fits original swapped
      (fun a => (List.Perm.swap i j []).count_eq a)
    rw [same] at tail
    exact ⟨swapped.1, swapped.2.1, tail⟩

end Workers

end Vesper.ScopedMemory
