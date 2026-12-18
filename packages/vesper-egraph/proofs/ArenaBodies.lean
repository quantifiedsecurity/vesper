namespace Vesper.ArenaCorrespondence

open TableEquations

structure ModuleRows where
  order : Array UInt32
  items : Array ItemNode
  functions : Array FnNode
  effects : Array EffectsNode
  spans : Array ListRef
  tag : UInt8
  absent : UInt32

def ModuleRows.read (r : ModuleRows) (i : UInt64) :=
  eligible_body r.order r.items r.functions r.effects r.spans r.tag r.absent i

/-- Exact condition on the original five AST tables. -/
def Eligible (r : ModuleRows) (index : UInt64) (body : UInt32) : Prop :=
  ∃ i item f row, r.order[index.toNat]? = some i ∧ r.items[i.toNat]? = some item ∧
    item.kind = r.tag ∧ r.functions[item.node.toNat]? = some f ∧
    r.effects[f.effects.toNat]? = some row ∧ span_size r.spans f.params = 0 ∧
    span_size r.spans f.generics = 0 ∧ span_size r.spans row.instances = 0 ∧
    row.tail = r.absent ∧ f.body = body

theorem read_eligible (r : ModuleRows) (i : UInt64) (body : UInt32) :
    r.read i = some body ↔ Eligible r i body :=
  eligible_exact ..

abbrev BodyAnswer := UInt64 × Option UInt32

/-- The fuel companions carry order on both exits, although the executable
does not read it there. Preserve it across each such edge. -/
inductive BodyPoint where
  | entry (r : ModuleRows) (i limit : UInt64)
  | init (r : ModuleRows) (i limit : UInt64)
  | test (r : ModuleRows) (i bound limit : UInt64)
  | check (r : ModuleRows) (i bound limit : UInt64)
  | skip (r : ModuleRows) (i bound limit : UInt64)
  | latch (r : ModuleRows) (i bound limit : UInt64)
  | next (r : ModuleRows) (i bound limit : UInt64)
  | hit (i : UInt64) (body : UInt32) (order : Array UInt32)
  | exit (limit : UInt64) (order : Array UInt32)

def bodyBlock (s : BodyPoint) (k : BodyPoint → BodyAnswer) : BodyAnswer :=
  match s with
  | .entry r i z => open_next_eligible
      (fun a e t f j m l o p => k (.init ⟨o, m, f, e, p, t, a⟩ j l))
      r.order r.items r.functions r.effects r.spans r.tag r.absent i z
  | .init r i z => «open_$block_next_eligible_0»
      (fun j b a e t f m l o p => k (.test ⟨o, m, f, e, p, t, a⟩ j b l))
      r.absent r.effects r.tag r.functions i r.items z r.order r.spans
  | .test r i d z => «open_$block_next_eligible_1»
      (fun j b a e t f m l o p => k (.check ⟨o, m, f, e, p, t, a⟩ j b l))
      (fun l => k (.exit l r.order))
      i d r.absent r.effects r.tag r.functions r.items z r.order r.spans
  | .check r i d z => «open_$block_next_eligible_2»
      (fun j body => k (.hit j body r.order))
      (fun j b a e t f m l o p => k (.skip ⟨o, m, f, e, p, t, a⟩ j b l))
      i d r.absent r.effects r.tag r.functions r.items z r.order r.spans
  | .skip r i d z => «open_$block_next_eligible_6»
      (fun j b a e t f m l o p => k (.latch ⟨o, m, f, e, p, t, a⟩ j b l))
      i d r.absent r.effects r.tag r.functions r.items z r.order r.spans
  | .latch r i d z => «open_$block_next_eligible_9»
      (fun j b a e t f m l o p => k (.next ⟨o, m, f, e, p, t, a⟩ j b l))
      i d r.absent r.effects r.tag r.functions r.items z r.order r.spans
  | .next r i d z => «open_$block_next_eligible_10»
      (fun j b a e t f m l o p => k (.test ⟨o, m, f, e, p, t, a⟩ j b l))
      i d r.absent r.effects r.tag r.functions r.items z r.order r.spans
  | .hit i body _ => «open_$block_next_eligible_5» i body
  | .exit z _ => «open_$block_next_eligible_3» z

