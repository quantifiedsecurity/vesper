/-
  Small models of Vesper's functional-programming rules, and what they satisfy.

  The models are written here, apart from the compiler: nothing below is
  extracted from an implementation.
  `packages/vesper-stage2/proofs/LinearCorrespondence.lean` relates the hole
  model of §2 to Stage 2's extracted ownership checks; the other models are
  checked against no implementation. Each theorem relates two separately
  defined things, such as a checking rule and a semantics, or a translation
  and the program it translates.

  1. Usage grades (§3.1, §4.2): sub-usage is inclusion of the permitted use
     counts, and scaling an owned capture by many calls is `bottom` exactly
     when some run of calls breaks the capture's grade. That a lent
     (stationary) capture scales to `many` is an assumption of the rule.
  2. Destination holes (`[T-HoleOpen]`, `[T-HoleFill]`, `[T-HoleLeaf]`,
     `[T-TryOpenHole]`, `[T-Abandon]`, §4.4): when a block the checker accepts
     returns its value, that value reads back whole, with no leaf from a deeper
     block; a block that gave up a hole returns none; no hole is consumed twice
     or stays unconsumed outside its block.
  3. Transient sequences (§5.3, §13.5): merging restores chunk density and
     keeps the elements; no trace of tail pushes changes what a snapshot reads.
     Work and span grades form a commutative pomonoid under fork-join with an
     interchange law.
  4. Stream projection (§7.3): draining a `TryStream` through the effectful
     adapter yields the items before the first error, and that error.
  5. Capability scope (§7.5): scope is a prefix of binder paths. Comparing
     nesting depths is necessary for it and not sufficient.
  6. Linear tokens (§8.5) and abortive hops (§10.1): case-of-case distribution
     keeps the token trace of every execution, and a zero live count at a hop
     means nothing acquired is left unreleased.
  7. Extraction (§9.2): with `$sync` called before every abortable action, the
     extracted program leaves the caller the same state as in-place mutation,
     and without it does not. Guarded slice prisms obey the lens laws, and a
     fuelled fold is `foldl` whenever the fuel covers the items.

  Core Lean 4.35 only; zero imports, zero `sorry`, and no axioms beyond Lean's
  `propext`, `Classical.choice` and `Quot.sound`.
-/

namespace Vesper.FunctionalBehavior

/-! ## 1. Usage grades -/

inductive SkewUsage where
  | zero | one | affine | many | bottom
  deriving DecidableEq, Repr

inductive InvocationMult where
  | erasedZero | once | many
  deriving DecidableEq, Repr

def skewSubusage : SkewUsage → SkewUsage → Bool
  | .zero, .zero => true
  | .many, .many | .many, .affine | .many, .one => true
  | .affine, .affine | .affine, .one => true
  | .one, .one => true
  | _, _ => false

def skewScaleCapture (q : InvocationMult) (u : SkewUsage) (stationaryLoan : Bool) : SkewUsage :=
  match q with
  | .erasedZero => .zero
  | .once => u
  | .many =>
    match u with
    | .zero => .zero
    | .many => .many
    | .affine | .one => if stationaryLoan then .many else .bottom
    | .bottom => .bottom

/-- The grades a runtime binding can have. -/
def Runtime (u : SkewUsage) : Prop := u = .one ∨ u = .affine ∨ u = .many

/-- What a grade means: how many times its binding may be used. -/
def Permits : SkewUsage → Nat → Prop
  | .zero, n => n = 0
  | .one, n => n = 1
  | .affine, n => n ≤ 1
  | .many, _ => True
  | .bottom, _ => False

def total : List Nat → Nat
  | [] => 0
  | k :: ks => k + total ks

theorem subusage_iff_inclusion (a e : SkewUsage) (ha : Runtime a) (he : Runtime e) :
    skewSubusage a e = true ↔ ∀ n, Permits e n → Permits a n := by
  rcases ha with rfl | rfl | rfl <;> rcases he with rfl | rfl | rfl
  all_goals simp [skewSubusage, Permits]
  · exact ⟨0, by omega, by omega⟩
  · exact ⟨0, by omega⟩
  · exact ⟨2, by omega⟩

theorem owned_capture_rejected_iff_some_run_breaks_grade (u : SkewUsage) (hu : Runtime u) :
    skewScaleCapture .many u false = .bottom ↔
      ∃ calls : List Nat, (∀ k ∈ calls, Permits u k) ∧ ¬ Permits u (total calls) := by
  rcases hu with rfl | rfl | rfl
  · simp only [skewScaleCapture, Bool.false_eq_true, ↓reduceIte, true_iff]
    exact ⟨[1, 1], by simp [Permits], by simp [Permits, total]⟩
  · simp only [skewScaleCapture, Bool.false_eq_true, ↓reduceIte, true_iff]
    exact ⟨[1, 1], by simp [Permits], by simp [Permits, total]⟩
  · simp [skewScaleCapture, Permits]

/-! ## 2. Destination holes

A checker that records each hole's age and whether it is filled, and apart from
it a machine that writes wherever it is told. The theorems say that whatever the
checker accepts, the machine's cells hold a whole value when its block ends. An
operation is a hole operation wherever the program does it, so a hole carried
through a queue, a closure or a call is the same hole. A handler that never
resumes ends the trace, and a trace that has not closed its block yields no
value. A fallible block ends either way: whole, or failed with the holes it gave
up. That no program drops a hole is linearity, which is assumed here, and so is
the release of what a failed block wrote. -/

inductive HoleSort where
  | inlineField | boxedCell
  deriving DecidableEq, Repr

/-- Whether a hole was given up, and whether its block has since failed and
    dropped the storage. -/
inductive GiveUp where
  | no | holding | released
  deriving DecidableEq, Repr

/-- What the checker records about one hole. -/
structure Hole where
  age : Nat
  sort : HoleSort
  filled : Bool
  gave : GiveUp := .no
  deriving DecidableEq, Repr

/-- A failing block drops every hole of its age. -/
def Hole.release (age : Nat) (h : Hole) : Hole :=
  if h.age = age then { h with gave := .released } else h

/-- The checker's context: every hole made so far, and how many hole blocks are
    open. -/
structure Ctx where
  holes : List Hole
  depth : Nat

/-- What a program does with holes, wherever in the program it does it. -/
inductive HoleOp where
  | openScope (sort : HoleSort)
  | closeScope
  | fillCtor (id : Nat) (sort : HoleSort) (children : Nat) (childSort : HoleSort)
  | fillLeaf (id : Nat) (sort : HoleSort) (valueAge : Nat)
  | giveUp (id : Nat)
  | failScope

/-- `[T-HoleOpen]`, the two ends of a block, `[T-HoleFill]`, `[T-HoleLeaf]` and
    `[T-Abandon]`. -/
