import ModalExtracted
import ArenaParserProofs
import ScopedMemory

-- The generated verification module supplies total definitions and
-- fuel-indexed loop companions in Lean's noncomputable section.
noncomputable section

/-!
The update in modal_transfer.ves is re-extracted before replay. The row pass
reads each declaration's inputs from a snapshot and sees earlier declarations'
writes. Flattening the pass to individual edge updates preserves its result.
Each changed pass adds at least one previously absent bit. At convergence
the table contains exactly those facts justified by finite masked paths.

The source-level construction below resolves names in the two declaration
arenas, builds rows from nested types and checks the field diagnostics.
Its scalar operations, including defaults and conflicts, come from the
emitted module, as do marker and bound selection, call guards, signature
selection, parameter offsets and variance. The arena accessors, traversals
and parser bit layout are transcriptions. Establishing parser invariants,
inferring closure facts, finding every crossing site and enforcing usage
are separate obligations.
-/

namespace Vesper.ModalCorrespondence

abbrev Bit := Fin 64
abbrev Table (n : Nat) := Fin n → UInt64

def has (w : UInt64) (b : Bit) : Bool := w.toBitVec.getLsbD b.val

theorem emitted_merge (old child mask : UInt64) (b : Bit) :
    has (merge_facts old child mask) b = true ↔
      has old b = true ∨ (has child b = true ∧ has mask b = true) := by
  change has (old ||| (child &&& mask)) b = true ↔ _
  simp [has]

structure Edge (n : Nat) where
  parent : Fin n
  child : Fin n
  mask : UInt64

variable {n : Nat}

def write (g : Table n) (e : Edge n) : Table n :=
  fun v => if v = e.parent then merge_facts (g v) (g e.child) e.mask else g v

def sweep (es : List (Edge n)) (g : Table n) : Table n := es.foldl write g

def iterate (es : List (Edge n)) (g : Table n) : Nat → Table n
  | 0 => g
  | k + 1 => sweep es (iterate es g k)

private theorem write_iff (g : Table n) (e : Edge n) (v : Fin n) (b : Bit) :
    has (write g e v) b = true ↔ has (g v) b = true ∨
      (v = e.parent ∧ has (g e.child) b = true ∧ has e.mask b = true) := by
  unfold write
  split <;> simp_all [emitted_merge]

private theorem retains (es : List (Edge n)) (g : Table n) {v : Fin n} {b : Bit}
    (h : has (g v) b = true) : has (sweep es g v) b = true := by
  induction es generalizing g with
  | nil => exact h
  | cons e tail ih => exact ih (write g e) ((write_iff ..).mpr (.inl h))

private theorem inherits (es : List (Edge n)) (g : Table n) {e : Edge n} {b : Bit}
    (mem : e ∈ es) (child : has (g e.child) b = true) (mask : has e.mask b = true) :
    has (sweep es g e.parent) b = true := by
  induction es generalizing g with
  | nil => cases mem
  | cons first tail ih =>
    rcases List.mem_cons.mp mem with rfl | rest
    · exact retains tail _ ((write_iff ..).mpr (.inr ⟨rfl, child, mask⟩))
    · exact ih (write g first) rest ((write_iff ..).mpr (.inl child))

private def coords (n : Nat) : List (Fin n × Bit) :=
  (List.finRange n).flatMap fun v => (List.finRange 64).map (v, ·)

def missing (g : Table n) : List (Fin n × Bit) :=
  (coords n).filter fun p => !has (g p.1) p.2

private theorem absent (g : Table n) (v : Fin n) (b : Bit) :
    (v, b) ∈ missing g ↔ has (g v) b = false := by
  simp [missing, coords]

private theorem decrease (es : List (Edge n)) (g : Table n) (h : sweep es g ≠ g) :
    (missing (sweep es g)).length < (missing g).length := by
  let p : Fin n × Bit → Bool := fun x => !has (sweep es g x.1) x.2
  have sub : (missing (sweep es g)).Sublist (missing g) := by
    have eq : missing (sweep es g) = (missing g).filter p := by
      unfold missing
      rw [List.filter_filter]
      apply List.filter_congr
      intro x _
      unfold p
      cases old : has (g x.1) x.2 with
      | false => simp
      | true => simp [retains es g old]
    rw [eq]
    exact List.filter_sublist
  apply Nat.lt_of_not_ge
  intro ge
  have same := sub.eq_of_length_le ge
  apply h
  funext v
  apply UInt64.eq_of_toBitVec_eq
  apply BitVec.eq_of_getLsbD_eq
  intro i hi
  have eq := absent (sweep es g) v ⟨i, hi⟩
  rw [same, absent] at eq
  simp only [has] at eq
  exact Bool.eq_iff_iff.mpr (by grind)

/-- A no-change sweep occurs within the initial number of unset bits,
including on empty graphs, self edges and mutually recursive aliases. -/
theorem converges (es : List (Edge n)) (g : Table n) :
    ∃ k ≤ (missing g).length, sweep es (iterate es g k) = iterate es g k := by
  have bound (fuel : Nat) (enough : (missing g).length ≤ fuel) :
      ∃ k ≤ fuel, sweep es (iterate es g k) = iterate es g k := by
    induction fuel generalizing g with
    | zero =>
      refine ⟨0, Nat.le_refl _, ?_⟩
      change sweep es g = g
      apply Classical.byContradiction
      intro h
      have := decrease es g h
      omega
    | succ fuel ih =>
      by_cases stable : sweep es g = g
      · exact ⟨0, Nat.zero_le _, stable⟩
      have := decrease es g stable
      obtain ⟨k, le, fixed⟩ := ih (sweep es g) (by omega)
      have shift (i : Nat) : iterate es g (i + 1) = iterate es (sweep es g) i := by
        induction i with
        | zero => rfl
        | succ i hyp => exact congrArg (sweep es) hyp
      exact ⟨k + 1, Nat.succ_le_succ le, by rw [shift]; exact fixed⟩
  exact bound _ (Nat.le_refl _)

inductive Justified (es : List (Edge n)) (g : Table n) (b : Bit) : Fin n → Prop where
  | seed {v} : has (g v) b = true → Justified es g b v
  | via {e} : e ∈ es → has e.mask b = true →
      Justified es g b e.child → Justified es g b e.parent

theorem exact_restrictions (es : List (Edge n)) (g : Table n) (k : Nat)
    (done : sweep es (iterate es g k) = iterate es g k) (v : Fin n) (b : Bit) :
    has (iterate es g k v) b = true ↔ Justified es g b v := by
  constructor
  · let sound (s : Table n) := ∀ w, has (s w) b = true → Justified es g b w
    have pass (s : Table n) (initial : sound s) : sound (sweep es s) := by
      have aux (tail : List (Edge n)) (sub : tail ⊆ es) : sound (sweep tail s) := by
        induction tail generalizing s with
        | nil => exact initial
        | cons e rest ih =>
          apply ih (write s e) _ (fun _ h => sub (List.mem_cons_of_mem _ h))
          intro w hw
          rcases (write_iff ..).mp hw with prev | ⟨rfl, child, mask⟩
          · exact initial _ prev
          · exact .via (sub List.mem_cons_self) mask (initial _ child)
      exact aux es (fun _ h => h)
    have all (i : Nat) : sound (iterate es g i) := by
      induction i with
      | zero => exact fun _ h => .seed h
      | succ i ih => exact pass _ ih
    exact all k v
  · intro path
    induction path with
    | seed h =>
      clear done
      induction k with
      | zero => exact h
      | succ k ih => exact retains es _ ih
    | via mem mask _ ih =>
      rw [← done]
      exact inherits es _ mem ih mask

/-- Run a sufficient number of passes without taking a fixed point as input. -/
def solve (es : List (Edge n)) (g : Table n) : Table n :=
  iterate es g (missing g).length

theorem stable_solution (es : List (Edge n)) (g : Table n) :
    sweep es (solve es g) = solve es g := by
  obtain ⟨k, le, fixed⟩ := converges es g
  unfold solve
  generalize (missing g).length = limit at le ⊢
  induction le with
  | refl => exact fixed
  | step _ ih => rw [iterate, ih]; exact ih

/-- Masks compose by intersection. A zero mask still describes a path,
but no restriction traverses it. The empty path passes every bit. -/
inductive Path (es : List (Edge n)) : Fin n → Fin n → UInt64 → Prop where
  | here (v) : Path es v v (~~~0)
  | step {e v mask} : e ∈ es → Path es e.child v mask →
      Path es e.parent v (e.mask &&& mask)

def Origin (es : List (Edge n)) (g : Table n) (v : Fin n) (b : Bit) : Prop :=
  ∃ u mask, Path es v u mask ∧ has mask b = true ∧ has (g u) b = true

/-- Each bit has its own witness. Different restrictions in a row need
not originate in the same field, variant, or even the same declaration. -/
theorem solution_paths (es : List (Edge n)) (g : Table n) (v : Fin n) (b : Bit) :
    has (solve es g v) b = true ↔ Origin es g v b := by
  rw [solve, exact_restrictions es g _ (stable_solution es g)]
  constructor
  · intro path
    induction path with
    | seed h =>
      refine ⟨_, _, .here _, ?_, h⟩
      change (~~~(0 : BitVec 64)).getLsbD b.val = true
      rw [BitVec.getLsbD_not]
      simp [b.isLt]
    | via mem allowed _ ih =>
      obtain ⟨u, mask, path, along, seed⟩ := ih
      exact ⟨u, _, .step mem path, by simp_all [has], seed⟩
  · rintro ⟨u, mask, path, along, seed⟩
    induction path with
    | here => exact .seed seed
    | step mem _ ih =>
      simp [has] at along
      exact .via mem along.1 (ih along.2 seed)

/-- An inclusion test limited by a caller-supplied mask, as for variance
checks that compare a projection of the two restriction words. -/
def fits (actual expected mask : UInt64) : Prop :=
  merge_facts expected actual mask = expected

private theorem fits_iff (actual expected mask : UInt64) :
    fits actual expected mask ↔ ∀ b, has mask b = true → has actual b = true →
      has expected b = true := by
  constructor
  · intro eq b m a
    unfold fits at eq
    rw [← eq]
    exact (emitted_merge ..).mpr (.inr ⟨a, m⟩)
  · intro le
    apply UInt64.eq_of_toBitVec_eq
    apply BitVec.eq_of_getLsbD_eq
    intro i hi
    let b : Bit := ⟨i, hi⟩
    change has _ b = has expected b
    apply Bool.eq_iff_iff.mpr
    rw [emitted_merge]
    exact ⟨fun h => h.elim id (fun ⟨a, m⟩ => le b m a), Or.inl⟩

/-- Every masked crossing, including through recursive declarations, is
accepted exactly when every relevant incoming path has a witness at the
destination. The path lengths, graph sizes, masks and seeds are independent. -/
theorem crossing_paths {m : Nat} (es : List (Edge n)) (g : Table n) (v : Fin n)
    (fs : List (Edge m)) (h : Table m) (w : Fin m) (mask : UInt64) :
    fits (solve es g v) (solve fs h w) mask ↔
      ∀ b, has mask b = true → Origin es g v b → Origin fs h w b := by
  simp only [fits_iff, solution_paths]

/-- Any number of accepted specializations preserves every restriction
which the masks on all intervening steps retain. -/
inductive Crossings : UInt64 → UInt64 → UInt64 → Prop where
  | here (x) : Crossings x x (~~~0)
  | step {x y z mask rest} : fits x y mask → Crossings y z rest →
      Crossings x z (mask &&& rest)

theorem crossing_chain {actual expected mask : UInt64}
    (ok : Crossings actual expected mask) : fits actual expected mask := by
  induction ok with
  | here => exact (fits_iff ..).mpr fun _ _ h => h
  | step first _ ih =>
    rw [fits_iff] at first ih ⊢
    intro b m h
    simp [has] at m
    exact ih b m.2 (first b m.1 h)

/- The following word formulas mirror modal_types.ves. Only merge_facts
is currently emitted by the extractor. The usage check below detects
contradictory annotations. The separate ownership checker compares the
concrete usage of the value with the declared usage floor. -/

inductive Axis where
  | portability
  | contention
  | order

-- Bit positions of the MODE_*_BIT constants in vesper-front/src/parse.ves.
def positive : Axis → Bit
  | .portability => 3
  | .contention => 5
  | .order => 7

def restriction : Axis → Bit
  | .portability => 4
  | .contention => 6
  | .order => 8

def flag (b : Bit) : UInt64 := .ofBitVec (BitVec.twoPow 64 b.val)
def usageMask : UInt64 := flag 0 ||| flag 1 ||| flag 2

private theorem flag_has (b c : Bit) :
    has (flag b) c = true ↔ b = c := by
  simp only [has, flag, UInt64.toBitVec_ofBitVec, BitVec.getLsbD_twoPow, b.isLt]
  simp [Fin.ext_iff]

private theorem flag_absent (w : UInt64) (b : Bit) :
    w &&& flag b = 0 ↔ has w b = false := by
  constructor
  · intro h
    have eq := congrArg (fun t => has t b) h
    simp only [has, UInt64.toBitVec_and, BitVec.getLsbD_and] at eq
    have self : has (flag b) b = true := (flag_has ..).mpr rfl
    change (has w b && has (flag b) b) = has 0 b at eq
    rw [self, Bool.and_true] at eq
    exact eq.trans (by simp [has])
  · intro h
    apply UInt64.eq_of_toBitVec_eq
    apply BitVec.eq_of_getLsbD_eq
    intro i hi
    let c : Bit := ⟨i, hi⟩
    rw [UInt64.toBitVec_and, BitVec.getLsbD_and, UInt64.toBitVec_zero,
      BitVec.getLsbD_zero]
    change (has w c && has (flag b) c) = false
    rw [Bool.and_eq_false_imp]
    intro present
    rw [← Bool.not_eq_true]
    intro eq
    have := (flag_has ..).mp eq
    rw [← this, h] at present
    contradiction

def malformedUsage (required : UInt64) : Bool :=
  let usage := required &&& usageMask
  usage != 0 && (usage &&& (usage - 1)) != 0

def conflict (actual required : UInt64) : Bool :=
  let both := actual ||| required
  let blocked := fun axis =>
    (required &&& flag (positive axis)) != 0 &&
    (both &&& flag (restriction axis)) != 0
  malformedUsage required || blocked .portability || blocked .contention || blocked .order

private def demand (bits : UInt64) (axis : Axis) : UInt64 :=
  if (bits &&& flag (restriction axis)) == 0 then flag (positive axis) else 0

def defaults (bits : UInt64) : UInt64 :=
  demand bits .portability ||| demand bits .contention ||| demand bits .order

private theorem flag_present (w : UInt64) (b : Bit) :
    (w &&& flag b != 0) = true ↔ has w b = true := by
  simp [flag_absent]

private theorem has_union (x y : UInt64) (b : Bit) :
    has (x ||| y) b = true ↔ has x b = true ∨ has y b = true := by
  simp [has]

private theorem conflict_iff (actual required : UInt64) :
    conflict actual required = true ↔ malformedUsage required = true ∨
      ∃ axis, has required (positive axis) = true ∧
        (has actual (restriction axis) = true ∨ has required (restriction axis) = true) := by
  simp only [conflict, Bool.or_eq_true, Bool.and_eq_true, flag_present, has_union]
  constructor
  · rintro (((h | h) | h) | h)
    · exact .inl h
    · exact .inr ⟨.portability, h⟩
    · exact .inr ⟨.contention, h⟩
    · exact .inr ⟨.order, h⟩
  · rintro (bad | ⟨axis, h⟩)
    · exact .inl (.inl (.inl bad))
    cases axis with
    | portability => exact .inl (.inl (.inr h))
    | contention => exact .inl (.inr h)
    | order => exact .inr h

/-- At an arbitrary annotation, failure is witnessed by either malformed
usage, a contradictory annotation, or a restriction reaching the crossing. -/
theorem conflict_paths (es : List (Edge n)) (g : Table n) (v : Fin n) (required : UInt64) :
    conflict (solve es g v) required = true ↔ malformedUsage required = true ∨
      ∃ axis, has required (positive axis) = true ∧
        (Origin es g v (restriction axis) ∨ has required (restriction axis) = true) := by
  simp only [conflict_iff, solution_paths]

