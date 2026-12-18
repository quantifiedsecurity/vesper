namespace Vesper.CutCorrespondence
open ScopedMemory

def fieldKind : UInt8 := 0
def sliceKind : UInt8 := 1
def unknownKind : UInt8 := 2
def namedKind : UInt8 := 3
def elementKind : UInt8 := 4

def descend : UInt8 := 0
def separate : UInt8 := 1
def overlap : UInt8 := 2

def RangeStep (s : LoanStep) :=
  s.kind = elementKind ∨ s.kind = sliceKind ∨ s.kind = namedKind

def EndBefore (ordered : Slot → Slot → Bool) (x y : LoanStep) (absent : Slot) : Prop :=
  if x.end ≠ absent ∧ y.start ≠ absent then x.end ≤ y.start
  else x.end_name ≠ absent ∧ y.start_name ≠ absent ∧ ordered x.end_name y.start_name = true

def SameRange (x y : LoanStep) (absent : Slot) :=
  (x.start ≠ absent ∨ x.start_name ≠ absent) ∧ (x.end ≠ absent ∨ x.end_name ≠ absent) ∧
    x.start = y.start ∧ x.end = y.end ∧ x.start_name = y.start_name ∧ x.end_name = y.end_name

def inputs (ordered : Slot → Slot → Bool) (x y : LoanStep) : LoanOrder :=
  ⟨ordered x.end_name y.start_name, ordered y.end_name x.start_name⟩

def projection (ordered : Slot → Slot → Bool) (x y : LoanStep) :=
  project (inputs ordered x y) x y

theorem emitted_before (ordered : Slot → Slot → Bool) (x y : LoanStep) (absent : Slot) :
    named_ends_before (ordered x.end_name y.start_name) x y absent = true ↔ EndBefore ordered x y absent := by
  simp [named_ends_before, EndBefore, Id.run, pure]
  grind

theorem emitted_same (x y : LoanStep) (absent : Slot) :
    same_named_interval x y absent = true ↔ SameRange x y absent := by
  simp [same_named_interval, SameRange, Id.run, pure]
  grind

theorem emitted_range (x : LoanStep) :
    is_range_step x = true ↔ RangeStep x := by
  simp [is_range_step, RangeStep, elementKind, namedKind, sliceKind, Id.run, pure]
  grind

theorem emitted_projection (ordered : Slot → Slot → Bool) (x y : LoanStep) (absent : Slot) :
    projection ordered x y absent =
      if x.kind = fieldKind ∧ y.kind = fieldKind then
        if x.start = y.start then descend else separate
      else if is_range_step x && is_range_step y then
        if named_ends_before (ordered x.end_name y.start_name) x y absent || named_ends_before (ordered y.end_name x.start_name) y x absent then separate
        else if x.kind == y.kind && same_named_interval x y absent then descend else overlap
      else overlap := by
  simp [projection, inputs, project, fieldKind, descend, separate, overlap, Id.run, pure]
  grind

/-- The implementation first accepts identical endpoints, including a
constant symbol. For distinct symbols it enters the queue only for two
in-bounds binding slots. -/
def endpointOrder (slots : Nat) (facts : List Edge) (i j : Slot) :=
  i == j || (decide (i.toNat < slots) && decide (j.toNat < slots) && reach slots facts i j)

variable {slots : Nat} {facts : List Edge} {env : Env} {written : Slot → Bool}
  {x y : LoanStep} {absent : Slot} {lo hi lo' hi' : Slot}

theorem endpoint_sound (run : Walk written env facts) (limits : Bounded slots facts)
    {i j : Slot} (yes : endpointOrder slots facts i j = true) : (env i).toNat ≤ (env j).toNat := by
  simp [endpointOrder, reach] at yes
  rcases yes with rfl | ⟨⟨bound, _⟩, accepted⟩
  · exact Nat.le_refl _
  · exact loan_order run limits bound accepted

def Represents (env : Env) (absent lit key value : Slot) :=
  (lit ≠ absent → lit = value) ∧ (key ≠ absent → env key = value)

structure Resolved (env : Env) (absent : Slot) (s : LoanStep) (lo hi : Slot) : Prop where
  range : RangeStep s
  lower : Represents env absent s.start s.start_name lo
  upper : Represents env absent s.end s.end_name hi
  literal : s.kind ≠ namedKind →
    s.start = lo ∧ s.end = hi ∧ s.start_name = absent ∧ s.end_name = absent