def step (s : Ctx) : HoleOp → Option Ctx
  | .openScope sort => some ⟨s.holes ++ [⟨s.depth + 1, sort, false, .no⟩], s.depth + 1⟩
  | .closeScope =>
    if 0 < s.depth ∧ s.holes.all (fun h =>
        h.filled || decide (h.gave = .released) || decide (h.age ≠ s.depth)) then
      some ⟨s.holes, s.depth - 1⟩
    else none
  | .fillCtor id sort n childSort =>
    match s.holes[id]? with
    | none => none
    | some h =>
      if h.filled = false ∧ h.gave = .no ∧ h.sort = sort then
        some ⟨s.holes.set id { h with filled := true } ++
          List.replicate n ⟨h.age, childSort, false, .no⟩, s.depth⟩
      else none
  | .fillLeaf id sort valueAge =>
    match s.holes[id]? with
    | none => none
    | some h =>
      if h.filled = false ∧ h.gave = .no ∧ h.sort = sort ∧ valueAge ≤ h.age then
        some ⟨s.holes.set id { h with filled := true }, s.depth⟩
      else none
  | .giveUp id =>
    match s.holes[id]? with
    | none => none
    | some h =>
      if h.filled = false ∧ h.gave = .no then
        some ⟨s.holes.set id { h with gave := .holding }, s.depth⟩
      else none
  | .failScope =>
    if 0 < s.depth ∧ s.holes.all (fun h =>
        h.filled || decide (h.gave ≠ .no) || decide (h.age ≠ s.depth)) then
      some ⟨s.holes.map (Hole.release s.depth), s.depth - 1⟩
    else none

def run (s : Ctx) : List HoleOp → Option Ctx
  | [] => some s
  | op :: ops =>
    match step s op with
    | none => none
    | some s' => run s' ops

/-- One cell of the value under construction, as the machine holds it. -/
inductive Cell where
  | unwritten
  | leaf (valueAge : Nat)
  | node (first children : Nat)
  deriving DecidableEq, Repr

/-- The machine: it writes wherever it is told and checks nothing. -/
def write (m : List Cell) : HoleOp → List Cell
  | .openScope _ => m ++ [.unwritten]
  | .closeScope => m
  | .fillCtor id _ n _ => m.set id (.node m.length n) ++ List.replicate n .unwritten
  | .fillLeaf id _ a => m.set id (.leaf a)
  | .giveUp _ => m
  | .failScope => m

def exec (m : List Cell) : List HoleOp → List Cell
  | [] => m
  | op :: ops => exec (write m op) ops

/-- A finished value, holding the scope age of each leaf. -/
inductive Value where
  | leaf (valueAge : Nat)
  | node (children : List Value)

/-- Read the value rooted at a cell. An unwritten cell reads as nothing. -/
def readBack (m : List Cell) : Nat → Nat → Option Value
  | 0, _ => none
  | fuel + 1, i =>
    match m[i]? with
    | none => none
    | some .unwritten => none
    | some (.leaf a) => some (.leaf a)
    | some (.node first n) =>
      ((List.range n).mapM (fun j => readBack m fuel (first + j))).map .node

inductive Value.AllLe (bound : Nat) : Value → Prop where
  | leaf (a : Nat) (h : a ≤ bound) : Value.AllLe bound (.leaf a)
  | node (kids : List Value) (h : ∀ v ∈ kids, Value.AllLe bound v) :
      Value.AllLe bound (.node kids)

/-- What ties the checker's context to the machine's cells. -/
structure Agrees (s : Ctx) (m : List Cell) : Prop where
  same : m.length = s.holes.length
  openHere : ∀ (i : Nat) (h : Hole), s.holes[i]? = some h → h.filled = false →
    (h.gave = .no → h.age ≤ s.depth) ∧ m[i]? = some .unwritten
  written : ∀ (i : Nat) (h : Hole), s.holes[i]? = some h → h.filled = true →
    (∃ a, m[i]? = some (.leaf a) ∧ a ≤ h.age) ∨
    (∃ first n, m[i]? = some (.node first n) ∧ i < first ∧ first + n ≤ s.holes.length ∧
      ∀ j, j < n → ∃ k, s.holes[first + j]? = some k ∧ k.age = h.age ∧
        (k.gave = .released ↔ h.gave = .released))

theorem release_age (d : Nat) (h : Hole) : (h.release d).age = h.age := by
  unfold Hole.release; split <;> rfl

theorem release_filled (d : Nat) (h : Hole) : (h.release d).filled = h.filled := by
  unfold Hole.release; split <;> rfl

theorem release_together (d : Nat) (h k : Hole) (ha : k.age = h.age)
    (hg : k.gave = .released ↔ h.gave = .released) :
    (k.release d).gave = .released ↔ (h.release d).gave = .released := by
  unfold Hole.release
  by_cases e : h.age = d
  · simp [e, ha]
  · simp [e, ha, hg]

theorem agrees_empty : Agrees ⟨[], 0⟩ [] :=
  ⟨rfl, by simp, by simp⟩