private theorem demand_bit (w : UInt64) (a : Axis) (b : Bit) :
    has (demand w a) b = true ↔ positive a = b ∧ has w (restriction a) = false := by
  simp only [demand, beq_iff_eq, flag_absent]
  split
  · simp_all [flag_has]
  · simp_all [has]

private theorem demanded (w : UInt64) (a : Axis) :
    has (defaults w) (positive a) = true ↔ has w (restriction a) = false := by
  cases a <;> simp [defaults, has_union, demand_bit, positive]

private theorem default_unrestricted (w : UInt64) (a : Axis) :
    has (defaults w) (restriction a) = false := by
  rw [Bool.eq_false_iff, ne_eq]
  cases a <;> simp [defaults, has_union, demand_bit, positive, restriction]

private theorem default_usage (w : UInt64) : malformedUsage (defaults w) = false := by
  have empty : defaults w &&& usageMask = 0 := by
    apply UInt64.eq_of_toBitVec_eq
    apply BitVec.eq_of_getLsbD_eq
    intro i hi
    let b : Bit := ⟨i, hi⟩
    rw [UInt64.toBitVec_and, BitVec.getLsbD_and, UInt64.toBitVec_zero, BitVec.getLsbD_zero]
    change (has (defaults w) b && has usageMask b) = false
    rw [Bool.and_eq_false_imp]
    simp only [defaults, has_union, demand_bit, usageMask, Bool.eq_false_iff]
    rintro ((⟨eq, _⟩ | ⟨eq, _⟩) | ⟨eq, _⟩) <;> rw [← eq] <;> decide
  simp [malformedUsage, empty]

def axisMask := flag (restriction .portability) ||| flag (restriction .contention) |||
  flag (restriction .order)

private theorem axis_mask_iff (b : Bit) :
    has axisMask b = true ↔ ∃ a, restriction a = b := by
  simp only [axisMask, has_union, flag_has]
  constructor
  · rintro ((p | c) | o)
    · exact ⟨.portability, p⟩
    · exact ⟨.contention, c⟩
    · exact ⟨.order, o⟩
  · rintro ⟨a, eq⟩
    cases a <;> simp [eq]

/-- The exact default-demand test reduces to containment on the three
restriction axes. No usage, ownership, isolation or presence bit is tested
by this comparison. -/
theorem default_crossing (actual expected : UInt64) :
    conflict actual (defaults expected) = false ↔ fits actual expected axisMask := by
  rw [Bool.eq_false_iff, ne_eq, conflict_iff, fits_iff]
  simp only [default_usage, demanded, default_unrestricted, Bool.false_eq_true, or_false,
    false_or, axis_mask_iff]
  constructor
  · rintro ok _ ⟨a, rfl⟩ haveBit
    cases h : has expected (restriction a) with
    | true => rfl
    | false => exact False.elim (ok ⟨a, h, haveBit⟩)
  · rintro ok ⟨a, missingBit, haveBit⟩
    rw [ok _ ⟨a, rfl⟩ haveBit] at missingBit
    contradiction

/-- The resolved signature entries inspected by modal_signatures.contract.
The two parameter lists have already been arity-checked. Presence markers
refer to the unprojected types, independently of their restriction words. -/
structure Signature (n arity : Nat) where
  result : Fin n
  inferred : UInt64
  resultErased : Bool
  argument : Fin arity → Fin n
  argumentErased : Fin arity → Bool

variable {m arity : Nat}

def acceptsSignature (actual : Signature n arity) (expected : Signature m arity)
    (source : Table n) (target : Table m) : Prop :=
  actual.resultErased = expected.resultErased ∧
  conflict (source actual.result ||| actual.inferred)
    (defaults (target expected.result ||| expected.inferred)) = false ∧
  ∀ i, actual.argumentErased i = expected.argumentErased i ∧
    conflict (target (expected.argument i)) (defaults (source (actual.argument i))) = false

private theorem fits_axes (actual expected : UInt64) :
    fits actual expected axisMask ↔ ∀ a, has actual (restriction a) = true →
      has expected (restriction a) = true := by
  rw [fits_iff]
  simp only [axis_mask_iff]
  constructor
  · exact fun ok a => ok _ ⟨a, rfl⟩
  · rintro ok _ ⟨a, rfl⟩
    exact ok a

/-- Higher-order crossings check every output origin covariantly and every
argument origin contravariantly. Closure inference can supply a missing
result restriction on either side, but cannot change presence. -/
theorem signature_paths (actual : Signature n arity) (expected : Signature m arity)
    (es : List (Edge n)) (g : Table n) (fs : List (Edge m)) (h : Table m) :
    acceptsSignature actual expected (solve es g) (solve fs h) ↔
      actual.resultErased = expected.resultErased ∧
      (∀ a, (Origin es g actual.result (restriction a) ∨
        has actual.inferred (restriction a) = true) →
        (Origin fs h expected.result (restriction a) ∨
        has expected.inferred (restriction a) = true)) ∧
      ∀ i, actual.argumentErased i = expected.argumentErased i ∧
        ∀ a, Origin fs h (expected.argument i) (restriction a) →
          Origin es g (actual.argument i) (restriction a) := by
  simp only [acceptsSignature, default_crossing, fits_axes, has_union, solution_paths]

/- graph_of reads all the fields of one declaration against the same
snapshot, then stores the result once. A field can refer to arbitrarily
many children, as when an applied type contains a tuple of type arguments.
Constant inputs can be represented by seeded vertices without defining rows.
The bridge below works on resolved dependencies. It does not assume that
the source resolver found all and only the intended dependencies. -/

structure Field (n : Nat) where
  inputs : List (Fin n)
  mask : UInt64

structure Row (n : Nat) where
  owner : Fin n
  fields : List (Field n)

def rowEdges (r : Row n) : List (Edge n) :=
  r.fields.flatMap fun f => f.inputs.map fun child => ⟨r.owner, child, f.mask⟩

def readInputs (g : Table n) (xs : List (Fin n)) (initial : UInt64) : UInt64 :=
  xs.foldl (fun word i => word ||| g i) initial

def readFields (g : Table n) (fields : List (Field n)) (initial : UInt64) : UInt64 :=
  fields.foldl (fun old f => merge_facts old (readInputs g f.inputs 0) f.mask) initial

def commit (g : Table n) (r : Row n) : Table n :=
  fun v => if v = r.owner then readFields g r.fields (g v) else g v

private theorem read_inputs (g : Table n) (xs : List (Fin n)) (initial : UInt64) (b : Bit) :
    has (readInputs g xs initial) b = true ↔ has initial b = true ∨
      ∃ i ∈ xs, has (g i) b = true := by
  induction xs generalizing initial with
  | nil => simp [readInputs]
  | cons i xs ih =>
    change has (readInputs g xs (initial ||| g i)) b = true ↔ _
    rw [ih, has_union]
    simp [or_assoc]

private theorem read_fields (g : Table n) (fields : List (Field n)) (initial : UInt64)
    (b : Bit) : has (readFields g fields initial) b = true ↔ has initial b = true ∨
      ∃ f ∈ fields, (∃ i ∈ f.inputs, has (g i) b = true) ∧ has f.mask b = true := by
  induction fields generalizing initial with
  | nil => simp [readFields]
  | cons f fields ih =>
    change has (readFields g fields (merge_facts initial (readInputs g f.inputs 0) f.mask)) b =
      true ↔ _
    rw [ih, emitted_merge, read_inputs]
    have zero : has 0 b = false := by simp [has]
    simp [zero, or_assoc]

private theorem row_edges (r : Row n) (e : Edge n) : e ∈ rowEdges r ↔
    ∃ f ∈ r.fields, ∃ i ∈ f.inputs, (⟨r.owner, i, f.mask⟩ : Edge n) = e := by
  simp [rowEdges]

private theorem commit_iff (g : Table n) (r : Row n) (v : Fin n) (b : Bit) :
    has (commit g r v) b = true ↔ has (g v) b = true ∨
      ∃ e ∈ rowEdges r, v = e.parent ∧ has (g e.child) b = true ∧ has e.mask b = true := by
  unfold commit
  constructor
  · split
    · intro result
      rcases (read_fields ..).mp result with old | ⟨f, mem, ⟨i, input, fact⟩, allowed⟩
      · exact .inl old
      · exact .inr ⟨_, (row_edges ..).mpr ⟨f, mem, i, input, rfl⟩, by assumption, fact, allowed⟩
    · exact Or.inl
  · rintro (old | ⟨e, mem, eq, fact, allowed⟩)
    · split
      · exact (read_fields ..).mpr (.inl old)
      · exact old
    · obtain ⟨f, inRow, i, input, rfl⟩ := (row_edges ..).mp mem
      rw [ite_eq_left eq]
      exact (read_fields ..).mpr (.inr ⟨f, inRow, ⟨i, input, fact⟩, allowed⟩)

/-- Intermediate writes to the parent cannot contribute a new bit
through a self edge. This is why flattened updates may use the latest
table even though the compiler reads a whole row from one snapshot. -/
private theorem one_owner (es : List (Edge n)) (g : Table n) (owner v : Fin n)
    (same : ∀ e ∈ es, e.parent = owner) (b : Bit) :
    has (sweep es g v) b = true ↔ has (g v) b = true ∨
      ∃ e ∈ es, v = e.parent ∧ has (g e.child) b = true ∧ has e.mask b = true := by
  constructor
  · induction es generalizing g with
    | nil => exact Or.inl
    | cons first es ih =>
      have rest : ∀ e ∈ es, e.parent = owner :=
        fun e mem => same e (List.mem_cons_of_mem _ mem)
      intro result
      rcases ih (write g first) rest result with initial | ⟨e, mem, eq, child, mask⟩
      · rcases (write_iff ..).mp initial with old | fresh
        · exact .inl old
        · exact .inr ⟨first, List.mem_cons_self, fresh⟩
      · rcases (write_iff ..).mp child with old | fresh
        · exact .inr ⟨e, List.mem_cons_of_mem _ mem, eq, old, mask⟩
        · have parent := eq.trans ((rest e mem).trans (same first List.mem_cons_self).symm)
          exact .inr ⟨first, List.mem_cons_self, parent, fresh.2⟩
  · rintro (old | ⟨e, mem, rfl, child, mask⟩)
    · exact retains _ _ old
    · exact inherits _ _ mem child mask

private theorem commit_eq (g : Table n) (r : Row n) :
    commit g r = sweep (rowEdges r) g := by
  have same : ∀ e ∈ rowEdges r, e.parent = r.owner := by
    intro e mem
    obtain ⟨_, _, _, _, rfl⟩ := (row_edges ..).mp mem
    rfl
  funext v
  apply UInt64.eq_of_toBitVec_eq
  apply BitVec.eq_of_getLsbD_eq
  intro i hi
  let b : Bit := ⟨i, hi⟩
  change has (commit g r v) b = has (sweep (rowEdges r) g v) b
  apply Bool.eq_iff_iff.mpr
  rw [commit_iff, one_owner _ _ _ _ same]

/-- A complete ordered pass with one write per row has the same table
as the expanded list of individually masked dependencies. -/
theorem row_sweep (rows : List (Row n)) (g : Table n) :
    rows.foldl commit g = sweep (rows.flatMap rowEdges) g := by
  induction rows generalizing g with
  | nil => rfl
  | cons r rows ih =>
    rw [List.foldl_cons, ih, commit_eq, List.flatMap_cons]
    simp only [sweep, List.foldl_append]

def runRows (rows : List (Row n)) (g : Table n) : Nat → Table n
  | 0 => g
  | k + 1 => rows.foldl commit (runRows rows g k)

private theorem run_eq (rows : List (Row n)) (g : Table n) (k : Nat) :
    runRows rows g k = iterate (rows.flatMap rowEdges) g k := by
  induction k with
  | zero => rfl
  | succ k ih => rw [runRows, row_sweep, ih, iterate]

/-- The first stable row pass is sufficient. Its result is exactly the
table used by the crossing tests, regardless of when stability occurs. -/
theorem row_convergence (rows : List (Row n)) (g : Table n) :
    (∃ k ≤ (missing g).length, runRows rows g (k + 1) = runRows rows g k) ∧
    (∀ k, runRows rows g (k + 1) = runRows rows g k →
      runRows rows g k = solve (rows.flatMap rowEdges) g) := by
  constructor
  · obtain ⟨k, le, fixed⟩ := converges (rows.flatMap rowEdges) g
    exact ⟨k, le, by rw [run_eq, run_eq, iterate]; exact fixed⟩
  · intro k stable
    rw [run_eq, run_eq, iterate] at stable
    rw [run_eq]
    funext v
    apply UInt64.eq_of_toBitVec_eq
    apply BitVec.eq_of_getLsbD_eq
    intro i hi
    let b : Bit := ⟨i, hi⟩
    change has (iterate _ _ _ v) b = has (solve _ _ v) b
    apply Bool.eq_iff_iff.mpr
    rw [exact_restrictions _ _ _ stable, solve, exact_restrictions _ _ _ (stable_solution ..)]

/-!
At the call sites in modal_graph and modal_types the parser provides
individual bit tags. Only the layout is recorded here. Mask construction,
seeding, joins, defaults and the conflict test come from the emitted code.
-/
def layout : ModalBits where
  pinned := flag (restriction .portability)
  contended := flag (restriction .contention)
  lifo := flag (restriction .order)
  portable := flag (positive .portability)
  uncontended := flag (positive .contention)
  unordered := flag (positive .order)
  usage := usageMask
  external := flag 9
  erased := flag 10
  owned := flag 11

def aliasMask : UInt64 := axisMask ||| layout.erased ||| layout.owned
def fieldMask : UInt64 := axisMask ||| layout.external ||| layout.owned
def invalid : Bit := 12

theorem emitted_masks (old child : UInt64) :
    inherit_alias old child layout = merge_facts old child aliasMask ∧
    inherit_field old child layout = merge_facts old child fieldMask ∧
    annotation_facts child layout = child &&& (axisMask ||| layout.erased) := by
  exact ⟨rfl, rfl, rfl⟩

theorem emitted_seed (declared : UInt64) (copyable : Bool) :
    declaration_seed declared copyable layout =
      (declared &&& (axisMask ||| layout.erased)) ||| (if copyable then 0 else layout.owned) := by
  cases copyable <;> rfl

theorem emitted_conflict (actual required : UInt64) :
    crossing_conflict actual required layout = conflict actual required := by
  simp [crossing_conflict, conflict, malformedUsage, Id.run, pure, layout, positive, restriction]
  repeat' split
  all_goals simp_all

theorem emitted_defaults (bits : UInt64) :
    crossing_defaults bits layout = defaults bits := by
  simp [crossing_defaults, defaults, demand, Id.run, pure, layout, positive, restriction]
  repeat' split
  all_goals simp_all

theorem argument_bit (previous child required : UInt64) (b : Bit) :
    has (join_argument previous child required layout) b = true ↔
      has previous b = true ∨ has child b = true ∨
        (b = invalid ∧ conflict child required = true) := by
  have eq : join_argument previous child required layout =
      if crossing_conflict child required layout then previous ||| flag invalid ||| child
      else previous ||| child := by
    simp [join_argument, Id.run, pure]
    split <;> rfl
  rw [eq, emitted_conflict]
  split <;> simp_all [has_union, flag_has] <;> grind

/-! A declaration table is in arena order: nominal rows followed by aliases.
Names here are the interned spellings after package assembly. A type has
an annotated head and an ordered, arbitrarily nested list of arguments,
represented as successive applications. Qualifiers record every mode or
ghost wrapper, not just the outermost wrapper. -/
inductive Mark where
  | mode (bits : UInt64)
  | ghost

def annotations : List Mark → UInt64
  | [] => 0
  | .mode bits :: rest => bits ||| annotations rest
  | .ghost :: rest => annotations rest ||| layout.erased

inductive Head where
  | named (name : String)
  | tuple
  | function
  | other

inductive Ty where
  | atom (head : Head) (qualifiers : List Mark)
  | apply (parent child : Ty)

def Ty.annotation : Ty → UInt64
  | .atom _ marks => annotations marks
  | .apply parent _ => parent.annotation