theorem before_sound (run : Walk written env facts) (limits : Bounded slots facts)
    (l : Resolved env absent x lo hi) (r : Resolved env absent y lo' hi')
    (yes : named_ends_before (endpointOrder slots facts x.end_name y.start_name) x y absent = true) :
    hi.toNat ≤ lo'.toNat := by
  rw [emitted_before, EndBefore] at yes
  split at yes
  · rename_i known
    rw [← l.upper.1 known.1, ← r.lower.1 known.2]
    exact UInt64.le_iff_toNat_le.mp yes
  · obtain ⟨first, second, accepted⟩ := yes
    rw [← l.upper.2 first, ← r.lower.2 second]
    exact endpoint_sound run limits accepted

theorem same_sound (l : Resolved env absent x lo hi) (r : Resolved env absent y lo' hi')
    (yes : same_named_interval x y absent = true) : lo = lo' ∧ hi = hi' := by
  rw [emitted_same] at yes
  have left := l.lower
  have right := r.lower
  have upper := l.upper
  have lower := r.upper
  unfold Represents at left right upper lower
  unfold SameRange at yes
  grind

theorem emitted_composition (view step : LoanStep) :
    compose_projection view step =
      if view.kind = sliceKind ∧ (step.kind = elementKind ∨ step.kind = sliceKind) ∧
          view.start < view.end ∧ step.start < step.end ∧ step.end ≤ view.end - view.start then
        some { step with start := view.start + step.start, «end» := view.start + step.end }
      else none := by
  simp [compose_projection, elementKind, sliceKind, Id.run, pure]
  grind

inductive Piece where
  | field (id : Slot)
  | index (i : Nat)

abbrev Address := List Piece

/-- A slice shifts the origin of the next index. An element consumes
that index. The same numerical interval therefore gives different
child coordinates for these two projection kinds. Unresolved steps
allow every address conservatively. -/
inductive Selects (env : Env) (absent : Slot) : List LoanStep → Nat → Address → Prop where
  | root {offset address} : Selects env absent [] offset address
  | field {s rest offset address symbol} : s.kind = fieldKind → s.start = symbol →
      Selects env absent rest 0 address →
      Selects env absent (s :: rest) offset (.field symbol :: address)
  | range {s rest offset address i lo hi} :
      Resolved env absent s lo hi → offset + lo.toNat ≤ i → i < offset + hi.toNat →
      Selects env absent rest (if s.kind = elementKind then 0 else offset + lo.toNat)
        (if s.kind = elementKind then address else .index i :: address) →
      Selects env absent (s :: rest) offset (.index i :: address)
  | unknown {s rest offset address} : s.kind = unknownKind →
      Selects env absent (s :: rest) offset address

def apart (order : Slot → Slot → Bool) (absent : Slot) :
    List LoanStep → List LoanStep → Prop
  | x :: xs, y :: ys =>
    let d := projection order x y absent
    if d = descend then apart order absent xs ys else d ≠ overlap
  | _, _ => False

private theorem nonfield (l : Resolved env absent x lo hi) : x.kind ≠ fieldKind := by
  rcases l.range with h | h | h <;> rw [h] <;> decide

private theorem no_range {x : LoanStep} (h : x.kind = fieldKind ∨ x.kind = unknownKind) :
    is_range_step x = false := by
  rw [← Bool.not_eq_true, emitted_range]
  unfold RangeStep
  rcases h with h | h <;> rw [h] <;> decide

private theorem projected_overlap {order : Slot → Slot → Bool} {xs ys : List LoanStep}
    (checked : apart order absent (x :: xs) (y :: ys))
    (bad : (x.kind ≠ fieldKind ∨ y.kind ≠ fieldKind) ∧
      (is_range_step x = false ∨ is_range_step y = false)) : False := by
  have ne : overlap ≠ descend := by decide
  simp only [apart, emitted_projection, Bool.and_eq_true] at checked
  grind