noncomputable def bodyFuel (n : Nat) (s : BodyPoint) : Option BodyAnswer :=
  match s with
  | .entry r i z => «next_eligible$fuel» n
      r.order r.items r.functions r.effects r.spans r.tag r.absent i z
  | .init r i z => «$block_next_eligible_0$fuel» n
      r.absent r.effects r.tag r.functions i r.items z r.order r.spans
  | .test r i d z => «$block_next_eligible_1$fuel» n
      i d r.absent r.effects r.tag r.functions r.items z r.order r.spans
  | .check r i d z => «$block_next_eligible_2$fuel» n
      i d r.absent r.effects r.tag r.functions r.items z r.order r.spans
  | .skip r i d z => «$block_next_eligible_6$fuel» n
      i d r.absent r.effects r.tag r.functions r.items z r.order r.spans
  | .latch r i d z => «$block_next_eligible_9$fuel» n
      i d r.absent r.effects r.tag r.functions r.items z r.order r.spans
  | .next r i d z => «$block_next_eligible_10$fuel» n
      i d r.absent r.effects r.tag r.functions r.items z r.order r.spans
  | .hit i body order => «$block_next_eligible_5$fuel» n i body order
  | .exit z order => «$block_next_eligible_3$fuel» n z order

theorem body_step_fuel : FuelStep bodyBlock bodyFuel := by
  intro n s
  cases s with
  | entry r i z => exact Or.inr ⟨.init r i z, fun _ => rfl, rfl⟩
  | init r i z => exact Or.inr ⟨.test r i z z, fun _ => rfl, rfl⟩
  | test r i d z =>
    by_cases h : i < d
    · refine Or.inr ⟨.check r i d z, ?_, ?_⟩
      · intro k
        simp [bodyBlock, «open_$block_next_eligible_1», Id.run, pure, h]
      · simp [bodyFuel, «$block_next_eligible_1$fuel», h]
    · refine Or.inr ⟨.exit z r.order, ?_, ?_⟩
      · intro k
        simp [bodyBlock, «open_$block_next_eligible_1», Id.run, pure, h]
      · simp [bodyFuel, «$block_next_eligible_1$fuel», h]
  | check r i d z =>
    cases h : r.read i with
    | some body =>
      unfold ModuleRows.read at h
      refine Or.inr ⟨.hit i body r.order, ?_, ?_⟩
      · intro k
        simp [bodyBlock, «open_$block_next_eligible_2», Id.run, pure, h]
      · simp [bodyFuel, «$block_next_eligible_2$fuel», h]
    | none =>
      unfold ModuleRows.read at h
      refine Or.inr ⟨.skip r i d z, ?_, ?_⟩
      · intro k
        simp [bodyBlock, «open_$block_next_eligible_2», Id.run, pure, h]
      · simp [bodyFuel, «$block_next_eligible_2$fuel», h]
  | skip r i d z => exact Or.inr ⟨.latch r i d z, fun _ => rfl, rfl⟩
  | latch r i d z => exact Or.inr ⟨.next r i d z, fun _ => rfl, rfl⟩
  | next r i d z => exact Or.inr ⟨.test r (i + 1) d z, fun _ => rfl, rfl⟩
  | hit i body order => exact Or.inl ⟨(i + 1, some body), fun _ => rfl, rfl⟩
  | exit z order => exact Or.inl ⟨(z, none), fun _ => rfl, rfl⟩

private theorem body_alt (v : BodyAnswer) : ∃ w, v ≠ w := by
  obtain ⟨_, value⟩ := v
  cases value with
  | none => exact ⟨(0, some 0), by simp⟩
  | some _ => exact ⟨(0, none), by simp⟩

