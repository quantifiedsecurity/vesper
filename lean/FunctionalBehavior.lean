/-
  Small models of Vesper's functional-programming rules, and what they satisfy.

  The models are written here, apart from the compiler: nothing below is
  extracted from, or checked against, an implementation. Each theorem relates
  two separately defined things, such as a checking rule and a semantics, or a
  translation and the program it translates.

  1. Usage grades (§3.1, §4.2): sub-usage is inclusion of the permitted use
     counts, and scaling an owned capture by many calls is `bottom` exactly
     when some run of calls breaks the capture's grade. That a lent
     (stationary) capture scales to `many` is an assumption of the rule.
  2. Constructor holes (`[T-HoleFill]`, §4.4): a successful trace fills no hole
     twice, `seal` implies every hole was filled exactly once, and a nested
     block cannot close over a root hole it opened and left unfilled.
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

/-! ## 2. Write-once constructor holes -/

inductive HoleSort where
  | inlineField | boxedCell
  deriving DecidableEq, Repr

structure Hole where
  age : Nat
  sort : HoleSort
  filled : Bool
  deriving DecidableEq, Repr

structure Ctx where
  holes : List Hole
  depth : Nat

inductive HoleOp where
  | alloc (sort : HoleSort)
  | openBlock
  | closeBlock
  | fillCtor (id : Nat) (sort : HoleSort) (children : Nat) (childSort : HoleSort)
  | fillLeaf (id : Nat) (sort : HoleSort) (valueAge : Nat)

def older (h : Hole) : Hole := if h.filled then h else { h with age := h.age + 1 }
def younger (h : Hole) : Hole := if h.filled then h else { h with age := h.age - 1 }
def closable (h : Hole) : Bool := h.filled || decide (0 < h.age)

def step (s : Ctx) : HoleOp → Option Ctx
  | .alloc sort => some { s with holes := s.holes ++ [⟨0, sort, false⟩] }
  | .openBlock => some ⟨s.holes.map older, s.depth + 1⟩
  | .closeBlock =>
    if s.holes.all closable then some ⟨s.holes.map younger, s.depth - 1⟩ else none
  | .fillCtor id sort n childSort =>
    match s.holes[id]? with
    | none => none
    | some h =>
      if h.filled = false ∧ h.sort = sort then
        some { s with holes := s.holes.set id { h with filled := true } ++
          List.replicate n ⟨h.age + 1, childSort, false⟩ }
      else none
  | .fillLeaf id sort valueAge =>
    match s.holes[id]? with
    | none => none
    | some h =>
      if h.filled = false ∧ h.sort = sort ∧ valueAge ≤ h.age then
        some { s with holes := s.holes.set id { h with filled := true } }
      else none

def run (s : Ctx) : List HoleOp → Option Ctx
  | [] => some s
  | op :: ops =>
    match step s op with
    | none => none
    | some s' => run s' ops

def canSeal (s : Ctx) : Bool := decide (s.depth = 0) && s.holes.all (fun h => h.filled)

/-- How many times a trace fills hole `i`. -/
def fillsOf (i : Nat) : List HoleOp → Nat
  | [] => 0
  | .fillCtor id _ _ _ :: ops => (if id = i then 1 else 0) + fillsOf i ops
  | .fillLeaf id _ _ :: ops => (if id = i then 1 else 0) + fillsOf i ops
  | _ :: ops => fillsOf i ops

/-- Hole `i` is filled, as far as the context records. -/
def isFilled (s : Ctx) (i : Nat) : Bool := (s.holes[i]?.map (·.filled)).getD false

theorem older_filled (h : Hole) : (older h).filled = h.filled := by
  unfold older; split <;> rfl

theorem younger_filled (h : Hole) : (younger h).filled = h.filled := by
  unfold younger; split <;> rfl