-- Formals shadow nominal spellings. A Capsule's payload is checked on
-- opening, rather than carried as an exposed field of the sealed type.
def Ty.exposes (params : List String) : Ty → Bool
  | .atom (.named name) _ => !params.contains name && name != "Capsule"
  | .atom .tuple _ => true
  | .atom _ _ => false
  | .apply parent _ => parent.exposes params

inductive Body where
  | alias (target : Ty)
  | aggregate (copyable : Bool) (variants : List (List Ty))

structure Declaration where
  name : String
  params : List String
  marks : List Mark
  body : Body

def Declaration.isAlias (d : Declaration) : Bool :=
  match d.body with
  | .alias _ => true
  | .aggregate _ _ => false

def Declaration.fields (d : Declaration) : List Ty :=
  match d.body with
  | .alias t => [t]
  | .aggregate _ variants => variants.flatten

abbrev Declarations (n : Nat) := Fin n → Declaration

def initialGraph (ds : Declarations n) : Table n := fun i =>
  match (ds i).body with
  | .alias _ => layout.external
  | .aggregate copyable _ => declaration_seed (annotations (ds i).marks) copyable layout

def adtIndices (ds : Declarations n) : List (Fin n) :=
  (List.finRange n).filter fun i => !(ds i).isAlias

def aliasIndices (ds : Declarations n) : List (Fin n) :=
  (List.finRange n).filter fun i => (ds i).isAlias

-- Named references use the first matching declaration, with nominal
-- declarations searched before aliases. The update order is the reverse.
inductive Input (n : Nat) where
  | literal (bits : UInt64)
  | ref (index : Fin n)

def Input.read (g : Table n) : Input n → UInt64
  | .literal bits => bits
  | .ref i => g i

def regionHandles := ["RegionBox", "RegionRef", "RegionSlice", "RegionSeq", "SlotArena", "NodeId", "Watermark"]

def scalarTypes := ["u8", "u16", "u32", "u64", "usize", "i8", "i16", "i32", "i64", "isize",
  "i128", "u128", "f32", "f64", "bool", "Unit", "Never"]

-- The built-in handles that never leave their thread: the region handles and
-- the append buffer.
def pinnedHandles := regionHandles ++ ["AppendBuffer"]

def builtin (name : String) : UInt64 :=
  if pinnedHandles.contains name then layout.external ||| layout.pinned
  else if (scalarTypes ++ ["Option", "Result"]).contains name then 0
  else if ["String", "ChunkSeq", "Box"].contains name then layout.owned
  else layout.external

def nominal (ds : Declarations n) (name : String) : Input n :=
  if name == "Capsule" then .literal layout.owned
  else match (adtIndices ds ++ aliasIndices ds).find? (fun i => (ds i).name == name) with
    | some i => .ref i
    | none => .literal (builtin name)

def fieldFacts (ds : Declarations n) (params : List String) (g : Table n) : Ty → UInt64
  | .atom head marks =>
    let bits := annotation_facts (annotations marks) layout
    match head with
    | .named name => if params.contains name then bits else bits ||| (nominal ds name).read g
    | .tuple => bits
    | .function => bits ||| layout.external
    | .other => layout.external
  | .apply parent child =>
    let previous := fieldFacts ds params g parent
    if parent.exposes params then
      join_argument previous (fieldFacts ds params g child) child.annotation layout
    else previous

-- Compute edges directly from syntax, independently of graph contents.
def inputs (ds : Declarations n) (params : List String) : Ty → List (Input n)
  | .atom head marks =>
    let ann := Input.literal (n := n) (annotations marks &&& (axisMask ||| layout.erased))
    match head with
    | .named name => if params.contains name then [ann] else [ann, nominal ds name]
    | .tuple => [ann]
    | .function => [ann, .literal layout.external]
    | .other => [.literal layout.external]
  | .apply parent child =>
    inputs ds params parent ++ if parent.exposes params then inputs ds params child else []

-- The transient failed-annotation marker is tested by graph_of. Neither
-- kind of declaration may propagate it. All other bits are explained by
-- source annotations, builtins, or references to declaration rows.
theorem field_inputs (ds : Declarations n) (params : List String) (g : Table n)
    (t : Ty) (b : Bit) (ordinary : b ≠ invalid) :
    has (fieldFacts ds params g t) b = true ↔
      ∃ x ∈ inputs ds params t, has (x.read g) b = true := by
  induction t with
  | atom h marks =>
    have ann := (emitted_masks 0 (annotations marks)).2.2
    cases h with
    | named name =>
      by_cases formal : name ∈ params <;>
        simp [fieldFacts, inputs, formal, ann, Input.read, has_union]
    | _ => simp [fieldFacts, inputs, ann, Input.read, has_union]
  | apply parent child hp hc =>
    cases sel : parent.exposes params <;>
      simp [fieldFacts, inputs, sel, argument_bit, ordinary, hp, hc, or_and_right, exists_or]

-- A single read-only source of all ones represents every constant.
-- Its incident edge masks select exactly the bits of each literal. All
-- actual declarations keep their original indices, including aliases.
def extend (g : Table n) : Table (n + 1) := Fin.lastCases (~~~0) g

def Input.field (mask : UInt64) : Input n → Field (n + 1)
  | .ref i => ⟨[i.castSucc], mask⟩
  | .literal word => ⟨[Fin.last n], word &&& mask⟩

private theorem extend_last (g : Table n) (b : Bit) :
    has (extend g (Fin.last n)) b = true := by
  rw [extend, Fin.lastCases_last]
  change (~~~(0 : BitVec 64)).getLsbD b.val = true
  rw [BitVec.getLsbD_not]
  simp [b.isLt]

private theorem extend_old (g : Table n) (v : Fin n) : extend g v.castSucc = g v := by
  simp [extend]

private theorem read_literal (g : Table n) (mask : UInt64) (x : Input n) (b : Bit) :
    ((∃ i ∈ (x.field mask).inputs, has (extend g i) b = true) ∧
      has (x.field mask).mask b = true) ↔ has (x.read g) b = true ∧ has mask b = true := by
  cases x with
  | ref i => simp [Input.field, Input.read, extend_old]
  | literal bits =>
    have inter : has (bits &&& mask) b = true ↔ has bits b = true ∧ has mask b = true := by
      simp [has]
    simp [Input.field, Input.read, extend_last, inter]

def Declaration.mask (d : Declaration) : UInt64 :=
  if d.isAlias then aliasMask else fieldMask

def transfer (alias : Bool) (old child : UInt64) : UInt64 :=
  if alias then inherit_alias old child layout else inherit_field old child layout

private theorem transfer_eq (d : Declaration) (old child : UInt64) :
    transfer d.isAlias old child = merge_facts old child d.mask := by
  cases h : d.isAlias <;> simp only [transfer, Declaration.mask, h, Bool.false_eq_true,
    ↓reduceIte] <;> rfl

private theorem mask_clean (d : Declaration) : has d.mask invalid = false := by
  unfold Declaration.mask
  split <;> decide

private theorem merge_inputs (g : Table n) (old mask : UInt64) (xs : List (Input n)) (b : Bit) :
    has (readFields (extend g) (xs.map (Input.field mask)) old) b = true ↔
      has old b = true ∨ (∃ x ∈ xs, has (x.read g) b = true) ∧ has mask b = true := by
  rw [read_fields]
  simp only [List.mem_map]
  constructor
  · rintro (h | ⟨_, ⟨x, mem, rfl⟩, child, allows⟩)
    · exact Or.inl h
    · obtain ⟨source, permit⟩ := (read_literal ..).mp ⟨child, allows⟩
      exact Or.inr ⟨⟨x, mem, source⟩, permit⟩
  · rintro (h | ⟨⟨x, mem, source⟩, allows⟩)
    · exact Or.inl h
    · exact Or.inr ⟨_, ⟨x, mem, rfl⟩, (read_literal ..).mpr ⟨source, allows⟩⟩

def compileField (ds : Declarations n) (d : Declaration) (t : Ty) : List (Field (n + 1)) :=
  (inputs ds d.params t).map (Input.field d.mask)

private theorem bits_ext {x y : UInt64} (eq : ∀ b, has x b = true ↔ has y b = true) :
    x = y := by
  apply UInt64.eq_of_toBitVec_eq
  apply BitVec.eq_of_getLsbD_eq
  intro i hi
  exact Bool.eq_iff_iff.mpr (eq ⟨i, hi⟩)

theorem transfer_field (ds : Declarations n) (d : Declaration) (g : Table n)
    (old : UInt64) (t : Ty) :
    transfer d.isAlias old (fieldFacts ds d.params g t) =
      readFields (extend g) (compileField ds d t) old := by
  apply bits_ext
  intro b
  rw [transfer_eq, emitted_merge, compileField, merge_inputs]
  by_cases marker : b = invalid
  · simp [marker, mask_clean]
  · rw [field_inputs ds d.params g t b marker]

def collect (ds : Declarations n) (d : Declaration) (g : Table n) (old : UInt64)
    (fields : List Ty) : UInt64 :=
  fields.foldl (fun word t => transfer d.isAlias word (fieldFacts ds d.params g t)) old

private theorem collect_eq (ds : Declarations n) (d : Declaration) (g : Table n)
    (old : UInt64) (fields : List Ty) :
    collect ds d g old fields =
      readFields (extend g) (fields.flatMap (compileField ds d)) old := by
  induction fields generalizing old with
  | nil => rfl
  | cons t ts ih =>
    change collect ds d g (transfer d.isAlias old (fieldFacts ds d.params g t)) ts = _
    rw [ih, transfer_field]
    simp only [readFields, List.flatMap_cons, List.foldl_append]

-- Aliases have one target. Only a genuinely fieldless aggregate can
-- acquire the conservative external fact in finish_aggregate.
def opaqueFields (d : Declaration) : List (Field (n + 1)) :=
  if d.fields.isEmpty && (annotations d.marks &&& layout.pinned) != 0 then
    [⟨[Fin.last n], layout.external⟩]
  else []

private theorem finish_fields (d : Declaration) (g : Table n) (bits : UInt64) :
    finish_aggregate bits (annotations d.marks) d.fields.isEmpty layout =
      readFields (extend g) (opaqueFields d) bits := by
  apply bits_ext
  intro b
  rw [read_fields]
  simp [finish_aggregate, opaqueFields, Id.run, pure]
  repeat' split
  all_goals simp_all [extend_last, has_union]

def compileRow (ds : Declarations n) (i : Fin n) : Row (n + 1) :=
  let d := ds i
  ⟨i.castSucc, d.fields.flatMap (compileField ds d) ++ opaqueFields d⟩

def sourceWord (ds : Declarations n) (g : Table n) (i : Fin n) : UInt64 :=
  let d := ds i
  finish_aggregate (collect ds d g (g i) d.fields) (annotations d.marks) d.fields.isEmpty layout

def sourceUpdate (ds : Declarations n) (g : Table n) (i : Fin n) : Table n :=
  fun v => if v = i then sourceWord ds g i else g v

theorem source_commit (ds : Declarations n) (g : Table n) (i : Fin n) :
    extend (sourceUpdate ds g i) = commit (extend g) (compileRow ds i) := by
  funext v
  refine Fin.lastCases ?_ (fun w => ?_) v
  · have unequal : Fin.last n ≠ i.castSucc := by simp [Fin.ext_iff]; omega
    simp [extend, commit, compileRow, unequal]
  · by_cases h : w = i
    · subst w
      simp only [extend_old, sourceUpdate, sourceWord, commit, compileRow, ite_true, collect_eq]
      rw [finish_fields _ g]
      simp only [readFields, List.foldl_append]
    · have unequal : w.castSucc ≠ i.castSucc := by simpa [Fin.ext_iff] using h
      simp [extend_old, sourceUpdate, commit, compileRow, h, unequal]

def order (ds : Declarations n) := aliasIndices ds ++ adtIndices ds
def sourceRows (ds : Declarations n) := (order ds).map (compileRow ds)
def sourceEdges (ds : Declarations n) := (sourceRows ds).flatMap rowEdges
def sourcePass (ds : Declarations n) (g : Table n) := (order ds).foldl (sourceUpdate ds) g

theorem source_sweep (ds : Declarations n) (g : Table n) :
    extend (sourcePass ds g) = (sourceRows ds).foldl commit (extend g) := by
  unfold sourcePass sourceRows
  induction order ds generalizing g with
  | nil => rfl
  | cons i is ih =>
    rw [List.foldl_cons, ih, source_commit, List.map_cons, List.foldl_cons]

def sourceRun (ds : Declarations n) : Nat → Table n
  | 0 => initialGraph ds
  | k + 1 => sourcePass ds (sourceRun ds k)

private theorem source_run (ds : Declarations n) (k : Nat) :
    extend (sourceRun ds k) = runRows (sourceRows ds) (extend (initialGraph ds)) k := by
  induction k with
  | zero => rfl
  | succ k ih => rw [sourceRun, source_sweep, ih, runRows]

def stable (ds : Declarations n) (k : Nat) := sourceRun ds (k + 1) = sourceRun ds k

theorem source_convergence (ds : Declarations n) :
    (∃ k ≤ (missing (extend (initialGraph ds))).length, stable ds k) ∧
    (∀ k, stable ds k →
      extend (sourceRun ds k) = solve (sourceEdges ds) (extend (initialGraph ds))) := by
  obtain ⟨⟨k, bound, fixed⟩, agrees⟩ := row_convergence (sourceRows ds) (extend (initialGraph ds))
  constructor
  · refine ⟨k, bound, ?_⟩
    rw [← source_run, ← source_run] at fixed
    funext v
    simpa only [extend_old] using congrFun fixed v.castSucc
  · intro t done
    rw [source_run]
    apply agrees
    rw [← source_run, ← source_run, done]

/-! The diagnostic guards execute before each corresponding write. Compare
them with the fixed point without assuming that the early passes succeed. -/
def forbidden (d : Declaration) : UInt64 :=
  if d.isAlias then flag invalid else layout.lifo ||| flag invalid

def badField (ds : Declarations n) (g : Table n) (i : Fin n) (t : Ty) : Bool :=
  let value := fieldFacts ds (ds i).params g t
  (value &&& forbidden (ds i)) != 0 || crossing_conflict value t.annotation layout

def blocked (ds : Declarations n) (g : Table n) (i : Fin n) : Bool :=
  (ds i).fields.any (badField ds g i) ||
    (!(ds i).isAlias && crossing_conflict (sourceWord ds g i) (annotations (ds i).marks) layout)

def checks (ds : Declarations n) (g : Table n) : List (Fin n) → Bool
  | [] => true
  | i :: rest => !blocked ds g i && checks ds (sourceUpdate ds g i) rest

def changed (ds : Declarations n) (g : Table n) : List (Fin n) → Bool
  | [] => false
  | i :: rest =>
    (g i != sourceWord ds g i) || changed ds (sourceUpdate ds g i) rest

def accepted (ds : Declarations n) (k : Nat) : Prop :=
  (∀ j ≤ k, checks ds (sourceRun ds j) (order ds) = true) ∧
  (∀ j < k, changed ds (sourceRun ds j) (order ds) = true) ∧
  changed ds (sourceRun ds k) (order ds) = false

private def Below (x y : UInt64) : Prop := ∀ b, has x b = true → has y b = true
private def Included (g h : Table n) : Prop := ∀ i, Below (g i) (h i)

private theorem incl_trans {g h t : Table n} (p : Included g h) (q : Included h t) :
    Included g t := fun v b present => q v b (p v b present)

private theorem incl_eq {g h : Table n} (p : Included g h) (q : Included h g) : g = h :=
  funext fun i => bits_ext fun b => ⟨p i b, q i b⟩

private theorem more_conflicts {x y : UInt64} (le : Below x y) (required : UInt64) :
    conflict x required = true → conflict y required = true := by
  rw [conflict_iff, conflict_iff]
  rintro (h | ⟨a, need, present⟩)
  · exact Or.inl h
  · exact Or.inr ⟨a, need, present.imp_left (le _)⟩