theorem paths_disjoint (run : Walk written env facts) (limits : Bounded slots facts)
    {xs ys : List LoanStep} {offset : Nat} {address : Address}
    (checked : apart (endpointOrder slots facts) absent xs ys)
    (left : Selects env absent xs offset address) (right : Selects env absent ys offset address) :
    False := by
  induction left generalizing ys with
  | root => cases ys <;> simp [apart] at checked
  | @field s rest offset addr symbol tag label _ ih =>
    cases right with
    | root => simp [apart] at checked
    | @field other tail _ _ _ tag' label' child =>
      simp only [apart, emitted_projection, tag, tag', label, label', and_self, ite_true] at checked
      exact ih checked child
    | unknown invalid =>
      exact projected_overlap checked ⟨.inr (by rw [invalid]; decide), .inl (no_range (.inl tag))⟩
  | @range s rest offset addr i start stop valid low high child ih =>
    cases right with
    | root => simp [apart] at checked
    | unknown invalid =>
      exact projected_overlap checked ⟨.inl (nonfield valid), .inr (no_range (.inr invalid))⟩
    | @range other tail _ _ _ first last valid' low' high' child' =>
      have different : ¬(s.kind = fieldKind ∧ other.kind = fieldKind) :=
        fun h => nonfield valid h.1
      simp only [apart, emitted_projection, different, ite_false, Bool.and_eq_true, emitted_range,
        valid.range, valid'.range, and_self, ite_true, Bool.or_eq_true, beq_iff_eq] at checked
      split at checked
      · rename_i earlier
        rcases earlier with yes | yes
        · have := before_sound run limits valid valid' yes
          omega
        · have := before_sound run limits valid' valid yes
          omega
      · split at checked
        · rename_i same
          obtain ⟨rfl, rfl⟩ := same_sound valid valid' same.2
          rw [← same.1] at child'
          exact ih (by simpa using checked) child'
        · simp [overlap, descend] at checked
  | unknown invalid =>
    cases ys with
    | nil => simp [apart] at checked
    | cons y ys =>
      exact projected_overlap checked ⟨.inl (by rw [invalid]; decide), .inl (no_range (.inr invalid))⟩

theorem compose_selected {view step joined : LoanStep} {tail : List LoanStep}
    {offset : Nat} {address : Address}
    (pair : compose_projection view step = some joined)
    (sel : Selects env absent (view :: step :: tail) offset address) :
    Selects env absent (joined :: tail) offset address := by
  rw [emitted_composition] at pair
  split at pair
  · rename_i good
    obtain ⟨v, kind, valid, ordered, fit⟩ := good
    obtain rfl := Option.some.inj pair
    have ne (other : UInt8) (e : elementKind ≠ other) (s : sliceKind ≠ other) :
        step.kind ≠ other := kind.elim (fun h => h ▸ e) (fun h => h ▸ s)
    have viewPlain : view.kind ≠ elementKind := by rw [v]; decide
    have wide := view.end.toNat_lt
    rw [UInt64.le_iff_toNat_le, UInt64.toNat_sub_of_le _ _ (UInt64.le_of_lt valid)] at fit
    rw [UInt64.lt_iff_toNat_lt] at ordered
    have first : (view.start + step.start).toNat = view.start.toNat + step.start.toNat := by
      rw [UInt64.toNat_add, Nat.mod_eq_of_lt]
      omega
    have second : (view.start + step.end).toNat = view.start.toNat + step.end.toNat := by
      rw [UInt64.toNat_add, Nat.mod_eq_of_lt]
      omega
    cases sel with
    | field h => rw [v] at h; contradiction
    | unknown h => rw [v] at h; contradiction
    | @range _ _ _ addr i l h p _ _ inner =>
      obtain ⟨rfl, rfl, _, _⟩ := p.literal (by rw [v]; decide)
      rw [ite_eq_right viewPlain, ite_eq_right viewPlain] at inner
      cases inner with
      | unknown unk => exact (ne unknownKind (by decide) (by decide) unk).elim
      | @range _ _ _ _ _ low high q le lt child =>
        obtain ⟨rfl, rfl, absentLo, absentHi⟩ := q.literal (ne namedKind (by decide) (by decide))
        apply Selects.range (lo := view.start + step.start) (hi := view.start + step.end)
        · refine ⟨q.range, ?_, ?_, ?_⟩ <;> simp [Represents, absentLo, absentHi]
        · rw [first, ← Nat.add_assoc]
          exact le
        · rw [second, ← Nat.add_assoc]
          exact lt
        · simpa only [first, Nat.add_assoc] using child
  · contradiction

theorem selected_prefix {before after : List LoanStep}
    (preserve : ∀ {start addr}, Selects env absent before start addr →
      Selects env absent after start addr)
    (prior : List LoanStep) {offset address}
    (sel : Selects env absent (prior ++ before) offset address) :
    Selects env absent (prior ++ after) offset address := by
  induction prior generalizing offset address with
  | nil => exact preserve sel
  | cons step prior ih =>
    cases sel with
    | field tag eq child => exact .field tag eq (ih child)
    | range valid low high child => exact .range valid low high (ih child)
    | unknown unk => exact .unknown unk

def pushProjection (prior : List LoanStep) (step : LoanStep) :=
  match prior.reverse with
  | [] => [step]
  | view :: rest =>
    match compose_projection view step with
    | none => prior ++ [step]
    | some combined => rest.reverse ++ [combined]

theorem push_selected (prior : List LoanStep) (step : LoanStep) (tail : List LoanStep)
    {offset address} (sel : Selects env absent (prior ++ step :: tail) offset address) :
    Selects env absent (pushProjection prior step ++ tail) offset address := by
  unfold pushProjection
  cases h : prior.reverse with
  | nil =>
    simp at h
    subst prior
    exact sel
  | cons view rest =>
    have eq : prior = rest.reverse ++ [view] := by
      rw [← List.reverse_reverse prior, h, List.reverse_cons]
    simp only
    cases composed : compose_projection view step with
    | none => simpa using sel
    | some combined =>
      rw [eq, List.append_assoc] at sel
      simp only [List.append_assoc, List.cons_append, List.nil_append] at sel ⊢
      exact selected_prefix (compose_selected composed) rest.reverse sel

theorem normalize_selected (steps prior : List LoanStep)
    {offset address} (sel : Selects env absent (prior ++ steps) offset address) :
    Selects env absent (steps.foldl pushProjection prior) offset address := by
  induction steps generalizing prior with
  | nil => simpa using sel
  | cons step tail ih => exact ih _ (push_selected prior step tail sel)

/-- A layout maps active fields or indices to slots in physical order.
Adjacent offsets give the full envelope including any trailing padding.
Offsets can be equal for empty slots. -/
structure Frame where
  slot : Piece → Option Nat
  unique : ∀ x y i, slot x = some i → slot y = some i → x = y
  offset : Nat → Nat
  increasing : ∀ i j, i ≤ j → offset i ≤ offset j

abbrev Layout := Address → Option Frame

inductive Located (layout : Layout) : Address → Address → Nat → Prop where
  | atom {prior byte} : layout prior = none → Located layout prior [] byte
  | child {prior byte part rest frame i} : layout prior = some frame →
      frame.slot part = some i → frame.offset i + byte < frame.offset (i+1) →
      Located layout (part :: prior) rest byte →
      Located layout prior (part :: rest) (frame.offset i + byte)

variable {layout : Layout} {prior path path' : Address} {byte other : Nat}

theorem located_unique (left : Located layout prior path byte)
    (right : Located layout prior path' other) (equal : byte = other) : path = path' := by
  induction left generalizing path' other with
  | atom empty =>
    cases right with
    | atom => rfl
    | child row => simp [empty] at row
  | @child prior byte part rest frame i row atPart bound _ ih =>
    cases right with
    | atom empty => simp [empty] at row
    | @child _ inner next tail item j here atNext limit below =>
      obtain rfl := Option.some.inj (row.symm.trans here)
      have same : i = j := by
        rcases Nat.lt_trichotomy i j with lt | eq | gt
        · have := frame.increasing (i+1) j lt
          omega
        · exact eq
        · have := frame.increasing (j+1) i gt
          omega
      subst j
      obtain rfl := frame.unique part next i atPart atNext
      rw [ih below (by omega)]

def Granted {width : Nat} (base : BitVec width) (layout : Layout)
    (env : Env) (absent : Slot) (steps : List LoanStep) (op : Op) : Prop :=
  ∃ address delta, Selects env absent steps 0 address ∧ Located layout [] address delta ∧
    base.toNat + delta < 2 ^ width ∧ op.address = (base + BitVec.ofNat width delta).toNat

variable {width : Nat} {base : BitVec width} {xs ys : List LoanStep}

theorem projected_bytes (run : Walk written env facts) (limits : Bounded slots facts)
    (checked : apart (endpointOrder slots facts) absent
      (xs.foldl pushProjection []) (ys.foldl pushProjection []))
    {left right : Op} (x : Granted base layout env absent xs left)
    (y : Granted base layout env absent ys right) :
    left.address ≠ right.address := by
  obtain ⟨a, i, pathA, locA, fitsA, addrA⟩ := x
  obtain ⟨b, j, pathB, locB, fitsB, addrB⟩ := y
  have exact (k : Nat) (fits : base.toNat + k < 2 ^ width) :
      (base + BitVec.ofNat width k).toNat = base.toNat + k := by
    rw [BitVec.toNat_add, BitVec.toNat_ofNat, Nat.mod_eq_of_lt (show k < 2 ^ width by omega),
      Nat.mod_eq_of_lt fits]
  intro collision
  rw [addrA, addrB, exact i fitsA, exact j fitsB] at collision
  obtain rfl := located_unique locA locB (Nat.add_left_cancel collision)
  exact paths_disjoint run limits checked (normalize_selected xs [] pathA)
    (normalize_selected ys [] pathB)

theorem projected_serializable (checkedRun : Walk written env facts) (limits : Bounded slots facts)
    (checked : apart (endpointOrder slots facts) absent
      (xs.foldl pushProjection []) (ys.foldl pushProjection []))
    {first second : List Op} {s t : State}
    (left : ∀ x ∈ first, Granted base layout env absent xs x)
    (right : ∀ y ∈ second, Granted base layout env absent ys y)
    (trace : Schedule first second s t) :
    t = ScopedMemory.run false second (ScopedMemory.run true first s) := by
  exact serializable trace (fun x hx y hy => .inl
    (projected_bytes checkedRun limits checked (left x hx) (right y hy)))

end Vesper.CutCorrespondence