theorem fill_effect (s : Ctx) (id i : Nat) (x : Hole) (kids : List Hole)
    (hx : s.holes[id]? = some x) (hk : ∀ k ∈ kids, k.filled = false) :
    (((s.holes.set id { x with filled := true } ++ kids)[i]?).map (·.filled)).getD false =
      (decide (id = i) || isFilled s i) := by
  have hid : id < s.holes.length := (List.getElem?_eq_some_iff.mp hx).1
  unfold isFilled
  by_cases hi : i < s.holes.length
  · rw [List.getElem?_append_left (by simpa using hi), List.getElem?_set]
    by_cases h : id = i
    · subst h; simp [hid]
    · simp [h]
  · have hne : id ≠ i := by omega
    rw [List.getElem?_append_right (by simpa using Nat.le_of_not_lt hi)]
    have hnone : s.holes[i]? = none := List.getElem?_eq_none (Nat.le_of_not_lt hi)
    simp only [hnone, hne, decide_false, Bool.false_or, Option.map_none, Option.getD_none]
    cases hg : kids[i - (s.holes.set id { x with filled := true }).length]? with
    | none => rfl
    | some k => simp [hk k (List.mem_of_getElem? hg)]

/-- One step: the fill count of `i` is exactly the change in its filled flag. -/
theorem step_fills (s s' : Ctx) (op : HoleOp) (i : Nat) (h : step s op = some s') :
    (if isFilled s' i then 1 else 0) = fillsOf i [op] + (if isFilled s i then 1 else 0) := by
  cases op with
  | alloc sort =>
    simp only [step, Option.some.injEq] at h
    subst h
    have : isFilled ⟨s.holes ++ [⟨0, sort, false⟩], s.depth⟩ i = isFilled s i := by
      unfold isFilled
      by_cases hi : i < s.holes.length
      · rw [List.getElem?_append_left hi]
      · rw [List.getElem?_append_right (Nat.le_of_not_lt hi),
          List.getElem?_eq_none (Nat.le_of_not_lt hi)]
        cases hj : i - s.holes.length <;> simp
    simp [this, fillsOf]
  | openBlock =>
    simp only [step, Option.some.injEq] at h
    subst h
    have : isFilled ⟨s.holes.map older, s.depth + 1⟩ i = isFilled s i := by
      unfold isFilled
      simp only [List.getElem?_map]
      cases s.holes[i]? <;> simp [older_filled]
    simp [this, fillsOf]
  | closeBlock =>
    simp only [step] at h
    split at h
    · simp only [Option.some.injEq] at h
      subst h
      have : isFilled ⟨s.holes.map younger, s.depth - 1⟩ i = isFilled s i := by
        unfold isFilled
        simp only [List.getElem?_map]
        cases s.holes[i]? <;> simp [younger_filled]
      simp [this, fillsOf]
    · exact absurd h (by simp)
  | fillCtor id sort n childSort =>
    simp only [step] at h
    cases hx : s.holes[id]? with
    | none => simp [hx] at h
    | some x =>
      simp only [hx] at h
      split at h
      · rename_i hc
        simp only [Option.some.injEq] at h
        subst h
        have hold : isFilled s id = false := by simp [isFilled, hx, hc.1]
        have := fill_effect s id i x (List.replicate n ⟨x.age + 1, childSort, false⟩) hx
          (fun k hk => by rw [(List.mem_replicate.mp hk).2])
        unfold isFilled at this ⊢
        rw [this]
        by_cases hid : id = i
        · subst hid
          unfold isFilled at hold
          simp [fillsOf, hold]
        · simp [fillsOf, hid]
      · exact absurd h (by simp)
  | fillLeaf id sort valueAge =>
    simp only [step] at h
    cases hx : s.holes[id]? with
    | none => simp [hx] at h
    | some x =>
      simp only [hx] at h
      split at h
      · rename_i hc
        simp only [Option.some.injEq] at h
        subst h
        have hold : isFilled s id = false := by simp [isFilled, hx, hc.1]
        have := fill_effect s id i x [] hx (fun k hk => by cases hk)
        rw [List.append_nil] at this
        unfold isFilled at this ⊢
        rw [this]
        by_cases hid : id = i
        · subst hid
          unfold isFilled at hold
          simp [fillsOf, hold]
        · simp [fillsOf, hid]
      · exact absurd h (by simp)

theorem fillsOf_cons (i : Nat) (op : HoleOp) (ops : List HoleOp) :
    fillsOf i (op :: ops) = fillsOf i [op] + fillsOf i ops := by
  cases op <;> simp [fillsOf]

theorem run_fills (ops : List HoleOp) (s s' : Ctx) (i : Nat) (h : run s ops = some s') :
    (if isFilled s' i then 1 else 0) = fillsOf i ops + (if isFilled s i then 1 else 0) := by
  induction ops generalizing s with
  | nil =>
    simp only [run, Option.some.injEq] at h
    subst h
    simp [fillsOf]
  | cons op ops ih =>
    simp only [run] at h
    cases hs : step s op with
    | none => simp [hs] at h
    | some m =>
      simp only [hs] at h
      rw [ih m h, step_fills s m op i hs, fillsOf_cons i op ops]
      omega

theorem successful_trace_fills_no_hole_twice (ops : List HoleOp) (s : Ctx) (i : Nat)
    (h : run ⟨[], 0⟩ ops = some s) : fillsOf i ops ≤ 1 := by
  have := run_fills ops _ s i h
  have h0 : isFilled ⟨[], 0⟩ i = false := by simp [isFilled]
  rw [h0] at this
  simp only [Bool.false_eq_true, ↓reduceIte, Nat.add_zero] at this
  split at this <;> omega

theorem sealed_trace_filled_every_hole_once (ops : List HoleOp) (s : Ctx) (i : Nat)
    (h : run ⟨[], 0⟩ ops = some s) (hseal : canSeal s = true) (hi : i < s.holes.length) :
    fillsOf i ops = 1 := by
  have hall : ∀ x ∈ s.holes, x.filled = true := by
    simp only [canSeal, Bool.and_eq_true, List.all_eq_true] at hseal
    exact hseal.2
  have hf : isFilled s i = true := by
    simp [isFilled, List.getElem?_eq_getElem hi, hall _ (List.getElem_mem hi)]
  have := run_fills ops _ s i h
  have h0 : isFilled ⟨[], 0⟩ i = false := by simp [isFilled]
  rw [h0, hf] at this
  simp only [↓reduceIte, Bool.false_eq_true, Nat.add_zero] at this
  omega

/-- Traces whose blocks open and close in matching pairs. -/
inductive Balanced : List HoleOp → Prop where
  | nil : Balanced []
  | plain (op : HoleOp) (rest : List HoleOp) (h₁ : op ≠ .openBlock) (h₂ : op ≠ .closeBlock)
      (hr : Balanced rest) : Balanced (op :: rest)
  | block (body rest : List HoleOp) (hb : Balanced body) (hr : Balanced rest) :
      Balanced (.openBlock :: body ++ .closeBlock :: rest)

theorem run_append (a b : List HoleOp) (s : Ctx) :
    run s (a ++ b) = (run s a).bind (fun m => run m b) := by
  induction a generalizing s with
  | nil => simp [run]
  | cons op a ih =>
    simp only [List.cons_append, run]
    cases step s op <;> simp [ih]

/-- An unfilled hole keeps its age across any balanced trace that leaves it unfilled. -/
theorem balanced_keeps_age (ops : List HoleOp) (hb : Balanced ops) (s s' : Ctx) (i a : Nat)
    (so : HoleSort) (h : run s ops = some s') (hi : s.holes[i]? = some ⟨a, so, false⟩)
    (hn : fillsOf i ops = 0) : s'.holes[i]? = some ⟨a, so, false⟩ := by
  induction hb generalizing s s' a with
  | nil =>
    simp only [run, Option.some.injEq] at h
    subst h
    exact hi
  | plain op rest h₁ h₂ _ ih =>
    simp only [run] at h
    cases hs : step s op with
    | none => simp [hs] at h
    | some m =>
      simp only [hs] at h
      rw [fillsOf_cons] at hn
      refine ih m s' a h ?_ (by omega)
      have hlt : i < s.holes.length := (List.getElem?_eq_some_iff.mp hi).1
      cases op with
      | alloc sort =>
        simp only [step, Option.some.injEq] at hs
        subst hs
        simpa [List.getElem?_append_left hlt] using hi
      | openBlock => exact absurd rfl h₁
      | closeBlock => exact absurd rfl h₂
      | fillCtor id sort n childSort =>
        have hne : id ≠ i := by
          intro e
          simp [fillsOf, e] at hn
        simp only [step] at hs
        cases hx : s.holes[id]? with
        | none => simp [hx] at hs
        | some x =>
          simp only [hx] at hs
          split at hs
          · simp only [Option.some.injEq] at hs
            subst hs
            rw [List.getElem?_append_left (by simpa using hlt), List.getElem?_set]
            simpa [hne] using hi
          · exact absurd hs (by simp)
      | fillLeaf id sort valueAge =>
        have hne : id ≠ i := by
          intro e
          simp [fillsOf, e] at hn
        simp only [step] at hs
        cases hx : s.holes[id]? with
        | none => simp [hx] at hs
        | some x =>
          simp only [hx] at hs
          split at hs
          · simp only [Option.some.injEq] at hs
            subst hs
            rw [List.getElem?_set]
            simpa [hne] using hi
          · exact absurd hs (by simp)
  | block body rest _ _ ihb ihr =>
    rw [List.cons_append] at h hn
    simp only [run, step] at h
    rw [run_append] at h
    cases hm : run ⟨s.holes.map older, s.depth + 1⟩ body with
    | none => simp [hm] at h
    | some m =>
      simp only [hm, Option.bind_some, run, step] at h
      have fills : ∀ x y : List HoleOp, fillsOf i (x ++ y) = fillsOf i x + fillsOf i y := by
        intro x y
        induction x with
        | nil => simp [fillsOf]
        | cons op x ih =>
          rw [List.cons_append, fillsOf_cons, ih, fillsOf_cons i op x]
          omega
      rw [fillsOf_cons, fills, fillsOf_cons i .closeBlock] at hn
      have hopen : (s.holes.map older)[i]? = some ⟨a + 1, so, false⟩ := by
        simp [List.getElem?_map, hi, older]
      have hbody := ihb ⟨s.holes.map older, s.depth + 1⟩ m (a + 1) hm hopen (by omega)
      by_cases hc : m.holes.all closable
      · rw [ite_eq_left hc] at h
        refine ihr ⟨m.holes.map younger, m.depth - 1⟩ s' a h ?_ (by omega)
        simp [List.getElem?_map, hbody, younger]
      · rw [ite_eq_right hc] at h
        simp at h

theorem block_cannot_close_over_its_open_root (s s' : Ctx) (sort : HoleSort)
    (body : List HoleOp) (hb : Balanced body)
    (h : run s (.alloc sort :: body) = some s')
    (hn : fillsOf s.holes.length body = 0) : step s' .closeBlock = none := by
  simp only [run, step] at h
  have hfresh : (s.holes ++ [⟨0, sort, false⟩] : List Hole)[s.holes.length]?
      = some ⟨0, sort, false⟩ := by simp
  have := balanced_keeps_age body hb _ s' _ 0 sort h hfresh hn
  have hmem := List.mem_of_getElem? this
  have : ¬ s'.holes.all closable = true := by
    intro hall
    have := List.all_eq_true.mp hall _ hmem
    simp [closable] at this
  simp [step, this]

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
#print axioms Vesper.FunctionalBehavior.successful_trace_fills_no_hole_twice
#print axioms Vesper.FunctionalBehavior.sealed_trace_filled_every_hole_once
#print axioms Vesper.FunctionalBehavior.block_cannot_close_over_its_open_root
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