private theorem fields_grow (ds : Declarations n) (params : List String) (t : Ty)
    {g h : Table n} (le : Included g h) :
    Below (fieldFacts ds params g t) (fieldFacts ds params h t) := by
  induction t with
  | atom head marks =>
    intro b bit
    cases head with
    | named name =>
      have reads : Below ((nominal ds name).read g) ((nominal ds name).read h) := by
        cases nominal ds name with
        | literal _ => exact fun _ p => p
        | ref i => exact le i
      by_cases h : name ∈ params
      · simpa [fieldFacts, h] using bit
      · simp [fieldFacts, h, has_union] at bit ⊢
        exact bit.imp_right (reads b)
    | _ => exact bit
  | apply parent child hp hc =>
    intro b bit
    cases exposed : parent.exposes params with
    | false =>
      simp only [fieldFacts, exposed, Bool.false_eq_true, ↓reduceIte] at bit ⊢
      exact hp b bit
    | true =>
      simp only [fieldFacts, exposed, ↓reduceIte, argument_bit] at bit ⊢
      exact bit.imp (hp b) (Or.imp (hc b) (And.imp_right (more_conflicts hc _)))

private theorem grows (ds : Declarations n) (g : Table n) (i : Fin n) :
    Included g (sourceUpdate ds g i) := by
  intro v b present
  rw [← extend_old (sourceUpdate ds g i), source_commit, commit_iff]
  exact Or.inl (by rwa [extend_old])

private theorem update_mono (ds : Declarations n) {g h : Table n} (le : Included g h) (i : Fin n) :
    Included (sourceUpdate ds g i) (sourceUpdate ds h i) := by
  have lifted : Included (extend g) (extend h) := by
    intro v
    refine Fin.lastCases ?_ (fun w => ?_) v
    · exact fun b _ => extend_last h b
    · simpa only [extend_old] using le w
  intro v b
  rw [← extend_old (sourceUpdate ds g i), ← extend_old (sourceUpdate ds h i),
    source_commit, source_commit, commit_iff, commit_iff]
  rintro (old | ⟨e, edge, dst, child, allowed⟩)
  · exact Or.inl (lifted _ _ old)
  · exact Or.inr ⟨e, edge, dst, lifted _ _ child, allowed⟩

private theorem forbidden_grows {x y : UInt64} (le : Below x y) (d : Declaration) :
    (x &&& forbidden d != 0) = true → (y &&& forbidden d != 0) = true := by
  unfold forbidden
  split
  · rw [flag_present, flag_present]
    exact le _
  · change (x &&& (flag (restriction .order) ||| flag invalid) != 0) = true → _
    have test (a : UInt64) :
        (a &&& (flag (restriction .order) ||| flag invalid) != 0) = true ↔
         has a (restriction .order) = true ∨ has a invalid = true := by
      rw [← flag_present, ← flag_present]
      have dist (l r : UInt64) : a &&& (l ||| r) = (a &&& l) ||| (a &&& r) := by
        apply bits_ext
        intro b
        simp [has, and_or_left]
      simp only [dist, bne_iff_ne, ne_eq, UInt64.or_eq_zero_iff]
      grind
    exact (test y).mpr ∘ Or.imp (le _) (le _) ∘ (test x).mp

private theorem blocked_mono (ds : Declarations n) {g h : Table n} (le : Included g h) (i : Fin n) :
    blocked ds g i = true → blocked ds h i = true := by
  simp only [blocked, badField, emitted_conflict, Bool.or_eq_true, Bool.and_eq_true,
    List.any_eq_true]
  rintro (⟨t, field, bad⟩ | ⟨adt, bad⟩)
  · have child := fields_grow ds (ds i).params t le
    exact Or.inl ⟨t, field, bad.imp (forbidden_grows child _) (more_conflicts child _)⟩
  · have word : Below (sourceWord ds g i) (sourceWord ds h i) := by
      simpa [sourceUpdate] using (update_mono ds le i i)
    exact Or.inr ⟨adt, more_conflicts word _ bad⟩

private theorem pass_extends (ds : Declarations n) (g : Table n) (rows : List (Fin n)) :
    Included g (rows.foldl (sourceUpdate ds) g) := by
  induction rows generalizing g with
  | nil => exact fun _ _ h => h
  | cons i rest ih => exact incl_trans (grows ds g i) (ih _)

private theorem head_fixed (ds : Declarations n) (g : Table n) (i : Fin n)
    (rest : List (Fin n)) (fixed : (i :: rest).foldl (sourceUpdate ds) g = g) :
    sourceUpdate ds g i = g ∧ rest.foldl (sourceUpdate ds) g = g := by
  rw [List.foldl_cons] at fixed
  have head := incl_eq (pass_extends ds (sourceUpdate ds g i) rest)
    (by rw [fixed]; exact grows ds g i)
  rw [fixed] at head
  exact ⟨head, by rwa [head] at fixed⟩

theorem change_flag (ds : Declarations n) (g : Table n) (rows : List (Fin n)) :
    changed ds g rows = false ↔ rows.foldl (sourceUpdate ds) g = g := by
  induction rows with
  | nil => simp [changed]
  | cons i rest ih =>
    constructor
    · intro quiet
      simp only [changed, Bool.or_eq_false_iff, bne_eq_false_iff_eq] at quiet
      have head : sourceUpdate ds g i = g := by
        funext v
        by_cases same : v = i <;> simp [sourceUpdate, same, quiet.1]
      rw [List.foldl_cons, head, ← ih, ← head]
      exact quiet.2
    · intro fixed
      obtain ⟨head, tail⟩ := head_fixed ds g i rest fixed
      have eq : sourceWord ds g i = g i := by simpa [sourceUpdate] using congrFun head i
      simp [changed, eq, head, ih.mpr tail]