theorem body_run_iff (n : Nat) (s : BodyPoint) (v : BodyAnswer) :
    bodyFuel n s = some v ↔ ∃ cost, cost ≤ n ∧ BlockRun bodyBlock s cost v := by
  refine block_run_iff body_alt ?_ body_step_fuel n s v
  intro s
  cases s <;> rfl

def NoBody (r : ModuleRows) (lo hi : UInt64) : Prop :=
  ∀ j, lo ≤ j → j < hi → ∀ b, ¬ Eligible r j b

/-- Exact step count, answer and cursor after entering the loop test.
One unsuccessful probe takes five transitions. The exit test and its
return cost two blocks. A successful test, read and return cost three. -/
def FirstBody (r : ModuleRows) (i z : UInt64) (n : Nat) (v : BodyAnswer) : Prop :=
  (NoBody r i z ∧ n = 5 * (z.toNat - i.toNat) + 2 ∧ v = (z, none)) ∨
  ∃ j body, i ≤ j ∧ j < z ∧ Eligible r j body ∧ NoBody r i j ∧
    n = 5 * (j.toNat - i.toNat) + 3 ∧ v = (j + 1, some body)

private theorem first_unique {r : ModuleRows} {i z : UInt64} {n m : Nat} {v w : BodyAnswer}
    (h : FirstBody r i z n v) (g : FirstBody r i z m w) :
    n = m ∧ v = w := by
  rcases h with ⟨empty, rfl, rfl⟩ | ⟨j, b, lo, hi, ok, skip, rfl, rfl⟩ <;>
    rcases g with ⟨empty', rfl, rfl⟩ | ⟨j', b', lo', hi', ok', skip', rfl, rfl⟩
  · exact ⟨rfl, rfl⟩
  · exact (empty _ lo' hi' _ ok').elim
  · exact (empty' _ lo hi _ ok).elim
  · have eq : j = j' := by
      have left : ¬j < j' := fun h => skip' j lo h b ok
      have right : ¬j' < j := fun h => skip j' lo' h b' ok'
      simp only [UInt64.lt_iff_toNat_lt, ← UInt64.toNat_inj] at left right ⊢
      omega
    subst j'
    have same := Option.some.inj (((read_eligible ..).mpr ok).symm.trans ((read_eligible ..).mpr ok'))
    subst b'
    exact ⟨rfl, rfl⟩

private theorem no_body_cons {r : ModuleRows} {i z : UInt64}
    (empty : r.read i = none) (rest : NoBody r (i + 1) z) : NoBody r i z := by
  intro j lo hi b ok
  by_cases h : j = i
  · subst j
    have read := (read_eligible ..).mpr ok
    rw [empty] at read
    contradiction
  · apply rest j _ hi b ok
    simp only [UInt64.le_iff_toNat_le, ← UInt64.toNat_inj, UInt64.toNat_add] at h lo ⊢
    change (i.toNat + 1) % 2^64 ≤ j.toNat
    omega

private theorem successor_index {i z : UInt64} (bound : i < z) :
    (i + 1).toNat = i.toNat + 1 := by
  have top : z.toNat < 2^64 := z.toNat_lt
  rw [UInt64.lt_iff_toNat_lt] at bound
  rw [UInt64.toNat_add]
  exact Nat.mod_eq_of_lt (by change i.toNat + 1 < 2^64; omega)

private theorem test_exists (r : ModuleRows) (i z : UInt64) (width : Nat)
    (size : z.toNat - i.toNat ≤ width) :
    ∃ n v, BlockRun bodyBlock (.test r i z z) n v ∧ FirstBody r i z n v := by
  induction width generalizing i <;> by_cases h : i < z
  case pos =>
    rw [UInt64.lt_iff_toNat_lt] at h
    omega
  case neg | neg =>
    have bound := h
    rw [UInt64.lt_iff_toNat_lt] at bound
    refine ⟨2, (z, none), .jump (t := .exit z r.order) ?_ (.done (fun _ => rfl)),
      Or.inl ⟨?_, by omega, rfl⟩⟩
    · intro k
      simp [bodyBlock, «open_$block_next_eligible_1», Id.run, pure, h]
    · intro j lo hi
      simp only [UInt64.le_iff_toNat_le, UInt64.lt_iff_toNat_lt] at lo hi
      omega
  case pos =>
    rename_i width ih
    have bound := UInt64.lt_iff_toNat_lt.mp h
    have succ := successor_index h
    have go : ∀ k, bodyBlock (.test r i z z) k = k (.check r i z z) := by
      intro k
      simp [bodyBlock, «open_$block_next_eligible_1», Id.run, pure, h]
    cases read : r.read i with
    | some body =>
      refine ⟨3, (i + 1, some body),
        .jump go (.jump (t := .hit i body r.order) ?_ (.done (fun _ => rfl))),
        Or.inr ⟨i, body, by simp, h, (read_eligible ..).mp read, ?_, by omega, rfl⟩⟩
      · intro k
        unfold ModuleRows.read at read
        simp [bodyBlock, «open_$block_next_eligible_2», Id.run, pure, read]
      · intro j lo hi
        simp only [UInt64.le_iff_toNat_le, UInt64.lt_iff_toNat_lt] at lo hi
        omega
    | none =>
      obtain ⟨n, v, run, first⟩ := ih (i + 1) (by omega)
      refine ⟨n + 5, v, .jump go (.jump (t := .skip r i z z) ?_
        (.jump (t := .latch r i z z) (fun _ => rfl)
          (.jump (t := .next r i z z) (fun _ => rfl) (.jump (fun _ => rfl) run)))), ?_⟩
      · intro k
        unfold ModuleRows.read at read
        simp [bodyBlock, «open_$block_next_eligible_2», Id.run, pure, read]
      · rcases first with ⟨empty, count, rfl⟩ | ⟨j, b, lo, hi, ok, skip, count, rfl⟩
        · exact Or.inl ⟨no_body_cons read empty, by omega, rfl⟩
        · rw [UInt64.le_iff_toNat_le] at lo
          exact Or.inr ⟨j, b, by rw [UInt64.le_iff_toNat_le]; omega, hi, ok, no_body_cons read skip, by omega, rfl⟩

/-- No sortedness or well-formedness premise on the tables. The original
entry and initialization contribute two more blocks on all paths. -/
theorem executable_next_eligible (r : ModuleRows) (i z : UInt64) (cost : Nat) (v : BodyAnswer) :
    BlockRun bodyBlock (.entry r i z) cost v ↔
    ∃ n, cost = n + 2 ∧ FirstBody r i z n v := by
  obtain ⟨n, w, run, prop⟩ := test_exists r i z _ (Nat.le_refl _)
  have enter : BlockRun bodyBlock (.entry r i z) (n + 2) w :=
    .jump (t := .init r i z) (fun _ => rfl) (.jump (fun _ => rfl) run)
  constructor
  · intro complete
    obtain ⟨rfl, rfl⟩ := block_run_unique body_alt enter complete
    exact ⟨n, rfl, prop⟩
  · rintro ⟨m, rfl, first⟩
    obtain ⟨rfl, rfl⟩ := first_unique prop first
    exact enter

/-- Repeated entries at each returned cursor. Record the original index
as well as the body, since distinct items may refer to the same function. -/
inductive BodyTrace (r : ModuleRows) (z : UInt64) : UInt64 → List (UInt64 × UInt32) → Prop where
  | done {i next : UInt64} {cost : Nat}
      (scan : BlockRun bodyBlock (.entry r i z) cost (next, none)) : BodyTrace r z i []
  | hit {i next : UInt64} {cost : Nat} {b : UInt32} {xs : List (UInt64 × UInt32)}
      (scan : BlockRun bodyBlock (.entry r i z) cost (next, some b))
      (tail : BodyTrace r z next xs) : BodyTrace r z i ((next - 1, b) :: xs)

private theorem selected_position {r : ModuleRows} {i z next : UInt64} {cost : Nat} {b : UInt32}
    (scan : BlockRun bodyBlock (.entry r i z) cost (next, some b)) :
    ∃ j, i ≤ j ∧ j < z ∧ Eligible r j b ∧ NoBody r i j ∧
      next = j + 1 ∧ next.toNat = j.toNat + 1 := by
  obtain ⟨_, _, prop⟩ := (executable_next_eligible ..).mp scan
  rcases prop with ⟨_, _, eq⟩ | ⟨j, body, lo, hi, ok, skip, _, eq⟩
  · cases eq
  · cases eq
    exact ⟨j, lo, hi, ok, skip, rfl, successor_index hi⟩

theorem body_trace_total (r : ModuleRows) (i z : UInt64) : ∃ xs, BodyTrace r z i xs := by
  obtain ⟨n, ⟨next, answer⟩, run, _⟩ := test_exists r i z _ (Nat.le_refl _)
  have entry : BlockRun bodyBlock (.entry r i z) (n + 2) (next, answer) :=
    .jump (t := .init r i z) (fun _ => rfl) (.jump (fun _ => rfl) run)
  cases answer with
  | none => exact ⟨[], .done entry⟩
  | some b =>
    obtain ⟨j, lo, hi, _, _, _, succ⟩ := selected_position entry
    rw [UInt64.le_iff_toNat_le] at lo
    rw [UInt64.lt_iff_toNat_lt] at hi
    have decrease : z.toNat - next.toNat < z.toNat - i.toNat := by omega
    obtain ⟨xs, tail⟩ := body_trace_total r next z
    exact ⟨_, .hit entry tail⟩
termination_by z.toNat - i.toNat
decreasing_by exact decrease

theorem body_trace_exact {r : ModuleRows} {i z : UInt64} {xs : List (UInt64 × UInt32)}
    (trace : BodyTrace r z i xs) :
    xs.Pairwise (fun x y => x.1 < y.1) ∧
    ∀ j b, (j, b) ∈ xs ↔ i ≤ j ∧ j < z ∧ Eligible r j b := by
  induction trace with
  | done scan =>
    obtain ⟨_, _, prop⟩ := (executable_next_eligible ..).mp scan
    rcases prop with ⟨skip, _, _⟩ | ⟨_, _, _, _, _, _, _, eq⟩
    · refine ⟨.nil, fun j b => ⟨by simp, ?_⟩⟩
      exact fun ⟨lo, hi, ok⟩ => (skip j lo hi b ok).elim
    · cases eq
  | @hit i next cost body xs scan tail ih =>
    obtain ⟨k, lo, hi, ok, skip, nextEq, succ⟩ := selected_position scan
    have back : next - 1 = k := by rw [nextEq]; simp
    rw [back]
    refine ⟨List.pairwise_cons.mpr ⟨?_, ih.1⟩, ?_⟩
    · rintro ⟨j, b⟩ mem
      have lower := ((ih.2 j b).mp mem).1
      rw [UInt64.le_iff_toNat_le] at lower
      change k < j
      rw [UInt64.lt_iff_toNat_lt]
      omega
    · intro j b
      rw [List.mem_cons, ih.2]
      constructor
      · rintro (eq | ⟨later, inside, chosen⟩)
        · cases eq
          exact ⟨lo, hi, ok⟩
        · rw [UInt64.le_iff_toNat_le] at lo later
          exact ⟨by rw [UInt64.le_iff_toNat_le]; omega, inside, chosen⟩
      · rintro ⟨lower, inside, chosen⟩
        by_cases atHead : j = k
        · subst j
          have same := Option.some.inj (((read_eligible ..).mpr chosen).symm.trans ((read_eligible ..).mpr ok))
          exact Or.inl (by rw [same])
        · have after : ¬ j < k := fun lt => skip _ lower lt _ chosen
          simp only [← UInt64.toNat_inj, UInt64.lt_iff_toNat_lt] at atHead after
          exact Or.inr ⟨by rw [UInt64.le_iff_toNat_le]; omega, inside, chosen⟩

/-- The audited compiler companion has enough fuel at this bound for
every finite half-open interval, including an empty or reversed one. -/
theorem next_eligible_fuel (r : ModuleRows) (i z : UInt64) :
    let n := 5 * (z.toNat - i.toNat) + 5
    ∃ v cost, «next_eligible$fuel» (m := Option) n r.order r.items r.functions r.effects
        r.spans r.tag r.absent i z = some v ∧
      BlockRun bodyBlock (.entry r i z) (cost + 2) v ∧ FirstBody r i z cost v := by
  intro n
  obtain ⟨cost, v, _, first⟩ := test_exists r i z _ (Nat.le_refl _)
  have run := (executable_next_eligible r i z (cost + 2) v).mpr ⟨cost, rfl, first⟩
  refine ⟨v, cost, (body_run_iff n (.entry r i z) v).mpr ⟨_, ?_, run⟩, run, first⟩
  unfold n
  rcases first with ⟨_, count, _⟩ | ⟨j, _, lo, hi, _, _, count, _⟩
  · omega
  · rw [UInt64.le_iff_toNat_le] at lo
    rw [UInt64.lt_iff_toNat_lt] at hi
    omega

def bodyRows (a : Ast) (tag : UInt8) (absent : UInt32) : ModuleRows :=
  ⟨a.m_items, a.items.items, a.fns.items, a.effects.items, a.lists.items, tag, absent⟩

/-- Neither publishing nor rolling back expression and literal rows can
change the eligibility of later module items or the scan bound. -/
theorem ast_body_frame (a : Ast) (tag : UInt8) (absent : UInt32)
    (nodes : Array ExprNode) (lits : Array Lit) :
    let after := {a with exprs := ⟨nodes⟩, lits := ⟨lits⟩}
    after.exprs.items = nodes ∧ after.lits.items = lits ∧
      bodyRows after tag absent = bodyRows a tag absent ∧
      after.m_items.size = a.m_items.size := by
  exact ⟨rfl, rfl, rfl, rfl⟩

/-- Complete traversal from the first module item. The size premise is
only for conversion of the host Array length to the machine loop bound. -/
theorem ast_body_trace (a : Ast) (tag : UInt8) (absent : UInt32)
    (fit : a.m_items.size < 2^64) :
    ∃ xs, BodyTrace (bodyRows a tag absent) a.m_items.size.toUInt64 0 xs ∧
      xs.Pairwise (fun x y => x.1 < y.1) ∧
      ∀ j b, (j, b) ∈ xs ↔ Eligible (bodyRows a tag absent) j b := by
  obtain ⟨xs, trace⟩ := body_trace_total (bodyRows a tag absent) 0 a.m_items.size.toUInt64
  obtain ⟨sorted, complete⟩ := body_trace_exact trace
  refine ⟨xs, trace, sorted, ?_⟩
  intro j b
  rw [complete]
  constructor
  · exact fun ok => ok.2.2
  · intro ok
    refine ⟨by simp, ?_, ok⟩
    obtain ⟨i, _, _, _, inOrder, _⟩ := ok
    change a.m_items[j.toNat]? = some i at inOrder
    have inside := (Array.getElem?_eq_some_iff.mp inOrder).choose
    simpa [UInt64.lt_iff_toNat_lt, Nat.mod_eq_of_lt fit] using inside

end Vesper.ArenaCorrespondence