/-- Every accepted step keeps the checker's record true of the cells. -/
theorem step_agrees (s s' : Ctx) (m : List Cell) (op : HoleOp) (ag : Agrees s m)
    (h : step s op = some s') : Agrees s' (write m op) := by
  cases op with
  | openScope sort =>
    simp only [step, Option.some.injEq] at h
    subst h
    have hlen := ag.same
    refine ⟨by simp [write, hlen], ?_, ?_⟩
    · intro i x hx hf
      by_cases hi : i < s.holes.length
      · simp only [List.getElem?_append_left hi] at hx
        have := ag.openHere i x hx hf
        refine ⟨fun hg => Nat.le_succ_of_le (this.1 hg), ?_⟩
        simpa [write, List.getElem?_append_left (hlen ▸ hi)] using this.2
      · rw [List.getElem?_append_right (Nat.le_of_not_lt hi)] at hx
        cases hk : i - s.holes.length with
        | zero =>
          rw [hk] at hx
          simp only [List.getElem?_cons_zero, Option.some.injEq] at hx
          subst hx
          have hie : i = m.length := by omega
          exact ⟨fun _ => Nat.le_refl _, by simp [write, hie]⟩
        | succ k => rw [hk] at hx; simp at hx
    · intro i x hx hf
      by_cases hi : i < s.holes.length
      · simp only [List.getElem?_append_left hi] at hx
        have hm : (write m (.openScope sort))[i]? = m[i]? := by
          simp [write, List.getElem?_append_left (hlen ▸ hi)]
        rcases ag.written i x hx hf with ⟨a, hc, ha⟩ | ⟨first, n, hc, h1, h2, h3⟩
        · exact .inl ⟨a, hm ▸ hc, ha⟩
        · refine .inr ⟨first, n, hm ▸ hc, h1, by simp; omega, fun j hj => ?_⟩
          obtain ⟨k, hk, hka⟩ := h3 j hj
          exact ⟨k, by rw [List.getElem?_append_left (by omega)]; exact hk, hka⟩
      · rw [List.getElem?_append_right (Nat.le_of_not_lt hi)] at hx
        cases hk : i - s.holes.length with
        | zero =>
          rw [hk] at hx
          simp only [List.getElem?_cons_zero, Option.some.injEq] at hx
          subst hx
          simp at hf
        | succ k => rw [hk] at hx; simp at hx
  | closeScope =>
    simp only [step] at h
    split at h
    · rename_i hc
      simp only [Option.some.injEq] at h
      subst h
      refine ⟨ag.same, ?_, ag.written⟩
      intro i x hx hf
      have := ag.openHere i x hx hf
      have hall := List.all_eq_true.mp hc.2 x (List.mem_of_getElem? hx)
      simp only [hf, Bool.false_or, Bool.or_eq_true, decide_eq_true_eq] at hall
      refine ⟨fun hg => ?_, this.2⟩
      have h1 := this.1 hg
      rcases hall with hr | hne
      · rw [hg] at hr; cases hr
      · simp only; omega
    · simp at h
  | fillCtor id sort n childSort =>
    simp only [step] at h
    cases hx : s.holes[id]? with
    | none => simp [hx] at h
    | some p =>
      simp only [hx] at h
      split at h
      · rename_i hc
        simp only [Option.some.injEq] at h
        subst h
        have hlen := ag.same
        have hid : id < s.holes.length := (List.getElem?_eq_some_iff.mp hx).1
        have hp := ag.openHere id p hx hc.1
        have oldH : ∀ i, i < s.holes.length → i ≠ id →
            (s.holes.set id { p with filled := true } ++
              List.replicate n ⟨p.age, childSort, false, .no⟩)[i]? = s.holes[i]? := by
          intro i hi hne
          rw [List.getElem?_append_left (by simpa using hi), List.getElem?_set_ne (Ne.symm hne)]
        have oldM : ∀ i, i < s.holes.length → i ≠ id →
            (write m (.fillCtor id sort n childSort))[i]? = m[i]? := by
          intro i hi hne
          simp only [write]
          rw [List.getElem?_append_left (by simp; omega), List.getElem?_set_ne (Ne.symm hne)]
        have kid : ∀ i x, ¬ i < s.holes.length →
            (s.holes.set id { p with filled := true } ++
              List.replicate n ⟨p.age, childSort, false, .no⟩)[i]? = some x →
            x = ⟨p.age, childSort, false, .no⟩ ∧ i - s.holes.length < n := by
          intro i x hi hix
          rw [List.getElem?_append_right (by simp; omega), List.length_set,
            List.getElem?_replicate] at hix
          split at hix
          · rename_i hlt
            simp only [Option.some.injEq] at hix
            exact ⟨hix.symm, hlt⟩
          · simp at hix
        have pid : (s.holes.set id { p with filled := true } ++
              List.replicate n ⟨p.age, childSort, false, .no⟩)[id]?
            = some { p with filled := true } := by
          rw [List.getElem?_append_left (by simpa using hid), List.getElem?_set_self hid]
        refine ⟨by simp [write, hlen], ?_, ?_⟩
        · intro i x hix hf
          by_cases hi : i < s.holes.length
          · have hne : i ≠ id := by
              intro e
              subst e
              rw [pid] at hix
              simp only [Option.some.injEq] at hix
              subst hix
              simp at hf
            rw [oldH i hi hne] at hix
            have := ag.openHere i x hix hf
            exact ⟨this.1, (oldM i hi hne).symm ▸ this.2⟩
          · obtain ⟨rfl, hlt⟩ := kid i x hi hix
            refine ⟨fun _ => hp.1 hc.2.1, ?_⟩
            simp only [write]
            rw [List.getElem?_append_right (by simp; omega), List.length_set,
              List.getElem?_replicate]
            simp [hlen, hlt]
        · intro i x hix hf
          by_cases hi : i < s.holes.length
          · by_cases hne : i = id
            · subst hne
              rw [pid] at hix
              simp only [Option.some.injEq] at hix
              subst hix
              refine .inr ⟨m.length, n, ?_, by omega, by simp; omega, fun j hj => ?_⟩
              · simp only [write]
                rw [List.getElem?_append_left (by simp; omega),
                  List.getElem?_set_self (by omega)]
              · refine ⟨⟨p.age, childSort, false, .no⟩, ?_, rfl, by simp [hc.2.1]⟩
                rw [List.getElem?_append_right (by simp; omega), List.length_set,
                  List.getElem?_replicate]
                have : m.length + j - s.holes.length = j := by omega
                simp [this, hj]
            · rw [oldH i hi hne] at hix
              rcases ag.written i x hix hf with ⟨a, hca, ha⟩ | ⟨first, k, hcn, h1, h2, h3⟩
              · exact .inl ⟨a, (oldM i hi hne).symm ▸ hca, ha⟩
              · refine .inr ⟨first, k, (oldM i hi hne).symm ▸ hcn, h1, by simp; omega,
                  fun j hj => ?_⟩
                obtain ⟨c, hcj, hage⟩ := h3 j hj
                by_cases hj' : first + j = id
                · rw [hj'] at hcj
                  rw [hx] at hcj
                  simp only [Option.some.injEq] at hcj
                  subst hcj
                  exact ⟨{ p with filled := true }, by simp only; rw [hj']; exact pid, hage⟩
                · exact ⟨c, (oldH _ (by omega) hj').symm ▸ hcj, hage⟩
          · obtain ⟨rfl, _⟩ := kid i x hi hix
            simp at hf
      · simp at h
  | fillLeaf id sort valueAge =>
    simp only [step] at h
    cases hx : s.holes[id]? with
    | none => simp [hx] at h
    | some p =>
      simp only [hx] at h
      split at h
      · rename_i hc
        simp only [Option.some.injEq] at h
        subst h
        have hlen := ag.same
        have hid : id < s.holes.length := (List.getElem?_eq_some_iff.mp hx).1
        have pid : (s.holes.set id { p with filled := true })[id]?
            = some { p with filled := true } := List.getElem?_set_self hid
        refine ⟨by simp [write, hlen], ?_, ?_⟩
        · intro i x hix hf
          have hne : i ≠ id := by
            intro e
            subst e
            rw [pid] at hix
            simp only [Option.some.injEq] at hix
            subst hix
            simp at hf
          rw [List.getElem?_set_ne (Ne.symm hne)] at hix
          have := ag.openHere i x hix hf
          exact ⟨this.1, by simpa [write, List.getElem?_set_ne (Ne.symm hne)] using this.2⟩
        · intro i x hix hf
          by_cases hne : i = id
          · subst hne
            rw [pid] at hix
            simp only [Option.some.injEq] at hix
            subst hix
            exact .inl ⟨valueAge, by simp [write, List.getElem?_set_self (hlen ▸ hid)], hc.2.2.2⟩
          · rw [List.getElem?_set_ne (Ne.symm hne)] at hix
            have hm : (write m (.fillLeaf id sort valueAge))[i]? = m[i]? := by
              simp [write, List.getElem?_set_ne (Ne.symm hne)]
            rcases ag.written i x hix hf with ⟨a, hca, ha⟩ | ⟨first, k, hcn, h1, h2, h3⟩
            · exact .inl ⟨a, hm ▸ hca, ha⟩
            · refine .inr ⟨first, k, hm ▸ hcn, h1, by simpa using h2, fun j hj => ?_⟩
              obtain ⟨c, hcj, hage⟩ := h3 j hj
              by_cases hj' : first + j = id
              · rw [hj'] at hcj
                rw [hx] at hcj
                simp only [Option.some.injEq] at hcj
                subst hcj
                exact ⟨{ p with filled := true }, by simp only; rw [hj']; exact pid, hage⟩
              · exact ⟨c, by rw [List.getElem?_set_ne (Ne.symm hj')]; exact hcj, hage⟩
      · simp at h
  | giveUp id =>
    simp only [step] at h
    cases hx : s.holes[id]? with
    | none => simp [hx] at h
    | some p =>
      simp only [hx] at h
      split at h
      · rename_i hc
        simp only [Option.some.injEq] at h
        subst h
        have hid : id < s.holes.length := (List.getElem?_eq_some_iff.mp hx).1
        have pid : (s.holes.set id { p with gave := .holding })[id]?
            = some { p with gave := .holding } := List.getElem?_set_self hid
        refine ⟨by simpa [write] using ag.same, ?_, ?_⟩
        · intro i x hix hf
          by_cases hne : i = id
          · subst hne
            rw [pid] at hix
            simp only [Option.some.injEq] at hix
            subst hix
            exact ⟨by simp, (ag.openHere i p hx hc.1).2⟩
          · rw [List.getElem?_set_ne (Ne.symm hne)] at hix
            exact ag.openHere i x hix hf
        · intro i x hix hf
          have hne : i ≠ id := by
            intro e
            subst e
            rw [pid] at hix
            simp only [Option.some.injEq] at hix
            subst hix
            simp [hc.1] at hf
          rw [List.getElem?_set_ne (Ne.symm hne)] at hix
          rcases ag.written i x hix hf with ⟨a, hca, ha⟩ | ⟨first, k, hcn, h1, h2, h3⟩
          · exact .inl ⟨a, hca, ha⟩
          · refine .inr ⟨first, k, hcn, h1, by simpa using h2, fun j hj => ?_⟩
            obtain ⟨c, hcj, hage, hrel⟩ := h3 j hj
            by_cases hj' : first + j = id
            · rw [hj'] at hcj
              rw [hx] at hcj
              simp only [Option.some.injEq] at hcj
              subst hcj
              refine ⟨{ p with gave := .holding }, by simp only; rw [hj']; exact pid, hage, ?_⟩
              simpa [hc.2] using hrel
            · exact ⟨c, by rw [List.getElem?_set_ne (Ne.symm hj')]; exact hcj, hage, hrel⟩
      · simp at h
  | failScope =>
    simp only [step] at h
    split at h
    · rename_i hc
      simp only [Option.some.injEq] at h
      subst h
      have back : ∀ (i : Nat) (x : Hole), (s.holes.map (Hole.release s.depth))[i]? = some x →
          ∃ y : Hole, s.holes[i]? = some y ∧ y.release s.depth = x := by
        intro i x hix
        simpa [List.getElem?_map, Option.map_eq_some_iff] using hix
      refine ⟨by simpa [write] using ag.same, ?_, ?_⟩
      · intro i x hix hf
        obtain ⟨y, hy, rfl⟩ := back i x hix
        rw [release_filled] at hf
        have := ag.openHere i y hy hf
        have hall := List.all_eq_true.mp hc.2 y (List.mem_of_getElem? hy)
        simp only [hf, Bool.false_or, Bool.or_eq_true, decide_eq_true_eq] at hall
        refine ⟨fun hg => ?_, this.2⟩
        have hne : y.age ≠ s.depth := by
          intro e
          simp [Hole.release, e] at hg
        have hyg : y.gave = .no := by simpa [Hole.release, hne] using hg
        have h1 := this.1 hyg
        rw [release_age]
        simp only
        omega
      · intro i x hix hf
        obtain ⟨y, hy, rfl⟩ := back i x hix
        rw [release_filled] at hf
        rcases ag.written i y hy hf with ⟨a, hca, ha⟩ | ⟨first, k, hcn, h1, h2, h3⟩
        · exact .inl ⟨a, hca, by rw [release_age]; exact ha⟩
        · refine .inr ⟨first, k, hcn, h1, by simpa using h2, fun j hj => ?_⟩
          obtain ⟨c, hcj, hage, hrel⟩ := h3 j hj
          refine ⟨c.release s.depth, by simp [List.getElem?_map, hcj], ?_,
            release_together _ _ _ hage hrel⟩
          rw [release_age, release_age]
          exact hage
    · simp at h

theorem run_agrees (ops : List HoleOp) (s s' : Ctx) (m : List Cell) (ag : Agrees s m)
    (h : run s ops = some s') : Agrees s' (exec m ops) := by
  induction ops generalizing s m with
  | nil =>
    simp only [run, Option.some.injEq] at h
    subst h
    exact ag
  | cons op ops ih =>
    simp only [run] at h
    cases hs : step s op with
    | none => simp [hs] at h
    | some t =>
      simp only [hs] at h
      exact ih t _ (step_agrees s t m op ag hs) h

theorem mapM_reads (f : Nat → Option Value) (P : Value → Prop) :
    ∀ l : List Nat, (∀ x ∈ l, ∃ v, f x = some v ∧ P v) →
      ∃ vs, l.mapM f = some vs ∧ ∀ v ∈ vs, P v
  | [], _ => ⟨[], by simp, by simp⟩
  | x :: l, h => by
    obtain ⟨v, hv, pv⟩ := h x (by simp)
    obtain ⟨vs, hvs, pvs⟩ := mapM_reads f P l (fun y hy => h y (by simp [hy]))
    exact ⟨v :: vs, by simp [hv, hvs], by
      intro w hw
      rcases List.mem_cons.mp hw with rfl | hw
      · exact pv
      · exact pvs w hw⟩

/-- When no live hole of age `a` is open, every live cell of that age reads as a
    whole value, and no leaf in it comes from a deeper block. -/
theorem complete_reads (s : Ctx) (m : List Cell) (ag : Agrees s m) (a : Nat)
    (closed : ∀ (i : Nat) (h : Hole), s.holes[i]? = some h → h.age = a →
      h.gave ≠ .released → h.filled = true) :
    ∀ (fuel i : Nat) (h : Hole), s.holes[i]? = some h → h.age = a → h.gave ≠ .released →
      s.holes.length < fuel + i → ∃ v, readBack m fuel i = some v ∧ v.AllLe a
  | 0, i, h, hi, _, _, hf => by
    have : i < s.holes.length := (List.getElem?_eq_some_iff.mp hi).1
    omega
  | fuel + 1, i, h, hi, ha, hr, hf => by
    rcases ag.written i h hi (closed i h hi ha hr) with
      ⟨b, hc, hb⟩ | ⟨first, n, hc, h1, h2, h3⟩
    · exact ⟨.leaf b, by simp [readBack, hc], .leaf b (by omega)⟩
    · have kids : ∀ x ∈ List.range n, ∃ v, readBack m fuel (first + x) = some v ∧ v.AllLe a := by
        intro j hj
        obtain ⟨k, hk, hka, hkr⟩ := h3 j (List.mem_range.mp hj)
        exact complete_reads s m ag a closed fuel (first + j) k hk (by omega)
          (fun e => hr (hkr.mp e)) (by omega)
      obtain ⟨vs, hvs, hle⟩ := mapM_reads _ _ _ kids
      exact ⟨.node vs, by simp [readBack, hc, hvs], .node vs hle⟩

/-- A hole block that the checker lets return its value leaves nothing unwritten:
    every live cell of its age, its root included, reads as a whole value with no
    leaf from a deeper block. -/
theorem closed_block_reads (ops : List HoleOp) (s s' : Ctx) (i : Nat) (h : Hole)
    (hrun : run ⟨[], 0⟩ ops = some s) (hclose : step s .closeScope = some s')
    (hi : s.holes[i]? = some h) (ha : h.age = s.depth) (hr : h.gave ≠ .released) :
    ∃ v, readBack (exec [] ops) (s.holes.length + 1) i = some v ∧ v.AllLe s.depth := by
  have ag := run_agrees ops _ s [] agrees_empty hrun
  refine complete_reads s _ ag s.depth (fun j k hj hk hkr => ?_) _ i h hi ha hr (by omega)
  simp only [step] at hclose
  split at hclose
  · rename_i hc
    have := List.all_eq_true.mp hc.2 k (List.mem_of_getElem? hj)
    simpa [hk, hkr] using this
  · simp at hclose

/-- A block that gave up a hole cannot return a value. -/
theorem gave_up_block_does_not_close (s : Ctx) (i : Nat) (h : Hole)
    (hi : s.holes[i]? = some h) (hf : h.filled = false) (hg : h.gave = .holding)
    (ha : h.age = s.depth) : step s .closeScope = none := by
  simp only [step]
  split
  · rename_i hc
    have := List.all_eq_true.mp hc.2 h (List.mem_of_getElem? hi)
    simp [hf, hg, ha] at this
  · rfl

/-- Outside every block each hole was filled or given up, wherever the program
    carried it. -/
theorem no_hole_outlives_its_block (ops : List HoleOp) (s : Ctx)
    (hrun : run ⟨[], 0⟩ ops = some s) (hd : s.depth = 0)
    (i : Nat) (h : Hole) (hi : s.holes[i]? = some h) (ha : 0 < h.age) :
    h.filled = true ∨ h.gave ≠ .no := by
  have ag := run_agrees ops _ s [] agrees_empty hrun
  cases hf : h.filled with
  | true => exact .inl rfl
  | false =>
    refine .inr fun hg => ?_
    have := (ag.openHere i h hi hf).1 hg
    omega

/-- `[7, 8]` built top-down from a tail hole carried from one constructor to the
    next: `Cons(head, tail)` leaves two holes, the last tail takes `Nil`, which
    has none, and the block ends with the list complete. -/
def differenceList : List HoleOp :=
  [ .openScope .inlineField,
    .fillCtor 0 .inlineField 2 .inlineField,
    .fillLeaf 1 .inlineField 0,
    .fillCtor 2 .inlineField 2 .inlineField,
    .fillLeaf 3 .inlineField 0,
    .fillCtor 4 .inlineField 0 .inlineField,
    .closeScope ]

example : (run ⟨[], 0⟩ differenceList).isSome = true := by decide

example : readBack (exec [] differenceList) 6 0 =
    some (.node [.leaf 0, .node [.leaf 0, .node []]]) := by rfl

/-- The block cannot end while the tail is open. -/
example : run ⟨[], 0⟩ (differenceList.take 5 ++ [.closeScope]) = none := by decide

/-- A value from an inner block does not fit a hole of the outer one. -/
example : run ⟨[], 0⟩
    [.openScope .inlineField, .openScope .inlineField, .fillLeaf 0 .inlineField 2] = none := by
  decide

/-- The machine alone would finish a block early and leave a cell unwritten. -/
example : readBack (exec [] (differenceList.take 5 ++ [.closeScope])) 6 0 = none := by rfl

/-- The same list given up at its tail fails its block, and does not close it. -/
example : (run ⟨[], 0⟩ (differenceList.take 5 ++ [.giveUp 4, .failScope])).isSome = true := by
  decide

example : run ⟨[], 0⟩ (differenceList.take 5 ++ [.giveUp 4, .closeScope]) = none := by decide

/-- A block after a failed one closes on its own holes. -/
example : (run ⟨[], 0⟩ [.openScope .inlineField, .giveUp 0, .failScope,
    .openScope .inlineField, .fillLeaf 1 .inlineField 0, .closeScope]).isSome = true := by
  decide

/-- The hole an operation consumes. -/
def HoleOp.target : HoleOp → Option Nat
  | .fillCtor id _ _ _ => some id
  | .fillLeaf id _ _ => some id
  | .giveUp id => some id
  | _ => none

/-- Hole `i` exists and was filled or given up. -/
def Used (s : Ctx) (i : Nat) : Prop :=
  ∃ h, s.holes[i]? = some h ∧ (h.filled = true ∨ h.gave ≠ .no)

theorem used_set (l : List Hole) (id i : Nat) (p q : Hole) (rest : List Hole) (d : Nat)
    (hp : l[id]? = some p) (hq : q.filled = true ∨ q.gave ≠ .no)
    (h : i = id ∨ Used ⟨l, d⟩ i) : Used ⟨l.set id q ++ rest, d⟩ i := by
  have hid : id < l.length := (List.getElem?_eq_some_iff.mp hp).1
  have hi : i < l.length := by
    rcases h with rfl | ⟨x, hx, _⟩
    · exact hid
    · exact (List.getElem?_eq_some_iff.mp hx).1
  simp only [Used, List.getElem?_append_left (show i < (l.set id _).length by simpa using hi)]
  by_cases e : i = id
  · subst e
    exact ⟨_, List.getElem?_set_self hid, hq⟩
  · rcases h with h | ⟨x, hx, hf⟩
    · exact absurd h e
    · exact ⟨x, by rw [List.getElem?_set_ne (Ne.symm e)]; exact hx, hf⟩

/-- An accepted step consumes its target and leaves every used hole used. -/
theorem step_uses (s s' : Ctx) (op : HoleOp) (i : Nat) (h : step s op = some s')
    (hi : op.target = some i ∨ Used s i) : Used s' i := by
  cases op with
  | openScope sort =>
    simp only [step, Option.some.injEq] at h
    subst h
    rcases hi with hi | ⟨x, hx, hf⟩
    · simp [HoleOp.target] at hi
    · exact ⟨x, by
        simpa [List.getElem?_append_left (List.getElem?_eq_some_iff.mp hx).1] using hx, hf⟩
  | closeScope =>
    simp only [step] at h
    split at h
    · simp only [Option.some.injEq] at h
      subst h
      rcases hi with hi | hi
      · simp [HoleOp.target] at hi
      · exact hi
    · simp at h
  | fillCtor id sort n childSort =>
    simp only [step] at h
    cases hx : s.holes[id]? with
    | none => simp [hx] at h
    | some p =>
      simp only [hx] at h
      split at h
      · simp only [Option.some.injEq] at h
        subst h
        refine used_set _ _ _ p _ _ _ hx (.inl rfl) (hi.imp_left fun e => ?_)
        simpa [HoleOp.target] using e.symm
      · simp at h
  | fillLeaf id sort valueAge =>
    simp only [step] at h
    cases hx : s.holes[id]? with
    | none => simp [hx] at h
    | some p =>
      simp only [hx] at h
      split at h
      · simp only [Option.some.injEq] at h
        subst h
        have := used_set s.holes id i p { p with filled := true } [] s.depth hx (.inl rfl)
          (hi.imp_left fun e => by simpa [HoleOp.target] using e.symm)
        simpa using this
      · simp at h
  | giveUp id =>
    simp only [step] at h
    cases hx : s.holes[id]? with
    | none => simp [hx] at h
    | some p =>
      simp only [hx] at h
      split at h
      · simp only [Option.some.injEq] at h
        subst h
        have := used_set s.holes id i p { p with gave := .holding } [] s.depth hx
          (.inr (by simp)) (hi.imp_left fun e => by simpa [HoleOp.target] using e.symm)
        simpa using this
      · simp at h
  | failScope =>
    simp only [step] at h
    split at h
    · simp only [Option.some.injEq] at h
      subst h
      rcases hi with hi | ⟨x, hx, hf⟩
      · simp [HoleOp.target] at hi
      · refine ⟨x.release s.depth, by simp [List.getElem?_map, hx], ?_⟩
        unfold Hole.release
        split
        · exact .inr (by simp)
        · exact hf
    · simp at h

theorem step_refuses_reuse (s : Ctx) (op : HoleOp) (i : Nat) (ht : op.target = some i)
    (hf : Used s i) : step s op = none := by
  obtain ⟨h, hh, hused⟩ := hf
  have refuse : ¬ (h.filled = false ∧ h.gave = .no) := by
    rintro ⟨hf, hg⟩
    rcases hused with hu | hu
    · rw [hf] at hu; cases hu
    · exact hu hg
  cases op with
  | openScope => simp [HoleOp.target] at ht
  | closeScope => simp [HoleOp.target] at ht
  | failScope => simp [HoleOp.target] at ht
  | fillCtor id sort n childSort =>
    simp only [HoleOp.target, Option.some.injEq] at ht
    subst ht
    simp only [step, hh]
    exact ite_eq_right fun c => refuse ⟨c.1, c.2.1⟩
  | fillLeaf id sort valueAge =>
    simp only [HoleOp.target, Option.some.injEq] at ht
    subst ht
    simp only [step, hh]
    exact ite_eq_right fun c => refuse ⟨c.1, c.2.1⟩
  | giveUp id =>
    simp only [HoleOp.target, Option.some.injEq] at ht
    subst ht
    simp only [step, hh]
    exact ite_eq_right refuse

theorem run_append (a b : List HoleOp) (s : Ctx) :
    run s (a ++ b) = (run s a).bind (fun m => run m b) := by
  induction a generalizing s with
  | nil => simp [run]
  | cons op a ih =>
    simp only [List.cons_append, run]
    cases step s op <;> simp [ih]

theorem run_keeps_used (ops : List HoleOp) (s s' : Ctx) (i : Nat)
    (h : run s ops = some s') (hf : Used s i) : Used s' i := by
  induction ops generalizing s with
  | nil =>
    simp only [run, Option.some.injEq] at h
    subst h
    exact hf
  | cons op ops ih =>
    simp only [run] at h
    cases hs : step s op with
    | none => simp [hs] at h
    | some t =>
      simp only [hs] at h
      exact ih t h (step_uses s t op i hs (.inr hf))

/-- A hole is consumed once: no accepted trace fills or gives up the same hole
    twice, so none is written twice or written after it was given up. -/
theorem no_hole_is_used_twice (a b c : List HoleOp) (x y : HoleOp) (i : Nat)
    (hx : x.target = some i) (hy : y.target = some i) (s : Ctx) :
    run s (a ++ x :: (b ++ y :: c)) = none := by
  rw [run_append]
  cases ha : run s a with
  | none => rfl
  | some t =>
    simp only [Option.bind_some, run]
    cases ht : step t x with
    | none => rfl
    | some u =>
      simp only
      rw [run_append]
      cases hb : run u b with
      | none => rfl
      | some v =>
        have := run_keeps_used b u v i hb (step_uses t u x i ht (.inl hx))
        simp [run, step_refuses_reuse v y i hy this]

/-! ## 3. Transient sequences and work/span grades -/

/-- Adjacent chunks together hold more than `k` elements. -/
def Dense {α : Type} (k : Nat) : List (List α) → Prop
  | a :: b :: rest => k < a.length + b.length ∧ Dense k (b :: rest)
  | _ => True

def pushChunk {α : Type} (k : Nat) (c : List α) : List (List α) → List (List α)
  | [] => [c]
  | d :: rest =>
    if c.length + d.length ≤ k then pushChunk k (c ++ d) rest else c :: d :: rest

def normalize {α : Type} (k : Nat) : List (List α) → List (List α)
  | [] => []
  | c :: rest => pushChunk k c (normalize k rest)

theorem pushChunk_dense {α : Type} (k : Nat) (ds : List (List α)) (c : List α)
    (h : Dense k ds) : Dense k (pushChunk k c ds) := by
  induction ds generalizing c with
  | nil => simp [pushChunk, Dense]
  | cons d rest ih =>
    have hrest : Dense k rest := by
      cases rest with
      | nil => simp [Dense]
      | cons e es => exact h.2
    simp only [pushChunk]
    split
    · exact ih (c ++ d) hrest
    · exact ⟨by omega, h⟩

theorem pushChunk_flatten {α : Type} (k : Nat) (ds : List (List α)) (c : List α) :
    (pushChunk k c ds).flatten = c ++ ds.flatten := by
  induction ds generalizing c with
  | nil => simp [pushChunk]
  | cons d rest ih =>
    simp only [pushChunk]
    split
    · simp [ih, List.append_assoc]
    · simp

theorem pushChunk_bounded {α : Type} (k : Nat) (ds : List (List α)) (c : List α)
    (hc : c.length ≤ k) (hds : ∀ d ∈ ds, d.length ≤ k) :
    ∀ d ∈ pushChunk k c ds, d.length ≤ k := by
  induction ds generalizing c with
  | nil => simpa [pushChunk] using hc
  | cons d rest ih =>
    simp only [pushChunk]
    split
    · rename_i hle
      exact ih (c ++ d) (by simpa using hle) (fun e he => hds e (List.mem_cons_of_mem _ he))
    · intro e he
      rcases List.mem_cons.mp he with rfl | he
      · exact hc
      · exact hds e he

theorem normalize_restores_density {α : Type} (k : Nat) (chunks : List (List α))
    (h : ∀ c ∈ chunks, c.length ≤ k) :
    Dense k (normalize k chunks) ∧ (normalize k chunks).flatten = chunks.flatten ∧
      ∀ c ∈ normalize k chunks, c.length ≤ k := by
  induction chunks with
  | nil => simp [normalize, Dense]
  | cons c rest ih =>
    obtain ⟨hd, hf, hb⟩ := ih (fun d hd => h d (List.mem_cons_of_mem _ hd))
    refine ⟨pushChunk_dense k _ c hd, ?_, pushChunk_bounded k _ c (h c (by simp)) hb⟩
    simp [normalize, pushChunk_flatten, hf]

inductive ContentionMode where
  | uncontended | contended
  deriving DecidableEq, Repr

structure SupportSlab where
  cells : Nat → Nat
  used : Nat

/-- A holder's view of a slab: its length and whether it may write. -/
structure View where
  len : Nat
  mode : ContentionMode

def pushTail (cap : Nat) (slab : SupportSlab) (holder : View) (val : Nat) : SupportSlab :=
  if holder.mode = .uncontended ∧ holder.len = slab.used ∧ slab.used < cap then
    ⟨fun i => if i = slab.used then val else slab.cells i, slab.used + 1⟩
  else slab

def readView (slab : SupportSlab) (view : View) (idx : Nat) : Option Nat :=
  if idx < view.len then some (slab.cells idx) else none

theorem pushTail_keeps_prefix (cap : Nat) (slab : SupportSlab) (holder : View) (val n : Nat)
    (hn : n ≤ slab.used) :
    n ≤ (pushTail cap slab holder val).used ∧
      ∀ i < n, (pushTail cap slab holder val).cells i = slab.cells i := by
  unfold pushTail
  split
  · refine ⟨Nat.le_succ_of_le hn, fun i hi => ?_⟩
    have : i ≠ slab.used := by omega
    simp [this]
  · exact ⟨hn, fun _ _ => rfl⟩

theorem snapshot_reads_survive_any_pushes (cap : Nat) (pushes : List (View × Nat))
    (slab : SupportSlab) (snap : View) (idx : Nat) (h : snap.len ≤ slab.used) :
    readView (pushes.foldl (fun s p => pushTail cap s p.1 p.2) slab) snap idx =
      readView slab snap idx := by
  induction pushes generalizing slab with
  | nil => rfl
  | cons p ps ih =>
    obtain ⟨hlen, hcells⟩ := pushTail_keeps_prefix cap slab p.1 p.2 snap.len h
    rw [List.foldl_cons, ih _ hlen]
    unfold readView
    split
    · rename_i hi
      rw [hcells idx hi]
    · rfl

theorem stale_holder_cannot_push (cap : Nat) (slab : SupportSlab) (a b : View) (x y : Nat)
    (ha : a.mode = .uncontended ∧ a.len = slab.used ∧ slab.used < cap)
    (hb : b.len ≤ slab.used) :
    pushTail cap (pushTail cap slab a x) b y = pushTail cap slab a x := by
  have hused : (pushTail cap slab a x).used = slab.used + 1 := by
    simp [pushTail, ha.1, ha.2.1, ha.2.2]
  have hne : b.len ≠ (pushTail cap slab a x).used := by omega
  generalize pushTail cap slab a x = after at hne ⊢
  simp [pushTail, hne]

structure WorkSpan where
  work : Nat
  span : Nat
  deriving DecidableEq, Repr

def wsSeq (a b : WorkSpan) : WorkSpan := ⟨a.work + b.work, a.span + b.span⟩
def wsPar (a b : WorkSpan) : WorkSpan := ⟨a.work + b.work, Nat.max a.span b.span⟩

theorem work_span_par_comm (a b : WorkSpan) : wsPar a b = wsPar b a := by
  simp [wsPar, Nat.add_comm, Nat.max_comm]

theorem work_span_par_assoc (a b c : WorkSpan) :
    wsPar (wsPar a b) c = wsPar a (wsPar b c) := by
  simp [wsPar, Nat.add_assoc, Nat.max_assoc]

theorem span_at_most_work_is_closed (a b : WorkSpan) (ha : a.span ≤ a.work) (hb : b.span ≤ b.work) :
    (wsSeq a b).span ≤ (wsSeq a b).work ∧ (wsPar a b).span ≤ (wsPar a b).work := by
  refine ⟨Nat.add_le_add ha hb, ?_⟩
  exact Nat.max_le.mpr ⟨Nat.le_trans ha (Nat.le_add_right _ _),
    Nat.le_trans hb (Nat.le_add_left _ _)⟩

theorem work_span_interchange (a b c d : WorkSpan) :
    (wsPar (wsSeq a b) (wsSeq c d)).work = (wsSeq (wsPar a c) (wsPar b d)).work ∧
      (wsPar (wsSeq a b) (wsSeq c d)).span ≤ (wsSeq (wsPar a c) (wsPar b d)).span := by
  refine ⟨by simp only [wsPar, wsSeq]; omega, ?_⟩
  exact Nat.max_le.mpr ⟨Nat.add_le_add (Nat.le_max_left _ _) (Nat.le_max_left _ _),
    Nat.add_le_add (Nat.le_max_right _ _) (Nat.le_max_right _ _)⟩

/-! ## 4. Draining a `TryStream` through the effectful adapter -/

/-- `next` of the adapter over a scripted `TryStream`: an error is raised. -/
def adapterNext {α ε : Type} : List (Except ε α) → Except ε (Option (α × List (Except ε α)))
  | [] => .ok none
  | .ok a :: rest => .ok (some (a, rest))
  | .error e :: _ => .error e

/-- A consumer loop over the adapter; `got` is the caller's accumulator. -/
def drain {α ε : Type} : Nat → List (Except ε α) → List α → List α × Option ε
  | 0, _, got => (got, none)
  | fuel + 1, script, got =>
    match adapterNext script with
    | .error e => (got, some e)
    | .ok none => (got, none)
    | .ok (some (a, rest)) => drain fuel rest (got ++ [a])

def okPrefix {α ε : Type} : List (Except ε α) → List α
  | .ok a :: rest => a :: okPrefix rest
  | _ => []

def firstError {α ε : Type} : List (Except ε α) → Option ε
  | [] => none
  | .ok _ :: rest => firstError rest
  | .error e :: _ => some e

theorem drain_yields_prefix_and_first_error {α ε : Type} (script : List (Except ε α))
    (fuel : Nat) (got : List α) (h : script.length ≤ fuel) :
    drain fuel script got = (got ++ okPrefix script, firstError script) := by
  induction script generalizing fuel got with
  | nil => cases fuel <;> simp [drain, adapterNext, okPrefix, firstError]
  | cons r rest ih =>
    cases fuel with
    | zero => simp at h
    | succ fuel =>
      cases r with
      | error e => simp [drain, adapterNext, okPrefix, firstError]
      | ok a =>
        simp only [drain, adapterNext, okPrefix, firstError]
        rw [ih fuel _ (by simpa using h)]
        simp

/-! ## 5. Capability scope -/

/-- A scope is the path of binders that encloses a point, outermost first. -/
abbrev Scope := List Nat

def inScope (binder use : Scope) : Bool := binder.isPrefixOf use
def depthCheck (binder use : Scope) : Bool := decide (binder.length ≤ use.length)

theorem in_scope_use_is_under_the_binder (binder use : Scope) (l : Nat)
    (h : inScope (binder ++ [l]) use = true) : l ∈ use := by
  obtain ⟨rest, rfl⟩ := List.isPrefixOf_iff_prefix.mp h
  simp

theorem scope_implies_depth_check (binder use : Scope) (h : inScope binder use = true) :
    depthCheck binder use = true := by
  obtain ⟨rest, rfl⟩ := List.isPrefixOf_iff_prefix.mp h
  simp [depthCheck]

theorem depth_check_admits_a_sibling_escape :
    ∃ binder use : Scope, depthCheck binder use = true ∧ inScope binder use = false :=
  ⟨[1], [2, 3], by decide, by decide⟩

/-! ## 6. Linear tokens and abortive hops -/

inductive Term where
  | token (slot : Nat)
  | seq (a b : Term)
  | branch (cond : Nat) (a b : Term)

/-- The slots an execution touches, for one choice of branch conditions. -/
def trace (env : Nat → Bool) : Term → List Nat
  | .token s => [s]
  | .seq a b => trace env a ++ trace env b
  | .branch c a b => if env c then trace env a else trace env b

/-- Pushes `k` into both arms of every branch that precedes it. -/
def sink (k : Term) : Term → Term
  | .branch c a b => .branch c (sink k a) (sink k b)
  | t => .seq t k

def distribute : Term → Term
  | .token s => .token s
  | .seq a b => sink (distribute b) (distribute a)
  | .branch c a b => .branch c (distribute a) (distribute b)

theorem sink_trace (env : Nat → Bool) (k t : Term) :
    trace env (sink k t) = trace env t ++ trace env k := by
  induction t with
  | token s => simp [sink, trace]
  | seq a b => simp [sink, trace]
  | branch c a b iha ihb =>
    simp only [sink, trace]
    split <;> simp [iha, ihb]

theorem case_of_case_keeps_every_trace (env : Nat → Bool) (t : Term) :
    trace env (distribute t) = trace env t := by
  induction t with
  | token s => rfl
  | seq a b iha ihb => simp [distribute, sink_trace, trace, iha, ihb]
  | branch c a b iha ihb => simp [distribute, trace, iha, ihb]

inductive ResOp where
  | acquire (id : Nat)
  | release (id : Nat)

def stepRes (live : List Nat) : ResOp → Option (List Nat)
  | .acquire id => if id ∈ live then none else some (id :: live)
  | .release id => if id ∈ live then some (live.erase id) else none

def runRes (live : List Nat) : List ResOp → Option (List Nat)
  | [] => some live
  | op :: ops =>
    match stepRes live op with
    | none => none
    | some live' => runRes live' ops

/-- The static count a checker keeps, without knowing which resources are live. -/
def countRes (n : Nat) : List ResOp → Nat
  | [] => n
  | .acquire _ :: ops => countRes (n + 1) ops
  | .release _ :: ops => countRes (n - 1) ops

theorem count_tracks_live (ops : List ResOp) (live live' : List Nat)
    (h : runRes live ops = some live') : countRes live.length ops = live'.length := by
  induction ops generalizing live with
  | nil =>
    simp only [runRes, Option.some.injEq] at h
    subst h
    rfl
  | cons op ops ih =>
    simp only [runRes] at h
    cases op with
    | acquire id =>
      by_cases hm : id ∈ live
      · simp [stepRes, hm] at h
      · simp only [stepRes, ite_eq_right hm] at h
        simpa [countRes] using ih _ h
    | release id =>
      by_cases hm : id ∈ live
      · simp only [stepRes, ite_eq_left hm] at h
        have := ih _ h
        rw [List.length_erase_of_mem hm] at this
        simpa [countRes] using this
      · simp [stepRes, hm] at h

theorem zero_count_at_hop_leaks_nothing (ops : List ResOp) (live : List Nat)
    (h : runRes [] ops = some live) (hz : countRes 0 ops = 0) : live = [] := by
  have := count_tracks_live ops [] live h
  simp only [List.length_nil] at this
  exact List.length_eq_zero_iff.mp (this ▸ hz)

/-! ## 7. Extraction: `$sync`, slice prisms and fuelled folds -/

inductive Stmt (σ ε : Type) where
  | write (f : σ → σ)
  | abortIf (check : σ → Option ε)

/-- The compiled program mutates the caller's state in place. -/
def native {σ ε : Type} : List (Stmt σ ε) → σ → Option ε × σ
  | [], s => (none, s)
  | .write f :: rest, s => native rest (f s)
  | .abortIf c :: rest, s =>
    match c s with
    | some e => (some e, s)
    | none => native rest s

/-- The extracted program works on its own copy and publishes it by `sync`
    before each action that can abort. -/
def extracted {σ ε : Type} : List (Stmt σ ε) → (copy caller : σ) → Option ε × σ
  | [], copy, _ => (none, copy)
  | .write f :: rest, copy, caller => extracted rest (f copy) caller
  | .abortIf c :: rest, copy, _ =>
    match c copy with
    | some e => (some e, copy)
    | none => extracted rest copy copy

/-- The same translation with `sync` left out. -/
def unsynced {σ ε : Type} : List (Stmt σ ε) → (copy caller : σ) → Option ε × σ
  | [], copy, _ => (none, copy)
  | .write f :: rest, copy, caller => unsynced rest (f copy) caller
  | .abortIf c :: rest, copy, caller =>
    match c copy with
    | some e => (some e, caller)
    | none => unsynced rest copy caller

theorem sync_keeps_writes_on_abort {σ ε : Type} (p : List (Stmt σ ε)) (copy caller : σ) :
    extracted p copy caller = native p copy := by
  induction p generalizing copy caller with
  | nil => rfl
  | cons st rest ih =>
    cases st with
    | write f => exact ih (f copy) caller
    | abortIf c =>
      simp only [extracted, native]
      cases c copy with
      | some e => rfl
      | none => exact ih copy copy

theorem without_sync_writes_are_lost :
    ∃ (p : List (Stmt Nat Unit)) (s : Nat), unsynced p s s ≠ native p s :=
  ⟨[.write (· + 1), .abortIf (fun _ => some ())], 0, by simp [unsynced, native]⟩

/-- A slice focus: `preview` and `put` at a fixed index. -/
def preview {α : Type} (i : Nat) (xs : List α) : Option α := xs[i]?
def put {α : Type} (i : Nat) (xs : List α) (a : α) : List α := xs.set i a

theorem slice_prism_laws_under_guard {α : Type} (i : Nat) (xs : List α) (a b : α)
    (h : i < xs.length) :
    preview i (put i xs a) = some a ∧ put i xs xs[i] = xs ∧ put i (put i xs a) b = put i xs b := by
  refine ⟨?_, ?_, ?_⟩
  · simp [preview, put, h]
  · simp [put]
  · simp [put]

theorem slice_prism_needs_its_guard {α : Type} (i : Nat) (xs : List α) (a : α)
    (h : xs.length ≤ i) : preview i (put i xs a) = none := by
  simp [preview, put, h]

def runFuelFold {α σ : Type} (fuel : Nat) (step : σ → α → σ) (acc : σ) : List α → Option σ
  | [] => some acc
  | x :: xs =>
    match fuel with
    | 0 => none
    | fuel' + 1 => runFuelFold fuel' step (step acc x) xs

theorem fuel_fold_is_foldl {α σ : Type} (fuel : Nat) (step : σ → α → σ) (acc : σ)
    (items : List α) :
    runFuelFold fuel step acc items =
      if items.length ≤ fuel then some (items.foldl step acc) else none := by
  induction items generalizing fuel acc with
  | nil => simp [runFuelFold]
  | cons x xs ih =>
    cases fuel with
    | zero => simp [runFuelFold]
    | succ fuel' => simp [runFuelFold, ih]

theorem fuel_fold_keeps_invariants {α σ : Type} (fuel : Nat) (step : σ → α → σ) (acc : σ)
    (items : List α) (inv : σ → Prop) (hfuel : items.length ≤ fuel) (h0 : inv acc)
    (hstep : ∀ s, ∀ x ∈ items, inv s → inv (step s x)) :
    ∃ result, runFuelFold fuel step acc items = some result ∧ inv result := by
  refine ⟨items.foldl step acc, by rw [fuel_fold_is_foldl, ite_eq_left hfuel], ?_⟩
  clear hfuel
  induction items generalizing acc with
  | nil => exact h0
  | cons x xs ih =>
    exact ih (step acc x) (hstep acc x (by simp) h0)
      (fun s y hy hs => hstep s y (List.mem_cons_of_mem _ hy) hs)

end Vesper.FunctionalBehavior

#print axioms Vesper.FunctionalBehavior.subusage_iff_inclusion
#print axioms Vesper.FunctionalBehavior.owned_capture_rejected_iff_some_run_breaks_grade
#print axioms Vesper.FunctionalBehavior.closed_block_reads
#print axioms Vesper.FunctionalBehavior.no_hole_outlives_its_block
#print axioms Vesper.FunctionalBehavior.no_hole_is_used_twice
#print axioms Vesper.FunctionalBehavior.gave_up_block_does_not_close
#print axioms Vesper.FunctionalBehavior.normalize_restores_density
#print axioms Vesper.FunctionalBehavior.snapshot_reads_survive_any_pushes
#print axioms Vesper.FunctionalBehavior.stale_holder_cannot_push
#print axioms Vesper.FunctionalBehavior.work_span_par_comm
#print axioms Vesper.FunctionalBehavior.work_span_par_assoc
#print axioms Vesper.FunctionalBehavior.span_at_most_work_is_closed
#print axioms Vesper.FunctionalBehavior.work_span_interchange
#print axioms Vesper.FunctionalBehavior.drain_yields_prefix_and_first_error
#print axioms Vesper.FunctionalBehavior.in_scope_use_is_under_the_binder
#print axioms Vesper.FunctionalBehavior.scope_implies_depth_check
#print axioms Vesper.FunctionalBehavior.depth_check_admits_a_sibling_escape
#print axioms Vesper.FunctionalBehavior.case_of_case_keeps_every_trace
#print axioms Vesper.FunctionalBehavior.count_tracks_live
#print axioms Vesper.FunctionalBehavior.zero_count_at_hop_leaks_nothing
#print axioms Vesper.FunctionalBehavior.sync_keeps_writes_on_abort
#print axioms Vesper.FunctionalBehavior.without_sync_writes_are_lost
#print axioms Vesper.FunctionalBehavior.slice_prism_laws_under_guard
#print axioms Vesper.FunctionalBehavior.slice_prism_needs_its_guard
#print axioms Vesper.FunctionalBehavior.fuel_fold_is_foldl
#print axioms Vesper.FunctionalBehavior.fuel_fold_keeps_invariants