private theorem checks_before (ds : Declarations n) {g h : Table n} (le : Included g h)
    (rows : List (Fin n)) : checks ds h rows = true → checks ds g rows = true := by
  induction rows generalizing g h with
  | nil => exact id
  | cons i rest ih =>
    simp only [checks, Bool.and_eq_true, Bool.not_eq_true']
    rintro ⟨allowed, next⟩
    refine ⟨?_, ih (update_mono ds le i) next⟩
    cases flag : blocked ds g i with
    | false => rfl
    | true => exact Bool.noConfusion (allowed.symm.trans (blocked_mono ds le i flag))

private theorem stable_checks (ds : Declarations n) (g : Table n) (rows : List (Fin n))
    (fixed : rows.foldl (sourceUpdate ds) g = g) :
    checks ds g rows = true ↔ ∀ i ∈ rows, blocked ds g i = false := by
  induction rows with
  | nil => simp [checks]
  | cons i rest ih =>
    obtain ⟨head, tail⟩ := head_fixed ds g i rest fixed
    simp [checks, head, ih tail]

def solvedGraph (ds : Declarations n) : Table n :=
  fun v => solve (sourceEdges ds) (extend (initialGraph ds)) v.castSucc

private theorem stable_value (ds : Declarations n) {k : Nat} (done : stable ds k) :
    sourceRun ds k = solvedGraph ds := by
  funext v
  exact (extend_old _ v).symm.trans (congrFun ((source_convergence ds).2 k done) v.castSucc)

private theorem first_stable (ds : Declarations n) (k : Nat) (fixed : stable ds k) :
    ∃ j ≤ k, stable ds j ∧ ∀ i < j, ¬ stable ds i := by
  induction k using Nat.strongRecOn with
  | ind k ih =>
    by_cases earlier : ∃ i < k, stable ds i
    · obtain ⟨i, lt, done⟩ := earlier
      obtain ⟨j, le, ok⟩ := ih i lt done
      exact ⟨j, Nat.le_trans le (Nat.le_of_lt lt), ok⟩
    · exact ⟨k, Nat.le_refl _, fixed, fun i lt ok => earlier ⟨i, lt, ok⟩⟩

-- An accepted traversal is bounded by the number of initially missing
-- facts. A conflict discovered early cannot disappear on a later pass.
-- This concerns the graph loop after graph_of's separate bound precheck.
theorem graph_acceptance (ds : Declarations n) :
    (∃ k ≤ (missing (extend (initialGraph ds))).length, accepted ds k) ↔
    ∀ i ∈ order ds, blocked ds (solvedGraph ds) i = false := by
  constructor
  · rintro ⟨k, _, passed, _, quiet⟩
    have fixed := (change_flag ..).mp quiet
    rw [← stable_value ds (k := k) fixed]
    exact (stable_checks ds _ _ fixed).mp (passed k (Nat.le_refl _))
  · intro permitted
    obtain ⟨k, bound, fixed⟩ := (source_convergence ds).1
    obtain ⟨j, le, done, first⟩ := first_stable ds k fixed
    refine ⟨j, Nat.le_trans le bound, ?_, ?_, (change_flag ..).mpr done⟩
    · intro i earlier
      have trace : Included (sourceRun ds i) (sourceRun ds j) := by
        clear done first le
        induction earlier with
        | refl => exact fun _ _ h => h
        | step _ ih => exact incl_trans ih (pass_extends ds _ (order ds))
      apply checks_before ds trace
      rw [stable_checks ds _ _ done, stable_value ds done]
      exact permitted
    · intro i earlier
      cases quiet : changed ds (sourceRun ds i) (order ds) with
      | true => rfl
      | false => exact (first i earlier ((change_flag ..).mp quiet)).elim

def typeOrigin (ds : Declarations n) (params : List String) (t : Ty) (b : Bit) : Prop :=
  ∃ x ∈ inputs ds params t, match x with
    | .literal bits => has bits b = true
    | .ref i => Origin (sourceEdges ds) (extend (initialGraph ds)) i.castSucc b

theorem source_paths (ds : Declarations n) {k : Nat} (ok : accepted ds k)
    (i : Fin n) (b : Bit) :
    has (sourceRun ds k i) b = true ↔
      Origin (sourceEdges ds) (extend (initialGraph ds)) i.castSucc b := by
  have done : stable ds k := (change_flag ..).mp ok.2.2
  rw [stable_value ds done, solvedGraph, solution_paths]

theorem type_paths (ds : Declarations n) {k : Nat} (ok : accepted ds k)
    (params : List String) (t : Ty) (b : Bit) (ordinary : b ≠ invalid) :
    has (fieldFacts ds params (sourceRun ds k) t) b = true ↔ typeOrigin ds params t b := by
  rw [field_inputs ds params _ t b ordinary, typeOrigin]
  apply exists_congr
  intro x
  cases x with
  | literal _ => rfl
  | ref i => simp only [Input.read, source_paths ds ok]

private theorem axis_paths (ds : Declarations n) {k : Nat} (ok : accepted ds k)
    (params : List String) (t : Ty) (a : Axis) :
    has (fieldFacts ds params (sourceRun ds k) t) (restriction a) = true ↔
      typeOrigin ds params t (restriction a) :=
  type_paths ds ok params t _ (by cases a <;> decide)

-- At an annotated type, report either an intrinsically inconsistent
-- requirement or a conflicting restriction with a path into this module.
theorem source_conflict (ds : Declarations n) {k : Nat} (ok : accepted ds k)
    (params : List String) (t : Ty) (required : UInt64) :
    crossing_conflict (fieldFacts ds params (sourceRun ds k) t) required layout = true ↔
      malformedUsage required = true ∨ ∃ a, has required (positive a) = true ∧
        (typeOrigin ds params t (restriction a) ∨ has required (restriction a) = true) := by
  simp only [emitted_conflict, conflict_iff, axis_paths ds ok]

theorem source_crossing (ds : Declarations n) {k : Nat} (ok : accepted ds k)
    (actual expected : Ty) :
    crossing_conflict (fieldFacts ds [] (sourceRun ds k) actual)
      (crossing_defaults (fieldFacts ds [] (sourceRun ds k) expected) layout) layout = false ↔
    ∀ a, typeOrigin ds [] actual (restriction a) → typeOrigin ds [] expected (restriction a) := by
  simp only [emitted_conflict, emitted_defaults, default_crossing, fits_axes, axis_paths ds ok]

-- Function and closure signatures inspect declared wrappers for erasure.
-- They use graph facts for restrictions, plus the closure's inferred
-- result, independently of whether those facts contain the erased tag.
structure TypedSignature (arity : Nat) where
  result : Ty
  inferred : UInt64
  argument : Fin arity → Ty

def Ty.erased (t : Ty) := t.annotation &&& layout.erased != 0

def contract (ds : Declarations n) (g : Table n)
    (provided expected : TypedSignature arity) : Prop :=
  let facts := fieldFacts ds [] g
  provided.result.erased = expected.result.erased ∧
  crossing_conflict (facts provided.result ||| provided.inferred)
    (crossing_defaults (facts expected.result ||| expected.inferred) layout) layout = false ∧
  ∀ i, (provided.argument i).erased = (expected.argument i).erased ∧
    crossing_conflict (facts (expected.argument i))
      (crossing_defaults (facts (provided.argument i)) layout) layout = false

theorem source_signature (ds : Declarations n) {k : Nat} (ok : accepted ds k)
    (provided expected : TypedSignature arity) :
    contract ds (sourceRun ds k) provided expected ↔
      provided.result.erased = expected.result.erased ∧
      (∀ a, (typeOrigin ds [] provided.result (restriction a) ∨
         has provided.inferred (restriction a) = true) →
        typeOrigin ds [] expected.result (restriction a) ∨
          has expected.inferred (restriction a) = true) ∧
      ∀ i, (provided.argument i).erased = (expected.argument i).erased ∧
        ∀ a, typeOrigin ds [] (expected.argument i) (restriction a) →
          typeOrigin ds [] (provided.argument i) (restriction a) := by
  simp only [contract, emitted_conflict, emitted_defaults, default_crossing, fits_axes,
    has_union, axis_paths ds ok]

/-! Separate source arenas and the module's owner/parameter bound list.
Only mode and ghost entries carry a mark. Other trait bounds contribute
nothing to the bit union. -/
structure Aggregate where
  name : String
  generics : List String
  copyable : Bool
  variants : List (List Ty)

structure Alias where
  name : String
  params : List String
  target : Ty

structure Bound where
  owner : String
  param : String
  mark : Option Mark

structure Module where
  adts : List Aggregate
  aliases : List Alias
  bounds : List Bound

def Module.bound (u : Module) (owner param : String) : List Mark :=
  u.bounds.filterMap fun b =>
    if b.owner == owner && b.param == param then b.mark else none

def Module.preflight (u : Module) : Bool :=
  u.bounds.all fun b => b.owner == b.param ||
    !crossing_conflict 0 (annotations (u.bound b.owner b.param)) layout

def Module.declarations (u : Module) : Declarations (u.adts.length + u.aliases.length) :=
  Fin.addCases
    (fun i : Fin u.adts.length =>
      let a := u.adts.get i
      ⟨a.name, a.generics, u.bound a.name a.name, .aggregate a.copyable a.variants⟩)
    (fun i : Fin u.aliases.length =>
      let a := u.aliases.get i
      ⟨a.name, a.params, [], .alias a.target⟩)

theorem module_seeds (u : Module) :
    (∀ i : Fin u.adts.length,
      let a := u.adts.get i
      initialGraph u.declarations (i.castAdd u.aliases.length) =
        (annotations (u.bound a.name a.name) &&& (axisMask ||| layout.erased)) |||
          (if a.copyable then 0 else layout.owned)) ∧
    (∀ i : Fin u.aliases.length,
      initialGraph u.declarations (i.natAdd u.adts.length) = layout.external) := by
  simp [initialGraph, Module.declarations, emitted_seed]

private theorem split_range (m n : Nat) :
    List.finRange (m + n) = (List.finRange m).map (Fin.castAdd n) ++
      (List.finRange n).map (Fin.natAdd m) := by
  apply List.ext_getElem
  · simp
  · intro i hi hj
    by_cases left : i < m
    · rw [List.getElem_append_left (by simpa using left)]
      simp
    · rw [List.getElem_append_right (by simpa using Nat.le_of_not_lt left)]
      simp [Fin.ext_iff]
      omega

theorem module_order (u : Module) :
    order u.declarations =
      (List.finRange u.aliases.length).map (Fin.natAdd u.adts.length) ++
      (List.finRange u.adts.length).map (Fin.castAdd u.aliases.length) := by
  unfold order adtIndices aliasIndices
  rw [split_range]
  have keep {α : Type} (xs : List α) : xs.filter (fun _ => true) = xs := by
    induction xs <;> simp_all
  have skip {α : Type} (xs : List α) : xs.filter (fun _ => false) = [] := by
    induction xs <;> simp_all
  simp [List.filter_map, Function.comp_def, Declaration.isAlias, Module.declarations, keep, skip]

def Module.accepts (u : Module) (k : Nat) : Prop :=
  u.preflight = true ∧ accepted u.declarations k

theorem module_acceptance (u : Module) :
    (∃ k ≤ (missing (extend (initialGraph u.declarations))).length, u.accepts k) ↔
      (∀ b ∈ u.bounds, b.owner ≠ b.param →
        conflict 0 (annotations (u.bound b.owner b.param)) = false) ∧
      ∀ i ∈ order u.declarations, blocked u.declarations (solvedGraph u.declarations) i = false := by
  rw [← graph_acceptance]
  have pre : u.preflight = true ↔ ∀ b ∈ u.bounds, b.owner ≠ b.param →
      conflict 0 (annotations (u.bound b.owner b.param)) = false := by
    simp only [Module.preflight, List.all_eq_true, Bool.or_eq_true, beq_iff_eq, Bool.not_eq_true',
      emitted_conflict]
    grind
  simp only [Module.accepts, pre]
  constructor
  · rintro ⟨k, limit, bounds, accepted⟩
    exact ⟨bounds, k, limit, accepted⟩
  · rintro ⟨bounds, k, limit, accepted⟩
    exact ⟨k, limit, bounds, accepted⟩

/-! Indexed reads used by modes_4axis, modal_signatures and modal_calls.
A missing list contributes no words. Pool, type and literal accessors
include the AST's get_or defaults. first and len are stored in 32 bits. -/
structure Span where
  first : UInt32
  len : UInt32

structure Arena where
  lists : UInt32 → Option Span
  pool : Nat → UInt32
  absent : UInt32
  kind : UInt32 → UInt8
  a : UInt32 → UInt32
  b : UInt32 → UInt32
  literal : UInt32 → UInt64
  named : UInt8
  modes : UInt32
  ghost : UInt32
  measure : UInt32
  ghostDecl : UInt32

def Arena.word (r : Arena) (list : UInt32) (i : UInt64) : UInt32 :=
  match r.lists list with
  | none => r.absent
  | some span => r.pool (span.first.toUInt64 + i).toNat

def Arena.value (r : Arena) (list : UInt32) (i : UInt64) :=
  r.literal (r.a (r.word list i))

def Arena.wrapper (r : Arena) (t : UInt32) :=
  if r.kind t != r.named then Wrapper.Plain
  else type_wrapper (r.a t) r.modes r.ghost r.measure

theorem emitted_wrapper (r : Arena) (t : UInt32) :
    r.wrapper t = if r.kind t = r.named then
      (if r.a t = r.modes then .Modes
       else if r.a t = r.ghost ∨ r.a t = r.measure then .Ghost else .Plain)
    else .Plain := by
  by_cases named : r.kind t = r.named <;> by_cases mode : r.a t = r.modes <;>
    by_cases ghost : r.a t = r.ghost <;> by_cases measure : r.a t = r.measure <;>
    simp [Arena.wrapper, type_wrapper, Id.run, pure, named, mode, ghost, measure] <;> rfl

-- Finite derivations of the simultaneous base_type and annotation reads.
-- A cycle without a plain base has no derivation.
inductive Decode (r : Arena) : UInt32 → UInt32 → UInt64 → Prop where
  | plain {t} : r.wrapper t = .Plain → Decode r t t 0
  | mode {t base bits} : r.wrapper t = .Modes →
      Decode r (r.word (r.b t) 0) base bits →
      Decode r t base (r.value (r.b t) 1 ||| bits)
  | ghost {t base bits} : r.wrapper t = .Ghost →
      Decode r (r.word (r.b t) 0) base bits →
      Decode r t base (bits ||| layout.erased)

inductive Peels (r : Arena) : UInt32 → UInt32 → List Mark → Prop where
  | plain {t} : (r.kind t = r.named →
      r.a t ≠ r.modes ∧ r.a t ≠ r.ghost ∧ r.a t ≠ r.measure) → Peels r t t []
  | mode {t base marks} : r.kind t = r.named → r.a t = r.modes →
      Peels r (r.word (r.b t) 0) base marks →
      Peels r t base (.mode (r.value (r.b t) 1) :: marks)
  | ghost {t base marks} : r.kind t = r.named → r.a t ≠ r.modes →
      (r.a t = r.ghost ∨ r.a t = r.measure) →
      Peels r (r.word (r.b t) 0) base marks → Peels r t base (.ghost :: marks)

theorem wrapper_decode (r : Arena) (t base : UInt32) (bits : UInt64) :
    Decode r t base bits ↔ ∃ marks, Peels r t base marks ∧ annotations marks = bits := by
  constructor
  · intro h
    induction h with
    | plain w =>
      rw [emitted_wrapper] at w
      exact ⟨[], .plain (by grind), rfl⟩
    | mode w _ ih =>
      obtain ⟨marks, p, rfl⟩ := ih
      rw [emitted_wrapper] at w
      exact ⟨_, .mode (by grind) (by grind) p, rfl⟩
    | ghost w _ ih =>
      obtain ⟨marks, p, rfl⟩ := ih
      rw [emitted_wrapper] at w
      exact ⟨_, .ghost (by grind) (by grind)
        (by grind) p, rfl⟩
  · rintro ⟨marks, p, rfl⟩
    induction p with
    | plain h => exact .plain (by rw [emitted_wrapper]; grind)
    | mode h m _ ih => exact .mode (by rw [emitted_wrapper]; simp [h, m]) ih
    | ghost h m g _ ih => exact .ghost (by rw [emitted_wrapper]; simp [h, m, g]) ih

structure BoundNode where
  owner : UInt32
  param : UInt32
  traitRef : UInt32

structure TraitNode where
  name : UInt32
  args : UInt32

structure BoundArena extends Arena where
  bounds : UInt32 → Option BoundNode
  refs : UInt32 → Option TraitNode
  spell : UInt32 → String

-- Read an entry of m_bounds. Missing nodes/references and unrelated
-- traits leave the accumulator unchanged.
def BoundArena.step (r : BoundArena) (owner param : UInt32) (acc : UInt64) (i : UInt32) :=
  match r.bounds i with
  | none => acc
  | some b =>
    if bound_matches owner param b.owner b.param then
      match r.refs b.traitRef with
      | none => acc
      | some t =>
        let value := if t.name == r.modes then r.value t.args 0 else 0
        acc ||| bound_bits t.name r.modes r.ghostDecl value layout.erased
    else acc

def BoundArena.entry (r : BoundArena) (i : UInt32) : Option Bound := do
  let b ← r.bounds i
  let t ← r.refs b.traitRef
  let mark := if t.name = r.modes then some (Mark.mode (r.value t.args 0))
              else if t.name = r.ghostDecl then some Mark.ghost else none
  return ⟨r.spell b.owner, r.spell b.param, mark⟩

def BoundArena.read (r : BoundArena) (ids : List UInt32) (owner param : UInt32) :=
  ids.foldl (r.step owner param) 0

def BoundArena.source (r : BoundArena) (ids : List UInt32) (adts : List Aggregate)
    (aliases : List Alias) : Module := ⟨adts, aliases, ids.filterMap r.entry⟩

private theorem bound_test (owner param x y : UInt32) :
    bound_matches owner param x y = true ↔ x = owner ∧ y = param := by
  simp [bound_matches, Id.run, pure]
  split <;> grind

private theorem bound_value (name modes ghost : UInt32) (value : UInt64) :
    bound_bits name modes ghost (if name = modes then value else 0) layout.erased =
      if name = modes then value else if name = ghost then layout.erased else 0 := by
  simp [bound_bits, Id.run, pure]
  split <;> simp_all

theorem bound_decode (r : BoundArena)
    (intern : ∀ x y, r.spell x = r.spell y ↔ x = y)
    (ids : List UInt32) (adts : List Aggregate) (aliases : List Alias)
    (owner param : UInt32) :
    r.read ids owner param =
      annotations ((r.source ids adts aliases).bound (r.spell owner) (r.spell param)) := by
  suffices ∀ acc, ids.foldl (r.step owner param) acc =
      acc ||| annotations ((r.source ids adts aliases).bound (r.spell owner) (r.spell param)) by
    simpa [BoundArena.read] using this 0
  induction ids with
  | nil => simp [BoundArena.source, Module.bound, annotations]
  | cons i ids ih =>
    intro acc
    rw [List.foldl_cons, ih]
    cases b : r.bounds i with
    | none => simp [BoundArena.step, BoundArena.source, BoundArena.entry, Module.bound, b]
    | some row =>
      cases t : r.refs row.traitRef with
      | none => simp [BoundArena.step, BoundArena.source, BoundArena.entry, Module.bound, b, t]
      | some trait =>
        simp only [BoundArena.step, BoundArena.source, BoundArena.entry, Module.bound,
          b, t, Option.bind_eq_bind, Option.bind_some, pure, List.filterMap_cons,
          Bool.and_eq_true, beq_iff_eq, intern, bound_test, bound_value]
        by_cases ownerMatches : row.owner = owner ∧ row.param = param <;>
          by_cases mode : trait.name = r.modes <;> simp [ownerMatches, mode, annotations]
        all_goals try split
        all_goals try simp only [annotations, UInt64.or_zero]
        all_goals ac_rfl

def Ty.mentions (name : String) : Ty → Bool
  | .atom (.named x) _ => x == name
  | .atom _ _ => false
  | .apply parent child =>
    parent.mentions name || (parent.exposes [] && child.mentions name)

private theorem annotations_append (xs ys : List Mark) :
    annotations (xs ++ ys) = annotations xs ||| annotations ys := by
  induction xs with
  | nil => simp [annotations]
  | cons m xs ih => cases m <;> simp [annotations, ih] <;> ac_rfl

-- Accumulator in modal_types.requirements. Encountering an unconstrained
-- formal still disables concrete defaults, even though it adds no bits.
def BoundArena.collect (r : BoundArena) (ids : List UInt32) (owner : UInt32)
    (t : Ty) (s : UInt64 × Bool) (name : UInt32) : UInt64 × Bool :=
  if t.mentions (r.spell name) then (s.1 ||| r.read ids owner name, true) else s

def BoundArena.required (r : BoundArena) (ids : List UInt32) (owner : UInt32)
    (params : List UInt32) (t : Ty) (id : UInt32) (infer : UInt8) (facts : UInt64) :=
  let s := params.foldl (r.collect ids owner t) (t.annotation, false)
  if concrete_requirement s.2 id r.absent (r.kind id) infer then
    s.1 ||| crossing_defaults facts layout
  else s.1

private theorem select_concrete (generic : Bool) (id absent : UInt32) (kind infer : UInt8) :
    concrete_requirement generic id absent kind infer = true ↔
      generic = false ∧ id ≠ absent ∧ kind ≠ infer := by
  cases generic <;> simp [concrete_requirement, Id.run, pure]
  split <;> grind

theorem demand_selection (r : BoundArena)
    (intern : ∀ x y, r.spell x = r.spell y ↔ x = y)
    (ids : List UInt32) (adts : List Aggregate) (aliases : List Alias)
    (owner : UInt32) (params : List UInt32) (t : Ty) (id : UInt32) (infer : UInt8)
    (facts : UInt64) :
    let u := r.source ids adts aliases
    let used := params.filter (fun name => t.mentions (r.spell name))
    r.required ids owner params t id infer facts =
      if used = [] ∧ id ≠ r.absent ∧ r.kind id ≠ infer then t.annotation ||| defaults facts
      else t.annotation ||| annotations (used.flatMap (fun name =>
        u.bound (r.spell owner) (r.spell name))) := by
  let marks := fun name => (r.source ids adts aliases).bound (r.spell owner) (r.spell name)
  let matchesTy := fun name => t.mentions (r.spell name)
  have scan (xs : List UInt32) (bits : UInt64) (seen : Bool) :
      xs.foldl (r.collect ids owner t) (bits, seen) =
        (bits ||| annotations ((xs.filter matchesTy).flatMap marks),
          seen || !(xs.filter matchesTy).isEmpty) := by
    induction xs generalizing bits seen with
    | nil => simp [annotations]
    | cons x xs ih =>
      simp only [List.foldl_cons, BoundArena.collect, List.filter_cons]
      by_cases uses : matchesTy x = true
      · simp only [show t.mentions (r.spell x) = true from uses, uses, ite_true, ih,
          List.flatMap_cons, annotations_append, List.isEmpty_cons]
        simp [marks, bound_decode r intern ids adts aliases, UInt64.or_assoc]
      · simp [matchesTy] at uses
        simp [matchesTy, uses, ih]
  dsimp only [BoundArena.required]
  rw [scan]
  simp only [select_concrete, Bool.false_or, Bool.not_eq_false', List.isEmpty_iff,
    emitted_defaults, matchesTy, marks]
  split
  · rename_i h
    rw [h.1]
    simp [annotations]
  · rfl

theorem generic_axes (mask : UInt64) (a : Axis) :
    has (generic_restrictions mask layout) (restriction a) = true ↔
      has mask (restriction a) = true ∨ (a ≠ .order ∧ has mask (positive a) = false) := by
  have eq : generic_restrictions mask layout =
      ((mask &&& axisMask) ||| (if mask &&& layout.portable = 0 then layout.pinned else 0)) |||
      (if mask &&& layout.uncontended = 0 then layout.contended else 0) := by
    simp [generic_restrictions, Id.run, pure, restrictions, axisMask, layout]
    repeat' split
    all_goals simp_all
  have zero (b : Bit) : has 0 b = false := by simp [has]
  have inh (b : Bit) : has (mask &&& axisMask) b = true ↔
      has mask b = true ∧ has axisMask b = true := by simp [has]
  rw [eq]
  have self := (axis_mask_iff (restriction a)).mpr ⟨a, rfl⟩
  simp only [has_union, inh, self, layout, flag_absent]
  clear eq inh self
  cases a <;> split <;> split <;>
    simp_all +decide [restriction, positive]

-- Preserve the lazy read of the formal type on sink crossings.
def callRejected (actual required formal : UInt64) (moved exclusive : Bool) :=
  let order := if moved && (actual &&& layout.lifo != 0) then formal else 0
  loses_order actual required order moved layout ||
    call_conflict actual required exclusive layout

private theorem emitted_guards (actual required formal : UInt64) (moved exclusive : Bool) :
    callRejected actual required formal moved exclusive = true ↔
      (moved = true ∧ has actual (restriction .order) = true ∧
       ¬ (has formal (restriction .order) = true ∨ has required (restriction .order) = true)) ∨
      crossing_conflict actual required layout = true ∨
      (exclusive = true ∧ has actual (restriction .contention) = true) := by
  have extra : call_conflict actual required exclusive layout =
      (crossing_conflict actual required layout || (exclusive && (actual &&& layout.contended != 0))) := by
    simp [call_conflict, Id.run, pure]
    repeat' split
    all_goals simp_all
  simp only [callRejected, extra]
  simp [loses_order, Id.run, pure, layout, flag_absent]
  repeat' split
  all_goals simp_all [flag_absent, ← Bool.not_eq_true, has_union]

def actualOrigin (ds : Declarations n) (t : Ty) (extra : UInt64) (a : Axis) :=
  typeOrigin ds [] t (restriction a) ∨ has extra (restriction a) = true

theorem call_origins (ds : Declarations n) {k : Nat} (ok : accepted ds k)
    (actual formal : Ty) (extra required : UInt64) (moved exclusive : Bool) :
    callRejected (fieldFacts ds [] (sourceRun ds k) actual ||| extra) required
      (fieldFacts ds [] (sourceRun ds k) formal) moved exclusive = true ↔
      (moved = true ∧ actualOrigin ds actual extra .order ∧
        ¬ (typeOrigin ds [] formal (restriction .order) ∨ has required (restriction .order) = true)) ∨
      (malformedUsage required = true ∨ ∃ a, has required (positive a) = true ∧
        (actualOrigin ds actual extra a ∨ has required (restriction a) = true)) ∨
      (exclusive = true ∧ actualOrigin ds actual extra .contention) := by
  simp only [emitted_guards, emitted_conflict, conflict_iff, has_union, axis_paths ds ok,
    actualOrigin]

-- A TYPE_FUNCTION list stores (pass, type) pairs. A declaration or closure
-- list stores ParamNode references. The first word of a pair is the pass.
def pairWords : Nat := 2

def Span.count (span : Span) (paired : Bool) :=
  if paired then span.len.toNat / pairWords else span.len.toNat

def typeOffset (i : Nat) (paired : Bool) :=
  if paired then i * pairWords + 1 else i

theorem parameter_offset (span : Span) (paired : Bool) (i : Nat)
    (h : i < span.count paired) :
    let index := parameter_word (UInt64.ofNat i) paired (UInt64.ofNat pairWords)
    index.toNat = typeOffset i paired ∧ index.toNat < span.len.toNat ∧
      (span.first.toUInt64 + index).toNat = span.first.toNat + typeOffset i paired ∧
      (paired = true → (index - 1).toNat = i * pairWords) := by
  have len := span.len.toNat_lt
  have first := span.first.toNat_lt
  cases paired <;> simp [Span.count, typeOffset, parameter_word, Id.run, pure, pairWords,
    UInt64.toNat_add, UInt64.toNat_mul, UInt64.toNat_sub] at h ⊢ <;> omega

structure PackedSignature where
  params : UInt32
  result : UInt32
  inferred : UInt64
  paired : Bool

structure SignatureArena extends Arena where
  functionType : UInt8
  closureParams : UInt32 → UInt32
  closureResult : UInt32 → UInt32
  fnParams : UInt32 → UInt32
  fnResult : UInt32 → UInt32
  paramType : UInt32 → UInt32
  ty : UInt32 → Ty

structure Callable where
  closure : UInt32
  callable : UInt32
  base : UInt32
  payload : UInt64

def SignatureArena.selected (r : SignatureArena) (v : Callable) : Option PackedSignature :=
  match signature_source v.closure v.callable r.absent (r.kind v.base == r.functionType) with
  | .Closure => some ⟨r.closureParams v.closure, r.closureResult v.closure, v.payload, false⟩
  | .Declaration => some ⟨r.fnParams v.callable, r.fnResult v.callable, 0, false⟩
  | .FunctionType => some ⟨r.a v.base, r.b v.base, 0, true⟩
  | .Missing => none

def SignatureArena.lookup (r : SignatureArena) (v : Callable) : Option PackedSignature :=
  if v.closure ≠ r.absent then
    some ⟨r.closureParams v.closure, r.closureResult v.closure, v.payload, false⟩
  else if v.callable ≠ r.absent then
    some ⟨r.fnParams v.callable, r.fnResult v.callable, 0, false⟩
  else if r.kind v.base = r.functionType then some ⟨r.a v.base, r.b v.base, 0, true⟩
  else none

theorem signature_selection (r : SignatureArena) (v : Callable) :
    r.selected v = r.lookup v := by
  by_cases c : v.closure = r.absent <;> by_cases f : v.callable = r.absent <;>
    by_cases t : r.kind v.base = r.functionType <;>
    simp [SignatureArena.selected, SignatureArena.lookup, signature_source,
      Id.run, pure, c, f, t] <;> rfl

def SignatureArena.count (r : SignatureArena) (sig : PackedSignature) :=
  match r.lists sig.params with
  | some span => span.count sig.paired
  | none => 0

def SignatureArena.argument (r : SignatureArena) (sig : PackedSignature) (i : Nat) :=
  let pos := parameter_word (UInt64.ofNat i) sig.paired (UInt64.ofNat pairWords)
  let row := r.word sig.params pos
  r.ty (if sig.paired then row else r.paramType row)

-- Direct mathematical indexing, independent of the emitted arithmetic
-- and of the wrapping list_at accessor.
def SignatureArena.parameter (r : SignatureArena) (sig : PackedSignature) (i : Nat) :=
  let first := ((r.lists sig.params).getD ⟨0, 0⟩).first.toNat
  if sig.paired then r.ty (r.pool (first + (i * pairWords + 1)))
  else r.ty (r.paramType (r.pool (first + i)))

theorem parameter_decode (r : SignatureArena) (sig : PackedSignature) (i : Nat)
    (h : i < r.count sig) : r.argument sig i = r.parameter sig i := by
  cases e : r.lists sig.params with
  | none => simp [SignatureArena.count, e] at h
  | some span =>
    simp [SignatureArena.count, e] at h
    have same := (parameter_offset span sig.paired i h).2.2.1
    simp only [SignatureArena.argument, SignatureArena.parameter, Arena.word, e,
      Option.getD_some, same]
    cases sig.paired <;> rfl

-- The arithmetic count used for each signature, including zero arity.
theorem signature_count (span : Span) (paired : Bool) :
    (if paired then span.len.toUInt64 / UInt64.ofNat pairWords else span.len.toUInt64).toNat =
      span.count paired := by
  cases paired <;> simp [Span.count, pairWords, UInt64.toNat_div]

def SignatureArena.compare (r : SignatureArena) (ds : Declarations n) (g : Table n)
    (p e : PackedSignature) : Prop :=
  let facts := fieldFacts ds [] g
  r.count p = r.count e ∧
    (r.ty p.result).erased = (r.ty e.result).erased ∧
    signature_conflict (facts (r.ty p.result) ||| p.inferred)
      (facts (r.ty e.result) ||| e.inferred) false layout = false ∧
    ∀ i < r.count e, (r.argument p i).erased = (r.argument e i).erased ∧
      signature_conflict (facts (r.argument p i)) (facts (r.argument e i)) true layout = false

theorem packed_signature (r : SignatureArena) (ds : Declarations n) {k : Nat}
    (ok : accepted ds k) (p e : PackedSignature) :
    r.compare ds (sourceRun ds k) p e ↔
      r.count p = r.count e ∧
      (r.ty p.result).erased = (r.ty e.result).erased ∧
      (∀ a, actualOrigin ds (r.ty p.result) p.inferred a →
        actualOrigin ds (r.ty e.result) e.inferred a) ∧
      ∀ i < r.count e, (r.parameter p i).erased = (r.parameter e i).erased ∧
        ∀ a, typeOrigin ds [] (r.parameter e i) (restriction a) →
          typeOrigin ds [] (r.parameter p i) (restriction a) := by
  let ps : TypedSignature (r.count e) :=
    ⟨r.ty p.result, p.inferred, fun i => r.parameter p i.val⟩
  let es : TypedSignature (r.count e) :=
    ⟨r.ty e.result, e.inferred, fun i => r.parameter e i.val⟩
  have bridge : r.compare ds (sourceRun ds k) p e ↔
      r.count p = r.count e ∧ contract ds (sourceRun ds k) ps es := by
    simp only [SignatureArena.compare, contract, ps, es, Fin.forall_iff]
    apply and_congr_right
    intro same
    apply and_congr_right
    intro _
    apply and_congr_right
    intro _
    apply forall_congr'
    intro i
    apply forall_congr'
    intro hi
    rw [parameter_decode r e i hi, parameter_decode r p i (same ▸ hi)]
    rfl
  rw [bridge, source_signature ds ok]
  simp only [ps, es, actualOrigin, Fin.forall_iff]

-- The contract check returns early when either signature is missing.
-- Keep that branch visible. Resolution, including the existence of a
-- callable at a particular site, must be justified separately.
theorem selected_signature (r : SignatureArena) (ds : Declarations n) {k : Nat}
    (ok : accepted ds k) (actual expected : Callable) :
    (match r.selected expected, r.selected actual with
     | some e, some p => r.compare ds (sourceRun ds k) p e
     | _, _ => True) ↔
    ∀ e p, r.lookup expected = some e → r.lookup actual = some p →
      r.count p = r.count e ∧
      (r.ty p.result).erased = (r.ty e.result).erased ∧
      (∀ a, actualOrigin ds (r.ty p.result) p.inferred a →
        actualOrigin ds (r.ty e.result) e.inferred a) ∧
      ∀ i < r.count e, (r.parameter p i).erased = (r.parameter e i).erased ∧
        ∀ a, typeOrigin ds [] (r.parameter e i) (restriction a) →
          typeOrigin ds [] (r.parameter p i) (restriction a) := by
  rw [signature_selection, signature_selection]
  cases r.lookup expected <;> cases r.lookup actual <;> simp [packed_signature r ds ok]

def Ty.qualifiers : Ty → List Mark
  | .atom _ marks => marks
  | .apply p _ => p.qualifiers

private theorem type_annotation (t : Ty) : t.annotation = annotations t.qualifiers := by
  induction t with
  | atom => rfl
  | apply _ _ ih _ => exact ih

-- Combine the packed input reads with the solved graph. The supplied
-- formal tree must carry the decoded head's qualifiers. No condition is
-- imposed on which generics occur, the bound masks, or the extra value
-- facts (e.g. restrictions learned from a closure).
theorem call_selection (r : BoundArena)
    (intern : ∀ x y, r.spell x = r.spell y ↔ x = y)
    (ids : List UInt32) (adts : List Aggregate) (aliases : List Alias)
    {k : Nat} (ok : (r.source ids adts aliases).accepts k)
    (owner : UInt32) (params : List UInt32) (actual formal : Ty)
    (id base : UInt32) (infer : UInt8) (marks : Peels r.toArena id base formal.qualifiers)
    (extra : UInt64) (moved exclusive : Bool) :
    let u := r.source ids adts aliases
    let ds := u.declarations
    let facts := fieldFacts ds [] (sourceRun ds k)
    let used := params.filter (fun name => formal.mentions (r.spell name))
    let need := if used = [] ∧ id ≠ r.absent ∧ r.kind id ≠ infer then
        formal.annotation ||| defaults (facts formal)
      else formal.annotation ||| annotations (used.flatMap (fun name =>
        u.bound (r.spell owner) (r.spell name)))
    Decode r.toArena id base formal.annotation ∧
      (callRejected (facts actual ||| extra)
        (r.required ids owner params formal id infer (facts formal))
        (facts formal) moved exclusive = true ↔
       (moved = true ∧ actualOrigin ds actual extra .order ∧
         ¬ (typeOrigin ds [] formal (restriction .order) ∨ has need (restriction .order) = true)) ∨
       (malformedUsage need = true ∨ ∃ a, has need (positive a) = true ∧
         (actualOrigin ds actual extra a ∨ has need (restriction a) = true)) ∨
       (exclusive = true ∧ actualOrigin ds actual extra .contention)) := by
  dsimp only
  constructor
  · exact (wrapper_decode ..).mpr ⟨_, marks, (type_annotation formal).symm⟩
  · rw [demand_selection r intern ids adts aliases]
    exact call_origins _ ok.2 actual formal extra _ moved exclusive

/-!
Allocation in vesper-ast/src/lower.ves (mkt, lit, list_from and the
wrapper constructors). A write describes the lists before the append,
the data pushed, and arbitrary subsequent appends in the same arena.
The suffix is essential for a child built before its siblings or parent.
The lowering and traversal relations here are transcriptions. They do
not model tokenization or prove the producer respects arena capacity.
-/
def Appended {α : Type} (xs : List α) (id : UInt32) (chunk : List α) : Prop :=
  ∃ pre post, pre.length < UInt32.size ∧ id = UInt32.ofNat pre.length ∧
    xs = (pre ++ chunk) ++ post

theorem appended_read {α : Type} {xs chunk : List α} {id : UInt32}
    (h : Appended xs id chunk) (i : Nat) (bound : i < chunk.length) :
    xs[id.toNat + i]? = some chunk[i] := by
  rcases h with ⟨pre, post, fits, rfl, rfl⟩
  have index : (UInt32.ofNat pre.length).toNat = pre.length :=
    Nat.mod_eq_of_lt fits
  rw [index, List.append_assoc, List.getElem?_append_right (by omega),
    Nat.add_sub_cancel_left, List.getElem?_append_left bound, List.getElem?_eq_getElem bound]

private theorem allocated {α : Type} {xs : List α} {id : UInt32} {x : α}
    (h : Appended xs id [x]) : xs[id.toNat]? = some x :=
  appended_read h 0 (by simp)

structure TypeRow where
  kind : UInt8
  a : UInt32
  b : UInt32

def namedTag : UInt8 := 1
def tupleTag : UInt8 := 2
def functionTag : UInt8 := 3
def intLiteralTag : UInt8 := 6

structure Store where
  types : List TypeRow
  lists : List Span
  pool : List UInt32
  literals : List UInt64
  absent : UInt32
  modes : UInt32
  ghost : UInt32
  measure : UInt32
  ghostDecl : UInt32
  empty : lists[0]? = some ⟨0, 0⟩

def Store.node (s : Store) (i : UInt32) := s.types[i.toNat]?.getD ⟨0, 0, 0⟩

def Store.arena (s : Store) : Arena where
  lists := fun i => s.lists[i.toNat]?
  pool := fun i => s.pool[i]?.getD s.absent
  absent := s.absent
  kind := fun i => (s.node i).kind
  a := fun i => (s.node i).a
  b := fun i => (s.node i).b
  literal := fun i => s.literals[i.toNat]?.getD 0
  named := namedTag
  modes := s.modes
  ghost := s.ghost
  measure := s.measure
  ghostDecl := s.ghostDecl

inductive Listed (s : Store) : UInt32 → List UInt32 → Prop where
  | empty : Listed s 0 []
  | push {id first xs} : xs ≠ [] → xs.length < UInt32.size →
      Appended s.pool first xs →
      Appended s.lists id [⟨first, UInt32.ofNat xs.length⟩] → Listed s id xs

theorem list_from_reads (s : Store) {id : UInt32} {xs : List UInt32} (h : Listed s id xs) :
    (∃ span, s.arena.lists id = some span ∧ span.len.toNat = xs.length) ∧
    ∀ i (bound : i < xs.length), s.arena.word id (UInt64.ofNat i) = xs[i] := by
  cases h with
  | empty => exact ⟨⟨⟨0, 0⟩, s.empty, rfl⟩, by simp⟩
  | @push id first xs _ fits hp hl =>
    refine ⟨⟨_, allocated hl, Nat.mod_eq_of_lt fits⟩, ?_⟩
    intro i bound
    have firstBound := first.toNat_lt
    have add : (first.toUInt64 + UInt64.ofNat i).toNat = first.toNat + i := by
      simp [UInt64.toNat_add]
      unfold UInt32.size at fits
      omega
    simp only [Arena.word, Store.arena, allocated hl, add, appended_read hp i bound,
      Option.getD_some]

-- The nine successful token_text_is branches in front/parse.ves.
-- Token boundaries and the decision to consume a separator are upstream
-- of this list of words consumed by mode_mask.
def modeWord (text : String) : UInt64 :=
  if text = "copy" then 1
  else if text = "affine" then 2
  else if text = "linear" then 4
  else if text = "portable" then 8
  else if text = "pinned" then 16
  else if text = "uncontended" then 32
  else if text = "contended" then 64
  else if text = "unordered" then 128
  else if text = "lifo" then 256
  else 0

def modePosition (text : String) : Option Bit :=
  if text = "copy" then some 0
  else if text = "affine" then some 1
  else if text = "linear" then some 2
  else if text = "portable" then some (positive .portability)
  else if text = "pinned" then some (restriction .portability)
  else if text = "uncontended" then some (positive .contention)
  else if text = "contended" then some (restriction .contention)
  else if text = "unordered" then some (positive .order)
  else if text = "lifo" then some (restriction .order)
  else none

def modeMask (words : List String) : UInt64 :=
  words.foldl (fun acc text => acc ||| modeWord text) 0

private theorem mode_word_bit (text : String) (b : Bit) :
    has (modeWord text) b = true ↔ modePosition text = some b := by
  have equation : modeWord text = ((modePosition text).map flag).getD 0 := by
    unfold modeWord modePosition
    repeat' split
    all_goals first | rfl | contradiction
  rw [equation]
  cases modePosition text with
  | some bit => simp [has, flag, Fin.ext_iff, eq_comm]
  | none => simp [has]

theorem mode_mask_bits (words : List String) (b : Bit) :
    has (modeMask words) b = true ↔ ∃ word ∈ words, modePosition word = some b := by
  suffices ∀ acc : UInt64, has (words.foldl (fun bits text => bits ||| modeWord text) acc) b = true ↔
      has acc b = true ∨ ∃ word ∈ words, modePosition word = some b by
    simpa [modeMask, has] using this 0
  induction words with
  | nil => simp
  | cons word words ih =>
    intro acc
    simp only [List.foldl_cons, ih, List.mem_cons, or_and_right, exists_or, exists_eq_left]
    have h : has (acc ||| modeWord word) b = true ↔
        has acc b = true ∨ modePosition word = some b := by
      rw [← mode_word_bit]
      simp [has]
    rw [h, or_assoc]

-- wrap_mode_spec writes no nodes for zero bits. Its nonempty branch
-- allocates a literal, a literal type, the two words and a named type.
-- The ghost and measure forms instead allocate a unary named type.
inductive Wrapped (s : Store) (base : UInt32) : UInt32 → List Mark → Prop where
  | start : Wrapped s base base []
  | mode {inner marks lit flags args t words} :
      Wrapped s base inner marks → modeMask words ≠ 0 →
      Appended s.literals lit [modeMask words] →
      Appended s.types flags [⟨intLiteralTag, lit, 0⟩] →
      Listed s args [inner, flags] →
      Appended s.types t [⟨namedTag, s.modes, args⟩] →
      Wrapped s base t (.mode (modeMask words) :: marks)
  | ghost {inner marks args t name} :
      Wrapped s base inner marks → name ≠ s.modes → (name = s.ghost ∨ name = s.measure) →
      Listed s args [inner] → Appended s.types t [⟨namedTag, name, args⟩] →
      Wrapped s base t (.ghost :: marks)

private theorem type_row (s : Store) {i : UInt32} {row : TypeRow}
    (h : Appended s.types i [row]) :
    s.arena.kind i = row.kind ∧ s.arena.a i = row.a ∧ s.arena.b i = row.b := by
  simp [Store.arena, Store.node, allocated h]

theorem lowering_wrappers (s : Store) {base t : UInt32} {marks : List Mark}
    (plain : s.arena.kind base = s.arena.named → s.arena.a base ≠ s.arena.modes ∧
      s.arena.a base ≠ s.arena.ghost ∧ s.arena.a base ≠ s.arena.measure)
    (wrapped : Wrapped s base t marks) :
    Peels s.arena t base marks ∧ Decode s.arena t base (annotations marks) := by
  suffices Peels s.arena t base marks from
    ⟨this, (wrapper_decode ..).mpr ⟨_, this, rfl⟩⟩
  induction wrapped with
  | start => exact .plain plain
  | @mode inner marks lit flags args t words _ _ l f a ty ih =>
    obtain ⟨k, na, nb⟩ := type_row s ty
    have head : s.arena.word args 0 = inner := (list_from_reads s a).2 0 (by simp)
    have next : s.arena.word args 1 = flags := (list_from_reads s a).2 1 (by simp)
    have bits : s.arena.value (s.arena.b t) 1 = modeMask words := by
      rw [Arena.value, nb, next, (type_row s f).2.1]
      simp [Store.arena, allocated l]
    rw [← bits]
    exact .mode k na (by rw [nb, head]; exact ih)
  | @ghost inner marks args t name _ distinct marker a ty ih =>
    obtain ⟨k, na, nb⟩ := type_row s ty
    have head : s.arena.word args 0 = inner := (list_from_reads s a).2 0 (by simp)
    exact .ghost k (na ▸ distinct) (na ▸ marker) (by rw [nb, head]; exact ih)

-- lower.function_signature pushes an 8-bit pass widened to a word
-- followed by the type ID for each parameter.
def pairRows (params : List (UInt8 × UInt32)) : List UInt32 :=
  params.flatMap (fun p => [p.1.toUInt32, p.2])

private theorem pair_length (ps : List (UInt8 × UInt32)) :
    (pairRows ps).length = ps.length * pairWords := by
  induction ps with
  | nil => rfl
  | cons p ps ih =>
    change ([p.1.toUInt32, p.2] ++ pairRows ps).length = _
    simp [ih, Nat.succ_mul, Nat.add_comm, pairWords]
    omega

private theorem pair_element (ps : List (UInt8 × UInt32)) (i : Nat) (h : i < ps.length) :
    (pairRows ps)[i * pairWords]? = some ps[i].1.toUInt32 ∧
    (pairRows ps)[i * pairWords + 1]? = some ps[i].2 := by
  induction ps generalizing i with
  | nil => simp at h
  | cons p ps ih =>
    cases i with
    | zero => exact ⟨rfl, rfl⟩
    | succ i =>
      rw [Nat.succ_mul]
      exact ih i (by simpa using h)

theorem lowering_parameters (s : Store) {args : UInt32} (ps : List (UInt8 × UInt32))
    (packed : Listed s args (pairRows ps)) :
    (∃ span, s.arena.lists args = some span ∧
      (span.len.toUInt64 / UInt64.ofNat pairWords).toNat = ps.length) ∧
    ∀ i (h : i < ps.length),
      let slot := parameter_word (UInt64.ofNat i) true (UInt64.ofNat pairWords)
      s.arena.word args (slot - 1) = ps[i].1.toUInt32 ∧
      s.arena.word args slot = ps[i].2 := by
  obtain ⟨⟨span, atArgs, len⟩, reads⟩ := list_from_reads s packed
  have count : span.count true = ps.length := by
    simp [Span.count, len, pair_length, pairWords]
  refine ⟨⟨span, atArgs, (signature_count span true).trans count⟩, ?_⟩
  intro i h
  have offset := parameter_offset span true i (by rwa [count])
  let slot := parameter_word (UInt64.ofNat i) true (UInt64.ofNat pairWords)
  have first : (slot - 1).toNat = i * pairWords := offset.2.2.2 rfl
  have second : slot.toNat = i * pairWords + 1 := offset.1
  have read (j : UInt64) (bound : j.toNat < (pairRows ps).length) :
      some (s.arena.word args j) = (pairRows ps)[j.toNat]? := by
    rw [List.getElem?_eq_getElem bound, ← reads j.toNat bound, UInt64.ofNat_toNat]
  obtain ⟨pass, ty⟩ := pair_element ps i h
  constructor
  · apply Option.some.inj
    rw [read (slot - 1) (by rw [first, pair_length]; unfold pairWords; omega), first, pass]
  · apply Option.some.inj
    rw [read slot (by rw [← len]; exact offset.2.1), second, ty]

def Arena.values (r : Arena) (id : UInt32) : List UInt32 :=
  match r.lists id with
  | none => []
  | some span => List.ofFn (fun i : Fin span.len.toNat => r.word id (UInt64.ofNat i.val))

theorem listed_values (s : Store) {id : UInt32} {xs : List UInt32} (h : Listed s id xs) :
    s.arena.values id = xs := by
  obtain ⟨⟨span, atId, len⟩, read⟩ := list_from_reads s h
  simp only [Arena.values, atId]
  apply List.ext_getElem
  · simp [len]
  · intro i _ hi
    rw [List.getElem_ofFn]
    exact read i hi

-- The same interned keys are used for the first-hit declaration scan,
-- the lookup of Capsule and the parameter shadowing test. A resolved
-- module associates each declaration's key with its source spelling.
structure Symbols (ds : Declarations n) where
  spell : UInt32 → String
  key : Fin n → UInt32
  intern : ∀ i j, spell i = spell j ↔ i = j
  declaration : ∀ i, spell (key i) = (ds i).name
  capsule : UInt32
  sealed : spell capsule = "Capsule"

def Symbols.scan {ds : Declarations n} (names : Symbols ds) (key : UInt32) : Input n :=
  let test := fun i => names.key i == key
  if key == names.capsule then .literal layout.owned
  else match (adtIndices ds).find? test with
    | some i => .ref i
    | none =>
      match (aliasIndices ds).find? test with
      | some i => .ref i
      | none => .literal (builtin (names.spell key))

theorem nominal_scan (ds : Declarations n) (names : Symbols ds) (key : UInt32) :
    names.scan key = nominal ds (names.spell key) := by
  have equal (i : Fin n) : ((ds i).name == names.spell key) = (names.key i == key) := by
    apply Bool.eq_iff_iff.mpr
    rw [beq_iff_eq, beq_iff_eq, ← names.declaration, names.intern]
  have capsule : names.spell key = "Capsule" ↔ key = names.capsule := by
    rw [← names.sealed, names.intern]
  simp only [Symbols.scan, nominal, List.find?_append, equal, beq_iff_eq, capsule]
  cases (adtIndices ds).find? (fun i => names.key i == key) <;> rfl

def applyTypes (t : Ty) (children : List (UInt32 × Ty)) :=
  children.foldl (fun parent child => Ty.apply parent child.2) t

inductive LowerHead (s : Store) (spell : UInt32 → String) :
    UInt32 → Head → List UInt32 → Prop where
  | named {i name list children} : name ≠ s.absent → name ≠ s.modes →
      name ≠ s.ghost → name ≠ s.measure →
      Listed s list children → Appended s.types i [⟨namedTag, name, list⟩] →
      LowerHead s spell i (.named (spell name)) children
  | tuple {i list children} :
      Listed s list children → Appended s.types i [⟨tupleTag, list, 0⟩] →
      LowerHead s spell i .tuple children
  | function {i list result} :
      Appended s.types i [⟨functionTag, list, result⟩] → LowerHead s spell i .function []
  | other {i row} : row.kind ≠ namedTag → row.kind ≠ tupleTag → row.kind ≠ functionTag →
      Appended s.types i [row] → LowerHead s spell i .other []

-- Children outside the field traversal (e.g. function parameters)
-- remain encoded in the head. There is no depth or arity bound beyond
-- the representability conditions on writes to the actual arenas.
inductive LowerType (s : Store) (spell : UInt32 → String) : UInt32 → Ty → Prop where
  | build {base i head marks} (children : List (UInt32 × Ty)) :
      LowerHead s spell base head (children.map Prod.fst) →
      Wrapped s base i marks →
      (∀ child ∈ children, LowerType s spell child.1 child.2) →
      LowerType s spell i (applyTypes (.atom head marks) children)

private theorem lower_plain {s : Store} {spell : UInt32 → String}
    {base : UInt32} {head : Head} {ids : List UInt32} (h : LowerHead s spell base head ids) :
    s.arena.kind base = s.arena.named → s.arena.a base ≠ s.arena.modes ∧
      s.arena.a base ≠ s.arena.ghost ∧ s.arena.a base ≠ s.arena.measure := by
  cases h with
  | named _ m g d _ a =>
    rw [(type_row s a).2.1]
    exact fun _ => ⟨m, g, d⟩
  | tuple _ a =>
    rw [(type_row s a).1]
    exact fun e => (show tupleTag ≠ namedTag by decide) e |>.elim
  | function a =>
    rw [(type_row s a).1]
    exact fun e => (show functionTag ≠ namedTag by decide) e |>.elim
  | other n _ _ a => rw [(type_row s a).1]; exact fun e => (n e).elim

-- One iteration of field_facts at an unwrapped node. None means the
-- node is a leaf for propagation, including shadowing parameters.
def fieldStart (r : Arena) (ds : Declarations n) (names : Symbols ds)
    (g : Table n) (params : List UInt32) (base : UInt32) (marks : UInt64) :
    UInt64 × Option UInt32 :=
  let bits := annotation_facts marks layout
  let name := r.a base
  if r.kind base == namedTag then
    if params.contains name then (bits, none)
    else
      let inherited := if name == r.absent then layout.external else (names.scan name).read g
      (bits ||| inherited, if name == names.capsule then none else some (r.b base))
  else if r.kind base == functionTag then (bits ||| layout.external, none)
  else if r.kind base == tupleTag then (bits, some name)
  else (layout.external, none)

def childrenAt (r : Arena) (id : Option UInt32) : List UInt32 :=
  match id with
  | some list => r.values list
  | none => []

private theorem field_start (s : Store) (ds : Declarations n) (names : Symbols ds)
    (g : Table n) (params : List UInt32) (marks : List Mark)
    {base : UInt32} {head : Head} {ids : List UInt32}
    (h : LowerHead s names.spell base head ids) :
    let start := fieldStart s.arena ds names g params base (annotations marks)
    let t := Ty.atom head marks
    start.1 = fieldFacts ds (params.map names.spell) g t ∧
    childrenAt s.arena start.2 = if t.exposes (params.map names.spell) then ids else [] := by
  have contains (name : UInt32) :
      ((params.map names.spell).contains (names.spell name)) = params.contains name := by
    apply Bool.eq_iff_iff.mpr
    simp [List.mem_map, names.intern]
  cases h with
  | @named name list _ existsKey _ _ _ l a =>
    have capsule : names.spell name = "Capsule" ↔ name = names.capsule := by
      rw [← names.sealed, names.intern]
    have present : name ≠ s.arena.absent := existsKey
    obtain ⟨k, x, y⟩ := type_row s a
    simp only [fieldStart, k, x, y, beq_iff_eq, present, nominal_scan, fieldFacts,
      Ty.exposes, contains, Bool.and_eq_true, Bool.not_eq_true', bne_iff_ne, Ne, capsule]
    by_cases cap : name = names.capsule <;> cases sh : params.contains name <;>
      simp [childrenAt, cap, listed_values s l]
  | tuple l a =>
    obtain ⟨k, x, _⟩ := type_row s a
    simp only [fieldStart, k, x, fieldFacts, Ty.exposes]
    exact ⟨rfl, listed_values s l⟩
  | function a =>
    simp only [fieldStart, (type_row s a).1, fieldFacts, Ty.exposes]
    exact ⟨rfl, rfl⟩
  | other n t f a =>
    simp [fieldStart, (type_row s a).1, n, t, f, fieldFacts, Ty.exposes, childrenAt]

structure FieldRead where
  id : UInt32
  bits : UInt64
  declared : UInt64

def accumulate (inputs : List FieldRead) (initial : UInt64) :=
  inputs.foldl (fun bits x => join_argument bits x.bits x.declared layout) initial

-- The relation follows the AST reads in field_facts. The child IDs must
-- be exactly the listed pool words in order, including repeated children.
-- This relation has no semantic type tree as an argument.
inductive Traverse (r : Arena) (ds : Declarations n) (names : Symbols ds)
    (g : Table n) (params : List UInt32) : UInt32 → UInt64 → UInt64 → Prop where
  | read {id base marks} (rows : List FieldRead) :
      Decode r id base marks →
      rows.map FieldRead.id =
        childrenAt r (fieldStart r ds names g params base marks).2 →
      (∀ row ∈ rows, Traverse r ds names g params row.id row.declared row.bits) →
      Traverse r ds names g params id marks
        (accumulate rows (fieldStart r ds names g params base marks).1)

def readChild (ds : Declarations n) (params : List String) (g : Table n)
    (x : UInt32 × Ty) : FieldRead :=
  ⟨x.1, fieldFacts ds params g x.2, x.2.annotation⟩

private theorem fold_arguments (ds : Declarations n) (params : List String) (g : Table n)
    (children : List (UInt32 × Ty)) (t : Ty) :
    let parent := fieldFacts ds params g t
    (applyTypes t children).annotation = t.annotation ∧
    fieldFacts ds params g (applyTypes t children) =
      accumulate (if t.exposes params then children.map (readChild ds params g) else []) parent := by
  induction children generalizing t with
  | nil => simp [applyTypes, accumulate]
  | cons x xs ih =>
    change (applyTypes (.apply t x.2) xs).annotation = t.annotation ∧ _
    have step := ih (.apply t x.2)
    refine ⟨step.1, ?_⟩
    rw [show applyTypes t (x :: xs) = applyTypes (.apply t x.2) xs from rfl, step.2]
    cases h : t.exposes params <;>
      simp [Ty.exposes, h, fieldFacts, accumulate, readChild]

theorem lowering_traversal (s : Store) (ds : Declarations n) (names : Symbols ds)
    (g : Table n) (params : List UInt32) {id : UInt32} {t : Ty}
    (lowered : LowerType s names.spell id t) :
    Traverse s.arena ds names g params id t.annotation
      (fieldFacts ds (params.map names.spell) g t) := by
  induction lowered with
  | @build base id head marks children h w _ ih =>
    let formals := params.map names.spell
    let root := Ty.atom head marks
    let rows := if root.exposes formals then children.map (readChild ds formals g) else []
    have decode := (lowering_wrappers s (lower_plain h) w).2
    obtain ⟨initial, args⟩ := field_start s ds names g params marks h
    obtain ⟨ann, result⟩ := fold_arguments ds formals g children root
    rw [ann, result, ← initial]
    apply Traverse.read rows decode
    · rw [args]
      cases sel : root.exposes formals <;>
        simp [rows, root, formals] at sel ⊢ <;>
        simp [sel, List.map_map, Function.comp_def, readChild]
    · intro row mem
      unfold rows at mem
      split at mem
      · obtain ⟨x, member, rfl⟩ := List.mem_map.mp mem
        exact ih x member
      · simp at mem

theorem decode_unique {r : Arena} {id a b : UInt32} {x y : UInt64}
    (h : Decode r id a x) (j : Decode r id b y) : a = b ∧ x = y := by
  induction h generalizing b y with
  | plain w => cases j <;> grind
  | mode w _ ih =>
    cases j with
    | mode _ d => obtain ⟨rfl, rfl⟩ := ih d; exact ⟨rfl, rfl⟩
    | _ => grind
  | ghost w _ ih =>
    cases j with
    | ghost _ d => obtain ⟨rfl, rfl⟩ := ih d; exact ⟨rfl, rfl⟩
    | _ => grind

private theorem agree_rows (xs ys : List FieldRead)
    (same : xs.map FieldRead.id = ys.map FieldRead.id)
    (unique : ∀ x ∈ xs, ∀ y ∈ ys, x.id = y.id → x.declared = y.declared ∧ x.bits = y.bits) :
    xs = ys := by
  induction xs generalizing ys with
  | nil => simpa using same.symm
  | cons x xs ih =>
    cases ys with
    | nil => simp at same
    | cons y ys =>
      obtain ⟨e, rest⟩ := List.cons.inj same
      have h := unique x (by simp) y (by simp) e
      have heads : x = y := by cases x; cases y; simp_all
      rw [heads, ih ys rest (fun a ha b hb =>
        unique a (List.mem_cons_of_mem _ ha) b (List.mem_cons_of_mem _ hb))]

theorem traversal_unique {r : Arena} {ds : Declarations n} {names : Symbols ds}
    {g : Table n} {params : List UInt32} {id : UInt32} {x y u v : UInt64}
    (h : Traverse r ds names g params id x u) (j : Traverse r ds names g params id y v) :
    x = y ∧ u = v := by
  induction h generalizing y v with
  | read rows d ids _ ih =>
    cases j with
    | read rows' d' ids' children =>
      obtain ⟨rfl, rfl⟩ := decode_unique d d'
      have same : rows = rows' := by
        apply agree_rows rows rows' (ids.trans ids'.symm)
        intro x hx y hy eq
        exact ih x hx (eq.symm ▸ children y hy)
      rw [same]
      exact ⟨rfl, rfl⟩

theorem traversal_iff (s : Store) (ds : Declarations n) (names : Symbols ds)
    (g : Table n) (params : List UInt32) {id : UInt32} {t : Ty}
    (lowered : LowerType s names.spell id t) (declared bits : UInt64) :
    Traverse s.arena ds names g params id declared bits ↔
      declared = t.annotation ∧ bits = fieldFacts ds (params.map names.spell) g t := by
  have read := lowering_traversal s ds names g params lowered
  exact ⟨fun h => traversal_unique h read, by rintro ⟨rfl, rfl⟩; exact read⟩

theorem traversal_origins (s : Store) (ds : Declarations n) (names : Symbols ds)
    {k : Nat} (ok : accepted ds k) (params : List UInt32)
    {id : UInt32} {t : Ty} (lowered : LowerType s names.spell id t)
    (b : Bit) (ordinary : b ≠ invalid) :
    (∃ declared bits, Traverse s.arena ds names (sourceRun ds k) params id declared bits ∧
      has bits b = true) ↔ typeOrigin ds (params.map names.spell) t b := by
  simp only [traversal_iff s ds names _ params lowered]
  constructor
  · rintro ⟨_, _, ⟨rfl, rfl⟩, h⟩
    exact (type_paths ds ok _ t b ordinary).mp h
  · intro origin
    exact ⟨_, _, ⟨rfl, rfl⟩, (type_paths ds ok _ t b ordinary).mpr origin⟩

structure BoundStore where
  types : Store
  bounds : List BoundNode
  refs : List TraitNode
  spell : UInt32 → String
  intern : ∀ i j, spell i = spell j ↔ i = j

def BoundStore.table (s : BoundStore) : BoundArena :=
  ⟨s.types.arena, fun i => s.bounds[i.toNat]?, fun i => s.refs[i.toNat]?, s.spell⟩

-- mode_bound_ref and record_ghost_decl allocate different trait rows.
-- For a declaration, push_bound stores its name twice. For generic
-- parameters, owner and param may instead be different.
inductive PutTrait (s : BoundStore) : UInt32 → Option Mark → Prop where
  | mode {ref lit flags args words} :
      Appended s.types.literals lit [modeMask words] →
      Appended s.types.types flags [⟨intLiteralTag, lit, 0⟩] →
      Listed s.types args [flags] →
      Appended s.refs ref [⟨s.types.modes, args⟩] →
      PutTrait s ref (some (.mode (modeMask words)))
  | ghost {ref} : s.types.ghostDecl ≠ s.types.modes →
      Appended s.refs ref [⟨s.types.ghostDecl, 0⟩] →
      PutTrait s ref (some .ghost)
  | other {ref name args} : name ≠ s.types.modes → name ≠ s.types.ghostDecl →
      Appended s.refs ref [⟨name, args⟩] → PutTrait s ref none

inductive PutBound (s : BoundStore) : UInt32 → Bound → Prop where
  | push {id owner param ref m} : PutTrait s ref m →
      Appended s.bounds id [⟨owner, param, ref⟩] →
      PutBound s id ⟨s.spell owner, s.spell param, m⟩

theorem lowering_trait (s : BoundStore) {id : UInt32} {b : Bound} (h : PutBound s id b) :
    s.table.entry id = some b := by
  cases h with
  | push trait node =>
    cases trait with
    | @mode lit flags args words l f a t =>
      have first : s.types.arena.word args 0 = flags := (list_from_reads s.types a).2 0 (by simp)
      have value : s.types.arena.value args 0 = modeMask words := by
        rw [Arena.value, first, (type_row s.types f).2.1]
        simp [Store.arena, allocated l]
      simp [BoundArena.entry, BoundStore.table, allocated node, allocated t, value,
        show s.types.arena.modes = s.types.modes from rfl]
    | ghost distinct t =>
      have diff : s.types.ghostDecl ≠ s.types.arena.modes := distinct
      simp [BoundArena.entry, BoundStore.table, allocated node, allocated t, diff,
        show s.types.arena.ghostDecl = s.types.ghostDecl from rfl]
    | @other name args mode ghost t =>
      have m : name ≠ s.types.arena.modes := mode
      have g : name ≠ s.types.arena.ghostDecl := ghost
      simp [BoundArena.entry, BoundStore.table, allocated node, allocated t, m, g]

theorem lowering_bounds (s : BoundStore) (adts : List Aggregate) (aliases : List Alias)
    (entries : List (UInt32 × Bound)) (writes : ∀ e ∈ entries, PutBound s e.1 e.2)
    (owner param : UInt32) :
    s.table.read (entries.map Prod.fst) owner param =
      annotations ((Module.mk adts aliases (entries.map Prod.snd)).bound
        (s.spell owner) (s.spell param)) := by
  rw [bound_decode _ s.intern _ adts aliases]
  have rows : (entries.map Prod.fst).filterMap s.table.entry = entries.map Prod.snd := by
    induction entries with
    | nil => rfl
    | cons e rest ih =>
      simp only [List.map_cons, List.filterMap_cons, lowering_trait s (writes e (by simp))]
      rw [ih (fun x hx => writes x (List.mem_cons_of_mem _ hx))]
  rw [BoundArena.source, rows]
  rfl

theorem lowered_peel (s : Store) {spell : UInt32 → String}
    {id : UInt32} {t : Ty} (lowered : LowerType s spell id t) :
    ∃ base, Peels s.arena id base t.qualifiers := by
  have qualifiers (children : List (UInt32 × Ty)) (root : Ty) :
      (applyTypes root children).qualifiers = root.qualifiers := by
    induction children generalizing root with
    | nil => rfl
    | cons x _ ih => exact ih (.apply root x.2)
  cases lowered with
  | build children h w _ =>
    rw [qualifiers]
    exact ⟨_, (lowering_wrappers s (lower_plain h) w).1⟩

-- Exposed child words at a node with no shadowing declarations are
-- precisely the children visited by modal_types.mentions. A hit on
-- the root itself precedes the check for Capsule.
def matchName (r : Arena) (base name : UInt32) :=
  r.kind base = namedTag ∧ r.a base = name

inductive Occurs (r : Arena) (ds : Declarations n) (names : Symbols ds)
    (g : Table n) (name : UInt32) : UInt32 → Prop where
  | root {id base marks} : Decode r id base marks → matchName r base name →
      Occurs r ds names g name id
  | child {id base marks i} : Decode r id base marks →
      i ∈ childrenAt r (fieldStart r ds names g [] base marks).2 →
      Occurs r ds names g name i → Occurs r ds names g name id

private theorem matches_root (s : Store) (ds : Declarations n) (names : Symbols ds)
    (name : UInt32) (marks : List Mark) {base : UInt32} {head : Head} {ids : List UInt32}
    (h : LowerHead s names.spell base head ids) :
    matchName s.arena base name ↔ (Ty.atom head marks).mentions (names.spell name) = true := by
  cases h with
  | named _ _ _ _ _ a =>
    obtain ⟨k, x, _⟩ := type_row s a
    simp [matchName, k, x, Ty.mentions, names.intern]
  | tuple _ a => simp [matchName, (type_row s a).1, Ty.mentions, tupleTag, namedTag]
  | function a => simp [matchName, (type_row s a).1, Ty.mentions, functionTag, namedTag]
  | other n _ _ a => simp [matchName, (type_row s a).1, Ty.mentions, n]

private theorem mentions_apply (root : Ty) (xs : List (UInt32 × Ty)) (name : String) :
    (applyTypes root xs).mentions name = true ↔
      root.mentions name = true ∨
        root.exposes [] = true ∧ ∃ child ∈ xs, child.2.mentions name = true := by
  induction xs generalizing root with
  | nil => simp [applyTypes]
  | cons x xs ih =>
    rw [show applyTypes root (x :: xs) = applyTypes (.apply root x.2) xs from rfl, ih]
    simp only [Ty.mentions, Ty.exposes, Bool.or_eq_true, Bool.and_eq_true,
      List.mem_cons, or_and_right, exists_or, exists_eq_left]
    grind

theorem lowering_mentions (s : Store) (ds : Declarations n) (names : Symbols ds)
    (g : Table n) (name : UInt32) {id : UInt32} {t : Ty} (h : LowerType s names.spell id t) :
    Occurs s.arena ds names g name id ↔ t.mentions (names.spell name) = true := by
  induction h with
  | @build base id head marks children h w _ ih =>
    have decode := (lowering_wrappers s (lower_plain h) w).2
    have args := (field_start s ds names g [] marks h).2
    simp only [List.map_nil] at args
    rw [mentions_apply, ← matches_root s ds names name marks h]
    constructor
    · intro found
      cases found with
      | root d hit =>
        obtain ⟨rfl, rfl⟩ := decode_unique d decode
        exact .inl hit
      | child d member sub =>
        obtain ⟨rfl, rfl⟩ := decode_unique d decode
        rw [args] at member
        split at member
        · rename_i exposed
          obtain ⟨x, hx, rfl⟩ := List.mem_map.mp member
          exact .inr ⟨exposed, x, hx, (ih x hx).mp sub⟩
        · simp at member
    · rintro (hit | ⟨exposed, child, member, found⟩)
      · exact .root decode hit
      · apply Occurs.child decode _ ((ih child member).mpr found)
        rw [args]
        simp only [exposed, ite_true]
        exact List.mem_map_of_mem member

def readRequired (r : BoundArena) (ids : List UInt32) (owner : UInt32)
    (params : List UInt32) (found : UInt32 → Bool) (id : UInt32)
    (infer : UInt8) (declared facts : UInt64) :=
  let s := params.foldl (fun p name =>
    if found name then (p.1 ||| r.read ids owner name, true) else p) (declared, false)
  if concrete_requirement s.2 id r.absent (r.kind id) infer then
    s.1 ||| crossing_defaults facts layout
  else s.1

-- Two reads against the same accepted module. Neither the declared
-- masks nor the transferred graph bits are supplied by the caller.
-- Resolution of the function and construction of its formal list are
-- still upstream. The extra mask carries refinements learned in flow.
def checkReadCall (s : BoundStore) (ids : List UInt32)
    (ds : Declarations n) (names : Symbols ds) (g : Table n)
    (owner : UInt32) (params : List UInt32)
    (actualId formalId : UInt32) (infer : UInt8)
    (extra : UInt64) (moved exclusive : Bool) :=
  ∃ aAnn aBits fAnn fBits, ∃ occurs : UInt32 → Bool,
    (∀ name, occurs name = true ↔ Occurs s.types.arena ds names g name formalId) ∧
    Traverse s.types.arena ds names g [] actualId aAnn aBits ∧
    Traverse s.types.arena ds names g [] formalId fAnn fBits ∧
    callRejected (aBits ||| extra)
      (readRequired s.table ids owner params occurs formalId infer fAnn fBits)
      fBits moved exclusive = true

theorem lowered_call (s : BoundStore) (ids : List UInt32)
    (adts : List Aggregate) (aliases : List Alias)
    {k : Nat} (ok : (s.table.source ids adts aliases).accepts k)
    (names : Symbols (s.table.source ids adts aliases).declarations)
    (same : names.spell = s.spell)
    (owner : UInt32) (params : List UInt32) {actual formal : Ty} {actualId formalId : UInt32}
    (a : LowerType s.types names.spell actualId actual)
    (f : LowerType s.types names.spell formalId formal)
    (infer : UInt8) (extra : UInt64) (moved exclusive : Bool) :
    let u := s.table.source ids adts aliases
    let ds := u.declarations
    let g := sourceRun ds k
    let used := params.filter (fun name => formal.mentions (names.spell name))
    let need := if used = [] ∧ formalId ≠ s.types.absent ∧
        s.types.arena.kind formalId ≠ infer then
          formal.annotation ||| defaults (fieldFacts ds [] g formal)
      else formal.annotation ||| annotations (used.flatMap (fun name =>
        u.bound (names.spell owner) (names.spell name)))
    checkReadCall s ids ds names g owner params actualId formalId infer extra moved exclusive ↔
      (moved = true ∧ actualOrigin ds actual extra .order ∧
        ¬ (typeOrigin ds [] formal (restriction .order) ∨ has need (restriction .order) = true)) ∨
      (malformedUsage need = true ∨ ∃ axis, has need (positive axis) = true ∧
        (actualOrigin ds actual extra axis ∨ has need (restriction axis) = true)) ∨
      (exclusive = true ∧ actualOrigin ds actual extra .contention) := by
  obtain ⟨base, peel⟩ := lowered_peel s.types f
  have bridge := (call_selection s.table s.intern ids adts aliases ok owner params actual formal
    formalId base infer peel extra moved exclusive).2
  have occurs (key : UInt32) := lowering_mentions s.types _ names
    (sourceRun (s.table.source ids adts aliases).declarations k) key f
  simp only [checkReadCall, occurs, traversal_iff _ _ names _ [] a, traversal_iff _ _ names _ [] f,
    List.map_nil, same]
  constructor
  · rintro ⟨_, _, _, _, found, eq, ⟨rfl, rfl⟩, ⟨rfl, rfl⟩, rejected⟩
    have matched : found = fun name => formal.mentions (s.spell name) :=
      funext fun name => Bool.eq_iff_iff.mpr (eq name)
    subst found
    exact bridge.mp rejected
  · intro rejected
    exact ⟨_, _, _, _, (fun name => formal.mentions (s.spell name)), fun _ => Iff.rfl,
      ⟨rfl, rfl⟩, ⟨rfl, rfl⟩, bridge.mpr rejected⟩

end Vesper.ModalCorrespondence
